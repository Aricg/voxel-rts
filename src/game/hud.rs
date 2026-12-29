//! The toolbar, the town's numbers and the keyboard shortcuts.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{
    Activate, Button, Slider, SliderRange, SliderStep, SliderThumb, SliderValue, TrackClick,
    ValueChange, observe,
};

use super::brush::Brush;
use super::ending::Card;
use super::overlay::colour;
use super::{Clock, Effort, Me, Online, Orders, Town};
use crate::sim::plan::Tool;
use crate::sim::{MAX_VILLAGERS, Order, PLAYER, Settlement, Stock, TeamId};

pub const PANEL: Color = Color::srgba(0.10, 0.12, 0.15, 0.82);
pub const BUTTON: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
pub const BUTTON_HOVERED: Color = Color::srgba(1.0, 1.0, 1.0, 0.16);
pub const TEXT: Color = Color::srgb(0.95, 0.94, 0.90);
pub const QUIET: Color = Color::srgb(0.70, 0.72, 0.74);
const SHORT: Color = Color::srgb(1.0, 0.70, 0.32);
const FULL: Color = Color::srgb(1.0, 0.36, 0.32);
const DISABLED: Color = Color::srgb(0.54, 0.56, 0.58);

const TOOLS: [(Tool, &str, KeyCode); 8] = [
    (Tool::Path, "1  Path", KeyCode::Digit1),
    (Tool::Home, "2  Homes", KeyCode::Digit2),
    (Tool::Yard, "3  Storage", KeyCode::Digit3),
    (Tool::Farm, "4  Farm", KeyCode::Digit4),
    (Tool::Wall, "5  Walls", KeyCode::Digit5),
    (Tool::Fire, "6  Fire", KeyCode::Digit6),
    (Tool::Erase, "7  Erase", KeyCode::Digit7),
    (Tool::Rally, "8  Rally", KeyCode::Digit8),
];

#[derive(Component)]
struct ToolButton(Tool);

/// A line of the panel that sets what the town has against what it needs.
#[derive(Component, Clone, Copy)]
enum Supply {
    Villagers,
    /// Stands behind the number of villagers, in a colour of its own.
    Housing,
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

#[derive(Component)]
struct Settings;

/// Says why a multiplayer game stands still.
#[derive(Component)]
struct Notice;

/// Size of the job slider and its handle in pixels.
const SLIDER: f32 = 200.0;
const THUMB: f32 = 16.0;
/// The slider moves in steps of this many percent.
const SHARE_STEP: f32 = 5.0;
/// The far end of the slider for the most people per town, and its steps.
const MOST_PEOPLE: f32 = 2000.0;
const PEOPLE_STEP: f32 = 40.0;
/// The far end of the slider for the soldiers' aggression in voxels, and its steps.
const MOST_AGGRESSION: f32 = 100.0;
const AGGRESSION_STEP: f32 = 5.0;
/// The slider for the rival's attacks moves in steps of this many percent.
const ATTACK_STEP: f32 = 10.0;
/// Seconds between updates of the frame rate.
const READING: f32 = 0.5;

/// Marks the slider that shares out jobs, and its handle.
#[derive(Component)]
struct JobDial;

/// Marks the slider for the soldiers' aggression, and its handle.
#[derive(Component)]
struct AggressionDial;

#[derive(Component)]
struct AggressionLabel;

/// Marks the slider for the rival's attacks, and its handle.
#[derive(Component)]
struct AttackDial;

#[derive(Component)]
struct AttackLabel;

/// Marks the slider for the most people per town, and its handle.
#[derive(Component)]
struct CapDial;

#[derive(Component)]
struct CapLabel;

/// Shows how well the game keeps up while the cap is raised.
#[derive(Component)]
struct Strain;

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
            show_aggression,
            show_attacks,
            show_cap,
            show_strain,
            show_notice,
        ),
    );
}

pub fn label(text: &str, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(colour),
    )
}

pub fn panel(node: Node) -> impl Bundle {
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

fn setup(mut commands: Commands, online: Res<Online>) {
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
            let row = || Node {
                margin: UiRect::top(px(6)),
                column_gap: px(10),
                align_items: AlignItems::Center,
                ..default()
            };
            p.spawn(row()).with_children(job_slider);
            p.spawn(row()).with_children(aggression_slider);
            // Nobody is led by the computer in a multiplayer game.
            if online.0.is_none() {
                p.spawn(row()).with_children(attack_slider);
            }
            p.spawn(row()).with_children(cap_slider);
            p.spawn((
                Strain,
                label("", 13.0, QUIET),
                Node {
                    display: Display::None,
                    ..default()
                },
            ));
        });

    commands
        .spawn(panel(Node {
            top: px(14),
            right: px(14),
            ..default()
        }))
        .with_child(label(
            "Click to click  path\nEsc or right-click  end path\nDrag  paint the rest\nWASD  move\nQ / E or right-drag  turn\nScroll  zoom\n\
             [ / ]  brush size\nSpace  pause\nF  speed\nG  growth on or off\nH  accidental fires on or off",
            13.0,
            QUIET,
        ));

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: px(90),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            row.spawn((
                Notice,
                label("", 20.0, SHORT),
                Node {
                    padding: UiRect::axes(px(18), px(10)),
                    border_radius: BorderRadius::all(px(10)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(PANEL),
                Pickable::IGNORE,
            ));
        });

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

/// A fixed width for the name keeps the numbers aligned.
fn supply_line(row: &mut ChildSpawnerCommands, supply: Supply, name: &str) {
    let left = Node {
        width: px(100),
        ..default()
    };
    row.spawn((label(name, 15.0, QUIET), left));
    row.spawn((supply, label("", 17.0, TEXT)));
    if let Supply::Villagers = supply {
        row.spawn((Supply::Housing, label("", 17.0, TEXT)));
    }
}

/// Workers at one end, soldiers at the other, and a handle to share people out between them.
fn job_slider(row: &mut ChildSpawnerCommands) {
    // A fixed width keeps the slider still while the number beside it changes.
    let left = Node {
        width: px(104),
        ..default()
    };
    row.spawn((Job::Worker, label("", 14.0, TEXT), left));
    slider(row, JobDial, SliderRange::new(0.0, 100.0), SHARE_STEP)
        .observe(|change: On<ValueChange<f32>>, mut orders: ResMut<Orders>| {
            let share = (change.value / SHARE_STEP).round() * SHARE_STEP;
            orders.0.push(Order::Soldiers(share as u32));
        })
        .with_child(thumb(JobDial));
    row.spawn((Job::Soldier, label("", 14.0, TEXT)));
}

/// How far past the front line your soldiers attack.
fn aggression_slider(row: &mut ChildSpawnerCommands) {
    let left = Node {
        width: px(104),
        ..default()
    };
    row.spawn((label("Aggression", 14.0, TEXT), left));
    slider(
        row,
        AggressionDial,
        SliderRange::new(0.0, MOST_AGGRESSION),
        AGGRESSION_STEP,
    )
    .observe(|change: On<ValueChange<f32>>, mut orders: ResMut<Orders>| {
        let voxels = (change.value / AGGRESSION_STEP).round() * AGGRESSION_STEP;
        orders.0.push(Order::Aggression(voxels as u32));
    })
    .with_child(thumb(AggressionDial));
    row.spawn((AggressionLabel, label("", 14.0, TEXT)));
}

/// How often and how strongly the rival attacks.
fn attack_slider(row: &mut ChildSpawnerCommands) {
    let left = Node {
        width: px(104),
        ..default()
    };
    row.spawn((label("Rival raids", 14.0, TEXT), left));
    slider(row, AttackDial, SliderRange::new(0.0, 100.0), ATTACK_STEP)
        .observe(|change: On<ValueChange<f32>>, mut orders: ResMut<Orders>| {
            let percent = (change.value / ATTACK_STEP).round() * ATTACK_STEP;
            orders.0.push(Order::Attacks(percent as u32));
        })
        .with_child(thumb(AttackDial));
    row.spawn((AttackLabel, label("", 14.0, TEXT)));
}

/// The most people each town can have.
fn cap_slider(row: &mut ChildSpawnerCommands) {
    let left = Node {
        width: px(104),
        ..default()
    };
    row.spawn((label("Max people", 14.0, TEXT), left));
    let least = MAX_VILLAGERS as f32;
    slider(
        row,
        CapDial,
        SliderRange::new(least, MOST_PEOPLE),
        PEOPLE_STEP,
    )
    .observe(|change: On<ValueChange<f32>>, mut orders: ResMut<Orders>| {
        let least = MAX_VILLAGERS as f32;
        let steps = ((change.value - least) / PEOPLE_STEP).round();
        orders
            .0
            .push(Order::Cap((least + steps * PEOPLE_STEP) as u32));
    })
    .with_child(thumb(CapDial));
    row.spawn((CapLabel, label("", 14.0, TEXT)));
}

/// A slider without its handle.
fn slider<'a>(
    row: &'a mut ChildSpawnerCommands,
    dial: impl Component,
    range: SliderRange,
    step: f32,
) -> EntityCommands<'a> {
    let mut slider = row.spawn((
        dial,
        Slider {
            track_click: TrackClick::Snap,
            ..default()
        },
        range,
        SliderStep(step),
        SliderValue(range.start()),
        Node {
            width: px(SLIDER),
            height: px(THUMB),
            align_items: AlignItems::Center,
            ..default()
        },
    ));
    slider.with_child((
        Node {
            width: percent(100),
            height: px(6),
            border_radius: BorderRadius::all(px(3)),
            ..default()
        },
        BackgroundColor(BUTTON_HOVERED),
        Pickable::IGNORE,
    ));
    slider
}

fn thumb(dial: impl Component) -> impl Bundle {
    (
        dial,
        SliderThumb,
        Node {
            position_type: PositionType::Absolute,
            width: px(THUMB),
            height: px(THUMB),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(TEXT),
    )
}

fn shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mut brush: ResMut<Brush>,
    mut clock: ResMut<Clock>,
    mut orders: ResMut<Orders>,
    town: Res<Town>,
    me: Res<Me>,
    online: Res<Online>,
    card: Query<(), With<Card>>,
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
    // The message at the end of the game holds everything still until it is closed.
    if keys.just_pressed(KeyCode::Space) && card.is_empty() {
        match &online.0 {
            Some(session) => session.pause(!session.state.paused),
            None => clock.paused = !clock.paused,
        }
    }
    if keys.just_pressed(KeyCode::KeyF) {
        let speed = match clock.speed {
            1 => 2,
            2 => 5,
            _ => 1,
        };
        match &online.0 {
            Some(session) => session.set_speed(speed),
            None => clock.speed = speed,
        }
    }
    if keys.just_pressed(KeyCode::KeyG) {
        let growing = town.0.teams[me.0].growing;
        orders.0.push(Order::Growing(!growing));
    }
    if keys.just_pressed(KeyCode::KeyH) {
        orders.0.push(Order::Accidents(!town.0.fires.accidents));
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
    me: Res<Me>,
    slider: Single<(Entity, &SliderValue, Has<InteractionDisabled>), With<JobDial>>,
    thumb: Single<(&mut Node, &mut BackgroundColor), (With<SliderThumb>, With<JobDial>)>,
    mut counts: Query<(&Job, &mut Text, &mut TextColor)>,
) {
    let share = town.0.teams[me.0].soldier_share;
    let ready = town.0.has_walls(me.0);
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
    let soldiers = town.0.soldiers_wanted(me.0);
    for (job, mut text, mut ink) in &mut counts {
        let line = match job {
            Job::Worker => format!("{} workers", town.0.population(me.0) - soldiers),
            Job::Soldier if !ready => "soldiers need a finished wall".into(),
            Job::Soldier => format!("{soldiers} soldiers ({share}%)"),
        };
        text.set_if_neq(Text(line));
        ink.set_if_neq(TextColor(colour));
    }
}

fn show_aggression(
    mut commands: Commands,
    town: Res<Town>,
    me: Res<Me>,
    slider: Single<(Entity, &SliderValue), With<AggressionDial>>,
    mut thumb: Single<&mut Node, (With<SliderThumb>, With<AggressionDial>)>,
    mut text: Single<&mut Text, With<AggressionLabel>>,
) {
    let voxels = town.0.teams[me.0].aggression as f32;
    let (slider, value) = *slider;
    if value.0 != voxels {
        commands.entity(slider).insert(SliderValue(voxels));
    }
    let left = px((voxels / MOST_AGGRESSION).min(1.0) * (SLIDER - THUMB));
    if thumb.left != left {
        thumb.left = left;
    }
    text.set_if_neq(Text(format!("{voxels} voxels")));
}

fn show_attacks(
    mut commands: Commands,
    town: Res<Town>,
    slider: Single<(Entity, &SliderValue), With<AttackDial>>,
    mut thumb: Single<&mut Node, (With<SliderThumb>, With<AttackDial>)>,
    mut text: Single<&mut Text, With<AttackLabel>>,
) {
    let percent = town.0.attacks as f32;
    let (slider, value) = *slider;
    if value.0 != percent {
        commands.entity(slider).insert(SliderValue(percent));
    }
    let left = px((percent / 100.0).min(1.0) * (SLIDER - THUMB));
    if thumb.left != left {
        thumb.left = left;
    }
    text.set_if_neq(Text(format!("{percent}%")));
}

fn show_cap(
    mut commands: Commands,
    town: Res<Town>,
    slider: Single<(Entity, &SliderValue), With<CapDial>>,
    mut thumb: Single<&mut Node, (With<SliderThumb>, With<CapDial>)>,
    mut text: Single<&mut Text, With<CapLabel>>,
) {
    let cap = town.0.villager_cap as f32;
    let (slider, value) = *slider;
    if value.0 != cap {
        commands.entity(slider).insert(SliderValue(cap));
    }
    let least = MAX_VILLAGERS as f32;
    let along = ((cap - least) / (MOST_PEOPLE - least)).min(1.0);
    let left = px(along * (SLIDER - THUMB));
    if thumb.left != left {
        thumb.left = left;
    }
    text.set_if_neq(Text(format!("{cap} per town")));
}

/// Frame rate, the slowest frame, and how much of the time goes to the simulation. Whatever is left
/// goes to drawing, or to waiting for the display.
fn show_strain(
    town: Res<Town>,
    time: Res<Time<Real>>,
    effort: Res<Effort>,
    line: Single<(&mut Node, &mut Text), With<Strain>>,
    mut before: Local<Effort>,
    mut frames: Local<Vec<f32>>,
) {
    let (mut node, mut text) = line.into_inner();
    let display = if town.0.villager_cap > MAX_VILLAGERS {
        Display::Flex
    } else {
        Display::None
    };
    if node.display != display {
        node.display = display;
    }
    frames.push(time.delta_secs());
    let seconds: f32 = frames.iter().sum();
    if seconds < READING {
        return;
    }
    let slowest = frames.iter().copied().fold(0.0, f32::max);
    text.0 = format!(
        "{:.0} fps   slowest frame {:.0} ms   simulation {:.0}%",
        frames.len() as f32 / seconds,
        slowest * 1000.0,
        (effort.seconds - before.seconds) / seconds * 100.0,
    );
    *before = *effort;
    frames.clear();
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

/// What the player's town has of something out of what it needs, and the colour that says whether
/// that is too little.
fn supply_state(t: &Settlement, me: TeamId, need: Stock, supply: Supply) -> (String, Color) {
    let stock = t.teams[me].stock;
    let pair = |have: u32, need: u32| (format!("{have}/{need}"), have < need);
    let (line, short) = match supply {
        Supply::Villagers => {
            let people = t.population(me);
            let ink = if people >= t.villager_cap { FULL } else { TEXT };
            return (people.to_string(), ink);
        }
        Supply::Housing => (format!("/{}", t.beds(me)), false),
        Supply::Working => {
            let (workers, idle) = (t.workers(me), t.idle(me));
            // Idle hands only matter while there is something left to build.
            let stuck = idle > 0 && t.work_left_for(me) > 0;
            (format!("{}/{workers}", workers - idle), stuck)
        }
        Supply::Wood => pair(stock.wood, need.wood),
        Supply::Stone => pair(stock.stone, need.stone),
        Supply::Food => {
            let (line, short) = pair(stock.food, need.food);
            (format!("{line}  +{}", t.newcomers_expected(me)), short)
        }
    };
    (line, if short { SHORT } else { TEXT })
}

fn show_supplies(
    town: Res<Town>,
    me: Res<Me>,
    mut texts: Query<(&Supply, &mut Text, &mut TextColor)>,
) {
    let need = town.0.needed(me.0);
    for (supply, mut text, mut ink) in &mut texts {
        let (line, colour) = supply_state(&town.0, me.0, need, *supply);
        text.set_if_neq(Text(line));
        ink.set_if_neq(TextColor(colour));
    }
}

fn show_settings(
    town: Res<Town>,
    me: Res<Me>,
    online: Res<Online>,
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
    let growth = if t.teams[me.0].growing {
        "growth on"
    } else {
        "growth off"
    };
    let work = match t.work_left_for(me.0) {
        0 => "nothing left to build".into(),
        n => format!("{n} voxels to build"),
    };
    let today = t.calendar();
    let mut date = format!("{}, year {}", today.season.name(), today.year);
    if brush.tool == Tool::Farm && !today.is_sowing_time() {
        date += ", fields are sown again in spring";
    } else if t.teams[me.0].harvested > 0 {
        date += &format!(", {} food harvested", t.teams[me.0].harvested);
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
    let painted = t.teams[me.0].rally.len();
    if painted > 0 || brush.tool == Tool::Rally {
        line += &format!("\nRally {painted}/{}", t.soldiers_wanted(me.0));
    }
    if online.0.is_some() {
        line += ["\nYou are blue", "\nYou are red"][me.0];
    }
    if t.teams.len() > 1 {
        line += &format!("\nRival: {}", summary(t, me.rival()));
        let attackers = t.attackers(me.rival());
        if attackers > 0 {
            line += &format!("\nRival attack: {attackers} soldiers");
        }
        let blue = t.plan.front.share();
        let ours = if me.0 == PLAYER { blue } else { 100 - blue };
        line += &format!("\nYou hold {ours}% of the land");
        let (ours, theirs) = (t.teams[me.0].lost, t.teams[me.rival()].lost);
        if ours + theirs > 0 {
            line += &format!("\nKilled: {ours} of yours, {theirs} of theirs");
        }
    }
    if let Some(report) = t.fire_report(me.0) {
        line += &format!("\n{report}");
    }
    if settings.0 != line {
        settings.0 = line;
    }
}

fn show_notice(online: Res<Online>, notice: Single<(&mut Node, &mut Text), With<Notice>>) {
    let Some(session) = &online.0 else { return };
    let line = if let Some(why) = &session.refused {
        why
    } else if session.lost {
        "Reconnecting"
    } else if session.diverged {
        "Out of sync"
    } else if session.state.waiting {
        "Waiting for the other player"
    } else {
        ""
    };
    let (mut node, mut text) = notice.into_inner();
    let display = if line.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if node.display != display {
        node.display = display;
    }
    if text.0 != line {
        text.0 = line.into();
    }
}
