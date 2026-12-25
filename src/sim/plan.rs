//! What the player has painted. One entry per ground cell.

use bevy::math::{IVec2, ivec2};

use super::world::{CELLS, World, cell_index, in_map};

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
    /// Cells the player erased. The settlement does not grow back into them by itself.
    kept_clear: Vec<bool>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            cells: vec![Cell::Empty; CELLS],
            memory: vec![Memory::default(); CELLS],
            kept_clear: vec![false; CELLS],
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

    pub fn is_kept_clear(&self, c: IVec2) -> bool {
        self.kept_clear[cell_index(c)]
    }

    /// Cells of one kind, in map order.
    pub fn cells_of(&self, kind: Cell) -> impl Iterator<Item = IVec2> + '_ {
        super::all_cells().filter(move |c| self.cells[cell_index(*c)] == kind)
    }

    /// Paints a square stamp. Returns whether anything changed.
    ///
    /// Buildings always win over paths, so a path dragged through a house stops at one wall and
    /// carries on from the other. Fields give way to everything: a path cuts a lane through them,
    /// and they never cover what is already there. A path and a wall that cross make a gate,
    /// whichever came first. Only paths may cross water, where they become bridges.
    pub fn paint(&mut self, world: &World, tool: Tool, cells: &[IVec2]) -> bool {
        let mut changed = false;
        for &c in cells {
            // Keep a margin so eaves and gardens stay on the map.
            if c.x < 4 || c.y < 4 || c.x >= super::SIZE.x - 4 || c.y >= super::SIZE.z - 4 {
                continue;
            }
            let i = cell_index(c);
            let old = self.cells[i];
            let new = match tool {
                Tool::Erase => Cell::Empty,
                Tool::Path if matches!(old, Cell::Empty | Cell::Farm) => Cell::Path,
                Tool::Path if old == Cell::Wall => Cell::Gate,
                Tool::Wall if world.is_water(c) => old,
                Tool::Wall if matches!(old, Cell::Empty | Cell::Farm) => Cell::Wall,
                Tool::Wall if old == Cell::Path => Cell::Gate,
                Tool::Farm if old == Cell::Empty && !world.is_water(c) => Cell::Farm,
                Tool::Home if !world.is_water(c) => Cell::Home,
                Tool::Yard if !world.is_water(c) => Cell::Yard,
                _ => old,
            };
            self.kept_clear[i] = tool == Tool::Erase;
            if new != old {
                self.cells[i] = new;
                self.memory[i] = Memory::default();
                changed = true;
            }
        }
        changed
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
