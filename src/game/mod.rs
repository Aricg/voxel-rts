//! The Bevy app around the settlement.

mod arrows;
mod brush;
mod camera;
mod ending;
mod flames;
mod front;
mod gates;
mod hud;
pub mod mesher;
mod options;
mod overlay;
mod people;
mod rally;
mod seasons;
mod terrain;

use std::time::Instant;

use bevy::prelude::*;
use bevy::window::PresentMode;
use bevy::winit::WinitSettings;

use crate::sim::{STEP, Settlement};
use options::Options;

/// The running game.
#[derive(Resource)]
pub struct Town(pub Settlement);

/// How fast time passes, and how far the clock is into the next simulation step.
#[derive(Resource)]
pub struct Clock {
    pub speed: u32,
    pub paused: bool,
    owed: f32,
}

impl Clock {
    /// How far between the last two steps the screen should show, from 0 to 1.
    pub fn blend(&self) -> f32 {
        (self.owed / STEP).clamp(0.0, 1.0)
    }
}

/// Real time spent on the simulation since the game started, and the steps taken in it.
#[derive(Resource, Clone, Copy, Default)]
pub struct Effort {
    pub seconds: f32,
    pub steps: u32,
}

pub fn run() -> AppExit {
    let options = match Options::from_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return AppExit::from_code(2);
        }
    };
    let sky = Color::srgb(0.70, 0.82, 0.90);
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Voxel RTS".into(),
                present_mode: if options.no_vsync {
                    PresentMode::AutoNoVsync
                } else {
                    PresentMode::AutoVsync
                },
                ..default()
            }),
            ..default()
        }))
        // Bevy slows down when another window has the focus, which would spoil a measurement.
        .insert_resource(if options.bench.is_some() {
            WinitSettings::continuous()
        } else {
            WinitSettings::game()
        })
        .insert_resource(ClearColor(sky))
        .insert_resource(Town(options.start()))
        .insert_resource(Clock {
            speed: 1,
            paused: false,
            owed: 0.0,
        })
        .init_resource::<Effort>()
        .insert_resource(options)
        .add_plugins((
            camera::plugin,
            terrain::plugin,
            seasons::plugin,
            people::plugin,
            arrows::plugin,
            flames::plugin,
            (overlay::plugin, front::plugin),
            gates::plugin,
            rally::plugin,
            brush::plugin,
            hud::plugin,
            ending::plugin,
            options::plugin,
        ))
        .add_systems(PreUpdate, advance)
        .run()
}

fn advance(
    time: Res<Time>,
    mut clock: ResMut<Clock>,
    mut town: ResMut<Town>,
    mut effort: ResMut<Effort>,
) {
    if clock.paused {
        // What is painted during a pause shows at once, even though nobody builds it yet.
        town.0.catch_up(time.delta_secs());
        return;
    }
    // After a long hitch, drop time instead of trying to catch up all at once.
    clock.owed += time.delta_secs().min(0.1) * clock.speed as f32;
    let start = Instant::now();
    while clock.owed >= STEP {
        clock.owed -= STEP;
        town.0.tick();
        effort.steps += 1;
    }
    effort.seconds += start.elapsed().as_secs_f32();
}
