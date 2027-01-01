//! Observed firebars, processed in enemy-slot order before the player is drawn.

use crate::sketch::{Ground, Sketch};
use smb_model::firebar::{Bar, touches};

#[derive(Clone, Debug)]
pub struct Firebars {
    pub slots: [Option<Bar>; 6],
    /// `$0207`, retained separately because contact precedes PlayerGfxHandler.
    pub player_sprite_x: u8,
    pub compact: bool,
    pub player_y_origin: i16,
}

impl<G: Ground> Sketch<G> {
    pub fn seed_firebars(&mut self, peek: &impl Fn(u16) -> u8) {
        self.firebars = Some(Firebars {
            slots: std::array::from_fn(|slot| Bar::read(peek, slot as u16)),
            player_sprite_x: peek(0x207),
            compact: peek(0x754) != 0 || peek(0x714) != 0,
            player_y_origin: (i16::from(peek(0xb5)) * 256 + i16::from(peek(0xce)))
                .wrapping_sub(self.y),
        });
    }

    pub(crate) fn step_firebar(&mut self, which: usize, earlier_harm: bool) -> bool {
        let body = &mut self.bodies[which];
        let firebars = self.firebars.as_mut().expect("enabled firebars");
        let Some(Some(bar)) = firebars.slots.get_mut(usize::from(body.slot)) else {
            return false;
        };
        if body.kind != Some(bar.kind) {
            return false;
        }
        let camera = self.objects.as_ref().map_or_else(
            || self.projectiles.as_ref().map_or(0, |p| p.camera),
            |objects| objects.camera_left,
        );
        let protection = self.protection.expect("seeded object clock");
        // Falling below the planner's field does not freeze native firebars.
        let frozen = earlier_harm || protection.freeze != 0;
        let visible = bar.advance(camera, frozen);
        body.motion = bar.fraction;
        body.velocity_hi = bar.phase;
        if !visible || frozen || protection.star != 0 {
            return false;
        }
        let compact = self.head_contact.as_ref().map_or(firebars.compact, |h| {
            h.blocks.form.small != 0 || h.blocks.form.ducking
        });
        let player_y = self.y.wrapping_add(firebars.player_y_origin) as u16;
        if let Some(point) = bar
            .points(camera)
            .find(|point| touches(*point, firebars.player_sprite_x, player_y, compact))
        {
            // ChgSDir writes the unindexed $46 even when another slot owns
            // the bar. Injury immunity is checked later, inside InjurePlayer.
            let facing = if firebars.player_sprite_x.wrapping_add(4) >= point.0 {
                1
            } else {
                2
            };
            if let Some(first) = self.bodies.iter_mut().find(|b| b.slot == 0) {
                first.facing = facing;
            }
            self.slot_phases[0].facing = facing;
            if protection.injury != 0 {
                return false;
            }
            self.protection.as_mut().unwrap().freeze = 0xff;
            self.in_control = false;
            true
        } else {
            false
        }
    }

    pub(crate) fn finish_firebars(&mut self) {
        let Some(firebars) = &mut self.firebars else {
            return;
        };
        let counter = self
            .frame_counter
            .map_or(self.clock as u8, |c| c.wrapping_sub(1));
        // Injury blinking skips the entire player draw on odd frames.
        if self.protection.is_some_and(|p| p.injury != 0) && counter & 1 != 0 {
            return;
        }
        let camera = self.objects.as_ref().map_or_else(
            || self.projectiles.as_ref().map_or(0, |p| p.camera),
            |objects| objects.camera_left,
        );
        firebars.player_sprite_x = self.x.wrapping_sub(camera) as u8;
    }
}
