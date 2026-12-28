//! Live scene inspection (`scene state`) and host-mediated brain hot-swap
//! (`scene brain`) IPC handlers.

use std::time::{Duration, Instant};

use spacewars_control::{ControlFailure, ControlFailureCode, SceneBrainRequest};

use super::{MainWindow, ResponseWriter, UiStateTracker, host, ui_state};

/// How long `scene brain` waits for the host loop to apply the hot-swap.
const WAIT: Duration = Duration::from_secs(3);

pub(super) fn handle_scene_state(
    window: &MainWindow,
    response: ResponseWriter,
    tracker: &mut UiStateTracker,
    controls: &host::SharedScenarioControls,
) {
    let ui = match ui_state(window, controls, tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };
    if ui.active_scenario.is_none() || ui.screen.is_launcher() {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            "Scene controls require an active scenario",
            Some(ui),
        ));
        return;
    }
    let scene = controls
        .borrow()
        .scene_state()
        .filter(|scene| Some(scene.scenario_revision) == ui.scenario_revision);
    let Some(scene) = scene else {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            "Scene state is not ready",
            Some(ui),
        ));
        return;
    };
    match scene.to_json() {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[derive(Default)]
pub(super) struct SceneBrainPending {
    waiting: Option<Waiting>,
}

struct Waiting {
    serial: u64,
    response: ResponseWriter,
    deadline: Instant,
    budget: Duration,
}

impl SceneBrainPending {
    pub(super) fn ask(
        &mut self,
        request: SceneBrainRequest,
        response: ResponseWriter,
        window: &MainWindow,
        controls: &host::SharedScenarioControls,
        tracker: &mut UiStateTracker,
    ) {
        let ui = match ui_state(window, controls, tracker) {
            Ok(state) => state,
            Err(error) => {
                response.error(error.to_string());
                return;
            }
        };
        if ui.active_scenario.is_none() || ui.screen.is_launcher() {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::ControlUnavailable,
                "Scene brain swap requires an active scenario",
                Some(ui),
            ));
            return;
        }
        if let Some(expected) = request.expected_scenario_revision
            && Some(expected) != ui.scenario_revision
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::StaleRevision,
                format!(
                    "Scenario instance changed (expected {expected}, current {:?})",
                    ui.scenario_revision
                ),
                Some(ui),
            ));
            return;
        }
        let budget = request
            .timeout_ms
            .map(|ms| Duration::from_millis(ms.max(1)).min(WAIT))
            .unwrap_or(WAIT);
        let deadline = Instant::now() + budget;
        let serial = if self.waiting.is_none() {
            controls.borrow_mut().request_scene_brain(request, deadline)
        } else {
            None
        };
        let Some(serial) = serial else {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::ActionUnavailable,
                "Another scene brain swap is already pending",
                Some(ui),
            ));
            return;
        };
        self.waiting = Some(Waiting {
            serial,
            response,
            deadline,
            budget,
        });
    }

    pub(super) fn tick(
        &mut self,
        window: &MainWindow,
        controls: &host::SharedScenarioControls,
        tracker: &mut UiStateTracker,
    ) {
        let Some(waiting) = &self.waiting else {
            return;
        };
        let answer = controls
            .borrow_mut()
            .take_scene_brain_answer(waiting.serial);
        if answer.is_none() && Instant::now() < waiting.deadline {
            return;
        }
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        let ui = ui_state(window, controls, tracker).ok();
        match answer {
            Some(Ok(result)) => match result.to_json() {
                Ok(json) => waiting.response.ok(json),
                Err(error) => waiting.response.error(error.to_string()),
            },
            Some(Err(failure)) => {
                waiting.response.control_failure(ControlFailure::new(
                    failure.code,
                    failure.message,
                    ui,
                ));
            }
            None => {
                controls.borrow_mut().withdraw_scene_brain(waiting.serial);
                waiting.response.control_failure(ControlFailure::new(
                    ControlFailureCode::Timeout,
                    format!(
                        "the host did not apply scene brain swap within {:?}",
                        waiting.budget
                    ),
                    ui,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};
    use spacewars_control::{
        SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorController, SceneActorKind,
        SceneBrainResult, SceneState,
    };

    use super::super::{
        ChessActivation, ControlCommand, ControlRequest, InputAutomation, handle_request,
        parse_command,
    };
    use super::*;

    struct TestPlatform;
    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<std::rc::Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
        }
    }

    fn sample_scene(revision: u64, brain: Option<&str>) -> SceneState {
        SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: revision,
            tick: 42,
            paused: false,
            game_over: false,
            clock: None,
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: [0.0, -30.0],
                vel: [1.0, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: Some(1.0),
                controller: if brain.is_some() {
                    SceneActorController::C3
                } else {
                    SceneActorController::Scripted
                },
                brain: brain.map(str::to_owned),
                current_goal: None,
                lease: None,
            }],
        }
    }

    fn read_reply(reader: &mut UnixStream) -> String {
        let mut reply = String::new();
        let _ = reader.read_to_string(&mut reply);
        reply
    }

    #[test]
    fn scene_state_and_brain_swap_round_trip_over_ipc() {
        let _ = slint::platform::set_platform(Box::new(TestPlatform));
        let window = MainWindow::new().unwrap();
        window.set_launcher_visible(false);
        window.set_launcher_scenario("clock".into());
        window.set_runtime_diagnostics(
            "scenario=clock\nscenario_revision=5\npaused=false\nbenchmark_active=false".into(),
        );
        let controls = host::new_scenario_controls();
        controls
            .borrow_mut()
            .set_scene_state_for_test(sample_scene(5, None));
        let (input, gamepads) = crate::input::new_shared_input();
        let mut input_automation = InputAutomation::new(input, gamepads);
        let mut chess = ChessActivation::default();
        let mut scene_brain = SceneBrainPending::default();
        let mut tracker = UiStateTracker::default();

        // Parse & dispatch `scene state`.
        let cmd = parse_command("scene state\n").unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: cmd,
                response: ResponseWriter { stream },
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_brain,
        );
        let reply = read_reply(&mut reader);
        let state = SceneState::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(state.scenario, "clock");
        assert_eq!(state.scenario_revision, 5);
        assert_eq!(state.actors.len(), 1);

        // Parse & dispatch `scene brain`.
        let req = SceneBrainRequest {
            expected_scenario_revision: Some(5),
            ..SceneBrainRequest::new("clock.duck", "duck-champion")
        };
        let cmd = parse_command(&format!("scene brain\n{}\n", req.to_json().unwrap())).unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: cmd,
                response: ResponseWriter { stream },
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_brain,
        );
        // Pending until host applies it.
        scene_brain.tick(&window, &controls, &mut tracker);
        assert_eq!(read_reply(&mut reader), "");

        assert!(
            controls
                .borrow_mut()
                .answer_pending_scene_brain_for_test(|r| {
                    assert_eq!(r.actor, "clock.duck");
                    assert_eq!(r.brain, "duck-champion");
                    Ok(SceneBrainResult {
                        schema_version: SCENE_STATE_SCHEMA_VERSION,
                        actor: "clock.duck".into(),
                        controller: SceneActorController::C3,
                        brain: Some("duck-champion".into()),
                        note: Some("applied live".into()),
                        state: sample_scene(5, Some("duck-champion")),
                    })
                })
        );
        scene_brain.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let result =
            SceneBrainResult::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(result.controller, SceneActorController::C3);
        assert_eq!(result.brain.as_deref(), Some("duck-champion"));
        assert_eq!(
            result.state.actors[0].brain.as_deref(),
            Some("duck-champion")
        );
    }

    #[test]
    fn scene_state_rejects_launcher_and_stale_brain_revision() {
        let _ = slint::platform::set_platform(Box::new(TestPlatform));
        let window = MainWindow::new().unwrap();
        window.set_launcher_visible(true);
        let controls = host::new_scenario_controls();
        let (input, gamepads) = crate::input::new_shared_input();
        let mut input_automation = InputAutomation::new(input, gamepads);
        let mut chess = ChessActivation::default();
        let mut scene_brain = SceneBrainPending::default();
        let mut tracker = UiStateTracker::default();

        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneState,
                response: ResponseWriter { stream },
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_brain,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::ControlUnavailable);

        // Active scenario with stale expected revision.
        window.set_launcher_visible(false);
        window.set_runtime_diagnostics(
            "scenario=clock\nscenario_revision=9\npaused=false\nbenchmark_active=false".into(),
        );
        let mut req = SceneBrainRequest::new("clock.duck", "scripted");
        req.expected_scenario_revision = Some(4);
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneBrain(req),
                response: ResponseWriter { stream },
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_brain,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::StaleRevision);
    }
}
