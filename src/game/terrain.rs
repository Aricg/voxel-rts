//! Keeps chunk meshes in step with the voxel world, and lights the scene.

use bevy::light::{CascadeShadowConfig, CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::Town;
use super::mesher::{Layer, mesh_chunk};
use super::seasons::Look;
use crate::sim::world::CHUNK;

#[derive(Resource, Default)]
struct Chunks {
    entities: HashMap<(IVec3, Layer), Entity>,
}

/// The material of each layer.
#[derive(Resource)]
pub struct LayerMaterials(pub [Handle<StandardMaterial>; 4]);

/// Which layer of a chunk an entity draws.
#[derive(Component)]
pub struct ChunkLayer(pub Layer);

pub fn plugin(app: &mut App) {
    app.init_resource::<Chunks>()
        .insert_resource(DirectionalLightShadowMap { size: 4096 })
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.80, 0.88, 1.0),
            brightness: 950.0,
            ..default()
        })
        .add_systems(Startup, setup)
        .add_systems(Update, refresh_chunks);
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(LayerMaterials(Layer::ALL.map(|layer| {
        let matte = StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.95,
            reflectance: 0.12,
            ..default()
        };
        materials.add(match layer {
            Layer::Plain | Layer::Grass => matte,
            Layer::Snow => StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.5),
                ..matte
            },
            // While leaves are falling, the inside of the far ones shows through the gaps.
            Layer::Leaves => StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.5),
                cull_mode: None,
                double_sided: true,
                ..matte
            },
        })
    })));
    // A warm late-morning sun, low enough for walls and trees to throw long shadows.
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(1.0, 0.95, 0.85),
            illuminance: 8_800.0,
            shadow_maps_enabled: true,
            ..default()
        },
        shadow_cascades(1.0),
        Transform::from_xyz(-0.7, 1.0, 0.45).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// How far shadows reach. The camera stretches this when it pulls far back.
pub fn shadow_cascades(stretch: f32) -> CascadeShadowConfig {
    CascadeShadowConfigBuilder {
        num_cascades: 3,
        first_cascade_far_bound: 90.0 * stretch,
        maximum_distance: 420.0 * stretch,
        ..default()
    }
    .build()
}

fn refresh_chunks(
    mut commands: Commands,
    mut town: ResMut<Town>,
    mut chunks: ResMut<Chunks>,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: Res<LayerMaterials>,
    look: Res<Look>,
) {
    for c in town.0.world.take_dirty() {
        for (layer, parts) in Layer::ALL.into_iter().zip(mesh_chunk(&town.0.world, c)) {
            let key = (c, layer);
            if parts.is_empty() {
                if let Some(e) = chunks.entities.remove(&key) {
                    commands.entity(e).despawn();
                }
                continue;
            }
            let mesh = Mesh3d(meshes.add(parts.build()));
            match chunks.entities.get(&key) {
                Some(e) => {
                    commands.entity(*e).insert(mesh);
                }
                None => {
                    let entity = commands
                        .spawn((
                            ChunkLayer(layer),
                            mesh,
                            MeshMaterial3d(materials.0[layer as usize].clone()),
                            Transform::from_translation((c * CHUNK).as_vec3()),
                            look.visibility(layer),
                        ))
                        .id();
                    chunks.entities.insert(key, entity);
                }
            }
        }
    }
}
