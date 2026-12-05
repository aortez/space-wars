//! A timed game's clocks, through the scenario as the client drives it.

use std::time::Duration;

use engine_chess::{Action as GameAction, Color, DrawReason, Outcome};

use crate::layout::ActionKind;
use crate::menu::{Page, Row, TIMES};
use crate::tests::{
    START, TICK, hold, mv, opened, page, press, reach_row, square, tap_action, tap_row, tap_square,
    ticks, ticks_to_act, timed, wait,
};
use crate::{Button, ChessState, Clocks, Level, MOVE_INTERVAL, Player, Players, TimeControl, View};

const FIVE_PLUS_THREE: TimeControl = TimeControl {
    base: Duration::from_secs(300),
    increment: Duration::from_secs(3),
};

/// Five minutes and three seconds a move, with `white` and `black` left.
fn left(white: Duration, black: Duration) -> Clocks {
    Clocks {
        control: FIVE_PLUS_THREE,
        white,
        black,
    }
}

fn clocks(state: &ChessState) -> Clocks {
    state.clocks().expect("the game is timed")
}

/// Two people at the start of a game of five minutes and three seconds a
/// move.
fn five_plus_three() -> ChessState {
    let clocks = Clocks::new(FIVE_PLUS_THREE);
    timed(START, "", Players::HOT_SEAT, View::default(), clocks)
}

/// Plays `text`, such as `e2e4`, for the side to move, as the computer's
/// move is played: between ticks.
fn play(state: &mut ChessState, text: &str) {
    let revision = state.game().revision();
    let player = state.game().position().side_to_move();
    state
        .play(revision, player, GameAction::Move(mv(text)))
        .unwrap();
}

#[test]
fn only_the_clock_of_the_side_to_move_runs() {
    let state = &mut five_plus_three();
    let (base, increment) = (FIVE_PLUS_THREE.base, FIVE_PLUS_THREE.increment);
    // White's clock starts as the game begins.
    assert_eq!(state.running(), Some(Color::White));
    wait(state, 60);
    let white = base - TICK * 60;
    assert_eq!(clocks(state), left(white, base));
    // The mover gains the increment as the game accepts the move, and the
    // other clock runs from then.
    play(state, "e2e4");
    assert_eq!(clocks(state), left(white + increment, base));
    assert_eq!(state.running(), Some(Color::Black));
    wait(state, 30);
    assert_eq!(clocks(state), left(white + increment, base - TICK * 30));
}

#[test]
fn a_move_by_the_controls_gains_the_increment_as_the_game_accepts_it() {
    let state = &mut five_plus_three();
    let (base, increment) = (FIVE_PLUS_THREE.base, FIVE_PLUS_THREE.increment);
    // Each tap's press and release take a tick. White picks the pawn up
    // in two, and the press on e4 plays it before its tick, which is
    // Black's, as is the release's.
    tap_square(state, square("e2"));
    tap_square(state, square("e4"));
    assert_eq!(state.game().moves(), [mv("e2e4")]);
    let two = TICK * 2;
    assert_eq!(clocks(state), left(base - two + increment, base - two));
}

#[test]
fn the_clocks_stop_under_the_menu_and_once_the_game_is_over() {
    let state = &mut five_plus_three();
    tap_action(state, ActionKind::Menu);
    assert_eq!(page(state), Some(Page::Entry));
    assert_eq!(state.running(), None);
    let stopped = clocks(state);
    wait(state, 120);
    assert_eq!(clocks(state), stopped);
    // Back at the game, White's clock runs again.
    press(state, Button::Back);
    assert_eq!(page(state), None);
    assert_eq!(state.running(), Some(Color::White));
    assert!(clocks(state).white < stopped.white);
    assert_eq!(clocks(state).black, stopped.black);
    // A checkmate stops both.
    for text in ["f2f3", "e7e5", "g2g4", "d8h4"] {
        play(state, text);
    }
    let winner = Color::Black;
    assert_eq!(state.game().outcome(), Some(Outcome::Checkmate { winner }));
    assert_eq!(state.running(), None);
    let ended = clocks(state);
    wait(state, 60);
    assert_eq!(clocks(state), ended);
}

#[test]
fn a_player_whose_time_runs_out_loses() {
    let state = &mut timed(
        START,
        "e2e4 e7e5",
        Players::HOT_SEAT,
        View::default(),
        left(Duration::from_millis(40), Duration::from_secs(60)),
    );
    // White picks up the knight in two ticks, and the third takes the last
    // of White's time.
    tap_square(state, square("g1"));
    assert_eq!(state.controls().selection(), Some(square("g1")));
    hold(state, &[]);
    let winner = Color::Black;
    assert_eq!(state.game().outcome(), Some(Outcome::Timeout { winner }));
    assert_eq!(clocks(state), left(Duration::ZERO, Duration::from_secs(60)));
    assert_eq!(state.running(), None);
    // The knight is put down, and the game takes no more moves.
    assert_eq!(state.controls().selection(), None);
    tap_square(state, square("g1"));
    tap_square(state, square("f3"));
    assert_eq!(state.game().moves().len(), 2);
}

#[test]
fn running_out_of_time_draws_against_a_side_that_could_never_mate() {
    // White, to move with a queen, runs out against Black's lone king.
    let state = &mut timed(
        "4k3/8/8/8/8/8/8/3QK3 w - - 0 1",
        "",
        Players::HOT_SEAT,
        View::default(),
        left(TICK, Duration::from_secs(60)),
    );
    hold(state, &[]);
    let reason = DrawReason::TimeoutVsInsufficientMaterial;
    assert_eq!(state.game().outcome(), Some(Outcome::Draw(reason)));
    assert_eq!(clocks(state).white, Duration::ZERO);
}

#[test]
fn the_computers_clock_runs_on_its_turns_and_gains_more_than_it_takes() {
    let control = TIMES[1].expect("the fastest time control");
    let against_hard = Players {
        white: Player::Human,
        black: Player::Computer(Level::Hard),
    };
    let state = &mut timed(
        START,
        "",
        against_hard,
        View::default(),
        Clocks::new(control),
    );
    // The person moves at once each turn. The computer's turn takes at
    // least its interval, then its move gains the increment.
    for _ in 0..6 {
        let revision = state.game().revision();
        let first = state.game().legal_moves()[0];
        state
            .play(revision, Color::White, GameAction::Move(first))
            .unwrap();
        let black = clocks(state).black;
        let taken = ticks_to_act(state);
        assert!(taken >= ticks(MOVE_INTERVAL), "{taken} ticks");
        let spent = TICK * u32::try_from(taken).unwrap();
        assert_eq!(clocks(state).black, black - spent + control.increment);
    }
    assert!(clocks(state).black > control.base);
}

#[test]
fn the_time_row_times_games_for_people_but_never_one_to_watch() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    tap_row(state, Row::NewGame);
    reach_row(state, Row::Time);
    press(state, Button::Right);
    press(state, Button::Right);
    let control = TIMES[2].expect("a time control");
    assert_eq!(state.menu().setup().time, Some(control));
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    // The person plays White against the computer, and White's clock
    // started as the game began.
    let started = clocks(state);
    assert_eq!(started.control, control);
    assert!(started.white < control.base);
    assert_eq!(started.black, control.base);
    // Two computers play untimed, whatever the row says.
    tap_action(state, ActionKind::Menu);
    tap_row(state, Row::Watch);
    tap_row(state, Row::Start);
    assert_eq!(page(state), None);
    assert!(!state.players().include_a_human());
    assert_eq!(state.clocks(), None);
    assert_eq!(state.running(), None);
    assert_eq!(state.menu().setup().time, Some(control));
}
