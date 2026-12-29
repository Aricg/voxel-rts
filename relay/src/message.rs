//! Messages, each sent as its length in four bytes and then its content.

use std::io::{self, Read};

/// Goes up whenever the messages change.
pub const PROTOCOL: u32 = 0x5658_0001;

const MOST_BYTES: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum ToServer {
    /// The first message on every connection.
    Hello {
        protocol: u32,
        /// Which rules the game was built with. Both players need the same.
        rules: u64,
        /// Picked at random by each running game, to recognise it when it connects again.
        key: u64,
        /// The game being played and the turns of it received so far, or zeros.
        game: u64,
        have: u32,
        room: String,
    },
    /// Something for a town to do. The server does not look inside.
    Order(Vec<u8>),
    Pause(bool),
    Speed(u8),
    /// How many turns of a game have been played.
    Played {
        game: u64,
        turns: u32,
    },
    /// A number for the state of a game after so many turns, which should be the same for both.
    Check {
        game: u64,
        turns: u32,
        sum: u64,
    },
    /// Asks for a new map in place of this game.
    NewGame {
        game: u64,
    },
    /// Shows that the connection still works.
    Ping,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FromServer {
    /// The game to play from its beginning, unless it is the one named in the greeting, and which
    /// town to lead. Its turns follow.
    Start {
        game: u64,
        seed: u64,
        seat: u8,
    },
    Turn(Turn),
    State(State),
    /// The two computers no longer agree on what happened.
    Diverged,
    /// The connection is about to be closed for this reason.
    Refused(String),
}

/// Orders to follow, and how many steps of the simulation to take after that.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub ticks: u8,
    pub orders: Vec<(u8, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// Someone is missing or has turns to catch up on, so the game stands still.
    pub waiting: bool,
    pub paused: bool,
    pub speed: u8,
}

struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8) -> Self {
        Self(vec![0, 0, 0, 0, kind])
    }

    fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }

    fn finish(mut self) -> Vec<u8> {
        let length = self.0.len() as u32 - 4;
        self.0[..4].copy_from_slice(&length.to_le_bytes());
        self.0
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array().map(u8::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }

    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.rest().to_vec()).ok()
    }
}

impl ToServer {
    pub fn to_frame(&self) -> Vec<u8> {
        let kind = Writer::new;
        match self {
            Self::Hello {
                protocol,
                rules,
                key,
                game,
                have,
                room,
            } => kind(0)
                .bytes(&protocol.to_le_bytes())
                .bytes(&rules.to_le_bytes())
                .bytes(&key.to_le_bytes())
                .bytes(&game.to_le_bytes())
                .bytes(&have.to_le_bytes())
                .bytes(room.as_bytes()),
            Self::Order(order) => kind(1).bytes(order),
            Self::Pause(on) => kind(2).bytes(&[u8::from(*on)]),
            Self::Speed(speed) => kind(3).bytes(&[*speed]),
            Self::Played { game, turns } => kind(4)
                .bytes(&game.to_le_bytes())
                .bytes(&turns.to_le_bytes()),
            Self::Check { game, turns, sum } => kind(5)
                .bytes(&game.to_le_bytes())
                .bytes(&turns.to_le_bytes())
                .bytes(&sum.to_le_bytes()),
            Self::NewGame { game } => kind(6).bytes(&game.to_le_bytes()),
            Self::Ping => kind(7),
        }
        .finish()
    }

    /// Reads the content of a frame, or nothing if it makes no sense.
    pub fn read(frame: &[u8]) -> Option<Self> {
        let mut r = Reader(frame);
        let message = match r.u8()? {
            0 => Self::Hello {
                protocol: r.u32()?,
                rules: r.u64()?,
                key: r.u64()?,
                game: r.u64()?,
                have: r.u32()?,
                room: r.text()?,
            },
            1 => Self::Order(r.rest().to_vec()),
            2 => Self::Pause(r.bool()?),
            3 => Self::Speed(r.u8()?),
            4 => Self::Played {
                game: r.u64()?,
                turns: r.u32()?,
            },
            5 => Self::Check {
                game: r.u64()?,
                turns: r.u32()?,
                sum: r.u64()?,
            },
            6 => Self::NewGame { game: r.u64()? },
            7 => Self::Ping,
            _ => return None,
        };
        r.0.is_empty().then_some(message)
    }
}

impl FromServer {
    pub fn to_frame(&self) -> Vec<u8> {
        let kind = Writer::new;
        match self {
            Self::Start { game, seed, seat } => kind(0)
                .bytes(&game.to_le_bytes())
                .bytes(&seed.to_le_bytes())
                .bytes(&[*seat]),
            Self::Turn(turn) => {
                let mut out = kind(1).bytes(&[turn.ticks]);
                for (seat, order) in &turn.orders {
                    out = out.bytes(&[*seat]);
                    out = out.bytes(&(order.len() as u32).to_le_bytes()).bytes(order);
                }
                out
            }
            Self::State(s) => kind(2).bytes(&[u8::from(s.waiting), u8::from(s.paused), s.speed]),
            Self::Diverged => kind(3),
            Self::Refused(why) => kind(4).bytes(why.as_bytes()),
        }
        .finish()
    }

    /// Reads the content of a frame, or nothing if it makes no sense.
    pub fn read(frame: &[u8]) -> Option<Self> {
        let mut r = Reader(frame);
        let message = match r.u8()? {
            0 => Self::Start {
                game: r.u64()?,
                seed: r.u64()?,
                seat: r.u8().filter(|seat| *seat < 2)?,
            },
            1 => {
                let mut turn = Turn {
                    ticks: r.u8()?,
                    orders: Vec::new(),
                };
                while !r.0.is_empty() {
                    let seat = r.u8().filter(|seat| *seat < 2)?;
                    let length = r.u32()? as usize;
                    turn.orders.push((seat, r.take(length)?.to_vec()));
                }
                Self::Turn(turn)
            }
            2 => Self::State(State {
                waiting: r.bool()?,
                paused: r.bool()?,
                speed: r.u8()?,
            }),
            3 => Self::Diverged,
            4 => Self::Refused(r.text()?),
            _ => return None,
        };
        r.0.is_empty().then_some(message)
    }
}

/// Waits for the next frame and returns its content.
pub fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MOST_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = vec![0; length];
    from.read_exact(&mut frame)?;
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_trip() {
        let up = [
            ToServer::Hello {
                protocol: PROTOCOL,
                rules: 1,
                key: 2,
                game: 3,
                have: 4,
                room: "über".into(),
            },
            ToServer::Order(vec![1, 2, 3]),
            ToServer::Pause(true),
            ToServer::Speed(5),
            ToServer::Played { game: 3, turns: 9 },
            ToServer::Check {
                game: 3,
                turns: 9,
                sum: u64::MAX,
            },
            ToServer::NewGame { game: 3 },
            ToServer::Ping,
        ];
        for m in up {
            let frame = m.to_frame();
            assert_eq!(
                ToServer::read(&read_frame(&mut &frame[..]).unwrap()),
                Some(m)
            );
        }
        let down = [
            FromServer::Start {
                game: 1,
                seed: 2,
                seat: 1,
            },
            FromServer::Turn(Turn {
                ticks: 3,
                orders: vec![(0, vec![]), (1, vec![7, 8])],
            }),
            FromServer::State(State {
                waiting: true,
                paused: false,
                speed: 2,
            }),
            FromServer::Diverged,
            FromServer::Refused("full".into()),
        ];
        for m in down {
            let frame = m.to_frame();
            assert_eq!(
                FromServer::read(&read_frame(&mut &frame[..]).unwrap()),
                Some(m)
            );
        }
    }

    #[test]
    fn broken_messages_are_refused() {
        assert_eq!(ToServer::read(&[]), None);
        assert_eq!(ToServer::read(&[0, 1]), None);
        assert_eq!(ToServer::read(&[7, 0]), None);
        assert_eq!(FromServer::read(&[1, 3, 0, 255, 255, 255, 255]), None);
        assert!(read_frame(&mut &[255; 8][..]).is_err());
    }
}
