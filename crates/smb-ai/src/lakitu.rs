//! Lakitu movement and the ordinary-slot frenzy path that creates Spiny eggs.

use crate::sketch::{Body, BodyRuler, Ground, Sketch};
use smb_model::loader::Placement;

#[derive(Clone, Debug, Default)]
pub struct Lakitu {
    pub buffer: u8,
    pub timer: u8,
    pub reappear: u8,
    pub queue: u8,
    /// Power-up movement/collection is outside this model. Its slot can erase
    /// the shared frenzy timer, so forecasts seeded with one carry this caveat.
    pub powerup_timer_dependency: bool,
    pub throws: u64,
    /// A reappearance needs the native slot walk's cross-slot initialization.
    /// Count that unsupported event instead of inventing its timing.
    pub unmodelled_reappearances: u64,
    pub(crate) cursor: usize,
    pub(crate) scroll: u8,
}

impl<G: Ground> Sketch<G> {
    pub fn seed_lakitu(&mut self, peek: &impl Fn(u16) -> u8) {
        self.lakitu = Some(Lakitu {
            buffer: peek(0x6cb),
            timer: peek(0x78f),
            reappear: peek(0x6d1),
            queue: peek(0x6cd),
            powerup_timer_dependency: peek(0x14) != 0 && peek(0x1b) == 0x2e,
            ..Lakitu::default()
        });
    }

    pub(crate) fn step_lakitu(&mut self, body: &mut Body) {
        let state = self.lakitu.as_mut().unwrap();
        if body.float & 0x20 != 0 {
            let moved = smb_model::motion::animal_fall(
                body.float,
                body.velocity_hi,
                body.y_remainder,
                body.velocity_lo,
                body.y as u8,
            );
            body.y = body.y.wrapping_add(i16::from(moved.delta));
            body.y_page = body.y_page.wrapping_add(moved.page);
            body.velocity_hi = moved.velocity;
            body.velocity_lo = moved.force;
            body.y_remainder = moved.y_remainder;
            return;
        }
        let rate = if body.float != 0 {
            body.velocity_hi = 0;
            state.buffer = 0;
            16
        } else {
            state.buffer = 0x12;
            smb_model::lakitu::rate(
                body.x,
                self.x,
                self.h_speed as u8,
                state.scroll,
                body.motion,
                &mut body.velocity_hi,
            )
        };
        body.motion = if body.velocity_hi & 1 != 0 {
            rate
        } else {
            rate.wrapping_neg()
        };
        body.facing = if body.velocity_hi & 1 != 0 { 1 } else { 2 };
        let (dx, remainder) = smb_model::motion::side_step(body.motion, body.remainder);
        body.dx = dx;
        body.remainder = remainder;
        body.x = body.x.wrapping_add_signed(dx);
    }

    /// Empty slots before the next active body see the state left by earlier
    /// handlers. Thus an egg can use Lakitu's old or new X in the same frame.
    pub(crate) fn lakitu_before_slot(&mut self, before: usize, pending: &mut Vec<Body>) {
        if self.lakitu.is_none() {
            return;
        }
        let from = self.lakitu.as_ref().unwrap().cursor;
        self.lakitu.as_mut().unwrap().cursor = before.min(6);
        for slot in from..before.min(6) {
            if self.objects.as_ref().is_some_and(|o| o.frenzy_stops[slot]) {
                for body in &mut self.bodies {
                    if body.kind == Some(0x11) {
                        body.float = 1;
                    }
                }
                self.lakitu.as_mut().unwrap().buffer = 0;
                continue;
            }
            if slot == 5 {
                continue;
            }
            let available = self
                .objects
                .as_ref()
                .is_some_and(|o| o.frenzy_slots[slot] && o.slots[slot].is_none());
            let state = self.lakitu.as_ref().unwrap();
            if !available || state.buffer != 0x12 || state.timer != 0 {
                continue;
            }
            self.lakitu.as_mut().unwrap().timer = 128;
            let owner = self
                .bodies
                .iter()
                .rev()
                .find(|b| b.kind == Some(0x11))
                .copied();
            let Some(owner) = owner else {
                let state = self.lakitu.as_mut().unwrap();
                state.reappear = state.reappear.wrapping_add(1);
                if state.reappear >= 7 {
                    state.unmodelled_reappearances += 1;
                }
                continue;
            };
            if (self.y as u8) < 44 || owner.float != 0 {
                continue;
            }
            let mut body = Body::armed(
                &Placement {
                    slot,
                    id: 0x12,
                    x: owner.x,
                    y: owner.y as u8,
                    group_from_slot: None,
                },
                0,
                0,
            );
            let phase = self.slot_phases[slot];
            body.x = owner.x;
            body.y = i16::from((owner.y as u8).wrapping_sub(8));
            body.y_page = 1;
            body.ruler = BodyRuler::Fold;
            body.float = 5;
            body.motion = 0;
            body.facing = 1;
            body.box_row = Some(9);
            body.velocity_hi = 0xfd;
            body.velocity_lo = 0;
            body.remainder = phase.x_remainder;
            body.y_remainder = phase.y_remainder;
            body.contact_latched = phase.contact_latched;
            self.objects.as_mut().unwrap().arm(slot, 0x12);
            self.objects.as_mut().unwrap().births += 1;
            self.lakitu.as_mut().unwrap().throws += 1;
            pending.push(body);
        }
    }
}
