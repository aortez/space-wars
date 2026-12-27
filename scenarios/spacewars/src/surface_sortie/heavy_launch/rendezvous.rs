//! Closed-loop orbital rendezvous, stage separation, microgravity EVA, and
//! real Spacewars starship boarding controller built on top of the canonical
//! `CrewLauncher`.
//!
//! Uses only live physical observations and ordinary 60 Hz player controls:
//! `CrewLauncher` handles pad assembly, sled locking, tank mounting, fuel
//! pressing, and crew harness latching; `RendezvousLauncher` then waits for
//! the live orbital phase window, flies a real `±5°` gimbaled gravity turn to
//! main engine cut-off (`MECO`), coasts up the transfer ellipse, unlatches the
//! crew harness (`S`), executes a microgravity suit-RCS EVA approach (`A/D` +
//! `Space`) to either real hull hatch `(±8, -5)`, boards the orbiting
//! Spacewars starship (`X`), and flies it away under its own main engine.

use super::*;
use engine_rapier::spaceling::shelter::crew_launch::CrewLaunchStage;

/// Target prograde orbital phase window (`lead_ccw` = angle CCW from pad to
/// orbiting starship, radians) at ignition on the canonical 60 m trial so the
/// prograde gravity turn and transfer ellipse crest right alongside the ship.
const LAUNCH_PHASE_MIN: f32 = 0.42;
const LAUNCH_PHASE_MAX: f32 = 0.62;
/// Duration (ticks at 60 Hz) of triumphant starship flight after boarding.
const ABOARD_FLIGHT_TICKS: u32 = 180;

/// Returns `(window_open, eta_seconds)` for launching from `booster` to
/// intercept `ship_pos` in prograde (clockwise) circular orbit around `planet`.
pub(super) fn orbital_launch_window(
    booster: Vec2,
    ship_pos: Vec2,
    planet_center: Vec2,
    planet_omega: f32,
    mu: f32,
    target_orbit_r: f32,
    combat_enabled: bool,
) -> (bool, f32) {
    let r_pad = (booster - planet_center).normalized();
    let r_ship = (ship_pos - planet_center).normalized();
    let lead_ccw = signed_angle(r_pad, r_ship);
    let ship_r = (ship_pos - planet_center).length().max(target_orbit_r);
    let omega_orb = libm::sqrtf(mu / (ship_r * ship_r * ship_r).max(1.0));
    let (phase_min, phase_max) = if combat_enabled {
        let center = (omega_orb * 3.8).clamp(0.32, 0.72);
        (center - 0.12, center + 0.12)
    } else {
        (LAUNCH_PHASE_MIN, LAUNCH_PHASE_MAX)
    };
    if (phase_min..=phase_max).contains(&lead_ccw) {
        return (true, 0.0);
    }
    let closing_rate = (omega_orb + planet_omega).abs().max(0.01);
    let mut ahead = lead_ccw - phase_max;
    while ahead < 0.0 {
        ahead += core::f32::consts::TAU;
    }
    while ahead >= core::f32::consts::TAU {
        ahead -= core::f32::consts::TAU;
    }
    (false, ahead / closing_rate)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendezvousStage {
    Assemble(CrewLaunchStage),
    WaitWindow,
    GravityTurn,
    Coast,
    Separate,
    EvaApproach,
    BoardShip,
    AboardFlight,
    Complete,
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct RendezvousLauncher {
    player: usize,
    crew: Option<CrewLauncher>,
    stage: RendezvousStage,
    separate_pulse: bool,
    board_pulse: bool,
    burn_ticks: u32,
    eva_ticks: u32,
    aboard_ticks: u32,
}

impl RendezvousLauncher {
    pub fn stage(&self) -> RendezvousStage {
        self.stage
    }

    /// Resume autonomous orbital rendezvous (or scratch-ship ascent & stage
    /// separation) for `player` without mutating physics.
    pub(crate) fn resume_for(state: &SurfaceSortieState, player: usize) -> Option<Self> {
        let obs = state.heavy_launch(player)?;
        if !obs.orbital_target && !obs.scratch_ship {
            return None;
        }
        if obs.boarded {
            return Some(Self {
                player,
                crew: None,
                stage: if state.combat_enabled() {
                    RendezvousStage::Complete
                } else {
                    RendezvousStage::AboardFlight
                },
                separate_pulse: false,
                board_pulse: false,
                burn_ticks: 0,
                eva_ticks: 0,
                aboard_ticks: 0,
            });
        }
        if obs.broken || (!obs.scratch_ship && obs.target_ship.is_none()) {
            return Some(Self {
                player,
                crew: None,
                stage: RendezvousStage::Stopped,
                separate_pulse: false,
                board_pulse: false,
                burn_ticks: 0,
                eva_ticks: 0,
                aboard_ticks: 0,
            });
        }
        if !obs.airborne {
            if obs.ready {
                return Some(Self {
                    player,
                    crew: None,
                    stage: RendezvousStage::WaitWindow,
                    separate_pulse: false,
                    board_pulse: false,
                    burn_ticks: 0,
                    eva_ticks: 0,
                    aboard_ticks: 0,
                });
            }
            let crew = state.crew_launch_controller_for(player)?;
            let stage = if crew.stage() == CrewLaunchStage::Stopped {
                RendezvousStage::Stopped
            } else {
                RendezvousStage::Assemble(crew.stage())
            };
            return Some(Self {
                player,
                crew: Some(crew),
                stage,
                separate_pulse: false,
                board_pulse: false,
                burn_ticks: 0,
                eva_ticks: 0,
                aboard_ticks: 0,
            });
        }
        let stage = if obs.scratch_ship {
            if obs.scratch_deploy_ready {
                RendezvousStage::BoardShip
            } else if obs.harnessed {
                if obs.burning || obs.remaining > 0.0 {
                    RendezvousStage::GravityTurn
                } else {
                    RendezvousStage::Coast
                }
            } else {
                RendezvousStage::Stopped
            }
        } else if obs.harnessed {
            if obs.burning {
                RendezvousStage::GravityTurn
            } else {
                RendezvousStage::Coast
            }
        } else if obs.orbital_ready {
            RendezvousStage::BoardShip
        } else {
            RendezvousStage::EvaApproach
        };
        Some(Self {
            player,
            crew: None,
            stage,
            separate_pulse: false,
            board_pulse: false,
            burn_ticks: 0,
            eva_ticks: 0,
            aboard_ticks: 0,
        })
    }

    /// Compute one 60 Hz action packet using only ordinary surface, hand,
    /// tool, valve, transfer, and ship flight controls.
    pub(crate) fn actions(&mut self, state: &SurfaceSortieState) -> Option<[Action; 3]> {
        let player = self.player;
        let pilot = state.pilots.get(player)?;
        let owner = pilot.owner;
        let neutral = || SurfaceSortieAction::default().with_launch(owner, false, false);
        let obs = state.heavy_launch(player)?;
        if !obs.orbital_target && !obs.scratch_ship {
            self.stage = RendezvousStage::Stopped;
            return Some(neutral());
        }

        // Handle assembly phase via canonical CrewLauncher until harness latch
        // makes the pad ready for orbital launch window wait (or immediate
        // scratch-ship liftoff).
        if let RendezvousStage::Assemble(_) = self.stage {
            if obs.broken || (!obs.scratch_ship && obs.target_ship.is_none()) {
                self.stage = RendezvousStage::Stopped;
                return Some(neutral());
            }
            if obs.ready {
                self.crew = None;
                self.stage = RendezvousStage::WaitWindow;
                return Some(neutral());
            } else {
                let crew = self.crew.as_mut()?;
                let actions = state.crew_launcher_actions_for(player, crew)?;
                match crew.stage() {
                    CrewLaunchStage::Stopped => {
                        self.stage = RendezvousStage::Stopped;
                        return Some(neutral());
                    }
                    CrewLaunchStage::Ignite => {
                        // Intercept right before vertical escape ignition so we
                        // wait for the orbiting starship's launch window.
                        self.crew = None;
                        self.stage = RendezvousStage::WaitWindow;
                        return Some(neutral());
                    }
                    other => {
                        self.stage = RendezvousStage::Assemble(other);
                        return Some(actions);
                    }
                }
            }
        }

        if matches!(
            self.stage,
            RendezvousStage::Complete | RendezvousStage::Stopped
        ) {
            return Some(neutral());
        }

        let heavy = state.world.terrain.heavy_launch(player)?;
        let planet_index = heavy.planet;
        let target_orbit_r = heavy.orbit_radius;
        let planet = &state.world.planets[planet_index];
        let planet_center = planet.position;
        let planet_vel = state.planet_frame(planet_index).linear_velocity;
        let dt = STEP.as_secs_f32();
        let mu = crate::GRAVITY * planet.mass / dt;

        // Post-boarding starship flight (in live combat matches, hand straight
        // back to the player or MissionBot on the boarding tick).
        if obs.boarded {
            if state.combat_enabled() {
                self.stage = RendezvousStage::Complete;
                return Some(neutral());
            }
            if !matches!(self.stage, RendezvousStage::AboardFlight) {
                self.stage = RendezvousStage::AboardFlight;
                self.aboard_ticks = 0;
            }
            if !pilot.controls_armed {
                // Spacewars requires one neutral frame after boarding to re-arm
                // vehicle controls cleanly.
                return Some(neutral());
            }
            self.aboard_ticks += 1;
            if self.aboard_ticks > ABOARD_FLIGHT_TICKS {
                self.stage = RendezvousStage::Complete;
                return Some(neutral());
            }
            let ship_body = state
                .world
                .physics
                .world
                .motion(state.world.physics.ship_body(pilot.vehicle.0))?;
            let up = (ship_body.position - planet_center).normalized();
            let prograde = Vec2::new(up.y, -up.x);
            // Point the starship 35° outward of prograde and burn away cleanly.
            let desired_dir = (prograde * 0.82 + up * 0.57).normalized();
            let desired_angle = rotation_for_direction(desired_dir);
            let err = wrap_angle(desired_angle - ship_body.angle);
            let turn = (-(err * 2.5 - ship_body.angular_velocity * 0.6)).clamp(-1.0, 1.0);
            let thrust = err.abs() < 0.7;
            return Some(
                SurfaceSortieAction {
                    horizontal: turn,
                    primary_held: thrust,
                    ..Default::default()
                }
                .with_launch(owner, false, false),
            );
        }

        // Scratch-built StarshipCore ascent & vacuum stage separation (no
        // pre-placed orbiting starship to rendezvous with).
        if obs.scratch_ship {
            match self.stage {
                RendezvousStage::WaitWindow => {
                    if obs.broken
                        || !obs.harnessed
                        || !obs.mounted
                        || !obs.core_mounted
                        || !obs.sled_locked
                        || obs.sills.iter().any(Option::is_none)
                    {
                        self.stage = RendezvousStage::Stopped;
                        return Some(neutral());
                    }
                    if !obs.ready {
                        return Some(neutral());
                    }
                    self.stage = RendezvousStage::GravityTurn;
                    self.burn_ticks = 0;
                    return Some(SurfaceSortieAction::default().with_launch(owner, false, true));
                }
                RendezvousStage::GravityTurn => {
                    if obs.scratch_deploy_ready {
                        self.stage = RendezvousStage::BoardShip;
                        self.board_pulse = true;
                        return Some(
                            SurfaceSortieAction {
                                interact_held: true,
                                ..Default::default()
                            }
                            .with_launch(owner, false, false),
                        );
                    }
                    if !obs.harnessed {
                        self.stage = RendezvousStage::Stopped;
                        return Some(neutral());
                    }
                    if obs.airborne {
                        self.burn_ticks += 1;
                    }
                    let booster_motion = state.world.physics.world.motion(heavy.booster.body())?;
                    let rel_pos = booster_motion.position - planet_center;
                    let rel_vel = booster_motion.linear_velocity - planet_vel;
                    let apogee = kepler_apogee_radius(rel_pos, rel_vel, mu);
                    let thick_atmo = obs.deploy_altitude > 45.0;
                    let target_apogee_r =
                        planet.radius + obs.deploy_altitude + if thick_atmo { 30.0 } else { 24.0 };
                    let min_cutoff_height = if thick_atmo {
                        obs.deploy_altitude * 0.70
                    } else {
                        14.0
                    };
                    let fuel_spent = obs.airborne && self.burn_ticks > 2 && !obs.burning;
                    if fuel_spent
                        || (obs.airborne
                            && obs.height >= min_cutoff_height
                            && apogee >= target_apogee_r)
                    {
                        self.stage = RendezvousStage::Coast;
                        return Some(neutral());
                    }
                    // Climb cleanly vertically clear of the gantry deck, then
                    // pitch ~18 deg prograde so the scratch-built starship
                    // carries clean orbital momentum into vacuum space.
                    let steer = if !obs.airborne || obs.height < 3.0 {
                        0.0
                    } else {
                        let upright = libm::atan2f(rel_pos.y, rel_pos.x);
                        let target_pitch = 0.32;
                        let desired = upright - target_pitch;
                        let err = wrap_angle(desired - booster_motion.angle);
                        (-(err * 4.0)).clamp(-1.0, 1.0)
                    };
                    return Some(
                        SurfaceSortieAction {
                            horizontal: steer,
                            ..Default::default()
                        }
                        .with_launch(owner, false, true),
                    );
                }
                RendezvousStage::Coast => {
                    if obs.scratch_deploy_ready {
                        self.stage = RendezvousStage::BoardShip;
                        self.board_pulse = true;
                        return Some(
                            SurfaceSortieAction {
                                interact_held: true,
                                ..Default::default()
                            }
                            .with_launch(owner, false, false),
                        );
                    }
                    if !obs.harnessed {
                        self.stage = RendezvousStage::Stopped;
                    }
                    return Some(neutral());
                }
                RendezvousStage::BoardShip => {
                    if !obs.scratch_deploy_ready {
                        self.stage = if obs.harnessed {
                            RendezvousStage::Coast
                        } else {
                            RendezvousStage::Stopped
                        };
                        return Some(neutral());
                    }
                    self.board_pulse = !self.board_pulse;
                    return Some(
                        SurfaceSortieAction {
                            interact_held: self.board_pulse,
                            ..Default::default()
                        }
                        .with_launch(owner, false, false),
                    );
                }
                _ => {
                    self.stage = RendezvousStage::Stopped;
                    return Some(neutral());
                }
            }
        }

        let Some(ship_pos) = obs.target_ship else {
            self.stage = RendezvousStage::Stopped;
            return Some(neutral());
        };
        let ship_body = state
            .world
            .physics
            .world
            .motion(state.world.physics.ship_body(pilot.vehicle.0))?;
        let ship_vel = ship_body.linear_velocity;

        match self.stage {
            RendezvousStage::WaitWindow => {
                if obs.broken
                    || !obs.harnessed
                    || !obs.mounted
                    || !obs.sled_locked
                    || obs.sills.iter().any(Option::is_none)
                {
                    self.stage = RendezvousStage::Stopped;
                    return Some(neutral());
                }
                if !obs.ready {
                    return Some(neutral());
                }
                let (window_open, _) = orbital_launch_window(
                    obs.booster,
                    ship_pos,
                    planet_center,
                    state.planet_frame(planet_index).angular_velocity,
                    mu,
                    target_orbit_r,
                    state.combat_enabled(),
                );
                if window_open {
                    self.stage = RendezvousStage::GravityTurn;
                    self.burn_ticks = 0;
                    return Some(SurfaceSortieAction::default().with_launch(owner, false, true));
                }
                Some(neutral())
            }
            RendezvousStage::GravityTurn => {
                if !obs.harnessed {
                    self.stage = RendezvousStage::EvaApproach;
                    return Some(neutral());
                }
                if obs.airborne {
                    self.burn_ticks += 1;
                }
                let booster_motion = state.world.physics.world.motion(heavy.booster.body())?;
                let rel_pos = booster_motion.position - planet_center;
                let rel_vel = booster_motion.linear_velocity - planet_vel;
                let apogee = kepler_apogee_radius(rel_pos, rel_vel, mu);
                let ship_r = (ship_pos - planet_center).length().max(target_orbit_r);
                let fuel_spent = obs.airborne && self.burn_ticks > 2 && !obs.burning;
                if fuel_spent || (obs.airborne && apogee >= ship_r) {
                    self.stage = RendezvousStage::Coast;
                    return Some(neutral());
                }
                // Clear the cantilevered gantry deck vertically with zero
                // lateral gimbal kick so the 2.0 m exhaust plume never clips
                // the deck (`y = 0.94 m`), then pitch clockwise at full
                // mechanical gimbal authority (~23°/s) to build prograde
                // velocity during the ascent burn.
                let clear_h = if state.combat_enabled() { 2.8 } else { 1.6 };
                let steer = if !obs.airborne || obs.height < clear_h {
                    0.0
                } else {
                    let upright = libm::atan2f(rel_pos.y, rel_pos.x);
                    let target_pitch = if heavy.surface_radius <= 65.0 {
                        1.15
                    } else {
                        (1.15 - (heavy.surface_radius - 65.0) * 0.0045).clamp(0.74, 1.15)
                    };
                    let desired = upright - target_pitch;
                    let err = wrap_angle(desired - booster_motion.angle);
                    (-(err * 4.0)).clamp(-1.0, 1.0)
                };
                Some(
                    SurfaceSortieAction {
                        horizontal: steer,
                        ..Default::default()
                    }
                    .with_launch(owner, false, true),
                )
            }
            RendezvousStage::Coast => {
                if !obs.harnessed {
                    self.stage = RendezvousStage::EvaApproach;
                    return Some(neutral());
                }
                let snapshot = state.spaceling_snapshot(player)?;
                let rel_pos = snapshot.motion.position - planet_center;
                let radius = rel_pos.length();
                let up = rel_pos / radius.max(1e-4);
                let radial_vel = (snapshot.motion.linear_velocity - planet_vel).dot(up);
                let ship_r = (ship_pos - planet_center).length().max(target_orbit_r);
                let dist_to_ship = snapshot.motion.position.distance_to(ship_pos);
                let early_sep_r = (target_orbit_r - 28.0).max(heavy.surface_radius + 24.0);
                let min_apogee_r = (target_orbit_r - 38.0).max(heavy.surface_radius + 20.0);
                // Separate once in orbital microgravity near the live starship
                // altitude so relative radial speed is small and EVA RCS
                // matches the starship cleanly.
                let _ = dist_to_ship;
                if radius >= ship_r - 10.0
                    || (obs.foundry.is_some()
                        && radius >= early_sep_r
                        && dist_to_ship <= 34.0
                        && radial_vel <= 8.0)
                    || (radius >= ship_r - 26.0 && radial_vel <= 4.0)
                    || (radius >= min_apogee_r && radial_vel <= 1.0)
                {
                    self.stage = RendezvousStage::Separate;
                    self.separate_pulse = false;
                    return Some(
                        SurfaceSortieAction {
                            brake_held: true,
                            ..Default::default()
                        }
                        .with_launch(owner, false, false),
                    );
                }
                Some(neutral())
            }
            RendezvousStage::Separate => {
                if !obs.harnessed {
                    self.stage = RendezvousStage::EvaApproach;
                    self.eva_ticks = 0;
                    return self.eva_action(state, owner, planet_center, ship_vel);
                }
                self.separate_pulse = !self.separate_pulse;
                Some(
                    SurfaceSortieAction {
                        brake_held: self.separate_pulse,
                        ..Default::default()
                    }
                    .with_launch(owner, false, false),
                )
            }
            RendezvousStage::EvaApproach => {
                if obs.orbital_ready {
                    self.stage = RendezvousStage::BoardShip;
                    self.board_pulse = true;
                    return Some(
                        SurfaceSortieAction {
                            interact_held: true,
                            ..Default::default()
                        }
                        .with_launch(owner, false, false),
                    );
                }
                self.eva_ticks = self.eva_ticks.saturating_add(1);
                if obs.foundry.is_some() && self.eva_ticks <= 10 {
                    // Immediate prograde separation burn clears the 300 kg
                    // spent booster+tank stack before braking so the spent
                    // stage can never rear-end the pilot in microgravity.
                    return Some(
                        SurfaceSortieAction {
                            horizontal: 1.0,
                            ..Default::default()
                        }
                        .with_launch(owner, false, false),
                    );
                }
                self.eva_action(state, owner, planet_center, ship_vel)
            }
            RendezvousStage::BoardShip => {
                if !obs.orbital_ready {
                    self.stage = RendezvousStage::EvaApproach;
                    return self.eva_action(state, owner, planet_center, ship_vel);
                }
                self.board_pulse = !self.board_pulse;
                Some(
                    SurfaceSortieAction {
                        interact_held: self.board_pulse,
                        ..Default::default()
                    }
                    .with_launch(owner, false, false),
                )
            }
            RendezvousStage::Assemble(_)
            | RendezvousStage::AboardFlight
            | RendezvousStage::Complete
            | RendezvousStage::Stopped => Some(neutral()),
        }
    }

    fn eva_action(
        &mut self,
        state: &SurfaceSortieState,
        owner: PlayerId,
        planet_center: Vec2,
        ship_vel: Vec2,
    ) -> Option<[Action; 3]> {
        let snapshot = state.spaceling_snapshot(self.player)?;
        let (hatch, _dist, _rel_vel, _rel_speed) = state.orbital_hatch_approach(self.player)?;
        let pilot_pos = snapshot.motion.position;
        let pilot_vel = snapshot.motion.linear_velocity;
        let rel_pos = pilot_pos - planet_center;
        let radius = rel_pos.length().max(1e-4);
        let up = rel_pos / radius;
        let tangent = Vec2::new(up.y, -up.x);

        let to_hatch = hatch - pilot_pos;
        let err_t = to_hatch.dot(tangent);
        let err_r = to_hatch.dot(up);
        let rel_vt = (pilot_vel - ship_vel).dot(tangent);
        let rel_vr = (pilot_vel - ship_vel).dot(up);

        // First match velocity cleanly, capping closing speed as we approach
        // the airlock so we never bounce off the starship hull.
        let max_close = if to_hatch.length() > 20.0 {
            10.0
        } else if to_hatch.length() > 8.0 {
            5.5
        } else {
            2.5
        };
        // Suit RCS has no downward radial thruster: if we are above the
        // starship or rising fast enough to overshoot it, never burn prograde
        // (which adds centrifugal lift and raises apogee); brake retrograde so
        // orbital gravity arrests the climb and pulls us back down to altitude.
        let predicted_climb = if state.combat_enabled() && rel_vr > 0.0 {
            if let Some(heavy) = state.world.terrain.heavy_launch(self.player) {
                let planet = &state.world.planets[heavy.planet];
                let planet_vel = state.planet_frame(heavy.planet).linear_velocity;
                let mu = crate::GRAVITY * planet.mass / STEP.as_secs_f32();
                let pilot_vt = (pilot_vel - planet_vel).dot(tangent);
                let net_g = (mu / (radius * radius) - pilot_vt * pilot_vt / radius).max(0.5);
                ((rel_vr * rel_vr) / (2.0 * net_g)).min(rel_vr * 2.5)
            } else {
                rel_vr * 1.8
            }
        } else {
            rel_vr.max(0.0) * 1.8
        };
        let overshoot = -(err_r - predicted_climb);
        let chase_vt = (err_t * 0.70).clamp(-max_close, max_close);
        let des_vt = if overshoot > 1.5 && rel_vr > -1.8 {
            let drop_vt = -((overshoot - 1.5) * 0.75).clamp(1.5, 9.5);
            chase_vt.min(drop_vt)
        } else {
            chase_vt
        };
        let dv_t = des_vt - rel_vt;
        let horizontal = if dv_t.abs() < 0.20 {
            0.0
        } else {
            (dv_t * 0.45).clamp(-1.0, 1.0)
        };

        // Conservative outward climb curve so gravity naturally arrests our
        // vertical motion right at the hatch altitude without overshooting.
        let des_vr = if err_r > 0.4 {
            libm::sqrtf(2.0 * 0.55 * err_r).min(max_close.min(4.5))
        } else if err_r < -0.4 {
            (err_r * 0.45).clamp(-3.5, 0.0)
        } else {
            err_r * 0.5
        };
        let primary_held = err_r > -0.25 && rel_vr < des_vr - 0.25;

        Some(
            SurfaceSortieAction {
                horizontal,
                primary_held,
                ..Default::default()
            }
            .with_launch(owner, false, false),
        )
    }
}

fn wrap_angle(angle: f32) -> f32 {
    (angle + core::f32::consts::PI).rem_euclid(core::f32::consts::TAU) - core::f32::consts::PI
}

fn signed_angle(from: Vec2, to: Vec2) -> f32 {
    libm::atan2f(from.x * to.y - from.y * to.x, from.dot(to))
}

fn kepler_apogee_radius(rel_pos: Vec2, rel_vel: Vec2, mu: f32) -> f32 {
    let r = rel_pos.length().max(1e-4);
    let v2 = rel_vel.length_squared();
    let energy = 0.5 * v2 - mu / r;
    if energy >= -1e-4 {
        return f32::INFINITY;
    }
    let a = -mu / (2.0 * energy);
    let h = rel_pos.x * rel_vel.y - rel_pos.y * rel_vel.x;
    let ecc_sq = (1.0 + 2.0 * energy * h * h / (mu * mu)).max(0.0);
    a * (1.0 + libm::sqrtf(ecc_sq))
}
