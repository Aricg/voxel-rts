//! Which side of a town wall can be climbed: only the back, which faces away from the front line. A
//! wall around a whole town can be climbed from the inside.

use bevy::math::{IVec2, Vec2, ivec2};

use super::blueprint::{SIDES, SiteKind};
use super::plan::{Cell, stamp};
use super::route::STEPS;
use super::world::{CELLS, cell_index, in_map};
use super::{Settlement, TeamId};

/// Set for cells of finished walls. The lower bits say from which neighbours, in the order of
/// [`STEPS`], people can climb up, and to which they can climb down.
pub(super) const WALL: u16 = 1 << 8;
/// Width of the square around a cell of wall that shows which way the wall runs.
const LOCAL: i32 = 13;
/// How far from a cell the ground on either side of a wall may be.
const THICKEST: i32 = 4;
/// Nearer to the front line than this, its own direction counts and not the way to it.
const CLOSE: f32 = 12.0;
/// A step climbs the back if it points away from it at least this much, as a cosine.
const FACING: f32 = 0.3;

/// Ground on either side of walls that go around a town, for one revision of the plan.
#[derive(Default)]
pub(super) struct Rings {
    revision: u64,
    walls: Vec<bool>,
    outside: Vec<bool>,
    /// One for each team, if a wall goes around its hearth.
    inside: Vec<Option<Vec<bool>>>,
}

impl Settlement {
    /// Works out the back of every finished wall. A damaged one keeps it.
    pub(super) fn find_backs(&mut self, line: &[IVec2]) {
        let unfinished = self.unfinished_sites();
        let sites = self.blueprint.sites.iter().enumerate();
        let walls: Vec<(usize, TeamId, IVec2)> = sites
            .filter(|(_, s)| s.kind == SiteKind::Wall)
            .flat_map(|(i, s)| s.cells.iter().map(move |c| (i, s.team, *c)))
            .collect();
        if walls.is_empty() {
            self.world.climbs.fill(0);
            return;
        }
        if self.rings.revision != self.revision {
            self.rings = self.find_rings(walls.iter().map(|w| w.2));
        }
        let Rings {
            walls: cells,
            outside,
            inside,
            ..
        } = &self.rings;
        let mut climbs = vec![0; CELLS];
        for (site, team, c) in walls {
            let k = cell_index(c);
            if unfinished.contains(&site) && self.world.climbs[k] == 0 {
                continue;
            }
            let near = |reached: &[bool]| {
                let mut around = stamp(c, THICKEST * 2 + 1).into_iter();
                around.any(|q| reached[cell_index(q)])
            };
            climbs[k] = WALL;
            if SIDES.iter().all(|s| cells[cell_index(c + *s)]) {
                // Too far in to be climbed.
                continue;
            }
            let ring = inside[team].as_ref();
            let ring = ring.filter(|inside| near(inside.as_slice()) && near(outside));
            let back = match ring {
                Some(_) => Vec2::ZERO,
                None => self.back_of(team, c, cells, line),
            };
            for (i, (step, _)) in STEPS.iter().enumerate() {
                let open = match ring {
                    Some(inside) => in_map(c + *step) && inside[cell_index(c + *step)],
                    None => step.as_vec2().normalize().dot(back) > FACING,
                };
                if open {
                    climbs[k] |= 1 << i;
                }
            }
        }
        self.world.climbs = climbs;
    }

    /// Finds out which walls go all the way around a town.
    fn find_rings(&self, cells: impl Iterator<Item = IVec2>) -> Rings {
        let mut walls = vec![false; CELLS];
        for c in cells {
            walls[cell_index(c)] = true;
        }
        let corner = ivec2(0, 0);
        let inside = self.teams.iter().map(|t| {
            let reached = self.flood(t.hearth, &walls);
            // Without a ring around the town, the flood runs all the way out.
            (!reached[cell_index(corner)]).then_some(reached)
        });
        Rings {
            revision: self.revision,
            inside: inside.collect(),
            outside: self.flood(corner, &walls),
            walls,
        }
    }

    /// Ground that can be reached from a cell without passing walls, gates, homes or water.
    fn flood(&self, from: IVec2, walls: &[bool]) -> Vec<bool> {
        let mut reached = vec![false; CELLS];
        reached[cell_index(from)] = true;
        let mut next = vec![from];
        while let Some(c) = next.pop() {
            for q in SIDES.map(|s| c + s) {
                if in_map(q)
                    && !reached[cell_index(q)]
                    && self.plan.get(q) != Cell::Home
                    && !self.world.is_water(q)
                    && !walls[cell_index(q)]
                {
                    reached[cell_index(q)] = true;
                    next.push(q);
                }
            }
        }
        reached
    }

    /// The direction in which the back of a wall faces.
    fn back_of(&self, team: TeamId, c: IVec2, walls: &[bool], line: &[IVec2]) -> Vec2 {
        let home = (self.teams[team].hearth - c)
            .as_vec2()
            .normalize_or(Vec2::X);
        let away = self.away_from_line(team, c, line).unwrap_or(home);
        // The way the wall runs is the direction in which its cells spread out the most.
        let near = stamp(c, LOCAL)
            .into_iter()
            .filter(|q| walls[cell_index(*q)]);
        let near: Vec<Vec2> = near.map(|q| (q - c).as_vec2()).collect();
        let middle = near.iter().sum::<Vec2>() / near.len() as f32;
        let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
        for p in &near {
            let d = *p - middle;
            xx += d.x * d.x;
            yy += d.y * d.y;
            xy += d.x * d.y;
        }
        let spread = ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt();
        if spread < (xx + yy) * 0.2 {
            // As wide as it is long.
            return away;
        }
        let along = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
        let across = along.perp();
        // Neither side of a wall that runs towards the line faces it, so home decides.
        let faces = if across.dot(away).abs() > FACING {
            away
        } else {
            home
        };
        if across.dot(faces) < 0.0 {
            -across
        } else {
            across
        }
    }

    /// The way back from the front line for a team, also from past it.
    fn away_from_line(&self, team: TeamId, c: IVec2, line: &[IVec2]) -> Option<Vec2> {
        let nearest = line.iter().min_by_key(|q| (**q - c).length_squared())?;
        let way = (c - *nearest).as_vec2();
        if way.length() < CLOSE {
            return self.plan.front.retreat(team, c);
        }
        let way = way.normalize();
        Some(if self.is_across(team, c) { -way } else { way })
    }

    /// Whether every step up a wall along some cells is up its back.
    pub(super) fn can_climb(&self, cells: impl Iterator<Item = IVec2>) -> bool {
        let cells: Vec<IVec2> = cells.collect();
        cells.windows(2).all(|w| !self.world.is_front(w[0], w[1]))
    }
}
