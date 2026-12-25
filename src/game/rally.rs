//! Draws the red paint where the player's soldiers line up.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::Town;
use super::brush::colour;
use super::mesher::MeshParts;
use crate::sim::PLAYER;
use crate::sim::plan::{Tool, stamp};

#[derive(Component)]
struct Paint;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup).add_systems(Update, draw);
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    let paint = StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        ..default()
    };
    commands.spawn((
        Paint,
        MeshMaterial3d(materials.add(paint)),
        Transform::default(),
        NotShadowCaster,
    ));
}

/// Solid red on every painted cell, with a glow around it that shows past whoever stands there. It
/// lies on whatever people walk on, so also on top of walls.
fn draw(
    mut commands: Commands,
    town: Res<Town>,
    mut meshes: ResMut<Assets<Mesh>>,
    paint: Single<Entity, With<Paint>>,
    mut shown: Local<Vec<(IVec2, u8)>>,
) {
    let world = &town.0.world;
    let spots = town.0.teams[PLAYER].rally.iter();
    let spots: Vec<(IVec2, u8)> = spots.map(|s| (s.at, world.walk(s.at).floor)).collect();
    if *shown == spots {
        return;
    }
    let mut out = MeshParts::default();
    let mut lay = |c: IVec2, floor: u8, lift: f32, alpha: f32| {
        let ink = colour(Tool::Rally).with_alpha(alpha).to_linear();
        let corner = vec3(c.x as f32, floor as f32 + lift, c.y as f32);
        out.quad(corner, Vec3::Z, Vec3::X, [ink.to_f32_array(); 4]);
    };
    let mut glow: Vec<(IVec2, u8)> = Vec::new();
    for &(at, floor) in &spots {
        lay(at, floor, 1.20, 1.0);
        for c in stamp(at, 3) {
            let there = world.walk(c).floor;
            let level = there.abs_diff(floor) <= 2;
            if level && !spots.contains(&(c, there)) && !glow.contains(&(c, there)) {
                glow.push((c, there));
            }
        }
    }
    for (c, floor) in glow {
        lay(c, floor, 1.16, 0.85);
    }
    if out.is_empty() {
        commands.entity(*paint).remove::<Mesh3d>();
    } else {
        commands
            .entity(*paint)
            .insert(Mesh3d(meshes.add(out.build())));
    }
    *shown = spots;
}
