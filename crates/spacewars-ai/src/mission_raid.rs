//! Orbital raid controller for Spacewars Planetary Start (`MissionGoal::Raid`).
//!
//! When an orbital bot is flying a whole `ShipForm::Ship` while a rival seat
//! is still stranded on its orbiting homeworld smelting a scratch-built rocket,
//! it can fly a real orbital strike pass over the rival's Field Foundry
//! complex:
//!
//! 1. **Suppress anti-air first (`RaidTargetKind::Turret`):** Closes to the
//!    outer edge of the `130 m` turret flak envelope (`TURRET_POST_RANGE`) and
//!    alternates aimed cannon + laser salvos with real tangential thruster
//!    jinks between reloads to evade 1st-order turret lead prediction.
//! 2. **Crack overhead blast armor (`RaidTargetKind::Canopy`):** Once the
//!    turret is gone (or absent), holds on station above the launch site and
//!    fires both cannon shells (`48 HP` direct armor damage) and laser pulses
//!    (staggered by `SHELL_LASER_CLEARANCE_TICKS` so the ship's own beam never
//!    intercepts its freshly fired shell) until the `140 HP` canopy shatters.
//! 3. **Crater and unbolt the hearth (`RaidTargetKind::Foundry`):** Drops
//!    cannon shells onto the exposed Field Foundry hearth to crater bedrock
//!    beneath it and stall the rival's rocket program (holding ship lasers,
//!    which deal zero damage to the hearth or planetary rock, so capacitor
//!    energy stays reserved for cannon reloads).
//!
//! Honest break-off rules: the raid ends cleanly once the site is crippled,
//! once the rival reaches orbit, if anti-air turret fire strips `>= 35%` of
//! starting hull (or drops hull below `MIN_RAID_HULL`), if the site remains
//! hidden behind the planet horizon, or when the sortie time budget expires,
//! handing the bot straight back to planet capture and orbital combat.

use super::keep_out::within_ground_band;
use super::*;
use scenario_spacewars::surface_sortie::{
    PlanetaryDoctrine,
    combat::SurfaceWeaponAction,
    mission::{MissionLaunchSite, MissionObstacle},
    pilot::PilotMotion,
};

/// Spacewars ship cannon muzzle speed (`CANNON_SHELL_SPEED`).
const CANNON_SPEED: f32 = 300.0;
/// Firing post range above an armed anti-air `DefenseTurret` (`104 m` with
/// `HOLD_REACH = 18 m` brings the raider inside `MISSION_TURRET_RANGE = 130 m`
/// for flat cannon shots while genuinely exposing it to return anti-air flak).
const TURRET_POST_RANGE: f32 = 104.0;
/// Firing post range above an unguarded `FoundryCanopy` or `FieldFoundry`.
const CANOPY_POST_RANGE: f32 = 108.0;
/// Maximum angular offset (`±31.5°`) from local `pad_up` for the firing post.
const POST_SWING: f32 = 0.55;
/// Hard minimum clearance from the target surface structure during a raid.
const MIN_RAID_RANGE: f32 = 76.0;
/// Thresholds for entering and holding orbital strike station.
const HOLD_REACH: f32 = 18.0;
const HOLD_SPEED: f32 = 16.0;
const HOLD_DRIFT: f32 = 36.0;
/// Orbital arc & approach speeds relative to the target planet's ground frame.
const ARC_SLACK: f32 = 15.0;
const ARC_REACH: f32 = 125.0;
const CLOSING_SPEED: f32 = 42.0;
const RISING_SPEED: f32 = 22.0;
const ARC_SPEED: f32 = 52.0;
const TRAVEL_SPEED: f32 = 60.0;
const SUN_MARGIN: f32 = 60.0;
const GLIDE_DECELERATION: f32 = 12.0;
const GLIDE_GAIN: f32 = 0.7;
/// Lateral aim offsets from a `FieldFoundry` hearth center (`FOUNDRY_HALF.x = 0.85 m`)
/// so cannon shells clear the rigid hearth slab and strike exposed planetary
/// bedrock immediately beside its footing, carving a crater beneath its anchor pin.
const FOUNDRY_FOOTING_OFFSET: f32 = 1.08;
const FOUNDRY_FOOTING_WIDE_OFFSET: f32 = 1.24;
/// Weapon engagement gates while on station.
const LASER_RANGE: f32 = 235.0;
const CANNON_RANGE: f32 = 215.0;
const LASER_GATE: f32 = 0.06;
const CANNON_GATE: f32 = 0.09;
/// Tighter angular gate (`~2.4 m` lateral at `108 m`) when dropping cannon
/// shells onto exposed bedrock right beside a `FieldFoundry` footing.
const FOUNDRY_CANNON_GATE: f32 = 0.022;
/// Hold ship laser fire briefly after firing a cannon round so the ship's own
/// laser beam never shoots down its freshly launched shell.
const SHELL_LASER_CLEARANCE_TICKS: u64 = 12;
/// Hysteresis band on weapon capacitor energy during surface raids so laser
/// fire against `Turret` / `Canopy` armor never starves `25%` cannon reloads
/// or drains the capacitor empty before an orbital ambush.
const RAID_LASER_ENERGY_PAUSE: f32 = 30.0;
const RAID_LASER_ENERGY_RESUME: f32 = 45.0;
/// Tangential thruster jink window right after firing a cannon shot against an
/// armed `DefenseTurret`, throwing off the turret's constant-velocity lead.
const JINK_TICKS: u64 = 24;
const JINK_MAX_LATERAL_SPEED: f32 = 24.0;
/// Sortie limits and honest hull-safety break-off thresholds.
const RAID_TICKS: u64 = 65 * 60;
const HIDDEN_TICKS: u64 = 12 * 60;
const HULL_FLOOR_FRACTION: f32 = 0.65;
const MIN_RAID_HULL: f32 = 40.0;
const RAID_RETRY_TICKS: u64 = 35 * 60;
const RUSHER_HULL_FLOOR_FRACTION: f32 = 0.50;
const RUSHER_MIN_RAID_HULL: f32 = 32.0;
const RUSHER_RAID_RETRY_TICKS: u64 = 35 * 60;
const FORTIFIER_HULL_FLOOR_FRACTION: f32 = 0.78;
const FORTIFIER_MIN_RAID_HULL: f32 = 55.0;
const FORTIFIER_FLAK_RAID_MIN_HULL: f32 = 78.0;
const FORTIFIER_RAID_RETRY_TICKS: u64 = 50 * 60;
const BALANCED_DISTANT_FLAK_RANGE: f32 = 350.0;
/// Short global breather after a clean non-flak raid completion so a healthy
/// orbital bot can sweep a second unguarded rival site without immediately
/// re-entering the same pad.
const CLEAN_RAID_BREATHER_TICKS: u64 = 15 * 60;
/// Escalating per-target-seat raid cooldowns so orbital bots have a full
/// 45–60 s window to complete interplanetary planet-capture sorties between
/// repeat strikes on the same launch complex.
const SITE_RAID_COOLDOWN_1: u64 = 95 * 60;
const SITE_RAID_COOLDOWN_2: u64 = 165 * 60;
const SITE_RAID_COOLDOWN_3: u64 = 240 * 60;
/// Distance from a selected capture target planet inside which a bot that has
/// already flown an opening raid finishes its landing instead of aborting
/// final approach to start another raid.
const COMMIT_CAPTURE_APPROACH_MARGIN: f32 = 260.0;

fn raid_thresholds(doctrine: PlanetaryDoctrine) -> (f32, f32, u64) {
    match doctrine {
        PlanetaryDoctrine::Rusher => (
            RUSHER_MIN_RAID_HULL,
            RUSHER_HULL_FLOOR_FRACTION,
            RUSHER_RAID_RETRY_TICKS,
        ),
        PlanetaryDoctrine::Balanced => (MIN_RAID_HULL, HULL_FLOOR_FRACTION, RAID_RETRY_TICKS),
        PlanetaryDoctrine::Fortifier => (
            FORTIFIER_MIN_RAID_HULL,
            FORTIFIER_HULL_FLOOR_FRACTION,
            FORTIFIER_RAID_RETRY_TICKS,
        ),
    }
}

fn nearest_unclaimed_neutral_distance(o: &MissionObservationV1) -> Option<f32> {
    let ship = o.local.combat.recovery.flight.pilot.ship.position;
    o.planets
        .iter()
        .filter(|planet| {
            planet.claim.as_ref().is_some_and(|c| c.owner.is_none()) && !defended(planet)
        })
        .map(|planet| planet.motion.position.distance_to(ship))
        .min_by(f32::total_cmp)
}

/// Whether at least one non-owned undefended planet is open for a clean
/// capture sortie (multi-seat ally holdings are already projected onto
/// `owner` before `MaterialMissionPilot` observes `o`).
fn has_captureable_planet(o: &MissionObservationV1) -> bool {
    let owner = o.local.combat.recovery.flight.pilot.owner;
    o.planets.iter().any(|planet| {
        planet
            .claim
            .as_ref()
            .is_some_and(|c| c.owner != Some(owner) && c.opposition.pilots == 0)
            && !defended(planet)
    })
}

/// Active priority target within a rival Planetary Start launch complex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RaidTargetKind {
    Turret,
    Canopy,
    Foundry,
}

impl RaidTargetKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Turret => "raiding defense turret",
            Self::Canopy => "bombarding foundry canopy",
            Self::Foundry => "raiding field foundry",
        }
    }
}

/// An orbital raid under way against a rival Planetary Start launch complex.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OrbitalRaid {
    pub planet: usize,
    pub target_owner: PlayerId,
    pub phase: RaidTargetKind,
    pub started_tick: u64,
    pub tick: u64,
    pub holding: bool,
    pub last_visible_tick: u64,
    pub last_cannon_tick: u64,
    pub firing_ticks: u64,
    pub cannon_shots: u32,
    pub jink_side: f32,
    pub hull: f32,
    #[serde(skip)]
    pub(crate) foundry_shots: u32,
    #[serde(skip)]
    pub(crate) laser_conserving: bool,
}

#[derive(Debug, Clone, Copy)]
struct RaidAim {
    kind: RaidTargetKind,
    position: Vec2,
    velocity: Vec2,
    visible: bool,
    post_range: f32,
}

/// Aim point on exposed planetary bedrock immediately beside a `FieldFoundry`
/// hearth (`FOUNDRY_HALF.x = 0.85 m`) so cannon shells hit terrain rock rather
/// than stopping on the rigid hearth slab, alternating sides across shots.
pub(super) fn foundry_footing_aim(hearth_position: Vec2, up: Vec2, foundry_shots: u32) -> Vec2 {
    let pad_right = Vec2::new(up.y, -up.x);
    let side = if foundry_shots.is_multiple_of(2) {
        -1.0
    } else {
        1.0
    };
    let offset = if foundry_shots >= 2 {
        FOUNDRY_FOOTING_WIDE_OFFSET
    } else {
        FOUNDRY_FOOTING_OFFSET
    };
    hearth_position + pad_right * (side * offset) - up * 0.12
}

fn raid_aim_for(site: &MissionLaunchSite) -> Option<RaidAim> {
    if let Some(turret) = site.turret.filter(|t| t.armed) {
        return Some(RaidAim {
            kind: RaidTargetKind::Turret,
            position: turret.position,
            velocity: turret.velocity,
            visible: turret.visible,
            post_range: TURRET_POST_RANGE,
        });
    }
    if let Some(canopy) = site.canopy {
        return Some(RaidAim {
            kind: RaidTargetKind::Canopy,
            position: canopy.position,
            velocity: canopy.velocity,
            visible: canopy.visible,
            post_range: CANOPY_POST_RANGE,
        });
    }
    if site.foundry_anchored {
        return Some(RaidAim {
            kind: RaidTargetKind::Foundry,
            position: site.foundry_position,
            velocity: site.foundry_velocity,
            visible: site.foundry_visible,
            post_range: CANOPY_POST_RANGE,
        });
    }
    None
}

/// Whether a hostile surface tank on `site.planet` currently covers the raid's
/// orbital firing post, in which case `MissionGoal::Assault` clears the tank
/// from `160 m` standoff range before the ship dives in to raid the foundry.
fn site_guarded_by_tank(o: &MissionObservationV1, site: &MissionLaunchSite, aim: RaidAim) -> bool {
    let post = aim.position + site.pad_up * aim.post_range;
    o.tanks.iter().any(|tank| {
        tank.hostile
            && tank.planet == Some(site.planet)
            && tank.mount.distance_to(post) < super::keep_out::KEEP_OUT
    })
}

fn raid_priority(site: &MissionLaunchSite, aim: RaidAim) -> u8 {
    let guarded = aim.kind == RaidTargetKind::Turret;
    match (site.pre_launch, guarded) {
        // Hit unguarded pre-launch pads first (maximum rush payoff, zero flak).
        (true, false) => 0,
        // Next, press flak-guarded pre-launch pads before the rival escapes.
        (true, true) => 1,
        // Then unguarded forward outposts, then flak-guarded strongholds.
        (false, false) => 2,
        (false, true) => 3,
    }
}

#[cfg(test)]
fn raid_target(
    o: &MissionObservationV1,
    doctrine: PlanetaryDoctrine,
) -> Option<(&MissionLaunchSite, RaidAim)> {
    raid_target_with_history(
        o,
        doctrine,
        &[0; MAX_SPACEWARS_SEATS],
        &[0; MAX_SPACEWARS_SEATS],
    )
}

fn raid_target_with_history<'a>(
    o: &'a MissionObservationV1,
    doctrine: PlanetaryDoctrine,
    site_attempts: &[u8; MAX_SPACEWARS_SEATS],
    site_next_tick: &[u64; MAX_SPACEWARS_SEATS],
) -> Option<(&'a MissionLaunchSite, RaidAim)> {
    let p = &o.local.combat.recovery.flight.pilot;
    let ship = p.ship.position;
    let neutral_dist = nearest_unclaimed_neutral_distance(o);
    let open_capture = has_captureable_planet(o);
    let fortifier_skip_flak = doctrine == PlanetaryDoctrine::Fortifier
        && (p.ship_health < FORTIFIER_FLAK_RAID_MIN_HULL
            || neutral_dist.is_some()
            || !o.outpost_opportunities.is_empty());
    o.launch_sites
        .iter()
        .filter(|site| {
            site.hostile
                && (site.pre_launch
                    || (site.forward_outpost
                        && (site.turret.is_some_and(|t| t.armed) || site.foundry_anchored)))
        })
        .filter_map(|site| {
            let idx = site.owner.index();
            if idx < MAX_SPACEWARS_SEATS && p.tick < site_next_tick[idx] {
                return None;
            }
            let aim = raid_aim_for(site)?;
            let attempts = site_attempts.get(idx).copied().unwrap_or(0);
            if open_capture {
                let capped = match (doctrine, aim.kind == RaidTargetKind::Turret) {
                    (PlanetaryDoctrine::Fortifier, _) => attempts >= 1,
                    (PlanetaryDoctrine::Balanced, _) => attempts >= 1,
                    (PlanetaryDoctrine::Rusher, true) => attempts >= 1,
                    (PlanetaryDoctrine::Rusher, false) => attempts >= 2,
                };
                if capped {
                    return None;
                }
            }
            if aim.kind == RaidTargetKind::Turret {
                if fortifier_skip_flak {
                    return None;
                }
                // Balanced takes nearby flak duels and any unguarded pad, but
                // claims a closer unclaimed neutral planet before flying across
                // the solar system into distant armed anti-air flak.
                if doctrine == PlanetaryDoctrine::Balanced
                    && let Some(nd) = neutral_dist
                {
                    let site_dist = site.foundry_position.distance_to(ship);
                    if site_dist > BALANCED_DISTANT_FLAK_RANGE && nd + 100.0 < site_dist {
                        return None;
                    }
                }
            }
            (!site_guarded_by_tank(o, site, aim)).then_some((site, aim))
        })
        .min_by(|(a, aim_a), (b, aim_b)| {
            raid_priority(a, *aim_a)
                .cmp(&raid_priority(b, *aim_b))
                .then_with(|| {
                    a.foundry_position
                        .distance_to(ship)
                        .total_cmp(&b.foundry_position.distance_to(ship))
                })
        })
}

impl MaterialMissionPilot {
    fn raid_target_for_pilot<'a>(
        &self,
        o: &'a MissionObservationV1,
    ) -> Option<(&'a MissionLaunchSite, RaidAim)> {
        if self.telemetry.repair.is_some() {
            return None;
        }
        // Once this pilot has already flown an opening raid, do not yank it off
        // final approach to a capture target planet just to start a repeat raid.
        if self.raid_site_attempts.iter().any(|&a| a > 0)
            && let Some(target_planet) = self.telemetry.target
            && let Some(planet) = o.planets.iter().find(|pl| pl.index == target_planet)
        {
            let ship = o.local.combat.recovery.flight.pilot.ship.position;
            if ship.distance_to(planet.motion.position)
                <= planet.radius + COMMIT_CAPTURE_APPROACH_MARGIN
            {
                return None;
            }
        }
        raid_target_with_history(
            o,
            self.planetary_doctrine,
            &self.raid_site_attempts,
            &self.raid_site_next_tick,
        )
    }

    /// Whether an eligible pre-launch hostile raid target is currently off
    /// cooldown for this pilot (used by `mission_colonize` so bots on per-site
    /// raid cooldown proceed with forward-outpost colonization cleanly).
    pub(super) fn has_ready_pre_launch_raid(&self, o: &MissionObservationV1) -> bool {
        let p = &o.local.combat.recovery.flight.pilot;
        let (min_raid_hull, _, _) = raid_thresholds(self.planetary_doctrine);
        if p.tick < self.next_raid_tick
            || !p.ship_health.is_finite()
            || p.ship_health < min_raid_hull
        {
            return false;
        }
        self.raid_target_for_pilot(o)
            .is_some_and(|(site, _)| site.pre_launch)
    }

    /// Owner of a hostile Planetary Start launch site this pilot is actively
    /// raiding (or eligible to start raiding on this tick), so `keep_out`
    /// hands turret suppression to `mission_raid` rather than fleeing first.
    pub(super) fn raided_site_owner(&self, o: &MissionObservationV1) -> Option<PlayerId> {
        if let Some(raid) = self.telemetry.raid {
            return Some(raid.target_owner);
        }
        if o.launch_sites.is_empty() || !o.match_rules || self.capture.is_some() {
            return None;
        }
        let p = &o.local.combat.recovery.flight.pilot;
        let (min_raid_hull, _, _) = raid_thresholds(self.planetary_doctrine);
        if p.tick < self.next_raid_tick
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !matches!(p.location, PilotLocation::Aboard(_))
            || !p.ship_health.is_finite()
            || p.ship_health < min_raid_hull
        {
            return None;
        }
        self.raid_target_for_pilot(o).map(|(site, _)| site.owner)
    }

    /// Flies an orbital raid against a hostile Planetary Start launch site
    /// whose owner has not yet reached orbit. Returns `None` immediately in
    /// standard `Start: Ships` matches (`o.launch_sites.is_empty()`).
    pub(super) fn raid_intent(
        &mut self,
        o: &MissionObservationV1,
        start: bool,
    ) -> Option<CombatIntent> {
        if o.launch_sites.is_empty() {
            return None;
        }
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        if !o.match_rules
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
            || !matches!(p.location, PilotLocation::Aboard(_))
            || !p.ship_health.is_finite()
        {
            return None;
        }
        let (min_raid_hull, hull_floor_fraction, _) = raid_thresholds(self.planetary_doctrine);
        let mut raid = match self.telemetry.raid {
            Some(raid) => raid,
            None => {
                if !start || p.tick < self.next_raid_tick || p.ship_health < min_raid_hull {
                    return None;
                }
                let (site, aim) = self.raid_target_for_pilot(o)?;
                let raid = OrbitalRaid {
                    planet: site.planet,
                    target_owner: site.owner,
                    phase: aim.kind,
                    started_tick: p.tick,
                    tick: p.tick,
                    holding: false,
                    last_visible_tick: p.tick,
                    last_cannon_tick: 0,
                    firing_ticks: 0,
                    cannon_shots: 0,
                    jink_side: 1.0,
                    hull: p.ship_health,
                    foundry_shots: 0,
                    laser_conserving: false,
                };
                self.telemetry.raid = Some(raid);
                self.planet_event(p.tick, Some(site.planet), "raid_started", None);
                raid
            }
        };

        let Some(site) = o
            .launch_sites
            .iter()
            .find(|s| s.hostile && s.owner == raid.target_owner && s.planet == raid.planet)
        else {
            self.end_raid(p.tick, "launch site gone", false);
            return None;
        };
        if !site.pre_launch && !site.forward_outpost {
            self.end_raid(p.tick, "rival reached orbit", false);
            return None;
        }
        let Some(aim) = raid_aim_for(site) else {
            self.end_raid(p.tick, "launch site crippled", true);
            return None;
        };
        if site_guarded_by_tank(o, site, aim) {
            self.end_raid(p.tick, "defending tank guards site", true);
            return None;
        }
        let Some(planet) = o.planets.iter().find(|pl| pl.index == raid.planet) else {
            self.end_raid(p.tick, "target planet gone", false);
            return None;
        };

        raid.phase = aim.kind;
        if aim.visible {
            raid.last_visible_tick = p.tick;
        }
        let break_off = if p.tick.saturating_sub(raid.started_tick) >= RAID_TICKS {
            Some("raid budget elapsed")
        } else if raid.holding && p.tick.saturating_sub(raid.last_visible_tick) >= HIDDEN_TICKS {
            Some("launch site stayed hidden")
        } else if p.ship_health < raid.hull * hull_floor_fraction || p.ship_health < min_raid_hull {
            Some("anti-air fire drove off raid")
        } else {
            None
        };
        if let Some(reason) = break_off {
            self.end_raid(p.tick, reason, true);
            return None;
        }

        // Clear any stale capture target while committed to the orbital raid so
        // the bot picks the freshest planet once the raid concludes.
        if self.capture.is_none() {
            self.telemetry.target = None;
        }
        self.goal(MissionGoal::Raid, p.tick);
        Some(self.raid_flight(o, planet, site, aim, raid))
    }

    pub(super) fn end_raid(&mut self, tick: u64, reason: &'static str, retry_later: bool) {
        if let Some(raid) = self.telemetry.raid.take() {
            self.planet_event(tick, Some(raid.planet), "raid_ended", Some(reason));
            if retry_later {
                let (_, _, retry_ticks) = raid_thresholds(self.planetary_doctrine);
                let global_cd = if matches!(
                    reason,
                    "launch site crippled" | "raid budget elapsed" | "launch site stayed hidden"
                ) && self.planetary_doctrine != PlanetaryDoctrine::Fortifier
                {
                    CLEAN_RAID_BREATHER_TICKS
                } else {
                    retry_ticks
                };
                self.next_raid_tick = self.next_raid_tick.max(tick + global_cd);
                let pressed_site = raid.holding
                    || raid.cannon_shots > 0
                    || reason == "launch site crippled"
                    || tick.saturating_sub(raid.started_tick) >= 15 * 60;
                let idx = raid.target_owner.index();
                if pressed_site && idx < MAX_SPACEWARS_SEATS {
                    let attempts = self.raid_site_attempts[idx].saturating_add(1);
                    self.raid_site_attempts[idx] = attempts;
                    let site_cd = match attempts {
                        1 => SITE_RAID_COOLDOWN_1,
                        2 => SITE_RAID_COOLDOWN_2,
                        _ => SITE_RAID_COOLDOWN_3,
                    };
                    self.raid_site_next_tick[idx] =
                        self.raid_site_next_tick[idx].max(tick + site_cd);
                }
            }
        }
    }

    pub(super) fn end_passed_over_raid(&mut self, o: &MissionObservationV1) {
        let p = &o.local.combat.recovery.flight.pilot;
        let Some(raid) = self.telemetry.raid else {
            return;
        };
        if raid.tick == p.tick {
            return;
        }
        let (reason, retry_later) = if matches!(
            self.telemetry.reason,
            Some(super::keep_out::LEAVING | super::keep_out::LEAVING_TURRET)
        ) {
            ("avoiding guard reach", true)
        } else {
            match self.telemetry.goal {
                MissionGoal::AvoidSun => ("escaping solar heat", true),
                MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Disengage => {
                    ("opponent takes priority", false)
                }
                MissionGoal::Recover | MissionGoal::Blocked => ("recovery required", false),
                MissionGoal::Repair => ("returning for field repair", true),
                MissionGoal::Colonize => ("colonizing forward outpost", true),
                _ => ("raid interrupted", false),
            }
        };
        self.end_raid(p.tick, reason, retry_later);
    }

    /// Record confirmed raid weapon fire after friendly-fire suppression so
    /// vetoed cannon requests never advance the foundry footing sequence,
    /// turret jink cadence, or shot counters.
    pub(super) fn commit_raid_weapons(&mut self, tick: u64, weapons: SurfaceWeaponAction) {
        if self.telemetry.goal != MissionGoal::Raid {
            return;
        }
        let Some(raid) = self.telemetry.raid.as_mut() else {
            return;
        };
        if raid.tick != tick || !raid.holding {
            return;
        }
        if weapons.cannon {
            raid.last_cannon_tick = tick;
            raid.cannon_shots = raid.cannon_shots.saturating_add(1);
            if raid.phase == RaidTargetKind::Foundry {
                raid.foundry_shots = raid.foundry_shots.saturating_add(1);
            }
            raid.jink_side = -raid.jink_side;
        }
        raid.firing_ticks += u64::from(weapons.laser || weapons.cannon);
    }

    fn raid_flight(
        &mut self,
        o: &MissionObservationV1,
        planet: &PilotPlanetObservation,
        site: &MissionLaunchSite,
        aim: RaidAim,
        mut raid: OrbitalRaid,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let ship = p.ship.position;
        let center = planet.motion.position;
        let up = if site.pad_up.length_squared() > 0.01 {
            site.pad_up.normalized()
        } else {
            (aim.position - center).normalized()
        };
        let bearing = signed_angle(up, (ship - aim.position).normalized());
        let post = aim.position
            + up.rotate_radians(bearing.clamp(-POST_SWING, POST_SWING)) * aim.post_range;
        let frame = planet.velocity_at(ship);
        let relative = p.ship.velocity - frame;
        let reach = ship.distance_to(aim.position);
        let over = p.planet.index == planet.index;

        let was_holding = raid.holding;
        raid.holding = over
            && if raid.holding {
                reach >= MIN_RAID_RANGE && ship.distance_to(post) < HOLD_DRIFT
            } else {
                reach >= MIN_RAID_RANGE
                    && ship.distance_to(post) < HOLD_REACH
                    && relative.length() < HOLD_SPEED
            };
        if raid.holding && !was_holding {
            raid.last_visible_tick = p.tick;
        }
        raid.tick = p.tick;

        if raid.holding {
            let aim_pos = if aim.kind == RaidTargetKind::Foundry {
                foundry_footing_aim(aim.position, up, raid.foundry_shots)
            } else {
                aim.position
            };
            let to_target = aim_pos - ship;
            let dist = to_target.length().max(0.1);
            let outward = (ship - center).normalized();
            let tangent = Vec2::new(-outward.y, outward.x);
            let lateral_speed = relative.dot(tangent);
            let inward_speed = -relative.dot(outward);

            // Against an armed DefenseTurret, jink tangentially right after
            // firing a cannon shot while the breech reloads so 1st-order lead
            // flak misses instead of chewing through a hovering hull.
            let jinking = aim.kind == RaidTargetKind::Turret
                && raid.last_cannon_tick > 0
                && p.tick.saturating_sub(raid.last_cannon_tick) < JINK_TICKS
                && lateral_speed * raid.jink_side < JINK_MAX_LATERAL_SPEED
                && ship.distance_to(post) < HOLD_DRIFT - 14.0;
            if jinking {
                let radial_bias = if reach < aim.post_range - 4.0 {
                    0.22
                } else if reach > aim.post_range + 16.0 {
                    -0.16
                } else {
                    0.04
                };
                let jink_dir = (tangent * raid.jink_side + outward * radial_bias).normalized();
                let jink_err = shortest_heading_error(jink_dir.rotate_radians(-p.ship.angle));
                self.telemetry.raid = Some(raid);
                self.telemetry.reason = Some("evading anti-air flak");
                return CombatIntent {
                    tank: None,
                    flight: FlightIntent {
                        controls: SurfaceSortieAction {
                            horizontal: crate::combat_pilot::turn(c, jink_dir),
                            primary_held: jink_err.abs() < 0.65,
                            brake_held: inward_speed > 10.0,
                            interact_held: false,
                            claim_held: false,
                        },
                        ..Default::default()
                    },
                    weapons: SurfaceWeaponAction::default(),
                };
            }

            // Compute 1st-order ballistic cannon lead (+ atmospheric drag
            // compensation when inside the planet's atmosphere).
            let t_flight = (dist / CANNON_SPEED).clamp(0.02, 0.90);
            let mut cannon_aim = to_target + (aim.velocity - p.ship.velocity) * t_flight;
            if let Some(air) = &p.atmosphere {
                let target_motion = PilotMotion {
                    position: aim_pos,
                    velocity: aim.velocity,
                    angle: 0.0,
                    spin: 0.0,
                };
                if let Some(drag_aim) = air.cannon_aim(p.ship, target_motion, cannon_aim) {
                    cannon_aim = drag_aim;
                }
            }
            let cannon_err = shortest_heading_error(cannon_aim.rotate_radians(-p.ship.angle));
            let laser_err = shortest_heading_error(to_target.rotate_radians(-p.ship.angle));

            if let Some(supply) = c.supply {
                if supply.energy_percent < RAID_LASER_ENERGY_PAUSE {
                    raid.laser_conserving = true;
                } else if supply.energy_percent >= RAID_LASER_ENERGY_RESUME {
                    raid.laser_conserving = false;
                }
            } else {
                raid.laser_conserving = false;
            }
            let cannon_gate = if aim.kind == RaidTargetKind::Foundry {
                FOUNDRY_CANNON_GATE
            } else {
                CANNON_GATE
            };
            let cannon = c.cannon_ready
                && aim.visible
                && cannon_err.abs() < cannon_gate
                && dist <= CANNON_RANGE;
            let laser_clear = raid.last_cannon_tick == 0
                || p.tick.saturating_sub(raid.last_cannon_tick) >= SHELL_LASER_CLEARANCE_TICKS;
            // Ship lasers deal zero damage to `FieldFoundry` or planetary rock;
            // keep the beam off against an exposed hearth and pause bursts
            // against `Turret` / `Canopy` below `RAID_LASER_ENERGY_PAUSE` so
            // `25%` cannon reloads never starve.
            let laser = !cannon
                && laser_clear
                && aim.kind != RaidTargetKind::Foundry
                && !raid.laser_conserving
                && c.laser_available
                && aim.visible
                && laser_err.abs() < LASER_GATE
                && dist <= LASER_RANGE;

            self.telemetry.raid = Some(raid);
            self.telemetry.reason = Some(aim.kind.label());

            let aim_vec = if c.cannon_ready {
                cannon_aim
            } else {
                to_target
            };
            // Against an armed turret, allow gentle tangential drift while
            // aiming; against an unguarded canopy/foundry, brake firmly steady.
            let brake = if aim.kind == RaidTargetKind::Turret {
                inward_speed > 5.0 || relative.length() > 16.0 || reach < aim.post_range - 12.0
            } else {
                true
            };
            return CombatIntent {
                tank: None,
                flight: FlightIntent {
                    controls: SurfaceSortieAction {
                        horizontal: crate::combat_pilot::turn(c, aim_vec),
                        primary_held: false,
                        brake_held: brake,
                        interact_held: false,
                        claim_held: false,
                    },
                    ..Default::default()
                },
                weapons: SurfaceWeaponAction { laser, cannon },
            };
        }

        self.telemetry.raid = Some(raid);
        let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
        let lift = (ship - p.planet.motion.position).normalized();
        let falling = (-(p.ship.velocity - p.planet.motion.velocity).dot(lift)).max(0.0);
        let low = altitude < 70.0 + falling * falling / 50.0;
        let limits = c.recovery.flight.flight.limits;
        let turn = shortest_heading_error(lift.rotate_radians(-p.ship.angle)).abs();
        let turning = turn / limits.turn_speed.max(0.1)
            + limits.turn_speed / limits.turn_acceleration.max(0.1);
        let plunging = falling > 2.0 && altitude < falling * turning + falling * falling / 50.0;

        if reach < MIN_RAID_RANGE && !within_ground_band(o) {
            self.telemetry.reason = Some("pulling up from launch site");
            return self.leave_reach(o, aim.position, planet);
        }

        let radial = ship - center;
        let outward = radial.normalized();
        let height = post.distance_to(center);
        let near = radial.length() < height + ARC_REACH;
        if low && !over {
            self.telemetry.reason = Some("climbing clear of a planet");
            let desired = p.planet.motion.velocity + lift * 18.0;
            if near {
                return self.steer(o, desired, plunging);
            }
            return self.guide(o, desired);
        }

        let (reason, mut desired) = if near && bearing.abs() <= POST_SWING {
            let delta = post - ship;
            (
                "closing on raid firing post",
                planet.velocity_at(post)
                    + delta.normalized() * (delta.length() * 0.7).min(CLOSING_SPEED),
            )
        } else if radial.length() < height - ARC_SLACK {
            let rise = ((height - radial.length()) * 0.7).min(RISING_SPEED);
            ("rising to raid altitude", frame + outward * rise)
        } else if near {
            let short = signed_angle(outward, (post - center).normalized());
            let long = short - std::f32::consts::TAU.copysign(short);
            let hot = |angle| {
                o.sun
                    .is_some_and(|sun| crosses_heat(center, height, outward, angle, sun))
            };
            let to_go = if hot(short) && !hot(long) {
                long
            } else {
                short
            };
            let tangent = Vec2::new(-outward.y, outward.x) * to_go.signum();
            let along = (to_go.abs() * radial.length() * 0.7).min(ARC_SPEED);
            let rise = ((height - radial.length()) * 0.7).clamp(-ARC_SPEED, RISING_SPEED);
            (
                "orbiting to launch complex",
                frame + tangent * along + outward * rise,
            )
        } else {
            let waypoint = self.route_waypoint(o, post, Some(planet.index));
            let delta = waypoint - ship;
            (
                "flying to rival launch planet",
                self.detour_velocity(o, planet.velocity_at(post))
                    + delta.normalized() * (delta.length() * 0.7).min(TRAVEL_SPEED),
            )
        };
        self.telemetry.reason = Some(reason);

        let above = (radial.length() - height + 5.0).max(0.0);
        let limit = libm::sqrtf(2.0 * GLIDE_DECELERATION * above).min(GLIDE_GAIN * above);
        let inward = -(desired - frame).dot(outward);
        if inward > limit {
            desired += outward * (inward - limit);
        }
        let wanted = (desired - frame).length();
        let brake = over
            && (-relative.dot(outward) > limit + 3.0
                || relative.length() > wanted + 4.0
                || wanted < 10.0);
        if near {
            return self.steer(o, desired, brake || plunging);
        }
        self.guide_with_brake(o, desired, brake)
    }
}

fn crosses_heat(center: Vec2, height: f32, from: Vec2, angle: f32, sun: MissionObstacle) -> bool {
    let steps = libm::ceilf(angle.abs() / 0.1).max(1.0);
    (0..=steps as u32).any(|step| {
        let point = center + from.rotate_radians(angle * step as f32 / steps) * height;
        point.distance_to(sun.position) < sun.radius + SUN_MARGIN
    })
}

fn signed_angle(from: Vec2, to: Vec2) -> f32 {
    libm::atan2f(from.x * to.y - from.y * to.x, from.dot(to))
}

#[cfg(test)]
#[path = "mission_raid_tests.rs"]
mod tests;
