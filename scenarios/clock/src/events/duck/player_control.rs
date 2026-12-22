//! Player intent and bounded wet movement. The shared world still owns gravity,
//! buoyancy, drag, currents, and collisions; these controls only add velocity deltas.
use super::{
    DT,
    controller::{Movement, Observation},
};

/// The least time between swim strokes, in ticks at the duck's full pace.
pub(super) const SWIM_COOLDOWN_TICKS: u32 = 18;
pub(super) const SWIM_MIN_IMMERSION: f64 = 0.2;
/// How long a dive can be held, in ticks at the duck's full pace.
pub(super) const DIVE_TICKS: u32 = 4 * 60;
/// Factor applied once to upward velocity when Jump is released while ascending
/// from a ground jump. Halving upward velocity quarters the remaining rise,
/// giving pace-invariant variable jump height from a ~31% short hop (1-tick tap)
/// smoothly up to full height when held to apex.
pub(super) const JUMP_CUT_VELOCITY_SCALE: f32 = 0.5;
/// Unified organism energy rates at the duck's full pace (`movement.pace == 1.0`):
/// - Standing still on dry ground refills empty -> full in 2.0 s (`+0.50/s`).
/// - Full walk (`Gait::Pace(1.0)` / `Gait::Run`) recovers gently at
///   `WALK_REGEN_FRACTION` (`30%` of standing = `+0.15/s`, ~6.7 s empty -> full),
///   linearly tapering from `+0.50/s` at rest so walking between obstacles
///   recharges burst-sprints and jumps without requiring a full stop.
/// - Running (`Gait::Sprint`) while grounded drains `-0.25/s` (~4.0 s sprint),
///   degrading cleanly to walk speed when exhausted (and staying at `0` until
///   Run is released).
/// - Ledge hanging drains `-0.25/s` (4.0 s from full -> `OutOfGrip`).
/// - Jumping spends `0.12` upfront plus `0.19/s` while holding Jump through
///   ascent (~`0.20` full jump, ~`0.12` short hop). Jumping below `0.20` energy
///   smoothly scales launch velocity down to `0.65x` (`~42%` height).
/// - Wall-jumping requires live vertical wall contact (or a ledge hang) plus
///   deliberate directional input away from the wall (`>= 0.5`) and at least
///   `WALL_JUMP_MIN_ENERGY` (`0.08`). It spends `0.17` upfront plus the same
///   `0.19/s` ascent hold (`~0.25` full kick, scaling down to `0.65x` between
///   `0.08` and `0.25` and refusing kicks below `0.08` so climbs stay bounded).
pub(super) const WALK_REGEN_FRACTION: f32 = 0.30;
pub(super) const SPRINT_DRAIN_PER_SECOND: f32 = 0.25;
pub(super) const JUMP_TAKEOFF_ENERGY: f32 = 0.12;
/// Ascent-hold energy drain at full pace (`pace = 1.0`, where full rise takes
/// `0.424 s`), spending `~0.08` across a full jump (`0.20` total with takeoff,
/// ~5 consecutive full jumps before fatigue) at every aspect ratio and gravity.
pub(super) const JUMP_HOLD_ENERGY_PER_SECOND: f32 = 0.19;
pub(super) const JUMP_FULL_ENERGY: f32 = 0.20;
pub(super) const JUMP_EXHAUSTED_VELOCITY_SCALE: f32 = 0.65;
/// Strict Transformice-style wall-jump parameters (all scale with `movement.pace`).
pub(super) const WALL_JUMP_AWAY_THRESHOLD: f32 = 0.5;
pub(super) const WALL_JUMP_AWAY_SPEED_FRACTION: f32 = 0.45;
pub(super) const WALL_JUMP_TAKEOFF_ENERGY: f32 = 0.17;
pub(super) const WALL_JUMP_FULL_ENERGY: f32 = 0.25;
pub(super) const WALL_JUMP_MIN_ENERGY: f32 = 0.08;
/// Wall-slide downward braking applied only while airborne, dry, falling, and
/// actively pushing into a steep vertical wall.
pub(super) const WALL_SLIDE_PUSH_THRESHOLD: f32 = 0.1;
pub(super) const WALL_SLIDE_MAX_FALL_RADII: f32 = 9.0;
pub(super) const WALL_SLIDE_DAMPING: f32 = 14.0;
// A stroke must overcome the fully submerged hull's buoyancy. Its duration
// and downward speed are bounded; releasing restores ordinary flotation.
const DIVE_GRAVITY_FRACTION: f32 = 2.5;

pub(super) struct PlayerControl {
    pub session: Option<(u64, u8)>,
    pub move_milli: i16,
    pub jump_held: bool,
    pub jump_pending: bool,
    pub jump_cut_armed: bool,
    pub run_held: bool,
    pub dive_held: bool,
    pub facing: f32,
    /// The tick the exit opens on. A brain's has no timer and stays at
    /// `u64::MAX` until `DuckEvent::open_exit` opens it.
    pub exit_at_tick: u64,
    pub swim_strokes: u32,
    pub next_swim_tick: u64,
    pub dive_ticks_left: u32,
    pub dive_recharging: bool,
    pub diving: bool,
    /// Submerged ticks where Dive was held with reserve available, but held Jump
    /// took precedence and suppressed the dive stroke.
    pub dive_suppressed_ticks: u32,
}

impl PlayerControl {
    /// Control of a duck that moves as `movement`, with a full dive left.
    pub fn new(
        session: Option<(u64, u8)>,
        facing: f32,
        exit_at_tick: u64,
        movement: &Movement,
    ) -> Self {
        Self {
            session,
            move_milli: 0,
            jump_held: false,
            jump_pending: false,
            jump_cut_armed: false,
            run_held: false,
            dive_held: false,
            facing,
            exit_at_tick,
            swim_strokes: 0,
            next_swim_tick: 0,
            dive_ticks_left: movement.ticks(DIVE_TICKS),
            dive_recharging: false,
            diving: false,
            dive_suppressed_ticks: 0,
        }
    }

    /// Applies a one-shot upward velocity cut when Jump is released while
    /// ascending from a ground jump, keeping the armed flag synced with ground,
    /// water, and apex transitions.
    pub fn jump_cut_delta(
        &mut self,
        observed: Observation,
        submerged: f64,
        jumped_this_tick: bool,
    ) -> f32 {
        if jumped_this_tick {
            self.jump_cut_armed = submerged < SWIM_MIN_IMMERSION;
            return 0.0;
        }
        if !self.jump_cut_armed {
            return 0.0;
        }
        if submerged >= SWIM_MIN_IMMERSION || observed.velocity.y <= 0.0 {
            self.jump_cut_armed = false;
            return 0.0;
        }
        if !self.jump_held {
            self.jump_cut_armed = false;
            return -observed.velocity.y * (1.0 - JUMP_CUT_VELOCITY_SCALE);
        }
        0.0
    }

    pub fn water_delta(
        &mut self,
        movement: &Movement,
        radius: f32,
        observed: Observation,
        submerged: f64,
        tick: u64,
    ) -> f32 {
        self.diving = false;
        // Releasing Down underwater cannot refill the allowance. At the
        // surface, two seconds of rest at the duck's full pace restores a
        // completely spent dive.
        let full = movement.ticks(DIVE_TICKS);
        if !self.dive_held && submerged <= 0.55 {
            self.dive_ticks_left = (self.dive_ticks_left + 2).min(full);
            if self.dive_ticks_left == full {
                self.dive_recharging = false;
            }
        }
        if observed.grounded || submerged < SWIM_MIN_IMMERSION {
            return 0.0;
        }
        // Jump wins over Down. Cooldown survives releases, water exits, and
        // landings, so mashing/edge transitions cannot bypass the cadence.
        if self.jump_held {
            if self.dive_held && !self.dive_recharging && self.dive_ticks_left > 0 {
                self.dive_suppressed_ticks = self.dive_suppressed_ticks.saturating_add(1);
            }
            if tick < self.next_swim_tick {
                return 0.0;
            }
            // A stroke rises at 15 radii a second at the duck's full pace.
            let kick = (radius * 15.0 * movement.pace - observed.velocity.y)
                .clamp(0.0, radius * 12.0 * movement.pace);
            if kick > 0.0 {
                self.next_swim_tick = tick + u64::from(movement.ticks(SWIM_COOLDOWN_TICKS));
                self.swim_strokes += 1;
            }
            kick
        } else if self.dive_held && !self.dive_recharging && self.dive_ticks_left > 0 {
            self.diving = true;
            self.dive_ticks_left -= 1;
            self.dive_recharging = self.dive_ticks_left == 0;
            (-movement.gravity * DIVE_GRAVITY_FRACTION * DT)
                .max(-radius * 8.0 * movement.pace - observed.velocity.y)
                .min(0.0)
        } else {
            0.0
        }
    }
}
