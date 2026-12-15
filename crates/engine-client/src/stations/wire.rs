//! One bounded, ordered control stream per guest. The first record in each
//! direction is always Hello. No scenario or UI command is a wire type.
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub(super) const VERSION: u16 = 7;
const LIMIT: usize = 1024;
const SILENCE: Duration = Duration::from_secs(12);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Message {
    Hello {
        version: u16,
        name: String,
        port: u16,
    },
    Join {},
    Declined {},
    Members {
        revision: u64,
        names: Vec<String>,
    },
    Pulse {},
    Nes {
        packet: super::nes::Packet,
    },
    Chess {
        revision: u64,
        from: String,
        to: String,
        packet: Box<super::chess::Packet>,
    },
    Remote {
        packet: super::remote::WirePacket,
    },
    Lobby {
        mode: String,
        summary: String,
    },
    LobbyPilot {
        pilot: String,
    },
    ClockActive {
        active: bool,
    },
    ClockPeers {
        names: Vec<String>,
    },
    Clock {
        from: String,
        to: String,
        packet: super::clock::Packet,
    },
}

pub(super) fn valid_lobby_pilot(pilot: &str) -> bool {
    matches!(
        pilot,
        "human" | "value v13" | "recovery v1" | "mission v12" | "planner bot" | "legacy bot"
    )
}

pub(super) fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) struct Wire {
    socket: TcpStream,
    input: Vec<u8>,
    output: Vec<u8>,
    received: Instant,
    sent: Instant,
}

impl Wire {
    pub(super) fn new(socket: TcpStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            input: Vec::new(),
            output: Vec::new(),
            received: Instant::now(),
            sent: Instant::now(),
        })
    }

    pub(super) fn local_ip(&self) -> io::Result<std::net::IpAddr> {
        Ok(self.socket.local_addr()?.ip())
    }
    pub(super) fn peer_ip(&self) -> io::Result<std::net::IpAddr> {
        Ok(self.socket.peer_addr()?.ip())
    }

    pub(super) fn send(&mut self, message: &Message) -> io::Result<()> {
        let bytes = serde_json::to_vec(message)?;
        if self.output.len() + bytes.len() + 1 > LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        self.output.extend(bytes);
        self.output.push(b'\n');
        self.flush()
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.output.is_empty() {
            match self.socket.write(&self.output) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.output.drain(..n);
                    self.sent = Instant::now();
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    // At most one read and one record per peer per tick. Partial records do
    // not extend the timeout, even when sent one byte at a time.
    pub(super) fn receive(&mut self) -> io::Result<Option<Message>> {
        if self.received.elapsed() > SILENCE {
            return Err(ErrorKind::TimedOut.into());
        }
        self.flush()?;
        if self.sent.elapsed() > Duration::from_secs(3) && self.output.is_empty() {
            self.send(&Message::Pulse {})?;
        }
        if !self.input.contains(&b'\n') {
            let mut buf = [0; LIMIT];
            match self.socket.read(&mut buf[..LIMIT - self.input.len()]) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.input.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        let Some(end) = self.input.iter().position(|b| *b == b'\n') else {
            if self.input.len() == LIMIT {
                return Err(ErrorKind::InvalidData.into());
            }
            return Ok(None);
        };
        let message = serde_json::from_slice(&self.input[..end])?;
        self.input.drain(..=end);
        self.received = Instant::now();
        Ok(Some(message))
    }
}
