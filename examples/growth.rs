//! Prints how a town develops over half an hour. Handy when tuning the economy.
//! Run with `cargo run --example growth`.

use bevy::math::ivec2;
use voxel_rts::sim::plan::{Tool, stroke};
use voxel_rts::sim::{STEP, Settlement};

fn main() {
    let seed = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let mut t = Settlement::new(seed);
    let c = t.hearth;
    for p in stroke(c + ivec2(-40, 11), c + ivec2(30, 11)) {
        t.paint(Tool::Path, p, 3);
    }
    t.paint(Tool::Home, c + ivec2(-20, 20), 9);
    println!(
        "minute  people  beds  homes  cells  storeys  wood  stone  food  field  to build  season"
    );
    for minute in 1..=30 {
        for _ in 0..(60.0 / STEP) as u32 {
            t.tick();
        }
        let cells: usize = t.homes().map(|(_, s)| s.cells.len()).sum();
        let field = t.fields.crops().count();
        let tallest = t.homes().map(|(_, s)| s.level).max().unwrap_or(0);
        println!(
            "{minute:>6}  {:>6}  {:>4}  {:>5}  {cells:>5}  {tallest:>7}  {:>4}  {:>5}  {:>4}  {field:>5}  {:>8}  {}",
            t.villagers.len(),
            t.beds(),
            t.homes().count(),
            t.stock.wood,
            t.stock.stone,
            t.stock.food,
            t.work_left(),
            t.calendar().season.name(),
        );
    }
}
