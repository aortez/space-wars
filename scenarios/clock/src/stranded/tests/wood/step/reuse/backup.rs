//! The pilot chooses the work and the destination. For the loose-step
//! tests a nudge keeps the original remnant moving at the survey.
use super::*;
use engine_rapier::spaceling::shelter::Protection;

pub(super) fn advance_to(state: &mut ClockState, tick: u64) {
    assert!(state.simulation_tick() <= tick);
    while state.simulation_tick() < tick {
        advance_clock(state);
    }
}

// Start rain as soon as the fight ends. Half a second after the drain,
// start the tree that supplies a step on the 5 and a spare on the 0.
fn build_on_five() -> (ClockState, Block, BodyId) {
    let mut state = first_shower_after(16. / 9., 9715, [5, 54, 6], advance_clock, 0);
    for _ in 0..SECOND / 2 {
        advance_clock(&mut state);
    }
    let (state, home, first) = build_after_shower(state);
    assert_eq!(standing_on(&state, first).key, [1, 3, 0]);
    (state, home, first)
}

/// At the six-second survey the original log is still moving.
/// This leaves the same pair of loose steps for the flight tests.
fn keep_loose_pair(state: &mut ClockState, stock: u64, advance: fn(&mut ClockState)) {
    let log = BodyId::new(PhysicsId::new(stock), BodyRole::PRIMARY);
    let upper = trip(state);
    for _ in 1..*BLOCK_STAY.start() {
        advance(state);
    }
    assert!(
        state
            .arena
            .world_mut()
            .unwrap()
            .apply_impulse(log, Vec2::Y * 0.25, true)
    );
    advance(state);
    assert_eq!(trip(state), upper);
}

pub(super) fn running_steps((mut state, home, first): (ClockState, Block, BodyId)) -> TwoSteps {
    let delivered = state.simulation_tick();
    let stock = trip(&state).cut_from.unwrap();
    let mut lifts = Vec::new();
    let mut last = Stage::Delivered;
    for _ in 0..40 * SECOND {
        advance_clock(&mut state);
        let job = trip(&state);
        if job.stage == last {
            continue;
        }
        last = job.stage;
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if job.stage == Stage::Carrying {
            let held = pilot.spaceling.grip(world).unwrap().collider.entity;
            assert_ne!(held, first.entity);
            assert_eq!(held.value(), job.entity);
            assert!(ledges::supports(world, home.ledge(), first));
            lifts.push((held, job.step_on.unwrap()));
        }
        if job.stage == Stage::Delivered {
            let piece = BodyId::new(PhysicsId::new(job.entity), BodyRole::PRIMARY);
            let site = standing_on(&state, piece);
            assert_eq!(pilot.shelter.steps().len(), 2);
            if lifts.len() == 2 {
                assert_eq!(lifts[0].0, piece.entity);
                assert_eq!(lifts[1], (piece.entity, site.key));
                assert_eq!(lifts[0].1[0], site.key[0]);
                assert!(lifts[0].1[2] < site.key[2]);
                assert_ne!(site.key[0], home.key[0]);
                assert_eq!(site.key, [0, 0, 3]);
                return TwoSteps {
                    state,
                    home,
                    step: first,
                    start: delivered,
                    upper: piece,
                    stock,
                };
            }
        }
    }
    panic!("no second shelter");
}

fn second_build(first_rain: u64) -> (ClockState, Block, BodyId, Block, BodyId) {
    let TwoSteps {
        mut state,
        home,
        step,
        start,
        upper,
        stock,
    } = running_steps(build_on_five());
    let site = standing_on(&state, upper);
    keep_loose_pair(&mut state, stock, advance_clock);
    advance_to(&mut state, start + first_rain);
    (state, home, step, site, upper)
}

#[test]
fn two_loaded_flights_make_a_drier_refuge_on_another_digit() {
    let (mut state, home, first, site, spare) = second_build(81 * SECOND);
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
    assert_eq!(standing_on(&state, spare), site);
    assert_eq!(
        spaceling(&state).shelter.protection(site, Some(spare)),
        Protection::Untested
    );
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut wet = 0;
    let mut aboard = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        assert_eq!(suit.support.unwrap().collider.entity, spare.entity);
        assert!(suit.navigation_sample(pilot.facing).balanced);
        aboard += 1;
        wet += u64::from(site.wet_boot(rain, pilot.feet, pilot.angle));
        advance_clock(&mut state);
    }
    assert!(aboard > 50 * SECOND);
    // The same downpour caught the pilot for seven seconds on the first step.
    assert!(wet < SECOND);
    assert_eq!(standing_on(&state, spare), site);
    assert!(!ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
}

fn run_showers(state: &mut ClockState, amounts: &[ClockRainAmount], gap: u64) {
    for (i, &amount) in amounts.iter().enumerate() {
        if i > 0 {
            advance_to(state, state.simulation_tick() + gap);
        }
        state.config.rain_amount = amount;
        start(state, ClockEventKind::Rain);
        while state.event_kind().is_some() {
            advance_clock(state);
        }
    }
}

#[test]
fn a_pilot_braking_above_a_dry_panel_finishes_the_landing_before_seeking_shelter() {
    use ClockRainAmount::{Light, Medium};

    let (mut state, ..) = second_build(3649);
    run_showers(&mut state, &[Medium, Light], 5095);
    let drain = state.simulation_tick();
    advance_to(&mut state, drain + 8920);
    let landing = spaceling(&state).place;
    assert!(matches!(landing, Place::Floor(_)));
    start(&mut state, ClockEventKind::Rain);
    let mut braking = false;
    let mut recharged = false;
    for _ in 0..flight::TRIP_TICKS {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if pilot.place == landing && !pilot.reachable(world, landing.feet()) {
            braking = true;
        }
        if suit
            .support
            .is_some_and(|s| state.stranded_view().floor_surface(s.collider))
        {
            recharged |= suit.energy > 0.4;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(braking && recharged);
            assert!(pilot.perch.unwrap().covered);
            return;
        }
        advance_clock(&mut state);
    }
    panic!("no landing after the dive");
}

#[test]
fn turning_back_during_a_dive_needs_a_stop_before_the_second_step() {
    use ClockRainAmount::{Heavy, Light};

    let (mut state, _, _, site, spare) = second_build(5510);
    run_showers(&mut state, &[Heavy, Heavy, Light], 45 * SECOND);
    let drain = state.simulation_tick();
    advance_to(&mut state, drain + 2825);

    // The pilot is flying away from the step and falling fast. The
    // distance alone would tempt it to turn back on its current charge.
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let motion = world.motion(pilot.spaceling.body()).unwrap();
    let offset = site.feet - pilot.feet;
    assert!(offset.x * motion.linear_velocity.x < 0.);
    assert!(motion.linear_velocity.y < -10.);
    assert!(!pilot.reachable(world, site.feet));
    let flights = pilot.flights;
    state.config.rain_amount = Heavy;
    start(&mut state, ClockEventKind::Rain);
    let stop = spaceling(&state).place.block().unwrap();
    assert_ne!(stop, site);
    let mut landed = None;
    let mut recharged = false;
    while state.event_kind().is_some() {
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if pilot.perch == Some(stop) && suit.grounded() {
            let charge = *landed.get_or_insert(suit.energy);
            recharged |= suit.energy > charge + 0.1;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(recharged);
            assert!(suit.energy >= flight::RESERVE);
            assert_eq!(pilot.flights, flights + 2);
            assert_eq!(supported_by(&state, spare), site);
            return;
        }
        advance_clock(&mut state);
    }
    panic!("missed the step on the way back");
}

#[test]
fn losing_the_new_digit_still_leaves_a_route_to_the_first_step() {
    let (mut state, home, first, site, spare) = second_build(81 * SECOND);
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    let record = trip(&state);
    assert_eq!(standing_on(&state, spare), site);
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
    assert_eq!(
        spaceling(&state).shelter.protection(site, Some(spare)),
        Protection::Proven
    );
    // Replace the 0 under the spare, leaving the original 5 intact.
    read(&mut state, [15, 58, 33]);
    assert!(blocks_of(&state).contains(&home));
    assert_eq!(
        spaceling(&state).shelter.steps().collect::<Vec<_>>(),
        [(first, home)]
    );
    assert_eq!(
        spaceling(&state).shelter.protection(site, Some(spare)),
        Protection::Untested
    );
    start(&mut state, ClockEventKind::Rain);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert_eq!(supported_by(&state, first), home);
    assert_eq!(trip(&state), record);
}

#[test]
fn a_shower_during_the_second_cut_sends_the_pilot_home() {
    let (mut state, home, first) = build_on_five();
    let job = until_trip(&mut state, Stage::Cutting, 20 * SECOND);
    assert_ne!(job.entity, first.entity.value());
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert_eq!(supported_by(&state, first), home);
    assert_eq!(trip(&state).entity, job.entity);
}

#[test]
fn an_empty_roof_can_be_the_next_outing_without_another_cut() {
    let mut start_state =
        first_shower_after(16. / 9., 102139, [8, 53, 39], advance_clock, 2 * SECOND);
    for _ in 0..12 {
        advance_clock(&mut start_state);
    }
    let (mut state, home, wood) = build_after_shower(start_state);
    let record = trip(&state);
    for _ in 0..81 * SECOND {
        advance_clock(&mut state);
    }
    let pilot = spaceling(&state);
    let site = pilot.perch.unwrap();
    let world = state.arena.world().unwrap();
    assert_eq!(site.key, [0, 0, 3]);
    assert_ne!(site.key[0], home.key[0]);
    assert_eq!(
        pilot
            .spaceling
            .snapshot(world)
            .unwrap()
            .support
            .unwrap()
            .collider
            .entity,
        perch()
    );
    assert!(ledges::supports(world, home.ledge(), wood));
    assert_eq!(trip(&state), record);
    assert_eq!(pilot.shelter.protection(site, None), Protection::Untested);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut wet = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        assert_eq!(pilot.perch, Some(site));
        wet += u64::from(site.wet_boot(rain, pilot.feet, pilot.angle));
        advance_clock(&mut state);
    }
    assert!(wet < 3 * SECOND);
}

#[test]
fn rain_after_the_second_pickup_can_leave_two_working_steps() {
    let (mut state, home, first) = build_below_three();
    let pickup = until_trip(&mut state, Stage::Carrying, 20 * SECOND);
    let spare = BodyId::new(PhysicsId::new(pickup.entity), BodyRole::PRIMARY);
    assert_ne!(first, spare);
    for _ in 0..2 * SECOND {
        tick(&mut state);
    }
    assert!(spaceling(&state).flight.unwrap().launched);
    // The spare displaces water too. The lower shelf floods long
    // enough to record exposure while both pieces stay in place.
    let wet = shower(&mut state, spare, ClockRainAmount::Light);
    assert!((SECOND / 2..SECOND).contains(&wet));
    let pilot = spaceling(&state);
    assert_eq!(pilot.shelter.steps().len(), 2);
    assert_eq!(trip(&state).step_on, pickup.step_on);
    assert_eq!(
        pilot
            .shelter
            .protection(standing_on(&state, spare), Some(spare)),
        Protection::Exposed
    );
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
}

/// Keep the two loose steps for the return-flight tests. A moving
/// remnant at the time of the survey cannot supply a third delivery.
fn loose_steps(first_rain: u64) -> (ClockState, Block, BodyId) {
    let TwoSteps {
        mut state,
        home,
        step: first,
        start: built,
        stock,
        ..
    } = two_steps();
    let upper = trip(&state);
    keep_loose_pair(&mut state, stock, tick);
    while state.simulation_tick() < built + first_rain {
        tick(&mut state);
    }
    assert_eq!(trip(&state), upper);
    assert_eq!(
        state.grove.iter().map(|g| g.offcuts().len()).sum::<usize>(),
        2
    );
    (state, home, first)
}

#[test]
fn returning_to_the_high_step_from_beside_a_tree_clears_the_branch() {
    use ClockRainAmount::{Heavy, Light};
    let (mut state, _, first) = loose_steps(81 * SECOND);
    let wait = |s: &mut ClockState| {
        for _ in 0..60 * SECOND {
            tick(s);
        }
    };
    let spare = BodyId::new(PhysicsId::new(trip(&state).entity), BodyRole::PRIMARY);
    assert_ne!(first, spare);
    let site = standing_on(&state, spare);
    // The same roof without wood cost over 21 seconds in this visit.
    for _ in 0..3 {
        assert!(shower(&mut state, spare, Heavy) < 16 * SECOND);
        wait(&mut state);
    }
    let pilot = spaceling(&state);
    assert!(matches!(pilot.place, Place::Floor(_)));
    let world = state.arena.world().unwrap();
    let outside = Vec2::new(site.feet.x + 3., site.feet.y);
    assert!(!pilot.clear_crossing(world, outside));
    state.config.rain_amount = Light;
    start(&mut state, ClockEventKind::Rain);
    until_phase(&mut state, Phase::Sheltering, 6 * SECOND);
    assert_eq!(supported_by(&state, spare), site);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        assert!(!site.wet_boot(rain, pilot.feet, pilot.angle));
        tick(&mut state);
    }
    assert_eq!(standing_on(&state, spare), site);
}

#[test]
fn runoff_during_a_return_does_not_strand_a_pilot_standing_on_its_own_step() {
    use ClockRainAmount::{Heavy, Light};

    let (mut state, _, _) = loose_steps(81 * SECOND);
    let spare = BodyId::new(PhysicsId::new(trip(&state).entity), BodyRole::PRIMARY);
    let site = standing_on(&state, spare);
    for amount in [Heavy, Heavy, Heavy, Light, Light] {
        shower(&mut state, spare, amount);
        for _ in 0..1850 {
            tick(&mut state);
        }
    }
    // The step floods on final approach. The pilot aims for the
    // block instead, but the wood is what actually catches the boots.
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    state.config.rain_amount = Heavy;
    start(&mut state, ClockEventKind::Rain);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert_eq!(supported_by(&state, spare), site);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    assert_eq!(standing_on(&state, spare), site);
    assert_eq!(
        spaceling(&state).shelter.protection(site, Some(spare)),
        Protection::Exposed
    );
}

#[test]
fn a_last_toe_on_the_wood_does_not_end_the_return() {
    let (mut state, home, first) = build_below_three();
    until_trip(&mut state, Stage::Cutting, 20 * SECOND);
    let job = until_trip(&mut state, Stage::Delivered, 15 * SECOND);
    let spare = BodyId::new(PhysicsId::new(job.entity), BodyRole::PRIMARY);
    let lower = standing_on(&state, spare);
    let next = until_trip(&mut state, Stage::Approaching, 8 * SECOND);
    for _ in 0..18 {
        tick(&mut state);
    }
    // The boots still touch the piece, but the pilot is walking off it.
    assert_eq!(supported_by(&state, spare), lower);
    assert_eq!(trip(&state).stage, Stage::Approaching);
    // The spare displaces runoff too. A short puddle near the drain
    // wets the boots. Walking off the step used to cost over 13 seconds.
    let wet = shower(&mut state, spare, ClockRainAmount::Light);
    assert!((SECOND / 2..SECOND).contains(&wet));
    assert_eq!(standing_on(&state, spare), lower);
    let drain = state.simulation_tick();
    let lift = until_trip(&mut state, Stage::Carrying, 8 * SECOND);
    assert_eq!(lift.entity, job.entity);
    assert_eq!(lift.step_on, next.step_on);
    until_trip(&mut state, Stage::Delivered, 8 * SECOND);
    let upper = standing_on(&state, spare);
    assert!(upper.feet.y > lower.feet.y);
    // One side upstairs also flooded. The pilot chose the other half.
    let pilot = spaceling(&state);
    let [left, right] = pilot.shelter.depths(upper).unwrap();
    assert!(left > right && pilot.feet.x > upper.feet.x);
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
    while state.simulation_tick() < drain + 1190 {
        tick(&mut state);
    }
    assert!(shower(&mut state, spare, ClockRainAmount::Heavy) < 16 * SECOND);
}

#[test]
fn two_showers_bring_the_pilot_back_to_both_pieces_with_both_digits_intact() {
    let (mut state, home, first) = loose_steps(174 * SECOND);
    let job = trip(&state);
    let spare = BodyId::new(PhysicsId::new(job.entity), BodyRole::PRIMARY);
    let pilot = spaceling(&state);
    assert_ne!(spare, first);
    assert!(matches!(pilot.place, Place::Floor(_)));
    let site = pilot
        .shelter
        .steps()
        .find(|&(id, _)| id == spare)
        .unwrap()
        .1;
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, home.ledge(), first));
    assert!(ledges::supports(world, site.ledge(), spare));
    assert!(
        pilot.departure_energy(home.feet - pilot.feet)
            < pilot.departure_energy(site.feet - pilot.feet)
    );
    assert!(shower(&mut state, first, ClockRainAmount::Light) < SECOND / 2);
    assert_eq!(trip(&state), job);
    assert_eq!(
        spaceling(&state).shelter.protection(home, Some(first)),
        Protection::Proven
    );
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        site.ledge(),
        spare
    ));

    // The next shower catches the pilot in flight above the first
    // step. With this much charge it can still reach the higher wood.
    for _ in 0..427 {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let top = |wood| {
        let (low, high) = world.body_solid_bounds(wood).unwrap();
        Vec2::new((low.x + high.x) / 2., high.y)
    };
    assert_eq!(pilot.phase, Phase::Flying);
    assert!(ledges::supports(world, home.ledge(), first));
    assert!(!pilot.reachable(world, top(first)));
    assert!(pilot.reachable(world, top(spare)));
    assert_eq!(shower(&mut state, spare, ClockRainAmount::Light), 0);
    assert_eq!(trip(&state), job);
    assert_eq!(
        spaceling(&state).shelter.protection(site, Some(spare)),
        Protection::Proven
    );
    assert_eq!(
        spaceling(&state).shelter.protection(home, Some(first)),
        Protection::Proven
    );
    assert!(ledges::supports(
        state.arena.world().unwrap(),
        home.ledge(),
        first
    ));
}

#[test]
fn abandoning_the_second_cut_does_not_stop_improvements_to_the_first_step() {
    use ClockRainAmount::{Heavy, Light, Medium};
    let (mut state, home, first) = build_below_three();
    // Rain catches the pilot at the new log before the saw starts.
    for _ in 0..551 {
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Approaching);
    let log = trip(&state).entity;
    assert_ne!(log, first.entity.value());
    for amount in [Light, Medium, Heavy] {
        state.config.rain_amount = amount;
        start(&mut state, ClockEventKind::Rain);
        while state.event_kind().is_some() {
            tick(&mut state);
        }
        assert_eq!(trip(&state).entity, log);
        assert_eq!(trip(&state).stage, Stage::Abandoned);
        assert_eq!(supported_by(&state, first), home);
        for _ in 0..1226 {
            tick(&mut state);
        }
    }
    // After two floods, the previous delivery can be picked up and
    // moved. No new cut was needed.
    let next = standing_on(&state, first);
    assert_eq!(trip(&state).entity, first.entity.value());
    assert_eq!(next.key[0], home.key[0]);
    assert!(next.feet.y > home.feet.y);
    assert!(shower(&mut state, first, Medium) < 4 * SECOND);
}
