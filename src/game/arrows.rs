//! Draws arrows in the air.

use bevy::prelude::*;

use super::{Clock, Town};
use crate::sim::STEP;

#[derive(Component)]
struct Arrow;

/// What every arrow looks like.
#[derive(Resource)]
struct Look(Handle<Mesh>, Handle<StandardMaterial>);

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
    commands.insert_resource(Look(shape, wood));
}

fn draw(
    mut commands: Commands,
    town: Res<Town>,
    clock: Res<Clock>,
    look: Res<Look>,
    mut shown: Query<(Entity, &mut Transform), With<Arrow>>,
) {
    let mut arrows = town.0.arrows(clock.blend() * STEP).map(|(at, heading)| {
        Transform::from_translation(at).with_rotation(Quat::from_rotation_arc(Vec3::Z, heading))
    });
    for (entity, mut transform) in &mut shown {
        match arrows.next() {
            Some(place) => *transform = place,
            None => commands.entity(entity).despawn(),
        }
    }
    for place in arrows {
        commands.spawn((
            Arrow,
            Mesh3d(look.0.clone()),
            MeshMaterial3d(look.1.clone()),
            place,
        ));
    }
}
