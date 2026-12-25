//! The toolbar, the town's numbers and the keyboard shortcuts.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{
    Activate, Button, Slider, SliderRange, SliderStep, SliderThumb, SliderValue, TrackClick,
    ValueChange, observe,
};

use super::brush::{Brush, colour};
use super::{Clock, Town};
use crate::sim::farm::FORAGERS;
use crate::sim::plan::Tool;
use crate::sim::{MAX_VILLAGERS, PLAYER, RIVAL, Settlement, Stock, TeamId};

const PANEL: Color = Color::srgba(0.10, 0.12, 0.15, 0.82);
const BUTTON: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
const BUTTON_HOVERED: Color = Color::srgba(1.0, 1.0, 1.0, 0.16);
const TEXT: Color = Color::srgb(0.95, 0.94, 0.90);
const QUIET: Color = Color::srgb(0.70, 0.72, 0.74);
const SHORT: Color = Color::srgb(1.0, 0.70, 0.32);
const DISABLED: Color = Color::srgb(0.54, 0.56, 0.58);

const TOOLS: [(Tool, &str, KeyCode); 7] = [
    (Tool::Path, "1  Path", KeyCode::Digit1),
    (Tool::Home, "2  Homes", KeyCode::Digit2),
    (Tool::Yard, "3  Yard", KeyCode::Digit3),
    (Tool::Farm, "4  Farm", KeyCode::Digit4),
    (Tool::Wall, "5  Walls", KeyCode::Digit5),
    (Tool::Fire, "6  Fire", KeyCode::Digit6),
    (Tool::Erase, "7  Erase", KeyCode::Digit7),
];

#[derive(Component)]
struct ToolButton(Tool);

/// A line of the panel that sets what the town has against what it needs.
#[derive(Component, Clone, Copy)]
enum Supply {
    Villagers,
    Working,
    Wood,
    Stone,
    Food,
}

const SUPPLIES: [(Supply, &str); 5] = [
    (Supply::Villagers, "Villagers"),
    (Supply::Working, "Working"),
    (Supply::Wood, "Wood"),
    (Supply::Stone, "Stone"),
    (Supply::Food, "Food"),
];

/// Which part of a supply line a text is.
#[derive(Component)]
enum Column {
    Amount,
    Need,
}

#[derive(Component)]
struct Settings;

/// Size of the job slider and its handle in pixels.
const SLIDER: f32 = 200.0;
const THUMB: f32 = 16.0;
/// The slider moves in steps of this many percent.
const SHARE_STEP: f32 = 5.0;

/// The two ends of the job slider say how many people do each job.
#[derive(Component)]
enum Job {
    Worker,
    Soldier,
}

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup).add_systems(
        Update,
        (
            shortcuts,
            highlight,
            show_supplies,
            show_settings,
            show_jobs,
        ),
    );
}

fn label(text: &str, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(colour),
    )
}

fn panel(node: Node) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(px(14), px(10)),
            border_radius: BorderRadius::all(px(10)),
            ..node
        },
        BackgroundColor(PANEL),
        // Hovering a panel keeps the brush from painting underneath it.
        Hovered::default(),
    )
}

fn setup(mut commands: Commands) {
    commands
        .spawn(panel(Node {
            top: px(14),
            left: px(14),
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
            ..default()
        }))
        .with_children(|p| {
            for (supply, name) in SUPPLIES {
                p.spawn(Node {
                    align_items: AlignItems::Baseline,
                    ..default()
                })
                .with_children(|row| supply_line(row, supply, name));
            }
            p.spawn((Settings, label("", 13.0, QUIET)));
            p.spawn(Node {
                margin: UiRect::top(px(6)),
                column_gap: px(10),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(job_slider);
        });

    commands
        .spawn(panel(Node {
            top: px(14),
            right: px(14),
            ..default()
        }))
        .with_child(label(
            "Drag  paint\nWASD  move\nQ / E or right-drag  turn\nScroll  zoom\n\
             [ / ]  brush size\nSpace  pause\nF  speed\nG  growth on or off\nH  accidental fires on or off",
            13.0,
            QUIET,
        ));

    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: px(18),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .insert(Pickable::IGNORE)
        .with_children(|row| {
            row.spawn((
                Node {
                    padding: UiRect::all(px(8)),
                    column_gap: px(8),
                    border_radius: BorderRadius::all(px(12)),
                    ..default()
                },
                BackgroundColor(PANEL),
                Hovered::default(),
            ))
            .with_children(|bar| {
                for (tool, name, _) in TOOLS {
                    bar.spawn((
                        ToolButton(tool),
                        Button,
                        Hovered::default(),
                        Node {
                            padding: UiRect::axes(px(16), px(10)),
                            border: UiRect::all(px(2)),
                            column_gap: px(10),
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(px(8)),
                            ..default()
                        },
                        BorderColor::all(Color::NONE),
                        BackgroundColor(BUTTON),
                        observe(move |_: On<Activate>, mut brush: ResMut<Brush>| {
                            brush.tool = tool;
                        }),
                    ))
                    .with_children(|b| {
                        b.spawn((
                            Node {
                                width: px(14),
                                height: px(14),
                                border_radius: BorderRadius::all(px(3)),
                                ..default()
                            },
                            BackgroundColor(colour(tool)),
                        ));
                        b.spawn(label(name, 15.0, TEXT));
                    });
                }
            });
        });
}

/// Fixed widths keep the lines aligned while the numbers change.
fn supply_line(row: &mut ChildSpawnerCommands, supply: Supply, name: &str) {
    let wide = |width: f32| Node {
        width: px(width),
        ..default()
    };
    row.spawn((label(name, 15.0, QUIET), wide(100.0)));
    row.spawn((supply, Column::Amount, label("", 17.0, TEXT), wide(50.0)));
    row.spawn((supply, Column::Need, label("", 14.0, QUIET)));
}

/// Workers at one end, soldiers at the other, and a handle to share people out between them.
fn job_slider(row: &mut ChildSpawnerCommands) {
    // A fixed width keeps the slider still while the number beside it changes.
    let left = Node {
        width: px(96),
        ..default()
    };
    row.spawn((Job::Worker, label("", 14.0, TEXT), left));
    row.spawn((
        Slider {
            track_click: TrackClick::Snap,
            ..default()
        },
        SliderRange::new(0.0, 100.0),
        SliderStep(SHARE_STEP),
        SliderValue(0.0),
        Node {
            width: px(SLIDER),
            height: px(THUMB),
            align_items: AlignItems::Center,
            ..default()
        },
        observe(|change: On<ValueChange<f32>>, mut town: ResMut<Town>| {
            let share = (change.value / SHARE_STEP).round() * SHARE_STEP;
            town.0.teams[PLAYER].soldier_share = share as u32;
        }),
    ))
    .with_children(|slider| {
        slider.spawn((
            Node {
                width: percent(100),
                height: px(6),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(BUTTON_HOVERED),
            Pickable::IGNORE,
        ));
        slider.spawn((
            SliderThumb,
            Node {
                position_type: PositionType::Absolute,
                width: px(THUMB),
                height: px(THUMB),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(TEXT),
        ));
    });
    row.spawn((Job::Soldier, label("", 14.0, TEXT)));
}

fn shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mut brush: ResMut<Brush>,
    mut clock: ResMut<Clock>,
    mut town: ResMut<Town>,
) {
    for (tool, _, key) in TOOLS {
        if keys.just_pressed(key) {
            brush.tool = tool;
        }
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        brush.resize(-2);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        brush.resize(2);
    }
    if keys.just_pressed(KeyCode::Space) {
        clock.paused = !clock.paused;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        clock.speed = match clock.speed {
            1 => 2,
            2 => 5,
            _ => 1,
        };
    }
    if keys.just_pressed(KeyCode::KeyG) {
        let team = &mut town.0.teams[PLAYER];
        team.growing = !team.growing;
    }
    if keys.just_pressed(KeyCode::KeyH) {
        town.0.fires.accidents = !town.0.fires.accidents;
    }
}

fn highlight(
    brush: Res<Brush>,
    mut buttons: Query<(
        &ToolButton,
        &Hovered,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    for (button, hovered, mut background, mut border) in &mut buttons {
        let fill = if hovered.get() {
            BUTTON_HOVERED
        } else {
            BUTTON
        };
        background.set_if_neq(BackgroundColor(fill));
        let edge = if brush.tool == button.0 {
            colour(button.0)
        } else {
            Color::NONE
        };
        border.set_if_neq(BorderColor::all(edge));
    }
}

/// Greys the slider out until there are walls to guard, puts the handle where the team's setting is, and counts the people on either side of it.
fn show_jobs(
    mut commands: Commands,
    town: Res<Town>,
    slider: Single<(Entity, &SliderValue, Has<InteractionDisabled>)>,
    thumb: Single<(&mut Node, &mut BackgroundColor), With<SliderThumb>>,
    mut counts: Query<(&Job, &mut Text, &mut TextColor)>,
) {
    let share = town.0.teams[PLAYER].soldier_share;
    let ready = town.0.has_walls(PLAYER);
    let (slider, value, disabled) = *slider;
    if ready && disabled {
        commands.entity(slider).remove::<InteractionDisabled>();
    } else if !ready && !disabled {
        commands.entity(slider).insert(InteractionDisabled);
    }
    let (mut thumb, mut fill) = thumb.into_inner();
    let colour = if ready { TEXT } else { DISABLED };
    fill.set_if_neq(BackgroundColor(colour));
    if value.0 != share as f32 {
        commands.entity(slider).insert(SliderValue(share as f32));
    }
    let left = px(share as f32 / 100.0 * (SLIDER - THUMB));
    if thumb.left != left {
        thumb.left = left;
    }
    let soldiers = town.0.soldiers_wanted(PLAYER);
    for (job, mut text, mut ink) in &mut counts {
        let line = match job {
            Job::Worker => format!("{} workers", town.0.population(PLAYER) - soldiers),
            Job::Soldier if !ready => "soldiers need a finished wall".into(),
            Job::Soldier => format!("{soldiers} soldiers ({share}%)"),
        };
        text.set_if_neq(Text(line));
        ink.set_if_neq(TextColor(colour));
    }
}

/// The rival's people and stores in one line.
fn summary(t: &Settlement, team: TeamId) -> String {
    let hungry = if t.is_hungry(team) { " (hungry)" } else { "" };
    let stock = t.teams[team].stock;
    format!(
        "{} villagers   {} wood   {} stone   {} food{hungry}",
        t.population(team),
        stock.wood,
        stock.stone,
        stock.food,
    )
}

/// What the player's town has of something, what it needs, and whether that is too little.
fn supply_state(t: &Settlement, need: Stock, supply: Supply) -> (usize, String, bool) {
    let stock = t.teams[PLAYER].stock;
    let (have, need, purpose) = match supply {
        Supply::Villagers => {
            let people = t.population(PLAYER);
            let line = match t.beds(PLAYER).saturating_sub(people) {
                0 if people >= MAX_VILLAGERS => "the most a town can have".into(),
                0 => "homes are full".into(),
                n => format!("room for {n} more"),
            };
            return (people, line, false);
        }
        Supply::Working => {
            let idle = t.idle(PLAYER);
            // Idle hands only matter while there is something left to build.
            let stuck = idle > 0 && t.work_left_for(PLAYER) > 0;
            let line = match idle {
                0 => "nobody idle".into(),
                n if stuck => format!("{n} idle with building left to do"),
                n => format!("{n} idle"),
            };
            return (t.workers(PLAYER) - idle, line, stuck);
        }
        Supply::Wood => (stock.wood, need.wood, "to finish building"),
        Supply::Stone => (stock.stone, need.stone, "to finish building"),
        Supply::Food => (stock.food, need.food, "for newcomers to join"),
    };
    let short = need.saturating_sub(have);
    let line = match (supply, need) {
        (Supply::Food, _) if t.is_hungry(PLAYER) => format!("hungry, {need} needed {purpose}"),
        (Supply::Food, 0) => format!("the first {FORAGERS} people find their own"),
        (_, 0) => "none needed for building".into(),
        _ if short > 0 => format!("{need} needed {purpose}, {short} short"),
        _ => format!("{need} needed {purpose}"),
    };
    (have as usize, line, short > 0)
}

fn show_supplies(town: Res<Town>, mut texts: Query<(&Supply, &Column, &mut Text, &mut TextColor)>) {
    let need = town.0.needed(PLAYER);
    let states = SUPPLIES.map(|(supply, _)| supply_state(&town.0, need, supply));
    for (supply, column, mut text, mut ink) in &mut texts {
        let (have, need, short) = &states[*supply as usize];
        let (line, usual) = match column {
            Column::Amount => (have.to_string(), TEXT),
            Column::Need => (need.clone(), QUIET),
        };
        text.set_if_neq(Text(line));
        ink.set_if_neq(TextColor(if *short { SHORT } else { usual }));
    }
}

fn show_settings(
    town: Res<Town>,
    clock: Res<Clock>,
    brush: Res<Brush>,
    mut settings: Single<&mut Text, With<Settings>>,
) {
    let t = &town.0;
    let speed = if clock.paused {
        "Paused".into()
    } else {
        format!("Speed {}x", clock.speed)
    };
    let growth = if t.teams[PLAYER].growing {
        "growth on"
    } else {
        "growth off"
    };
    let work = match t.work_left_for(PLAYER) {
        0 => "nothing left to build".into(),
        n => format!("{n} voxels to build"),
    };
    let today = t.calendar();
    let mut date = format!("{}, year {}", today.season.name(), today.year);
    if brush.tool == Tool::Farm && !today.is_sowing_time() {
        date += ", fields are sown again in spring";
    } else if t.teams[PLAYER].harvested > 0 {
        date += &format!(", {} food harvested", t.teams[PLAYER].harvested);
    }
    let accidents = if t.fires.accidents {
        ""
    } else {
        ", no accidental fires"
    };
    let mut line = format!(
        "{date}\n{speed}, {growth}{accidents}, brush {}, {work}",
        brush.size()
    );
    if t.teams.len() > RIVAL {
        line += &format!("\nRival: {}", summary(t, RIVAL));
        line += &format!("\nYou hold {}% of the land", t.plan.front.share());
    }
    if let Some(report) = t.fire_report() {
        line += &format!("\n{report}");
    }
    if settings.0 != line {
        settings.0 = line;
    }
}
