//! What each villager is doing.

use std::collections::VecDeque;

use bevy::math::{IVec2, Vec2, Vec3, ivec2, vec2, vec3};

use super::blueprint::{SiteKind, cell_of};
use super::season::Calendar;
use super::voxel::{Material, Voxel};
use super::world::{WalkKind, World};
use super::{Edit, SHARES, STEP, Settlement, Stock, TeamId, VOXELS_PER_LOAD};

const SPEED: f32 = 6.5;
const PATH_SPEED: f32 = 10.5;
/// How far away a builder can place a voxel.
const REACH: i32 = 4;
const SECONDS_PER_VOXEL: f32 = 0.09;
/// Units of stock in one harvested load.
const LOAD: u32 = 5;
/// Stock that wall builders leave for homes.
pub(super) const KEPT_FROM_WALLS: u32 = 8;
/// Below this much of a material that building needs, people fetch it before anything else.
const LOW_STOCK: u32 = 20;
/// Large sites have room for more builders at once.
const FEWEST_BUILDERS: usize = 4;
const CELLS_PER_BUILDER: usize = 30;
/// The most people of one town who work in the same space, and how far that space reaches from
/// the spot each of them works on.
pub const MOST_IN_ONE_SPACE: usize = 3;
pub const ONE_SPACE: i32 = 2;
/// How many loads ahead a builder looks for a part of a site where there is room.
const RUNS_AHEAD: usize = 6;
/// Builders bring one load for each stretch of this many voxels between the yard and the site.
const VOXELS_PER_EXTRA_LOAD: i32 = 40;
const MOST_LOADS: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity {
    Idle,
    /// Walking to a deposit, then cutting it.
    Gather {
        deposit: usize,
    },
    /// Bringing a load back to the yard.
    Deliver,
    /// Picking up material that has been set aside for a job.
    Fetch {
        material: Material,
    },
    Build,
    /// Sowing or reaping a few beds of a field.
    Farm,
    /// Running for a bucket of water.
    Draw,
    /// Carrying it to the fire.
    Douse,
    /// Nothing to do, so taking a stroll.
    Wander,
    /// On the way to a post as a soldier, or standing guard there.
    Patrol,
    /// Running up to someone from another town, then striking.
    Attack {
        enemy: u32,
    },
    /// Walking up to a building of another town to burn it down, then waiting there.
    Raid {
        at: IVec2,
    },
    /// Running home after an attack.
    Flee,
}

#[derive(Clone, Debug)]
pub struct Villager {
    /// Stays the same for life, and is never given to anyone else.
    pub id: u32,
    pub team: TeamId,
    /// Soldiers leave the town's work to others, but still help put out fires.
    pub soldier: bool,
    /// The spot on a wall that a soldier has claimed.
    pub post: Option<IVec2>,
    /// Their place in the line that the town's leader painted, which goes before any post.
    pub rally: Option<IVec2>,
    /// When a soldier on a wall may shoot again.
    pub(super) next_shot: f32,
    /// Middle of the soles, in voxel units.
    pub pos: Vec3,
    pub previous: Vec3,
    pub facing: Vec2,
    pub activity: Activity,
    pub carrying: Option<Material>,
    /// Voxels this villager has promised to place.
    pub edits: VecDeque<Edit>,
    /// Beds this villager is on the way to work on.
    pub(super) rows: VecDeque<IVec2>,
    /// Beds cut on this trip.
    pub(super) reaped: u32,
    /// Units of stock in the load being brought home.
    load: u32,
    /// Shares of material taken from old buildings, on the way back to the yard.
    salvage: Stock,
    /// Whether they carry a full bucket.
    pub bucket: bool,
    /// The flames and the water a firefighter has in mind. A soldier on guard looks at the first.
    pub(super) target: IVec2,
    pub(super) water: IVec2,
    /// Picks clothes and hair.
    pub look: u32,
    /// True while swinging a tool.
    pub working: bool,
    route: VecDeque<IVec2>,
    timer: f32,
}

impl Villager {
    pub fn new(world: &World, id: u32, team: TeamId, c: IVec2, look: u32) -> Self {
        let pos = foot(world, c);
        Self {
            id,
            team,
            soldier: false,
            post: None,
            rally: None,
            next_shot: 0.0,
            pos,
            previous: pos,
            facing: Vec2::Y,
            activity: Activity::Idle,
            carrying: None,
            edits: VecDeque::new(),
            rows: VecDeque::new(),
            reaped: 0,
            load: 0,
            salvage: Stock::default(),
            bucket: false,
            target: c,
            water: c,
            look,
            working: false,
            route: VecDeque::new(),
            timer: 0.0,
        }
    }

    pub fn cell(&self) -> IVec2 {
        ivec2(self.pos.x.floor() as i32, self.pos.z.floor() as i32)
    }

    pub(super) fn face(&mut self, c: IVec2) {
        let d = c.as_vec2() + 0.5 - vec2(self.pos.x, self.pos.z);
        if d.length_squared() > 0.01 {
            self.facing = d.normalize();
        }
    }

    pub(super) fn start_field_work(&mut self, rows: VecDeque<IVec2>) {
        self.rows = rows;
        self.activity = Activity::Farm;
        self.timer = 0.0;
    }

    /// Whether someone is out in the fields or bringing in what grew there.
    pub(super) fn is_farming(&self) -> bool {
        self.activity == Activity::Farm || self.carrying == Some(Material::Food)
    }

    pub(super) fn is_firefighter(&self) -> bool {
        matches!(self.activity, Activity::Draw | Activity::Douse)
    }

    /// Stands ready for something new. Not for people who hold material or have promised work.
    pub(super) fn drop_everything(&mut self) {
        self.activity = Activity::Idle;
        self.bucket = false;
        self.route.clear();
        self.timer = 0.0;
    }

    /// Where they are going, or where they are if they stand still.
    pub fn heads_for(&self) -> IVec2 {
        self.route.back().copied().unwrap_or(self.cell())
    }

    pub(super) fn steps_left(&self) -> usize {
        self.route.len()
    }

    /// Lets go of a load, without bringing it anywhere.
    pub(super) fn drop_load(&mut self) {
        self.carrying = None;
        self.load = 0;
        self.reaped = 0;
    }

    /// Takes back the material set aside for one voxel.
    pub(super) fn put_aside(&mut self, material: Material, e: &Edit) {
        *self.salvage.of_mut(material) += e.cost;
    }

    /// Goes only half the way, unless it is a short one.
    pub(super) fn shorten_route(&mut self) {
        let half = self.route.len() / 2;
        self.route.truncate(half.max(8));
    }

    /// Watches a cell for a while, after walking to wherever the route leads.
    pub(super) fn stand_guard(&mut self, watch: IVec2, seconds: f32) {
        self.activity = Activity::Patrol;
        self.target = watch;
        self.timer = seconds;
    }

    /// Goes on over these cells at the end of the route, however steep they are.
    pub(super) fn climb(&mut self, cells: impl Iterator<Item = IVec2>) {
        self.route.extend(cells);
    }

    pub(super) fn carry_home(&mut self, material: Material, load: u32) {
        self.carrying = Some(material);
        self.load = load;
        self.activity = Activity::Deliver;
    }

    /// Swings a tool at a cell. Returns true each time `seconds` of work are done.
    pub(super) fn work_at(&mut self, c: IVec2, seconds: f32) -> bool {
        self.face(c);
        self.working = true;
        self.timer += STEP;
        let done = self.timer >= seconds;
        if done {
            self.timer = 0.0;
        }
        done
    }

    /// Moves along the route. Returns true once there is nowhere left to go.
    fn walk(&mut self, world: &World, pace: f32) -> bool {
        let Some(&next) = self.route.front() else {
            // Settle on to ground that was dug or filled underfoot.
            let y = world.walk(self.cell()).floor as f32 + 1.0;
            self.pos.y += (y - self.pos.y).clamp(-0.3, 0.3);
            return true;
        };
        let goal = foot(world, next);
        let flat = vec2(goal.x - self.pos.x, goal.z - self.pos.z);
        let speed = match world.walk(self.cell()).kind {
            WalkKind::Path => PATH_SPEED,
            WalkKind::Ground | WalkKind::Field => SPEED * pace,
            WalkKind::Obstacle => SPEED * 0.5,
        };
        let step = speed * STEP;
        // Hop up and down single voxels, and climb anything taller at a steady pace.
        // Going up a wall comes before stepping on to it, and stepping off comes before going down.
        let rise = goal.y - self.pos.y;
        if rise > -2.5 || flat.length() < 0.3 {
            self.pos.y += rise.clamp(-0.35, 0.35);
        }
        if rise > 2.5 {
            self.facing = flat.normalize_or(self.facing);
            return false;
        }
        if flat.length() <= step {
            self.pos.x = goal.x;
            self.pos.z = goal.z;
            if (goal.y - self.pos.y).abs() < 0.05 {
                self.route.pop_front();
            }
        } else {
            self.facing = flat.normalize();
            let v = self.facing * step;
            self.pos += vec3(v.x, 0.0, v.y);
        }
        false
    }
}

/// Whether one more person can work on a spot without crowding those already there.
pub(super) fn has_room(workplaces: &[IVec2], c: IVec2) -> bool {
    let near = |p: &&IVec2| (**p - c).abs().max_element() <= ONE_SPACE;
    workplaces.iter().filter(near).count() < MOST_IN_ONE_SPACE
}

fn foot(world: &World, c: IVec2) -> Vec3 {
    vec3(
        c.x as f32 + 0.5,
        world.walk(c).floor as f32 + 1.0,
        c.y as f32 + 0.5,
    )
}

impl Settlement {
    pub(super) fn tick_villager(&mut self, i: usize) {
        let team = self.villagers[i].team;
        let hunger = if self.is_hungry(team) { 0.75 } else { 1.0 };
        // The line may have moved since a soldier set off.
        let v = &self.villagers[i];
        let (me, next) = (v.cell(), v.route.front().copied());
        let strays = v.soldier
            && !self.is_bound_across(i)
            && next.is_some_and(|c| self.is_closed_to(i, c))
            && !self.is_closed_to(i, me);
        // A gate may have been finished in the meantime.
        if next.is_some_and(|c| c != me && self.world.is_shut(team, me, c)) {
            self.give_up(i);
        }
        let v = &mut self.villagers[i];
        let hurry = match v.activity {
            Activity::Draw | Activity::Douse => 1.5,
            Activity::Attack { .. } => 1.4,
            Activity::Flee => 1.6,
            _ => 1.0,
        };
        let pace = Calendar::at(self.elapsed).pace() * hunger * hurry;
        v.previous = v.pos;
        v.working = false;
        if strays {
            v.drop_everything();
        }
        if !v.walk(&self.world, pace) {
            return;
        }
        match v.activity {
            Activity::Idle => self.choose(i),
            Activity::Gather { deposit } => self.gather(i, deposit),
            Activity::Deliver => {
                if let Some(m) = self.villagers[i].carrying.take() {
                    let load = self.villagers[i].load;
                    *self.teams[team].stock.of_mut(m) += load;
                    if m == Material::Food {
                        self.teams[team].harvested += load;
                    }
                }
                self.store_salvage(i);
                self.villagers[i].activity = Activity::Idle;
            }
            Activity::Fetch { material } => {
                let v = &mut self.villagers[i];
                v.carrying = Some(material);
                v.activity = Activity::Build;
            }
            Activity::Build => self.build(i),
            Activity::Farm => self.tend(i),
            Activity::Draw => self.draw_water(i),
            Activity::Douse => self.douse(i),
            Activity::Attack { enemy } => self.attack(i, enemy),
            Activity::Raid { at } => self.approach(i, at),
            Activity::Flee => self.villagers[i].activity = Activity::Idle,
            Activity::Wander => {
                let v = &mut self.villagers[i];
                v.timer -= STEP;
                if v.timer <= 0.0 {
                    // Look for work at once, so nobody seems busy between two strolls.
                    v.activity = Activity::Idle;
                    self.choose(i);
                }
            }
            Activity::Patrol => {
                let v = &mut self.villagers[i];
                v.face(v.target);
                v.timer -= STEP;
                if v.timer <= 0.0 {
                    v.activity = Activity::Idle;
                }
            }
        }
    }

    /// Whether a soldier has to keep off a cell, unless on the way to a wall across the line.
    fn is_closed_to(&self, i: usize, c: IVec2) -> bool {
        let v = &self.villagers[i];
        let attacks = matches!(v.activity, Activity::Attack { .. });
        self.plan.front.is_closed(v.team, c, attacks)
    }

    /// Drops whatever someone is doing, for others to take over.
    fn give_up(&mut self, i: usize) {
        self.abandon_work(i);
        self.villagers[i].drop_everything();
    }

    /// Sets off towards a cell. Returns false if there is no need to walk, or no way there. Whoever
    /// is shut out of the place where they work gives up that work.
    /// Soldiers never cross the front line, except to line up or to reach a wall of their own, and to
    /// come back.
    pub(super) fn send(&mut self, i: usize, goal: IVec2, reach: i32) -> bool {
        let start = self.villagers[i].cell();
        if !self.can_reach(i, goal, reach) {
            use Activity::*;
            self.villagers[i].route.clear();
            if matches!(
                self.villagers[i].activity,
                Gather { .. } | Deliver | Fetch { .. } | Build | Farm | Draw | Douse
            ) {
                self.give_up(i);
            }
            return false;
        }
        let Villager { team, soldier, .. } = self.villagers[i];
        let attacks = matches!(self.villagers[i].activity, Activity::Attack { .. });
        let kept_in = soldier && !self.is_bound_across(i);
        let front = &self.plan.front;
        let closed = |c: IVec2| kept_in && front.is_closed(team, c, attacks);
        let route = if closed(goal) && !closed(start) {
            Vec::new()
        } else {
            self.router
                .find(&self.world, team, start, goal, reach, closed)
        };
        self.villagers[i].route = route.into();
        !self.villagers[i].route.is_empty()
    }

    /// The nearest yard of a villager's own team that they can get to, or the hearth if there is
    /// none.
    pub(super) fn nearest_yard(&self, i: usize) -> IVec2 {
        let (team, from) = (self.villagers[i].team, self.villagers[i].cell());
        self.pile_cells(team)
            .filter(|c| self.can_reach(i, *c, 2))
            .min_by_key(|c| (*c - from).length_squared())
            .unwrap_or(self.teams[team].hearth)
    }

    fn choose(&mut self, i: usize) {
        // Those in the line hold it, even while the town burns.
        if self.villagers[i].rally.is_some() && self.line_up(i) {
            return;
        }
        if self.take_fire_work(i) {
            return;
        }
        if self.villagers[i].soldier {
            self.guard(i);
            return;
        }
        // Whoever is shut out of their own town can do nothing for it.
        if !self.can_reach(i, self.nearest_yard(i), 2) {
            self.stroll(i);
            return;
        }
        // A gate without doors lets the enemy in.
        if self.take_job(i, true) {
            return;
        }
        // Fields cannot wait, so they come next.
        if self.take_field_work(i) {
            return;
        }
        let team = self.villagers[i].team;
        let builders = self.people(team).filter(|v| !v.edits.is_empty()).count();
        // Keep some people gathering, or a big plan would stall when the yard runs dry.
        let enough = (self.workers(team) * 2).div_ceil(3);
        if builders < enough && self.take_job(i, false) {
            return;
        }
        if self.take_deposit(i) {
            return;
        }
        if self.take_job(i, false) {
            return;
        }
        self.stroll(i);
    }

    /// The spots a team's people work on or are on the way to. Firefighters and soldiers keep out
    /// of each other's way on their own.
    pub fn workplaces(&self, team: TeamId) -> Vec<IVec2> {
        let spot = |v: &Villager| match v.activity {
            Activity::Gather { deposit } => Some(self.world.deposits[deposit].cell),
            Activity::Fetch { .. } | Activity::Build => v.edits.front().map(|e| cell_of(e.at)),
            Activity::Farm => v.rows.front().copied(),
            _ => None,
        };
        self.people(team).filter_map(spot).collect()
    }

    fn stroll(&mut self, i: usize) {
        let team = self.villagers[i].team;
        let near = self.villagers[i].cell();
        let mut goal = near + ivec2(self.rng.range(-14, 14), self.rng.range(-14, 14));
        // Nobody strolls among the enemy.
        if !self.is_safe(team, goal) {
            goal = self.refuge(i);
        }
        let goal = goal.clamp(ivec2(4, 4), ivec2(super::SIZE.x - 5, super::SIZE.z - 5));
        let v = &mut self.villagers[i];
        v.activity = Activity::Wander;
        v.timer = 1.0 + self.rng.unit() * 2.0;
        if self.world.walk(goal).kind != WalkKind::Obstacle {
            self.send(i, goal, 1);
        }
    }

    /// Whether a stretch of wall has a gate that lost its doors.
    fn is_breached(&self, w: usize) -> bool {
        let site = self.blueprint.sites.get(w);
        site.is_some_and(|s| {
            s.kind == SiteKind::Wall && s.doors.iter().any(|c| self.world.is_breached(*c))
        })
    }

    /// Stock of each material that builders of a site leave for others.
    fn spared(&self, w: usize) -> u32 {
        if self.is_wall(w) && !self.is_breached(w) {
            KEPT_FROM_WALLS
        } else {
            0
        }
    }

    /// Claims the next few voxels of the best building site. If it is urgent, only gates without
    /// doors will do.
    fn take_job(&mut self, i: usize, urgent: bool) -> bool {
        let me = self.villagers[i].cell();
        let team = self.villagers[i].team;
        if urgent && !(0..self.work.len()).any(|w| self.work[w].team == team && self.is_breached(w))
        {
            return false;
        }
        let stock = self.teams[team].stock;
        let mut crowd = vec![0usize; self.work.len()];
        for v in &self.villagers {
            if let Some(e) = v.edits.front()
                && let Some(part) = self.blueprint.parts.get(&e.at)
            {
                crowd[part.site] += 1;
            }
        }
        let workplaces = self.workplaces(team);
        let best = (0..self.work.len())
            .filter(|&w| {
                let work = &self.work[w];
                if work.team != team || urgent && !self.is_breached(w) {
                    return false;
                }
                let Some(e) = work.edits.front() else {
                    return false;
                };
                let supplied = e.voxel.material();
                let supplied = supplied.is_none_or(|m| stock.of(m) > self.spared(w));
                supplied
                    && !self.fires.hot.contains(&w)
                    && self.is_clear(w)
                    && self.can_reach(i, cell_of(e.at), REACH - 1)
                    && crowd[w] < self.room_for_builders(w)
                    && self.roomy_run(w, &workplaces).is_some()
            })
            .min_by_key(|&w| {
                // Tilling is quick and crops need the time, so it goes ahead of building.
                // Town walls take a lot of stone and can wait until people have homes.
                let rank = match self.work[w].edits[0].voxel {
                    Voxel::Tilled | Voxel::Furrow => 0,
                    _ if self.is_wall(w) => 2,
                    _ => 1,
                };
                (rank, (self.work[w].middle - me).length_squared())
            });
        let Some(w) = best else { return false };
        let Some(from) = self.roomy_run(w, &workplaces) else {
            return false;
        };
        // Whatever comes before that is left for the people who are already there.
        let skipped: Vec<Edit> = self.work[w].edits.drain(..from).collect();

        // Usually that is a single run of one material. A trip to a far site takes several runs, with
        // whatever each of them needs.
        let load = self.voxels_per_load(w);
        let most = load * self.loads_per_trip(w);
        let spare = self.spared(w);
        let mut edits: VecDeque<Edit> = VecDeque::new();
        let mut fetch = None;
        while let Some(e) = self.work[w].edits.front() {
            let material = e.voxel.material();
            let stock = &mut self.teams[team].stock;
            if edits.len() >= most || material.is_some_and(|m| stock.of(m) <= spare) {
                break;
            }
            let mut run = Vec::new();
            while run.len() < load.min(most - edits.len())
                && let Some(e) = self.work[w].edits.front()
                && e.voxel.material() == material
            {
                run.extend(self.work[w].edits.pop_front());
            }
            if let Some(m) = material {
                *stock.of_mut(m) -= 1;
                fetch = fetch.or(material);
                // Split the unit so that the shares of all voxels add up to exactly one.
                let n = run.len() as u32;
                for (k, e) in (0..).zip(&mut run) {
                    e.cost = SHARES * (k + 1) / n - SHARES * k / n;
                }
            }
            edits.extend(run);
            if most == load {
                break;
            }
        }
        for e in skipped.into_iter().rev() {
            self.work[w].edits.push_front(e);
        }
        self.revision += 1;
        self.villagers[i].edits = edits;
        match fetch {
            Some(material) => {
                self.villagers[i].activity = Activity::Fetch { material };
                let yard = self.nearest_yard(i);
                self.send(i, yard, 2);
            }
            None => self.villagers[i].activity = Activity::Build,
        }
        true
    }

    /// Where in a site's list of work there is room for one more builder. They look only a little
    /// ahead, and for the same material, so that a site still goes up from the bottom. It is always
    /// the start of a load, so a site never takes more loads than [`Settlement::needed`] counts.
    fn roomy_run(&self, w: usize, workplaces: &[IVec2]) -> Option<usize> {
        let edits = &self.work[w].edits;
        let first = edits.front()?.voxel.material();
        let load = self.voxels_per_load(w);
        let mut from = 0;
        for _ in 0..RUNS_AHEAD {
            let e = edits.get(from)?;
            let material = e.voxel.material();
            if material == first && has_room(workplaces, cell_of(e.at)) {
                return Some(from);
            }
            let rest = edits.range(from..).take(load);
            from += rest.take_while(|e| e.voxel.material() == material).count();
        }
        None
    }

    /// How many voxels of a site one unit of material makes.
    pub(super) fn voxels_per_load(&self, w: usize) -> usize {
        // Rough stone goes further than carpentry.
        VOXELS_PER_LOAD * if self.is_wall(w) { 2 } else { 1 }
    }

    /// How many loads a builder brings to a site at once: more if it is far from every yard, or
    /// most of the time would go into walking.
    fn loads_per_trip(&self, w: usize) -> usize {
        let (team, site) = (self.work[w].team, self.work[w].middle);
        let far = |c: IVec2| (c - site).length_squared();
        let nearest = self.pile_cells(team).map(far).min();
        let nearest = nearest.unwrap_or_else(|| far(self.teams[team].hearth));
        (nearest.isqrt() / VOXELS_PER_EXTRA_LOAD).clamp(1, MOST_LOADS) as usize
    }

    pub(super) fn is_wall(&self, w: usize) -> bool {
        let site = self.blueprint.sites.get(w);
        site.is_some_and(|s| s.kind == SiteKind::Wall)
    }

    fn room_for_builders(&self, w: usize) -> usize {
        let cells = self.blueprint.sites.get(w).map_or(0, |s| s.cells.len());
        FEWEST_BUILDERS + cells / CELLS_PER_BUILDER
    }

    /// Whether every tree and boulder on a site has been cleared away.
    fn is_clear(&self, w: usize) -> bool {
        let open_air = self.blueprint.sites.get(w).is_some_and(|s| {
            use super::blueprint::SiteKind::*;
            matches!(s.kind, Path | Garden)
        });
        // Paths are laid around obstacles and patched up once those are gone.
        open_air
            || self.work[w]
                .blocked_by
                .iter()
                .all(|d| self.world.deposits[*d].loads == 0)
    }

    fn build(&mut self, i: usize) {
        let Some(&e) = self.villagers[i].edits.front() else {
            let v = &mut self.villagers[i];
            v.carrying = None;
            v.activity = Activity::Idle;
            let Stock { wood, stone, .. } = v.salvage;
            if wood + stone > 0 {
                let most = if wood >= stone {
                    Material::Wood
                } else {
                    Material::Stone
                };
                v.carry_home(most, 0);
                let yard = self.nearest_yard(i);
                self.send(i, yard, 2);
            }
            return;
        };
        let me = self.villagers[i].cell();
        let goal = cell_of(e.at);
        if (goal - me).abs().max_element() > REACH && self.send(i, goal, REACH - 1) {
            return;
        }
        if self.villagers[i].activity != Activity::Build {
            return;
        }
        // Swapping a voxel for another means taking the old one out first.
        let now = self.world.get(e.at);
        let swap =
            now.material().is_some() && now != e.voxel && e.voxel != self.world.natural(e.at);
        let seconds = SECONDS_PER_VOXEL * if swap { 2.0 } else { 1.0 };
        if self.villagers[i].work_at(goal, seconds) {
            self.villagers[i].edits.pop_front();
            let left = self.apply(e);
            for m in [Material::Wood, Material::Stone] {
                *self.villagers[i].salvage.of_mut(m) += left.of(m);
            }
        }
    }

    /// Adds the material a villager saved from old buildings to the stores.
    pub(super) fn store_salvage(&mut self, i: usize) {
        let saved = std::mem::take(&mut self.villagers[i].salvage);
        let team = &mut self.teams[self.villagers[i].team];
        for m in [Material::Wood, Material::Stone] {
            let shares = team.salvage.of(m) + saved.of(m);
            *team.stock.of_mut(m) += shares / SHARES;
            *team.salvage.of_mut(m) = shares % SHARES;
        }
    }

    /// The material that building is about to run out of, if there is one.
    fn running_out(&self, team: TeamId) -> Option<Material> {
        let (stock, need) = (self.teams[team].stock, self.needed(team));
        [Material::Wood, Material::Stone]
            .into_iter()
            .filter(|m| stock.of(*m) < need.of(*m).min(LOW_STOCK))
            .min_by_key(|m| stock.of(*m))
    }

    /// Claims a load from a tree or boulder: what building is about to run out of first, then
    /// whatever is in the way, then what the yards have room for.
    fn take_deposit(&mut self, i: usize) -> bool {
        let me = self.villagers[i].cell();
        let team = self.villagers[i].team;
        let in_the_way: Vec<usize> = self
            .work
            .iter()
            .filter(|w| w.team == team)
            .flat_map(|w| w.blocked_by.iter().copied())
            .collect();
        let workplaces = self.workplaces(team);
        let free = |id: &usize| {
            let d = &self.world.deposits[*id];
            d.loads > d.claimed && self.can_reach(i, d.cell, 2) && has_room(&workplaces, d.cell)
        };
        let distance = |id: &usize| (self.world.deposits[*id].cell - me).length_squared();
        let nearest = |m: Material| {
            (0..self.world.deposits.len())
                .filter(free)
                .filter(|id| self.world.deposits[*id].material == m)
                .min_by_key(distance)
        };
        let blocking = |m: Option<Material>| {
            in_the_way
                .iter()
                .copied()
                .filter(free)
                .filter(|id| m.is_none_or(|m| self.world.deposits[*id].material == m))
                .min_by_key(distance)
        };
        // If it can be had by clearing a building site, so much the better.
        let mut pick = self
            .running_out(team)
            .and_then(|m| blocking(Some(m)).or_else(|| nearest(m)))
            .or_else(|| blocking(None));
        if pick.is_none() {
            // Stone is needed far less often than wood.
            let Stock { wood, stone, .. } = self.teams[team].stock;
            let full = self.stock_limit(team);
            let wanted = match (wood < full, stone < full / 2) {
                (true, true) if stone * 2 < wood => Some(Material::Stone),
                (true, _) => Some(Material::Wood),
                (false, true) => Some(Material::Stone),
                (false, false) => None,
            };
            pick = wanted.and_then(|m| nearest(m).or_else(|| nearest(Material::Wood)));
        }
        let Some(id) = pick else { return false };
        self.world.deposits[id].claimed += 1;
        let v = &mut self.villagers[i];
        v.activity = Activity::Gather { deposit: id };
        v.timer = 0.0;
        let d = &self.world.deposits[id];
        let (goal, reach) = (d.cell, if d.material == Material::Stone { 6 } else { 2 });
        self.send(i, goal, reach);
        true
    }

    /// How much of each material a team's yards have room for.
    pub fn stock_limit(&self, team: TeamId) -> u32 {
        (self.pile_cells(team).count() as u32 * 3 / 2).max(60)
    }

    fn gather(&mut self, i: usize, id: usize) {
        let d = &mut self.world.deposits[id];
        if d.loads == 0 {
            // It burnt down first.
            d.claimed = d.claimed.saturating_sub(1);
            self.villagers[i].drop_everything();
            return;
        }
        let (cell, material) = (d.cell, d.material);
        let v = &mut self.villagers[i];
        v.face(cell);
        v.working = true;
        v.timer += STEP;
        if v.timer < 2.6 {
            return;
        }
        v.timer = 0.0;
        v.carry_home(material, LOAD);
        self.world.harvest(id);
        let d = &mut self.world.deposits[id];
        d.claimed -= 1;
        if d.loads == 0 && self.work.iter().any(|w| w.blocked_by.contains(&id)) {
            self.replan = true;
        }
        let yard = self.nearest_yard(i);
        self.send(i, yard, 2);
    }
}
