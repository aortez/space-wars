//! The busy contract between the birds at the chess board and every other
//! visitor and event, each of which would have the scene: while one is
//! there, the other waits.
//!
//! - While any other visitor or an event is in the scene, a visit to the
//!   board is turned away, however it is asked for, and changes nothing.
//! - While the birds are at the board, from their arrival until they and
//!   their board have gone, nothing else comes, however it is asked for,
//!   and the visit goes on. A player who would join is the one exception:
//!   the press sends the birds home, as Next does.
//! - Once the birds have gone, everything can come again.
//!
//! Each visitor and event is a [`Rival`]. A new event kind has to say how it
//! is seen and why the birds wait for it, or this module does not compile,
//! and it joins the contract's test with every other kind. A visitor that
//! is not an event adds itself to [`Rival`]. A spaceling a Tanks fight left
//! behind is tested where the fight leaves it, in the stranded tests, since
//! only a whole fight leaves one.

use super::*;
use crate::crow::MAX_CROWS;

/// A visitor or an event the birds and their board keep out of the way of,
/// and that keeps out of theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rival {
    /// An event of the catalog, or a visitor that comes as one.
    Event(ClockEventKind),
    /// As many crows as can visit at once.
    Flock,
    /// A player's duck.
    Player,
}

impl Rival {
    /// Every rival: each event of the catalog but Chess, a flock and a
    /// player's duck.
    fn all() -> Vec<Self> {
        ClockEventKind::ALL
            .into_iter()
            .filter(|kind| *kind != ClockEventKind::Chess)
            .map(Self::Event)
            .chain([Self::Flock, Self::Player])
            .collect()
    }

    /// Asks for the rival as a person would, and gives it half a second to
    /// come. True if it came.
    fn bring(self, state: &mut ClockState) -> bool {
        match self {
            Self::Event(kind) => step(state, ClockAction::preview_event(kind)),
            Self::Flock => {
                state.preview_crows(MAX_CROWS);
            }
            Self::Player => step(state, ClockAction::toggle_player_duck(1)),
        }
        ticks(state, 30);
        self.here(state)
    }

    /// Whether the rival is in the scene.
    fn here(self, state: &ClockState) -> bool {
        let under_way = |kind| state.active_event.as_ref().map(|event| event.kind()) == Some(kind);
        match self {
            Self::Event(kind) => match kind {
                ClockEventKind::Duck => state.duck_visit.is_some(),
                ClockEventKind::Crow => state.crow_visit.is_some(),
                ClockEventKind::Spider => state.spider_visit.is_some(),
                ClockEventKind::Chess => state.chess_visit.is_some(),
                ClockEventKind::Falling
                | ClockEventKind::ColorCycle
                | ClockEventKind::Meltdown
                | ClockEventKind::Marquee
                | ClockEventKind::DigitSlide
                | ClockEventKind::Rain
                | ClockEventKind::Snow
                | ClockEventKind::Evergreen
                | ClockEventKind::Explosion
                | ClockEventKind::Aquarium
                | ClockEventKind::CellSwap
                | ClockEventKind::Grass
                | ClockEventKind::SlotMachine
                | ClockEventKind::Coins
                | ClockEventKind::Tanks
                | ClockEventKind::Life
                | ClockEventKind::Cocoa
                | ClockEventKind::Santa
                | ClockEventKind::NewYear
                | ClockEventKind::Calendar
                | ClockEventKind::NightSky
                | ClockEventKind::CountingSheep => under_way(kind),
            },
            Self::Flock => state.crow_states().len() == MAX_CROWS,
            Self::Player => state.player_duck_session().is_some(),
        }
    }

    /// Why a visit to the board is turned away while the rival is there.
    fn refusal(self) -> Refusal {
        match self {
            Self::Event(kind) => match kind {
                ClockEventKind::Duck => Refusal::Duck,
                ClockEventKind::Crow => Refusal::Crow,
                ClockEventKind::Spider => Refusal::Spider,
                ClockEventKind::Chess => Refusal::Busy,
                ClockEventKind::Falling
                | ClockEventKind::ColorCycle
                | ClockEventKind::Meltdown
                | ClockEventKind::Marquee
                | ClockEventKind::DigitSlide
                | ClockEventKind::Rain
                | ClockEventKind::Snow
                | ClockEventKind::Evergreen
                | ClockEventKind::Explosion
                | ClockEventKind::Aquarium
                | ClockEventKind::CellSwap
                | ClockEventKind::Grass
                | ClockEventKind::SlotMachine
                | ClockEventKind::Coins
                | ClockEventKind::Tanks
                | ClockEventKind::Life
                | ClockEventKind::Cocoa
                | ClockEventKind::Santa
                | ClockEventKind::NewYear
                | ClockEventKind::Calendar
                | ClockEventKind::NightSky
                | ClockEventKind::CountingSheep => Refusal::Event,
            },
            Self::Flock => Refusal::Crow,
            Self::Player => Refusal::Player,
        }
    }
}

fn step(state: &mut ClockState, action: engine_common::Action) {
    ClockScenario::step(state, &[action], Duration::ZERO);
}

/// What a person who asked for something was last told.
fn told(state: &ClockState) -> Option<&'static str> {
    state.event_notice.map(|(notice, _)| notice)
}

/// Ticks `state` until its visit to the board has gone.
fn until_gone(state: &mut ClockState, rival: Rival) {
    let mut ticked = 0;
    while state.chess_visit().is_some() {
        ticks(state, 1);
        ticked += 1;
        assert!(ticked < LONGEST, "{rival:?}: the visit never left");
    }
}

/// The moments the birds are asked to make way: as they come, as they
/// play and as they pack up.
const MOMENTS: [&str; 3] = ["arriving", "playing", "packing"];

/// Ticks `state`, whose birds have just come, to `moment`.
fn until(state: &mut ClockState, moment: &str) {
    match moment {
        "arriving" => {}
        "playing" => {
            while state.chess_visit().unwrap().phase() != Phase::Playing {
                ticks(state, 1);
            }
            ticks(state, 60);
        }
        _ => {
            assert!(state.pack_chess_visit(Ending::Next));
            ticks(state, 30);
        }
    }
}

/// The birds and `rival` keep out of each other's way, as the
/// [module documentation](self) says.
fn keep_out_of_each_others_way(rival: Rival, seed: u64) {
    // With the rival in the scene, the birds are turned away and nothing
    // changes.
    let mut state = clock(seed);
    assert!(rival.bring(&mut state), "{rival:?} came");
    turned_away(&mut state, rival.refusal());

    let mut state = clock(seed);
    state.admit_chess_visit().expect("a visit");
    let id = state.chess_visit().unwrap().id();
    if rival == Rival::Player {
        // A player who would join sends the birds home instead.
        assert!(!rival.bring(&mut state), "{rival:?}");
        let visit = state.chess_visit().expect("the visit packing up");
        assert_eq!(visit.ending(), Some(Ending::Player));
        assert_eq!(
            told(&state),
            Some("The birds are packing up their chess board")
        );
    } else {
        // With the birds at the board, the rival does not come, however it
        // is asked for, and the birds stay.
        for moment in MOMENTS {
            until(&mut state, moment);
            let doing = if moment == "packing" {
                "The birds are packing up their chess board"
            } else {
                "The birds are playing chess"
            };
            match rival {
                Rival::Event(kind) => {
                    step(&mut state, ClockAction::preview_event(kind));
                    assert_eq!(told(&state), Some(doing), "{rival:?} {moment}");
                    step(&mut state, ClockAction::trigger_event(kind));
                }
                Rival::Flock => {
                    assert!(!state.preview_crows(MAX_CROWS), "{rival:?} {moment}");
                    assert_eq!(told(&state), Some(doing), "{rival:?} {moment}");
                }
                Rival::Player => unreachable!("a player's press sends the birds home"),
            }
            ticks(&mut state, 30);
            assert!(!rival.here(&state), "{rival:?} came while {moment}");
            assert!(state.crow_states().is_empty(), "{rival:?} {moment}");
            let visit = state.chess_visit().expect("the visit goes on");
            assert_eq!(visit.id(), id, "{rival:?} {moment}");
            assert_eq!(state.event_kind(), Some(ClockEventKind::Chess));
        }
    }
    // Once the birds and their board have gone, the rival comes.
    until_gone(&mut state, rival);
    assert!(
        rival.bring(&mut state),
        "{rival:?} after the birds had gone"
    );
}

#[test]
fn the_birds_and_every_other_visitor_and_event_keep_out_of_each_others_way() {
    for (index, rival) in Rival::all().into_iter().enumerate() {
        keep_out_of_each_others_way(rival, 200 + index as u64);
    }
}
