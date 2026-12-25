//! Draws the doors in town gates.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;

use super::mesher::{MeshParts, cube, linear};
use super::{Clock, Town};
use crate::sim::gate::Gate;
use crate::sim::voxel::{LIVERIES, Voxel};

const THICKNESS: f32 = 0.3;
const PLANK: f32 = 0.5;

/// One of the two doors of a gate.
#[derive(Component)]
struct Door {
    gate: usize,
    side: usize,
}

#[derive(Resource)]
struct Look(Handle<StandardMaterial>);

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup)
        .add_systems(Update, (hang, swing).chain());
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(Look(materials.add(StandardMaterial {
        perceptual_roughness: 0.95,
        reflectance: 0.12,
        ..default()
    })));
}

/// Planks with iron bands and a stripe in the town's colour, running along X from the hinge.
fn door(gate: &Gate) -> Mesh {
    let length = gate.hinges[0].distance(gate.hinges[1]) / 2.0;
    let height = (gate.top - gate.bottom) as f32;
    let flat = |rgb: [u8; 3], light: f32| [(linear(rgb) * light).extend(1.0).to_array(); 4];
    let mut out = MeshParts::default();
    let planks = (length / PLANK).round().max(1.0) as i32;
    let width = length / planks as f32;
    for i in 0..planks {
        let light = if i % 2 == 0 { 1.25 } else { 0.95 };
        let lo = vec3(i as f32 * width, 0.0, -THICKNESS / 2.0);
        let size = vec3(width, height, THICKNESS);
        cube(&mut out, lo, size, flat(Voxel::Bridge.colour(), light));
    }
    let mut band = |y: f32, tall: f32, colour| {
        let deep = THICKNESS + 0.12;
        let lo = vec3(0.0, y, -deep / 2.0);
        cube(&mut out, lo, vec3(length, tall, deep), colour);
    };
    let iron = [58, 58, 64];
    band(0.5, 0.25, flat(iron, 1.0));
    band(height - 0.75, 0.25, flat(iron, 1.0));
    let cloth = LIVERIES[gate.team].cloth.colour();
    band(height / 2.0 - 0.35, 0.7, flat(cloth, 1.0));
    out.build()
}

/// Makes new doors when gates are built or go away.
fn hang(
    mut commands: Commands,
    town: Res<Town>,
    look: Res<Look>,
    mut meshes: ResMut<Assets<Mesh>>,
    doors: Query<Entity, With<Door>>,
    mut shown: Local<Vec<Gate>>,
) {
    let gates = &town.0.gates;
    let same = gates.len() == shown.len() && gates.iter().zip(&*shown).all(|(a, b)| a.is_same(b));
    if same {
        return;
    }
    shown.clone_from(gates);
    for entity in &doors {
        commands.entity(entity).despawn();
    }
    for (i, gate) in gates.iter().enumerate() {
        let mesh = meshes.add(door(gate));
        for side in 0..2 {
            commands.spawn((
                Door { gate: i, side },
                Mesh3d(mesh.clone()),
                MeshMaterial3d(look.0.clone()),
                place(gate, side, gate.open),
            ));
        }
    }
}

fn swing(town: Res<Town>, clock: Res<Clock>, mut doors: Query<(&Door, &mut Transform)>) {
    for (door, mut transform) in &mut doors {
        if let Some(gate) = town.0.gates.get(door.gate) {
            let open = gate.previous.lerp(gate.open, clock.blend());
            transform.set_if_neq(place(gate, door.side, open));
        }
    }
}

fn place(gate: &Gate, side: usize, open: f32) -> Transform {
    let hinge = gate.hinges[side];
    let shut = gate.hinges[1 - side] - hinge;
    // A quarter turn about Y takes X to -Z.
    let quarter = vec2(shut.y, -shut.x);
    let way = quarter.dot(gate.inwards).signum();
    let angle = (-shut.y).atan2(shut.x) + way * FRAC_PI_2 * open;
    Transform::from_xyz(hinge.x, gate.bottom as f32, hinge.y)
        .with_rotation(Quat::from_rotation_y(angle))
}
