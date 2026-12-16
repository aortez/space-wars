//! What the screen shows: the board with the cursor on it, the panel of
//! status and actions, a timed game's clocks, and any choice open over the
//! board, or else the board alone with the menu's page over it. Drawing only
//! reads the state, so the same state always gives the same frame, whichever
//! renderer draws it.
//!
//! The client draws text in pixels over every shape, so no shape here can
//! cover text. Text goes only where nothing is drawn over it.

use std::time::Duration;

use engine_chess::{Color, DrawReason, Outcome, Piece, Square};
use engine_chess_board::birds::{Bird, CrowPose, DuckPose, draw_crow, draw_duck};
use engine_chess_board::{Board, FRAME_COLOR, draw_piece};
use engine_common::{
    Camera2, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive, RenderRect,
    RenderText, TextAnchor,
};

use crate::controls::{Focus, Modal, Notice};
use crate::layout::{ActionKind, DialogButton, LINE, Layout, centre, promotion_squares};
use crate::menu::{Menu, Mode, Page, Replaced, Row, Saved, Setup};
use crate::{ChessState, Level, PROMOTIONS, Player, RESULT_HOLD};

/// The layers, from the bottom: the background, the board, the marks over it
/// and the panel, the veil over the board while a choice or the menu is
/// open, and the choice or the menu's card.
const BACKGROUND_LAYER: i32 = -1;
const BOARD_LAYER: i32 = 0;
const MARK_LAYER: i32 = 1;
const VEIL_LAYER: i32 = 2;
const CHOICE_LAYER: i32 = 3;

const BACKGROUND: RenderColor = RenderColor::rgb(0.08, 0.09, 0.11);
/// The turn or the result, and the labels of buttons.
const TEXT: RenderColor = RenderColor::rgb(0.95, 0.95, 0.92);
/// What explains the turn or the result, or what to do next.
const SOFT_TEXT: RenderColor = RenderColor::rgb(0.72, 0.75, 0.80);
/// Why something asked for was not done.
const NOTICE_TEXT: RenderColor = RenderColor::rgb(1.00, 0.72, 0.30);
const BUTTON: RenderColor = RenderColor::rgb(0.22, 0.25, 0.31);
/// The draw claim's button while the player chooses the move to claim with.
const BUTTON_ON: RenderColor = RenderColor::rgb(0.19, 0.43, 0.26);
/// The dialog's button that resigns.
const BUTTON_GRAVE: RenderColor = RenderColor::rgb(0.55, 0.17, 0.14);
const DIALOG: RenderColor = RenderColor::rgb(0.14, 0.15, 0.18);
/// The grounds of White's clock and of Black's, which hold the time in the
/// other's colour.
const WHITE_CLOCK: RenderColor = RenderColor::rgb(0.92, 0.92, 0.89);
const BLACK_CLOCK: RenderColor = RenderColor::rgb(0.02, 0.02, 0.03);
/// The edge of the dialog, of the pieces offered to a promoting pawn and of
/// the clocks.
const EDGE: RenderColor = RenderColor::rgb(0.55, 0.58, 0.64);
/// The ground of the piece chosen among those offered to a promoting pawn.
/// The others stand on the board's light colour, as on its light squares.
const OFFER_CHOSEN: RenderColor = RenderColor::rgb(0.70, 0.86, 0.98);
pub const CURSOR: RenderColor = RenderColor::rgb(0.25, 0.70, 1.00);
/// Active turn highlight on a bird's perch, matching `engine_chess_board`.
const TURN_ACCENT: RenderColor = RenderColor::rgb(0.96, 0.72, 0.22);
/// Subtle highlight line along the top of the birds' wooden perch.
const PERCH_EDGE: RenderColor = RenderColor::rgb(0.42, 0.31, 0.21);
/// Darkens the board while a choice or the menu is open over it.
const VEIL: RenderColor = RenderColor::rgba(0.0, 0.0, 0.0, 0.5);

/// The width of the cursor's ring, as a share of a square's side, and the
/// least width, in pixels.
const RING: f32 = 0.08;
const LEAST_RING: f32 = 2.0;

/// The arrows at the ends of a row of the menu that holds a choice: half
/// their height, and how far in from the row's ends they stand, in text
/// sizes.
const ARROW: f32 = 0.35;
const ARROW_INSET: f32 = 0.6;

/// The most letters in a line of status, which the narrowest panel holds in
/// the client's font.
pub const LONGEST_LINE: usize = 15;

/// How a line of status reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The turn or the result.
    Plain,
    /// What explains it, or what to do next.
    Soft,
    /// Why something asked for was not done.
    Notice,
}

/// A line of status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: &'static str,
    pub tone: Tone,
}

impl Line {
    const fn plain(text: &'static str) -> Self {
        Self {
            text,
            tone: Tone::Plain,
        }
    }

    const fn soft(text: &'static str) -> Self {
        Self {
            text,
            tone: Tone::Soft,
        }
    }

    const fn notice(text: &'static str) -> Self {
        Self {
            text,
            tone: Tone::Notice,
        }
    }

    const fn color(self) -> RenderColor {
        match self.tone {
            Tone::Plain => TEXT,
            Tone::Soft => SOFT_TEXT,
            Tone::Notice => NOTICE_TEXT,
        }
    }
}

/// What the status says while two computers show the result of their game:
/// the whole seconds left before their next, from one up.
const NEXT_GAME: [&str; 10] = [
    "Next game in 1",
    "Next game in 2",
    "Next game in 3",
    "Next game in 4",
    "Next game in 5",
    "Next game in 6",
    "Next game in 7",
    "Next game in 8",
    "Next game in 9",
    "Next game in 10",
];

// Each whole second of the result's time has its line.
const _: () = assert!(RESULT_HOLD.as_secs() as usize == NEXT_GAME.len());
const _: () = assert!(RESULT_HOLD.subsec_nanos() == 0);

/// When the next game between two computers begins, `left` from now.
pub fn next_game(left: Duration) -> &'static str {
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    NEXT_GAME[(seconds as usize).clamp(1, NEXT_GAME.len()) - 1]
}

/// The most that a clock shows, so that its time always fits: 999 minutes
/// and 59 seconds. Only a game of some 6,000 moves could give a player more.
const LONGEST_SHOWN: Duration = Duration::from_secs(999 * 60 + 59);

/// What a clock shows for the time `left`: minutes and seconds, as `4:59`,
/// and under ten seconds tenths too, as `0:09.5`. It never shows more time
/// than is left.
pub fn clock(left: Duration) -> String {
    let left = left.min(LONGEST_SHOWN);
    let seconds = left.as_secs();
    if seconds < 10 {
        let tenths = left.subsec_millis() / 100;
        format!("0:0{seconds}.{tenths}")
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// The lines of status: the turn or the result, what explains it, and a
/// notice, what to do next, when two computers play again, or that the
/// kept game is not saved. The screen shows those there are from the top,
/// one under another.
pub fn status(state: &ChessState) -> [Option<Line>; 3] {
    let game = state.game();
    let controls = state.controls();
    let notice = controls
        .notice()
        .map(|notice| Line::notice(notice_text(notice, controls.claiming())));
    // A game not saved stays so until a write succeeds, so it waits for the
    // line while anything about this moment needs it.
    let unsaved = state
        .station_note()
        .or_else(|| {
            state
                .menu()
                .stations()
                .incoming
                .is_some()
                .then_some("Invite in Menu")
        })
        .map(Line::soft)
        .or_else(|| (state.is_kept() && state.unsaved()).then_some(Line::notice("Not saved")));
    if let Some(outcome) = game.outcome() {
        let (result, how) = match outcome {
            Outcome::Checkmate { winner } => (wins(winner), "Checkmate"),
            Outcome::Resignation { winner } => (wins(winner), resigned(winner.opposite())),
            Outcome::Timeout { winner } => (wins(winner), out_of_time(winner.opposite())),
            Outcome::Draw(reason) => ("Draw", drawn_by(reason)),
        };
        let next = state.next_game_in().map(|left| Line::soft(next_game(left)));
        return [
            Some(Line::plain(result)),
            Some(Line::soft(how)),
            notice.or(next).or(unsaved),
        ];
    }
    let position = game.position();
    let mover = position.side_to_move();
    let why = if controls.claiming() {
        Some("Claiming a draw")
    } else if position.is_check() {
        Some("Check")
    } else if state.players().of(mover) != Player::Human {
        Some(match state.birds().of(mover).map(|slot| slot.bird) {
            Some(Bird::Duck) => "Duck's turn",
            Some(Bird::Crow) => "Crow's turn",
            None => "Computer's turn",
        })
    } else {
        None
    };
    let next = match controls.modal() {
        Some(Modal::Promotion { .. }) => Some("Pick a piece"),
        _ if controls.claiming() => Some("Pick the move"),
        _ => None,
    };
    [
        Some(Line::plain(to_move(mover))),
        why.map(Line::soft),
        notice.or(next.map(Line::soft)).or(unsaved),
    ]
}

/// The label of an action's button.
pub fn label(kind: ActionKind, claiming: bool) -> &'static str {
    match kind {
        ActionKind::ClaimDraw if claiming => "Cancel claim",
        ActionKind::ClaimDraw => "Claim draw",
        ActionKind::Resign => "Resign",
        ActionKind::Menu => "Menu",
    }
}

/// The label of a button of the dialog that asks before a player resigns.
pub fn dialog_label(button: DialogButton) -> &'static str {
    match button {
        DialogButton::Resign => "Resign",
        DialogButton::Cancel => "Cancel",
    }
}

/// The title of a page of the menu.
pub fn title(page: Page) -> &'static str {
    match page {
        Page::Entry => "Chess",
        Page::Station => "Play a station",
        Page::Invitation => "Chess invitation",
        Page::SavedStation => "Station Game",
        Page::ReplaceStation => "Replace station game?",
        Page::NewGame => "New Game",
        Page::Watch => "Watch Duck vs Crow",
        Page::Replace => "Replace saved game?",
    }
}

/// The lines at the top of a page of the menu: its title, and on the
/// question before a new game replaces the saved one, why it asks.
pub fn page_lines(page: Page, saved: Saved) -> Vec<&'static str> {
    let mut lines = vec![title(page)];
    if page == Page::Replace {
        lines.push(match saved.replaces {
            Some(Replaced::Unreadable) => "It cannot be read.",
            Some(Replaced::Unfinished) | None => "It is not finished.",
        });
    }
    lines
}

/// What a row of the menu says, with the choice it holds.
pub fn row_label(row: Row, setup: Setup) -> String {
    match row {
        Row::StationNew => "Play a station".into(),
        Row::StationGame => "Station Game".into(),
        Row::Opponent => "Opponent".into(),
        Row::StationPlayer => "My player".into(),
        Row::Invite => "Invite".into(),
        Row::Invitation => "Chess invitation".into(),
        Row::Accept => "Accept".into(),
        Row::Decline => "Decline".into(),
        Row::CancelInvite => "Cancel invitation".into(),
        Row::ResumeStation => "Resume".into(),
        Row::CloseStation => "Leave board".into(),
        Row::RetryStation => "Retry saving".into(),
        Row::Continue => "Continue Game".into(),
        Row::NewGame => "New Game".into(),
        Row::Watch => "Watch Duck vs Crow".into(),
        Row::BackToGame => "Back to game".into(),
        Row::Mode => match setup.mode {
            Mode::OnePlayer => "One player",
            Mode::TwoPlayers => "Two players",
        }
        .into(),
        Row::Side => match setup.side {
            Color::White => "Play as White",
            Color::Black => "Play as Black",
        }
        .into(),
        Row::Level => format!("Computer: {}", level_name(setup.level)),
        Row::Time => match setup.time {
            None => "Time: Off".into(),
            Some(control) => format!(
                "Time: {}m + {}s",
                control.base.as_secs() / 60,
                control.increment.as_secs()
            ),
        },
        Row::DuckMin => format!("Duck min: {}", setup.duck.min.label()),
        Row::DuckMax => format!("Duck max: {}", setup.duck.max.label()),
        Row::CrowMin => format!("Crow min: {}", setup.crow.min.label()),
        Row::CrowMax => format!("Crow max: {}", setup.crow.max.label()),
        Row::Start => "Start".into(),
        Row::Replace => "Replace".into(),
        Row::Retry => "Retry saving".into(),
        Row::Back => "Back".into(),
    }
}

fn player_name(player: Player) -> &'static str {
    match player {
        Player::Human => "Human",
        Player::Computer(level) => level_name(level),
    }
}

pub fn menu_label(row: Row, menu: &Menu) -> String {
    let net = menu.stations();
    match row {
        Row::Opponent => net.peers.get(menu.opponent).cloned().unwrap_or_default(),
        Row::StationPlayer => match menu.station_player {
            Player::Human => "Human".into(),
            Player::Computer(level) => format!("Computer · {}", level_name(level)),
        },
        Row::ResumeStation if net.apart && !net.active => "Open board".into(),
        Row::ResumeStation if net.active => "Reconnect".into(),
        Row::Back if net.accepting => "Starting…".into(),
        _ => row_label(row, menu.setup()),
    }
}

pub fn headings(page: Page, menu: &Menu) -> Vec<String> {
    let net = menu.stations();
    let mut lines: Vec<String> = page_lines(page, menu.saved())
        .into_iter()
        .map(str::to_owned)
        .collect();
    let saved = || {
        net.saved
            .as_ref()
            .map(|game| game.opponent.clone())
            .unwrap_or("Unreadable save".into())
    };
    match page {
        Page::Entry => {
            if let Some(error) = &net.error {
                lines.push(error.clone());
            } else if let Some((_, name)) = &net.sent {
                lines.push(format!("Waiting for {name}"));
            } else if net.active {
                lines.push(saved());
            }
        }
        Page::Invitation => {
            if let Some((_, name, side, time, player)) = &net.incoming {
                lines.push(format!("{} · {}", name, player_name(*player)));
                let time = time
                    .control()
                    .map(|t| format!("{}+{}", t.base.as_secs() / 60, t.increment.as_secs()))
                    .unwrap_or("Off".into());
                lines.push(format!("You play {:?} · {}", side.opposite(), time));
            }
        }
        Page::ReplaceStation => lines.push(saved()),
        Page::SavedStation => {
            if let Some(game) = &net.saved {
                let link = if net.apart { "Apart" } else { "Joined" };
                lines.push(format!("{} · {link}", game.opponent));
                let turn = match game.turn {
                    Some(Color::White) => "White to move",
                    Some(Color::Black) => "Black to move",
                    None => "Finished",
                };
                lines.push(format!("You play {:?} · {turn}", game.local));
            }
        }
        _ => {}
    }
    lines
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Easy => "Easy",
        Level::Normal => "Normal",
        Level::Hard => "Hard",
    }
}

/// The two lines of the question that the dialog asks before `player`
/// resigns.
pub fn question(player: Color) -> [&'static str; 2] {
    match player {
        Color::White => ["Resign as White?", "Black wins."],
        Color::Black => ["Resign as Black?", "White wins."],
    }
}

fn to_move(color: Color) -> &'static str {
    match color {
        Color::White => "White to move",
        Color::Black => "Black to move",
    }
}

fn wins(color: Color) -> &'static str {
    match color {
        Color::White => "White wins",
        Color::Black => "Black wins",
    }
}

fn resigned(color: Color) -> &'static str {
    match color {
        Color::White => "White resigned",
        Color::Black => "Black resigned",
    }
}

fn out_of_time(color: Color) -> &'static str {
    match color {
        Color::White => "White timed out",
        Color::Black => "Black timed out",
    }
}

fn drawn_by(reason: DrawReason) -> &'static str {
    match reason {
        DrawReason::Stalemate => "Stalemate",
        DrawReason::DeadPosition => "Too few pieces",
        DrawReason::FivefoldRepetition => "Repetition",
        DrawReason::SeventyFiveMoves => "75-move rule",
        DrawReason::ThreefoldClaim => "Threefold claim",
        DrawReason::FiftyMoveClaim => "50-move claim",
        DrawReason::TimeoutVsInsufficientMaterial => "Too few to mate",
    }
}

fn notice_text(notice: Notice, claiming: bool) -> &'static str {
    match notice {
        Notice::GameOver => "Game is over",
        Notice::ComputerToMove => "Not your turn",
        Notice::NotYourPiece => "Not your piece",
        Notice::NoMoves if claiming => "No claim moves",
        Notice::NoMoves => "No legal moves",
        Notice::IllegalMove => "Can't go there",
    }
}

/// Draws the screen into a frame whose camera shows the whole view.
pub fn frame(state: &ChessState) -> RenderFrame {
    let layout = state.layout();
    let view = layout.view();
    let whole = RenderRect {
        min: RenderPoint::new(0.0, 0.0),
        max: RenderPoint::new(view.width, view.height),
    };
    let mut painter = Painter {
        frame: RenderFrame::new(Camera2::new(centre(whole), view.height)),
        text_size: layout.text_size(),
    };
    painter.fill(BACKGROUND_LAYER, whole, BACKGROUND);
    let Some(board) = layout.board() else {
        painter.text(centre(whole), "Window too small", TEXT, TextAnchor::Center);
        return painter.frame;
    };
    engine_chess_board::draw(
        &mut painter.frame,
        BOARD_LAYER,
        &board,
        &state.presentation(),
    );
    let ring = (board.square_side() * RING).max(LEAST_RING);
    if let Some(page) = state.menu().page() {
        painter.fill(VEIL_LAYER, board.bounds(), VEIL);
        menu(&mut painter, layout, state.menu(), page, ring);
        return painter.frame;
    }
    let controls = state.controls();
    let panel = layout.status();
    let line = LINE * layout.text_size();
    for (index, shown) in status(state).into_iter().flatten().enumerate() {
        let top = panel.max.y - index as f32 * line;
        let at = RenderPoint::new(panel.min.x, top);
        painter.text(at, shown.text, shown.color(), TextAnchor::TopLeft);
    }
    if let Some(clocks) = state.clocks() {
        let edge = (ring / 2.0).max(1.0);
        for color in [Color::White, Color::Black] {
            let area = layout.clock(color);
            let (ground, words) = match color {
                Color::White => (WHITE_CLOCK, BACKGROUND),
                Color::Black => (BLACK_CLOCK, TEXT),
            };
            painter.fill(MARK_LAYER, expand(area, edge), EDGE);
            painter.fill(MARK_LAYER, area, ground);
            let shown = clock(clocks.left(color));
            painter.text(centre(area), &shown, words, TextAnchor::Center);
        }
        if let Some(color) = state.running() {
            painter.pointer(MARK_LAYER, layout.pointer(color), TEXT);
        }
    }
    if !state.birds().is_empty()
        && let Some(stage) =
            layout.avatar_stage(state.clocks().is_some(), controls.offers().kinds().next())
    {
        draw_birds(&mut painter, state, stage);
    }
    for kind in controls.offers().kinds() {
        let on = kind == ActionKind::ClaimDraw && controls.claiming();
        let color = if on { BUTTON_ON } else { BUTTON };
        painter.button(
            MARK_LAYER,
            layout.action(kind),
            label(kind, controls.claiming()),
            color,
        );
    }
    let Some(modal) = controls.modal() else {
        match controls.focus() {
            Focus::Board => {
                let square = board.square_rect(controls.cursor());
                painter.ring_inside(MARK_LAYER, square, ring, CURSOR);
            }
            Focus::Action(kind) => {
                painter.ring_around(MARK_LAYER, layout.action(kind), ring, CURSOR);
            }
        }
        return painter.frame;
    };
    painter.fill(VEIL_LAYER, board.bounds(), VEIL);
    match modal {
        Modal::Promotion { to, choice, .. } => {
            let color = state.game().position().side_to_move();
            promotion(&mut painter, &board, to, choice, color, ring);
        }
        Modal::Resign { player, choice } => {
            let dialog = layout.dialog();
            let edge = (ring / 2.0).max(1.0);
            painter.fill(CHOICE_LAYER, expand(dialog.frame, edge), EDGE);
            painter.fill(CHOICE_LAYER, dialog.frame, DIALOG);
            let question_area = dialog.question;
            let middle = centre(question_area).x;
            for (index, (text, color)) in question(player)
                .into_iter()
                .zip([TEXT, SOFT_TEXT])
                .enumerate()
            {
                let y = question_area.max.y - (index as f32 + 0.5) * line;
                painter.text(RenderPoint::new(middle, y), text, color, TextAnchor::Center);
            }
            for (button, color) in DialogButton::ALL.into_iter().zip([BUTTON_GRAVE, BUTTON]) {
                let area = dialog.button(button);
                painter.button(CHOICE_LAYER, area, dialog_label(button), color);
            }
            painter.ring_around(CHOICE_LAYER, dialog.button(choice), ring, CURSOR);
        }
    }
    painter.frame
}

/// Draws the Duck and/or Crow avatars standing on a wooden perch inside
/// `stage`, with piece-color badges, strength labels, and a turn indicator.
fn draw_birds(painter: &mut Painter, state: &ChessState, stage: RenderRect) {
    let slots = state.birds().slots();
    if slots.is_empty() {
        return;
    }
    let count = slots.len();
    let slot_width = stage.width() / count as f32;
    let label_size = (painter.text_size * 0.78).clamp(11.0, 16.0);
    let label_band = label_size * 1.45;
    let perch_h = (stage.height() * 0.045).clamp(4.0, 7.0);
    let headroom = 1.32; // room above upright head for hops and crow wing
    let max_h_from_stage = ((stage.height() - label_band - perch_h) / headroom).max(0.0);
    let max_h_from_width = if count == 2 {
        slot_width * 0.50
    } else {
        slot_width * 0.42
    };
    let bird_h = max_h_from_stage.min(max_h_from_width).min(78.0);
    if bird_h < 18.0 {
        return;
    }
    let content_h = label_band + perch_h + bird_h * headroom;
    let base_y = stage.min.y + ((stage.height() - content_h) * 0.5).max(0.0);
    let perch_min_y = base_y + label_band;
    let perch_max_y = perch_min_y + perch_h;

    // Warm wooden perch plank matching the board's frame.
    let perch = RenderRect {
        min: RenderPoint::new(stage.min.x, perch_min_y),
        max: RenderPoint::new(stage.max.x, perch_max_y),
    };
    painter.fill(MARK_LAYER, perch, FRAME_COLOR);
    painter.fill(
        MARK_LAYER,
        RenderRect {
            min: RenderPoint::new(stage.min.x, perch_max_y - 1.5),
            max: RenderPoint::new(stage.max.x, perch_max_y),
        },
        PERCH_EDGE,
    );

    let outcome = state.game().outcome();
    let side_to_move = state.game().position().side_to_move();
    let saved_text_size = painter.text_size;

    for (index, slot) in slots.iter().enumerate() {
        let slot_left = stage.min.x + index as f32 * slot_width;
        let center_x = slot_left + slot_width * 0.5;
        let facing_right = if count == 2 {
            // Duck (left) faces right toward Crow; Crow (right) faces left.
            index == 0
        } else {
            // Single computer opponent faces left toward the board.
            false
        };
        let active_turn = outcome.is_none() && side_to_move == slot.color;
        let winner = outcome.and_then(crate::birds::outcome_winner) == Some(slot.color);

        // Subtle golden turn/winner highlight strip on the perch under this bird.
        if active_turn || winner {
            let pad = (slot_width * 0.08).min(8.0);
            painter.fill(
                MARK_LAYER,
                RenderRect {
                    min: RenderPoint::new(slot_left + pad, perch_max_y - 2.5),
                    max: RenderPoint::new(slot_left + slot_width - pad, perch_max_y),
                },
                TURN_ACCENT,
            );
        }

        let foot = RenderPoint::new(center_x, perch_max_y);
        match slot.bird {
            Bird::Duck => draw_duck(
                &mut painter.frame,
                MARK_LAYER,
                &DuckPose {
                    foot,
                    height: bird_h * 0.92,
                    facing_right,
                    lean: slot.lean,
                    hop: slot.hop,
                },
            ),
            Bird::Crow => draw_crow(
                &mut painter.frame,
                MARK_LAYER,
                &CrowPose {
                    foot,
                    height: bird_h,
                    facing_right,
                    pecking: slot.pecking,
                    wing: slot.wing,
                    lean: slot.lean,
                    hop: slot.hop,
                },
            ),
        }

        // Piece-color pip + bird name/strength label below the perch.
        let label = slot.label();
        let pip_size = (label_size * 0.68).clamp(7.0, 11.0);
        let pip_gap = 5.0;
        let max_text_w = (slot_width - pip_size - pip_gap - 6.0).max(20.0);
        let fitted = label_size.min(max_text_w / (0.62 * label.chars().count().max(1) as f32));
        let text_w = label.chars().count() as f32 * 0.58 * fitted;
        let total_w = pip_size + pip_gap + text_w;
        let start_x = center_x - total_w * 0.5;
        let row_y = base_y + label_band * 0.48;

        let pip_rect = RenderRect {
            min: RenderPoint::new(start_x, row_y - pip_size * 0.5),
            max: RenderPoint::new(start_x + pip_size, row_y + pip_size * 0.5),
        };
        let pip_color = match slot.color {
            Color::White => WHITE_CLOCK,
            Color::Black => BLACK_CLOCK,
        };
        painter.fill(MARK_LAYER, expand(pip_rect, 1.0), EDGE);
        painter.fill(MARK_LAYER, pip_rect, pip_color);

        painter.text_size = fitted;
        let label_color = if active_turn || winner {
            TEXT
        } else {
            SOFT_TEXT
        };
        painter.text(
            RenderPoint::new(start_x + pip_size + pip_gap + text_w * 0.5, row_y),
            &label,
            label_color,
            TextAnchor::Center,
        );
    }
    painter.text_size = saved_text_size;
}

/// The menu's page on its card: the title, then the rows, with the cursor's
/// ring around the row it is on.
fn menu(painter: &mut Painter, layout: &Layout, menu: &Menu, page: Page, ring: f32) {
    let card = menu.card(layout);
    let edge = (ring / 2.0).max(1.0);
    painter.fill(CHOICE_LAYER, expand(card.frame, edge), EDGE);
    painter.fill(CHOICE_LAYER, card.frame, DIALOG);
    let line = LINE * layout.text_size();
    let normal = painter.text_size;
    let fit = |text: &str| {
        normal.min((card.frame.width() - normal * 2.) / (0.65 * text.chars().count() as f32))
    };
    for (index, text) in headings(page, menu).into_iter().enumerate() {
        painter.text_size = fit(&text);
        let y = card.lines.max.y - (index as f32 + 0.5) * line;
        let color = if index == 0 { TEXT } else { SOFT_TEXT };
        painter.text(
            RenderPoint::new(centre(card.lines).x, y),
            &text,
            color,
            TextAnchor::Center,
        );
    }
    for (row, area) in menu.rows().into_iter().zip(card.rows) {
        let label = menu_label(row, menu);
        painter.text_size = fit(&label);
        painter.button(CHOICE_LAYER, area, &label, BUTTON);
        painter.text_size = normal;
        if row.is_choice() {
            painter.arrows(CHOICE_LAYER, area, SOFT_TEXT);
        }
        if row == menu.focus() {
            painter.ring_around(CHOICE_LAYER, area, ring, CURSOR);
        }
    }
}

/// The pieces a pawn promoting on `to` may become, on their squares down
/// the file, with the one chosen marked.
fn promotion(
    painter: &mut Painter,
    board: &Board,
    to: Square,
    choice: usize,
    color: Color,
    ring: f32,
) {
    let squares = promotion_squares(to);
    let areas = squares.map(|square| board.square_rect(square));
    let span = areas.into_iter().fold(areas[0], |span, area| RenderRect {
        min: RenderPoint::new(span.min.x.min(area.min.x), span.min.y.min(area.min.y)),
        max: RenderPoint::new(span.max.x.max(area.max.x), span.max.y.max(area.max.y)),
    });
    painter.fill(CHOICE_LAYER, expand(span, ring / 2.0), EDGE);
    painter.fill(CHOICE_LAYER, span, engine_chess_board::LIGHT_SQUARE);
    let chosen = areas[choice.min(areas.len() - 1)];
    painter.fill(CHOICE_LAYER, chosen, OFFER_CHOSEN);
    for (square, kind) in squares.into_iter().zip(PROMOTIONS) {
        let piece = Piece { color, kind };
        draw_piece(&mut painter.frame, CHOICE_LAYER, board, piece, square);
    }
    painter.ring_inside(CHOICE_LAYER, chosen, ring, CURSOR);
}

/// `area` grown by `by` on every side.
fn expand(area: RenderRect, by: f32) -> RenderRect {
    RenderRect {
        min: RenderPoint::new(area.min.x - by, area.min.y - by),
        max: RenderPoint::new(area.max.x + by, area.max.y + by),
    }
}

struct Painter {
    frame: RenderFrame,
    text_size: f32,
}

impl Painter {
    fn fill(&mut self, z: i32, area: RenderRect, color: RenderColor) {
        let RenderRect { min, max } = area;
        let points = vec![
            min,
            RenderPoint::new(max.x, min.y),
            max,
            RenderPoint::new(min.x, max.y),
        ];
        self.shape(z, points, color);
    }

    /// A shape filled in, with its corners counterclockwise.
    fn shape(&mut self, z: i32, points: Vec<RenderPoint>, color: RenderColor) {
        self.frame.push_primitive(
            z,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
        );
    }

    /// Two small arrows just inside the ends of `area`, pointing out, that
    /// say Left and Right change what it holds.
    fn arrows(&mut self, z: i32, area: RenderRect, color: RenderColor) {
        let y = centre(area).y;
        let half = ARROW * self.text_size;
        let left = area.min.x + ARROW_INSET * self.text_size;
        let right = area.max.x - ARROW_INSET * self.text_size;
        let point = RenderPoint::new;
        self.shape(
            z,
            vec![
                point(left, y),
                point(left + half, y - half),
                point(left + half, y + half),
            ],
            color,
        );
        self.shape(
            z,
            vec![
                point(right, y),
                point(right - half, y + half),
                point(right - half, y - half),
            ],
            color,
        );
    }

    /// A triangle that fills the height of `area` and points right, at
    /// what stands to its right.
    fn pointer(&mut self, z: i32, area: RenderRect, color: RenderColor) {
        let RenderRect { min, max } = area;
        let tip = RenderPoint::new(max.x, centre(area).y);
        let points = vec![min, tip, RenderPoint::new(min.x, max.y)];
        self.shape(z, points, color);
    }

    /// A ring `width` wide just inside `area`. Its sides overlap at the
    /// corners, so no seam shows where they meet.
    fn ring_inside(&mut self, z: i32, area: RenderRect, width: f32, color: RenderColor) {
        let RenderRect { min, max } = area;
        let bar = |x0, y0, x1, y1| RenderRect {
            min: RenderPoint::new(x0, y0),
            max: RenderPoint::new(x1, y1),
        };
        for side in [
            bar(min.x, min.y, max.x, min.y + width),
            bar(min.x, max.y - width, max.x, max.y),
            bar(min.x, min.y, min.x + width, max.y),
            bar(max.x - width, min.y, max.x, max.y),
        ] {
            self.fill(z, side, color);
        }
    }

    /// A ring `width` wide just outside `area`.
    fn ring_around(&mut self, z: i32, area: RenderRect, width: f32, color: RenderColor) {
        self.ring_inside(z, expand(area, width), width, color);
    }

    fn button(&mut self, z: i32, area: RenderRect, label: &str, color: RenderColor) {
        self.fill(z, area, color);
        self.text(centre(area), label, TEXT, TextAnchor::Center);
    }

    fn text(&mut self, at: RenderPoint, text: &str, color: RenderColor, anchor: TextAnchor) {
        self.frame.push_primitive(
            MARK_LAYER,
            RenderPrimitive::Text(RenderText {
                position: at,
                text: text.into(),
                color,
                size: self.text_size,
                anchor,
            }),
        );
    }
}

#[cfg(test)]
mod tests;
