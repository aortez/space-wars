use std::cmp::Ordering;
use std::time::Duration;

use engine_chess::{
    Action as GameAction, ActionError, Color, DrawClaim, DrawReason, Ending, Game, Move, Outcome,
    Position, Square,
};
use engine_common::{Action, PointerAction, PointerPhase, RenderPoint, RenderRect, Scenario};

use crate::controls::{ClaimOffer, Focus, Modal, NOTICE_TIME, Notice};
use crate::keys::{REPEAT_DELAY, REPEAT_INTERVAL};
use crate::layout::{ActionKind, Arrangement, DialogButton, centre, promotion_squares};
use crate::menu::{Page, Row};
use crate::*;

mod clocks;
mod stations;

/// One tick of the scenario's sixty a second.
pub(crate) const TICK: Duration = Duration::from_micros(16_667);

pub(crate) const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The knights go out and back twice, so the start stands for the third
/// time with White to move.
pub(crate) const DANCE: &str = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8";

/// The HyperPixel, the Picade and the HyperPixel upright.
pub(crate) const VIEWS: [View; 3] = [
    View::new(800.0, 480.0),
    View::new(1024.0, 768.0),
    View::new(480.0, 800.0),
];

/// The seed of the tables' games, which differs from their number, 1.
pub(crate) const SEED: u64 = 0x5eed;

pub(crate) const COMPUTER_PLAYS_BLACK: Players = Players {
    white: Player::Human,
    black: Player::Computer(Level::Normal),
};

pub(crate) fn square(name: &str) -> Square {
    Square::from_name(name).unwrap()
}

pub(crate) fn mv(text: &str) -> Move {
    Move::parse(text).unwrap()
}

/// The game reached from `fen` by `moves`, in coordinate notation.
pub(crate) fn game(fen: &str, moves: &str) -> Game {
    let mut game = Game::new(1, Position::from_fen(fen).unwrap());
    for text in moves.split_whitespace() {
        let player = game.position().side_to_move();
        game.apply(game.revision(), player, GameAction::Move(mv(text)))
            .unwrap();
    }
    game
}

/// That game on a screen of `view`, played by `players`, with nothing held.
pub(crate) fn table(fen: &str, moves: &str, players: Players, view: View) -> ChessState {
    let config = ChessConfig {
        players,
        start: Position::initial(),
        view,
        menu: false,
        kept: Found::Empty,
        ..ChessConfig::default()
    };
    let mut state = ChessState::new(config, 1);
    state.start(game(fen, moves), players, SEED);
    hold(&mut state, &[]);
    state
}

pub(crate) fn hot_seat(fen: &str, moves: &str) -> ChessState {
    table(fen, moves, Players::HOT_SEAT, View::default())
}

/// That game on a screen of `view`, played by `players` and timed with
/// `clocks`, as it stands before its first tick.
pub(crate) fn timed(
    fen: &str,
    moves: &str,
    players: Players,
    view: View,
    clocks: Clocks,
) -> ChessState {
    let config = ChessConfig {
        players,
        view,
        ..ChessConfig::default()
    };
    let mut state = ChessState::new(config, 1);
    state.start_timed(game(fen, moves), players, SEED, clocks);
    state
}

/// Chess as the client opens it, on its menu, with a game of `players`
/// waiting under it.
pub(crate) fn opened(players: Players, view: View) -> ChessState {
    let config = ChessConfig {
        players,
        view,
        menu: true,
        ..ChessConfig::default()
    };
    let mut state = ChessScenario::init(config, SEED);
    hold(&mut state, &[]);
    state
}

/// Chess opened on its menu, as `opened` opens it, with `kept` found saved.
pub(crate) fn found(kept: Found) -> ChessState {
    let config = ChessConfig {
        menu: true,
        kept,
        ..ChessConfig::default()
    };
    let mut state = ChessScenario::init(config, SEED);
    hold(&mut state, &[]);
    state
}

/// Takes one tick, and waits for the computer's search to take the quotas
/// set going, so that the computer moves at the same tick on any machine.
pub(crate) fn step(state: &mut ChessState, actions: &[Action]) {
    ChessScenario::step(state, actions, TICK);
    state.settle();
}

/// Ticks for `ticks` sixtieths of a second with nothing held.
pub(crate) fn wait(state: &mut ChessState, ticks: usize) {
    keep(state, &[], ticks);
}

/// The ticks it takes for `duration` to pass.
pub(crate) fn ticks(duration: Duration) -> usize {
    (duration.as_secs_f64() / TICK.as_secs_f64()).ceil() as usize
}

/// Ticks until the game accepts an action, and returns how many ticks that
/// took.
pub(crate) fn ticks_to_act(state: &mut ChessState) -> usize {
    let revision = state.game().revision();
    for taken in 1..=10 * ticks(MOVE_INTERVAL) {
        hold(state, &[]);
        if state.game().revision() != revision {
            return taken;
        }
    }
    panic!("no action came in ten intervals");
}

/// Holds `buttons` for one tick.
pub(crate) fn hold(state: &mut ChessState, buttons: &[Button]) {
    keep(state, buttons, 1);
}

/// Holds `buttons` for `ticks` ticks, telling the scenario each tick, as
/// the client does.
pub(crate) fn keep(state: &mut ChessState, buttons: &[Button], ticks: usize) {
    for _ in 0..ticks {
        step(state, &[ChessAction::Hold(Buttons::of(buttons)).encode()]);
    }
}

/// Presses `button` for a few ticks, as a finger does, and lets it go.
pub(crate) fn press(state: &mut ChessState, button: Button) {
    keep(state, &[button], 3);
    hold(state, &[]);
}

pub(crate) fn tap(state: &mut ChessState, point: RenderPoint) {
    let pointer = |phase| {
        Action::Pointer(PointerAction {
            position: point,
            phase,
        })
    };
    step(state, &[pointer(PointerPhase::Press)]);
    step(state, &[pointer(PointerPhase::Release)]);
}

/// The menu's page shown, while it is open.
pub(crate) fn page(state: &ChessState) -> Option<Page> {
    state.menu().page()
}

/// Where the page shown puts `row`.
pub(crate) fn row_area(state: &ChessState, row: Row) -> RenderRect {
    let rows = state.menu().rows();
    let index = rows.iter().position(|&shown| shown == row);
    let index = index.unwrap_or_else(|| panic!("{row:?} is not among {rows:?}"));
    state.menu().card(state.layout()).rows[index]
}

/// Taps the middle of `row`.
pub(crate) fn tap_row(state: &mut ChessState, row: Row) {
    let area = row_area(state, row);
    tap(state, centre(area));
}

/// Taps `row` near its left end.
pub(crate) fn tap_row_left(state: &mut ChessState, row: Row) {
    let area = row_area(state, row);
    tap(
        state,
        RenderPoint::new(area.min.x + area.width() / 6.0, centre(area).y),
    );
}

/// Moves the cursor up or down the page to `row`, a press at a time.
pub(crate) fn reach_row(state: &mut ChessState, row: Row) {
    let rows = state.menu().rows();
    let index = |row| rows.iter().position(|&shown| shown == row).unwrap();
    for _ in 0..rows.len() {
        match index(state.menu().focus()).cmp(&index(row)) {
            Ordering::Less => press(state, Button::Down),
            Ordering::Greater => press(state, Button::Up),
            Ordering::Equal => return,
        }
    }
    panic!("the cursor never reached {row:?}");
}

pub(crate) fn tap_square(state: &mut ChessState, square: Square) {
    let board = state.layout().board().unwrap();
    tap(state, centre(board.square_rect(square)));
}

pub(crate) fn tap_action(state: &mut ChessState, kind: ActionKind) {
    let area = state.layout().action(kind);
    tap(state, centre(area));
}

pub(crate) fn tap_dialog(state: &mut ChessState, button: DialogButton) {
    let area = state.layout().dialog().button(button);
    tap(state, centre(area));
}

/// Walks the cursor across the board to `to`, a press at a time.
pub(crate) fn walk(state: &mut ChessState, to: Square) {
    assert_eq!(state.controls().focus(), Focus::Board);
    let from = state.controls().cursor();
    let files = i32::from(to.file()) - i32::from(from.file());
    let ranks = i32::from(to.rank()) - i32::from(from.rank());
    let across = if files > 0 {
        Button::Right
    } else {
        Button::Left
    };
    let up = if ranks > 0 { Button::Up } else { Button::Down };
    for _ in 0..files.abs() {
        press(state, across);
    }
    for _ in 0..ranks.abs() {
        press(state, up);
    }
    assert_eq!(state.controls().cursor(), to);
}

/// The presses that leave the board for the panel and run along it.
fn panel_buttons(state: &ChessState) -> (Button, Button) {
    match state.layout().arrangement() {
        Arrangement::Beside => (Button::Right, Button::Down),
        Arrangement::Below => (Button::Down, Button::Right),
    }
}

/// Walks the cursor off the board's nearest edge to the panel and along it
/// to `kind`.
fn reach(state: &mut ChessState, kind: ActionKind) {
    let (off, along) = panel_buttons(state);
    let cursor = state.controls().cursor();
    let edge = match state.layout().arrangement() {
        Arrangement::Beside => Square::new(7, cursor.rank()),
        Arrangement::Below => Square::new(cursor.file(), 0),
    };
    walk(state, edge.unwrap());
    press(state, off);
    while state.controls().focus() != Focus::Action(kind) {
        let before = state.controls().focus();
        press(state, along);
        assert_ne!(state.controls().focus(), before, "{kind:?} is not offered");
    }
}

fn promotion_index(mv: Move) -> usize {
    PROMOTIONS
        .iter()
        .position(|&kind| Some(kind) == mv.promotion)
        .unwrap()
}

fn play_by_buttons(state: &mut ChessState, mv: Move) {
    walk(state, mv.from);
    press(state, Button::Confirm);
    walk(state, mv.to);
    press(state, Button::Confirm);
    if mv.promotion.is_some() {
        // The pieces run from the promotion square toward the middle.
        let along = if mv.to.rank() == 7 {
            Button::Down
        } else {
            Button::Up
        };
        for _ in 0..promotion_index(mv) {
            press(state, along);
        }
        press(state, Button::Confirm);
    }
}

fn play_by_taps(state: &mut ChessState, mv: Move) {
    tap_square(state, mv.from);
    tap_square(state, mv.to);
    if mv.promotion.is_some() {
        tap_square(state, promotion_squares(mv.to)[promotion_index(mv)]);
    }
}

#[test]
fn every_kind_of_move_is_played_alike_by_buttons_and_by_taps() {
    let mut cases: Vec<(&str, &str, String)> = [
        (START, "", "e2e4"),
        (START, "", "g1f3"),
        (START, "e2e4 d7d5", "e4d5"),
        (START, "e2e4 e7e5 g1f3 b8c6 f1c4 f8c5", "e1g1"),
        (START, "d2d4 d7d5 b1c3 b8c6 c1f4 c8f5 d1d2 d8d7", "e1c1"),
        (START, "e2e4 e7e5 g1f3 g8f6 f1c4 f8c5 b1c3", "e8g8"),
        (
            START,
            "d2d4 d7d5 b1c3 b8c6 c1f4 c8f5 d1d2 d8d7 e2e3",
            "e8c8",
        ),
        (START, "e2e4 g8f6 e4e5 d7d5", "e5d6"),
        (START, "g1f3 d7d5 e2e3 d5d4 c2c4", "d4c3"),
    ]
    .map(|(fen, moves, played)| (fen, moves, played.to_string()))
    .into();
    // Each promotion of each colour, onto an empty square and by a capture.
    let white = "r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1";
    let black = "4k3/8/8/8/8/8/1p6/R3K3 b - - 0 1";
    for (fen, path) in [
        (white, "b7b8"),
        (white, "b7a8"),
        (black, "b2b1"),
        (black, "b2a1"),
    ] {
        for letter in ["q", "r", "b", "n"] {
            cases.push((fen, "", format!("{path}{letter}")));
        }
    }
    for view in VIEWS {
        for (fen, moves, played) in &cases {
            let (fen, moves, played) = (*fen, *moves, played.as_str());
            let mv = mv(played);
            let mut expected = game(fen, moves);
            let player = expected.position().side_to_move();
            expected
                .apply(expected.revision(), player, GameAction::Move(mv))
                .unwrap();
            let by_buttons = &mut table(fen, moves, Players::HOT_SEAT, view);
            play_by_buttons(by_buttons, mv);
            let by_taps = &mut table(fen, moves, Players::HOT_SEAT, view);
            play_by_taps(by_taps, mv);
            for (state, how) in [(by_buttons, "buttons"), (by_taps, "taps")] {
                assert_eq!(state.game(), &expected, "{played} by {how} in {view:?}");
                assert_eq!(state.controls().selection(), None);
                assert_eq!(state.controls().modal(), None);
            }
        }
    }
}

#[test]
fn two_people_take_turns_with_the_one_cursor() {
    let state = &mut hot_seat(START, "");
    play_by_buttons(state, mv("e2e4"));
    play_by_taps(state, mv("e7e5"));
    play_by_taps(state, mv("g1f3"));
    play_by_buttons(state, mv("b8c6"));
    assert_eq!(state.game(), &game(START, "e2e4 e7e5 g1f3 b8c6"));
}

#[test]
fn a_piece_is_put_down_by_back_or_by_its_own_square() {
    let state = &mut hot_seat(START, "");
    assert!(!state.can_go_back());
    press(state, Button::Confirm);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    assert!(state.can_go_back());
    press(state, Button::Back);
    assert_eq!(state.controls().selection(), None);
    assert!(!state.can_go_back());
    press(state, Button::Confirm);
    press(state, Button::Confirm);
    assert_eq!(state.controls().selection(), None);
    tap_square(state, square("e2"));
    assert_eq!(state.controls().selection(), Some(square("e2")));
    tap_square(state, square("e2"));
    assert_eq!(state.controls().selection(), None);
    assert_eq!(state.game(), &game(START, ""));
}

#[test]
fn another_piece_of_the_player_to_move_takes_the_place_of_the_one_picked_up() {
    let state = &mut hot_seat(START, "");
    press(state, Button::Confirm);
    walk(state, square("g1"));
    press(state, Button::Confirm);
    assert_eq!(state.controls().selection(), Some(square("g1")));
    let shown = state.presentation().selection.unwrap();
    assert_eq!(shown.square, square("g1"));
    assert!(shown.destinations.contains(square("f3")) && shown.destinations.contains(square("h3")));
    assert_eq!(shown.destinations.len(), 2);
    tap_square(state, square("b1"));
    assert_eq!(state.controls().selection(), Some(square("b1")));
}

#[test]
fn squares_that_cannot_be_used_say_why_and_change_nothing() {
    let state = &mut hot_seat(START, "");
    let refused = |state: &mut ChessState, at: &str, notice| {
        walk(state, square(at));
        press(state, Button::Confirm);
        assert_eq!(state.controls().notice(), Some(notice), "{at}");
    };
    refused(state, "e4", Notice::NotYourPiece);
    refused(state, "e7", Notice::NotYourPiece);
    refused(state, "a1", Notice::NoMoves);
    assert_eq!(state.controls().selection(), None);
    walk(state, square("e2"));
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), None);
    refused(state, "e5", Notice::IllegalMove);
    refused(state, "d7", Notice::IllegalMove);
    refused(state, "a1", Notice::NoMoves);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    tap_square(state, square("h5"));
    assert_eq!(state.controls().notice(), Some(Notice::IllegalMove));
    assert_eq!(state.game(), &game(START, ""));
    // A notice goes after a while.
    wait(state, ticks(NOTICE_TIME));
    assert_eq!(state.controls().notice(), None);
    // And sooner when something works.
    tap_square(state, square("h5"));
    tap_square(state, square("e4"));
    assert_eq!(state.controls().notice(), None);
}

#[test]
fn a_promotion_waits_for_its_piece() {
    let fen = "r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1";
    let state = &mut hot_seat(fen, "");
    walk(state, square("b7"));
    press(state, Button::Confirm);
    walk(state, square("b8"));
    press(state, Button::Confirm);
    let choice = |state: &ChessState| match state.controls().modal() {
        Some(Modal::Promotion { from, to, choice }) => {
            assert_eq!((from, to), (square("b7"), square("b8")));
            Some(choice)
        }
        other => {
            assert_eq!(other, None);
            None
        }
    };
    assert_eq!(choice(state), Some(0));
    assert!(state.game().moves().is_empty());
    // The choice runs down the file, and stops at its ends.
    press(state, Button::Up);
    assert_eq!(choice(state), Some(0));
    for _ in 0..5 {
        press(state, Button::Down);
    }
    assert_eq!(choice(state), Some(3));
    press(state, Button::Left);
    assert_eq!(choice(state), Some(3));
    // Back closes the choice and keeps the pawn.
    assert!(state.can_go_back());
    press(state, Button::Back);
    assert_eq!(choice(state), None);
    assert_eq!(state.controls().selection(), Some(square("b7")));
    assert_eq!(state.controls().cursor(), square("b8"));
    // A tap away from the pieces does the same.
    press(state, Button::Confirm);
    assert_eq!(choice(state), Some(0));
    tap_square(state, square("e4"));
    assert_eq!(choice(state), None);
    assert_eq!(state.controls().selection(), Some(square("b7")));
    assert!(state.game().moves().is_empty());
}

#[test]
fn turns_of_the_computer_and_finished_games_refuse_piece_moves() {
    // All of this comes well within the second before the computer moves.
    let state = &mut table(START, "e2e4", COMPUTER_PLAYS_BLACK, View::default());
    walk(state, square("e4"));
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), Some(Notice::ComputerToMove));
    for name in ["e7", "e4", "g8"] {
        tap_square(state, square(name));
        assert_eq!(state.controls().notice(), Some(Notice::ComputerToMove));
        assert_eq!(state.controls().selection(), None);
    }
    assert_eq!(state.game(), &game(START, "e2e4"));
    // No draw can be claimed for the computer, but the person may resign.
    assert_eq!(state.controls().offers().claim, None);
    assert_eq!(state.controls().offers().resign, Some(Color::White));

    let revision = state.game().revision();
    state
        .play(revision, Color::Black, GameAction::Move(mv("e7e5")))
        .unwrap();
    assert_eq!(
        state.play(revision, Color::Black, GameAction::Move(mv("d7d5"))),
        Err(ActionError::Stale)
    );
    play_by_taps(state, mv("g1f3"));
    assert_eq!(state.game(), &game(START, "e2e4 e7e5 g1f3"));

    let watched = &mut table(
        START,
        "",
        Players {
            white: Player::Computer(Level::Easy),
            black: Player::Computer(Level::Hard),
        },
        View::default(),
    );
    press(watched, Button::Confirm);
    assert_eq!(watched.controls().notice(), Some(Notice::ComputerToMove));
    assert_eq!(watched.controls().offers(), controls::Offers::default());

    let over = &mut hot_seat(START, "f2f3 e7e5 g2g4 d8h4");
    assert_eq!(
        over.game().outcome(),
        Some(Outcome::Checkmate {
            winner: Color::Black
        })
    );
    press(over, Button::Confirm);
    assert_eq!(over.controls().notice(), Some(Notice::GameOver));
    tap_square(over, square("h4"));
    assert_eq!(over.controls().notice(), Some(Notice::GameOver));
    assert_eq!(over.controls().selection(), None);
    assert_eq!(over.controls().offers(), controls::Offers::default());
}

#[test]
fn what_was_chosen_in_a_position_goes_when_the_game_moves_on() {
    // The computer resigns, as a host might let it, while the person holds
    // a piece.
    let state = &mut table(START, "", COMPUTER_PLAYS_BLACK, View::default());
    press(state, Button::Confirm);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    let revision = state.game().revision();
    state
        .play(revision, Color::Black, GameAction::Resign)
        .unwrap();
    assert_eq!(state.controls().selection(), None);
    walk(state, square("e4"));
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), Some(Notice::GameOver));
    assert!(state.game().moves().is_empty());

    // A new game drops everything, and a button held as it starts must be
    // let go before it acts.
    let state = &mut hot_seat(START, "");
    press(state, Button::Confirm);
    walk(state, square("e5"));
    hold(state, &[Button::Confirm]);
    assert_eq!(state.controls().notice(), Some(Notice::IllegalMove));
    let replacement = Game::new(2, Position::initial());
    state.start(replacement.clone(), Players::HOT_SEAT, SEED);
    assert_eq!(state.controls().selection(), None);
    assert_eq!(state.controls().notice(), None);
    assert_eq!(state.controls().cursor(), square("e2"));
    assert_eq!(state.controls().focus(), Focus::Board);
    keep(state, &[Button::Confirm], 30);
    assert_eq!(state.controls().selection(), None);
    hold(state, &[]);
    press(state, Button::Confirm);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    assert_eq!(state.game(), &replacement);
}

#[test]
fn a_draw_is_claimed_as_the_position_stands_by_buttons_or_a_tap() {
    for view in VIEWS {
        let by_buttons = &mut table(START, DANCE, Players::HOT_SEAT, view);
        assert_eq!(
            by_buttons.controls().offers().claim,
            Some(ClaimOffer::Now(DrawClaim::Threefold))
        );
        reach(by_buttons, ActionKind::ClaimDraw);
        press(by_buttons, Button::Confirm);
        let by_tap = &mut table(START, DANCE, Players::HOT_SEAT, view);
        tap_action(by_tap, ActionKind::ClaimDraw);
        for state in [by_buttons, by_tap] {
            assert_eq!(
                state.game().outcome(),
                Some(Outcome::Draw(DrawReason::ThreefoldClaim))
            );
            assert_eq!(state.game().moves().len(), 8);
            // The claim is gone, and the cursor goes on to the menu.
            assert_eq!(state.controls().focus(), Focus::Action(ActionKind::Menu));
        }
    }
    let fifty = &mut hot_seat("4k3/8/8/8/8/8/8/R3K3 w - - 100 80", "");
    assert_eq!(
        fifty.controls().offers().claim,
        Some(ClaimOffer::Now(DrawClaim::FiftyMoves))
    );
    tap_action(fifty, ActionKind::ClaimDraw);
    assert_eq!(
        fifty.game().outcome(),
        Some(Outcome::Draw(DrawReason::FiftyMoveClaim))
    );
}

#[test]
fn a_draw_claimed_with_a_move_names_the_move_and_plays_nothing() {
    // Black's knight going home would repeat the start a third time.
    let moves = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1";
    let claimed = |state: &ChessState| {
        assert_eq!(
            state.game().outcome(),
            Some(Outcome::Draw(DrawReason::ThreefoldClaim))
        );
        assert_eq!(state.game().moves().len(), 7);
        assert_eq!(
            state.game().snapshot().ending,
            Some(Ending::DrawClaimed {
                claim: DrawClaim::Threefold,
                intended: Some(mv("f6g8")),
            })
        );
    };

    let state = &mut hot_seat(START, moves);
    assert_eq!(state.controls().offers().claim, Some(ClaimOffer::WithMove));
    reach(state, ActionKind::ClaimDraw);
    press(state, Button::Confirm);
    assert!(state.controls().claiming());
    assert_eq!(state.controls().focus(), Focus::Board);
    walk(state, square("f6"));
    press(state, Button::Confirm);
    // Only the move that the claim can name is offered.
    let shown = state.presentation().selection.unwrap();
    assert_eq!(shown.destinations.len(), 1);
    assert!(shown.destinations.contains(square("g8")));
    walk(state, square("h5"));
    press(state, Button::Confirm);
    assert_eq!(state.controls().notice(), Some(Notice::IllegalMove));
    walk(state, square("g8"));
    press(state, Button::Confirm);
    claimed(state);

    let by_taps = &mut hot_seat(START, moves);
    tap_action(by_taps, ActionKind::ClaimDraw);
    tap_square(by_taps, square("f6"));
    tap_square(by_taps, square("g8"));
    claimed(by_taps);

    // Back gives up the claim, and the move is then only a move.
    let state = &mut hot_seat(START, moves);
    tap_action(state, ActionKind::ClaimDraw);
    tap_square(state, square("f6"));
    assert!(state.can_go_back());
    press(state, Button::Back);
    assert!(!state.controls().claiming());
    assert_eq!(state.controls().selection(), None);
    play_by_taps(state, mv("f6g8"));
    assert_eq!(state.game().outcome(), None);
    assert_eq!(state.game().moves().len(), 8);
    // So does a second press of the action.
    let state = &mut hot_seat(START, moves);
    tap_action(state, ActionKind::ClaimDraw);
    tap_action(state, ActionKind::ClaimDraw);
    assert!(!state.controls().claiming());

    // A rook's quiet move would complete fifty moves without a capture or
    // a pawn's move.
    let fifty = &mut hot_seat("4k3/8/8/8/8/8/8/R3K3 w - - 99 80", "");
    assert_eq!(fifty.controls().offers().claim, Some(ClaimOffer::WithMove));
    tap_action(fifty, ActionKind::ClaimDraw);
    play_by_taps(fifty, mv("a1a7"));
    assert_eq!(
        fifty.game().outcome(),
        Some(Outcome::Draw(DrawReason::FiftyMoveClaim))
    );
    assert!(fifty.game().moves().is_empty());
}

#[test]
fn resigning_asks_first() {
    let dialog = |state: &ChessState| match state.controls().modal() {
        Some(Modal::Resign { player, choice }) => Some((player, choice)),
        _ => None,
    };
    let resigned = |state: &ChessState, winner| {
        assert_eq!(
            state.game().outcome(),
            Some(Outcome::Resignation { winner })
        );
        assert_eq!(dialog(state), None);
    };

    let state = &mut hot_seat(START, "");
    reach(state, ActionKind::Resign);
    press(state, Button::Confirm);
    assert_eq!(dialog(state), Some((Color::White, DialogButton::Cancel)));
    assert!(state.can_go_back());
    press(state, Button::Confirm);
    assert_eq!(dialog(state), None);
    press(state, Button::Confirm);
    press(state, Button::Back);
    assert_eq!(dialog(state), None);
    assert_eq!(state.game().outcome(), None);
    press(state, Button::Confirm);
    press(state, Button::Left);
    assert_eq!(dialog(state), Some((Color::White, DialogButton::Resign)));
    press(state, Button::Right);
    assert_eq!(dialog(state), Some((Color::White, DialogButton::Cancel)));
    press(state, Button::Left);
    press(state, Button::Confirm);
    resigned(state, Color::Black);

    // By taps, on Black's turn. A tap away from the dialog closes it and
    // touches nothing under it.
    let state = &mut hot_seat(START, "e2e4");
    tap_action(state, ActionKind::Resign);
    assert_eq!(dialog(state), Some((Color::Black, DialogButton::Cancel)));
    tap_square(state, square("a7"));
    assert_eq!(dialog(state), None);
    assert_eq!(state.controls().selection(), None);
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Cancel);
    assert_eq!(dialog(state), None);
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Resign);
    resigned(state, Color::White);

    // A person playing the computer may resign on the computer's turn.
    let state = &mut table(START, "e2e4", COMPUTER_PLAYS_BLACK, View::default());
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Resign);
    resigned(state, Color::Black);
}

#[test]
fn the_cursor_crosses_to_the_panel_and_back() {
    let focus = |state: &mut ChessState, button| {
        press(state, button);
        state.controls().focus()
    };
    let claim = Focus::Action(ActionKind::ClaimDraw);
    let resign = Focus::Action(ActionKind::Resign);
    let menu = Focus::Action(ActionKind::Menu);
    let state = &mut hot_seat(START, "");
    walk(state, square("h4"));
    assert_eq!(focus(state, Button::Right), resign);
    for button in [Button::Right, Button::Up] {
        assert_eq!(focus(state, button), resign);
    }
    assert_eq!(focus(state, Button::Down), menu);
    assert_eq!(focus(state, Button::Down), menu);
    assert_eq!(focus(state, Button::Up), resign);
    assert_eq!(focus(state, Button::Left), Focus::Board);
    assert_eq!(state.controls().cursor(), square("h4"));

    let state = &mut hot_seat(START, DANCE);
    walk(state, square("h4"));
    assert_eq!(focus(state, Button::Right), claim);
    assert_eq!(focus(state, Button::Down), resign);
    assert_eq!(focus(state, Button::Down), menu);
    assert_eq!(focus(state, Button::Down), menu);
    assert_eq!(focus(state, Button::Up), resign);
    assert_eq!(focus(state, Button::Up), claim);
    assert_eq!(focus(state, Button::Up), claim);
    assert_eq!(focus(state, Button::Left), Focus::Board);
    assert_eq!(state.controls().cursor(), square("h4"));

    let state = &mut table(START, DANCE, Players::HOT_SEAT, View::new(480.0, 800.0));
    walk(state, square("d1"));
    assert_eq!(focus(state, Button::Down), claim);
    assert_eq!(focus(state, Button::Right), resign);
    assert_eq!(focus(state, Button::Right), menu);
    assert_eq!(focus(state, Button::Right), menu);
    assert_eq!(focus(state, Button::Left), resign);
    assert_eq!(focus(state, Button::Left), claim);
    assert_eq!(focus(state, Button::Up), Focus::Board);
    assert_eq!(state.controls().cursor(), square("d1"));

    // Once the game is over, the panel offers only the menu.
    let over = &mut hot_seat(START, "f2f3 e7e5 g2g4 d8h4");
    walk(over, square("h4"));
    assert_eq!(focus(over, Button::Right), menu);
    assert_eq!(focus(over, Button::Left), Focus::Board);
    assert_eq!(over.controls().cursor(), square("h4"));

    // An action that goes leaves the cursor on the next one offered, as
    // when a move made elsewhere takes the claim away.
    let state = &mut hot_seat(START, DANCE);
    reach(state, ActionKind::ClaimDraw);
    let revision = state.game().revision();
    state
        .play(revision, Color::White, GameAction::Move(mv("b1c3")))
        .unwrap();
    assert_eq!(state.controls().offers().claim, None);
    assert_eq!(state.controls().focus(), resign);
    // And on the menu once the game is over.
    press(state, Button::Confirm);
    press(state, Button::Left);
    press(state, Button::Confirm);
    assert!(state.game().outcome().is_some());
    assert_eq!(state.controls().focus(), menu);
}

#[test]
fn a_held_direction_steps_again_after_a_delay_and_then_steadily() {
    let state = &mut hot_seat(START, "");
    let right = [Button::Right];
    // The press itself is the first tick.
    hold(state, &right);
    assert_eq!(state.controls().cursor(), square("f2"));
    keep(state, &right, ticks(REPEAT_DELAY) - 2);
    assert_eq!(state.controls().cursor(), square("f2"));
    hold(state, &right);
    assert_eq!(state.controls().cursor(), square("g2"));
    let second = ticks(REPEAT_DELAY + REPEAT_INTERVAL);
    keep(state, &right, second - ticks(REPEAT_DELAY) - 1);
    assert_eq!(state.controls().cursor(), square("g2"));
    hold(state, &right);
    assert_eq!(state.controls().cursor(), square("h2"));
    // Off the board's edge into the panel, and no further.
    keep(state, &right, ticks(REPEAT_INTERVAL));
    assert_eq!(state.controls().focus(), Focus::Action(ActionKind::Resign));
    keep(state, &right, ticks(REPEAT_INTERVAL) * 3);
    assert_eq!(state.controls().focus(), Focus::Action(ActionKind::Resign));
    // Letting go stops it.
    let state = &mut hot_seat(START, "");
    keep(state, &[Button::Up], ticks(REPEAT_DELAY) - 2);
    wait(state, ticks(REPEAT_DELAY) * 2);
    assert_eq!(state.controls().cursor(), square("e3"));
    // A late tick takes one step, not all those it missed.
    hold(state, &[Button::Up]);
    assert_eq!(state.controls().cursor(), square("e4"));
    let up = ChessAction::Hold(Buttons::of(&[Button::Up])).encode();
    ChessScenario::step(state, std::slice::from_ref(&up), Duration::from_secs(2));
    assert_eq!(state.controls().cursor(), square("e5"));
    keep(state, &[Button::Up], ticks(REPEAT_INTERVAL) - 1);
    assert_eq!(state.controls().cursor(), square("e5"));
}

#[test]
fn a_button_held_for_many_ticks_acts_once() {
    let state = &mut hot_seat(START, "");
    keep(state, &[Button::Confirm], ticks(REPEAT_DELAY) * 3);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    hold(state, &[]);
    keep(state, &[Button::Back], ticks(REPEAT_DELAY) * 3);
    assert_eq!(state.controls().selection(), None);
    // Pressing another button meanwhile does not press the first again.
    keep(state, &[Button::Back, Button::Confirm], 3);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    keep(state, &[Button::Confirm], 3);
    assert_eq!(state.controls().selection(), Some(square("e2")));
}

#[test]
fn buttons_held_through_a_choice_or_an_interruption_wait_to_be_let_go() {
    // A direction held as the promotion's choice opens does not run on
    // through the pieces.
    let fen = "r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1";
    let state = &mut hot_seat(fen, "");
    tap_square(state, square("b7"));
    hold(state, &[Button::Down]);
    tap_square(state, square("b8"));
    keep(state, &[Button::Down], 60);
    assert!(matches!(
        state.controls().modal(),
        Some(Modal::Promotion { choice: 0, .. })
    ));
    hold(state, &[]);
    press(state, Button::Down);
    assert!(matches!(
        state.controls().modal(),
        Some(Modal::Promotion { choice: 1, .. })
    ));
    // Confirm held as the choice opens does not choose.
    let state = &mut hot_seat(fen, "");
    tap_square(state, square("b7"));
    walk(state, square("b8"));
    keep(state, &[Button::Confirm], 60);
    assert!(state.controls().modal().is_some());
    assert!(state.game().moves().is_empty());
    hold(state, &[]);
    press(state, Button::Confirm);
    assert_eq!(state.game().moves(), &[mv("b7b8q")]);
    // A direction held through the pieces does not run on across the board
    // once the choice closes.
    let state = &mut hot_seat(fen, "");
    tap_square(state, square("b7"));
    tap_square(state, square("b8"));
    hold(state, &[Button::Down]);
    assert!(matches!(
        state.controls().modal(),
        Some(Modal::Promotion { choice: 1, .. })
    ));
    keep(state, &[Button::Down, Button::Back], 60);
    assert_eq!(state.controls().modal(), None);
    assert_eq!(state.controls().cursor(), square("b8"));

    // Nor into the resignation's dialog.
    let state = &mut hot_seat(START, "");
    hold(state, &[Button::Left]);
    tap_action(state, ActionKind::Resign);
    keep(state, &[Button::Left], 60);
    assert!(matches!(
        state.controls().modal(),
        Some(Modal::Resign {
            choice: DialogButton::Cancel,
            ..
        })
    ));

    // After an interruption, a button already down does nothing until it
    // is let go and pressed again.
    let state = &mut hot_seat(START, "");
    hold(state, &[Button::Right]);
    assert_eq!(state.controls().cursor(), square("f2"));
    step(state, &[ChessAction::Interrupt.encode()]);
    // Confirm went down during the interruption, unseen.
    keep(state, &[Button::Right, Button::Confirm], 60);
    assert_eq!(state.controls().cursor(), square("f2"));
    assert_eq!(state.controls().selection(), None);
    hold(state, &[]);
    hold(state, &[Button::Confirm]);
    assert_eq!(state.controls().selection(), Some(square("f2")));
}

#[test]
fn a_single_press_acts_whatever_is_held() {
    let state = &mut hot_seat(START, "");
    hold(state, &[Button::Confirm]);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    step(state, &[ChessAction::Press(Button::Back).encode()]);
    assert_eq!(state.controls().selection(), None);
    step(state, &[ChessAction::Press(Button::Confirm).encode()]);
    assert_eq!(state.controls().selection(), Some(square("e2")));
    step(state, &[ChessAction::Press(Button::Up).encode()]);
    step(state, &[ChessAction::Press(Button::Up).encode()]);
    step(state, &[ChessAction::Press(Button::Confirm).encode()]);
    assert_eq!(state.game().moves(), &[mv("e2e4")]);
}

#[test]
fn actions_survive_their_encoding_and_odd_payloads_are_refused() {
    let mut actions = vec![
        ChessAction::Hold(Buttons::NONE),
        ChessAction::Hold(Buttons::ALL),
        ChessAction::Hold(Buttons::of(&[Button::Up, Button::Confirm])),
        ChessAction::Interrupt,
    ];
    actions.extend(Button::ALL.map(ChessAction::Press));
    for action in actions {
        assert_eq!(ChessAction::decode(&action.encode()), Some(action));
    }
    for odd in [
        Action::scenario(ACTION_HOLD, vec![]),
        Action::scenario(ACTION_HOLD, vec![ACTION_VERSION + 1, 0]),
        Action::scenario(ACTION_HOLD, vec![ACTION_VERSION, 0x40]),
        Action::scenario(ACTION_HOLD, vec![ACTION_VERSION, 0, 0]),
        Action::scenario(ACTION_PRESS, vec![ACTION_VERSION, 6]),
        Action::scenario(ACTION_INTERRUPT, vec![ACTION_VERSION, 0]),
        Action::scenario(9, vec![ACTION_VERSION]),
        Action::Pointer(PointerAction {
            position: RenderPoint::ZERO,
            phase: PointerPhase::Press,
        }),
    ] {
        assert_eq!(ChessAction::decode(&odd), None, "{odd:?}");
    }
}

#[test]
fn only_a_press_of_the_pointer_acts() {
    let state = &mut hot_seat(START, "");
    let board = state.layout().board().unwrap();
    let e2 = centre(board.square_rect(square("e2")));
    for phase in [
        PointerPhase::Drag,
        PointerPhase::Release,
        PointerPhase::Cancel,
    ] {
        step(
            state,
            &[Action::Pointer(PointerAction {
                position: e2,
                phase,
            })],
        );
        assert_eq!(state.controls().selection(), None);
    }
    // Nor does a tap beside the board and the panel.
    tap(state, RenderPoint::new(1.0, 1.0));
    assert_eq!(state.controls().selection(), None);
    assert_eq!(state.controls().notice(), None);
}

#[test]
fn the_board_is_drawn_where_the_layout_puts_it() {
    for view in VIEWS {
        let state = &mut table(START, "", Players::HOT_SEAT, view);
        let bounds = state.layout().board().unwrap().bounds();
        let at_rest = ChessScenario::render_frame(state);
        assert_eq!(at_rest.camera.height, view.height);
        let inside = |point: RenderPoint| {
            (bounds.min.x..=bounds.max.x).contains(&point.x)
                && (bounds.min.y..=bounds.max.y).contains(&point.y)
        };
        // The board's own layer, under the cursor and the panel.
        let board_layer = at_rest.layers.iter().find(|layer| layer.z == 0).unwrap();
        assert!(!board_layer.primitives.is_empty());
        for primitive in &board_layer.primitives {
            match primitive {
                engine_common::RenderPrimitive::Polygon(polygon) => {
                    assert!(polygon.points.iter().all(|&point| inside(point)));
                }
                engine_common::RenderPrimitive::Circle(circle) => {
                    assert!(inside(circle.center));
                }
                other => panic!("the board drew {other:?}"),
            }
        }
        press(state, Button::Confirm);
        assert_ne!(ChessScenario::render_frame(state), at_rest);
    }
}
