//! The front line: where the pull of one town's buildings balances the other's.
//!
//! The idea and the curve come from TacticalBlocksMk2, where soldiers do the pulling. Here only
//! wood and stone that stands in homes, yards and town walls counts, so the line moves as towns
//! build and burn, and never because somebody walked past.
//!
//! A finished building belongs to whoever built it, even across the line: it cuts a hole exactly as
//! big as itself out of the other town's side.

use bevy::math::{IVec2, IVec3, Vec2, Vec3Swizzles, ivec2, vec2};

use super::blueprint::cell_of;
use super::voxel::Material;
use super::world::{CELLS, SIZE, cell_at, cell_index, in_map};
use super::{PLAYER, STEP, Settlement, TeamId};

/// Voxels between the points where the pull is worked out. In between it is interpolated.
const SPACING: i32 = 4;
/// Buildings pull from the middle of squares this wide. Twice the spacing, so that every distance
/// is a whole number of steps and can be looked up.
const BLOCK: i32 = SPACING * 2;
const BLOCKS: i32 = SIZE.x / BLOCK;
const POINTS: i32 = SIZE.x / SPACING + 1;
const TABLE_WIDTH: i32 = POINTS * 2 - 1;
const _: () = assert!(SIZE.x == SIZE.z && SIZE.x % BLOCK == 0);

/// How far a building's pull would reach if the curve had no tail: half the map.
const REACH: f32 = SIZE.x as f32 / 2.0;
/// Where the tail takes over, in the same proportion as in TacticalBlocksMk2.
const JOIN: f32 = REACH * 105.0 / 220.0;
const WOOD: u32 = 1;
const STONE: u32 = 2;
/// What a town's hearth counts for by itself, so a town in ruins can still begin again.
const HEARTH: u32 = 60;
const SECONDS_BETWEEN_SURVEYS: f32 = 1.0;

/// Share of a building's weight that is felt at a distance: `(1 - d / reach)²` close by, then a
/// tail that carries on at the same slope and never quite ends, so the line has no gaps.
fn pull(d: f32) -> f32 {
    let near = |d: f32| (1.0 - d / REACH).powi(2);
    if d <= JOIN {
        return near(d);
    }
    let scale = 3.0 * JOIN * (REACH - JOIN);
    near(JOIN) * (scale / (scale + d * d - JOIN * JOIN)).powi(3)
}

#[derive(Default)]
pub struct Front {
    /// Weight of the buildings in each block of the map, for each team.
    weights: Vec<Vec<u32>>,
    /// The player's pull minus the rival's at each point. Empty while there is only one town.
    balance: Vec<f32>,
    /// [`pull`] at every whole number of steps along X, from `1 - POINTS` up, and along Z.
    table: Vec<f32>,
    /// Points along the line, a few voxels apart. Empty while there is only one town.
    line: Vec<IVec2>,
    /// The team whose finished building covers each cell. Empty while there is only one town.
    built: Vec<Option<u8>>,
    /// Goes up whenever the line may have moved.
    pub revision: u64,
    until_survey: f32,
}

impl Front {
    fn update(&mut self, weights: Vec<Vec<u32>>) {
        if weights == self.weights {
            return;
        }
        self.weights = weights;
        self.revision += 1;
        if self.table.is_empty() {
            let steps = (0..TABLE_WIDTH * POINTS)
                .map(|i| ivec2(i % TABLE_WIDTH + 1 - POINTS, i / TABLE_WIDTH).as_vec2());
            self.table = steps.map(|s| pull(s.length() * SPACING as f32)).collect();
        }
        let mut sources: Vec<(i32, i32, f32)> = Vec::new();
        for (team, weights) in self.weights.iter().enumerate() {
            let sign = if team == PLAYER { 1.0 } else { -1.0 };
            for (i, &w) in weights.iter().enumerate().filter(|(_, w)| **w > 0) {
                let i = i as i32;
                sources.push((i % BLOCKS * 2 + 1, i / BLOCKS * 2 + 1, sign * w as f32));
            }
        }
        self.balance.clear();
        self.balance.resize((POINTS * POINTS) as usize, 0.0);
        // Whole rows at a time, which the compiler turns into vector instructions.
        for (z, row) in (0..).zip(self.balance.as_chunks_mut::<{ POINTS as usize }>().0) {
            for &(sx, sz, w) in &sources {
                let first = (z - sz).abs() * TABLE_WIDTH + POINTS - 1 - sx;
                let felt = &self.table[first as usize..][..POINTS as usize];
                for (sum, felt) in row.iter_mut().zip(felt) {
                    *sum += w * felt;
                }
            }
        }
        self.line = self.trace_line();
    }

    /// The balance at a spot on the ground: above zero on the player's side.
    fn at(&self, p: Vec2) -> f32 {
        let p = (p / SPACING as f32).clamp(Vec2::ZERO, Vec2::splat(POINTS as f32 - 1.001));
        let (lo, part) = (p.floor().as_ivec2(), p.fract());
        let point = |x: i32, z: i32| self.balance[((lo.y + z) * POINTS + lo.x + x) as usize];
        let along = |z: i32| point(0, z) + (point(1, z) - point(0, z)) * part.x;
        along(0) + (along(1) - along(0)) * part.y
    }

    /// The team a cell belongs to: whoever has a finished building there, or else whoever pulls
    /// harder. `None` while there is only one town.
    pub fn side(&self, c: IVec2) -> Option<TeamId> {
        let built = in_map(c).then(|| self.built.get(cell_index(c)).copied());
        let team = built.flatten().flatten().map(TeamId::from);
        team.or_else(|| self.pull_side(c))
    }

    /// The team on whose side of the line a cell lies, whatever is built there. `None` while there
    /// is only one town.
    pub fn pull_side(&self, c: IVec2) -> Option<TeamId> {
        if self.balance.is_empty() {
            return None;
        }
        let ours = self.at(c.as_vec2() + 0.5) > 0.0;
        Some(if ours { PLAYER } else { super::RIVAL })
    }

    /// Whether soldiers of a team have no business at a cell, unless they are on the way to a wall.
    pub(super) fn is_off_limits(&self, team: TeamId, c: IVec2) -> bool {
        let theirs = |side: Option<TeamId>| side.is_some_and(|side| side != team);
        theirs(self.pull_side(c)) || theirs(self.side(c))
    }

    /// Whether soldiers of a team have to keep off a cell. An attack may take them into buildings
    /// that the other town has on their side of the line, such as on to a wall.
    pub(super) fn is_closed(&self, team: TeamId, c: IVec2, attacks: bool) -> bool {
        let theirs = |side: Option<TeamId>| side.is_some_and(|side| side != team);
        let (pull, side) = (theirs(self.pull_side(c)), theirs(self.side(c)));
        if attacks { pull && side } else { pull || side }
    }

    /// Ground under finished buildings that stand on the other town's side of the line.
    pub fn cutouts(&self) -> impl Iterator<Item = IVec2> + '_ {
        let built = self.built.iter().enumerate();
        built.filter_map(|(i, team)| {
            let c = cell_at(i);
            let team = TeamId::from((*team)?);
            (self.pull_side(c) != Some(team)).then_some(c)
        })
    }

    /// Roughly how many voxels a cell is from the line, wherever the line is close.
    pub fn distance(&self, c: IVec2) -> f32 {
        if self.balance.is_empty() {
            return f32::INFINITY;
        }
        let p = c.as_vec2() + 0.5;
        let step = SPACING as f32 / 2.0;
        let slope = |d: Vec2| (self.at(p + d) - self.at(p - d)) / (2.0 * step);
        let slope = vec2(slope(vec2(step, 0.0)), slope(vec2(0.0, step))).length();
        self.at(p).abs() / slope.max(f32::EPSILON)
    }

    /// The direction in which a team's own pull grows, which close to the line leads away from it.
    pub(super) fn retreat(&self, team: TeamId, c: IVec2) -> Option<Vec2> {
        if self.balance.is_empty() {
            return None;
        }
        let p = c.as_vec2() + 0.5;
        let step = SPACING as f32 / 2.0;
        let slope = |d: Vec2| self.at(p + d) - self.at(p - d);
        let slope = vec2(slope(vec2(step, 0.0)), slope(vec2(0.0, step)));
        let ours = if team == PLAYER { slope } else { -slope };
        ours.try_normalize()
    }

    /// Points along the line, a few voxels apart.
    pub fn line(&self) -> &[IVec2] {
        &self.line
    }

    /// Whether a cell is at most this many voxels from the line, however far that is. Unlike
    /// [`Front::distance`], this holds far from the line too.
    pub fn is_within(&self, c: IVec2, voxels: i32) -> bool {
        let near = |p: &IVec2| (*p - c).length_squared() <= voxels * voxels;
        self.line.iter().any(near)
    }

    fn trace_line(&self) -> Vec<IVec2> {
        let ours = |x: i32, z: i32| self.balance[(z * POINTS + x) as usize] > 0.0;
        let mut line = Vec::new();
        for z in 0..POINTS - 1 {
            for x in 0..POINTS - 1 {
                if ours(x, z) != ours(x + 1, z) || ours(x, z) != ours(x, z + 1) {
                    line.push(ivec2(x, z) * SPACING + SPACING / 2);
                }
            }
        }
        line
    }

    /// Percentage of the map on the player's side.
    pub fn share(&self) -> usize {
        let ours = self.balance.iter().filter(|b| **b > 0.0).count();
        ours * 100 / self.balance.len().max(1)
    }
}

impl Settlement {
    pub(super) fn tick_front(&mut self) {
        self.plan.front.until_survey -= STEP;
        if self.plan.front.until_survey <= 0.0 {
            self.survey();
        }
    }

    /// Marks the ground under finished buildings. One that gets damaged keeps every cell where at
    /// least half of it still stands, so repairs give nothing away.
    fn mark_buildings(&mut self) {
        // Voxels that stand, and voxels there should be, on each cell.
        let mut state = vec![(0u16, 0u16); CELLS];
        for (&at, part) in &self.blueprint.parts {
            if !part.voxel.is_air() {
                let (stands, wanted) = &mut state[cell_index(cell_of(at))];
                *stands += u16::from(self.world.get(at) == part.voxel);
                *wanted += 1;
            }
        }
        let unfinished = self.unfinished_sites();
        let mut built = vec![None; CELLS];
        for (i, site) in self.blueprint.sites.iter().enumerate() {
            if !site.kind.is_building() {
                continue;
            }
            let team = Some(site.team as u8);
            for &c in &site.cells {
                let k = cell_index(c);
                let (stands, wanted) = state[k];
                let kept = self.plan.front.built.get(k) == Some(&team) && stands * 2 >= wanted;
                if stands > 0 && (kept || !unfinished.contains(&i)) {
                    built[k] = team;
                }
            }
        }
        if built != self.plan.front.built {
            self.plan.front.built = built;
            self.plan.front.revision += 1;
        }
    }

    /// Weighs what is standing in each town and draws the front line again.
    pub(super) fn survey(&mut self) {
        self.plan.front.until_survey = SECONDS_BETWEEN_SURVEYS;
        if self.teams.len() < 2 {
            return;
        }
        let block = |c: IVec2| (c.y / BLOCK * BLOCKS + c.x / BLOCK) as usize;
        let mut weights = vec![vec![0; (BLOCKS * BLOCKS) as usize]; self.teams.len()];
        for (team, weights) in self.teams.iter().zip(&mut weights) {
            weights[block(team.hearth)] += HEARTH;
        }
        for (at, part) in &self.blueprint.parts {
            let at: IVec3 = *at;
            let site = &self.blueprint.sites[part.site];
            let weight = match part.voxel.material() {
                Some(Material::Wood) => WOOD,
                Some(Material::Stone) => STONE,
                _ => continue,
            };
            if site.kind.is_building() && self.world.get(at) == part.voxel {
                weights[site.team][block(at.xz())] += weight;
            }
        }
        self.plan.front.update(weights);
        self.mark_buildings();
    }
}
