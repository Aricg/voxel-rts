//! The settlement: one map with one or two teams on it, what their villagers know and do next, and
//! how the towns grow.
//!
//! [`Settlement::tick`] advances the game by a fixed step and has no knowledge of the screen, so
//! tests can run hours of play in seconds.

mod arrows;
mod attack;
pub mod blueprint;
mod climb;
mod combat;
pub mod farm;
pub mod fire;
pub mod front;
pub mod gate;
mod growth;
pub mod maps;
mod order;
pub mod plan;
mod raid;
mod rally;
mod rival;
mod rng;
mod route;
pub mod season;
pub mod soldiers;
mod villager;
pub mod voxel;
mod wall;
pub mod world;

use std::collections::VecDeque;

use bevy::math::{IVec2, IVec3, Vec3Swizzles, ivec2, ivec3};
use maps::{HashMap, HashSet};

use arrows::Arrow;
use blueprint::{Blueprint, Phase, SiteKind, cell_of};
use climb::{Areas, Rings};
use farm::Fields;
use fire::Fires;
use gate::Gate;
pub use order::{Order, WIDEST};
use plan::{Cell, Plan, Tool};
pub use rally::MOST_IN_LINE;
use rally::Spot;
use rival::Brain;
use rng::Rng;
pub use rng::{fbm, hash};
use route::Router;
use season::Season;
use soldiers::Post;
pub use villager::{Activity, MOST_IN_ONE_SPACE, ONE_SPACE, Villager};
use voxel::{Material, Voxel};
pub use world::SIZE;
use world::{CELLS, DEPOSIT_REACH, World, cell_at, cell_index};

/// Length of one simulation step in seconds.
pub const STEP: f32 = 1.0 / 30.0;
/// Voxels a builder can place from one load of material.
pub const VOXELS_PER_LOAD: usize = 20;
/// Shares that one unit of material is split into, to keep track of what each voxel cost.
const SHARES: u32 = 40;
const START_VILLAGERS: usize = 6;
/// The most people one town can have, unless [`Settlement::villager_cap`] is raised.
pub const MAX_VILLAGERS: usize = 80;
const TREE_REGROWS_AFTER: f32 = 150.0;

/// Index into [`Settlement::teams`].
pub type TeamId = usize;
/// The blue team in the west. The person at this keyboard leads it, except when they join a multiplayer
/// game second.
pub const PLAYER: TeamId = 0;
/// The red team in the east. The computer leads it, except in a multiplayer game.
pub const RIVAL: TeamId = 1;

pub fn all_cells() -> impl Iterator<Item = IVec2> {
    (0..CELLS).map(cell_at)
}

/// One voxel to place, or to remove when it is air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub at: IVec3,
    pub voxel: Voxel,
    /// Shares of material the builder carries for this voxel.
    cost: u32,
}

/// Outstanding work on one part of the blueprint.
#[derive(Default)]
struct Work {
    edits: VecDeque<Edit>,
    /// Trees and boulders standing in the way. Building waits until they are gone.
    blocked_by: Vec<usize>,
    middle: IVec2,
    team: TeamId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stock {
    pub wood: u32,
    pub stone: u32,
    pub food: u32,
}

impl Stock {
    pub fn of(&self, m: Material) -> u32 {
        match m {
            Material::Wood => self.wood,
            Material::Stone => self.stone,
            Material::Food => self.food,
        }
    }

    fn of_mut(&mut self, m: Material) -> &mut u32 {
        match m {
            Material::Wood => &mut self.wood,
            Material::Stone => &mut self.stone,
            Material::Food => &mut self.food,
        }
    }
}

/// What [`Team::aggression`] starts at.
const AGGRESSION: u32 = 20;
/// What [`Settlement::attacks`] starts at.
const ATTACKS: u32 = 50;

/// Which town outlived the other, and when in game time that was settled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ending {
    pub winner: TeamId,
    pub at: f32,
}

/// One town: where it began, what it owns, and how it is getting on.
pub struct Team {
    pub hearth: IVec2,
    pub stock: Stock,
    /// Whether the town may add to its plan by itself. Off unless the computer leads the town.
    pub growing: bool,
    /// Percentage of the town's people who are soldiers instead of workers, once it has walls.
    pub soldier_share: u32,
    /// How many voxels past the front line the town's soldiers attack whatever they find. They
    /// shoot across it, and still do not cross it themselves.
    pub aggression: u32,
    /// Where soldiers stand, the nearest to the front line first.
    pub posts: Vec<Post>,
    /// Cells painted red, where soldiers line up instead.
    pub rally: Vec<Spot>,
    /// Food brought in since the start of the year.
    pub harvested: u32,
    /// People killed by the other town's soldiers.
    pub lost: u32,
    /// Shares of material brought back from old buildings that do not make a whole unit yet.
    salvage: Stock,
    /// Part of a unit of food that has been eaten already.
    eaten: f32,
    /// Voxels currently showing stock in the yards.
    piles: Vec<(IVec3, Voxel)>,
    shown_stock: Option<Stock>,
    until_growth: f32,
    until_newcomer: f32,
    /// What paints for a team that no person leads.
    brain: Option<Brain>,
}

impl Team {
    fn new(hearth: IVec2) -> Self {
        Self {
            hearth,
            stock: Stock {
                wood: 40,
                stone: 24,
                food: 40,
            },
            growing: false,
            soldier_share: 0,
            aggression: AGGRESSION,
            posts: Vec::new(),
            rally: Vec::new(),
            harvested: 0,
            lost: 0,
            salvage: Stock::default(),
            eaten: 0.0,
            piles: Vec::new(),
            shown_stock: None,
            until_growth: 10.0,
            until_newcomer: 10.0,
            brain: None,
        }
    }
}

pub struct Settlement {
    pub world: World,
    pub plan: Plan,
    pub blueprint: Blueprint,
    /// The player's town, then the rival's if there is one.
    pub teams: Vec<Team>,
    /// Everyone on the map, whichever team they belong to, in order of their ids.
    pub villagers: Vec<Villager>,
    pub fields: Fields,
    pub fires: Fires,
    /// The doors in finished gates of town walls.
    pub gates: Vec<Gate>,
    /// Goes up whenever the plan or the outstanding work is worked out again.
    pub revision: u64,
    pub elapsed: f32,
    /// The most people each town can have. When it drops below the number living there, nobody has to
    /// leave, but nobody new joins either.
    pub villager_cap: usize,
    /// How often and how strongly a town that the computer leads attacks, from 0 for never to 100.
    pub attacks: u32,
    /// How the game ended, once one of the towns has nobody left.
    pub ending: Option<Ending>,
    work: Vec<Work>,
    /// Ground for paths and gardens that is under a tree or boulder.
    held_back: HashSet<IVec2>,
    /// Every voxel that builders changed, so it can be put back when plans change.
    touched: HashSet<IVec3>,
    /// What builders put where, and the shares of material it cost. Whoever takes it down gets
    /// those back. Fire does not update this, so it only counts while the same voxel still stands.
    laid: HashMap<IVec3, (Voxel, u32)>,
    replan: bool,
    since_replan: f32,
    until_inspection: f32,
    until_look: f32,
    until_roll_call: f32,
    next_id: u32,
    /// Who was killed during this step.
    dying: Vec<u32>,
    arrows: Vec<Arrow>,
    /// Where burning arrows have hit buildings, and when.
    torched: HashMap<IVec2, f32>,
    rings: Rings,
    /// One for each team, or none without walls.
    areas: Vec<Areas>,
    /// Until when a soldier leaves an enemy alone whom they found no way to, by the ids of both.
    out_of_reach: HashMap<(u32, u32), f32>,
    router: Router,
    rng: Rng,
}

impl Settlement {
    /// One town in the middle of the map, with nobody to compete with.
    pub fn new(seed: u64) -> Self {
        let middle = ivec2(SIZE.x / 2, SIZE.z / 2);
        Self::found(seed, &[middle], middle + ivec2(112, 60))
    }

    /// Two towns on either side of a lake, each led by a person.
    pub fn versus(seed: u64) -> Self {
        let middle = ivec2(SIZE.x / 2, SIZE.z / 2);
        let out = ivec2(SIZE.x / 4, 0);
        Self::found(seed, &[middle - out, middle + out], middle)
    }

    /// The same, with the second one led by the computer.
    pub fn with_rival(seed: u64) -> Self {
        let mut s = Self::versus(seed);
        s.teams[RIVAL].brain = Some(Brain::default());
        s.teams[RIVAL].growing = true;
        s
    }

    fn found(seed: u64, hearths: &[IVec2], lake: IVec2) -> Self {
        let world = World::generate(seed, hearths, lake);
        let fires = Fires::new(&world, seed, hearths.len());
        let mut s = Self {
            world,
            plan: Plan::default(),
            blueprint: Blueprint::default(),
            teams: hearths.iter().map(|h| Team::new(*h)).collect(),
            villagers: Vec::new(),
            fields: Fields::default(),
            fires,
            gates: Vec::new(),
            revision: 0,
            elapsed: 0.0,
            villager_cap: MAX_VILLAGERS,
            attacks: ATTACKS,
            ending: None,
            work: Vec::new(),
            held_back: HashSet::default(),
            touched: HashSet::default(),
            laid: HashMap::default(),
            replan: false,
            since_replan: 0.0,
            until_inspection: 0.0,
            until_look: 0.0,
            until_roll_call: 0.0,
            next_id: 0,
            dying: Vec::new(),
            arrows: Vec::new(),
            torched: HashMap::default(),
            rings: Rings::default(),
            areas: Vec::new(),
            out_of_reach: HashMap::default(),
            router: Router::default(),
            rng: Rng::new(seed ^ 0x51AB),
        };
        // Each team's first yard is already standing when the game begins.
        for (team, hearth) in hearths.iter().enumerate() {
            let yard = plan::stamp(*hearth, 15);
            s.plan.paint(&s.world, team, Tool::Yard, &yard);
        }
        s.redraw();
        for work in std::mem::take(&mut s.work) {
            for mut e in work.edits {
                if e.voxel.material().is_some() {
                    e.cost = SHARES / VOXELS_PER_LOAD as u32;
                }
                s.apply(e);
            }
        }
        s.redraw();
        s.survey();
        s.show_stock();
        for (team, hearth) in hearths.iter().enumerate() {
            for i in 0..START_VILLAGERS {
                let angle = i as f32 / START_VILLAGERS as f32 * std::f32::consts::TAU;
                let out = (bevy::math::Vec2::from_angle(angle) * 3.6).round();
                let c = *hearth + out.as_ivec2();
                s.add_villager(team, c, i as u32);
            }
        }
        s
    }

    /// Adds one person to a town.
    pub fn add_villager(&mut self, team: TeamId, c: IVec2, look: u32) {
        let v = Villager::new(&self.world, self.next_id, team, c, look);
        self.next_id += 1;
        self.villagers.push(v);
    }

    /// Paints with a team's brush, and says whether the plan changed. The rules catch up on the
    /// next step. Apart from the settings in [`Team`], this is the only way anyone leads a town,
    /// whether a person, through [`Settlement::obey`], or the computer.
    pub fn paint(&mut self, team: TeamId, tool: Tool, centre: IVec2, size: i32) -> bool {
        let mut cells = plan::stamp(centre, size);
        if tool == Tool::Fire {
            cells.retain(|c| self.plan.takes_brush(team, tool, *c));
            self.set_alight(&cells);
            return false;
        }
        if tool == Tool::Rally {
            self.paint_rally(team, cells, centre);
            return false;
        }
        if tool == Tool::Erase {
            self.erase_rally(team, centre, size);
        }
        let changed = self.plan.paint(&self.world, team, tool, &cells);
        self.replan |= changed;
        changed
    }

    pub fn tick(&mut self) {
        self.elapsed += STEP;
        self.since_replan += STEP;
        // While a stroke is being dragged, redrawing ten times a second is plenty.
        if self.replan && self.since_replan > 0.1 {
            self.redraw();
        }
        self.tick_posts();
        self.muster();
        self.tick_rally();
        self.tick_combat();
        for i in 0..self.villagers.len() {
            self.tick_villager(i);
        }
        self.tick_gates();
        self.tick_arrows();
        self.bury();
        self.show_stock();
        self.tick_fires();
        self.tick_fields();
        self.eat();
        self.regrow_trees();
        self.tick_front();
        self.tick_growth();
        self.tick_rivals();
    }

    /// Voxels still to be placed or removed.
    pub fn work_left(&self) -> usize {
        let held: usize = self.villagers.iter().map(|v| v.edits.len()).sum();
        held + self.work.iter().map(|w| w.edits.len()).sum::<usize>()
    }

    /// Ground cells a team still has work on, including what builders are busy with and what waits
    /// for a tree or boulder to go.
    pub fn unfinished_cells(&self, team: TeamId) -> HashSet<IVec2> {
        let work = self.work.iter().filter(|w| w.team == team);
        let held = self.people(team).flat_map(|v| &v.edits);
        let edits = work.flat_map(|w| &w.edits).chain(held);
        let waiting = self.held_back.iter().copied();
        let waiting = waiting.filter(|c| self.plan.owner(*c) == Some(team));
        edits.map(|e| cell_of(e.at)).chain(waiting).collect()
    }

    /// Works out what was painted while time stands still, at the pace of [`Settlement::tick`].
    pub fn catch_up(&mut self, seconds: f32) {
        self.since_replan += seconds;
        if self.replan && self.since_replan > 0.1 {
            self.redraw();
        }
    }

    /// Voxels one team still has to place or remove.
    pub fn work_left_for(&self, team: TeamId) -> usize {
        let held: usize = self.people(team).map(|v| v.edits.len()).sum();
        let work = self.work.iter().filter(|w| w.team == team);
        held + work.map(|w| w.edits.len()).sum::<usize>()
    }

    /// What a team's stores must hold to finish everything it still has to build, and for newcomers
    /// to join. Material that builders already took out is not counted.
    pub fn needed(&self, team: TeamId) -> Stock {
        let mut need = Stock::default();
        let mut walls = Stock::default();
        for (w, work) in self.work.iter().enumerate() {
            if work.team != team {
                continue;
            }
            let of = if self.is_wall(w) {
                &mut walls
            } else {
                &mut need
            };
            // Builders take one unit for each run of voxels of the same material.
            let load = self.voxels_per_load(w);
            let (mut material, mut run) = (None, 0);
            for e in &work.edits {
                let next = e.voxel.material();
                if next == material && run < load {
                    run += 1;
                    continue;
                }
                (material, run) = (next, 1);
                if let Some(m) = material {
                    *of.of_mut(m) += 1;
                }
            }
        }
        for m in [Material::Wood, Material::Stone] {
            if walls.of(m) > 0 {
                *need.of_mut(m) += walls.of(m) + villager::KEPT_FROM_WALLS;
            }
        }
        need.food = self.food_for_newcomers(team);
        need
    }

    pub fn people(&self, team: TeamId) -> impl Iterator<Item = &Villager> {
        self.villagers.iter().filter(move |v| v.team == team)
    }

    pub fn population(&self, team: TeamId) -> usize {
        self.people(team).count()
    }

    /// Whether a town has lost all its people. Nobody moves there any more, whatever still stands.
    pub fn has_fallen(&self, team: TeamId) -> bool {
        self.ending.is_some_and(|e| e.winner != team)
    }

    /// Where a team can pile up its stock.
    fn pile_cells(&self, team: TeamId) -> impl Iterator<Item = IVec2> + '_ {
        let cells = self.blueprint.pile_cells.iter().copied();
        cells.filter(move |c| self.plan.owner(*c) == Some(team))
    }

    pub fn homes(&self) -> impl Iterator<Item = (usize, &blueprint::Site)> {
        self.blueprint
            .sites
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == SiteKind::Home)
    }

    pub fn homes_of(&self, team: TeamId) -> impl Iterator<Item = (usize, &blueprint::Site)> {
        self.homes().filter(move |(_, s)| s.team == team)
    }

    /// People a team's homes have room for. A home counts once most of it is standing, so adding a
    /// storey does not turn anyone out. This may be more than the cap lets in.
    pub fn beds(&self, team: TeamId) -> usize {
        self.homes_of(team)
            .filter(|(i, s)| self.work[*i].edits.len() < s.cells.len() * 2)
            .map(|(_, s)| (s.cells.len() * s.level as usize / 18).max(1))
            .sum()
    }

    /// Works out the blueprint again, and what separates the world from it.
    fn redraw(&mut self) {
        self.replan = false;
        self.since_replan = 0.0;
        self.revision += 1;
        let hearths: Vec<IVec2> = self.teams.iter().map(|t| t.hearth).collect();
        self.blueprint = Blueprint::draw(&self.world, &mut self.plan, &hearths);
        self.relay_fields();

        // Which building ground is under a tree or boulder?
        let mut site_at: HashMap<IVec2, usize> = HashMap::default();
        for (i, site) in self.blueprint.sites.iter().enumerate() {
            for c in &site.cells {
                site_at.insert(*c, i);
            }
        }
        let sites = self.blueprint.sites.len();
        // One extra entry per team collects leftovers that belong to no site any more.
        let teams = self.blueprint.sites.iter().map(|s| s.team);
        self.work = teams
            .chain(0..hearths.len())
            .map(|team| Work {
                team,
                ..Work::default()
            })
            .collect();
        for (i, site) in self.blueprint.sites.iter().enumerate() {
            let sum: IVec2 = site.cells.iter().copied().sum();
            self.work[i].middle = sum / site.cells.len().max(1) as i32;
        }
        let mut held_back: HashSet<IVec2> = HashSet::default();
        // Most of a large map is wild, so look closely only at deposits with a site nearby.
        let block = |c: IVec2| c / DEPOSIT_REACH;
        let settled: HashSet<IVec2> = site_at.keys().map(|c| block(*c)).collect();
        let is_near_site = |c: IVec2| {
            let (lo, hi) = (block(c - DEPOSIT_REACH), block(c + DEPOSIT_REACH));
            (lo.y..=hi.y).any(|y| (lo.x..=hi.x).any(|x| settled.contains(&ivec2(x, y))))
        };
        for (id, d) in self.world.deposits.iter().enumerate() {
            if d.loads == 0 || !is_near_site(d.cell) {
                continue;
            }
            let mut hit: Vec<usize> = Vec::new();
            for (p, v) in &d.voxels {
                if let Some(&i) = site_at.get(&cell_of(*p)) {
                    // Leaves may hang over a path, but nothing may hang into a building.
                    let on_ground = p.y <= self.world.surface(p.xz()) + 1;
                    let crown = matches!(v, Voxel::Leaves | Voxel::Needles | Voxel::Branch);
                    let open_air = matches!(
                        self.blueprint.sites[i].kind,
                        SiteKind::Path | SiteKind::Garden
                    );
                    if (!open_air || on_ground || !crown) && !hit.contains(&i) {
                        hit.push(i);
                    }
                    if open_air && !crown {
                        held_back.insert(cell_of(*p));
                    }
                }
            }
            for i in hit {
                self.work[i].blocked_by.push(id);
            }
        }

        let parts = &self.blueprint.parts;
        let mut found: Vec<(usize, Phase, Edit)> = Vec::new();
        for (&at, part) in parts {
            if self.world.get(at) != part.voxel && !held_back.contains(&cell_of(at)) {
                found.push((
                    part.site,
                    part.phase,
                    Edit {
                        at,
                        voxel: part.voxel,
                        cost: 0,
                    },
                ));
            }
        }
        for &at in &self.touched {
            let natural = self.world.natural(at);
            let now = self.world.get(at);
            if !parts.contains_key(&at) && now != natural && !now.is_stack() && !is_growing(now) {
                let c = cell_of(at);
                let site = site_at.get(&c).copied().unwrap_or_else(|| {
                    let nearest = || {
                        let far = |t: &TeamId| (hearths[*t] - c).length_squared();
                        (0..hearths.len()).min_by_key(far)
                    };
                    let team = self.plan.last_owner(c).or_else(nearest);
                    sites + team.unwrap_or_default()
                });
                let edit = Edit {
                    at,
                    voxel: natural,
                    cost: 0,
                };
                found.push((site, Phase::Clear, edit));
            }
        }
        // Burnt stumps in the wild are left for new trees to replace.
        let world = &self.world;
        let stumps = &mut self.fires.stumps;
        stumps.retain(|p| world.get(*p) == Voxel::Char);
        for &at in stumps.iter() {
            if let Some(&site) = site_at.get(&cell_of(at))
                && !parts.contains_key(&at)
            {
                let edit = Edit {
                    at,
                    voxel: Voxel::Air,
                    cost: 0,
                };
                found.push((site, Phase::Clear, edit));
            }
        }
        // Take down from the top, build up from the bottom, and keep neighbours together so a
        // builder can place several voxels from one spot.
        found.sort_unstable_by_key(|(site, phase, e)| {
            let p = e.at;
            let layer = if *phase == Phase::Clear { -p.y } else { p.y };
            let layer = if *phase == Phase::Ground { 0 } else { layer };
            (*site, *phase, layer, p.x / 6, p.z / 6, p.x, p.z, p.y)
        });
        for (site, _, edit) in found {
            self.work[site].edits.push_back(edit);
        }
        for leftovers in &mut self.work[sites..] {
            if let Some(e) = leftovers.edits.front() {
                leftovers.middle = cell_of(e.at);
            }
        }
        self.held_back = held_back;
        for team in &mut self.teams {
            team.shown_stock = None;
        }
    }

    /// Puts one voxel into the world if the blueprint still wants it there. Returns the shares of
    /// material left in the builder's hands: what the old voxel cost, or what they brought for
    /// nothing.
    fn apply(&mut self, e: Edit) -> Stock {
        let mut left = Stock::default();
        let wanted = match self.blueprint.parts.get(&e.at) {
            Some(part) => part.voxel,
            None => self.world.natural(e.at),
        };
        let now = self.world.get(e.at);
        if wanted != e.voxel || now == e.voxel || is_growing(now) {
            if let Some(m) = e.voxel.material() {
                *left.of_mut(m) += e.cost;
            }
            return left;
        }
        if let Some((voxel, cost)) = self.laid.swap_remove(&e.at)
            && voxel == now
            && let Some(m) = voxel.material()
        {
            *left.of_mut(m) += cost;
        }
        if e.cost > 0 {
            self.laid.insert(e.at, (e.voxel, e.cost));
        }
        self.world.set(e.at, e.voxel);
        if e.voxel == self.world.natural(e.at) {
            self.touched.swap_remove(&e.at);
        } else {
            self.touched.insert(e.at);
        }
        left
    }

    /// Stacks wood, stone and food in the yards to match the stock.
    fn show_stock(&mut self) {
        for team in 0..self.teams.len() {
            self.show_stock_of(team);
        }
    }

    fn show_stock_of(&mut self, team: TeamId) {
        let Team { stock, hearth, .. } = self.teams[team];
        if self.teams[team].shown_stock == Some(stock) {
            return;
        }
        self.teams[team].shown_stock = Some(stock);
        let mut wanted: Vec<(IVec3, Voxel)> = Vec::new();
        let mut left = stock;
        // Each four-voxel square of the yard holds one kind of pile, three voxels high.
        let mut cells: Vec<IVec2> = self.pile_cells(team).collect();
        cells.sort_by_key(|c| {
            let pile = c.div_euclid(ivec2(4, 4));
            ((pile * 4 - hearth).length_squared(), pile.x, pile.y)
        });
        for heap in cells.chunk_by(|a, b| a.div_euclid(ivec2(4, 4)) == b.div_euclid(ivec2(4, 4))) {
            let pile = heap[0].div_euclid(ivec2(4, 4));
            let (kind, v) = match (pile.x + pile.y).rem_euclid(3) {
                0 => (Material::Wood, Voxel::StackWood),
                1 => (Material::Stone, Voxel::StackStone),
                _ => (Material::Food, Voxel::StackFood),
            };
            let left = left.of_mut(kind);
            for layer in 1..=3 {
                for c in heap {
                    let floor = self.plan.memory[cell_index(*c)].floor as i32;
                    let ready = self.world.get(ivec3(c.x, floor, c.y)) == Voxel::Packed;
                    if *left > 0 && ready {
                        *left -= 1;
                        wanted.push((ivec3(c.x, floor + layer, c.y), v));
                    }
                }
            }
        }
        let keep: HashSet<IVec3> = wanted.iter().map(|(p, _)| *p).collect();
        for (p, v) in std::mem::take(&mut self.teams[team].piles) {
            if !keep.contains(&p) && self.world.get(p) == v {
                self.world.set(p, Voxel::Air);
            }
        }
        for (p, v) in wanted {
            let now = self.world.get(p);
            if now.is_air() || now.is_stack() {
                self.world.set(p, v);
                self.teams[team].piles.push((p, v));
            }
        }
    }

    fn regrow_trees(&mut self) {
        if self.calendar().season == Season::Winter {
            return;
        }
        for id in 0..self.world.deposits.len() {
            let d = &mut self.world.deposits[id];
            if d.loads > 0 || d.material != Material::Wood {
                continue;
            }
            d.regrow += STEP;
            if d.regrow < TREE_REGROWS_AFTER {
                continue;
            }
            d.regrow = 0.0;
            let near_town = self.world.deposits[id].voxels.iter().any(|(p, _)| {
                self.plan.get(p.xz()) != Cell::Empty || self.blueprint.parts.contains_key(p)
            });
            if !near_town {
                self.world.regrow(id);
            }
        }
    }
}

/// Voxels that belong to a standing tree or boulder.
fn is_growing(v: Voxel) -> bool {
    matches!(
        v,
        Voxel::Trunk | Voxel::Branch | Voxel::Leaves | Voxel::Needles | Voxel::Boulder
    )
}
