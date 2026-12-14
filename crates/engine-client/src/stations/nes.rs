//! An NES match belongs to a single accepted station link. Each user must
//! launch their own local cartridge before that link can open a data path.
mod inputs;
mod play;
mod transport;
pub use play::{Game, Status};

use super::wire::{Message, Wire};
use async_channel::{Receiver, Sender};
use engine_nes::{CartridgeIdentity, SAVESTATE_FORMAT_VERSION, STATE_HASH_VERSION};
use serde::{Deserialize, Serialize};
use std::{
    hash::{BuildHasher, RandomState},
    io,
    net::{SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

const OFFER_TIMEOUT: Duration = Duration::from_secs(60);
const CORE: u16 = 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Peer {
    pub name: String,
    pub connection: u64,
    pub invited: bool,
    pub offered_cart: Option<(u32, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Offer {
    id: u64,
    port: u16,
    core: u16,
    hash: u16,
    save: u16,
    len: u32,
    identity: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "nes", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Packet {
    Offer { offer: Offer },
    Close { id: u64 },
    Game { from: u64, to: u64, event: Control },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Control {
    Ready {
        delay: u8,
    },
    Pause {
        paused: bool,
    },
    Hash {
        frame: u64,
        value: u64,
    },
    Save {
        frame: u64,
        offset: usize,
        bytes: String,
        last: bool,
    },
    Restored {
        frame: u64,
    },
}

struct Setup {
    socket: UdpSocket,
    host: bool,
    local: u64,
    remote: u64,
}

// Bounded even if a station stops consuming during a resync.
const QUEUE: usize = 384;

pub struct Request {
    pub(super) connection: u64,
    cart: CartridgeIdentity,
    setup: Sender<Result<Setup, String>>,
    to_game: Sender<Control>,
    from_game: Receiver<Control>,
}

struct Channel {
    setup: Receiver<Result<Setup, String>>,
    from_peer: Receiver<Control>,
    to_peer: Sender<Control>,
}

impl super::Worker {
    pub fn play_nes(&self, connection: u64, cart: CartridgeIdentity) -> Result<Game, String> {
        let (setup, ready) = async_channel::bounded(1);
        let (to_game, from_peer) = async_channel::bounded(QUEUE);
        let (to_peer, from_game) = async_channel::bounded(QUEUE);
        let request = Request {
            connection,
            cart,
            setup,
            to_game,
            from_game,
        };
        if !self.send(super::Command::Nes(request)) {
            return Err("Stations is busy. Reopen NES Library.".into());
        }
        Ok(Game::new(Channel {
            setup: ready,
            from_peer,
            to_peer,
        }))
    }
}

struct Local {
    offer: Offer,
    request: Request,
    socket: Option<UdpSocket>,
}

#[derive(Default)]
pub(super) struct Lobby {
    remote: Option<(Offer, Instant)>,
    local: Option<Local>,
}

impl Lobby {
    pub fn invited(&self) -> bool {
        self.remote.is_some() && self.local.is_none()
    }

    pub fn offered_cart(&self) -> Option<(u32, u64)> {
        self.remote
            .filter(|_| self.local.is_none())
            .map(|(offer, _)| (offer.len, offer.identity))
    }

    pub fn busy(&self) -> bool {
        self.local.is_some()
    }

    pub fn begin(&mut self, request: Request, wire: &mut Wire) -> io::Result<()> {
        if self.busy() {
            let _ = request
                .setup
                .try_send(Err("Previous game is closing. Retry.".into()));
            return Ok(());
        }
        let socket = UdpSocket::bind((wire.local_ip()?, 0))?;
        socket.set_nonblocking(true)?;
        let offer = Offer {
            id: RandomState::new().hash_one(request.connection),
            port: socket.local_addr()?.port(),
            core: CORE,
            hash: STATE_HASH_VERSION,
            save: SAVESTATE_FORMAT_VERSION,
            len: request.cart.byte_len,
            identity: request.cart.fnv1a64,
        };
        wire.send(&Message::Nes {
            packet: Packet::Offer { offer },
        })?;
        self.local = Some(Local {
            offer,
            request,
            socket: Some(socket),
        });
        Ok(())
    }

    pub fn receive(&mut self, packet: Packet) -> Result<(), String> {
        match packet {
            Packet::Offer { offer } if offer.port >= 1024 && self.remote.is_none() => {
                self.remote = Some((offer, Instant::now()));
            }
            Packet::Close { id } => {
                if self.remote.is_some_and(|(r, _)| r.id == id) {
                    self.remote = None;
                    self.local = None;
                }
            }
            Packet::Game { from, to, event } => {
                // In-flight records from a game we just closed cannot reach a new game.
                if let (Some(local), Some((remote, _))) = (&self.local, self.remote)
                    && local.offer.id == to
                    && remote.id == from
                    && !local.request.to_game.is_closed()
                {
                    local
                        .request
                        .to_game
                        .try_send(event)
                        .map_err(|_| "NES control overflow")?;
                }
            }
            _ => return Err("Invalid NES offer".into()),
        }
        Ok(())
    }

    pub fn tick(&mut self, wire: &mut Wire, host: bool) -> io::Result<()> {
        let Some(local) = &mut self.local else {
            if self
                .remote
                .is_some_and(|(_, time)| time.elapsed() >= OFFER_TIMEOUT)
            {
                self.remote = None;
            }
            return Ok(());
        };
        if local.request.from_game.is_closed() {
            wire.send(&Message::Nes {
                packet: Packet::Close { id: local.offer.id },
            })?;
            *self = Self::default();
            return Ok(());
        }
        let Some((remote, _)) = self.remote else {
            return Ok(());
        };
        let ours = local.offer;
        if let Some(socket) = local.socket.take() {
            let setup =
                if (ours.core, ours.hash, ours.save) != (remote.core, remote.hash, remote.save) {
                    Err("NES versions differ. Update both stations.".into())
                } else if (ours.len, ours.identity) != (remote.len, remote.identity) {
                    Err("Different cartridges. Select the same NES game on both stations.".into())
                } else {
                    socket.connect(SocketAddr::new(wire.peer_ip()?, remote.port))?;
                    Ok(Setup {
                        socket,
                        host,
                        local: ours.id,
                        remote: remote.id,
                    })
                };
            let _ = local.request.setup.try_send(setup);
        }
        if let Ok(event) = local.request.from_game.try_recv() {
            wire.send(&Message::Nes {
                packet: Packet::Game {
                    from: ours.id,
                    to: remote.id,
                    event,
                },
            })?;
        }
        Ok(())
    }
}
