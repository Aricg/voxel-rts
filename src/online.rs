//! A multiplayer game, from one player's side.
//!
//! Both computers work out the whole game by themselves. What a player orders goes to the server
//! first, which sends it back to both as part of a turn, so that both follow it at the same step.
//! After a break the server sends the turns that were missed, and a program that was started again
//! gets all of them.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::net::{IpAddr, Shutdown, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use voxel_relay::{
    FromServer, PROTOCOL, PUBLIC_PORT, State, TICKS_PER_TURN, ToServer, Turn, ask, read_frame,
};

use bevy::platform::cell::SyncCell;

use crate::sim::{Order, STEP, Settlement, TeamId};

/// The room for those who do not name one.
pub const ROOM: &str = "main";
/// How long to try to reach the server, and how long it may stay silent.
const PATIENCE: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(10);
const BETWEEN_TRIES: Duration = Duration::from_secs(1);
const BETWEEN_PINGS: Duration = Duration::from_secs(2);
/// How often the two computers compare notes, in turns.
const BETWEEN_CHECKS: u32 = 50;
/// With more turns than this in hand the game runs a little faster, and with many more as fast as it
/// can.
const COMFORTABLE: f32 = 2.5;
const FAR_BEHIND: f32 = 10.0;
const HASTE: f32 = 1.25;

/// The same for two programs only if they play exactly alike.
fn rules() -> u64 {
    env!("RULES").parse().expect("build.rs sets a number")
}

enum News {
    From(FromServer),
    /// The connection broke. The link is trying again.
    Lost,
}

/// What it takes to introduce ourselves again after the connection broke.
struct Caller {
    /// The server's name and path as they were typed, and the name with a port.
    host: String,
    path: String,
    address: String,
    room: String,
    key: u64,
    game: u64,
    /// Turns of that game received so far.
    have: u32,
}

impl Caller {
    fn call(&self) -> Result<TcpStream, String> {
        let error = |why: std::io::Error| format!("Cannot reach {}: {why}", self.address);
        let mut last = format!("Cannot find {}", self.address);
        for address in self.address.to_socket_addrs().map_err(error)? {
            match TcpStream::connect_timeout(&address, PATIENCE) {
                Ok(stream) => return self.greet(stream).map_err(error),
                Err(why) => last = error(why),
            }
        }
        Err(last)
    }

    fn greet(&self, mut stream: TcpStream) -> std::io::Result<TcpStream> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(SILENCE))?;
        stream.set_write_timeout(Some(SILENCE))?;
        ask(&mut stream, &self.host, &self.path)?;
        let hello = ToServer::Hello {
            protocol: PROTOCOL,
            rules: rules(),
            key: self.key,
            game: self.game,
            have: self.have,
            room: self.room.clone(),
        };
        stream.write_all(&hello.to_frame())?;
        Ok(stream)
    }

    /// Passes on what the server sends until the connection breaks. Returns whether to call again.
    fn listen(&mut self, stream: &mut TcpStream, news: &Sender<News>) -> bool {
        while let Ok(frame) = read_frame(stream) {
            let Some(message) = FromServer::read(&frame) else {
                break;
            };
            match &message {
                FromServer::Start { game, .. } if *game != self.game => {
                    (self.game, self.have) = (*game, 0);
                }
                FromServer::Turn(_) => self.have += 1,
                _ => {}
            }
            let refused = matches!(message, FromServer::Refused(_));
            if news.send(News::From(message)).is_err() || refused {
                return false;
            }
        }
        true
    }
}

/// Sends messages until the connection breaks. Returns whether to call again.
fn talk(
    mut stream: TcpStream,
    orders: &Receiver<ToServer>,
    listener: &thread::JoinHandle<()>,
) -> bool {
    let mut pinged = Instant::now();
    while !listener.is_finished() {
        let message = match orders.recv_timeout(Duration::from_millis(100)) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) if pinged.elapsed() < BETWEEN_PINGS => continue,
            Err(RecvTimeoutError::Timeout) => {
                pinged = Instant::now();
                ToServer::Ping
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = stream.shutdown(Shutdown::Both);
                return false;
            }
        };
        if stream.write_all(&message.to_frame()).is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    true
}

/// Keeps a connection going, and calls again whenever it breaks.
fn keep_in_touch(
    mut caller: Caller,
    mut stream: TcpStream,
    orders: &Receiver<ToServer>,
    news: &Sender<News>,
) {
    loop {
        let Ok(mut ear) = stream.try_clone() else {
            return;
        };
        let (done, again) = channel();
        let to = news.clone();
        let listener = thread::spawn(move || {
            let call_again = caller.listen(&mut ear, &to);
            let _ = done.send((caller, call_again));
        });
        let wanted = talk(stream, orders, &listener);
        let Ok((back, call_again)) = again.recv() else {
            return;
        };
        caller = back;
        if !wanted || !call_again || news.send(News::Lost).is_err() {
            return;
        }
        stream = loop {
            thread::sleep(BETWEEN_TRIES);
            // Whatever was ordered in the meantime is dropped. The game stands still anyway.
            loop {
                match orders.try_recv() {
                    Ok(_) => {}
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }
            if let Ok(stream) = caller.call() {
                break stream;
            }
        };
    }
}

/// One player's part in a multiplayer game.
pub struct Session {
    /// The town this player leads.
    pub seat: TeamId,
    pub state: State,
    /// The connection is broken, and being restored.
    pub lost: bool,
    /// The two computers do not agree any more.
    pub diverged: bool,
    /// Why the server does not let us play.
    pub refused: Option<String>,
    game: u64,
    orders: Sender<ToServer>,
    news: SyncCell<Receiver<News>>,
    turns: VecDeque<Turn>,
    /// Steps left in the turn that is being played.
    left: u8,
    in_turn: bool,
    played: u32,
}

impl Session {
    /// Takes a seat in a room, and says which map to play on.
    pub fn join(address: &str, room: &str) -> Result<(Self, u64), String> {
        let (server, path) = address.split_at(address.find('/').unwrap_or(address.len()));
        let (host, port) = server
            .rsplit_once(':')
            .filter(|(host, _)| !host.contains(':') || host.ends_with(']'))
            .and_then(|(host, port)| Some((host, port.parse().ok()?)))
            .unwrap_or((server, PUBLIC_PORT));
        // Nginx answers only to the name, and a server may shut out whoever comes without it.
        let bare = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
        if bare && port == PUBLIC_PORT {
            return Err(format!("Join by the server's host name, not {host}"));
        }
        let caller = Caller {
            host: host.into(),
            path: if path.is_empty() { "/" } else { path }.into(),
            address: format!("{host}:{port}"),
            room: room.into(),
            key: RandomState::new().hash_one(Instant::now()),
            game: 0,
            have: 0,
        };
        let stream = caller.call()?;
        let (orders, to_send) = channel();
        let (tell, news) = channel();
        thread::spawn(move || keep_in_touch(caller, stream, &to_send, &tell));
        let (game, seed, seat) = match news.recv_timeout(SILENCE) {
            Ok(News::From(FromServer::Start { game, seed, seat })) => (game, seed, seat),
            Ok(News::From(FromServer::Refused(why))) => return Err(why),
            _ => return Err("The server does not answer".into()),
        };
        let session = Self {
            seat: seat.into(),
            state: State {
                waiting: true,
                paused: false,
                speed: 1,
            },
            lost: false,
            diverged: false,
            refused: None,
            game,
            orders,
            news: SyncCell::new(news),
            turns: VecDeque::new(),
            left: 0,
            in_turn: false,
            played: 0,
        };
        Ok((session, seed))
    }

    fn send(&self, message: ToServer) {
        // If the thread at the other end is gone, `refused` already says why.
        let _ = self.orders.send(message);
    }

    pub fn order(&self, order: Order) {
        self.send(ToServer::Order(order.to_bytes()));
    }

    pub fn pause(&self, on: bool) {
        self.send(ToServer::Pause(on));
    }

    pub fn set_speed(&self, speed: u32) {
        self.send(ToServer::Speed(speed as u8));
    }

    /// Asks for a new map for both players.
    pub fn new_game(&self) {
        self.send(ToServer::NewGame { game: self.game });
    }

    /// Takes in what has arrived. If a new game has begun, says which map it is on, and leaves the
    /// rest for the next call.
    pub fn receive(&mut self) -> Option<u64> {
        while let Ok(news) = self.news.get().try_recv() {
            let message = match news {
                News::From(message) => message,
                News::Lost => {
                    self.lost = true;
                    continue;
                }
            };
            self.lost = false;
            match message {
                FromServer::Start { game, seed, seat } => {
                    self.seat = seat.into();
                    if game != self.game {
                        self.game = game;
                        self.turns.clear();
                        (self.left, self.in_turn, self.played) = (0, false, 0);
                        self.diverged = false;
                        return Some(seed);
                    }
                }
                FromServer::Turn(turn) => self.turns.push_back(turn),
                FromServer::State(state) => self.state = state,
                FromServer::Diverged => self.diverged = true,
                FromServer::Refused(why) => self.refused = Some(why),
            }
        }
        None
    }

    fn end_turn(&mut self, town: &Settlement) {
        self.in_turn = false;
        self.played += 1;
        let (game, turns) = (self.game, self.played);
        self.send(ToServer::Played { game, turns });
        if turns.is_multiple_of(BETWEEN_CHECKS) {
            let sum = town.checksum();
            self.send(ToServer::Check { game, turns, sum });
        }
    }

    /// Follows the orders that come before the next step. Returns whether there is a next step.
    fn prepare(&mut self, town: &mut Settlement) -> bool {
        while self.left == 0 {
            if self.in_turn {
                self.end_turn(town);
            }
            let Some(turn) = self.turns.pop_front() else {
                return false;
            };
            (self.left, self.in_turn) = (turn.ticks, true);
            for (seat, order) in turn.orders {
                // Both computers skip the same nonsense.
                if let Some(order) = Order::from_bytes(&order) {
                    town.obey(seat.into(), order);
                }
            }
            if turn.ticks == 0 {
                // What is painted during a pause shows at once.
                town.catch_up(1.0);
            }
        }
        true
    }

    /// Turns in hand that are still to be played, at the present speed.
    fn backlog(&self) -> f32 {
        let ahead: u32 = self.turns.iter().map(|t| u32::from(t.ticks)).sum();
        let per_turn = u32::from(TICKS_PER_TURN) * u32::from(self.state.speed.max(1));
        (ahead + u32::from(self.left)) as f32 / per_turn as f32
    }

    /// Plays on for some real time, as far as the turns in hand allow. `owed` is how far the clock is
    /// into the next step, in game time. Returns the number of steps taken.
    pub fn play(&mut self, town: &mut Settlement, seconds: f32, owed: &mut f32) -> u32 {
        let begun = Instant::now();
        // Leaves time for drawing, but not much when frames are rare, as in a hidden window.
        let budget = (seconds * 0.5).max(0.025);
        let backlog = self.backlog();
        let haste = if backlog > COMFORTABLE { HASTE } else { 1.0 };
        *owed += seconds.min(1.0) * f32::from(self.state.speed) * haste;
        let mut steps = 0;
        while self.prepare(town) {
            let hurry = backlog > FAR_BEHIND;
            if (*owed < STEP && !hurry) || begun.elapsed().as_secs_f32() > budget {
                break;
            }
            town.tick();
            self.left -= 1;
            *owed = (*owed - STEP).max(0.0);
            steps += 1;
        }
        // Without turns the game stands still, so no time builds up.
        *owed = owed.min(STEP);
        steps
    }
}
