//! Fighting: soldiers go after anyone from another town on their own side of the front line, shoot at
//! those a little way past it, and clear away what the other town has painted near them but not built yet.

use bevy::math::IVec2;
use bevy::platform::collections::{HashMap, HashSet};

use super::blueprint::{SiteKind, cell_of};
use super::villager::Activity;
use super::{STEP, Settlement, TeamId};

const SECONDS_BETWEEN_LOOKS: f32 = 0.5;
/// Soldiers who go after the same person.
const GANG: usize = 2;
/// How far a spear reaches, in cells.
const SPEAR: i32 = 2;
const SECONDS_PER_BLOW: f32 = 0.8;
/// The chance that a blow kills. Whoever survives one runs home.
const DEADLY: f32 = 0.5;
/// A soldier this near to a site that nobody has begun to build erases it.
const CLEARS: i32 = 10;
/// A home or storage that soldiers burn down is a ruin once this share of what burns is gone.
const RUINED: f32 = 0.75;
/// How many seconds a building past the line counts as hit by a burning arrow.
const SMOULDERS: f32 = 120.0;
/// Nobody is attacked, or has plans erased, this near to their own hearth, wherever the line is, so that a town which
/// has lost all its land can still begin again.
const HAVEN: i32 = 32;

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
        let reach = self.aggression as i32;
        self.is_haven(team, c)
            || !self.is_over_the_line(team, c)
                && (reach == 0 || !self.plan.front.is_within(c, reach))
    }

    /// Whether a team's soldiers attack whatever is at a cell because of their aggression: on their
    /// own side, or not too far past the front line.
    pub(super) fn is_hunted(&self, team: TeamId, c: IVec2) -> bool {
        let reach = self.aggression as i32;
        reach > 0 && (!self.is_across(team, c) || self.plan.front.is_within(c, reach))
    }

    pub(super) fn is_haven(&self, team: TeamId, c: IVec2) -> bool {
        (c - self.teams[team].hearth).abs().max_element() <= HAVEN
    }

    pub(super) fn tick_combat(&mut self) {
        self.until_look -= STEP;
        if self.until_look > 0.0 || self.teams.len() < 2 {
            return;
        }
        self.until_look = SECONDS_BETWEEN_LOOKS;
        self.shoot();
        // Buildings go first, or people about past the line would keep every soldier busy.
        self.raid();
        self.call_to_arms();
        self.clear_zones();
    }

    /// Whether soldiers of a team may attack someone. People who are running away are let go.
    fn is_fair_game(&self, team: TeamId, enemy: usize) -> bool {
        let v = &self.villagers[enemy];
        let intrudes = || {
            let c = v.cell();
            !self.is_haven(v.team, c)
                && (!self.is_over_the_line(team, c) || self.is_hunted(team, c))
        };
        v.team != team
            && v.activity != Activity::Flee
            && (self.threatens(team, enemy) || intrudes())
            && !self.is_on_wall(v)
    }

    /// Whether someone is after a soldier of this team, who may then fight back anywhere.
    fn threatens(&self, team: TeamId, enemy: usize) -> bool {
        let Activity::Attack { enemy: victim } = self.villagers[enemy].activity else {
            return false;
        };
        self.villager(victim)
            .is_some_and(|v| v.team == team && v.soldier)
    }

    /// Sends the nearest soldiers after each intruder, and calls off those whose enemy got away.
    fn call_to_arms(&mut self) {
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
                let from_afar = self.is_sniped(team, at);
                let sent = gangs.get(&(team, enemy)).copied().unwrap_or(0);
                for _ in sent..GANG {
                    let ready = free.iter().copied().filter(|&i| {
                        let v = &self.villagers[i];
                        // Those across the line defend only themselves and the wall they are on,
                        // and nobody else crosses the line to help them.
                        let meets = (threat || !self.is_over_the_line(team, v.cell()))
                            && self.is_across(team, v.cell()) == across
                            && (!across || (v.cell() - at).abs().max_element() <= CLEARS);
                        let snipes = from_afar
                            && !matches!(v.activity, Activity::Raid { .. })
                            && !self.plan.front.is_off_limits(team, v.cell());
                        // Whoever can shoot them stays up on the wall.
                        (meets || snipes)
                            && !(self.can_shoot(team, v.cell(), at) && self.is_on_wall(v))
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
        // Whoever is across the line already, on the way to a wall, fights those close by there.
        let near = if self.plan.front.is_off_limits(team, me) {
            CLEARS
        } else {
            SPEAR
        };
        if (at - me).abs().max_element() > near && self.is_sniped(team, at) {
            self.snipe(i, e);
            return;
        }
        if (at - self.villagers[i].cell()).abs().max_element() > SPEAR {
            if self.send(i, at, 1) {
                // They will have moved by then, so look again half way.
                self.villagers[i].shorten_route();
            } else {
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
            .filter(|c| self.is_safe(team, *c))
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
        }
    }

    /// Takes someone off the map without counting them as killed.
    pub(super) fn send_away(&mut self, id: u32) {
        let Some(i) = self.index_of(id) else { return };
        self.abandon_work(i);
        self.villagers.remove(i);
        self.departed.insert(id);
    }

    /// Whether someone went away alive.
    pub fn has_departed(&self, id: u32) -> bool {
        self.departed.contains(&id)
    }

    /// Gives up every claim someone has, so that others can take over, and drops what they carry.
    fn abandon_work(&mut self, i: usize) {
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

    /// Erases the other town's sites near soldiers, unless something stands there already. Homes
    /// and storage that soldiers may burn down also go once most of what burns is gone.
    fn clear_zones(&mut self) {
        let now = self.elapsed;
        self.torched.retain(|_, hit| now - *hit < SMOULDERS);
        for team in 0..self.teams.len() {
            let guards: Vec<IVec2> = self
                .people(team)
                .filter(|v| v.soldier)
                .map(|v| v.cell())
                .filter(|c| !self.is_over_the_line(team, *c))
                .collect();
            if guards.is_empty() {
                continue;
            }
            let in_range = |c: &IVec2| guards.iter().any(|g| self.is_in_range(*g, *c));
            let watched = |c: &IVec2| {
                let near = |g: &IVec2| (*g - *c).abs().max_element() <= CLEARS;
                guards.iter().any(near)
            };
            let sites = self.blueprint.sites.iter().enumerate();
            let suspects: HashSet<usize> = sites
                .filter(|(_, s)| s.team != team && s.cells.iter().any(in_range))
                .map(|(i, _)| i)
                .collect();
            if suspects.is_empty() {
                continue;
            }
            let mut begun: HashSet<usize> = HashSet::default();
            // How much there should be of each site that burns, and how much there is.
            let mut timber: HashMap<usize, (usize, usize)> = HashMap::default();
            let mut built: HashSet<IVec2> = HashSet::default();
            for (&at, part) in &self.blueprint.parts {
                if suspects.contains(&part.site) && part.voxel.tinder() > 0.0 {
                    let (wanted, stands) = timber.entry(part.site).or_default();
                    *wanted += 1;
                    *stands += usize::from(self.world.get(at) == part.voxel);
                }
                if suspects.contains(&part.site)
                    && !part.voxel.is_air()
                    && self.world.get(at) == part.voxel
                    && self.world.natural(at) != part.voxel
                {
                    begun.insert(part.site);
                    built.insert(cell_of(at));
                }
            }
            let mut doomed: Vec<IVec2> = Vec::new();
            for &i in &suspects {
                let site = &self.blueprint.sites[i];
                // Streets join up into one long site, so those go bit by bit.
                if matches!(site.kind, SiteKind::Path | SiteKind::Garden) {
                    let cells = site.cells.iter().copied();
                    doomed.extend(cells.filter(|c| watched(c) && !built.contains(c)));
                    continue;
                }
                let (wanted, stands) = timber.get(&i).copied().unwrap_or_default();
                let is_ruin = matches!(site.kind, SiteKind::Home | SiteKind::Yard)
                    && stands as f32 <= wanted as f32 * (1.0 - RUINED)
                    && self.is_raidable(team, i)
                    // Past the line it takes a hit first, or plans would vanish from afar.
                    && (!self.is_across(team, self.work[i].middle)
                        || site.cells.iter().any(|c| self.torched.contains_key(c)));
                if begun.contains(&i) && is_ruin
                    || !begun.contains(&i) && site.cells.iter().any(watched)
                {
                    doomed.extend(&site.cells);
                }
            }
            // The foot of a tower may stand on ground that nobody painted.
            doomed.retain(|c| {
                let owner = self.plan.owner(*c);
                owner.is_some_and(|t| t != team && !self.is_haven(t, *c))
            });
            if !doomed.is_empty() {
                self.plan.clear(&doomed);
                self.replan = true;
            }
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
