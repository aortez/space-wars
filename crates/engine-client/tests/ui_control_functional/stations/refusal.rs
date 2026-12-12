use super::*;

// A real client as Black, with a test peer speaking the Stations protocol.
// Reestablish agreement after each rejection and prove that the checkpoint
// and the visible position both stayed at the agreed revision.
#[test]
#[ignore = "graphical client and a loopback Chess peer"]
fn chess_refuses_invalid_turns_from_an_accepted_station() {
    use engine_chess_save::station::{
        Claim, Entry, FILE_NAME, Match, Play, Preset, Seat, Side, Terms, Turn,
    };
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    let game = Match::new(
        Terms {
            game: 17,
            seed: 18,
            white: Seat::Human,
            black: Seat::Human,
            time: Preset::ThreePlusTwo,
        },
        Side::Black,
        "Peer".into(),
    )
    .unwrap();
    let tip = game.tip();
    let (mut h, port) = open_with_game("Host", None, Some(game));
    let mut socket = TcpStream::connect((lan().unwrap_or(Ipv4Addr::LOCALHOST), port)).unwrap();
    socket.set_read_timeout(Some(TRANSITION_TIMEOUT)).unwrap();
    writeln!(
        socket,
        "{}",
        json!({"type":"hello","name":"Peer","port":43587,"version":2})
    )
    .unwrap();
    writeln!(socket, "{}", json!({"type":"join"})).unwrap();
    choose(&mut h, "stations.accept.");
    open_chess(&mut h);
    tap_chess(&mut h, "station-game");
    tap_chess(&mut h, "resume-station");
    let mut input = BufReader::new(socket.try_clone().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(input.read_line(&mut line).unwrap(), 0);
        let msg: Value = serde_json::from_str(&line).unwrap();
        if msg["packet"]["chess"] == "state" {
            assert_eq!(msg["packet"]["tip"], json!(tip));
            break;
        }
    }
    let mut send = |packet: Value| {
        writeln!(
            socket,
            "{}",
            json!({"type":"chess","revision":1,"from":"Peer","to":"Host","packet":packet})
        )
        .unwrap();
    };
    let path = h.run_path().join("config").join(FILE_NAME);
    let original = fs::read(&path).unwrap();
    let valid = Turn {
        before: tip,
        entry: Entry {
            actor: Side::White,
            elapsed_ms: Some(1250),
            play: Play::Move {
                text: "e2e4".into(),
            },
        },
    };
    let mut bad = Vec::new();
    let mut reject = |change: fn(&mut Turn), reason| {
        let mut t = valid.clone();
        change(&mut t);
        bad.push((t, reason));
    };
    let revision = "Unexpected chess revision or sender";
    reject(|t| t.before.game += 1, revision);
    reject(|t| t.before.actions += 1, revision);
    reject(|t| t.before.digest[0] ^= 1, revision);
    reject(
        |t| t.entry.actor = Side::Black,
        "Peer cannot act for the local seat",
    );
    reject(
        |t| {
            t.entry.play = Play::Move {
                text: "e2e5".into(),
            }
        },
        "Illegal chess action",
    );
    reject(
        |t| t.entry.play = Play::Move { text: "bad".into() },
        "Malformed chess move",
    );
    reject(
        |t| {
            t.entry.play = Play::Claim {
                claim: Claim::Threefold,
                intended: None,
            }
        },
        "Illegal chess action",
    );
    reject(
        |t| t.entry.play = Play::Timeout {},
        "Invalid chess clock charge",
    );
    reject(
        |t| t.entry.elapsed_ms = Some(180000),
        "Invalid chess clock charge",
    );
    reject(
        |t| t.entry.elapsed_ms = None,
        "Unexpected or missing chess clock charge",
    );
    let sync = json!({"chess":"state","tip":tip,"side":Side::White,"hello":false,"paused":false,"partial_ms":0,"resigning":false});
    for (turn, reason) in bad {
        send(sync.clone());
        let before = chess_status(&h, |s| {
            s["station"]["apart"] == false && s["station"]["error"].is_null()
        });
        send(json!({"chess":"turn","turn":turn}));
        let after = chess_status(&h, |s| s["station"]["error"].is_string());
        assert_eq!(after["station"]["error"], reason);
        assert_eq!(after["position"], before["position"]);
        assert_eq!(after["actions"], 0);
        assert!(after["clock"]["running"].is_null());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    send(sync);
    send(json!({"chess":"turn","turn":valid}));
    chess_status(&h, |s| s["actions"] == 1 && s["last_move"] == "e2e4");
    let after = fs::read(&path).unwrap();
    // A second White move, even with the new revision, is out of turn.
    let mut wrong = valid;
    wrong.before = Match::load(path.parent().unwrap()).unwrap().unwrap().tip();
    wrong.entry.play = Play::Move {
        text: "d2d4".into(),
    };
    send(json!({"chess":"turn","turn":wrong}));
    chess_status(&h, |s| {
        s["actions"] == 1 && s["station"]["error"] == revision
    });
    assert_eq!(fs::read(&path).unwrap(), after);
}
