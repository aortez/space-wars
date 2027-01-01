//! Hammer Bro terrain, decisions and motion (`$DFC1`, `$C9D8`).
//!
//! Terrain runs after the collision box is built and before player contact.
//! The normal handler follows contact, unless damage has frozen the game.
//! A wall jump also runs the motion tail inside the terrain call. The caller
//! owns that ordering, slot removal, and interactions with other enemies.

use crate::{motion, projectile};

pub const SLOTS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub jump_countdown: u8,
    pub throw_countdown: u8,
    pub walk_timer: u8,
}

/// Handler state for all five slots, including values retained while inactive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub slots: [Memory; SLOTS],
    /// $078A..$078F, shared fast timers for all six enemy slots.
    pub intervals: [u8; 6],
    /// `$07A7..$07AD`, rotated together by the NMI before gameplay.
    pub random: [u8; 7],
    /// `$06CC`: 0 or 1 selects the throw and initial walk intervals.
    pub tier: u8,
    pub hard: bool,
    /// `$0014/$0015`; the throw allocator also checks these nonordinary slots.
    pub reserved_active: [bool; 2],
}

/// The common object bytes. Callers can borrow their own body's representation
/// through this value instead of maintaining a second persistent position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actor {
    pub x: u16,
    pub y: u16,
    pub state: u8,
    pub facing: u8,
    pub motion: u8,
    pub x_remainder: u8,
    pub velocity: u8,
    pub force: u8,
    pub y_remainder: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub counter: u8,
    pub player_x: u16,
    /// `$03D1` was computed before terrain changed this body's position.
    pub offscreen: u8,
    /// Active flags for slots 4, 5 and 6, tested by `$BA94`.
    pub active_tail: [bool; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    Skipped,
    Unknown,
    Air,
    Ground,
    WallJump,
    Bumped,
}

impl State {
    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            slots: std::array::from_fn(|n| {
                let n = n as u16;
                Memory {
                    jump_countdown: peek(0x003c + n),
                    throw_countdown: peek(0x03a2 + n),
                    walk_timer: peek(0x0796 + n),
                }
            }),
            intervals: std::array::from_fn(|n| peek(0x078a + n as u16)),
            random: std::array::from_fn(|n| peek(0x07a7 + n as u16)),
            tier: peek(0x06cc),
            hard: peek(0x076a) != 0,
            reserved_active: [peek(0x0014) != 0, peek(0x0015) != 0],
        }
    }

    /// NMI timers and random shift register. `slow` is the interval pulse
    /// returned by [`projectile::Protection::tick`]. Randomness advances even
    /// during a freeze; a paused gameplay frame must not call either clock.
    pub fn tick(&mut self, frozen: bool, slow: bool) {
        if !frozen {
            for timer in &mut self.intervals {
                *timer = timer.saturating_sub(1);
            }
            for slot in &mut self.slots {
                if slow {
                    slot.walk_timer = slot.walk_timer.saturating_sub(1);
                }
            }
        }
        motion::advance_random(&mut self.random);
    }

    /// `$DFC1 -> $E185`. `probe` reads a collision byte at an absolute X and
    /// byte-wrapped screen Y, not a painted tile or a generic solidity answer.
    pub fn terrain(
        &mut self,
        slot: usize,
        actor: &mut Actor,
        context: Context,
        probe: impl Fn(u16, u8) -> Option<u8>,
    ) -> Terrain {
        if actor.state & 0x20 != 0 || (actor.y as u8).wrapping_add(0x3e) < 0x44 {
            return Terrain::Skipped;
        }
        let Some(foot) = probe(actor.x.wrapping_add(8), (actor.y as u8).wrapping_add(24)) else {
            return Terrain::Unknown;
        };
        if foot == 0x23 {
            // `$D795 -> $E01B`: a bumped block flips the body, facing away
            // from Mario. `$E191` then replaces the vertical speed with -4.
            actor.state = (actor.state & 0x10) | 0x22;
            actor.y = (actor.y & 0xff00) | u16::from((actor.y as u8).wrapping_sub(2));
            let west = (actor.x.wrapping_sub(context.player_x) as i16) < 0;
            actor.facing = if west { 2 } else { 1 };
            actor.motion = if west { 0xf0 } else { 0x10 };
            actor.velocity = 0xfc;
            return Terrain::Bumped;
        }
        if foot == 0 || self.intervals[slot] != 0 {
            actor.state |= 1;
            return Terrain::Air;
        }
        actor.state &= 0x88;
        actor.velocity = 0;
        actor.force = 0;
        actor.y = (actor.y & 0xff00) | u16::from(motion::animal_rest_pixel(actor.y as u8));
        if actor.y as u8 >= 0x20 && matches!(actor.facing, 1 | 2) {
            let x = actor.x.wrapping_add(if actor.facing == 1 { 16 } else { 0 });
            let Some(side) = probe(x, (actor.y as u8).wrapping_add(20)) else {
                return Terrain::Unknown;
            };
            if motion::ahead_solid(side) {
                self.jump(slot, actor, 0xfa, 0);
                self.walk(slot, actor, context);
                return Terrain::WallJump;
            }
        }
        Terrain::Ground
    }

    /// `$C9D8`, after contact. A successful throw returns its miscellaneous slot.
    /// Call only on a running, unfrozen frame and a tier of 0 or 1.
    pub fn step(
        &mut self,
        slot: usize,
        actor: &mut Actor,
        context: Context,
        projectiles: &mut projectile::Field,
    ) -> Option<usize> {
        if actor.state & 0x20 != 0 {
            actor.advance(true, actor.motion);
            return None;
        }
        let mut thrown = None;
        if self.slots[slot].jump_countdown != 0 {
            self.slots[slot].jump_countdown -= 1;
            if context.offscreen & 0x0c == 0 {
                if self.slots[slot].throw_countdown == 0 {
                    self.slots[slot].throw_countdown = [0x30, 0x1c][usize::from(self.tier)];
                    thrown = projectiles.throw(slot as u8, self.random[1], context.active_tail);
                    if thrown.is_some() {
                        actor.state |= 8;
                    }
                }
                if thrown.is_none() {
                    self.slots[slot].throw_countdown -= 1;
                }
            }
        } else if actor.state & 7 != 1 {
            let y = actor.y as u8;
            let low_jump = y < 0x80 && (y < 0x70 || self.random[slot + 1] & 1 != 0);
            self.jump(
                slot,
                actor,
                if low_jump { 0xfd } else { 0xfa },
                u8::from(y < 0x70),
            );
        }
        self.walk(slot, actor, context);
        thrown
    }

    fn jump(&mut self, slot: usize, actor: &mut Actor, velocity: u8, choice: u8) {
        actor.velocity = velocity;
        actor.state |= 1;
        let index = if self.tier == 0 {
            0
        } else {
            choice & self.random[slot + 2]
        };
        self.intervals[slot] = [0x20, 0x37][usize::from(index)];
        self.slots[slot].jump_countdown = self.random[slot + 1] | 0xc0;
    }

    /// `$CA58` and the common `$CA77` tail, also reached by a terrain wall jump.
    fn walk(&self, slot: usize, actor: &mut Actor, context: Context) {
        actor.motion = if context.counter & 0x40 == 0 { 4 } else { 0xfc };
        if (actor.x.wrapping_sub(context.player_x) as i16) < 0 {
            actor.facing = 1;
        } else {
            actor.facing = 2;
            if self.slots[slot].walk_timer == 0 {
                actor.motion = 0xf8;
            }
        }
        if motion::animal_declines(actor.state) {
            if self.slots[slot].walk_timer == 0 {
                actor.state = 0;
                actor.facing = (context.counter & 1) + 1;
                let index = usize::from(context.counter & 1) + 2 * usize::from(self.hard);
                actor.motion = [8, 0xf8, 12, 0xf4][index];
            }
            return;
        }
        let motion::Side::Rate(rate) =
            motion::side_plan(0, actor.state, actor.facing, actor.motion)
        else {
            unreachable!("the common moving arm has a rate");
        };
        actor.advance(motion::animal_asks_gravity(actor.state), rate);
    }
}

impl Actor {
    pub fn offscreen(&self, camera: u16) -> u8 {
        projectile::offscreen_bits(self.x, self.y, camera)
    }

    pub(crate) fn advance(&mut self, gravity: bool, rate: u8) {
        if gravity {
            let moved = motion::animal_fall(
                self.state,
                self.velocity,
                self.y_remainder,
                self.force,
                self.y as u8,
            );
            self.y = (u16::from(((self.y >> 8) as u8).wrapping_add(moved.page)) << 8)
                | u16::from((self.y as u8).wrapping_add(moved.delta as u8));
            self.velocity = moved.velocity;
            self.force = moved.force;
            self.y_remainder = moved.y_remainder;
        }
        let moved = motion::mover_x(self.x as u8, self.x_remainder, rate);
        self.x = (u16::from(((self.x >> 8) as u8).wrapping_add(moved.page)) << 8)
            | u16::from(moved.x_lo);
        self.x_remainder = moved.remainder;
    }
}
