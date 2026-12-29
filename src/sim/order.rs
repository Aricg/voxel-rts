//! What a person can tell a town to do. In a multiplayer game these are all that travels between the
//! computers, and each of them then works out the same game from the same orders.

use bevy::math::{IVec2, ivec2};

use super::plan::{Tool, stroke};
use super::world::in_map;
use super::{Settlement, TeamId};

const TOOLS: [Tool; 8] = [
    Tool::Path,
    Tool::Home,
    Tool::Yard,
    Tool::Farm,
    Tool::Wall,
    Tool::Fire,
    Tool::Erase,
    Tool::Rally,
];
/// The widest brush there is.
pub const WIDEST: i32 = 21;
const MOST_PEOPLE: u32 = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Drags a brush in a straight line.
    Paint {
        tool: Tool,
        from: IVec2,
        to: IVec2,
        size: i32,
    },
    /// Drags the eraser, but takes off only red paint.
    EraseRally {
        from: IVec2,
        to: IVec2,
        size: i32,
    },
    /// Percentage of the town's people who are soldiers.
    Soldiers(u32),
    Aggression(u32),
    /// Whether the town grows by itself.
    Growing(bool),
    /// How often and how strongly the computer attacks.
    Attacks(u32),
    /// The most people in each town.
    Cap(u32),
    /// Whether fires break out by accident.
    Accidents(bool),
}

impl Order {
    pub fn to_bytes(self) -> Vec<u8> {
        let line = |kind: u8, tool: u8, from: IVec2, to: IVec2, size: i32| {
            let mut out = vec![kind, tool, size as u8];
            for n in [from.x, from.y, to.x, to.y] {
                out.extend((n as i16).to_le_bytes());
            }
            out
        };
        let number = |kind: u8, n: u32| {
            let mut out = vec![kind];
            out.extend(n.to_le_bytes());
            out
        };
        match self {
            Self::Paint {
                tool,
                from,
                to,
                size,
            } => line(0, tool as u8, from, to, size),
            Self::EraseRally { from, to, size } => line(1, 0, from, to, size),
            Self::Soldiers(n) => number(2, n),
            Self::Aggression(n) => number(3, n),
            Self::Growing(on) => number(4, on.into()),
            Self::Attacks(n) => number(5, n),
            Self::Cap(n) => number(6, n),
            Self::Accidents(on) => number(7, on.into()),
        }
    }

    /// Reads what came from another computer. `None` if no game could have sent it.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (&kind, rest) = bytes.split_first()?;
        if kind <= 1 {
            let &[tool, size, ref ends @ ..] = rest else {
                return None;
            };
            let ends: [u8; 8] = ends.try_into().ok()?;
            let n = |i: usize| i32::from(i16::from_le_bytes([ends[i * 2], ends[i * 2 + 1]]));
            let (from, to, size) = (ivec2(n(0), n(1)), ivec2(n(2), n(3)), i32::from(size));
            if !in_map(from) || !in_map(to) || !(1..=WIDEST).contains(&size) {
                return None;
            }
            let tool = *TOOLS.get(usize::from(tool))?;
            return Some(if kind == 0 {
                Self::Paint {
                    tool,
                    from,
                    to,
                    size,
                }
            } else {
                Self::EraseRally { from, to, size }
            });
        }
        let n = u32::from_le_bytes(rest.try_into().ok()?);
        match kind {
            2 if n <= 100 => Some(Self::Soldiers(n)),
            3 if n <= 100 => Some(Self::Aggression(n)),
            4 if n <= 1 => Some(Self::Growing(n == 1)),
            5 if n <= 100 => Some(Self::Attacks(n)),
            6 if n <= MOST_PEOPLE => Some(Self::Cap(n)),
            7 if n <= 1 => Some(Self::Accidents(n == 1)),
            _ => None,
        }
    }
}

impl Settlement {
    /// Does what the leader of a town says.
    pub fn obey(&mut self, team: TeamId, order: Order) {
        match order {
            Order::Paint {
                tool,
                from,
                to,
                size,
            } => {
                for c in stroke(from, to) {
                    self.paint(team, tool, c, size);
                }
            }
            Order::EraseRally { from, to, size } => {
                for c in stroke(from, to) {
                    self.erase_rally(team, c, size);
                }
            }
            Order::Soldiers(percent) => self.teams[team].soldier_share = percent,
            Order::Aggression(voxels) => self.teams[team].aggression = voxels,
            Order::Growing(on) => self.teams[team].growing = on,
            Order::Attacks(percent) => self.attacks = percent,
            Order::Cap(people) => self.villager_cap = people as usize,
            Order::Accidents(on) => self.fires.accidents = on,
        }
    }

    /// A number that is almost certainly different if anything in two games is. It leaves out the
    /// voxels, because whoever builds them differently soon also walks differently.
    pub fn checksum(&self) -> u64 {
        let mut sum = 0xCBF2_9CE4_8422_2325u64;
        let mut mix = |n: u64| sum = (sum ^ n).wrapping_mul(0x0100_0000_01B3).rotate_left(29);
        mix(self.rng.state());
        mix(self.revision);
        mix(self.elapsed.to_bits().into());
        mix(self.work_left() as u64);
        mix(self.touched.len() as u64);
        for team in &self.teams {
            let stock = team.stock;
            for n in [stock.wood, stock.stone, stock.food, team.lost] {
                mix(n.into());
            }
            mix(team.rally.len() as u64);
        }
        for v in &self.villagers {
            mix(v.id.into());
            for n in [v.pos.x, v.pos.y, v.pos.z] {
                mix(n.to_bits().into());
            }
            mix(v.edits.len() as u64);
        }
        for d in &self.world.deposits {
            mix(d.loads.into());
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_survive_the_trip() {
        let (from, to) = (ivec2(3, 500), ivec2(511, 0));
        let paint = |tool| Order::Paint {
            tool,
            from,
            to,
            size: 21,
        };
        let others = [
            Order::EraseRally { from, to, size: 5 },
            Order::Soldiers(35),
            Order::Aggression(100),
            Order::Growing(true),
            Order::Attacks(0),
            Order::Cap(2000),
            Order::Accidents(false),
        ];
        for order in TOOLS.map(paint).into_iter().chain(others) {
            assert_eq!(Order::from_bytes(&order.to_bytes()), Some(order));
        }
    }

    #[test]
    fn nonsense_is_refused() {
        let outside = Order::Paint {
            tool: Tool::Home,
            from: ivec2(-1, 0),
            to: ivec2(9, 9),
            size: 3,
        };
        let wide = Order::EraseRally {
            from: ivec2(5, 5),
            to: ivec2(9, 9),
            size: 200,
        };
        for bytes in [
            vec![],
            vec![0],
            vec![2, 1],
            vec![9, 0, 0, 0, 0],
            Order::Soldiers(101).to_bytes(),
            outside.to_bytes(),
            wide.to_bytes(),
        ] {
            assert_eq!(Order::from_bytes(&bytes), None, "{bytes:?}");
        }
    }
}
