//! Draws the front line on the ground: white, with each town's colour fading out behind it. Finished
//! buildings on the wrong side of it get an outline of their own.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::Town;
use super::brush::sheet;
use crate::sim::plan::stamp;
use crate::sim::world::{CELLS, cell_index, in_map};
use crate::sim::{PLAYER, all_cells};

const BLUE: Color = Color::srgb(0.18, 0.62, 0.95);
const RED: Color = Color::srgb(1.0, 0.36, 0.28);
/// Voxels over which the colour behind the line fades out.
const FADE: f32 = 7.0;
/// Width of the squares around points on the line that are searched for ground to colour.
const BAND: i32 = 25;

#[derive(Component)]
struct Line;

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
        Line,
        MeshMaterial3d(materials.add(paint)),
        Transform::default(),
        NotShadowCaster,
    ));
}

fn draw(
    mut commands: Commands,
    town: Res<Town>,
    mut meshes: ResMut<Assets<Mesh>>,
    line: Single<Entity, With<Line>>,
    mut shown: Local<u64>,
) {
    let front = &town.0.plan.front;
    if *shown == front.revision {
        return;
    }
    *shown = front.revision;
    // Buildings hide the ground they stand on, so the outline goes around them.
    let mut outline = vec![false; CELLS];
    for c in front.cutouts() {
        for q in stamp(c, 3) {
            outline[cell_index(q)] |= front.side(q) != front.side(c);
        }
    }
    // Only a narrow band of a large map is anywhere near the line.
    let mut near = vec![false; CELLS];
    for p in front.line() {
        for c in stamp(*p, BAND) {
            near[cell_index(c)] = true;
        }
    }
    let near = all_cells().filter(|c| near[cell_index(*c)] || outline[cell_index(*c)]);
    let cells = near.filter_map(|c| {
        if outline[cell_index(c)] {
            return Some((c, Color::WHITE, 0.85));
        }
        let far = front.distance(c);
        if far > FADE {
            return None;
        }
        let side = front.pull_side(c);
        let next = [c + IVec2::X, c + IVec2::Y];
        if next
            .iter()
            .any(|n| in_map(*n) && front.pull_side(*n) != side)
        {
            return Some((c, Color::WHITE, 0.85));
        }
        let colour = if side == Some(PLAYER) { BLUE } else { RED };
        Some((c, colour, 0.45 * (1.0 - far / FADE)))
    });
    match sheet(&town.0.world, cells) {
        Some(mesh) => commands.entity(*line).insert(Mesh3d(meshes.add(mesh))),
        None => commands.entity(*line).remove::<Mesh3d>(),
    };
}
