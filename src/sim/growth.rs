//! How the settlement spreads when nobody is painting.
//!
//! A town only ever paints its own ground, so everything it adds follows the same building
//! rules as the player's strokes. It adds new homes but never changes one that is already there, so
//! homes stay one storey high.

use bevy::math::{IVec2, ivec2};

use super::blueprint::{SIDES, SiteKind, at};
use super::farm::FORAGERS;
use super::plan::{Cell, Tool, stamp, stroke};
use super::{MAX_VILLAGERS, STEP, Settlement, TeamId};

const SECONDS_BETWEEN_IDEAS: f32 = 7.0;
const SECONDS_BETWEEN_NEWCOMERS: f32 = 9.0;
/// Guests who join each town in one step while the cap is raised.
const GUESTS_PER_STEP: usize = 2;
/// Voxels of unfinished work per villager, not counting town walls, above which the town adds nothing new.
const BUSY: usize = 25;
/// Random spots to look at before giving up on an idea.
pub(super) const TRIES: usize = 24;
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
            if fed && self.residents(team) < self.beds(team) {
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
            } else if self.beds(team) >= self.villager_cap {
                return;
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

    /// Fills every town up to a raised cap with guests, who need neither a home nor food, and sends
    /// people away when there are more than the cap allows.
    pub(super) fn tick_guests(&mut self) {
        let raised = self.villager_cap > MAX_VILLAGERS;
        for team in 0..self.teams.len() {
            let people = self.population(team);
            if raised {
                for _ in 0..self
                    .villager_cap
                    .saturating_sub(people)
                    .min(GUESTS_PER_STEP)
                {
                    self.welcome_newcomer(team);
                    if let Some(v) = self.villagers.last_mut() {
                        v.guest = true;
                    }
                }
            }
            let guests = people - self.residents(team);
            let over = people.saturating_sub(self.villager_cap);
            let leaving = if raised { over } else { over.max(guests) };
            if leaving == 0 {
                continue;
            }
            // Guests go first, and whoever came last goes before the others.
            let mut ids: Vec<(bool, u32)> = self.people(team).map(|v| (v.guest, v.id)).collect();
            ids.sort_unstable_by(|a, b| b.cmp(a));
            for (_, id) in ids.into_iter().take(leaving) {
                self.send_away(id);
            }
        }
    }

    /// How many more people will join with the food and homes there are now, one after another.
    pub fn newcomers_expected(&self, team: TeamId) -> usize {
        let people = self.residents(team);
        // The first to need stored food may join even when there is none.
        let fed = FORAGERS + (self.teams[team].stock.food as usize).max(1);
        self.beds(team).min(fed).saturating_sub(people)
    }

    /// Whether everyone who can live here already does.
    pub(super) fn is_crowded(&self, team: TeamId) -> bool {
        let people = self.residents(team);
        people >= self.beds(team) && people < self.villager_cap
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
        self.add_villager(team, c, look);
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
        // Some stand further back, or a town runs out of street to build along.
        let gap = if self.rng.chance(0.3) {
            self.rng.range(3, 14)
        } else {
            self.rng.range(0, 2)
        };
        let middle = edge + side * (size / 2 + gap);
        let plot = stamp(middle, size);
        // Always leave an alley, because a home that touches another one joins it, and then the
        // finished one has to be rebuilt.
        let margin = if self.rng.chance(0.2) { 2 } else { 3 };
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
        let open = lane(4, 3)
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
                && self.plan.is_home_ground(team, *c)
                && !self.world.is_water(*c)
                // Towers stand a little outside the painted wall.
                && !self.blueprint.parts.contains_key(&at(*c, self.world.ground(*c) + 2))
                && (self.world.ground(*c) - floor).abs() <= 3
        })
    }
}
