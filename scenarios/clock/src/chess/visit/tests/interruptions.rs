//! A visit interrupted at each of its moments, in each way the Clock can
//! come between the birds and their game. A pause and the time changing
//! change nothing at the board. Switching Chess off, Next and a player who
//! would join send the birds home, and a resize takes them away at once.
//! Each leaves the match as its game stood, and the next visit goes on with
//! it as the run would have played it with nothing in the way. A restart
//! starts the run over with no match, and the old run's search cannot touch
//! the new run's game.

use engine_chess::Move;
use engine_common::Action;

use super::*;
use crate::ClockDate;
use crate::chess::{Pace, Play, Turn};

/// Where in a visit an interruption comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    /// A second in: the duck bringing the case, and the crow flying in.
    Arriving,
    /// The case half open.
    Opening,
    /// The pieces half set out.
    Placing,
    /// The first bird to move searching for its action.
    Thinking,
    /// The tick before the first action: the bird leans all the way over
    /// the board, its piece marked.
    Acting,
    /// The tick after the first action, its piece about to set off.
    Acted,
    /// The first move halfway to its square.
    Moving,
    /// Two seconds into the birds' taking in the end of their game, the
    /// fool's mate.
    Reacting,
    /// The pieces half put away, the time for play being up.
    Clearing,
    /// The board half folded up again.
    Closing,
    /// The duck carrying the case out.
    Leaving,
}

const MOMENTS: [Moment; 11] = [
    Moment::Arriving,
    Moment::Opening,
    Moment::Placing,
    Moment::Thinking,
    Moment::Acting,
    Moment::Acted,
    Moment::Moving,
    Moment::Reacting,
    Moment::Clearing,
    Moment::Closing,
    Moment::Leaving,
];

/// The ways the Clock can come between the birds and their game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interruption {
    /// Ten seconds of steps that take no time, as while the Clock is
    /// paused, with the time of day, the date and the time's source
    /// changing all the while.
    Pause,
    /// The date turning over, the time set well apart as a sync would set
    /// it, and the time unknown for a while, in ticks that move time.
    Time,
    /// Chess switched off in Clock Controls.
    SwitchedOff,
    Next,
    /// A player presses to join.
    Player,
    /// The view changes shape.
    Resize,
    /// The Clock starts over, as Restart in the pause menu has it: the new
    /// run is made while the old one is still there, and has its seed.
    Restart,
}

/// The run every case starts from.
const SEED: u64 = 91;

/// How many moves the next visit plays to show that it goes on as the run
/// would have.
const NEXT: usize = 3;

/// The fool's mate up to Black's mating move, `d8h4`.
const FOOLS_MATE: [&str; 3] = ["f2f3", "e7e5", "g2g4"];

/// Halfway through `phase`.
fn half(phase: Phase) -> u64 {
    phase.ticks().expect("a timed phase") / 2
}

/// A Clock with a visit at the board, ticked to `moment`. At
/// [`Moment::Reacting`], the visit's match is the fool's mate, which Black
/// mates at its first action. For the moments of packing up, the visit's
/// time for play runs out as the birds sit down to play.
fn at(moment: Moment) -> ClockState {
    let mut state = clock(SEED);
    state.admit_chess_visit().expect("a visit");
    if moment == Moment::Reacting {
        let current = state.chess.current.as_mut().expect("a match");
        play_moves(current, &FOOLS_MATE);
    }
    for _ in 0..LONGEST {
        let visit = state.chess_visit().expect("the visit goes on");
        let (phase, ticks_in) = (visit.phase(), visit.ticks());
        let playing = phase == Phase::Playing;
        let play = visit.play();
        let here = match moment {
            Moment::Arriving => phase == Phase::Arriving && visit.age() >= u64::from(FIXED_HZ),
            Moment::Opening => phase == Phase::Opening && ticks_in >= half(Phase::Opening),
            Moment::Placing => phase == Phase::Placing && ticks_in >= half(Phase::Placing),
            Moment::Thinking => play
                .is_some_and(|play| play.ticks() >= 1 && matches!(play.turn, Turn::Searching(_))),
            Moment::Acting => {
                play.is_some_and(Play::acts_next)
                    && visit.reaching.is_some_and(|bird| visit.reached(bird))
            }
            Moment::Acted => visit.moving == Some(0),
            Moment::Moving => visit.moving == Some(MOVE_TICKS / 2),
            Moment::Reacting => {
                let into = 2 * u64::from(FIXED_HZ);
                playing && visit.ended.is_some_and(|ended| visit.age() == ended + into)
            }
            Moment::Clearing => phase == Phase::Clearing && ticks_in >= half(Phase::Clearing),
            Moment::Closing => phase == Phase::Closing && ticks_in >= half(Phase::Closing),
            Moment::Leaving => phase == Phase::Leaving && visit.duck().task() == Task::Taking,
        };
        if here {
            return state;
        }
        let packs = matches!(moment, Moment::Clearing | Moment::Closing | Moment::Leaving);
        if packs && playing && visit.age() < PACK_TICKS - 1 {
            state.chess_visit.as_mut().unwrap().skip_to(PACK_TICKS - 1);
        }
        ticks(&mut state, 1);
    }
    panic!("{moment:?} never came");
}

/// Plays the moves `texts` in `current`'s game.
fn play_moves(current: &mut crate::chess::Match, texts: &[&str]) {
    for text in texts {
        let color = current.game.position().side_to_move();
        let mv = engine_chess::Action::Move(Move::parse(text).unwrap());
        current
            .game
            .apply(current.game.revision(), color, mv)
            .unwrap();
    }
}

/// The moves of the match in hand.
fn moves(state: &ClockState) -> &[Move] {
    game(state.chess()).moves()
}

/// The first `count` moves of match `number` of `state`'s run, as the run
/// plays them with nothing in their way: the first match, or the second
/// after a first that was the fool's mate.
fn reference(state: &ClockState, number: u64, count: usize) -> Vec<Move> {
    let mut exhibition = Exhibition::new(state.chess.seed);
    exhibition.admit();
    if number == 2 {
        let current = exhibition.current.as_mut().unwrap();
        play_moves(current, &FOOLS_MATE);
        play_moves(current, &["d8h4"]);
        exhibition.admit();
    }
    assert_eq!(exhibition.current().unwrap().number(), number);
    let mut play = Play::begin(exhibition.current().unwrap(), Pace::CLOCK);
    for _ in 0..(count as u64 + 1) * Pace::CLOCK.turn {
        if game(&exhibition).moves().len() == count {
            break;
        }
        play.tick(&mut exhibition);
    }
    let moves = game(&exhibition).moves().to_vec();
    assert_eq!(moves.len(), count, "the reference played its moves");
    moves
}

fn step(state: &mut ClockState, action: Action) {
    ClockScenario::step(state, &[action], Duration::ZERO);
}

fn switch_chess(state: &mut ClockState, on: bool) {
    let mut settings = state.settings();
    settings.events.chess = on;
    step(state, ClockAction::configure(settings));
}

fn reading(hour: u8, minute: u8, second: u8) -> ClockReading {
    ClockReading::new(hour, minute, second).unwrap()
}

fn date(day: u8) -> ClockDate {
    ClockDate::new(2026, 11, day).unwrap()
}

/// What the run's chess is, all that Clock publishes of it and the match in
/// hand.
fn chess_of(
    state: &ClockState,
) -> (
    Option<engine_common::ClockChessState>,
    engine_common::ClockChessRunState,
    Option<crate::chess::Match>,
) {
    (
        state.chess_state(),
        state.chess_run_state(),
        state.chess().current().cloned(),
    )
}

/// The Clock held still for ten seconds of steps that take no time, with the
/// time of day, the date and the time's source changing all the while, and
/// then given the time it had. Nothing of the run's chess changes.
fn pause(state: &mut ClockState, what: &str) {
    let before = chess_of(state);
    let readings = [
        ClockAction::set_reading(reading(23, 59, 59).with_date(date(25))),
        ClockAction::set_reading(reading(0, 0, 0).with_date(date(26))),
        ClockAction::set_time_unknown(),
        ClockAction::set_reading(reading(3, 15, 0)),
    ];
    for index in 0..10 * FIXED_HZ as usize {
        step(state, readings[index % readings.len()].clone());
        assert_eq!(chess_of(state), before, "{what}: step {index}");
    }
    step(state, ClockAction::set_reading(reading(10, 8, 0)));
    assert_eq!(chess_of(state), before, "{what}");
}

/// What the host hands the Clock at `tick` of the time changing: the date
/// turning over, the time set well apart a second later, as a sync would
/// set it, then unknown for two seconds.
fn time_at(tick: u64) -> Vec<Action> {
    let set = |reading: ClockReading| vec![ClockAction::set_reading(reading)];
    match tick {
        0 => set(reading(23, 59, 59).with_date(date(25))),
        1 => set(reading(0, 0, 0).with_date(date(26))),
        60 => set(reading(3, 15, 0).with_date(date(26))),
        120 => vec![ClockAction::set_time_unknown()],
        240 => set(reading(10, 9, 0)),
        _ => Vec::new(),
    }
}

/// Ticks `state` and `twin` together, `state` with the time changing if
/// `kind` changes it, until both visits have gone or for a while after the
/// first action. The run's chess is the same in both throughout.
fn in_step(state: &mut ClockState, twin: &mut ClockState, kind: Interruption, what: &str) {
    let enough = SETUP_TICKS + (NEXT as u64 + 1) * Pace::CLOCK.turn;
    for tick in 0..enough {
        if state.chess_visit().is_none() && twin.chess_visit().is_none() {
            break;
        }
        let actions = match kind {
            Interruption::Time => time_at(tick),
            _ => Vec::new(),
        };
        ClockScenario::step(state, &actions, TICK);
        ticks(twin, 1);
        assert_eq!(chess_of(state), chess_of(twin), "{what}: tick {tick}");
    }
}

/// The next visit, which goes on with match `number` as the last visits
/// left it, plays it on as the run would have with nothing in its way.
fn next_visit(state: &mut ClockState, number: u64, what: &str) {
    if let Err(refusal) = state.admit_chess_visit() {
        panic!("{what}: the next visit was turned away: {refusal:?}");
    }
    let current = state.chess().current().unwrap();
    assert_eq!(current.number(), number, "{what}");
    let from = current.game().moves().len();
    let expected = reference(state, number, from + NEXT);
    assert_eq!(current.game().moves(), &expected[..from], "{what}");
    let mut ticked = 0;
    while moves(state).len() < from + NEXT {
        ticks(state, 1);
        ticked += 1;
        assert!(ticked < LONGEST, "{what}: the next visit played too little");
    }
    assert_eq!(moves(state), expected, "{what}");
}

/// A restart at `moment`: the new run has no match and none of the old
/// run's record, and plays its first match as the run plays it with nothing
/// before it. The old run, its search among it, goes on beside it and plays
/// its own match as it would have alone.
fn restart(mut state: ClockState, moment: Moment, what: &str) {
    let mut fresh = clock(SEED);
    let run = fresh.chess_run_state();
    assert_eq!(run.visits, 0, "{what}");
    assert!(run.current_match.is_none(), "{what}");
    assert!(run.last_departure.is_none() && run.last_refusal.is_none());
    assert!(fresh.chess().current().is_none(), "{what}");
    fresh.admit_chess_visit().expect("the new run's visit");
    assert_eq!(fresh.chess().current().unwrap().number(), 1, "{what}");
    assert!(moves(&fresh).is_empty(), "{what}");
    let played = moves(&state).to_vec();
    let mut ticked = 0;
    while moves(&fresh).len() < NEXT {
        ticks(&mut fresh, 1);
        if state.chess_visit().is_some() {
            ticks(&mut state, 1);
        }
        ticked += 1;
        assert!(ticked < LONGEST, "{what}: the new run played too little");
    }
    assert_eq!(moves(&fresh), reference(&fresh, 1, NEXT), "{what}");
    let old = moves(&state);
    if moment == Moment::Reacting {
        assert_eq!(old, played, "{what}");
    } else {
        assert_eq!(old, reference(&state, 1, old.len()), "{what}");
    }
}

/// Interrupts a visit at each moment in the way `kind` does, and checks
/// what of the visit and the match is left, and the next visit.
fn interrupted(kind: Interruption) {
    for moment in MOMENTS {
        let what = format!("{kind:?} at {moment:?}");
        let mut state = at(moment);
        let actions = actions_of(&state);
        let played = moves(&state).to_vec();
        let first = state.chess_visit().unwrap().ending();
        let ending = match kind {
            Interruption::Pause | Interruption::Time => {
                let mut twin = at(moment);
                if kind == Interruption::Pause {
                    pause(&mut state, &what);
                }
                in_step(&mut state, &mut twin, kind, &what);
                continue;
            }
            Interruption::Restart => {
                restart(state, moment, &what);
                continue;
            }
            Interruption::SwitchedOff => {
                switch_chess(&mut state, false);
                Ending::SwitchedOff
            }
            Interruption::Next => {
                step(&mut state, ClockAction::next_event());
                Ending::Next
            }
            Interruption::Player => {
                step(&mut state, ClockAction::toggle_player_duck(1));
                Ending::Player
            }
            Interruption::Resize => {
                let aspect_ratio = state.aspect_ratio();
                state.set_aspect_ratio(aspect_ratio * 0.8);
                Ending::Resized
            }
        };
        // A visit packing up already goes on for the reason it had.
        let ending = first.unwrap_or(ending);
        if kind == Interruption::Resize {
            assert!(state.chess_visit().is_none(), "{what}");
        } else {
            let visit = state.chess_visit().expect("the visit packing up");
            assert!(visit.packing(), "{what}");
            assert_eq!(visit.ending(), Some(ending), "{what}");
        }
        // Nothing more is played, and the birds and their board go, with
        // nothing of them left in the arena.
        let mut ticked = 0;
        while state.chess_visit().is_some() {
            ticks(&mut state, 1);
            ticked += 1;
            assert_eq!(actions_of(&state), actions, "{what}: tick {ticked}");
            assert!(state.player_duck_session().is_none(), "{what}");
            assert!(ticked < LONGEST, "{what}: the visit never left");
        }
        let departure = state.chess_run_state().last_departure.unwrap();
        let cut_short = (kind == Interruption::Resize).then_some(Ending::Resized);
        assert_eq!(
            (departure.ending, departure.cut_short),
            (ending, cut_short),
            "{what}"
        );
        assert!(!state.arena.holds(arena::Owner::Chess), "{what}");
        assert_eq!(own(&state), [], "{what}");
        assert!(within_claims(&state), "{what}");
        // Away from the board, nothing is played, and a player's press while
        // the birds were there brings no duck after they have gone.
        ticks(&mut state, Pace::CLOCK.turn);
        assert_eq!(moves(&state), played, "{what}");
        assert!(state.player_duck_session().is_none(), "{what}");
        if kind == Interruption::SwitchedOff {
            switch_chess(&mut state, true);
        }
        let number = if moment == Moment::Reacting { 2 } else { 1 };
        next_visit(&mut state, number, &what);
    }
}

#[test]
fn each_moment_of_a_visit_comes_as_the_interruptions_have_it() {
    for moment in MOMENTS {
        let mut state = at(moment);
        let visit = state.chess_visit().unwrap();
        let actions = actions_of(&state);
        match moment {
            Moment::Arriving | Moment::Opening | Moment::Placing => {
                assert!(visit.play().is_none(), "{moment:?}");
            }
            Moment::Thinking => assert_eq!(actions, 0, "{moment:?}"),
            Moment::Acting => {
                // The next tick takes the action.
                ticks(&mut state, 1);
                assert_eq!(actions_of(&state), actions + 1, "{moment:?}");
            }
            Moment::Acted | Moment::Moving => assert_eq!(actions, 1, "{moment:?}"),
            Moment::Reacting => {
                assert_eq!(
                    moves(&state).last(),
                    Some(&Move::parse("d8h4").unwrap()),
                    "the mate"
                );
                let current = state.chess().current().unwrap();
                let winner = current.bird(Color::Black);
                assert_eq!(visit.pose(winner, state.chess()), Pose::Won);
                assert!(!visit.packing(), "{moment:?}");
            }
            Moment::Clearing | Moment::Closing | Moment::Leaving => {
                assert_eq!(visit.ending(), Some(Ending::TimeUp), "{moment:?}");
            }
        }
    }
}

#[test]
fn a_pause_at_any_moment_of_a_visit_holds_it_where_it_is() {
    interrupted(Interruption::Pause);
}

#[test]
fn the_time_and_the_date_changing_at_any_moment_of_a_visit_change_nothing_at_the_board() {
    interrupted(Interruption::Time);
}

#[test]
fn chess_switched_off_at_any_moment_sends_the_birds_home_and_the_next_visit_plays_on() {
    interrupted(Interruption::SwitchedOff);
}

#[test]
fn next_at_any_moment_sends_the_birds_home_and_the_next_visit_plays_on() {
    interrupted(Interruption::Next);
}

#[test]
fn a_player_who_would_join_at_any_moment_sends_the_birds_home_and_the_next_visit_plays_on() {
    interrupted(Interruption::Player);
}

#[test]
fn a_resize_at_any_moment_takes_the_birds_away_at_once_and_the_next_visit_plays_on() {
    interrupted(Interruption::Resize);
}

#[test]
fn a_restart_at_any_moment_starts_the_run_over_and_the_old_run_cannot_touch_it() {
    interrupted(Interruption::Restart);
}
