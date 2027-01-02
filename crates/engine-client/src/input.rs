//! Client-side keyboard state and original Spacewars control mapping.

use spacewars_control::InputButton;
use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Instant;

use engine_common::{Action, PointerPhase, RenderPoint};
use engine_core::Vec2;
use engine_nes::ControllerButtons;
use scenario_spacewars::{
    BodyId, BodyImpact, PlanetId, PlayerId, ShipForm, ShipIntent, ShipIntentEncoder,
    ShipObservationV1, ShipSensorProfile, SpacewarsAction, SpacewarsScenario, SpacewarsState,
    surface_sortie::{SurfaceSortieAction, SurfaceTankAction},
};
use slint::ComponentHandle;
use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use spacewars_ai::{AvoidanceBody, BrainReset, BrainTelemetry, DEFAULT_BUILT_IN_POLICY, ShipBrain};

use crate::MainWindow;

pub(crate) type SharedInput = Rc<RefCell<ClientInput>>;
pub(crate) type SharedGamepadInput = Rc<RefCell<GamepadInput>>;
type SharedKeyboardState = Rc<RefCell<BTreeSet<GameKey>>>;

// Ten hertz is frequent enough to explain guidance and collision behavior
// without turning diagnostics into another per-frame workload. Event
// transitions are sampled immediately between these periodic samples.
const FLIGHT_SAMPLE_RATE_HZ: u32 = 10;
const FLIGHT_RECENT_CAPACITY: usize = 180;
const FLIGHT_ENCOUNTER_PRE_SAMPLES: usize = 60;
const FLIGHT_ENCOUNTER_CAPACITY: usize = 180;
// Rapier contact manifolds can disappear for a frame while two bodies remain
// in the same physical scrape. Keep one incident alive until contact has been
// absent for half a second at the nominal 60 Hz simulation rate.
const FLIGHT_CONTACT_REARM_TICKS: u64 = 30;
const BODY_PREDICTION_HORIZON_SECONDS: f32 = 5.0;

pub(crate) fn new_shared_input() -> (SharedInput, SharedGamepadInput) {
    let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
    let input = Rc::new(RefCell::new(ClientInput::new(Rc::clone(&gamepads))));
    (input, gamepads)
}

/// Which P1 arrows also drive the pilot. On foot, Down aims the mining
/// tool independently of S and the gamepad's grip button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SurfaceKeys {
    #[default]
    Standard,
    OnFoot,
    InTank,
}

pub(crate) struct ClientInput {
    pressed: SharedKeyboardState,
    gamepads: SharedGamepadInput,
    spacewars_controls: SpacewarsControls,
    pointer_events: Vec<ScreenPointerEvent>,
    active_pointer: Option<RenderPoint>,
    clock_next_event_requested: bool,
    clock_player_duck_requested: Option<u8>,
    clock_duck_session: Option<(u64, u8)>,
    clock_duck_ready: bool,
    clock_player_crow_requested: Option<u8>,
    clock_crow_session: Option<(u64, u8)>,
    clock_crow_ready: bool,
    pizza_hands: PizzaHandsTracker,
}

#[derive(Default)]
struct PizzaHandsTracker {
    extra_stations: Vec<crate::stations::remote::RemoteStationInput>,
    station_slots: [Option<String>; 2],
    active_controllers: [bool; 6],
    last_controller_state: [(f32, f32, bool); 6],
    remote_pointer_pressed: [bool; 2],
    remote_pointer_pos: [(f32, f32); 2],
}

impl Default for ClientInput {
    fn default() -> Self {
        Self::new(Rc::new(RefCell::new(GamepadInput::default())))
    }
}

impl ClientInput {
    pub(crate) fn new(gamepads: SharedGamepadInput) -> Self {
        let pressed = Rc::new(RefCell::new(BTreeSet::new()));
        Self {
            spacewars_controls: SpacewarsControls::new(Rc::clone(&pressed), Rc::clone(&gamepads)),
            pressed,
            gamepads,
            pointer_events: Vec::new(),
            active_pointer: None,
            clock_next_event_requested: false,
            clock_player_duck_requested: None,
            clock_duck_session: None,
            clock_duck_ready: false,
            clock_player_crow_requested: None,
            clock_crow_session: None,
            clock_crow_ready: false,
            pizza_hands: PizzaHandsTracker::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct GamepadSeatInput {
    pub connected: bool,
    pub name: String,
    pub left_stick_x: f32,
    pub left_stick_y: f32,
    pub right_stick_x: f32,
    pub right_stick_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    pub left_bumper: bool,
    pub right_bumper: bool,
    pub south: bool,
    pub east: bool,
    pub north: bool,
    pub west: bool,
    pub start: bool,
    pub select: bool,
}

#[derive(Debug, Default)]
pub(crate) struct GamepadInput {
    seats: [GamepadSeatInput; 2],
    simulated: Option<SimulatedSeat>,
    remote_overrides: [Option<GamepadSeatInput>; 4],
}

#[derive(Debug)]
struct SimulatedSeat {
    player: usize,
    button: InputButton,
    until: Instant,
    combined: GamepadSeatInput,
}

impl GamepadInput {
    pub(crate) fn seat(&self, player: usize) -> Option<&GamepadSeatInput> {
        self.seat_before(player, Instant::now)
    }

    fn seat_before(
        &self,
        player: usize,
        now: impl FnOnce() -> Instant,
    ) -> Option<&GamepadSeatInput> {
        if let Some(remote) = self.remote_overrides.get(player).and_then(Option::as_ref) {
            return Some(remote);
        }
        if let Some(simulated) = &self.simulated {
            // Even if the IPC timer is delayed, expired input is never sampled
            // by gameplay. No clock read/allocation on the ordinary input path.
            if simulated.player == player && now() < simulated.until {
                return Some(&simulated.combined);
            }
        }
        self.seats.get(player)
    }

    pub(crate) fn is_remote_seat(&self, player: usize) -> bool {
        self.remote_overrides
            .get(player)
            .is_some_and(Option::is_some)
    }

    pub(crate) fn set_remote_override(&mut self, player: usize, state: Option<GamepadSeatInput>) {
        if let Some(slot) = self.remote_overrides.get_mut(player) {
            *slot = state;
        }
    }

    pub(crate) fn clear_remote_overrides(&mut self) {
        self.remote_overrides = [None, None, None, None];
    }

    pub(crate) fn physical_seat(&self, player: usize) -> Option<&GamepadSeatInput> {
        self.seats.get(player)
    }

    #[cfg(test)]
    pub(crate) fn set_seat(&mut self, player: usize, state: GamepadSeatInput) {
        if let Some(seat) = self.seats.get_mut(player) {
            *seat = state;
        }
        self.refresh_simulated();
    }

    pub(crate) fn replace_seats(&mut self, seats: [GamepadSeatInput; 2]) {
        self.seats = seats;
        self.refresh_simulated();
    }

    pub(crate) fn clear_for_reassignment(&mut self) {
        self.simulated = None;
        self.seats = Default::default();
    }

    pub(crate) fn simulate(&mut self, player: usize, button: InputButton, until: Instant) {
        self.simulated = Some(SimulatedSeat {
            player,
            button,
            until,
            combined: GamepadSeatInput::default(),
        });
        self.refresh_simulated();
    }

    pub(crate) fn clear_simulated(&mut self) {
        self.simulated = None;
    }

    pub(crate) fn has_simulated(&self) -> bool {
        self.simulated.is_some()
    }

    fn refresh_simulated(&mut self) {
        if let Some(simulated) = &mut self.simulated {
            simulated.combined = self.seats[simulated.player].clone();
            let pad = &mut simulated.combined;
            pad.connected = true;
            match simulated.button {
                InputButton::Up => pad.dpad_up = true,
                InputButton::Down => pad.dpad_down = true,
                InputButton::Left => pad.dpad_left = true,
                InputButton::Right => pad.dpad_right = true,
                InputButton::South => pad.south = true,
                InputButton::East => pad.east = true,
                InputButton::North => pad.north = true,
                InputButton::West => pad.west = true,
                InputButton::LeftShoulder => pad.left_bumper = true,
                InputButton::RightShoulder => pad.right_bumper = true,
                InputButton::Start => pad.start = true,
                InputButton::Select => pad.select = true,
            }
        }
    }

    pub(crate) fn disconnect_seat(&mut self, player: usize) {
        let Some(seat) = self.seats.get_mut(player) else {
            return;
        };
        let name = std::mem::take(&mut seat.name);
        *seat = GamepadSeatInput {
            name,
            ..GamepadSeatInput::default()
        };
        self.refresh_simulated();
    }
}

#[cfg(test)]
mod simulated_seat_tests {
    use super::*;
    #[test]
    fn expiry_is_enforced_when_sampled_even_without_the_ipc_timer() {
        let mut pads = GamepadInput::default();
        let now = Instant::now();
        pads.simulate(
            0,
            InputButton::South,
            now + std::time::Duration::from_secs(1),
        );
        assert!(pads.seat_before(0, || now).unwrap().south);
        assert!(
            !pads
                .seat_before(0, || now + std::time::Duration::from_secs(1))
                .unwrap()
                .south
        );
        pads.clear_simulated();
        assert!(
            !pads
                .seat_before(0, || panic!("ordinary input must not read the clock"))
                .unwrap()
                .south
        );
    }

    #[test]
    fn remote_seat_override_isolates_local_keyboard_and_gamepad() {
        use crate::stations::remote::RemoteGamepadState;
        let (input, gamepads) = new_shared_input();
        let mut input = input.borrow_mut();
        // Hold local keyboard P1 thrust + local pad 0 south.
        input.press(GameKey::P1Laser);
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                south: true,
                dpad_right: true,
                ..GamepadSeatInput::default()
            },
        );
        // While seat 0 is remote with neutral held state, local inputs must not leak into it.
        input.set_remote_seat_pad(0, Some(RemoteGamepadState::default()));
        let pilot = input.surface_pilot_input(0, SurfaceKeys::Standard);
        assert!(!pilot.primary_held);
        assert_eq!(pilot.horizontal, 0.0);

        // When remote pad holds South + Left, seat 0 receives exact remote actions.
        input.set_remote_seat_pad(
            0,
            Some(RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED
                    | RemoteGamepadState::BIT_SOUTH
                    | RemoteGamepadState::BIT_DPAD_LEFT,
                ..RemoteGamepadState::default()
            }),
        );
        let pilot = input.surface_pilot_input(0, SurfaceKeys::Standard);
        assert!(pilot.primary_held);
        assert_eq!(pilot.horizontal, -1.0);

        // Clearing remote seat restores ordinary local input.
        input.clear_remote_seats();
        let pilot = input.surface_pilot_input(0, SurfaceKeys::Standard);
        assert!(pilot.primary_held);
        assert_eq!(pilot.horizontal, 1.0);
    }

    #[test]
    fn remote_held_pads_forwards_held_buttons_without_start_or_select() {
        use crate::stations::remote::RemoteGamepadState;
        let (input, gamepads) = new_shared_input();
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                south: true,
                start: true,
                select: true,
                left_stick_x: -0.5,
                ..GamepadSeatInput::default()
            },
        );
        let pads = input.borrow().remote_held_pads();
        assert_ne!(pads[0].buttons & RemoteGamepadState::BIT_CONNECTED, 0);
        assert_ne!(pads[0].buttons & RemoteGamepadState::BIT_SOUTH, 0);
        let unpacked = gamepad_seat_from_remote(pads[0]);
        assert!(unpacked.south);
        assert!(!unpacked.start);
        assert!(!unpacked.select);
        assert!((unpacked.left_stick_x + 0.5).abs() < 0.01);
    }

    #[test]
    fn pizza_hand_actions_map_local_gamepads_and_remote_stations_independently() {
        use crate::stations::remote::{RemoteGamepadState, RemotePointerState, RemoteStationInput};
        use scenario_pizza::{PizzaAction, PizzaHandAction};

        let (input, gamepads) = new_shared_input();
        // Idle connected local pad emits no cursor clutter until engaged.
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                ..GamepadSeatInput::default()
            },
        );
        assert!(input.borrow_mut().pizza_hand_actions().is_empty());

        // Engaging local P1 D-pad + South activates hand 1.
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                south: true,
                ..GamepadSeatInput::default()
            },
        );
        // Remote station contributes a controller hand (3) and pointer hand (5).
        input
            .borrow_mut()
            .set_extra_station_hands(vec![RemoteStationInput {
                station: "GuestA".into(),
                pads: [
                    RemoteGamepadState {
                        buttons: RemoteGamepadState::BIT_CONNECTED
                            | RemoteGamepadState::BIT_DPAD_UP
                            | RemoteGamepadState::BIT_SOUTH,
                        ..RemoteGamepadState::default()
                    },
                    RemoteGamepadState::default(),
                ],
                pointer: RemotePointerState {
                    pressed: true,
                    x: 20.0,
                    y: 12.0,
                },
            }]);
        let decoded: Vec<_> = input
            .borrow_mut()
            .pizza_hand_actions()
            .iter()
            .filter_map(PizzaAction::decode)
            .collect();
        assert!(
            decoded.contains(&PizzaAction::Hand(PizzaHandAction::Controller {
                hand: 1,
                move_x: 1.0,
                move_y: 0.0,
                grab: true,
            }))
        );
        assert!(
            decoded.contains(&PizzaAction::Hand(PizzaHandAction::Controller {
                hand: 3,
                move_x: 0.0,
                move_y: 1.0,
                grab: true,
            }))
        );
        assert!(
            decoded.contains(&PizzaAction::Hand(PizzaHandAction::Pointer {
                hand: 5,
                position: Vec2::new(20.0, 12.0),
                phase: PointerPhase::Press,
            }))
        );

        // When GuestA leaves, both remote hands emit Disconnect cleanly.
        input.borrow_mut().clear_extra_station_hands();
        let after_leave: Vec<_> = input
            .borrow_mut()
            .pizza_hand_actions()
            .iter()
            .filter_map(PizzaAction::decode)
            .collect();
        assert!(after_leave.contains(&PizzaAction::Hand(PizzaHandAction::Disconnect { hand: 3 })));
        assert!(after_leave.contains(&PizzaAction::Hand(PizzaHandAction::Disconnect { hand: 5 })));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScreenPointerEvent {
    pub position: RenderPoint,
    pub phase: PointerPhase,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TerrainGamepadTools {
    pub tunnel: bool,
    pub debug: bool,
    pub cycle_tool: bool,
    pub cycle_view: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GameKey {
    Reset,
    Pause,
    ForcePause,
    Benchmark,
    Back,
    Controls,
    ReturnLauncher,
    NesUp,
    NesDown,
    NesLeft,
    NesRight,
    NesA,
    NesSelect,
    NesStart,
    NesAiResume,
    ClockRunLeft,
    ClockRunRight,
    ClockCrowPeck,
    TerrainDrill,
    TerrainTool,
    TerrainView,
    SurfaceClaim,
    P1Wing,
    P1Thrust,
    P1Brake,
    P1Reverse,
    P1TurnLeft,
    P1TurnRight,
    P1Laser,
    P1Cannon,
    P1ZoomIn,
    P1ZoomOut,
    P2Wing,
    P2Thrust,
    P2Brake,
    P2Reverse,
    P2TurnLeft,
    P2TurnRight,
    P2Laser,
    P2Cannon,
    P2ZoomIn,
    P2ZoomOut,
}

pub(crate) fn install_window_input(window: &MainWindow, input: SharedInput) {
    // `has_winit_window()` stays false until the native window is created during
    // `run()`. The event filter only needs the winit adapter, so install it
    // before the event loop starts.
    let keyboard_input = Rc::clone(&input);
    let weak = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if matches!(event, WindowEvent::Focused(false)) {
            keyboard_input.borrow_mut().handle_focus_loss();
            if let Some(window) = weak.upgrade() {
                window.global::<crate::UserActivity>().invoke_focus_lost();
            }
            return EventResult::Propagate;
        }

        let Some((key, state)) = mapped_key_event(event) else {
            return EventResult::Propagate;
        };

        // Host/menu shortcuts are handled by Slint's backend-neutral FocusScope.
        // Keep physical gameplay bindings and focus-loss cleanup on Winit, but
        // never enqueue a second copy of a shortcut before Slint receives it.
        if matches!(
            key,
            GameKey::Reset
                | GameKey::Pause
                | GameKey::Benchmark
                | GameKey::Back
                | GameKey::Controls
                | GameKey::ReturnLauncher
        ) {
            return EventResult::Propagate;
        }

        match state {
            ElementState::Pressed => keyboard_input.borrow_mut().press(key),
            ElementState::Released => keyboard_input.borrow_mut().release(key),
        }

        EventResult::Propagate
    });

    window.on_scenario_pointer(move |x, y, phase| {
        let phase = match phase {
            0 => PointerPhase::Press,
            1 => PointerPhase::Drag,
            2 => PointerPhase::Release,
            3 => PointerPhase::Cancel,
            _ => return,
        };
        input.borrow_mut().push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(x, y),
            phase,
        });
    });
}

impl ClientInput {
    pub(crate) fn is_pressed(&self, key: GameKey) -> bool {
        self.pressed.borrow().contains(&key)
    }

    /// Spectator camera previous/next buttons for all-bot single-view matches
    /// (`A`/`D`, arrow keys, `Num4`/`Num6`, or gamepad `D-pad`/`LB`/`RB`).
    pub(crate) fn spectate_switch_held(&self) -> (bool, bool) {
        let pressed = self.pressed.borrow();
        let pad = self.gamepads.borrow();
        let pad0 = pad.seat(0);
        let prev = pressed.contains(&GameKey::P1TurnLeft)
            || pressed.contains(&GameKey::NesLeft)
            || pressed.contains(&GameKey::P2TurnLeft)
            || pad0.is_some_and(|p| p.dpad_left || p.left_bumper);
        let next = pressed.contains(&GameKey::P1TurnRight)
            || pressed.contains(&GameKey::NesRight)
            || pressed.contains(&GameKey::P2TurnRight)
            || pad0.is_some_and(|p| p.dpad_right || p.right_bumper);
        (prev, next)
    }

    pub(crate) fn take_reset_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::Reset)
    }

    pub(crate) fn take_pause_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::Pause)
    }

    pub(crate) fn take_force_pause_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::ForcePause)
    }

    pub(crate) fn take_benchmark_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::Benchmark)
    }

    pub(crate) fn take_back_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::Back)
    }

    pub(crate) fn take_controls_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::Controls)
    }

    pub(crate) fn take_return_launcher_requested(&mut self) -> bool {
        self.pressed.borrow_mut().remove(&GameKey::ReturnLauncher)
    }

    pub(crate) fn request_clock_next_event(&mut self) {
        self.clock_next_event_requested = true;
    }

    pub(crate) fn take_clock_next_event_requested(&mut self) -> bool {
        std::mem::take(&mut self.clock_next_event_requested)
    }

    pub(crate) fn request_clock_player_duck(&mut self, player: u8) {
        if (1..=2).contains(&player) && self.clock_player_duck_requested.is_none() {
            self.clock_player_duck_requested = Some(player);
        }
    }

    pub(crate) fn take_clock_player_duck_requested(&mut self) -> Option<u8> {
        self.clock_player_duck_requested.take()
    }

    pub(crate) fn request_clock_player_crow(&mut self, player: u8) {
        if (1..=2).contains(&player) && self.clock_player_crow_requested.is_none() {
            self.clock_player_crow_requested = Some(player);
        }
    }

    pub(crate) fn take_clock_player_crow_requested(&mut self) -> Option<u8> {
        self.clock_player_crow_requested.take()
    }

    pub(crate) fn clock_duck_input(
        &mut self,
        session: Option<(u64, u8)>,
    ) -> Option<scenario_clock::ClockDuckInput> {
        if self.clock_duck_session != session {
            self.clock_duck_session = session;
            self.clock_duck_ready = false;
        }
        let (session_id, player) = session?;
        let (mut axis, mut run, mut jump) = self.spaceling_gamepad_input(usize::from(player - 1));
        let mut dive = self
            .gamepads
            .borrow()
            .seat(usize::from(player - 1))
            .filter(|pad| pad.connected)
            .is_some_and(|pad| match (pad.dpad_up, pad.dpad_down) {
                (false, true) => true,
                (true, _) => false,
                (false, false) => shape_stick(pad.left_stick_y) < -0.25,
            });
        if player == 1 {
            let keyboard = f32::from(self.is_pressed(GameKey::NesRight))
                - f32::from(self.is_pressed(GameKey::NesLeft));
            if keyboard != 0.0 {
                axis = keyboard;
            }
            jump |= self.is_pressed(GameKey::P1Laser) || self.is_pressed(GameKey::NesA);
            run |=
                self.is_pressed(GameKey::ClockRunLeft) || self.is_pressed(GameKey::ClockRunRight);
            dive |= self.is_pressed(GameKey::NesDown);
        }
        let move_milli = (axis * 1000.0).round() as i16;
        self.clock_duck_ready |= move_milli == 0 && !jump && !run && !dive;
        Some(scenario_clock::ClockDuckInput {
            session_id,
            player,
            move_milli: if self.clock_duck_ready { move_milli } else { 0 },
            jump: self.clock_duck_ready && jump,
            run: self.clock_duck_ready && run,
            dive: self.clock_duck_ready && dive,
        })
    }

    pub(crate) fn clock_crow_input(
        &mut self,
        session: Option<(u64, u8)>,
    ) -> Option<scenario_clock::ClockCrowInput> {
        if self.clock_crow_session != session {
            self.clock_crow_session = session;
            self.clock_crow_ready = false;
        }
        let (session_id, player) = session?;
        let seat = usize::from(player - 1);
        let (mut axis_x, mut axis_y, mut flap, mut peck) = {
            let gamepads = self.gamepads.borrow();
            if let Some(pad) = gamepads.seat(seat).filter(|pad| pad.connected) {
                let x = match (pad.dpad_left, pad.dpad_right) {
                    (false, true) => 1.0,
                    (true, false) => -1.0,
                    (true, true) => 0.0,
                    (false, false) => shape_stick(pad.left_stick_x),
                };
                let y = match (pad.dpad_up, pad.dpad_down) {
                    (true, false) => 1.0,
                    (false, true) => -1.0,
                    (true, true) => 0.0,
                    (false, false) => shape_stick(pad.left_stick_y),
                };
                (x, y, pad.east, pad.south || pad.west)
            } else {
                (0.0, 0.0, false, false)
            }
        };
        if player == 1 {
            let kb_x = f32::from(self.is_pressed(GameKey::NesRight))
                - f32::from(self.is_pressed(GameKey::NesLeft));
            if kb_x != 0.0 {
                axis_x = kb_x;
            }
            let kb_y = f32::from(self.is_pressed(GameKey::NesUp))
                - f32::from(self.is_pressed(GameKey::NesDown));
            if kb_y != 0.0 {
                axis_y = kb_y;
            }
            flap |= self.is_pressed(GameKey::P1Laser) || self.is_pressed(GameKey::NesA);
            peck |= self.is_pressed(GameKey::ClockCrowPeck);
        }
        let move_x_milli = (axis_x.clamp(-1.0, 1.0) * 1000.0).round() as i16;
        let flap_y_milli = (axis_y.clamp(-1.0, 1.0) * 1000.0).round() as i16;
        self.clock_crow_ready |= move_x_milli == 0 && flap_y_milli == 0 && !flap && !peck;
        Some(scenario_clock::ClockCrowInput {
            session_id,
            player,
            move_x_milli: if self.clock_crow_ready {
                move_x_milli
            } else {
                0
            },
            flap_y_milli: if self.clock_crow_ready {
                flap_y_milli
            } else {
                0
            },
            flap: self.clock_crow_ready && flap,
            peck: self.clock_crow_ready && peck,
        })
    }

    pub(crate) fn actions_for_spacewars(
        &mut self,
        state: &SpacewarsState,
        benchmark_active: bool,
        bot_players: [bool; 2],
    ) -> Vec<Action> {
        let mut actions = self
            .spacewars_controls
            .actions(state, benchmark_active, bot_players);
        let pressed = self.pressed.borrow();
        for controls in [P1_CONTROLS, P2_CONTROLS] {
            if pressed.contains(&controls.zoom_in) {
                actions.push(SpacewarsAction::zoom_in(controls.player));
            } else if pressed.contains(&controls.zoom_out) {
                actions.push(SpacewarsAction::zoom_out(controls.player));
            }
        }
        actions
    }

    pub(crate) fn rover_gamepad_input(&self) -> (f32, bool, bool) {
        let gamepads = self.gamepads.borrow();
        let Some(gamepad) = gamepads.seat(0).filter(|gamepad| gamepad.connected) else {
            return (0.0, false, false);
        };
        let brake = gamepad.east || gamepad.dpad_down;
        let throttle = match (gamepad.dpad_left, gamepad.dpad_right) {
            (false, true) if !brake => 1.0,
            (true, false) if !brake => -1.0,
            _ => 0.0,
        };
        (throttle, brake, gamepad.south)
    }

    pub(crate) fn spaceling_gamepad_input(&self, player: usize) -> (f32, bool, bool) {
        let gamepads = self.gamepads.borrow();
        let Some(gamepad) = gamepads.seat(player).filter(|gamepad| gamepad.connected) else {
            return (0.0, false, false);
        };
        let walk = match (gamepad.dpad_left, gamepad.dpad_right) {
            (false, true) => 1.0,
            (true, false) => -1.0,
            (true, true) => 0.0,
            (false, false) => shape_stick(gamepad.left_stick_x),
        };
        (walk, gamepad.south, gamepad.east)
    }

    pub(crate) fn surface_pilot_input(
        &self,
        player: usize,
        mode: SurfaceKeys,
    ) -> SurfaceSortieAction {
        let local_keyboard = player < 2 && !self.gamepads.borrow().is_remote_seat(player);
        let keys = if player == 0 {
            P1_CONTROLS
        } else {
            P2_CONTROLS
        };
        let (stick, primary, interact) = self.spaceling_gamepad_input(player);
        // Aboard a tank P1's arrows aim independently of the drive keys.
        let arrows = local_keyboard && player == 0 && mode != SurfaceKeys::InTank;
        let left = (local_keyboard && self.is_pressed(keys.turn_left))
            || (arrows && self.is_pressed(GameKey::NesLeft));
        let right = (local_keyboard && self.is_pressed(keys.turn_right))
            || (arrows && self.is_pressed(GameKey::NesRight));
        let claim_key = if player == 0 {
            GameKey::SurfaceClaim
        } else {
            GameKey::P2ZoomIn
        };
        let pads = self.gamepads.borrow();
        let pad = pads.seat(player).filter(|pad| pad.connected);
        SurfaceSortieAction {
            horizontal: if left || right {
                f32::from(right) - f32::from(left)
            } else {
                stick
            },
            primary_held: primary
                || (local_keyboard
                    && (self.is_pressed(keys.laser)
                        || (player == 1 && self.is_pressed(keys.thrust)))),
            interact_held: interact || (local_keyboard && self.is_pressed(keys.reverse)),
            brake_held: (local_keyboard && self.is_pressed(keys.brake))
                || (arrows && mode == SurfaceKeys::Standard && self.is_pressed(GameKey::NesDown))
                || pad.is_some_and(|pad| pad.dpad_down),
            claim_held: (local_keyboard && self.is_pressed(claim_key))
                || pad.is_some_and(|pad| pad.dpad_up),
        }
    }

    pub(crate) fn surface_tank_input(
        &self,
        player: usize,
        pilot: SurfaceSortieAction,
    ) -> SurfaceTankAction {
        let pads = self.gamepads.borrow();
        let pad = pads.seat(player).filter(|pad| pad.connected);
        let (target, laser, _) = self.surface_mining_input(player);
        let mut input = SurfaceTankAction {
            aim: target.x,
            power: target.y,
            fire: laser || self.surface_impact_held(player),
            // Simulated presses must not trigger the physical reconnect gate.
            pad_connected: pads
                .remote_overrides
                .get(player)
                .and_then(Option::as_ref)
                .map_or_else(
                    || pads.seats.get(player).is_some_and(|pad| pad.connected),
                    |pad| pad.connected,
                ),
            ..Default::default()
        };
        if self.surface_wings_held(player) {
            if pilot.horizontal != 0.0 {
                input.aim = pilot.horizontal;
            }
            let up = pilot.primary_held || pad.is_some_and(|pad| pad.dpad_up);
            if up || pilot.brake_held {
                input.power = f32::from(up) - f32::from(pilot.brake_held);
            } else if let Some(pad) = pad {
                let vertical = shape_stick(pad.left_stick_y);
                if vertical != 0.0 {
                    input.power = vertical;
                }
            }
        } else {
            input.drive = pilot.horizontal;
            input.brake = pilot.brake_held;
        }
        input
    }

    pub(crate) fn spaceling_fasten_held(&self) -> bool {
        self.is_pressed(GameKey::P1ZoomOut)
            || self
                .gamepads
                .borrow()
                .seat(0)
                .is_some_and(|pad| pad.connected && pad.north)
    }

    pub(crate) fn spaceling_scavenge_held(&self) -> bool {
        self.is_pressed(GameKey::P1ZoomIn)
            || self
                .gamepads
                .borrow()
                .seat(0)
                .is_some_and(|pad| pad.connected && pad.left_bumper)
    }

    pub(crate) fn spaceling_counterweight_held(&self) -> bool {
        self.is_pressed(GameKey::P1Thrust)
            || self.is_pressed(GameKey::NesUp)
            || self
                .gamepads
                .borrow()
                .seat(0)
                .is_some_and(|pad| pad.connected && pad.dpad_up)
    }

    pub(crate) fn surface_wings_held(&self, player: usize) -> bool {
        let pads = self.gamepads.borrow();
        let local_keyboard = player < 2 && !pads.is_remote_seat(player);
        (local_keyboard
            && self.is_pressed(if player == 0 {
                GameKey::P1Wing
            } else {
                GameKey::P2Wing
            }))
            || pads
                .seat(player)
                .is_some_and(|pad| pad.connected && pad.right_bumper)
    }

    pub(crate) fn surface_impact_held(&self, player: usize) -> bool {
        let pads = self.gamepads.borrow();
        let local_keyboard = player < 2 && !pads.is_remote_seat(player);
        (local_keyboard
            && self.is_pressed(if player == 0 {
                GameKey::P1Cannon // K
            } else {
                GameKey::P2ZoomOut // Home; Delete already aliases thrust/jump.
            }))
            || pads
                .seat(player)
                .is_some_and(|pad| pad.connected && pad.west)
    }

    pub(crate) fn spacewars_terrain_gamepad_tools(&self) -> (bool, bool) {
        self.gamepads
            .borrow()
            .seat(0)
            .filter(|pad| pad.connected)
            .map_or((false, false), |pad| (pad.north, pad.left_bumper))
    }

    pub(crate) fn surface_mining_input(&self, player: usize) -> (Vec2, bool, bool) {
        let (mut aim, mut held, mut cycle) = self
            .gamepads
            .borrow()
            .seat(player)
            .filter(|pad| pad.connected)
            .map_or((Vec2::ZERO, false, false), |pad| {
                (
                    Vec2::new(
                        shape_stick(pad.right_stick_x),
                        shape_stick(pad.right_stick_y),
                    ),
                    pad.left_bumper || shape_trigger(pad.right_trigger) > 0.0,
                    pad.north,
                )
            });
        let local_keyboard = player < 2 && !self.gamepads.borrow().is_remote_seat(player);
        if !local_keyboard {
            return (aim, held, cycle);
        }
        if player == 0 {
            let axis = |positive, negative| {
                f32::from(self.is_pressed(positive)) - f32::from(self.is_pressed(negative))
            };
            let keyboard = Vec2::new(
                axis(GameKey::NesRight, GameKey::NesLeft),
                axis(GameKey::NesUp, GameKey::NesDown),
            );
            if keyboard != Vec2::ZERO {
                aim = keyboard;
            }
            held |= self.is_pressed(GameKey::TerrainDrill);
            cycle |= self.is_pressed(GameKey::TerrainTool);
        } else {
            held |= self.is_pressed(GameKey::P2Cannon);
            cycle |= self.is_pressed(GameKey::P2Wing);
        }
        (aim, held, cycle)
    }

    pub(crate) fn scorched_gamepad_barrage(&self) -> bool {
        self.gamepads
            .borrow()
            .seat(0)
            .is_some_and(|pad| pad.connected && pad.left_bumper)
    }

    /// Separate track control from the right-stick turret. The cabinet's
    /// single joystick drives while Tank is held and aims otherwise.
    pub(crate) fn scorched_gamepad_motion(&self) -> (f32, f32) {
        self.scorched_gamepad_motion_for(0)
    }

    pub(crate) fn scorched_gamepad_motion_for(&self, player: usize) -> (f32, f32) {
        self.gamepads
            .borrow()
            .seat(player)
            .filter(|pad| pad.connected)
            .map_or((0.0, 0.0), |pad| {
                let dpad = f32::from(pad.dpad_right) - f32::from(pad.dpad_left);
                let drive = if pad.west && (pad.dpad_left || pad.dpad_right) {
                    dpad
                } else {
                    shape_stick(pad.left_stick_x)
                };
                (drive, if pad.west { 0.0 } else { dpad })
            })
    }

    pub(crate) fn is_gamepad_seat_connected(&self, player: usize) -> bool {
        self.gamepads
            .borrow()
            .seat(player)
            .is_some_and(|pad| pad.connected)
    }

    pub(crate) fn is_remote_seat(&self, player: usize) -> bool {
        self.gamepads.borrow().is_remote_seat(player)
    }

    /// Reads Scorched Earth drive, aim, power, and fire for seat `player`
    /// (works identically for local P1/P2 controllers and remote seats).
    pub(crate) fn scorched_seat_gamepad(&self, player: usize) -> (f32, f32, f32, bool) {
        let gamepads = self.gamepads.borrow();
        let Some(pad) = gamepads.seat(player).filter(|pad| pad.connected) else {
            return (0.0, 0.0, 0.0, false);
        };
        let dpad_x = f32::from(pad.dpad_right) - f32::from(pad.dpad_left);
        let dpad_y = f32::from(pad.dpad_up) - f32::from(pad.dpad_down);
        let drive = if pad.west && (pad.dpad_left || pad.dpad_right) {
            dpad_x
        } else {
            shape_stick(pad.left_stick_x)
        };
        let rstick_x = shape_stick(pad.right_stick_x);
        let rstick_y = shape_stick(pad.right_stick_y);
        let aim = if rstick_x != 0.0 {
            rstick_x
        } else if pad.west {
            0.0
        } else {
            dpad_x
        };
        let power = if rstick_y != 0.0 { rstick_y } else { dpad_y };
        let fire = pad.south || shape_trigger(pad.right_trigger) > 0.0;
        (drive, aim, power, fire)
    }

    pub(crate) fn terrain_gamepad_tools(&self) -> TerrainGamepadTools {
        let gamepads = self.gamepads.borrow();
        gamepads.seat(0).filter(|pad| pad.connected).map_or_else(
            TerrainGamepadTools::default,
            |pad| TerrainGamepadTools {
                tunnel: pad.west,
                debug: shape_trigger(pad.left_trigger) > 0.0,
                cycle_tool: pad.north,
                cycle_view: pad.right_bumper,
            },
        )
    }

    pub(crate) fn terrain_gamepad_mining(&self) -> (Vec2, bool, f32) {
        let gamepads = self.gamepads.borrow();
        gamepads
            .seat(0)
            .filter(|pad| pad.connected)
            .map_or((Vec2::ZERO, false, 0.0), |pad| {
                (
                    Vec2::new(
                        shape_stick(pad.right_stick_x),
                        shape_stick(pad.right_stick_y),
                    ),
                    pad.left_bumper || shape_trigger(pad.right_trigger) > 0.0,
                    match (pad.dpad_up, pad.dpad_down) {
                        (true, false) => 1.0,
                        (false, true) => -1.0,
                        _ => 0.0,
                    },
                )
            })
    }

    pub(crate) fn nes_controller_buttons(&self, player: usize) -> ControllerButtons {
        let mut buttons = ControllerButtons::NONE;
        let pressed = self.pressed.borrow();
        if player == 0 {
            if pressed.contains(&GameKey::NesUp) {
                buttons |= ControllerButtons::UP;
            }
            if pressed.contains(&GameKey::NesDown) {
                buttons |= ControllerButtons::DOWN;
            }
            if pressed.contains(&GameKey::NesLeft) {
                buttons |= ControllerButtons::LEFT;
            }
            if pressed.contains(&GameKey::NesRight) {
                buttons |= ControllerButtons::RIGHT;
            }
            if pressed.contains(&GameKey::NesA) || pressed.contains(&GameKey::P1Laser) {
                buttons |= ControllerButtons::A;
            }
            if pressed.contains(&GameKey::P1Reverse) {
                buttons |= ControllerButtons::B;
            }
            if pressed.contains(&GameKey::NesSelect) {
                buttons |= ControllerButtons::SELECT;
            }
            if pressed.contains(&GameKey::NesStart) {
                buttons |= ControllerButtons::START;
            }
        }
        drop(pressed);

        let gamepads = self.gamepads.borrow();
        let Some(gamepad) = gamepads.seat(player).filter(|gamepad| gamepad.connected) else {
            return buttons;
        };
        // Some controllers report their physical D-pad as a left stick. NES
        // accepts either, with explicit D-pad input taking priority per axis.
        let (left, right) =
            nes_axis_directions(gamepad.dpad_left, gamepad.dpad_right, gamepad.left_stick_x);
        let (down, up) =
            nes_axis_directions(gamepad.dpad_down, gamepad.dpad_up, gamepad.left_stick_y);
        if up {
            buttons |= ControllerButtons::UP;
        }
        if down {
            buttons |= ControllerButtons::DOWN;
        }
        if left {
            buttons |= ControllerButtons::LEFT;
        }
        if right {
            buttons |= ControllerButtons::RIGHT;
        }
        // NES uses Nintendo's face-button positions, independent of the device's
        // reported brand or the host menu's South=confirm / East=back bindings.
        if gamepad.east {
            buttons |= ControllerButtons::A;
        }
        if gamepad.south {
            buttons |= ControllerButtons::B;
        }
        if gamepad.select {
            buttons |= ControllerButtons::SELECT;
        }
        if gamepad.start {
            buttons |= ControllerButtons::START;
        }
        buttons
    }

    /// The standalone chess buttons held now, on the keyboard and both
    /// controllers together, since whoever is to move plays with any of them.
    /// Arrows move the cursor; Enter, Space or Z confirms and X goes back. A
    /// controller's D-pad or left stick moves the cursor, and its face
    /// buttons confirm and go back as in the menus: South confirms, East goes
    /// back. Escape reaches the game through the host.
    pub(crate) fn chess_buttons(&self) -> scenario_chess::Buttons {
        use scenario_chess::{Button, Buttons};
        let mut held = Buttons::NONE;
        let pressed = self.pressed.borrow();
        for (key, button) in [
            (GameKey::NesUp, Button::Up),
            (GameKey::NesDown, Button::Down),
            (GameKey::NesLeft, Button::Left),
            (GameKey::NesRight, Button::Right),
            (GameKey::NesStart, Button::Confirm),
            (GameKey::P1Laser, Button::Confirm),
            (GameKey::NesA, Button::Confirm),
            (GameKey::P1Reverse, Button::Back),
        ] {
            if pressed.contains(&key) {
                held = held.with(button);
            }
        }
        drop(pressed);

        let gamepads = self.gamepads.borrow();
        for player in 0..2 {
            let Some(gamepad) = gamepads.seat(player).filter(|gamepad| gamepad.connected) else {
                continue;
            };
            let (left, right) =
                nes_axis_directions(gamepad.dpad_left, gamepad.dpad_right, gamepad.left_stick_x);
            let (down, up) =
                nes_axis_directions(gamepad.dpad_down, gamepad.dpad_up, gamepad.left_stick_y);
            for (on, button) in [
                (up, Button::Up),
                (down, Button::Down),
                (left, Button::Left),
                (right, Button::Right),
                (gamepad.south, Button::Confirm),
                (gamepad.east, Button::Back),
            ] {
                if on {
                    held = held.with(button);
                }
            }
        }
        held
    }

    pub(crate) fn reset_spacewars_controls(&mut self) {
        self.spacewars_controls.reset();
    }

    pub(crate) fn runtime_diagnostics_revision(&self) -> u64 {
        self.spacewars_controls.diagnostics_revision
    }

    pub(crate) fn runtime_diagnostics_text(&self) -> String {
        let mut diagnostics = Vec::new();
        if !self.spacewars_controls.player_diagnostics.is_empty() {
            diagnostics.push(self.spacewars_controls.player_diagnostics.clone());
        }
        diagnostics.extend(
            self.spacewars_controls
                .bot_diagnostics
                .iter()
                .flatten()
                .cloned(),
        );
        if diagnostics.is_empty() {
            "No active Spacewars diagnostics.".into()
        } else {
            diagnostics.join("\n\n")
        }
    }

    pub(crate) fn paused_runtime_diagnostics_text(&self) -> String {
        let mut diagnostics = self.runtime_diagnostics_text();
        diagnostics.push_str("\n\n");
        diagnostics.push_str(&self.spacewars_controls.flight_history_text());
        diagnostics
    }

    pub(crate) fn clear(&mut self) {
        self.clear_keyboard();
        self.pointer_events.clear();
        self.active_pointer = None;
        self.pizza_hands = PizzaHandsTracker::default();
    }

    fn clear_keyboard(&mut self) {
        self.pressed.borrow_mut().clear();
        self.clock_next_event_requested = false;
        self.clock_player_duck_requested = None;
        self.clock_duck_session = None;
        self.clock_duck_ready = false;
        self.clock_player_crow_requested = None;
        self.clock_crow_session = None;
        self.clock_crow_ready = false;
        self.gamepads.borrow_mut().clear_simulated();
    }

    fn handle_focus_loss(&mut self) {
        // Focus changes are routine on desktop: switching applications and
        // invoking screenshot tools both generate them. Release momentary
        // keyboard/pointer input so controls cannot stick, but leave pausing to
        // an explicit request or an actual controller disconnect.
        self.cancel_pointer();
        self.clear_keyboard();
    }

    pub(crate) fn take_pointer_events(&mut self) -> Vec<ScreenPointerEvent> {
        std::mem::take(&mut self.pointer_events)
    }

    pub(crate) fn has_pointer_cancellation(&self) -> bool {
        self.pointer_events
            .iter()
            .any(|event| event.phase == PointerPhase::Cancel)
    }

    pub(crate) fn cancel_pointer(&mut self) {
        let Some(position) = self.active_pointer.take() else {
            return;
        };
        self.pointer_events.push(ScreenPointerEvent {
            position,
            phase: PointerPhase::Cancel,
        });
    }

    pub(crate) fn discard_pointer_events(&mut self) {
        self.pointer_events.clear();
        self.active_pointer = None;
    }

    pub(crate) fn push_pointer_event(&mut self, event: ScreenPointerEvent) {
        match event.phase {
            PointerPhase::Press => {
                self.active_pointer = Some(event.position);
                self.pointer_events.push(event);
            }
            PointerPhase::Drag => {
                if self.active_pointer.is_some() {
                    self.active_pointer = Some(event.position);
                    self.pointer_events.push(event);
                }
            }
            PointerPhase::Release => {
                if self.active_pointer.take().is_some() {
                    self.pointer_events.push(event);
                }
            }
            PointerPhase::Cancel => {
                self.cancel_pointer();
            }
        }
    }

    pub(crate) fn press(&mut self, key: GameKey) {
        self.pressed.borrow_mut().insert(key);
    }

    pub(crate) fn release(&mut self, key: GameKey) {
        self.pressed.borrow_mut().remove(&key);
    }

    /// Samples this guest station's local controllers as pure held state for
    /// remote seats. Start/Select remain local to the guest's pause menu.
    pub(crate) fn remote_held_pads(&self) -> [crate::stations::remote::RemoteGamepadState; 2] {
        use crate::stations::remote::RemoteGamepadState;
        let pads = self.gamepads.borrow();
        let mut out = std::array::from_fn(|seat| {
            let Some(pad) = pads.seat(seat) else {
                return RemoteGamepadState::default();
            };
            if !pad.connected {
                return RemoteGamepadState::default();
            }
            let mut buttons = RemoteGamepadState::BIT_CONNECTED;
            if pad.dpad_up {
                buttons |= RemoteGamepadState::BIT_DPAD_UP;
            }
            if pad.dpad_down {
                buttons |= RemoteGamepadState::BIT_DPAD_DOWN;
            }
            if pad.dpad_left {
                buttons |= RemoteGamepadState::BIT_DPAD_LEFT;
            }
            if pad.dpad_right {
                buttons |= RemoteGamepadState::BIT_DPAD_RIGHT;
            }
            if pad.left_bumper {
                buttons |= RemoteGamepadState::BIT_LEFT_BUMPER;
            }
            if pad.right_bumper {
                buttons |= RemoteGamepadState::BIT_RIGHT_BUMPER;
            }
            if pad.south {
                buttons |= RemoteGamepadState::BIT_SOUTH;
            }
            if pad.east {
                buttons |= RemoteGamepadState::BIT_EAST;
            }
            if pad.north {
                buttons |= RemoteGamepadState::BIT_NORTH;
            }
            if pad.west {
                buttons |= RemoteGamepadState::BIT_WEST;
            }
            RemoteGamepadState {
                buttons,
                left_stick_x: RemoteGamepadState::pack_axis(pad.left_stick_x),
                left_stick_y: RemoteGamepadState::pack_axis(pad.left_stick_y),
                right_stick_x: RemoteGamepadState::pack_axis(pad.right_stick_x),
                right_stick_y: RemoteGamepadState::pack_axis(pad.right_stick_y),
                left_trigger: RemoteGamepadState::pack_trigger(pad.left_trigger),
                right_trigger: RemoteGamepadState::pack_trigger(pad.right_trigger),
            }
        });
        drop(pads);

        // Merge local P1 keyboard held keys onto slot 0 so desktop guests can
        // drive a remote seat without a physical gamepad.
        let mut kb_buttons = 0u16;
        if self.is_pressed(GameKey::P1TurnLeft) || self.is_pressed(GameKey::NesLeft) {
            kb_buttons |= RemoteGamepadState::BIT_DPAD_LEFT;
        }
        if self.is_pressed(GameKey::P1TurnRight) || self.is_pressed(GameKey::NesRight) {
            kb_buttons |= RemoteGamepadState::BIT_DPAD_RIGHT;
        }
        if self.is_pressed(GameKey::P1Thrust) || self.is_pressed(GameKey::NesUp) {
            kb_buttons |= RemoteGamepadState::BIT_DPAD_UP;
        }
        if self.is_pressed(GameKey::P1Brake) || self.is_pressed(GameKey::NesDown) {
            kb_buttons |= RemoteGamepadState::BIT_DPAD_DOWN;
        }
        if self.is_pressed(GameKey::P1Laser) {
            kb_buttons |= RemoteGamepadState::BIT_SOUTH;
        }
        if self.is_pressed(GameKey::P1Reverse) {
            kb_buttons |= RemoteGamepadState::BIT_EAST;
        }
        if self.is_pressed(GameKey::P1Wing) {
            kb_buttons |= RemoteGamepadState::BIT_RIGHT_BUMPER;
        }
        if self.is_pressed(GameKey::P1Cannon) {
            kb_buttons |= RemoteGamepadState::BIT_WEST;
        }
        if self.is_pressed(GameKey::TerrainDrill) {
            kb_buttons |= RemoteGamepadState::BIT_LEFT_BUMPER;
        }
        if self.is_pressed(GameKey::TerrainTool) {
            kb_buttons |= RemoteGamepadState::BIT_NORTH;
        }
        if kb_buttons != 0 {
            out[0].buttons |= RemoteGamepadState::BIT_CONNECTED | kb_buttons;
        }
        // Merge local P2 keyboard held keys onto slot 1 so two players on a
        // desktop guest can drive both assigned seats without gamepads.
        let mut p2_kb = 0u16;
        if self.is_pressed(GameKey::P2TurnLeft) {
            p2_kb |= RemoteGamepadState::BIT_DPAD_LEFT;
        }
        if self.is_pressed(GameKey::P2TurnRight) {
            p2_kb |= RemoteGamepadState::BIT_DPAD_RIGHT;
        }
        if self.is_pressed(GameKey::P2Thrust) {
            p2_kb |= RemoteGamepadState::BIT_DPAD_UP | RemoteGamepadState::BIT_SOUTH;
        }
        if self.is_pressed(GameKey::P2Brake) {
            p2_kb |= RemoteGamepadState::BIT_DPAD_DOWN;
        }
        if self.is_pressed(GameKey::P2Laser) {
            p2_kb |= RemoteGamepadState::BIT_SOUTH;
        }
        if self.is_pressed(GameKey::P2Reverse) {
            p2_kb |= RemoteGamepadState::BIT_EAST;
        }
        if self.is_pressed(GameKey::P2Wing) {
            p2_kb |= RemoteGamepadState::BIT_RIGHT_BUMPER;
        }
        if self.is_pressed(GameKey::P2Cannon) {
            p2_kb |= RemoteGamepadState::BIT_LEFT_BUMPER;
        }
        if self.is_pressed(GameKey::P2ZoomOut) {
            p2_kb |= RemoteGamepadState::BIT_WEST;
        }
        if p2_kb != 0 {
            out[1].buttons |= RemoteGamepadState::BIT_CONNECTED | p2_kb;
        }
        out
    }

    pub(crate) fn set_remote_seat_pad(
        &mut self,
        seat: usize,
        pad: Option<crate::stations::remote::RemoteGamepadState>,
    ) {
        self.gamepads
            .borrow_mut()
            .set_remote_override(seat, pad.map(gamepad_seat_from_remote));
    }

    pub(crate) fn clear_remote_seats(&mut self) {
        self.gamepads.borrow_mut().clear_remote_overrides();
    }

    pub(crate) fn set_extra_station_hands(
        &mut self,
        stations: Vec<crate::stations::remote::RemoteStationInput>,
    ) {
        self.pizza_hands.extra_stations = stations;
    }

    pub(crate) fn clear_extra_station_hands(&mut self) {
        self.pizza_hands.extra_stations.clear();
    }

    /// Maps local cabinet/gamepad controllers and any attached extra stations'
    /// controllers/pointers into scenario-level `PizzaAction::Hand` actions.
    pub(crate) fn pizza_hand_actions(&mut self) -> Vec<Action> {
        use scenario_pizza::{PizzaAction, PizzaHandAction};

        let mut actions = Vec::new();
        let local_pads: [Option<GamepadSeatInput>; 2] = {
            let pads = self.gamepads.borrow();
            [pads.seat(0).cloned(), pads.seat(1).cloned()]
        };

        let tracker = &mut self.pizza_hands;

        // Reconcile stable slot assignment (0..2) for connected extra stations.
        for slot in &mut tracker.station_slots {
            if let Some(name) = slot.as_ref()
                && !tracker.extra_stations.iter().any(|s| s.station == *name)
            {
                *slot = None;
            }
        }
        for st in &tracker.extra_stations {
            if !tracker
                .station_slots
                .iter()
                .any(|slot| slot.as_deref() == Some(st.station.as_str()))
                && let Some(empty) = tracker.station_slots.iter_mut().find(|s| s.is_none())
            {
                *empty = Some(st.station.clone());
            }
        }

        // Controller slots:
        //   0 -> hand 1 (local P1)
        //   1 -> hand 2 (local P2)
        //   2 -> hand 3 (station slot 0 P1)
        //   3 -> hand 4 (station slot 0 P2)
        //   4 -> hand 6 (station slot 1 P1)
        //   5 -> hand 7 (station slot 1 P2)
        const CTRL_HAND_IDS: [u8; 6] = [1, 2, 3, 4, 6, 7];
        let mut controller_inputs: [Option<GamepadSeatInput>; 6] = [
            local_pads[0].clone(),
            local_pads[1].clone(),
            None,
            None,
            None,
            None,
        ];
        for (slot_idx, slot_name) in tracker.station_slots.iter().enumerate() {
            let Some(name) = slot_name.as_deref() else {
                continue;
            };
            if let Some(st) = tracker.extra_stations.iter().find(|s| s.station == name) {
                let base = 2 + slot_idx * 2;
                controller_inputs[base] = Some(gamepad_seat_from_remote(st.pads[0]));
                controller_inputs[base + 1] = Some(gamepad_seat_from_remote(st.pads[1]));
            }
        }

        for (idx, pad_opt) in controller_inputs.iter().enumerate() {
            let hand_id = CTRL_HAND_IDS[idx];
            let Some(pad) = pad_opt.as_ref().filter(|p| p.connected) else {
                if tracker.active_controllers[idx] {
                    tracker.active_controllers[idx] = false;
                    tracker.last_controller_state[idx] = (0.0, 0.0, false);
                    actions.push(
                        PizzaAction::Hand(PizzaHandAction::Disconnect { hand: hand_id }).encode(),
                    );
                }
                continue;
            };
            let (mx, my, grab) = pizza_gamepad_vector(pad);
            let engaged = mx != 0.0 || my != 0.0 || grab;
            if !tracker.active_controllers[idx] && !engaged {
                continue;
            }
            let was_active = tracker.active_controllers[idx];
            tracker.active_controllers[idx] = true;
            let state = (mx, my, grab);
            if !was_active || state != tracker.last_controller_state[idx] {
                tracker.last_controller_state[idx] = state;
                actions.push(
                    PizzaAction::Hand(PizzaHandAction::Controller {
                        hand: hand_id,
                        move_x: mx,
                        move_y: my,
                        grab,
                    })
                    .encode(),
                );
            }
        }

        // Pointer slots for extra stations (hands 5 and 8).
        const PTR_HAND_IDS: [u8; 2] = [5, 8];
        for (slot_idx, slot_name) in tracker.station_slots.iter().enumerate() {
            let hand_id = PTR_HAND_IDS[slot_idx];
            let station_ptr = slot_name.as_deref().and_then(|name| {
                tracker
                    .extra_stations
                    .iter()
                    .find(|s| s.station == name)
                    .map(|s| s.pointer)
            });
            let Some(ptr) = station_ptr else {
                if tracker.remote_pointer_pressed[slot_idx] {
                    tracker.remote_pointer_pressed[slot_idx] = false;
                    actions.push(
                        PizzaAction::Hand(PizzaHandAction::Disconnect { hand: hand_id }).encode(),
                    );
                }
                continue;
            };
            let was_pressed = tracker.remote_pointer_pressed[slot_idx];
            if ptr.pressed {
                let phase = if was_pressed {
                    PointerPhase::Drag
                } else {
                    PointerPhase::Press
                };
                if !was_pressed || tracker.remote_pointer_pos[slot_idx] != (ptr.x, ptr.y) {
                    tracker.remote_pointer_pressed[slot_idx] = true;
                    tracker.remote_pointer_pos[slot_idx] = (ptr.x, ptr.y);
                    actions.push(
                        PizzaAction::Hand(PizzaHandAction::Pointer {
                            hand: hand_id,
                            position: Vec2::new(ptr.x, ptr.y),
                            phase,
                        })
                        .encode(),
                    );
                }
            } else if was_pressed {
                tracker.remote_pointer_pressed[slot_idx] = false;
                let (lx, ly) = tracker.remote_pointer_pos[slot_idx];
                actions.push(
                    PizzaAction::Hand(PizzaHandAction::Pointer {
                        hand: hand_id,
                        position: Vec2::new(lx, ly),
                        phase: PointerPhase::Release,
                    })
                    .encode(),
                );
            }
        }

        actions
    }
}

fn pizza_gamepad_vector(pad: &GamepadSeatInput) -> (f32, f32, bool) {
    let mx = match (pad.dpad_left, pad.dpad_right) {
        (true, false) => -1.0,
        (false, true) => 1.0,
        (true, true) => 0.0,
        (false, false) => shape_stick(pad.left_stick_x),
    };
    let my = match (pad.dpad_down, pad.dpad_up) {
        (true, false) => -1.0,
        (false, true) => 1.0,
        (true, true) => 0.0,
        (false, false) => shape_stick(pad.left_stick_y),
    };
    let grab = pad.south || pad.east || shape_trigger(pad.right_trigger) > 0.25;
    (mx, my, grab)
}

pub(crate) fn gamepad_seat_from_remote(
    wire: crate::stations::remote::RemoteGamepadState,
) -> GamepadSeatInput {
    use crate::stations::remote::RemoteGamepadState as R;
    let b = wire.buttons;
    GamepadSeatInput {
        connected: (b & R::BIT_CONNECTED) != 0,
        name: "Remote".into(),
        left_stick_x: R::unpack_axis(wire.left_stick_x),
        left_stick_y: R::unpack_axis(wire.left_stick_y),
        right_stick_x: R::unpack_axis(wire.right_stick_x),
        right_stick_y: R::unpack_axis(wire.right_stick_y),
        left_trigger: R::unpack_trigger(wire.left_trigger),
        right_trigger: R::unpack_trigger(wire.right_trigger),
        dpad_up: (b & R::BIT_DPAD_UP) != 0,
        dpad_down: (b & R::BIT_DPAD_DOWN) != 0,
        dpad_left: (b & R::BIT_DPAD_LEFT) != 0,
        dpad_right: (b & R::BIT_DPAD_RIGHT) != 0,
        left_bumper: (b & R::BIT_LEFT_BUMPER) != 0,
        right_bumper: (b & R::BIT_RIGHT_BUMPER) != 0,
        south: (b & R::BIT_SOUTH) != 0,
        east: (b & R::BIT_EAST) != 0,
        north: (b & R::BIT_NORTH) != 0,
        west: (b & R::BIT_WEST) != 0,
        start: false,
        select: false,
    }
}

#[derive(Debug, Clone, Copy)]
struct PlayerControlMap {
    player: usize,
    wing: GameKey,
    thrust: GameKey,
    brake: GameKey,
    reverse: GameKey,
    turn_left: GameKey,
    turn_right: GameKey,
    laser: GameKey,
    cannon: GameKey,
    zoom_in: GameKey,
    zoom_out: GameKey,
}

const P1_CONTROLS: PlayerControlMap = PlayerControlMap {
    player: 0,
    wing: GameKey::P1Wing,
    thrust: GameKey::P1Thrust,
    brake: GameKey::P1Brake,
    reverse: GameKey::P1Reverse,
    turn_left: GameKey::P1TurnLeft,
    turn_right: GameKey::P1TurnRight,
    laser: GameKey::P1Laser,
    cannon: GameKey::P1Cannon,
    zoom_in: GameKey::P1ZoomIn,
    zoom_out: GameKey::P1ZoomOut,
};

const P2_CONTROLS: PlayerControlMap = PlayerControlMap {
    player: 1,
    wing: GameKey::P2Wing,
    thrust: GameKey::P2Thrust,
    brake: GameKey::P2Brake,
    reverse: GameKey::P2Reverse,
    turn_left: GameKey::P2TurnLeft,
    turn_right: GameKey::P2TurnRight,
    laser: GameKey::P2Laser,
    cannon: GameKey::P2Cannon,
    zoom_in: GameKey::P2ZoomIn,
    zoom_out: GameKey::P2ZoomOut,
};

const FLIGHT_EVENT_INITIAL: u16 = 1 << 0;
const FLIGHT_EVENT_AVOIDANCE_CHANGED: u16 = 1 << 1;
const FLIGHT_EVENT_CONTACT_CHANGED: u16 = 1 << 2;
const FLIGHT_EVENT_ASSIST_CHANGED: u16 = 1 << 3;
const FLIGHT_EVENT_EMERGENCY_CHANGED: u16 = 1 << 4;
const FLIGHT_EVENT_FORM_CHANGED: u16 = 1 << 5;
const FLIGHT_EVENT_DOCK_CHANGED: u16 = 1 << 6;

#[derive(Debug, Clone, Copy, PartialEq)]
struct FlightEpisodeContext {
    seed: u64,
    universe_radius: u32,
    asteroid_probability_per_sec: f32,
    planets: bool,
    fps: u32,
    player_health_percent: [u32; 2],
}

impl FlightEpisodeContext {
    fn from_state(state: &SpacewarsState) -> Self {
        Self {
            seed: state.seed,
            universe_radius: state.config.universe_radius,
            asteroid_probability_per_sec: state.config.asteroid_probability_per_sec,
            planets: state.config.use_planets,
            fps: state.config.fps,
            player_health_percent: [
                state.config.players[0].health_percent,
                state.config.players[1].health_percent,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PredictedBodyApproach {
    body: AvoidanceBody,
    local_position: Vec2,
    local_velocity: Vec2,
    current_clearance: f32,
    time_to_impact: Option<f32>,
    closest_time: f32,
    closest_clearance: f32,
}

#[derive(Debug, Clone, Copy)]
struct BotFlightSample {
    seed: u64,
    tick: u64,
    events: u16,
    telemetry: BrainTelemetry,
    intent: ShipIntent,
    form: ShipForm,
    life_fraction: f32,
    wings_closed: bool,
    docked_planet: Option<PlanetId>,
    position: Vec2,
    velocity: Vec2,
    omega: f32,
    contact: Option<BodyId>,
    contact_incident: Option<BodyId>,
    predicted_approach: Option<PredictedBodyApproach>,
}

#[derive(Debug, Clone, Copy)]
struct FlightContactIncident {
    body: BodyId,
    last_seen_tick: u64,
}

#[derive(Debug, Clone, Copy)]
enum FlightEncounterTrigger {
    BodyContact(BodyId),
    EscapeAssist(Option<AvoidanceBody>),
    EmergencyEscape(Option<AvoidanceBody>),
}

impl std::fmt::Display for FlightEncounterTrigger {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BodyContact(body) => write!(formatter, "body_contact:{body:?}"),
            Self::EscapeAssist(body) => write!(formatter, "escape_assist:{body:?}"),
            Self::EmergencyEscape(body) => write!(formatter, "emergency_escape:{body:?}"),
        }
    }
}

struct FlightEncounterCapture {
    trigger: FlightEncounterTrigger,
    trigger_tick: u64,
    samples: Vec<BotFlightSample>,
    collecting: bool,
}

struct BotFlightHistory {
    context: Option<FlightEpisodeContext>,
    recent: VecDeque<BotFlightSample>,
    encounter: Option<FlightEncounterCapture>,
    last_sample_tick: Option<u64>,
    initialized: bool,
    previous_avoided_body: Option<AvoidanceBody>,
    contact_incident: Option<FlightContactIncident>,
    previous_escape_assist: bool,
    previous_emergency_assist: bool,
    previous_form: ShipForm,
    previous_docked_planet: Option<PlanetId>,
}

impl Default for BotFlightHistory {
    fn default() -> Self {
        Self {
            context: None,
            recent: VecDeque::with_capacity(FLIGHT_RECENT_CAPACITY),
            encounter: None,
            last_sample_tick: None,
            initialized: false,
            previous_avoided_body: None,
            contact_incident: None,
            previous_escape_assist: false,
            previous_emergency_assist: false,
            previous_form: ShipForm::Ship,
            previous_docked_planet: None,
        }
    }
}

impl BotFlightHistory {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.encounter.is_none()
    }

    fn record(
        &mut self,
        state: &SpacewarsState,
        observation: &ShipObservationV1,
        telemetry: BrainTelemetry,
        intent: ShipIntent,
    ) {
        let context = FlightEpisodeContext::from_state(state);
        if self.context != Some(context) {
            self.clear();
            self.context = Some(context);
        }

        let contact = state
            .body_collisions
            .iter()
            .find(|collision| collision.ship == observation.actor.index())
            .map(|collision| collision.body);
        // Accepted spaceport contact is intentionally represented in each
        // sample, but it is not a crash and should not replace a mechanical
        // encounter capture.
        let mechanical_contact = contact.filter(|body| {
            !matches!(
                (body, observation.own_ship.docked_planet),
                (BodyId::Planet(index), Some(planet)) if *index == planet.index()
            )
        });

        let previous_contact_incident = self.contact_incident.map(|incident| incident.body);
        if self.contact_incident.is_some_and(|incident| {
            state.tick.saturating_sub(incident.last_seen_tick) >= FLIGHT_CONTACT_REARM_TICKS
        }) {
            self.contact_incident = None;
        }
        let mut mechanical_contact_started = false;
        if let Some(body) = mechanical_contact {
            match self.contact_incident.as_mut() {
                Some(incident) if incident.body == body => incident.last_seen_tick = state.tick,
                _ => {
                    self.contact_incident = Some(FlightContactIncident {
                        body,
                        last_seen_tick: state.tick,
                    });
                    mechanical_contact_started = true;
                }
            }
        }
        let contact_incident = self.contact_incident.map(|incident| incident.body);

        let mut events = 0;
        if !self.initialized {
            events |= FLIGHT_EVENT_INITIAL;
        } else {
            if telemetry.avoided_body != self.previous_avoided_body {
                events |= FLIGHT_EVENT_AVOIDANCE_CHANGED;
            }
            if contact_incident != previous_contact_incident {
                events |= FLIGHT_EVENT_CONTACT_CHANGED;
            }
            if telemetry.avoidance_escape_assist != self.previous_escape_assist {
                events |= FLIGHT_EVENT_ASSIST_CHANGED;
            }
            if telemetry.avoidance_emergency_escape_assist != self.previous_emergency_assist {
                events |= FLIGHT_EVENT_EMERGENCY_CHANGED;
            }
            if observation.own_ship.form != self.previous_form {
                events |= FLIGHT_EVENT_FORM_CHANGED;
            }
            if observation.own_ship.docked_planet != self.previous_docked_planet {
                events |= FLIGHT_EVENT_DOCK_CHANGED;
            }
        }

        let escape_assist_started =
            telemetry.avoidance_escape_assist && !self.previous_escape_assist;
        let emergency_assist_started =
            telemetry.avoidance_emergency_escape_assist && !self.previous_emergency_assist;
        let sample_due = events != 0
            || self.last_sample_tick.is_none_or(|last_tick| {
                state.tick.saturating_sub(last_tick)
                    >= flight_sample_interval_ticks(state.config.fps)
            });

        self.initialized = true;
        self.previous_avoided_body = telemetry.avoided_body;
        self.previous_escape_assist = telemetry.avoidance_escape_assist;
        self.previous_emergency_assist = telemetry.avoidance_emergency_escape_assist;
        self.previous_form = observation.own_ship.form;
        self.previous_docked_planet = observation.own_ship.docked_planet;

        if !sample_due {
            return;
        }

        let ship = &state.ships[observation.actor.index()];
        let sample = BotFlightSample {
            seed: state.seed,
            tick: state.tick,
            events,
            telemetry,
            intent,
            form: observation.own_ship.form,
            life_fraction: observation.own_ship.life_fraction,
            wings_closed: observation.own_ship.wings_closed,
            docked_planet: observation.own_ship.docked_planet,
            position: ship.position,
            velocity: ship.velocity,
            omega: ship.omega,
            contact,
            contact_incident,
            predicted_approach: predicted_body_approach(observation),
        };
        self.push_recent(sample);
        self.last_sample_tick = Some(state.tick);

        let trigger = if mechanical_contact_started {
            mechanical_contact.map(FlightEncounterTrigger::BodyContact)
        } else if emergency_assist_started {
            Some(FlightEncounterTrigger::EmergencyEscape(
                telemetry.avoided_body,
            ))
        } else if escape_assist_started {
            Some(FlightEncounterTrigger::EscapeAssist(telemetry.avoided_body))
        } else {
            None
        };

        let can_start_encounter = self
            .encounter
            .as_ref()
            .is_none_or(|encounter| !encounter.collecting);
        if let Some(trigger) = trigger.filter(|_| can_start_encounter) {
            let start = self
                .recent
                .len()
                .saturating_sub(FLIGHT_ENCOUNTER_PRE_SAMPLES);
            let mut samples = Vec::with_capacity(FLIGHT_ENCOUNTER_CAPACITY);
            samples.extend(self.recent.iter().skip(start).copied());
            self.encounter = Some(FlightEncounterCapture {
                trigger,
                trigger_tick: state.tick,
                samples,
                collecting: true,
            });
        } else if let Some(encounter) = self.encounter.as_mut().filter(|encounter| {
            encounter.collecting
                && encounter
                    .samples
                    .last()
                    .is_none_or(|last| last.tick != sample.tick)
        }) {
            encounter.samples.push(sample);
            if encounter.samples.len() >= FLIGHT_ENCOUNTER_CAPACITY {
                encounter.collecting = false;
            }
        }
    }

    fn push_recent(&mut self, sample: BotFlightSample) {
        if self.recent.len() == FLIGHT_RECENT_CAPACITY {
            self.recent.pop_front();
        }
        self.recent.push_back(sample);
    }

    fn write_text(&self, player: usize, output: &mut String) {
        let _ = writeln!(
            output,
            "flight_history player={} sample_rate_hz={} sample_interval_ticks={} recent_capacity={} encounter_pre_samples={} encounter_capacity={} contact_rearm_ticks={}",
            player + 1,
            FLIGHT_SAMPLE_RATE_HZ,
            self.context
                .map_or(1, |context| flight_sample_interval_ticks(context.fps)),
            FLIGHT_RECENT_CAPACITY,
            FLIGHT_ENCOUNTER_PRE_SAMPLES,
            FLIGHT_ENCOUNTER_CAPACITY,
            FLIGHT_CONTACT_REARM_TICKS,
        );
        output.push_str(
            "flight_intent_order=(turn,thrust,brake,wings_closed,laser,cannon) prediction_horizon_seconds=5\n",
        );
        if let Some(context) = self.context {
            let _ = writeln!(
                output,
                "episode seed={} universe_radius={} asteroid_probability_per_sec={:.3} planets={} fps={} player_health_percent={:?}",
                context.seed,
                context.universe_radius,
                context.asteroid_probability_per_sec,
                context.planets,
                context.fps,
                context.player_health_percent,
            );
        }

        let encounter_last_tick = if let Some(encounter) = &self.encounter {
            let _ = writeln!(
                output,
                "encounter trigger={} trigger_tick={} collecting={} samples={}",
                encounter.trigger,
                encounter.trigger_tick,
                encounter.collecting,
                encounter.samples.len(),
            );
            for sample in &encounter.samples {
                write_flight_sample(output, sample);
            }
            encounter.samples.last().map(|sample| sample.tick)
        } else {
            None
        };

        let recent = self
            .recent
            .iter()
            .filter(|sample| encounter_last_tick.is_none_or(|tick| sample.tick > tick))
            .collect::<Vec<_>>();
        if !recent.is_empty() {
            let _ = writeln!(output, "recent samples={}", recent.len());
            for sample in recent {
                write_flight_sample(output, sample);
            }
        }
    }
}

fn flight_sample_interval_ticks(fps: u32) -> u64 {
    u64::from((fps.saturating_add(FLIGHT_SAMPLE_RATE_HZ / 2) / FLIGHT_SAMPLE_RATE_HZ).max(1))
}

fn predicted_body_approach(observation: &ShipObservationV1) -> Option<PredictedBodyApproach> {
    let mut best = observation.sun.map(|sun| {
        body_approach(
            AvoidanceBody::Sun,
            sun.local_position,
            sun.local_velocity,
            sun.radius + observation.own_ship.collision_radius,
        )
    });
    for planet in &observation.planets {
        let candidate = body_approach(
            AvoidanceBody::Planet(planet.id),
            planet.local_position,
            planet.local_velocity,
            planet.radius + observation.own_ship.collision_radius,
        );
        if best.is_none_or(|current| body_approach_precedes(candidate, current)) {
            best = Some(candidate);
        }
    }
    best
}

fn body_approach(
    body: AvoidanceBody,
    local_position: Vec2,
    local_velocity: Vec2,
    collision_radius: f32,
) -> PredictedBodyApproach {
    let speed_squared = local_velocity.length_squared();
    let current_clearance = local_position.length() - collision_radius;
    if speed_squared <= 1.0e-6 {
        return PredictedBodyApproach {
            body,
            local_position,
            local_velocity,
            current_clearance,
            time_to_impact: (current_clearance <= 0.0).then_some(0.0),
            closest_time: 0.0,
            closest_clearance: current_clearance,
        };
    }

    let closest_time = (-local_position.dot(local_velocity) / speed_squared)
        .clamp(0.0, BODY_PREDICTION_HORIZON_SECONDS);
    let closest_clearance =
        (local_position + local_velocity * closest_time).length() - collision_radius;
    let time_to_impact = if current_clearance <= 0.0 {
        Some(0.0)
    } else {
        let b = 2.0 * local_position.dot(local_velocity);
        let c = local_position.length_squared() - collision_radius * collision_radius;
        let discriminant = b * b - 4.0 * speed_squared * c;
        if discriminant < 0.0 {
            None
        } else {
            let root = (-b - discriminant.sqrt()) / (2.0 * speed_squared);
            (0.0..=BODY_PREDICTION_HORIZON_SECONDS)
                .contains(&root)
                .then_some(root)
        }
    };
    PredictedBodyApproach {
        body,
        local_position,
        local_velocity,
        current_clearance,
        time_to_impact,
        closest_time,
        closest_clearance,
    }
}

fn body_approach_precedes(
    candidate: PredictedBodyApproach,
    current: PredictedBodyApproach,
) -> bool {
    match (candidate.time_to_impact, current.time_to_impact) {
        (Some(candidate_time), Some(current_time)) => candidate_time < current_time,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => candidate.closest_clearance < current.closest_clearance,
    }
}

fn write_flight_sample(output: &mut String, sample: &BotFlightSample) {
    let prediction = sample.predicted_approach;
    let _ = writeln!(
        output,
        "flight tick={} seed={} events={} form={:?} life={:.3} pos=({:.2},{:.2}) vel=({:.2},{:.2}) speed={:.2} omega={:.3} wings={} dock={:?} contact={:?} contact_incident={:?} strategy={:?} strategy_planet={:?} strategy_score={} strategy_age={} strategy_reason={:?} brain={:?} brain_planet={:?} port={:?} hazard={:?} avoid={:?} clearance={} outward={} predictive={} avoid_closest_time={} avoid_predicted_clearance={} avoid_age={} stalled={} assist={} emergency={} target_distance={:.3} heading={:.3} desired_speed={:.3} relative_speed={:.3} predict={:?} body_pos=({},{}) body_vel=({},{}) predict_clearance={} impact_time={} closest_time={} closest_clearance={} intent=({:.2},{:.2},{:.2},{},{},{})",
        sample.tick,
        sample.seed,
        flight_event_text(sample.events),
        sample.form,
        sample.life_fraction,
        sample.position.x,
        sample.position.y,
        sample.velocity.x,
        sample.velocity.y,
        sample.velocity.length(),
        sample.omega,
        sample.wings_closed,
        sample.docked_planet,
        sample.contact,
        sample.contact_incident,
        sample.telemetry.strategy.goal,
        sample.telemetry.strategy.target_planet,
        optional_f32(sample.telemetry.strategy.selected_score),
        sample.telemetry.strategy.age_ticks,
        sample.telemetry.strategy.selection_reason,
        sample.telemetry.goal,
        sample.telemetry.target_planet,
        sample.telemetry.port_phase,
        sample.telemetry.hazard,
        sample.telemetry.avoided_body,
        optional_f32(sample.telemetry.avoidance_surface_clearance),
        optional_f32(sample.telemetry.avoidance_outward_speed),
        sample.telemetry.avoidance_predictive,
        optional_f32(sample.telemetry.avoidance_seconds_until_closest),
        optional_f32(sample.telemetry.avoidance_predicted_surface_clearance),
        sample.telemetry.avoidance_age_ticks,
        sample.telemetry.avoidance_stalled_ticks,
        sample.telemetry.avoidance_escape_assist,
        sample.telemetry.avoidance_emergency_escape_assist,
        sample.telemetry.target_distance,
        sample.telemetry.heading_error,
        sample.telemetry.desired_speed,
        sample.telemetry.relative_speed,
        prediction.map(|approach| approach.body),
        optional_f32(prediction.map(|approach| approach.local_position.x)),
        optional_f32(prediction.map(|approach| approach.local_position.y)),
        optional_f32(prediction.map(|approach| approach.local_velocity.x)),
        optional_f32(prediction.map(|approach| approach.local_velocity.y)),
        optional_f32(prediction.map(|approach| approach.current_clearance)),
        optional_f32(prediction.and_then(|approach| approach.time_to_impact)),
        optional_f32(prediction.map(|approach| approach.closest_time)),
        optional_f32(prediction.map(|approach| approach.closest_clearance)),
        sample.intent.turn,
        sample.intent.thrust,
        sample.intent.brake,
        sample.intent.wings_closed,
        sample.intent.laser,
        sample.intent.cannon,
    );
}

fn flight_event_text(events: u16) -> String {
    let names = [
        (FLIGHT_EVENT_INITIAL, "initial"),
        (FLIGHT_EVENT_AVOIDANCE_CHANGED, "avoidance"),
        (FLIGHT_EVENT_CONTACT_CHANGED, "contact"),
        (FLIGHT_EVENT_ASSIST_CHANGED, "assist"),
        (FLIGHT_EVENT_EMERGENCY_CHANGED, "emergency"),
        (FLIGHT_EVENT_FORM_CHANGED, "form"),
        (FLIGHT_EVENT_DOCK_CHANGED, "dock"),
    ];
    let mut output = String::new();
    for (flag, name) in names {
        if events & flag == 0 {
            continue;
        }
        if !output.is_empty() {
            output.push('|');
        }
        output.push_str(name);
    }
    if output.is_empty() {
        output.push('-');
    }
    output
}

fn optional_f32(value: Option<f32>) -> String {
    value.map_or_else(|| "-".into(), |value| format!("{value:.3}"))
}

struct SpacewarsControls {
    seats: [ControlSeat; 2],
    rule_brains: [Box<dyn ShipBrain>; 2],
    brain_contexts: [Option<BrainReset>; 2],
    active_sources: [SpacewarsControlMode; 2],
    encoder: ShipIntentEncoder,
    player_diagnostics: String,
    last_body_impacts: [Option<RecordedBodyImpact>; 2],
    bot_diagnostics: [Option<String>; 2],
    flight_histories: [BotFlightHistory; 2],
    diagnostics_revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RecordedBodyImpact {
    tick: u64,
    impact: BodyImpact,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum SpacewarsControlMode {
    #[default]
    Human,
    RuleBot,
    Benchmark,
}

impl SpacewarsControls {
    fn new(pressed: SharedKeyboardState, gamepads: SharedGamepadInput) -> Self {
        let mut p1 = ControlSeat::with_source(KeyboardSource::new(
            Rc::clone(&pressed),
            Rc::clone(&gamepads),
            P1_CONTROLS,
        ));
        p1.add_source(GamepadSource::new(Rc::clone(&gamepads), 0));
        let mut p2 = ControlSeat::with_source(KeyboardSource::new(
            pressed,
            Rc::clone(&gamepads),
            P2_CONTROLS,
        ));
        p2.add_source(GamepadSource::new(gamepads, 1));
        Self {
            seats: [p1, p2],
            rule_brains: std::array::from_fn(|_| DEFAULT_BUILT_IN_POLICY.create()),
            brain_contexts: [None, None],
            active_sources: [SpacewarsControlMode::Human; 2],
            encoder: ShipIntentEncoder::default(),
            player_diagnostics: String::new(),
            last_body_impacts: [None; 2],
            bot_diagnostics: std::array::from_fn(|_| None),
            flight_histories: std::array::from_fn(|_| BotFlightHistory::default()),
            diagnostics_revision: 0,
        }
    }

    fn actions(
        &mut self,
        state: &SpacewarsState,
        benchmark_active: bool,
        bot_players: [bool; 2],
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut intents = [ShipIntent::default(); 2];
        let mut modes = [SpacewarsControlMode::Human; 2];
        for (player, bot_player) in bot_players.into_iter().enumerate() {
            let mode = if benchmark_active {
                SpacewarsControlMode::Benchmark
            } else if bot_player {
                SpacewarsControlMode::RuleBot
            } else {
                SpacewarsControlMode::Human
            };
            modes[player] = mode;

            if mode != SpacewarsControlMode::RuleBot
                && self.bot_diagnostics[player].take().is_some()
            {
                self.flight_histories[player].clear();
                self.diagnostics_revision = self.diagnostics_revision.wrapping_add(1);
            }

            // Always send a neutral frame before a different source can take
            // over. Besides making live handoff predictable, this releases any
            // held laser/thrust state left by the previous source.
            let intent = if self.active_sources[player] != mode {
                self.active_sources[player] = mode;
                self.brain_contexts[player] = None;
                ShipIntent::default()
            } else {
                match mode {
                    SpacewarsControlMode::Human => self.seats[player].intent(),
                    SpacewarsControlMode::RuleBot => self.rule_bot_intent(state, player),
                    SpacewarsControlMode::Benchmark => {
                        SpacewarsScenario::benchmark_intent(state, player)
                    }
                }
            };
            intents[player] = intent;
            actions.extend(self.encoder.encode(player, intent));
        }
        self.update_player_diagnostics(state, modes, intents);
        actions
    }

    fn update_player_diagnostics(
        &mut self,
        state: &SpacewarsState,
        modes: [SpacewarsControlMode; 2],
        intents: [ShipIntent; 2],
    ) {
        for impact in &state.body_impacts {
            if let Some(last_impact) = self.last_body_impacts.get_mut(impact.ship) {
                *last_impact = Some(RecordedBodyImpact {
                    tick: state.tick,
                    impact: *impact,
                });
            }
        }

        // Keep the status command inexpensive while never dropping the
        // one-tick event that explains a real collision.
        if !state.tick.is_multiple_of(6) && state.body_impacts.is_empty() {
            return;
        }

        self.player_diagnostics.clear();
        for player in 0..state.ships.len() {
            if player > 0 {
                self.player_diagnostics.push('\n');
            }
            let ship = &state.ships[player];
            let life_fraction = if ship.life_max > 0.0 {
                (ship.life / ship.life_max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let landing = state
                .spaceport_contacts
                .iter()
                .find(|contact| contact.ship == player)
                .map_or_else(
                    || "none".into(),
                    |contact| format!("planet={} phase={:?}", contact.planet, contact.phase),
                );
            let body_contacts = state
                .body_collisions
                .iter()
                .filter(|contact| contact.ship == player)
                .map(|contact| format!("{:?}", contact.body))
                .collect::<Vec<_>>()
                .join(",");
            let last_impact = self.last_body_impacts[player].map_or_else(
                || "none".into(),
                |recorded| {
                    format!(
                        "tick={} body={:?} speed={:.3} damage={:.3}",
                        recorded.tick,
                        recorded.impact.body,
                        recorded.impact.speed,
                        recorded.impact.damage,
                    )
                },
            );
            let intent = intents[player];
            let _ = write!(
                self.player_diagnostics,
                "player={} control={} tick={} form={:?} life_fraction={:.3} position={:?} velocity={:?} omega={:.3}\nintent turn={:.3} thrust={:.3} brake={:.3} wings_closed={} laser={} cannon={}\nlanding={landing} body_contacts=[{body_contacts}] last_body_impact={last_impact}",
                player + 1,
                modes[player].label(),
                state.tick,
                ship.form,
                life_fraction,
                ship.position,
                ship.velocity,
                ship.omega,
                intent.turn,
                intent.thrust,
                intent.brake,
                intent.wings_closed,
                intent.laser,
                intent.cannon,
            );
        }
        self.diagnostics_revision = self.diagnostics_revision.wrapping_add(1);
    }

    fn rule_bot_intent(&mut self, state: &SpacewarsState, player: usize) -> ShipIntent {
        let Some(actor) = PlayerId::from_index(player) else {
            return ShipIntent::default();
        };
        let context = BrainReset {
            actor,
            episode_seed: state.seed,
        };
        if self.brain_contexts[player] != Some(context) {
            self.rule_brains[player].reset(context);
            self.brain_contexts[player] = Some(context);
        }
        let Some(observation) =
            SpacewarsScenario::observe_ship(state, actor, ShipSensorProfile::FullMapRadar)
        else {
            return ShipIntent::default();
        };
        let intent = self.rule_brains[player].intent(&observation);
        let telemetry = self.rule_brains[player].telemetry();
        self.flight_histories[player].record(state, &observation, telemetry, intent);
        if state.tick.is_multiple_of(60) {
            let target_planet = telemetry.target_planet.and_then(|target| {
                observation
                    .planets
                    .iter()
                    .find(|planet| planet.id == target)
            });
            tracing::debug!(
                player = player + 1,
                seed = state.seed,
                tick = state.tick,
                strategy_goal = ?telemetry.strategy.goal,
                strategy_target = ?telemetry.strategy.target,
                strategy_target_planet = ?telemetry.strategy.target_planet,
                strategy_score = ?telemetry.strategy.selected_score,
                strategy_age_ticks = telemetry.strategy.age_ticks,
                strategy_reason = ?telemetry.strategy.selection_reason,
                strategy_scores = ?telemetry.strategy.scores,
                goal = ?telemetry.goal,
                target = ?telemetry.target,
                target_planet = ?telemetry.target_planet,
                port_phase = ?telemetry.port_phase,
                hazard = ?telemetry.hazard,
                avoided_body = ?telemetry.avoided_body,
                avoidance_surface_clearance = ?telemetry.avoidance_surface_clearance,
                avoidance_outward_speed = ?telemetry.avoidance_outward_speed,
                avoidance_predictive = telemetry.avoidance_predictive,
                avoidance_seconds_until_closest = ?telemetry.avoidance_seconds_until_closest,
                avoidance_predicted_surface_clearance = ?telemetry
                    .avoidance_predicted_surface_clearance,
                avoidance_age_ticks = telemetry.avoidance_age_ticks,
                avoidance_stalled_ticks = telemetry.avoidance_stalled_ticks,
                avoidance_escape_assist = telemetry.avoidance_escape_assist,
                avoidance_emergency_escape_assist = telemetry
                    .avoidance_emergency_escape_assist,
                life_fraction = observation.own_ship.life_fraction,
                distance = telemetry.target_distance,
                heading_error = telemetry.heading_error,
                desired_speed = telemetry.desired_speed,
                relative_speed = telemetry.relative_speed,
                docked_planet = ?observation.own_ship.docked_planet,
                planet_owner = ?target_planet.and_then(|planet| planet.owner),
                capturing_player = ?target_planet.and_then(|planet| planet.capturing_player),
                capture_progress = target_planet.map_or(0.0, |planet| planet.capture_progress),
                ?intent,
                "Spacewars rule-bot telemetry."
            );
            let avoidance_surface_clearance = telemetry
                .avoidance_surface_clearance
                .map_or_else(|| "none".into(), |clearance| format!("{clearance:.3}"));
            let avoidance_outward_speed = telemetry
                .avoidance_outward_speed
                .map_or_else(|| "none".into(), |speed| format!("{speed:.3}"));
            let avoidance_seconds_until_closest = telemetry
                .avoidance_seconds_until_closest
                .map_or_else(|| "none".into(), |seconds| format!("{seconds:.3}"));
            let avoidance_predicted_surface_clearance = telemetry
                .avoidance_predicted_surface_clearance
                .map_or_else(|| "none".into(), |clearance| format!("{clearance:.3}"));
            let target = target_planet.map_or_else(
                || "none".into(),
                |planet| {
                    format!(
                        "id={:?} owner={:?} capturing={:?} progress={:.3} radius={:.3} center_local={:?} port_local={:?} port_velocity_local={:?} surface_clearance={:.3}",
                        planet.id,
                        planet.owner,
                        planet.capturing_player,
                        planet.capture_progress,
                        planet.radius,
                        planet.local_position,
                        planet.local_spaceport_position,
                        planet.local_spaceport_velocity,
                        planet.local_position.length()
                            - planet.radius
                            - observation.own_ship.collision_radius,
                    )
                },
            );
            let docked = observation.own_ship.docked_planet.map_or_else(
                || "none".into(),
                |docked| {
                    observation
                        .planets
                        .iter()
                        .find(|planet| planet.id == docked)
                        .map_or_else(
                            || format!("id={docked:?} observation=missing"),
                            |planet| {
                                format!(
                                    "id={:?} owner={:?} surface_clearance={:.3} port_distance={:.3}",
                                    planet.id,
                                    planet.owner,
                                    planet.local_position.length()
                                        - planet.radius
                                        - observation.own_ship.collision_radius,
                                    planet.local_spaceport_position.length(),
                                )
                            },
                        )
                },
            );
            let ship = &state.ships[player];
            self.bot_diagnostics[player] = Some(format!(
                "player={} seed={} tick={} planets={} winner={:?}\nstrategy goal={:?} target={:?} target_planet={:?} score={:?} age_ticks={} reason={:?} scores={:?}\nbrain goal={:?} target={:?} target_planet={:?} phase={:?} hazard={:?} avoided_body={:?} avoidance_surface_clearance={} avoidance_outward_speed={} avoidance_predictive={} avoidance_seconds_until_closest={} avoidance_predicted_surface_clearance={} avoidance_age_ticks={} avoidance_stalled_ticks={} avoidance_escape_assist={} avoidance_emergency_escape_assist={} distance={:.3} heading_error={:.3} desired_speed={:.3} relative_speed={:.3}\nintent turn={:.3} thrust={:.3} brake={:.3} wings_closed={} laser={} cannon={}\nship form={:?} life_fraction={:.3} position={:?} velocity={:?} omega={:.3} observed_wings_closed={} docked_planet={:?}\ntarget {target}\ndocked {docked}",
                player + 1,
                state.seed,
                state.tick,
                state.players[player].planet_count,
                state.winner,
                telemetry.strategy.goal,
                telemetry.strategy.target,
                telemetry.strategy.target_planet,
                telemetry.strategy.selected_score,
                telemetry.strategy.age_ticks,
                telemetry.strategy.selection_reason,
                telemetry.strategy.scores,
                telemetry.goal,
                telemetry.target,
                telemetry.target_planet,
                telemetry.port_phase,
                telemetry.hazard,
                telemetry.avoided_body,
                avoidance_surface_clearance,
                avoidance_outward_speed,
                telemetry.avoidance_predictive,
                avoidance_seconds_until_closest,
                avoidance_predicted_surface_clearance,
                telemetry.avoidance_age_ticks,
                telemetry.avoidance_stalled_ticks,
                telemetry.avoidance_escape_assist,
                telemetry.avoidance_emergency_escape_assist,
                telemetry.target_distance,
                telemetry.heading_error,
                telemetry.desired_speed,
                telemetry.relative_speed,
                intent.turn,
                intent.thrust,
                intent.brake,
                intent.wings_closed,
                intent.laser,
                intent.cannon,
                observation.own_ship.form,
                observation.own_ship.life_fraction,
                ship.position,
                ship.velocity,
                ship.omega,
                observation.own_ship.wings_closed,
                observation.own_ship.docked_planet,
            ));
            self.diagnostics_revision = self.diagnostics_revision.wrapping_add(1);
        }
        intent
    }

    fn flight_history_text(&self) -> String {
        let mut output = String::new();
        let mut found = false;
        for (player, history) in self.flight_histories.iter().enumerate() {
            if history.is_empty() {
                continue;
            }
            if found {
                output.push('\n');
            }
            history.write_text(player, &mut output);
            found = true;
        }
        if !found {
            output.push_str("No rule-bot flight history captured.");
        }
        output
    }

    fn reset(&mut self) {
        self.encoder.reset();
        self.rule_brains = std::array::from_fn(|_| DEFAULT_BUILT_IN_POLICY.create());
        self.brain_contexts = [None, None];
        self.active_sources = [SpacewarsControlMode::Human; 2];
        self.player_diagnostics.clear();
        self.last_body_impacts = [None; 2];
        self.bot_diagnostics = std::array::from_fn(|_| None);
        self.flight_histories = std::array::from_fn(|_| BotFlightHistory::default());
        self.diagnostics_revision = self.diagnostics_revision.wrapping_add(1);
    }
}

impl SpacewarsControlMode {
    const fn label(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::RuleBot => "rule_bot",
            Self::Benchmark => "benchmark",
        }
    }
}

trait ControlSource {
    fn intent(&mut self) -> ShipIntent;
}

struct ControlSeat {
    sources: Vec<Box<dyn ControlSource>>,
}

impl ControlSeat {
    fn with_source(source: impl ControlSource + 'static) -> Self {
        Self {
            sources: vec![Box::new(source)],
        }
    }

    fn add_source(&mut self, source: impl ControlSource + 'static) {
        self.sources.push(Box::new(source));
    }

    fn intent(&mut self) -> ShipIntent {
        self.sources
            .iter_mut()
            .fold(ShipIntent::default(), |intent, source| {
                intent.merged_with(source.intent())
            })
    }
}

struct KeyboardSource {
    pressed: SharedKeyboardState,
    gamepads: SharedGamepadInput,
    controls: PlayerControlMap,
}

impl KeyboardSource {
    fn new(
        pressed: SharedKeyboardState,
        gamepads: SharedGamepadInput,
        controls: PlayerControlMap,
    ) -> Self {
        Self {
            pressed,
            gamepads,
            controls,
        }
    }
}

impl ControlSource for KeyboardSource {
    fn intent(&mut self) -> ShipIntent {
        if self.gamepads.borrow().is_remote_seat(self.controls.player) {
            return ShipIntent::default();
        }
        let pressed = self.pressed.borrow();
        let thrust = if pressed.contains(&self.controls.thrust) {
            1.0
        } else if pressed.contains(&self.controls.reverse) {
            -1.0
        } else {
            0.0
        };
        let turn = if pressed.contains(&self.controls.turn_left) {
            -1.0
        } else if pressed.contains(&self.controls.turn_right) {
            1.0
        } else {
            0.0
        };
        ShipIntent {
            turn,
            thrust,
            brake: if pressed.contains(&self.controls.brake) {
                1.0
            } else {
                0.0
            },
            wings_closed: pressed.contains(&self.controls.wing),
            laser: pressed.contains(&self.controls.laser),
            cannon: pressed.contains(&self.controls.cannon),
        }
    }
}

struct GamepadSource {
    gamepads: SharedGamepadInput,
    seat: usize,
}

impl GamepadSource {
    fn new(gamepads: SharedGamepadInput, seat: usize) -> Self {
        Self { gamepads, seat }
    }
}

impl ControlSource for GamepadSource {
    fn intent(&mut self) -> ShipIntent {
        let gamepads = self.gamepads.borrow();
        let Some(gamepad) = gamepads.seat(self.seat) else {
            return ShipIntent::default();
        };
        if !gamepad.connected {
            return ShipIntent::default();
        }

        let turn = if gamepad.dpad_left {
            -1.0
        } else if gamepad.dpad_right {
            1.0
        } else {
            shape_stick(gamepad.left_stick_x)
        };
        let forward_thrust = if gamepad.dpad_up {
            1.0
        } else {
            shape_trigger(gamepad.right_trigger)
        };
        let brake = if gamepad.dpad_down {
            1.0
        } else {
            shape_trigger(gamepad.left_trigger)
        };
        ShipIntent {
            turn,
            thrust: if gamepad.east { -1.0 } else { forward_thrust },
            brake,
            wings_closed: gamepad.right_bumper,
            laser: gamepad.south,
            cannon: gamepad.west,
        }
    }
}

const STICK_DEADZONE: f32 = 0.15;
const TRIGGER_DEADZONE: f32 = 0.05;
const NES_STICK_DIRECTION_THRESHOLD: f32 = 0.5;

fn nes_axis_directions(negative: bool, positive: bool, stick: f32) -> (bool, bool) {
    if negative || positive || !stick.is_finite() {
        return (negative, positive);
    }
    // Use normalized travel directly: analog movement's response curve is
    // inappropriate for a digital NES button. A centered/drifting stick is idle.
    (
        stick <= -NES_STICK_DIRECTION_THRESHOLD,
        stick >= NES_STICK_DIRECTION_THRESHOLD,
    )
}

pub(crate) fn shape_stick(value: f32) -> f32 {
    shape_axis(value, STICK_DEADZONE, true)
}

pub(crate) fn shape_trigger(value: f32) -> f32 {
    shape_axis(value.clamp(0.0, 1.0), TRIGGER_DEADZONE, false)
}

fn shape_axis(value: f32, deadzone: f32, signed: bool) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let value = if signed {
        value.clamp(-1.0, 1.0)
    } else {
        value.clamp(0.0, 1.0)
    };
    let magnitude = value.abs();
    if magnitude <= deadzone {
        return 0.0;
    }

    let normalized = (magnitude - deadzone) / (1.0 - deadzone);
    normalized * normalized * value.signum()
}

fn mapped_key_event(event: &WindowEvent) -> Option<(GameKey, ElementState)> {
    let WindowEvent::KeyboardInput { event, .. } = event else {
        return None;
    };
    if event.repeat {
        return None;
    }

    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    game_key_from_key_code(code).map(|key| (key, event.state))
}

fn game_key_from_key_code(code: KeyCode) -> Option<GameKey> {
    match code {
        KeyCode::KeyR => Some(GameKey::Reset),
        KeyCode::KeyP => Some(GameKey::Pause),
        KeyCode::KeyB => Some(GameKey::Benchmark),
        KeyCode::Escape => Some(GameKey::Back),
        KeyCode::KeyC | KeyCode::F1 => Some(GameKey::Controls),
        KeyCode::F9 => Some(GameKey::NesAiResume),
        KeyCode::KeyQ => Some(GameKey::ReturnLauncher),
        KeyCode::ArrowUp => Some(GameKey::NesUp),
        KeyCode::ArrowDown => Some(GameKey::NesDown),
        KeyCode::ArrowLeft => Some(GameKey::NesLeft),
        KeyCode::ArrowRight => Some(GameKey::NesRight),
        KeyCode::KeyZ => Some(GameKey::NesA),
        KeyCode::Tab => Some(GameKey::NesSelect),
        KeyCode::Enter => Some(GameKey::NesStart),
        KeyCode::ShiftLeft => Some(GameKey::ClockRunLeft),
        KeyCode::ShiftRight => Some(GameKey::ClockRunRight),
        KeyCode::KeyE => Some(GameKey::TerrainDrill),
        KeyCode::KeyF => Some(GameKey::SurfaceClaim),
        KeyCode::KeyT => Some(GameKey::TerrainTool),
        KeyCode::KeyV => Some(GameKey::TerrainView),
        KeyCode::KeyJ => Some(GameKey::P1Wing),
        KeyCode::KeyW => Some(GameKey::P1Thrust),
        KeyCode::KeyS => Some(GameKey::P1Brake),
        KeyCode::KeyX => Some(GameKey::P1Reverse),
        KeyCode::KeyA => Some(GameKey::P1TurnLeft),
        KeyCode::KeyD => Some(GameKey::P1TurnRight),
        KeyCode::Space => Some(GameKey::P1Laser),
        KeyCode::KeyK => Some(GameKey::P1Cannon),
        KeyCode::KeyU => Some(GameKey::P1ZoomIn),
        KeyCode::KeyI => Some(GameKey::P1ZoomOut),
        KeyCode::PageDown => Some(GameKey::P2Wing),
        KeyCode::Numpad8 => Some(GameKey::P2Thrust),
        KeyCode::Numpad5 => Some(GameKey::P2Brake),
        KeyCode::Numpad2 => Some(GameKey::P2Reverse),
        KeyCode::Numpad4 => Some(GameKey::P2TurnLeft),
        KeyCode::Numpad6 => Some(GameKey::P2TurnRight),
        KeyCode::Delete => Some(GameKey::P2Laser),
        KeyCode::End => Some(GameKey::P2Cannon),
        KeyCode::Insert => Some(GameKey::P2ZoomIn),
        KeyCode::Home => Some(GameKey::P2ZoomOut),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use engine_core::SpacewarsConfig;
    use scenario_spacewars::{
        BodyCollision, SpaceportContact, SpaceportContactPhase, SpacewarsAction as ScenarioAction,
        SpacewarsActionKind,
    };

    fn decoded(actions: &[Action]) -> Vec<ScenarioAction> {
        actions.iter().filter_map(ScenarioAction::decode).collect()
    }

    fn has_action(actions: &[ScenarioAction], player: usize, kind: SpacewarsActionKind) -> bool {
        actions
            .iter()
            .any(|action| action.player() == player && action.kind() == kind)
    }

    fn take_spacewars_actions(input: &mut ClientInput) -> Vec<Action> {
        let state = SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 0);
        input.actions_for_spacewars(&state, false, [false; 2])
    }

    fn tank_input(input: &ClientInput, seat: usize) -> SurfaceTankAction {
        input.surface_tank_input(seat, input.surface_pilot_input(seat, SurfaceKeys::InTank))
    }

    #[test]
    fn tank_remaps_each_seats_ship_keys_without_driving_while_aiming() {
        use KeyCode::*;
        for (seat, keys) in [
            [KeyJ, KeyA, KeyD, Space, KeyS, KeyE, KeyK],
            [PageDown, Numpad4, Numpad6, Numpad8, Numpad5, End, Home],
        ]
        .into_iter()
        .enumerate()
        {
            let mut input = ClientInput::default();
            let [wing, left, right, thrust, brake, laser, missile] =
                keys.map(|key| game_key_from_key_code(key).unwrap());
            input.press(right);
            input.press(laser);
            assert_eq!(
                tank_input(&input, seat),
                SurfaceTankAction {
                    drive: 1.0,
                    fire: true,
                    ..Default::default()
                }
            );
            input.press(wing);
            input.press(thrust);
            assert_eq!(
                tank_input(&input, seat),
                SurfaceTankAction {
                    aim: 1.0,
                    power: 1.0,
                    fire: true,
                    ..Default::default()
                }
            );
            assert_eq!(tank_input(&input, 1 - seat), SurfaceTankAction::default());
            for key in [right, thrust, laser] {
                input.release(key);
            }
            assert_eq!(tank_input(&input, seat), SurfaceTankAction::default());
            for key in [left, brake, missile] {
                input.press(key);
            }
            assert_eq!(
                tank_input(&input, seat),
                SurfaceTankAction {
                    aim: -1.0,
                    power: -1.0,
                    fire: true,
                    ..Default::default()
                }
            );
            input.release(wing);
            assert!(tank_input(&input, seat).brake);
        }
    }

    #[test]
    fn tank_keeps_arrow_aim_separate_from_driving_and_braking() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1TurnRight);
        input.press(GameKey::NesLeft);
        input.press(GameKey::NesDown);
        assert_eq!(
            tank_input(&input, 0),
            SurfaceTankAction {
                drive: 1.0,
                aim: -1.0,
                power: -1.0,
                ..Default::default()
            }
        );
    }

    #[test]
    fn tank_control_maps_each_assigned_pad_and_its_wing_modifier_independently() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(Rc::clone(&pads));
        for seat in 0..2 {
            pads.borrow_mut().simulate(
                seat,
                InputButton::LeftShoulder,
                Instant::now() + std::time::Duration::from_secs(1),
            );
            let simulated = tank_input(&input, seat);
            assert!(simulated.fire && !simulated.pad_connected);
            pads.borrow_mut().clear_simulated();
            let pad = GamepadSeatInput {
                connected: true,
                dpad_right: true,
                dpad_down: true,
                left_bumper: true,
                ..Default::default()
            };
            pads.borrow_mut().set_seat(seat, pad.clone());
            let driving = tank_input(&input, seat);
            assert!(driving.drive == 1.0 && driving.brake && driving.fire);
            pads.borrow_mut().set_seat(
                seat,
                GamepadSeatInput {
                    right_bumper: true,
                    ..pad
                },
            );
            let aiming = tank_input(&input, seat);
            assert!(
                aiming.drive == 0.0
                    && !aiming.brake
                    && aiming.aim == 1.0
                    && aiming.power == -1.0
                    && aiming.fire
            );
            let mut pad = GamepadSeatInput {
                connected: true,
                right_bumper: true,
                left_stick_x: -1.0,
                left_stick_y: 1.0,
                west: true,
                ..Default::default()
            };
            pads.borrow_mut().set_seat(seat, pad.clone());
            assert_eq!(
                tank_input(&input, seat),
                SurfaceTankAction {
                    aim: -1.0,
                    power: 1.0,
                    fire: true,
                    pad_connected: true,
                    ..Default::default()
                }
            );
            pad.left_stick_y = 0.0;
            pad.south = true;
            pads.borrow_mut().set_seat(seat, pad);
            assert_eq!(tank_input(&input, seat).power, 1.0);
            assert_eq!(tank_input(&input, 1 - seat), SurfaceTankAction::default());
            pads.borrow_mut().set_seat(seat, Default::default());
            assert_eq!(tank_input(&input, seat), SurfaceTankAction::default());
        }
    }

    #[test]
    fn pointer_cancel_uses_the_last_active_position_once() {
        let mut input = ClientInput::default();
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(10.0, 20.0),
            phase: PointerPhase::Press,
        });
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(30.0, 40.0),
            phase: PointerPhase::Drag,
        });
        input.take_pointer_events();

        input.cancel_pointer();
        input.cancel_pointer();

        assert_eq!(
            input.take_pointer_events(),
            vec![ScreenPointerEvent {
                position: RenderPoint::new(30.0, 40.0),
                phase: PointerPhase::Cancel,
            }]
        );
    }

    #[test]
    fn clearing_keyboard_state_preserves_pointer_cancellation() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1Thrust);
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(10.0, 20.0),
            phase: PointerPhase::Press,
        });
        input.take_pointer_events();
        input.cancel_pointer();

        input.clear_keyboard();

        assert!(!input.pressed.borrow().contains(&GameKey::P1Thrust));
        assert!(input.has_pointer_cancellation());
    }

    #[test]
    fn focus_loss_releases_controls_without_requesting_a_host_pause() {
        let mut input = ClientInput::default();
        input.press(GameKey::NesA);
        input.press(GameKey::TerrainDrill);
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(10.0, 20.0),
            phase: PointerPhase::Press,
        });
        input.take_pointer_events();

        input.handle_focus_loss();

        assert_eq!(input.nes_controller_buttons(0), ControllerButtons::NONE);
        assert!(!input.is_pressed(GameKey::TerrainDrill));
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyE),
            Some(GameKey::TerrainDrill)
        );
        assert!(input.has_pointer_cancellation());
        assert!(!input.take_force_pause_requested());
    }

    /// A window losing focus lets go of the Clock's duck too: a controller
    /// held through it moves the duck only once it has let go (#411).
    #[test]
    fn focus_loss_makes_the_clock_duck_wait_for_its_controller_to_let_go() {
        let (input, gamepads) = new_shared_input();
        let pad = |right: bool| GamepadSeatInput {
            connected: true,
            dpad_right: right,
            ..GamepadSeatInput::default()
        };
        let session = Some((7, 2));
        let walk = || {
            let duck = input.borrow_mut().clock_duck_input(session).unwrap();
            duck.move_milli
        };
        gamepads.borrow_mut().set_seat(1, pad(false));
        assert_eq!(walk(), 0);
        gamepads.borrow_mut().set_seat(1, pad(true));
        assert_eq!(walk(), 1000);

        input.borrow_mut().handle_focus_loss();
        assert_eq!(walk(), 0);
        gamepads.borrow_mut().set_seat(1, pad(false));
        assert_eq!(walk(), 0);
        gamepads.borrow_mut().set_seat(1, pad(true));
        assert_eq!(walk(), 1000);
    }

    #[test]
    fn keyboard_source_emits_changed_full_scale_setpoints() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1Wing);
        input.press(GameKey::P1Thrust);

        let actions = decoded(&take_spacewars_actions(&mut input));
        assert!(actions.contains(&ScenarioAction::SetWings {
            player: 0,
            closed: true,
        }));
        assert!(actions.contains(&ScenarioAction::SetThrust {
            player: 0,
            amount: 1.0,
        }));

        input.release(GameKey::P1Wing);
        let actions = decoded(&take_spacewars_actions(&mut input));
        assert_eq!(
            actions,
            vec![ScenarioAction::SetWings {
                player: 0,
                closed: false,
            }]
        );

        let actions = decoded(&take_spacewars_actions(&mut input));
        assert!(actions.is_empty());
    }

    #[test]
    fn release_emits_one_changed_zero_setpoint() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1TurnLeft);
        input.press(GameKey::P1Laser);
        take_spacewars_actions(&mut input);

        input.release(GameKey::P1TurnLeft);
        input.release(GameKey::P1Laser);
        let actions = decoded(&take_spacewars_actions(&mut input));
        assert!(actions.contains(&ScenarioAction::SetTurn {
            player: 0,
            rate: 0.0,
        }));
        assert!(actions.contains(&ScenarioAction::SetLaser {
            player: 0,
            on: false,
        }));

        let actions = decoded(&take_spacewars_actions(&mut input));
        assert!(actions.is_empty());
    }

    #[test]
    fn brake_and_reverse_keys_use_distinct_keyboard_rows() {
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyS),
            Some(GameKey::P1Brake)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyX),
            Some(GameKey::P1Reverse)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad5),
            Some(GameKey::P2Brake)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad2),
            Some(GameKey::P2Reverse)
        );
    }

    #[test]
    fn nes_left_stick_directions_work_on_both_ports() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            for (x, y, expected) in [
                (1.0, 0.0, ControllerButtons::RIGHT),
                (-1.0, 0.0, ControllerButtons::LEFT),
                (0.0, 1.0, ControllerButtons::UP),
                (0.0, -1.0, ControllerButtons::DOWN),
                (1.0, 1.0, ControllerButtons::RIGHT | ControllerButtons::UP),
                (-1.0, 1.0, ControllerButtons::LEFT | ControllerButtons::UP),
                (
                    1.0,
                    -1.0,
                    ControllerButtons::RIGHT | ControllerButtons::DOWN,
                ),
                (
                    -1.0,
                    -1.0,
                    ControllerButtons::LEFT | ControllerButtons::DOWN,
                ),
                (0.0, 0.0, ControllerButtons::NONE),
            ] {
                gamepads.borrow_mut().set_seat(
                    player,
                    GamepadSeatInput {
                        connected: true,
                        // The Micro can report its physical D-pad as a stick.
                        name: "8BitDo Micro".into(),
                        left_stick_x: x,
                        left_stick_y: y,
                        ..GamepadSeatInput::default()
                    },
                );
                assert_eq!(
                    input.nes_controller_buttons(player),
                    expected,
                    "player={player} x={x} y={y}"
                );
                assert_eq!(
                    input.nes_controller_buttons(1 - player),
                    ControllerButtons::NONE
                );
                gamepads.borrow_mut().set_seat(
                    player,
                    GamepadSeatInput {
                        connected: true,
                        ..GamepadSeatInput::default()
                    },
                );
                assert_eq!(
                    input.nes_controller_buttons(player),
                    ControllerButtons::NONE
                );
            }
            gamepads.borrow_mut().disconnect_seat(player);
        }
    }

    #[test]
    fn nes_stick_directions_ignore_drift_and_nonfinite_axes() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            for (x, y, expected) in [
                (0.49, -0.49, ControllerButtons::NONE),
                (-0.49, 0.49, ControllerButtons::NONE),
                (0.5, 0.0, ControllerButtons::RIGHT),
                (-0.5, 0.0, ControllerButtons::LEFT),
                (0.0, 0.5, ControllerButtons::UP),
                (0.0, -0.5, ControllerButtons::DOWN),
                (f32::NAN, f32::NAN, ControllerButtons::NONE),
                (f32::INFINITY, f32::NEG_INFINITY, ControllerButtons::NONE),
                (f32::NEG_INFINITY, f32::INFINITY, ControllerButtons::NONE),
                (f32::NAN, 1.0, ControllerButtons::UP),
                (1.0, f32::NAN, ControllerButtons::RIGHT),
            ] {
                gamepads.borrow_mut().set_seat(
                    player,
                    GamepadSeatInput {
                        connected: true,
                        left_stick_x: x,
                        left_stick_y: y,
                        // The right stick is not a NES direction source.
                        right_stick_x: 1.0,
                        right_stick_y: -1.0,
                        ..GamepadSeatInput::default()
                    },
                );
                assert_eq!(
                    input.nes_controller_buttons(player),
                    expected,
                    "player={player} x={x} y={y}"
                );
                assert_eq!(
                    input.nes_controller_buttons(1 - player),
                    ControllerButtons::NONE
                );
            }
            gamepads.borrow_mut().disconnect_seat(player);
        }
    }

    #[test]
    fn nes_dpad_takes_priority_over_stick_per_axis() {
        use ControllerButtons as B;
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            for (dpad, x, y, expected) in [
                (B::LEFT, 1.0, 0.0, B::LEFT),
                (B::RIGHT, -1.0, 0.0, B::RIGHT),
                (B::UP, 0.0, -1.0, B::UP),
                (B::DOWN, 0.0, 1.0, B::DOWN),
                (B::LEFT | B::UP, 1.0, -1.0, B::LEFT | B::UP),
                // The neutral D-pad axis can still use the stick.
                (B::LEFT, 1.0, 1.0, B::LEFT | B::UP),
                (B::UP, 1.0, -1.0, B::RIGHT | B::UP),
                // Preserve the existing digital input even if it is opposing.
                (B::LEFT | B::RIGHT, 1.0, 0.0, B::LEFT | B::RIGHT),
                (B::UP | B::DOWN, 0.0, -1.0, B::UP | B::DOWN),
                (B::LEFT | B::UP, f32::NAN, f32::INFINITY, B::LEFT | B::UP),
            ] {
                gamepads.borrow_mut().set_seat(
                    player,
                    GamepadSeatInput {
                        connected: true,
                        dpad_left: dpad.contains(B::LEFT),
                        dpad_right: dpad.contains(B::RIGHT),
                        dpad_up: dpad.contains(B::UP),
                        dpad_down: dpad.contains(B::DOWN),
                        left_stick_x: x,
                        left_stick_y: y,
                        ..GamepadSeatInput::default()
                    },
                );
                assert_eq!(
                    input.nes_controller_buttons(player),
                    expected,
                    "player={player} dpad={dpad:?} x={x} y={y}"
                );
                assert_eq!(input.nes_controller_buttons(1 - player), B::NONE);
            }
            gamepads.borrow_mut().disconnect_seat(player);
        }
    }

    #[test]
    fn nes_stick_combines_with_buttons_and_disconnect_clears_input() {
        use ControllerButtons as B;
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            let mut pad = GamepadSeatInput {
                connected: true,
                left_stick_x: 1.0,
                east: true,
                south: true,
                start: true,
                select: true,
                ..GamepadSeatInput::default()
            };
            gamepads.borrow_mut().set_seat(player, pad.clone());
            assert_eq!(
                input.nes_controller_buttons(player),
                B::RIGHT | B::A | B::B | B::START | B::SELECT
            );
            assert_eq!(input.nes_controller_buttons(1 - player), B::NONE);

            gamepads.borrow_mut().disconnect_seat(player);
            assert_eq!(input.nes_controller_buttons(player), B::NONE);
            // Stale values on a disconnected snapshot must also be ignored.
            pad.connected = false;
            gamepads.borrow_mut().set_seat(player, pad);
            assert_eq!(input.nes_controller_buttons(player), B::NONE);
        }
    }

    #[test]
    fn nes_gamepad_buttons_use_nintendo_positions_on_both_ports() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            for name in [
                "Microsoft X-Box 360 pad",
                "8BitDo SN30 Pro",
                "Space-Wars Picade",
            ] {
                for (south, east, expected) in [
                    (false, false, ControllerButtons::NONE),
                    (false, true, ControllerButtons::A),
                    (true, false, ControllerButtons::B),
                    (true, true, ControllerButtons::A | ControllerButtons::B),
                ] {
                    gamepads.borrow_mut().set_seat(
                        player,
                        GamepadSeatInput {
                            connected: true,
                            name: name.into(),
                            south,
                            east,
                            ..GamepadSeatInput::default()
                        },
                    );
                    assert_eq!(
                        input.nes_controller_buttons(player),
                        expected,
                        "player={player} name={name} south={south} east={east}"
                    );
                    assert_eq!(
                        input.nes_controller_buttons(1 - player),
                        ControllerButtons::NONE
                    );
                }
            }
            gamepads.borrow_mut().disconnect_seat(player);
        }
    }

    #[test]
    fn nes_gamepad_can_hold_b_while_tapping_a() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(gamepads.clone());
        for player in 0..2 {
            // Hold Run across frames, tap Jump twice, then release Run.
            for (south, east, expected) in [
                (true, false, ControllerButtons::B),
                (true, false, ControllerButtons::B),
                (true, true, ControllerButtons::A | ControllerButtons::B),
                (true, false, ControllerButtons::B),
                (true, true, ControllerButtons::A | ControllerButtons::B),
                (true, false, ControllerButtons::B),
                (false, false, ControllerButtons::NONE),
            ] {
                gamepads.borrow_mut().set_seat(
                    player,
                    GamepadSeatInput {
                        connected: true,
                        south,
                        east,
                        ..GamepadSeatInput::default()
                    },
                );
                assert_eq!(input.nes_controller_buttons(player), expected);
                assert_eq!(
                    input.nes_controller_buttons(1 - player),
                    ControllerButtons::NONE
                );
            }
        }
    }

    #[test]
    fn nes_keyboard_keeps_z_and_space_as_a_and_x_as_b() {
        let mut input = ClientInput::default();
        for (key, expected) in [
            (KeyCode::KeyZ, ControllerButtons::A),
            (KeyCode::Space, ControllerButtons::A),
            (KeyCode::KeyX, ControllerButtons::B),
        ] {
            let key = game_key_from_key_code(key).unwrap();
            input.press(key);
            assert_eq!(input.nes_controller_buttons(0), expected);
            assert_eq!(input.nes_controller_buttons(1), ControllerButtons::NONE);
            input.release(key);
            assert_eq!(input.nes_controller_buttons(0), ControllerButtons::NONE);
        }
    }

    #[test]
    fn nes_input_combines_keyboard_and_the_assigned_gamepad() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                east: true,
                start: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(gamepads);
        input.press(GameKey::NesLeft);
        input.press(GameKey::P1Reverse);

        assert_eq!(
            input.nes_controller_buttons(0),
            ControllerButtons::LEFT
                | ControllerButtons::RIGHT
                | ControllerButtons::A
                | ControllerButtons::B
                | ControllerButtons::START
        );
        assert_eq!(input.nes_controller_buttons(1), ControllerButtons::NONE);
    }

    #[test]
    fn keyboard_source_reports_brake_and_propulsion_independently() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1Wing);
        input.press(GameKey::P1Thrust);
        input.press(GameKey::P1Reverse);
        input.press(GameKey::P1Brake);

        let actions = decoded(&take_spacewars_actions(&mut input));

        assert!(actions.contains(&ScenarioAction::SetWings {
            player: 0,
            closed: true,
        }));
        assert!(actions.contains(&ScenarioAction::SetBrake {
            player: 0,
            amount: 1.0,
        }));
        assert!(actions.contains(&ScenarioAction::SetThrust {
            player: 0,
            amount: 1.0,
        }));
    }

    #[test]
    fn brake_release_emits_one_zero_setpoint() {
        let mut input = ClientInput::default();
        input.press(GameKey::P1Brake);
        take_spacewars_actions(&mut input);

        input.release(GameKey::P1Brake);
        let actions = decoded(&take_spacewars_actions(&mut input));
        assert_eq!(
            actions,
            vec![ScenarioAction::SetBrake {
                player: 0,
                amount: 0.0,
            }]
        );

        let actions = decoded(&take_spacewars_actions(&mut input));
        assert!(actions.is_empty());
    }

    #[test]
    fn p2_controls_use_numpad_and_navigation_keys() {
        assert_eq!(
            game_key_from_key_code(KeyCode::PageDown),
            Some(GameKey::P2Wing)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad8),
            Some(GameKey::P2Thrust)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad5),
            Some(GameKey::P2Brake)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad2),
            Some(GameKey::P2Reverse)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad4),
            Some(GameKey::P2TurnLeft)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Numpad6),
            Some(GameKey::P2TurnRight)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Delete),
            Some(GameKey::P2Laser)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::End),
            Some(GameKey::P2Cannon)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Insert),
            Some(GameKey::P2ZoomIn)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Home),
            Some(GameKey::P2ZoomOut)
        );
    }

    #[test]
    fn zoom_keys_emit_original_per_player_zoom_actions() {
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyU),
            Some(GameKey::P1ZoomIn)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyI),
            Some(GameKey::P1ZoomOut)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Insert),
            Some(GameKey::P2ZoomIn)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Home),
            Some(GameKey::P2ZoomOut)
        );

        let mut input = ClientInput::default();
        input.press(GameKey::P1ZoomIn);
        input.press(GameKey::P2ZoomOut);
        let actions = decoded(&take_spacewars_actions(&mut input));

        assert!(has_action(&actions, 0, SpacewarsActionKind::ZoomIn));
        assert!(has_action(&actions, 1, SpacewarsActionKind::ZoomOut));
    }

    #[test]
    fn reset_key_is_one_shot_host_control() {
        let mut input = ClientInput::default();

        input.press(GameKey::Reset);

        assert!(input.take_reset_requested());
        assert!(!input.take_reset_requested());
    }

    #[test]
    fn pause_key_is_one_shot_host_control() {
        let mut input = ClientInput::default();

        input.press(GameKey::Pause);

        assert!(input.take_pause_requested());
        assert!(!input.take_pause_requested());
    }

    #[test]
    fn benchmark_key_is_one_shot_host_control() {
        let mut input = ClientInput::default();

        input.press(GameKey::Benchmark);

        assert!(input.take_benchmark_requested());
        assert!(!input.take_benchmark_requested());
    }

    #[test]
    fn escape_key_is_one_shot_back_control() {
        let mut input = ClientInput::default();

        input.press(GameKey::Back);

        assert!(input.take_back_requested());
        assert!(!input.take_back_requested());
        assert_eq!(game_key_from_key_code(KeyCode::Escape), Some(GameKey::Back));
    }

    #[test]
    fn controls_keys_are_one_shot_menu_controls() {
        let mut input = ClientInput::default();

        input.press(GameKey::Controls);

        assert!(input.take_controls_requested());
        assert!(!input.take_controls_requested());
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyC),
            Some(GameKey::Controls)
        );
        assert_eq!(game_key_from_key_code(KeyCode::F1), Some(GameKey::Controls));
    }

    #[test]
    fn q_key_is_one_shot_return_launcher_control() {
        let mut input = ClientInput::default();

        input.press(GameKey::ReturnLauncher);

        assert!(input.take_return_launcher_requested());
        assert!(!input.take_return_launcher_requested());
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyQ),
            Some(GameKey::ReturnLauncher)
        );
    }

    #[test]
    fn gamepad_curves_apply_deadzones_and_reach_full_scale() {
        assert_eq!(shape_stick(0.14), 0.0);
        assert_eq!(shape_stick(-0.15), 0.0);
        assert!((shape_stick(0.575) - 0.25).abs() < 0.001);
        assert_eq!(shape_stick(-1.0), -1.0);
        assert_eq!(shape_trigger(0.04), 0.0);
        assert_eq!(shape_trigger(1.0), 1.0);
        assert_eq!(shape_stick(f32::NAN), 0.0);
    }

    #[test]
    fn gamepad_source_maps_ship_controls_and_reverse_wins() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                left_stick_x: 1.0,
                left_trigger: 0.5,
                right_trigger: 0.75,
                dpad_up: true,
                right_bumper: true,
                south: true,
                east: true,
                west: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(gamepads);
        let actions = decoded(&take_spacewars_actions(&mut input));

        assert!(actions.contains(&ScenarioAction::SetTurn {
            player: 0,
            rate: 1.0,
        }));
        assert!(actions.contains(&ScenarioAction::SetThrust {
            player: 0,
            amount: -1.0,
        }));
        assert!(actions.iter().any(|action| matches!(
            action,
            ScenarioAction::SetBrake {
                player: 0,
                amount,
            } if *amount > 0.0 && *amount < 0.5
        )));
        assert!(actions.contains(&ScenarioAction::SetWings {
            player: 0,
            closed: true,
        }));
        assert!(actions.contains(&ScenarioAction::SetLaser {
            player: 0,
            on: true,
        }));
        assert!(actions.contains(&ScenarioAction::SetCannon {
            player: 0,
            on: true,
        }));
    }

    #[test]
    fn dpad_controls_digital_flight_without_changing_zoom() {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                dpad_up: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(gamepads);
        input.press(GameKey::P1TurnLeft);
        let actions = decoded(&take_spacewars_actions(&mut input));

        assert!(actions.contains(&ScenarioAction::SetTurn {
            player: 0,
            rate: 1.0,
        }));
        assert!(actions.contains(&ScenarioAction::SetThrust {
            player: 0,
            amount: 1.0,
        }));
        assert!(!has_action(&actions, 0, SpacewarsActionKind::ZoomIn));

        input.gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_down: true,
                ..GamepadSeatInput::default()
            },
        );
        let actions = decoded(&take_spacewars_actions(&mut input));

        assert!(actions.contains(&ScenarioAction::SetBrake {
            player: 0,
            amount: 1.0,
        }));
        assert!(!has_action(&actions, 0, SpacewarsActionKind::ZoomOut));
    }

    #[test]
    fn rule_bot_waits_one_neutral_frame_before_taking_control() {
        let state = SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 7);
        let mut input = ClientInput::default();

        let first = decoded(&input.actions_for_spacewars(&state, false, [false, true]));
        assert!(!first.iter().any(|action| action.player() == 1));

        let second = decoded(&input.actions_for_spacewars(&state, false, [false, true]));
        assert!(second.iter().any(|action| matches!(
            action,
            ScenarioAction::SetTurn { player: 1, rate } if rate.abs() > 0.0
        )));
        let diagnostics = input.runtime_diagnostics_text();
        assert!(diagnostics.contains("player=2 seed=7 tick=0"));
        assert!(diagnostics.contains("brain goal=Attack"));
        assert!(diagnostics.contains("avoided_body=None avoidance_surface_clearance=none"));
        assert!(diagnostics.contains(
            "avoidance_outward_speed=none avoidance_predictive=false avoidance_seconds_until_closest=none avoidance_predicted_surface_clearance=none avoidance_age_ticks=0 avoidance_stalled_ticks=0 avoidance_escape_assist=false avoidance_emergency_escape_assist=false"
        ));
        assert!(diagnostics.contains("ship form=Ship life_fraction=1.000"));
        assert!(diagnostics.contains("docked none"));

        input.reset_spacewars_controls();
        let after_reset = decoded(&input.actions_for_spacewars(&state, false, [false, true]));
        assert!(!after_reset.iter().any(|action| action.player() == 1));
    }

    #[test]
    fn runtime_diagnostics_cover_human_landing_and_last_body_impact() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 7);
        state.body_collisions = vec![BodyCollision {
            ship: 0,
            body: BodyId::Planet(0),
        }];
        state.body_impacts = vec![BodyImpact {
            ship: 0,
            body: BodyId::Planet(0),
            speed: 84.0,
            damage: 8.4,
        }];
        state.spaceport_contacts = vec![SpaceportContact {
            ship: 0,
            planet: 0,
            phase: SpaceportContactPhase::Landed,
        }];
        let mut input = ClientInput::default();

        let _ = input.actions_for_spacewars(&state, false, [false; 2]);
        let diagnostics = input.runtime_diagnostics_text();

        assert!(diagnostics.contains("player=1 control=human tick=0"));
        assert!(diagnostics.contains("landing=planet=0 phase=Landed"));
        assert!(diagnostics.contains("body_contacts=[Planet(0)]"));
        assert!(
            diagnostics
                .contains("last_body_impact=tick=0 body=Planet(0) speed=84.000 damage=8.400")
        );
        assert!(diagnostics.contains("player=2 control=human tick=0"));

        state.tick = 6;
        state.body_impacts.clear();
        let _ = input.actions_for_spacewars(&state, false, [false; 2]);
        assert!(
            input
                .runtime_diagnostics_text()
                .contains("last_body_impact=tick=0 body=Planet(0) speed=84.000 damage=8.400")
        );
    }

    #[test]
    fn changing_p2_from_human_to_bot_releases_held_controls_first() {
        let state = SpacewarsScenario::init(SpacewarsConfig::deathmatch(), 7);
        let mut input = ClientInput::default();
        input.press(GameKey::P2Laser);

        let human = decoded(&input.actions_for_spacewars(&state, false, [false; 2]));
        assert!(human.contains(&ScenarioAction::SetLaser {
            player: 1,
            on: true,
        }));

        let handoff = decoded(&input.actions_for_spacewars(&state, false, [false, true]));
        assert_eq!(
            handoff,
            vec![ScenarioAction::SetLaser {
                player: 1,
                on: false,
            }]
        );

        let controlled = decoded(&input.actions_for_spacewars(&state, false, [false, true]));
        assert!(controlled.iter().any(|action| matches!(
            action,
            ScenarioAction::SetTurn { player: 1, rate } if rate.abs() > 0.0
        )));
    }

    #[test]
    fn body_prediction_reports_time_to_planet_impact() {
        let state = SpacewarsScenario::init(SpacewarsConfig::default(), 17);
        let mut observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_2,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();
        observation.sun = None;
        observation.planets.truncate(1);
        let planet = &mut observation.planets[0];
        planet.local_position = Vec2::new(0.0, 100.0);
        planet.local_velocity = Vec2::new(0.0, -20.0);
        planet.radius = 20.0;
        let planet_id = planet.id;
        let planet_radius = planet.radius;

        let approach = predicted_body_approach(&observation).unwrap();
        let expected_time = (100.0 - planet_radius - observation.own_ship.collision_radius) / 20.0;

        assert_eq!(approach.body, AvoidanceBody::Planet(planet_id));
        assert!(
            (approach.current_clearance
                - (100.0 - planet_radius - observation.own_ship.collision_radius))
                .abs()
                < 0.001
        );
        assert!((approach.time_to_impact.unwrap() - expected_time).abs() < 0.001);
        assert_eq!(approach.closest_time, BODY_PREDICTION_HORIZON_SECONDS);
        assert!(approach.closest_clearance < 0.0);
    }

    #[test]
    fn flight_history_preserves_pre_contact_samples_after_recent_window_rolls() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::default(), 23);
        let mut observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_2,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();
        let planet = observation.planets[0].id;
        let mut telemetry = BrainTelemetry::default();
        let mut history = BotFlightHistory::default();

        for tick in 0..19 {
            state.tick = tick;
            observation.tick = tick;
            history.record(&state, &observation, telemetry, ShipIntent::default());
        }

        state.tick = 19;
        observation.tick = 19;
        state
            .body_collisions
            .push(scenario_spacewars::BodyCollision {
                ship: PlayerId::PLAYER_2.index(),
                body: BodyId::Planet(planet.index()),
            });
        telemetry.avoided_body = Some(AvoidanceBody::Planet(planet));
        telemetry.avoidance_escape_assist = true;
        history.record(&state, &observation, telemetry, ShipIntent::default());

        // Contact manifolds flicker every other tick during one continuous
        // scrape. That must remain the original incident instead of replacing
        // the completed capture and discarding its lead-in.
        for tick in 20..1_500 {
            state.tick = tick;
            observation.tick = tick;
            state.body_collisions.clear();
            if tick % 2 == 1 {
                state
                    .body_collisions
                    .push(scenario_spacewars::BodyCollision {
                        ship: PlayerId::PLAYER_2.index(),
                        body: BodyId::Planet(planet.index()),
                    });
            }
            history.record(&state, &observation, telemetry, ShipIntent::default());
        }

        let encounter = history.encounter.as_ref().unwrap();
        assert_eq!(encounter.trigger_tick, 19);
        assert_eq!(encounter.samples.first().unwrap().tick, 0);
        assert!(
            encounter.samples.iter().any(
                |sample| sample.tick == 19 && sample.events & FLIGHT_EVENT_CONTACT_CHANGED != 0
            )
        );
        assert!(!encounter.collecting);
        assert_eq!(encounter.samples.len(), FLIGHT_ENCOUNTER_CAPACITY);
        assert_eq!(history.recent.len(), FLIGHT_RECENT_CAPACITY);
        assert!(history.recent.front().unwrap().tick > 19);

        let mut input = ClientInput::default();
        input.spacewars_controls.flight_histories[1] = history;
        assert!(!input.runtime_diagnostics_text().contains("flight_history"));
        let paused = input.paused_runtime_diagnostics_text();
        assert!(paused.contains("flight_history player=2"));
        assert!(paused.contains("contact_rearm_ticks=30"));
        assert!(paused.contains("episode seed=23"));
        assert!(paused.contains("trigger=body_contact:Planet(0) trigger_tick=19"));
        assert!(paused.contains("events=avoidance|contact|assist"));
        assert!(paused.contains("contact_incident=Some(Planet(0))"));
        assert!(paused.contains("impact_time="));
    }

    #[test]
    fn accepted_spaceport_contact_does_not_start_a_crash_capture() {
        let mut state = SpacewarsScenario::init(SpacewarsConfig::default(), 29);
        let mut observation = SpacewarsScenario::observe_ship(
            &state,
            PlayerId::PLAYER_2,
            ShipSensorProfile::FullMapRadar,
        )
        .unwrap();
        let planet = observation.planets[0].id;
        observation.own_ship.docked_planet = Some(planet);
        state
            .body_collisions
            .push(scenario_spacewars::BodyCollision {
                ship: PlayerId::PLAYER_2.index(),
                body: BodyId::Planet(planet.index()),
            });

        let mut history = BotFlightHistory::default();
        history.record(
            &state,
            &observation,
            BrainTelemetry::default(),
            ShipIntent::default(),
        );

        assert!(history.encounter.is_none());
        assert_eq!(
            history.recent.back().unwrap().contact,
            Some(BodyId::Planet(planet.index()))
        );
    }

    #[test]
    fn surface_claim_maps_f_insert_and_dpad_up_per_seat() {
        assert_eq!(
            game_key_from_key_code(KeyCode::KeyF),
            Some(GameKey::SurfaceClaim)
        );
        assert_eq!(
            game_key_from_key_code(KeyCode::Insert),
            Some(GameKey::P2ZoomIn)
        );

        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&gamepads));

        assert!(
            !input
                .surface_pilot_input(0, SurfaceKeys::Standard)
                .claim_held
        );
        assert!(
            !input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );

        input.press(GameKey::SurfaceClaim);
        assert!(
            input
                .surface_pilot_input(0, SurfaceKeys::Standard)
                .claim_held
        );
        assert!(
            !input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );
        input.release(GameKey::SurfaceClaim);

        input.press(GameKey::P2ZoomIn);
        assert!(
            !input
                .surface_pilot_input(0, SurfaceKeys::Standard)
                .claim_held
        );
        assert!(
            input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );
        input.release(GameKey::P2ZoomIn);

        gamepads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_up: true,
                ..GamepadSeatInput::default()
            },
        );
        assert!(
            input
                .surface_pilot_input(0, SurfaceKeys::Standard)
                .claim_held
        );
        assert!(
            !input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );

        // Remote seats read their own gamepad override and never leak local keyboard.
        gamepads.borrow_mut().set_remote_override(
            1,
            Some(GamepadSeatInput {
                connected: true,
                dpad_up: false,
                ..GamepadSeatInput::default()
            }),
        );
        input.press(GameKey::P2ZoomIn);
        assert!(
            !input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );
        gamepads.borrow_mut().set_remote_override(
            1,
            Some(GamepadSeatInput {
                connected: true,
                dpad_up: true,
                ..GamepadSeatInput::default()
            }),
        );
        assert!(
            input
                .surface_pilot_input(1, SurfaceKeys::Standard)
                .claim_held
        );
    }
}
