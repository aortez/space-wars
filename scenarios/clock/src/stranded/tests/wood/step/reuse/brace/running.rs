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

#[test]
fn the_builder_takes_off_as_the_braced_step_loses_its_digit_at_six() {
    let Build {
        mut state,
        home,
        step,
        upper,
        cleat,
        ..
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
