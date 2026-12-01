//! The controls: a cursor on the screen, the piece picked up and the choice
//! open, if any. They choose the actions that people take and leave every
//! rule to the game: a move is offered only when the game lists it, and the
//! game accepts or refuses whatever the controls choose.
//!
//! Presses of buttons and taps take the same paths. A tap on a square or an
//! action moves the cursor there and confirms it, so the two cannot disagree
//! about what a square means.

use std::time::Duration;

use engine_chess::{Action as GameAction, Color, DrawClaim, Game, Move, Revision, Square};
use engine_chess_board::Selection;
use engine_common::RenderPoint;

use crate::layout::{ActionKind, DialogButton, Layout, Toward, promotion_squares};
use crate::{PROMOTIONS, Player, Players};

/// How long a direction is held before the cursor takes another step, and
/// how often it steps after that while the direction is held.
pub const REPEAT_DELAY: Duration = Duration::from_millis(350);
pub const REPEAT_INTERVAL: Duration = Duration::from_millis(120);

/// How long a notice stays up unless something replaces it first.
pub const NOTICE_TIME: Duration = Duration::from_millis(2500);

/// The draws a player may claim, in the order they are tried.
const CLAIMS: [DrawClaim; 2] = [DrawClaim::Threefold, DrawClaim::FiftyMoves];

/// A button of the controls. Keyboards and controllers map their own keys
/// and buttons onto these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}

impl Button {
    pub const ALL: [Self; 6] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Confirm,
        Self::Back,
    ];

    /// The way a direction moves the cursor on the screen.
    pub const fn toward(self) -> Option<Toward> {
        match self {
            Self::Up => Some(Toward::Up),
            Self::Down => Some(Toward::Down),
            Self::Left => Some(Toward::Left),
            Self::Right => Some(Toward::Right),
            Self::Confirm | Self::Back => None,
        }
    }

    pub(crate) const fn index(self) -> u8 {
        self as u8
    }

    pub(crate) fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(usize::from(index)).copied()
    }

    const fn bit(self) -> u8 {
        1 << self.index()
    }
}

/// Buttons held at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Buttons(u8);

impl Buttons {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self((1 << Button::ALL.len()) - 1);

    pub fn of(buttons: &[Button]) -> Self {
        buttons
            .iter()
            .fold(Self::NONE, |held, &button| held.with(button))
    }

    pub const fn with(self, button: Button) -> Self {
        Self(self.0 | button.bit())
    }

    pub const fn contains(self, button: Button) -> bool {
        self.0 & button.bit() != 0
    }

    /// The buttons held here and in `other`.
    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// The buttons held here and not in `other`.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The buttons that `bits` stand for, or `None` if any bit stands for no
    /// button.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }
}

/// Where the cursor is: on the board, or on one of the panel's actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Board,
    Action(ActionKind),
}

/// A choice open on the screen. While one is open, the cursor moves among
/// its options, and Back closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    /// The pieces a pawn reaching `to` may become. `choice` indexes
    /// [`PROMOTIONS`].
    Promotion {
        from: Square,
        to: Square,
        choice: usize,
    },
    /// Whether `player` resigns. The dialog opens on Cancel, so it takes a
    /// deliberate step to resign.
    Resign { player: Color, choice: DialogButton },
}

/// A draw that the player to move may claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimOffer {
    /// As the position stands.
    Now(DrawClaim),
    /// Only by naming the move the player is about to play. The controls
    /// then ask for that move on the board.
    WithMove,
}

/// The panel's actions that the game allows the people at the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    pub claim: Option<ClaimOffer>,
    /// The player who would resign: the player to move, if a person plays
    /// that side, or else the other side, if a person plays it.
    pub resign: Option<Color>,
}

impl Offers {
    fn of(game: &Game, players: Players) -> Self {
        if game.outcome().is_some() {
            return Self::default();
        }
        let mover = game.position().side_to_move();
        let claim = if players.of(mover) == Player::Human {
            if let Some(claim) = CLAIMS.into_iter().find(|&claim| game.can_claim(claim)) {
                Some(ClaimOffer::Now(claim))
            } else if game
                .legal_moves()
                .into_iter()
                .any(|mv| claim_with(game, mv).is_some())
            {
                Some(ClaimOffer::WithMove)
            } else {
                None
            }
        } else {
            None
        };
        let resign = [mover, mover.opposite()]
            .into_iter()
            .find(|&color| players.of(color) == Player::Human);
        Self { claim, resign }
    }

    pub fn has(self, kind: ActionKind) -> bool {
        match kind {
            ActionKind::ClaimDraw => self.claim.is_some(),
            ActionKind::Resign => self.resign.is_some(),
        }
    }

    /// The actions offered, in the panel's order.
    pub fn kinds(self) -> impl Iterator<Item = ActionKind> {
        ActionKind::ALL
            .into_iter()
            .filter(move |&kind| self.has(kind))
    }

    fn after(self, kind: ActionKind) -> Option<ActionKind> {
        self.kinds().skip_while(|&other| other != kind).nth(1)
    }

    fn before(self, kind: ActionKind) -> Option<ActionKind> {
        self.kinds().take_while(|&other| other != kind).last()
    }
}

/// Why the controls did not do what was asked. A notice stays up for
/// [`NOTICE_TIME`], or until the next thing that works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    GameOver,
    /// It is the turn of a side the computer plays.
    ComputerToMove,
    /// The square holds no piece of the player to move.
    NotYourPiece,
    /// The piece has no legal move, or, while a draw is claimed, none that
    /// the claim could name.
    NoMoves,
    /// The piece picked up cannot go to that square.
    IllegalMove,
}

/// What the controls have chosen for the game: an action, and the player
/// taking it.
pub(crate) type Submit = (Color, GameAction);

/// What the controls see: the game, who plays it and the screen.
pub(crate) struct Context<'a> {
    pub game: &'a Game,
    pub players: Players,
    pub layout: &'a Layout,
}

/// A direction held down, which steps the cursor again after a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Repeat {
    button: Button,
    held_for: Duration,
    next: Duration,
}

/// The state of the controls. Nothing here is part of the game: the
/// controls start afresh with each game, and a selection lasts only as long
/// as the position it was made in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Controls {
    /// The game's revision that everything here was chosen in.
    revision: Revision,
    /// The cursor's square. It stays on the board while the cursor visits
    /// the panel, to go back to.
    cursor: Square,
    focus: Focus,
    selection: Option<Square>,
    /// Whether the player to move is choosing the move to claim a draw with.
    claiming: bool,
    modal: Option<Modal>,
    offers: Offers,
    notice: Option<(Notice, Duration)>,
    /// The buttons held as of the last tick. A button acts only as it goes
    /// down, so one held as a choice opens or closes acts again only once
    /// it is let go and pressed again.
    held: Buttons,
    /// Buttons that may have gone down before an interruption or a new
    /// game, while the controls could not see them. They act only once let
    /// go.
    blocked: Buttons,
    repeat: Option<Repeat>,
}

impl Controls {
    /// Fresh controls for a game. Every button held as they start must be
    /// let go before it acts.
    pub(crate) fn new(context: &Context) -> Self {
        let home = |color| match color {
            Color::White => "e2",
            Color::Black => "e7",
        };
        let player = [Color::White, Color::Black]
            .into_iter()
            .find(|&color| context.players.of(color) == Player::Human)
            .unwrap_or(Color::White);
        Self {
            revision: context.game.revision(),
            cursor: Square::from_name(home(player)).expect("the home squares are named well"),
            focus: Focus::Board,
            selection: None,
            claiming: false,
            modal: None,
            offers: Offers::of(context.game, context.players),
            notice: None,
            held: Buttons::NONE,
            blocked: Buttons::ALL,
            repeat: None,
        }
    }

    /// The cursor's square, which it keeps while it visits the panel.
    pub fn cursor(&self) -> Square {
        self.cursor
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    /// The square of the piece picked up.
    pub fn selection(&self) -> Option<Square> {
        self.selection
    }

    /// Whether the player to move is choosing the move to claim a draw with.
    pub fn claiming(&self) -> bool {
        self.claiming
    }

    pub fn modal(&self) -> Option<Modal> {
        self.modal
    }

    pub fn offers(&self) -> Offers {
        self.offers
    }

    pub fn notice(&self) -> Option<Notice> {
        self.notice.map(|(notice, _)| notice)
    }

    pub(crate) fn revision(&self) -> Revision {
        self.revision
    }

    /// Whether Back would close a choice, stop a claim or put a piece down.
    pub fn can_go_back(&self) -> bool {
        self.modal.is_some() || self.claiming || self.selection.is_some()
    }

    /// The piece picked up, and the squares where the controls would take
    /// it.
    pub(crate) fn shown_selection(&self, context: &Context) -> Option<Selection> {
        let square = self.selection?;
        Some(Selection {
            square,
            destinations: self
                .candidates(context, square)
                .into_iter()
                .map(|mv| mv.to)
                .collect(),
        })
    }

    /// Catches up with the game. When it has moved on, whatever was chosen
    /// for the position before is dropped, and the offers are found again.
    pub(crate) fn sync(&mut self, context: &Context) {
        let revision = context.game.revision();
        if revision == self.revision {
            return;
        }
        self.revision = revision;
        self.selection = None;
        self.claiming = false;
        self.notice = None;
        // A promotion's choice belongs to its position. A resignation's
        // still stands while the game goes on.
        let over = context.game.outcome().is_some();
        if matches!(self.modal, Some(Modal::Promotion { .. })) || over && self.modal.is_some() {
            self.close();
        }
        self.offers = Offers::of(context.game, context.players);
        if let Focus::Action(kind) = self.focus
            && !self.offers.has(kind)
        {
            self.focus = self
                .offers
                .kinds()
                .next()
                .map_or(Focus::Board, Focus::Action);
        }
    }

    /// Takes the buttons held now. Each button acts as it goes down, and a
    /// direction steps again while it is held.
    pub(crate) fn hold(&mut self, context: &Context, held: Buttons) -> Option<Submit> {
        let pressed = held.without(self.held).without(self.blocked);
        self.blocked = self.blocked.and(held);
        self.held = held;
        if self
            .repeat
            .is_some_and(|repeat| !held.contains(repeat.button))
        {
            self.repeat = None;
        }
        if pressed.contains(Button::Back) {
            self.back();
        }
        for button in [Button::Up, Button::Down, Button::Left, Button::Right] {
            if pressed.contains(button) {
                self.step(context, button);
                self.repeat = Some(Repeat {
                    button,
                    held_for: Duration::ZERO,
                    next: REPEAT_DELAY,
                });
            }
        }
        if pressed.contains(Button::Confirm) {
            return self.confirm(context);
        }
        None
    }

    /// Takes one press of `button`, as from a key that the host passes on,
    /// whatever is held.
    pub(crate) fn press(&mut self, context: &Context, button: Button) -> Option<Submit> {
        match button {
            Button::Confirm => self.confirm(context),
            Button::Back => {
                self.back();
                None
            }
            direction => {
                self.step(context, direction);
                None
            }
        }
    }

    /// Takes a tap at `point`: on a square or an action it is the cursor
    /// moving there and Confirm. While a choice is open, a tap on one of its
    /// options chooses it, and a tap anywhere else closes it.
    pub(crate) fn tap(&mut self, context: &Context, point: RenderPoint) -> Option<Submit> {
        let layout = context.layout;
        match self.modal {
            Some(Modal::Promotion { from, to, .. }) => {
                let chosen = layout.square_at(point).and_then(|square| {
                    promotion_squares(to)
                        .into_iter()
                        .position(|option| option == square)
                });
                match chosen {
                    Some(choice) => {
                        self.modal = Some(Modal::Promotion { from, to, choice });
                        self.confirm(context)
                    }
                    None => {
                        self.back();
                        None
                    }
                }
            }
            Some(Modal::Resign { player, .. }) => match layout.dialog_button_at(point) {
                Some(choice) => {
                    self.modal = Some(Modal::Resign { player, choice });
                    self.confirm(context)
                }
                None => {
                    self.back();
                    None
                }
            },
            None => {
                if let Some(square) = layout.square_at(point) {
                    self.cursor = square;
                    self.focus = Focus::Board;
                    self.confirm(context)
                } else if let Some(kind) = layout
                    .action_at(point)
                    .filter(|&kind| self.offers.has(kind))
                {
                    self.focus = Focus::Action(kind);
                    self.confirm(context)
                } else {
                    None
                }
            }
        }
    }

    /// Takes an interruption, such as a pause, a menu or the window losing
    /// focus: whatever is held now must be let go before it acts.
    pub(crate) fn interrupt(&mut self) {
        self.blocked = Buttons::ALL;
        self.repeat = None;
    }

    /// Lets `elapsed` pass: a held direction may step again, and a notice
    /// may go.
    pub(crate) fn tick(&mut self, context: &Context, elapsed: Duration) {
        if let Some((_, left)) = &mut self.notice {
            *left = left.saturating_sub(elapsed);
            if left.is_zero() {
                self.notice = None;
            }
        }
        let Some(mut repeat) = self.repeat else {
            return;
        };
        repeat.held_for += elapsed;
        if repeat.held_for >= repeat.next {
            self.step(context, repeat.button);
            repeat.next += REPEAT_INTERVAL;
            if repeat.next <= repeat.held_for {
                // A late tick takes one step, not all those it missed, so
                // the cursor never jumps across the board.
                repeat.next = repeat.held_for + REPEAT_INTERVAL;
            }
        }
        self.repeat = Some(repeat);
    }

    fn confirm(&mut self, context: &Context) -> Option<Submit> {
        if let Some(modal) = self.modal {
            return self.choose(context, modal);
        }
        match self.focus {
            Focus::Board => self.confirm_square(context),
            Focus::Action(kind) => self.activate(context, kind),
        }
    }

    /// Confirms the option chosen in `modal`, and closes it.
    fn choose(&mut self, context: &Context, modal: Modal) -> Option<Submit> {
        self.close();
        match modal {
            Modal::Promotion { from, to, choice } => {
                let mv = Move {
                    from,
                    to,
                    promotion: Some(PROMOTIONS[choice]),
                };
                if self.candidates(context, from).contains(&mv) {
                    self.submit(context, mv)
                } else {
                    None
                }
            }
            Modal::Resign {
                player,
                choice: DialogButton::Resign,
            } => Some((player, GameAction::Resign)),
            Modal::Resign { .. } => None,
        }
    }

    fn activate(&mut self, context: &Context, kind: ActionKind) -> Option<Submit> {
        match kind {
            ActionKind::ClaimDraw => match self.offers.claim? {
                ClaimOffer::Now(claim) => Some((
                    context.game.position().side_to_move(),
                    GameAction::ClaimDraw {
                        claim,
                        intended: None,
                    },
                )),
                ClaimOffer::WithMove => {
                    self.claiming = !self.claiming;
                    self.selection = None;
                    self.notice = None;
                    if self.claiming {
                        self.focus = Focus::Board;
                    }
                    None
                }
            },
            ActionKind::Resign => {
                let player = self.offers.resign?;
                self.open(Modal::Resign {
                    player,
                    choice: DialogButton::Cancel,
                });
                None
            }
        }
    }

    /// Confirms the cursor's square: picks a piece up, puts it down, or
    /// takes it to the square.
    fn confirm_square(&mut self, context: &Context) -> Option<Submit> {
        let game = context.game;
        let square = self.cursor;
        if game.outcome().is_some() {
            return self.refuse(Notice::GameOver);
        }
        let mover = game.position().side_to_move();
        if context.players.of(mover) != Player::Human {
            return self.refuse(Notice::ComputerToMove);
        }
        if let Some(from) = self.selection {
            if square == from {
                self.selection = None;
                self.notice = None;
                return None;
            }
            let moves: Vec<Move> = self
                .candidates(context, from)
                .into_iter()
                .filter(|mv| mv.to == square)
                .collect();
            match moves.as_slice() {
                [] => {}
                &[mv] => return self.submit(context, mv),
                _ => {
                    self.notice = None;
                    self.open(Modal::Promotion {
                        from,
                        to: square,
                        choice: 0,
                    });
                    return None;
                }
            }
        }
        let own = game
            .position()
            .piece_at(square)
            .is_some_and(|piece| piece.color == mover);
        if !own {
            return self.refuse(if self.selection.is_some() {
                Notice::IllegalMove
            } else {
                Notice::NotYourPiece
            });
        }
        if self.candidates(context, square).is_empty() {
            return self.refuse(Notice::NoMoves);
        }
        self.selection = Some(square);
        self.notice = None;
        None
    }

    /// The action for `mv`: the move itself or, while a draw is claimed, the
    /// claim that names it.
    fn submit(&mut self, context: &Context, mv: Move) -> Option<Submit> {
        let mover = context.game.position().side_to_move();
        if !self.claiming {
            return Some((mover, GameAction::Move(mv)));
        }
        let claim = claim_with(context.game, mv)?;
        Some((
            mover,
            GameAction::ClaimDraw {
                claim,
                intended: Some(mv),
            },
        ))
    }

    fn back(&mut self) -> bool {
        if self.modal.is_some() {
            self.close();
        } else if self.claiming {
            self.claiming = false;
            self.selection = None;
        } else if self.selection.is_some() {
            self.selection = None;
        } else {
            return false;
        }
        self.notice = None;
        true
    }

    /// Moves the cursor one step `button`'s way: across the board, between
    /// it and the panel, or among the options of a choice.
    fn step(&mut self, context: &Context, button: Button) {
        let Some(toward) = button.toward() else {
            return;
        };
        let layout = context.layout;
        match &mut self.modal {
            Some(Modal::Promotion { to, choice, .. }) => {
                let along = layout.along_promotions(*to);
                if along == Some(toward) {
                    *choice = (*choice + 1).min(PROMOTIONS.len() - 1);
                } else if along == Some(toward.opposite()) {
                    *choice = choice.saturating_sub(1);
                }
            }
            Some(Modal::Resign { choice, .. }) => match toward {
                Toward::Left => *choice = DialogButton::Resign,
                Toward::Right => *choice = DialogButton::Cancel,
                Toward::Up | Toward::Down => {}
            },
            None => match self.focus {
                Focus::Board => match layout.neighbour(self.cursor, toward) {
                    Some(square) => self.cursor = square,
                    None if toward == layout.toward_panel() => {
                        if let Some(kind) = self.offers.kinds().next() {
                            self.focus = Focus::Action(kind);
                        }
                    }
                    None => {}
                },
                Focus::Action(kind) => {
                    let focus = if toward == layout.toward_panel().opposite() {
                        Some(Focus::Board)
                    } else if toward == layout.along_panel() {
                        self.offers.after(kind).map(Focus::Action)
                    } else if toward == layout.along_panel().opposite() {
                        self.offers.before(kind).map(Focus::Action)
                    } else {
                        None
                    };
                    if let Some(focus) = focus {
                        self.focus = focus;
                    }
                }
            },
        }
    }

    /// The legal moves of the piece on `from` that the controls would take:
    /// while a draw is claimed, only those the claim could name.
    fn candidates(&self, context: &Context, from: Square) -> Vec<Move> {
        context
            .game
            .legal_moves()
            .into_iter()
            .filter(|mv| mv.from == from)
            .filter(|&mv| !self.claiming || claim_with(context.game, mv).is_some())
            .collect()
    }

    fn refuse(&mut self, notice: Notice) -> Option<Submit> {
        self.notice = Some((notice, NOTICE_TIME));
        None
    }

    /// Opens a choice. A direction held as it opens does not run on into
    /// it.
    fn open(&mut self, modal: Modal) {
        self.modal = Some(modal);
        self.repeat = None;
    }

    /// Closes the choice. A direction held as it closes does not run on
    /// across the board.
    fn close(&mut self) {
        self.modal = None;
        self.repeat = None;
    }
}

/// The draw that the player to move may claim by naming `mv`.
fn claim_with(game: &Game, mv: Move) -> Option<DrawClaim> {
    CLAIMS
        .into_iter()
        .find(|&claim| game.can_claim_with(claim, mv))
}
