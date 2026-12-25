//! Shelter after a shower, a tree and Falling.
//! The seed supplies the stranded visitor. Only the events are requested.
use super::*;
use engine_common::ClockRainAmount;
use engine_water::WaterWorld;

mod reuse;
mod workshop;

#[test]
fn a_known_dry_roof_wins_a_close_choice_but_not_a_long_detour() {
    use engine_rapier::spaceling::shelter::Protection;

    for (aspect, seed, reading, nearest, remembered) in [
        (4. / 3., 295, [0, 8, 50], [3, 0, 3], true),
        (16. / 9., 1, [5, 18, 50], [0, 5, 3], false),
    ] {
        let mut state = first_shower_with_seed(aspect, seed, reading, tick);
        let roof = spaceling(&state).perch.unwrap();
        assert_eq!(roof.key, [2, 5, 3]);
        for _ in 0..45 * SECOND {
            tick(&mut state);
        }
        let pilot = spaceling(&state);
        assert_eq!(pilot.shelter.protection(roof, None), Protection::Proven);
        let other = blocks_of(&state)
            .into_iter()
            .find(|b| b.key == nearest)
            .unwrap();
        assert_eq!(roof.headroom, other.headroom);
        let world = state.arena.world().unwrap();
        for option in [roof, other] {
            assert!(pilot.accessible_cover(world, &option, state.stranded_view()));
        }
        let offset = |b: Block| b.feet - pilot.feet;
        assert!(offset(other).length() < offset(roof).length());
        let extra = pilot.departure_energy(offset(roof)) - pilot.departure_energy(offset(other));
        assert_eq!(extra <= crate::stranded::shelter::DETOUR_ENERGY, remembered);
        start(&mut state, ClockEventKind::Rain);
        let target = if remembered { roof } else { other };
        assert_eq!(spaceling(&state).place.block(), Some(target));
        until_phase(&mut state, Phase::Sheltering, flight::TRIP_TICKS);
        assert_eq!(spaceling(&state).perch, Some(target));
    }
}

#[test]
fn a_soaking_counts_against_a_ledge_until_its_digit_changes() {
    use engine_rapier::spaceling::shelter::Protection;

    let mut state = first_shower_with_seed(16. / 9., 1, [2, 58, 50], tick);
    let ledge = spaceling(&state).perch.unwrap();
    assert_eq!(ledge.key, [3, 0, 3]);
    let record = |s: &ClockState| spaceling(s).shelter.protection(ledge, None);
    assert_eq!(record(&state), Protection::Exposed);
    for _ in 0..45 * SECOND {
        tick(&mut state);
    }
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(spaceling(&state).place.block().unwrap().key, [3, 5, 3]);
    assert_eq!(record(&state), Protection::Exposed);
    read(&mut state, [2, 59, 0]);
    assert_eq!(record(&state), Protection::Untested);
}

fn start(state: &mut ClockState, kind: ClockEventKind) {
    act(state, ClockAction::preview_event(kind));
    assert_eq!(state.event_kind(), Some(kind));
}

fn first_shower(aspect: f32, reading: [u8; 3], advance: fn(&mut ClockState)) -> ClockState {
    first_shower_with_seed(aspect, 9715, reading, advance)
}

fn first_shower_with_seed(
    aspect: f32,
    seed: u64,
    reading: [u8; 3],
    advance: fn(&mut ClockState),
) -> ClockState {
    first_shower_after(aspect, seed, reading, advance, 3 * SECOND)
}

/// Keep the real duel. Its length and the pilot's path affect which
/// branches Falling breaks, so a visit can specify when the rain starts.
pub(in crate::stranded::tests) fn first_shower_after(
    aspect: f32,
    seed: u64,
    reading: [u8; 3],
    advance: fn(&mut ClockState),
    delay: u64,
) -> ClockState {
    let mut state = ready_with(aspect, seed, reading, false);
    state.config.rain_amount = ClockRainAmount::Light;
    for kind in [ClockEventKind::Tanks, ClockEventKind::Rain] {
        if kind == ClockEventKind::Rain {
            for _ in 0..delay {
                advance(&mut state);
            }
        }
        start(&mut state, kind);
        for _ in 0..120 * SECOND {
            if state.event_kind().is_none() {
                break;
            }
            advance(&mut state);
        }
        assert!(state.event_kind().is_none(), "{kind:?} did not end");
    }
    state
}

fn carrying_step_seed(seed: u64, reading: [u8; 3]) -> (ClockState, BodyId) {
    let mut state = first_shower_with_seed(16. / 9., seed, reading, tick);
    drop_tree(&mut state, tick);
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

fn carrying_step() -> (ClockState, BodyId) {
    carrying_step_seed(43264, [11, 22, 50])
}

fn stand_on_step_seed(seed: u64, reading: [u8; 3]) -> (ClockState, BodyId) {
    let (mut state, wood) = carrying_step_seed(seed, reading);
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

fn stand_on_step_at(reading: [u8; 3]) -> (ClockState, BodyId) {
    stand_on_step_seed(43264, reading)
}

fn stand_on_step() -> (ClockState, BodyId) {
    stand_on_step_at([11, 22, 50])
}

pub(in crate::stranded::tests) fn advance_clock(state: &mut ClockState) {
    advance_reading(state, state.simulation_tick() + 1);
}

fn advance_reading(state: &mut ClockState, elapsed: u64) {
    if !elapsed.is_multiple_of(SECOND) {
        return tick(state);
    }
    let now = state.reading().unwrap();
    let seconds =
        u32::from(now.hour()) * 3600 + u32::from(now.minute()) * 60 + u32::from(now.second()) + 1;
    let time = ClockReading::new(
        (seconds / 3600 % 24) as u8,
        (seconds / 60 % 60) as u8,
        (seconds % 60) as u8,
    )
    .unwrap();
    ClockScenario::step(
        state,
        &[ClockAction::set_reading(time)],
        Duration::from_secs_f64(1. / 60.),
    );
}

#[test]
fn the_pilot_flies_over_a_standing_snag_to_build_a_step_as_the_clock_runs() {
    // Two minute changes take place during the visit. The hour digits keep their wet ledges.
    let mut state = first_shower_with_seed(16. / 9., 77930, [15, 10, 0], advance_clock);
    drop_tree(&mut state, advance_clock);
    let mut crossed = false;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let Some(trip) = pilot.diagnostics().wood_trip else {
            continue;
        };
        // The remaining trunk stands four meters tall, above the usual
        // three-meter path to the log. The pilot must get over it unaided.
        if trip.stage == Stage::Approaching && (-34.5..-33.5).contains(&pilot.feet.x) {
            crossed |= pilot.feet.y > pilot.layout.floor_y + 4.;
        }
        if trip.stage == Stage::Delivered {
            assert!(crossed);
            assert_eq!(trip.step_on, Some([1, 3, 0]));
            let world = state.arena.world().unwrap();
            let support = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
            assert_eq!(support.collider.entity.value(), trip.entity);
            return;
        }
    }
    panic!("missed the step: {:?}", spaceling(&state).diagnostics());
}

#[test]
fn only_the_changed_digit_loses_its_high_water_marks() {
    let mut state = first_shower(16. / 9., [11, 28, 50], tick);
    let block = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == [2, 3, 0])
        .unwrap();
    // The right column peaked at 24 cm and the left at 39 cm.
    let side = |s: &ClockState, height| spaceling(s).shelter.step_side(block, height);
    assert_eq!(side(&state, 0.20), None);
    assert_eq!(side(&state, 0.25), Some(1.));
    read(&mut state, [10, 28, 51]);
    assert_eq!(side(&state, 0.25), Some(1.));
    read(&mut state, [10, 18, 0]);
    read(&mut state, [10, 28, 0]);
    assert_eq!(side(&state, 0.25), None);
}

#[test]
fn a_wet_ledge_out_of_range_still_allows_a_floor_delivery() {
    let mut state = first_shower_with_seed(4. / 3., 4265, [12, 21, 50], tick);
    let pilot = spaceling(&state);
    assert!(
        blocks_of(&state)
            .into_iter()
            .any(|b| pilot.shelter.step_side(b, 0.25).is_some())
    );
    drop_tree(&mut state, tick);
    let carry = until_trip(&mut state, Stage::Carrying, 32 * SECOND);
    assert_eq!(carry.step_on, None);
    let wood = BodyId::new(PhysicsId::new(carry.entity), BodyRole::PRIMARY);
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(wood).unwrap() - 0.075).abs() < 1e-5);
    let delivered = until_trip(&mut state, Stage::Delivered, 10 * SECOND);
    assert_eq!(delivered.entity, carry.entity);
    assert_eq!(delivered.step_on, None);
    assert_eq!(delivered.from_milli.abs_diff(delivered.goal_milli), 4000);
}

#[test]
fn a_real_step_keeps_boots_above_runoff_that_wets_the_bare_ledge() {
    for keep_step in [true, false] {
        let (mut state, wood) = stand_on_step();
        let block = spaceling(&state).place.block().unwrap();
        assert_eq!(block.key, [2, 2, 0]);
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
        for _ in 0..=crate::rain::rain_ticks(spaceling(&state).layout) {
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
        assert!(state.event_kind().is_none());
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
    let (mut state, wood) = stand_on_step_at([11, 22, 50]);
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
    let (mut state, wood) = carrying_step();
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
