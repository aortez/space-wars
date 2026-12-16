//! Standalone chess through the host: keys as the window passes them on, both
//! controllers' seats, taps on the window, Escape and pauses, on the board and
//! on chess's menu.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::Path;
use std::rc::Rc;
use std::thread;

use super::*;
use crate::client_scenarios::{ChessClientScenario, LauncherCategory};
use crate::input::{GameKey, GamepadInput, GamepadSeatInput, ScreenPointerEvent};
use engine_chess::{
    Action as GameAction, Color, DrawReason, Game, Move, Outcome, Position, Square,
};
use engine_chess_save::{Checkpoint, Clocks, TimeControl};
use engine_common::{PointerPhase, RenderPoint, RenderRect};
use scenario_chess::controls::{Focus, Modal};
use scenario_chess::layout::{ActionKind, DialogButton, Toward, centre, promotion_squares};
use scenario_chess::menu::{Page, Row};
use scenario_chess::{
    Button, Buttons, ChessState, Level, PROMOTIONS, Player, Players, Target, View,
};
use serde_json::json;
use spacewars_control::UiControl;

/// The HyperPixel, the Picade and the HyperPixel upright.
const SCREENS: [Viewport; 3] = [
    Viewport::new(800.0, 480.0),
    Viewport::new(1024.0, 768.0),
    Viewport::new(480.0, 800.0),
];

/// The host's fixed update for a game of 60 updates a second.
const UPDATE: Duration = Duration::from_nanos(16_666_667);

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Every kind of move from one position: en passant, castling on both sides,
/// a capture that promotes to the last of the four pieces and a plain move.
const EVERY_KIND: &str = "r3k2r/1P6/8/3pP3/8/8/8/R3K2R w KQkq d6 0 1";
const EVERY_KIND_MOVES: &str = "e5d6 e8g8 b7a8n f8f2 e1c1";

/// Knights out and home twice: White may claim the threefold repetition.
const DANCE: &str = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8";

/// The dance but for Black's last move, which a claim may name.
const ALMOST_DANCE: &str = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1";

/// A way to play.
#[derive(Clone, Copy, Debug)]
enum Device {
    Keyboard,
    /// A controller's D-pad, by its seat.
    DPad(usize),
    /// A controller's left stick, by its seat.
    Stick(usize),
    Taps,
    /// The control API's `ui activate`, by the controls that chess names.
    Api,
}

fn square(name: &str) -> Square {
    Square::from_name(name).unwrap()
}

/// The game reached from `fen` by `moves`, played straight into the game.
fn game(fen: &str, moves: &str) -> Game {
    let mut game = Game::new(1, Position::from_fen(fen).unwrap());
    for text in moves.split_whitespace() {
        let player = game.position().side_to_move();
        let action = GameAction::Move(Move::parse(text).unwrap());
        game.apply(game.revision(), player, action).unwrap();
    }
    game
}

/// A connected controller, holding what `hold` sets and nothing else.
fn connected(hold: impl FnOnce(&mut GamepadSeatInput)) -> GamepadSeatInput {
    let mut pad = GamepadSeatInput {
        connected: true,
        ..GamepadSeatInput::default()
    };
    hold(&mut pad);
    pad
}

struct Session {
    scenario: HostedScenario,
    controls: ScenarioControls,
    settings: Settings,
    gamepads: Rc<RefCell<GamepadInput>>,
    input: ClientInput,
    paused: bool,
    benchmark: bool,
    accumulator: Duration,
    viewport: Viewport,
    backend: RenderBackend,
}

impl Session {
    /// Chess with nowhere to keep its game.
    fn new() -> Self {
        Self::with_asset(&ScenarioAsset::None)
    }

    /// Chess keeping its game in `directory`, as the client opens it from
    /// the config directory.
    fn keeping_in(directory: &Path) -> Self {
        let mut session = Self::with_asset(&ScenarioAsset::Chess(directory.to_path_buf()));
        session.tick();
        session
    }

    fn with_asset(asset: &ScenarioAsset) -> Self {
        Self::with_settings_and_asset(Settings::default(), asset)
    }

    fn with_settings(settings: Settings) -> Self {
        Self::with_settings_and_asset(settings, &ScenarioAsset::None)
    }

    fn with_settings_and_asset(settings: Settings, asset: &ScenarioAsset) -> Self {
        let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
        let viewport = SCREENS[0];
        Self {
            scenario: HostedScenario::new_with_asset(
                "chess",
                1,
                &settings,
                viewport,
                ScenarioStartMode::Normal,
                asset,
            )
            .unwrap(),
            controls: ScenarioControls::default(),
            settings,
            input: ClientInput::new(Rc::clone(&gamepads)),
            gamepads,
            paused: false,
            benchmark: false,
            accumulator: Duration::ZERO,
            viewport,
            backend: RenderBackend::Vector,
        }
    }

    /// A session of the game reached from `fen` by `moves`.
    fn at(fen: &str, moves: &str) -> Self {
        let mut session = Self::new();
        session.start(fen, moves);
        session
    }

    fn start(&mut self, fen: &str, moves: &str) {
        self.chess_mut()
            .start(game(fen, moves), Players::HOT_SEAT, 1);
        self.tick();
    }

    fn chess(&self) -> &ChessState {
        let any = self.scenario.inner.as_any();
        any.downcast_ref::<ChessClientScenario>().unwrap().state()
    }

    /// Chess's line of the control API's `status`, as the host publishes
    /// it after each update.
    fn status(&mut self) -> serde_json::Value {
        self.controls.publish_chess(&self.scenario, 1, self.paused);
        serde_json::to_value(self.controls.chess_status().unwrap()).unwrap()
    }

    fn chess_mut(&mut self) -> &mut ChessState {
        let any = self.scenario.inner.as_any_mut();
        any.downcast_mut::<ChessClientScenario>()
            .unwrap()
            .state_mut()
    }

    /// Updates until `done` holds of chess, as the host would, for at most
    /// a minute. The host's updates wait neither for the computer's search
    /// nor for the file's writes.
    fn wait_until(&mut self, done: impl Fn(&ChessState) -> bool, what: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !done(self.chess()) {
            assert!(std::time::Instant::now() < deadline, "{what} never came");
            self.tick();
        }
    }

    /// One pass of the client's loop: the window's size, the frame that the
    /// pointer lands on, then an update.
    fn tick(&mut self) {
        self.scenario.set_viewport(self.viewport);
        let frames = self.scenario.render_frames(self.backend, self.viewport);
        let projections =
            render::frame_projections(&frames, self.viewport, self.scenario.frame_layout());
        let tick_model = self.scenario.tick_model();
        step_scenario(
            &mut self.scenario,
            "chess",
            1,
            tick_model,
            Some(UPDATE),
            UPDATE,
            &mut self.accumulator,
            &mut self.input,
            &mut self.controls,
            &mut self.paused,
            &mut self.benchmark,
            false,
            &self.settings,
            self.viewport,
            &projections,
        );
    }

    /// A key held for one update and let go.
    fn key(&mut self, key: GameKey) {
        self.input.press(key);
        self.tick();
        self.input.release(key);
        self.tick();
    }

    /// Controller `seat`, connected, holding what `hold` sets and nothing
    /// else.
    fn pad(&mut self, seat: usize, hold: impl FnOnce(&mut GamepadSeatInput)) {
        self.gamepads.borrow_mut().set_seat(seat, connected(hold));
    }

    /// A controller's button held, or its stick pushed, for one update.
    fn pad_press(&mut self, seat: usize, hold: impl FnOnce(&mut GamepadSeatInput)) {
        self.pad(seat, hold);
        self.tick();
        self.pad(seat, |_| {});
        self.tick();
    }

    /// A tap at `point` of the world, through the window, whose y runs down.
    fn tap(&mut self, point: RenderPoint) {
        let position = RenderPoint::new(point.x, self.viewport.height - point.y);
        for phase in [PointerPhase::Press, PointerPhase::Release] {
            self.input
                .push_pointer_event(ScreenPointerEvent { position, phase });
            self.tick();
        }
    }

    /// Activates the control that chess names for `target`, as the control
    /// API does: the host gives chess the target at its next update.
    fn activate(&mut self, target: Target) {
        self.controls.publish_chess(&self.scenario, 1, self.paused);
        let offered = self.controls.chess_controls().unwrap();
        let (controls, _) = offered.inventory();
        let Some(control) = controls
            .iter()
            .find(|control| offered.target(&control.id) == Some(target))
        else {
            panic!("chess names no control for {target:?}");
        };
        let target = offered.target(&control.id).unwrap();
        let serial = self.controls.request_chess(target).unwrap();
        self.tick();
        assert_eq!(self.controls.chess_answer(serial), Some(true), "{target:?}");
    }

    /// One step of the cursor toward `toward` on the screen.
    fn go(&mut self, device: Device, toward: Toward) {
        match device {
            Device::Keyboard => self.key(match toward {
                Toward::Up => GameKey::NesUp,
                Toward::Down => GameKey::NesDown,
                Toward::Left => GameKey::NesLeft,
                Toward::Right => GameKey::NesRight,
            }),
            Device::DPad(seat) => self.pad_press(seat, |pad| match toward {
                Toward::Up => pad.dpad_up = true,
                Toward::Down => pad.dpad_down = true,
                Toward::Left => pad.dpad_left = true,
                Toward::Right => pad.dpad_right = true,
            }),
            Device::Stick(seat) => self.pad_press(seat, |pad| match toward {
                Toward::Up => pad.left_stick_y = 1.0,
                Toward::Down => pad.left_stick_y = -1.0,
                Toward::Left => pad.left_stick_x = -1.0,
                Toward::Right => pad.left_stick_x = 1.0,
            }),
            Device::Taps | Device::Api => unreachable!("{device:?} goes straight to its place"),
        }
    }

    fn confirm(&mut self, device: Device) {
        match device {
            Device::Keyboard => self.key(GameKey::NesStart),
            Device::DPad(seat) | Device::Stick(seat) => {
                self.pad_press(seat, |pad| pad.south = true)
            }
            Device::Taps | Device::Api => unreachable!("{device:?} confirms where it lands"),
        }
    }

    /// Confirms `to`'s square: the cursor walks there and confirms, or a tap
    /// lands on it.
    fn pick(&mut self, device: Device, to: Square) {
        match device {
            Device::Taps => {
                let board = self.chess().layout().board().unwrap();
                return self.tap(centre(board.square_rect(to)));
            }
            Device::Api => return self.activate(Target::Square(to)),
            _ => {}
        }
        // White is at the bottom.
        for _ in 0..15 {
            let at = self.chess().controls().cursor();
            let toward = match (at.file().cmp(&to.file()), at.rank().cmp(&to.rank())) {
                (Ordering::Less, _) => Toward::Right,
                (Ordering::Greater, _) => Toward::Left,
                (_, Ordering::Less) => Toward::Up,
                (_, Ordering::Greater) => Toward::Down,
                (Ordering::Equal, Ordering::Equal) => {
                    self.confirm(device);
                    return;
                }
            };
            self.go(device, toward);
        }
        panic!("the cursor never reached {to:?}");
    }

    /// Chooses the open promotion's piece at `index` of [`PROMOTIONS`].
    fn promote(&mut self, device: Device, index: usize) {
        let Some(Modal::Promotion { to, .. }) = self.chess().controls().modal() else {
            panic!("no promotion is open");
        };
        match device {
            Device::Taps => {
                let board = self.chess().layout().board().unwrap();
                return self.tap(centre(board.square_rect(promotion_squares(to)[index])));
            }
            Device::Api => return self.activate(Target::Promotion(index)),
            _ => {}
        }
        let along = self.chess().layout().along_promotions(to).unwrap();
        for _ in 0..index {
            self.go(device, along);
        }
        self.confirm(device);
    }

    /// Plays `moves`, each as soon as the one before is played.
    fn play(&mut self, device: Device, moves: &str) {
        for text in moves.split_whitespace() {
            let mv = Move::parse(text).unwrap();
            self.pick(device, mv.from);
            self.pick(device, mv.to);
            if let Some(kind) = mv.promotion {
                let index = PROMOTIONS.iter().position(|&option| option == kind);
                self.promote(device, index.unwrap());
            }
        }
    }

    /// Takes the panel's action `kind`: the cursor leaves the board for it
    /// and confirms, or a tap lands on it.
    fn act(&mut self, device: Device, kind: ActionKind) {
        match device {
            Device::Taps => return self.tap(centre(self.chess().layout().action(kind))),
            Device::Api => return self.activate(Target::Action(kind)),
            _ => {}
        }
        let toward_panel = self.chess().layout().toward_panel();
        let along_panel = self.chess().layout().along_panel();
        for _ in 0..12 {
            match self.chess().controls().focus() {
                Focus::Action(at) if at == kind => {
                    self.confirm(device);
                    return;
                }
                Focus::Action(_) => self.go(device, along_panel),
                Focus::Board => self.go(device, toward_panel),
            }
        }
        panic!("the cursor never reached {kind:?}");
    }

    /// Moves the menu's cursor up or down its page to `row`.
    fn to_row(&mut self, device: Device, row: Row) {
        for _ in 0..8 {
            let menu = self.chess().menu();
            let rows = menu.rows();
            let index = |row| rows.iter().position(|&shown| shown == row).unwrap();
            match index(menu.focus()).cmp(&index(row)) {
                Ordering::Less => self.go(device, Toward::Down),
                Ordering::Greater => self.go(device, Toward::Up),
                Ordering::Equal => return,
            }
        }
        panic!("the cursor never reached {row:?}");
    }

    /// Where the menu's page puts `row`.
    fn row_area(&self, row: Row) -> RenderRect {
        let menu = self.chess().menu();
        let index = menu.rows().iter().position(|&shown| shown == row).unwrap();
        menu.card(self.chess().layout()).rows[index]
    }

    /// Uses the menu's `row`: the cursor goes there and confirms, or a tap
    /// lands in its middle.
    fn choose(&mut self, device: Device, row: Row) {
        match device {
            Device::Taps => return self.tap(centre(self.row_area(row))),
            Device::Api => return self.activate(Target::Row(row)),
            _ => {}
        }
        self.to_row(device, row);
        self.confirm(device);
    }

    /// Changes the choice that the menu's `row` holds, to the next or the
    /// one before: Right or Left on it, or a tap in its middle or on its
    /// left third.
    fn change(&mut self, device: Device, row: Row, forward: bool) {
        match device {
            Device::Taps => {
                let area = self.row_area(row);
                let x = if forward {
                    centre(area).x
                } else {
                    area.min.x + area.width() / 6.0
                };
                return self.tap(RenderPoint::new(x, centre(area).y));
            }
            Device::Api if forward => return self.activate(Target::Row(row)),
            Device::Api => return self.activate(Target::Previous(row)),
            _ => {}
        }
        self.to_row(device, row);
        self.go(device, if forward { Toward::Right } else { Toward::Left });
    }

    /// Answers the dialog that asks before a player resigns.
    fn answer(&mut self, device: Device, button: DialogButton) {
        match device {
            Device::Taps => return self.tap(centre(self.chess().layout().dialog().button(button))),
            Device::Api => return self.activate(Target::Dialog(button)),
            _ => {}
        }
        let toward = match button {
            DialogButton::Resign => Toward::Left,
            DialogButton::Cancel => Toward::Right,
        };
        self.go(device, toward);
        self.confirm(device);
    }
}

#[test]
fn chess_starts_by_name_or_from_the_launcher_after_the_first_six() {
    validate_scenario("chess").unwrap();
    let registration = crate::client_scenarios::registration("chess").unwrap();
    assert_eq!(registration.launcher_category, LauncherCategory::Main(6));
    assert!(registration.capabilities.pointer_input);
    // The launcher shows chess without Show all, after the six main
    // scenarios that came before it.
    assert_eq!(
        crate::launcher_catalog::scenario_names(false)[6..],
        ["chess"]
    );

    // Chess opens on its menu, with the start waiting under it.
    let session = Session::new();
    assert_eq!(session.chess().menu().page(), Some(Page::Entry));
    assert_eq!(session.chess().game().position(), &Position::initial());
    assert!(session.chess().game().moves().is_empty());
    assert_eq!(session.chess().players(), Players::HOT_SEAT);
    assert_eq!(session.chess().layout().view(), View::new(800.0, 480.0));
    // Each opening draws its games from a number of its own.
    let number = |session: &Session| session.chess().game().revision().session;
    assert_ne!(number(&session), number(&Session::new()));
}

#[test]
fn the_menu_chooses_games_with_the_keyboard_each_controller_taps_and_the_api() {
    let against = |white, black| Players { white, black };
    let (human, normal) = (Player::Human, Player::Computer(Level::Normal));
    // Each way of playing sets up a game of its own.
    type Setup = fn(&mut Session, Device);
    type Check = fn(&ChessState, Device, Viewport);
    let cases: [(Device, Setup, Check); 5] = [
        (
            Device::Keyboard,
            |session, device| {
                session.choose(device, Row::NewGame);
                session.change(device, Row::Side, true);
                session.change(device, Row::Level, true);
                session.choose(device, Row::Start);
            },
            |chess, device, viewport| {
                assert_eq!(
                    chess.players(),
                    Players {
                        white: Player::Computer(Level::Hard),
                        black: Player::Human,
                    },
                    "{device:?} {viewport:?}"
                );
            },
        ),
        (
            Device::DPad(0),
            |session, device| {
                session.choose(device, Row::Watch);
                session.change(device, Row::DuckMin, true);
                session.change(device, Row::CrowMax, false);
                session.choose(device, Row::Start);
            },
            |chess, device, viewport| {
                assert!(
                    matches!(chess.players().white, Player::Computer(_))
                        && matches!(chess.players().black, Player::Computer(_)),
                    "{device:?} {viewport:?}"
                );
                let slots = chess.birds().slots();
                assert_eq!(slots.len(), 2, "{device:?} {viewport:?}");
                assert!(slots[0].stop.unwrap() >= engine_common::ChessStrengthStop::Nodes3k);
                assert!(slots[1].stop.unwrap() <= engine_common::ChessStrengthStop::Nodes30k);
            },
        ),
        (
            Device::Stick(1),
            |session, device| {
                session.choose(device, Row::NewGame);
                session.change(device, Row::Mode, true);
                session.choose(device, Row::Start);
            },
            |chess, device, viewport| {
                assert_eq!(
                    chess.players(),
                    Players::HOT_SEAT,
                    "{device:?} {viewport:?}"
                );
            },
        ),
        (
            Device::Taps,
            |session, device| {
                session.choose(device, Row::NewGame);
                session.change(device, Row::Level, false);
                session.choose(device, Row::Start);
            },
            |chess, device, viewport| {
                assert_eq!(
                    chess.players(),
                    Players {
                        white: Player::Human,
                        black: Player::Computer(Level::Easy),
                    },
                    "{device:?} {viewport:?}"
                );
            },
        ),
        (
            Device::Api,
            |session, device| {
                session.choose(device, Row::Watch);
                session.change(device, Row::DuckMax, false);
                session.change(device, Row::CrowMin, true);
                session.choose(device, Row::Start);
            },
            |chess, device, viewport| {
                assert!(
                    matches!(chess.players().white, Player::Computer(_))
                        && matches!(chess.players().black, Player::Computer(_)),
                    "{device:?} {viewport:?}"
                );
                let slots = chess.birds().slots();
                assert_eq!(slots.len(), 2, "{device:?} {viewport:?}");
                assert!(slots[0].stop.unwrap() <= engine_common::ChessStrengthStop::Nodes30k);
                assert!(slots[1].stop.unwrap() >= engine_common::ChessStrengthStop::Nodes3k);
            },
        ),
    ];
    for (device, set_up, check) in cases {
        for viewport in SCREENS {
            let mut session = Session::new();
            session.viewport = viewport;
            // The first update holds nothing, as when the launcher's button
            // that started chess has been let go.
            session.tick();
            set_up(&mut session, device);
            let chess = session.chess();
            assert_eq!(chess.menu().page(), None, "{device:?} {viewport:?}");
            check(chess, device, viewport);
            assert_eq!(chess.game().position(), &Position::initial());
            // The panel's Menu opens the menu over the game, and its row
            // goes back to it.
            let started = chess.game().revision().session;
            session.act(device, ActionKind::Menu);
            assert_eq!(session.chess().menu().page(), Some(Page::Entry));
            session.choose(device, Row::BackToGame);
            assert_eq!(session.chess().menu().page(), None, "{device:?}");
            assert_eq!(session.chess().game().revision().session, started);
        }
    }
    // A game against the computer that a person plays through the menu.
    // Chess waits for whatever is held as it opens to be let go, so the
    // first update holds nothing.
    let mut session = Session::new();
    session.tick();
    session.choose(Device::Keyboard, Row::NewGame);
    session.choose(Device::Keyboard, Row::Start);
    assert_eq!(session.chess().players(), against(human, normal));
    session.play(Device::Keyboard, "e2e4");
    session.wait_until(|chess| chess.game().moves().len() == 2, "the reply");
    assert_eq!(session.chess().players(), against(human, normal));
}

#[test]
fn chess_keeps_its_game_through_leaving_watching_and_restarting() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(engine_chess_save::FILE_NAME);
    let normal = Players {
        white: Player::Human,
        black: Player::Computer(Level::Normal),
    };
    // A person plays the computer, and chess closes on the computer's reply.
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::Keyboard, Row::NewGame);
    session.choose(Device::Keyboard, Row::Start);
    session.play(Device::Keyboard, "e2e4");
    session.wait_until(|chess| chess.game().moves().len() == 2, "the reply");
    let played = session.chess().game().moves().to_vec();
    let seed = session.chess().seed();
    drop(session);
    // The file holds the game as chess closed on it.
    let kept = Checkpoint::decode(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept.actions(), 2);
    assert_eq!(kept.players(), normal);

    // Chess opens on it again, as after a restart, and offers it first.
    // Two computers play in between, and the game stays kept.
    let mut session = Session::keeping_in(directory.path());
    let rows = [Row::Continue, Row::NewGame, Row::Watch];
    assert_eq!(session.chess().menu().rows(), rows);
    session.choose(Device::Taps, Row::Watch);
    session.choose(Device::Taps, Row::Start);
    session.wait_until(|chess| chess.game().moves().len() == 2, "two moves");
    drop(session);
    assert_eq!(Checkpoint::decode(&std::fs::read(&file).unwrap()), Ok(kept));
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::DPad(0), Row::Continue);
    assert_eq!(session.chess().game().moves(), played);
    assert_eq!(session.chess().players(), normal);
    assert_eq!(session.chess().seed(), seed);

    // Once the person resigns, the game is finished, and no longer offered.
    session.act(Device::Keyboard, ActionKind::Resign);
    session.answer(Device::Keyboard, DialogButton::Resign);
    drop(session);
    let session = Session::keeping_in(directory.path());
    assert_eq!(session.chess().menu().rows(), [Row::NewGame, Row::Watch]);
}

/// The file's inode and when it was last written. Writing the same bytes
/// again would change one or the other.
#[cfg(unix)]
fn last_written(path: &Path) -> (u64, std::time::SystemTime) {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path).unwrap();
    (metadata.ino(), metadata.modified().unwrap())
}

#[cfg(unix)]
#[test]
fn chess_writes_its_game_once_for_each_action_and_leaves_a_game_found_alone() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(engine_chess_save::FILE_NAME);
    // Two players, so that nothing moves but for them. A pause waits for
    // the writes.
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::Keyboard, Row::NewGame);
    session.change(Device::Keyboard, Row::Mode, true);
    session.choose(Device::Keyboard, Row::Start);
    session.play(Device::Keyboard, "e2e4");
    session.key(GameKey::Pause);
    let written = last_written(&file);
    // A second of play without an action writes nothing.
    session.key(GameKey::Pause);
    for _ in 0..60 {
        session.tick();
    }
    session.key(GameKey::Pause);
    assert_eq!(last_written(&file), written);
    // The next action is written.
    session.key(GameKey::Pause);
    session.play(Device::Keyboard, "e7e5");
    session.key(GameKey::Pause);
    let kept = Checkpoint::decode(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept.actions(), 2);
    drop(session);
    // Chess opened on the game it found, and left, writes nothing either.
    let written = last_written(&file);
    let mut session = Session::keeping_in(directory.path());
    for _ in 0..60 {
        session.tick();
    }
    drop(session);
    assert_eq!(last_written(&file), written);
}

#[test]
fn a_pause_stops_the_time_before_two_computers_play_again() {
    let computers = Players {
        white: Player::Computer(Level::Easy),
        black: Player::Computer(Level::Easy),
    };
    let mut session = Session::new();
    session
        .chess_mut()
        .start(game(START, "f2f3 e7e5 g2g4 d8h4"), computers, 1);
    session.tick();
    let ended = session.chess().game().revision().session;
    let left = session.chess().next_game_in().unwrap();
    // A pause, however long, holds the result's time.
    session.key(GameKey::Pause);
    for _ in 0..1_200 {
        session.tick();
    }
    assert_eq!(session.chess().next_game_in(), Some(left));
    session.key(GameKey::Pause);
    assert!(!session.paused);
    // Then the two play again.
    let next = |chess: &ChessState| chess.game().revision().session != ended;
    session.wait_until(next, "the next game");
    assert!(session.chess().game().moves().is_empty());
    assert_eq!(session.chess().players(), computers);
}

#[test]
fn a_restart_from_the_pause_menu_finds_the_game_as_play_paused() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::Keyboard, Row::NewGame);
    session.change(Device::Keyboard, Row::Mode, true);
    session.choose(Device::Keyboard, Row::Start);
    session.play(Device::Keyboard, "e2e4 e7e5");
    // Restart opens chess anew, which reads the file, before this chess
    // closes. The pause before it waited for the last move to be written.
    session.key(GameKey::Pause);
    session.controls.request_restart();
    session.tick();
    assert!(!session.paused);
    session.tick();
    let rows = [Row::Continue, Row::NewGame, Row::Watch];
    assert_eq!(session.chess().menu().rows(), rows);
    session.choose(Device::Keyboard, Row::Continue);
    assert_eq!(session.chess().game().moves().len(), 2);
}

/// The clocks that a checkpoint of `clocks` holds, to the whole
/// millisecond below.
fn in_millis(clocks: Clocks) -> Clocks {
    let millis = |time: Duration| Duration::from_millis(time.as_millis() as u64);
    Clocks {
        white: millis(clocks.white),
        black: millis(clocks.black),
        ..clocks
    }
}

#[cfg(unix)]
#[test]
fn a_timed_game_keeps_its_clocks_through_a_pause_and_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(engine_chess_save::FILE_NAME);
    let saved = || Checkpoint::decode(&std::fs::read(&file).unwrap()).unwrap();
    // Two players, at three minutes and two seconds a move.
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::Keyboard, Row::NewGame);
    session.change(Device::Keyboard, Row::Mode, true);
    session.change(Device::Keyboard, Row::Time, true);
    session.choose(Device::Keyboard, Row::Start);
    session.play(Device::Keyboard, "e2e4");
    for _ in 0..60 {
        session.tick();
    }
    // A pause writes the clocks as they stand, and they stand still.
    session.key(GameKey::Pause);
    let paused = session.chess().clocks().unwrap();
    assert_eq!(saved().clocks(), Some(in_millis(paused)));
    assert_eq!(saved().actions(), 1);
    let written = last_written(&file);
    for _ in 0..120 {
        session.tick();
    }
    assert_eq!(session.chess().clocks(), Some(paused));
    // Restart opens chess anew, which reads the file, before this chess
    // closes, which writes nothing more: its clocks have not moved.
    session.controls.request_restart();
    session.tick();
    assert_eq!(last_written(&file), written);
    session.tick();
    session.choose(Device::Keyboard, Row::Continue);
    let resumed = session.chess().clocks().unwrap();
    assert_eq!(resumed.white, in_millis(paused).white);
    assert!(resumed.black < in_millis(paused).black);
    assert_eq!(session.chess().running(), Some(Color::Black));
    // Closing writes the clocks as they stand.
    let closed = session.chess().clocks().unwrap();
    drop(session);
    assert_eq!(saved().clocks(), Some(in_millis(closed)));
}

#[test]
fn r_restarts_a_timed_game_with_its_clocks_as_they_stood() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(engine_chess_save::FILE_NAME);
    let saved = || Checkpoint::decode(&std::fs::read(&file).unwrap()).unwrap();
    let mut session = Session::keeping_in(directory.path());
    session.choose(Device::Keyboard, Row::NewGame);
    session.change(Device::Keyboard, Row::Mode, true);
    session.change(Device::Keyboard, Row::Time, true);
    session.choose(Device::Keyboard, Row::Start);
    session.play(Device::Keyboard, "e2e4");
    for _ in 0..60 {
        session.tick();
    }
    // R restarts chess in play, with no pause. Black's second of thought
    // reaches the file before the new chess reads it.
    let stood = session.chess().clocks().unwrap();
    session.key(GameKey::Reset);
    assert_eq!(saved().clocks(), Some(in_millis(stood)));
    assert_eq!(saved().actions(), 1);
    session.choose(Device::Keyboard, Row::Continue);
    let resumed = session.chess().clocks().unwrap();
    assert_eq!(resumed.white, in_millis(stood).white);
    assert!(resumed.black < in_millis(stood).black);
    assert_eq!(session.chess().running(), Some(Color::Black));
}

#[test]
fn chess_publishes_a_timed_games_clocks_for_the_control_api() {
    let mut session = Session::new();
    session.tick();
    session.choose(Device::Api, Row::NewGame);
    session.change(Device::Api, Row::Mode, true);
    session.change(Device::Api, Row::Time, true);
    session.change(Device::Api, Row::Time, true);
    assert_eq!(session.status()["setup"]["time"], "5+3");
    session.change(Device::Api, Row::Time, false);
    assert_eq!(session.status()["setup"]["time"], "3+2");
    session.change(Device::Api, Row::Time, true);
    session.choose(Device::Api, Row::Start);
    session.tick();
    let clock = session.status()["clock"].clone();
    assert_eq!(clock["base_ms"], 300_000);
    assert_eq!(clock["increment_ms"], 3_000);
    assert!(clock["white_ms"].as_u64().unwrap() < 300_000, "{clock}");
    assert_eq!(clock["black_ms"], 300_000);
    assert_eq!(clock["running"], "white");
    // The move's increment, then Black's clock runs.
    let white = clock["white_ms"].as_u64().unwrap();
    session.play(Device::Api, "e2e4");
    let clock = session.status()["clock"].clone();
    assert!(clock["white_ms"].as_u64().unwrap() > white, "{clock}");
    assert_eq!(clock["running"], "black");
    // No clock runs under chess's menu.
    session.act(Device::Api, ActionKind::Menu);
    assert_eq!(session.status()["clock"]["running"], json!(null));

    // A loss on time, and the draw against a side that could never mate.
    let five_plus_three = TimeControl {
        base: Duration::from_secs(300),
        increment: Duration::from_secs(3),
    };
    let almost_out = Clocks {
        control: five_plus_three,
        white: Duration::from_millis(10),
        black: Duration::from_secs(300),
    };
    for (fen, result) in [
        (START, json!({"winner": "black", "by": "timeout"})),
        (
            "4k3/8/8/8/8/8/8/3QK3 w - - 0 1",
            json!({"winner": null, "by": "timeout-vs-insufficient-material"}),
        ),
    ] {
        session
            .chess_mut()
            .start_timed(game(fen, ""), Players::HOT_SEAT, 1, almost_out);
        session.tick();
        let status = session.status();
        assert_eq!(status["result"], result);
        assert_eq!(
            status["clock"],
            json!({
                "base_ms": 300_000,
                "increment_ms": 3_000,
                "white_ms": 0,
                "black_ms": 300_000,
                "running": null,
            })
        );
    }
}

#[test]
fn a_game_that_cannot_be_written_says_so_until_a_retry_writes_it() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("chess");
    // Chess opens with nothing kept, then a file takes the directory's
    // place, so that no write succeeds.
    let mut session = Session::keeping_in(&directory);
    std::fs::write(&directory, b"").unwrap();
    // A game for two, which moves only as they play.
    session.choose(Device::Keyboard, Row::NewGame);
    session.change(Device::Keyboard, Row::Mode, true);
    session.choose(Device::Keyboard, Row::Start);
    assert_eq!(session.chess().players(), Players::HOT_SEAT);
    session.wait_until(ChessState::unsaved, "the failed write");
    let status = scenario_chess::screen::status(session.chess());
    assert_eq!(status[2].map(|line| line.text), Some("Not saved"));
    let status = session.status();
    assert_eq!(status["save"], "failed");
    assert_eq!(status["kept"], "unfinished");
    assert_eq!(status["kept_on_board"], true);
    // Play goes on meanwhile. The move's own write fails too, and a pause
    // waits for it.
    session.play(Device::Keyboard, "e2e4");
    assert_eq!(session.chess().game().moves().len(), 1);
    session.key(GameKey::Pause);
    session.key(GameKey::Pause);
    assert!(!session.paused);
    // Once the directory can be made, a retry from the menu writes the game.
    std::fs::remove_file(&directory).unwrap();
    session.act(Device::Keyboard, ActionKind::Menu);
    session.choose(Device::Keyboard, Row::Retry);
    session.wait_until(|chess| !chess.unsaved(), "the retried write");
    let kept = std::fs::read(directory.join(engine_chess_save::FILE_NAME)).unwrap();
    assert_eq!(Checkpoint::decode(&kept).unwrap().actions(), 1);
    let status = scenario_chess::screen::status(session.chess());
    assert_ne!(status[2].map(|line| line.text), Some("Not saved"));
    assert_eq!(session.status()["save"], "saved");
}

/// The controls that chess names for the control API's `ui state`, and
/// the control the cursor is on. Each control names one target.
fn named(session: &mut Session) -> (Vec<UiControl>, String) {
    session
        .controls
        .publish_chess(&session.scenario, 1, session.paused);
    let offered = session.controls.chess_controls().unwrap();
    let (controls, selected) = offered.inventory();
    let mut targets = Vec::new();
    for control in &controls {
        let target = offered.target(&control.id);
        assert!(target.is_some(), "{}", control.id);
        assert!(!targets.contains(&target), "{}", control.id);
        targets.push(target);
    }
    (controls, selected)
}

/// One of chess's controls, by its name after `gameplay.chess.`.
fn control(name: &str, label: &str) -> UiControl {
    UiControl::new(format!("gameplay.chess.{name}"), label, true)
}

/// A row that holds a choice: the choice before and the next.
fn choice(name: &str, value: &str) -> [UiControl; 2] {
    [
        control(&format!("{name}.previous"), "‹").with_value(value),
        control(&format!("{name}.next"), "›").with_value(value),
    ]
}

#[test]
fn chess_names_its_screens_controls_for_the_control_api() {
    let mut session = Session::new();
    session.tick();
    let (controls, selected) = named(&mut session);
    assert_eq!(
        controls,
        [
            control("new-game", "New Game"),
            control("watch", "Watch Duck vs Crow")
        ]
    );
    assert_eq!(selected, "gameplay.chess.new-game");
    let offered = session.controls.chess_controls().unwrap();
    for unknown in [
        "gameplay.chess.mode",
        "gameplay.chess.start",
        "gameplay.chess.square.e9",
        "chess.new-game",
    ] {
        assert_eq!(offered.target(unknown), None, "{unknown}");
    }

    // A row that holds a choice offers the choice before and the next, and
    // the row is selected as a whole.
    session.choose(Device::Api, Row::NewGame);
    session.change(Device::Api, Row::Level, false);
    let (controls, selected) = named(&mut session);
    let mut expected = Vec::new();
    expected.extend(choice("mode", "One player"));
    expected.extend(choice("side", "Play as White"));
    expected.extend(choice("level", "Computer: Easy"));
    expected.extend(choice("time", "Time: Off"));
    expected.extend([control("start", "Start"), control("back", "Back")]);
    assert_eq!(controls, expected);
    assert_eq!(selected, "gameplay.chess.level");
    session.choose(Device::Api, Row::Back);
    session.choose(Device::Api, Row::Watch);
    let (controls, _) = named(&mut session);
    assert_eq!(
        controls[..8],
        choice("duck-min", "Duck min: 1k")
            .into_iter()
            .chain(choice("duck-max", "Duck max: 100k"))
            .chain(choice("crow-min", "Crow min: 1k"))
            .chain(choice("crow-max", "Crow max: 100k"))
            .collect::<Vec<_>>()
    );

    // The squares from a1 to h8 name the pieces on them, and the panel's
    // actions follow them.
    session.start(START, "e2e4");
    let (controls, selected) = named(&mut session);
    assert_eq!(controls.len(), 66);
    assert_eq!(
        controls[0],
        control("square.a1", "a1").with_value("White rook")
    );
    assert_eq!(controls[12], control("square.e2", "e2"));
    assert_eq!(
        controls[28],
        control("square.e4", "e4").with_value("White pawn")
    );
    assert_eq!(
        controls[60],
        control("square.e8", "e8").with_value("Black king")
    );
    assert_eq!(
        controls[63],
        control("square.h8", "h8").with_value("Black rook")
    );
    assert_eq!(
        controls[64..],
        [control("resign", "Resign"), control("menu", "Menu")]
    );
    let cursor = session.chess().controls().cursor();
    assert_eq!(selected, format!("gameplay.chess.square.{cursor}"));
    session.pick(Device::Api, square("g8"));
    assert_eq!(
        named(&mut session).0[62],
        control("square.g8", "g8").with_value("Black knight, picked up")
    );
    session.pick(Device::Api, square("g8"));
    assert_eq!(
        named(&mut session).0[62],
        control("square.g8", "g8").with_value("Black knight")
    );

    // The dialog's buttons, with the cursor on Cancel, and the panel's
    // action that opened it once it closes.
    session.act(Device::Api, ActionKind::Resign);
    let (controls, selected) = named(&mut session);
    assert_eq!(
        controls,
        [
            control("dialog.resign", "Resign"),
            control("dialog.cancel", "Cancel")
        ]
    );
    assert_eq!(selected, "gameplay.chess.dialog.cancel");
    session.answer(Device::Api, DialogButton::Cancel);
    assert_eq!(named(&mut session).1, "gameplay.chess.resign");

    // A claim that waits for its move, and the pieces a pawn may become.
    let mut session = Session::at(START, ALMOST_DANCE);
    assert_eq!(
        named(&mut session).0[64],
        control("claim-draw", "Claim draw")
    );
    session.act(Device::Api, ActionKind::ClaimDraw);
    assert_eq!(
        named(&mut session).0[64],
        control("claim-draw", "Cancel claim")
    );
    let mut session = Session::at(EVERY_KIND, "");
    session.play(Device::Api, "b7a8");
    let (controls, selected) = named(&mut session);
    assert_eq!(
        controls,
        [
            control("promotion.queen", "Queen"),
            control("promotion.rook", "Rook"),
            control("promotion.bishop", "Bishop"),
            control("promotion.knight", "Knight")
        ]
    );
    assert_eq!(selected, "gameplay.chess.promotion.queen");
}

#[test]
fn an_activation_waits_for_the_next_update_and_a_pause_or_another_request_drops_it() {
    let mut session = Session::new();
    session.tick();
    let watching = |session: &Session| session.chess().menu().page() == Some(Page::Watch);

    // The host gives chess the target at its next update, and takes no
    // other request meanwhile.
    let serial = session
        .controls
        .request_chess(Target::Row(Row::Watch))
        .unwrap();
    assert_eq!(
        session.controls.request_chess(Target::Row(Row::NewGame)),
        None
    );
    assert_eq!(session.controls.chess_answer(serial), None);
    assert!(!watching(&session));
    session.tick();
    assert_eq!(session.controls.chess_answer(serial), Some(true));
    assert!(watching(&session));
    assert_eq!(session.controls.chess_answer(serial + 1), None);

    // A pause holds chess where it stands, as it holds taps.
    session.paused = true;
    let paused = session
        .controls
        .request_chess(Target::Row(Row::Back))
        .unwrap();
    session.tick();
    assert_eq!(session.controls.chess_answer(paused), Some(false));
    assert!(watching(&session));

    // A request put in its place drops it, and so does chess closing, which
    // clears the host's requests and forgets chess's controls.
    session.paused = false;
    let displaced = session
        .controls
        .request_chess(Target::Row(Row::Back))
        .unwrap();
    session.controls.request_pause();
    assert_eq!(session.controls.chess_answer(displaced), Some(false));
    session.tick();
    assert!(session.paused);
    session.paused = false;
    assert!(!named(&mut session).0.is_empty());
    let cleared = session
        .controls
        .request_chess(Target::Row(Row::Back))
        .unwrap();
    session.controls.clear();
    assert_eq!(session.controls.chess_answer(cleared), Some(false));
    assert!(session.controls.chess_controls().is_none());
    session.tick();
    assert!(watching(&session));
}

#[test]
fn chess_publishes_its_game_and_its_menu_for_the_control_api() {
    // Chess opens on its menu, over a game for two at the start.
    let mut session = Session::new();
    let number = session.chess().game().revision().session;
    assert_eq!(
        session.status(),
        json!({
            "version": 1,
            "scenario_revision": 1,
            "paused": false,
            "game": number,
            "actions": 0,
            "seed": number,
            "white": {"player": "human"},
            "black": {"player": "human"},
            "position": START,
            "side_to_move": "white",
            "move_number": 1,
            "check": false,
            "last_move": null,
            "search": null,
            "clock": null,
            "result": null,
            "next_game_in_ms": null,
            "menu": "entry",
            "setup": {
                "mode": "one-player",
                "side": "white",
                "level": "normal",
                "time": "off",
                "duck_min": "1k",
                "duck_max": "100k",
                "crow_min": "1k",
                "crow_max": "100k",
            },
            "kept": "none",
            "kept_on_board": false,
            "save": "off",
        })
    );
    session.paused = true;
    assert_eq!(session.status()["paused"], true);
    session.paused = false;

    // The pages of the menu, and what they choose.
    session.choose(Device::Keyboard, Row::Watch);
    session.change(Device::Keyboard, Row::DuckMin, true);
    session.change(Device::Keyboard, Row::CrowMax, false);
    let status = session.status();
    assert_eq!(status["menu"], "watch");
    assert_eq!(status["setup"]["duck_min"], "3k");
    assert_eq!(status["setup"]["duck_max"], "100k");
    assert_eq!(status["setup"]["crow_min"], "1k");
    assert_eq!(status["setup"]["crow_max"], "30k");
    session.key(GameKey::Back);
    assert_eq!(session.status()["menu"], "entry");
    session.choose(Device::Keyboard, Row::NewGame);
    assert_eq!(session.status()["menu"], "new-game");
    session.change(Device::Keyboard, Row::Mode, true);
    assert_eq!(session.status()["setup"]["mode"], "two-players");
    session.change(Device::Keyboard, Row::Mode, true);
    session.change(Device::Keyboard, Row::Side, true);
    session.change(Device::Keyboard, Row::Level, false);
    session.choose(Device::Keyboard, Row::Start);

    // A game against the computer at Easy, as Black, kept for the person.
    let status = session.status();
    assert_eq!(status["menu"], json!(null));
    assert_eq!(
        status["setup"],
        json!({
            "mode": "one-player",
            "side": "black",
            "level": "easy",
            "time": "off",
            "duck_min": "3k",
            "duck_max": "100k",
            "crow_min": "1k",
            "crow_max": "30k",
        })
    );
    assert_eq!(
        status["white"],
        json!({"player": "computer", "level": "easy", "bird": "duck"})
    );
    assert_eq!(status["black"], json!({"player": "human"}));
    assert_eq!(status["kept"], "unfinished");
    assert_eq!(status["kept_on_board"], true);
    // The computer's search thinks, then its move waits for the interval.
    // Real time passes between the updates, for the search.
    let mut searches = Vec::new();
    while session.chess().game().moves().is_empty() {
        let search = session.status()["search"].clone();
        if searches.last() != Some(&search) {
            searches.push(search);
        }
        thread::sleep(Duration::from_millis(5));
        session.tick();
    }
    assert!(
        searches == [json!("thinking"), json!("chosen")] || searches == [json!("chosen")],
        "{searches:?}"
    );
    let status = session.status();
    let played = session.chess().game().moves()[0];
    assert_eq!(status["search"], json!(null));
    assert_eq!(status["actions"], 1);
    assert_eq!(status["side_to_move"], "black");
    assert_eq!(status["move_number"], 1);
    assert_eq!(status["last_move"], json!(played.to_string()));
    assert_eq!(
        status["position"],
        json!(session.chess().game().position().to_string())
    );

    // Over the kept game, a new game for people asks first.
    session.act(Device::Keyboard, ActionKind::Menu);
    session.choose(Device::Keyboard, Row::NewGame);
    session.choose(Device::Keyboard, Row::Start);
    assert_eq!(session.status()["menu"], "replace");
    session.key(GameKey::Back);
    session.key(GameKey::Back);
    session.choose(Device::Keyboard, Row::BackToGame);

    // The person resigns.
    session.act(Device::Taps, ActionKind::Resign);
    session.answer(Device::Taps, DialogButton::Resign);
    let status = session.status();
    assert_eq!(
        status["result"],
        json!({"winner": "white", "by": "resignation"})
    );
    assert_eq!(status["kept"], "finished");

    // A check, a stalemate, and two computers' checkmate, with the time
    // before they play again.
    session.start(START, "e2e4 f7f6 d1h5");
    assert_eq!(session.status()["check"], true);
    session.start("7k/8/6K1/5Q2/8/8/8/8 w - - 0 1", "f5f7");
    let status = session.status();
    assert_eq!(status["result"], json!({"winner": null, "by": "stalemate"}));
    let computers = Players {
        white: Player::Computer(Level::Easy),
        black: Player::Computer(Level::Easy),
    };
    session
        .chess_mut()
        .start(game(START, "f2f3 e7e5 g2g4 d8h4"), computers, 1);
    session.tick();
    let status = session.status();
    assert_eq!(
        status["result"],
        json!({"winner": "black", "by": "checkmate"})
    );
    let left = status["next_game_in_ms"].as_u64().unwrap();
    assert!((9_900..10_000).contains(&left), "{left} ms");

    // A file that cannot be read.
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(engine_chess_save::FILE_NAME);
    std::fs::write(file, b"not a game").unwrap();
    let status = Session::keeping_in(directory.path()).status();
    assert_eq!(status["kept"], "unreadable");
    assert_eq!(status["save"], "saved");
}

#[test]
fn keys_and_both_controllers_map_onto_the_chess_buttons() {
    let gamepads = Rc::new(RefCell::new(GamepadInput::default()));
    let mut input = ClientInput::new(Rc::clone(&gamepads));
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
        input.press(key);
        assert_eq!(input.chess_buttons(), Buttons::of(&[button]), "{key:?}");
        input.release(key);
    }
    // Escape, pausing and the controls are the host's.
    for key in [GameKey::Back, GameKey::Pause, GameKey::Controls] {
        input.press(key);
        assert_eq!(input.chess_buttons(), Buttons::NONE, "{key:?}");
        input.release(key);
    }

    /// Sets what a controller holds.
    type Hold = fn(&mut GamepadSeatInput);
    let held: [(Hold, Button); 10] = [
        (|pad| pad.dpad_up = true, Button::Up),
        (|pad| pad.left_stick_y = 0.6, Button::Up),
        (|pad| pad.dpad_down = true, Button::Down),
        (|pad| pad.left_stick_y = -0.6, Button::Down),
        (|pad| pad.dpad_left = true, Button::Left),
        (|pad| pad.left_stick_x = -0.6, Button::Left),
        (|pad| pad.dpad_right = true, Button::Right),
        (|pad| pad.left_stick_x = 0.6, Button::Right),
        (|pad| pad.south = true, Button::Confirm),
        (|pad| pad.east = true, Button::Back),
    ];
    for seat in 0..2 {
        for (hold, button) in held {
            let mut pad = connected(hold);
            gamepads.borrow_mut().set_seat(seat, pad.clone());
            assert_eq!(input.chess_buttons(), Buttons::of(&[button]), "seat {seat}");
            pad.connected = false;
            gamepads.borrow_mut().set_seat(seat, pad);
            assert_eq!(input.chess_buttons(), Buttons::NONE, "seat {seat} gone");
        }
        // A stick short of halfway, the other face buttons, Start and
        // Select do nothing here.
        let idle = connected(|pad| {
            (pad.left_stick_x, pad.left_stick_y) = (0.4, -0.4);
            (pad.north, pad.west, pad.start, pad.select) = (true, true, true, true);
        });
        gamepads.borrow_mut().set_seat(seat, idle);
        assert_eq!(input.chess_buttons(), Buttons::NONE, "seat {seat} idle");
        gamepads
            .borrow_mut()
            .set_seat(seat, GamepadSeatInput::default());
    }

    // The keyboard and both controllers play together.
    input.press(GameKey::NesUp);
    let mut pads = gamepads.borrow_mut();
    pads.set_seat(0, connected(|pad| pad.south = true));
    pads.set_seat(1, connected(|pad| pad.east = true));
    drop(pads);
    assert_eq!(
        input.chess_buttons(),
        Buttons::of(&[Button::Up, Button::Confirm, Button::Back])
    );
}

#[test]
fn the_keyboard_each_controller_taps_and_the_api_play_every_kind_of_move() {
    let expected = game(EVERY_KIND, EVERY_KIND_MOVES);
    for (device, backend) in [
        (Device::Keyboard, RenderBackend::Vector),
        (Device::DPad(0), RenderBackend::Vector),
        (Device::Stick(1), RenderBackend::Vector),
        (Device::Taps, RenderBackend::Vector),
        (Device::Taps, RenderBackend::Raster),
        (Device::Api, RenderBackend::Vector),
    ] {
        let mut session = Session::new();
        session.backend = backend;
        session.start(EVERY_KIND, "");
        // Each move follows the last while it is still crossing the board.
        session.play(device, EVERY_KIND_MOVES);
        assert_eq!(session.chess().game(), &expected, "{device:?} {backend:?}");
    }
}

#[test]
fn claims_and_resignations_answer_keys_controllers_taps_and_the_api() {
    // The keys claim the threefold repetition as it stands.
    let mut session = Session::at(START, DANCE);
    session.act(Device::Keyboard, ActionKind::ClaimDraw);
    let claimed = Some(Outcome::Draw(DrawReason::ThreefoldClaim));
    assert_eq!(session.chess().game().outcome(), claimed);

    // A controller claims it by naming Black's knight's way home, which is
    // not played.
    let mut session = Session::at(START, ALMOST_DANCE);
    session.act(Device::DPad(1), ActionKind::ClaimDraw);
    session.play(Device::DPad(1), "f6g8");
    assert_eq!(session.chess().game().outcome(), claimed);
    assert_eq!(
        session.chess().game().position(),
        game(START, ALMOST_DANCE).position()
    );

    // The control API claims the same way, and cancels a resignation before
    // it resigns.
    let mut session = Session::at(START, ALMOST_DANCE);
    session.act(Device::Api, ActionKind::ClaimDraw);
    session.play(Device::Api, "f6g8");
    assert_eq!(session.chess().game().outcome(), claimed);
    let mut session = Session::at(START, "e2e4");
    session.act(Device::Api, ActionKind::Resign);
    session.answer(Device::Api, DialogButton::Cancel);
    assert_eq!(session.chess().game().outcome(), None);
    session.act(Device::Api, ActionKind::Resign);
    session.answer(Device::Api, DialogButton::Resign);
    assert_eq!(
        session.chess().game().outcome(),
        Some(Outcome::Resignation {
            winner: Color::White
        })
    );

    // White resigns with the other controller's stick, past the dialog's
    // Cancel.
    let mut session = Session::at(START, "");
    session.act(Device::Stick(0), ActionKind::Resign);
    session.answer(Device::Stick(0), DialogButton::Resign);
    let resigned = |winner| Some(Outcome::Resignation { winner });
    assert_eq!(session.chess().game().outcome(), resigned(Color::Black));

    // Black resigns by taps in each size of window, which the screen
    // follows.
    let mut session = Session::new();
    for viewport in SCREENS {
        session.viewport = viewport;
        session.start(START, "e2e4");
        let view = View::new(viewport.width, viewport.height);
        assert_eq!(session.chess().layout().view(), view);
        session.act(Device::Taps, ActionKind::Resign);
        session.answer(Device::Taps, DialogButton::Resign);
        assert_eq!(
            session.chess().game().outcome(),
            resigned(Color::White),
            "{viewport:?}"
        );
    }
}

#[test]
fn escape_goes_back_before_it_pauses() {
    let promoting = "4k3/1P6/8/8/8/8/8/4K3 w - - 0 1";
    // What is open, and the Escapes it takes to close it all. Closing a
    // promotion's choice leaves its pawn picked up.
    type Open = fn(&mut Session);
    let cases: [(&str, &str, &str, usize, Open); 6] = [
        ("a piece picked up", START, "", 1, |session| {
            session.pick(Device::Keyboard, square("e2"));
        }),
        ("a promotion's choice", promoting, "", 2, |session| {
            session.play(Device::Keyboard, "b7b8");
        }),
        (
            "a claim waiting for its move",
            START,
            ALMOST_DANCE,
            1,
            |session| {
                session.act(Device::Keyboard, ActionKind::ClaimDraw);
            },
        ),
        ("the resignation dialog", START, "", 1, |session| {
            session.act(Device::Keyboard, ActionKind::Resign);
        }),
        ("chess's menu", START, "", 1, |session| {
            session.act(Device::Keyboard, ActionKind::Menu);
        }),
        ("a page of chess's menu", START, "", 2, |session| {
            session.act(Device::Keyboard, ActionKind::Menu);
            session.choose(Device::Keyboard, Row::Watch);
        }),
    ];
    for (what, fen, moves, escapes, open) in cases {
        let mut session = Session::at(fen, moves);
        open(&mut session);
        for _ in 0..escapes {
            assert!(session.chess().can_go_back(), "{what}");
            session.key(GameKey::Back);
            assert!(!session.paused, "{what}: Escape goes back");
        }
        assert!(!session.chess().can_go_back(), "{what}: all closed");
        assert_eq!(session.chess().game(), &game(fen, moves), "{what}");
        session.key(GameKey::Back);
        assert!(session.paused, "{what}: then Escape pauses");
        session.key(GameKey::Back);
        assert!(!session.paused, "{what}: and resumes");
        open(&mut session);
        assert!(session.chess().can_go_back(), "{what} opens again");
    }
    // The menu that chess opens on has no game to go back to, so Escape
    // pauses at once.
    let mut session = Session::new();
    assert!(!session.chess().can_go_back());
    session.key(GameKey::Back);
    assert!(session.paused);
    session.key(GameKey::Back);
    assert!(!session.paused);
    assert_eq!(session.chess().menu().page(), Some(Page::Entry));
}

#[test]
fn a_button_held_as_play_resumes_acts_once_let_go() {
    // Held in play, Confirm picks up the pawn on the cursor's square.
    let mut session = Session::at(START, "");
    session.pad(0, |pad| pad.south = true);
    session.tick();
    assert_eq!(session.chess().controls().selection(), Some(square("e2")));

    // Held as play resumes, as when it chose Resume in the pause menu, it
    // waits to be let go.
    let mut session = Session::at(START, "");
    session.key(GameKey::Back);
    assert!(session.paused);
    session.pad(0, |pad| pad.south = true);
    session.key(GameKey::Back);
    assert!(!session.paused);
    for _ in 0..30 {
        session.tick();
    }
    assert_eq!(session.chess().controls().selection(), None);
    session.pad(0, |_| {});
    session.tick();
    session.pad_press(0, |pad| pad.south = true);
    assert_eq!(session.chess().controls().selection(), Some(square("e2")));
}

#[test]
fn black_station_taps_land_on_the_rotated_board_in_every_projection() {
    use engine_chess_save::station::{Entry, Match, Play, Preset, Seat, Side, Terms, Turn};
    for backend in [RenderBackend::Raster, RenderBackend::Vector] {
        for viewport in SCREENS {
            let tmp = tempfile::tempdir().unwrap();
            let mut game = Match::new(
                Terms {
                    game: 77,
                    seed: 81,
                    white: Seat::Human,
                    black: Seat::Human,
                    time: Preset::Off,
                },
                Side::Black,
                "Other".into(),
            )
            .unwrap();
            game.receive(&Turn {
                before: game.tip(),
                entry: Entry {
                    actor: Side::White,
                    play: Play::Move {
                        text: "e2e4".into(),
                    },
                    elapsed_ms: None,
                },
            })
            .unwrap();
            game.save(tmp.path()).unwrap();
            let mut s = Session::keeping_in(tmp.path());
            s.viewport = viewport;
            s.backend = backend;
            s.tick();
            s.activate(Target::Row(Row::StationGame));
            s.activate(Target::Row(Row::ResumeStation));
            s.tick();
            assert_eq!(s.chess().seat(), Some(Color::Black));
            assert_eq!(s.chess().controls().cursor(), square("e7"));
            s.pick(Device::Taps, square("e7"));
            assert_eq!(s.chess().controls().selection(), Some(square("e7")));
            s.pick(Device::Taps, square("e5"));
            s.tick();
            assert_eq!(s.status()["last_move"], "e7e5");
            assert_eq!(s.status()["station"]["pending"], true);
            assert_eq!(s.status()["station"]["apart"], true);
            assert!(!tmp.path().join(engine_chess_save::FILE_NAME).exists());
        }
    }
}

#[test]
fn autostart_chess_launches_directly_into_watch_mode_and_persists_range_edits() {
    use engine_common::{ChessSettings, ChessStrengthRange, ChessStrengthStop};

    let mut settings = Settings::default();
    settings.chess = ChessSettings {
        duck: ChessStrengthRange::new(ChessStrengthStop::Nodes10k, ChessStrengthStop::Nodes10k),
        crow: ChessStrengthRange::new(ChessStrengthStop::Nodes30k, ChessStrengthStop::Nodes30k),
        autostart_watch: true,
    };
    let mut session = Session::with_settings(settings);
    let status = session.status();
    assert_eq!(status["menu"], json!(null));
    let white_bird = status["white"]["bird"].as_str().unwrap();
    let black_bird = status["black"]["bird"].as_str().unwrap();
    assert!(
        (white_bird == "duck" && black_bird == "crow")
            || (white_bird == "crow" && black_bird == "duck")
    );
    if white_bird == "duck" {
        assert_eq!(status["white"]["strength"], "10k");
        assert_eq!(status["black"]["strength"], "30k");
    } else {
        assert_eq!(status["white"]["strength"], "30k");
        assert_eq!(status["black"]["strength"], "10k");
    }

    // Editing Watch strength ranges in the menu invokes the persistence sink.
    let saved = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink_saved = std::sync::Arc::clone(&saved);
    session.controls.set_chess_settings_sink(move |chess| {
        sink_saved.lock().unwrap().push(chess);
    });
    session.tick();
    session.act(Device::Keyboard, ActionKind::Menu);
    session.choose(Device::Keyboard, Row::Watch);
    session.change(Device::Keyboard, Row::DuckMax, true);
    let recorded = saved.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].duck.min, ChessStrengthStop::Nodes10k);
    assert_eq!(recorded[0].duck.max, ChessStrengthStop::Nodes30k);
    assert!(!recorded[0].autostart_watch);
}
