//! Draws fires: flickering blocks on everything that burns, and smoke that drifts downwind.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::mesher::{MeshParts, cube, linear};
use super::overlay::{blank, show};
use super::{Clock, Town};
use crate::sim::hash;

const FLAMES: [[u8; 3]; 3] = [[232, 72, 24], [255, 142, 36], [255, 214, 92]];
/// Share of flames that give off a puff of smoke.
const SMOKY: f32 = 0.35;
const SECONDS_PER_PUFF: f32 = 4.5;

#[derive(Component)]
struct Flames;

#[derive(Component)]
struct Smoke;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup).add_systems(Update, draw);
}

fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let glow = StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        ..default()
    };
    let haze = StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        ..glow.clone()
    };
    let still = Transform::default();
    let nothing = meshes.add(blank());
    commands.spawn((
        Flames,
        Mesh3d(nothing.clone()),
        MeshMaterial3d(materials.add(glow)),
        still,
        NotShadowCaster,
    ));
    commands.spawn((
        Smoke,
        Mesh3d(nothing),
        MeshMaterial3d(materials.add(haze)),
        still,
        NotShadowCaster,
    ));
}

fn draw(
    mut commands: Commands,
    town: Res<Town>,
    clock: Res<Clock>,
    mut meshes: ResMut<Assets<Mesh>>,
    flames: Single<Entity, With<Flames>>,
    smoke: Single<Entity, With<Smoke>>,
    mut shown: Local<bool>,
) {
    let town = &town.0;
    if town.fires.is_empty() {
        if std::mem::take(&mut *shown) {
            for entity in [*flames, *smoke] {
                show(&mut commands, &mut meshes, entity, None);
            }
        }
        return;
    }
    *shown = true;
    // Game time, so fires hold still while the game is paused.
    let t = town.elapsed + clock.blend() * crate::sim::STEP;
    let wind = town.wind();
    let (mut fire, mut haze) = (MeshParts::default(), MeshParts::default());
    for p in town.fires.flames() {
        let foot = p.as_vec3() + vec3(0.5, 0.0, 0.5);
        let own = hash(p.x + p.y * 31, p.z - p.y * 17, 81);
        // A wide red block low down with narrower, paler ones licking out of it.
        for (i, colour) in FLAMES.into_iter().enumerate() {
            let i = i as f32;
            let beat = (t * (7.0 + own * 4.0) + own * 40.0 + i * 2.1).sin() * 0.5 + 0.5;
            let width = 1.12 - i * 0.3;
            let height = 0.8 + i * 0.45 + beat * 0.7;
            let sway = wind * (0.12 * i * (0.6 + beat));
            let lo = foot + vec3(sway.x - width / 2.0, -0.04, sway.y - width / 2.0);
            let c = [linear(colour).extend(1.0).to_array(); 4];
            cube(&mut fire, lo, vec3(width, height, width), c);
        }
        if hash(p.x - p.y * 13, p.z + p.y * 29, 82) < SMOKY {
            let age = (t / SECONDS_PER_PUFF + own).fract();
            let size = 0.8 + age * 2.2;
            let drift = wind * age * age * 9.0;
            let mid = foot + vec3(drift.x, 1.5 + age * 13.0, drift.y);
            let alpha = 0.6 * (1.0 - age) * (age * 8.0).min(1.0);
            let grey = linear([150, 144, 140]).extend(alpha).to_array();
            cube(&mut haze, mid - size / 2.0, Vec3::splat(size), [grey; 4]);
        }
    }
    for (entity, parts) in [(*flames, fire), (*smoke, haze)] {
        let mesh = (!parts.is_empty()).then(|| parts.build());
        show(&mut commands, &mut meshes, entity, mesh);
    }
}
