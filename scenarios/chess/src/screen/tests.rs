use engine_chess::{Action as GameAction, DrawClaim};
use engine_chess_save::{Checkpoint, Found, GameId};
use engine_common::{Fill, Scenario};

use super::*;
use crate::controls::Notice;
use crate::layout::{DialogButton, Toward, View};
use crate::menu::TIMES;
use crate::tests::{
    COMPUTER_PLAYS_BLACK, DANCE, START, TICK, VIEWS, found, game, hold, hot_seat, mv, opened,
    press, square, table, tap_action, tap_dialog, tap_row, tap_square, ticks, timed, wait,
};
use crate::{Button, ChessConfig, ChessScenario, Clocks, Layout, MOVE_TIME, Players};

/// More views than the game must serve: a wide desktop window and a square
/// one.
const MORE_VIEWS: [View; 2] = [View::new(1280.0, 720.0), View::new(600.0, 600.0)];

/// A white pawn on b7 that may promote on b8 or by taking on a8.
const PROMOTING: &str = "r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1";

/// The moves to the start's third time but for Black's last, which a draw
/// may be claimed with.
const ALMOST_THREEFOLD: &str = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1";

fn lines(state: &ChessState) -> [Option<&'static str>; 3] {
    status(state).map(|line| line.map(|line| line.text))
}

fn draw(state: &ChessState) -> RenderFrame {
    ChessScenario::render_frame(state)
}

fn primitives(frame: &RenderFrame) -> impl Iterator<Item = (i32, &RenderPrimitive)> {
    frame.layers.iter().flat_map(|layer| {
        layer
            .primitives
            .iter()
            .map(move |primitive| (layer.z, primitive))
    })
}

fn texts(frame: &RenderFrame) -> Vec<&RenderText> {
    primitives(frame)
        .filter_map(|(_, primitive)| match primitive {
            RenderPrimitive::Text(text) => Some(text),
            _ => None,
        })
        .collect()
}

fn text<'a>(frame: &'a RenderFrame, words: &str) -> &'a RenderText {
    texts(frame)
        .into_iter()
        .find(|text| text.text == words)
        .unwrap_or_else(|| panic!("no {words:?} among {:?}", texts(frame)))
}

fn polygons(frame: &RenderFrame, z: i32) -> Vec<&RenderPolygon> {
    primitives(frame)
        .filter(|&(layer, _)| layer == z)
        .filter_map(|(_, primitive)| match primitive {
            RenderPrimitive::Polygon(polygon) => Some(polygon),
            _ => None,
        })
        .collect()
}

fn bounds(points: &[RenderPoint]) -> RenderRect {
    let mut area = RenderRect {
        min: points[0],
        max: points[0],
    };
    for point in points {
        area.min = RenderPoint::new(area.min.x.min(point.x), area.min.y.min(point.y));
        area.max = RenderPoint::new(area.max.x.max(point.x), area.max.y.max(point.y));
    }
    area
}

fn near(a: RenderRect, b: RenderRect) -> bool {
    [
        a.min.x - b.min.x,
        a.min.y - b.min.y,
        a.max.x - b.max.x,
        a.max.y - b.max.y,
    ]
    .iter()
    .all(|difference| difference.abs() < 1e-3)
}

/// The area that the cursor's ring on layer `z` encloses, out to its outer
/// edge, if the cursor is there. Every side of the ring lies along an edge
/// of that area and stays clear of its middle.
fn ringed(frame: &RenderFrame, z: i32) -> Option<RenderRect> {
    let sides: Vec<RenderRect> = polygons(frame, z)
        .into_iter()
        .filter(|polygon| polygon.fill == Some(Fill::new(CURSOR)))
        .map(|polygon| bounds(&polygon.points))
        .collect();
    if sides.is_empty() {
        return None;
    }
    assert_eq!(sides.len(), 4, "{sides:?}");
    let area = bounds(
        &sides
            .iter()
            .flat_map(|side| [side.min, side.max])
            .collect::<Vec<_>>(),
    );
    let middle = centre(area);
    for side in &sides {
        assert!(
            !crate::layout::contains(*side, middle),
            "{side:?} in {area:?}"
        );
        let thin = side.width().min(side.height());
        assert!(thin > 0.0 && thin < 0.2 * area.width().min(area.height()));
    }
    Some(area)
}

/// The button that moves the cursor `toward` a way on the screen.
fn button(toward: Toward) -> Button {
    match toward {
        Toward::Up => Button::Up,
        Toward::Down => Button::Down,
        Toward::Left => Button::Left,
        Toward::Right => Button::Right,
    }
}

fn every_draw_reason() -> [DrawReason; 7] {
    [
        DrawReason::Stalemate,
        DrawReason::DeadPosition,
        DrawReason::FivefoldRepetition,
        DrawReason::SeventyFiveMoves,
        DrawReason::ThreefoldClaim,
        DrawReason::FiftyMoveClaim,
        DrawReason::TimeoutVsInsufficientMaterial,
    ]
}

#[test]
fn every_line_and_label_fits_the_narrowest_panel() {
    let mut shown = vec![
        "Draw",
        "Checkmate",
        "Check",
        "Claiming a draw",
        "Computer's turn",
        "Duck's turn",
        "Crow's turn",
        "Pick a piece",
        "Pick the move",
        "Not saved",
    ];
    shown.extend(NEXT_GAME);
    for color in [Color::White, Color::Black] {
        shown.extend([
            to_move(color),
            wins(color),
            resigned(color),
            out_of_time(color),
        ]);
    }
    shown.extend(every_draw_reason().map(drawn_by));
    for notice in [
        Notice::GameOver,
        Notice::ComputerToMove,
        Notice::NotYourPiece,
        Notice::NoMoves,
        Notice::IllegalMove,
    ] {
        for claiming in [false, true] {
            shown.push(notice_text(notice, claiming));
        }
    }
    for kind in ActionKind::ALL {
        for claiming in [false, true] {
            shown.push(label(kind, claiming));
        }
    }
    for words in shown {
        assert!(words.len() <= LONGEST_LINE, "{words:?}");
        // The client centres text by its length in bytes.
        assert!(words.is_ascii(), "{words:?}");
    }
    for color in [Color::White, Color::Black] {
        assert!(question(color).iter().all(|words| words.is_ascii()));
    }
}

#[test]
fn a_clock_shows_minutes_and_seconds_and_tenths_under_ten_seconds() {
    let shown = |millis: u64| clock(Duration::from_millis(millis));
    assert_eq!(shown(300_000), "5:00");
    assert_eq!(shown(299_999), "4:59");
    assert_eq!(shown(61_000), "1:01");
    assert_eq!(shown(10_000), "0:10");
    assert_eq!(shown(9_999), "0:09.9");
    assert_eq!(shown(9_050), "0:09.0");
    assert_eq!(shown(99), "0:00.0");
    assert_eq!(shown(0), "0:00.0");
    assert_eq!(shown(75 * 60_000), "75:00");
    // No clock shows more than six letters, which its place holds.
    assert_eq!(shown(1_000 * 60_000), "999:59");
    assert_eq!(clock(Duration::MAX), "999:59");
}

#[test]
fn a_timed_game_shows_both_clocks_and_points_at_the_one_that_runs() {
    let ground = |frame: &RenderFrame, area: RenderRect, color: RenderColor| {
        polygons(frame, MARK_LAYER).into_iter().any(|polygon| {
            polygon.fill == Some(Fill::new(color)) && near(bounds(&polygon.points), area)
        })
    };
    let pointers = |frame: &RenderFrame| -> Vec<RenderRect> {
        polygons(frame, MARK_LAYER)
            .into_iter()
            .filter(|polygon| polygon.points.len() == 3 && polygon.fill == Some(Fill::new(TEXT)))
            .map(|polygon| bounds(&polygon.points))
            .collect()
    };
    let clocks = Clocks {
        control: TIMES[2].unwrap(),
        white: Duration::from_millis(245_300),
        black: Duration::from_millis(7_250),
    };
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        let layout = Layout::new(view);
        let (white, black) = (layout.clock(Color::White), layout.clock(Color::Black));
        // An untimed game has none.
        let frame = draw(&table(START, "e2e4", Players::HOT_SEAT, view));
        assert!(!ground(&frame, white, WHITE_CLOCK));
        assert!(!ground(&frame, black, BLACK_CLOCK));
        assert!(pointers(&frame).is_empty());

        // Black is to move, with under ten seconds left.
        let state = &mut timed(START, "e2e4", Players::HOT_SEAT, view, clocks);
        let frame = draw(state);
        for (area, words, color) in [(white, "4:05", WHITE_CLOCK), (black, "0:07.2", BLACK_CLOCK)] {
            assert!(ground(&frame, area, color), "{words} in {view:?}");
            let shown = text(&frame, words);
            assert_eq!(shown.position, centre(area));
            assert_eq!(shown.anchor, TextAnchor::Center);
        }
        let pointed = pointers(&frame);
        assert_eq!(pointed.len(), 1);
        assert!(near(pointed[0], layout.pointer(Color::Black)), "{view:?}");
        // The pointer follows the clock that runs.
        tap_square(state, square("e7"));
        tap_square(state, square("e5"));
        let pointed = pointers(&draw(state));
        assert_eq!(pointed.len(), 1);
        assert!(near(pointed[0], layout.pointer(Color::White)), "{view:?}");

        // Once Black's time has run out, the clocks stand, and none runs.
        let out_of_time = Clocks {
            black: TICK,
            ..clocks
        };
        let state = &mut timed(START, "e2e4", Players::HOT_SEAT, view, out_of_time);
        hold(state, &[]);
        let frame = draw(state);
        assert_eq!(text(&frame, "0:00.0").position, centre(black));
        assert!(pointers(&frame).is_empty());
        assert_eq!(
            lines(state),
            [Some("White wins"), Some("Black timed out"), None]
        );
    }
}

#[test]
fn the_status_says_whose_turn_it_is_and_how_the_game_ended() {
    let state = &mut hot_seat(START, "");
    assert_eq!(lines(state), [Some("White to move"), None, None]);
    assert_eq!(
        lines(&hot_seat(START, "e2e4 e7e5 d1h5 b8c6 h5f7")),
        [Some("Black to move"), Some("Check"), None]
    );
    let ended = |fen: &str, moves: &str| lines(&hot_seat(fen, moves));
    assert_eq!(
        ended(START, "f2f3 e7e5 g2g4 d8h4"),
        [Some("Black wins"), Some("Checkmate"), None]
    );
    // A queen takes the last move from the black king without a check.
    assert_eq!(
        ended("7k/4Q3/6K1/8/8/8/8/8 w - - 0 1", "e7f7"),
        [Some("Draw"), Some("Stalemate"), None]
    );
    // The white king takes the last piece that could mate.
    assert_eq!(
        ended("8/8/8/8/8/8/1r6/K2k4 w - - 0 1", "a1b2"),
        [Some("Draw"), Some("Too few pieces"), None]
    );
    assert_eq!(
        ended(START, &format!("{DANCE} {DANCE}")),
        [Some("Draw"), Some("Repetition"), None]
    );
    assert_eq!(
        ended("4k3/8/8/8/8/8/8/R3K3 w - - 149 80", "a1a2"),
        [Some("Draw"), Some("75-move rule"), None]
    );
    // A game between two computers counts down to their next.
    let computers = Players {
        white: Player::Computer(Level::Easy),
        black: Player::Computer(Level::Hard),
    };
    let state = &mut table(START, "f2f3 e7e5 g2g4 d8h4", computers, View::default());
    assert_eq!(
        lines(state),
        [
            Some("Black wins"),
            Some("Checkmate"),
            Some("Next game in 10")
        ]
    );
    assert_eq!(status(state)[2].unwrap().tone, Tone::Soft);
    // A notice takes the line while it shows.
    press(state, Button::Confirm);
    assert_eq!(lines(state)[2], Some("Game is over"));
    wait(state, ticks(crate::controls::NOTICE_TIME));
    // The table's tick, the press and the notice's time make 2.58 seconds.
    assert_eq!(lines(state)[2], Some("Next game in 8"));
    let left = state.next_game_in().unwrap();
    wait(state, ticks(left) - 1);
    assert_eq!(lines(state)[2], Some("Next game in 1"));
    // Each part of a second left counts as a whole one.
    assert_eq!(next_game(RESULT_HOLD), "Next game in 10");
    assert_eq!(next_game(Duration::from_millis(9_001)), "Next game in 10");
    assert_eq!(next_game(Duration::from_secs(9)), "Next game in 9");
    assert_eq!(next_game(Duration::from_nanos(1)), "Next game in 1");
    // Times outside the result's own still give a line.
    assert_eq!(next_game(Duration::ZERO), "Next game in 1");
    assert_eq!(next_game(Duration::from_secs(60)), "Next game in 10");
    let by = |fen: &str, moves: &str, player: Color, action: GameAction| {
        let state = &mut hot_seat(fen, moves);
        state.play(state.game().revision(), player, action).unwrap();
        lines(state)
    };
    assert_eq!(
        by(START, "", Color::White, GameAction::Resign),
        [Some("Black wins"), Some("White resigned"), None]
    );
    assert_eq!(
        by(START, "e2e4", Color::White, GameAction::Resign),
        [Some("Black wins"), Some("White resigned"), None]
    );
    assert_eq!(
        by(START, "e2e4", Color::Black, GameAction::Resign),
        [Some("White wins"), Some("Black resigned"), None]
    );
    let claim = |claim| GameAction::ClaimDraw {
        claim,
        intended: None,
    };
    assert_eq!(
        by(START, DANCE, Color::White, claim(DrawClaim::Threefold)),
        [Some("Draw"), Some("Threefold claim"), None]
    );
    assert_eq!(
        by(
            "4k3/8/8/8/8/8/8/R3K3 w - - 100 80",
            "",
            Color::White,
            claim(DrawClaim::FiftyMoves)
        ),
        [Some("Draw"), Some("50-move claim"), None]
    );
}

#[test]
fn the_status_says_what_to_do_next_and_why_nothing_happened() {
    // A piece of the other player, then a square a piece cannot reach.
    let state = &mut hot_seat(START, "");
    tap_square(state, square("e7"));
    assert_eq!(
        lines(state),
        [Some("White to move"), None, Some("Not your piece")]
    );
    assert_eq!(status(state)[2].unwrap().tone, Tone::Notice);
    let frame = draw(state);
    assert_eq!(text(&frame, "Not your piece").color, NOTICE_TEXT);
    assert_ne!(NOTICE_TEXT, TEXT);
    tap_square(state, square("e2"));
    assert_eq!(lines(state)[2], None, "something that works clears it");
    tap_square(state, square("e5"));
    assert_eq!(lines(state)[2], Some("Can't go there"));
    tap_square(state, square("a1"));
    assert_eq!(lines(state)[2], Some("No legal moves"));
    // The notice goes in time.
    wait(state, ticks(crate::controls::NOTICE_TIME));
    assert_eq!(lines(state)[2], None);

    // The pieces offered to a promoting pawn.
    let state = &mut hot_seat(PROMOTING, "");
    tap_square(state, square("b7"));
    tap_square(state, square("b8"));
    assert_eq!(lines(state)[2], Some("Pick a piece"));
    assert_eq!(status(state)[2].unwrap().tone, Tone::Soft);

    // A draw claimed by naming a move.
    let state = &mut hot_seat(START, ALMOST_THREEFOLD);
    tap_action(state, ActionKind::ClaimDraw);
    assert_eq!(
        lines(state),
        [
            Some("Black to move"),
            Some("Claiming a draw"),
            Some("Pick the move")
        ]
    );
    tap_square(state, square("e7"));
    assert_eq!(lines(state)[2], Some("No claim moves"));

    // The computer's turn (Crow plays Black in 1P), and a game over.
    let state = &mut table(START, "e2e4", COMPUTER_PLAYS_BLACK, View::default());
    assert_eq!(
        lines(state),
        [Some("Black to move"), Some("Crow's turn"), None]
    );
    press(state, Button::Confirm);
    assert_eq!(lines(state)[2], Some("Not your turn"));
    let state = &mut hot_seat(START, "f2f3 e7e5 g2g4 d8h4");
    tap_square(state, square("e2"));
    assert_eq!(
        lines(state),
        [Some("Black wins"), Some("Checkmate"), Some("Game is over")]
    );

    // A kept game that could not be written says so, unless a notice or
    // what to do next needs the line. Two players take White's pawn to b7,
    // where it may take the rook and promote.
    let moves = "a2a4 b7b5 a4b5 a7a6 b5a6 c8b7 a6b7 h7h6";
    let saved = Checkpoint::new(GameId(7), Players::HOT_SEAT, 1, &game(START, moves));
    let state = &mut found(Found::Kept(saved.unwrap()));
    tap_row(state, Row::Continue);
    state.set_unsaved(true);
    assert_eq!(
        lines(state),
        [Some("White to move"), None, Some("Not saved")]
    );
    assert_eq!(status(state)[2].unwrap().tone, Tone::Notice);
    tap_square(state, square("e7"));
    assert_eq!(lines(state)[2], Some("Not your piece"));
    wait(state, ticks(crate::controls::NOTICE_TIME));
    assert_eq!(lines(state)[2], Some("Not saved"));
    tap_square(state, square("b7"));
    tap_square(state, square("a8"));
    assert_eq!(lines(state)[2], Some("Pick a piece"));
    state.set_unsaved(false);
    press(state, Button::Back);
    assert_eq!(lines(state)[2], None);
    // Over a finished game too.
    state.set_unsaved(true);
    tap_action(state, ActionKind::Resign);
    tap_dialog(state, DialogButton::Resign);
    assert_eq!(
        lines(state),
        [
            Some("Black wins"),
            Some("White resigned"),
            Some("Not saved")
        ]
    );
    // A game that is not kept never says so.
    let state = &mut hot_seat(START, "");
    state.set_unsaved(true);
    assert_eq!(lines(state)[2], None);
}

#[test]
fn the_panel_shows_the_status_and_the_actions_offered() {
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        let state = &mut table(START, DANCE, Players::HOT_SEAT, view);
        let layout = *state.layout();
        let frame = draw(state);
        let panel = layout.status();
        let size = layout.text_size();
        let headline = text(&frame, "White to move");
        assert_eq!(
            headline.position,
            RenderPoint::new(panel.min.x, panel.max.y)
        );
        assert_eq!(
            (headline.anchor, headline.size, headline.color),
            (TextAnchor::TopLeft, size, TEXT)
        );
        // Each action offered has its label in the middle of its button.
        for (kind, words) in [
            (ActionKind::ClaimDraw, "Claim draw"),
            (ActionKind::Resign, "Resign"),
        ] {
            let label = text(&frame, words);
            assert_eq!(label.position, centre(layout.action(kind)));
            assert_eq!(label.anchor, TextAnchor::Center);
            let button = polygons(&frame, MARK_LAYER)
                .into_iter()
                .find(|polygon| near(bounds(&polygon.points), layout.action(kind)))
                .unwrap();
            assert_eq!(button.fill, Some(Fill::new(BUTTON)));
        }
        // Lines of status stay in the panel, at the widest the client's
        // font draws its letters.
        for shown in texts(&frame) {
            if shown.anchor == TextAnchor::TopLeft {
                let width = shown.text.len() as f32 * 0.6 * shown.size;
                assert!(shown.position.x + width <= panel.max.x + 0.01, "{shown:?}");
                assert!(shown.position.y - shown.size >= panel.min.y, "{shown:?}");
            }
        }
        // Without a draw to claim, only the resignation is offered.
        let frame = draw(&table(START, "", Players::HOT_SEAT, view));
        assert!(texts(&frame).iter().all(|text| text.text != "Claim draw"));
        text(&frame, "Resign");
    }
    // While a draw is claimed by naming a move, the claim's button says how
    // to give it up.
    let state = &mut hot_seat(START, ALMOST_THREEFOLD);
    tap_action(state, ActionKind::ClaimDraw);
    let frame = draw(state);
    text(&frame, "Cancel claim");
    let area = state.layout().action(ActionKind::ClaimDraw);
    assert!(
        polygons(&frame, MARK_LAYER)
            .iter()
            .any(|polygon| near(bounds(&polygon.points), area)
                && polygon.fill == Some(Fill::new(BUTTON_ON)))
    );
}

#[test]
fn the_cursor_rings_its_square_or_its_action() {
    for view in VIEWS {
        let state = &mut table(START, DANCE, Players::HOT_SEAT, view);
        let board = state.layout().board().unwrap();
        assert_eq!(state.controls().cursor(), square("e2"));
        let ring = ringed(&draw(state), MARK_LAYER).unwrap();
        assert!(near(ring, board.square_rect(square("e2"))));
        tap_square(state, square("g1"));
        let ring = ringed(&draw(state), MARK_LAYER).unwrap();
        assert!(near(ring, board.square_rect(square("g1"))));
        // Off the board, the ring goes around the action, clear of its
        // label.
        press(state, Button::Back);
        let toward_panel = button(state.layout().toward_panel());
        for _ in 0..8 {
            press(state, toward_panel);
        }
        let Focus::Action(kind) = state.controls().focus() else {
            panic!("the cursor reached the panel");
        };
        let ring = ringed(&draw(state), MARK_LAYER).unwrap();
        let area = state.layout().action(kind);
        assert!(crate::layout::contains(ring, area.min));
        assert!(crate::layout::contains(ring, centre(area)));
        assert!(ring.width() > area.width() && ring.height() > area.height());
    }
}

#[test]
fn the_menu_shows_its_page_on_a_card_over_the_board_darkened() {
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        // The setup of a new game, the cursor on the side to play.
        let state = &mut opened(Players::HOT_SEAT, view);
        press(state, Button::Confirm);
        press(state, Button::Down);
        let layout = *state.layout();
        let board = layout.board().unwrap();
        let menu = state.menu();
        let card = menu.card(&layout);
        let frame = draw(state);
        let filled = |z, area, color| {
            polygons(&frame, z).iter().any(|polygon| {
                near(bounds(&polygon.points), area) && polygon.fill == Some(Fill::new(color))
            })
        };
        assert!(filled(VEIL_LAYER, board.bounds(), VEIL), "{view:?}");
        assert!(filled(CHOICE_LAYER, card.frame, DIALOG));
        // The title stands in the middle of the card's line.
        let title = text(&frame, "New Game");
        assert_eq!(title.anchor, TextAnchor::Center);
        assert!((title.position.x - centre(card.lines).x).abs() < 0.01);
        assert!(crate::layout::contains(card.lines, title.position));
        // Each row is a button with its label in the middle, and each row
        // that holds a choice has an arrow at either end.
        for (row, area) in menu.rows().into_iter().zip(&card.rows) {
            assert!(filled(CHOICE_LAYER, *area, BUTTON), "{row:?}");
            let label = text(&frame, &row_label(row, menu.setup()));
            assert_eq!(label.position, centre(*area));
            let arrows = polygons(&frame, CHOICE_LAYER)
                .into_iter()
                .filter(|polygon| {
                    polygon.points.len() == 3
                        && polygon
                            .points
                            .iter()
                            .all(|&point| crate::layout::contains(*area, point))
                })
                .count();
            assert_eq!(arrows, if row.is_choice() { 2 } else { 0 }, "{row:?}");
        }
        // The cursor's ring goes around the row it is on.
        assert_eq!(menu.focus(), Row::Side);
        let ring = ringed(&frame, CHOICE_LAYER).unwrap();
        let area = card.rows[1];
        assert!(crate::layout::contains(ring, area.min));
        assert!(ring.width() > area.width() && ring.height() > area.height());
        // Neither the status, the panel's actions nor the board's cursor
        // show under the menu.
        for words in ["White to move", "Resign", "Menu"] {
            assert!(
                texts(&frame).iter().all(|shown| shown.text != words),
                "{words}"
            );
        }
        assert_eq!(ringed(&frame, MARK_LAYER), None);
    }

    // The question before a new game replaces the kept game says why under
    // its title, both on lines of the card's own above the rows.
    let saved = Checkpoint::new(GameId(7), Players::HOT_SEAT, 1, &game(START, "e2e4"));
    let saved = saved.unwrap();
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        let state = &mut found(Found::Kept(saved.clone()));
        state.set_view(view);
        tap_row(state, Row::NewGame);
        tap_row(state, Row::Start);
        let layout = *state.layout();
        let card = state.menu().card(&layout);
        let frame = draw(state);
        let title = text(&frame, "Replace saved game?");
        let reason = text(&frame, "It is not finished.");
        assert_eq!((title.color, reason.color), (TEXT, SOFT_TEXT));
        for line in [title, reason] {
            let words = &line.text;
            assert!(
                crate::layout::contains(card.lines, line.position),
                "{words} in {view:?}"
            );
            assert!((line.position.x - centre(card.lines).x).abs() < 0.01);
        }
        assert!(title.position.y > reason.position.y);
        assert!(card.rows.iter().all(|row| row.max.y <= card.lines.min.y));
    }
}

#[test]
fn the_menu_says_what_each_page_and_row_is() {
    let words = |state: &ChessState| -> Vec<String> {
        texts(&draw(state))
            .iter()
            .map(|shown| shown.text.to_string())
            .collect()
    };
    let state = &mut opened(Players::HOT_SEAT, View::default());
    assert_eq!(words(state), ["Chess", "New Game", "Watch Duck vs Crow"]);
    press(state, Button::Confirm);
    let new_game = [
        "New Game",
        "One player",
        "Play as White",
        "Computer: Normal",
        "Time: Off",
        "Start",
        "Back",
    ];
    assert_eq!(words(state), new_game);
    for button in [Button::Down, Button::Right, Button::Down, Button::Right] {
        press(state, button);
    }
    let changed = [
        "New Game",
        "One player",
        "Play as Black",
        "Computer: Hard",
        "Time: Off",
        "Start",
        "Back",
    ];
    assert_eq!(words(state), changed);
    // The Time row offers each time control in turn, and then none again.
    press(state, Button::Down);
    let mut times = Vec::new();
    for _ in 0..TIMES.len() {
        press(state, Button::Right);
        times.push(words(state)[4].clone());
    }
    let offered = [
        "Time: 3m + 2s",
        "Time: 5m + 3s",
        "Time: 10m + 5s",
        "Time: 15m + 10s",
        "Time: Off",
    ];
    assert_eq!(times, offered);
    for button in [Button::Up, Button::Up, Button::Up, Button::Right] {
        press(state, button);
    }
    let two_players = ["New Game", "Two players", "Time: Off", "Start", "Back"];
    assert_eq!(words(state), two_players);
    for button in [Button::Back, Button::Down, Button::Confirm, Button::Right] {
        press(state, button);
    }
    let watch = [
        "Watch Duck vs Crow",
        "Duck min: 3k",
        "Duck max: 100k",
        "Crow min: 1k",
        "Crow max: 100k",
        "Start",
        "Back",
    ];
    assert_eq!(words(state), watch);
    // Over a game, the first page offers the way back to it.
    let state = &mut hot_seat(START, "");
    tap_action(state, ActionKind::Menu);
    let entry = ["Chess", "New Game", "Watch Duck vs Crow", "Back to game"];
    assert_eq!(words(state), entry);

    // With an unfinished game saved, the first page offers to continue it,
    // and a new game asks before it replaces it.
    let saved = Checkpoint::new(GameId(7), Players::HOT_SEAT, 1, &game(START, "e2e4"));
    let state = &mut found(Found::Kept(saved.unwrap()));
    let entry = ["Chess", "Continue Game", "New Game", "Watch Duck vs Crow"];
    assert_eq!(words(state), entry);
    tap_row(state, Row::NewGame);
    tap_row(state, Row::Start);
    let question = [
        "Replace saved game?",
        "It is not finished.",
        "Replace",
        "Back",
    ];
    assert_eq!(words(state), question);
    // While the kept game cannot be written, the first page offers to try
    // again.
    tap_row(state, Row::Replace);
    state.set_unsaved(true);
    tap_action(state, ActionKind::Menu);
    let entry = [
        "Chess",
        "New Game",
        "Watch Duck vs Crow",
        "Retry saving",
        "Back to game",
    ];
    assert_eq!(words(state), entry);
    // A save that could not be read is asked about for its own reason.
    let state = &mut found(Found::Unreadable("not a chess game".into()));
    tap_row(state, Row::NewGame);
    tap_row(state, Row::Start);
    let question = [
        "Replace saved game?",
        "It cannot be read.",
        "Replace",
        "Back",
    ];
    assert_eq!(words(state), question);
}

#[test]
fn every_title_and_row_of_the_menu_fits_its_card() {
    let rows = [
        Row::Continue,
        Row::NewGame,
        Row::Watch,
        Row::BackToGame,
        Row::Mode,
        Row::Side,
        Row::Level,
        Row::Time,
        Row::DuckMin,
        Row::DuckMax,
        Row::CrowMin,
        Row::CrowMax,
        Row::Start,
        Row::Replace,
        Row::Retry,
        Row::Back,
    ];
    let mut setups = Vec::new();
    for mode in Mode::ALL {
        for side in [Color::White, Color::Black] {
            for level in Level::ALL {
                for time in TIMES {
                    for stop in engine_common::ChessStrengthStop::ALL {
                        let range = engine_common::ChessStrengthRange::new(stop, stop);
                        setups.push(Setup {
                            mode,
                            side,
                            level,
                            time,
                            duck: range,
                            crow: range,
                        });
                    }
                }
            }
        }
    }
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        let layout = Layout::new(view);
        let size = layout.text_size();
        let card = layout.card(1, 5);
        // At the widest the client's font draws its letters.
        let width = |words: &str| words.len() as f32 * 0.6 * size;
        let pages = [Page::Entry, Page::NewGame, Page::Watch, Page::Replace];
        for page in pages {
            for replaces in [Replaced::Unfinished, Replaced::Unreadable] {
                let saved = Saved {
                    replaces: Some(replaces),
                    ..Saved::default()
                };
                for words in page_lines(page, saved) {
                    assert!(words.is_ascii(), "{words}");
                    assert!(width(words) <= card.lines.width(), "{words}");
                }
            }
        }
        for row in rows {
            // A row's arrows stand just inside its ends.
            let arrows = if row.is_choice() {
                2.0 * (ARROW_INSET + ARROW) * size
            } else {
                0.0
            };
            for &setup in &setups {
                let words = row_label(row, setup);
                assert!(words.is_ascii(), "{words}");
                assert!(
                    width(&words) + arrows <= card.rows[0].width(),
                    "{words} in {view:?}"
                );
            }
        }
    }
}

#[test]
fn a_choice_darkens_the_board_and_rings_the_option_chosen() {
    for view in VIEWS {
        let state = &mut table(PROMOTING, "", Players::HOT_SEAT, view);
        let board = state.layout().board().unwrap();
        tap_square(state, square("b7"));
        tap_square(state, square("b8"));
        let frame = draw(state);
        // With nothing to explain the turn, what to do next stands right
        // under it.
        let layout = state.layout();
        let second = layout.status().max.y - LINE * layout.text_size();
        assert_eq!(text(&frame, "Pick a piece").position.y, second);
        let veils = polygons(&frame, VEIL_LAYER);
        assert_eq!(veils.len(), 1);
        assert!(near(bounds(&veils[0].points), board.bounds()));
        assert!(
            veils[0].fill.unwrap().color.a < 1.0,
            "the board shows through"
        );
        // The four pieces stand down the file over the veil, as the board
        // would draw them.
        let offered = polygons(&frame, CHOICE_LAYER);
        for (to, kind) in promotion_squares(square("b8")).into_iter().zip(PROMOTIONS) {
            let mut alone = RenderFrame::new(frame.camera);
            let piece = Piece {
                color: Color::White,
                kind,
            };
            draw_piece(&mut alone, CHOICE_LAYER, &board, piece, to);
            for part in polygons(&alone, CHOICE_LAYER) {
                assert!(offered.contains(&part), "{kind:?} on {to}");
            }
        }
        assert!(near(
            ringed(&frame, CHOICE_LAYER).unwrap(),
            board.square_rect(square("b8"))
        ));
        assert_eq!(ringed(&frame, MARK_LAYER), None);
        press(state, Button::Down);
        let frame = draw(state);
        assert!(near(
            ringed(&frame, CHOICE_LAYER).unwrap(),
            board.square_rect(square("b7"))
        ));

        // The dialog asks before White resigns, on Cancel.
        let state = &mut table(START, "", Players::HOT_SEAT, view);
        tap_action(state, ActionKind::Resign);
        let dialog = state.layout().dialog();
        let frame = draw(state);
        assert_eq!(polygons(&frame, VEIL_LAYER).len(), 1);
        for (words, area) in [
            ("Resign as White?", dialog.question),
            ("Black wins.", dialog.question),
            ("Resign", dialog.resign),
            ("Cancel", dialog.cancel),
        ] {
            let shown = texts(&frame)
                .into_iter()
                .find(|text| text.text == words && crate::layout::contains(area, text.position))
                .unwrap_or_else(|| panic!("{words:?} in {area:?}"));
            assert_eq!(shown.anchor, TextAnchor::Center);
        }
        let ring = ringed(&frame, CHOICE_LAYER).unwrap();
        assert!(crate::layout::contains(ring, centre(dialog.cancel)));
        assert!(!crate::layout::contains(ring, centre(dialog.resign)));
        press(state, Button::Left);
        let ring = ringed(&draw(state), CHOICE_LAYER).unwrap();
        assert!(crate::layout::contains(ring, centre(dialog.resign)));
        assert!(!crate::layout::contains(ring, centre(dialog.cancel)));
        tap_dialog(state, DialogButton::Cancel);
        assert_eq!(polygons(&draw(state), VEIL_LAYER).len(), 0);
    }
}

#[test]
fn everything_drawn_lies_in_the_view() {
    for view in VIEWS.into_iter().chain(MORE_VIEWS) {
        let mut states = vec![
            table(START, DANCE, Players::HOT_SEAT, view),
            table(PROMOTING, "", Players::HOT_SEAT, view),
            table(START, "f2f3 e7e5 g2g4 d8h4", Players::HOT_SEAT, view),
        ];
        tap_square(&mut states[0], square("g1"));
        tap_square(&mut states[1], square("b7"));
        tap_square(&mut states[1], square("a8"));
        let mut resigning = table(START, "", Players::HOT_SEAT, view);
        tap_action(&mut resigning, ActionKind::Resign);
        states.push(resigning);
        // Each page of the menu, and the first over a game.
        states.push(opened(Players::HOT_SEAT, view));
        for row in [0, 1] {
            let mut page = opened(Players::HOT_SEAT, view);
            for _ in 0..row {
                press(&mut page, Button::Down);
            }
            press(&mut page, Button::Confirm);
            states.push(page);
        }
        let mut over_game = table(START, "", Players::HOT_SEAT, view);
        tap_action(&mut over_game, ActionKind::Menu);
        states.push(over_game);
        // A timed game, with the most that a clock shows.
        let clocks = Clocks {
            control: TIMES[4].unwrap(),
            white: Duration::MAX,
            black: Duration::from_millis(9_999),
        };
        states.push(timed(START, "", Players::HOT_SEAT, view, clocks));
        for state in &states {
            let frame = draw(state);
            let inside = |point: RenderPoint| {
                (0.0..=view.width).contains(&point.x) && (0.0..=view.height).contains(&point.y)
            };
            for (_, primitive) in primitives(&frame) {
                match primitive {
                    RenderPrimitive::Polygon(polygon) => {
                        assert!(polygon.points.iter().all(|&point| inside(point)));
                    }
                    RenderPrimitive::Circle(circle) => assert!(inside(circle.center)),
                    RenderPrimitive::Text(text) => assert!(inside(text.position)),
                    RenderPrimitive::Line(line) => panic!("no lines are drawn: {line:?}"),
                }
            }
        }
    }
}

#[test]
fn a_move_crosses_the_board_and_the_next_player_need_not_wait() {
    let state = &mut hot_seat(START, "");
    tap_square(state, square("e2"));
    tap_square(state, square("e4"));
    let transition = state
        .presentation()
        .transition
        .expect("the move is on its way");
    assert_eq!(transition.mv, mv("e2e4"));
    assert!(transition.progress > 0.0 && transition.progress < 0.5);
    let moving = draw(state);
    wait(state, ticks(MOVE_TIME));
    assert_eq!(state.presentation().transition, None);
    assert_ne!(draw(state), moving);

    // Black may move while White's move is still on its way, and the game
    // is the same as when Black waits for it.
    let play = |pause: usize| {
        let state = &mut hot_seat(START, "");
        for name in ["e2", "e4", "e7", "e5", "g1", "f3"] {
            tap_square(state, square(name));
            wait(state, pause);
        }
        state.game().clone()
    };
    let hasty = play(0);
    assert_eq!(hasty.moves(), &[mv("e2e4"), mv("e7e5"), mv("g1f3")]);
    assert_eq!(hasty, play(ticks(MOVE_TIME)));

    // A move played for the computer crosses the board too, and a new game
    // starts at rest.
    let state = &mut table(START, "e2e4", COMPUTER_PLAYS_BLACK, View::default());
    state
        .play(
            state.game().revision(),
            Color::Black,
            GameAction::Move(mv("e7e5")),
        )
        .unwrap();
    assert_eq!(
        state
            .presentation()
            .transition
            .map(|transition| transition.mv),
        Some(mv("e7e5"))
    );
    let game = state.game().clone();
    state.start(game, Players::HOT_SEAT, state.seed());
    assert_eq!(state.presentation().transition, None);
}

#[test]
fn a_view_too_small_for_a_board_says_so() {
    let config = ChessConfig {
        view: View::new(60.0, 40.0),
        ..ChessConfig::default()
    };
    let state = ChessScenario::init(config, 1);
    let frame = draw(&state);
    let shown = texts(&frame);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].text, "Window too small");
    assert_eq!(shown[0].position, RenderPoint::new(30.0, 20.0));
    assert_eq!(shown[0].anchor, TextAnchor::Center);
    assert_eq!(
        primitives(&frame).count(),
        2,
        "the background and the words"
    );
}

#[test]
fn the_same_state_draws_the_same_frame() {
    let state = &mut hot_seat(START, "e2e4");
    tap_square(state, square("e7"));
    let frame = draw(state);
    assert_eq!(draw(state), frame);
    let again = &mut hot_seat(START, "e2e4");
    tap_square(again, square("e7"));
    assert_eq!(draw(again), frame);
}

#[test]
fn duck_and_crow_avatars_render_in_watch_and_one_player_modes_without_overlap() {
    use engine_common::{ChessSettings, ChessStrengthRange, ChessStrengthStop};

    let watch_settings = ChessSettings {
        duck: ChessStrengthRange::new(ChessStrengthStop::Nodes10k, ChessStrengthStop::Nodes10k),
        crow: ChessStrengthRange::new(ChessStrengthStop::Nodes30k, ChessStrengthStop::Nodes30k),
        autostart_watch: true,
    };

    for view in VIEWS {
        // Watch (Duck vs Crow): both labels appear and everything fits cleanly.
        let watch = ChessScenario::init(
            ChessConfig {
                view,
                watch_settings,
                start_watch: true,
                ..ChessConfig::default()
            },
            crate::tests::SEED,
        );
        let frame = draw(&watch);
        let duck_label = text(&frame, "Duck 10k");
        let crow_label = text(&frame, "Crow 30k");
        let layout = watch.layout();
        let stage = layout
            .avatar_stage(false, Some(ActionKind::Menu))
            .expect("avatar stage fits on standard views");
        assert!(
            crate::layout::contains(stage, duck_label.position),
            "{view:?}: duck label {:?} outside stage {:?}",
            duck_label.position,
            stage
        );
        assert!(
            crate::layout::contains(stage, crow_label.position),
            "{view:?}: crow label {:?} outside stage {:?}",
            crow_label.position,
            stage
        );
        assert!(duck_label.position.x < crow_label.position.x);

        // 1-Player vs Black computer: Crow only.
        let vs_black = table(START, "", COMPUTER_PLAYS_BLACK, view);
        let frame = draw(&vs_black);
        text(&frame, "Crow Normal");
        assert!(
            texts(&frame)
                .iter()
                .all(|shown| !shown.text.starts_with("Duck"))
        );

        // 1-Player vs White computer: Duck only.
        let vs_white = table(
            START,
            "",
            Players {
                white: Player::Computer(Level::Hard),
                black: Player::Human,
            },
            view,
        );
        let frame = draw(&vs_white);
        text(&frame, "Duck Hard");
        assert!(
            texts(&frame)
                .iter()
                .all(|shown| !shown.text.starts_with("Crow"))
        );

        // 2-Player hot-seat: no bird avatars.
        let two_player = table(START, "", Players::HOT_SEAT, view);
        let frame = draw(&two_player);
        assert!(
            texts(&frame).iter().all(|shown| {
                !shown.text.starts_with("Duck") && !shown.text.starts_with("Crow")
            })
        );
    }
}
