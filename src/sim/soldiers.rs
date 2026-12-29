//! Soldiers: how many a town keeps, who serves, and which walls they stand on. What they do to
//! intruders is in `combat`, `arrows` and `raid`.

use bevy::math::IVec2;
use bevy::platform::collections::HashSet;

use super::blueprint::cell_of;
use super::plan::{Cell, stamp, stroke};
use super::villager::{Activity, has_room};
use super::world::WalkKind;
use super::{STEP, Settlement, TeamId};

/// Soldiers who find no room on any wall patrol below those that are at most this much further from
/// the front line than the nearest one.
const NEARBY: f32 = 12.0;
/// Room between two soldiers on a wall.
const APART: i32 = 3;
/// How much closer to the line a free post has to be before someone changes over to it.
const WORTH_MOVING: f32 = 6.0;
/// What a post on a wall across the front line counts as in place of a distance, so that soldiers on
/// any other wall change over to it.
const ACROSS: f32 = -WORTH_MOVING * 2.0;
/// How far from a post to look for the ground below the wall.
const FURTHEST_FOOT: i32 = 8;
/// How far from where they are meant to be soldiers without a post look for room to stand.
const SPREADS_OVER: i32 = 10;
const SECONDS_BETWEEN_INSPECTIONS: f32 = 1.0;

/// A place for one soldier on top of a wall.
#[derive(Clone, Copy, Debug)]
pub struct Post {
    pub at: IVec2,
    /// Ground below the wall, from where soldiers climb up.
    foot: IVec2,
    watch: IVec2,
    from_line: f32,
}

impl Post {
    fn is_across(&self) -> bool {
        self.from_line < 0.0
    }
}

impl Settlement {
    /// How many soldiers a team's leader has asked for. None until the first wall is finished.
    pub fn soldiers_wanted(&self, team: TeamId) -> usize {
        if !self.has_walls(team) {
            return 0;
        }
        let share = self.teams[team].soldier_share.min(100) as usize;
        (self.population(team) * share + 50) / 100
    }

    /// People who gather, build and farm.
    pub fn workers(&self, team: TeamId) -> usize {
        self.people(team).filter(|v| !v.soldier).count()
    }

    /// Workers who found nothing to do and are out for a stroll.
    pub fn idle(&self, team: TeamId) -> usize {
        self.people(team)
            .filter(|v| !v.soldier && v.activity == Activity::Wander)
            .count()
    }

    /// Turns workers into soldiers, or back, until their numbers match what was asked for.
    pub(super) fn muster(&mut self) {
        for team in 0..self.teams.len() {
            let wanted = self.soldiers_wanted(team);
            let mut serving = self.population(team) - self.workers(team);
            while serving != wanted {
                let enlist = serving < wanted;
                // Whoever has the least to finish goes first.
                let next = (0..self.villagers.len())
                    .filter(|&i| {
                        let v = &self.villagers[i];
                        // Whoever holds a load or has promised work finishes that first.
                        let free = matches!(
                            v.activity,
                            Activity::Idle | Activity::Wander | Activity::Gather { .. }
                        );
                        v.team == team && v.soldier != enlist && (free || !enlist)
                    })
                    .min_by_key(|&i| {
                        let v = &self.villagers[i];
                        let busy = match v.activity {
                            Activity::Idle | Activity::Wander | Activity::Patrol => 0,
                            Activity::Gather { .. } => 1,
                            _ => 2,
                        };
                        (v.rally.is_some(), busy)
                    });
                let Some(i) = next else { break };
                self.villagers[i].soldier = enlist;
                self.villagers[i].post = None;
                self.villagers[i].rally = None;
                self.call_off(i);
                serving = if enlist { serving + 1 } else { serving - 1 };
            }
        }
    }

    /// Stops someone who is doing a thing that can wait.
    pub(super) fn call_off(&mut self, i: usize) {
        match self.villagers[i].activity {
            Activity::Gather { deposit } => {
                let d = &mut self.world.deposits[deposit];
                d.claimed = d.claimed.saturating_sub(1);
            }
            Activity::Wander
            | Activity::Patrol
            | Activity::Attack { .. }
            | Activity::Raid { .. } => {}
            _ => return,
        }
        self.villagers[i].drop_everything();
    }

    /// Whether a team has walls for soldiers to stand on. Without any, it cannot have soldiers.
    pub fn has_walls(&self, team: TeamId) -> bool {
        !self.teams[team].posts.is_empty()
    }

    pub(super) fn tick_posts(&mut self) {
        self.until_inspection -= STEP;
        if self.until_inspection > 0.0 {
            return;
        }
        self.until_inspection = SECONDS_BETWEEN_INSPECTIONS;
        let line = self.plan.front.line().to_vec();
        self.find_backs(&line);
        self.hang_doors();
        for team in 0..self.teams.len() {
            self.teams[team].posts = self.find_posts(team, &line);
        }
    }

    /// Parts of the blueprint that somebody still has to work on.
    pub(super) fn unfinished_sites(&self) -> HashSet<usize> {
        let held = self.villagers.iter().flat_map(|v| &v.edits);
        let held = held.filter_map(|e| Some(self.blueprint.parts.get(&e.at)?.site));
        let work = self.work.iter().enumerate();
        let open = work.filter(|(_, w)| !w.edits.is_empty()).map(|(i, _)| i);
        open.chain(held).collect()
    }

    /// Whether a soldier may cross the front line: to line up, or to a wall of their own over there.
    pub(super) fn is_bound_across(&self, i: usize) -> bool {
        let v = &self.villagers[i];
        if v.rally.is_some() {
            return true;
        }
        let posts = &self.teams[v.team].posts;
        v.activity == Activity::Patrol
            && v.post.is_some()
            && posts.iter().any(|p| Some(p.at) == v.post && p.is_across())
    }

    /// Spots on top of finished walls, the first to be filled first: every wall across the front
    /// line, then those on the team's own side, the nearest to it first. With no rival there is no line, and
    /// every wall is as good as another.
    fn find_posts(&self, team: TeamId, line: &[IVec2]) -> Vec<Post> {
        let old: HashSet<IVec2> = self.teams[team].posts.iter().map(|p| p.at).collect();
        let unfinished = self.unfinished_sites();
        let mut spots: Vec<(f32, bool, IVec2, IVec2)> = Vec::new();
        for &(site, p) in &self.blueprint.walkway {
            let c = cell_of(p);
            let standing = self.world.walk(c).floor as i32 == p.y && self.world.get(p).is_solid();
            let finished = !unfinished.contains(&site);
            // A new wall has to be finished first, but repairs do not send anyone away.
            if self.blueprint.sites[site].team != team
                || !standing
                || !(finished || old.contains(&c))
                || self.is_over_the_line(team, c)
            {
                continue;
            }
            if self.is_across(team, c) {
                let outwards = c * 2 - self.teams[team].hearth;
                spots.push((ACROSS, old.contains(&c), c, outwards));
                continue;
            }
            let nearest = line.iter().min_by_key(|q| (**q - c).length_squared());
            let far = nearest.map_or(0.0, |q| (*q - c).as_vec2().length());
            let watch = nearest.copied().unwrap_or(c * 2 - self.teams[team].hearth);
            spots.push((far, old.contains(&c), c, watch));
        }
        // Posts that exist already go first, so nobody shuffles about each time the line twitches.
        spots.sort_by(|a, b| {
            let cell = |c: IVec2| (c.y, c.x);
            let order = b.1.cmp(&a.1).then(a.0.total_cmp(&b.0));
            order.then(cell(a.2).cmp(&cell(b.2)))
        });
        let mut posts: Vec<Post> = Vec::new();
        for (from_line, _, at, watch) in spots {
            let apart = |p: &Post| (p.at - at).length_squared() >= APART * APART;
            if posts.iter().all(apart)
                && let Some(foot) = self.foot_of_wall(team, at)
            {
                posts.push(Post {
                    at,
                    foot,
                    watch,
                    from_line,
                });
            }
        }
        posts.sort_by(|a, b| a.from_line.total_cmp(&b.from_line));
        posts
    }

    /// Where to climb up to a post, at the back of the wall.
    fn foot_of_wall(&self, team: TeamId, at: IVec2) -> Option<IVec2> {
        let across = self.is_across(team, at);
        let mut near = stamp(at, FURTHEST_FOOT * 2 + 1);
        near.sort_by_key(|c| ((*c - at).length_squared(), c.y, c.x));
        near.into_iter().find(|c| {
            !matches!(self.plan.get(*c), Cell::Wall | Cell::Gate)
                && self.world.wall_owner(*c).is_none()
                && self.world.walk(*c).kind != WalkKind::Obstacle
                && (across || !self.plan.front.is_off_limits(team, *c))
                && self.can_climb(stroke(*c, at))
        })
    }

    /// Where the other soldiers of someone's team stand or are about to.
    pub(super) fn stations(&self, i: usize) -> Vec<IVec2> {
        let me = &self.villagers[i];
        let others = self.people(me.team).filter(|v| v.soldier && v.id != me.id);
        others.map(|v| v.heads_for()).collect()
    }

    /// The nearest open ground to a cell where a soldier has room to stand, or the cell itself if
    /// there is none. If the cell is at the foot of a wall, they stay behind that.
    fn station_near(&self, i: usize, c: IVec2, wall: Option<IVec2>) -> IVec2 {
        let team = self.villagers[i].team;
        let stations = self.stations(i);
        let mut near = stamp(c, SPREADS_OVER * 2 + 1);
        near.sort_by_key(|q| ((*q - c).length_squared(), q.y, q.x));
        let free = near.into_iter().find(|q| {
            has_room(&stations, *q)
                && self.plan.get(*q) != Cell::Home
                && wall.is_none_or(|w| (*q - w).dot(c - w) > 0)
                && !stroke(c, *q).any(|s| {
                    // Towers stick out from what is painted.
                    matches!(self.plan.get(s), Cell::Wall | Cell::Gate)
                        || self.world.wall_owner(s).is_some()
                })
                && self.world.walk(*q).kind != WalkKind::Obstacle
                && !self.plan.front.is_off_limits(team, *q)
                && self.can_reach(i, *q, 0)
        });
        free.unwrap_or(c)
    }

    /// Stands on a wall across the front line, or on the nearest to it with room. If every wall is
    /// full, walks along the foot of those on the town's own side.
    pub(super) fn guard(&mut self, i: usize) {
        let v = &self.villagers[i];
        let (team, me, mine) = (v.team, v.cell(), v.post);
        let taken: HashSet<IVec2> = self
            .people(team)
            .filter_map(|v| v.post)
            .filter(|p| Some(*p) != mine)
            .collect();
        let posts = &self.teams[team].posts;
        let mut open = posts
            .iter()
            .filter(|p| p.at == me || self.can_reach(i, p.foot, 0));
        let held = open.clone().find(|p| Some(p.at) == mine).copied();
        let free = open.find(|p| !taken.contains(&p.at)).copied();
        // The line draws people along the wall as it moves, but not for the sake of a few steps.
        let post = match (held, free) {
            (Some(held), Some(free)) if free.from_line + WORTH_MOVING < held.from_line => {
                Some(free)
            }
            (held, free) => held.or(free),
        };
        self.villagers[i].post = post.map(|p| p.at);
        let pause = 1.0 + self.rng.unit() * 2.0;
        if let Some(post) = post {
            self.villagers[i].stand_guard(post.watch, pause);
            if me != post.at && (self.send(i, post.foot, 0) || me == post.foot) {
                self.villagers[i].climb(stroke(post.foot, post.at).skip(1));
            }
            return;
        }
        let posts = self.teams[team].posts.iter().copied();
        let mut beats: Vec<Post> = posts
            .filter(|p| !p.is_across() && self.can_reach(i, p.foot, 1))
            .collect();
        let nearest = beats.first().map_or(0.0, |p| p.from_line);
        beats.retain(|p| p.from_line <= nearest + NEARBY);
        if beats.is_empty() {
            // Nobody hangs about below a wall among the enemy.
            let refuge = self.refuge(i);
            self.villagers[i].stand_guard(refuge, pause);
            if (refuge - me).abs().max_element() > SPREADS_OVER || !has_room(&self.stations(i), me)
            {
                let spot = self.station_near(i, refuge, None);
                self.send(i, spot, 0);
            }
            return;
        }
        let beat = beats[self.rng.range(0, beats.len() as i32 - 1) as usize];
        self.villagers[i].stand_guard(beat.watch, pause);
        let spot = self.station_near(i, beat.foot, Some(beat.at));
        self.send(i, spot, 0);
    }
}
