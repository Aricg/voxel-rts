//! The settlement: what villagers know, what they do next, and how the town grows.
//!
//! [`Settlement::tick`] advances the game by a fixed step and has no knowledge of the screen, so
//! tests can run hours of play in seconds.

pub mod blueprint;
pub mod farm;
pub mod fire;
mod growth;
pub mod plan;
mod rng;
mod route;
pub mod season;
mod villager;
pub mod voxel;
mod wall;
pub mod world;

use std::collections::VecDeque;

use bevy::math::{IVec2, IVec3, Vec3Swizzles, ivec2, ivec3};
use bevy::platform::collections::{HashMap, HashSet};

use blueprint::{Blueprint, Phase, SiteKind, cell_of};
use farm::Fields;
use fire::Fires;
use plan::{Cell, Plan, Tool};
use rng::Rng;
pub use rng::{fbm, hash};
use route::Router;
use season::Season;
pub use villager::{Activity, Villager};
use voxel::{Material, Voxel};
pub use world::SIZE;
use world::{CELLS, World, cell_index};

/// Length of one simulation step in seconds.
pub const STEP: f32 = 1.0 / 30.0;
/// Voxels a builder can place from one load of material.
pub const VOXELS_PER_LOAD: usize = 20;
const START_VILLAGERS: usize = 6;
pub const MAX_VILLAGERS: usize = 80;
const TREE_REGROWS_AFTER: f32 = 150.0;

pub fn all_cells() -> impl Iterator<Item = IVec2> {
    (0..CELLS as i32).map(|i| ivec2(i % SIZE.x, i / SIZE.x))
}

/// One voxel to place, or to remove when it is air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub at: IVec3,
    pub voxel: Voxel,
}

/// Outstanding work on one part of the blueprint.
#[derive(Default)]
struct Work {
    edits: VecDeque<Edit>,
    /// Trees and boulders standing in the way. Building waits until they are gone.
    blocked_by: Vec<usize>,
    middle: IVec2,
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

pub struct Settlement {
    pub world: World,
    pub plan: Plan,
    pub blueprint: Blueprint,
    pub villagers: Vec<Villager>,
    pub stock: Stock,
    pub fields: Fields,
    pub fires: Fires,
    /// Whether the settlement may add to the plan by itself.
    pub growing: bool,
    pub hearth: IVec2,
    /// Goes up whenever the plan or the outstanding work is worked out again.
    pub revision: u64,
    pub elapsed: f32,
    work: Vec<Work>,
    /// Every voxel that builders changed, so it can be put back when plans change.
    touched: HashSet<IVec3>,
    /// Voxels currently showing stock in the yards.
    piles: Vec<(IVec3, Voxel)>,
    shown_stock: Option<Stock>,
    replan: bool,
    since_replan: f32,
    until_growth: f32,
    until_newcomer: f32,
    router: Router,
    rng: Rng,
}

impl Settlement {
    pub fn new(seed: u64) -> Self {
        let world = World::generate(seed);
        let hearth = ivec2(SIZE.x / 2, SIZE.z / 2);
        let fires = Fires::new(&world, seed);
        let mut s = Self {
            world,
            plan: Plan::default(),
            blueprint: Blueprint::default(),
            villagers: Vec::new(),
            stock: Stock {
                wood: 40,
                stone: 24,
                food: 40,
            },
            fields: Fields::default(),
            fires,
            growing: true,
            hearth,
            revision: 0,
            elapsed: 0.0,
            work: Vec::new(),
            touched: HashSet::default(),
            piles: Vec::new(),
            shown_stock: None,
            replan: false,
            since_replan: 0.0,
            until_growth: 10.0,
            until_newcomer: 10.0,
            router: Router::default(),
            rng: Rng::new(seed ^ 0x51AB),
        };
        // The first yard is already standing when the game begins.
        s.plan.paint(&s.world, Tool::Yard, &plan::stamp(hearth, 15));
        s.redraw();
        for work in std::mem::take(&mut s.work) {
            for e in work.edits {
                s.apply(e);
            }
        }
        s.redraw();
        s.show_stock();
        for i in 0..START_VILLAGERS {
            let angle = i as f32 / START_VILLAGERS as f32 * std::f32::consts::TAU;
            let c = hearth
                + (bevy::math::Vec2::from_angle(angle) * 3.6)
                    .round()
                    .as_ivec2();
            s.villagers.push(Villager::new(&s.world, c, i as u32));
        }
        s
    }

    /// Paints with the brush. The rules catch up on the next step.
    pub fn paint(&mut self, tool: Tool, centre: IVec2, size: i32) {
        if tool == Tool::Fire {
            self.set_alight(centre, size);
            return;
        }
        if self
            .plan
            .paint(&self.world, tool, &plan::stamp(centre, size))
        {
            self.replan = true;
        }
    }

    pub fn tick(&mut self) {
        self.elapsed += STEP;
        self.since_replan += STEP;
        // While a stroke is being dragged, redrawing ten times a second is plenty.
        if self.replan && self.since_replan > 0.1 {
            self.redraw();
        }
        for i in 0..self.villagers.len() {
            self.tick_villager(i);
        }
        self.show_stock();
        self.tick_fires();
        self.tick_fields();
        self.eat();
        self.regrow_trees();
        self.tick_growth();
    }

    /// Voxels still to be placed or removed.
    pub fn work_left(&self) -> usize {
        let held: usize = self.villagers.iter().map(|v| v.edits.len()).sum();
        held + self.work.iter().map(|w| w.edits.len()).sum::<usize>()
    }

    /// Ground cells with work that no villager has taken on yet.
    pub fn unfinished_cells(&self) -> HashSet<IVec2> {
        let edits = self.work.iter().flat_map(|w| &w.edits);
        edits.map(|e| cell_of(e.at)).collect()
    }

    pub fn homes(&self) -> impl Iterator<Item = (usize, &blueprint::Site)> {
        self.blueprint
            .sites
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == SiteKind::Home)
    }

    /// People the homes have room for. A home counts once most of it is standing, so adding a
    /// storey does not turn anyone out.
    pub fn beds(&self) -> usize {
        let homes: usize = self
            .homes()
            .filter(|(i, s)| self.work[*i].edits.len() < s.cells.len() * 2)
            .map(|(_, s)| (s.cells.len() * s.level as usize / 18).max(1))
            .sum();
        (START_VILLAGERS + homes).min(MAX_VILLAGERS)
    }

    /// Works out the blueprint again, and what separates the world from it.
    fn redraw(&mut self) {
        self.replan = false;
        self.since_replan = 0.0;
        self.revision += 1;
        self.blueprint = Blueprint::draw(&self.world, &mut self.plan, Some(self.hearth));
        self.relay_fields();

        // Which building ground is under a tree or boulder?
        let mut site_at: HashMap<IVec2, usize> = HashMap::default();
        for (i, site) in self.blueprint.sites.iter().enumerate() {
            for c in &site.cells {
                site_at.insert(*c, i);
            }
        }
        let sites = self.blueprint.sites.len();
        // One extra entry collects leftovers that belong to no site any more.
        self.work = (0..=sites).map(|_| Work::default()).collect();
        for (i, site) in self.blueprint.sites.iter().enumerate() {
            let sum: IVec2 = site.cells.iter().copied().sum();
            self.work[i].middle = sum / site.cells.len().max(1) as i32;
        }
        let mut held_back: HashSet<IVec2> = HashSet::default();
        for (id, d) in self.world.deposits.iter().enumerate() {
            if d.loads == 0 {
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
                    },
                ));
            }
        }
        for &at in &self.touched {
            let natural = self.world.natural(at);
            let now = self.world.get(at);
            if !parts.contains_key(&at) && now != natural && !now.is_stack() && !is_growing(now) {
                let site = site_at.get(&cell_of(at)).copied().unwrap_or(sites);
                found.push((site, Phase::Clear, Edit { at, voxel: natural }));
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
                let voxel = Voxel::Air;
                found.push((site, Phase::Clear, Edit { at, voxel }));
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
        if let Some(e) = self.work[sites].edits.front() {
            self.work[sites].middle = cell_of(e.at);
        }
        self.shown_stock = None;
    }

    /// Puts one voxel into the world if the blueprint still wants it there.
    fn apply(&mut self, e: Edit) {
        let wanted = match self.blueprint.parts.get(&e.at) {
            Some(part) => part.voxel,
            None => self.world.natural(e.at),
        };
        if wanted != e.voxel || is_growing(self.world.get(e.at)) {
            return;
        }
        self.world.set(e.at, e.voxel);
        if e.voxel == self.world.natural(e.at) {
            self.touched.remove(&e.at);
        } else {
            self.touched.insert(e.at);
        }
    }

    /// Stacks wood, stone and food in the yards to match the stock.
    fn show_stock(&mut self) {
        if self.shown_stock == Some(self.stock) {
            return;
        }
        self.shown_stock = Some(self.stock);
        let mut wanted: Vec<(IVec3, Voxel)> = Vec::new();
        let mut left = self.stock;
        // Each four-voxel square of the yard holds one kind of pile, three voxels high.
        let mut cells = self.blueprint.pile_cells.clone();
        cells.sort_by_key(|c| {
            let pile = c.div_euclid(ivec2(4, 4));
            ((pile * 4 - self.hearth).length_squared(), pile.x, pile.y)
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
        for (p, v) in std::mem::take(&mut self.piles) {
            if !keep.contains(&p) && self.world.get(p) == v {
                self.world.set(p, Voxel::Air);
            }
        }
        for (p, v) in wanted {
            let now = self.world.get(p);
            if now.is_air() || now.is_stack() {
                self.world.set(p, v);
                self.piles.push((p, v));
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
