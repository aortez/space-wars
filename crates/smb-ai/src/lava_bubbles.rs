//! Kind-$0C motion shares the observed enemy clock and random register.
use crate::sketch::{Body, BodyRuler, Ground, Sketch};
use smb_model::lava_bubble::State;

fn state(body: &Body) -> State {
    State {
        y: u16::from(body.y_page) * 256 + u16::from(body.y as u8),
        velocity: body.velocity_hi,
        force: body.velocity_lo,
        remainder: body.y_remainder,
        timer: body.wake_timer,
        state: body.float,
        facing: body.facing,
        box_row: body.box_row.unwrap_or(9),
    }
}

impl<G: Ground> Sketch<G> {
    pub(crate) fn step_lava_bubble(&self, body: &mut Body) {
        let random = self
            .projectiles
            .as_ref()
            .expect("lava bubbles require the observed object clock")
            .hammer_bros
            .random[usize::from(body.slot) + 1];
        let mut next = state(body);
        let old_y = next.y;
        next.step(random);
        body.y = match body.ruler {
            BodyRuler::Fold => body.y.wrapping_add(next.y.wrapping_sub(old_y) as i16),
            BodyRuler::Own => i16::from(next.y as u8),
        };
        body.y_page = (next.y >> 8) as u8;
        body.velocity_hi = next.velocity;
        body.velocity_lo = next.force;
        body.y_remainder = next.remainder;
        body.wake_timer = next.timer;
        body.float = next.state;
        body.facing = next.facing;
        body.box_row = Some(next.box_row);
        body.dx = 0;
    }
}
