//! How the computer attacks. It leads its soldiers with the red rally line, exactly as the player
//! does: they gather some way off, move up to a building or a gate, burn it, move on to the next,
//! and go home when too many are lost or time is up.

use bevy::math::{IVec2, Vec2};
use bevy::platform::collections::HashSet;

use super::blueprint::SiteKind;
use super::plan::{Tool, stamp};
use super::rally::keep_apart;
use super::rival::SOLDIERS;
use super::villager::Activity;
use super::voxel::Voxel;
use super::{STEP, Settlement, TeamId, Villager};

/// Seconds from one attack to the next when attacks are at 0 and at 100 percent. In between it is
/// in proportion.
const LONGEST_PEACE: f32 = 480.0;
const SHORTEST_PEACE: f32 = 120.0;
/// The first attack comes after this share of that, once there are soldiers.
const FIRST_WAIT: f32 = 0.25;
/// Percentage of the people who serve during an attack at 100 percent, on top of the usual share.
const LEVY: u32 = 30;
/// How long they go on serving afterwards, so that nobody goes to work beside the enemy's town.
const SECONDS_TO_GET_HOME: f32 = 75.0;
/// Soldiers in the first attack at most, how many more may join each later one, and the fewest
/// worth sending.
const FIRST_WAVE: usize = 4;
const MORE_EACH_WAVE: usize = 2;
const FEWEST: usize = 2;
/// How far from the target they gather, and how far from it they stand to burn it, in cells.
const GATHERS_AT: f32 = 45.0;
const STANDS_AT: f32 = 12.0;
/// Nobody lines up closer to the target than this.
const KEEPS_OFF: f32 = 8.0;
/// How far from the middle of the line to look for places in it.
const SPREAD: i32 = 14;
/// Fields count as this much further away than they are.
const FIELD_HANDICAP: f32 = 20.0;
const LONGEST_GATHERING: f32 = 150.0;
const LONGEST_SIEGE: f32 = 90.0;
/// How long the first attack lasts once they move up, how much longer each later one, and the most.
const FIRST_ATTACK: f32 = 75.0;
const LONGER_EACH_WAVE: f32 = 45.0;
const LONGEST_ATTACK: f32 = 300.0;
const SECONDS_BETWEEN_ORDERS: f32 = 1.0;
/// If an attack cannot begin, this is how long it is put off.
const PUT_OFF: f32 = 20.0;

/// What the computer keeps in mind about attacks.
#[derive(Debug, Default)]
pub(super) struct War {
    /// Seconds with soldiers and without an attack.
    peace: f32,
    waves: usize,
    /// Whether more people serve than usual.
    levied: bool,
    attack: Option<Attack>,
}

#[derive(Debug)]
struct Attack {
    /// The part of the enemy's town they are after.
    goal: IVec2,
    /// What they have been after already.
    tried: Vec<IVec2>,
    /// How many set out, or none while they still gather.
    sent: Option<usize>,
    /// When to stop waiting for the others, or for the target to burn down.
    until: f32,
    ends: f32,
    /// How many seconds they fight.
    lasts: f32,
    next_order: f32,
}

impl Settlement {
    /// Soldiers a town has sent out to attack, or is gathering to.
    pub fn attackers(&self, team: TeamId) -> usize {
        let brain = self.teams[team].brain.as_ref();
        if brain.is_some_and(|b| b.war.attack.is_some()) {
            self.teams[team].rally.len()
        } else {
            0
        }
    }

    /// Those who hold the line or are on their way to it.
    fn in_line(&self, team: TeamId) -> impl Iterator<Item = &Villager> {
        self.people(team)
            .filter(|v| v.rally.is_some() && v.activity != Activity::Flee)
    }

    pub(super) fn tick_war(&mut self, team: TeamId) {
        let Some(brain) = &mut self.teams[team].brain else {
            return;
        };
        let mut war = std::mem::take(&mut brain.war);
        if let Some(attack) = &mut war.attack {
            if self.attacks == 0 || !self.lead(team, attack) {
                self.wipe_line(team);
                war.attack = None;
                war.waves += 1;
                war.peace = 0.0;
            }
        } else if self.has_walls(team) {
            war.peace += STEP;
            if war.levied && war.peace > SECONDS_TO_GET_HOME {
                war.levied = false;
                self.teams[team].soldier_share = SOLDIERS;
            }
            let eager = self.attacks.min(100) as f32 / 100.0;
            let mut wait = LONGEST_PEACE + (SHORTEST_PEACE - LONGEST_PEACE) * eager;
            if war.waves == 0 {
                wait *= FIRST_WAIT;
            }
            if self.attacks > 0 && war.peace >= wait {
                war.attack = self.begin_attack(team, war.waves);
                if war.attack.is_some() {
                    war.levied = true;
                } else {
                    war.peace = wait - PUT_OFF;
                }
            }
        }
        if let Some(brain) = &mut self.teams[team].brain {
            brain.war = war;
        }
    }

    /// Calls people up and has them gather some way from the nearest target.
    fn begin_attack(&mut self, team: TeamId, waves: usize) -> Option<Attack> {
        let scout = self.people(team).find(|v| v.soldier)?.id;
        let usual = self.teams[team].soldier_share;
        self.teams[team].soldier_share = SOLDIERS + self.attacks.min(100) * LEVY / 100;
        // A quarter stays to guard the town.
        let ready = self.soldiers_wanted(team).div_ceil(4) * 3;
        let ready = ready.min(self.soldiers_wanted(team));
        let size = ready.min(FIRST_WAVE + MORE_EACH_WAVE * waves);
        let scout = self.index_of(scout)?;
        let target = self.next_target(team, scout, size, &[]);
        let Some((goal, line)) = target.filter(|_| size >= FEWEST) else {
            self.teams[team].soldier_share = usual;
            return None;
        };
        let home = self.teams[team].hearth;
        let camp = self.places(scout, goal, home, GATHERS_AT, size);
        self.draw_line(team, if camp.len() < size { &line } else { &camp });
        Some(Attack {
            goal,
            tried: Vec::new(),
            sent: None,
            until: self.elapsed + LONGEST_GATHERING,
            ends: f32::MAX,
            lasts: (FIRST_ATTACK + LONGER_EACH_WAVE * waves as f32).min(LONGEST_ATTACK),
            next_order: 0.0,
        })
    }

    /// Gives the next order of an attack. Returns false once it is over.
    fn lead(&mut self, team: TeamId, attack: &mut Attack) -> bool {
        if self.elapsed < attack.next_order {
            return true;
        }
        if attack.sent.is_some() {
            // Every step, or others from home would take the place of those who fell or ran.
            self.close_ranks(team);
        }
        let Some(sent) = attack.sent else {
            attack.next_order = self.elapsed + SECONDS_BETWEEN_ORDERS;
            let there = |v: &&Villager| {
                let near = |at: IVec2| (at - v.cell()).abs().max_element() <= 3;
                v.rally.is_some_and(near)
            };
            let arrived = self.in_line(team).filter(there).count();
            if arrived < self.teams[team].rally.len() && self.elapsed < attack.until {
                return true;
            }
            let size = self.in_line(team).count();
            attack.sent = Some(size);
            attack.ends = self.elapsed + attack.lasts;
            return size >= FEWEST && self.move_up(team, attack);
        };
        if self.in_line(team).count() * 2 < sent.max(2) || self.elapsed > attack.ends {
            return false;
        }
        // Looking through the whole blueprint every step would be a waste.
        let due = (self.elapsed / SECONDS_BETWEEN_ORDERS) as u32
            != ((self.elapsed - STEP) / SECONDS_BETWEEN_ORDERS) as u32;
        if !due || self.elapsed < attack.until && self.still_burns(attack.goal) {
            return true;
        }
        attack.tried.push(attack.goal);
        self.move_up(team, attack)
    }

    /// Moves the line up to the nearest target that has not been tried yet.
    fn move_up(&mut self, team: TeamId, attack: &mut Attack) -> bool {
        let size = self.in_line(team).count();
        let Some(first) = self.in_line(team).next().map(|v| v.id) else {
            return false;
        };
        let Some(scout) = self.index_of(first) else {
            return false;
        };
        let Some((goal, line)) = self.next_target(team, scout, size, &attack.tried) else {
            return false;
        };
        self.draw_line(team, &line);
        attack.goal = goal;
        attack.until = self.elapsed + LONGEST_SIEGE;
        // Gives them a moment to take their new places.
        attack.next_order = self.elapsed + SECONDS_BETWEEN_ORDERS;
        true
    }

    /// Rubs out the places that nobody holds any more.
    fn close_ranks(&mut self, team: TeamId) {
        let held: HashSet<IVec2> = self.in_line(team).filter_map(|v| v.rally).collect();
        let spots = self.teams[team].rally.iter().map(|s| s.at);
        let empty: Vec<IVec2> = spots.filter(|c| !held.contains(c)).collect();
        for c in empty {
            self.erase_rally(team, c, 1);
        }
    }

    fn wipe_line(&mut self, team: TeamId) {
        let old: Vec<IVec2> = self.teams[team].rally.iter().map(|s| s.at).collect();
        for c in old {
            self.erase_rally(team, c, 1);
        }
    }

    fn draw_line(&mut self, team: TeamId, line: &[IVec2]) {
        self.wipe_line(team);
        for c in line {
            self.paint(team, Tool::Rally, *c, 1);
        }
    }

    /// Finished buildings and gates that can still burn.
    fn standing_timber(&self) -> HashSet<usize> {
        let parts = self.blueprint.parts.iter().filter(|(at, part)| {
            part.voxel.tinder() > 0.0
                && self.world.get(**at) == part.voxel
                && (part.voxel == Voxel::Door || !self.is_wall(part.site))
        });
        parts.map(|(_, part)| part.site).collect()
    }

    fn still_burns(&self, goal: IVec2) -> bool {
        let standing = self.standing_timber();
        standing.iter().any(|s| self.marks(*s).contains(&goal))
    }

    /// The nearest building or gate of another town that soldiers can get close enough to, and where
    /// they stand to burn it. What is behind a shut gate has to wait until that is down, unless it
    /// can be hit over the wall.
    fn next_target(
        &self,
        team: TeamId,
        scout: usize,
        size: usize,
        tried: &[IVec2],
    ) -> Option<(IVec2, Vec<IVec2>)> {
        let from = self.villagers[scout].cell();
        let standing = self.standing_timber();
        let mut goals: Vec<(f32, IVec2)> = Vec::new();
        for (i, s) in self.blueprint.sites.iter().enumerate() {
            let marks = self.marks(i);
            if s.team == team || !standing.contains(&i) || marks.iter().any(|c| tried.contains(c)) {
                continue;
            }
            let near = marks
                .iter()
                .min_by_key(|c| ((**c - from).length_squared(), c.y, c.x));
            let Some(&goal) = near else { continue };
            let handicap = if s.kind == SiteKind::Farm {
                FIELD_HANDICAP
            } else {
                0.0
            };
            goals.push(((goal - from).as_vec2().length() + handicap, goal));
        }
        goals.sort_by(|a, b| {
            let cell = |c: IVec2| (c.y, c.x);
            a.0.total_cmp(&b.0).then(cell(a.1).cmp(&cell(b.1)))
        });
        goals.into_iter().find_map(|(_, goal)| {
            let line = self.places(scout, goal, from, STANDS_AT, size);
            (line.len() >= size).then_some((goal, line))
        })
    }

    /// Places in a loose line, this far from a target and on the side that somebody comes from.
    fn places(&self, scout: usize, goal: IVec2, from: IVec2, far: f32, size: usize) -> Vec<IVec2> {
        let team = self.villagers[scout].team;
        let way = (from - goal).as_vec2().normalize_or(Vec2::X);
        let middle = goal + (way * far).round().as_ivec2();
        let mut spots: Vec<(f32, IVec2)> = stamp(middle, SPREAD * 2 + 1)
            .into_iter()
            .filter(|c| {
                (c.x + c.y) % 2 == 0
                    && (*c - goal).as_vec2().length() >= KEEPS_OFF
                    && self.can_rally(team, *c)
                    && self.can_reach(scout, *c, 0)
            })
            .map(|c| {
                let d = (c - middle).as_vec2();
                (d.dot(way).powi(2) * 9.0 + d.perp_dot(way).powi(2), c)
            })
            .collect();
        spots.sort_by(|a, b| {
            let cell = |c: IVec2| (c.y, c.x);
            a.0.total_cmp(&b.0).then(cell(a.1).cmp(&cell(b.1)))
        });
        let mut places: Vec<IVec2> = spots.into_iter().map(|(_, c)| c).collect();
        keep_apart(&mut places, &mut Vec::new(), size);
        places
    }
}
