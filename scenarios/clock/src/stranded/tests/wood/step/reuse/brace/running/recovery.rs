//! Lose the anchor at six and follow the pilot through later storms.
use super::*;

/// The pilot must launch as the step loses its digit at six.
fn lost_at_six() -> Build {
    let Build {
        mut state,
        home,
        step,
        upper,
        cleat,
        start: built,
    } = tight_ledge(76 * SECOND);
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
    let overhead = state.simulation_tick() + 1455;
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
    // Give the falling pair a small sideways drift with the drain.
    // Equal changes in velocity leave the seam and rotation alone.
    {
        let world = state.arena.world_mut().unwrap();
        for wood in [step, cleat] {
            let mass = world.body_mass(wood).unwrap();
            assert!(world.apply_impulse(wood, Vec2::X * (mass * 4.0), true));
        }
    }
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
    let flood = state.simulation_tick() + 62 * SECOND;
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
    let next = state.simulation_tick() + 74 * SECOND;
    advance_to(&mut state, next);
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    assert_ne!(spaceling(&state).perch, Some(restored));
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
    assert!(dry >= 55 * SECOND);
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
    } = tight_ledge(4876);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    // Catch the boarding decision itself. Walking can change the
    // charge on arrival and how long the pilot rests before takeoff.
    for _ in 0..100 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state).boarding().is_some() {
            break;
        }
    }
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
    } = tight_ledge(90 * SECOND);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let next = state.simulation_tick() + 2000;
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

// A bouncing board can briefly lose contact even in the sheltering
// phase. Count only balanced ticks with the right wood underfoot.
fn sheltered_on(state: &ClockState, wood: BodyId) -> bool {
    let pilot = spaceling(state);
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    pilot.phase == Phase::Sheltering
        && suit.balance == SpacelingBalance::Balanced
        && suit
            .support
            .is_some_and(|s| s.collider.entity == wood.entity)
}

#[test]
fn rising_water_on_the_recovered_step_can_outweigh_an_earlier_failure_upstairs() {
    let Build {
        mut state,
        step,
        upper,
        cleat,
        start: built,
        ..
    } = tight_ledge(81 * SECOND);
    let high = standing_on(&state, upper);
    advance_to(&mut state, built + 150 * SECOND);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    // Catch the pilot on the way down for the block, before pickup.
    let later = state.simulation_tick() + 1600;
    advance_to(&mut state, later);
    let pilot = spaceling(&state);
    assert_eq!(trip(&state).stage, Stage::Approaching);
    assert_eq!(trip(&state).entity, cleat.entity.value());
    assert_eq!(pilot.phase, Phase::Flying);
    assert_eq!(
        pilot.shelter.protection(high, Some(upper)),
        Protection::Exposed
    );
    let restored = pilot.shelter.steps().find(|(id, _)| *id == step).unwrap().1;
    assert!(!restored.braced(state.arena.world().unwrap(), step));

    // The second trip is cut short. The upper step failed last time,
    // so hold the loose step down in the light rain.
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert_eq!(supported_by(&state, step), restored);
    let later = state.simulation_tick() + 2000;
    advance_to(&mut state, later);
    state.config.rain_amount = ClockRainAmount::Medium;
    start(&mut state, ClockEventKind::Rain);
    let mut wet = 0;
    let mut dry_above = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        // The pilot orders the crossing on the last wet tick, while
        // the step still supports its boots.
        if pilot
            .perch
            .is_some_and(|site| site.wet_boot(rain, pilot.feet, pilot.angle))
        {
            assert_eq!(supported_by(&state, step), restored);
            // The completed storms alone would still leave it here.
            assert!(!pilot.shelter.compare_steps(upper, step).is_gt());
            wet += 1;
        } else if pilot.perch == Some(high) && sheltered_on(&state, upper) {
            dry_above += 1;
        }
        advance_clock(&mut state);
    }
    assert_eq!(wet, SECOND);
    assert!(dry_above > 47 * SECOND);
    assert_eq!(supported_by(&state, upper), high);
}

fn lift_after_rain(wait: u64, rain: ClockRainAmount) -> Build {
    let mut build = tight_ledge(81 * SECOND);
    let state = &mut build.state;
    advance_to(state, build.start + wait);
    state.config.rain_amount = rain;
    start(state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(state);
    }
    for _ in 0..120 * SECOND {
        advance_clock(state);
        if trip(state).stage == Stage::Carrying {
            break;
        }
    }
    let pilot = spaceling(state);
    let world = state.arena.world().unwrap();
    assert_eq!(trip(state).stage, Stage::Carrying);
    assert_eq!(
        pilot.spaceling.grip(world).unwrap().collider.entity,
        build.step.entity
    );
    assert!(!world.contains_joint(ledges::seam(build.step)));
    build
}

#[test]
fn a_storm_at_takeoff_costs_the_step_but_keeps_the_upper_refuge() {
    let Build {
        mut state,
        upper,
        cleat,
        ..
    } = lift_after_rain(5200, ClockRainAmount::Heavy);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let foot = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
    assert_eq!(foot.collider.entity, cleat.entity);
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    no_hand_joint(&state);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    supported_by(&state, upper);
}

fn shelter_after_lift(next: ClockRainAmount) -> u64 {
    let Build {
        mut state,
        step,
        upper,
        ..
    } = lift_after_rain(5200, ClockRainAmount::Medium);
    let landing = spaceling(&state).place.block().unwrap();
    for _ in 0..8 * SECOND {
        let pilot = spaceling(&state);
        if pilot.feet.y > landing.feet.y
            && (pilot.feet.x - landing.feet.x).abs() < pilot.spaceling.spec().radius
        {
            break;
        }
        advance_clock(&mut state);
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Flying);
    assert!(pilot.feet.y > landing.feet.y);
    assert!((pilot.feet.x - landing.feet.x).abs() < pilot.spaceling.spec().radius);
    let (mut aboard, mut wet, mut dry_above) = (0, 0, 0);
    state.schedule.event_id = 26;
    state.config.rain_amount = next;
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Carrying);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        assert_ne!(trip(&state).stage, Stage::Abandoned);
        if pilot.salvaged(step) && pilot.phase == Phase::Sheltering && pilot.perch == Some(landing)
        {
            assert_eq!(supported_by(&state, step), landing);
            aboard += 1;
        }
        if pilot
            .perch
            .is_some_and(|b| b.wet_boot(rain, pilot.feet, pilot.angle))
        {
            assert!(sheltered_on(&state, upper));
            wet += 1;
        } else if sheltered_on(&state, upper) {
            dry_above += 1;
        }
        advance_clock(&mut state);
    }
    // A real landing on the recovered wood, then an early return
    // before the unoccupied upper step can float away.
    assert!(aboard >= STAND_TICKS);
    assert!(dry_above > 50 * SECOND);
    supported_by(&state, upper);
    wet
}

#[test]
fn a_storm_over_the_lip_allows_a_delivery_before_guarding_the_proven_step() {
    // The heavy downpour misses the pilot. In medium rain a single
    // wave reaches the upper step after the pilot is already safe.
    assert_eq!(shelter_after_lift(ClockRainAmount::Heavy), 0);
    assert!(shelter_after_lift(ClockRainAmount::Medium) <= 72);
}
