//! Paint drawn over the ground. It lies on top of any snow, and shines faintly through whatever
//! stands in front of it, so nothing on the map can hide it.

use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};

use super::mesher::{MeshParts, SNOW_HEIGHT};
use crate::sim::plan::Tool;
use crate::sim::world::World;

/// How far paint floats above the voxel it lies on: clear of the deepest snow.
pub const LIFT: f32 = 1.0 + SNOW_HEIGHT + 0.05;
/// How strongly paint shows through what stands in front of it.
const THROUGH: f32 = 0.35;
/// Width of the line around a painted area.
const EDGE: f32 = 0.22;

/// Draws a material whatever is in front of it.
#[derive(Asset, AsBindGroup, TypePath, Clone, Default)]
pub struct Through {}

impl MaterialExtension for Through {
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = &mut descriptor.depth_stencil {
            depth.depth_compare = Some(CompareFunction::Always);
        }
        Ok(())
    }
}

type ThroughMaterial = ExtendedMaterial<StandardMaterial, Through>;

/// The faint copy of a sheet, which takes its mesh from its parent.
#[derive(Component)]
struct Faint;

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<ThroughMaterial>::default())
        .add_systems(
            PostUpdate,
            copy_meshes.before(bevy::camera::visibility::VisibilitySystems::CalculateBounds),
        );
}

/// Spawns an empty sheet of paint. Those with a higher `order` are drawn over the others.
pub fn spawn(
    commands: &mut Commands,
    marker: impl Component,
    order: f32,
    solid: &mut Assets<StandardMaterial>,
    through: &mut Assets<ThroughMaterial>,
) {
    let paint = |alpha: f32| StandardMaterial {
        base_color: Color::WHITE.with_alpha(alpha),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        depth_bias: order,
        ..default()
    };
    commands
        .spawn((
            marker,
            MeshMaterial3d(solid.add(paint(1.0))),
            Transform::default(),
            Visibility::default(),
            NotShadowCaster,
        ))
        .with_child((
            Faint,
            MeshMaterial3d(through.add(ThroughMaterial {
                base: paint(THROUGH),
                extension: Through {},
            })),
            Transform::default(),
            NotShadowCaster,
        ));
}

/// The materials that [`spawn`] adds to.
pub type Throughs<'w> = ResMut<'w, Assets<ThroughMaterial>>;

fn copy_meshes(
    mut commands: Commands,
    faint: Query<(Entity, &ChildOf, Option<&Mesh3d>), With<Faint>>,
    sheets: Query<Option<&Mesh3d>>,
) {
    for (entity, parent, shown) in &faint {
        let wanted = sheets.get(parent.parent()).ok().flatten();
        if shown.map(|m| &m.0) == wanted.map(|m| &m.0) {
            continue;
        }
        match wanted {
            Some(mesh) => commands.entity(entity).insert(mesh.clone()),
            None => commands.entity(entity).remove::<Mesh3d>(),
        };
    }
}

pub fn colour(tool: Tool) -> Color {
    match tool {
        Tool::Path => Color::srgb(1.0, 0.80, 0.25),
        Tool::Home => Color::srgb(0.95, 0.42, 0.28),
        Tool::Yard => Color::srgb(0.25, 0.62, 1.0),
        Tool::Farm => Color::srgb(0.62, 0.90, 0.10),
        Tool::Wall => Color::srgb(0.62, 0.52, 0.92),
        Tool::Fire => Color::srgb(1.0, 0.58, 0.12),
        Tool::Erase => Color::srgb(1.0, 0.50, 0.74),
        Tool::Rally => Color::srgb(1.0, 0.03, 0.03),
    }
}

/// A sheet of tinted squares lying just above the ground.
pub fn sheet(world: &World, cells: impl Iterator<Item = (IVec2, Color, f32)>) -> Option<Mesh> {
    let mut out = MeshParts::default();
    for (c, colour, alpha) in cells {
        square(&mut out, world, c, Vec2::ZERO, Vec2::ONE, colour, alpha);
    }
    (!out.is_empty()).then(|| out.build())
}

/// The same, with a line around every area of one colour. The line is what sets paint apart from
/// ground that happens to look like it.
pub fn outlined(world: &World, cells: &[(IVec2, Color, f32)], line: Color) -> Option<Mesh> {
    let mut out = MeshParts::default();
    let colours: HashMap<IVec2, Color> = cells.iter().map(|(c, colour, _)| (*c, *colour)).collect();
    for &(c, colour, alpha) in cells {
        square(&mut out, world, c, Vec2::ZERO, Vec2::ONE, colour, alpha);
        for (side, lo, size) in [
            (IVec2::NEG_X, Vec2::ZERO, vec2(EDGE, 1.0)),
            (IVec2::X, vec2(1.0 - EDGE, 0.0), vec2(EDGE, 1.0)),
            (IVec2::NEG_Y, Vec2::ZERO, vec2(1.0, EDGE)),
            (IVec2::Y, vec2(0.0, 1.0 - EDGE), vec2(1.0, EDGE)),
        ] {
            if colours.get(&(c + side)) != Some(&colour) {
                square(&mut out, world, c, lo, size, line, 0.9);
            }
        }
    }
    (!out.is_empty()).then(|| out.build())
}

fn square(
    out: &mut MeshParts,
    world: &World,
    c: IVec2,
    lo: Vec2,
    size: Vec2,
    colour: Color,
    alpha: f32,
) {
    let y = world.surface(c) as f32 + LIFT;
    let ink = colour.with_alpha(alpha).to_linear().to_f32_array();
    let corner = vec3(c.x as f32 + lo.x, y, c.y as f32 + lo.y);
    out.quad(corner, Vec3::Z * size.y, Vec3::X * size.x, [ink; 4]);
}
