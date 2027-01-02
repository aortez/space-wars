//! Player head contact and the two block slots (`$DC64`, `$BCED`, `$BE70`).
//!
//! Terrain writes are part of the simulated world. A bump leaves `$23` in the
//! collision map until the block returns; a break restores air. Item births are
//! reported to the caller, which must supply their separate object handlers.

use crate::{motion, ring};

pub trait Terrain {
    fn read(&self, x: u16, y: u8) -> Option<u8>;
    fn write(&mut self, x: u16, y: u8, byte: u8) -> bool;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// Physical size `$0754`, independent of the power-up status `$0756`.
    pub small: u8,
    pub ducking: bool,
    pub swimming: bool,
    pub area: u8,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub x: u16,
    pub y: u16,
    pub motion: u8,
    pub velocity: u8,
    pub force: u8,
    pub x_remainder: u8,
    pub y_remainder: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub state: u8,
    pub cell_x: u16,
    pub cell_y: u8,
    pub restore: u8,
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub form: Form,
    pub cooldown: u8,
    pub coin_started: u8,
    pub coin_timer: u8,
    pub next: u8,
    pub blocks: [Block; 2],
    /// The two main blocks followed by their second pairs of fragments.
    pub parts: [Part; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Contact {
    #[default]
    None,
    Unknown,
    Coin,
    Hard,
    Bump,
    Break,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reward {
    PowerUp,
    Vine,
    OneUp,
    Star,
    Coin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub contact: Contact,
    pub velocity: Option<i8>,
    pub coins: u8,
    pub reward: Option<Reward>,
    /// A write to the primary graphics queue prevents restoration this frame.
    pub graphics_busy: bool,
    pub unknown: bool,
}

impl State {
    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        let word = |lo, hi| u16::from(peek(lo)) | (u16::from(peek(hi)) << 8);
        Self {
            form: Form {
                small: peek(0x754),
                ducking: peek(0x714) != 0,
                swimming: peek(0x704) != 0,
                area: peek(0x74e),
                disabled: peek(0x716) != 0 || peek(0x0e) < 4 || peek(0x0e) == 11,
            },
            cooldown: peek(0x784),
            coin_started: peek(0x6bc),
            coin_timer: peek(0x79d),
            next: peek(0x3ee),
            blocks: std::array::from_fn(|n| {
                let n = n as u16;
                Block {
                    state: peek(0x26 + n),
                    cell_x: u16::from(peek(0x3ea + n)) << 8 | u16::from(peek(0x3e6 + n) & 15) << 4,
                    cell_y: peek(0x3e4 + n).wrapping_add(32),
                    restore: peek(0x3e8 + n),
                    ready: peek(0x3ec + n) != 0,
                }
            }),
            parts: std::array::from_fn(|n| {
                let n = n as u16;
                Part {
                    x: word(0x8f + n, 0x76 + n),
                    y: word(0xd7 + n, 0xbe + n),
                    motion: peek(0x60 + n),
                    velocity: peek(0xa8 + n),
                    force: peek(0x43c + n),
                    x_remainder: peek(0x409 + n),
                    y_remainder: peek(0x41f + n),
                }
            }),
        }
    }

    pub fn tick(&mut self, frozen: bool, slow: bool) {
        if !frozen {
            self.cooldown = self.cooldown.saturating_sub(1);
            if slow {
                self.coin_timer = self.coin_timer.saturating_sub(1);
            }
        }
    }

    /// After player movement, before feet and sides. Only the velocity's high
    /// byte is replaced; both the force fraction and position fraction survive.
    pub fn head(&mut self, x: u16, y: u16, velocity: i8, ground: &mut impl Terrain) -> Hit {
        let mut hit = Hit::default();
        let form = self.form;
        if form.disabled || y >> 8 != 1 || y as u8 >= 0xcf {
            return hit;
        }
        if form.small > 1 {
            return Hit {
                contact: Contact::Unknown,
                unknown: true,
                ..hit
            };
        }
        // Small+duck reads the following opcode byte at $DC64. Normally only
        // large Mario ducks, but the physical state is not inferred from power.
        let minimum = [0x20, 0x10, 0xad][usize::from(form.small) + usize::from(form.ducking)];
        if (y as u8) < minimum {
            return hit;
        }
        let offset = if form.small != 0 || form.ducking {
            0x12
        } else if form.swimming {
            2
        } else {
            4
        };
        let px = x.wrapping_add(8);
        let py = (y as u8).wrapping_add(offset);
        let Some(byte) = ground.read(px, py) else {
            return Hit {
                contact: Contact::Unknown,
                unknown: true,
                ..hit
            };
        };
        if byte == 0 {
            return hit;
        }
        if matches!(byte, 0xc2 | 0xc3) {
            hit.contact = Contact::Coin;
            hit.coins = 1;
            hit.unknown = !ground.write(px, py, 0);
            return hit;
        }
        if velocity >= 0 || y & 15 < 4 {
            return hit;
        }
        if byte >= ring::head_t(byte) || form.area == 0 || self.cooldown != 0 {
            return Hit {
                contact: Contact::Hard,
                velocity: Some(1),
                ..hit
            };
        }
        if self.next > 1 {
            return Hit {
                contact: Contact::Unknown,
                unknown: true,
                ..hit
            };
        }
        let n = usize::from(self.next);
        let reward = reward(byte);
        let bump = form.small != 0 || reward.is_some();
        let mut restore = if form.small != 0 { byte } else { 0 };
        if reward.is_some() {
            restore = 0xc4;
            if matches!(byte, 0x58 | 0x5d) {
                if self.coin_started == 0 {
                    self.coin_started = 1;
                    self.coin_timer = 11;
                }
                if self.coin_timer != 0 {
                    restore = byte;
                }
            }
        }
        self.blocks[n] = Block {
            state: if bump { 0x11 } else { 0x12 },
            cell_x: px & !15,
            cell_y: py & !15,
            restore,
            // A reused slot retains its pending flag until the restorer consumes it.
            ready: self.blocks[n].ready,
        };
        let part = &mut self.parts[n];
        part.x = px & !15;
        let block_offset = if form.small != 0 || form.ducking {
            18
        } else {
            4
        };
        part.y = (y & 0xff00) | u16::from((y as u8).wrapping_add(block_offset) & 0xf0);
        hit.unknown = !ground.write(px, py, 0x23);
        hit.graphics_busy = true;
        self.cooldown = 16;
        // $BE1F also removes a coin immediately above the struck block.
        if py & 0xf0 != 0x20 {
            let above = (py & 0xf0).wrapping_sub(16);
            match ground.read(px, above) {
                Some(0xc2) => {
                    hit.coins += 1;
                    hit.unknown |= !ground.write(px, above, 0);
                }
                None => hit.unknown = true,
                _ => {}
            }
        }
        if bump {
            part.motion = 0;
            part.force = 0;
            part.velocity = 0xfe;
            hit.contact = Contact::Bump;
            hit.velocity = Some(0);
            hit.reward = reward;
        } else {
            self.blocks[n].ready = true;
            part.motion = 0xf0;
            part.velocity = 0xfa;
            part.force = 0;
            let fragment_x = part.x;
            let fragment_y = (part.y as u8).wrapping_add(8);
            let other = &mut self.parts[n + 2];
            other.x = fragment_x;
            other.y = (other.y & 0xff00) | u16::from(fragment_y);
            other.motion = 0xf0;
            other.velocity = 0xfc;
            other.force = 0;
            hit.contact = Contact::Break;
            hit.velocity = Some(-2);
        }
        self.next ^= 1;
        hit
    }

    /// `$BED4` precedes the block movers. At most one restoration fits the
    /// primary graphics queue; other producers can defer it via `graphics_busy`.
    pub fn restore(&mut self, ground: &mut impl Terrain, mut graphics_busy: bool) -> bool {
        let mut unknown = false;
        for block in self.blocks.iter_mut().rev() {
            if !graphics_busy && block.ready {
                unknown |= !ground.write(block.cell_x, block.cell_y, block.restore);
                block.ready = false;
                graphics_busy = true;
            }
        }
        unknown
    }

    /// `$BE70`, after ordinary enemies and before miscellaneous objects. These
    /// movers run during freeze too; the caller must not gate them on that timer.
    pub fn step(&mut self) {
        for n in (0..2).rev() {
            let block = &mut self.blocks[n];
            if block.state == 0 {
                continue;
            }
            let state = block.state & 15;
            move_part(&mut self.parts[n], state != 1);
            if state == 1 {
                if self.parts[n].y & 15 < 5 {
                    block.ready = true;
                    block.state = 0;
                } else {
                    block.state = state;
                }
            } else {
                move_part(&mut self.parts[n + 2], true);
                if self.parts[n].y >> 8 != 0 {
                    if self.parts[n + 2].y as u8 > 0xf0 {
                        self.parts[n + 2].y = (self.parts[n + 2].y & 0xff00) | 0xf0;
                    }
                    block.state = if self.parts[n].y as u8 >= 0xf0 {
                        0
                    } else {
                        state
                    };
                } else {
                    block.state = state;
                }
            }
        }
    }
}

fn reward(byte: u8) -> Option<Reward> {
    Some(match byte {
        0xc1 | 0x55 | 0x5a => Reward::PowerUp,
        0x56 | 0x5b => Reward::Vine,
        0x57 | 0x5c => Reward::OneUp,
        0x60 | 0x59 | 0x5e => Reward::Star,
        0xc0 | 0x5f | 0x58 | 0x5d => Reward::Coin,
        _ => return None,
    })
}

fn move_part(part: &mut Part, horizontal: bool) {
    let step = motion::mover_y(
        part.y_remainder,
        part.velocity,
        part.force,
        part.y as u8,
        0x50,
        8,
        false,
        0,
    );
    part.y = (u16::from(((part.y >> 8) as u8).wrapping_add(step.page)) << 8)
        | u16::from((part.y as u8).wrapping_add(step.delta));
    part.velocity = step.velocity_hi;
    part.force = step.velocity_lo;
    part.y_remainder = step.remainder;
    if horizontal {
        let step = motion::mover_x(part.x as u8, part.x_remainder, part.motion);
        part.x =
            u16::from(((part.x >> 8) as u8).wrapping_add(step.page)) << 8 | u16::from(step.x_lo);
        part.x_remainder = step.remainder;
    }
}
