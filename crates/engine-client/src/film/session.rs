//! Interactive freeze-think-step & time-travel headless stage directing session
//! (`engine-client --stage-session`).
//!
//! Reads one [`StageSessionRequest`] JSON object per line from stdin and writes
//! one [`StageSessionResponse`] JSON object per line to stdout.
//!
//! During exploration, the 60 Hz simulation steps silently (no `ffmpeg` or per-
//! tick Slint rasterization) and renders single PNG frames only when requested.
//! Rewinds (`back_ticks`, `back_seconds`, `to_tick`, `to_seconds`, `to_bookmark`,
//! `undo_entries`) truncate the canonical timeline log and replay deterministically
//! from tick 0 using cached TTS audio. `finish` renders the surviving take in
//! one clean single pass into an atomic H.264/AAC MP4 outside Git repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use spacewars_control::{
    STAGE_SESSION_DEFAULT_STEP_TIMEOUT_SECONDS, STAGE_SESSION_LOW_LEASE_TTL_MS,
    STAGE_SESSION_MAX_ENTRIES, STAGE_SESSION_MAX_REQUEST_BYTES, SceneState, StageBeat,
    StagePlayScript, StageScenarioCapabilities, StageSessionRequest, StageSessionResponse,
    StageSessionStartConfig, actor_id_matches,
};

use engine_client::film_media::audio::{
    self, CachingNarrator, Narrator, RecordingNarrator, ReplayNarrator, SIM_HZ, SystemNarrator,
    TtsConfig, seconds_to_sim_ticks,
};
use engine_client::film_media::encode::{self, TempFilmDir, VideoEncoder};
use engine_client::film_media::timeline::{SessionOp, SessionTimeline, summarize_beat};

use crate::creature_brain_host::SessionBrainPinGuard;

use super::runner::{CanvasFilmSink, SlintOffscreenCanvas, StageTickObserver, StageWorld};
use super::strip::StripCollector;

const STAGE_SESSION_MAX_LEASE_ALERTS: usize = 6;

struct ActiveStageSession {
    template: StagePlayScript,
    capabilities: StageScenarioCapabilities,
    world: StageWorld,
    history: SessionTimeline,
    narrator: CachingNarrator<Box<dyn Narrator>>,
    private_dir: TempFilmDir,
    snapshot_dir: PathBuf,
    _brain_pin_guard: SessionBrainPinGuard,
}

impl ActiveStageSession {
    fn known_lease_aliases(&self) -> BTreeSet<String> {
        self.world.leases().keys().cloned().collect()
    }

    /// Deterministically replays `timeline` from tick 0 using each entry's
    /// pinned audio clips and pinned C3 brains, verifying exact tick-boundary
    /// fidelity before returning the new [`StageWorld`].
    fn replay_timeline(
        template: &StagePlayScript,
        timeline: &SessionTimeline,
    ) -> Result<StageWorld, String> {
        let mut fresh = StageWorld::new(template, None)?;
        let mut replay_narrator = ReplayNarrator::default();
        for (idx, entry) in timeline.entries().iter().enumerate() {
            if fresh.sim_tick() != entry.start_tick {
                return Err(format!(
                    "replay divergence before entry {idx}: expected tick {}, got {}",
                    entry.start_tick,
                    fresh.sim_tick()
                ));
            }
            match &entry.op {
                SessionOp::StepTicks(ticks) => {
                    fresh.step_ticks(*ticks, None, None)?;
                }
                SessionOp::Beat(beat) => {
                    replay_narrator.load_clips(&entry.pinned_audio);
                    fresh.execute_beat(beat, &mut replay_narrator, None, None)?;
                    if replay_narrator.remaining() != 0 {
                        return Err(format!(
                            "replay divergence at entry {idx}: {} unused pinned audio clip(s)",
                            replay_narrator.remaining()
                        ));
                    }
                }
            }
            if fresh.sim_tick() != entry.end_tick {
                return Err(format!(
                    "replay divergence after entry {idx}: expected tick {}, got {}",
                    entry.end_tick,
                    fresh.sim_tick()
                ));
            }
        }
        Ok(fresh)
    }

    fn populate_response(&self, resp: &mut StageSessionResponse, include_history: bool) {
        self.populate_response_with_tracker(resp, include_history, None);
    }

    fn populate_response_with_tracker(
        &self,
        resp: &mut StageSessionResponse,
        include_history: bool,
        tracker: Option<&LeaseAlertTracker>,
    ) {
        let scene = self.world.scene_snapshot();
        resp.sim_tick = Some(self.world.sim_tick());
        resp.sim_seconds = Some(self.world.sim_tick() as f64 / SIM_HZ as f64);
        resp.video_seconds = Some(self.world.video_tick() as f64 / SIM_HZ as f64);
        resp.audio_drain_seconds = Some(self.world.audio_drain_tick() as f64 / SIM_HZ as f64);
        resp.history_len = Some(self.history.len());
        resp.leases = self.world.lease_summaries(&scene);
        resp.camera = self.world.camera_summary();
        resp.lease_alerts = match tracker {
            Some(t) => t.finalize_alerts(&scene),
            None => LeaseAlertTracker::low_ttl_alerts(&scene),
        };
        resp.active_audio = self.world.active_audio();
        resp.bookmarks = self.history.bookmarks().to_vec();
        resp.resolved_brains = self.world.resolved_brains().to_vec();
        if include_history {
            resp.history = self.history.history_entries();
        }
        resp.scene = Some(scene);
    }

    fn render_snapshot(
        &mut self,
        canvas: &mut Option<SlintOffscreenCanvas>,
    ) -> Result<String, String> {
        let width = self.template.width;
        let height = self.template.height;
        let (path, file) =
            encode::create_exclusive_png_in_dir(&self.snapshot_dir, self.world.sim_tick())?;
        let write_res = (|| -> Result<(), String> {
            let c = ensure_canvas(canvas, width, height)?;
            let caption = self.world.active_subtitle();
            let camera = self.world.camera_transform();
            c.write_stage_png_to_file(self.world.scenario(), caption, camera.as_ref(), file, &path)
        })();
        if let Err(error) = write_res {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        Ok(path.display().to_string())
    }
}

fn ensure_canvas(
    slot: &mut Option<SlintOffscreenCanvas>,
    width: u32,
    height: u32,
) -> Result<&mut SlintOffscreenCanvas, String> {
    if slot.is_none() {
        *slot = Some(SlintOffscreenCanvas::new(width, height)?);
    }
    let canvas = slot.as_mut().expect("canvas initialized");
    canvas.resize(width, height);
    Ok(canvas)
}

/// Stateful host for one `engine-client --stage-session` process.
pub(crate) struct StageSessionHost {
    tts_cfg: TtsConfig,
    force_no_narration: bool,
    default_film_dir: Option<PathBuf>,
    _brain_env_guard: crate::creature_brain_host::AmbientBrainEnvGuard,
    canvas: Option<SlintOffscreenCanvas>,
    active: Option<ActiveStageSession>,
    narrator_factory:
        Option<Box<dyn Fn(&Path, &TtsConfig, bool) -> Result<Box<dyn Narrator>, String>>>,
}

impl StageSessionHost {
    pub(crate) fn new(
        tts_cfg: TtsConfig,
        force_no_narration: bool,
        default_film_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            tts_cfg,
            force_no_narration,
            default_film_dir,
            _brain_env_guard: crate::creature_brain_host::AmbientBrainEnvGuard::disable_for_film(),
            canvas: None,
            active: None,
            narrator_factory: None,
        }
    }

    #[cfg(test)]
    fn with_narrator_factory<F>(mut self, factory: F) -> Self
    where
        F: Fn(&Path, &TtsConfig, bool) -> Result<Box<dyn Narrator>, String> + 'static,
    {
        self.narrator_factory = Some(Box::new(factory));
        self
    }

    fn make_narrator(
        &self,
        temp_dir: &Path,
        narration_enabled: bool,
    ) -> Result<Box<dyn Narrator>, String> {
        if let Some(factory) = &self.narrator_factory {
            return factory(temp_dir, &self.tts_cfg, narration_enabled);
        }
        let narrator = if narration_enabled {
            SystemNarrator::new(temp_dir, self.tts_cfg.clone())?
        } else {
            SystemNarrator::new(
                temp_dir,
                TtsConfig {
                    backend: audio::FilmTtsBackend::Espeak,
                    ..Default::default()
                },
            )?
        };
        Ok(Box::new(narrator))
    }

    /// Processes a single parsed [`StageSessionRequest`], returning
    /// `(response, should_exit)`.
    pub(crate) fn handle_request(
        &mut self,
        request: StageSessionRequest,
    ) -> (StageSessionResponse, bool) {
        let request_id = request.request_id();
        let (mut resp, should_exit) = match request {
            StageSessionRequest::Close { .. } => {
                self.active = None;
                (StageSessionResponse::ok("close"), true)
            }
            StageSessionRequest::Start(cfg) => (self.handle_start(*cfg), false),
            StageSessionRequest::Cue {
                beat,
                beats,
                snapshot,
                snapshot_strip,
                ..
            } => {
                let list = match beat {
                    Some(single) => vec![single],
                    None => beats,
                };
                (self.handle_cue(list, snapshot, snapshot_strip), false)
            }
            StageSessionRequest::Step {
                ticks,
                seconds,
                until,
                timeout_seconds,
                label,
                snapshot,
                snapshot_strip,
                ..
            } => (
                self.handle_step(
                    ticks,
                    seconds,
                    until.map(|b| *b),
                    timeout_seconds,
                    label,
                    snapshot,
                    snapshot_strip,
                ),
                false,
            ),
            StageSessionRequest::Snapshot { .. } => (self.handle_snapshot(), false),
            StageSessionRequest::State { .. } => (self.handle_state(), false),
            StageSessionRequest::Bookmark { name, .. } => (self.handle_bookmark(&name), false),
            StageSessionRequest::Rewind {
                back_ticks,
                back_seconds,
                to_tick,
                to_seconds,
                to_bookmark,
                undo_entries,
                snapshot,
                ..
            } => (
                self.handle_rewind(
                    back_ticks,
                    back_seconds,
                    to_tick,
                    to_seconds,
                    to_bookmark,
                    undo_entries,
                    snapshot,
                ),
                false,
            ),
            StageSessionRequest::Finish {
                output,
                film_dir,
                overwrite,
                save_script,
                ..
            } => (
                self.handle_finish(output, film_dir, overwrite, save_script),
                false,
            ),
        };
        resp.request_id = request_id;
        (resp, should_exit)
    }

    fn handle_start(&mut self, mut cfg: StageSessionStartConfig) -> StageSessionResponse {
        if self.active.is_some() {
            return StageSessionResponse::err(
                "start",
                "a stage session is already active; rewind or close before starting another",
            );
        }
        if self.force_no_narration {
            cfg.narration.enabled = false;
        }
        let capabilities = match cfg.validate() {
            Ok(caps) => caps,
            Err(error) => return StageSessionResponse::err("start", error.to_string()),
        };

        let private_dir = match TempFilmDir::create_private_session_dir() {
            Ok(dir) => dir,
            Err(error) => return StageSessionResponse::err("start", error),
        };
        let snapshot_dir = if let Some(explicit) = cfg.snapshot_dir.as_deref() {
            match encode::resolve_outside_git_dir(Path::new(explicit), "snapshot_dir") {
                Ok(dir) => dir,
                Err(error) => return StageSessionResponse::err("start", error),
            }
        } else {
            let default_snaps = private_dir.path().join("snapshots");
            if let Err(error) = fs::create_dir_all(&default_snaps) {
                return StageSessionResponse::err(
                    "start",
                    format!(
                        "failed creating default snapshot dir {}: {error}",
                        default_snaps.display()
                    ),
                );
            }
            default_snaps
        };

        let tts_dir = private_dir.path().join("tts");
        if let Err(error) = fs::create_dir_all(&tts_dir) {
            return StageSessionResponse::err(
                "start",
                format!(
                    "failed creating session TTS dir {}: {error}",
                    tts_dir.display()
                ),
            );
        }
        let narrator = match self.make_narrator(&tts_dir, cfg.narration.enabled) {
            Ok(n) => CachingNarrator::new(n),
            Err(error) => return StageSessionResponse::err("start", error),
        };

        let brain_pin_guard = SessionBrainPinGuard::install();
        let template = cfg.to_script_template();
        let world = match StageWorld::new(&template, None) {
            Ok(w) => w,
            Err(error) => return StageSessionResponse::err("start", error),
        };

        let mut session = ActiveStageSession {
            template,
            capabilities,
            world,
            history: SessionTimeline::default(),
            narrator,
            private_dir,
            snapshot_dir,
            _brain_pin_guard: brain_pin_guard,
        };

        let mut resp = StageSessionResponse::ok("start");
        let avail = audio::discover_tts(&self.tts_cfg);
        let piper_voices: Vec<&str> = avail.piper_voices.iter().map(|m| m.name.as_str()).collect();
        resp.available_tts = Some(serde_json::json!({
            "default_backend": avail.default_backend,
            "piper_available": avail.piper_binary.is_some() && !piper_voices.is_empty(),
            "piper_voices": piper_voices,
            "espeak_prefix_example": "espeak:en-us+f3",
        }));
        if cfg.snapshot {
            match session.render_snapshot(&mut self.canvas) {
                Ok(path) => resp.snapshot_path = Some(path),
                Err(error) => return StageSessionResponse::err("start", error),
            }
        }
        session.populate_response(&mut resp, false);
        self.active = Some(session);
        resp
    }

    fn handle_cue(
        &mut self,
        beats: Vec<StageBeat>,
        snapshot: bool,
        snapshot_strip: Option<u8>,
    ) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err("cue", "no active stage session; call `start` first");
        };
        if session.history.len().saturating_add(beats.len()) > STAGE_SESSION_MAX_ENTRIES {
            return StageSessionResponse::err(
                "cue",
                format!(
                    "cue batch would exceed maximum timeline entry count ({STAGE_SESSION_MAX_ENTRIES})"
                ),
            );
        }

        // Validate every beat upfront against scenario capabilities and known aliases.
        let mut working_aliases = session.known_lease_aliases();
        for (idx, beat) in beats.iter().enumerate() {
            if let Err(error) = session.template.validate_interactive_beat(
                beat,
                session.capabilities,
                &mut working_aliases,
            ) {
                return StageSessionResponse::err("cue", format!("cue[{idx}]: {error}"));
            }
        }

        let pre_scene = session.world.scene_snapshot();
        let mut lease_tracker = LeaseAlertTracker::new(&pre_scene);
        let pre_len = session.history.len();
        let pre_tick = session.world.sim_tick();
        let mut failure: Option<String> = None;

        let mut strip_init_err: Option<String> = None;
        let mut strip_collector = if let Some(panels) = snapshot_strip {
            let width = session.template.width;
            let height = session.template.height;
            match ensure_canvas(&mut self.canvas, width, height) {
                Ok(c) => Some(StripCollector::new(c, width, height, panels)),
                Err(error) => {
                    strip_init_err = Some(error);
                    None
                }
            }
        } else {
            None
        };

        for (idx, beat) in beats.into_iter().enumerate() {
            let start_tick = session.world.sim_tick();
            match beat {
                StageBeat::Hold { seconds } => {
                    let ticks = seconds_to_sim_ticks(seconds);
                    let mut obs = CompositeObserver {
                        tracker: &mut lease_tracker,
                        strip: strip_collector.as_mut(),
                    };
                    if let Err(error) = session.world.step_ticks(ticks, None, Some(&mut obs)) {
                        failure = Some(format!("cue[{idx}] (hold): {error}"));
                        break;
                    }
                    let end_tick = session.world.sim_tick();
                    if let Err(error) = session.history.push(
                        SessionOp::StepTicks(ticks),
                        start_tick,
                        end_tick,
                        format!("hold {seconds:.2}s ({ticks} ticks)"),
                        Vec::new(),
                    ) {
                        failure = Some(error);
                        break;
                    }
                }
                StageBeat::Wait {
                    condition,
                    timeout_seconds,
                    label,
                } => {
                    let timeout_ticks = seconds_to_sim_ticks(timeout_seconds);
                    let mut obs = CompositeObserver {
                        tracker: &mut lease_tracker,
                        strip: strip_collector.as_mut(),
                    };
                    match session
                        .world
                        .step_until(&condition, timeout_ticks, None, Some(&mut obs))
                    {
                        Ok((true, stepped)) => {
                            let end_tick = session.world.sim_tick();
                            if stepped > 0 {
                                let desc = label.as_deref().unwrap_or("wait").to_owned();
                                if let Err(error) = session.history.push(
                                    SessionOp::StepTicks(stepped),
                                    start_tick,
                                    end_tick,
                                    format!("{desc} ({stepped} ticks)"),
                                    Vec::new(),
                                ) {
                                    failure = Some(error);
                                    break;
                                }
                            }
                        }
                        Ok((false, _)) => {
                            let snap = session.world.scene_snapshot();
                            failure = Some(format!(
                                "cue[{idx}] wait timed out after {timeout_seconds:.2}s for ({}); {}",
                                condition.description(),
                                condition.timeout_diagnostics(&snap, session.world.leases())
                            ));
                            break;
                        }
                        Err(error) => {
                            failure = Some(format!("cue[{idx}] (wait): {error}"));
                            break;
                        }
                    }
                }
                other => {
                    let may_mutate_leases = matches!(
                        other,
                        StageBeat::Direct { .. }
                            | StageBeat::Clear { .. }
                            | StageBeat::Parallel { .. }
                    );
                    let summary = summarize_beat(&other);
                    let mut recorder = RecordingNarrator::new(&mut session.narrator);
                    let mut obs = CompositeObserver {
                        tracker: &mut lease_tracker,
                        strip: strip_collector.as_mut(),
                    };
                    if let Err(error) =
                        session
                            .world
                            .execute_beat(&other, &mut recorder, None, Some(&mut obs))
                    {
                        failure = Some(format!("cue[{idx}] ({}): {error}", other.kind_name()));
                        break;
                    }
                    if may_mutate_leases {
                        lease_tracker.sync_after_mutation(&session.world.scene_snapshot());
                    }
                    let pinned_audio = recorder.into_captured();
                    let end_tick = session.world.sim_tick();
                    if let Err(error) = session.history.push(
                        SessionOp::Beat(other),
                        start_tick,
                        end_tick,
                        summary,
                        pinned_audio,
                    ) {
                        failure = Some(error);
                        break;
                    }
                }
            }
        }

        if let Some(message) = failure {
            drop(strip_collector);
            drop(lease_tracker);
            // Atomic rollback so failed cues never leave half-applied state.
            session.history.truncate_to_len(pre_len);
            match ActiveStageSession::replay_timeline(&session.template, &session.history) {
                Ok(replayed) => {
                    session.world = replayed;
                    let mut resp = StageSessionResponse::err("cue", message);
                    session.populate_response(&mut resp, false);
                    return resp;
                }
                Err(replay_err) => {
                    // Never leave an inconsistent session alive if recovery fails.
                    self.active = None;
                    return StageSessionResponse::err(
                        "cue",
                        format!(
                            "{message}; rollback replay failed ({replay_err}) — session invalidated, call `start` again"
                        ),
                    );
                }
            }
        }

        let mut resp = StageSessionResponse::ok("cue");
        resp.steps_taken = Some(session.world.sim_tick().saturating_sub(pre_tick));
        if let Some(collector) = strip_collector {
            match encode::create_exclusive_png_in_dir(
                &session.snapshot_dir,
                session.world.sim_tick(),
            ) {
                Ok((path, file)) => match collector.finish_to_png(&session.world, file, &path) {
                    Ok(seconds) => {
                        resp.snapshot_path = Some(path.display().to_string());
                        resp.snapshot_strip_seconds = seconds;
                    }
                    Err(error) => {
                        let _ = fs::remove_file(&path);
                        resp.snapshot_error = Some(error);
                    }
                },
                Err(error) => resp.snapshot_error = Some(error),
            }
        } else if let Some(error) = strip_init_err {
            resp.snapshot_error = Some(error);
        } else if snapshot {
            match session.render_snapshot(&mut self.canvas) {
                Ok(path) => resp.snapshot_path = Some(path),
                Err(error) => resp.snapshot_error = Some(error),
            }
        }
        session.populate_response_with_tracker(&mut resp, false, Some(&lease_tracker));
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_step(
        &mut self,
        ticks: Option<u64>,
        seconds: Option<f32>,
        until: Option<spacewars_control::StageWaitCondition>,
        timeout_seconds: Option<f32>,
        label: Option<String>,
        snapshot: bool,
        snapshot_strip: Option<u8>,
    ) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err(
                "step",
                "no active stage session; call `start` first",
            );
        };
        if session.history.len() >= STAGE_SESSION_MAX_ENTRIES {
            return StageSessionResponse::err(
                "step",
                format!(
                    "session reached maximum timeline entry count ({STAGE_SESSION_MAX_ENTRIES})"
                ),
            );
        }

        let pre_scene = session.world.scene_snapshot();
        let mut lease_tracker = LeaseAlertTracker::new(&pre_scene);
        let start_tick = session.world.sim_tick();
        let mut condition_matched = None;
        let mut diagnostic = None;

        let mut strip_init_err: Option<String> = None;
        let mut strip_collector = if let Some(panels) = snapshot_strip {
            let width = session.template.width;
            let height = session.template.height;
            match ensure_canvas(&mut self.canvas, width, height) {
                Ok(c) => Some(StripCollector::new(c, width, height, panels)),
                Err(error) => {
                    strip_init_err = Some(error);
                    None
                }
            }
        } else {
            None
        };

        if let Some(cond) = until {
            let aliases = session.known_lease_aliases();
            if let Err(error) =
                session
                    .template
                    .validate_interactive_wait(&cond, session.capabilities, &aliases)
            {
                return StageSessionResponse::err("step", error.to_string());
            }
            let timeout_secs =
                timeout_seconds.unwrap_or(STAGE_SESSION_DEFAULT_STEP_TIMEOUT_SECONDS);
            let requested_ticks = seconds_to_sim_ticks(timeout_secs);
            let remaining_budget = session.world.remaining_video_ticks();
            if remaining_budget == 0
                && !cond.matches(&session.world.scene_snapshot(), session.world.leases())
            {
                return StageSessionResponse::err(
                    "step",
                    format!(
                        "session already at max_duration_seconds ({:.1}s); rewind or finish",
                        session.template.max_duration_seconds
                    ),
                );
            }
            let budget_capped = requested_ticks > remaining_budget;
            let effective_timeout = requested_ticks.min(remaining_budget);
            let mut obs = CompositeObserver {
                tracker: &mut lease_tracker,
                strip: strip_collector.as_mut(),
            };
            let (matched, stepped) =
                match session
                    .world
                    .step_until(&cond, effective_timeout, None, Some(&mut obs))
                {
                    Ok(res) => res,
                    Err(error) => return StageSessionResponse::err("step", error),
                };
            if stepped > 0 {
                let tag = label.as_deref().unwrap_or("step_until");
                if let Err(error) = session.history.push(
                    SessionOp::StepTicks(stepped),
                    start_tick,
                    session.world.sim_tick(),
                    format!("{tag} ({stepped} ticks, matched={matched})"),
                    Vec::new(),
                ) {
                    return StageSessionResponse::err("step", error);
                }
            }
            condition_matched = Some(matched);
            if !matched {
                let snap = session.world.scene_snapshot();
                let suffix = if budget_capped {
                    " (stopped at max_duration_seconds cap)"
                } else {
                    ""
                };
                diagnostic = Some(format!(
                    "condition ({}) not matched after {:.2}s{suffix}; {}",
                    cond.description(),
                    stepped as f64 / SIM_HZ as f64,
                    cond.timeout_diagnostics(&snap, session.world.leases())
                ));
            }
        } else {
            let requested = ticks.unwrap_or_else(|| seconds_to_sim_ticks(seconds.unwrap_or(0.0)));
            if requested == 0 {
                return StageSessionResponse::err("step", "step duration must be at least 1 tick");
            }
            if requested > session.world.remaining_video_ticks() {
                return StageSessionResponse::err(
                    "step",
                    format!(
                        "stepping {requested} ticks would exceed max_duration_seconds ({:.1}s; {} ticks remaining)",
                        session.template.max_duration_seconds,
                        session.world.remaining_video_ticks()
                    ),
                );
            }
            let mut obs = CompositeObserver {
                tracker: &mut lease_tracker,
                strip: strip_collector.as_mut(),
            };
            if let Err(error) = session.world.step_ticks(requested, None, Some(&mut obs)) {
                return StageSessionResponse::err("step", error);
            }
            if let Err(error) = session.history.push(
                SessionOp::StepTicks(requested),
                start_tick,
                session.world.sim_tick(),
                format!(
                    "step {requested} ticks ({:.2}s)",
                    requested as f64 / SIM_HZ as f64
                ),
                Vec::new(),
            ) {
                return StageSessionResponse::err("step", error);
            }
        }

        let mut resp = StageSessionResponse::ok("step");
        resp.steps_taken = Some(session.world.sim_tick().saturating_sub(start_tick));
        resp.condition_matched = condition_matched;
        resp.diagnostic = diagnostic;
        if let Some(collector) = strip_collector {
            match encode::create_exclusive_png_in_dir(
                &session.snapshot_dir,
                session.world.sim_tick(),
            ) {
                Ok((path, file)) => match collector.finish_to_png(&session.world, file, &path) {
                    Ok(seconds) => {
                        resp.snapshot_path = Some(path.display().to_string());
                        resp.snapshot_strip_seconds = seconds;
                    }
                    Err(error) => {
                        let _ = fs::remove_file(&path);
                        resp.snapshot_error = Some(error);
                    }
                },
                Err(error) => resp.snapshot_error = Some(error),
            }
        } else if let Some(error) = strip_init_err {
            resp.snapshot_error = Some(error);
        } else if snapshot {
            match session.render_snapshot(&mut self.canvas) {
                Ok(path) => resp.snapshot_path = Some(path),
                Err(error) => resp.snapshot_error = Some(error),
            }
        }
        session.populate_response_with_tracker(&mut resp, false, Some(&lease_tracker));
        resp
    }

    fn handle_snapshot(&mut self) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err(
                "snapshot",
                "no active stage session; call `start` first",
            );
        };
        let mut resp = StageSessionResponse::ok("snapshot");
        match session.render_snapshot(&mut self.canvas) {
            Ok(path) => resp.snapshot_path = Some(path),
            Err(error) => return StageSessionResponse::err("snapshot", error),
        }
        session.populate_response(&mut resp, false);
        resp
    }

    fn handle_state(&self) -> StageSessionResponse {
        let Some(session) = self.active.as_ref() else {
            return StageSessionResponse::err(
                "state",
                "no active stage session; call `start` first",
            );
        };
        let mut resp = StageSessionResponse::ok("state");
        session.populate_response(&mut resp, true);
        resp
    }

    fn handle_bookmark(&mut self, name: &str) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err(
                "bookmark",
                "no active stage session; call `start` first",
            );
        };
        let tick = session.world.sim_tick();
        if let Err(error) = session.history.set_bookmark(name, tick) {
            return StageSessionResponse::err("bookmark", error);
        }
        let mut resp = StageSessionResponse::ok("bookmark");
        session.populate_response(&mut resp, false);
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_rewind(
        &mut self,
        back_ticks: Option<u64>,
        back_seconds: Option<f32>,
        to_tick: Option<u64>,
        to_seconds: Option<f32>,
        to_bookmark: Option<String>,
        undo_entries: Option<usize>,
        snapshot: bool,
    ) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err(
                "rewind",
                "no active stage session; call `start` first",
            );
        };

        let current_tick = session.world.sim_tick();
        let mut candidate = session.history.clone();
        let plan = if let Some(count) = undo_entries {
            candidate.rewind_by_entries(current_tick, count)
        } else if let Some(name) = to_bookmark.as_deref() {
            candidate.rewind_to_bookmark(current_tick, name)
        } else {
            let requested_tick = if let Some(bt) = back_ticks {
                current_tick.saturating_sub(bt)
            } else if let Some(bs) = back_seconds {
                current_tick.saturating_sub(seconds_to_sim_ticks(bs))
            } else if let Some(tt) = to_tick {
                tt
            } else {
                let ts = to_seconds.unwrap_or(0.0);
                if ts <= 0.0 {
                    0
                } else {
                    seconds_to_sim_ticks(ts)
                }
            };
            candidate.rewind_to_tick(current_tick, requested_tick)
        };

        let plan = match plan {
            Ok(p) => p,
            Err(error) => return StageSessionResponse::err("rewind", error),
        };

        // Replay candidate timeline into a fresh StageWorld BEFORE committing
        // any change so a failed replay leaves the previous world and timeline untouched.
        let replayed = match ActiveStageSession::replay_timeline(&session.template, &candidate) {
            Ok(w) => w,
            Err(error) => {
                return StageSessionResponse::err(
                    "rewind",
                    format!("deterministic rewind replay failed: {error}"),
                );
            }
        };
        if replayed.sim_tick() != plan.target_tick {
            return StageSessionResponse::err(
                "rewind",
                format!(
                    "deterministic rewind tick mismatch: expected {}, got {}",
                    plan.target_tick,
                    replayed.sim_tick()
                ),
            );
        }
        session.history = candidate;
        session.world = replayed;

        let mut resp = StageSessionResponse::ok("rewind");
        resp.rewound_from_tick = Some(plan.rewound_from_tick);
        resp.snapped_from_tick = plan.snapped_from_tick;
        resp.entries_removed = Some(plan.entries_removed);
        resp.note = plan.note;
        if snapshot {
            match session.render_snapshot(&mut self.canvas) {
                Ok(path) => resp.snapshot_path = Some(path),
                Err(error) => resp.snapshot_error = Some(error),
            }
        }
        session.populate_response(&mut resp, false);
        resp
    }

    fn handle_finish(
        &mut self,
        output: Option<String>,
        film_dir: Option<String>,
        overwrite: bool,
        save_script: Option<String>,
    ) -> StageSessionResponse {
        let Some(session) = self.active.as_mut() else {
            return StageSessionResponse::err(
                "finish",
                "no active stage session; call `start` first",
            );
        };

        let explicit_output = output.as_deref().map(Path::new);
        let explicit_dir = film_dir
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| self.default_film_dir.clone());
        let env_dir = env::var_os(encode::FILM_DIR_ENV);
        let resolved = match encode::resolve_output_path(
            explicit_output,
            explicit_dir.as_deref(),
            env_dir.as_deref(),
            &session.template.title,
            overwrite,
        ) {
            Ok(r) => r,
            Err(error) => return StageSessionResponse::err("finish", error),
        };
        if let Err(error) =
            encode::ensure_outside_dir(&resolved.final_path, session.private_dir.path(), "MP4")
        {
            return StageSessionResponse::err("finish", error);
        }

        let script_export = if let Some(script_dest) = save_script.as_deref() {
            let dest_path = match encode::resolve_outside_git_file(
                Path::new(script_dest),
                "save_script",
                overwrite,
            ) {
                Ok(p) => p,
                Err(error) => return StageSessionResponse::err("finish", error),
            };
            if let Err(error) =
                encode::ensure_outside_dir(&dest_path, session.private_dir.path(), "save_script")
            {
                return StageSessionResponse::err("finish", error);
            }
            if dest_path == resolved.final_path {
                return StageSessionResponse::err(
                    "finish",
                    format!(
                        "save_script destination {} must differ from MP4 output path",
                        dest_path.display()
                    ),
                );
            }
            let exported = match session.history.export_script(&session.template) {
                Ok(s) => s,
                Err(error) => return StageSessionResponse::err("finish", error),
            };
            let json = match serde_json::to_string_pretty(&exported) {
                Ok(j) => j,
                Err(error) => {
                    return StageSessionResponse::err(
                        "finish",
                        format!("failed serializing exported script: {error}"),
                    );
                }
            };
            Some((dest_path, json))
        } else {
            None
        };

        let width = session.template.width;
        let height = session.template.height;
        let fps = session.template.fps;
        let canvas = match ensure_canvas(&mut self.canvas, width, height) {
            Ok(c) => c,
            Err(error) => return StageSessionResponse::err("finish", error),
        };
        let encoder = match VideoEncoder::spawn(width, height, fps, resolved.temp_dir.path()) {
            Ok(enc) => enc,
            Err(error) => return StageSessionResponse::err("finish", error),
        };
        let mut sink = CanvasFilmSink::new(canvas, encoder);

        let mut replay_narrator = ReplayNarrator::default();
        let mut render_world = match StageWorld::new(&session.template, Some(&mut sink)) {
            Ok(w) => w,
            Err(error) => {
                sink.take_encoder().abort();
                return StageSessionResponse::err("finish", error);
            }
        };

        let total_entries = session.history.len();
        let mut completed = 0usize;
        let mut render_err: Option<String> = None;
        for (idx, entry) in session.history.entries().iter().enumerate() {
            if render_world.sim_tick() != entry.start_tick {
                render_err = Some(format!(
                    "final render divergence before entry {idx}: expected tick {}, got {}",
                    entry.start_tick,
                    render_world.sim_tick()
                ));
                break;
            }
            let step_res = match &entry.op {
                SessionOp::StepTicks(ticks) => {
                    render_world.step_ticks(*ticks, Some(&mut sink), None)
                }
                SessionOp::Beat(beat) => {
                    replay_narrator.load_clips(&entry.pinned_audio);
                    let res = render_world.execute_beat(
                        beat,
                        &mut replay_narrator,
                        Some(&mut sink),
                        None,
                    );
                    if res.is_ok() && replay_narrator.remaining() != 0 {
                        Err(format!(
                            "final render divergence at entry {idx}: {} unused pinned audio clip(s)",
                            replay_narrator.remaining()
                        ))
                    } else {
                        res
                    }
                }
            };
            if let Err(error) = step_res {
                render_err = Some(error);
                break;
            }
            if render_world.sim_tick() != entry.end_tick {
                render_err = Some(format!(
                    "final render divergence after entry {idx}: expected tick {}, got {}",
                    entry.end_tick,
                    render_world.sim_tick()
                ));
                break;
            }
            completed += 1;
        }

        if let Some(error) = render_err {
            sink.take_encoder().abort();
            return StageSessionResponse::err("finish", format!("final render failed: {error}"));
        }

        let mut outcome = match render_world.drain_and_finish(
            &mut sink,
            &replay_narrator,
            completed,
            total_entries,
            None,
        ) {
            Ok(o) => o,
            Err(error) => {
                sink.take_encoder().abort();
                return StageSessionResponse::err("finish", error);
            }
        };
        let encoder = sink.take_encoder();
        if !outcome.result.ok {
            encoder.abort();
            let msg = outcome
                .result
                .failure
                .as_ref()
                .map(|f| f.message.clone())
                .unwrap_or_else(|| "final render drain failed".into());
            return StageSessionResponse::err("finish", msg);
        }

        let audio_wav = if outcome.timeline.has_audio() {
            let wav_path = resolved.temp_dir.path().join("narration-mix.wav");
            if let Err(error) =
                outcome
                    .timeline
                    .write_mixed_wav(&wav_path, outcome.result.total_frames, fps)
            {
                encoder.abort();
                return StageSessionResponse::err("finish", error);
            }
            Some(wav_path)
        } else {
            None
        };

        if let Err(error) = encoder.finish(audio_wav.as_deref(), &resolved.final_path, overwrite) {
            return StageSessionResponse::err("finish", error);
        }
        outcome.result.output_path = Some(resolved.final_path.display().to_string());

        let saved_script_path = if let Some((dest_path, json)) = script_export {
            if let Err(error) =
                encode::write_file_atomic_outside_git(&dest_path, json.as_bytes(), overwrite)
            {
                return StageSessionResponse::err(
                    "finish",
                    format!(
                        "MP4 rendered to {}, but failed writing exported script {}: {error}",
                        resolved.final_path.display(),
                        dest_path.display()
                    ),
                );
            }
            Some(dest_path.display().to_string())
        } else {
            None
        };

        let mut resp = StageSessionResponse::ok("finish");
        resp.film_result = Some(outcome.result);
        resp.saved_script_path = saved_script_path;
        resp.sim_tick = Some(session.world.sim_tick());
        resp.sim_seconds = Some(session.world.sim_tick() as f64 / SIM_HZ as f64);
        resp.video_seconds = Some(session.world.video_tick() as f64 / SIM_HZ as f64);
        resp.history_len = Some(session.history.len());
        resp.bookmarks = session.history.bookmarks().to_vec();
        resp
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackedLease {
    lease_id: u64,
    directive: String,
    status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum LeaseAlertKind {
    Expired,
    Ended(String),
    Disturbed(String),
    Status(String),
}

/// Observes per-tick lease transitions across a `cue` or `step` without
/// mutating simulation state.
///
/// Intentional replacements (`Direct`) and clears (`Clear`, even with
/// unnormalized whitespace) resync `prev` silently from the scenario's
/// canonical state, while pure-tick lease disappearances or ID fallbacks
/// (e.g. an individual crow lease expiring onto an underlying flock lease)
/// are captured immediately with their true `lease_id` and `directive`.
struct LeaseAlertTracker {
    prev: BTreeMap<String, TrackedLease>,
    events: BTreeMap<(u64, LeaseAlertKind), BTreeSet<String>>,
    /// First-observed posture/position context per `(lease_id, status, actor_id)`
    /// when a settled lease is disturbed so distinct disturbances report their
    /// own posture and position (e.g. `posture=flying` vs `posture=falling`).
    disturbed_context: BTreeMap<(u64, String, String), String>,
}

impl LeaseAlertTracker {
    fn new(pre_scene: &SceneState) -> Self {
        Self {
            prev: snapshot_live_leases(pre_scene),
            events: BTreeMap::new(),
            disturbed_context: BTreeMap::new(),
        }
    }

    fn sync_after_mutation(&mut self, scene: &SceneState) {
        self.prev = snapshot_live_leases(scene);
    }

    fn record_event(&mut self, lease_id: u64, kind: LeaseAlertKind, actor_id: &str) {
        self.events
            .entry((lease_id, kind))
            .or_default()
            .insert(actor_id.to_owned());
    }

    fn observe_scene(&mut self, scene: &SceneState) {
        let cur = snapshot_live_leases(scene);
        let prev = std::mem::replace(&mut self.prev, cur);
        for (actor_id, prev_lease) in &prev {
            match self.prev.get(actor_id) {
                Some(cur_lease) if cur_lease.lease_id == prev_lease.lease_id => {
                    if prev_lease.directive != "emote" {
                        if prev_lease.status == "arrived" && cur_lease.status != "arrived" {
                            if let Some(actor) = scene.actors.iter().find(|a| a.id == *actor_id) {
                                self.disturbed_context
                                    .entry((
                                        cur_lease.lease_id,
                                        cur_lease.status.clone(),
                                        actor_id.clone(),
                                    ))
                                    .or_insert_with(|| {
                                        format!(
                                            "posture={} at [{:.1},{:.1}]",
                                            actor.posture, actor.pos[0], actor.pos[1]
                                        )
                                    });
                            }
                            self.record_event(
                                cur_lease.lease_id,
                                LeaseAlertKind::Disturbed(cur_lease.status.clone()),
                                actor_id,
                            );
                        } else if prev_lease.status == "active"
                            && matches!(cur_lease.status.as_str(), "blocked" | "target_lost")
                        {
                            self.record_event(
                                cur_lease.lease_id,
                                LeaseAlertKind::Status(cur_lease.status.clone()),
                                actor_id,
                            );
                        }
                    }
                }
                _ => {
                    if let Some(comp_status) =
                        completed_lease_status(scene, actor_id, prev_lease.lease_id)
                    {
                        if comp_status == "expired" && prev_lease.directive != "emote" {
                            self.record_event(
                                prev_lease.lease_id,
                                LeaseAlertKind::Expired,
                                actor_id,
                            );
                        } else if matches!(
                            comp_status,
                            "blocked" | "target_lost" | "human_override"
                        ) {
                            self.record_event(
                                prev_lease.lease_id,
                                LeaseAlertKind::Ended(comp_status.to_owned()),
                                actor_id,
                            );
                        }
                    } else {
                        let actor_still_present = scene.actors.iter().any(|a| a.id == *actor_id);
                        if actor_still_present && prev_lease.directive != "emote" {
                            self.record_event(
                                prev_lease.lease_id,
                                LeaseAlertKind::Expired,
                                actor_id,
                            );
                        }
                    }
                }
            }
        }
    }

    fn low_ttl_alerts(post_scene: &SceneState) -> Vec<String> {
        let mut alerts = Vec::new();
        append_low_ttl_alerts(post_scene, &mut alerts);
        alerts.truncate(STAGE_SESSION_MAX_LEASE_ALERTS);
        alerts
    }

    fn finalize_alerts(&self, post_scene: &SceneState) -> Vec<String> {
        let ended_ids: BTreeSet<u64> = self
            .events
            .keys()
            .filter_map(|(id, kind)| {
                matches!(kind, LeaseAlertKind::Expired | LeaseAlertKind::Ended(_)).then_some(*id)
            })
            .collect();

        let mut terminal_alerts = Vec::new();
        let mut status_alerts = Vec::new();
        for ((lease_id, kind), actors) in &self.events {
            let actor_label = format_actor_group(actors);
            match kind {
                LeaseAlertKind::Expired => {
                    terminal_alerts.push(format!("{actor_label} lease #{lease_id} expired"));
                }
                LeaseAlertKind::Ended(reason) => {
                    terminal_alerts
                        .push(format!("{actor_label} lease #{lease_id} ended ({reason})"));
                }
                LeaseAlertKind::Disturbed(status) => {
                    if !ended_ids.contains(lease_id) {
                        let context = if actors.len() == 1 {
                            actors
                                .iter()
                                .next()
                                .and_then(|aid| {
                                    self.disturbed_context.get(&(
                                        *lease_id,
                                        status.clone(),
                                        aid.clone(),
                                    ))
                                })
                                .map(|ctx| format!(", {ctx}"))
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        status_alerts.push(format!(
                            "{actor_label} lease #{lease_id} disturbed (arrived -> {status}{context})"
                        ));
                    }
                }
                LeaseAlertKind::Status(status) => {
                    if !ended_ids.contains(lease_id) {
                        status_alerts.push(format!("{actor_label} lease #{lease_id} {status}"));
                    }
                }
            }
        }

        let mut alerts = terminal_alerts;
        alerts.extend(status_alerts);
        append_low_ttl_alerts(post_scene, &mut alerts);
        alerts.truncate(STAGE_SESSION_MAX_LEASE_ALERTS);
        alerts
    }
}

impl StageTickObserver for LeaseAlertTracker {
    fn observe_tick(&mut self, world: &StageWorld) {
        self.observe_scene(&world.scene_snapshot());
    }
}

struct CompositeObserver<'a, 'b> {
    tracker: &'a mut LeaseAlertTracker,
    strip: Option<&'a mut StripCollector<'b>>,
}

impl StageTickObserver for CompositeObserver<'_, '_> {
    fn observe_tick(&mut self, world: &StageWorld) {
        self.tracker.observe_tick(world);
        if let Some(strip) = self.strip.as_deref_mut() {
            strip.observe_tick(world);
        }
    }
}

fn completed_lease_status<'a>(
    scene: &'a SceneState,
    actor_id: &str,
    lease_id: u64,
) -> Option<&'a str> {
    scene
        .completed_leases
        .iter()
        .rev()
        .find(|c| c.lease_id == lease_id && actor_id_matches(actor_id, &c.actor))
        .map(|c| c.status.as_str())
}

fn snapshot_live_leases(scene: &SceneState) -> BTreeMap<String, TrackedLease> {
    let mut map = BTreeMap::new();
    for actor in &scene.actors {
        let Some(lease) = actor.lease.as_ref() else {
            continue;
        };
        // Terminal completed transfers (e.g. Spacewars `exit_ship`) retain
        // their actor-side lease record until TTL drain; treat them as already
        // finished rather than live leases.
        if completed_lease_status(scene, &actor.id, lease.lease_id).is_some() {
            continue;
        }
        map.insert(
            actor.id.clone(),
            TrackedLease {
                lease_id: lease.lease_id,
                directive: lease.directive.clone(),
                status: lease.status.clone(),
            },
        );
    }
    map
}

fn format_actor_group(actors: &BTreeSet<String>) -> String {
    let mut iter = actors.iter();
    let first = iter.next().map(String::as_str).unwrap_or("actor");
    let extra = actors.len().saturating_sub(1);
    if extra == 0 {
        first.to_owned()
    } else {
        format!("{first} (+{extra})")
    }
}

fn append_low_ttl_alerts(post_scene: &SceneState, alerts: &mut Vec<String>) {
    let mut low_groups: BTreeMap<u64, (BTreeSet<String>, u32)> = BTreeMap::new();
    for actor in &post_scene.actors {
        let Some(lease) = actor.lease.as_ref() else {
            continue;
        };
        if lease.directive == "emote" || lease.remaining_ms > STAGE_SESSION_LOW_LEASE_TTL_MS {
            continue;
        }
        if completed_lease_status(post_scene, &actor.id, lease.lease_id).is_some() {
            continue;
        }
        let entry = low_groups
            .entry(lease.lease_id)
            .or_insert_with(|| (BTreeSet::new(), lease.remaining_ms));
        entry.0.insert(actor.id.clone());
        entry.1 = entry.1.min(lease.remaining_ms);
    }
    for (lease_id, (actors, min_rem_ms)) in low_groups {
        let actor_label = format_actor_group(&actors);
        alerts.push(format!(
            "{actor_label} lease #{lease_id} low TTL ({min_rem_ms}ms left; renew with direct)"
        ));
    }
}

enum BoundedLine {
    Eof,
    Line(String),
    TooLong,
    InvalidUtf8(String),
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<BoundedLine> {
    let mut buf = Vec::new();
    let mut too_long = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            if buf.is_empty() && !too_long {
                return Ok(BoundedLine::Eof);
            }
            break;
        }
        if let Some(nl_pos) = available.iter().position(|&b| b == b'\n') {
            let chunk = &available[..=nl_pos];
            if !too_long {
                if buf.len() + chunk.len() > max_bytes {
                    too_long = true;
                } else {
                    buf.extend_from_slice(chunk);
                }
            }
            reader.consume(nl_pos + 1);
            break;
        }
        let len = available.len();
        if !too_long {
            if buf.len() + len > max_bytes {
                too_long = true;
            } else {
                buf.extend_from_slice(available);
            }
        }
        reader.consume(len);
    }
    if too_long {
        return Ok(BoundedLine::TooLong);
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok(BoundedLine::Line(text)),
        Err(error) => Ok(BoundedLine::InvalidUtf8(error.to_string())),
    }
}

/// Runs the interactive JSON-lines stage session loop over stdin/stdout.
pub(crate) fn run_stdio(
    tts_cfg: TtsConfig,
    force_no_narration: bool,
    default_film_dir: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut host = StageSessionHost::new(tts_cfg, force_no_narration, default_film_dir);
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut out = stdout.lock();

    loop {
        let line = match read_bounded_line(&mut reader, STAGE_SESSION_MAX_REQUEST_BYTES)? {
            BoundedLine::Eof => break,
            BoundedLine::TooLong => {
                let resp = StageSessionResponse::err(
                    "request",
                    format!(
                        "request line exceeded maximum size ({STAGE_SESSION_MAX_REQUEST_BYTES} bytes)"
                    ),
                );
                writeln!(out, "{}", resp.to_json_line()?)?;
                out.flush()?;
                continue;
            }
            BoundedLine::InvalidUtf8(error) => {
                let resp =
                    StageSessionResponse::err("request", format!("invalid UTF-8 input: {error}"));
                writeln!(out, "{}", resp.to_json_line()?)?;
                out.flush()?;
                continue;
            }
            BoundedLine::Line(text) => text,
        };

        if line.trim().is_empty() {
            continue;
        }

        let (resp, should_exit) = match StageSessionRequest::from_json_line(&line) {
            Ok(req) => host.handle_request(req),
            Err(error) => {
                let mut err_resp = StageSessionResponse::err("request", error.to_string());
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) {
                    err_resp.request_id = val.get("request_id").and_then(|v| v.as_u64());
                }
                (err_resp, false)
            }
        };
        writeln!(out, "{}", resp.to_json_line()?)?;
        out.flush()?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::{
        DirectorDirective, DirectorExitSide, DirectorGoal, DirectorTarget, SpeechBubbleStyle,
        StageNarrationConfig, StageWaitCondition,
    };
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingMockNarrator {
        calls: Arc<AtomicUsize>,
        samples_per_clip: usize,
        last: Option<&'static str>,
    }

    impl Narrator for CountingMockNarrator {
        fn synthesize(
            &mut self,
            _text: &str,
            voice: &str,
            _rate_wpm: u16,
            _clip_index: usize,
        ) -> Result<Vec<i16>, String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.last = if voice.starts_with("espeak:") {
                Some("espeak-ng")
            } else {
                Some("piper")
            };
            Ok(vec![300i16; self.samples_per_clip])
        }

        fn last_clip_backend(&self) -> Option<&'static str> {
            self.last
        }
    }

    #[test]
    fn interactive_step_bookmark_rewind_atomic_cue_and_snapshot_work_deterministically() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let mut host = StageSessionHost::new(TtsConfig::default(), false, None)
            .with_narrator_factory(move |_dir, _cfg, _enabled| {
                Ok(Box::new(CountingMockNarrator {
                    calls: Arc::clone(&calls_ref),
                    samples_per_clip: 11_025, // 0.5 s = 30 ticks
                    last: None,
                }))
            });

        let snap_dir = tempfile::tempdir().unwrap();
        let start_req = StageSessionRequest::Start(Box::new(StageSessionStartConfig {
            title: "Time Travel Test".into(),
            subtitle: None,
            scenario: "clock".into(),
            seed: 42,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 60.0,
            title_card_seconds: 0.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig {
                enabled: true,
                pad_seconds: 0.25,
                ..Default::default()
            },
            snapshot_dir: Some(snap_dir.path().display().to_string()),
            snapshot: true,
            request_id: Some(1),
        }));
        let (r_start, exit) = host.handle_request(start_req);
        assert!(r_start.ok, "start failed: {:?}", r_start.error);
        assert_eq!(r_start.request_id, Some(1));
        assert!(!exit);
        assert_eq!(r_start.sim_tick, Some(0));
        let snap0 = PathBuf::from(r_start.snapshot_path.unwrap());
        assert!(snap0.is_file());
        assert!(fs::read(&snap0).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));

        // Trigger duck + step until duck appears.
        let (r_trig, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Trigger {
                event: engine_common::ClockEventKind::Duck,
                crow_count: None,
                flat_stage: Some(true),
                entry_side: Some(DirectorExitSide::Left),
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_trig.ok, "trigger failed: {:?}", r_trig.error);

        let (r_step1, _) = host.handle_request(StageSessionRequest::Step {
            ticks: None,
            seconds: None,
            until: Some(Box::new(StageWaitCondition {
                actor_present: Some("clock.duck".into()),
                ..Default::default()
            })),
            timeout_seconds: Some(3.0),
            label: Some("duck appears".into()),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_step1.ok);
        assert_eq!(r_step1.condition_matched, Some(true));
        let duck_tick = r_step1.sim_tick.unwrap();

        // Save bookmark right before directing the duck.
        let (r_bm, _) = host.handle_request(StageSessionRequest::Bookmark {
            name: "duck_entered".into(),
            request_id: None,
        });
        assert!(r_bm.ok);

        // Step 60 ticks and record exact duck position at tick `duck_tick + 60`.
        let (r_step2, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(60),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_step2.ok);
        assert_eq!(r_step2.sim_tick, Some(duck_tick + 60));
        let duck_pos_take1 = r_step2
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap()
            .pos;

        // Cue a voiced blocking say (synthesizes 1 clip) + direct.
        let (r_say, _) = host.handle_request(StageSessionRequest::Cue {
            beat: None,
            beats: vec![
                StageBeat::Direct {
                    actor: "clock.duck".into(),
                    goal: DirectorGoal::new(
                        DirectorDirective::GoTo,
                        DirectorTarget::Floor { x: 4.0 },
                        5000,
                    ),
                    save_lease_as: Some("walk_right".into()),
                },
                StageBeat::Say {
                    actor: "clock.duck".into(),
                    text: "Take one!".into(),
                    ttl_ms: 4000,
                    style: SpeechBubbleStyle::Speech,
                    voice: Some("espeak:en-us+f3".into()),
                    rate_wpm: None,
                    wait: true,
                    hold_seconds: None,
                },
            ],
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_say.ok, "say cue failed: {:?}", r_say.error);
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // Atomic rollback test: a cue batch whose 2nd beat references a missing
        // actor must NOT keep the 1st beat's step/mutation!
        let pre_fail_tick = r_say.sim_tick.unwrap();
        let pre_fail_len = r_say.history_len.unwrap();
        let (r_bad, _) = host.handle_request(StageSessionRequest::Cue {
            beat: None,
            beats: vec![
                StageBeat::Hold { seconds: 0.5 },
                StageBeat::Say {
                    actor: "clock.crow:0".into(),
                    text: "No crow here!".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Speech,
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
            ],
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(!r_bad.ok);
        assert_eq!(r_bad.sim_tick, Some(pre_fail_tick));
        assert_eq!(r_bad.history_len, Some(pre_fail_len));

        // Rewind to bookmark "duck_entered", step 60 ticks again, and verify
        // BIT-FOR-BIT identical duck position AND that lease alias "walk_right" is gone!
        let (r_rw, _) = host.handle_request(StageSessionRequest::Rewind {
            back_ticks: None,
            back_seconds: None,
            to_tick: None,
            to_seconds: None,
            to_bookmark: Some("duck_entered".into()),
            undo_entries: None,
            snapshot: true,
            request_id: None,
        });
        assert!(r_rw.ok, "rewind failed: {:?}", r_rw.error);
        assert_eq!(r_rw.sim_tick, Some(duck_tick));
        assert!(!r_rw.leases.contains_key("walk_right"));
        assert!(Path::new(r_rw.snapshot_path.as_deref().unwrap()).is_file());

        let (r_step2_again, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(60),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_step2_again.ok);
        let duck_pos_take2 = r_step2_again
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap()
            .pos;
        assert_eq!(
            duck_pos_take1, duck_pos_take2,
            "rewound replay must match Take 1 bit-for-bit"
        );

        // Re-running the exact same voiced line hits CachingNarrator (0 new TTS calls!).
        let (r_say_cached, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Take one!".into(),
                ttl_ms: 4000,
                style: SpeechBubbleStyle::Speech,
                voice: Some("espeak:en-us+f3".into()),
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_say_cached.ok);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "rewound identical line must reuse cached PCM without re-synthesizing"
        );

        // Non-fatal `step(until=...)` timeout returns ok=true + condition_matched=false + diagnostic.
        let (r_timeout, _) = host.handle_request(StageSessionRequest::Step {
            ticks: None,
            seconds: None,
            until: Some(Box::new(StageWaitCondition {
                actor_present: Some("clock.crow:0".into()),
                ..Default::default()
            })),
            timeout_seconds: Some(0.2),
            label: Some("no crow".into()),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_timeout.ok);
        assert_eq!(r_timeout.condition_matched, Some(false));
        assert!(
            r_timeout
                .diagnostic
                .as_deref()
                .unwrap()
                .contains("not matched")
        );

        // If ffmpeg is present on PATH, verify full Finish MP4 + exported script
        // end-to-end (reusing cached TTS with zero extra synthesis calls!).
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            let out_dir = tempfile::tempdir().unwrap();
            let mp4_path = out_dir.path().join("take2.mp4");
            let script_path = out_dir.path().join("take2.play.json");
            let (r_finish, _) = host.handle_request(StageSessionRequest::Finish {
                output: Some(mp4_path.display().to_string()),
                film_dir: None,
                overwrite: false,
                save_script: Some(script_path.display().to_string()),
                request_id: None,
            });
            assert!(r_finish.ok, "finish failed: {:?}", r_finish.error);
            assert_eq!(
                calls.load(Ordering::Relaxed),
                1,
                "finish must reuse cached TTS audio without re-synthesizing"
            );
            let film = r_finish.film_result.as_ref().unwrap();
            assert!(film.ok);
            assert!(film.narrated);
            assert_eq!(film.narration_backend.as_deref(), Some("espeak-ng"));
            assert!(mp4_path.is_file());
            assert!(fs::metadata(&mp4_path).unwrap().len() > 1000);
            let saved_script =
                StagePlayScript::from_json(&fs::read_to_string(&script_path).unwrap())
                    .expect("exported stage script must validate cleanly");
            assert_eq!(saved_script.title, "Time Travel Test");
        }

        // Close exits cleanly and echoes request_id.
        let (r_close, should_exit) = host.handle_request(StageSessionRequest::Close {
            request_id: Some(99),
        });
        assert!(r_close.ok);
        assert_eq!(r_close.request_id, Some(99));
        assert!(should_exit);
    }

    struct DynamicMockNarrator {
        samples_per_clip: Arc<AtomicUsize>,
    }

    impl Narrator for DynamicMockNarrator {
        fn synthesize(
            &mut self,
            _text: &str,
            _voice: &str,
            _rate_wpm: u16,
            _clip_index: usize,
        ) -> Result<Vec<i16>, String> {
            Ok(vec![200i16; self.samples_per_clip.load(Ordering::Relaxed)])
        }

        fn last_clip_backend(&self) -> Option<&'static str> {
            Some("espeak-ng")
        }
    }

    fn test_start_config(
        snapshot_dir: Option<&Path>,
        max_duration_seconds: f32,
    ) -> StageSessionStartConfig {
        StageSessionStartConfig {
            title: "Regression Test".into(),
            subtitle: None,
            scenario: "clock".into(),
            seed: 42,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds,
            title_card_seconds: 0.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig {
                enabled: true,
                pad_seconds: 0.0,
                ..Default::default()
            },
            snapshot_dir: snapshot_dir.map(|p| p.display().to_string()),
            snapshot: false,
            request_id: None,
        }
    }

    #[test]
    fn finish_rejects_script_output_collision_and_private_dir_outputs() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (r_start, _) = host.handle_request(StageSessionRequest::Start(Box::new(
            test_start_config(None, 30.0),
        )));
        assert!(r_start.ok, "{:?}", r_start.error);

        let (r_step, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(5),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_step.ok);

        let out_dir = tempfile::tempdir().unwrap();
        let colliding = out_dir.path().join("same.mp4");
        let (r_same, _) = host.handle_request(StageSessionRequest::Finish {
            output: Some(colliding.display().to_string()),
            film_dir: None,
            overwrite: true,
            save_script: Some(colliding.display().to_string()),
            request_id: None,
        });
        assert!(!r_same.ok);
        assert!(
            r_same
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("must differ from MP4 output path"),
            "unexpected error: {:?}",
            r_same.error
        );

        let private_dir = host
            .active
            .as_ref()
            .unwrap()
            .private_dir
            .path()
            .to_path_buf();
        let (r_priv_mp4, _) = host.handle_request(StageSessionRequest::Finish {
            output: Some(private_dir.join("leak.mp4").display().to_string()),
            film_dir: None,
            overwrite: true,
            save_script: None,
            request_id: None,
        });
        assert!(
            !r_priv_mp4.ok,
            "finish must reject MP4 inside private session dir"
        );

        let (r_priv_script, _) = host.handle_request(StageSessionRequest::Finish {
            output: Some(out_dir.path().join("ok.mp4").display().to_string()),
            film_dir: None,
            overwrite: true,
            save_script: Some(private_dir.join("leak.json").display().to_string()),
            request_id: None,
        });
        assert!(
            !r_priv_script.ok,
            "finish must reject save_script inside private session dir"
        );
    }

    #[test]
    fn snapshot_failure_after_mutation_reports_ok_with_snapshot_error() {
        let snap_dir = tempfile::tempdir().unwrap();
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (r_start, _) = host.handle_request(StageSessionRequest::Start(Box::new(
            test_start_config(Some(snap_dir.path()), 30.0),
        )));
        assert!(r_start.ok, "{:?}", r_start.error);

        // Turning snapshot_dir into a Git repo after startup must block PNG writes
        // while keeping the committed step truthful (`ok = true` + `snapshot_error`).
        fs::create_dir(snap_dir.path().join(".git")).unwrap();
        let (r_step, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(7),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: true,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(
            r_step.ok,
            "committed step must report ok=true: {:?}",
            r_step.error
        );
        assert_eq!(r_step.sim_tick, Some(7));
        assert!(r_step.snapshot_path.is_none());
        assert!(
            r_step.snapshot_error.is_some(),
            "failed post-mutation snapshot must report snapshot_error"
        );
    }

    #[test]
    fn brain_file_deletion_mid_session_preserves_deterministic_rewind() {
        let brain_dir = tempfile::tempdir().unwrap();
        let entry = engine_agent::creature_brains::CreatureBrainEntry::new(
            "pinned-duck",
            engine_agent::creature_brains::CreatureBrainOrigin {
                name: "Pinned Duck".into(),
                task: engine_common::CreatureTask::ClockDuck,
                source_run_id: None,
                generation: Some(1),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random(77, 0),
        )
        .unwrap();
        let brain_path =
            engine_agent::creature_brains::save_compressed(brain_dir.path(), &entry, false)
                .unwrap();

        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let mut cfg = test_start_config(None, 30.0);
        cfg.initial_brains
            .push(spacewars_control::StageBrainBinding {
                actor: "clock.duck".into(),
                brain: brain_path.display().to_string(),
            });
        let (r_start, _) = host.handle_request(StageSessionRequest::Start(Box::new(cfg)));
        assert!(r_start.ok, "start failed: {:?}", r_start.error);

        let (r_trig, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Trigger {
                event: engine_common::ClockEventKind::Duck,
                crow_count: None,
                flat_stage: Some(true),
                entry_side: Some(DirectorExitSide::Left),
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_trig.ok);

        let (r_enter, _) = host.handle_request(StageSessionRequest::Step {
            ticks: None,
            seconds: None,
            until: Some(Box::new(StageWaitCondition {
                actor_present: Some("clock.duck".into()),
                ..Default::default()
            })),
            timeout_seconds: Some(3.0),
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_enter.ok && r_enter.condition_matched == Some(true));

        let (r_bm, _) = host.handle_request(StageSessionRequest::Bookmark {
            name: "before_delete".into(),
            request_id: None,
        });
        assert!(r_bm.ok);

        let (r_take1, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(45),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_take1.ok);
        let pos1 = r_take1
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap()
            .pos;

        // Delete the brain file on disk mid-session; pinned in-memory C3 brain must keep rewind deterministic.
        fs::remove_file(&brain_path).unwrap();

        let (r_rw, _) = host.handle_request(StageSessionRequest::Rewind {
            back_ticks: None,
            back_seconds: None,
            to_tick: None,
            to_seconds: None,
            to_bookmark: Some("before_delete".into()),
            undo_entries: None,
            snapshot: false,
            request_id: None,
        });
        assert!(
            r_rw.ok,
            "rewind after brain deletion failed: {:?}",
            r_rw.error
        );

        let (r_take2, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(45),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_take2.ok);
        let pos2 = r_take2
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap()
            .pos;
        assert_eq!(pos1, pos2);
    }

    #[test]
    fn rewind_uses_pinned_audio_after_cache_eviction_and_rejects_oversized_nonblocking_audio() {
        let samples = Arc::new(AtomicUsize::new(11_025)); // 0.5 s = 30 ticks
        let samples_ref = Arc::clone(&samples);
        let mut host = StageSessionHost::new(TtsConfig::default(), false, None)
            .with_narrator_factory(move |_dir, _cfg, _enabled| {
                Ok(Box::new(DynamicMockNarrator {
                    samples_per_clip: Arc::clone(&samples_ref),
                }))
            });

        let (r_start, _) = host.handle_request(StageSessionRequest::Start(Box::new(
            test_start_config(None, 20.0),
        )));
        assert!(r_start.ok, "{:?}", r_start.error);

        // Clip 0: blocking 30-tick caption.
        let (r_c0, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Caption {
                text: "Anchor clip 0".into(),
                voice: None,
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_c0.ok, "{:?}", r_c0.error);
        let tick_after_0 = r_c0.sim_tick.unwrap();
        assert_eq!(tick_after_0, 30);

        let (r_bm, _) = host.handle_request(StageSessionRequest::Bookmark {
            name: "after_c0".into(),
            request_id: None,
        });
        assert!(r_bm.ok);

        // Non-blocking audio exceeding max_duration_seconds (20 s) must fail immediately.
        samples.store(22_050 * 25, Ordering::Relaxed);
        let (r_over, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Caption {
                text: "Way too long".into(),
                voice: None,
                rate_wpm: None,
                wait: false,
                hold_seconds: None,
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(!r_over.ok);
        assert!(
            r_over
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("max_duration_seconds"),
            "unexpected error: {:?}",
            r_over.error
        );
        assert_eq!(r_over.history_len, Some(1));

        // Cue 265 short unique clips (0.02 s each) so CachingNarrator's 256-entry LRU evicts clip 0.
        samples.store(441, Ordering::Relaxed);
        for i in 1..=265 {
            let (r_ci, _) = host.handle_request(StageSessionRequest::Cue {
                beat: Some(StageBeat::Caption {
                    text: format!("Filler clip {i}"),
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                }),
                beats: Vec::new(),
                snapshot: false,
                snapshot_strip: None,
                request_id: None,
            });
            assert!(r_ci.ok, "filler {i} failed: {:?}", r_ci.error);
        }

        // Now change mock narrator duration to 2.0 s (120 ticks) and rewind to after_c0.
        // PinnedClip on entry 0 must replay at 30 ticks without calling the narrator.
        samples.store(44_100, Ordering::Relaxed);
        let (r_rw, _) = host.handle_request(StageSessionRequest::Rewind {
            back_ticks: None,
            back_seconds: None,
            to_tick: None,
            to_seconds: None,
            to_bookmark: Some("after_c0".into()),
            undo_entries: None,
            snapshot: false,
            request_id: None,
        });
        assert!(r_rw.ok, "rewind failed: {:?}", r_rw.error);
        assert_eq!(r_rw.sim_tick, Some(tick_after_0));
    }

    #[test]
    fn flock_lease_summary_reports_live_status() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (r_start, _) = host.handle_request(StageSessionRequest::Start(Box::new(
            test_start_config(None, 30.0),
        )));
        assert!(r_start.ok);

        let (r_trig, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Trigger {
                event: engine_common::ClockEventKind::Crow,
                crow_count: Some(2),
                flat_stage: None,
                entry_side: None,
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_trig.ok, "{:?}", r_trig.error);

        let (r_enter, _) = host.handle_request(StageSessionRequest::Step {
            ticks: None,
            seconds: None,
            until: Some(Box::new(StageWaitCondition {
                actor_present: Some("clock.crow:0".into()),
                ..Default::default()
            })),
            timeout_seconds: Some(3.0),
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_enter.ok && r_enter.condition_matched == Some(true));

        let (r_dir, _) = host.handle_request(StageSessionRequest::Cue {
            beat: Some(StageBeat::Direct {
                actor: "clock.crow".into(),
                goal: DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: 2.0 },
                    5000,
                ),
                save_lease_as: Some("flock_fly".into()),
            }),
            beats: Vec::new(),
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_dir.ok, "{:?}", r_dir.error);

        let (r_step, _) = host.handle_request(StageSessionRequest::Step {
            ticks: Some(5),
            seconds: None,
            until: None,
            timeout_seconds: None,
            label: None,
            snapshot: false,
            snapshot_strip: None,
            request_id: None,
        });
        assert!(r_step.ok);
        let summary = r_step
            .leases
            .get("flock_fly")
            .expect("flock_fly lease summary present");
        assert!(
            matches!(
                summary.status.as_deref(),
                Some("active" | "arrived" | "blocked")
            ),
            "flock lease summary must resolve live status from clock.crow:N members, got {:?}",
            summary.status
        );
    }

    #[test]
    fn read_bounded_line_handles_invalid_utf8_and_propagates_io_errors() {
        let mut cursor = io::Cursor::new(b"\xff\xfe\n{\"op\":\"state\"}\n".as_slice());
        assert!(matches!(
            read_bounded_line(&mut cursor, 1024).unwrap(),
            BoundedLine::InvalidUtf8(_)
        ));
        match read_bounded_line(&mut cursor, 1024).unwrap() {
            BoundedLine::Line(text) => assert_eq!(text, "{\"op\":\"state\"}\n"),
            _ => panic!("expected valid JSON line after invalid UTF-8 line"),
        }
        assert!(matches!(
            read_bounded_line(&mut cursor, 1024).unwrap(),
            BoundedLine::Eof
        ));

        struct BrokenReader;
        impl io::Read for BrokenReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            }
        }
        impl BufRead for BrokenReader {
            fn fill_buf(&mut self) -> io::Result<&[u8]> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            }
            fn consume(&mut self, _amt: usize) {}
        }
        let err = read_bounded_line(&mut BrokenReader, 1024)
            .err()
            .expect("I/O error must propagate");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn published_example_cues_execute_and_match_duck_arrival() {
        let guide = StageSessionRequest::schema_guide();
        let cues = guide["example_cues"]
            .as_array()
            .expect("schema guide must include example_cues array");
        assert_eq!(cues.len(), 3);

        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let mut last_resp = None;
        for (idx, cue) in cues.iter().enumerate() {
            let mut req_val = cue.clone();
            // Avoid writing PNGs during the unit test while keeping the exact published beats/targets.
            if let Some(obj) = req_val.as_object_mut() {
                obj.insert("snapshot".into(), serde_json::json!(false));
            }
            let req = StageSessionRequest::from_json_line(&req_val.to_string())
                .unwrap_or_else(|e| panic!("example_cues[{idx}] failed to parse: {e}"));
            let (resp, should_exit) = host.handle_request(req);
            assert!(!should_exit);
            assert!(resp.ok, "example_cues[{idx}] failed: {:?}", resp.error);
            last_resp = Some(resp);
        }
        let step_resp = last_resp.unwrap();
        assert_eq!(
            step_resp.condition_matched,
            Some(true),
            "published example_cues step must match duck_mark arrival"
        );
        let duck_lease = step_resp
            .leases
            .get("duck_mark")
            .expect("duck_mark lease summary present");
        assert_eq!(duck_lease.status.as_deref(), Some("arrived"));
        let (close_resp, should_exit) =
            host.handle_request(StageSessionRequest::Close { request_id: None });
        assert!(close_resp.ok && should_exit);
    }

    #[test]
    fn interactive_camera_focus_follow_and_rewind_are_deterministic() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Camera Test","scenario":"clock","seed":42,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        assert!(start.camera.is_none(), "resting wide camera omits summary");

        // Trigger duck + step until duck appears.
        let (trig, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"}}"#,
            )
            .unwrap(),
        );
        assert!(trig.ok, "{:?}", trig.error);
        let (arr, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.duck"},"timeout_seconds":6.0}"#,
            )
            .unwrap(),
        );
        assert!(arr.ok && arr.condition_matched == Some(true));

        // Bookmark before camera cue.
        let (bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"pre_cam"}"#).unwrap(),
        );
        assert!(bm.ok);

        // Apply camera follow on duck with smooth ease, then step 1.0s.
        let (cam_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"follow","target":"actor(clock.duck)","zoom":2.2,"ease_seconds":0.5}}"#,
            )
            .unwrap(),
        );
        assert!(cam_cue.ok, "{:?}", cam_cue.error);
        assert!(cam_cue.camera.as_ref().unwrap().easing);

        let (stepped, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":1.0}"#).unwrap(),
        );
        assert!(stepped.ok);
        let cam_after = stepped.camera.clone().expect("camera summary present");
        assert!(!cam_after.easing);
        assert!((cam_after.zoom - 2.2).abs() < 0.05);
        assert_eq!(cam_after.target_found, Some(true));

        // Rewind to pre_cam restores resting wide camera (summary = None).
        let (rw, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"rewind","to_bookmark":"pre_cam"}"#)
                .unwrap(),
        );
        assert!(rw.ok, "{:?}", rw.error);
        assert!(
            rw.camera.is_none(),
            "rewind must restore resting wide camera"
        );

        // Re-applying the exact same camera beat + step reproduces identical camera summary.
        let (cam_cue2, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"follow","target":"actor(clock.duck)","zoom":2.2,"ease_seconds":0.5}}"#,
            )
            .unwrap(),
        );
        assert!(cam_cue2.ok);
        let (stepped2, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":1.0}"#).unwrap(),
        );
        assert!(stepped2.ok);
        assert_eq!(stepped2.camera, Some(cam_after));

        // Ease back to wide returns camera summary to None cleanly.
        let (wide_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"wide","ease_seconds":0.25}}"#,
            )
            .unwrap(),
        );
        assert!(wide_cue.ok);
        let (wide_done, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":0.5}"#).unwrap(),
        );
        assert!(wide_done.ok);
        assert!(wide_done.camera.is_none());

        // Atomic rollback: invalid camera focus on nonexistent actor leaves prior state untouched.
        let (bad_focus, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(clock.crow:3)","zoom":2.0}}"#,
            )
            .unwrap(),
        );
        assert!(!bad_focus.ok);
        let (state_after, _) =
            host.handle_request(StageSessionRequest::from_json_line(r#"{"op":"state"}"#).unwrap());
        assert!(state_after.ok && state_after.camera.is_none());

        // Pixel-level snapshot check: wide vs 2.2x hard cut on speaking duck renders distinct PNGs.
        let (say_wide, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"say","actor":"clock.duck","text":"Close-up time!"},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(say_wide.ok, "{:?}", say_wide.error);
        let wide_png = fs::read(say_wide.snapshot_path.as_deref().unwrap()).unwrap();

        let (cut_zoom, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(clock.duck)","zoom":2.2,"ease_seconds":0.0},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(cut_zoom.ok, "{:?}", cut_zoom.error);
        let zoom_png = fs::read(cut_zoom.snapshot_path.as_deref().unwrap()).unwrap();
        assert!(wide_png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(zoom_png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_ne!(
            wide_png, zoom_png,
            "2.2x camera zoom snapshot must visually differ from wide framing"
        );
    }

    #[test]
    fn spacewars_camera_culls_around_override_and_transitions_both_panes_smoothly() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Spacewars Cam","scenario":"spacewars","seed":42,"width":640,"height":360,"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        let base_png = fs::read(start.snapshot_path.as_deref().unwrap()).unwrap();

        // B2: `wide` while already resting wide must be an exact pixel no-op on both panes.
        let (wide_noop, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"wide","ease_seconds":0.5},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(wide_noop.ok, "{:?}", wide_noop.error);
        assert!(wide_noop.camera.is_none());
        let wide_noop_png = fs::read(wide_noop.snapshot_path.as_deref().unwrap()).unwrap();
        assert_eq!(
            base_png, wide_noop_png,
            "wide beat while already resting wide must not alter either pane"
        );

        // B2: Starting an eased Focus on distant ship 1 must NOT jump either pane on tick 0.
        let (ease_start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(spacewars.ship:1)","zoom":2.0,"ease_seconds":0.5},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(ease_start.ok, "{:?}", ease_start.error);
        let ease_start_png = fs::read(ease_start.snapshot_path.as_deref().unwrap()).unwrap();
        assert_eq!(
            base_png, ease_start_png,
            "starting an eased Focus must keep both Spacewars panes identical on the cue tick"
        );

        // B1: Hard cut to distant ship 1 must render terrain/world geometry in pane 0
        // (not culled away around ship 0!) AND update pane 0's minimap footprint.
        let (cut_ship1, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(spacewars.ship:1)","zoom":1.0,"ease_seconds":0.0}}"#,
            )
            .unwrap(),
        );
        assert!(cut_ship1.ok, "{:?}", cut_ship1.error);
        {
            let active = host.active.as_ref().unwrap();
            let vp = crate::render::Viewport::new(640.0, 360.0);
            let native_frames = active.world.scenario().render_frames(vp);
            let transform = active.world.camera_transform().expect("active transform");
            let apply =
                |pane_idx: usize, base: engine_common::Camera2, pane: crate::render::Viewport| {
                    transform.apply(pane_idx, base, pane)
                };
            let focused_frames = active
                .world
                .scenario()
                .render_frames_with_camera(vp, Some(&apply));

            // Ship 1 starts far away from ship 0; pane 0 now frames ship 1 and must
            // contain rich world geometry (planet/terrain layers), matching pane 1's
            // framing of ship 1 closely in primitive count rather than an empty void!
            let pane0_prims: usize = focused_frames[0]
                .layers
                .iter()
                .map(|layer| layer.primitives.len())
                .sum();
            let pane1_prims: usize = focused_frames[1]
                .layers
                .iter()
                .map(|layer| layer.primitives.len())
                .sum();
            assert!(
                pane0_prims >= pane1_prims / 2 && pane0_prims > 20,
                "pane 0 framed on distant ship 1 lost culled geometry (pane0={pane0_prims}, pane1={pane1_prims})"
            );
            // Pane 0's minimap (frame index 2) must reflect the moved camera footprint.
            assert_ne!(
                native_frames[2].layers, focused_frames[2].layers,
                "pane 0 minimap viewport rectangle must track the overridden camera"
            );
        }

        // B2: Interrupting a half-completed `wide` ease with a new eased `focus` must keep
        // BOTH panes pixel-identical on the interruption tick.
        let (ease_wide, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"wide","ease_seconds":0.5}}"#,
            )
            .unwrap(),
        );
        assert!(ease_wide.ok);
        let (half_step, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":15,"snapshot":true}"#)
                .unwrap(),
        );
        assert!(half_step.ok);
        let mid_wide_png = fs::read(half_step.snapshot_path.as_deref().unwrap()).unwrap();

        let (interrupt, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(spacewars.ship:0)","zoom":1.6,"ease_seconds":0.5},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(interrupt.ok, "{:?}", interrupt.error);
        let interrupt_png = fs::read(interrupt.snapshot_path.as_deref().unwrap()).unwrap();
        assert_eq!(
            mid_wide_png, interrupt_png,
            "interrupting a mid-way wide ease must not jump either Spacewars pane on the cue tick"
        );
    }

    #[test]
    fn spacewars_classic_camera_updates_minimap_and_rewinds_pixel_deterministically() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Classic Cam","scenario":"spacewars-classic","seed":7,"width":640,"height":360,"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        let base_png = fs::read(start.snapshot_path.as_deref().unwrap()).unwrap();

        let (bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"t0"}"#).unwrap(),
        );
        assert!(bm.ok);

        // Hard cut on ship 1 updates pane 0's minimap view rectangle AND produces valid JSON
        // even for extreme finite coordinates.
        let (cut, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"actor(spacewars.ship:1)","zoom":2.0,"ease_seconds":0.0},"snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(cut.ok, "{:?}", cut.error);
        let cut_png = fs::read(cut.snapshot_path.as_deref().unwrap()).unwrap();
        assert_ne!(base_png, cut_png);
        {
            let active = host.active.as_ref().unwrap();
            let vp = crate::render::Viewport::new(640.0, 360.0);
            let native_frames = active.world.scenario().render_frames(vp);
            let transform = active.world.camera_transform().expect("active transform");
            let apply =
                |pane_idx: usize, base: engine_common::Camera2, pane: crate::render::Viewport| {
                    transform.apply(pane_idx, base, pane)
                };
            let focused_frames = active
                .world
                .scenario()
                .render_frames_with_camera(vp, Some(&apply));
            // Classic overview frames live at indices 2 and 3.
            assert_ne!(
                native_frames[2].layers, focused_frames[2].layers,
                "spacewars-classic pane 0 overview rectangle must track overridden camera"
            );
        }

        // Step a few ticks, rewind to t0, and verify exact pixel equality (overview_cache_period=1).
        let (stepped, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":3,"snapshot":true}"#)
                .unwrap(),
        );
        assert!(stepped.ok);
        let (rw, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"rewind","to_bookmark":"t0","snapshot":true}"#,
            )
            .unwrap(),
        );
        assert!(rw.ok, "{:?}", rw.error);
        let rw_png = fs::read(rw.snapshot_path.as_deref().unwrap()).unwrap();
        assert_eq!(
            base_png, rw_png,
            "spacewars-classic snapshot after rewind must match initial frame pixel-for-pixel"
        );

        // N5: Extreme finite point target serializes without JSON null and round-trips cleanly.
        let (extreme, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"camera","mode":"focus","target":"point(2e38, 0)","zoom":2.0,"ease_seconds":0.0}}"#,
            )
            .unwrap(),
        );
        assert!(extreme.ok, "{:?}", extreme.error);
        let line = extreme.to_json_line().unwrap();
        let decoded: StageSessionResponse = serde_json::from_str(&line).unwrap();
        assert_eq!(decoded.camera, extreme.camera);
        let cam = decoded.camera.unwrap();
        assert!(cam.center[0].is_finite() && cam.center[1].is_finite());
    }

    #[test]
    fn interactive_sfx_overlays_blocks_rewinds_and_works_without_narration() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"SFX Test","scenario":"clock","seed":42,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        assert_eq!(start.audio_drain_seconds, Some(0.0));

        // Non-blocking SFX inside parallel advances sim_tick by 0, but raises audio_drain_seconds.
        let (par, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"parallel","beats":[{"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"},{"type":"sfx","sound":"thunder","volume":1.0,"pitch":0.9}]}}"#,
            )
            .unwrap(),
        );
        assert!(par.ok, "{:?}", par.error);
        assert_eq!(par.sim_tick, Some(0));
        assert!(
            par.audio_drain_seconds.unwrap() >= 1.5,
            "expected thunder drain >= 1.5s, got {:?}",
            par.audio_drain_seconds
        );

        let (bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"before_rimshot"}"#)
                .unwrap(),
        );
        assert!(bm.ok);

        // Blocking SFX (`wait: true`) advances sim_tick by exact clip duration (~0.78s = 47 ticks).
        let (rim, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"sfx","sound":"rimshot","volume":0.9,"wait":true}}"#,
            )
            .unwrap(),
        );
        assert!(rim.ok, "{:?}", rim.error);
        let rim_tick = rim.sim_tick.unwrap();
        assert!(
            (45..=50).contains(&rim_tick),
            "expected rimshot wait ~47 ticks, got {rim_tick}"
        );

        // Rewinding into the middle of blocking rimshot snaps cleanly to tick 0.
        let (snap_rw, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"rewind","to_tick":20}"#).unwrap(),
        );
        assert!(snap_rw.ok, "{:?}", snap_rw.error);
        assert_eq!(snap_rw.sim_tick, Some(0));
        assert_eq!(snap_rw.snapped_from_tick, Some(20));

        // Re-applying blocking rimshot reaches the exact same tick & audio drain watermark.
        let (rim2, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"sfx","sound":"rimshot","volume":0.9,"wait":true}}"#,
            )
            .unwrap(),
        );
        assert!(rim2.ok);
        assert_eq!(rim2.sim_tick, Some(rim_tick));
        assert_eq!(rim2.audio_drain_seconds, rim.audio_drain_seconds);

        // Even with narration disabled (force_no_narration = true), SFX produces real mixed audio!
        let active = host.active.as_ref().unwrap();
        assert!(active.world.has_audio());
    }

    #[test]
    fn rehearsal_ergonomics_strip_captures_mid_speech_bubbles_lease_alerts_and_active_audio() {
        let snap_dir = tempfile::tempdir().unwrap();
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let start_json = format!(
            r#"{{"op":"start","title":"Rehearsal Ergonomics","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"snapshot_dir":{:?},"clock":{{"time":"00:00:00"}}}}"#,
            snap_dir.path().display().to_string()
        );
        let (start, _) =
            host.handle_request(StageSessionRequest::from_json_line(&start_json).unwrap());
        assert!(start.ok, "{:?}", start.error);
        assert!(start.lease_alerts.is_empty());
        assert!(start.active_audio.is_empty());

        // Trigger duck + wait for arrival.
        let (trig, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"}}"#,
            )
            .unwrap(),
        );
        assert!(trig.ok);
        let (arr, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.duck"},"timeout_seconds":6.0}"#,
            )
            .unwrap(),
        );
        assert!(arr.ok && arr.condition_matched == Some(true));

        // 1. Lease health: give duck a short 4.0s TTL hold lease -> immediately shows
        //    `remaining_ms` in `leases` AND a low-TTL alert!
        let (short_dir, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"direct","actor":"clock.duck","goal":{"directive":"hold","ttl_ms":4000},"save_lease_as":"duck_hold"}}"#,
            )
            .unwrap(),
        );
        assert!(short_dir.ok, "{:?}", short_dir.error);
        let hold_summary = short_dir.leases.get("duck_hold").expect("duck_hold lease");
        assert!(
            hold_summary
                .remaining_ms
                .is_some_and(|ms| ms > 3000 && ms <= 4000),
            "expected remaining_ms ~4000, got {:?}",
            hold_summary.remaining_ms
        );
        assert!(
            short_dir
                .lease_alerts
                .iter()
                .any(|a| a.contains("clock.duck") && a.contains("low TTL")),
            "expected low-TTL alert, got {:?}",
            short_dir.lease_alerts
        );

        // 2. Multi-frame contact sheet (`snapshot_strip: 4`) on a zoomed blocking `say`
        //    captures a 2x2 PNG with mid-speech panels BEFORE the bubble clears,
        //    plus `active_audio` reports the trailing `thunder` SFX!
        let (strip_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"camera","mode":"focus","target":"actor(clock.duck)","zoom":2.0,"ease_seconds":0.4},
                    {"type":"say","actor":"clock.duck","text":"Mid-speech bubble check!","ttl_ms":1200,"wait":true},
                    {"type":"sfx","sound":"thunder","volume":1.0,"wait":false}
                ],"snapshot_strip":4}"#,
            )
            .unwrap(),
        );
        assert!(strip_cue.ok, "{:?}", strip_cue.error);
        assert_eq!(strip_cue.snapshot_strip_seconds.len(), 4);
        assert!(
            strip_cue
                .snapshot_strip_seconds
                .windows(2)
                .all(|w| w[0] <= w[1]),
            "strip timestamps must be chronological: {:?}",
            strip_cue.snapshot_strip_seconds
        );
        let strip_path = PathBuf::from(strip_cue.snapshot_path.as_deref().unwrap());
        assert!(strip_path.is_file());
        // Decode PNG header to verify exact 2x2 contact-sheet geometry (320*2 + 2 x 180*2 + 2).
        let decoder = png::Decoder::new(BufReader::new(fs::File::open(&strip_path).unwrap()));
        let reader = decoder.read_info().unwrap();
        assert_eq!(reader.info().width, 642);
        assert_eq!(reader.info().height, 362);

        // Active audio must list the trailing `thunder` SFX (~1.6s remaining)!
        assert!(
            strip_cue
                .active_audio
                .iter()
                .any(|a| a.kind == "sfx" && a.label == "thunder" && a.remaining_seconds >= 1.5),
            "expected active thunder SFX readout, got {:?}",
            strip_cue.active_audio
        );

        // 3. Stepping past the 4.0s hold lease expiration fires an `expired` lease alert
        //    and clears `active_audio` once thunder finishes.
        let (step_exp, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","seconds":3.5,"snapshot_strip":2}"#,
            )
            .unwrap(),
        );
        assert!(step_exp.ok, "{:?}", step_exp.error);
        assert!(
            step_exp
                .lease_alerts
                .iter()
                .any(|a| a.contains("clock.duck") && a.contains("expired")),
            "expected lease expiry alert, got {:?}",
            step_exp.lease_alerts
        );
        assert!(
            step_exp.active_audio.is_empty(),
            "active_audio must clear once thunder finishes, got {:?}",
            step_exp.active_audio
        );
        assert_eq!(step_exp.snapshot_strip_seconds.len(), 2);
        let strip2_path = PathBuf::from(step_exp.snapshot_path.as_deref().unwrap());
        let dec2 = png::Decoder::new(BufReader::new(fs::File::open(&strip2_path).unwrap()));
        let info2 = dec2.read_info().unwrap();
        assert_eq!(info2.info().width, 642);
        assert_eq!(info2.info().height, 180);

        // 4. Failed cue with `snapshot_strip` must roll back cleanly and write ZERO extra PNGs!
        let png_count_before = fs::read_dir(snap_dir.path()).unwrap().count();
        let (bad_strip, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[{"type":"hold","seconds":0.4},{"type":"say","actor":"clock.crow:3","text":"Missing!"}],"snapshot_strip":3}"#,
            )
            .unwrap(),
        );
        assert!(!bad_strip.ok);
        assert!(bad_strip.snapshot_path.is_none());
        let png_count_after = fs::read_dir(snap_dir.path()).unwrap().count();
        assert_eq!(
            png_count_before, png_count_after,
            "rolled-back cue with snapshot_strip must not leave orphaned PNG files"
        );
    }

    fn decode_rgb_png(path: &Path) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(BufReader::new(fs::File::open(path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        assert_eq!(info.color_type, png::ColorType::Rgb);
        (info.width, info.height, buf)
    }

    #[test]
    fn lease_alerts_handle_same_cue_expiry_replacement_flock_fallback_emotes_clears_and_dedup() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Lease Alerts Regression","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);

        // B1(1): Lease created and expired inside a single multi-beat cue.
        let (same_cue_exp, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.lamp:left","goal":{"directive":"hold","ttl_ms":500},"save_lease_as":"lamp_short"},
                    {"type":"hold","seconds":1.0}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(same_cue_exp.ok, "{:?}", same_cue_exp.error);
        let short_id = same_cue_exp.leases.get("lamp_short").unwrap().lease_id;
        assert!(
            same_cue_exp
                .lease_alerts
                .iter()
                .any(|a| a.contains(&format!("clock.lamp:left lease #{short_id} expired"))),
            "B1(1): same-cue expiry must report exact lease #{short_id}, got {:?}",
            same_cue_exp.lease_alerts
        );

        // B1(2): Replacing a 60s lease (#old) with a 500ms lease (#new) and holding 1s
        // must report #new expired, NOT #old!
        let (long_dir, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"direct","actor":"clock.lamp:left","goal":{"directive":"hold","ttl_ms":60000},"save_lease_as":"lamp_long"}}"#,
            )
            .unwrap(),
        );
        assert!(long_dir.ok, "{:?}", long_dir.error);
        let old_id = long_dir.leases.get("lamp_long").unwrap().lease_id;

        let (replace_and_exp, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.lamp:left","goal":{"directive":"hold","ttl_ms":500},"save_lease_as":"lamp_repl"},
                    {"type":"hold","seconds":1.0}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(replace_and_exp.ok, "{:?}", replace_and_exp.error);
        let new_id = replace_and_exp.leases.get("lamp_repl").unwrap().lease_id;
        assert_ne!(old_id, new_id);
        assert!(
            replace_and_exp
                .lease_alerts
                .iter()
                .any(|a| a.contains(&format!("clock.lamp:left lease #{new_id} expired"))),
            "B1(2): replacement expiry must report #{new_id}, got {:?}",
            replace_and_exp.lease_alerts
        );
        assert!(
            !replace_and_exp
                .lease_alerts
                .iter()
                .any(|a| a.contains(&format!("#{old_id}"))),
            "B1(2): replaced lease #{old_id} must NOT be reported expired, got {:?}",
            replace_and_exp.lease_alerts
        );

        // N2(2): Clearing an actor with leading/trailing whitespace must NOT emit
        // a false expiration alert!
        let (set_pad, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"direct","actor":"clock.lamp:left","goal":{"directive":"hold","ttl_ms":20000}}}"#,
            )
            .unwrap(),
        );
        assert!(set_pad.ok);
        let (clear_pad, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"clear","actor":" clock.lamp:left "}}"#,
            )
            .unwrap(),
        );
        assert!(clear_pad.ok, "{:?}", clear_pad.error);
        assert!(
            clear_pad.lease_alerts.is_empty(),
            "N2(2): whitespace-padded clear must emit zero alerts, got {:?}",
            clear_pad.lease_alerts
        );

        // Spawn duck and wait for it to settle so we can test N2(1) hop emote.
        let (trig_duck, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"}}"#,
            )
            .unwrap(),
        );
        assert!(trig_duck.ok);
        let (duck_in, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.duck"},"timeout_seconds":6.0}"#,
            )
            .unwrap(),
        );
        assert!(duck_in.ok && duck_in.condition_matched == Some(true));
        let (duck_settle, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":0.5}"#).unwrap(),
        );
        assert!(duck_settle.ok);

        // N2(1): Settled duck performing a `hop` emote must NOT emit `disturbed`!
        let (hop_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"emote","emote":"hop","ttl_ms":2000}},
                    {"type":"hold","seconds":0.4}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(hop_cue.ok, "{:?}", hop_cue.error);
        assert!(
            hop_cue.lease_alerts.is_empty(),
            "N2(1): ordinary hop emote must not emit disturbed/low-TTL alerts, got {:?}",
            hop_cue.lease_alerts
        );

        // Spawn 4 crows to verify B1(3) individual expiry onto flock lease AND N3 flock dedup.
        let (trig_crows, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"trigger","event":"crow","crow_count":4}}"#,
            )
            .unwrap(),
        );
        assert!(trig_crows.ok, "{:?}", trig_crows.error);
        let (crows_in, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.crow:3"},"timeout_seconds":6.0}"#,
            )
            .unwrap(),
        );
        assert!(crows_in.ok && crows_in.condition_matched == Some(true));

        // B1(3): Give flock a long 20s lease, then give clock.crow:0 a 200ms individual lease
        // and step 0.5s. Expiring clock.crow:0's individual lease uncovers the flock lease
        // underneath and MUST report clock.crow:0's individual lease expired!
        let (flock_dir, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"direct","actor":"clock.crow","goal":{"directive":"hold","ttl_ms":20000},"save_lease_as":"flock_base"}}"#,
            )
            .unwrap(),
        );
        assert!(flock_dir.ok, "{:?}", flock_dir.error);
        let flock_id = flock_dir.leases.get("flock_base").unwrap().lease_id;

        let (crow0_short, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.crow:0","goal":{"directive":"hold","ttl_ms":200},"save_lease_as":"crow0_solo"},
                    {"type":"hold","seconds":0.5}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(crow0_short.ok, "{:?}", crow0_short.error);
        let solo_id = crow0_short.leases.get("crow0_solo").unwrap().lease_id;
        assert_ne!(solo_id, flock_id);
        assert!(
            crow0_short
                .lease_alerts
                .iter()
                .any(|a| a.contains(&format!("clock.crow:0 lease #{solo_id} expired"))),
            "B1(3): expiring individual crow lease #{solo_id} over flock lease #{flock_id} must alert, got {:?}",
            crow0_short.lease_alerts
        );
        assert!(
            !crow0_short
                .lease_alerts
                .iter()
                .any(|a| a.contains(&format!("#{flock_id}"))),
            "B1(3): underlying flock lease #{flock_id} must not be reported expired, got {:?}",
            crow0_short.lease_alerts
        );

        // N3: 4-crow flock + duck + BOTH lamps with 1000ms TTL must deduplicate the 4 crows
        // into ONE aggregated alert so BOTH lamp warnings survive the 6-alert cap!
        let (many_low, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.crow","goal":{"directive":"hold","ttl_ms":1000},"save_lease_as":"flock_low"},
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"hold","ttl_ms":1000}},
                    {"type":"direct","actor":"clock.lamp:left","goal":{"directive":"hold","ttl_ms":1000}},
                    {"type":"direct","actor":"clock.lamp:right","goal":{"directive":"hold","ttl_ms":1000}}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(many_low.ok, "{:?}", many_low.error);
        let flock_low_id = many_low.leases.get("flock_low").unwrap().lease_id;
        assert_eq!(
            many_low
                .lease_alerts
                .iter()
                .filter(|a| a.contains(&format!("#{flock_low_id}")))
                .count(),
            1,
            "N3: 4-crow flock low-TTL warning must be deduplicated into 1 entry: {:?}",
            many_low.lease_alerts
        );
        assert!(
            many_low
                .lease_alerts
                .iter()
                .any(|a| a.contains("clock.crow:0 (+3)")),
            "N3: aggregated flock alert should summarize extra members: {:?}",
            many_low.lease_alerts
        );
        assert!(
            many_low
                .lease_alerts
                .iter()
                .any(|a| a.contains("clock.lamp:left"))
                && many_low
                    .lease_alerts
                    .iter()
                    .any(|a| a.contains("clock.lamp:right")),
            "N3: both lamp warnings must survive the cap: {:?}",
            many_low.lease_alerts
        );

        // Step past expiry: flock expiration must ALSO be deduplicated so both lamps appear!
        let (many_exp, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":1.5}"#).unwrap(),
        );
        assert!(many_exp.ok, "{:?}", many_exp.error);
        assert_eq!(
            many_exp
                .lease_alerts
                .iter()
                .filter(|a| a.contains(&format!("#{flock_low_id}")))
                .count(),
            1,
            "N3: 4-crow flock expiration must deduplicate into 1 entry: {:?}",
            many_exp.lease_alerts
        );
        assert!(
            many_exp
                .lease_alerts
                .iter()
                .any(|a| a.contains("clock.lamp:left") && a.contains("expired"))
                && many_exp
                    .lease_alerts
                    .iter()
                    .any(|a| a.contains("clock.lamp:right") && a.contains("expired")),
            "N3: both lamp expirations must survive the cap: {:?}",
            many_exp.lease_alerts
        );
    }

    #[test]
    fn spacewars_completed_exit_ship_omits_remaining_ms_and_renewal_alerts() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"N1 Exit Ship","scenario":"spacewars","seed":17,"width":640,"height":360,"title_card_seconds":0.0}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);

        // Let ship 0 settle onto the starting planet surface so it is landed.
        let (land, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":90}"#).unwrap(),
        );
        assert!(land.ok, "{:?}", land.error);

        // Issue 3000ms `exit_ship` and step until it reaches completed `arrived`.
        let (exit_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"direct","actor":"spacewars.ship:0","goal":{"directive":"exit_ship","target":"self","ttl_ms":3000},"save_lease_as":"disembark"}}"#,
            )
            .unwrap(),
        );
        assert!(exit_cue.ok, "{:?}", exit_cue.error);

        let (done, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":35}"#).unwrap(),
        );
        assert!(done.ok, "{:?}", done.error);
        let disembark = done.leases.get("disembark").expect("disembark alias");
        assert_eq!(
            disembark.status.as_deref(),
            Some("completed:arrived"),
            "N1: completed exit_ship must report completed:arrived, got {disembark:?}"
        );
        assert_eq!(
            disembark.remaining_ms, None,
            "N1: completed exit_ship must omit remaining_ms, got {disembark:?}"
        );
        assert!(
            done.lease_alerts.is_empty(),
            "N1: completed exit_ship must not emit low-TTL renewal advice, got {:?}",
            done.lease_alerts
        );

        // Stepping past the original 3000ms TTL must ALSO emit zero false expiration alerts.
        let (after_ttl, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":3.5}"#).unwrap(),
        );
        assert!(after_ttl.ok, "{:?}", after_ttl.error);
        assert!(
            after_ttl.lease_alerts.is_empty(),
            "N1: already-completed exit_ship draining TTL must not emit expired alert, got {:?}",
            after_ttl.lease_alerts
        );
    }

    #[test]
    fn strip_avoids_occluding_left_lamp_bubble_tracks_offscreen_culling_and_preserves_exact_timestamps()
     {
        let snap_dir = tempfile::tempdir().unwrap();
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let start_json = format!(
            r#"{{"op":"start","title":"Strip Pixel Regressions","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"snapshot_dir":{:?},"clock":{{"time":"00:00:00"}}}}"#,
            snap_dir.path().display().to_string()
        );
        let (start, _) =
            host.handle_request(StageSessionRequest::from_json_line(&start_json).unwrap());
        assert!(start.ok, "{:?}", start.error);

        // S2: 0-tick instant cue with `snapshot_strip: 4` returns 1 full-res frame at exact tick 0.
        let (zero_tick, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"say","actor":"clock.lamp:left","text":"Hey!","ttl_ms":500,"wait":false},"snapshot_strip":4}"#,
            )
            .unwrap(),
        );
        assert!(zero_tick.ok, "{:?}", zero_tick.error);
        assert_eq!(zero_tick.snapshot_strip_seconds, vec![0.0]);
        let (w0, h0, _) = decode_rgb_png(Path::new(zero_tick.snapshot_path.as_deref().unwrap()));
        assert_eq!((w0, h0), (640, 360));

        // B2(1) + S2: 10-tick step at 640x360 while `clock.lamp:left` says "Hey!"
        // must produce 4 panels AND move the timestamp badge away from the top-left
        // speech bubble so the bright bubble pixels remain visible in every panel!
        let (left_strip, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":10,"snapshot_strip":4}"#)
                .unwrap(),
        );
        assert!(left_strip.ok, "{:?}", left_strip.error);
        assert_eq!(
            left_strip.snapshot_strip_seconds.len(),
            4,
            "S2: 10-tick step with snapshot_strip:4 must fill all 4 panels: {:?}",
            left_strip.snapshot_strip_seconds
        );
        let (sw, sh, srgb) =
            decode_rgb_png(Path::new(left_strip.snapshot_path.as_deref().unwrap()));
        assert_eq!((sw, sh), (642, 362));

        // Check panel 0's top-left quadrant (where left-lamp bubble sits at 640x360):
        // it must contain bright speech-bubble fill pixels (luminance > 200) rather
        // than being completely painted over by the dark badge box (12, 14, 24).
        let mut bright_pixels = 0usize;
        for y in 4..60u32 {
            for x in 4..90u32 {
                let idx = ((y * sw + x) * 3) as usize;
                let r = srgb[idx];
                let g = srgb[idx + 1];
                let b = srgb[idx + 2];
                if r > 200 && g > 200 && b > 200 {
                    bright_pixels += 1;
                }
            }
        }
        assert!(
            bright_pixels >= 120,
            "B2(1): left-lamp \"Hey!\" bubble pixels in top-left of panel 0 were occluded by badge (bright_pixels={bright_pixels})"
        );

        // N5: Step to tick 32 (22 more ticks) and verify exact unrounded f64 timestamp `32.0 / 60.0`.
        let (tick32, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":22,"snapshot_strip":2}"#)
                .unwrap(),
        );
        assert!(tick32.ok, "{:?}", tick32.error);
        assert_eq!(tick32.sim_tick, Some(32));
        assert_eq!(
            *tick32.snapshot_strip_seconds.last().unwrap(),
            32.0 / 60.0,
            "N5: final strip timestamp must match exact unrounded sim_seconds"
        );

        // B2(2): Right-lamp bubble visible for 250ms before a hard camera cut to
        // `clock.lamp:left` moves the right lamp offscreen while its TTL is still live.
        // A 2-panel strip must select the earlier visible-bubble frame, NOT an
        // offscreen-culled frame!
        let pre_cut_seconds = tick32.sim_seconds.unwrap();
        let (cut_strip, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"say","actor":"clock.lamp:right","text":"Catch me before the cut!","ttl_ms":2000,"wait":false},
                    {"type":"hold","seconds":0.25},
                    {"type":"camera","mode":"focus","target":"actor(clock.lamp:left)","zoom":2.4,"ease_seconds":0.0},
                    {"type":"hold","seconds":1.0}
                ],"snapshot_strip":2}"#,
            )
            .unwrap(),
        );
        assert!(cut_strip.ok, "{:?}", cut_strip.error);
        assert_eq!(cut_strip.snapshot_strip_seconds.len(), 2);
        let first_offset = cut_strip.snapshot_strip_seconds[0] - pre_cut_seconds;
        assert!(
            first_offset <= 0.25 + 1e-6,
            "B2(2): 2-panel strip must pick the visible right-lamp bubble frame before the 0.25s camera cut, got offset {first_offset:.3}s ({:?})",
            cut_strip.snapshot_strip_seconds
        );
    }

    #[test]
    fn stage_session_co_stages_tanks_and_crows_together() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Crows & Tanks","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);

        // Trigger both Tanks and 2 Crows in the same session!
        let (trig, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"trigger","event":"tanks"},
                    {"type":"trigger","event":"crow","crow_count":2}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(trig.ok, "{:?}", trig.error);

        // Wait until tanks beam down, hills finish rising, and crows are present together.
        let (ready, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":3.5}"#).unwrap(),
        );
        assert!(ready.ok, "{ready:?}");
        let actors = &ready.scene.as_ref().unwrap().actors;
        assert!(actors.iter().any(|a| a.id == "clock.tank:0"));
        assert!(actors.iter().any(|a| a.id == "clock.tank:1"));
        assert!(actors.iter().any(|a| a.id == "clock.crow:0"));

        // Direct and give dialogue to both a tank and a crow simultaneously
        // (including directing the crow to `floor(0)` over raised Tanks hills!).
        let (act, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.tank:0","goal":{"directive":"hold","ttl_ms":15000},"save_lease_as":"tank0_hold"},
                    {"type":"direct","actor":"clock.crow:0","goal":{"directive":"perch","target":"floor(0)","ttl_ms":15000},"save_lease_as":"crow0_hill"},
                    {"type":"say","actor":"clock.tank:0","text":"Watch the skylight, bird!","ttl_ms":2000,"wait":false},
                    {"type":"say","actor":"clock.crow:0","text":"Nice hill you brought!","ttl_ms":2000,"wait":false},
                    {"type":"hold","seconds":0.25}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(act.ok, "{:?}", act.error);
        assert!(act.leases.contains_key("tank0_hold"));
        let crow_hill = act.leases.get("crow0_hill").expect("crow0_hill lease");
        assert!(
            matches!(crow_hill.status.as_deref(), Some("active" | "arrived")),
            "B3: directed floor(0) target during Tanks must resolve onto live hills, got {crow_hill:?}"
        );
        let crow_actor = act
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .unwrap();
        let goal_y = crow_actor
            .current_goal
            .as_ref()
            .and_then(|g| g.pos)
            .map(|p| p[1])
            .expect("crow goal pos");
        let floor_y = act
            .scene
            .as_ref()
            .unwrap()
            .clock
            .as_ref()
            .unwrap()
            .floor_y
            .unwrap();
        assert!(
            goal_y > floor_y + 1.0,
            "B3: directed floor(0) target must sit on top of raised Tanks hills (goal_y={goal_y:.2}, floor_y={floor_y:.2})"
        );

        // Reverse same-tick staging order: Crow first, then Tanks on the same tick!
        let mut host2 = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Crow Then Tanks","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start2.ok);
        let (trig2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"trigger","event":"crow","crow_count":2},
                    {"type":"trigger","event":"tanks"}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(
            trig2.ok,
            "same-tick Crow then Tanks staging must succeed: {:?}",
            trig2.error
        );
        let (ready2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.tank:0"},"timeout_seconds":6.0}"#,
            )
            .unwrap(),
        );
        assert!(ready2.ok && ready2.condition_matched == Some(true));
        let actors2 = &ready2.scene.as_ref().unwrap().actors;
        assert!(actors2.iter().any(|a| a.id == "clock.tank:0"));
        assert!(actors2.iter().any(|a| a.id == "clock.crow:0"));
    }

    #[test]
    fn stage_session_co_stages_tanks_and_duck_in_both_orders() {
        // Order 1: Tanks first (with raised hills), then Duck joins on Tanks' hills!
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Tanks Then Duck","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        let (trig, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"trigger","event":"tanks"},
                    {"type":"trigger","event":"duck"}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(trig.ok, "{:?}", trig.error);

        // Let hills rise and Duck step through its hill-anchored door.
        let (ready, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":3.5}"#).unwrap(),
        );
        assert!(ready.ok, "{ready:?}");
        let actors = &ready.scene.as_ref().unwrap().actors;
        assert!(actors.iter().any(|a| a.id == "clock.tank:0"));
        assert!(actors.iter().any(|a| a.id == "clock.tank:1"));
        assert!(actors.iter().any(|a| a.id == "clock.duck"));

        // Directing the Duck to `floor(0)` during Tanks-with-hills must resolve
        // onto the top of the raised hill, not buried underground at `floor_y`,
        // AND `floor(actor_x)` on Duck/Tanks + sustained dwell over `floor(0)`
        // must never lose the target once an actor stands over the mark (Codex #5).
        let duck_x = actors.iter().find(|a| a.id == "clock.duck").unwrap().pos[0];
        let tank0_x = actors.iter().find(|a| a.id == "clock.tank:0").unwrap().pos[0];
        let tank1_x = actors.iter().find(|a| a.id == "clock.tank:1").unwrap().pos[0];
        let self_floor_cue = format!(
            r#"{{"op":"cue","beats":[
                {{"type":"direct","actor":"clock.tank:0","goal":{{"directive":"go_to","target":"floor({tank0_x:.2})","ttl_ms":15000}}}},
                {{"type":"direct","actor":"clock.tank:1","goal":{{"directive":"go_to","target":"floor({tank1_x:.2})","ttl_ms":15000}}}},
                {{"type":"direct","actor":"clock.duck","goal":{{"directive":"dwell","target":"floor({duck_x:.2})","ttl_ms":15000}}}},
                {{"type":"hold","seconds":0.5}}
            ]}}"#
        );
        let (self_floor, _) =
            host.handle_request(StageSessionRequest::from_json_line(&self_floor_cue).unwrap());
        assert!(self_floor.ok, "{:?}", self_floor.error);
        for id in ["clock.duck", "clock.tank:0", "clock.tank:1"] {
            let actor = self_floor
                .scene
                .as_ref()
                .unwrap()
                .actors
                .iter()
                .find(|a| a.id == id)
                .unwrap();
            let status = actor.lease.as_ref().map(|l| l.status.as_str());
            assert!(
                matches!(status, Some("active" | "arrived")),
                "Order 1: floor(actor_x) on {id} must stay active/arrived while standing on mark (status={status:?}): {actor:?}"
            );
        }

        // Now send Duck to `floor(0)` and hold while it stands over the mark.
        let (act, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.tank:0","goal":{"directive":"hold","ttl_ms":15000}},
                    {"type":"direct","actor":"clock.tank:1","goal":{"directive":"hold","ttl_ms":15000}},
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"go_to","target":"floor(0)","ttl_ms":15000},"save_lease_as":"duck_hill"},
                    {"type":"hold","seconds":0.25}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(act.ok, "{:?}", act.error);
        let duck_actor = act
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        let goal_y = duck_actor
            .current_goal
            .as_ref()
            .and_then(|g| g.pos)
            .map(|p| p[1])
            .expect("duck goal pos");
        let floor_y = act
            .scene
            .as_ref()
            .unwrap()
            .clock
            .as_ref()
            .unwrap()
            .floor_y
            .unwrap();
        assert!(
            goal_y > floor_y + 2.0,
            "directed Duck floor(0) target must sit on top of raised Tanks hills (goal_y={goal_y:.2}, floor_y={floor_y:.2})"
        );
        let (arrived, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"lease_ref":"duck_hill","lease_status":"arrived"},"timeout_seconds":10.0}"#,
            )
            .unwrap(),
        );
        assert!(
            arrived.ok && arrived.condition_matched == Some(true),
            "Duck must reach floor(0) over raised Tanks hills: {arrived:?}"
        );
        let (dwell, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"dwell","target":"floor(0)","ttl_ms":15000}},
                    {"type":"hold","seconds":1.5}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(dwell.ok, "{:?}", dwell.error);
        let duck_after_dwell = dwell
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        let dwell_status = duck_after_dwell.lease.as_ref().map(|l| l.status.as_str());
        assert!(
            matches!(dwell_status, Some("active" | "arrived")),
            "Duck dwelling on floor(0) over Tanks hills must stay active/arrived without target_lost (status={dwell_status:?}): {duck_after_dwell:?}"
        );
        assert!(
            duck_after_dwell.pos[0].abs() < 3.5,
            "Duck should remain standing over floor(0) during dwell (pos={:?})",
            duck_after_dwell.pos
        );

        // Order 2: Duck first (with course platforms), then Tanks beams onto Duck's platforms!
        let mut host2 = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Duck Then Tanks","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"00:00:00"}}"#,
            )
            .unwrap(),
        );
        assert!(start2.ok, "{:?}", start2.error);
        let (trig2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"trigger","event":"duck"},
                    {"type":"trigger","event":"tanks"}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(
            trig2.ok,
            "same-tick Duck then Tanks staging must succeed: {:?}",
            trig2.error
        );
        let (ready2, _) = host2.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":3.5}"#).unwrap(),
        );
        assert!(ready2.ok, "{ready2:?}");
        let actors2 = &ready2.scene.as_ref().unwrap().actors;
        assert!(actors2.iter().any(|a| a.id == "clock.tank:0"));
        assert!(actors2.iter().any(|a| a.id == "clock.tank:1"));
        assert!(actors2.iter().any(|a| a.id == "clock.duck"));

        // Verify `floor(actor_x)` on Duck and both tanks resolves cleanly on
        // Duck's platform course without reporting `target_lost`.
        let duck2_x = actors2.iter().find(|a| a.id == "clock.duck").unwrap().pos[0];
        let tank2_0_x = actors2.iter().find(|a| a.id == "clock.tank:0").unwrap().pos[0];
        let tank2_1_x = actors2.iter().find(|a| a.id == "clock.tank:1").unwrap().pos[0];
        let self_floor_cue2 = format!(
            r#"{{"op":"cue","beats":[
                {{"type":"direct","actor":"clock.tank:0","goal":{{"directive":"go_to","target":"floor({tank2_0_x:.2})","ttl_ms":15000}}}},
                {{"type":"direct","actor":"clock.tank:1","goal":{{"directive":"go_to","target":"floor({tank2_1_x:.2})","ttl_ms":15000}}}},
                {{"type":"direct","actor":"clock.duck","goal":{{"directive":"dwell","target":"floor({duck2_x:.2})","ttl_ms":15000}}}},
                {{"type":"hold","seconds":0.5}}
            ]}}"#
        );
        let (self_floor2, _) =
            host2.handle_request(StageSessionRequest::from_json_line(&self_floor_cue2).unwrap());
        assert!(self_floor2.ok, "{:?}", self_floor2.error);
        for id in ["clock.duck", "clock.tank:0", "clock.tank:1"] {
            let actor = self_floor2
                .scene
                .as_ref()
                .unwrap()
                .actors
                .iter()
                .find(|a| a.id == id)
                .unwrap();
            let status = actor.lease.as_ref().map(|l| l.status.as_str());
            assert!(
                matches!(status, Some("active" | "arrived")),
                "Order 2: floor(actor_x) on {id} must stay active/arrived on Duck platforms (status={status:?}): {actor:?}"
            );
        }
    }

    #[test]
    fn stage_session_co_stages_directs_bookmarks_and_rewinds_spider_duck_and_crow() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Spider Duck Crow Lab","scenario":"clock","seed":42,"width":640,"height":360,"title_card_seconds":0.0,"clock":{"time":"12:34:00","lamps":"lively"}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);

        // Co-stage Spider, Duck, and a 2-Crow flock in one cue.
        let (trig, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"trigger","event":"spider"},
                    {"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"},
                    {"type":"trigger","event":"crow","crow_count":2}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(trig.ok, "{:?}", trig.error);

        let (ready, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":2.0}"#).unwrap(),
        );
        assert!(ready.ok, "{ready:?}");
        let actors = &ready.scene.as_ref().unwrap().actors;
        let spider = actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("clock.spider present");
        assert_eq!(spider.kind, spacewars_control::SceneActorKind::Spider);
        assert!(actors.iter().any(|a| a.id == "clock.duck"));
        assert!(actors.iter().any(|a| a.id == "clock.crow:0"));
        let bookmarked_pos = spider.pos;
        let bookmarked_tick = ready.sim_tick;

        // Save a time-travel bookmark with all three actors live.
        let (bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"all_three_live"}"#)
                .unwrap(),
        );
        assert!(bm.ok, "{:?}", bm.error);

        // Take 1: Direct spider to digit(2), aim spotlight & crow & duck & camera at
        // actor(clock.spider), give spider dialogue, and capture a 4-panel contact strip.
        let (take1, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.spider","goal":{"directive":"go_to","target":"digit(2)","ttl_ms":20000},"save_lease_as":"spider_d2"},
                    {"type":"direct","actor":"clock.lamp:left","goal":{"directive":"follow","target":"actor(clock.spider)","narrow":0.85,"brightness":1.1,"ttl_ms":20000},"save_lease_as":"lamp_spider"},
                    {"type":"direct","actor":"clock.crow:0","goal":{"directive":"perch","target":"digit(1)","face":"actor(clock.spider)","ttl_ms":20000},"save_lease_as":"crow_watch"},
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"follow","target":"actor(clock.spider)","stand_off":4.0,"ttl_ms":20000},"save_lease_as":"duck_follow"},
                    {"type":"camera","mode":"follow","target":"actor(clock.spider)","zoom":1.6,"ease_seconds":0.2},
                    {"type":"say","actor":"clock.spider","text":"Drop in anytime!","ttl_ms":2000,"wait":false},
                    {"type":"hold","seconds":1.0}
                ],"snapshot_strip":4}"#,
            )
            .unwrap(),
        );
        assert!(take1.ok, "{:?}", take1.error);
        assert!(take1.snapshot_path.is_some());
        for lease_name in ["spider_d2", "lamp_spider", "crow_watch", "duck_follow"] {
            let status = take1
                .leases
                .get(lease_name)
                .and_then(|l| l.status.as_deref());
            assert!(
                matches!(status, Some("active" | "arrived")),
                "lease {lease_name} should stay active/arrived, got {status:?}"
            );
        }
        let spider_take1 = take1
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("clock.spider after take 1");
        assert_eq!(spider_take1.saying.as_deref(), Some("Drop in anytime!"));

        // Rewind deterministically to the bookmark and verify exact tick & spider pose.
        let (rewound, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"rewind","to_bookmark":"all_three_live"}"#,
            )
            .unwrap(),
        );
        assert!(rewound.ok, "{:?}", rewound.error);
        assert_eq!(rewound.sim_tick, bookmarked_tick);
        let spider_rewound = rewound
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("clock.spider restored after rewind");
        assert_eq!(spider_rewound.pos, bookmarked_pos);

        // Take 2: From the exact same bookmark, direct spider to exit on cue,
        // bookmark mid-directive, run to terminal departure, then rewind to the
        // active-directive bookmark and assert exact replay of scene, leases,
        // and departure tick.
        let (exit_cue, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[
                    {"type":"direct","actor":"clock.spider","goal":{"directive":"exit","ttl_ms":30000},"save_lease_as":"spider_exit"}
                ]}"#,
            )
            .unwrap(),
        );
        assert!(exit_cue.ok, "{:?}", exit_cue.error);
        let (mid_exit, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":45}"#).unwrap(),
        );
        assert!(mid_exit.ok, "{:?}", mid_exit.error);
        let (mid_bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"mid_spider_exit"}"#)
                .unwrap(),
        );
        assert!(mid_bm.ok, "{:?}", mid_bm.error);
        let (departed_1, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"all":[{"actor_absent":"clock.spider"},{"lease_ref":"spider_exit","lease_status":"arrived"}]},"timeout_seconds":25.0}"#,
            )
            .unwrap(),
        );
        assert!(
            departed_1.ok && departed_1.condition_matched == Some(true),
            "spider exit lease should reach terminal arrived upon hatch departure: {departed_1:?}"
        );

        let (rewound_mid, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"rewind","to_bookmark":"mid_spider_exit"}"#,
            )
            .unwrap(),
        );
        assert!(rewound_mid.ok, "{:?}", rewound_mid.error);
        assert_eq!(rewound_mid.sim_tick, mid_exit.sim_tick);
        let (departed_2, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"all":[{"actor_absent":"clock.spider"},{"lease_ref":"spider_exit","lease_status":"arrived"}]},"timeout_seconds":25.0}"#,
            )
            .unwrap(),
        );
        assert!(
            departed_2.ok && departed_2.condition_matched == Some(true),
            "replayed spider exit should match: {departed_2:?}"
        );
        assert_eq!(departed_2.sim_tick, departed_1.sim_tick);
        assert_eq!(departed_2.leases, departed_1.leases);
        assert_eq!(
            serde_json::to_value(&departed_2.scene).unwrap(),
            serde_json::to_value(&departed_1.scene).unwrap(),
            "active-directive rewind replay should reproduce exact scene & completed leases"
        );

        // B6 protocol check: triggering a fresh spider after visit 1 exited must
        // NOT satisfy a live status-only wait against the new spider.
        let (fresh_spider, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[{"type":"trigger","event":"spider"}]}"#,
            )
            .unwrap(),
        );
        assert!(fresh_spider.ok, "{:?}", fresh_spider.error);
        let (live_wait, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor":"clock.spider","lease_status":"arrived"},"timeout_seconds":0.2}"#,
            )
            .unwrap(),
        );
        assert!(live_wait.ok, "{:?}", live_wait.error);
        assert_eq!(
            live_wait.condition_matched,
            Some(false),
            "B6: historical completed Exit must not satisfy status-only wait on new spider"
        );
    }

    #[test]
    fn disturbed_lease_alert_includes_actor_posture_and_position_context() {
        let mk_scene = |status: &str, posture: &str, pos: [f32; 2]| SceneState {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 100,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: None,
            spacewars: None,
            actors: vec![spacewars_control::SceneActor {
                id: "clock.crow:0".into(),
                kind: spacewars_control::SceneActorKind::Crow,
                seat: None,
                pos,
                vel: [0.0, 0.0],
                posture: posture.into(),
                health: None,
                energy: Some(1.0),
                controller: spacewars_control::SceneActorController::Scripted,
                brain: Some("scripted".into()),
                facing: Some("right".into()),
                saying: None,
                detail: Some("digit=2 pecks=0".into()),
                current_goal: None,
                lease: Some(spacewars_control::SceneLeaseStatus {
                    lease_id: 9,
                    directive: "perch".into(),
                    target: "digit(2)".into(),
                    status: status.into(),
                    remaining_ms: 15_000,
                }),
            }],
            completed_leases: Vec::new(),
        };
        let pre = mk_scene("arrived", "perched", [18.0, 17.6]);
        let disturbed_active = mk_scene("active", "flying", [14.5, 21.2]);
        let resettled = mk_scene("arrived", "perched", [18.0, 17.6]);
        let disturbed_lost = mk_scene("target_lost", "falling", [-10.0, 3.0]);
        let mut tracker = LeaseAlertTracker::new(&pre);
        tracker.observe_scene(&disturbed_active);
        tracker.observe_scene(&resettled);
        tracker.observe_scene(&disturbed_lost);
        let alerts = tracker.finalize_alerts(&disturbed_lost);
        assert_eq!(
            alerts,
            vec![
                "clock.crow:0 lease #9 disturbed (arrived -> active, posture=flying at [14.5,21.2])",
                "clock.crow:0 lease #9 disturbed (arrived -> target_lost, posture=falling at [-10.0,3.0])",
            ]
        );
    }

    #[test]
    fn stage_session_camera_fit_tracks_ensemble_and_rewinds_deterministically() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"Fit Test","scenario":"clock","seed":42,"width":640,"height":360,"fps":30,"title_card_seconds":0.0,"narration":{"enabled":false}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);
        let (staged, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[{"type":"parallel","beats":[{"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"},{"type":"trigger","event":"crow","crow_count":1}]}]}"#,
            )
            .unwrap(),
        );
        assert!(staged.ok, "{:?}", staged.error);
        let (entered, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":2.0}"#).unwrap(),
        );
        assert!(entered.ok, "{:?}", entered.error);
        assert!(entered.camera.is_none());

        let (bm, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"before_fit"}"#)
                .unwrap(),
        );
        assert!(bm.ok, "{:?}", bm.error);

        let (fitted, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[{"type":"camera","mode":"fit","targets":["actor(clock.duck)","actor(clock.crow:0)"],"padding":10.0,"zoom":2.4,"ease_seconds":0.3}]}"#,
            )
            .unwrap(),
        );
        assert!(fitted.ok, "{:?}", fitted.error);
        let (stepped, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","seconds":0.5}"#).unwrap(),
        );
        assert!(stepped.ok, "{:?}", stepped.error);
        let cam = stepped.camera.as_ref().expect("fit camera summary");
        assert_eq!(cam.mode, spacewars_control::StageCameraMode::Fit);
        assert_eq!(cam.target_found, Some(true));
        assert!(!cam.easing);

        // Rewind to before_fit cleanly restores native wide camera.
        let (rewound, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"rewind","to_bookmark":"before_fit"}"#)
                .unwrap(),
        );
        assert!(rewound.ok, "{:?}", rewound.error);
        assert!(
            rewound.camera.is_none(),
            "rewind before camera fit must restore resting wide framing"
        );
    }

    #[test]
    fn spacewars_stage_session_camera_fit_keeps_both_ships_visible_and_tracks_zoom_changes() {
        let mut host = StageSessionHost::new(TtsConfig::default(), true, None);
        let (start, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"start","title":"SW Fit","scenario":"spacewars","seed":42,"width":640,"height":360,"fps":30,"title_card_seconds":0.0,"narration":{"enabled":false}}"#,
            )
            .unwrap(),
        );
        assert!(start.ok, "{:?}", start.error);

        // B2: Fit both starting ships across split-screen panes (~835 m apart).
        let (fit_both, _) = host.handle_request(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beats":[{"type":"camera","targets":["actor(spacewars.ship:0)","actor(spacewars.ship:1)"],"ease_seconds":0.0}]}"#,
            )
            .unwrap(),
        );
        assert!(fit_both.ok, "{:?}", fit_both.error);
        let cam = fit_both.camera.as_ref().expect("fit summary");
        assert_eq!(cam.mode, spacewars_control::StageCameraMode::Fit);
        assert_eq!(cam.target_found, Some(true));
        assert!(
            cam.zoom < 0.8,
            "unbounded Spacewars two-ship Fit must zoom below 1.0x, got {}",
            cam.zoom
        );
        let world = &host.active.as_ref().unwrap().world;
        let transform = world.camera_transform().expect("active fit transform");
        let frames = world
            .scenario()
            .render_frames(crate::render::Viewport::new(640.0, 360.0));
        let layout = world.scenario().frame_layout();
        let panes = crate::render::frame_viewports(
            crate::render::Viewport::new(640.0, 360.0),
            frames.len(),
            layout,
        );
        let scene = fit_both.scene.as_ref().unwrap();
        let ships: Vec<[f32; 2]> = scene
            .actors
            .iter()
            .filter(|a| a.id == "spacewars.ship:0" || a.id == "spacewars.ship:1")
            .map(|a| a.pos)
            .collect();
        assert_eq!(ships.len(), 2);
        for (idx, (frame, pane)) in frames.iter().zip(panes.iter()).enumerate() {
            if layout.is_minimap(frames.len(), idx) {
                continue;
            }
            let applied = transform.apply(idx, frame.camera, *pane);
            let aspect = pane.width / pane.height;
            for pos in &ships {
                let uv = applied
                    .world_to_viewport(engine_common::RenderPoint::new(pos[0], pos[1]), aspect);
                assert!(
                    uv.x > 0.0 && uv.x < 1.0 && uv.y > 0.0 && uv.y < 1.0,
                    "pane {idx} must show ship at {pos:?}, projected to uv=({:.3},{:.3})",
                    uv.x,
                    uv.y
                );
            }
        }

        // B1: Fit ship 0 + nearby point and step 240 ticks as native camera zooms in.
        let ship0 = ships[0];
        let pt = [ship0[0] + 18.0, ship0[1] + 16.0];
        let cue = format!(
            r#"{{"op":"cue","beats":[{{"type":"camera","targets":["actor(spacewars.ship:0)","point({:.1},{:.1})"],"padding":2.0,"zoom":4.0,"ease_seconds":0.0}}]}}"#,
            pt[0], pt[1]
        );
        let (fit_near, _) = host.handle_request(StageSessionRequest::from_json_line(&cue).unwrap());
        assert!(fit_near.ok, "{:?}", fit_near.error);
        let (stepped, _) = host.handle_request(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":240}"#).unwrap(),
        );
        assert!(stepped.ok, "{:?}", stepped.error);
        let world = &host.active.as_ref().unwrap().world;
        let transform = world.camera_transform().expect("active fit transform");
        let frames = world
            .scenario()
            .render_frames(crate::render::Viewport::new(640.0, 360.0));
        let layout = world.scenario().frame_layout();
        let panes = crate::render::frame_viewports(
            crate::render::Viewport::new(640.0, 360.0),
            frames.len(),
            layout,
        );
        let ship0_now = stepped
            .scene
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap()
            .pos;
        for (idx, (frame, pane)) in frames.iter().zip(panes.iter()).enumerate() {
            if layout.is_minimap(frames.len(), idx) {
                continue;
            }
            let applied = transform.apply(idx, frame.camera, *pane);
            let aspect = pane.width / pane.height;
            for pos in [ship0_now, pt] {
                let uv = applied
                    .world_to_viewport(engine_common::RenderPoint::new(pos[0], pos[1]), aspect);
                assert!(
                    uv.x > 0.0 && uv.x < 1.0 && uv.y > 0.0 && uv.y < 1.0,
                    "after 240 ticks pane {idx} must still show {pos:?}, projected to uv=({:.3},{:.3})",
                    uv.x,
                    uv.y
                );
            }
        }
    }
}
