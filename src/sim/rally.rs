//! The rally line: ground painted red, where a town's soldiers line up wherever it is. It holds one
//! soldier for each cell, and those who are not on it guard the walls as usual.

use bevy::math::IVec2;
use bevy::platform::collections::HashSet;

use super::plan::{Cell, Tool, stamp};
use super::villager::{Activity, has_room};
use super::world::{WalkKind, in_map};
use super::{ONE_SPACE, SIZE, STEP, Settlement, TeamId, Villager};

const SECONDS_BETWEEN_ROLL_CALLS: f32 = 0.5;
/// How far soldiers go from their place in the line to meet an enemy, in cells.
const LUNGE: i32 = 10;
/// How long a place that somebody could not get to is left alone, and any others this near to it.
const SECONDS_UNTIL_RETRY: f32 = 10.0;
const NEARBY: i32 = 8;

/// A painted cell, with room for one soldier.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub at: IVec2,
    /// Nobody is sent here before this time.
    blocked_until: f32,
}

fn within(a: IVec2, b: IVec2, cells: i32) -> bool {
    (a - b).abs().max_element() <= cells
}

/// The most places in the line within one space: those of a line one voxel wide.
pub const MOST_IN_LINE: usize = ONE_SPACE as usize * 2 + 1;

/// Keeps the first cells with room for one more soldier each, up to a number of them, and adds them
/// to the places that are taken.
pub(super) fn keep_apart(cells: &mut Vec<IVec2>, taken: &mut Vec<IVec2>, most: usize) {
    let mut left = most;
    cells.retain(|c| {
        // Nor may the places around it get too many neighbours.
        let around = taken.iter().filter(|q| within(**q, *c, ONE_SPACE));
        let neighbours = |q: &IVec2| taken.iter().filter(|o| within(**o, *q, ONE_SPACE)).count();
        let fits =
            left > 0 && has_room(taken, *c) && around.clone().all(|q| neighbours(q) < MOST_IN_LINE);
        if fits {
            taken.push(*c);
            left -= 1;
        }
        fits
    });
}

impl Settlement {
    /// Whether a soldier could stand at a cell: any open ground or their own walls, on either side
    /// of the front line.
    pub fn can_rally(&self, team: TeamId, c: IVec2) -> bool {
        if !in_map(c - 4) || !in_map(c + 4) || self.world.is_water(c) {
            return false;
        }
        let ours = self.plan.owner(c) == Some(team);
        match self.plan.get(c) {
            Cell::Home => false,
            Cell::Wall | Cell::Gate => ours,
            _ => self.world.walk(c).kind != WalkKind::Obstacle,
        }
    }

    pub fn is_rally(&self, team: TeamId, c: IVec2) -> bool {
        self.teams[team].rally.iter().any(|s| s.at == c)
    }

    /// How many more cells a team can paint: one for each soldier. If soldiers are lost the paint
    /// stays, and those who replace them fill the gaps.
    pub fn rally_room(&self, team: TeamId) -> usize {
        let painted = self.teams[team].rally.len();
        self.soldiers_wanted(team).saturating_sub(painted)
    }

    pub(super) fn paint_rally(&mut self, team: TeamId, mut cells: Vec<IVec2>, centre: IVec2) {
        self.keep_paintable(team, &mut cells, centre);
        let spots = cells.into_iter().map(|at| Spot {
            at,
            blocked_until: 0.0,
        });
        self.teams[team].rally.extend(spots);
        self.until_roll_call = 0.0;
    }

    /// Leaves the cells that would become red: those nearest the middle, while there are soldiers,
    /// and never so many together that the soldiers would crowd. A line has room for all of them.
    fn keep_paintable(&self, team: TeamId, cells: &mut Vec<IVec2>, centre: IVec2) {
        cells.retain(|c| self.can_rally(team, *c) && !self.is_rally(team, *c));
        cells.sort_by_key(|c| (*c - centre).length_squared());
        let mut red: Vec<IVec2> = self.teams[team].rally.iter().map(|s| s.at).collect();
        keep_apart(cells, &mut red, self.rally_room(team));
    }

    /// The cells under a brush where it would do something, or already has.
    pub fn brush_reach(
        &self,
        team: TeamId,
        tool: Tool,
        centre: IVec2,
        size: i32,
    ) -> HashSet<IVec2> {
        let mut cells = stamp(centre, size);
        if tool == Tool::Rally {
            let red: Vec<IVec2> = cells
                .iter()
                .copied()
                .filter(|c| self.is_rally(team, *c))
                .collect();
            self.keep_paintable(team, &mut cells, centre);
            cells.extend(red);
        } else {
            cells.retain(|c| {
                self.plan.can_paint(&self.world, team, tool, *c)
                    || (tool == Tool::Erase && self.is_rally(team, *c))
            });
        }
        cells.into_iter().collect()
    }

    /// Takes the red paint off under a brush, and leaves what the town has built there alone.
    pub fn erase_rally(&mut self, team: TeamId, centre: IVec2, size: i32) {
        let gone = stamp(centre, size);
        self.teams[team].rally.retain(|s| !gone.contains(&s.at));
        self.until_roll_call = 0.0;
    }

    /// Sends the nearest soldiers to every free place in the line, and dismisses those whose place
    /// was erased.
    pub(super) fn tick_rally(&mut self) {
        self.until_roll_call -= STEP;
        if self.until_roll_call > 0.0 {
            return;
        }
        self.until_roll_call = SECONDS_BETWEEN_ROLL_CALLS;
        for team in 0..self.teams.len() {
            let mut spots = std::mem::take(&mut self.teams[team].rally);
            // Something may have been built or grown there since.
            spots.retain(|s| self.can_rally(team, s.at));
            let painted: HashSet<IVec2> = spots.iter().map(|s| s.at).collect();
            let mut taken: HashSet<IVec2> = HashSet::default();
            let mut free: Vec<usize> = Vec::new();
            for i in 0..self.villagers.len() {
                let v = &self.villagers[i];
                if v.team != team || !v.soldier {
                    continue;
                }
                match v.rally {
                    Some(at) if painted.contains(&at) => {
                        taken.insert(at);
                        continue;
                    }
                    Some(_) => {
                        self.villagers[i].rally = None;
                        self.call_off(i);
                    }
                    None => {}
                }
                if matches!(
                    self.villagers[i].activity,
                    Activity::Idle | Activity::Patrol | Activity::Raid { .. }
                ) {
                    free.push(i);
                }
            }
            for spot in &spots {
                if taken.contains(&spot.at) || spot.blocked_until > self.elapsed {
                    continue;
                }
                let far = |i: &usize| (self.villagers[*i].cell() - spot.at).length_squared();
                let Some(i) = free.iter().copied().min_by_key(far) else {
                    break;
                };
                free.retain(|f| *f != i);
                let v = &mut self.villagers[i];
                v.rally = Some(spot.at);
                v.post = None;
                v.drop_everything();
            }
            self.teams[team].rally = spots;
        }
    }

    /// Takes up a soldier's place in the line and faces the enemy. Returns false if they have none,
    /// or cannot get there.
    pub(super) fn line_up(&mut self, i: usize) -> bool {
        let Villager { team, rally, .. } = self.villagers[i];
        let Some(at) = rally else { return false };
        let me = self.villagers[i].cell();
        if me != at && !self.send(i, at, 0) {
            let until = self.elapsed + SECONDS_UNTIL_RETRY;
            for spot in &mut self.teams[team].rally {
                if within(spot.at, at, NEARBY) {
                    spot.blocked_until = until;
                }
            }
            self.villagers[i].rally = None;
            return false;
        }
        let enemy = (0..self.teams.len()).find(|t| *t != team);
        let watch = match enemy {
            Some(enemy) => self.teams[enemy].hearth,
            None => at * 2 - self.teams[team].hearth,
        };
        let watch = watch.clamp(IVec2::ZERO, IVec2::new(SIZE.x - 1, SIZE.z - 1));
        self.villagers[i].stand_guard(watch, 1.0);
        true
    }

    /// Whether a team has soldiers in the line, or on the way there, who would go for an enemy at a
    /// cell.
    pub(super) fn is_near_rally(&self, team: TeamId, c: IVec2) -> bool {
        self.people(team)
            .any(|v| v.rally.is_some_and(|at| within(at, c, LUNGE)))
    }

    /// Whether a soldier in the line goes for an enemy at a cell. They do not leave it for anyone
    /// further away, except to defend themselves.
    pub(super) fn lunges_at(&self, v: &Villager, c: IVec2, threat: bool) -> bool {
        within(v.cell(), c, LUNGE) && (threat || v.rally.is_some_and(|at| within(at, c, LUNGE)))
    }
}
