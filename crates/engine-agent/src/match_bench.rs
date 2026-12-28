//! Parallel headless 1v1 Spacewars Material Match benchmarking.
//!
//! Runs paired seat-swapped 1v1 matches (`[Candidate, Opponent]` and
//! `[Opponent, Candidate]` per seed) using the exact same
//! [`SurfaceSortieScenario`], [`MissionBot`], [`LiveObjectivePlanner`],
//! [`MissionEvaluator`], [`LearnedTransferHost`], and [`C3ShipHost`] stack as
//! live `engine-client` matches. Emits structured JSON reports (for comparing
//! before/after changes via `--baseline`) and concise behavioral summaries.

use crate::{
    c3_ship_host::{C3ShipHost, C3ShipSeatTelemetry},
    creature_brains::LiveCreatureDriver,
};
use engine_common::{
    CombatBreakSettings, MatchClimate, MaterialCombatSettings, Scenario, SpacewarsController,
};
use engine_core::planning::Work;
use rayon::prelude::*;
use scenario_spacewars::{
    PlayerId, SideId,
    surface_sortie::{
        ForwardOutpostBuilder, FoundryLauncher, FoundryStage, PilotLocation, SurfaceSortieScenario,
        live_planning::LiveObjectivePlanner,
        match_rules::{MatchEndReason, MatchOutcome},
    },
};
use serde::{Deserialize, Serialize};
use spacewars_ai::{
    BrainReset,
    mission_evaluation::{DEFAULT_WORK, MissionEvaluator},
    mission_learned_transfer::LearnedTransferHost,
    mission_pilot::MissionGoal,
    mission_policy::{MissionBot, MissionPolicy, MissionRecoveryProfile},
};
use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

pub const MATCH_BENCH_SCHEMA_VERSION: u32 = 1;

const STEP: Duration = Duration::from_nanos(16_666_667);
const BUDGET_REASON: &str = "transfer exhausted its progress budget";
const OBSERVATION_WORK: Work = Work {
    graph: DEFAULT_WORK.graph,
    physics_queries: 384,
};

/// Human-friendly CLI label for a Spacewars bot controller.
pub fn controller_slug(controller: SpacewarsController) -> &'static str {
    match controller {
        SpacewarsController::Human => "human",
        SpacewarsController::RuleBot => "legacy-bot",
        SpacewarsController::PlannerBot => "planner-bot",
        SpacewarsController::DestinationBot => "mission-v12",
        SpacewarsController::ValueBot => "value-v13",
        SpacewarsController::RecoveryBot => "recovery-v1",
        SpacewarsController::LearnedFlightBot => "learned-flight-v1",
        SpacewarsController::C3ShipBot => "c3-ship",
    }
}

/// Parses a Spacewars bot controller specifier accepted by `match-bench`.
pub fn parse_bot_controller(spec: &str) -> Result<SpacewarsController, String> {
    match spec.trim().to_ascii_lowercase().as_str() {
        "c3-ship" | "c3-ship-bot" | "c3_ship" | "c3" => Ok(SpacewarsController::C3ShipBot),
        "recovery-v1" | "recovery-bot" | "recovery" => Ok(SpacewarsController::RecoveryBot),
        "learned-flight-v1" | "learned-flight-bot" | "learned" => {
            Ok(SpacewarsController::LearnedFlightBot)
        }
        "value-v13" | "value-bot" | "value" => Ok(SpacewarsController::ValueBot),
        "mission-v12" | "destination-bot" | "destination" => {
            Ok(SpacewarsController::DestinationBot)
        }
        "planner-bot" | "planner" => Ok(SpacewarsController::PlannerBot),
        "legacy-bot" | "rule-bot" | "legacy" => Ok(SpacewarsController::RuleBot),
        other => Err(format!(
            "unknown bot controller '{other}'; expected one of: c3-ship, recovery-v1, learned-flight-v1, value-v13, mission-v12, planner-bot, legacy-bot"
        )),
    }
}

/// Parses a seed list such as `"1..=6"`, `"1..7"`, `"1,2,3"`, or `"42"`.
pub fn parse_seeds(spec: &str) -> Result<Vec<u64>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("seed specification cannot be empty".into());
    }
    let mut seeds = Vec::new();
    for part in trimmed.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        if let Some((start, end)) = token.split_once("..=") {
            let a: u64 = start
                .trim()
                .parse()
                .map_err(|_| format!("invalid seed range start in '{token}'"))?;
            let b: u64 = end
                .trim()
                .parse()
                .map_err(|_| format!("invalid seed range end in '{token}'"))?;
            if a > b {
                return Err(format!("empty seed range '{token}'"));
            }
            seeds.extend(a..=b);
        } else if let Some((start, end)) = token.split_once("..") {
            let a: u64 = start
                .trim()
                .parse()
                .map_err(|_| format!("invalid seed range start in '{token}'"))?;
            let b: u64 = end
                .trim()
                .parse()
                .map_err(|_| format!("invalid seed range end in '{token}'"))?;
            if a >= b {
                return Err(format!("empty seed range '{token}'"));
            }
            seeds.extend(a..b);
        } else {
            let v: u64 = token
                .parse()
                .map_err(|_| format!("invalid seed '{token}'"))?;
            seeds.push(v);
        }
    }
    if seeds.is_empty() {
        return Err("seed specification produced zero seeds".into());
    }
    Ok(seeds)
}

#[derive(Clone)]
pub struct MatchBenchConfig {
    pub candidate: SpacewarsController,
    pub candidate_driver: Option<(LiveCreatureDriver, Option<u32>)>,
    pub opponents: Vec<SpacewarsController>,
    pub opponent_driver: Option<(LiveCreatureDriver, Option<u32>)>,
    pub c3_combat: bool,
    pub seeds: Vec<u64>,
    pub seconds: u64,
    pub garrison: bool,
    pub planetary: bool,
    pub workers: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GoalTicks {
    pub total: u64,
    pub launch: u64,
    pub transfer: u64,
    pub capture: u64,
    pub hunt: u64,
    pub avoid_sun: u64,
    pub recover: u64,
    pub other: u64,
}

impl GoalTicks {
    fn record(&mut self, goal: MissionGoal) {
        self.total += 1;
        match goal {
            MissionGoal::Launch => self.launch += 1,
            MissionGoal::Transfer => self.transfer += 1,
            MissionGoal::Capture => self.capture += 1,
            MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Assault | MissionGoal::Raid => {
                self.hunt += 1
            }
            MissionGoal::AvoidSun => self.avoid_sun += 1,
            MissionGoal::Recover | MissionGoal::Blocked => self.recover += 1,
            MissionGoal::Select
            | MissionGoal::Patrol
            | MissionGoal::Disengage
            | MissionGoal::Repair
            | MissionGoal::Colonize
            | MissionGoal::TankTrip => self.other += 1,
        }
    }

    fn add(&mut self, rhs: Self) {
        self.total += rhs.total;
        self.launch += rhs.launch;
        self.transfer += rhs.transfer;
        self.capture += rhs.capture;
        self.hunt += rhs.hunt;
        self.avoid_sun += rhs.avoid_sun;
        self.recover += rhs.recover;
        self.other += rhs.other;
    }

    fn to_pct(self) -> GoalPct {
        let denom = self.total.max(1) as f64;
        let pct = |n: u64| (n as f64) * 100.0 / denom;
        GoalPct {
            launch: pct(self.launch),
            transfer: pct(self.transfer),
            capture: pct(self.capture),
            hunt: pct(self.hunt),
            avoid_sun: pct(self.avoid_sun),
            recover: pct(self.recover),
            other: pct(self.other),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GoalPct {
    pub launch: f64,
    pub transfer: f64,
    pub capture: f64,
    pub hunt: f64,
    pub avoid_sun: f64,
    pub recover: f64,
    pub other: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeatMatchMetrics {
    pub controller: String,
    pub owned_planets: usize,
    pub alive: bool,
    pub sorties: u32,
    pub handoffs: u32,
    pub leg_ticks: Vec<u64>,
    pub replans: u32,
    pub budget_replans: u32,
    pub ship_losses: u64,
    pub recoveries: u32,
    pub goal_ticks: GoalTicks,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3: Option<C3ShipSeatTelemetry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchResultKind {
    Win,
    Loss,
    Draw,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub seed: u64,
    /// `0` when candidate played P1, `1` when candidate played P2.
    pub candidate_seat: usize,
    pub ticks: u64,
    pub seconds: f64,
    pub candidate_result: MatchResultKind,
    pub end_reason: String,
    pub seats: [SeatMatchMetrics; 2],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SideAggregate {
    pub mean_owned_planets: f64,
    pub total_sorties: u32,
    pub mean_sorties: f64,
    pub total_handoffs: u32,
    pub mean_leg_ticks: Option<f64>,
    pub total_replans: u32,
    pub total_budget_replans: u32,
    pub total_ship_losses: u64,
    pub total_recoveries: u32,
    pub total_deaths: u32,
    pub goal_pct: GoalPct,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3_share_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3_nav_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3_land_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3_combat_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c3_handback_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchupSummary {
    pub opponent: String,
    pub opponent_controller: SpacewarsController,
    pub matches: u32,
    pub wins: u32,
    pub losses: u32,
    pub draws: u32,
    pub wins_by_kill: u32,
    pub wins_by_planets: u32,
    pub losses_by_death: u32,
    pub losses_by_planets: u32,
    pub mean_match_seconds: f64,
    pub candidate: SideAggregate,
    pub opponent_stats: SideAggregate,
    pub games: Vec<MatchRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchBenchReport {
    pub schema_version: u32,
    pub candidate: String,
    pub candidate_controller: SpacewarsController,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain_generation: Option<u32>,
    pub c3_combat: bool,
    pub seeds: Vec<u64>,
    pub seconds: u64,
    pub garrison: bool,
    pub planetary: bool,
    pub wall_seconds: f64,
    pub matchups: Vec<MatchupSummary>,
}

fn mission_policy(controller: SpacewarsController) -> MissionPolicy {
    match controller {
        SpacewarsController::PlannerBot => MissionPolicy::Planner,
        SpacewarsController::DestinationBot => MissionPolicy::DestinationPlanner,
        SpacewarsController::ValueBot
        | SpacewarsController::RecoveryBot
        | SpacewarsController::LearnedFlightBot
        | SpacewarsController::C3ShipBot => MissionPolicy::ValuePlanner,
        SpacewarsController::Human | SpacewarsController::RuleBot => MissionPolicy::Legacy,
    }
}

fn recovery_profile(controller: SpacewarsController) -> MissionRecoveryProfile {
    if matches!(
        controller,
        SpacewarsController::RecoveryBot
            | SpacewarsController::LearnedFlightBot
            | SpacewarsController::C3ShipBot
    ) {
        MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1
    } else {
        MissionRecoveryProfile::Standard
    }
}

fn format_controller_label(
    controller: SpacewarsController,
    driver: Option<&(LiveCreatureDriver, Option<u32>)>,
    c3_combat: bool,
) -> String {
    if controller != SpacewarsController::C3ShipBot {
        return controller_slug(controller).to_owned();
    }
    let mode = if c3_combat { "" } else { ",nav+land" };
    match driver {
        Some((d, Some(generation))) => format!("c3-ship({}@g{generation}{mode})", d.slug()),
        Some((d, None)) => format!("c3-ship({}{mode})", d.slug()),
        None => format!("c3-ship(fallback{mode})"),
    }
}

/// Runs a single deterministic 1v1 Material Spacewars match between
/// `controllers[0]` (P1) and `controllers[1]` (P2).
pub fn run_single_match(
    seed: u64,
    controllers: [SpacewarsController; 2],
    seat_drivers: [Option<(LiveCreatureDriver, Option<u32>)>; 2],
    candidate_seat: usize,
    c3_combat: bool,
    seconds: u64,
    garrison: bool,
    planetary: bool,
) -> MatchRecord {
    let mut state = if garrison {
        SurfaceSortieScenario::init_material_match(seed)
    } else {
        SurfaceSortieScenario::init_material_match_without_garrison(seed)
    };
    let material_combat = MaterialCombatSettings::default();
    state.set_asteroid_pressure(material_combat.asteroids);
    if material_combat.water {
        state.enable_seeded_planet_water(seed);
        state.enable_water_cycle(MatchClimate::default());
    }
    if material_combat.loose_dirt {
        state.enable_dirt_mode(material_combat.dirt_mode);
    }
    if planetary {
        let ok = state.enable_planetary_start();
        debug_assert!(ok, "Planetary Start must initialize on generated match");
    }
    state.set_match_time_limit((seconds != 0).then(|| Duration::from_secs(seconds)));

    let recovery_profiles: [MissionRecoveryProfile; 2] =
        std::array::from_fn(|seat| recovery_profile(controllers[seat]));
    let learned_seats: [bool; 2] =
        std::array::from_fn(|seat| controllers[seat] == SpacewarsController::LearnedFlightBot);
    let c3_seats: [bool; 2] =
        std::array::from_fn(|seat| controllers[seat] == SpacewarsController::C3ShipBot);

    let mut pilots: [MissionBot; 2] = std::array::from_fn(|seat| {
        MissionBot::new(
            mission_policy(controllers[seat]),
            BrainReset {
                actor: PlayerId::from_index(seat).unwrap(),
                episode_seed: seed,
            },
            CombatBreakSettings::default(),
        )
        .with_recovery_profile(recovery_profiles[seat])
        .with_hunt_clearance_handoff(
            recovery_profiles[seat] == MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1,
        )
        .with_learned_transfer(learned_seats[seat])
    });
    let mut planetary_launchers: [Option<FoundryLauncher>; 2] = std::array::from_fn(|seat| {
        state
            .is_planetary_start()
            .then(|| state.foundry_controller_for(seat))
            .flatten()
    });
    let mut outpost_builders: [Option<ForwardOutpostBuilder>; 2] = [None, None];
    let mut learned = learned_seats.contains(&true).then(|| {
        LearnedTransferHost::new(2).expect("retained learned flight stack for match-bench")
    });
    let mut c3_ship = c3_seats
        .contains(&true)
        .then(|| C3ShipHost::with_seat_drivers(&c3_seats, &seat_drivers, &state, c3_combat));
    let mut evaluation = MissionEvaluator::new(2);
    let mut surveys = LiveObjectivePlanner::new(2, OBSERVATION_WORK);

    let mut goal_ticks = [GoalTicks::default(); 2];
    let mut max_ship_losses = [0u64; 2];

    let max_ticks = seconds.saturating_mul(60).saturating_add(2);
    for _ in 0..max_ticks {
        if state.match_outcome().is_some() {
            break;
        }
        let mut actions = Vec::new();
        for seat in 0..2 {
            if state
                .observation(seat)
                .pilot_vitals
                .is_some_and(|v| !v.alive())
            {
                planetary_launchers[seat] = None;
                outpost_builders[seat] = None;
                continue;
            }
            if let Some(mut launcher) = planetary_launchers[seat] {
                if state
                    .heavy_launch(seat)
                    .is_none_or(|obs| obs.boarded || obs.launch_phase_complete())
                {
                    planetary_launchers[seat] = None;
                } else {
                    if let Some(seat_actions) = state.foundry_actions(&mut launcher) {
                        actions.extend(seat_actions);
                    }
                    if launcher.stage() == FoundryStage::Stopped
                        && state
                            .heavy_launch(seat)
                            .is_some_and(|obs| obs.launch_phase_complete())
                    {
                        planetary_launchers[seat] = None;
                    } else {
                        planetary_launchers[seat] = Some(launcher);
                        continue;
                    }
                }
            }
            if outpost_builders[seat].is_none()
                && state.is_planetary_start()
                && pilots[seat].telemetry().goal == MissionGoal::Colonize
                && let Some(sortie) = pilots[seat].telemetry().colonize
                && state.location(seat) == PilotLocation::OnFoot
            {
                outpost_builders[seat] = state.forward_outpost_controller_for(seat, sortie.planet);
            }
            if let Some(mut builder) = outpost_builders[seat].take()
                && state.location(seat) == PilotLocation::OnFoot
                && !builder.is_done()
            {
                if let Some(seat_actions) = state.forward_outpost_actions(&mut builder) {
                    actions.extend(seat_actions);
                }
                if !builder.is_done() {
                    outpost_builders[seat] = Some(builder);
                    continue;
                }
            }

            let (mut o, intent) = if recovery_profiles[seat] != MissionRecoveryProfile::Standard {
                let (o, intent, _, _) = pilots[seat].decide_with_terrain_recovery_timed(
                    &mut state,
                    Default::default(),
                    &evaluation,
                );
                (o, intent)
            } else {
                let o = state.mission_observation_with_cadence(
                    seat,
                    pilots[seat].sensor_request(),
                    Default::default(),
                );
                let intent = pilots[seat].intent_with_evaluation(&o, &evaluation);
                (o, intent)
            };

            goal_ticks[seat].record(pilots[seat].telemetry().goal);
            if let Some(rec) = &o.local.combat.recovery.flight.pilot.recovery {
                max_ship_losses[seat] = max_ship_losses[seat].max(rec.ships_lost);
            }

            if let Some(host) = &mut c3_ship
                && host.seat_enabled(seat)
            {
                let orders = pilots[seat].ship_orders();
                actions.extend(host.actions(seat, &mut state, orders, intent));
            } else if let Some(host) = &mut learned
                && pilots[seat].learned_transfer()
            {
                let leg = pilots[seat].flight_leg();
                actions.extend(host.actions(seat, &mut state, leg, intent));
            } else {
                actions.extend(intent.encode(PlayerId::from_index(seat).unwrap()));
            }

            let request = evaluation.alternative_request(&o, pilots[seat].telemetry());
            surveys.observe_destination_cover(&state, seat, &mut o, request);
            evaluation.observe(&o, pilots[seat].telemetry());
        }

        let allocation = surveys.advance_with_state(&state).unwrap();
        let _ = evaluation.advance(
            state.tick(),
            Work {
                graph: OBSERVATION_WORK.graph - allocation.charged.graph,
                physics_queries: OBSERVATION_WORK.physics_queries
                    - allocation.charged.physics_queries,
            },
        );
        let _ = SurfaceSortieScenario::step(&mut state, &actions, STEP);
    }

    let round = state
        .match_observation()
        .expect("material match observation");
    let sides = [SideId::SIDE_1, SideId::SIDE_2];
    let candidate_result = match round.outcome {
        Some(MatchOutcome::Draw) => MatchResultKind::Draw,
        Some(outcome) => {
            if outcome.includes_seat(candidate_seat, &sides) {
                MatchResultKind::Win
            } else {
                MatchResultKind::Loss
            }
        }
        None => {
            let opp = 1 - candidate_seat;
            match round.owned_planets[candidate_seat].cmp(&round.owned_planets[opp]) {
                std::cmp::Ordering::Greater => MatchResultKind::Win,
                std::cmp::Ordering::Less => MatchResultKind::Loss,
                std::cmp::Ordering::Equal => MatchResultKind::Draw,
            }
        }
    };
    let end_reason = match round.reason {
        Some(MatchEndReason::PilotDeath) => "pilot_death",
        Some(MatchEndReason::SimultaneousDeaths) => "simultaneous_deaths",
        Some(MatchEndReason::TimeLimit) => "time_limit",
        None => "in_progress",
    }
    .to_owned();

    let seats = std::array::from_fn(|seat| {
        let telemetry = pilots[seat].telemetry();
        let mut selected = None;
        let mut leg_ticks = Vec::new();
        for event in &telemetry.events {
            match event.kind {
                "selected" => selected = Some((event.planet, event.tick)),
                "arrived" => {
                    if let Some((planet, tick)) = selected.take()
                        && planet == event.planet
                    {
                        leg_ticks.push(event.tick.saturating_sub(tick));
                    }
                }
                _ => {}
            }
        }
        let alive = state
            .observation(seat)
            .pilot_vitals
            .is_none_or(|v| v.alive());
        SeatMatchMetrics {
            controller: controller_slug(controllers[seat]).to_owned(),
            owned_planets: round.owned_planets[seat],
            alive,
            sorties: telemetry.completed_sorties,
            handoffs: telemetry
                .events
                .iter()
                .filter(|e| e.kind == "arrived")
                .count() as u32,
            leg_ticks,
            replans: telemetry.replans,
            budget_replans: telemetry
                .events
                .iter()
                .filter(|e| e.kind == "replan" && e.reason == Some(BUDGET_REASON))
                .count() as u32,
            ship_losses: max_ship_losses[seat],
            recoveries: telemetry.completed_recoveries,
            goal_ticks: goal_ticks[seat],
            c3: c3_ship
                .as_ref()
                .and_then(|host| host.telemetry(seat).cloned()),
        }
    });

    MatchRecord {
        seed,
        candidate_seat,
        ticks: state.tick(),
        seconds: round.elapsed_seconds,
        candidate_result,
        end_reason,
        seats,
    }
}

fn aggregate_side<'a>(metrics: impl Iterator<Item = &'a SeatMatchMetrics>) -> SideAggregate {
    let items: Vec<&SeatMatchMetrics> = metrics.collect();
    let n = items.len().max(1) as f64;
    let mut agg = SideAggregate::default();
    let mut owned_sum = 0usize;
    let mut leg_sum = 0u64;
    let mut leg_count = 0u64;
    let mut goal_sum = GoalTicks::default();
    let mut c3_total = 0u64;
    let mut c3_nav = 0u64;
    let mut c3_land = 0u64;
    let mut c3_combat = 0u64;
    let mut c3_handback = 0u64;
    let mut has_c3 = false;

    for m in &items {
        owned_sum += m.owned_planets;
        agg.total_sorties += m.sorties;
        agg.total_handoffs += m.handoffs;
        for &lt in &m.leg_ticks {
            leg_sum += lt;
            leg_count += 1;
        }
        agg.total_replans += m.replans;
        agg.total_budget_replans += m.budget_replans;
        agg.total_ship_losses += m.ship_losses;
        agg.total_recoveries += m.recoveries;
        if !m.alive {
            agg.total_deaths += 1;
        }
        goal_sum.add(m.goal_ticks);
        if let Some(c3) = &m.c3 {
            has_c3 = true;
            c3_total += c3.c3_ticks;
            c3_nav += c3.nav_ticks;
            c3_land += c3.land_ticks;
            c3_combat += c3.combat_ticks;
            c3_handback += c3.handback_ticks;
        }
    }

    agg.mean_owned_planets = owned_sum as f64 / n;
    agg.mean_sorties = f64::from(agg.total_sorties) / n;
    agg.mean_leg_ticks = (leg_count > 0).then(|| leg_sum as f64 / leg_count as f64);
    agg.goal_pct = goal_sum.to_pct();
    if has_c3 {
        let denom = (c3_total + c3_handback).max(1) as f64;
        agg.c3_share_pct = Some(c3_total as f64 * 100.0 / denom);
        agg.c3_nav_pct = Some(c3_nav as f64 * 100.0 / denom);
        agg.c3_land_pct = Some(c3_land as f64 * 100.0 / denom);
        agg.c3_combat_pct = Some(c3_combat as f64 * 100.0 / denom);
        agg.c3_handback_pct = Some(c3_handback as f64 * 100.0 / denom);
    }
    agg
}

/// Executes paired seat-swapped 1v1 Spacewars matches across all configured
/// opponents and seeds in parallel.
pub fn run_match_bench(config: &MatchBenchConfig) -> Result<MatchBenchReport, String> {
    let started = Instant::now();
    let jobs: Vec<(usize, u64, usize)> = config
        .opponents
        .iter()
        .enumerate()
        .flat_map(|(opp_idx, _)| {
            config
                .seeds
                .iter()
                .flat_map(move |&seed| [(opp_idx, seed, 0usize), (opp_idx, seed, 1usize)])
        })
        .collect();

    let run_jobs = || -> Vec<(usize, MatchRecord)> {
        jobs.par_iter()
            .map(|&(opp_idx, seed, cand_seat)| {
                let opp_ctrl = config.opponents[opp_idx];
                let (controllers, seat_drivers) = if cand_seat == 0 {
                    (
                        [config.candidate, opp_ctrl],
                        [
                            config.candidate_driver.clone(),
                            config.opponent_driver.clone(),
                        ],
                    )
                } else {
                    (
                        [opp_ctrl, config.candidate],
                        [
                            config.opponent_driver.clone(),
                            config.candidate_driver.clone(),
                        ],
                    )
                };
                let record = run_single_match(
                    seed,
                    controllers,
                    seat_drivers,
                    cand_seat,
                    config.c3_combat,
                    config.seconds,
                    config.garrison,
                    config.planetary,
                );
                (opp_idx, record)
            })
            .collect()
    };

    let mut results = if let Some(workers) = config.workers {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers.max(1))
            .build()
            .map_err(|e| format!("failed to build rayon thread pool: {e}"))?;
        pool.install(run_jobs)
    } else {
        run_jobs()
    };

    results.sort_by_key(|(opp_idx, rec)| (*opp_idx, rec.seed, rec.candidate_seat));

    let mut matchups = Vec::with_capacity(config.opponents.len());
    for (opp_idx, &opp_ctrl) in config.opponents.iter().enumerate() {
        let games: Vec<MatchRecord> = results
            .iter()
            .filter(|(idx, _)| *idx == opp_idx)
            .map(|(_, rec)| rec.clone())
            .collect();
        let matches = games.len() as u32;
        let mut wins = 0u32;
        let mut losses = 0u32;
        let mut draws = 0u32;
        let mut wins_by_kill = 0u32;
        let mut wins_by_planets = 0u32;
        let mut losses_by_death = 0u32;
        let mut losses_by_planets = 0u32;
        let mut seconds_sum = 0.0f64;

        for g in &games {
            seconds_sum += g.seconds;
            match g.candidate_result {
                MatchResultKind::Win => {
                    wins += 1;
                    if g.end_reason == "pilot_death" {
                        wins_by_kill += 1;
                    } else {
                        wins_by_planets += 1;
                    }
                }
                MatchResultKind::Loss => {
                    losses += 1;
                    if g.end_reason == "pilot_death" {
                        losses_by_death += 1;
                    } else {
                        losses_by_planets += 1;
                    }
                }
                MatchResultKind::Draw => draws += 1,
            }
        }

        let candidate = aggregate_side(games.iter().map(|g| &g.seats[g.candidate_seat]));
        let opponent_stats = aggregate_side(games.iter().map(|g| &g.seats[1 - g.candidate_seat]));
        let opponent_label =
            format_controller_label(opp_ctrl, config.opponent_driver.as_ref(), config.c3_combat);

        matchups.push(MatchupSummary {
            opponent: opponent_label,
            opponent_controller: opp_ctrl,
            matches,
            wins,
            losses,
            draws,
            wins_by_kill,
            wins_by_planets,
            losses_by_death,
            losses_by_planets,
            mean_match_seconds: seconds_sum / games.len().max(1) as f64,
            candidate,
            opponent_stats,
            games,
        });
    }

    let candidate_label = format_controller_label(
        config.candidate,
        config.candidate_driver.as_ref(),
        config.c3_combat,
    );
    Ok(MatchBenchReport {
        schema_version: MATCH_BENCH_SCHEMA_VERSION,
        candidate: candidate_label,
        candidate_controller: config.candidate,
        brain: config
            .candidate_driver
            .as_ref()
            .map(|(d, _)| d.slug().to_owned()),
        brain_generation: config.candidate_driver.as_ref().and_then(|(_, g)| *g),
        c3_combat: config.c3_combat,
        seeds: config.seeds.clone(),
        seconds: config.seconds,
        garrison: config.garrison,
        planetary: config.planetary,
        wall_seconds: started.elapsed().as_secs_f64(),
        matchups,
    })
}

fn fmt_signed_f64(delta: f64, decimals: usize) -> String {
    if delta >= 0.0 {
        format!("+{delta:.decimals$}")
    } else {
        format!("{delta:.decimals$}")
    }
}

fn fmt_signed_i64(delta: i64) -> String {
    if delta >= 0 {
        format!("+{delta}")
    } else {
        format!("{delta}")
    }
}

/// Renders a readable text/Markdown summary with optional side-by-side deltas
/// against a previously saved JSON baseline report.
pub fn format_table(report: &MatchBenchReport, baseline: Option<&MatchBenchReport>) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Spacewars 1v1 Match Benchmark — {} ({} seeds x 2 seat orders, {}s limit, garrison={}, planetary={}, wall {:.1}s)",
        report.candidate,
        report.seeds.len(),
        report.seconds,
        if report.garrison { "on" } else { "off" },
        if report.planetary { "on" } else { "off" },
        report.wall_seconds,
    );
    if let Some(base) = baseline {
        let _ = writeln!(out, "Baseline: {}", base.candidate);
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| Opponent | W-L-D | Avg Planets (C vs O) | Sorties (C vs O) | Mean Leg (C vs O) | Budget Replans | Ship Losses (C vs O) | Deaths (C vs O) | Avg Len |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | --- | --- | --- | --- | --- | --- | ---: |"
    );

    for m in &report.matchups {
        let base_m = baseline.and_then(|b| {
            b.matchups
                .iter()
                .find(|bm| bm.opponent_controller == m.opponent_controller)
        });
        let wld = match base_m {
            Some(bm) => format!(
                "{}-{}-{} ({}W)",
                m.wins,
                m.losses,
                m.draws,
                fmt_signed_i64(i64::from(m.wins) - i64::from(bm.wins))
            ),
            None => format!("{}-{}-{}", m.wins, m.losses, m.draws),
        };
        let planets = match base_m {
            Some(bm) => format!(
                "{:.2} ({}) vs {:.2}",
                m.candidate.mean_owned_planets,
                fmt_signed_f64(
                    m.candidate.mean_owned_planets - bm.candidate.mean_owned_planets,
                    2
                ),
                m.opponent_stats.mean_owned_planets
            ),
            None => format!(
                "{:.2} vs {:.2}",
                m.candidate.mean_owned_planets, m.opponent_stats.mean_owned_planets
            ),
        };
        let sorties = match base_m {
            Some(bm) => format!(
                "{} ({}) vs {}",
                m.candidate.total_sorties,
                fmt_signed_i64(
                    i64::from(m.candidate.total_sorties) - i64::from(bm.candidate.total_sorties)
                ),
                m.opponent_stats.total_sorties
            ),
            None => format!(
                "{} vs {}",
                m.candidate.total_sorties, m.opponent_stats.total_sorties
            ),
        };
        let fmt_leg = |v: Option<f64>| v.map_or_else(|| "-".into(), |t| format!("{t:.0}t"));
        let leg = match (
            m.candidate.mean_leg_ticks,
            base_m.and_then(|b| b.candidate.mean_leg_ticks),
        ) {
            (Some(cur), Some(prev)) => format!(
                "{cur:.0}t ({}) vs {}",
                fmt_signed_f64(cur - prev, 0),
                fmt_leg(m.opponent_stats.mean_leg_ticks)
            ),
            _ => format!(
                "{} vs {}",
                fmt_leg(m.candidate.mean_leg_ticks),
                fmt_leg(m.opponent_stats.mean_leg_ticks)
            ),
        };
        let budget = format!(
            "{} vs {}",
            m.candidate.total_budget_replans, m.opponent_stats.total_budget_replans
        );
        let losses = match base_m {
            Some(bm) => format!(
                "{} ({}) vs {}",
                m.candidate.total_ship_losses,
                fmt_signed_i64(
                    m.candidate.total_ship_losses as i64 - bm.candidate.total_ship_losses as i64
                ),
                m.opponent_stats.total_ship_losses
            ),
            None => format!(
                "{} vs {}",
                m.candidate.total_ship_losses, m.opponent_stats.total_ship_losses
            ),
        };
        let deaths = format!(
            "{} vs {}",
            m.candidate.total_deaths, m.opponent_stats.total_deaths
        );
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {:.0}s |",
            m.opponent, wld, planets, sorties, leg, budget, losses, deaths, m.mean_match_seconds
        );
    }

    for m in &report.matchups {
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "vs {}: wins {} (kill={}, planets={}), losses {} (death={}, planets={}), draws {}",
            m.opponent,
            m.wins,
            m.wins_by_kill,
            m.wins_by_planets,
            m.losses,
            m.losses_by_death,
            m.losses_by_planets,
            m.draws,
        );
        if let Some(share) = m.candidate.c3_share_pct {
            let _ = writeln!(
                out,
                "  C3 ticks: {:.1}% active (nav {:.1}%, land {:.1}%, combat {:.1}%) · handback {:.1}%",
                share,
                m.candidate.c3_nav_pct.unwrap_or(0.0),
                m.candidate.c3_land_pct.unwrap_or(0.0),
                m.candidate.c3_combat_pct.unwrap_or(0.0),
                m.candidate.c3_handback_pct.unwrap_or(0.0),
            );
        }
        let g = m.candidate.goal_pct;
        let _ = writeln!(
            out,
            "  Candidate goals: launch {:.0}% · transfer {:.0}% · capture {:.0}% · hunt {:.0}% · avoid_sun {:.0}% · recover {:.0}% · other {:.0}%",
            g.launch, g.transfer, g.capture, g.hunt, g.avoid_sun, g.recover, g.other,
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_brains::{CreatureBrainEntry, CreatureBrainOrigin};
    use engine_common::{CreatureTask, brain_controls::BodyProfile};
    use spacewars_ai::c3::C3Genome;

    #[test]
    fn parse_seeds_handles_ranges_lists_and_rejects_empty() {
        assert_eq!(parse_seeds("1..=4").unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(parse_seeds("1..4").unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_seeds("7, 2..=3, 10").unwrap(), vec![7, 2, 3, 10]);
        assert!(parse_seeds("").is_err());
        assert!(parse_seeds("5..=2").is_err());
    }

    #[test]
    fn match_bench_runs_paired_c3_ship_matches_and_renders_baseline_diff() {
        let genome =
            C3Genome::random_for_binding(7, 0, engine_common::brain_controls::BrainBinding::ship());
        let entry = CreatureBrainEntry::new(
            "synth-ship",
            CreatureBrainOrigin {
                name: "Synth Ship".into(),
                task: CreatureTask::SpacewarsShip,
                source_run_id: None,
                generation: Some(12),
                recipe: None,
                notes: None,
            },
            genome,
        )
        .unwrap();
        let driver = LiveCreatureDriver::from_entry(&entry, BodyProfile::ship()).unwrap();

        let cfg = MatchBenchConfig {
            candidate: SpacewarsController::C3ShipBot,
            candidate_driver: Some((driver, Some(12))),
            opponents: vec![SpacewarsController::RecoveryBot],
            opponent_driver: None,
            c3_combat: true,
            seeds: vec![1],
            seconds: 2,
            garrison: false,
            planetary: false,
            workers: Some(2),
        };
        let report = run_match_bench(&cfg).unwrap();
        assert_eq!(report.schema_version, MATCH_BENCH_SCHEMA_VERSION);
        assert_eq!(report.matchups.len(), 1);
        let m = &report.matchups[0];
        assert_eq!(m.matches, 2);
        assert_eq!(m.games[0].candidate_seat, 0);
        assert_eq!(m.games[1].candidate_seat, 1);
        assert!(m.candidate.c3_share_pct.is_some_and(|pct| pct > 0.0));

        // JSON round-trip and baseline table rendering both succeed cleanly.
        let json = serde_json::to_string(&report).unwrap();
        let decoded: MatchBenchReport = serde_json::from_str(&json).unwrap();
        let table = format_table(&report, Some(&decoded));
        assert!(table.contains("c3-ship(synth-ship@g12)"));
        assert!(table.contains("recovery-v1"));
        assert!(table.contains("C3 ticks:"));
        assert!(table.contains("Candidate goals:"));
    }
}
