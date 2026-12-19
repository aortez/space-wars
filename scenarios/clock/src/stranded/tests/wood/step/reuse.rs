//! A second storm after the builder has gone exploring.
use super::*;

mod backup;
mod brace;
mod relocate;
mod repair;

fn trip(state: &ClockState) -> ClockWoodTrip {
    spaceling(state).diagnostics().wood_trip.unwrap()
}

fn standing_on(state: &ClockState, wood: BodyId) -> Block {
    assert_eq!(trip(state).stage, Stage::Delivered);
    supported_by(state, wood)
}

fn supported_by(state: &ClockState, wood: BodyId) -> Block {
    let pilot = spaceling(state);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, perch(), wood));
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(suit.support.unwrap().collider.entity, wood.entity);
    no_hand_joint(state);
    pilot.perch.unwrap()
}

/// Whole shower and drain, with actual support on the delivered step.
fn shower(state: &mut ClockState, wood: BodyId, amount: ClockRainAmount) -> u64 {
    state.config.rain_amount = amount;
    start(state, ClockEventKind::Rain);
    let mut wet = 0;
    let mut aboard = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if suit
            .support
            .is_some_and(|s| s.collider.entity == wood.entity)
        {
            aboard += 1;
        }
        if pilot
            .perch
            .is_some_and(|b| b.wet_boot(rain, pilot.feet, pilot.angle))
        {
            wet += 1;
        }
        tick(state);
    }
    // Getting out of the rain by losing the pilot or the wood doesn't count.
    assert!(aboard > 45 * SECOND);
    standing_on(state, wood);
    wet
}

fn build_fixed(mut state: ClockState) -> (ClockState, Block, BodyId) {
    drop_tree(&mut state, tick);
    finish_delivery(state, 35 * SECOND)
}

fn finish_delivery(mut state: ClockState, remaining: u64) -> (ClockState, Block, BodyId) {
    let first = until_trip(&mut state, Stage::Delivered, remaining);
    let wood = BodyId::new(PhysicsId::new(first.entity), BodyRole::PRIMARY);
    let site = standing_on(&state, wood);
    (state, site, wood)
}

// On the fixed 12:32 clock, the last 2 is low enough for the first
// delivery and the 3 has room above it for a second one.
fn build_below_three() -> (ClockState, Block, BodyId) {
    // Let the digits change during the fight, then hold 12:32 for the build.
    let mut state = first_shower_after(
        16. / 9.,
        6889,
        [12, 31, 30],
        |state| {
            if state.event_kind() == Some(ClockEventKind::Tanks) {
                advance_clock(state);
            } else {
                tick(state);
            }
        },
        144,
    );
    for _ in 0..159 {
        tick(&mut state);
    }
    drop_tree(&mut state, tick);

    // A sideways gust carries the pilot past a tumbling bar. Let it
    // land, survey the wood and make both trips under its own power.
    const GUST: u64 = 5 * SECOND / 2;
    for _ in 0..GUST {
        tick(&mut state);
    }
    let body = spaceling(&state).spaceling.body();
    let world = state.arena.world_mut().unwrap();
    let mass = world.body_mass(body).unwrap();
    assert!(world.apply_impulse(body, Vec2::X * (mass * 4.2), true));
    let built = finish_delivery(state, 35 * SECOND - GUST);
    assert_eq!(built.1.key, [3, 2, 0]);
    built
}

struct TwoSteps {
    state: ClockState,
    start: u64,
    home: Block,
    step: BodyId,
    upper: BodyId,
    stock: u64,
}

fn two_steps() -> TwoSteps {
    let (mut state, home, step) = build_below_three();
    let start = state.simulation_tick();
    let stock = trip(&state).cut_from.unwrap();
    let mut upper = None;
    // Two lifts on the other digit, followed by a return for one
    // more piece from the log that supplied the original footing.
    for _ in 0..2 {
        let lift = until_trip(&mut state, Stage::Carrying, 20 * SECOND);
        let wood = BodyId::new(PhysicsId::new(lift.entity), BodyRole::PRIMARY);
        assert_eq!(*upper.get_or_insert(wood), wood);
        until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    }
    let upper = upper.unwrap();
    let shelf = standing_on(&state, upper);
    assert!(shelf.feet.y > home.feet.y);
    TwoSteps {
        state,
        start,
        home,
        step,
        upper,
        stock,
    }
}

fn away_seed(seed: u64, reading: [u8; 3]) -> (ClockState, Block, BodyId) {
    let (mut state, wood) = stand_on_step_seed(seed, reading);
    let block = spaceling(&state).place.block().unwrap();
    for _ in 0..4 {
        until_phase(&mut state, Phase::Flying, 76 * SECOND);
        until_phase(&mut state, Phase::Standing, flight::TRIP_TICKS);
        if spaceling(&state).feet.y > block.feet.y + 30. {
            break;
        }
    }
    let pilot = spaceling(&state);
    assert_ne!(pilot.perch, Some(block));
    assert!(pilot.feet.y > block.feet.y + 30.);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, block.ledge(), wood));
    assert!(!ledges::supports(world, perch(), wood));
    (state, block, wood)
}

fn away() -> (ClockState, Block, BodyId) {
    away_seed(9715, [11, 22, 50])
}

#[test]
fn another_minute_and_another_shower_bring_the_pilot_back_to_the_same_piece() {
    let (mut state, block, wood) = away();
    let flights = spaceling(&state).flights;
    read(&mut state, [11, 29, 0]);
    assert!(blocks_of(&state).contains(&block));
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(spaceling(&state).place.block(), Some(block));
    until_phase(&mut state, Phase::Sheltering, 2 * flight::TRIP_TICKS);
    let arrived = spaceling(&state).flights;
    assert!(arrived > flights);
    for _ in 0..=crate::rain::rain_ticks(spaceling(&state).layout) {
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            break;
        };
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.flights, arrived);
        assert_eq!(pilot.perch, Some(block));
        assert!(!world.contains_entity(block.ledge()));
        assert!(ledges::supports(world, perch(), wood));
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(suit.support.unwrap().collider.entity, wood.entity);
        assert!(!block.wet_boot(rain, pilot.feet, pilot.angle));
        tick(&mut state);
    }
    assert!(state.event_kind().is_none());
}

#[test]
fn the_step_outlives_the_visit_but_not_a_new_glyph_at_the_same_coordinates() {
    let (mut state, block, wood) = away();
    spaceling_mut(&mut state).skip(STAY_TICKS);
    read(&mut state, [11, 29, 59]);
    for _ in 0..=BEAM_UP_TICKS {
        tick(&mut state);
    }
    assert!(state.stranded.spaceling.is_none());
    assert!(!state.arena.holds(Owner::Stranded));
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, block.ledge(), wood));
    let before = world.motion(wood).unwrap();
    // Both 2 and 3 have the same bottom row. The cell there is new.
    read(&mut state, [11, 30, 0]);
    let replacement = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == block.key)
        .unwrap();
    assert_ne!(replacement.surface, block.surface);
    assert_eq!(replacement.feet, block.feet);
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(block.ledge()));
    assert_eq!(world.motion(wood), Some(before));
    // Turning back cannot revive the original surface, even while paused.
    read(&mut state, [11, 28, 50]);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(world.motion(wood).unwrap().position.y < block.feet.y - 5.);
}

#[test]
fn two_changes_make_a_digit_less_attractive_even_when_the_old_number_returns() {
    let (mut state, wood) = stand_on_step();
    let original = spaceling(&state).perch.unwrap();
    let rank = |s: &ClockState| {
        let ledge = blocks_of(s)
            .into_iter()
            .find(|b| b.key == original.key)
            .unwrap();
        spaceling(s).shelter.build_preference(ledge, wood)
    };
    let steady = rank(&state);
    read(&mut state, [11, 38, 50]);
    assert_eq!(rank(&state), steady);
    read(&mut state, [11, 28, 50]);
    assert!(rank(&state) < steady);
}

#[test]
fn an_impact_during_the_return_diverts_the_pilot_instead_of_chasing_falling_wood() {
    let (mut state, block, wood) = away();
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    assert_eq!(spaceling(&state).place.block(), Some(block));
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(wood, Vec2::new(9., 1.), 2., true));
    tick(&mut state);
    let pilot = spaceling(&state);
    assert_ne!(pilot.place.block(), Some(block));
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(pilot.place.block().unwrap().covered);
    assert!(!world.contains_entity(block.ledge()));
    assert_ne!(
        pilot
            .spaceling
            .snapshot(world)
            .unwrap()
            .support
            .unwrap()
            .collider
            .entity,
        wood.entity
    );
    assert!(world.motion(wood).unwrap().position.y < block.feet.y - 1.);
}

#[test]
fn rain_between_the_decision_and_launch_keeps_the_pilot_on_the_step() {
    let (mut state, wood) = stand_on_step();
    let site = spaceling(&state).perch;
    until_phase(&mut state, Phase::Flying, 76 * SECOND);
    assert!(!spaceling(&state).flight.unwrap().launched);
    let charge = spaceling(&state).spaceling.energy();
    start(&mut state, ClockEventKind::Rain);
    tick(&mut state);
    let pilot = spaceling(&state);
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert!(pilot.flight.is_none());
    assert_eq!(pilot.phase, Phase::Sheltering);
    assert_eq!(pilot.perch, site);
    assert_eq!(suit.support.unwrap().collider.entity, wood.entity);
    assert_eq!(suit.energy, charge);
}

#[test]
fn changing_the_support_midflight_cancels_the_return_even_between_ticks() {
    let (mut state, block, wood) = away();
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.place.block(), Some(block));
    assert_eq!(pilot.flight.unwrap().step.unwrap().entity, wood.entity);
    let age = pilot.age;
    read(&mut state, [11, 18, 0]);
    let pilot = spaceling(&state);
    assert_eq!(pilot.age, age);
    assert_ne!(pilot.place.block(), Some(block));
    assert_eq!(pilot.flight.unwrap().step, None);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(block.ledge()));
    assert!(world.motion(wood).unwrap().position.y < block.feet.y - 1.);
}

#[test]
fn aquarium_can_supply_the_ledge_and_a_resize_retires_it() {
    let (mut state, block, wood) = away();
    // A duck's visit brings Aquarium's solid face into the shared arena.
    act(&mut state, ClockAction::preview_event(ClockEventKind::Duck));
    assert!(state.duck_visit.is_some());
    start(&mut state, ClockEventKind::Aquarium);
    let face = PhysicsId::new(canonical::AQUARIUM_DIGITS.start);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(world.contains_entity(face));
    assert!(
        ledges::supports(world, face, wood),
        "{:?} at {:?}",
        world.motion(wood),
        block.feet
    );
    assert!(!world.contains_entity(block.ledge()));
    state.finish_event();
    tick(&mut state);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, block.ledge(), wood));
    state.set_aspect_ratio(5. / 3.);
    assert!(state.stranded.ledges.is_empty());
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(block.ledge()));
    assert!(world.contains_body(wood));
}

#[test]
fn a_spider_can_hold_the_wood_through_a_glyph_change_without_reviving_the_old_ledge() {
    let (mut state, block, wood) = away();
    let visit = |state: &mut ClockState| {
        let before = state.arena.world().unwrap().motion(wood);
        act(state, ClockAction::preview_event(ClockEventKind::Spider));
        let world = state.arena.world().unwrap();
        assert!(!world.contains_entity(block.ledge()));
        assert_eq!(world.motion(wood), before);
        tick(state);
        let proxy = state
            .spider
            .as_ref()
            .unwrap()
            .proxy_for(block.surface)
            .unwrap();
        let world = state.arena.world().unwrap();
        assert!(!world.contains_entity(block.ledge()));
        assert!(ledges::supports(world, proxy, wood));
    };
    visit(&mut state);
    assert!(state.remove_spider());
    tick(&mut state);
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        block.ledge(),
        wood
    ));

    visit(&mut state);
    read(&mut state, [11, 30, 0]);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let replacement = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == block.key)
        .unwrap();
    assert_ne!(replacement.surface, block.surface);
    let proxy = state
        .spider
        .as_ref()
        .unwrap()
        .proxy_for(replacement.surface)
        .unwrap();
    assert!(ledges::supports(state.arena.world().unwrap(), proxy, wood));
    assert!(state.stranded.ledges.is_empty());
    assert!(state.remove_spider());
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(!world.contains_entity(block.ledge()));
    assert!(world.motion(wood).unwrap().position.y < block.feet.y - 5.);
}

fn build_on_running_clock(reading: [u8; 3]) -> (ClockState, Block, BodyId) {
    build_with_seed(9715, reading)
}

fn build_with_seed(seed: u64, reading: [u8; 3]) -> (ClockState, Block, BodyId) {
    build_after_shower(first_shower_with_seed(
        16. / 9.,
        seed,
        reading,
        advance_clock,
    ))
}

fn build_after_shower(mut state: ClockState) -> (ClockState, Block, BodyId) {
    drop_tree(&mut state, advance_clock);
    let (site, wood) = (0..35 * SECOND)
        .find_map(|_| {
            advance_clock(&mut state);
            let pilot = spaceling(&state);
            let trip = pilot
                .diagnostics()
                .wood_trip
                .filter(|trip| trip.stage == Stage::Delivered)?;
            Some((
                pilot.place.block()?,
                BodyId::new(PhysicsId::new(trip.entity), BodyRole::PRIMARY),
            ))
        })
        .expect("the first delivery");
    (state, site, wood)
}

#[test]
fn a_fresh_cut_still_needs_a_destination_on_the_exposed_side() {
    let mut start = first_shower_after(16. / 9., 9715, [0, 49, 20], advance_clock, 102);
    // A short lull leaves a log to cut instead of a ready-made step.
    for _ in 0..5 {
        advance_clock(&mut start);
    }
    let (state, site, wood) = build_after_shower(start);
    let first = trip(&state);
    assert!(first.cut_from.is_some());
    assert!(first.goal_milli > first.from_milli);
    assert_eq!(site.key, [2, 4, 4]);
    assert_eq!(standing_on(&state, wood), site);
}

#[test]
fn the_pilot_returns_from_the_far_bank_then_loses_the_step_at_half_past() {
    let (mut state, site, wood) = build_after_shower(first_shower_after(
        16. / 9.,
        63484,
        [3, 24, 0],
        advance_clock,
        120,
    ));
    assert_eq!(site.key, [2, 2, 0]);
    // Catch the pilot on the far bank while the step is still in range, then
    // set the reading to 3:29:08 (keeping digit 2 intact) so the shower spans
    // half-past.
    for _ in 0..190 * SECOND {
        advance_clock(&mut state);
    }
    read(&mut state, [3, 29, 8]);
    let pilot = spaceling(&state);
    assert_eq!(state.reading().unwrap().minute(), 29);
    assert!(pilot.feet.x < site.feet.x - 40.);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, site.ledge(), wood));
    assert!((world.body_mass(wood).unwrap() - 0.0375).abs() < 1e-5);
    start(&mut state, ClockEventKind::Rain);
    let mut aboard = 0;
    for _ in 0..crate::rain::rain_ticks(spaceling(&state).layout) {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        if pilot.phase != Phase::Sheltering {
            continue;
        }
        if state.reading().unwrap().minute() == 29 {
            assert_eq!(pilot.perch, Some(site));
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("expected rain")
            };
            assert!(!site.wet_boot(rain, pilot.feet, pilot.angle));
            let support = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
            assert_eq!(support.collider.entity, wood.entity);
            aboard += 1;
        } else {
            assert!(aboard > 30 * SECOND);
            assert_ne!(pilot.perch.unwrap().surface, site.surface);
            assert!(world.motion(wood).unwrap().position.y < site.feet.y - 1.);
            return;
        }
    }
    panic!("did not find a new roof");
}

#[test]
fn a_roof_that_worked_can_beat_a_step_after_two_floods() {
    use engine_rapier::spaceling::shelter::Protection;

    let mut state = first_shower_with_seed(16. / 9., 191794, [19, 5, 50], tick);
    let roof = spaceling(&state).perch.unwrap();
    assert_eq!(
        spaceling(&state).shelter.protection(roof, None),
        Protection::Proven
    );
    drop_tree(&mut state, tick);
    let delivery = until_trip(&mut state, Stage::Delivered, 35 * SECOND);
    let site = spaceling(&state).perch.unwrap();
    let wood = BodyId::new(PhysicsId::new(delivery.entity), BodyRole::PRIMARY);
    let storm = |s: &mut ClockState| {
        for _ in 0..81 * SECOND {
            tick(s);
        }
        start(s, ClockEventKind::Rain);
    };
    state.config.rain_amount = ClockRainAmount::Heavy;
    for outcome in [Protection::Exposed, Protection::RepeatedlyExposed] {
        storm(&mut state);
        let pilot = spaceling(&state);
        assert_eq!(pilot.flight.unwrap().step.unwrap().entity, wood.entity);
        while state.event_kind().is_some() {
            tick(&mut state);
        }
        assert_eq!(
            spaceling(&state).shelter.protection(site, Some(wood)),
            outcome
        );
    }
    storm(&mut state);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, site.ledge(), wood));
    assert_eq!(pilot.flight.unwrap().step, None);
    assert_eq!(pilot.place.block(), Some(roof));
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert_eq!(spaceling(&state).perch, Some(roof));

    // The unattended step washes away. This roof leaks too, so
    // the pilot moves to the other side of the same digit.
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    assert!(!ledges::supports(
        state.arena.world().unwrap(),
        site.ledge(),
        wood
    ));
    let pilot = spaceling(&state);
    assert_eq!(pilot.shelter.protection(roof, None), Protection::Exposed);
    let next = pilot.perch.unwrap();
    assert_ne!(next, roof);
    assert_eq!(next.key[0], roof.key[0]);

    // A light shower proves the new roof before the next outing.
    // Searching for the lost, twice-flooded step would cost shelter time.
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.shelter.protection(next, None), Protection::Proven);
    assert_eq!(
        pilot.shelter.protection(site, Some(wood)),
        Protection::RepeatedlyExposed
    );
    assert_eq!(trip(&state), delivery);
    storm(&mut state);
    assert_eq!(trip(&state), delivery);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert!(spaceling(&state).perch.unwrap().covered);
}
