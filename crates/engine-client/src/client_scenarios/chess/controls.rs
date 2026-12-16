//! Chess's controls on the control API. `ui state` lists what a tap may
//! reach on chess's screen as controls named `gameplay.chess.…`, and
//! `ui activate` gives chess the target that a control names, which chess
//! reaches by the path its taps take.

use engine_chess::{Color, Piece, PieceKind, Position, Square};
use scenario_chess::layout::{ActionKind, DialogButton};
use scenario_chess::menu::{Menu, Page, Row};
use scenario_chess::{ChessState, PROMOTIONS, Target, screen};
use spacewars_control::UiControl;

/// What chess's screen offered the control API at the host's last update.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChessControls {
    targets: Vec<Target>,
    focused: Target,
    /// What the menu's pages have chosen, which their rows say.
    menu: Menu,
    /// Whether a claim waits for its move, which Claim draw's label says.
    claiming: bool,
    /// The pieces on the board, which the squares' values name, and the
    /// square of the piece picked up.
    position: Position,
    picked_up: Option<Square>,
}

impl ChessControls {
    pub(crate) fn of(state: &ChessState) -> Self {
        Self {
            targets: state.targets(),
            focused: state.focused(),
            menu: state.menu().clone(),
            claiming: state.controls().claiming(),
            position: state.game().position().clone(),
            picked_up: state.controls().selection(),
        }
    }

    /// The controls, in the order the screen shows them, and the control
    /// the cursor is on. A row that holds a choice offers the choice before
    /// and the next, and the row as a whole is selected, as the Clock's
    /// rows are.
    pub(crate) fn inventory(&self) -> (Vec<UiControl>, String) {
        let controls = self
            .targets
            .iter()
            .map(|&target| self.control(target))
            .collect();
        let selected = match self.focused {
            Target::Row(row) | Target::Previous(row) => format!("{PREFIX}{}", row_name(row)),
            focused => id(focused),
        };
        (controls, selected)
    }

    /// The target that the control `control_id` names, while chess shows
    /// it.
    pub(crate) fn target(&self, control_id: &str) -> Option<Target> {
        self.targets
            .iter()
            .copied()
            .find(|&target| id(target) == control_id)
    }

    fn control(&self, target: Target) -> UiControl {
        let named = |label: &str| UiControl::new(id(target), label, true);
        match target {
            Target::Row(row) if row.is_choice() => {
                named("›").with_value(screen::menu_label(row, &self.menu))
            }
            Target::Previous(row) => named("‹").with_value(screen::menu_label(row, &self.menu)),
            Target::Row(row) => {
                let control = named(&screen::menu_label(row, &self.menu));
                let page = match row {
                    Row::Invitation | Row::Accept => Page::Invitation,
                    Row::StationGame | Row::ResumeStation => Page::SavedStation,
                    _ => return control,
                };
                control.with_value(screen::headings(page, &self.menu).join(" · "))
            }
            Target::Square(square) => {
                let control = named(&square.to_string());
                match self.position.piece_at(square) {
                    Some(piece) if self.picked_up == Some(square) => {
                        control.with_value(format!("{}, picked up", piece_name(piece)))
                    }
                    Some(piece) => control.with_value(piece_name(piece)),
                    None => control,
                }
            }
            Target::Action(kind) => named(screen::label(kind, self.claiming)),
            Target::Dialog(button) => named(screen::dialog_label(button)),
            Target::Promotion(choice) => named(&promotion_label(PROMOTIONS[choice])),
        }
    }
}

/// What every one of chess's controls is named after.
const PREFIX: &str = "gameplay.chess.";

/// The name of the control that reaches `target`.
fn id(target: Target) -> String {
    let name = match target {
        Target::Row(row) if row.is_choice() => format!("{}.next", row_name(row)),
        Target::Row(row) => row_name(row).to_owned(),
        Target::Previous(row) => format!("{}.previous", row_name(row)),
        Target::Square(square) => format!("square.{square}"),
        Target::Action(ActionKind::ClaimDraw) => "claim-draw".to_owned(),
        Target::Action(ActionKind::Resign) => "resign".to_owned(),
        Target::Action(ActionKind::Menu) => "menu".to_owned(),
        Target::Dialog(DialogButton::Resign) => "dialog.resign".to_owned(),
        Target::Dialog(DialogButton::Cancel) => "dialog.cancel".to_owned(),
        Target::Promotion(choice) => format!("promotion.{}", kind_name(PROMOTIONS[choice])),
    };
    format!("{PREFIX}{name}")
}

fn row_name(row: Row) -> &'static str {
    match row {
        Row::StationNew => "station-new",
        Row::StationGame => "station-game",
        Row::Opponent => "opponent",
        Row::StationPlayer => "station-player",
        Row::Invite => "invite",
        Row::Invitation => "invitation",
        Row::Accept => "accept",
        Row::Decline => "decline",
        Row::CancelInvite => "cancel-invite",
        Row::ResumeStation => "resume-station",
        Row::CloseStation => "close-station",
        Row::RetryStation => "retry-station",
        Row::Continue => "continue",
        Row::NewGame => "new-game",
        Row::Watch => "watch",
        Row::BackToGame => "back-to-game",
        Row::Mode => "mode",
        Row::Side => "side",
        Row::Level => "level",
        Row::Time => "time",
        Row::DuckMin => "duck-min",
        Row::DuckMax => "duck-max",
        Row::CrowMin => "crow-min",
        Row::CrowMax => "crow-max",
        Row::Start => "start",
        Row::Replace => "replace",
        Row::Retry => "retry",
        Row::Back => "back",
    }
}

fn kind_name(kind: PieceKind) -> &'static str {
    match kind {
        PieceKind::Pawn => "pawn",
        PieceKind::Knight => "knight",
        PieceKind::Bishop => "bishop",
        PieceKind::Rook => "rook",
        PieceKind::Queen => "queen",
        PieceKind::King => "king",
    }
}

/// A piece as a square's value says it, such as "White pawn".
fn piece_name(piece: Piece) -> String {
    let color = match piece.color {
        Color::White => "White",
        Color::Black => "Black",
    };
    format!("{color} {}", kind_name(piece.kind))
}

/// A piece that a pawn may become, as its option's label says it, such as
/// "Queen".
fn promotion_label(kind: PieceKind) -> String {
    let name = kind_name(kind);
    name[..1].to_uppercase() + &name[1..]
}
