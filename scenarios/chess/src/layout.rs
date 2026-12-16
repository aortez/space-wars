//! Where things go on the screen: the board, the panel of status and actions
//! beside or below it, a timed game's clocks, the pieces offered to a
//! promoting pawn, the dialog that asks before a player resigns and the
//! cards of chess's menu.
//!
//! The world's units are the view's pixels, with the origin at the view's
//! bottom left and y up. The client draws text in pixels, so text sized here
//! keeps its size against the board.

use engine_chess::{Color, Square};
use engine_chess_board::{Board, Orientation, TooSmall};
use engine_common::{RenderPoint, RenderRect};

#[cfg(test)]
mod tests;

/// The gap around the edge of the view and between things, as a share of the
/// view's shorter side.
const MARGIN: f32 = 0.025;

/// The size of status text, as a share of the view's shorter side, and the
/// least size, in pixels.
const TEXT: f32 = 0.04;
const LEAST_TEXT: f32 = 16.0;

/// The distance from one line of text to the next, in text sizes.
pub(crate) const LINE: f32 = 1.4;

/// The lines of status: the turn or the result, what explains it, and a
/// notice.
const STATUS_LINES: f32 = 3.0;

/// The height of a button, as a share of the view's shorter side, and the
/// least height, in pixels.
const BUTTON: f32 = 0.11;
const LEAST_BUTTON: f32 = 40.0;

/// A view at least this many times as wide as it is tall has room for the
/// panel beside the board.
const WIDE: f32 = 1.25;

/// The least width of a panel beside the board, in text sizes: room for a
/// line of about fifteen letters.
const PANEL: f32 = 9.0;

/// The width of the dialog and of the menu's cards, as a share of the
/// board's side.
const DIALOG: f32 = 0.84;

/// The size of a clock, in text sizes: room for its longest time, such as
/// `0:09.9`, with a little to spare around it. Clocks stand a line apart.
const CLOCK_WIDTH: f32 = 4.4;
const CLOCK_HEIGHT: f32 = 1.2;

/// The pointer at the clock that runs, on the clock's left: its width, and
/// the gap between it and the clock, in text sizes.
const POINTER: f32 = 0.5;
const POINTER_GAP: f32 = 0.3;

/// The size of the view the screen is laid out for, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub width: f32,
    pub height: f32,
}

impl View {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// This view, or the default one if either side is not a positive,
    /// finite number.
    fn or_default(self) -> Self {
        let valid = |side: f32| side.is_finite() && side > 0.0;
        if valid(self.width) && valid(self.height) {
            self
        } else {
            Self::default()
        }
    }
}

impl Default for View {
    /// The HyperPixel's screen, the smallest the game runs on.
    fn default() -> Self {
        Self::new(800.0, 480.0)
    }
}

/// Where the panel of status and actions goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrangement {
    /// At the board's right, in a landscape view.
    Beside,
    /// Below the board, in a portrait view or one nearly square.
    Below,
}

/// A way to go on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    Up,
    Down,
    Left,
    Right,
}

impl Toward {
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Left, Self::Right];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// One step this way, x to the right and y up.
    const fn step(self) -> (f32, f32) {
        match self {
            Self::Up => (0.0, 1.0),
            Self::Down => (0.0, -1.0),
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
        }
    }
}

/// An action the panel offers, when the game allows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    ClaimDraw,
    Resign,
    /// Opens chess's menu. It is always offered.
    Menu,
}

impl ActionKind {
    /// Every action, in the order the panel shows them.
    pub const ALL: [Self; 3] = [Self::ClaimDraw, Self::Resign, Self::Menu];

    const fn index(self) -> usize {
        self as usize
    }
}

/// A button of the dialog that asks before a player resigns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogButton {
    Resign,
    Cancel,
}

impl DialogButton {
    /// Both buttons, from the left.
    pub const ALL: [Self; 2] = [Self::Resign, Self::Cancel];
}

/// The dialog that asks before a player resigns, over the middle of the
/// board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dialog {
    pub frame: RenderRect,
    /// Where the question goes, above the buttons.
    pub question: RenderRect,
    /// The button on the left.
    pub resign: RenderRect,
    /// The button on the right.
    pub cancel: RenderRect,
}

impl Dialog {
    pub fn button(&self, button: DialogButton) -> RenderRect {
        match button {
            DialogButton::Resign => self.resign,
            DialogButton::Cancel => self.cancel,
        }
    }
}

/// A page of chess's menu on its card over the middle of the board: lines
/// of text at the top, the first of them the page's title, and rows one
/// under another.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub frame: RenderRect,
    /// Where the lines of text go, from the top.
    pub lines: RenderRect,
    /// The rows, from the top.
    pub rows: Vec<RenderRect>,
}

impl Card {
    /// The index of the row under `point`.
    pub fn row_at(&self, point: RenderPoint) -> Option<usize> {
        self.rows.iter().position(|&row| contains(row, point))
    }
}

/// The places of everything on the screen, for one view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub(crate) seat: Option<Color>,
    view: View,
    arrangement: Arrangement,
    /// Where the board goes, whether or not there is room for one.
    area: RenderRect,
    board: Result<Board, TooSmall>,
    status: RenderRect,
    /// White's clock, then Black's.
    clocks: [RenderRect; 2],
    actions: [RenderRect; ActionKind::ALL.len()],
    dialog: Dialog,
    margin: f32,
    text: f32,
    button: f32,
}

impl Layout {
    /// Lays the screen out for `view`. The board takes as much of the view
    /// as the panel leaves it, with White at the bottom.
    pub fn new(view: View) -> Self {
        Self::for_seat(view, None)
    }

    pub(crate) fn for_seat(view: View, seat: Option<Color>) -> Self {
        let view = view.or_default();
        let short = view.width.min(view.height);
        let margin = short * MARGIN;
        let text = (short * TEXT).max(LEAST_TEXT);
        let button = (short * BUTTON).max(LEAST_BUTTON);
        let status_height = STATUS_LINES * LINE * text;
        let count = ActionKind::ALL.len() as f32;
        let (arrangement, area, status, actions) = if view.width >= view.height * WIDE {
            let side = (view.height - 2.0 * margin)
                .min(view.width - 3.0 * margin - PANEL * text)
                .max(0.0);
            let area = rect(margin, (view.height - side) / 2.0, side, side);
            let left = area.max.x + margin;
            let width = (view.width - margin - left).max(0.0);
            let status = rect(
                left,
                view.height - margin - status_height,
                width,
                status_height,
            );
            // The actions stand at the foot of the panel, the first highest.
            let actions = std::array::from_fn(|index| {
                let from_bottom = count - 1.0 - index as f32;
                rect(
                    left,
                    margin + from_bottom * (button + margin),
                    width,
                    button,
                )
            });
            (Arrangement::Beside, area, status, actions)
        } else {
            let side = (view.width - 2.0 * margin)
                .min(view.height - 4.0 * margin - status_height - button)
                .max(0.0);
            // The board, the status and the actions stand together in the
            // middle of the view.
            let total = side + 2.0 * margin + status_height + button;
            let top = (view.height + total) / 2.0;
            let area = rect((view.width - side) / 2.0, top - side, side, side);
            let status = rect(
                area.min.x,
                area.min.y - margin - status_height,
                side,
                status_height,
            );
            // The actions run across the view, which may be wider than the
            // board.
            let across = view.width - 2.0 * margin;
            let width = (across - (count - 1.0) * margin) / count;
            let actions = std::array::from_fn(|index| {
                rect(
                    margin + index as f32 * (width + margin),
                    status.min.y - margin - button,
                    width,
                    button,
                )
            });
            (Arrangement::Below, area, status, actions)
        };
        // Black's clock stands over White's, as Black's side of the board is
        // the top. Beside the board, the clocks stand under the status, with
        // room on their left for the pointer. Below it, they stand at the
        // right of the status's first two lines, whose words leave room for
        // them and the pointer.
        let (width, height) = (CLOCK_WIDTH * text, CLOCK_HEIGHT * text);
        let (left, top) = match arrangement {
            Arrangement::Beside => (
                status.min.x + (POINTER + POINTER_GAP) * text,
                status.min.y - margin,
            ),
            Arrangement::Below => (
                status.max.x - width,
                status.max.y - (LINE - CLOCK_HEIGHT) / 2.0 * text,
            ),
        };
        let black = rect(left, top - height, width, height);
        let white = rect(left, top - LINE * text - height, width, height);
        Self {
            view,
            arrangement,
            area,
            seat,
            board: Board::fit(
                area,
                view.height,
                if seat == Some(Color::Black) {
                    Orientation::BlackAtBottom
                } else {
                    Orientation::WhiteAtBottom
                },
            ),
            status,
            clocks: if seat == Some(Color::Black) {
                [black, white]
            } else {
                [white, black]
            },
            actions,
            dialog: dialog(area, margin, text, button),
            margin,
            text,
            button,
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn arrangement(&self) -> Arrangement {
        self.arrangement
    }

    /// The board, unless the view is too small for one that can be read.
    pub fn board(&self) -> Option<Board> {
        self.board.ok()
    }

    /// Why there is no board, if there is none.
    pub fn too_small(&self) -> Option<TooSmall> {
        self.board.err()
    }

    /// Where the lines of status go.
    pub fn status(&self) -> RenderRect {
        self.status
    }

    /// Where `color`'s clock goes, in a timed game.
    pub fn clock(&self, color: Color) -> RenderRect {
        match color {
            Color::White => self.clocks[0],
            Color::Black => self.clocks[1],
        }
    }

    /// Where the pointer at `color`'s clock goes, while the clock runs: on
    /// its left, as tall as its words.
    pub fn pointer(&self, color: Color) -> RenderRect {
        let clock = self.clock(color);
        let middle = centre(clock).y;
        let right = clock.min.x - POINTER_GAP * self.text;
        let width = POINTER * self.text;
        rect(right - width, middle - width, width, 2.0 * width)
    }

    /// Where the panel shows `kind`, when it is offered.
    pub fn action(&self, kind: ActionKind) -> RenderRect {
        self.actions[kind.index()]
    }

    /// The open area reserved for the Duck and/or Crow avatars beside (or
    /// below) the board, clear of status lines, clocks, and action buttons.
    pub fn avatar_stage(
        &self,
        has_clocks: bool,
        highest_action: Option<ActionKind>,
    ) -> Option<RenderRect> {
        match self.arrangement {
            Arrangement::Beside => {
                let left = self.status.min.x;
                let right = self.status.max.x;
                let top = if has_clocks {
                    self.clocks[0].min.y.min(self.clocks[1].min.y) - self.margin
                } else {
                    self.status.min.y - self.margin
                };
                let bottom = highest_action
                    .map_or(self.margin, |kind| self.action(kind).max.y + self.margin);
                let width = right - left;
                let height = top - bottom;
                (width >= 90.0 && height >= 48.0).then(|| rect(left, bottom, width, height))
            }
            Arrangement::Below => {
                if !has_clocks {
                    // Untimed games leave the right half of the status band open
                    // (where timed clocks otherwise stand).
                    let left = self.status.min.x + self.status.width() * 0.48;
                    let width = self.status.max.x - left;
                    let height = self.status.height();
                    (width >= 100.0 && height >= 48.0)
                        .then(|| rect(left, self.status.min.y, width, height))
                } else {
                    let bottom = self.margin;
                    let top = self.actions[0].min.y - self.margin;
                    let height = top - bottom;
                    let width = self.area.width();
                    (width >= 120.0 && height >= 44.0)
                        .then(|| rect(self.area.min.x, bottom, width, height))
                }
            }
        }
    }

    pub fn dialog(&self) -> Dialog {
        self.dialog
    }

    /// The card of a menu's page with `lines` lines of text and `rows`
    /// rows, over the middle of the board. Its rows are as tall as buttons
    /// unless the view is too short for them, and it stays in the view.
    pub fn card(&self, lines: usize, rows: usize) -> Card {
        let margin = self.margin;
        let text = lines as f32 * LINE * self.text;
        let count = rows as f32;
        // A margin above the lines, one between them and the rows, one
        // between each two rows and one below the rows.
        let fixed = text + (count + 2.0) * margin;
        let room = self.view.height - 2.0 * margin;
        let row = if rows == 0 {
            0.0
        } else {
            ((room - fixed) / count).min(self.button).max(0.0)
        };
        let height = fixed + count * row;
        let width = self.area.width() * DIALOG;
        let middle = centre(self.area);
        let top = (middle.y + height / 2.0)
            .min(self.view.height - margin)
            .max(margin + height);
        let frame = rect(middle.x - width / 2.0, top - height, width, height);
        let inner = (width - 2.0 * margin).max(0.0);
        let lines = rect(frame.min.x + margin, top - margin - text, inner, text);
        let rows = (0..rows)
            .map(|index| {
                let row_top = lines.min.y - margin - index as f32 * (row + margin);
                rect(frame.min.x + margin, row_top - row, inner, row)
            })
            .collect();
        Card { frame, lines, rows }
    }

    /// The size of status text, in pixels.
    pub fn text_size(&self) -> f32 {
        self.text
    }

    /// The square under `point`, or `None` beyond the squares.
    pub fn square_at(&self, point: RenderPoint) -> Option<Square> {
        self.board.ok()?.square_at(point)
    }

    /// The action whose place is under `point`, whether or not it is
    /// offered.
    pub fn action_at(&self, point: RenderPoint) -> Option<ActionKind> {
        ActionKind::ALL
            .into_iter()
            .find(|&kind| contains(self.action(kind), point))
    }

    /// The dialog's button under `point`.
    pub fn dialog_button_at(&self, point: RenderPoint) -> Option<DialogButton> {
        DialogButton::ALL
            .into_iter()
            .find(|&button| contains(self.dialog.button(button), point))
    }

    /// The square next to `square` on the screen, a step `toward` away, or
    /// `None` beyond the edge of the board.
    pub fn neighbour(&self, square: Square, toward: Toward) -> Option<Square> {
        let board = self.board.ok()?;
        let area = board.square_rect(square);
        let (x, y) = toward.step();
        let side = board.square_side();
        board.square_at(RenderPoint::new(
            (area.min.x + area.max.x) / 2.0 + x * side,
            (area.min.y + area.max.y) / 2.0 + y * side,
        ))
    }

    /// Which way the panel lies from the board.
    pub fn toward_panel(&self) -> Toward {
        match self.arrangement {
            Arrangement::Beside => Toward::Right,
            Arrangement::Below => Toward::Down,
        }
    }

    /// Which way the panel's actions run, from the first to the last.
    pub fn along_panel(&self) -> Toward {
        match self.arrangement {
            Arrangement::Beside => Toward::Down,
            Arrangement::Below => Toward::Right,
        }
    }

    /// Which way the pieces offered to a pawn promoting on `to` run on the
    /// screen, from the first to the last.
    pub fn along_promotions(&self, to: Square) -> Option<Toward> {
        let [first, second, ..] = promotion_squares(to);
        Toward::ALL
            .into_iter()
            .find(|&toward| self.neighbour(first, toward) == Some(second))
    }
}

/// The four squares that offer a promoting pawn's pieces, in the order of
/// [`PROMOTIONS`](crate::PROMOTIONS): the square the pawn reaches, then the
/// next three of its file toward the middle of the board.
pub fn promotion_squares(to: Square) -> [Square; 4] {
    std::array::from_fn(|index| {
        let index = index as u8;
        let rank = if to.rank() >= 4 {
            to.rank() - index
        } else {
            to.rank() + index
        };
        Square::new(to.file(), rank).unwrap_or(to)
    })
}

/// Whether `point` lies in `area`. A point on the line between two areas
/// belongs to the one to its right or above it.
pub(crate) fn contains(area: RenderRect, point: RenderPoint) -> bool {
    (area.min.x..area.max.x).contains(&point.x) && (area.min.y..area.max.y).contains(&point.y)
}

/// The middle of `area`.
pub fn centre(area: RenderRect) -> RenderPoint {
    RenderPoint::new(
        (area.min.x + area.max.x) / 2.0,
        (area.min.y + area.max.y) / 2.0,
    )
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> RenderRect {
    RenderRect {
        min: RenderPoint::new(x, y),
        max: RenderPoint::new(x + width, y + height),
    }
}

/// The dialog over the middle of the board's `area`: two lines for its
/// question above two buttons side by side.
fn dialog(area: RenderRect, margin: f32, text: f32, button: f32) -> Dialog {
    let middle = centre(area);
    let width = area.width() * DIALOG;
    let height = 2.0 * LINE * text + button + 3.0 * margin;
    let frame = rect(
        middle.x - width / 2.0,
        middle.y - height / 2.0,
        width,
        height,
    );
    let button_width = ((width - 3.0 * margin) / 2.0).max(0.0);
    let resign = rect(
        frame.min.x + margin,
        frame.min.y + margin,
        button_width,
        button,
    );
    let cancel = rect(
        resign.max.x + margin,
        frame.min.y + margin,
        button_width,
        button,
    );
    let question = rect(
        frame.min.x + margin,
        resign.max.y + margin,
        (width - 2.0 * margin).max(0.0),
        2.0 * LINE * text,
    );
    Dialog {
        frame,
        question,
        resign,
        cancel,
    }
}
