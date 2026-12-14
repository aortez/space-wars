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
