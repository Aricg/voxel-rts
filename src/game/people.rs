//! Draws the villagers: a body, a head and whatever they are carrying.

use bevy::prelude::*;

use super::ending::NewGame;
use super::mesher::{MeshParts, cube, linear};
use super::{Clock, Town};
use crate::sim::TeamId;
use crate::sim::voxel::Material;

/// Shades of blue for the player's people and red for the rival's.
const TUNICS: [[[u8; 3]; 3]; 2] = [
    [[48, 104, 214], [36, 74, 160], [92, 146, 232]],
    [[212, 44, 40], [156, 30, 34], [232, 92, 72]],
];
const SKIN: [[u8; 3]; 4] = [
    [240, 200, 164],
    [214, 160, 118],
    [160, 108, 76],
    [106, 70, 52],
];
const HAIR: [[u8; 3]; 4] = [[62, 44, 34], [128, 78, 42], [206, 164, 88], [40, 38, 42]];

#[derive(Component)]
struct Person {
    id: u32,
    /// Whether they are drawn as a soldier.
    soldier: bool,
}

#[derive(Component)]
struct Load(u32);

/// Someone who was killed. They topple over, lie there for a moment and sink into the ground.
#[derive(Component)]
struct Fallen {
    seconds: f32,
    stood: Transform,
}

const TOPPLE: f32 = 0.35;
const LIE: f32 = 4.0;
const SINK: f32 = 1.0;

#[derive(Resource)]
struct Loads {
    wood: Handle<StandardMaterial>,
    stone: Handle<StandardMaterial>,
    food: Handle<StandardMaterial>,
    water: Handle<StandardMaterial>,
    shape: Handle<Mesh>,
    skin: Handle<StandardMaterial>,
}

/// The id of the next person who has no figure yet.
#[derive(Resource, Default)]
struct Next(u32);

pub fn plugin(app: &mut App) {
    app.init_resource::<Next>()
        .add_observer(clear)
        .add_systems(Startup, setup)
        .add_systems(Update, (welcome, dress, pose, show_loads, fall).chain());
}

/// Takes everyone from the last game off the map. Ids start again from zero in the next one.
fn clear(
    _: On<NewGame>,
    mut commands: Commands,
    mut next: ResMut<Next>,
    people: Query<Entity, Or<(With<Person>, With<Fallen>)>>,
) {
    next.0 = 0;
    for entity in &people {
        commands.entity(entity).despawn();
    }
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut matte = |rgb: [u8; 3]| {
        materials.add(StandardMaterial {
            base_color: Color::srgb_u8(rgb[0], rgb[1], rgb[2]),
            perceptual_roughness: 0.95,
            reflectance: 0.12,
            ..default()
        })
    };
    commands.insert_resource(Loads {
        wood: matte([176, 118, 62]),
        stone: matte([176, 176, 182]),
        food: matte([232, 196, 100]),
        water: matte([74, 148, 206]),
        skin: matte([255, 255, 255]),
        shape: meshes.add(Cuboid::new(0.55, 0.55, 1.1)),
    });
}

/// Two voxels tall: legs and tunic in the lower one, the head in the upper one. Soldiers add a
/// helmet with a crest, a shield and a spear.
fn figure(team: TeamId, look: u32, soldier: bool) -> Mesh {
    let of = |table: &[[u8; 3]], n: u32| {
        [linear(table[n as usize % table.len()])
            .extend(1.0)
            .to_array(); 4]
    };
    let mut out = MeshParts::default();
    let legs = [linear([74, 60, 50]).extend(1.0).to_array(); 4];
    let mut part = |lo: [f32; 3], size: [f32; 3], colour| {
        cube(&mut out, Vec3::from(lo), Vec3::from(size), colour);
    };
    part([-0.30, 0.0, -0.18], [0.24, 0.40, 0.36], legs);
    part([0.06, 0.0, -0.18], [0.24, 0.40, 0.36], legs);
    part(
        [-0.38, 0.40, -0.26],
        [0.76, 0.78, 0.52],
        of(&TUNICS[team], look),
    );
    part(
        [-0.32, 1.18, -0.32],
        [0.64, 0.58, 0.64],
        of(&SKIN, look / 7),
    );
    if soldier {
        let steel = of(&[[186, 192, 204]], 0);
        let crest = of(&TUNICS[team], 2);
        part([-0.40, 1.50, -0.40], [0.80, 0.46, 0.80], steel);
        part([-0.08, 1.96, -0.40], [0.16, 0.26, 0.80], crest);
        part([-0.54, 0.42, -0.10], [0.14, 0.74, 0.62], crest);
        part(
            [0.44, 0.0, 0.14],
            [0.12, 2.50, 0.12],
            of(&[[116, 78, 46]], 0),
        );
        part([0.40, 2.50, 0.10], [0.20, 0.44, 0.20], steel);
    } else {
        part(
            [-0.36, 1.66, -0.36],
            [0.72, 0.30, 0.72],
            of(&HAIR, look / 31),
        );
    }
    out.build()
}

fn welcome(
    mut commands: Commands,
    town: Res<Town>,
    loads: Res<Loads>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut next: ResMut<Next>,
) {
    let first = next.0;
    for villager in town.0.villagers.iter().filter(|v| v.id >= first) {
        next.0 = villager.id + 1;
        commands.spawn((
            Person {
                id: villager.id,
                soldier: villager.soldier,
            },
            Mesh3d(meshes.add(figure(villager.team, villager.look, villager.soldier))),
            MeshMaterial3d(loads.skin.clone()),
            Transform::default(),
            children![(
                Load(villager.id),
                Mesh3d(loads.shape.clone()),
                MeshMaterial3d(loads.wood.clone()),
                Transform::from_xyz(0.0, 2.15, 0.0)
                    .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
                Visibility::Hidden,
            )],
        ));
    }
}

/// Changes someone's outfit when they become a soldier or go back to work.
fn dress(
    town: Res<Town>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut people: Query<(&mut Person, &mut Mesh3d)>,
) {
    for (mut person, mut mesh) in &mut people {
        let Some(v) = town.0.villager(person.id) else {
            continue;
        };
        if person.soldier != v.soldier {
            person.soldier = v.soldier;
            mesh.0 = meshes.add(figure(v.team, v.look, v.soldier));
        }
    }
}

fn pose(
    time: Res<Time>,
    clock: Res<Clock>,
    town: Res<Town>,
    mut people: Query<(&Person, &mut Transform)>,
) {
    let t = time.elapsed_secs();
    for (person, mut transform) in &mut people {
        let Some(v) = town.0.villager(person.id) else {
            continue;
        };
        let mut p = v.previous.lerp(v.pos, clock.blend());
        let moving = v.pos.distance_squared(v.previous) > 1e-5;
        let beat = t * clock.speed as f32 + person.id as f32 * 0.7;
        let mut lean = 0.0;
        if clock.paused {
            // Hold still.
        } else if v.working {
            lean = (beat * 11.0).sin().max(0.0) * 0.45;
        } else if moving {
            p.y += (beat * 13.0).sin().abs() * 0.22;
        }
        let turn = Quat::from_rotation_y(v.facing.x.atan2(v.facing.y));
        let blend = 1.0 - (-14.0 * time.delta_secs()).exp();
        let facing = transform
            .rotation
            .slerp(turn * Quat::from_rotation_x(lean), blend);
        *transform = Transform::from_translation(p).with_rotation(facing);
    }
}

fn show_loads(
    town: Res<Town>,
    loads: Res<Loads>,
    mut shown: Query<(
        &Load,
        &mut Visibility,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
) {
    for (load, mut visibility, mut material) in &mut shown {
        let Some(v) = town.0.villager(load.0) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let carrying = v.carrying;
        visibility.set_if_neq(if v.bucket || carrying.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let wanted = match carrying {
            _ if v.bucket => &loads.water,
            Some(Material::Stone) => &loads.stone,
            Some(Material::Food) => &loads.food,
            _ => &loads.wood,
        };
        if material.0 != *wanted {
            material.0 = wanted.clone();
        }
    }
}

fn fall(
    mut commands: Commands,
    time: Res<Time>,
    clock: Res<Clock>,
    town: Res<Town>,
    people: Query<(Entity, &Person, &Transform), Without<Fallen>>,
    mut fallen: Query<(Entity, &mut Fallen, &mut Transform)>,
) {
    for (entity, person, stood) in &people {
        if town.0.villager(person.id).is_none() {
            commands.entity(entity).remove::<Person>().insert(Fallen {
                seconds: 0.0,
                stood: *stood,
            });
        }
    }
    if clock.paused {
        return;
    }
    for (entity, mut body, mut transform) in &mut fallen {
        body.seconds += time.delta_secs();
        let tilt = (body.seconds / TOPPLE).min(1.0).powi(2) * std::f32::consts::FRAC_PI_2;
        let sunk = ((body.seconds - LIE) / SINK).max(0.0);
        transform.rotation = body.stood.rotation * Quat::from_rotation_x(-tilt);
        // Lying down, the back is on the ground rather than in it.
        transform.translation = body.stood.translation + Vec3::Y * (0.3 * tilt.sin() - sunk);
        if sunk >= 1.0 {
            commands.entity(entity).despawn();
        }
    }
}
