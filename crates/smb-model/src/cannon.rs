//! The six observed cannon records and the three-slot Bullet Bill pass.
//!
//! Births run after miscellaneous projectiles. A new shot waits until the next
//! frame before launch; callers keep that distinction and dispatch contact after motion.

use crate::{death, hammer_bro::Actor, motion};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cannon {
    /// A zero high byte disables this record, even if its low byte is nonzero.
    pub x: u16,
    pub y: u8,
    pub cooldown: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub cannons: [Cannon; 6],
    pub random: [u8; 7],
    pub area_type: u8,
    pub tier: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Birth {
    pub cannon: usize,
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    Window(death::Cause),
    OffscreenLaunch,
    NearLaunch,
}

impl State {
    /// Records installed or replaced by the terrain parser since an observation.
    /// Cooldown and random-clock changes do not introduce a new cannon location.
    pub fn changed_records(&self, previous: &Self) -> u8 {
        self.cannons
            .iter()
            .zip(previous.cannons)
            .enumerate()
            .fold(0, |mask, (n, (now, old))| {
                mask | (u8::from((now.x, now.y) != (old.x, old.y)) << n)
            })
    }

    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            cannons: std::array::from_fn(|n| {
                let n = n as u16;
                Cannon {
                    x: (u16::from(peek(0x046b + n)) << 8) | u16::from(peek(0x0471 + n)),
                    y: peek(0x0477 + n),
                    cooldown: peek(0x047d + n),
                }
            }),
            random: std::array::from_fn(|n| peek(0x07a7 + n as u16)),
            area_type: peek(0x074e),
            tier: peek(0x06cc),
        }
    }

    pub fn tick(&mut self) {
        motion::advance_random(&mut self.random);
    }

    /// `$B9BC` skips the whole pass in water. Tiers outside the observed0/1
    /// range are unread, rather than an invented mask from adjacent ROM bytes.
    pub fn enabled(&self) -> bool {
        self.area_type != 0 && self.tier <= 1
    }

    /// Visit empty slots in descending order2,1,0. A selected cooldown is
    /// decremented per visit, including during a freeze; it is not a frame timer.
    pub fn birth(&mut self, slot: usize, occupied: bool, frozen: bool) -> Option<Birth> {
        if !self.enabled() || occupied || slot >= 3 {
            return None;
        }
        let index = usize::from(self.random[slot + 1] & [0x0f, 0x07][usize::from(self.tier)]);
        let cannon = self.cannons.get_mut(index)?;
        if cannon.x >> 8 == 0 {
            return None;
        }
        if cannon.cooldown != 0 {
            // The carry is still clear from CMP #6: SBC #0 subtracts one.
            cannon.cooldown -= 1;
            return None;
        }
        if frozen {
            return None;
        }
        cannon.cooldown = 14;
        Some(Birth {
            cannon: index,
            x: cannon.x,
            y: 0x100 | u16::from(cannon.y.wrapping_sub(8)),
        })
    }
}

/// `$BA20..$BA73`: window release, launch decision, then motion. The caller
/// applies contact and the sprite-pass retirement afterwards. `Ok(true)` names
/// the launch that also stamps `$078A+n := 10`; that timer only changes drawing.
pub fn advance(
    actor: &mut Actor,
    player_x: u16,
    camera: u16,
    frozen: bool,
) -> Result<bool, Release> {
    let object = death::Object {
        id: 0x33,
        x: actor.x,
        y_page: (actor.y >> 8) as u8,
        state: actor.state,
    };
    if let Some(cause) = death::window_call(
        &object,
        death::Camera {
            left: camera,
            right: camera.wrapping_add(255),
        },
    ) {
        return Err(Release::Window(cause));
    }
    if frozen {
        return Ok(false);
    }
    let launched = actor.state == 0;
    if launched {
        if actor.offscreen(camera) & 0x0c == 0x0c {
            return Err(Release::OffscreenLaunch);
        }
        let delta = actor.x.wrapping_sub(player_x);
        let west = (delta as i16) < 0;
        actor.facing = if west { 1 } else { 2 };
        actor.motion = if west { 0x18 } else { 0xe8 };
        // E143's final subtraction carry survives into ADC #$28.
        let distance = (delta as u8)
            .wrapping_add(0x28)
            .wrapping_add(u8::from(actor.x >= player_x));
        if distance < 0x50 {
            return Err(Release::NearLaunch);
        }
        actor.state = 1;
    }
    actor.advance(actor.state & 0x20 != 0, actor.motion);
    Ok(launched)
}

/// `$EBA6`, reached by the Bullet Bill's sprite pass after motion and contact.
pub fn render_release(actor: &Actor, camera: u16) -> bool {
    death::fell_below(
        (actor.y >> 8) as u8,
        0x33,
        death::fall_armed(actor.offscreen(camera)),
    )
}
