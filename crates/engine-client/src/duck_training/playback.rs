use super::{
    backend::RunSource,
    decision::{Decision, SENSORY_PATHWAY_COUNT, compute_single_tick_attribution},
};
use crate::{
    raster::{RasterOptions, RasterRenderer},
    render::{FrameLayout, Viewport},
};
use engine_agent::{
    creature_task::{CreatureCase, CreatureEpisode, EpisodeDriver},
    duck_recipe::DuckControls,
    trainer::Replay,
};
use engine_common::{ClockDuckOutcome, CreatureTask, RenderFrame};
use scenario_clock::duck_swim::{DuckSwimCase, DuckSwimEpisode, SWIM_VISIT_TICKS};
use spacewars_ai::c3::{C3Genome, C3Lesion, C3State, DECISION_TICKS};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Inspector polls advance up to 250 ms at 4× speed (60 physics ticks), with
/// extra headroom so uncached 4× playback stays ahead across 100 ms polls.
const BUFFER_TICKS: usize = 96;
const DECISION_BUFFER: usize = BUFFER_TICKS.div_ceil(DECISION_TICKS as usize);
/// Three seconds of decision output history at 60 Hz (`DECISION_TICKS == 1`).
const SIGNAL_WINDOW_DECISIONS: usize = 180;
/// Maximum ticks advanced per UI poll while completing an asynchronous seek or
/// forward event search so the UI thread stays responsive.
pub(super) const SEEK_TICKS_PER_POLL: usize = 120;

/// Event markers placed along the Brain Inspector timeline scrubber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimelineEventKind {
    Jump = 0,
    Ledge = 1,
    Waypoint = 2,
    Terminal = 3,
    WallJump = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TimelineEvent {
    pub tick: u64,
    pub kind: TimelineEventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InspectionKey {
    pub tick: u64,
    pub decision_tick: Option<u64>,
    pub action: usize,
    pub has_error: bool,
    pub has_attr: bool,
    pub pending_seek: Option<u64>,
    pub searching_event: bool,
    pub total_ticks: u64,
    pub events_len: usize,
    pub lesion: C3Lesion,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PlaybackKey {
    Creature(String, u32, CreatureCase),
    Swim(String, u32, DuckSwimCase, bool),
}

#[derive(Clone)]
pub(super) enum PlaybackTarget {
    Recorded {
        replay: Arc<Replay>,
        source: RunSource,
    },
    LiveGenome {
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: CreatureCase,
    },
    /// Live composite bank-to-bank swim lesson with explicit water-map masking
    /// matching the candidate's qualification or run configuration. When `genome`
    /// is `None`, the replay worker loads `genome_id` asynchronously from `source`
    /// so remote heads never block the UI thread.
    LiveSwim {
        label: String,
        generation: u32,
        source: Option<RunSource>,
        genome_id: String,
        genome: Option<Arc<C3Genome>>,
        case: DuckSwimCase,
        mask_water_map: bool,
    },
    /// Loads a single archived champion genome asynchronously on the playback
    /// worker thread so entering or cycling Archive never blocks the UI thread.
    ArchiveGenome {
        label: String,
        generation: u32,
        source: RunSource,
        genome_id: String,
        case: CreatureCase,
    },
    Scripted {
        case: CreatureCase,
    },
}

impl PlaybackTarget {
    pub fn key(&self, entrance_right: bool) -> PlaybackKey {
        match self {
            Self::Recorded { replay, .. } => PlaybackKey::Creature(
                replay.genome_id.clone(),
                replay.generation,
                replay.case.with_entrance_right(entrance_right),
            ),
            Self::LiveGenome {
                generation,
                genome,
                case,
                ..
            } => PlaybackKey::Creature(
                genome.id().to_owned(),
                *generation,
                case.with_entrance_right(entrance_right),
            ),
            Self::LiveSwim {
                generation,
                genome_id,
                case,
                mask_water_map,
                ..
            } => PlaybackKey::Swim(
                genome_id.clone(),
                *generation,
                DuckSwimCase {
                    entrance_right,
                    ..*case
                },
                *mask_water_map,
            ),
            Self::ArchiveGenome {
                generation,
                genome_id,
                case,
                ..
            } => PlaybackKey::Creature(
                genome_id.clone(),
                *generation,
                case.with_entrance_right(entrance_right),
            ),
            Self::Scripted { case } => PlaybackKey::Creature(
                "scripted".into(),
                0,
                case.with_entrance_right(entrance_right),
            ),
        }
    }
}

/// Worker loop for live composite swim playback, producing full Brain Inspector
/// decisions (including quantized polar `water_cells` and `Water` attribution).
#[allow(clippy::too_many_arguments)]
fn trace_swim_genome(
    model: Arc<C3Genome>,
    case: DuckSwimCase,
    mask_water_map: bool,
    lesion: C3Lesion,
    inspect: Arc<AtomicBool>,
    seek_hint: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    tx: &SyncSender<Result<Option<Decision>, String>>,
) -> Result<(), String> {
    let mut episode = DuckSwimEpisode::new(case).map_err(str::to_owned)?;
    let sensor = episode.shared_sensor().map_err(str::to_owned)?;
    let mut held = DuckControls::default();
    let mut prev_jump = false;
    let mut brain_state = C3State::default();
    while !episode.done() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let tick = episode.progress().tick;
        let is_decision = tick.is_multiple_of(u64::from(DECISION_TICKS));
        let pending_decision = if is_decision {
            let hint = seek_hint.load(Ordering::Relaxed);
            let compute_attr = inspect.load(Ordering::Relaxed) && (hint == 0 || tick + 2 >= hint);
            let decision = Decision::read_swim(
                &episode,
                &sensor,
                &model,
                &mut brain_state,
                lesion,
                mask_water_map,
                prev_jump,
                compute_attr,
            )?;
            held = decision.applied;
            prev_jump = held.jump;
            Some(Some(decision))
        } else {
            None
        };
        let done = episode.step(held);
        if let Some(decision) = pending_decision
            && tx.send(Ok(decision)).is_err()
        {
            return Ok(());
        }
        if done.completed || done.fell || done.tick >= SWIM_VISIT_TICKS {
            return Ok(());
        }
    }
    Ok(())
}

/// Each displayed visit reads its own genome and works a few decisions ahead.
/// Dropping the receiver or setting `cancel` stops the worker immediately.
#[allow(clippy::too_many_arguments)]
fn trace_genome(
    model: Arc<C3Genome>,
    recorded: Option<Arc<Replay>>,
    case: CreatureCase,
    lesion: C3Lesion,
    inspect: Arc<AtomicBool>,
    seek_hint: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    tx: &SyncSender<Result<Option<Decision>, String>>,
) -> Result<(), String> {
    let mut episode = CreatureEpisode::new(case, EpisodeDriver::External)?;
    let sensor = episode.shared_sensor()?;
    let mut held = DuckControls::default();
    let mut prev_jump = false;
    let mut brain_state = C3State::default();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let tick = episode.progress().tick;
        let is_decision = tick.is_multiple_of(u64::from(DECISION_TICKS));
        let before_wall_jumps = episode.wall_jumps();
        let pending_decision = if is_decision {
            let hint = seek_hint.load(Ordering::Relaxed);
            // Skip expensive 9-pathway ablation on intermediate ticks during a
            // fast-forward seek; compute it again near/at the destination tick.
            let compute_attr = inspect.load(Ordering::Relaxed) && (hint == 0 || tick + 2 >= hint);
            let decision = episode
                .controls_active()
                .then(|| {
                    Decision::read(
                        &episode,
                        &sensor,
                        &model,
                        &mut brain_state,
                        lesion,
                        tick,
                        prev_jump,
                        compute_attr,
                    )
                })
                .transpose()?;
            if let Some(d) = &decision {
                held = d.applied;
                prev_jump = held.jump;
            }
            if lesion == C3Lesion::None
                && let Some(src) = &recorded
                && case == src.case
                && src.controls_at(tick) != held
            {
                return Err(format!(
                    "Recomputed controls differ from the recorded decision at tick {tick}"
                ));
            }
            Some(decision)
        } else {
            None
        };
        let outcome = episode.step(held).outcome;
        if let Some(mut decision) = pending_decision {
            if let Some(d) = &mut decision {
                let after_wall_jumps = episode.wall_jumps();
                d.wall_jumps = after_wall_jumps;
                d.wall_jumped = after_wall_jumps > before_wall_jumps;
            }
            if tx.send(Ok(decision)).is_err() {
                return Ok(());
            }
        }
        if outcome.is_some() {
            return Ok(());
        }
    }
}

fn load_model(replay: &Replay, source: &RunSource) -> Result<Arc<C3Genome>, String> {
    match replay.live_genome() {
        Some(genome) => Ok(genome),
        None => source.read_genome(&replay.genome_id),
    }
}

fn load_target_genome(target: &PlaybackTarget) -> Result<Option<Arc<C3Genome>>, String> {
    match target {
        PlaybackTarget::Recorded { replay, source } => load_model(replay, source).map(Some),
        PlaybackTarget::LiveGenome { genome, .. } => Ok(Some(Arc::clone(genome))),
        PlaybackTarget::LiveSwim {
            source,
            genome_id,
            genome,
            ..
        } => match genome {
            Some(g) => Ok(Some(Arc::clone(g))),
            None => source
                .as_ref()
                .ok_or_else(|| "Run source not available".to_owned())?
                .read_genome(genome_id)
                .map(Some),
        },
        PlaybackTarget::ArchiveGenome {
            source, genome_id, ..
        } => source.read_genome(genome_id).map(Some),
        PlaybackTarget::Scripted { .. } => Ok(None),
    }
}

enum PlaybackEpisode {
    Creature {
        case: CreatureCase,
        driver: EpisodeDriver,
        episode: CreatureEpisode,
    },
    Swim {
        case: DuckSwimCase,
        mask_water_map: bool,
        episode: DuckSwimEpisode,
    },
}

impl PlaybackEpisode {
    fn tick(&self) -> u64 {
        match self {
            Self::Creature { episode, .. } => episode.progress().tick,
            Self::Swim { episode, .. } => episode.progress().tick,
        }
    }

    fn max_total_ticks(&self) -> u64 {
        match self {
            Self::Creature { case, .. } => case.max_total_ticks(),
            Self::Swim { .. } => SWIM_VISIT_TICKS,
        }
    }

    fn width(&self) -> u16 {
        match self {
            Self::Creature { case, .. } => case.width(),
            Self::Swim { case, .. } => case.width,
        }
    }

    fn height(&self) -> u16 {
        match self {
            Self::Creature { case, .. } => case.height(),
            Self::Swim { case, .. } => case.height,
        }
    }

    fn entrance_right(&self) -> bool {
        match self {
            Self::Creature { case, .. } => case.entrance_right(),
            Self::Swim { case, .. } => case.entrance_right,
        }
    }

    fn done(&self) -> bool {
        match self {
            Self::Creature { episode, .. } => episode.progress().outcome.is_some(),
            Self::Swim { episode, .. } => episode.done(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Creature {
                case,
                driver,
                episode,
            } => {
                *episode = CreatureEpisode::new(*case, *driver).expect("validated replay case");
            }
            Self::Swim { case, episode, .. } => {
                *episode = DuckSwimEpisode::new(*case).expect("validated swim case");
            }
        }
    }

    fn render_frame(&self) -> RenderFrame {
        match self {
            Self::Creature { episode, .. } => episode.render_frame(),
            Self::Swim { episode, .. } => episode.render(),
        }
    }

    #[cfg(test)]
    fn creature_progress(&self) -> scenario_clock::duck_training::DuckProgress {
        match self {
            Self::Creature { episode, .. } => episode.progress(),
            Self::Swim { .. } => panic!("expected creature playback episode"),
        }
    }
}

struct AttributionJob {
    idx: usize,
    cancel: Arc<AtomicBool>,
    rx: Receiver<(
        usize,
        Result<([[f32; 4]; SENSORY_PATHWAY_COUNT], Arc<C3Genome>), String>,
    )>,
    handle: Option<JoinHandle<()>>,
}

pub(super) struct Playback {
    pub source: Option<Arc<Replay>>,
    target: PlaybackTarget,
    lesion: C3Lesion,
    driver: EpisodeDriver,
    episode: PlaybackEpisode,
    renderer: RasterRenderer,
    last_frame: Option<(u64, u32, u32)>,
    receiver: Option<Receiver<Result<Option<Decision>, String>>>,
    trace_cancel: Arc<AtomicBool>,
    seek_hint: Arc<AtomicU64>,
    decisions: Vec<Option<Decision>>,
    events: Vec<TimelineEvent>,
    last_recorded_event_tick: u64,
    prev_ledge: bool,
    prev_waypoints: u32,
    terminal_outcome: Option<(u64, ClockDuckOutcome)>,
    pending_seek: Option<u64>,
    pending_event_after: Option<u64>,
    attr_job: Option<AttributionJob>,
    retired_attr_handles: Vec<JoinHandle<()>>,
    pub error: Option<String>,
    pub terminal_time: Duration,
    pub shown_inspection: Option<InspectionKey>,
    loaded_genome: Option<Arc<C3Genome>>,
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.trace_cancel.store(true, Ordering::Relaxed);
        self.receiver = None;
        self.cancel_attribution_job();
        for handle in self.retired_attr_handles.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Playback {
    pub fn new(
        replay: Arc<Replay>,
        entrance_right: bool,
        source: RunSource,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let case = replay.case.with_entrance_right(entrance_right);
        let target = PlaybackTarget::Recorded {
            replay: Arc::clone(&replay),
            source: source.clone(),
        };
        let episode = CreatureEpisode::new(case, EpisodeDriver::External)?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let replay_bg = Arc::clone(&replay);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        thread::Builder::new()
            .name("duck-replay-brain".into())
            .spawn(move || {
                let res = load_model(&replay_bg, &source).and_then(|model| {
                    trace_genome(
                        model,
                        Some(replay_bg),
                        case,
                        lesion,
                        inspect,
                        hint,
                        cancel,
                        &tx,
                    )
                });
                if let Err(e) = res {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::from_parts(
            Some(replay),
            target,
            lesion,
            EpisodeDriver::External,
            PlaybackEpisode::Creature {
                case,
                driver: EpisodeDriver::External,
                episode,
            },
            Some(receiver),
            trace_cancel,
            seek_hint,
            None,
        ))
    }

    pub fn new_live(
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: CreatureCase,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::LiveGenome {
            label,
            generation,
            genome: Arc::clone(&genome),
            case,
        };
        let episode = CreatureEpisode::new(case, EpisodeDriver::External)?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let model = Arc::clone(&genome);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        thread::Builder::new()
            .name("duck-live-replay".into())
            .spawn(move || {
                if let Err(e) = trace_genome(model, None, case, lesion, inspect, hint, cancel, &tx)
                {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::from_parts(
            None,
            target,
            lesion,
            EpisodeDriver::External,
            PlaybackEpisode::Creature {
                case,
                driver: EpisodeDriver::External,
                episode,
            },
            Some(receiver),
            trace_cancel,
            seek_hint,
            Some(genome),
        ))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new_swim(
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: DuckSwimCase,
        mask_water_map: bool,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let genome_id = genome.id().to_owned();
        Self::new_swim_with_source(
            label,
            generation,
            None,
            genome_id,
            Some(genome),
            case,
            mask_water_map,
            lesion,
            inspect,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_swim_with_source(
        label: String,
        generation: u32,
        source: Option<RunSource>,
        genome_id: String,
        genome: Option<Arc<C3Genome>>,
        case: DuckSwimCase,
        mask_water_map: bool,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::LiveSwim {
            label,
            generation,
            source: source.clone(),
            genome_id: genome_id.clone(),
            genome: genome.clone(),
            case,
            mask_water_map,
        };
        let episode = DuckSwimEpisode::new(case).map_err(str::to_owned)?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let worker_genome = genome.clone();
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        thread::Builder::new()
            .name("duck-swim-replay".into())
            .spawn(move || {
                let model_res = match worker_genome {
                    Some(g) => Ok(g),
                    None => match source {
                        Some(src) => src.read_genome(&genome_id),
                        None => Err("Run source not available".to_owned()),
                    },
                };
                let res = model_res.and_then(|model| {
                    trace_swim_genome(
                        model,
                        case,
                        mask_water_map,
                        lesion,
                        inspect,
                        hint,
                        cancel,
                        &tx,
                    )
                });
                if let Err(e) = res {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::from_parts(
            None,
            target,
            lesion,
            EpisodeDriver::External,
            PlaybackEpisode::Swim {
                case,
                mask_water_map,
                episode,
            },
            Some(receiver),
            trace_cancel,
            seek_hint,
            genome,
        ))
    }

    pub fn new_archive(
        label: String,
        generation: u32,
        source: RunSource,
        genome_id: String,
        case: CreatureCase,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::ArchiveGenome {
            label,
            generation,
            source: source.clone(),
            genome_id: genome_id.clone(),
            case,
        };
        let episode = CreatureEpisode::new(case, EpisodeDriver::External)?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        thread::Builder::new()
            .name("duck-archive-replay".into())
            .spawn(move || {
                let res = source.read_genome(&genome_id).and_then(|model| {
                    trace_genome(model, None, case, lesion, inspect, hint, cancel, &tx)
                });
                if let Err(e) = res {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::from_parts(
            None,
            target,
            lesion,
            EpisodeDriver::External,
            PlaybackEpisode::Creature {
                case,
                driver: EpisodeDriver::External,
                episode,
            },
            Some(receiver),
            trace_cancel,
            seek_hint,
            None,
        ))
    }

    pub fn new_scripted(case: CreatureCase) -> Result<Self, String> {
        let target = PlaybackTarget::Scripted { case };
        let episode = CreatureEpisode::new(case, EpisodeDriver::Scripted)?;
        Ok(Self::from_parts(
            None,
            target,
            C3Lesion::None,
            EpisodeDriver::Scripted,
            PlaybackEpisode::Creature {
                case,
                driver: EpisodeDriver::Scripted,
                episode,
            },
            None,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            None,
        ))
    }

    #[cfg(test)]
    fn from_receiver(
        source: Arc<Replay>,
        case: CreatureCase,
        episode: CreatureEpisode,
        receiver: Receiver<Result<Option<Decision>, String>>,
    ) -> Self {
        let target = PlaybackTarget::Recorded {
            replay: Arc::clone(&source),
            source: RunSource::Local(std::path::PathBuf::new()),
        };
        Self::from_parts(
            Some(source),
            target,
            C3Lesion::None,
            EpisodeDriver::External,
            PlaybackEpisode::Creature {
                case,
                driver: EpisodeDriver::External,
                episode,
            },
            Some(receiver),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        source: Option<Arc<Replay>>,
        target: PlaybackTarget,
        lesion: C3Lesion,
        driver: EpisodeDriver,
        episode: PlaybackEpisode,
        receiver: Option<Receiver<Result<Option<Decision>, String>>>,
        trace_cancel: Arc<AtomicBool>,
        seek_hint: Arc<AtomicU64>,
        loaded_genome: Option<Arc<C3Genome>>,
    ) -> Self {
        Self {
            source,
            target,
            lesion,
            driver,
            episode,
            renderer: RasterRenderer::new(),
            last_frame: None,
            receiver,
            trace_cancel,
            seek_hint,
            decisions: vec![],
            events: vec![],
            last_recorded_event_tick: 0,
            prev_ledge: false,
            prev_waypoints: 0,
            terminal_outcome: None,
            pending_seek: None,
            pending_event_after: None,
            attr_job: None,
            retired_attr_handles: Vec::new(),
            error: None,
            terminal_time: Duration::ZERO,
            shown_inspection: None,
            loaded_genome,
        }
    }

    pub fn is_scripted(&self) -> bool {
        self.driver == EpisodeDriver::Scripted
    }

    pub fn target(&self) -> &PlaybackTarget {
        &self.target
    }

    pub fn entrance_right(&self) -> bool {
        self.episode.entrance_right()
    }

    pub fn matches(&self, source: &Replay) -> bool {
        self.source.as_ref().is_some_and(|s| {
            s.generation == source.generation
                && s.genome_id == source.genome_id
                && s.case == source.case
        })
    }

    pub fn lesion(&self) -> C3Lesion {
        self.lesion
    }

    pub fn matches_target(
        &self,
        target: &PlaybackTarget,
        entrance_right: bool,
        lesion: C3Lesion,
    ) -> bool {
        self.lesion == lesion
            && self.target.key(self.entrance_right()) == target.key(entrance_right)
    }

    /// Returns the recorded replay only when playback is intact (unlesioned)
    /// and running on the recorded side, so lesioned inspections never step
    /// physics or clamp termination against the intact recording.
    fn recorded_source(&self) -> Option<&Replay> {
        let PlaybackEpisode::Creature { case, .. } = &self.episode else {
            return None;
        };
        (self.lesion == C3Lesion::None)
            .then(|| self.source.as_deref().filter(|src| *case == src.case))
            .flatten()
    }

    pub fn current_tick(&self) -> u64 {
        self.episode.tick()
    }

    pub fn total_ticks(&self) -> u64 {
        let base = if let Some(src) = self.recorded_source() {
            src.ticks().max(1)
        } else if let Some((tick, _)) = self.terminal_outcome {
            tick.max(1)
        } else {
            self.episode.max_total_ticks().max(1)
        };
        if let Some(target) = self.pending_seek {
            base.max(target)
        } else {
            base
        }
    }

    fn seek_upper_bound(&self) -> u64 {
        if let Some(src) = self.recorded_source() {
            src.ticks()
        } else if let Some((term, _)) = self.terminal_outcome {
            term
        } else {
            self.episode.max_total_ticks()
        }
    }

    pub fn timeline_events(&self) -> &[TimelineEvent] {
        &self.events
    }

    pub fn pending_seek_target(&self) -> Option<u64> {
        self.pending_seek
    }

    pub fn searching_event(&self) -> bool {
        self.pending_event_after.is_some()
    }

    pub fn has_pending_navigation(&self) -> bool {
        self.pending_seek.is_some() || self.pending_event_after.is_some()
    }

    pub fn cancel_navigation(&mut self) {
        self.pending_seek = None;
        self.pending_event_after = None;
        self.seek_hint.store(0, Ordering::Relaxed);
    }

    pub fn terminal(&self) -> bool {
        let tick = self.episode.tick();
        self.episode.done()
            || self.recorded_source().is_some_and(|s| tick >= s.ticks())
            || (self.recorded_source().is_none() && self.error.is_some())
    }

    pub fn reset(&mut self) {
        self.cancel_navigation();
        self.episode.reset();
        self.invalidate_display();
        self.terminal_time = Duration::ZERO;
    }

    pub fn invalidate_display(&mut self) {
        self.last_frame = None;
        self.shown_inspection = None;
    }

    pub fn ready(&mut self) -> bool {
        if self.terminal() || self.driver == EpisodeDriver::Scripted {
            return true;
        }
        let index = (self.episode.tick() / u64::from(DECISION_TICKS)) as usize;
        self.drain_to_index(index)
    }

    fn drain_to_index(&mut self, index: usize) -> bool {
        while self.decisions.len() <= index && self.error.is_none() {
            let next = match &self.receiver {
                Some(rx) => rx.try_recv(),
                None => return true,
            };
            match next {
                Ok(Ok(decision)) => {
                    if let Some(d) = &decision {
                        self.record_decision_events(d);
                    }
                    self.decisions.push(decision);
                }
                Ok(Err(e)) => self.error = Some(e),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("Decision trace ended before the replay".into())
                }
            }
        }
        true
    }

    fn record_decision_events(&mut self, d: &Decision) {
        if d.tick < self.last_recorded_event_tick {
            return;
        }
        self.last_recorded_event_tick = d.tick;
        if d.wall_jumped {
            self.events.push(TimelineEvent {
                tick: d.tick,
                kind: TimelineEventKind::WallJump,
            });
        } else if d.jump_rising {
            self.events.push(TimelineEvent {
                tick: d.tick,
                kind: TimelineEventKind::Jump,
            });
        }
        if d.ledge_attached && !self.prev_ledge {
            self.events.push(TimelineEvent {
                tick: d.tick,
                kind: TimelineEventKind::Ledge,
            });
        }
        self.prev_ledge = d.ledge_attached;
        if d.waypoints > self.prev_waypoints {
            self.events.push(TimelineEvent {
                tick: d.tick,
                kind: TimelineEventKind::Waypoint,
            });
            self.prev_waypoints = d.waypoints;
        }
    }

    pub fn step(&mut self) {
        if self.terminal() {
            return;
        }
        let tick = self.episode.tick();
        let controls = if self.driver == EpisodeDriver::Scripted {
            DuckControls::default()
        } else if let Some(src) = self.recorded_source() {
            src.controls_at(tick)
        } else {
            self.decisions
                .get((tick / u64::from(DECISION_TICKS)) as usize)
                .and_then(|d| d.as_ref())
                .map_or_else(DuckControls::default, |d| d.applied)
        };
        match &mut self.episode {
            PlaybackEpisode::Creature { episode, .. } => {
                let progress = episode.step(controls);
                if let Some(outcome) = progress.outcome {
                    if self.terminal_outcome.is_none() {
                        self.terminal_outcome = Some((progress.tick, outcome));
                        self.events.push(TimelineEvent {
                            tick: progress.tick,
                            kind: TimelineEventKind::Terminal,
                        });
                    }
                }
                if let Some(src) = self.recorded_source()
                    && self.terminal()
                    && progress != src.progress
                {
                    self.error =
                        Some("Terminal physics differs from the scored visit in this build".into());
                }
            }
            PlaybackEpisode::Swim { episode, .. } => {
                let progress = episode.step(controls);
                if episode.done() && self.terminal_outcome.is_none() {
                    let outcome = if progress.completed {
                        ClockDuckOutcome::Exited
                    } else if progress.fell {
                        ClockDuckOutcome::Fell
                    } else {
                        ClockDuckOutcome::TimedOut
                    };
                    self.terminal_outcome = Some((progress.tick, outcome));
                    self.events.push(TimelineEvent {
                        tick: progress.tick,
                        kind: TimelineEventKind::Terminal,
                    });
                }
            }
        }
    }

    /// Requests an asynchronous seek to `target_tick`. Advances up to
    /// `SEEK_TICKS_PER_POLL` immediately and retains `pending_seek` across polls
    /// until the trace worker delivers all decisions through `target_tick`.
    pub fn request_seek(&mut self, target_tick: u64) {
        let target = target_tick.min(self.seek_upper_bound());
        self.pending_event_after = None;
        self.pending_seek = Some(target);
        if target > self.episode.tick() {
            self.seek_hint.store(target, Ordering::Relaxed);
        } else {
            self.seek_hint.store(0, Ordering::Relaxed);
        }
        if target < self.episode.tick() {
            self.episode.reset();
            self.terminal_time = Duration::ZERO;
            self.invalidate_display();
        }
        self.advance_seek_budget(SEEK_TICKS_PER_POLL);
    }

    fn event_targets_sorted(&self) -> Vec<u64> {
        let mut targets: Vec<u64> = self
            .events
            .iter()
            .map(|ev| match ev.kind {
                TimelineEventKind::Terminal => ev.tick.saturating_sub(30).max(1),
                TimelineEventKind::Ledge
                | TimelineEventKind::Waypoint
                | TimelineEventKind::WallJump
                | TimelineEventKind::Jump => ev.tick,
            })
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    fn next_buffered_event_after(&self, after_tick: u64) -> Option<u64> {
        self.event_targets_sorted()
            .into_iter()
            .find(|&t| t + 1 > after_tick)
            .map(|t| t + 1)
    }

    fn first_buffered_event(&self) -> Option<u64> {
        self.event_targets_sorted()
            .into_iter()
            .next()
            .map(|t| t + 1)
    }

    /// Jumps to the next interesting event (jump press, ledge catch, waypoint,
    /// or 30 ticks before termination). If no buffered event lies ahead and the
    /// episode has not terminated yet, continues searching asynchronously across
    /// polls until a real future event arrives instead of skipping ahead to wrap.
    ///
    /// Returns `Some(dest_tick)` when a concrete destination tick has been chosen.
    pub fn request_next_event(&mut self) -> Option<u64> {
        // Any event target `t` lands at `t + 1` (displaying decision `t`), so
        // `after = current_tick` strictly advances past the current decision
        // without skipping adjacent ground-jump -> wall-kick pairs two ticks apart.
        let after = self.episode.tick();
        if let Some(dest) = self.next_buffered_event_after(after) {
            self.request_seek(dest);
            return Some(dest);
        }
        if self.terminal_outcome.is_some() || self.driver == EpisodeDriver::Scripted {
            if let Some(first) = self.first_buffered_event() {
                self.request_seek(first);
                return Some(first);
            }
            return None;
        }
        // Keep scanning forward asynchronously for the next real event.
        self.pending_seek = None;
        self.pending_event_after = Some(after);
        self.seek_hint
            .store(self.episode.max_total_ticks(), Ordering::Relaxed);
        self.advance_event_search_budget(SEEK_TICKS_PER_POLL)
    }

    /// Advances any active pending seek or future-event search by at most
    /// `max_ticks`. Returns `Some(dest)` when a pending event search just
    /// resolved to a concrete destination tick (so a paired pane can sync to it).
    pub fn advance_navigation_budget(&mut self, max_ticks: usize) -> Option<u64> {
        if self.pending_event_after.is_some() {
            return self.advance_event_search_budget(max_ticks);
        }
        if self.pending_seek.is_some() {
            self.advance_seek_budget(max_ticks);
        }
        None
    }

    fn advance_seek_budget(&mut self, max_ticks: usize) {
        let Some(target) = self.pending_seek else {
            return;
        };
        if self.error.is_some() {
            self.cancel_navigation();
            self.invalidate_display();
            return;
        }
        let target = target.min(self.seek_upper_bound());
        self.pending_seek = Some(target);
        let mut progressed = false;
        if target < self.episode.tick() {
            self.episode.reset();
            self.terminal_time = Duration::ZERO;
            progressed = true;
        }
        let mut stepped = 0;
        while self.episode.tick() < target && !self.terminal() && stepped < max_ticks {
            if !self.ready() {
                break;
            }
            self.step();
            stepped += 1;
            progressed = true;
        }
        if self.episode.tick() >= target || self.terminal() || self.error.is_some() {
            self.pending_seek = None;
            self.seek_hint.store(0, Ordering::Relaxed);
            progressed = true;
        }
        if progressed {
            self.invalidate_display();
        }
    }

    fn advance_event_search_budget(&mut self, max_ticks: usize) -> Option<u64> {
        let after = self.pending_event_after?;
        if self.error.is_some() {
            self.cancel_navigation();
            self.invalidate_display();
            return None;
        }
        if let Some(dest) = self.next_buffered_event_after(after) {
            self.request_seek(dest);
            return Some(dest);
        }
        let mut stepped = 0;
        let mut progressed = false;
        while !self.terminal() && stepped < max_ticks {
            if !self.ready() {
                break;
            }
            self.step();
            stepped += 1;
            progressed = true;
            if let Some(dest) = self.next_buffered_event_after(after) {
                self.request_seek(dest);
                return Some(dest);
            }
        }
        if self.terminal() {
            self.pending_event_after = None;
            self.seek_hint.store(0, Ordering::Relaxed);
            // Terminal step may have recorded a Terminal event (`term - 30`).
            let chosen = self
                .next_buffered_event_after(after)
                .or_else(|| self.first_buffered_event());
            if let Some(dest) = chosen {
                self.request_seek(dest);
                return Some(dest);
            }
            self.invalidate_display();
            return None;
        }
        if progressed {
            self.invalidate_display();
        }
        None
    }

    fn reap_finished_attr_handles(&mut self) {
        let mut remaining = Vec::new();
        for handle in self.retired_attr_handles.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                remaining.push(handle);
            }
        }
        self.retired_attr_handles = remaining;
    }

    fn cancel_attribution_job(&mut self) {
        if let Some(mut job) = self.attr_job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            if let Some(handle) = job.handle.take() {
                if handle.is_finished() {
                    let _ = handle.join();
                } else {
                    self.retired_attr_handles.push(handle);
                }
            }
        }
    }

    /// Polls any in-flight off-UI-thread attribution reconstruction job.
    pub fn poll_attribution(&mut self) -> bool {
        self.reap_finished_attr_handles();
        let Some(job) = &self.attr_job else {
            return false;
        };
        match job.rx.try_recv() {
            Ok((idx, result)) => {
                if let Some(mut finished) = self.attr_job.take()
                    && let Some(handle) = finished.handle.take()
                {
                    if handle.is_finished() {
                        let _ = handle.join();
                    } else {
                        self.retired_attr_handles.push(handle);
                    }
                }
                if let Ok((attr, model)) = result {
                    self.loaded_genome = Some(model);
                    if let Some(Some(d)) = self.decisions.get_mut(idx) {
                        d.attribution = Some(attr);
                    }
                    self.shown_inspection = None;
                    return true;
                }
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.cancel_attribution_job();
                false
            }
        }
    }

    /// Schedules single-tick 7-pathway causal attribution reconstruction on a
    /// background worker thread if the currently displayed decision was buffered
    /// without attribution (never blocks the UI event loop).
    pub fn request_current_attribution(&mut self) {
        let _ = self.poll_attribution();
        if self.driver == EpisodeDriver::Scripted
            || self.error.is_some()
            || self.has_pending_navigation()
        {
            return;
        }
        let Some(tick) = self.episode.tick().checked_sub(1) else {
            return;
        };
        let idx = (tick / u64::from(DECISION_TICKS)) as usize;
        let Some(Some(decision)) = self.decisions.get(idx) else {
            return;
        };
        if decision.attribution.is_some() {
            return;
        }
        if self.attr_job.as_ref().is_some_and(|job| job.idx == idx) {
            return;
        }
        let target_tick = decision.tick;
        let raw_outputs = decision.outputs;
        let prev_state = decision.prev_state;
        enum AttrEpisodeSpec {
            Creature(CreatureCase),
            Swim(DuckSwimCase, bool),
        }
        let ep_spec = match &self.episode {
            PlaybackEpisode::Creature { case, .. } => AttrEpisodeSpec::Creature(*case),
            PlaybackEpisode::Swim {
                case,
                mask_water_map,
                ..
            } => AttrEpisodeSpec::Swim(*case, *mask_water_map),
        };
        let lesion = self.lesion;
        let cached_model = self.loaded_genome.clone();
        let target = self.target.clone();
        let recorded = match &self.episode {
            PlaybackEpisode::Creature { case, .. } if lesion == C3Lesion::None => self
                .source
                .as_ref()
                .filter(|src| *case == src.case)
                .cloned(),
            _ => None,
        };
        let controls_prefix: Vec<DuckControls> = if recorded.is_some() {
            Vec::new()
        } else {
            let count = (target_tick / u64::from(DECISION_TICKS)) as usize;
            (0..count)
                .map(|i| {
                    self.decisions
                        .get(i)
                        .and_then(|d| d.as_ref())
                        .map_or_else(DuckControls::default, |d| d.applied)
                })
                .collect()
        };
        self.cancel_attribution_job();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("duck-attr".into())
            .spawn(move || {
                let res =
                    (|| -> Result<([[f32; 4]; SENSORY_PATHWAY_COUNT], Arc<C3Genome>), String> {
                        if worker_cancel.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let model = match cached_model {
                            Some(m) => m,
                            None => load_target_genome(&target)?
                                .ok_or_else(|| "No neural model for attribution".to_string())?,
                        };
                        let obs = match ep_spec {
                            AttrEpisodeSpec::Creature(case) => {
                                let mut ep = CreatureEpisode::new(case, EpisodeDriver::External)?;
                                let sensor = ep.shared_sensor()?;
                                while ep.progress().tick < target_tick {
                                    let t = ep.progress().tick;
                                    if t.is_multiple_of(64) && worker_cancel.load(Ordering::Relaxed)
                                    {
                                        return Err("cancelled".into());
                                    }
                                    let controls = if let Some(src) = &recorded {
                                        src.controls_at(t)
                                    } else {
                                        controls_prefix
                                            .get((t / u64::from(DECISION_TICKS)) as usize)
                                            .copied()
                                            .unwrap_or_default()
                                    };
                                    if ep.step(controls).outcome.is_some() {
                                        return Err("Episode ended before target tick".into());
                                    }
                                }
                                if worker_cancel.load(Ordering::Relaxed) {
                                    return Err("cancelled".into());
                                }
                                ep.observation(&sensor)?
                            }
                            AttrEpisodeSpec::Swim(case, mask_water_map) => {
                                let mut ep = DuckSwimEpisode::new(case).map_err(str::to_owned)?;
                                let sensor = ep.shared_sensor().map_err(str::to_owned)?;
                                while ep.progress().tick < target_tick {
                                    let t = ep.progress().tick;
                                    if t.is_multiple_of(64) && worker_cancel.load(Ordering::Relaxed)
                                    {
                                        return Err("cancelled".into());
                                    }
                                    let controls = controls_prefix
                                        .get((t / u64::from(DECISION_TICKS)) as usize)
                                        .copied()
                                        .unwrap_or_default();
                                    ep.step(controls);
                                    if ep.done() {
                                        return Err("Swim episode ended before target tick".into());
                                    }
                                }
                                if worker_cancel.load(Ordering::Relaxed) {
                                    return Err("cancelled".into());
                                }
                                let mut obs = Default::default();
                                ep.observation_with_water_map_into(
                                    &sensor,
                                    !mask_water_map,
                                    &mut obs,
                                )
                                .map_err(str::to_owned)?;
                                obs
                            }
                        };
                        let attr = compute_single_tick_attribution(
                            &model,
                            &obs,
                            &prev_state,
                            lesion,
                            raw_outputs,
                        )?;
                        Ok((attr, model))
                    })();
                let _ = tx.send((idx, res));
            })
            .ok();
        if handle.is_some() {
            self.attr_job = Some(AttributionJob {
                idx,
                cancel,
                rx,
                handle,
            });
        }
    }

    pub fn decision(&self) -> Option<&Decision> {
        self.episode.tick().checked_sub(1).and_then(|tick| {
            self.decisions
                .get((tick / u64::from(DECISION_TICKS)) as usize)?
                .as_ref()
        })
    }

    pub fn signal(&self, action: usize) -> Vec<f32> {
        let Some(tick) = self.episode.tick().checked_sub(1) else {
            return Vec::new();
        };
        let end = self
            .decisions
            .len()
            .min((tick / u64::from(DECISION_TICKS)) as usize + 1);
        self.decisions[end.saturating_sub(SIGNAL_WINDOW_DECISIONS)..end]
            .iter()
            .flatten()
            .map(|d| d.outputs[action])
            .collect()
    }

    pub fn frame(
        &mut self,
        max_width: u32,
        max_height: u32,
    ) -> (String, String, Option<slint::Image>) {
        let case_w = u32::from(self.episode.width());
        let case_h = u32::from(self.episode.height());
        let width = max_width
            .min(max_height.saturating_mul(case_w) / case_h)
            .max(1);
        let height = (width * case_h / case_w).max(1);
        let tick = self.episode.tick();
        let key = (tick, width, height);
        let image = if self.last_frame == Some(key) {
            None
        } else {
            self.last_frame = Some(key);
            Some(self.renderer.image_from_frames_with_layout(
                &[self.episode.render_frame()],
                Viewport::new(width as f32, height as f32),
                FrameLayout::EqualHorizontal,
                RasterOptions::default(),
            ))
        };
        let id = match &self.target {
            PlaybackTarget::Recorded { replay, .. } => format!(
                "Gen {} · {}",
                replay.generation,
                replay.genome_id.chars().take(8).collect::<String>()
            ),
            PlaybackTarget::LiveGenome {
                label,
                generation,
                genome,
                ..
            } => format!(
                "{label} · G{generation} · {}",
                genome.id().chars().take(8).collect::<String>()
            ),
            PlaybackTarget::LiveSwim {
                label,
                generation,
                genome_id,
                ..
            }
            | PlaybackTarget::ArchiveGenome {
                label,
                generation,
                genome_id,
                ..
            } => format!(
                "{label} · G{generation} · {}",
                genome_id.chars().take(8).collect::<String>()
            ),
            PlaybackTarget::Scripted { .. } => "Scripted reference".into(),
        };
        let side = if self.entrance_right() {
            "Right"
        } else {
            "Left"
        };
        let clock = if let Some(src) = self.recorded_source() {
            format!("{tick} / {}", src.ticks())
        } else if let Some((term, _)) = self.terminal_outcome {
            format!("{tick} / {term}")
        } else if matches!(self.episode, PlaybackEpisode::Swim { .. }) {
            format!("{tick} / {SWIM_VISIT_TICKS}")
        } else {
            tick.to_string()
        };
        let details = match &self.episode {
            PlaybackEpisode::Creature { case, episode, .. } => {
                let progress = episode.progress();
                let posture = self
                    .decision()
                    .map(|d| format!(" · {}", d.state_badge()))
                    .unwrap_or_else(|| {
                        if self.driver == EpisodeDriver::Scripted
                            && episode.controls_active()
                            && episode.secondary_posture()
                        {
                            match case.task() {
                                CreatureTask::ClockDuck => " · Ledge".into(),
                                CreatureTask::SpacelingFlat | CreatureTask::SpacelingPlanet => {
                                    " · Knocked".into()
                                }
                            }
                        } else {
                            String::new()
                        }
                    });
                let terminal = progress
                    .outcome
                    .map_or(String::new(), |o| format!(" · {o:?}"));
                let pattern_name = match case.pattern() {
                    engine_common::CoursePattern::ClockDuck(p) => format!("{p:?}"),
                    engine_common::CoursePattern::SpacelingFlat(p) => p.label().to_owned(),
                    engine_common::CoursePattern::SpacelingPlanet(p) => p.label().to_owned(),
                };
                format!(
                    "{pattern_name} · {side} door · Case {} · Tick {clock}{posture}{terminal}",
                    case.seed()
                )
            }
            PlaybackEpisode::Swim {
                case,
                mask_water_map,
                episode,
            } => {
                let p = episode.progress();
                let kind = if case.submerged_target {
                    "Dive"
                } else {
                    "Surface"
                };
                let mask_tag = if *mask_water_map { " · Masked" } else { "" };
                let terminal = if p.completed {
                    " · Completed"
                } else if p.fell {
                    " · Fell"
                } else if episode.done() {
                    " · TimedOut"
                } else {
                    ""
                };
                let live_pct = episode
                    .kinematics()
                    .map_or(0_u32, |(_, _, _, sub, _)| (sub * 100.0).round() as u32);
                let max_pct = (p.max_submerged_milli + 5) / 10;
                let sub_text = if max_pct > live_pct {
                    format!("Sub {live_pct}% (max {max_pct}%)")
                } else {
                    format!("Sub {live_pct}%")
                };
                format!(
                    "Swim ({kind}) · {side} bank · Seed {} · Tick {clock} · Stage {}/{} · {sub_text}{mask_tag}{terminal}",
                    case.seed, p.stages_reached, p.total_stages,
                )
            }
        };
        (id, details, image)
    }
}

#[cfg(test)]
mod tests {
    use super::super::decision::MEMORY_ATTRIBUTION_INDEX;
    use super::*;
    use engine_agent::{
        creature_task,
        duck_recipe::{self, DuckCase, Visit},
    };
    use engine_common::{
        ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, SpacelingCoursePattern,
    };
    use scenario_clock::duck_training::DuckProgress;
    use std::sync::mpsc::TrySendError;

    #[test]
    fn decision_buffer_covers_a_full_4x_poll_without_replenishment() {
        // Cover at least one full 250 ms elapsed cap at 4× (60 physics ticks).
        assert!(DECISION_BUFFER * DECISION_TICKS as usize >= 60);

        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Platforms,
            entrance_right: false,
            ..DuckCase::seeded(1)
        });
        let ticks = 120_u64;
        let progress = DuckProgress {
            tick: ticks,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let visit = Visit {
            case,
            reference: None,
            progress,
            score: duck_recipe::Score::of(progress),
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: vec![
                DuckControls::default();
                ticks.div_ceil(u64::from(DECISION_TICKS)) as usize
            ],
            behavior: None,
        };
        let mut value = serde_json::to_value(&visit).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.insert("generation".into(), serde_json::json!(1));
        obj.insert("genome_id".into(), serde_json::json!("a".repeat(64)));
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(value).unwrap());

        // Prefill the exact production channel capacity and verify a full
        // 60-tick poll (250 ms at 4×) drains without stalling or refilling.
        let (tx, rx) = mpsc::sync_channel(DECISION_BUFFER);
        for _ in 0..DECISION_BUFFER {
            tx.try_send(Ok(None)).unwrap();
        }
        assert!(matches!(tx.try_send(Ok(None)), Err(TrySendError::Full(_))));

        let episode = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
        let mut player = Playback::from_receiver(replay, case, episode, rx);
        for tick in 0..60 {
            assert!(
                player.ready(),
                "playback stalled at tick {tick} before completing a 60-tick 4× poll"
            );
            player.step();
        }
        assert_eq!(player.error, None);
        assert_eq!(player.current_tick(), 60);
    }

    #[test]
    fn live_seek_and_scripted_playback_advance_and_rewind_cleanly() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(1)
        });
        let genome = Arc::new(C3Genome::random(5, 0));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live =
            Playback::new_live("Test".into(), 1, genome, case, C3Lesion::None, inspect).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while live.current_tick() < 120 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(live.decision().is_some());
        assert!(live.decision().unwrap().attribution.is_some());
        let back_target = live.current_tick().saturating_sub(20);
        live.request_seek(back_target);
        assert_eq!(live.current_tick(), 100);

        // Request an asynchronous forward seek well past the 96-tick buffer
        // ceiling and verify bounded polls arrive at the exact destination.
        live.request_seek(320);
        while live.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            let _ = live.advance_navigation_budget(SEEK_TICKS_PER_POLL);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(live.current_tick(), 320);
        assert_eq!(live.error, None);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..60 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 60);
    }

    #[test]
    fn off_ui_thread_attribution_populates_previously_unattributed_decision() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(2)
        });
        let genome = Arc::new(C3Genome::random(21, 0));
        // Buffer decisions with Inspector closed (`inspect = false`).
        let inspect = Arc::new(AtomicBool::new(false));
        let mut live =
            Playback::new_live("Test".into(), 1, genome, case, C3Lesion::None, inspect).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while live.current_tick() < 80 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(live.decision().is_some());
        assert!(
            live.decision().unwrap().attribution.is_none(),
            "decision buffered with inspector closed should start without attribution"
        );
        live.request_current_attribution();
        while live.decision().unwrap().attribution.is_none() {
            assert!(std::time::Instant::now() < deadline);
            let _ = live.poll_attribution();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(live.decision().unwrap().attribution.is_some());
    }

    #[test]
    fn future_event_search_crosses_buffer_ceiling_without_wrapping() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(9)
        });
        let genome = Arc::new(C3Genome::random(31, 0));
        let inspect = Arc::new(AtomicBool::new(false));
        let mut live =
            Playback::new_live("Test".into(), 1, genome, case, C3Lesion::None, inspect).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while live.current_tick() < 40 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // Step through `request_next_event` until we either find a future event
        // past tick 40 or reach the terminal pre-end marker (never prematurely wrapping).
        let start = live.current_tick();
        let _ = live.request_next_event();
        while live.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            let _ = live.advance_navigation_budget(SEEK_TICKS_PER_POLL);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            live.current_tick() > start + 2,
            "Next Event should advance to a real future event (start={start}, landed={})",
            live.current_tick()
        );
        assert_eq!(live.error, None);
    }

    #[test]
    fn pending_seek_persists_across_delayed_trace_delivery_and_finds_future_events() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(7)
        });
        let genome = Arc::new(C3Genome::random(13, 0));
        let visit = duck_recipe::run_model(case, &genome, true).unwrap();
        let total = visit.progress.tick;
        assert!(total > 200, "expected episode > 200 ticks, got {total}");

        let mut value = serde_json::to_value(&visit).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.insert("generation".into(), serde_json::json!(1));
        obj.insert("genome_id".into(), serde_json::json!(genome.id()));
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(value).unwrap());

        // Feed decisions in small delayed chunks smaller than the seek target.
        let (tx, rx) = mpsc::sync_channel(DECISION_BUFFER);
        let episode = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
        let mut player = Playback::from_receiver(replay, case, episode, rx);

        let target = (total / 2).min(260);
        player.request_seek(target);
        assert_eq!(player.pending_seek_target(), Some(target));
        assert_eq!(player.current_tick(), 0);

        // Deliver decisions in 40-tick waves and verify player converges cleanly.
        let mut sent = 0_u64;
        while player.has_pending_navigation() {
            let chunk = 40.min(target + 1 - sent);
            for _ in 0..chunk {
                tx.try_send(Ok(None)).unwrap();
                sent += 1;
            }
            let _ = player.advance_navigation_budget(SEEK_TICKS_PER_POLL);
        }
        assert_eq!(player.current_tick(), target);
        assert_eq!(player.pending_seek_target(), None);
        assert_eq!(player.error, None);
    }

    #[test]
    fn lesioned_no_memory_live_playback_zeroes_hidden_state_and_attributes_eight_pathways() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(11)
        });
        let genome = Arc::new(C3Genome::random(42, 0));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live =
            Playback::new_live("Test".into(), 1, genome, case, C3Lesion::NoMemory, inspect)
                .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while live.decision().is_none() {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(live.error, None);
        assert_eq!(live.lesion(), C3Lesion::NoMemory);
        let d = live.decision().unwrap();
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert!(d.attribution.is_some());
        let attr = d.attribution_for_action(0).unwrap();
        assert_eq!(attr.len(), SENSORY_PATHWAY_COUNT);
        assert_eq!(
            attr[MEMORY_ATTRIBUTION_INDEX], 0.0,
            "memory causal delta must be zero under NoMemory lesion"
        );
    }

    #[test]
    fn spaceling_flat_live_playback_renders_and_supports_memory_lesion() {
        let case = creature_task::qualification_cases(
            CreatureTask::SpacelingFlat,
            7,
            1,
            &[CoursePattern::SpacelingFlat(
                SpacelingCoursePattern::PlatformsJetpack,
            )],
        )[0][0];
        let genome = Arc::new(C3Genome::random(99, 0));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live = Playback::new_live(
            "Spaceling".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::NoMemory,
            inspect,
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while live.current_tick() < 20 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(live.error, None);
        let (id, details, image) = live.frame(320, 180);
        assert!(id.contains("Spaceling"));
        assert!(details.contains("Jetpack"), "details={details}");
        let img = image.expect("spaceling playback must render a frame");
        assert!(img.size().width > 0 && img.size().height > 0);
        let d = live.decision().expect("spaceling decision present");
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert_eq!(
            d.attribution_for_action(0).unwrap()[MEMORY_ATTRIBUTION_INDEX],
            0.0
        );
        assert!(!d.applied.run && !d.applied.dive);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..30 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 30);
    }

    #[test]
    fn spaceling_planet_live_playback_renders_and_supports_memory_lesion() {
        let case = creature_task::qualification_cases(
            CreatureTask::SpacelingPlanet,
            11,
            1,
            &[CoursePattern::SpacelingPlanet(
                engine_common::SpacelingPlanetCoursePattern::PlanetJetpack,
            )],
        )[0][0];
        let genome = Arc::new(C3Genome::random(77, 0));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live = Playback::new_live(
            "Planet".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::NoMemory,
            inspect,
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while live.current_tick() < 20 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(live.error, None);
        let (id, details, image) = live.frame(320, 180);
        assert!(id.contains("Planet"));
        assert!(details.contains("Planet Jetpack"), "details={details}");
        let img = image.expect("spaceling planet playback must render a frame");
        assert!(img.size().width > 0 && img.size().height > 0);
        let d = live.decision().expect("spaceling planet decision present");
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert_eq!(
            d.attribution_for_action(0).unwrap()[MEMORY_ATTRIBUTION_INDEX],
            0.0
        );
        assert!(!d.applied.run && !d.applied.dive);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..30 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 30);
    }

    #[test]
    fn recorded_lesioned_playback_advances_lesioned_physics_matching_live() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(11)
        });
        let body = engine_common::brain_controls::BodyProfile::duck();
        let (genome, visit) = (42_u64..106)
            .find_map(|seed| {
                let candidate = Arc::new(C3Genome::random(seed, 0));
                let mut intact_ep = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
                let mut lesioned_ep = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
                let sensor = intact_ep.shared_sensor().unwrap();
                let mut intact_state = spacewars_ai::c3::C3State::default();
                let mut lesioned_state = spacewars_ai::c3::C3State::default();
                for _ in 0..80 {
                    let ctrl_i = intact_ep
                        .observation(&sensor)
                        .ok()
                        .and_then(|obs| candidate.infer(&obs, &mut intact_state).ok())
                        .map(|out| {
                            engine_common::brain_controls::CreatureControls::decode(&out, &body)
                                .controls
                        })
                        .unwrap_or_default();
                    intact_ep.step(ctrl_i);
                    let ctrl_l = lesioned_ep
                        .observation(&sensor)
                        .ok()
                        .and_then(|obs| {
                            candidate
                                .infer_lesioned(&obs, &mut lesioned_state, C3Lesion::NoMemory)
                                .ok()
                        })
                        .map(|out| {
                            engine_common::brain_controls::CreatureControls::decode(&out, &body)
                                .controls
                        })
                        .unwrap_or_default();
                    lesioned_ep.step(ctrl_l);
                }
                (intact_ep.progress() != lesioned_ep.progress()).then(|| {
                    let visit =
                        engine_agent::duck_recipe::run_model(case, &candidate, true).unwrap();
                    (candidate, visit)
                })
            })
            .expect("at least one random genome should diverge under NoMemory by tick 80");
        let dir = tempfile::tempdir().unwrap();
        let genomes_dir = dir.path().join("genomes");
        std::fs::create_dir_all(&genomes_dir).unwrap();
        std::fs::write(
            genomes_dir.join(format!("{}.json", genome.id())),
            genome.to_json().unwrap(),
        )
        .unwrap();
        let mut raw = serde_json::to_value(&visit).unwrap();
        raw.as_object_mut()
            .unwrap()
            .insert("generation".into(), 1.into());
        raw.as_object_mut()
            .unwrap()
            .insert("genome_id".into(), genome.id().into());
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(raw).unwrap());
        let source = RunSource::Local(dir.path().to_path_buf());

        let mut recorded = Playback::new(
            Arc::clone(&replay),
            case.entrance_right(),
            source,
            C3Lesion::NoMemory,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let mut live = Playback::new_live(
            "Live".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::NoMemory,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while recorded.current_tick() < 80 || live.current_tick() < 80 {
            assert!(std::time::Instant::now() < deadline);
            if recorded.current_tick() < 80 && recorded.ready() {
                recorded.step();
            }
            if live.current_tick() < 80 && live.ready() {
                live.step();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(recorded.error, None);
        assert_eq!(live.error, None);
        // Verify the lesion actually diverged from the intact recorded visit.
        assert_ne!(
            recorded.episode.creature_progress(),
            {
                let mut ep = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
                for tick in 0..80 {
                    ep.step(replay.controls_at(tick));
                }
                ep.progress()
            },
            "NoMemory lesion should diverge from intact recorded controls by tick 80"
        );
        assert_eq!(
            recorded.episode.creature_progress(),
            live.episode.creature_progress(),
            "recorded playback under a lesion must step the lesioned controls, not the intact recording"
        );
        let rec_d = recorded.decision().expect("recorded decision");
        let live_d = live.decision().expect("live decision");
        assert_eq!(rec_d.applied, live_d.applied);
        assert_eq!(rec_d.outputs, live_d.outputs);
        assert_eq!(
            rec_d.memory_units(),
            &[0.0; spacewars_ai::c3::RECURRENT_UNITS]
        );
    }

    #[test]
    fn wall_jump_pins_land_on_triggering_decision_survive_adjacent_jumps_rewind_and_terminal_step()
    {
        // Build a deterministic C3 genome that runs into the left entrance wall,
        // alternates fresh jump edges via prev_jump, and flips Move right (+1)
        // whenever touch_w (self_goal[35]) fires, producing genuine wall kicks
        // in live physics through `trace_genome`.
        let mut doc: serde_json::Value =
            serde_json::from_slice(&C3Genome::random(7, 0).to_json().unwrap()).unwrap();
        let weights = doc
            .get_mut("weights")
            .and_then(serde_json::Value::as_object_mut)
            .unwrap();
        for tensor in weights.values_mut() {
            for v in tensor["values"].as_array_mut().unwrap() {
                *v = serde_json::json!(0.0);
            }
        }
        // Make h1[0..2] and fast h2[0..2] instantaneous passthroughs (alpha ~ 0.98).
        for name in ["rec1.leak", "rec2.leak"] {
            let vals = weights[name]["values"].as_array_mut().unwrap();
            vals[0] = serde_json::json!(6.0);
            vals[1] = serde_json::json!(6.0);
        }
        // fusion1[0] reads touch_w (35); fusion1[1] reads prev_jump (28).
        let f1_cols = weights["fusion1.weight"]["shape"][1].as_u64().unwrap() as usize;
        let f1 = weights["fusion1.weight"]["values"].as_array_mut().unwrap();
        f1[35] = serde_json::json!(4.0);
        f1[f1_cols + 28] = serde_json::json!(4.0);
        // fusion2[0] reads h1[0], fusion2[1] reads h1[1].
        let f2_cols = weights["fusion2.weight"]["shape"][1].as_u64().unwrap() as usize;
        let f2 = weights["fusion2.weight"]["values"].as_array_mut().unwrap();
        f2[0] = serde_json::json!(4.0);
        f2[f2_cols + 1] = serde_json::json!(4.0);
        // actor row 0 (Move): bias -1.5 (left into wall) + 4.0 * h2[0] (right on touch_w).
        // actor row 1 (Jump): bias +1.5 - 4.0 * h2[1] (oscillates fresh Jump edges).
        let act_cols = weights["actor.weight"]["shape"][1].as_u64().unwrap() as usize;
        let aw = weights["actor.weight"]["values"].as_array_mut().unwrap();
        aw[0] = serde_json::json!(4.0);
        aw[act_cols + 1] = serde_json::json!(-4.0);
        let ab = weights["actor.bias"]["values"].as_array_mut().unwrap();
        ab[0] = serde_json::json!(-1.5);
        ab[1] = serde_json::json!(1.5);
        let genome = Arc::new(C3Genome::from_json(&serde_json::to_vec(&doc).unwrap()).unwrap());

        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(0)
        });
        let mut live = Playback::new_live(
            "WallKick".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while live.current_tick() < 260 {
            assert!(std::time::Instant::now() < deadline);
            if live.ready() {
                live.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(live.error, None);
        let wall_pins: Vec<u64> = live
            .timeline_events()
            .iter()
            .filter(|ev| ev.kind == TimelineEventKind::WallJump)
            .map(|ev| ev.tick)
            .collect();
        assert!(
            !wall_pins.is_empty(),
            "wall-kicking genome must emit at least one WallJump timeline pin"
        );
        for &pin_tick in &wall_pins {
            assert!(
                !live
                    .timeline_events()
                    .iter()
                    .any(|ev| ev.tick == pin_tick && ev.kind == TimelineEventKind::Jump),
                "WallJump pin at tick {pin_tick} must replace generic Jump pin"
            );
            let d = live.decisions[pin_tick as usize]
                .as_ref()
                .expect("triggering decision present");
            assert!(
                d.wall_jumped && d.jump_rising,
                "WallJump pin at tick {pin_tick} must point to its rising wall-kick decision"
            );
        }

        // Rewind to tick 0 and step via Next Event through every buffered event,
        // confirming every WallJump pin is visited (even 2 ticks after a ground jump)
        // and rewinding never creates duplicate pins.
        let pin_count_before = live.timeline_events().len();
        live.request_seek(0);
        while live.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            let _ = live.advance_navigation_budget(SEEK_TICKS_PER_POLL);
        }
        let mut visited_wall_kicks = Vec::new();
        for _ in 0..pin_count_before + 4 {
            let Some(dest) = live.request_next_event() else {
                break;
            };
            while live.has_pending_navigation() {
                assert!(std::time::Instant::now() < deadline);
                let _ = live.advance_navigation_budget(SEEK_TICKS_PER_POLL);
            }
            if let Some(d) = live.decision()
                && d.wall_jumped
                && d.tick <= *wall_pins.last().unwrap()
                && !visited_wall_kicks.contains(&d.tick)
            {
                assert_eq!(live.current_tick(), d.tick + 1);
                visited_wall_kicks.push(d.tick);
            }
            if dest > *wall_pins.last().unwrap() + 1 {
                break;
            }
        }
        assert_eq!(
            visited_wall_kicks, wall_pins,
            "Next Event must visit every WallJump triggering decision without skipping adjacent kicks"
        );
        assert_eq!(
            live.timeline_events().len(),
            pin_count_before,
            "rewinding and re-navigating must not duplicate timeline pins"
        );

        // Verify a final-tick WallJump decision delivered immediately before channel
        // close is recorded as a WallJump pin rather than dropped on termination.
        let visit = duck_recipe::run_model(case, &genome, true).unwrap();
        let mut value = serde_json::to_value(&visit).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.insert("generation".into(), serde_json::json!(1));
        obj.insert("genome_id".into(), serde_json::json!(genome.id()));
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(value).unwrap());
        let (tx, rx) = mpsc::sync_channel(DECISION_BUFFER);
        let term_ep = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
        let mut term_player = Playback::from_receiver(replay, case, term_ep, rx);
        let mut active_ep = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
        let final_sensor = active_ep.shared_sensor().unwrap();
        while !active_ep.controls_active() {
            active_ep.step(DuckControls::default());
        }
        let mut s2 = C3State::default();
        let mut synth = Decision::read(
            &active_ep,
            &final_sensor,
            &genome,
            &mut s2,
            C3Lesion::None,
            active_ep.progress().tick,
            false,
            false,
        )
        .unwrap();
        synth.tick = 4049;
        synth.wall_jumped = true;
        synth.jump_rising = true;
        tx.send(Ok(Some(synth))).unwrap();
        drop(tx);
        assert!(term_player.ready());
        assert!(
            term_player
                .timeline_events()
                .iter()
                .any(|ev| ev.tick == 4049 && ev.kind == TimelineEventKind::WallJump),
            "terminal-tick WallJump decision delivered before channel close must be recorded"
        );
    }

    #[test]
    fn live_swim_playback_traces_water_vision_masking_and_attribution() {
        let genome = Arc::new(C3Genome::random(42, 0));
        let case = DuckSwimCase {
            seed: 7,
            entrance_right: false,
            width: 800,
            height: 480,
            submerged_target: true,
        };
        let mut unmasked = Playback::new_swim(
            "Swim".into(),
            3,
            Arc::clone(&genome),
            case,
            false,
            C3Lesion::None,
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap();
        let mut masked = Playback::new_swim(
            "Swim".into(),
            3,
            Arc::clone(&genome),
            case,
            true,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while unmasked.current_tick() < 30 || masked.current_tick() < 30 {
            assert!(std::time::Instant::now() < deadline);
            if unmasked.current_tick() < 30 && unmasked.ready() {
                unmasked.step();
            }
            if masked.current_tick() < 30 && masked.ready() {
                masked.step();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(unmasked.error, None);
        assert_eq!(masked.error, None);

        let (id, details, img) = unmasked.frame(320, 192);
        assert!(id.starts_with("Swim · G3"));
        assert!(details.contains("Swim (Dive)"));
        assert!(details.contains("Left bank"));
        assert!(!details.contains("Masked"));
        assert!(img.is_some());

        let (_, masked_details, _) = masked.frame(320, 192);
        assert!(masked_details.contains("Masked"));

        let d_unmasked = unmasked.decision().expect("unmasked swim decision");
        let d_masked = masked.decision().expect("masked swim decision");
        assert!(
            d_unmasked.water_cells().iter().any(|&v| v > 0),
            "unmasked swim playback must populate polar water channel"
        );
        assert!(
            d_masked.water_cells().iter().all(|&v| v == 0),
            "masked swim playback must zero the polar water channel"
        );
        assert!(
            d_unmasked.attribution.is_some(),
            "swim playback with inspect enabled must compute causal attribution"
        );

        // Rewind & reset cleanly return to tick 0.
        unmasked.request_seek(0);
        while unmasked.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            let _ = unmasked.advance_navigation_budget(SEEK_TICKS_PER_POLL);
        }
        assert_eq!(unmasked.current_tick(), 0);
        unmasked.reset();
        assert_eq!(unmasked.current_tick(), 0);
    }
}
