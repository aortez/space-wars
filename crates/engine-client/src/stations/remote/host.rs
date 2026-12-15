//! Host-side remote-seats broadcaster: accepts joined station guests on a
//! dedicated TCP control/geometry stream, encodes frames off the UI thread using
//! `retained_compact_zstd1`, sends fragmented latest-only UDP datagrams, and
//! receives 60 Hz held-state controller inputs with automatic staleness release.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use engine_common::RenderFrame;

use super::codec::{FrameEncoder, HOST_RETAINED_ENTRIES, HostGeometryCache};
use super::protocol::{
    GuestInputPacket, MAX_UDP_DATAGRAM, RemoteGamepadState, RemotePointerState, SeatSummary,
    ServerWelcome, SessionStateWire, TcpFramer, TcpMessage, fragment_frame,
};

const MAX_ATTACHED_GUESTS: usize = 4;
/// Held-state input expires if no fresh UDP packet arrives within this window,
/// so lost packets or a dropped station can never leave a control stuck.
pub const INPUT_STALE_TIMEOUT: Duration = Duration::from_millis(300);
const GUEST_SILENCE_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);

/// Binding of one scenario seat to a remote station's controller slot or chosen bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSeatBinding {
    pub seat: u8,
    pub station: String,
    pub controller: u8,
    pub is_bot: bool,
}

/// What the host exposes to its scenario to build per-station views.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestViewTarget {
    pub guest_id: u64,
    pub station: String,
    pub seats: Vec<usize>,
    pub viewport: (u16, u16),
}

/// Host-side remote session lifecycle events polled by the UI loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRemoteEvent {
    GuestConnected { station: String, seats: Vec<usize> },
    SeatedGuestLost { station: String, seats: Vec<usize> },
}

/// Configuration for starting a remote-seats host broadcaster.
#[derive(Clone, Debug)]
pub struct RemoteHostConfig {
    pub bind_ip: IpAddr,
    pub host_name: String,
    pub scenario_id: String,
    pub scenario_name: String,
    pub controls_help: String,
    pub seats: Vec<SeatSummary>,
    pub remote_bindings: Vec<RemoteSeatBinding>,
    pub allowed_peers: Vec<(String, IpAddr)>,
}

/// Frame batch submitted from the host's scenario loop to the broadcaster thread.
pub enum HostFrameSubmission {
    /// One shared view broadcast to every attached guest.
    Shared(Vec<RenderFrame>),
    /// Tailored per-guest views keyed by `GuestViewTarget::guest_id`.
    PerGuest(Vec<(u64, Vec<RenderFrame>)>),
}

/// Host-side diagnostics snapshot for `status` and telemetry.
#[derive(Clone, Debug, Default)]
pub struct RemoteHostDiagnostics {
    pub session_id: u64,
    pub attached_guests: usize,
    pub guest_names: Vec<String>,
    pub frames_encoded: u64,
    pub frames_sent: u64,
    pub encode_ms_avg: f32,
    pub encode_ms_max: f32,
    pub tx_kib_s: f32,
    pub geom_defs_sent: u64,
    pub rx_input_packets: u64,
    pub active_seat_buttons: [u16; 4],
}

/// Live held-state controller and pointer snapshot from one connected guest station.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteStationInput {
    pub station: String,
    pub pads: [RemoteGamepadState; 2],
    pub pointer: RemotePointerState,
}

/// Live held-state inputs received from remote stations for bound seats and shared sandboxes.
#[derive(Default)]
struct LiveRemoteInputs {
    by_seat: HashMap<usize, (RemoteGamepadState, Instant)>,
    by_station: BTreeMap<String, ([RemoteGamepadState; 2], RemotePointerState, Instant)>,
}

impl LiveRemoteInputs {
    fn clear_station(&mut self, bindings: &[RemoteSeatBinding], station: &str) {
        self.by_station.remove(station);
        for b in bindings {
            if b.station == station {
                self.by_seat.remove(&usize::from(b.seat));
            }
        }
    }

    fn update_station(
        &mut self,
        bindings: &[RemoteSeatBinding],
        station: &str,
        pads: [RemoteGamepadState; 2],
        pointer: RemotePointerState,
        now: Instant,
    ) {
        self.by_station
            .insert(station.to_owned(), (pads, pointer, now));
        for b in bindings {
            if b.station == station && !b.is_bot {
                let pad = pads
                    .get(usize::from(b.controller))
                    .copied()
                    .unwrap_or_default();
                self.by_seat.insert(usize::from(b.seat), (pad, now));
            }
        }
    }

    fn seat_state(&self, seat: usize, now: Instant) -> RemoteGamepadState {
        let Some((state, at)) = self.by_seat.get(&seat) else {
            return RemoteGamepadState::default();
        };
        if now.saturating_duration_since(*at) > INPUT_STALE_TIMEOUT {
            return RemoteGamepadState::default();
        }
        *state
    }

    fn station_states(&self, now: Instant) -> Vec<RemoteStationInput> {
        self.by_station
            .iter()
            .map(|(station, (pads, pointer, at))| {
                if now.saturating_duration_since(*at) > INPUT_STALE_TIMEOUT {
                    RemoteStationInput {
                        station: station.clone(),
                        pads: [RemoteGamepadState::default(); 2],
                        pointer: RemotePointerState::default(),
                    }
                } else {
                    RemoteStationInput {
                        station: station.clone(),
                        pads: *pads,
                        pointer: *pointer,
                    }
                }
            })
            .collect()
    }
}

struct SharedHostState {
    allowed_peers: Vec<(String, IpAddr)>,
    bindings: Vec<RemoteSeatBinding>,
    latest_state: SessionStateWire,
    state_rev: u64,
    pending_frames: Option<HostFrameSubmission>,
    frame_rev: u64,
    view_targets: Vec<GuestViewTarget>,
    events: VecDeque<HostRemoteEvent>,
    diagnostics: RemoteHostDiagnostics,
    shutdown_reason: Option<String>,
}

/// Handle held by the host scenario loop (`host.rs`).
pub struct RemoteHostHandle {
    session_id: u64,
    tcp_port: u16,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    inputs: Arc<Mutex<LiveRemoteInputs>>,
    attached_count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteHostHandle {
    pub fn start(config: RemoteHostConfig) -> io::Result<Self> {
        let tcp_listener = TcpListener::bind((config.bind_ip, 0))?;
        tcp_listener.set_nonblocking(true)?;
        let tcp_port = tcp_listener.local_addr()?.port();

        let udp = UdpSocket::bind((config.bind_ip, 0))?;
        udp.set_nonblocking(true)?;
        let host_udp_port = udp.local_addr()?.port();

        use std::hash::{BuildHasher, RandomState};
        let session_id = RandomState::new()
            .hash_one((tcp_port, host_udp_port, Instant::now()))
            .max(1);

        let initial_state = SessionStateWire {
            seats: config.seats.clone(),
            ..SessionStateWire::default()
        };
        let shared = Arc::new((
            Mutex::new(SharedHostState {
                allowed_peers: config.allowed_peers.clone(),
                bindings: config.remote_bindings.clone(),
                latest_state: initial_state,
                state_rev: 1,
                pending_frames: None,
                frame_rev: 0,
                view_targets: Vec::new(),
                events: VecDeque::new(),
                diagnostics: RemoteHostDiagnostics {
                    session_id,
                    ..RemoteHostDiagnostics::default()
                },
                shutdown_reason: None,
            }),
            Condvar::new(),
        ));
        let inputs = Arc::new(Mutex::new(LiveRemoteInputs::default()));
        let attached_count = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let worker_shared = Arc::clone(&shared);
        let worker_inputs = Arc::clone(&inputs);
        let worker_count = Arc::clone(&attached_count);
        let worker_stop = Arc::clone(&stop);

        let thread = thread::Builder::new()
            .name("remote-seats-host".into())
            .spawn(move || {
                run_host_worker(
                    session_id,
                    host_udp_port,
                    config,
                    tcp_listener,
                    udp,
                    worker_shared,
                    worker_inputs,
                    worker_count,
                    worker_stop,
                );
            })?;

        Ok(Self {
            session_id,
            tcp_port,
            shared,
            inputs,
            attached_count,
            stop,
            thread: Some(thread),
        })
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn tcp_port(&self) -> u16 {
        self.tcp_port
    }

    pub fn attached_guest_count(&self) -> usize {
        self.attached_count.load(Ordering::Relaxed)
    }

    pub fn view_targets(&self) -> Vec<GuestViewTarget> {
        self.shared.0.lock().unwrap().view_targets.clone()
    }

    pub fn update_allowed_peers(&self, peers: Vec<(String, IpAddr)>) {
        let (lock, cv) = &*self.shared;
        let mut guard = lock.lock().unwrap();
        if guard.allowed_peers != peers {
            guard.allowed_peers = peers;
            cv.notify_one();
        }
    }

    pub fn update_session_state(&self, mut state: SessionStateWire) {
        let (lock, cv) = &*self.shared;
        let mut guard = lock.lock().unwrap();
        // Preserve host's measured encode time inside the metadata snapshot.
        state.host_encode_ms_x10 = (guard.diagnostics.encode_ms_avg * 10.0).round() as u16;
        if guard.latest_state != state {
            guard.latest_state = state;
            guard.state_rev = guard.state_rev.saturating_add(1);
            cv.notify_one();
        }
    }

    pub fn submit_frames(&self, submission: HostFrameSubmission) {
        if self.attached_guest_count() == 0 {
            return;
        }
        let (lock, cv) = &*self.shared;
        let mut guard = lock.lock().unwrap();
        guard.pending_frames = Some(submission);
        guard.frame_rev = guard.frame_rev.saturating_add(1);
        cv.notify_one();
    }

    /// Reads the latest held-state gamepad snapshot for a remotely bound seat.
    /// Automatically returns neutral/disconnected after `INPUT_STALE_TIMEOUT`.
    pub fn remote_seat_pad(&self, seat: usize) -> RemoteGamepadState {
        self.inputs.lock().unwrap().seat_state(seat, Instant::now())
    }

    /// Returns the latest held controller and pointer states for every attached
    /// guest station (stale packets auto-clear to neutral after `INPUT_STALE_TIMEOUT`).
    pub fn station_inputs(&self) -> Vec<RemoteStationInput> {
        self.inputs.lock().unwrap().station_states(Instant::now())
    }

    pub fn release_seat_binding(&self, seat: usize) {
        let (lock, _) = &*self.shared;
        let mut guard = lock.lock().unwrap();
        guard.bindings.retain(|b| usize::from(b.seat) != seat);
        self.inputs.lock().unwrap().by_seat.remove(&seat);
    }

    pub fn drain_events(&self) -> Vec<HostRemoteEvent> {
        let mut guard = self.shared.0.lock().unwrap();
        guard.events.drain(..).collect()
    }

    pub fn diagnostics(&self) -> RemoteHostDiagnostics {
        self.shared.0.lock().unwrap().diagnostics.clone()
    }

    pub fn shutdown(&mut self, reason: impl Into<String>) {
        {
            let (lock, cv) = &*self.shared;
            let mut guard = lock.lock().unwrap();
            guard.shutdown_reason = Some(reason.into());
            self.stop.store(true, Ordering::Release);
            cv.notify_one();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RemoteHostHandle {
    fn drop(&mut self) {
        self.shutdown("Host ended the session");
    }
}

struct PendingConnection {
    tcp: TcpFramer,
    peer_ip: IpAddr,
    accepted_at: Instant,
}

struct AttachedGuest {
    id: u64,
    station: String,
    udp_addr: SocketAddr,
    viewport: (u16, u16),
    tcp: TcpFramer,
    sent_geom_ids: HashSet<u32>,
    sent_geom_order: VecDeque<u32>,
    geom_rev: u64,
    frame_seq: u64,
    last_state_rev: u64,
    last_input_seq: u32,
    last_activity: Instant,
    needs_initial_frame: bool,
}

impl AttachedGuest {
    fn ensure_geom_def(&mut self, id: u32, compressed: &[u8]) -> io::Result<bool> {
        if self.sent_geom_ids.contains(&id) {
            return Ok(false);
        }
        self.geom_rev = self.geom_rev.saturating_add(1);
        self.tcp.send(&TcpMessage::DefineGeometry {
            rev: self.geom_rev,
            id,
            payload: compressed.to_vec(),
        })?;
        self.sent_geom_ids.insert(id);
        self.sent_geom_order.push_back(id);
        while self.sent_geom_order.len() > HOST_RETAINED_ENTRIES {
            if let Some(old) = self.sent_geom_order.pop_front() {
                self.sent_geom_ids.remove(&old);
            }
        }
        Ok(true)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_host_worker(
    session_id: u64,
    host_udp_port: u16,
    config: RemoteHostConfig,
    listener: TcpListener,
    udp: UdpSocket,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    inputs: Arc<Mutex<LiveRemoteInputs>>,
    attached_count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
) {
    let Ok(mut encoder) = FrameEncoder::new() else {
        return;
    };
    let mut geom_cache = HostGeometryCache::new();
    let mut pending: Vec<PendingConnection> = Vec::new();
    let mut guests: Vec<AttachedGuest> = Vec::new();
    let mut next_guest_id = 1u64;
    let mut last_shared_frames: Option<Vec<RenderFrame>> = None;
    let mut tcp_inbox = Vec::new();
    let mut udp_buf = [0u8; MAX_UDP_DATAGRAM + 64];

    // Rolling 1-second bandwidth and encode-time stats.
    let mut window_started = Instant::now();
    let mut window_tx_bytes = 0u64;
    let mut window_encode_ns = 0u64;
    let mut window_encode_count = 0u64;
    let mut window_encode_max_ns = 0u64;
    let mut total_frames_encoded = 0u64;
    let mut total_frames_sent = 0u64;
    let mut total_defs_sent = 0u64;
    let mut total_rx_inputs = 0u64;

    loop {
        if stop.load(Ordering::Acquire) {
            let reason = shared
                .0
                .lock()
                .unwrap()
                .shutdown_reason
                .clone()
                .unwrap_or_else(|| "Host ended the session".into());
            for guest in &mut guests {
                let _ = guest.tcp.send(&TcpMessage::HostExited {
                    reason: reason.clone(),
                });
                let _ = guest.tcp.flush();
            }
            break;
        }

        // 1. Accept any incoming TCP connections from allowed station peer IPs.
        let (allowed_peers, bindings, state_snapshot, state_rev) = {
            let guard = shared.0.lock().unwrap();
            (
                guard.allowed_peers.clone(),
                guard.bindings.clone(),
                guard.latest_state.clone(),
                guard.state_rev,
            )
        };
        while pending.len() + guests.len() < MAX_ATTACHED_GUESTS * 2 {
            match listener.accept() {
                Ok((stream, addr)) => {
                    let ip = addr.ip();
                    if allowed_peers
                        .iter()
                        .any(|(_, allowed_ip)| *allowed_ip == ip)
                        && let Ok(tcp) = TcpFramer::new(stream)
                    {
                        pending.push(PendingConnection {
                            tcp,
                            peer_ip: ip,
                            accepted_at: Instant::now(),
                        });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // 2. Complete handshakes on pending TCP connections.
        let mut i = 0;
        while i < pending.len() {
            if pending[i].accepted_at.elapsed() > HANDSHAKE_TIMEOUT {
                pending.remove(i);
                continue;
            }
            tcp_inbox.clear();
            if pending[i].tcp.drain_messages(&mut tcp_inbox).is_err() {
                pending.remove(i);
                continue;
            }
            let Some(first) = tcp_inbox.drain(..).next() else {
                i += 1;
                continue;
            };
            let conn = pending.remove(i);
            let TcpMessage::ClientHello(hello) = first else {
                continue;
            };
            let peer_allowed = hello.session_id == session_id
                && hello.udp_port >= 1024
                && allowed_peers
                    .iter()
                    .any(|(name, ip)| *name == hello.station_name && *ip == conn.peer_ip);
            if !peer_allowed || guests.len() >= MAX_ATTACHED_GUESTS {
                continue;
            }
            // Replace any prior connection from the same station cleanly.
            guests.retain(|g| g.station != hello.station_name);
            let mut station_bindings: Vec<&RemoteSeatBinding> = bindings
                .iter()
                .filter(|b| b.station == hello.station_name)
                .collect();
            station_bindings.sort_by_key(|b| (b.controller, b.seat));
            let assigned_seats: Vec<u8> = station_bindings.iter().map(|b| b.seat).collect();
            let mut tcp = conn.tcp;
            let welcome = ServerWelcome {
                session_id,
                scenario_id: config.scenario_id.clone(),
                scenario_name: config.scenario_name.clone(),
                host_name: config.host_name.clone(),
                host_udp_port,
                assigned_seats: assigned_seats.clone(),
                controls_help: config.controls_help.clone(),
            };
            if tcp.send(&TcpMessage::ServerWelcome(welcome)).is_err()
                || tcp
                    .send(&TcpMessage::SessionState(Box::new(state_snapshot.clone())))
                    .is_err()
            {
                continue;
            }
            let guest_id = next_guest_id;
            next_guest_id += 1;
            let station_name = hello.station_name.clone();
            guests.push(AttachedGuest {
                id: guest_id,
                station: hello.station_name,
                udp_addr: SocketAddr::new(conn.peer_ip, hello.udp_port),
                viewport: (hello.viewport_w.max(160), hello.viewport_h.max(120)),
                tcp,
                sent_geom_ids: HashSet::new(),
                sent_geom_order: VecDeque::new(),
                geom_rev: 0,
                frame_seq: 0,
                last_state_rev: state_rev,
                last_input_seq: 0,
                last_activity: Instant::now(),
                needs_initial_frame: true,
            });
            let mut guard = shared.0.lock().unwrap();
            guard.events.push_back(HostRemoteEvent::GuestConnected {
                station: station_name,
                seats: assigned_seats.into_iter().map(usize::from).collect(),
            });
        }

        // 3. Drain incoming UDP input packets from guests.
        let now = Instant::now();
        loop {
            match udp.recv_from(&mut udp_buf) {
                Ok((n, src)) => {
                    if let Some(pkt) = GuestInputPacket::decode(&udp_buf[..n])
                        && pkt.session_id == session_id
                        && let Some(guest) = guests.iter_mut().find(|g| g.udp_addr == src)
                    {
                        guest.last_activity = now;
                        let newer = guest.last_input_seq == 0
                            || pkt.input_seq.wrapping_sub(guest.last_input_seq) < 0x8000_0000;
                        if newer {
                            guest.last_input_seq = pkt.input_seq;
                            total_rx_inputs += 1;
                            inputs.lock().unwrap().update_station(
                                &bindings,
                                &guest.station,
                                pkt.pads,
                                pkt.pointer,
                                now,
                            );
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // 4. Service guest TCP streams (viewport updates, leave, state sync, disconnects).
        let mut disconnected: Vec<String> = Vec::new();
        let mut gi = 0;
        while gi < guests.len() {
            let still_member = allowed_peers
                .iter()
                .any(|(name, _)| *name == guests[gi].station);
            if !still_member || guests[gi].last_activity.elapsed() > GUEST_SILENCE_TIMEOUT {
                let removed = guests.remove(gi);
                disconnected.push(removed.station);
                continue;
            }
            tcp_inbox.clear();
            let mut drop_guest = guests[gi].tcp.drain_messages(&mut tcp_inbox).is_err();
            if !drop_guest {
                for msg in tcp_inbox.drain(..) {
                    guests[gi].last_activity = Instant::now();
                    match msg {
                        TcpMessage::ViewportUpdate {
                            viewport_w,
                            viewport_h,
                        } => {
                            guests[gi].viewport = (viewport_w.max(160), viewport_h.max(120));
                        }
                        TcpMessage::Leave => {
                            drop_guest = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            if !drop_guest && guests[gi].last_state_rev != state_rev {
                if guests[gi]
                    .tcp
                    .send(&TcpMessage::SessionState(Box::new(state_snapshot.clone())))
                    .is_err()
                {
                    drop_guest = true;
                } else {
                    guests[gi].last_state_rev = state_rev;
                }
            }
            if drop_guest {
                let removed = guests.remove(gi);
                disconnected.push(removed.station);
            } else {
                gi += 1;
            }
        }

        if !disconnected.is_empty() {
            let mut live_inputs = inputs.lock().unwrap();
            let mut guard = shared.0.lock().unwrap();
            for station in disconnected {
                live_inputs.clear_station(&bindings, &station);
                let lost_seats: Vec<usize> = bindings
                    .iter()
                    .filter(|b| b.station == station && !b.is_bot)
                    .map(|b| usize::from(b.seat))
                    .collect();
                if !lost_seats.is_empty() {
                    guard.events.push_back(HostRemoteEvent::SeatedGuestLost {
                        station,
                        seats: lost_seats,
                    });
                }
            }
        }

        // Refresh attached guest count and view targets for the host loop.
        attached_count.store(guests.len(), Ordering::Relaxed);
        {
            let mut guard = shared.0.lock().unwrap();
            guard.view_targets = guests
                .iter()
                .map(|g| {
                    let mut station_bindings: Vec<&RemoteSeatBinding> =
                        bindings.iter().filter(|b| b.station == g.station).collect();
                    station_bindings.sort_by_key(|b| (b.controller, b.seat));
                    GuestViewTarget {
                        guest_id: g.id,
                        station: g.station.clone(),
                        seats: station_bindings
                            .iter()
                            .map(|b| usize::from(b.seat))
                            .collect(),
                        viewport: g.viewport,
                    }
                })
                .collect();
        }

        // 5. Take the latest frame submission (or replay cached frame for a fresh joiner).
        let submission = {
            let mut guard = shared.0.lock().unwrap();
            guard.pending_frames.take()
        };
        let to_send = match submission {
            Some(HostFrameSubmission::Shared(frames)) => {
                last_shared_frames = Some(frames.clone());
                Some(HostFrameSubmission::Shared(frames))
            }
            Some(per_guest) => Some(per_guest),
            None => {
                if guests.iter().any(|g| g.needs_initial_frame) {
                    last_shared_frames.clone().map(HostFrameSubmission::Shared)
                } else {
                    None
                }
            }
        };

        if let Some(batch) = to_send
            && !guests.is_empty()
        {
            let encode_started = Instant::now();
            match batch {
                HostFrameSubmission::Shared(frames) => {
                    if let Ok(encoded) = encoder.encode(&frames, &mut geom_cache) {
                        let encode_ns = encode_started.elapsed().as_nanos() as u64;
                        window_encode_ns += encode_ns;
                        window_encode_count += 1;
                        window_encode_max_ns = window_encode_max_ns.max(encode_ns);
                        total_frames_encoded += 1;
                        for guest in &mut guests {
                            let mut defs_this = 0u64;
                            let mut ok = true;
                            for (id, def_bytes) in &encoded.referenced_defs {
                                match guest.ensure_geom_def(*id, def_bytes) {
                                    Ok(true) => {
                                        defs_this += 1;
                                        window_tx_bytes += def_bytes.len() as u64 + 16;
                                    }
                                    Ok(false) => {}
                                    Err(_) => {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                            if !ok {
                                continue;
                            }
                            let _ = guest.tcp.flush();
                            total_defs_sent += defs_this;
                            guest.frame_seq = guest.frame_seq.saturating_add(1);
                            guest.needs_initial_frame = false;
                            if let Some(frags) = fragment_frame(
                                session_id,
                                guest.frame_seq,
                                guest.geom_rev,
                                guest.last_input_seq,
                                &encoded.payload,
                            ) {
                                for frag in &frags {
                                    let _ = udp.send_to(frag, guest.udp_addr);
                                    window_tx_bytes += frag.len() as u64;
                                }
                                total_frames_sent += 1;
                            }
                        }
                    }
                }
                HostFrameSubmission::PerGuest(list) => {
                    for (guest_id, frames) in list {
                        let Some(guest) = guests.iter_mut().find(|g| g.id == guest_id) else {
                            continue;
                        };
                        let t0 = Instant::now();
                        let Ok(encoded) = encoder.encode(&frames, &mut geom_cache) else {
                            continue;
                        };
                        let encode_ns = t0.elapsed().as_nanos() as u64;
                        window_encode_ns += encode_ns;
                        window_encode_count += 1;
                        window_encode_max_ns = window_encode_max_ns.max(encode_ns);
                        total_frames_encoded += 1;
                        let mut defs_this = 0u64;
                        let mut ok = true;
                        for (id, def_bytes) in &encoded.referenced_defs {
                            match guest.ensure_geom_def(*id, def_bytes) {
                                Ok(true) => {
                                    defs_this += 1;
                                    window_tx_bytes += def_bytes.len() as u64 + 16;
                                }
                                Ok(false) => {}
                                Err(_) => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            continue;
                        }
                        let _ = guest.tcp.flush();
                        total_defs_sent += defs_this;
                        guest.frame_seq = guest.frame_seq.saturating_add(1);
                        guest.needs_initial_frame = false;
                        if let Some(frags) = fragment_frame(
                            session_id,
                            guest.frame_seq,
                            guest.geom_rev,
                            guest.last_input_seq,
                            &encoded.payload,
                        ) {
                            for frag in &frags {
                                let _ = udp.send_to(frag, guest.udp_addr);
                                window_tx_bytes += frag.len() as u64;
                            }
                            total_frames_sent += 1;
                        }
                    }
                }
            }
        }

        // 6. Refresh diagnostics once per ~250 ms or on count change.
        let elapsed = window_started.elapsed();
        if elapsed >= Duration::from_millis(250) {
            let secs = elapsed.as_secs_f32().max(0.001);
            let avg_ms = if window_encode_count > 0 {
                (window_encode_ns as f32 / window_encode_count as f32) / 1_000_000.0
            } else {
                0.0
            };
            let max_ms = window_encode_max_ns as f32 / 1_000_000.0;
            let tx_kib_s = (window_tx_bytes as f32 / 1024.0) / secs;
            let active_seat_buttons = {
                let live = inputs.lock().unwrap();
                let t = Instant::now();
                std::array::from_fn(|seat| live.seat_state(seat, t).buttons)
            };
            let mut guard = shared.0.lock().unwrap();
            guard.diagnostics = RemoteHostDiagnostics {
                session_id,
                attached_guests: guests.len(),
                guest_names: guests.iter().map(|g| g.station.clone()).collect(),
                frames_encoded: total_frames_encoded,
                frames_sent: total_frames_sent,
                encode_ms_avg: avg_ms,
                encode_ms_max: max_ms,
                tx_kib_s,
                geom_defs_sent: total_defs_sent,
                rx_input_packets: total_rx_inputs,
                active_seat_buttons,
            };
            window_started = Instant::now();
            window_tx_bytes = 0;
            window_encode_ns = 0;
            window_encode_count = 0;
            window_encode_max_ns = 0;
        } else {
            let active_seat_buttons = {
                let live = inputs.lock().unwrap();
                let t = Instant::now();
                std::array::from_fn(|seat| live.seat_state(seat, t).buttons)
            };
            let mut guard = shared.0.lock().unwrap();
            guard.diagnostics.rx_input_packets = total_rx_inputs;
            guard.diagnostics.active_seat_buttons = active_seat_buttons;
        }

        // Wait briefly for the next frame submission or poll tick (2 ms).
        let (lock, cv) = &*shared;
        let guard = lock.lock().unwrap();
        if guard.pending_frames.is_none() && !stop.load(Ordering::Relaxed) {
            let _ = cv.wait_timeout(guard, Duration::from_millis(2));
        }
    }
}
