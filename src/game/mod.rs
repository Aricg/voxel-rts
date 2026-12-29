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

use crate::online::Session;
use crate::sim::{Order, PLAYER, STEP, Settlement, TeamId};
use ending::NewGame;
use options::Options;

/// The running game.
#[derive(Resource)]
pub struct Town(pub Settlement);

/// The town that the person at this keyboard leads.
#[derive(Resource)]
pub struct Me(pub TeamId);

impl Me {
    pub fn rival(&self) -> TeamId {
        1 - self.0
    }
}

/// What the player has told the town to do since the last frame. Nothing else in here changes the
/// town, because in a multiplayer game the server has to pass it on to both players first.
#[derive(Resource, Default)]
pub struct Orders(pub Vec<Order>);

/// The connection to the other player in a multiplayer game.
#[derive(Resource)]
pub struct Online(pub Option<Session>);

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
    let (town, me, online) = match options.join() {
        None => (options.start(), PLAYER, None),
        Some(Ok((session, seed))) => (Settlement::versus(seed), session.seat, Some(session)),
        Some(Err(message)) => {
            eprintln!("{message}");
            return AppExit::from_code(1);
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
        // Bevy slows down when another window has the focus, which would spoil a measurement and hold up
        // the other player.
        .insert_resource(if options.bench.is_some() || online.is_some() {
            WinitSettings::continuous()
        } else {
            WinitSettings::game()
        })
        .insert_resource(ClearColor(sky))
        .insert_resource(Town(town))
        .insert_resource(Me(me))
        .insert_resource(Online(online))
        .init_resource::<Orders>()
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

#[expect(clippy::too_many_arguments, reason = "everything meets here")]
fn advance(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut me: ResMut<Me>,
    mut orders: ResMut<Orders>,
    mut online: ResMut<Online>,
    mut clock: ResMut<Clock>,
    mut town: ResMut<Town>,
    mut effort: ResMut<Effort>,
) {
    let start = Instant::now();
    let orders = orders.0.drain(..);
    if let Some(session) = &mut online.0 {
        orders.for_each(|order| session.order(order));
        if let Some(seed) = session.receive() {
            town.0 = Settlement::versus(seed);
            clock.owed = 0.0;
            commands.trigger(NewGame);
        }
        me.0 = session.seat;
        clock.speed = session.state.speed.into();
        clock.paused = session.state.paused || session.state.waiting;
        effort.steps += session.play(&mut town.0, time.delta_secs(), &mut clock.owed);
        effort.seconds += start.elapsed().as_secs_f32();
        return;
    }
    orders.for_each(|order| town.0.obey(me.0, order));
    if clock.paused {
        // What is painted during a pause shows at once, even though nobody builds it yet.
        town.0.catch_up(time.delta_secs());
        return;
    }
    // After a long hitch, drop time instead of trying to catch up all at once.
    clock.owed += time.delta_secs().min(0.1) * clock.speed as f32;
    while clock.owed >= STEP {
        clock.owed -= STEP;
        town.0.tick();
        effort.steps += 1;
    }
    effort.seconds += start.elapsed().as_secs_f32();
}
