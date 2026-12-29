//! Deterministic 60 Hz stage-play runner and Slint `MinimalSoftwareWindow`
//! (`RepaintBufferType::NewBuffer`) offscreen renderer.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use engine_common::{ClockEventProfile, Settings, TickModel};
use scenario_clock::{ClockDate, ClockReading};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, Image, PhysicalSize, Rgb8Pixel, SharedPixelBuffer, SharedString};
use spacewars_control::{
    CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, FilmBeatFailure, FilmResolvedBrain,
    FilmResult, SCENE_STATE_SCHEMA_VERSION, SPEECH_MAX_TTL_MS, SPEECH_MIN_TTL_MS,
    STAGE_PLAY_SCHEMA_VERSION, SceneBrainRequest, SceneClearRequest, SceneDirectRequest,
    SceneSayRequest, StageBeat, StageClockConfig, StageClockDate, StageClockTime,
    StageLeaseBinding, StagePlayScript,
};

use crate::MainWindow;
use crate::client_scenarios::{ClockTimeSource, ScenarioStartMode};
use crate::host::{self, HostedScenario};
use crate::input::ClientInput;
use crate::raster::{RasterOptions, RasterRenderer};
use crate::render::{self, Viewport};
use engine_client::film_media::audio::{CaptionTimeline, Narrator, SIM_HZ, seconds_to_sim_ticks};
use engine_client::film_media::encode::VideoEncoder;

const DEFAULT_CLOCK_START_TIME: StageClockTime = StageClockTime {
    hour: 20,
    minute: 0,
    second: 0,
};
const DEFAULT_CLOCK_START_DATE: StageClockDate = StageClockDate {
    year: 2026,
    month: 1,
    day: 1,
};
const BUBBLE_REFRESH_INTERVAL_TICKS: u64 = 900;

struct ScheduledBubble {
    id: u64,
    actor: String,
    text: String,
    style: spacewars_control::SpeechBubbleStyle,
    start_tick: u64,
    end_tick: u64,
    shown: bool,
    next_refresh_tick: u64,
}

/// Synchronizes in-world speech bubble visibility with scheduled audio/turn
/// intervals during deterministic filming:
/// - Defers queued voiced dialogue bubbles until their audio actually starts.
/// - Refreshes long-running utterances (>30s) before `SpeechBubbleTable`'s TTL
///   cap expires.
/// - Clears finished voiced and blocking turns promptly so sequential dialogue
///   never visually overlaps.
#[derive(Default)]
struct BubbleScheduler {
    next_id: u64,
    pending: Vec<ScheduledBubble>,
    active_by_actor: BTreeMap<String, u64>,
}

impl BubbleScheduler {
    fn next_bubble_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    fn note_external_say(&mut self, actor: &str) {
        let trimmed = actor.trim();
        let id = self.next_bubble_id();
        self.active_by_actor.insert(trimmed.to_owned(), id);
        self.pending.retain(|b| !(b.shown && b.actor == trimmed));
    }

    fn note_clear(&mut self, actor: Option<&str>) {
        match actor.map(str::trim) {
            Some(id) => {
                let prefix = format!("{id}:");
                self.active_by_actor
                    .retain(|k, _| k != id && !k.starts_with(&prefix));
                self.pending
                    .retain(|b| !(b.shown && (b.actor == id || b.actor.starts_with(&prefix))));
            }
            None => {
                self.active_by_actor.clear();
                self.pending.retain(|b| !b.shown);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule(
        &mut self,
        actor: &str,
        text: &str,
        style: spacewars_control::SpeechBubbleStyle,
        start_tick: u64,
        end_tick: u64,
        now_video_tick: u64,
        scenario: &mut HostedScenario,
        clock_driver: &mut Option<SimulatedClockDriver>,
        sim_tick: u64,
    ) -> Result<(), String> {
        let actor_key = actor.trim().to_owned();
        let id = self.next_bubble_id();
        if start_tick <= now_video_tick {
            let ttl_ms = bubble_ttl_ms_for_remaining(end_tick.saturating_sub(now_video_tick));
            apply_say_beat(
                &actor_key,
                text,
                ttl_ms,
                style,
                scenario,
                clock_driver,
                sim_tick,
            )?;
            self.active_by_actor.insert(actor_key.clone(), id);
            self.pending.retain(|b| !(b.shown && b.actor == actor_key));
            self.pending.push(ScheduledBubble {
                id,
                actor: actor_key,
                text: text.to_owned(),
                style,
                start_tick,
                end_tick,
                shown: true,
                next_refresh_tick: now_video_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS),
            });
            Ok(())
        } else {
            validate_say_actor_present(&actor_key, text, style, scenario)?;
            self.pending.push(ScheduledBubble {
                id,
                actor: actor_key,
                text: text.to_owned(),
                style,
                start_tick,
                end_tick,
                shown: false,
                next_refresh_tick: start_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS),
            });
            Ok(())
        }
    }

    fn sync(
        &mut self,
        video_tick: u64,
        scenario: &mut HostedScenario,
        clock_driver: &mut Option<SimulatedClockDriver>,
        sim_tick: u64,
    ) -> Result<(), String> {
        // 1. Expire completed turns first so consecutive lines on the same or
        //    different actors switch cleanly with zero overlap.
        let mut i = 0;
        while i < self.pending.len() {
            if video_tick >= self.pending[i].end_tick {
                let expired = self.pending.remove(i);
                if expired.shown && self.active_by_actor.get(&expired.actor) == Some(&expired.id) {
                    scenario.clear_speech(Some(&expired.actor));
                    self.active_by_actor.remove(&expired.actor);
                }
            } else {
                i += 1;
            }
        }

        // 2. Activate due deferred bubbles and refresh active bubbles that span
        //    beyond `SPEECH_MAX_TTL_MS`.
        let mut i = 0;
        while i < self.pending.len() {
            let needs_activate = !self.pending[i].shown && video_tick >= self.pending[i].start_tick;
            let needs_refresh = self.pending[i].shown
                && video_tick >= self.pending[i].next_refresh_tick
                && self.active_by_actor.get(&self.pending[i].actor) == Some(&self.pending[i].id);
            if needs_activate || needs_refresh {
                if let Some(driver) = clock_driver.as_mut() {
                    driver.sync_for_sim_tick(sim_tick)?;
                }
                let remaining = self.pending[i].end_tick.saturating_sub(video_tick);
                let ttl_ms = bubble_ttl_ms_for_remaining(remaining);
                let req = SceneSayRequest {
                    schema_version: SCENE_STATE_SCHEMA_VERSION,
                    actor: self.pending[i].actor.clone(),
                    text: self.pending[i].text.clone(),
                    ttl_ms,
                    style: self.pending[i].style,
                    expected_scenario_revision: None,
                    timeout_ms: None,
                };
                if scenario.apply_say(&req, 1, false).is_ok() {
                    let id = self.pending[i].id;
                    let actor = self.pending[i].actor.clone();
                    self.pending[i].shown = true;
                    self.pending[i].next_refresh_tick =
                        video_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS);
                    self.active_by_actor.insert(actor.clone(), id);
                    let mut j = 0;
                    while j < self.pending.len() {
                        if j != i && self.pending[j].shown && self.pending[j].actor == actor {
                            self.pending.remove(j);
                            if j < i {
                                i -= 1;
                            }
                        } else {
                            j += 1;
                        }
                    }
                    i += 1;
                } else {
                    // Actor left the stage before deferred speech began or ended.
                    let dropped = self.pending.remove(i);
                    if self.active_by_actor.get(&dropped.actor) == Some(&dropped.id) {
                        self.active_by_actor.remove(&dropped.actor);
                    }
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }
}

fn bubble_ttl_ms_for_remaining(remaining_ticks: u64) -> u32 {
    remaining_ticks
        .saturating_mul(1000)
        .div_ceil(SIM_HZ)
        .clamp(u64::from(SPEECH_MIN_TTL_MS), u64::from(SPEECH_MAX_TTL_MS)) as u32
}

fn validate_say_actor_present(
    actor: &str,
    text: &str,
    style: spacewars_control::SpeechBubbleStyle,
    scenario: &HostedScenario,
) -> Result<(), String> {
    let req = SceneSayRequest {
        schema_version: SCENE_STATE_SCHEMA_VERSION,
        actor: actor.to_owned(),
        text: text.to_owned(),
        ttl_ms: SPEECH_MIN_TTL_MS,
        style,
        expected_scenario_revision: None,
        timeout_ms: None,
    };
    req.validate().map_err(|error| error.to_string())?;
    let trimmed = actor.trim();
    let state = scenario.scene_state_snapshot(1, false);
    if !state.actors.iter().any(|a| a.id == trimmed) {
        return Err(format!(
            "say on {actor:?} failed: actor {trimmed:?} is not currently present in scene"
        ));
    }
    Ok(())
}

/// Consumer of rendered frames from [`run_stage_script`].
pub(crate) trait StageFrameSink {
    fn emit_title_card(&mut self, title: &str, subtitle: Option<&str>) -> Result<(), String>;
    fn emit_stage_frame(
        &mut self,
        scenario: &HostedScenario,
        caption: Option<&str>,
    ) -> Result<(), String>;
}

thread_local! {
    static FILM_WINDOWS: RefCell<Vec<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(Vec::new()) };
}

/// Process-wide Slint software platform used by `engine-client --film`.
/// Uses `RepaintBufferType::NewBuffer` so repeated renders into our output
/// pixel buffer always paint every pixel cleanly.
struct ThreadLocalSoftwarePlatform;

impl Platform for ThreadLocalSoftwarePlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        FILM_WINDOWS.with(|windows| windows.borrow_mut().push(window.clone()));
        Ok(window)
    }
}

static PLATFORM_INSTALLED: OnceLock<Result<(), String>> = OnceLock::new();

fn ensure_software_platform() -> Result<(), String> {
    PLATFORM_INSTALLED
        .get_or_init(|| {
            slint::platform::set_platform(Box::new(ThreadLocalSoftwarePlatform))
                .map_err(|error| format!("failed to install Slint software platform: {error}"))
        })
        .clone()
}

/// Offscreen Slint compositor rendering full-window title cards, scenario
/// raster frames, scenario text overlays, center panels, and bottom narrator
/// subtitles into packed RGB24 frames streamed straight into `VideoEncoder`.
pub(crate) struct SlintFilmSink {
    ui: MainWindow,
    window: Rc<MinimalSoftwareWindow>,
    viewport: Viewport,
    raster: RasterRenderer,
    pixels: SharedPixelBuffer<Rgb8Pixel>,
    encoder: Option<VideoEncoder>,
}

impl SlintFilmSink {
    pub(crate) fn new(width: u32, height: u32, encoder: VideoEncoder) -> Result<Self, String> {
        ensure_software_platform()?;
        let before = FILM_WINDOWS.with(|windows| windows.borrow().len());
        let ui = MainWindow::new()
            .map_err(|error| format!("failed to create MainWindow for filming: {error}"))?;
        let window = FILM_WINDOWS
            .with(|windows| windows.borrow().get(before).cloned())
            .ok_or_else(|| {
                "Slint software platform did not register a MinimalSoftwareWindow".to_owned()
            })?;
        window.set_size(PhysicalSize::new(width, height));
        ui.show()
            .map_err(|error| format!("failed to initialize offscreen MainWindow: {error}"))?;
        reset_film_window(&ui);

        Ok(Self {
            ui,
            window,
            viewport: Viewport::new(width as f32, height as f32),
            raster: RasterRenderer::new(),
            pixels: SharedPixelBuffer::new(width, height),
            encoder: Some(encoder),
        })
    }

    pub(crate) fn take_encoder(mut self) -> VideoEncoder {
        self.encoder
            .take()
            .expect("SlintFilmSink encoder already taken")
    }

    fn render_and_encode(&mut self) -> Result<(), String> {
        let width = self.pixels.width() as usize;
        let slice = self.pixels.make_mut_slice();
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.render(slice, width);
        });
        let Some(encoder) = self.encoder.as_mut() else {
            return Err("video encoder missing".into());
        };
        encoder.write_frame(self.pixels.as_bytes())
    }
}

impl StageFrameSink for SlintFilmSink {
    fn emit_title_card(&mut self, title: &str, subtitle: Option<&str>) -> Result<(), String> {
        self.ui.set_raster_visible(false);
        self.ui.set_compact_hud_visible(false);
        self.ui.set_spacewars_ui_visible(false);
        self.ui.set_film_caption_visible(false);
        self.ui.set_film_caption_text(SharedString::default());
        self.ui.set_film_title(SharedString::from(title));
        self.ui
            .set_film_subtitle(SharedString::from(subtitle.unwrap_or("")));
        self.ui.set_film_title_card_visible(true);
        self.render_and_encode()
    }

    fn emit_stage_frame(
        &mut self,
        scenario: &HostedScenario,
        caption: Option<&str>,
    ) -> Result<(), String> {
        self.ui.set_film_title_card_visible(false);
        let frames = scenario.render_frames(self.viewport);
        let layout = scenario.frame_layout();
        let image: Image = self.raster.image_from_frames_with_layout(
            &frames,
            self.viewport,
            layout,
            RasterOptions::default(),
        );
        self.ui
            .set_compact_hud_visible(layout == render::FrameLayout::PlayerViewsWithMinimaps);
        self.ui.set_native_video_visible(false);
        self.ui.set_raster_frame(image);
        self.ui.set_raster_visible(true);
        host::update_scene_primitives(
            &self.ui,
            render::raster_text_overlay(&frames, self.viewport, layout),
        );
        host::set_center_panel(&self.ui, scenario.center_panel_state(false, false, ""));

        if let Some(text) = caption.filter(|text| !text.trim().is_empty()) {
            self.ui.set_film_caption_text(SharedString::from(text));
            self.ui.set_film_caption_visible(true);
        } else {
            self.ui.set_film_caption_visible(false);
            self.ui.set_film_caption_text(SharedString::default());
        }
        self.render_and_encode()
    }
}

fn reset_film_window(ui: &MainWindow) {
    ui.set_launcher_visible(false);
    ui.set_ingame_menu_visible(false);
    ui.set_ingame_clock_visible(false);
    ui.set_ingame_controls_visible(false);
    ui.set_game_over_visible(false);
    ui.set_native_video_visible(false);
    ui.set_spacewars_ui_visible(false);
    ui.set_compact_hud_visible(false);
    ui.set_scenario_error_text(SharedString::default());
    ui.set_remote_notice(SharedString::default());
    ui.set_nes_notice(SharedString::default());
    ui.set_stations_notice(SharedString::default());
    ui.set_updates_notice(SharedString::default());
    ui.set_film_title_card_visible(false);
    ui.set_film_caption_visible(false);
    ui.set_film_caption_text(SharedString::default());
}

/// Complete outcome of executing a [`StagePlayScript`] against a sink.
pub(crate) struct FilmRunOutcome {
    pub(crate) result: FilmResult,
    pub(crate) timeline: CaptionTimeline,
}

struct SimulatedClockDriver {
    start_time: StageClockTime,
    start_date: StageClockDate,
    shared_reading: Arc<Mutex<Option<ClockReading>>>,
    last_second: u64,
}

impl SimulatedClockDriver {
    fn new(start_time: StageClockTime, start_date: StageClockDate) -> Result<Self, String> {
        let reading = reading_for_elapsed_seconds(start_time, start_date, 0)?;
        Ok(Self {
            start_time,
            start_date,
            shared_reading: Arc::new(Mutex::new(Some(reading))),
            last_second: 0,
        })
    }

    fn time_source(&self) -> ClockTimeSource {
        ClockTimeSource::Scripted(Arc::clone(&self.shared_reading))
    }

    fn sync_for_sim_tick(&mut self, sim_tick: u64) -> Result<(), String> {
        let elapsed_secs = sim_tick / SIM_HZ;
        if elapsed_secs != self.last_second {
            let reading =
                reading_for_elapsed_seconds(self.start_time, self.start_date, elapsed_secs)?;
            *self.shared_reading.lock().unwrap() = Some(reading);
            self.last_second = elapsed_secs;
        }
        Ok(())
    }
}

fn reading_for_elapsed_seconds(
    start_time: StageClockTime,
    start_date: StageClockDate,
    elapsed_seconds: u64,
) -> Result<ClockReading, String> {
    let (time, days_added) = start_time.advance_seconds(elapsed_seconds);
    let date = start_date.advance_days(days_added);
    let clock_date = ClockDate::new(date.year, date.month, date.day)
        .ok_or_else(|| format!("invalid simulated Clock date {date}"))?;
    let reading = ClockReading::new(time.hour, time.minute, time.second)
        .ok_or_else(|| format!("invalid simulated Clock time {time}"))?
        .with_date(clock_date);
    Ok(reading)
}

fn build_film_settings(script: &StagePlayScript) -> Settings {
    let mut settings = Settings::default();
    settings.video.width = script.width;
    settings.video.height = script.height;
    settings.video.show_fps = false;
    if script.scenario == "clock" {
        let cfg = script.clock.clone().unwrap_or_default();
        apply_stage_clock_settings(&mut settings, &cfg);
    }
    settings
}

fn apply_stage_clock_settings(settings: &mut Settings, cfg: &StageClockConfig) {
    if let Some(format) = cfg.time_format {
        settings.clock.time_format = format;
    }
    if let Some(show_date) = cfg.show_date {
        settings.clock.show_date = show_date;
    }
    settings.clock.event_profile = cfg.event_profile;
    settings.clock.lamps = cfg.lamps;
    if let Some(theme) = cfg.theme {
        settings.clock.theme = theme;
    }
    settings.clock.duck_brains = cfg.duck_brains;
    settings.clock.crow_brains = cfg.crow_brains;
    settings.clock.tank_brains = cfg.tank_brains;
    // Never load ambient user brain slugs unless explicitly requested via `initial_brains`.
    settings.creature_brains.clock_duck_brain = None;
    settings.creature_brains.clock_crow_brain = None;
    settings.creature_brains.clock_tank_brain = None;
    // Keep random Clock events off unless explicitly configured otherwise.
    if settings.clock.event_profile == ClockEventProfile::Off {
        settings.clock.event_profile = ClockEventProfile::Off;
    }
}

/// Runs `script` deterministically at 60 Hz simulation ticks, streaming rendered
/// frames to `sink` and scheduling narration clips via `narrator`.
pub(crate) fn run_stage_script<S: StageFrameSink, N: Narrator>(
    script: &StagePlayScript,
    sink: &mut S,
    narrator: &mut N,
) -> Result<FilmRunOutcome, String> {
    script.validate().map_err(|error| error.to_string())?;
    // Suppress ambient `SPACEWARS_*_BRAIN` env overrides so film outputs depend
    // strictly on the cue sheet's own settings and `initial_brains`.
    let _brain_env_guard = crate::creature_brain_host::AmbientBrainEnvGuard::disable_for_film();

    let viewport = Viewport::new(script.width as f32, script.height as f32);
    let settings = build_film_settings(script);

    let (mut scenario, mut clock_driver, initial_clock_time, initial_clock_date) =
        if script.scenario == "clock" {
            let cfg = script.clock.clone().unwrap_or_default();
            let start_time = cfg.time.unwrap_or(DEFAULT_CLOCK_START_TIME);
            let start_date = cfg.date.unwrap_or(DEFAULT_CLOCK_START_DATE);
            let driver = SimulatedClockDriver::new(start_time, start_date)?;
            let hosted = HostedScenario::new_clock_for_film(
                script.seed,
                &settings,
                viewport,
                driver.time_source(),
            );
            (
                hosted,
                Some(driver),
                Some(start_time.to_string()),
                Some(start_date.to_string()),
            )
        } else {
            let hosted = HostedScenario::new(
                &script.scenario,
                script.seed,
                &settings,
                viewport,
                ScenarioStartMode::Normal,
            )
            .map_err(|error| {
                format!(
                    "failed to construct scenario {:?}: {error}",
                    script.scenario
                )
            })?;
            (hosted, None, None, None)
        };

    let step_dt = match scenario.tick_model() {
        TickModel::FixedTimestep { hz: 60 } => host::fixed_step_duration(scenario.tick_model())
            .ok_or_else(|| "scenario tick model has no fixed step duration".to_owned())?,
        other => {
            return Err(format!(
                "scenario {:?} uses unsupported tick model {other:?} for deterministic 60 Hz stage filming",
                script.scenario
            ));
        }
    };

    // Apply strict initial brain bindings at tick 0 before any frames or beats.
    let mut resolved_brains = Vec::new();
    for binding in &script.initial_brains {
        let req = SceneBrainRequest::new(binding.actor.clone(), binding.brain.clone());
        let swapped = scenario
            .apply_brain_swap(&req, 1, false, None)
            .map_err(|error| {
                format!(
                    "initial_brains swap for {:?} -> {:?} failed: {}",
                    binding.actor, binding.brain, error.message
                )
            })?;
        record_resolved_brain(
            &mut resolved_brains,
            FilmResolvedBrain {
                actor: swapped.actor,
                controller: swapped.controller,
                brain: swapped.brain,
            },
        );
    }
    record_effective_initial_brains(&scenario, &mut resolved_brains);

    let frame_stride = u64::from(SIM_HZ as u32 / script.fps);
    let max_video_ticks = seconds_to_sim_ticks(script.max_duration_seconds);
    let title_card_frames =
        (f64::from(script.title_card_seconds) * f64::from(script.fps)).round() as u64;
    let title_card_ticks = title_card_frames.saturating_mul(frame_stride);
    if title_card_ticks > max_video_ticks {
        return Err("title_card_seconds exceeds max_duration_seconds".into());
    }

    let mut total_frames = 0u64;
    let mut stage_frames = 0u64;
    for _ in 0..title_card_frames {
        sink.emit_title_card(&script.title, script.subtitle.as_deref())?;
        total_frames += 1;
    }

    let mut sim_tick = 0u64;
    let mut video_tick = title_card_ticks;
    let mut neutral_input = ClientInput::default();
    let mut leases: BTreeMap<String, StageLeaseBinding> = BTreeMap::new();
    let mut timeline = CaptionTimeline::default();
    let mut bubbles = BubbleScheduler::default();
    let mut beats_completed = 0usize;
    let mut failure: Option<FilmBeatFailure> = None;

    let mut step_one_tick = |scenario: &mut HostedScenario,
                             clock_driver: &mut Option<SimulatedClockDriver>,
                             sink: &mut S,
                             timeline: &CaptionTimeline,
                             bubbles: &mut BubbleScheduler,
                             sim_tick: &mut u64,
                             video_tick: &mut u64,
                             total_frames: &mut u64,
                             stage_frames: &mut u64|
     -> Result<(), String> {
        if *video_tick >= max_video_ticks {
            return Err(format!(
                "script exceeded max_duration_seconds ({:.1}s)",
                script.max_duration_seconds
            ));
        }
        if let Some(driver) = clock_driver.as_mut() {
            driver.sync_for_sim_tick(*sim_tick)?;
        }
        let actions = scenario.actions(&mut neutral_input, false, &[]);
        scenario.step(&actions, step_dt);
        *sim_tick += 1;
        *video_tick += 1;
        bubbles.sync(*video_tick, scenario, clock_driver, *sim_tick)?;

        if (*sim_tick).is_multiple_of(frame_stride) {
            let caption = if script.narration.subtitle_bar {
                timeline.active_subtitle(*video_tick)
            } else {
                None
            };
            sink.emit_stage_frame(scenario, caption)?;
            *total_frames += 1;
            *stage_frames += 1;
        }
        Ok(())
    };

    'beats: for (beat_index, beat) in script.beats.iter().enumerate() {
        let beat_outcome: Result<(), String> = match beat {
            StageBeat::Parallel { beats } => {
                let mut err = None;
                for sub in beats {
                    if let Err(message) = execute_instant_beat(
                        sub,
                        script,
                        narrator,
                        &mut timeline,
                        &mut bubbles,
                        video_tick,
                        &mut scenario,
                        &mut clock_driver,
                        sim_tick,
                        &mut leases,
                        &mut resolved_brains,
                    ) {
                        err = Some(message);
                        break;
                    }
                }
                err.map_or(Ok(()), Err)
            }
            StageBeat::Trigger { .. }
            | StageBeat::Direct { .. }
            | StageBeat::Clear { .. }
            | StageBeat::Brain { .. } => execute_instant_beat(
                beat,
                script,
                narrator,
                &mut timeline,
                &mut bubbles,
                video_tick,
                &mut scenario,
                &mut clock_driver,
                sim_tick,
                &mut leases,
                &mut resolved_brains,
            ),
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
                // When a blocking voiced dialogue turn starts while a prior
                // non-blocking narration/dialogue clip is still speaking, wait
                // for the audio clock first so the bubble pops in sync with speech.
                let mut err = None;
                if *wait && voice.is_some() && script.narration.enabled {
                    let ready_tick = timeline.drain_until_tick();
                    while video_tick < ready_tick {
                        if let Err(message) = step_one_tick(
                            &mut scenario,
                            &mut clock_driver,
                            sink,
                            &timeline,
                            &mut bubbles,
                            &mut sim_tick,
                            &mut video_tick,
                            &mut total_frames,
                            &mut stage_frames,
                        ) {
                            err = Some(message);
                            break;
                        }
                    }
                }
                if let Some(message) = err {
                    Err(message)
                } else {
                    let voice_interval = if let Some(voice_name) = voice
                        && script.narration.enabled
                    {
                        let effective_rate = rate_wpm.unwrap_or(script.narration.rate_wpm);
                        match narrator.synthesize(
                            text,
                            voice_name,
                            effective_rate,
                            timeline.clip_count(),
                        ) {
                            Ok(pcm) if !pcm.is_empty() => {
                                let (start_tick, end_tick) = timeline.schedule_dialogue(
                                    video_tick,
                                    pcm,
                                    script.narration.pad_seconds,
                                    *hold_seconds,
                                );
                                Ok(Some((start_tick, end_tick)))
                            }
                            // Empty synthesis (e.g. punctuation-only text) falls
                            // back cleanly to a silent readable bubble without
                            // marking the film as narrated.
                            Ok(_) => Ok(None),
                            Err(message) => Err(message),
                        }
                    } else {
                        Ok(None)
                    };
                    match voice_interval {
                        Ok(Some((start_tick, end_tick))) => {
                            let sched_res = bubbles.schedule(
                                actor,
                                text,
                                *style,
                                start_tick,
                                end_tick,
                                video_tick,
                                &mut scenario,
                                &mut clock_driver,
                                sim_tick,
                            );
                            if let Err(message) = sched_res {
                                Err(message)
                            } else if *wait {
                                let mut step_err = None;
                                while video_tick < end_tick {
                                    if let Err(message) = step_one_tick(
                                        &mut scenario,
                                        &mut clock_driver,
                                        sink,
                                        &timeline,
                                        &mut bubbles,
                                        &mut sim_tick,
                                        &mut video_tick,
                                        &mut total_frames,
                                        &mut stage_frames,
                                    ) {
                                        step_err = Some(message);
                                        break;
                                    }
                                }
                                step_err.map_or(Ok(()), Err)
                            } else {
                                Ok(())
                            }
                        }
                        Ok(None) => {
                            if *wait {
                                let wait_ticks = hold_seconds
                                    .map(seconds_to_sim_ticks)
                                    .unwrap_or_else(|| {
                                        (u64::from(*ttl_ms) * SIM_HZ).div_ceil(1000).max(1)
                                    })
                                    .max(1);
                                let target_end = video_tick.saturating_add(wait_ticks);
                                let sched_res = bubbles.schedule(
                                    actor,
                                    text,
                                    *style,
                                    video_tick,
                                    target_end,
                                    video_tick,
                                    &mut scenario,
                                    &mut clock_driver,
                                    sim_tick,
                                );
                                if let Err(message) = sched_res {
                                    Err(message)
                                } else {
                                    let mut step_err = None;
                                    while video_tick < target_end {
                                        if let Err(message) = step_one_tick(
                                            &mut scenario,
                                            &mut clock_driver,
                                            sink,
                                            &timeline,
                                            &mut bubbles,
                                            &mut sim_tick,
                                            &mut video_tick,
                                            &mut total_frames,
                                            &mut stage_frames,
                                        ) {
                                            step_err = Some(message);
                                            break;
                                        }
                                    }
                                    step_err.map_or(Ok(()), Err)
                                }
                            } else {
                                let apply_res = apply_say_beat(
                                    actor,
                                    text,
                                    *ttl_ms,
                                    *style,
                                    &mut scenario,
                                    &mut clock_driver,
                                    sim_tick,
                                );
                                if apply_res.is_ok() {
                                    bubbles.note_external_say(actor);
                                }
                                apply_res
                            }
                        }
                        Err(message) => Err(message),
                    }
                }
            }
            StageBeat::Caption {
                text,
                voice,
                rate_wpm,
                wait,
                hold_seconds,
            } => {
                let effective_voice = voice.as_deref().unwrap_or(&script.narration.voice);
                let effective_rate = rate_wpm.unwrap_or(script.narration.rate_wpm);
                let pcm_result = if script.narration.enabled {
                    narrator
                        .synthesize(text, effective_voice, effective_rate, timeline.clip_count())
                        .map(Some)
                } else {
                    Ok(None)
                };
                match pcm_result {
                    Ok(pcm) => {
                        let end_tick = timeline.schedule(
                            video_tick,
                            text.trim().to_owned(),
                            pcm,
                            script.narration.pad_seconds,
                            *hold_seconds,
                        );
                        if *wait {
                            let mut err = None;
                            while video_tick < end_tick {
                                if let Err(message) = step_one_tick(
                                    &mut scenario,
                                    &mut clock_driver,
                                    sink,
                                    &timeline,
                                    &mut bubbles,
                                    &mut sim_tick,
                                    &mut video_tick,
                                    &mut total_frames,
                                    &mut stage_frames,
                                ) {
                                    err = Some(message);
                                    break;
                                }
                            }
                            err.map_or(Ok(()), Err)
                        } else {
                            Ok(())
                        }
                    }
                    Err(message) => Err(message),
                }
            }
            StageBeat::Hold { seconds } => {
                let ticks = seconds_to_sim_ticks(*seconds);
                let mut err = None;
                for _ in 0..ticks {
                    if let Err(message) = step_one_tick(
                        &mut scenario,
                        &mut clock_driver,
                        sink,
                        &timeline,
                        &mut bubbles,
                        &mut sim_tick,
                        &mut video_tick,
                        &mut total_frames,
                        &mut stage_frames,
                    ) {
                        err = Some(message);
                        break;
                    }
                }
                err.map_or(Ok(()), Err)
            }
            StageBeat::Wait {
                condition,
                timeout_seconds,
                label: _,
            } => {
                let timeout_ticks = seconds_to_sim_ticks(*timeout_seconds);
                let mut matched =
                    condition.matches(&scenario.scene_state_snapshot(1, false), &leases);
                let mut stepped = 0u64;
                let mut err = None;
                while !matched && stepped < timeout_ticks {
                    if let Err(message) = step_one_tick(
                        &mut scenario,
                        &mut clock_driver,
                        sink,
                        &timeline,
                        &mut bubbles,
                        &mut sim_tick,
                        &mut video_tick,
                        &mut total_frames,
                        &mut stage_frames,
                    ) {
                        err = Some(message);
                        break;
                    }
                    stepped += 1;
                    matched = condition.matches(&scenario.scene_state_snapshot(1, false), &leases);
                }
                if let Some(message) = err {
                    Err(message)
                } else if matched {
                    Ok(())
                } else {
                    let snapshot = scenario.scene_state_snapshot(1, false);
                    Err(format!(
                        "wait timed out after {timeout_seconds:.2}s for ({}); {}",
                        condition.description(),
                        condition.timeout_diagnostics(&snapshot, &leases)
                    ))
                }
            }
        };

        if let Err(message) = beat_outcome {
            let label = match beat {
                StageBeat::Wait { label, .. } => label.clone(),
                _ => None,
            };
            failure = Some(FilmBeatFailure {
                beat_index,
                beat_type: beat.kind_name().into(),
                label,
                message,
                tick: sim_tick,
                elapsed_ms: (video_tick * 1000) / SIM_HZ,
            });
            break 'beats;
        }
        beats_completed += 1;
    }

    // Drain any non-blocking (`wait: false`) captions and audio so speech is
    // never cut off prematurely at the end of a successful play.
    if failure.is_none() {
        let drain_target = timeline.drain_until_tick();
        while video_tick < drain_target {
            if let Err(message) = step_one_tick(
                &mut scenario,
                &mut clock_driver,
                sink,
                &timeline,
                &mut bubbles,
                &mut sim_tick,
                &mut video_tick,
                &mut total_frames,
                &mut stage_frames,
            ) {
                failure = Some(FilmBeatFailure {
                    beat_index: script.beats.len().saturating_sub(1),
                    beat_type: "drain".into(),
                    label: Some("drain pending narration".into()),
                    message,
                    tick: sim_tick,
                    elapsed_ms: (video_tick * 1000) / SIM_HZ,
                });
                break;
            }
        }
    }

    // Ensure every successful play emits at least one stage frame (even after a
    // title card with an instant-only or sub-stride hold) AND covers any
    // residual simulation ticks not aligned to `frame_stride` so tail narration
    // audio is never truncated by frame-rate rounding.
    if failure.is_none() && (stage_frames == 0 || !sim_tick.is_multiple_of(frame_stride)) {
        let caption = if script.narration.subtitle_bar {
            timeline.active_subtitle(video_tick)
        } else {
            None
        };
        sink.emit_stage_frame(&scenario, caption)?;
        total_frames += 1;
        stage_frames += 1;
    }
    let _ = stage_frames;

    let duration_seconds = total_frames as f64 / f64::from(script.fps);
    let ok = failure.is_none();
    let result = FilmResult {
        schema_version: STAGE_PLAY_SCHEMA_VERSION,
        ok,
        title: script.title.clone(),
        scenario: script.scenario.clone(),
        seed: script.seed,
        width: script.width,
        height: script.height,
        fps: script.fps,
        narrated: script.narration.enabled && timeline.has_audio(),
        narration_backend: (script.narration.enabled && timeline.has_audio())
            .then(|| narrator.backend_label())
            .flatten(),
        narration_voice: script
            .narration
            .enabled
            .then(|| script.narration.voice.clone()),
        initial_clock_time,
        initial_clock_date,
        resolved_brains,
        title_card_frames,
        sim_ticks: sim_tick,
        total_frames,
        duration_seconds,
        beats_completed,
        total_beats: script.beats.len(),
        output_path: None,
        partial_output_path: None,
        failure,
    };

    Ok(FilmRunOutcome { result, timeline })
}

fn apply_say_beat(
    actor: &str,
    text: &str,
    ttl_ms: u32,
    style: spacewars_control::SpeechBubbleStyle,
    scenario: &mut HostedScenario,
    clock_driver: &mut Option<SimulatedClockDriver>,
    sim_tick: u64,
) -> Result<(), String> {
    if let Some(driver) = clock_driver.as_mut() {
        driver.sync_for_sim_tick(sim_tick)?;
    }
    let req = SceneSayRequest {
        schema_version: SCENE_STATE_SCHEMA_VERSION,
        actor: actor.to_owned(),
        text: text.to_owned(),
        ttl_ms,
        style,
        expected_scenario_revision: None,
        timeout_ms: None,
    };
    req.validate().map_err(|error| error.to_string())?;
    scenario
        .apply_say(&req, 1, false)
        .map_err(|error| format!("say on {actor:?} failed: {}", error.message))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_instant_beat<N: Narrator>(
    beat: &StageBeat,
    script: &StagePlayScript,
    narrator: &mut N,
    timeline: &mut CaptionTimeline,
    bubbles: &mut BubbleScheduler,
    video_tick: u64,
    scenario: &mut HostedScenario,
    clock_driver: &mut Option<SimulatedClockDriver>,
    sim_tick: u64,
    leases: &mut BTreeMap<String, StageLeaseBinding>,
    resolved_brains: &mut Vec<FilmResolvedBrain>,
) -> Result<(), String> {
    if let Some(driver) = clock_driver.as_mut() {
        driver.sync_for_sim_tick(sim_tick)?;
    }

    match beat {
        StageBeat::Trigger {
            event,
            crow_count,
            flat_stage,
            entry_side,
        } => {
            let req = ClockTriggerRequest {
                schema_version: CLOCK_STATE_SCHEMA_VERSION,
                event: *event,
                expected_scenario_revision: 1,
                expected_event_id: 0,
                crow_count: *crow_count,
                flat_stage: *flat_stage,
                entry_side: *entry_side,
            };
            req.validate().map_err(|error| error.to_string())?;
            if !scenario.apply_clock_trigger(&req) {
                return Err(format!(
                    "Clock trigger {} was refused (blocked or busy at tick {sim_tick})",
                    event.as_str()
                ));
            }
            Ok(())
        }
        StageBeat::Direct {
            actor,
            goal,
            save_lease_as,
        } => {
            let req = SceneDirectRequest::new(actor.clone(), goal.clone());
            let result = scenario
                .apply_direct(&req, 1, false, None)
                .map_err(|error| format!("direct on {actor:?} failed: {}", error.message))?;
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
            ..
        } => {
            if let Some(voice_name) = voice
                && script.narration.enabled
            {
                let effective_rate = rate_wpm.unwrap_or(script.narration.rate_wpm);
                let pcm =
                    narrator.synthesize(text, voice_name, effective_rate, timeline.clip_count())?;
                if !pcm.is_empty() {
                    let (start_tick, end_tick) = timeline.schedule_dialogue(
                        video_tick,
                        pcm,
                        script.narration.pad_seconds,
                        None,
                    );
                    return bubbles.schedule(
                        actor,
                        text,
                        *style,
                        start_tick,
                        end_tick,
                        video_tick,
                        scenario,
                        clock_driver,
                        sim_tick,
                    );
                }
            }
            apply_say_beat(
                actor,
                text,
                *ttl_ms,
                *style,
                scenario,
                clock_driver,
                sim_tick,
            )?;
            bubbles.note_external_say(actor);
            Ok(())
        }
        StageBeat::Clear { actor } => {
            let req = SceneClearRequest::new(actor.clone());
            scenario
                .apply_clear(&req, 1, false, None)
                .map_err(|error| format!("clear lease failed: {}", error.message))?;
            bubbles.note_clear(actor.as_deref());
            Ok(())
        }
        StageBeat::Brain { actor, brain } => {
            let req = SceneBrainRequest::new(actor.clone(), brain.clone());
            let result = scenario
                .apply_brain_swap(&req, 1, false, None)
                .map_err(|error| {
                    format!(
                        "brain swap on {actor:?} -> {brain:?} failed: {}",
                        error.message
                    )
                })?;
            record_resolved_brain(
                resolved_brains,
                FilmResolvedBrain {
                    actor: result.actor,
                    controller: result.controller,
                    brain: result.brain,
                },
            );
            Ok(())
        }
        other => Err(format!(
            "unexpected non-instant beat {:?} in instant executor",
            other.kind_name()
        )),
    }
}

fn record_resolved_brain(list: &mut Vec<FilmResolvedBrain>, item: FilmResolvedBrain) {
    if let Some(existing) = list.iter_mut().find(|entry| entry.actor == item.actor) {
        *existing = item;
    } else {
        list.push(item);
    }
}

fn record_effective_initial_brains(
    scenario: &HostedScenario,
    resolved: &mut Vec<FilmResolvedBrain>,
) {
    let snapshot = scenario.scene_state_snapshot(1, false);
    if let Some(clock) = snapshot.clock {
        for (actor, label) in [
            ("clock.duck", clock.configured_brains.duck),
            ("clock.crow", clock.configured_brains.crow),
            ("clock.tank", clock.configured_brains.tank),
        ] {
            if !resolved.iter().any(|entry| entry.actor == actor) {
                let controller = if label == "scripted" {
                    spacewars_control::SceneActorController::Scripted
                } else {
                    spacewars_control::SceneActorController::C3
                };
                resolved.push(FilmResolvedBrain {
                    actor: actor.into(),
                    controller,
                    brain: Some(label),
                });
            }
        }
    }
    for actor in snapshot.actors {
        if !resolved.iter().any(|entry| entry.actor == actor.id) {
            resolved.push(FilmResolvedBrain {
                actor: actor.id,
                controller: actor.controller,
                brain: actor.brain,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::{
        DirectorDirective, DirectorGoal, DirectorTarget, StageNarrationConfig, StageWaitCondition,
    };

    #[derive(Default)]
    struct RecordingSink {
        title_frames: u64,
        stage_frames: u64,
        captions_seen: Vec<Option<String>>,
        last_time_label: Option<String>,
        actor_snapshots: Vec<Vec<(String, [i32; 2])>>,
        actor_speech_snapshots: Vec<Vec<(String, String)>>,
    }

    impl StageFrameSink for RecordingSink {
        fn emit_title_card(&mut self, _title: &str, _subtitle: Option<&str>) -> Result<(), String> {
            self.title_frames += 1;
            Ok(())
        }

        fn emit_stage_frame(
            &mut self,
            scenario: &HostedScenario,
            caption: Option<&str>,
        ) -> Result<(), String> {
            self.stage_frames += 1;
            self.captions_seen.push(caption.map(str::to_owned));
            let state = scenario.scene_state_snapshot(1, false);
            if let Some(clock) = state.clock {
                self.last_time_label = clock.time_label;
            }
            let poses = state
                .actors
                .iter()
                .map(|actor| {
                    (
                        actor.id.clone(),
                        [
                            (actor.pos[0] * 100.0).round() as i32,
                            (actor.pos[1] * 100.0).round() as i32,
                        ],
                    )
                })
                .collect();
            let speech = state
                .actors
                .iter()
                .filter_map(|actor| {
                    actor
                        .saying
                        .as_ref()
                        .map(|text| (actor.id.clone(), text.clone()))
                })
                .collect();
            self.actor_snapshots.push(poses);
            self.actor_speech_snapshots.push(speech);
            Ok(())
        }
    }

    struct MockNarrator {
        samples_per_clip: usize,
    }

    impl Narrator for MockNarrator {
        fn synthesize(
            &mut self,
            _text: &str,
            _voice: &str,
            _rate_wpm: u16,
            _clip_index: usize,
        ) -> Result<Vec<i16>, String> {
            Ok(vec![500i16; self.samples_per_clip])
        }
    }

    #[test]
    fn example_clock_play_runs_deterministically_end_to_end() {
        let mut play = StagePlayScript::example_clock_play();
        play.title_card_seconds = 1.0;

        let mut sink_a = RecordingSink::default();
        let mut narrator_a = MockNarrator {
            samples_per_clip: 11_025, // 0.5 s
        };
        let run_a = run_stage_script(&play, &mut sink_a, &mut narrator_a).unwrap();
        assert!(
            run_a.result.ok,
            "example Clock play should complete cleanly: {:?}",
            run_a.result.failure
        );
        assert_eq!(run_a.result.title_card_frames, 30);
        assert_eq!(sink_a.title_frames, 30);
        assert!(run_a.result.narrated);
        assert_eq!(run_a.result.beats_completed, play.beats.len());
        assert!(
            sink_a
                .captions_seen
                .iter()
                .any(|c| c.as_deref().is_some_and(|s| s.contains("twin spotlights"))),
            "narrator subtitles should appear during narrated captions"
        );
        // Clock started at 20:15:00 and advanced by several simulated seconds.
        assert_ne!(sink_a.last_time_label.as_deref(), Some("20:15:00"));

        // Re-running the exact same script with the same seed must match bit-for-bit.
        let mut sink_b = RecordingSink::default();
        let mut narrator_b = MockNarrator {
            samples_per_clip: 11_025,
        };
        let run_b = run_stage_script(&play, &mut sink_b, &mut narrator_b).unwrap();
        assert_eq!(run_a.result.sim_ticks, run_b.result.sim_ticks);
        assert_eq!(run_a.result.total_frames, run_b.result.total_frames);
        assert_eq!(sink_a.actor_snapshots, sink_b.actor_snapshots);
    }

    #[test]
    fn spacewars_normal_mode_steps_synchronously_with_direct_and_say() {
        let script = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Spacewars Orbit".into(),
            subtitle: None,
            scenario: "spacewars".into(),
            seed: 9,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 15.0,
            title_card_seconds: 0.5,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig {
                enabled: false,
                ..Default::default()
            },
            beats: vec![
                StageBeat::Wait {
                    condition: Box::new(StageWaitCondition {
                        actor_present: Some("spacewars.ship:0".into()),
                        ..Default::default()
                    }),
                    timeout_seconds: 2.0,
                    label: Some("ship 0 ready".into()),
                },
                StageBeat::Parallel {
                    beats: vec![
                        StageBeat::Direct {
                            actor: "spacewars.ship:0".into(),
                            goal: DirectorGoal::new(
                                DirectorDirective::Hold,
                                DirectorTarget::SelfPos,
                                3000,
                            ),
                            save_lease_as: Some("hold_ship".into()),
                        },
                        StageBeat::Say {
                            actor: "spacewars.ship:0".into(),
                            text: "Standing by!".into(),
                            ttl_ms: 2000,
                            style: spacewars_control::SpeechBubbleStyle::Speech,
                            voice: None,
                            rate_wpm: None,
                            wait: false,
                            hold_seconds: None,
                        },
                    ],
                },
                StageBeat::Hold { seconds: 1.0 },
            ],
        };

        let mut sink = RecordingSink::default();
        let mut narrator = MockNarrator {
            samples_per_clip: 0,
        };
        let outcome = run_stage_script(&script, &mut sink, &mut narrator).unwrap();
        assert!(
            outcome.result.ok,
            "unexpected failure: {:?}",
            outcome.result.failure
        );
        assert_eq!(outcome.result.title_card_frames, 15);
        assert_eq!(outcome.result.sim_ticks, 60);
        assert_eq!(outcome.result.total_frames, 45);
    }

    #[test]
    fn wait_timeout_and_max_duration_return_structured_failures() {
        let mut timeout_script = StagePlayScript::example_clock_play();
        timeout_script.title_card_seconds = 0.0;
        timeout_script.narration.enabled = false;
        timeout_script.beats = vec![StageBeat::Wait {
            condition: Box::new(StageWaitCondition {
                actor_present: Some("clock.duck".into()),
                ..Default::default()
            }),
            timeout_seconds: 0.5,
            label: Some("impossible duck".into()),
        }];
        let mut sink = RecordingSink::default();
        let mut narrator = MockNarrator {
            samples_per_clip: 0,
        };
        let outcome = run_stage_script(&timeout_script, &mut sink, &mut narrator).unwrap();
        assert!(!outcome.result.ok);
        let failure = outcome.result.failure.unwrap();
        assert_eq!(failure.beat_index, 0);
        assert_eq!(failure.label.as_deref(), Some("impossible duck"));
        assert!(failure.message.contains("timed out"));

        let mut cap_script = timeout_script;
        cap_script.max_duration_seconds = 1.0;
        cap_script.beats = vec![StageBeat::Hold { seconds: 3.0 }];
        let mut sink2 = RecordingSink::default();
        let outcome2 = run_stage_script(&cap_script, &mut sink2, &mut narrator).unwrap();
        assert!(!outcome2.result.ok);
        assert!(
            outcome2
                .result
                .failure
                .unwrap()
                .message
                .contains("max_duration_seconds")
        );
    }

    #[test]
    fn non_blocking_caption_drains_cleanly_after_final_beat() {
        let script = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Drain Test".into(),
            subtitle: None,
            scenario: "clock".into(),
            seed: 1,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 20.0,
            title_card_seconds: 0.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig {
                enabled: true,
                pad_seconds: 0.5,
                ..Default::default()
            },
            beats: vec![
                StageBeat::Caption {
                    text: "This line keeps speaking past the short hold.".into(),
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
                StageBeat::Hold { seconds: 0.5 },
            ],
        };
        let mut sink = RecordingSink::default();
        // 2.0 s speech clip (44,100 samples = 120 ticks) + 0.5 s pad (30 ticks) = 150 ticks.
        let mut narrator = MockNarrator {
            samples_per_clip: 44_100,
        };
        let outcome = run_stage_script(&script, &mut sink, &mut narrator).unwrap();
        assert!(outcome.result.ok);
        assert_eq!(outcome.result.sim_ticks, 150);
        assert_eq!(outcome.result.total_frames, 75);
    }

    #[test]
    fn early_exit_during_duck_entry_still_records_terminal_arrived() {
        // B3 regression: issuing exit immediately after duck trigger (before
        // the duck finishes entering through the doorway) transiently hits
        // `Blocked`, then becomes `Active` and must record terminal `arrived`.
        let mut play = StagePlayScript::example_clock_play();
        play.title_card_seconds = 0.0;
        play.narration.enabled = false;
        play.beats = vec![
            StageBeat::Trigger {
                event: engine_common::ClockEventKind::Duck,
                crow_count: None,
                flat_stage: Some(true),
                entry_side: Some(spacewars_control::DirectorExitSide::Left),
            },
            StageBeat::Direct {
                actor: "clock.duck".into(),
                goal: DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: spacewars_control::DirectorExitSide::Right,
                    },
                    15_000,
                ),
                save_lease_as: Some("leave".into()),
            },
            StageBeat::Wait {
                condition: Box::new(StageWaitCondition {
                    lease_ref: Some("leave".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                }),
                timeout_seconds: 12.0,
                label: Some("early exit arrives".into()),
            },
        ];

        let mut sink = RecordingSink::default();
        let mut narrator = MockNarrator {
            samples_per_clip: 0,
        };
        let outcome = run_stage_script(&play, &mut sink, &mut narrator).unwrap();
        assert!(
            outcome.result.ok,
            "early duck exit must resolve to arrived rather than freezing transient blocked: {:?}",
            outcome.result.failure
        );
    }

    #[test]
    fn short_play_emits_stage_frame_and_zero_pad_narration_is_never_truncated() {
        // N2 regression 1: 15 fps + 1s title card + 0.05s hold (3 ticks < stride 4)
        // must emit at least one stage frame beyond the title card.
        let short = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Short".into(),
            subtitle: None,
            scenario: "clock".into(),
            seed: 1,
            width: 640,
            height: 360,
            fps: 15,
            max_duration_seconds: 10.0,
            title_card_seconds: 1.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig {
                enabled: false,
                ..Default::default()
            },
            beats: vec![StageBeat::Hold { seconds: 0.05 }],
        };
        let mut sink = RecordingSink::default();
        let mut narrator = MockNarrator {
            samples_per_clip: 0,
        };
        let outcome = run_stage_script(&short, &mut sink, &mut narrator).unwrap();
        assert!(outcome.result.ok);
        assert_eq!(sink.title_frames, 15);
        assert!(
            sink.stage_frames >= 1,
            "sub-stride hold after title card must still emit a stage frame"
        );

        // N2 regression 2: zero-padding 25,350-sample clip must fit completely
        // inside the emitted video duration at every supported framerate.
        for fps in [15u32, 20, 30, 60] {
            let narrated = StagePlayScript {
                schema_version: STAGE_PLAY_SCHEMA_VERSION,
                title: "Audio Fit".into(),
                subtitle: None,
                scenario: "clock".into(),
                seed: 1,
                width: 640,
                height: 360,
                fps,
                max_duration_seconds: 10.0,
                title_card_seconds: 0.0,
                clock: None,
                initial_brains: Vec::new(),
                narration: StageNarrationConfig {
                    enabled: true,
                    pad_seconds: 0.0,
                    ..Default::default()
                },
                beats: vec![StageBeat::Caption {
                    text: "Exact fit.".into(),
                    voice: None,
                    rate_wpm: None,
                    wait: true,
                    hold_seconds: None,
                }],
            };
            let mut s = RecordingSink::default();
            let mut n = MockNarrator {
                samples_per_clip: 25_350,
            };
            let out = run_stage_script(&narrated, &mut s, &mut n).unwrap();
            assert!(out.result.ok);
            let audio_capacity = engine_client::film_media::audio::samples_for_video_frames(
                out.result.total_frames,
                fps,
            );
            assert!(
                audio_capacity >= 25_350,
                "fps={fps}: video audio capacity {audio_capacity} truncated 25,350-sample clip"
            );
        }
    }

    #[test]
    fn rendered_speech_bubbles_and_caption_bar_containment_and_sizing() {
        use crate::director::{SpeechBubbleTable, overlay_speech_bubbles};
        use engine_common::{Camera2, RenderFrame, RenderPoint};
        use spacewars_control::{
            SceneActor, SceneActorController, SceneActorKind, SceneState, SpeechBubbleStyle,
        };

        ensure_software_platform().expect("install Slint software platform");
        let ui = MainWindow::new().expect("create MainWindow");
        ui.show().expect("show MainWindow");
        let window = FILM_WINDOWS
            .with(|windows| windows.borrow().last().cloned())
            .expect("film software window");
        let (width, height) = (640u32, 360u32);
        window.set_size(PhysicalSize::new(width, height));
        reset_film_window(&ui);

        let viewport = Viewport::new(width as f32, height as f32);
        let mut raster = RasterRenderer::new();
        let mut bg_buf = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        let mut fg_buf = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);

        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 1,
            paused: false,
            game_over: false,
            clock: None,
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: [0.0, -4.0],
                vel: [0.0, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: None,
                controller: SceneActorController::Scripted,
                brain: Some("scripted".into()),
                facing: Some("right".into()),
                saying: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
        };

        for sample in [
            "11111111111111111111",
            "11:11:11 11/11/1111",
            "WWWWWWWWWWWWWWWWWWWW",
        ] {
            let mut bubbles = SpeechBubbleTable::default();
            bubbles
                .set("clock.duck", sample, SpeechBubbleStyle::Speech, 4000)
                .unwrap();
            let mut frames = vec![RenderFrame::new(Camera2::new(RenderPoint::ZERO, 60.0))];
            overlay_speech_bubbles(
                &mut frames,
                viewport,
                render::FrameLayout::EqualHorizontal,
                &state,
                &bubbles,
            );
            let image = raster.image_from_frames_with_layout(
                &frames,
                viewport,
                render::FrameLayout::EqualHorizontal,
                RasterOptions::default(),
            );
            ui.set_raster_frame(image);
            ui.set_raster_visible(true);

            // Pass 1: bubble polygon background without text overlay.
            host::update_scene_primitives(&ui, Vec::new());
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.render(bg_buf.make_mut_slice(), width as usize);
            });

            // Pass 2: same bubble with Slint text overlay enabled.
            let overlay = render::raster_text_overlay(
                &frames,
                viewport,
                render::FrameLayout::EqualHorizontal,
            );
            assert!(
                !overlay.is_empty(),
                "sample {sample:?} produced no text primitives"
            );
            host::update_scene_primitives(&ui, overlay);
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.render(fg_buf.make_mut_slice(), width as usize);
            });

            let mut changed_inside = 0usize;
            let mut changed_outside = 0usize;
            for (bg, fg) in bg_buf.as_slice().iter().zip(fg_buf.as_slice().iter()) {
                if bg == fg {
                    continue;
                }
                // Cream speech bubble fill pixels are bright (> 200 across RGB);
                // outside scene pixels are near black (< 40).
                if bg.r > 200 && bg.g > 200 && bg.b > 190 {
                    changed_inside += 1;
                } else {
                    changed_outside += 1;
                }
            }
            assert!(
                changed_inside > 40,
                "sample {sample:?} rendered too few text pixels inside bubble ({changed_inside})"
            );
            assert_eq!(
                changed_outside, 0,
                "sample {sample:?} leaked {changed_outside} text pixels outside the speech bubble background"
            );
        }

        // Part 2: narrator caption bar shrink-wrap + 640x240 boundary two-line fit.
        let (width, height) = (640u32, 240u32);
        window.set_size(PhysicalSize::new(width, height));
        reset_film_window(&ui);
        ui.set_raster_visible(false);
        host::update_scene_primitives(&ui, Vec::new());

        let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        let render_bounds = |caption: &str, buf: &mut SharedPixelBuffer<Rgb8Pixel>| -> (u32, u32) {
            ui.set_film_caption_text(SharedString::from(caption));
            ui.set_film_caption_visible(true);
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.render(buf.make_mut_slice(), width as usize);
            });
            let slice = buf.as_slice();
            let (mut min_x, mut max_x) = (width, 0u32);
            let (mut min_y, mut max_y) = (height, 0u32);
            for y in 0..height {
                for x in 0..width {
                    let px = slice[(y * width + x) as usize];
                    // Caption pill border/text stands out clearly above the dark window background.
                    if px.r > 40 || px.g > 40 || px.b > 50 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(
                max_x > min_x && max_y > min_y,
                "caption {caption:?} rendered empty"
            );
            (max_x - min_x + 1, max_y - min_y + 1)
        };

        // 1. Short caption shrink-wraps well below the 86% max width (550px).
        let (short_w, short_h) = render_bounds("Hi.", &mut buf);
        assert!(
            short_w < 240,
            "expected short caption pill to shrink-wrap (<240px), got {short_w}px"
        );

        // 2. Boundary two-line caption at 640x240 fits in two lines without
        //    hitting the 0.24 * 240 = 57.6px three-line truncation cap.
        let boundary_two_line =
            "Act One\nThe clock duck and two crows debate who owns the midnight stage now";
        let (two_w, two_h) = render_bounds(boundary_two_line, &mut buf);
        assert!(two_w > short_w, "expected two-line pill wider than short");
        assert!(
            two_h > short_h && two_h <= 54,
            "expected 640x240 two-line boundary caption to stay within 2-line height (got {two_h}px, short={short_h}px)"
        );
    }

    #[test]
    fn blocking_voiced_say_turns_pace_sequentially_without_subtitle_bar_or_bubble_overlap() {
        let mut play = StagePlayScript::example_clock_play();
        play.title_card_seconds = 0.0;
        play.fps = 30;
        play.narration.enabled = true;
        play.narration.pad_seconds = 0.25;
        play.beats = vec![
            StageBeat::Say {
                actor: "clock.lamp:left".into(),
                text: "First turn!".into(),
                // Default 4000ms TTL is longer than the 0.75s voiced turn, yet
                // turn 1 must clear cleanly when turn 2 starts.
                ttl_ms: 4000,
                style: spacewars_control::SpeechBubbleStyle::Speech,
                voice: Some("espeak:en-us+f3".into()),
                rate_wpm: Some(150),
                wait: true,
                hold_seconds: None,
            },
            StageBeat::Say {
                actor: "clock.lamp:right".into(),
                text: "Second turn!".into(),
                ttl_ms: 4000,
                style: spacewars_control::SpeechBubbleStyle::Shout,
                voice: Some("piper:en_US-lessac-medium".into()),
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            },
        ];

        let mut sink = RecordingSink::default();
        // 11,025 samples = 0.5 s = 30 ticks + 15 ticks pad = 45 ticks per turn (90 ticks total).
        let mut narrator = MockNarrator {
            samples_per_clip: 11_025,
        };
        let out = run_stage_script(&play, &mut sink, &mut narrator).unwrap();
        assert!(
            out.result.ok,
            "unexpected failure: {:?}",
            out.result.failure
        );
        assert!(out.result.narrated);
        assert_eq!(out.result.sim_ticks, 90);
        // Character dialogue must not overwrite the bottom narrator subtitle bar.
        assert!(
            sink.captions_seen.iter().all(Option::is_none),
            "expected no narrator subtitle bar text during say-only dialogue: {:?}",
            sink.captions_seen
        );
        // Consecutive blocking turns must never visually overlap bubbles.
        for (frame_idx, active) in sink.actor_speech_snapshots.iter().enumerate() {
            assert!(
                active.len() <= 1,
                "frame {frame_idx} showed overlapping speech bubbles during sequential wait:true turns: {active:?}"
            );
        }
        let saw_first = sink.actor_speech_snapshots.iter().any(|a| {
            a.iter()
                .any(|(id, text)| id == "clock.lamp:left" && text == "First turn!")
        });
        let saw_second = sink.actor_speech_snapshots.iter().any(|a| {
            a.iter()
                .any(|(id, text)| id == "clock.lamp:right" && text == "Second turn!")
        });
        assert!(saw_first && saw_second, "expected both turns to appear");
    }

    #[test]
    fn queued_parallel_voiced_say_defers_bubble_until_audio_starts_and_refreshes_past_30s() {
        // N2 regression 1: queued voiced Parallel say after a 31s non-blocking
        // caption must NOT pop its bubble at frame 0 (and expire before speech);
        // it must pop only when its audio actually starts at t=31s.
        let mut deferred = StagePlayScript::example_clock_play();
        deferred.title_card_seconds = 0.0;
        deferred.fps = 15; // stride 4 ticks for fast simulation
        deferred.max_duration_seconds = 60.0;
        deferred.narration.enabled = true;
        deferred.narration.pad_seconds = 0.25;
        deferred.beats = vec![
            StageBeat::Caption {
                text: "Long opening caption.".into(),
                voice: None,
                rate_wpm: None,
                wait: false,
                hold_seconds: Some(31.0),
            },
            StageBeat::Parallel {
                beats: vec![StageBeat::Say {
                    actor: "clock.lamp:left".into(),
                    text: "Queued cue!".into(),
                    ttl_ms: 4000,
                    style: spacewars_control::SpeechBubbleStyle::Speech,
                    voice: Some("espeak:en-us+f3".into()),
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                }],
            },
        ];

        let mut sink = RecordingSink::default();
        let mut narrator = MockNarrator {
            samples_per_clip: 22_050, // 1.0 s speech
        };
        let out = run_stage_script(&deferred, &mut sink, &mut narrator).unwrap();
        assert!(
            out.result.ok,
            "unexpected failure: {:?}",
            out.result.failure
        );
        // First 30 seconds (450 frames @ 15fps) must have NO speech bubble yet.
        assert!(
            sink.actor_speech_snapshots[..450].iter().all(Vec::is_empty),
            "deferred voiced parallel say appeared prematurely before audio start"
        );
        // After t=31s (frame 465+), the queued bubble must appear during speech.
        let queued_visible_frames = sink.actor_speech_snapshots[465..]
            .iter()
            .filter(|a| {
                a.iter()
                    .any(|(id, text)| id == "clock.lamp:left" && text == "Queued cue!")
            })
            .count();
        assert!(
            queued_visible_frames >= 10,
            "expected queued bubble to be visible during its 1.25s audio window, saw {queued_visible_frames} frames"
        );

        // N2 regression 2: >30s continuous voiced utterance stays visible through
        // the full speech duration via automatic bubble refresh.
        let mut long_say = StagePlayScript::example_clock_play();
        long_say.title_card_seconds = 0.0;
        long_say.fps = 15;
        long_say.max_duration_seconds = 60.0;
        long_say.narration.enabled = true;
        long_say.narration.pad_seconds = 0.0;
        long_say.beats = vec![StageBeat::Say {
            actor: "clock.lamp:left".into(),
            text: "A marathon thirty-three second monologue.".into(),
            ttl_ms: 4000,
            style: spacewars_control::SpeechBubbleStyle::Speech,
            voice: Some("espeak:en-us".into()),
            rate_wpm: None,
            wait: true,
            hold_seconds: None,
        }];
        let mut long_sink = RecordingSink::default();
        // 33.0 s speech = 727,650 samples (1980 ticks = 495 frames @ 15fps)
        let mut long_narrator = MockNarrator {
            samples_per_clip: 22_050 * 33,
        };
        let long_out = run_stage_script(&long_say, &mut long_sink, &mut long_narrator).unwrap();
        assert!(long_out.result.ok);
        // Frame 480 is at 32.0s (past SPEECH_MAX_TTL_MS=30s) and must still show the bubble!
        assert!(
            long_sink.actor_speech_snapshots[480]
                .iter()
                .any(|(id, _)| id == "clock.lamp:left"),
            "long voiced bubble expired prematurely before 33s speech finished"
        );

        // N3 regression: empty PCM synthesis (e.g. Piper on "...") falls back
        // to silent hold and does not set narrated=true.
        let mut empty_say = StagePlayScript::example_clock_play();
        empty_say.title_card_seconds = 0.0;
        empty_say.fps = 30;
        empty_say.narration.enabled = true;
        empty_say.beats = vec![StageBeat::Say {
            actor: "clock.lamp:left".into(),
            text: "...".into(),
            ttl_ms: 500,
            style: spacewars_control::SpeechBubbleStyle::Thought,
            voice: Some("piper:en_US-lessac-medium".into()),
            rate_wpm: None,
            wait: true,
            hold_seconds: None,
        }];
        let mut empty_sink = RecordingSink::default();
        let mut empty_narrator = MockNarrator {
            samples_per_clip: 0,
        };
        let empty_out = run_stage_script(&empty_say, &mut empty_sink, &mut empty_narrator).unwrap();
        assert!(empty_out.result.ok);
        assert!(
            !empty_out.result.narrated,
            "zero-sample dialogue synthesis must not mark film as narrated"
        );
        assert!(
            empty_sink.actor_speech_snapshots.iter().any(|a| a
                .iter()
                .any(|(id, t)| id == "clock.lamp:left" && t == "...")),
            "empty-audio fallback should still display the speech bubble during its silent hold"
        );
    }
}
