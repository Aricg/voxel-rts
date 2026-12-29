//! An angled camera that circles a point on the ground.

use bevy::camera::RenderTarget;
use bevy::input::gestures::PinchGesture;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::light::CascadeShadowConfig;
use bevy::prelude::*;

use super::ending::NewGame;
use super::options::{Canvas, Options};
use super::terrain::shadow_cascades;
use super::{Me, Town};
use crate::sim::SIZE;

const NEAREST: f32 = 28.0;
const FURTHEST: f32 = 620.0;
/// From this distance on, the camera climbs no steeper, and haze and shadows move out with it.
const OVERVIEW: f32 = 330.0;
/// Where the haze begins and where it hides everything, up to that distance.
const HAZE: (f32, f32) = (300.0, 640.0);

/// Where the player wants to look, and where the camera currently is on its way there.
#[derive(Component, Clone, Copy)]
pub struct Rig {
    goal: Pose,
    now: Pose,
}

#[derive(Clone, Copy)]
struct Pose {
    focus: Vec3,
    /// Radians around the vertical.
    yaw: f32,
    distance: f32,
}

impl Pose {
    fn transform(&self) -> Transform {
        // Look from higher up as the camera pulls back.
        let t = ((self.distance - NEAREST) / (OVERVIEW - NEAREST))
            .clamp(0.0, 1.0)
            .sqrt();
        let pitch = (32.0 + 24.0 * t).to_radians();
        let back = Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-pitch) * Vec3::Z;
        Transform::from_translation(self.focus + back * self.distance)
            .looking_at(self.focus, Vec3::Y)
    }

    fn haze(&self) -> FogFalloff {
        let further = (self.distance - OVERVIEW).max(0.0);
        FogFalloff::Linear {
            start: HAZE.0 + further,
            end: HAZE.1 + further * 1.5,
        }
    }

    fn shadows(&self) -> CascadeShadowConfig {
        shadow_cascades((self.distance / OVERVIEW).max(1.0))
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(go_home)
        .add_systems(Startup, setup)
        .add_systems(Update, steer);
}

/// Heads back to the player's town when a new game begins.
fn go_home(_: On<NewGame>, town: Res<Town>, me: Res<Me>, mut rig: Single<&mut Rig>) {
    let hearth = town.0.teams[me.0].hearth.as_vec2();
    rig.goal.focus = vec3(hearth.x, rig.goal.focus.y, hearth.y);
}

fn setup(
    mut commands: Commands,
    options: Res<Options>,
    town: Res<Town>,
    me: Res<Me>,
    canvas: Option<Res<Canvas>>,
) {
    let focus = options.focus.unwrap_or(town.0.teams[me.0].hearth.as_vec2());
    let (yaw, distance) = options.view.unwrap_or((45.0, 120.0));
    let y = town.0.world.surface(focus.as_ivec2()) as f32;
    let pose = Pose {
        focus: vec3(focus.x, y, focus.y),
        yaw: yaw.to_radians(),
        distance,
    };
    let mut camera = commands.spawn((
        Camera3d::default(),
        // A long lens keeps the toy-town look without losing depth.
        Projection::Perspective(PerspectiveProjection {
            fov: 30f32.to_radians(),
            near: 1.0,
            far: 1600.0,
            ..default()
        }),
        DistanceFog {
            color: Color::srgb(0.70, 0.82, 0.90),
            falloff: pose.haze(),
            ..default()
        },
        pose.transform(),
        Rig {
            goal: pose,
            now: pose,
        },
    ));
    if let Some(canvas) = canvas {
        let target = RenderTarget::Image(canvas.0.clone().into());
        camera.insert((target, bevy::ui::IsDefaultUiCamera));
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "every input device is its own resource"
)]
fn steer(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut pinches: MessageReader<PinchGesture>,
    town: Res<Town>,
    mut rig: Single<(&mut Rig, &mut Transform, &mut DistanceFog)>,
    mut shadows: Single<&mut CascadeShadowConfig>,
) {
    let (rig, transform, fog) = &mut *rig;
    let dt = time.delta_secs();
    let axis = |plus: [KeyCode; 2], minus: [KeyCode; 2]| {
        keys.any_pressed(plus) as i32 as f32 - keys.any_pressed(minus) as i32 as f32
    };

    let turn = keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32;
    rig.goal.yaw += turn as f32 * 1.9 * dt;
    if mouse.pressed(MouseButton::Right) || mouse.pressed(MouseButton::Middle) {
        rig.goal.yaw -= motion.delta.x * 0.006;
    }

    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    let pinch: f32 = pinches.read().map(|p| p.0).sum();
    let zoom = (-lines * 0.12 - pinch * 1.2).exp();
    rig.goal.distance = (rig.goal.distance * zoom).clamp(NEAREST, FURTHEST);

    let push = vec3(
        axis(
            [KeyCode::KeyD, KeyCode::ArrowRight],
            [KeyCode::KeyA, KeyCode::ArrowLeft],
        ),
        0.0,
        axis(
            [KeyCode::KeyS, KeyCode::ArrowDown],
            [KeyCode::KeyW, KeyCode::ArrowUp],
        ),
    );
    let pan = Quat::from_rotation_y(rig.goal.yaw) * push.normalize_or_zero();
    let focus = rig.goal.focus + pan * rig.goal.distance * 0.75 * dt;
    let edge = 8.0;
    let x = focus.x.clamp(edge, SIZE.x as f32 - edge);
    let z = focus.z.clamp(edge, SIZE.z as f32 - edge);
    let y = town.0.world.surface(ivec2(x as i32, z as i32)) as f32;
    rig.goal.focus = vec3(x, y, z);

    // Ease towards the goal at the same rate whatever the frame rate.
    let ease = 1.0 - (-9.0 * dt).exp();
    let goal = rig.goal;
    rig.now.focus = rig.now.focus.lerp(goal.focus, ease);
    rig.now.yaw += (goal.yaw - rig.now.yaw) * ease;
    let before = rig.now.distance;
    rig.now.distance += (goal.distance - before) * ease;
    if before.max(rig.now.distance) > OVERVIEW {
        fog.falloff = rig.now.haze();
        **shadows = rig.now.shadows();
    }
    **transform = rig.now.transform();
}
