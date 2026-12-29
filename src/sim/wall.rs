//! Town walls: ramparts that follow the land, towers at their corners, and gates where paths
//! cross them.

use std::collections::BTreeMap;

use super::maps::{HashMap, HashSet};
use bevy::math::{IVec2, ivec2, ivec3};

use super::TeamId;
use super::blueprint::{Blueprint, Depth, Gateway, Phase, SIDES, Site, SiteKind, at};
use super::gate::Passage;
use super::plan::{Cell, Plan, stamp};
use super::rng::hash;
use super::voxel::{LIVERIES, Voxel};
use super::world::{CELLS, World, cell_index, in_map};

/// Height above the highest ground nearby, so the top stays fairly level on a slope.
const HEIGHT: i32 = 7;
/// How much higher towers and the stone over a gate stand.
const TOWER: i32 = 4;
const GATEHOUSE: i32 = 2;
/// Headroom in a gate.
pub(super) const ARCH: i32 = 4;
/// The thickest wall that a path still opens all the way through.
const THICKEST: i32 = 8;
const BETWEEN_TOWERS: i32 = 22;
/// Walls are built in stretches this long, so several gangs can work at once and a tree in the
/// way only holds up its own stretch.
const STRETCH: i32 = 16;

impl Blueprint {
    pub(super) fn walls(&mut self, world: &World, plan: &Plan, hearths: &[IVec2]) {
        let mut cells: Vec<IVec2> = plan.cells_of(Cell::Wall).collect();
        cells.extend(plan.cells_of(Cell::Gate));
        if cells.is_empty() {
            return;
        }
        let gates = find_gates(world, plan, hearths);
        let depth = Depth::new(&cells);
        let mut tops: HashMap<IVec2, i32> = HashMap::default();
        for &c in &cells {
            let near = stamp(c, 7).into_iter().filter(|q| depth.at(*q) > 0);
            let ground = near.map(|q| world.surface(q)).max().unwrap_or(0);
            let gatehouse = stamp(c, 5).iter().any(|q| gates.contains(q));
            let extra = if gatehouse { GATEHOUSE } else { 0 };
            tops.insert(c, ground + HEIGHT + extra);
        }

        // Towers stick out of the wall, so they bring a few cells of their own.
        let mut in_tower: HashSet<IVec2> = HashSet::default();
        let towers = find_towers(world, plan, &cells, &gates, &depth);
        for &t in &towers {
            let round = |c: &IVec2| (*c - t).abs().min_element() < 2;
            let base: Vec<IVec2> = stamp(t, 5).into_iter().filter(round).collect();
            let top = base.iter().filter_map(|c| tops.get(c)).max().unwrap_or(&0) + TOWER;
            for c in base {
                if tops.insert(c, top).is_none() {
                    cells.push(c);
                }
                in_tower.insert(c);
            }
        }

        let hung = self.gateways(world, plan, &gates);
        let mut stretches: BTreeMap<(TeamId, i32, i32), Vec<IVec2>> = BTreeMap::new();
        for c in cells {
            let s = c.div_euclid(ivec2(STRETCH, STRETCH));
            // The foot of a tower may stand just outside what was painted.
            let team = team_of(plan, c);
            stretches.entry((team, s.y, s.x)).or_default().push(c);
        }
        for ((team, ..), cells) in stretches {
            let site = self.sites.len();
            for &c in &cells {
                let (ground, top) = (world.surface(c), tops[&c]);
                let mut foot = ground + 1;
                if gates.contains(&c) {
                    self.put(at(c, ground), Voxel::Paving, site, Phase::Ground);
                    foot += ARCH;
                    self.put(at(c, foot), Voxel::Timber, site, Phase::Walls);
                }
                if hung.contains(&c) {
                    for y in ground + 1..=ground + ARCH {
                        self.put(at(c, y), Voxel::Door, site, Phase::Details);
                    }
                }
                for y in foot..=top {
                    self.put(at(c, y), stone(c, y), site, Phase::Walls);
                }
                let tower = in_tower.contains(&c);
                let edge = SIDES
                    .iter()
                    .any(|s| tops.get(&(c + *s)).is_none_or(|t| *t < top - 1));
                let tooth = if tower {
                    (c.x + c.y).rem_euclid(2) == 0
                } else {
                    (c.x + c.y).rem_euclid(4) < 2
                };
                if edge && tooth {
                    self.put(at(c, top + 1), Voxel::Rampart, site, Phase::Walls);
                } else if !gates.contains(&c) && !towers.contains(&c) {
                    self.walkway.push((site, at(c, top)));
                }
                if towers.contains(&c) {
                    for y in 1..=5 {
                        self.put(at(c, top + y), Voxel::Timber, site, Phase::Details);
                    }
                    for (x, y) in [(1, 5), (2, 5), (1, 4), (2, 4), (3, 5)] {
                        let p = ivec3(c.x + x, top + y, c.y);
                        self.put(p, LIVERIES[team].cloth, site, Phase::Details);
                    }
                }
            }
            self.sites.push(Site {
                team,
                kind: SiteKind::Wall,
                floor: world.surface(cells[0]),
                doors: cells
                    .iter()
                    .copied()
                    .filter(|c| gates.contains(c))
                    .collect(),
                cells,
                level: 1,
            });
        }
    }

    /// Finds out which gate cells make up each way through a wall. Returns those with doors.
    fn gateways(&mut self, world: &World, plan: &Plan, gates: &HashSet<IVec2>) -> HashSet<IVec2> {
        let mut cells: Vec<IVec2> = gates.iter().copied().collect();
        cells.sort_by_key(|c| (c.y, c.x));
        let mut left = gates.clone();
        let mut hung = HashSet::default();
        for c in cells {
            if !left.swap_remove(&c) {
                continue;
            }
            let mut cells = vec![c];
            let mut next = 0;
            while next < cells.len() {
                let c = cells[next];
                next += 1;
                cells.extend(
                    SIDES
                        .map(|s| c + s)
                        .into_iter()
                        .filter(|q| left.swap_remove(q)),
                );
            }
            let middle = Passage::new(plan, &cells).middle();
            let doors = middle.iter().flat_map(|c| {
                let ground = world.surface(*c);
                (ground + 1..=ground + ARCH).map(|y| at(*c, y))
            });
            self.gateways.push(Gateway {
                team: team_of(plan, c),
                doors: doors.collect(),
                cells,
            });
            hung.extend(middle);
        }
        hung
    }
}

/// Whose wall a cell is part of.
fn team_of(plan: &Plan, c: IVec2) -> TeamId {
    plan.owner(c).or(plan.last_owner(c)).unwrap_or_default()
}

/// Rough courses with the odd darker block.
fn stone(c: IVec2, y: i32) -> Voxel {
    if hash(c.x + y * 13, c.y - y * 7, 71) < 0.16 {
        Voxel::Foundation
    } else {
        Voxel::Rampart
    }
}

/// Picks spots for towers: ends and corners first, then along the straights.
fn find_towers(
    world: &World,
    plan: &Plan,
    cells: &[IVec2],
    gates: &HashSet<IVec2>,
    depth: &Depth,
) -> Vec<IVec2> {
    let mut spots: Vec<(i32, f32, IVec2)> = Vec::new();
    // Only the middle of a wall carries a tower, and thin garden walls get none.
    for &c in cells.iter().filter(|c| depth.at(**c) > 1) {
        let free = stamp(c, 5).iter().all(|q| {
            matches!(plan.get(*q), Cell::Empty | Cell::Wall)
                && !world.is_water(*q)
                && !gates.contains(q)
        });
        let clear = stamp(c, 9).iter().all(|q| !gates.contains(q))
            && stamp(c, 7).iter().all(|q| plan.get(*q) != Cell::Path);
        if !free || !clear {
            continue;
        }
        // Along a straight the wall around a spot balances out. At a bend or an end it does not.
        let around = stamp(c, 13);
        let near = around.iter().filter(|q| depth.at(**q) > 0);
        let (sum, n) = near.fold((IVec2::ZERO, 0), |(s, n), q| (s + *q - c, n + 1));
        let lean = sum.as_vec2().length() / n as f32;
        spots.push((-(lean * 2.0) as i32, hash(c.x, c.y, 73), c));
    }
    spots.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut towers: Vec<IVec2> = Vec::new();
    for (_, _, c) in spots {
        if towers
            .iter()
            .all(|t| (*t - c).abs().max_element() >= BETWEEN_TOWERS)
        {
            towers.push(c);
        }
    }
    towers
}

/// Every cell of wall that stands open at ground level.
fn find_gates(world: &World, plan: &Plan, hearths: &[IVec2]) -> HashSet<IVec2> {
    let crossings: Vec<IVec2> = plan.cells_of(Cell::Gate).collect();
    let mut gates: HashSet<IVec2> = crossings.iter().copied().collect();
    // A path that stops inside the wall still gets a gate all the way through.
    for &c in &crossings {
        for s in SIDES {
            if plan.get(c - s) != Cell::Path {
                continue;
            }
            let lane: Vec<IVec2> = (0..=THICKEST)
                .map(|i| c + s * i)
                .take_while(|q| matches!(plan.get(*q), Cell::Wall | Cell::Gate))
                .collect();
            if lane.len() as i32 <= THICKEST {
                gates.extend(lane);
            }
        }
    }
    // Walls that shut the town in, with no path out, get a gate anyway. Rings inside rings each
    // need their own.
    for &hearth in hearths {
        for _ in 0..4 {
            match postern(world, plan, &gates, hearth) {
                Some(lane) => gates.extend(lane),
                None => break,
            }
        }
    }
    gates
}

/// A way out through the wall nearest the hearth, if there is no other.
fn postern(
    world: &World,
    plan: &Plan,
    gates: &HashSet<IVec2>,
    hearth: IVec2,
) -> Option<Vec<IVec2>> {
    let open = |c: IVec2| match plan.get(c) {
        Cell::Wall | Cell::Gate => gates.contains(&c),
        Cell::Path => true,
        _ => !world.is_water(c),
    };
    let mut inside = vec![false; CELLS];
    inside[cell_index(hearth)] = true;
    let mut reached = vec![hearth];
    let mut next = 0;
    while next < reached.len() {
        let c = reached[next];
        next += 1;
        for q in SIDES.map(|s| c + s) {
            if !in_map(q) {
                return None;
            }
            if open(q) && !std::mem::replace(&mut inside[cell_index(q)], true) {
                reached.push(q);
            }
        }
    }
    reached.sort_by_key(|c| ((*c - hearth).length_squared(), c.y, c.x));
    let is_wall = |c: IVec2| plan.get(c) == Cell::Wall && !gates.contains(&c);
    for c in reached {
        for s in SIDES {
            let across = ivec2(s.y.abs(), s.x.abs());
            let through = (1..=THICKEST).take_while(|i| is_wall(c + s * i)).count() as i32;
            let out = c + s * (through + 1);
            if through == 0
                || through == THICKEST
                || !open(out)
                || inside[cell_index(out)]
                || (world.ground(out) - world.ground(c)).abs() > 2
            {
                continue;
            }
            // There has to be some wall left on either side.
            let solid = (1..=through).all(|i| (-2..=2).all(|w| is_wall(c + s * i + across * w)));
            if solid {
                let lane = |w: i32| (1..=through).map(move |i| c + s * i + across * w);
                return Some((-1..=1).flat_map(lane).collect());
            }
        }
    }
    None
}
