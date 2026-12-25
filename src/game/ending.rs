//! The message when one of the towns has nobody left, and starting over.

use std::time::{SystemTime, UNIX_EPOCH};

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button, observe};

use super::hud::{BUTTON, BUTTON_HOVERED, PANEL, QUIET, TEXT, label};
use super::{Clock, Town};
use crate::sim::{Ending, PLAYER, RIVAL, Settlement};

/// Sent once a new game has taken the place of the old one.
#[derive(Event)]
pub struct NewGame;

/// The message itself, while it is open.
#[derive(Component)]
pub struct Card;

#[derive(Component)]
struct Choice;

/// Whether the message has been shown in this game.
#[derive(Resource, Default)]
struct Announced(bool);

pub fn plugin(app: &mut App) {
    app.init_resource::<Announced>()
        .add_systems(Update, (announce, highlight));
}

fn announce(
    mut commands: Commands,
    town: Res<Town>,
    mut clock: ResMut<Clock>,
    mut announced: ResMut<Announced>,
) {
    let Some(ending) = town.0.ending.filter(|_| !announced.0) else {
        return;
    };
    announced.0 = true;
    clock.paused = true;
    show(&mut commands, &town.0, ending);
}

fn show(commands: &mut Commands, town: &Settlement, ending: Ending) {
    let won = ending.winner == PLAYER;
    let (title, colour, close) = if won {
        ("You won", Color::srgb(0.48, 0.70, 1.0), "Keep playing")
    } else {
        ("You lost", Color::srgb(1.0, 0.36, 0.32), "Look around")
    };
    let facts = format!(
        "{:.0} minutes\nKilled: {} of yours, {} of theirs",
        ending.at / 60.0,
        town.teams[PLAYER].lost,
        town.teams[RIVAL].lost,
    );
    commands
        .spawn((
            Card,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|screen| {
            screen
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(14),
                        padding: UiRect::axes(px(36), px(26)),
                        border_radius: BorderRadius::all(px(14)),
                        ..default()
                    },
                    BackgroundColor(PANEL),
                    // Keeps the brush from painting underneath.
                    Hovered::default(),
                ))
                .with_children(|card| {
                    card.spawn(label(title, 38.0, colour));
                    card.spawn((
                        label(&facts, 16.0, QUIET),
                        TextLayout::justify(Justify::Center),
                    ));
                    card.spawn(Node {
                        column_gap: px(10),
                        ..default()
                    })
                    .with_children(|row| {
                        row.spawn((choice(), observe(start_over)))
                            .with_child(label("New game", 15.0, TEXT));
                        row.spawn((choice(), observe(dismiss)))
                            .with_child(label(close, 15.0, TEXT));
                    });
                });
        });
}

fn choice() -> impl Bundle {
    (
        Choice,
        Button,
        Hovered::default(),
        Node {
            padding: UiRect::axes(px(18), px(10)),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        BackgroundColor(BUTTON),
    )
}

fn highlight(mut choices: Query<(&Hovered, &mut BackgroundColor), With<Choice>>) {
    for (hovered, mut background) in &mut choices {
        let fill = if hovered.get() {
            BUTTON_HOVERED
        } else {
            BUTTON
        };
        background.set_if_neq(BackgroundColor(fill));
    }
}

fn dismiss(
    _: On<Activate>,
    mut commands: Commands,
    mut clock: ResMut<Clock>,
    card: Single<Entity, With<Card>>,
) {
    commands.entity(*card).despawn();
    clock.paused = false;
}

/// Begins again on a new map. Settings stay as they are, apart from the share of soldiers.
fn start_over(
    _: On<Activate>,
    mut commands: Commands,
    mut town: ResMut<Town>,
    mut clock: ResMut<Clock>,
    mut announced: ResMut<Announced>,
    card: Single<Entity, With<Card>>,
) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let mut next = Settlement::with_rival(now.map_or(7, |d| d.as_millis() as u64));
    let old = &town.0;
    next.attacks = old.attacks;
    next.villager_cap = old.villager_cap;
    next.fires.accidents = old.fires.accidents;
    next.teams[PLAYER].aggression = old.teams[PLAYER].aggression;
    next.teams[PLAYER].growing = old.teams[PLAYER].growing;
    town.0 = next;
    *clock = Clock {
        speed: 1,
        paused: false,
        owed: 0.0,
    };
    announced.0 = false;
    commands.entity(*card).despawn();
    commands.trigger(NewGame);
}
