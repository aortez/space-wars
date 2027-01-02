use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use engine_agent::{
    creature_brains::LiveCreatureDriver,
    nes_training::{
        BubbleBobbleAdapter, ContraAdapter, LifeForceAdapter, NesGameAdapter, Smb2Adapter,
        SmbAdapter,
        bubble_bobble::{
            controls_to_nes_buttons as bb_controls_to_nes_buttons, is_bubble_bobble_cartridge,
            is_ram_gameplay_active as bb_is_ram_gameplay_active,
            is_ram_in_game_session as bb_is_ram_in_game_session,
            is_ram_seat_dying as bb_is_ram_seat_dying, ram_seat_lives as bb_ram_seat_lives,
        },
        contra::is_contra_cartridge,
        life_force::{
            controls_to_nes_buttons as lf_controls_to_nes_buttons, is_life_force_cartridge,
            is_seat_active as lf_is_seat_active, is_seat_dying_or_dead as lf_is_seat_dying_or_dead,
            is_seat_flying_in as lf_is_seat_flying_in,
            is_seat_live_playable as lf_is_seat_live_playable,
            is_title_or_demo as lf_is_title_or_demo, is_two_player_mode as lf_is_two_player_mode,
        },
        smb::is_smb1_cartridge,
        smb2::is_smb2_cartridge,
        smb3::{
            Smb3RoomDirection, build_smb3_observation_tracked,
            controls_to_buttons as smb3_controls_to_nes_buttons, is_smb3_cartridge,
            is_smb3_gameplay_active,
        },
    },
};
use engine_common::{
    Action, NativePixelFormat, NativeVideoFrame, NativeVideoTiming, NesContraCoursePattern,
    NesSmb2CoursePattern, NesSmbCoursePattern, NesSmbPlayerMode, RenderFrame, Settings, StepResult,
    TickModel,
    brain_controls::{
        BodyProfile, BrainBinding, BubbleBobbleControls, ContraControls, CreatureControls,
        LifeForceControls, Smb2Controls, Smb3Controls,
    },
};
use engine_nes::{AudioOutput, ControllerButtons, FrameInput, NES_PALETTE_RGB565, NesMachine};
use scenario_nes::{NesAction, NesScenarioConfig, NesScenarioError, NesScenarioState};
use smb_ai::cadence::{CadenceConfig, CadenceDriver};
use smb_model::profile::read_state as read_smb_state;
use spacewars_ai::c3::{C3Genome, CreatureObservation};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::creature_brain_host::{
    ENV_NES_BRAIN, env_nes_smb_mode_override, resolve_live_driver, resolve_smb_neural_driver,
};
use crate::input::{ClientInput, GameKey};
use crate::nes_audio::CpalAudioOutput;
use crate::nes_realtime::{
    NesRealtimeRuntime, RealtimeNesCore, RealtimeNesFrame, RealtimeStartError, RealtimeTelemetry,
    RealtimeVideoConsumer,
};
use crate::render::{FrameLayout, Viewport};
use crate::smb_overlay::{
    RacerStats, SmbCadenceCompositor, SmbNeuralCompositor, SmbRaceCompositor,
};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "nes",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(5),
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: false,
        player_zoom: false,
        game_over: false,
        native_video: true,
        captures_gamepad_start: true,
        captures_gamepad_select: true,
    },
    controls_help: "NES Library: each assigned gamepad is a standard NES controller. Right/East face button = NES A; bottom/South face button = NES B (Nintendo layout). D-pad or left stick controls directions; Select and Start are passed to the cartridge. Press Start+Select together for the host controls menu. Keyboard P1: arrows, Z/Space = A, X = B, Tab = Select, Enter = Start, Esc = host pause. SMB1 AI modes: V toggles thinking/polar overlay, any P1 button takes over from Cadence, F9 hands control back to Cadence.",
    create,
};

/// Lock-free bridge delivering live overlay/takeover hotkey edges from the UI
/// thread to the NES realtime worker thread.
pub(crate) struct NesOverlayControl {
    show_overlay: AtomicBool,
    resume_ai_epoch: AtomicU64,
}

impl NesOverlayControl {
    fn new(show_overlay: bool) -> Arc<Self> {
        Arc::new(Self {
            show_overlay: AtomicBool::new(show_overlay),
            resume_ai_epoch: AtomicU64::new(0),
        })
    }

    fn toggle_overlay(&self) {
        self.show_overlay.fetch_xor(true, Ordering::Relaxed);
    }

    fn show_overlay(&self) -> bool {
        self.show_overlay.load(Ordering::Relaxed)
    }

    fn request_resume_ai(&self) {
        self.resume_ai_epoch.fetch_add(1, Ordering::Relaxed);
    }

    fn resume_epoch(&self) -> u64 {
        self.resume_ai_epoch.load(Ordering::Relaxed)
    }
}

pub(crate) struct NativeNesClientScenario {
    registration: &'static ScenarioRegistration,
    pub(crate) runtime: NesRealtimeRuntime,
    overlay_control: Option<Arc<NesOverlayControl>>,
    prev_overlay_key: Cell<bool>,
    prev_resume_key: Cell<bool>,
}

struct LiveSmbBrain {
    driver: LiveCreatureDriver,
    adapter: SmbAdapter,
    observation: CreatureObservation,
    prev_controls: CreatureControls,
    play_tick: u64,
    in_episode: bool,
    prev_lives: u8,
    active: bool,
}

impl LiveSmbBrain {
    fn new(driver: LiveCreatureDriver) -> Self {
        Self {
            driver,
            adapter: SmbAdapter::new(NesSmbCoursePattern::Smb1_1),
            observation: CreatureObservation::default(),
            prev_controls: CreatureControls::default(),
            play_tick: 0,
            in_episode: false,
            prev_lives: 0,
            active: true,
        }
    }

    fn yield_to_human(&mut self) {
        self.active = false;
        self.in_episode = false;
    }

    fn reset_episode(&mut self) {
        self.driver.reset();
        self.prev_controls = CreatureControls::default();
        self.play_tick = 0;
        self.in_episode = false;
    }

    fn next_buttons(&mut self, state: &NesScenarioState) -> ControllerButtons {
        if !self.active {
            return ControllerButtons::NONE;
        }
        let machine = state.machine();
        let ram = machine.bus().ram();
        if !SmbAdapter::is_ram_in_game_session(ram) {
            // Genuine episode boundary (title/demo, victory, or game-over screen).
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        let lives = SmbAdapter::ram_lives(ram);
        if self.in_episode && (SmbAdapter::is_ram_dying(ram) || lives < self.prev_lives) {
            // Mario lost a life; start the next life with clean recurrent state.
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        if !self.adapter.is_gameplay_active(machine) {
            if self.in_episode {
                // In-episode transition (pipe, power-up growth, damage freeze,
                // flagpole -> next level): preserve recurrent state and held
                // controls to match training and replay transitions.
                self.play_tick = self.play_tick.saturating_add(1);
                return SmbAdapter::controls_to_nes_buttons(self.prev_controls);
            }
            return ControllerButtons::NONE;
        }
        if !self.in_episode {
            self.driver.reset();
            self.adapter.reset_episode_tracker(machine);
            self.prev_controls = CreatureControls::default();
            self.play_tick = 0;
            self.in_episode = true;
            self.prev_lives = lives;
        } else {
            self.prev_lives = lives;
        }
        if self
            .adapter
            .encode_ram_into(
                ram,
                self.play_tick,
                self.prev_controls,
                &mut self.observation,
            )
            .is_ok()
        {
            let controls = self.driver.decide(&self.observation);
            self.prev_controls = controls;
            self.play_tick = self.play_tick.saturating_add(1);
            return SmbAdapter::controls_to_nes_buttons(controls);
        }
        ControllerButtons::NONE
    }
}

struct LiveContraBrain {
    driver: LiveCreatureDriver,
    adapter: ContraAdapter,
    observation: CreatureObservation,
    prev_controls: ContraControls,
    play_tick: u64,
    handover_frames: usize,
    in_episode: bool,
    prev_lives: u8,
    active: bool,
}

impl LiveContraBrain {
    fn new(driver: LiveCreatureDriver) -> Self {
        Self {
            driver,
            adapter: ContraAdapter::new(NesContraCoursePattern::ContraStage1),
            observation: CreatureObservation::default(),
            prev_controls: ContraControls::default(),
            play_tick: 0,
            handover_frames: 0,
            in_episode: false,
            prev_lives: 0,
            active: true,
        }
    }

    fn yield_to_human(&mut self) {
        self.active = false;
        self.handover_frames = 0;
        self.in_episode = false;
    }

    fn reset_episode(&mut self) {
        self.driver.reset();
        self.prev_controls = ContraControls::default();
        self.play_tick = 0;
        self.handover_frames = 0;
        self.in_episode = false;
    }

    fn next_buttons(&mut self, state: &NesScenarioState) -> ControllerButtons {
        if !self.active {
            return ControllerButtons::NONE;
        }
        let machine = state.machine();
        let ram = machine.bus().ram();
        if !ContraAdapter::is_ram_in_game_session(ram) {
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        let lives = ContraAdapter::ram_lives(ram);
        if self.in_episode && (ContraAdapter::is_ram_dying(ram) || lives < self.prev_lives) {
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        if !self.in_episode {
            if !ContraAdapter::is_ram_landed_and_ready(ram) {
                self.handover_frames = 0;
                return ControllerButtons::NONE;
            }
            self.handover_frames += 1;
            if self.handover_frames < engine_agent::nes_training::contra::HANDOVER_FRAMES {
                return ControllerButtons::NONE;
            }
            self.driver.reset();
            self.adapter.reset_episode_tracker(machine);
            self.prev_controls = ContraControls::default();
            self.play_tick = 0;
            self.in_episode = true;
            self.prev_lives = lives;
        } else if !self.adapter.is_gameplay_active(machine) {
            self.play_tick = self.play_tick.saturating_add(1);
            return ContraAdapter::controls_to_nes_buttons(self.prev_controls);
        } else {
            self.prev_lives = lives;
        }
        if self
            .adapter
            .encode_ram_into(
                ram,
                self.play_tick,
                self.prev_controls,
                &mut self.observation,
            )
            .is_ok()
        {
            let controls = self.driver.decide_contra(&self.observation);
            self.prev_controls = controls;
            self.play_tick = self.play_tick.saturating_add(1);
            return ContraAdapter::controls_to_nes_buttons(controls);
        }
        ControllerButtons::NONE
    }
}

enum LiveNesBrain {
    Smb(LiveSmbBrain),
    Contra(LiveContraBrain),
    Smb2(LiveSmb2Brain),
    BubbleBobble(LiveBubbleBobbleBrain),
    Smb3(LiveSmb3Brain),
    LifeForce(LiveLifeForceBrain),
}

struct LiveLifeForceBrain {
    drivers: [LiveCreatureDriver; 2],
    adapter: LifeForceAdapter,
    observation: CreatureObservation,
    prev_controls: [LifeForceControls; 2],
    play_tick: u64,
    in_episode: [bool; 2],
    prev_lives: [u8; 2],
    active: [bool; 2],
}

impl LiveLifeForceBrain {
    fn new(driver: LiveCreatureDriver) -> Self {
        let p2_driver = driver.clone();
        Self {
            drivers: [driver, p2_driver],
            adapter: LifeForceAdapter::live_for_play(true),
            observation: CreatureObservation::default(),
            prev_controls: [LifeForceControls::default(); 2],
            play_tick: 0,
            in_episode: [false; 2],
            prev_lives: [0; 2],
            active: [true; 2],
        }
    }

    fn yield_seat_to_human(&mut self, seat: usize) {
        let seat = seat.min(1);
        self.active[seat] = false;
        self.in_episode[seat] = false;
    }

    fn reset_seat(&mut self, seat: usize) {
        self.drivers[seat].reset();
        self.prev_controls[seat] = LifeForceControls::default();
        self.in_episode[seat] = false;
    }

    fn reset_both(&mut self) {
        self.reset_seat(0);
        self.reset_seat(1);
        self.adapter.reset_live_stage();
        self.play_tick = 0;
    }

    fn next_buttons_pair_from_ram(&mut self, ram: &[u8]) -> [ControllerButtons; 2] {
        if lf_is_title_or_demo(ram) {
            self.reset_both();
            return [ControllerButtons::NONE; 2];
        }
        // Keep velocity tracking advancing on every non-paused in-session frame so
        // stage transitions stay synchronized with training and replay.
        if ram.len() >= 0x0800 && ram[0x0024] == 0 {
            self.adapter.update_live_velocities(ram);
            self.adapter.sync_live_stage_from_ram(ram);
        }
        // Preserve recurrent C3State and previous controls across temporary interruptions
        // (pause, stage-clear fly-outs, and inter-stage loading) while emitting NONE to match
        // training/replay's `menu_override_buttons`.
        if ram.len() < 0x0800 || ram[0x0024] != 0 || ram[0x002c] != 3 || ram[0x004e] != 0 {
            return [ControllerButtons::NONE; 2];
        }
        let seats = if lf_is_two_player_mode(ram) { 2 } else { 1 };
        if seats == 1 && self.in_episode[1] {
            self.reset_seat(1);
        }
        let mut out = [ControllerButtons::NONE; 2];
        for seat in 0..seats {
            if !self.active[seat] {
                continue;
            }
            let lives = ram[0x0034 + seat];
            // Only reset a seat on a confirmed death ($70/$71 in 4..=6) or reserve-life drop
            // during active play — NEVER during legitimate stage fly-in ($70/$71 in 0..=2)
            // or stage-clear fly-out ($70/$71 == 7), including staggered 2P entry!
            if lf_is_seat_dying_or_dead(ram, seat) {
                if self.in_episode[seat] {
                    self.reset_seat(seat);
                }
                self.prev_lives[seat] = lives;
                continue;
            }
            if !lf_is_seat_active(ram, seat) {
                // Legitimate fly-in (`0..=2`) or fly-out (`7`): keep recurrent state intact
                // and emit NONE instead of inferring on a fabricated fallback position.
                continue;
            }
            if self.in_episode[seat] && lives < self.prev_lives[seat] {
                self.reset_seat(seat);
            }
            if !self.in_episode[seat] {
                self.drivers[seat].reset();
                self.prev_controls[seat] = LifeForceControls::default();
                self.in_episode[seat] = true;
            }
            self.prev_lives[seat] = lives;
            // In 2P Bot+Bot co-op, hold neutral until both bot-controlled seats finish fly-in
            // so staggered entry never advances one bot on mismatched transition timing.
            if seats == 2 && self.active[1 - seat] && lf_is_seat_flying_in(ram, 1 - seat) {
                continue;
            }
            if self
                .adapter
                .encode_ram_into(
                    ram,
                    seat,
                    self.play_tick,
                    self.prev_controls[seat],
                    &mut self.observation,
                )
                .is_ok()
            {
                let controls = self.drivers[seat].decide_life_force(&self.observation);
                self.prev_controls[seat] = controls;
                out[seat] = lf_controls_to_nes_buttons(controls);
            }
        }
        self.play_tick = self.play_tick.saturating_add(1);
        out
    }

    fn apply_frame_for_ram(&mut self, ram: &[u8], controllers: &mut [ControllerButtons; 2]) {
        for seat in 0..2 {
            if controllers[seat] != ControllerButtons::NONE && lf_is_seat_live_playable(ram, seat) {
                self.yield_seat_to_human(seat);
            }
        }
        let bot_btns = self.next_buttons_pair_from_ram(ram);
        for seat in 0..2 {
            if controllers[seat] == ControllerButtons::NONE && self.active[seat] {
                controllers[seat] = bot_btns[seat];
            }
        }
    }
}

struct LiveBubbleBobbleBrain {
    drivers: [LiveCreatureDriver; 2],
    adapter: BubbleBobbleAdapter,
    observation: CreatureObservation,
    prev_controls: [BubbleBobbleControls; 2],
    play_tick: u64,
    handover_frames: usize,
    in_episode: [bool; 2],
    prev_lives: [u8; 2],
    active: [bool; 2],
}

impl LiveBubbleBobbleBrain {
    fn new(driver: LiveCreatureDriver) -> Self {
        let p2_driver = driver.clone();
        Self {
            drivers: [driver, p2_driver],
            adapter: BubbleBobbleAdapter::new_live(true),
            observation: CreatureObservation::default(),
            prev_controls: [BubbleBobbleControls::default(); 2],
            play_tick: 0,
            handover_frames: 0,
            in_episode: [false; 2],
            prev_lives: [0; 2],
            active: [true; 2],
        }
    }

    fn yield_seat_to_human(&mut self, seat: usize) {
        let seat = seat.min(1);
        self.active[seat] = false;
        self.in_episode[seat] = false;
    }

    fn reset_seat(&mut self, seat: usize) {
        self.drivers[seat].reset();
        self.prev_controls[seat] = BubbleBobbleControls::default();
        self.in_episode[seat] = false;
    }

    fn reset_both(&mut self) {
        self.reset_seat(0);
        self.reset_seat(1);
        self.adapter.reset_live_stage();
        self.play_tick = 0;
        self.handover_frames = 0;
    }

    fn next_buttons_pair(&mut self, state: &NesScenarioState) -> [ControllerButtons; 2] {
        self.next_buttons_pair_from_ram(state.machine().bus().ram())
    }

    fn next_buttons_pair_from_ram(&mut self, ram: &[u8]) -> [ControllerButtons; 2] {
        if !bb_is_ram_in_game_session(ram) {
            self.reset_both();
            return [ControllerButtons::NONE; 2];
        }
        self.adapter.update_live_velocities(ram);
        self.adapter.sync_live_stage_from_ram(ram);
        let gameplay_active = bb_is_ram_gameplay_active(ram);
        if !gameplay_active {
            let mut out = [ControllerButtons::NONE; 2];
            for seat in 0..2 {
                if self.active[seat] && self.in_episode[seat] {
                    out[seat] = bb_controls_to_nes_buttons(self.prev_controls[seat]);
                }
            }
            if self.in_episode[0] || self.in_episode[1] {
                self.play_tick = self.play_tick.saturating_add(1);
            }
            return out;
        }
        if !self.in_episode[0] && !self.in_episode[1] {
            self.handover_frames += 1;
            if self.handover_frames < engine_agent::nes_training::bubble_bobble::HANDOVER_FRAMES {
                return [ControllerButtons::NONE; 2];
            }
        }
        let mut out = [ControllerButtons::NONE; 2];
        for seat in 0..2 {
            if !self.active[seat] {
                continue;
            }
            let lives = bb_ram_seat_lives(ram, seat);
            if lives == 0 {
                if self.in_episode[seat] {
                    self.reset_seat(seat);
                }
                self.prev_lives[seat] = 0;
                continue;
            }
            // Gate unconditionally on non-dying state so a dying seat resets once
            // and stays silent until its death animation completes.
            if bb_is_ram_seat_dying(ram, seat) {
                if self.in_episode[seat] {
                    self.reset_seat(seat);
                }
                self.prev_lives[seat] = lives;
                continue;
            }
            if self.in_episode[seat] && lives < self.prev_lives[seat] {
                self.reset_seat(seat);
                self.prev_lives[seat] = lives;
                continue;
            }
            if !self.in_episode[seat] {
                self.drivers[seat].reset();
                self.prev_controls[seat] = BubbleBobbleControls::default();
                self.in_episode[seat] = true;
                self.prev_lives[seat] = lives;
            } else {
                self.prev_lives[seat] = lives;
            }
            if self
                .adapter
                .encode_ram_into(
                    ram,
                    seat,
                    self.play_tick,
                    self.prev_controls[seat],
                    &mut self.observation,
                )
                .is_ok()
            {
                let controls = self.drivers[seat].decide_bubble_bobble(&self.observation);
                self.prev_controls[seat] = controls;
                out[seat] = bb_controls_to_nes_buttons(controls);
            }
        }
        self.play_tick = self.play_tick.saturating_add(1);
        out
    }
}

struct LiveSmb2Brain {
    driver: LiveCreatureDriver,
    adapter: Smb2Adapter,
    observation: CreatureObservation,
    prev_controls: Smb2Controls,
    play_tick: u64,
    handover_frames: usize,
    in_episode: bool,
    prev_lives: u8,
    active: bool,
}

impl LiveSmb2Brain {
    fn new(driver: LiveCreatureDriver) -> Self {
        Self {
            driver,
            adapter: Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1),
            observation: CreatureObservation::default(),
            prev_controls: Smb2Controls::default(),
            play_tick: 0,
            handover_frames: 0,
            in_episode: false,
            prev_lives: 0,
            active: true,
        }
    }

    fn yield_to_human(&mut self) {
        self.active = false;
        self.handover_frames = 0;
        self.in_episode = false;
    }

    fn reset_episode(&mut self) {
        self.driver.reset();
        self.prev_controls = Smb2Controls::default();
        self.play_tick = 0;
        self.handover_frames = 0;
        self.in_episode = false;
    }

    fn next_buttons(&mut self, state: &NesScenarioState) -> ControllerButtons {
        if !self.active {
            return ControllerButtons::NONE;
        }
        let machine = state.machine();
        let ram = machine.bus().ram();
        if !Smb2Adapter::is_ram_in_game_session(ram) {
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        let lives = Smb2Adapter::ram_lives(ram);
        if self.in_episode && (Smb2Adapter::is_ram_dying(ram) || lives < self.prev_lives) {
            self.reset_episode();
            return ControllerButtons::NONE;
        }
        if !self.in_episode {
            if !Smb2Adapter::is_ram_gameplay_active(ram) {
                self.handover_frames = 0;
                return ControllerButtons::NONE;
            }
            self.handover_frames += 1;
            if self.handover_frames < engine_agent::nes_training::smb2::HANDOVER_FRAMES {
                return ControllerButtons::NONE;
            }
            self.driver.reset();
            self.adapter.reset_episode_tracker(machine);
            self.prev_controls = Smb2Controls::default();
            self.play_tick = 0;
            self.in_episode = true;
            self.prev_lives = lives;
        } else if !self.adapter.is_gameplay_active(machine) {
            self.play_tick = self.play_tick.saturating_add(1);
            return Smb2Adapter::controls_to_nes_buttons(self.prev_controls);
        } else {
            self.prev_lives = lives;
        }
        let prg_ram = machine.bus().cartridge().prg_ram();
        self.adapter.sync_live_area_from_ram(ram, prg_ram);
        if self
            .adapter
            .encode_ram_into(
                ram,
                prg_ram,
                self.play_tick,
                self.prev_controls,
                &mut self.observation,
            )
            .is_ok()
        {
            let controls = self.driver.decide_smb2(&self.observation);
            self.prev_controls = controls;
            self.play_tick = self.play_tick.saturating_add(1);
            return Smb2Adapter::controls_to_nes_buttons(controls);
        }
        ControllerButtons::NONE
    }
}

struct LiveSmb3Brain {
    driver: LiveCreatureDriver,
    observation: CreatureObservation,
    room_direction: Smb3RoomDirection,
    prev_controls: Smb3Controls,
    in_stage: bool,
    prev_lives: u8,
    active: bool,
}

impl LiveSmb3Brain {
    fn new(driver: LiveCreatureDriver) -> Self {
        Self {
            driver,
            observation: CreatureObservation::default(),
            room_direction: Smb3RoomDirection::default(),
            prev_controls: Smb3Controls::default(),
            in_stage: false,
            prev_lives: 4,
            active: true,
        }
    }

    fn yield_to_human(&mut self) {
        self.active = false;
        self.in_stage = false;
        self.room_direction.reset();
    }

    fn reset_stage(&mut self) {
        self.driver.reset();
        self.room_direction.reset();
        self.prev_controls = Smb3Controls::default();
        self.in_stage = false;
    }

    fn next_buttons_from_machine(&mut self, machine: &NesMachine) -> ControllerButtons {
        if !self.active {
            return ControllerButtons::NONE;
        }
        let ram = machine.bus().ram();
        let stage_ended = ram[0x070a] == 0
            || ram[0x00f1] != 0
            || ram[0x0014] != 0
            || ram[0x078d] != 0
            || (self.in_stage && ram[0x0736] < self.prev_lives);
        if !is_smb3_gameplay_active(machine) {
            // Reset recurrent C3 state only at genuine stage/episode boundaries
            // (World Map, Title, death, stage exit, Bowser defeat), preserving
            // recurrent state and `prev_controls` across door/pipe transitions,
            // halt ticks, and pauses to match training and Inspector playback.
            if self.in_stage && stage_ended {
                self.reset_stage();
            }
            return ControllerButtons::NONE;
        }
        if !self.in_stage {
            self.driver.reset();
            self.prev_controls = Smb3Controls::default();
            self.in_stage = true;
            self.prev_lives = ram[0x0736];
        } else {
            self.prev_lives = self.prev_lives.max(ram[0x0736]);
        }
        if build_smb3_observation_tracked(
            machine,
            self.prev_controls,
            &mut self.room_direction,
            &mut self.observation,
        )
        .is_ok()
        {
            let controls = self.driver.decide_smb3(&self.observation);
            self.prev_controls = controls;
            return smb3_controls_to_nes_buttons(controls);
        }
        ControllerButtons::NONE
    }

    fn apply_frame_for_machine(
        &mut self,
        machine: &NesMachine,
        controllers: &mut [ControllerButtons; 2],
    ) {
        let active_play = is_smb3_gameplay_active(machine);
        if controllers[0] != ControllerButtons::NONE {
            if active_play {
                self.yield_to_human();
            }
            return;
        }
        if self.active {
            controllers[0] = self.next_buttons_from_machine(machine);
        }
    }
}

impl LiveNesBrain {
    fn is_gameplay_active(&self, state: &NesScenarioState) -> bool {
        match self {
            Self::Smb(b) => b.adapter.is_gameplay_active(state.machine()),
            Self::Contra(b) => b.adapter.is_gameplay_active(state.machine()),
            Self::Smb2(b) => b.adapter.is_gameplay_active(state.machine()),
            Self::BubbleBobble(b) => b.adapter.is_gameplay_active(state.machine()),
            Self::Smb3(_) => is_smb3_gameplay_active(state.machine()),
            Self::LifeForce(b) => b.adapter.is_gameplay_active(state.machine()),
        }
    }

    fn apply_frame(&mut self, state: &NesScenarioState, controllers: &mut [ControllerButtons; 2]) {
        let active_play = self.is_gameplay_active(state);
        match self {
            Self::BubbleBobble(b) => {
                // Independent per-seat human takeover so a player can either watch
                // 2P Bot+Bot co-op OR take over P1 Bub and play co-op with Bot Bob!
                for seat in 0..2 {
                    if controllers[seat] != ControllerButtons::NONE && active_play {
                        b.yield_seat_to_human(seat);
                    }
                }
                let bot_btns = b.next_buttons_pair(state);
                for seat in 0..2 {
                    if controllers[seat] == ControllerButtons::NONE && b.active[seat] {
                        controllers[seat] = bot_btns[seat];
                    }
                }
            }
            Self::Smb(b) => {
                if controllers[0] != ControllerButtons::NONE {
                    if active_play {
                        b.yield_to_human();
                    }
                } else if b.active {
                    controllers[0] = b.next_buttons(state);
                }
            }
            Self::Contra(b) => {
                if controllers[0] != ControllerButtons::NONE {
                    if active_play {
                        b.yield_to_human();
                    }
                } else if b.active {
                    controllers[0] = b.next_buttons(state);
                }
            }
            Self::Smb2(b) => {
                if controllers[0] != ControllerButtons::NONE {
                    if active_play {
                        b.yield_to_human();
                    }
                } else if b.active {
                    controllers[0] = b.next_buttons(state);
                }
            }
            Self::Smb3(b) => {
                b.apply_frame_for_machine(state.machine(), controllers);
            }
            Self::LifeForce(b) => {
                b.apply_frame_for_ram(state.machine().bus().ram(), controllers);
            }
        }
    }
}

struct CartridgeRealtimeCore {
    state: NesScenarioState,
    live_brain: Option<LiveNesBrain>,
}

struct SmbCadenceRealtimeCore {
    state: NesScenarioState,
    driver: CadenceDriver,
    compositor: SmbCadenceCompositor,
    control: Arc<NesOverlayControl>,
    seen_resume_epoch: u64,
    human_active: bool,
    last_frame_id: u64,
    last_timing: Option<NativeVideoTiming>,
    audio_scratch: Vec<i16>,
}

impl SmbCadenceRealtimeCore {
    fn try_new(
        state: NesScenarioState,
        cartridge: engine_nes::CartridgeImage,
        control: Arc<NesOverlayControl>,
    ) -> Result<Self, String> {
        let driver = CadenceDriver::try_new(cartridge, CadenceConfig::default())?;
        let mut compositor = SmbCadenceCompositor::new();
        let initial = state.native_video_frame();
        let ov = driver.overlay_snapshot();
        compositor.compose(initial, &ov, control.show_overlay(), false);
        Ok(Self {
            last_frame_id: initial.frame_id,
            last_timing: initial.timing,
            state,
            driver,
            compositor,
            control,
            seen_resume_epoch: 0,
            human_active: false,
            audio_scratch: Vec::new(),
        })
    }
}

impl RealtimeNesCore for SmbCadenceRealtimeCore {
    fn station_state(&mut self) -> Option<&mut NesScenarioState> {
        Some(&mut self.state)
    }

    fn current_frame(&self) -> RealtimeNesFrame<'_> {
        RealtimeNesFrame {
            video: self
                .compositor
                .native_frame(self.last_frame_id, self.last_timing),
            audio_samples: &[],
            frame_ppu_clocks: 0,
        }
    }

    fn advance_frame(&mut self, mut input: FrameInput) -> Result<RealtimeNesFrame<'_>, String> {
        if let Some(error) = self.driver.take_error() {
            return Err(error);
        }
        let resume_epoch = self.control.resume_epoch();
        if resume_epoch != self.seen_resume_epoch {
            self.seen_resume_epoch = resume_epoch;
            self.human_active = false;
            self.driver.resume_from(self.state.machine());
        }

        let st = read_smb_state(self.state.machine());
        if input.controllers[0] != ControllerButtons::NONE {
            if st.is_in_control() && !self.human_active {
                self.human_active = true;
                self.driver.yield_to_human();
            }
        } else if !self.human_active {
            input.controllers[0] = self.driver.next_buttons(self.state.machine());
        }

        let start_ppu_clocks = self.state.machine().ppu().timing().clocks;
        let visible_crop = self.state.native_video_frame().visible_crop;
        let (frame_ppu_clocks, frame_id, timing) = {
            let result = self.state.advance_frame(input)?;
            let frame_ppu_clocks = result.timing.ppu_clocks;
            let emulated_ticks = start_ppu_clocks.wrapping_add(frame_ppu_clocks);
            let frame_id = result.frame_id;
            let input_sequence_id = result.input.sequence_id;
            let pixels = result
                .video
                .ok_or_else(|| "NES realtime worker lost native video output".to_string())?;
            self.audio_scratch.clear();
            self.audio_scratch.extend_from_slice(result.audio_samples);
            let timing = Some(NativeVideoTiming {
                emulated_ticks,
                input_sequence_id,
            });
            let raw_video = NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop,
                pixel_format: NativePixelFormat::Indexed8Rgb565,
                frame_id,
                pixels,
                palette_rgb565: &NES_PALETTE_RGB565,
                timing,
            };
            let mut ov = self.driver.overlay_snapshot();
            if self.human_active {
                ov.world = st.world;
                ov.level = st.level;
                ov.mario_x = st.absolute_x;
                ov.mario_y = st.field_y() as i16;
                ov.active_buttons = input.controllers[0];
            }
            self.compositor.compose(
                raw_video,
                &ov,
                self.control.show_overlay(),
                self.human_active,
            );
            (frame_ppu_clocks, frame_id, timing)
        };
        self.last_frame_id = frame_id;
        self.last_timing = timing;
        Ok(RealtimeNesFrame {
            video: self.compositor.native_frame(frame_id, timing),
            audio_samples: &self.audio_scratch,
            frame_ppu_clocks,
        })
    }
}

/// Standalone SMB1 Neural mode with live Polar Vision radar overlay, human
/// takeover, and F9 hand-back to the neural brain.
struct SmbNeuralRealtimeCore {
    state: NesScenarioState,
    brain: LiveSmbBrain,
    label: String,
    compositor: SmbNeuralCompositor,
    control: Arc<NesOverlayControl>,
    seen_resume_epoch: u64,
    last_frame_id: u64,
    last_timing: Option<NativeVideoTiming>,
    audio_scratch: Vec<i16>,
}

impl SmbNeuralRealtimeCore {
    fn new(
        state: NesScenarioState,
        driver: LiveCreatureDriver,
        control: Arc<NesOverlayControl>,
    ) -> Self {
        let label = driver.label().to_string();
        let brain = LiveSmbBrain::new(driver);
        let mut compositor = SmbNeuralCompositor::new();
        let initial = state.native_video_frame();
        compositor.compose(
            initial,
            &label,
            0,
            0,
            0,
            None,
            ControllerButtons::NONE,
            control.show_overlay(),
            false,
        );
        Self {
            last_frame_id: initial.frame_id,
            last_timing: initial.timing,
            state,
            brain,
            label,
            compositor,
            control,
            seen_resume_epoch: 0,
            audio_scratch: Vec::new(),
        }
    }
}

impl RealtimeNesCore for SmbNeuralRealtimeCore {
    fn station_state(&mut self) -> Option<&mut NesScenarioState> {
        Some(&mut self.state)
    }

    fn current_frame(&self) -> RealtimeNesFrame<'_> {
        RealtimeNesFrame {
            video: self
                .compositor
                .native_frame(self.last_frame_id, self.last_timing),
            audio_samples: &[],
            frame_ppu_clocks: 0,
        }
    }

    fn advance_frame(&mut self, mut input: FrameInput) -> Result<RealtimeNesFrame<'_>, String> {
        let resume_epoch = self.control.resume_epoch();
        if resume_epoch != self.seen_resume_epoch {
            self.seen_resume_epoch = resume_epoch;
            self.brain.active = true;
            self.brain.reset_episode();
        }
        let active_play = self.brain.adapter.is_gameplay_active(self.state.machine());
        if input.controllers[0] != ControllerButtons::NONE {
            if active_play {
                self.brain.yield_to_human();
            }
        } else if self.brain.active {
            input.controllers[0] = self.brain.next_buttons(&self.state);
        }
        let human_active = !self.brain.active;
        let st = read_smb_state(self.state.machine());

        let start_ppu_clocks = self.state.machine().ppu().timing().clocks;
        let visible_crop = self.state.native_video_frame().visible_crop;
        let (frame_ppu_clocks, frame_id, timing) = {
            let result = self.state.advance_frame(input)?;
            let frame_ppu_clocks = result.timing.ppu_clocks;
            let emulated_ticks = start_ppu_clocks.wrapping_add(frame_ppu_clocks);
            let frame_id = result.frame_id;
            let input_sequence_id = result.input.sequence_id;
            let pixels = result
                .video
                .ok_or_else(|| "NES realtime worker lost native video output".to_string())?;
            self.audio_scratch.clear();
            self.audio_scratch.extend_from_slice(result.audio_samples);
            let timing = Some(NativeVideoTiming {
                emulated_ticks,
                input_sequence_id,
            });
            let raw_video = NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop,
                pixel_format: NativePixelFormat::Indexed8Rgb565,
                frame_id,
                pixels,
                palette_rgb565: &NES_PALETTE_RGB565,
                timing,
            };
            let obs = self.brain.in_episode.then_some(&self.brain.observation);
            self.compositor.compose(
                raw_video,
                &self.label,
                st.world,
                st.level,
                st.absolute_x,
                obs,
                input.controllers[0],
                self.control.show_overlay(),
                human_active,
            );
            (frame_ppu_clocks, frame_id, timing)
        };
        self.last_frame_id = frame_id;
        self.last_timing = timing;
        Ok(RealtimeNesFrame {
            video: self.compositor.native_frame(frame_id, timing),
            audio_samples: &self.audio_scratch,
            frame_ppu_clocks,
        })
    }
}

/// Synchronized dual-NES split-screen race: Cadence (left) vs. Neural C3 (right).
struct SmbRaceRealtimeCore {
    cadence_state: NesScenarioState,
    neural_state: NesScenarioState,
    cadence: CadenceDriver,
    neural: LiveSmbBrain,
    compositor: SmbRaceCompositor,
    control: Arc<NesOverlayControl>,
    cadence_stats: RacerStats,
    neural_stats: RacerStats,
    cadence_prev_a: bool,
    neural_prev_a: bool,
    cadence_was_dying: bool,
    neural_was_dying: bool,
    cadence_counted_clear: bool,
    neural_counted_clear: bool,
    race_frames: u64,
    race_started: bool,
    title_frames: u32,
    last_frame_id: u64,
    last_timing: Option<NativeVideoTiming>,
    audio_scratch: Vec<i16>,
}

impl SmbRaceRealtimeCore {
    fn try_new(
        cadence_state: NesScenarioState,
        neural_state: NesScenarioState,
        cartridge: engine_nes::CartridgeImage,
        neural_driver: LiveCreatureDriver,
        control: Arc<NesOverlayControl>,
    ) -> Result<Self, String> {
        let neural_label = neural_driver.label().to_string();
        let cadence = CadenceDriver::try_new(
            cartridge,
            CadenceConfig {
                // Race core pulses Start in lockstep on both machines so start
                // parity is guaranteed identical.
                auto_start_title: false,
                ..CadenceConfig::default()
            },
        )?;
        let neural = LiveSmbBrain::new(neural_driver);
        let cadence_stats = RacerStats {
            label: "Cadence".to_string(),
            ..RacerStats::default()
        };
        let neural_stats = RacerStats {
            label: neural_label,
            ..RacerStats::default()
        };
        let mut compositor = SmbRaceCompositor::new();
        let left = cadence_state.native_video_frame();
        let right = neural_state.native_video_frame();
        compositor.compose(
            left,
            &cadence.overlay_snapshot(),
            &cadence_stats,
            right,
            None,
            &neural_stats,
            0.0,
            control.show_overlay(),
        );
        Ok(Self {
            last_frame_id: left.frame_id,
            last_timing: left.timing,
            cadence_state,
            neural_state,
            cadence,
            neural,
            compositor,
            control,
            cadence_stats,
            neural_stats,
            cadence_prev_a: false,
            neural_prev_a: false,
            cadence_was_dying: false,
            neural_was_dying: false,
            cadence_counted_clear: false,
            neural_counted_clear: false,
            race_frames: 0,
            race_started: false,
            title_frames: 0,
            audio_scratch: Vec::new(),
        })
    }

    fn should_pulse_title_start(game_mode: u8, frame_counter: u64) -> bool {
        // Only press Start on the SMB1 title/attract screen ($0770 == MODE_ATTRACT).
        // Never press Start during Bowser/Toad victory cutscenes (MODE_END_WORLD)
        // or the Game Over screen (MODE_END_GAME).
        game_mode == smb_model::profile::MODE_ATTRACT && frame_counter % 30 == 0
    }

    fn update_racer_stats_from_state(
        st: &smb_model::profile::SmbState,
        buttons: ControllerButtons,
        stats: &mut RacerStats,
        prev_a: &mut bool,
        was_dying: &mut bool,
        counted_clear: &mut bool,
    ) {
        let a_down = buttons.contains(ControllerButtons::A);
        if st.game_mode == smb_model::profile::MODE_END_WORLD {
            // Castle victory cutscene (Bowser axe -> Toad speech -> next World):
            // keep stage state intact so entering the next world banks 1-4's
            // distance cleanly, and count the clear once on cutscene entry.
            if stats.stage_initialized && !*counted_clear {
                *counted_clear = true;
                stats.levels_cleared = stats.levels_cleared.saturating_add(1);
            }
            *prev_a = a_down;
            stats.active_buttons = buttons;
            return;
        }
        if !st.is_playing() {
            // Game Over / title reset returns the racer cleanly to World 1-1.
            stats.stage_initialized = false;
            stats.world = 0;
            stats.level = 0;
            stats.x = 0;
            stats.max_x = 0;
            *was_dying = false;
            *counted_clear = false;
            *prev_a = false;
            stats.active_buttons = buttons;
            return;
        }
        if st.is_in_control() {
            if a_down && !*prev_a {
                stats.jumps = stats.jumps.saturating_add(1);
            }
            if !stats.stage_initialized {
                stats.stage_initialized = true;
                stats.world = st.world;
                stats.level = st.level;
                stats.x = st.absolute_x;
                stats.max_x = st.absolute_x;
            } else if (st.world, st.level) != (stats.world, stats.level) {
                // Bank the completed stage's distance exactly once at the moment
                // control enters the next stage, preventing any flagpole jump/drop.
                if *counted_clear {
                    stats.completed_distance_px = stats
                        .completed_distance_px
                        .saturating_add(u32::from(stats.max_x.max(stats.x)));
                } else {
                    // Castle/warp stage advance without flagpole state 4/5.
                    stats.levels_cleared = stats.levels_cleared.saturating_add(1);
                    stats.completed_distance_px = stats
                        .completed_distance_px
                        .saturating_add(u32::from(stats.max_x.max(stats.x)));
                }
                stats.world = st.world;
                stats.level = st.level;
                stats.x = st.absolute_x;
                stats.max_x = st.absolute_x;
                *counted_clear = false;
            } else {
                stats.x = st.absolute_x;
                stats.max_x = stats.max_x.max(st.absolute_x);
            }
            *was_dying = false;
        } else {
            if st.is_dying() && !*was_dying {
                *was_dying = true;
                stats.deaths = stats.deaths.saturating_add(1);
            }
            if (st.is_on_flagpole() || st.player_state == 0x05) && !*counted_clear {
                *counted_clear = true;
                stats.levels_cleared = stats.levels_cleared.saturating_add(1);
                stats.x = st.absolute_x.max(stats.x);
                stats.max_x = stats.max_x.max(stats.x);
            }
        }
        *prev_a = a_down;
        stats.active_buttons = buttons;
    }

    fn update_racer_stats(
        machine: &NesMachine,
        buttons: ControllerButtons,
        stats: &mut RacerStats,
        prev_a: &mut bool,
        was_dying: &mut bool,
        counted_clear: &mut bool,
    ) {
        let st = read_smb_state(machine);
        Self::update_racer_stats_from_state(&st, buttons, stats, prev_a, was_dying, counted_clear);
    }
}

impl RealtimeNesCore for SmbRaceRealtimeCore {
    fn current_frame(&self) -> RealtimeNesFrame<'_> {
        RealtimeNesFrame {
            video: self
                .compositor
                .native_frame(self.last_frame_id, self.last_timing),
            audio_samples: &[],
            frame_ppu_clocks: 0,
        }
    }

    fn advance_frame(&mut self, input: FrameInput) -> Result<RealtimeNesFrame<'_>, String> {
        if let Some(error) = self.cadence.take_error() {
            return Err(error);
        }
        let cad_st = read_smb_state(self.cadence_state.machine());
        let neu_st = read_smb_state(self.neural_state.machine());

        let (cad_btn, neu_btn) = if cad_st.game_mode == smb_model::profile::MODE_ATTRACT
            && neu_st.game_mode == smb_model::profile::MODE_ATTRACT
        {
            self.title_frames = self.title_frames.saturating_add(1);
            let start = if self.title_frames >= 36
                && Self::should_pulse_title_start(cad_st.game_mode, u64::from(self.title_frames))
            {
                ControllerButtons::START
            } else {
                ControllerButtons::NONE
            };
            (start, start)
        } else {
            if !self.race_started && (cad_st.is_in_control() || neu_st.is_in_control()) {
                self.race_started = true;
            }
            if self.race_started {
                self.race_frames = self.race_frames.saturating_add(1);
            }
            let c_btn =
                if cad_st.is_playing() || cad_st.game_mode == smb_model::profile::MODE_END_WORLD {
                    self.cadence.next_buttons(self.cadence_state.machine())
                } else if Self::should_pulse_title_start(cad_st.game_mode, self.race_frames) {
                    ControllerButtons::START
                } else {
                    ControllerButtons::NONE
                };
            let n_btn = if neu_st.is_playing() {
                self.neural.next_buttons(&self.neural_state)
            } else if Self::should_pulse_title_start(neu_st.game_mode, self.race_frames) {
                ControllerButtons::START
            } else {
                ControllerButtons::NONE
            };
            (c_btn, n_btn)
        };

        let cad_input = FrameInput::new(input.sequence_id, [cad_btn, ControllerButtons::NONE]);
        let neu_input = FrameInput::new(input.sequence_id, [neu_btn, ControllerButtons::NONE]);

        let start_ppu_clocks = self.cadence_state.machine().ppu().timing().clocks;
        let cad_crop = self.cadence_state.native_video_frame().visible_crop;
        let neu_crop = self.neural_state.native_video_frame().visible_crop;
        let (frame_ppu_clocks, frame_id, timing) = {
            let cad_res = self.cadence_state.advance_frame(cad_input)?;
            let neu_res = self.neural_state.advance_frame(neu_input)?;
            let frame_ppu_clocks = cad_res.timing.ppu_clocks;
            let emulated_ticks = start_ppu_clocks.wrapping_add(frame_ppu_clocks);
            let frame_id = cad_res.frame_id;
            let input_sequence_id = cad_res.input.sequence_id;
            let cad_pixels = cad_res
                .video
                .ok_or_else(|| "Cadence race emulator lost native video output".to_string())?;
            let neu_pixels = neu_res
                .video
                .ok_or_else(|| "Neural race emulator lost native video output".to_string())?;
            self.audio_scratch.clear();
            self.audio_scratch.extend_from_slice(cad_res.audio_samples);
            let timing = Some(NativeVideoTiming {
                emulated_ticks,
                input_sequence_id,
            });
            let cad_frame = NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop: cad_crop,
                pixel_format: NativePixelFormat::Indexed8Rgb565,
                frame_id,
                pixels: cad_pixels,
                palette_rgb565: &NES_PALETTE_RGB565,
                timing,
            };
            let neu_frame = NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop: neu_crop,
                pixel_format: NativePixelFormat::Indexed8Rgb565,
                frame_id: neu_res.frame_id,
                pixels: neu_pixels,
                palette_rgb565: &NES_PALETTE_RGB565,
                timing: None,
            };
            let cad_ov = self.cadence.overlay_snapshot();
            let neu_obs = self.neural.in_episode.then_some(&self.neural.observation);
            let elapsed_secs = self.race_frames as f32 / 60.0988;
            self.compositor.compose(
                cad_frame,
                &cad_ov,
                &self.cadence_stats,
                neu_frame,
                neu_obs,
                &self.neural_stats,
                elapsed_secs,
                self.control.show_overlay(),
            );
            (frame_ppu_clocks, frame_id, timing)
        };

        Self::update_racer_stats(
            self.cadence_state.machine(),
            cad_btn,
            &mut self.cadence_stats,
            &mut self.cadence_prev_a,
            &mut self.cadence_was_dying,
            &mut self.cadence_counted_clear,
        );
        Self::update_racer_stats(
            self.neural_state.machine(),
            neu_btn,
            &mut self.neural_stats,
            &mut self.neural_prev_a,
            &mut self.neural_was_dying,
            &mut self.neural_counted_clear,
        );
        self.last_frame_id = frame_id;
        self.last_timing = timing;

        Ok(RealtimeNesFrame {
            video: self.compositor.native_frame(frame_id, timing),
            audio_samples: &self.audio_scratch,
            frame_ppu_clocks,
        })
    }
}

fn fallback_untrained_smb_driver() -> LiveCreatureDriver {
    let genome = Arc::new(C3Genome::random_for_binding(1, 0, BrainBinding::creature()));
    LiveCreatureDriver::from_genome(
        "untrained-smb",
        "Untrained (Inspector)",
        genome,
        BodyProfile::nes_smb(),
    )
    .expect("SMB fallback genome matches SMB body profile")
}

fn create(
    _seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let ScenarioAsset::NesRom(asset) = asset else {
        return Err(ScenarioCreateError::MissingAsset {
            name: REGISTRATION.id,
            asset: "a selected .nes cartridge in the ROM library".into(),
        });
    };

    let audio_device = create_audio_output();
    let is_smb1 = is_smb1_cartridge(&asset.image, Some(&asset.display_name));
    let is_verified_cadence_smb = asset.image.identity() == smb_model::cartridge::SMB_IDENTITY;
    if is_smb1 {
        let effective_mode = env_nes_smb_mode_override().unwrap_or(settings.nes.smb_player_mode);
        let overlay_control = NesOverlayControl::new(settings.nes.smb_ai_overlay);
        match effective_mode {
            NesSmbPlayerMode::Cadence => {
                if !is_verified_cadence_smb {
                    return Err(ScenarioCreateError::UnsupportedCartridge {
                        name: REGISTRATION.id,
                        detail: format!(
                            "Cadence requires the verified {} cartridge; switch SMB1 Player to Human for other ROMs.",
                            smb_model::cartridge::SMB_NAME
                        ),
                    });
                }
                let mut config = NesScenarioConfig::new(asset.image.clone());
                config.audio = if audio_device.is_some() {
                    AudioOutput::Enabled
                } else {
                    AudioOutput::Disabled
                };
                let state =
                    NesScenarioState::try_new(config).map_err(|error| map_error(asset, error))?;
                let core = SmbCadenceRealtimeCore::try_new(
                    state,
                    asset.image.clone(),
                    Arc::clone(&overlay_control),
                )
                .map_err(|detail| ScenarioCreateError::RuntimeInitialization {
                    name: REGISTRATION.id,
                    detail,
                })?;
                tracing::info!(
                    cartridge = %asset.display_name,
                    mode = "cadence",
                    overlay = settings.nes.smb_ai_overlay,
                    "loaded SMB1 cartridge in live Cadence mode."
                );
                return spawn_native_nes_client_with_control(
                    &REGISTRATION,
                    core,
                    audio_device,
                    settings,
                    Some(overlay_control),
                );
            }
            NesSmbPlayerMode::RaceCadenceVsNeural => {
                if !is_verified_cadence_smb {
                    return Err(ScenarioCreateError::UnsupportedCartridge {
                        name: REGISTRATION.id,
                        detail: format!(
                            "Cadence vs Neural Race requires the verified {} cartridge; switch SMB1 Player to Human for other ROMs.",
                            smb_model::cartridge::SMB_NAME
                        ),
                    });
                }
                let mut cad_cfg = NesScenarioConfig::new(asset.image.clone());
                cad_cfg.audio = if audio_device.is_some() {
                    AudioOutput::Enabled
                } else {
                    AudioOutput::Disabled
                };
                let mut neu_cfg = NesScenarioConfig::new(asset.image.clone());
                neu_cfg.audio = AudioOutput::Disabled;
                let cad_state =
                    NesScenarioState::try_new(cad_cfg).map_err(|error| map_error(asset, error))?;
                let neu_state =
                    NesScenarioState::try_new(neu_cfg).map_err(|error| map_error(asset, error))?;
                let neural_driver =
                    resolve_smb_neural_driver(settings.creature_brains.nes_brain.as_deref())
                        .unwrap_or_else(fallback_untrained_smb_driver);
                tracing::info!(
                    cartridge = %asset.display_name,
                    mode = "race-cadence-vs-neural",
                    neural_brain = neural_driver.label(),
                    overlay = settings.nes.smb_ai_overlay,
                    "loaded SMB1 cartridge in synchronized Cadence vs. Neural Race mode."
                );
                let core = SmbRaceRealtimeCore::try_new(
                    cad_state,
                    neu_state,
                    asset.image.clone(),
                    neural_driver,
                    Arc::clone(&overlay_control),
                )
                .map_err(|detail| ScenarioCreateError::RuntimeInitialization {
                    name: REGISTRATION.id,
                    detail,
                })?;
                return spawn_native_nes_client_with_control(
                    &REGISTRATION,
                    core,
                    audio_device,
                    settings,
                    Some(overlay_control),
                );
            }
            NesSmbPlayerMode::Neural => {
                let Some(driver) =
                    resolve_smb_neural_driver(settings.creature_brains.nes_brain.as_deref())
                else {
                    return Err(ScenarioCreateError::RuntimeInitialization {
                        name: REGISTRATION.id,
                        detail: "No saved SMB1 neural brain found. Save a champion in Training Inspector or set SPACEWARS_NES_BRAIN, or switch SMB1 Player to Human or Cadence.".to_string(),
                    });
                };
                let mut config = NesScenarioConfig::new(asset.image.clone());
                config.audio = if audio_device.is_some() {
                    AudioOutput::Enabled
                } else {
                    AudioOutput::Disabled
                };
                let state =
                    NesScenarioState::try_new(config).map_err(|error| map_error(asset, error))?;
                tracing::info!(
                    cartridge = %asset.display_name,
                    mode = "neural",
                    neural_brain = driver.label(),
                    overlay = settings.nes.smb_ai_overlay,
                    "loaded SMB1 cartridge in live Neural mode."
                );
                let core = SmbNeuralRealtimeCore::new(state, driver, Arc::clone(&overlay_control));
                return spawn_native_nes_client_with_control(
                    &REGISTRATION,
                    core,
                    audio_device,
                    settings,
                    Some(overlay_control),
                );
            }
            NesSmbPlayerMode::Human => {}
        }
    }

    let mut config = NesScenarioConfig::new(asset.image.clone());
    config.audio = if audio_device.is_some() {
        AudioOutput::Enabled
    } else {
        AudioOutput::Disabled
    };
    let state = NesScenarioState::try_new(config).map_err(|error| map_error(asset, error))?;
    let live_brain = if is_smb1 {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_smb(),
        )
        .map(|d| LiveNesBrain::Smb(LiveSmbBrain::new(d)))
    } else if is_contra_cartridge(&asset.image, Some(&asset.display_name)) {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_contra(),
        )
        .map(|d| LiveNesBrain::Contra(LiveContraBrain::new(d)))
    } else if is_smb2_cartridge(&asset.image, Some(&asset.display_name)) {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_smb2(),
        )
        .map(|d| LiveNesBrain::Smb2(LiveSmb2Brain::new(d)))
    } else if is_bubble_bobble_cartridge(&asset.image, Some(&asset.display_name)) {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_bubble_bobble(),
        )
        .map(|d| LiveNesBrain::BubbleBobble(LiveBubbleBobbleBrain::new(d)))
    } else if is_smb3_cartridge(&asset.image, Some(&asset.display_name)) {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_smb3(),
        )
        .map(|d| LiveNesBrain::Smb3(LiveSmb3Brain::new(d)))
    } else if is_life_force_cartridge(&asset.image, Some(&asset.display_name)) {
        resolve_live_driver(
            settings.creature_brains.nes_brain.as_deref(),
            ENV_NES_BRAIN,
            BodyProfile::nes_life_force(),
        )
        .map(|d| LiveNesBrain::LifeForce(LiveLifeForceBrain::new(d)))
    } else {
        None
    };
    tracing::info!(
        cartridge = %asset.display_name,
        path = %asset.source_path.display(),
        sha256 = %asset.digest,
        live_brain = live_brain.is_some(),
        "loaded user NES cartridge."
    );
    spawn_native_nes_client(
        &REGISTRATION,
        CartridgeRealtimeCore { state, live_brain },
        audio_device,
        settings,
    )
}

pub(super) fn spawn_native_nes_client(
    registration: &'static ScenarioRegistration,
    core: impl RealtimeNesCore,
    audio_device: Option<CpalAudioOutput>,
    settings: &Settings,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    spawn_native_nes_client_with_control(registration, core, audio_device, settings, None)
}

fn spawn_native_nes_client_with_control(
    registration: &'static ScenarioRegistration,
    core: impl RealtimeNesCore,
    audio_device: Option<CpalAudioOutput>,
    settings: &Settings,
    overlay_control: Option<Arc<NesOverlayControl>>,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    // Install output preferences before the worker can emit its first sample.
    if let Some(audio) = &audio_device {
        let settings = settings.audio.normalized();
        audio.endpoint().set_volume(settings.master_volume);
        audio.endpoint().set_muted(settings.muted);
    }
    let runtime = match audio_device {
        Some(audio) => NesRealtimeRuntime::spawn_with_audio(core, audio),
        None => NesRealtimeRuntime::spawn(core),
    }
    .map_err(|error| map_realtime_start_error(registration.id, error))?;
    Ok(Box::new(NativeNesClientScenario {
        registration,
        runtime,
        overlay_control,
        prev_overlay_key: Cell::new(false),
        prev_resume_key: Cell::new(false),
    }))
}

#[cfg(test)]
pub(super) fn create_audio_output() -> Option<CpalAudioOutput> {
    None
}

#[cfg(not(test))]
pub(super) fn create_audio_output() -> Option<CpalAudioOutput> {
    match CpalAudioOutput::try_default() {
        Ok(audio) => {
            tracing::info!(output = %audio.describe(), "initialized NES audio output.");
            Some(audio)
        }
        Err(error) => {
            tracing::warn!(%error, "NES audio is unavailable; continuing with silent emulation.");
            None
        }
    }
}

fn map_realtime_start_error(name: &'static str, error: RealtimeStartError) -> ScenarioCreateError {
    ScenarioCreateError::RuntimeInitialization {
        name,
        detail: error.to_string(),
    }
}

fn map_error(asset: &crate::nes_roms::NesRomAsset, error: NesScenarioError) -> ScenarioCreateError {
    match error {
        NesScenarioError::Cartridge(error) => ScenarioCreateError::UnsupportedCartridge {
            name: REGISTRATION.id,
            detail: error.to_string(),
        },
        NesScenarioError::InvalidVisibleCrop(_) | NesScenarioError::Runtime(_) => {
            ScenarioCreateError::RuntimeInitialization {
                name: REGISTRATION.id,
                detail: format!("{}: {error}", asset.display_name),
            }
        }
    }
}

impl ClientScenario for NativeNesClientScenario {
    fn nes_runtime(&self) -> Option<&NesRealtimeRuntime> {
        Some(&self.runtime)
    }

    fn registration(&self) -> &'static ScenarioRegistration {
        self.registration
    }

    fn tick_model(&self) -> TickModel {
        TickModel::EmulatorClock
    }

    fn step(&mut self, _actions: &[Action], _dt: Duration) -> StepResult {
        StepResult::default()
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        if let Some(control) = &self.overlay_control {
            let v_down = input.is_pressed(GameKey::TerrainView);
            if v_down && !self.prev_overlay_key.get() {
                control.toggle_overlay();
            }
            self.prev_overlay_key.set(v_down);

            let f9_down = input.is_pressed(GameKey::NesAiResume);
            if f9_down && !self.prev_resume_key.get() {
                control.request_resume_ai();
            }
            self.prev_resume_key.set(f9_down);
        }
        vec![NesAction::set_controllers([
            input.nes_controller_buttons(0),
            input.nes_controller_buttons(1),
        ])]
    }

    fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
        Vec::new()
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn realtime_video_consumer(&self) -> Option<RealtimeVideoConsumer> {
        Some(self.runtime.video_consumer())
    }

    fn publish_realtime_actions(&self, actions: &[Action], observed_at: Instant) {
        let controllers = actions
            .iter()
            .filter_map(NesAction::decode)
            .next_back()
            .unwrap_or_default();
        self.runtime.publish_input(controllers, observed_at);
    }

    fn set_realtime_paused(&self, paused: bool) {
        self.runtime.set_paused(paused);
    }

    fn set_audio_settings(&self, settings: engine_common::AudioSettings) {
        let settings = settings.normalized();
        self.runtime.set_audio_volume(settings.master_volume);
        self.runtime.set_audio_muted(settings.muted);
    }

    fn release_realtime_audio(&mut self) -> bool {
        self.runtime.release_audio_device()
    }

    fn reattach_realtime_audio(&mut self) {
        self.runtime.reattach_audio_device();
    }

    fn shutdown_realtime(&mut self) {
        self.runtime.stop_and_join();
    }

    fn record_realtime_displayed_loop_iteration(&self) {
        self.runtime.record_displayed_loop_iteration();
    }

    fn realtime_telemetry(&self) -> Option<RealtimeTelemetry> {
        Some(self.runtime.telemetry())
    }

    fn runtime_error(&self) -> Option<String> {
        self.runtime.runtime_error()
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl RealtimeNesCore for CartridgeRealtimeCore {
    fn station_state(&mut self) -> Option<&mut NesScenarioState> {
        Some(&mut self.state)
    }

    fn current_frame(&self) -> RealtimeNesFrame<'_> {
        RealtimeNesFrame {
            video: self.state.native_video_frame(),
            audio_samples: &[],
            frame_ppu_clocks: 0,
        }
    }

    fn advance_frame(&mut self, mut input: FrameInput) -> Result<RealtimeNesFrame<'_>, String> {
        if let Some(brain) = &mut self.live_brain {
            brain.apply_frame(&self.state, &mut input.controllers);
        }
        let start_ppu_clocks = self.state.machine().ppu().timing().clocks;
        let visible_crop = self.state.native_video_frame().visible_crop;
        let result = self.state.advance_frame(input)?;
        let frame_ppu_clocks = result.timing.ppu_clocks;
        let emulated_ticks = start_ppu_clocks.wrapping_add(frame_ppu_clocks);
        let frame_id = result.frame_id;
        let input_sequence_id = result.input.sequence_id;
        let pixels = result
            .video
            .ok_or_else(|| "NES realtime worker lost native video output".to_string())?;
        Ok(RealtimeNesFrame {
            video: NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop,
                pixel_format: NativePixelFormat::Indexed8Rgb565,
                frame_id,
                pixels,
                palette_rgb565: &NES_PALETTE_RGB565,
                timing: Some(NativeVideoTiming {
                    emulated_ticks,
                    input_sequence_id,
                }),
            },
            audio_samples: result.audio_samples,
            frame_ppu_clocks,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use engine_nes::{ControllerButtons, test_rom::NromBuilder};

    use super::*;
    use crate::input::{GamepadInput, GamepadSeatInput};
    fn test_asset() -> ScenarioAsset {
        let bytes = NromBuilder::new_16k().build();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.nes");
        std::fs::write(&path, &bytes).unwrap();
        ScenarioAsset::NesRom(crate::nes_roms::load_path(&path).unwrap())
    }

    #[test]
    fn generic_client_maps_stick_and_dpad_seats() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                left_stick_x: -1.0,
                south: true,
                ..GamepadSeatInput::default()
            },
        );
        gamepads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                east: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(gamepads);
        let asset = test_asset();
        let scenario = create(
            0,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &asset,
        )
        .unwrap();

        let actions = scenario.map_input(&mut input, false);
        assert_eq!(
            NesAction::decode(&actions[0]),
            Some([
                ControllerButtons::LEFT | ControllerButtons::B,
                ControllerButtons::RIGHT | ControllerButtons::A,
            ])
        );
    }

    #[test]
    fn generic_client_requires_an_explicit_cartridge_asset() {
        let error = match create(
            0,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        ) {
            Ok(_) => panic!("NES library must not start without a cartridge"),
            Err(error) => error,
        };
        assert!(matches!(error, ScenarioCreateError::MissingAsset { .. }));
    }

    #[test]
    fn shared_nes_adapter_changes_audio_while_paused_without_changing_emulation() {
        let image = engine_nes::CartridgeImage::parse(&NromBuilder::new_16k().build()).unwrap();
        let state = NesScenarioState::try_new(NesScenarioConfig::new(image)).unwrap();
        let endpoint = crate::nes_audio::RealtimeAudioEndpoint::new(1);
        let runtime = NesRealtimeRuntime::spawn_with_audio_endpoint(
            CartridgeRealtimeCore {
                state,
                live_brain: None,
            },
            endpoint.clone(),
        )
        .unwrap();
        let mut scenario = NativeNesClientScenario {
            registration: &REGISTRATION,
            runtime,
            overlay_control: None,
            prev_overlay_key: Cell::new(false),
            prev_resume_key: Cell::new(false),
        };
        scenario.set_realtime_paused(true);
        let before = scenario.runtime.telemetry().emulated_frames;
        let audio = engine_common::AudioSettings {
            master_volume: 0.25,
            muted: true,
        };
        scenario.set_audio_settings(audio);
        assert!(endpoint.telemetry().muted);
        assert!(!endpoint.telemetry().active);
        assert_eq!(scenario.runtime.telemetry().emulated_frames, before);
        scenario.set_realtime_paused(false);
        assert!(endpoint.telemetry().muted);
        scenario.set_audio_settings(engine_common::AudioSettings {
            muted: false,
            ..audio
        });
        assert!(!endpoint.telemetry().muted);
        scenario.shutdown_realtime();
    }

    #[test]
    fn bubble_bobble_live_brain_supports_independent_per_seat_human_takeover() {
        use engine_common::brain_controls::BrainBinding;
        use spacewars_ai::c3::C3Genome;
        use std::sync::Arc;

        let genome = Arc::new(C3Genome::random_for_binding(
            19,
            0,
            BrainBinding::bubble_bobble(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "bb-test",
            "BB Test",
            genome,
            BodyProfile::nes_bubble_bobble(),
        )
        .unwrap();
        let mut brain = LiveBubbleBobbleBrain::new(driver);
        assert_eq!(brain.active, [true, true]);

        // Human grabs P1 Bub -> P1 yields to human while P2 Bob remains bot-controlled!
        brain.yield_seat_to_human(0);
        assert_eq!(brain.active, [false, true]);

        // Human also grabs P2 Bob -> both seats manual.
        brain.yield_seat_to_human(1);
        assert_eq!(brain.active, [false, false]);
    }

    #[test]
    fn bubble_bobble_live_brain_stays_silent_across_multi_frame_death_animation() {
        use engine_common::brain_controls::BrainBinding;
        use spacewars_ai::c3::C3Genome;
        use std::sync::Arc;

        let genome = Arc::new(C3Genome::random_for_binding(
            23,
            0,
            BrainBinding::bubble_bobble(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "bb-n3",
            "BB N3",
            genome,
            BodyProfile::nes_bubble_bobble(),
        )
        .unwrap();
        let mut brain = LiveBubbleBobbleBrain::new(driver);
        brain.yield_seat_to_human(0); // Human P1 + Bot P2 co-op

        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(1);
        ram[0x0012] = 1;
        ram[0x0013] = 1;
        ram[0x0014] = 1;
        ram[0x0401] = 1;
        ram[0x002e] = 3; // P1 alive
        ram[0x0042] = 3; // P2 alive
        ram[0x0200] = 192;
        ram[0x0203] = 48;
        ram[0x0208] = 192;
        ram[0x020b] = 180;
        ram[0x0068] = 1;
        ram[0x0210] = 160;
        ram[0x0213] = 128;

        // Complete handover frames so P2 enters active episode.
        for _ in 0..=engine_agent::nes_training::bubble_bobble::HANDOVER_FRAMES {
            let _ = brain.next_buttons_pair_from_ram(&ram);
        }
        assert!(brain.in_episode[1], "P2 bot should enter episode");

        // Trigger P2 death animation ($0045 = 0x80) while lives are still 3.
        ram[0x0045] = 0x80;
        for frame in 0..5 {
            let btns = brain.next_buttons_pair_from_ram(&ram);
            assert_eq!(
                btns[1],
                ControllerButtons::NONE,
                "N3: P2 must stay silent on dying frame {frame}"
            );
            assert!(
                !brain.in_episode[1],
                "N3: P2 must not re-enter episode while dying flag is set (frame {frame})"
            );
        }

        // Death animation finishes ($0045 = 0x00, lives = 2) -> P2 resumes cleanly.
        ram[0x0045] = 0x00;
        ram[0x0042] = 2;
        let _ = brain.next_buttons_pair_from_ram(&ram);
        assert!(
            brain.in_episode[1],
            "P2 must resume once death animation ends"
        );
    }

    #[test]
    fn smb3_live_brain_preserves_state_across_interruptions_and_supports_takeover() {
        use engine_common::brain_controls::BrainBinding;
        use engine_nes::{AudioOutput, CartridgeImage, MachineConfig, NesMachine, VideoOutput};
        use spacewars_ai::c3::C3Genome;
        use std::sync::Arc;

        // Build a minimal valid iNES Mapper 4 (MMC3) ROM with PRG-RAM enabled so
        // NesMachine exposes both RAM ($0000..$07FF) and 8 KiB PRG-RAM ($6000..$7FFF).
        let mut ines = vec![0_u8; 16 + 32 * 1024 + 8 * 1024];
        ines[0..4].copy_from_slice(b"NES\x1a");
        ines[4] = 2; // 32 KiB PRG-ROM
        ines[5] = 1; // 8 KiB CHR-ROM
        ines[6] = 0x42; // Mapper 4 low nibble + battery-backed PRG-RAM
        let cart = CartridgeImage::parse(&ines).unwrap();
        let mut machine = NesMachine::power_on(
            cart,
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );

        let genome = Arc::new(C3Genome::random_for_binding(73, 0, BrainBinding::smb3()));
        let live_driver = LiveCreatureDriver::from_genome(
            "smb3-live",
            "SMB3 Live",
            Arc::clone(&genome),
            BodyProfile::nes_smb3(),
        )
        .unwrap();
        let mut ref_driver = LiveCreatureDriver::from_genome(
            "smb3-ref",
            "SMB3 Ref",
            Arc::clone(&genome),
            BodyProfile::nes_smb3(),
        )
        .unwrap();

        let mut brain = LiveSmb3Brain::new(live_driver);

        // 1. On World Map ($070A == 0), human presses directions/A to pick a stage:
        //    brain must stay silent AND preserve ownership (`active == true`).
        {
            let ram = machine.bus_mut().ram_mut();
            ram[0x070a] = 0; // World Map
            ram[0x0100] = 0xc0;
            ram[0x0729] = 0x0d;
        }
        let mut map_ctrls = [
            ControllerButtons::RIGHT | ControllerButtons::A,
            ControllerButtons::NONE,
        ];
        brain.apply_frame_for_machine(&machine, &mut map_ctrls);
        assert_eq!(
            map_ctrls[0],
            ControllerButtons::RIGHT | ControllerButtons::A
        );
        assert!(
            brain.active,
            "Q2: World Map input must preserve SMB3 brain ownership"
        );

        // 2. Enter active gameplay ($070A=1, $0100=0xC0, $00EB=0x18).
        {
            let ram = machine.bus_mut().ram_mut();
            ram[0x070a] = 1;
            ram[0x0100] = 0xc0;
            ram[0x00eb] = 0x18;
            ram[0x0090] = 48;
            ram[0x0087] = 1;
            ram[0x00a2] = 128;
            ram[0x0736] = 4;
        }
        let mut ref_obs = CreatureObservation::default();
        let mut ref_prev = Smb3Controls::default();
        let mut ref_dir = Smb3RoomDirection::default();
        for step in 0..4 {
            machine.bus_mut().ram_mut()[0x0090] = 48 + step * 6;
            build_smb3_observation_tracked(&machine, ref_prev, &mut ref_dir, &mut ref_obs).unwrap();
            let expected = ref_driver.decide_smb3(&ref_obs);
            ref_prev = expected;

            let mut ctrls = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_machine(&machine, &mut ctrls);
            assert_eq!(
                ctrls[0],
                smb3_controls_to_nes_buttons(expected),
                "pre-door tick {step} must match reference driver"
            );
        }

        // 3. B6: Temporary door/pipe junction interruption ($03DE = 3) for 6 frames:
        //    live brain must emit NONE without resetting recurrent state or prev_controls!
        machine.bus_mut().ram_mut()[0x03de] = 3;
        for _ in 0..6 {
            let mut ctrls = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_machine(&machine, &mut ctrls);
            assert_eq!(ctrls[0], ControllerButtons::NONE);
        }

        // Resume active gameplay ($03DE = 0): next decision MUST match reference driver
        // whose recurrent state was never reset across the door transition!
        machine.bus_mut().ram_mut()[0x03de] = 0;
        machine.bus_mut().ram_mut()[0x0090] = 96;
        build_smb3_observation_tracked(&machine, ref_prev, &mut ref_dir, &mut ref_obs).unwrap();
        let expected_post_door = ref_driver.decide_smb3(&ref_obs);
        let mut post_ctrls = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_machine(&machine, &mut post_ctrls);
        assert_eq!(
            post_ctrls[0],
            smb3_controls_to_nes_buttons(expected_post_door),
            "B6: post-door decision must match training/playback without recurrent-state reset"
        );

        // 4. Q2: Active P1 human input immediately yields control and stays disabled on
        //    subsequent released frames!
        let mut human_ctrls = [ControllerButtons::LEFT, ControllerButtons::NONE];
        brain.apply_frame_for_machine(&machine, &mut human_ctrls);
        assert_eq!(human_ctrls[0], ControllerButtons::LEFT);
        assert!(
            !brain.active,
            "Q2: active gameplay input must yield SMB3 brain to human"
        );
        let mut released_ctrls = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_machine(&machine, &mut released_ctrls);
        assert_eq!(
            released_ctrls[0],
            ControllerButtons::NONE,
            "Q2: brain must stay disabled on released frames after human takeover"
        );
    }

    #[test]
    fn life_force_live_brain_preserves_state_across_interruptions_and_supports_per_seat_takeover() {
        use engine_common::brain_controls::BrainBinding;
        use spacewars_ai::c3::C3Genome;
        use std::sync::Arc;

        let genome = Arc::new(C3Genome::random_for_binding(
            89,
            0,
            BrainBinding::life_force(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "lf-live",
            "LF Live",
            Arc::clone(&genome),
            BodyProfile::nes_life_force(),
        )
        .unwrap();
        let mut ref_driver = LiveCreatureDriver::from_genome(
            "lf-ref",
            "LF Ref",
            Arc::clone(&genome),
            BodyProfile::nes_life_force(),
        )
        .unwrap();
        let mut ref_adapter = LifeForceAdapter::live_for_play(true);
        let mut brain = LiveLifeForceBrain::new(driver);

        // 1. On Title Screen ($18 == 1), human presses SELECT/START: brain must keep ownership.
        let mut ram = [0_u8; 2048];
        ram[0x0018] = 1;
        let mut title_ctrls = [ControllerButtons::START, ControllerButtons::NONE];
        brain.apply_frame_for_ram(&ram, &mut title_ctrls);
        assert_eq!(brain.active, [true, true]);

        // 2. Active 2P gameplay ($18=5, $2C=3, $1D=1, $70=3, $71=3).
        ram[0x0018] = 5;
        ram[0x002c] = 3;
        ram[0x001d] = 1;
        ram[0x0070] = 3;
        ram[0x0071] = 3;
        ram[0x0034] = 2;
        ram[0x0035] = 2;
        ram[0x0350] = 64;
        ram[0x032f] = 100;
        ram[0x0351] = 64;
        ram[0x0330] = 140;

        let mut ref_obs = CreatureObservation::default();
        let mut ref_prev = LifeForceControls::default();
        for step in 0..4_u64 {
            ram[0x0350] = 64 + (step as u8) * 4;
            ref_adapter.update_live_velocities(&ram);
            ref_adapter.sync_live_stage_from_ram(&ram);
            ref_adapter
                .encode_ram_into(&ram, 0, step, ref_prev, &mut ref_obs)
                .unwrap();
            let expected = ref_driver.decide_life_force(&ref_obs);
            ref_prev = expected;

            let mut ctrls = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_ram(&ram, &mut ctrls);
            assert_eq!(
                ctrls[0],
                lf_controls_to_nes_buttons(expected),
                "pre-pause tick {step} must match reference driver"
            );
        }

        // 3. Pause ($24 = 1) + Stage Clear fly-out ($4E = 1) must stay silent WITHOUT resetting
        //    recurrent C3State or prev_controls!
        ram[0x0024] = 1;
        for _ in 0..3 {
            let mut ctrls = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_ram(&ram, &mut ctrls);
            assert_eq!(ctrls, [ControllerButtons::NONE; 2]);
        }
        ram[0x0024] = 0;
        ram[0x004e] = 1;
        for _ in 0..3 {
            let mut ctrls = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_ram(&ram, &mut ctrls);
            assert_eq!(ctrls, [ControllerButtons::NONE; 2]);
        }
        ram[0x004e] = 0;

        // Resume play: P1 decision must match reference driver whose state was preserved!
        ram[0x0350] = 84;
        ref_adapter.update_live_velocities(&ram);
        ref_adapter.sync_live_stage_from_ram(&ram);
        ref_adapter
            .encode_ram_into(&ram, 0, 4, ref_prev, &mut ref_obs)
            .unwrap();
        let expected_post = ref_driver.decide_life_force(&ref_obs);
        let mut post_ctrls = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_ram(&ram, &mut post_ctrls);
        assert_eq!(
            post_ctrls[0],
            lf_controls_to_nes_buttons(expected_post),
            "post-pause decision must match training/playback without recurrent-state reset"
        );

        // 4. Independent per-seat human takeover: P1 presses RIGHT -> P1 yields permanently
        //    (stays manual on released frames), while P2 Lord British remains bot-controlled!
        let mut human_p1 = [ControllerButtons::RIGHT, ControllerButtons::NONE];
        brain.apply_frame_for_ram(&ram, &mut human_p1);
        assert_eq!(human_p1[0], ControllerButtons::RIGHT);
        assert_eq!(brain.active, [false, true]);
        let mut released = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_ram(&ram, &mut released);
        assert_eq!(released[0], ControllerButtons::NONE);
        assert!(brain.in_episode[1], "P2 bot must continue flying co-op");

        // 5. B3: Stage 1 -> Stage 2 transition with staggered co-op fly-in (human P1 cuts fly-in
        //    early so $70 == 3 while Bot P2 is still flying in with $71 == 2):
        //    Bot P2 MUST preserve its recurrent C3State and prev_controls, emit NONE during
        //    fly-in, and NOT reset seat 1; only a genuine death ($71 == 4) resets seat 1!
        let mut p2_ref_driver = brain.drivers[1].clone();
        let p2_saved_prev = brain.prev_controls[1];
        // Stage clear fly-out ($4E = 1, $70/$71 = 7) -> stage 2 init ($2C = 0, $30 = 1, $40 = 1)
        ram[0x004e] = 1;
        ram[0x0070] = 7;
        ram[0x0071] = 7;
        for _ in 0..3 {
            let mut c = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_ram(&ram, &mut c);
            assert_eq!(c, [ControllerButtons::NONE; 2]);
            assert!(brain.in_episode[1], "B3: clear fly-out must not reset P2");
        }
        ram[0x004e] = 0;
        ram[0x002c] = 0;
        ram[0x0030] = 1; // Stage 2 (vertical)
        ram[0x0040] = 1;
        ram[0x0070] = 2;
        ram[0x0071] = 2;
        for _ in 0..3 {
            let mut c = [ControllerButtons::NONE; 2];
            brain.apply_frame_for_ram(&ram, &mut c);
            assert_eq!(c, [ControllerButtons::NONE; 2]);
            assert!(brain.in_episode[1], "B3: stage load must not reset P2");
        }
        // Staggered entry: human P1 breaks fly-in early ($70=3), Bot P2 still flying in ($71=2).
        ram[0x002c] = 3;
        ram[0x0070] = 3;
        ram[0x0071] = 2;
        ram[0x0350] = 104;
        ram[0x032f] = 180;
        ram[0x0351] = 152;
        ram[0x0330] = 200;
        for _ in 0..5 {
            let mut c = [ControllerButtons::RIGHT, ControllerButtons::NONE];
            brain.apply_frame_for_ram(&ram, &mut c);
            assert_eq!(c[0], ControllerButtons::RIGHT);
            assert_eq!(
                c[1],
                ControllerButtons::NONE,
                "B3: flying-in P2 must emit NONE"
            );
            assert!(
                brain.in_episode[1],
                "B3: staggered fly-in ($70=3,$71=2) must NEVER reset surviving Bot P2"
            );
            assert_eq!(brain.prev_controls[1], p2_saved_prev);
        }
        // P2 finishes fly-in ($71=3): must match the unbroken reference driver!
        ram[0x0071] = 3;
        ram[0x0351] = 152;
        ram[0x0330] = 160;
        let mut p2_obs = CreatureObservation::default();
        // Sync a reference adapter to match live velocity update (zero velocity on first active frame).
        let mut p2_ref_adapter = LifeForceAdapter::live_for_play(true);
        p2_ref_adapter.update_live_velocities(&ram);
        p2_ref_adapter.sync_live_stage_from_ram(&ram);
        p2_ref_adapter
            .encode_ram_into(&ram, 1, 0, p2_saved_prev, &mut p2_obs)
            .unwrap();
        let expected_p2 = p2_ref_driver.decide_life_force(&p2_obs);
        let mut resume_c = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_ram(&ram, &mut resume_c);
        assert_eq!(
            resume_c[1],
            lf_controls_to_nes_buttons(expected_p2),
            "B3: P2 post-staggered-fly-in decision must preserve recurrent state"
        );

        // Confirmed death ($71=4) DOES reset seat 1 cleanly.
        ram[0x0071] = 4;
        let mut death_c = [ControllerButtons::NONE; 2];
        brain.apply_frame_for_ram(&ram, &mut death_c);
        assert_eq!(death_c[1], ControllerButtons::NONE);
        assert!(
            !brain.in_episode[1],
            "confirmed death ($71=4) must reset P2"
        );
    }

    fn find_local_smb_rom() -> Option<Vec<u8>> {
        let candidates = [
            std::env::var("SPACEWARS_SMB_ROM").ok(),
            Some("/home/data2/workspace/space-wars2/data/roms/smb.nes".to_string()),
            Some("/home/oldman/.config/spacewars/roms/smb.nes".to_string()),
        ];
        for path in candidates.into_iter().flatten() {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
        None
    }

    fn maybe_save_rgb888_png(name: &str, frame: NativeVideoFrame<'_>) {
        let Ok(dir) = std::env::var("CADENCE_VISUAL_SCRATCH") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(name);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = std::fs::File::create(&path).expect("create visual scratch png");
        let w = std::io::BufWriter::new(file);
        let mut encoder = png::Encoder::new(w, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("write png header");
        writer
            .write_image_data(frame.pixels)
            .expect("write png data");
    }

    #[test]
    fn smb_cadence_realtime_core_supports_overlay_toggle_takeover_and_f9_resume() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = engine_nes::CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut cfg = NesScenarioConfig::new(cart.clone());
        cfg.audio = AudioOutput::Disabled;
        let state = NesScenarioState::try_new(cfg).expect("init NES scenario state");
        let control = NesOverlayControl::new(true);
        let mut core = SmbCadenceRealtimeCore::try_new(state, cart, Arc::clone(&control))
            .expect("spawn Cadence core");

        // Drive past title screen and well into 1-1 gameplay (Wait briefly between
        // frames during priming so async lookahead stays full, matching live 60Hz pacing).
        let mut took_over = false;
        let mut resumed = false;
        let mut captured_snapshot = false;
        let mut max_x = 0u16;

        for frame in 0..700u64 {
            let st = read_smb_state(core.state.machine());
            if st.is_in_control() {
                max_x = max_x.max(st.absolute_x);
            }

            // Capture an active-gameplay frame right near the first Goomba / pipes.
            if !captured_snapshot
                && st.is_in_control()
                && st.absolute_x >= 260
                && core.driver.overlay_snapshot().visual.is_some()
            {
                captured_snapshot = true;
                let frame_on = core.current_frame().video;
                assert_eq!(frame_on.pixel_format, NativePixelFormat::Rgb888);
                maybe_save_rgb888_png("cadence_solo.png", frame_on);

                // Compare the exact same source NES frame rendered with overlay ON vs OFF
                // strictly inside the gameplay viewport (excluding header/footer HUD).
                let raw_same = core.state.native_video_frame();
                let ov_same = core.driver.overlay_snapshot();
                let mut same_on = SmbCadenceCompositor::new();
                let mut same_off = SmbCadenceCompositor::new();
                same_on.compose(raw_same, &ov_same, true, false);
                same_off.compose(raw_same, &ov_same, false, false);
                let vp_start = crate::smb_overlay::SOLO_HEADER_H * crate::smb_overlay::SOLO_W * 3;
                let vp_end = (crate::smb_overlay::SOLO_HEADER_H + crate::smb_overlay::SCALED_H)
                    * crate::smb_overlay::SOLO_W
                    * 3;
                assert_ne!(
                    &same_on.native_frame(0, None).pixels[vp_start..vp_end],
                    &same_off.native_frame(0, None).pixels[vp_start..vp_end],
                    "overlay toggle must change gameplay viewport pixels on the exact same NES frame"
                );
                control.toggle_overlay();
                let _ = core
                    .advance_frame(FrameInput::new(frame, [ControllerButtons::NONE; 2]))
                    .expect("advance frame with overlay off");
                control.toggle_overlay();
                continue;
            }

            // Exercise live human takeover mid-level, then F9 resume.
            if captured_snapshot && !took_over && st.is_in_control() && st.absolute_x >= 340 {
                took_over = true;
                let _ = core
                    .advance_frame(FrameInput::new(
                        frame,
                        [ControllerButtons::RIGHT, ControllerButtons::NONE],
                    ))
                    .expect("human takeover frame");
                assert!(core.human_active, "P1 input must yield Cadence to human");
                assert!(!core.driver.is_active());
                continue;
            }
            if took_over && !resumed && frame % 12 == 0 {
                resumed = true;
                control.request_resume_ai();
            }

            // Simulate realistic ~60 Hz pacing whenever lookahead is priming or below 40f.
            if core.driver.is_active() && core.driver.overlay_snapshot().buffer_frames < 40 {
                std::thread::sleep(Duration::from_millis(16));
            }
            let _ = core
                .advance_frame(FrameInput::new(frame, [ControllerButtons::NONE; 2]))
                .expect("advance cadence frame");
        }

        assert!(
            captured_snapshot,
            "should render active Cadence trajectory overlay"
        );
        assert!(
            took_over && resumed,
            "should test human takeover and F9 resume"
        );
        assert!(!core.human_active, "F9 must restore Cadence ownership");
        assert!(
            max_x >= 600,
            "Cadence should advance past 1-1's opening obstacles (max_x={max_x})"
        );
    }

    #[test]
    fn smb_race_realtime_core_runs_synchronized_cadence_vs_neural_and_tracks_metrics() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let cart = engine_nes::CartridgeImage::parse(&rom).expect("parse SMB1 ROM");
        let mut cfg = NesScenarioConfig::new(cart.clone());
        cfg.audio = AudioOutput::Disabled;
        let cad_state = NesScenarioState::try_new(cfg.clone()).expect("init cadence state");
        let neu_state = NesScenarioState::try_new(cfg).expect("init neural state");
        let neural_driver = fallback_untrained_smb_driver();
        let control = NesOverlayControl::new(true);
        let mut core = SmbRaceRealtimeCore::try_new(
            cad_state,
            neu_state,
            cart,
            neural_driver,
            Arc::clone(&control),
        )
        .expect("spawn Race core");

        let mut captured = false;
        for frame in 0..560u64 {
            if core.cadence.overlay_snapshot().buffer_frames < 40 {
                std::thread::sleep(Duration::from_millis(16));
            }
            {
                let out = core
                    .advance_frame(FrameInput::new(frame, [ControllerButtons::NONE; 2]))
                    .expect("advance race frame");
                assert_eq!(out.video.pixel_format, NativePixelFormat::Rgb888);
                assert!(out.video.has_valid_layout());
            }
            if !captured
                && core.race_started
                && core.cadence_stats.x >= 280
                && core.cadence.overlay_snapshot().visual.is_some()
            {
                captured = true;
                maybe_save_rgb888_png("cadence_vs_neural_race.png", core.current_frame().video);
            }
        }

        assert!(core.race_started, "synchronized race must enter gameplay");
        assert!(
            captured,
            "should render live split-screen race with overlays"
        );
        assert!(
            core.cadence_stats.max_x >= 350,
            "Cadence racer should advance in 1-1 (max_x={})",
            core.cadence_stats.max_x
        );
    }

    #[test]
    fn race_progress_is_monotonic_across_flagpoles_deaths_pipes_and_castles() {
        use smb_model::profile::{
            FLOAT_FLAGPOLE, FLOAT_GROUNDED, MODE_PLAYING, STATE_DYING, STATE_FLAGPOLE,
            STATE_NORMAL, SmbState,
        };

        let make_state = |world, level, x, player_state, float_state| SmbState {
            game_mode: MODE_PLAYING,
            world,
            level,
            lives: 2,
            powerup: 0,
            player_state,
            float_state,
            h_speed: 0,
            speed_frac: 0,
            sub_x: 0,
            side_ceiling: 0,
            v_speed: 0,
            facing: 1,
            absolute_x: x,
            screen_x: (x & 0xff) as u8,
            screen_y: 176,
            absolute_y: 256 + 176,
        };

        let mut stats = RacerStats::default();
        let (mut prev_a, mut was_dying, mut counted_clear) = (false, false, false);

        // Normal 1-1 progress up to flagpole.
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 0, 3129, STATE_NORMAL, FLOAT_GROUNDED),
            ControllerButtons::RIGHT | ControllerButtons::A,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        assert_eq!(stats.total_progress_px(), 3129);
        assert_eq!(stats.jumps, 1);

        // Touch flagpole: clears increments to 1 WITHOUT double-counting 1-1!
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 0, 3157, STATE_FLAGPOLE, FLOAT_FLAGPOLE),
            ControllerButtons::NONE,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        assert_eq!(stats.levels_cleared, 1);
        assert_eq!(stats.total_progress_px(), 3157);
        assert_eq!(stats.px_per_jump(), 3157);

        // Enter 1-2 at X=40: 1-1 distance (3157) banks exactly once -> total = 3197 (> 3157!).
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 2, 40, STATE_NORMAL, FLOAT_GROUNDED),
            ControllerButtons::RIGHT,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        assert_eq!(stats.total_progress_px(), 3157 + 40);
        assert_eq!(stats.px_per_jump(), 3157 + 40);

        // Death in 1-2 counts once and preserves banked 1-1 distance.
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 2, 500, STATE_NORMAL, FLOAT_GROUNDED),
            ControllerButtons::RIGHT | ControllerButtons::A,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 2, 500, STATE_DYING, FLOAT_GROUNDED),
            ControllerButtons::NONE,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        assert_eq!(stats.deaths, 1);
        assert_eq!(stats.completed_distance_px, 3157);

        // Castle completion through Bowser/Toad victory cutscene (MODE_END_WORLD):
        // must NEVER pulse Start and must count the castle clear & bank 1-4 distance
        // cleanly when control enters World 2-1.
        assert!(SmbRaceRealtimeCore::should_pulse_title_start(
            smb_model::profile::MODE_ATTRACT,
            60
        ));
        assert!(!SmbRaceRealtimeCore::should_pulse_title_start(
            smb_model::profile::MODE_END_WORLD,
            60
        ));
        assert!(!SmbRaceRealtimeCore::should_pulse_title_start(
            smb_model::profile::MODE_END_GAME,
            60
        ));
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(0, 4, 2300, STATE_NORMAL, FLOAT_GROUNDED),
            ControllerButtons::RIGHT,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        // Enter 1-4 castle (from 1-2 directly in this synthetic test) -> banks 1-2 (500px).
        let after_1_2_bank = i64::from(stats.completed_distance_px);
        let clears_before_castle = stats.levels_cleared;
        let mut victory_state = make_state(0, 4, 2300, STATE_NORMAL, FLOAT_GROUNDED);
        victory_state.game_mode = smb_model::profile::MODE_END_WORLD;
        for _ in 0..3 {
            SmbRaceRealtimeCore::update_racer_stats_from_state(
                &victory_state,
                ControllerButtons::NONE,
                &mut stats,
                &mut prev_a,
                &mut was_dying,
                &mut counted_clear,
            );
        }
        assert_eq!(
            stats.levels_cleared,
            clears_before_castle + 1,
            "victory cutscene must credit the castle clear exactly once"
        );
        assert_eq!(
            stats.total_progress_px(),
            after_1_2_bank + 2300,
            "victory cutscene must preserve 1-4 progress monotonically"
        );
        SmbRaceRealtimeCore::update_racer_stats_from_state(
            &make_state(1, 0, 40, STATE_NORMAL, FLOAT_GROUNDED),
            ControllerButtons::RIGHT,
            &mut stats,
            &mut prev_a,
            &mut was_dying,
            &mut counted_clear,
        );
        assert_eq!(
            stats.levels_cleared,
            clears_before_castle + 1,
            "entering World 2-1 must not double-count the castle clear"
        );
        assert_eq!(stats.total_progress_px(), after_1_2_bank + 2300 + 40);
    }

    #[test]
    fn cadence_and_race_reject_unverified_synthetic_smb_rom_while_human_accepts_it() {
        let mut ines = vec![0_u8; 16 + 32 * 1024 + 8 * 1024];
        ines[0..4].copy_from_slice(b"NES\x1a");
        ines[4] = 2; // 32 KiB PRG (matches NROM-256)
        ines[5] = 1; // 8 KiB CHR
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smb.nes");
        std::fs::write(&path, &ines).unwrap();
        let asset = ScenarioAsset::NesRom(crate::nes_roms::load_path(&path).unwrap());

        // Human mode must still load any valid NROM cartridge cleanly.
        let mut settings = Settings::default();
        let human = create(
            0,
            &settings,
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &asset,
        );
        assert!(human.is_ok(), "Human mode must accept ordinary ROMs");
        human.unwrap().shutdown_realtime();

        // Cadence and Race must refuse unverified cartridges cleanly.
        for mode in [
            NesSmbPlayerMode::Cadence,
            NesSmbPlayerMode::RaceCadenceVsNeural,
        ] {
            settings.nes.smb_player_mode = mode;
            let err = match create(
                0,
                &settings,
                Viewport::new(1280.0, 720.0),
                ScenarioStartMode::Normal,
                &asset,
            ) {
                Ok(_) => panic!("{mode:?} must reject unverified synthetic ROM"),
                Err(error) => error,
            };
            assert!(matches!(
                err,
                ScenarioCreateError::UnsupportedCartridge { .. }
            ));
        }
    }

    #[test]
    fn standalone_neural_mode_reports_actionable_error_when_no_smb_brain_exists() {
        let Some(rom) = find_local_smb_rom() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("smb.nes");
        std::fs::write(&path, &rom).unwrap();
        let asset = ScenarioAsset::NesRom(crate::nes_roms::load_path(&path).unwrap());

        let _guard = crate::creature_brain_host::AmbientBrainEnvGuard::disable_for_film();
        let mut settings = Settings::default();
        settings.nes.smb_player_mode = NesSmbPlayerMode::Neural;
        settings.creature_brains.nes_brain = Some("nonexistent-smb-brain-slug".into());
        // If no local SMB brains exist in the library, Neural returns an actionable error.
        if crate::creature_brain_host::resolve_smb_neural_driver(
            settings.creature_brains.nes_brain.as_deref(),
        )
        .is_none()
        {
            let err = match create(
                0,
                &settings,
                Viewport::new(1280.0, 720.0),
                ScenarioStartMode::Normal,
                &asset,
            ) {
                Ok(_) => panic!("Neural mode with no available brain must return an error"),
                Err(error) => error,
            };
            assert!(matches!(
                err,
                ScenarioCreateError::RuntimeInitialization { .. }
            ));
        }
    }
}
