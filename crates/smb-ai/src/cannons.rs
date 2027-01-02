//! Observed cannon records, stepped after ordinary enemies and miscellaneous objects.
//! Terrain-parser replacements of those six records still require a new observation.

use crate::{
    projectiles::{actor, update_actor},
    sketch::{Body, BodyRuler, Contact, Death, Ground, Sketch, SlotPhase},
};
use smb_model::{cannon, death, ir::Snapshot};

#[derive(Clone, Copy, Debug, Default)]
pub struct Events {
    pub births: u8,
    pub launches: u8,
    pub releases: [Option<death::Cause>; 3],
}

#[derive(Clone, Debug)]
pub struct Cannons {
    pub bank: cannon::State,
    pub camera: u16,
    pub ruler: BodyRuler,
    pub fold_page: u8,
    pub last: Events,
}

impl<G: Ground> Sketch<G> {
    pub fn seed_cannons(&mut self, seen: &Snapshot, ruler: BodyRuler) {
        self.protection = Some(seen.world.protection);
        for slot in &seen.world.slots[..3] {
            self.slot_phases[slot.index] = SlotPhase {
                active: u8::from(slot.active),
                float: slot.state,
                box_row: Some(slot.box_row),
                motion: slot.motion,
                facing: slot.facing,
                contact_latched: slot.contact_latched,
                x_remainder: slot.x_remainder,
                velocity_hi: slot.velocity_hi,
                velocity_lo: slot.velocity_lo,
                y_remainder: slot.y_remainder,
            };
        }
        self.cannons = Some(Cannons {
            bank: seen.world.cannons,
            camera: seen.world.camera,
            ruler,
            fold_page: (seen.body.y >> 8) as u8,
            last: Events::default(),
        });
    }

    pub(crate) fn step_cannons(
        &mut self,
        player_box_x: u16,
        player_box_y: i16,
        decides_contact: bool,
    ) -> Contact {
        let Some(channel) = self.cannons.as_ref() else {
            return Contact::Nothing;
        };
        if !channel.bank.enabled() || self.objects.as_ref().is_some_and(|o| o.run_mode < 3) {
            return Contact::Nothing;
        }
        let camera = self
            .objects
            .as_ref()
            .map_or(channel.camera, |o| o.camera_left);
        let ruler = channel.ruler;
        let fold_page = channel.fold_page;
        let mut verdict = Contact::Nothing;
        for slot in (0..3).rev() {
            let which = self.bodies.iter().position(|b| usize::from(b.slot) == slot);
            let occupied = which.is_some()
                || self
                    .objects
                    .as_ref()
                    .is_some_and(|o| o.slot(slot).is_some());
            let frozen = !self.in_control || self.protection.is_some_and(|p| p.freeze != 0);
            if let Some(birth) = self
                .cannons
                .as_mut()
                .unwrap()
                .bank
                .birth(slot, occupied, frozen)
            {
                let phase = self.slot_phases[slot];
                let body = Body {
                    kind: Some(0x33),
                    slot: slot as u8,
                    box_row: Some(9),
                    x: birth.x,
                    y: match ruler {
                        BodyRuler::Fold => (i32::from(birth.y) - 256 * i32::from(fold_page)) as i16,
                        BodyRuler::Own => i16::from(birth.y as u8),
                    },
                    y_page: 1,
                    ruler,
                    motion: phase.motion,
                    facing: phase.facing,
                    remainder: phase.x_remainder,
                    velocity_hi: phase.velocity_hi,
                    velocity_lo: phase.velocity_lo,
                    y_remainder: phase.y_remainder,
                    contact_latched: phase.contact_latched,
                    ..Body::default()
                };
                if let Some(objects) = &mut self.objects {
                    objects.arm(slot, 0x33);
                }
                self.bodies.push(body);
                if let Some(projectiles) = &mut self.projectiles {
                    projectiles.seeded_bros &= !(1 << slot);
                }
                self.cannons.as_mut().unwrap().last.births |= 1 << slot;
                continue;
            }
            let Some(which) = which else {
                continue;
            };
            if self.bodies[which].kind != Some(0x33) {
                continue;
            }
            let mut body = self.bodies[which];
            let mut moved = actor(&body);
            let result = cannon::advance(&mut moved, self.x, camera, frozen);
            body.dx = 0;
            update_actor(&mut body, moved);
            self.bodies[which] = body;
            let release = match result {
                Err(cannon::Release::Window(cause)) => Some(cause),
                Err(cannon::Release::OffscreenLaunch) => Some(death::Cause::CannonOffscreen),
                Err(cannon::Release::NearLaunch) => Some(death::Cause::CannonNear),
                Ok(launched) => {
                    if launched {
                        self.cannons.as_mut().unwrap().last.launches |= 1 << slot;
                    }
                    let here =
                        self.contact_body(which, body, player_box_x, player_box_y, decides_contact);
                    verdict = match (verdict, here) {
                        (Contact::Harm, _) | (_, Contact::Harm) => Contact::Harm,
                        (Contact::Stomp, _) | (_, Contact::Stomp) => Contact::Stomp,
                        _ => Contact::Nothing,
                    };
                    // The stored offscreen bits precede contact; a stomp can change Y.
                    death::fell_below(
                        self.bodies[which].y_page,
                        0x33,
                        death::fall_armed(moved.offscreen(camera)),
                    )
                    .then_some(death::Cause::FellBelow)
                }
            };
            if let Some(cause) = release {
                let body = self.bodies.remove(which);
                self.slot_phases[slot] = SlotPhase::from(&body);
                let death = Death {
                    slot: slot as u8,
                    id: 0x33,
                    cause,
                };
                if let Some(objects) = &mut self.objects {
                    objects.release(&death);
                }
                self.cannons.as_mut().unwrap().last.releases[slot] = Some(cause);
            }
        }
        self.bodies.sort_by_key(|b| b.slot);
        verdict
    }
}
