use engine_chess::{Color, Square};
use engine_chess_board::Detail;
use engine_common::{RenderPoint, RenderRect};

use super::*;

/// The views the game must serve: the HyperPixel, the Picade, the
/// HyperPixel turned upright, a wide desktop window and a square one.
const VIEWS: [(f32, f32); 5] = [
    (800.0, 480.0),
    (1024.0, 768.0),
    (480.0, 800.0),
    (1280.0, 720.0),
    (600.0, 600.0),
];

fn square(name: &str) -> Square {
    Square::from_name(name).unwrap()
}

fn inside(inner: RenderRect, outer: RenderRect) -> bool {
    inner.min.x >= outer.min.x
        && inner.min.y >= outer.min.y
        && inner.max.x <= outer.max.x
        && inner.max.y <= outer.max.y
}

fn overlap(a: RenderRect, b: RenderRect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

fn whole(view: View) -> RenderRect {
    RenderRect {
        min: RenderPoint::new(0.0, 0.0),
        max: RenderPoint::new(view.width, view.height),
    }
}

#[test]
fn the_panel_stands_beside_the_board_in_landscape_and_below_it_otherwise() {
    let arrangement = |width, height| Layout::new(View::new(width, height)).arrangement();
    assert_eq!(arrangement(800.0, 480.0), Arrangement::Beside);
    assert_eq!(arrangement(1024.0, 768.0), Arrangement::Beside);
    assert_eq!(arrangement(1280.0, 720.0), Arrangement::Beside);
    assert_eq!(arrangement(480.0, 800.0), Arrangement::Below);
    assert_eq!(arrangement(600.0, 600.0), Arrangement::Below);
}

#[test]
fn everything_fits_in_the_view_without_overlapping() {
    for (width, height) in VIEWS {
        let view = View::new(width, height);
        let layout = Layout::new(view);
        let board = layout.board().expect("each view has room for a board");
        let mut areas = vec![("board", board.bounds()), ("status", layout.status())];
        for kind in ActionKind::ALL {
            areas.push(("action", layout.action(kind)));
        }
        for (name, area) in &areas {
            assert!(
                inside(*area, whole(view)),
                "{name} {area:?} in {width}x{height}"
            );
            assert!(area.width() > 0.0 && area.height() > 0.0);
        }
        for (index, (name, area)) in areas.iter().enumerate() {
            for (other, other_area) in &areas[index + 1..] {
                assert!(
                    !overlap(*area, *other_area),
                    "{name} and {other} overlap in {width}x{height}"
                );
            }
        }
        let dialog = layout.dialog();
        assert!(inside(dialog.frame, board.bounds()));
        for part in [dialog.question, dialog.resign, dialog.cancel] {
            assert!(inside(part, dialog.frame));
        }
        assert!(!overlap(dialog.resign, dialog.cancel));
        assert!(!overlap(dialog.question, dialog.resign));
    }
}

#[test]
fn the_clocks_stand_under_the_status_or_beside_its_words() {
    for (width, height) in VIEWS {
        let view = View::new(width, height);
        let layout = Layout::new(view);
        let text = layout.text_size();
        let status = layout.status();
        let name = format!("{width}x{height}");
        let (white, black) = (layout.clock(Color::White), layout.clock(Color::Black));
        // Black's clock stands over White's, as on the board.
        assert!(black.min.y > white.max.y, "{name}");
        let mut others = vec![layout.board().unwrap().bounds()];
        others.extend(ActionKind::ALL.map(|kind| layout.action(kind)));
        for color in [Color::White, Color::Black] {
            let clock = layout.clock(color);
            let pointer = layout.pointer(color);
            // Room for the widest time at the widest the client's font
            // draws its letters, as tall as its words.
            assert!(clock.width() > "0:09.9".len() as f32 * 0.6 * text, "{name}");
            assert!(clock.height() >= text, "{name}");
            assert!(pointer.max.x < clock.min.x, "{name}");
            assert!((centre(pointer).y - centre(clock).y).abs() < 0.01, "{name}");
            for area in [clock, pointer] {
                assert!(inside(area, whole(view)), "{name}");
                for other in &others {
                    assert!(!overlap(area, *other), "{name}");
                }
            }
            match layout.arrangement() {
                Arrangement::Beside => {
                    assert!(clock.max.y < status.min.y, "{name}");
                    assert!(pointer.min.x > status.min.x - 0.01, "{name}");
                    assert!(clock.max.x <= status.max.x, "{name}");
                }
                // At the right of the status's first two lines, clear of
                // their longest words.
                Arrangement::Below => {
                    assert!(inside(clock, status), "{name}");
                    let words = crate::screen::LONGEST_LINE as f32 * 0.6 * text;
                    assert!(pointer.min.x > status.min.x + words, "{name}");
                    assert!(clock.min.y > status.max.y - 2.0 * LINE * text, "{name}");
                }
            }
        }
    }
}

#[test]
fn a_card_of_the_menu_stands_over_the_board_and_in_the_view() {
    for (width, height) in VIEWS {
        let view = View::new(width, height);
        let layout = Layout::new(view);
        let board = layout.board().unwrap().bounds();
        let button = layout.action(ActionKind::Resign).height();
        for rows in 1..=6 {
            let card = layout.card(1, rows);
            let name = format!("{rows} rows in {width}x{height}");
            assert!(inside(card.frame, whole(view)), "{name}");
            // As wide as the dialog, over the middle of the board.
            assert!(card.frame.min.x > board.min.x && card.frame.max.x < board.max.x);
            assert!(
                (centre(card.frame).x - centre(board).x).abs() < 0.01,
                "{name}"
            );
            assert!(inside(card.lines, card.frame), "{name}");
            assert_eq!(card.rows.len(), rows);
            for (index, row) in card.rows.iter().enumerate() {
                assert!(inside(*row, card.frame), "{name}");
                assert!((row.height() - button).abs() < 0.01, "{name}");
                assert!(!overlap(*row, card.lines), "{name}");
                assert_eq!(card.row_at(centre(*row)), Some(index), "{name}");
                // Each row stands below the one before.
                if let Some(above) = index.checked_sub(1).map(|above| card.rows[above]) {
                    assert!(row.max.y < above.min.y, "{name}");
                }
            }
            assert_eq!(card.row_at(centre(card.lines)), None, "{name}");
        }
    }
    // A view too short for rows as tall as buttons gets shorter rows, and
    // the card stays in it.
    let view = View::new(800.0, 200.0);
    let layout = Layout::new(view);
    let card = layout.card(1, 5);
    assert!(inside(card.frame, whole(view)));
    assert!(card.rows[0].height() < layout.action(ActionKind::Resign).height());
    assert!(card.rows[0].height() > 0.0);
}

#[test]
fn the_board_takes_most_of_the_view_with_full_pieces() {
    for (width, height) in VIEWS {
        let layout = Layout::new(View::new(width, height));
        let board = layout.board().unwrap();
        assert_eq!(board.detail(), Detail::Full, "{width}x{height}");
        // A square window shares its height between the board and the
        // panel below it. Every other view gives the board nearly all of
        // its shorter side.
        let share = if width == height { 0.6 } else { 0.85 };
        let side = board.bounds().width();
        assert!(
            side >= share * width.min(height),
            "a side of {side} in {width}x{height}"
        );
    }
}

#[test]
fn buttons_and_text_keep_usable_sizes() {
    for (width, height) in VIEWS {
        let layout = Layout::new(View::new(width, height));
        let short = width.min(height);
        assert!(layout.text_size() >= 16.0);
        for kind in ActionKind::ALL {
            let area = layout.action(kind);
            // At least a tenth of the shorter side high, and as wide as a
            // label of about ten letters.
            assert!(area.height() >= 0.1 * short, "{kind:?} in {width}x{height}");
            assert!(area.width() >= 5.0 * layout.text_size());
        }
        let dialog = layout.dialog();
        for area in [dialog.resign, dialog.cancel] {
            assert!(area.height() >= 0.1 * short);
            assert!(area.width() >= 5.0 * layout.text_size());
        }
    }
}

#[test]
fn every_square_and_button_is_found_under_its_middle() {
    for (width, height) in VIEWS {
        let layout = Layout::new(View::new(width, height));
        let board = layout.board().unwrap();
        for file in 0..8 {
            for rank in 0..8 {
                let square = Square::new(file, rank).unwrap();
                let middle = centre(board.square_rect(square));
                assert_eq!(layout.square_at(middle), Some(square));
                assert_eq!(layout.action_at(middle), None);
            }
        }
        for kind in ActionKind::ALL {
            let middle = centre(layout.action(kind));
            assert_eq!(layout.action_at(middle), Some(kind));
            assert_eq!(layout.square_at(middle), None);
        }
        let dialog = layout.dialog();
        for button in [DialogButton::Resign, DialogButton::Cancel] {
            assert_eq!(
                layout.dialog_button_at(centre(dialog.button(button))),
                Some(button)
            );
        }
        assert_eq!(layout.dialog_button_at(centre(dialog.question)), None);
    }
}

#[test]
fn white_sits_at_the_bottom_and_the_cursor_steps_as_the_screen_shows() {
    let layout = Layout::new(View::default());
    let board = layout.board().unwrap();
    assert!(board.square_rect(square("e1")).min.y < board.square_rect(square("e8")).min.y);
    assert!(board.square_rect(square("a4")).min.x < board.square_rect(square("h4")).min.x);
    let step = |name, toward| layout.neighbour(square(name), toward);
    assert_eq!(step("e4", Toward::Up), Some(square("e5")));
    assert_eq!(step("e4", Toward::Down), Some(square("e3")));
    assert_eq!(step("e4", Toward::Left), Some(square("d4")));
    assert_eq!(step("e4", Toward::Right), Some(square("f4")));
    assert_eq!(step("h4", Toward::Right), None);
    assert_eq!(step("a1", Toward::Left), None);
    assert_eq!(step("a1", Toward::Down), None);
    assert_eq!(step("c8", Toward::Up), None);
}

#[test]
fn the_panel_lies_the_way_the_cursor_leaves_the_board_for_it() {
    let beside = Layout::new(View::new(800.0, 480.0));
    assert_eq!(beside.toward_panel(), Toward::Right);
    assert_eq!(beside.along_panel(), Toward::Down);
    let claim = beside.action(ActionKind::ClaimDraw);
    let resign = beside.action(ActionKind::Resign);
    assert!(claim.min.x > beside.board().unwrap().bounds().max.x);
    assert!(
        claim.min.y > resign.max.y,
        "the first action is the highest"
    );

    let below = Layout::new(View::new(480.0, 800.0));
    assert_eq!(below.toward_panel(), Toward::Down);
    assert_eq!(below.along_panel(), Toward::Right);
    let claim = below.action(ActionKind::ClaimDraw);
    let resign = below.action(ActionKind::Resign);
    assert!(claim.max.y < below.board().unwrap().bounds().min.y);
    assert!(
        claim.max.x < resign.min.x,
        "the first action is the leftmost"
    );
}

#[test]
fn a_promotion_is_offered_down_its_file_toward_the_middle() {
    let names = |to| promotion_squares(square(to)).map(|square| square.to_string());
    assert_eq!(names("e8"), ["e8", "e7", "e6", "e5"]);
    assert_eq!(names("a1"), ["a1", "a2", "a3", "a4"]);
    let layout = Layout::new(View::default());
    assert_eq!(layout.along_promotions(square("e8")), Some(Toward::Down));
    assert_eq!(layout.along_promotions(square("a1")), Some(Toward::Up));
}

#[test]
fn a_view_without_room_for_a_board_says_so_and_finds_no_squares() {
    let layout = Layout::new(View::new(60.0, 40.0));
    assert!(layout.board().is_none());
    assert!(layout.too_small().is_some());
    assert_eq!(layout.square_at(RenderPoint::new(20.0, 20.0)), None);
    assert_eq!(layout.neighbour(square("e4"), Toward::Up), None);
}

#[test]
fn a_view_that_is_not_a_size_is_laid_out_as_the_default() {
    for (width, height) in [
        (0.0, 480.0),
        (-800.0, 480.0),
        (f32::NAN, 480.0),
        (800.0, f32::INFINITY),
    ] {
        assert_eq!(
            Layout::new(View::new(width, height)),
            Layout::new(View::default())
        );
    }
}
