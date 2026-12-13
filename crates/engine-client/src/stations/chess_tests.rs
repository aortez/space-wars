use super::*;
use chess::{Command as Choice, Invitation, Offer};
use engine_chess::{Color, Outcome};
use engine_chess_save::station::{Entry, Match, Play, Preset, Seat, Side, Turn};
use std::{fs, process, thread};

fn setup(root: &Path, name: &str, host: Option<u16>) -> u16 {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let saved = host
        .map(|port| format!("\n[[saved]]\nname = 'Host'\naddress = '127.0.0.1:{port}'"))
        .unwrap_or_default();
    fs::write(
        path.join("stations.toml"),
        format!("loopback_only = true\nname = '{name}'\nport = {port}{saved}"),
    )
    .unwrap();
    fs::write(path.join(engine_chess_save::FILE_NAME), b"local game").unwrap();
    port
}

fn wait(w: &Worker, condition: impl Fn(&View) -> bool) -> View {
    let start = Instant::now();
    loop {
        let view = w.snapshot();
        if condition(&view) {
            return view;
        }
        assert!(
            !w.stopped() && start.elapsed() < Duration::from_secs(8),
            "station {}: {} {:?}, connected={} active={} error={:?} tip={:?} invitation={:?}",
            view.name,
            view.status,
            view.members,
            view.chess.connected,
            view.chess.active,
            view.chess.error,
            view.chess
                .saved
                .as_ref()
                .map(|m| (m.tip().actions, m.pending())),
            view.chess.invitation
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn host(root: &Path) -> (Worker, u16) {
    let port = setup(root, "Host", None);
    let w = Worker::start(root.join("Host"));
    wait(&w, |v| v.name == "Host");
    (w, port)
}

fn join(root: &Path, name: &str) -> Worker {
    let w = Worker::start(root.join(name));
    let view = wait(&w, |v| !v.stations.is_empty());
    assert!(w.send(Command::Join(view.stations[0].0.clone())));
    w
}

fn admit(w: &Worker, name: &str) {
    let (id, peer) = wait(w, |v| v.request.is_some()).request.unwrap();
    assert_eq!(peer, name);
    assert!(w.send(Command::Decide(id, true)));
    wait(w, |v| v.members.contains(&peer));
}

fn choose(w: &Worker, c: Choice) {
    assert!(w.send(Command::Chess(c)));
}

fn invite(w: &Worker, to: &str, game: u64, replace: bool) {
    choose(
        w,
        Choice::Invite {
            opponent: to.into(),
            offer: Offer {
                game,
                seed: 42,
                side: Side::White,
                player: Seat::Human,
                time: Preset::FivePlusThree,
            },
            replace,
        },
    );
}

fn accept(w: &Worker, game: u64) {
    let view = wait(
        w,
        |v| matches!(&v.chess.invitation,Some((_,o,Invitation::Received)) if o.game==game),
    );
    choose(
        w,
        Choice::Accept {
            request: view.chess.request,
            player: Seat::EasyComputer,
            replace: false,
        },
    );
}

fn at(w: &Worker, actions: u32) -> Arc<Match> {
    wait(w, |v| {
        v.chess.connected
            && v.chess
                .saved
                .as_ref()
                .is_some_and(|m| m.tip().actions == actions && !m.pending())
    })
    .chess
    .saved
    .unwrap()
}

fn movement(m: &Match, text: &str) -> Turn {
    Turn {
        before: m.tip(),
        entry: Entry {
            actor: m.local(),
            elapsed_ms: Some(12000),
            play: Play::Move { text: text.into() },
        },
    }
}

// The other process runs the production client worker with an independent
// config directory. No in-process queue or shared memory bridges the two.
#[test]
fn separate_process_rejoins_after_unacknowledged_turn() {
    const CHILD: &str = "SPACEWARS_CHESS_WORKER_TEST_DIR";
    if let Some(directory) = std::env::var_os(CHILD) {
        let root = Path::new(&directory);
        let second = Match::load(&root.join("Guest")).unwrap().is_some();
        let guest = join(root, "Guest");
        wait(&guest, |v| v.members.len() == 2);
        if second {
            choose(&guest, Choice::Resume { game: 7 });
            let m = at(&guest, 3);
            choose(&guest, Choice::Play(movement(&m, "d8h4")));
            let m = at(&guest, 4);
            assert_eq!(
                m.game().outcome(),
                Some(Outcome::Checkmate {
                    winner: Color::Black
                })
            );
            assert_eq!(m.clocks().unwrap().white, Duration::from_secs(282));
        } else {
            accept(&guest, 7);
            let m = at(&guest, 1);
            choose(&guest, Choice::Play(movement(&m, "e7e5")));
            at(&guest, 2);
        }
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (first, port) = host(root);
    setup(root, "Guest", Some(port));
    let start_guest = || {
        process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "stations::tests::matches::separate_process_rejoins_after_unacknowledged_turn",
                "--nocapture",
            ])
            .env(CHILD, root)
            .spawn()
            .unwrap()
    };
    let mut process = start_guest();
    admit(&first, "Guest");
    invite(&first, "Guest", 7, false);
    let m = at(&first, 0);
    choose(&first, Choice::Play(movement(&m, "f2f3")));
    assert!(process.wait().unwrap().success());
    wait(&first, |v| v.members.is_empty());
    first.show(false);
    while !first.stopped() {
        thread::sleep(Duration::from_millis(10));
    }
    // Crash boundary after commit, before the write to TCP.
    let dir = root.join("Host");
    let mut m = Match::load(&dir).unwrap().unwrap();
    assert_eq!(m.tip().actions, 2);
    m.commit(&movement(&m, "g2g4")).unwrap();
    m.save(&dir).unwrap();
    let second = Worker::start(dir.clone());
    wait(&second, |v| v.name == "Host");
    let mut process = start_guest();
    admit(&second, "Guest");
    choose(&second, Choice::Resume { game: 7 });
    assert!(process.wait().unwrap().success());
    let a = Match::load(&dir).unwrap().unwrap();
    let b = Match::load(&root.join("Guest")).unwrap().unwrap();
    assert_eq!(a.tip(), b.tip());
    assert_eq!(a.tip().actions, 4);
    assert_eq!(a.clocks(), b.clocks());
    assert!(!a.pending() && !b.pending());
    for name in ["Host", "Guest"] {
        assert_eq!(
            fs::read(root.join(name).join(engine_chess_save::FILE_NAME)).unwrap(),
            b"local game"
        );
    }
}

#[test]
fn guests_play_through_host_pause_and_retry_a_failed_write() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (host, port) = host(root);
    setup(root, "First", Some(port));
    let a = join(root, "First");
    admit(&host, "First");
    setup(root, "Second", Some(port));
    let b = join(root, "Second");
    admit(&host, "Second");
    wait(&a, |v| v.members.len() == 3);
    invite(&a, "Second", 9, false);
    accept(&b, 9);
    let initial = at(&a, 0);
    at(&b, 0);
    choose(
        &a,
        Choice::Pause {
            tip: initial.tip(),
            paused: true,
            partial_ms: 8000,
        },
    );
    wait(&b, |v| v.chess.peer_paused);
    assert_eq!(at(&b, 0).partial_ms(), 8000);
    choose(&a, Choice::Play(movement(&initial, "e2e4")));
    wait(&a, |v| v.chess.error.is_some());
    choose(
        &a,
        Choice::Pause {
            tip: initial.tip(),
            paused: false,
            partial_ms: 8000,
        },
    );
    wait(&b, |v| v.chess.playing());
    let path = root
        .join("Second")
        .join(engine_chess_save::station::FILE_NAME);
    let backup = path.with_extension("checkpoint");
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    choose(&a, Choice::Play(movement(&initial, "e2e4")));
    let failed = wait(&b, |v| v.chess.save_failed);
    assert_eq!(failed.chess.saved.unwrap().tip(), initial.tip());
    assert!(a.snapshot().chess.saved.unwrap().pending());
    fs::remove_dir(&path).unwrap();
    fs::rename(&backup, &path).unwrap();
    choose(&b, Choice::Retry);
    let moved = at(&a, 1);
    assert_eq!(moved.tip(), at(&b, 1).tip());
    assert_eq!(moved.clocks().unwrap().white, Duration::from_secs(291));
    assert!(host.snapshot().chess.saved.is_none());
    assert!(
        !root
            .join("Host")
            .join(engine_chess_save::station::FILE_NAME)
            .exists()
    );
}

#[test]
fn replacement_requires_current_consent_at_both_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (a, port) = host(root);
    setup(root, "Guest", Some(port));
    let b = join(root, "Guest");
    admit(&a, "Guest");
    invite(&a, "Guest", 10, false);
    accept(&b, 10);
    let initial = at(&a, 0);
    at(&b, 0);
    choose(
        &a,
        Choice::Close {
            tip: initial.tip(),
            partial_ms: 250,
        },
    );
    wait(&b, |v| !v.chess.active);
    let saves = || {
        ["Host", "Guest"].map(|dir| {
            fs::read(root.join(dir).join(engine_chess_save::station::FILE_NAME)).unwrap()
        })
    };
    let original = saves();
    invite(&a, "Guest", 11, false);
    wait(&a, |v| v.chess.error.is_some());
    invite(&a, "Guest", 11, true);
    let old = wait(&b, |v| v.chess.invitation.is_some()).chess.request;
    choose(
        &b,
        Choice::Accept {
            request: old,
            player: Seat::Human,
            replace: false,
        },
    );
    wait(&b, |v| v.chess.error.is_some());
    choose(&b, Choice::Decline { request: old });
    wait(&a, |v| v.chess.invitation.is_none());
    invite(&a, "Guest", 11, true);
    let fresh = wait(&b, |v| v.chess.invitation.is_some()).chess.request;
    assert_ne!(old, fresh);
    choose(
        &b,
        Choice::Accept {
            request: old,
            player: Seat::Human,
            replace: true,
        },
    );
    wait(&b, |v| v.chess.error.is_some());
    assert_eq!(original, saves());
    choose(
        &b,
        Choice::Accept {
            request: fresh,
            player: Seat::HardComputer,
            replace: true,
        },
    );
    assert_eq!(at(&a, 0).terms().black, Seat::HardComputer);
    assert_eq!(at(&b, 0).tip().game, 11);
    assert_ne!(original, saves());
}

#[test]
fn guest_cannot_claim_to_be_host_or_send_before_consent() {
    for approved in [false, true] {
        let mut session = Session::default();
        let mut socket = peer(&mut session, false);
        writeln!(socket, "{HELLO}\n{{\"type\":\"join\"}}").unwrap();
        pump(&mut session, |s| s.request().is_some());
        if approved {
            session.decide(session.request().unwrap().0, true, &station("Here"));
        }
        let (from, to) = if approved {
            ("Here", "Peer")
        } else {
            ("Peer", "Here")
        };
        let msg = wire::Message::Chess {
            revision: 1,
            from: from.into(),
            to: to.into(),
            packet: Box::new(chess::Packet::Decline { game: 13 }),
        };
        writeln!(socket, "{}", serde_json::to_string(&msg).unwrap()).unwrap();
        pump(&mut session, Session::idle);
        assert!(session.inbox.is_empty());
    }
}

#[test]
fn only_one_untimed_move_can_wait_for_the_opponent() {
    for time in [Preset::Off, Preset::ThreePlusTwo] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        setup(root, "First", None);
        let path = root.join("First");
        let terms = engine_chess_save::station::Terms {
            game: 1,
            seed: 2,
            white: Seat::Human,
            black: Seat::Human,
            time,
        };
        let saved = Match::new(terms, Side::White, "Other".into()).unwrap();
        saved.save(&path).unwrap();
        let mut room = Room::open(path.clone()).unwrap();
        let mut turn = movement(&saved, "e2e4");
        if time == Preset::Off {
            turn.entry.elapsed_ms = None;
        }
        room.command(Command::Chess(Choice::QueueWhileApart(turn.clone())));
        let after = Match::load(&path).unwrap().unwrap();
        if time == Preset::Off {
            assert_eq!(after.tip().actions, 1);
            assert!(after.pending());
            room.command(Command::Chess(Choice::QueueWhileApart(turn)));
            assert!(room.view().chess.error.is_some());
            assert_eq!(Match::load(&path).unwrap().unwrap(), after);
        } else {
            assert_eq!(after, saved);
            assert!(room.view().chess.error.is_some());
        }
    }
}
