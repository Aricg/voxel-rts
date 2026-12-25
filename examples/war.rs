//! Prints how the rival's attacks go over 40 minutes, against a town that paints a street, a home
//! and a wall, and then grows by itself. Handy when tuning them.
//! Run with `cargo run --example war -- <seed> <soldiers %> <attacks %>`.

use bevy::math::ivec2;
use voxel_rts::sim::plan::{Tool, stroke};
use voxel_rts::sim::{PLAYER, RIVAL, STEP, Settlement};

fn main() {
    let mut args = std::env::args().skip(1).filter_map(|s| s.parse().ok());
    let mut t = Settlement::with_rival(args.next().unwrap_or(7));
    let soldiers = args.next().unwrap_or(20) as u32;
    t.attacks = args.next().unwrap_or(50) as u32;
    let c = t.teams[PLAYER].hearth;
    for p in stroke(c + ivec2(-40, 11), c + ivec2(30, 11)) {
        t.paint(PLAYER, Tool::Path, p, 3);
    }
    t.paint(PLAYER, Tool::Home, c + ivec2(-20, 20), 9);
    let mut before = 0;
    let mut most = 0;
    for step in 0..(40.0 * 60.0 / STEP) as u32 {
        let minute = step as f32 * STEP / 60.0;
        if step == (8.0 * 60.0 / STEP) as u32 && soldiers > 0 {
            for p in stroke(c + ivec2(40, -12), c + ivec2(40, 24)) {
                t.paint(PLAYER, Tool::Wall, p, 3);
            }
            t.teams[PLAYER].soldier_share = soldiers;
        }
        t.tick();
        let now = t.attackers(RIVAL);
        most = most.max(now);
        if (now > 0) != (before > 0) {
            println!(
                "{minute:>5.1}  {}  people {} : {}  homes {} : {}  killed {} : {}",
                if now > 0 {
                    "attack begins ".into()
                } else {
                    format!("over, {most:>2} came")
                },
                t.population(PLAYER),
                t.population(RIVAL),
                t.homes_of(PLAYER).count(),
                t.homes_of(RIVAL).count(),
                t.teams[PLAYER].lost,
                t.teams[RIVAL].lost,
            );
            most = 0;
        }
        before = now;
    }
}
