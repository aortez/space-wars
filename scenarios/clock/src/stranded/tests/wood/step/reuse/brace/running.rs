//! Start at 05:53:10 and keep the seconds ticking through construction.
use super::*;
use backup::{advance_to, running_steps};

fn reach(state: &mut ClockState, stage: Stage) -> ClockWoodTrip {
    for _ in 0..15 * SECOND {
        advance_clock(state);
        if trip(state).stage == stage {
            return trip(state);
        }
    }
    panic!("wanted {stage:?}, got {:?}", trip(state));
}

fn tight_ledge(wait: u64) -> Build {
    // The short lull after the drain leaves a remnant the pilot
    // can reach on its third outing with the clock still ticking.
    let mut state = first_shower_after(16. / 9., 9715, [5, 53, 10], advance_clock, 2 * SECOND);
    for _ in 0..5 {
        advance_clock(&mut state);
    }
    let TwoSteps {
        mut state,
        home,
        step,
        upper,
        start,
        stock,
    } = running_steps(build_after_shower(state));
    let shelf = standing_on(&state, upper);
    assert_eq!(reach(&mut state, Stage::Cutting).entity, stock);
    let load = reach(&mut state, Stage::Carrying);
    assert_eq!(load.cut_from, Some(stock));
    let cleat = BodyId::new(PhysicsId::new(load.entity), BodyRole::PRIMARY);
    let mut held_on_step = false;
    for _ in 0..10 * SECOND {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if trip(&state).stage != Stage::Carrying {
            break;
        }
        assert_eq!(
            pilot.spaceling.grip(world).unwrap().collider.entity,
            cleat.entity
        );
        held_on_step |= suit
            .support
            .is_some_and(|s| s.collider.entity == step.entity);
        advance_clock(&mut state);
    }
    assert!(held_on_step);
    assert_eq!(trip(&state).stage, Stage::Settling);
    assert_eq!(supported_by(&state, step), home);
    let world = state.arena.world().unwrap();
    let (left, top) = world.body_solid_bounds(step).unwrap();
    let release = world.motion(cleat).unwrap();
    assert!((release.position.x - left.x).abs() < 0.02);
    assert!(release.position.y > top.y);

    // It tips clear of the edge. The builder jumps onto it and turns back.
    reach(&mut state, Stage::Climbing);
    let world = state.arena.world().unwrap();
    let rest = world.motion(cleat).unwrap();
    assert!(rest.position.x < left.x - 0.2);
    assert!(rest.position.y < top.y);
    assert!((rest.angle - release.angle).abs() > 1.);
    assert!(ledges::supports(world, perch(), cleat));
    reach(&mut state, Stage::Fitting);
    assert_eq!(supported_by(&state, cleat), home);
    assert!(spaceling(&state).facing > 0.);
    assert!(spaceling(&state).hand().is_some());
    assert_eq!(fittings(&state), 0);
    reach(&mut state, Stage::Delivered);
    assert_eq!(fittings(&state), 2);
    advance_to(&mut state, start + wait);
    assert_eq!(standing_on(&state, upper), shelf);
    assert_eq!(spaceling(&state).shelter.steps().len(), 2);
    assert!(home.braced(state.arena.world().unwrap(), step));
    Build {
        state,
        home,
        step,
        upper,
        start,
        cleat,
    }
}

#[test]
fn a_step_on_a_previously_dry_shelf_can_still_win_the_next_comparison() {
    let Build {
        mut state,
        home,
        step,
        upper,
        ..
    } = tight_ledge(99 * SECOND);
    let shelf = standing_on(&state, upper);
    state.config.rain_amount = ClockRainAmount::Medium;
    start(&mut state, ClockEventKind::Rain);
    let mut wet = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        assert_eq!(supported_by(&state, upper), shelf);
        let pilot = spaceling(&state);
        wet += u64::from(shelf.wet_boot(rain, pilot.feet, pilot.angle));
        advance_clock(&mut state);
    }
    // A brief puddle reaches the boots for just over a second.
    // The unoccupied step below floods for longer.
    assert!((SECOND..2 * SECOND).contains(&wet));
    let memory = &spaceling(&state).shelter;
    assert_eq!(memory.protection(shelf, Some(upper)), Protection::Exposed);
    assert_eq!(memory.protection(home, Some(step)), Protection::Untested);
    assert!(memory.compare_steps(upper, step).is_gt());

    let later = state.simulation_tick() + 45 * SECOND;
    advance_to(&mut state, later);
    assert!(home.braced(state.arena.world().unwrap(), step));
    assert_eq!(state.reading().unwrap().hour(), 5);
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(spaceling(&state).place.block(), Some(shelf));
    let mut aboard = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        assert!(
            !pilot
                .perch
                .is_some_and(|b| b.wet_boot(rain, pilot.feet, pilot.angle))
        );
        if pilot.phase == Phase::Sheltering {
            assert_eq!(supported_by(&state, upper), shelf);
            aboard += 1;
        }
        advance_clock(&mut state);
    }
    assert!(aboard > 55 * SECOND);
    assert_eq!(state.reading().unwrap().hour(), 6);
    assert!(!state.arena.world().unwrap().contains_joint(home.anchor()));
    assert_eq!(standing_on(&state, upper), shelf);
    assert_eq!(
        spaceling(&state).shelter.steps().collect::<Vec<_>>(),
        [(upper, shelf)]
    );
}

/// The pilot must launch as the step loses its digit at six.
fn lost_at_six() -> Build {
    let Build {
        mut state,
        home,
        step,
        upper,
        cleat,
        start: built,
    } = tight_ledge(70 * SECOND);
    let shelf = standing_on(&state, upper);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        assert_eq!(supported_by(&state, upper), shelf);
        let pilot = spaceling(&state);
        assert!(!shelf.wet_boot(rain, pilot.feet, pilot.angle));
        assert!(home.braced(state.arena.world().unwrap(), step));
        advance_clock(&mut state);
    }

    // Catch the pilot flying over the 5. The upper refuge is still
    // there but out of reach on the remaining charge.
    let overhead = state.simulation_tick() + 45 * SECOND;
    advance_to(&mut state, overhead);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Flying);
    assert!(ledges::supports(world, shelf.ledge(), upper));
    let top = |wood| {
        let (low, high) = world.body_solid_bounds(wood).unwrap();
        Vec2::new((low.x + high.x) / 2., high.y)
    };
    assert!(!pilot.reachable(world, top(upper)));
    assert!(pilot.reachable(world, top(step)));
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(spaceling(&state).place.block(), Some(home));
    let (mut aboard, mut wet) = (0, 0);
    while state.reading().unwrap().hour() == 5 {
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            panic!("rain ended before six")
        };
        let pilot = spaceling(&state);
        if pilot.phase == Phase::Sheltering {
            assert_eq!(supported_by(&state, step), home);
            aboard += 1;
            wet += u64::from(home.wet_boot(rain, pilot.feet, pilot.angle));
        }
        advance_clock(&mut state);
    }
    assert!(aboard > 48 * SECOND);
    assert!(wet < SECOND);

    // The same square lights on the 6. Only the timber joint survives.
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(!world.contains_joint(home.anchor()));
    assert!(world.contains_joint(ledges::seam(step)));
    for wood in [step, cleat] {
        assert!(world.motion(wood).unwrap().position.y < home.feet.y - 5.);
    }
    let pilot = spaceling(&state);
    assert!(pilot.feet.y > home.feet.y + 5.);
    assert!(!pilot.shelter.knows_step(step, home));
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Standing);
    assert_eq!(pilot.perch.unwrap().key, [1, 0, 3]);
    assert!(pilot.shelter.knows_step(upper, shelf));

    // The drain carried the pair sideways. The clock keeps ticking.
    let world = state.arena.world().unwrap();
    assert!((world.motion(step).unwrap().position.x - home.feet.x).abs() > 3.);
    Build {
        state,
        home,
        step,
        cleat,
        upper,
        start: built,
    }
}

#[test]
fn the_builder_reuses_the_fallen_pair_and_returns_to_it_after_another_downpour() {
    let Build {
        mut state,
        home,
        step,
        cleat,
        upper,
        ..
    } = lost_at_six();
    let flood = state.simulation_tick() + 2600;
    let restored = salvage::rebuild(&mut state, home, step, cleat, upper, advance_clock);
    assert_eq!(state.reading().unwrap().hour(), 6);
    assert_eq!(state.reading().unwrap().minute(), 0);
    advance_to(&mut state, flood);
    let shelf = standing_on(&state, upper);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        assert_eq!(supported_by(&state, upper), shelf);
        assert!(!shelf.wet_boot(rain, pilot.feet, pilot.angle));
        assert!(restored.braced(state.arena.world().unwrap(), step));
        advance_clock(&mut state);
    }

    // The pilot goes exploring again. Its old step is still there on
    // the 6, even though nobody held it down during the heavy rain.
    let next = state.simulation_tick() + 65 * SECOND;
    advance_to(&mut state, next);
    assert_eq!(spaceling(&state).phase, Phase::Walking);
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let mut dry = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        if pilot.phase == Phase::Sheltering {
            assert_eq!(supported_by(&state, step), restored);
            dry += u64::from(!restored.wet_boot(rain, pilot.feet, pilot.angle));
        }
        advance_clock(&mut state);
    }
    assert!(dry > 55 * SECOND);
    assert_eq!(standing_on(&state, step), restored);
}

#[test]
fn rain_during_the_second_pickup_sends_the_pilot_home_via_the_step() {
    let Build {
        mut state,
        step,
        cleat,
        upper,
        ..
    } = lost_at_six();
    assert_eq!(
        reach(&mut state, Stage::Carrying).entity,
        step.entity.value()
    );
    reach(&mut state, Stage::Delivered);
    let site = standing_on(&state, step);
    assert_eq!(
        reach(&mut state, Stage::Carrying).entity,
        cleat.entity.value()
    );
    advance_clock(&mut state);
    let world = state.arena.world().unwrap();
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        cleat.entity
    );
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    no_hand_joint(&state);
    assert_eq!(fittings(&state), 0);
    let mut charge = None;
    let mut rested = false;
    while state.event_kind().is_some() {
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if suit
            .support
            .is_some_and(|s| s.collider.entity == step.entity)
        {
            assert_eq!(pilot.perch, Some(site));
            let first = *charge.get_or_insert(suit.energy);
            rested |= suit.energy > first + 0.25;
        }
        advance_clock(&mut state);
    }
    assert!(rested);
    supported_by(&state, upper);
}

#[test]
fn a_floor_search_keeps_enough_charge_to_divert_before_boarding() {
    let Build {
        mut state,
        upper,
        cleat,
        step,
        ..
    } = tight_ledge(5549);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let onset = state.simulation_tick() + 5098;
    advance_to(&mut state, onset);
    let pilot = spaceling(&state);
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert_eq!(pilot.boarding().unwrap().0.entity, cleat.entity);
    assert!(suit.grounded() && suit.energy < 0.5);
    assert!(!pilot.flight.unwrap().launched);
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert!(
        state
            .arena
            .world()
            .unwrap()
            .contains_joint(ledges::seam(step))
    );
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    supported_by(&state, upper);
}

#[test]
fn an_empty_search_after_the_drain_takes_the_pair_costs_no_fresh_wood() {
    let Build {
        mut state,
        step,
        cleat,
        upper,
        ..
    } = tight_ledge(4231);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let next = state.simulation_tick() + 4157;
    advance_to(&mut state, next);
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(world.motion(step).is_none() && world.motion(cleat).is_none());
    assert_eq!(fittings(&state), 0);
    let pilot = spaceling(&state);
    assert!(pilot.shelter.steps().any(|(id, _)| id == upper));
    let remaining = salvage::boards(&state);
    assert_eq!(
        reach(&mut state, Stage::Approaching).entity,
        step.entity.value()
    );
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let job = trip(&state);
        assert_eq!(job.entity, step.entity.value());
        assert!(spaceling(&state).hand().is_none());
        if job.stage == Stage::Abandoned {
            assert_eq!(salvage::boards(&state), remaining);
            return;
        }
        assert_eq!(job.stage, Stage::Approaching);
    }
    panic!("the pilot kept looking for the lost pair");
}

#[test]
fn after_six_a_wet_landing_sends_the_pilot_back_to_the_proven_step() {
    let Build {
        mut state,
        step,
        upper,
        ..
    } = tight_ledge(60 * SECOND);
    let shelf = standing_on(&state, upper);
    for amount in [ClockRainAmount::Heavy, ClockRainAmount::Medium] {
        state.config.rain_amount = amount;
        start(&mut state, ClockEventKind::Rain);
        while state.event_kind().is_some() {
            advance_clock(&mut state);
        }
        assert_eq!(supported_by(&state, upper), shelf);
        let later = state.simulation_tick() + 22 * SECOND;
        advance_to(&mut state, later);
    }
    let pilot = spaceling(&state);
    assert_eq!(
        pilot.shelter.protection(shelf, Some(upper)),
        Protection::Proven
    );
    let flights = pilot.flights;
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let mut wet = 0;
    let mut back = 0;
    let mut landings = Vec::new();
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        // The launch decision precedes the last tick of contact.
        if pilot
            .perch
            .is_some_and(|b| b.wet_boot(rain, pilot.feet, pilot.angle))
        {
            assert_eq!(suit.support.unwrap().collider.entity, perch());
            assert_eq!(state.reading().unwrap().hour(), 6);
            wet += 1;
        }
        if pilot.phase == Phase::Sheltering {
            let foot = suit.support.unwrap().collider.entity;
            if landings.last() != Some(&foot) {
                landings.push(foot);
            }
            back += u64::from(foot == upper.entity);
        }
        advance_clock(&mut state);
    }
    assert_eq!(landings, [step.entity, perch(), upper.entity]);
    assert_eq!(spaceling(&state).flights, flights + 3);
    assert_eq!(wet, SECOND);
    assert!(back > 44 * SECOND);
    assert_eq!(supported_by(&state, upper), shelf);
}
