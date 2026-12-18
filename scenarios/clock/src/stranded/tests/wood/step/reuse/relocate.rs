//! The same step on two ledges. Every storm runs through the drain.
use super::*;
use engine_rapier::spaceling::shelter::Protection;

const QUIET: u64 = 81 * SECOND;

fn wait_until(state: &mut ClockState, at: u64) {
    assert!(state.simulation_tick() <= at);
    while state.simulation_tick() < at {
        tick(state);
    }
}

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

// At 12:58 the pilot builds on the bottom row of the 5.
const FIRST_RAIN: u64 = 252;

fn build_step(delay: u64) -> (ClockState, Block, BodyId) {
    let mut state = first_shower_after(16. / 9., 102139, [12, 58, 50], tick, delay);
    drop_tree(&mut state, tick);
    let first = until_trip(&mut state, Stage::Delivered, 35 * SECOND);
    let wood = BodyId::new(PhysicsId::new(first.entity), BodyRole::PRIMARY);
    let site = standing_on(&state, wood);
    (state, site, wood)
}

fn flooded() -> (ClockState, Block, BodyId) {
    let (mut state, site, wood) = build_step(FIRST_RAIN);
    let first = trip(&state);
    for expected in [Protection::Exposed, Protection::RepeatedlyExposed] {
        let at = state.simulation_tick() + QUIET;
        wait_until(&mut state, at);
        assert_eq!(trip(&state), first);
        assert!(shower(&mut state, wood, ClockRainAmount::Heavy) > 20 * SECOND);
        assert_eq!(standing_on(&state, wood), site);
        assert_eq!(
            spaceling(&state).shelter.protection(site, Some(wood)),
            expected
        );
    }
    (state, site, wood)
}

#[test]
fn the_second_trip_reuses_the_step_and_keeps_it_useful_in_light_rain() {
    let (mut state, old, wood) = flooded();
    let again = state.simulation_tick() + QUIET;
    let first = trip(&state);
    let pickup = until_trip(&mut state, Stage::Carrying, 8 * SECOND);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(pickup.entity, first.entity);
    assert_eq!(pickup.cut_from, first.cut_from);
    assert_ne!(pickup.step_on, first.step_on);
    assert_eq!(pilot.perch, Some(old));
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(suit.support.unwrap().collider.entity, perch());
    assert_eq!(
        pilot.spaceling.grip(world).unwrap().collider.entity,
        wood.entity
    );

    let second = until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    let new = standing_on(&state, wood);
    assert_eq!(second.step_on, Some(new.key));
    assert_ne!(old.surface, new.surface);
    let pilot = spaceling(&state);
    assert_eq!(
        pilot.shelter.protection(new, Some(wood)),
        Protection::Untested
    );
    assert!(
        pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap()
            .jumps
            >= suit.jumps + 2
    );

    wait_until(&mut state, again);
    // Without relocation the pilot abandons the step and spends 957
    // ticks wet on a different digit in this downpour.
    assert!(shower(&mut state, wood, ClockRainAmount::Heavy) < 15 * SECOND);
    assert_eq!(standing_on(&state, wood), new);
    let again = state.simulation_tick() + QUIET;
    wait_until(&mut state, again);
    assert_ne!(spaceling(&state).perch, Some(new));
    assert_eq!(shower(&mut state, wood, ClockRainAmount::Light), 0);
    assert_eq!(standing_on(&state, wood), new);
    assert_eq!(
        spaceling(&state).shelter.protection(new, Some(wood)),
        Protection::Proven
    );
}

#[test]
fn a_shower_while_stepping_aside_sends_the_pilot_back_to_its_wood() {
    let (mut state, old, wood) = flooded();
    until_trip(&mut state, Stage::Approaching, 6 * SECOND);
    for _ in 0..SECOND {
        let pilot = spaceling(&state);
        if pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap()
            .support
            .is_none()
        {
            break;
        }
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Approaching);
    let pilot = spaceling(&state);
    assert!(
        pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap()
            .support
            .is_none()
    );
    assert_eq!(shower(&mut state, wood, ClockRainAmount::Light), 0);
    assert_eq!(standing_on(&state, wood), old);
}

#[test]
fn once_the_hand_closes_the_new_roof_is_the_route_to_shelter() {
    let (mut state, old, wood) = flooded();
    let carrying = until_trip(&mut state, Stage::Carrying, 8 * SECOND);
    assert_eq!(spaceling(&state).perch, Some(old));
    assert_eq!(shower(&mut state, wood, ClockRainAmount::Light), 0);
    assert_eq!(Some(standing_on(&state, wood).key), carrying.step_on);
}

#[test]
fn losing_the_digit_during_the_move_still_releases_the_wood() {
    let (mut state, _, wood) = flooded();
    until_trip(&mut state, Stage::Carrying, 8 * SECOND);
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    assert!(pilot.flight.unwrap().launched);
    assert_eq!(trip(&state).stage, Stage::Carrying);
    let before = state.arena.world().unwrap().motion(wood).unwrap();
    read(&mut state, [13, 0, 0]);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert_eq!(state.arena.world().unwrap().motion(wood), Some(before));
    no_hand_joint(&state);
}

#[test]
fn a_dry_panel_puts_the_proven_step_in_reach_during_a_long_descent() {
    let (mut state, _, wood) = flooded();
    for _ in 0..2 {
        let again = state.simulation_tick() + QUIET;
        wait_until(&mut state, again);
        assert_eq!(shower(&mut state, wood, ClockRainAmount::Light), 0);
    }
    let home = standing_on(&state, wood);
    let again = state.simulation_tick() + QUIET;
    wait_until(&mut state, again);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let landing = pilot.place;
    assert!(matches!(landing, Place::Floor(_)));
    assert!(pilot.flight.unwrap().launched);
    assert!(!pilot.reachable(world, home.feet));
    assert_eq!(
        pilot.shelter.protection(home, Some(wood)),
        Protection::Proven
    );
    // A nearer roof is within reach. Stay on approach to the panel
    // instead of diverting there.
    start(&mut state, ClockEventKind::Rain);
    let pilot = spaceling(&state);
    assert_eq!(pilot.place, landing);
    assert!(
        pilot
            .rain_cover(
                state.arena.world().unwrap(),
                &blocks_of(&state),
                state.stranded_view()
            )
            .is_some()
    );
    let mut lowest = 1_f32;
    let mut gained = 0_f32;
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if suit
            .support
            .is_some_and(|s| state.stranded_view().floor_surface(s.collider))
        {
            lowest = lowest.min(suit.energy);
            gained = gained.max(suit.energy - lowest);
        }
        if pilot.phase == Phase::Sheltering {
            break;
        }
    }
    assert!(gained > 0.1);
    assert_eq!(standing_on(&state, wood), home);
}

#[test]
fn a_short_stop_on_the_same_row_brings_the_step_back_in_range() {
    use ClockRainAmount::{Heavy, Medium};

    // A later first shower catches the pilot climbing the next digit
    // with half a charge when the final shower starts.
    let (mut state, _, wood) = build_step(396);
    let mut at = state.simulation_tick() + 2360;
    for amount in [Medium, Heavy, Medium, Heavy] {
        wait_until(&mut state, at);
        shower(&mut state, wood, amount);
        at = state.simulation_tick() + 3282;
    }
    let home = standing_on(&state, wood);
    wait_until(&mut state, at);
    let pilot = spaceling(&state);
    assert!(!pilot.reachable(state.arena.world().unwrap(), home.feet));
    assert!(pilot.flight.unwrap().launched);
    let flights = pilot.flights;

    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let stop = spaceling(&state).place.block().unwrap();
    assert_ne!(stop, home);
    assert_eq!(stop.key[0], home.key[0]);
    assert_eq!(stop.key[2], home.key[2]);
    let mut charging = 0;
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        if pilot.phase == Phase::Sheltering {
            break;
        }
        if pilot.perch == Some(stop) && pilot.flight.is_some_and(|f| !f.launched) {
            charging += 1;
        }
    }
    assert!(charging > SECOND / 2);
    assert_eq!(spaceling(&state).flights, flights + 2);
    assert_eq!(standing_on(&state, wood), home);
}

#[test]
fn only_a_proven_step_is_worth_two_flights_from_the_ground() {
    use ClockRainAmount::{Heavy, Light};

    // Give the same step two different histories. Fly the pilot to the
    // far bank in both visits, then let it choose its route in light rain.
    for (first, history) in [(Light, Protection::Proven), (Heavy, Protection::Exposed)] {
        let (mut state, home, wood) = build_step(FIRST_RAIN);
        let at = state.simulation_tick() + QUIET;
        wait_until(&mut state, at);
        shower(&mut state, wood, first);
        let via = blocks_of(&state)
            .into_iter()
            .find(|b| b.key == [1, 5, 7])
            .unwrap();
        let bank = Vec2::new(-45., spaceling(&state).layout.floor_y);
        send(&mut state, Place::Block(via));
        send(&mut state, Place::Floor(bank));
        for _ in 0..4 * SECOND {
            tick(&mut state);
        }

        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(
            state
                .stranded_view()
                .floor_surface(suit.support.unwrap().collider)
        );
        assert!(pilot.flight.is_none());
        assert!(!pilot.reachable(world, home.feet));
        assert_eq!(pilot.shelter.protection(home, Some(wood)), history);
        let flights = pilot.flights;
        if history == Protection::Proven {
            assert_eq!(shower(&mut state, wood, Light), 0);
            assert_eq!(spaceling(&state).flights, flights + 2);
            assert_eq!(standing_on(&state, wood), home);
        } else {
            state.config.rain_amount = Light;
            start(&mut state, ClockEventKind::Rain);
            until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
            assert_eq!(spaceling(&state).flights, flights + 1);
            assert_ne!(spaceling(&state).perch, Some(home));
        }
    }
}
