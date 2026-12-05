//! The kept game, through the scenario as the client drives it.

use std::time::Duration;

use engine_chess::{Color, Outcome};
use engine_chess_save::{Checkpoint, Clocks, Found, GameId};

use crate::layout::{ActionKind, DialogButton};
use crate::menu::{Page, Replaced, Row, TIMES};
use crate::tests::{
    SEED, START, TICK, found, game, hold, page, press, reach_row, square, table, tap_action,
    tap_dialog, tap_row, tap_square, ticks, ticks_to_act, wait,
};
use crate::{Button, ChessState, Level, Player, Players, RESULT_HOLD, View};

/// A person plays White against the computer at Normal, as a new game on
/// the menu is set up unless it is changed.
const AGAINST_NORMAL: Players = Players {
    white: Player::Human,
    black: Player::Computer(Level::Normal),
};

/// `moves` from the start against Normal, saved as game 7, with `seed`
/// varying the computer's play.
fn saved(moves: &str, seed: u64) -> Checkpoint {
    Checkpoint::new(GameId(7), AGAINST_NORMAL, seed, &game(START, moves)).unwrap()
}

/// The kept game, which must be a game rather than nothing or a save that
/// could not be read.
fn kept(state: &ChessState) -> &Checkpoint {
    match state.kept() {
        Found::Kept(checkpoint) => checkpoint,
        other => panic!("{other:?} is kept"),
    }
}

/// Plays `text`, such as `e2e4`, with a tap on each of its squares.
fn tap_move(state: &mut ChessState, text: &str) {
    tap_square(state, square(&text[..2]));
    tap_square(state, square(&text[2..4]));
}

/// Starts the new game that the menu sets up, from its first page.
fn start_new_game(state: &mut ChessState) {
    tap_row(state, Row::NewGame);
    tap_row(state, Row::Start);
}

/// `clocks` to the whole millisecond below, as a checkpoint holds them.
fn in_millis(clocks: Clocks) -> Clocks {
    let millis = |time: Duration| Duration::from_millis(time.as_millis() as u64);
    Clocks {
        white: millis(clocks.white),
        black: millis(clocks.black),
        ..clocks
    }
}

#[test]
fn chess_keeps_each_action_of_a_game_for_people() {
    // Neither the game under the menu that chess opens on nor a game to
    // watch is kept.
    let state = &mut found(Found::Empty);
    tap_row(state, Row::Watch);
    tap_row(state, Row::Start);
    ticks_to_act(state);
    assert_eq!(state.kept(), &Found::Empty);
    assert!(!state.is_kept());

    // A new game for people is kept from its start, under the number that
    // it starts with, with its players and its seed.
    tap_action(state, ActionKind::Menu);
    start_new_game(state);
    assert!(state.is_kept());
    assert_eq!(kept(state).id(), GameId(state.game().revision().session));
    assert_eq!(kept(state).players(), AGAINST_NORMAL);
    assert_eq!(kept(state).seed(), state.seed());
    assert_eq!(kept(state).actions(), 0);
    // Then each action, the person's and the computer's, as it is played.
    tap_move(state, "e2e4");
    assert_eq!(kept(state).actions(), 1);
    ticks_to_act(state);
    assert_eq!(kept(state).actions(), 2);
    assert_eq!(kept(state).restore(1).moves(), state.game().moves());
    // And the resignation that ends it.
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Resign);
    assert_eq!(kept(state).actions(), 3);
    assert_eq!(
        kept(state).outcome(),
        Some(Outcome::Resignation {
            winner: Color::Black
        })
    );
}

#[test]
fn continue_puts_the_saved_game_back_as_it_was() {
    // The computer is to move in the game saved.
    let saved = saved("e2e4", SEED + 1);
    let state = &mut found(Found::Kept(saved.clone()));
    assert_eq!(
        state.menu().rows(),
        [Row::Continue, Row::NewGame, Row::Watch]
    );
    assert_eq!(state.menu().focus(), Row::Continue);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    assert!(state.is_kept());
    assert_eq!(state.kept(), &Found::Kept(saved.clone()));
    assert_eq!(state.players(), AGAINST_NORMAL);
    assert_eq!(state.seed(), SEED + 1);
    assert_eq!(state.game().moves(), saved.restore(1).moves());

    // The computer answers as it would have in the game saved, which plays
    // the same whatever its number.
    ticks_to_act(state);
    let other = &mut table(START, "", AGAINST_NORMAL, View::default());
    other.start(saved.restore(99), AGAINST_NORMAL, SEED + 1);
    hold(other, &[]);
    ticks_to_act(other);
    assert_eq!(state.game().moves(), other.game().moves());
    // And the game goes on being kept under its own number.
    tap_move(state, "d2d4");
    assert_eq!(kept(state).id(), GameId(7));
    assert_eq!(kept(state).actions(), 3);
}

#[test]
fn a_timed_game_is_kept_with_its_clocks_and_continues_with_them() {
    // A new game for people, timed at the fastest.
    let state = &mut found(Found::Empty);
    tap_row(state, Row::NewGame);
    reach_row(state, Row::Time);
    press(state, Button::Right);
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    let control = TIMES[1].expect("the fastest time control");
    assert_eq!(kept(state).clocks(), Some(Clocks::new(control)));
    // Each action is kept with the clocks as they stood after it: the
    // person's two ticks to pick the pawn up, and the increment.
    let before = state.clocks().unwrap();
    tap_move(state, "e2e4");
    let white = before.white - TICK * 2 + control.increment;
    let moved = in_millis(Clocks { white, ..before });
    assert_eq!(kept(state).clocks(), Some(moved));

    // The clocks run on, but the kept game waits for the next action, or
    // for the host to ask for the clocks as they stand.
    wait(state, 20);
    let at_move = kept(state).clone();
    let now = state.kept_with_clocks().unwrap();
    assert_eq!(now.clocks(), Some(in_millis(state.clocks().unwrap())));
    assert_ne!(now.clocks(), at_move.clocks());
    assert_eq!(now.actions(), at_move.actions());
    assert_eq!(kept(state), &at_move);
    state.keep_clocks();
    assert_eq!(kept(state), &now);

    // Continue puts the game back with those clocks, and the clock of the
    // side to move, the computer's, runs from there: through the tap's
    // press and release.
    let state = &mut found(Found::Kept(now.clone()));
    tap_row(state, Row::Continue);
    let saved = now.clocks().unwrap();
    let black = saved.black - TICK * 2;
    assert_eq!(state.clocks(), Some(Clocks { black, ..saved }));
    assert_eq!(state.running(), Some(Color::Black));

    // An untimed game has no clocks for the host to ask for.
    let state = &mut found(Found::Empty);
    start_new_game(state);
    assert_eq!(state.kept_with_clocks(), None);
    let untimed = kept(state).clone();
    wait(state, 20);
    state.keep_clocks();
    assert_eq!(kept(state), &untimed);
}

#[test]
fn a_finished_game_is_neither_offered_nor_asked_about() {
    // Fool's mate: the person, who played White, lost.
    let moves = "f2f3 e7e5 g2g4 d8h4";
    let finished = Checkpoint::new(GameId(7), AGAINST_NORMAL, SEED, &game(START, moves));
    let state = &mut found(Found::Kept(finished.unwrap()));
    assert_eq!(state.menu().rows(), [Row::NewGame, Row::Watch]);
    // A new game takes its place without asking.
    start_new_game(state);
    assert_eq!(page(state), None);
    assert_ne!(kept(state).id(), GameId(7));
    assert_eq!(kept(state).actions(), 0);
}

#[test]
fn a_new_game_for_people_asks_before_it_replaces_an_unfinished_game() {
    let unfinished = saved("e2e4 e7e5", SEED);
    let state = &mut found(Found::Kept(unfinished.clone()));
    reach_row(state, Row::NewGame);
    press(state, Button::Confirm);
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::Replace));
    assert_eq!(state.menu().saved().replaces, Some(Replaced::Unfinished));
    // The question opens on Back, which keeps the saved game and goes back
    // to Start.
    assert_eq!(state.menu().rows(), [Row::Replace, Row::Back]);
    assert_eq!(state.menu().focus(), Row::Back);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::NewGame));
    assert_eq!(state.menu().focus(), Row::Start);
    assert_eq!(state.kept(), &Found::Kept(unfinished.clone()));
    // Back, as Escape gives it, goes back as well.
    press(state, Button::Confirm);
    assert!(state.can_go_back());
    press(state, Button::Back);
    assert_eq!(page(state), Some(Page::NewGame));
    assert_eq!(state.menu().focus(), Row::Start);
    // Replace starts the new game, which is kept in the saved game's place.
    press(state, Button::Confirm);
    reach_row(state, Row::Replace);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    assert!(state.is_kept());
    assert_ne!(kept(state).id(), unfinished.id());
    assert!(state.game().moves().is_empty());

    // Over the kept game itself, a new game asks too, since it would
    // replace that game.
    tap_move(state, "e2e4");
    tap_action(state, ActionKind::Menu);
    assert_eq!(
        state.menu().rows(),
        [Row::NewGame, Row::Watch, Row::BackToGame]
    );
    start_new_game(state);
    assert_eq!(page(state), Some(Page::Replace));

    // A save that could not be read is asked about in the same way, for its
    // own reason.
    let state = &mut found(Found::Unreadable("not a chess game".into()));
    assert_eq!(state.menu().rows(), [Row::NewGame, Row::Watch]);
    start_new_game(state);
    assert_eq!(page(state), Some(Page::Replace));
    assert_eq!(state.menu().saved().replaces, Some(Replaced::Unreadable));
    tap_row(state, Row::Replace);
    assert!(state.is_kept());
    assert_eq!(kept(state).actions(), 0);
}

#[test]
fn watching_leaves_the_kept_game_to_continue_later() {
    let state = &mut found(Found::Empty);
    start_new_game(state);
    tap_move(state, "e2e4");
    ticks_to_act(state);
    let before = kept(state).clone();
    assert_eq!(before.actions(), 2);
    // Two computers play, without asking, and their game is not kept.
    tap_action(state, ActionKind::Menu);
    tap_row(state, Row::Watch);
    tap_row(state, Row::Start);
    assert_eq!(page(state), None);
    assert!(!state.is_kept());
    ticks_to_act(state);
    ticks_to_act(state);
    assert_eq!(state.kept(), &Found::Kept(before.clone()));
    // Nor is their next game, which begins once a game of theirs has ended.
    let players = state.players();
    state.start(game(START, "f2f3 e7e5 g2g4 d8h4"), players, SEED);
    wait(state, ticks(RESULT_HOLD));
    assert!(state.game().moves().is_empty());
    assert!(!state.is_kept());
    assert_eq!(state.kept(), &Found::Kept(before.clone()));
    // The menu over their game offers the kept game first, and puts it
    // back as it was.
    tap_action(state, ActionKind::Menu);
    assert_eq!(
        state.menu().rows(),
        [Row::Continue, Row::NewGame, Row::Watch, Row::BackToGame]
    );
    assert_eq!(state.menu().focus(), Row::Continue);
    tap_row(state, Row::Continue);
    assert!(state.is_kept());
    assert_eq!(state.game().moves(), before.restore(1).moves());
    assert_eq!(state.players(), before.players());
    assert_eq!(state.seed(), before.seed());
}

#[test]
fn a_person_may_try_a_failed_write_again() {
    let state = &mut found(Found::Empty);
    start_new_game(state);
    assert!(!state.take_retry());
    state.set_unsaved(true);
    assert!(state.unsaved());
    // The menu offers to try again, and goes back to the game.
    tap_action(state, ActionKind::Menu);
    assert_eq!(
        state.menu().rows(),
        [Row::NewGame, Row::Watch, Row::Retry, Row::BackToGame]
    );
    tap_row(state, Row::Retry);
    assert_eq!(page(state), None);
    assert!(state.take_retry());
    assert!(!state.take_retry());
    // Once a write succeeds, the menu no longer offers it.
    state.set_unsaved(false);
    tap_action(state, ActionKind::Menu);
    assert_eq!(
        state.menu().rows(),
        [Row::NewGame, Row::Watch, Row::BackToGame]
    );
}
