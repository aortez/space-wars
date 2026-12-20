//! Light rain separates the two offcuts just before the jump.
use super::*;

const GAP_TICKS: u64 = 84 * SECOND;

fn separated() -> Build {
    let mut build = tight_ledge(81 * SECOND);
    let state = &mut build.state;
    advance_to(state, build.start + 9568);
    state.config.rain_amount = ClockRainAmount::Medium;
    start(state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(state);
    }
    // The 5 becomes a 6 and the pilot retrieves both pieces. Start
    // the next shower half a second after it lets go of the cleat.
    let release = (0..GAP_TICKS)
        .find_map(|_| {
            advance_clock(state);
            let job = trip(state);
            (job.stage == Stage::Settling && job.entity == build.cleat.entity.value())
                .then_some(state.simulation_tick())
        })
        .expect("the pilot returns the cleat to the new ledge");
    advance_to(state, release + SECOND / 2);
    assert_eq!(state.reading().unwrap().hour(), 6);
    assert_eq!(trip(state).stage, Stage::Settling);
    assert_eq!(trip(state).entity, build.cleat.entity.value());
    let site = supported_by(state, build.step);
    assert_ne!(site.surface, build.home.surface);
    build.home = site;
    assert_eq!(fittings(state), 0);

    state.config.rain_amount = ClockRainAmount::Light;
    start(state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(state);
    }
    assert_eq!(trip(state).stage, Stage::Abandoned);
    assert_eq!(fittings(state), 0);
    supported_by(state, build.upper);
    let world = state.arena.world().unwrap();
    for wood in [build.step, build.cleat] {
        assert!(ledges::supports(world, site.ledge(), wood));
    }
    let gap = world.body_solid_bounds(build.step).unwrap().0.x
        - world.body_solid_bounds(build.cleat).unwrap().1.x;
    assert!((0.05..0.07).contains(&gap), "gap {gap} m");
    build
}

#[test]
fn the_pilot_can_return_to_pull_a_separated_step_back_into_reach() {
    let Build {
        mut state,
        home,
        step,
        cleat,
        upper,
        ..
    } = separated();
    let next = state.simulation_tick() + GAP_TICKS;
    let boards = salvage::boards(&state);
    let shelf = supported_by(&state, upper);
    reach(&mut state, Stage::Aligning);
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    let mut pulls = 0;
    let mut fitting = 0;
    for _ in 0..12 * SECOND {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        // Keep looking at the step on the right even between opening
        // the hand and walking back to the middle of the block.
        if pulls != 0 && trip(&state).stage == Stage::Aligning {
            assert!(pilot.facing > 0.);
        }
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(trip(&state).stage, Stage::Aligning);
            assert_eq!(pilot.perch, Some(home));
            assert_eq!(grip.collider.entity, step.entity);
            assert_eq!(
                pilot
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .support
                    .unwrap()
                    .collider
                    .entity,
                cleat.entity
            );
            pulls += 1;
        }
        match trip(&state).stage {
            Stage::Aligning => {}
            Stage::Fitting => {
                assert_eq!(supported_by(&state, cleat), home);
                assert!(pilot.hand().is_some());
                fitting += 1;
            }
            Stage::Delivered => break,
            stage => panic!("unexpected {stage:?}"),
        }
        assert_eq!(fittings(&state), 0);
        advance_clock(&mut state);
    }
    assert_eq!(pulls, 1);
    assert_eq!(fitting, SECOND);
    assert_eq!(standing_on(&state, cleat), home);
    assert_eq!(fittings(&state), 2);

    // Both connections have to survive the next flood unattended.
    advance_to(&mut state, next);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        assert!(home.braced(state.arena.world().unwrap(), step));
        advance_clock(&mut state);
    }
    assert_eq!(salvage::boards(&state), boards);
    assert_eq!(supported_by(&state, upper), shelf);
    assert!(home.braced(state.arena.world().unwrap(), step));
}

#[test]
fn rain_during_the_pull_opens_the_hand_and_cancels_the_retry() {
    let Build {
        mut state,
        home,
        step,
        ..
    } = separated();
    reach(&mut state, Stage::Aligning);
    for _ in 0..10 * SECOND {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        if pilot.spaceling.grip(world).is_some() {
            break;
        }
        advance_clock(&mut state);
    }
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(
        pilot.spaceling.grip(world).unwrap().collider.entity,
        step.entity
    );
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
    while state.event_kind().is_some() {
        assert!(!home.braced(state.arena.world().unwrap(), step));
        advance_clock(&mut state);
    }
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        assert_ne!(trip(&state).stage, Stage::Aligning);
        assert_eq!(fittings(&state), 0);
    }
}
