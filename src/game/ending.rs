//! The message when one of the towns has nobody left, and starting over.

use std::time::{SystemTime, UNIX_EPOCH};

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button, observe};

use super::hud::{BUTTON, BUTTON_HOVERED, PANEL, QUIET, TEXT, label};
use super::{Clock, Me, Online, Town};
use crate::sim::{Ending, Settlement};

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
        .add_observer(tidy_up)
        .add_systems(Update, (announce, highlight));
}

fn announce(
    mut commands: Commands,
    town: Res<Town>,
    me: Res<Me>,
    online: Res<Online>,
    mut clock: ResMut<Clock>,
    mut announced: ResMut<Announced>,
) {
    let Some(ending) = town.0.ending.filter(|_| !announced.0) else {
        return;
    };
    announced.0 = true;
    if online.0.is_none() {
        clock.paused = true;
    }
    show(&mut commands, &town.0, &me, ending);
}

fn show(commands: &mut Commands, town: &Settlement, me: &Me, ending: Ending) {
    let won = ending.winner == me.0;
    let (title, colour, close) = if won {
        ("You won", Color::srgb(0.48, 0.70, 1.0), "Keep playing")
    } else {
        ("You lost", Color::srgb(1.0, 0.36, 0.32), "Look around")
    };
    let facts = format!(
        "{:.0} minutes\nKilled: {} of yours, {} of theirs",
        ending.at / 60.0,
        town.teams[me.0].lost,
        town.teams[me.rival()].lost,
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

/// Forgets how the last game ended.
fn tidy_up(
    _: On<NewGame>,
    mut commands: Commands,
    mut announced: ResMut<Announced>,
    cards: Query<Entity, With<Card>>,
) {
    announced.0 = false;
    for card in &cards {
        commands.entity(card).despawn();
    }
}

/// Begins again on a new map, once the server says so in a multiplayer game. Settings stay as they are, apart from the share of soldiers and
/// whether the town grows by itself.
fn start_over(
    _: On<Activate>,
    mut commands: Commands,
    me: Res<Me>,
    online: Res<Online>,
    mut town: ResMut<Town>,
    mut clock: ResMut<Clock>,
) {
    if let Some(session) = &online.0 {
        session.new_game();
        return;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let mut next = Settlement::with_rival(now.map_or(7, |d| d.as_millis() as u64));
    let old = &town.0;
    next.attacks = old.attacks;
    next.villager_cap = old.villager_cap;
    next.fires.accidents = old.fires.accidents;
    next.teams[me.0].aggression = old.teams[me.0].aggression;
    town.0 = next;
    *clock = Clock {
        speed: 1,
        paused: false,
        owed: 0.0,
    };
    commands.trigger(NewGame);
}
