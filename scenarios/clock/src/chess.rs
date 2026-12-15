//! Chess between the crow and the duck: the match the Clock keeps for its
//! run, and the pace of play while both birds are at the board.
//!
//! The run's [`Exhibition`] holds one match at a time. A visit admitted to
//! the board plays the match left unfinished, or a new one from the standard
//! position once the last has ended. The match keeps only what its game has
//! accepted, so a visit that ends partway through a turn leaves it as the
//! last action left it. Nothing is written anywhere, and the match goes with
//! the run. For development, a [`Fixture`] can start the run's first match
//! partway through a game.
//!
//! A [`Play`] paces one visit at the board. Once the birds have set up the
//! board, the host calls [`Play::tick`] for each tick of play, and the bird
//! to move takes an action at the end of every turn of three seconds. The
//! bird searches for it on a thread of its own, a quota of positions a tick,
//! and knows it a second before the end of the turn, so that it can reach
//! for the piece. Until then a tick reads what the search has found without
//! waiting for it. The tick at which the bird must reach waits for every
//! quota set going, so the action is the same on any machine, and a search
//! unfinished by then gives the best action it has found. Each search is
//! seeded by the match and the number of actions the game has accepted, so a
//! turn cut short is played the same way on the next visit.
//!
//! Each match draws a [`Strength`] for each bird from its seed, so the birds
//! play as strongly at every visit to the same game, and the next game draws
//! again.
//!
//! A pause holds the search instead of ending it: with no tick, the search
//! takes at most the quotas set going and waits. Started over, it would have
//! less time before the bird must reach, so the game would depend on where
//! the pauses fell.

use std::collections::VecDeque;
use std::mem;

use engine_chess::search::{Decision, Level, SearchJob, Settings};
use engine_chess::{
    Action, Color, DrawClaim, DrawReason, Game, Move, Outcome, Position, Revision, Transition,
};
use engine_common::background::{Background, Steps};
use engine_common::{
    ClockChessBird, ClockChessColor, ClockChessDecider, ClockChessMatchState, ClockChessPositions,
    ClockChessRefusal, ClockChessResult,
};

use crate::events::FIXED_HZ;

pub mod crow;
pub mod duck;
pub mod stage;
#[cfg(test)]
mod tests;
mod visit;

/// What a bird of a visit to the board is doing, for whatever draws it or
/// reports it.
pub use engine_common::ClockChessPose as Pose;
pub use visit::{
    Ending, LOOK_TICKS, MOVE_TICKS, PACK_TICKS, Phase, RemoteRole, Show, Trouble, VISIT_TICKS,
    Visit,
};

/// How long after a visit has gone the schedule waits before it can bring
/// the birds back, counted as every event's reuse delay is.
pub const REUSE_TICKS: u64 = 120 * FIXED_HZ as u64;

/// The players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bird {
    Crow,
    Duck,
}

impl Bird {
    pub const fn other(self) -> Self {
        match self {
            Self::Crow => Self::Duck,
            Self::Duck => Self::Crow,
        }
    }
}

/// Where the run's first match starts, for development: captures and
/// measurements of a crowded board or of a game's end, without waiting for
/// play to come to it. Ordinary Clock starts every match from the standard
/// position. Each fixture is reached by legal moves or set out as the rules
/// allow, and only the first match starts from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fixture {
    #[default]
    None,
    /// A Ruy Lopez seventeen moves in, both kings castled and every piece
    /// still on the board, with Black to move.
    Middlegame,
    /// The fool's mate but for its last move: Black, to move, mates at once.
    Mate,
    /// White's king is in check from a bishop it can only take, which leaves
    /// a knight against a king, and the game drawn.
    DeadDraw,
}

impl Fixture {
    /// The fixture `SPACEWARS_CLOCK_CHESS_FIXTURE` names: `middlegame`,
    /// `mate` or `dead-draw`.
    pub fn from_override(value: Option<&str>) -> Self {
        match value {
            Some("middlegame") => Self::Middlegame,
            Some("mate") => Self::Mate,
            Some("dead-draw") => Self::DeadDraw,
            _ => Self::None,
        }
    }

    /// The game a match of `session` starts as.
    fn game(self, session: u64) -> Game {
        let (start, moves) = match self {
            Self::None => (None, ""),
            Self::Middlegame => (
                None,
                "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5a4 g8f6 e1g1 f8e7 f1e1 b7b5 a4b3 d7d6 c2c3 e8g8 h2h3",
            ),
            Self::Mate => (None, "f2f3 e7e5 g2g4"),
            Self::DeadDraw => (Some("7k/8/8/8/8/2n5/1b6/K7 w - - 0 1"), ""),
        };
        let start = start.map_or_else(Position::initial, |fen| {
            Position::from_fen(fen).expect("a fixture starts from a valid position")
        });
        let mut game = Game::new(session, start);
        for text in moves.split_whitespace() {
            let mv = Move::parse(text).expect("a fixture's moves are in coordinate notation");
            let player = game.position().side_to_move();
            game.apply(game.revision(), player, Action::Move(mv))
                .expect("a fixture's moves are legal");
        }
        game
    }
}

/// The run's chess. See the [module documentation](self).
#[derive(Debug)]
pub struct Exhibition {
    seed: u64,
    /// How many matches the run has started.
    started: u64,
    /// How many visits to the board the run has admitted.
    visits: u64,
    current: Option<Match>,
    /// Where the run's first match starts.
    fixture: Fixture,
}

/// One game between the birds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Which of the run's matches this is, from one.
    number: u64,
    /// The match's seed, which is also its game's session, so that an action
    /// chosen in one match is refused in any other.
    seed: u64,
    game: Game,
    /// The bird playing White.
    white: Bird,
    /// How strongly the crow plays the match.
    crow: Strength,
    /// How strongly the duck plays the match.
    duck: Strength,
}

/// Where in a match's seed its birds' strengths are drawn from: beyond any
/// number of actions a game takes, which seed its searches.
const STRENGTHS: u64 = 1 << 40;

impl Exhibition {
    pub fn new(seed: u64) -> Self {
        Self::with_fixture(seed, Fixture::None)
    }

    /// The run's chess, whose first match starts from `fixture`.
    pub fn with_fixture(seed: u64, fixture: Fixture) -> Self {
        Self {
            seed,
            started: 0,
            visits: 0,
            current: None,
            fixture,
        }
    }

    /// How many visits to the board the run has admitted. The last of them
    /// goes by this number.
    pub fn visits(&self) -> u64 {
        self.visits
    }

    /// The match in hand: the one being played, or the last to have ended.
    pub fn current(&self) -> Option<&Match> {
        self.current.as_ref()
    }

    /// Admits a visit to the board, which plays the match left unfinished,
    /// or a new one if there is none. The first match's White is drawn from
    /// the run's seed, and each new match gives White to the other bird. Only
    /// an admitted visit calls this, so one turned away takes nothing from the
    /// run.
    pub fn admit(&mut self) -> &Match {
        self.visits += 1;
        let ended = self
            .current
            .as_ref()
            .is_none_or(|current| current.game.outcome().is_some());
        if ended {
            self.started += 1;
            let number = self.started;
            let first = if mix(self.seed, 0) & 1 == 0 {
                Bird::Crow
            } else {
                Bird::Duck
            };
            let seed = mix(self.seed, number);
            let start = if number == 1 {
                self.fixture
            } else {
                Fixture::None
            };
            self.current = Some(Match {
                number,
                seed,
                game: start.game(seed),
                white: if number % 2 == 1 {
                    first
                } else {
                    first.other()
                },
                crow: Strength::draw(mix(seed, STRENGTHS)),
                duck: Strength::draw(mix(seed, STRENGTHS + 1)),
            });
        }
        self.current.as_ref().expect("a match was admitted")
    }
    /// Admits a visit to a two-Clock match (`match_id`, `duck_white`) at
    /// `expected_actions`. A fresh match (`expected_actions == 0`) always
    /// starts from the standard position; resuming (`expected_actions > 0`)
    /// succeeds only if the run's unfinished match has the exact same seed,
    /// colors and action count, returning `None` without changing anything
    /// otherwise.
    pub fn admit_remote(
        &mut self,
        match_id: u64,
        duck_white: bool,
        expected_actions: u32,
    ) -> Option<&Match> {
        if match_id == 0 {
            return None;
        }
        let white = if duck_white { Bird::Duck } else { Bird::Crow };
        if expected_actions > 0 {
            let matches = self.current.as_ref().is_some_and(|current| {
                current.seed == match_id
                    && current.white == white
                    && current.game.outcome().is_none()
                    && current.game.revision().actions == expected_actions
            });
            if !matches {
                return None;
            }
            self.visits += 1;
            return self.current.as_ref();
        }
        self.visits += 1;
        self.started += 1;
        let number = self.started;
        self.current = Some(Match {
            number,
            seed: match_id,
            game: Game::new(match_id, Position::initial()),
            white,
            crow: Strength::draw(mix(match_id, STRENGTHS)),
            duck: Strength::draw(mix(match_id, STRENGTHS + 1)),
        });
        self.current.as_ref()
    }

    /// Generates a deterministic non-zero `(match_id, duck_white)` proposal
    /// for a new two-Clock match, alternating White from the previous match.
    pub fn next_remote_proposal(&self, nonce: u64) -> (u64, bool) {
        let index = self
            .started
            .wrapping_add(nonce)
            .wrapping_add(0x4348_4553_5300);
        let match_id = mix(self.seed, index).max(1);
        let duck_white = match &self.current {
            Some(current) => current.white != Bird::Duck,
            None => mix(self.seed, 0) & 1 != 0,
        };
        (match_id, duck_white)
    }
}

impl Match {
    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn white(&self) -> Bird {
        self.white
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    /// The bird playing `color`.
    pub fn bird(&self, color: Color) -> Bird {
        match color {
            Color::White => self.white,
            Color::Black => self.white.other(),
        }
    }

    /// How strongly `bird` plays the match.
    pub fn strength(&self, bird: Bird) -> Strength {
        match bird {
            Bird::Crow => self.crow,
            Bird::Duck => self.duck,
        }
    }

    /// The seed of the search for the game's next action.
    fn search_seed(&self) -> u64 {
        mix(self.seed, self.game.revision().actions.into())
    }

    /// The settings of the search for the game's next action: those of the
    /// bird to move.
    fn search_settings(&self) -> Settings {
        let color = self.game.position().side_to_move();
        self.strength(self.bird(color)).settings()
    }

    /// The match as Clock publishes it: its game as it stands.
    pub fn state(&self) -> ClockChessMatchState {
        let side = |color: Color| match color {
            Color::White => ClockChessColor::White,
            Color::Black => ClockChessColor::Black,
        };
        let won = |winner: Color, by| ClockChessResult {
            winner: Some(side(winner)),
            by,
        };
        let drawn = |by| ClockChessResult { winner: None, by };
        let result = self.game.outcome().map(|outcome| match outcome {
            Outcome::Checkmate { winner } => won(winner, ClockChessDecider::Checkmate),
            Outcome::Resignation { winner } => won(winner, ClockChessDecider::Resignation),
            Outcome::Timeout { winner } => won(winner, ClockChessDecider::Timeout),
            Outcome::Draw(reason) => drawn(match reason {
                DrawReason::Stalemate => ClockChessDecider::Stalemate,
                DrawReason::DeadPosition => ClockChessDecider::DeadPosition,
                DrawReason::FivefoldRepetition => ClockChessDecider::FivefoldRepetition,
                DrawReason::SeventyFiveMoves => ClockChessDecider::SeventyFiveMoves,
                DrawReason::ThreefoldClaim => ClockChessDecider::ThreefoldClaim,
                DrawReason::FiftyMoveClaim => ClockChessDecider::FiftyMoveClaim,
                DrawReason::TimeoutVsInsufficientMaterial => {
                    ClockChessDecider::TimeoutVsInsufficientMaterial
                }
            }),
        });
        let position = self.game.position();
        ClockChessMatchState {
            number: self.number,
            white: match self.white {
                Bird::Crow => ClockChessBird::Crow,
                Bird::Duck => ClockChessBird::Duck,
            },
            side_to_move: side(position.side_to_move()),
            move_number: position.fullmove_number(),
            actions: self.game.revision().actions,
            last_move: self.game.moves().last().map(ToString::to_string),
            result,
            positions: ClockChessPositions {
                crow: self.crow.positions(),
                duck: self.duck.positions(),
            },
        }
    }
}

/// How strongly a bird plays its side of a match: how many positions its
/// search looks at a move, and how far below the best a move may be for the
/// seed to choose it.
///
/// A strength goes in tenths of a tenfold, from 1,000 positions a move to
/// 100,000, with Normal's 10,000 in the middle. Measured against Stockfish,
/// 1,000 played like 1175, 10,000 like 1405 and 100,000 like 1725: see the
/// engine's reference. The margin narrows from 40 centipawns to 20 as the
/// positions grow, as in the settings measured there, and Normal's table of
/// 1 MiB holds enough for every one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strength {
    /// Tenths of a tenfold above 1,000 positions a move.
    tenths: u8,
}

impl Strength {
    /// Normal's strength: 10,000 positions a move, and a margin of 30.
    pub const NORMAL: Self = Self { tenths: 10 };

    /// The positions a move at each tenth of a tenfold from 1,000 to
    /// 100,000.
    const POSITIONS: [u64; 21] = [
        1_000, 1_259, 1_585, 1_995, 2_512, 3_162, 3_981, 5_012, 6_310, 7_943, 10_000, 12_589,
        15_849, 19_953, 25_119, 31_623, 39_811, 50_119, 63_096, 79_433, 100_000,
    ];

    /// The standard deviation of a drawn strength, in tenths of a tenfold.
    const SPREAD: i64 = 5;

    /// Draws a strength from `seed`. The sum of twelve uniform draws lies
    /// close to a normal distribution, so the strength falls around Normal's
    /// with a standard deviation of half a tenfold. It is held within 1,000
    /// and 100,000 positions, two standard deviations either side.
    fn draw(seed: u64) -> Self {
        // Each draw is uniform on [0, ONE), so the sum's mean is six of them
        // and its standard deviation one.
        const ONE: i64 = 1 << 16;
        let sum: i64 = (0..12).map(|index| (mix(seed, index) >> 48) as i64).sum();
        let tenths = 10 + ((sum - 6 * ONE) * Self::SPREAD + ONE / 2).div_euclid(ONE);
        Self {
            tenths: tenths.clamp(0, 20) as u8,
        }
    }

    /// The positions a move the bird's search looks at.
    pub fn positions(self) -> u64 {
        Self::POSITIONS[usize::from(self.tenths)]
    }

    /// Moves within this many centipawns of the best are all good enough for
    /// the bird, and the seed chooses between them.
    pub fn margin(self) -> u16 {
        40 - u16::from(self.tenths)
    }

    /// The settings of the bird's searches.
    pub fn settings(self) -> Settings {
        Settings {
            nodes: self.positions(),
            margin: self.margin(),
            ..Level::Normal.settings()
        }
    }
}

/// How play goes at the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Ticks from the end of setup to the first action, and from each action
    /// to the next.
    pub turn: u64,
    /// Ticks before its action that the bird to move knows what it will be,
    /// so that it can reach for the piece: at least one, and fewer than a
    /// turn. The search has until then.
    pub reach: u64,
    /// Positions the search looks at each tick.
    pub quota: u64,
}

impl Pace {
    /// An action every three seconds, known a second ahead. A quota is about
    /// 4 ms of work on a Raspberry Pi 4, the slower cabinet, so it ends well
    /// within a frame. The strongest bird's search, of 100,000 positions,
    /// ends within 26 frames, and Normal's within three.
    pub const CLOCK: Self = Self {
        turn: 3 * FIXED_HZ as u64,
        reach: FIXED_HZ as u64,
        quota: 4_000,
    };
}

/// Why a visit to the board was turned away. Nothing changed: the scene and
/// the match are as they were. The birds have the scene to themselves for
/// their visit, so they wait for every other visitor and event to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A visit is at the board already.
    Busy,
    /// A player's duck is in the scene.
    Player,
    /// A duck is visiting.
    Duck,
    /// A crow is visiting.
    Crow,
    /// A spider is visiting.
    Spider,
    /// A spaceling a Tanks fight left behind is in the scene.
    Stranded,
    /// An event is under way.
    Event,
    /// No stage stands clear, supported and dry below the digits.
    Stage(stage::Refusal),
    /// The arena cannot take the board.
    Arena(engine_common::ClockArenaUnavailable),
}

impl Refusal {
    /// What a person who asked for the visit is told.
    pub const fn notice(self) -> &'static str {
        match self {
            Self::Busy => "The birds are already at the chess board",
            Self::Player => "Dismiss your duck to play chess",
            Self::Duck => "Chess waits for the duck to leave",
            Self::Crow => "Chess waits for the crow to leave",
            Self::Spider => "Chess waits for the spider to leave",
            Self::Stranded => "Chess waits for the spaceling to leave",
            Self::Event => "Chess waits for the event to finish",
            // What the arena says of a place it has no room for, as the
            // Clock publishes a stage that cannot be found.
            Self::Stage(_) => engine_common::ClockArenaUnavailable::Placement.notice(),
            Self::Arena(unavailable) => unavailable.notice(),
        }
    }

    /// The refusal as Clock publishes it.
    pub const fn published(self) -> ClockChessRefusal {
        match self {
            Self::Busy => ClockChessRefusal::Busy,
            Self::Player => ClockChessRefusal::Player,
            Self::Duck => ClockChessRefusal::Duck,
            Self::Crow => ClockChessRefusal::Crow,
            Self::Spider => ClockChessRefusal::Spider,
            Self::Stranded => ClockChessRefusal::Stranded,
            Self::Event => ClockChessRefusal::Event,
            Self::Stage(stage::Refusal::TooSmall) => ClockChessRefusal::TooSmall,
            Self::Stage(stage::Refusal::NoRoom) => ClockChessRefusal::NoRoom,
            Self::Arena(unavailable) => ClockChessRefusal::Arena(unavailable),
        }
    }
}

/// What the birds do at the board in a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The bird to move reaches for its piece. It takes `action` at the end
    /// of the turn.
    Reach { bird: Bird, action: Action },
    /// The bird took `action`, and the game accepted it.
    Act {
        bird: Bird,
        action: Action,
        transition: Transition,
    },
}

/// How long play waits on a remote Clock's bird before giving up on the visit.
pub const REMOTE_TURN_TIMEOUT_TICKS: u64 = 30 * FIXED_HZ as u64;
const MAX_QUEUED_REMOTE_MOVES: usize = 16;

/// Encodes a chess action into the compact ASCII wire format carried by
/// Clock-to-Clock packets (`[A-Za-z0-9:]`, length `<= 24`).
pub fn encode_action(action: Action) -> String {
    match action {
        Action::Move(mv) => mv.to_string(),
        Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: None,
        } => "claim:threefold".to_string(),
        Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: Some(mv),
        } => format!("claim:threefold:{mv}"),
        Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: None,
        } => "claim:fifty".to_string(),
        Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: Some(mv),
        } => format!("claim:fifty:{mv}"),
        Action::Resign => "resign".to_string(),
    }
}

/// Decodes a chess action from the Clock-to-Clock wire format.
pub fn decode_action(text: &str) -> Option<Action> {
    if text == "resign" {
        return Some(Action::Resign);
    }
    if text == "claim:threefold" {
        return Some(Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: None,
        });
    }
    if text == "claim:fifty" {
        return Some(Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: None,
        });
    }
    if let Some(rest) = text.strip_prefix("claim:threefold:") {
        return Move::parse(rest).map(|mv| Action::ClaimDraw {
            claim: DrawClaim::Threefold,
            intended: Some(mv),
        });
    }
    if let Some(rest) = text.strip_prefix("claim:fifty:") {
        return Move::parse(rest).map(|mv| Action::ClaimDraw {
            claim: DrawClaim::FiftyMoves,
            intended: Some(mv),
        });
    }
    Move::parse(text).map(Action::Move)
}

fn is_action_legal(game: &Game, action: Action) -> bool {
    if game.outcome().is_some() {
        return false;
    }
    match action {
        Action::Move(mv) => game.legal_moves().contains(&mv),
        Action::ClaimDraw {
            claim,
            intended: None,
        } => game.can_claim(claim),
        Action::ClaimDraw {
            claim,
            intended: Some(mv),
        } => game.can_claim_with(claim, mv),
        Action::Resign => true,
    }
}

/// One visit's play at the board. See the [module documentation](self).
pub struct Play {
    pace: Pace,
    /// The session of the match played.
    session: u64,
    /// Ticks of play so far.
    ticks: u64,
    /// Ticks into the turn.
    into: u64,
    /// In a two-Clock match, the bird this Clock searches for. `None` when
    /// both birds play locally.
    local_bird: Option<Bird>,
    /// Validated-on-delivery moves queued from the peer Clock, keyed by the
    /// game's pre-action revision count.
    remote_moves: VecDeque<(u32, Action)>,
    turn: Turn,
}

#[derive(Clone, Copy)]
struct Planned {
    revision: Revision,
    action: Action,
}

impl From<Decision> for Planned {
    fn from(decision: Decision) -> Self {
        Self {
            revision: decision.revision,
            action: decision.action,
        }
    }
}

enum Turn {
    /// The search for the action.
    Searching(Background<Search>),
    /// The search has finished, and the bird waits to reach for its piece.
    Decided(Decision),
    /// Waiting for the peer Clock's bird to announce its action at
    /// `expected_actions`.
    WaitingRemote {
        expected_actions: u32,
        waited_ticks: u64,
    },
    /// The bird reaches for its piece, and acts at the end of the turn.
    Reaching(Planned),
    /// The game has ended, or the match is no longer the one in hand.
    Over,
}

impl Play {
    /// Begins play once the birds have set up the board for `current`, the
    /// match their visit was admitted to.
    pub fn begin(current: &Match, pace: Pace) -> Self {
        Self::begin_with_role(current, pace, None, VecDeque::new())
    }

    /// Begins play for a two-Clock match where only `local_bird` searches on
    /// this Clock and the opponent bird's actions arrive from the peer Clock.
    pub fn begin_remote(
        current: &Match,
        pace: Pace,
        local_bird: Bird,
        remote_moves: VecDeque<(u32, Action)>,
    ) -> Self {
        Self::begin_with_role(current, pace, Some(local_bird), remote_moves)
    }

    fn begin_with_role(
        current: &Match,
        pace: Pace,
        local_bird: Option<Bird>,
        remote_moves: VecDeque<(u32, Action)>,
    ) -> Self {
        assert!(
            0 < pace.reach && pace.reach < pace.turn,
            "a bird knows its action within its turn"
        );
        Self {
            pace,
            session: current.seed,
            ticks: 0,
            into: 0,
            local_bird,
            remote_moves,
            turn: Self::next_turn(current, pace, local_bird),
        }
    }

    /// The bird this Clock computes moves for, or `None` when both play locally.
    pub fn local_bird(&self) -> Option<Bird> {
        self.local_bird
    }

    /// Queues an action received from the peer Clock for the game state at
    /// `actions`.
    pub fn push_remote_move(&mut self, actions: u32, action: Action) {
        if self.remote_moves.len() >= MAX_QUEUED_REMOTE_MOVES
            || self.remote_moves.iter().any(|(a, _)| *a == actions)
        {
            return;
        }
        self.remote_moves.push_back((actions, action));
    }

    /// Plays one tick of the visit and returns what the birds do in it, if
    /// anything. The host calls this for each tick that both birds are at
    /// the board: not while the Clock is paused, nor for a step that takes no
    /// time. Play stops for good once the game has ended, however it ended,
    /// or once the match is no longer the one in hand.
    pub fn tick(&mut self, exhibition: &mut Exhibition) -> Option<Event> {
        let session = self.session;
        let Some(current) = exhibition
            .current
            .as_mut()
            .filter(|current| current.seed == session && current.game.outcome().is_none())
        else {
            self.turn = Turn::Over;
            return None;
        };
        if matches!(self.turn, Turn::Over) {
            return None;
        }
        if let Turn::WaitingRemote {
            expected_actions,
            waited_ticks,
        } = &mut self.turn
        {
            let expected = *expected_actions;
            while self
                .remote_moves
                .front()
                .is_some_and(|(actions, _)| *actions < expected)
            {
                self.remote_moves.pop_front();
            }
            if let Some(pos) = self
                .remote_moves
                .iter()
                .position(|(actions, _)| *actions == expected)
            {
                let (_, action) = self
                    .remote_moves
                    .remove(pos)
                    .expect("queued remote move exists");
                self.ticks += 1;
                if !is_action_legal(&current.game, action) {
                    self.turn = Turn::Over;
                    return None;
                }
                self.into = self.pace.turn - self.pace.reach;
                self.turn = Turn::Reaching(Planned {
                    revision: current.game.revision(),
                    action,
                });
                let bird = current.bird(current.game.position().side_to_move());
                return Some(Event::Reach { bird, action });
            }
            self.ticks += 1;
            *waited_ticks += 1;
            if *waited_ticks >= REMOTE_TURN_TIMEOUT_TICKS {
                self.turn = Turn::Over;
            }
            return None;
        }
        self.ticks += 1;
        self.into += 1;
        let reach_at = self.pace.turn - self.pace.reach;
        if self.into < reach_at {
            if let Turn::Searching(search) = &mut self.turn {
                // A tick that waited here for the quota in hand would hold
                // up its frame whenever the host runs two ticks in one.
                let report = search.advance();
                if report.finished {
                    self.turn = Turn::Decided(report.output);
                }
            }
            None
        } else if self.into == reach_at {
            let planned = match mem::replace(&mut self.turn, Turn::Over) {
                // What the quotas set going by now found, which is the same
                // on any machine.
                Turn::Searching(mut search) => Planned::from(search.wait().output),
                Turn::Decided(decision) => Planned::from(decision),
                Turn::WaitingRemote { .. } | Turn::Reaching(_) | Turn::Over => {
                    unreachable!("a turn reaches once")
                }
            };
            self.turn = Turn::Reaching(planned);
            let bird = current.bird(current.game.position().side_to_move());
            Some(Event::Reach {
                bird,
                action: planned.action,
            })
        } else if self.into < self.pace.turn {
            None
        } else {
            self.into = 0;
            let Turn::Reaching(planned) = mem::replace(&mut self.turn, Turn::Over) else {
                unreachable!("a bird reaches before it acts");
            };
            let color = current.game.position().side_to_move();
            // A decision made for another state of the game is refused, and
            // play stops.
            let transition = current
                .game
                .apply(planned.revision, color, planned.action)
                .ok()?;
            self.turn = Self::next_turn(current, self.pace, self.local_bird);
            Some(Event::Act {
                bird: current.bird(color),
                action: planned.action,
                transition,
            })
        }
    }

    /// The action that the bird to move is reaching to take, from when it
    /// knows it until it takes it.
    pub fn reaching(&self) -> Option<Action> {
        match self.turn {
            Turn::Reaching(planned) => Some(planned.action),
            _ => None,
        }
    }

    /// Whether the next tick ends the turn with the action the bird to move
    /// is reaching to take.
    pub fn acts_next(&self) -> bool {
        matches!(self.turn, Turn::Reaching(_)) && self.into + 1 >= self.pace.turn
    }

    /// Whether play has stopped: the game has ended, or the match is no
    /// longer the one in hand.
    pub fn is_over(&self) -> bool {
        matches!(self.turn, Turn::Over)
    }

    /// Ticks of play so far.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Starts the next turn for `current`: either a local search or waiting on
    /// the peer Clock's bird.
    fn next_turn(current: &Match, pace: Pace, local_bird: Option<Bird>) -> Turn {
        if current.game.outcome().is_some() {
            return Turn::Over;
        }
        if let Some(local) = local_bird
            && current.bird(current.game.position().side_to_move()) != local
        {
            return Turn::WaitingRemote {
                expected_actions: current.game.revision().actions,
                waited_ticks: 0,
            };
        }
        Self::search(current, pace)
    }

    /// The search for the next action of `current`, or nothing to do once
    /// its game has ended.
    fn search(current: &Match, pace: Pace) -> Turn {
        match SearchJob::new(
            &current.game,
            current.search_settings(),
            current.search_seed(),
        ) {
            Some(job) => Turn::Searching(Background::start(Search(job), pace.quota)),
            None => Turn::Over,
        }
    }
}

/// A search for an action, as work for a thread.
struct Search(SearchJob);

impl Steps for Search {
    type Output = Decision;

    fn step(&mut self) {
        self.0.step();
    }

    fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    fn output(&self) -> Decision {
        self.0
            .decision()
            .copied()
            .unwrap_or_else(|| self.0.best_so_far())
    }
}

/// A seed for `index` drawn from `seed`, by SplitMix64's step, which spreads
/// nearby inputs far apart and gives the same result on every machine.
fn mix(seed: u64, index: u64) -> u64 {
    let mut z = seed.wrapping_add(index.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
