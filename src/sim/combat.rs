//! Fighting: soldiers go after anyone from another town on their own side of the front line, shoot at
//! those a little way past it, and clear away what they have burnt down.

use bevy::math::IVec2;
use bevy::platform::collections::{HashMap, HashSet};

use super::plan::stamp;
use super::raid::Target;
use super::villager::Activity;
use super::{Ending, PLAYER, RIVAL, STEP, Settlement, TeamId};

const SECONDS_BETWEEN_LOOKS: f32 = 0.5;
/// Soldiers who go after the same person.
const GANG: usize = 2;
/// How far a spear reaches, in cells.
const SPEAR: i32 = 2;
/// Nobody can strike someone this much further up or down.
/// Towers are this much higher than the wall beside them, and do not get in the way.
const LEVEL: f32 = 4.5;
/// Nobody runs further than this, in cells, to get up on a wall. From its front it is a long way round.
const LONGEST_WAY_UP: usize = 30;
/// How many seconds soldiers leave someone alone whom they found no way to.
const GIVES_UP_FOR: f32 = 10.0;
const SECONDS_PER_BLOW: f32 = 0.8;
/// The chance that a blow kills. Whoever survives one runs home.
const DEADLY: f32 = 0.5;
/// How far soldiers across the front line go to meet an enemy, in cells.
const MEETS: i32 = 10;
/// What soldiers burn down is a ruin once this share of what burns is gone.
const RUINED: f32 = 0.75;
/// How many seconds a building counts as hit by a burning arrow.
const SMOULDERS: f32 = 120.0;

impl Settlement {
    /// Whether a cell belongs to another town, by the front line or by a finished building there.
    pub(super) fn is_over_the_line(&self, team: TeamId, c: IVec2) -> bool {
        self.plan.front.side(c).is_some_and(|side| side != team)
    }

    /// Whether a cell is on another town's side of the front line, even if a team has a finished
    /// building there.
    pub(super) fn is_across(&self, team: TeamId, c: IVec2) -> bool {
        let side = self.plan.front.pull_side(c);
        side.is_some_and(|side| side != team)
    }

    /// Whether a team's people have nothing to fear from the other town's soldiers at a cell.
    pub(super) fn is_safe(&self, team: TeamId, c: IVec2) -> bool {
        let others = self.teams.iter().enumerate().filter(|(t, _)| *t != team);
        let reach = others.map(|(_, t)| t.aggression as i32).max().unwrap_or(0);
        !self.is_over_the_line(team, c) && (reach == 0 || !self.plan.front.is_within(c, reach))
    }

    /// Whether a team's soldiers attack whatever is at a cell because of their aggression: on their
    /// own side, or not too far past the front line.
    pub(super) fn is_hunted(&self, team: TeamId, c: IVec2) -> bool {
        let reach = self.teams[team].aggression as i32;
        reach > 0 && (!self.is_across(team, c) || self.plan.front.is_within(c, reach))
    }

    pub(super) fn tick_combat(&mut self) {
        self.until_look -= STEP;
        if self.until_look > 0.0 || self.teams.len() < 2 {
            return;
        }
        self.until_look = SECONDS_BETWEEN_LOOKS;
        let teams = 0..self.teams.len();
        let targets: Vec<Vec<Target>> = teams.map(|team| self.raid_targets(team)).collect();
        self.shoot(&targets);
        // Buildings go first, or people about past the line would keep every soldier busy.
        self.raid(targets);
        self.call_to_arms();
        self.clear_ruins();
    }

    /// Whether soldiers of a team may attack someone. People who are running away are let go.
    fn is_fair_game(&self, team: TeamId, enemy: usize) -> bool {
        let v = &self.villagers[enemy];
        let intrudes = || {
            let c = v.cell();
            !self.is_over_the_line(team, c)
                || self.is_hunted(team, c)
                || self.is_near_rally(team, c)
        };
        // Walls are stormed only from behind: on the soldiers' own side of the line, or by those who
        // line up there.
        let storms = || {
            let c = v.cell();
            !self.is_across(team, c) || self.is_near_rally(team, c)
        };
        v.team != team
            && v.activity != Activity::Flee
            && if self.is_on_wall(v) {
                storms()
            } else {
                self.threatens(team, enemy) || intrudes()
            }
    }

    /// Whether two people stand at about the same height, so that a spear can hit.
    fn is_level(&self, a: usize, b: usize) -> bool {
        (self.villagers[a].pos.y - self.villagers[b].pos.y).abs() < LEVEL
    }

    /// Whether someone is after a soldier of this team, who may then fight back anywhere.
    pub(super) fn threatens(&self, team: TeamId, enemy: usize) -> bool {
        let Activity::Attack { enemy: victim } = self.villagers[enemy].activity else {
            return false;
        };
        self.villager(victim)
            .is_some_and(|v| v.team == team && v.soldier)
    }

    /// Sends the nearest soldiers after each intruder, and calls off those whose enemy got away.
    fn call_to_arms(&mut self) {
        let now = self.elapsed;
        self.out_of_reach.retain(|_, until| *until > now);
        let mut gangs: HashMap<(TeamId, u32), usize> = HashMap::default();
        for i in 0..self.villagers.len() {
            let Activity::Attack { enemy } = self.villagers[i].activity else {
                continue;
            };
            let team = self.villagers[i].team;
            let enemy_at = self.index_of(enemy);
            if enemy_at.is_some_and(|e| self.is_fair_game(team, e)) {
                *gangs.entry((team, enemy)).or_default() += 1;
            } else {
                self.villagers[i].drop_everything();
            }
        }
        for team in 0..self.teams.len() {
            let mut free: Vec<usize> = (0..self.villagers.len())
                .filter(|&i| {
                    let v = &self.villagers[i];
                    v.team == team
                        && v.soldier
                        && matches!(
                            v.activity,
                            Activity::Idle | Activity::Patrol | Activity::Raid { .. }
                        )
                })
                .collect();
            for e in 0..self.villagers.len() {
                if free.is_empty() {
                    break;
                }
                if !self.is_fair_game(team, e) {
                    continue;
                }
                let (enemy, at) = (self.villagers[e].id, self.villagers[e].cell());
                let across = self.is_across(team, at);
                let threat = self.threatens(team, e);
                let up = self.is_on_wall(&self.villagers[e]);
                let from_afar = !up && self.is_sniped(team, at);
                let stormed = self.has_stormed(team, e);
                let sent = gangs.get(&(team, enemy)).copied().unwrap_or(0);
                for _ in sent..GANG {
                    let ready = free.iter().copied().filter(|&i| {
                        let v = &self.villagers[i];
                        // Those across the line defend only themselves and the wall they are on,
                        // and nobody else crosses the line to help them.
                        let guards = (threat || !self.plan.front.is_closed(team, v.cell(), true))
                            && self.is_across(team, v.cell()) == across
                            // A wall full of archers is no place to run to from far away.
                            && (!(across || up) || (v.cell() - at).abs().max_element() <= MEETS);
                        let meets = match v.rally {
                            Some(_) => self.lunges_at(v, at, threat),
                            None => guards,
                        } && self.can_reach(i, at, 1)
                            && !self.out_of_reach.contains_key(&(v.id, enemy));
                        let snipes = from_afar
                            && v.rally.is_none()
                            && !matches!(v.activity, Activity::Raid { .. })
                            && !self.plan.front.is_off_limits(team, v.cell());
                        // Whoever can shoot them stays up on the wall, until they are up there too.
                        (meets || snipes)
                            && !(!stormed
                                && self.is_in_range(team, v.cell(), at)
                                && self.is_on_wall(v))
                    });
                    let far = |i: &usize| (self.villagers[*i].cell() - at).length_squared();
                    let Some(i) = ready.min_by_key(far) else {
                        break;
                    };
                    free.retain(|f| *f != i);
                    self.villagers[i].drop_everything();
                    self.villagers[i].activity = Activity::Attack { enemy };
                }
            }
        }
    }

    /// Whether a team's soldiers attack people at a cell, but may not walk there.
    fn is_sniped(&self, team: TeamId, c: IVec2) -> bool {
        self.plan.front.is_off_limits(team, c) && self.is_hunted(team, c)
    }

    /// Runs up to an enemy and strikes, or shoots if they are past the front line.
    pub(super) fn attack(&mut self, i: usize, enemy: u32) {
        let team = self.villagers[i].team;
        let target = self.index_of(enemy);
        let Some(e) = target.filter(|e| self.is_fair_game(team, *e)) else {
            self.villagers[i].drop_everything();
            return;
        };
        let (me, at) = (self.villagers[i].cell(), self.villagers[e].cell());
        let lines_up = self.villagers[i].rally.is_some();
        if lines_up && !self.lunges_at(&self.villagers[i], at, self.threatens(team, e)) {
            self.villagers[i].drop_everything();
            return;
        }
        // Whoever is across the line already, on the way to a wall, fights those close by there.
        let near = if self.plan.front.is_off_limits(team, me) {
            MEETS
        } else {
            SPEAR
        };
        let up = self.is_on_wall(&self.villagers[e]);
        if !lines_up && !up && (at - me).abs().max_element() > near && self.is_sniped(team, at) {
            self.snipe(i, e);
            return;
        }
        let level = self.is_level(i, e);
        if (at - me).abs().max_element() > SPEAR || !level {
            // Those on a wall can only be reached from on top of it.
            if self.send(i, at, if up || !level { 0 } else { 1 })
                && !(up && self.villagers[i].steps_left() > LONGEST_WAY_UP)
            {
                // They will have moved by then, so look again half way.
                self.villagers[i].shorten_route();
            } else {
                if (at - me).abs().max_element() > SPEAR {
                    self.out_of_reach
                        .insert((self.villagers[i].id, enemy), self.elapsed + GIVES_UP_FOR);
                }
                self.villagers[i].drop_everything();
            }
            return;
        }
        if !self.villagers[i].work_at(at, SECONDS_PER_BLOW) {
            return;
        }
        self.hit(e);
        self.villagers[i].drop_everything();
    }

    /// Kills someone or sends them running.
    pub(super) fn hit(&mut self, i: usize) {
        if self.rng.chance(DEADLY) {
            self.dying.push(self.villagers[i].id);
        } else {
            self.flee(i);
        }
    }

    fn flee(&mut self, i: usize) {
        self.abandon_work(i);
        self.villagers[i].drop_everything();
        self.villagers[i].activity = Activity::Flee;
        let refuge = self.refuge(i);
        self.send(i, refuge, 2);
    }

    /// The nearest yard where a villager is safe.
    pub(super) fn refuge(&self, i: usize) -> IVec2 {
        let (team, from) = (self.villagers[i].team, self.villagers[i].cell());
        self.pile_cells(team)
            .filter(|c| self.is_safe(team, *c) && self.can_reach(i, *c, 2))
            .min_by_key(|c| (*c - from).length_squared())
            .unwrap_or(self.teams[team].hearth)
    }

    /// Takes away those who were killed during this step. Someone else can do what they had
    /// promised to do, but what they carried is lost.
    pub(super) fn bury(&mut self) {
        for id in std::mem::take(&mut self.dying) {
            let Some(i) = self.index_of(id) else { continue };
            self.abandon_work(i);
            self.teams[self.villagers[i].team].lost += 1;
            // Keeps the others in order, which `index_of` relies on.
            self.villagers.remove(i);
            self.settle_ending();
        }
    }

    /// Ends the game when the last person of a town has died.
    fn settle_ending(&mut self) {
        if self.ending.is_some() || self.teams.len() < 2 {
            return;
        }
        let mut teams = 0..self.teams.len();
        if let Some(loser) = teams.find(|t| self.population(*t) == 0) {
            let winner = if loser == PLAYER { RIVAL } else { PLAYER };
            self.ending = Some(Ending {
                winner,
                at: self.elapsed,
            });
        }
    }

    /// Gives up every claim someone has, so that others can take over, and drops what they carry.
    pub(super) fn abandon_work(&mut self, i: usize) {
        let activity = self.villagers[i].activity;
        if let Activity::Gather { deposit } = activity {
            let d = &mut self.world.deposits[deposit];
            d.claimed = d.claimed.saturating_sub(1);
        }
        let edits = std::mem::take(&mut self.villagers[i].edits);
        if !edits.is_empty() {
            // Puts what is missing back on the list of work.
            self.replan = true;
        }
        if matches!(activity, Activity::Fetch { .. }) {
            // The material is still in the yard.
            for e in &edits {
                if let Some(m) = e.voxel.material() {
                    self.villagers[i].put_aside(m, e);
                }
            }
            self.store_salvage(i);
        }
        for c in std::mem::take(&mut self.villagers[i].rows) {
            self.fields.release(c);
        }
        self.villagers[i].drop_load();
    }

    /// Erases homes, storage and fields that burning arrows have hit once most of what burns is gone, so
    /// that nobody rebuilds them. Soldiers erase nothing just by being near.
    fn clear_ruins(&mut self) {
        let now = self.elapsed;
        self.torched.retain(|_, hit| now - *hit < SMOULDERS);
        if self.torched.is_empty() {
            return;
        }
        // An arrow may have hit the eaves, which stick out.
        let hit = self.torched.keys().flat_map(|c| stamp(*c, 3));
        let hit: HashSet<IVec2> = hit.collect();
        let sites = self.blueprint.sites.iter().enumerate();
        let suspects: HashSet<usize> = sites
            .filter(|(_, s)| s.kind.is_raided() && s.cells.iter().any(|c| hit.contains(c)))
            .map(|(i, _)| i)
            .collect();
        // How much there should be of each site that burns, and how much there is.
        let mut timber: HashMap<usize, (usize, usize)> =
            suspects.iter().map(|i| (*i, (0, 0))).collect();
        for (&at, part) in &self.blueprint.parts {
            if suspects.contains(&part.site) && part.voxel.tinder() > 0.0 {
                let (wanted, stands) = timber.entry(part.site).or_default();
                *wanted += 1;
                *stands += usize::from(self.world.get(at) == part.voxel);
            }
        }
        let mut doomed: Vec<IVec2> = Vec::new();
        for (i, (wanted, stands)) in timber {
            let site = &self.blueprint.sites[i];
            // Of a field both the fence and the crops have to go. Bare beds have nothing to lose.
            let crops = site
                .cells
                .iter()
                .filter(|c| self.dry_crop(**c).is_some())
                .count();
            let is_left = |stands: usize, of: usize| stands as f32 > of as f32 * (1.0 - RUINED);
            if !is_left(stands, wanted) && !is_left(crops, site.cells.len()) {
                doomed.extend(&site.cells);
            }
        }
        if !doomed.is_empty() {
            self.plan.clear(&doomed);
            self.replan = true;
        }
    }

    /// Where someone is in the list of villagers, which is in order of their ids.
    pub(super) fn index_of(&self, id: u32) -> Option<usize> {
        self.villagers.binary_search_by_key(&id, |v| v.id).ok()
    }

    /// Someone by their id, or nobody if they have died.
    pub fn villager(&self, id: u32) -> Option<&super::Villager> {
        self.index_of(id).map(|i| &self.villagers[i])
    }
}
