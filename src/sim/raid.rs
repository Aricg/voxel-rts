//! Raids: soldiers burn down the other town's homes, storage, fields and the doors in its gates on their own side of the front
//! line, and as far past it as their aggression goes. Those on a wall shoot from
//! there if they can, and otherwise two of them walk up to it. With any aggression at all, soldiers
//! also shoot at every building in range of where they stand.

use bevy::math::{IVec2, IVec3, Vec3Swizzles};
use bevy::platform::collections::HashMap;

use super::blueprint::SiteKind;
use super::plan::Cell;
use super::villager::{Activity, has_room};
use super::voxel::Voxel;
use super::world::{WalkKind, in_map};
use super::{Settlement, TeamId, Villager};

const RAIDERS: usize = 2;
/// How near raiders come to a building on their own side, in cells.
const STAND_OFF: i32 = 10;
/// For a building past the front line they come this much nearer than an arrow flies.
const MARGIN: i32 = 4;
/// Nothing is set alight this near to the soldiers' own homes, storage and fields. Sparks fly
/// almost as far.
const FIREBREAK: i32 = 8;

/// A building that a team wants gone.
pub(super) struct Target {
    pub(super) site: usize,
    /// Whether soldiers walk up to it, and not only shoot if they happen to be in range.
    sought: bool,
    /// Whether it is a wall, of which only the doors in its gates can be burnt.
    pub(super) is_gate: bool,
    /// Whatever still stands of it and burns.
    timber: Vec<IVec3>,
}

impl Settlement {
    /// The cells of a building that soldiers aim for. Of a wall that is only its gates.
    pub(super) fn marks(&self, site: usize) -> &[IVec2] {
        let s = &self.blueprint.sites[site];
        if s.kind == SiteKind::Wall {
            &s.doors
        } else {
            &s.cells
        }
    }

    /// Buildings of other towns that soldiers of a team are to burn down, gates first.
    pub(super) fn raid_targets(&self, team: TeamId) -> Vec<Target> {
        let archers: Vec<IVec2> = self
            .people(team)
            .filter(|v| self.teams[team].aggression > 0 && self.stands_ready(v))
            .map(|v| v.cell())
            .collect();
        // Which buildings are targets, and whether they are worth a walk.
        let mut wanted: HashMap<usize, bool> = HashMap::default();
        for (i, s) in self.blueprint.sites.iter().enumerate() {
            let burns = s.kind.is_raided() || s.kind == SiteKind::Wall && !s.doors.is_empty();
            if s.team == team || !burns {
                continue;
            }
            let marks = self.marks(i);
            let sought = self.is_raidable(team, i);
            if (sought || self.is_near_any(team, &archers, marks)) && !self.is_near_own(team, marks)
            {
                wanted.insert(i, sought);
            }
        }
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut standing: HashMap<usize, Vec<IVec3>> = HashMap::default();
        for (&at, part) in &self.blueprint.parts {
            if wanted.contains_key(&part.site)
                && !part.voxel.is_air()
                && self.world.get(at) == part.voxel
                && self.world.natural(at) != part.voxel
            {
                let timber = standing.entry(part.site).or_default();
                let is_wall = self.is_wall(part.site);
                if part.voxel.tinder() > 0.0 && (!is_wall || part.voxel == Voxel::Door) {
                    timber.push(at);
                }
            }
        }
        // Crops are not in the blueprint.
        for &site in wanted.keys() {
            let s = &self.blueprint.sites[site];
            if s.kind == SiteKind::Farm {
                let crops = s.cells.iter().filter_map(|c| self.dry_crop(*c));
                standing.entry(site).or_default().extend(crops);
            }
        }
        let targets = standing
            .into_iter()
            .filter(|(_, timber)| !timber.is_empty());
        let mut targets: Vec<Target> = targets
            .map(|(site, timber)| Target {
                site,
                sought: wanted[&site],
                is_gate: self.is_wall(site),
                timber,
            })
            .collect();
        targets.sort_by_key(|t| (!t.is_gate, t.site));
        targets
    }

    /// Whether a soldier has nothing better to do than to shoot at whatever is in range: they stand
    /// still, in the red line, on guard or on a raid.
    pub(super) fn stands_ready(&self, v: &Villager) -> bool {
        use Activity::{Idle, Patrol, Raid};
        v.soldier && matches!(v.activity, Idle | Patrol | Raid { .. }) && v.steps_left() == 0
    }

    /// Whether arrows from any of these places could reach the bounds of a building.
    pub(super) fn is_near_any(&self, team: TeamId, archers: &[IVec2], cells: &[IVec2]) -> bool {
        let Some(lo) = cells.iter().copied().reduce(IVec2::min) else {
            return false;
        };
        let hi = cells.iter().copied().reduce(IVec2::max).unwrap_or(lo);
        archers
            .iter()
            .any(|c| self.is_in_range(team, *c, c.clamp(lo, hi)))
    }

    fn middle_of(&self, site: usize) -> IVec2 {
        let marks = self.marks(site);
        marks.iter().copied().sum::<IVec2>() / marks.len().max(1) as i32
    }

    /// Whether a building stands where a team's soldiers do not put up with it: on their own side,
    /// or with any part of it near enough past the line.
    fn is_raidable(&self, team: TeamId, site: usize) -> bool {
        let mut cells = self.marks(site).iter();
        !self.is_across(team, self.middle_of(site)) || cells.any(|c| self.is_hunted(team, *c))
    }

    /// Whether a fire on some cells would be a danger to a team's own town.
    fn is_near_own(&self, team: TeamId, cells: &[IVec2]) -> bool {
        let lo = cells.iter().copied().reduce(IVec2::min).unwrap_or_default() - FIREBREAK;
        let hi = cells.iter().copied().reduce(IVec2::max).unwrap_or_default() + FIREBREAK;
        (lo.y..=hi.y).any(|y| {
            (lo.x..=hi.x).any(|x| {
                let c = IVec2::new(x, y);
                matches!(self.plan.get(c), Cell::Home | Cell::Yard | Cell::Farm)
                    && self.plan.owner(c) == Some(team)
            })
        })
    }

    /// Sends soldiers to the targets, calls them back once those are gone, and has them shoot.
    pub(super) fn raid(&mut self, targets: Vec<Vec<Target>>) {
        for (team, targets) in targets.into_iter().enumerate() {
            for i in 0..self.villagers.len() {
                let v = &self.villagers[i];
                if v.team == team
                    && let Activity::Raid { at } = v.activity
                    && !targets
                        .iter()
                        .any(|t| t.sought && self.marks(t.site).contains(&at))
                {
                    self.villagers[i].drop_everything();
                }
            }
            for target in targets {
                self.raid_one(team, &target);
            }
        }
    }

    fn raid_one(&mut self, team: TeamId, target: &Target) {
        let cells = self.marks(target.site);
        let middle = self.middle_of(target.site);
        let far = |c: IVec2| (c - middle).length_squared();
        let in_range = |c: IVec2| cells.iter().any(|q| self.is_in_range(team, c, *q));
        let mut archers: Vec<usize> = Vec::new();
        let mut raiders = 0;
        // Whether someone who stays where they are can see to it.
        let mut covered = false;
        for (i, v) in self.villagers.iter().enumerate() {
            if v.team != team || !v.soldier {
                continue;
            }
            let raids = matches!(v.activity, Activity::Raid { at } if cells.contains(&at));
            raiders += usize::from(raids);
            if in_range(v.cell()) {
                let up = self.is_on_wall(v);
                let ready = self.teams[team].aggression > 0 && self.stands_ready(v);
                covered |= up || ready && v.rally.is_some();
                if up || raids || ready {
                    archers.push(i);
                }
            }
        }
        // Past the line, the near end is what they have to reach.
        let across = self.is_across(team, middle);
        let line = self.plan.front.line();
        let depth = |c: IVec2| line.iter().map(|p| (*p - c).length_squared()).min();
        let goal = cells.iter().copied().min_by_key(|c| {
            let depth = if across { depth(*c) } else { None };
            (depth, far(*c), c.y, c.x)
        });
        let Some(goal) = goal else { return };

        let site = target.site;
        if !self.is_torched(site) {
            let ready = archers
                .into_iter()
                .filter(|i| self.villagers[*i].next_shot <= self.elapsed);
            if let Some(i) = ready.min_by_key(|i| far(self.villagers[*i].cell())) {
                let me = self.villagers[i].cell();
                let near = target
                    .timber
                    .iter()
                    .filter(|p| self.is_in_range(team, me, p.xz()) && self.fires.can_catch(**p));
                let mark = near.min_by_key(|p| ((p.xz() - me).length_squared(), -p.y, p.z, p.x));
                if let Some(&mark) = mark {
                    self.shoot_fire(i, mark);
                }
            }
        }
        if covered || !target.sought {
            return;
        }
        for _ in raiders..RAIDERS {
            let ready = (0..self.villagers.len()).filter(|&i| {
                let v = &self.villagers[i];
                v.team == team
                    && v.soldier
                    && v.rally.is_none()
                    && matches!(v.activity, Activity::Idle | Activity::Patrol)
                    && !self.plan.front.is_off_limits(team, v.cell())
            });
            let Some(i) = ready.min_by_key(|i| far(self.villagers[*i].cell())) else {
                break;
            };
            self.villagers[i].drop_everything();
            self.villagers[i].activity = Activity::Raid { at: goal };
        }
    }

    /// Walks up to a building on a raid, and waits there while it burns.
    pub(super) fn approach(&mut self, i: usize, at: IVec2) {
        let (team, me) = (self.villagers[i].team, self.villagers[i].cell());
        let near = if self.is_across(team, at) {
            self.reach(team) - MARGIN
        } else {
            STAND_OFF
        };
        // If the line has moved past them, they fall back first.
        let astray = self.plan.front.is_off_limits(team, me);
        if !astray && (at - me).length_squared() <= near * near {
            self.villagers[i].face(at);
        } else if !self.walk_up(i, at, near) {
            self.villagers[i].drop_everything();
        }
    }

    /// Sends a soldier to the closest ground on their own side from where a cell is at most this
    /// far away. Returns false if there is none, or no way there.
    pub(super) fn walk_up(&mut self, i: usize, at: IVec2, near: i32) -> bool {
        let (team, me) = (self.villagers[i].team, self.villagers[i].cell());
        // From further away a few steps make no difference, so not every cell is looked at.
        let step = 1 + near / 16;
        let steps = near / step;
        let stations = self.stations(i);
        let offsets =
            (-steps..=steps).flat_map(|z| (-steps..=steps).map(move |x| IVec2::new(x, z)));
        let spots = offsets.map(|o| at + o * step).filter(|c| {
            (*c - at).length_squared() <= near * near
                && in_map(*c)
                && self.world.walk(*c).kind != WalkKind::Obstacle
                && !self.plan.front.is_off_limits(team, *c)
                && has_room(&stations, *c)
                && self.can_reach(i, *c, 0)
        });
        let spot = spots.min_by_key(|c| ((*c - me).length_squared(), c.y, c.x));
        spot.is_some_and(|c| self.send(i, c, 0))
    }
}
