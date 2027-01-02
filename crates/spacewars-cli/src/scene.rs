//! Live scene inspection (`scene state`), brain hot-swap (`scene brain`),
//! executive goal leases (`scene direct`, `scene clear`), and predicate
//! synchronization (`scene wait`) CLI subcommands.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use clap::{ArgGroup, Subcommand, ValueEnum};
use serde::Serialize;
use spacewars_control::{
    ClockTriggerRequest, ControlClient, ControlFailure, ControlFailureCode, DirectorDirective,
    DirectorEmote, DirectorGoal, DirectorTarget, LIVE_CAPTION_DEFAULT_DURATION_MS,
    LIVE_CAPTION_MAX_DURATION_MS, LIVE_CAPTION_MIN_DURATION_MS, SCENE_STATE_SCHEMA_VERSION,
    STAGE_CAMERA_DEFAULT_EASE_SECONDS, STAGE_SFX_DEFAULT_PITCH, STAGE_SFX_DEFAULT_VOLUME,
    SceneActorController, SceneBrainRequest, SceneBrainResult, SceneCameraRequest,
    SceneCameraResult, SceneCaptionRequest, SceneCaptionResult, SceneClearRequest,
    SceneClearResult, SceneCueRequest, SceneCueResult, SceneDirectRequest, SceneDirectResult,
    SceneSayRequest, SceneSayResult, SceneSfxRequest, SceneSfxResult, SceneState,
    SceneStatePredicate, SceneWaitAnyRequest, SceneWaitResult, SpeechBubbleStyle, StageBeat,
    StageCameraMode, StageLeaseBinding, StageNarrationConfig, StagePlayScript, StageSfxKind,
    StageWaitCondition,
};

use super::{CliError, control_error, human_error, parse_timeout};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ControllerArg {
    Human,
    C3,
    Scripted,
}

impl From<ControllerArg> for SceneActorController {
    fn from(value: ControllerArg) -> Self {
        match value {
            ControllerArg::Human => Self::Human,
            ControllerArg::C3 => Self::C3,
            ControllerArg::Scripted => Self::Scripted,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum SceneCommand {
    /// Inspect the active scenario's actors, goals, and world summary in meters.
    State {
        /// Emit the versioned scene snapshot as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Hot-swap a live actor's brain without restarting the scenario.
    Brain {
        /// Stable actor ID (e.g. clock.duck, clock.crow, clock.crow:0,
        /// clock.tank:0, spacewars.ship:1, spacewars.pilot:0,
        /// spaceling_lab.spaceling).
        actor: String,
        /// Brain specifier: a C3 slug, file path, builtin[:<slug>], roster,
        /// mix, scripted, or human.
        brain: String,
        /// Reject the swap if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the swap.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Lease a bounded-TTL high-level executive goal to a live actor.
    Direct {
        /// Stable actor ID (e.g. clock.duck, clock.crow, clock.crow:0,
        /// clock.spider, clock.tank:0, clock.lamp:left, clock.lamp:right,
        /// spacewars.ship:0, spacewars.pilot:0, spaceling_lab.spaceling).
        actor: String,
        /// Executive directive (go_to, follow, hold, engage, land_on, escort,
        /// perch, peck, exit, dwell, grip, board_ship, exit_ship, emote).
        directive: String,
        /// Optional semantic or coordinate target: point(x,y), floor(x), actor(id),
        /// planet(id), nearest_unowned, digit(slot), exit(left|right|auto), self.
        target: Option<String>,
        /// Lease time-to-live (bounded between 100ms and 300s).
        #[arg(long, default_value = "5s", value_parser = parse_timeout)]
        ttl: Duration,
        /// Allow firing weapons while executing this lease.
        #[arg(long, conflicts_with = "weapons_hold")]
        weapons_free: bool,
        /// Hold fire while executing this lease.
        #[arg(long, conflicts_with = "weapons_free")]
        weapons_hold: bool,
        /// Arrival tolerance in canonical Spacewars meters.
        #[arg(long)]
        arrival_radius: Option<f32>,
        /// Standoff distance in canonical Spacewars meters (for follow/escort/perch).
        #[arg(long)]
        stand_off: Option<f32>,
        /// Optional target to face while holding, dwelling, perching, pecking, or emoting.
        #[arg(long)]
        face: Option<String>,
        /// Optional physical emote beat (`hop`, `dive`, `flap`, `look`) for `emote`.
        #[arg(long)]
        emote: Option<String>,
        /// Optional spotlight narrow factor (`0.0..=1.0`, for `clock.lamp:left|right`).
        #[arg(long)]
        narrow: Option<f32>,
        /// Optional spotlight brightness (`0.0..=1.2`, for `clock.lamp:left|right`).
        #[arg(long)]
        brightness: Option<f32>,
        /// Reject the directive if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the directive.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Display (or clear) an ephemeral speech or thought bubble above a live actor.
    Say {
        /// Stable actor ID (e.g. clock.duck, clock.crow:0, clock.spider, spacewars.pilot:0).
        actor: String,
        /// Speech text (up to 120 chars). Omit or pass `--clear` to dismiss the bubble.
        text: Option<String>,
        /// Bubble duration (bounded between 300ms and 30s).
        #[arg(long, default_value = "4s", value_parser = parse_timeout)]
        ttl: Duration,
        /// Visual bubble style (`speech`, `thought`, `shout`).
        #[arg(long, default_value = "speech")]
        style: String,
        /// Optional Piper or `espeak:` voice to speak this line on the sequential live speech queue.
        #[arg(long)]
        voice: Option<String>,
        /// Optional speaking rate in words per minute (requires `--voice`).
        #[arg(long)]
        rate_wpm: Option<u16>,
        /// Flush active/queued voiced speech before speaking or clearing.
        #[arg(long)]
        interrupt: bool,
        /// Clear any active bubble on this actor.
        #[arg(long)]
        clear: bool,
        /// Reject the request if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the bubble.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Clear active director lease(s) immediately so actors return to autonomy.
    Clear {
        /// Optional actor ID or prefix (e.g. clock.duck, clock.crow, clock.spider). Omit to clear all leases.
        actor: Option<String>,
        /// Reject the clear if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the clear.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Cut, pan, zoom, follow, or multi-target `fit` the live visual stage camera.
    Camera {
        /// Framing mode (`wide`, `focus`, `follow`, or `fit`).
        mode: String,
        /// One framing target (for `focus`/`follow`) or multiple targets (for `fit`):
        /// `actor(id)`, `floor(x)`, `digit(0..3)`, `point(x,y)`, `planet(id)`.
        targets: Vec<String>,
        /// Zoom factor (`1.0..=4.0`; max zoom cap for `fit`).
        #[arg(long)]
        zoom: Option<f32>,
        /// World-space margin in meters around all `fit` targets (`0..=60`).
        #[arg(long)]
        padding: Option<f32>,
        /// World-space `[dx,dy]` framing offset (`x,y`, `+y = up`).
        #[arg(long, allow_hyphen_values = true, value_parser = parse_xy_offset)]
        offset: Option<[f32; 2]>,
        /// Smooth transition duration in seconds (`0` for hard cut).
        #[arg(long, default_value_t = STAGE_CAMERA_DEFAULT_EASE_SECONDS)]
        ease: f32,
        /// Live camera lease TTL (`500ms..=300s`; defaults to `30s` on non-`wide` modes).
        #[arg(long, value_parser = parse_timeout)]
        ttl: Option<Duration>,
        /// Reject if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the camera beat.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Apply one or more instant stage beats (`trigger`, `direct`, `say`,
    /// `clear`, `brain`, `camera`, `sfx`, `caption`, `parallel`) atomically.
    #[command(group(
        ArgGroup::new("cue_source")
            .required(true)
            .args(["json_input", "file"])
    ))]
    Cue {
        /// Inline JSON cue object (`{"beat":{...}}` or `{"beats":[...]}`).
        #[arg(long)]
        json_input: Option<String>,
        /// Path to a JSON cue file (or `-` to read from stdin).
        #[arg(long)]
        file: Option<PathBuf>,
        /// Optional live camera lease TTL applied to non-`wide` camera beats in this cue.
        #[arg(long, value_parser = parse_timeout)]
        camera_ttl: Option<Duration>,
        /// Interrupt active/queued live speech right before committing this cue's audio beats.
        #[arg(long)]
        interrupt_speech: bool,
        /// Reject if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the cue bundle.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Play a built-in deterministic procedural sound effect or sting live.
    Sfx {
        /// Built-in sound effect name (`rimshot`, `sad_trombone`, `boing`, `thunder`,
        /// `chime`, `fanfare`, `dramatic_sting`, `whoosh`, `spotlight`, `quack`,
        /// `caw`, `applause`).
        sound: String,
        /// Playback volume (`0.05..=1.5`).
        #[arg(long, default_value_t = STAGE_SFX_DEFAULT_VOLUME)]
        volume: f32,
        /// Pitch multiplier (`0.5..=2.0`).
        #[arg(long, default_value_t = STAGE_SFX_DEFAULT_PITCH)]
        pitch: f32,
        /// Reject if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the SFX.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Show, narrate, or clear the live bottom narrator caption bar.
    Caption {
        /// Caption text (up to 320 chars). Omit or pass `--clear` to dismiss the bar.
        text: Option<String>,
        /// Optional explicit display / minimum turn hold duration (250ms..=30s).
        /// Defaults to 3500ms for unvoiced captions; when omitted with `--speak`,
        /// the next queued line begins as soon as audio + breath gap finish.
        #[arg(long, value_parser = parse_timeout)]
        duration: Option<Duration>,
        /// Synthesize spoken narration on the sequential live speech queue.
        #[arg(long)]
        speak: bool,
        /// Optional Piper or `espeak:` narrator voice (implies `--speak`).
        #[arg(long)]
        voice: Option<String>,
        /// Optional speaking rate in words per minute (requires `--speak` or `--voice`).
        #[arg(long)]
        rate_wpm: Option<u16>,
        /// Flush active/queued speech before showing, speaking, or clearing.
        #[arg(long)]
        interrupt: bool,
        /// Clear any active caption bar immediately.
        #[arg(long)]
        clear: bool,
        /// Reject if the active scenario instance changed.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait for the host to apply the caption.
        #[arg(long, default_value = "3s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the result or structured failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Poll `scene state` until all supplied conditions match, or until the first
    /// condition in `--any-json` / `--any-file` matches.
    #[command(group(
        ArgGroup::new("condition")
            .required(true)
            .multiple(true)
            .args([
                "any_json",
                "any_file",
                "scenario",
                "actor",
                "actor_absent",
                "posture",
                "controller",
                "human_takeover",
                "brain",
                "event",
                "event_idle",
                "speech_idle",
                "planet_owner",
                "match_over",
                "lease_id",
                "lease_status",
                "lease_terminal",
                "tick_after",
                "ticks",
            ])
    ))]
    Wait {
        /// Inline JSON multi-event wait request (`{"any":[...]}`), returning the
        /// first matching condition with `matched_index`, `matched_name`, and `state`.
        #[arg(long, conflicts_with_all = [
            "any_file", "scenario", "actor", "actor_absent", "posture", "controller",
            "human_takeover", "brain", "event", "event_idle", "speech_idle",
            "planet_owner", "match_over", "lease_id", "lease_status",
            "lease_terminal", "tick_after", "ticks"
        ])]
        any_json: Option<String>,
        /// Path to a JSON multi-event wait request (or `-` to read from stdin).
        #[arg(long, conflicts_with_all = [
            "any_json", "scenario", "actor", "actor_absent", "posture", "controller",
            "human_takeover", "brain", "event", "event_idle", "speech_idle",
            "planet_owner", "match_over", "lease_id", "lease_status",
            "lease_terminal", "tick_after", "ticks"
        ])]
        any_file: Option<PathBuf>,
        /// Match this active scenario ID.
        #[arg(long)]
        scenario: Option<String>,
        /// Match an actor by exact ID or prefix (e.g. clock.duck, clock.crow,
        /// spacewars.ship:0).
        #[arg(long)]
        actor: Option<String>,
        /// Match when no live actor matches this exact ID or prefix.
        #[arg(long)]
        actor_absent: Option<String>,
        /// Match actor posture (e.g. grounded, airborne, landed, flying,
        /// perched, aboard, dead).
        #[arg(long)]
        posture: Option<String>,
        /// Match actor controller (human, c3, scripted).
        #[arg(long, value_enum)]
        controller: Option<ControllerArg>,
        /// Match when a live actor (filtered by `--actor` if supplied) is under
        /// human control or has `lease.status == "human_override"`.
        #[arg(long)]
        human_takeover: bool,
        /// Match actor's active brain label or slug.
        #[arg(long)]
        brain: Option<String>,
        /// Match active Clock event kind (e.g. duck, crow, tanks).
        #[arg(long)]
        event: Option<String>,
        /// Match Clock idle lifecycle with no active timed event.
        #[arg(long)]
        event_idle: bool,
        /// Wait until live voiced dialogue and narration queue have drained.
        #[arg(long)]
        speech_idle: bool,
        /// Match Spacewars planet ownership as `<planet_id>:<seat|neutral>`
        /// (for example `0:1` or `1:neutral`).
        #[arg(long, value_parser = parse_planet_owner)]
        planet_owner: Option<(usize, Option<usize>)>,
        /// Match match-over status (`--match-over` or `--match-over false`).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        match_over: Option<bool>,
        /// Match an actor's monotonic director lease ID.
        #[arg(long)]
        lease_id: Option<u64>,
        /// Match an actor's director lease status (e.g. active, arrived).
        #[arg(long)]
        lease_status: Option<String>,
        /// Match when `--lease-id` completes with any non-active outcome
        /// (arrived, blocked, target_lost, human_override, departure, or expiry).
        #[arg(long, requires = "lease_id", conflicts_with = "lease_status")]
        lease_terminal: bool,
        /// Wait until scene simulation tick exceeds this value.
        #[arg(long)]
        tick_after: Option<u64>,
        /// Wait for N unpaused simulation ticks relative to the first observed tick.
        #[arg(long)]
        ticks: Option<u64>,
        /// Fail with stale-revision if the scenario instance changes while waiting.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait (defaults to 10s when omitted; with `--any-json` /
        /// `--any-file`, an explicit `--timeout` caps JSON `timeout_ms` to the shorter limit).
        #[arg(long, value_parser = parse_timeout)]
        timeout: Option<Duration>,
        /// Emit the matched scene state or structured timeout failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Rehearse a stage-play JSON cue sheet live over IPC against the active scenario.
    ///
    /// Runs against the live running scenario (pinning its scenario revision),
    /// including live camera, procedural SFX, bottom captions, and voiced speech.
    /// Offline-only setup fields (Clock start time/date, seed, and opening title
    /// card) require `engine-client --film`.
    Play {
        /// Path to the stage-play JSON cue sheet.
        script: PathBuf,
        /// Emit a structured rehearsal summary as JSON.
        #[arg(long)]
        json: bool,
    },
}

fn parse_planet_owner(raw: &str) -> Result<(usize, Option<usize>), String> {
    let Some((planet_str, owner_str)) = raw.split_once(':') else {
        return Err(format!(
            "invalid planet owner {raw:?}; expected <planet_id>:<seat|neutral>"
        ));
    };
    let planet: usize = planet_str
        .parse()
        .map_err(|_| format!("invalid planet id {planet_str:?} in {raw:?}"))?;
    let owner =
        if owner_str.eq_ignore_ascii_case("neutral") || owner_str.eq_ignore_ascii_case("none") {
            None
        } else {
            let seat: usize = owner_str
                .parse()
                .map_err(|_| format!("invalid owner seat {owner_str:?} in {raw:?}"))?;
            Some(seat)
        };
    Ok((planet, owner))
}

fn parse_xy_offset(raw: &str) -> Result<[f32; 2], String> {
    let Some((x_str, y_str)) = raw.split_once(',') else {
        return Err(format!("expected offset as `<dx>,<dy>`, got {raw:?}"));
    };
    let dx: f32 = x_str
        .trim()
        .parse()
        .map_err(|_| format!("invalid offset dx {x_str:?} in {raw:?}"))?;
    let dy: f32 = y_str
        .trim()
        .parse()
        .map_err(|_| format!("invalid offset dy {y_str:?} in {raw:?}"))?;
    if !dx.is_finite() || !dy.is_finite() {
        return Err(format!("offset coordinates must be finite in {raw:?}"));
    }
    Ok([dx, dy])
}

fn parse_camera_mode(raw: &str) -> Result<StageCameraMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "wide" => Ok(StageCameraMode::Wide),
        "focus" => Ok(StageCameraMode::Focus),
        "follow" => Ok(StageCameraMode::Follow),
        "fit" => Ok(StageCameraMode::Fit),
        other => Err(format!(
            "unknown camera mode {other:?}; expected wide, focus, follow, or fit"
        )),
    }
}

const DEFAULT_SCENE_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

fn resolve_wait_any_timeout(
    cli_timeout: Option<Duration>,
    json_timeout_ms: Option<u64>,
) -> Duration {
    match (cli_timeout, json_timeout_ms) {
        (Some(cli), Some(json_ms)) => cli.min(Duration::from_millis(json_ms)),
        (Some(cli), None) => cli,
        (None, Some(json_ms)) => Duration::from_millis(json_ms),
        (None, None) => DEFAULT_SCENE_WAIT_TIMEOUT,
    }
}

fn deadline(timeout: Duration) -> Result<Instant, CliError> {
    Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| human_error("timeout is too large"))
}

pub fn run(client: &ControlClient, command: SceneCommand) -> Result<(), CliError> {
    match command {
        SceneCommand::State { json } => {
            let state = client
                .scene_state_before(deadline(Duration::from_secs(3))?)
                .map_err(|e| control_error(e, json))?;
            print_state(&state, json)
        }
        SceneCommand::Brain {
            actor,
            brain,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let deadline = deadline(timeout)?;
            let mut request = SceneBrainRequest::new(actor, brain);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_brain_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_brain_result(&result, json)
        }
        SceneCommand::Direct {
            actor,
            directive,
            target,
            ttl,
            weapons_free,
            weapons_hold,
            arrival_radius,
            stand_off,
            face,
            emote,
            narrow,
            brightness,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_directive = DirectorDirective::parse(&directive).map_err(human_error)?;
            let parsed_target = match target {
                Some(raw) => DirectorTarget::parse(&raw).map_err(human_error)?,
                None => parsed_directive.default_target().ok_or_else(|| {
                    human_error(format!(
                        "directive {:?} requires an explicit target (e.g. point(x,y), actor(id), planet(id), digit(slot))",
                        parsed_directive.as_str()
                    ))
                })?,
            };
            let ttl_ms = u32::try_from(ttl.as_millis())
                .map_err(|_| human_error("ttl exceeds maximum supported duration"))?;
            let mut goal = DirectorGoal::new(parsed_directive, parsed_target, ttl_ms);
            goal.weapons_free = if weapons_free {
                Some(true)
            } else if weapons_hold {
                Some(false)
            } else {
                None
            };
            goal.arrival_radius = arrival_radius;
            goal.stand_off = stand_off;
            goal.face = face
                .as_deref()
                .map(DirectorTarget::parse)
                .transpose()
                .map_err(human_error)?;
            goal.emote = emote
                .as_deref()
                .map(DirectorEmote::parse)
                .transpose()
                .map_err(human_error)?;
            goal.narrow = narrow;
            goal.brightness = brightness;
            goal.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let mut request = SceneDirectRequest::new(actor, goal);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_direct_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_direct_result(&result, json)
        }
        SceneCommand::Say {
            actor,
            text,
            ttl,
            style,
            voice,
            rate_wpm,
            interrupt,
            clear,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_style = SpeechBubbleStyle::parse(&style).map_err(human_error)?;
            let final_text = if clear {
                String::new()
            } else {
                text.unwrap_or_default()
            };
            let ttl_ms = u32::try_from(ttl.as_millis())
                .map_err(|_| human_error("ttl exceeds maximum supported duration"))?;
            let mut request = SceneSayRequest::new(actor, final_text, ttl_ms);
            request.style = parsed_style;
            request.voice = voice;
            request.rate_wpm = rate_wpm;
            request.interrupt = interrupt;
            request.expected_scenario_revision = expect_scenario_revision;
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_say_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_say_result(&result, json)
        }
        SceneCommand::Clear {
            actor,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let deadline = deadline(timeout)?;
            let mut request = SceneClearRequest::new(actor);
            request.expected_scenario_revision = expect_scenario_revision;
            let result = client
                .scene_clear_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_clear_result(&result, json)
        }
        SceneCommand::Camera {
            mode,
            targets,
            zoom,
            padding,
            offset,
            ease,
            ttl,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_mode = parse_camera_mode(&mode).map_err(human_error)?;
            let parsed_targets: Vec<DirectorTarget> = targets
                .iter()
                .map(|raw| DirectorTarget::parse(raw))
                .collect::<Result<_, _>>()
                .map_err(human_error)?;
            let (target, fit_targets) = match parsed_mode {
                StageCameraMode::Fit => (None, parsed_targets),
                StageCameraMode::Wide | StageCameraMode::Focus | StageCameraMode::Follow => {
                    if parsed_targets.len() > 1 {
                        return Err(human_error(format!(
                            "camera mode {:?} accepts at most one target (use `fit` for multiple targets)",
                            parsed_mode.as_str()
                        )));
                    }
                    (parsed_targets.into_iter().next(), Vec::new())
                }
            };
            let ttl_ms = ttl
                .map(|d| {
                    u32::try_from(d.as_millis())
                        .map_err(|_| human_error("camera ttl exceeds maximum supported duration"))
                })
                .transpose()?;
            let request = SceneCameraRequest {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                mode: Some(parsed_mode),
                target,
                targets: fit_targets,
                zoom,
                padding,
                offset,
                ease_seconds: ease,
                ttl_ms,
                expected_scenario_revision: expect_scenario_revision,
                timeout_ms: None,
            };
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_camera_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_camera_result(&result, json)
        }
        SceneCommand::Cue {
            json_input,
            file,
            camera_ttl,
            interrupt_speech,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let raw = if let Some(inline) = json_input {
                inline
            } else if let Some(path) = file {
                if path.as_os_str() == "-" {
                    let mut buf = String::new();
                    std::io::stdin()
                        .read_to_string(&mut buf)
                        .map_err(|e| human_error(format!("failed reading stdin: {e}")))?;
                    buf
                } else {
                    fs::read_to_string(&path).map_err(|e| {
                        human_error(format!("failed reading cue file {}: {e}", path.display()))
                    })?
                }
            } else {
                unreachable!("clap ArgGroup requires --json-input or --file");
            };
            let mut request = SceneCueRequest::from_json(&raw).map_err(human_error)?;
            if let Some(ttl) = camera_ttl {
                request.camera_ttl_ms =
                    Some(u32::try_from(ttl.as_millis()).map_err(|_| {
                        human_error("camera ttl exceeds maximum supported duration")
                    })?);
            }
            if interrupt_speech {
                request.interrupt_speech = true;
            }
            if expect_scenario_revision.is_some() {
                request.expected_scenario_revision = expect_scenario_revision;
            }
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_cue_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_cue_result(&result, json)
        }
        SceneCommand::Sfx {
            sound,
            volume,
            pitch,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let parsed_sound = StageSfxKind::parse(&sound).ok_or_else(|| {
                let valid: Vec<&str> = StageSfxKind::ALL.iter().map(|k| k.as_str()).collect();
                human_error(format!(
                    "unknown SFX {sound:?}; expected one of: {}",
                    valid.join(", ")
                ))
            })?;
            let mut request = SceneSfxRequest::new(parsed_sound);
            request.volume = volume;
            request.pitch = pitch;
            request.expected_scenario_revision = expect_scenario_revision;
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_sfx_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_sfx_result(&result, json)
        }
        SceneCommand::Caption {
            text,
            duration,
            speak,
            voice,
            rate_wpm,
            interrupt,
            clear,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let final_text = if clear {
                String::new()
            } else {
                text.unwrap_or_default()
            };
            let duration_ms = match duration {
                Some(d) => Some(
                    u32::try_from(d.as_millis())
                        .map_err(|_| human_error("duration exceeds maximum supported range"))?,
                ),
                None => None,
            };
            let request = SceneCaptionRequest {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                text: final_text,
                duration_ms,
                speak,
                voice,
                rate_wpm,
                pad_ms: None,
                hide_bar: false,
                interrupt,
                expected_scenario_revision: expect_scenario_revision,
                timeout_ms: None,
            };
            request.validate().map_err(human_error)?;
            let deadline = deadline(timeout)?;
            let result = client
                .scene_caption_before(&request, deadline)
                .map_err(|e| control_error(e, json))?;
            print_caption_result(&result, json)
        }
        SceneCommand::Wait {
            any_json,
            any_file,
            scenario,
            actor,
            actor_absent,
            posture,
            controller,
            human_takeover,
            brain,
            event,
            event_idle,
            speech_idle,
            planet_owner,
            match_over,
            lease_id,
            lease_status,
            lease_terminal,
            tick_after,
            ticks,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            if any_json.is_some() || any_file.is_some() {
                let raw = if let Some(inline) = any_json {
                    inline
                } else if let Some(path) = any_file {
                    if path.as_os_str() == "-" {
                        let mut buf = String::new();
                        std::io::stdin()
                            .read_to_string(&mut buf)
                            .map_err(|e| human_error(format!("failed reading stdin: {e}")))?;
                        buf
                    } else {
                        fs::read_to_string(&path).map_err(|e| {
                            human_error(format!("failed reading wait file {}: {e}", path.display()))
                        })?
                    }
                } else {
                    unreachable!();
                };
                let mut wait_req = SceneWaitAnyRequest::from_json(&raw).map_err(human_error)?;
                if expect_scenario_revision.is_some() {
                    wait_req.expect_scenario_revision = expect_scenario_revision;
                }
                wait_req.validate().map_err(human_error)?;
                let caller_timeout = resolve_wait_any_timeout(timeout, wait_req.timeout_ms);
                let result = client
                    .wait_for_any_scene_state(&wait_req, caller_timeout)
                    .map_err(|e| control_error(e, json))?;
                return print_wait_any_result(&result, json);
            }
            let predicate = SceneStatePredicate {
                name: None,
                scenario_revision: expect_scenario_revision,
                scenario,
                actor,
                actor_absent,
                posture,
                controller: controller.map(SceneActorController::from),
                human_takeover,
                brain,
                event_kind: event,
                event_idle,
                speech_idle,
                planet_owner,
                match_over,
                lease_id,
                lease_status,
                lease_terminal,
                tick_after,
                tick_delta: ticks,
            };
            predicate.validate().map_err(human_error)?;
            let state = client
                .wait_for_scene_state(&predicate, timeout.unwrap_or(DEFAULT_SCENE_WAIT_TIMEOUT))
                .map_err(|e| control_error(e, json))?;
            print_state(&state, json)
        }
        SceneCommand::Play { script, json } => run_live_play(client, &script, json),
    }
}

#[derive(Debug, Serialize)]
struct LivePlaySummary {
    ok: bool,
    title: String,
    scenario: String,
    scenario_revision: u64,
    beats_completed: usize,
    total_beats: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    offline_only_notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn readable_caption_hold(text: &str) -> Duration {
    let words = text.split_whitespace().count().max(1) as f32;
    Duration::from_secs_f32((words / 3.0).max(1.5))
}

fn run_live_play(client: &ControlClient, path: &PathBuf, json: bool) -> Result<(), CliError> {
    let raw = fs::read_to_string(path)
        .map_err(|error| human_error(format!("failed to read {}: {error}", path.display())))?;
    let script = StagePlayScript::from_json(&raw)
        .map_err(|error| human_error(format!("invalid stage play {}: {error}", path.display())))?;

    let overall_deadline = deadline(Duration::from_secs_f32(script.max_duration_seconds))?;
    let initial_state = client
        .scene_state_before(capped_deadline(Duration::from_secs(3), overall_deadline)?)
        .map_err(|e| control_error(e, json))?;
    if initial_state.scenario != script.scenario {
        return Err(human_error(format!(
            "live host is running {:?}, but play {:?} targets {:?}; launch {:?} first or render offline with `engine-client --film`",
            initial_state.scenario, script.title, script.scenario, script.scenario
        )));
    }
    let revision = initial_state.scenario_revision;
    let offline_notes: Vec<String> = script
        .offline_only_features()
        .into_iter()
        .map(|feat| format!("ignored in live rehearsal (offline-only): {feat}"))
        .collect();
    if !json && !offline_notes.is_empty() {
        eprintln!(
            "Note: live IPC rehearsal skips offline-only features ({}); use `engine-client --film` for full narrated MP4 rendering.",
            script.offline_only_features().join(", ")
        );
    }

    for binding in &script.initial_brains {
        let mut req = SceneBrainRequest::new(binding.actor.clone(), binding.brain.clone());
        req.expected_scenario_revision = Some(revision);
        client
            .scene_brain_before(
                &req,
                capped_deadline(Duration::from_secs(3), overall_deadline)?,
            )
            .map_err(|e| control_error(e, json))?;
    }

    let mut leases: BTreeMap<String, StageLeaseBinding> = BTreeMap::new();
    let mut beats_completed = 0usize;

    for (beat_index, beat) in script.beats.iter().enumerate() {
        let outcome = execute_live_beat(
            client,
            revision,
            beat,
            &script.narration,
            &mut leases,
            overall_deadline,
            json,
        );
        if let Err(err) = outcome {
            if json {
                let detail = match &err {
                    CliError::Human(msg) => msg.clone(),
                    CliError::Json(failure) => failure.message.clone(),
                };
                let summary = LivePlaySummary {
                    ok: false,
                    title: script.title,
                    scenario: script.scenario,
                    scenario_revision: revision,
                    beats_completed,
                    total_beats: script.beats.len(),
                    offline_only_notes: offline_notes,
                    error: Some(format!(
                        "beat {beat_index} ({}): {detail}",
                        beat.kind_name()
                    )),
                };
                if let Ok(encoded) = serde_json::to_string_pretty(&summary) {
                    println!("{encoded}");
                }
            }
            return Err(err);
        }
        beats_completed += 1;
    }

    if json {
        let summary = LivePlaySummary {
            ok: true,
            title: script.title,
            scenario: script.scenario,
            scenario_revision: revision,
            beats_completed,
            total_beats: script.beats.len(),
            offline_only_notes: offline_notes,
            error: None,
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(human_error)?
        );
    } else {
        println!(
            "Rehearsed {:?} on {} (rev {}, {}/{} beats)",
            script.title,
            script.scenario,
            revision,
            beats_completed,
            script.beats.len()
        );
    }
    Ok(())
}

fn capped_deadline(step_timeout: Duration, overall_deadline: Instant) -> Result<Instant, CliError> {
    let now = Instant::now();
    if now >= overall_deadline {
        return Err(human_error(
            "live play exceeded script max_duration_seconds",
        ));
    }
    let step_end = now.checked_add(step_timeout).unwrap_or(overall_deadline);
    Ok(step_end.min(overall_deadline))
}

fn narration_pad_ms(narration: &StageNarrationConfig) -> u32 {
    ((narration.pad_seconds * 1000.0).round() as u32).min(spacewars_control::LIVE_SPEECH_MAX_PAD_MS)
}

/// Normalizes a `StageBeat::Parallel` sub-beat slice for atomic live `scene cue`
/// execution: strips `voice`/`rate_wpm` when narration is disabled (B3), applies
/// `narration.rate_wpm` as default onto voiced `Say` beats when narration is
/// enabled (N6), and rejects non-atomic sub-beats before any IPC runs.
fn normalize_parallel_beats_for_live_cue(
    beats: &[StageBeat],
    narration: &StageNarrationConfig,
) -> Result<Vec<StageBeat>, String> {
    if beats.is_empty() {
        return Err("parallel beat must contain at least one sub-beat".into());
    }
    let mut normalized = Vec::with_capacity(beats.len());
    for beat in beats {
        match beat {
            StageBeat::Trigger { .. }
            | StageBeat::Brain { .. }
            | StageBeat::Direct { .. }
            | StageBeat::Clear { .. }
            | StageBeat::Camera { .. } => normalized.push(beat.clone()),
            StageBeat::Sfx { wait, .. } => {
                if *wait {
                    return Err("parallel sfx beat cannot set wait=true in atomic live cue".into());
                }
                normalized.push(beat.clone());
            }
            StageBeat::Say {
                actor,
                text,
                ttl_ms,
                style,
                voice,
                rate_wpm,
                wait,
                hold_seconds,
            } => {
                if *wait || hold_seconds.is_some() {
                    return Err(
                        "parallel say beat cannot set wait or hold_seconds in atomic live cue"
                            .into(),
                    );
                }
                let (live_voice, live_rate) = if narration.enabled {
                    match voice {
                        Some(v) => (
                            Some(v.clone()),
                            Some(rate_wpm.unwrap_or(narration.rate_wpm)),
                        ),
                        None => (None, None),
                    }
                } else {
                    (None, None)
                };
                normalized.push(StageBeat::Say {
                    actor: actor.clone(),
                    text: text.clone(),
                    ttl_ms: *ttl_ms,
                    style: *style,
                    voice: live_voice,
                    rate_wpm: live_rate,
                    wait: false,
                    hold_seconds: None,
                });
            }
            other => {
                return Err(format!(
                    "parallel sub-beat `{}` cannot be executed atomically in live rehearsal",
                    other.kind_name()
                ));
            }
        }
    }
    Ok(normalized)
}

fn wait_for_speech_idle(
    client: &ControlClient,
    revision: u64,
    overall_deadline: Instant,
    json: bool,
) -> Result<(), CliError> {
    let remaining = overall_deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(max_duration_error(json));
    }
    let predicate = SceneStatePredicate {
        scenario_revision: Some(revision),
        speech_idle: true,
        ..SceneStatePredicate::default()
    };
    client
        .wait_for_scene_state(&predicate, remaining)
        .map_err(|e| control_error(e, json))?;
    Ok(())
}

fn execute_live_beat(
    client: &ControlClient,
    revision: u64,
    beat: &StageBeat,
    narration: &StageNarrationConfig,
    leases: &mut BTreeMap<String, StageLeaseBinding>,
    overall_deadline: Instant,
    json: bool,
) -> Result<(), CliError> {
    if Instant::now() >= overall_deadline {
        return Err(max_duration_error(json));
    }
    match beat {
        StageBeat::Parallel { beats } => {
            // B3: Always normalize & validate into ONE atomic `scene cue` rather
            // than silently falling back to non-atomic sequential IPC calls.
            let normalized =
                normalize_parallel_beats_for_live_cue(beats, narration).map_err(human_error)?;
            let req = spacewars_control::SceneCueRequest {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                beat: None,
                beats: normalized,
                camera_ttl_ms: None,
                speech_pad_ms: narration.enabled.then(|| narration_pad_ms(narration)),
                interrupt_speech: false,
                expected_scenario_revision: Some(revision),
                timeout_ms: None,
            };
            req.validate()
                .map_err(|e| human_error(format!("invalid parallel live cue: {e}")))?;
            let result = client
                .scene_cue_before(
                    &req,
                    capped_deadline(Duration::from_secs(5), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            leases.extend(result.leases);
            Ok(())
        }
        StageBeat::Trigger {
            event,
            crow_count,
            flat_stage,
            entry_side,
        } => {
            let step_deadline = capped_deadline(Duration::from_secs(5), overall_deadline)?;
            let clock = client
                .clock_state_before(step_deadline)
                .map_err(|e| control_error(e, json))?;
            if clock.scenario_revision != revision {
                return Err(stale_revision_error(
                    revision,
                    clock.scenario_revision,
                    json,
                ));
            }
            let mut req = ClockTriggerRequest::new(&clock, *event);
            req.crow_count = *crow_count;
            req.flat_stage = *flat_stage;
            req.entry_side = *entry_side;
            client
                .clock_trigger_before(&req, step_deadline)
                .map_err(|e| control_error(e, json))?;
            // Wait for admission confirmation rather than treating queue ack as execution.
            let remaining = step_deadline.saturating_duration_since(Instant::now());
            client
                .wait_for_clock_state(&req.started_predicate(), remaining)
                .map_err(|e| control_error(e, json))?;
            Ok(())
        }
        StageBeat::Direct {
            actor,
            goal,
            save_lease_as,
        } => {
            let mut req = SceneDirectRequest::new(actor.clone(), goal.clone());
            req.expected_scenario_revision = Some(revision);
            let result = client
                .scene_direct_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            if let Some(alias) = save_lease_as {
                leases.insert(
                    alias.clone(),
                    StageLeaseBinding {
                        actor: result.actor,
                        lease_id: result.lease.lease_id,
                    },
                );
            }
            Ok(())
        }
        StageBeat::Say {
            actor,
            text,
            ttl_ms,
            style,
            voice,
            rate_wpm,
            wait,
            hold_seconds,
        } => {
            let mut req = SceneSayRequest::new(actor.clone(), text.clone(), *ttl_ms);
            req.style = *style;
            if narration.enabled && voice.is_some() {
                req.voice = voice.clone();
                // N6: apply script narration rate_wpm as actor default when omitted.
                req.rate_wpm = Some(rate_wpm.unwrap_or(narration.rate_wpm));
                // N4: enforce explicit hold_seconds & narration.pad_seconds on the host
                // from actual playback start rather than pre-synthesis submission time.
                req.hold_ms = hold_seconds.map(|s| {
                    ((s * 1000.0).round() as u32).clamp(
                        spacewars_control::LIVE_SPEECH_MIN_HOLD_MS,
                        spacewars_control::LIVE_SPEECH_MAX_HOLD_MS,
                    )
                });
                req.pad_ms = Some(narration_pad_ms(narration));
            }
            req.expected_scenario_revision = Some(revision);
            let result = client
                .scene_say_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            if *wait {
                if result.voiced {
                    wait_for_speech_idle(client, revision, overall_deadline, json)?;
                } else {
                    let min_dur = hold_seconds
                        .map(Duration::from_secs_f32)
                        .unwrap_or_else(|| Duration::from_millis(u64::from(*ttl_ms)));
                    if !min_dur.is_zero() {
                        sleep_checking_revision(client, revision, min_dur, overall_deadline, json)?;
                    }
                }
            }
            Ok(())
        }
        StageBeat::Clear { actor } => {
            let mut req = SceneClearRequest::new(actor.clone());
            req.expected_scenario_revision = Some(revision);
            client
                .scene_clear_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            Ok(())
        }
        StageBeat::Brain { actor, brain } => {
            let mut req = SceneBrainRequest::new(actor.clone(), brain.clone());
            req.expected_scenario_revision = Some(revision);
            client
                .scene_brain_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            Ok(())
        }
        StageBeat::Camera {
            mode,
            target,
            targets,
            zoom,
            padding,
            offset,
            ease_seconds,
        } => {
            let resolved = spacewars_control::StageCameraMode::resolve(
                *mode,
                target.is_some(),
                !targets.is_empty(),
                zoom.is_some(),
                offset.is_some(),
            );
            let req = SceneCameraRequest {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                mode: *mode,
                target: target.clone(),
                targets: targets.clone(),
                zoom: *zoom,
                padding: *padding,
                offset: *offset,
                ease_seconds: *ease_seconds,
                ttl_ms: None,
                expected_scenario_revision: Some(revision),
                timeout_ms: None,
            };
            client
                .scene_camera_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            if !json {
                let target_str = if !targets.is_empty() {
                    let joined: Vec<String> = targets.iter().map(|t| t.format_compact()).collect();
                    format!(" [{}]", joined.join(","))
                } else {
                    target
                        .as_ref()
                        .map(|t| format!(" {}", t.format_compact()))
                        .unwrap_or_default()
                };
                let zoom_str = zoom.map(|z| format!(" zoom={z:.2}x")).unwrap_or_default();
                let pad_str = padding.map(|p| format!(" pad={p:.1}m")).unwrap_or_default();
                eprintln!(
                    "[camera] {}{target_str}{zoom_str}{pad_str} (ease {ease_seconds:.2}s)",
                    resolved.as_str()
                );
            }
            Ok(())
        }
        StageBeat::Sfx {
            sound,
            volume,
            pitch,
            wait,
        } => {
            let mut req = SceneSfxRequest::new(*sound);
            req.volume = *volume;
            req.pitch = *pitch;
            req.expected_scenario_revision = Some(revision);
            client
                .scene_sfx_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            if !json {
                eprintln!(
                    "[sfx] {} (vol={volume:.2}, pitch={pitch:.2})",
                    sound.as_str()
                );
            }
            if *wait {
                sleep_checking_revision(
                    client,
                    revision,
                    Duration::from_secs_f32(sound.duration_seconds()),
                    overall_deadline,
                    json,
                )?;
            }
            Ok(())
        }
        StageBeat::Caption {
            text,
            voice,
            rate_wpm,
            wait,
            hold_seconds,
        } => {
            let explicit_hold_ms = hold_seconds.map(|s| {
                ((s * 1000.0).round() as u32)
                    .clamp(LIVE_CAPTION_MIN_DURATION_MS, LIVE_CAPTION_MAX_DURATION_MS)
            });
            if narration.enabled {
                // N4 & N6: host enforces explicit hold_seconds, pad_seconds, and
                // subtitle_bar visibility from actual speech playback start.
                let req = SceneCaptionRequest {
                    schema_version: SCENE_STATE_SCHEMA_VERSION,
                    text: text.clone(),
                    duration_ms: explicit_hold_ms,
                    speak: true,
                    voice: voice.clone().or_else(|| Some(narration.voice.clone())),
                    rate_wpm: Some(rate_wpm.unwrap_or(narration.rate_wpm)),
                    pad_ms: Some(narration_pad_ms(narration)),
                    hide_bar: !narration.subtitle_bar,
                    interrupt: false,
                    expected_scenario_revision: Some(revision),
                    timeout_ms: None,
                };
                client
                    .scene_caption_before(
                        &req,
                        capped_deadline(Duration::from_secs(3), overall_deadline)?,
                    )
                    .map_err(|e| control_error(e, json))?;
                if !json {
                    eprintln!("[narrator] {}", text.trim());
                }
                if *wait {
                    wait_for_speech_idle(client, revision, overall_deadline, json)?;
                }
            } else {
                let display_ms = explicit_hold_ms.unwrap_or_else(|| {
                    u32::try_from(readable_caption_hold(text).as_millis())
                        .unwrap_or(LIVE_CAPTION_DEFAULT_DURATION_MS)
                        .clamp(LIVE_CAPTION_MIN_DURATION_MS, LIVE_CAPTION_MAX_DURATION_MS)
                });
                if narration.subtitle_bar {
                    let mut req = SceneCaptionRequest::new(text.clone(), display_ms);
                    req.expected_scenario_revision = Some(revision);
                    client
                        .scene_caption_before(
                            &req,
                            capped_deadline(Duration::from_secs(3), overall_deadline)?,
                        )
                        .map_err(|e| control_error(e, json))?;
                }
                if !json {
                    eprintln!("[narrator] {}", text.trim());
                }
                if *wait {
                    sleep_checking_revision(
                        client,
                        revision,
                        Duration::from_millis(u64::from(display_ms)),
                        overall_deadline,
                        json,
                    )?;
                }
            }
            Ok(())
        }
        StageBeat::Hold { seconds } => sleep_checking_revision(
            client,
            revision,
            Duration::from_secs_f32(*seconds),
            overall_deadline,
            json,
        ),
        StageBeat::Wait {
            condition,
            timeout_seconds,
            label,
        } => wait_live_condition(
            LivePlayContext {
                client,
                revision,
                overall_deadline,
                json,
            },
            condition,
            leases,
            Duration::from_secs_f32(*timeout_seconds),
            label.as_deref(),
        ),
    }
}

fn sleep_checking_revision(
    client: &ControlClient,
    revision: u64,
    duration: Duration,
    overall_deadline: Instant,
    json: bool,
) -> Result<(), CliError> {
    let target_end = deadline(duration)?;
    let deadline_at = target_end.min(overall_deadline);
    loop {
        let poll_deadline = capped_deadline(Duration::from_secs(3), overall_deadline)?;
        let state = client
            .scene_state_before(poll_deadline)
            .map_err(|e| control_error(e, json))?;
        if state.scenario_revision != revision {
            return Err(stale_revision_error(
                revision,
                state.scenario_revision,
                json,
            ));
        }
        let now = Instant::now();
        if now >= overall_deadline && target_end > overall_deadline {
            return Err(max_duration_error(json));
        }
        let remaining = deadline_at.saturating_duration_since(now);
        if remaining.is_zero() {
            if target_end > overall_deadline {
                return Err(max_duration_error(json));
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50).min(remaining));
    }
}

#[derive(Clone, Copy)]
struct LivePlayContext<'a> {
    client: &'a ControlClient,
    revision: u64,
    overall_deadline: Instant,
    json: bool,
}

fn wait_live_condition(
    ctx: LivePlayContext<'_>,
    condition: &StageWaitCondition,
    leases: &BTreeMap<String, StageLeaseBinding>,
    timeout: Duration,
    label: Option<&str>,
) -> Result<(), CliError> {
    let deadline_at = capped_deadline(timeout, ctx.overall_deadline)?;
    let mut last: Option<SceneState> = None;
    loop {
        let state = match ctx.client.scene_state_before(deadline_at) {
            Ok(state) => state,
            Err(spacewars_control::ControlClientError::DeadlineElapsed) => break,
            Err(spacewars_control::ControlClientError::Io(ref err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                break;
            }
            Err(error) => return Err(control_error(error, ctx.json)),
        };
        if state.scenario_revision != ctx.revision {
            return Err(stale_revision_error(
                ctx.revision,
                state.scenario_revision,
                ctx.json,
            ));
        }
        if condition.matches(&state, leases) {
            return Ok(());
        }
        last = Some(state);
        let remaining = deadline_at.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(Duration::from_millis(25).min(remaining));
    }
    if Instant::now() >= ctx.overall_deadline {
        return Err(max_duration_error(ctx.json));
    }
    let prefix = label.map_or_else(String::new, |l| format!("{l}: "));
    let detail = match last {
        Some(state) => format!(
            "{prefix}timed out waiting for ({}); last rev={} tick={}; {}",
            condition.description(),
            state.scenario_revision,
            state.tick,
            condition.timeout_diagnostics(&state, leases)
        ),
        None => format!(
            "{prefix}timed out waiting for ({})",
            condition.description()
        ),
    };
    Err(control_error(
        spacewars_control::ControlClientError::Failure(Box::new(ControlFailure::new(
            ControlFailureCode::Timeout,
            detail,
            None,
        ))),
        ctx.json,
    ))
}

fn max_duration_error(json: bool) -> CliError {
    control_error(
        spacewars_control::ControlClientError::Failure(Box::new(ControlFailure::new(
            ControlFailureCode::Timeout,
            "Live play exceeded script max_duration_seconds",
            None,
        ))),
        json,
    )
}

fn stale_revision_error(expected: u64, found: u64, json: bool) -> CliError {
    control_error(
        spacewars_control::ControlClientError::Failure(Box::new(ControlFailure::new(
            ControlFailureCode::StaleRevision,
            format!("Scenario instance changed from {expected} to {found} during live play"),
            None,
        ))),
        json,
    )
}

fn print_state(state: &SceneState, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", state.to_json().map_err(human_error)?);
        return Ok(());
    }
    print!("{}", format_state_human(state));
    Ok(())
}

fn print_wait_any_result(result: &SceneWaitResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    let label = match &result.matched_name {
        Some(name) => format!("[{}:{name}]", result.matched_index),
        None => format!("[{}]", result.matched_index),
    };
    println!(
        "Matched {label} ({}) in {}ms",
        result.matched_description, result.elapsed_ms
    );
    print!("{}", format_state_human(&result.state));
    Ok(())
}

fn print_brain_result(result: &SceneBrainResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    println!(
        "Swapped {}: controller={} brain={}{}",
        result.actor,
        result.controller,
        result.brain.as_deref().unwrap_or("none"),
        result
            .note
            .as_deref()
            .map_or_else(String::new, |note| format!(" ({note})"))
    );
    Ok(())
}

fn print_direct_result(result: &SceneDirectResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    println!(
        "Directed {}: #{} {}({}) status={} remaining={}ms{}",
        result.actor,
        result.lease.lease_id,
        result.lease.directive,
        result.lease.target,
        result.lease.status,
        result.lease.remaining_ms,
        result
            .note
            .as_deref()
            .map_or_else(String::new, |note| format!(" ({note})"))
    );
    Ok(())
}

fn print_clear_result(result: &SceneClearResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    if result.cleared.is_empty() {
        println!("Cleared 0 active leases");
    } else {
        println!("Cleared leases: {}", result.cleared.join(", "));
    }
    Ok(())
}

fn print_say_result(result: &SceneSayResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    match &result.text {
        Some(text) if result.voiced => println!(
            "Queued voiced speech on {} [{} {}ms min]: {:?}",
            result.actor, result.style, result.ttl_ms, text
        ),
        Some(text) => println!(
            "Speech on {} [{} {}ms]: {:?}",
            result.actor, result.style, result.ttl_ms, text
        ),
        None => println!("Cleared speech bubble on {}", result.actor),
    }
    Ok(())
}

fn print_camera_result(result: &SceneCameraResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    match &result.camera {
        Some(cam) => {
            let ttl_str = cam
                .remaining_ms
                .map(|ms| format!(", ttl={ms}ms"))
                .unwrap_or_default();
            println!(
                "Camera: {} zoom={:.2}x center=({:.1},{:.1}) easing={}{ttl_str}",
                cam.mode.as_str(),
                cam.zoom,
                cam.center[0],
                cam.center[1],
                cam.easing
            );
        }
        None => println!("Camera: wide (native framing)"),
    }
    Ok(())
}

fn print_cue_result(result: &SceneCueResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    let lease_part = if result.leases.is_empty() {
        String::new()
    } else {
        let joined: Vec<String> = result
            .leases
            .iter()
            .map(|(alias, b)| format!("{alias}=#{}", b.lease_id))
            .collect();
        format!(" leases=[{}]", joined.join(", "))
    };
    let cam_part = result
        .camera
        .as_ref()
        .map(|cam| format!(" camera={}({:.2}x)", cam.mode.as_str(), cam.zoom))
        .unwrap_or_default();
    println!(
        "Applied {} live cue beat(s) at tick {}{lease_part}{cam_part}",
        result.applied_beats, result.state.tick
    );
    Ok(())
}

fn print_sfx_result(result: &SceneSfxResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    let out_str = if result.output_available {
        "live audio"
    } else {
        "virtual-clock (no speakers)"
    };
    println!(
        "Played SFX {} ({}ms, vol={:.2}, pitch={:.2}, {out_str})",
        result.sound.as_str(),
        result.duration_ms,
        result.volume,
        result.pitch
    );
    Ok(())
}

fn print_caption_result(result: &SceneCaptionResult, json: bool) -> Result<(), CliError> {
    if json {
        println!("{}", result.to_json().map_err(human_error)?);
        return Ok(());
    }
    match &result.text {
        Some(text) if result.spoken => {
            println!(
                "Queued spoken caption ({}ms min): {text:?}",
                result.duration_ms
            );
        }
        Some(text) => {
            println!("Displayed caption ({}ms): {text:?}", result.duration_ms);
        }
        None => println!("Cleared live caption bar"),
    }
    Ok(())
}

fn format_state_human(state: &SceneState) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Scenario: {} (rev {}, tick {}, paused={}, game_over={})",
        state.scenario, state.scenario_revision, state.tick, state.paused, state.game_over
    );
    if let Some(cam) = &state.camera {
        let ttl = cam
            .remaining_ms
            .map(|ms| format!(" ttl={ms}ms"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "Camera: {} zoom={:.2}x center=({:.1},{:.1}) easing={}{ttl}",
            cam.mode.as_str(),
            cam.zoom,
            cam.center[0],
            cam.center[1],
            cam.easing
        );
    }
    if let Some(audio) = &state.audio {
        let speaker = audio
            .active_speaker
            .as_deref()
            .map(|s| {
                let rem = audio
                    .active_speech_remaining_ms
                    .map(|ms| format!("({ms}ms)"))
                    .unwrap_or_default();
                format!(" speaker={s}{rem}")
            })
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "Audio: out={} tts={} queued_speech={} active_sfx={}{speaker}",
            audio.output_available, audio.tts_backend, audio.queued_speech, audio.active_sfx
        );
        if let Some(caption) = &audio.caption {
            let rem = audio
                .caption_remaining_ms
                .map(|ms| format!(" ({ms}ms)"))
                .unwrap_or_default();
            let _ = writeln!(out, "Caption: {caption:?}{rem}");
        }
    }
    if let Some(clock) = &state.clock {
        let _ = writeln!(
            out,
            "Clock: time={} theme={} lifecycle={} event={} phase={}",
            clock.time_label.as_deref().unwrap_or("--:--"),
            clock.theme,
            clock.lifecycle,
            clock.event_kind.as_deref().unwrap_or("none"),
            clock.phase.as_deref().unwrap_or("none"),
        );
        let _ = writeln!(
            out,
            "Brains: duck={} crow={} tank={}",
            clock.configured_brains.duck,
            clock.configured_brains.crow,
            clock.configured_brains.tank,
        );
        if clock.floor_y.is_some() || clock.duck_exit_side.is_some() {
            let mut stage_parts = Vec::new();
            if let Some(floor_y) = clock.floor_y {
                stage_parts.push(format!("floor_y={floor_y:.1}"));
            }
            if let Some(exit_side) = &clock.duck_exit_side {
                stage_parts.push(format!("duck_exit={exit_side}"));
            }
            if let Some(perches) = &clock.digit_perches {
                let summary: Vec<String> = perches
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| p.map(|p| format!("d{i}=({:.1},{:.1})", p[0], p[1])))
                    .collect();
                if !summary.is_empty() {
                    stage_parts.push(format!("perches=[{}]", summary.join(" ")));
                }
            }
            let _ = writeln!(out, "Stage: {}", stage_parts.join(" "));
        }
    }
    if let Some(sw) = &state.spacewars {
        let score_parts: Vec<String> = sw
            .scores
            .iter()
            .map(|s| {
                format!(
                    "P{}(side {}, planets={}, {})",
                    s.seat + 1,
                    s.side + 1,
                    s.owned_planets,
                    if s.alive { "alive" } else { "dead" }
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "Spacewars: planets={} scores=[{}] match_over={}{}",
            sw.planets.len(),
            score_parts.join(", "),
            sw.match_over,
            sw.winner
                .as_deref()
                .map_or_else(String::new, |w| format!(" winner={w:?}"))
        );
    }
    if state.actors.is_empty() {
        let _ = writeln!(out, "Actors: none");
    } else {
        let _ = writeln!(out, "Actors ({}):", state.actors.len());
        for actor in &state.actors {
            let mut details = format!(
                "  {} [{}] pos=({:.1}, {:.1}) vel=({:.1}, {:.1}) posture={} ctrl={}",
                actor.id,
                actor.kind,
                actor.pos[0],
                actor.pos[1],
                actor.vel[0],
                actor.vel[1],
                actor.posture,
                actor.controller,
            );
            if let Some(brain) = &actor.brain {
                let _ = write!(details, " brain={brain}");
            }
            if let Some(facing) = &actor.facing {
                let _ = write!(details, " facing={facing}");
            }
            if let Some(saying) = &actor.saying {
                let _ = write!(details, " saying={saying:?}");
            }
            if let Some(health) = actor.health {
                let _ = write!(details, " hp={:.0}%", health * 100.0);
            }
            if let Some(energy) = actor.energy {
                let _ = write!(details, " energy={:.0}%", energy * 100.0);
            }
            if let Some(goal) = &actor.current_goal {
                let _ = write!(details, " goal={}", goal.kind);
                if let Some(pos) = goal.pos {
                    let _ = write!(details, "@({:.1},{:.1})", pos[0], pos[1]);
                }
            }
            if let Some(lease) = &actor.lease {
                let _ = write!(
                    details,
                    " lease=#{}:{}({})[{} {}ms]",
                    lease.lease_id, lease.directive, lease.target, lease.status, lease.remaining_ms
                );
            }
            let _ = writeln!(out, "{details}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Args, Command};
    use clap::Parser;
    use spacewars_control::{
        SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorKind, SceneClockBrainConfig,
        SceneClockSummary,
    };

    #[test]
    fn parses_scene_state_brain_and_wait_cli_arguments() {
        let args = Args::try_parse_from(["spacewars-cli", "scene", "state", "--json"]).unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::State { json: true }
            }
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "brain",
            "clock.duck",
            "duck-champion",
            "--expect-scenario-revision",
            "7",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Brain {
                    ref actor,
                    ref brain,
                    expect_scenario_revision: Some(7),
                    json: true,
                    ..
                }
            } if actor == "clock.duck" && brain == "duck-champion"
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "wait",
            "--actor",
            "spacewars.ship:0",
            "--posture",
            "landed",
            "--controller",
            "c3",
            "--planet-owner",
            "1:neutral",
            "--match-over",
            "--lease-id",
            "4",
            "--lease-status",
            "arrived",
            "--timeout",
            "5s",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Wait {
                    ref actor,
                    ref posture,
                    controller: Some(ControllerArg::C3),
                    planet_owner: Some((1, None)),
                    match_over: Some(true),
                    lease_id: Some(4),
                    ref lease_status,
                    ..
                }
            } if actor.as_deref() == Some("spacewars.ship:0")
                && posture.as_deref() == Some("landed")
                && lease_status.as_deref() == Some("arrived")
        ));

        // `scene wait` requires at least one condition.
        assert!(Args::try_parse_from(["spacewars-cli", "scene", "wait"]).is_err());

        // `scene direct` with explicit target and flags.
        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "direct",
            "spacewars.ship:0",
            "land_on",
            "nearest_unowned",
            "--ttl",
            "8s",
            "--weapons-hold",
            "--arrival-radius",
            "6.5",
            "--expect-scenario-revision",
            "3",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Direct {
                    ref actor,
                    ref directive,
                    ref target,
                    weapons_free: false,
                    weapons_hold: true,
                    arrival_radius: Some(6.5),
                    expect_scenario_revision: Some(3),
                    json: true,
                    ..
                }
            } if actor == "spacewars.ship:0"
                && directive == "land_on"
                && target.as_deref() == Some("nearest_unowned")
        ));

        // `--weapons-free` and `--weapons-hold` are mutually exclusive.
        assert!(
            Args::try_parse_from([
                "spacewars-cli",
                "scene",
                "direct",
                "clock.tank:0",
                "engage",
                "actor(clock.tank:1)",
                "--weapons-free",
                "--weapons-hold",
            ])
            .is_err()
        );

        // `scene clear` with and without actor.
        let args = Args::try_parse_from(["spacewars-cli", "scene", "clear"]).unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Clear { actor: None, .. }
            }
        ));
        let args =
            Args::try_parse_from(["spacewars-cli", "scene", "clear", "clock.crow", "--json"])
                .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Clear {
                    ref actor,
                    json: true,
                    ..
                }
            } if actor.as_deref() == Some("clock.crow")
        ));
        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "say",
            "clock.duck",
            "Hey crow!",
            "--ttl",
            "3s",
            "--style",
            "shout",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Say {
                    ref actor,
                    ref text,
                    ref style,
                    clear: false,
                    json: true,
                    ..
                }
            } if actor == "clock.duck" && text.as_deref() == Some("Hey crow!") && style == "shout"
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "direct",
            "clock.lamp:left",
            "follow",
            "actor(clock.duck)",
            "--narrow",
            "0.9",
            "--brightness",
            "1.1",
            "--face",
            "actor(clock.crow:0)",
            "--emote",
            "hop",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Direct {
                    ref actor,
                    narrow: Some(0.9),
                    brightness: Some(1.1),
                    ref face,
                    ref emote,
                    ..
                }
            } if actor == "clock.lamp:left"
                && face.as_deref() == Some("actor(clock.crow:0)")
                && emote.as_deref() == Some("hop")
        ));

        let args = Args::try_parse_from([
            "spacewars-cli",
            "scene",
            "play",
            "/tmp/midnight.json",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            args.command,
            Command::Scene {
                command: SceneCommand::Play { ref script, json: true }
            } if script == std::path::Path::new("/tmp/midnight.json")
        ));
    }

    #[test]
    fn formats_human_scene_summary_cleanly() {
        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 3,
            tick: 240,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: Some(SceneClockSummary {
                time_label: Some("12:34:56".into()),
                theme: "normal".into(),
                lifecycle: "active".into(),
                event_kind: Some("duck".into()),
                phase: Some("running".into()),
                arena_bounds: [-70.0, -40.0, 70.0, 40.0],
                floor_y: Some(-40.0),
                duck_exit_side: Some("right".into()),
                digit_perches: Some(vec![Some([-48.0, 17.6]), None, None, None]),
                digits: Vec::new(),
                active_visitors: vec!["duck".into()],
                configured_brains: SceneClockBrainConfig {
                    duck: "duck-champion".into(),
                    crow: "mix".into(),
                    tank: "scripted".into(),
                },
            }),
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: [1.5, -35.0],
                vel: [3.2, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: Some(0.85),
                controller: SceneActorController::C3,
                brain: Some("duck-champion".into()),
                facing: Some("right".into()),
                saying: Some("Quack!".into()),
                detail: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
        };
        let rendered = format_state_human(&state);
        assert!(rendered.contains("Scenario: clock (rev 3, tick 240"));
        assert!(rendered.contains("Stage: floor_y=-40.0 duck_exit=right"));
        assert!(rendered.contains("clock.duck [duck]"));
        assert!(rendered.contains("brain=duck-champion"));
        assert!(rendered.contains("facing=right"));
        assert!(rendered.contains("saying=\"Quack!\""));
        assert!(rendered.contains("energy=85%"));

        let mut with_cam = state;
        with_cam.camera = Some(spacewars_control::StageSessionCameraSummary {
            mode: StageCameraMode::Fit,
            zoom: 1.75,
            center: [4.5, -6.0],
            easing: false,
            target_found: Some(true),
            remaining_ms: Some(12_000),
        });
        let rendered_cam = format_state_human(&with_cam);
        assert!(
            rendered_cam
                .contains("Camera: fit zoom=1.75x center=(4.5,-6.0) easing=false ttl=12000ms"),
            "unexpected camera line: {rendered_cam}"
        );
    }

    #[test]
    fn parses_scene_camera_and_cue_cli_arguments() {
        use clap::Parser;
        #[derive(Parser)]
        struct Wrapper {
            #[command(subcommand)]
            cmd: SceneCommand,
        }

        let cam = Wrapper::try_parse_from([
            "scene",
            "camera",
            "fit",
            "actor(clock.duck)",
            "actor(clock.crow:0)",
            "--zoom",
            "2.4",
            "--padding",
            "10",
            "--offset",
            "0,-4",
            "--ease",
            "0.5",
            "--ttl",
            "20s",
            "--json",
        ])
        .unwrap();
        match cam.cmd {
            SceneCommand::Camera {
                mode,
                targets,
                zoom,
                padding,
                offset,
                ease,
                ttl,
                json,
                ..
            } => {
                assert_eq!(mode, "fit");
                assert_eq!(targets, vec!["actor(clock.duck)", "actor(clock.crow:0)"]);
                assert_eq!(zoom, Some(2.4));
                assert_eq!(padding, Some(10.0));
                assert_eq!(offset, Some([0.0, -4.0]));
                assert!((ease - 0.5).abs() < 1e-6);
                assert_eq!(ttl, Some(Duration::from_secs(20)));
                assert!(json);
            }
            other => panic!("unexpected parsed command: {other:?}"),
        }

        let cue = Wrapper::try_parse_from([
            "scene",
            "cue",
            "--json-input",
            r#"{"beat":{"type":"camera","mode":"wide","ease_seconds":0.2}}"#,
            "--camera-ttl",
            "15s",
            "--json",
        ])
        .unwrap();
        match cue.cmd {
            SceneCommand::Cue {
                json_input,
                file,
                camera_ttl,
                json,
                ..
            } => {
                assert!(json_input.is_some());
                assert!(file.is_none());
                assert_eq!(camera_ttl, Some(Duration::from_secs(15)));
                assert!(json);
            }
            other => panic!("unexpected parsed command: {other:?}"),
        }
    }

    #[test]
    fn live_rehearsal_omits_camera_from_offline_notes_and_bundles_live_parallel_groups() {
        use spacewars_control::{SpeechBubbleStyle, StageCameraMode, StagePlayScript};

        let camera_only = StagePlayScript::from_json(
            r#"{
                "title": "Camera Rehearsal",
                "scenario": "clock",
                "seed": 0,
                "title_card_seconds": 0.0,
                "narration": {"enabled": false},
                "beats": [
                    {"type": "camera", "mode": "focus", "zoom": 2.0, "ease_seconds": 0.0}
                ]
            }"#,
        )
        .unwrap();
        assert!(
            camera_only.offline_only_features().is_empty(),
            "camera-only live rehearsal must not report offline-only notes (N5), got {:?}",
            camera_only.offline_only_features()
        );

        let live_parallel = vec![
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: None,
                targets: Vec::new(),
                zoom: Some(2.0),
                padding: None,
                offset: None,
                ease_seconds: 0.0,
            },
            StageBeat::Say {
                actor: "clock.crow:0".into(),
                text: "Action!".into(),
                ttl_ms: 2_000,
                style: SpeechBubbleStyle::Speech,
                wait: false,
                hold_seconds: None,
                voice: Some("espeak:en-us".into()),
                rate_wpm: None,
            },
        ];
        // N6: when narration is enabled, parallel voiced Say inherits narration.rate_wpm.
        let mut enabled_narr = StageNarrationConfig::default();
        enabled_narr.enabled = true;
        enabled_narr.rate_wpm = 240;
        let norm_on = normalize_parallel_beats_for_live_cue(&live_parallel, &enabled_narr).unwrap();
        assert!(matches!(
            &norm_on[1],
            StageBeat::Say {
                voice: Some(v),
                rate_wpm: Some(240),
                ..
            } if v == "espeak:en-us"
        ));

        // B3: when narration is disabled, parallel voiced Say strips voice/rate so
        // the entire group STILL executes as ONE atomic `scene cue`.
        let mut disabled_narr = StageNarrationConfig::default();
        disabled_narr.enabled = false;
        let norm_off =
            normalize_parallel_beats_for_live_cue(&live_parallel, &disabled_narr).unwrap();
        assert!(matches!(
            &norm_off[1],
            StageBeat::Say {
                voice: None,
                rate_wpm: None,
                ..
            }
        ));

        let blocking_parallel = vec![StageBeat::Say {
            actor: "clock.crow:0".into(),
            text: "Wait for me".into(),
            ttl_ms: 2_000,
            style: SpeechBubbleStyle::Speech,
            wait: true,
            hold_seconds: None,
            voice: None,
            rate_wpm: None,
        }];
        assert!(normalize_parallel_beats_for_live_cue(&blocking_parallel, &enabled_narr).is_err());

        // SFX + voiced Say CLI argument parsing.
        use clap::Parser;
        #[derive(Parser)]
        struct Wrapper {
            #[command(subcommand)]
            cmd: SceneCommand,
        }
        let sfx = Wrapper::try_parse_from([
            "scene", "sfx", "rimshot", "--volume", "1.1", "--pitch", "0.9", "--json",
        ])
        .unwrap();
        assert!(matches!(
            sfx.cmd,
            SceneCommand::Sfx { sound, json: true, .. } if sound == "rimshot"
        ));

        let cap = Wrapper::try_parse_from([
            "scene",
            "caption",
            "Act One",
            "--speak",
            "--voice",
            "en_US-lessac-medium",
            "--rate-wpm",
            "170",
            "--interrupt",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            cap.cmd,
            SceneCommand::Caption {
                speak: true,
                interrupt: true,
                json: true,
                ..
            }
        ));

        let wait_idle =
            Wrapper::try_parse_from(["scene", "wait", "--speech-idle", "--timeout", "5s"]).unwrap();
        assert!(matches!(
            wait_idle.cmd,
            SceneCommand::Wait {
                speech_idle: true,
                ..
            }
        ));

        let wait_any = Wrapper::try_parse_from([
            "scene",
            "wait",
            "--any-json",
            r#"{"any":[{"name":"human","human_takeover":true},{"name":"done","speech_idle":true}]}"#,
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            wait_any.cmd,
            SceneCommand::Wait {
                any_json: Some(_),
                timeout: None,
                json: true,
                ..
            }
        ));

        // B3: explicit CLI --timeout caps JSON timeout_ms to the shorter limit;
        // omitted CLI --timeout defers to JSON timeout_ms (or 10s default).
        assert_eq!(
            resolve_wait_any_timeout(Some(Duration::from_millis(100)), Some(350)),
            Duration::from_millis(100)
        );
        assert_eq!(
            resolve_wait_any_timeout(Some(Duration::from_millis(350)), Some(100)),
            Duration::from_millis(100)
        );
        assert_eq!(
            resolve_wait_any_timeout(None, Some(350)),
            Duration::from_millis(350)
        );
        assert_eq!(
            resolve_wait_any_timeout(None, None),
            Duration::from_secs(10)
        );

        let wait_flags = Wrapper::try_parse_from([
            "scene",
            "wait",
            "--lease-id",
            "7",
            "--lease-terminal",
            "--actor-absent",
            "clock.crow",
            "--human-takeover",
            "--ticks",
            "60",
        ])
        .unwrap();
        assert!(matches!(
            wait_flags.cmd,
            SceneCommand::Wait {
                lease_id: Some(7),
                lease_terminal: true,
                actor_absent: Some(_),
                human_takeover: true,
                ticks: Some(60),
                ..
            }
        ));

        let cue_interrupt = Wrapper::try_parse_from([
            "scene",
            "cue",
            "--json-input",
            r#"{"beat":{"type":"sfx","sound":"rimshot"}}"#,
            "--interrupt-speech",
        ])
        .unwrap();
        assert!(matches!(
            cue_interrupt.cmd,
            SceneCommand::Cue {
                interrupt_speech: true,
                ..
            }
        ));
    }
}
