use super::*;
use crate::{
    BrainReset,
    combat_pilot::CombatIntent,
    mission_evaluation::{DEFAULT_WORK, FlagValueShadow, MissionEvaluator},
    mission_learned_transfer::LearnedTransferHost,
    mission_policy::{MissionBot, MissionPolicy},
};
use engine_common::{Action, CombatBreakSettings, Scenario};
use engine_core::{Vec2, planning::Work};
use scenario_spacewars::{
    SideId,
    surface_sortie::{
        PlanetFlagObservation, SurfaceSortieScenario, SurfaceSortieState,
        combat::SurfaceWeaponAction,
        live_planning::{FlagSurveyPlanner, LiveObjectivePlanner},
        match_rules::MatchRoster,
        mission::{ArenaLayout, LandingSurveyCadence},
    },
};
use std::time::{Duration, Instant};

const DT: Duration = Duration::from_nanos(16_666_667);
const OBSERVATION_WORK: Work = Work {
    graph: DEFAULT_WORK.graph,
    physics_queries: 384,
};

fn arena_match(seed: u64, roster: MatchRoster) -> SurfaceSortieState {
    let layout = if roster.seat_count() > 2 {
        ArenaLayout::FOUR_SEAT
    } else {
        ArenaLayout::STANDARD
    };
    let mut state = SurfaceSortieScenario::init_material_arena_roster(seed, layout, roster);
    state.enable_match_rules();
    SurfaceSortieScenario::step(&mut state, &[], DT);
    state
}

#[test]
fn two_seat_observations_borrow_unchanged_and_keep_exact_parity() {
    let mut state_a = arena_match(42, MatchRoster::one_vs_one());
    let mut state_b = arena_match(42, MatchRoster::one_vs_one());
    let o = state_a.mission_observation(0, None);
    let mut view = MultiSeatView::default();
    let projected = view.project(&o, None, false);
    assert!(matches!(projected, Cow::Borrowed(_)));
    assert_eq!(view.rival(), None);

    let mut bots_a = [
        MissionBot::new(
            MissionPolicy::ValuePlanner,
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        ),
        MissionBot::new(
            MissionPolicy::Legacy,
            BrainReset {
                actor: PlayerId::PLAYER_2,
                episode_seed: 42,
            },
            CombatBreakSettings::default(),
        ),
    ];
    let mut bots_b = bots_a.clone();
    let mut eval_a = MissionEvaluator::new(2);
    let mut eval_b = MissionEvaluator::new(2);

    for _ in 0..120 {
        let mut actions_a = Vec::new();
        let mut actions_b = Vec::new();
        for seat in 0..2 {
            let oa = state_a.mission_observation_with_cadence(
                seat,
                bots_a[seat].sensor_request(),
                LandingSurveyCadence::FourHz,
            );
            let ob = state_b.mission_observation_with_cadence(
                seat,
                bots_b[seat].sensor_request(),
                LandingSurveyCadence::FourHz,
            );
            let ia = bots_a[seat].intent_with_evaluation(&oa, &eval_a);
            let ib = bots_b[seat].intent_with_evaluation(&ob, &eval_b);
            assert_eq!(ia, ib);
            assert_eq!(bots_a[seat].telemetry().rival, None);
            eval_a.observe(&oa, bots_a[seat].telemetry());
            eval_b.observe(&ob, bots_b[seat].telemetry());
            actions_a.extend(ia.encode(PlayerId::from_index(seat).unwrap()));
            actions_b.extend(ib.encode(PlayerId::from_index(seat).unwrap()));
        }
        eval_a.advance(state_a.tick(), DEFAULT_WORK);
        eval_b.advance(state_b.tick(), DEFAULT_WORK);
        SurfaceSortieScenario::step(&mut state_a, &actions_a, DT);
        SurfaceSortieScenario::step(&mut state_b, &actions_b, DT);
    }

    let json = serde_json::to_string(bots_a[0].telemetry()).unwrap();
    assert!(
        !json.contains("\"rival\""),
        "2-seat telemetry omits rival: {json}"
    );
}

#[test]
fn rival_selection_weights_threat_objective_and_leader_with_hysteresis_and_skips_allies() {
    // 1. In 2v2 teams, a teammate is never selected even if synthetically placed right ahead.
    let team_state = arena_match(7, MatchRoster::two_vs_two());
    let mut team_o = team_state.mission_observation(0, None);
    let team_origin = team_o.local.combat.recovery.flight.pilot.ship.position;
    for op in &mut team_o.opponents {
        op.motion.position = team_origin + Vec2::new(900.0, 0.0);
        op.tank = None;
    }
    for target in &mut team_o.local.combat.targets {
        target.motion.position = team_origin + Vec2::new(900.0, 0.0);
        target.visible = false;
        target.ground_occluded = true;
        target.tank = None;
    }
    team_o.planets[2].claim.as_mut().unwrap().owner = Some(PlayerId::PLAYER_4);
    team_o.opponents.push(MissionOpponent {
        owner: PlayerId::PLAYER_2, // teammate on Side 1
        motion: scenario_spacewars::surface_sortie::pilot::PilotMotion {
            position: team_origin + Vec2::new(0.0, 20.0),
            velocity: Vec2::ZERO,
            angle: 0.0,
            spin: 0.0,
        },
        tank: None,
    });
    let mut team_view = MultiSeatView::default();
    let projected = team_view.project(&team_o, Some(2), false);
    assert_eq!(team_view.rival(), Some(PlayerId::PLAYER_4));
    assert_eq!(projected.opponent.unwrap().owner, PlayerId::PLAYER_4);
    assert_eq!(
        projected.local.combat.target.unwrap().owner,
        PlayerId::PLAYER_4
    );
    assert!(projected.opponents.is_empty());
    assert!(projected.allies.is_empty());
    assert!(projected.local.combat.targets.is_empty());

    // 2. In 4p FFA, leader pressure selects the opponent side holding the most planets.
    let state = arena_match(7, MatchRoster::free_for_all(4));
    let mut o = state.mission_observation(0, None);
    let origin = o.local.combat.recovery.flight.pilot.ship.position;
    for op in &mut o.opponents {
        op.motion.position = origin + Vec2::new(900.0, 0.0);
        op.tank = None;
    }
    for target in &mut o.local.combat.targets {
        target.motion.position = origin + Vec2::new(900.0, 0.0);
        target.visible = false;
        target.ground_occluded = true;
        target.tank = None;
    }
    if let Some(seats) = o.match_context.as_mut().and_then(|m| m.seats.as_mut()) {
        seats[1].owned_planets = 0; // P2
        seats[2].owned_planets = 0; // P3
        seats[3].owned_planets = 2; // P4 (leading opposing side)
    }
    let mut view = MultiSeatView::default();
    let projected = view.project(&o, None, false);
    assert_eq!(view.rival(), Some(PlayerId::PLAYER_4));
    assert_eq!(projected.opponent.unwrap().owner, PlayerId::PLAYER_4);

    // Slightly moving P3 closer (800m vs 900m) does not break hysteresis on P4.
    o.opponents
        .iter_mut()
        .find(|op| op.owner == PlayerId::PLAYER_3)
        .unwrap()
        .motion
        .position = origin + Vec2::new(800.0, 0.0);
    o.local
        .combat
        .targets
        .iter_mut()
        .find(|t| t.owner == PlayerId::PLAYER_3)
        .unwrap()
        .motion
        .position = origin + Vec2::new(800.0, 0.0);
    let _ = view.project(&o, None, false);
    assert_eq!(view.rival(), Some(PlayerId::PLAYER_4));

    // Bringing P3 into close visible combat (180m) overrides hysteresis immediately.
    let close = origin + Vec2::new(0.0, 180.0);
    o.opponents
        .iter_mut()
        .find(|op| op.owner == PlayerId::PLAYER_3)
        .unwrap()
        .motion
        .position = close;
    let p3_target = o
        .local
        .combat
        .targets
        .iter_mut()
        .find(|t| t.owner == PlayerId::PLAYER_3)
        .unwrap();
    p3_target.motion.position = close;
    p3_target.visible = true;
    p3_target.ground_occluded = false;
    let projected = view.project(&o, None, true);
    assert_eq!(view.rival(), Some(PlayerId::PLAYER_3));
    assert_eq!(
        projected.local.combat.target.unwrap().owner,
        PlayerId::PLAYER_3
    );

    // Eliminating the current rival (P3) hands off immediately to P4 (the leader).
    o.opponents.retain(|op| op.owner != PlayerId::PLAYER_3);
    o.local
        .combat
        .targets
        .retain(|t| t.owner != PlayerId::PLAYER_3);
    let projected = view.project(&o, None, true);
    assert_eq!(view.rival(), Some(PlayerId::PLAYER_4));
    assert_eq!(projected.opponent.unwrap().owner, PlayerId::PLAYER_4);
}

#[test]
fn team_projection_treats_teammate_holdings_as_own_even_after_teammate_elimination() {
    let state = arena_match(11, MatchRoster::two_vs_two());
    let mut o = state.mission_observation(0, None);
    let p1 = PlayerId::PLAYER_1;
    let p2 = PlayerId::PLAYER_2; // teammate on Side 1
    let p3 = PlayerId::PLAYER_3; // opponent on Side 2

    // Give planet 1 to teammate P2 with a flag, and planet 2 to enemy P3 with a flag.
    let pos1 = o.planets[1].motion.position + Vec2::Y * o.planets[1].radius;
    let c1 = o.planets[1].claim.as_mut().unwrap();
    c1.owner = Some(p2);
    c1.flag = Some(PlanetFlagObservation {
        player: p2,
        position: pos1,
        normal: Vec2::Y,
        raised_fraction: 1.0,
    });
    let pos2 = o.planets[2].motion.position + Vec2::Y * o.planets[2].radius;
    let c2 = o.planets[2].claim.as_mut().unwrap();
    c2.owner = Some(p3);
    c2.flag = Some(PlanetFlagObservation {
        player: p3,
        position: pos2,
        normal: Vec2::Y,
        raised_fraction: 1.0,
    });
    if let Some(seats) = o.match_context.as_mut().and_then(|m| m.seats.as_mut()) {
        seats[0].owned_planets = 1;
        seats[1].owned_planets = 1;
        seats[2].owned_planets = 1;
        seats[3].owned_planets = 0;
    }

    let normalized = normalize_allied_claims(&o);
    assert_eq!(
        normalized.planets[1].claim.as_ref().unwrap().owner,
        Some(p1)
    );
    assert_eq!(
        normalized.planets[1]
            .claim
            .as_ref()
            .unwrap()
            .flag
            .unwrap()
            .player,
        p1
    );
    assert_eq!(
        normalized.planets[2].claim.as_ref().unwrap().owner,
        Some(p3)
    );
    assert_eq!(side_owned_planets(o.match_context.as_ref().unwrap(), p1), 2);

    // Evaluator skips teammate planet 1 and surveys enemy planet 2.
    let bot = MissionBot::new(
        MissionPolicy::ValuePlanner,
        BrainReset {
            actor: p1,
            episode_seed: 11,
        },
        CombatBreakSettings::default(),
    );
    let mut mission = bot.telemetry().clone();
    mission.target = Some(0);
    let mut eval = MissionEvaluator::new(4);
    let flag_req = eval
        .flag_request(&o, &mission)
        .expect("enemy planet 2 flag survey");
    assert_eq!(flag_req.objective.planet, 2);
    assert_eq!(flag_req.objective.owner, p3);

    eval.observe(&o, &mission);
    for tick in 1..=6 {
        eval.advance(
            o.local.combat.recovery.flight.pilot.tick + tick,
            DEFAULT_WORK,
        );
    }
    let report = eval.latest(p1).expect("evaluation completed");
    assert!(
        report.candidates.iter().all(|c| c.planet != 1),
        "teammate's planet 1 must not be a capture candidate: {:?}",
        report.candidates
    );

    // Even after teammate P2 is eliminated (o.allies empty), planet 1 remains allied.
    o.allies.clear();
    if let Some(seats) = o.match_context.as_mut().and_then(|m| m.seats.as_mut()) {
        seats[1].alive = false;
    }
    let normalized_after = normalize_allied_claims(&o);
    assert_eq!(
        normalized_after.planets[1].claim.as_ref().unwrap().owner,
        Some(p1)
    );
    assert!(!match_unavailable(o.match_context.as_ref().unwrap(), p1));
}

#[test]
fn friendly_fire_discipline_holds_weapons_when_teammate_is_in_muzzle_corridor() {
    let state = arena_match(13, MatchRoster::two_vs_two());
    let mut o = state.mission_observation(0, None);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = Vec2::ZERO;
    p.ship.velocity = Vec2::ZERO;
    p.ship.angle = 0.0; // nose points along +Y
    p.ship_available = true;
    p.location = PilotLocation::Aboard(p.vehicle);

    // 1. Teammate directly ahead in corridor -> both laser and cannon suppressed.
    o.allies[0].motion.position = Vec2::new(5.0, 100.0);
    o.allies[0].motion.velocity = Vec2::ZERO;
    let mut intent = CombatIntent {
        weapons: SurfaceWeaponAction {
            laser: true,
            cannon: true,
        },
        ..Default::default()
    };
    suppress_friendly_fire(&o, &mut intent);
    assert!(!intent.weapons.laser);
    assert!(!intent.weapons.cannon);

    // 2. Teammate clear off to the side and stationary -> both weapons allowed.
    o.allies[0].motion.position = Vec2::new(35.0, 100.0);
    o.allies[0].motion.velocity = Vec2::ZERO;
    let mut clear = CombatIntent {
        weapons: SurfaceWeaponAction {
            laser: true,
            cannon: true,
        },
        ..Default::default()
    };
    suppress_friendly_fire(&o, &mut clear);
    assert!(clear.weapons.laser);
    assert!(clear.weapons.cannon);

    // 3. Teammate laterally clear right now, but crossing into the cannon path ->
    //    laser (instant beam) stays allowed, cannon (ballistic lead) is held.
    o.allies[0].motion.position = Vec2::new(25.0, 150.0);
    o.allies[0].motion.velocity = Vec2::new(-50.0, 0.0);
    let mut crossing = CombatIntent {
        weapons: SurfaceWeaponAction {
            laser: true,
            cannon: true,
        },
        ..Default::default()
    };
    suppress_friendly_fire(&o, &mut crossing);
    assert!(crossing.weapons.laser);
    assert!(!crossing.weapons.cannon);

    // 4. Teammate behind our ship -> both weapons allowed.
    o.allies[0].motion.position = Vec2::new(0.0, -50.0);
    o.allies[0].motion.velocity = Vec2::ZERO;
    let mut behind = CombatIntent {
        weapons: SurfaceWeaponAction {
            laser: true,
            cannon: true,
        },
        ..Default::default()
    };
    suppress_friendly_fire(&o, &mut behind);
    assert!(behind.weapons.laser);
    assert!(behind.weapons.cannon);
}

#[test]
fn eliminated_multi_seat_bot_stops_acting_while_survivors_continue() {
    let state = arena_match(19, MatchRoster::free_for_all(3));
    let mut bots: Vec<_> = (0..3)
        .map(|seat| {
            MissionBot::new(
                MissionPolicy::ValuePlanner,
                BrainReset {
                    actor: PlayerId::from_index(seat).unwrap(),
                    episode_seed: 19,
                },
                CombatBreakSettings::default(),
            )
        })
        .collect();
    let mut eval = MissionEvaluator::new(3);

    // Simulate seat 2 (P3) eliminated mid-round.
    let mut o2 = state.mission_observation(2, None);
    o2.match_context.as_mut().unwrap().seats.as_mut().unwrap()[2].alive = false;
    assert!(!seat_alive(
        o2.match_context.as_ref().unwrap(),
        PlayerId::PLAYER_3
    ));
    let intent2 = bots[2].intent_with_evaluation(&o2, &eval);
    assert_eq!(intent2, CombatIntent::default());
    assert_eq!(bots[2].telemetry().reason, Some("pilot eliminated"));
    assert_eq!(bots[2].telemetry().rival, None);
    assert_eq!(bots[2].telemetry().target, None);
    eval.observe(&o2, bots[2].telemetry());

    // Seats 0 and 1 still see an active match (against each other) and keep evaluating.
    for (seat, bot) in bots.iter_mut().enumerate().take(2) {
        let mut o = state.mission_observation(seat, None);
        o.match_context.as_mut().unwrap().seats.as_mut().unwrap()[2].alive = false;
        o.opponents.retain(|op| op.owner != PlayerId::PLAYER_3);
        o.local
            .combat
            .targets
            .retain(|t| t.owner != PlayerId::PLAYER_3);
        let actor = PlayerId::from_index(seat).unwrap();
        assert!(!match_unavailable(o.match_context.as_ref().unwrap(), actor));
        let _ = bot.intent_with_evaluation(&o, &eval);
        assert!(bot.telemetry().rival.is_some());
        assert_ne!(bot.telemetry().rival, Some(PlayerId::PLAYER_3));
        eval.observe(&o, bot.telemetry());
    }
    for step in 1..=8 {
        eval.advance(state.tick() + step, DEFAULT_WORK);
    }
    assert!(eval.latest(PlayerId::PLAYER_1).is_some());
    assert!(eval.latest(PlayerId::PLAYER_2).is_some());
    assert_eq!(
        eval.latest(PlayerId::PLAYER_3)
            .and_then(|r| r.inactive_reason),
        Some("match finished or pilot dead")
    );
}

fn run_multi_seat_bot_match(
    seed: u64,
    roster: MatchRoster,
    policy: MissionPolicy,
    use_learned_transfer: bool,
    ticks: usize,
) {
    let seat_count = roster.seat_count();
    let mut state = arena_match(seed, roster);
    let mut bots: Vec<_> = (0..seat_count)
        .map(|seat| {
            MissionBot::new(
                policy,
                BrainReset {
                    actor: PlayerId::from_index(seat).unwrap(),
                    episode_seed: seed,
                },
                CombatBreakSettings::default(),
            )
            .with_learned_transfer(use_learned_transfer)
        })
        .collect();
    let mut eval = MissionEvaluator::new(seat_count);
    let mut surveys = LiveObjectivePlanner::new(seat_count, OBSERVATION_WORK);
    let mut flag_surveys = FlagSurveyPlanner::new(seat_count);
    let mut flag_shadow = FlagValueShadow::new(seat_count);
    let mut learned = use_learned_transfer
        .then(|| LearnedTransferHost::new(seat_count).expect("retained learned transfer stack"));

    let mut targets_selected = vec![false; seat_count];
    let mut saw_rival = vec![false; seat_count];
    let mut launched = vec![false; seat_count];
    let started = Instant::now();
    let mut executed_ticks = 0usize;

    for _ in 0..ticks {
        let mut actions: Vec<Action> = Vec::new();
        for seat in 0..seat_count {
            let mut o = state.mission_observation_with_cadence(
                seat,
                bots[seat].sensor_request(),
                LandingSurveyCadence::FourHz,
            );
            let intent = bots[seat].intent_with_evaluation(&o, &eval);
            let telemetry = bots[seat].telemetry();
            let actor = PlayerId::from_index(seat).unwrap();

            if let Some(rival) = telemetry.rival {
                assert_ne!(rival, actor);
                assert!(
                    !is_ally(&o, actor, rival),
                    "seat {seat} chose teammate {rival:?} as rival"
                );
                saw_rival[seat] = true;
            }
            if let Some(target_planet) = telemetry.target {
                targets_selected[seat] = true;
                if let Some(owner) = o.planets[target_planet]
                    .claim
                    .as_ref()
                    .and_then(|c| c.owner)
                {
                    assert!(
                        !is_ally(&o, actor, owner),
                        "seat {seat} targeted teammate {owner:?}'s planet {target_planet}"
                    );
                }
            }
            if o.local.combat.recovery.flight.pilot.landing.supported_feet == 0 {
                launched[seat] = true;
            }

            if let Some(host) = &mut learned {
                actions.extend(host.actions(seat, &mut state, bots[seat].flight_leg(), intent));
            } else {
                actions.extend(intent.encode(actor));
            }

            let alt = eval.alternative_request(&o, bots[seat].telemetry());
            surveys.observe_destination_cover(&state, seat, &mut o, alt);
            eval.observe(&o, bots[seat].telemetry());
            let flag = eval.flag_request(&o, bots[seat].telemetry());
            flag_surveys.observe(&state, seat, &o, flag);
            flag_shadow.observe(&o, &eval, flag, &flag_surveys.samples());
        }

        let allocation = surveys.advance_with_state(&state).unwrap();
        let evaluated = eval.advance(
            state.tick(),
            Work {
                graph: OBSERVATION_WORK.graph - allocation.charged.graph,
                physics_queries: OBSERVATION_WORK.physics_queries
                    - allocation.charged.physics_queries,
            },
        );
        assert!(evaluated.graph <= DEFAULT_WORK.graph);
        let busy: Vec<_> = allocation
            .jobs
            .iter()
            .filter(|j| j.charged.physics_queries > 0)
            .map(|j| j.request.actor as usize)
            .collect();
        let remaining = Work {
            graph: OBSERVATION_WORK.graph - allocation.charged.graph - evaluated.graph,
            physics_queries: OBSERVATION_WORK.physics_queries - allocation.charged.physics_queries,
        };
        let surveyed = flag_surveys.advance(&state, remaining, &busy).unwrap();
        flag_shadow.advance(
            state.tick(),
            Work {
                graph: remaining.graph.saturating_sub(surveyed.charged.graph),
                physics_queries: 0,
            },
        );

        SurfaceSortieScenario::step(&mut state, &actions, DT);
        executed_ticks += 1;
        if state.match_outcome().is_some() {
            break;
        }
    }

    let per_tick_us = started.elapsed().as_micros() as f64 / executed_ticks.max(1) as f64;
    let total_sorties: u32 = bots.iter().map(|b| b.telemetry().completed_sorties).sum();
    eprintln!(
        "multi-seat match seed={seed} seats={seat_count} learned={use_learned_transfer} ticks={executed_ticks} avg={per_tick_us:.0}us/tick evals={} sorties={total_sorties} outcome={:?}",
        eval.completed_total,
        state.match_outcome()
    );

    assert!(
        targets_selected.iter().all(|&v| v),
        "all {seat_count} seats should select destinations: {targets_selected:?}"
    );
    assert!(
        saw_rival.iter().all(|&v| v),
        "all {seat_count} seats should track an opposing rival: {saw_rival:?}"
    );
    assert!(
        launched.iter().all(|&v| v),
        "all {seat_count} seats should launch off their starting planets: {launched:?}"
    );
    if ticks >= 2000 && state.match_outcome().is_none() {
        let total_owned: usize = state
            .match_observation()
            .map(|m| {
                m.roster.as_ref().map_or(m.owned_planets.iter().sum(), |r| {
                    r.seat_planets.iter().sum()
                })
            })
            .unwrap_or(0);
        assert!(
            total_owned > 0 || total_sorties > 0,
            "40s multi-seat bot match should capture planets (owned={total_owned}, sorties={total_sorties})"
        );
    }
    if let Some(host) = &learned {
        let total_flown: u64 = (0..seat_count)
            .map(|seat| host.telemetry(seat).flown_ticks)
            .sum();
        assert!(
            total_flown > 0,
            "learned transfer stack should fly multi-seat transfer/climb legs"
        );
    }
    assert!(
        eval.completed_total >= seat_count as u64,
        "shared MissionEvaluator should complete evaluations across seats ({})",
        eval.completed_total
    );
}

#[test]
fn three_seat_ffa_value_planner_bots_play_cleanly() {
    run_multi_seat_bot_match(
        42,
        MatchRoster::free_for_all(3),
        MissionPolicy::ValuePlanner,
        false,
        480,
    );
}

#[test]
fn four_seat_ffa_bots_with_learned_transfer_play_cleanly() {
    run_multi_seat_bot_match(
        43,
        MatchRoster::free_for_all(4),
        MissionPolicy::ValuePlanner,
        true,
        480,
    );
}

#[test]
fn four_seat_two_vs_two_team_bots_respect_sides_and_capture_planets() {
    run_multi_seat_bot_match(
        44,
        MatchRoster::two_vs_two(),
        MissionPolicy::ValuePlanner,
        false,
        2400,
    );
}

#[test]
fn three_seat_uneven_one_vs_two_legacy_bots_play_cleanly() {
    run_multi_seat_bot_match(
        45,
        MatchRoster::teams(&[SideId::SIDE_1, SideId::SIDE_2, SideId::SIDE_2]),
        MissionPolicy::Legacy,
        false,
        360,
    );
}

#[derive(Debug, Default)]
struct PlanetaryMatchSummary {
    doctrines: Vec<scenario_spacewars::surface_sortie::PlanetaryDoctrine>,
    seats_launched: Vec<Option<u32>>,
    seat_final_stage: Vec<Option<String>>,
    homeworlds_claimed: Vec<Option<u32>>,
    premature_halts: Vec<(usize, u32, String)>,
    pads_crippled_by_enemy: u32,
    canopies_forged: Vec<bool>,
    turrets_armed: Vec<bool>,
    flak_shots: u32,
    raids_started: u32,
    raid_cannon_shots: u32,
    repairs_started: u32,
    colonize_started: u32,
    colonize_completed: u32,
    colonize_end_reasons: Vec<(String, u32)>,
    forward_outposts_anchored: usize,
    forward_strongholds: usize,
    total_sorties: u32,
    evergreens_planted: usize,
    evergreens_alive: usize,
    evergreens_rooted: usize,
    evergreens_breaks: usize,
    evergreens_offcuts: usize,
    bases_built: usize,
    bases_searching: usize,
    terrain_issues: usize,
    max_speed: f32,
    executed_ticks: u32,
}

fn run_planetary_multi_seat_bot_match_inner(
    seed: u64,
    roster: MatchRoster,
    max_ticks: u32,
    with_water_and_plants: bool,
    panic_on_halt: bool,
) -> PlanetaryMatchSummary {
    use crate::mission_pilot::MissionGoal;
    use scenario_spacewars::surface_sortie::{ForwardOutpostBuilder, FoundryStage, PilotLocation};

    let seat_count = roster.seat_count();
    let mut state = if roster.is_standard_two_seat() {
        SurfaceSortieScenario::init_material_match(seed)
    } else {
        SurfaceSortieScenario::init_material_match_roster(seed, roster)
    };
    state.set_match_time_limit(None);
    state.enable_seeded_atmospheres(seed);
    state.enable_seeded_wind(seed);
    state.enable_seeded_storms(seed);
    if with_water_and_plants {
        state.enable_seeded_planet_water(seed);
        state.enable_water_cycle(Default::default());
    }
    assert!(
        state.enable_planetary_start(),
        "seed {seed} ({seat_count} seats) must initialize Planetary Start cleanly"
    );
    let mut evergreens_planted = 0usize;
    if with_water_and_plants {
        state.enable_lake_wildlife();
        state.enable_match_plants_with_climate(Default::default());
        evergreens_planted = state.enable_planetary_evergreens(seed);
    }

    let doctrines: Vec<_> = (0..seat_count)
        .map(|seat| {
            scenario_spacewars::surface_sortie::PlanetaryDoctrine::for_multi_seat(
                seed, seat, seat_count,
            )
        })
        .collect();
    let mut launchers: Vec<_> = (0..seat_count)
        .map(|seat| state.foundry_controller_for_with_doctrine(seat, doctrines[seat]))
        .collect();
    let mut builders: Vec<Option<ForwardOutpostBuilder>> = vec![None; seat_count];
    let mut bots: Vec<_> = (0..seat_count)
        .map(|seat| {
            MissionBot::new(
                MissionPolicy::ValuePlanner,
                BrainReset {
                    actor: PlayerId::from_index(seat).unwrap(),
                    episode_seed: seed,
                },
                CombatBreakSettings::default(),
            )
            .with_planetary_doctrine(doctrines[seat])
        })
        .collect();
    let mut eval = MissionEvaluator::new(seat_count);
    let mut surveys = LiveObjectivePlanner::new(seat_count, OBSERVATION_WORK);
    let mut flag_surveys = FlagSurveyPlanner::new(seat_count);
    let mut flag_shadow = FlagValueShadow::new(seat_count);

    let mut summary = PlanetaryMatchSummary {
        doctrines,
        seats_launched: vec![None; seat_count],
        seat_final_stage: vec![None; seat_count],
        homeworlds_claimed: vec![None; seat_count],
        canopies_forged: vec![false; seat_count],
        turrets_armed: vec![false; seat_count],
        evergreens_planted,
        ..Default::default()
    };
    let mut seat_flak_max = vec![0u32; seat_count];
    let started = Instant::now();

    for tick in 0..max_ticks {
        let mut actions: Vec<Action> = Vec::new();
        for seat in 0..seat_count {
            let actor = PlayerId::from_index(seat).unwrap();
            if state
                .observation(seat)
                .pilot_vitals
                .is_some_and(|v| !v.alive())
            {
                let any_rival_launched = summary
                    .seats_launched
                    .iter()
                    .enumerate()
                    .any(|(other, t)| other != seat && t.is_some());
                if launchers[seat].is_some() && any_rival_launched {
                    summary.pads_crippled_by_enemy += 1;
                }
                launchers[seat] = None;
                builders[seat] = None;
                continue;
            }
            if let Some(mut launcher) = launchers[seat] {
                if state
                    .heavy_launch(seat)
                    .is_none_or(|obs| obs.boarded || obs.launch_phase_complete())
                {
                    launchers[seat] = None;
                    summary.seats_launched[seat].get_or_insert(tick);
                } else {
                    let prev_stage = launcher.stage();
                    if let Some(a) = state.foundry_actions(&mut launcher) {
                        actions.extend(a);
                    }
                    if launcher.stage() == FoundryStage::Stopped {
                        let obs = state.heavy_launch(seat);
                        let any_rival_launched = summary
                            .seats_launched
                            .iter()
                            .enumerate()
                            .any(|(other, t)| other != seat && t.is_some());
                        if obs.is_some_and(|o| o.launch_phase_complete()) {
                            launchers[seat] = None;
                            summary.seats_launched[seat].get_or_insert(tick);
                        } else if obs.is_some_and(|o| {
                            let cratered_destroyed = o.foundry.is_some_and(|f| !f.anchored)
                                && o.sills.iter().all(|s| s.is_none())
                                && o.height < -2.0;
                            let turret_cratered = o.turret.is_some_and(|t| {
                                o.pad_origin.zip(o.pad_up).is_some_and(|(po, pu)| {
                                    (t.position - po).dot(pu) < -3.0
                                        && (t.health < t.max_health || t.shots_fired > 0)
                                })
                            });
                            cratered_destroyed
                                || ((o.rival_in_orbit || any_rival_launched)
                                    && (o.broken
                                        || o.foundry.is_some_and(|f| !f.anchored)
                                        || o.sills.iter().any(|s| s.is_none())
                                        || o.height < -1.0
                                        || turret_cratered))
                        }) {
                            // Rival orbital bombardment or a direct asteroid
                            // impact genuinely cratered or unbolted this launch
                            // complex before liftoff.
                            launchers[seat] = None;
                            summary.pads_crippled_by_enemy += 1;
                        } else {
                            let suit = state.spaceling_snapshot(seat);
                            let hand = state.hand(seat);
                            let p_winds = state.planet_winds();
                            let detail = format!(
                                "doctrine={:?}, prev_stage={prev_stage:?}, suit={suit:?}, hand={hand:?}, winds={p_winds:?}, obs={obs:?}",
                                launcher.doctrine(),
                            );
                            if panic_on_halt {
                                panic!(
                                    "seed={seed} seat={seat} FoundryLauncher halted prematurely on intact pad at tick={tick}: {detail}"
                                );
                            }
                            summary.premature_halts.push((seat, tick, detail));
                            launchers[seat] = None;
                        }
                    } else {
                        launchers[seat] = Some(launcher);
                        continue;
                    }
                }
            }

            if builders[seat].is_none()
                && bots[seat].telemetry().goal == MissionGoal::Colonize
                && let Some(sortie) = bots[seat].telemetry().colonize
                && state.location(seat) == PilotLocation::OnFoot
            {
                builders[seat] = state.forward_outpost_controller_for(seat, sortie.planet);
            }
            if let Some(mut builder) = builders[seat].take()
                && state.location(seat) == PilotLocation::OnFoot
                && !builder.is_done()
            {
                if let Some(a) = state.forward_outpost_actions(&mut builder) {
                    actions.extend(a);
                }
                if !builder.is_done() {
                    builders[seat] = Some(builder);
                    continue;
                }
            }

            let mut o = state.mission_observation_with_cadence(
                seat,
                bots[seat].sensor_request(),
                LandingSurveyCadence::FourHz,
            );
            let intent = bots[seat].intent_with_evaluation(&o, &eval);
            let telemetry = bots[seat].telemetry();

            // Multi-seat team honesty invariants: teammates never raid or
            // target each other's planets or launch sites.
            if let Some(rival) = telemetry.rival {
                assert_ne!(rival, actor);
                assert!(
                    !is_ally(&o, actor, rival),
                    "seed={seed} seat={seat} chose teammate {rival:?} as rival"
                );
            }
            if let Some(raid) = telemetry.raid {
                assert!(
                    !is_ally(&o, actor, raid.target_owner),
                    "seed={seed} seat={seat} raided teammate {:?}'s launch site!",
                    raid.target_owner
                );
                summary.raid_cannon_shots = summary.raid_cannon_shots.max(raid.cannon_shots);
            }
            if matches!(telemetry.goal, MissionGoal::Launch | MissionGoal::Transfer)
                && let Some(target_planet) = telemetry.target
                && let Some(owner) = o.planets[target_planet]
                    .claim
                    .as_ref()
                    .and_then(|c| c.owner)
            {
                assert!(
                    !is_ally(&o, actor, owner),
                    "seed={seed} seat={seat} targeted teammate {owner:?}'s planet {target_planet}"
                );
            }

            actions.extend(intent.encode(actor));
            let alt = eval.alternative_request(&o, bots[seat].telemetry());
            surveys.observe_destination_cover(&state, seat, &mut o, alt);
            eval.observe(&o, bots[seat].telemetry());
            let flag = eval.flag_request(&o, bots[seat].telemetry());
            flag_surveys.observe(&state, seat, &o, flag);
            flag_shadow.observe(&o, &eval, flag, &flag_surveys.samples());
        }

        let allocation = surveys.advance_with_state(&state).unwrap();
        let evaluated = eval.advance(
            state.tick(),
            Work {
                graph: OBSERVATION_WORK.graph - allocation.charged.graph,
                physics_queries: OBSERVATION_WORK.physics_queries
                    - allocation.charged.physics_queries,
            },
        );
        let busy: Vec<_> = allocation
            .jobs
            .iter()
            .filter(|j| j.charged.physics_queries > 0)
            .map(|j| j.request.actor as usize)
            .collect();
        let remaining = Work {
            graph: OBSERVATION_WORK.graph - allocation.charged.graph - evaluated.graph,
            physics_queries: OBSERVATION_WORK.physics_queries - allocation.charged.physics_queries,
        };
        let surveyed = flag_surveys.advance(&state, remaining, &busy).unwrap();
        flag_shadow.advance(
            state.tick(),
            Work {
                graph: remaining.graph.saturating_sub(surveyed.charged.graph),
                physics_queries: 0,
            },
        );

        SurfaceSortieScenario::step(&mut state, &actions, DT);
        summary.executed_ticks = tick + 1;

        for seat in 0..seat_count {
            if let Some(obs) = state.heavy_launch(seat) {
                if obs.boarded {
                    summary.seats_launched[seat].get_or_insert(tick + 1);
                }
                if summary.homeworlds_claimed[seat].is_none() {
                    let o = state.observation(seat);
                    if o.planet_claims
                        .iter()
                        .any(|c| c.owner == Some(PlayerId::from_index(seat).unwrap()))
                    {
                        summary.homeworlds_claimed[seat] = Some(tick + 1);
                    }
                }
                if obs.canopy.is_some_and(|c| c.anchored) {
                    summary.canopies_forged[seat] = true;
                }
                if let Some(t) = obs.turret {
                    if t.anchored {
                        summary.turrets_armed[seat] = true;
                    }
                    seat_flak_max[seat] = seat_flak_max[seat].max(t.shots_fired);
                }
            }
        }
        if (tick + 1) % 300 == 0 || state.match_outcome().is_some() {
            let audit = state.terrain_diagnostics();
            summary.max_speed = summary.max_speed.max(audit.max_speed);
            if !audit.issues.is_empty() {
                summary.terrain_issues += audit.issues.len();
                if panic_on_halt {
                    assert!(
                        audit.issues.is_empty(),
                        "seed={seed} tick={} terrain audit failed: {audit:?}",
                        tick + 1
                    );
                }
            }
            if panic_on_halt {
                assert!(
                    audit.max_speed < 600.0,
                    "seed={seed} tick={} unstable physics velocity: {audit:?}",
                    tick + 1
                );
            }
        }
        if state.match_outcome().is_some() {
            break;
        }
    }

    for seat in 0..seat_count {
        summary.seat_final_stage[seat] = launchers[seat].map(|l| format!("{:?}", l.stage()));
    }
    let trees = state.evergreen_trees();
    summary.evergreens_alive = trees.iter().filter(|t| t.alive).count();
    summary.evergreens_rooted = trees.iter().filter(|t| t.rooted).count();
    summary.evergreens_breaks = trees.iter().map(|t| t.breaks).sum();
    summary.evergreens_offcuts = state.evergreen_offcuts().len();
    for p in 0..state.observation(0).planet_claims.len() {
        if state.base(p).is_some() {
            summary.bases_built += 1;
        } else if state.base_search(p).is_some() {
            summary.bases_searching += 1;
        }
    }

    summary.flak_shots = seat_flak_max.iter().sum();
    let mut col_reasons: std::collections::BTreeMap<String, u32> = Default::default();
    for bot in &bots {
        let t = bot.telemetry();
        summary.total_sorties += t.completed_sorties;
        for e in &t.events {
            match e.kind {
                "raid_started" => summary.raids_started += 1,
                "repair_started" => summary.repairs_started += 1,
                "colonize_started" => summary.colonize_started += 1,
                "colonize_completed" => summary.colonize_completed += 1,
                "colonize_ended" => {
                    let key = e.reason.unwrap_or("none").to_string();
                    *col_reasons.entry(key).or_default() += 1;
                }
                _ => {}
            }
        }
    }
    summary.colonize_end_reasons = col_reasons.into_iter().collect();
    for out in state.forward_outpost_observations() {
        if out.foundry.anchored {
            summary.forward_outposts_anchored += 1;
        }
        if out.stronghold {
            summary.forward_strongholds += 1;
        }
    }
    let elapsed_s = started.elapsed().as_secs_f64();
    eprintln!(
        "PLANETARY MATCH seed={seed} seats={seat_count} ticks={} ({elapsed_s:.1}s wall) outcome={:?} summary={summary:?}",
        summary.executed_ticks,
        state.match_outcome()
    );
    summary
}

fn run_planetary_multi_seat_bot_match(
    seed: u64,
    roster: MatchRoster,
    max_ticks: u32,
    with_water_and_plants: bool,
) -> PlanetaryMatchSummary {
    run_planetary_multi_seat_bot_match_inner(seed, roster, max_ticks, with_water_and_plants, true)
}

#[test]
fn four_seat_five_planet_ffa_planetary_start_bots_launch_raid_and_battle_cleanly() {
    use scenario_spacewars::surface_sortie::PlanetaryDoctrine;
    let ffa = run_planetary_multi_seat_bot_match(42, MatchRoster::free_for_all(4), 36_000, true);
    assert!(
        ffa.doctrines.contains(&PlanetaryDoctrine::Rusher)
            && ffa.doctrines.contains(&PlanetaryDoctrine::Balanced)
            && ffa.doctrines.contains(&PlanetaryDoctrine::Fortifier),
        "4-seat FFA should mix all three Planetary Start doctrines: {ffa:?}"
    );
    assert!(
        ffa.turrets_armed.iter().any(|&armed| armed),
        "at least one Fortifier/defending seat in 4-seat FFA must arm its homeworld anti-air turret: {ffa:?}"
    );
    let launched = ffa.seats_launched.iter().filter(|l| l.is_some()).count();
    assert!(
        launched >= 2 && launched + ffa.pads_crippled_by_enemy as usize >= 3,
        "4-seat 5-planet FFA Planetary Start must launch multiple bots into space while remaining sites fight or get crippled under orbital raids: {ffa:?}"
    );
    assert!(
        ffa.raids_started > 0 && ffa.raid_cannon_shots > 0,
        "launched orbital bots in 4-seat FFA must actively raid pre-launch rival sites with live weapons: {ffa:?}"
    );
    assert!(
        ffa.total_sorties > 0 || ffa.repairs_started > 0 || ffa.pads_crippled_by_enemy >= 2,
        "launched orbital bots in 4-seat FFA must actively capture planets, field-repair, or cripple multiple rival pads: {ffa:?}"
    );
    assert!(
        ffa.evergreens_planted > 0
            && ffa.evergreens_rooted == ffa.evergreens_alive
            && ffa.evergreens_alive + 1 >= ffa.evergreens_planted,
        "living planetary evergreen forests must stay rooted and healthy across full-ecosystem FFA play (allowing orbital bombardment casualties): {ffa:?}"
    );
}

#[test]
fn four_seat_five_planet_two_vs_two_planetary_start_bots_launch_and_cooperate_cleanly() {
    use scenario_spacewars::surface_sortie::PlanetaryDoctrine;
    let team = run_planetary_multi_seat_bot_match(7, MatchRoster::two_vs_two(), 42_000, true);
    assert!(
        team.doctrines.contains(&PlanetaryDoctrine::Rusher)
            && team.doctrines.contains(&PlanetaryDoctrine::Balanced)
            && team.doctrines.contains(&PlanetaryDoctrine::Fortifier),
        "4-seat 2v2 should mix all three Planetary Start doctrines: {team:?}"
    );
    assert!(
        team.turrets_armed.iter().any(|&armed| armed),
        "at least one Fortifier/defending seat in 4-seat 2v2 must arm its homeworld anti-air turret: {team:?}"
    );
    let launched = team.seats_launched.iter().filter(|l| l.is_some()).count();
    let team_a_launched = team.seats_launched[0].is_some() || team.seats_launched[1].is_some();
    let team_b_launched = team.seats_launched[2].is_some() || team.seats_launched[3].is_some();
    assert!(
        launched >= 2 && team_a_launched && team_b_launched,
        "4-seat 5-planet 2v2 Planetary Start must launch both teams into space cleanly: {team:?}"
    );
    assert!(
        team.raids_started > 0 && team.raid_cannon_shots > 0 && team.flak_shots > 0,
        "launched 2v2 orbital bots must raid rival launch sites with live weapons and draw real Fortifier flak without raiding teammates: {team:?}"
    );
    assert!(
        team.total_sorties > 0 || team.repairs_started > 0 || team.pads_crippled_by_enemy > 0,
        "launched 2v2 orbital bots must capture planets, field-repair under flak, or cripple rival pads without targeting teammates: {team:?}"
    );
    assert!(
        team.evergreens_planted > 0
            && team.evergreens_rooted == team.evergreens_planted
            && team.evergreens_alive == team.evergreens_planted,
        "living planetary evergreen forests must stay rooted and alive across full-ecosystem 2v2 play: {team:?}"
    );
}
