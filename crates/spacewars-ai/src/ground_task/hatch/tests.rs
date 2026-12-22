//! Exercise the match controller against actual, moving material planets.
use super::*;
use crate::recovery_task::{RecoverShipTask, TaskStatus};
use engine_common::Scenario;
use engine_rapier::spaceling::grip::GripMotion;
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{HatchTrial, SurfaceSortieScenario, SurfaceSortieState},
};
use std::time::Duration;

const PILOT: BrainReset = BrainReset {
    actor: PlayerId::PLAYER_1,
    episode_seed: 42,
};

fn tick(state: &mut SurfaceSortieState, input: SurfaceSortieAction) {
    SurfaceSortieScenario::step(
        state,
        &[input.encode(PILOT.actor)],
        Duration::from_nanos(16_666_667),
    );
}

fn attempt(mut state: SurfaceSortieState, layout: HatchTrial) {
    let mut task = RecoverShipTask::new(PILOT);
    let Some(SurfaceHand::Reachable { object: first, .. }) = state.hand(0) else {
        panic!("each start has something within reach");
    };
    let mut untouched = (layout == HatchTrial::Jammed).then(|| state.clone());
    let mut holds = Vec::new();
    let mut stall = false;
    let mut crossed = false;
    let mut entrance = None;
    for _ in 0..900 {
        let observation = state.ground_task_observation(0);
        let p = &observation.flight.pilot;
        let action = task.step(&observation);
        // A second read of a tick cannot advance the plan or eat a grip edge.
        assert_eq!(action, task.step(&observation));
        let t = task.telemetry();
        assert_ne!(t.status, TaskStatus::Blocked, "{:?}", t.reason);
        if t.status == TaskStatus::Succeeded {
            assert_eq!(p.location, PilotLocation::Aboard(p.vehicle));
            assert!(p.hand.is_none());
            break;
        }
        if let Some(SurfaceHand::Holding { object, motion, .. }) = p.hand {
            stall |= motion == GripMotion::Stalled;
            if holds.last() != Some(&object) {
                holds.push(object);
            }
        }
        crossed |= t
            .ground
            .as_ref()
            .is_some_and(|g| g.goal == GroundGoal::JetpackCross);
        if action.controls.interact_held {
            assert!(p.ship_transfer_ready());
            let actor = p.actor.unwrap().position;
            entrance = p
                .boarding_hatches
                .iter()
                .position(|h| h.is_some_and(|q| q.distance_to(actor) <= 3.));
            if let Some(control) = &untouched {
                let other = control.ground_task_observation(0);
                assert!(other.flight.pilot.boarding_hatches[0].is_none());
                assert!(!other.flight.pilot.ship_transfer_ready());
            }
        }
        // Replay the identical walk, only suppressing the grip and release
        // of the second object. Does the first pull suffice on its own?
        if let Some(control) = &mut untouched {
            let mut input = action.controls;
            if matches!(p.hand, Some(SurfaceHand::Reachable{object,..}|SurfaceHand::Holding{object,..}) if object != first)
            {
                input.brake_held = false;
            }
            tick(control, input);
        }
        tick(&mut state, action.controls);
    }
    assert_eq!(task.telemetry().status, TaskStatus::Succeeded, "{layout:?}");
    assert_eq!(entrance, Some(usize::from(layout == HatchTrial::Rock)));
    assert_eq!(crossed, layout == HatchTrial::Rock);
    match layout {
        HatchTrial::Clear => assert!(holds.is_empty()),
        HatchTrial::Beam => assert_eq!(holds, [first]),
        HatchTrial::Jammed => {
            assert!(stall);
            assert!(
                matches!(holds.as_slice(), [a,b,c] if *a == first && a != b && c == a),
                "{holds:?}"
            );
        }
        HatchTrial::Rock => {
            assert!(stall);
            assert_eq!(holds, [first]);
        }
    }
}

#[test]
fn same_return_task_solves_all_four_practice_starts() {
    for trial in [
        HatchTrial::Clear,
        HatchTrial::Beam,
        HatchTrial::Jammed,
        HatchTrial::Rock,
    ] {
        let state = SurfaceSortieScenario::init_hatch_trial(42, trial).unwrap();
        attempt(state, trial);
    }
}

#[test]
fn same_return_task_works_with_another_pilot_and_match_rules() {
    for trial in [
        HatchTrial::Clear,
        HatchTrial::Beam,
        HatchTrial::Jammed,
        HatchTrial::Rock,
    ] {
        let mut state = SurfaceSortieScenario::init_material_match(11);
        SurfaceSortieScenario::prepare_hatch_trial(&mut state, trial).unwrap();
        assert!(!state.is_grip_trial());
        assert!(state.match_observation().is_some());
        assert_eq!(state.player_count(), 2);
        attempt(state, trial);
    }
}

#[test]
fn no_new_grip_on_dirty_queries_lost_support_or_an_unrelated_destination() {
    let state = SurfaceSortieScenario::init_hatch_trial(42, HatchTrial::Beam).unwrap();
    let initial = state.ground_task_observation(0);
    for i in 0..6 {
        let mut o = initial.clone();
        let p = &mut o.flight.pilot;
        let mut destination = GroundDestination::Hatch;
        match i {
            0 => p.queries_ready = false,
            1 => p.supported_planet = None,
            2 => p.controls_armed = false,
            3 => destination = GroundDestination::Flag,
            4 => p.landing.phase = LandingPhase::Flying,
            _ => {
                // The thing in reach is behind us, away from the door.
                let actor = p.actor.unwrap().position;
                if let Some(SurfaceHand::Reachable { point, .. }) = &mut p.hand {
                    *point = actor + (actor - *point);
                }
            }
        }
        let mut task = GroundNavigationTask::new(PILOT, destination);
        assert!(!task.step(&o).brake_held, "{i}");
        assert!(task.telemetry().clearance.is_none());
    }
}

#[test]
fn a_departing_ship_does_not_leave_the_pilot_attached_to_the_load() {
    let mut state = SurfaceSortieScenario::init_hatch_trial(42, HatchTrial::Beam).unwrap();
    let mut task = GroundNavigationTask::new(PILOT, GroundDestination::Hatch);
    let take = task.step(&state.ground_task_observation(0));
    assert!(take.brake_held);
    tick(&mut state, take);
    for press in [false, true] {
        let mut o = state.ground_task_observation(0);
        assert!(matches!(
            o.flight.pilot.hand,
            Some(SurfaceHand::Holding { .. })
        ));
        o.flight.pilot.landing.phase = LandingPhase::Flying;
        o.flight.pilot.landing.planet = None;
        let release = task.step(&o);
        assert_eq!(release.brake_held, press);
        assert_eq!(release.horizontal, 0.);
        tick(&mut state, release);
    }
    assert!(!matches!(state.hand(0), Some(SurfaceHand::Holding { .. })));
}

#[test]
fn after_knockdown_recheck_the_door_before_grabbing_again() {
    use engine_rapier::spaceling::grip::GripLoss;
    let state = SurfaceSortieScenario::init_hatch_trial(42, HatchTrial::Beam).unwrap();
    let mut task = GroundNavigationTask::new(PILOT, GroundDestination::Hatch);
    let mut o = state.ground_task_observation(0);
    assert!(task.step(&o).brake_held);
    o.flight.pilot.tick += 1;
    o.flight.pilot.balanced = false;
    o.flight.pilot.hand = Some(SurfaceHand::Lost(GripLoss::KnockedDown));
    o.posture = None;
    let recover = task.step(&o);
    assert!(!recover.brake_held);
    assert!(recover.primary_held);
    assert_eq!(task.telemetry().goal, GroundGoal::GetUp);
    assert!(task.telemetry().clearance.is_none());

    let mut recovered = state.ground_task_observation(0);
    recovered.flight.pilot.tick += 90;
    // If the door is still blocked, the same load is worth trying again.
    assert!(task.clone().step(&recovered).brake_held);
    // If it moved while we were down, leave it alone.
    recovered.flight.pilot.boarding_hatches[0] = recovered.flight.pilot.hatch;
    recovered.flight.pilot.transfer = TransferResult::Ready;
    assert!(!task.step(&recovered).brake_held);
    assert!(task.telemetry().clearance.is_none());
}
