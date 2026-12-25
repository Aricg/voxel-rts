//! The building rules: turns the painted plan into the voxels that should stand there.
//!
//! Nothing here is incremental. Every change to the plan produces a complete new blueprint, and
//! the villagers work through the difference between it and the world. That is why merging,
//! splitting and extending buildings need no special cases.

use bevy::math::{IVec2, IVec3, Vec3Swizzles, ivec2, ivec3};
use bevy::platform::collections::HashMap;

use super::TeamId;
use super::farm::{Bed, CropKind};
use super::plan::{Cell, Memory, Plan};
use super::rng::hash;
use super::voxel::{LIVERIES, Voxel};
use super::world::{CELLS, World, cell_index, in_map};

pub const SIDES: [IVec2; 4] = [
    IVec2::new(1, 0),
    IVec2::new(-1, 0),
    IVec2::new(0, 1),
    IVec2::new(0, -1),
];

const AROUND: [IVec2; 8] = [
    IVec2::new(1, 0),
    IVec2::new(-1, 0),
    IVec2::new(0, 1),
    IVec2::new(0, -1),
    IVec2::new(1, 1),
    IVec2::new(-1, 1),
    IVec2::new(1, -1),
    IVec2::new(-1, -1),
];

/// The narrowest patch of home zone that gets walls and a roof. Anything thinner is garden.
pub const MIN_WIDTH: i32 = 5;
pub const MAX_LEVEL: u8 = 3;
/// How far a path may stop short of a wall and still get a door or a gap in a fence.
const DOOR_REACH: i32 = 3;
/// Fields are a quilt of plots this wide, each with its own crop and direction of rows.
const PLOT: i32 = 13;
/// The smallest field that gets a scarecrow.
const SCARECROW_FIELD: usize = 100;

/// The order in which one site is worked on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Phase {
    Clear,
    Ground,
    Walls,
    Roof,
    Details,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SiteKind {
    Home,
    Yard,
    Farm,
    Path,
    Garden,
    /// One stretch of town wall.
    Wall,
}

impl SiteKind {
    /// Whether it pulls on the front line, and holds its own ground across it.
    pub fn is_building(self) -> bool {
        matches!(self, Self::Home | Self::Yard | Self::Wall)
    }

    /// Whether soldiers of the other town burn it down.
    pub(super) fn is_raided(self) -> bool {
        matches!(self, Self::Home | Self::Yard | Self::Farm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub voxel: Voxel,
    pub site: usize,
    pub phase: Phase,
}

/// One connected building, yard, path network or garden.
#[derive(Clone, Debug)]
pub struct Site {
    pub team: TeamId,
    pub kind: SiteKind,
    pub cells: Vec<IVec2>,
    pub floor: i32,
    pub level: u8,
    /// Wall cells that were opened as doorways.
    pub doors: Vec<IVec2>,
}

/// One way through a town wall, which may be part of several stretches of it.
pub struct Gateway {
    pub team: TeamId,
    pub cells: Vec<IVec2>,
    /// What the doors across the middle are made of.
    pub doors: Vec<IVec3>,
}

#[derive(Default)]
pub struct Blueprint {
    /// Voxels that differ from, or insist on, the natural ground.
    pub parts: HashMap<IVec3, Part>,
    pub sites: Vec<Site>,
    /// Ground cells inside yards where stock can be piled.
    pub pile_cells: Vec<IVec2>,
    /// The water in the middle of each well.
    pub wells: Vec<IVec2>,
    /// Where crops belong.
    pub beds: Vec<Bed>,
    /// Voxels on top of town walls with room to stand, and the site each belongs to.
    pub walkway: Vec<(usize, IVec3)>,
    /// The ways through town walls.
    pub gateways: Vec<Gateway>,
}

impl Blueprint {
    /// Applies the rules to the whole plan. Updates the plan's memory of floors and storeys.
    ///
    /// Teams share one blueprint, so no two of them ever want different things in the same spot.
    /// The border between them keeps their cells from joining up. `hearths` has one per team.
    pub fn draw(world: &World, plan: &mut Plan, hearths: &[IVec2]) -> Self {
        let mut draft = Self::default();
        let homes: Vec<IVec2> = plan.cells_of(Cell::Home).collect();
        let (bodies, gardens) = open_up(&homes);

        for cells in connected(&bodies) {
            draft.home(world, plan, cells);
        }
        for cells in connected(&plan.cells_of(Cell::Yard).collect::<Vec<_>>()) {
            draft.yard(world, plan, cells, hearths);
        }
        for cells in connected(&plan.cells_of(Cell::Farm).collect::<Vec<_>>()) {
            draft.farm(world, plan, cells);
        }
        for cells in connected(&plan.cells_of(Cell::Path).collect::<Vec<_>>()) {
            draft.path(world, plan, cells);
        }
        draft.walls(world, plan, hearths);
        for cells in connected(&gardens) {
            draft.garden(world, plan, cells);
        }
        for site in 0..draft.sites.len() {
            draft.surroundings(world, plan, site);
        }
        draft
    }

    /// Adds a voxel unless an earlier rule already claimed the spot.
    pub(super) fn put(&mut self, p: IVec3, voxel: Voxel, site: usize, phase: Phase) {
        self.parts.entry(p).or_insert(Part { voxel, site, phase });
    }

    /// Levels one column to `floor`: fills below it and digs away anything above.
    fn level_column(&mut self, world: &World, c: IVec2, floor: i32, top: Voxel, site: usize) {
        for y in world.ground(c) + 1..floor {
            self.put(ivec3(c.x, y, c.y), Voxel::Foundation, site, Phase::Ground);
        }
        self.put(ivec3(c.x, floor, c.y), top, site, Phase::Ground);
        for y in floor + 1..=world.surface(c) {
            self.put(ivec3(c.x, y, c.y), Voxel::Air, site, Phase::Clear);
        }
    }

    fn home(&mut self, world: &World, plan: &mut Plan, cells: Vec<IVec2>) {
        let site = self.sites.len();
        let team = team_of(plan, &cells);
        let livery = &LIVERIES[team];
        let memory = remember(world, plan, &cells);
        let floor = memory.floor as i32;
        let depth = Depth::new(&cells);
        let wall_top = floor + 1 + 4 * memory.level as i32;
        let roof = livery.roofs[memory.style as usize % livery.roofs.len()];

        let doors = find_doors(plan, &cells, &depth);
        for door in &doors {
            // The opening itself needs no voxels, only something over it.
            for y in 4..=5 {
                self.put(at(door.cell, floor + y), Voxel::Timber, site, Phase::Walls);
            }
            // Pave the gap between the door and the path, level with the floor.
            for step in 1..door.gap {
                let c = door.cell + door.out * step;
                if plan.get(c) == Cell::Empty && !world.is_water(c) {
                    self.level_column(world, c, floor, Voxel::Paving, site);
                }
            }
        }

        for &c in &cells {
            let d = depth.at(c);
            let edge = d == 1;
            let top = if edge {
                Voxel::Foundation
            } else {
                Voxel::Floor
            };
            self.level_column(world, c, floor, top, site);

            if edge && !doors.iter().any(|door| door.cell == c) {
                for y in floor + 1..=wall_top {
                    let v = wall_voxel(c, y - floor, memory.level, &depth);
                    self.put(at(c, y), v, site, Phase::Walls);
                }
            } else if edge {
                for y in floor + 6..=wall_top {
                    let v = wall_voxel(c, y - floor, memory.level, &depth);
                    self.put(at(c, y), v, site, Phase::Walls);
                }
            }

            // A hipped roof: the further from the outside, the higher.
            let y = wall_top + roof_rise(d);
            let highest = AROUND.iter().all(|s| depth.at(c + *s) <= d);
            let v = if highest && d > 2 { livery.ridge } else { roof };
            self.put(at(c, y), v, site, Phase::Roof);
        }

        // Eaves hang one voxel out over whatever is next door.
        for c in rim(&cells, &depth) {
            let taken = matches!(plan.get(c), Cell::Home | Cell::Wall | Cell::Gate);
            if !taken && world.surface(c) < wall_top {
                self.put(at(c, wall_top), roof, site, Phase::Roof);
            }
        }

        // One chimney for every hundred or so cells, always away from the walls.
        let mut inner: Vec<IVec2> = cells
            .iter()
            .copied()
            .filter(|c| depth.at(*c) == 2)
            .collect();
        inner.sort_by(|a, b| hash(a.x, a.y, 31).total_cmp(&hash(b.x, b.y, 31)));
        for &c in inner.iter().take(1 + cells.len() / 160) {
            for y in floor + 1..=wall_top + 5 {
                self.parts.insert(
                    at(c, y),
                    Part {
                        voxel: Voxel::Chimney,
                        site,
                        phase: Phase::Roof,
                    },
                );
            }
        }

        // A lantern beside each door.
        for door in &doors {
            let along = ivec2(door.out.y.abs(), door.out.x.abs());
            for side in [-1, 1] {
                let wall = door.cell + along * side;
                let is_door = doors.iter().any(|d| d.cell == wall);
                if depth.at(wall) == 1 && !is_door && depth.at(wall + door.out) == 0 {
                    self.put(
                        at(wall + door.out, floor + 4),
                        Voxel::Lantern,
                        site,
                        Phase::Details,
                    );
                    break;
                }
            }
        }

        self.sites.push(Site {
            team,
            kind: SiteKind::Home,
            cells,
            floor,
            level: memory.level,
            doors: doors.iter().map(|d| d.cell).collect(),
        });
    }

    fn yard(&mut self, world: &World, plan: &mut Plan, cells: Vec<IVec2>, hearths: &[IVec2]) {
        let site = self.sites.len();
        let team = team_of(plan, &cells);
        let hearth = hearths.get(team).copied();
        let memory = remember(world, plan, &cells);
        let floor = memory.floor as i32;
        let depth = Depth::new(&cells);
        let near_hearth =
            |c: IVec2, r: i32| hearth.is_some_and(|h| (h - c).abs().max_element() <= r);

        for &c in &cells {
            self.level_column(world, c, floor, Voxel::Packed, site);
            if depth.at(c) == 1 {
                // Fence the edge, but leave it open towards whatever people come from.
                if !is_near(plan, c, &[Cell::Path, Cell::Home, Cell::Farm]) {
                    self.fence(c, floor, site);
                }
            } else if depth.at(c) > 2
                && !near_hearth(c, 3)
                && c.x.rem_euclid(4) < 3
                && c.y.rem_euclid(4) < 3
            {
                self.pile_cells.push(c);
            }
        }
        if let Some(h) = hearth.filter(|h| cells.contains(h)) {
            self.put(at(h, floor + 1), Voxel::Fire, site, Phase::Details);
            for s in SIDES {
                self.put(at(h + s, floor + 1), Voxel::Hearth, site, Phase::Details);
            }
            // The team's flag, on a pole tall enough to see from across the map.
            let pole = h + ivec2(-3, 3);
            if cells.contains(&pole) {
                for y in 1..=10 {
                    self.put(at(pole, floor + y), Voxel::Timber, site, Phase::Walls);
                }
                for (x, y) in (1..=4).flat_map(|x| (8..=10).map(move |y| (x, y))) {
                    let p = at(pole + ivec2(x, 0), floor + y);
                    self.put(p, LIVERIES[team].cloth, site, Phase::Details);
                }
            }
        }
        // A well by the hearth, for when something catches fire.
        if let Some(h) = hearth {
            let well = h + ivec2(0, -4);
            let rim = SIDES.map(|s| well + s);
            if cells.contains(&well) && rim.iter().all(|c| cells.contains(c)) {
                self.pile_cells.retain(|c| *c != well && !rim.contains(c));
                self.put(at(well, floor + 1), Voxel::Water, site, Phase::Details);
                for c in rim {
                    self.put(at(c, floor + 1), Voxel::Well, site, Phase::Walls);
                }
                for x in -1..=1 {
                    let c = well + ivec2(x, 0);
                    if x != 0 {
                        for y in 2..=4 {
                            self.put(at(c, floor + y), Voxel::Timber, site, Phase::Walls);
                        }
                    }
                    self.put(at(c, floor + 5), Voxel::RoofBrown, site, Phase::Roof);
                }
                self.wells.push(well);
            }
        }
        self.sites.push(Site {
            team,
            kind: SiteKind::Yard,
            cells,
            floor,
            level: 1,
            doors: Vec::new(),
        });
    }

    fn fence(&mut self, c: IVec2, floor: i32, site: usize) {
        self.put(at(c, floor + 1), Voxel::Fence, site, Phase::Walls);
        if (c.x + c.y) % 3 == 0 {
            self.put(at(c, floor + 2), Voxel::Fence, site, Phase::Walls);
        }
    }

    /// Fields follow the lie of the land instead of levelling it, so slopes become terraces.
    fn farm(&mut self, world: &World, plan: &Plan, cells: Vec<IVec2>) {
        let site = self.sites.len();
        let depth = Depth::new(&cells);
        // Strips too thin for a fence are planted right up to the edge.
        let fenced = cells.iter().any(|c| depth.at(*c) > 2);
        let is_edge = |c: IVec2| fenced && depth.at(c) == 1;

        let mut fence: Vec<IVec2> = cells.iter().copied().filter(|c| is_edge(*c)).collect();
        let around = fence.len();
        fence.retain(|c| !is_near(plan, *c, &[Cell::Path, Cell::Home, Cell::Yard]));
        if fence.len() == around {
            // Nothing leads here yet, so leave a gate.
            let gate = fence
                .iter()
                .copied()
                .filter(|c| SIDES.iter().filter(|s| depth.at(*c + **s) == 0).count() == 1)
                .min_by(|a, b| hash(a.x, a.y, 17).total_cmp(&hash(b.x, b.y, 17)));
            fence.retain(|c| Some(*c) != gate);
        }
        for c in fence {
            self.fence(c, world.ground(c), site);
        }

        let scarecrow = cells
            .iter()
            .copied()
            .filter(|_| cells.len() >= SCARECROW_FIELD)
            .max_by(|a, b| {
                let rank = |c: &IVec2| (depth.at(*c), hash(c.x, c.y, 43));
                rank(a).partial_cmp(&rank(b)).expect("no NaN")
            });
        if let Some(c) = scarecrow {
            let g = world.ground(c);
            for (offset, voxel) in [
                (ivec3(0, 1, 0), Voxel::Timber),
                (ivec3(0, 2, 0), Voxel::Straw),
                (ivec3(1, 2, 0), Voxel::Timber),
                (ivec3(-1, 2, 0), Voxel::Timber),
                (ivec3(0, 3, 0), Voxel::Straw),
            ] {
                self.put(at(c, g) + offset, voxel, site, Phase::Details);
            }
        }

        for &c in &cells {
            let soil = world.ground(c);
            // Plots and rows sit at fixed places on the map, so extending a field or cutting it
            // in two never moves what is already planted.
            let plot = c.div_euclid(ivec2(PLOT, PLOT));
            let inside = c.rem_euclid(ivec2(PLOT, PLOT));
            let across = if hash(plot.x, plot.y, 37) < 0.5 {
                inside.x
            } else {
                inside.y
            };
            let balk = inside.x == 0 || inside.y == 0;
            let near_scarecrow = scarecrow.is_some_and(|s| s.y == c.y && (s.x - c.x).abs() <= 1);
            let planted = !is_edge(c) && !balk && across % 3 != 0 && !near_scarecrow;
            let top = if planted {
                Voxel::Tilled
            } else {
                Voxel::Furrow
            };
            self.put(at(c, soil), top, site, Phase::Ground);
            if planted {
                let roll = hash(plot.x, plot.y, 39);
                let kind = if roll < 0.55 {
                    CropKind::Wheat
                } else if roll < 0.8 {
                    CropKind::Greens
                } else {
                    CropKind::Pumpkin
                };
                self.beds.push(Bed {
                    cell: c,
                    soil,
                    kind,
                });
            }
        }
        self.sites.push(Site {
            team: team_of(plan, &cells),
            kind: SiteKind::Farm,
            floor: world.ground(cells[0]),
            cells,
            level: 1,
            doors: Vec::new(),
        });
    }

    fn path(&mut self, world: &World, plan: &Plan, cells: Vec<IVec2>) {
        let site = self.sites.len();
        for &c in &cells {
            let v = if world.is_water(c) {
                Voxel::Bridge
            } else if hash(c.x, c.y, 3) < 0.3 {
                Voxel::PavingWorn
            } else {
                Voxel::Paving
            };
            self.put(at(c, world.surface(c)), v, site, Phase::Ground);
        }
        self.sites.push(Site {
            team: team_of(plan, &cells),
            kind: SiteKind::Path,
            floor: world.surface(cells[0]),
            cells,
            level: 1,
            doors: Vec::new(),
        });
    }

    /// Slivers of home zone too thin to stand up a room become hedges and flower beds.
    fn garden(&mut self, world: &World, plan: &Plan, cells: Vec<IVec2>) {
        let site = self.sites.len();
        for &c in &cells {
            let v = if hash(c.x, c.y, 5) < 0.45 {
                Voxel::Bush
            } else {
                flower(c)
            };
            self.put(at(c, world.ground(c) + 1), v, site, Phase::Details);
        }
        self.sites.push(Site {
            team: team_of(plan, &cells),
            kind: SiteKind::Garden,
            floor: world.ground(cells[0]),
            cells,
            level: 1,
            doors: Vec::new(),
        });
    }

    /// Small things that gather along the outside of a home. Bigger homes collect more.
    fn surroundings(&mut self, world: &World, plan: &Plan, site: usize) {
        let s = &self.sites[site];
        if s.kind != SiteKind::Home {
            return;
        }
        let (floor, level) = (s.floor, s.level);
        let depth = Depth::new(&s.cells);
        for c in rim(&s.cells, &depth) {
            let ground = world.ground(c);
            let paved =
                self.parts.contains_key(&at(c, ground)) || self.parts.contains_key(&at(c, floor));
            if plan.get(c) != Cell::Empty
                || paved
                || world.is_water(c)
                || (ground - floor).abs() > 1
            {
                continue;
            }
            let roll = hash(c.x, c.y, 11);
            let v = if roll < 0.16 {
                flower(c)
            } else if roll < 0.16 + 0.08 * level as f32 {
                Voxel::Bush
            } else if level > 1 && roll > 0.95 {
                Voxel::Barrel
            } else {
                continue;
            };
            self.put(at(c, ground + 1), v, site, Phase::Details);
        }
    }
}

pub(super) fn at(c: IVec2, y: i32) -> IVec3 {
    ivec3(c.x, y, c.y)
}

/// The team a group of touching cells belongs to. They always share one.
fn team_of(plan: &Plan, cells: &[IVec2]) -> TeamId {
    plan.owner(cells[0]).unwrap_or_default()
}

/// Whether any of these kinds of cell is within a door's reach.
pub(super) fn is_near(plan: &Plan, c: IVec2, kinds: &[Cell]) -> bool {
    let r = -DOOR_REACH..=DOOR_REACH;
    r.clone().any(|x| {
        r.clone()
            .any(|z| kinds.contains(&plan.get(c + ivec2(x, z))))
    })
}

fn flower(c: IVec2) -> Voxel {
    match (hash(c.x, c.y, 13) * 3.0) as u32 {
        0 => Voxel::FlowerRed,
        1 => Voxel::FlowerYellow,
        _ => Voxel::FlowerWhite,
    }
}

/// How far the roof at depth `d` sits above the top of the wall. Wide halls flatten out.
fn roof_rise(d: i32) -> i32 {
    d.min(6) + (d - 6).max(0) / 3
}

/// The wall pattern: timber posts on a fixed rhythm, windows between them, a beam per storey.
/// `h` counts up from the floor. Positions come from the map, so a longer wall keeps its posts.
fn wall_voxel(c: IVec2, h: i32, level: u8, depth: &Depth) -> Voxel {
    let outs: Vec<IVec2> = SIDES
        .into_iter()
        .filter(|s| depth.at(c + *s) == 0)
        .collect();
    let corner = outs.len() != 1;
    let along = if corner {
        0
    } else if outs[0].x != 0 {
        c.y
    } else {
        c.x
    };
    let storey = (h - 1) / 4;
    let row = h - storey * 4;
    let top = 1 + 4 * level as i32;
    // The street level turns to stone once a home has grown.
    let stone = storey == 0 && level > 1;
    if !corner && along.rem_euclid(4) == 2 && (row == 2 || row == 3) && h < top {
        return Voxel::Glass;
    }
    if h == 1 && level == 1 {
        return Voxel::StoneWall;
    }
    if h == top || (row == 1 && storey > 0) || corner || (along.rem_euclid(4) == 0 && !stone) {
        return Voxel::Timber;
    }
    if stone {
        Voxel::StoneWall
    } else {
        Voxel::Plaster
    }
}

struct Door {
    cell: IVec2,
    out: IVec2,
    /// Distance from the wall to the path or yard it opens on to.
    gap: i32,
}

/// Opens one doorway in every stretch of wall that a path or yard reaches, and more in long
/// stretches. A home that nothing reaches still gets a single door.
fn find_doors(plan: &Plan, cells: &[IVec2], depth: &Depth) -> Vec<Door> {
    let mut doors = Vec::new();
    for out in SIDES {
        let along = ivec2(out.y.abs(), out.x.abs());
        let reach = |c: IVec2| -> Option<i32> {
            let flat =
                depth.at(c) == 1 && SIDES.iter().filter(|s| depth.at(c + **s) == 0).count() == 1;
            if !flat || depth.at(c + out) != 0 {
                return None;
            }
            for step in 1..=DOOR_REACH {
                match plan.get(c + out * step) {
                    Cell::Path | Cell::Yard | Cell::Farm => return Some(step),
                    Cell::Home | Cell::Wall | Cell::Gate => return None,
                    Cell::Empty => {}
                }
            }
            None
        };
        for &start in cells {
            if reach(start).is_none() || reach(start - along).is_some() {
                continue;
            }
            let run: Vec<(IVec2, i32)> = (0..)
                .map(|i| start + along * i)
                .map_while(|c| reach(c).map(|gap| (c, gap)))
                .collect();
            let count = (run.len() / 14).max(1);
            for n in 0..count {
                let mid = run.len() * (2 * n + 1) / (2 * count);
                let width = if run.len() >= 5 { 2 } else { 1 };
                for (cell, gap) in run.iter().skip(mid + 1 - width).take(width) {
                    doors.push(Door {
                        cell: *cell,
                        out,
                        gap: *gap,
                    });
                }
            }
        }
    }
    if doors.is_empty() {
        let candidate = cells
            .iter()
            .filter(|c| depth.at(**c) == 1)
            .filter_map(|c| {
                let mut outs = SIDES.into_iter().filter(|s| depth.at(*c + *s) == 0);
                match (outs.next(), outs.next()) {
                    (Some(out), None) => Some((*c, out)),
                    _ => None,
                }
            })
            .min_by(|(a, _), (b, _)| hash(a.x, a.y, 17).total_cmp(&hash(b.x, b.y, 17)));
        if let Some((cell, out)) = candidate {
            doors.push(Door { cell, out, gap: 1 });
        }
    }
    doors
}

/// Agrees on one floor height, storey count and roof colour for a building, keeping what most of
/// it already had. New ground takes the median height of the land.
fn remember(world: &World, plan: &mut Plan, cells: &[IVec2]) -> Memory {
    let mut votes: HashMap<Memory, usize> = HashMap::default();
    let mut level = 1;
    for c in cells {
        let m = plan.memory[cell_index(*c)];
        if m.floor > 0 {
            *votes.entry(m).or_default() += 1;
            level = level.max(m.level);
        }
    }
    let winner = votes
        .into_iter()
        .max_by_key(|(m, n)| (*n, m.floor, m.style))
        .map(|(m, _)| m);
    let mut memory = winner.unwrap_or_else(|| {
        let mut heights: Vec<i32> = cells.iter().map(|c| world.ground(*c)).collect();
        heights.sort_unstable();
        Memory {
            floor: heights[heights.len() / 2].max(super::world::WATER + 1) as u8,
            level: 1,
            style: (hash(cells[0].x, cells[0].y, 23) * LIVERIES[0].roofs.len() as f32) as u8,
        }
    });
    memory.level = level.min(MAX_LEVEL);
    for c in cells {
        plan.memory[cell_index(*c)] = memory;
    }
    memory
}

/// Cells just outside a building, including diagonally.
fn rim(cells: &[IVec2], depth: &Depth) -> Vec<IVec2> {
    let mut out: Vec<IVec2> = cells
        .iter()
        .filter(|c| depth.at(**c) == 1)
        .flat_map(|c| AROUND.into_iter().map(move |s| *c + s))
        .filter(|c| in_map(*c) && depth.at(*c) == 0)
        .collect();
    out.sort_by_key(|c| (c.y, c.x));
    out.dedup();
    out
}

/// Splits cells into those that fit a `MIN_WIDTH` square inside the zone and those that do not.
fn open_up(cells: &[IVec2]) -> (Vec<IVec2>, Vec<IVec2>) {
    let mut zone = vec![false; CELLS];
    for c in cells {
        zone[cell_index(*c)] = true;
    }
    let mut fits = vec![false; CELLS];
    let square = || (0..MIN_WIDTH * MIN_WIDTH).map(|i| ivec2(i % MIN_WIDTH, i / MIN_WIDTH));
    for c in cells {
        if square().all(|o| in_map(*c + o) && zone[cell_index(*c + o)]) {
            for o in square() {
                fits[cell_index(*c + o)] = true;
            }
        }
    }
    cells.iter().partition(|c| fits[cell_index(**c)])
}

/// Groups cells that touch, including at corners.
pub fn connected(cells: &[IVec2]) -> Vec<Vec<IVec2>> {
    let mut left = vec![false; CELLS];
    for c in cells {
        left[cell_index(*c)] = true;
    }
    let mut groups = Vec::new();
    for &start in cells {
        if !std::mem::take(&mut left[cell_index(start)]) {
            continue;
        }
        let mut group = vec![start];
        let mut next = 0;
        while next < group.len() {
            let c = group[next];
            next += 1;
            for s in AROUND {
                let q = c + s;
                if in_map(q) && std::mem::take(&mut left[cell_index(q)]) {
                    group.push(q);
                }
            }
        }
        group.sort_by_key(|c| (c.y, c.x));
        groups.push(group);
    }
    groups
}

/// Distance of every cell of a shape from its outside: 0 outside, 1 on the edge, and so on.
pub struct Depth {
    lo: IVec2,
    size: IVec2,
    depth: Vec<i32>,
}

impl Depth {
    pub fn new(cells: &[IVec2]) -> Self {
        let lo = cells.iter().copied().reduce(IVec2::min).unwrap_or_default() - 1;
        let hi = cells.iter().copied().reduce(IVec2::max).unwrap_or_default() + 1;
        let size = hi - lo + 1;
        let mut out = Self {
            lo,
            size,
            depth: vec![0; (size.x * size.y) as usize],
        };
        for c in cells {
            let i = out.index(*c).expect("cell inside its own bounds");
            out.depth[i] = i32::MAX;
        }
        // Peel the shape one ring at a time.
        let mut ring: Vec<IVec2> = cells.to_vec();
        let mut d = 1;
        while !ring.is_empty() {
            let (edge, rest): (Vec<IVec2>, Vec<IVec2>) = ring
                .into_iter()
                .partition(|c| AROUND.iter().any(|s| out.at(*c + *s) < d));
            for c in edge {
                let i = out.index(c).expect("cell inside its own bounds");
                out.depth[i] = d;
            }
            ring = rest;
            d += 1;
        }
        out
    }

    fn index(&self, c: IVec2) -> Option<usize> {
        let q = c - self.lo;
        (q.x >= 0 && q.y >= 0 && q.x < self.size.x && q.y < self.size.y)
            .then(|| (q.y * self.size.x + q.x) as usize)
    }

    pub fn at(&self, c: IVec2) -> i32 {
        self.index(c).map_or(0, |i| self.depth[i])
    }
}

/// Ground cell under a voxel position.
pub fn cell_of(p: IVec3) -> IVec2 {
    p.xz()
}
