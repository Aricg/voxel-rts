//! The paint brush: what is under the cursor, the preview, and the strokes themselves.

use bevy::light::NotShadowCaster;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use super::Town;
use super::mesher::MeshParts;
use crate::sim::PLAYER;
use crate::sim::plan::{Cell, Tool, stamp, stroke};
use crate::sim::world::{World, in_map};

#[derive(Resource)]
pub struct Brush {
    pub tool: Tool,
    sizes: [i32; 8],
    /// Cell under the cursor, if it is over the ground.
    at: Option<IVec2>,
    last: Option<IVec2>,
    /// Whether this stroke began by erasing red paint, and so leaves buildings alone.
    only_rally: bool,
}

impl Brush {
    pub fn size(&self) -> i32 {
        self.sizes[self.tool as usize]
    }

    pub fn resize(&mut self, by: i32) {
        let least = match self.tool {
            Tool::Home | Tool::Yard => 5,
            _ => 1,
        };
        let size = &mut self.sizes[self.tool as usize];
        *size = (*size + by).clamp(least, 21);
    }
}

#[derive(Component)]
struct Preview;

#[derive(Component)]
struct Ghost;

pub fn plugin(app: &mut App) {
    app.insert_resource(Brush {
        tool: Tool::Home,
        sizes: [3, 9, 11, 13, 3, 3, 5, 1],
        at: None,
        last: None,
        only_rally: false,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, (aim, paint, show_preview, show_unfinished).chain());
}

fn setup(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    let glow = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        ..default()
    });
    commands.spawn((
        Preview,
        MeshMaterial3d(glow.clone()),
        Transform::default(),
        NotShadowCaster,
    ));
    commands.spawn((
        Ghost,
        MeshMaterial3d(glow),
        Transform::default(),
        NotShadowCaster,
    ));
}

pub fn colour(tool: Tool) -> Color {
    match tool {
        Tool::Path => Color::srgb(0.96, 0.87, 0.62),
        Tool::Home => Color::srgb(0.95, 0.50, 0.36),
        Tool::Yard => Color::srgb(0.42, 0.72, 0.95),
        Tool::Farm => Color::srgb(0.62, 0.80, 0.30),
        Tool::Wall => Color::srgb(0.74, 0.72, 0.78),
        Tool::Fire => Color::srgb(1.0, 0.58, 0.12),
        Tool::Erase => Color::srgb(0.98, 0.72, 0.80),
        Tool::Rally => Color::srgb(1.0, 0.03, 0.03),
    }
}

/// Steps along a ray until it dips under the natural ground. Trees and roofs are ignored, so a
/// stroke does not jump around as it passes behind them.
fn pick(world: &World, ray: Ray3d) -> Option<IVec2> {
    let mut previous = 0.0;
    let under = |t: f32| {
        let p = ray.get_point(t);
        let c = ivec2(p.x.floor() as i32, p.z.floor() as i32);
        (in_map(c) && p.y <= world.surface(c) as f32 + 1.0).then_some(c)
    };
    for i in 1..2400 {
        let t = i as f32 * 0.5;
        if under(t).is_some() {
            let (mut lo, mut hi) = (previous, t);
            for _ in 0..6 {
                let mid = (lo + hi) * 0.5;
                if under(mid).is_some() {
                    hi = mid
                } else {
                    lo = mid
                }
            }
            return under(hi);
        }
        previous = t;
    }
    None
}

fn aim(
    window: Single<&Window>,
    camera: Single<(&Camera, &GlobalTransform)>,
    hovered: Query<&Hovered>,
    town: Res<Town>,
    mut brush: ResMut<Brush>,
) {
    let (camera, transform) = *camera;
    let over_ui = hovered.iter().any(|h| h.get());
    brush.at = window
        .cursor_position()
        .filter(|_| !over_ui)
        .and_then(|p| camera.viewport_to_world(transform, p).ok())
        .and_then(|ray| pick(&town.0.world, ray))
        .map(|c| match brush.tool {
            // Buildings settle on every other voxel, which keeps their walls straighter.
            Tool::Home | Tool::Yard => c / 2 * 2,
            _ => c,
        });
}

fn paint(mouse: Res<ButtonInput<MouseButton>>, mut brush: ResMut<Brush>, mut town: ResMut<Town>) {
    if mouse.just_pressed(MouseButton::Left) {
        brush.last = brush.at;
        brush.only_rally = brush.tool == Tool::Erase
            && brush.at.is_some_and(|c| {
                let mut under = stamp(c, brush.size()).into_iter();
                under.any(|q| town.0.is_rally(PLAYER, q))
            });
    } else if !mouse.pressed(MouseButton::Left) {
        brush.last = None;
    }
    // A press that began on a button never turns into a stroke.
    let (Some(from), Some(to)) = (brush.last, brush.at) else {
        return;
    };
    if from == to && !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    for c in stroke(from, to) {
        if brush.only_rally {
            town.0.erase_rally(PLAYER, c, brush.size());
        } else {
            town.0.paint(PLAYER, brush.tool, c, brush.size());
        }
    }
    brush.last = Some(to);
}

/// A sheet of tinted squares lying just above the ground.
pub fn sheet(world: &World, cells: impl Iterator<Item = (IVec2, Color, f32)>) -> Option<Mesh> {
    let mut out = MeshParts::default();
    for (c, colour, alpha) in cells {
        let y = world.surface(c) as f32 + 1.06;
        let c4 = colour.with_alpha(alpha).to_linear().to_f32_array();
        out.quad(vec3(c.x as f32, y, c.y as f32), Vec3::Z, Vec3::X, [c4; 4]);
    }
    (!out.is_empty()).then(|| out.build())
}

fn show_preview(
    mut commands: Commands,
    brush: Res<Brush>,
    town: Res<Town>,
    mut meshes: ResMut<Assets<Mesh>>,
    preview: Single<Entity, With<Preview>>,
    mut shown: Local<Option<(IVec2, Tool, i32, bool)>>,
) {
    // The rally brush runs dry once there is a cell for every soldier.
    let dry = brush.tool == Tool::Rally && town.0.rally_room(PLAYER) == 0;
    let wanted = brush.at.map(|c| (c, brush.tool, brush.size(), dry));
    if *shown == wanted {
        return;
    }
    *shown = wanted;
    let mesh = wanted.and_then(|(c, tool, size, dry)| {
        let cells = stamp(c, size).into_iter().map(|q| {
            // Ground too close to the other team's cannot be painted.
            let takes = match tool {
                Tool::Rally => !dry && town.0.can_rally(PLAYER, q),
                _ => town.0.plan.takes_brush(PLAYER, tool, q),
            };
            if takes {
                (q, colour(tool), 0.55)
            } else {
                (q, Color::BLACK, 0.35)
            }
        });
        sheet(&town.0.world, cells)
    });
    match mesh {
        Some(mesh) => commands.entity(*preview).insert(Mesh3d(meshes.add(mesh))),
        None => commands.entity(*preview).remove::<Mesh3d>(),
    };
}

/// Tints ground the player painted that villagers have not finished yet.
fn show_unfinished(
    mut commands: Commands,
    town: Res<Town>,
    mut meshes: ResMut<Assets<Mesh>>,
    ghost: Single<Entity, With<Ghost>>,
    mut shown: Local<u64>,
) {
    if *shown == town.0.revision {
        return;
    }
    *shown = town.0.revision;
    let cells = town.0.unfinished_cells(PLAYER).into_iter().filter_map(|c| {
        let tool = match town.0.plan.get(c) {
            Cell::Path => Tool::Path,
            Cell::Home => Tool::Home,
            Cell::Yard => Tool::Yard,
            Cell::Farm => Tool::Farm,
            Cell::Wall | Cell::Gate => Tool::Wall,
            Cell::Empty => return None,
        };
        Some((c, colour(tool), 0.42))
    });
    match sheet(&town.0.world, cells) {
        Some(mesh) => commands.entity(*ghost).insert(Mesh3d(meshes.add(mesh))),
        None => commands.entity(*ghost).remove::<Mesh3d>(),
    };
}
