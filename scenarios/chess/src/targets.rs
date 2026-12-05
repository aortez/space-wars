//! What a tap may reach on the screen. The control API names each target,
//! and reaching one through it does what a tap on it does: a tap finds the
//! target under it and reaches that, by the same path.

#[cfg(test)]
mod tests;

use engine_chess::Square;

use crate::PROMOTIONS;
use crate::layout::{ActionKind, DialogButton};
use crate::menu::Row;

/// One of the things on the screen that a tap reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A row of the menu's page: the cursor moving there and Confirm. On a
    /// row that holds a choice, Confirm takes the next choice.
    Row(Row),
    /// The choice before on a row that holds one, which a tap on the row's
    /// left third takes.
    Previous(Row),
    /// A square of the board: the cursor moving there and Confirm.
    Square(Square),
    /// An action of the panel.
    Action(ActionKind),
    /// A button of the dialog that asks before a player resigns.
    Dialog(DialogButton),
    /// A piece that a pawn may become, by its place in [`PROMOTIONS`].
    Promotion(usize),
}

const ROW: u8 = 1;
const PREVIOUS: u8 = 2;
const SQUARE: u8 = 3;
const ACTION: u8 = 4;
const DIALOG: u8 = 5;
const PROMOTION: u8 = 6;

impl Target {
    /// The target as two bytes of an action's payload: what kind of target
    /// it is, and which one.
    pub(crate) fn to_bytes(self) -> [u8; 2] {
        let place = |found: Option<usize>| found.expect("every value is listed") as u8;
        match self {
            Self::Row(row) => [ROW, place(Row::ALL.iter().position(|&r| r == row))],
            Self::Previous(row) => [PREVIOUS, place(Row::ALL.iter().position(|&r| r == row))],
            Self::Square(square) => [SQUARE, square.rank() * 8 + square.file()],
            Self::Action(kind) => [
                ACTION,
                place(ActionKind::ALL.iter().position(|&k| k == kind)),
            ],
            Self::Dialog(button) => [
                DIALOG,
                place(DialogButton::ALL.iter().position(|&b| b == button)),
            ],
            Self::Promotion(choice) => [PROMOTION, choice as u8],
        }
    }

    /// The target that two bytes of a payload name, if they name one.
    pub(crate) fn from_bytes(kind: u8, index: u8) -> Option<Self> {
        let at = usize::from(index);
        match kind {
            ROW => Row::ALL.get(at).copied().map(Self::Row),
            PREVIOUS => Row::ALL
                .get(at)
                .copied()
                .filter(|row| row.is_choice())
                .map(Self::Previous),
            SQUARE => Square::new(index % 8, index / 8).map(Self::Square),
            ACTION => ActionKind::ALL.get(at).copied().map(Self::Action),
            DIALOG => DialogButton::ALL.get(at).copied().map(Self::Dialog),
            PROMOTION => (at < PROMOTIONS.len()).then_some(Self::Promotion(at)),
            _ => None,
        }
    }
}
