//! Live scene inspection (`scene state`), brain hot-swap (`scene brain`),
//! executive goal leases (`scene direct`, `scene clear`), and predicate
//! synchronization (`scene wait`) CLI subcommands.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use clap::{ArgGroup, Subcommand, ValueEnum};
use serde::Serialize;
use spacewars_control::{
    ClockTriggerRequest, ControlClient, ControlFailure, ControlFailureCode, DirectorDirective,
    DirectorEmote, DirectorGoal, DirectorTarget, SceneActorController, SceneBrainRequest,
    SceneBrainResult, SceneClearRequest, SceneClearResult, SceneDirectRequest, SceneDirectResult,
    SceneSayRequest, SceneSayResult, SceneState, SceneStatePredicate, SpeechBubbleStyle, StageBeat,
    StageLeaseBinding, StagePlayScript, StageWaitCondition,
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

    /// Poll `scene state` until all supplied conditions match.
    #[command(group(
        ArgGroup::new("condition")
            .required(true)
            .multiple(true)
            .args([
                "scenario",
                "actor",
                "posture",
                "controller",
                "brain",
                "event",
                "event_idle",
                "planet_owner",
                "match_over",
                "lease_id",
                "lease_status",
                "tick_after",
            ])
    ))]
    Wait {
        /// Match this active scenario ID.
        #[arg(long)]
        scenario: Option<String>,
        /// Match an actor by exact ID or prefix (e.g. clock.duck, clock.crow,
        /// spacewars.ship:0).
        #[arg(long)]
        actor: Option<String>,
        /// Match actor posture (e.g. grounded, airborne, landed, flying,
        /// perched, aboard, dead).
        #[arg(long)]
        posture: Option<String>,
        /// Match actor controller (human, c3, scripted).
        #[arg(long, value_enum)]
        controller: Option<ControllerArg>,
        /// Match actor's active brain label or slug.
        #[arg(long)]
        brain: Option<String>,
        /// Match active Clock event kind (e.g. duck, crow, tanks).
        #[arg(long)]
        event: Option<String>,
        /// Match Clock idle lifecycle with no active timed event.
        #[arg(long)]
        event_idle: bool,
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
        /// Wait until scene simulation tick exceeds this value.
        #[arg(long)]
        tick_after: Option<u64>,
        /// Fail with stale-revision if the scenario instance changes while waiting.
        #[arg(long)]
        expect_scenario_revision: Option<u64>,
        /// Maximum time to wait.
        #[arg(long, default_value = "10s", value_parser = parse_timeout)]
        timeout: Duration,
        /// Emit the matched scene state or structured timeout failure as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Rehearse a stage-play JSON cue sheet live over IPC against the active scenario.
    ///
    /// Runs best-effort against the live running scenario (pinning its scenario
    /// revision). Offline-only setup fields (Clock start time/date, seed, title
    /// card, and spoken narration audio) require `engine-client --film`.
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
        SceneCommand::Wait {
            scenario,
            actor,
            posture,
            controller,
            brain,
            event,
            event_idle,
            planet_owner,
            match_over,
            lease_id,
            lease_status,
            tick_after,
            expect_scenario_revision,
            timeout,
            json,
        } => {
            let predicate = SceneStatePredicate {
                scenario_revision: expect_scenario_revision,
                scenario,
                actor,
                posture,
                controller: controller.map(SceneActorController::from),
                brain,
                event_kind: event,
                event_idle,
                planet_owner,
                match_over,
                lease_id,
                lease_status,
                tick_after,
            };
            let state = client
                .wait_for_scene_state(&predicate, timeout)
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
        let outcome =
            execute_live_beat(client, revision, beat, &mut leases, overall_deadline, json);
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

fn execute_live_beat(
    client: &ControlClient,
    revision: u64,
    beat: &StageBeat,
    leases: &mut BTreeMap<String, StageLeaseBinding>,
    overall_deadline: Instant,
    json: bool,
) -> Result<(), CliError> {
    if Instant::now() >= overall_deadline {
        return Err(max_duration_error(json));
    }
    match beat {
        StageBeat::Parallel { beats } => {
            for sub in beats {
                execute_live_beat(client, revision, sub, leases, overall_deadline, json)?;
            }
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
            wait,
            hold_seconds,
            ..
        } => {
            let mut req = SceneSayRequest::new(actor.clone(), text.clone(), *ttl_ms);
            req.style = *style;
            req.expected_scenario_revision = Some(revision);
            client
                .scene_say_before(
                    &req,
                    capped_deadline(Duration::from_secs(3), overall_deadline)?,
                )
                .map_err(|e| control_error(e, json))?;
            if *wait {
                let dur = hold_seconds
                    .map(Duration::from_secs_f32)
                    .unwrap_or_else(|| Duration::from_millis(u64::from(*ttl_ms)));
                sleep_checking_revision(client, revision, dur, overall_deadline, json)?;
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
            if !json {
                let resolved = spacewars_control::StageCameraMode::resolve(
                    *mode,
                    target.is_some(),
                    !targets.is_empty(),
                    zoom.is_some(),
                    offset.is_some(),
                );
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
                    "[camera] {}{target_str}{zoom_str}{pad_str} (ease {ease_seconds:.2}s; applied in --film/--stage-session)",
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
            if !json {
                eprintln!(
                    "[sfx] {} (vol={volume:.2}, pitch={pitch:.2}; rendered in --film/--stage-session)",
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
            wait,
            hold_seconds,
            ..
        } => {
            if !json {
                eprintln!("[narrator] {}", text.trim());
            }
            if *wait {
                let dur = hold_seconds
                    .map(Duration::from_secs_f32)
                    .unwrap_or_else(|| readable_caption_hold(text));
                sleep_checking_revision(client, revision, dur, overall_deadline, json)?;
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
        Some(text) => println!(
            "Speech on {} [{} {}ms]: {:?}",
            result.actor, result.style, result.ttl_ms, text
        ),
        None => println!("Cleared speech bubble on {}", result.actor),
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
    }
}
