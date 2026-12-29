//! Works out a number that is the same only for builds that play exactly alike. Two people can only
//! play together if theirs match, because each computer works out the whole game by itself.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let rustc = std::env::var("RUSTC").unwrap_or("rustc".into());
    let rustc = Command::new(rustc).arg("--version").output();
    let mut text = rustc.map(|o| o.stdout).unwrap_or_default();
    let mut files = vec![PathBuf::from("Cargo.lock")];
    let rules = std::fs::read_dir("src/sim").expect("the rules of the game are in src/sim");
    files.extend(rules.map(|f| f.expect("a readable folder").path()));
    files.sort();
    for file in files {
        text.extend(std::fs::read(&file).expect("a readable file"));
    }
    // FNV-1a. Git may turn line ends into CR LF on Windows, which changes nothing in the game.
    let mix = |h: u64, b: &u8| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3);
    let print = text
        .iter()
        .filter(|b| **b != b'\r')
        .fold(0xCBF2_9CE4_8422_2325, mix);
    println!("cargo::rustc-env=RULES={print}");
    println!("cargo::rerun-if-changed=src/sim");
    println!("cargo::rerun-if-changed=Cargo.lock");
}
