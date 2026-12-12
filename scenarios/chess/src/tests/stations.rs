use super::*;
use crate::station::{Activity, Request};
use engine_chess_save::station::{
    Entry, Match, Play, Preset, Seat, Side, Terms, Turn as NetworkTurn,
};

fn game(local: Side, player: Seat) -> Match {
    Match::new(
        Terms {
            game: 8,
            seed: SEED,
            white: player,
            black: player,
            time: Preset::ThreePlusTwo,
        },
        local,
        "Other".into(),
    )
    .unwrap()
}

#[test]
fn black_sits_at_the_bottom_and_only_plays_black() {
    let mut net = game(Side::Black, Seat::Human);
    let mut state = opened(Players::HOT_SEAT, VIEWS[0]);
    state.open_station(&net);
    state.update_station(&net, Activity::Playing, None);
    assert_eq!(state.controls().cursor(), square("e7"));
    for view in VIEWS {
        state.set_view(view);
        let layout = state.layout();
        assert_eq!(
            layout.neighbour(square("h8"), layout::Toward::Up),
            Some(square("h7"))
        );
        assert_eq!(
            layout.neighbour(square("h8"), layout::Toward::Right),
            Some(square("g8"))
        );
        assert!(layout.clock(Color::Black).min.y < layout.clock(Color::White).min.y);
        tap_square(&mut state, square("e2"));
        assert_eq!(state.controls().selection(), None);
        assert_eq!(state.controls().offers().resign, Some(Color::Black));
        ChessScenario::render_frame(&state);
    }
    net.receive(&NetworkTurn {
        before: net.tip(),
        entry: Entry {
            actor: Side::White,
            play: GameAction::Move(mv("e2e4")).into(),
            elapsed_ms: Some(3000),
        },
    })
    .unwrap();
    state.update_station(&net, Activity::Playing, None);
    tap_square(&mut state, square("e7"));
    tap_square(&mut state, square("e5"));
    let Some(Request::Play(turn)) = state.take_station_request() else {
        panic!("Black's move")
    };
    assert_eq!(turn.entry.actor, Side::Black);
    assert_eq!(turn.entry.play, GameAction::Move(mv("e7e5")).into());
    assert_eq!(state.game().revision().actions, 1);
    net.commit(&turn).unwrap();
    state.update_station(&net, Activity::Held, None);
    assert_eq!(state.game().revision().actions, 2);
    state.close_station();
    assert_eq!(
        state.layout().neighbour(square("a1"), layout::Toward::Up),
        Some(square("a2"))
    );
}

#[test]
fn only_the_mover_can_flag_and_holds_keep_elapsed_time() {
    for side in [Side::White, Side::Black] {
        let m = game(side, Seat::Human);
        let mut state = opened(Players::HOT_SEAT, VIEWS[0]);
        state.open_station(&m);
        state.update_station(&m, Activity::Playing, None);
        ChessScenario::step(&mut state, &[], Duration::from_secs(7));
        state.update_station(&m, Activity::Apart, Some("Apart"));
        ChessScenario::step(&mut state, &[], Duration::from_secs(200));
        assert!(state.take_station_request().is_none());
        if side == Side::White {
            assert_eq!(state.partial_ms(), 7000);
        }
        state.update_station(&m, Activity::Playing, None);
        ChessScenario::step(&mut state, &[], Duration::from_secs(200));
        if side == Side::Black {
            assert!(state.take_station_request().is_none());
        } else {
            let Some(Request::Play(turn)) = state.take_station_request() else {
                panic!("White's timeout")
            };
            assert_eq!(turn.entry.play, Play::Timeout {});
            assert_eq!(turn.entry.elapsed_ms, Some(180000));
        }
    }
}

#[test]
fn computers_search_only_for_their_own_seat_and_do_not_rematch() {
    let mut white = game(Side::White, Seat::EasyComputer);
    let mut black = game(Side::Black, Seat::EasyComputer);
    let [mut a, mut b] = [&white, &black].map(|m| {
        let mut state = opened(Players::HOT_SEAT, VIEWS[0]);
        state.open_station(m);
        step(&mut state, &[]);
        assert!(state.search().is_none());
        state.update_station(m, Activity::Playing, None);
        state
    });
    for i in 0..600 {
        let (local, other, board, remote) = if i % 2 == 0 {
            (&mut white, &mut black, &mut a, &mut b)
        } else {
            (&mut black, &mut white, &mut b, &mut a)
        };
        step(remote, &[]);
        assert!(remote.search().is_none());
        let turn = (0..180).find_map(|_| {
            step(board, &[]);
            board.take_station_request()
        });
        let Some(Request::Play(turn)) = turn else {
            panic!("computer failed to play at {i}")
        };
        local.commit(&turn).unwrap();
        other.receive(&turn).unwrap();
        local.acknowledge(other.tip()).unwrap();
        assert_eq!(local.game(), other.game());
        board.update_station(local, Activity::Playing, None);
        remote.update_station(other, Activity::Playing, None);
        if local.game().outcome().is_some() {
            break;
        }
    }
    assert!(white.game().outcome().is_some());
    assert_eq!(a.next_game_in(), None);
    assert_eq!(b.next_game_in(), None);
}

#[test]
fn apart_freezes_the_remote_estimate_until_the_mover_reports_again() {
    for actual in [6400, 7200] {
        let mut m = game(Side::Black, Seat::Human);
        let mut state = opened(Players::HOT_SEAT, VIEWS[0]);
        state.open_station(&m);
        state.update_station(&m, Activity::Playing, None);
        ChessScenario::step(&mut state, &[], Duration::from_secs(7));
        let frozen = state.clocks().unwrap();
        assert_eq!(frozen.white, Duration::from_secs(173));
        for _ in 0..3 {
            state.update_station(&m, Activity::Apart, Some("Apart"));
            ChessScenario::step(&mut state, &[], Duration::from_secs(8));
            assert_eq!(state.clocks(), Some(frozen));
            assert_eq!(state.running(), None);
        }
        m.hold(actual).unwrap();
        state.update_station(&m, Activity::Playing, None);
        assert_eq!(state.clocks(), m.clocks());
    }
}
