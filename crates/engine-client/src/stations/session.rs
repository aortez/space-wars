//! Host-authoritative membership. Each prompt is tied to a particular
//! connection, never to a display name or the position of a row.
use super::Station;
use super::wire::{Message, VERSION, Wire, valid_name};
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
    station: Station,
    phase: Phase,
    started: Instant,
}

#[derive(Default)]
pub(super) struct Session {
    // A guest has exactly one link, to its host.
    guest: bool,
    links: Vec<Link>,
    revision: u64,
    roster: Vec<String>,
    pub status: String,
    pub accepted: Option<Station>,
}

impl Session {
    pub fn members(&self) -> &[String] {
        &self.roster
    }

    pub fn joinable(&self) -> bool {
        !self.guest && self.links.len() < 2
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
            station: remote,
            phase: Phase::Hello,
            started: Instant::now(),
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
        if allow {
            self.links[index].phase = Phase::Connected;
            self.announce(local);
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
        self.roster.clear();
        self.guest = false;
        self.revision = 0;
        self.status.clear();
        self.accepted = None;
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
                match link.wire.receive() {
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
                    // Publishing may also have removed a slow guest.
                    break;
                } else {
                    self.status = reason;
                }
            }
        }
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
                if link.phase == Phase::Waiting {
                    self.accepted = Some(link.station.clone());
                }
                self.revision = revision;
                self.roster = names;
                link.phase = Phase::Connected;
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
