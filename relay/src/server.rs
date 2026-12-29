//! Listens for players and keeps the rooms they meet in.

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::message::{FromServer, PROTOCOL, ToServer, read_frame};
use crate::room::{Connection, Guest, Room};
use crate::upgrade;

/// Real time between turns, and the steps of the simulation in each of them at normal speed. The game
/// takes 30 steps a second.
pub const TURN: Duration = Duration::from_millis(100);
pub const TICKS_PER_TURN: u8 = 3;

const MOST_CONNECTIONS: usize = 64;
const MOST_ROOMS: usize = 32;
const LONGEST_NAME: usize = 64;
/// How long a game waits after both players have left.
const KEPT: Duration = Duration::from_secs(60 * 60);
/// How long somebody may take to introduce themselves, and how long they may stay silent later.
const GREETING: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Hall {
    rooms: Mutex<HashMap<String, Room>>,
    connections: AtomicUsize,
    next_id: AtomicU64,
    closed: AtomicBool,
}

impl Hall {
    fn rooms(&self) -> MutexGuard<'_, HashMap<String, Room>> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running server. It stops when this is dropped.
pub struct Server {
    hall: Arc<Hall>,
    address: SocketAddr,
}

impl Server {
    pub fn start(listener: TcpListener) -> io::Result<Self> {
        let address = listener.local_addr()?;
        let hall = Arc::new(Hall::default());
        let clock = hall.clone();
        thread::spawn(move || keep_time(&clock));
        let door = hall.clone();
        thread::spawn(move || welcome(&door, &listener));
        Ok(Self { hall, address })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Hangs up on everyone, to test what happens when connections break.
    #[doc(hidden)]
    pub fn hang_up(&self) {
        for room in self.hall.rooms().values_mut() {
            for id in 0..self.hall.next_id.load(SeqCst) {
                room.leave(id);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.hall.closed.store(true, SeqCst);
        self.hall.rooms().clear();
        // Wakes up the thread that waits for the next player.
        let _ = TcpStream::connect(self.address);
    }
}

fn keep_time(hall: &Hall) {
    let mut next = Instant::now();
    while !hall.closed.load(SeqCst) {
        let mut rooms = hall.rooms();
        rooms.retain(|name, room| {
            let keep = room.empty_for() < KEPT;
            if !keep {
                println!("{name}: closed");
            }
            keep
        });
        rooms.values_mut().for_each(Room::tick);
        drop(rooms);
        next += TURN;
        let now = Instant::now();
        // After the computer was asleep, go on from here.
        next = next.max(now);
        thread::sleep(next - now);
    }
}

fn welcome(hall: &Arc<Hall>, listener: &TcpListener) {
    for stream in listener.incoming() {
        if hall.closed.load(SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            // Out of file handles, most likely.
            thread::sleep(TURN);
            continue;
        };
        if hall.connections.fetch_add(1, SeqCst) >= MOST_CONNECTIONS {
            hall.connections.fetch_sub(1, SeqCst);
            continue;
        }
        let hall = hall.clone();
        thread::spawn(move || {
            // An error only means that this player is gone.
            let _ = serve(&hall, stream);
            hall.connections.fetch_sub(1, SeqCst);
        });
    }
}

/// Sends what is meant for one player, until nothing more will come.
fn write_all(mut stream: TcpStream, inbox: &Receiver<Arc<[u8]>>) {
    for bytes in inbox {
        if stream.write_all(&bytes).is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn serve(hall: &Hall, mut stream: TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(GREETING))?;
    stream.set_write_timeout(Some(SILENCE))?;
    if !upgrade::answer(&mut stream)? {
        return Ok(());
    }
    let hello = ToServer::read(&read_frame(&mut stream)?);
    let Some(ToServer::Hello {
        protocol,
        rules,
        key,
        game,
        have,
        room: name,
    }) = hello
    else {
        return Ok(());
    };
    let refuse = |mut stream: &TcpStream, why: &str| {
        stream.write_all(&FromServer::Refused(why.into()).to_frame())
    };
    if protocol != PROTOCOL {
        return refuse(&stream, "The server has a different version");
    }
    if name.is_empty() || name.len() > LONGEST_NAME || name.chars().any(char::is_control) {
        return refuse(&stream, "The room needs another name");
    }
    stream.set_read_timeout(Some(SILENCE))?;
    let id = hall.next_id.fetch_add(1, SeqCst);
    let (out, inbox) = channel();
    let seat = {
        let mut rooms = hall.rooms();
        if !rooms.contains_key(&name) && rooms.len() >= MOST_ROOMS {
            // Make room by giving up the game that has been left alone for longest.
            let left = rooms.iter().filter(|(_, r)| r.is_empty());
            let oldest = left.max_by_key(|(_, r)| r.empty_for());
            let Some(oldest) = oldest.map(|(name, _)| name.clone()) else {
                drop(rooms);
                return refuse(&stream, "The server is full");
            };
            rooms.remove(&oldest);
        }
        let room = rooms
            .entry(name.clone())
            .or_insert_with(|| Room::new(rules));
        let guest = Guest {
            rules,
            key,
            game,
            have: have as usize,
        };
        room.join(&guest, Connection { id, out })
    };
    let seat = match seat {
        Ok(seat) => ["blue", "red"][seat],
        Err(why) => return refuse(&stream, why),
    };
    println!("{name}: {seat} joined");
    let writer = stream.try_clone()?;
    thread::spawn(move || write_all(writer, &inbox));
    while let Ok(frame) = read_frame(&mut stream) {
        let Some(message) = ToServer::read(&frame) else {
            break;
        };
        let mut rooms = hall.rooms();
        let Some(room) = rooms.get_mut(&name) else {
            break;
        };
        let Some(seat) = room.seat_of(id) else { break };
        match message {
            ToServer::Hello { .. } => break,
            ToServer::Order(order) => room.order(seat, order),
            ToServer::Pause(on) => room.pause(on),
            ToServer::Speed(speed) => room.set_speed(speed),
            ToServer::Played { game, turns } => room.played(seat, game, turns),
            ToServer::Check { game, turns, sum } => room.check(game, turns, sum),
            ToServer::NewGame { game } => room.new_game(game),
            ToServer::Ping => {}
        }
    }
    if let Some(room) = hall.rooms().get_mut(&name) {
        room.leave(id);
    }
    println!("{name}: {seat} left");
    Ok(())
}
