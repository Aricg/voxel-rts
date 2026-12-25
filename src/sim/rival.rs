//! The computer's side: a short list of rules that decides what the rival town paints next.
//!
//! The rival has no powers of its own. It paints through [`Settlement::paint`], exactly as the
//! player's brush does, and its villagers and its town's own growth work just like the player's.
//! It may build past the front line as the player may, but it looks for room on its own side.

use bevy::math::{IVec2, ivec2};

use super::attack::War;
use super::blueprint::{SiteKind, is_near};
use super::growth::TRIES;
use super::plan::{Cell, Tool, stamp, stroke};
use super::world::in_map;
use super::{STEP, Settlement, TeamId};

const SECONDS_BETWEEN_IDEAS: f32 = 6.0;
/// How far the first street may run to either side of the hearth.
const FIRST_STREET: i32 = 32;
/// A street this far from the hearth just clears the first yard.
const BESIDE_YARD: i32 = 11;
/// The longest path laid to a field that nothing reaches.
const LONGEST_LANE: i32 = 26;
/// People a town has for each yard before it wants another.
const PEOPLE_PER_YARD: usize = 20;
/// When a town that means to attack puts up its first stretch of wall, and how long that is to
/// either side of the middle.
const PEOPLE_FOR_GUARDS: usize = 12;
const STONE_FOR_GUARDS: u32 = 16;
const HALF_A_STRETCH: i32 = 4;
/// When a town is worth a wall, and how far from the hearth the wall may run.
const PEOPLE_FOR_WALL: usize = 24;
const STONE_FOR_WALL: u32 = 30;
const NEAREST_WALL: i32 = 24;
const FURTHEST_WALL: i32 = 46;
/// Percentage of the people who are soldiers once there is a wall.
pub(super) const SOLDIERS: u32 = 20;

/// What the computer keeps in mind between ideas.
#[derive(Debug, Default)]
pub struct Brain {
    until_idea: f32,
    /// Whether it has painted the short wall that its first soldiers stand on.
    guarded: bool,
    walled: bool,
    pub(super) war: War,
}

impl Settlement {
    pub(super) fn tick_rivals(&mut self) {
        for team in 0..self.teams.len() {
            self.tick_war(team);
            if self.has_fallen(team) {
                continue;
            }
            let Some(brain) = &mut self.teams[team].brain else {
                continue;
            };
            brain.until_idea -= STEP;
            if brain.until_idea <= 0.0 {
                brain.until_idea = SECONDS_BETWEEN_IDEAS;
                self.have_idea(team);
            }
        }
    }

    /// Follows the first rule that has something to paint.
    fn have_idea(&mut self, team: TeamId) {
        let mut sites = self.blueprint.sites.iter().filter(|s| s.team == team);
        if !sites.any(|s| s.kind == SiteKind::Path) {
            self.lay_first_street(team);
            return;
        }
        if self.is_busy(team) {
            return;
        }
        let _ = self.feed_people(team)
            || self.reach_fields(team)
            || self.post_guards(team)
            || self.house_people(team)
            || self.make_room_for_stock(team)
            || self.wall_town(team);
    }

    /// A street past the yard, on whichever side has the longest dry and even run.
    fn lay_first_street(&mut self, team: TeamId) {
        let hearth = self.teams[team].hearth;
        let ways = [ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1)];
        let runs = ways.map(|out| {
            let start = hearth + out * BESIDE_YARD;
            let along = ivec2(out.y.abs(), out.x.abs());
            let a = start - along * self.even_run(team, start, -along);
            let b = start + along * self.even_run(team, start, along);
            (a, b)
        });
        let length = |(a, b): &(IVec2, IVec2)| (*b - *a).abs().max_element();
        if let Some((a, b)) = runs.into_iter().max_by_key(length) {
            self.drag(team, Tool::Path, 3, a, b);
        }
    }

    /// How far a street could go before it meets water, a steep bank or somebody else's land.
    fn even_run(&self, team: TeamId, from: IVec2, way: IVec2) -> i32 {
        let fits = |i: &i32| {
            let c = from + way * *i;
            in_map(c)
                && !self.world.is_water(c)
                && self.plan.is_home_ground(team, c)
                && (self.world.ground(c) - self.world.ground(c - way)).abs() <= 1
        };
        (1..=FIRST_STREET).take_while(fits).count() as i32
    }

    /// Food will run short: paint a field.
    fn feed_people(&mut self, team: TeamId) -> bool {
        self.is_short_of_fields(team) && (0..TRIES).any(|_| self.settle_field(team))
    }

    /// A field that nothing leads to: paint a path to it.
    fn reach_fields(&mut self, team: TeamId) -> bool {
        let of = |kind: SiteKind| {
            let sites = self.blueprint.sites.iter();
            sites.filter(move |s| s.team == team && s.kind == kind)
        };
        let streets: Vec<IVec2> = of(SiteKind::Path).flat_map(|s| s.cells.clone()).collect();
        let cut_off = |cells: &[IVec2]| {
            let ways_in = [Cell::Path, Cell::Home, Cell::Yard];
            !cells.iter().any(|c| is_near(&self.plan, *c, &ways_in))
        };
        let lane = of(SiteKind::Farm)
            .filter(|s| cut_off(&s.cells))
            .find_map(|field| {
                let pairs = field
                    .cells
                    .iter()
                    .flat_map(|c| streets.iter().map(move |s| (*c, *s)));
                let (from, to) = pairs.min_by_key(|(c, s)| (*c - *s).length_squared())?;
                let corners = [ivec2(from.x, to.y), ivec2(to.x, from.y)];
                let clear = |c: IVec2| {
                    !self.world.is_water(c)
                        && matches!(self.plan.get(c), Cell::Empty | Cell::Farm | Cell::Path)
                };
                let corner = corners
                    .into_iter()
                    .find(|k| stroke(from, *k).chain(stroke(*k, to)).all(clear))?;
                ((from - to).abs().max_element() <= LONGEST_LANE).then_some((from, corner, to))
            });
        let Some((from, corner, to)) = lane else {
            return false;
        };
        let there = self.drag(team, Tool::Path, 1, from, corner);
        self.drag(team, Tool::Path, 1, corner, to) || there
    }

    /// Homes are full: paint another by a street, or a new street once there is no room.
    fn house_people(&mut self, team: TeamId) -> bool {
        self.is_crowded(team)
            && self.has_supplies(team)
            && ((0..TRIES).any(|_| self.settle_plot(team, Tool::Home))
                || (0..TRIES).any(|_| self.extend_path(team)))
    }

    /// The yards are full: paint another.
    fn make_room_for_stock(&mut self, team: TeamId) -> bool {
        let sites = self.blueprint.sites.iter();
        let yards = sites.filter(|s| s.team == team && s.kind == SiteKind::Yard);
        self.teams[team].stock.wood >= self.stock_limit(team)
            && yards.count() * PEOPLE_PER_YARD < self.population(team)
            && (0..TRIES).any(|_| self.settle_plot(team, Tool::Yard))
    }

    /// Soldiers need a wall to serve on, so a town that means to attack does not wait for the one
    /// around it: paint a short stretch towards the enemy, once.
    fn post_guards(&mut self, team: TeamId) -> bool {
        let done = self.teams[team].brain.as_ref();
        if done.is_none_or(|b| b.guarded || b.walled)
            || self.attacks == 0
            || self.population(team) < PEOPLE_FOR_GUARDS
            || self.teams[team].stock.stone < STONE_FOR_GUARDS
        {
            return false;
        }
        let hearth = self.teams[team].hearth;
        let Some(enemy) = (0..self.teams.len()).find(|t| *t != team) else {
            return false;
        };
        let way = self.teams[enemy].hearth - hearth;
        let out = if way.x.abs() >= way.y.abs() {
            ivec2(way.x.signum(), 0)
        } else {
            ivec2(0, way.y.signum())
        };
        let along = ivec2(out.y.abs(), out.x.abs());
        let stretch = |far: i32, aside: i32| {
            let middle = hearth + out * far + along * aside;
            (
                middle - along * HALF_A_STRETCH,
                middle + along * HALF_A_STRETCH,
            )
        };
        let clear = |(a, b): &(IVec2, IVec2)| {
            stroke(*a, *b).flat_map(|c| stamp(c, 5)).all(|c| {
                self.plan.get(c) == Cell::Empty
                    && !self.world.is_water(c)
                    && self.plan.is_home_ground(team, c)
            })
        };
        let spots = (NEAREST_WALL..=FURTHEST_WALL)
            .flat_map(|far| [0, 8, -8, 16, -16].map(|aside| stretch(far, aside)));
        let Some((a, b)) = spots.into_iter().find(clear) else {
            return false;
        };
        let painted = self.drag(team, Tool::Wall, 3, a, b);
        if let Some(brain) = &mut self.teams[team].brain {
            brain.guarded = painted;
        }
        if painted {
            self.teams[team].soldier_share = SOLDIERS;
        }
        painted
    }

    /// The town has grown up: paint a wall around it, once. Streets that cross it become gates.
    fn wall_town(&mut self, team: TeamId) -> bool {
        let done = self.teams[team].brain.as_ref().is_none_or(|b| b.walled);
        if done
            || self.population(team) < PEOPLE_FOR_WALL
            || self.teams[team].stock.stone < STONE_FOR_WALL
        {
            return false;
        }
        let hearth = self.teams[team].hearth;
        // Each side runs where the fewest buildings, and the least water, are in its way.
        let side = |out: IVec2| -> i32 {
            let along = ivec2(out.y.abs(), out.x.abs());
            let in_the_way = |far: i32| {
                let line = (-FURTHEST_WALL..=FURTHEST_WALL).step_by(3);
                let near = line.flat_map(|i| stamp(hearth + out * far + along * i, 5));
                near.filter(|c| {
                    matches!(self.plan.get(*c), Cell::Home | Cell::Yard) || self.world.is_water(*c)
                })
                .count()
            };
            (NEAREST_WALL..=FURTHEST_WALL)
                .min_by_key(|far| (in_the_way(*far), *far))
                .unwrap_or(NEAREST_WALL)
        };
        let lo = hearth - ivec2(side(ivec2(-1, 0)), side(ivec2(0, -1)));
        let hi = hearth + ivec2(side(ivec2(1, 0)), side(ivec2(0, 1)));
        let corners = [lo, ivec2(hi.x, lo.y), hi, ivec2(lo.x, hi.y)];
        let mut painted = false;
        for (i, from) in corners.into_iter().enumerate() {
            let line = stroke(from, corners[(i + 1) % 4]);
            for c in line.flat_map(|c| stamp(c, 3)) {
                // Leave gaps where buildings stand, or the wall would replace them.
                if !matches!(self.plan.get(c), Cell::Home | Cell::Yard) {
                    painted |= self.paint(team, Tool::Wall, c, 1);
                }
            }
        }
        if let Some(brain) = &mut self.teams[team].brain {
            brain.walled = painted;
        }
        if painted {
            self.teams[team].soldier_share = SOLDIERS;
        }
        painted
    }

    /// One drag of the brush.
    fn drag(&mut self, team: TeamId, tool: Tool, size: i32, from: IVec2, to: IVec2) -> bool {
        let mut painted = false;
        for c in stroke(from, to) {
            painted |= self.paint(team, tool, c, size);
        }
        painted
    }
}
