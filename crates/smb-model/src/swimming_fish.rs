//! Observed kind-$0A/$0B swimming fish at $CC4A.

use crate::{hammer_bro::Actor, motion};

/// Live fish move west regardless of facing. Slots 2..4 also bob around the
/// Y anchor in `force`; `motion` selects the bob direction, not the X speed.
/// The caller handles the post-contact $0747 freeze and window retirement.
pub fn step(kind: u8, slot: u8, actor: &mut Actor) {
    let speed = match kind {
        0x0a => 0x40,
        0x0b => 0x80,
        _ => return,
    };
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
    let (fraction, borrow) = actor.x_remainder.overflowing_sub(speed);
    actor.x_remainder = fraction;
    actor.x = actor.x.wrapping_sub(u16::from(borrow));
    if slot < 2 {
        return;
    }
    if actor.motion >= 0x10 {
        let (fraction, carry) = actor.y_remainder.overflowing_add(0x20);
        actor.y_remainder = fraction;
        actor.y = actor.y.wrapping_add(u16::from(carry));
    } else {
        let (fraction, borrow) = actor.y_remainder.overflowing_sub(0x20);
        actor.y_remainder = fraction;
        actor.y = actor.y.wrapping_sub(u16::from(borrow));
    }
    let delta = (actor.y as u8).wrapping_sub(actor.force) as i8;
    if delta.unsigned_abs() >= 15 {
        actor.motion = if delta < 0 { 0x10 } else { 0 };
    }
}
