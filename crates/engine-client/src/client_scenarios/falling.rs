use engine_agent::{
    creature_brains::LiveCreatureDriver,
    nes_training::{FallingAdapter, NesGameAdapter},
};
use engine_common::{
    NativePixelFormat, NativeVideoFrame, NativeVideoTiming, NesFallingCoursePattern, Settings,
    brain_controls::{BodyProfile, CreatureControls},
};
use engine_nes::{AudioOutput, CartridgeError, ControllerButtons, FrameInput, NES_PALETTE_RGB565};
use scenario_falling::{
    FALLING_VISIBLE_CROP, FallingConfig, FallingError, FallingScenario, FallingState,
};
#[cfg(test)]
use scenario_nes::NesAction;
use spacewars_ai::c3::CreatureObservation;

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::creature_brain_host::{ENV_FALLING_BRAIN, resolve_live_driver};
use crate::nes_realtime::{RealtimeNesCore, RealtimeNesFrame};
use crate::render::Viewport;

use super::nes::{create_audio_output, spawn_native_nes_client};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "falling",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(4),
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
    controls_help: "Falling: d-pad or left stick left/right moves during play; up/down chooses a title mode; Start begins or pauses the game. Right/East face button = NES A; bottom/South face button = NES B (Nintendo layout). Select is passed to the game. Press Start+Select together for the host controls menu. Keyboard: arrows, Z/Space = A, X = B, Tab = Select, Enter = Start, Esc = host pause.",
    create,
};

struct LiveFallingBrain {
    driver: LiveCreatureDriver,
    adapter: FallingAdapter,
    observation: CreatureObservation,
    prev_controls: CreatureControls,
    play_tick: u64,
    title_frames: u32,
    was_playing: bool,
    active: bool,
}

impl LiveFallingBrain {
    fn new(driver: LiveCreatureDriver) -> Self {
        Self {
            driver,
            adapter: FallingAdapter::new(NesFallingCoursePattern::FallingSurvive),
            observation: CreatureObservation::default(),
            prev_controls: CreatureControls::default(),
            play_tick: 0,
            title_frames: 0,
            was_playing: false,
            active: true,
        }
    }

    fn yield_to_human(&mut self) {
        self.active = false;
        self.was_playing = false;
    }

    fn next_buttons(&mut self, state: &FallingState) -> ControllerButtons {
        if !self.active {
            return ControllerButtons::NONE;
        }
        let machine = state.machine();
        let game_state = machine.bus().ram()[0x00];
        if game_state == 0 {
            self.was_playing = false;
            self.title_frames = self.title_frames.saturating_add(1);
            // Automatically press Start once title init settles when driven by a live brain.
            return if (18..=20).contains(&self.title_frames) {
                ControllerButtons::START
            } else {
                ControllerButtons::NONE
            };
        }
        if !self.adapter.is_gameplay_active(machine) {
            self.was_playing = false;
            return ControllerButtons::NONE;
        }
        if !self.was_playing {
            self.driver.reset();
            self.adapter.reset_episode_tracker(machine);
            self.prev_controls = CreatureControls::default();
            self.play_tick = 0;
            self.title_frames = 0;
            self.was_playing = true;
        } else if self.play_tick > 0 {
            let _ = self.adapter.update_after_step(
                machine,
                self.play_tick,
                engine_agent::creature_task::CreatureAction::Creature(self.prev_controls),
            );
        }
        if self
            .adapter
            .observe_machine_into(
                machine,
                self.play_tick,
                self.prev_controls,
                &mut self.observation,
            )
            .is_ok()
        {
            let controls = self.driver.decide(&self.observation);
            self.prev_controls = controls;
            self.play_tick = self.play_tick.saturating_add(1);
            return FallingAdapter::controls_to_nes_buttons(controls);
        }
        ControllerButtons::NONE
    }
}

struct FallingRealtimeCore {
    state: FallingState,
    brain: Option<LiveFallingBrain>,
}

fn create(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let audio_device = create_audio_output();
    let state = FallingScenario::try_init(
        FallingConfig {
            audio: if audio_device.is_some() {
                AudioOutput::Enabled
            } else {
                AudioOutput::Disabled
            },
        },
        seed,
    )
    .map_err(map_error)?;
    let brain = resolve_live_driver(
        settings.creature_brains.falling_brain.as_deref(),
        ENV_FALLING_BRAIN,
        BodyProfile::nes_falling(),
    )
    .map(LiveFallingBrain::new);
    let core = FallingRealtimeCore { state, brain };
    spawn_native_nes_client(&REGISTRATION, core, audio_device, settings)
}

fn map_error(error: FallingError) -> ScenarioCreateError {
    match error {
        FallingError::Cartridge(error) if is_unsupported_cartridge(&error) => {
            ScenarioCreateError::UnsupportedCartridge {
                name: REGISTRATION.id,
                detail: error.to_string(),
            }
        }
        FallingError::Cartridge(error) => ScenarioCreateError::InvalidAsset {
            name: REGISTRATION.id,
            asset: "embedded falling.nes".into(),
            detail: error.to_string(),
        },
        FallingError::InvalidEmbeddedRom { expected, actual } => {
            ScenarioCreateError::InvalidAsset {
                name: REGISTRATION.id,
                asset: "embedded falling.nes".into(),
                detail: format!("expected {expected:?}, found {actual:?}"),
            }
        }
        FallingError::Runtime(error) => ScenarioCreateError::RuntimeInitialization {
            name: REGISTRATION.id,
            detail: error.to_string(),
        },
    }
}

fn is_unsupported_cartridge(error: &CartridgeError) -> bool {
    matches!(
        error,
        CartridgeError::UnsupportedNes2
            | CartridgeError::UnsupportedConsoleType(_)
            | CartridgeError::UnsupportedPalTiming
            | CartridgeError::UnsupportedMapper(_)
            | CartridgeError::UnsupportedFourScreenMirroring(_)
            | CartridgeError::UnsupportedPrgRomBanks { .. }
            | CartridgeError::UnsupportedPrgRamBanks { .. }
            | CartridgeError::UnsupportedChrRomBanks { .. }
    )
}

impl RealtimeNesCore for FallingRealtimeCore {
    fn current_frame(&self) -> RealtimeNesFrame<'_> {
        RealtimeNesFrame {
            video: self.state.native_video_frame(),
            audio_samples: &[],
            frame_ppu_clocks: 0,
        }
    }

    fn advance_frame(&mut self, mut input: FrameInput) -> Result<RealtimeNesFrame<'_>, String> {
        if let Some(brain) = &mut self.brain {
            if input.controllers[0] != ControllerButtons::NONE {
                brain.yield_to_human();
            } else if brain.active {
                input.controllers[0] = brain.next_buttons(&self.state);
            }
        }
        let start_ppu_clocks = self.state.machine().ppu().timing().clocks;
        let result = self.state.advance_frame(input)?;
        let frame_ppu_clocks = result.timing.ppu_clocks;
        let emulated_ticks = start_ppu_clocks.wrapping_add(frame_ppu_clocks);
        let frame_id = result.frame_id;
        let input_sequence_id = result.input.sequence_id;
        let pixels = result
            .video
            .ok_or_else(|| "Falling realtime worker lost native video output".to_string())?;
        Ok(RealtimeNesFrame {
            video: NativeVideoFrame {
                width: engine_nes::FRAME_WIDTH as u32,
                height: engine_nes::FRAME_HEIGHT as u32,
                visible_crop: FALLING_VISIBLE_CROP,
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

    use engine_nes::ControllerButtons;

    use super::*;
    use crate::input::{ClientInput, GameKey, GamepadInput, GamepadSeatInput};

    #[test]
    fn client_maps_nes_keyboard_and_gamepad_to_one_complete_action() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                left_stick_x: 1.0,
                south: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(gamepads);
        input.press(GameKey::NesStart);
        let scenario = create(
            0,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();

        let actions = scenario.map_input(&mut input, false);
        assert_eq!(
            NesAction::decode(&actions[0]),
            Some([
                ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::START,
                ControllerButtons::NONE,
            ])
        );
    }

    #[test]
    fn live_brain_auto_starts_and_drives_falling_with_human_takeover() {
        let genome = std::sync::Arc::new(spacewars_ai::c3::C3Genome::random(7, 0));
        let driver = LiveCreatureDriver::from_genome(
            "falling-test",
            "Falling Test",
            genome,
            BodyProfile::nes_falling(),
        )
        .unwrap();
        let state = FallingScenario::try_init(FallingConfig::default(), 0).unwrap();
        let mut core = FallingRealtimeCore {
            state,
            brain: Some(LiveFallingBrain::new(driver)),
        };

        for seq in 1..=45 {
            core.advance_frame(FrameInput::new(
                seq,
                [ControllerButtons::NONE, ControllerButtons::NONE],
            ))
            .unwrap();
        }
        assert_eq!(
            core.state.machine().bus().ram()[0x00],
            1,
            "live brain should auto-start falling.nes from title screen"
        );
        assert!(
            core.brain.as_ref().unwrap().play_tick > 10,
            "live brain should make decisions during active gameplay"
        );
        assert_eq!(
            core.brain.as_ref().unwrap().title_frames,
            0,
            "title_frames must reset on entering gameplay so Game Over -> title can auto-restart"
        );

        // Explicit human input latches takeover so releasing the button stays manual.
        let decisions_before_takeover = core.brain.as_ref().unwrap().play_tick;
        core.advance_frame(FrameInput::new(
            46,
            [ControllerButtons::LEFT, ControllerButtons::NONE],
        ))
        .unwrap();
        assert_eq!(
            core.state.machine().last_applied_input().controllers[0],
            ControllerButtons::LEFT
        );
        assert!(!core.brain.as_ref().unwrap().active);

        // Subsequent neutral frames must stay under human control (no brain hijack).
        for seq in 47..=52 {
            core.advance_frame(FrameInput::new(
                seq,
                [ControllerButtons::NONE, ControllerButtons::NONE],
            ))
            .unwrap();
            assert_eq!(
                core.state.machine().last_applied_input().controllers[0],
                ControllerButtons::NONE
            );
        }
        assert_eq!(
            core.brain.as_ref().unwrap().play_tick,
            decisions_before_takeover
        );
    }
}
