//! The voxel world: terrain, trees and boulders, and the walkable surface.

use bevy::math::{IVec2, IVec3, Vec3Swizzles, ivec2, ivec3};

use super::TeamId;
use super::climb::{BREACH, OWNER, WALL};
use super::rng::{Rng, fbm, hash};
use super::route::STEPS;
use super::voxel::{Material, Voxel};

/// World size in voxels. X and Z are the ground, Y is up.
pub const SIZE: IVec3 = IVec3::new(512, 64, 512);
pub const CHUNK: i32 = 32;
/// Y of the top layer of water.
pub const WATER: i32 = 9;

pub fn in_map(c: IVec2) -> bool {
    c.x >= 0 && c.y >= 0 && c.x < SIZE.x && c.y < SIZE.z
}

/// Index of a ground cell. Cells use `x` for world X and `y` for world Z.
pub fn cell_index(c: IVec2) -> usize {
    (c.y * SIZE.x + c.x) as usize
}

/// The ground cell with this index.
pub fn cell_at(i: usize) -> IVec2 {
    ivec2(i as i32 % SIZE.x, i as i32 / SIZE.x)
}

pub const CELLS: usize = (SIZE.x * SIZE.z) as usize;

/// The spot a villager stands on in one ground cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Walk {
    /// Y of the solid voxel underfoot.
    pub floor: u8,
    pub kind: WalkKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkKind {
    #[default]
    Ground,
    Path,
    /// Farmland. Walkable, but people go round it when that is not much further.
    Field,
    Obstacle,
}

/// A tree or boulder that villagers can harvest.
#[derive(Clone, Debug)]
pub struct Deposit {
    pub material: Material,
    /// Ground cell at the middle of the base.
    pub cell: IVec2,
    /// Voxels from the top down, with what they are.
    pub voxels: Vec<(IVec3, Voxel)>,
    /// Loads still to be carried away, out of `full`. Zero means it is gone.
    pub loads: u32,
    pub full: u32,
    pub claimed: u32,
    /// Seconds until a felled tree grows back.
    pub regrow: f32,
}

pub struct World {
    voxels: Vec<Voxel>,
    /// Y of the natural ground, before anyone dug or built.
    ground: Vec<u8>,
    walk: Vec<Walk>,
    /// How walls can be climbed. See [`super::climb`].
    pub(super) climbs: Vec<u16>,
    pub deposits: Vec<Deposit>,
    dirty: Vec<bool>,
}

/// No tree or boulder reaches further than this from its middle, along X or Z.
pub const DEPOSIT_REACH: i32 = 8;

impl World {
    /// Makes gentle ground around each hearth, a lake, and hills further out.
    pub fn generate(seed: u64, hearths: &[IVec2], lake: IVec2) -> Self {
        let salt = seed as u32;
        // With several towns, the hills begin closer in.
        let meadow = if hearths.len() > 1 { 92.0 } else { 124.0 };
        let mut ground = vec![0u8; CELLS];
        for z in 0..SIZE.z {
            for x in 0..SIZE.x {
                let (fx, fz) = (x as f32, z as f32);
                let from_town = to_nearest(hearths, ivec2(x, z));
                let rolling = fbm(fx / 56.0, fz / 56.0, salt, 4);
                // Land near a town is gentle, and hills rise towards the edge of the map.
                let hills = ((from_town - meadow) / 140.0).clamp(0.0, 1.0);
                let mut h = 12.5 + (rolling - 0.5) * (5.0 + 20.0 * hills) + 8.0 * hills * hills;
                let shore = (ivec2(x, z) - lake).as_vec2().length()
                    + (fbm(fx / 40.0, fz / 40.0, salt + 50, 2) - 0.5) * 44.0;
                h -= (1.0 - (shore - 32.0) / 36.0).clamp(0.0, 1.0) * 11.0;
                ground[cell_index(ivec2(x, z))] = h.round().clamp(3.0, 40.0) as u8;
            }
        }

        let chunks = SIZE / CHUNK;
        let mut world = Self {
            voxels: vec![Voxel::Air; (SIZE.x * SIZE.y * SIZE.z) as usize],
            ground,
            walk: vec![Walk::default(); CELLS],
            climbs: vec![0; CELLS],
            deposits: Vec::new(),
            dirty: vec![true; (chunks.x * chunks.y * chunks.z) as usize],
        };
        for z in 0..SIZE.z {
            for x in 0..SIZE.x {
                for y in 0..=world.ground(ivec2(x, z)).max(WATER) {
                    let p = ivec3(x, y, z);
                    world.voxels[Self::index(p)] = world.natural(p);
                }
            }
        }
        world.scatter_deposits(seed, hearths);
        for z in 0..SIZE.z {
            for x in 0..SIZE.x {
                world.refresh_walk(ivec2(x, z));
            }
        }
        world
    }

    fn index(p: IVec3) -> usize {
        ((p.y * SIZE.z + p.z) * SIZE.x + p.x) as usize
    }

    fn contains(p: IVec3) -> bool {
        in_map(p.xz()) && p.y >= 0 && p.y < SIZE.y
    }

    pub fn get(&self, p: IVec3) -> Voxel {
        if Self::contains(p) {
            self.voxels[Self::index(p)]
        } else {
            Voxel::Air
        }
    }

    pub fn set(&mut self, p: IVec3, v: Voxel) {
        if !Self::contains(p) || self.voxels[Self::index(p)] == v {
            return;
        }
        self.voxels[Self::index(p)] = v;
        self.refresh_walk(p.xz());
        // Whether snow reaches the ground depends on everything above it.
        for y in 0..p.y / CHUNK {
            self.dirty[Self::chunk_index(ivec3(p.x / CHUNK, y, p.z / CHUNK))] = true;
        }
        // Neighbouring chunks share faces and corner shading, so mark every chunk this touches.
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let q = p + ivec3(dx, dy, dz);
                    if Self::contains(q) {
                        self.dirty[Self::chunk_index(q / CHUNK)] = true;
                    }
                }
            }
        }
    }

    fn chunk_index(c: IVec3) -> usize {
        let n = SIZE / CHUNK;
        ((c.y * n.z + c.z) * n.x + c.x) as usize
    }

    /// Chunks changed since the last call.
    pub fn take_dirty(&mut self) -> Vec<IVec3> {
        let n = SIZE / CHUNK;
        let mut out = Vec::new();
        for y in 0..n.y {
            for z in 0..n.z {
                for x in 0..n.x {
                    let c = ivec3(x, y, z);
                    if std::mem::take(&mut self.dirty[Self::chunk_index(c)]) {
                        out.push(c);
                    }
                }
            }
        }
        out
    }

    /// Y of the natural ground, which building does not change.
    pub fn ground(&self, c: IVec2) -> i32 {
        self.ground[cell_index(c)] as i32
    }

    pub fn is_water(&self, c: IVec2) -> bool {
        self.ground(c) < WATER
    }

    /// Y of the natural ground or the water covering it.
    pub fn surface(&self, c: IVec2) -> i32 {
        self.ground(c).max(WATER)
    }

    /// Y of the ground, or of the floor or unfinished wall that is built on it so far. Trees,
    /// boulders and small things do not count.
    pub fn top(&self, c: IVec2) -> i32 {
        use Voxel::*;
        let Walk { floor, kind } = self.walk(c);
        let grown = matches!(
            self.get(ivec3(c.x, floor as i32, c.y)),
            Trunk | Branch | Leaves | Needles
        );
        if grown || kind == WalkKind::Obstacle {
            self.surface(c)
        } else {
            self.surface(c).max(floor as i32)
        }
    }

    /// The voxel that belongs here if nobody builds anything.
    pub fn natural(&self, p: IVec3) -> Voxel {
        let g = self.ground(p.xz());
        if p.y > g {
            return if p.y <= WATER {
                Voxel::Water
            } else {
                Voxel::Air
            };
        }
        if p.y == g {
            if g <= WATER + 1 {
                Voxel::Sand
            } else if g >= 27 {
                Voxel::Rock
            } else {
                Voxel::Grass
            }
        } else if p.y > g - 4 {
            Voxel::Dirt
        } else {
            Voxel::Rock
        }
    }

    /// Whether a step between neighbours climbs up or down a wall anywhere but at its back.
    pub fn is_front(&self, from: IVec2, to: IVec2) -> bool {
        let (a, b) = (self.climbs[cell_index(from)], self.climbs[cell_index(to)]);
        // Along the top of a wall anyone can walk.
        if (a & WALL != 0) == (b & WALL != 0) {
            return false;
        }
        let climbs = (self.walk(from).floor as i32 - self.walk(to).floor as i32).abs() > 2;
        let (wall, step) = if a & WALL != 0 {
            (a, to - from)
        } else {
            (b, from - to)
        };
        let open = |i: usize| wall & (1 << i) != 0;
        climbs && !STEPS.iter().position(|s| s.0 == step).is_some_and(open)
    }

    /// Whether a step between neighbours is barred to a team: into another town's gate while it
    /// has doors, or up the front of its wall. Down the front they may go, so nobody is locked in.
    pub fn is_shut(&self, team: TeamId, from: IVec2, to: IVec2) -> bool {
        let wall = self.climbs[cell_index(to)];
        if wall & WALL == 0 || (wall >> OWNER) as TeamId == team {
            return false;
        }
        if self.is_gateway(to) {
            wall & BREACH == 0 && !self.is_gateway(from)
        } else {
            self.is_front(from, to)
        }
    }

    /// The team whose finished wall someone could stand on at a cell.
    pub(super) fn wall_owner(&self, c: IVec2) -> Option<TeamId> {
        let wall = self.climbs[cell_index(c)];
        (wall & WALL != 0 && !self.is_gateway(c)).then_some((wall >> OWNER) as TeamId)
    }

    /// Whether a cell of a finished wall is a way through it.
    pub(super) fn is_gateway(&self, c: IVec2) -> bool {
        self.climbs[cell_index(c)] & WALL != 0 && self.walk(c).floor as i32 <= self.surface(c) + 2
    }

    /// Whether a cell is part of a gate without doors.
    pub fn is_breached(&self, c: IVec2) -> bool {
        self.climbs[cell_index(c)] & BREACH != 0
    }

    pub fn walk(&self, c: IVec2) -> Walk {
        self.walk[cell_index(c)]
    }

    /// Finds the lowest place in a column with room for a two-voxel villager. There are no
    /// caves, so this is the ground or a building's floor rather than its roof.
    fn refresh_walk(&mut self, c: IVec2) {
        let mut y = (self.ground(c) - 8).max(0);
        while y < SIZE.y - 1 {
            let at = |dy| self.get(ivec3(c.x, y + dy, c.y));
            if at(0).is_solid() && !at(1).is_solid() && !at(2).is_solid() {
                break;
            }
            y += 1;
        }
        let v = self.get(ivec3(c.x, y, c.y));
        self.walk[cell_index(c)] = Walk {
            floor: y as u8,
            kind: if v.is_obstacle() {
                WalkKind::Obstacle
            } else if v.is_path() {
                WalkKind::Path
            } else if matches!(v, Voxel::Tilled | Voxel::Furrow) {
                WalkKind::Field
            } else {
                WalkKind::Ground
            },
        };
    }

    fn scatter_deposits(&mut self, seed: u64, hearths: &[IVec2]) {
        let mut rng = Rng::new(seed ^ 0xF0E5);
        const SPACING: i32 = 8;
        for gz in 1..SIZE.z / SPACING - 1 {
            for gx in 1..SIZE.x / SPACING - 1 {
                let c = ivec2(gx, gz) * SPACING + ivec2(rng.range(0, 5), rng.range(0, 5));
                if to_nearest(hearths, c) < 24.0 || self.ground(c) <= WATER + 1 {
                    continue;
                }
                let forest = fbm(c.x as f32 / 34.0, c.y as f32 / 34.0, seed as u32 + 90, 2);
                let roll = rng.unit();
                if roll < 0.075 {
                    self.add_boulder(c, &mut rng);
                } else if roll < 0.075 + ((forest - 0.38) * 3.2).clamp(0.04, 0.85) {
                    self.add_tree(c, &mut rng);
                }
            }
        }
    }

    fn add_tree(&mut self, c: IVec2, rng: &mut Rng) {
        let g = self.ground(c);
        let mut voxels: Vec<(IVec3, Voxel)> = Vec::new();
        let base = ivec3(c.x, g, c.y);
        if hash(c.x / 24, c.y / 24, 7) < 0.45 {
            // Pine: stacked skirts that narrow towards the tip.
            let height = rng.range(13, 19);
            for y in 1..height - 1 {
                voxels.push((base + ivec3(0, y, 0), Voxel::Trunk));
            }
            for y in 4..=height {
                let taper = (height - y) as f32 / (height - 4) as f32;
                let r = taper * 3.4 + if y % 3 == 1 { 0.9 } else { 0.2 };
                push_disc(&mut voxels, base + ivec3(0, y, 0), r, Voxel::Needles);
            }
        } else {
            // Broadleaf: a trunk under a few overlapping balls of leaves.
            let height = rng.range(9, 13);
            for y in 1..height {
                voxels.push((base + ivec3(0, y, 0), Voxel::Trunk));
            }
            // Branches, which only show once the leaves are down.
            for (out, up) in [(1, -3), (2, -2), (3, -1), (3, 0)] {
                for (side, lift) in [
                    (ivec3(1, 0, 0), 0),
                    (ivec3(0, 0, 1), 1),
                    (ivec3(-1, 0, 0), 0),
                    (ivec3(0, 0, -1), 1),
                ] {
                    let p = base + side * out + ivec3(0, height + up + lift, 0);
                    voxels.push((p, Voxel::Branch));
                }
            }
            for (dx, dy, dz, r) in [
                (0, 0, 0, 3.4),
                (rng.range(-2, 2), -2, rng.range(-2, 2), 2.7),
                (rng.range(-2, 2), 1, rng.range(-2, 2), 2.4),
            ] {
                let mid = base + ivec3(dx, height + dy, dz);
                let n = 4;
                for y in -n..=n {
                    let slice = r * r - (y * y) as f32 * 1.3;
                    if slice > 0.0 {
                        push_disc(
                            &mut voxels,
                            mid + ivec3(0, y, 0),
                            slice.sqrt(),
                            Voxel::Leaves,
                        );
                    }
                }
            }
        }
        self.add_deposit(Material::Wood, c, voxels, 1);
    }

    fn add_boulder(&mut self, c: IVec2, rng: &mut Rng) {
        let r = rng.range(4, 7) as f32;
        let salt = rng.next_u32() % 1000;
        let mut voxels = Vec::new();
        let n = r as i32 + 1;
        for x in -n..=n {
            for z in -n..=n {
                let q = c + ivec2(x, z);
                if !in_map(q) {
                    continue;
                }
                let rough = fbm(q.x as f32 / 2.5, q.y as f32 / 2.5, salt, 2) * 2.6;
                let h = ((r * r - (x * x + z * z) as f32).max(0.0)).sqrt() * 0.85 - rough;
                for y in self.ground(q) + 1..=self.ground(c) + h as i32 {
                    voxels.push((ivec3(q.x, y, q.y), Voxel::Boulder));
                }
            }
        }
        let loads = (voxels.len() as u32 / 14).max(2);
        self.add_deposit(Material::Stone, c, voxels, loads);
    }

    fn add_deposit(
        &mut self,
        material: Material,
        cell: IVec2,
        mut voxels: Vec<(IVec3, Voxel)>,
        loads: u32,
    ) {
        // Earlier entries win, so a trunk is not replaced by leaves, and nothing overlaps.
        let mut kept = Vec::with_capacity(voxels.len());
        for (p, v) in voxels.drain(..) {
            if Self::contains(p) && self.get(p).is_air() {
                self.voxels[Self::index(p)] = v;
                kept.push((p, v));
            }
        }
        debug_assert!(
            kept.iter()
                .all(|(p, _)| (p.xz() - cell).abs().max_element() <= DEPOSIT_REACH)
        );
        kept.sort_by_key(|(p, _)| -p.y);
        self.deposits.push(Deposit {
            material,
            cell,
            voxels: kept,
            loads,
            full: loads,
            claimed: 0,
            regrow: 0.0,
        });
    }

    /// Takes one load from a deposit, removing its topmost voxels.
    pub fn harvest(&mut self, id: usize) {
        let d = &mut self.deposits[id];
        if d.loads == 0 {
            return;
        }
        let share = |loads: u32| d.voxels.len() * (d.full - loads) as usize / d.full as usize;
        let taken = d.voxels[share(d.loads)..share(d.loads - 1)].to_vec();
        d.loads -= 1;
        for (p, v) in taken {
            if self.get(p) == v {
                self.set(p, Voxel::Air);
            }
        }
    }

    /// Puts a felled tree back if every voxel it needs is free.
    pub fn regrow(&mut self, id: usize) -> bool {
        let voxels = self.deposits[id].voxels.clone();
        if voxels
            .iter()
            .any(|(p, _)| !matches!(self.get(*p), Voxel::Air | Voxel::Char))
        {
            return false;
        }
        for (p, v) in voxels {
            self.set(p, v);
        }
        let d = &mut self.deposits[id];
        d.loads = d.full;
        true
    }
}

fn to_nearest(hearths: &[IVec2], c: IVec2) -> f32 {
    let far = hearths.iter().map(|h| (c - *h).as_vec2().length());
    far.fold(f32::MAX, f32::min)
}

fn push_disc(out: &mut Vec<(IVec3, Voxel)>, mid: IVec3, r: f32, v: Voxel) {
    let n = r.ceil() as i32;
    for x in -n..=n {
        for z in -n..=n {
            if ((x * x + z * z) as f32) <= r * r {
                out.push((mid + ivec3(x, 0, z), v));
            }
        }
    }
}
