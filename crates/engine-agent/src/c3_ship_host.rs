//! Per-seat unified C3 ship brain host for [`engine_common::SpacewarsController::C3ShipBot`].
//!
//! Shared by both live interactive `engine-client` Spacewars matches and
//! headless `engine-agent match-bench` evaluations so both execute identical
//! control, observation, and handback logic:
//!
//! - Pairs `MissionBot`'s strategic executive (`ShipOrders`) with a unified C3
//!   ship brain (`ship_polar_v2` / `ship_controls_v1`).
//! - Switches the seat to [`FlightControlMode::Learned`] while C3 flies using
//!   ordinary Spacewars controls (`encode_ship_controls`).
//! - Restores [`FlightControlMode::Standard`] and resets recurrent state
//!   whenever `MissionBot` hands back (on foot, hatch exit, escape pod, tank,
//!   recovery, or unarmed) or when no compatible ship brain is installed.

use crate::creature_brains::{self, CreatureBrainEntry, LiveCreatureDriver};
use engine_common::{Action, CreatureTask, brain_controls::BodyProfile};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{
        SurfaceSortieState,
        flight::FlightControlMode,
        ship_episode::{ShipOrders, encode_ship_controls},
    },
};
use serde::{Deserialize, Serialize};
use spacewars_ai::combat_pilot::CombatIntent;
use std::{path::Path, sync::Arc};

/// Environment flag (`"0"` / `"false"` / `"off"`) that hands `weapons_free`
/// combat orders back to scripted `MissionBot` while C3 continues flying nav
/// and landing orders. Defaults to enabled (`true`) so C3 owns the full
/// mission as combat tiers come online.
pub const ENV_C3_SHIP_COMBAT: &str = "SPACEWARS_C3_SHIP_COMBAT";
/// Exponential per-tick decay for `took_hit_recently` (~0.3 s half-life at 60 Hz).
const HIT_RECENCY_DECAY: f32 = 0.96;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct C3ShipSeatTelemetry {
    pub brain: Option<String>,
    pub brain_generation: Option<u32>,
    pub combat_enabled: bool,
    pub c3_ticks: u64,
    pub nav_ticks: u64,
    pub land_ticks: u64,
    pub combat_ticks: u64,
    pub handback_ticks: u64,
    pub last_mode: String,
}

struct C3ShipSeat {
    enabled: bool,
    driver: Option<LiveCreatureDriver>,
    obs: CreatureObservation,
    driving: bool,
    last_health: Option<f32>,
    took_hit_recently: f32,
    telemetry: C3ShipSeatTelemetry,
}

pub struct C3ShipHost {
    sensor: Arc<PolarSensor>,
    combat_enabled: bool,
    seats: Vec<C3ShipSeat>,
}

/// Reads `SPACEWARS_C3_SHIP_COMBAT`, defaulting to `true` (full C3 control).
pub fn c3_combat_enabled_from_env() -> bool {
    match std::env::var(ENV_C3_SHIP_COMBAT) {
        Ok(val) => {
            let v = val.trim();
            !(v == "0"
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("no"))
        }
        Err(_) => true,
    }
}

/// Resolves a `SpacewarsShip` brain driver and its recorded generation from
/// `lib_dir` (or built-in roster).
///
/// - When `spec` is `Some` and not `"none"` / `"off"` / `"scripted"`, loads
///   that exact slug, ID, `builtin:<slug>`, or file path (returning `Err` if
///   missing or incompatible).
/// - When `spec` is `None` (or empty), auto-selects the highest-generation
///   compatible `SpacewarsShip` brain in `lib_dir` (breaking ties by slug), or
///   a bundled built-in ship brain, or `Ok(None)` if none exist.
pub fn resolve_ship_driver(
    lib_dir: Option<&Path>,
    spec: Option<&str>,
) -> Result<Option<(LiveCreatureDriver, Option<u32>)>, String> {
    if let Some(raw) = spec.map(str::trim).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("none")
            || raw.eq_ignore_ascii_case("off")
            || raw.eq_ignore_ascii_case("scripted")
        {
            return Ok(None);
        }
        let entry = if raw.starts_with(creature_brains::BUILTIN_PREFIX) {
            creature_brains::load_builtin(raw).map_err(|e| e.to_string())?
        } else {
            let dir = lib_dir.unwrap_or_else(|| Path::new("."));
            creature_brains::load_spec(dir, raw).map_err(|e| e.to_string())?
        };
        if entry.origin.task != CreatureTask::SpacewarsShip {
            return Err(format!(
                "brain '{}' targets task {}, expected spacewars-ship",
                entry.slug,
                entry.origin.task.slug()
            ));
        }
        let generation = entry.origin.generation;
        let driver = LiveCreatureDriver::from_entry(&entry, BodyProfile::ship())
            .map_err(|e| e.to_string())?;
        return Ok(Some((driver, generation)));
    }

    if let Some(dir) = lib_dir {
        let mut entries: Vec<CreatureBrainEntry> = creature_brains::list(dir)
            .entries
            .into_iter()
            .filter(|entry| entry.origin.task == CreatureTask::SpacewarsShip)
            .collect();
        entries.sort_by(|a, b| {
            b.origin
                .generation
                .unwrap_or(0)
                .cmp(&a.origin.generation.unwrap_or(0))
                .then_with(|| b.slug.cmp(&a.slug))
        });
        for entry in entries {
            let generation = entry.origin.generation;
            if let Ok(driver) = LiveCreatureDriver::from_entry(&entry, BodyProfile::ship()) {
                return Ok(Some((driver, generation)));
            }
        }
    }

    if let Some(driver) =
        creature_brains::load_builtin_roster(Some(CreatureTask::SpacewarsShip), BodyProfile::ship())
            .into_iter()
            .next()
    {
        return Ok(Some((driver, None)));
    }

    Ok(None)
}

impl C3ShipHost {
    pub fn with_driver(
        enabled_seats: &[bool],
        state: &SurfaceSortieState,
        template: Option<LiveCreatureDriver>,
        brain_generation: Option<u32>,
        combat_enabled: bool,
    ) -> Self {
        let per_seat: Vec<Option<(LiveCreatureDriver, Option<u32>)>> = enabled_seats
            .iter()
            .map(|&enabled| {
                enabled
                    .then(|| template.clone().map(|d| (d, brain_generation)))
                    .flatten()
            })
            .collect();
        Self::with_seat_drivers(enabled_seats, &per_seat, state, combat_enabled)
    }

    pub fn with_seat_drivers(
        enabled_seats: &[bool],
        seat_drivers: &[Option<(LiveCreatureDriver, Option<u32>)>],
        state: &SurfaceSortieState,
        combat_enabled: bool,
    ) -> Self {
        let sensor = state
            .ship_creature_sensor_shared()
            .expect("canonical 8m Spacewars ship polar sensor");
        let seats = enabled_seats
            .iter()
            .enumerate()
            .map(|(seat, &enabled)| {
                let (driver, generation) = if enabled {
                    match seat_drivers.get(seat).and_then(|opt| opt.as_ref()) {
                        Some((d, g)) => (Some(d.clone()), *g),
                        None => (None, None),
                    }
                } else {
                    (None, None)
                };
                let brain = driver.as_ref().map(|d| d.slug().to_owned());
                let last_mode = if !enabled {
                    "off"
                } else if driver.is_some() {
                    "ready"
                } else {
                    "fallback"
                }
                .to_owned();
                C3ShipSeat {
                    enabled,
                    driver,
                    obs: CreatureObservation::default(),
                    driving: false,
                    last_health: None,
                    took_hit_recently: 0.0,
                    telemetry: C3ShipSeatTelemetry {
                        brain,
                        brain_generation: generation,
                        combat_enabled,
                        last_mode,
                        ..Default::default()
                    },
                }
            })
            .collect();
        Self {
            sensor,
            combat_enabled,
            seats,
        }
    }

    pub fn seat_enabled(&self, seat: usize) -> bool {
        self.seats.get(seat).is_some_and(|s| s.enabled)
    }

    pub fn telemetry(&self, seat: usize) -> Option<&C3ShipSeatTelemetry> {
        self.seats
            .get(seat)
            .filter(|s| s.enabled)
            .map(|s| &s.telemetry)
    }

    pub fn set_driver(
        &mut self,
        seat: usize,
        state: &mut SurfaceSortieState,
        mut driver: LiveCreatureDriver,
    ) {
        let Some(entry) = self.seats.get_mut(seat) else {
            return;
        };
        driver.reset();
        entry.enabled = true;
        entry.telemetry.brain = Some(driver.slug().to_owned());
        entry.telemetry.brain_generation = None;
        entry.telemetry.last_mode = "ready".into();
        entry.driver = Some(driver);
        if entry.driving {
            entry.driving = false;
            state.set_flight_control_mode(seat, FlightControlMode::Standard);
        }
    }

    pub fn release_seat(&mut self, seat: usize, state: &mut SurfaceSortieState) {
        let Some(entry) = self.seats.get_mut(seat) else {
            return;
        };
        entry.enabled = false;
        entry.driver = None;
        entry.telemetry.brain = None;
        entry.telemetry.brain_generation = None;
        entry.telemetry.last_mode = "off".into();
        if entry.driving {
            entry.driving = false;
            state.set_flight_control_mode(seat, FlightControlMode::Standard);
        }
    }

    pub fn label(&self, seat: usize) -> Option<String> {
        let entry = self.seats.get(seat).filter(|s| s.enabled)?;
        match &entry.telemetry.brain {
            Some(slug) => Some(format!("C3:{slug} ({})", entry.telemetry.last_mode)),
            None => Some("C3:fallback".into()),
        }
    }

    pub fn actions(
        &mut self,
        seat: usize,
        state: &mut SurfaceSortieState,
        orders: Option<ShipOrders>,
        fallback: CombatIntent,
    ) -> Vec<Action> {
        let owner = PlayerId::from_index(seat).expect("valid spacewars seat");
        let Some(entry) = self.seats.get_mut(seat) else {
            return fallback.encode(owner).to_vec();
        };
        if !entry.enabled {
            return fallback.encode(owner).to_vec();
        }

        // Update hit-recency trace whenever the ship exists in flight form.
        if let Some(flight) = state.free_flight_observation(seat) {
            entry.took_hit_recently *= HIT_RECENCY_DECAY;
            if let Some(prev) = entry.last_health
                && flight.health + 1e-3 < prev
            {
                entry.took_hit_recently = 1.0;
            }
            entry.last_health = Some(flight.health);
        } else {
            entry.last_health = None;
            entry.took_hit_recently = 0.0;
        }

        let allowed_orders = orders.filter(|o| self.combat_enabled || !o.weapons_free);
        let can_drive = allowed_orders.is_some()
            && entry.driver.is_some()
            && state.can_drive_ship_c3(seat)
            && state.controls_armed(seat);

        if !can_drive {
            if entry.driving {
                entry.driving = false;
                state.set_flight_control_mode(seat, FlightControlMode::Standard);
                if let Some(driver) = &mut entry.driver {
                    driver.reset();
                }
            }
            entry.telemetry.handback_ticks += 1;
            entry.telemetry.last_mode = if entry.driver.is_some() {
                "handback".into()
            } else {
                "fallback".into()
            };
            return fallback.encode(owner).to_vec();
        }

        let orders = allowed_orders.unwrap();
        let driver = entry.driver.as_mut().unwrap();
        if !entry.driving {
            state.set_flight_control_mode(seat, FlightControlMode::Learned);
            driver.reset();
            entry.driving = true;
        }

        if state
            .ship_creature_observation_with_orders_into(
                seat,
                &self.sensor,
                orders,
                driver.last_ship_controls(),
                entry.took_hit_recently,
                &mut entry.obs,
            )
            .is_err()
        {
            entry.driving = false;
            state.set_flight_control_mode(seat, FlightControlMode::Standard);
            driver.reset();
            entry.telemetry.handback_ticks += 1;
            entry.telemetry.last_mode = "handback".into();
            return fallback.encode(owner).to_vec();
        }

        let mut controls = driver.decide_ship(&entry.obs);
        if !orders.weapons_free {
            controls.laser = false;
            controls.cannon = false;
        }

        entry.telemetry.c3_ticks += 1;
        if orders.weapons_free {
            entry.telemetry.combat_ticks += 1;
            entry.telemetry.last_mode = "combat".into();
        } else if orders.want_land {
            entry.telemetry.land_ticks += 1;
            entry.telemetry.last_mode = "land".into();
        } else {
            entry.telemetry.nav_ticks += 1;
            entry.telemetry.last_mode = "nav".into();
        }

        let encoded = encode_ship_controls(owner, controls);
        if state.combat_enabled() {
            encoded.into_iter().collect()
        } else {
            encoded.into_iter().take(3).collect()
        }
    }
}
