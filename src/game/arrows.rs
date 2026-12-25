//! Draws arrows in the air.

use bevy::prelude::*;

use super::{Clock, Town};
use crate::sim::STEP;

#[derive(Component)]
struct Arrow;

/// What every arrow looks like.
#[derive(Resource)]
struct Look {
    shape: Handle<Mesh>,
    wood: Handle<StandardMaterial>,
    fire: Handle<StandardMaterial>,
}

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup).add_systems(Update, draw);
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let shape = meshes.add(Cuboid::new(0.16, 0.16, 1.5));
    let wood = materials.add(StandardMaterial {
        base_color: Color::srgb(0.30, 0.19, 0.11),
        perceptual_roughness: 0.95,
        ..default()
    });
    let fire = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.56, 0.14),
        unlit: true,
        ..default()
    });
    commands.insert_resource(Look { shape, wood, fire });
}

fn draw(
    mut commands: Commands,
    town: Res<Town>,
    clock: Res<Clock>,
    look: Res<Look>,
    mut shown: Query<
        (
            Entity,
            &mut Transform,
            &mut MeshMaterial3d<StandardMaterial>,
        ),
        With<Arrow>,
    >,
) {
    let mut arrows = town
        .0
        .arrows(clock.blend() * STEP)
        .map(|(at, heading, burns)| {
            let turn = Quat::from_rotation_arc(Vec3::Z, heading);
            // Burning arrows are thicker, so the flame shows from far away.
            let size = if burns {
                vec3(2.5, 2.5, 1.0)
            } else {
                Vec3::ONE
            };
            let place = Transform::from_translation(at).with_rotation(turn);
            let material = if burns { &look.fire } else { &look.wood };
            (place.with_scale(size), material.clone())
        });
    for (entity, mut transform, mut material) in &mut shown {
        match arrows.next() {
            Some((place, wanted)) => {
                *transform = place;
                if material.0 != wanted {
                    material.0 = wanted;
                }
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (place, material) in arrows {
        commands.spawn((
            Arrow,
            Mesh3d(look.shape.clone()),
            MeshMaterial3d(material),
            place,
        ));
    }
}
