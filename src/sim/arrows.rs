//! Arrows: soldiers on a wall, and with any aggression those on the ground too, shoot at anyone from
//! another town in range. Burning ones are for buildings, picked in `raid`.

use bevy::math::{IVec2, IVec3, Vec3};
use bevy::platform::collections::HashSet;

use super::blueprint::cell_of;
use super::raid::Target;
use super::villager::Activity;
use super::{STEP, Settlement, TeamId};

/// How far an arrow flies, in cells, before the soldiers' aggression is added.
const RANGE: i32 = 16;
/// Voxels per second.
const SPEED: f32 = 32.0;
const SECONDS_PER_SHOT: f32 = 2.5;
/// How high an arrow rises on its way, as a share of the distance.
const ARC: f32 = 0.15;
/// The chance that the battlements stop an arrow meant for a soldier on a wall.
const COVER: f32 = 0.5;
/// How likely a soldier is to pick each of these when all are in range: other soldiers most of all,
/// then villagers, who put fires out, and doors in gates, which let them in, and then buildings and
/// fields.
const ODDS_SOLDIER: f32 = 6.0;
const ODDS_VILLAGER: f32 = 3.0;
const ODDS_GATE: f32 = 3.0;
const ODDS_BUILDING: f32 = 1.0;

/// What an arrow was shot at.
#[derive(Clone, Copy)]
enum Mark {
    /// Someone, whom it follows.
    Person(u32),
    /// Part of a building, which it sets alight.
    Timber(IVec3),
}

/// An arrow in the air.
pub(super) struct Arrow {
    from: Vec3,
    team: TeamId,
    /// Whether it was shot from the top of a wall.
    from_wall: bool,
    mark: Mark,
    age: f32,
    /// How long the whole flight takes.
    seconds: f32,
}

impl Settlement {
    /// Whether a soldier is up on a wall of their own, where only arrows from other walls and
    /// enemies who have climbed up can hit them.
    pub fn is_on_wall(&self, v: &super::Villager) -> bool {
        v.soldier
            && self.is_on_top(v, v.team)
            && matches!(
                v.activity,
                Activity::Idle | Activity::Patrol | Activity::Attack { .. }
            )
    }

    fn is_on_top(&self, v: &super::Villager, owner: TeamId) -> bool {
        let c = v.cell();
        self.world.wall_owner(c) == Some(owner) && v.pos.y > self.world.walk(c).floor as f32 + 0.5
    }

    /// Whether an enemy is on top of one of a team's walls, where it takes spears to fight them.
    pub(super) fn has_stormed(&self, team: TeamId, enemy: usize) -> bool {
        let v = &self.villagers[enemy];
        v.team != team && self.is_on_top(v, team)
    }

    /// How far arrows fly, in cells. It grows with the aggression, so that soldiers can hit
    /// everything they are meant to attack without crossing the front line.
    pub(super) fn reach(&self, team: TeamId) -> i32 {
        RANGE + self.teams[team].aggression as i32
    }

    /// Whether an arrow shot at one cell flies as far as another.
    pub(super) fn is_in_range(&self, team: TeamId, from: IVec2, to: IVec2) -> bool {
        (from - to).length_squared() <= self.reach(team).pow(2)
    }

    /// Whether a team's arrows may hit someone. Unlike a spear, they do so on either side of the
    /// front line. Soldiers on a wall are only hit from another.
    fn is_target(&self, team: TeamId, enemy: usize, from_wall: bool) -> bool {
        let v = &self.villagers[enemy];
        if v.team == team || v.activity == Activity::Flee {
            return false;
        }
        from_wall || !self.is_on_wall(v)
    }

    /// Has every soldier who is ready shoot at an enemy that nobody has shot at yet. Whoever is after
    /// a soldier comes first, and otherwise it is a matter of luck. Some leave people alone, to shoot
    /// at one of their team's `targets` instead.
    pub(super) fn shoot(&mut self, targets: &[Vec<Target>]) {
        let mut hunted: HashSet<u32> = HashSet::default();
        for arrow in &self.arrows {
            if let Mark::Person(enemy) = arrow.mark {
                hunted.insert(enemy);
            }
        }
        for (team, targets) in targets.iter().enumerate() {
            let archers: Vec<usize> = (0..self.villagers.len())
                .filter(|&i| {
                    let v = &self.villagers[i];
                    v.team == team
                        && v.next_shot <= self.elapsed
                        && (self.is_on_wall(v)
                            || self.teams[team].aggression > 0 && self.stands_ready(v))
                })
                .collect();
            if archers.is_empty() {
                continue;
            }
            let enemies: Vec<usize> = (0..self.villagers.len())
                .filter(|&e| self.is_target(team, e, true))
                .collect();
            for i in archers {
                let me = self.villagers[i].cell();
                let from_wall = self.is_on_wall(&self.villagers[i]);
                let far = |e: &usize| (self.villagers[*e].cell() - me).length_squared();
                let near = enemies.iter().copied().filter(|&e| {
                    let v = &self.villagers[e];
                    !hunted.contains(&v.id)
                        && !self.has_stormed(team, e)
                        && self.is_target(team, e, from_wall)
                        && self.is_in_range(team, me, v.cell())
                });
                let near: Vec<usize> = near.collect();
                let nearest = |wanted: &dyn Fn(usize) -> bool| {
                    near.iter().copied().filter(|e| wanted(*e)).min_by_key(far)
                };
                let threat = nearest(&|e| self.threatens(team, e));
                let soldier = nearest(&|e| self.villagers[e].soldier);
                let villager = nearest(&|e| !self.villagers[e].soldier);
                // Gates come first in the list, and are shot at first too.
                let tempted = targets
                    .iter()
                    .find(|t| self.is_near_any(team, &[me], self.marks(t.site)));
                let mut odds = vec![(soldier, ODDS_SOLDIER), (villager, ODDS_VILLAGER)];
                odds.retain(|(e, _)| e.is_some());
                if let Some(t) = tempted {
                    let share = if t.is_gate { ODDS_GATE } else { ODDS_BUILDING };
                    odds.push((None, share));
                }
                let choice = match (threat, &odds[..]) {
                    (Some(e), _) => Some(e),
                    (None, []) => None,
                    (None, [(only, _)]) => *only,
                    (None, _) => {
                        let mut luck = self.rng.unit() * odds.iter().map(|o| o.1).sum::<f32>();
                        let pick = odds.iter().find(|(_, share)| {
                            luck -= share;
                            luck < 0.0
                        });
                        pick.or(odds.first()).and_then(|(e, _)| *e)
                    }
                };
                let Some(e) = choice else {
                    continue;
                };
                hunted.insert(self.villagers[e].id);
                self.shoot_at(i, e);
            }
        }
    }

    fn shoot_at(&mut self, i: usize, enemy: usize) {
        let e = &self.villagers[enemy];
        let (id, at, goal) = (e.id, e.cell(), e.pos);
        self.loose(i, at, Mark::Person(id), goal);
    }

    /// Shoots at someone past the front line from this side of it, after walking up to it if need
    /// be.
    pub(super) fn snipe(&mut self, i: usize, enemy: usize) {
        let (team, me) = (self.villagers[i].team, self.villagers[i].cell());
        let at = self.villagers[enemy].cell();
        // If the line has moved past them, they fall back first.
        let astray = self.plan.front.is_off_limits(team, me);
        if !astray && self.is_in_range(team, me, at) {
            self.villagers[i].face(at);
            if self.villagers[i].next_shot <= self.elapsed {
                self.shoot_at(i, enemy);
            }
        } else if self.walk_up(i, at, self.reach(team)) {
            // They will have moved by then, so look again half way.
            self.villagers[i].shorten_route();
        } else {
            self.villagers[i].drop_everything();
        }
    }

    /// Shoots a burning arrow at a voxel.
    pub(super) fn shoot_fire(&mut self, i: usize, timber: IVec3) {
        self.loose(i, cell_of(timber), Mark::Timber(timber), timber.as_vec3());
    }

    /// Whether a burning arrow is on its way to a part of the blueprint.
    pub(super) fn is_torched(&self, site: usize) -> bool {
        self.arrows.iter().any(|a| match a.mark {
            Mark::Timber(p) => match self.blueprint.parts.get(&p) {
                Some(part) => part.site == site,
                None => self.blueprint.sites[site].cells.contains(&cell_of(p)),
            },
            Mark::Person(_) => false,
        })
    }

    fn loose(&mut self, i: usize, at: IVec2, mark: Mark, goal: Vec3) {
        let from_wall = self.is_on_wall(&self.villagers[i]);
        let v = &mut self.villagers[i];
        v.next_shot = self.elapsed + SECONDS_PER_SHOT;
        v.target = at;
        let from = v.pos + Vec3::Y * 1.4;
        self.arrows.push(Arrow {
            from,
            team: v.team,
            from_wall,
            mark,
            age: 0.0,
            seconds: from.distance(goal) / SPEED,
        });
    }

    pub(super) fn tick_arrows(&mut self) {
        for mut arrow in std::mem::take(&mut self.arrows) {
            // It is lost if they died, ran away or got to safety first.
            if let Mark::Person(enemy) = arrow.mark
                && !self
                    .index_of(enemy)
                    .is_some_and(|e| self.is_target(arrow.team, e, arrow.from_wall))
            {
                continue;
            }
            arrow.age += STEP;
            if arrow.age < arrow.seconds {
                self.arrows.push(arrow);
                continue;
            }
            match arrow.mark {
                Mark::Person(enemy) => {
                    let Some(e) = self.index_of(enemy) else {
                        continue;
                    };
                    let covered = self.is_on_wall(&self.villagers[e]);
                    if !(covered && self.rng.chance(COVER)) {
                        self.hit(e);
                    }
                }
                Mark::Timber(p) if self.world.get(p).tinder() > 0.0 => {
                    self.torched.insert(cell_of(p), self.elapsed);
                    self.light(p);
                }
                Mark::Timber(_) => {}
            }
        }
    }

    /// Where each arrow is, which way it points and whether it burns, some seconds after the last
    /// step.
    pub fn arrows(&self, ahead: f32) -> impl Iterator<Item = (Vec3, Vec3, bool)> + '_ {
        self.arrows.iter().filter_map(move |a| {
            let (goal, burns) = match a.mark {
                Mark::Person(enemy) => (self.villager(enemy)?.pos + Vec3::Y, false),
                Mark::Timber(p) => (p.as_vec3() + 0.5, true),
            };
            let way = goal - a.from;
            let part = ((a.age + ahead) / a.seconds.max(STEP)).min(1.0);
            let rise = way.length() * ARC * 4.0;
            let at = a.from + way * part + Vec3::Y * rise * part * (1.0 - part);
            let heading = way + Vec3::Y * rise * (1.0 - 2.0 * part);
            Some((at, heading.normalize_or(Vec3::Z), burns))
        })
    }
}
