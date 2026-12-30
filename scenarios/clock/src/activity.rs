//! What a person can choose to do in the running Clock (#409): play as the
//! duck from either seat, stop playing, invite a visitor or start an event.
//!
//! Each choice says what it would do now, or why it cannot happen, without
//! changing anything, so a menu can show the choices while the Clock is
//! paused. A numbered request makes a choice at most once, and only while it
//! would still do what its menu showed.

use engine_common::{Action, ClockCalendarBlock, ClockEventKind};

use crate::events::ActiveEvent;
use crate::{CLOCK_ACTION_ACTIVITY, CLOCK_ACTION_VERSION, ClockState, Unavailable, chess};

/// Something a person can choose to do in the Clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockActivity {
    /// Play as the duck from seat 1 or 2: take over the visiting duck, or
    /// bring one in.
    PlayDuck(u8),
    /// The seat stops playing, and its duck leaves as a dismissed duck does.
    StopPlaying(u8),
    /// The deliberate preview of an event: a visitor invited, or an event
    /// started.
    Event(ClockEventKind),
    /// Art Studio can bring in the visitor a Tanks fight can leave behind
    /// without starting a fight or changing the odds of a survivor.
    PreviewSpaceling,
}

/// Where a menu lists an activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityGroup {
    /// Playing as a character, and stopping.
    Play,
    /// The visitors that come in by themselves: the duck, the crow, the
    /// spider and the chess birds.
    Invite,
    /// Every other event.
    Events,
    /// Deliberate visits available only from Art Studio.
    Studio,
}

impl ClockActivity {
    /// Every activity, in the order a menu lists them.
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::PlayDuck(1),
            Self::PlayDuck(2),
            Self::StopPlaying(1),
            Self::StopPlaying(2),
        ]
        .into_iter()
        .chain(ClockEventKind::ALL.into_iter().map(Self::Event))
        .chain([Self::PreviewSpaceling])
    }

    /// Where a menu lists it.
    pub const fn group(self) -> ActivityGroup {
        match self {
            Self::PlayDuck(_) | Self::StopPlaying(_) => ActivityGroup::Play,
            Self::Event(
                ClockEventKind::Duck
                | ClockEventKind::Crow
                | ClockEventKind::Spider
                | ClockEventKind::Chess,
            ) => ActivityGroup::Invite,
            Self::Event(_) => ActivityGroup::Events,
            Self::PreviewSpaceling => ActivityGroup::Studio,
        }
    }

    /// What a menu calls it.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlayDuck(_) => "Duck",
            Self::StopPlaying(_) => "Stop playing",
            Self::Event(kind) => kind.label(),
            Self::PreviewSpaceling => "Spaceling",
        }
    }

    /// The seat it is for, if it is for one.
    pub const fn seat(self) -> Option<u8> {
        match self {
            Self::PlayDuck(seat) | Self::StopPlaying(seat) => Some(seat),
            Self::Event(_) | Self::PreviewSpaceling => None,
        }
    }

    fn encode(self) -> [u8; 2] {
        match self {
            Self::PlayDuck(seat) => [1, seat],
            Self::StopPlaying(seat) => [2, seat],
            Self::Event(kind) => [3, kind as u8],
            Self::PreviewSpaceling => [4, 0],
        }
    }

    fn decode(bytes: [u8; 2]) -> Option<Self> {
        match bytes {
            [1, seat @ 1..=2] => Some(Self::PlayDuck(seat)),
            [2, seat @ 1..=2] => Some(Self::StopPlaying(seat)),
            [3, kind] => event_kind(kind).map(Self::Event),
            [4, 0] => Some(Self::PreviewSpaceling),
            _ => None,
        }
    }
}

/// What a choice would do now, if it can happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Something new comes in beside whatever is here.
    Start,
    /// A player's duck comes into the event under way, which goes on.
    Join(ClockEventKind),
    /// The seat takes over the visiting duck: the same duck, on the same
    /// course.
    TakeControl,
    /// The seat already plays the duck, so nothing changes.
    Current,
    /// The event under way ends, and this one starts.
    Replace(ClockEventKind),
    /// The seat's duck leaves.
    Release,
}

impl Outcome {
    fn encode(self) -> [u8; 2] {
        match self {
            Self::Start => [1, 0],
            Self::Join(kind) => [2, kind as u8],
            Self::TakeControl => [3, 0],
            Self::Current => [4, 0],
            Self::Replace(kind) => [5, kind as u8],
            Self::Release => [6, 0],
        }
    }

    fn decode(bytes: [u8; 2]) -> Option<Self> {
        match bytes {
            [1, 0] => Some(Self::Start),
            [2, kind] => event_kind(kind).map(Self::Join),
            [3, 0] => Some(Self::TakeControl),
            [4, 0] => Some(Self::Current),
            [5, kind] => event_kind(kind).map(Self::Replace),
            [6, 0] => Some(Self::Release),
            _ => None,
        }
    }
}

/// Why a choice cannot happen now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The clock has no word on the time yet.
    NoTime,
    /// The time is unknown, and the event works on the digits.
    TimeUnknown,
    /// The birds are at the chess board, and nothing else comes until they
    /// and their board have gone.
    ChessVisit {
        packing: bool,
    },
    /// The birds come only to a scene they have to themselves, on a stage
    /// that fits their board.
    Chess(chess::Refusal),
    Life,
    LifeWaits,
    Calendar(ClockCalendarBlock),
    Sheep,
    SheepWaits,
    SheepCourse,
    /// Tanks is using the arena.
    Tanks,
    /// Grass seeding is switched off in the Clock's settings.
    GrassOff,
    /// The ceiling is already open.
    CeilingOpen,
    /// A crow is visiting.
    Crow,
    /// The spider is visiting.
    SpiderVisiting,
    /// The spider comes only when no other visitor or event it can't share
    /// the scene with is here.
    SpiderWaits,
    /// The studio starts a spaceling on a quiet clock face.
    SpacelingWaits,
    /// The automatic duck is visiting.
    Duck,
    /// The seat named is playing the duck.
    PlayerDuck(u8),
    /// The arena has no room or no place for it.
    Arena(Unavailable),
    /// The seat named is not playing.
    NotPlaying(u8),
    /// The seat's duck is already leaving.
    Leaving,
}

impl Refusal {
    /// Whether something now in the scene is in the way, rather than the
    /// time, the settings or the room the scene has.
    pub const fn busy(self) -> bool {
        match self {
            Self::Calendar(block) => {
                matches!(block, ClockCalendarBlock::Active | ClockCalendarBlock::Busy)
            }
            Self::NoTime
            | Self::TimeUnknown
            | Self::SheepCourse
            | Self::GrassOff
            | Self::Arena(_)
            | Self::NotPlaying(_)
            | Self::Chess(chess::Refusal::Stage(_) | chess::Refusal::Arena(_)) => false,
            Self::ChessVisit { .. }
            | Self::Chess(_)
            | Self::Life
            | Self::LifeWaits
            | Self::Sheep
            | Self::SheepWaits
            | Self::Tanks
            | Self::CeilingOpen
            | Self::Crow
            | Self::SpiderVisiting
            | Self::SpiderWaits
            | Self::SpacelingWaits
            | Self::Duck
            | Self::PlayerDuck(_)
            | Self::Leaving => true,
        }
    }

    /// What a person who made the choice is told. It says what is in the
    /// way, never that it will soon be gone: while a menu is open, the
    /// Clock is paused.
    pub const fn text(self) -> &'static str {
        match self {
            Self::NoTime => "The clock doesn't have the time yet",
            Self::TimeUnknown => ClockState::TIME_UNKNOWN_NOTICE,
            Self::ChessVisit { packing: false } => "The birds are playing chess",
            Self::ChessVisit { packing: true } => "The birds are packing up their chess board",
            Self::Chess(refusal) => refusal.notice(),
            Self::Tanks => "Tanks is using the arena",
            Self::Calendar(block) => block.notice(),
            Self::Life => "Game of Life is running. Use Next to return to Clock.",
            Self::LifeWaits => "Game of Life waits for a quiet room",
            Self::Sheep => "Counting Sheep is running. Use Next to return to Clock.",
            Self::SheepWaits => "Counting Sheep waits for a quiet room",
            Self::SheepCourse => "The sheep need a clear, dry path across the floor",
            Self::GrassOff => "Future grass seeding is disabled",
            Self::CeilingOpen => "Ceiling opening is already active",
            Self::Crow => "Crow is already visiting",
            Self::SpiderVisiting => "Spider is visiting",
            Self::SpiderWaits => "The spider waits for the visitor or event to finish",
            Self::SpacelingWaits => "The spaceling waits for the visitor or event to finish",
            Self::Duck => "The duck is visiting",
            Self::PlayerDuck(1) => "Player 1 is playing the duck",
            Self::PlayerDuck(_) => "Player 2 is playing the duck",
            Self::Arena(unavailable) => unavailable.notice(),
            Self::NotPlaying(1) => "Player 1 isn't playing",
            Self::NotPlaying(_) => "Player 2 isn't playing",
            Self::Leaving => "The duck is already leaving",
        }
    }
}

/// Whether a choice can happen now, and what it would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outlook {
    Ready(Outcome),
    Refused(Refusal),
}

/// An activity and its outlook, as a menu shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityChoice {
    pub activity: ClockActivity,
    pub outlook: Outlook,
}

/// A numbered request to make a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityRequest {
    /// From 1, and higher than every request before it in the run. A number
    /// already answered is not answered again, nor is a number below it.
    pub serial: u64,
    pub activity: ClockActivity,
    /// What the menu showed the choice would do, or `None` if it showed the
    /// choice refused. A refused choice is still asked of the Clock, which
    /// says why and keeps the record of a refused preview.
    pub expected: Option<Outcome>,
}

impl ActivityRequest {
    const BYTES: usize = 12;

    fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; Self::BYTES] = bytes.try_into().ok()?;
        let serial = u64::from_le_bytes(bytes[..8].try_into().ok()?);
        if serial == 0 {
            return None;
        }
        Some(Self {
            serial,
            activity: ClockActivity::decode([bytes[8], bytes[9]])?,
            expected: match [bytes[10], bytes[11]] {
                [0, 0] => None,
                outcome => Some(Outcome::decode(outcome)?),
            },
        })
    }
}

/// How a request was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityResult {
    /// The choice was made, and did what its menu showed.
    Accepted(Outcome),
    /// Something in the scene is in the way. The scene is unchanged.
    Busy(Refusal),
    /// The time, the settings or the room the scene has don't allow it.
    /// The scene is unchanged.
    Unavailable(Refusal),
    /// The choice would now do something other than what its menu showed,
    /// or could now happen although its menu showed it refused, or a later
    /// request has been answered already. Nothing changed.
    Stale,
}

impl ActivityResult {
    /// What a person who made the choice is told when it was not made.
    pub const fn refusal_text(self) -> Option<&'static str> {
        match self {
            Self::Accepted(_) => None,
            Self::Busy(refusal) | Self::Unavailable(refusal) => Some(refusal.text()),
            Self::Stale => Some("The scene has changed; choose again"),
        }
    }
}

/// The answer to the latest request the run has taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityAnswer {
    pub serial: u64,
    pub result: ActivityResult,
}

impl crate::ClockAction {
    pub fn activity(request: ActivityRequest) -> Action {
        let mut payload = Vec::with_capacity(2 + ActivityRequest::BYTES);
        payload.extend_from_slice(&CLOCK_ACTION_VERSION.to_le_bytes());
        payload.extend_from_slice(&request.serial.to_le_bytes());
        payload.extend_from_slice(&request.activity.encode());
        payload.extend_from_slice(&request.expected.map_or([0, 0], Outcome::encode));
        Action::scenario(CLOCK_ACTION_ACTIVITY, payload)
    }

    /// The request in an activity action's payload, after its version.
    pub(crate) fn decode_activity(payload: &[u8]) -> Option<Self> {
        ActivityRequest::decode(payload).map(Self::Activity)
    }
}

fn event_kind(number: u8) -> Option<ClockEventKind> {
    ClockEventKind::ALL
        .into_iter()
        .find(|kind| *kind as u8 == number)
}

impl ClockState {
    /// Every activity and what it would do now. Asking changes nothing: no
    /// seed is drawn, no refusal is counted and no saved switch moves.
    pub fn activities(&self) -> Vec<ActivityChoice> {
        ClockActivity::all()
            .map(|activity| ActivityChoice {
                activity,
                outlook: self.activity_outlook(activity),
            })
            .collect()
    }

    /// What `activity` would do now, or why it can't happen. It changes
    /// nothing.
    pub fn activity_outlook(&self, activity: ClockActivity) -> Outlook {
        if self.life_active() {
            return Outlook::Refused(Refusal::Life);
        }
        if self.sheep_active() {
            return Outlook::Refused(Refusal::Sheep);
        }
        match activity {
            ClockActivity::PlayDuck(seat) => self.play_duck_outlook(seat),
            ClockActivity::StopPlaying(seat) => self.stop_playing_outlook(seat),
            ClockActivity::PreviewSpaceling => self.spaceling_outlook(),
            ClockActivity::Event(kind) => match self.event_refusal(kind) {
                Some(refusal) => Outlook::Refused(refusal),
                // A deliberate preview replaces the event under way, except a
                // visitor comes in beside it, Duck joins a live Tanks duel,
                // and the chess birds come only to an empty scene.
                None => Outlook::Ready(match self.active_event.as_ref().map(ActiveEvent::kind) {
                    Some(ClockEventKind::Tanks) if kind == ClockEventKind::Duck => {
                        Outcome::Join(ClockEventKind::Tanks)
                    }
                    Some(active) if !Self::comes_beside(kind) => Outcome::Replace(active),
                    _ => Outcome::Start,
                }),
            },
        }
    }

    /// How the request numbered `serial` was answered: its answer, once the
    /// run has taken it, or `Stale` once a later request has been answered
    /// instead. `None` while it has not been taken.
    pub fn activity_result(&self, serial: u64) -> Option<ActivityResult> {
        let answer = self.activity_answer?;
        match answer.serial.cmp(&serial) {
            std::cmp::Ordering::Equal => Some(answer.result),
            std::cmp::Ordering::Greater => Some(ActivityResult::Stale),
            std::cmp::Ordering::Less => None,
        }
    }

    /// Makes the choice `request` names, if it is new and would still do
    /// what its menu showed, and keeps the answer. A refused request leaves
    /// the record a refused preview or duck leaves, without its notice: the
    /// menu says why.
    pub(crate) fn apply_activity(&mut self, request: ActivityRequest) {
        // A request already answered, or overtaken, changes nothing more.
        if self
            .activity_answer
            .is_some_and(|answer| request.serial <= answer.serial)
        {
            return;
        }
        let result = match self.activity_outlook(request.activity) {
            Outlook::Refused(refusal) => {
                self.record_refusal(request.activity, refusal);
                if refusal.busy() {
                    ActivityResult::Busy(refusal)
                } else {
                    ActivityResult::Unavailable(refusal)
                }
            }
            Outlook::Ready(outcome) if request.expected != Some(outcome) => ActivityResult::Stale,
            Outlook::Ready(outcome) => {
                match request.activity {
                    ClockActivity::PlayDuck(seat) => self.play_duck(seat, outcome),
                    ClockActivity::StopPlaying(seat) => self.stop_playing(seat),
                    ClockActivity::Event(kind) => self.begin_preview(kind),
                    ClockActivity::PreviewSpaceling if outcome == Outcome::Start => {
                        self.start_spaceling_preview();
                    }
                    ClockActivity::PreviewSpaceling => (),
                }
                ActivityResult::Accepted(outcome)
            }
        };
        self.activity_answer = Some(ActivityAnswer {
            serial: request.serial,
            result,
        });
    }

    /// The arena counts what it turned away, and a visit to the board that
    /// was turned away is kept with why, as for a preview.
    fn record_refusal(&mut self, activity: ClockActivity, refusal: Refusal) {
        if let Refusal::Arena(_) = refusal {
            self.arena.count_refusal();
        }
        if activity == ClockActivity::Event(ClockEventKind::Chess)
            && !matches!(refusal, Refusal::NoTime | Refusal::TimeUnknown)
            && let Err(refusal) = self.chess_admission()
        {
            self.note_chess_refusal(refusal);
        }
    }

    /// Whether the preview of `kind` comes in beside the event under way
    /// instead of replacing it: a visitor does, and the chess birds come
    /// only when no event is under way.
    pub(crate) const fn comes_beside(kind: ClockEventKind) -> bool {
        matches!(
            kind,
            ClockEventKind::Crow | ClockEventKind::Spider | ClockEventKind::Chess
        )
    }
}
