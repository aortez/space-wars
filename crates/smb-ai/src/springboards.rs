//! Springs couple player terrain contact to the later kind-$32 object handler.
use crate::{
    objects::body_from_slot,
    sketch::{Body, BodyRuler, Ground, Sketch, SlotPhase},
};
use smb_model::{ir::Snapshot, spring::Motion};

impl<G: Ground> Sketch<G> {
    pub fn seed_springboards(&mut self, seen: &Snapshot) {
        self.springboards = Some(seen.world.spring);
        let slot = &seen.world.reserved_slot;
        if slot.active && slot.kind == 0x32 && !self.bodies.iter().any(|b| b.slot == 5) {
            let ruler = self
                .objects
                .as_ref()
                .map_or(BodyRuler::Fold, |o| o.layout_ruler);
            let body = body_from_slot(
                slot,
                (seen.body.y >> 8) as u8,
                ruler,
                seen.world.frame_counter,
            )
            .0;
            if let Some(objects) = &mut self.objects {
                objects.slots[5] = Some(0x32);
            }
            self.bodies.push(body);
        }
    }

    /// A spring launch enters the uncontrolled-air mover, which always uses
    /// release gravity. Ordinary A jumps have their own latch and are excluded.
    pub(crate) fn spring_ascent_ceiling(&self) -> Option<i16> {
        let spring = self.springboards?;
        if spring.animation != 0
            || !matches!(spring.launch_speed, 0xf4 | 0xf9)
            || self.float_state != 2
        {
            return None;
        }
        smb_model::spring::ascent_ceiling(
            self.y,
            self.v_force,
            self.v_residue,
            self.release_gravity,
        )
    }

    pub(crate) fn spring_active(&self) -> bool {
        self.springboards.is_some_and(|s| s.animation != 0)
    }

    pub(crate) fn step_spring(&mut self, body: &mut Body, jump: bool, previous_jump: bool) {
        let mut motion = Motion {
            player_y: self.y as u8,
            player_v_speed: (self.v_force >> 8) as u8,
            body_y: body.y as u8,
        };
        let old = motion;
        let frozen = self.protection.is_some_and(|p| p.freeze != 0);
        if !self.springboards.as_mut().unwrap().step(
            body.motion,
            &mut motion,
            jump,
            previous_jump,
            frozen,
        ) {
            // An unrecognized animation cannot support a speculative route.
            self.in_control = false;
            return;
        }
        self.y = self
            .y
            .wrapping_add(i16::from(motion.player_y) - i16::from(old.player_y));
        self.v_force = (i16::from(motion.player_v_speed) << 8) | (self.v_force & 0xff);
        body.y = body
            .y
            .wrapping_add(i16::from(motion.body_y) - i16::from(old.body_y));
        body.dx = 0;
    }

    pub(crate) fn arm_spring(&mut self, x: u16, y: u8, ruler: BodyRuler, fold_page: u8) {
        let objects = self.objects.as_mut().unwrap();
        let mut active = std::array::from_fn(|s| u8::from(objects.slot(s).is_some()));
        active[5] = self.slot_phases[5].active;
        let born = smb_model::spring::birth(active, x, y);
        let slot = born.slot;
        if slot == 5 {
            self.projectiles
                .as_mut()
                .unwrap()
                .hammer_bros
                .reserved_active[0] = born.active != 0;
        }
        // $994A returns five when every ordinary slot is busy. $9AD3 has no
        // full-pool guard: the spring replaces that occupant without initializing it.
        if let Some(which) = self.bodies.iter().position(|b| usize::from(b.slot) == slot) {
            self.slot_phases[slot] = SlotPhase::from(&self.bodies.remove(which));
        }
        self.slot_phases[slot].active = born.active;
        objects.slots[slot] = (born.active != 0).then_some(0x32);
        objects.births += 1;
        let phase = self.slot_phases[slot];
        let body = Body {
            slot: slot as u8,
            kind: Some(0x32),
            x,
            y: match ruler {
                BodyRuler::Fold => (256 + i32::from(y) - 256 * i32::from(fold_page)) as i16,
                BodyRuler::Own => i16::from(y),
            },
            y_page: 1,
            ruler,
            motion: y,
            float: phase.float,
            box_row: phase.box_row,
            facing: phase.facing,
            contact_latched: phase.contact_latched,
            remainder: phase.x_remainder,
            velocity_hi: phase.velocity_hi,
            velocity_lo: phase.velocity_lo,
            y_remainder: phase.y_remainder,
            ..Body::default()
        };
        if born.active != 0 {
            self.arm([body]);
        }
    }
}
