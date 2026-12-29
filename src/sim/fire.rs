//! Fire: what burns, how it spreads, and the villagers who run for water.
//!
//! Every burning voxel tries to light its neighbours and now and then throws a spark downwind.
//! Stone never burns and stops sparks that fly below its top, so town walls work as firebreaks.

use std::collections::BTreeMap;

use super::maps::{HashMap, HashSet};
use bevy::math::{IVec2, IVec3, Vec2, ivec2, ivec3};

use super::blueprint::{Phase, SIDES, cell_of};
use super::plan::{Cell, stamp};
use super::rng::Rng;
use super::season::Season;
use super::villager::{Activity, has_room};
use super::voxel::{Material, Voxel};
use super::world::{SIZE, World, in_map};
use super::{STEP, Settlement, TeamId, all_cells};

/// Fire moves in beats, which spares the renderer.
const BEAT: f32 = 0.25;
/// Chance that a flame lights a neighbour it licks at, before tinder and weather.
const CATCHES: f32 = 0.55;
const LICKS_PER_BEAT: usize = 3;
/// Chance per beat that a flame throws a spark.
const SPARKS: f32 = 0.018;
/// More flames than this never burn at once.
const MOST_FLAMES: usize = 1500;
/// Seconds before a doused spot can burn again.
const STAYS_WET: f32 = 8.0;
/// How far from anything painted a fire may be before people let it burn.
const TOO_CLOSE: i32 = 8;
/// A bucket reaches flames this far from where it lands.
const SPLASH: i32 = 1;
const THROW: i32 = 3;
/// Firefighters take up room at the water or the flames once they are this few steps away. Those
/// further off do not, since the others will be gone by the time they arrive.
const CLOSE: usize = 6;
/// A fire goes unnoticed until it has burnt this long or grown this large.
const NOTICED_AFTER: f32 = 6.0;
const NOTICED_AT: usize = 30;
const SECONDS_BETWEEN_COLLAPSES: f32 = 4.0;
/// Chance of an accident in each season that can have one.
const ACCIDENT: f32 = 0.4;
/// Homes a town needs before their chimneys become a worry.
const HOMES_FOR_CHIMNEY_FIRE: usize = 3;

type Key = [i32; 3];

fn key(p: IVec3) -> Key {
    [p.y, p.z, p.x]
}

fn place(k: Key) -> IVec3 {
    ivec3(k[2], k[0], k[1])
}

#[derive(Clone, Copy, Debug)]
struct Flame {
    left: f32,
    /// The town it is close enough to for people to come and fight it.
    near: Option<TeamId>,
}

/// What one town has noticed.
#[derive(Clone, Copy, Debug, Default)]
struct Watch {
    /// Flames that endanger it.
    threats: usize,
    /// How long something has been burning near it.
    smoulder: f32,
    alarm: bool,
}

pub struct Fires {
    flames: BTreeMap<Key, Flame>,
    /// When doused ground dries out.
    wet: HashMap<IVec2, f32>,
    /// What is left of burnt trees.
    pub(super) stumps: HashSet<IVec3>,
    /// Sites that are burning right now. Nobody builds there.
    pub(super) hot: HashSet<usize>,
    /// Ground under buildings that lost something since the last check for loose parts.
    scorched: HashSet<IVec2>,
    /// Trees whose trunk has burnt since the last fire went out.
    felled: Vec<usize>,
    /// Whether something in the way of a plan burnt down.
    cleared: bool,
    /// One for each team.
    watch: Vec<Watch>,
    since_beat: f32,
    since_collapse: f32,
    /// Land beside open water, where buckets can be filled.
    shore: Vec<IVec2>,
    /// Whether fires start by themselves now and then.
    pub accidents: bool,
    season: Option<Season>,
    /// How the last accident began, and when.
    news: Option<(&'static str, f32)>,
    /// Voxels lost to fire so far.
    pub burnt: usize,
    rng: Rng,
}

impl Fires {
    pub(super) fn new(world: &World, seed: u64, teams: usize) -> Self {
        let beside_water = |c: &IVec2| {
            !world.is_water(*c)
                && SIDES
                    .iter()
                    .any(|s| in_map(*c + *s) && world.is_water(*c + *s))
        };
        Self {
            flames: BTreeMap::new(),
            wet: HashMap::default(),
            stumps: HashSet::default(),
            hot: HashSet::default(),
            scorched: HashSet::default(),
            felled: Vec::new(),
            cleared: false,
            watch: vec![Watch::default(); teams],
            since_beat: 0.0,
            since_collapse: 0.0,
            shore: all_cells().filter(beside_water).collect(),
            accidents: true,
            season: None,
            news: None,
            burnt: 0,
            rng: Rng::new(seed ^ 0xF17E),
        }
    }

    pub fn flames(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.flames.keys().map(|k| place(*k))
    }

    /// Whether something is neither burning already nor wet.
    pub(super) fn can_catch(&self, p: IVec3) -> bool {
        !self.flames.contains_key(&key(p)) && !self.wet.contains_key(&cell_of(p))
    }

    pub fn len(&self) -> usize {
        self.flames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flames.is_empty()
    }

    /// Whether a town has seen that it is in danger.
    pub fn is_alarm(&self, team: TeamId) -> bool {
        self.watch[team].alarm
    }
}

impl Settlement {
    /// The way the wind blows. It turns slowly.
    pub fn wind(&self) -> Vec2 {
        Vec2::from_angle(self.elapsed / 70.0 + 128.0)
    }

    /// How easily things catch at this time of year.
    fn dryness(&self) -> f32 {
        let today = self.calendar();
        let season = match today.season {
            Season::Spring => 0.75,
            Season::Summer => 1.0,
            Season::Autumn => 0.9,
            Season::Winter => 0.75,
        };
        season * (1.0 - 0.4 * today.snow())
    }

    /// How readily whatever stands here burns right now. Bare trees have no leaves to burn.
    fn tinder_at(&self, p: IVec3) -> f32 {
        match self.world.get(p) {
            Voxel::Leaves => Voxel::Leaves.tinder() * self.calendar().foliage(),
            v => v.tinder(),
        }
    }

    /// Lights whatever is on top of each cell under the brush. Bare grass flares up briefly.
    pub(super) fn set_alight(&mut self, cells: &[IVec2]) {
        for &c in cells {
            if let Some(p) = self.top_of(c, SIZE.y - 1, 0)
                && (self.tinder_at(p) > 0.0 || self.world.get(p) == Voxel::Grass)
            {
                self.fires.wet.swap_remove(&c);
                self.light(p);
            }
        }
    }

    /// The highest voxel in part of a column.
    fn top_of(&self, c: IVec2, from: i32, to: i32) -> Option<IVec3> {
        let column = (to..=from).rev().map(|y| ivec3(c.x, y, c.y));
        column.into_iter().find(|p| !self.world.get(*p).is_air())
    }

    pub(super) fn light(&mut self, p: IVec3) {
        let c = cell_of(p);
        let is_wet = self.fires.wet.contains_key(&c);
        if is_wet || self.fires.len() >= MOST_FLAMES || self.fires.flames.contains_key(&key(p)) {
            return;
        }
        let r = TOO_CLOSE / 2;
        let around = (-r..=r).flat_map(|x| (-r..=r).map(move |z| ivec2(x, z) * 2));
        let near = around
            .filter(|o| self.plan.get(c + *o) != Cell::Empty)
            .min_by_key(|o| o.length_squared())
            .and_then(|o| self.plan.owner(c + o));
        // Thin stuff flares up, and beams smoulder for a while.
        let lasts = match self.world.get(p) {
            Voxel::Grass => 3.0,
            Voxel::Trunk | Voxel::Timber | Voxel::StackWood => 11.0,
            v if v.is_crop() || matches!(v, Voxel::Leaves | Voxel::Needles) => 4.5,
            _ => 8.0,
        };
        let left = lasts * (0.7 + 0.6 * self.fires.rng.unit());
        self.fires.flames.insert(key(p), Flame { left, near });
    }

    pub(super) fn tick_fires(&mut self) {
        self.accidents();
        self.fires.since_beat += STEP;
        self.fires.since_collapse += STEP;
        if self.fires.since_beat < BEAT {
            return;
        }
        self.fires.since_beat = 0.0;
        let now = self.elapsed;
        self.fires.wet.retain(|_, until| *until > now);
        if !self.fires.is_empty() {
            self.burn();
        }
        if self.fires.is_empty() {
            // The last flame may have been put out since the last beat.
            self.fires.hot.clear();
            // Branches that were put out in time have nothing left to hang from.
            for id in std::mem::take(&mut self.fires.felled) {
                for (p, v) in self.world.deposits[id].voxels.clone() {
                    if self.world.deposits[id].loads == 0 && self.world.get(p) == v {
                        self.world.set(p, Voxel::Air);
                    }
                }
            }
        }
        let due = self.fires.is_empty() || self.fires.since_collapse >= SECONDS_BETWEEN_COLLAPSES;
        if due && (self.fires.cleared || !self.fires.scorched.is_empty()) {
            self.fires.since_collapse = 0.0;
            self.fires.cleared = false;
            self.collapse();
            self.replan = true;
        }
    }

    /// One beat of every flame.
    fn burn(&mut self) {
        let dryness = self.dryness();
        let wind = self.wind();
        let before: Vec<Key> = self.fires.flames.keys().copied().collect();
        for k in before {
            let p = place(k);
            let v = self.world.get(p);
            let Some(flame) = self.fires.flames.get_mut(&k) else {
                continue;
            };
            flame.left -= BEAT;
            let left = flame.left;
            if v.tinder() == 0.0 && v != Voxel::Grass {
                // Someone cut it down or cleared it away.
                self.fires.flames.remove(&k);
                continue;
            }
            for _ in 0..LICKS_PER_BEAT {
                let rng = &mut self.fires.rng;
                // Flames climb, so they reach further up than down.
                let q = p + ivec3(rng.range(-1, 1), rng.range(-1, 2), rng.range(-1, 1));
                let luck = rng.unit();
                if luck < self.tinder_at(q) * dryness * CATCHES {
                    self.light(q);
                }
            }
            if self.fires.rng.chance(SPARKS * dryness) {
                self.throw_spark(p, wind);
            }
            if left <= 0.0 {
                self.fires.flames.remove(&k);
                self.consume(p, v);
            }
        }
        self.look_out();
        self.fires.hot = self
            .fires
            .flames()
            .filter_map(|p| self.blueprint.parts.get(&p).map(|part| part.site))
            .collect();
    }

    fn throw_spark(&mut self, from: IVec3, wind: Vec2) {
        let rng = &mut self.fires.rng;
        let reach = 2.0 + rng.unit() * 5.0;
        let stray = Vec2::from_angle((rng.unit() - 0.5) * 2.4);
        let luck = rng.unit();
        let way = stray.rotate(wind);
        let mut c = cell_of(from);
        for i in 1..=reach as i32 {
            c = cell_of(from) + (way * i as f32).round().as_ivec2();
            let ahead = self.world.get(ivec3(c.x, from.y, c.y));
            if matches!(ahead, Voxel::Rampart | Voxel::Foundation | Voxel::Boulder) {
                return;
            }
        }
        if let Some(p) = self.top_of(c, from.y + 2, (from.y - 12).max(0))
            && luck < self.tinder_at(p)
        {
            self.light(p);
        }
    }

    /// Takes away a voxel that has burnt through.
    fn consume(&mut self, p: IVec3, v: Voxel) {
        let c = cell_of(p);
        match v {
            Voxel::Grass => return,
            Voxel::StackWood | Voxel::StackFood => {
                if let Some(team) = self.plan.last_owner(c) {
                    let stock = &mut self.teams[team].stock;
                    let pile = match v {
                        Voxel::StackWood => &mut stock.wood,
                        _ => &mut stock.food,
                    };
                    *pile = pile.saturating_sub(1);
                }
            }
            Voxel::Trunk => {
                let low = p.y <= self.world.ground(c) + 2;
                self.world
                    .set(p, if low { Voxel::Char } else { Voxel::Air });
                if low {
                    self.fires.stumps.insert(p);
                }
                self.lose_tree(c);
            }
            Voxel::Leaves | Voxel::Needles | Voxel::Branch => self.world.set(p, Voxel::Air),
            _ if v.is_crop() => self.lose_crop(c),
            _ => {
                // Some beams stay up as charred posts until they are cleared away.
                let post = v == Voxel::Timber && self.fires.rng.chance(0.4);
                self.world
                    .set(p, if post { Voxel::Char } else { Voxel::Air });
                self.fires.scorched.insert(c);
            }
        }
        self.fires.burnt += 1;
    }

    /// Once the trunk goes, so does the rest of the tree.
    fn lose_tree(&mut self, c: IVec2) {
        let mut trees = self.world.deposits.iter();
        let Some(id) =
            trees.position(|d| d.cell == c && d.loads > 0 && d.material == Material::Wood)
        else {
            return;
        };
        self.fires.felled.push(id);
        let tree = &mut self.world.deposits[id];
        tree.loads = 0;
        tree.regrow = 0.0;
        for (p, v) in tree.voxels.clone() {
            if self.world.get(p) != v {
                continue;
            }
            if self.tinder_at(p) > 0.0 && self.fires.len() < MOST_FLAMES {
                // Even wet wood comes down.
                self.fires.wet.swap_remove(&cell_of(p));
                self.light(p);
            } else {
                self.world.set(p, Voxel::Air);
            }
        }
        if self.work.iter().any(|w| w.blocked_by.contains(&id)) {
            self.fires.cleared = true;
        }
    }

    /// Brings down whatever a fire has left hanging in the air.
    fn collapse(&mut self) {
        let scorched = std::mem::take(&mut self.fires.scorched);
        let sites = self.blueprint.sites.iter().enumerate();
        let hit: HashSet<usize> = sites
            .filter(|(_, s)| s.cells.iter().any(|c| scorched.contains(c)))
            .map(|(i, _)| i)
            .collect();
        let parts = self.blueprint.parts.iter();
        let mut loose: HashSet<IVec3> = parts
            .filter(|(p, part)| {
                hit.contains(&part.site)
                    && part.phase >= Phase::Walls
                    && self.world.get(**p).is_solid()
            })
            .map(|(p, _)| *p)
            .collect();
        let mut held: Vec<IVec3> = loose
            .iter()
            .copied()
            .filter(|p| {
                let below = *p - IVec3::Y;
                !loose.contains(&below) && self.world.get(below).is_solid()
            })
            .collect();
        for p in &held {
            loose.swap_remove(p);
        }
        while let Some(p) = held.pop() {
            for i in 0..27 {
                let q = p + ivec3(i % 3 - 1, i / 9 - 1, i / 3 % 3 - 1);
                if loose.swap_remove(&q) {
                    held.push(q);
                }
            }
        }
        for p in loose {
            self.world.set(p, Voxel::Air);
            self.fires.burnt += 1;
        }
    }

    /// Lightning in the summer, and chimneys in the cold months.
    fn accidents(&mut self) {
        let season = self.calendar().season;
        if self.fires.season.replace(season) == Some(season) || !self.fires.accidents {
            return;
        }
        if season == Season::Spring || !self.fires.rng.chance(ACCIDENT) {
            return;
        }
        if season == Season::Summer {
            let near = |d: &&super::world::Deposit| {
                d.loads > 0
                    && d.material == Material::Wood
                    && self
                        .teams
                        .iter()
                        .any(|t| (d.cell - t.hearth).abs().max_element() < 80)
            };
            let trees: Vec<IVec2> = self
                .world
                .deposits
                .iter()
                .filter(near)
                .map(|d| d.cell)
                .collect();
            if let Some(&c) = self.fires.rng.pick(&trees) {
                self.set_alight(&stamp(c, 3));
                self.fires.news = Some(("Lightning struck a tree", self.elapsed));
            }
            return;
        }
        // Only homes with a finished roof keep a fire in.
        let homes: Vec<usize> = self
            .homes()
            .filter(|(i, _)| self.work[*i].edits.is_empty())
            .map(|(i, _)| i)
            .collect();
        if homes.len() < HOMES_FOR_CHIMNEY_FIRE {
            return;
        }
        let Some(&home) = self.fires.rng.pick(&homes) else {
            return;
        };
        let inner: Vec<IVec2> = self.blueprint.sites[home].cells.clone();
        let chimney = inner.into_iter().find(|c| {
            self.top_of(*c, SIZE.y - 1, 0)
                .is_some_and(|p| self.world.get(p) == Voxel::Chimney)
        });
        if let Some(c) = chimney {
            self.set_alight(&stamp(c, 3));
            self.fires.news = Some(("A chimney set a roof on fire", self.elapsed));
        }
    }

    /// What to tell the leader of a town about a fire, if there is one.
    pub fn fire_report(&self, team: TeamId) -> Option<String> {
        let rivals = (0..self.teams.len()).any(|t| t != team && self.fires.is_alarm(t));
        if self.fires.is_empty() {
            return None;
        }
        let cause = match self.fires.news {
            Some((news, at)) if self.elapsed - at < 40.0 => format!("{news}. "),
            _ => String::new(),
        };
        let crew = self.crew(team);
        Some(if self.fires.is_alarm(team) {
            format!("Fire! {cause}{crew} people fighting it")
        } else if rivals {
            format!("{cause}The rival town is fighting a fire")
        } else {
            format!("{cause}The woods are burning")
        })
    }

    /// People of one town who are carrying buckets.
    fn crew(&self, team: TeamId) -> usize {
        self.people(team).filter(|v| v.is_firefighter()).count()
    }

    /// Counts the flames that endanger each town, which notices when there are too many to miss.
    fn look_out(&mut self) {
        for team in 0..self.teams.len() {
            let flames = self.fires.flames.values();
            let threats = flames.filter(|f| f.near == Some(team)).count();
            let watch = &mut self.fires.watch[team];
            if threats == 0 {
                *watch = Watch::default();
                continue;
            }
            watch.threats = threats;
            watch.smoulder += BEAT;
            if !watch.alarm && (watch.smoulder >= NOTICED_AFTER || threats >= NOTICED_AT) {
                watch.alarm = true;
                self.raise_alarm(team);
            }
        }
    }

    /// Calls people off anything that can wait.
    fn raise_alarm(&mut self, team: TeamId) {
        for i in 0..self.villagers.len() {
            if self.villagers[i].team == team {
                self.call_off(i);
            }
        }
    }

    /// The flame that most needs another pair of hands.
    fn pick_flame(&self, i: usize) -> Option<IVec2> {
        let me = self.villagers[i].cell();
        let team = self.villagers[i].team;
        let others: Vec<IVec2> = self
            .villagers
            .iter()
            .enumerate()
            .filter(|(j, v)| *j != i && v.team == team && v.is_firefighter())
            .map(|(_, v)| v.target)
            .collect();
        let flames = self.fires.flames.iter();
        let flames = flames.filter(|(_, f)| f.near == Some(team));
        let mut cells: Vec<IVec2> = flames.map(|(k, _)| cell_of(place(*k))).collect();
        // Soldiers leave fires past the front line to others.
        let soldier = self.villagers[i].soldier;
        cells.retain(|c| !soldier || !self.plan.front.is_off_limits(team, *c));
        cells.sort_by_key(|c| (c.y, c.x));
        cells.dedup();
        let close = self.people(team).filter(|v| {
            v.id != self.villagers[i].id && v.activity == Activity::Douse && v.steps_left() <= CLOSE
        });
        let close: Vec<IVec2> = close.map(|v| v.target).collect();
        cells.retain(|c| has_room(&close, *c) && self.can_reach(i, *c, THROW));
        cells.into_iter().min_by_key(|c| {
            let covered = others
                .iter()
                .filter(|o| (**o - *c).abs().max_element() <= SPLASH)
                .count() as i32;
            (*c - me).abs().max_element() + covered * 10
        })
    }

    /// Joins the bucket brigade if the town needs it.
    pub(super) fn take_fire_work(&mut self, i: usize) -> bool {
        let team = self.villagers[i].team;
        if !self.fires.is_alarm(team) {
            return false;
        }
        let threats = self.fires.watch[team].threats;
        let wanted = (4 + threats / 3).min((self.population(team) * 3).div_ceil(4));
        if self.crew(team) >= wanted {
            return false;
        }
        let Some(target) = self.pick_flame(i) else {
            return false;
        };
        self.fetch_water(i, target)
    }

    /// Sets off for the best water with room beside it. Returns false if there is none.
    fn fetch_water(&mut self, i: usize, target: IVec2) -> bool {
        let me = self.villagers[i].cell();
        let team = self.villagers[i].team;
        let soldier = self.villagers[i].soldier;
        let wells = self.blueprint.wells.iter().copied().filter(|c| {
            if self.plan.owner(*c) != Some(team) {
                return false;
            }
            let floor = self.plan.memory[super::world::cell_index(*c)].floor as i32;
            self.world.get(ivec3(c.x, floor + 1, c.y)) == Voxel::Water
        });
        let there_and_back = |c: &IVec2| {
            (*c - me).as_vec2().length() as i32 + (*c - target).as_vec2().length() as i32
        };
        let queues = self
            .people(team)
            .filter(|v| v.activity == Activity::Draw && v.steps_left() <= CLOSE);
        let queues: Vec<IVec2> = queues.map(|v| v.water).collect();
        let mut sources = wells
            .chain(self.fires.shore.iter().copied())
            .filter(|c| !soldier || !self.plan.front.is_off_limits(team, *c))
            .filter(|c| self.can_reach(i, *c, 2))
            .peekable();
        let source = if sources.peek().is_some() {
            sources
                .filter(|c| has_room(&queues, *c))
                .min_by_key(there_and_back)
        } else {
            Some(self.teams[team].hearth).filter(|c| has_room(&queues, *c))
        };
        let Some(source) = source else {
            return false;
        };
        let v = &mut self.villagers[i];
        v.target = target;
        v.water = source;
        v.activity = Activity::Draw;
        self.send(i, source, 2);
        true
    }

    /// Fills a bucket.
    pub(super) fn draw_water(&mut self, i: usize) {
        let water = self.villagers[i].water;
        if self.villagers[i].work_at(water, 0.5) {
            self.villagers[i].bucket = true;
            self.villagers[i].activity = Activity::Douse;
        }
    }

    /// Carries a bucket to a flame and throws it.
    pub(super) fn douse(&mut self, i: usize) {
        // The fire has moved on in the meantime, so look again on arrival.
        let me = self.villagers[i].cell();
        let Some(target) = self.pick_flame(i) else {
            self.villagers[i].drop_everything();
            return;
        };
        if (target - me).abs().max_element() > THROW {
            self.villagers[i].target = target;
            if self.send(i, target, THROW) {
                return;
            }
            if self.villagers[i].activity != Activity::Douse {
                return;
            }
        }
        if !self.villagers[i].work_at(target, 0.3) {
            return;
        }
        let dry_again = self.elapsed + STAYS_WET;
        for c in stamp(target, SPLASH * 2 + 1) {
            self.fires.wet.insert(c, dry_again);
        }
        let hit = |k: &Key| (cell_of(place(*k)) - target).abs().max_element() <= SPLASH;
        self.fires.flames.retain(|k, _| !hit(k));
        self.look_out();
        self.villagers[i].bucket = false;
        let next = self.pick_flame(i);
        if !next.is_some_and(|next| self.fetch_water(i, next)) {
            self.villagers[i].drop_everything();
        }
    }
}
