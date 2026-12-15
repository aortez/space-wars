//! LAN sessions exist only while the Stations page is open or a session
//! survives it. Socket I/O, Avahi and the kiosk lease live off the UI thread.
pub mod chess;
pub mod clock;
mod discovery;
pub mod nes;
pub mod remote;
mod session;
#[cfg(test)]
mod tests;
mod wire;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4 as Address, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use discovery::Discovery;
use session::Session;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub name: String,
    pub address: Address,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    name: Option<String>,
    port: Option<u16>,
    loopback_only: bool,
    saved: Vec<Station>,
}

fn valid_address(address: Address, loopback: bool) -> bool {
    let ip = address.ip();
    address.port() >= 1024
        && if loopback {
            ip.is_loopback()
        } else {
            ip.is_private() || ip.is_link_local()
        }
}

fn hostname() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(name) = nix::unistd::gethostname()
        && let Some(short) = name.to_str().and_then(|s| s.split('.').next())
        && wire::valid_name(short)
    {
        return short.to_string();
    }
    format!("Station-{}", std::process::id())
}

fn read(path: &Path) -> io::Result<String> {
    let mut data = String::new();
    match std::fs::File::open(path) {
        Ok(file) => file.take(16385).read_to_string(&mut data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e),
    };
    if data.len() > 16384 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

/// Host's live Multiplayer Lobby selection mirrored to connected guests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LobbySelection {
    pub mode: String,
    pub summary: String,
}

pub(super) fn valid_lobby(selection: &LobbySelection) -> bool {
    !selection.mode.is_empty()
        && selection.mode.len() <= 32
        && selection.summary.len() <= 160
        && !selection.mode.chars().any(char::is_control)
        && !selection.summary.chars().any(char::is_control)
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct View {
    pub name: String,
    pub status: String,
    pub stations: Vec<(Station, bool)>,
    pub members: Vec<String>,
    pub is_host: bool,
    pub local_ip: Option<std::net::IpAddr>,
    pub connected_peers: Vec<(String, std::net::IpAddr)>,
    pub request: Option<(u64, String)>,
    pub waiting: bool,
    pub chess: chess::View,
    pub nes: Option<nes::Peer>,
    pub remote_offer: Option<remote::RemoteOffer>,
    pub lobby: Option<LobbySelection>,
    pub guest_pilots: Vec<(String, String)>,
    pub clock_peers: Vec<String>,
    pub processed: u64,
}

pub enum Command {
    Join(Station),
    Decide(u64, bool),
    Leave,
    Chess(chess::Command),
    Nes(nes::Request),
    RemoteAnnounce(Option<remote::HostAnnouncement>),
    UpdateLobby(LobbySelection),
    SetLobbyPilot(String),
    SetClockActive(bool),
    Clock { to: String, packet: clock::Packet },
}

pub struct Worker {
    visible: Arc<AtomicBool>,
    commands: async_channel::Sender<(u64, Command)>,
    state: Arc<Mutex<View>>,
    clock_inbox: Arc<Mutex<VecDeque<(String, clock::Packet)>>>,
}

impl Worker {
    pub fn start(dir: PathBuf) -> Self {
        let (commands, rx) = async_channel::bounded(16);
        let visible = Arc::new(AtomicBool::new(true));
        let shown = visible.clone();
        let state = Arc::new(Mutex::new(View {
            status: "Opening Stations…".into(),
            ..View::default()
        }));
        let clock_inbox = Arc::new(Mutex::new(VecDeque::new()));
        let shared = state.clone();
        let shared_clock = clock_inbox.clone();
        if std::thread::Builder::new()
            .name("stations".into())
            .spawn(move || {
                if let Err(message) =
                    async_io::block_on(run(dir, rx, &shared, &shared_clock, &shown))
                {
                    *shared.lock().unwrap() = View {
                        status: message.into(),
                        ..View::default()
                    };
                }
            })
            .is_err()
        {
            state.lock().unwrap().status = "Could not start Stations".into();
        }
        Self {
            commands,
            state,
            visible,
            clock_inbox,
        }
    }

    pub fn snapshot(&self) -> View {
        self.state.lock().unwrap().clone()
    }

    pub fn send(&self, command: Command) -> bool {
        self.submit(command).is_some()
    }

    /// The snapshot bearing this number includes the result of the command.
    pub fn submit(&self, command: Command) -> Option<u64> {
        use std::sync::atomic::AtomicU64;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.commands.try_send((id, command)).ok().map(|_| id)
    }

    // Closing the page cannot be lost behind a full queue.
    pub fn show(&self, visible: bool) {
        self.visible.store(visible, Ordering::Release);
    }

    pub fn stopped(&self) -> bool {
        self.commands.is_closed()
    }

    pub fn announce_remote(&self, announcement: Option<remote::HostAnnouncement>) -> bool {
        self.send(Command::RemoteAnnounce(announcement))
    }

    pub fn update_lobby(&self, selection: LobbySelection) -> bool {
        self.send(Command::UpdateLobby(selection))
    }

    pub fn set_lobby_pilot(&self, pilot: String) -> bool {
        self.send(Command::SetLobbyPilot(pilot))
    }

    pub fn set_clock_active(&self, active: bool) -> bool {
        self.send(Command::SetClockActive(active))
    }

    pub fn send_clock(&self, to: String, packet: clock::Packet) -> bool {
        self.send(Command::Clock { to, packet })
    }

    pub fn drain_clock_inbox(&self) -> Vec<(String, clock::Packet)> {
        self.clock_inbox.lock().unwrap().drain(..).collect()
    }
}

type Result = std::result::Result<(), &'static str>;

async fn run(
    dir: PathBuf,
    rx: async_channel::Receiver<(u64, Command)>,
    state: &Mutex<View>,
    clock_inbox: &Mutex<VecDeque<(String, clock::Packet)>>,
    visible: &AtomicBool,
) -> Result {
    #[cfg(all(target_os = "linux", feature = "pi-kiosk"))]
    {
        use spacewars_control::network::{SETUP_RENEW_INTERVAL, SetupHold};
        // Loopback worker tests also run in the GPU job, without the Pi
        // device service. A shipped kiosk always takes the setup hold.
        #[cfg(test)]
        if read(&dir.join("stations.toml"))
            .ok()
            .and_then(|text| toml::from_str::<Config>(&text).ok())
            .is_some_and(|config| config.loopback_only)
        {
            return serve(dir, rx, state, clock_inbox, visible).await;
        }
        let hold = SetupHold::new().map_err(|_| "Cannot request Wi-Fi protection")?;
        let result = if hold.admit().await.is_ok() {
            futures_lite::future::or(serve(dir, rx, state, clock_inbox, visible), async {
                loop {
                    async_io::Timer::after(SETUP_RENEW_INTERVAL).await;
                    if hold.renew().await.is_err() {
                        return Err("Lost Wi-Fi protection. Reopen Stations to retry.");
                    }
                }
            })
            .await
        } else {
            Err("Wi-Fi unavailable. Check Network and reopen Stations.")
        };
        // The session, its listener and Avahi are all gone before release.
        let _ = hold.release().await;
        result
    }
    #[cfg(not(all(target_os = "linux", feature = "pi-kiosk")))]
    serve(dir, rx, state, clock_inbox, visible).await
}

struct Room {
    local: Station,
    session: Session,
    chess: chess::Controller,
    saved: Vec<Station>,
    recent: Vec<Station>,
    path: PathBuf,
    listener: Option<(TcpListener, Option<Discovery>)>,
    discovery_ok: bool,
}

impl Room {
    fn open(dir: PathBuf) -> io::Result<Self> {
        let config: Config = toml::from_str(&read(&dir.join("stations.toml"))?)
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if config.saved.len() > 20 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let path = dir.join("recent-stations.json");
        let data = read(&path)?;
        let recent: Vec<Station> = if data.is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&data)?
        };
        let name = config.name.unwrap_or_else(hostname);
        let port = config.port.unwrap_or(43587);
        if !wire::valid_name(&name)
            || port < 1024
            || recent.len() > 12
            || config.saved.iter().chain(&recent).any(|s| {
                !wire::valid_name(&s.name) || !valid_address(s.address, config.loopback_only)
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let ip = if config.loopback_only {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        Ok(Self {
            local: Station {
                name,
                address: Address::new(ip, port),
            },
            session: Session::default(),
            chess: chess::Controller::open(dir),
            saved: config.saved,
            recent,
            path,
            listener: None,
            discovery_ok: false,
        })
    }

    fn remember(&mut self, station: Station) -> io::Result<()> {
        self.recent
            .retain(|s| s.address != station.address && s.name != station.name);
        self.recent.insert(0, station);
        self.recent.truncate(12);
        let dir = self.path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, &self.recent)?;
        file.persist(&self.path)?;
        Ok(())
    }

    fn listen(&mut self) -> io::Result<()> {
        if !self.session.joinable() {
            self.listener = None;
            return Ok(());
        }
        let loopback = self.local.address.ip().is_loopback();
        if self.listener.is_none() {
            let socket = TcpListener::bind(self.local.address)?;
            socket.set_nonblocking(true)?;
            let discovery = (!loopback).then(|| Discovery::open(&self.local));
            self.listener = Some((socket, discovery));
        }
        let (listener, discovery) = self.listener.as_mut().unwrap();
        self.discovery_ok = discovery.as_mut().is_some_and(|d| d.read(&self.local));
        match listener.accept() {
            Ok((socket, SocketAddr::V4(address))) if valid_address(address, loopback) => {
                let _ = self.session.attach(
                    socket,
                    Station {
                        name: String::new(),
                        address,
                    },
                    &self.local,
                    false,
                );
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn view(&self) -> View {
        let mut view = View {
            name: self.local.name.clone(),
            status: self.session.status.clone(),
            chess: self.chess.view.clone(),
            nes: self.session.nes_peer(),
            remote_offer: self.session.remote_offer(),
            lobby: self.session.lobby(),
            guest_pilots: self.session.guest_pilots(),
            clock_peers: self.session.clock_peers(&self.local),
            members: self.session.members().to_vec(),
            is_host: self.session.is_host(),
            local_ip: self.session.local_bind_ip(),
            connected_peers: self.session.connected_peers(),
            request: self.session.request().map(|(id, name)| (id, name.into())),
            waiting: !self.session.idle() && self.session.members().is_empty(),
            ..View::default()
        };
        if self.session.idle() {
            if let Some((_, Some(discovery))) = &self.listener
                && self.discovery_ok
            {
                for s in discovery.stations() {
                    if !view.stations.iter().any(|(other, _)| other == s) {
                        view.stations.push((s.clone(), false));
                    }
                }
            }
            for s in self.saved.iter().chain(&self.recent) {
                if !view
                    .stations
                    .iter()
                    .any(|(other, _)| other.address == s.address)
                {
                    view.stations.push((s.clone(), true));
                }
            }
            if view.status.is_empty() {
                view.status = if self.discovery_ok {
                    "Choose a station to ask to join, or wait here for a request."
                } else {
                    "Discovery unavailable. You can still use a saved station."
                }
                .into();
            }
        }
        view
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Nes(request) => self.session.play_nes(request),
            Command::RemoteAnnounce(announcement) => self.session.announce_remote(announcement),
            Command::UpdateLobby(selection) => self.session.update_lobby(selection),
            Command::SetLobbyPilot(pilot) => self.session.set_lobby_pilot(pilot),
            Command::SetClockActive(active) => self.session.set_clock_active(active, &self.local),
            Command::Clock { to, packet } => {
                let _ = self.session.send_clock(&self.local, &to, packet);
            }
            Command::Chess(command) => self.chess.command(command, &mut self.session, &self.local),
            Command::Leave => self.session.leave(),
            Command::Decide(id, accept) => self.session.decide(id, accept, &self.local),
            Command::Join(station)
                if self.session.idle()
                    && self.view().stations.iter().any(|(s, _)| s == &station) =>
            {
                self.listener = None;
                let result =
                    TcpStream::connect_timeout(&station.address.into(), Duration::from_secs(2))
                        .and_then(|socket| {
                            self.session
                                .attach(socket, station.clone(), &self.local, true)
                        });
                if result.is_err() {
                    self.session.status = format!("Could not reach {}", station.name);
                }
            }
            _ => {}
        }
    }
}

async fn serve(
    dir: PathBuf,
    rx: async_channel::Receiver<(u64, Command)>,
    state: &Mutex<View>,
    clock_inbox: &Mutex<VecDeque<(String, clock::Packet)>>,
    visible: &AtomicBool,
) -> Result {
    let mut room =
        Room::open(dir).map_err(|_| "Check the local station name and saved addresses.")?;
    let mut processed = 0;
    loop {
        while let Ok((id, command)) = rx.try_recv() {
            processed = id;
            room.command(command);
        }
        if rx.is_closed() || (!visible.load(Ordering::Acquire) && room.session.members().is_empty())
        {
            *state.lock().unwrap() = View::default();
            return Ok(());
        }
        room.listen()
            .map_err(|_| "Cannot listen. Check the station port and try again.")?;
        room.session.tick(&room.local);
        if !room.session.clock_inbox.is_empty() {
            let mut inbox = clock_inbox.lock().unwrap();
            for item in room.session.clock_inbox.drain(..) {
                if inbox.len() >= clock::MAX_INBOX {
                    inbox.pop_front();
                }
                inbox.push_back(item);
            }
        }
        room.chess.tick(&mut room.session, &room.local);
        if let Some(station) = room.session.accepted.take()
            && room.remember(station).is_err()
        {
            room.session.status = "Could not save this station".into();
        }
        let mut view = room.view();
        view.processed = processed;
        *state.lock().unwrap() = view;
        let interval = if room.session.nes_active() { 2 } else { 40 };
        async_io::Timer::after(Duration::from_millis(interval)).await;
    }
}
