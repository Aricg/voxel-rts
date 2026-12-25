//! Crops: what is sown where, how it grows, and the villagers' work in the fields.
//!
//! The blueprint only says which cells are beds. What stands on them changes with time, so it is
//! kept here instead, much like the stock piles in the yards.

use std::collections::{BTreeMap, VecDeque};

use bevy::math::{IVec2, IVec3, ivec3};

use super::rng::hash;
use super::season::Season;
use super::villager::Activity;
use super::voxel::Voxel;
use super::{STEP, Settlement};

/// Seconds of good weather from sowing to ripeness, give or take a little for each plant.
const RIPENS_AFTER: f32 = 100.0;
/// Crops change shape together every so often, which spares the renderer.
const SECONDS_BETWEEN_LOOKS: f32 = 2.0;
/// Beds one villager takes on at a time.
const BEDS_PER_TRIP: usize = 10;
const SECONDS_PER_BED: f32 = 0.25;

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

/// Every bed in the settlement, in map order.
#[derive(Default)]
pub struct Fields {
    crops: BTreeMap<(i32, i32), Crop>,
    since_look: f32,
}

impl Fields {
    pub fn crops(&self) -> impl Iterator<Item = &Crop> {
        self.crops.values()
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

    pub(super) fn tick_fields(&mut self) {
        self.fields.since_look += STEP;
        if self.fields.since_look < SECONDS_BETWEEN_LOOKS {
            return;
        }
        self.fields.since_look = 0.0;
        let today = self.calendar();
        let thaw = today.season == Season::Spring && !today.is_sowing_time();
        for crop in self.fields.crops.values_mut() {
            let lost = match crop.growth {
                Growth::Bare => false,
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
        !crop.claimed
            && crop.growth == Growth::Bare
            && self.world.get(soil) == Voxel::Tilled
            && self.world.get(crop.at()).is_air()
    }

    /// Claims a handful of neighbouring beds.
    pub(super) fn take_field_work(&mut self, i: usize) -> bool {
        if !self.calendar().is_sowing_time() {
            return false;
        }
        let me = self.villagers[i].cell();
        let ready: Vec<IVec2> = self
            .fields
            .crops()
            .filter(|c| self.needs_work(c))
            .map(|c| c.bed.cell)
            .collect();
        let Some(&first) = ready.iter().min_by_key(|c| (**c - me).length_squared()) else {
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
        self.villagers[i].start_field_work(VecDeque::from(rows), Activity::Sow);
        true
    }

    /// Works on the next bed of a trip.
    pub(super) fn tend(&mut self, i: usize) {
        let Some(&c) = self.villagers[i].rows.front() else {
            self.villagers[i].activity = Activity::Idle;
            return;
        };
        if (c - self.villagers[i].cell()).abs().max_element() > 1 && self.send(i, c, 1) {
            return;
        }
        if !self.villagers[i].work_at(c, SECONDS_PER_BED) {
            return;
        }
        self.villagers[i].rows.pop_front();
        let sowing = self.calendar().is_sowing_time();
        // The field may have been painted over in the meantime.
        let Some(crop) = self.fields.get_mut(c) else {
            return;
        };
        crop.claimed = false;
        if crop.growth == Growth::Bare && sowing {
            crop.growth = Growth::Growing(0.0);
            let (at, voxel) = (crop.at(), crop.voxel());
            self.world.set(at, voxel);
        }
    }
}
