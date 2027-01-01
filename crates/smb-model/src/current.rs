//! The five observed water-current records and the late player pass at $B7B8.
use crate::motion;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Current {
    pub start: u16,
    pub width: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub water: bool,
    pub records: [Current; 5],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    pub x: u16,
    pub y: u16,
    pub force: i16,
    pub residue: u8,
}

impl State {
    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            water: peek(0x74e) == 0,
            records: std::array::from_fn(|n| {
                let n = n as u16;
                Current {
                    start: u16::from(peek(0x46b + n)) << 8 | u16::from(peek(0x471 + n)),
                    width: peek(0x477 + n),
                }
            }),
        }
    }

    /// After ordinary player movement and enemy contact. A hit selects the
    /// first matching record in descending slot order and spends the vertical
    /// accumulator a second time, with gravity $10 and terminal high byte 1.
    /// The return value is the water area's new $047D selector.
    pub fn step(&self, player: &mut Player, counter: u8, right_open: bool, frozen: bool) -> bool {
        if !self.water || frozen {
            return false;
        }
        let Some(current) = self.records.iter().rev().find(|r| {
            r.start >> 8 != 0
                && player.x.wrapping_sub(r.start) as i16 >= 0
                && r.start
                    .wrapping_add(u16::from(r.width))
                    .wrapping_sub(player.x) as i16
                    >= 0
        }) else {
            return false;
        };
        let center = current.start.wrapping_add(u16::from(current.width >> 1));
        if counter & 1 != 0 {
            if center.wrapping_sub(player.x) as i16 >= 0 {
                if right_open {
                    player.x = player.x.wrapping_add(1);
                }
            } else {
                // $B81A does not consult the west collision mask.
                player.x = player.x.wrapping_sub(1);
            }
        }
        let moved = motion::mover_y(
            player.residue,
            (player.force >> 8) as u8,
            player.force as u8,
            player.y as u8,
            0x10,
            1,
            false,
            0,
        );
        let low = (player.y as u8).wrapping_add(moved.delta);
        let high = ((player.y >> 8) as u8).wrapping_add(moved.page);
        player.y = u16::from(high) << 8 | u16::from(low);
        player.force = i16::from_le_bytes([moved.velocity_lo, moved.velocity_hi]);
        player.residue = moved.remainder;
        true
    }
}
