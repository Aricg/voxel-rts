//! Crops: what is sown where, how it grows, and the villagers' work in the fields.
//!
//! The blueprint only says which cells are beds. What stands on them changes with time, so it is
//! kept here instead, much like the stock piles in the yards.

use std::collections::{BTreeMap, VecDeque};

use bevy::math::{IVec2, IVec3, ivec3};

use super::rng::hash;
use super::season::Season;
use super::villager::{Activity, has_room};
use super::voxel::{Material, Voxel};
use super::{STEP, Settlement, TeamId};

/// Seconds of good weather from sowing to ripeness, give or take a little for each plant.
const RIPENS_AFTER: f32 = 100.0;
/// Crops change shape together every so often, which spares the renderer.
const SECONDS_BETWEEN_LOOKS: f32 = 2.0;
/// Beds one villager takes on at a time.
const BEDS_PER_TRIP: usize = 10;
const SECONDS_TO_SOW: f32 = 0.25;
const SECONDS_TO_REAP: f32 = 0.7;
/// Ripe beds that make one unit of food.
const BEDS_PER_FOOD: u32 = 2;
/// People who can live off berries and fish. Everyone beyond that eats from the stores.
pub const FORAGERS: usize = 12;
/// How long one person lives on one unit of food. A whole year takes four.
const SECONDS_PER_MEAL: f32 = 120.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropKind {
    Wheat,
    Greens,
    Pumpkin,
}

/// A ground cell the blueprint sets aside for one plant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bed {
    pub cell: IVec2,
    /// Y of the soil. The plant stands one voxel higher.
    pub soil: i32,
    pub kind: CropKind,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Growth {
    Bare,
    /// From 0 when just sown to 1.
    Growing(f32),
    Ripe,
    /// Cut, with only the stalks left.
    Stubble,
}

#[derive(Clone, Copy, Debug)]
pub struct Crop {
    pub bed: Bed,
    pub growth: Growth,
    /// Whether a villager is on the way to work here.
    claimed: bool,
}

impl Crop {
    fn at(&self) -> IVec3 {
        ivec3(self.bed.cell.x, self.bed.soil + 1, self.bed.cell.y)
    }

    fn voxel(&self) -> Voxel {
        match (self.growth, self.bed.kind) {
            (Growth::Bare, _) => Voxel::Air,
            (Growth::Stubble, _) => Voxel::Stubble,
            (Growth::Growing(g), _) if g < 0.35 => Voxel::Sprout,
            (Growth::Growing(_), CropKind::Wheat) => Voxel::WheatGreen,
            (Growth::Growing(_), CropKind::Greens) => Voxel::GreensYoung,
            (Growth::Growing(_), CropKind::Pumpkin) => Voxel::PumpkinVine,
            (Growth::Ripe, CropKind::Wheat) => Voxel::WheatRipe,
            (Growth::Ripe, CropKind::Greens) => Voxel::Greens,
            (Growth::Ripe, CropKind::Pumpkin) => Voxel::Pumpkin,
        }
    }
}

/// Every bed on the map, in map order.
#[derive(Default)]
pub struct Fields {
    crops: BTreeMap<(i32, i32), Crop>,
    since_look: f32,
}

impl Fields {
    pub fn crops(&self) -> impl Iterator<Item = &Crop> {
        self.crops.values()
    }

    /// Leaves a bed for someone else to work on.
    pub(super) fn release(&mut self, c: IVec2) {
        if let Some(crop) = self.get_mut(c) {
            crop.claimed = false;
        }
    }

    fn get_mut(&mut self, c: IVec2) -> Option<&mut Crop> {
        self.crops.get_mut(&(c.y, c.x))
    }
}

impl Settlement {
    /// Matches the crops to a new blueprint. Plants whose bed is still there carry on growing.
    pub(super) fn relay_fields(&mut self) {
        let mut old = std::mem::take(&mut self.fields.crops);
        for bed in &self.blueprint.beds {
            let key = (bed.cell.y, bed.cell.x);
            let crop = match old.get(&key) {
                Some(crop) if crop.bed == *bed => old.remove(&key),
                _ => None,
            };
            let crop = crop.unwrap_or(Crop {
                bed: *bed,
                growth: Growth::Bare,
                claimed: false,
            });
            self.fields.crops.insert(key, crop);
        }
        for crop in old.values() {
            if self.world.get(crop.at()).is_crop() {
                self.world.set(crop.at(), Voxel::Air);
            }
        }
    }

    /// Burns one plant down to stubble. The bed can be sown again next spring.
    pub(super) fn lose_crop(&mut self, c: IVec2) {
        if let Some(crop) = self.fields.get_mut(c) {
            crop.growth = Growth::Stubble;
            let at = crop.at();
            self.world.set(at, Voxel::Stubble);
        }
    }

    /// The plant on a bed, if one stands there that burns.
    pub(super) fn dry_crop(&self, c: IVec2) -> Option<IVec3> {
        let at = self.fields.crops.get(&(c.y, c.x))?.at();
        let v = self.world.get(at);
        (v.is_crop() && v.tinder() > 0.0).then_some(at)
    }

    pub(super) fn tick_fields(&mut self) {
        self.fields.since_look += STEP;
        if self.fields.since_look < SECONDS_BETWEEN_LOOKS {
            return;
        }
        self.fields.since_look = 0.0;
        let today = self.calendar();
        if today.season == Season::Spring {
            for team in &mut self.teams {
                team.harvested = 0;
            }
        }
        let thaw = today.season == Season::Spring && !today.is_sowing_time();
        for crop in self.fields.crops.values_mut() {
            let lost = match crop.growth {
                Growth::Bare | Growth::Stubble => false,
                // Frost takes what did not ripen in time, and the thaw takes the rest.
                Growth::Growing(_) => today.season == Season::Winter,
                Growth::Ripe => thaw,
            };
            if lost {
                crop.growth = Growth::Bare;
                self.world.set(crop.at(), Voxel::Air);
            } else if let Growth::Growing(g) = crop.growth {
                let c = crop.bed.cell;
                let vigour = 0.9 + 0.2 * hash(c.x, c.y, 41);
                let g = g + SECONDS_BETWEEN_LOOKS * today.crop_growth() * vigour / RIPENS_AFTER;
                crop.growth = if g < 1.0 {
                    Growth::Growing(g)
                } else {
                    Growth::Ripe
                };
                self.world.set(crop.at(), crop.voxel());
            }
        }
    }

    /// Whether a bed has something to be done, and nobody doing it.
    fn needs_work(&self, crop: &Crop) -> bool {
        let soil = ivec3(crop.bed.cell.x, crop.bed.soil, crop.bed.cell.y);
        let above = self.world.get(crop.at());
        let today = self.calendar();
        let wanted = match crop.growth {
            Growth::Bare | Growth::Stubble => today.is_sowing_time(),
            Growth::Growing(_) => false,
            Growth::Ripe => today.is_harvest_time(),
        };
        wanted
            && !crop.claimed
            && self.world.get(soil) == Voxel::Tilled
            && (above.is_air() || above.is_crop())
    }

    /// Claims a handful of neighbouring beds.
    pub(super) fn take_field_work(&mut self, i: usize) -> bool {
        let team = self.villagers[i].team;
        let today = self.calendar();
        // Sowing leaves most people free to build, but at harvest nearly everyone helps.
        let hands = match (today.is_sowing_time(), today.is_harvest_time()) {
            (true, _) => self.workers(team).div_ceil(3),
            (_, true) => (self.workers(team) * 2).div_ceil(3),
            _ => return false,
        };
        let busy = self.people(team).filter(|v| v.is_farming()).count();
        if busy >= hands {
            return false;
        }
        let me = self.villagers[i].cell();
        let ready: Vec<IVec2> = self
            .fields
            .crops()
            .filter(|c| {
                self.plan.owner(c.bed.cell) == Some(team)
                    && self.needs_work(c)
                    && self.can_reach(i, c.bed.cell, 1)
            })
            .map(|c| c.bed.cell)
            .collect();
        let workplaces = self.workplaces(team);
        let roomy = ready.iter().filter(|c| has_room(&workplaces, **c));
        let Some(&first) = roomy.min_by_key(|c| (**c - me).length_squared()) else {
            return false;
        };
        let mut rows: Vec<IVec2> = ready
            .into_iter()
            .filter(|c| (*c - first).abs().max_element() <= 8)
            .collect();
        rows.sort_by_key(|c| (*c - first).length_squared());
        rows.truncate(BEDS_PER_TRIP);
        for c in &rows {
            if let Some(crop) = self.fields.get_mut(*c) {
                crop.claimed = true;
            }
        }
        self.villagers[i].start_field_work(VecDeque::from(rows));
        true
    }

    /// Works on the next bed of a trip.
    pub(super) fn tend(&mut self, i: usize) {
        let Some(&c) = self.villagers[i].rows.front() else {
            let v = &mut self.villagers[i];
            let food = std::mem::take(&mut v.reaped).div_ceil(BEDS_PER_FOOD);
            if food == 0 {
                v.activity = Activity::Idle;
                return;
            }
            v.carry_home(Material::Food, food);
            let yard = self.nearest_yard(i);
            self.send(i, yard, 2);
            return;
        };
        if (c - self.villagers[i].cell()).abs().max_element() > 1 && self.send(i, c, 1) {
            return;
        }
        if self.villagers[i].activity != Activity::Farm {
            return;
        }
        let today = self.calendar();
        let seconds = if today.is_harvest_time() {
            SECONDS_TO_REAP
        } else {
            SECONDS_TO_SOW
        };
        if !self.villagers[i].work_at(c, seconds) {
            return;
        }
        self.villagers[i].rows.pop_front();
        // The field may have been painted over in the meantime.
        let Some(crop) = self.fields.get_mut(c) else {
            return;
        };
        crop.claimed = false;
        match crop.growth {
            Growth::Bare | Growth::Stubble if today.is_sowing_time() => {
                crop.growth = Growth::Growing(0.0);
            }
            Growth::Ripe if today.is_harvest_time() => {
                crop.growth = Growth::Stubble;
                self.villagers[i].reaped += 1;
            }
            _ => return,
        }
        let (at, voxel) = (crop.at(), crop.voxel());
        self.world.set(at, voxel);
    }

    /// People in one town who depend on its stores.
    pub fn mouths(&self, team: TeamId) -> usize {
        self.population(team).saturating_sub(FORAGERS)
    }

    /// Food a town must have stored before anyone new joins it: over a season's worth for everyone
    /// who eats from the stores.
    pub fn food_for_newcomers(&self, team: TeamId) -> u32 {
        match self.mouths(team) as u32 {
            0 => 0,
            n => n + 1,
        }
    }

    /// Hungry towns attract nobody, and their people drag their feet.
    pub fn is_hungry(&self, team: TeamId) -> bool {
        self.mouths(team) > 0 && self.teams[team].stock.food == 0
    }

    pub(super) fn eat(&mut self) {
        for team in 0..self.teams.len() {
            let meals = self.mouths(team) as f32 * STEP / SECONDS_PER_MEAL;
            let team = &mut self.teams[team];
            team.eaten += meals;
            if team.eaten >= 1.0 {
                team.eaten -= 1.0;
                team.stock.food = team.stock.food.saturating_sub(1);
            }
        }
    }
}
