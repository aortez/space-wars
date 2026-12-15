//! Host-authoritative membership. Each prompt is tied to a particular
//! connection, never to a display name or the position of a row.
use super::wire::{Message, VERSION, Wire, valid_lobby_pilot, valid_name};
use super::{Station, chess::Packet};
use std::io;
use std::net::TcpStream;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hello,
    Join,
    Waiting,
    Connected,
}

struct Link {
    id: u64,
    wire: Wire,
    nes: super::nes::Lobby,
    station: Station,
    phase: Phase,
    joined_at: u64,
    started: Instant,
    lobby_pilot: Option<String>,
    clock_active: bool,
}

#[derive(Default)]
pub(super) struct Session {
    // A guest has exactly one link, to its host.
    guest: bool,
    links: Vec<Link>,
    revision: u64,
    roster: Vec<String>,
    // At most one record per guest between worker ticks.
    pub inbox: Vec<(String, Packet)>,
    pub clock_inbox: Vec<(String, super::clock::Packet)>,
    pub status: String,
    pub accepted: Option<Station>,
    remote_host: Option<super::remote::HostAnnouncement>,
    remote_offer: Option<super::remote::RemoteOffer>,
    lobby: Option<super::LobbySelection>,
    local_lobby_pilot: Option<String>,
    local_clock_active: bool,
    clock_peers_from_host: Vec<String>,
}

impl Session {
    pub fn members(&self) -> &[String] {
        &self.roster
    }

    pub fn is_host(&self) -> bool {
        !self.guest && !self.roster.is_empty()
    }

    pub fn local_bind_ip(&self) -> Option<std::net::IpAddr> {
        self.links
            .iter()
            .find(|l| l.phase == Phase::Connected)
            .and_then(|l| l.wire.local_ip().ok())
    }

    pub fn connected_peers(&self) -> Vec<(String, std::net::IpAddr)> {
        self.links
            .iter()
            .filter(|l| l.phase == Phase::Connected)
            .filter_map(|l| Some((l.station.name.clone(), l.wire.peer_ip().ok()?)))
            .collect()
    }

    pub fn remote_offer(&self) -> Option<super::remote::RemoteOffer> {
        self.remote_offer.clone()
    }

    pub fn lobby(&self) -> Option<super::LobbySelection> {
        self.lobby.clone()
    }

    pub fn guest_pilots(&self) -> Vec<(String, String)> {
        if self.guest {
            return Vec::new();
        }
        self.links
            .iter()
            .filter(|l| l.phase == Phase::Connected)
            .filter_map(|l| Some((l.station.name.clone(), l.lobby_pilot.clone()?)))
            .collect()
    }

    pub fn set_lobby_pilot(&mut self, pilot: String) {
        if !valid_lobby_pilot(&pilot) {
            return;
        }
        let stored = (pilot != "human").then(|| pilot.clone());
        if self.local_lobby_pilot == stored {
            return;
        }
        self.local_lobby_pilot = stored;
        if self.guest
            && let Some(link) = self.links.iter_mut().find(|l| l.phase == Phase::Connected)
        {
            let _ = link.wire.send(&Message::LobbyPilot { pilot });
        }
    }

    pub fn clock_peers(&self, local: &Station) -> Vec<String> {
        if self.roster.is_empty() {
            return Vec::new();
        }
        if self.guest {
            self.clock_peers_from_host
                .iter()
                .filter(|name| *name != &local.name && self.roster.contains(*name))
                .cloned()
                .collect()
        } else {
            self.links
                .iter()
                .filter(|l| l.phase == Phase::Connected && l.clock_active)
                .map(|l| l.station.name.clone())
                .collect()
        }
    }

    pub fn set_clock_active(&mut self, active: bool, local: &Station) {
        if self.local_clock_active == active {
            return;
        }
        self.local_clock_active = active;
        if self.guest {
            if let Some(link) = self.links.iter_mut().find(|l| l.phase == Phase::Connected) {
                let _ = link.wire.send(&Message::ClockActive { active });
            }
        } else if !self.roster.is_empty() {
            self.broadcast_clock_peers(local);
        }
    }

    fn broadcast_clock_peers(&mut self, local: &Station) {
        if self.guest {
            return;
        }
        let mut names = Vec::new();
        if self.local_clock_active {
            names.push(local.name.clone());
        }
        for link in &self.links {
            if link.phase == Phase::Connected && link.clock_active {
                names.push(link.station.name.clone());
            }
        }
        let message = Message::ClockPeers { names };
        for link in &mut self.links {
            if link.phase == Phase::Connected {
                let _ = link.wire.send(&message);
            }
        }
    }

    pub fn send_clock(
        &mut self,
        local: &Station,
        to: &str,
        packet: super::clock::Packet,
    ) -> Result<(), String> {
        if !super::clock::valid_packet(&packet) {
            return Err("Invalid clock packet".into());
        }
        self.route_clock(&local.name, to, packet)
    }

    fn route_clock(
        &mut self,
        from: &str,
        to: &str,
        packet: super::clock::Packet,
    ) -> Result<(), String> {
        if from == to || !self.roster.iter().any(|name| name == to) {
            return Err("Station is not connected".into());
        }
        let link = self
            .links
            .iter_mut()
            .find(|link| link.phase == Phase::Connected && (self.guest || link.station.name == to))
            .ok_or("Missing station connection")?;
        let message = Message::Clock {
            from: from.into(),
            to: to.into(),
            packet,
        };
        link.wire
            .send(&message)
            .map_err(|_| "Could not send clock message".into())
    }

    pub fn update_lobby(&mut self, selection: super::LobbySelection) {
        if self.guest || !super::valid_lobby(&selection) {
            return;
        }
        if self.lobby.as_ref() == Some(&selection) {
            return;
        }
        let message = Message::Lobby {
            mode: selection.mode.clone(),
            summary: selection.summary.clone(),
        };
        self.lobby = Some(selection);
        for link in &mut self.links {
            if link.phase == Phase::Connected {
                let _ = link.wire.send(&message);
            }
        }
    }

    pub fn announce_remote(&mut self, announcement: Option<super::remote::HostAnnouncement>) {
        if self.guest {
            return;
        }
        let packet = match announcement {
            Some(ann) => {
                let packet = ann.to_wire();
                self.remote_host = Some(ann);
                packet
            }
            None => {
                let Some(old) = self.remote_host.take() else {
                    return;
                };
                super::remote::WirePacket::Closed {
                    session_id: old.session_id,
                }
            }
        };
        let message = Message::Remote { packet };
        for link in &mut self.links {
            if link.phase == Phase::Connected {
                let _ = link.wire.send(&message);
            }
        }
    }

    pub fn nes_peer(&self) -> Option<super::nes::Peer> {
        let link = self.links.iter().find(|l| l.phase == Phase::Connected)?;
        (self.roster.len() == 2).then(|| super::nes::Peer {
            name: link.station.name.clone(),
            connection: link.id,
            invited: link.nes.invited(),
            offered_cart: link.nes.offered_cart(),
        })
    }

    pub fn nes_active(&self) -> bool {
        self.links.iter().any(|l| l.nes.busy())
    }

    pub fn play_nes(&mut self, request: super::nes::Request) {
        if self.roster.len() == 2
            && let Some(link) = self
                .links
                .iter_mut()
                .find(|l| l.id == request.connection && l.phase == Phase::Connected)
            && link.nes.begin(request, &mut link.wire).is_err()
        {
            self.status = "Could not start NES link".into();
        }
    }

    pub fn joinable(&self) -> bool {
        !self.guest && self.links.len() < 2 && !self.nes_active()
    }

    pub fn idle(&self) -> bool {
        self.links.is_empty()
    }

    pub fn request(&self) -> Option<(u64, &str)> {
        if self.guest {
            return None;
        }
        self.links
            .iter()
            .find(|link| link.phase == Phase::Waiting)
            .map(|link| (link.id, link.station.name.as_str()))
    }

    pub fn attach(
        &mut self,
        socket: TcpStream,
        remote: Station,
        local: &Station,
        outgoing: bool,
    ) -> io::Result<()> {
        if !self.joinable() || (outgoing && !self.idle()) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let mut wire = Wire::new(socket)?;
        wire.send(&Message::Hello {
            version: VERSION,
            name: local.name.clone(),
            port: local.address.port(),
        })?;
        // Never reuse a response ID after closing and reopening Stations.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        self.guest = outgoing;
        self.links.push(Link {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            wire,
            nes: Default::default(),
            station: remote,
            phase: Phase::Hello,
            joined_at: 0,
            started: Instant::now(),
            lobby_pilot: None,
            clock_active: false,
        });
        self.status.clear();
        Ok(())
    }

    pub fn decide(&mut self, id: u64, allow: bool, local: &Station) {
        if self.request().map(|r| r.0) != Some(id) {
            return;
        }
        let Some(index) = self.links.iter().position(|l| l.id == id) else {
            return;
        };
        if allow && !self.nes_active() {
            self.links[index].phase = Phase::Connected;
            self.links[index].joined_at = self.revision + 1;
            self.announce(local);
            if let Some(lobby) = &self.lobby
                && let Some(link) = self
                    .links
                    .iter_mut()
                    .find(|l| l.id == id && l.phase == Phase::Connected)
            {
                let _ = link.wire.send(&Message::Lobby {
                    mode: lobby.mode.clone(),
                    summary: lobby.summary.clone(),
                });
            }
            if let Some(ann) = &self.remote_host
                && let Some(link) = self
                    .links
                    .iter_mut()
                    .find(|l| l.id == id && l.phase == Phase::Connected)
            {
                let _ = link.wire.send(&Message::Remote {
                    packet: ann.to_wire(),
                });
            }
            self.broadcast_clock_peers(local);
            self.accepted = self
                .links
                .iter()
                .find(|l| l.id == id)
                .map(|l| l.station.clone());
        } else {
            let _ = self.links[index].wire.send(&Message::Declined {});
            self.links.remove(index);
        }
    }

    pub fn leave(&mut self) {
        self.links.clear();
        self.inbox.clear();
        self.clock_inbox.clear();
        self.roster.clear();
        self.guest = false;
        self.revision = 0;
        self.status.clear();
        self.accepted = None;
        self.remote_host = None;
        self.remote_offer = None;
        self.lobby = None;
        self.local_lobby_pilot = None;
        self.clock_peers_from_host.clear();
    }

    pub fn tick(&mut self, local: &Station) {
        for i in (0..self.links.len()).rev() {
            let link = &mut self.links[i];
            let timeout = match link.phase {
                Phase::Hello | Phase::Join => Duration::from_secs(5),
                Phase::Waiting => Duration::from_secs(60),
                Phase::Connected => Duration::MAX,
            };
            let result = if link.started.elapsed() >= timeout {
                Err("Request expired".into())
            } else {
                match link
                    .nes
                    .tick(&mut link.wire, !self.guest)
                    .and_then(|_| link.wire.receive())
                {
                    Ok(None) => continue,
                    Ok(Some(message)) => self.handle(i, message, local),
                    Err(_) => Err("Station disconnected".into()),
                }
            };
            if let Err(reason) = result {
                let link = self.links.remove(i);
                if self.guest {
                    self.leave();
                    self.status = reason;
                } else if link.phase == Phase::Connected {
                    self.announce(local);
                    if !self.roster.is_empty() {
                        self.broadcast_clock_peers(local);
                    }
                    // Publishing may also have removed a slow guest.
                    break;
                } else {
                    self.status = reason;
                }
            }
        }
    }

    pub fn send_chess(&mut self, local: &Station, to: &str, packet: Packet) -> Result<(), String> {
        self.route(&local.name, to, Box::new(packet))
    }

    fn route(&mut self, from: &str, to: &str, packet: Box<Packet>) -> Result<(), String> {
        if from == to || !self.roster.iter().any(|name| name == to) {
            return Err("Station is not connected".into());
        }
        let link = self
            .links
            .iter_mut()
            .find(|link| link.phase == Phase::Connected && (self.guest || link.station.name == to))
            .ok_or("Missing station connection")?;
        let message = Message::Chess {
            revision: self.revision,
            from: from.into(),
            to: to.into(),
            packet,
        };
        link.wire
            .send(&message)
            .map_err(|_| "Could not send chess message".into())
    }

    fn handle(&mut self, i: usize, message: Message, local: &Station) -> Result<(), String> {
        let invalid = || "Invalid station message".to_owned();
        match (self.links[i].phase, message) {
            (
                Phase::Hello,
                Message::Hello {
                    version,
                    name,
                    port,
                },
            ) if valid_name(&name) && port >= 1024 => {
                if version != VERSION {
                    let older = if version < VERSION {
                        &name
                    } else {
                        &local.name
                    };
                    return Err(format!("{older} needs an update"));
                }
                if self.guest
                    && (self.links[i].station.name != name
                        || self.links[i].station.address.port() != port)
                {
                    return Err("Station changed. Check the saved address.".into());
                }
                if name == local.name
                    || self
                        .links
                        .iter()
                        .enumerate()
                        .any(|(n, l)| n != i && l.station.name == name)
                {
                    return Err("Station names must be different".into());
                }
                let link = &mut self.links[i];
                link.station.name = name;
                link.station.address.set_port(port);
                if self.guest {
                    link.wire.send(&Message::Join {}).map_err(|_| invalid())?;
                    link.phase = Phase::Waiting;
                } else {
                    link.phase = Phase::Join;
                }
            }
            (Phase::Join, Message::Join {}) => self.links[i].phase = Phase::Waiting,
            (Phase::Waiting, Message::Declined {}) if self.guest => {
                return Err("Request declined".into());
            }
            (Phase::Waiting | Phase::Connected, Message::Members { revision, names })
                if self.guest =>
            {
                let link = &mut self.links[i];
                if revision == 0
                    || (self.revision != 0 && self.revision.checked_add(1) != Some(revision))
                    || !(2..=3).contains(&names.len())
                    || names[0] != link.station.name
                    || !names.contains(&local.name)
                    || names
                        .iter()
                        .enumerate()
                        .any(|(n, name)| !valid_name(name) || names[..n].contains(name))
                {
                    return Err(invalid());
                }
                let first_connected = link.phase == Phase::Waiting;
                if first_connected {
                    self.accepted = Some(link.station.clone());
                }
                self.revision = revision;
                self.roster = names;
                link.phase = Phase::Connected;
                if first_connected && let Some(pilot) = &self.local_lobby_pilot {
                    let _ = link.wire.send(&Message::LobbyPilot {
                        pilot: pilot.clone(),
                    });
                }
                if first_connected && self.local_clock_active {
                    let _ = link.wire.send(&Message::ClockActive { active: true });
                }
            }
            (
                Phase::Connected,
                Message::Chess {
                    revision,
                    from,
                    to,
                    packet,
                },
            ) => {
                // Only the host can forward for someone else. Old membership
                // cannot address a replacement with the same display name.
                // A third member joining or leaving while a move is in
                // flight is harmless if both endpoints are unchanged.
                if !self.guest
                    && revision < self.revision
                    && (revision < self.links[i].joined_at
                        || (to != local.name
                            && !self.links.iter().any(|l| {
                                l.phase == Phase::Connected
                                    && l.station.name == to
                                    && l.joined_at <= revision
                            })))
                {
                    return Ok(());
                }
                if revision > self.revision
                    || (self.guest && revision != self.revision)
                    || from == to
                    || !self.roster.contains(&from)
                    || !self.roster.contains(&to)
                    || (!self.guest && from != self.links[i].station.name)
                    || (self.guest && to != local.name)
                {
                    return Err(invalid());
                }
                if to == local.name {
                    self.inbox.push((from, *packet));
                } else {
                    self.route(&from, &to, packet)?;
                }
            }
            (Phase::Connected, Message::Nes { packet }) if self.roster.len() == 2 => {
                self.links[i].nes.receive(packet)?;
            }
            (Phase::Connected, Message::Remote { packet }) if self.guest => match packet {
                super::remote::WirePacket::Announce {
                    session_id,
                    tcp_port,
                    scenario_id,
                    scenario_name,
                    seats,
                    auto_join,
                } if super::remote::valid_announcement(
                    session_id,
                    tcp_port,
                    &scenario_id,
                    &scenario_name,
                    &seats,
                ) =>
                {
                    let host_ip = self.links[i].wire.peer_ip().map_err(|_| invalid())?;
                    self.remote_offer = Some(super::remote::RemoteOffer {
                        session_id,
                        host_name: self.links[i].station.name.clone(),
                        host_ip,
                        tcp_port,
                        scenario_id,
                        scenario_name,
                        seats,
                        auto_join,
                    });
                }
                super::remote::WirePacket::Closed { session_id } => {
                    if self
                        .remote_offer
                        .as_ref()
                        .is_some_and(|offer| offer.session_id == session_id)
                    {
                        self.remote_offer = None;
                    }
                }
                _ => return Err(invalid()),
            },
            (Phase::Connected, Message::Lobby { mode, summary }) if self.guest => {
                let selection = super::LobbySelection { mode, summary };
                if !super::valid_lobby(&selection) {
                    return Err(invalid());
                }
                self.lobby = Some(selection);
            }
            (Phase::Connected, Message::LobbyPilot { pilot }) if !self.guest => {
                if !valid_lobby_pilot(&pilot) {
                    return Err(invalid());
                }
                self.links[i].lobby_pilot = (pilot != "human").then_some(pilot);
            }
            (Phase::Connected, Message::ClockActive { active }) if !self.guest => {
                self.links[i].clock_active = active;
                self.broadcast_clock_peers(local);
            }
            (Phase::Connected, Message::ClockPeers { names }) if self.guest => {
                if names.len() > self.roster.len()
                    || names.iter().enumerate().any(|(n, name)| {
                        !valid_name(name)
                            || !self.roster.contains(name)
                            || names[..n].contains(name)
                    })
                {
                    return Err(invalid());
                }
                self.clock_peers_from_host = names;
            }
            (Phase::Connected, Message::Clock { from, to, packet }) => {
                if from == to
                    || !self.roster.contains(&from)
                    || !self.roster.contains(&to)
                    || (!self.guest && from != self.links[i].station.name)
                    || (self.guest && to != local.name)
                    || !super::clock::valid_packet(&packet)
                {
                    return Err(invalid());
                }
                if to == local.name {
                    if self.local_clock_active {
                        if self.clock_inbox.len() >= super::clock::MAX_INBOX {
                            self.clock_inbox.remove(0);
                        }
                        self.clock_inbox.push((from, packet));
                    } else {
                        match packet {
                            super::clock::Packet::DuckCross { visit_id, .. } => {
                                let _ = self.route_clock(
                                    &local.name,
                                    &from,
                                    super::clock::Packet::DuckReply {
                                        visit_id,
                                        accepted: false,
                                    },
                                );
                            }
                            super::clock::Packet::ChessInvite { match_id, .. } => {
                                let _ = self.route_clock(
                                    &local.name,
                                    &from,
                                    super::clock::Packet::ChessReply {
                                        match_id,
                                        accepted: false,
                                    },
                                );
                            }
                            _ => {}
                        }
                    }
                } else {
                    self.route_clock(&from, &to, packet)?;
                }
            }
            (Phase::Waiting | Phase::Connected, Message::Pulse {}) => {}
            _ => return Err(invalid()),
        }
        Ok(())
    }

    // A failed write is a departure. Send the corrected membership to
    // survivors in the same order, or close if there is nobody left.
    fn announce(&mut self, local: &Station) {
        loop {
            self.roster = vec![local.name.clone()];
            self.roster.extend(
                self.links
                    .iter()
                    .filter(|l| l.phase == Phase::Connected)
                    .map(|l| l.station.name.clone()),
            );
            if self.roster.len() == 1 {
                self.roster.clear();
                self.revision = 0;
                return;
            }
            self.revision += 1;
            let message = Message::Members {
                revision: self.revision,
                names: self.roster.clone(),
            };
            let before = self.links.len();
            self.links
                .retain_mut(|l| l.phase != Phase::Connected || l.wire.send(&message).is_ok());
            if self.links.len() == before {
                return;
            }
        }
    }
}
