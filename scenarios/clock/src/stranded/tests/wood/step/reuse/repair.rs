//! A finished step can become work again.
use super::*;

// The 3 briefly catches the step from the 2. The spider then pushes
// the loose piece through a gap and leaves before the pilot returns.
fn knocked_down(
    seed: u64,
    initial: [u8; 3],
    spider: [u8; 3],
    min_shift: f32,
) -> (ClockState, Block, BodyId) {
    let (mut state, old, wood) = away_seed(seed, initial);
    let first = trip(&state);
    read(&mut state, spider);
    act(
        &mut state,
        ClockAction::preview_event(ClockEventKind::Spider),
    );
    let solid = ColliderId::new(wood.entity, ColliderRole::PRIMARY, 0);
    let mut touched = false;
    for t in 1..=41 * SECOND {
        advance_reading(&mut state, t);
        let world = state.arena.world().unwrap();
        touched |= world
            .surface_contacts(solid)
            .any(|c| canonical::SPIDER.contains(&c.collider.entity.value()));
        assert_eq!(trip(&state), first);
    }
    assert!(touched && state.spider_visit.is_none());
    let world = state.arena.world().unwrap();
    assert!(
        world
            .surface_contacts(solid)
            .any(|c| canonical::ARENA_FLOOR.contains(&c.collider.entity.value()))
    );
    assert!((world.motion(wood).unwrap().position.x - old.feet.x).abs() > min_shift);
    assert!(state.stranded.ledges.is_empty());
    (state, old, wood)
}

#[test]
fn the_builder_recovers_the_same_piece_and_shelters_on_a_new_digit() {
    let (mut state, old, wood) = knocked_down(43264, [11, 22, 50], [11, 29, 46], 1.5);
    let first = trip(&state);
    let mut carried = false;
    let mut climbed = false;
    for t in 1..=28 * SECOND {
        advance_reading(&mut state, t);
        let pilot = spaceling(&state);
        let current = trip(&state);
        assert_eq!(current.entity, first.entity);
        assert_eq!(current.cut_from, first.cut_from);
        match current.stage {
            Stage::Approaching => {
                if pilot.phase == Phase::Flying {
                    // The trip starts with the last sighting, not the
                    // unseen position where the piece finally stopped.
                    assert_eq!(current.at_milli, first.at_milli);
                }
            }
            Stage::Carrying => {
                let world = state.arena.world().unwrap();
                let grip = pilot.spaceling.grip(world).unwrap();
                assert_eq!(grip.collider.entity, wood.entity);
                carried |= world.motion(wood).unwrap().position.y < old.feet.y - 10.;
            }
            Stage::Climbing => climbed = true,
            Stage::Delivered if climbed => break,
            Stage::Delivered | Stage::Settling => {}
            _ => panic!("unexpected repair {current:?}"),
        }
    }
    assert!(carried && climbed);
    let new = standing_on(&state, wood);
    assert_eq!(old.key, new.key);
    assert_ne!(old.surface, new.surface);
    assert!(!spaceling(&state).shelter.measured(new));
    start(&mut state, ClockEventKind::Rain);
    let mut dry = 0;
    for t in 1..=70 * SECOND {
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            break;
        };
        let pilot = spaceling(&state);
        assert_eq!(standing_on(&state, wood), new);
        assert!(!new.wet_boot(rain, pilot.feet, pilot.angle));
        dry += 1;
        advance_reading(&mut state, t);
    }
    assert!(dry > 30 * SECOND && state.event_kind().is_none());
}

#[test]
fn when_the_drain_takes_the_piece_and_no_log_fits_the_search_ends() {
    let (mut state, _, wood) = knocked_down(43264, [11, 22, 50], [11, 29, 46], 1.5);
    start(&mut state, ClockEventKind::Rain);
    let mut searched = false;
    let mut done = false;
    for t in 1..=95 * SECOND {
        advance_reading(&mut state, t);
        let current = trip(&state);
        assert_eq!(current.entity, wood.entity.value());
        match current.stage {
            Stage::Delivered => assert!(!searched),
            Stage::Approaching => {
                assert!(!done && state.event_kind().is_none());
                assert!(!state.arena.world().unwrap().contains_body(wood));
                searched |= spaceling(&state).phase == Phase::Walking;
            }
            Stage::Abandoned => done = true,
            _ => panic!("unexpected work {current:?}"),
        }
    }
    assert!(searched && done);
    no_hand_joint(&state);
}

fn second_collapse_after_delay(
    seed: u64,
    aspect: f32,
    reading: [u8; 3],
    delay: u64,
    wait: u64,
) -> (ClockState, Block, BodyId, ClockWoodTrip) {
    let mut state = first_shower_after(aspect, seed, reading, tick, delay);
    drop_tree(&mut state, tick);
    let first = until_trip(&mut state, Stage::Delivered, 40 * SECOND);
    let old = BodyId::new(PhysicsId::new(first.entity), BodyRole::PRIMARY);
    let site = standing_on(&state, old);
    for _ in 0..wait {
        tick(&mut state);
        assert_eq!(trip(&state), first);
    }
    start(&mut state, ClockEventKind::Falling);
    (state, site, old, first)
}

fn second_collapse_after(
    seed: u64,
    aspect: f32,
    reading: [u8; 3],
    wait: u64,
) -> (ClockState, Block, BodyId, ClockWoodTrip) {
    second_collapse_after_delay(seed, aspect, reading, 3 * SECOND, wait)
}

fn second_collapse_seed_after(
    seed: u64,
    aspect: f32,
    reading: [u8; 3],
    wait: u64,
) -> (ClockState, Block, BodyId, ClockWoodTrip) {
    let (mut state, site, old, first) = second_collapse_after(seed, aspect, reading, wait);
    let search = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    assert_eq!(search.entity, first.entity);
    (state, site, old, first)
}

#[test]
fn a_distant_piece_can_be_replaced_with_a_second_crosscut() {
    // Give the falling step a sideways impact so it lands well outside the search.
    let (mut state, site, old, first) =
        second_collapse_after_delay(9715, 16. / 9., [12, 56, 57], 2 * SECOND, 81 * SECOND);
    for _ in 0..10 * SECOND {
        tick(&mut state);
        if state
            .arena
            .world()
            .unwrap()
            .motion(old)
            .is_some_and(|m| m.linear_velocity.y < -0.5)
        {
            assert!(
                state
                    .arena
                    .world_mut()
                    .unwrap()
                    .apply_impulse(old, Vec2::new(1.6, 0.4), true)
            );
            break;
        }
    }
    let search = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    assert_eq!(search.entity, first.entity);
    let world = state.arena.world().unwrap();
    assert!((world.motion(old).unwrap().position.x - site.feet.x).abs() > 10.);
    let cut = until_trip(&mut state, Stage::Cutting, 20 * SECOND);
    assert_ne!(Some(cut.entity), first.cut_from);
    assert!(cut.step_on.is_some());
    let carry = until_trip(&mut state, Stage::Carrying, 3 * SECOND);
    assert_eq!(carry.cut_from, Some(cut.entity));
    assert_ne!(carry.entity, first.entity);
    let wood = BodyId::new(PhysicsId::new(carry.entity), BodyRole::PRIMARY);
    let world = state.arena.world().unwrap();
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        wood.entity
    );
    assert!((world.body_mass(wood).unwrap() - 0.0375).abs() < 1e-5);
    until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    assert_eq!(Some(standing_on(&state, wood).key), cut.step_on);
    let world = state.arena.world().unwrap();
    assert!((world.motion(old).unwrap().position.x - site.feet.x).abs() > 10.);
}

#[test]
fn at_one_oclock_the_builder_crosses_over_the_fallen_step_to_grip_it() {
    let (mut state, old, wood) = build_on_running_clock([12, 56, 57]);
    let first = trip(&state);
    let mut left = false;
    let mut right = false;
    for _ in 0..100 * SECOND {
        advance_clock(&mut state);
        let current = trip(&state);
        if state.reading().unwrap().hour() == 12 {
            assert_eq!(current, first);
            continue;
        }
        assert_eq!(current.entity, first.entity);
        let pilot = spaceling(&state);
        if current.stage == Stage::Approaching && pilot.phase == Phase::Standing {
            let world = state.arena.world().unwrap();
            let dx = pilot.feet.x - world.motion(wood).unwrap().position.x;
            left |= dx < -1.;
            right |= left && dx > 1.;
        }
        if current.stage == Stage::Delivered && right {
            let new = standing_on(&state, wood);
            assert_eq!(new.key, old.key);
            assert_ne!(new.surface, old.surface);
            return;
        }
    }
    panic!("no repair after the hour changed, got {:?}", trip(&state));
}

#[test]
fn losing_the_target_during_the_search_cancels_it_even_between_ticks() {
    let (mut state, _, wood) = away();
    read(&mut state, [11, 30, 0]);
    let search = until_trip(&mut state, Stage::Approaching, 20 * SECOND);
    assert_eq!(search.entity, wood.entity.value());
    let before = state.arena.world().unwrap().motion(wood);
    read(&mut state, [11, 40, 0]);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert_eq!(state.arena.world().unwrap().motion(wood), before);
    no_hand_joint(&state);
}

#[test]
fn a_step_that_rolls_underfoot_can_be_climbed_after_it_settles() {
    let (mut state, site, wood, _) =
        second_collapse_seed_after(43264, 16. / 9., [11, 22, 50], 85 * SECOND);
    let first = until_trip(&mut state, Stage::Climbing, 20 * SECOND);
    let suit = |state: &ClockState| {
        spaceling(state)
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap()
    };
    let jumps = suit(&state).jumps;
    let mut slipped = false;
    for _ in 0..3 * SECOND {
        tick(&mut state);
        let now = suit(&state);
        let current = trip(&state);
        assert_eq!(current.entity, wood.entity.value());
        if now.jumps == jumps + 1 && now.support.is_some_and(|s| s.collider.entity == perch()) {
            slipped |= current.at_milli.abs_diff(first.at_milli) > 350;
        }
        if current.stage == Stage::Delivered {
            assert!(slipped);
            assert_eq!(now.jumps, jumps + 2);
            assert_eq!(standing_on(&state, wood).key, site.key);
            return;
        }
    }
    panic!("could not regain the step, got {:?}", trip(&state));
}

#[test]
fn rain_can_prove_a_step_even_when_it_rolled_too_far_to_count_as_delivered() {
    use engine_rapier::spaceling::shelter::Protection;

    let (mut state, old, wood) = build_with_seed(376369, [12, 54, 20]);
    for _ in 0..13910 {
        advance_clock(&mut state);
    }
    // The 2 became a 3 at 13:00. The recovered piece rolled underfoot.
    let site = supported_by(&state, wood);
    assert_ne!(old.surface, site.surface);
    assert_eq!(trip(&state).stage, Stage::Climbing);
    assert!(trip(&state).goal_milli.abs_diff(trip(&state).at_milli) > 350);
    start(&mut state, ClockEventKind::Rain);
    let job = trip(&state);
    assert_eq!(job.stage, Stage::Abandoned);
    let record = |s: &ClockState| spaceling(s).shelter.protection(site, Some(wood));
    assert_eq!(record(&state), Protection::Untested);
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
    }
    assert_eq!(record(&state), Protection::Proven);
    assert_eq!(
        spaceling(&state).shelter.protection(site, None),
        Protection::Untested
    );
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    for _ in 0..81 * SECOND {
        advance_clock(&mut state);
    }
    assert!(spaceling(&state).feet.y > site.feet.y + 30.);
    start(&mut state, ClockEventKind::Rain);
    let pilot = spaceling(&state);
    assert_eq!(pilot.flight.unwrap().step.unwrap().entity, wood.entity);
    until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
    assert_eq!(supported_by(&state, wood), site);
    assert_eq!(trip(&state), job);
}

#[test]
fn after_two_losses_the_pilot_rebuilds_on_another_ledge_of_the_same_digit() {
    let (mut state, original, wood) = build_with_seed(3189623, [19, 16, 50]);
    assert_eq!(original.key, [1, 3, 0]);
    for _ in 0..72 * SECOND {
        advance_clock(&mut state);
    }
    for expected in [original.key, [1, 4, 0]] {
        let start_tick = state.simulation_tick();
        start(&mut state, ClockEventKind::Falling);
        let mut carrying = false;
        for _ in 0..44 * SECOND {
            advance_clock(&mut state);
            if trip(&state).stage == Stage::Carrying {
                assert_eq!(trip(&state).entity, wood.entity.value());
                assert_eq!(trip(&state).step_on, Some(expected));
                carrying = true;
            }
        }
        assert!(carrying, "no repair after Falling at {start_tick}");
        assert_eq!(standing_on(&state, wood).key, expected);
    }

    start(&mut state, ClockEventKind::Rain);
    for _ in 0..=crate::rain::rain_ticks(spaceling(&state).layout) {
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            break;
        };
        let site = supported_by(&state, wood);
        let pilot = spaceling(&state);
        assert!(!site.wet_boot(rain, pilot.feet, pilot.angle));
        advance_clock(&mut state);
    }
    assert!(state.event_kind().is_none());
}
