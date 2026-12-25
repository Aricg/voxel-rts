//! How the settlement spreads when nobody is painting.
//!
//! The town only ever paints on its own plan, so everything it adds follows the same building
//! rules as the player's strokes.

use bevy::math::{IVec2, ivec2};

use super::blueprint::{MAX_LEVEL, SIDES, SiteKind, at};
use super::plan::{Cell, Tool, stamp};
use super::world::cell_index;
use super::{MAX_VILLAGERS, STEP, Settlement, Villager};

const SECONDS_BETWEEN_IDEAS: f32 = 7.0;
const SECONDS_BETWEEN_NEWCOMERS: f32 = 9.0;
/// Voxels of unfinished work per villager, not counting town walls, above which the town adds nothing new.
const BUSY: usize = 25;
const LARGEST_HOME: usize = 330;
/// Ground cells of field that feed one person for a year, counting fences and furrows.
const FIELD_PER_MOUTH: usize = 20;

impl Settlement {
    pub(super) fn tick_growth(&mut self) {
        self.until_newcomer -= STEP;
        if self.until_newcomer <= 0.0 {
            self.until_newcomer = SECONDS_BETWEEN_NEWCOMERS;
            // Nobody moves to a town that could not feed them.
            let fed = self.mouths() < self.stock.food as usize || self.mouths() == 0;
            if fed && self.villagers.len() < self.beds() {
                self.welcome_newcomer();
            }
        }

        if !self.growing {
            return;
        }
        self.until_growth -= STEP;
        if self.until_growth > 0.0 {
            return;
        }
        self.until_growth = SECONDS_BETWEEN_IDEAS;
        // The first home is the player's to paint.
        if self.homes().next().is_none()
            || self.work_besides_walls() > BUSY * self.villagers.len()
            || self.stock.wood < 20
            || self.stock.stone < 6
        {
            return;
        }
        let crowded = self.villagers.len() >= self.beds() && self.villagers.len() < MAX_VILLAGERS;
        let short_of_food = self.is_short_of_fields() && self.rng.chance(0.6);
        let roll = self.rng.unit();
        // Try a few spots, since most random ones do not fit.
        for _ in 0..24 {
            let done = if short_of_food {
                self.settle_field()
            } else if roll < 0.25 {
                self.add_storey()
            } else if roll < 0.55 {
                self.extend_home()
            } else if roll < 0.9 || !crowded {
                self.settle_plot()
            } else {
                self.extend_path()
            };
            if done {
                self.replan = true;
                return;
            }
        }
    }

    fn work_besides_walls(&self) -> usize {
        let sites = self.work.iter().zip(&self.blueprint.sites);
        sites
            .filter(|(_, s)| s.kind != SiteKind::Wall)
            .map(|(w, _)| w.edits.len())
            .sum()
    }

    fn welcome_newcomer(&mut self) {
        // Newcomers walk in from the nearest finished home's door, or gather at the hearth.
        let doors: Vec<IVec2> = self
            .homes()
            .flat_map(|(_, s)| s.doors.iter().copied())
            .collect();
        let c = self
            .rng
            .pick(&doors)
            .copied()
            .unwrap_or(self.hearth + ivec2(3, 3));
        let look = self.rng.next_u32();
        self.villagers.push(Villager::new(&self.world, c, look));
    }

    fn random_home(&mut self) -> Option<usize> {
        let ids: Vec<usize> = self.homes().map(|(i, _)| i).collect();
        self.rng.pick(&ids).copied()
    }

    fn add_storey(&mut self) -> bool {
        let Some(i) = self.random_home() else {
            return false;
        };
        let site = &self.blueprint.sites[i];
        if site.level >= MAX_LEVEL
            || site.cells.len() < 50 * site.level as usize
            || !self.work[i].edits.is_empty()
        {
            return false;
        }
        for c in &site.cells {
            self.plan.memory[cell_index(*c)].level = site.level + 1;
        }
        true
    }

    /// Pushes a new wing out of one side of a home.
    fn extend_home(&mut self) -> bool {
        let Some(i) = self.random_home() else {
            return false;
        };
        if self.blueprint.sites[i].cells.len() > LARGEST_HOME {
            return false;
        }
        let cells = self.blueprint.sites[i].cells.clone();
        let Some(&from) = self.rng.pick(&cells) else {
            return false;
        };
        let Some(&side) = self.rng.pick(&SIDES) else {
            return false;
        };
        let mut edge = from;
        while self.plan.get(edge) == Cell::Home {
            edge += side;
        }
        let size = self.rng.range(5, 7);
        let wing = stamp(edge + side * (size / 2 - 2), size);
        let fresh: Vec<IVec2> = wing
            .iter()
            .copied()
            .filter(|c| self.plan.get(*c) != Cell::Home)
            .collect();
        if fresh.len() < 10 || !self.can_settle(&fresh, self.blueprint.sites[i].floor) {
            return false;
        }
        self.plan.paint(&self.world, Tool::Home, &fresh);
        true
    }

    /// Starts a new home beside a path.
    fn settle_plot(&mut self) -> bool {
        let Some(from) = self.random_path_cell() else {
            return false;
        };
        let Some(&side) = self.rng.pick(&SIDES) else {
            return false;
        };
        let mut edge = from;
        while self.plan.get(edge) == Cell::Path {
            edge += side;
        }
        let size = self.rng.range(7, 9);
        let gap = self.rng.range(0, 2);
        let middle = edge + side * (size / 2 + gap);
        let plot = stamp(middle, size);
        // Leave an alley between neighbours most of the time, so streets do not fuse solid.
        let margin = if self.rng.chance(0.2) { 0 } else { 3 };
        let roomy = stamp(middle, size + margin * 2)
            .iter()
            .all(|c| !matches!(self.plan.get(*c), Cell::Home | Cell::Yard));
        if plot.len() < (size * size) as usize
            || !roomy
            || !self.can_settle(&plot, self.world.ground(middle))
        {
            return false;
        }
        self.plan.paint(&self.world, Tool::Home, &plot);
        true
    }

    /// Whether the fields are too small for the people expected soon.
    fn is_short_of_fields(&self) -> bool {
        let fields = self.blueprint.sites.iter();
        let cells: usize = fields
            .filter(|s| s.kind == SiteKind::Farm)
            .map(|s| s.cells.len())
            .sum();
        cells < (self.mouths() + 5) * FIELD_PER_MOUTH
    }

    /// Lays out a field behind the houses, or next to one that is already there.
    fn settle_field(&mut self) -> bool {
        let farmland: Vec<IVec2> = self.plan.cells_of(Cell::Farm).collect();
        let (from, gap) = if !farmland.is_empty() && self.rng.chance(0.5) {
            (self.rng.pick(&farmland).copied(), 0)
        } else {
            (self.random_path_cell(), self.rng.range(1, 18))
        };
        let (Some(from), Some(&side)) = (from, self.rng.pick(&SIDES)) else {
            return false;
        };
        let kind = self.plan.get(from);
        let mut edge = from;
        while self.plan.get(edge) == kind {
            edge += side;
        }
        let size = self.rng.range(11, 15);
        let middle = edge + side * (size / 2 + gap);
        let plot = stamp(middle, size);
        // Leave room to walk round it, and for the houses to grow a little.
        let roomy = stamp(middle, size + 6)
            .iter()
            .all(|c| !matches!(self.plan.get(*c), Cell::Home | Cell::Yard));
        if plot.len() < (size * size) as usize
            || !roomy
            || !self.can_settle(&plot, self.world.ground(middle))
        {
            return false;
        }
        self.plan.paint(&self.world, Tool::Farm, &plot);
        true
    }

    /// Carries a street a little further out.
    fn extend_path(&mut self) -> bool {
        let Some(from) = self.random_path_cell() else {
            return false;
        };
        let Some(&side) = self.rng.pick(&SIDES) else {
            return false;
        };
        let mut edge = from;
        while self.plan.get(edge) == Cell::Path {
            edge += side;
        }
        let across = ivec2(side.y.abs(), side.x.abs());
        let length = self.rng.range(12, 18);
        let lane = |half: i32, start: i32| -> Vec<IVec2> {
            (start..length)
                .flat_map(|i| (-half..=half).map(move |w| edge + side * i + across * w))
                .collect()
        };
        // Keep new streets well apart from old ones, or everything turns to paving.
        let open = lane(7, 3)
            .iter()
            .all(|c| super::world::in_map(*c) && self.plan.get(*c) == Cell::Empty);
        let strip = lane(1, 0);
        if !open || !self.can_settle(&strip, self.world.ground(edge)) {
            return false;
        }
        self.plan.paint(&self.world, Tool::Path, &strip);
        true
    }

    fn random_path_cell(&mut self) -> Option<IVec2> {
        let sites: Vec<&Vec<IVec2>> = self
            .blueprint
            .sites
            .iter()
            .filter(|s| s.kind == SiteKind::Path)
            .map(|s| &s.cells)
            .collect();
        let total: usize = sites.iter().map(|c| c.len()).sum();
        if total == 0 {
            return None;
        }
        let mut n = self.rng.next_u32() as usize % total;
        for cells in sites {
            if n < cells.len() {
                return Some(cells[n]);
            }
            n -= cells.len();
        }
        None
    }

    /// Whether the town may take these cells: empty, dry, fairly level and not cleared by hand.
    fn can_settle(&self, cells: &[IVec2], floor: i32) -> bool {
        cells.iter().all(|c| {
            c.x >= 6
                && c.y >= 6
                && c.x < super::SIZE.x - 6
                && c.y < super::SIZE.z - 6
                && self.plan.get(*c) == Cell::Empty
                && !self.plan.is_kept_clear(*c)
                && !self.world.is_water(*c)
                // Towers stand a little outside the painted wall.
                && !self.blueprint.parts.contains_key(&at(*c, self.world.ground(*c) + 2))
                && (self.world.ground(*c) - floor).abs() <= 3
        })
    }
}
