//! Guest-side remote-seats receiver: connects to the host's dedicated TCP and
//! UDP endpoints, applies retained geometry defs, decodes latest-only UDP frames
//! off the UI thread, transmits 60 Hz held-state controller snapshots, and
//! tracks guest FPS and control-to-picture delay.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use engine_common::RenderFrame;

use super::RemoteOffer;
use super::codec::FrameDecoder;
use super::protocol::{
    ClientHello, GuestInputPacket, MAX_UDP_DATAGRAM, ReassembledFrame, RemoteGamepadState,
    RemotePointerState, ServerWelcome, SessionStateWire, TcpFramer, TcpMessage,
    UdpFrameReassembler,
};

const INPUT_SEND_INTERVAL: Duration = Duration::from_millis(16);
const WELCOME_TIMEOUT: Duration = Duration::from_secs(4);
const INPUT_RING_LEN: usize = 128;

/// Live diagnostics reported by a connected remote guest.
#[derive(Clone, Debug, Default)]
pub struct RemoteGuestDiagnostics {
    pub connected: bool,
    pub host_name: String,
    pub scenario_id: String,
    pub scenario_name: String,
    pub assigned_seats: Vec<u8>,
    pub frames_completed: u64,
    pub frames_decoded: u64,
    pub frames_dropped_stale: u64,
    pub frames_dropped_incomplete: u64,
    pub last_frame_seq: u64,
    pub guest_fps: f32,
    pub control_delay_ms: f32,
    pub host_frame_ms: f32,
    pub host_encode_ms: f32,
    pub geom_defs_applied: u64,
    pub rx_kib_s: f32,
    pub decode_errors: u64,
}

/// Snapshot published from the guest network thread to the Slint UI loop.
pub struct GuestSnapshot {
    pub welcome: Option<ServerWelcome>,
    pub state: SessionStateWire,
    pub frames: Vec<RenderFrame>,
    pub frame_seq: u64,
    pub ended_reason: Option<String>,
    pub diagnostics: RemoteGuestDiagnostics,
}

struct GuestOutgoing {
    pads: [RemoteGamepadState; 2],
    pointer: RemotePointerState,
    pads_dirty: bool,
    viewport: (u16, u16),
    viewport_dirty: bool,
}

/// Handle owned by `RemoteGuestClientScenario`.
pub struct RemoteGuestHandle {
    snapshot: Arc<Mutex<GuestSnapshot>>,
    outgoing: Arc<Mutex<GuestOutgoing>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteGuestHandle {
    pub fn connect(
        offer: &RemoteOffer,
        local_station: String,
        initial_viewport: (u16, u16),
    ) -> io::Result<Self> {
        let host_tcp = SocketAddr::new(offer.host_ip, offer.tcp_port);
        let stream = TcpStream::connect_timeout(&host_tcp, Duration::from_secs(2))?;
        let local_ip = stream.local_addr()?.ip();
        let udp = UdpSocket::bind((local_ip, 0))?;
        udp.set_nonblocking(true)?;
        let local_udp_port = udp.local_addr()?.port();

        let mut tcp = TcpFramer::new(stream)?;
        tcp.send(&TcpMessage::ClientHello(ClientHello {
            session_id: offer.session_id,
            station_name: local_station,
            viewport_w: initial_viewport.0.max(160),
            viewport_h: initial_viewport.1.max(120),
            udp_port: local_udp_port,
        }))?;

        let snapshot = Arc::new(Mutex::new(GuestSnapshot {
            welcome: None,
            state: SessionStateWire::default(),
            frames: Vec::new(),
            frame_seq: 0,
            ended_reason: None,
            diagnostics: RemoteGuestDiagnostics {
                connected: false,
                host_name: offer.host_name.clone(),
                scenario_id: offer.scenario_id.clone(),
                scenario_name: offer.scenario_name.clone(),
                ..RemoteGuestDiagnostics::default()
            },
        }));
        let outgoing = Arc::new(Mutex::new(GuestOutgoing {
            pads: [RemoteGamepadState::default(); 2],
            pointer: RemotePointerState::default(),
            pads_dirty: false,
            viewport: initial_viewport,
            viewport_dirty: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));

        let session_id = offer.session_id;
        let host_ip = offer.host_ip;
        let worker_snapshot = Arc::clone(&snapshot);
        let worker_outgoing = Arc::clone(&outgoing);
        let worker_stop = Arc::clone(&stop);

        let thread = thread::Builder::new()
            .name("remote-seats-guest".into())
            .spawn(move || {
                run_guest_worker(
                    session_id,
                    host_ip,
                    tcp,
                    udp,
                    worker_snapshot,
                    worker_outgoing,
                    worker_stop,
                );
            })?;

        Ok(Self {
            snapshot,
            outgoing,
            stop,
            thread: Some(thread),
        })
    }

    pub fn set_held_pads(&self, pads: [RemoteGamepadState; 2]) {
        let mut out = self.outgoing.lock().unwrap();
        if out.pads != pads {
            out.pads = pads;
            out.pads_dirty = true;
        }
    }

    pub fn set_held_pointer(&self, pointer: RemotePointerState) {
        let mut out = self.outgoing.lock().unwrap();
        if out.pointer != pointer {
            out.pointer = pointer;
            out.pads_dirty = true;
        }
    }

    pub fn set_viewport(&self, width: u16, height: u16) {
        let vp = (width.max(160), height.max(120));
        let mut out = self.outgoing.lock().unwrap();
        if out.viewport != vp {
            out.viewport = vp;
            out.viewport_dirty = true;
        }
    }

    pub fn with_snapshot<R>(&self, f: impl FnOnce(&GuestSnapshot) -> R) -> R {
        let guard = self.snapshot.lock().unwrap();
        f(&guard)
    }

    pub fn leave(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RemoteGuestHandle {
    fn drop(&mut self) {
        self.leave();
    }
}

fn run_guest_worker(
    session_id: u64,
    host_ip: IpAddr,
    mut tcp: TcpFramer,
    udp: UdpSocket,
    snapshot: Arc<Mutex<GuestSnapshot>>,
    outgoing: Arc<Mutex<GuestOutgoing>>,
    stop: Arc<AtomicBool>,
) {
    let Ok(mut decoder) = FrameDecoder::new() else {
        snapshot.lock().unwrap().ended_reason = Some("Could not initialize frame decoder".into());
        return;
    };
    let mut reassembler = UdpFrameReassembler::new(session_id);
    let mut tcp_inbox = Vec::new();
    let mut udp_buf = [0u8; MAX_UDP_DATAGRAM + 64];

    let started = Instant::now();
    let mut host_udp: Option<SocketAddr> = None;
    let mut applied_geom_rev = 0u64;
    let mut pending_frame: Option<ReassembledFrame> = None;

    let mut input_seq = 0u32;
    let mut last_input_sent = Instant::now() - INPUT_SEND_INTERVAL;
    let mut input_sent_at: [(u32, Instant); INPUT_RING_LEN] = [(0, Instant::now()); INPUT_RING_LEN];
    let mut last_frame_seq = 0u64;
    let mut control_delay_ms = 0.0f32;

    // Rolling 1-second metrics window.
    let mut window_started = Instant::now();
    let mut window_decoded = 0u64;
    let mut window_rx_bytes = 0u64;
    let mut guest_fps = 0.0f32;
    let mut total_completed = 0u64;
    let mut total_decoded = 0u64;
    let mut total_defs = 0u64;
    let mut decode_errors = 0u64;

    loop {
        if stop.load(Ordering::Acquire) {
            let _ = tcp.send(&TcpMessage::Leave);
            let _ = tcp.flush();
            break;
        }

        // 1. Drain reliable TCP control/geometry stream.
        tcp_inbox.clear();
        if tcp.drain_messages(&mut tcp_inbox).is_err() {
            let mut snap = snapshot.lock().unwrap();
            snap.diagnostics.connected = false;
            if snap.ended_reason.is_none() {
                snap.ended_reason = Some("Host disconnected".into());
            }
            break;
        }
        for msg in tcp_inbox.drain(..) {
            match msg {
                TcpMessage::ServerWelcome(welcome) => {
                    if welcome.session_id != session_id || welcome.host_udp_port < 1024 {
                        snapshot.lock().unwrap().ended_reason = Some("Invalid host welcome".into());
                        return;
                    }
                    let addr = SocketAddr::new(host_ip, welcome.host_udp_port);
                    let _ = udp.connect(addr);
                    host_udp = Some(addr);
                    let mut snap = snapshot.lock().unwrap();
                    snap.diagnostics.connected = true;
                    snap.diagnostics.host_name = welcome.host_name.clone();
                    snap.diagnostics.scenario_id = welcome.scenario_id.clone();
                    snap.diagnostics.scenario_name = welcome.scenario_name.clone();
                    snap.diagnostics.assigned_seats = welcome.assigned_seats.clone();
                    snap.welcome = Some(welcome);
                }
                TcpMessage::DefineGeometry { rev, id, payload } => {
                    window_rx_bytes += payload.len() as u64 + 16;
                    if decoder.apply_geometry_def(id, &payload).is_ok() {
                        applied_geom_rev = applied_geom_rev.max(rev);
                        total_defs += 1;
                    } else {
                        decode_errors += 1;
                    }
                }
                TcpMessage::SessionState(state) => {
                    let mut snap = snapshot.lock().unwrap();
                    snap.diagnostics.host_frame_ms = f32::from(state.host_frame_ms_x10) / 10.0;
                    snap.diagnostics.host_encode_ms = f32::from(state.host_encode_ms_x10) / 10.0;
                    snap.state = *state;
                }
                TcpMessage::HostExited { reason } => {
                    let mut snap = snapshot.lock().unwrap();
                    snap.diagnostics.connected = false;
                    snap.ended_reason = Some(reason);
                    return;
                }
                _ => {}
            }
        }

        if host_udp.is_none() && started.elapsed() > WELCOME_TIMEOUT {
            snapshot.lock().unwrap().ended_reason = Some("Host did not respond".into());
            break;
        }

        // 2. Forward any viewport changes reliably over TCP.
        if host_udp.is_some() {
            let vp_update = {
                let mut out = outgoing.lock().unwrap();
                if out.viewport_dirty {
                    out.viewport_dirty = false;
                    Some(out.viewport)
                } else {
                    None
                }
            };
            if let Some((viewport_w, viewport_h)) = vp_update
                && tcp
                    .send(&TcpMessage::ViewportUpdate {
                        viewport_w,
                        viewport_h,
                    })
                    .is_err()
            {
                snapshot.lock().unwrap().ended_reason = Some("Host disconnected".into());
                break;
            }
        }

        // 3. Send held-state controller and pointer input over UDP at ~60 Hz (or immediately on change).
        if let Some(target) = host_udp {
            let (pads, pointer, dirty) = {
                let mut out = outgoing.lock().unwrap();
                let d = out.pads_dirty;
                out.pads_dirty = false;
                (out.pads, out.pointer, d)
            };
            if dirty || last_input_sent.elapsed() >= INPUT_SEND_INTERVAL {
                input_seq = input_seq.wrapping_add(1).max(1);
                let now = Instant::now();
                input_sent_at[(input_seq as usize) % INPUT_RING_LEN] = (input_seq, now);
                let pkt = GuestInputPacket {
                    session_id,
                    input_seq,
                    last_frame_seq,
                    guest_fps_x10: (guest_fps * 10.0).round().clamp(0.0, 65535.0) as u16,
                    pads,
                    pointer,
                };
                let _ = udp.send_to(&pkt.encode(), target);
                last_input_sent = now;
            }
        }

        // 4. Drain incoming UDP frame fragments into latest-only reassembler.
        loop {
            match udp.recv(&mut udp_buf) {
                Ok(n) => {
                    window_rx_bytes += n as u64;
                    if let Some(frame) = reassembler.push(&udp_buf[..n]) {
                        total_completed += 1;
                        if pending_frame
                            .as_ref()
                            .is_none_or(|p| frame.frame_seq > p.frame_seq)
                        {
                            pending_frame = Some(frame);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // 5. Decode the latest complete frame once its required geometry defs are applied.
        if let Some(ready) = pending_frame.take_if(|f| f.required_geom_rev <= applied_geom_rev) {
            match decoder.decode(&ready.payload) {
                Ok(frames) => {
                    total_decoded += 1;
                    window_decoded += 1;
                    last_frame_seq = ready.frame_seq;
                    if ready.echo_input_seq != 0 {
                        let (stored_seq, sent_at) =
                            input_sent_at[(ready.echo_input_seq as usize) % INPUT_RING_LEN];
                        if stored_seq == ready.echo_input_seq {
                            let sample_ms = sent_at.elapsed().as_secs_f32() * 1000.0;
                            control_delay_ms = if control_delay_ms == 0.0 {
                                sample_ms
                            } else {
                                control_delay_ms * 0.8 + sample_ms * 0.2
                            };
                        }
                    }
                    let mut snap = snapshot.lock().unwrap();
                    snap.frames = frames;
                    snap.frame_seq = ready.frame_seq;
                    snap.diagnostics.frames_completed = total_completed;
                    snap.diagnostics.frames_decoded = total_decoded;
                    snap.diagnostics.frames_dropped_stale = reassembler.dropped_stale;
                    snap.diagnostics.frames_dropped_incomplete = reassembler.dropped_incomplete;
                    snap.diagnostics.last_frame_seq = last_frame_seq;
                    snap.diagnostics.control_delay_ms = control_delay_ms;
                    snap.diagnostics.geom_defs_applied = total_defs;
                    snap.diagnostics.decode_errors = decode_errors;
                }
                Err(_) => {
                    decode_errors += 1;
                }
            }
        }

        // 6. Update rolling guest FPS and throughput metrics every ~250 ms.
        let elapsed = window_started.elapsed();
        if elapsed >= Duration::from_millis(250) {
            let secs = elapsed.as_secs_f32().max(0.001);
            let sample_fps = window_decoded as f32 / secs;
            guest_fps = if guest_fps == 0.0 {
                sample_fps
            } else {
                guest_fps * 0.6 + sample_fps * 0.4
            };
            let rx_kib_s = (window_rx_bytes as f32 / 1024.0) / secs;
            let mut snap = snapshot.lock().unwrap();
            snap.diagnostics.guest_fps = guest_fps;
            snap.diagnostics.rx_kib_s = rx_kib_s;
            snap.diagnostics.frames_completed = total_completed;
            snap.diagnostics.frames_decoded = total_decoded;
            snap.diagnostics.frames_dropped_stale = reassembler.dropped_stale;
            snap.diagnostics.frames_dropped_incomplete = reassembler.dropped_incomplete;
            snap.diagnostics.geom_defs_applied = total_defs;
            snap.diagnostics.decode_errors = decode_errors;
            window_started = Instant::now();
            window_decoded = 0;
            window_rx_bytes = 0;
        }

        thread::sleep(Duration::from_millis(2));
    }
}
