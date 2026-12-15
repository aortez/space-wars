//! Remote seats: one authoritative host streams compact retained-geometry
//! `RenderFrame`s and session panels to 1–2 joined stations, while remote
//! seats send back 60 Hz held-state controller snapshots over UDP.

pub mod codec;
pub mod guest;
pub mod host;
pub mod protocol;

use std::net::IpAddr;

pub use guest::{GuestSnapshot, RemoteGuestDiagnostics, RemoteGuestHandle};
pub use host::{
    GuestViewTarget, HostFrameSubmission, HostRemoteEvent, INPUT_STALE_TIMEOUT, RemoteHostConfig,
    RemoteHostDiagnostics, RemoteHostHandle, RemoteSeatBinding, RemoteStationInput,
};
pub use protocol::{
    CenterPanelWire, FrameLayoutWire, PlayerPanelWire, RemoteGamepadState, RemotePointerState,
    RoundResultWire, SeatRoundResultWire, SeatSummary, SessionStateWire, WirePacket,
};

/// Active watchable/playable remote session announced by the Stations host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteOffer {
    pub session_id: u64,
    pub host_name: String,
    pub host_ip: IpAddr,
    pub tcp_port: u16,
    pub scenario_id: String,
    pub scenario_name: String,
    pub seats: Vec<SeatSummary>,
    pub auto_join: bool,
}

impl RemoteOffer {
    /// Returns the 0-based seat indices assigned to `station` as a remote human player.
    pub fn seats_for_station(&self, station: &str) -> Vec<u8> {
        self.seats
            .iter()
            .filter(|s| !s.is_bot && s.station == station)
            .map(|s| s.seat)
            .collect()
    }

    /// Returns `(seat, bot_label)` for any bot seats entered by `station`.
    pub fn bot_seats_for_station(&self, station: &str) -> Vec<(u8, &str)> {
        self.seats
            .iter()
            .filter(|s| s.is_bot && s.station == station)
            .map(|s| (s.seat, s.controller.as_str()))
            .collect()
    }
}

/// Host-side announcement stored inside `stations::Session` so every connected
/// guest (including late joiners!) learns about the active hosted scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAnnouncement {
    pub session_id: u64,
    pub tcp_port: u16,
    pub scenario_id: String,
    pub scenario_name: String,
    pub seats: Vec<SeatSummary>,
    pub auto_join: bool,
}

impl HostAnnouncement {
    pub fn to_wire(&self) -> WirePacket {
        WirePacket::Announce {
            session_id: self.session_id,
            tcp_port: self.tcp_port,
            scenario_id: self.scenario_id.clone(),
            scenario_name: self.scenario_name.clone(),
            seats: self.seats.clone(),
            auto_join: self.auto_join,
        }
    }
}

/// Validates a `WirePacket::Announce` received from the host over the 1 KiB
/// Stations control wire.
pub(super) fn valid_announcement(
    session_id: u64,
    tcp_port: u16,
    scenario_id: &str,
    scenario_name: &str,
    seats: &[SeatSummary],
) -> bool {
    session_id != 0
        && tcp_port >= 1024
        && !scenario_id.is_empty()
        && scenario_id.len() <= 48
        && !scenario_name.is_empty()
        && scenario_name.len() <= 64
        && seats.len() <= 4
        && seats
            .iter()
            .all(|s| s.station.len() <= 32 && s.controller.len() <= 32 && s.side.len() <= 24)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{
        Camera2, Fill, PolygonGeometry, PolygonGeometryHint, RenderCircle, RenderColor,
        RenderFrame, RenderLayer, RenderPoint, RenderPolygon, RenderPrimitive,
    };
    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) {
        let start = Instant::now();
        while !pred() {
            assert!(start.elapsed() < timeout, "timed out waiting for condition");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loopback_host_streams_retained_frames_panels_and_receives_held_input() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let seats = vec![
            SeatSummary {
                seat: 0,
                station: "Host".into(),
                controller: "Human".into(),
                side: "Player 1".into(),
                is_bot: false,
            },
            SeatSummary {
                seat: 1,
                station: "Guest1".into(),
                controller: "P1".into(),
                side: "Player 2".into(),
                is_bot: false,
            },
        ];
        let mut host = RemoteHostHandle::start(RemoteHostConfig {
            bind_ip: ip,
            host_name: "Host".into(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            controls_help: "help".into(),
            seats: seats.clone(),
            remote_bindings: vec![RemoteSeatBinding {
                seat: 1,
                station: "Guest1".into(),
                controller: 0,
                is_bot: false,
            }],
            allowed_peers: vec![("Guest1".into(), ip)],
        })
        .unwrap();

        let offer = RemoteOffer {
            session_id: host.session_id(),
            host_name: "Host".into(),
            host_ip: ip,
            tcp_port: host.tcp_port(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            seats: seats.clone(),
            auto_join: false,
        };
        let mut guest = RemoteGuestHandle::connect(&offer, "Guest1".into(), (800, 480)).unwrap();

        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 1);
        assert_eq!(host.view_targets().len(), 1);
        assert_eq!(host.view_targets()[0].seats, vec![1]);
        assert_eq!(host.view_targets()[0].viewport, (800, 480));

        // Update panels + layout + game over state reliably.
        host.update_session_state(SessionStateWire {
            scenario_revision: 3,
            layout: FrameLayoutWire::PlayerViewsWithMinimaps,
            paused: false,
            is_game_over: false,
            game_over_message: Some("Round active".into()),
            center_panel: None,
            round_result: None,
            host_frame_ms_x10: 62,
            host_encode_ms_x10: 8,
            seats: seats.clone(),
            notice: None,
        });

        // Submit frames with retained polygon geometry.
        let geom = Arc::new(
            PolygonGeometry::new(vec![RenderPolygon {
                points: vec![
                    RenderPoint::new(0.0, 0.0),
                    RenderPoint::new(5.0, 0.0),
                    RenderPoint::new(2.5, 4.0),
                ],
                fill: Some(Fill::new(RenderColor::rgb(0.3, 0.7, 0.4))),
                stroke: None,
            }])
            .unwrap(),
        );
        let frame = RenderFrame {
            camera: Camera2::new(RenderPoint::ZERO, 60.0),
            layers: vec![RenderLayer {
                z: 0,
                primitives: vec![
                    RenderPrimitive::Polygon(geom.polygons()[0].clone()),
                    RenderPrimitive::Circle(RenderCircle {
                        center: RenderPoint::new(1.0, 2.0),
                        radius: 2.0,
                        fill: Some(Fill::new(RenderColor::rgb(1.0, 0.5, 0.2))),
                        stroke: None,
                    }),
                ],
            }],
            geometry_hints: vec![PolygonGeometryHint {
                layer: 0,
                first: 0,
                geometry: geom,
                position: RenderPoint::ZERO,
                angle: 0.0,
            }],
        };

        // Hold South on guest controller 0 and press a world pointer; verify host receives both.
        guest.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_SOUTH,
                left_stick_x: RemoteGamepadState::pack_axis(0.5),
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState::default(),
        ]);
        guest.set_held_pointer(RemotePointerState {
            pressed: true,
            x: 18.5,
            y: 9.25,
        });

        wait_until(Duration::from_secs(2), || {
            let pad = host.remote_seat_pad(1);
            let ptr_ok = host.station_inputs().iter().any(|s| {
                s.station == "Guest1"
                    && s.pointer.pressed
                    && (s.pointer.x - 18.5).abs() < 1e-4
                    && (s.pointer.y - 9.25).abs() < 1e-4
            });
            (pad.buttons & RemoteGamepadState::BIT_SOUTH) != 0 && ptr_ok
        });

        // Stream frames and confirm guest receives decoded geometry + layout.
        for _ in 0..3 {
            host.submit_frames(HostFrameSubmission::Shared(vec![frame.clone()]));
            std::thread::sleep(Duration::from_millis(16));
        }
        wait_until(Duration::from_secs(2), || {
            guest.with_snapshot(|s| {
                s.frame_seq >= 1
                    && s.frames.len() == 1
                    && s.frames[0].layers[0].primitives.len() == 2
                    && s.frames[0].geometry_hints.len() == 1
                    && s.state.layout == FrameLayoutWire::PlayerViewsWithMinimaps
            })
        });

        // Release button on guest -> host sees release cleanly.
        guest.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED,
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState::default(),
        ]);
        wait_until(Duration::from_secs(2), || {
            let pad = host.remote_seat_pad(1);
            (pad.buttons & RemoteGamepadState::BIT_SOUTH) == 0
        });

        // Guest leaves -> host detects SeatedGuestLost and releases pad; guest can reconnect!
        guest.leave();
        wait_until(Duration::from_secs(2), || {
            host.attached_guest_count() == 0
                && host
                    .drain_events()
                    .iter()
                    .any(|e| matches!(e, HostRemoteEvent::SeatedGuestLost { station, seats } if station == "Guest1" && seats == &[1]))
        });

        // Reconnect and verify clean host exit propagates to guest.
        let guest2 = RemoteGuestHandle::connect(&offer, "Guest1".into(), (1024, 768)).unwrap();
        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 1);
        host.shutdown("Host returned to launcher");
        wait_until(Duration::from_secs(2), || {
            guest2.with_snapshot(|s| s.ended_reason.is_some())
        });
    }

    #[test]
    fn lost_messages_expire_remote_held_input_with_no_stuck_controls() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let host = RemoteHostHandle::start(RemoteHostConfig {
            bind_ip: ip,
            host_name: "Host".into(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            controls_help: String::new(),
            seats: Vec::new(),
            remote_bindings: vec![RemoteSeatBinding {
                seat: 0,
                station: "Guest1".into(),
                controller: 0,
                is_bot: false,
            }],
            allowed_peers: vec![("Guest1".into(), ip)],
        })
        .unwrap();
        let offer = RemoteOffer {
            session_id: host.session_id(),
            host_name: "Host".into(),
            host_ip: ip,
            tcp_port: host.tcp_port(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            seats: Vec::new(),
            auto_join: false,
        };
        let mut guest = RemoteGuestHandle::connect(&offer, "Guest1".into(), (800, 480)).unwrap();
        guest.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_WEST,
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState::default(),
        ]);
        wait_until(Duration::from_secs(2), || {
            (host.remote_seat_pad(0).buttons & RemoteGamepadState::BIT_WEST) != 0
        });
        // Abruptly stop sending (simulate dropped guest / 100% packet loss).
        guest.leave();
        // Wait past INPUT_STALE_TIMEOUT; control must return to neutral.
        std::thread::sleep(INPUT_STALE_TIMEOUT + Duration::from_millis(50));
        let pad = host.remote_seat_pad(0);
        assert_eq!(pad, RemoteGamepadState::default());
    }

    #[test]
    fn three_station_four_seat_loopback_per_guest_views_controls_scoreboard_and_independent_disconnect()
     {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let seats = vec![
            SeatSummary {
                seat: 0,
                station: "Host".into(),
                controller: "Human".into(),
                side: "Side 1".into(),
                is_bot: false,
            },
            SeatSummary {
                seat: 1,
                station: "GuestB".into(),
                controller: "P1".into(),
                side: "Side 1".into(),
                is_bot: false,
            },
            SeatSummary {
                seat: 2,
                station: "GuestA".into(),
                controller: "P2".into(),
                side: "Side 2".into(),
                is_bot: false,
            },
            SeatSummary {
                seat: 3,
                station: "GuestA".into(),
                controller: "P1".into(),
                side: "Side 2".into(),
                is_bot: false,
            },
        ];
        let mut host = RemoteHostHandle::start(RemoteHostConfig {
            bind_ip: ip,
            host_name: "Host".into(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            controls_help: "help".into(),
            seats: seats.clone(),
            remote_bindings: vec![
                RemoteSeatBinding {
                    seat: 1,
                    station: "GuestB".into(),
                    controller: 0,
                    is_bot: false,
                },
                // Intentionally bind seat 2 to P2 and seat 3 to P1 on GuestA so we
                // also verify view_targets orders left/right panes by controller slot.
                RemoteSeatBinding {
                    seat: 2,
                    station: "GuestA".into(),
                    controller: 1,
                    is_bot: false,
                },
                RemoteSeatBinding {
                    seat: 3,
                    station: "GuestA".into(),
                    controller: 0,
                    is_bot: false,
                },
            ],
            allowed_peers: vec![("GuestA".into(), ip), ("GuestB".into(), ip)],
        })
        .unwrap();

        let offer = RemoteOffer {
            session_id: host.session_id(),
            host_name: "Host".into(),
            host_ip: ip,
            tcp_port: host.tcp_port(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            seats: seats.clone(),
            auto_join: false,
        };
        let guest_a = RemoteGuestHandle::connect(&offer, "GuestA".into(), (1024, 768)).unwrap();
        let mut guest_b = RemoteGuestHandle::connect(&offer, "GuestB".into(), (800, 480)).unwrap();

        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 2);
        let targets = host.view_targets();
        let target_a = targets.iter().find(|t| t.station == "GuestA").unwrap();
        let target_b = targets.iter().find(|t| t.station == "GuestB").unwrap();
        assert_eq!(target_a.seats, vec![3, 2]);
        assert_eq!(target_a.viewport, (1024, 768));
        assert_eq!(target_b.seats, vec![1]);
        assert_eq!(target_b.viewport, (800, 480));

        // Drive all 3 remote seats independently across the two guest stations.
        guest_a.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_SOUTH,
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_WEST,
                ..RemoteGamepadState::default()
            },
        ]);
        guest_b.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_NORTH,
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState::default(),
        ]);

        wait_until(Duration::from_secs(2), || {
            (host.remote_seat_pad(3).buttons & RemoteGamepadState::BIT_SOUTH) != 0
                && (host.remote_seat_pad(2).buttons & RemoteGamepadState::BIT_WEST) != 0
                && (host.remote_seat_pad(1).buttons & RemoteGamepadState::BIT_NORTH) != 0
        });
        let diag = host.diagnostics();
        assert_ne!(
            diag.active_seat_buttons[1] & RemoteGamepadState::BIT_NORTH,
            0
        );
        assert_ne!(
            diag.active_seat_buttons[2] & RemoteGamepadState::BIT_WEST,
            0
        );
        assert_ne!(
            diag.active_seat_buttons[3] & RemoteGamepadState::BIT_SOUTH,
            0
        );

        // Stream tailored per-guest frame batches (5 frames for 2-seat GuestA, 3 for 1-seat GuestB).
        let dummy_frame = RenderFrame {
            camera: Camera2::new(RenderPoint::ZERO, 60.0),
            layers: vec![RenderLayer {
                z: 0,
                primitives: vec![RenderPrimitive::Circle(RenderCircle {
                    center: RenderPoint::ZERO,
                    radius: 2.0,
                    fill: Some(Fill::new(RenderColor::rgb(0.2, 0.8, 1.0))),
                    stroke: None,
                })],
            }],
            geometry_hints: Vec::new(),
        };
        let id_a = target_a.guest_id;
        let id_b = target_b.guest_id;
        for _ in 0..4 {
            host.submit_frames(HostFrameSubmission::PerGuest(vec![
                (id_a, vec![dummy_frame.clone(); 5]),
                (id_b, vec![dummy_frame.clone(); 3]),
            ]));
            std::thread::sleep(Duration::from_millis(16));
        }
        wait_until(Duration::from_secs(2), || {
            guest_a.with_snapshot(|s| s.frames.len() == 5)
                && guest_b.with_snapshot(|s| s.frames.len() == 3)
        });

        // Reliable 4-seat team scoreboard reaches both guests intact.
        host.update_session_state(SessionStateWire {
            scenario_revision: 9,
            layout: FrameLayoutWire::PlayerViewsWithMinimaps,
            paused: false,
            is_game_over: true,
            game_over_message: Some("Side 1 wins / last team standing".into()),
            center_panel: None,
            round_result: Some(RoundResultWire {
                winner: None,
                winner_side: Some(0),
                elapsed_ms: 142_000,
                planets: [3, 1],
                controllers: ["Human".into(), "GuestB · P1".into()],
                seats: vec![
                    SeatRoundResultWire {
                        seat: 0,
                        side: 0,
                        controller: "Human".into(),
                        planets: 2,
                        alive: true,
                        rgba: [0.96, 0.27, 0.27, 1.0],
                    },
                    SeatRoundResultWire {
                        seat: 1,
                        side: 0,
                        controller: "GuestB · P1".into(),
                        planets: 1,
                        alive: false,
                        rgba: [1.0, 0.74, 0.22, 1.0],
                    },
                    SeatRoundResultWire {
                        seat: 2,
                        side: 1,
                        controller: "GuestA · P2".into(),
                        planets: 1,
                        alive: false,
                        rgba: [0.22, 0.88, 0.44, 1.0],
                    },
                    SeatRoundResultWire {
                        seat: 3,
                        side: 1,
                        controller: "GuestA · P1".into(),
                        planets: 0,
                        alive: false,
                        rgba: [0.25, 0.72, 1.0, 1.0],
                    },
                ],
            }),
            host_frame_ms_x10: 95,
            host_encode_ms_x10: 14,
            seats: seats.clone(),
            notice: None,
        });
        wait_until(Duration::from_secs(2), || {
            let check = |s: &GuestSnapshot| {
                s.state.is_game_over
                    && s.state
                        .round_result
                        .as_ref()
                        .is_some_and(|r| r.winner_side == Some(0) && r.seats.len() == 4)
            };
            guest_a.with_snapshot(check) && guest_b.with_snapshot(check)
        });

        // GuestB leaves -> only GuestB's seat is reported lost; GuestA keeps playing uninterrupted.
        guest_b.leave();
        wait_until(Duration::from_secs(2), || {
            host.attached_guest_count() == 1
                && host.drain_events().iter().any(|e| {
                    matches!(
                        e,
                        HostRemoteEvent::SeatedGuestLost { station, seats }
                            if station == "GuestB" && seats == &[1]
                    )
                })
        });
        host.release_seat_binding(1);
        assert_eq!(host.remote_seat_pad(1), RemoteGamepadState::default());
        assert_ne!(
            host.remote_seat_pad(3).buttons & RemoteGamepadState::BIT_SOUTH,
            0
        );

        // GuestB can reconnect as a spectator after its seat went to a bot.
        let guest_b_rejoined =
            RemoteGuestHandle::connect(&offer, "GuestB".into(), (800, 480)).unwrap();
        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 2);
        let rejoined_target = host
            .view_targets()
            .into_iter()
            .find(|t| t.station == "GuestB")
            .unwrap();
        assert!(rejoined_target.seats.is_empty());

        host.shutdown("Match done");
        wait_until(Duration::from_secs(2), || {
            guest_a.with_snapshot(|s| s.ended_reason.is_some())
                && guest_b_rejoined.with_snapshot(|s| s.ended_reason.is_some())
        });
    }

    #[test]
    fn remote_bot_seat_follows_guest_camera_ignores_pad_and_skips_disconnect_handoff() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let seats = vec![
            SeatSummary {
                seat: 0,
                station: "Host".into(),
                controller: "Value v13".into(),
                side: "Player 1".into(),
                is_bot: true,
            },
            SeatSummary {
                seat: 1,
                station: "GuestBot".into(),
                controller: "Recovery v1".into(),
                side: "Player 2".into(),
                is_bot: true,
            },
        ];
        let mut host = RemoteHostHandle::start(RemoteHostConfig {
            bind_ip: ip,
            host_name: "Host".into(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            controls_help: "help".into(),
            seats: seats.clone(),
            remote_bindings: vec![RemoteSeatBinding {
                seat: 1,
                station: "GuestBot".into(),
                controller: 0,
                is_bot: true,
            }],
            allowed_peers: vec![("GuestBot".into(), ip)],
        })
        .unwrap();

        let offer = RemoteOffer {
            session_id: host.session_id(),
            host_name: "Host".into(),
            host_ip: ip,
            tcp_port: host.tcp_port(),
            scenario_id: "spacewars".into(),
            scenario_name: "Space-Wars".into(),
            seats,
            auto_join: true,
        };
        assert!(offer.seats_for_station("GuestBot").is_empty());
        assert_eq!(
            offer.bot_seats_for_station("GuestBot"),
            vec![(1, "Recovery v1")]
        );

        let mut guest = RemoteGuestHandle::connect(&offer, "GuestBot".into(), (800, 480)).unwrap();
        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 1);
        assert_eq!(host.view_targets()[0].seats, vec![1]);

        // Gamepad presses from a guest watching its own bot never write into the bot seat.
        guest.set_held_pads([
            RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_SOUTH,
                ..RemoteGamepadState::default()
            },
            RemoteGamepadState::default(),
        ]);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(host.remote_seat_pad(1), RemoteGamepadState::default());

        // Leaving while watching your bot does NOT emit SeatedGuestLost (no disconnect pause).
        guest.leave();
        wait_until(Duration::from_secs(2), || host.attached_guest_count() == 0);
        assert!(
            !host
                .drain_events()
                .iter()
                .any(|e| matches!(e, HostRemoteEvent::SeatedGuestLost { .. }))
        );
        host.shutdown("Done");
    }
}
