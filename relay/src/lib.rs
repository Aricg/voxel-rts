//! The server for multiplayer games, and the messages that travel to and from it.
//!
//! It knows nothing about the game. It collects what both players order, puts that in one sequence of
//! turns, and sends every turn to both. Their computers work out the same game from the same turns.

mod message;
mod room;
mod server;
mod upgrade;

pub use message::{FromServer, PROTOCOL, State, ToServer, Turn, read_frame};
pub use server::{Server, TICKS_PER_TURN, TURN};
pub use upgrade::{HOST, ask};

/// Where players look for the server unless told otherwise. Nginx listens there.
pub const PUBLIC_PORT: u16 = 80;
/// Where the server itself listens unless told otherwise, only for programs on the same computer.
pub const PORT: u16 = 7878;
