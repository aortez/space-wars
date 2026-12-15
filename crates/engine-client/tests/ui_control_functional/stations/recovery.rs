use super::*;
use engine_chess_save::station::Match;

fn saved(h: &FunctionalHarness) -> Match {
    Match::load(&h.run_path().join("config")).unwrap().unwrap()
}

// Leave the survivor on its board throughout. Restart only the other process,
// and use the normal settings menu to reconnect the two.
fn interrupt(white: &mut FunctionalHarness, black: &mut FunctionalHarness, restart_white: bool) {
    let (restart, survivor) = if restart_white {
        (&mut *white, &mut *black)
    } else {
        (&mut *black, &mut *white)
    };
    tap_chess(restart, "menu");
    let held = chess_status(survivor, |s| s["station"]["peer_paused"] == true);
    chess_status(restart, |s| s["clock"] == held["clock"]);
    let before = saved(survivor);
    assert_eq!(saved(restart).tip(), before.tip());
    assert_eq!(saved(restart).clocks(), before.clocks());
    reopen_stations(restart);
    chess_status(survivor, |s| s["station"]["apart"] == true);
    let playing = survivor.state();
    survivor.pause_guarded(&playing);
    let paused = wait(survivor, |s| s.screen == UiScreen::PauseMain);
    let settings = survivor.activate_guarded("pause.sound", &paused);
    survivor.activate_guarded("settings.stations", &settings);
    wait(survivor, |s| {
        control_value(s, "stations.name") == Some(survivor.test_name)
    });

    join(black, "Host");
    choose(white, "stations.accept.");
    for h in [&mut *white, &mut *black] {
        let connected = status(h, "Connected · Host · Second");
        if connected.screen == UiScreen::LauncherStations {
            open_chess(h);
            tap_chess(h, "station-game");
        } else {
            let settings = h.activate("stations.back", Some(connected.screen), None);
            let pause = h.activate_guarded("sound.back", &settings);
            h.activate_guarded("pause.resume", &pause);
            tap_chess(h, "menu");
        }
        tap_chess(h, "resume-station");
    }
    for h in [white, black] {
        let resumed = chess_status(h, |s| {
            s["station"]["apart"] == false && s["clock"]["running"].is_string()
        });
        assert_eq!(resumed["position"], held["position"]);
        assert_eq!(resumed["actions"], held["actions"]);
        let now = saved(h);
        assert_eq!(now.tip(), before.tip());
        assert_eq!(now.clocks(), before.clocks());
    }
}

#[test]
#[ignore = "two graphical clients with four independent mid-game restarts"]
fn restart_either_client_on_each_colours_turn() {
    let (mut white, port) = open("Host", None);
    let (mut black, _) = open("Second", Some(port));
    join(&mut black, "Host");
    choose(&mut white, "stations.accept.");
    open_chess(&mut white);
    open_chess(&mut black);
    for id in ["new-game", "station-new", "time.next", "invite"] {
        tap_chess(&mut white, id);
    }
    tap_chess(&mut black, "invitation");
    tap_chess(&mut black, "accept");
    for h in [&white, &black] {
        chess_status(h, |s| s["clock"]["running"] == "white");
    }
    // Two restarts of White, then two of Black. Each restarts once
    // while on move and once while waiting for the other player.
    for (i, text) in ["e2e4", "e7e5", "f1c4", "b8c6", "d1h5", "g8f6", "h5f7"]
        .iter()
        .enumerate()
    {
        let h = if i % 2 == 0 { &mut white } else { &mut black };
        for square in [&text[..2], &text[2..]] {
            tap_chess(h, &format!("square.{square}"));
        }
        for h in [&white, &black] {
            let s = chess_status(h, |s| {
                s["actions"] == i + 1 && s["station"]["pending"] == false
            });
            assert_eq!(s["last_move"], *text);
            if i == 6 {
                assert_eq!(s["result"], json!({"winner":"white","by":"checkmate"}));
            }
        }
        assert_eq!(saved(&white).tip(), saved(&black).tip());
        if i < 4 {
            interrupt(&mut white, &mut black, i < 2);
        }
    }
    assert_eq!(saved(&white).clocks(), saved(&black).clocks());
}
