use super::*;
use engine_rapier::world::{
    BodyId as PhysicsBodyId, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
};
mod opposition;
mod tanks;

const P1: PlayerId = PlayerId::PLAYER_1;
const P2: PlayerId = PlayerId::PLAYER_2;
const NEUTRAL: SurfaceSortieAction = SurfaceSortieAction {
    horizontal: 0.0,
    primary_held: false,
    interact_held: false,
    brake_held: false,
    claim_held: false,
};
const INTERACT: SurfaceSortieAction = SurfaceSortieAction {
    interact_held: true,
    ..NEUTRAL
};
const CLAIM: SurfaceSortieAction = SurfaceSortieAction {
    claim_held: true,
    ..NEUTRAL
};

fn frame() -> motion::SurfaceFrame {
    motion::SurfaceFrame {
        position: Vec2::new(40.0, -20.0),
        angle: 0.4,
        linear_velocity: Vec2::new(3.0, 2.0),
        angular_velocity: 0.05,
    }
}

fn standing(player: PlayerId, x: f32) -> Claimant {
    Claimant {
        player,
        planet: Some(0),
        status: PlanetClaimStatus::Ready,
        anchor: Some(FlagAnchor {
            surface_revision: 0,
            footing: None,
            position: Vec2::new(x, 10.0),
            normal: Vec2::Y,
        }),
        claim_held: true,
    }
}

#[test]
fn flag_approach_candidates_arrive_with_routes_on_the_original_decision_ticks() {
    use crate::surface_sortie::{
        mission::{LandingSurveyCadence, MissionSensorRequest},
        pilot::LandingSiteQuery,
    };
    for seat in 0..2 {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let p = state.pilot_observation(seat, None);
        let site = p.sites[0];
        let planet = p.planet.index;
        let enemy = PlayerId::from_index(1 - seat).unwrap();
        // Install a flag fixture on measured material, then read the production
        // mission sensors. Claim progression is exercised by the tests below.
        state.world.planets[planet].owner_id = Some(enemy.index());
        state.claims[planet].flag = Some(PlanetFlag {
            player: enemy,
            anchor: FlagAnchor {
                position: site.local_position,
                normal: site.normal.rotate_radians(-p.planet.motion.angle),
                footing: None,
                surface_revision: p.planet.revision,
            },
        });
        let request = MissionSensorRequest {
            vehicle_flight: None,
            destination_cover: None,
            objective_planning: Default::default(),
            site: None,
            last_survey: None,
        };
        let mut full = Vec::new();
        for tick in 1..=60 {
            state.world.tick = tick;
            let before = state.world.physics.world.snapshot_bytes().unwrap();
            let scheduled =
                state.mission_observation_with_cadence(seat, request, LandingSurveyCadence::FourHz);
            let mut every = state.mission_observation(seat, None);
            let p = &scheduled.local.combat.recovery.flight.pilot;
            if (tick + seat as u64 * 15).is_multiple_of(30) {
                full.push(tick);
                assert_eq!(p.site_query, LandingSiteQuery::Survey);
                assert!(
                    !scheduled
                        .local
                        .landing_objective
                        .as_ref()
                        .unwrap()
                        .sites
                        .is_empty()
                );
                assert_eq!(scheduled, every);
            } else {
                assert!(p.site_query.is_deferred());
                assert!(scheduled.local.landing_objective.is_none());
                assert!(every.local.landing_objective.is_none());
                every.local.combat.recovery.flight.pilot.site_query = p.site_query;
                every.local.combat.recovery.flight.pilot.sites.clear();
                every.local.combat.recovery.sites.clear();
                every.local.cover.clear();
                assert_eq!(scheduled, every);
            }
            assert_eq!(before, state.world.physics.world.snapshot_bytes().unwrap());
        }
        assert_eq!(
            full,
            if seat == 0 {
                vec![30, 60]
            } else {
                vec![15, 45]
            }
        );
    }
}

#[test]
fn claim_requires_full_raise_then_nearby_lowering_before_a_fresh_raise() {
    let mut claim = SurfacePlanetClaim::new(0);
    let mut owner = None;
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, 7.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    assert_eq!(owner, None);
    let partial = claim.observation(owner, frame(), 0);
    assert_eq!(partial.phase, PlanetClaimPhase::Raising);
    assert!((partial.flag.unwrap().raised_fraction - 2.0 / 3.0).abs() < 1e-6);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, 7.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(1),
    );
    assert_eq!(owner, Some(0));
    let original = claim.observation(owner, frame(), 0).flag.unwrap();
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 20.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(20),
    );
    assert_eq!(owner, Some(0));
    assert_eq!(
        claim.observation(owner, frame(), 1).status,
        PlanetClaimStatus::ApproachFlag
    );
    assert_eq!(claim.observation(owner, frame(), 1).flag.unwrap(), original);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 8.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(1),
    );
    assert_eq!(owner, Some(0));
    let lowering = claim.observation(owner, frame(), 1);
    assert_eq!(lowering.phase, PlanetClaimPhase::Lowering);
    assert!((lowering.flag.unwrap().raised_fraction - 2.0 / 3.0).abs() < 1e-6);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 8.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    assert_eq!(owner, None);
    let lowered = claim.observation(owner, frame(), 1);
    assert_eq!(lowered.phase, PlanetClaimPhase::Raising);
    assert_eq!(lowered.progress, 0.0);
    assert_eq!(lowered.flag.unwrap().player, P2);
    assert_eq!(lowered.flag.unwrap().raised_fraction, 0.0);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 8.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    assert_eq!(owner, None, "lowering time must not count toward raising");
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 8.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(1),
    );
    assert_eq!(owner, Some(1));
    assert_eq!(claim.captures, 2);
    assert_eq!(claim.neutralizations, 1);
    assert_eq!(
        claim
            .observation(owner, frame(), 1)
            .flag
            .unwrap()
            .raised_fraction,
        1.0
    );
}

#[test]
fn interruptions_reset_only_the_unfinished_stage_and_never_borrow_another_claim() {
    let mut claim = SurfacePlanetClaim::new(0);
    let mut owner = None;
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, 0.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 1.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    let mut airborne = standing(P2, 1.0);
    airborne.planet = None;
    airborne.anchor = None;
    airborne.status = PlanetClaimStatus::NeedSupport;
    claim.update(
        &mut owner,
        frame(),
        &[airborne],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(10),
    );
    assert_eq!(owner, Some(0));
    let reset = claim.observation(owner, frame(), 1);
    assert_eq!(reset.phase, PlanetClaimPhase::Idle);
    assert_eq!(reset.status, PlanetClaimStatus::NeedSupport);
    assert_eq!(reset.flag.unwrap().raised_fraction, 1.0);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 1.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    assert_eq!(owner, None);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 1.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    claim.update(
        &mut owner,
        frame(),
        &[airborne],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(1),
    );
    assert_eq!(
        owner, None,
        "completed neutralization survives an interrupted raise"
    );
    assert!(claim.flag.is_none());
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, -9.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(1),
    );
    assert_eq!(owner, None);
    assert_eq!(claim.observation(owner, frame(), 0).progress, 1.0 / 3.0);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, -9.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(2),
    );
    assert_eq!(owner, Some(0));
    assert_eq!(claim.captures, 2);
}

#[test]
fn distant_defenders_pause_flag_work_independently_of_seat_order_or_balance() {
    let mut a = SurfacePlanetClaim::new(0);
    let mut b = SurfacePlanetClaim::new(0);
    let mut owner_a = None;
    let mut owner_b = None;
    for (claim, owner) in [(&mut a, &mut owner_a), (&mut b, &mut owner_b)] {
        claim.update(
            owner,
            frame(),
            &[standing(P1, 0.0)],
            Default::default(),
            FLAG_STAGE_TIME,
        );
        claim.update(
            owner,
            frame(),
            &[standing(P2, 1.0)],
            Default::default(),
            Duration::from_secs(1),
        );
    }
    let forces = [SurfaceOpposition {
        pilots: 1,
        ..Default::default()
    }; 2];
    let mut defender = standing(P1, 20.0);
    defender.status = PlanetClaimStatus::NeedBalance;
    a.update(
        &mut owner_a,
        frame(),
        &[defender, standing(P2, 1.0)],
        forces,
        Duration::from_secs(20),
    );
    b.update(
        &mut owner_b,
        frame(),
        &[standing(P2, 1.0), defender],
        forces,
        Duration::from_secs(20),
    );
    for player in 0..2 {
        assert_eq!(
            a.observation(owner_a, frame(), player),
            b.observation(owner_b, frame(), player)
        );
    }
    assert_eq!(owner_a, Some(0));
    assert_eq!(a.statuses[1], PlanetClaimStatus::OpposingSurfaceForces);
    assert_eq!(a.observation(owner_a, frame(), 1).progress, 1.0 / 3.0);
    // Only clearing the actual opposition permits the same valid attempt to resume.
    a.update(
        &mut owner_a,
        frame(),
        &[standing(P2, 1.0)],
        Default::default(),
        Duration::from_secs(2),
    );
    assert_eq!(owner_a, None);
    a.update(
        &mut owner_a,
        frame(),
        &[standing(P2, 1.0)],
        Default::default(),
        FLAG_STAGE_TIME,
    );
    assert_eq!(owner_a, Some(1));
}

#[test]
fn simultaneous_neutral_claimants_do_not_win_by_iteration_order() {
    let mut claim = SurfacePlanetClaim::new(0);
    let mut owner = None;
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 10.0), standing(P1, -10.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(20),
    );
    assert_eq!(owner, None);
    assert!(claim.flag.is_none());
    assert_eq!(&claim.statuses[..2], &[PlanetClaimStatus::Contested; 2]);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, -10.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    assert_eq!(owner, Some(0));
}

#[test]
fn flags_keep_the_exact_contact_anchor_as_the_planet_rotates_and_translates() {
    let mut claim = SurfacePlanetClaim::new(0);
    let mut owner = None;
    let candidate = standing(P1, 17.0);
    claim.update(
        &mut owner,
        frame(),
        &[candidate],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    let moved = motion::SurfaceFrame {
        position: Vec2::new(-100.0, 300.0),
        angle: 1.9,
        ..frame()
    };
    let flag = claim.observation(owner, moved, 0).flag.unwrap();
    let anchor = candidate.anchor.unwrap();
    assert_eq!(
        flag.position,
        moved.position + anchor.position.rotate_radians(moved.angle)
    );
    assert_eq!(flag.normal, anchor.normal.rotate_radians(moved.angle));
    assert_eq!(owner, Some(0));
}

#[test]
fn nearby_support_on_another_planet_cannot_lower_a_flag() {
    let mut claim = SurfacePlanetClaim::new(0);
    let mut owner = None;
    claim.update(
        &mut owner,
        frame(),
        &[standing(P1, 0.0)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    let mut foreign = standing(P2, 0.0);
    foreign.planet = Some(1);
    claim.update(
        &mut owner,
        frame(),
        &[foreign],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        Duration::from_secs(30),
    );
    assert_eq!(owner, Some(0));
    assert_eq!(claim.statuses[1], PlanetClaimStatus::Elsewhere);
    assert!(claim.progress.is_none());
    // Verify both sides of the declared range using the same completed frame.
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 3.01)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    assert_eq!(owner, Some(0));
    assert_eq!(claim.statuses[1], PlanetClaimStatus::ApproachFlag);
    claim.update(
        &mut owner,
        frame(),
        &[standing(P2, 2.99)],
        [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
        FLAG_STAGE_TIME,
    );
    assert_eq!(owner, None);
    assert_eq!(claim.neutralizations, 1);
}

fn step(state: &mut SurfaceSortieState, inputs: [SurfaceSortieAction; 2]) {
    SurfaceSortieScenario::step(
        state,
        &[inputs[0].encode(P1), inputs[1].encode(P2)],
        Duration::from_secs_f64(1.0 / 60.0),
    );
}

fn idle(state: &mut SurfaceSortieState, ticks: usize) {
    for _ in 0..ticks {
        step(state, [NEUTRAL; 2]);
    }
}

fn fixture(preset: SurfaceMotionPreset, bearing: f32, players: usize) -> SurfaceSortieState {
    let world = SurfaceSortieScenario::init(preset, 7).world;
    let up = Vec2::Y.rotate_radians(bearing);
    let mut state = SurfaceSortieScenario::on_surface(world, preset, 0, up, None);
    state.enable_planet_claims();
    state.world.ships[0].life = state.world.ships[0].life_max;
    if players == 2 {
        let planet = state.world.planets[0];
        let up = -up;
        let center = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 5.5);
        let ship = &mut state.world.ships[1];
        ship.position = center - SHIP_PIVOT;
        ship.rotation_radians = rotation_for_direction(up);
        ship.direction = up;
        ship.velocity = preset.initial_velocity(&planet)
            + Vec2::new(-(center - planet.position).y, (center - planet.position).x)
                * planet.wrapper_omega;
        ship.life = ship.life_max;
        state.pilots.push(SurfacePilot::new(P2, 0, true));
        state
            .world
            .physics
            .enable_surface_sortie(&[0, 1], &state.world.ships);
    }
    idle(&mut state, 120);
    state
}

#[test]
fn landing_disembarking_and_waiting_claims_without_a_terminal_on_moving_planets() {
    for preset in [
        SurfaceMotionPreset::Stationary,
        SurfaceMotionPreset::Translating,
        SurfaceMotionPreset::Orbit,
    ] {
        for bearing in 0..4 {
            let mut state = fixture(preset, bearing as f32 * std::f32::consts::FRAC_PI_2, 1);
            let initial = state.observation(0);
            assert!(
                state.vehicle_settled(0),
                "{preset:?}/{bearing}: {initial:?}"
            );
            assert!(initial.outpost.is_none());
            assert!(state.outposts.is_empty());
            assert_eq!(
                state.world.planets[0].owner_id, None,
                "landing alone cannot claim"
            );
            let colliders = state.world.physics.world.collider_count();
            step(&mut state, [INTERACT, NEUTRAL]);
            assert_eq!(state.location(0), PilotLocation::OnFoot);
            // Standing still without holding the flag button must stay Ready
            // and never sprout an accidental flag.
            idle(&mut state, 60);
            let waiting = state.claim_observation(0, 0).unwrap();
            assert_eq!(waiting.phase, PlanetClaimPhase::Idle);
            assert_eq!(waiting.status, PlanetClaimStatus::Ready);
            assert!(waiting.flag.is_none());
            assert_eq!(state.world.planets[0].owner_id, None);
            let mut anchor = None;
            for _ in 0..360 {
                step(&mut state, [CLAIM, NEUTRAL]);
                let claim = state.claim_observation(0, 0).unwrap();
                if anchor.is_none() && claim.phase == PlanetClaimPhase::Raising {
                    let frame = motion::SurfaceFrame::read(&state.world.physics, 0);
                    let support = state.spaceling_snapshot(0).unwrap().support.unwrap();
                    let current_contact =
                        frame.position + support.local_surface.position.rotate_radians(frame.angle);
                    assert!(claim.flag.unwrap().position.distance_to(current_contact) < 0.02);
                    anchor = Some(state.claims[0].flag.unwrap().anchor);
                    assert!((claim.flag.unwrap().position - frame.position).length() > 1.0);
                }
                if claim.owner == Some(P1) {
                    break;
                }
            }
            assert_eq!(
                state.world.planets[0].owner_id,
                Some(0),
                "{preset:?}/{bearing}: {:?}",
                state.observation(0)
            );
            assert_eq!(state.claims[0].flag.unwrap().anchor, anchor.unwrap());
            assert_eq!(state.claims[0].captures, 1);
            assert_eq!(
                state.world.physics.world.body_count(),
                initial.physical_bodies + 1
            );
            assert_eq!(state.world.physics.world.collider_count(), colliders + 1);
            assert_eq!(
                state.observation(0).ship_health,
                initial.ship_health,
                "claiming is not repair"
            );
            step(&mut state, [INTERACT, NEUTRAL]);
            assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
            idle(&mut state, 60);
            assert_eq!(
                state.world.physics.world.body_count(),
                initial.physical_bodies
            );
            assert_eq!(state.world.physics.world.collider_count(), colliders);
            assert_eq!(state.claims[0].flag.unwrap().anchor, anchor.unwrap());
            assert_eq!(state.world.planets[0].owner_id, Some(0));
        }
    }
}

#[test]
fn another_landing_cannot_lower_the_flag_until_the_defender_departs_and_pilot_reaches_it() {
    let mut state = fixture(SurfaceMotionPreset::Orbit, 0.0, 2);
    assert!(state.vehicle_settled(0) && state.vehicle_settled(1));
    step(&mut state, [INTERACT, NEUTRAL]);
    idle(&mut state, 240);
    assert_eq!(state.world.planets[0].owner_id, None);
    assert_eq!(
        state.claim_observation(0, 0).unwrap().status,
        PlanetClaimStatus::OpposingSurfaceForces
    );
    // Install the original owner's flag as a fixture. Claiming while the
    // opposing landed ship remained here would now correctly be forbidden.
    let anchor = state.claim_candidate(0, true).anchor.unwrap();
    state.claims[0].flag = Some(PlanetFlag { player: P1, anchor });
    state.world.planets[0].owner_id = Some(0);
    step(&mut state, [INTERACT, NEUTRAL]);
    idle(&mut state, 1);
    step(&mut state, [NEUTRAL, INTERACT]);
    let departing = SurfaceSortieAction {
        primary_held: true,
        ..NEUTRAL
    };
    for _ in 0..120 {
        step(&mut state, [departing, NEUTRAL]);
    }
    let old_flag = state.claim_observation(0, 1).unwrap().flag.unwrap();
    assert_eq!(state.world.planets[0].owner_id, Some(0));
    assert_eq!(
        state.claim_observation(0, 1).unwrap().status,
        PlanetClaimStatus::ApproachFlag
    );
    assert_eq!(old_flag.raised_fraction, 1.0);
    // Arrange arrival near the existing flag, then let real Rapier contact,
    // balance and relative speed gates drive every stage of the takeover.
    let planet = state.world.planets[0];
    let frame = motion::SurfaceFrame::read(&state.world.physics, 0);
    let up = old_flag
        .normal
        .rotate_radians(-2.0 / (planet.radius * BODY_BOUNDS_RADIUS_SCALE));
    let position = frame.position
        + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE
            + SurfaceSortieState::spec().half_height()
            + 0.1);
    let body = state.pilots[1].body().unwrap().body();
    state
        .world
        .physics
        .world
        .set_pose(body, position, rotation_for_direction(up), true);
    state.world.physics.world.set_velocity(
        body,
        motion::point_velocity(frame, position),
        frame.angular_velocity,
        true,
    );
    let mut saw_lowering = false;
    let mut saw_neutral = false;
    for _ in 0..480 {
        step(&mut state, [departing, CLAIM]);
        let claim = state.claim_observation(0, 1).unwrap();
        match claim.phase {
            PlanetClaimPhase::Lowering => {
                saw_lowering = true;
                assert_eq!(claim.owner, Some(P1));
                assert_eq!(claim.flag.unwrap().player, P1);
            }
            PlanetClaimPhase::Raising => {
                saw_neutral = true;
                assert!(saw_lowering);
                assert_eq!(claim.owner, None);
                assert_eq!(claim.flag.unwrap().player, P2);
            }
            PlanetClaimPhase::Idle => {}
        }
        if claim.owner == Some(P2) {
            break;
        }
    }
    assert!(saw_lowering && saw_neutral);
    assert_eq!(
        state.world.planets[0].owner_id,
        Some(1),
        "{:?}",
        state.observation(1)
    );
    assert_eq!(state.claims[0].captures, 1);
    assert_eq!(state.claims[0].neutralizations, 1);
}

#[test]
fn walking_jumping_and_knockdown_interrupt_a_physically_started_claim() {
    for interruption in 0..4 {
        let mut state = fixture(SurfaceMotionPreset::Stationary, 0.0, 1);
        step(&mut state, [INTERACT, NEUTRAL]);
        idle(&mut state, 1);
        for _ in 0..80 {
            step(&mut state, [CLAIM, NEUTRAL]);
        }
        let partial = state.claim_observation(0, 0).unwrap();
        assert_eq!(partial.phase, PlanetClaimPhase::Raising);
        assert!(partial.progress > 0.2 && partial.progress < 1.0);
        match interruption {
            0 => {
                for _ in 0..20 {
                    step(
                        &mut state,
                        [
                            SurfaceSortieAction {
                                horizontal: 1.0,
                                claim_held: true,
                                ..NEUTRAL
                            },
                            NEUTRAL,
                        ],
                    );
                }
                assert_eq!(
                    state.claim_candidate(0, true).status,
                    PlanetClaimStatus::NeedSettle
                );
            }
            1 => {
                step(
                    &mut state,
                    [
                        SurfaceSortieAction {
                            primary_held: true,
                            claim_held: true,
                            ..NEUTRAL
                        },
                        NEUTRAL,
                    ],
                );
                assert!(!state.spaceling_snapshot(0).unwrap().grounded());
            }
            2 => {
                let snapshot = state.spaceling_snapshot(0).unwrap();
                let body = state.pilots[0].body().unwrap().body();
                state.world.physics.world.set_velocity(
                    body,
                    snapshot.motion.linear_velocity,
                    SurfaceSortieState::spec().balance.knockdown_angular_speed * 1.25,
                    true,
                );
                step(&mut state, [CLAIM, NEUTRAL]);
                assert_eq!(
                    state.spaceling_snapshot(0).unwrap().balance,
                    SpacelingBalance::KnockedDown
                );
            }
            _ => {
                // Releasing the flag button cancels the unfinished raise cleanly.
                idle(&mut state, 1);
                assert_eq!(
                    state.claim_observation(0, 0).unwrap().status,
                    PlanetClaimStatus::Ready
                );
            }
        }
        let claim = state.claim_observation(0, 0).unwrap();
        assert_eq!(claim.owner, None);
        assert_eq!(claim.phase, PlanetClaimPhase::Idle);
        assert_eq!(claim.progress, 0.0);
        assert!(claim.flag.is_none());
    }
}

#[test]
fn standing_on_an_unrelated_platform_is_not_planetary_support() {
    let mut state = fixture(SurfaceMotionPreset::Stationary, 0.0, 1);
    state.world.planets[0].wrapper_omega = 0.0;
    let up = state.access_up(0);
    let hatch = state.access_position(0);
    let platform = PhysicsId::new(45_123);
    assert!(state.world.physics.world.insert_body(
        PhysicsBodyId::new(platform, BodyRole::PRIMARY),
        BodySpec {
            kind: engine_rapier::world::BodyKind::Fixed,
            position: hatch + up * 0.5,
            angle: rotation_for_direction(up),
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(platform, ColliderRole::PRIMARY, 0),
            0.7,
            0.2
        )],
    ));
    state.pilots[0].set_on_foot(
        SpacelingAssembly::insert(
            &mut state.world.physics.world,
            pilot_physics_id(P1),
            hatch + up * 1.65,
            rotation_for_direction(up),
            SurfaceSortieState::spec(),
        )
        .unwrap(),
    );
    for _ in 0..240 {
        step(&mut state, [CLAIM, NEUTRAL]);
    }
    let snapshot = state.spaceling_snapshot(0).unwrap();
    assert!(snapshot.grounded());
    assert_eq!(snapshot.balance, SpacelingBalance::Balanced);
    assert_eq!(
        state.claim_candidate(0, true).status,
        PlanetClaimStatus::NeedSupport
    );
    assert_eq!(state.world.planets[0].owner_id, None);
    assert!(state.claims[0].flag.is_none());
    state.world.physics.world.remove_entity(platform);
    for _ in 0..300 {
        step(&mut state, [CLAIM, NEUTRAL]);
    }
    assert_eq!(
        state.world.planets[0].owner_id,
        Some(0),
        "real planetary support enables claiming"
    );
}

#[test]
fn changing_the_flag_on_a_planted_planet_preserves_soil_and_living_tissue() {
    let mut game = SurfaceSortieScenario::init_material_match(7);
    game.enable_match_plants();
    idle(&mut game, 60);
    let planet = game.match_planting().unwrap().patches[0].planet;
    let hash = game.planet_terrain(planet).unwrap().hash();
    let grass = game.grass_observation().unwrap();
    for owner in [P1, P2] {
        SurfaceSortieScenario::place_capture_trial_flag(&mut game, planet, owner, 0.);
        assert_eq!(game.seat_owned_planet_counts()[owner.index()], 1);
        assert_eq!(game.planet_terrain(planet).unwrap().hash(), hash);
        assert_eq!(game.grass_observation().unwrap(), grass);
    }
    idle(&mut game, 60);
    assert_eq!(game.grass_observation().unwrap().tick, grass.tick + 1);
}

#[test]
fn a_capture_during_grass_recovery_changes_only_the_flag_and_ownership() {
    let mut game = SurfaceSortieScenario::init_material_match(42);
    game.enable_seeded_atmospheres(42);
    game.enable_seeded_planet_water(42);
    game.enable_match_plants_with_climate(engine_common::MatchClimate::Mild);
    game.world
        .queue_planet_edit(
            2,
            engine_terrain::TerrainEdit {
                brush: engine_terrain::Brush::Circle {
                    center: engine_terrain::CellCoord::new(92, 2),
                    radius: 0,
                },
                mode: engine_terrain::EditMode::Remove,
            },
        )
        .unwrap();
    idle(&mut game, 135);
    let o = game.grass_observation().unwrap();
    assert!(o.rooting[0].growth_ms > 0);
    let mut unclaimed = game.clone();
    SurfaceSortieScenario::place_capture_trial_flag(&mut game, 2, P1, 0.);
    let anchor = game.claims[2].flag.unwrap().anchor;
    for expected in [None, Some(P2.index())] {
        game.claims[2].update(
            &mut game.world.planets[2].owner_id,
            motion::SurfaceFrame::read(&game.world.physics, 2),
            &[Claimant {
                player: P2,
                planet: Some(2),
                status: PlanetClaimStatus::Ready,
                anchor: Some(anchor),
                claim_held: true,
            }],
            [SurfaceOpposition::default(); SPACEWARS_PLAYER_COUNT],
            Duration::from_secs(3),
        );
        assert_eq!(game.world.planets[2].owner_id, expected);
        assert_eq!(game.grass_observation().unwrap(), o);
    }
    assert_eq!(game.committed_owner(2), Some(P2));
    idle(&mut game, 45);
    idle(&mut unclaimed, 45);
    // The captured planet adds colliders. Query visit counts may differ.
    // Compare the light that reached each shoot and the actual plants.
    let a = game.grass_observation().unwrap();
    let b = unclaimed.grass_observation().unwrap();
    assert_eq!(a.sunlight.unwrap().samples, b.sunlight.unwrap().samples);
    assert_eq!(a.tissues, b.tissues);
    assert_eq!(a.connections, b.connections);
    assert_eq!(
        (a.accepted, a.growth, a.loss),
        (b.accepted, b.growth, b.loss)
    );
    assert_eq!((a.recovered, b.recovered), (1, 1));
}
