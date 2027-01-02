#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::mpsc;
#[cfg(unix)]
use std::thread;
#[cfg(unix)]
use std::time::{Duration, Instant};

use engine_common::DEFAULT_CONTROL_SOCKET;
use slint::Timer;
#[cfg(unix)]
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, TimerMode};
#[cfg(unix)]
use spacewars_control::{
    CLOCK_MESSAGE_COMMAND, CLOCK_PRESENTS_COMMAND, CLOCK_STATE_COMMAND, CLOCK_TRIGGER_COMMAND,
    ClockMessageRequest, ClockPresentsRequest, ClockState, ClockTriggerRequest, ControlFailure,
    ControlFailureCode, HOST_LAUNCH_COMMAND, HOST_PAUSE_COMMAND, HOST_SCENARIOS_COMMAND,
    HOST_SCENARIOS_SCHEMA_VERSION, HOST_TRAINING_COMMAND, HostLaunchRequest, HostPauseRequest,
    HostScenarioInfo, HostScenariosState, HostTrainingRequest, ProtocolError, RuntimeStatus,
    SCENE_BRAIN_COMMAND, SCENE_CAMERA_COMMAND, SCENE_CAPTION_COMMAND, SCENE_CLEAR_COMMAND,
    SCENE_CUE_COMMAND, SCENE_DIRECT_COMMAND, SCENE_SAY_COMMAND, SCENE_SFX_COMMAND,
    SCENE_STATE_COMMAND, ScenarioCategory, SceneBrainRequest, SceneCameraRequest,
    SceneCaptionRequest, SceneClearRequest, SceneCueRequest, SceneDirectRequest, SceneSayRequest,
    SceneSfxRequest, UI_ACTIVATE_COMMAND, UI_PRESS_COMMAND, UI_STATE_COMMAND,
    UI_STATE_SCHEMA_VERSION, UiAction, UiActivateRequest, UiControl, UiPressRequest, UiScreen,
    UiState, parse_runtime_status,
};

#[cfg(unix)]
use crate::ui_inventory::{
    ScreenVisibility, UiInventoryContext, classify_screen, inventory_for_screen,
};
use crate::{MainWindow, host};

#[cfg(unix)]
mod chess;
#[cfg(unix)]
mod input;
#[cfg(unix)]
mod scene;
#[cfg(unix)]
mod screenshot;
#[cfg(unix)]
use chess::ChessActivation;
#[cfg(unix)]
use input::InputAutomation;
#[cfg(unix)]
use scene::SceneMutationPending;
#[cfg(unix)]
use spacewars_control::{INPUT_PRESS_COMMAND, InputPressRequest};

#[cfg(unix)]
#[derive(Debug)]
struct ControlRequest {
    command: ControlCommand,
    response: ResponseWriter,
    received_at: Instant,
}

#[cfg(unix)]
#[derive(Debug)]
enum ControlCommand {
    Health(spacewars_control::HealthRequest),
    InputPress(InputPressRequest),
    Screenshot { output: PathBuf },
    Status,
    UiState,
    UiPress(UiPressRequest),
    UiActivate(UiActivateRequest),
    HostPause(HostPauseRequest),
    HostScenarios,
    HostLaunch(HostLaunchRequest),
    HostTraining(HostTrainingRequest),
    ClockState,
    ClockTrigger(ClockTriggerRequest),
    ClockMessage(ClockMessageRequest),
    ClockPresents(ClockPresentsRequest),
    SceneState,
    SceneBrain(SceneBrainRequest),
    SceneDirect(SceneDirectRequest),
    SceneClear(SceneClearRequest),
    SceneSay(SceneSayRequest),
    SceneCamera(SceneCameraRequest),
    SceneCue(SceneCueRequest),
    SceneSfx(SceneSfxRequest),
    SceneCaption(SceneCaptionRequest),
    HostBenchmark,
    RasterUpload(crate::raster::publication::UploadFormat),
    RasterTextures(crate::raster::texture_upload::Mode),
    GpuScene(crate::gpu_scene::Mode),
    GpuStream(crate::gpu_scene::StreamMode),
    GpuStrokes(crate::gpu_scene::StrokeMode),
    GpuJoins(crate::gpu_scene::JoinMode),
    GpuStrokeWriter(crate::gpu_scene::StrokeWriter),
    GpuAdmission(crate::gpu_scene::AdmissionMode),
    GpuPlan(crate::gpu_scene::PlanMode),
    GpuSource(crate::gpu_scene::SourceMode),
    GpuText(crate::gpu_text::Mode),
    CameraZoom(crate::camera_probe::ZoomMode),
    RenderTrace(&'static str),
    ClockBenchmark(crate::client_scenarios::ClockBenchmarkConfig),
}

#[cfg(unix)]
#[derive(Debug)]
enum CommandParseError {
    Legacy(String),
    Structured(Box<ControlFailure>),
}

#[cfg(unix)]
enum ClockMutation {
    Trigger(ClockTriggerRequest),
    Message(ClockMessageRequest),
    Presents(ClockPresentsRequest),
}

#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct UiStateObservation {
    screen: UiScreen,
    active_scenario: Option<String>,
    selected_scenario: String,
    selected_control: Option<String>,
    controls: Vec<UiControl>,
    actions: Vec<UiAction>,
    scenario_revision: Option<u64>,
    paused: bool,
    benchmark_active: bool,
    error: Option<String>,
}

#[cfg(unix)]
#[derive(Debug, Default)]
struct UiStateTracker {
    revision: u64,
    last_observation: Option<UiStateObservation>,
}

#[cfg(unix)]
impl UiStateTracker {
    fn observe(&mut self, observation: UiStateObservation) -> UiState {
        if self.last_observation.as_ref() != Some(&observation) {
            self.revision = self.revision.saturating_add(1);
            self.last_observation = Some(observation.clone());
        }

        UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: self.revision,
            screen: observation.screen,
            active_scenario: observation.active_scenario,
            selected_scenario: observation.selected_scenario,
            selected_control: observation.selected_control,
            controls: observation.controls,
            actions: observation.actions,
            scenario_revision: observation.scenario_revision,
            paused: observation.paused,
            benchmark_active: observation.benchmark_active,
            error: observation.error,
        }
    }
}

#[cfg(unix)]
#[derive(Debug)]
struct ResponseWriter {
    stream: std::os::unix::net::UnixStream,
}

#[cfg(unix)]
impl ResponseWriter {
    fn ok(mut self, message: impl AsRef<str>) {
        let _ = writeln!(self.stream, "ok {}", message.as_ref());
    }

    fn error(mut self, message: impl AsRef<str>) {
        let _ = writeln!(self.stream, "error {}", message.as_ref());
    }

    fn control_failure(self, failure: ControlFailure) {
        match failure.to_json() {
            Ok(json) => self.error(json),
            Err(error) => self.error(error.to_string()),
        }
    }
}

pub fn control_socket_path() -> PathBuf {
    std::env::var_os("SPACEWARS_CONTROL_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_CONTROL_SOCKET))
}

#[cfg(unix)]
fn health_state(nonce: u64) -> spacewars_control::HealthState {
    thread_local! { static RESPONSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
    let ui_responses = RESPONSES.with(|count| {
        let next = count.get().saturating_add(1);
        count.set(next);
        next
    });
    #[cfg(all(target_os = "linux", feature = "pi-kiosk"))]
    let presented_frames = i_slint_backend_linuxkms::profiling::presented_frames();
    #[cfg(not(all(target_os = "linux", feature = "pi-kiosk")))]
    let presented_frames = None;
    spacewars_control::HealthState {
        schema_version: spacewars_control::HEALTH_SCHEMA_VERSION,
        nonce,
        process_id: std::process::id(),
        build_revision: env!("SPACEWARS_BUILD_REVISION").into(),
        ui_responses,
        presented_frames,
    }
}

#[cfg(unix)]
thread_local! {
    static IPC_DRAIN_HOOK: std::cell::RefCell<Option<std::rc::Rc<dyn Fn()>>> =
        const { std::cell::RefCell::new(None) };
    static IPC_FAST_POLL_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(unix)]
fn drain_ipc_on_ui_thread() {
    let hook = IPC_DRAIN_HOOK.with(|slot| slot.borrow().clone());
    if let Some(drain) = hook {
        drain();
    }
}

#[cfg(unix)]
fn schedule_fast_ipc_followup() {
    let already = IPC_FAST_POLL_ARMED.with(|flag| flag.replace(true));
    if !already {
        Timer::single_shot(Duration::from_millis(8), || {
            IPC_FAST_POLL_ARMED.with(|flag| flag.set(false));
            drain_ipc_on_ui_thread();
        });
    }
}

#[cfg(unix)]
pub fn start_control_server(
    window: &MainWindow,
    socket_path: PathBuf,
    scenario_controls: host::SharedScenarioControls,
    input: crate::input::SharedInput,
    gamepads: crate::input::SharedGamepadInput,
) -> Option<Timer> {
    let (tx, rx) = mpsc::channel();
    if let Err(err) = spawn_listener(socket_path.clone(), tx) {
        tracing::warn!(
            path = %socket_path.display(),
            error = %err,
            "failed to start control socket."
        );
        return None;
    }

    struct IpcLoopState {
        rx: mpsc::Receiver<ControlRequest>,
        ui_state_tracker: UiStateTracker,
        input_automation: InputAutomation,
        chess_activation: ChessActivation,
        scene_mutation_pending: SceneMutationPending,
    }

    let state = std::rc::Rc::new(std::cell::RefCell::new(IpcLoopState {
        rx,
        ui_state_tracker: UiStateTracker::default(),
        input_automation: InputAutomation::new(input, gamepads),
        chess_activation: ChessActivation::default(),
        scene_mutation_pending: SceneMutationPending::default(),
    }));
    let weak_window = window.as_weak();
    let drain: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || {
        let Some(window) = weak_window.upgrade() else {
            IPC_DRAIN_HOOK.with(|slot| *slot.borrow_mut() = None);
            return;
        };
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        let IpcLoopState {
            rx,
            ui_state_tracker,
            input_automation,
            chess_activation,
            scene_mutation_pending,
        } = &mut *state;
        input_automation.tick(&window, &scenario_controls, ui_state_tracker);
        chess_activation.tick(&window, &scenario_controls, ui_state_tracker);
        scene_mutation_pending.tick(&window, &scenario_controls, ui_state_tracker);
        while let Ok(request) = rx.try_recv() {
            handle_request(
                &window,
                request,
                ui_state_tracker,
                &scenario_controls,
                input_automation,
                chess_activation,
                scene_mutation_pending,
            );
        }
        if scene_mutation_pending.is_active() {
            schedule_fast_ipc_followup();
        }
    });
    IPC_DRAIN_HOOK.with(|slot| *slot.borrow_mut() = Some(std::rc::Rc::clone(&drain)));

    // Idle fallback timer stays at 50 ms so quiescent windows incur zero extra
    // wakeups; incoming socket traffic wakes the UI loop immediately via
    // `invoke_from_event_loop` and fast-polls only while a mutation is pending.
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        drain();
    });

    Some(timer)
}

#[cfg(not(unix))]
pub fn start_control_server(
    _window: &MainWindow,
    _socket_path: PathBuf,
    _scenario_controls: host::SharedScenarioControls,
    _input: crate::input::SharedInput,
    _gamepads: crate::input::SharedGamepadInput,
) -> Option<Timer> {
    tracing::info!("control socket is unavailable on this platform.");
    None
}

#[cfg(unix)]
fn spawn_listener(
    socket_path: PathBuf,
    tx: mpsc::Sender<ControlRequest>,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    if let Some(parent) = socket_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if socket_path.exists() {
        fs::remove_file(&socket_path)?;
    }

    let listener = UnixListener::bind(&socket_path)?;
    let mode = if socket_path == Path::new(spacewars_control::KIOSK_CONTROL_SOCKET) {
        // The runtime directory is owned by the kiosk service. Its group also
        // admits the independent root service with its restricted capabilities.
        0o660
    } else {
        0o600
    };
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(mode))?;
    tracing::info!(path = %socket_path.display(), "control socket listening.");

    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => handle_stream(stream, &tx),
                Err(err) => tracing::warn!(error = %err, "control socket accept failed."),
            }
        }
    });

    Ok(())
}

#[cfg(unix)]
fn handle_stream(mut stream: std::os::unix::net::UnixStream, tx: &mpsc::Sender<ControlRequest>) {
    let mut body = String::new();
    if let Err(err) = stream.read_to_string(&mut body) {
        let _ = writeln!(stream, "error failed to read command: {err}");
        return;
    }

    let received_at = Instant::now();
    let response = ResponseWriter { stream };
    let command = match parse_command(&body) {
        Ok(command) => command,
        Err(CommandParseError::Legacy(message)) => {
            response.error(message);
            return;
        }
        Err(CommandParseError::Structured(failure)) => {
            response.control_failure(*failure);
            return;
        }
    };

    let wake_immediately = matches!(
        command,
        ControlCommand::SceneState
            | ControlCommand::SceneBrain(_)
            | ControlCommand::SceneDirect(_)
            | ControlCommand::SceneClear(_)
            | ControlCommand::SceneSay(_)
            | ControlCommand::SceneCamera(_)
            | ControlCommand::SceneCue(_)
            | ControlCommand::SceneSfx(_)
            | ControlCommand::SceneCaption(_)
    );
    if let Err(err) = tx.send(ControlRequest {
        command,
        response,
        received_at,
    }) {
        err.0
            .response
            .error("control socket request dropped because UI loop is unavailable");
        tracing::warn!("control socket request dropped because UI loop is unavailable.");
    } else if wake_immediately {
        let _ = slint::invoke_from_event_loop(drain_ipc_on_ui_thread);
    }
}

#[cfg(unix)]
fn parse_command(body: &str) -> Result<ControlCommand, CommandParseError> {
    let mut lines = body.lines();
    match lines.next() {
        Some(spacewars_control::HEALTH_COMMAND) => {
            let payload = lines
                .next()
                .ok_or_else(|| invalid_mutation_request("health requires one JSON request line"))?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "health accepts exactly one JSON request line",
                ));
            }
            spacewars_control::HealthRequest::from_json(payload)
                .map(ControlCommand::Health)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(INPUT_PRESS_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("input press requires one JSON request line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "input press accepts exactly one JSON request line",
                ));
            }
            InputPressRequest::from_json(payload)
                .map(ControlCommand::InputPress)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some("screenshot") => {
            let Some(output) = lines.next() else {
                return Err(CommandParseError::Legacy(
                    "missing screenshot output path".into(),
                ));
            };
            if output.is_empty() {
                return Err(CommandParseError::Legacy(
                    "screenshot output path must not be empty".into(),
                ));
            }
            if lines.next().is_some() {
                return Err(CommandParseError::Legacy("too many command lines".into()));
            }
            Ok(ControlCommand::Screenshot {
                output: PathBuf::from(output),
            })
        }
        Some("status") => {
            if lines.next().is_some() {
                return Err(CommandParseError::Legacy("too many command lines".into()));
            }
            Ok(ControlCommand::Status)
        }
        Some(UI_STATE_COMMAND) => {
            if lines.next().is_some() {
                return Err(CommandParseError::Legacy("too many command lines".into()));
            }
            Ok(ControlCommand::UiState)
        }
        Some(UI_PRESS_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("ui press requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "ui press accepts exactly one JSON request line",
                ));
            }
            UiPressRequest::from_json(payload)
                .map(ControlCommand::UiPress)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(UI_ACTIVATE_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("ui activate requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "ui activate accepts exactly one JSON request line",
                ));
            }
            UiActivateRequest::from_json(payload)
                .map(ControlCommand::UiActivate)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(HOST_PAUSE_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("host pause requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "host pause accepts exactly one JSON request line",
                ));
            }
            HostPauseRequest::from_json(payload)
                .map(ControlCommand::HostPause)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(HOST_SCENARIOS_COMMAND) => {
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "host scenarios takes no arguments",
                ));
            }
            Ok(ControlCommand::HostScenarios)
        }
        Some(HOST_LAUNCH_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("host launch requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "host launch accepts exactly one JSON request line",
                ));
            }
            HostLaunchRequest::from_json(payload)
                .map(ControlCommand::HostLaunch)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(HOST_TRAINING_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("host training requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "host training accepts exactly one JSON request line",
                ));
            }
            HostTrainingRequest::from_json(payload)
                .map(ControlCommand::HostTraining)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(CLOCK_STATE_COMMAND) => {
            if lines.next().is_some() {
                return Err(invalid_mutation_request("clock state takes no arguments"));
            }
            Ok(ControlCommand::ClockState)
        }
        Some(CLOCK_TRIGGER_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("clock trigger requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "clock trigger accepts exactly one JSON request line",
                ));
            }
            ClockTriggerRequest::from_json(payload)
                .map(ControlCommand::ClockTrigger)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(CLOCK_MESSAGE_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("clock message requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "clock message accepts exactly one JSON request line",
                ));
            }
            ClockMessageRequest::from_json(payload)
                .map(ControlCommand::ClockMessage)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(CLOCK_PRESENTS_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request(
                    "clock presents requires a JSON request on the second line",
                )
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "clock presents accepts exactly one JSON request line",
                ));
            }
            ClockPresentsRequest::from_json(payload)
                .map(ControlCommand::ClockPresents)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_STATE_COMMAND) => {
            if lines.next().is_some() {
                return Err(invalid_mutation_request("scene state takes no arguments"));
            }
            Ok(ControlCommand::SceneState)
        }
        Some(SCENE_BRAIN_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene brain requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene brain accepts exactly one JSON request line",
                ));
            }
            SceneBrainRequest::from_json(payload)
                .map(ControlCommand::SceneBrain)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_DIRECT_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene direct requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene direct accepts exactly one JSON request line",
                ));
            }
            SceneDirectRequest::from_json(payload)
                .map(ControlCommand::SceneDirect)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_CLEAR_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene clear requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene clear accepts exactly one JSON request line",
                ));
            }
            SceneClearRequest::from_json(payload)
                .map(ControlCommand::SceneClear)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_SAY_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene say requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene say accepts exactly one JSON request line",
                ));
            }
            SceneSayRequest::from_json(payload)
                .map(ControlCommand::SceneSay)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_CAMERA_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene camera requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene camera accepts exactly one JSON request line",
                ));
            }
            SceneCameraRequest::from_json(payload)
                .map(ControlCommand::SceneCamera)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_CUE_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene cue requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene cue accepts exactly one JSON request line",
                ));
            }
            SceneCueRequest::from_json(payload)
                .map(ControlCommand::SceneCue)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_SFX_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene sfx requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene sfx accepts exactly one JSON request line",
                ));
            }
            SceneSfxRequest::from_json(payload)
                .map(ControlCommand::SceneSfx)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some(SCENE_CAPTION_COMMAND) => {
            let payload = lines.next().ok_or_else(|| {
                invalid_mutation_request("scene caption requires a JSON request on the second line")
            })?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "scene caption accepts exactly one JSON request line",
                ));
            }
            SceneCaptionRequest::from_json(payload)
                .map(ControlCommand::SceneCaption)
                .map_err(|error| invalid_mutation_request(error.to_string()))
        }
        Some("host benchmark") => {
            if lines.next().is_some() {
                return Err(CommandParseError::Legacy("too many command lines".into()));
            }
            Ok(ControlCommand::HostBenchmark)
        }
        Some("host raster-upload") => {
            let value = lines
                .next()
                .ok_or_else(|| invalid_mutation_request("missing rgb or rgba"))?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "raster-upload accepts exactly one format line",
                ));
            }
            crate::raster::publication::UploadFormat::parse(value)
                .map(ControlCommand::RasterUpload)
                .map_err(invalid_mutation_request)
        }
        Some("host raster-textures") => {
            let value = lines
                .next()
                .ok_or_else(|| invalid_mutation_request("missing texture mode"))?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "raster-textures accepts exactly one mode line",
                ));
            }
            crate::raster::texture_upload::Mode::parse(value)
                .map(ControlCommand::RasterTextures)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-scene") => {
            let mode = match lines.next() {
                Some("on" | "triangles") => crate::gpu_scene::Mode::Triangles,
                Some("paths") => crate::gpu_scene::Mode::Paths,
                Some("circles") => crate::gpu_scene::Mode::Circles,
                Some("retained") => crate::gpu_scene::Mode::Retained,
                Some("retained-cold") => crate::gpu_scene::Mode::RetainedCold,
                Some("retained-adaptive") => crate::gpu_scene::Mode::RetainedAdaptive,
                Some("retained-zoom") => crate::gpu_scene::Mode::RetainedZoom,
                Some("retained-hybrid") => crate::gpu_scene::Mode::RetainedHybrid,
                Some("retained-outlines") => crate::gpu_scene::Mode::RetainedOutlines,
                Some("retained-paced") => crate::gpu_scene::Mode::RetainedPaced,
                Some("retained-memoized") => crate::gpu_scene::Mode::RetainedMemoized,
                Some("retained-scan") => crate::gpu_scene::Mode::RetainedScan,
                Some("retained-ranges") => crate::gpu_scene::Mode::RetainedRanges,
                Some("retained-culled") => crate::gpu_scene::Mode::RetainedCulled,
                Some("retained-resident") => crate::gpu_scene::Mode::RetainedResident,
                Some("retained-resident-passes") => crate::gpu_scene::Mode::RetainedResidentPasses,
                Some("retained-resident-buffers") => {
                    crate::gpu_scene::Mode::RetainedResidentBuffers
                }
                Some("retained-resident-uniforms") => {
                    crate::gpu_scene::Mode::RetainedResidentUniforms
                }
                Some("off") => crate::gpu_scene::Mode::Off,
                _ => {
                    return Err(invalid_mutation_request(
                        "gpu-scene requires triangles, circles, retained, retained-cold, retained-adaptive, retained-zoom, retained-hybrid, retained-outlines, retained-paced, retained-memoized, retained-scan, retained-ranges, retained-culled, retained-resident, retained-resident-passes, retained-resident-buffers, retained-resident-uniforms, paths or off (on selects triangles)",
                    ));
                }
            };
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-scene accepts exactly one mode line",
                ));
            }
            Ok(ControlCommand::GpuScene(mode))
        }
        Some("host gpu-stream") => {
            let value = lines
                .next()
                .ok_or_else(|| invalid_mutation_request("missing stream policy"))?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-stream accepts exactly one policy line",
                ));
            }
            crate::gpu_scene::StreamMode::parse(value)
                .map(ControlCommand::GpuStream)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-strokes") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-strokes accepts exactly one mode line",
                ));
            }
            crate::gpu_scene::StrokeMode::parse(value)
                .map(ControlCommand::GpuStrokes)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-joins") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-joins accepts exactly one mode line",
                ));
            }
            crate::gpu_scene::JoinMode::parse(value)
                .map(ControlCommand::GpuJoins)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-stroke-writer") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-stroke-writer accepts exactly one mode line",
                ));
            }
            crate::gpu_scene::StrokeWriter::parse(value)
                .map(ControlCommand::GpuStrokeWriter)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-admission") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-admission accepts exactly one policy line",
                ));
            }
            crate::gpu_scene::AdmissionMode::parse(value)
                .map(ControlCommand::GpuAdmission)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-plan") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-plan accepts exactly one policy line",
                ));
            }
            crate::gpu_scene::PlanMode::parse(value)
                .map(ControlCommand::GpuPlan)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-source") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-source accepts exactly one policy line",
                ));
            }
            crate::gpu_scene::SourceMode::parse(value)
                .map(ControlCommand::GpuSource)
                .map_err(invalid_mutation_request)
        }
        Some("host gpu-text") => {
            let value = lines.next().unwrap_or_default();
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "gpu-text accepts exactly one mode line",
                ));
            }
            crate::gpu_text::Mode::parse(value)
                .map(ControlCommand::GpuText)
                .map_err(invalid_mutation_request)
        }
        Some("host camera-zoom" | "host gpu-zoom") => {
            let value = lines
                .next()
                .ok_or_else(|| invalid_mutation_request("missing zoom mode"))?;
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "camera-zoom accepts exactly one mode line",
                ));
            }
            crate::camera_probe::ZoomMode::parse(value)
                .map(ControlCommand::CameraZoom)
                .map_err(invalid_mutation_request)
        }
        Some("host render-trace") => {
            let command = match lines.next() {
                Some("start") => "start",
                Some("start-text") => "start-text",
                Some("start-work") => "start-work",
                Some("start-geometry") => "start-geometry",
                Some("read") => "read",
                Some("cancel") => "cancel",
                _ => {
                    return Err(invalid_mutation_request(
                        "render-trace requires start, start-text, start-work, start-geometry, read or cancel",
                    ));
                }
            };
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "render-trace accepts exactly one command line",
                ));
            }
            Ok(ControlCommand::RenderTrace(command))
        }
        Some("host clock-benchmark") => {
            let case = match lines.next() {
                Some("idle") => crate::client_scenarios::ClockBenchmarkCase::Idle,
                Some("rain") => crate::client_scenarios::ClockBenchmarkCase::Rain,
                Some("aquarium") => crate::client_scenarios::ClockBenchmarkCase::Aquarium,
                Some("crow") => crate::client_scenarios::ClockBenchmarkCase::Crow,
                Some("flock") => crate::client_scenarios::ClockBenchmarkCase::Flock,
                Some("rain-crow") => crate::client_scenarios::ClockBenchmarkCase::RainCrow,
                Some("rain-flock") => crate::client_scenarios::ClockBenchmarkCase::RainFlock,
                _ => {
                    return Err(invalid_mutation_request(
                        "clock-benchmark requires idle, rain, aquarium, crow, flock, rain-crow or rain-flock",
                    ));
                }
            };
            // An optional line chooses the fixture's theme (#462).
            let theme = match lines.next() {
                None => crate::client_scenarios::ClockBenchmarkTheme::Normal,
                Some("normal") => crate::client_scenarios::ClockBenchmarkTheme::Normal,
                Some("christmas") => crate::client_scenarios::ClockBenchmarkTheme::Christmas,
                Some("turning") => crate::client_scenarios::ClockBenchmarkTheme::Turning,
                Some(_) => {
                    return Err(invalid_mutation_request(
                        "clock-benchmark's theme is normal, christmas or turning",
                    ));
                }
            };
            if lines.next().is_some() {
                return Err(invalid_mutation_request(
                    "clock-benchmark accepts a fixture line and an optional theme line",
                ));
            }
            Ok(ControlCommand::ClockBenchmark(
                crate::client_scenarios::ClockBenchmarkConfig {
                    case,
                    theme,
                    ..Default::default()
                },
            ))
        }
        Some(command) => Err(CommandParseError::Legacy(format!(
            "unknown command {command:?}"
        ))),
        None => Err(CommandParseError::Legacy("empty command".into())),
    }
}

#[cfg(unix)]
fn invalid_mutation_request(message: impl Into<String>) -> CommandParseError {
    CommandParseError::Structured(Box::new(ControlFailure::new(
        ControlFailureCode::InvalidRequest,
        message,
        None,
    )))
}

#[cfg(unix)]
fn handle_request(
    window: &MainWindow,
    request: ControlRequest,
    ui_state_tracker: &mut UiStateTracker,
    scenario_controls: &host::SharedScenarioControls,
    input_automation: &mut InputAutomation,
    chess_activation: &mut ChessActivation,
    scene_mutation_pending: &mut SceneMutationPending,
) {
    if (window.get_install_fenced() || window.get_updates_visible())
        && !matches!(
            &request.command,
            ControlCommand::Health(_)
                | ControlCommand::UiState
                | ControlCommand::SceneState
                | ControlCommand::Status
                | ControlCommand::HostScenarios
                | ControlCommand::Screenshot { .. }
                | ControlCommand::UiPress(_)
                | ControlCommand::UiActivate(_)
        )
    {
        request
            .response
            .error("Install handoff blocks app mutations.");
        return;
    }
    match request.command {
        ControlCommand::InputPress(press) => input_automation.press(
            window,
            press,
            request.response,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::ClockState => handle_clock_request(
            window,
            None,
            request.response,
            ui_state_tracker,
            scenario_controls,
        ),
        ControlCommand::ClockTrigger(trigger) => handle_clock_request(
            window,
            Some(ClockMutation::Trigger(trigger)),
            request.response,
            ui_state_tracker,
            scenario_controls,
        ),
        ControlCommand::ClockMessage(message) => handle_clock_request(
            window,
            Some(ClockMutation::Message(message)),
            request.response,
            ui_state_tracker,
            scenario_controls,
        ),
        ControlCommand::ClockPresents(presents) => handle_clock_request(
            window,
            Some(ClockMutation::Presents(presents)),
            request.response,
            ui_state_tracker,
            scenario_controls,
        ),
        ControlCommand::SceneState => scene::handle_scene_state(
            window,
            request.response,
            ui_state_tracker,
            scenario_controls,
        ),
        ControlCommand::SceneBrain(swap) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Brain(swap),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneDirect(direct) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Direct(direct),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneClear(clear) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Clear(clear),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneSay(say) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Say(say),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneCamera(camera) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Camera(camera),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneCue(cue) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Cue(cue),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneSfx(sfx) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Sfx(sfx),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::SceneCaption(caption) => scene_mutation_pending.ask(
            host::SceneMutationRequest::Caption(caption),
            request.received_at,
            request.response,
            window,
            scenario_controls,
            ui_state_tracker,
        ),
        ControlCommand::Screenshot { output } => {
            screenshot::request(window, output, request.response);
        }
        ControlCommand::Status => {
            let mut diagnostics = window.get_runtime_diagnostics().to_string();
            // Changing checkpoints must not invalidate a guarded controller press.
            if !window.get_launcher_visible()
                && !window.get_launcher_busy()
                && let Some(status) = scenario_controls.borrow().nes_status()
            {
                diagnostics.push_str("\nnes=");
                diagnostics.push_str(
                    &serde_json::to_string(status).expect("bounded NES status serializes"),
                );
            }
            if !window.get_launcher_visible()
                && !window.get_launcher_busy()
                && let Some(status) = scenario_controls.borrow().pizza_status()
            {
                diagnostics.push_str("\npizza=");
                diagnostics.push_str(
                    &serde_json::to_string(status).expect("bounded Pizza status serializes"),
                );
            }
            if !window.get_launcher_visible()
                && !window.get_launcher_busy()
                && let Some(status) = scenario_controls.borrow().chess_status()
            {
                diagnostics.push_str("\nchess=");
                diagnostics
                    .push_str(&serde_json::to_string(status).expect("chess's status serializes"));
            }
            diagnostics.push_str(&format!(
                "\nraster_upload_format={}",
                crate::raster::publication::requested_format().name(),
            ));
            diagnostics.push_str(&crate::raster::texture_upload::diagnostics());
            diagnostics.push_str(&crate::gpu_scene::diagnostics());
            diagnostics.push_str(&crate::camera_probe::diagnostics());
            diagnostics.push_str(&crate::gpu_text::diagnostics());
            diagnostics.push_str(&format!(
                "\nperformance_overlay_enabled={}\nperformance_overlay_text={}\nperformance_overlay_details={}",
                window.get_performance_overlay_enabled(),
                window.get_performance_overlay_text(),
                window.get_performance_overlay_details().replace('\n', " | "),
            ));
            #[cfg(all(target_os = "linux", feature = "pi-kiosk"))]
            diagnostics.push_str(&i_slint_backend_linuxkms::profiling::diagnostics());
            diagnostics.push('\n');
            diagnostics.push_str(window.get_autostart_diagnostics().as_str());
            let launch = window.get_launcher_diagnostics();
            if !launch.is_empty() {
                diagnostics.push('\n');
                diagnostics.push_str(launch.as_str());
            }
            diagnostics.push_str(&format!(
                "\nmaster_volume_percent={}\nmaster_muted={}\nsettings_save_pending={}",
                window.get_sound_volume_percent(),
                window.get_sound_muted(),
                window.get_settings_save_pending()
            ));
            request.response.ok(diagnostics);
        }
        ControlCommand::Health(health) => {
            // Exercise presentation while the launcher or a paused game is
            // otherwise static. This is not user input and does not affect idle
            // or postponement accounting. The next sample observes completion.
            window.window().request_redraw();
            match serde_json::to_string(&health_state(health.nonce)) {
                Ok(json) => request.response.ok(json),
                Err(error) => request.response.error(error.to_string()),
            }
        }
        ControlCommand::UiState => {
            match ui_state(window, scenario_controls, ui_state_tracker)
                .and_then(|state| state.to_json())
            {
                Ok(json) => request.response.ok(json),
                Err(error) => request.response.error(error.to_string()),
            }
        }
        ControlCommand::UiPress(press) => {
            handle_ui_press(
                window,
                press,
                request.response,
                scenario_controls,
                ui_state_tracker,
            );
        }
        ControlCommand::UiActivate(activation) => {
            handle_ui_activate(
                window,
                activation,
                request.response,
                scenario_controls,
                ui_state_tracker,
                chess_activation,
            );
        }
        ControlCommand::HostPause(pause) => {
            handle_host_pause(
                window,
                pause,
                request.response,
                ui_state_tracker,
                scenario_controls,
            );
        }
        ControlCommand::HostScenarios => {
            handle_host_scenarios(
                window,
                request.response,
                ui_state_tracker,
                scenario_controls,
            );
        }
        ControlCommand::HostLaunch(launch) => {
            handle_host_launch(
                window,
                launch,
                request.response,
                ui_state_tracker,
                scenario_controls,
            );
        }
        ControlCommand::HostTraining(training) => {
            handle_host_training(
                window,
                training,
                request.response,
                ui_state_tracker,
                scenario_controls,
            );
        }
        ControlCommand::HostBenchmark => {
            if window.get_launcher_busy() {
                request.response.error("a launch is already in progress");
            } else if !window.get_scenario_benchmark_available() {
                request
                    .response
                    .error("the selected scenario does not support benchmark mode");
            } else if window.get_launcher_visible() {
                window.invoke_launcher_start_benchmark();
                if window.get_launcher_busy() {
                    request.response.ok("benchmark requested");
                } else if window.get_launcher_visible() {
                    let detail = window.get_launcher_error_text();
                    if detail.is_empty() {
                        request
                            .response
                            .error("benchmark did not leave the launcher");
                    } else {
                        request.response.error(detail);
                    }
                } else {
                    request.response.ok("benchmark requested");
                }
            } else {
                window.invoke_ingame_start_benchmark();
                request.response.ok("benchmark requested");
            }
        }
        ControlCommand::RasterUpload(format) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("raster-upload requires an active raster scene (not native video)");
            } else {
                match crate::raster::publication::request_format(format) {
                    Ok(()) => {
                        window.window().request_redraw();
                        tracing::info!(
                            format = format.name(),
                            "experimental raster upload format requested."
                        );
                        request.response.ok(format!(
                            "raster_upload_format={} (from next raster frame; not saved)",
                            format.name()
                        ));
                    }
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::RasterTextures(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("raster-textures requires an active raster scene (not native video)");
            } else {
                match crate::raster::texture_upload::request(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "raster_texture_mode={} (from next raster frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuScene(mode) => {
            let diagnostics = window.get_runtime_diagnostics();
            let active_scene = gpu_scene_source_supported(mode, diagnostics.as_str());
            if mode != crate::gpu_scene::Mode::Off
                && (window.get_launcher_visible()
                    || window.get_launcher_busy()
                    || !window.get_raster_visible()
                    || window.get_native_video_visible()
                    || !active_scene)
            {
                request
                    .response
                    .error("gpu-scene requires an active scene; paths reference is Clock-only");
            } else {
                match crate::gpu_scene::request(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_requested={} mode={} (from next frame; not saved)",
                        mode != crate::gpu_scene::Mode::Off,
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuStream(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("gpu-stream requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_stream(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_stream_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuStrokes(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("gpu-strokes requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_strokes(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_stroke_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuJoins(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
                || !crate::gpu_scene::requested()
            {
                request
                    .response
                    .error("gpu-joins requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_joins(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_join_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuStrokeWriter(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
                || !crate::gpu_scene::requested()
            {
                request
                    .response
                    .error("gpu-stroke-writer requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_writer(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_stroke_writer_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuAdmission(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
                || !crate::gpu_scene::requested()
            {
                request
                    .response
                    .error("gpu-admission requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_admission(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_admission_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuSource(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("gpu-source requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_source(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_source_policy={} (from next frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuPlan(mode) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !window.get_raster_visible()
                || window.get_native_video_visible()
            {
                request
                    .response
                    .error("gpu-plan requires an active GPU scene");
            } else {
                match crate::gpu_scene::request_plan(window, mode) {
                    Ok(()) => request.response.ok(format!(
                        "gpu_scene_plan_policy={} (from next GPU frame; not saved)",
                        mode.name()
                    )),
                    Err(error) => request.response.error(error),
                }
            }
        }
        ControlCommand::GpuText(mode) => match crate::gpu_text::request(window, mode) {
            Ok(()) => request.response.ok(format!(
                "gpu_text_requested={} (fresh cache from next safe text frame; not saved)",
                mode.name()
            )),
            Err(error) => request.response.error(error),
        },
        ControlCommand::CameraZoom(mode) => {
            if mode != crate::camera_probe::ZoomMode::Off
                && (window.get_launcher_visible()
                    || window.get_launcher_busy()
                    || window.get_native_video_visible()
                    || !window
                        .get_runtime_diagnostics()
                        .lines()
                        .any(|line| line == "scenario=spacewars"))
            {
                request
                    .response
                    .error("camera-zoom requires an active Spacewars scene");
            } else if mode != crate::camera_probe::ZoomMode::Off
                && window
                    .get_runtime_diagnostics()
                    .lines()
                    .any(|line| line == "match_simulation_worker=1")
            {
                // The probe steers cameras drawn on the UI thread.
                request.response.error(
                    "camera-zoom requires the match on the UI thread; start the client with SPACEWARS_MATCH_SIMULATION_WORKER=0",
                );
            } else {
                crate::camera_probe::request(window, mode);
                request.response.ok(format!(
                    "camera_zoom_mode={} (presentation only; not saved)",
                    mode.name()
                ));
            }
        }
        ControlCommand::RenderTrace(command) => {
            #[cfg(all(target_os = "linux", feature = "pi-kiosk"))]
            match i_slint_backend_linuxkms::profiling::render_trace(command) {
                Ok(report) => request.response.ok(report),
                Err(error) => request.response.error(error),
            }
            #[cfg(not(all(target_os = "linux", feature = "pi-kiosk")))]
            {
                let _ = command;
                request
                    .response
                    .error("render-trace requires the LinuxKMS kiosk build");
            }
        }
        ControlCommand::ClockBenchmark(fixture) => {
            if window.get_launcher_visible()
                || window.get_launcher_busy()
                || !scenario_controls
                    .borrow_mut()
                    .request_clock_benchmark(fixture)
            {
                request
                    .response
                    .error("clock-benchmark requires an active Clock with no pending host request");
            } else {
                request
                    .response
                    .ok("Clock benchmark requested; fixture settings are not saved");
            }
        }
    }
}

#[cfg(unix)]
fn gpu_scene_source_supported(mode: crate::gpu_scene::Mode, diagnostics: &str) -> bool {
    mode != crate::gpu_scene::Mode::Paths
        || diagnostics.lines().any(|line| line == "scenario=clock")
}

#[cfg(unix)]
fn handle_clock_request(
    window: &MainWindow,
    mutation: Option<ClockMutation>,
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
    let mut controls = controls.borrow_mut();
    let clock = clock_snapshot(window, &controls);
    let active = ui.active_scenario.as_deref();
    if ui.screen.is_launcher() || !active.is_some_and(is_clock_scenario_id) {
        let message = match active {
            Some(id) if !ui.screen.is_launcher() => format!(
                "Clock controls require an active Clock scenario ('clock', 'clock-launch', or 'clock-crewed-launch'), but '{id}' is active"
            ),
            _ => "Clock controls require an active Clock scenario ('clock', 'clock-launch', or 'clock-crewed-launch')".to_owned(),
        };
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            message,
            Some(ui),
        ));
        return;
    }
    let Some(clock) = clock.filter(|clock| Some(clock.scenario_revision) == ui.scenario_revision)
    else {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            "Clock state is not ready",
            Some(ui),
        ));
        return;
    };
    if let Some(mutation) = mutation {
        let validation = match &mutation {
            ClockMutation::Trigger(trigger) => validate_clock_trigger(trigger, &ui, &clock),
            ClockMutation::Message(message) => validate_clock_message(message, &ui, &clock),
            ClockMutation::Presents(presents) => validate_clock_presents(presents, &ui, &clock),
        };
        if let Err(failure) = validation {
            response.control_failure(*failure);
            return;
        }
        let accepted = match mutation {
            ClockMutation::Trigger(trigger) => {
                controls.request_clock_trigger(host::ClockStagedTrigger::from_request(&trigger))
            }
            ClockMutation::Message(message) => {
                controls.request_clock_settings(engine_common::ClockSettings {
                    marquee_message: message.message,
                    ..clock.settings
                })
            }
            ClockMutation::Presents(presents) => controls.request_clock_presents(presents.action),
        };
        if !accepted {
            response.control_failure(ControlFailure::new(
                ControlFailureCode::ActionUnavailable,
                "Another host control is pending",
                Some(ui),
            ));
            return;
        }
    }
    match clock_snapshot(window, &controls).unwrap().to_json() {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn clock_snapshot(window: &MainWindow, controls: &host::ScenarioControls) -> Option<ClockState> {
    controls.clock_state().map(|mut state| {
        // Message acknowledgements include durable persistence, even though
        // storage now runs independently of the simulation/UI thread.
        state.settings_pending |= window.get_settings_save_pending();
        state.settings_error = non_empty(window.get_clock_settings_error().as_str());
        state
    })
}

#[cfg(unix)]
fn validate_clock_presents(
    request: &ClockPresentsRequest,
    ui: &UiState,
    clock: &ClockState,
) -> Result<(), Box<ControlFailure>> {
    let needs_seed = match request.action {
        engine_common::ClockPresentsAction::Seed => true,
        engine_common::ClockPresentsAction::Unwrap => {
            clock.presents.as_ref().is_none_or(|p| p.total == 0)
        }
        engine_common::ClockPresentsAction::Decay => false,
    };
    let failure = if request.expected_scenario_revision != clock.scenario_revision {
        Some((ControlFailureCode::StaleRevision, "Clock instance changed"))
    } else if ui.screen != UiScreen::Gameplay || clock.paused {
        Some((
            ControlFailureCode::WrongScreen,
            "Resume Clock gameplay before updating Christmas presents",
        ))
    } else if clock.life.is_some() {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Game of Life is running",
        ))
    } else if needs_seed && let Some(unavailable) = clock.presents_blocked_by_arena {
        Some((ControlFailureCode::ActionUnavailable, unavailable.notice()))
    } else {
        None
    };
    if let Some((code, message)) = failure {
        let mut failure = ControlFailure::new(code, message, Some(ui.clone()));
        failure.current_clock_state = Some(clock.clone());
        return Err(Box::new(failure));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_clock_message(
    request: &ClockMessageRequest,
    ui: &UiState,
    clock: &ClockState,
) -> Result<(), Box<ControlFailure>> {
    let failure = if request.expected_scenario_revision != clock.scenario_revision
        || request.expected_message != clock.settings.marquee_message
    {
        Some((
            ControlFailureCode::StaleRevision,
            "Clock instance or message changed",
        ))
    } else if !ui.paused || !clock.paused {
        Some((
            ControlFailureCode::WrongScreen,
            "Pause Clock before changing its marquee message",
        ))
    } else {
        None
    };
    if let Some((code, message)) = failure {
        let mut failure = ControlFailure::new(code, message, Some(ui.clone()));
        failure.current_clock_state = Some(clock.clone());
        return Err(Box::new(failure));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_clock_trigger(
    request: &ClockTriggerRequest,
    ui: &UiState,
    clock: &ClockState,
) -> Result<(), Box<ControlFailure>> {
    let failure = if request.expected_scenario_revision != clock.scenario_revision
        || request.expected_event_id != clock.event_id
    {
        Some((
            ControlFailureCode::StaleRevision,
            "Clock instance or event changed",
        ))
    } else if ui.screen != UiScreen::Gameplay || clock.paused {
        Some((
            ControlFailureCode::WrongScreen,
            "Resume Clock gameplay before triggering an event",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_unknown_time)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Digit events wait until the clock knows the time",
        ))
    } else if clock.event_kind == Some(engine_common::ClockEventKind::CountingSheep) {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Counting Sheep is running",
        ))
    } else if clock.life.is_some() {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Game of Life is running",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_chess)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "The birds are playing chess; wait for them and their board to leave",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_duck)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            if request.event == engine_common::ClockEventKind::Calendar {
                "Calendar needs a quiet room. Wait for departure or dismiss the duck."
            } else {
                "This event needs the duck's arena; wait for departure, or take control and dismiss the duck"
            },
        ))
    } else if let Some(block) = clock
        .events
        .iter()
        .find(|event| event.kind == request.event)
        .and_then(|event| event.blocked_by_calendar)
    {
        Some((ControlFailureCode::ActionUnavailable, block.notice()))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_tanks)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Tanks is using the arena; wait for departure",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_crow)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "A crow is already visiting; wait for departure",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_spider)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            if clock.spider.is_some() {
                "A spider is visiting; wait for departure"
            } else {
                "The spider waits for the visitor or event to finish"
            },
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_life)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Game of Life waits for a quiet room",
        ))
    } else if clock
        .events
        .iter()
        .any(|event| event.kind == request.event && event.blocked_by_sheep)
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Counting Sheep waits for a quiet room",
        ))
    } else if request.event == engine_common::ClockEventKind::Chess
        && clock
            .stranded
            .as_ref()
            .is_some_and(|stranded| stranded.spaceling.is_some())
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Chess waits for the spaceling to leave",
        ))
    } else if let Some(unavailable) = clock
        .events
        .iter()
        .find(|event| event.kind == request.event)
        .and_then(|event| event.blocked_by_arena)
    {
        let notice = if request.event == engine_common::ClockEventKind::CountingSheep
            && unavailable == engine_common::ClockArenaUnavailable::Placement
        {
            "The sheep need a clear, dry path across the floor"
        } else {
            unavailable.notice()
        };
        Some((ControlFailureCode::ActionUnavailable, notice))
    } else if !clock.can_trigger
        && !(matches!(
            request.event,
            engine_common::ClockEventKind::Crow | engine_common::ClockEventKind::Spider
        ) || (request.event == engine_common::ClockEventKind::Duck
            && clock.lifecycle == "cooldown"
            && clock.event_kind.is_none()))
    {
        Some((
            ControlFailureCode::ActionUnavailable,
            "Clock is busy; wait for idle before triggering another event",
        ))
    } else {
        None
    };
    if let Some((code, message)) = failure {
        let mut failure = ControlFailure::new(code, message, Some(ui.clone()));
        failure.current_clock_state = Some(clock.clone());
        return Err(Box::new(failure));
    }
    Ok(())
}

#[cfg(unix)]
fn handle_ui_press(
    window: &MainWindow,
    request: UiPressRequest,
    response: ResponseWriter,
    scenario_controls: &host::SharedScenarioControls,
    ui_state_tracker: &mut UiStateTracker,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };

    if let Err(failure) = validate_ui_press(&request, &state) {
        response.control_failure(*failure);
        return;
    }

    window.invoke_ui_action(request.action.code());
    match ui_state(window, scenario_controls, ui_state_tracker).and_then(|state| state.to_json()) {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn handle_ui_activate(
    window: &MainWindow,
    request: UiActivateRequest,
    response: ResponseWriter,
    scenario_controls: &host::SharedScenarioControls,
    ui_state_tracker: &mut UiStateTracker,
    chess_activation: &mut ChessActivation,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };

    if let Err(failure) = validate_ui_activate(&request, &state) {
        response.control_failure(*failure);
        return;
    }

    // Chess takes its controls at the host's next update, so the answer
    // waits for it.
    let chess_target = scenario_controls
        .borrow()
        .chess_controls()
        .and_then(|controls| controls.target(&request.control_id));
    if let Some(target) = chess_target {
        chess_activation.ask(
            request.control_id,
            target,
            response,
            state,
            scenario_controls,
        );
        return;
    }

    if !crate::ui_activation::activate(window, &request.control_id) {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            format!(
                "control {:?} is visible and enabled on {}, but has no semantic activation mapping",
                request.control_id, state.screen
            ),
            Some(state),
        ));
        return;
    }

    match ui_state(window, scenario_controls, ui_state_tracker).and_then(|state| state.to_json()) {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn handle_host_pause(
    window: &MainWindow,
    request: HostPauseRequest,
    response: ResponseWriter,
    ui_state_tracker: &mut UiStateTracker,
    scenario_controls: &host::SharedScenarioControls,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };

    if let Err(failure) = validate_host_pause(&request, &state) {
        response.control_failure(*failure);
        return;
    }

    scenario_controls.borrow_mut().request_pause();
    match state.to_json() {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn is_clock_scenario_id(id: &str) -> bool {
    matches!(id, "clock" | "clock-launch" | "clock-crewed-launch")
}

#[cfg(unix)]
fn handle_host_scenarios(
    window: &MainWindow,
    response: ResponseWriter,
    ui_state_tracker: &mut UiStateTracker,
    scenario_controls: &host::SharedScenarioControls,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };
    let mut registrations: Vec<_> = crate::client_scenarios::launcher_registrations().collect();
    registrations.sort_by_key(|registration| match registration.launcher_category {
        crate::client_scenarios::LauncherCategory::Main(position) => u16::from(position),
        _ => u16::MAX,
    });
    let scenarios = registrations
        .into_iter()
        .map(|reg| HostScenarioInfo {
            id: reg.id.to_owned(),
            display_name: reg.display_name().to_owned(),
            category: match reg.launcher_category {
                crate::client_scenarios::LauncherCategory::Main(_) => ScenarioCategory::Main,
                _ => ScenarioCategory::Extra,
            },
            supports_clock_controls: is_clock_scenario_id(reg.id),
            supports_benchmark: reg.capabilities.benchmark,
            active: state.active_scenario.as_deref() == Some(reg.id),
            selected: state.selected_scenario == reg.id,
        })
        .collect();
    let payload = HostScenariosState {
        schema_version: HOST_SCENARIOS_SCHEMA_VERSION,
        active_scenario: state.active_scenario,
        selected_scenario: state.selected_scenario,
        scenarios,
    };
    match payload.to_json() {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn handle_host_launch(
    window: &MainWindow,
    request: HostLaunchRequest,
    response: ResponseWriter,
    ui_state_tracker: &mut UiStateTracker,
    scenario_controls: &host::SharedScenarioControls,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };
    if window.get_launcher_busy() {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ActionUnavailable,
            "a launch is already in progress",
            Some(state),
        ));
        return;
    }
    let Some(registration) = crate::client_scenarios::registration(&request.scenario)
        .filter(|reg| reg.launcher_category != crate::client_scenarios::LauncherCategory::Hidden)
    else {
        let main_ids: Vec<_> = crate::launcher_catalog::scenario_names(false);
        response.control_failure(ControlFailure::new(
            ControlFailureCode::InvalidRequest,
            format!(
                "unknown scenario {:?}; main scenarios: {} (run `spacewars-cli host scenarios` for all)",
                request.scenario,
                main_ids.join(", ")
            ),
            Some(state),
        ));
        return;
    };

    if !window.get_launcher_visible() {
        window.invoke_ingame_return_launcher();
    }
    // Dismiss any open launcher subscreens so the selected scenario launches cleanly.
    window.set_training_visible(false);
    window.set_art_visible(false);
    window.set_sound_visible(false);
    window.set_device_info_visible(false);
    window.set_controllers_visible(false);
    window.set_network_visible(false);
    window.set_stations_visible(false);
    window.set_autostart_settings_visible(false);
    window.set_timezone_visible(false);
    window.set_power_visible(false);
    window.set_launcher_controls_visible(false);
    window.set_launcher_settings_visible(false);
    window.set_touch_test_visible(false);
    window.set_clock_fonts_visible(false);
    window.set_launcher_error_text("".into());

    window.set_launcher_scenario(registration.id.into());
    window.invoke_launcher_scenario_selected(registration.id.into());
    window.invoke_launcher_start_game();

    let next_state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };
    let error_text = window.get_launcher_error_text();
    if !window.get_launcher_busy() && window.get_launcher_visible() && !error_text.is_empty() {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ActionUnavailable,
            error_text.to_string(),
            Some(next_state),
        ));
        return;
    }
    match next_state.to_json() {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn handle_host_training(
    window: &MainWindow,
    request: HostTrainingRequest,
    response: ResponseWriter,
    ui_state_tracker: &mut UiStateTracker,
    scenario_controls: &host::SharedScenarioControls,
) {
    let state = match ui_state(window, scenario_controls, ui_state_tracker) {
        Ok(state) => state,
        Err(error) => {
            response.error(error.to_string());
            return;
        }
    };
    if window.get_launcher_busy() {
        response.control_failure(ControlFailure::new(
            ControlFailureCode::ActionUnavailable,
            "a launch is already in progress",
            Some(state),
        ));
        return;
    }

    if !window.get_launcher_visible() {
        window.invoke_ingame_return_launcher();
    }
    // Dismiss any competing launcher overlays before opening the Training Viewer.
    window.set_art_visible(false);
    window.set_sound_visible(false);
    window.set_device_info_visible(false);
    window.set_controllers_visible(false);
    window.set_network_visible(false);
    window.set_stations_visible(false);
    window.set_autostart_settings_visible(false);
    window.set_timezone_visible(false);
    window.set_power_visible(false);
    window.set_launcher_controls_visible(false);
    window.set_launcher_settings_visible(false);
    window.set_touch_test_visible(false);
    window.set_clock_fonts_visible(false);
    window.set_training_error("".into());

    if !window.get_training_visible() {
        window.invoke_training_open();
    }
    if window.get_training_has_job() {
        window.set_training_setup(false);
    }

    let check_error = |window: &MainWindow,
                       ui_state_tracker: &mut UiStateTracker,
                       scenario_controls: &host::SharedScenarioControls|
     -> Option<ControlFailure> {
        let err = window.get_training_error();
        if err.is_empty() {
            return None;
        }
        let cur = ui_state(window, scenario_controls, ui_state_tracker).ok();
        Some(ControlFailure::new(
            ControlFailureCode::ActionUnavailable,
            err.to_string(),
            cur,
        ))
    };

    if let Some(run) = request.run.as_deref().map(str::trim) {
        window.invoke_training_command(format!("host.training.run:{run}").into());
        if let Some(failure) = check_error(window, ui_state_tracker, scenario_controls) {
            response.control_failure(failure);
            return;
        }
    }
    if let Some(view) = request.view {
        window.invoke_training_command(format!("host.training.view:{}", view.as_str()).into());
        if let Some(failure) = check_error(window, ui_state_tracker, scenario_controls) {
            response.control_failure(failure);
            return;
        }
    }
    if let Some(panel) = request.panel {
        window.invoke_training_command(format!("host.training.panel:{}", panel.as_str()).into());
        if let Some(failure) = check_error(window, ui_state_tracker, scenario_controls) {
            response.control_failure(failure);
            return;
        }
    }

    match ui_state(window, scenario_controls, ui_state_tracker).and_then(|s| s.to_json()) {
        Ok(json) => response.ok(json),
        Err(error) => response.error(error.to_string()),
    }
}

#[cfg(unix)]
fn validate_ui_press(request: &UiPressRequest, state: &UiState) -> Result<(), Box<ControlFailure>> {
    validate_ui_preconditions(request.expected_screen, request.expected_revision, state)?;

    if !state.actions.contains(&request.action) {
        let available = if state.actions.is_empty() {
            "none".into()
        } else {
            state
                .actions
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::ActionUnavailable,
            format!(
                "action {} is unavailable on {}; available actions: {available}",
                request.action, state.screen
            ),
            Some(state.clone()),
        )));
    }

    Ok(())
}

#[cfg(unix)]
fn validate_ui_activate(
    request: &UiActivateRequest,
    state: &UiState,
) -> Result<(), Box<ControlFailure>> {
    validate_ui_preconditions(request.expected_screen, request.expected_revision, state)?;

    let Some(control) = state
        .controls
        .iter()
        .find(|control| control.id == request.control_id)
    else {
        let available = if state.controls.is_empty() {
            "none".into()
        } else {
            state
                .controls
                .iter()
                .map(|control| control.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::ControlUnavailable,
            format!(
                "control {:?} is unavailable on {}; visible controls: {available}",
                request.control_id, state.screen
            ),
            Some(state.clone()),
        )));
    };

    if !control.enabled {
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::ControlDisabled,
            format!(
                "control {:?} is disabled on {}; inspect `spacewars-cli ui state` and retry",
                request.control_id, state.screen
            ),
            Some(state.clone()),
        )));
    }

    Ok(())
}

#[cfg(unix)]
fn validate_host_pause(
    request: &HostPauseRequest,
    state: &UiState,
) -> Result<(), Box<ControlFailure>> {
    validate_ui_preconditions(request.expected_screen, request.expected_revision, state)?;

    if state.screen != UiScreen::Gameplay {
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::WrongScreen,
            format!(
                "host pause requires gameplay, but current screen is {}; inspect `spacewars-cli ui state` and retry",
                state.screen
            ),
            Some(state.clone()),
        )));
    }

    Ok(())
}

#[cfg(unix)]
fn validate_ui_preconditions(
    expected_screen: Option<UiScreen>,
    expected_revision: Option<u64>,
    state: &UiState,
) -> Result<(), Box<ControlFailure>> {
    if let Some(expected) = expected_screen
        && state.screen != expected
    {
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::WrongScreen,
            format!(
                "expected screen {expected}, but current screen is {}; inspect `spacewars-cli ui state` and retry",
                state.screen
            ),
            Some(state.clone()),
        )));
    }

    if let Some(expected) = expected_revision
        && state.revision != expected
    {
        return Err(Box::new(ControlFailure::new(
            ControlFailureCode::StaleRevision,
            format!(
                "expected UI revision {expected}, but current revision is {}; inspect `spacewars-cli ui state` and retry",
                state.revision
            ),
            Some(state.clone()),
        )));
    }

    Ok(())
}

#[cfg(unix)]
fn ui_state(
    window: &MainWindow,
    scenario_controls: &host::SharedScenarioControls,
    tracker: &mut UiStateTracker,
) -> Result<UiState, ProtocolError> {
    let screen = classify_screen(ScreenVisibility {
        updates: window.get_updates_visible() || window.get_install_fenced(),
        launcher_busy: window.get_launcher_busy(),
        sound: window.get_sound_visible(),
        device_info: window.get_device_info_visible(),
        controllers: window.get_controllers_visible(),
        network: window.get_network_visible(),
        stations: window.get_stations_visible(),
        autostart: window.get_autostart_settings_visible(),
        timezone: window.get_timezone_visible(),
        power: window.get_power_visible(),
        launcher: window.get_launcher_visible(),
        training: window.get_training_visible(),
        art_studio: window.get_art_visible(),
        launcher_controls: window.get_launcher_controls_visible(),
        launcher_settings: window.get_launcher_settings_visible(),
        touch_test: window.get_touch_test_visible(),
        ingame_menu: window.get_ingame_menu_visible(),
        ingame_controls: window.get_ingame_controls_visible(),
        ingame_clock: window.get_ingame_clock_visible(),
        clock_page: if crate::clock_menu::Menu::showing(window).is_some() {
            crate::clock_menu::page(window)
        } else {
            crate::clock_menu::Page::Top
        },
        clock_fonts: window.get_clock_fonts_visible(),
        game_over: window.get_game_over_visible(),
    });
    let runtime = runtime_status_for_screen(screen, window.get_runtime_diagnostics().as_str())?;
    let selected_scenario = window.get_launcher_scenario().to_string();
    let clock_menu = crate::clock_menu::Menu::showing(window);
    let (chess_controls, chess_selected) = match scenario_controls.borrow().chess_controls() {
        Some(chess) if screen == UiScreen::Gameplay => {
            let (controls, selected) = chess.inventory();
            (controls, Some(selected))
        }
        _ => (Vec::new(), None),
    };
    let inventory = inventory_for_screen(
        screen,
        &UiInventoryContext {
            updates_controls: crate::updates::inventory(window),
            updates_selected: crate::updates::selected(window),
            updates_message: window.get_updates_message().to_string(),
            updates_busy: window.get_updates_busy(),
            updates_progress_percent: {
                let fraction = window.get_updates_progress();
                (fraction >= 0.0).then(|| (fraction * 100.0).round() as u32)
            },
            art_focus: window.get_art_focus(),
            art_controls: if window.get_art_visible() {
                crate::clock_art::inventory(window)
            } else {
                Vec::new()
            },
            training_controls: if window.get_training_visible() {
                crate::training_controls::inventory(window)
            } else {
                Vec::new()
            },
            training_selected: crate::training_controls::selected_id(window).into(),
            training_error: non_empty(window.get_training_error().as_str()),
            training_launcher_label: window.get_training_launcher_label().to_string(),
            scoreboard_controls: crate::scoreboard::inventory(window),
            font_controls: if window.get_clock_fonts_visible() {
                crate::clock_fonts::inventory(window)
            } else {
                Vec::new()
            },
            font_focus: window.get_clock_font_focus(),
            automatic: window.get_autostart_running(),
            autostart_controls: crate::autostart::controls(window),
            autostart_focus: window.get_autostart_focus_index(),
            timezone_controls: if window.get_timezone_visible() {
                crate::timezone_controls::inventory(window)
            } else {
                Vec::new()
            },
            timezone_selected: if window.get_timezone_visible() {
                crate::timezone_controls::selected_control(window)
            } else {
                None
            },
            timezone_error: if window.get_timezone_visible() && window.get_timezone_error() {
                non_empty(window.get_timezone_status().as_str())
            } else {
                None
            },
            power_controls: if window.get_power_visible() {
                crate::power_controls::inventory(window)
            } else {
                Vec::new()
            },
            power_selected: if window.get_power_visible() {
                crate::power_controls::selected_control(window)
            } else {
                None
            },
            power_error: if window.get_power_visible() && window.get_power_error() {
                non_empty(window.get_power_status().as_str())
            } else {
                None
            },
            controller_controls: if window.get_controllers_visible() {
                crate::controller_controls::inventory(window)
            } else {
                Vec::new()
            },
            controller_focus: window.get_controllers_focus_index(),
            network_controls: if window.get_network_visible() {
                crate::network_controls::inventory(window)
            } else {
                Vec::new()
            },
            network_focus: window.get_network_focus_index(),
            station_controls: crate::station_controls::inventory(window),
            station_focus: window.get_stations_focus_index(),
            device_info_controls: if matches!(screen, UiScreen::LauncherInfo | UiScreen::PauseInfo)
            {
                crate::device_info::inventory(window)
            } else {
                Vec::new()
            },
            launcher_busy_stage: window.get_launcher_busy_stage().to_string(),
            launcher_busy_elapsed: window.get_launcher_busy_elapsed().to_string(),
            sound_focus_index: window.get_sound_focus_index(),
            sound_volume_percent: window.get_sound_volume_percent(),
            sound_muted: window.get_sound_muted(),
            performance_overlay_enabled: window.get_performance_overlay_enabled(),
            settings_save_pending: window.get_settings_save_pending(),
            settings_save_error: non_empty(window.get_settings_save_error().as_str()),
            selected_scenario: selected_scenario.clone(),
            world_seed: window.get_launcher_seed_text().to_string(),
            launcher_focus_index: window.get_launcher_focus_index(),
            launcher_show_all: window.get_launcher_show_all(),
            launcher_quit_hidden: !window.get_launcher_quit_available(),
            launcher_settings_focus_index: window.get_launcher_settings_focus_index(),
            launcher_controls_focus_index: window.get_launcher_controls_focus_index(),
            ingame_menu_focus_index: window.get_ingame_menu_focus_index(),
            clock_controls: clock_menu
                .map(|menu| {
                    crate::clock_menu::targets(window, menu)
                        .into_iter()
                        .map(|(control, _, _)| control)
                        .collect()
                })
                .unwrap_or_default(),
            clock_selected: clock_menu.map(|menu| crate::clock_menu::selected(window, menu)),
            clock_controls_pending: window.get_clock_controls_pending(),
            clock_settings_error: non_empty(window.get_clock_settings_error().as_str()),
            clock_activity_refusal: non_empty(window.get_clock_activity_refusal().as_str()),
            game_over_focus_index: window.get_game_over_focus_index(),
            chess_controls,
            chess_selected,
            benchmark_available: window.get_scenario_benchmark_available(),
            launch_available: selected_scenario != "nes" || window.get_launcher_nes_rom_supported(),
            launcher_error: non_empty(window.get_launcher_error_text().as_str()),
            scenario_error: non_empty(window.get_scenario_error_text().as_str()),
            match_length: window.get_launcher_match_length().to_string(),
            match_starfield: window.get_launcher_match_starfield().to_string(),
            match_water: window.get_launcher_match_water(),
            match_atmospheres: window.get_launcher_match_atmospheres(),
            match_wind: window.get_launcher_match_wind(),
            match_storms: window.get_launcher_match_storms(),
            match_plants: window.get_launcher_match_plants(),
            match_wildlife: window.get_launcher_match_wildlife(),
            match_climate: window.get_launcher_match_climate().to_string(),
            match_start: window.get_launcher_match_start().to_string(),
            combat_mission: window.get_launcher_combat_mission().to_string(),
            combat_asteroid_interval: window.get_launcher_combat_asteroid_interval().to_string(),
            loose_dirt: window.get_launcher_loose_dirt(),
            dirt_mode: window.get_launcher_dirt_mode().to_string(),
            combat_asteroid_strength: window.get_launcher_combat_asteroid_strength().to_string(),
            spacewars_preset: window.get_launcher_spacewars_preset().to_string(),
            spacewars_planets: window.get_launcher_use_planets().to_string(),
            spacewars_asteroids: window.get_launcher_asteroids_enabled().to_string(),
            spacewars_player_health: window.get_launcher_player_health_text().to_string(),
            spacewars_player_1: window.get_launcher_p1_controller().to_string(),
            spacewars_player_2: window.get_launcher_p2_controller().to_string(),
            spacewars_player_3: window.get_launcher_p3_controller().to_string(),
            spacewars_player_4: window.get_launcher_p4_controller().to_string(),
            spacewars_seat_count: (window.get_launcher_match_seat_count().clamp(2, 4)) as usize,
            spacewars_match_mode: window.get_launcher_match_mode().to_string(),
            spacewars_sides: [
                window.get_launcher_p1_side().to_string(),
                window.get_launcher_p2_side().to_string(),
                window.get_launcher_p3_side().to_string(),
                window.get_launcher_p4_side().to_string(),
            ],
            pizza_desired_balls: window.get_launcher_pizza_desired_balls_text().to_string(),
            pizza_live_ball_limit: window.get_launcher_pizza_live_ball_limit_text().to_string(),
            pizza_spawn_rate: window.get_launcher_pizza_spawn_rate_text().to_string(),
            pizza_automatic_events: window.get_launcher_pizza_automatic_events(),
            pizza_event_available: window.get_pizza_event_available(),
            pizza_event_can_trigger: window.get_pizza_event_can_trigger(),
            pizza_event_status: window.get_pizza_event_status().to_string(),
            expedition_players: window.get_launcher_expedition_players().to_string(),
            nes_cartridge_name: window.get_launcher_nes_rom_name().to_string(),
            nes_peer: window.get_nes_choice().to_string(),
            nes_smb_player: window.get_launcher_nes_smb_player().to_string(),
            nes_ai_overlay: window.get_launcher_nes_ai_overlay(),
            remote_guest_active: window.get_remote_guest_active(),
        },
    );

    Ok(tracker.observe(UiStateObservation {
        screen,
        active_scenario: runtime.active_scenario,
        selected_scenario,
        selected_control: inventory.selected_control,
        controls: inventory.controls,
        actions: inventory.actions,
        scenario_revision: runtime.scenario_revision,
        paused: runtime.paused,
        benchmark_active: runtime.benchmark_active,
        error: inventory.error,
    }))
}

#[cfg(unix)]
fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.into())
}

#[cfg(unix)]
fn runtime_status_for_screen(
    screen: UiScreen,
    diagnostics: &str,
) -> Result<RuntimeStatus, ProtocolError> {
    if screen.is_launcher() {
        Ok(RuntimeStatus::inactive())
    } else {
        parse_runtime_status(diagnostics)
    }
}

#[cfg(unix)]
fn write_rgba_png(
    output: &Path,
    pixels: &SharedPixelBuffer<Rgba8Pixel>,
) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(output)?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, pixels.width(), pixels.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels.as_bytes())?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_waits_for_the_time_only_if_the_event_works_on_the_digits() {
        use crate::client_scenarios::{ScenarioStartMode, registration};
        use crate::render::Viewport;
        use engine_common::{ClockEventKind, Settings};
        use scenario_clock::ClockAction;
        let mut scenario = registration("clock")
            .unwrap()
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        scenario.step(&[ClockAction::set_time_unknown()], Duration::ZERO);
        let mut clock = scenario.clock_state().unwrap();
        clock.scenario_revision = 7;
        let ui = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 1,
            screen: UiScreen::Gameplay,
            active_scenario: Some("clock".into()),
            selected_scenario: "clock".into(),
            selected_control: None,
            controls: vec![],
            actions: vec![],
            scenario_revision: Some(7),
            paused: false,
            benchmark_active: false,
            error: None,
        };
        assert!(clock.time_unknown);
        assert!(clock.can_trigger);
        let waiting: Vec<_> = clock
            .events
            .iter()
            .filter(|entry| entry.blocked_by_unknown_time)
            .map(|entry| entry.kind)
            .collect();
        assert_eq!(
            waiting,
            [
                ClockEventKind::Falling,
                ClockEventKind::Meltdown,
                ClockEventKind::Marquee,
                ClockEventKind::DigitSlide,
                ClockEventKind::Explosion,
                ClockEventKind::CellSwap,
                ClockEventKind::SlotMachine,
                ClockEventKind::Coins,
                ClockEventKind::Life,
                ClockEventKind::NewYear,
                ClockEventKind::Calendar,
            ]
        );
        for entry in &clock.events {
            let request = ClockTriggerRequest::new(&clock, entry.kind);
            let result = validate_clock_trigger(&request, &ui, &clock);
            if entry.blocked_by_unknown_time {
                let failure = result.unwrap_err();
                assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
                assert_eq!(
                    failure.message,
                    "Digit events wait until the clock knows the time"
                );
            } else {
                result.unwrap();
            }
        }
    }

    #[test]
    fn a_trigger_waits_for_the_birds_at_the_chess_board_and_chess_for_a_stranded_spaceling() {
        use crate::client_scenarios::{ScenarioStartMode, registration};
        use crate::render::Viewport;
        use engine_common::{
            ClockArenaUnavailable, ClockEventKind, ClockStrandedPhase, ClockStrandedSpaceling,
            ClockStrandedState, Settings,
        };
        use scenario_clock::{ClockAction, ClockReading};
        let mut scenario = registration("clock")
            .unwrap()
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
        scenario.step(&[reading], Duration::ZERO);
        let ui = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 1,
            screen: UiScreen::Gameplay,
            active_scenario: Some("clock".into()),
            selected_scenario: "clock".into(),
            selected_control: None,
            controls: vec![],
            actions: vec![],
            scenario_revision: Some(7),
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let published = |scenario: &dyn crate::client_scenarios::ClientScenario| {
            let mut clock = scenario.clock_state().unwrap();
            clock.scenario_revision = 7;
            clock
        };
        let idle = published(scenario.as_ref());

        // While the birds are at the board, every event waits for them and
        // their board to go, Chess among them.
        let preview = ClockAction::preview_event(ClockEventKind::Chess);
        scenario.step(&[preview], Duration::ZERO);
        scenario.step(&[], Duration::from_millis(16));
        let clock = published(scenario.as_ref());
        assert_eq!(clock.event_kind, Some(ClockEventKind::Chess));
        assert!(clock.chess.is_some());
        for entry in &clock.events {
            assert!(entry.blocked_by_chess, "{:?}", entry.kind);
            let request = ClockTriggerRequest::new(&clock, entry.kind);
            let failure = validate_clock_trigger(&request, &ui, &clock).unwrap_err();
            assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
            assert_eq!(
                failure.message,
                "The birds are playing chess; wait for them and their board to leave"
            );
        }

        // A spaceling a fight left behind keeps the birds away, and only
        // them. The Clock publishes it as no place for their board.
        let mut clock = idle;
        assert!(clock.events.iter().all(|entry| !entry.blocked_by_chess));
        clock.stranded = Some(ClockStrandedState {
            spaceling: Some(ClockStrandedSpaceling {
                fight_id: 1,
                slot: 0,
                breath_used_ticks: 0,
                phase: ClockStrandedPhase::Standing,
                phase_tick: 0,
                age_ticks: 0,
                position_milli: [0, 0],
                facing_right: true,
                perch: None,
                wood_trip: None,
                workshop: None,
                launch: None,
                crew_launch: None,
                flags: 0,
                flights: 0,
                energy_milli: 1000,
                jetpack_active: false,
                knockdowns: 0,
                dodges: 0,
                leaving: None,
            }),
            flag: None,
            monument: None,
            accounting: Default::default(),
        });
        let chess = clock
            .events
            .iter_mut()
            .find(|entry| entry.kind == ClockEventKind::Chess)
            .unwrap();
        chess.blocked_by_arena = Some(ClockArenaUnavailable::Placement);
        let request = ClockTriggerRequest::new(&clock, ClockEventKind::Chess);
        let failure = validate_clock_trigger(&request, &ui, &clock).unwrap_err();
        assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(failure.message, "Chess waits for the spaceling to leave");
        let request = ClockTriggerRequest::new(&clock, ClockEventKind::ColorCycle);
        validate_clock_trigger(&request, &ui, &clock).unwrap();
    }

    #[test]
    fn player_duck_event_restrictions_are_public_and_trigger_failures_are_explicit() {
        use crate::client_scenarios::{ScenarioStartMode, registration};
        use crate::render::Viewport;
        use engine_common::{ClockEventKind, Settings};
        use scenario_clock::{ClockAction, ClockReading};
        let mut scenario = registration("clock")
            .unwrap()
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        scenario.step(
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 56).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        let mut clock = scenario.clock_state().unwrap();
        clock.scenario_revision = 7;
        let mut ui = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 1,
            screen: UiScreen::Gameplay,
            active_scenario: Some("clock".into()),
            selected_scenario: "clock".into(),
            selected_control: None,
            controls: vec![],
            actions: vec![],
            scenario_revision: Some(7),
            paused: false,
            benchmark_active: false,
            error: None,
        };
        assert_eq!(
            ClockState::from_json(&clock.to_json().unwrap()).unwrap(),
            clock
        );
        for event in ClockEventKind::ALL {
            let request = ClockTriggerRequest::new(&clock, event);
            let result = validate_clock_trigger(&request, &ui, &clock);
            let entry = clock
                .events
                .iter()
                .find(|entry| entry.kind == event)
                .unwrap();
            if entry.blocked_by_duck {
                let failure = result.unwrap_err();
                assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
                assert!(failure.message.contains("dismiss the duck"));
                assert_eq!(failure.current_clock_state, Some(clock.clone()));
            } else if entry.blocked_by_spider {
                // Spider waits only for incompatible active events, not ducks or crows.
                let failure = result.unwrap_err();
                assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
                assert_eq!(
                    failure.message,
                    "The spider waits for the visitor or event to finish"
                );
            } else {
                result.unwrap();
            }
        }
        // Duck-first staging leaves Clock in the 120-tick post-admission
        // cooldown (`can_trigger == false`); Spider must still validate cleanly.
        let mut cooldown_clock = clock.clone();
        cooldown_clock.lifecycle = "cooldown".into();
        cooldown_clock.can_trigger = false;
        cooldown_clock.event_kind = None;
        validate_clock_trigger(
            &ClockTriggerRequest::new(&cooldown_clock, ClockEventKind::Spider),
            &ui,
            &cooldown_clock,
        )
        .unwrap();
        scenario.step(
            &[ClockAction::preview_event(ClockEventKind::Crow)],
            Duration::ZERO,
        );
        for _ in 0..121 {
            scenario.step(&[], Duration::from_millis(16));
        }
        clock = scenario.clock_state().unwrap();
        clock.scenario_revision = 7;
        assert!(clock.can_trigger);
        let request = ClockTriggerRequest::new(&clock, ClockEventKind::Crow);
        let failure = validate_clock_trigger(&request, &ui, &clock).unwrap_err();
        assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
        assert!(failure.message.contains("crow is already visiting"));
        assert_eq!(failure.current_clock_state, Some(clock.clone()));
        validate_clock_trigger(
            &ClockTriggerRequest::new(&clock, ClockEventKind::Rain),
            &ui,
            &clock,
        )
        .unwrap();
        // Whatever the run's arena would refuse is unavailable, for its reason.
        let mut refused = clock.clone();
        let rain = refused
            .events
            .iter_mut()
            .find(|event| event.kind == ClockEventKind::Rain)
            .unwrap();
        rain.blocked_by_arena = Some(engine_common::ClockArenaUnavailable::LayoutIncompatible);
        let request = ClockTriggerRequest::new(&refused, ClockEventKind::Rain);
        let failure = validate_clock_trigger(&request, &ui, &refused).unwrap_err();
        assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(
            failure.message,
            engine_common::ClockArenaUnavailable::LayoutIncompatible.notice()
        );
        assert_eq!(failure.current_clock_state, Some(refused));
        let request = ClockTriggerRequest::new(&clock, ClockEventKind::Marquee);
        ui.screen = UiScreen::PauseMain;
        assert_eq!(
            validate_clock_trigger(&request, &ui, &clock)
                .unwrap_err()
                .code,
            ControlFailureCode::WrongScreen
        );
    }

    #[test]
    fn busy_screen_exposes_read_only_progress_and_rejects_launch_actions() {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};
        use std::rc::Rc;

        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        window.set_launcher_visible(true);
        window.set_launcher_settings_visible(true);
        window.set_launcher_busy(true);
        window.set_launcher_scenario("pizza".into());
        window.set_launcher_busy_stage("saving_settings".into());
        window.set_launcher_busy_elapsed("12.4 s".into());
        window.set_launcher_diagnostics("launch_state=busy\nlaunch_save_ms=0".into());
        // A previous instance must not appear active behind the busy launcher.
        window.set_runtime_diagnostics(
            "scenario=clock\nscenario_revision=4\npaused=true\nbenchmark_active=false".into(),
        );
        let controls = host::new_scenario_controls();
        let (input, gamepads) = crate::input::new_shared_input();
        let mut input_automation = InputAutomation::new(input, gamepads);
        let mut chess_activation = ChessActivation::default();
        let mut scene_mutation_pending = SceneMutationPending::default();
        let mut tracker = UiStateTracker::default();
        let mut request = |command| {
            let (mut reader, stream) = std::os::unix::net::UnixStream::pair().unwrap();
            reader
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            handle_request(
                &window,
                ControlRequest {
                    command,
                    response: ResponseWriter { stream },
                    received_at: Instant::now(),
                },
                &mut tracker,
                &controls,
                &mut input_automation,
                &mut chess_activation,
                &mut scene_mutation_pending,
            );
            let mut reply = String::new();
            reader.read_to_string(&mut reply).unwrap();
            reply
        };
        let reply = request(ControlCommand::UiState);
        let state = UiState::from_json(reply.trim().strip_prefix("ok ").unwrap()).unwrap();
        assert_eq!(state.screen, UiScreen::LauncherBusy);
        assert_eq!(state.selected_scenario, "pizza");
        assert!(state.active_scenario.is_none());
        assert!(state.scenario_revision.is_none());
        assert!(state.actions.is_empty());
        assert_eq!(state.controls[0].value.as_deref(), Some("saving_settings"));
        assert_eq!(state.controls[1].value.as_deref(), Some("12.4 s"));
        assert!(request(ControlCommand::Status).contains("launch_state=busy"));
        for (command, expected) in [
            (
                ControlCommand::UiPress(UiPressRequest::new(UiAction::Start)),
                ControlFailureCode::ActionUnavailable,
            ),
            (
                ControlCommand::UiActivate(UiActivateRequest::new("launcher.start")),
                ControlFailureCode::ControlUnavailable,
            ),
            (
                ControlCommand::UiActivate(UiActivateRequest::new("launcher.busy.stage")),
                ControlFailureCode::ControlDisabled,
            ),
        ] {
            let reply = request(command);
            let failure =
                ControlFailure::from_json(reply.trim().strip_prefix("error ").unwrap()).unwrap();
            assert_eq!(failure.code, expected);
            assert_eq!(failure.current_state, Some(state.clone()));
        }
        assert_eq!(
            request(ControlCommand::HostBenchmark),
            "error a launch is already in progress\n"
        );
        // Status retains the previous launch timings after the overlay closes.
        window.set_launcher_busy(false);
        window.set_launcher_diagnostics("launch_state=complete\nlaunch_save_ms=13512".into());
        assert!(request(ControlCommand::Status).contains("launch_save_ms=13512"));
        // Benchmark callers must receive an acknowledgement, not a launch
        // failure merely because the menu is still visible during preparation.
        window.set_scenario_benchmark_available(true);
        let weak = window.as_weak();
        window.on_launcher_start_benchmark(move || weak.upgrade().unwrap().set_launcher_busy(true));
        assert_eq!(
            request(ControlCommand::HostBenchmark),
            "ok benchmark requested\n"
        );
    }

    #[test]
    fn clock_benchmark_parser_accepts_only_one_known_fixture_and_theme() {
        use crate::client_scenarios::{ClockBenchmarkCase, ClockBenchmarkTheme};
        for (body, case, theme) in [
            (
                "idle\n",
                ClockBenchmarkCase::Idle,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "rain\n",
                ClockBenchmarkCase::Rain,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "aquarium\n",
                ClockBenchmarkCase::Aquarium,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "idle\nnormal\n",
                ClockBenchmarkCase::Idle,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "rain\nchristmas\n",
                ClockBenchmarkCase::Rain,
                ClockBenchmarkTheme::Christmas,
            ),
            (
                "aquarium\nturning\n",
                ClockBenchmarkCase::Aquarium,
                ClockBenchmarkTheme::Turning,
            ),
            (
                "crow\n",
                ClockBenchmarkCase::Crow,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "flock\n",
                ClockBenchmarkCase::Flock,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "rain-crow\n",
                ClockBenchmarkCase::RainCrow,
                ClockBenchmarkTheme::Normal,
            ),
            (
                "rain-flock\nchristmas\n",
                ClockBenchmarkCase::RainFlock,
                ClockBenchmarkTheme::Christmas,
            ),
        ] {
            assert!(
                matches!(
                    parse_command(&format!("host clock-benchmark\n{body}")),
                    Ok(ControlCommand::ClockBenchmark(fixture))
                        if fixture.case == case && fixture.theme == theme
                ),
                "{body:?}"
            );
        }
        for body in [
            "host clock-benchmark\n",
            "host clock-benchmark\nfalling\n",
            "host clock-benchmark\nRAIN\n",
            "host clock-benchmark\nrain\nstatus\n",
            "host clock-benchmark\nrain\nCHRISTMAS\n",
            "host clock-benchmark\nrain\nchristmas\nstatus\n",
        ] {
            assert!(parse_command(body).is_err(), "{body:?}");
        }
    }

    #[test]
    fn parse_plan_control_rejects_missing_invalid_or_extra_input() {
        for mode in [
            crate::gpu_scene::PlanMode::Reference,
            crate::gpu_scene::PlanMode::Reserved,
            crate::gpu_scene::PlanMode::Scratch,
            crate::gpu_scene::PlanMode::Prepared,
            crate::gpu_scene::PlanMode::Lazy,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-plan\n{}\n", mode.name())),
                Ok(ControlCommand::GpuPlan(actual)) if actual == mode)
            );
        }
        for command in [
            "host gpu-plan\n",
            "host gpu-plan\non\n",
            "host gpu-plan\nreserved\nstatus\n",
        ] {
            assert!(parse_command(command).is_err());
        }
    }

    #[test]
    fn parse_source_control_is_explicit_and_bounded() {
        for mode in [
            crate::gpu_scene::SourceMode::Reference,
            crate::gpu_scene::SourceMode::Pooled,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-source\n{}\n", mode.name())), Ok(ControlCommand::GpuSource(actual)) if actual == mode)
            );
        }
        for body in [
            "host gpu-source\n",
            "host gpu-source\non\n",
            "host gpu-source\npooled\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn parse_stroke_control_is_explicit_and_bounded() {
        for mode in [
            crate::gpu_scene::StrokeMode::Off,
            crate::gpu_scene::StrokeMode::Conservative,
            crate::gpu_scene::StrokeMode::Checked,
        ] {
            assert!(matches!(
                parse_command(&format!("host gpu-strokes\n{}\n", mode.name())),
                Ok(ControlCommand::GpuStrokes(actual)) if actual == mode
            ));
        }
        for body in [
            "host gpu-strokes\n",
            "host gpu-strokes\non\n",
            "host gpu-strokes\nconservative\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn parse_join_control_is_explicit_and_bounded() {
        for mode in [
            crate::gpu_scene::JoinMode::Reference,
            crate::gpu_scene::JoinMode::Exact,
            crate::gpu_scene::JoinMode::Checked,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-joins\n{}\n", mode.name())),
                Ok(ControlCommand::GpuJoins(actual)) if actual == mode)
            );
        }
        for body in [
            "host gpu-joins\n",
            "host gpu-joins\non\n",
            "host gpu-joins\nexact\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn parse_stroke_writer_control_is_explicit_and_bounded() {
        for mode in [
            crate::gpu_scene::StrokeWriter::Stock,
            crate::gpu_scene::StrokeWriter::Bulk,
            crate::gpu_scene::StrokeWriter::BulkStatic,
            crate::gpu_scene::StrokeWriter::BulkPolygon,
            crate::gpu_scene::StrokeWriter::BulkEdges,
            crate::gpu_scene::StrokeWriter::BulkEdgesChecked,
            crate::gpu_scene::StrokeWriter::BulkPrepared,
            crate::gpu_scene::StrokeWriter::BulkPreparedChecked,
            crate::gpu_scene::StrokeWriter::BulkSinglePass,
            crate::gpu_scene::StrokeWriter::BulkSinglePassChecked,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-stroke-writer\n{}\n", mode.name())),
                Ok(ControlCommand::GpuStrokeWriter(actual)) if actual == mode)
            );
        }
        for body in [
            "host gpu-stroke-writer\n",
            "host gpu-stroke-writer\non\n",
            "host gpu-stroke-writer\nbulk\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn parse_admission_control_is_explicit_and_bounded() {
        for mode in [
            crate::gpu_scene::AdmissionMode::Repeated,
            crate::gpu_scene::AdmissionMode::Settled,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-admission\n{}\n", mode.name())),
                Ok(ControlCommand::GpuAdmission(actual)) if actual == mode)
            );
        }
        for body in [
            "host gpu-admission\n",
            "host gpu-admission\non\n",
            "host gpu-admission\nsettled\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn parse_screenshot_command() {
        let command = parse_command("screenshot\n/tmp/shot.png\n").unwrap();
        match command {
            ControlCommand::Screenshot { output } => {
                assert_eq!(output, PathBuf::from("/tmp/shot.png"));
            }
            ControlCommand::Status
            | ControlCommand::Health(_)
            | ControlCommand::InputPress(_)
            | ControlCommand::UiState
            | ControlCommand::UiPress(_)
            | ControlCommand::UiActivate(_)
            | ControlCommand::HostPause(_)
            | ControlCommand::HostScenarios
            | ControlCommand::HostLaunch(_)
            | ControlCommand::HostTraining(_)
            | ControlCommand::ClockState
            | ControlCommand::ClockTrigger(_)
            | ControlCommand::ClockMessage(_)
            | ControlCommand::ClockPresents(_)
            | ControlCommand::SceneState
            | ControlCommand::SceneBrain(_)
            | ControlCommand::SceneDirect(_)
            | ControlCommand::SceneClear(_)
            | ControlCommand::SceneSay(_)
            | ControlCommand::SceneCamera(_)
            | ControlCommand::SceneCue(_)
            | ControlCommand::SceneSfx(_)
            | ControlCommand::SceneCaption(_)
            | ControlCommand::HostBenchmark
            | ControlCommand::ClockBenchmark(_)
            | ControlCommand::RasterTextures(_)
            | ControlCommand::GpuScene(_)
            | ControlCommand::GpuStream(_)
            | ControlCommand::GpuStrokes(_)
            | ControlCommand::GpuJoins(_)
            | ControlCommand::GpuStrokeWriter(_)
            | ControlCommand::GpuAdmission(_)
            | ControlCommand::GpuPlan(_)
            | ControlCommand::GpuSource(_)
            | ControlCommand::GpuText(_)
            | ControlCommand::CameraZoom(_)
            | ControlCommand::RenderTrace(_)
            | ControlCommand::RasterUpload(_) => {
                panic!("expected screenshot command")
            }
        }
    }

    #[test]
    fn input_press_parser_requires_named_bounded_guarded_request() {
        let payload = r#"{"schema_version":1,"player":1,"button":"west","profile":"picade","hold_ms":120,"expected_screen":"gameplay","expected_revision":4,"expected_scenario_revision":2}"#;
        assert!(matches!(
            parse_command(&format!("input press\n{payload}\n")).unwrap(),
            ControlCommand::InputPress(_)
        ));
        for body in [
            "input press\n".into(),
            format!("input press\n{payload}\nextra\n"),
            format!("input press\n{}\n", payload.replace("120", "2001")),
            format!("input press\n{}\n", payload.replace("west", "power")),
        ] {
            assert!(matches!(
                parse_command(&body),
                Err(CommandParseError::Structured(_))
            ));
        }
    }

    #[test]
    fn reject_extra_lines() {
        assert!(parse_command("screenshot\n/tmp/shot.png\nextra\n").is_err());
    }

    #[test]
    fn parse_status_command() {
        assert!(matches!(
            parse_command("status\n"),
            Ok(ControlCommand::Status)
        ));
        assert!(parse_command("status\nextra\n").is_err());
    }

    #[test]
    fn health_requires_a_single_versioned_challenge() {
        assert!(matches!(
            parse_command("health\n{\"schema_version\":1,\"nonce\":42}\n"),
            Ok(ControlCommand::Health(spacewars_control::HealthRequest {
                nonce: 42,
                ..
            }))
        ));
        for body in [
            "health\n",
            "health\n{\"schema_version\":2,\"nonce\":42}\n",
            "health\n{\"schema_version\":1,\"nonce\":42}\nextra\n",
            "health\n{\"schema_version\":1,\"nonce\":42,\"healthy\":true}\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn health_responses_advance_and_keep_the_callers_challenge() {
        let first = health_state(42);
        let second = health_state(43);
        assert_eq!(first.nonce, 42);
        assert_eq!(second.nonce, 43);
        assert_eq!(first.process_id, std::process::id());
        assert_eq!(first.build_revision, env!("SPACEWARS_BUILD_REVISION"));
        assert_eq!(second.ui_responses, first.ui_responses + 1);
        // Unit tests have not activated a DRM output. UI responses alone are
        // deliberately insufficient to confirm presentation health.
        assert_eq!(first.presented_frames, None);
    }

    #[test]
    fn clock_commands_validate_schema_and_required_guards() {
        assert!(matches!(
            parse_command("clock state\n"),
            Ok(ControlCommand::ClockState)
        ));
        let request = ClockTriggerRequest {
            schema_version: spacewars_control::CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Falling,
            expected_scenario_revision: 9,
            expected_event_id: 2,
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        };
        assert!(
            matches!(parse_command(&format!("clock trigger\n{}\n", request.to_json().unwrap())), Ok(ControlCommand::ClockTrigger(parsed)) if parsed == request)
        );
        for body in [
            "clock state\nextra\n",
            "clock trigger\n",
            "clock trigger\n{}\n",
            "clock trigger\n{}\nextra\n",
            "clock trigger\n{\"schema_version\":2,\"expected_scenario_revision\":9,\"expected_event_id\":2}\n",
            "clock message\n",
            "clock message\n{}\n",
            "clock message\n{}\nextra\n",
        ] {
            assert!(
                matches!(parse_command(body), Err(CommandParseError::Structured(failure)) if failure.code == ControlFailureCode::InvalidRequest)
            );
        }
        let request = ClockMessageRequest {
            schema_version: spacewars_control::CLOCK_STATE_SCHEMA_VERSION,
            message: "HELLO!".parse().unwrap(),
            expected_scenario_revision: 9,
            expected_message: engine_common::ClockMarqueeMessage::default(),
        };
        assert!(
            matches!(parse_command(&format!("clock message\n{}\n", request.to_json().unwrap())), Ok(ControlCommand::ClockMessage(parsed)) if parsed == request)
        );
    }

    #[test]
    fn parse_ui_state_command() {
        assert!(matches!(
            parse_command("ui state\n"),
            Ok(ControlCommand::UiState)
        ));
        assert!(parse_command("ui state\nextra\n").is_err());
    }

    #[test]
    fn parse_ui_press_command_and_reject_invalid_payloads_structurally() {
        let request = UiPressRequest {
            schema_version: UI_STATE_SCHEMA_VERSION,
            action: UiAction::Confirm,
            expected_screen: Some(UiScreen::LauncherMain),
            expected_revision: Some(12),
        };
        let body = format!("ui press\n{}\n", request.to_json().unwrap());
        assert!(matches!(
            parse_command(&body),
            Ok(ControlCommand::UiPress(parsed)) if parsed == request
        ));

        for body in [
            "ui press\n",
            "ui press\nnot-json\n",
            "ui press\n{}\nextra\n",
        ] {
            assert!(matches!(
                parse_command(body),
                Err(CommandParseError::Structured(failure))
                    if failure.code == ControlFailureCode::InvalidRequest
            ));
        }
    }

    #[test]
    fn parse_ui_activate_command_and_reject_invalid_payloads_structurally() {
        let request = UiActivateRequest {
            schema_version: UI_STATE_SCHEMA_VERSION,
            control_id: "launcher.settings".into(),
            expected_screen: Some(UiScreen::LauncherMain),
            expected_revision: Some(12),
        };
        let body = format!("ui activate\n{}\n", request.to_json().unwrap());
        assert!(matches!(
            parse_command(&body),
            Ok(ControlCommand::UiActivate(parsed)) if parsed == request
        ));

        for body in [
            "ui activate\n",
            "ui activate\nnot-json\n",
            "ui activate\n{}\nextra\n",
        ] {
            assert!(matches!(
                parse_command(body),
                Err(CommandParseError::Structured(failure))
                    if failure.code == ControlFailureCode::InvalidRequest
            ));
        }
    }

    #[test]
    fn parse_host_pause_command_and_reject_invalid_payloads_structurally() {
        let request = HostPauseRequest {
            schema_version: UI_STATE_SCHEMA_VERSION,
            expected_screen: Some(UiScreen::Gameplay),
            expected_revision: Some(12),
        };
        let body = format!("host pause\n{}\n", request.to_json().unwrap());
        assert!(matches!(
            parse_command(&body),
            Ok(ControlCommand::HostPause(parsed)) if parsed == request
        ));

        for body in [
            "host pause\n",
            "host pause\nnot-json\n",
            "host pause\n{}\nextra\n",
        ] {
            assert!(matches!(
                parse_command(body),
                Err(CommandParseError::Structured(failure))
                    if failure.code == ControlFailureCode::InvalidRequest
            ));
        }
    }

    #[test]
    fn parse_host_benchmark_command() {
        assert!(matches!(
            parse_command("host benchmark\n"),
            Ok(ControlCommand::HostBenchmark)
        ));
        assert!(parse_command("host benchmark\nextra\n").is_err());
    }

    #[test]
    fn parse_raster_upload_is_strict_and_never_ignores_extra_lines() {
        use crate::raster::publication::UploadFormat;
        for (name, expected) in [("rgb", UploadFormat::Rgb), ("rgba", UploadFormat::Rgba)] {
            assert!(matches!(
                parse_command(&format!("host raster-upload\n{name}\n")),
                Ok(ControlCommand::RasterUpload(format)) if format == expected
            ));
        }
        for body in [
            "host raster-upload\n",
            "host raster-upload\nbgra\n",
            "host raster-upload\nrgba\nextra\n",
            "host raster-upload\nrgba rgb\n",
        ] {
            assert!(matches!(
                parse_command(body),
                Err(CommandParseError::Structured(_))
            ));
        }
    }

    #[test]
    fn texture_lifetime_parser_rejects_unknown_modes_and_extra_lines() {
        for name in ["slint", "fresh", "single", "triple"] {
            assert!(
                matches!(parse_command(&format!("host raster-textures\n{name}\n")),
                Ok(ControlCommand::RasterTextures(mode)) if mode.name() == name)
            );
        }
        for body in [
            "host raster-textures\n",
            "host raster-textures\ndouble\n",
            "host raster-textures\nsingle\nstatus\n",
        ] {
            assert!(matches!(
                parse_command(body),
                Err(CommandParseError::Structured(_))
            ));
        }
    }

    #[test]
    fn direct_scene_parser_is_explicit_and_strict() {
        for (name, mode) in [
            ("triangles", crate::gpu_scene::Mode::Triangles),
            ("paths", crate::gpu_scene::Mode::Paths),
            ("circles", crate::gpu_scene::Mode::Circles),
            ("retained", crate::gpu_scene::Mode::Retained),
            ("retained-cold", crate::gpu_scene::Mode::RetainedCold),
            (
                "retained-adaptive",
                crate::gpu_scene::Mode::RetainedAdaptive,
            ),
            ("retained-zoom", crate::gpu_scene::Mode::RetainedZoom),
            ("retained-hybrid", crate::gpu_scene::Mode::RetainedHybrid),
            (
                "retained-outlines",
                crate::gpu_scene::Mode::RetainedOutlines,
            ),
            ("retained-paced", crate::gpu_scene::Mode::RetainedPaced),
            ("retained-scan", crate::gpu_scene::Mode::RetainedScan),
            ("retained-ranges", crate::gpu_scene::Mode::RetainedRanges),
            ("retained-culled", crate::gpu_scene::Mode::RetainedCulled),
            (
                "retained-resident",
                crate::gpu_scene::Mode::RetainedResident,
            ),
            (
                "retained-resident-passes",
                crate::gpu_scene::Mode::RetainedResidentPasses,
            ),
            (
                "retained-resident-buffers",
                crate::gpu_scene::Mode::RetainedResidentBuffers,
            ),
            (
                "retained-resident-uniforms",
                crate::gpu_scene::Mode::RetainedResidentUniforms,
            ),
            (
                "retained-memoized",
                crate::gpu_scene::Mode::RetainedMemoized,
            ),
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-scene\n{name}\n")), Ok(ControlCommand::GpuScene(actual)) if actual == mode)
            );
        }
        assert!(matches!(
            parse_command("host gpu-scene\non\n"),
            Ok(ControlCommand::GpuScene(crate::gpu_scene::Mode::Triangles))
        ));
        assert!(matches!(
            parse_command("host gpu-scene\noff\n"),
            Ok(ControlCommand::GpuScene(crate::gpu_scene::Mode::Off))
        ));
        for body in [
            "host gpu-scene\n",
            "host gpu-scene\ntrue\n",
            "host gpu-scene\non\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn render_trace_parser_rejects_implicit_or_extra_commands() {
        for command in [
            "start",
            "start-text",
            "start-work",
            "start-geometry",
            "read",
            "cancel",
        ] {
            assert!(
                matches!(parse_command(&format!("host render-trace\n{command}\n")),
                Ok(ControlCommand::RenderTrace(parsed)) if parsed == command)
            );
        }
        for body in [
            "host render-trace\n",
            "host render-trace\non\n",
            "host render-trace\nstart\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn gpu_text_parser_requires_one_explicit_policy() {
        for name in ["vector", "cpu", "cpu-run-faces", "cpu-shape-faces"] {
            assert!(matches!(parse_command(&format!("host gpu-text\n{name}\n")),
                Ok(ControlCommand::GpuText(mode)) if mode.name() == name));
        }
        for body in [
            "host gpu-text\n",
            "host gpu-text\ngpu\n",
            "host gpu-text\ncpu\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn camera_zoom_parser_accepts_only_one_explicit_mode_and_legacy_alias() {
        for command in ["host camera-zoom", "host gpu-zoom"] {
            for mode in [
                crate::camera_probe::ZoomMode::Off,
                crate::camera_probe::ZoomMode::Sweep,
                crate::camera_probe::ZoomMode::SweepStop,
            ] {
                assert!(
                    matches!(parse_command(&format!("{command}\n{}\n", mode.name())),
                    Ok(ControlCommand::CameraZoom(actual)) if actual == mode)
                );
            }
            for value in ["", "on", "sweep\nstatus"] {
                assert!(parse_command(&format!("{command}\n{value}\n")).is_err());
            }
        }
    }

    #[test]
    fn gpu_stream_parser_accepts_only_one_explicit_policy() {
        for mode in [
            crate::gpu_scene::StreamMode::Shared,
            crate::gpu_scene::StreamMode::Exact,
            crate::gpu_scene::StreamMode::Bucketed,
        ] {
            assert!(
                matches!(parse_command(&format!("host gpu-stream\n{}\n", mode.name())), Ok(ControlCommand::GpuStream(actual)) if actual == mode)
            );
        }
        for body in [
            "host gpu-stream\n",
            "host gpu-stream\non\n",
            "host gpu-stream\nbucketed\nstatus\n",
        ] {
            assert!(parse_command(body).is_err());
        }
    }

    #[test]
    fn gpu_scene_allows_scenes_and_restricts_paths_reference_to_clock() {
        use crate::gpu_scene::Mode;
        for scenario in ["spacewars", "clock", "pizza"] {
            let source = format!("scenario={scenario}");
            assert!(gpu_scene_source_supported(Mode::Triangles, &source));
            assert!(gpu_scene_source_supported(Mode::Circles, &source));
            assert_eq!(
                gpu_scene_source_supported(Mode::Paths, &source),
                scenario == "clock"
            );
        }
    }

    #[test]
    fn ui_revision_changes_only_with_observed_state() {
        let observation = UiStateObservation {
            screen: UiScreen::Gameplay,
            active_scenario: Some("pizza".into()),
            selected_scenario: "pizza".into(),
            selected_control: None,
            controls: Vec::new(),
            actions: Vec::new(),
            scenario_revision: Some(7),
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let mut tracker = UiStateTracker::default();

        let first = tracker.observe(observation.clone());
        let unchanged = tracker.observe(observation.clone());
        let mut changed_observation = observation;
        changed_observation.paused = true;
        let changed = tracker.observe(changed_observation);

        assert_eq!(first.revision, 1);
        assert_eq!(unchanged.revision, first.revision);
        assert_eq!(changed.revision, first.revision + 1);
    }

    #[test]
    fn ui_revision_changes_with_inventory_state() {
        let mut observation = UiStateObservation {
            screen: UiScreen::LauncherMain,
            active_scenario: None,
            selected_scenario: "pizza".into(),
            selected_control: Some("launcher.start".into()),
            controls: vec![UiControl::new("launcher.start", "Start Game", true)],
            actions: vec![UiAction::Confirm],
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let mut tracker = UiStateTracker::default();
        let first = tracker.observe(observation.clone());

        observation.controls[0].value = Some("ready".into());
        let value_changed = tracker.observe(observation.clone());
        observation.error = Some("Could not start".into());
        let error_changed = tracker.observe(observation);

        assert_eq!(value_changed.revision, first.revision + 1);
        assert_eq!(error_changed.revision, value_changed.revision + 1);
    }

    #[test]
    fn launcher_revision_tracks_visible_training_state() {
        use engine_agent::training_workers::WorkerConfig;
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};
        use std::rc::Rc;

        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        window.set_launcher_visible(true);
        let mut tracker = UiStateTracker::default();
        crate::training_controls::publish_idle(&window, WorkerConfig::default());
        let idle = ui_state(&window, &host::new_scenario_controls(), &mut tracker).unwrap();
        assert_eq!(
            idle.controls
                .iter()
                .find(|c| c.id == "launcher.training")
                .unwrap()
                .label,
            "Training"
        );

        window.set_training_launcher_label("Training · Active".into());
        let active = ui_state(&window, &host::new_scenario_controls(), &mut tracker).unwrap();
        assert_eq!(active.revision, idle.revision + 1);
        assert_eq!(
            active
                .controls
                .iter()
                .find(|c| c.id == "launcher.training")
                .unwrap()
                .label,
            "Training · Active"
        );

        window.set_training_launcher_label("Training · Saved run".into());
        let paused = ui_state(&window, &host::new_scenario_controls(), &mut tracker).unwrap();
        assert_eq!(paused.revision, active.revision + 1);
        assert_eq!(
            paused
                .controls
                .iter()
                .find(|c| c.id == "launcher.training")
                .unwrap()
                .label,
            "Training · Saved run"
        );
    }

    #[test]
    fn ui_press_validation_checks_screen_revision_and_available_action() {
        let state = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 7,
            screen: UiScreen::LauncherMain,
            active_scenario: None,
            selected_scenario: "spacewars".into(),
            selected_control: Some("launcher.start".into()),
            controls: vec![UiControl::new("launcher.start", "Start Game", true)],
            actions: vec![UiAction::Confirm, UiAction::Start],
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let mut request = UiPressRequest::new(UiAction::Confirm);
        request.expected_screen = Some(UiScreen::LauncherSettings);
        request.expected_revision = Some(6);
        assert_eq!(
            validate_ui_press(&request, &state).unwrap_err().code,
            ControlFailureCode::WrongScreen
        );

        request.expected_screen = Some(UiScreen::LauncherMain);
        assert_eq!(
            validate_ui_press(&request, &state).unwrap_err().code,
            ControlFailureCode::StaleRevision
        );

        request.expected_revision = Some(7);
        request.action = UiAction::Back;
        let unavailable = validate_ui_press(&request, &state).unwrap_err();
        assert_eq!(unavailable.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(unavailable.current_state, Some(state.clone()));

        request.action = UiAction::Start;
        assert_eq!(validate_ui_press(&request, &state), Ok(()));
    }

    #[test]
    fn ui_activate_validation_checks_preconditions_visibility_and_enabled_state() {
        let mut state = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 7,
            screen: UiScreen::LauncherMain,
            active_scenario: None,
            selected_scenario: "spacewars".into(),
            selected_control: Some("launcher.start".into()),
            controls: vec![UiControl::new("launcher.start", "Start Game", true)],
            actions: vec![UiAction::Confirm, UiAction::Start],
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let mut request = UiActivateRequest::new("launcher.start");
        request.expected_screen = Some(UiScreen::LauncherSettings);
        request.expected_revision = Some(6);
        assert_eq!(
            validate_ui_activate(&request, &state).unwrap_err().code,
            ControlFailureCode::WrongScreen
        );

        request.expected_screen = Some(UiScreen::LauncherMain);
        assert_eq!(
            validate_ui_activate(&request, &state).unwrap_err().code,
            ControlFailureCode::StaleRevision
        );

        request.expected_revision = Some(7);
        request.control_id = "launcher.missing".into();
        let unavailable = validate_ui_activate(&request, &state).unwrap_err();
        assert_eq!(unavailable.code, ControlFailureCode::ControlUnavailable);
        assert_eq!(unavailable.current_state, Some(state.clone()));

        request.control_id = "launcher.start".into();
        state.controls[0].enabled = false;
        assert_eq!(
            validate_ui_activate(&request, &state).unwrap_err().code,
            ControlFailureCode::ControlDisabled
        );

        state.controls[0].enabled = true;
        assert_eq!(validate_ui_activate(&request, &state), Ok(()));
    }

    #[test]
    fn host_pause_validation_requires_current_gameplay() {
        let mut state = UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 7,
            screen: UiScreen::LauncherMain,
            active_scenario: None,
            selected_scenario: "spacewars".into(),
            selected_control: Some("launcher.start".into()),
            controls: vec![UiControl::new("launcher.start", "Start Game", true)],
            actions: UiAction::ALL.to_vec(),
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
            error: None,
        };
        let mut request = HostPauseRequest::new();
        request.expected_screen = Some(UiScreen::Gameplay);
        request.expected_revision = Some(7);
        assert_eq!(
            validate_host_pause(&request, &state).unwrap_err().code,
            ControlFailureCode::WrongScreen
        );

        state.screen = UiScreen::Gameplay;
        state.active_scenario = Some("spacewars".into());
        state.selected_control = None;
        state.controls.clear();
        state.actions.clear();
        assert_eq!(validate_host_pause(&request, &state), Ok(()));

        request.expected_revision = Some(6);
        assert_eq!(
            validate_host_pause(&request, &state).unwrap_err().code,
            ControlFailureCode::StaleRevision
        );
    }

    #[test]
    fn launcher_state_ignores_stale_runtime_diagnostics() {
        let stale = "scenario=pizza\nscenario_revision=7\npaused=false\nbenchmark_active=true";

        assert_eq!(
            runtime_status_for_screen(UiScreen::LauncherMain, stale).unwrap(),
            RuntimeStatus::inactive()
        );
        assert_eq!(
            runtime_status_for_screen(UiScreen::Gameplay, stale)
                .unwrap()
                .active_scenario
                .as_deref(),
            Some("pizza")
        );
    }

    /// Every control on each page of both menus is listed, validates and
    /// presses as its row's input does. The press is logged where it would
    /// reach the host, the Fonts page, App Settings or the launch.
    #[test]
    fn every_clock_control_is_listed_on_its_page_and_activates_as_its_input_does() {
        use crate::SettingsRowKind;
        use crate::clock_menu::{self, Menu, Page};
        use engine_common::{ClockEventKind, ClockSettings};
        use scenario_clock::{
            ActivityChoice, ActivityGroup, ActivityOutcome, ActivityOutlook, ActivityRefusal,
            ClockActivity,
        };
        use slint::Model;
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};
        use std::cell::RefCell;
        use std::rc::Rc;

        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        window.set_launcher_scenario("clock".into());
        clock_menu::publish(&window, &ClockSettings::default());
        // Every activity can happen, and Player 1 plays the duck, so Play as
        // lists Stop playing too.
        let activities = ClockActivity::all()
            .map(|activity| ActivityChoice {
                activity,
                outlook: match activity {
                    ClockActivity::StopPlaying(1) => {
                        ActivityOutlook::Ready(ActivityOutcome::Release)
                    }
                    ClockActivity::StopPlaying(seat) => {
                        ActivityOutlook::Refused(ActivityRefusal::NotPlaying(seat))
                    }
                    _ => ActivityOutlook::Ready(ActivityOutcome::Start),
                },
            })
            .collect::<Vec<_>>();
        clock_menu::publish_activities(&window, &activities);
        let pressed = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&pressed);
        window.on_clock_menu_adjust(move |index, delta| {
            log.borrow_mut().push(format!("adjust {index} {delta}"));
        });
        let log = Rc::clone(&pressed);
        window.on_clock_menu_play(move |index| log.borrow_mut().push(format!("play {index}")));
        let log = Rc::clone(&pressed);
        window.on_clock_fonts_open(move || log.borrow_mut().push("fonts".to_owned()));
        let log = Rc::clone(&pressed);
        window.on_art_open(move || log.borrow_mut().push("art-studio".to_owned()));
        let log = Rc::clone(&pressed);
        window.on_art_select(move |local| {
            assert!(!local);
            log.borrow_mut().push("restore-art".to_owned());
        });
        let log = Rc::clone(&pressed);
        window.on_launcher_start_game(move || log.borrow_mut().push("start".to_owned()));
        let log = Rc::clone(&pressed);
        window.on_ingame_resume(move || log.borrow_mut().push("resume".to_owned()));
        let log = Rc::clone(&pressed);
        window.on_ingame_restart(move || log.borrow_mut().push("restart".to_owned()));
        let log = Rc::clone(&pressed);
        window.on_ingame_return_launcher(move || {
            log.borrow_mut().push("return-to-launcher".to_owned());
        });
        let log = Rc::clone(&pressed);
        window.on_sound_open(move || log.borrow_mut().push("sound".to_owned()));
        // Shows `page` in `menu`, as a script would find it.
        let open = |menu, page| {
            window.set_launcher_visible(menu == Menu::Launcher);
            window.set_launcher_settings_visible(menu == Menu::Launcher);
            window.set_ingame_menu_visible(menu == Menu::Pause);
            window.set_ingame_clock_visible(menu == Menu::Pause);
            window.set_ingame_controls_visible(false);
            clock_menu::show(&window, menu, page, None);
        };
        let mut tracker = UiStateTracker::default();
        let mut listed = Vec::new();
        for menu in [Menu::Pause, Menu::Launcher] {
            let prefix = match menu {
                Menu::Pause => "pause.clock.",
                Menu::Launcher => "launcher.settings.clock.",
            };
            let pages = match menu {
                Menu::Pause => &[
                    Page::Activities,
                    Page::Play,
                    Page::Invite,
                    Page::Start,
                    Page::More,
                    Page::Top,
                    Page::Look,
                    Page::Bedtime,
                    Page::Artwork,
                    Page::Events,
                ][..],
                Menu::Launcher => &[
                    Page::Top,
                    Page::Look,
                    Page::Bedtime,
                    Page::Artwork,
                    Page::Events,
                ],
            };
            for &page in pages {
                open(menu, page);
                let rows = clock_menu::page_rows(&window, menu)
                    .iter()
                    .collect::<Vec<_>>();
                let screen = page.screen(menu);
                let state =
                    ui_state(&window, &host::new_scenario_controls(), &mut tracker).unwrap();
                assert_eq!(state.screen, screen);
                let ids = state
                    .controls
                    .iter()
                    .map(|control| control.id.clone())
                    .collect::<Vec<_>>();
                let mut targets = clock_menu::targets(&window, menu)
                    .into_iter()
                    .map(|(control, _, _)| control.id)
                    .collect::<Vec<_>>();
                if menu == Menu::Launcher {
                    targets.push("launcher.settings.start".into());
                }
                assert_eq!(ids, targets);
                for id in ids {
                    open(menu, page);
                    let state =
                        ui_state(&window, &host::new_scenario_controls(), &mut tracker).unwrap();
                    let request = UiActivateRequest {
                        schema_version: UI_STATE_SCHEMA_VERSION,
                        control_id: id.clone(),
                        expected_screen: Some(screen),
                        expected_revision: Some(state.revision),
                    };
                    assert!(validate_ui_activate(&request, &state).is_ok(), "{id}");
                    pressed.borrow_mut().clear();
                    assert!(crate::ui_activation::activate(&window, &id), "{id}");
                    listed.push(id.clone());
                    // The pause menu's first page and More keep the names the
                    // pause menu's controls have in every scenario, the
                    // activities are named after their pages, and Renderer,
                    // Raster Scale, Back and Start keep the names they have in
                    // every scenario's settings.
                    let name = match (page, id.as_str()) {
                        (Page::Activities, "pause.clock") => "settings",
                        (Page::More, "pause.more.back") => "back",
                        (Page::Activities | Page::More, id) => id.strip_prefix("pause.").unwrap(),
                        (Page::Play, id) => id.strip_prefix("pause.play.").unwrap(),
                        (Page::Invite, id) => id.strip_prefix("pause.invite.").unwrap(),
                        (Page::Start, id) => id.strip_prefix("pause.events.").unwrap(),
                        (_, id) => id
                            .strip_prefix(prefix)
                            .or_else(|| id.strip_prefix("launcher.settings."))
                            .unwrap(),
                    };
                    let (base, end) = name.split_once('.').unwrap_or((name, ""));
                    if base == "start" {
                        assert_eq!(*pressed.borrow(), ["start"]);
                        continue;
                    }
                    let Some(row) = rows.iter().position(|row| row.id == base) else {
                        // Back goes up a page, onto the row that opened it, or
                        // from the launcher's top page out of the menu.
                        assert_eq!(base, "back", "{id}");
                        let (parent, opener) = match (menu, page) {
                            (Menu::Launcher, Page::Top) => {
                                assert_eq!(Menu::showing(&window), None, "{id}");
                                continue;
                            }
                            (Menu::Pause, Page::Top) => (Page::Activities, "pause.clock".into()),
                            (Menu::Pause, Page::Play) => (Page::Activities, "pause.play".into()),
                            (Menu::Pause, Page::Invite) => {
                                (Page::Activities, "pause.invite".into())
                            }
                            (Menu::Pause, Page::Start) => (Page::Activities, "pause.events".into()),
                            (Menu::Pause, Page::More) => (Page::Activities, "pause.more".into()),
                            (_, Page::Bedtime) => (Page::Look, format!("{prefix}bedtime")),
                            (_, Page::Artwork) => (Page::Look, format!("{prefix}artwork")),
                            _ => (Page::Top, format!("{prefix}{}", page.name())),
                        };
                        assert_eq!(clock_menu::page(&window), parent, "{id}");
                        assert_eq!(clock_menu::selected(&window, menu), opener, "{id}");
                        continue;
                    };
                    let expected = match (end, rows[row].kind) {
                        ("previous", SettingsRowKind::Choice) => vec![format!("adjust {row} -1")],
                        ("next", SettingsRowKind::Choice) | ("", SettingsRowKind::Switch) => {
                            vec![format!("adjust {row} 1")]
                        }
                        ("play", _) => vec![format!("play {row}")],
                        ("", SettingsRowKind::Page) if base == "fonts" => vec!["fonts".to_owned()],
                        ("", SettingsRowKind::Page) => {
                            let opened = match (page, base) {
                                (_, "settings") => Page::Top,
                                (Page::Activities, "events") => Page::Start,
                                (_, base) => Page::named(base),
                            };
                            assert_eq!(clock_menu::page(&window), opened, "{id}");
                            Vec::new()
                        }
                        // An activity asks the Clock for its choice, as Play
                        // does.
                        ("", SettingsRowKind::Action)
                            if matches!(page, Page::Play | Page::Invite | Page::Start) =>
                        {
                            vec![format!("play {row}")]
                        }
                        // Controls shows the help over the pause menu.
                        ("", SettingsRowKind::Action) if base == "controls" => {
                            assert!(window.get_ingame_controls_visible(), "{id}");
                            assert_eq!(Menu::showing(&window), None, "{id}");
                            Vec::new()
                        }
                        ("", SettingsRowKind::Action) => vec![base.to_owned()],
                        other => panic!("{id} names no press on its row: {other:?}"),
                    };
                    assert_eq!(*pressed.borrow(), expected, "{id}");
                    if rows[row].kind != SettingsRowKind::Page {
                        assert_eq!(menu.focus(&window), row as i32, "{id}");
                    }
                }
            }
        }
        // Every event can be played from the pause menu's Settings, but not
        // from the launcher, and these IDs, which scripts and the docs use,
        // keep their names.
        for kind in ClockEventKind::ALL {
            let play = format!("pause.clock.{}.play", kind.as_str());
            assert!(listed.contains(&play), "{play}");
        }
        assert!(
            !listed
                .iter()
                .any(|id| id.starts_with("launcher.") && id.ends_with(".play"))
        );
        // Every event can be chosen from Invite, if it is a visitor, or from
        // Events.
        for kind in ClockEventKind::ALL {
            let page = match ClockActivity::Event(kind).group() {
                ActivityGroup::Invite => "invite",
                _ => "events",
            };
            let id = format!("pause.{page}.{}", kind.as_str());
            assert!(listed.contains(&id), "{id}");
        }
        for id in [
            "launcher.settings.back",
            "launcher.settings.clock.crow.next",
            "launcher.settings.clock.duck.next",
            "launcher.settings.clock.event-profile.previous",
            "launcher.settings.clock.events",
            "launcher.settings.clock.fonts",
            "launcher.settings.clock.look",
            "launcher.settings.clock.marquee.next",
            "launcher.settings.clock.rain.previous",
            "launcher.settings.clock.show-date",
            "launcher.settings.clock.theme.next",
            "launcher.settings.clock.time-format.next",
            "launcher.settings.start",
            "pause.clock",
            "pause.clock.crow.next",
            "pause.clock.event-profile.next",
            "pause.clock.events",
            "pause.clock.fonts",
            "pause.clock.grass",
            "pause.clock.lamps.next",
            "pause.clock.look",
            "pause.clock.marquee.next",
            "pause.clock.rain.previous",
            "pause.clock.show-date",
            "pause.clock.theme.next",
            "pause.clock.time-format.next",
            "pause.controls",
            "pause.events",
            "pause.events.back",
            "pause.events.rain",
            "pause.invite",
            "pause.invite.back",
            "pause.invite.chess",
            "pause.invite.crow",
            "pause.more",
            "pause.more.back",
            "pause.play",
            "pause.play.back",
            "pause.play.duck",
            "pause.play.seat.next",
            "pause.play.seat.previous",
            "pause.play.stop",
            "pause.restart",
            "pause.resume",
            "pause.return-to-launcher",
            "pause.sound",
        ] {
            assert!(listed.iter().any(|listed| listed == id), "{id}");
        }
    }

    #[test]
    fn parse_host_scenarios_and_launch_commands() {
        assert!(matches!(
            parse_command("host scenarios\n"),
            Ok(ControlCommand::HostScenarios)
        ));
        assert!(matches!(
            parse_command("host scenarios\nextra\n"),
            Err(CommandParseError::Structured(_))
        ));

        let payload = HostLaunchRequest::new("clock").to_json().unwrap();
        assert!(matches!(
            parse_command(&format!("host launch\n{payload}\n")),
            Ok(ControlCommand::HostLaunch(req)) if req.scenario == "clock"
        ));
        for bad in [
            "host launch\n",
            "host launch\nnot-json\n",
            "host launch\n{\"schema_version\":1,\"scenario\":\"\"}\n",
            "host launch\n{\"schema_version\":1,\"scenario\":\"clock\"}\nextra\n",
        ] {
            assert!(
                matches!(parse_command(bad), Err(CommandParseError::Structured(_))),
                "expected structured error for {bad:?}"
            );
        }

        let mut train_req = HostTrainingRequest::new();
        train_req.view = Some(spacewars_control::TrainingViewMode::Split);
        train_req.panel = Some(spacewars_control::TrainingPanel::Replay);
        train_req.run = Some("smb-v3".into());
        let train_payload = train_req.to_json().unwrap();
        assert!(matches!(
            parse_command(&format!("host training\n{train_payload}\n")),
            Ok(ControlCommand::HostTraining(req)) if req == train_req
        ));
        for bad in [
            "host training\n",
            "host training\nnot-json\n",
            "host training\n{\"schema_version\":1,\"run\":\"  \"}\n",
            "host training\n{\"schema_version\":1}\nextra\n",
        ] {
            assert!(
                matches!(parse_command(bad), Err(CommandParseError::Structured(_))),
                "expected structured error for {bad:?}"
            );
        }
    }

    #[test]
    fn clock_scenario_id_allows_launch_variants_and_rejects_other_scenarios() {
        for id in ["clock", "clock-launch", "clock-crewed-launch"] {
            assert!(is_clock_scenario_id(id), "{id} should allow Clock controls");
        }
        for id in ["spacewars", "pizza", "chess", "nes"] {
            assert!(
                !is_clock_scenario_id(id),
                "{id} must not allow Clock controls"
            );
        }
    }
}
