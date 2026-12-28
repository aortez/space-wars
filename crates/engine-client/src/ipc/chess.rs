//! Activations of chess's controls. The host gives chess the control's
//! target at its next update, as chess takes taps, so `ui activate`
//! answers once the host has, with what the activation did.

use super::*;
use std::time::Instant;

/// How long `ui activate` waits for the host to give chess a target.
const WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct ChessActivation {
    waiting: Option<Waiting>,
}

/// An activation that the host has yet to answer.
struct Waiting {
    control_id: String,
    serial: u64,
    response: ResponseWriter,
    asked: Instant,
}

impl ChessActivation {
    /// Asks the host to give chess `target`, which `control_id` names on
    /// the screen `state` shows, and answers `response` once the host has.
    pub(super) fn ask(
        &mut self,
        control_id: String,
        target: scenario_chess::Target,
        response: ResponseWriter,
        state: UiState,
        scenario_controls: &host::SharedScenarioControls,
    ) {
        let serial = if self.waiting.is_none() {
            scenario_controls.borrow_mut().request_chess(target)
        } else {
            None
        };
        let Some(serial) = serial else {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::ActionUnavailable,
                format!("{control_id:?} must wait: the host has another request to take first"),
                Some(state),
            ));
            return;
        };
        self.waiting = Some(Waiting {
            control_id,
            serial,
            response,
            asked: Instant::now(),
        });
    }

    /// Answers the activation waiting once the host has answered it, or
    /// once it has waited too long.
    pub(super) fn tick(
        &mut self,
        window: &MainWindow,
        scenario_controls: &host::SharedScenarioControls,
        tracker: &mut UiStateTracker,
    ) {
        let Some(waiting) = &self.waiting else {
            return;
        };
        let taken = scenario_controls.borrow().chess_answer(waiting.serial);
        if taken.is_none() && waiting.asked.elapsed() < WAIT {
            return;
        }
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        let state = match ui_state(window, scenario_controls, tracker) {
            Ok(state) => state,
            Err(error) => {
                waiting.response.error(error.to_string());
                return;
            }
        };
        let id = waiting.control_id;
        let (code, message) = match taken {
            Some(true) => {
                match state.to_json() {
                    Ok(json) => waiting.response.ok(json),
                    Err(error) => waiting.response.error(error.to_string()),
                }
                return;
            }
            Some(false) => (
                ControlFailureCode::ControlUnavailable,
                format!("chess did not take {id:?}: play paused or stopped first"),
            ),
            None => {
                scenario_controls
                    .borrow_mut()
                    .withdraw_chess(waiting.serial);
                (
                    ControlFailureCode::Timeout,
                    format!("the host did not give chess {id:?} within {WAIT:?}"),
                )
            }
        };
        waiting
            .response
            .control_failure(ControlFailure::new(code, message, Some(state)));
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use engine_common::Scenario;
    use scenario_chess::menu::Row;
    use scenario_chess::{ChessAction, ChessConfig, ChessScenario, ChessState, Target};
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;

    struct TestPlatform;
    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<std::rc::Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
        }
    }

    /// The control socket's side of the client: the window, the host's
    /// controls and what the socket keeps between requests.
    struct Socket {
        window: MainWindow,
        controls: host::SharedScenarioControls,
        tracker: UiStateTracker,
        input: InputAutomation,
        chess: ChessActivation,
        scene_brain: SceneMutationPending,
    }

    impl Socket {
        /// Chess on the screen, on its menu.
        fn new(state: &ChessState) -> Self {
            slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
            let window = MainWindow::new().unwrap();
            window.set_launcher_visible(false);
            window.set_launcher_scenario("chess".into());
            window.set_runtime_diagnostics(
                "scenario=chess\nscenario_revision=3\npaused=false\nbenchmark_active=false".into(),
            );
            let controls = host::new_scenario_controls();
            controls.borrow_mut().offer_chess(state);
            let (input, gamepads) = crate::input::new_shared_input();
            Self {
                window,
                controls,
                tracker: UiStateTracker::default(),
                input: InputAutomation::new(input, gamepads),
                chess: ChessActivation::default(),
                scene_brain: SceneMutationPending::default(),
            }
        }

        /// Sends `command`, and returns the end that its answer comes to.
        fn send(&mut self, command: ControlCommand) -> UnixStream {
            let (reader, stream) = UnixStream::pair().unwrap();
            reader.set_nonblocking(true).unwrap();
            handle_request(
                &self.window,
                ControlRequest {
                    command,
                    response: ResponseWriter { stream },
                    received_at: std::time::Instant::now(),
                },
                &mut self.tracker,
                &self.controls,
                &mut self.input,
                &mut self.chess,
                &mut self.scene_brain,
            );
            reader
        }

        fn activate(&mut self, control_id: &str) -> UnixStream {
            let request = UiActivateRequest::new(control_id);
            self.send(ControlCommand::UiActivate(request))
        }

        /// One pass of the socket's timer, after the host's update.
        fn tick(&mut self) {
            self.chess
                .tick(&self.window, &self.controls, &mut self.tracker);
        }
    }

    /// What has come back on `reader` so far.
    fn answer(reader: &mut UnixStream) -> String {
        let mut reply = String::new();
        let _ = reader.read_to_string(&mut reply);
        reply
    }

    fn ui_state_of(reply: &str) -> UiState {
        UiState::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap()
    }

    fn failure_of(reply: &str) -> ControlFailure {
        ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap()
    }

    fn ids(state: &UiState) -> Vec<&str> {
        state
            .controls
            .iter()
            .map(|control| control.id.as_str())
            .collect()
    }

    #[test]
    fn ui_activate_answers_once_the_host_has_given_chess_the_control() {
        let config = ChessConfig {
            menu: true,
            ..ChessConfig::default()
        };
        let chess = &mut ChessScenario::init(config, 1);
        let socket = &mut Socket::new(chess);
        let shown = ui_state_of(&answer(&mut socket.send(ControlCommand::UiState)));
        assert_eq!(shown.screen, UiScreen::Gameplay);
        assert_eq!(
            ids(&shown),
            ["gameplay.chess.new-game", "gameplay.chess.watch"]
        );
        assert_eq!(
            shown.selected_control.as_deref(),
            Some("gameplay.chess.new-game")
        );

        // The answer waits for the host to give chess the control's target.
        let reader = &mut socket.activate("gameplay.chess.watch");
        socket.tick();
        assert_eq!(answer(reader), "");
        let target = socket.controls.borrow_mut().answer_chess(true);
        assert_eq!(target, Some(Target::Row(Row::Watch)));
        let action = ChessAction::Activate(target.unwrap()).encode();
        ChessScenario::step(chess, &[action], Duration::ZERO);
        socket.controls.borrow_mut().offer_chess(chess);
        socket.tick();
        let watching = ui_state_of(&answer(reader));
        assert_eq!(
            ids(&watching)[..2],
            [
                "gameplay.chess.duck-min.previous",
                "gameplay.chess.duck-min.next"
            ]
        );
        assert_eq!(watching.revision, shown.revision + 1);

        // One activation waits at a time, until its answer goes, even once
        // the host has answered it.
        let reader = &mut socket.activate("gameplay.chess.back");
        socket.controls.borrow_mut().answer_chess(true);
        let refused = failure_of(&answer(&mut socket.activate("gameplay.chess.start")));
        assert_eq!(refused.code, ControlFailureCode::ActionUnavailable);
        socket.tick();
        assert!(answer(reader).starts_with("ok "));

        // An answer that chess did not take it fails.
        let reader = &mut socket.activate("gameplay.chess.start");
        let refused = failure_of(&answer(&mut socket.activate("gameplay.chess.back")));
        assert_eq!(refused.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(
            socket.controls.borrow_mut().answer_chess(false),
            Some(Target::Row(Row::Start))
        );
        socket.tick();
        let dropped = failure_of(&answer(reader));
        assert_eq!(dropped.code, ControlFailureCode::ControlUnavailable);
        assert_eq!(dropped.current_state.unwrap().screen, UiScreen::Gameplay);

        // An activation that waits too long fails, and the host never gives
        // it to chess.
        let reader = &mut socket.activate("gameplay.chess.start");
        socket.tick();
        assert_eq!(answer(reader), "");
        let waiting = socket.chess.waiting.as_mut().unwrap();
        waiting.asked -= WAIT;
        socket.tick();
        assert_eq!(
            failure_of(&answer(reader)).code,
            ControlFailureCode::Timeout
        );
        assert_eq!(socket.controls.borrow_mut().answer_chess(true), None);

        // A control that chess does not show is refused as it is asked for.
        let refused = failure_of(&answer(&mut socket.activate("gameplay.chess.new-game")));
        assert_eq!(refused.code, ControlFailureCode::ControlUnavailable);
        assert!(socket.chess.waiting.is_none());
    }
}
