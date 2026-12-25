//! Keeps chunk meshes in step with the voxel world, and lights the scene.

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::Town;
use super::mesher::mesh_chunk;
use crate::sim::world::CHUNK;

#[derive(Resource, Default)]
struct Chunks {
    entities: HashMap<IVec3, Entity>,
    material: Handle<StandardMaterial>,
}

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

fn setup(
    mut commands: Commands,
    mut chunks: ResMut<Chunks>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    chunks.material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.95,
        reflectance: 0.12,
        ..default()
    });
    // A warm late-morning sun, low enough for walls and trees to throw long shadows.
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(1.0, 0.95, 0.85),
            illuminance: 8_800.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            first_cascade_far_bound: 90.0,
            maximum_distance: 420.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(-0.7, 1.0, 0.45).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn refresh_chunks(
    mut commands: Commands,
    mut town: ResMut<Town>,
    mut chunks: ResMut<Chunks>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    for c in town.0.world.take_dirty() {
        let parts = mesh_chunk(&town.0.world, c);
        if parts.is_empty() {
            if let Some(e) = chunks.entities.remove(&c) {
                commands.entity(e).despawn();
            }
            continue;
        }
        let mesh = Mesh3d(meshes.add(parts.build()));
        match chunks.entities.get(&c) {
            Some(e) => {
                commands.entity(*e).insert(mesh);
            }
            None => {
                let entity = commands
                    .spawn((
                        mesh,
                        MeshMaterial3d(chunks.material.clone()),
                        Transform::from_translation((c * CHUNK).as_vec3()),
                    ))
                    .id();
                chunks.entities.insert(c, entity);
            }
        }
    }
}
