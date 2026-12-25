//! How the settlement spreads when nobody is painting.
//!
//! A town only ever paints its own ground, so everything it adds follows the same building
//! rules as the player's strokes.

use bevy::math::{IVec2, ivec2};

use super::blueprint::{MAX_LEVEL, SIDES, SiteKind, at};
use super::farm::FORAGERS;
use super::plan::{Cell, Tool, stamp, stroke};
use super::world::cell_index;
use super::{MAX_VILLAGERS, STEP, Settlement, TeamId, Villager};

const SECONDS_BETWEEN_IDEAS: f32 = 7.0;
const SECONDS_BETWEEN_NEWCOMERS: f32 = 9.0;
/// Voxels of unfinished work per villager, not counting town walls, above which the town adds nothing new.
const BUSY: usize = 25;
/// Random spots to look at before giving up on an idea.
pub(super) const TRIES: usize = 24;
const LARGEST_HOME: usize = 330;
/// Ground cells of field that feed one person for a year, counting fences and furrows.
const FIELD_PER_MOUTH: usize = 20;

impl Settlement {
    pub(super) fn tick_growth(&mut self) {
        for team in 0..self.teams.len() {
            self.grow(team);
        }
    }

    fn grow(&mut self, team: TeamId) {
        self.teams[team].until_newcomer -= STEP;
        if self.teams[team].until_newcomer <= 0.0 {
            self.teams[team].until_newcomer = SECONDS_BETWEEN_NEWCOMERS;
            // Nobody moves to a town that could not feed them.
            let fed = self.teams[team].stock.food >= self.food_for_newcomers(team);
            if fed && self.population(team) < self.beds(team) {
                self.welcome_newcomer(team);
            }
        }

        if !self.teams[team].growing {
            return;
        }
        self.teams[team].until_growth -= STEP;
        if self.teams[team].until_growth > 0.0 {
            return;
        }
        self.teams[team].until_growth = SECONDS_BETWEEN_IDEAS;
        // The first home is for whoever leads the town to paint.
        if self.homes_of(team).next().is_none() || self.is_busy(team) || !self.has_supplies(team) {
            return;
        }
        let crowded = self.is_crowded(team);
        let short_of_food = self.is_short_of_fields(team) && self.rng.chance(0.6);
        let roll = self.rng.unit();
        // Try a few spots, since most random ones do not fit.
        for _ in 0..TRIES {
            let done = if short_of_food {
                self.settle_field(team)
            } else if roll < 0.25 {
                self.add_storey(team)
            } else if roll < 0.55 {
                self.extend_home(team)
            } else if roll < 0.9 || !crowded {
                self.settle_plot(team, Tool::Home)
            } else {
                self.extend_path(team)
            };
            if done {
                return;
            }
        }
    }

    /// How many more people will join with the food and homes there are now, one after another.
    pub fn newcomers_expected(&self, team: TeamId) -> usize {
        let people = self.population(team);
        // The first to need stored food may join even when there is none.
        let fed = FORAGERS + (self.teams[team].stock.food as usize).max(1);
        self.beds(team).min(fed).saturating_sub(people)
    }

    /// Whether everyone who can live here already does.
    pub(super) fn is_crowded(&self, team: TeamId) -> bool {
        let people = self.population(team);
        people >= self.beds(team) && people < MAX_VILLAGERS
    }

    /// Whether there is so much left to build that new plans can wait. Town walls do not count.
    pub(super) fn is_busy(&self, team: TeamId) -> bool {
        let sites = self.work.iter().zip(&self.blueprint.sites);
        let left: usize = sites
            .filter(|(_, s)| s.team == team && s.kind != SiteKind::Wall)
            .map(|(w, _)| w.edits.len())
            .sum();
        left > BUSY * self.workers(team)
    }

    /// Whether there is enough in the yards to begin something new.
    pub(super) fn has_supplies(&self, team: TeamId) -> bool {
        let stock = self.teams[team].stock;
        stock.wood >= 20 && stock.stone >= 6
    }

    fn welcome_newcomer(&mut self, team: TeamId) {
        // Newcomers walk in from one of the homes' doors, or gather at the hearth.
        let homes = self.homes_of(team);
        let doors: Vec<IVec2> = homes.flat_map(|(_, s)| s.doors.iter().copied()).collect();
        let hearth = self.teams[team].hearth;
        let c = self.rng.pick(&doors).copied();
        let c = c.unwrap_or(hearth + ivec2(3, 3));
        let look = self.rng.next_u32();
        self.villagers
            .push(Villager::new(&self.world, team, c, look));
    }

    fn random_home(&mut self, team: TeamId) -> Option<usize> {
        let ids: Vec<usize> = self.homes_of(team).map(|(i, _)| i).collect();
        self.rng.pick(&ids).copied()
    }

    fn add_storey(&mut self, team: TeamId) -> bool {
        let Some(i) = self.random_home(team) else {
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
        self.replan = true;
        true
    }

    /// Pushes a new wing out of one side of a home.
    fn extend_home(&mut self, team: TeamId) -> bool {
        let Some(i) = self.random_home(team) else {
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
        if fresh.len() < 10 || !self.can_settle(team, &fresh, self.blueprint.sites[i].floor) {
            return false;
        }
        self.replan |= self.plan.paint(&self.world, team, Tool::Home, &fresh);
        true
    }

    /// Starts a new home or yard beside a path.
    pub(super) fn settle_plot(&mut self, team: TeamId, tool: Tool) -> bool {
        let Some(from) = self.random_path_cell(team) else {
            return false;
        };
        let Some(&side) = self.rng.pick(&SIDES) else {
            return false;
        };
        let mut edge = from;
        while self.plan.get(edge) == Cell::Path {
            edge += side;
        }
        let size = match tool {
            Tool::Yard => 11,
            _ => self.rng.range(7, 9),
        };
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
            || !self.can_settle(team, &plot, self.world.ground(middle))
        {
            return false;
        }
        self.paint(team, tool, middle, size)
    }

    /// Whether the fields are too small for the people expected soon.
    pub(super) fn is_short_of_fields(&self, team: TeamId) -> bool {
        let fields = self.blueprint.sites.iter();
        let cells: usize = fields
            .filter(|s| s.team == team && s.kind == SiteKind::Farm)
            .map(|s| s.cells.len())
            .sum();
        cells < (self.mouths(team) + 5) * FIELD_PER_MOUTH
    }

    /// Lays out a field behind the houses, or next to one that is already there.
    pub(super) fn settle_field(&mut self, team: TeamId) -> bool {
        let farmland: Vec<IVec2> = self
            .plan
            .cells_of(Cell::Farm)
            .filter(|c| self.plan.owner(*c) == Some(team))
            .collect();
        let (from, gap) = if !farmland.is_empty() && self.rng.chance(0.5) {
            (self.rng.pick(&farmland).copied(), 0)
        } else {
            (self.random_path_cell(team), self.rng.range(1, 18))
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
            || !self.can_settle(team, &plot, self.world.ground(middle))
        {
            return false;
        }
        self.paint(team, Tool::Farm, middle, size)
    }

    /// Carries a street a little further out.
    pub(super) fn extend_path(&mut self, team: TeamId) -> bool {
        let Some(from) = self.random_path_cell(team) else {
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
        if !open || !self.can_settle(team, &strip, self.world.ground(edge)) {
            return false;
        }
        let mut painted = false;
        for c in stroke(edge + side, edge + side * (length - 2)) {
            painted |= self.paint(team, Tool::Path, c, 3);
        }
        painted
    }

    fn random_path_cell(&mut self, team: TeamId) -> Option<IVec2> {
        let sites: Vec<&Vec<IVec2>> = self
            .blueprint
            .sites
            .iter()
            .filter(|s| s.team == team && s.kind == SiteKind::Path)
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
    fn can_settle(&self, team: TeamId, cells: &[IVec2], floor: i32) -> bool {
        cells.iter().all(|c| {
            c.x >= 6
                && c.y >= 6
                && c.x < super::SIZE.x - 6
                && c.y < super::SIZE.z - 6
                && self.plan.get(*c) == Cell::Empty
                && !self.plan.is_kept_clear(team, *c)
                && self.plan.is_open_to(team, *c)
                && !self.world.is_water(*c)
                // Towers stand a little outside the painted wall.
                && !self.blueprint.parts.contains_key(&at(*c, self.world.ground(*c) + 2))
                && (self.world.ground(*c) - floor).abs() <= 3
        })
    }
}
