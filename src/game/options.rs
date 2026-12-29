//! Command line options, mostly for demos and automated screenshots.

use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};

use super::{Effort, Town};
use crate::online::{ROOM, Session};
use crate::sim::plan::{Tool, stroke};
use crate::sim::{MAX_VILLAGERS, PLAYER, STEP, Settlement};

const HELP: &str = "\
Usage: voxel-rts [options]

  --seed <number>       World to generate (default 7)
  --join <address>      Play against another person, over the server at this host[:port][/path]
  --room <name>         Meet them in this room on the server (default main)
  --solo                Play without a rival town
  --demo                Start with a small village already painted
  --skip <seconds>      Let the town run this long before the window opens
  --fire <seconds>      Then set light to a home and let it burn this long
  --soldiers <percent>  Share of your people who serve once there is a wall (default 0)
  --aggression <voxels> How far past the front line your soldiers attack (default 20)
  --attacks <percent>   How often and how strongly the rival attacks, 0 for never (default 50)
  --people <number>     Most people per town (default 80)
  --view <yaw> <zoom>   Starting camera angle in degrees and distance in voxels
  --focus <x> <z>       Voxel the camera starts over
  --shot <file.png>     Save a picture and quit
  --bench <seconds>     Measure the frame rate for this long, print it and quit
  --no-vsync            Draw as fast as possible instead of matching the display";

#[derive(Resource, Debug, Default)]
pub struct Options {
    seed: Option<u64>,
    join: Option<String>,
    room: Option<String>,
    solo: bool,
    demo: bool,
    skip: f32,
    fire: Option<f32>,
    soldiers: u32,
    aggression: Option<u32>,
    attacks: Option<u32>,
    people: Option<usize>,
    shot: Option<String>,
    pub bench: Option<f32>,
    pub no_vsync: bool,
    pub view: Option<(f32, f32)>,
    pub focus: Option<Vec2>,
}

impl Options {
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut out = Self::default();
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or(format!("{flag} needs a value\n\n{HELP}"));
            let number = |s: String| {
                s.parse::<f32>()
                    .map_err(|_| format!("{s} is not a number\n\n{HELP}"))
            };
            match flag.as_str() {
                "--seed" => {
                    let s = value()?;
                    out.seed = Some(
                        s.parse()
                            .map_err(|_| format!("{s} is not a seed\n\n{HELP}"))?,
                    );
                }
                "--join" => out.join = Some(value()?),
                "--room" => out.room = Some(value()?),
                "--solo" => out.solo = true,
                "--demo" => out.demo = true,
                "--skip" => out.skip = number(value()?)?,
                "--fire" => out.fire = Some(number(value()?)?),
                "--soldiers" => out.soldiers = number(value()?)?.clamp(0.0, 100.0) as u32,
                "--aggression" => out.aggression = Some(number(value()?)?.max(0.0) as u32),
                "--attacks" => out.attacks = Some(number(value()?)?.clamp(0.0, 100.0) as u32),
                "--people" => out.people = Some(number(value()?)? as usize),
                "--view" => out.view = Some((number(value()?)?, number(value()?)?)),
                "--focus" => out.focus = Some(vec2(number(value()?)?, number(value()?)?)),
                "--shot" => out.shot = Some(value()?),
                "--bench" => out.bench = Some(number(value()?)?),
                "--no-vsync" => out.no_vsync = true,
                _ => return Err(HELP.into()),
            }
        }
        Ok(out)
    }

    /// Takes a seat in a multiplayer game, if one was asked for. The other options for how a game
    /// starts do not apply to it.
    pub fn join(&self) -> Option<Result<(Session, u64), String>> {
        let address = self.join.as_ref()?;
        Some(Session::join(address, self.room.as_deref().unwrap_or(ROOM)))
    }

    /// Generates the world and plays any requested lead-in.
    pub fn start(&self) -> Settlement {
        let seed = self.seed.unwrap_or(7);
        let mut town = if self.solo {
            Settlement::new(seed)
        } else {
            Settlement::with_rival(seed)
        };
        if self.demo {
            paint_demo(&mut town);
            // Only during the lead-in, so there is a village to look at.
            town.teams[PLAYER].growing = true;
        }
        town.teams[PLAYER].soldier_share = self.soldiers;
        if let Some(voxels) = self.aggression {
            town.teams[PLAYER].aggression = voxels;
        }
        if let Some(percent) = self.attacks {
            town.attacks = percent;
        }
        if let Some(people) = self.people {
            town.villager_cap = people.max(MAX_VILLAGERS);
        }
        for _ in 0..(self.skip / STEP) as u32 {
            town.tick();
        }
        if let Some(seconds) = self.fire {
            let home = town.homes_of(PLAYER).next();
            let home = home.map(|(_, s)| s.cells[s.cells.len() / 2]);
            let hearth = town.teams[PLAYER].hearth;
            town.paint(PLAYER, Tool::Fire, home.unwrap_or(hearth), 3);
            for _ in 0..(seconds / STEP) as u32 {
                town.tick();
            }
        }
        town.teams[PLAYER].growing = false;
        town
    }
}

/// A crossroads with homes that merge, stand apart, and get cut by a path.
fn paint_demo(town: &mut Settlement) {
    let c = town.teams[PLAYER].hearth;
    let mut line = |tool, size, from: IVec2, to: IVec2| {
        for p in stroke(c + from, c + to) {
            town.paint(PLAYER, tool, p, size);
        }
    };
    line(Tool::Path, 3, ivec2(-44, 11), ivec2(40, 11));
    line(Tool::Path, 3, ivec2(-13, 11), ivec2(-13, -34));
    line(Tool::Farm, 15, ivec2(-43, 21), ivec2(-41, 32));
    line(Tool::Home, 9, ivec2(-26, 20), ivec2(-14, 20));
    line(Tool::Home, 7, ivec2(-14, 20), ivec2(-14, 30));
    line(Tool::Home, 9, ivec2(4, 21), ivec2(4, 21));
    line(Tool::Home, 9, ivec2(-22, -6), ivec2(-22, -6));
    line(Tool::Home, 7, ivec2(-22, -22), ivec2(-22, -16));
    // A ring wall. The streets that cross it get gates.
    let corners = [
        ivec2(-32, -29),
        ivec2(27, -29),
        ivec2(27, 41),
        ivec2(-32, 41),
    ];
    for (i, from) in corners.into_iter().enumerate() {
        line(Tool::Wall, 3, from, corners[(i + 1) % 4]);
    }
}

/// What a picture for `--shot` is drawn on. Unlike the window, it also works while the display is
/// asleep or locked.
#[derive(Resource)]
pub struct Canvas(pub Handle<Image>);

pub fn plugin(app: &mut App) {
    if app.world().resource::<Options>().shot.is_some() {
        let image = Image::new_target_texture(1600, 900, TextureFormat::Bgra8UnormSrgb, None);
        let image = app.world_mut().resource_mut::<Assets<Image>>().add(image);
        app.insert_resource(Canvas(image));
    }
    app.add_systems(Update, (take_shot, bench));
}

/// Times whole frames once the scene has settled, then prints a summary.
fn bench(
    options: Res<Options>,
    time: Res<Time<Real>>,
    window: Single<&Window>,
    town: Res<Town>,
    effort: Res<Effort>,
    mut begun: Local<Effort>,
    mut frames: Local<Vec<f32>>,
    mut settled: Local<Option<f32>>,
    mut exit: MessageWriter<AppExit>,
) {
    const WARM_UP: usize = 120;
    let Some(seconds) = options.bench else { return };
    frames.push(time.delta_secs() * 1000.0);
    if frames.len() <= WARM_UP {
        return;
    }
    if settled.is_none() {
        *begun = *effort;
    }
    let start = *settled.get_or_insert(time.elapsed_secs());
    if time.elapsed_secs() - start < seconds {
        return;
    }
    let (first, rest) = frames.split_at(WARM_UP);
    let mut sorted = rest.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q) as usize];
    let mean = rest.iter().sum::<f32>() / rest.len() as f32;
    let spent = effort.seconds - begun.seconds;
    println!(
        "{}x{}, {} frames: {:.0} fps on average, {:.0} fps in the slowest 1%\n\
         frame time: median {:.2} ms, 99% under {:.2} ms, worst {:.2} ms\n\
         first {WARM_UP} frames: {:.0} ms in all, worst {:.0} ms\n\
         simulation: {} people, {:.2} ms per step, {:.0}% of the time",
        window.physical_width(),
        window.physical_height(),
        rest.len(),
        1000.0 / mean,
        1000.0 / at(0.99),
        at(0.5),
        at(0.99),
        at(1.0),
        first.iter().sum::<f32>(),
        first.iter().copied().fold(0.0, f32::max),
        town.0.villagers.len(),
        1000.0 * spent / (effort.steps - begun.steps).max(1) as f32,
        100.0 * spent / (time.elapsed_secs() - start),
    );
    exit.write(AppExit::Success);
}

fn take_shot(
    mut commands: Commands,
    options: Res<Options>,
    canvas: Option<Res<Canvas>>,
    mut frames: Local<u32>,
) {
    let (Some(path), Some(canvas)) = (&options.shot, canvas) else {
        return;
    };
    *frames += 1;
    // Give meshes, shaders and shadows time to reach the screen.
    if *frames == 60 {
        commands
            .spawn(Screenshot::image(canvas.0.clone()))
            .observe(save_to_disk(path.clone()))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
}
