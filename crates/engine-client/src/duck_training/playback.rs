use super::{
    backend::RunSource,
    decision::{Decision, compute_single_tick_attribution},
};
use crate::{
    native_video::NativeVideoRenderer,
    raster::{RasterOptions, RasterRenderer},
    render::{FrameLayout, Viewport},
};
use engine_agent::{
    creature_task::{CreatureAction, CreatureCase, CreatureEpisode, EpisodeDriver},
    trainer::Replay,
};
use engine_common::{ClockDuckOutcome, CreatureTask};
use scenario_clock::tank_training::TankOpponentDriver;
use scenario_spacewars::surface_sortie::ship_training::ShipOpponentDriver;
use spacewars_ai::c3::{C3Genome, C3Lesion, C3State, DECISION_TICKS, MAX_ACTIONS};
use std::{
    sync::{
        Arc, OnceLock,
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
static NEXT_PLAYBACK_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Event markers placed along the Brain Inspector timeline scrubber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimelineEventKind {
    Jump = 0,
    Ledge = 1,
    Waypoint = 2,
    Terminal = 3,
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
    pub polar_log_scale: bool,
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
    pub fn key(&self, entrance_right: bool) -> (String, u32, CreatureCase) {
        match self {
            Self::Recorded { replay, .. } => (
                replay.genome_id.clone(),
                replay.generation,
                replay.case.with_entrance_right(entrance_right),
            ),
            Self::LiveGenome {
                generation,
                genome,
                case,
                ..
            } => (
                genome.id().to_owned(),
                *generation,
                case.with_entrance_right(entrance_right),
            ),
            Self::ArchiveGenome {
                generation,
                genome_id,
                case,
                ..
            } => (
                genome_id.clone(),
                *generation,
                case.with_entrance_right(entrance_right),
            ),
            Self::Scripted { case } => (
                "scripted".into(),
                0,
                case.with_entrance_right(entrance_right),
            ),
        }
    }
}

fn is_dual_seat_replay(src: &Replay) -> bool {
    src.is_tank_dual_seat() || src.is_ship_dual_seat()
}

fn is_nes_coop_replay(src: &Replay) -> bool {
    src.is_bubble_bobble_dual_seat() || src.is_life_force_dual_seat()
}

fn nes_coop_partner_action_at(src: &Replay, tick: u64) -> Option<CreatureAction> {
    if src.is_bubble_bobble_dual_seat() {
        Some(CreatureAction::BubbleBobble(
            src.partner_bb_control_at(tick),
        ))
    } else if src.is_life_force_dual_seat() {
        Some(CreatureAction::LifeForce(src.partner_lf_control_at(tick)))
    } else {
        None
    }
}

fn enemy_action_at(src: &Replay, tick: u64) -> Option<CreatureAction> {
    if src.is_tank_dual_seat() {
        Some(CreatureAction::Tank(src.enemy_tank_control_at(tick)))
    } else if src.is_ship_dual_seat() {
        Some(CreatureAction::Ship(src.enemy_ship_control_at(tick)))
    } else {
        None
    }
}

fn make_playback_episode(
    case: CreatureCase,
    driver: EpisodeDriver,
    recorded: Option<&Replay>,
    for_display: bool,
    smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
) -> Result<CreatureEpisode, String> {
    if let (CreatureCase::ClockTank(tank_case), Some(src)) = (case, recorded)
        && src.is_tank_dual_seat()
        && case == src.case
    {
        return CreatureEpisode::new_tank_with_opponent(
            tank_case,
            driver,
            TankOpponentDriver::External,
        )
        .map_err(str::to_owned);
    }
    if let (CreatureCase::SpacewarsShip(ship_case), Some(src)) = (case, recorded)
        && src.is_ship_dual_seat()
        && case == src.case
    {
        return CreatureEpisode::new_ship_with_opponent(
            ship_case,
            driver,
            ShipOpponentDriver::External,
        )
        .map_err(str::to_owned);
    }
    if for_display {
        CreatureEpisode::new_for_display_with_rom(case, driver, smb_rom)
    } else {
        CreatureEpisode::new_with_rom(case, driver, smb_rom)
    }
}

fn step_playback_episode(
    episode: &mut CreatureEpisode,
    action: CreatureAction,
    enemy_action: Option<CreatureAction>,
    headless: bool,
) -> scenario_clock::duck_training::DuckProgress {
    if let (CreatureAction::Tank(own), Some(CreatureAction::Tank(enemy))) = (action, enemy_action)
        && episode.task() == CreatureTask::ClockTank
    {
        return episode
            .step_tank_pair(own, enemy)
            .expect("tank dual-seat replay step");
    }
    if let (CreatureAction::Ship(own), Some(CreatureAction::Ship(enemy))) = (action, enemy_action)
        && episode.task() == CreatureTask::SpacewarsShip
    {
        return episode
            .step_ship_pair(own, enemy)
            .expect("ship dual-seat replay step");
    }
    if let (CreatureAction::BubbleBobble(p1), Some(CreatureAction::BubbleBobble(p2))) =
        (action, enemy_action)
        && episode.task() == CreatureTask::NesBubbleBobble
    {
        return if headless {
            episode
                .step_headless_bubble_bobble_pair(p1, p2)
                .expect("bubble bobble headless 2P replay step")
        } else {
            episode
                .step_bubble_bobble_pair(p1, p2)
                .expect("bubble bobble 2P replay step")
        };
    }
    if let (CreatureAction::LifeForce(p1), Some(CreatureAction::LifeForce(p2))) =
        (action, enemy_action)
        && episode.task() == CreatureTask::NesLifeForce
    {
        return if headless {
            episode
                .step_headless_life_force_pair(p1, p2)
                .expect("life force headless 2P replay step")
        } else {
            episode
                .step_life_force_pair(p1, p2)
                .expect("life force 2P replay step")
        };
    }
    if headless {
        episode.step_headless_action(action)
    } else {
        episode.step_action(action)
    }
}

type TraceSlot = (Option<Decision>, Option<CreatureAction>);

/// Each displayed visit reads its own genome and works a few decisions ahead.
/// Dropping the receiver or setting `cancel` stops the worker immediately.
#[allow(clippy::too_many_arguments)]
fn trace_genome(
    model: Arc<C3Genome>,
    recorded: Option<Arc<Replay>>,
    case: CreatureCase,
    smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    lesion: C3Lesion,
    inspect: Arc<AtomicBool>,
    seek_hint: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    tx: &SyncSender<Result<TraceSlot, String>>,
) -> Result<(), String> {
    let dual_src = recorded
        .as_deref()
        .filter(|src| is_dual_seat_replay(src) && case == src.case);
    let mut episode =
        make_playback_episode(case, EpisodeDriver::External, dual_src, false, smb_rom)?;
    let sensor = episode.shared_sensor()?;
    let dual_coop = episode.supports_second_seat();
    let coop_body = case.body_profile();
    let mut held = CreatureAction::neutral_for(case.task());
    let mut held_p2 = CreatureAction::neutral_for(case.task());
    let mut prev_jump = false;
    let mut brain_state = C3State::default();
    let mut p2_obs = engine_rapier::world::polar::policy::CreatureObservation::default();
    let mut p2_state = C3State::default();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let tick = episode.progress().tick;
        if tick.is_multiple_of(u64::from(DECISION_TICKS)) {
            let hint = seek_hint.load(Ordering::Relaxed);
            // Skip expensive 8-pathway ablation on intermediate ticks during a
            // fast-forward seek; compute it again near/at the destination tick.
            let compute_attr = inspect.load(Ordering::Relaxed) && (hint == 0 || tick + 2 >= hint);
            let active = episode.controls_active();
            let decision = active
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
                held = d.action;
                prev_jump = d.applied.jump;
            }
            if dual_coop && active {
                episode.enemy_observation_into(&sensor, &mut p2_obs)?;
                let (p2_raw, p2_count) = model
                    .infer_actions_lesioned(&p2_obs, &mut p2_state, lesion)
                    .map_err(|e| e.to_string())?;
                held_p2 = CreatureAction::decode(&p2_raw[..p2_count], &coop_body).0;
            }
            if lesion == C3Lesion::None
                && let Some(src) = &recorded
                && case == src.case
            {
                if src.action_at(tick) != held {
                    return Err(format!(
                        "Recomputed controls differ from the recorded decision at tick {tick}"
                    ));
                }
                if let Some(expected_p2) = nes_coop_partner_action_at(src, tick)
                    && expected_p2 != held_p2
                {
                    return Err(format!(
                        "Recomputed P2 controls differ from the recorded decision at tick {tick}"
                    ));
                }
            }
            let partner_action = dual_coop.then_some(held_p2);
            if tx.send(Ok((decision, partner_action))).is_err() {
                return Ok(());
            }
        }
        let partner_step = if dual_coop {
            Some(held_p2)
        } else {
            dual_src.and_then(|src| enemy_action_at(src, tick))
        };
        if step_playback_episode(&mut episode, held, partner_step, true)
            .outcome
            .is_some()
        {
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
        PlaybackTarget::ArchiveGenome {
            source, genome_id, ..
        } => source.read_genome(genome_id).map(Some),
        PlaybackTarget::Scripted { .. } => Ok(None),
    }
}

struct AttributionJob {
    idx: usize,
    cancel: Arc<AtomicBool>,
    rx: Receiver<(
        usize,
        Result<([[f32; MAX_ACTIONS]; 8], Arc<C3Genome>), String>,
    )>,
    handle: Option<JoinHandle<()>>,
}

pub(super) struct Playback {
    instance_id: u64,
    pub source: Option<Arc<Replay>>,
    target: PlaybackTarget,
    case: CreatureCase,
    smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    lesion: C3Lesion,
    driver: EpisodeDriver,
    episode: CreatureEpisode,
    renderer: RasterRenderer,
    native_renderer: NativeVideoRenderer,
    last_frame: Option<(u64, u32, u32, bool)>,
    framebuffer_stale: bool,
    receiver: Option<Receiver<Result<TraceSlot, String>>>,
    inspect: Arc<AtomicBool>,
    trace_cancel: Arc<AtomicBool>,
    seek_hint: Arc<AtomicU64>,
    decisions: Vec<Option<Decision>>,
    /// Applied controls at each decision slot in lockstep with `decisions`,
    /// preserving the last active controls across inactive transition ticks
    /// (e.g. SMB pipes / level transitions) to match training and `trace_genome`.
    applied_controls: Vec<CreatureAction>,
    last_applied_controls: CreatureAction,
    applied_partner_controls: Vec<Option<CreatureAction>>,
    last_applied_partner_controls: Option<CreatureAction>,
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
    shared_genome: Arc<OnceLock<Arc<C3Genome>>>,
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
    #[cfg(test)]
    pub fn new(
        replay: Arc<Replay>,
        entrance_right: bool,
        source: RunSource,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        Self::new_with_rom(replay, entrance_right, source, lesion, inspect, None)
    }

    pub fn new_with_rom(
        replay: Arc<Replay>,
        entrance_right: bool,
        source: RunSource,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        let case = replay.case.with_entrance_right(entrance_right);
        let target = PlaybackTarget::Recorded {
            replay: Arc::clone(&replay),
            source: source.clone(),
        };
        let dual_src = is_dual_seat_replay(&replay)
            .then_some(replay.as_ref())
            .filter(|src| case == src.case);
        let episode = make_playback_episode(
            case,
            EpisodeDriver::External,
            dual_src,
            true,
            smb_rom.clone(),
        )?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let replay_bg = Arc::clone(&replay);
        let initial_genome = replay.live_genome();
        let shared_genome = Arc::new(OnceLock::new());
        if let Some(model) = &initial_genome {
            let _ = shared_genome.set(Arc::clone(model));
        }
        let trace_genome_slot = Arc::clone(&shared_genome);
        let trace_inspect = Arc::clone(&inspect);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        let trace_rom = smb_rom.clone();
        thread::Builder::new()
            .name("duck-replay-brain".into())
            .spawn(move || {
                let res = load_model(&replay_bg, &source).and_then(|model| {
                    let _ = trace_genome_slot.set(Arc::clone(&model));
                    trace_genome(
                        model,
                        Some(replay_bg),
                        case,
                        trace_rom,
                        lesion,
                        trace_inspect,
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
            case,
            smb_rom,
            lesion,
            EpisodeDriver::External,
            episode,
            Some(receiver),
            inspect,
            trace_cancel,
            seek_hint,
            initial_genome,
            shared_genome,
        ))
    }

    #[cfg(test)]
    pub fn new_live(
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: CreatureCase,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        Self::new_live_with_rom(label, generation, genome, case, lesion, inspect, None)
    }

    pub fn new_live_with_rom(
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: CreatureCase,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::LiveGenome {
            label,
            generation,
            genome: Arc::clone(&genome),
            case,
        };
        let episode = CreatureEpisode::new_for_display_with_rom(
            case,
            EpisodeDriver::External,
            smb_rom.clone(),
        )?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let model = Arc::clone(&genome);
        let shared_genome = Arc::new(OnceLock::new());
        let _ = shared_genome.set(Arc::clone(&genome));
        let trace_inspect = Arc::clone(&inspect);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        let trace_rom = smb_rom.clone();
        thread::Builder::new()
            .name("duck-live-replay".into())
            .spawn(move || {
                if let Err(e) = trace_genome(
                    model,
                    None,
                    case,
                    trace_rom,
                    lesion,
                    trace_inspect,
                    hint,
                    cancel,
                    &tx,
                ) {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::from_parts(
            None,
            target,
            case,
            smb_rom,
            lesion,
            EpisodeDriver::External,
            episode,
            Some(receiver),
            inspect,
            trace_cancel,
            seek_hint,
            Some(genome),
            shared_genome,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_archive_with_rom(
        label: String,
        generation: u32,
        source: RunSource,
        genome_id: String,
        case: CreatureCase,
        lesion: C3Lesion,
        inspect: Arc<AtomicBool>,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::ArchiveGenome {
            label,
            generation,
            source: source.clone(),
            genome_id: genome_id.clone(),
            case,
        };
        let episode = CreatureEpisode::new_for_display_with_rom(
            case,
            EpisodeDriver::External,
            smb_rom.clone(),
        )?;
        let (tx, receiver) = mpsc::sync_channel(DECISION_BUFFER);
        let shared_genome = Arc::new(OnceLock::new());
        let trace_genome_slot = Arc::clone(&shared_genome);
        let trace_inspect = Arc::clone(&inspect);
        let trace_cancel = Arc::new(AtomicBool::new(false));
        let seek_hint = Arc::new(AtomicU64::new(0));
        let cancel = Arc::clone(&trace_cancel);
        let hint = Arc::clone(&seek_hint);
        let trace_rom = smb_rom.clone();
        thread::Builder::new()
            .name("duck-archive-replay".into())
            .spawn(move || {
                let res = source.read_genome(&genome_id).and_then(|model| {
                    let _ = trace_genome_slot.set(Arc::clone(&model));
                    trace_genome(
                        model,
                        None,
                        case,
                        trace_rom,
                        lesion,
                        trace_inspect,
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
            case,
            smb_rom,
            lesion,
            EpisodeDriver::External,
            episode,
            Some(receiver),
            inspect,
            trace_cancel,
            seek_hint,
            None,
            shared_genome,
        ))
    }

    #[cfg(test)]
    pub fn new_scripted(case: CreatureCase) -> Result<Self, String> {
        Self::new_scripted_with_rom(case, None)
    }

    pub fn new_scripted_with_rom(
        case: CreatureCase,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        let target = PlaybackTarget::Scripted { case };
        let episode = CreatureEpisode::new_for_display_with_rom(
            case,
            EpisodeDriver::Scripted,
            smb_rom.clone(),
        )?;
        Ok(Self::from_parts(
            None,
            target,
            case,
            smb_rom,
            C3Lesion::None,
            EpisodeDriver::Scripted,
            episode,
            None,
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            None,
            Arc::new(OnceLock::new()),
        ))
    }

    #[cfg(test)]
    fn from_receiver(
        source: Arc<Replay>,
        case: CreatureCase,
        episode: CreatureEpisode,
        receiver: Receiver<Result<TraceSlot, String>>,
    ) -> Self {
        let target = PlaybackTarget::Recorded {
            replay: Arc::clone(&source),
            source: RunSource::Local(std::path::PathBuf::new()),
        };
        Self::from_parts(
            Some(source),
            target,
            case,
            None,
            C3Lesion::None,
            EpisodeDriver::External,
            episode,
            Some(receiver),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            None,
            Arc::new(OnceLock::new()),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        source: Option<Arc<Replay>>,
        target: PlaybackTarget,
        case: CreatureCase,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
        lesion: C3Lesion,
        driver: EpisodeDriver,
        episode: CreatureEpisode,
        receiver: Option<Receiver<Result<TraceSlot, String>>>,
        inspect: Arc<AtomicBool>,
        trace_cancel: Arc<AtomicBool>,
        seek_hint: Arc<AtomicU64>,
        loaded_genome: Option<Arc<C3Genome>>,
        shared_genome: Arc<OnceLock<Arc<C3Genome>>>,
    ) -> Self {
        Self {
            instance_id: NEXT_PLAYBACK_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            source,
            target,
            case,
            smb_rom,
            lesion,
            driver,
            episode,
            renderer: RasterRenderer::new(),
            native_renderer: NativeVideoRenderer::new(),
            last_frame: None,
            framebuffer_stale: false,
            receiver,
            inspect,
            trace_cancel,
            seek_hint,
            decisions: vec![],
            applied_controls: vec![],
            last_applied_controls: CreatureAction::neutral_for(case.task()),
            applied_partner_controls: vec![],
            last_applied_partner_controls: None,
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
            shared_genome,
        }
    }

    pub fn is_scripted(&self) -> bool {
        self.driver == EpisodeDriver::Scripted
    }

    pub fn target(&self) -> &PlaybackTarget {
        &self.target
    }

    pub fn entrance_right(&self) -> bool {
        self.case.entrance_right()
    }

    pub fn task(&self) -> CreatureTask {
        self.case.task()
    }

    pub fn matches(&self, source: &Replay) -> bool {
        self.source.as_ref().is_some_and(|s| {
            s.generation == source.generation
                && s.genome_id == source.genome_id
                && s.case == source.case
        })
    }

    pub fn drivers_identity(&self, action: usize) -> (u64, C3Lesion, usize) {
        (self.instance_id, self.lesion, action)
    }

    pub fn has_pending_attribution(&self) -> bool {
        self.attr_job.is_some()
    }

    fn cached_genome(&self) -> Option<Arc<C3Genome>> {
        self.loaded_genome
            .clone()
            .or_else(|| self.shared_genome.get().cloned())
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
            && self.target.key(self.case.entrance_right()) == target.key(entrance_right)
    }

    /// Returns the recorded replay only when playback is intact (unlesioned)
    /// and running on the recorded side, so lesioned inspections never step
    /// physics or clamp termination against the intact recording.
    fn recorded_source(&self) -> Option<&Replay> {
        (self.lesion == C3Lesion::None)
            .then(|| self.source.as_deref().filter(|src| self.case == src.case))
            .flatten()
    }

    /// Returns the recorded replay when this playback matches a recorded
    /// dual-seat tank or ship case (even under lesions, so causal ablations
    /// test the trained pilot against the exact same opposing neural actions).
    fn dual_seat_source(&self) -> Option<&Replay> {
        self.source
            .as_deref()
            .filter(|src| is_dual_seat_replay(src) && self.case == src.case)
    }

    pub fn current_tick(&self) -> u64 {
        self.episode.progress().tick
    }

    /// Returns the known number of ticks remaining until termination when
    /// playing back a recorded visit or after termination has been observed.
    pub fn known_remaining_ticks(&self) -> Option<u64> {
        let tick = self.episode.progress().tick;
        if let Some(src) = self.recorded_source() {
            Some(src.ticks().saturating_sub(tick))
        } else {
            self.terminal_outcome
                .map(|(term, _)| term.saturating_sub(tick))
        }
    }

    /// True when the NES framebuffer is stale after a headless step (e.g. an
    /// unrecorded episode terminated unexpectedly or a seek was interrupted)
    /// and needs a visual re-seek to present the exact current tick.
    pub fn needs_frame_refresh(&self) -> bool {
        self.framebuffer_stale && self.episode.progress().tick > 0
    }

    pub fn total_ticks(&self) -> u64 {
        let base = if let Some(src) = self.recorded_source() {
            src.ticks().max(1)
        } else if let Some((tick, _)) = self.terminal_outcome {
            tick.max(1)
        } else {
            self.case.max_total_ticks().max(1)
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
            self.case.max_total_ticks()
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
        let progress = self.episode.progress();
        progress.outcome.is_some()
            || self
                .recorded_source()
                .is_some_and(|s| progress.tick >= s.ticks())
            || (self.recorded_source().is_none() && self.error.is_some())
    }

    pub fn reset(&mut self) {
        self.cancel_navigation();
        match make_playback_episode(
            self.case,
            self.driver,
            self.dual_seat_source(),
            true,
            self.smb_rom.clone(),
        ) {
            Ok(episode) => {
                self.episode = episode;
                self.framebuffer_stale = false;
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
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
        let index = (self.episode.progress().tick / u64::from(DECISION_TICKS)) as usize;
        self.drain_to_index(index)
    }

    /// Drains all currently queued decisions from the background trace worker
    /// and returns the exact number of ticks immediately executable without
    /// starving `ready()`, so multi-step callers always render the last tick.
    pub fn available_steps(&mut self) -> usize {
        if self.terminal() || self.error.is_some() {
            return 0;
        }
        if self.driver == EpisodeDriver::Scripted || self.receiver.is_none() {
            return self
                .known_remaining_ticks()
                .map_or(usize::MAX, |r| r.min(usize::MAX as u64) as usize);
        }
        self.drain_available();
        if self.terminal() || self.error.is_some() {
            return 0;
        }
        let buffered_ticks =
            (self.decisions.len() as u64).saturating_mul(u64::from(DECISION_TICKS));
        let mut avail = buffered_ticks.saturating_sub(self.episode.progress().tick);
        if let Some(rem) = self.known_remaining_ticks() {
            avail = avail.min(rem);
        }
        avail.min(usize::MAX as u64) as usize
    }

    fn push_trace_decision(&mut self, slot: TraceSlot) {
        let (decision, partner) = slot;
        if let Some(d) = &decision {
            self.record_decision_events(d);
            self.last_applied_controls = d.action;
        }
        if let Some(p2) = partner {
            self.last_applied_partner_controls = Some(p2);
        }
        self.applied_controls.push(self.last_applied_controls);
        self.applied_partner_controls
            .push(partner.or(self.last_applied_partner_controls));
        self.decisions.push(decision);
    }

    fn drain_available(&mut self) {
        while self.error.is_none() {
            let next = match &self.receiver {
                Some(rx) => rx.try_recv(),
                None => return,
            };
            match next {
                Ok(Ok(decision)) => self.push_trace_decision(decision),
                Ok(Err(e)) => self.error = Some(e),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let index = (self.episode.progress().tick / u64::from(DECISION_TICKS)) as usize;
                    if self.decisions.len() <= index && !self.terminal() {
                        self.error = Some("Decision trace ended before the replay".into());
                    }
                    return;
                }
            }
        }
    }

    fn drain_to_index(&mut self, index: usize) -> bool {
        while self.decisions.len() <= index && self.error.is_none() {
            let next = match &self.receiver {
                Some(rx) => rx.try_recv(),
                None => return true,
            };
            match next {
                Ok(Ok(decision)) => self.push_trace_decision(decision),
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
        if d.jump_rising {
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
        self.step_inner(false, false);
    }

    /// Advances one rendered tick and, when the Brain Inspector is active,
    /// fills any missing causal attribution for the stepped decision in place
    /// so playback does not re-simulate from tick 0 on a background thread.
    pub fn step_with_attribution(&mut self) {
        self.step_inner(false, true);
    }

    /// Advances one tick while skipping NES PPU pixel rendering on intermediate
    /// fast-forward or scrub ticks. Follow with [`Self::step`] on the displayed
    /// tick so the framebuffer reflects the current state.
    pub fn step_headless(&mut self) {
        self.step_inner(true, false);
    }

    fn step_inner(&mut self, headless: bool, compute_inline_attr: bool) {
        if self.terminal() {
            return;
        }
        let tick = self.episode.progress().tick;
        let task = self.case.task();
        let action = if self.driver == EpisodeDriver::Scripted {
            CreatureAction::neutral_for(task)
        } else if let Some(src) = self.recorded_source() {
            src.action_at(tick)
        } else {
            self.applied_controls
                .get((tick / u64::from(DECISION_TICKS)) as usize)
                .copied()
                .unwrap_or(self.last_applied_controls)
        };
        let enemy_ctrl = if self.driver == EpisodeDriver::Scripted {
            None
        } else if let Some(partner) = self
            .recorded_source()
            .and_then(|src| nes_coop_partner_action_at(src, tick))
        {
            Some(partner)
        } else if let Some(src) = self.dual_seat_source() {
            enemy_action_at(src, tick)
        } else {
            self.applied_partner_controls
                .get((tick / u64::from(DECISION_TICKS)) as usize)
                .copied()
                .flatten()
        };
        if compute_inline_attr
            && !headless
            && self.driver != EpisodeDriver::Scripted
            && self.inspect.load(Ordering::Relaxed)
            && tick.is_multiple_of(u64::from(DECISION_TICKS))
        {
            let idx = (tick / u64::from(DECISION_TICKS)) as usize;
            if let Some(Some(decision)) = self.decisions.get(idx)
                && decision.tick == tick
                && decision.attribution.is_none()
                && let Some(model) = self.cached_genome()
                && let Ok(sensor) = self.episode.shared_sensor()
                && let Ok(obs) = self.episode.observation(&sensor)
            {
                let prev_state = decision.prev_state;
                let raw_outputs = decision.outputs;
                let action_count = decision.action_count;
                if let Ok(attr) = compute_single_tick_attribution(
                    &model,
                    &obs,
                    &prev_state,
                    self.lesion,
                    raw_outputs,
                    action_count,
                ) && let Some(Some(decision)) = self.decisions.get_mut(idx)
                {
                    decision.attribution = Some(attr);
                    self.cancel_attribution_job();
                }
            }
        }
        let progress = step_playback_episode(&mut self.episode, action, enemy_ctrl, headless);
        self.framebuffer_stale = headless && self.episode.task().is_nes();
        if let Some(outcome) = progress.outcome
            && self.terminal_outcome.is_none()
        {
            self.terminal_outcome = Some((progress.tick, outcome));
            self.events.push(TimelineEvent {
                tick: progress.tick,
                kind: TimelineEventKind::Terminal,
            });
        }
        if let Some(src) = self.recorded_source()
            && self.terminal()
            && progress != src.progress
        {
            self.error =
                Some("Terminal physics differs from the scored visit in this build".into());
        }
    }

    /// Requests an asynchronous seek to `target_tick`. Advances up to
    /// `SEEK_TICKS_PER_POLL` immediately and retains `pending_seek` across polls
    /// until the trace worker delivers all decisions through `target_tick`.
    pub fn request_seek(&mut self, target_tick: u64) {
        let target = target_tick.min(self.seek_upper_bound());
        self.pending_event_after = None;
        self.pending_seek = Some(target);
        if target > self.episode.progress().tick {
            self.seek_hint.store(target, Ordering::Relaxed);
        } else {
            self.seek_hint.store(0, Ordering::Relaxed);
        }
        let needs_restart = target < self.episode.progress().tick
            || (self.framebuffer_stale && target == self.episode.progress().tick);
        if needs_restart {
            match make_playback_episode(
                self.case,
                self.driver,
                self.dual_seat_source(),
                true,
                self.smb_rom.clone(),
            ) {
                Ok(episode) => {
                    self.episode = episode;
                    self.framebuffer_stale = false;
                    self.terminal_time = Duration::ZERO;
                    self.invalidate_display();
                }
                Err(err) => {
                    self.error = Some(err);
                    self.cancel_navigation();
                    self.invalidate_display();
                    return;
                }
            }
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
        let after = self.episode.progress().tick + 2;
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
            .store(self.case.max_total_ticks(), Ordering::Relaxed);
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
        let needs_restart = target < self.episode.progress().tick
            || (self.framebuffer_stale && target == self.episode.progress().tick);
        if needs_restart {
            match make_playback_episode(
                self.case,
                self.driver,
                self.dual_seat_source(),
                true,
                self.smb_rom.clone(),
            ) {
                Ok(episode) => {
                    self.episode = episode;
                    self.framebuffer_stale = false;
                    self.terminal_time = Duration::ZERO;
                    progressed = true;
                }
                Err(err) => {
                    self.error = Some(err);
                    self.cancel_navigation();
                    self.invalidate_display();
                    return;
                }
            }
        }
        let remaining = target.saturating_sub(self.episode.progress().tick) as usize;
        let budget = max_ticks.min(remaining).min(self.available_steps());
        for stepped in 0..budget {
            if self.terminal() {
                break;
            }
            let render_this_tick = stepped + 1 >= budget || self.known_remaining_ticks() == Some(1);
            let at_destination = self.episode.progress().tick + 1 >= target
                || self.known_remaining_ticks() == Some(1);
            if render_this_tick && at_destination {
                self.step_with_attribution();
            } else if render_this_tick {
                self.step();
            } else {
                self.step_headless();
            }
            progressed = true;
        }
        if self.needs_frame_refresh() {
            let tick = self.episode.progress().tick;
            self.request_seek(tick);
            return;
        }
        if self.episode.progress().tick >= target || self.terminal() || self.error.is_some() {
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
        let budget = max_ticks.min(self.available_steps());
        let mut progressed = false;
        for stepped in 0..budget {
            if self.terminal() {
                break;
            }
            let render_this_tick = stepped + 1 >= budget || self.known_remaining_ticks() == Some(1);
            if render_this_tick {
                self.step();
            } else {
                self.step_headless();
            }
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
            if self.needs_frame_refresh() {
                let term_tick = self.episode.progress().tick;
                self.request_seek(term_tick);
                return None;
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
        let Some(tick) = self.episode.progress().tick.checked_sub(1) else {
            return;
        };
        let idx = (tick / u64::from(DECISION_TICKS)) as usize;
        let Some(Some(decision)) = self.decisions.get(idx) else {
            return;
        };
        if decision.attribution.is_some() {
            if self.attr_job.is_some() {
                self.cancel_attribution_job();
            }
            return;
        }
        if self.attr_job.as_ref().is_some_and(|job| job.idx == idx) {
            return;
        }
        let target_tick = decision.tick;
        let action_count = decision.action_count;
        let raw_outputs = decision.outputs;
        let prev_state = decision.prev_state;
        let case = self.case;
        let lesion = self.lesion;
        let cached_model = self.cached_genome();
        let target = self.target.clone();
        let recorded = (lesion == C3Lesion::None)
            .then(|| {
                self.source
                    .as_ref()
                    .filter(|src| self.case == src.case)
                    .cloned()
            })
            .flatten();
        let dual_source = self
            .source
            .as_ref()
            .filter(|src| is_dual_seat_replay(src) && self.case == src.case)
            .cloned();
        let task = self.case.task();
        let count = (target_tick / u64::from(DECISION_TICKS)) as usize;
        let controls_prefix: Vec<CreatureAction> = if recorded.is_some() {
            Vec::new()
        } else {
            (0..count)
                .map(|i| {
                    self.applied_controls
                        .get(i)
                        .copied()
                        .unwrap_or_else(|| CreatureAction::neutral_for(task))
                })
                .collect()
        };
        let partner_prefix: Vec<Option<CreatureAction>> =
            if recorded.as_deref().is_some_and(is_nes_coop_replay) || dual_source.is_some() {
                Vec::new()
            } else {
                (0..count)
                    .map(|i| self.applied_partner_controls.get(i).copied().flatten())
                    .collect()
            };
        let attr_rom = self.smb_rom.clone();
        self.cancel_attribution_job();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("duck-attr".into())
            .spawn(move || {
                let res = (|| -> Result<([[f32; MAX_ACTIONS]; 8], Arc<C3Genome>), String> {
                    if worker_cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let model = match cached_model {
                        Some(m) => m,
                        None => load_target_genome(&target)?
                            .ok_or_else(|| "No neural model for attribution".to_string())?,
                    };
                    let mut ep = make_playback_episode(
                        case,
                        EpisodeDriver::External,
                        dual_source.as_deref(),
                        false,
                        attr_rom,
                    )?;
                    let sensor = ep.shared_sensor()?;
                    while ep.progress().tick < target_tick {
                        let t = ep.progress().tick;
                        if t.is_multiple_of(64) && worker_cancel.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let action = if let Some(src) = &recorded {
                            src.action_at(t)
                        } else {
                            controls_prefix
                                .get((t / u64::from(DECISION_TICKS)) as usize)
                                .copied()
                                .unwrap_or_else(|| CreatureAction::neutral_for(case.task()))
                        };
                        let partner_action = if let Some(partner) = recorded
                            .as_deref()
                            .and_then(|s| nes_coop_partner_action_at(s, t))
                        {
                            Some(partner)
                        } else if let Some(src) = dual_source.as_deref() {
                            enemy_action_at(src, t)
                        } else {
                            partner_prefix
                                .get((t / u64::from(DECISION_TICKS)) as usize)
                                .copied()
                                .flatten()
                        };
                        if step_playback_episode(&mut ep, action, partner_action, true)
                            .outcome
                            .is_some()
                        {
                            return Err("Episode ended before target tick".into());
                        }
                    }
                    if worker_cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let obs = ep.observation(&sensor)?;
                    let attr = compute_single_tick_attribution(
                        &model,
                        &obs,
                        &prev_state,
                        lesion,
                        raw_outputs,
                        action_count,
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
        self.episode
            .progress()
            .tick
            .checked_sub(1)
            .and_then(|tick| {
                self.decisions
                    .get((tick / u64::from(DECISION_TICKS)) as usize)?
                    .as_ref()
            })
    }

    pub fn signal(&self, action: usize) -> Vec<f32> {
        let Some(tick) = self.episode.progress().tick.checked_sub(1) else {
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
        self.frame_with_goals(max_width, max_height, true)
    }

    pub fn frame_with_goals(
        &mut self,
        max_width: u32,
        max_height: u32,
        show_goals: bool,
    ) -> (String, String, Option<slint::Image>) {
        let case = self.case;
        let width = max_width
            .min(max_height.saturating_mul(u32::from(case.width())) / u32::from(case.height()))
            .max(1);
        let height = (width * u32::from(case.height()) / u32::from(case.width())).max(1);
        let progress = self.episode.progress();
        let key = (progress.tick, width, height, show_goals);
        let image = if self.framebuffer_stale || self.last_frame == Some(key) {
            None
        } else {
            self.last_frame = Some(key);
            let overlay = show_goals.then(|| self.episode.viewer_goal_overlay());
            if let Some(native_frame) = self.episode.native_video_frame() {
                self.native_renderer
                    .present_cropped_with_overlay(native_frame, overlay.as_ref(), progress.tick)
                    .ok()
            } else {
                let mut frame = self.episode.render_frame();
                if let Some(ov) = overlay.as_ref() {
                    crate::goal_overlay::append_world_goal_overlay(
                        &mut frame,
                        width as f32 / height as f32,
                        ov,
                        progress.tick,
                    );
                }
                Some(self.renderer.image_from_frames_with_layout(
                    &[frame],
                    Viewport::new(width as f32, height as f32),
                    FrameLayout::EqualHorizontal,
                    RasterOptions::default(),
                ))
            }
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
            PlaybackTarget::ArchiveGenome {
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
        let side = if case.task().is_nes() {
            if case.entrance_right() {
                "Phase B"
            } else {
                "Phase A"
            }
        } else if case.entrance_right() {
            "Right door"
        } else {
            "Left door"
        };
        let clock = if let Some(src) = self.recorded_source() {
            format!("{} / {}", progress.tick, src.ticks())
        } else if let Some((term, _)) = self.terminal_outcome {
            format!("{} / {}", progress.tick, term)
        } else {
            progress.tick.to_string()
        };
        let posture = self
            .decision()
            .map(|d| format!(" · {}", d.state_badge()))
            .unwrap_or_else(|| {
                if self.driver == EpisodeDriver::Scripted
                    && self.episode.controls_active()
                    && self.episode.secondary_posture()
                {
                    match case.task() {
                        CreatureTask::ClockDuck => " · Ledge".into(),
                        CreatureTask::ClockCrow => " · Flight".into(),
                        CreatureTask::ClockTank => " · Ready".into(),
                        CreatureTask::Spaceling => " · Knocked".into(),
                        CreatureTask::SpacewarsShip => " · Swept".into(),
                        CreatureTask::NesFalling => " · Invuln".into(),
                        CreatureTask::NesSmb | CreatureTask::NesSmbGym => " · Super".into(),
                        CreatureTask::NesContra => " · Armed".into(),
                        CreatureTask::NesSmb2 => " · Carry".into(),
                        CreatureTask::NesBubbleBobble => " · Bubble".into(),
                        CreatureTask::NesSmb3 => " · Suit".into(),
                        CreatureTask::NesLifeForce => " · Armed".into(),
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
            engine_common::CoursePattern::ClockCrow(p) => p.label().to_owned(),
            engine_common::CoursePattern::ClockTank(p) => p.label().to_owned(),
            engine_common::CoursePattern::Spaceling(p) => p.label().to_owned(),
            engine_common::CoursePattern::SpacewarsShip(p) => p.label().to_owned(),
            engine_common::CoursePattern::NesFalling(p) => p.label().to_owned(),
            engine_common::CoursePattern::NesSmb(p) => {
                let (w, l) = p.start_level(case.seed());
                if p.has_multiple_levels() {
                    format!("{} · W{w}-{l}", p.label())
                } else {
                    p.label().to_owned()
                }
            }
            engine_common::CoursePattern::NesSmbGym(p) => {
                if let Some(detail) = self.episode.detail_label() {
                    detail.to_owned()
                } else {
                    p.label().to_owned()
                }
            }
            engine_common::CoursePattern::NesContra(p) => {
                let stage = p.start_stage(case.seed());
                if p.has_multiple_stages() {
                    format!("{} · S{stage}", p.label())
                } else {
                    p.label().to_owned()
                }
            }
            engine_common::CoursePattern::NesSmb2(p) => {
                let level = p.start_level_index(case.seed());
                let (w, s) = engine_common::NesSmb2CoursePattern::level_to_world_stage(level);
                let hero = engine_common::NesSmb2CoursePattern::character_name(
                    engine_common::NesSmb2CoursePattern::start_character(case.seed()),
                );
                if p.has_multiple_levels() {
                    format!("{} · W{}-{}/{hero}", p.label(), w + 1, s + 1)
                } else {
                    format!("{} · {hero}", p.label())
                }
            }
            engine_common::CoursePattern::NesBubbleBobble(p) => {
                let round = p.start_round(case.seed());
                let mode = if p.start_two_player(case.seed()) {
                    "2P Co-Op"
                } else {
                    "1P"
                };
                if p.has_multiple_rounds() {
                    format!("{} · R{round} · {mode}", p.label())
                } else {
                    format!("{} · {mode}", p.label())
                }
            }
            engine_common::CoursePattern::NesSmb3(p) => {
                let stage = engine_agent::nes_training::smb3::start_stage_spec(p, case.seed());
                if p.has_multiple_stages() {
                    format!("{} · {}", p.label(), stage.label)
                } else {
                    p.label().to_owned()
                }
            }
            engine_common::CoursePattern::NesLifeForce(p) => {
                let stage = p.start_stage(case.seed());
                let mode = if p.start_two_player(case.seed()) {
                    "2P Co-Op"
                } else {
                    "1P"
                };
                if matches!(p, engine_common::NesLifeForceCoursePattern::LfGauntlet2) {
                    format!("{} · S{stage} · {mode}", p.label())
                } else {
                    format!("{} · {mode}", p.label())
                }
            }
        };
        let vs_tag = if self.dual_seat_source().is_some() {
            " · vs Neural"
        } else {
            ""
        };
        (
            id,
            format!(
                "{pattern_name}{vs_tag} · {side} · Case {} · Tick {clock}{posture}{terminal}",
                case.seed()
            ),
            image,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_agent::{
        creature_task,
        duck_recipe::{self, DuckCase, DuckControls, Visit},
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
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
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
            tx.try_send(Ok((None, None))).unwrap();
        }
        assert!(matches!(
            tx.try_send(Ok((None, None))),
            Err(TrySendError::Full(_))
        ));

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
        assert_eq!(player.episode.progress().tick, 60);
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
                tx.try_send(Ok((None, None))).unwrap();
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
        assert_eq!(attr.len(), 8);
        assert_eq!(
            attr[7], 0.0,
            "memory causal delta must be zero under NoMemory lesion"
        );
    }

    #[test]
    fn spaceling_live_playback_renders_flat_and_planet_and_supports_memory_lesion() {
        let cases = creature_task::qualification_cases(
            CreatureTask::Spaceling,
            7,
            6,
            &[CoursePattern::Spaceling(
                SpacelingCoursePattern::SpacelingJetpack,
            )],
        );
        let flat_case = cases
            .iter()
            .map(|pair| pair[0])
            .find(|c| {
                !scenario_spaceling_lab::training::case_uses_planet(
                    c.seed(),
                    SpacelingCoursePattern::SpacelingJetpack,
                )
            })
            .expect("flat jetpack case");
        let planet_case = cases
            .iter()
            .map(|pair| pair[0])
            .find(|c| {
                scenario_spaceling_lab::training::case_uses_planet(
                    c.seed(),
                    SpacelingCoursePattern::SpacelingJetpack,
                )
            })
            .expect("planet jetpack case");
        let genome = Arc::new(C3Genome::random_for_binding(
            99,
            0,
            engine_common::brain_controls::BrainBinding::spaceling(),
        ));
        for (label, case) in [
            ("Spaceling Flat", flat_case),
            ("Spaceling Planet", planet_case),
        ] {
            let inspect = Arc::new(AtomicBool::new(true));
            let mut live = Playback::new_live(
                label.into(),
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
            assert!(id.contains(label), "id={id}");
            assert!(details.contains("Jetpack"), "details={details}");
            let img = image.expect("spaceling playback must render a frame");
            assert!(img.size().width > 0 && img.size().height > 0);
            let d = live.decision().expect("spaceling decision present");
            assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
            assert_eq!(d.attribution_for_action(0).unwrap()[7], 0.0);
            assert!(matches!(d.action, CreatureAction::Spaceling(_)));

            let mut scripted = Playback::new_scripted(case).unwrap();
            for _ in 0..30 {
                scripted.step();
            }
            assert_eq!(scripted.current_tick(), 30);
        }
    }

    #[test]
    fn clock_crow_live_playback_renders_and_supports_memory_lesion() {
        let case = creature_task::qualification_cases(
            CreatureTask::ClockCrow,
            11,
            1,
            &[CoursePattern::ClockCrow(
                engine_common::ClockCrowCoursePattern::CrowForage,
            )],
        )[0][0];
        let genome = Arc::new(C3Genome::random_for_binding(
            77,
            0,
            engine_common::brain_controls::BrainBinding::crow(),
        ));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live = Playback::new_live(
            "Crow".into(),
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
        let (id, details, image) = live.frame(320, 240);
        assert!(id.contains("Crow"));
        assert!(details.contains("Forage"), "details={details}");
        let img = image.expect("clock crow playback must render a frame");
        assert!(img.size().width > 0 && img.size().height > 0);
        let d = live.decision().expect("clock crow decision present");
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert_eq!(d.attribution_for_action(0).unwrap()[7], 0.0);
        assert_eq!(d.rising_channel(), 2);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..30 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 30);
    }

    #[test]
    fn clock_tank_live_playback_renders_and_supports_memory_lesion() {
        let case = creature_task::qualification_cases(
            CreatureTask::ClockTank,
            13,
            1,
            &[CoursePattern::ClockTank(
                engine_common::ClockTankCoursePattern::TankDigits,
            )],
        )[0][0];
        let genome = Arc::new(C3Genome::random_for_binding(
            89,
            0,
            engine_common::brain_controls::BrainBinding::tank(),
        ));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live = Playback::new_live(
            "Tank".into(),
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
        let (id, details, image) = live.frame(320, 240);
        assert!(id.contains("Tank"));
        assert!(details.contains("Digits"), "details={details}");
        let img = image.expect("clock tank playback must render a frame");
        assert!(img.size().width > 0 && img.size().height > 0);
        let d = live.decision().expect("clock tank decision present");
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert_eq!(d.attribution_for_action(0).unwrap()[7], 0.0);
        assert_eq!(d.rising_channel(), 3);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..30 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 30);
    }

    #[test]
    fn recorded_dual_seat_tank_replay_matches_scored_physics_and_shows_vs_neural() {
        let case = creature_task::qualification_cases(
            CreatureTask::ClockTank,
            29,
            1,
            &[CoursePattern::ClockTank(
                engine_common::ClockTankCoursePattern::TankDuel,
            )],
        )[0][0];
        let own = Arc::new(C3Genome::random_for_binding(
            301,
            0,
            engine_common::brain_controls::BrainBinding::tank(),
        ));
        let opp = Arc::new(C3Genome::random_for_binding(
            302,
            0,
            engine_common::brain_controls::BrainBinding::tank(),
        ));
        let visit =
            engine_agent::duck_recipe::run_model_against_tank(case, &own, &opp, true).unwrap();
        assert!(visit.is_tank_dual_seat());
        let dir = tempfile::tempdir().unwrap();
        let genomes_dir = dir.path().join("genomes");
        std::fs::create_dir_all(&genomes_dir).unwrap();
        std::fs::write(
            genomes_dir.join(format!("{}.json", own.id())),
            own.to_json().unwrap(),
        )
        .unwrap();
        let mut raw = serde_json::to_value(&visit).unwrap();
        raw.as_object_mut()
            .unwrap()
            .insert("generation".into(), 1.into());
        raw.as_object_mut()
            .unwrap()
            .insert("genome_id".into(), own.id().into());
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(raw).unwrap());
        let source = RunSource::Local(dir.path().to_path_buf());

        let mut player = Playback::new(
            Arc::clone(&replay),
            case.entrance_right(),
            source,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        let target_ticks = visit.progress.tick.min(40);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while player.current_tick() < target_ticks && !player.terminal() {
            assert!(std::time::Instant::now() < deadline);
            if player.ready() {
                player.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(player.error, None);
        let (_, details, image) = player.frame(320, 240);
        assert!(details.contains("vs Neural"), "details={details}");
        assert!(image.is_some());

        // Rewind and step forward again cleanly.
        player.request_seek(10);
        while player.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            player.advance_navigation_budget(SEEK_TICKS_PER_POLL);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(player.error, None);
        assert_eq!(player.current_tick(), 10.min(visit.progress.tick));
    }

    #[test]
    fn nes_falling_live_playback_renders_native_video_and_supports_memory_lesion() {
        let case = creature_task::qualification_cases(
            CreatureTask::NesFalling,
            13,
            1,
            &[CoursePattern::NesFalling(
                engine_common::NesFallingCoursePattern::FallingSurvive,
            )],
        )[0][0];
        let genome = Arc::new(C3Genome::random(55, 0));
        let inspect = Arc::new(AtomicBool::new(true));
        let mut live = Playback::new_live(
            "Falling".into(),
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
        let (id, details, image) = live.frame(320, 240);
        assert!(id.contains("Falling"));
        assert!(details.contains("Falling 30s"), "details={details}");
        assert!(details.contains("Phase A"), "details={details}");
        let img = image.expect("NES Falling playback must render native video image");
        assert_eq!(img.size().width, 256);
        assert_eq!(img.size().height, 224);
        let d = live.decision().expect("NES Falling decision present");
        assert_eq!(d.memory_units(), &[0.0; spacewars_ai::c3::RECURRENT_UNITS]);
        assert_eq!(d.attribution_for_action(0).unwrap()[7], 0.0);

        let mut scripted = Playback::new_scripted(case).unwrap();
        for _ in 0..20 {
            scripted.step();
        }
        assert_eq!(scripted.current_tick(), 20);
        let (_, _, scripted_img) = scripted.frame(320, 240);
        assert!(scripted_img.is_some());
    }

    #[test]
    fn recorded_lesioned_playback_advances_lesioned_physics_matching_live() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(11)
        });
        let genome = Arc::new(C3Genome::random(42, 0));
        let visit = engine_agent::duck_recipe::run_model(case, &genome, true).unwrap();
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
            recorded.episode.progress(),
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
            recorded.episode.progress(),
            live.episode.progress(),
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
    fn recorded_dual_seat_ship_replay_matches_scored_physics_and_exposes_six_channels() {
        let case = creature_task::qualification_cases(
            CreatureTask::SpacewarsShip,
            37,
            1,
            &[CoursePattern::SpacewarsShip(
                engine_common::SpacewarsShipCoursePattern::ShipDogfight,
            )],
        )[0][0];
        let own = Arc::new(C3Genome::random_for_binding(
            401,
            0,
            engine_common::brain_controls::BrainBinding::ship(),
        ));
        let opp = Arc::new(C3Genome::random_for_binding(
            402,
            0,
            engine_common::brain_controls::BrainBinding::ship(),
        ));
        let visit =
            engine_agent::duck_recipe::run_model_against_ship(case, &own, &opp, true).unwrap();
        assert!(visit.is_ship_dual_seat());
        let dir = tempfile::tempdir().unwrap();
        let genomes_dir = dir.path().join("genomes");
        std::fs::create_dir_all(&genomes_dir).unwrap();
        std::fs::write(
            genomes_dir.join(format!("{}.json", own.id())),
            own.to_json().unwrap(),
        )
        .unwrap();
        let mut raw = serde_json::to_value(&visit).unwrap();
        raw.as_object_mut()
            .unwrap()
            .insert("generation".into(), 1.into());
        raw.as_object_mut()
            .unwrap()
            .insert("genome_id".into(), own.id().into());
        let replay: Arc<Replay> = Arc::new(serde_json::from_value(raw).unwrap());
        let source = RunSource::Local(dir.path().to_path_buf());

        let mut player = Playback::new(
            Arc::clone(&replay),
            case.entrance_right(),
            source,
            C3Lesion::None,
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap();
        let target_ticks = visit.progress.tick.min(30);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while player.current_tick() < target_ticks && !player.terminal() {
            assert!(std::time::Instant::now() < deadline);
            if player.ready() {
                player.step();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(player.error, None);
        let decision = player.decision().expect("ship decision");
        assert_eq!(decision.action_count, 6);
        assert!(decision.attribution_for_action(5).is_some());
        assert_eq!(player.signal(4).len(), player.signal(0).len());
        let (_, details, image) = player.frame(320, 240);
        assert!(details.contains("vs Neural"), "details={details}");
        assert!(image.is_some());
    }

    #[test]
    fn nes_playback_seek_uses_headless_steps_and_renders_exact_destination_frame() {
        let case = creature_task::qualification_cases(
            CreatureTask::NesFalling,
            23,
            1,
            &[CoursePattern::NesFalling(
                engine_common::NesFallingCoursePattern::FallingSurvive,
            )],
        )[0][0];

        let mut reference = Playback::new_scripted(case).unwrap();
        for _ in 0..60 {
            reference.step();
        }
        let ref_pixels = reference
            .episode
            .native_video_frame()
            .expect("reference video frame")
            .pixels
            .to_vec();

        let mut sought = Playback::new_scripted(case).unwrap();
        sought.request_seek(60);
        assert_eq!(sought.current_tick(), 60);
        assert!(!sought.framebuffer_stale);
        assert!(!sought.has_pending_navigation());
        let sought_pixels = sought
            .episode
            .native_video_frame()
            .expect("sought video frame")
            .pixels
            .to_vec();
        assert_eq!(
            sought_pixels, ref_pixels,
            "seeking via headless intermediate steps must render the exact destination frame"
        );
        let (_, _, img) = sought.frame(320, 240);
        assert!(img.is_some(), "destination frame must be ready to present");

        // Seeking a live NES Falling replay past an unknown early death must
        // re-render the terminal frame rather than leaving a stale framebuffer.
        let genome = Arc::new(C3Genome::random(91, 0));
        let mut live = Playback::new_live(
            "Falling".into(),
            1,
            genome,
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        live.request_seek(1_800);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while live.has_pending_navigation() {
            assert!(std::time::Instant::now() < deadline);
            let _ = live.advance_navigation_budget(SEEK_TICKS_PER_POLL);
            if live.has_pending_navigation() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(live.terminal());
        assert!(
            !live.framebuffer_stale,
            "unexpected terminal hit during headless seek must refresh the terminal framebuffer"
        );
        let (_, _, term_img) = live.frame(320, 240);
        assert!(term_img.is_some());
    }

    #[test]
    fn nes_playback_renders_last_executable_tick_when_trace_starves_mid_batch() {
        let case = creature_task::qualification_cases(
            CreatureTask::NesFalling,
            3,
            1,
            &[CoursePattern::NesFalling(
                engine_common::NesFallingCoursePattern::FallingSurvive,
            )],
        )[0][0];
        let ep = CreatureEpisode::new_for_display(case, EpisodeDriver::External).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let genome = Arc::new(C3Genome::random(3, 0));
        let (tx, rx) = mpsc::sync_channel(DECISION_BUFFER);
        let d0 = Decision::read(
            &ep,
            &sensor,
            &genome,
            &mut C3State::default(),
            C3Lesion::None,
            0,
            false,
            false,
        )
        .unwrap();
        let d0_action = d0.action;
        let mut player = Playback::from_parts(
            None,
            PlaybackTarget::LiveGenome {
                label: "Falling".into(),
                generation: 1,
                genome,
                case,
            },
            case,
            None,
            C3Lesion::None,
            EpisodeDriver::External,
            ep,
            Some(rx),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            None,
            Arc::new(OnceLock::new()),
        );
        // Queue only 1 decision (tick 0 -> DECISION_TICKS executable ticks) plus one inactive None.
        tx.send(Ok((Some(d0), None))).unwrap();
        assert!(player.frame(256, 224).2.is_some());

        // Plan a 4-tick fast-forward batch; available_steps caps it cleanly so the
        // final executable tick renders with video instead of stalling stale.
        let planned = 4_usize;
        let executable = player.available_steps().min(planned);
        assert_eq!(executable, DECISION_TICKS as usize);
        for step_idx in 0..executable {
            if step_idx + 1 < executable && player.known_remaining_ticks() != Some(1) {
                player.step_headless();
            } else {
                player.step();
            }
        }
        assert!(!player.framebuffer_stale);
        assert!(
            player.frame(256, 224).2.is_some(),
            "starved fast-forward batch must still render the last executable tick"
        );

        // Verify inactive `None` decision preserves the prior applied controls (B5).
        tx.send(Ok((None, None))).unwrap();
        assert_eq!(player.available_steps(), DECISION_TICKS as usize);
        assert_eq!(player.applied_controls[1], d0_action);
    }

    #[test]
    #[ignore = "Requires external local US NTSC Bubble Bobble.nes ROM"]
    fn bubble_bobble_2p_deferred_attribution_matches_live_paired_observation() {
        use engine_agent::nes_training::{NesBubbleBobbleCase, bubble_bobble};
        use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BrainBinding};

        let rom = bubble_bobble::resolve_rom().expect("local Bubble Bobble.nes ROM available");
        let seed_2p = (1..10_000_u64)
            .find(|&s| NesBubbleBobbleCoursePattern::BbRound1.start_two_player(s))
            .expect("2P seed");
        let case = CreatureCase::NesBubbleBobble(NesBubbleBobbleCase::seeded(
            seed_2p,
            NesBubbleBobbleCoursePattern::BbRound1,
            false,
        ));
        let genome = Arc::new(C3Genome::random_for_binding(
            19,
            0,
            BrainBinding::bubble_bobble(),
        ));

        for lesion in [C3Lesion::None, C3Lesion::NoMemory] {
            let inspect = Arc::new(AtomicBool::new(false));
            let mut deferred = Playback::new_live_with_rom(
                "bb-deferred".into(),
                1,
                Arc::clone(&genome),
                case,
                lesion,
                Arc::clone(&inspect),
                Some(Arc::clone(&rom)),
            )
            .unwrap();
            let mut eager = Playback::new_live_with_rom(
                "bb-eager".into(),
                1,
                Arc::clone(&genome),
                case,
                lesion,
                Arc::new(AtomicBool::new(true)),
                Some(Arc::clone(&rom)),
            )
            .unwrap();

            let target = 85_u64;
            deferred.request_seek(target);
            eager.request_seek(target);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while (deferred.has_pending_navigation() || eager.has_pending_navigation())
                && std::time::Instant::now() < deadline
            {
                let _ = deferred.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                let _ = eager.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(deferred.current_tick(), target);
            assert_eq!(eager.current_tick(), target);

            // Trigger deferred attribution on the stopped 2P frame.
            inspect.store(true, Ordering::Relaxed);
            while deferred.decision().and_then(|d| d.attribution).is_none()
                && std::time::Instant::now() < deadline
            {
                deferred.request_current_attribution();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let d_attr = deferred
                .decision()
                .and_then(|d| d.attribution)
                .expect("deferred attribution populated");
            let e_attr = eager
                .decision()
                .and_then(|d| d.attribution)
                .expect("eager attribution populated");
            let mut max_diff = 0.0_f32;
            for p in 0..8 {
                for a in 0..3 {
                    max_diff = max_diff.max((d_attr[p][a] - e_attr[p][a]).abs());
                }
            }
            assert!(
                max_diff < 1e-6,
                "N1 regression ({lesion:?}): deferred 2P attribution diverged from paired observation by {max_diff}"
            );
        }
    }

    #[test]
    #[ignore = "Requires external local US NTSC Life Force.nes ROM"]
    fn life_force_2p_deferred_attribution_matches_live_paired_observation() {
        use engine_agent::nes_training::{NesLifeForceCase, life_force};
        use engine_common::{NesLifeForceCoursePattern, brain_controls::BrainBinding};

        let rom = life_force::resolve_rom().expect("local Life Force.nes ROM available");
        let seed_2p = (1..10_000_u64)
            .find(|&s| NesLifeForceCoursePattern::LfStage1.start_two_player(s))
            .expect("2P seed");
        let case = CreatureCase::NesLifeForce(NesLifeForceCase::seeded(
            seed_2p,
            NesLifeForceCoursePattern::LfStage1,
            false,
        ));
        let genome = Arc::new(C3Genome::random_for_binding(
            29,
            0,
            BrainBinding::life_force(),
        ));

        for lesion in [C3Lesion::None, C3Lesion::NoMemory] {
            let inspect = Arc::new(AtomicBool::new(false));
            let mut deferred = Playback::new_live_with_rom(
                "lf-deferred".into(),
                1,
                Arc::clone(&genome),
                case,
                lesion,
                Arc::clone(&inspect),
                Some(Arc::clone(&rom)),
            )
            .unwrap();
            let mut eager = Playback::new_live_with_rom(
                "lf-eager".into(),
                1,
                Arc::clone(&genome),
                case,
                lesion,
                Arc::new(AtomicBool::new(true)),
                Some(Arc::clone(&rom)),
            )
            .unwrap();

            let target = 85_u64;
            deferred.request_seek(target);
            eager.request_seek(target);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while (deferred.has_pending_navigation() || eager.has_pending_navigation())
                && std::time::Instant::now() < deadline
            {
                let _ = deferred.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                let _ = eager.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(deferred.current_tick(), target);
            assert_eq!(eager.current_tick(), target);

            inspect.store(true, Ordering::Relaxed);
            while deferred.decision().and_then(|d| d.attribution).is_none()
                && std::time::Instant::now() < deadline
            {
                deferred.request_current_attribution();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let d_attr = deferred
                .decision()
                .and_then(|d| d.attribution)
                .expect("deferred attribution populated");
            let e_attr = eager
                .decision()
                .and_then(|d| d.attribution)
                .expect("eager attribution populated");
            let mut max_diff = 0.0_f32;
            for p in 0..8 {
                for a in 0..4 {
                    max_diff = max_diff.max((d_attr[p][a] - e_attr[p][a]).abs());
                }
            }
            assert!(
                max_diff < 1e-6,
                "Life Force 2P ({lesion:?}): deferred attribution diverged from paired observation by {max_diff}"
            );
        }
    }

    #[test]
    fn inline_attribution_fills_previously_buffered_decisions_on_reset_without_background_replay() {
        let case = CreatureCase::ClockDuck(DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(7)
        });
        let genome = Arc::new(C3Genome::random(42, 0));
        let inspect = Arc::new(AtomicBool::new(false));
        let mut looped = Playback::new_live(
            "duck-loop".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::None,
            Arc::clone(&inspect),
        )
        .unwrap();
        let mut eager = Playback::new_live(
            "duck-eager".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while looped.decision().is_none() || eager.decision().is_none() {
            assert!(std::time::Instant::now() < deadline);
            if looped.available_steps() > 0 && looped.decision().is_none() {
                looped.step();
            }
            if eager.available_steps() > 0 && eager.decision().is_none() {
                eager.step();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // Step a few active ticks while Brain Inspector is closed so decisions are cached without attribution.
        for _ in 0..4 {
            while looped.available_steps() == 0 {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            looped.step();
        }
        let target_tick = looped.current_tick();
        assert!(
            looped.decision().unwrap().attribution.is_none(),
            "buffered decision with inspector closed should start without attribution"
        );
        while eager.current_tick() < target_tick {
            if eager.available_steps() > 0 {
                eager.step();
            } else {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let expected_attr = eager
            .decision()
            .and_then(|d| d.attribution)
            .expect("eager attribution");

        // Open Brain Inspector and replay from tick 0 (as when a replay loops or scrubs back).
        inspect.store(true, Ordering::Relaxed);
        looped.reset();
        while looped.current_tick() < target_tick {
            let final_step = looped.current_tick() + 1 == target_tick;
            if final_step {
                looped.step_with_attribution();
            } else {
                looped.step_headless();
            }
        }
        assert!(
            !looped.has_pending_attribution(),
            "inline attribution during rendered playback should not spawn a background replay thread"
        );
        let inline_attr = looped.decision().and_then(|d| d.attribution).expect(
            "inline attribution must populate immediately on rendered step_with_attribution()",
        );
        let mut max_diff = 0.0_f32;
        for p in 0..8 {
            for a in 0..4 {
                max_diff = max_diff.max((inline_attr[p][a] - expected_attr[p][a]).abs());
            }
        }
        assert!(
            max_diff < 1e-6,
            "inline attribution must match eager attribution exactly (max_diff={max_diff})"
        );
    }

    #[test]
    fn shared_genome_handoff_powers_inline_attribution_for_archive_playback() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-archive-inline");
        let cfg = engine_agent::trainer::TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 1,
            cases_per_generation: 1,
            workers: 1,
            ..engine_agent::trainer::TrainerConfig::curriculum_2d()
        };
        let mut trainer = engine_agent::trainer::Trainer::new(cfg, dir.clone()).unwrap();
        let gen1 = trainer.run_generation().unwrap();
        drop(trainer);
        let case = gen1.best.case;
        let genome_id = gen1.champion.genome.clone();

        let inspect = Arc::new(AtomicBool::new(false));
        let mut archive = Playback::new_archive_with_rom(
            "Arch".into(),
            1,
            RunSource::Local(dir),
            genome_id,
            case,
            C3Lesion::None,
            Arc::clone(&inspect),
            None,
        )
        .unwrap();
        assert!(
            archive.loaded_genome.is_none(),
            "archive playback starts without an inline loaded_genome"
        );

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while archive.decision().is_none() {
            assert!(std::time::Instant::now() < deadline);
            if archive.available_steps() > 0 {
                archive.step();
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let target_tick = archive.current_tick();
        assert!(
            archive.decision().unwrap().attribution.is_none(),
            "buffered archive decision starts without attribution while inspector is closed"
        );
        assert!(
            archive.shared_genome.get().is_some(),
            "trace worker must publish the loaded genome via shared_genome"
        );

        // Plain `step()` on an unfocused pane must NOT compute inline attribution,
        // while `step_with_attribution()` on the focused pane must fill it immediately.
        inspect.store(true, Ordering::Relaxed);
        archive.reset();
        while archive.current_tick() < target_tick {
            archive.step();
        }
        assert!(
            archive.decision().unwrap().attribution.is_none(),
            "plain step() must not compute inline attribution for unfocused panes"
        );

        archive.reset();
        while archive.current_tick() < target_tick {
            if archive.current_tick() + 1 == target_tick {
                archive.step_with_attribution();
            } else {
                archive.step_headless();
            }
        }
        assert!(
            archive.decision().unwrap().attribution.is_some(),
            "step_with_attribution() must use shared_genome to fill attribution inline"
        );
        assert!(!archive.has_pending_attribution());
    }

    #[test]
    fn toggling_viewer_goal_overlay_refreshes_paused_frame_and_changes_pixels() {
        let case = CreatureCase::default_for_task(CreatureTask::ClockDuck, 1);
        let genome = Arc::new(C3Genome::random(7, 0));
        let mut live = Playback::new_live(
            "GoalOverlay".into(),
            1,
            genome,
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        // Advance past Clock Duck's door-entrance intro so the live navigation goal is active.
        for _ in 0..180 {
            if live.episode.tick_sample().is_some() {
                break;
            }
            live.step();
        }
        assert!(live.episode.tick_sample().is_some());
        let (_, _, with_goals) = live.frame_with_goals(320, 180, true);
        let (_, _, cached_same) = live.frame_with_goals(320, 180, true);
        let (_, _, without_goals) = live.frame_with_goals(320, 180, false);

        assert!(with_goals.is_some(), "initial frame renders");
        assert!(cached_same.is_none(), "unchanged toggle hits frame cache");
        let img_on = with_goals.unwrap().to_rgb8().unwrap();
        let img_off = without_goals
            .expect("toggling goals off must invalidate frame cache immediately")
            .to_rgb8()
            .unwrap();
        assert_ne!(
            img_on.as_bytes(),
            img_off.as_bytes(),
            "enabling vs disabling goal overlay must visibly change rendered frame pixels"
        );
    }
}
