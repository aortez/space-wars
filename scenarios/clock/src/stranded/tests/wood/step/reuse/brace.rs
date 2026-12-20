//! The pilot chooses all three trips. Compare the same visit with
//! one or both connections released just before the first downpour.
use super::*;
use engine_rapier::spaceling::shelter::Protection;

mod running;
mod salvage;

struct Build {
    state: ClockState,
    start: u64,
    home: Block,
    step: BodyId,
    cleat: BodyId,
    upper: BodyId,
}

fn fittings(state: &ClockState) -> usize {
    state
        .stranded
        .fastenings(state.arena.world().unwrap(), &state.grove)
        .count()
}

fn fitting() -> Build {
    let TwoSteps {
        mut state,
        start,
        home,
        step,
        upper,
        stock,
    } = two_steps();
    let shelf = standing_on(&state, upper);
    let cutting = until_trip(&mut state, Stage::Cutting, 20 * SECOND);
    assert_eq!(cutting.entity, stock);
    let lift = until_trip(&mut state, Stage::Carrying, 3 * SECOND);
    let cleat = BodyId::new(PhysicsId::new(lift.entity), BodyRole::PRIMARY);
    assert_eq!(lift.step_on, Some(home.key));
    assert_eq!(lift.cut_from, Some(stock));
    assert_ne!(cleat, step);
    assert_ne!(cleat, upper);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    assert_eq!(
        pilot.spaceling.grip(world).unwrap().collider.entity,
        cleat.entity
    );
    assert!(world.body_mass(cleat).unwrap() < world.body_mass(step).unwrap());
    assert!(ledges::supports(world, home.ledge(), step));
    assert!(ledges::supports(world, shelf.ledge(), upper));
    until_trip(&mut state, Stage::Fitting, 12 * SECOND);
    assert_eq!(supported_by(&state, cleat), home);
    assert_eq!(spaceling(&state).shelter.steps().len(), 2);
    assert!(!spaceling(&state).shelter.knows_step(cleat, home));
    for _ in 1..SECOND {
        assert!(spaceling(&state).hand().is_some());
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Fitting);
    assert_eq!(fittings(&state), 0);
    Build {
        state,
        start,
        home,
        step,
        cleat,
        upper,
    }
}

fn braced() -> Build {
    braced_at(81 * SECOND)
}

fn braced_at(wait: u64) -> Build {
    let mut build = fitting();
    let Build {
        ref mut state,
        start,
        home,
        step,
        cleat,
        upper,
    } = build;
    tick(state);
    assert_eq!(trip(state).stage, Stage::Delivered);
    assert_eq!(supported_by(state, cleat), home);
    assert!(spaceling(state).hand().is_none());
    let world = state.arena.world().unwrap();
    assert!(home.braced(world, step));
    let peg = world.connection(home.anchor()).unwrap();
    assert_eq!(peg.root_body.entity, home.ledge());
    assert_eq!(peg.body, cleat);
    assert_eq!(fittings(state), 2);
    // The visiting perch owns the only collision shape at this cell.
    assert!(
        world
            .collider_body(ColliderId::new(home.ledge(), ColliderRole::PRIMARY, 0))
            .is_none()
    );
    while state.simulation_tick() < start + wait {
        tick(state);
    }
    assert_ne!(standing_on(state, upper), home);
    assert_eq!(trip(state).entity, upper.entity.value());
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, home.ledge(), step));
    // The anchor disables collision response for its own pair.
    // Verify where the load actually goes after the perch moves on.
    let anchor = world.connection(home.anchor()).unwrap();
    assert_eq!(anchor.body, cleat);
    assert!(anchor.load.utilization > 0.);
    assert!(home.overlaps(world, cleat, spaceling(state).layout.pitch));
    assert_eq!(
        world.collider_body(ColliderId::new(home.ledge(), ColliderRole::PRIMARY, 0)),
        Some(anchor.root_body)
    );
    assert_eq!(world.body_kind(step), Some(BodyKind::Dynamic));
    assert_eq!(world.body_kind(cleat), Some(BodyKind::Dynamic));
    assert!(home.braced(world, step));
    build
}

#[test]
fn landing_beside_the_upper_step_can_end_a_blocked_flight_to_the_floor() {
    let Build {
        mut state, upper, ..
    } = braced();
    let shelf = standing_on(&state, upper);

    // Fly to the top of this column, then aim for the floor straight
    // below. The pilot must handle the obstruction on its own.
    let high = blocks_of(&state)
        .into_iter()
        .find(|b| b.key[..2] == shelf.key[..2] && b.feet.y > shelf.feet.y)
        .unwrap();
    send(&mut state, Place::Block(high));
    let floor = Vec2::new(shelf.feet.x, spaceling(&state).layout.floor_y);
    spaceling_mut(&mut state).fly(Place::Floor(floor));
    let pilot = spaceling(&state);
    assert!(matches!(pilot.place, Place::Floor(_)));
    assert_eq!(pilot.phase, Phase::Flying);

    // A persistent wood ledge can block a dive. At the deadline
    // the pilot is already standing safely beside its other board.
    let mut caught = false;
    for _ in 0..=flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        caught |= suit
            .support
            .is_some_and(|s| s.collider.entity == shelf.ledge());
        if pilot.phase != Phase::Flying {
            break;
        }
    }
    assert!(caught);
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    assert_eq!(spaceling(&state).place, Place::Block(shelf));
    tick(&mut state);
    let pilot = spaceling(&state);
    assert_eq!(pilot.perch, Some(shelf));
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, perch(), upper));
    assert!(!world.contains_entity(shelf.ledge()));
}

#[test]
fn movement_at_the_first_step_cancels_the_cut_before_it_spends_the_log() {
    let TwoSteps {
        mut state,
        step,
        stock,
        ..
    } = two_steps();
    until_trip(&mut state, Stage::Cutting, 20 * SECOND);
    let log = BodyId::new(PhysicsId::new(stock), BodyRole::PRIMARY);
    let mass = state.arena.world().unwrap().body_mass(log).unwrap();
    for _ in 1..SECOND {
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Cutting);
    assert!(
        state
            .arena
            .world_mut()
            .unwrap()
            .apply_impulse(step, Vec2::Y * 0.25, true)
    );
    tick(&mut state);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert_eq!(state.arena.world().unwrap().body_mass(log), Some(mass));
    assert_eq!(
        state.grove.iter().map(|g| g.offcuts().len()).sum::<usize>(),
        2
    );
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
}

#[test]
fn rain_on_the_last_tick_of_fitting_leaves_two_loose_pieces() {
    let Build {
        mut state,
        home,
        step,
        cleat,
        upper,
        ..
    } = fitting();
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(world.contains_body(step) && world.contains_body(cleat));
    assert_eq!(fittings(&state), 0);
    assert!(spaceling(&state).shelter.knows_step(step, home));
    assert!(!spaceling(&state).shelter.knows_step(cleat, home));

    // The interrupted job still leaves the pilot on the cleat.
    // Leave the loose wood and get back to the higher step.
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        if pilot.phase == Phase::Sheltering {
            assert_ne!(supported_by(&state, upper), home);
            assert_eq!(fittings(&state), 0);
            return;
        }
    }
    panic!("did not get back upstairs after the interruption");
}

#[test]
fn the_joint_survives_the_builders_departure_but_loses_its_anchor_with_the_cell() {
    let Build {
        mut state,
        home,
        step,
        cleat,
        ..
    } = braced();
    spaceling_mut(&mut state).skip(STAY_TICKS);
    read(&mut state, [12, 42, 50]);
    for _ in 0..=BEAM_UP_TICKS {
        tick(&mut state);
    }
    assert!(state.stranded.spaceling.is_none());
    assert!(home.braced(state.arena.world().unwrap(), step));
    let poses =
        |s: &ClockState| [step, cleat].map(|id| s.arena.world().unwrap().motion(id).unwrap());
    let before = poses(&state);
    read(&mut state, [12, 43, 0]);
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(home.ledge()));
    assert!(!world.contains_joint(home.anchor()));
    assert!(world.contains_joint(ledges::seam(step)));
    assert_eq!(fittings(&state), 1);
    assert_eq!(poses(&state), before);
    read(&mut state, [12, 42, 50]);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    assert!(!home.braced(state.arena.world().unwrap(), step));
    assert!(
        poses(&state)
            .iter()
            .all(|m| m.position.y < home.feet.y - 5.)
    );
}

#[test]
fn aquarium_borrows_the_cell_without_doubling_the_floor_or_losing_the_brace() {
    let Build {
        mut state,
        home,
        step,
        ..
    } = braced();
    spaceling_mut(&mut state).skip(STAY_TICKS);
    for _ in 0..=BEAM_UP_TICKS {
        tick(&mut state);
    }
    let square = ColliderId::new(home.ledge(), ColliderRole::PRIMARY, 0);
    act(&mut state, ClockAction::preview_event(ClockEventKind::Duck));
    start(&mut state, ClockEventKind::Aquarium);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    let face = PhysicsId::new(canonical::AQUARIUM_DIGITS.start);
    assert!(ledges::supports(world, face, step));
    assert!(world.collider_body(square).is_none());
    assert!(home.braced(world, step));
    state.finish_event();
    tick(&mut state);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, home.ledge(), step));
    assert!(home.braced(world, step));
    state.set_aspect_ratio(5. / 3.);
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(home.ledge()));
    assert!(!world.contains_joint(home.anchor()));
    assert!(world.contains_body(step));
}

#[test]
fn each_joint_is_necessary_to_retain_the_unoccupied_step_in_medium_rain() {
    for release_foot in [true, false] {
        let Build {
            mut state,
            home,
            step,
            upper,
            ..
        } = braced();
        let joint = if release_foot {
            home.anchor()
        } else {
            ledges::seam(step)
        };
        assert!(state.arena.world_mut().unwrap().remove_connection(joint));
        assert_eq!(fittings(&state), 1);
        assert!(!home.braced(state.arena.world().unwrap(), step));
        assert!(shower(&mut state, upper, ClockRainAmount::Medium) < 9 * SECOND);
        assert!(!home.overlaps(
            state.arena.world().unwrap(),
            step,
            spaceling(&state).layout.pitch
        ));
    }
}

struct Visit {
    upstairs_wet: u64,
    original_support: u64,
    wet: u64,
    dry: u64,
}

fn return_after_flood(attached: bool) -> Visit {
    let Build {
        mut state,
        home,
        step,
        upper,
        ..
    } = braced();
    let world = state.arena.world_mut().unwrap();
    let origin = world.motion(step).unwrap().position;
    if !attached {
        assert!(world.remove_connection(home.anchor()));
        assert!(world.remove_connection(ledges::seam(step)));
    }
    let shelf = standing_on(&state, upper);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut loaded = false;
    let mut upstairs_wet = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        assert_eq!(supported_by(&state, upper), shelf);
        let pilot = spaceling(&state);
        upstairs_wet += u64::from(shelf.wet_boot(rain, pilot.feet, pilot.angle));
        if attached {
            let world = state.arena.world().unwrap();
            let load = |id| world.connection(id).unwrap().load.utilization;
            loaded |= load(home.anchor()) > 0.05 && load(ledges::seam(step)) > 0.05;
            assert!(home.braced(world, step));
            assert!(world.motion(step).unwrap().position.distance_to(origin) < 0.04);
        }
        tick(&mut state);
    }
    assert_eq!(loaded, attached);
    assert_eq!(
        ledges::supports(state.arena.world().unwrap(), home.ledge(), step),
        attached
    );
    // Neither a measured flood nor a strong joint proves dry boots.
    assert_eq!(
        spaceling(&state).shelter.protection(home, Some(step)),
        Protection::Untested
    );

    // While out exploring, change the tens digit, removing the upper
    // shelter. Leave the actual cell supporting the first step alone.
    for _ in 0..1770 {
        tick(&mut state);
    }
    read(&mut state, [12, 42, 50]);
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    assert!(!spaceling(&state).shelter.knows_step(upper, shelf));
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let (mut wet, mut dry, mut original_support) = (0, 0, 0);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        original_support += u64::from(
            suit.support
                .is_some_and(|s| s.collider.entity == step.entity),
        );
        if let Some(site) = pilot.perch {
            let soaked = site.wet_boot(rain, pilot.feet, pilot.angle);
            wet += u64::from(soaked);
            if !soaked
                && site.covered
                && suit.balance == SpacelingBalance::Balanced
                && suit.support.is_some_and(|s| {
                    s.collider.entity == perch()
                        || pilot.supporting_step(world, site, s.collider).is_some()
                })
            {
                dry += 1;
            }
        }
        tick(&mut state);
    }
    if attached {
        assert_eq!(supported_by(&state, step), home);
        let world = state.arena.world_mut().unwrap();
        assert!(home.braced(world, step));
        // Probe reach only after measuring the autonomous return.
        let pilot = state.stranded.spaceling.as_mut().unwrap();
        let target = ColliderId::new(step.entity, ColliderRole::PRIMARY, 0);
        assert!(pilot.spaceling.try_grip(world, target, pilot.facing));
        assert!(pilot.spaceling.release_grip(world));
    }
    Visit {
        upstairs_wet,
        original_support,
        wet,
        dry,
    }
}

#[test]
fn the_builder_can_return_after_the_downpour_when_the_higher_digit_changes() {
    let with = return_after_flood(true);
    let without = return_after_flood(false);
    assert!(with.upstairs_wet < 16 * SECOND);
    assert!(with.upstairs_wet <= without.upstairs_wet + SECOND);
    assert!(with.original_support > 55 * SECOND);
    assert_eq!(without.original_support, 0);
    assert!(with.wet < 3 * SECOND && with.wet + 3 * SECOND < without.wet);
    assert!(with.dry > without.dry + 3 * SECOND);
}

#[test]
fn the_original_step_keeps_the_pilot_dry_after_runoff_takes_the_upper_one() {
    use ClockRainAmount::{Heavy, Light, Medium};
    let Build {
        mut state,
        start: delivered,
        home,
        step,
        upper,
        ..
    } = braced();
    // Leave the clock alone. In this schedule from the five-shower
    // visits the pilot is away from both steps in the fourth storm.
    while state.simulation_tick() < delivered + 6545 {
        tick(&mut state);
    }
    let gap = 2789;
    // Catch the pilot away from both steps with too little charge
    // to reach the upper wood. A longer third gap lets it get back.
    for (amount, wait) in [(Heavy, gap), (Medium, gap), (Heavy, 40 * SECOND)] {
        shower(&mut state, upper, amount);
        assert!(home.braced(state.arena.world().unwrap(), step));
        for _ in 0..wait {
            tick(&mut state);
        }
    }

    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(!world.contains_body(upper));
    assert!(home.braced(world, step));
    assert!(ledges::supports(world, home.ledge(), step));

    // A failed search for the missing piece must not prevent a
    // return to the original one, or count as success on that step.
    for _ in 0..gap {
        tick(&mut state);
    }
    assert_eq!(
        spaceling(&state).shelter.protection(home, Some(step)),
        Protection::Untested
    );
    state.config.rain_amount = Light;
    start(&mut state, ClockEventKind::Rain);
    let mut sheltered = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        if let Some(site) = pilot.perch {
            assert!(!site.wet_boot(rain, pilot.feet, pilot.angle));
        }
        if pilot.phase == Phase::Sheltering {
            assert_eq!(supported_by(&state, step), home);
            sheltered += 1;
        }
        tick(&mut state);
    }
    assert!(sheltered > 55 * SECOND);
    assert_eq!(
        spaceling(&state).shelter.protection(home, Some(step)),
        Protection::Proven
    );
}

#[test]
fn a_low_diversion_climbs_while_crossing_to_the_braced_step() {
    let Build {
        mut state,
        home,
        step,
        upper,
        ..
    } = braced();
    shower(&mut state, upper, ClockRainAmount::Heavy);
    for _ in 0..1470 {
        tick(&mut state);
    }
    read(&mut state, [12, 42, 50]);
    // Start rain low over the tree, before the boots touch down.
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    assert!(matches!(spaceling(&state).place, Place::Floor(_)));
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    // A distant bough lies inside the rectangle up to the step.
    // Climbing the entire way first left no charge to brake.
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let approach = home.feet - Vec2::X * 2.2;
    assert!(!pilot.clear_crossing(world, approach));
    let from = pilot.feet;
    let mut climbed_across = false;
    let flights = pilot.flights;
    for _ in 0..flight::TRIP_TICKS {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.flights, flights);
        climbed_across |= pilot.feet.y > from.y
            && pilot.feet.x > from.x + 1.
            && !pilot.clear_crossing(world, approach);
        assert!(suit.energy >= flight::RESERVE);
        assert!(
            suit.support
                .is_none_or(|s| s.collider.entity == step.entity)
        );
        if pilot.phase == Phase::Sheltering {
            assert!(climbed_across);
            assert_eq!(supported_by(&state, step), home);
            return;
        }
        tick(&mut state);
    }
    panic!("failed to reach the step above the tree");
}

#[test]
fn with_two_untested_steps_the_pilots_weight_can_hold_the_loose_one() {
    let Build {
        mut state,
        home,
        step,
        upper,
        start: delivered,
        ..
    } = braced();
    let above = standing_on(&state, upper);
    while state.simulation_tick() < delivered + 7441 {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    assert!(pilot.shelter.compare_steps(step, upper).is_eq());
    assert!(
        pilot.departure_energy(home.feet - pilot.feet)
            < pilot.departure_energy(above.feet - pilot.feet)
    );
    assert_eq!(shower(&mut state, upper, ClockRainAmount::Light), 0);
    for _ in 0..2200 {
        tick(&mut state);
    }
    assert!(shower(&mut state, upper, ClockRainAmount::Medium) < 8 * SECOND);
    assert!(home.braced(state.arena.world().unwrap(), step));
    assert_eq!(supported_by(&state, upper), above);
}

#[test]
fn a_flooded_bare_perch_sends_the_pilot_to_the_step_above_it() {
    let mut build = braced();
    let above = standing_on(&build.state, build.upper);
    // Start on dry stone below an untested refuge. The pilot
    // decides when the runoff is bad enough to leave and where to go.
    let ledge = blocks_of(&build.state)
        .into_iter()
        .find(|b| b.key == [2, 3, 0])
        .unwrap();
    send(&mut build.state, Place::Block(ledge));
    assert_eq!(
        spaceling(&build.state)
            .shelter
            .protection(above, Some(build.upper)),
        Protection::Untested
    );
    leave_flooded_stone(build, above);
}

#[test]
fn an_exposed_step_can_still_beat_bare_stone_in_a_lighter_shower() {
    let mut build = braced();
    let above = standing_on(&build.state, build.upper);
    let state = &mut build.state;
    while state.simulation_tick() < build.start + 81 * SECOND {
        tick(state);
    }
    for amount in [ClockRainAmount::Heavy, ClockRainAmount::Medium] {
        shower(state, build.upper, amount);
        for _ in 0..6 * SECOND {
            tick(state);
        }
    }
    assert_eq!(
        spaceling(state)
            .shelter
            .protection(above, Some(build.upper)),
        Protection::RepeatedlyExposed
    );

    // Send the pilot to inspect bare stone below the upper step.
    // Once there, the pilot decides whether and when to leave it.
    let ledge = blocks_of(state)
        .into_iter()
        .find(|b| b.key == [2, 3, 0])
        .unwrap();
    spaceling_mut(state).fly(Place::Block(ledge));
    for _ in 0..6 * SECOND {
        tick(state);
    }
    assert_eq!(spaceling(state).perch, Some(ledge));
    leave_flooded_stone(build, above);
}

fn leave_flooded_stone(build: Build, above: Block) {
    let Build {
        mut state,
        home,
        step,
        upper,
        ..
    } = build;
    let pilot = spaceling(&state);
    let ledge = pilot.perch.unwrap();
    assert!(ledge.covered && ledge.feet.y < above.feet.y);
    assert_eq!(ledge.key[0], above.key[0]);
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert_eq!(suit.support.unwrap().collider.entity, perch());
    let flights = pilot.flights;
    // Rain starts on dry stone. Wait for real runoff before spending
    // fuel. Once the pilot lands upstairs, verify every remaining tick.
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let (mut wet, mut upstairs) = (0, 0);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        if pilot
            .perch
            .is_some_and(|b| b.wet_boot(rain, pilot.feet, pilot.angle))
        {
            wet += 1;
        }
        if pilot.phase == Phase::Flying {
            assert!(wet >= SECOND / 2);
        }
        if upstairs > 0 || (pilot.phase == Phase::Sheltering && pilot.perch == Some(above)) {
            assert_eq!(supported_by(&state, upper), above);
            upstairs += 1;
        }
        tick(&mut state);
    }
    assert!(upstairs > 40 * SECOND);
    assert!((SECOND / 2..SECOND).contains(&wet));
    assert_eq!(spaceling(&state).flights, flights + 1);
    assert_eq!(supported_by(&state, upper), above);
    assert!(home.braced(state.arena.world().unwrap(), step));
}
