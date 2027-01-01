//! Seeded Hammer Bros and their miscellaneous-slot hammers in a searched world.
//! The ordinary record loader's future Bros still need a new observation.

use smb_model::{
    hammer_bro::{Actor, Context, State, Terrain},
    ir::Snapshot,
    projectile::{Events, Field, ScreenBox, Step, Thrower},
};

use crate::sketch::{Body, BodyRuler, Ground, Sketch};

#[derive(Clone, Copy, Debug, Default)]
pub struct BroEvents {
    pub stepped: u8,
    pub throws: u16,
    pub unknown: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Projectiles {
    pub field: Field,
    pub hammer_bros: State,
    /// Only observed Bros have a complete seed. Loader births retain their
    /// existing blank until the next observation supplies the slot state.
    pub seeded_bros: u8,
    pub bros: BroEvents,
    /// Offscreen bits computed before this frame's terrain pass.
    pub bro_offscreen: [u8; 5],
    /// Inactive owner slots retain their positions in the cartridge. Keep the
    /// seed values and replace only slots represented by a simulated body.
    pub throwers: [Thrower; 5],
    /// Used when the sketch has no object spawner to advance the camera.
    pub camera: u16,
    pub last: Events,
}

impl<G: Ground> Sketch<G> {
    pub fn seed_projectiles(&mut self, seen: &Snapshot) {
        self.protection = Some(seen.world.protection);
        self.projectiles = Some(Projectiles {
            field: seen.world.projectiles.clone(),
            hammer_bros: seen.world.hammer_bros,
            seeded_bros: seen.world.slots.iter().fold(0, |mask, slot| {
                mask | (u8::from(slot.active && slot.kind == 5) << slot.index)
            }),
            bros: BroEvents::default(),
            bro_offscreen: [0; 5],
            throwers: std::array::from_fn(|n| Thrower {
                x: seen.world.slots[n].x,
                y: seen.world.slots[n].y as u8,
                facing: seen.world.slots[n].facing,
            }),
            camera: seen.world.camera,
            last: Events::default(),
        });
    }

    pub(crate) fn tick_object_clocks(&mut self) {
        let Some(protection) = &mut self.protection else {
            return;
        };
        let slow = protection.tick();
        if let Some(bowser) = &mut self.bowser {
            bowser.tick(protection.freeze != 0);
        }
        if protection.freeze == 0
            && let Some(lakitu) = &mut self.lakitu
        {
            lakitu.timer = lakitu.timer.saturating_sub(1);
        }
        if self.spiny_motion && protection.freeze == 0 {
            self.stomp_chain_timer = self.stomp_chain_timer.saturating_sub(1);
        }
        if let Some(spring) = &mut self.springboards {
            spring.tick(protection.freeze != 0);
        }
        if let Some(cannons) = &mut self.cannons {
            cannons.bank.tick();
            cannons.last = Default::default();
        }
        if slow {
            for body in &mut self.bodies {
                if self.hopper_motion
                    || self.blooper_tier.is_some() && body.kind == Some(7)
                    || self.spiny_motion && body.kind == Some(0x12)
                    || self.lava_bubbles && body.kind == Some(0x0c)
                {
                    body.wake_timer = body.wake_timer.saturating_sub(1);
                }
            }
        }
        if let Some(projectiles) = &mut self.projectiles {
            projectiles.hammer_bros.tick(protection.freeze != 0, slow);
            projectiles.bros = BroEvents::default();
        }
        if let Some(head) = &mut self.head_contact {
            head.blocks.tick(protection.freeze != 0, slow);
            head.last = Default::default();
        }
    }

    fn bro_context(&self, body: &Body) -> Context {
        let projectiles = self.projectiles.as_ref().expect("enabled object channel");
        let reserved = projectiles.hammer_bros.reserved_active;
        Context {
            counter: self
                .frame_counter
                .map_or(self.clock as u8, |c| c.wrapping_sub(1)),
            player_x: self.x,
            offscreen: projectiles.bro_offscreen[usize::from(body.slot)],
            active_tail: [
                self.objects.as_ref().map_or_else(
                    || self.bodies.iter().any(|body| body.slot == 4),
                    |objects| objects.slots[4].is_some(),
                ),
                self.objects
                    .as_ref()
                    .map_or(reserved[0], |objects| objects.slots[5].is_some()),
                reserved[1],
            ],
        }
    }

    fn bro_is_seeded(&self, body: &Body) -> bool {
        body.kind == Some(5)
            && body.slot < 5
            && self
                .projectiles
                .as_ref()
                .is_some_and(|p| p.seeded_bros & (1 << body.slot) != 0 && p.hammer_bros.tier <= 1)
    }

    /// `$C8F1` has already built the box at the old pose. Terrain can change
    /// the body before contact, including an entire wall-jump motion step.
    pub(crate) fn prepare_hammer_bro(&mut self, which: usize) {
        let mut body = self.bodies[which];
        if body.kind != Some(5) || self.projectiles.is_none() {
            return;
        }
        if !self.bro_is_seeded(&body) {
            self.projectiles.as_mut().unwrap().bros.unknown |= 1 << body.slot.min(5);
            return;
        }
        let mut actor = actor(&body);
        let camera = self
            .objects
            .as_ref()
            .map_or(self.projectiles.as_ref().unwrap().camera, |o| o.camera_left);
        self.projectiles.as_mut().unwrap().bro_offscreen[usize::from(body.slot)] =
            actor.offscreen(camera);
        let context = self.bro_context(&body);
        body.dx = 0;
        let projectiles = self.projectiles.as_mut().unwrap();
        let result =
            projectiles
                .hammer_bros
                .terrain(usize::from(body.slot), &mut actor, context, |x, y| {
                    // E3F0 uses a byte Y, even if the body is on another page.
                    self.ground
                        .probe_byte((x / 8) as i16, (i16::from(y) - 8).div_euclid(8))
                });
        if result == Terrain::Unknown {
            projectiles.bros.unknown |= 1 << body.slot;
        }
        update_actor(&mut body, actor);
        self.bodies[which] = body;
    }

    /// Called after player contact, in place of the generic body's motion.
    pub(crate) fn step_hammer_bro(&mut self, body: &mut Body) {
        if !self.bro_is_seeded(body) {
            return;
        }
        let context = self.bro_context(body);
        let projectiles = self.projectiles.as_mut().unwrap();
        if self.protection.is_some_and(|p| p.freeze != 0) || !self.in_control {
            return;
        }
        let mut actor = actor(body);
        projectiles.bros.stepped |= 1 << body.slot;
        if let Some(slot) = projectiles.hammer_bros.step(
            usize::from(body.slot),
            &mut actor,
            context,
            &mut projectiles.field,
        ) {
            projectiles.bros.throws |= 1 << slot;
        }
        update_actor(body, actor);
    }

    /// After player terrain contact and the ordinary object pass, matching
    /// `$AF29`. The stored hammer box is still from the preceding frame.
    pub(crate) fn step_projectiles(&mut self, earlier_harm: bool) -> bool {
        let Some(projectiles) = &mut self.projectiles else {
            return false;
        };
        let protection = self.protection.as_mut().expect("seeded gameplay clock");
        for body in &self.bodies {
            if let Some(owner) = projectiles.throwers.get_mut(usize::from(body.slot)) {
                *owner = Thrower {
                    x: body.x,
                    y: body.y as u8,
                    facing: body.facing,
                };
            }
        }
        let camera = self
            .objects
            .as_ref()
            .map_or(projectiles.camera, |objects| objects.camera_left);
        let Some(player_box) = ScreenBox::at(
            self.player_box_row,
            self.x.wrapping_sub(camera) as u8,
            self.y as u8,
        ) else {
            projectiles.last = Events {
                unmodelled: 0x1ff,
                ..Events::default()
            };
            return false;
        };
        projectiles.last = projectiles.field.step(Step {
            counter: self
                .frame_counter
                .map_or(self.clock as u8, |next| next.wrapping_sub(1)),
            camera,
            player_box,
            throwers: &projectiles.throwers,
            frozen: earlier_harm || protection.freeze != 0,
            immune: protection.immune(),
        });
        for body in &mut self.bodies {
            if body.slot < 5 && projectiles.last.released_owners & (1 << body.slot) != 0 {
                body.float &= !8;
            }
        }
        if projectiles.last.harm.is_some() {
            protection.freeze = 0xff;
            true
        } else {
            false
        }
    }
}

pub(crate) fn actor(body: &Body) -> Actor {
    Actor {
        x: body.x,
        y: (u16::from(body.y_page) * 256) | u16::from(body.y as u8),
        state: body.float,
        facing: body.facing,
        motion: body.motion,
        x_remainder: body.remainder,
        velocity: body.velocity_hi,
        force: body.velocity_lo,
        y_remainder: body.y_remainder,
    }
}

pub(crate) fn update_actor(body: &mut Body, moved: Actor) {
    let old_y = (u16::from(body.y_page) * 256) | u16::from(body.y as u8);
    body.y = match body.ruler {
        BodyRuler::Fold => body.y.wrapping_add(moved.y.wrapping_sub(old_y) as i16),
        BodyRuler::Own => i16::from(moved.y as u8),
    };
    body.dx = body.dx.wrapping_add(moved.x.wrapping_sub(body.x) as i16);
    body.x = moved.x;
    body.y_page = (moved.y >> 8) as u8;
    body.float = moved.state;
    body.facing = moved.facing;
    body.motion = moved.motion;
    body.remainder = moved.x_remainder;
    body.velocity_hi = moved.velocity;
    body.velocity_lo = moved.force;
    body.y_remainder = moved.y_remainder;
}
