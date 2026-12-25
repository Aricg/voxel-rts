//! Arrows: soldiers on top of a wall shoot at anyone from another town who comes close.

use bevy::math::{IVec2, Vec3};
use bevy::platform::collections::HashSet;

use super::villager::Activity;
use super::{STEP, Settlement, TeamId};

/// How far an arrow flies, in cells.
const RANGE: i32 = 16;
/// Voxels per second.
const SPEED: f32 = 32.0;
const SECONDS_PER_SHOT: f32 = 2.5;
/// How high an arrow rises on its way, as a share of the distance.
const ARC: f32 = 0.15;

/// An arrow in the air. It follows whoever it was shot at.
pub(super) struct Arrow {
    from: Vec3,
    team: TeamId,
    enemy: u32,
    age: f32,
    /// How long the whole flight takes.
    seconds: f32,
}

impl Settlement {
    /// Whether someone stands guard on top of a wall, where nobody can hit them.
    pub fn is_on_wall(&self, v: &super::Villager) -> bool {
        let c = v.cell();
        v.soldier
            && v.post == Some(c)
            && matches!(v.activity, Activity::Idle | Activity::Patrol)
            && v.pos.y > self.world.walk(c).floor as f32 + 0.5
            && self.teams[v.team].posts.iter().any(|p| p.at == c)
    }

    /// Whether someone at one cell can shoot at another.
    pub(super) fn is_in_range(from: IVec2, to: IVec2) -> bool {
        (from - to).length_squared() <= RANGE * RANGE
    }

    /// Whether a team's arrows may hit someone. Unlike a spear, they do so on either side of the
    /// front line.
    fn is_target(&self, team: TeamId, enemy: usize) -> bool {
        let v = &self.villagers[enemy];
        v.team != team
            && v.activity != Activity::Flee
            && !self.is_haven(v.team, v.cell())
            && !self.is_on_wall(v)
    }

    /// Has everyone on a wall who is ready shoot at the nearest enemy that nobody has shot at yet.
    pub(super) fn shoot(&mut self) {
        let mut hunted: HashSet<u32> = self.arrows.iter().map(|a| a.enemy).collect();
        for team in 0..self.teams.len() {
            let archers: Vec<usize> = (0..self.villagers.len())
                .filter(|&i| {
                    let v = &self.villagers[i];
                    v.team == team && v.next_shot <= self.elapsed && self.is_on_wall(v)
                })
                .collect();
            if archers.is_empty() {
                continue;
            }
            let targets: Vec<usize> = (0..self.villagers.len())
                .filter(|&e| self.is_target(team, e))
                .collect();
            for i in archers {
                let me = self.villagers[i].cell();
                let far = |e: &usize| (self.villagers[*e].cell() - me).length_squared();
                let near = targets.iter().copied().filter(|&e| {
                    let v = &self.villagers[e];
                    Self::is_in_range(me, v.cell()) && !hunted.contains(&v.id)
                });
                let Some(e) = near.min_by_key(far) else {
                    continue;
                };
                let (enemy, at, goal) = {
                    let v = &self.villagers[e];
                    (v.id, v.cell(), v.pos)
                };
                hunted.insert(enemy);
                let v = &mut self.villagers[i];
                v.next_shot = self.elapsed + SECONDS_PER_SHOT;
                v.target = at;
                let from = v.pos + Vec3::Y * 1.4;
                self.arrows.push(Arrow {
                    from,
                    team,
                    enemy,
                    age: 0.0,
                    seconds: from.distance(goal) / SPEED,
                });
            }
        }
    }

    pub(super) fn tick_arrows(&mut self) {
        for mut arrow in std::mem::take(&mut self.arrows) {
            // It is lost if they died, ran away or got to safety first.
            let Some(e) = self.index_of(arrow.enemy) else {
                continue;
            };
            if !self.is_target(arrow.team, e) {
                continue;
            }
            arrow.age += STEP;
            if arrow.age < arrow.seconds {
                self.arrows.push(arrow);
            } else {
                self.hit(e);
            }
        }
    }

    /// Where each arrow is and which way it points, some seconds after the last step.
    pub fn arrows(&self, ahead: f32) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        self.arrows.iter().filter_map(move |a| {
            let way = self.villager(a.enemy)?.pos + Vec3::Y - a.from;
            let part = ((a.age + ahead) / a.seconds.max(STEP)).min(1.0);
            let rise = way.length() * ARC * 4.0;
            let at = a.from + way * part + Vec3::Y * rise * part * (1.0 - part);
            let heading = way + Vec3::Y * rise * (1.0 - 2.0 * part);
            Some((at, heading.normalize_or(Vec3::Z)))
        })
    }
}
