//! Reusable real-time asynchronous Cadence driver for Super Mario Bros.
//!
//! Runs a deterministic headless lookahead [`NesMachine`] on a dedicated
//! background planning thread so the visible 60 FPS emulator consumes queued
//! controller inputs without ever stalling for beam search. When human input
//! takes over (or state diverges), the lookahead buffer flushes cleanly and
//! re-seeds directly from a [`RollbackSlot`] when Cadence resumes.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use engine_nes::{
    AudioOutput, CartridgeImage, ControllerButtons, FrameInput, MachineConfig, NesMachine,
    RollbackSlot, VideoOutput,
};
use smb_model::ir::Snapshot;
use smb_model::profile::{
    ALLOWED, CAMERA_HIGH, CAMERA_LOW, MOTION_DIRECTION, SmbState, Y_PAGE, read_state,
};
use smb_model::resistance::Side;

use crate::live_map::LiveMap;
use crate::objects;
use crate::plan::{self, FallLaw, InputKey, SearchVisuals};
use crate::ring_ground::{ClauseFlags, RingGround};
use crate::sketch::{BodyRuler, Press, SideLaw, Sketch, lift_floors};
use crate::transitions::{self, Decision as TransitionDecision, Gate as TransitionGate, Journey};

// SMB1 RAM addresses read at decision hand-overs to seed Sketch physics.
const V_FORCE_LO: u16 = 0x0433;
const V_RESIDUE: u16 = 0x0416;
const HOLD_GRAVITY: u16 = 0x0709;
const RELEASE_GRAVITY: u16 = 0x070A;
const RUN_GRACE: u16 = 0x0783;
const TAKE_OFF_Y: u16 = 0x0708;
const AREA_TYPE: u16 = 0x074E;
const UNDER_WATER: u16 = 0x0704;

/// Collision-map clause flags matching the validated 28-clear Cadence board:
/// - `claimed_air`: treat ahead-of-camera `$00` ring entries as empty air rather
///   than `Unknown` so treetop/bridge levels (1-3, 3-3, etc.) see upcoming gaps
///   before reaching the ledge lip.
/// - `land_veto`: prevent `$5F`/`$60` water tiles from reading as solid floors.
const CANONICAL_CLAUSES: ClauseFlags = ClauseFlags {
    land_veto: true,
    claimed_air: true,
};

/// Configuration for live real-time Cadence play.
#[derive(Clone, Debug)]
pub struct CadenceConfig {
    /// Frames played between ordinary replans (default: 50, ~0.83 s).
    pub cadence_frames: usize,
    /// Search horizon in sketch frames (default: 240, 4.0 s).
    pub horizon: u64,
    /// Nominal beam width when the lookahead buffer is healthy (default: 192).
    pub beam: usize,
    /// Reduced beam width used automatically if the lookahead buffer runs low.
    pub low_buffer_beam: usize,
    /// Target lookahead frames to keep pre-computed ahead of visible play (default: 120, 2.0 s).
    pub target_buffer_frames: usize,
    /// Neutral frames used to prime deterministic mid-level hand-offs (default: 8, ~133 ms).
    pub prime_neutral_frames: u32,
    /// Automatically press Start on the SMB1 title screen when idle.
    pub auto_start_title: bool,
    /// Capture alternative beam trajectories and lethal harm points for overlays.
    pub capture_visuals: bool,
    /// Maximum number of alternative candidate trajectories to trace per plan.
    pub max_alternatives: usize,
    /// Maximum number of deduplicated lethal contact markers to retain per plan.
    pub max_harm_points: usize,
    /// Optional artificial planning delay used only in tests to verify overload convergence.
    #[cfg(test)]
    pub test_plan_delay_ms: u64,
}

impl Default for CadenceConfig {
    fn default() -> Self {
        Self {
            cadence_frames: 50,
            horizon: 240,
            beam: 192,
            low_buffer_beam: 128,
            target_buffer_frames: 120,
            prime_neutral_frames: 8,
            auto_start_title: true,
            capture_visuals: true,
            max_alternatives: 5,
            max_harm_points: 48,
            #[cfg(test)]
            test_plan_delay_ms: 0,
        }
    }
}

/// High-level operating state of the real-time Cadence driver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CadenceStatus {
    /// Waiting for an initial sync snapshot or SMB1 gameplay.
    #[default]
    Idle,
    /// Background thread is priming its first plan from a live snapshot.
    Priming,
    /// Executing pre-planned inputs with deterministic lookahead.
    Active,
    /// Passing cleanly through a title screen, level intro, pipe, or flagpole animation.
    Transition,
    /// Yielded cleanly to manual P1 controller input; planner is asleep.
    HumanTakeover,
}

impl CadenceStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Priming => "PRIMING",
            Self::Active => "ACTIVE",
            Self::Transition => "TRANSITION",
            Self::HumanTakeover => "HUMAN",
        }
    }
}

/// Immutable visual artifacts produced by one beam-search decision.
/// Shared via [`Arc`] so 60 FPS overlay polling performs zero allocations.
#[derive(Clone, Debug, Default)]
pub struct CadencePlanVisual {
    pub plan_id: u64,
    /// Planned `(world_x, field_y)` trail for every frame of the chosen tape.
    pub planned_trail: Vec<(u16, i16)>,
    /// Faint runner-up candidate trajectories `(world_x, field_y)`.
    pub alternative_trails: Vec<Vec<(u16, i16)>>,
    /// Deduplicated `(world_x, field_y)` coordinates rejected for lethal contact.
    pub harm_points: Vec<(u16, i16)>,
    /// Active search goal X and live collision-map frontier X.
    pub goal_x: u16,
    pub front_px: u32,
    pub plan_ms: f32,
    pub expanded: u64,
    pub beam_used: usize,
    pub route_found: bool,
}

/// Lightweight per-frame snapshot used by the client overlay renderer.
#[derive(Clone, Debug, Default)]
pub struct CadenceOverlaySnapshot {
    pub status: CadenceStatus,
    pub camera_x: u16,
    pub mario_x: u16,
    pub mario_y: i16,
    pub world: u8,
    pub level: u8,
    pub step_in_plan: usize,
    pub visual: Option<Arc<CadencePlanVisual>>,
    pub buffer_frames: usize,
    pub target_buffer_frames: usize,
    pub last_plan_ms: f32,
    pub last_expanded: u64,
    pub last_beam: usize,
    pub prediction_error_px: u16,
    pub max_prediction_error_px: u16,
    pub underruns: u64,
    pub resyncs: u64,
    pub plans_computed: u64,
    pub active_buttons: ControllerButtons,
}

#[derive(Clone)]
struct PlannedFrame {
    buttons: ControllerButtons,
    expected_frame_id: u64,
    expected_x: u16,
    expected_world_level: (u8, u8),
    in_control: bool,
    step_in_plan: usize,
    predicted_pos: Option<(u16, i16)>,
    visual: Option<Arc<CadencePlanVisual>>,
}

struct SyncRequest {
    epoch: u64,
    rollback: RollbackSlot,
    prime_neutral_frames: u32,
}

struct SharedState {
    epoch: u64,
    paused_by_human: bool,
    shutdown: bool,
    planner_busy: bool,
    visible_consumed_frame_id: Option<u64>,
    stale_overrun: bool,
    overload_level: u32,
    healthy_plans_streak: u32,
    observed_plan_frames: u32,
    pending_sync: Option<SyncRequest>,
    queue: VecDeque<PlannedFrame>,
    last_plan_ms: f32,
    last_expanded: u64,
    last_beam: usize,
    plans_computed: u64,
    worker_error: Option<String>,
}

/// Lock-free cancellation signals polled at every search depth boundary so
/// Drop, human takeover, and explicit resyncs abort an active search in <5 ms.
struct CancelSignals {
    active_epoch: AtomicU64,
    shutdown: AtomicBool,
}

impl CancelSignals {
    fn new() -> Self {
        Self {
            active_epoch: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
        }
    }

    fn is_canceled(&self, epoch: u64) -> bool {
        self.shutdown.load(Ordering::Relaxed) || self.active_epoch.load(Ordering::Relaxed) != epoch
    }
}

/// Real-time asynchronous Cadence player with deterministic lookahead buffering.
pub struct CadenceDriver {
    config: CadenceConfig,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    cancel: Arc<CancelSignals>,
    worker: Option<JoinHandle<()>>,
    synced_epoch: Option<u64>,
    priming_until_frame_id: Option<u64>,
    last_visible_frame_id: Option<u64>,
    current_prime_frames: u32,
    status: CadenceStatus,
    active_visual: Option<Arc<CadencePlanVisual>>,
    last_step_in_plan: usize,
    last_prediction_error_px: u16,
    max_prediction_error_px: u16,
    underruns: u64,
    resyncs: u64,
    last_buttons: ControllerButtons,
    overlay: CadenceOverlaySnapshot,
}

impl CadenceDriver {
    /// Spawns a new background Cadence planner bound to `cartridge`.
    pub fn try_new(cartridge: CartridgeImage, config: CadenceConfig) -> Result<Self, String> {
        let shared = Arc::new((
            Mutex::new(SharedState {
                epoch: 0,
                paused_by_human: false,
                shutdown: false,
                planner_busy: false,
                visible_consumed_frame_id: None,
                stale_overrun: false,
                overload_level: 0,
                healthy_plans_streak: 0,
                observed_plan_frames: config.prime_neutral_frames,
                pending_sync: None,
                queue: VecDeque::with_capacity(config.target_buffer_frames.saturating_add(64)),
                last_plan_ms: 0.0,
                last_expanded: 0,
                last_beam: config.beam,
                plans_computed: 0,
                worker_error: None,
            }),
            Condvar::new(),
        ));
        let cancel = Arc::new(CancelSignals::new());
        let worker_shared = Arc::clone(&shared);
        let worker_cancel = Arc::clone(&cancel);
        let worker_config = config.clone();
        let worker = thread::Builder::new()
            .name("smb-cadence-planner".to_string())
            .spawn(move || planner_thread(cartridge, worker_config, worker_shared, worker_cancel))
            .map_err(|error| format!("could not spawn Cadence planner thread: {error}"))?;

        let target = config.target_buffer_frames;
        let prime = config.prime_neutral_frames;
        Ok(Self {
            config,
            shared,
            cancel,
            worker: Some(worker),
            synced_epoch: None,
            priming_until_frame_id: None,
            last_visible_frame_id: None,
            current_prime_frames: prime,
            status: CadenceStatus::Idle,
            active_visual: None,
            last_step_in_plan: 0,
            last_prediction_error_px: 0,
            max_prediction_error_px: 0,
            underruns: 0,
            resyncs: 0,
            last_buttons: ControllerButtons::NONE,
            overlay: CadenceOverlaySnapshot {
                target_buffer_frames: target,
                ..CadenceOverlaySnapshot::default()
            },
        })
    }

    /// Convenience constructor for tests and callers that expect thread spawn to succeed.
    pub fn new(cartridge: CartridgeImage, config: CadenceConfig) -> Self {
        Self::try_new(cartridge, config).expect("spawn Cadence planner thread")
    }

    /// Returns any terminal error observed on the background planner thread.
    pub fn take_error(&self) -> Option<String> {
        let (lock, _) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.worker_error.take()
    }

    /// Returns whether Cadence currently owns P1 control (i.e. has not yielded to human).
    pub fn is_active(&self) -> bool {
        self.status != CadenceStatus::HumanTakeover
    }

    /// Immediately yields control to human input, canceling any active search,
    /// discarding queued lookahead frames, and putting the planner thread to sleep.
    pub fn yield_to_human(&mut self) {
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.epoch = state.epoch.wrapping_add(1);
        self.cancel
            .active_epoch
            .store(state.epoch, Ordering::Relaxed);
        state.paused_by_human = true;
        state.planner_busy = false;
        state.visible_consumed_frame_id = None;
        state.stale_overrun = false;
        state.pending_sync = None;
        state.queue.clear();
        cvar.notify_all();
        drop(state);

        self.synced_epoch = None;
        self.priming_until_frame_id = None;
        self.last_visible_frame_id = None;
        self.active_visual = None;
        self.last_buttons = ControllerButtons::NONE;
        self.status = CadenceStatus::HumanTakeover;
        self.overlay.status = CadenceStatus::HumanTakeover;
        self.overlay.visual = None;
        self.overlay.buffer_frames = 0;
        self.overlay.active_buttons = ControllerButtons::NONE;
    }

    /// Resumes Cadence control from the live emulator's exact current state.
    pub fn resume_from(&mut self, machine: &NesMachine) {
        self.current_prime_frames = self.config.prime_neutral_frames;
        self.request_sync(machine, false, false);
    }

    /// Resets Cadence after an episode or round restart and begins planning from `machine`.
    pub fn reset_from(&mut self, machine: &NesMachine) {
        self.underruns = 0;
        self.resyncs = 0;
        self.max_prediction_error_px = 0;
        self.last_prediction_error_px = 0;
        self.current_prime_frames = self.config.prime_neutral_frames;
        self.last_visible_frame_id = None;
        self.request_sync(machine, false, false);
    }

    /// Non-blocking 60 FPS tick for live play. Never runs beam search on the caller thread.
    pub fn next_buttons(&mut self, machine: &NesMachine) -> ControllerButtons {
        self.poll_buttons(machine, Duration::ZERO)
    }

    /// Deterministic tick that waits up to `timeout` when the lookahead queue is
    /// priming or catching up (suited to headless tests and offline race evaluation).
    pub fn next_buttons_blocking(
        &mut self,
        machine: &NesMachine,
        timeout: Duration,
    ) -> ControllerButtons {
        self.poll_buttons(machine, timeout)
    }

    /// Returns the most recent lightweight overlay snapshot for rendering.
    pub fn overlay_snapshot(&self) -> CadenceOverlaySnapshot {
        self.overlay.clone()
    }

    fn request_sync(
        &mut self,
        machine: &NesMachine,
        count_as_resync: bool,
        escalate_overload: bool,
    ) {
        let st = read_state(machine);
        let frame_id = machine.ppu().frame_id();
        let rollback = machine.rollback_slot();

        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if escalate_overload {
            state.overload_level = state.overload_level.saturating_add(1).min(4);
            state.healthy_plans_streak = 0;
            let measured = state.observed_plan_frames;
            self.current_prime_frames = self
                .current_prime_frames
                .saturating_mul(2)
                .max(measured)
                .clamp(self.config.prime_neutral_frames.max(8), 90);
        } else if !count_as_resync {
            state.overload_level = 0;
            state.healthy_plans_streak = 0;
        }
        let prime_frames = if st.is_in_control() {
            self.current_prime_frames
        } else {
            0
        };
        state.epoch = state.epoch.wrapping_add(1);
        let epoch = state.epoch;
        self.cancel.active_epoch.store(epoch, Ordering::Relaxed);
        state.paused_by_human = false;
        state.planner_busy = true;
        state.visible_consumed_frame_id = None;
        state.stale_overrun = false;
        state.queue.clear();
        state.pending_sync = Some(SyncRequest {
            epoch,
            rollback,
            prime_neutral_frames: prime_frames,
        });
        cvar.notify_all();
        drop(state);

        self.synced_epoch = Some(epoch);
        self.priming_until_frame_id =
            (prime_frames > 0).then(|| frame_id + u64::from(prime_frames));
        self.active_visual = None;
        self.last_step_in_plan = 0;
        self.status = if st.is_in_control() {
            CadenceStatus::Priming
        } else {
            CadenceStatus::Transition
        };
        if count_as_resync {
            self.resyncs = self.resyncs.saturating_add(1);
        }
    }

    fn poll_buttons(&mut self, machine: &NesMachine, wait_timeout: Duration) -> ControllerButtons {
        let st = read_state(machine);
        let frame_id = machine.ppu().frame_id();
        let camera_x = read_camera_x(machine);

        if self.status == CadenceStatus::HumanTakeover {
            self.last_visible_frame_id = Some(frame_id);
            self.update_overlay(&st, camera_x, 0, 0.0, 0, self.config.beam, 0);
            return ControllerButtons::NONE;
        }

        // Detect an external backward discontinuity (e.g. rollback restore or
        // savestate rewind) and invalidate any queued future inputs immediately.
        let jumped_backward = self
            .last_visible_frame_id
            .is_some_and(|prev| frame_id < prev);
        self.last_visible_frame_id = Some(frame_id);
        if jumped_backward {
            self.request_sync(machine, true, false);
        } else if self.synced_epoch.is_none() {
            self.request_sync(machine, false, false);
        }

        // During a mid-level deterministic prime window, emit neutral inputs until
        // the exact frame where the lookahead emulator starts planning.
        if let Some(target_frame) = self.priming_until_frame_id {
            if frame_id < target_frame {
                self.status = CadenceStatus::Priming;
                self.last_buttons = ControllerButtons::NONE;
                let (buf, ms, exp, beam, plans) = self.read_stats();
                self.update_overlay(&st, camera_x, buf, ms, exp, beam, plans);
                return ControllerButtons::NONE;
            }
            self.priming_until_frame_id = None;
        }

        let (lock, cvar) = &*self.shared;
        let deadline = (!wait_timeout.is_zero()).then(|| Instant::now() + wait_timeout);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());

        if guard.stale_overrun {
            let ms = guard.last_plan_ms;
            let exp = guard.last_expanded;
            let beam = guard.last_beam;
            let plans = guard.plans_computed;
            guard.stale_overrun = false;
            drop(guard);

            if st.is_in_control() {
                self.underruns = self.underruns.saturating_add(1);
            }
            self.request_sync(machine, true, true);
            self.last_buttons = ControllerButtons::NONE;
            self.update_overlay(&st, camera_x, 0, ms, exp, beam, plans);
            return ControllerButtons::NONE;
        }

        loop {
            while let Some(front) = guard.queue.front() {
                if front.expected_frame_id < frame_id {
                    guard.queue.pop_front();
                } else {
                    break;
                }
            }
            if let Some(front) = guard.queue.front()
                && front.expected_frame_id == frame_id
            {
                let planned = guard.queue.pop_front().unwrap();
                let buf = guard.queue.len();
                let ms = guard.last_plan_ms;
                let exp = guard.last_expanded;
                let beam = guard.last_beam;
                let plans = guard.plans_computed;
                // Wake planner whenever queue drops below target depth.
                if buf < self.config.target_buffer_frames {
                    cvar.notify_all();
                }
                drop(guard);

                let state_matches = planned.expected_x == st.absolute_x
                    && planned.expected_world_level == (st.world, st.level);
                if !state_matches {
                    // External state drift (e.g. save-state load or manual poke): resync cleanly.
                    self.request_sync(machine, true, false);
                    self.last_buttons = ControllerButtons::NONE;
                    self.update_overlay(&st, camera_x, 0, ms, exp, beam, plans);
                    return ControllerButtons::NONE;
                }

                self.status = if planned.in_control {
                    CadenceStatus::Active
                } else {
                    CadenceStatus::Transition
                };
                self.active_visual = planned.visual;
                self.last_step_in_plan = planned.step_in_plan;
                if let Some((px, py)) = planned.predicted_pos {
                    let dx = st.absolute_x.abs_diff(px);
                    let dy = (st.field_y() as i16).abs_diff(py);
                    self.last_prediction_error_px = dx.max(dy);
                    self.max_prediction_error_px = self
                        .max_prediction_error_px
                        .max(self.last_prediction_error_px);
                } else {
                    self.last_prediction_error_px = 0;
                }
                self.last_buttons = planned.buttons;
                self.update_overlay(&st, camera_x, buf, ms, exp, beam, plans);
                return planned.buttons;
            }

            if let Some(until) = deadline {
                let now = Instant::now();
                if now < until && !guard.shutdown && guard.worker_error.is_none() {
                    let (new_guard, _) = cvar
                        .wait_timeout(guard, until.saturating_duration_since(now))
                        .unwrap_or_else(|e| e.into_inner());
                    guard = new_guard;
                    continue;
                }
            }
            break;
        }

        // Queue empty or ahead of frame_id (underrun on a slow or busy machine).
        // Record that `frame_id` is now consumed with neutral input so if the worker
        // finishes a delayed search for `<= frame_id`, it immediately recognizes the
        // divergence, records its true latency, and requests an escalated resync.
        guard.visible_consumed_frame_id = Some(
            guard
                .visible_consumed_frame_id
                .map_or(frame_id, |prev| prev.max(frame_id)),
        );
        let buf = guard.queue.len();
        let ms = guard.last_plan_ms;
        let exp = guard.last_expanded;
        let beam = guard.last_beam;
        let plans = guard.plans_computed;
        let stale_overrun = guard.stale_overrun;
        if stale_overrun {
            guard.stale_overrun = false;
        }
        let sync_pending = guard.pending_sync.is_some();
        let planner_busy = guard.planner_busy;
        let queue_ahead = guard
            .queue
            .front()
            .is_some_and(|f| f.expected_frame_id > frame_id);
        drop(guard);

        if st.is_in_control() {
            self.underruns = self.underruns.saturating_add(1);
        }
        // Let any currently executing search finish so it records its true wall-clock
        // latency instead of starving by repeatedly canceling mid-search. Once the
        // planner flags a stale overrun or becomes idle without a matching frame,
        // escalate overload reduction (narrower beam + wider prime window) so recovery
        // converges even on a heavily contended host.
        if stale_overrun || (!queue_ahead && !sync_pending && !planner_busy) {
            self.request_sync(machine, true, stale_overrun || st.is_in_control());
        } else if queue_ahead && self.priming_until_frame_id.is_none() && !planner_busy {
            // Stale future queue left after an unexpected discontinuity.
            self.request_sync(machine, true, false);
        }
        self.status = if st.is_in_control() {
            CadenceStatus::Priming
        } else {
            CadenceStatus::Transition
        };
        self.last_buttons = ControllerButtons::NONE;
        self.update_overlay(&st, camera_x, buf, ms, exp, beam, plans);
        ControllerButtons::NONE
    }

    fn read_stats(&self) -> (usize, f32, u64, usize, u64) {
        let (lock, _) = &*self.shared;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        (
            guard.queue.len(),
            guard.last_plan_ms,
            guard.last_expanded,
            guard.last_beam,
            guard.plans_computed,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_overlay(
        &mut self,
        st: &SmbState,
        camera_x: u16,
        buffer_frames: usize,
        last_plan_ms: f32,
        last_expanded: u64,
        last_beam: usize,
        plans_computed: u64,
    ) {
        self.overlay = CadenceOverlaySnapshot {
            status: self.status,
            camera_x,
            mario_x: st.absolute_x,
            mario_y: st.field_y() as i16,
            world: st.world,
            level: st.level,
            step_in_plan: self.last_step_in_plan,
            visual: self.active_visual.clone(),
            buffer_frames,
            target_buffer_frames: self.config.target_buffer_frames,
            last_plan_ms,
            last_expanded,
            last_beam,
            prediction_error_px: self.last_prediction_error_px,
            max_prediction_error_px: self.max_prediction_error_px,
            underruns: self.underruns,
            resyncs: self.resyncs,
            plans_computed,
            active_buttons: self.last_buttons,
        };
    }
}

impl Drop for CadenceDriver {
    fn drop(&mut self) {
        self.cancel.shutdown.store(true, Ordering::Relaxed);
        {
            let (lock, cvar) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.shutdown = true;
            state.pending_sync = None;
            state.queue.clear();
            cvar.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct PlannerRuntime {
    machine: NesMachine,
    map: LiveMap,
    gate: TransitionGate,
    journey: Journey,
    tape: Vec<ControllerButtons>,
    played: usize,
    prev_run_mode: Option<u8>,
    shadow: Option<Sketch<RingGround>>,
    visual: Option<Arc<CadencePlanVisual>>,
    plan_id: u64,
    entry_fall: bool,
    map_observed: bool,
    title_idle_frames: u32,
    previous_projectiles: Option<smb_model::projectile::Field>,
    previous_cannons: Option<smb_model::cannon::State>,
    previous_flames: u8,
    previous_bowser: u8,
    stuck_fallback_frames: usize,
}

impl PlannerRuntime {
    fn new(cartridge: CartridgeImage) -> Self {
        let machine = NesMachine::power_on(
            cartridge,
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut map = LiveMap::new("live cadence");
        map.set_clauses(CANONICAL_CLAUSES);
        Self {
            machine,
            map,
            gate: TransitionGate::default(),
            journey: Journey {
                forward_first: true,
                ..Journey::default()
            },
            tape: Vec::new(),
            played: 0,
            prev_run_mode: None,
            shadow: None,
            visual: None,
            plan_id: 0,
            entry_fall: false,
            map_observed: false,
            title_idle_frames: 0,
            previous_projectiles: None,
            previous_cannons: None,
            previous_flames: 0,
            previous_bowser: 0,
            stuck_fallback_frames: 0,
        }
    }

    fn reset_area_state(&mut self, label: &str) {
        self.map = LiveMap::new(label);
        self.map.set_clauses(CANONICAL_CLAUSES);
        self.tape.clear();
        self.played = 0;
        self.shadow = None;
        self.visual = None;
        self.map_observed = false;
        self.previous_projectiles = None;
        self.previous_cannons = None;
        self.previous_flames = 0;
        self.previous_bowser = 0;
        self.stuck_fallback_frames = 0;
    }

    fn restore_from(
        &mut self,
        rollback: &RollbackSlot,
        prime_neutral_frames: u32,
    ) -> Result<(), String> {
        self.machine
            .restore_rollback(rollback)
            .map_err(|error| format!("Cadence lookahead restore failed: {error}"))?;
        self.gate = TransitionGate::default();
        self.journey = Journey {
            forward_first: true,
            ..Journey::default()
        };
        self.prev_run_mode = None;
        self.entry_fall = false;
        self.title_idle_frames = 0;
        self.reset_area_state("live cadence");
        let _ = self.map.observe(&self.machine);
        self.map_observed = true;

        for _ in 0..prime_neutral_frames {
            self.machine
                .run_frame_headless(FrameInput::new(0, [ControllerButtons::NONE; 2]))
                .map_err(|error| format!("Cadence lookahead prime step failed: {error}"))?;
            self.prev_run_mode = Some(self.machine.bus().peek(objects::RUN_MODE));
            let _ = self.map.observe(&self.machine);
        }
        Ok(())
    }
}

fn select_search_budget(
    config: &CadenceConfig,
    buffer_len: usize,
    overload_level: u32,
) -> (usize, u64) {
    let (base_beam, base_horizon) = match overload_level {
        0 => (config.beam, config.horizon),
        1 => (config.beam.min(96), config.horizon.min(150)),
        2 => (config.beam.min(48), config.horizon.min(120)),
        _ => (config.beam.min(24), config.horizon.min(90)),
    };
    if buffer_len < 20 {
        (base_beam.min(config.low_buffer_beam), base_horizon)
    } else if buffer_len < 45 {
        (
            base_beam.min((config.beam / 2).max(config.low_buffer_beam)),
            base_horizon,
        )
    } else {
        (base_beam, base_horizon)
    }
}

fn planner_thread(
    cartridge: CartridgeImage,
    config: CadenceConfig,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    cancel: Arc<CancelSignals>,
) {
    let mut rt = PlannerRuntime::new(cartridge);
    let mut active_epoch: Option<u64> = None;
    let (lock, cvar) = &*shared;

    loop {
        // 1. Wait for sync or buffer room.
        let (epoch, buffer_len, overload_level) = {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if guard.shutdown || guard.worker_error.is_some() {
                    return;
                }
                if let Some(req) = guard.pending_sync.take() {
                    let req_epoch = req.epoch;
                    guard.planner_busy = true;
                    drop(guard);

                    let restore_res = rt.restore_from(&req.rollback, req.prime_neutral_frames);

                    guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    guard.planner_busy = false;
                    match restore_res {
                        Ok(()) => {
                            active_epoch = Some(req_epoch);
                        }
                        Err(error) => {
                            guard.worker_error = Some(error);
                            cvar.notify_all();
                            return;
                        }
                    }
                    cvar.notify_all();
                    continue;
                }
                let need_work = !guard.paused_by_human
                    && !guard.stale_overrun
                    && active_epoch == Some(guard.epoch)
                    && guard.queue.len() < config.target_buffer_frames;
                if need_work {
                    guard.planner_busy = true;
                    break (guard.epoch, guard.queue.len(), guard.overload_level);
                }
                guard.planner_busy = false;
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        };

        // 2. Compute and step one lookahead frame (cooperatively cancelable at beam depths).
        let step_result =
            step_lookahead_frame(&mut rt, &config, buffer_len, overload_level, epoch, &cancel);

        // 3. Publish frame if epoch is still current.
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.planner_busy = false;
        if guard.shutdown {
            return;
        }
        match step_result {
            Err(error) => {
                guard.worker_error = Some(error);
                cvar.notify_all();
                return;
            }
            Ok(None) => {
                // Search was cooperatively canceled by shutdown or a newer epoch.
                cvar.notify_all();
            }
            Ok(Some((planned, plan_metrics))) => {
                if guard.epoch == epoch && !guard.paused_by_human && guard.pending_sync.is_none() {
                    if let Some((plan_ms, expanded, beam)) = plan_metrics {
                        guard.last_plan_ms = plan_ms;
                        guard.last_expanded = expanded;
                        guard.last_beam = beam;
                        let measured_frames = ((plan_ms / 16.67).ceil() as u32).saturating_add(4);
                        guard.observed_plan_frames = measured_frames.clamp(8, 90);
                    }
                    let consumer_missed_frame = guard
                        .visible_consumed_frame_id
                        .is_some_and(|consumed| planned.expected_frame_id <= consumed);
                    if consumer_missed_frame
                        && (planned.in_control
                            || plan_metrics.is_some()
                            || planned.buttons != ControllerButtons::NONE)
                    {
                        // Visible emulator already stepped past this frame with neutral input,
                        // so continuing this lookahead trajectory would diverge. Park this epoch
                        // immediately so the consumer escalates budget/prime on the next tick.
                        guard.stale_overrun = true;
                        guard.queue.clear();
                        active_epoch = None;
                        cvar.notify_all();
                        continue;
                    }
                    if plan_metrics.is_some() {
                        guard.plans_computed = guard.plans_computed.saturating_add(1);
                        if guard.queue.len() >= 45 && guard.overload_level > 0 {
                            guard.healthy_plans_streak =
                                guard.healthy_plans_streak.saturating_add(1);
                            if guard.healthy_plans_streak >= 2 {
                                guard.overload_level = guard.overload_level.saturating_sub(1);
                                guard.healthy_plans_streak = 0;
                            }
                        } else {
                            guard.healthy_plans_streak = 0;
                        }
                    }
                    if !consumer_missed_frame {
                        guard.queue.push_back(planned);
                    }
                    cvar.notify_all();
                }
            }
        }
    }
}

type LookaheadStep = (PlannedFrame, Option<(f32, u64, usize)>);

fn step_lookahead_frame(
    rt: &mut PlannerRuntime,
    config: &CadenceConfig,
    buffer_len: usize,
    overload_level: u32,
    epoch: u64,
    cancel: &CancelSignals,
) -> Result<Option<LookaheadStep>, String> {
    let frame_id = rt.machine.ppu().frame_id();
    let st = read_state(&rt.machine);
    let mut plan_metrics: Option<(f32, u64, usize)> = None;

    // Title screen / Game Over / Demo attract mode.
    if !st.is_playing() {
        rt.reset_area_state("live cadence title");
        rt.gate = TransitionGate::default();
        rt.journey = Journey {
            forward_first: true,
            ..Journey::default()
        };
        rt.entry_fall = false;
        rt.title_idle_frames = rt.title_idle_frames.saturating_add(1);
        let buttons = if config.auto_start_title
            && rt.machine.bus().peek(0x0770) == 0
            && rt.title_idle_frames >= 36
            && rt.title_idle_frames % 30 == 0
        {
            ControllerButtons::START
        } else {
            ControllerButtons::NONE
        };
        rt.machine
            .run_frame_headless(FrameInput::new(0, [buttons, ControllerButtons::NONE]))
            .map_err(|error| format!("Cadence lookahead step failed: {error}"))?;
        rt.prev_run_mode = Some(rt.machine.bus().peek(objects::RUN_MODE));
        return Ok(Some((
            PlannedFrame {
                buttons,
                expected_frame_id: frame_id,
                expected_x: st.absolute_x,
                expected_world_level: (st.world, st.level),
                in_control: false,
                step_in_plan: 0,
                predicted_pos: None,
                visual: None,
            },
            None,
        )));
    }

    rt.title_idle_frames = 0;

    // Observe transition gate (handles pipes, power-up freeze, flagpole, castle victory, death).
    let paused_ram = rt.machine.bus().peek(0x0776) & 1 != 0;
    let area = transitions::area_key(&|a| rt.machine.bus().peek(a));
    match rt.gate.observe(&st, paused_ram, area) {
        TransitionDecision::Wait | TransitionDecision::Stop | TransitionDecision::TimedOut => {
            if st.is_dying() || st.is_on_flagpole() || matches!(st.player_state, 0 | 4 | 5 | 6 | 11)
            {
                rt.reset_area_state("live cadence transition");
                rt.entry_fall = false;
            } else {
                rt.tape.clear();
                rt.played = 0;
                rt.shadow = None;
                rt.visual = None;
            }
            rt.prev_run_mode = Some(rt.machine.bus().peek(objects::RUN_MODE));
            rt.machine
                .run_frame_headless(FrameInput::new(
                    0,
                    [ControllerButtons::NONE, ControllerButtons::NONE],
                ))
                .map_err(|error| format!("Cadence transition step failed: {error}"))?;
            return Ok(Some((
                PlannedFrame {
                    buttons: ControllerButtons::NONE,
                    expected_frame_id: frame_id,
                    expected_x: st.absolute_x,
                    expected_world_level: (st.world, st.level),
                    in_control: false,
                    step_in_plan: 0,
                    predicted_pos: None,
                    visual: None,
                },
                None,
            )));
        }
        TransitionDecision::Resume { new_area } => {
            let pipe_travel = rt.journey.pending.is_some();
            if new_area || pipe_travel {
                let destination = transitions::Room {
                    area,
                    entry_page: (st.absolute_x >> 8) as u8,
                };
                let _ = rt.journey.arrived(destination);
                rt.entry_fall = !st.is_grounded();
                rt.reset_area_state("live cadence area");
            }
            let _ = rt.map.observe(&rt.machine);
            rt.map_observed = true;
            if new_area || pipe_travel {
                rt.journey.seed_sources(
                    &smb_model::layout::State::read(&|a| rt.machine.bus().peek(a)),
                    &|a| rt.machine.bus().peek(a),
                    &rt.map.snapshot(),
                    rt.map.last_camera,
                    rt.map.front_px() as u16,
                );
            }
            rt.tape.clear();
            rt.played = 0;
            rt.shadow = None;
            rt.visual = None;
            let snap = Snapshot::observe_on(&rt.machine);
            rt.previous_projectiles = Some(snap.world.projectiles);
            rt.previous_cannons = Some(snap.world.cannons);
            rt.previous_flames = flame_slots(&rt.machine);
            rt.previous_bowser = bowser_slots(&rt.machine);
        }
        TransitionDecision::Active => {}
    }

    if !rt.map_observed {
        let _ = rt.map.observe(&rt.machine);
        rt.map_observed = true;
    }

    if rt.journey.room.is_none() {
        rt.journey.room = Some(transitions::Room {
            area,
            entry_page: (st.absolute_x >> 8) as u8,
        });
        rt.journey.seed_sources(
            &smb_model::layout::State::read(&|a| rt.machine.bus().peek(a)),
            &|a| rt.machine.bus().peek(a),
            &rt.map.snapshot(),
            rt.map.last_camera,
            rt.map.front_px() as u16,
        );
    }
    rt.journey.observe_sources(
        &smb_model::layout::State::read(&|a| rt.machine.bus().peek(a)),
        &|a| rt.machine.bus().peek(a),
    );

    if st.is_grounded() {
        rt.entry_fall = false;
    }

    // Hazard-arrival replan triggers (Hammer Bros, cannons, Bowser flames, Bowser).
    let snap_now = Snapshot::observe_on(&rt.machine);
    let new_projectiles = if let Some(prev) = rt.previous_projectiles.as_mut() {
        let arrived = snap_now.world.projectiles.new_hammers_since(prev);
        *prev = snap_now.world.projectiles;
        arrived != 0
    } else {
        rt.previous_projectiles = Some(snap_now.world.projectiles);
        false
    };
    let new_cannons = if let Some(prev) = rt.previous_cannons.as_mut() {
        let changed = snap_now.world.cannons.changed_records(prev);
        *prev = snap_now.world.cannons;
        changed != 0
    } else {
        rt.previous_cannons = Some(snap_now.world.cannons);
        false
    };
    let now_flames = flame_slots(&rt.machine);
    let new_flames = (now_flames & !rt.previous_flames) != 0;
    rt.previous_flames = now_flames;
    let now_bowser = bowser_slots(&rt.machine);
    let new_bowser = (now_bowser & !rt.previous_bowser) != 0;
    rt.previous_bowser = now_bowser;

    let hazard_changed = new_projectiles || new_cannons || new_flames || new_bowser;
    let want_plan = hazard_changed
        || rt.tape.is_empty()
        || rt.played >= rt.tape.len()
        || (config.cadence_frames > 0 && rt.played >= config.cadence_frames);

    if want_plan {
        let prev_jump = rt
            .played
            .checked_sub(1)
            .and_then(|i| rt.tape.get(i))
            .is_some_and(|b| b.contains(ControllerButtons::A));
        let mut seed = build_seed(&rt.machine, &rt.map, rt.prev_run_mode, prev_jump);
        rt.map.reset_on_rewind = seed.maze.is_some();

        let front_px = rt.map.front_px();
        let goal_x = u16::try_from(front_px).unwrap_or(u16::MAX);
        let (beam_used, horizon_used) = select_search_budget(config, buffer_len, overload_level);

        let mut spec = plan::Spec {
            horizon: horizon_used,
            goal_x,
            beam: beam_used,
            fall_limit_pixels: 96,
            rise_limit_pixels: 128,
            fall_law: if rt.entry_fall {
                FallLaw::Map
            } else {
                FallLaw::Seed
            },
            press_down: false,
            press_neutral_jump: false,
            input_key: InputKey::Paired,
            seed_jump_cost: true,
            free_swim_strokes: true,
            spring_key: true,
            spring_envelope: true,
            ..plan::Spec::new(goal_x)
        };

        // Maze castle checkpoints (e.g. 4-4, 7-4, 8-4).
        if let Some(y) = seed.next_maze_height()
            && let Some(x) = crate::navigation::standing_goal(&seed, goal_x, i16::from(y))
        {
            spec.goal_x = x;
            spec.goal_y = Some(i16::from(y));
            spec.press_west = true;
            spec.fall_limit_pixels = spec.fall_limit_pixels.max(i16::from(y) - seed.y);
        }

        // Maze/pipe room transitions.
        rt.journey.active |= seed
            .next_maze_height()
            .is_some_and(|y| i16::from(y) >= smb_model::frame::BELOW_THE_FIELD_ROW * 8);
        spec.allow_rewind = rt.journey.active;
        if rt.journey.active
            && let Some(pipe) = rt
                .journey
                .target(&seed.ground, rt.map.last_camera, goal_x, seed.x)
        {
            spec.goal_x = pipe.x;
            spec.goal_y = Some(pipe.y);
            spec.goal_pipe = true;
            spec.press_down = true;
            spec.press_west = true;
            spec.fall_limit_pixels = spec.fall_limit_pixels.max(pipe.y - seed.y);
        }

        // Underwater exit side-pipes (2-2, 7-2).
        if seed.swimming.is_some_and(|s| s.underwater)
            && let Some(mouth) = transitions::side_pipe_goal(&seed, rt.map.last_camera, goal_x)
        {
            spec.goal_x = mouth.x;
            spec.goal_y = Some(mouth.y);
            spec.goal_pipe = false;
            spec.press_west = true;
            spec.fall_limit_pixels = spec.fall_limit_pixels.max(mouth.y - seed.y);
        }

        // Springboard walls (2-1, 3-1, 8-2) need west-stepping recovery if Mario
        // overshoots into the pocket between the spring and wall. Springboards,
        // underwater stages (2-2), and maze/pipe castles (4-4, 7-4, 8-4) also
        // benefit from the full 384-wide beam when the host is not overloaded.
        let has_spring = seed.bodies.iter().any(|b| b.kind == Some(0x32));
        let is_underwater = seed.swimming.is_some_and(|s| s.underwater);
        let is_maze_castle = rt.journey.active || seed.maze.is_some();
        if has_spring {
            spec.press_west = true;
        }
        if (has_spring || is_underwater || is_maze_castle) && overload_level == 0 {
            spec.horizon = spec.horizon.max(config.horizon);
            spec.beam = spec.beam.max(384);
        }

        // Ensure `down_input` is active whenever Down search words are enabled.
        if spec.press_down {
            seed.down_input = true;
        }

        let start_clock = Instant::now();
        #[cfg(test)]
        if config.test_plan_delay_ms > 0 {
            // Sleep in small increments so cooperative cancellation stays responsive in tests.
            let target_delay = Duration::from_millis(config.test_plan_delay_ms);
            while start_clock.elapsed() < target_delay {
                if cancel.is_canceled(epoch) {
                    return Ok(None);
                }
                thread::sleep(Duration::from_millis(4));
            }
        }
        let mut visuals = SearchVisuals {
            max_alternatives: config.max_alternatives,
            max_harm_points: config.max_harm_points,
            ..SearchVisuals::default()
        };
        let route_opt = if config.capture_visuals {
            plan::search_with_visuals_cancelable(&seed, &spec, &mut visuals, || {
                cancel.is_canceled(epoch)
            })
        } else {
            plan::search_cancelable(&seed, &spec, || cancel.is_canceled(epoch))
        };
        let Some(mut route) = route_opt else {
            return Ok(None);
        };
        // If an ordinary forward-only search completely retires against a wall or
        // overhang, retry once allowing west steps so Mario can back up and climb.
        if !route.found && route.tape.is_empty() && !spec.press_west {
            spec.press_west = true;
            let mut retry_visuals = SearchVisuals {
                max_alternatives: config.max_alternatives,
                max_harm_points: config.max_harm_points,
                ..SearchVisuals::default()
            };
            let retry_opt = if config.capture_visuals {
                plan::search_with_visuals_cancelable(&seed, &spec, &mut retry_visuals, || {
                    cancel.is_canceled(epoch)
                })
            } else {
                plan::search_cancelable(&seed, &spec, || cancel.is_canceled(epoch))
            };
            let Some(retry_route) = retry_opt else {
                return Ok(None);
            };
            if retry_route.found || !retry_route.tape.is_empty() {
                route = retry_route;
                visuals = retry_visuals;
            }
        }
        let effective_beam = spec.beam;
        let plan_ms = start_clock.elapsed().as_secs_f32() * 1000.0;
        plan_metrics = Some((plan_ms, route.expanded, effective_beam));

        rt.plan_id = rt.plan_id.saturating_add(1);
        if config.capture_visuals {
            let planned_trail = rollout_trail(&seed, &route.tape, 1);
            let alternative_trails = visuals
                .alternative_tapes
                .iter()
                .map(|alt| rollout_trail(&seed, alt, 2))
                .filter(|trail| trail.len() >= 2)
                .collect();
            rt.visual = Some(Arc::new(CadencePlanVisual {
                plan_id: rt.plan_id,
                planned_trail,
                alternative_trails,
                harm_points: visuals.harm_points,
                goal_x: spec.goal_x,
                front_px,
                plan_ms,
                expanded: route.expanded,
                beam_used: effective_beam,
                route_found: route.found,
            }));
        } else {
            rt.visual = None;
        }

        rt.shadow = Some(seed);
        if route.tape.is_empty() {
            // Avoid freezing indefinitely if search retires against an unmodelled wall/hazard.
            rt.stuck_fallback_frames = rt.stuck_fallback_frames.saturating_add(1);
            let jump_now = rt.stuck_fallback_frames % 2 == 1;
            rt.tape = (0..12)
                .map(|i| {
                    if jump_now && i < 8 {
                        ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A
                    } else {
                        ControllerButtons::RIGHT | ControllerButtons::B
                    }
                })
                .collect();
        } else {
            rt.stuck_fallback_frames = 0;
            rt.tape = route.tape;
        }
        rt.played = 0;
    }

    let step_in_plan = rt.played;
    let buttons = rt
        .tape
        .get(rt.played)
        .copied()
        .unwrap_or(ControllerButtons::NONE);

    // Step lookahead machine and track predicted position from shadow sketch.
    rt.machine
        .run_frame_headless(FrameInput::new(0, [buttons, ControllerButtons::NONE]))
        .map_err(|error| format!("Cadence lookahead gameplay step failed: {error}"))?;
    rt.prev_run_mode = Some(rt.machine.bus().peek(objects::RUN_MODE));

    // Track pipe journey rewinds and vertical pipe entries.
    if rt.journey.active && rt.journey.pending.is_none() {
        let after = read_state(&rt.machine);
        if after.is_in_control() && st.absolute_x > after.absolute_x.saturating_add(256) {
            let shift = (((u32::from(st.absolute_x - after.absolute_x) + 128) / 256) * 256) as u16;
            rt.journey.rewind(shift);
        }
        if after.player_state == 3 {
            let pipe = transitions::Pipe {
                x: (after.absolute_x / 16) * 16 + 8,
                y: after.field_y() as i16,
            };
            if let Some(source) = rt.journey.sources.get(&pipe).copied() {
                rt.journey.pending = rt.journey.room.map(|room| (room, source));
            }
        }
    }

    let predicted_pos = if let Some(sk) = rt.shadow.as_mut() {
        let pos = (sk.x, sk.y);
        sk.area_type = Some(rt.machine.bus().peek(AREA_TYPE));
        sk.under_water = Some(rt.machine.bus().peek(UNDER_WATER));
        let _ = sk.step(press_of(buttons));
        Some(pos)
    } else {
        None
    };

    let _ = rt.map.observe(&rt.machine);
    rt.played += 1;

    Ok(Some((
        PlannedFrame {
            buttons,
            expected_frame_id: frame_id,
            expected_x: st.absolute_x,
            expected_world_level: (st.world, st.level),
            in_control: true,
            step_in_plan,
            predicted_pos,
            visual: rt.visual.clone(),
        },
        plan_metrics,
    )))
}

fn build_seed(
    machine: &NesMachine,
    map: &LiveMap,
    run_mode_behind: Option<u8>,
    prev_jump: bool,
) -> Sketch<RingGround> {
    let state = read_state(machine);
    let bus = machine.bus();
    let peek = |addr: u16| bus.peek(addr);

    let ground = map.snapshot();
    let mut sk = Sketch::new(ground);
    sk.x = state.absolute_x;
    sk.y = state
        .field_y()
        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    sk.prev_y = sk.y;
    sk.take_off_y = i16::from(peek(TAKE_OFF_Y));
    sk.h_speed = state.h_speed;
    sk.v_speed = state.v_speed;
    sk.prev_v_speed = state.v_speed;
    sk.grounded = state.is_grounded();
    sk.in_control = state.is_in_control();
    sk.sub_x = state.sub_x;
    sk.sub_v = state.speed_frac;

    // Seed airborne flight, float state, and jump latch accurately.
    sk.v_force = (i16::from(state.v_speed) << 8) | i16::from(peek(V_FORCE_LO));
    sk.v_residue = peek(V_RESIDUE);
    sk.hold_gravity = peek(HOLD_GRAVITY);
    sk.release_gravity = peek(RELEASE_GRAVITY);
    sk.float_state = state.float_state;
    sk.last_jump = peek(0x000D) & 0x80 != 0;
    let _ = prev_jump;

    // Seed ROM-accurate sideways physics and wall-block latch.
    sk.side_law = SideLaw::RomRow;
    sk.sideways.magnitude = Some(peek(0x0700));
    sk.sideways.running_speed = peek(0x0703) != 0;
    sk.sideways.grace = peek(RUN_GRACE);
    sk.sideways.facing = match peek(MOTION_DIRECTION) {
        0x01 => 1,
        0x02 => -1,
        _ => 0,
    };
    sk.sideways.input_direction = match peek(0x0033) {
        0x01 => 1,
        0x02 => -1,
        _ => 0,
    };
    sk.blocked = match peek(ALLOWED) & 3 {
        1 => Some(Side::Left),
        2 => Some(Side::Right),
        _ => None,
    };

    // Moving lifts and full enemy/object channel.
    let seen = Snapshot::observe_on(machine);
    sk.player_box_row = seen.body.box_row;
    let body_y_page = 1u8; // Field Y origin (matches --seed-field-y).
    sk.floors = lift_floors(&seen.world.slots, seen.world.frame_counter, body_y_page);
    sk.frame_counter = Some(seen.world.frame_counter.wrapping_add(1));
    let _ = objects::seed(
        &peek,
        &seen,
        body_y_page,
        BodyRuler::Fold,
        run_mode_behind,
        &mut sk,
    );

    // Enable full SMB1 physics/enemy law suite validated on the 28-clear board.
    sk.seed_projectiles(&seen);
    sk.seed_paint_clock(&seen);
    sk.seed_cannons(&seen, BodyRuler::Fold);
    if let Some(cannons) = sk.cannons.as_mut() {
        cannons.fold_page = 1;
    }
    sk.seed_head_contact(&seen);
    if let Some(head) = sk.head_contact.as_mut() {
        head.feet_coins = true;
    }

    sk.object_turn = true;
    sk.car_ridden = true;
    sk.land_snap = true;
    sk.body_y_law = true;
    sk.hopper_motion = true;
    sk.buzzy_motion = true;
    sk.red_koopa_motion = true;
    sk.spiny_motion = true;
    sk.flying_fish_motion = true;
    sk.swimming_fish_motion = true;
    sk.flying_koopa_motion = true;
    sk.frenzy_bullets = true;
    sk.enable_small_platforms();
    sk.platform_undersides = true;
    sk.enable_platform_contact();
    sk.side_pipes = true;
    sk.maze = Some(smb_model::maze::State::read(&peek));
    if sk.next_maze_height().is_none() {
        sk.maze = None;
    }
    sk.seed_bowser_flames(&peek);
    sk.seed_bowser(&peek);
    sk.seed_bloopers(&peek);
    sk.seed_firebars(&peek);
    sk.down_input = true;
    sk.vertical_pipes = true;
    sk.seed_lakitu(&peek);
    sk.stomp_chain_timer = peek(0x0791);
    sk.seed_enemy_pairs(&peek);
    sk.lava_bubbles = true;
    sk.piranhas = true;
    sk.seed_springboards(&seen);
    sk.water_cap = true;
    sk.area_type = Some(peek(AREA_TYPE));
    sk.water_air_row = true;
    sk.under_water = Some(peek(UNDER_WATER));
    sk.seed_swimming(&peek);
    sk.seed_currents(&peek);
    let _ = peek(Y_PAGE); // kept explicit; field-Y mode pins body_y_page = 1.
    sk
}

fn rollout_trail(
    seed: &Sketch<RingGround>,
    tape: &[ControllerButtons],
    stride: usize,
) -> Vec<(u16, i16)> {
    let stride = stride.max(1);
    let mut sk = seed.clone();
    let mut out = Vec::with_capacity(tape.len() / stride + 2);
    out.push((sk.x, sk.y));
    for (idx, &buttons) in tape.iter().enumerate() {
        let _ = sk.step(press_of(buttons));
        if (idx + 1) % stride == 0 || idx + 1 == tape.len() {
            out.push((sk.x, sk.y));
        }
    }
    out
}

fn press_of(buttons: ControllerButtons) -> Press {
    Press {
        down: buttons.contains(ControllerButtons::DOWN),
        jump: buttons.contains(ControllerButtons::A),
        direction: if buttons.contains(ControllerButtons::RIGHT) {
            1
        } else if buttons.contains(ControllerButtons::LEFT) {
            -1
        } else {
            0
        },
        run: buttons.contains(ControllerButtons::B),
    }
}

fn read_camera_x(machine: &NesMachine) -> u16 {
    let bus = machine.bus();
    (u16::from(bus.peek(CAMERA_HIGH)) << 8) | u16::from(bus.peek(CAMERA_LOW))
}

fn flame_slots(machine: &NesMachine) -> u8 {
    (0..5u16).fold(0, |mask, slot| {
        let active = machine.bus().peek(0x000F + slot);
        if active != 0 && active & 0x80 == 0 && machine.bus().peek(0x0016 + slot) == 0x15 {
            mask | (1 << slot)
        } else {
            mask
        }
    })
}

fn bowser_slots(machine: &NesMachine) -> u8 {
    smb_model::bowser::State::read(&|a| machine.bus().peek(a)).map_or(0, |bowser| 1 << bowser.front)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Spec, search, search_with_visuals, search_with_visuals_cancelable};
    use crate::sketch::{Ground, Support};

    #[derive(Clone)]
    struct FlatPitGround;
    impl Ground for FlatPitGround {
        fn support(&self, column: i16, row: i16) -> Support {
            if row == 25 && !(16..=20).contains(&column) {
                Support::Solid
            } else {
                Support::Air
            }
        }
    }

    #[test]
    fn search_with_visuals_matches_search_identically_and_supports_cancellation() {
        let mut seed = Sketch::new(FlatPitGround);
        seed.x = 64;
        seed.y = 176;
        seed.grounded = true;
        seed.in_control = true;

        let spec = Spec::new(240);
        let baseline = search(&seed, &spec);
        let mut visuals = SearchVisuals::default();
        let with_vis = search_with_visuals(&seed, &spec, &mut visuals);

        assert_eq!(with_vis.found, baseline.found);
        assert_eq!(with_vis.tape, baseline.tape);
        assert_eq!(with_vis.expanded, baseline.expanded);
        assert_eq!(with_vis.dropped_dead, baseline.dropped_dead);
        assert_eq!(with_vis.dropped_room, baseline.dropped_room);
        assert!(with_vis.found, "should jump across the 5-col gap");
        assert!(
            !visuals.alternative_tapes.is_empty(),
            "should capture runner-up candidate tapes for trajectory overlay"
        );

        let mut cancel_vis = SearchVisuals::default();
        assert!(
            search_with_visuals_cancelable(&seed, &spec, &mut cancel_vis, || true).is_none(),
            "immediate cancellation must abort cleanly without returning a route"
        );
    }

    fn find_local_smb_rom() -> Option<Vec<u8>> {
        let candidates = [
            std::env::var("SPACEWARS_SMB_ROM").ok(),
            Some("/home/data2/workspace/space-wars2/data/roms/smb.nes".to_string()),
            Some("data/roms/smb.nes".to_string()),
        ];
        for path in candidates.into_iter().flatten() {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
        None
    }

    #[test]
    fn cadence_driver_clears_world_1_and_handles_human_takeover_resync() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut machine = NesMachine::power_on(
            cart.clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut driver = CadenceDriver::new(cart, CadenceConfig::default());

        let mut cleared_1_1 = false;
        let mut entered_1_2 = false;
        let mut cleared_1_2 = false;
        let mut entered_1_3 = false;
        let mut cleared_1_3 = false;
        let mut entered_1_4 = false;
        let mut reached_world_2 = false;
        let mut cleared_2_1 = false;
        let mut tested_takeover = false;
        let mut saw_visuals = false;
        let mut max_plan_ms = 0.0_f32;
        let mut max_x_1_1 = 0u16;
        let mut max_x_1_2 = 0u16;
        let mut max_x_1_3 = 0u16;
        let mut max_x_1_4 = 0u16;
        let mut max_x_2_1 = 0u16;

        for frame in 0..12000u64 {
            let st = read_state(&machine);
            if st.is_playing() {
                if st.world == 1 {
                    reached_world_2 = true;
                    if st.level == 0 {
                        max_x_2_1 = max_x_2_1.max(st.absolute_x);
                        if st.is_on_flagpole() {
                            cleared_2_1 = true;
                            break;
                        }
                    } else if st.level >= 1 {
                        cleared_2_1 = true;
                        break;
                    }
                } else if st.world >= 2 {
                    reached_world_2 = true;
                    cleared_2_1 = true;
                    break;
                }
                if st.world == 0 {
                    match st.level {
                        0 => {
                            max_x_1_1 = max_x_1_1.max(st.absolute_x);
                            if st.is_on_flagpole() {
                                cleared_1_1 = true;
                            }
                        }
                        2 => {
                            entered_1_2 = true;
                            max_x_1_2 = max_x_1_2.max(st.absolute_x);
                            if st.is_on_flagpole() {
                                cleared_1_2 = true;
                            }
                        }
                        3 => {
                            cleared_1_2 = true;
                            entered_1_3 = true;
                            max_x_1_3 = max_x_1_3.max(st.absolute_x);
                            if st.is_on_flagpole() {
                                cleared_1_3 = true;
                            }
                        }
                        4 => {
                            cleared_1_3 = true;
                            entered_1_4 = true;
                            max_x_1_4 = max_x_1_4.max(st.absolute_x);
                        }
                        _ => {}
                    }
                }
            }

            // Simulate a mid-level human takeover for 15 frames during 1-1, then resume Cadence.
            if !tested_takeover
                && st.is_in_control()
                && st.world == 0
                && st.level == 0
                && st.absolute_x >= 400
            {
                tested_takeover = true;
                driver.yield_to_human();
                assert!(!driver.is_active());
                assert_eq!(
                    driver.overlay_snapshot().status,
                    CadenceStatus::HumanTakeover
                );
                for _ in 0..15 {
                    let _ = machine.run_frame_headless(FrameInput::new(
                        0,
                        [ControllerButtons::RIGHT, ControllerButtons::NONE],
                    ));
                }
                driver.resume_from(&machine);
                assert!(driver.is_active());
                continue;
            }

            let buttons = driver.next_buttons_blocking(&machine, Duration::from_secs(5));
            let ov = driver.overlay_snapshot();
            max_plan_ms = max_plan_ms.max(ov.last_plan_ms);
            if let Some(vis) = &ov.visual
                && vis.planned_trail.len() >= 10
            {
                saw_visuals = true;
            }
            machine
                .run_frame_headless(FrameInput::new(0, [buttons, ControllerButtons::NONE]))
                .expect("step visible SMB1 frame");

            if frame > 2600 && !cleared_1_1 {
                break;
            }
        }

        let ov = driver.overlay_snapshot();
        eprintln!(
            "cadence real-ROM World 1 + 2-1 test: 1-1={cleared_1_1} ({max_x_1_1}), \
             1-2={cleared_1_2} ({max_x_1_2}), 1-3={cleared_1_3} ({max_x_1_3}), \
             1-4->W2={reached_world_2} ({max_x_1_4}), 2-1={cleared_2_1} ({max_x_2_1}), \
             plans={} max_plan_ms={max_plan_ms:.1} underruns={} resyncs={} max_err={}px",
            ov.plans_computed, ov.underruns, ov.resyncs, ov.max_prediction_error_px
        );
        assert!(tested_takeover, "should exercise mid-level human takeover");
        assert!(saw_visuals, "should emit live planned trajectory visuals");
        assert!(
            cleared_1_1,
            "CadenceDriver should clear World 1-1 (max_x={max_x_1_1})"
        );
        assert!(
            entered_1_2 && cleared_1_2,
            "CadenceDriver should continue seamlessly into 1-2 and clear it (max_x_1_2={max_x_1_2})"
        );
        assert!(
            entered_1_3 && cleared_1_3,
            "CadenceDriver should clear World 1-3 treetops (max_x_1_3={max_x_1_3})"
        );
        assert!(
            entered_1_4 && reached_world_2,
            "CadenceDriver should clear World 1-4 castle into World 2 (max_x_1_4={max_x_1_4})"
        );
        assert!(
            cleared_2_1,
            "CadenceDriver should clear World 2-1 springboard wall (max_x_2_1={max_x_2_1})"
        );
        assert_eq!(ov.underruns, 0, "blocking test should have zero underruns");
        assert!(driver.take_error().is_none());
    }

    #[test]
    fn cadence_driver_recovers_after_backward_rollback_and_drops_promptly() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut machine = NesMachine::power_on(
            cart.clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut driver = CadenceDriver::new(cart, CadenceConfig::default());

        let mut early_slot = None;
        for _ in 0..380 {
            let st = read_state(&machine);
            if early_slot.is_none() && st.is_in_control() && st.absolute_x >= 80 {
                early_slot = Some(machine.rollback_slot());
            }
            let btn = driver.next_buttons_blocking(&machine, Duration::from_secs(5));
            machine
                .run_frame_headless(FrameInput::new(0, [btn, ControllerButtons::NONE]))
                .unwrap();
        }
        let slot = early_slot.expect("captured early rollback slot");
        // Wait briefly for the background planner to populate the future lookahead queue
        // so the test exercises a backward rewind against a populated future buffer.
        let wait_start = Instant::now();
        while driver.read_stats().0 < 30 && wait_start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            driver.read_stats().0 >= 30,
            "queue should be populated before rollback"
        );

        // Rewind the visible machine backward while a full future queue is buffered.
        machine.restore_rollback(&slot).unwrap();
        let before_resyncs = driver.overlay_snapshot().resyncs;
        let mut non_neutral_after_rewind = 0usize;
        for _ in 0..90 {
            let btn = driver.next_buttons_blocking(&machine, Duration::from_secs(5));
            if btn != ControllerButtons::NONE {
                non_neutral_after_rewind += 1;
            }
            machine
                .run_frame_headless(FrameInput::new(0, [btn, ControllerButtons::NONE]))
                .unwrap();
        }
        assert!(
            driver.overlay_snapshot().resyncs > before_resyncs,
            "backward frame discontinuity must trigger a resync"
        );
        assert!(
            non_neutral_after_rewind >= 40,
            "driver must resume active play promptly after rollback (got {non_neutral_after_rewind} active frames)"
        );

        // Cooperative cancellation must let Drop return quickly without waiting for a full search.
        let drop_start = Instant::now();
        drop(driver);
        assert!(
            drop_start.elapsed() < Duration::from_millis(150),
            "Drop should cancel active search promptly (took {:?})",
            drop_start.elapsed()
        );
    }

    #[test]
    fn cadence_driver_converges_under_artificially_delayed_planner() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut machine = NesMachine::power_on(
            cart.clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        // Boot straight to 1-1 active gameplay before handing off to the delayed driver.
        for frame in 0..240u64 {
            let st = read_state(&machine);
            if st.is_in_control() {
                break;
            }
            let btn = if !st.is_playing() && frame >= 36 && frame % 30 == 0 {
                ControllerButtons::START
            } else {
                ControllerButtons::NONE
            };
            machine
                .run_frame_headless(FrameInput::new(0, [btn, ControllerButtons::NONE]))
                .unwrap();
        }
        assert!(read_state(&machine).is_in_control());

        // Inject a 220 ms delay per plan (> initial 8-frame / 133 ms prime window)
        // while advancing continuously at real 60 Hz non-blocking cadence!
        let mut driver = CadenceDriver::new(
            cart,
            CadenceConfig {
                test_plan_delay_ms: 220,
                ..CadenceConfig::default()
            },
        );
        let start_x = read_state(&machine).absolute_x;
        let mut non_neutral = 0usize;
        for _ in 0..240 {
            let btn = driver.next_buttons(&machine);
            if btn != ControllerButtons::NONE {
                non_neutral += 1;
            }
            machine
                .run_frame_headless(FrameInput::new(0, [btn, ControllerButtons::NONE]))
                .unwrap();
            thread::sleep(Duration::from_millis(16));
        }
        let end_x = read_state(&machine).absolute_x;
        let ov = driver.overlay_snapshot();
        assert!(
            ov.plans_computed >= 1 && non_neutral >= 30 && end_x > start_x + 80,
            "delayed planner must adapt prime/budget and converge instead of livelocking \
             (plans={}, non_neutral={non_neutral}, x={start_x}->{end_x})",
            ov.plans_computed
        );
    }

    #[test]
    fn search_with_visuals_matches_search_identically_on_real_smb_seeds() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut machine = NesMachine::power_on(
            cart,
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut map = LiveMap::new("parity probe");
        map.set_clauses(CANONICAL_CLAUSES);
        let mut prev_run_mode = None;
        let mut checked = 0usize;

        for frame in 0..900u64 {
            let st = read_state(&machine);
            let _ = map.observe(&machine);
            let buttons = if !st.is_playing() {
                if frame >= 36 && frame % 30 == 0 {
                    ControllerButtons::START
                } else {
                    ControllerButtons::NONE
                }
            } else if st.is_in_control() {
                if checked < 12 && frame % 50 == 0 {
                    let seed = build_seed(&machine, &map, prev_run_mode, false);
                    let goal_x = u16::try_from(map.front_px()).unwrap_or(u16::MAX);
                    let spec = Spec {
                        horizon: 120,
                        goal_x,
                        beam: 96,
                        fall_limit_pixels: 96,
                        rise_limit_pixels: 128,
                        input_key: InputKey::Paired,
                        seed_jump_cost: true,
                        ..Spec::new(goal_x)
                    };
                    let base = search(&seed, &spec);
                    let mut visuals = SearchVisuals::default();
                    let vis = search_with_visuals(&seed, &spec, &mut visuals);
                    assert_eq!(vis.found, base.found, "found drift at seed {checked}");
                    assert_eq!(vis.tape, base.tape, "tape drift at seed {checked}");
                    assert_eq!(
                        vis.expanded, base.expanded,
                        "expanded drift at seed {checked}"
                    );
                    assert_eq!(
                        vis.dropped_dead, base.dropped_dead,
                        "dropped_dead drift at seed {checked}"
                    );
                    assert_eq!(
                        vis.dropped_room, base.dropped_room,
                        "dropped_room drift at seed {checked}"
                    );
                    checked += 1;
                    if checked >= 12 {
                        break;
                    }
                }
                if frame % 45 < 10 {
                    ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A
                } else {
                    ControllerButtons::RIGHT | ControllerButtons::B
                }
            } else {
                ControllerButtons::NONE
            };
            machine
                .run_frame_headless(FrameInput::new(0, [buttons, ControllerButtons::NONE]))
                .unwrap();
            prev_run_mode = Some(machine.bus().peek(objects::RUN_MODE));
        }

        assert_eq!(
            checked, 12,
            "should verify SearchVisuals parity across 12 real SMB1 seeds"
        );
    }

    #[test]
    fn screen_edge_clamp_matches_real_nes_on_hold_left_and_reversal() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = CartridgeImage::parse(&rom).expect("parse SMB1 ROM");

        let boot_1_1 = || -> (NesMachine, LiveMap, Option<u8>) {
            let mut machine = NesMachine::power_on(
                cart.clone(),
                MachineConfig {
                    video: VideoOutput::Disabled,
                    audio: AudioOutput::Disabled,
                    ..MachineConfig::default()
                },
            );
            let mut map = LiveMap::new("clamp-test");
            map.set_clauses(CANONICAL_CLAUSES);
            let mut prev_run_mode = None;
            let mut ready = 0usize;
            for frame in 0..400u64 {
                let st = read_state(&machine);
                if st.is_in_control() && st.is_grounded() {
                    let _ = map.observe(&machine);
                    ready += 1;
                    if ready >= 8 {
                        break;
                    }
                } else {
                    ready = 0;
                }
                let btns = if !st.is_playing() && frame == 50 {
                    ControllerButtons::START
                } else {
                    ControllerButtons::NONE
                };
                machine
                    .run_frame_headless(FrameInput::new(0, [btns, ControllerButtons::NONE]))
                    .unwrap();
                prev_run_mode = Some(machine.bus().peek(objects::RUN_MODE));
            }
            assert!(read_state(&machine).is_in_control());
            (machine, map, prev_run_mode)
        };

        // Sequence A: Hold LEFT+B from 1-1 spawn (x=40) past the left screen edge.
        // Verifies x clamps at 0, h_speed zeroes when still steering west, AND sub_x ($0400)
        // survives clamping without being cleared.
        {
            let (mut machine, map, prev_run_mode) = boot_1_1();
            let mut sk = build_seed(&machine, &map, prev_run_mode, false);
            sk.screen_edge_clamp = true;
            let left_b = ControllerButtons::LEFT | ControllerButtons::B;
            let mut hit_zero = false;
            for f in 1..=60 {
                machine
                    .run_frame_headless(FrameInput::new(0, [left_b, ControllerButtons::NONE]))
                    .unwrap();
                let _ = sk.step(press_of(left_b));
                let st = read_state(&machine);
                let cam = read_camera_x(&machine);
                let sk_cam = sk.objects.as_ref().map_or(0, |o| o.camera_left);
                assert_eq!(sk.x, st.absolute_x, "seq A x mismatch at frame {f}");
                assert_eq!(sk.y, st.field_y() as i16, "seq A y mismatch at frame {f}");
                assert_eq!(sk.h_speed, st.h_speed, "seq A vx mismatch at frame {f}");
                assert_eq!(sk.sub_x, st.sub_x, "seq A sub_x mismatch at frame {f}");
                assert_eq!(sk_cam, cam, "seq A camera mismatch at frame {f}");
                if st.absolute_x == 0 {
                    hit_zero = true;
                }
            }
            assert!(hit_zero, "seq A must reach and clamp at x = 0");
        }

        // Sequence B: RIGHT+B x55 (scrolls camera east), LEFT+B x77 (approaches scrolled
        // left camera edge), then RIGHT+B x7 (reverses away from left edge while momentum
        // still pushes west into camera_left). Verifies h_speed stays negative on reversal
        // ($B025 CMP $B036,Y / BEQ $B02E) and sub_x survives intact.
        {
            let (mut machine, mut map, prev_run_mode) = boot_1_1();
            // Pre-observe terrain along the short 55-frame rightward excursion so the ring
            // map has all floor tiles for the unrefreshed Sketch run.
            let mut probe = machine.clone();
            let right_b = ControllerButtons::RIGHT | ControllerButtons::B;
            let left_b = ControllerButtons::LEFT | ControllerButtons::B;
            for _ in 0..60 {
                probe
                    .run_frame_headless(FrameInput::new(0, [right_b, ControllerButtons::NONE]))
                    .unwrap();
                let _ = map.observe(&probe);
            }
            let mut sk = build_seed(&machine, &map, prev_run_mode, false);
            sk.screen_edge_clamp = true;

            let mut saw_reversal_clamp = false;
            for (step_idx, btns) in std::iter::repeat_n(right_b, 55)
                .chain(std::iter::repeat_n(left_b, 77))
                .chain(std::iter::repeat_n(right_b, 15))
                .enumerate()
            {
                let f = step_idx + 1;
                machine
                    .run_frame_headless(FrameInput::new(0, [btns, ControllerButtons::NONE]))
                    .unwrap();
                let _ = sk.step(press_of(btns));
                let st = read_state(&machine);
                let cam = read_camera_x(&machine);
                let sk_cam = sk.objects.as_ref().map_or(0, |o| o.camera_left);
                assert_eq!(sk.x, st.absolute_x, "seq B x mismatch at frame {f}");
                assert_eq!(sk.y, st.field_y() as i16, "seq B y mismatch at frame {f}");
                assert_eq!(sk.h_speed, st.h_speed, "seq B vx mismatch at frame {f}");
                assert_eq!(sk.sub_x, st.sub_x, "seq B sub_x mismatch at frame {f}");
                assert_eq!(sk_cam, cam, "seq B camera mismatch at frame {f}");
                if f > 132 && st.absolute_x == cam && st.h_speed < 0 {
                    saw_reversal_clamp = true;
                }
            }
            assert!(
                saw_reversal_clamp,
                "seq B must hit scrolled left edge with negative h_speed preserved during reversal"
            );
        }
    }

    #[test]
    fn side_coins_and_scroll_lock_prevent_phantom_wall_and_camera_drift() {
        #[derive(Clone)]
        struct CoinRoomGround {
            coin: std::cell::Cell<u8>,
        }
        impl Ground for CoinRoomGround {
            fn support(&self, column: i16, row: i16) -> Support {
                if row >= 25 {
                    Support::Solid
                } else if column >= 0 && row >= 0 {
                    Support::Air
                } else {
                    Support::Unknown
                }
            }
            fn probe_byte(&self, column: i16, row: i16) -> Option<u8> {
                if row >= 25 {
                    Some(0x54)
                } else if (column == 12 || column == 13) && (row == 23 || row == 24) {
                    Some(self.coin.get())
                } else {
                    Some(0x00)
                }
            }
            fn write_probe_byte(&mut self, column: i16, row: i16, byte: u8) -> bool {
                if (column == 12 || column == 13) && (row == 23 || row == 24) {
                    self.coin.set(byte);
                    true
                } else {
                    false
                }
            }
            fn blocks_side(&self, column: i16, row: i16) -> bool {
                self.probe_byte(column, row)
                    .is_some_and(smb_model::ring::feet_solid)
            }
        }

        let mut sk = Sketch::new(CoinRoomGround {
            coin: std::cell::Cell::new(0xC2),
        });
        sk.x = 64;
        sk.y = 176;
        sk.prev_y = 176;
        sk.take_off_y = 176;
        sk.grounded = true;
        sk.in_control = true;
        sk.side_law = SideLaw::RomRow;
        sk.screen_edge_clamp = true;
        sk.head_contact = Some(crate::head_contact::HeadContact {
            blocks: smb_model::blocks::State::default(),
            last: smb_model::blocks::Hit::default(),
            feet_coins: true,
            side_coins: true,
        });
        let prg: crate::sketch::Prg = Arc::new(|_| 0xFF);
        sk.load_area(
            prg,
            crate::sketch::Area {
                base: 0x8000,
                gate: 0,
                flag: 0,
            },
        );
        if let Some(sp) = sk.objects.as_mut() {
            sp.run_mode = crate::sketch::Spawner::MODE_PLAY;
            sp.scroll_lock = true;
        }

        for _ in 0..55 {
            let _ = sk.step(Press::RUN_EAST);
            assert_eq!(
                sk.wall, None,
                "floating coin must never trigger a side wall shove"
            );
            assert_eq!(
                sk.objects.as_ref().unwrap().camera_left,
                0,
                "scroll_lock must keep camera_left anchored at 0"
            );
        }
        assert_eq!(
            sk.ground.coin.get(),
            0x00,
            "running through a $C2 coin must collect and erase it"
        );
        assert!(sk.x > 128, "Mario must pass straight through the coin");
    }
}
