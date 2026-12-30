//! Strategic order bridge from [`MaterialMissionPilot`] to the unified C3 ship
//! brain (`ship_polar_v2` / `ship_controls_v1`).
//!
//! `MissionBot` continues to own every high-level strategic choice (planet
//! selection, sun/tank/turret keep-out, cover-aware landing site choice,
//! pursuit/disengagement, assault/raid/repair/colonize, and on-foot tasks).
//! After each mission tick, [`MaterialMissionPilot::derive_ship_orders`]
//! translates the chosen ship-flight goal into orthogonal [`ShipOrders`] so a
//! C3 ship host can fly and fight directly with ordinary physics while handing
//! non-ship phases (on-foot flag capture, hatch exit, escape pod, tank driving,
//! and recovery) seamlessly back to scripted `MissionBot`.

use super::*;
use crate::tactical_sortie::TacticalGoal;
use scenario_spacewars::surface_sortie::{
    FOUNDRY_REPAIR_RANGE, LandingPhase,
    ship_episode::{ShipFireTarget, ShipOrders},
};

/// Resting ship center height above raw ground spots (foundry / outpost pads),
/// matching `find_landable_pad` in `ship_training.rs`.
const PAD_COM_HEIGHT: f32 = 2.5;
/// Cosine threshold (~31.8 deg) for switching from orbital arc transit to direct
/// touchdown descent (`want_land = true`).
const DIRECT_LANDING_COS: f32 = 0.85;
/// Maximum angular step (radians) for an orbital arc waypoint around a planet.
const ORBIT_ARC_STEP: f32 = 0.55;
/// Default orbital transit altitude above a planet while arcing to a pad.
const ORBIT_ARC_ALTITUDE: f32 = 60.0;
/// Standoff firing post range used by `MissionGoal::Assault`.
const ASSAULT_POST_RANGE: f32 = 160.0;
const ASSAULT_POST_SWING: f32 = 0.6;
/// Standoff firing post ranges used by `MissionGoal::Raid`.
const RAID_TURRET_POST_RANGE: f32 = 104.0;
const RAID_CANOPY_POST_RANGE: f32 = 108.0;
const RAID_POST_SWING: f32 = 0.55;
/// Maximum landed distance for `MissionGoal::Colonize` disembark handback.
const COLONIZE_DISEMBARK_RANGE: f32 = 10.0;

/// The angle from `from` to `to`, counterclockwise positive.
fn signed_angle(from: Vec2, to: Vec2) -> f32 {
    libm::atan2f(from.x * to.y - from.y * to.x, from.dot(to))
}

fn nav_order(goal: Vec2, velocity: Vec2, want_land: bool) -> ShipOrders {
    ShipOrders {
        has_nav_goal: true,
        nav_goal: goal,
        nav_goal_velocity: velocity,
        want_land,
        weapons_free: false,
        fire_target: None,
    }
}

fn combat_order(target: ShipFireTarget) -> ShipOrders {
    ShipOrders {
        has_nav_goal: false,
        nav_goal: Vec2::ZERO,
        nav_goal_velocity: Vec2::ZERO,
        want_land: false,
        weapons_free: true,
        fire_target: Some(target),
    }
}

fn orbital_waypoint_toward(
    planet: &PilotPlanetObservation,
    ship_pos: Vec2,
    target_up: Vec2,
    orbit_altitude: f32,
    long_side: Option<f32>,
) -> (Vec2, Vec2) {
    let center = planet.motion.position;
    let ship_up = (ship_pos - center).normalized();
    let short = signed_angle(ship_up, target_up);
    let step = if let Some(side) = long_side.filter(|s| s.abs() > 0.5 && short.abs() >= 0.55) {
        ORBIT_ARC_STEP.copysign(side)
    } else {
        short.clamp(-ORBIT_ARC_STEP, ORBIT_ARC_STEP)
    };
    let goal = center + ship_up.rotate_radians(step) * (planet.radius + orbit_altitude);
    (goal, planet.velocity_at(goal))
}

impl MaterialMissionPilot {
    /// Translates the decision just made for `o` into orthogonal [`ShipOrders`]
    /// for a C3 ship brain, returning `None` whenever scripted `MissionBot`
    /// should retain control (on foot, hatch exit, escape pod, tank, recovery,
    /// or unarmed/disabled ship).
    pub(super) fn derive_ship_orders(
        &self,
        o: &MissionObservationV1,
        intent: CombatIntent,
    ) -> Option<ShipOrders> {
        let c = &o.local.combat;
        let f = &c.recovery.flight;
        let p = &f.pilot;
        if !p.controls_armed
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !f.flight.enabled
            || !matches!(p.location, PilotLocation::Aboard(_))
            || intent.flight.controls.interact_held
            || intent.tank.is_some()
            || self.recovery.is_some()
            || self.pod_departure.is_some()
            || self.pod_survival.fast_return.is_some()
        {
            return None;
        }

        // Guard keep-out override (`keep_out_intent`) can preempt any goal while
        // keeping the prior goal value in telemetry.
        if matches!(
            self.telemetry.reason,
            Some(keep_out::LEAVING | keep_out::LEAVING_TURRET)
        ) {
            return self.keep_out_ship_orders(o);
        }

        match self.telemetry.goal {
            MissionGoal::Select
            | MissionGoal::Recover
            | MissionGoal::Blocked
            | MissionGoal::TankTrip => None,
            MissionGoal::AvoidSun => self.avoid_sun_ship_orders(o),
            MissionGoal::Launch => Some(self.climb_ship_orders(o, p.planet.index, 70.0)),
            MissionGoal::Transfer => self.transfer_ship_orders(o),
            MissionGoal::Capture => self.capture_ship_orders(o),
            MissionGoal::Hunt | MissionGoal::Watch => self.hunt_ship_orders(o),
            MissionGoal::Disengage => self.disengage_ship_orders(o),
            MissionGoal::Patrol => self.patrol_ship_orders(o),
            MissionGoal::Assault => self.assault_ship_orders(o),
            MissionGoal::Raid => self.raid_ship_orders(o),
            MissionGoal::Repair => self.repair_ship_orders(o),
            MissionGoal::Colonize => self.colonize_ship_orders(o),
        }
    }

    fn keep_out_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let guard = self.opposing_guards(o).find(|g| match g.obstacle {
            MissionObstacleId::Tank(id) => self.leaving.is_some_and(|l| l.tank == id),
            MissionObstacleId::Turret(owner) => self.leaving_turret == Some(owner),
            MissionObstacleId::Planet(_) | MissionObstacleId::Sun => false,
        })?;
        let away = (p.ship.position - guard.mount).normalized();
        let goal = guard.mount + away * (guard.clear + 45.0);
        let vel = o
            .planets
            .iter()
            .find(|pl| pl.index == guard.planet)
            .map_or(Vec2::ZERO, |pl| pl.velocity_at(goal));
        Some(nav_order(goal, vel, false))
    }

    fn avoid_sun_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let goal = self.telemetry.avoidance.map(|a| a.waypoint).or_else(|| {
            o.sun.map(|sun| {
                let up = (p.ship.position - sun.position).normalized();
                sun.position + up * (sun.radius + 110.0)
            })
        })?;
        Some(nav_order(goal, Vec2::ZERO, false))
    }

    fn climb_ship_orders(
        &self,
        o: &MissionObservationV1,
        planet_index: usize,
        release_altitude: f32,
    ) -> ShipOrders {
        let p = &o.local.combat.recovery.flight.pilot;
        let anchor = o
            .planets
            .iter()
            .find(|planet| planet.index == planet_index)
            .unwrap_or(&p.planet);
        let (velocity, direction, gap) = self.climb_direction(o, planet_index);
        let above = p.ship.position.distance_to(anchor.motion.position) - anchor.radius;
        let reach = (release_altitude - above).max(0.0) + CLIMB_GOAL_MARGIN;
        let goal = p.ship.position + direction * reach;
        let goal_velocity = if gap.is_some() {
            velocity
        } else {
            anchor.velocity_at(goal)
        };
        nav_order(goal, goal_velocity, false)
    }

    fn transfer_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let target = o
            .planets
            .iter()
            .find(|planet| Some(planet.index) == self.telemetry.target)?;
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, target.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        let radial = (p.ship.position - target.motion.position).normalized();
        let entry =
            target.motion.position + radial * (target.radius + transfer_approach::ENTRY_ALTITUDE);
        Some(nav_order(entry, target.velocity_at(entry), false))
    }

    fn capture_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let capture = self.capture.as_ref()?;
        let t = capture.telemetry();
        if t.failed_tick.is_some() || t.completed_tick.is_some() {
            return None;
        }
        let target = o
            .planets
            .iter()
            .find(|planet| Some(planet.index) == self.telemetry.target)
            .unwrap_or(&p.planet);
        let up = (p.ship.position - target.motion.position).normalized();

        // Departing after physically claiming the planet and re-boarding.
        if t.landing.claimed_tick.is_some() && t.landing.boarded_tick.is_some() {
            let goal = if p.landing.supported_feet > 0 {
                p.ship.position + up * 90.0
            } else {
                let tangent = Vec2::new(-up.y, up.x);
                target.motion.position
                    + up * (target.radius + 110.0)
                    + tangent * capture.approach_side() * 40.0
            };
            return Some(nav_order(goal, target.velocity_at(goal), false));
        }

        // Landed and ready to exit the hatch: hand back to scripted MissionBot
        // so it validates the actual ground route and disembarks on foot.
        if p.landing.phase == LandingPhase::Landed && p.ship_transfer_ready() {
            return None;
        }

        if capture.clearing_ground() {
            let local_up = (p.ship.position - p.planet.motion.position).normalized();
            let goal = p.ship.position + local_up * 60.0;
            return Some(nav_order(goal, p.planet.velocity_at(goal), false));
        }

        if let Some(site) = capture.selected_site() {
            let local_up = (p.ship.position - p.planet.motion.position).normalized();
            if capture.site_unavailable() {
                // Hold clear while the selected site is temporarily obstructed,
                // matching `TacticalSortiePilot`'s clearance hold.
                let goal = p.ship.position + local_up * 25.0;
                return Some(nav_order(goal, p.planet.velocity_at(goal), false));
            }
            let site_up = (site.vehicle_position - p.planet.motion.position).normalized();
            let direct = matches!(t.goal, TacticalGoal::Approach | TacticalGoal::Surface)
                && local_up.dot(site_up) >= DIRECT_LANDING_COS;
            if direct {
                let pad_com = site.position + site.normal * PAD_COM_HEIGHT;
                return Some(nav_order(pad_com, p.planet.velocity_at(pad_com), true));
            }
            let long_side = capture.long_approach().then(|| capture.approach_side());
            let (goal, vel) = orbital_waypoint_toward(
                &p.planet,
                p.ship.position,
                site_up,
                ORBIT_ARC_ALTITUDE,
                long_side,
            );
            return Some(nav_order(goal, vel, false));
        }

        // Surveying for a landing site: hold an orbital station above the planet.
        let local_up = (p.ship.position - p.planet.motion.position).normalized();
        let goal = p.planet.motion.position + local_up * (p.planet.radius + ORBIT_ARC_ALTITUDE);
        Some(nav_order(goal, p.planet.velocity_at(goal), false))
    }

    fn hunt_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        if let Some(index) = self.pursuit_climb {
            return Some(self.climb_ship_orders(o, index, PURSUIT_CLIMB_CLEARANCE));
        }
        if let Some(target) = c.target
            && !target.ground_occluded
            && target.motion.position.distance_to(p.ship.position) < 250.0
            && self.combat_withheld != Some(p.tick)
        {
            return Some(combat_order(ShipFireTarget {
                position: target.motion.position,
                velocity: target.motion.velocity,
                health_fraction: target.health_fraction,
            }));
        }
        let opponent = o.opponent?;
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, opponent.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        let mut entry = opponent.motion.position + opponent.motion.velocity;
        for (position, radius) in o
            .planets
            .iter()
            .map(|planet| (planet.motion.position, planet.radius))
            .chain(o.sun.map(|sun| (sun.position, sun.radius)))
            .chain(keep_out::guards(o).map(|guard| (guard.mount, guard.route_radius)))
        {
            if entry.distance_to(position) < radius + 110.0 {
                let radial = entry - position;
                let up = if radial.length() > 0.01 {
                    radial.normalized()
                } else {
                    (p.ship.position - position).normalized()
                };
                entry = position + up * (radius + 110.0);
            }
        }
        Some(nav_order(entry, opponent.motion.velocity, false))
    }

    fn disengage_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, Vec2::ZERO);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        let dir = self
            .telemetry
            .capture_escape
            .as_ref()
            .and_then(|e| e.last)
            .filter(|a| a.finished_tick.is_none())
            .map(|a| a.direction)
            .or_else(|| {
                self.telemetry
                    .disengagement
                    .as_ref()
                    .and_then(|d| d.last)
                    .filter(|a| a.finished_tick.is_none())
                    .map(|a| a.direction)
            })?;
        if dir.length_squared() <= 1e-4 {
            return None;
        }
        let goal = p.ship.position + dir.normalized() * 180.0;
        Some(nav_order(goal, Vec2::ZERO, false))
    }

    fn patrol_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let target = c.target?;
        if !target.ground_occluded
            && target.motion.position.distance_to(p.ship.position) < 250.0
            && self.combat_withheld != Some(p.tick)
        {
            return Some(combat_order(ShipFireTarget {
                position: target.motion.position,
                velocity: target.motion.velocity,
                health_fraction: target.health_fraction,
            }));
        }
        None
    }

    fn assault_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let assault = self.telemetry.assault?;
        let tank = o.tanks.iter().find(|t| t.id == assault.tank)?;
        let planet = o.planets.iter().find(|pl| pl.index == assault.planet)?;
        let center = planet.motion.position;
        let up = (tank.motion.position - center).normalized();
        let bearing = signed_angle(up, (p.ship.position - tank.mount).normalized());
        let post = tank.mount
            + up.rotate_radians(bearing.clamp(-ASSAULT_POST_SWING, ASSAULT_POST_SWING))
                * ASSAULT_POST_RANGE;
        if assault.holding && tank.visible {
            return Some(ShipOrders {
                has_nav_goal: true,
                nav_goal: post,
                nav_goal_velocity: planet.velocity_at(post),
                want_land: false,
                weapons_free: true,
                fire_target: Some(ShipFireTarget {
                    position: tank.motion.position,
                    velocity: tank.motion.velocity,
                    health_fraction: tank.health_fraction,
                }),
            });
        }
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, planet.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        Some(nav_order(post, planet.velocity_at(post), false))
    }

    fn raid_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let raid = self.telemetry.raid?;
        let site = o
            .launch_sites
            .iter()
            .find(|s| s.hostile && s.owner == raid.target_owner && s.planet == raid.planet)?;
        let planet = o.planets.iter().find(|pl| pl.index == raid.planet)?;
        let (aim_pos, aim_vel, visible, post_range) =
            if let Some(turret) = site.turret.filter(|t| t.armed) {
                (
                    turret.position,
                    turret.velocity,
                    turret.visible,
                    RAID_TURRET_POST_RANGE,
                )
            } else if let Some(canopy) = site.canopy {
                (
                    canopy.position,
                    canopy.velocity,
                    canopy.visible,
                    RAID_CANOPY_POST_RANGE,
                )
            } else if site.foundry_anchored {
                (
                    site.foundry_position,
                    site.foundry_velocity,
                    site.foundry_visible,
                    RAID_CANOPY_POST_RANGE,
                )
            } else {
                return None;
            };
        let center = planet.motion.position;
        let up = if site.pad_up.length_squared() > 0.01 {
            site.pad_up.normalized()
        } else {
            (aim_pos - center).normalized()
        };
        let bearing = signed_angle(up, (p.ship.position - aim_pos).normalized());
        let post = aim_pos
            + up.rotate_radians(bearing.clamp(-RAID_POST_SWING, RAID_POST_SWING)) * post_range;
        if raid.holding && visible {
            return Some(ShipOrders {
                has_nav_goal: true,
                nav_goal: post,
                nav_goal_velocity: planet.velocity_at(post),
                want_land: false,
                weapons_free: true,
                fire_target: Some(ShipFireTarget {
                    position: aim_pos,
                    velocity: aim_vel,
                    health_fraction: 1.0,
                }),
            });
        }
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, planet.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        Some(nav_order(post, planet.velocity_at(post), false))
    }

    fn repair_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let sortie = self.telemetry.repair?;
        let site = o
            .launch_sites
            .iter()
            .find(|s| !s.hostile && s.foundry_anchored && s.planet == sortie.planet)?;
        let planet = o.planets.iter().find(|pl| pl.index == sortie.planet)?;
        if matches!(
            p.landing.phase,
            LandingPhase::Settling | LandingPhase::Landed
        ) && p.landing.planet == Some(sortie.planet)
            && p.ship.position.distance_to(site.foundry_position) <= FOUNDRY_REPAIR_RANGE
        {
            return None;
        }
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, planet.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        let center = planet.motion.position;
        let up = if site.pad_up.length_squared() > 0.01 {
            site.pad_up.normalized()
        } else {
            (site.foundry_position - center).normalized()
        };
        let right = Vec2::new(up.y, -up.x);
        let pad_com = site.foundry_position + right * 3.5 + up * PAD_COM_HEIGHT;
        self.surface_pad_orders(p, planet, pad_com, up)
    }

    fn colonize_ship_orders(&self, o: &MissionObservationV1) -> Option<ShipOrders> {
        let p = &o.local.combat.recovery.flight.pilot;
        let sortie = self.telemetry.colonize?;
        let opp = o
            .outpost_opportunities
            .iter()
            .find(|opp| opp.planet == sortie.planet)?;
        let planet = o.planets.iter().find(|pl| pl.index == sortie.planet)?;
        if p.landing.phase == LandingPhase::Landed
            && p.landing.planet == Some(sortie.planet)
            && p.ship.position.distance_to(opp.landing_spot) <= COLONIZE_DISEMBARK_RANGE
        {
            return None;
        }
        if let Some(avoid) = self.telemetry.avoidance {
            let vel = self.detour_velocity(o, planet.motion.velocity);
            return Some(nav_order(avoid.waypoint, vel, false));
        }
        let center = planet.motion.position;
        let up = if opp.pad_up.length_squared() > 0.01 {
            opp.pad_up.normalized()
        } else {
            (opp.landing_spot - center).normalized()
        };
        let pad_com = opp.landing_spot + up * PAD_COM_HEIGHT;
        self.surface_pad_orders(p, planet, pad_com, up)
    }

    fn surface_pad_orders(
        &self,
        p: &scenario_spacewars::surface_sortie::pilot::PilotObservationV1,
        planet: &PilotPlanetObservation,
        pad_com: Vec2,
        pad_up: Vec2,
    ) -> Option<ShipOrders> {
        let ship_up = (p.ship.position - planet.motion.position).normalized();
        if p.planet.index == planet.index
            && p.ship.position.distance_to(pad_com) < 120.0
            && ship_up.dot(pad_up) >= DIRECT_LANDING_COS
        {
            return Some(nav_order(pad_com, planet.velocity_at(pad_com), true));
        }
        if p.planet.index == planet.index
            && p.ship.position.distance_to(planet.motion.position) < planet.radius + 140.0
        {
            let (goal, vel) =
                orbital_waypoint_toward(planet, p.ship.position, pad_up, ORBIT_ARC_ALTITUDE, None);
            return Some(nav_order(goal, vel, false));
        }
        let hover = pad_com + pad_up * ORBIT_ARC_ALTITUDE;
        Some(nav_order(hover, planet.velocity_at(hover), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::{
        PlayerId,
        surface_sortie::{
            SurfaceSortieScenario,
            mission::MissionObstacle,
            pilot::{LandingSiteId, PilotLandingSite},
        },
    };
    use std::time::Duration;

    fn fresh_match_observation() -> MissionObservationV1 {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        o.sun = None;
        o.local.sun = None;
        o.opponent = None;
        o.local.combat.target = None;
        let f = &mut o.local.combat.recovery.flight;
        f.flight.enabled = true;
        let p = &mut f.pilot;
        p.controls_armed = true;
        p.ship_available = true;
        p.ship_form = ShipForm::Ship;
        p.queries_ready = true;
        o
    }

    #[test]
    fn launch_and_transfer_emit_navigation_orders_without_landing_or_weapons() {
        let mut o = fresh_match_observation();
        for planet in &mut o.planets {
            planet.claim.as_mut().unwrap().owner = None;
        }
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 20.0);
        p.ship.velocity = p.planet.motion.velocity;
        p.landing.supported_feet = 0;

        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: p.owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        bot.intent(&o);
        assert_eq!(bot.telemetry().goal, MissionGoal::Launch);
        let launch_orders = bot.ship_orders().expect("launch must emit ship orders");
        assert!(launch_orders.has_nav_goal);
        assert!(!launch_orders.want_land);
        assert!(!launch_orders.weapons_free);
        assert!(launch_orders.fire_target.is_none());
        assert!(
            (launch_orders.nav_goal - o.local.combat.recovery.flight.pilot.ship.position).y > 40.0
        );

        // Once above the launch band, the same selected planet emits a Transfer order.
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.tick += 1;
        p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 110.0);
        bot.intent(&o);
        assert_eq!(bot.telemetry().goal, MissionGoal::Transfer);
        let transfer_orders = bot.ship_orders().expect("transfer must emit ship orders");
        assert!(transfer_orders.has_nav_goal);
        assert!(!transfer_orders.want_land);
        assert!(!transfer_orders.weapons_free);
        assert!(transfer_orders.nav_goal.x.is_finite() && transfer_orders.nav_goal.y.is_finite());
    }

    #[test]
    fn avoid_sun_emits_escape_nav_order() {
        let mut o = fresh_match_observation();
        let ship_pos = o.local.combat.recovery.flight.pilot.ship.position;
        o.sun = Some(MissionObstacle {
            position: ship_pos - Vec2::X * 50.0,
            radius: 100.0,
        });
        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: o.local.combat.recovery.flight.pilot.owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        bot.intent(&o);
        assert_eq!(bot.telemetry().goal, MissionGoal::AvoidSun);
        let orders = bot.ship_orders().expect("avoid sun must emit ship orders");
        assert!(orders.has_nav_goal);
        assert!(!orders.want_land);
        assert!(!orders.weapons_free);
        assert!(orders.nav_goal.x > ship_pos.x + 100.0);
    }

    #[test]
    fn hunt_emits_combat_order_in_clear_range_and_climb_order_when_low() {
        let mut o = fresh_match_observation();
        let owner = o.local.combat.recovery.flight.pilot.owner;
        for planet in &mut o.planets {
            planet.claim.as_mut().unwrap().owner = Some(owner);
        }
        let ship_pos = o.local.combat.recovery.flight.pilot.planet.motion.position
            + Vec2::Y * (o.local.combat.recovery.flight.pilot.planet.radius + 160.0);
        o.local.combat.recovery.flight.pilot.ship.position = ship_pos;
        o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::ZERO;
        let opp_pos = ship_pos + Vec2::X * 120.0;
        let opp_vel = Vec2::new(5.0, -3.0);
        o.opponent = Some(
            scenario_spacewars::surface_sortie::mission::MissionOpponent {
                owner: PlayerId::PLAYER_2,
                motion: scenario_spacewars::surface_sortie::pilot::PilotMotion {
                    position: opp_pos,
                    velocity: opp_vel,
                    angle: 0.0,
                    spin: 0.0,
                },
                tank: None,
            },
        );
        o.local.combat.target = Some(scenario_spacewars::surface_sortie::combat::CombatTarget {
            owner: PlayerId::PLAYER_2,
            motion: scenario_spacewars::surface_sortie::pilot::PilotMotion {
                position: opp_pos,
                velocity: opp_vel,
                angle: 0.0,
                spin: 0.0,
            },
            ship_form: Some(ShipForm::Ship),
            tank: None,
            health: 75.0,
            health_fraction: 0.75,
            visible: true,
            ground_occluded: false,
        });

        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        bot.intent(&o);
        assert_eq!(bot.telemetry().goal, MissionGoal::Hunt);
        let orders = bot.ship_orders().expect("hunt must emit combat orders");
        assert!(!orders.has_nav_goal);
        assert!(!orders.want_land);
        assert!(orders.weapons_free);
        let fire = orders.fire_target.expect("hunt must populate fire_target");
        assert_eq!(fire.position, opp_pos);
        assert_eq!(fire.velocity, opp_vel);
        assert!((fire.health_fraction - 0.75).abs() < 1e-5);

        // Dropping into the low-altitude band switches to a climb nav order.
        o.local.combat.recovery.flight.pilot.tick += 1;
        o.local.combat.recovery.flight.pilot.ship.position =
            o.local.combat.recovery.flight.pilot.planet.motion.position
                + Vec2::Y * (o.local.combat.recovery.flight.pilot.planet.radius + 25.0);
        bot.intent(&o);
        let climb = bot
            .ship_orders()
            .expect("pursuit climb must emit nav order");
        assert!(climb.has_nav_goal);
        assert!(!climb.weapons_free);
        assert!(!climb.want_land);
    }

    #[test]
    fn hands_back_to_scripted_on_foot_escape_pod_or_landed_hatch_exit() {
        let mut o = fresh_match_observation();
        let owner = o.local.combat.recovery.flight.pilot.owner;
        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );

        // On foot -> None.
        let mut on_foot = o.clone();
        on_foot.local.combat.recovery.flight.pilot.location = PilotLocation::OnFoot;
        bot.intent(&on_foot);
        assert!(bot.ship_orders().is_none());

        // Escape pod -> None.
        let mut pod = o.clone();
        pod.local.combat.recovery.flight.pilot.tick += 1;
        pod.local.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
        bot.intent(&pod);
        assert!(bot.ship_orders().is_none());

        // Landed at a capture site ready to disembark -> None.
        let planet = o.planets[0].clone();
        o.local.combat.recovery.flight.pilot.planet = planet.clone();
        let site_pos = planet.motion.position + Vec2::Y * (planet.radius + 2.5);
        o.local.combat.recovery.flight.pilot.ship.position = site_pos;
        o.local.combat.recovery.flight.pilot.ship.velocity = planet.velocity_at(site_pos);
        o.local.combat.recovery.flight.pilot.landing.phase = LandingPhase::Landed;
        o.local.combat.recovery.flight.pilot.landing.planet = Some(planet.index);
        o.local.combat.recovery.flight.pilot.landing.supported_feet = 2;
        o.local.combat.recovery.flight.pilot.transfer =
            scenario_spacewars::surface_sortie::TransferResult::Ready;
        o.local.combat.recovery.flight.pilot.transfer_tank = None;
        o.local.combat.recovery.flight.pilot.sites = vec![PilotLandingSite {
            hatch_has_settling_margin: true,
            id: LandingSiteId {
                planet: planet.index,
                bearing: 0,
            },
            revision: planet.revision,
            local_position: Vec2::Y * planet.radius,
            position: planet.motion.position + Vec2::Y * planet.radius,
            normal: Vec2::Y,
            velocity: planet.velocity_at(site_pos),
            vehicle_position: site_pos,
            hatch_position: site_pos + Vec2::X * 2.0,
            boarding_hatches: [Some(site_pos + Vec2::X * 2.0), None],
        }];
        let mut landed_bot = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        landed_bot.telemetry.target = Some(planet.index);
        landed_bot.capture = Some(landed_bot.new_capture_task(&o));
        landed_bot.intent(&o);
        assert!(
            landed_bot.ship_orders().is_none(),
            "landed hatch-exit tick must hand back to scripted MissionBot"
        );
    }

    #[test]
    fn capture_emits_orbit_arc_on_far_side_and_want_land_over_selected_site() {
        let mut o = fresh_match_observation();
        let owner = o.local.combat.recovery.flight.pilot.owner;
        for planet in &mut o.planets {
            planet.claim.as_mut().unwrap().owner = None;
        }
        let planet = o.planets[0].clone();
        o.local.combat.recovery.flight.pilot.planet = planet.clone();
        let surface_pos = planet.motion.position + Vec2::Y * planet.radius;
        let expected_pad_com = surface_pos + Vec2::Y * PAD_COM_HEIGHT;
        let vehicle_pos = surface_pos + Vec2::Y * 5.45;
        o.local.combat.recovery.flight.pilot.sites = vec![PilotLandingSite {
            hatch_has_settling_margin: true,
            id: LandingSiteId {
                planet: planet.index,
                bearing: 0,
            },
            revision: planet.revision,
            local_position: Vec2::Y * planet.radius,
            position: surface_pos,
            normal: Vec2::Y,
            velocity: planet.velocity_at(vehicle_pos),
            vehicle_position: vehicle_pos,
            hatch_position: vehicle_pos + Vec2::X * 2.0,
            boarding_hatches: [Some(vehicle_pos + Vec2::X * 2.0), None],
        }];

        // Ship on the opposite side of the planet: must emit an orbital arc, not want_land.
        o.local.combat.recovery.flight.pilot.ship.position =
            planet.motion.position - Vec2::Y * (planet.radius + 60.0);
        o.local.combat.recovery.flight.pilot.ship.velocity = planet.motion.velocity;
        o.local.combat.recovery.flight.pilot.landing.phase = LandingPhase::Flying;
        o.local.combat.recovery.flight.pilot.landing.supported_feet = 0;

        let mut bot = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        );
        bot.telemetry.target = Some(planet.index);
        bot.capture = Some(bot.new_capture_task(&o));
        bot.intent(&o);
        assert_eq!(bot.telemetry().goal, MissionGoal::Capture);
        let far_orders = bot
            .ship_orders()
            .expect("far-side capture must emit orbital arc order");
        assert!(far_orders.has_nav_goal);
        assert!(!far_orders.want_land);
        assert!(!far_orders.weapons_free);
        assert!(
            far_orders.nav_goal.distance_to(planet.motion.position) > planet.radius + 45.0,
            "orbital arc waypoint must clear the planet surface"
        );

        // Ship positioned directly above the selected site at calm speed:
        // SeekCover transitions to Approach and emits want_land = true at the
        // T2-matching pad height (`site.position + site.normal * PAD_COM_HEIGHT`).
        o.local.combat.recovery.flight.pilot.tick += 1;
        o.local.combat.recovery.flight.pilot.ship.position =
            planet.motion.position + Vec2::Y * (planet.radius + 50.0);
        o.local.combat.recovery.flight.pilot.ship.velocity =
            planet.velocity_at(o.local.combat.recovery.flight.pilot.ship.position);
        bot.intent(&o);
        let approach_orders = bot
            .ship_orders()
            .expect("aligned capture approach must emit landing order");
        assert!(approach_orders.has_nav_goal);
        assert!(approach_orders.want_land);
        assert!(!approach_orders.weapons_free);
        assert!(approach_orders.nav_goal.distance_to(expected_pad_com) < 1e-3);

        // Temporarily removing the selected site (same terrain revision) must
        // withhold want_land and hold clear above the ship instead.
        o.local.combat.recovery.flight.pilot.tick += 1;
        o.local.combat.recovery.flight.pilot.sites.clear();
        bot.intent(&o);
        let hold_orders = bot
            .ship_orders()
            .expect("temporarily obstructed site must emit clearance hold order");
        assert!(hold_orders.has_nav_goal);
        assert!(!hold_orders.want_land);
        assert!(!hold_orders.weapons_free);
        assert!(
            hold_orders.nav_goal.distance_to(planet.motion.position)
                > o.local
                    .combat
                    .recovery
                    .flight
                    .pilot
                    .ship
                    .position
                    .distance_to(planet.motion.position)
                    + 15.0
        );
    }
}
