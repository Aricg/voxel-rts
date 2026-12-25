//! The toolbar, the town's numbers and the keyboard shortcuts.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button, observe};

use super::brush::{Brush, colour};
use super::{Clock, Town};
use crate::sim::plan::Tool;
use crate::sim::{PLAYER, RIVAL, Settlement, TeamId};

const PANEL: Color = Color::srgba(0.10, 0.12, 0.15, 0.82);
const BUTTON: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
const BUTTON_HOVERED: Color = Color::srgba(1.0, 1.0, 1.0, 0.16);
const TEXT: Color = Color::srgb(0.95, 0.94, 0.90);
const QUIET: Color = Color::srgb(0.70, 0.72, 0.74);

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

#[derive(Component)]
struct Numbers;

#[derive(Component)]
struct Settings;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup)
        .add_systems(Update, (shortcuts, highlight, show_numbers));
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
            p.spawn((Numbers, label("", 17.0, TEXT)));
            p.spawn((Settings, label("", 13.0, QUIET)));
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

/// One team's people, homes and stores.
fn summary(t: &Settlement, team: TeamId) -> String {
    let homes = match t.homes_of(team).count() {
        1 => "1 home".to_string(),
        n => format!("{n} homes"),
    };
    let hungry = if t.is_hungry(team) { " (hungry)" } else { "" };
    let stock = t.teams[team].stock;
    format!(
        "{} villagers   {homes}   {} wood   {} stone   {} food{hungry}",
        t.population(team),
        stock.wood,
        stock.stone,
        stock.food,
    )
}

fn show_numbers(
    town: Res<Town>,
    clock: Res<Clock>,
    brush: Res<Brush>,
    mut numbers: Single<&mut Text, (With<Numbers>, Without<Settings>)>,
    mut settings: Single<&mut Text, (With<Settings>, Without<Numbers>)>,
) {
    let t = &town.0;
    let line = summary(t, PLAYER);
    if numbers.0 != line {
        numbers.0 = line;
    }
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
    }
    if let Some(report) = t.fire_report() {
        line += &format!("\n{report}");
    }
    if settings.0 != line {
        settings.0 = line;
    }
}
