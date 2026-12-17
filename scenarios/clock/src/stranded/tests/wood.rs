//! Real evergreen wood, broken by falling digits or by releasing one hinge.
//! The visitor discovers the wood in the ordinary course of a stay.
use super::*;
use engine_common::{ClockWoodStage as Stage, ClockWoodTrip};
use engine_rapier::spaceling::grip::{GripLoss, GripMotion};

mod step;

fn until_trip(state: &mut ClockState, stage: Stage, limit: u64) -> ClockWoodTrip {
    for _ in 0..limit {
        if let Some(trip) = spaceling(state).diagnostics().wood_trip
            && trip.stage == stage
        {
            return trip;
        }
        tick(state);
    }
    panic!("wanted {stage:?}, got {:?}", spaceling(state).diagnostics());
}

fn after_falling(aspect: f32, reading: [u8; 3]) -> ClockState {
    let mut state = stranded_at(aspect, 9715, reading, false);
    drop_tree(&mut state, tick);
    state
}

fn drop_tree(state: &mut ClockState, advance: fn(&mut ClockState)) {
    act(state, ClockAction::preview_event(ClockEventKind::Evergreen));
    for _ in 0..crate::evergreen::GROW_TICKS {
        advance(state);
    }
    act(state, ClockAction::preview_event(ClockEventKind::Falling));
}

fn portrait_delivery(reading: [u8; 3], hauling: Stage) {
    let mut state = after_falling(9. / 16., reading);
    let load = until_trip(&mut state, hauling, 30 * SECOND);
    assert_eq!(load.cut_from.is_some(), hauling == Stage::Carrying);
    let drop = until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    assert_eq!(load.entity, drop.entity);
    assert!(drop.at_milli.abs_diff(drop.goal_milli) < 350);
    no_hand_joint(&state);

    // No digit is within reach. Follow the first stroll after the pause
    // and check the real wood, since the trip records the moment of delivery.
    until_phase(&mut state, Phase::Walking, 20 * SECOND);
    let start = spaceling(&state).feet.x;
    until_phase(&mut state, Phase::Standing, 15 * SECOND);
    assert!((spaceling(&state).feet.x - start).abs() > 1.);
    let wood = BodyId::new(PhysicsId::new(drop.entity), BodyRole::PRIMARY);
    let world = state.arena.world().unwrap();
    let x = world.motion(wood).unwrap().position.x;
    assert!(
        (x * 1000. - drop.goal_milli as f32).abs() < 350.,
        "{x} after {drop:?}"
    );
}

#[test]
fn in_portrait_the_pilot_can_fly_a_piece_of_a_fallen_branch() {
    portrait_delivery([21, 12, 50], Stage::Carrying);
}

#[test]
fn in_portrait_the_pilot_walks_away_from_a_delivered_log() {
    portrait_delivery([18, 40, 50], Stage::Pulling);
}

#[test]
fn the_pilot_can_recharge_before_crossing_over_the_log_to_reach_the_tip() {
    use ClockEventKind::{Evergreen, Falling, Snow};

    let mut state = stranded_at(9. / 16., 9715, [19, 30, 50], false);
    for kind in [Evergreen, Snow, Snow] {
        act(&mut state, ClockAction::preview_event(kind));
        assert_eq!(state.event_kind(), Some(kind));
        while state.event_kind().is_some() {
            tick(&mut state);
        }
        for _ in 0..20 * SECOND {
            tick(&mut state);
        }
    }
    act(&mut state, ClockAction::preview_event(Falling));
    let trip = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
    let stop = spaceling(&state);
    let flights = stop.flights;
    let wood = trip.from_milli as f32 * 0.001;
    assert!(stop.feet.x < wood - 20. && trip.goal_milli > trip.from_milli);
    assert!(stop.spaceling.energy() < 0.5);
    let pull = until_trip(&mut state, Stage::Pulling, flight::TRIP_TICKS);
    assert_eq!(spaceling(&state).flights, flights + 1);
    assert!(spaceling(&state).feet.x > wood);
    assert_eq!(pull.entity, trip.entity);
    let drop = until_trip(&mut state, Stage::Delivered, 12 * SECOND);
    assert!(drop.offcut.is_some());
    assert_eq!(drop.goal_milli, trip.goal_milli);
    no_hand_joint(&state);
}

#[test]
fn a_blocked_crossing_ends_the_trip_at_the_recharge_stop() {
    let mut state = after_falling(16. / 9., [12, 31, 50]);
    let trip = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
    let stop = spaceling(&state);
    let flights = stop.flights;
    assert!(stop.feet.x > trip.from_milli as f32 * 0.001 + 20.);
    assert!(trip.goal_milli < trip.from_milli);
    let end = until_trip(&mut state, Stage::Abandoned, SECOND);
    assert_eq!(end.entity, trip.entity);
    assert_eq!(spaceling(&state).flights, flights);
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    no_hand_joint(&state);
}

#[test]
fn the_pilot_slows_down_and_keeps_hold_of_a_heavy_upright_log() {
    let mut state = after_falling(9. / 16., [16, 6, 50]);
    let start = until_trip(&mut state, Stage::Pulling, 30 * SECOND);
    let wood = BodyId::new(PhysicsId::new(start.entity), BodyRole::PRIMARY);
    let mass = state.arena.world().unwrap().body_mass(wood).unwrap();
    assert!((mass - 0.300).abs() < 1e-5);
    let mut eased = false;
    for _ in 0..10 * SECOND {
        let pilot = spaceling(&state);
        let trip = pilot.diagnostics().wood_trip.unwrap();
        if trip.stage == Stage::Settling {
            break;
        }
        assert_eq!(trip.stage, Stage::Pulling);
        let grip = pilot.spaceling.grip(state.arena.world().unwrap()).unwrap();
        assert_eq!(grip.collider.entity, wood.entity);
        eased |= grip.motion == GripMotion::Stalled && pilot.control.walk.abs() < 0.2;
        tick(&mut state);
    }
    assert!(eased);
    let delivered = until_trip(&mut state, Stage::Delivered, SECOND);
    assert_eq!(delivered.entity, start.entity);
    assert_eq!(delivered.goal_milli, start.goal_milli);
    assert!(delivered.at_milli.abs_diff(start.goal_milli) < 350);
    assert!(delivered.cut_from.is_none() && delivered.offcut.is_none());
    assert_eq!(state.arena.world().unwrap().body_mass(wood), Some(mass));
    no_hand_joint(&state);
}

#[test]
fn a_slipping_log_can_roll_onto_a_different_face_before_the_next_grip() {
    // One comes to rest upright. The other rolls onto its side, exposing
    // the tip. The pilot sees the same initial loss and makes two choices.
    for (reading, split) in [([19, 30, 50], false), ([3, 58, 50], true)] {
        let mut state = after_falling(9. / 16., reading);
        let start = until_trip(&mut state, Stage::Pulling, 30 * SECOND);
        let wood = BodyId::new(PhysicsId::new(start.entity), BodyRole::PRIMARY);
        let angle = |s: &ClockState| s.arena.world().unwrap().motion(wood).unwrap().angle;
        let initial = angle(&state);
        until_trip(&mut state, Stage::Approaching, 2 * SECOND);
        assert_eq!(
            spaceling(&state).spaceling.grip_loss(),
            Some(GripLoss::Slipped)
        );
        no_hand_joint(&state);
        let retry = until_trip(&mut state, Stage::Pulling, 4 * SECOND);
        assert!((angle(&state) - initial).abs() > 0.5);
        assert_eq!(retry.entity, start.entity);
        assert_eq!(retry.offcut.is_some(), split);
        let delivered = until_trip(&mut state, Stage::Delivered, 10 * SECOND);
        assert_eq!(delivered.entity, start.entity);
        assert_eq!(delivered.goal_milli, start.goal_milli);
        assert!(delivered.at_milli.abs_diff(start.goal_milli) < 350);
        no_hand_joint(&state);
    }
}

fn stuck_at_pickup() -> (ClockState, ClockWoodTrip, BodyId) {
    let mut state = after_falling(9. / 16., [20, 8, 50]);
    let start = until_trip(&mut state, Stage::Pulling, 30 * SECOND);
    let wood = BodyId::new(PhysicsId::new(start.entity), BodyRole::PRIMARY);
    let world = state.arena.world().unwrap();
    let grip = spaceling(&state).spaceling.grip(world).unwrap();
    assert_eq!(grip.collider.entity, wood.entity);
    assert!((world.body_mass(wood).unwrap() - 0.320).abs() < 1e-5);
    (state, start, wood)
}

#[test]
fn a_stalled_pull_frees_the_exposed_tip_and_delivers_it_to_the_original_mark() {
    let (mut state, start, wood) = stuck_at_pickup();
    let released = until_trip(&mut state, Stage::Approaching, SECOND);
    assert_eq!(released.entity, start.entity);
    assert!(spaceling(&state).spaceling.grip_loss().is_none());
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
    let cut = until_trip(&mut state, Stage::Cutting, SECOND);
    assert_eq!(cut.entity, start.entity);
    assert!(cut.offcut.is_none());
    assert!(spaceling(&state).cutting().is_some());
    no_hand_joint(&state);

    let retry = until_trip(&mut state, Stage::Pulling, 2 * SECOND);
    let base = BodyId::new(PhysicsId::new(retry.offcut.unwrap()), BodyRole::PRIMARY);
    assert_ne!(wood, base);
    let world = state.arena.world().unwrap();
    let grip = spaceling(&state).spaceling.grip(world).unwrap();
    assert_eq!(grip.collider.entity, wood.entity);
    assert!((world.body_mass(base).unwrap() - 0.075).abs() < 1e-5);
    assert!((world.body_mass(wood).unwrap() - 0.245).abs() < 1e-5);
    let delivered = until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    assert_eq!(delivered.entity, start.entity);
    assert_eq!(delivered.from_milli, start.from_milli);
    assert_eq!(delivered.goal_milli, start.goal_milli);
    assert_eq!(delivered.offcut, retry.offcut);
    assert!(delivered.cut_from.is_none());
    let world = state.arena.world().unwrap();
    let x = |id| world.motion(id).unwrap().position.x * 1000.;
    assert!((x(wood) - start.goal_milli as f32).abs() < 350.);
    assert!((x(base) - start.from_milli as f32).abs() < 500.);
    no_hand_joint(&state);
}

fn pulling() -> (ClockState, BodyId) {
    let mut state = stranded(4. / 3., 42);
    state.admit_evergreen().unwrap();
    for _ in 0..30 {
        tick(&mut state);
    }
    let wood = state.break_branch([6, 3]);
    let approach = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    assert_eq!(approach.entity, wood.entity.value());
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    assert!(spaceling(&state).hand().is_none());
    // This branch is across the room. The first leg ends on the
    // floor where the suit recharges before crossing the other half.
    let first = spaceling(&state).flights;
    until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
    let rest = spaceling(&state).feet;
    let charge = spaceling(&state).spaceling.energy();
    for _ in 0..SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        assert!(canonical::ARENA_FLOOR.contains(&suit.support.unwrap().collider.entity.value()));
        assert!(pilot.feet.distance_to(rest) < 0.2);
        assert_eq!(
            pilot.diagnostics().wood_trip.unwrap().stage,
            Stage::Approaching
        );
        assert!(pilot.hand().is_none() && pilot.jet().is_none());
    }
    assert!(spaceling(&state).spaceling.energy() > charge + 0.2);
    until_trip(&mut state, Stage::Pulling, flight::TRIP_TICKS);
    assert_eq!(spaceling(&state).flights, first + 1);
    let visitor = spaceling(&state);
    assert_eq!(visitor.phase, Phase::Walking);
    let grip = visitor
        .spaceling
        .grip(state.arena.world().unwrap())
        .unwrap();
    assert_eq!(grip.collider.entity, wood.entity);
    assert_eq!(visitor.hand(), Some(grip.point));
    (state, wood)
}

fn no_hand_joint(state: &ClockState) {
    assert!(
        !state
            .arena
            .world()
            .unwrap()
            .joint_ids()
            .any(|id| id.entity == body().entity)
    );
}

// Put the same loose, leafy tip down with its bare end toward the open
// floor. The visitor chooses its route and performs every action itself.
fn bare_end_in_reach() -> (ClockState, BodyId) {
    let mut state = stranded(4. / 3., 42);
    state.admit_evergreen().unwrap();
    for _ in 0..30 {
        tick(&mut state);
    }
    let wood = state.break_branch([6, 3]);
    let floor = spaceling(&state).layout.floor_y;
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_pose(
        wood,
        Vec2::new(8., floor + 0.26),
        -std::f32::consts::FRAC_PI_2,
        true
    ));
    assert!(world.set_velocity(wood, Vec2::ZERO, 0., true));
    (state, wood)
}

fn carrying() -> (ClockState, BodyId, BodyId) {
    let (mut state, log) = bare_end_in_reach();
    let cut = until_trip(&mut state, Stage::Cutting, 30 * SECOND);
    assert_eq!(cut.entity, log.entity.value());
    let mass = state.arena.world().unwrap().body_mass(log).unwrap();
    for _ in 0..SECOND - 1 {
        tick(&mut state);
        assert_eq!(
            spaceling(&state).diagnostics().wood_trip.unwrap().stage,
            Stage::Cutting
        );
    }
    let load = until_trip(&mut state, Stage::Carrying, 2 * SECOND);
    assert_eq!(load.cut_from, Some(log.entity.value()));
    let wood = BodyId::new(PhysicsId::new(load.entity), BodyRole::PRIMARY);
    assert_ne!(wood, log);
    let world = state.arena.world().unwrap();
    let carried = world.body_mass(wood).unwrap();
    assert!((carried - 0.075).abs() < 1e-5);
    assert!((world.body_mass(log).unwrap() + carried - mass).abs() < 1e-5);
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        wood.entity
    );
    (state, log, wood)
}

#[test]
fn a_half_log_leaves_the_floor_in_the_hand_and_lands_before_release() {
    let (mut state, log, wood) = carrying();
    let floor = spaceling(&state).layout.floor_y;
    let mut lifted = false;
    let mut together = false;
    for _ in 0..6 * SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let load = world.motion(wood).unwrap();
        let trip = pilot.diagnostics().wood_trip.unwrap();
        assert_eq!(trip.entity, wood.entity.value());
        assert_eq!(trip.at_milli, (load.position.x * 1000.).round() as i32);
        if trip.stage == Stage::Settling {
            assert!(together && suit.grounded());
            no_hand_joint(&state);
            break;
        }
        assert_eq!(trip.stage, Stage::Carrying);
        assert_eq!(world.body_kind(wood), Some(BodyKind::Dynamic));
        assert_eq!(world.body_kind(body()), Some(BodyKind::Dynamic));
        let grip = pilot.spaceling.grip(world).unwrap();
        assert_eq!(grip.collider.entity, wood.entity);
        assert_eq!(pilot.hand(), Some(grip.point));
        assert_eq!(pilot.facing, grip.side);
        let (low, _) = world.body_solid_bounds(wood).unwrap();
        lifted |= !suit.grounded() && low.y > floor + 0.75 && pilot.jet().is_some();
        together |= lifted && suit.grounded() && pilot.phase == Phase::Standing;
    }
    let delivered = until_trip(&mut state, Stage::Delivered, 3 * SECOND);
    assert!(lifted && together);
    assert_eq!(delivered.entity, wood.entity.value());
    assert_eq!(delivered.goal_milli.abs_diff(delivered.from_milli), 4000);
    assert!(delivered.at_milli.abs_diff(delivered.goal_milli) < 350);
    state.clear_stranded();
    no_hand_joint(&state);
    let world = state.arena.world().unwrap();
    assert!(world.contains_body(log) && world.contains_body(wood));
    assert!(
        world
            .motion(log)
            .unwrap()
            .position
            .distance_to(world.motion(wood).unwrap().position)
            > 4.
    );
    state.grove.clear();
    state.arena.release(Owner::Evergreen);
    assert!(
        state
            .arena
            .world()
            .is_none_or(|w| !w.contains_body(log) && !w.contains_body(wood))
    );
}

#[test]
fn interrupting_a_cut_leaves_the_original_log_whole() {
    let (mut state, log) = bare_end_in_reach();
    until_trip(&mut state, Stage::Cutting, 30 * SECOND);
    let mass = state.arena.world().unwrap().body_mass(log);
    for _ in 0..SECOND - 1 {
        tick(&mut state);
    }
    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    tick(&mut state);
    let trip = spaceling(&state).diagnostics().wood_trip.unwrap();
    assert_eq!(trip.stage, Stage::Abandoned);
    assert!(trip.cut_from.is_none());
    assert_eq!(state.arena.world().unwrap().body_mass(log), mass);
    no_hand_joint(&state);
}

fn airborne() -> (ClockState, BodyId, BodyId) {
    let (mut state, log, wood) = carrying();
    let floor = spaceling(&state).layout.floor_y;
    for _ in 0..3 * SECOND {
        tick(&mut state);
        let load = state.arena.world().unwrap().motion(wood).unwrap();
        if load.position.y > floor + 1. && load.linear_velocity.length() > 1. {
            return (state, log, wood);
        }
    }
    panic!("load never cleared the floor");
}

#[test]
fn a_slip_in_flight_leaves_the_pilot_to_land_empty_handed() {
    let (mut state, _, wood) = airborne();
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(wood, Vec2::X * 12., 0., true));
    let lost = until_trip(&mut state, Stage::Abandoned, SECOND);
    let pilot = spaceling(&state);
    assert_eq!(pilot.spaceling.grip_loss(), Some(GripLoss::Slipped));
    assert!(pilot.hand().is_none());
    no_hand_joint(&state);
    until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
    assert_eq!(spaceling(&state).diagnostics().wood_trip, Some(lost));
    assert!(state.arena.world().unwrap().contains_body(wood));
}

#[test]
fn an_interruption_in_flight_drops_the_offcut_with_its_own_momentum() {
    let (mut state, log, wood) = airborne();
    let before = state.arena.world().unwrap().motion(wood).unwrap();
    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    no_hand_joint(&state);
    let pilot = spaceling(&state);
    assert!(pilot.hand().is_none());
    assert_eq!(
        pilot.diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
    let world = state.arena.world().unwrap();
    assert_eq!(world.motion(wood), Some(before));
    assert!(world.contains_body(log));
    tick(&mut state);
    assert_ne!(state.arena.world().unwrap().motion(wood), Some(before));
}

#[test]
fn the_same_wood_stays_where_it_was_delivered_after_takeoff() {
    let (mut state, wood) = pulling();
    let mass = state.arena.world().unwrap().body_mass(wood).unwrap();
    let release = until_trip(&mut state, Stage::Settling, 10 * SECOND);
    assert_eq!(release.goal_milli - release.from_milli, 4000);
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
    for _ in 0..29 {
        tick(&mut state);
        assert_eq!(
            spaceling(&state).diagnostics().wood_trip.unwrap().stage,
            Stage::Settling
        );
    }
    let delivered = until_trip(&mut state, Stage::Delivered, SECOND);
    assert_eq!(delivered.entity, wood.entity.value());
    assert!(delivered.at_milli.abs_diff(delivered.goal_milli) < 350);
    until_phase(&mut state, Phase::Flying, 5 * SECOND);
    until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
    assert_eq!(spaceling(&state).diagnostics().wood_trip, Some(delivered));
    let world = state.arena.world().unwrap();
    assert_eq!(world.body_mass(wood), Some(mass));
    let motion = world.motion(wood).unwrap();
    assert!(motion.linear_velocity.length() < 0.12);
    assert!((motion.position.x * 1000. - delivered.goal_milli as f32).abs() < 350.);
    no_hand_joint(&state);
}

fn obstruction(state: &mut ClockState, position: Vec2) {
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    assert!(state.arena.world_mut().unwrap().insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.1,
            0.5
        )],
    ));
}

#[test]
fn a_low_ceiling_keeps_the_whole_log_on_the_ground() {
    let (mut state, wood) = bare_end_in_reach();
    let floor = spaceling(&state).layout.floor_y;
    let mass = state.arena.world().unwrap().body_mass(wood);
    obstruction(&mut state, Vec2::new(4., floor + 2.));
    let trip = until_trip(&mut state, Stage::Pulling, 30 * SECOND);
    assert_eq!(trip.entity, wood.entity.value());
    assert!(trip.cut_from.is_none());
    until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    assert_eq!(state.arena.world().unwrap().body_mass(wood), mass);
    no_hand_joint(&state);
}

#[test]
fn a_blockage_after_pickup_ends_the_attempt() {
    let (mut state, wood) = pulling();
    let position = spaceling(&state).feet + Vec2::new(1., 0.5);
    obstruction(&mut state, position);
    until_trip(&mut state, Stage::Abandoned, 4 * SECOND);
    assert!(state.arena.world().unwrap().motion(wood).is_some());
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    no_hand_joint(&state);
}

#[test]
fn a_second_snag_does_not_start_another_cut() {
    let (mut state, start, wood) = stuck_at_pickup();
    until_trip(&mut state, Stage::Cutting, 2 * SECOND);
    let retry = until_trip(&mut state, Stage::Pulling, 2 * SECOND);
    assert_eq!(retry.entity, start.entity);
    assert!(retry.offcut.is_some());
    let position = spaceling(&state).feet + Vec2::new(1., 0.5);
    obstruction(&mut state, position);
    let end = until_trip(&mut state, Stage::Abandoned, 4 * SECOND);
    assert_eq!(end.offcut, retry.offcut);
    assert_eq!(end.goal_milli, start.goal_milli);
    assert!((state.arena.world().unwrap().body_mass(wood).unwrap() - 0.245).abs() < 1e-5);
    no_hand_joint(&state);
}

#[test]
fn a_route_that_closes_during_a_retry_leaves_the_stuck_log_whole() {
    let (mut state, _, wood) = stuck_at_pickup();
    until_trip(&mut state, Stage::Cutting, 2 * SECOND);
    let position = spaceling(&state).feet + Vec2::new(2., 0.5);
    obstruction(&mut state, position);
    let end = until_trip(&mut state, Stage::Abandoned, 2 * SECOND);
    assert!(end.offcut.is_none());
    assert!((state.arena.world().unwrap().body_mass(wood).unwrap() - 0.320).abs() < 1e-5);
    no_hand_joint(&state);
}

#[test]
fn a_knockdown_drops_the_wood_before_getting_up() {
    let (mut state, _) = pulling();
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(body(), Vec2::new(14., 6.), 18., true));
    until_phase(&mut state, Phase::GettingUp, SECOND);
    assert_eq!(
        spaceling(&state).diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
    no_hand_joint(&state);
}

#[test]
fn rain_takes_priority_even_between_ticks() {
    let (mut state, _) = pulling();
    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    assert_eq!(
        spaceling(&state).diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
    no_hand_joint(&state);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
}

#[test]
fn removing_either_owner_clears_the_grip() {
    let (mut state, wood) = pulling();
    state.clear_stranded();
    no_hand_joint(&state);
    assert!(state.arena.world().unwrap().motion(wood).is_some());

    let (mut state, _) = pulling();
    state.grove.clear();
    state.arena.release(Owner::Evergreen);
    no_hand_joint(&state);
    tick(&mut state);
    assert!(spaceling(&state).hand().is_none());
    assert_eq!(
        spaceling(&state).diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
}

#[test]
fn the_pilot_releases_the_wood_before_flying_away_from_a_crow() {
    let (mut state, wood) = pulling();
    let published = state.published.clone();
    let view = Surroundings {
        surfaces: &published,
        birds: one_crow(Some(spaceling(&state).feet), None),
        ..state.stranded_view()
    };
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    pilot.synchronize(world, view);
    assert_eq!(pilot.phase, Phase::Flying);
    assert_eq!(
        pilot.diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
    assert!(pilot.hand().is_none());
    assert!(world.contains_body(wood));
    no_hand_joint(&state);
}
