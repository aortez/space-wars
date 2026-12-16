//! Chess's menu, page by page, through the scenario as the client drives it.

use std::collections::HashSet;

use engine_chess::{Color, Game, Position, Square};
use engine_common::{RenderPoint, Scenario};

use super::*;
use crate::computer::{MOVE_INTERVAL, SEARCH_QUOTA};
use crate::controls::Focus;
use crate::keys::REPEAT_DELAY;
use crate::layout::{ActionKind, centre};
use crate::tests::{
    SEED, START, VIEWS, hold, hot_seat, keep, opened, page, press, reach_row, step, table, tap,
    tap_action, tap_row, tap_row_left, ticks, ticks_to_act, wait,
};
use crate::{ChessAction, ChessConfig, ChessScenario, View};

/// A point off the card on every view.
const OFF_THE_CARD: RenderPoint = RenderPoint::new(1.0, 1.0);

/// A person plays White, and the computer plays Black at `level`.
fn against(level: Level) -> Players {
    Players {
        white: Player::Human,
        black: Player::Computer(level),
    }
}

#[test]
fn chess_opens_on_its_menu_and_the_game_under_it_waits() {
    // Two computers would play the game under the menu, and Hard's search
    // for White's move has begun, but it goes no further.
    let players = Players {
        white: Player::Computer(Level::Hard),
        black: Player::Computer(Level::Easy),
    };
    let state = &mut opened(players, View::default());
    assert_eq!(page(state), Some(Page::Entry));
    assert_eq!(state.menu().rows(), [Row::NewGame, Row::Watch]);
    assert_eq!(state.menu().focus(), Row::NewGame);
    wait(state, 3 * ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &Game::new(SEED, Position::initial()));
    assert_eq!(state.settle(), Some(SEARCH_QUOTA));
    // There is no game to go back to, so Back and a tap off the card leave
    // the menu open, and the host may take Escape for its own.
    assert!(!state.can_go_back());
    press(state, Button::Back);
    tap(state, OFF_THE_CARD);
    assert_eq!(page(state), Some(Page::Entry));
    // Nor does a tap reach the board under the menu.
    let board = state.layout().board().unwrap();
    tap(
        state,
        centre(board.square_rect(Square::from_name("a1").unwrap())),
    );
    assert_eq!(state.controls().selection(), None);
    assert_eq!(page(state), Some(Page::Entry));
}

#[test]
fn new_game_sets_up_a_game_against_the_computer_or_for_two() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::NewGame));
    let one_player = [
        Row::Mode,
        Row::Side,
        Row::Level,
        Row::Time,
        Row::Start,
        Row::Back,
    ];
    assert_eq!(state.menu().rows(), one_player);
    assert_eq!(state.menu().focus(), Row::Mode);
    assert_eq!(state.menu().setup(), Setup::default());
    // Two people need neither a side nor a level.
    press(state, Button::Right);
    assert_eq!(state.menu().setup().mode, Mode::TwoPlayers);
    assert_eq!(
        state.menu().rows(),
        [Row::Mode, Row::Time, Row::Start, Row::Back]
    );
    press(state, Button::Left);
    assert_eq!(state.menu().setup().mode, Mode::OnePlayer);
    press(state, Button::Down);
    press(state, Button::Right);
    assert_eq!(state.menu().setup().side, Color::Black);
    // The levels go round either way, and Confirm takes the next.
    press(state, Button::Down);
    for (button, level) in [
        (Button::Right, Level::Hard),
        (Button::Right, Level::Easy),
        (Button::Left, Level::Hard),
        (Button::Confirm, Level::Easy),
    ] {
        press(state, button);
        assert_eq!(state.menu().setup().level, level, "{button:?}");
    }
    assert_eq!(state.menu().focus(), Row::Level);
    // The person plays Black against Easy, from the start, and Easy moves
    // once its turn has lasted the interval.
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    assert_eq!(
        state.players(),
        Players {
            white: Player::Computer(Level::Easy),
            black: Player::Human,
        }
    );
    assert_eq!(state.game().position(), &Position::initial());
    assert!(state.game().moves().is_empty());
    ticks_to_act(state);
    assert_eq!(state.game().moves().len(), 1);
    assert_eq!(state.game().position().side_to_move(), Color::Black);

    // Two people at one screen, in a new game from the start, though the
    // game under the menu had begun. That game is kept, so the menu asks
    // before the new game takes its place.
    tap_action(state, ActionKind::Menu);
    press(state, Button::Confirm);
    press(state, Button::Right);
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::Replace));
    reach_row(state, Row::Replace);
    press(state, Button::Confirm);
    assert_eq!(state.players(), Players::HOT_SEAT);
    assert_eq!(page(state), None);
    assert_eq!(state.game().position(), &Position::initial());
    assert!(state.game().moves().is_empty());
}

#[test]
fn watch_sets_up_two_computers_that_play_each_other() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    press(state, Button::Down);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::Watch));
    assert_eq!(
        state.menu().rows(),
        [
            Row::DuckMin,
            Row::DuckMax,
            Row::CrowMin,
            Row::CrowMax,
            Row::Start,
            Row::Back,
        ]
    );
    // Raise Duck min from 1k -> 3k and lower Crow max from 100k -> 30k.
    press(state, Button::Right);
    assert_eq!(
        state.menu().setup().duck.min,
        engine_common::ChessStrengthStop::Nodes3k
    );
    reach_row(state, Row::CrowMax);
    press(state, Button::Left);
    assert_eq!(
        state.menu().setup().crow.max,
        engine_common::ChessStrengthStop::Nodes30k
    );
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    assert!(matches!(state.players().white, Player::Computer(_)));
    assert!(matches!(state.players().black, Player::Computer(_)));
    assert_eq!(state.birds().slots().len(), 2);
    let duck = state.birds().slots()[0];
    let crow = state.birds().slots()[1];
    assert!(duck.stop.unwrap() >= engine_common::ChessStrengthStop::Nodes3k);
    assert!(duck.stop.unwrap() <= engine_common::ChessStrengthStop::Nodes100k);
    assert!(crow.stop.unwrap() >= engine_common::ChessStrengthStop::Nodes1k);
    assert!(crow.stop.unwrap() <= engine_common::ChessStrengthStop::Nodes30k);
    assert!(state.take_watch_settings_changed().is_some());
    assert!(state.take_watch_settings_changed().is_none());
    ticks_to_act(state);
    ticks_to_act(state);
    assert_eq!(state.game().moves().len(), 2);
}

#[test]
fn taps_choose_on_the_menu_as_buttons_do() {
    for view in VIEWS {
        let state = &mut opened(Players::HOT_SEAT, view);
        tap_row(state, Row::NewGame);
        assert_eq!(page(state), Some(Page::NewGame), "{view:?}");
        // A tap on a choice takes the next, and one on its left third the
        // one before.
        tap_row(state, Row::Level);
        assert_eq!(state.menu().setup().level, Level::Hard);
        tap_row_left(state, Row::Level);
        tap_row_left(state, Row::Level);
        assert_eq!(state.menu().setup().level, Level::Easy);
        tap_row(state, Row::Side);
        assert_eq!(state.menu().setup().side, Color::Black);
        assert_eq!(state.menu().focus(), Row::Side);
        // A tap off the card goes back a page, as Back does, to the row
        // that opened the page.
        tap(state, OFF_THE_CARD);
        assert_eq!(page(state), Some(Page::Entry));
        assert_eq!(state.menu().focus(), Row::NewGame);
        tap_row(state, Row::Watch);
        tap_row(state, Row::Back);
        assert_eq!(page(state), Some(Page::Entry));
        assert_eq!(state.menu().focus(), Row::Watch);
        // A tap on the card but off its rows does nothing.
        let card = state.menu().card(state.layout());
        tap(state, centre(card.lines));
        assert_eq!(page(state), Some(Page::Entry));
        assert_eq!(state.menu().focus(), Row::Watch);
        tap_row(state, Row::NewGame);
        tap_row(state, Row::Start);
        assert_eq!(
            state.players(),
            Players {
                white: Player::Computer(Level::Easy),
                black: Player::Human,
            }
        );
    }
}

#[test]
fn back_goes_back_a_page_to_the_row_that_opened_it() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    press(state, Button::Confirm);
    assert!(state.can_go_back());
    press(state, Button::Back);
    assert_eq!(page(state), Some(Page::Entry));
    assert_eq!(state.menu().focus(), Row::NewGame);
    press(state, Button::Down);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::Watch));
    reach_row(state, Row::Back);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::Entry));
    assert_eq!(state.menu().focus(), Row::Watch);
    // The cursor stops at the first row and the last.
    press(state, Button::Down);
    assert_eq!(state.menu().focus(), Row::Watch);
    press(state, Button::Up);
    press(state, Button::Up);
    assert_eq!(state.menu().focus(), Row::NewGame);
    // A single press, as from a key that the host passes on, acts whatever
    // is held.
    keep(state, &[Button::Confirm], 3);
    assert_eq!(page(state), Some(Page::NewGame));
    step(state, &[ChessAction::Press(Button::Back).encode()]);
    assert_eq!(page(state), Some(Page::Entry));
}

#[test]
fn the_menu_opens_from_the_panel_over_a_game_that_waits_for_it() {
    let state = &mut table(START, "e2e4", against(Level::Normal), View::default());
    let before = state.game().clone();
    // The computer's turn began with the table's tick. The menu opens at the
    // tap's first tick, which the turn does not count.
    tap_action(state, ActionKind::Menu);
    assert_eq!(page(state), Some(Page::Entry));
    assert_eq!(
        state.menu().rows(),
        [Row::NewGame, Row::Watch, Row::BackToGame]
    );
    assert!(state.can_go_back());
    wait(state, 3 * ticks(MOVE_INTERVAL));
    assert_eq!(state.game(), &before);
    // Back goes back to the game, and the turn goes on from where it was:
    // the press of Back takes four more of its ticks, and the rest follow.
    press(state, Button::Back);
    assert_eq!(page(state), None);
    assert_eq!(ticks_to_act(state), ticks(MOVE_INTERVAL) - 5);
    assert_eq!(state.game().moves().len(), 2);

    // The menu's own row goes back, and so does a tap off the card.
    tap_action(state, ActionKind::Menu);
    reach_row(state, Row::BackToGame);
    press(state, Button::Confirm);
    assert_eq!(page(state), None);
    tap_action(state, ActionKind::Menu);
    tap(state, OFF_THE_CARD);
    assert_eq!(page(state), None);
    assert_eq!(state.game().moves().len(), 2);
}

#[test]
fn the_menu_keeps_its_choices_from_one_game_to_the_next() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    press(state, Button::Confirm);
    press(state, Button::Down);
    press(state, Button::Right);
    press(state, Button::Down);
    press(state, Button::Right);
    reach_row(state, Row::Start);
    press(state, Button::Confirm);
    let chosen = Setup {
        side: Color::Black,
        level: Level::Hard,
        ..Setup::default()
    };
    assert_eq!(state.menu().setup(), chosen);
    tap_action(state, ActionKind::Menu);
    assert_eq!(state.menu().setup(), chosen);
    tap_row(state, Row::NewGame);
    assert_eq!(state.menu().setup(), chosen);
    assert_eq!(
        state.menu().rows(),
        [
            Row::Mode,
            Row::Side,
            Row::Level,
            Row::Time,
            Row::Start,
            Row::Back
        ]
    );
}

#[test]
fn each_game_the_menu_starts_has_a_number_and_a_seed_of_its_own() {
    // Three games, each started from the menu, from the number `first`.
    let three_games = |first: u64| {
        let config = ChessConfig {
            menu: true,
            ..ChessConfig::default()
        };
        let state = &mut ChessScenario::init(config, first);
        let mut drawn = Vec::new();
        for game in 0..3 {
            if !state.menu().is_open() {
                tap_action(state, ActionKind::Menu);
            }
            tap_row(state, Row::NewGame);
            tap_row(state, Row::Start);
            if game > 0 {
                // The game before is kept, and not finished.
                tap_row(state, Row::Replace);
            }
            drawn.push((state.game().revision().session, state.seed()));
        }
        drawn
    };
    let drawn = three_games(SEED);
    assert_eq!(three_games(SEED), drawn, "the same number draws the same");
    assert_ne!(three_games(SEED + 1), drawn, "another number draws others");
    let numbers: HashSet<u64> = drawn
        .iter()
        .flat_map(|&(session, seed)| [session, seed])
        .chain([SEED])
        .collect();
    assert_eq!(numbers.len(), 7, "{drawn:?}");
}

#[test]
fn buttons_held_as_the_menu_opens_or_closes_wait_to_be_let_go() {
    // Confirm, held as it opens the menu from the panel, does not go on to
    // New Game.
    let state = &mut hot_seat(START, "");
    for button in [
        Button::Right,
        Button::Right,
        Button::Right,
        Button::Right,
        Button::Down,
    ] {
        press(state, button);
    }
    keep(state, &[Button::Confirm], 60);
    assert_eq!(page(state), Some(Page::Entry));
    hold(state, &[]);
    press(state, Button::Confirm);
    assert_eq!(page(state), Some(Page::NewGame));

    // Confirm, held as Start begins the game, picks up no piece.
    reach_row(state, Row::Start);
    keep(state, &[Button::Confirm], 60);
    assert_eq!(page(state), None);
    assert_eq!(state.controls().selection(), None);
    hold(state, &[]);
    press(state, Button::Confirm);
    assert_eq!(
        state.controls().selection(),
        Some(Square::from_name("e2").unwrap())
    );

    // Confirm, held as Back to game closes the menu, does not open it again
    // from the panel.
    tap_action(state, ActionKind::Menu);
    reach_row(state, Row::BackToGame);
    keep(state, &[Button::Confirm], 60);
    assert_eq!(page(state), None);
    hold(state, &[]);

    // Down, held as a page shows, does not run on down it.
    tap_action(state, ActionKind::Menu);
    hold(state, &[Button::Down]);
    assert_eq!(state.menu().focus(), Row::Watch);
    keep(state, &[Button::Down, Button::Confirm], 60);
    assert_eq!(page(state), Some(Page::Watch));
    assert_eq!(state.menu().focus(), Row::DuckMin);
    hold(state, &[]);
    press(state, Button::Down);
    assert_eq!(state.menu().focus(), Row::DuckMax);

    // After an interruption, a button already down does nothing until it is
    // let go and pressed again.
    hold(state, &[Button::Down]);
    assert_eq!(state.menu().focus(), Row::CrowMin);
    step(state, &[ChessAction::Interrupt.encode()]);
    keep(state, &[Button::Down, Button::Confirm], 60);
    assert_eq!(state.menu().focus(), Row::CrowMin);
    assert_eq!(page(state), Some(Page::Watch));
    hold(state, &[]);
    hold(state, &[Button::Down]);
    assert_eq!(state.menu().focus(), Row::CrowMax);
}

#[test]
fn a_tap_that_opens_or_closes_the_menu_hands_the_buttons_over_as_they_are() {
    // Nothing was held as a tap opened the menu, so a button that goes
    // down next acts at once.
    let state = &mut hot_seat(START, "");
    hold(state, &[]);
    tap_action(state, ActionKind::Menu);
    hold(state, &[Button::Down]);
    assert_eq!(state.menu().focus(), Row::Watch);

    // After an interruption, a button held as a tap closes the menu acts
    // only once let go. Confirm on the panel's Menu would open it again.
    hold(state, &[]);
    step(state, &[ChessAction::Interrupt.encode()]);
    tap_row(state, Row::BackToGame);
    hold(state, &[Button::Confirm]);
    assert_eq!(page(state), None);
    // So does a button held as a tap opens the menu.
    hold(state, &[]);
    step(state, &[ChessAction::Interrupt.encode()]);
    tap_action(state, ActionKind::Menu);
    hold(state, &[Button::Confirm]);
    assert_eq!(page(state), Some(Page::Entry));
    hold(state, &[]);
    hold(state, &[Button::Confirm]);
    assert_eq!(page(state), Some(Page::NewGame));

    // A direction held on the board, about to step again as a tap opens
    // the menu, does not step once the menu closes.
    let state = &mut hot_seat(START, "");
    keep(state, &[Button::Up], ticks(REPEAT_DELAY) - 1);
    tap_action(state, ActionKind::Menu);
    hold(state, &[]);
    tap_row(state, Row::BackToGame);
    wait(state, ticks(REPEAT_DELAY));
    assert_eq!(page(state), None);
    assert_eq!(state.controls().focus(), Focus::Action(ActionKind::Menu));
}

#[test]
fn a_held_direction_runs_down_the_rows_and_stops_at_the_last() {
    let state = &mut opened(Players::HOT_SEAT, View::default());
    press(state, Button::Confirm);
    let down = [Button::Down];
    hold(state, &down);
    assert_eq!(state.menu().focus(), Row::Side);
    keep(state, &down, ticks(REPEAT_DELAY) - 2);
    assert_eq!(state.menu().focus(), Row::Side);
    hold(state, &down);
    assert_eq!(state.menu().focus(), Row::Level);
    keep(state, &down, 2 * ticks(REPEAT_DELAY));
    assert_eq!(state.menu().focus(), Row::Back);
    // A held Right goes round the levels.
    hold(state, &[]);
    reach_row(state, Row::Level);
    let right = [Button::Right];
    keep(state, &right, ticks(REPEAT_DELAY));
    assert_eq!(state.menu().setup().level, Level::Easy);
}

#[test]
fn watch_range_rows_keep_min_at_or_below_max_and_mark_settings_dirty() {
    use engine_common::{ChessSettings, ChessStrengthRange, ChessStrengthStop};

    let initial = ChessSettings {
        duck: ChessStrengthRange::new(ChessStrengthStop::Nodes10k, ChessStrengthStop::Nodes10k),
        crow: ChessStrengthRange::new(ChessStrengthStop::Nodes30k, ChessStrengthStop::Nodes30k),
        autostart_watch: false,
    };
    let config = ChessConfig {
        menu: true,
        watch_settings: initial,
        ..ChessConfig::default()
    };
    let state = &mut ChessScenario::init(config, SEED);
    hold(state, &[]);
    assert_eq!(state.take_watch_settings_changed(), None);

    tap_row(state, Row::Watch);
    // Raising Duck min above Duck max pushes Duck max up to match.
    reach_row(state, Row::DuckMin);
    press(state, Button::Right);
    assert_eq!(
        state.menu().setup().duck,
        ChessStrengthRange::new(ChessStrengthStop::Nodes30k, ChessStrengthStop::Nodes30k)
    );
    let saved = state.take_watch_settings_changed().expect("watch dirty");
    assert_eq!(saved.duck.min, ChessStrengthStop::Nodes30k);
    assert_eq!(saved.duck.max, ChessStrengthStop::Nodes30k);
    assert_eq!(state.take_watch_settings_changed(), None);

    // Lowering Crow max below Crow min pulls Crow min down to match.
    reach_row(state, Row::CrowMax);
    press(state, Button::Left);
    assert_eq!(
        state.menu().setup().crow,
        ChessStrengthRange::new(ChessStrengthStop::Nodes10k, ChessStrengthStop::Nodes10k)
    );
    let saved = state.take_watch_settings_changed().expect("watch dirty");
    assert_eq!(saved.crow.min, ChessStrengthStop::Nodes10k);
    assert_eq!(saved.crow.max, ChessStrengthStop::Nodes10k);
}

#[test]
fn start_watch_opens_directly_into_alternating_duck_vs_crow_games() {
    use engine_chess_board::birds::Bird;
    use engine_common::{ChessSettings, ChessStrengthRange, ChessStrengthStop};

    let watch = ChessSettings {
        duck: ChessStrengthRange::new(ChessStrengthStop::Nodes3k, ChessStrengthStop::Nodes30k),
        crow: ChessStrengthRange::new(ChessStrengthStop::Nodes1k, ChessStrengthStop::Nodes10k),
        autostart_watch: true,
    };
    let config = ChessConfig {
        menu: true,
        watch_settings: watch,
        start_watch: true,
        ..ChessConfig::default()
    };
    let state = &mut ChessScenario::init(config, SEED);
    assert_eq!(page(state), None, "start_watch skips the menu");
    let first_slots = state.birds().slots().to_vec();
    assert_eq!(first_slots.len(), 2);
    assert_eq!(first_slots[0].bird, Bird::Duck);
    assert_eq!(first_slots[1].bird, Bird::Crow);
    assert_ne!(first_slots[0].color, first_slots[1].color);
    assert!(
        first_slots[0].stop.unwrap() >= ChessStrengthStop::Nodes3k
            && first_slots[0].stop.unwrap() <= ChessStrengthStop::Nodes30k
    );
    assert!(
        first_slots[1].stop.unwrap() >= ChessStrengthStop::Nodes1k
            && first_slots[1].stop.unwrap() <= ChessStrengthStop::Nodes10k
    );
    let first_white = state.birds().of(Color::White).unwrap().bird;

    // End the first watch game and wait out RESULT_HOLD to trigger the next.
    state
        .play(
            state.game().revision(),
            Color::White,
            engine_chess::Action::Resign,
        )
        .unwrap();
    assert!(state.game().outcome().is_some());
    wait(state, ticks(crate::RESULT_HOLD) + 2);
    assert!(state.game().outcome().is_none());
    let second_white = state.birds().of(Color::White).unwrap().bird;
    assert_eq!(second_white, first_white.other());
    let second_slots = state.birds().slots();
    assert!(
        second_slots[0].stop.unwrap() >= ChessStrengthStop::Nodes3k
            && second_slots[0].stop.unwrap() <= ChessStrengthStop::Nodes30k
    );
    assert!(
        second_slots[1].stop.unwrap() >= ChessStrengthStop::Nodes1k
            && second_slots[1].stop.unwrap() <= ChessStrengthStop::Nodes10k
    );
}
