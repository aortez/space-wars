//! Qualification tests for four seats and sides in Spacewars (#885).

use super::*;
use crate::{
    Allegiance, MAX_SPACEWARS_SEATS, PlayerId, SideId, SpacewarsAction,
    surface_sortie::{
        combat::SurfaceWeaponAction,
        flight::{SurfaceFlightAction, SurfaceWingAction},
        garrison::GarrisonStatus,
        impact::{ImpactKind, SurfaceImpactAction},
        match_rules::{MatchEndReason, MatchOutcome, MatchRoster, default_match_time_limit},
        material::SurfaceMiningAction,
        mission::ArenaLayout,
        outpost::{CaptureStatus, OutpostId, RepairStatus, SurfaceOutpost},
        tank_control::SurfaceTankAction,
    },
    tanks::ShotBody,
};
use engine_rapier::world::RayCastOptions;

const DT: Duration = Duration::from_nanos(16_666_667);

fn step(state: &mut SurfaceSortieState, actions: &[Action]) {
    SurfaceSortieScenario::step(state, actions, DT);
}

fn kill_seat(state: &mut SurfaceSortieState, seat: usize) {
    let vitals = state.pilots[seat].vitals.as_mut().unwrap();
    vitals.health = 0.0;
    vitals.death_tick = Some(state.world.tick);
}

fn park_and_disembark_near(
    state: &mut SurfaceSortieState,
    seat: usize,
    planet_index: usize,
    angle_offset: f32,
) {
    let planet = state.world.planets[planet_index];
    let up = Vec2::Y.rotate_radians(angle_offset);
    let reach = planet.radius + 25.0;
    let from = planet.position + up * reach;
    let hit = state
        .world
        .physics
        .world
        .cast_ray(
            from,
            -up,
            RayCastOptions {
                max_distance: reach,
                collision_groups: physics::material_ground_groups(),
                ..Default::default()
            },
        )
        .expect("ground under seat");
    let spec = SurfaceSortieState::spec();
    let stand = hit.point + up * (spec.half_height() + 0.05);
    let ship_pos = hit.point + up * 35.0;
    let ship = &mut state.world.ships[seat];
    ship.position = ship_pos - SHIP_PIVOT;
    ship.velocity = Vec2::ZERO;
    ship.omega = 0.0;
    ship.rotation_radians = rotation_for_direction(up);
    ship.direction = up;
    state.pilots[seat].planet = planet_index;
    external(state, seat, stand);
}

#[test]
fn compact_action_codecs_round_trip_for_all_four_seats_without_changing_two_seat_bytes() {
    for seat in 0..MAX_SPACEWARS_SEATS {
        let player = PlayerId::from_index(seat).unwrap();
        assert_eq!(player.index(), seat);

        let sortie = SurfaceSortieAction {
            horizontal: -0.5,
            primary_held: true,
            interact_held: false,
            brake_held: true,
            claim_held: true,
        };
        let encoded = sortie.encode(player);
        assert_eq!(
            SurfaceSortieAction::decode(&encoded),
            Some((player, sortie))
        );

        let flight = SurfaceFlightAction {
            thrust: 0.75,
            brake: 0.25,
        };
        assert_eq!(
            SurfaceFlightAction::decode(&flight.encode(player)),
            Some((player, flight))
        );

        let wing = SurfaceWingAction { closed: true };
        assert_eq!(
            SurfaceWingAction::decode(&wing.encode(player)),
            Some((player, wing))
        );

        let weapon = SurfaceWeaponAction {
            laser: true,
            cannon: true,
        };
        assert_eq!(
            SurfaceWeaponAction::decode(&weapon.encode(player)),
            Some((player, weapon))
        );

        let mining = SurfaceMiningAction {
            aim: Vec2::X,
            held: true,
            cycle: false,
        };
        assert_eq!(
            SurfaceMiningAction::decode(&mining.encode(player)),
            Some((seat, mining))
        );

        let impact = SurfaceImpactAction {
            held: true,
            kind: ImpactKind::Heavy,
            oblique: true,
        };
        assert_eq!(
            SurfaceImpactAction::decode(&impact.encode(player)),
            Some((player, impact))
        );

        let tank = SurfaceTankAction {
            drive: 0.5,
            aim: -0.25,
            power: 0.5,
            brake: false,
            fire: true,
            pad_connected: true,
        };
        assert_eq!(
            SurfaceTankAction::decode(&tank.encode(player)),
            Some((player, tank))
        );

        let thrust = SpacewarsAction::SetThrust {
            player: seat,
            amount: 0.5,
        };
        assert_eq!(SpacewarsAction::decode(&thrust.encode()), Some(thrust));
    }

    assert!(PlayerId::from_index(MAX_SPACEWARS_SEATS).is_none());
    assert!(
        SpacewarsAction::decode(
            &SpacewarsAction::SetThrust {
                player: MAX_SPACEWARS_SEATS,
                amount: 0.5,
            }
            .encode()
        )
        .is_none()
    );
}

#[test]
fn two_seat_roster_matches_legacy_two_seat_match_tick_for_tick() {
    let mut legacy = SurfaceSortieScenario::init_material_match(42);
    let mut roster =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::one_vs_one());

    assert_eq!(legacy.world.planets.len(), 3);
    assert_eq!(roster.world.planets.len(), 3);
    assert_eq!(
        SurfaceSortieScenario::observe(&legacy).payload,
        SurfaceSortieScenario::observe(&roster).payload
    );
    let obs = roster.match_observation().unwrap();
    assert!(obs.roster.is_none(), "2-seat observation must stay compact");
    assert_eq!(obs.time_limit_seconds, Some(600.0));
    let mission = roster.mission_observation(0, None);
    assert!(mission.match_context.as_ref().unwrap().seats.is_none());
    assert!(mission.opponents.is_empty());
    assert!(mission.allies.is_empty());
    assert!(mission.local.combat.targets.is_empty());

    for _ in 0..30 {
        let actions = [
            SurfaceSortieAction {
                horizontal: 0.5,
                primary_held: true,
                interact_held: false,
                brake_held: false,
                claim_held: false,
            }
            .encode(PlayerId::PLAYER_1),
            SurfaceSortieAction {
                horizontal: -0.25,
                primary_held: false,
                interact_held: false,
                brake_held: true,
                claim_held: false,
            }
            .encode(PlayerId::PLAYER_2),
        ];
        step(&mut legacy, &actions);
        step(&mut roster, &actions);
    }
    assert_eq!(
        SurfaceSortieScenario::observe(&legacy).payload,
        SurfaceSortieScenario::observe(&roster).payload
    );
}

#[test]
fn three_and_four_seat_arenas_place_every_seat_on_a_distinct_planet_with_shorter_clocks() {
    let mut three =
        SurfaceSortieScenario::init_material_match_roster(17, MatchRoster::free_for_all(3));
    assert_eq!(three.player_count(), 3);
    assert_eq!(three.world.planets.len(), ArenaLayout::FOUR_SEAT.planets);
    assert_eq!(three.match_clock_label().as_deref(), Some("Time 06:00"));
    assert_eq!(
        three.match_observation().unwrap().time_limit_seconds,
        Some(default_match_time_limit(3).as_secs_f64())
    );
    assert_eq!(
        three.pilots.iter().map(|p| p.planet).collect::<Vec<_>>(),
        vec![0, 4, 2]
    );
    assert_eq!(three.garrison().unwrap().planet, Some(1));
    step(&mut three, &[]);
    step(&mut three, &[]);
    assert!(matches!(
        three.garrison().unwrap().status,
        GarrisonStatus::Admitted { .. }
    ));

    let mut four = SurfaceSortieScenario::init_material_match_roster(17, MatchRoster::two_vs_two());
    assert_eq!(four.player_count(), 4);
    assert_eq!(four.world.planets.len(), ArenaLayout::FOUR_SEAT.planets);
    assert_eq!(four.match_clock_label().as_deref(), Some("Time 05:00"));
    assert_eq!(
        four.match_observation().unwrap().time_limit_seconds,
        Some(default_match_time_limit(4).as_secs_f64())
    );
    assert_eq!(
        four.pilots.iter().map(|p| p.planet).collect::<Vec<_>>(),
        vec![0, 4, 1, 3]
    );
    // Planet 2 (the middle orbit) starts unowned and hosts the garrison.
    assert_eq!(four.garrison().unwrap().planet, Some(2));
    step(&mut four, &[]);
    step(&mut four, &[]);
    assert!(matches!(
        four.garrison().unwrap().status,
        GarrisonStatus::Admitted { .. }
    ));
}

#[test]
fn team_match_continues_after_first_death_and_awards_side_winner() {
    let mut state =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::two_vs_two());
    step(&mut state, &[]);

    // Eliminate Seat 0 (Side 1). Seat 1 (Side 1) and Side 2 (Seats 2, 3) are still alive.
    kill_seat(&mut state, 0);
    step(&mut state, &[]);
    assert_eq!(state.match_outcome(), None);
    assert!(state.world.players[0].eliminated);
    assert!(!state.world.players[1].eliminated);
    assert!(!state.world.players[2].eliminated);
    assert!(!state.world.players[3].eliminated);

    // Eliminated Seat 0 must stay inert even when given live inputs.
    step(
        &mut state,
        &[
            SurfaceSortieAction {
                horizontal: 1.0,
                primary_held: true,
                interact_held: false,
                brake_held: false,
                claim_held: false,
            }
            .encode(PlayerId::PLAYER_1),
            SurfaceWeaponAction {
                laser: true,
                cannon: true,
            }
            .encode(PlayerId::PLAYER_1),
        ],
    );
    assert_eq!(state.world.ships[0].thrust, 0.0);
    assert!(!state.world.ships[0].laser_firing);
    assert!(!state.world.ships[0].cannon_firing);

    // Eliminate Seat 2 (Side 2). Seat 3 (Side 2) still keeps Side 2 alive.
    kill_seat(&mut state, 2);
    step(&mut state, &[]);
    assert_eq!(state.match_outcome(), None);
    assert!(state.world.players[2].eliminated);

    // Eliminate Seat 3 (Side 2). Only Side 1 has a living pilot -> Side 1 wins.
    kill_seat(&mut state, 3);
    step(&mut state, &[]);
    assert_eq!(
        state.match_outcome(),
        Some(MatchOutcome::SideWinner(SideId::SIDE_1))
    );
    let obs = state.match_observation().unwrap();
    assert_eq!(obs.reason, Some(MatchEndReason::PilotDeath));
    assert!(
        state
            .match_result_message()
            .unwrap()
            .contains("Side 1 wins")
    );
    assert!(obs.outcome.unwrap().includes_seat(0, state.sides()));
    assert!(obs.outcome.unwrap().includes_seat(1, state.sides()));
    assert!(!obs.outcome.unwrap().includes_seat(2, state.sides()));
}

#[test]
fn team_time_limit_sums_side_planets_and_draws_on_ties() {
    // Side 1 (seats 0, 1) holds 1 + 1 = 2 planets (even after seat 0 dies);
    // Side 2 (seats 2, 3) holds 1 + 0 = 1 planet.
    let mut win_state =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::two_vs_two());
    win_state.set_match_time_limit(Some(DT * 2));
    win_state.world.planets[0].owner_id = Some(0);
    win_state.world.planets[1].owner_id = Some(1);
    win_state.world.planets[2].owner_id = Some(2);
    kill_seat(&mut win_state, 0);
    step(&mut win_state, &[]);
    assert_eq!(win_state.match_outcome(), None);
    step(&mut win_state, &[]);
    assert_eq!(
        win_state.match_outcome(),
        Some(MatchOutcome::SideWinner(SideId::SIDE_1))
    );
    let obs = win_state.match_observation().unwrap();
    assert_eq!(obs.reason, Some(MatchEndReason::TimeLimit));
    let standings = obs.side_standings();
    assert_eq!(standings[0].owned_planets, 2);
    assert_eq!(standings[0].alive_pilots, 1);
    assert_eq!(standings[1].owned_planets, 1);
    assert_eq!(standings[1].alive_pilots, 2);

    // Equal side planet totals (1 + 1 vs 2 + 0) -> Draw.
    let mut draw_state =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::two_vs_two());
    draw_state.set_match_time_limit(Some(DT));
    draw_state.world.planets[0].owner_id = Some(0);
    draw_state.world.planets[1].owner_id = Some(1);
    draw_state.world.planets[2].owner_id = Some(2);
    draw_state.world.planets[3].owner_id = Some(2);
    step(&mut draw_state, &[]);
    assert_eq!(draw_state.match_outcome(), Some(MatchOutcome::Draw));
    assert_eq!(
        draw_state.match_observation().unwrap().reason,
        Some(MatchEndReason::TimeLimit)
    );
}

#[test]
fn free_for_all_elimination_time_limit_excludes_eliminated_sides_and_handles_ties() {
    // 4-seat FFA elimination continuation down to last living player.
    let mut ffa =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::free_for_all(4));
    kill_seat(&mut ffa, 3);
    step(&mut ffa, &[]);
    assert_eq!(ffa.match_outcome(), None);
    kill_seat(&mut ffa, 1);
    step(&mut ffa, &[]);
    assert_eq!(ffa.match_outcome(), None);
    kill_seat(&mut ffa, 0);
    step(&mut ffa, &[]);
    assert_eq!(
        ffa.match_outcome(),
        Some(MatchOutcome::Winner(PlayerId::PLAYER_3))
    );
    assert_eq!(
        ffa.match_observation().unwrap().reason,
        Some(MatchEndReason::PilotDeath)
    );

    // Eliminated P3 owns 2 planets, living P1 owns 1, living P2 owns 0 -> P1 wins at timeout.
    let mut timeout =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::free_for_all(3));
    timeout.set_match_time_limit(Some(DT * 2));
    timeout.world.planets[0].owner_id = Some(0);
    timeout.world.planets[1].owner_id = Some(2);
    timeout.world.planets[2].owner_id = Some(2);
    kill_seat(&mut timeout, 2);
    step(&mut timeout, &[]);
    assert_eq!(timeout.match_outcome(), None);
    step(&mut timeout, &[]);
    assert_eq!(
        timeout.match_outcome(),
        Some(MatchOutcome::Winner(PlayerId::PLAYER_1))
    );
    assert_eq!(
        timeout.match_observation().unwrap().reason,
        Some(MatchEndReason::TimeLimit)
    );

    // Tie among living leaders (P1=2, P2=2, P3=1) -> Draw.
    let mut tie =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::free_for_all(3));
    tie.set_match_time_limit(Some(DT));
    tie.world.planets[0].owner_id = Some(0);
    tie.world.planets[1].owner_id = Some(0);
    tie.world.planets[2].owner_id = Some(1);
    tie.world.planets[3].owner_id = Some(1);
    tie.world.planets[4].owner_id = Some(2);
    step(&mut tie, &[]);
    assert_eq!(tie.match_outcome(), Some(MatchOutcome::Draw));

    // Simultaneous deaths across all seats -> Draw / all pilots lost.
    let mut mutual =
        SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::free_for_all(3));
    kill_seat(&mut mutual, 0);
    kill_seat(&mut mutual, 1);
    kill_seat(&mut mutual, 2);
    step(&mut mutual, &[]);
    assert_eq!(mutual.match_outcome(), Some(MatchOutcome::Draw));
    assert_eq!(
        mutual.match_observation().unwrap().reason,
        Some(MatchEndReason::SimultaneousDeaths)
    );
    assert_eq!(
        mutual.match_result_message().as_deref(),
        Some("Draw / all pilots lost")
    );
}

#[test]
fn uneven_sides_support_solo_versus_team_outcomes() {
    let roster = MatchRoster::teams(&[SideId::SIDE_1, SideId::SIDE_2, SideId::SIDE_2]);

    // Solo player defeats both opponents -> Winner(Player1).
    let mut solo_wins = SurfaceSortieScenario::init_material_match_roster(42, roster.clone());
    kill_seat(&mut solo_wins, 1);
    step(&mut solo_wins, &[]);
    assert_eq!(solo_wins.match_outcome(), None);
    kill_seat(&mut solo_wins, 2);
    step(&mut solo_wins, &[]);
    assert_eq!(
        solo_wins.match_outcome(),
        Some(MatchOutcome::Winner(PlayerId::PLAYER_1))
    );

    // Solo player dies -> multi-seat Side 2 wins with SideWinner(SIDE_2).
    let mut team_wins = SurfaceSortieScenario::init_material_match_roster(42, roster);
    kill_seat(&mut team_wins, 0);
    step(&mut team_wins, &[]);
    assert_eq!(
        team_wins.match_outcome(),
        Some(MatchOutcome::SideWinner(SideId::SIDE_2))
    );
}

#[test]
fn shared_holdings_let_teammates_repair_at_outposts_and_block_friendly_capture() {
    let sides = [
        SideId::SIDE_1,
        SideId::SIDE_1,
        SideId::SIDE_2,
        SideId::SIDE_2,
    ];
    let mut outpost = SurfaceOutpost::new(OutpostId(1), 0, 0.0);

    // Two teammates standing together capture without contesting each other.
    outpost.update_capture_with_sides(
        &[
            (PlayerId::PLAYER_1, CaptureStatus::Capturing),
            (PlayerId::PLAYER_2, CaptureStatus::Capturing),
            (PlayerId::PLAYER_3, CaptureStatus::TooFar),
            (PlayerId::PLAYER_4, CaptureStatus::TooFar),
        ],
        &sides,
        Duration::from_secs(3),
    );
    assert_eq!(outpost.owner, Some(PlayerId::PLAYER_1));
    let planet = PlanetState {
        position: Vec2::ZERO,
        radius: 60.0,
        mass: 1.0,
        color: Color::WHITE,
        owner_id: None,
        capturing_player_id: None,
        previous_docked_ship: None,
        dock_contest_time: 0.0,
        taking_ownership_time: 0.0,
        building_new_ship_time: 0.0,
        orbit_radius: 0.0,
        orbit_angle: 0.0,
        orbit_omega: 0.0,
        wrapper_angle: 0.0,
        wrapper_omega: 0.0,
    };
    assert_eq!(
        outpost.observation(&planet, 0).capture_status,
        CaptureStatus::Secured
    );
    assert_eq!(
        outpost.observation(&planet, 1).capture_status,
        CaptureStatus::Secured
    );

    // Teammate standing alone cannot take over the outpost.
    outpost.update_capture_with_sides(
        &[
            (PlayerId::PLAYER_1, CaptureStatus::TooFar),
            (PlayerId::PLAYER_2, CaptureStatus::Capturing),
            (PlayerId::PLAYER_3, CaptureStatus::TooFar),
            (PlayerId::PLAYER_4, CaptureStatus::TooFar),
        ],
        &sides,
        Duration::from_secs(10),
    );
    assert_eq!(outpost.owner, Some(PlayerId::PLAYER_1));
    assert_eq!(
        outpost.observation(&planet, 1).capture_status,
        CaptureStatus::Secured
    );

    // Teammate + enemy standing together contest the outpost.
    outpost.update_capture_with_sides(
        &[
            (PlayerId::PLAYER_1, CaptureStatus::TooFar),
            (PlayerId::PLAYER_2, CaptureStatus::Capturing),
            (PlayerId::PLAYER_3, CaptureStatus::Capturing),
            (PlayerId::PLAYER_4, CaptureStatus::TooFar),
        ],
        &sides,
        Duration::from_secs(10),
    );
    assert_eq!(outpost.owner, Some(PlayerId::PLAYER_1));
    assert_eq!(
        outpost.observation(&planet, 2).capture_status,
        CaptureStatus::Contested
    );

    // Outpost repairs teammate Seat 1's damaged ship, but refuses enemy Seat 2.
    let mut teammate_ship = ShipState::new(1, Vec2::ZERO, Color::GREEN, 100, 1.0 / 60.0);
    teammate_ship.life = 50.0;
    outpost.repair_ship_with_sides(
        &mut teammate_ship,
        true,
        0.0,
        &sides,
        Duration::from_secs(2),
    );
    assert_eq!(
        outpost.observation(&planet, 1).repair_status,
        RepairStatus::Repairing
    );
    assert!(teammate_ship.life > 50.0);

    let mut enemy_ship = ShipState::new(2, Vec2::ZERO, Color::BLUE, 100, 1.0 / 60.0);
    enemy_ship.life = 50.0;
    outpost.repair_ship_with_sides(&mut enemy_ship, true, 0.0, &sides, Duration::from_secs(2));
    assert_eq!(
        outpost.observation(&planet, 2).repair_status,
        RepairStatus::NotFriendly
    );
    assert_eq!(enemy_ship.life, 50.0);
}

#[test]
fn teammates_share_planet_claims_tanks_and_non_hostile_observations() {
    let mut state = SurfaceSortieScenario::init_material_match_roster_without_garrison(
        42,
        ArenaLayout::FOUR_SEAT,
        MatchRoster::two_vs_two(),
    );
    // Keep planets stationary so our standing pilots settle immediately.
    state.world.sun = None;
    for planet in &mut state.world.planets {
        planet.orbit_omega = 0.0;
        planet.wrapper_omega = 0.0;
    }
    state.motion_preset = SurfaceMotionPreset::Stationary;
    step(&mut state, &[]);

    // Put teammates P1 and P2 on planet 0 together. Neither creates surface opposition
    // for the other, and P1 raises Side 1's flag cleanly while P2 sees Secured.
    park_and_disembark_near(&mut state, 0, 0, 0.0);
    park_and_disembark_near(&mut state, 1, 0, 0.06);
    let claim_p1 = [SurfaceSortieAction {
        claim_held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1)];
    for _ in 0..240 {
        step(&mut state, &claim_p1);
    }
    step(
        &mut state,
        &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
    );
    assert_eq!(state.world.planets[0].owner_id, Some(0));
    let p1_claim = state.claim_observation(0, 0).unwrap();
    let p2_claim = state.claim_observation(0, 1).unwrap();
    assert!(p1_claim.opposition.is_empty());
    assert!(p2_claim.opposition.is_empty());
    assert_eq!(p1_claim.status, PlanetClaimStatus::Secured);
    assert_eq!(p2_claim.status, PlanetClaimStatus::Secured);

    // Place a tank belonging to P1 on planet 0: it treats teammate P2 as a friend
    // (not an opponent), targets enemy P3, and exposes friendly station controls to P2.
    let planet = state.world.planets[0];
    let up = Vec2::Y.rotate_radians(0.18);
    let hit = state
        .world
        .physics
        .world
        .cast_ray(
            planet.position + up * (planet.radius + 25.0),
            -up,
            RayCastOptions {
                max_distance: planet.radius + 25.0,
                collision_groups: physics::tank_material_groups(),
                ..Default::default()
            },
        )
        .expect("tank ground");
    let tank = state
        .world
        .place_tank(
            hit.point + up * 6.0,
            -up,
            Allegiance::Player(PlayerId::PLAYER_1),
        )
        .expect("place friendly tank");
    step(&mut state, &[]);

    let opponents = state.world.tank_opponents(tank, 5_000.0);
    assert!(
        !opponents
            .iter()
            .any(|o| matches!(o.body, ShotBody::Ship(1) | ShotBody::Spaceling(1))),
        "friendly tank must not target teammate: {opponents:?}"
    );
    assert!(
        opponents
            .iter()
            .any(|o| matches!(o.body, ShotBody::Ship(2) | ShotBody::Ship(3))),
        "friendly tank must target opposing side: {opponents:?}"
    );
    let friend = state.world.tank_friend_near(
        tank,
        state.world.tank_snapshot(tank).unwrap().mount_position,
        5_000.0,
    );
    assert!(friend.is_some());

    // Mission and combat observations for P1 list P2 as ally and P3/P4 as opponents.
    let mission = state.mission_observation(0, None);
    assert_eq!(mission.allies.len(), 1);
    assert_eq!(mission.allies[0].owner, PlayerId::PLAYER_2);
    assert_eq!(mission.opponents.len(), 2);
    assert!(
        mission
            .opponents
            .iter()
            .all(|o| matches!(o.owner, PlayerId::PLAYER_3 | PlayerId::PLAYER_4))
    );
    assert!(
        mission
            .opponent
            .is_some_and(|o| matches!(o.owner, PlayerId::PLAYER_3 | PlayerId::PLAYER_4))
    );
    assert_eq!(mission.local.combat.targets.len(), 2);
    assert!(
        mission
            .local
            .combat
            .targets
            .iter()
            .all(|t| matches!(t.owner, PlayerId::PLAYER_3 | PlayerId::PLAYER_4))
    );
    let p2_mission = state.mission_observation(1, None);
    let p2_tank = p2_mission
        .tanks
        .iter()
        .find(|t| t.id == tank)
        .expect("tank visible in mission tanks");
    assert!(!p2_tank.hostile);
    assert!(p2_tank.station.is_some());

    let p3_mission = state.mission_observation(2, None);
    let p3_tank = p3_mission
        .tanks
        .iter()
        .find(|t| t.id == tank)
        .expect("tank visible to enemy");
    assert!(p3_tank.hostile);
    assert!(p3_tank.station.is_none());
}

#[test]
fn friendly_fire_from_cannon_and_laser_damages_teammates() {
    // Laser friendly fire: Seat 0 shines laser directly at teammate Seat 1.
    let mut laser_state = SurfaceSortieScenario::init_material_match_roster_without_garrison(
        42,
        ArenaLayout::FOUR_SEAT,
        MatchRoster::two_vs_two(),
    );
    weightless(&mut laser_state);
    let center = laser_state.world.planets[0].position + Vec2::Y * 220.0;
    {
        let shooter = &mut laser_state.world.ships[0];
        shooter.position = center - Vec2::X * 40.0 - SHIP_PIVOT;
        shooter.velocity = Vec2::ZERO;
        shooter.omega = 0.0;
        shooter.direction = Vec2::X;
        shooter.rotation_radians = rotation_for_direction(Vec2::X);
        let teammate = &mut laser_state.world.ships[1];
        teammate.position = center - SHIP_PIVOT;
        teammate.velocity = Vec2::ZERO;
        teammate.omega = 0.0;
    }
    step(&mut laser_state, &[]);
    let initial_life = laser_state.world.ships[1].life;
    for _ in 0..30 {
        step(
            &mut laser_state,
            &[SurfaceWeaponAction {
                laser: true,
                cannon: false,
            }
            .encode(PlayerId::PLAYER_1)],
        );
    }
    assert!(
        laser_state.world.ships[1].life < initial_life,
        "teammate laser must damage ally ship ({} -> {})",
        initial_life,
        laser_state.world.ships[1].life
    );

    // Cannon friendly fire: Seat 0 fires shell directly at teammate Seat 1.
    let mut shell_state = SurfaceSortieScenario::init_material_match_roster_without_garrison(
        42,
        ArenaLayout::FOUR_SEAT,
        MatchRoster::two_vs_two(),
    );
    weightless(&mut shell_state);
    let center = shell_state.world.planets[0].position + Vec2::Y * 220.0;
    {
        let shooter = &mut shell_state.world.ships[0];
        shooter.position = center - Vec2::X * 40.0 - SHIP_PIVOT;
        shooter.velocity = Vec2::ZERO;
        shooter.omega = 0.0;
        shooter.direction = Vec2::X;
        shooter.rotation_radians = rotation_for_direction(Vec2::X);
        let teammate = &mut shell_state.world.ships[1];
        teammate.position = center - SHIP_PIVOT;
        teammate.velocity = Vec2::ZERO;
        teammate.omega = 0.0;
    }
    step(&mut shell_state, &[]);
    let initial_life = shell_state.world.ships[1].life;
    for tick in 0..45 {
        let actions = if tick < 3 {
            vec![
                SurfaceWeaponAction {
                    laser: false,
                    cannon: true,
                }
                .encode(PlayerId::PLAYER_1),
            ]
        } else {
            Vec::new()
        };
        step(&mut shell_state, &actions);
    }
    assert!(
        shell_state.world.ships[1].life < initial_life,
        "teammate cannon shell must damage ally ship ({} -> {})",
        initial_life,
        shell_state.world.ships[1].life
    );
}

#[test]
fn headless_three_and_four_seat_matches_complete_cleanly_across_modes_and_seeds() {
    let rosters = [
        ("3p-ffa", MatchRoster::free_for_all(3)),
        ("4p-ffa", MatchRoster::free_for_all(4)),
        ("2v2", MatchRoster::two_vs_two()),
        (
            "1v2",
            MatchRoster::teams(&[SideId::SIDE_1, SideId::SIDE_2, SideId::SIDE_2]),
        ),
    ];

    for (label, roster) in rosters {
        for seed in [7_u64, 42, 99] {
            let mut state = SurfaceSortieScenario::init_material_match_roster(seed, roster.clone());
            // Run a 3-second round (180 ticks) with live thrust, turns, cannon fire,
            // and garrison admission, then verify clean finish and material integrity.
            state.set_match_time_limit(Some(Duration::from_secs(3)));
            let initial_planets = state.world.planets.len();
            assert_eq!(initial_planets, ArenaLayout::FOUR_SEAT.planets);

            let mut steps = 0;
            while state.match_outcome().is_none() && steps < 240 {
                let mut actions = Vec::new();
                for seat in 0..roster.seat_count() {
                    let player = PlayerId::from_index(seat).unwrap();
                    let active = steps >= 4;
                    let turn = if seat % 2 == 0 { 0.4 } else { -0.4 };
                    actions.push(
                        SurfaceSortieAction {
                            horizontal: if active { turn } else { 0.0 },
                            primary_held: active && (steps / 20 + seat) % 2 == 0,
                            interact_held: false,
                            brake_held: false,
                            claim_held: false,
                        }
                        .encode(player),
                    );
                    if active && steps % 45 == seat * 10 {
                        actions.push(
                            SurfaceWeaponAction {
                                laser: false,
                                cannon: true,
                            }
                            .encode(player),
                        );
                    }
                }
                step(&mut state, &actions);
                steps += 1;
            }

            assert!(
                state.match_outcome().is_some(),
                "{label} seed {seed} did not reach a round outcome"
            );
            assert!(
                matches!(
                    state.garrison().unwrap().status,
                    GarrisonStatus::Admitted { .. }
                ),
                "{label} seed {seed} garrison was not admitted: {:?}",
                state.garrison()
            );
            // Verify finite ship state and intact terrain/material accounting.
            for (seat, ship) in state.world.ships.iter().enumerate() {
                assert!(
                    ship.position.x.is_finite()
                        && ship.position.y.is_finite()
                        && ship.life.is_finite(),
                    "{label} seed {seed} seat {seat} has non-finite ship state"
                );
            }
            for planet in 0..initial_planets {
                assert!(
                    state.world.terrain.planets.contains_key(&planet),
                    "{label} seed {seed} lost terrain for planet {planet}"
                );
            }
            let obs = state.match_observation().unwrap();
            assert_eq!(obs.seat_count(), roster.seat_count());
            assert!(obs.roster.is_some());
            let total_from_sides: usize =
                obs.side_standings().iter().map(|s| s.owned_planets).sum();
            let total_from_seats: usize = (0..roster.seat_count())
                .map(|seat| obs.seat_owned_planets(seat))
                .sum();
            assert_eq!(total_from_sides, total_from_seats);
        }
    }
}

#[test]
fn teammates_can_enter_and_heal_at_allied_operational_base_while_enemies_are_blocked() {
    use crate::surface_sortie::{BasePhase, CareStatus};

    let mut state = SurfaceSortieScenario::init_material_match_roster_without_garrison(
        42,
        ArenaLayout::FOUR_SEAT,
        MatchRoster::two_vs_two(),
    );
    state.enable_base_construction(Duration::from_secs(1));
    state.world.sun = None;
    for planet in &mut state.world.planets {
        planet.orbit_omega = 0.0;
        planet.wrapper_omega = 0.0;
    }
    state.motion_preset = SurfaceMotionPreset::Stationary;
    step(&mut state, &[]);

    // Seat 0 captures planet 0 and waits until its base becomes operational and charged.
    park_and_disembark_near(&mut state, 0, 0, 0.0);
    for _ in 0..500 {
        let claim_held = state.world.planets[0].owner_id != Some(0);
        step(
            &mut state,
            &[SurfaceSortieAction {
                claim_held,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
        );
        if state
            .base_project(0)
            .is_some_and(|p| p.phase == BasePhase::Operational)
        {
            break;
        }
    }
    assert_eq!(
        state.base_project(0).unwrap().phase,
        BasePhase::Operational,
        "Seat 0 base should complete construction"
    );
    for _ in 0..180 {
        step(&mut state, &[]);
    }

    // Place injured teammate Seat 1 inside Seat 0's base and injured enemy Seat 2 on foot nearby.
    let base = state.base(0).unwrap();
    let m = base.motion;
    park_and_disembark_near(&mut state, 1, 0, 0.05);
    park_and_disembark_near(&mut state, 2, 0, -0.08);
    let p2_body = physics::primary_body(pilot_physics_id(PlayerId::PLAYER_2));
    assert!(
        state
            .world
            .physics
            .world
            .set_pose(p2_body, m.position, m.angle, true)
    );
    assert!(
        state
            .world
            .physics
            .world
            .set_velocity(p2_body, Vec2::ZERO, 0.0, true)
    );
    state.pilots[1].vitals.as_mut().unwrap().health = 80.0;
    state.pilots[2].vitals.as_mut().unwrap().health = 80.0;

    for _ in 0..30 {
        step(&mut state, &[]);
    }

    let p2_service = state.claim_observation(0, 1).unwrap().service.unwrap();
    assert!(
        p2_service.can_enter,
        "teammate must be allowed into allied base"
    );
    assert_eq!(p2_service.status, CareStatus::Healing);
    assert!(
        state.pilots[1].vitals.unwrap().health > 80.0,
        "teammate must heal inside allied base"
    );

    let p3_service = state.claim_observation(0, 2).unwrap().service.unwrap();
    assert!(
        !p3_service.can_enter,
        "enemy must not be allowed into opposing base"
    );
    assert_eq!(p3_service.status, CareStatus::OwnerOnly);
    assert_eq!(state.pilots[2].vitals.unwrap().health, 80.0);
}

#[test]
#[ignore = "performance measurement for #885 on workstation, Pi 4, and Pi 5"]
fn measure_step_time_for_two_three_and_four_seats() {
    use std::time::Instant;

    let cases = [
        ("2p-standard-1v1", MatchRoster::one_vs_one()),
        ("3p-fourseat-ffa", MatchRoster::free_for_all(3)),
        ("4p-fourseat-2v2", MatchRoster::two_vs_two()),
        ("4p-fourseat-ffa", MatchRoster::free_for_all(4)),
    ];
    let ticks = 600_usize;

    for (label, roster) in cases {
        let mut samples_us = Vec::with_capacity(ticks * 2);
        let mut guard_us = Vec::with_capacity(ticks * 2);
        let mut physics_us = Vec::with_capacity(ticks * 2);
        for seed in [7_u64, 42] {
            let mut state = SurfaceSortieScenario::init_material_match_roster(seed, roster.clone());
            state.set_match_time_limit(None);
            // Warm up 10 ticks so garrison admission and terrain caches settle.
            for _ in 0..10 {
                step(&mut state, &[]);
            }
            for tick in 0..ticks {
                let mut actions = Vec::with_capacity(roster.seat_count() * 2);
                for seat in 0..roster.seat_count() {
                    let player = PlayerId::from_index(seat).unwrap();
                    actions.push(
                        SurfaceSortieAction {
                            horizontal: if (tick / 30 + seat).is_multiple_of(2) {
                                0.5
                            } else {
                                -0.5
                            },
                            primary_held: (tick / 20 + seat).is_multiple_of(2),
                            interact_held: false,
                            brake_held: false,
                            claim_held: false,
                        }
                        .encode(player),
                    );
                    if tick % 40 == seat * 8 {
                        actions.push(
                            SurfaceWeaponAction {
                                laser: tick % 80 < 20,
                                cannon: true,
                            }
                            .encode(player),
                        );
                    }
                }
                let started = Instant::now();
                step(&mut state, &actions);
                samples_us.push(started.elapsed().as_secs_f64() * 1_000_000.0);
                guard_us.push(state.world.last_step_metrics.guard_time.as_secs_f64() * 1_000_000.0);
                physics_us
                    .push(state.world.last_step_metrics.physics_time.as_secs_f64() * 1_000_000.0);
            }
        }
        samples_us.sort_by(f64::total_cmp);
        physics_us.sort_by(f64::total_cmp);
        guard_us.sort_by(f64::total_cmp);
        let pct = |xs: &[f64], p: f64| xs[((xs.len() - 1) as f64 * p).round() as usize];
        let mean = samples_us.iter().sum::<f64>() / samples_us.len() as f64;
        println!(
            "{label}: n={} mean={mean:.0}us med={:.0}us p95={:.0}us p99={:.0}us max={:.0}us (physics_med={:.0}us guard_p95={:.0}us)",
            samples_us.len(),
            pct(&samples_us, 0.50),
            pct(&samples_us, 0.95),
            pct(&samples_us, 0.99),
            *samples_us.last().unwrap(),
            pct(&physics_us, 0.50),
            pct(&guard_us, 0.95),
        );
    }
}
