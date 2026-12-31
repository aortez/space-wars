//! The activities a menu offers (#409): what each would do now, why one
//! can't happen, and numbered requests made at most once.

use super::*;
use crate::activity::{ActivityRequest, ActivityResult, ClockActivity, Outcome, Outlook, Refusal};
use ClockActivity::{Event, PlayDuck, StopPlaying};
use engine_common::ClockEventKind as Kind;

const STILL: Duration = Duration::ZERO;
const TICK: Duration = Duration::from_nanos(16_666_667);

fn config() -> ClockConfig {
    ClockConfig {
        event_profile: ClockEventProfile::Off,
        ..ClockConfig::default()
    }
}

/// A Clock that knows the time, with nothing set to start by itself.
fn ready(seed: u64) -> ClockState {
    let mut state = ClockScenario::init(config(), seed);
    let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
    ClockScenario::step(&mut state, &[reading], STILL);
    state
}

/// Asks for `activity` as request `serial`, from a menu that showed
/// `expected`, and returns the answer.
fn choose(
    state: &mut ClockState,
    serial: u64,
    activity: ClockActivity,
    expected: Outcome,
) -> ActivityResult {
    ask(state, serial, activity, Some(expected))
}

/// Asks for `activity` as request `serial`, from a menu that showed
/// `expected`, or showed it refused, and returns the answer.
fn ask(
    state: &mut ClockState,
    serial: u64,
    activity: ClockActivity,
    expected: Option<Outcome>,
) -> ActivityResult {
    let request = ActivityRequest {
        serial,
        activity,
        expected,
    };
    ClockScenario::step(state, &[ClockAction::activity(request)], STILL);
    state.activity_result(serial).expect("an answer")
}

/// Chooses `activity` as a menu would show it now, which must be ready, and
/// returns what it did.
fn choose_now(state: &mut ClockState, serial: u64, activity: ClockActivity) -> Outcome {
    let outlook = state.activity_outlook(activity);
    let Outlook::Ready(outcome) = outlook else {
        panic!("{activity:?} is {outlook:?}");
    };
    assert_eq!(
        choose(state, serial, activity, outcome),
        ActivityResult::Accepted(outcome),
        "{activity:?}"
    );
    outcome
}

#[test]
fn requests_round_trip_and_malformed_ones_are_refused() {
    let outcomes: Vec<_> = [
        Outcome::Start,
        Outcome::TakeControl,
        Outcome::Current,
        Outcome::Release,
    ]
    .into_iter()
    .chain(
        Kind::ALL
            .into_iter()
            .flat_map(|kind| [Outcome::Join(kind), Outcome::Replace(kind)]),
    )
    .map(Some)
    .chain([None])
    .collect();
    for activity in ClockActivity::all() {
        for &expected in &outcomes {
            for serial in [1, 2, u64::MAX] {
                let request = ActivityRequest {
                    serial,
                    activity,
                    expected,
                };
                assert_eq!(
                    ClockAction::decode(&ClockAction::activity(request)),
                    Some(ClockAction::Activity(request))
                );
            }
        }
    }
    let request = ActivityRequest {
        serial: 7,
        activity: PlayDuck(1),
        expected: Some(Outcome::Start),
    };
    let Action::Scenario { kind, payload } = ClockAction::activity(request) else {
        unreachable!("a scenario action");
    };
    let decode = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = payload.clone();
        change(&mut bytes);
        ClockAction::decode(&Action::scenario(kind, bytes))
    };
    assert_eq!(decode(&|_| {}), Some(ClockAction::Activity(request)));
    assert_eq!(decode(&|bytes| bytes[0] ^= 1), None, "another version");
    assert_eq!(decode(&|bytes| bytes[2..10].fill(0)), None, "number 0");
    assert_eq!(decode(&|bytes| bytes[11] = 0), None, "seat 0");
    assert_eq!(decode(&|bytes| bytes[11] = 3), None, "seat 3");
    assert_eq!(
        decode(&|bytes| bytes[10] = 4),
        None,
        "a preview takes no seat"
    );
    assert_eq!(decode(&|bytes| bytes[10] = 5), None, "no such activity");
    assert_eq!(
        decode(&|bytes| bytes[10..12].copy_from_slice(&[3, Kind::ALL.len() as u8])),
        None,
        "no such event"
    );
    assert_eq!(decode(&|bytes| bytes[13] = 1), None, "Start names no event");
    assert_eq!(
        decode(&|bytes| bytes[12..14].copy_from_slice(&[0, 1])),
        None,
        "refused names nothing"
    );
    assert_eq!(decode(&|bytes| bytes.push(0)), None, "too long");
    assert_eq!(
        decode(&|bytes| {
            bytes.pop();
        }),
        None,
        "too short"
    );
}

#[test]
fn art_studio_invites_a_single_live_spaceling_without_a_duel() {
    use ClockActivity::PreviewSpaceling;
    let mut state = ready(7);
    let event_id = state.event_id();
    let next = state.next_event_tick();
    assert_eq!(choose_now(&mut state, 1, PreviewSpaceling), Outcome::Start);
    let first = state.stranded_state().unwrap().spaceling.unwrap();
    for _ in 0..180 {
        ClockScenario::step(&mut state, &[], TICK);
    }
    let visit = state.stranded_state().unwrap();
    assert_ne!(
        visit.spaceling.as_ref().unwrap().position_milli,
        first.position_milli
    );
    assert_eq!(
        choose_now(&mut state, 2, PreviewSpaceling),
        Outcome::Current
    );
    assert_eq!(state.stranded_state(), Some(visit));
    assert_eq!(state.event_id(), event_id);
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.next_event_tick(), next);
    state.set_aspect_ratio(1.0);
    assert!(state.stranded_state().unwrap().spaceling.is_none());
    assert_eq!(choose_now(&mut state, 3, PreviewSpaceling), Outcome::Start);
}

#[test]
fn a_spaceling_preview_leaves_an_occupied_room_alone() {
    let mut state = ready(3);
    choose_now(&mut state, 1, Event(Kind::Aquarium));
    assert_eq!(
        choose(
            &mut state,
            2,
            ClockActivity::PreviewSpaceling,
            Outcome::Start
        ),
        ActivityResult::Busy(Refusal::SpacelingWaits)
    );
    assert_eq!(state.event_kind(), Some(Kind::Aquarium));
    assert!(state.stranded_state().is_none());
}

#[test]
fn playing_brings_a_duck_in_and_choosing_it_again_keeps_it() {
    let mut state = ready(5);
    assert_eq!(choose_now(&mut state, 1, PlayDuck(1)), Outcome::Start);
    let player = state.player_duck_state().expect("player 1's duck");
    assert_eq!(player.player, 1);
    let sequence = state.player_duck_sequence;
    // Unlike the D key, choosing the duck the seat plays keeps it playing.
    assert_eq!(choose_now(&mut state, 2, PlayDuck(1)), Outcome::Current);
    assert_eq!(state.player_duck_state(), Some(player));
    assert_eq!(state.player_duck_sequence, sequence);
    assert_ne!(
        state.duck_visit.as_ref().unwrap().phase,
        EventPhase::Resetting
    );
}

#[test]
fn a_seat_takes_over_the_visiting_duck_and_the_other_seat_cannot_take_it_or_stop_it() {
    let mut state = ready(7);
    choose_now(&mut state, 1, Event(Kind::Duck));
    assert!(state.duck_state().is_some(), "an automatic duck visits");
    let id = state.event_id();
    assert_eq!(choose_now(&mut state, 2, PlayDuck(2)), Outcome::TakeControl);
    assert_eq!(state.player_duck_state().unwrap().player, 2);
    assert_eq!(state.event_id(), id, "the same visit");
    assert_eq!(
        choose(&mut state, 3, PlayDuck(1), Outcome::TakeControl),
        ActivityResult::Busy(Refusal::PlayerDuck(2))
    );
    assert_eq!(
        choose(&mut state, 4, StopPlaying(1), Outcome::Release),
        ActivityResult::Unavailable(Refusal::NotPlaying(1))
    );
    assert_eq!(state.player_duck_state().unwrap().player, 2);
    assert_ne!(
        state.duck_visit.as_ref().unwrap().phase,
        EventPhase::Resetting
    );
}

#[test]
fn stopping_lets_the_duck_go_once_and_the_seat_can_play_again_after() {
    let mut state = ready(9);
    choose_now(&mut state, 1, PlayDuck(1));
    assert_eq!(choose_now(&mut state, 2, StopPlaying(1)), Outcome::Release);
    assert_eq!(
        state.duck_visit.as_ref().unwrap().phase,
        EventPhase::Resetting
    );
    for (serial, activity) in [(3, StopPlaying(1)), (4, PlayDuck(1))] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Refused(Refusal::Leaving)
        );
        assert_eq!(
            choose(&mut state, serial, activity, Outcome::Release),
            ActivityResult::Busy(Refusal::Leaving)
        );
    }
    for _ in 0..600 {
        if state.duck_visit.is_none() {
            break;
        }
        ClockScenario::step(&mut state, &[], TICK);
    }
    assert!(state.duck_visit.is_none(), "the duck left");
    assert_eq!(choose_now(&mut state, 5, PlayDuck(1)), Outcome::Start);
}

#[test]
fn a_request_is_made_once_and_an_overtaken_one_not_at_all() {
    let mut state = ready(11);
    let rain = ActivityRequest {
        serial: 5,
        activity: Event(Kind::Rain),
        expected: Some(Outcome::Start),
    };
    ClockScenario::step(&mut state, &[ClockAction::activity(rain)], STILL);
    let id = state.event_id();
    // The same request again, as a repeated packet or a second press of a
    // menu that hasn't heard back, starts no second Rain.
    for _ in 0..2 {
        ClockScenario::step(&mut state, &[ClockAction::activity(rain)], STILL);
        assert_eq!(
            state.activity_result(5),
            Some(ActivityResult::Accepted(Outcome::Start))
        );
        assert_eq!(state.event_id(), id);
    }
    // One a later request overtook is stale, and changes nothing.
    let overtaken = ActivityRequest {
        serial: 4,
        activity: Event(Kind::Falling),
        expected: Some(Outcome::Replace(Kind::Rain)),
    };
    ClockScenario::step(&mut state, &[ClockAction::activity(overtaken)], STILL);
    assert_eq!(state.activity_result(4), Some(ActivityResult::Stale));
    assert_eq!(
        state.activity_result(5),
        Some(ActivityResult::Accepted(Outcome::Start))
    );
    assert_eq!(state.activity_result(6), None, "not taken yet");
    assert_eq!(
        (state.event_kind(), state.event_id()),
        (Some(Kind::Rain), id)
    );
    assert_eq!(
        choose(
            &mut state,
            6,
            Event(Kind::Falling),
            Outcome::Replace(Kind::Rain)
        ),
        ActivityResult::Accepted(Outcome::Replace(Kind::Rain))
    );
    assert_eq!(state.event_kind(), Some(Kind::Falling));
}

#[test]
fn a_choice_made_from_an_older_picture_is_stale_and_changes_nothing() {
    let mut state = ready(13);
    // The menu showed Falling starting, and a duck coming in for player 1.
    for activity in [Event(Kind::Falling), PlayDuck(1)] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Ready(Outcome::Start)
        );
    }
    // Then Rain began.
    choose_now(&mut state, 1, Event(Kind::Rain));
    let id = state.event_id();
    assert_eq!(
        choose(&mut state, 2, Event(Kind::Falling), Outcome::Start),
        ActivityResult::Stale
    );
    assert_eq!(
        choose(&mut state, 3, PlayDuck(1), Outcome::Start),
        ActivityResult::Stale
    );
    assert_eq!(
        (state.event_kind(), state.event_id()),
        (Some(Kind::Rain), id)
    );
    assert!(state.duck_visit.is_none());

    // The menu showed a duck coming in, and an automatic duck came first.
    let mut state = ready(13);
    choose_now(&mut state, 1, Event(Kind::Duck));
    assert_eq!(
        choose(&mut state, 2, PlayDuck(1), Outcome::Start),
        ActivityResult::Stale
    );
    assert!(state.duck_state().is_some(), "still the automatic duck");
}

#[test]
fn refusals_say_why_and_change_nothing() {
    // Before the clock has word on the time, nothing comes.
    let mut early = ClockScenario::init(config(), 15);
    for activity in [PlayDuck(1), Event(Kind::Rain), Event(Kind::Crow)] {
        assert_eq!(
            early.activity_outlook(activity),
            Outlook::Refused(Refusal::NoTime)
        );
    }
    assert_eq!(
        choose(&mut early, 1, PlayDuck(1), Outcome::Start),
        ActivityResult::Unavailable(Refusal::NoTime)
    );

    // While the time is unknown, events on the digits wait, and the duck
    // and the visitors still come.
    let mut state = ClockScenario::init(
        ClockConfig {
            events: ClockEvents {
                grass: false,
                ..config().events
            },
            ..config()
        },
        15,
    );
    ClockScenario::step(&mut state, &[ClockAction::set_time_unknown()], STILL);
    let arena = state.arena_accounting();
    assert_eq!(
        choose(&mut state, 1, Event(Kind::Falling), Outcome::Start),
        ActivityResult::Unavailable(Refusal::TimeUnknown)
    );
    assert_eq!(
        Refusal::TimeUnknown.text(),
        "Digit events wait until the clock knows the time"
    );
    // Grass seeds only while its switch is on.
    assert_eq!(
        choose(&mut state, 2, Event(Kind::Grass), Outcome::Start),
        ActivityResult::Unavailable(Refusal::GrassOff)
    );
    for activity in [PlayDuck(1), Event(Kind::Crow), Event(Kind::Rain)] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Ready(Outcome::Start),
            "{activity:?}"
        );
    }
    // The menu says why, so nothing is said over the scene, and neither
    // refusal was the arena's.
    assert_eq!(state.event_kind(), None);
    assert_eq!(state.event_notice, None);
    assert_eq!(state.grass_refusal, None);
    assert_eq!(state.arena_accounting(), arena);
}

#[test]
fn the_chess_birds_keep_their_scene_from_the_menu_and_the_d_key_still_sends_them_home() {
    let mut state = ready(17);
    assert_eq!(
        choose_now(&mut state, 1, Event(Kind::Chess)),
        Outcome::Start
    );
    let refusal = Refusal::ChessVisit { packing: false };
    for activity in [
        PlayDuck(1),
        Event(Kind::Rain),
        Event(Kind::Crow),
        Event(Kind::Duck),
    ] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Refused(refusal),
            "{activity:?}"
        );
    }
    assert_eq!(
        choose(&mut state, 2, PlayDuck(1), Outcome::Start),
        ActivityResult::Busy(refusal)
    );
    assert!(!state.chess_visit().unwrap().packing());
    ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], STILL);
    assert!(state.chess_visit().unwrap().packing());
    assert_eq!(
        state.activity_outlook(PlayDuck(1)),
        Outlook::Refused(Refusal::ChessVisit { packing: true })
    );
}

#[test]
fn tanks_and_a_players_duck_keep_what_they_hold() {
    let mut state = ready(19);
    choose_now(&mut state, 1, Event(Kind::Tanks));
    assert_eq!(
        state.activity_outlook(Event(Kind::Cocoa)),
        Outlook::Refused(Refusal::Tanks),
        "cocoa still stays excluded from Tanks"
    );
    for activity in [PlayDuck(1), PlayDuck(2), Event(Kind::Duck)] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Ready(Outcome::Join(Kind::Tanks)),
            "{activity:?} can join a live Tanks duel"
        );
    }
    for activity in [Event(Kind::Crow), Event(Kind::Spider)] {
        assert_eq!(
            state.activity_outlook(activity),
            Outlook::Ready(Outcome::Start),
            "{activity:?} can join a live Tanks duel"
        );
    }

    let mut state = ready(19);
    choose_now(&mut state, 1, PlayDuck(1));
    assert_eq!(
        state.activity_outlook(Event(Kind::Duck)),
        Outlook::Refused(Refusal::PlayerDuck(1)),
    );
    assert_eq!(
        state.activity_outlook(Event(Kind::Tanks)),
        Outlook::Ready(Outcome::Start),
        "Tanks can start on the player duck's course"
    );
    // A visit to the board turned away is kept with why, as for a preview,
    // and a look at the menu keeps nothing.
    let refusal = Refusal::Chess(chess::Refusal::Player);
    assert_eq!(
        state.activity_outlook(Event(Kind::Chess)),
        Outlook::Refused(refusal)
    );
    assert_eq!(state.chess_refused, None);
    assert_eq!(
        ask(&mut state, 2, Event(Kind::Chess), None),
        ActivityResult::Busy(refusal)
    );
    assert_eq!(
        state.chess_refused.map(|record| record.refusal),
        Some(chess::Refusal::Player.published())
    );
    assert_eq!(
        state.activity_outlook(PlayDuck(2)),
        Outlook::Refused(Refusal::PlayerDuck(1))
    );
}

#[test]
fn a_deliberate_choice_replaces_an_ordinary_event_and_a_visitor_comes_beside_it() {
    let mut state = ready(21);
    choose_now(&mut state, 1, Event(Kind::Rain));
    assert_eq!(choose_now(&mut state, 2, Event(Kind::Crow)), Outcome::Start);
    assert_eq!(state.event_kind(), Some(Kind::Rain), "the crow came beside");
    assert_eq!(
        choose(&mut state, 3, Event(Kind::Crow), Outcome::Start),
        ActivityResult::Busy(Refusal::Crow)
    );
    assert_eq!(
        choose_now(&mut state, 4, Event(Kind::Falling)),
        Outcome::Replace(Kind::Rain)
    );
    assert_eq!(state.event_kind(), Some(Kind::Falling));
}

#[test]
fn a_duck_comes_into_each_event_as_its_outlook_says() {
    for kind in [
        Kind::Rain,
        Kind::Falling,
        Kind::Meltdown,
        Kind::Explosion,
        Kind::Coins,
        Kind::Aquarium,
        Kind::ColorCycle,
        Kind::Marquee,
        Kind::CellSwap,
        Kind::SlotMachine,
        Kind::DigitSlide,
    ] {
        let mut state = ready(23);
        choose_now(&mut state, 1, Event(kind));
        for _ in 0..30 {
            ClockScenario::step(&mut state, &[], TICK);
        }
        // Playing checks, as it goes, that it does what the outlook said.
        match choose_now(&mut state, 2, PlayDuck(1)) {
            Outcome::Join(joined) => {
                assert_eq!(joined, kind);
                assert_eq!(state.event_kind(), Some(kind), "{kind:?} goes on");
            }
            Outcome::Replace(replaced) => {
                assert_eq!(replaced, kind);
                assert_eq!(state.event_kind(), None, "{kind:?} ended");
            }
            Outcome::Start => {
                assert_eq!(state.event_kind(), Some(kind), "beside {kind:?}");
            }
            other => panic!("{kind:?}: {other:?}"),
        }
        assert_eq!(state.player_duck_state().unwrap().player, 1, "{kind:?}");
    }
}

#[test]
fn a_seat_brings_its_own_duck_in_as_the_automatic_one_fades_out() {
    let mut state = ready(25);
    choose_now(&mut state, 1, Event(Kind::Duck));
    for _ in 0..events::duck::DUCK_TICKS + 600 {
        if state
            .duck_visit
            .as_ref()
            .is_some_and(|duck| duck.phase == EventPhase::Resetting)
        {
            break;
        }
        ClockScenario::step(&mut state, &[], TICK);
    }
    let duck = state.duck_visit.as_ref().expect("the automatic duck");
    assert_eq!(
        (duck.phase, duck.player_session()),
        (EventPhase::Resetting, None)
    );
    // Too late to take it over, so the seat's own duck comes in.
    assert_eq!(choose_now(&mut state, 2, PlayDuck(1)), Outcome::Start);
    assert_eq!(state.player_duck_state().unwrap().player, 1);
}

#[test]
fn a_choice_its_menu_showed_refused_is_told_why_or_is_stale_once_it_can_happen() {
    let mut state = ready(27);
    choose_now(&mut state, 1, Event(Kind::Crow));
    assert_eq!(
        state.activity_outlook(Event(Kind::Crow)),
        Outlook::Refused(Refusal::Crow)
    );
    assert_eq!(
        ask(&mut state, 2, Event(Kind::Crow), None),
        ActivityResult::Busy(Refusal::Crow)
    );
    // Rain could start, though the menu showed it refused: the person who
    // chose it never saw what it would do.
    assert_eq!(
        ask(&mut state, 3, Event(Kind::Rain), None),
        ActivityResult::Stale
    );
    assert_eq!(state.event_kind(), None);
}
