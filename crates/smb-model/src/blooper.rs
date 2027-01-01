//! Kind-$07 swimming at $CB89, using the ordinary enemy clock and random byte.

use crate::{hammer_bro::Actor, motion};

#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub slot: u8,
    pub counter: u8,
    pub random: u8,
    pub tier: u8,
    pub player_x: u16,
    pub player_y: u8,
    pub player_direction: u8,
}

/// `velocity` is the swim phase and `force` a whole-pixel rise while alive.
/// Defeat reuses those bytes for the shared $0F-gravity, two-pixel-cap fall.
/// The caller decrements `timer` on the NMI interval pulse before this call.
pub fn step(actor: &mut Actor, timer: &mut u8, ctx: Context) {
    if actor.state & 0x20 != 0 {
        let moved = motion::mover_y(
            actor.y_remainder,
            actor.velocity,
            actor.force,
            actor.y as u8,
            0x0f,
            2,
            false,
            0,
        );
        let page = ((actor.y >> 8) as u8).wrapping_add(moved.page);
        actor.y = u16::from(page) * 256 + u16::from((actor.y as u8).wrapping_add(moved.delta));
        actor.y_remainder = moved.remainder;
        actor.velocity = moved.velocity_hi;
        actor.force = moved.velocity_lo;
        return;
    }
    let Some(mask) = [0x3f, 3].get(usize::from(ctx.tier)) else {
        return;
    };
    // JumpEngine's ASL of kind $07 clears carry. A direction update can set it;
    // ChkNearPlayer later uses ADC #$10 without clearing that carry.
    let mut carry = false;
    if ctx.random & mask == 0 {
        if ctx.slot & 1 != 0 {
            carry = true;
            actor.facing = ctx.player_direction;
        } else {
            carry = actor.x >= ctx.player_x;
            actor.facing = if actor.x.wrapping_sub(ctx.player_x) & 0x8000 == 0 {
                2
            } else {
                1
            };
        }
    }
    let mut y = actor.y as u8;
    if actor.velocity & 2 != 0 {
        if *timer != 0 || y.wrapping_add(16).wrapping_add(u8::from(carry)) < ctx.player_y {
            if ctx.counter & 1 == 0 {
                y = y.wrapping_add(1);
            }
        } else {
            actor.velocity = 0;
        }
    } else if ctx.counter & 7 == 0 {
        if actor.velocity & 1 == 0 {
            actor.force = actor.force.wrapping_add(1);
            actor.motion = actor.force;
            if actor.force == 2 {
                actor.velocity = actor.velocity.wrapping_add(1);
            }
        } else {
            actor.force = actor.force.wrapping_sub(1);
            actor.motion = actor.force;
            if actor.force == 0 {
                actor.velocity = actor.velocity.wrapping_add(1);
                *timer = 2;
            }
        }
    }
    let raised = y.wrapping_sub(actor.force);
    if raised >= 0x20 {
        y = raised;
    }
    // Swimming changes only the low Y byte, including Floatdown's INC.
    actor.y = (actor.y & 0xff00) | u16::from(y);
    actor.x = if actor.facing == 1 {
        actor.x.wrapping_add(u16::from(actor.motion))
    } else {
        actor.x.wrapping_sub(u16::from(actor.motion))
    };
}
