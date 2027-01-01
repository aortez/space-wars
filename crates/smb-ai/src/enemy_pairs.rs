//! Ordinary enemy-pair turns before player contact and movement.
//!
//! The lower slot has already moved when the higher slot asks, but its collision
//! rectangle was cached before terrain. Pair latches survive slot reuse. Moving
//! shell damage is outside this opt-in channel and is counted when encountered.

use crate::{
    projectiles::actor,
    sketch::{Body, Ground, Sketch},
};
use smb_model::{motion::negate_rate_and_facing, projectile::ScreenBox};

#[derive(Clone, Debug)]
pub struct EnemyPairs {
    pub camera: u16,
    pub latches: [u8; 5],
    pub boxes: [ScreenBox; 5],
    pub offscreen: [u8; 5],
    pub unmodelled_shell_contacts: u64,
}

fn eligible(body: Body) -> bool {
    body.slot < 5 && matches!(body.kind, Some(0..=6 | 0x0e | 0x12))
}

impl<G: Ground> Sketch<G> {
    pub fn seed_enemy_pairs(&mut self, peek: &impl Fn(u16) -> u8) {
        self.enemy_pairs = Some(EnemyPairs {
            camera: u16::from(peek(0x71a)) * 256 + u16::from(peek(0x71c)),
            latches: std::array::from_fn(|n| peek(0x491 + n as u16)),
            boxes: std::array::from_fn(|n| {
                let base = 0x4b0 + 4 * n as u16;
                ScreenBox {
                    left: peek(base),
                    top: peek(base + 1),
                    right: peek(base + 2),
                    bottom: peek(base + 3),
                }
            }),
            offscreen: std::array::from_fn(|n| peek(0x3d8 + n as u16)),
            unmodelled_shell_contacts: 0,
        });
    }

    pub(crate) fn cache_enemy_pair_box(&mut self, which: usize) {
        let body = self.bodies[which];
        if !eligible(body) {
            return;
        }
        let Some(pairs) = &mut self.enemy_pairs else {
            return;
        };
        let camera = self
            .objects
            .as_ref()
            .map_or(pairs.camera, |o| o.camera_left);
        let relative = body.x.wrapping_sub(camera);
        // $E243 selects the left/right clipping mask from the signed page delta.
        let mask = if relative as i16 <= 0 { 0x44 } else { 0x48 };
        let slot = usize::from(body.slot);
        pairs.offscreen[slot] = actor(&body).offscreen(camera) & mask;
        let mut bounds = ScreenBox::at(body.box_row.unwrap_or(9), relative as u8, body.y as u8)
            .unwrap_or(ScreenBox {
                left: 255,
                top: 255,
                right: 255,
                bottom: 255,
            });
        if pairs.offscreen[slot] != 0 {
            bounds = ScreenBox {
                left: 255,
                top: 255,
                right: 255,
                bottom: 255,
            };
        } else {
            bounds.clip(body.x, camera);
        }
        pairs.boxes[slot] = bounds;
    }

    pub(crate) fn turn_enemy_pairs(&mut self, which: usize) {
        let current = self.bodies[which];
        if !eligible(current)
            || self.area_type.is_none_or(|area| area == 0)
            || self
                .frame_counter
                .is_none_or(|c| c.wrapping_sub(1) & 1 == 0)
        {
            return;
        }
        let Some(pairs) = &mut self.enemy_pairs else {
            return;
        };
        let high = usize::from(current.slot);
        if pairs.offscreen[high] != 0 {
            return;
        }
        let mask = 0x80 >> high;
        // $DA53 walks lower slot numbers backwards, independent of positions.
        for low in (0..high).rev() {
            let Some(other) = self
                .bodies
                .iter()
                .position(|b| usize::from(b.slot) == low && eligible(*b))
            else {
                continue;
            };
            if pairs.offscreen[low] != 0 {
                continue;
            }
            if !pairs.boxes[low].overlaps(pairs.boxes[high]) {
                pairs.latches[low] &= !mask;
                continue;
            }
            let state = self.bodies[which].float | self.bodies[other].float;
            if state & 0x80 == 0 {
                if pairs.latches[low] & mask != 0 {
                    continue;
                }
                pairs.latches[low] |= mask;
            }
            if state & 0x20 != 0 {
                continue;
            }
            if self.bodies[which].float >= 6 || self.bodies[other].float >= 6 {
                pairs.unmodelled_shell_contacts += 1;
                continue;
            }
            for index in [other, which] {
                let body = &mut self.bodies[index];
                // $DB26 exempts Hammer Bros, even when they turn their partner.
                if body.kind != Some(5) {
                    (body.motion, body.facing) = negate_rate_and_facing(body.motion, body.facing);
                }
            }
        }
    }
}
