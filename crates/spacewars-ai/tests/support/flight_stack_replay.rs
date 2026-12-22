//! The gameplay driver flies an archived closed-loop trace of the learned
//! stack: the training harness's evaluation of a development case, replayed
//! through the live-state observation and motor-input paths with the goal
//! issued each tick as a host issues it.
//!
//! The archived fixtures were recorded before #935 under glibc 2.43's C math
//! library, whereas simulation and inference now use pure-Rust `libm` so every
//! host plays identically. Last-bit rounding differences from the recording
//! host's `tanhf` and `sincosf` can shift inferred actions or spinning-frame
//! target positions by a few ULPs, so the replay holds the archived trace to
//! tight tolerances from the first difference on and still verifies exact
//! bit-for-bit self-replay of the current environment.
use scenario_spacewars::surface_sortie::flight_environment::{
    FlightAction, FlightEnvironment, FlightOutcome, FlightTrace,
};
use spacewars_ai::flight_stack::{FlightStack, FlightStackDriver, GoalOutcome, NavigationGoal};

/// The largest difference an action may show from the archived one when
/// replaying a trace recorded under a different math library.
pub const ACTION_TOLERANCE: f32 = 1e-3;
/// The largest distance of the ship's center of mass or spinning-frame target
/// from its archived position when replaying a trace recorded under a different
/// math library.
pub const POSITION_TOLERANCE: f32 = 1e-2;
/// How many ticks the arrival may move on such a replay.
pub const TICK_TOLERANCE: usize = 4;

/// Verifies that stepping the archived actions reproduces the archived trace
/// within `POSITION_TOLERANCE` (matching exact progress, evidence and errors),
/// and that the current environment replays its own recorded trace bit-for-bit.
fn verify_open_loop_replay(trace: &FlightTrace) {
    match FlightEnvironment::replay(trace) {
        Ok(_) => return,
        Err("flight step replay mismatch") => {}
        Err(other) => panic!("unexpected flight replay error: {other}"),
    }
    let mut env = FlightEnvironment::new(trace.task.clone()).unwrap();
    assert_eq!(
        env.frame(),
        &trace.initial,
        "initial flight replay mismatch"
    );
    for (tick, expected) in trace.steps.iter().enumerate() {
        for edit in &expected.terrain_edits {
            env.queue_terrain_edit(*edit).unwrap();
        }
        let action = expected.action.unwrap_or(FlightAction {
            steering: f32::NAN,
            ..Default::default()
        });
        let got = env.step(action).unwrap();
        assert_eq!(got.error, expected.error, "open-loop tick {tick} error");
        assert_eq!(
            got.progress, expected.progress,
            "open-loop tick {tick} progress"
        );
        assert_eq!(
            got.evidence, expected.evidence,
            "open-loop tick {tick} evidence"
        );
        match (&got.frame, &expected.frame) {
            (Some(actual), Some(archived)) => {
                let ship = actual.center_of_mass.distance_to(archived.center_of_mass);
                assert!(
                    ship <= POSITION_TOLERANCE,
                    "open-loop tick {tick}: ship drifted {ship} from archived position"
                );
                let target = actual.target_position.distance_to(archived.target_position);
                assert!(
                    target <= POSITION_TOLERANCE,
                    "open-loop tick {tick}: target drifted {target} from archived position"
                );
            }
            (None, None) => {}
            _ => panic!("open-loop tick {tick}: frame presence mismatch"),
        }
    }
    FlightEnvironment::replay(env.trace()).unwrap();
}

/// Flies the archived task with the driver and holds it to the archive:
/// exactly while the current math library reproduces the archived inference,
/// within the tolerances from the first difference on. The archive's leading
/// neutral steps, a settle the harness flew under neutral controls before the
/// stack took the ship, are stepped as recorded and must reproduce exactly,
/// since nothing in them is inferred. `goal` issues the goal for the
/// environment's current state, as the host that flew the case issued it.
pub fn drive_archived_trace(
    trace: &FlightTrace,
    stack: &FlightStack,
    goal: impl Fn(&FlightEnvironment) -> NavigationGoal,
) {
    verify_open_loop_replay(trace);
    let mut env = FlightEnvironment::new(trace.task.clone()).unwrap();
    let settle = trace
        .steps
        .iter()
        .take_while(|step| step.action == Some(FlightAction::default()))
        .count();
    for (tick, archived) in trace.steps[..settle].iter().enumerate() {
        let step = env.step(FlightAction::default()).unwrap();
        assert_eq!(step, archived, "settle tick {tick}");
    }
    let mut driver = FlightStackDriver::new(0).unwrap();
    let mut exact = true;
    let mut flown = settle;
    while env.progress().outcome.is_none() {
        let tick = flown;
        let decision = driver.decide(stack, env.state(), goal(&env)).unwrap();
        let archived = trace.steps.get(tick);
        let step = env.step(decision.action).unwrap();
        if exact
            && archived
                .is_none_or(|archived| archived.action != Some(decision.action) || archived != step)
        {
            // The first difference is where this host's math library or
            // inference implementation parts from the recording host's; from
            // here the flight is held to the tolerances.
            exact = false;
            eprintln!(
                "tick {tick}: inference does not reproduce the archived action \
                 ({:?} against the archived {:?}); holding the flight to the \
                 tolerances",
                decision.action,
                archived.and_then(|step| step.action)
            );
        }
        if exact {
            // Equal to the archive, action and step alike.
        } else if let Some(archived) = archived {
            if let Some(action) = archived.action {
                assert!(
                    within(decision.action, action, ACTION_TOLERANCE),
                    "tick {tick}: the action {:?} strays from the archived {action:?}",
                    decision.action
                );
            }
            if let (Some(frame), Some(archived)) = (&step.frame, &archived.frame) {
                let distance = frame.center_of_mass.distance_to(archived.center_of_mass);
                assert!(
                    distance <= POSITION_TOLERANCE,
                    "tick {tick}: the ship is {distance} from its archived position"
                );
            }
        } else {
            assert!(
                tick < trace.steps.len() + TICK_TOLERANCE,
                "tick {tick}: the flight runs past the archive"
            );
        }
        flown += 1;
    }
    assert_eq!(env.progress().outcome, Some(FlightOutcome::Success));
    if exact {
        assert_eq!(flown, trace.steps.len());
    } else {
        assert!(
            flown.abs_diff(trace.steps.len()) <= TICK_TOLERANCE,
            "flown {flown} ticks against the archived {}",
            trace.steps.len()
        );
    }
    let decision = driver.decide(stack, env.state(), goal(&env)).unwrap();
    assert_eq!(decision.progress.outcome, Some(GoalOutcome::Arrived));
    assert_eq!(decision.progress.elapsed_ticks as usize, flown - settle);
}

fn within(a: FlightAction, b: FlightAction, tolerance: f32) -> bool {
    (a.steering - b.steering).abs() <= tolerance
        && (a.thrust - b.thrust).abs() <= tolerance
        && (a.brake - b.brake).abs() <= tolerance
}
