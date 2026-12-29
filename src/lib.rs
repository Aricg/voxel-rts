//! A small voxel settlement game.
//!
//! [`sim`] is the whole game with no window: terrain, painted plan, building rules and villagers.
//! [`online`] keeps two of them in step over a network.
//! [`game`] is the Bevy layer that draws it and turns mouse and keyboard into brush strokes.

pub mod game;
pub mod online;
pub mod sim;
