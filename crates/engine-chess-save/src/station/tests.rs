use super::*;
use engine_chess::{DrawReason, Outcome};

fn pair(time: Preset) -> [Match; 2] {
    let terms = Terms {
        game: 31,
        seed: 17,
        white: Seat::EasyComputer,
        black: Seat::HardComputer,
        time,
    };
    [
        Match::new(terms, Side::White, "Bob".into()).unwrap(),
        Match::new(terms, Side::Black, "Alice".into()).unwrap(),
    ]
}

fn movement(m: &Match, text: &str) -> Turn {
    Turn {
        before: m.tip(),
        entry: Entry {
            actor: m.on_move(),
            play: Play::Move {
                text: text.to_owned(),
            },
            elapsed_ms: m.clocks().map(|_| 12000),
        },
    }
}

fn restart(m: &mut Match) {
    let read = Match::decode(&m.encode()).unwrap();
    assert_eq!(*m, read);
    *m = read;
}

#[test]
fn retries_and_restarts_at_each_delivery_boundary() {
    for pattern in 0..256 {
        let [mut w, mut b] = pair(Preset::FivePlusThree);
        for (i, text) in ["f2f3", "e7e5", "g2g4", "d8h4"].into_iter().enumerate() {
            let (sender, peer) = if i % 2 == 0 {
                (&mut w, &mut b)
            } else {
                (&mut b, &mut w)
            };
            let turn = movement(sender, text);
            sender.commit(&turn).unwrap();
            if pattern & (1 << (i * 2)) != 0 {
                restart(sender);
                restart(peer);
            }
            assert!(peer.receive(&sender.last_turn().unwrap()).unwrap());
            if pattern & (2 << (i * 2)) != 0 {
                restart(sender);
                restart(peer);
            }
            assert!(!peer.receive(&turn).unwrap());
            let mut conflict = turn.clone();
            conflict.entry.elapsed_ms = Some(12001);
            assert!(peer.receive(&conflict).is_err());
            sender.acknowledge(peer.tip()).unwrap();
            assert_eq!(sender.game(), peer.game());
            assert_eq!(sender.clocks(), peer.clocks());
        }
        assert_eq!(
            w.game().outcome(),
            Some(Outcome::Checkmate {
                winner: Color::Black
            })
        );
        assert_eq!(w.tip().actions, 4);
        assert_eq!(w.clocks().unwrap().white, Duration::from_secs(282));
        assert_eq!(b.clocks().unwrap().black, Duration::from_secs(282));
    }
}

#[test]
fn pause_and_refusals_never_refund_or_double_charge() {
    let [mut w, mut b] = pair(Preset::FivePlusThree);
    w.hold(8000).unwrap();
    b.hold(8000).unwrap();
    restart(&mut w);
    assert_eq!(w.clocks().unwrap().white, Duration::from_secs(292));
    let valid = movement(&w, "e2e4");
    let old = b.clone();
    for ms in [None, Some(7999), Some(300000), Some(u64::MAX)] {
        let mut bad = valid.clone();
        bad.entry.elapsed_ms = ms;
        assert!(b.receive(&bad).is_err());
    }
    for text in ["e7e5", "a1a8", "xx", "e2e4q"] {
        assert!(b.receive(&movement(&w, text)).is_err());
    }
    let mut bad = valid.clone();
    bad.entry.actor = Side::Black;
    assert!(b.receive(&bad).is_err());
    bad = valid.clone();
    bad.before.game += 1;
    assert!(b.receive(&bad).is_err());
    bad = valid.clone();
    bad.before.actions += 1;
    assert!(b.receive(&bad).is_err());
    bad = valid.clone();
    bad.entry.play = Play::Timeout {};
    assert!(b.receive(&bad).is_err());
    assert_eq!(old, b);
    bad.entry.elapsed_ms = Some(300000);
    b.receive(&bad).unwrap();
    assert_eq!(
        b.game().outcome(),
        Some(Outcome::Timeout {
            winner: Color::Black
        })
    );
    restart(&mut b);
    w.commit(&valid).unwrap();
    assert_eq!(w.clocks().unwrap().white, Duration::from_secs(291));
    assert!(w.acknowledge(b.tip()).is_err());
}

fn play_line(line: &str) -> [Match; 2] {
    let [mut w, mut b] = pair(Preset::Off);
    for (i, text) in line.split_whitespace().enumerate() {
        let (a, b) = if i % 2 == 0 {
            (&mut w, &mut b)
        } else {
            (&mut b, &mut w)
        };
        let turn = movement(a, text);
        a.commit(&turn).unwrap();
        b.receive(&turn).unwrap();
        a.acknowledge(b.tip()).unwrap();
    }
    [w, b]
}

#[test]
fn same_fen_and_revision_do_not_prove_agreement() {
    let [a, _] = play_line("g1f3 g8f6 b1c3 b8c6");
    let [_, mut b] = play_line("b1c3 b8c6 g1f3 g8f6");
    assert_eq!(a.game().position(), b.game().position());
    assert_eq!(a.game().revision(), b.game().revision());
    assert_ne!(a.tip(), b.tip());
    assert!(b.receive(&movement(&a, "e2e4")).is_err());
}

#[test]
fn claim_with_intended_move_is_an_ending() {
    let [mut w, mut b] = play_line("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1");
    let mut turn = movement(&b, "f6g8");
    turn.entry.play = Play::Claim {
        claim: Claim::Threefold,
        intended: Some("f6g8".into()),
    };
    b.commit(&turn).unwrap();
    w.receive(&turn).unwrap();
    restart(&mut w);
    assert_eq!(
        w.game().outcome(),
        Some(Outcome::Draw(DrawReason::ThreefoldClaim))
    );
    assert_eq!(w.game().moves().len(), 7);
}

#[test]
fn off_turn_resignation_requires_a_request_and_loses_to_an_earlier_move() {
    let [mut w, mut b] = pair(Preset::Off);
    let mut resign = movement(&w, "e2e4");
    resign.entry.actor = Side::Black;
    resign.entry.play = Play::Resign {};
    assert!(b.receive(&resign).is_err());
    b.request_resignation().unwrap();
    restart(&mut b);
    let mut raced = b.clone();
    raced.receive(&movement(&w, "d2d4")).unwrap();
    assert!(!raced.resigning());
    assert!(raced.receive(&resign).is_err());
    w.commit(&resign).unwrap();
    restart(&mut w);
    b.receive(&resign).unwrap();
    restart(&mut b);
    assert_eq!(w.game(), b.game());
    assert_eq!(
        w.game().outcome(),
        Some(Outcome::Resignation {
            winner: Color::White
        })
    );
}

#[test]
fn separate_file_replays_and_rejects_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join(crate::FILE_NAME);
    std::fs::write(&local, "local save").unwrap();
    let [m, _] = play_line("e2e4 e7e5");
    m.save(dir.path()).unwrap();
    assert_eq!(Match::load(dir.path()).unwrap(), Some(m.clone()));
    assert_eq!(std::fs::read(&local).unwrap(), b"local save");
    assert!(m.save(&local).is_err());
    for (path, value) in [("version", 2), ("partial_ms", 10)] {
        let mut doc: serde_json::Value = serde_json::from_slice(&m.encode()).unwrap();
        doc[path] = value.into();
        assert!(Match::decode(&serde_json::to_vec(&doc).unwrap()).is_err());
    }
    let text = String::from_utf8(m.encode()).unwrap();
    for bad in [
        text.replace("e2e4", "d2d4"),
        text.replace("e2e4", "a1a8"),
        text.replace("e2e4", "a1"),
    ] {
        assert!(Match::decode(bad.as_bytes()).is_err());
    }
}
