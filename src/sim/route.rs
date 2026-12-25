//! Finding a way across the voxel ground.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bevy::math::{IVec2, ivec2};

use super::TeamId;
use super::world::{CELLS, WalkKind, World, cell_index, in_map};

pub(super) const STEPS: [(IVec2, f32); 8] = [
    (IVec2::new(1, 0), 1.0),
    (IVec2::new(-1, 0), 1.0),
    (IVec2::new(0, 1), 1.0),
    (IVec2::new(0, -1), 1.0),
    (IVec2::new(1, 1), 1.414),
    (IVec2::new(-1, 1), 1.414),
    (IVec2::new(1, -1), 1.414),
    (IVec2::new(-1, -1), 1.414),
];

/// Cost of walking one voxel along a path, compared with 1 on open ground.
const PATH_COST: f32 = 0.6;
const FIELD_COST: f32 = 1.6;
/// Walls and wide water are allowed but very expensive. A villager who gets built in can climb
/// out, and nobody is ever stuck for good.
const CLIMB_COST: f32 = 160.0;
const OBSTACLE_COST: f32 = 25.0;

/// What climbing the front of a wall costs: more than any way round, so it only happens when there is
/// none.
const FRONT_COST: f32 = 10_000.0;

/// Reusable A* search.
pub struct Router {
    best: Vec<f32>,
    from: Vec<u32>,
    seen: Vec<u32>,
    round: u32,
    heap: BinaryHeap<Reverse<(u32, u32)>>,
}

impl Default for Router {
    fn default() -> Self {
        Self {
            best: vec![0.0; CELLS],
            from: vec![0; CELLS],
            seen: vec![0; CELLS],
            round: 0,
            heap: BinaryHeap::new(),
        }
    }
}

fn step_cost(world: &World, from: IVec2, to: IVec2) -> f32 {
    let (a, b) = (world.walk(from), world.walk(to));
    let climb = match (b.floor as i32 - a.floor as i32).abs() {
        0 => 0.0,
        1 => 0.3,
        2 => 3.0,
        _ if world.is_front(from, to) => FRONT_COST,
        _ => CLIMB_COST,
    };
    climb
        + match b.kind {
            WalkKind::Path => PATH_COST,
            WalkKind::Ground => 1.0,
            WalkKind::Field => FIELD_COST,
            WalkKind::Obstacle => OBSTACLE_COST,
        }
}

/// Whether no wall or gate of another town bars a step, or the corner it cuts.
pub(super) fn is_open(world: &World, team: TeamId, c: IVec2, step: IVec2) -> bool {
    let shut = |s: IVec2| s != IVec2::ZERO && world.is_shut(team, c, c + s);
    !shut(step) && (step.x == 0 || step.y == 0 || !shut(step.with_x(0)) && !shut(step.with_y(0)))
}

impl Router {
    /// Cells to walk through to get within `reach` of `goal`, excluding the start. Never enters
    /// `closed` cells from outside them, nor gates and walls that are shut to the team.
    pub fn find(
        &mut self,
        world: &World,
        team: TeamId,
        start: IVec2,
        goal: IVec2,
        reach: i32,
        closed: impl Fn(IVec2) -> bool,
    ) -> Vec<IVec2> {
        self.round += 1;
        self.heap.clear();
        let guess =
            |c: IVec2| ((c - goal).as_vec2().length() - reach as f32 * 1.5).max(0.0) * PATH_COST;
        let key = |f: f32| (f * 64.0) as u32;
        let i = cell_index(start);
        self.best[i] = 0.0;
        self.seen[i] = self.round;
        self.from[i] = i as u32;
        self.heap.push(Reverse((key(guess(start)), i as u32)));

        while let Some(Reverse((f, i))) = self.heap.pop() {
            let i = i as usize;
            let c = ivec2(i as i32 % super::SIZE.x, i as i32 / super::SIZE.x);
            let g = self.best[i];
            if f > key(g + guess(c)) {
                continue;
            }
            // Do not stop on top of a fence or in the water if there is anywhere better.
            let near = (c - goal).abs().max_element() <= reach;
            if near && (world.walk(c).kind != WalkKind::Obstacle || c == goal) {
                return self.trace(i);
            }
            let inside = closed(c);
            for (s, length) in STEPS {
                let q = c + s;
                if !in_map(q) || (!inside && closed(q)) || !is_open(world, team, c, s) {
                    continue;
                }
                let mut cost = step_cost(world, c, q) * length;
                if s.x != 0 && s.y != 0 {
                    // Do not cut across the corner of a wall.
                    let side = step_cost(world, c, c + ivec2(s.x, 0)).max(step_cost(
                        world,
                        c,
                        c + ivec2(0, s.y),
                    ));
                    if side > OBSTACLE_COST {
                        cost += side;
                    }
                }
                let j = cell_index(q);
                if self.seen[j] != self.round || g + cost < self.best[j] {
                    self.seen[j] = self.round;
                    self.best[j] = g + cost;
                    self.from[j] = i as u32;
                    self.heap
                        .push(Reverse((key(g + cost + guess(q)), j as u32)));
                }
            }
        }
        Vec::new()
    }

    fn trace(&self, mut i: usize) -> Vec<IVec2> {
        let mut out = Vec::new();
        while self.from[i] as usize != i {
            out.push(ivec2(i as i32 % super::SIZE.x, i as i32 / super::SIZE.x));
            i = self.from[i] as usize;
        }
        out.reverse();
        out
    }
}
