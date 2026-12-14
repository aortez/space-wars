//! A real evergreen tip. Only the break is arranged. It falls, comes to
//! rest and is discovered by the visitor in the ordinary course of a stay.
use super::*;
use engine_common::{ClockWoodStage as Stage, ClockWoodTrip};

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
    until_trip(&mut state, Stage::Pulling, 6 * SECOND);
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
    until_phase(&mut state, Phase::Standing, 6 * SECOND);
    assert_eq!(spaceling(&state).diagnostics().wood_trip, Some(delivered));
    let world = state.arena.world().unwrap();
    assert_eq!(world.body_mass(wood), Some(mass));
    let motion = world.motion(wood).unwrap();
    assert!(motion.linear_velocity.length() < 0.12);
    assert!((motion.position.x * 1000. - delivered.goal_milli as f32).abs() < 350.);
    no_hand_joint(&state);
}

#[test]
fn a_blockage_after_pickup_ends_the_attempt() {
    let (mut state, wood) = pulling();
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let position = spaceling(&state).feet + Vec2::new(1., 0.5);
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
    until_trip(&mut state, Stage::Abandoned, 4 * SECOND);
    assert!(state.arena.world().unwrap().motion(wood).is_some());
    assert_eq!(spaceling(&state).phase, Phase::Standing);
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
    until_phase(&mut state, Phase::Sheltering, 6 * SECOND);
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
