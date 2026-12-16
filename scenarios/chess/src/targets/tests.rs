//! Targets: what a tap may reach on the screen, and the control API's way
//! of reaching one.

use engine_chess::Square;
use engine_chess_save::{Checkpoint, Found, GameId};
use engine_common::{Action, RenderPoint};

use crate::controls::Modal;
use crate::layout::{ActionKind, DialogButton, centre, promotion_squares};
use crate::menu::Row;
use crate::tests::{
    COMPUTER_PLAYS_BLACK, DANCE, SEED, START, VIEWS, game, hold, opened, press, row_area, square,
    step, table, tap, tap_action, tap_row, tap_square,
};
use crate::{
    ACTION_ACTIVATE, ACTION_VERSION, Button, ChessAction, ChessConfig, ChessScenario, ChessState,
    PROMOTIONS, Players, Scenario, Target, View,
};

/// Every target there is.
fn every_target() -> Vec<Target> {
    let rows = Row::ALL.into_iter().map(Target::Row);
    let previous = Row::ALL
        .into_iter()
        .filter(|row| row.is_choice())
        .map(Target::Previous);
    let squares = (0..64).map(|index| Target::Square(Square::new(index % 8, index / 8).unwrap()));
    let actions = ActionKind::ALL.into_iter().map(Target::Action);
    let buttons = DialogButton::ALL.into_iter().map(Target::Dialog);
    let promotions = (0..PROMOTIONS.len()).map(Target::Promotion);
    rows.chain(previous)
        .chain(squares)
        .chain(actions)
        .chain(buttons)
        .chain(promotions)
        .collect()
}

#[test]
fn an_activation_carries_its_target_in_two_bytes() {
    let every = every_target();
    assert_eq!(every.len(), 28 + 10 + 64 + 3 + 2 + 4);
    for target in every {
        let action = ChessAction::Activate(target).encode();
        assert_eq!(
            ChessAction::decode(&action),
            Some(ChessAction::Activate(target))
        );
    }
    // Bytes that name no target carry no action: kinds unknown, places
    // past the end, and the choice before on a row without a choice.
    let start = Row::ALL.iter().position(|&row| row == Row::Start).unwrap() as u8;
    for (kind, index) in [
        (0, 0),
        (7, 0),
        (1, 28),
        (2, start),
        (3, 64),
        (4, 3),
        (5, 2),
        (6, 4),
    ] {
        let action = Action::scenario(ACTION_ACTIVATE, vec![ACTION_VERSION, kind, index]);
        assert_eq!(ChessAction::decode(&action), None, "{kind} {index}");
    }
}

/// Reaches `target` as the control API does, and lets one more tick pass,
/// as a tap's press and release take two.
fn activate(state: &mut ChessState, target: Target) {
    step(state, &[ChessAction::Activate(target).encode()]);
    step(state, &[]);
}

/// Where a tap reaches `target` on the screen of `state`.
fn point(state: &ChessState, target: Target) -> RenderPoint {
    let layout = state.layout();
    let board = layout.board().unwrap();
    match target {
        Target::Row(row) => centre(row_area(state, row)),
        Target::Previous(row) => {
            let area = row_area(state, row);
            RenderPoint::new(area.min.x + area.width() / 6.0, centre(area).y)
        }
        Target::Square(square) => centre(board.square_rect(square)),
        Target::Action(kind) => centre(layout.action(kind)),
        Target::Dialog(button) => centre(layout.dialog().button(button)),
        Target::Promotion(choice) => {
            let Some(Modal::Promotion { to, .. }) = state.controls().modal() else {
                panic!("no promotion is open");
            };
            centre(board.square_rect(promotion_squares(to)[choice]))
        }
    }
}

/// Everything about `state` that a person could see or use next.
fn seen(state: &ChessState) -> String {
    format!(
        "{:?}",
        (
            state.menu(),
            state.controls(),
            state.game().position().to_string(),
            state.game().revision(),
            state.game().outcome(),
            state.players(),
            state.kept(),
            state.is_kept(),
        )
    )
}

/// Chess opened on its menu, with an unfinished game saved.
fn saved_open(view: View) -> ChessState {
    let saved = Checkpoint::new(
        GameId(7),
        Players::HOT_SEAT,
        SEED,
        &game(START, "e2e4 e7e5"),
    );
    let config = ChessConfig {
        view,
        menu: true,
        kept: Found::Kept(saved.unwrap()),
        ..ChessConfig::default()
    };
    let mut state = ChessScenario::init(config, SEED);
    hold(&mut state, &[]);
    state
}

fn first_page(view: View) -> ChessState {
    opened(Players::HOT_SEAT, view)
}

fn new_game(view: View) -> ChessState {
    let mut state = first_page(view);
    tap_row(&mut state, Row::NewGame);
    state
}

fn board(view: View) -> ChessState {
    table(START, "", Players::HOT_SEAT, view)
}

fn promotion(view: View) -> ChessState {
    let mut state = table("8/P7/8/8/8/8/8/k3K3 w - - 0 1", "", Players::HOT_SEAT, view);
    tap_square(&mut state, square("a7"));
    tap_square(&mut state, square("a8"));
    state
}

/// A draw that White may claim only with the move it is about to play.
fn claim_with_a_move(view: View) -> ChessState {
    table(
        "4k3/8/8/8/8/8/8/R3K3 w - - 99 80",
        "",
        Players::HOT_SEAT,
        view,
    )
}

/// Sets chess up afresh on a screen of a view.
type Open = fn(View) -> ChessState;

/// Chess on each screen with something new to reach.
fn network(view: View) -> ChessState {
    let mut state = first_page(view);
    state.set_stations(crate::menu::Stations {
        peers: vec!["Guest".into(), "Host".into()],
        saved: Some(crate::menu::StationGame {
            id: 41,
            opponent: "Host".into(),
            local: engine_chess::Color::Black,
            turn: Some(engine_chess::Color::White),
        }),
        replace: true,
        ..Default::default()
    });
    state
}

fn invited(view: View) -> ChessState {
    let mut state = network(view);
    let mut stations = state.menu().stations().clone();
    stations.incoming = Some((
        5,
        "Guest".into(),
        engine_chess::Color::White,
        engine_chess_save::station::Preset::Off,
        crate::Player::Human,
    ));
    state.set_stations(stations);
    state
}

const SCENES: [(&str, Open); 24] = [
    ("station game", network),
    ("joined", |v| {
        let mut s = network(v);
        tap_row(&mut s, Row::NewGame);
        s
    }),
    ("invite", |v| {
        let mut s = network(v);
        tap_row(&mut s, Row::NewGame);
        tap_row(&mut s, Row::StationNew);
        s
    }),
    ("incoming", invited),
    ("reply", |v| {
        let mut s = invited(v);
        tap_row(&mut s, Row::Invitation);
        s
    }),
    ("resume", |v| {
        let mut s = network(v);
        tap_row(&mut s, Row::StationGame);
        s
    }),
    ("waiting", |v| {
        let mut s = network(v);
        s.set_stations(crate::menu::Stations {
            sent: Some((4, "Host".into())),
            ..Default::default()
        });
        s
    }),
    ("failed station write", |v| {
        use engine_chess_save::station::*;
        let mut s = network(v);
        let game = Match::new(
            Terms {
                game: 41,
                seed: 3,
                white: Seat::Human,
                black: Seat::Human,
                time: Preset::Off,
            },
            Side::Black,
            "Host".into(),
        )
        .unwrap();
        s.open_station(&game);
        s.set_stations(crate::menu::Stations {
            failed: true,
            ..Default::default()
        });
        tap_action(&mut s, ActionKind::Menu);
        s
    }),
    ("the first page", first_page),
    ("the first page with a game to continue", saved_open),
    ("a new game for one", new_game),
    ("a new game for two", |view| {
        let mut state = new_game(view);
        tap_row(&mut state, Row::Mode);
        state
    }),
    ("a game to watch", |view| {
        let mut state = first_page(view);
        tap_row(&mut state, Row::Watch);
        state
    }),
    ("the question before the saved game is replaced", |view| {
        let mut state = saved_open(view);
        tap_row(&mut state, Row::NewGame);
        tap_row(&mut state, Row::Start);
        state
    }),
    ("the menu over a game that could not be saved", |view| {
        let mut state = board(view);
        state.set_unsaved(true);
        tap_action(&mut state, ActionKind::Menu);
        state
    }),
    ("the board", board),
    ("a piece picked up", |view| {
        let mut state = board(view);
        tap_square(&mut state, square("e2"));
        state
    }),
    ("a draw to claim", |view| {
        table(START, DANCE, Players::HOT_SEAT, view)
    }),
    ("a draw to claim with a move", claim_with_a_move),
    ("a claim waiting for its move", |view| {
        let mut state = claim_with_a_move(view);
        tap_action(&mut state, ActionKind::ClaimDraw);
        state
    }),
    ("the question before a resignation", |view| {
        let mut state = board(view);
        tap_action(&mut state, ActionKind::Resign);
        state
    }),
    ("a promotion", promotion),
    ("the computer's turn", |view| {
        table(START, "e2e4", COMPUTER_PLAYS_BLACK, view)
    }),
    ("a game that is over", |view| {
        table(START, "f2f3 e7e5 g2g4 d8h4", Players::HOT_SEAT, view)
    }),
];

#[test]
fn reaching_a_target_does_what_a_tap_on_it_does() {
    let mut reached_somewhere = Vec::new();
    for view in VIEWS {
        for (scene, open) in SCENES {
            let targets = open(view).targets();
            assert!(!targets.is_empty(), "{scene}");
            for target in targets {
                if !reached_somewhere.contains(&target) {
                    reached_somewhere.push(target);
                }
                let tapped = &mut open(view);
                let at = point(tapped, target);
                tap(tapped, at);
                let reached = &mut open(view);
                activate(reached, target);
                assert_eq!(
                    seen(reached),
                    seen(tapped),
                    "{target:?} on {scene} in {view:?}"
                );
            }
        }
    }
    // The scenes show every target there is.
    for target in every_target() {
        assert!(reached_somewhere.contains(&target), "{target:?}");
    }
}

#[test]
fn the_targets_are_what_the_screen_shows_and_the_cursor_is_on_one() {
    let view = View::default();
    let state = &mut first_page(view);
    let rows = |rows: &[Row]| rows.iter().copied().map(Target::Row).collect::<Vec<_>>();
    assert_eq!(state.targets(), rows(&[Row::NewGame, Row::Watch]));
    assert_eq!(state.focused(), Target::Row(Row::NewGame));
    tap_row(state, Row::NewGame);
    assert_eq!(
        state.targets(),
        [
            Target::Previous(Row::Mode),
            Target::Row(Row::Mode),
            Target::Previous(Row::Side),
            Target::Row(Row::Side),
            Target::Previous(Row::Level),
            Target::Row(Row::Level),
            Target::Previous(Row::Time),
            Target::Row(Row::Time),
            Target::Row(Row::Start),
            Target::Row(Row::Back),
        ]
    );
    assert_eq!(state.focused(), Target::Row(Row::Mode));
    press(state, Button::Down);
    assert_eq!(state.focused(), Target::Row(Row::Side));
    assert_eq!(saved_open(view).targets()[0], Target::Row(Row::Continue));

    let state = &mut board(view);
    let targets = state.targets();
    assert_eq!(targets.len(), 66);
    assert_eq!(targets[0], Target::Square(square("a1")));
    assert_eq!(targets[1], Target::Square(square("b1")));
    assert_eq!(targets[8], Target::Square(square("a2")));
    assert_eq!(targets[63], Target::Square(square("h8")));
    assert_eq!(
        targets[64..],
        [
            Target::Action(ActionKind::Resign),
            Target::Action(ActionKind::Menu)
        ]
    );
    assert_eq!(state.focused(), Target::Square(state.controls().cursor()));
    let claims = table(START, DANCE, Players::HOT_SEAT, view).targets();
    assert_eq!(claims[64], Target::Action(ActionKind::ClaimDraw));

    // The dialog opens on Cancel, and the cursor stays on Resign as it
    // closes.
    tap_action(state, ActionKind::Resign);
    assert_eq!(
        state.targets(),
        DialogButton::ALL.map(Target::Dialog).to_vec()
    );
    assert_eq!(state.focused(), Target::Dialog(DialogButton::Cancel));
    activate(state, Target::Dialog(DialogButton::Cancel));
    assert_eq!(state.focused(), Target::Action(ActionKind::Resign));

    let state = &mut promotion(view);
    assert_eq!(
        state.targets(),
        (0..PROMOTIONS.len())
            .map(Target::Promotion)
            .collect::<Vec<_>>()
    );
    assert_eq!(state.focused(), Target::Promotion(0));
    press(state, Button::Down);
    assert_eq!(state.focused(), Target::Promotion(1));

    // A view too small for the board shows nothing to reach.
    let state = &mut board(View::new(60.0, 40.0));
    assert_eq!(state.targets(), []);
    assert_eq!(saved_open(View::new(60.0, 40.0)).targets(), []);
}

#[test]
fn a_target_off_the_screen_does_nothing() {
    let view = View::default();
    let cases: [(Open, Target); 11] = [
        (first_page, Target::Square(square("e2"))),
        (first_page, Target::Action(ActionKind::Menu)),
        (first_page, Target::Row(Row::Start)),
        (new_game, Target::Previous(Row::DuckMin)),
        (board, Target::Row(Row::NewGame)),
        (board, Target::Dialog(DialogButton::Resign)),
        (board, Target::Promotion(0)),
        (board, Target::Action(ActionKind::ClaimDraw)),
        (promotion, Target::Square(square("e2"))),
        (promotion, Target::Dialog(DialogButton::Cancel)),
        (
            |_| board(View::new(60.0, 40.0)),
            Target::Square(square("e2")),
        ),
    ];
    for (open, target) in cases {
        let reached = &mut open(view);
        activate(reached, target);
        let waited = &mut open(view);
        step(waited, &[]);
        step(waited, &[]);
        assert_eq!(seen(reached), seen(waited), "{target:?}");
    }
}
