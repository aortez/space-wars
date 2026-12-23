//! Track one offcut through a stop for charge and an unattended storm break.
use super::*;

pub(super) fn lift_by(state: &mut ClockState, plank: BodyId, deadline: u64) -> Block {
    let mut lifted = false;
    while state.simulation_tick() < deadline {
        advance_clock(state);
        let trip = job(state);
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        assert_eq!(trip.entity, plank.entity.value());
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, plank.entity);
            lifted |= pilot.phase == Phase::Flying && trip.stage == Stage::Carrying;
        }
        if lifted && trip.stage == Stage::Delivered {
            no_hand_joint(state);
            let site = pilot.perch.unwrap();
            assert_eq!(trip.step_on, Some(site.key));
            assert!(ledges::supports(world, perch(), plank));
            assert!(
                pilot
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .support
                    .is_some_and(|s| s.collider.entity == plank.entity)
            );
            return site;
        }
    }
    panic!("no further lift by {deadline}, last job {:?}", job(state))
}

pub(super) fn stopover() -> (ClockState, BodyId, Block, u64) {
    let (mut state, plank) = delivery();
    let original = job(&state).step_on.unwrap();
    let next = state.simulation_tick() + GAP;
    assert!(shower(&mut state, plank, Medium) > 0);
    let stop = lift_by(&mut state, plank, next);
    assert_ne!(stop.key[0], original[0]);
    assert!(spaceling(&state).spaceling.energy() < 1.);
    (state, plank, stop, next)
}

#[test]
fn recharge_regrip_and_come_back_to_the_same_plank_in_a_later_storm() {
    let (mut state, plank, stop, next) = stopover();
    let engine = workshop(&state).jet.body();
    let mut charged = false;
    while state.simulation_tick() < next && job(&state).stage == Stage::Delivered {
        let suit = &spaceling(&state).spaceling;
        charged |= suit.energy() == 1. && suit.grip(state.arena.world().unwrap()).is_none();
        advance_clock(&mut state);
    }
    assert!(charged);
    let upper = lift_by(&mut state, plank, next);
    assert_eq!(upper.key[0], stop.key[0]);
    assert!(upper.feet.y > stop.feet.y);
    let [left, right] = spaceling(&state).shelter.depths(upper).unwrap();
    assert!(right < left);
    let placed = state.arena.world().unwrap().motion(plank).unwrap();
    assert!(placed.position.x > upper.feet.x);

    while state.simulation_tick() < next {
        advance_clock(&mut state);
    }
    assert!(shower(&mut state, plank, Medium) < 2 * SECOND);
    let minute = state.reading().unwrap().minute();
    let mut unattended = 0;
    while state.simulation_tick() < next + GAP {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if pilot.feet.distance_to(upper.feet) > pilot.layout.pitch {
            assert!(ledges::supports(world, upper.ledge(), plank));
            unattended += 1;
        }
    }
    assert!(unattended > 60 * SECOND);
    assert_ne!(state.reading().unwrap().minute(), minute);
    assert!(shower(&mut state, plank, Medium) < 5 * SECOND);
    assert_eq!(workshop(&state).stage, Work::Parked);
    assert_eq!(workshop(&state).jet.body(), engine);
}

#[test]
fn a_blocked_upper_landing_leaves_the_step_on_the_lower_shelf() {
    let (mut state, plank, stop, _) = stopover();
    let roof = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == [2, 1, 4])
        .unwrap();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: roof.feet + Vec2::Y * 0.6,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.6,
            0.25
        )]
    ));
    for _ in 0..12 * SECOND {
        advance_clock(&mut state);
        let trip = job(&state);
        assert_eq!(trip.entity, plank.entity.value());
        assert_eq!(trip.step_on, Some(stop.key));
        assert_eq!(trip.stage, Stage::Delivered);
        no_hand_joint(&state);
    }
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        perch(),
        plank
    ));
}

#[test]
fn the_plank_rolls_on_the_stopover_and_the_next_lift_starts_where_it_settled() {
    let (mut state, plank, stop, next) = stopover();
    let settled = job(&state);
    // The whole plank rolled clear of the intended mark. A lift
    // aimed at that mark would close the hand on empty space.
    let world = state.arena.world().unwrap();
    let (a, b) = world.body_solid_bounds(plank).unwrap();
    let target = settled.goal_milli as f32 / 1000.;
    assert!(!(a.x..=b.x).contains(&target));
    assert!(settled.at_milli.abs_diff(settled.goal_milli) > 350);
    let upper = lift_by(&mut state, plank, next);
    assert!(upper.feet.y > stop.feet.y);
    assert!(job(&state).from_milli.abs_diff(settled.at_milli) < 50);
    while state.simulation_tick() < next {
        advance_clock(&mut state);
    }
    assert_eq!(shower(&mut state, plank, Light), 0);
}
