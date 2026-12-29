//! Maps and sets that go through their entries in the order they were added.
//!
//! In a multiplayer game every computer works out the whole game by itself, so all of them have to
//! go through everything in the same order. An ordinary hash map's order depends on the processor.

use bevy::platform::hash::FixedHasher;

pub type HashMap<K, V> = indexmap::IndexMap<K, V, FixedHasher>;
pub type HashSet<T> = indexmap::IndexSet<T, FixedHasher>;
