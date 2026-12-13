//! The controls: a cursor on the screen, the piece picked up and the choice
//! open, if any. They choose the actions that people take and leave every
//! rule to the game: a move is offered only when the game lists it, and the
//! game accepts or refuses whatever the controls choose.
//!
//! Presses of buttons and taps take the same paths. A tap on a square or an
//! action moves the cursor there and confirms it, so the two cannot disagree
//! about what a square means. A tap reaches the [`Target`] under it, and the
//! control API reaches a target by the same path.

use std::time::Duration;

use engine_chess::{Action as GameAction, Color, DrawClaim, Game, Move, Revision, Square};
use engine_chess_board::Selection;
use engine_common::RenderPoint;

use crate::keys::{Button, Buttons, Keys};
use crate::layout::{ActionKind, DialogButton, Layout, Toward, promotion_squares};
use crate::targets::Target;
use crate::{PROMOTIONS, Player, Players};

/// How long a notice stays up unless something replaces it first.
pub const NOTICE_TIME: Duration = Duration::from_millis(2500);

/// The draws a player may claim, in the order they are tried.
const CLAIMS: [DrawClaim; 2] = [DrawClaim::Threefold, DrawClaim::FiftyMoves];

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
    fn of(game: &Game, players: Players, seat: Option<Color>) -> Self {
        if game.outcome().is_some() {
            return Self::default();
        }
        let mover = game.position().side_to_move();
        let claim = if players.of(mover) == Player::Human && seat.is_none_or(|c| c == mover) {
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
            .find(|&color| players.of(color) == Player::Human && seat.is_none_or(|c| c == color));
        Self { claim, resign }
    }

    /// Whether the panel offers `kind`. It always offers the menu.
    pub fn has(self, kind: ActionKind) -> bool {
        match kind {
            ActionKind::ClaimDraw => self.claim.is_some(),
            ActionKind::Resign => self.resign.is_some(),
            ActionKind::Menu => true,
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

/// An action for the game, and the player taking it.
pub(crate) type Submit = (Color, GameAction);

/// What the controls have chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chosen {
    Action(Submit),
    /// Chess's menu, from the panel.
    Menu,
}

/// What the controls see: the game, who plays it and the screen.
pub(crate) struct Context<'a> {
    pub game: &'a Game,
    pub players: Players,
    pub layout: &'a Layout,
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
    keys: Keys,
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
            cursor: Square::from_name(home(context.layout.seat.unwrap_or(player)))
                .expect("the home squares are named well"),
            focus: Focus::Board,
            selection: None,
            claiming: false,
            modal: None,
            offers: Offers::of(context.game, context.players, context.layout.seat),
            notice: None,
            keys: Keys::new(),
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
        self.offers = Offers::of(context.game, context.players, context.layout.seat);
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
    pub(crate) fn hold(&mut self, context: &Context, held: Buttons) -> Option<Chosen> {
        for button in self.keys.hold(held).iter() {
            let chosen = self.press(context, button);
            if chosen.is_some() {
                return chosen;
            }
        }
        None
    }

    /// Takes one press of `button`, as from a key that the host passes on,
    /// whatever is held.
    pub(crate) fn press(&mut self, context: &Context, button: Button) -> Option<Chosen> {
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

    /// Takes a tap at `point`, which reaches the square or the action under
    /// it. While a choice is open, a tap on one of its options reaches it,
    /// and a tap anywhere else closes the choice.
    pub(crate) fn tap(&mut self, context: &Context, point: RenderPoint) -> Option<Chosen> {
        let layout = context.layout;
        let target = match self.modal {
            Some(Modal::Promotion { to, .. }) => layout.square_at(point).and_then(|square| {
                promotion_squares(to)
                    .into_iter()
                    .position(|option| option == square)
                    .map(Target::Promotion)
            }),
            Some(Modal::Resign { .. }) => layout.dialog_button_at(point).map(Target::Dialog),
            None => layout
                .square_at(point)
                .map(Target::Square)
                .or_else(|| layout.action_at(point).map(Target::Action)),
        };
        match target {
            Some(target) => self.reach(context, target),
            None => {
                if self.modal.is_some() {
                    self.back();
                }
                None
            }
        }
    }

    /// Reaches `target`, as a tap on it does: a square or an action is the
    /// cursor moving there and Confirm, and an option of the choice open
    /// chooses it. A target that the screen does not offer does nothing.
    pub(crate) fn reach(&mut self, context: &Context, target: Target) -> Option<Chosen> {
        match (self.modal, target) {
            (Some(Modal::Promotion { from, to, .. }), Target::Promotion(choice))
                if choice < PROMOTIONS.len() =>
            {
                self.modal = Some(Modal::Promotion { from, to, choice });
                self.confirm(context)
            }
            (Some(Modal::Resign { player, .. }), Target::Dialog(choice)) => {
                self.modal = Some(Modal::Resign { player, choice });
                self.confirm(context)
            }
            (None, Target::Square(square)) if context.layout.board().is_some() => {
                self.cursor = square;
                self.focus = Focus::Board;
                self.confirm(context)
            }
            (None, Target::Action(kind)) if self.offers.has(kind) => {
                self.focus = Focus::Action(kind);
                self.confirm(context)
            }
            _ => None,
        }
    }

    /// Takes an interruption, such as a pause or the window losing focus:
    /// whatever is held now must be let go before it acts.
    pub(crate) fn interrupt(&mut self) {
        self.keys.interrupt();
    }

    pub(crate) fn keys(&self) -> &Keys {
        &self.keys
    }

    /// Takes the buttons over from `keys`, which has seen them while the
    /// menu was open: whatever is held must be let go before it acts.
    pub(crate) fn take_over(&mut self, keys: &Keys) {
        self.keys.take_over(keys);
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
        if let Some(button) = self.keys.tick(elapsed) {
            self.step(context, button);
        }
    }

    fn confirm(&mut self, context: &Context) -> Option<Chosen> {
        if let Some(modal) = self.modal {
            return self.choose(context, modal).map(Chosen::Action);
        }
        match self.focus {
            Focus::Board => self.confirm_square(context).map(Chosen::Action),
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

    fn activate(&mut self, context: &Context, kind: ActionKind) -> Option<Chosen> {
        match kind {
            ActionKind::ClaimDraw => match self.offers.claim? {
                ClaimOffer::Now(claim) => Some(Chosen::Action((
                    context.game.position().side_to_move(),
                    GameAction::ClaimDraw {
                        claim,
                        intended: None,
                    },
                ))),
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
            ActionKind::Menu => Some(Chosen::Menu),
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
        if context.players.of(mover) != Player::Human
            || context.layout.seat.is_some_and(|c| c != mover)
        {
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
        self.keys.stop_repeat();
    }

    /// Closes the choice. A direction held as it closes does not run on
    /// across the board.
    fn close(&mut self) {
        self.modal = None;
        self.keys.stop_repeat();
    }
}

/// The draw that the player to move may claim by naming `mv`.
fn claim_with(game: &Game, mv: Move) -> Option<DrawClaim> {
    CLAIMS
        .into_iter()
        .find(|&claim| game.can_claim_with(claim, mv))
}
