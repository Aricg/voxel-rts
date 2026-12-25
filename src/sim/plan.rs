//! What the teams have painted. One entry per ground cell, which belongs to one team.

use std::collections::HashSet;

use bevy::math::{IVec2, ivec2};

use super::TeamId;
use super::front::Front;
use super::world::{CELLS, World, cell_at, cell_index, in_map};

/// Open ground that always stays between two teams. It is wider than the reach of any building
/// rule, so neighbours never share a door, a fence or an eave.
pub const BORDER: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cell {
    #[default]
    Empty,
    Path,
    Home,
    Yard,
    Farm,
    Wall,
    /// Where a path runs through a wall.
    Gate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Path,
    Home,
    Yard,
    Farm,
    Wall,
    /// Sets light to whatever is there. It leaves the plan alone.
    Fire,
    Erase,
    /// Marks where soldiers line up. It leaves the plan alone.
    Rally,
}

/// What a building remembers when it grows or merges with a neighbour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Memory {
    /// Y of the ground floor, or 0 if this cell was never part of a building.
    pub floor: u8,
    /// Storeys, counting from 1.
    pub level: u8,
    /// Index into the roof colours.
    pub style: u8,
}

pub struct Plan {
    cells: Vec<Cell>,
    pub memory: Vec<Memory>,
    /// The team that painted each cell last. It stays after erasing, so the same team tidies up.
    owner: Vec<Option<u8>>,
    /// Cells a team erased, one bit per team. That town does not grow back into them by itself.
    kept_clear: Vec<u8>,
    /// Whose side of the map each cell is on.
    pub front: Front,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            cells: vec![Cell::Empty; CELLS],
            memory: vec![Memory::default(); CELLS],
            owner: vec![None; CELLS],
            kept_clear: vec![0; CELLS],
            front: Front::default(),
        }
    }
}

impl Plan {
    pub fn get(&self, c: IVec2) -> Cell {
        if in_map(c) {
            self.cells[cell_index(c)]
        } else {
            Cell::Empty
        }
    }

    pub fn is_kept_clear(&self, team: TeamId, c: IVec2) -> bool {
        self.kept_clear[cell_index(c)] & (1 << team) != 0
    }

    /// Whose painted ground this is.
    pub fn owner(&self, c: IVec2) -> Option<TeamId> {
        if self.get(c) == Cell::Empty {
            return None;
        }
        self.owner[cell_index(c)].map(TeamId::from)
    }

    /// Whoever painted here or right beside here last, even if it was erased since.
    pub fn last_owner(&self, c: IVec2) -> Option<TeamId> {
        let mut near = stamp(c, 7);
        near.sort_by_key(|q| (*q - c).length_squared());
        let owner = near.into_iter().find_map(|q| self.owner[cell_index(q)]);
        owner.map(TeamId::from)
    }

    /// Whether a team may build here: on either side of the front line, but never on or right next
    /// to another team's ground.
    pub fn is_open_to(&self, team: TeamId, c: IVec2) -> bool {
        stamp(c, BORDER * 2 + 1)
            .into_iter()
            .all(|q| self.owner(q).is_none_or(|o| o == team))
    }

    /// Whether open ground is also on a team's own side of the front line, or was painted by that
    /// team. Towns that grow by themselves stay on it, and so does the fire brush.
    pub fn is_home_ground(&self, team: TeamId, c: IVec2) -> bool {
        let ours = self.front.side(c).is_none_or(|t| t == team) || self.owner(c) == Some(team);
        ours && self.is_open_to(team, c)
    }

    /// Whether a team's brush does anything here.
    pub fn takes_brush(&self, team: TeamId, tool: Tool, c: IVec2) -> bool {
        match tool {
            Tool::Fire => self.is_home_ground(team, c),
            Tool::Rally => true,
            _ => self.is_open_to(team, c),
        }
    }

    /// Whether painting a cell would do anything: the brush works here, it is not at the very edge
    /// of the map, and only paths go on water.
    pub fn can_paint(&self, world: &World, team: TeamId, tool: Tool, c: IVec2) -> bool {
        // Keep a margin so eaves and gardens stay on the map.
        let inside = c.x >= 4 && c.y >= 4 && c.x < super::SIZE.x - 4 && c.y < super::SIZE.z - 4;
        let dry = matches!(tool, Tool::Path | Tool::Erase | Tool::Rally) || !world.is_water(c);
        inside && dry && self.takes_brush(team, tool, c)
    }

    /// Cells of one kind, in map order.
    pub fn cells_of(&self, kind: Cell) -> impl Iterator<Item = IVec2> + '_ {
        let cells = self.cells.iter().enumerate();
        cells
            .filter(move |(_, cell)| **cell == kind)
            .map(|(i, _)| cell_at(i))
    }

    /// Paints for one team. Returns whether anything changed.
    ///
    /// Whatever is painted last takes over from what was there, so a path dragged through a house
    /// cuts it in two. The one exception is a path and a wall that cross, which make a gate
    /// whichever came first. Only paths may cross water, where they become bridges. Nothing
    /// changes where [`Plan::can_paint`] says no.
    pub fn paint(&mut self, world: &World, team: TeamId, tool: Tool, cells: &[IVec2]) -> bool {
        let mut changed = false;
        for &c in cells {
            if !self.can_paint(world, team, tool, c) {
                continue;
            }
            let i = cell_index(c);
            let old = self.cells[i];
            let new = match tool {
                Tool::Erase => Cell::Empty,
                Tool::Fire | Tool::Rally => old,
                Tool::Path if matches!(old, Cell::Wall | Cell::Gate) => Cell::Gate,
                Tool::Path => Cell::Path,
                Tool::Wall if matches!(old, Cell::Path | Cell::Gate) => Cell::Gate,
                Tool::Wall => Cell::Wall,
                Tool::Farm => Cell::Farm,
                Tool::Home => Cell::Home,
                Tool::Yard => Cell::Yard,
            };
            if tool == Tool::Erase {
                self.kept_clear[i] |= 1 << team;
            } else {
                self.kept_clear[i] &= !(1 << team);
            }
            if new != old {
                self.cells[i] = new;
                self.owner[i] = Some(team as u8);
                self.memory[i] = Memory::default();
                changed = true;
            }
        }
        changed
    }

    /// Wipes cells whoever they belong to. The old owner still tidies up what was begun there.
    pub(super) fn clear(&mut self, cells: &[IVec2]) {
        for &c in cells {
            let i = cell_index(c);
            self.cells[i] = Cell::Empty;
            self.memory[i] = Memory::default();
        }
    }
}

/// The cells under a square brush `size` voxels wide.
pub fn stamp(centre: IVec2, size: i32) -> Vec<IVec2> {
    let lo = centre - ivec2(size / 2, size / 2);
    (0..size * size)
        .map(|i| lo + ivec2(i % size, i / size))
        .filter(|c| in_map(*c))
        .collect()
}

/// Brush positions along a drag, close enough together to leave no gaps.
pub fn stroke(from: IVec2, to: IVec2) -> impl Iterator<Item = IVec2> {
    let d = to - from;
    let n = d.x.abs().max(d.y.abs()).max(1);
    (0..=n).map(move |i| from + (d.as_vec2() * i as f32 / n as f32).round().as_ivec2())
}

/// Every cell a brush covers on the way from one place to another, each of them once.
pub fn swath(from: IVec2, to: IVec2, size: i32) -> HashSet<IVec2> {
    stroke(from, to).flat_map(|c| stamp(c, size)).collect()
}
