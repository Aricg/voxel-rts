//! Which side of a town wall can be climbed: only the back, which faces away from the front line. A
//! wall around a whole town can be climbed from the inside. Also where people can still go, with the
//! other town's gates shut to them.

use super::maps::HashSet;
use bevy::math::{IVec2, Vec2, ivec2, vec2};

use super::blueprint::{SIDES, SiteKind};
use super::plan::{Cell, stamp};
use super::route::{STEPS, is_open};
use super::world::{CELLS, World, cell_at, cell_index, in_map};
use super::{Settlement, TeamId};

/// Set for cells of finished walls. The lower bits say from which neighbours, in the order of
/// [`STEPS`], people can climb up, and to which they can climb down.
pub(super) const WALL: u16 = 1 << 8;
/// Set for gates that have lost their doors.
pub(super) const BREACH: u16 = 1 << 9;
/// From this bit on is the team that a wall belongs to.
pub(super) const OWNER: u16 = 10;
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

/// Where a team can get to in spite of another town's walls and gates.
pub(super) struct Areas {
    /// Within an area people can go anywhere.
    area: Vec<u32>,
    /// The areas that can be reached from each, itself included.
    reached: Vec<HashSet<u32>>,
}

impl Areas {
    fn new(world: &World, team: TeamId) -> Self {
        const NONE: u32 = u32::MAX;
        let mut area = vec![NONE; CELLS];
        let mut drops: Vec<(IVec2, IVec2)> = Vec::new();
        let mut count = 0;
        let mut next = Vec::new();
        for i in 0..CELLS {
            if area[i] != NONE {
                continue;
            }
            area[i] = count;
            next.push(cell_at(i));
            while let Some(c) = next.pop() {
                for (s, _) in STEPS {
                    let q = c + s;
                    if !in_map(q) || area[cell_index(q)] == count || !is_open(world, team, c, s) {
                        continue;
                    }
                    if !is_open(world, team, q, -s) {
                        // They can get down there, but not back up.
                        drops.push((c, q));
                    } else if area[cell_index(q)] == NONE {
                        area[cell_index(q)] = count;
                        next.push(q);
                    }
                }
            }
            count += 1;
        }
        let mut ways: Vec<HashSet<u32>> = vec![HashSet::default(); count as usize];
        for (c, q) in drops {
            ways[area[cell_index(c)] as usize].insert(area[cell_index(q)]);
        }
        let reached = (0..count).map(|from| {
            let mut reached = HashSet::default();
            let mut next = vec![from];
            while let Some(a) = next.pop() {
                if reached.insert(a) {
                    next.extend(&ways[a as usize]);
                }
            }
            reached
        });
        Self {
            reached: reached.collect(),
            area,
        }
    }
}

impl Settlement {
    /// Whether another town's walls and gates leave someone a way to within `reach` of a cell.
    pub(super) fn can_reach(&self, i: usize, goal: IVec2, reach: i32) -> bool {
        let v = &self.villagers[i];
        let Some(areas) = self.areas.get(v.team) else {
            return true;
        };
        let area = |c: IVec2| areas.area[cell_index(c)];
        let reached = &areas.reached[area(v.cell()) as usize];
        reached.contains(&area(goal))
            || (reach > 0 && areas.reached.len() > 1)
                && (stamp(goal, reach * 2 + 1).into_iter()).any(|c| reached.contains(&area(c)))
    }

    /// Works out the back of every finished wall. A damaged one keeps it.
    pub(super) fn find_backs(&mut self, line: &[IVec2]) {
        let breached = self.find_breaches();
        let unfinished = self.unfinished_sites();
        let sites = self.blueprint.sites.iter().enumerate();
        let walls: Vec<(usize, TeamId, IVec2)> = sites
            .filter(|(_, s)| s.kind == SiteKind::Wall)
            .flat_map(|(i, s)| s.cells.iter().map(move |c| (i, s.team, *c)))
            .collect();
        if walls.is_empty() {
            self.world.climbs.fill(0);
            self.areas.clear();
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
            climbs[k] = WALL | (team as u16) << OWNER;
            if breached.contains(&c) {
                climbs[k] |= BREACH;
            }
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
        if self.world.climbs != climbs {
            self.world.climbs = climbs;
            let teams = 0..self.teams.len();
            self.areas = teams.map(|t| Areas::new(&self.world, t)).collect();
        }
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
        // Half the angle of `(xx - yy, 2 xy)`, without sines, which differ from one computer to the next.
        let along = if xx > yy {
            vec2(xx - yy + spread, 2.0 * xy)
        } else {
            vec2(2.0 * xy, yy - xx + spread)
        };
        let along = along.normalize();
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
