//! Observed Bloopers share the projectile channel's NMI random clock.

use crate::{
    projectiles::{actor, update_actor},
    sketch::{Body, Ground, Sketch},
};

impl<G: Ground> Sketch<G> {
    pub fn seed_bloopers(&mut self, peek: &impl Fn(u16) -> u8) {
        self.blooper_tier = Some(peek(0x06cc));
    }

    pub(crate) fn step_blooper(&self, body: &mut Body) {
        let ctx = smb_model::blooper::Context {
            slot: body.slot,
            counter: self
                .frame_counter
                .map_or(self.clock as u8, |c| c.wrapping_sub(1)),
            random: self
                .projectiles
                .as_ref()
                .expect("Bloopers require the shared clock")
                .hammer_bros
                .random[usize::from(body.slot) + 1],
            tier: self.blooper_tier.unwrap(),
            player_x: self.x,
            player_y: self.y as u8,
            player_direction: match self.sideways.facing {
                1 => 1,
                -1 => 2,
                _ => 0,
            },
        };
        let mut next = actor(body);
        smb_model::blooper::step(&mut next, &mut body.wake_timer, ctx);
        body.dx = 0;
        update_actor(body, next);
    }
}
