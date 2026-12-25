//! Shows the time of year: grass and leaves change colour, leaves fall, snow settles, and the
//! light shifts.

use bevy::prelude::*;

use super::Town;
use super::mesher::Layer;
use super::terrain::{ChunkLayer, LayerMaterials};
use crate::sim::season::{Calendar, Season, ramp};

/// What the landscape looks like right now.
#[derive(Resource, Clone, Copy, PartialEq)]
pub struct Look {
    /// Multiplies the grass colour.
    grass: Vec3,
    /// Multiplies the leaf colour.
    leaves: Vec3,
    foliage: f32,
    snow: f32,
    sky: Vec3,
    sun: Vec3,
    brightness: f32,
}

impl Look {
    fn at(today: &Calendar) -> Self {
        // One entry for the middle of each season, blended in between.
        let count = today.season as usize as f32 + today.through + 3.5;
        let (from, to) = (count as usize % 4, (count as usize + 1) % 4);
        let mix = |table: [[f32; 3]; 4]| {
            Vec3::from(table[from]).lerp(Vec3::from(table[to]), count.fract())
        };
        let t = today.through;
        let (fresh, summer, golden) = (
            vec3(1.35, 1.2, 0.9),
            vec3(1.0, 1.0, 1.0),
            vec3(7.0, 0.85, 0.5),
        );
        Self {
            grass: mix([
                [1.0, 1.06, 1.0],
                [1.12, 1.0, 0.85],
                [1.75, 0.88, 0.85],
                [1.55, 0.78, 1.3],
            ]),
            leaves: match today.season {
                Season::Spring => fresh.lerp(summer, t),
                Season::Summer => summer.lerp(golden, 0.1 * ramp(t, 0.6, 1.0)),
                _ => summer.lerp(golden, 0.1 + 0.9 * ramp(t, 0.0, 0.4)),
            },
            foliage: today.foliage(),
            snow: today.snow(),
            sky: mix([
                [0.70, 0.83, 0.91],
                [0.66, 0.83, 0.95],
                [0.83, 0.80, 0.78],
                [0.79, 0.84, 0.89],
            ]),
            sun: mix([
                [1.0, 0.95, 0.85],
                [1.0, 0.96, 0.86],
                [1.0, 0.86, 0.68],
                [0.92, 0.94, 1.0],
            ]),
            brightness: mix([[8800.0; 3], [9400.0; 3], [8200.0; 3], [6200.0; 3]]).x,
        }
    }

    pub fn visibility(&self, layer: Layer) -> Visibility {
        let shown = match layer {
            Layer::Plain | Layer::Grass => true,
            Layer::Leaves => self.foliage > 0.0,
            Layer::Snow => self.snow > 0.0,
        };
        if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    }
}

pub fn plugin(app: &mut App) {
    let look = Look::at(&app.world().resource::<Town>().0.calendar());
    app.insert_resource(look).add_systems(Update, turn);
}

/// Opacity that shows this share of a layer whose own opacity runs from 0.5 to 1 and whose
/// material cuts off at 0.5.
fn share(amount: f32) -> f32 {
    0.49 + 0.51 * amount
}

fn turn(
    town: Res<Town>,
    layers: Res<LayerMaterials>,
    mut look: ResMut<Look>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut chunks: Query<(&ChunkLayer, &mut Visibility)>,
    mut sun: Single<&mut DirectionalLight>,
    mut sky: ResMut<ClearColor>,
    mut started: Local<bool>,
) {
    let now = Look::at(&town.0.calendar());
    if *look == now && *started {
        return;
    }
    *started = true;
    *look = now;
    let mut tint = |layer: Layer, c: Vec3, alpha: f32| {
        if let Some(mut m) = materials.get_mut(&layers.0[layer as usize]) {
            m.base_color = LinearRgba::new(c.x, c.y, c.z, alpha).into();
        }
    };
    tint(Layer::Grass, now.grass, 1.0);
    tint(Layer::Leaves, now.leaves, share(now.foliage));
    tint(Layer::Snow, Vec3::ONE, share(now.snow));
    for (layer, mut visibility) in &mut chunks {
        visibility.set_if_neq(now.visibility(layer.0));
    }
    sun.color = Color::srgb(now.sun.x, now.sun.y, now.sun.z);
    sun.illuminance = now.brightness;
    sky.0 = Color::srgb(now.sky.x, now.sky.y, now.sky.z);
}
