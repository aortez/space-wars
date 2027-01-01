//! Plant motion borrows the ordinary slot's shared fast timer.
use crate::sketch::{Body, Ground, Sketch};
use smb_model::piranha::State;

impl<G: Ground> Sketch<G> {
    pub(crate) fn step_piranha(&mut self, body: &mut Body) {
        let slot = usize::from(body.slot);
        let timer = self
            .projectiles
            .as_mut()
            .expect("piranhas require the observed object clock")
            .hammer_bros
            .intervals
            .get_mut(slot)
            .expect("piranha motion requires an enemy slot");
        let mut state = State {
            y: body.y as u8,
            speed: body.motion,
            moving: body.velocity_hi,
            timer: *timer,
            state: body.float,
            lower: body.velocity_lo,
            upper: body.y_remainder,
            ..State::default()
        };
        let old_y = state.y;
        let counter = self
            .frame_counter
            .map_or(self.clock as u8, |c| c.wrapping_sub(1));
        state.step(body.x, self.x, counter, false);
        // This handler wraps only the low byte; it never carries into Y page.
        body.y = body.y.wrapping_add(i16::from(state.y) - i16::from(old_y));
        body.motion = state.speed;
        body.velocity_hi = state.moving;
        *timer = state.timer;
        body.dx = 0;
    }
}
