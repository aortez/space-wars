//! Extensible NES training harness (`NesGameAdapter`, cached rollback boot,
//! headless evaluation, and native-video replay episodes).

pub mod bubble_bobble;
pub mod contra;
pub mod falling;
pub mod life_force;
pub mod polar;
pub mod smb;
pub mod smb2;
pub mod smb3;

use crate::creature_task::{CreatureAction, CreatureTickSample, EpisodeDriver};
use engine_common::{
    NativePixelFormat, NativeVideoCrop, NativeVideoFrame, NativeVideoTiming, RenderFrame,
    ViewerGoalOverlay, brain_controls::CreatureControls,
};
use engine_nes::{
    AudioOutput, CartridgeImage, ControllerButtons, FRAME_HEIGHT, FRAME_WIDTH, FrameInput,
    MachineConfig, NES_PALETTE_RGB565, NesMachine, RollbackSlot, VideoOutput,
};
use scenario_clock::duck_training::DuckProgress;
use spacewars_ai::c3::{CreatureObservation, PolarSensor};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
};

pub use bubble_bobble::{BubbleBobbleAdapter, NesBubbleBobbleCase};
pub use contra::{ContraAdapter, NesContraCase};
pub use falling::{FallingAdapter, NesFallingCase};
pub use life_force::{LifeForceAdapter, NesLifeForceCase};
pub use smb::{NesSmbCase, NesSmbGymCase, SmbAdapter};
pub use smb2::{NesSmb2Case, Smb2Adapter};
pub use smb3::{NesSmb3Case, Smb3Adapter};

const MAX_BOOT_CACHE_ENTRIES: usize = 1024;
/// Per-worker reusable headless `NesMachine` ring capacity so multi-ROM
/// procedural NES batches (e.g. `nes-smb-gym`, up to 12 cases/gen) avoid
/// reallocating 76 KiB machine buffers on every case pair.
const HEADLESS_MACHINE_CACHE_CAPACITY: usize = 16;

/// Game-specific bridge projecting an NES cartridge into the shared
/// `C3Genome` (`creature_polar_v2` + `creature_controls_v1`) training loop.
pub trait NesGameAdapter: Send + Sync {
    fn name(&self) -> &'static str;
    /// Optional human-readable course subtype or stage slice detail shown in
    /// replay captions (e.g. `"T0 1-Screen Switchback (R->L)"` or `"T2 3-1 pg4-7 (way)"`).
    fn detail_label(&self) -> Option<&str> {
        None
    }
    fn body_length_px(&self) -> f32;
    fn visible_crop(&self) -> NativeVideoCrop;
    fn max_ticks(&self) -> u64;
    /// Neutral default action for this adapter's control profile.
    fn default_action(&self) -> CreatureAction {
        CreatureAction::Creature(CreatureControls::default())
    }
    /// Whether this episode actively runs a second neural seat (e.g. 2P co-op Bob).
    fn supports_second_seat(&self) -> bool {
        false
    }
    /// Deterministic key identifying equivalent post-boot hardware states for
    /// rollback snapshot caching across training episodes.
    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64;
    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons;
    /// Optional non-gameplay menu-advance buttons (e.g. SMB2 Bonus Chance /
    /// inter-stage Character Select or SMB3 World Map auto-walk during
    /// multi-stage runs). Gameplay frames always return `None` so actions come
    /// strictly from the controller.
    fn menu_override_buttons(
        &mut self,
        _machine: &mut NesMachine,
        _tick: u64,
    ) -> Option<ControllerButtons> {
        None
    }
    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String>;
    fn is_gameplay_active(&self, machine: &NesMachine) -> bool;
    fn reset_episode_tracker(&mut self, machine: &NesMachine);
    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        action: CreatureAction,
    ) -> DuckProgress;
    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str>;
    /// Observes a specific player seat (`0` = P1, `1` = P2 for 2P co-op games).
    fn observe_seat_into(
        &self,
        machine: &NesMachine,
        seat: usize,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        if seat == 0 {
            self.observe_into(machine, tick, prev_action, out)
        } else {
            Err("NES adapter does not support a second seat")
        }
    }
    /// Game-specific secondary status badge (e.g. SMB Super/Fire state,
    /// Contra upgraded weapon, or Falling invulnerability), kept separate from
    /// physical ledge contact.
    fn secondary_posture(&self, _machine: &NesMachine) -> bool {
        false
    }
    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample>;
    /// Purely viewer-side screen-space goal markers for playback rendering
    /// (never called during headless training or exposed to neural observations).
    fn viewer_goal_overlay(&self, _machine: &NesMachine) -> ViewerGoalOverlay {
        ViewerGoalOverlay::empty_native()
    }
    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction;
    fn scripted_controls_for_seat(&self, machine: &NesMachine, seat: usize) -> CreatureAction {
        if seat == 0 {
            self.scripted_controls(machine)
        } else {
            self.default_action()
        }
    }
}

type BootCacheKey = (u64, u64, &'static str, u64);

#[derive(Default)]
struct BootCache {
    slots: HashMap<BootCacheKey, Arc<RollbackSlot>>,
    order: VecDeque<BootCacheKey>,
}

impl BootCache {
    fn get(&self, key: &BootCacheKey) -> Option<Arc<RollbackSlot>> {
        self.slots.get(key).map(Arc::clone)
    }

    fn insert(&mut self, key: BootCacheKey, slot: Arc<RollbackSlot>) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.slots.entry(key) {
            entry.insert(slot);
            return;
        }
        while self.slots.len() >= MAX_BOOT_CACHE_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                self.slots.clear();
                break;
            };
            self.slots.remove(&oldest);
        }
        self.order.push_back(key);
        self.slots.insert(key, slot);
    }
}

fn boot_cache() -> &'static Mutex<BootCache> {
    static CACHE: OnceLock<Mutex<BootCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BootCache::default()))
}

pub(in crate::nes_training) fn cached_boot_slot(
    image: &CartridgeImage,
    adapter: &dyn NesGameAdapter,
    seed: u64,
    variant: u8,
) -> Result<Arc<RollbackSlot>, String> {
    let id = image.identity();
    let key = (
        id.byte_len as u64,
        id.fnv1a64,
        adapter.name(),
        adapter.boot_cache_key(seed, variant),
    );
    if let Some(slot) = boot_cache().lock().unwrap().get(&key) {
        return Ok(slot);
    }
    let mut machine = NesMachine::power_on(
        image.clone(),
        MachineConfig {
            video: VideoOutput::Disabled,
            audio: AudioOutput::Disabled,
            ..MachineConfig::default()
        },
    );
    adapter.boot_to_gameplay(&mut machine, seed, variant)?;
    let slot = Arc::new(machine.rollback_slot());
    boot_cache().lock().unwrap().insert(key, Arc::clone(&slot));
    Ok(slot)
}

/// Deterministic NES training / replay episode backed by [`NesMachine`] and any
/// [`NesGameAdapter`]. Runs headlessly (`VideoOutput::Disabled`) during training
/// and optionally with `VideoOutput::Enabled` for live UI replay rendering.
pub struct NesEpisode {
    machine: Option<NesMachine>,
    video: VideoOutput,
    adapter: Box<dyn NesGameAdapter>,
    driver: EpisodeDriver,
    progress: DuckProgress,
    prev_action: CreatureAction,
    prev_p2_action: CreatureAction,
    next_input_seq: u64,
}

thread_local! {
    /// Per-worker bounded ring of reusable headless `NesMachine` instances,
    /// avoiding repeated 76 KiB buffer allocations across both fixed-ROM runs
    /// and multi-seed procedural ROM variants.
    static HEADLESS_MACHINE_CACHE: RefCell<VecDeque<(u64, u64, NesMachine)>> =
        const { RefCell::new(VecDeque::new()) };
}

impl Drop for NesEpisode {
    fn drop(&mut self) {
        if matches!(self.video, VideoOutput::Disabled)
            && let Some(machine) = self.machine.take()
        {
            let id = machine.cartridge_identity();
            let _ = HEADLESS_MACHINE_CACHE.try_with(|slot| {
                let mut cache = slot.borrow_mut();
                while cache.len() >= HEADLESS_MACHINE_CACHE_CAPACITY {
                    cache.pop_front();
                }
                cache.push_back((id.byte_len as u64, id.fnv1a64, machine));
            });
        }
    }
}

impl NesEpisode {
    pub fn new(
        image: Arc<CartridgeImage>,
        mut adapter: Box<dyn NesGameAdapter>,
        seed: u64,
        variant: u8,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let machine = match video {
            VideoOutput::Disabled => {
                let id = image.identity();
                let key = (id.byte_len as u64, id.fnv1a64);
                let cached = HEADLESS_MACHINE_CACHE.with(|slot| {
                    let mut cache = slot.borrow_mut();
                    let pos = cache
                        .iter()
                        .rposition(|(len, hash, _)| (*len, *hash) == key)?;
                    cache.remove(pos).map(|(_, _, m)| m)
                });
                let mut m = cached.unwrap_or_else(|| {
                    NesMachine::power_on(
                        (*image).clone(),
                        MachineConfig {
                            video: VideoOutput::Disabled,
                            audio: AudioOutput::Disabled,
                            ..MachineConfig::default()
                        },
                    )
                });
                let slot = cached_boot_slot(&image, adapter.as_ref(), seed, variant)?;
                m.restore_rollback(&slot)
                    .map_err(|e| format!("failed to restore NES boot snapshot: {e}"))?;
                m
            }
            VideoOutput::Enabled => {
                // Full video boot populates the initial PPU framebuffer with bit-identical
                // hardware state to the headless rollback snapshot.
                let mut m = NesMachine::power_on(
                    (*image).clone(),
                    MachineConfig {
                        video: VideoOutput::Enabled,
                        audio: AudioOutput::Disabled,
                        ..MachineConfig::default()
                    },
                );
                adapter.boot_to_gameplay(&mut m, seed, variant)?;
                m
            }
        };
        adapter.reset_episode_tracker(&machine);
        let prev_action = adapter.default_action();
        let next_input_seq = machine.last_applied_input().sequence_id.wrapping_add(1);
        Ok(Self {
            machine: Some(machine),
            video,
            adapter,
            driver,
            progress: DuckProgress::default(),
            prev_action,
            prev_p2_action: prev_action,
            next_input_seq,
        })
    }

    pub fn new_falling(
        case: NesFallingCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = falling::cartridge_image().map_err(str::to_owned)?;
        Self::new(
            image,
            Box::new(FallingAdapter::new(case.pattern)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_smb(
        case: NesSmbCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = smb::resolve_rom()?;
        Self::new_smb_with_rom(case, driver, video, image)
    }

    pub fn new_smb_with_rom(
        case: NesSmbCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(SmbAdapter::new(case.pattern)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_smb_gym(
        case: NesSmbGymCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = smb::resolve_rom()?;
        Self::new_smb_gym_with_rom(case, driver, video, image)
    }

    pub fn new_smb_gym_with_rom(
        case: NesSmbGymCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        source: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        let plan = smb::gym::gym_plan(&source, case.pattern, case.seed, case.entrance_right)?;
        let image = Arc::clone(&plan.image);
        Self::new(
            image,
            Box::new(SmbAdapter::new_gym(case.pattern, plan)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_contra(
        case: NesContraCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = contra::resolve_rom()?;
        Self::new_contra_with_rom(case, driver, video, image)
    }

    pub fn new_contra_with_rom(
        case: NesContraCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(ContraAdapter::new(case.pattern)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_smb2(
        case: NesSmb2Case,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = smb2::resolve_rom()?;
        Self::new_smb2_with_rom(case, driver, video, image)
    }

    pub fn new_smb2_with_rom(
        case: NesSmb2Case,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(Smb2Adapter::new(case.pattern)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_bubble_bobble(
        case: NesBubbleBobbleCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = bubble_bobble::resolve_rom()?;
        Self::new_bubble_bobble_with_rom(case, driver, video, image)
    }

    pub fn new_bubble_bobble_with_rom(
        case: NesBubbleBobbleCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(BubbleBobbleAdapter::new(case.pattern, case.seed)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_smb3(
        case: NesSmb3Case,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = smb3::resolve_rom()?;
        Self::new_smb3_with_rom(case, driver, video, image)
    }

    pub fn new_smb3_with_rom(
        case: NesSmb3Case,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(Smb3Adapter::new(case.pattern, case.seed)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn new_life_force(
        case: NesLifeForceCase,
        driver: EpisodeDriver,
        video: VideoOutput,
    ) -> Result<Self, String> {
        let image = life_force::resolve_rom()?;
        Self::new_life_force_with_rom(case, driver, video, image)
    }

    pub fn new_life_force_with_rom(
        case: NesLifeForceCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        image: Arc<CartridgeImage>,
    ) -> Result<Self, String> {
        Self::new(
            image,
            Box::new(LifeForceAdapter::new(case.pattern, case.seed)),
            case.seed,
            u8::from(case.entrance_right),
            driver,
            video,
        )
    }

    pub fn supports_second_seat(&self) -> bool {
        self.adapter.supports_second_seat()
    }

    pub fn detail_label(&self) -> Option<&str> {
        self.adapter.detail_label()
    }

    pub fn progress(&self) -> DuckProgress {
        self.progress
    }

    pub fn controls_active(&self) -> bool {
        self.progress.outcome.is_none() && self.adapter.is_gameplay_active(self.machine())
    }

    pub fn secondary_posture(&self) -> bool {
        self.adapter.secondary_posture(self.machine())
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(self.adapter.body_length_px())
    }

    pub fn observation_into(&self, out: &mut CreatureObservation) -> Result<(), &'static str> {
        self.adapter
            .observe_into(self.machine(), self.progress.tick, self.prev_action, out)
    }

    pub fn partner_observation_into(
        &self,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        self.adapter.observe_seat_into(
            self.machine(),
            1,
            self.progress.tick,
            self.prev_p2_action,
            out,
        )
    }

    pub fn step(&mut self, external_controls: CreatureControls) -> DuckProgress {
        self.step_action(CreatureAction::Creature(external_controls))
    }

    pub fn step_action(&mut self, external_action: CreatureAction) -> DuckProgress {
        self.step_inner(external_action, None, false)
    }

    pub fn step_action_pair(
        &mut self,
        p1_action: CreatureAction,
        p2_action: CreatureAction,
    ) -> DuckProgress {
        self.step_inner(p1_action, Some(p2_action), false)
    }

    /// Advances one emulated NES frame while skipping PPU pixel rendering and
    /// audio mixing. Hardware state remains bit-identical to [`Self::step`],
    /// so callers displaying video can skip intermediate frames during
    /// fast-forward or scrubbing and call [`Self::step`] on the displayed frame.
    pub fn step_headless(&mut self, external_controls: CreatureControls) -> DuckProgress {
        self.step_headless_action(CreatureAction::Creature(external_controls))
    }

    pub fn step_headless_action(&mut self, external_action: CreatureAction) -> DuckProgress {
        self.step_inner(external_action, None, true)
    }

    pub fn step_headless_action_pair(
        &mut self,
        p1_action: CreatureAction,
        p2_action: CreatureAction,
    ) -> DuckProgress {
        self.step_inner(p1_action, Some(p2_action), true)
    }

    fn step_inner(
        &mut self,
        external_action: CreatureAction,
        external_p2_action: Option<CreatureAction>,
        headless: bool,
    ) -> DuckProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let action = match self.driver {
            EpisodeDriver::External => external_action,
            EpisodeDriver::Scripted => self.adapter.scripted_controls_for_seat(self.machine(), 0),
        };
        let p2_action = if self.adapter.supports_second_seat() {
            Some(match self.driver {
                EpisodeDriver::External => {
                    external_p2_action.unwrap_or_else(|| self.adapter.default_action())
                }
                EpisodeDriver::Scripted => {
                    self.adapter.scripted_controls_for_seat(self.machine(), 1)
                }
            })
        } else {
            None
        };
        let (buttons_p1, buttons_p2) = {
            let machine_mut = self.machine.as_mut().expect("machine present until drop");
            if let Some(menu_btns) = self
                .adapter
                .menu_override_buttons(machine_mut, self.progress.tick)
            {
                (menu_btns, ControllerButtons::NONE)
            } else {
                (
                    self.adapter.controls_to_buttons(action),
                    p2_action
                        .map(|p2| self.adapter.controls_to_buttons(p2))
                        .unwrap_or(ControllerButtons::NONE),
                )
            }
        };
        let input = FrameInput::new(self.next_input_seq, [buttons_p1, buttons_p2]);
        self.next_input_seq = self.next_input_seq.wrapping_add(1);
        let machine = self.machine.as_mut().expect("machine present until drop");
        let step_result = if headless {
            machine.run_frame_headless(input).map(|_| ())
        } else {
            machine.run_frame_with_input(input).map(|_| ())
        };
        if step_result.is_err() {
            self.progress.tick = self.progress.tick.saturating_add(1);
            self.progress.outcome = Some(engine_common::ClockDuckOutcome::Fell);
            return self.progress;
        }
        self.prev_action = action;
        if let Some(p2) = p2_action {
            self.prev_p2_action = p2;
        }
        let next_tick = self.progress.tick.saturating_add(1);
        let machine_ref = self.machine.as_ref().expect("machine present until drop");
        self.progress = self
            .adapter
            .update_after_step(machine_ref, next_tick, action);
        self.progress
    }

    pub fn tick_sample(&self) -> Option<CreatureTickSample> {
        self.adapter.tick_sample(self.machine())
    }

    pub fn viewer_goal_overlay(&self) -> ViewerGoalOverlay {
        self.adapter.viewer_goal_overlay(self.machine())
    }

    pub fn native_video_frame(&self) -> Option<NativeVideoFrame<'_>> {
        let machine = self.machine();
        let pixels = machine.ppu().framebuffer()?;
        Some(NativeVideoFrame {
            width: FRAME_WIDTH as u32,
            height: FRAME_HEIGHT as u32,
            visible_crop: self.adapter.visible_crop(),
            pixel_format: NativePixelFormat::Indexed8Rgb565,
            frame_id: machine.ppu().frame_id(),
            pixels,
            palette_rgb565: &NES_PALETTE_RGB565,
            timing: Some(NativeVideoTiming {
                emulated_ticks: machine.ppu().timing().clocks,
                input_sequence_id: machine.last_applied_input().sequence_id,
            }),
        })
    }

    pub fn render_frame(&self) -> RenderFrame {
        RenderFrame::default()
    }

    pub fn machine(&self) -> &NesMachine {
        self.machine.as_ref().expect("machine present until drop")
    }

    #[cfg(test)]
    pub(crate) fn machine_mut(&mut self) -> &mut NesMachine {
        self.machine.as_mut().expect("machine present until drop")
    }
}

#[cfg(test)]
mod tests;
