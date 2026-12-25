//! Paint drawn over the ground. It lies on top of any snow, and shines faintly through whatever
//! stands in front of it, so nothing on the map can hide it.

use bevy::ecs::system::SystemParam;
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

/// What [`spawn`] adds to.
#[derive(SystemParam)]
pub struct Inks<'w> {
    solid: ResMut<'w, Assets<StandardMaterial>>,
    through: ResMut<'w, Assets<ThroughMaterial>>,
    meshes: ResMut<'w, Assets<Mesh>>,
}

/// Spawns an empty sheet of paint. Those with a higher `order` are drawn over the others.
pub fn spawn(commands: &mut Commands, inks: &mut Inks, marker: impl Component, order: f32) {
    let paint = |alpha: f32| StandardMaterial {
        base_color: Color::WHITE.with_alpha(alpha),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        depth_bias: order,
        ..default()
    };
    let blank = inks.meshes.add(blank());
    commands
        .spawn((
            marker,
            Mesh3d(blank.clone()),
            MeshMaterial3d(inks.solid.add(paint(1.0))),
            Transform::default(),
            NotShadowCaster,
        ))
        .with_child((
            Faint,
            Mesh3d(blank),
            MeshMaterial3d(inks.through.add(ThroughMaterial {
                base: paint(THROUGH),
                extension: Through {},
            })),
            Transform::default(),
            NotShadowCaster,
        ));
}

/// Stands in for a mesh while there is nothing to draw. Bevy 0.20 does not draw an entity any more
/// once its mesh was taken away, even if it gets another, so whatever comes and goes keeps this one.
pub fn blank() -> Mesh {
    let mut out = MeshParts::default();
    let speck = 0.001;
    let below = vec3(0.0, -10.0, 0.0);
    out.quad(below, Vec3::Z * speck, Vec3::X * speck, [[0.0; 4]; 4]);
    out.build()
}

/// Changes what an entity draws, which may be nothing.
pub fn show(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    entity: Entity,
    mesh: Option<Mesh>,
) {
    let mesh = meshes.add(mesh.unwrap_or_else(blank));
    commands.entity(entity).insert(Mesh3d(mesh));
}

fn copy_meshes(
    sheets: Query<&Mesh3d, (Changed<Mesh3d>, Without<Faint>)>,
    mut faint: Query<(&ChildOf, &mut Mesh3d), With<Faint>>,
) {
    for (parent, mut mesh) in &mut faint {
        if let Ok(shown) = sheets.get(parent.parent()) {
            mesh.0 = shown.0.clone();
        }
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
        let y = world.surface(c);
        square(&mut out, c, y, Vec2::ZERO, Vec2::ONE, colour, alpha);
    }
    (!out.is_empty()).then(|| out.build())
}

/// The same on top of what is built so far, with a line around every area of one colour. The line is what sets paint apart from
/// ground that happens to look like it.
pub fn outlined(world: &World, cells: &[(IVec2, Color, f32)], line: Color) -> Option<Mesh> {
    let mut out = MeshParts::default();
    let colours: HashMap<IVec2, Color> = cells.iter().map(|(c, colour, _)| (*c, *colour)).collect();
    for &(c, colour, alpha) in cells {
        let y = world.top(c);
        square(&mut out, c, y, Vec2::ZERO, Vec2::ONE, colour, alpha);
        for (side, lo, size) in [
            (IVec2::NEG_X, Vec2::ZERO, vec2(EDGE, 1.0)),
            (IVec2::X, vec2(1.0 - EDGE, 0.0), vec2(EDGE, 1.0)),
            (IVec2::NEG_Y, Vec2::ZERO, vec2(1.0, EDGE)),
            (IVec2::Y, vec2(0.0, 1.0 - EDGE), vec2(1.0, EDGE)),
        ] {
            if colours.get(&(c + side)) != Some(&colour) {
                square(&mut out, c, y, lo, size, line, 0.9);
            }
        }
    }
    (!out.is_empty()).then(|| out.build())
}

fn square(out: &mut MeshParts, c: IVec2, y: i32, lo: Vec2, size: Vec2, colour: Color, alpha: f32) {
    let ink = colour.with_alpha(alpha).to_linear().to_f32_array();
    let corner = vec3(c.x as f32 + lo.x, y as f32 + LIFT, c.y as f32 + lo.y);
    out.quad(corner, Vec3::Z * size.y, Vec3::X * size.x, [ink; 4]);
}
