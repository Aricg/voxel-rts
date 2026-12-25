//! Doors in the gates of town walls. They swing open for the town's own people and stay shut for
//! everyone else, whom route finding keeps out. See [`super::world::World::is_shut`].

use std::collections::BTreeMap;

use bevy::math::{IVec2, Vec2, Vec2Swizzles, Vec3Swizzles, ivec2, vec2};
use bevy::platform::collections::HashSet;

use super::blueprint::{SIDES, SiteKind};
use super::plan::Cell;
use super::wall::ARCH;
use super::world::in_map;
use super::{STEP, Settlement, TeamId};

/// Doors open for people this close, in voxels.
const NEAR: f32 = 6.0;
const SECONDS_TO_OPEN: f32 = 0.4;
/// Wider gates get several pairs of doors side by side.
const WIDEST: i32 = 9;

/// A pair of doors that meet in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub team: TeamId,
    /// The hinges of the two doors, on the ground plane.
    pub hinges: [Vec2; 2],
    /// Y of the lower and the upper edge.
    pub bottom: i32,
    pub top: i32,
    /// The direction the doors swing in: towards home.
    pub inwards: Vec2,
    /// From 0 for shut to 1 for wide open.
    pub open: f32,
    /// What `open` was a step earlier.
    pub previous: f32,
}

impl Gate {
    /// Whether both are the same doors, open or not.
    pub fn is_same(&self, other: &Self) -> bool {
        let still = |g: &Self| Self {
            open: 0.0,
            previous: 0.0,
            ..*g
        };
        still(self) == still(other)
    }

    /// How far a spot on the ground is from the doors when they are shut.
    pub fn distance(&self, p: Vec2) -> f32 {
        let [a, b] = self.hinges;
        let t = (p - a).dot(b - a) / (b - a).length_squared();
        p.distance(a.lerp(b, t.clamp(0.0, 1.0)))
    }
}

impl Settlement {
    /// Puts doors in every finished gate.
    pub(super) fn hang_doors(&mut self) {
        let mut gates = Vec::new();
        for team in 0..self.teams.len() {
            let sites = self.blueprint.sites.iter();
            let walls = sites.filter(|s| s.kind == SiteKind::Wall && s.team == team);
            // One gate may be part of several stretches of wall.
            let cells: Vec<IVec2> = walls.flat_map(|s| s.doors.iter().copied()).collect();
            let mut left: HashSet<IVec2> = cells.iter().copied().collect();
            for c in cells {
                if !left.remove(&c) {
                    continue;
                }
                let mut gate = vec![c];
                let mut next = 0;
                while next < gate.len() {
                    let c = gate[next];
                    next += 1;
                    gate.extend(SIDES.map(|s| c + s).into_iter().filter(|q| left.remove(q)));
                }
                if gate.iter().all(|c| self.world.is_gateway(*c)) {
                    self.hang(team, &gate, &mut gates);
                }
            }
        }
        for gate in &mut gates {
            if let Some(old) = self.gates.iter().find(|g| g.is_same(gate)) {
                *gate = *old;
            }
        }
        self.gates = gates;
    }

    /// Finds the line across the middle of a gate, and hangs doors along it.
    fn hang(&self, team: TeamId, cells: &[IVec2], gates: &mut Vec<Gate>) {
        // People pass through along the axis on which the gate is open, above all to a path.
        let ways_out = |axis: IVec2| -> i32 {
            let ends = cells.iter().flat_map(|c| [*c + axis, *c - axis]);
            let ends = ends.filter(|q| in_map(*q));
            ends.map(|q| match self.plan.get(q) {
                Cell::Wall | Cell::Gate => 0,
                Cell::Path => 4,
                _ => 1,
            })
            .sum()
        };
        let along_x = ways_out(ivec2(1, 0)) >= ways_out(ivec2(0, 1));
        let turned = |v: Vec2| if along_x { v } else { v.yx() };
        // The first and last cell of each row that people walk along.
        let mut rows: BTreeMap<i32, (i32, i32)> = BTreeMap::new();
        for c in cells {
            let (at, row) = if along_x { (c.x, c.y) } else { (c.y, c.x) };
            let (lo, hi) = rows.entry(row).or_insert((at, at));
            (*lo, *hi) = ((*lo).min(at), (*hi).max(at));
        }
        let middles: Vec<f32> = rows
            .values()
            .map(|(lo, hi)| (lo + hi + 1) as f32 / 2.0)
            .collect();
        let width = middles.len();
        let (first, last) = (middles[0], middles[width - 1]);
        // In a slanting wall the doors slant too.
        let slope = (last - first) / (width - 1).max(1) as f32;
        let start = vec2(
            first - slope / 2.0,
            rows.keys().next().map_or(0, |r| *r) as f32,
        );
        let whole = vec2(slope, 1.0) * width as f32;

        let grounds = || cells.iter().map(|c| self.world.surface(*c));
        let bottom = grounds().min().unwrap_or(0) + 1;
        let top = grounds().max().unwrap_or(0) + 1 + ARCH;
        let across = turned(whole).perp().normalize();
        let home = self.teams[team].hearth.as_vec2() - turned(start + whole / 2.0);
        let inwards = if across.dot(home) < 0.0 {
            -across
        } else {
            across
        };
        let pairs = (width as i32 + WIDEST - 1) / WIDEST;
        for i in 0..pairs {
            let hinge = |i: i32| turned(start + whole * (i as f32 / pairs as f32));
            gates.push(Gate {
                team,
                hinges: [hinge(i), hinge(i + 1)],
                bottom,
                top,
                inwards,
                // Somebody may be standing in the way.
                open: 1.0,
                previous: 1.0,
            });
        }
    }

    pub(super) fn tick_gates(&mut self) {
        for gate in &mut self.gates {
            let height = gate.bottom as f32 - 2.0..gate.top as f32;
            let wanted = self.villagers.iter().any(|v| {
                v.team == gate.team && height.contains(&v.pos.y) && gate.distance(v.pos.xz()) < NEAR
            });
            let change = STEP / SECONDS_TO_OPEN;
            gate.previous = gate.open;
            gate.open += if wanted { change } else { -change };
            gate.open = gate.open.clamp(0.0, 1.0);
        }
    }
}
