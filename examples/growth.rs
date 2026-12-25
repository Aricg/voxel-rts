//! Prints how two towns develop over half an hour: the player's, which paints a street and one
//! home and then grows by itself, and the rival's. Handy when tuning the economy.
//! Run with `cargo run --example growth`.

use bevy::math::ivec2;
use voxel_rts::sim::blueprint::SiteKind;
use voxel_rts::sim::plan::{Tool, stroke};
use voxel_rts::sim::{PLAYER, RIVAL, STEP, Settlement};

fn main() {
    let seed = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let mut t = Settlement::with_rival(seed);
    t.teams[PLAYER].growing = true;
    let c = t.teams[PLAYER].hearth;
    for p in stroke(c + ivec2(-40, 11), c + ivec2(30, 11)) {
        t.paint(PLAYER, Tool::Path, p, 3);
    }
    t.paint(PLAYER, Tool::Home, c + ivec2(-20, 20), 9);
    println!(
        "minute  team    people  beds  homes  cells  storeys  fields  walls  wood  stone  food  to build  land  season"
    );
    for minute in 1..=30 {
        for _ in 0..(60.0 / STEP) as u32 {
            t.tick();
        }
        for (team, name) in [(PLAYER, "player"), (RIVAL, "rival")] {
            let cells: usize = t.homes_of(team).map(|(_, s)| s.cells.len()).sum();
            let tallest = t.homes_of(team).map(|(_, s)| s.level).max().unwrap_or(0);
            let area = |kind: SiteKind| -> usize {
                let sites = t.blueprint.sites.iter();
                let mine = sites.filter(|s| s.team == team && s.kind == kind);
                mine.map(|s| s.cells.len()).sum()
            };
            let stock = t.teams[team].stock;
            let ours = t.plan.front.share();
            let land = if team == PLAYER { ours } else { 100 - ours };
            println!(
                "{minute:>6}  {name:<6}  {:>6}  {:>4}  {:>5}  {cells:>5}  {tallest:>7}  {:>6}  {:>5}  {:>4}  {:>5}  {:>4}  {:>8}  {land:>3}%  {}",
                t.population(team),
                t.beds(team),
                t.homes_of(team).count(),
                area(SiteKind::Farm),
                area(SiteKind::Wall),
                stock.wood,
                stock.stone,
                stock.food,
                t.work_left_for(team),
                t.calendar().season.name(),
            );
        }
    }
}
