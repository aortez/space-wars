//! The standalone chess screen through both adapters, with the client's text
//! overlay, at the sizes the game serves. Set
//! `SPACEWARS_CHESS_SCREEN_ARTIFACTS` to a directory to keep the captures.

use super::tanks::{CapturePlatform, draw};
use super::*;
use crate::gpu_scene::{mesh::MeshBuilder, plan};
use crate::render::{FrameLayout, Viewport};
use crate::thruster_visual_tests::write_png;
use engine_chess::{Action as GameAction, Color, Game, Move, Position, Square};
use engine_common::{Action, PointerAction, PointerPhase, RenderPoint, RenderRect, Scenario};
use scenario_chess::controls::Focus;
use scenario_chess::layout::{ActionKind, Toward, centre};
use scenario_chess::menu::{Row, TIMES};
use scenario_chess::{
    Button, Buttons, ChessAction, ChessConfig, ChessScenario, ChessState, Clocks, Level, Player,
    Players, View,
};
use std::time::Duration;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const TICK: Duration = Duration::from_micros(16_667);

/// The screen's background, the cursor's colour, the status's words and
/// the grounds of White's clock and Black's, as the adapters paint them.
const BACKGROUND: [u8; 3] = [20, 23, 28];
const CURSOR: [u8; 3] = [64, 179, 255];
const TEXT: [u8; 3] = [242, 242, 235];
const WHITE_CLOCK: [u8; 3] = [235, 235, 227];
const BLACK_CLOCK: [u8; 3] = [5, 5, 8];

fn mv(text: &str) -> Move {
    Move::parse(text).unwrap()
}

fn square(name: &str) -> Square {
    Square::from_name(name).unwrap()
}

/// The game reached from `fen` by `moves`, on a screen of `view`, with
/// nothing held.
fn table(fen: &str, moves: &str, players: Players, view: View) -> ChessState {
    let mut game = Game::new(1, Position::from_fen(fen).unwrap());
    for text in moves.split_whitespace() {
        let player = game.position().side_to_move();
        game.apply(game.revision(), player, GameAction::Move(mv(text)))
            .unwrap();
    }
    let config = ChessConfig {
        players,
        view,
        ..ChessConfig::default()
    };
    let mut state = ChessScenario::init(config, 1);
    state.start(game, players, 1);
    step(&mut state, &[ChessAction::Hold(Buttons::NONE).encode()]);
    state
}

fn hot_seat(fen: &str, moves: &str, view: View) -> ChessState {
    table(fen, moves, Players::HOT_SEAT, view)
}

/// That game for two, timed with `clocks`, after a tick with nothing held.
fn timed(fen: &str, moves: &str, view: View, clocks: Clocks) -> ChessState {
    let mut state = hot_seat(fen, "", view);
    let mut game = Game::new(1, Position::from_fen(fen).unwrap());
    for text in moves.split_whitespace() {
        let player = game.position().side_to_move();
        game.apply(game.revision(), player, GameAction::Move(mv(text)))
            .unwrap();
    }
    state.start_timed(game, Players::HOT_SEAT, 1, clocks);
    step(&mut state, &[ChessAction::Hold(Buttons::NONE).encode()]);
    state
}

fn step(state: &mut ChessState, actions: &[Action]) {
    ChessScenario::step(state, actions, TICK);
}

fn press(state: &mut ChessState, button: Button) {
    step(state, &[ChessAction::Press(button).encode()]);
}

fn tap(state: &mut ChessState, point: RenderPoint) {
    for phase in [PointerPhase::Press, PointerPhase::Release] {
        let pointer = Action::Pointer(PointerAction {
            position: point,
            phase,
        });
        step(state, &[pointer]);
    }
}

fn middle(area: RenderRect) -> RenderPoint {
    RenderPoint::new(
        (area.min.x + area.max.x) / 2.0,
        (area.min.y + area.max.y) / 2.0,
    )
}

fn tap_square(state: &mut ChessState, name: &str) {
    let board = state.layout().board().unwrap();
    tap(state, middle(board.square_rect(square(name))));
}

fn tap_action(state: &mut ChessState, kind: ActionKind) {
    let area = state.layout().action(kind);
    tap(state, middle(area));
}

/// Steps the cursor off the board to the panel's first action.
fn to_panel(state: &mut ChessState) {
    let button = match state.layout().toward_panel() {
        Toward::Up => Button::Up,
        Toward::Down => Button::Down,
        Toward::Left => Button::Left,
        Toward::Right => Button::Right,
    };
    for _ in 0..9 {
        if state.controls().focus() != Focus::Board {
            return;
        }
        press(state, button);
    }
    panic!("the cursor never reached the panel");
}

/// The screens to capture: what each shows, and how it is reached.
fn screens(view: View) -> Vec<(&'static str, ChessState)> {
    let mut screens = Vec::new();
    screens.push(("start", hot_seat(START, "", view)));

    // A busy middlegame, the knight on f3 picked up after Black castled.
    let mut state = hot_seat(
        START,
        "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6 e1g1 f8e7 f1e1 b7b5 a4b3 d7d6 c2c3 e8g8",
        view,
    );
    tap_square(&mut state, "f3");
    screens.push(("selected", state));

    // A check, and a tap on a piece of the player not to move.
    let mut state = hot_seat(START, "e2e4 e7e5 d1h5 b8c6 h5f7", view);
    tap_square(&mut state, "e4");
    screens.push(("check-and-notice", state));

    // A white pawn takes on a8 and becomes a rook, the second piece.
    let mut state = hot_seat("r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1", "", view);
    tap_square(&mut state, "b7");
    tap_square(&mut state, "a8");
    press(&mut state, Button::Down);
    screens.push(("promotion-white", state));

    // A black pawn reaches the first rank, its pieces up the file.
    let mut state = hot_seat("4k3/8/8/8/8/8/1p6/4K3 b - - 0 1", "", view);
    tap_square(&mut state, "b2");
    tap_square(&mut state, "b1");
    screens.push(("promotion-black", state));

    // A draw that may be claimed as the position stands, the cursor on the
    // claim.
    let mut state = hot_seat(START, "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8", view);
    to_panel(&mut state);
    screens.push(("claim", state));

    // A draw claimed by naming Black's knight going home.
    let mut state = hot_seat(START, "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1", view);
    tap_action(&mut state, ActionKind::ClaimDraw);
    tap_square(&mut state, "f6");
    screens.push(("claiming", state));

    let mut state = hot_seat(START, "e2e4 e7e5", view);
    tap_action(&mut state, ActionKind::Resign);
    screens.push(("resign", state));

    screens.push(("checkmate", hot_seat(START, "f2f3 e7e5 g2g4 d8h4", view)));
    screens.push((
        "stalemate",
        hot_seat("7k/4Q3/6K1/8/8/8/8/8 w - - 0 1", "e7f7", view),
    ));

    // A knight halfway to f3.
    let mut state = hot_seat(START, "e2e4 e7e5", view);
    tap_square(&mut state, "g1");
    tap_square(&mut state, "f3");
    for _ in 0..5 {
        step(&mut state, &[]);
    }
    screens.push(("moving", state));

    let computer = Players {
        white: Player::Human,
        black: Player::Computer(Level::Normal),
    };
    screens.push(("computer", table(START, "e2e4", computer, view)));

    // Watch (Duck vs Crow) mid-game with Duck hopping after moving, and a
    // finished game with Duck winning and Crow bowing.
    let watch_settings = engine_common::ChessSettings {
        duck: engine_common::ChessStrengthRange::new(
            engine_common::ChessStrengthStop::Nodes10k,
            engine_common::ChessStrengthStop::Nodes10k,
        ),
        crow: engine_common::ChessStrengthRange::new(
            engine_common::ChessStrengthStop::Nodes30k,
            engine_common::ChessStrengthStop::Nodes30k,
        ),
        autostart_watch: true,
    };
    let mut watch = ChessScenario::init(
        ChessConfig {
            view,
            watch_settings,
            start_watch: true,
            ..ChessConfig::default()
        },
        2,
    );
    let _ = watch.play(
        watch.game().revision(),
        Color::White,
        GameAction::Move(mv("e2e4")),
    );
    for _ in 0..8 {
        step(&mut watch, &[]);
    }
    screens.push(("watch-birds", watch));

    let mut watch_won = ChessScenario::init(
        ChessConfig {
            view,
            watch_settings,
            start_watch: true,
            ..ChessConfig::default()
        },
        2,
    );
    for text in ["f2f3", "e7e5", "g2g4", "d8h4"] {
        let mover = watch_won.game().position().side_to_move();
        watch_won
            .play(
                watch_won.game().revision(),
                mover,
                GameAction::Move(mv(text)),
            )
            .unwrap();
    }
    for _ in 0..8 {
        step(&mut watch_won, &[]);
    }
    screens.push(("watch-birds-won", watch_won));

    // A timed game with Black to move under ten seconds, and one that Black
    // has run out of time in.
    let clocks = Clocks {
        control: TIMES[2].unwrap(),
        white: Duration::from_millis(245_300),
        black: Duration::from_millis(7_250),
    };
    screens.push(("timed", timed(START, "e2e4", view, clocks)));
    let out = Clocks {
        black: Duration::from_millis(10),
        ..clocks
    };
    screens.push(("timed-out", timed(START, "e2e4", view, out)));

    // Chess's menu as chess opens on it, then the setup of a new game
    // against the computer with the cursor on its level, and the setup of
    // a game to watch.
    let opened = || {
        let config = ChessConfig {
            view,
            menu: true,
            ..ChessConfig::default()
        };
        let mut state = ChessScenario::init(config, 1);
        step(&mut state, &[ChessAction::Hold(Buttons::NONE).encode()]);
        state
    };
    screens.push(("menu", opened()));
    let mut state = opened();
    press(&mut state, Button::Confirm);
    press(&mut state, Button::Down);
    press(&mut state, Button::Down);
    press(&mut state, Button::Right);
    screens.push(("menu-new-game", state));
    let mut state = opened();
    press(&mut state, Button::Down);
    press(&mut state, Button::Confirm);
    screens.push(("menu-watch", state));
    // The menu over a game, from the panel.
    let mut state = hot_seat(START, "e2e4 e7e5", view);
    tap_action(&mut state, ActionKind::Menu);
    screens.push(("menu-over-game", state));
    use engine_chess_save::station::{Match, Preset, Seat, Side, Terms};
    use scenario_chess::{Target, menu::Stations};
    let activate = |state: &mut ChessState, row| {
        step(state, &[ChessAction::Activate(Target::Row(row)).encode()])
    };
    let mut state = opened();
    state.set_stations(Stations {
        peers: vec!["Kitchen".into(), "Library".into()],
        ..Default::default()
    });
    activate(&mut state, Row::NewGame);
    activate(&mut state, Row::StationNew);
    screens.push(("station-setup", state));
    let incoming = || {
        let mut state = opened();
        state.set_stations(Stations {
            incoming: Some((
                3,
                "Kitchen".into(),
                Color::White,
                Preset::FifteenPlusTen,
                Player::Computer(Level::Hard),
            )),
            saved: Some(scenario_chess::menu::StationGame {
                id: 5,
                opponent: "Library".into(),
                local: Color::Black,
                turn: Some(Color::White),
            }),
            replace: true,
            ..Default::default()
        });
        activate(&mut state, Row::Invitation);
        state
    };
    screens.push(("station-invitation", incoming()));
    let mut state = incoming();
    activate(&mut state, Row::Accept);
    screens.push(("station-replace", state));
    let mut state = opened();
    let m = Match::new(
        Terms {
            game: 4,
            seed: 1,
            white: Seat::Human,
            black: Seat::Human,
            time: Preset::FivePlusThree,
        },
        Side::Black,
        "Kitchen".into(),
    )
    .unwrap();
    state.open_station(&m);
    state.update_station(
        &m,
        scenario_chess::station::Activity::Playing,
        Some("Other station"),
    );
    screens.push(("station-black", state));
    screens
}

fn pixel(pixels: &SharedPixelBuffer<Rgb8Pixel>, x: f32, y: f32) -> [u8; 3] {
    let at = pixels.as_slice()[y as usize * pixels.width() as usize + x as usize];
    [at.r, at.g, at.b]
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

/// The pixels of `area`, a part of the world, which is a pixel a unit with
/// y up.
fn pixels_in(
    pixels: &SharedPixelBuffer<Rgb8Pixel>,
    area: RenderRect,
    height: f32,
) -> impl Iterator<Item = [u8; 3]> + '_ {
    let rows = (height - area.max.y).ceil() as u32..(height - area.min.y).floor() as u32;
    let columns = area.min.x.ceil() as u32..area.max.x.floor() as u32;
    rows.flat_map(move |y| columns.clone().map(move |x| (x as f32, y as f32)))
        .map(|(x, y)| pixel(pixels, x, y))
}

#[test]
fn the_chess_screen_reads_at_every_size_through_both_adapters() {
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(CapturePlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let output = std::env::var_os("SPACEWARS_CHESS_SCREEN_ARTIFACTS").map(|path| {
        let path = std::path::PathBuf::from(path);
        let path = if path.is_absolute() {
            path
        } else {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(path)
        };
        std::fs::create_dir_all(&path).unwrap();
        path
    });
    let mut index = String::from("<!doctype html><title>Chess screens</title>\n");
    let mut failures = Vec::new();
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        let viewport = Viewport::new(width as f32, height as f32);
        let view = View::new(width as f32, height as f32);
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        for (name, state) in screens(view) {
            let frame = ChessScenario::render_frame(&state);
            let layout = state.layout();
            let board = layout.board().unwrap();
            let short = view.width.min(view.height);
            let ring = (0.08 * board.square_side()).max(2.0);
            // The band along the view's edges, where nothing is drawn: the
            // margin, less the ring that the cursor puts around an action
            // and a pixel for the edges' blending.
            let band = (0.025 * short - ring).floor() - 1.0;
            for (adapter, vector) in [("raster", false), ("vector", true)] {
                let case = format!("{name} {width}x{height} {adapter}");
                let pixels = draw(&ui, &windows.borrow()[0], &frame, viewport, vector);
                assert_eq!((pixels.width(), pixels.height()), (width, height));
                // Nothing reaches the edges of the view: no line of status
                // runs out of its panel.
                let mut strays = 0;
                for y in 0..height {
                    for x in 0..width {
                        let (x, y) = (x as f32, y as f32);
                        let edge = x < band
                            || y < band
                            || x >= view.width - band
                            || y >= view.height - band;
                        if edge && !close(pixel(&pixels, x, y), BACKGROUND) {
                            strays += 1;
                        }
                    }
                }
                if strays > 0 {
                    failures.push(format!("{case}: {strays} pixels drawn at the edges"));
                }
                // The status is written, or the menu's title.
                let menu = state.menu();
                let written = if menu.is_open() {
                    let lines = menu.card(layout).lines;
                    pixels_in(&pixels, lines, view.height)
                        .filter(|at| at[0] > 150)
                        .count()
                } else {
                    pixels_in(&pixels, layout.status(), view.height)
                        .filter(|&at| !close(at, BACKGROUND))
                        .count()
                };
                if written < 100 {
                    failures.push(format!("{case}: {written} pixels of status or title"));
                }
                // The cursor's ring shows around the menu's row it is on.
                if menu.is_open() {
                    let rows = menu.rows();
                    let index = rows.iter().position(|&row| row == menu.focus()).unwrap();
                    let area = menu.card(layout).rows[index];
                    let y = view.height - (area.min.y - ring / 2.0);
                    let shown = pixel(&pixels, (area.min.x + area.max.x) / 2.0, y);
                    if !close(shown, CURSOR) {
                        failures.push(format!("{case}: the menu's ring shows {shown:?}"));
                    }
                    if menu.focus() == Row::Level && rows.len() != 6 {
                        failures.push(format!("{case}: the setup shows {rows:?}"));
                    }
                }
                // The cursor's ring shows on its square, or around its
                // action, while no choice or menu is open.
                if state.controls().modal().is_none() && !menu.is_open() {
                    let ringed = match state.controls().focus() {
                        Focus::Board => board.square_rect(state.controls().cursor()),
                        Focus::Action(kind) => {
                            let area = layout.action(kind);
                            RenderRect {
                                min: RenderPoint::new(area.min.x - ring, area.min.y - ring),
                                max: RenderPoint::new(area.max.x + ring, area.max.y + ring),
                            }
                        }
                    };
                    let x = (ringed.min.x + ringed.max.x) / 2.0;
                    let y = view.height - (ringed.min.y + ring / 2.0);
                    let shown = pixel(&pixels, x, y);
                    if !close(shown, CURSOR) {
                        failures.push(format!("{case}: the ring shows {shown:?}"));
                    }
                }
                // A timed game's clocks show on their grounds with their
                // times, and the pointer at the clock that runs.
                if state.clocks().is_some() && !menu.is_open() {
                    let grounds = [(Color::White, WHITE_CLOCK), (Color::Black, BLACK_CLOCK)];
                    for (color, ground) in grounds {
                        let area = layout.clock(color);
                        let x = area.min.x + 0.2 * layout.text_size();
                        let shown = pixel(&pixels, x, view.height - centre(area).y);
                        if !close(shown, ground) {
                            failures.push(format!("{case}: {color:?}'s clock shows {shown:?}"));
                        }
                        let written = pixels_in(&pixels, area, view.height)
                            .filter(|&at| !close(at, ground))
                            .count();
                        if written < 30 {
                            failures.push(format!("{case}: {written} pixels of {color:?}'s time"));
                        }
                    }
                    if let Some(color) = state.running() {
                        let pointer = layout.pointer(color);
                        let x = pointer.min.x + 0.3 * pointer.width();
                        let shown = pixel(&pixels, x, view.height - centre(pointer).y);
                        if !close(shown, TEXT) {
                            failures.push(format!("{case}: the pointer shows {shown:?}"));
                        }
                    }
                }
                if let Some(directory) = &output {
                    let file = format!("chess-{name}-{width}x{height}-{adapter}.png");
                    write_png(&directory.join(&file), &pixels);
                    index.push_str(&format!("<p>{case}<br><img src=\"{file}\"></p>\n"));
                }
            }
            // The GPU scene prepares the same frame.
            let scene = plan::build(
                std::slice::from_ref(&frame),
                viewport,
                FrameLayout::EqualHorizontal,
                1.0,
            )
            .unwrap();
            let mut mesh = MeshBuilder::default();
            mesh.rebuild(&scene).unwrap();
            assert!(!mesh.buffers.indices.is_empty(), "{name}");
        }
    }
    if let Some(directory) = &output {
        std::fs::write(directory.join("index.html"), index).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
