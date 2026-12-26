//! Optional physical lift and a finite charge supply. Disabled in historical fixtures.
use super::*;

mod carry;
pub use carry::Carry;

pub const THRUST: f32 = 40.0;
/// Full-tank equivalent jetpack burn duration. Sized so a ground launch
/// (`JUMP_TAKEOFF_ENERGY = 0.12`) followed by continuous lift still provides
/// ~3.0 s (`0.88 * 3.4`) of jetpack thrust across Spacewars surface crossings.
pub const BURN_SECONDS: f32 = 3.4;
pub const RECHARGE_SECONDS: f32 = 4.0;
pub const RISE_SPEED: f32 = 9.0;
pub const AIR_SPEED: f32 = 10.0;
pub const AIR_ACCELERATION: f32 = 20.0;
/// Below this local gravity (m/s²), an airborne jetpack-equipped pilot is in
/// orbital/high-altitude microgravity (`h > 44 m` above Spacewars' 60 m planet)
/// and fires pure Newtonian suit RCS without surface speed clamps or phantom
/// damping toward launch-pad velocity. Surface/Clock/Lab (`18 m/s²`) stays
/// strictly above this threshold.
pub const MICROGRAVITY_EVA_MAX_G: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JetpackSnapshot {
    pub charge: f32,
    pub active: bool,
    /// Inertial velocity saved at takeoff; airborne steering uses this frame.
    pub reference_velocity: Vec2,
    /// Full-thrust equivalent time; partial thrust consumes proportionally.
    pub burn_seconds: f32,
}

#[derive(Clone)]
pub(super) struct Jetpack {
    pub active: bool,
    pub armed: bool,
    pub reference_velocity: Vec2,
    pub burn_seconds: f32,
}

impl SpacelingAssembly {
    /// Scenario-owned equipment setup; stores `charge` in the spaceling's
    /// unified energy pool so fuel persists through boarding/exiting.
    pub fn equip_jetpack(&mut self, charge: f32) -> bool {
        if !self.set_energy(charge) {
            return false;
        }
        self.jetpack = Some(Jetpack {
            active: false,
            armed: false,
            reference_velocity: Vec2::ZERO,
            burn_seconds: 0.0,
        });
        true
    }

    pub fn jetpack(&self) -> Option<JetpackSnapshot> {
        self.jetpack.as_ref().map(|pack| JetpackSnapshot {
            charge: self.energy,
            active: pack.active,
            reference_velocity: pack.reference_velocity,
            burn_seconds: pack.burn_seconds,
        })
    }
}
