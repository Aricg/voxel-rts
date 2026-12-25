# Voxel RTS

Paint paths, homes, yards, fields and walls on a voxel landscape, and a crowd of two-voxel-tall villagers builds
the town to match. Written in Rust with [Bevy](https://bevy.org).

## Run it

You need Rust 1.97.1 or newer (`rustup update stable`). On a Mac you also need the Xcode command
line tools (`xcode-select --install`).

```sh
cargo run                       # an empty meadow
cargo run -- --demo --skip 600  # a village after ten minutes
cargo run -- --demo --skip 600 --bench 8  # measure the frame rate, then quit
cargo run -- --demo --skip 1080 --fire 15  # the same, with a house on fire
cargo test                      # building rules and villagers, without a window
cargo run --example growth      # how a town develops, as numbers
```

The first build compiles the engine and takes several minutes. Later builds take seconds.

## Controls

| Input | Does |
| --- | --- |
| Left-drag | Paint |
| 1, 2, 3, 4, 5, 6, 7 | Path, homes, yard, farm, walls, fire, erase |
| [ and ] | Brush size |
| WASD or arrows | Move |
| Q, E or right-drag | Turn |
| Scroll or pinch | Zoom |
| Space, F | Pause, change speed |
| G | Turn the town's own growth on or off |
| H | Turn accidental fires on or off |

## The year

A season lasts two minutes and the game starts in early spring. Crops are sown from the thaw until
midsummer and stop growing in winter, trees grow back outside winter, and snow slows everyone down
except on paths.

In autumn most of the town turns out to bring the harvest in, and it piles up in the yards. The
first twelve people can forage. Everyone after that eats from the stores, and nobody new moves in
unless there is food to spare. A growing town lays out fields of its own when it needs them.

## Fire

Wood, thatch, ripe wheat and trees burn, and sparks carry fire downwind over small gaps. Stone does
not burn, and sparks cannot pass a town wall that stands higher than the flames. When a fire near
the town is noticed, up to three quarters of the villagers run for water, from the well in the first
yard or from the lake. Nobody dies, and burnt buildings are rebuilt.

Some summers lightning strikes a tree, and in autumn or winter a chimney may set a roof alight.

## Things to try

- Paint two homes close together, then paint across the gap. They become one building.
- Drag a path towards a wall, or straight through a house.
- Drag a path over the lake.
- Paint a field, then drag a path through it. The fence opens along the lane.
- Drag a wall across a street, or a street through a wall. Either way it gets a gate.
- Close a ring of wall with no street through it.
- Set light to a thatched roof, with and without a street between it and its neighbour.
- Erase part of a house, or a strip the town should leave alone.

## Where things are

| File | Holds |
| --- | --- |
| `src/sim/world.rs` | Terrain, trees, boulders and the walkable surface |
| `src/sim/plan.rs` | What has been painted |
| `src/sim/blueprint.rs` | The building rules: plan in, voxels out |
| `src/sim/mod.rs` | The settlement: compares blueprint and world, and queues the work |
| `src/sim/wall.rs` | Town walls, towers and gates |
| `src/sim/farm.rs` | Crops and field work |
| `src/sim/fire.rs` | How fire spreads, and the bucket brigade |
| `src/sim/season.rs` | The calendar and what it changes |
| `src/sim/villager.rs`, `route.rs` | Jobs and path finding |
| `src/sim/growth.rs` | How the town spreads by itself |
| `src/game/` | Window, camera, brush, meshes and toolbar |

`src/sim` does not use the window or renderer, so new rules can be tested in `tests/town.rs`.
