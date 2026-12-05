//! Chess's menu: the pages that choose a game, on a card over the board. Its
//! first page offers the saved game to continue, if one is unfinished and
//! not on the board, a new game for people to play, a game between two
//! computers to watch, and the way back to the game under the menu, if
//! there is one. What the pages choose lasts from one game to the next.
//!
//! A new game for people replaces the saved one, so it asks first when the
//! saved game is unfinished, or when the save could not be read. A game to
//! watch never replaces it. While the save cannot be written, the first page
//! offers to try again.
//!
//! The pages take the same buttons and taps as the board. The rows of a page
//! run down its card, and Up and Down move the cursor among them. Confirm
//! or a tap uses the row the cursor is on. Left and Right change a row that
//! holds a choice, such as the computer's level, and Confirm or a tap on it
//! takes the next choice, or the one before for a tap on its left third.
//! Back goes back a page, and so does a tap off the card.
//!
//! A new game for people may be timed. A game to watch never is.

#[cfg(test)]
mod tests;

use std::time::Duration;

use engine_chess::Color;
use engine_chess_save::TimeControl;
use engine_common::RenderPoint;

use crate::keys::{Button, Buttons, Keys};
use crate::layout::{Card, Layout, Toward, contains};
use crate::targets::Target;
use crate::{Level, Player, Players};

/// A page of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The first page, which leads to the others.
    Entry,
    /// The setup of a new game with people in it.
    NewGame,
    /// The setup of a game between two computers.
    Watch,
    /// The question before a new game replaces the saved one.
    Replace,
}

/// What the menu knows of the saved game as it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// Whether the saved game is unfinished and not on the board, so that
    /// it may be continued.
    pub can_continue: bool,
    /// Why a new game for people asks before it replaces the saved one, if
    /// it does.
    pub replaces: Option<Replaced>,
    /// Whether the last write of the saved game failed.
    pub failed: bool,
}

/// What a new game for people would replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replaced {
    /// A saved game that is not finished.
    Unfinished,
    /// A save that could not be read.
    Unreadable,
}

/// Who plays a new game with people in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A person against the computer.
    OnePlayer,
    /// Two people at one screen.
    TwoPlayers,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::OnePlayer, Self::TwoPlayers];
}

/// The time controls of a new game for people, in the order that its Time
/// row offers them: none, then from the fastest.
pub const TIMES: [Option<TimeControl>; 5] = [
    None,
    Some(timed(3, 2)),
    Some(timed(5, 3)),
    Some(timed(10, 5)),
    Some(timed(15, 10)),
];

/// `minutes` for each player, and `seconds` more with each of their moves.
const fn timed(minutes: u64, seconds: u64) -> TimeControl {
    TimeControl {
        base: Duration::from_secs(minutes * 60),
        increment: Duration::from_secs(seconds),
    }
}

/// What the menu's pages have chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub mode: Mode,
    /// The side the person plays against the computer.
    pub side: Color,
    /// The computer's level against a person.
    pub level: Level,
    /// How a new game for people is timed, if it is.
    pub time: Option<TimeControl>,
    /// The computers' levels in a game to watch.
    pub white: Level,
    pub black: Level,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            mode: Mode::OnePlayer,
            side: Color::White,
            level: Level::Normal,
            time: None,
            white: Level::Normal,
            black: Level::Normal,
        }
    }
}

impl Setup {
    /// Who plays a new game with people in it.
    pub fn players(self) -> Players {
        let computer = Player::Computer(self.level);
        match (self.mode, self.side) {
            (Mode::TwoPlayers, _) => Players::HOT_SEAT,
            (Mode::OnePlayer, Color::White) => Players {
                white: Player::Human,
                black: computer,
            },
            (Mode::OnePlayer, Color::Black) => Players {
                white: computer,
                black: Player::Human,
            },
        }
    }

    /// Who plays a game to watch.
    pub fn watched(self) -> Players {
        Players {
            white: Player::Computer(self.white),
            black: Player::Computer(self.black),
        }
    }
}

/// A row of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Puts the saved game back on the board.
    Continue,
    /// Opens the setup of a new game with people in it.
    NewGame,
    /// Opens the setup of a game to watch.
    Watch,
    /// Closes the menu, back to the game under it.
    BackToGame,
    /// Chooses [`Setup::mode`].
    Mode,
    /// Chooses [`Setup::side`].
    Side,
    /// Chooses [`Setup::level`].
    Level,
    /// Chooses [`Setup::time`].
    Time,
    /// Chooses [`Setup::white`].
    White,
    /// Chooses [`Setup::black`].
    Black,
    /// Starts the game that the page sets up.
    Start,
    /// Starts the new game in place of the saved one.
    Replace,
    /// Tries again to write the saved game.
    Retry,
    /// Goes back a page.
    Back,
}

impl Row {
    /// Every row, in the order of the enum.
    pub const ALL: [Self; 14] = [
        Self::Continue,
        Self::NewGame,
        Self::Watch,
        Self::BackToGame,
        Self::Mode,
        Self::Side,
        Self::Level,
        Self::Time,
        Self::White,
        Self::Black,
        Self::Start,
        Self::Replace,
        Self::Retry,
        Self::Back,
    ];

    /// Whether the row holds a choice, which Left and Right change.
    pub fn is_choice(self) -> bool {
        matches!(
            self,
            Self::Mode | Self::Side | Self::Level | Self::Time | Self::White | Self::Black
        )
    }
}

/// What the menu has chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// The game under the menu, to go back to.
    Close,
    /// A new game, played by these players and timed so, if it is.
    Play(Players, Option<TimeControl>),
    /// The saved game, back on the board.
    Continue,
    /// Another try at writing the saved game, and back to the game.
    Retry,
}

/// The menu: the page shown, while it is open, the row the cursor is on and
/// what the pages have chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    page: Option<Page>,
    focus: Row,
    /// Whether the menu was opened over a game that it may go back to.
    over_game: bool,
    saved: Saved,
    setup: Setup,
    keys: Keys,
}

impl Menu {
    /// A menu that is closed or, if `open`, open on its first page over a
    /// game that it cannot go back to. Every button held as it opens must be
    /// let go before it acts.
    pub(crate) fn new(open: bool, saved: Saved) -> Self {
        let mut menu = Self {
            page: None,
            focus: Row::NewGame,
            over_game: false,
            saved,
            setup: Setup::default(),
            keys: Keys::new(),
        };
        if open {
            menu.show(Page::Entry, None);
        }
        menu
    }

    /// The page shown, while the menu is open.
    pub fn page(&self) -> Option<Page> {
        self.page
    }

    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The row the cursor is on, while the menu is open.
    pub fn focus(&self) -> Row {
        self.focus
    }

    pub fn setup(&self) -> Setup {
        self.setup
    }

    /// What the menu knew of the saved game as it opened.
    pub fn saved(&self) -> Saved {
        self.saved
    }

    /// The rows of the page shown, from the top.
    pub fn rows(&self) -> Vec<Row> {
        match self.page {
            None => Vec::new(),
            Some(Page::Entry) => {
                let saved = self.saved;
                let rows = [
                    (Row::Continue, saved.can_continue),
                    (Row::NewGame, true),
                    (Row::Watch, true),
                    (Row::Retry, saved.failed),
                    (Row::BackToGame, self.over_game),
                ];
                rows.into_iter()
                    .filter_map(|(row, shown)| shown.then_some(row))
                    .collect()
            }
            Some(Page::NewGame) => match self.setup.mode {
                Mode::OnePlayer => vec![
                    Row::Mode,
                    Row::Side,
                    Row::Level,
                    Row::Time,
                    Row::Start,
                    Row::Back,
                ],
                Mode::TwoPlayers => vec![Row::Mode, Row::Time, Row::Start, Row::Back],
            },
            Some(Page::Watch) => vec![Row::White, Row::Black, Row::Start, Row::Back],
            Some(Page::Replace) => vec![Row::Replace, Row::Back],
        }
    }

    /// The lines of text over the rows of the page shown: its title, and on
    /// the question before a replacement, why it asks.
    pub fn lines(&self) -> usize {
        match self.page {
            Some(Page::Replace) => 2,
            _ => 1,
        }
    }

    /// The card of the page shown.
    pub fn card(&self, layout: &Layout) -> Card {
        layout.card(self.lines(), self.rows().len())
    }

    /// Whether Back would go back a page, or back to the game.
    pub fn can_go_back(&self) -> bool {
        match self.page {
            None => false,
            Some(Page::Entry) => self.over_game,
            Some(Page::NewGame | Page::Watch | Page::Replace) => true,
        }
    }

    /// Opens the first page over the game, which the menu may go back to,
    /// knowing what `saved` says of the saved game. It takes the buttons
    /// over from `keys`, which saw them until now, and whatever is held as
    /// it opens must be let go before it acts.
    pub(crate) fn open(&mut self, keys: &Keys, saved: Saved) {
        self.over_game = true;
        self.saved = saved;
        self.show(Page::Entry, None);
        self.keys.take_over(keys);
    }

    pub(crate) fn keys(&self) -> &Keys {
        &self.keys
    }

    pub(crate) fn close(&mut self) {
        self.page = None;
    }

    /// Takes the buttons held now. Each button acts as it goes down, and a
    /// direction steps again while it is held.
    pub(crate) fn hold(&mut self, held: Buttons) -> Option<Pick> {
        for button in self.keys.hold(held).iter() {
            let pick = self.press(button);
            if pick.is_some() {
                return pick;
            }
        }
        None
    }

    /// Takes one press of `button`, as from a key that the host passes on,
    /// whatever is held.
    pub(crate) fn press(&mut self, button: Button) -> Option<Pick> {
        match button {
            Button::Confirm => self.confirm(),
            Button::Back => self.back(),
            direction => {
                self.step(direction);
                None
            }
        }
    }

    /// Takes a tap at `point`: on a row it reaches the row, but for a tap on
    /// the left third of a choice, which reaches the choice before. A tap
    /// off the card goes back.
    pub(crate) fn tap(&mut self, layout: &Layout, point: RenderPoint) -> Option<Pick> {
        let card = self.card(layout);
        if !contains(card.frame, point) {
            return self.back();
        }
        let index = card.row_at(point)?;
        let row = self.rows()[index];
        let area = card.rows[index];
        if row.is_choice() && point.x < area.min.x + area.width() / 3.0 {
            self.reach(Target::Previous(row))
        } else {
            self.reach(Target::Row(row))
        }
    }

    /// Reaches `target`, as a tap on it does: a row is the cursor moving
    /// there and Confirm, and the choice before on a row is the cursor
    /// moving there and that choice. A target that the page does not show
    /// does nothing.
    pub(crate) fn reach(&mut self, target: Target) -> Option<Pick> {
        match target {
            Target::Row(row) if self.rows().contains(&row) => {
                self.focus = row;
                self.confirm()
            }
            Target::Previous(row) if row.is_choice() && self.rows().contains(&row) => {
                self.focus = row;
                self.change(row, false);
                None
            }
            _ => None,
        }
    }

    /// Takes an interruption, such as a pause or the window losing focus:
    /// whatever is held now must be let go before it acts.
    pub(crate) fn interrupt(&mut self) {
        self.keys.interrupt();
    }

    /// Lets `elapsed` pass: a held direction may step again.
    pub(crate) fn tick(&mut self, elapsed: Duration) {
        if let Some(button) = self.keys.tick(elapsed) {
            self.step(button);
        }
    }

    fn confirm(&mut self) -> Option<Pick> {
        match self.focus {
            Row::Continue => return Some(Pick::Continue),
            Row::NewGame => self.show(Page::NewGame, None),
            Row::Watch => self.show(Page::Watch, None),
            Row::BackToGame => return Some(Pick::Close),
            Row::Retry => return Some(Pick::Retry),
            Row::Start if self.page == Some(Page::Watch) => {
                return Some(Pick::Play(self.setup.watched(), None));
            }
            // The question opens on Back, so that a second press keeps the
            // saved game.
            Row::Start if self.saved.replaces.is_some() => {
                self.show(Page::Replace, Some(Row::Back));
            }
            Row::Start | Row::Replace => {
                return Some(Pick::Play(self.setup.players(), self.setup.time));
            }
            Row::Back => return self.back(),
            choice => self.change(choice, true),
        }
        None
    }

    /// Goes back a page, or back to the game from the first page.
    fn back(&mut self) -> Option<Pick> {
        match self.page? {
            Page::Entry => return self.over_game.then_some(Pick::Close),
            Page::NewGame => self.show(Page::Entry, Some(Row::NewGame)),
            Page::Watch => self.show(Page::Entry, Some(Row::Watch)),
            Page::Replace => self.show(Page::NewGame, Some(Row::Start)),
        }
        None
    }

    /// Moves the cursor a step `button`'s way among the rows, or changes the
    /// choice it is on.
    fn step(&mut self, button: Button) {
        let rows = self.rows();
        let Some(index) = rows.iter().position(|&row| row == self.focus) else {
            return;
        };
        match button.toward() {
            Some(Toward::Up) => self.focus = rows[index.saturating_sub(1)],
            Some(Toward::Down) => self.focus = rows[(index + 1).min(rows.len() - 1)],
            Some(Toward::Left) => self.change(self.focus, false),
            Some(Toward::Right) => self.change(self.focus, true),
            None => {}
        }
    }

    /// Takes the next choice of `row`, or the one before, round and round.
    fn change(&mut self, row: Row, forward: bool) {
        let setup = &mut self.setup;
        match row {
            Row::Mode => setup.mode = turn(&Mode::ALL, setup.mode, forward),
            Row::Side => setup.side = setup.side.opposite(),
            Row::Level => setup.level = turn(&Level::ALL, setup.level, forward),
            Row::Time => setup.time = turn(&TIMES, setup.time, forward),
            Row::White => setup.white = turn(&Level::ALL, setup.white, forward),
            Row::Black => setup.black = turn(&Level::ALL, setup.black, forward),
            _ => {}
        }
    }

    /// Shows `page` with the cursor on `focus`, or else on its first row. A
    /// direction held as it shows does not run on into it.
    fn show(&mut self, page: Page, focus: Option<Row>) {
        self.page = Some(page);
        let first = self.rows()[0];
        self.focus = focus.unwrap_or(first);
        self.keys.stop_repeat();
    }
}

/// The option after `now` among `options`, or the one before it, round and
/// round.
fn turn<T: Copy + PartialEq>(options: &[T], now: T, forward: bool) -> T {
    let count = options.len();
    let index = options
        .iter()
        .position(|&option| option == now)
        .unwrap_or(0);
    let next = if forward {
        index + 1
    } else {
        index + count - 1
    };
    options[next % count]
}
