//! Follow the same plank through three storms on the running clock.
use super::*;
use ClockRainAmount::{Light, Medium};

mod cleat;
mod storage;

const GAP: u64 = 180 * SECOND;

fn job(state: &ClockState) -> ClockWoodTrip {
    spaceling(state).diagnostics().wood_trip.unwrap()
}

fn delivery() -> (ClockState, BodyId) {
    let mut state = Bank::East.timber();
    for _ in 0..160 * SECOND {
        advance_clock(&mut state);
        if workshop(&state).stage == Work::Parked
            && job(&state).stage == Stage::Delivered
            && job(&state).step_on.is_some()
        {
            let plank = BodyId::new(PhysicsId::new(job(&state).entity), BodyRole::PRIMARY);
            for _ in 0..SECOND {
                advance_clock(&mut state);
            }
            return (state, plank);
        }
    }
    panic!("no workshop delivery")
}

// Count actual contact through the drain, even if the pilot missed the
// building mark or had to switch to a different roof.
fn shower(state: &mut ClockState, plank: BodyId, amount: ClockRainAmount) -> u64 {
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
        if let Some(site) = pilot.perch {
            if site.covered
                && suit
                    .support
                    .is_some_and(|s| s.collider.entity == plank.entity)
            {
                aboard += 1;
            }
            if site.wet_boot(rain, pilot.feet, pilot.angle) {
                wet += 1;
            }
        }
        advance_clock(state);
    }
    assert!(
        aboard > 40 * SECOND,
        "only {aboard} ticks on the original plank"
    );
    wet
}

// A medium shower washes the board off the 2. The first search below
// the old site fails. Track the new mark from the ground on the next
// walk, including the pilot kicking the very plank it came looking for.
fn spotted() -> (ClockState, BodyId, u64) {
    let (mut state, plank) = delivery();
    let next = state.simulation_tick() + GAP;
    let original = job(&state);
    assert!(shower(&mut state, plank, Medium) > 0);
    let mut searched = false;
    while state.simulation_tick() < next {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let trip = job(&state);
        assert_eq!(trip.entity, original.entity);
        searched |= trip.stage == Stage::Approaching && trip.step_on == original.step_on;
        if searched
            && trip.stage == Stage::Abandoned
            && trip.at_milli.abs_diff(original.at_milli) > 10_000
        {
            let world = state.arena.world().unwrap();
            assert!(pilot.feet.y < pilot.layout.floor_y + 0.1);
            assert!(
                !pilot
                    .spaceling
                    .visible_material(world, |id| id.entity == plank.entity)
                    .is_empty()
            );
            assert!(
                (world.motion(plank).unwrap().position.x * 1000. - trip.at_milli as f32).abs() < 2.
            );
            return (state, plank, next);
        }
    }
    panic!("walk ended without a sighting");
}

#[test]
fn a_plank_found_while_roaming_gets_a_fresh_mark_before_the_lift() {
    let (mut state, plank, next) = spotted();
    let sighting = job(&state);
    let mut approach = None;
    while state.simulation_tick() < next {
        advance_clock(&mut state);
        let trip = job(&state);
        assert_eq!(trip.entity, plank.entity.value());
        assert_ne!(trip.stage, Stage::Cutting);
        if trip.stage == Stage::Approaching && approach.is_none() {
            assert!(trip.from_milli.abs_diff(sighting.at_milli) > 4_000);
            approach = Some(trip.from_milli);
        }
        if trip.stage == Stage::Carrying {
            let world = state.arena.world().unwrap();
            assert_eq!(
                spaceling(&state)
                    .spaceling
                    .grip(world)
                    .unwrap()
                    .collider
                    .entity,
                plank.entity
            );
            // It rolled again under the boots on arrival. The second
            // approach starts from the actual board, beyond arm's reach
            // of the last mark.
            assert!(trip.from_milli.abs_diff(approach.unwrap()) > 1_000);
            assert!(
                (world.motion(plank).unwrap().position.x * 1000. - trip.from_milli as f32).abs()
                    < 100.
            );
            let stop = storage::lift_by(&mut state, plank, next);
            assert_ne!(stop.key[0], sighting.step_on.unwrap()[0]);
            return;
        }
    }
    panic!("did not recover the sighted plank");
}

// With rain late in the minute the 2 changes just after it starts.
// The board is still on the floor after the drain and the log is
// available for later work. Only the initial timing is specified.
fn late_shower() -> (ClockState, BodyId) {
    let (mut state, plank) = delivery();
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
    }
    let old = job(&state).step_on.unwrap();
    let suit = spaceling(&state)
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
    state.config.rain_amount = Light;
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..75 * SECOND {
        advance_clock(&mut state);
        if state.active_event.is_none() {
            break;
        }
    }
    assert!(state.active_event.is_none());
    let at = state.arena.world().unwrap().motion(plank).unwrap().position;
    assert!(at.y < spaceling(&state).layout.floor_y + 0.25);
    assert_eq!(job(&state).step_on, Some(old));
    assert_eq!(spaceling(&state).shelter.steps().len(), 0);
    (state, plank)
}

#[test]
fn an_empty_spot_gets_one_visit_without_a_new_cut_or_a_chase() {
    let (mut state, plank) = late_shower();
    let original = job(&state);
    let mut sighting = None;
    let mut launched = false;
    let mut landed = false;
    for _ in 0..GAP {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let trip = job(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(trip.entity, plank.entity.value());
        assert_ne!(trip.stage, Stage::Cutting);
        assert!(pilot.spaceling.grip(world).is_none());
        if sighting.is_none() {
            if trip.stage == Stage::Abandoned && trip.at_milli.abs_diff(original.at_milli) > 10_000
            {
                assert!(
                    !pilot
                        .spaceling
                        .visible_material(world, |id| id.entity == plank.entity)
                        .is_empty()
                );
                sighting = Some(trip.at_milli);
            }
            continue;
        }
        let mark = sighting.unwrap();
        assert_eq!(trip.at_milli, mark);
        let x = mark as f32 / 1000.;
        match trip.stage {
            Stage::Approaching if !landed => {
                // Walking moved the wood after the sighting. It is out
                // of range when the pilot decides to come back.
                if !launched {
                    assert!((pilot.feet.x - x).abs() > 5.);
                    assert!((world.motion(plank).unwrap().position.x - x).abs() > 8.);
                }
                launched = true;
                assert_eq!(trip.from_milli, mark);
            }
            Stage::Abandoned => {
                if launched && !landed {
                    assert!((pilot.feet.x - x).abs() < 1.5);
                    assert!(pilot.feet.y < pilot.layout.floor_y + 0.1);
                    landed = true;
                }
            }
            _ => panic!("continued after losing the plank: {trip:?}"),
        }
    }
    assert!(landed);
    no_hand_joint(&state);
}

#[test]
fn rain_as_the_plank_clears_the_upper_lip_still_leaves_time_to_set_it_down() {
    let (mut state, plank, stop, next) = storage::stopover();
    while state.simulation_tick() < next {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let trip = job(&state);
        let Some(site) = pilot.perch else { continue };
        if trip.stage != Stage::Carrying
            || trip.step_on != Some(site.key)
            || site.feet.y <= stop.feet.y
            || (pilot.feet.y - site.feet.y).abs() > 0.015
            || trip.at_milli.abs_diff(trip.goal_milli) > 100
        {
            continue;
        }
        let world = state.arena.world().unwrap();
        assert_eq!(
            pilot.spaceling.grip(world).unwrap().collider.entity,
            plank.entity
        );
        let third = state.simulation_tick() + GAP;
        assert_eq!(shower(&mut state, plank, Light), 0);
        assert_eq!(job(&state).stage, Stage::Delivered);
        assert_eq!(job(&state).entity, plank.entity.value());
        assert!(spaceling(&state).shelter.knows_step(plank, site));
        no_hand_joint(&state);
        while state.simulation_tick() < third {
            advance_clock(&mut state);
        }
        assert!(shower(&mut state, plank, Light) < SECOND);
        return;
    }
    panic!("never reached the upper shelf with the board in hand")
}
