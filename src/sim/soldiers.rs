//! Soldiers: how many a town keeps, who serves, and the rounds they walk.

use std::f32::consts::TAU;

use bevy::math::{IVec2, Vec2};

use super::villager::Activity;
use super::world::{WalkKind, in_map};
use super::{Settlement, TeamId};

/// Posts in one round of the town.
const POSTS: i32 = 12;
/// How far outside the last painted cell a post lies, and how far out to look for dry ground.
const OUTSIDE: i32 = 3;
const LEEWAY: i32 = 8;
/// The widest round, so one long road does not draw soldiers across the map.
const FURTHEST_POST: i32 = 60;

impl Settlement {
    /// How many soldiers a team's leader has asked for.
    pub fn soldiers_wanted(&self, team: TeamId) -> usize {
        let share = self.teams[team].soldier_share.min(100) as usize;
        (self.population(team) * share + 50) / 100
    }

    /// People who gather, build and farm.
    pub fn workers(&self, team: TeamId) -> usize {
        self.people(team).filter(|v| !v.soldier).count()
    }

    /// Turns workers into soldiers, or back, until their numbers match what was asked for.
    pub(super) fn muster(&mut self) {
        for team in 0..self.teams.len() {
            let wanted = self.soldiers_wanted(team);
            let mut serving = self.population(team) - self.workers(team);
            while serving != wanted {
                let enlist = serving < wanted;
                // Whoever has the least to finish goes first.
                let next = (0..self.villagers.len())
                    .filter(|&i| {
                        let v = &self.villagers[i];
                        v.team == team && v.soldier != enlist
                    })
                    .min_by_key(|&i| match self.villagers[i].activity {
                        Activity::Idle | Activity::Wander | Activity::Patrol => 0,
                        Activity::Gather { .. } => 1,
                        _ => 2,
                    });
                let Some(i) = next else { break };
                self.villagers[i].soldier = enlist;
                self.call_off(i);
                serving = if enlist { serving + 1 } else { serving - 1 };
            }
        }
    }

    /// Stops someone who is doing a thing that can wait. Anyone who holds a load or has promised
    /// work finishes that first.
    pub(super) fn call_off(&mut self, i: usize) {
        match self.villagers[i].activity {
            Activity::Gather { deposit } => {
                let d = &mut self.world.deposits[deposit];
                d.claimed = d.claimed.saturating_sub(1);
            }
            Activity::Wander | Activity::Patrol => {}
            _ => return,
        }
        self.villagers[i].drop_everything();
    }

    /// Walks to the next post around the town. Half the soldiers go round the other way.
    pub(super) fn patrol(&mut self, i: usize) {
        let v = &self.villagers[i];
        let (team, look) = (v.team, v.look);
        let hearth = self.teams[team].hearth;
        let out = (v.cell() - hearth).as_vec2();
        let turn = TAU / POSTS as f32;
        let here = (out.y.atan2(out.x) / turn).round() as i32;
        let way = if look % 2 == 0 { 1 } else { -1 };
        let next = (1..=POSTS).find_map(|k| {
            let out = Vec2::from_angle((here + way * k) as f32 * turn);
            Some((self.post(team, out)?, out))
        });
        let ahead = next.map(|(_, out)| hearth + (out * 1000.0).as_ivec2());
        self.villagers[i].stand_guard(ahead, 1.0 + (look % 5) as f32 * 0.4);
        if let Some((post, _)) = next {
            self.send(i, post, 1);
        }
    }

    /// Dry ground just outside the town in one direction, if there is any.
    fn post(&self, team: TeamId, out: Vec2) -> Option<IVec2> {
        let hearth = self.teams[team].hearth;
        let cell = |r: i32| hearth + (out * r as f32).round().as_ivec2();
        let edge = (1..=FURTHEST_POST).rev().find(|r| {
            let c = cell(*r);
            in_map(c) && self.plan.owner(c) == Some(team)
        });
        let from = edge.unwrap_or(0) + OUTSIDE;
        (from..=from + LEEWAY).map(cell).find(|c| {
            in_map(*c)
                && self.plan.owner(*c).is_none_or(|t| t == team)
                && self.world.walk(*c).kind != WalkKind::Obstacle
        })
    }
}
