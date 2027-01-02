//! Bowser's primary slot moves and judges both linked boxes in one handler.

use crate::{
    projectiles::{actor, update_actor},
    sketch::{Contact, Ground, Sketch},
};
use smb_model::bowser::{Context, State};

impl<G: Ground> Sketch<G> {
    pub fn seed_bowser(&mut self, peek: &impl Fn(u16) -> u8) {
        self.bowser = State::read(peek).filter(|b| {
            [b.front, b.rear]
                .into_iter()
                .all(|slot| self.bodies.iter().any(|body| body.slot == slot))
        });
    }

    pub(crate) fn step_bowser(
        &mut self,
        which: usize,
        player_x: u16,
        player_y: i16,
        decides_contact: bool,
        earlier_harm: bool,
    ) -> Contact {
        let mut state = self.bowser.expect("seeded Bowser");
        let mut front = self.bodies[which];
        let Some(rear_index) = self.bodies.iter().position(|body| body.slot == state.rear) else {
            return Contact::Nothing;
        };
        let counter = self
            .frame_counter
            .map_or(self.clock as u8, |c| c.wrapping_sub(1));
        let tail = [
            self.slot_phases[4].active != 0,
            self.slot_phases[5].active != 0,
            self.projectiles
                .as_ref()
                .unwrap()
                .hammer_bros
                .reserved_active[1],
        ];
        let projectiles = self
            .projectiles
            .as_mut()
            .expect("Bowser requires the shared clock");
        let ctx = Context {
            counter,
            random: projectiles.hammer_bros.random[usize::from(state.front)],
            player_x: self.x,
            frozen: earlier_harm || self.protection.is_some_and(|p| p.freeze != 0),
        };
        let mut moved = actor(&front);
        let events = state.step(
            &mut moved,
            &mut projectiles.hammer_bros.intervals[usize::from(state.front)],
            ctx,
        );
        if events.hammer_request {
            projectiles
                .field
                .throw(state.front, projectiles.hammer_bros.random[1], tail);
        }
        front.dx = 0;
        update_actor(&mut front, moved);
        front.box_row = Some(10);
        self.bodies[which] = front;
        self.bowser = Some(state);
        let mut verdict = Contact::Nothing;
        if front.float == 0 {
            verdict = self.contact_body(which, front, player_x, player_y, decides_contact);
        }
        let mut rear = self.bodies[rear_index];
        let mut linked = actor(&rear);
        state.link_rear(actor(&self.bodies[which]), &mut linked);
        rear.dx = 0;
        update_actor(&mut rear, linked);
        rear.kind = Some(0x2d);
        rear.box_row = Some(10);
        self.bodies[rear_index] = rear;
        if rear.float == 0
            && self.contact_body(rear_index, rear, player_x, player_y, decides_contact)
                == Contact::Harm
        {
            verdict = Contact::Harm;
        }
        verdict
    }
}
