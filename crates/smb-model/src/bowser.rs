//! Observed live Bowser walking, jumping and attack clocks ($D07F-$D1BB).
//! The linked rear body has its own retained page bytes and contact latch.
//! Fireball defeats and the axe's bridge-collapse sequence are outside this law.

use crate::{hammer_bro::Actor, motion::mover_y};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub front: u8,
    pub rear: u8,
    pub world: u8,
    pub hard: bool,
    pub animation: u8,
    pub animation_timer: u8,
    pub speed: u8,
    pub home: u8,
    pub range: u8,
    pub flame_cycle: u8,
    pub flame_timer: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub counter: u8,
    pub random: u8,
    pub player_x: u16,
    pub frozen: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub hammer_request: bool,
    pub flame_request: bool,
}

impl State {
    pub fn read(peek: &impl Fn(u16) -> u8) -> Option<Self> {
        let front = peek(0x368);
        let rear = peek(0x6cf);
        if front >= 5
            || rear >= 5
            || front == rear
            || peek(0x16 + u16::from(front)) != 0x2d
            || peek(0x1e + u16::from(front)) != 0
            || peek(0xf + u16::from(front)) != 1
            || peek(0xf + u16::from(rear)) != 0x80 | front
        {
            return None;
        }
        Some(Self {
            front,
            rear,
            world: peek(0x75f),
            hard: peek(0x6cc) != 0,
            animation: peek(0x363),
            animation_timer: peek(0x364),
            speed: peek(0x365),
            home: peek(0x366),
            range: peek(0x6dc),
            flame_cycle: peek(0x367),
            flame_timer: peek(0x790),
        })
    }

    /// $0790 shares the fast NMI timer bank with the caller's jump timer.
    pub fn tick(&mut self, frozen: bool) {
        if !frozen {
            self.flame_timer = self.flame_timer.saturating_sub(1);
        }
    }

    /// Runs after the NMI timer/RNG update, before either contact rectangle.
    /// Flame requests still need the ordinary spawn allocator and an observation.
    pub fn step(&mut self, actor: &mut Actor, jump_timer: &mut u8, ctx: Context) -> Events {
        let mut event = Events::default();
        if !ctx.frozen {
            if self.animation & 0x80 == 0 {
                self.animation_timer = self.animation_timer.wrapping_sub(1);
                if self.animation_timer == 0 {
                    self.animation_timer = 0x20;
                    self.animation ^= 1;
                }
                if ctx.counter & 15 == 0 {
                    actor.facing = 2;
                }
                let mut skip_walk = false;
                if *jump_timer != 0 && actor.x.wrapping_sub(ctx.player_x) & 0x8000 != 0 {
                    actor.facing = 1;
                    self.speed = 2;
                    *jump_timer = 0x20;
                    self.flame_timer = 0x20;
                    skip_walk = actor.x as u8 >= 0xc8;
                }
                if !skip_walk && ctx.counter & 3 == 0 {
                    if actor.x as u8 == self.home {
                        self.range = interval(ctx.random);
                    }
                    // $D0ED writes only the low X byte, without page carry.
                    let x = (actor.x as u8).wrapping_add(self.speed);
                    actor.x = (actor.x & 0xff00) | u16::from(x);
                    if actor.facing != 1 {
                        let difference = x.wrapping_sub(self.home);
                        let (distance, speed) = if difference & 0x80 != 0 {
                            (difference.wrapping_neg(), 1)
                        } else {
                            (difference, 255)
                        };
                        if distance >= self.range {
                            self.speed = speed;
                        }
                    }
                }
            }
            if *jump_timer == 0 {
                fall(actor);
                event.hammer_request = self.world >= 5 && ctx.counter & 3 == 0;
                if actor.y as u8 >= 0x80 {
                    *jump_timer = interval(ctx.random);
                }
            } else if *jump_timer == 1 {
                actor.y = (actor.y & 0xff00) | u16::from((actor.y as u8).wrapping_sub(1));
                actor.velocity = 0xfe;
                actor.force = 0;
            }
        }
        if (self.world < 5 || self.world == 7) && self.flame_timer == 0 {
            self.flame_timer = 0x20;
            self.animation ^= 0x80;
            if self.animation & 0x80 == 0 {
                const INTERVALS: [u8; 8] = [0xbf, 0x40, 0xbf, 0xbf, 0xbf, 0x40, 0x40, 0xbf];
                self.flame_timer = INTERVALS[usize::from(self.flame_cycle & 7)]
                    .wrapping_sub(if self.hard { 0x10 } else { 0 });
                self.flame_cycle = self.flame_cycle.wrapping_add(1) & 7;
                event.flame_request = true;
            }
        }
        event
    }

    /// $D17E-$D1AD: no carry into either retained page byte.
    pub fn link_rear(&self, front: Actor, rear: &mut Actor) {
        let offset = if front.facing & 1 == 0 { 0x10 } else { 0xf0 };
        rear.x = (rear.x & 0xff00) | u16::from((front.x as u8).wrapping_add(offset));
        rear.y = (rear.y & 0xff00) | u16::from((front.y as u8).wrapping_add(8));
        rear.state = front.state;
        rear.facing = front.facing;
    }
}

fn interval(random: u8) -> u8 {
    [0x21, 0x41, 0x11, 0x31][usize::from(random & 3)]
}

fn fall(actor: &mut Actor) {
    let moved = mover_y(
        actor.y_remainder,
        actor.velocity,
        actor.force,
        actor.y as u8,
        0x0f,
        2,
        false,
        0,
    );
    actor.y = u16::from_be_bytes([
        ((actor.y >> 8) as u8).wrapping_add(moved.page),
        (actor.y as u8).wrapping_add(moved.delta),
    ]);
    actor.y_remainder = moved.remainder;
    actor.velocity = moved.velocity_hi;
    actor.force = moved.velocity_lo;
}
