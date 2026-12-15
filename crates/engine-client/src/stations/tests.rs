use super::*;
use std::io::Write;
use std::time::Instant;

fn station(name: &str) -> Station {
    Station {
        name: name.into(),
        address: Address::new(Ipv4Addr::LOCALHOST, 43587),
    }
}

fn peer(session: &mut Session, outgoing: bool) -> TcpStream {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (socket, _) = listener.accept().unwrap();
    session
        .attach(socket, station("Peer"), &station("Here"), outgoing)
        .unwrap();
    stream
}

fn pump(session: &mut Session, until: impl Fn(&Session) -> bool) {
    let start = Instant::now();
    while !until(session) {
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{}",
            session.status
        );
        session.tick(&station("Here"));
        std::thread::sleep(Duration::from_millis(1));
    }
}

const HELLO: &str = r#"{"type":"hello","name":"Peer","port":43587,"version":7}"#;

#[test]
fn untrusted_input_cannot_admit_a_station() {
    for data in [
        "not JSON\n".into(),
        "a".repeat(1024),
        "{\"type\":\"join\"}\n".into(),
        format!("{HELLO}\n{HELLO}\n"),
        format!("{HELLO}\n{{\"type\":\"members\",\"revision\":1,\"names\":[\"Peer\",\"Here\"]}}\n"),
        format!("{HELLO}\n{{\"type\":\"start_scenario\"}}\n"),
        format!("{}\n", HELLO.replace("Peer", "bad\\nname")),
        format!("{}\n", HELLO.replace("43587", "80")),
        format!("{}\n", HELLO.replace("Peer", &"b".repeat(33))),
    ] {
        let mut session = Session::default();
        let mut socket = peer(&mut session, false);
        socket.write_all(data.as_bytes()).unwrap();
        pump(&mut session, Session::idle);
        assert!(session.request().is_none());
        assert!(session.members().is_empty());
        assert!(session.accepted.is_none());
    }
}

#[test]
fn both_directions_name_the_older_station_before_join() {
    for guest in [true, false] {
        for (version, older) in [(0, "Peer"), (8, "Here")] {
            let mut session = Session::default();
            let mut socket = peer(&mut session, guest);
            writeln!(
                socket,
                "{}",
                HELLO.replace("version\":7", &format!("version\":{version}"))
            )
            .unwrap();
            pump(&mut session, Session::idle);
            assert_eq!(session.status, format!("{older} needs an update"));
            assert!(session.members().is_empty());
        }
    }
}

#[test]
fn earlier_confirmation_does_not_admit_a_replacement() {
    let mut session = Session::default();
    let join = format!("{HELLO}\n{{\"type\":\"join\"}}\n");
    let mut first = peer(&mut session, false);
    first.write_all(join.as_bytes()).unwrap();
    pump(&mut session, |s| s.request().is_some());
    let old = session.request().unwrap().0;
    session.decide(old, false, &station("Here"));
    let mut second = peer(&mut session, false);
    second.write_all(join.as_bytes()).unwrap();
    pump(&mut session, |s| s.request().is_some());
    session.decide(old, true, &station("Here"));
    assert!(session.members().is_empty());
    assert_ne!(session.request().unwrap().0, old);
}

#[test]
fn ordered_membership_is_host_only_and_cannot_skip_or_replay() {
    for revision in [0, 1, 3] {
        let mut session = Session::default();
        let mut socket = peer(&mut session, true);
        let roster =
            |n| format!("{{\"type\":\"members\",\"revision\":{n},\"names\":[\"Peer\",\"Here\"]}}");
        writeln!(socket, "{HELLO}\n{}", roster(1)).unwrap();
        pump(&mut session, |s| s.members().len() == 2);
        writeln!(socket, "{}", roster(revision)).unwrap();
        pump(&mut session, Session::idle);
        assert!(session.members().is_empty());
    }
}

#[test]
fn saved_addresses_are_local_and_capped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stations.toml");
    for text in [
        "port = 80",
        "name = 'bad name'",
        "x = true",
        "[[saved]]\nname = 'Other'\naddress = '127.0.0.1:3456'",
    ] {
        std::fs::write(&path, text).unwrap();
        assert!(Room::open(dir.path().into()).is_err());
    }
    std::fs::write(&path, "loopback_only = true").unwrap();
    let mut room = Room::open(dir.path().into()).unwrap();
    for n in 1..=20 {
        let mut other = station(&format!("Guest{n}"));
        other.address.set_port(4000 + n);
        room.remember(other).unwrap();
    }
    let room = Room::open(dir.path().into()).unwrap();
    assert_eq!(room.recent.len(), 12);
    assert_eq!(room.recent[0].name, "Guest20");
}

#[test]
fn configured_stations_do_not_become_recent_without_joining() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stations.toml");
    let config = format!(
        "loopback_only = true\n[[saved]]\nname = 'Pinned'\naddress = '{}:4000'",
        Ipv4Addr::LOCALHOST
    );
    std::fs::write(&path, config).unwrap();
    let mut room = Room::open(dir.path().into()).unwrap();
    let mut guest = station("Guest");
    room.remember(guest.clone()).unwrap();
    let mut room = Room::open(dir.path().into()).unwrap();
    assert_eq!(room.recent, [guest.clone()]);
    for port in 5000..5013 {
        guest.name = format!("Guest{port}");
        guest.address.set_port(port);
        room.remember(guest.clone()).unwrap();
    }
    assert_eq!(room.view().stations.len(), 13);
    assert_eq!(room.view().stations[0].0.name, "Pinned");
    std::fs::write(&path, "loopback_only = true").unwrap();
    let room = Room::open(dir.path().into()).unwrap();
    assert!(room.view().stations.iter().all(|(s, _)| s.name != "Pinned"));
}

#[test]
fn guest_cannot_announce_remote_session_to_host() {
    let mut session = Session::default();
    let mut socket = peer(&mut session, false);
    writeln!(socket, "{HELLO}\n{{\"type\":\"join\"}}").unwrap();
    pump(&mut session, |s| s.request().is_some());
    let id = session.request().unwrap().0;
    session.decide(id, true, &station("Here"));
    assert_eq!(session.members(), ["Here", "Peer"]);
    writeln!(
        socket,
        "{{\"type\":\"remote\",\"packet\":{{\"remote\":\"announce\",\"session_id\":9,\"tcp_port\":5555,\"scenario_id\":\"clock\",\"scenario_name\":\"Clock\",\"seats\":[]}}}}"
    )
    .unwrap();
    pump(&mut session, Session::idle);
    assert!(session.members().is_empty());
    assert!(session.remote_offer().is_none());
}

#[test]
fn host_broadcasts_lobby_selection_to_connected_guests_and_rejects_guest_lobby() {
    let mut host = Session::default();
    let mut guest = Session::default();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let guest_stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let (host_stream, _) = listener.accept().unwrap();
    let host_station = Station {
        name: "Host".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, port),
    };
    let guest_station = Station {
        name: "Guest".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, 43588),
    };
    host.attach(host_stream, guest_station.clone(), &host_station, false)
        .unwrap();
    guest
        .attach(guest_stream, host_station.clone(), &guest_station, true)
        .unwrap();
    let start = Instant::now();
    while host.request().is_none() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    let id = host.request().unwrap().0;
    host.update_lobby(super::LobbySelection {
        mode: "spacewars".into(),
        summary: "P1 Host · P2 Guest".into(),
    });
    host.decide(id, true, &host_station);
    while guest.lobby().is_none() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        guest.lobby(),
        Some(super::LobbySelection {
            mode: "spacewars".into(),
            summary: "P1 Host · P2 Guest".into(),
        })
    );
    // Live update reaches connected guest.
    host.update_lobby(super::LobbySelection {
        mode: "scorched-earth".into(),
        summary: "2-player tank duel".into(),
    });
    while guest.lobby().as_ref().map(|l| l.mode.as_str()) != Some("scorched-earth") {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    // Guest cannot send Lobby messages to Host.
    let mut rogue = Session::default();
    let mut socket = peer(&mut rogue, false);
    writeln!(socket, "{HELLO}\n{{\"type\":\"join\"}}").unwrap();
    pump(&mut rogue, |s| s.request().is_some());
    let rid = rogue.request().unwrap().0;
    rogue.decide(rid, true, &station("Here"));
    writeln!(
        socket,
        "{{\"type\":\"lobby\",\"mode\":\"pizza\",\"summary\":\"spoof\"}}"
    )
    .unwrap();
    pump(&mut rogue, Session::idle);
    assert!(rogue.members().is_empty());
    assert!(rogue.lobby().is_none());
}

#[test]
fn guest_lobby_pilot_reaches_host_clears_on_disconnect_and_rejects_invalid_values() {
    let mut host = Session::default();
    let mut guest = Session::default();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let guest_stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let (host_stream, _) = listener.accept().unwrap();
    let host_station = Station {
        name: "Host".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, port),
    };
    let guest_station = Station {
        name: "Guest".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, 43588),
    };
    host.attach(host_stream, guest_station.clone(), &host_station, false)
        .unwrap();
    guest
        .attach(guest_stream, host_station.clone(), &guest_station, true)
        .unwrap();
    let start = Instant::now();
    while host.request().is_none() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    let id = host.request().unwrap().0;
    host.decide(id, true, &host_station);
    while guest.members().len() != 2 {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }

    guest.set_lobby_pilot("recovery v1".into());
    while host.guest_pilots() != vec![("Guest".to_owned(), "recovery v1".to_owned())] {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }

    // Switching back to human clears the guest's bot override.
    guest.set_lobby_pilot("human".into());
    while !host.guest_pilots().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }

    // Re-select a bot, then leave -> host drops the pilot entry on disconnect.
    guest.set_lobby_pilot("value v13".into());
    while host.guest_pilots() != vec![("Guest".to_owned(), "value v13".to_owned())] {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    guest.leave();
    while !host.members().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(host.guest_pilots().is_empty());

    // Rogue peer sending an invalid pilot string is disconnected cleanly.
    let mut rogue = Session::default();
    let mut socket = peer(&mut rogue, false);
    writeln!(socket, "{HELLO}\n{{\"type\":\"join\"}}").unwrap();
    pump(&mut rogue, |s| s.request().is_some());
    let rid = rogue.request().unwrap().0;
    rogue.decide(rid, true, &station("Here"));
    writeln!(
        socket,
        "{{\"type\":\"lobby_pilot\",\"pilot\":\"superbot\"}}"
    )
    .unwrap();
    pump(&mut rogue, Session::idle);
    assert!(rogue.members().is_empty());
    assert!(rogue.guest_pilots().is_empty());
}

#[test]
fn clock_presence_and_duck_packets_route_between_stations_and_refuse_inactive_clock() {
    let mut host = Session::default();
    let mut guest = Session::default();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let guest_stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let (host_stream, _) = listener.accept().unwrap();
    let host_station = Station {
        name: "Host".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, port),
    };
    let guest_station = Station {
        name: "Guest".into(),
        address: Address::new(Ipv4Addr::LOCALHOST, 43588),
    };
    host.attach(host_stream, guest_station.clone(), &host_station, false)
        .unwrap();
    guest
        .attach(guest_stream, host_station.clone(), &guest_station, true)
        .unwrap();
    let start = Instant::now();
    while host.request().is_none() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    let id = host.request().unwrap().0;
    host.set_clock_active(true, &host_station);
    host.decide(id, true, &host_station);
    while guest.clock_peers(&guest_station) != vec!["Host".to_owned()] {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }

    // Before guest starts Clock, a DuckCross from host receives an automatic refusal.
    host.send_clock(
        &host_station,
        "Guest",
        super::clock::Packet::DuckCross {
            visit_id: 1,
            home: "Host".into(),
            returning: false,
            exited_right: true,
            profile: super::clock::DuckProfileWire::Careful,
            scarf: 3,
        },
    )
    .unwrap();
    while host.clock_inbox.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        host.clock_inbox.drain(..).collect::<Vec<_>>(),
        vec![(
            "Guest".to_owned(),
            super::clock::Packet::DuckReply {
                visit_id: 1,
                accepted: false,
            }
        )]
    );

    // Once guest activates Clock, host sees Guest in clock_peers and DuckCross reaches inbox.
    guest.set_clock_active(true, &guest_station);
    while host.clock_peers(&host_station) != vec!["Guest".to_owned()] {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    let cross = super::clock::Packet::DuckCross {
        visit_id: 2,
        home: "Host".into(),
        returning: false,
        exited_right: false,
        profile: super::clock::DuckProfileWire::Flowing,
        scarf: 4,
    };
    host.send_clock(&host_station, "Guest", cross.clone())
        .unwrap();
    while guest.clock_inbox.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
        host.tick(&host_station);
        guest.tick(&guest_station);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        guest.clock_inbox.drain(..).collect::<Vec<_>>(),
        vec![("Host".to_owned(), cross)]
    );

    // Rogue peer sending an invalid Clock packet (visit_id 0) is disconnected cleanly.
    let mut rogue = Session::default();
    let mut socket = peer(&mut rogue, false);
    writeln!(socket, "{HELLO}\n{{\"type\":\"join\"}}").unwrap();
    pump(&mut rogue, |s| s.request().is_some());
    let rid = rogue.request().unwrap().0;
    rogue.decide(rid, true, &station("Here"));
    writeln!(
        socket,
        "{{\"type\":\"clock\",\"from\":\"Peer\",\"to\":\"Here\",\"packet\":{{\"clock\":\"duck_done\",\"visit_id\":0}}}}"
    )
    .unwrap();
    pump(&mut rogue, Session::idle);
    assert!(rogue.members().is_empty());
}

#[test]
fn wireguard_rfc1918_saved_addresses_load_while_public_addresses_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stations.toml");
    // Format generated by yocto/scripts/wireguard.mjs (`mergeStationsToml`).
    let merged = concat!(
        "name = \"Picade-1\"\n",
        "port = 43587\n\n",
        "[[saved]]\n",
        "name = \"LAN-Neighbor\"\n",
        "address = \"192.168.1.50:43587\"\n\n",
        "[[saved]]\n",
        "name = \"Living-Room-Clock\"\n",
        "address = \"10.77.0.3:43587\"\n",
    );
    std::fs::write(&path, merged).unwrap();
    let room = Room::open(dir.path().into()).unwrap();
    let saved: Vec<_> = room
        .view()
        .stations
        .into_iter()
        .map(|(s, pinned)| (s.name, s.address.to_string(), pinned))
        .collect();
    assert_eq!(
        saved,
        vec![
            ("LAN-Neighbor".into(), "192.168.1.50:43587".into(), true),
            ("Living-Room-Clock".into(), "10.77.0.3:43587".into(), true),
        ]
    );

    // Public internet addresses are never accepted as saved stations; internet
    // play goes through an RFC 1918 WireGuard tunnel rather than a forwarded game port.
    let public_addr = concat!(
        "name = \"Picade-1\"\n\n",
        "[[saved]]\n",
        "name = \"Public-Host\"\n",
        "address = \"198.51.100.10:43587\"\n",
    );
    std::fs::write(&path, public_addr).unwrap();
    assert!(Room::open(dir.path().into()).is_err());
}

#[path = "chess_tests.rs"]
mod matches;
