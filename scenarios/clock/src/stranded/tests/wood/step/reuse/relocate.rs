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

fn build_step(reading: [u8; 3]) -> (ClockState, Block, BodyId) {
    let mut state = first_shower_with_seed(16. / 9., 102139, reading, tick);
    drop_tree(&mut state, tick);
    let first = until_trip(&mut state, Stage::Delivered, 35 * SECOND);
    let wood = BodyId::new(PhysicsId::new(first.entity), BodyRole::PRIMARY);
    let site = standing_on(&state, wood);
    (state, site, wood)
}

fn flooded() -> (ClockState, Block, BodyId) {
    let (mut state, site, wood) = build_step([12, 58, 50]);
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
    // The matched replay on the original step spends 24.8 s wet here.
    assert!(shower(&mut state, wood, ClockRainAmount::Heavy) < 18 * SECOND);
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
