//! Two showers on the same face, with a tree and Falling in between.
//! The seed supplies the stranded visitor. Only the events are requested.
use super::*;
use engine_common::ClockRainAmount;
use engine_water::WaterWorld;

fn start(state: &mut ClockState, kind: ClockEventKind) {
    act(state, ClockAction::preview_event(kind));
}

fn first_shower(hour: u8) -> ClockState {
    let mut state = ready_with(16. / 9., 9715, [hour, 28, 50], false);
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Tanks);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    start(&mut state, ClockEventKind::Rain);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    state
}

fn carrying_step(hour: u8) -> (ClockState, BodyId) {
    let mut state = first_shower(hour);
    start(&mut state, ClockEventKind::Evergreen);
    for _ in 0..crate::evergreen::GROW_TICKS {
        tick(&mut state);
    }
    start(&mut state, ClockEventKind::Falling);
    let cut = until_trip(&mut state, Stage::Cutting, 24 * SECOND);
    assert!(cut.step_on.is_some());
    let carrying = until_trip(&mut state, Stage::Carrying, 3 * SECOND);
    assert_eq!(carrying.step_on, cut.step_on);
    assert_eq!(carrying.cut_from, Some(cut.entity));
    let wood = BodyId::new(PhysicsId::new(carrying.entity), BodyRole::PRIMARY);
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(wood).unwrap() - 0.0375).abs() < 1e-5);
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        wood.entity
    );
    (state, wood)
}

fn stand_on_step(hour: u8) -> (ClockState, BodyId) {
    let (mut state, wood) = carrying_step(hour);
    let climb = until_trip(&mut state, Stage::Climbing, 10 * SECOND);
    let pilot = spaceling(&state);
    let block = pilot.place.block().unwrap();
    assert_eq!(climb.step_on, Some(block.key));
    let world = state.arena.world().unwrap();
    assert!(pilot.spaceling.grip(world).is_none());
    let takeoff = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(takeoff.support.unwrap().collider.entity, perch());
    assert!(pilot.control.jump_held);
    let delivered = until_trip(&mut state, Stage::Delivered, 3 * SECOND);
    assert_eq!(delivered.entity, wood.entity.value());
    assert!(delivered.at_milli.abs_diff(delivered.goal_milli) < 350);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(suit.jumps, takeoff.jumps + 1);
    assert_eq!(suit.support.unwrap().collider.entity, wood.entity);
    assert!(pilot.feet.y > block.feet.y + 0.22);
    (state, wood)
}

#[test]
fn a_real_step_keeps_boots_above_runoff_that_wets_the_bare_ledge() {
    for keep_step in [true, false] {
        let (mut state, wood) = stand_on_step(11);
        let block = spaceling(&state).place.block().unwrap();
        assert_eq!(block.key, [2, 3, 0]);
        // Let a normal block stay expire before the next event.
        for _ in 0..20 * SECOND {
            tick(&mut state);
        }
        if !keep_step {
            // Same pilot, same storm. Only the wood goes back to the floor.
            let floor = spaceling(&state).layout.floor_y;
            let world = state.arena.world_mut().unwrap();
            let angle = world.motion(wood).unwrap().angle;
            assert!(world.set_pose(wood, Vec2::new(1., floor + 1.), angle, true));
        }
        start(&mut state, ClockEventKind::Rain);
        let mut wet = 0;
        let mut displaced = 0_f64;
        while state.event_kind().is_some() {
            tick(&mut state);
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                break;
            };
            let pilot = spaceling(&state);
            let world = state.arena.world().unwrap();
            let support = pilot.spaceling.snapshot(world).unwrap().support;
            if keep_step {
                assert_eq!(support.unwrap().collider.entity, wood.entity);
                assert_eq!(pilot.phase, Phase::Sheltering);
            }
            let (slot, cell) = block.spot();
            let pool = rain.runoff(slot, cell).unwrap();
            let boots = pilot.feet + Vec2::Y.rotate_radians(pilot.angle) * 0.05;
            if WaterWorld::sample_pools(std::slice::from_ref(pool), boots).is_some() {
                wet += 1;
            }
            let water = rain.water.stats();
            displaced = displaced.max(water.displaced);
            assert!(
                (water.injected - water.pooled - water.in_flight - water.drained - water.reclaimed)
                    .abs()
                    < 1e-6
            );
            if rain.tick > 1 {
                assert_eq!(rain.water.solid_boxes().len(), 2 + usize::from(keep_step));
            }
        }
        if keep_step {
            assert!(displaced > 0.01);
            assert_eq!(wet, 0);
        } else {
            assert_eq!(displaced, 0.);
            assert!(wet > 5 * SECOND);
        }
    }
}

#[test]
fn an_overwhelmed_step_can_be_left_for_another_shelter() {
    let (mut state, wood) = stand_on_step(11);
    let block = spaceling(&state).place.block().unwrap();
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    until_phase(&mut state, Phase::Flying, crate::rain::RAINING_TICKS);
    let pilot = spaceling(&state);
    assert!(pilot.shelter.moved);
    assert_ne!(pilot.place.block(), Some(block));
    // Freed of the pilot's weight, the offcut floats in the deep pool.
    // Follow the actual body, including after it loses the perch.
    let mut floated = false;
    for _ in 0..10 * SECOND {
        tick(&mut state);
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            panic!("still raining")
        };
        let world = state.arena.world().unwrap();
        let height = world.motion(wood).unwrap().position.y - block.feet.y;
        floated |= height > 0.5 && rain.water.stats().displaced > 0.01;
        if height < -1. {
            break;
        }
    }
    assert!(floated);
    let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
        panic!("still raining")
    };
    assert_eq!(rain.water.solid_boxes().len(), 2);
    assert_eq!(rain.water.stats().displaced, 0.);
    let world = state.arena.world().unwrap();
    assert!(world.motion(wood).unwrap().position.y < block.feet.y - 1.);
}

#[test]
fn losing_the_scheduled_digit_cancels_a_loaded_ascent() {
    let (mut state, wood) = carrying_step(11);
    for _ in 0..SECOND {
        tick(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert!(spaceling(&state).spaceling.grip(world).is_some());
    let load = world.motion(wood).unwrap();
    read(&mut state, [11, 18, 0]);
    let pilot = spaceling(&state);
    assert_eq!(
        pilot.diagnostics().wood_trip.unwrap().stage,
        Stage::Abandoned
    );
    let world = state.arena.world().unwrap();
    assert!(pilot.spaceling.grip(world).is_none());
    assert_eq!(world.motion(wood), Some(load));
}
