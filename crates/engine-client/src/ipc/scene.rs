//! Live scene inspection (`scene state`) and host-mediated scene mutations
//! (`scene brain`, `scene direct`, `scene clear`) IPC handlers.

use std::time::{Duration, Instant};

use spacewars_control::{ControlFailure, ControlFailureCode};

use super::{MainWindow, ResponseWriter, UiStateTracker, host, ui_state};

/// Maximum time scene mutations wait for the host loop to apply them.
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
pub(super) struct SceneMutationPending {
    waiting: Option<Waiting>,
}

struct Waiting {
    serial: u64,
    label: &'static str,
    response: ResponseWriter,
    deadline: Instant,
    budget: Duration,
}

impl SceneMutationPending {
    pub(super) fn is_active(&self) -> bool {
        self.waiting.is_some()
    }

    pub(super) fn ask(
        &mut self,
        request: host::SceneMutationRequest,
        received_at: Instant,
        response: ResponseWriter,
        window: &MainWindow,
        controls: &host::SharedScenarioControls,
        tracker: &mut UiStateTracker,
    ) {
        let label = request.label();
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
                format!("{label} requires an active scenario"),
                Some(ui),
            ));
            return;
        }
        if let Some(expected) = request.expected_scenario_revision()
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
        if let host::SceneMutationRequest::Direct(ref direct) = request
            && let Err(error) = direct.goal.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        if let host::SceneMutationRequest::Say(ref say) = request
            && let Err(error) = say.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        if let host::SceneMutationRequest::Camera(ref camera) = request
            && let Err(error) = camera.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        if let host::SceneMutationRequest::Cue(ref cue) = request
            && let Err(error) = cue.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        if let host::SceneMutationRequest::Sfx(ref sfx) = request
            && let Err(error) = sfx.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        if let host::SceneMutationRequest::Caption(ref caption) = request
            && let Err(error) = caption.validate()
        {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::InvalidRequest,
                error.to_string(),
                Some(ui),
            ));
            return;
        }
        let budget = request
            .timeout_ms()
            .map(|ms| Duration::from_millis(ms.max(1)).min(WAIT))
            .unwrap_or(WAIT);
        // N4: Anchor the deadline to socket receipt time so queueing latency is
        // counted against the caller's budget and expired requests never queue.
        let deadline = received_at + budget;
        if Instant::now() >= deadline {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::Timeout,
                format!("{label} expired while queued (budget {budget:?})"),
                Some(ui),
            ));
            return;
        }
        let serial = if self.waiting.is_none() {
            controls
                .borrow_mut()
                .request_scene_mutation(request, deadline)
        } else {
            None
        };
        let Some(serial) = serial else {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::ActionUnavailable,
                "Another scene mutation is already pending",
                Some(ui),
            ));
            return;
        };
        self.waiting = Some(Waiting {
            serial,
            label,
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
            .take_scene_mutation_answer(waiting.serial);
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
                controls
                    .borrow_mut()
                    .withdraw_scene_mutation(waiting.serial);
                waiting.response.control_failure(ControlFailure::new(
                    ControlFailureCode::Timeout,
                    format!(
                        "the host did not apply {} within {:?}",
                        waiting.label, waiting.budget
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
        DirectorDirective, DirectorGoal, DirectorTarget, SCENE_STATE_SCHEMA_VERSION, SceneActor,
        SceneActorController, SceneActorKind, SceneBrainRequest, SceneBrainResult,
        SceneClearRequest, SceneClearResult, SceneDirectRequest, SceneDirectResult,
        SceneLeaseStatus, SceneState,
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
            camera: None,
            audio: None,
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
                facing: None,
                saying: None,
                detail: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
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
        let mut scene_mutation = SceneMutationPending::default();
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
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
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
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        // Pending until host applies it.
        scene_mutation.tick(&window, &controls, &mut tracker);
        assert_eq!(read_reply(&mut reader), "");

        assert!(
            controls
                .borrow_mut()
                .answer_pending_scene_mutation_for_test(|r| {
                    let host::SceneMutationRequest::Brain(r) = r else {
                        panic!("expected brain request");
                    };
                    assert_eq!(r.actor, "clock.duck");
                    assert_eq!(r.brain, "duck-champion");
                    Ok(host::SceneMutationReply::Brain(SceneBrainResult {
                        schema_version: SCENE_STATE_SCHEMA_VERSION,
                        actor: "clock.duck".into(),
                        controller: SceneActorController::C3,
                        brain: Some("duck-champion".into()),
                        note: Some("applied live".into()),
                        state: sample_scene(5, Some("duck-champion")),
                    }))
                })
        );
        scene_mutation.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let result =
            SceneBrainResult::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(result.controller, SceneActorController::C3);
        assert_eq!(result.brain.as_deref(), Some("duck-champion"));
        assert_eq!(
            result.state.actors[0].brain.as_deref(),
            Some("duck-champion")
        );

        // Parse & dispatch `scene direct`.
        let direct_req = SceneDirectRequest {
            expected_scenario_revision: Some(5),
            ..SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: [12.0, -30.0] },
                    4_000,
                ),
            )
        };
        let cmd = parse_command(&format!(
            "scene direct\n{}\n",
            direct_req.to_json().unwrap()
        ))
        .unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: cmd,
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        assert!(
            controls
                .borrow_mut()
                .answer_pending_scene_mutation_for_test(|r| {
                    let host::SceneMutationRequest::Direct(r) = r else {
                        panic!("expected direct request");
                    };
                    assert_eq!(r.actor, "clock.duck");
                    assert_eq!(r.goal.directive, DirectorDirective::GoTo);
                    let mut state = sample_scene(5, Some("duck-champion"));
                    let lease = SceneLeaseStatus {
                        lease_id: 2,
                        directive: "go_to".into(),
                        target: "point(12.0,-30.0)".into(),
                        status: "active".into(),
                        remaining_ms: 4_000,
                    };
                    state.actors[0].lease = Some(lease.clone());
                    Ok(host::SceneMutationReply::Direct(SceneDirectResult {
                        schema_version: SCENE_STATE_SCHEMA_VERSION,
                        actor: "clock.duck".into(),
                        lease,
                        note: None,
                        state,
                    }))
                })
        );
        scene_mutation.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let direct_res =
            SceneDirectResult::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(direct_res.actor, "clock.duck");
        assert_eq!(direct_res.lease.status, "active");

        // Parse & dispatch `scene clear`.
        let clear_req = SceneClearRequest {
            expected_scenario_revision: Some(5),
            ..SceneClearRequest::new(Some("clock.duck".into()))
        };
        let cmd =
            parse_command(&format!("scene clear\n{}\n", clear_req.to_json().unwrap())).unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: cmd,
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        assert!(
            controls
                .borrow_mut()
                .answer_pending_scene_mutation_for_test(|r| {
                    let host::SceneMutationRequest::Clear(r) = r else {
                        panic!("expected clear request");
                    };
                    assert_eq!(r.actor.as_deref(), Some("clock.duck"));
                    Ok(host::SceneMutationReply::Clear(SceneClearResult {
                        schema_version: SCENE_STATE_SCHEMA_VERSION,
                        cleared: vec!["clock.duck".into()],
                        state: sample_scene(5, Some("duck-champion")),
                    }))
                })
        );
        scene_mutation.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let clear_res =
            SceneClearResult::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(clear_res.cleared, vec!["clock.duck".to_owned()]);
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
        let mut scene_mutation = SceneMutationPending::default();
        let mut tracker = UiStateTracker::default();

        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneState,
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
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
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::StaleRevision);

        // Invalid TTL in `scene direct` fails immediately with InvalidRequest.
        let bad_direct = SceneDirectRequest::new(
            "clock.duck",
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 10),
        );
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneDirect(bad_direct),
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::InvalidRequest);

        // N4: Request whose queueing time already exceeded `timeout_ms` fails immediately
        // with Timeout instead of receiving a fresh budget.
        let mut stale_clear = SceneClearRequest::new(None);
        stale_clear.timeout_ms = Some(10);
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneClear(stale_clear),
                response: ResponseWriter { stream },
                received_at: Instant::now() - Duration::from_millis(40),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::Timeout);

        // `scene say` round-trips through parse_command and rejects invalid TTL.
        let say_req = spacewars_control::SceneSayRequest::new("clock.duck", "Quack!", 3_000);
        let wire = format!(
            "{}\n{}\n",
            spacewars_control::SCENE_SAY_COMMAND,
            say_req.to_json().unwrap()
        );
        assert!(matches!(
            parse_command(&wire),
            Ok(ControlCommand::SceneSay(parsed)) if parsed == say_req
        ));
        let bad_say = spacewars_control::SceneSayRequest::new("clock.duck", "Too fast", 50);
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: ControlCommand::SceneSay(bad_say),
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let reply = read_reply(&mut reader);
        let failure =
            ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
        assert_eq!(failure.code, ControlFailureCode::InvalidRequest);

        // `scene camera` & `scene cue` round-trip through parse_command, handle_request,
        // host mutation queue, and SceneMutationPending::tick.
        let cam_req = spacewars_control::SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(spacewars_control::StageCameraMode::Follow),
            target: Some(DirectorTarget::Actor {
                id: "clock.duck".into(),
            }),
            targets: Vec::new(),
            zoom: Some(2.0),
            padding: None,
            offset: None,
            ease_seconds: 0.4,
            ttl_ms: Some(15_000),
            expected_scenario_revision: Some(9),
            timeout_ms: None,
        };
        let cam_wire = format!(
            "{}\n{}\n",
            spacewars_control::SCENE_CAMERA_COMMAND,
            cam_req.to_json().unwrap()
        );
        let parsed_cam = parse_command(&cam_wire).unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: parsed_cam,
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let (serial, pending_req, _) = controls.borrow_mut().take_scene_mutation().unwrap();
        assert!(matches!(
            pending_req,
            host::SceneMutationRequest::Camera(ref r) if r == &cam_req
        ));
        let cam_summary = spacewars_control::StageSessionCameraSummary {
            mode: spacewars_control::StageCameraMode::Follow,
            zoom: 2.0,
            center: [0.0, -30.0],
            easing: true,
            target_found: Some(true),
            remaining_ms: Some(15_000),
        };
        let mut cam_state = sample_scene(9, None);
        cam_state.camera = Some(cam_summary.clone());
        controls.borrow_mut().answer_scene_mutation(
            serial,
            Ok(host::SceneMutationReply::Camera(
                spacewars_control::SceneCameraResult {
                    schema_version: SCENE_STATE_SCHEMA_VERSION,
                    camera: Some(cam_summary.clone()),
                    state: cam_state,
                },
            )),
        );
        scene_mutation.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let cam_res = spacewars_control::SceneCameraResult::from_json(
            reply.trim().strip_prefix("ok ").unwrap(),
        )
        .unwrap();
        assert_eq!(cam_res.camera, Some(cam_summary));

        let cue_req = spacewars_control::SceneCueRequest::from_beats(vec![
            spacewars_control::StageBeat::Camera {
                mode: Some(spacewars_control::StageCameraMode::Wide),
                target: None,
                targets: Vec::new(),
                zoom: None,
                padding: None,
                offset: None,
                ease_seconds: 0.2,
            },
        ]);
        let cue_wire = format!(
            "{}\n{}\n",
            spacewars_control::SCENE_CUE_COMMAND,
            cue_req.to_json().unwrap()
        );
        let parsed_cue = parse_command(&cue_wire).unwrap();
        let (mut reader, stream) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        handle_request(
            &window,
            ControlRequest {
                command: parsed_cue,
                response: ResponseWriter { stream },
                received_at: Instant::now(),
            },
            &mut tracker,
            &controls,
            &mut input_automation,
            &mut chess,
            &mut scene_mutation,
        );
        let (serial, pending_req, _) = controls.borrow_mut().take_scene_mutation().unwrap();
        assert!(matches!(
            pending_req,
            host::SceneMutationRequest::Cue(ref r) if r == &cue_req
        ));
        controls.borrow_mut().answer_scene_mutation(
            serial,
            Ok(host::SceneMutationReply::Cue(
                spacewars_control::SceneCueResult {
                    schema_version: SCENE_STATE_SCHEMA_VERSION,
                    applied_beats: 1,
                    leases: std::collections::BTreeMap::new(),
                    camera: None,
                    state: sample_scene(9, None),
                },
            )),
        );
        scene_mutation.tick(&window, &controls, &mut tracker);
        let reply = read_reply(&mut reader);
        let cue_res =
            spacewars_control::SceneCueResult::from_json(reply.trim().strip_prefix("ok ").unwrap())
                .unwrap();
        assert_eq!(cue_res.applied_beats, 1);
        assert!(cue_res.camera.is_none());
    }
}
