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
use engine_chess_save::{TimeControl, station::Preset};
use engine_common::{ChessSettings, ChessStrengthRange, RenderPoint};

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
    Station,
    Invitation,
    ReplaceStation,
    SavedStation,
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
    Preset::Off.control(),
    Preset::ThreePlusTwo.control(),
    Preset::FivePlusThree.control(),
    Preset::TenPlusFive.control(),
    Preset::FifteenPlusTen.control(),
];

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
    /// Duck's strength range in Watch / Auto-start games.
    pub duck: ChessStrengthRange,
    /// Crow's strength range in Watch / Auto-start games.
    pub crow: ChessStrengthRange,
}

impl Default for Setup {
    fn default() -> Self {
        let watch = ChessSettings::default();
        Self {
            mode: Mode::OnePlayer,
            side: Color::White,
            level: Level::Normal,
            time: None,
            duck: watch.duck,
            crow: watch.crow,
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

    /// Configured Duck and Crow strength ranges for Watch / Auto-start games.
    pub fn watch_settings(self) -> ChessSettings {
        ChessSettings {
            duck: self.duck.normalized(),
            crow: self.crow.normalized(),
            autostart_watch: false,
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
    /// Chooses Duck's minimum strength in Watch mode.
    DuckMin,
    /// Chooses Duck's maximum strength in Watch mode.
    DuckMax,
    /// Chooses Crow's minimum strength in Watch mode.
    CrowMin,
    /// Chooses Crow's maximum strength in Watch mode.
    CrowMax,
    /// Starts the game that the page sets up.
    Start,
    /// Starts the new game in place of the saved one.
    Replace,
    /// Tries again to write the saved game.
    Retry,
    /// Goes back a page.
    Back,
    StationNew,
    StationGame,
    Opponent,
    StationPlayer,
    Invite,
    Invitation,
    Accept,
    Decline,
    CancelInvite,
    ResumeStation,
    CloseStation,
    RetryStation,
}

impl Row {
    /// Every row, in the order of the enum.
    pub const ALL: [Self; 28] = [
        Self::Continue,
        Self::NewGame,
        Self::Watch,
        Self::BackToGame,
        Self::Mode,
        Self::Side,
        Self::Level,
        Self::Time,
        Self::DuckMin,
        Self::DuckMax,
        Self::CrowMin,
        Self::CrowMax,
        Self::Start,
        Self::Replace,
        Self::Retry,
        Self::Back,
        Self::StationNew,
        Self::StationGame,
        Self::Opponent,
        Self::StationPlayer,
        Self::Invite,
        Self::Invitation,
        Self::Accept,
        Self::Decline,
        Self::CancelInvite,
        Self::ResumeStation,
        Self::CloseStation,
        Self::RetryStation,
    ];

    /// Whether the row holds a choice, which Left and Right change.
    pub fn is_choice(self) -> bool {
        matches!(
            self,
            Self::Mode
                | Self::Side
                | Self::Level
                | Self::Time
                | Self::DuckMin
                | Self::DuckMax
                | Self::CrowMin
                | Self::CrowMax
                | Self::Opponent
                | Self::StationPlayer
        )
    }
}

/// What the menu has chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Station(StationChoice),
    /// The game under the menu, to go back to.
    Close,
    /// A new game, played by these players and timed so, if it is.
    Play(Players, Option<TimeControl>),
    /// A new Duck vs Crow watch game with randomly drawn strengths in range.
    Watch(ChessSettings),
    /// The saved game, back on the board.
    Continue,
    /// Another try at writing the saved game, and back to the game.
    Retry,
}

/// All network effects stay with the client. The menu sends one choice,
/// tied to the invitation or game visible when the player confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StationChoice {
    Invite {
        opponent: usize,
        player: Player,
        side: Color,
        time: Preset,
        replace: bool,
    },
    Accept {
        request: u64,
        player: Player,
        replace: bool,
    },
    Decline(u64),
    Resume(u64),
    Close,
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StationGame {
    pub id: u64,
    pub opponent: String,
    pub local: Color,
    /// A finished game has no next turn.
    pub turn: Option<Color>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stations {
    pub peers: Vec<String>,
    pub saved: Option<StationGame>,
    pub replace: bool,
    pub incoming: Option<(u64, String, Color, Preset, Player)>,
    pub sent: Option<(u64, String)>,
    pub accepting: bool,
    pub active: bool,
    pub apart: bool,
    pub failed: bool,
    pub error: Option<String>,
}

/// The menu: the page shown, while it is open, the row the cursor is on and
/// what the pages have chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub(crate) stations: Stations,
    pub(crate) opponent: usize,
    pub(crate) station_player: Player,
    confirming: Option<StationChoice>,
    page: Option<Page>,
    focus: Row,
    /// Whether the menu was opened over a game that it may go back to.
    over_game: bool,
    saved: Saved,
    setup: Setup,
    watch_dirty: bool,
    keys: Keys,
}

impl Menu {
    /// A menu that is closed or, if `open`, open on its first page over a
    /// game that it cannot go back to. Every button held as it opens must be
    /// let go before it acts.
    pub(crate) fn new(open: bool, saved: Saved, watch: ChessSettings) -> Self {
        let watch = watch.normalized();
        let mut menu = Self {
            stations: Stations::default(),
            opponent: 0,
            station_player: Player::Human,
            confirming: None,
            page: None,
            focus: Row::NewGame,
            over_game: false,
            saved,
            setup: Setup {
                duck: watch.duck,
                crow: watch.crow,
                ..Setup::default()
            },
            watch_dirty: false,
            keys: Keys::new(),
        };
        if open {
            menu.show(Page::Entry, None);
        }
        menu
    }

    pub(crate) fn take_watch_changed(&mut self) -> Option<ChessSettings> {
        if self.watch_dirty {
            self.watch_dirty = false;
            Some(self.setup.watch_settings())
        } else {
            None
        }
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
                let net = &self.stations;
                if net.active {
                    let mut rows = vec![Row::BackToGame];
                    if net.failed {
                        rows.push(Row::RetryStation);
                    } else if net.apart {
                        rows.push(Row::ResumeStation);
                    }
                    rows.push(Row::CloseStation);
                    return rows;
                }
                if net.sent.is_some() {
                    return if net.failed {
                        vec![Row::RetryStation]
                    } else if net.accepting {
                        vec![Row::Back]
                    } else {
                        vec![Row::CancelInvite]
                    };
                }
                let saved = self.saved;
                let rows = [
                    (Row::Continue, saved.can_continue),
                    (Row::StationGame, net.saved.is_some()),
                    (Row::Invitation, net.incoming.is_some()),
                    (Row::NewGame, true),
                    (Row::Watch, true),
                    (Row::Retry, saved.failed),
                    (Row::BackToGame, self.over_game),
                ];
                rows.into_iter()
                    .filter_map(|(row, shown)| shown.then_some(row))
                    .collect()
            }
            Some(Page::Station) => vec![
                Row::Opponent,
                Row::Side,
                Row::StationPlayer,
                Row::Time,
                Row::Invite,
                Row::Back,
            ],
            Some(Page::Invitation) => {
                vec![Row::StationPlayer, Row::Accept, Row::Decline, Row::Back]
            }
            Some(Page::SavedStation) => vec![Row::ResumeStation, Row::Back],
            Some(Page::ReplaceStation) => vec![Row::Replace, Row::Back],
            Some(Page::NewGame) => {
                let mut rows = match self.setup.mode {
                    Mode::OnePlayer => vec![
                        Row::Mode,
                        Row::Side,
                        Row::Level,
                        Row::Time,
                        Row::Start,
                        Row::Back,
                    ],
                    Mode::TwoPlayers => vec![Row::Mode, Row::Time, Row::Start, Row::Back],
                };
                if !self.stations.peers.is_empty() && self.stations.incoming.is_none() {
                    rows.insert(1, Row::StationNew);
                }
                rows
            }
            Some(Page::Watch) => vec![
                Row::DuckMin,
                Row::DuckMax,
                Row::CrowMin,
                Row::CrowMax,
                Row::Start,
                Row::Back,
            ],
            Some(Page::Replace) => vec![Row::Replace, Row::Back],
        }
    }

    /// The lines of text over the rows of the page shown: its title, and on
    /// the question before a replacement, why it asks.
    pub fn lines(&self) -> usize {
        match self.page {
            Some(Page::Invitation | Page::SavedStation) => 3,
            Some(Page::Entry)
                if self.stations.sent.is_some()
                    || self.stations.active
                    || self.stations.error.is_some() =>
            {
                2
            }
            Some(Page::Replace | Page::ReplaceStation) => 2,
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
            Some(_) => true,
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

    pub fn stations(&self) -> &Stations {
        &self.stations
    }

    pub(crate) fn refresh(&mut self, next: Stations) {
        if self.stations == next {
            return;
        }
        let changed = self.stations.peers != next.peers
            || self.stations.incoming != next.incoming
            || self.stations.saved != next.saved;
        if self.stations.peers != next.peers {
            self.opponent = 0;
        }
        self.stations = next;
        let Some(page) = self.page else {
            return;
        };
        let reviewing = matches!(
            page,
            Page::Station | Page::Invitation | Page::ReplaceStation | Page::SavedStation
        );
        if (changed && reviewing)
            || self.stations.sent.is_some()
            || !self.rows().contains(&self.focus)
        {
            self.show(Page::Entry, None);
        }
    }

    pub(crate) fn entry(&mut self, saved: Saved) {
        self.over_game = false;
        self.saved = saved;
        self.show(Page::Entry, None);
    }

    fn propose(&mut self, choice: StationChoice) -> Option<Pick> {
        if self.stations.replace {
            self.confirming = Some(choice);
            self.show(Page::ReplaceStation, Some(Row::Back));
            None
        } else {
            Some(Pick::Station(choice))
        }
    }

    fn confirm(&mut self) -> Option<Pick> {
        match self.focus {
            Row::StationNew => self.show(Page::Station, None),
            Row::StationGame => self.show(Page::SavedStation, None),
            Row::Invitation => self.show(Page::Invitation, Some(Row::Back)),
            Row::Invite => {
                return self.propose(StationChoice::Invite {
                    opponent: self.opponent,
                    player: self.station_player,
                    side: self.setup.side,
                    time: [
                        Preset::Off,
                        Preset::ThreePlusTwo,
                        Preset::FivePlusThree,
                        Preset::TenPlusFive,
                        Preset::FifteenPlusTen,
                    ]
                    .into_iter()
                    .find(|t| t.control() == self.setup.time)?,
                    replace: self.stations.replace,
                });
            }
            Row::Accept => {
                return self.propose(StationChoice::Accept {
                    request: self.stations.incoming.as_ref()?.0,
                    player: self.station_player,
                    replace: self.stations.replace,
                });
            }
            Row::Decline => {
                return Some(Pick::Station(StationChoice::Decline(
                    self.stations.incoming.as_ref()?.0,
                )));
            }
            Row::CancelInvite => {
                return Some(Pick::Station(StationChoice::Decline(
                    self.stations.sent.as_ref()?.0,
                )));
            }
            Row::Replace if self.page == Some(Page::ReplaceStation) => {
                return self.confirming.take().map(Pick::Station);
            }
            Row::ResumeStation => {
                return Some(Pick::Station(StationChoice::Resume(
                    self.stations.saved.as_ref()?.id,
                )));
            }
            Row::CloseStation => return Some(Pick::Station(StationChoice::Close)),
            Row::RetryStation => return Some(Pick::Station(StationChoice::Retry)),
            Row::Continue => return Some(Pick::Continue),
            Row::NewGame => self.show(Page::NewGame, None),
            Row::Watch => self.show(Page::Watch, None),
            Row::BackToGame => return Some(Pick::Close),
            Row::Retry => return Some(Pick::Retry),
            Row::Start if self.page == Some(Page::Watch) => {
                return Some(Pick::Watch(self.setup.watch_settings()));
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
            Page::Entry if self.stations.sent.is_some() => {
                if !self.stations.accepting && !self.stations.failed {
                    return Some(Pick::Station(StationChoice::Decline(
                        self.stations.sent.as_ref()?.0,
                    )));
                }
            }
            Page::Entry => return self.over_game.then_some(Pick::Close),
            Page::Station => self.show(Page::NewGame, Some(Row::StationNew)),
            Page::Invitation | Page::SavedStation => self.show(Page::Entry, None),
            Page::ReplaceStation => {
                if matches!(self.confirming.take(), Some(StationChoice::Accept { .. })) {
                    self.show(Page::Invitation, Some(Row::Back));
                } else {
                    self.show(Page::Station, Some(Row::Invite));
                }
            }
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
            Row::StationPlayer => {
                self.station_player = turn(
                    &[
                        Player::Human,
                        Player::Computer(Level::Easy),
                        Player::Computer(Level::Normal),
                        Player::Computer(Level::Hard),
                    ],
                    self.station_player,
                    forward,
                )
            }
            Row::Opponent => {
                let n = self.stations.peers.len();
                self.opponent = (self.opponent + if forward { 1 } else { n - 1 }) % n;
            }
            Row::Mode => setup.mode = turn(&Mode::ALL, setup.mode, forward),
            Row::Side => setup.side = setup.side.opposite(),
            Row::Level => setup.level = turn(&Level::ALL, setup.level, forward),
            Row::Time => setup.time = turn(&TIMES, setup.time, forward),
            Row::DuckMin => {
                setup.duck = setup.duck.step_min(forward);
                self.watch_dirty = true;
            }
            Row::DuckMax => {
                setup.duck = setup.duck.step_max(forward);
                self.watch_dirty = true;
            }
            Row::CrowMin => {
                setup.crow = setup.crow.step_min(forward);
                self.watch_dirty = true;
            }
            Row::CrowMax => {
                setup.crow = setup.crow.step_max(forward);
                self.watch_dirty = true;
            }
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
