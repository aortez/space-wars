//! Per-seat unified C3 ship brain host for [`SpacewarsController::C3ShipBot`].
//!
//! Pairs `MissionBot`'s strategic executive (`ShipOrders`) with a unified C3
//! ship brain (`ship_polar_v1` / `ship_controls_v1`). While C3 owns a ship
//! tick, the seat runs in [`FlightControlMode::Learned`] using ordinary
//! Spacewars controls (`encode_ship_controls`). Whenever `MissionBot` yields
//! `None` (on foot, hatch exit, escape pod, tank, recovery, or unarmed) — or
//! when no compatible ship brain is installed — control hands seamlessly back
//! to scripted `MissionBot` under [`FlightControlMode::Standard`].

use engine_agent::creature_brains::LiveCreatureDriver;
use engine_common::Action;
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{
        SurfaceSortieState,
        flight::FlightControlMode,
        ship_episode::{ShipOrders, encode_ship_controls},
    },
};
use serde::Serialize;
use spacewars_ai::combat_pilot::CombatIntent;
use std::sync::Arc;

/// Environment flag (`"0"` / `"false"` / `"off"`) that hands `weapons_free`
/// combat orders back to scripted `MissionBot` while C3 continues flying nav
/// and landing orders. Defaults to enabled (`true`) so C3 owns the full
/// mission as combat tiers come online.
const ENV_C3_SHIP_COMBAT: &str = "SPACEWARS_C3_SHIP_COMBAT";
/// Exponential per-tick decay for `took_hit_recently` (~0.3 s half-life at 60 Hz).
const HIT_RECENCY_DECAY: f32 = 0.96;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct C3ShipSeatTelemetry {
    pub brain: Option<String>,
    pub combat_enabled: bool,
    pub c3_ticks: u64,
    pub nav_ticks: u64,
    pub land_ticks: u64,
    pub combat_ticks: u64,
    pub handback_ticks: u64,
    pub last_mode: &'static str,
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

pub(super) struct C3ShipHost {
    sensor: Arc<PolarSensor>,
    combat_enabled: bool,
    seats: Vec<C3ShipSeat>,
}

fn c3_combat_enabled_from_env() -> bool {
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

impl C3ShipHost {
    pub(super) fn new(
        enabled_seats: &[bool],
        state: &SurfaceSortieState,
        settings_spec: Option<&str>,
    ) -> Self {
        let driver = crate::creature_brain_host::resolve_c3_ship_driver(settings_spec);
        Self::with_driver(enabled_seats, state, driver, c3_combat_enabled_from_env())
    }

    pub(super) fn with_driver(
        enabled_seats: &[bool],
        state: &SurfaceSortieState,
        template: Option<LiveCreatureDriver>,
        combat_enabled: bool,
    ) -> Self {
        let sensor = state
            .ship_creature_sensor_shared()
            .expect("canonical 8m Spacewars ship polar sensor");
        let seats = enabled_seats
            .iter()
            .map(|&enabled| {
                let driver = enabled.then(|| template.clone()).flatten();
                let brain = driver.as_ref().map(|d| d.slug().to_owned());
                let last_mode = if !enabled {
                    "off"
                } else if driver.is_some() {
                    "ready"
                } else {
                    "fallback"
                };
                C3ShipSeat {
                    enabled,
                    driver,
                    obs: CreatureObservation::default(),
                    driving: false,
                    last_health: None,
                    took_hit_recently: 0.0,
                    telemetry: C3ShipSeatTelemetry {
                        brain,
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

    pub(super) fn seat_enabled(&self, seat: usize) -> bool {
        self.seats.get(seat).is_some_and(|s| s.enabled)
    }

    pub(super) fn telemetry(&self, seat: usize) -> Option<&C3ShipSeatTelemetry> {
        self.seats
            .get(seat)
            .filter(|s| s.enabled)
            .map(|s| &s.telemetry)
    }

    pub(super) fn set_driver(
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
        entry.telemetry.last_mode = "ready";
        entry.driver = Some(driver);
        if entry.driving {
            entry.driving = false;
            state.set_flight_control_mode(seat, FlightControlMode::Standard);
        }
    }

    pub(super) fn release_seat(&mut self, seat: usize, state: &mut SurfaceSortieState) {
        let Some(entry) = self.seats.get_mut(seat) else {
            return;
        };
        entry.enabled = false;
        entry.driver = None;
        entry.telemetry.brain = None;
        entry.telemetry.last_mode = "off";
        if entry.driving {
            entry.driving = false;
            state.set_flight_control_mode(seat, FlightControlMode::Standard);
        }
    }

    pub(super) fn label(&self, seat: usize) -> Option<String> {
        let entry = self.seats.get(seat).filter(|s| s.enabled)?;
        match &entry.telemetry.brain {
            Some(slug) => Some(format!("C3:{slug} ({})", entry.telemetry.last_mode)),
            None => Some("C3:fallback".into()),
        }
    }

    pub(super) fn actions(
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
                "handback"
            } else {
                "fallback"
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
            entry.telemetry.last_mode = "handback";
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
            entry.telemetry.last_mode = "combat";
        } else if orders.want_land {
            entry.telemetry.land_ticks += 1;
            entry.telemetry.last_mode = "land";
        } else {
            entry.telemetry.nav_ticks += 1;
            entry.telemetry.last_mode = "nav";
        }

        let encoded = encode_ship_controls(owner, controls);
        if state.combat_enabled() {
            encoded.into_iter().collect()
        } else {
            encoded.into_iter().take(3).collect()
        }
    }
}
