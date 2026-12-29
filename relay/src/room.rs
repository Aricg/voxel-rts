//! One game between two people, from the server's side.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::message::{FromServer, State, Turn};
use crate::server::TICKS_PER_TURN;

/// How far the slower computer may fall behind before the game waits for it, in turns, and from when
/// on the players are told so.
const MOST_AHEAD: usize = 30;
const CATCHING_UP: usize = 60;
/// The most that players can order in one turn, and in one game, in bytes. An hour takes well under
/// one megabyte.
const MOST_PENDING: usize = 64 * 1024;
const MOST_LOGGED: usize = 16 * 1024 * 1024;
const FASTEST: u8 = 5;
/// The state is repeated this often, so that players notice when the connection is gone.
const BETWEEN_STATES: Duration = Duration::from_secs(2);

/// Anything nobody can guess.
pub fn random() -> u64 {
    RandomState::new().hash_one(Instant::now())
}

/// The way to one player.
pub struct Connection {
    pub id: u64,
    pub out: Sender<Arc<[u8]>>,
}

impl Connection {
    fn send(&self, message: &FromServer) {
        // Whoever reads from this connection notices when it is closed, and says so.
        let _ = self.out.send(message.to_frame().into());
    }
}

struct Seat {
    key: u64,
    connection: Option<Connection>,
    /// Turns this player has finished.
    played: usize,
}

pub struct Room {
    rules: u64,
    game: u64,
    seed: u64,
    seats: [Option<Seat>; 2],
    /// Every turn so far, as it was sent, and where each of them begins.
    log: Vec<u8>,
    turns: Vec<usize>,
    pending: Vec<(u8, Vec<u8>)>,
    pending_bytes: usize,
    paused: bool,
    speed: u8,
    checks: HashMap<u32, u64>,
    diverged: bool,
    told: State,
    told_at: Instant,
    /// When the last player left.
    empty_since: Instant,
}

/// Who is asking to join, and what they already have.
pub struct Guest {
    pub rules: u64,
    pub key: u64,
    pub game: u64,
    pub have: usize,
}

impl Room {
    pub fn new(rules: u64) -> Self {
        Self {
            rules,
            game: random(),
            seed: random(),
            seats: [None, None],
            log: Vec::new(),
            turns: Vec::new(),
            pending: Vec::new(),
            pending_bytes: 0,
            paused: false,
            speed: 1,
            checks: HashMap::new(),
            diverged: false,
            told: State {
                waiting: true,
                paused: false,
                speed: 1,
            },
            told_at: Instant::now(),
            empty_since: Instant::now(),
        }
    }

    fn connections(&self) -> impl Iterator<Item = &Connection> {
        let seats = self.seats.iter().flatten();
        seats.filter_map(|s| s.connection.as_ref())
    }

    fn tell_all(&self, message: &FromServer) {
        for c in self.connections() {
            c.send(message);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.connections().next().is_none()
    }

    /// How long nobody has been here.
    pub fn empty_for(&self) -> Duration {
        if self.is_empty() {
            self.empty_since.elapsed()
        } else {
            Duration::ZERO
        }
    }

    /// Gives somebody their seat back, or a free one, and everything they have missed.
    pub fn join(&mut self, guest: &Guest, connection: Connection) -> Result<usize, &'static str> {
        if guest.rules != self.rules {
            if !self.is_empty() {
                return Err("The other player has a different version of the game");
            }
            *self = Self::new(guest.rules);
        }
        let find = |f: &dyn Fn(&Option<Seat>) -> bool| self.seats.iter().position(f);
        let seat = find(&|s| s.as_ref().is_some_and(|s| s.key == guest.key))
            .or_else(|| find(&|s| s.as_ref().is_some_and(|s| s.connection.is_none())))
            .or_else(|| find(&|s| s.is_none()))
            .ok_or("This room already has two players")?;
        let have = if guest.game == self.game {
            guest.have.min(self.turns.len())
        } else {
            0
        };
        connection.send(&FromServer::Start {
            game: self.game,
            seed: self.seed,
            seat: seat as u8,
        });
        let missed = self.turns.get(have).map_or(self.log.len(), |at| *at);
        if missed < self.log.len() {
            let _ = connection.out.send(self.log[missed..].into());
        }
        if self.diverged {
            connection.send(&FromServer::Diverged);
        }
        connection.send(&FromServer::State(self.told));
        // This closes any older connection of the same player.
        self.seats[seat] = Some(Seat {
            key: guest.key,
            connection: Some(connection),
            played: have,
        });
        Ok(seat)
    }

    pub fn leave(&mut self, connection: u64) {
        for seat in self.seats.iter_mut().flatten() {
            if seat.connection.as_ref().is_some_and(|c| c.id == connection) {
                seat.connection = None;
                self.empty_since = Instant::now();
            }
        }
    }

    /// The seat of a connection, unless a newer one has taken its place.
    pub fn seat_of(&self, connection: u64) -> Option<usize> {
        self.seats.iter().position(|s| {
            let connected = s.as_ref().and_then(|s| s.connection.as_ref());
            connected.is_some_and(|c| c.id == connection)
        })
    }

    pub fn order(&mut self, seat: usize, order: Vec<u8>) {
        // Nobody can paint this fast. Orders only count once they come back in a turn, so leaving
        // some out does no harm.
        let size = order.len() + 5;
        if self.pending_bytes + size <= MOST_PENDING {
            self.pending_bytes += size;
            self.pending.push((seat as u8, order));
        }
    }

    pub fn pause(&mut self, on: bool) {
        self.paused = on;
    }

    pub fn set_speed(&mut self, speed: u8) {
        self.speed = speed.clamp(1, FASTEST);
    }

    pub fn played(&mut self, seat: usize, game: u64, turns: u32) {
        if game == self.game
            && let Some(seat) = &mut self.seats[seat]
        {
            seat.played = seat.played.max(turns as usize).min(self.turns.len());
        }
    }

    /// Compares the state of the game on both computers, and on one that plays it all again.
    pub fn check(&mut self, game: u64, turns: u32, sum: u64) {
        if game != self.game || turns as usize > self.turns.len() || self.diverged {
            return;
        }
        if *self.checks.entry(turns).or_insert(sum) != sum {
            self.diverged = true;
            self.tell_all(&FromServer::Diverged);
        }
    }

    /// Starts over on a new map, unless that has happened already.
    pub fn new_game(&mut self, game: u64) {
        if game != self.game {
            return;
        }
        let seats = std::mem::take(&mut self.seats);
        *self = Self {
            seats,
            ..Self::new(self.rules)
        };
        for (i, seat) in self.seats.iter_mut().enumerate() {
            let Some(seat) = seat else { continue };
            seat.played = 0;
            if let Some(c) = &seat.connection {
                c.send(&FromServer::Start {
                    game: self.game,
                    seed: self.seed,
                    seat: i as u8,
                });
            }
        }
    }

    /// Turns that the slower of the two still has to play. `None` while someone is missing.
    fn behind(&self) -> Option<usize> {
        let [Some(a), Some(b)] = &self.seats else {
            return None;
        };
        let both = a.connection.is_some() && b.connection.is_some();
        both.then(|| self.turns.len() - a.played.min(b.played))
    }

    /// Sends out the next turn, if both players are ready for it.
    pub fn tick(&mut self) {
        let behind = self.behind();
        let waiting = behind.is_none_or(|n| n > CATCHING_UP);
        let state = State {
            waiting,
            paused: self.paused,
            speed: self.speed,
        };
        if state != self.told || self.told_at.elapsed() > BETWEEN_STATES {
            (self.told, self.told_at) = (state, Instant::now());
            self.tell_all(&FromServer::State(state));
        }
        let ticks = if self.paused {
            0
        } else {
            TICKS_PER_TURN * self.speed
        };
        let nothing = ticks == 0 && self.pending.is_empty();
        if nothing || behind.is_none_or(|n| n >= MOST_AHEAD) || self.log.len() > MOST_LOGGED {
            return;
        }
        self.pending_bytes = 0;
        let turn = FromServer::Turn(Turn {
            ticks,
            orders: std::mem::take(&mut self.pending),
        });
        self.turns.push(self.log.len());
        self.log.extend(turn.to_frame());
        self.tell_all(&turn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    type Inbox = Receiver<Arc<[u8]>>;

    fn guest(key: u64) -> Guest {
        Guest {
            rules: 1,
            key,
            game: 0,
            have: 0,
        }
    }

    fn join(room: &mut Room, id: u64, guest: &Guest) -> (Result<usize, &'static str>, Inbox) {
        let (out, inbox) = channel();
        (room.join(guest, Connection { id, out }), inbox)
    }

    /// Everything that arrived, message by message.
    fn read(inbox: &Inbox) -> Vec<FromServer> {
        let bytes: Vec<u8> = inbox.try_iter().flat_map(|b| b.to_vec()).collect();
        let mut bytes = &bytes[..];
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let frame = crate::read_frame(&mut bytes).unwrap();
            out.push(FromServer::read(&frame).unwrap());
        }
        out
    }

    fn turns(messages: Vec<FromServer>) -> Vec<Turn> {
        let turn = |m| match m {
            FromServer::Turn(turn) => Some(turn),
            _ => None,
        };
        messages.into_iter().filter_map(turn).collect()
    }

    #[test]
    fn a_game_begins_once_two_have_come() {
        let mut room = Room::new(1);
        let (seat, blue) = join(&mut room, 1, &guest(10));
        assert_eq!(seat, Ok(0));
        room.tick();
        assert_eq!(turns(read(&blue)), []);
        let (seat, red) = join(&mut room, 2, &guest(20));
        assert_eq!(seat, Ok(1));
        room.order(1, vec![7]);
        room.tick();
        let first = Turn {
            ticks: TICKS_PER_TURN,
            orders: vec![(1, vec![7])],
        };
        assert_eq!(turns(read(&blue)), std::slice::from_ref(&first));
        assert_eq!(turns(read(&red)), [first]);
        assert!(join(&mut room, 3, &guest(30)).0.is_err());
    }

    #[test]
    fn it_waits_for_whoever_is_slow_or_gone() {
        let mut room = Room::new(1);
        let (_, blue) = join(&mut room, 1, &guest(10));
        let (_, _red) = join(&mut room, 2, &guest(20));
        for _ in 0..100 {
            room.tick();
        }
        assert_eq!(turns(read(&blue)).len(), MOST_AHEAD);
        let game = room.game;
        room.played(0, game, 30);
        room.tick();
        assert_eq!(turns(read(&blue)), []);
        room.played(1, game, 10);
        for _ in 0..100 {
            room.tick();
        }
        assert_eq!(turns(read(&blue)).len(), 10);
        room.played(0, game, 40);
        room.played(1, game, 40);
        room.leave(2);
        room.tick();
        assert_eq!(turns(read(&blue)), []);
        assert!(room.told.waiting);
    }

    #[test]
    fn whoever_returns_gets_what_they_missed() {
        let mut room = Room::new(1);
        let (_, blue) = join(&mut room, 1, &guest(10));
        let (_, red) = join(&mut room, 2, &guest(20));
        for n in 0..5 {
            room.order(0, vec![n]);
            room.tick();
        }
        let all = turns(read(&blue));
        assert_eq!(turns(read(&red)), all);
        // The same program again, with its first three turns.
        let back = Guest {
            game: room.game,
            have: 3,
            ..guest(20)
        };
        let (seat, red) = join(&mut room, 3, &back);
        assert_eq!(seat, Ok(1));
        assert_eq!(turns(read(&red)), all[3..]);
        // The old connection only now turns out to be closed.
        room.leave(2);
        assert_eq!(room.seat_of(3), Some(1));
        // A program that was started again has nothing yet.
        room.leave(3);
        let (seat, red) = join(&mut room, 4, &guest(99));
        assert_eq!(seat, Ok(1));
        assert_eq!(turns(read(&red)), all);
    }

    #[test]
    fn painting_goes_on_during_a_pause() {
        let mut room = Room::new(1);
        let (_, blue) = join(&mut room, 1, &guest(10));
        let (_, _red) = join(&mut room, 2, &guest(20));
        room.pause(true);
        room.tick();
        assert_eq!(turns(read(&blue)), []);
        room.order(0, vec![1]);
        room.tick();
        let turn = Turn {
            ticks: 0,
            orders: vec![(0, vec![1])],
        };
        assert_eq!(turns(read(&blue)), [turn]);
    }

    #[test]
    fn games_that_differ_are_noticed_and_replaced() {
        let mut room = Room::new(1);
        let (_, blue) = join(&mut room, 1, &guest(10));
        let (_, _red) = join(&mut room, 2, &guest(20));
        room.tick();
        let game = room.game;
        room.check(game, 1, 5);
        room.check(game, 1, 5);
        assert!(!read(&blue).contains(&FromServer::Diverged));
        room.check(game, 0, 5);
        room.check(game, 0, 6);
        assert!(read(&blue).contains(&FromServer::Diverged));
        room.new_game(game);
        let next = room.game;
        assert_ne!(next, game);
        // The other player clicked too, a moment later.
        room.new_game(game);
        assert_eq!(room.game, next);
        assert!(!room.diverged);
    }

    #[test]
    fn other_versions_are_refused() {
        let mut room = Room::new(1);
        let (_, _blue) = join(&mut room, 1, &guest(10));
        let other = Guest {
            rules: 2,
            ..guest(20)
        };
        assert!(join(&mut room, 2, &other).0.is_err());
        room.leave(1);
        assert_eq!(join(&mut room, 3, &other).0, Ok(0));
    }
}
