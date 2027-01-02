//! Spring compression and launch state shared by the player and kind-$32 handlers.
//! The caller owns the fast clock, terrain order, and per-slot window release.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// `$070E`: zero while idle, one through four during compression and release.
    pub animation: u8,
    /// `$0786`: one of the shared fast gameplay timers.
    pub timer: u8,
    /// `$06DB`: the signed launch velocity selected during the compression.
    pub launch_speed: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    pub player_y: u8,
    pub player_v_speed: u8,
    pub body_y: u8,
}

impl State {
    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            animation: peek(0x70e),
            timer: peek(0x786),
            launch_speed: peek(0x6db),
        }
    }

    pub fn tick(&mut self, frozen: bool) {
        if !frozen {
            self.timer = self.timer.saturating_sub(1);
        }
    }

    /// `$DEC4`: an accepted landing on either spring metatile starts compression.
    /// The returned byte replaces the player's held gravity; release gravity is retained.
    pub fn touch(&mut self, metatile: u8) -> Option<u8> {
        if !matches!(metatile, 0x67 | 0x68) {
            return None;
        }
        self.launch_speed = 0xf9;
        self.timer = 3;
        self.animation = 1;
        Some(0x70)
    }

    /// `$B8BD..$B901` and `$B90B..$B91D`, around the sprite/window calls.
    /// Low Y bytes wrap independently of their pages. False marks an unsupported phase.
    pub fn step(
        &mut self,
        base_y: u8,
        motion: &mut Motion,
        jump: bool,
        previous_jump: bool,
        frozen: bool,
    ) -> bool {
        if self.animation > 4 {
            return false;
        }
        if !frozen && self.animation != 0 {
            let phase = self.animation - 1;
            motion.player_y = if phase & 2 == 0 {
                motion.player_y.wrapping_add(2)
            } else {
                motion.player_y.wrapping_sub(2)
            };
            motion.body_y = base_y.wrapping_add([8, 16, 8, 0][usize::from(phase)]);
            if phase >= 1 && jump && !previous_jump {
                self.launch_speed = 0xf4;
            }
            if phase == 3 {
                motion.player_v_speed = self.launch_speed;
                self.animation = 0;
            }
        }
        // This tail is outside the freeze guard in the native handler.
        if self.animation != 0 && self.timer == 0 {
            self.timer = 4;
            self.animation = self.animation.wrapping_add(1);
        }
        true
    }
}

/// Background placement writes, including the unchecked fallback to slot five.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Birth {
    pub slot: usize,
    pub active: u8,
    pub x: u16,
    pub y: u8,
}

pub fn birth(active: [u8; 6], x: u16, y: u8) -> Birth {
    let slot = (0..5).find(|&n| active[n] == 0).unwrap_or(5);
    Birth {
        slot,
        active: active[slot].wrapping_add(1),
        x,
        y,
    }
}

/// Highest position of the remaining unimpeded ascent under the release gravity.
/// The fixed-point sum includes the position remainder and every negative-force frame.
pub fn ascent_ceiling(y: i16, force: i16, remainder: u8, gravity: u8) -> Option<i16> {
    if force >= 0 || gravity == 0 {
        return None;
    }
    let force = i64::from(force);
    let gravity = i64::from(gravity);
    let frames = (-force + gravity - 1) / gravity;
    let displacement =
        (i64::from(remainder) + frames * force + gravity * frames * (frames - 1) / 2)
            .div_euclid(256);
    Some((i64::from(y) + displacement).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16)
}
