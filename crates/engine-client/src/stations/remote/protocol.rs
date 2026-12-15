//! Wire protocol types, bounded TCP framing, and latest-only UDP reassembly
//! for remote-seats streaming.

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;

use serde::{Deserialize, Serialize};

/// Maximum UDP datagram payload size (conservative Wi-Fi MTU headroom).
pub const MAX_UDP_DATAGRAM: usize = 1200;
/// Binary header length of a host->guest UDP frame fragment.
pub const FRAME_HEADER_LEN: usize = 36;
/// Maximum compressed bytes carried per UDP frame fragment.
pub const MAX_FRAGMENT_PAYLOAD: usize = MAX_UDP_DATAGRAM - FRAME_HEADER_LEN;
/// Maximum fragments in one UDP frame (~74 KiB compressed).
pub const MAX_FRAGMENTS: usize = 64;
/// Fixed size of a guest->host held-state input UDP datagram.
pub const INPUT_DATAGRAM_LEN: usize = 59;

const FRAME_MAGIC: [u8; 4] = *b"SWRF";
const INPUT_MAGIC: [u8; 4] = *b"SWRI";

const MAX_TCP_MESSAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TCP_OUTBUF_BYTES: usize = 4 * 1024 * 1024;

/// Summary of one seat in an active remote session (fits inside the 1 KiB
/// Stations control wire).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatSummary {
    /// 0-based seat index (0 = Player 1, 1 = Player 2).
    pub seat: u8,
    /// Station hosting or driving this seat.
    pub station: String,
    /// Human-readable controller label ("P1", "P2", "Human", "Legacy bot", ...).
    pub controller: String,
    /// Side label where a scenario has sides ("Player 1" / "Player 2").
    pub side: String,
    /// True when driven by a bot rather than a human controller.
    pub is_bot: bool,
}

/// Tiny announcement exchanged on the existing 1 KiB Stations TCP control wire.
/// Only the Stations host sends these packets to connected guests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "remote", rename_all = "snake_case", deny_unknown_fields)]
pub enum WirePacket {
    Announce {
        session_id: u64,
        tcp_port: u16,
        scenario_id: String,
        scenario_name: String,
        seats: Vec<SeatSummary>,
        #[serde(default)]
        auto_join: bool,
    },
    Closed {
        session_id: u64,
    },
}

/// Wire mirror of `render::FrameLayout`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameLayoutWire {
    #[default]
    EqualHorizontal,
    SpacewarsLocalPlay,
    PlayerViewsWithMinimaps,
}

/// Wire mirror of `client_scenarios::PlayerPanelState`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerPanelWire {
    pub name: String,
    pub status: String,
    pub status_fraction: f32,
    pub rgba: [f32; 4],
}

/// Wire mirror of `client_scenarios::CenterPanelState`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CenterPanelWire {
    pub player_1: PlayerPanelWire,
    pub player_2: PlayerPanelWire,
    pub planet_score_label: String,
    pub player_1_planet_fraction: f32,
    pub player_2_planet_fraction: f32,
    pub player_1_planet_score: String,
    pub free_planet_score: String,
    pub player_2_planet_score: String,
    pub message_text: String,
    pub performance_text: String,
}

/// Wire mirror of `scoreboard::SeatRoundResult`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeatRoundResultWire {
    pub seat: u8,
    pub side: u8,
    pub controller: String,
    pub planets: u32,
    pub alive: bool,
    pub rgba: [f32; 4],
}

/// Wire mirror of `scoreboard::RoundResult`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoundResultWire {
    /// `Some(0..4)` for an individual `MatchOutcome::Winner`, `None` for a side win or draw.
    pub winner: Option<u8>,
    /// `Some(0..4)` for `MatchOutcome::SideWinner` in team matches.
    #[serde(default)]
    pub winner_side: Option<u8>,
    pub elapsed_ms: u64,
    pub planets: [u32; 2],
    pub controllers: [String; 2],
    /// Per-seat summary for 3- and 4-seat matches; empty for classic 2-seat rounds.
    #[serde(default)]
    pub seats: Vec<SeatRoundResultWire>,
}

/// Reliable host->guest session metadata snapshot (layout, panels, results, diagnostics).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStateWire {
    pub scenario_revision: u64,
    pub layout: FrameLayoutWire,
    pub paused: bool,
    pub is_game_over: bool,
    pub game_over_message: Option<String>,
    pub center_panel: Option<CenterPanelWire>,
    pub round_result: Option<RoundResultWire>,
    pub host_frame_ms_x10: u16,
    pub host_encode_ms_x10: u16,
    pub seats: Vec<SeatSummary>,
    pub notice: Option<String>,
}

/// Pure held-state snapshot of one controller slot (never edge-triggered presses,
/// so lost UDP datagrams cannot stick any button).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteGamepadState {
    /// Bit 0 = connected; bits 1..=10 = dpad_up, dpad_down, dpad_left, dpad_right,
    /// left_bumper, right_bumper, south, east, north, west.
    pub buttons: u16,
    /// Quantized stick axes (`-32767..=32767` maps to `-1.0..=1.0`).
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
    /// Quantized triggers (`0..=255` maps to `0.0..=1.0`).
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl RemoteGamepadState {
    pub const BIT_CONNECTED: u16 = 1 << 0;
    pub const BIT_DPAD_UP: u16 = 1 << 1;
    pub const BIT_DPAD_DOWN: u16 = 1 << 2;
    pub const BIT_DPAD_LEFT: u16 = 1 << 3;
    pub const BIT_DPAD_RIGHT: u16 = 1 << 4;
    pub const BIT_LEFT_BUMPER: u16 = 1 << 5;
    pub const BIT_RIGHT_BUMPER: u16 = 1 << 6;
    pub const BIT_SOUTH: u16 = 1 << 7;
    pub const BIT_EAST: u16 = 1 << 8;
    pub const BIT_NORTH: u16 = 1 << 9;
    pub const BIT_WEST: u16 = 1 << 10;

    pub fn pack_axis(v: f32) -> i16 {
        (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
    }

    pub fn unpack_axis(v: i16) -> f32 {
        (f32::from(v) / 32767.0).clamp(-1.0, 1.0)
    }

    pub fn pack_trigger(v: f32) -> u8 {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    pub fn unpack_trigger(v: u8) -> f32 {
        f32::from(v) / 255.0
    }

    fn write_to(&self, out: &mut [u8; 12]) {
        out[0..2].copy_from_slice(&self.buttons.to_le_bytes());
        out[2..4].copy_from_slice(&self.left_stick_x.to_le_bytes());
        out[4..6].copy_from_slice(&self.left_stick_y.to_le_bytes());
        out[6..8].copy_from_slice(&self.right_stick_x.to_le_bytes());
        out[8..10].copy_from_slice(&self.right_stick_y.to_le_bytes());
        out[10] = self.left_trigger;
        out[11] = self.right_trigger;
    }

    fn read_from(src: &[u8]) -> Self {
        Self {
            buttons: u16::from_le_bytes([src[0], src[1]]),
            left_stick_x: i16::from_le_bytes([src[2], src[3]]),
            left_stick_y: i16::from_le_bytes([src[4], src[5]]),
            right_stick_x: i16::from_le_bytes([src[6], src[7]]),
            right_stick_y: i16::from_le_bytes([src[8], src[9]]),
            left_trigger: src[10],
            right_trigger: src[11],
        }
    }
}

/// Pure held-state world-space pointer/touch snapshot carried in
/// `GuestInputPacket` alongside controller pads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RemotePointerState {
    pub pressed: bool,
    pub x: f32,
    pub y: f32,
}

impl RemotePointerState {
    fn write_to(&self, out: &mut [u8; 9]) {
        out[0] = u8::from(self.pressed);
        out[1..5].copy_from_slice(&self.x.to_le_bytes());
        out[5..9].copy_from_slice(&self.y.to_le_bytes());
    }

    fn read_from(src: &[u8]) -> Option<Self> {
        let pressed = src[0] != 0;
        let x = f32::from_le_bytes([src[1], src[2], src[3], src[4]]);
        let y = f32::from_le_bytes([src[5], src[6], src[7], src[8]]);
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some(Self { pressed, x, y })
    }
}

/// Guest->host held-state input UDP datagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuestInputPacket {
    pub session_id: u64,
    pub input_seq: u32,
    pub last_frame_seq: u64,
    pub guest_fps_x10: u16,
    pub pads: [RemoteGamepadState; 2],
    pub pointer: RemotePointerState,
}

impl GuestInputPacket {
    pub fn encode(&self) -> [u8; INPUT_DATAGRAM_LEN] {
        let mut buf = [0u8; INPUT_DATAGRAM_LEN];
        buf[0..4].copy_from_slice(&INPUT_MAGIC);
        buf[4..12].copy_from_slice(&self.session_id.to_le_bytes());
        buf[12..16].copy_from_slice(&self.input_seq.to_le_bytes());
        buf[16..24].copy_from_slice(&self.last_frame_seq.to_le_bytes());
        buf[24..26].copy_from_slice(&self.guest_fps_x10.to_le_bytes());
        let mut p0 = [0u8; 12];
        let mut p1 = [0u8; 12];
        let mut ptr = [0u8; 9];
        self.pads[0].write_to(&mut p0);
        self.pads[1].write_to(&mut p1);
        self.pointer.write_to(&mut ptr);
        buf[26..38].copy_from_slice(&p0);
        buf[38..50].copy_from_slice(&p1);
        buf[50..59].copy_from_slice(&ptr);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != INPUT_DATAGRAM_LEN || bytes[0..4] != INPUT_MAGIC {
            return None;
        }
        let pointer = RemotePointerState::read_from(&bytes[50..59])?;
        Some(Self {
            session_id: u64::from_le_bytes(bytes[4..12].try_into().ok()?),
            input_seq: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
            last_frame_seq: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
            guest_fps_x10: u16::from_le_bytes(bytes[24..26].try_into().ok()?),
            pads: [
                RemoteGamepadState::read_from(&bytes[26..38]),
                RemoteGamepadState::read_from(&bytes[38..50]),
            ],
            pointer,
        })
    }
}

/// Decoded header of one host->guest UDP frame fragment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameFragmentHeader {
    pub session_id: u64,
    pub frame_seq: u64,
    pub required_geom_rev: u64,
    pub echo_input_seq: u32,
    pub frag_idx: u16,
    pub frag_count: u16,
}

/// Splits a compressed frame payload into `<= 1200`-byte UDP datagrams.
pub fn fragment_frame(
    session_id: u64,
    frame_seq: u64,
    required_geom_rev: u64,
    echo_input_seq: u32,
    payload: &[u8],
) -> Option<Vec<Vec<u8>>> {
    let frag_count = payload.len().max(1).div_ceil(MAX_FRAGMENT_PAYLOAD);
    if frag_count > MAX_FRAGMENTS {
        return None;
    }
    let frag_count_u16 = frag_count as u16;
    let mut out = Vec::with_capacity(frag_count);
    for idx in 0..frag_count {
        let start = idx * MAX_FRAGMENT_PAYLOAD;
        let end = (start + MAX_FRAGMENT_PAYLOAD).min(payload.len());
        let chunk = &payload[start..end];
        let mut datagram = Vec::with_capacity(FRAME_HEADER_LEN + chunk.len());
        datagram.extend_from_slice(&FRAME_MAGIC);
        datagram.extend_from_slice(&session_id.to_le_bytes());
        datagram.extend_from_slice(&frame_seq.to_le_bytes());
        datagram.extend_from_slice(&required_geom_rev.to_le_bytes());
        datagram.extend_from_slice(&echo_input_seq.to_le_bytes());
        datagram.extend_from_slice(&(idx as u16).to_le_bytes());
        datagram.extend_from_slice(&frag_count_u16.to_le_bytes());
        datagram.extend_from_slice(chunk);
        out.push(datagram);
    }
    Some(out)
}

pub fn decode_fragment(bytes: &[u8]) -> Option<(FrameFragmentHeader, &[u8])> {
    if bytes.len() < FRAME_HEADER_LEN
        || bytes.len() > MAX_UDP_DATAGRAM
        || bytes[0..4] != FRAME_MAGIC
    {
        return None;
    }
    let header = FrameFragmentHeader {
        session_id: u64::from_le_bytes(bytes[4..12].try_into().ok()?),
        frame_seq: u64::from_le_bytes(bytes[12..20].try_into().ok()?),
        required_geom_rev: u64::from_le_bytes(bytes[20..28].try_into().ok()?),
        echo_input_seq: u32::from_le_bytes(bytes[28..32].try_into().ok()?),
        frag_idx: u16::from_le_bytes(bytes[32..34].try_into().ok()?),
        frag_count: u16::from_le_bytes(bytes[34..36].try_into().ok()?),
    };
    if header.frag_count == 0
        || usize::from(header.frag_count) > MAX_FRAGMENTS
        || header.frag_idx >= header.frag_count
    {
        return None;
    }
    Some((header, &bytes[FRAME_HEADER_LEN..]))
}

/// Completed frame packet produced by `UdpFrameReassembler`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReassembledFrame {
    pub frame_seq: u64,
    pub required_geom_rev: u64,
    pub echo_input_seq: u32,
    pub payload: Vec<u8>,
}

struct PartialFrame {
    frame_seq: u64,
    required_geom_rev: u64,
    echo_input_seq: u32,
    frag_count: usize,
    received: usize,
    chunks: Vec<Option<Vec<u8>>>,
}

impl PartialFrame {
    fn new(header: FrameFragmentHeader) -> Self {
        let count = usize::from(header.frag_count);
        Self {
            frame_seq: header.frame_seq,
            required_geom_rev: header.required_geom_rev,
            echo_input_seq: header.echo_input_seq,
            frag_count: count,
            received: 0,
            chunks: vec![None; count],
        }
    }

    fn insert(&mut self, header: FrameFragmentHeader, payload: &[u8]) -> bool {
        if usize::from(header.frag_count) != self.frag_count {
            return false;
        }
        let idx = usize::from(header.frag_idx);
        if self.chunks[idx].is_none() {
            self.chunks[idx] = Some(payload.to_vec());
            self.received += 1;
        }
        self.received == self.frag_count
    }

    fn assemble(self) -> ReassembledFrame {
        let total: usize = self
            .chunks
            .iter()
            .filter_map(|c| c.as_ref().map(Vec::len))
            .sum();
        let mut payload = Vec::with_capacity(total);
        for chunk in self.chunks.into_iter().flatten() {
            payload.extend_from_slice(&chunk);
        }
        ReassembledFrame {
            frame_seq: self.frame_seq,
            required_geom_rev: self.required_geom_rev,
            echo_input_seq: self.echo_input_seq,
            payload,
        }
    }
}

/// Latest-only UDP frame reassembler. Never requests retransmission or replays
/// frames older than the latest completed `frame_seq`.
pub struct UdpFrameReassembler {
    session_id: u64,
    last_completed_seq: u64,
    slots: Vec<PartialFrame>,
    pub dropped_stale: u64,
    pub dropped_incomplete: u64,
}

impl UdpFrameReassembler {
    pub fn new(session_id: u64) -> Self {
        Self {
            session_id,
            last_completed_seq: 0,
            slots: Vec::with_capacity(2),
            dropped_stale: 0,
            dropped_incomplete: 0,
        }
    }

    pub fn push(&mut self, datagram: &[u8]) -> Option<ReassembledFrame> {
        let (header, payload) = decode_fragment(datagram)?;
        if header.session_id != self.session_id || header.frame_seq == 0 {
            return None;
        }
        if header.frame_seq <= self.last_completed_seq {
            self.dropped_stale += 1;
            return None;
        }
        if header.frag_count == 1 {
            self.complete_seq(header.frame_seq);
            return Some(ReassembledFrame {
                frame_seq: header.frame_seq,
                required_geom_rev: header.required_geom_rev,
                echo_input_seq: header.echo_input_seq,
                payload: payload.to_vec(),
            });
        }

        let pos = if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.frame_seq == header.frame_seq)
        {
            i
        } else {
            if self.slots.len() >= 2 {
                // Evict the oldest incomplete slot.
                let oldest = self
                    .slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.frame_seq)
                    .map(|(i, _)| i)
                    .unwrap();
                if header.frame_seq < self.slots[oldest].frame_seq {
                    self.dropped_stale += 1;
                    return None;
                }
                self.slots.remove(oldest);
                self.dropped_incomplete += 1;
            }
            self.slots.push(PartialFrame::new(header));
            self.slots.len() - 1
        };

        if self.slots[pos].insert(header, payload) {
            let done = self.slots.remove(pos).assemble();
            self.complete_seq(done.frame_seq);
            return Some(done);
        }
        None
    }

    fn complete_seq(&mut self, seq: u64) {
        self.last_completed_seq = seq;
        let before = self.slots.len();
        self.slots.retain(|s| s.frame_seq > seq);
        self.dropped_incomplete += (before - self.slots.len()) as u64;
    }
}

// ---------- Reliable Binary TCP Stream Framing ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientHello {
    pub session_id: u64,
    pub station_name: String,
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub udp_port: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerWelcome {
    pub session_id: u64,
    pub scenario_id: String,
    pub scenario_name: String,
    pub host_name: String,
    pub host_udp_port: u16,
    pub assigned_seats: Vec<u8>,
    pub controls_help: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TcpMessage {
    ClientHello(ClientHello),
    ViewportUpdate { viewport_w: u16, viewport_h: u16 },
    Leave,
    ServerWelcome(ServerWelcome),
    DefineGeometry { rev: u64, id: u32, payload: Vec<u8> },
    SessionState(Box<SessionStateWire>),
    HostExited { reason: String },
}

const TAG_CLIENT_HELLO: u8 = 1;
const TAG_VIEWPORT_UPDATE: u8 = 2;
const TAG_LEAVE: u8 = 3;
const TAG_SERVER_WELCOME: u8 = 10;
const TAG_DEFINE_GEOMETRY: u8 = 11;
const TAG_SESSION_STATE: u8 = 12;
const TAG_HOST_EXITED: u8 = 13;

impl TcpMessage {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let (tag, body): (u8, Vec<u8>) = match self {
            Self::ClientHello(v) => (TAG_CLIENT_HELLO, json_bytes(v)?),
            Self::ViewportUpdate {
                viewport_w,
                viewport_h,
            } => {
                let mut b = Vec::with_capacity(4);
                b.extend_from_slice(&viewport_w.to_le_bytes());
                b.extend_from_slice(&viewport_h.to_le_bytes());
                (TAG_VIEWPORT_UPDATE, b)
            }
            Self::Leave => (TAG_LEAVE, Vec::new()),
            Self::ServerWelcome(v) => (TAG_SERVER_WELCOME, json_bytes(v)?),
            Self::DefineGeometry { rev, id, payload } => {
                let mut b = Vec::with_capacity(12 + payload.len());
                b.extend_from_slice(&rev.to_le_bytes());
                b.extend_from_slice(&id.to_le_bytes());
                b.extend_from_slice(payload);
                (TAG_DEFINE_GEOMETRY, b)
            }
            Self::SessionState(v) => (TAG_SESSION_STATE, json_bytes(v)?),
            Self::HostExited { reason } => (TAG_HOST_EXITED, reason.as_bytes().to_vec()),
        };
        let total = 1usize.saturating_add(body.len());
        if total > MAX_TCP_MESSAGE_BYTES {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut frame = Vec::with_capacity(4 + total);
        frame.extend_from_slice(&(total as u32).to_le_bytes());
        frame.push(tag);
        frame.extend_from_slice(&body);
        Ok(frame)
    }

    pub fn decode(frame: &[u8]) -> io::Result<Self> {
        let Some((&tag, body)) = frame.split_first() else {
            return Err(ErrorKind::InvalidData.into());
        };
        match tag {
            TAG_CLIENT_HELLO => Ok(Self::ClientHello(parse_json(body)?)),
            TAG_VIEWPORT_UPDATE if body.len() == 4 => Ok(Self::ViewportUpdate {
                viewport_w: u16::from_le_bytes([body[0], body[1]]),
                viewport_h: u16::from_le_bytes([body[2], body[3]]),
            }),
            TAG_LEAVE if body.is_empty() => Ok(Self::Leave),
            TAG_SERVER_WELCOME => Ok(Self::ServerWelcome(parse_json(body)?)),
            TAG_DEFINE_GEOMETRY if body.len() >= 12 => Ok(Self::DefineGeometry {
                rev: u64::from_le_bytes(body[0..8].try_into().unwrap()),
                id: u32::from_le_bytes(body[8..12].try_into().unwrap()),
                payload: body[12..].to_vec(),
            }),
            TAG_SESSION_STATE => Ok(Self::SessionState(Box::new(parse_json(body)?))),
            TAG_HOST_EXITED => {
                let reason = std::str::from_utf8(body)
                    .map_err(|_| ErrorKind::InvalidData)?
                    .chars()
                    .take(256)
                    .collect();
                Ok(Self::HostExited { reason })
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

fn json_bytes<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| ErrorKind::InvalidData.into())
}

fn parse_json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> io::Result<T> {
    serde_json::from_slice(bytes).map_err(|_| ErrorKind::InvalidData.into())
}

/// Non-blocking length-prefixed TCP message stream with bounded buffers.
pub struct TcpFramer {
    socket: TcpStream,
    input: Vec<u8>,
    output: Vec<u8>,
}

impl TcpFramer {
    pub fn new(socket: TcpStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            input: Vec::with_capacity(8192),
            output: Vec::with_capacity(8192),
        })
    }

    pub fn peer_ip(&self) -> io::Result<std::net::IpAddr> {
        Ok(self.socket.peer_addr()?.ip())
    }

    pub fn send(&mut self, msg: &TcpMessage) -> io::Result<()> {
        let encoded = msg.encode()?;
        if self.output.len() + encoded.len() > MAX_TCP_OUTBUF_BYTES {
            return Err(ErrorKind::WriteZero.into());
        }
        self.output.extend_from_slice(&encoded);
        self.flush()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        while !self.output.is_empty() {
            match self.socket.write(&self.output) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.output.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub fn drain_messages(&mut self, out: &mut Vec<TcpMessage>) -> io::Result<()> {
        self.flush()?;
        let mut buf = [0u8; 16 * 1024];
        let mut eof = false;
        loop {
            match self.socket.read(&mut buf) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => {
                    if self.input.len() + n > MAX_TCP_MESSAGE_BYTES + 4 {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    self.input.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        loop {
            if self.input.len() < 4 {
                break;
            }
            let len = u32::from_le_bytes(self.input[0..4].try_into().unwrap()) as usize;
            if len == 0 || len > MAX_TCP_MESSAGE_BYTES {
                return Err(ErrorKind::InvalidData.into());
            }
            if self.input.len() < 4 + len {
                break;
            }
            let msg = TcpMessage::decode(&self.input[4..4 + len])?;
            self.input.drain(..4 + len);
            out.push(msg);
        }
        if eof {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udp_fragmentation_and_out_of_order_reassembly_skip_stale_frames() {
        let payload: Vec<u8> = (0..(MAX_FRAGMENT_PAYLOAD * 2 + 123))
            .map(|i| (i % 251) as u8)
            .collect();
        let frags_1 = fragment_frame(99, 1, 7, 11, &payload).unwrap();
        assert_eq!(frags_1.len(), 3);
        assert!(frags_1.iter().all(|f| f.len() <= MAX_UDP_DATAGRAM));

        let frags_2 = fragment_frame(99, 2, 7, 12, b"frame-two").unwrap();
        assert_eq!(frags_2.len(), 1);

        let mut reassembler = UdpFrameReassembler::new(99);
        // Deliver only fragment 0 of frame 1, then complete frame 2 -> frame 1 dropped!
        assert!(reassembler.push(&frags_1[0]).is_none());
        let f2 = reassembler.push(&frags_2[0]).unwrap();
        assert_eq!(f2.frame_seq, 2);
        assert_eq!(f2.echo_input_seq, 12);
        assert_eq!(f2.payload, b"frame-two");
        assert_eq!(reassembler.dropped_incomplete, 1);

        // Late fragments of frame 1 are dropped as stale.
        assert!(reassembler.push(&frags_1[1]).is_none());
        assert_eq!(reassembler.dropped_stale, 1);

        // Frame 3 delivered completely out of order succeeds.
        let frags_3 = fragment_frame(99, 3, 8, 13, &payload).unwrap();
        assert!(reassembler.push(&frags_3[2]).is_none());
        assert!(reassembler.push(&frags_3[0]).is_none());
        let f3 = reassembler.push(&frags_3[1]).unwrap();
        assert_eq!(f3.frame_seq, 3);
        assert_eq!(f3.required_geom_rev, 8);
        assert_eq!(f3.payload, payload);
    }

    #[test]
    fn guest_input_packet_roundtrips_all_axes_and_buttons() {
        let pkt = GuestInputPacket {
            session_id: 0xdead_beef_cafe_1234,
            input_seq: 42,
            last_frame_seq: 1001,
            guest_fps_x10: 598,
            pads: [
                RemoteGamepadState {
                    buttons: RemoteGamepadState::BIT_CONNECTED
                        | RemoteGamepadState::BIT_SOUTH
                        | RemoteGamepadState::BIT_RIGHT_BUMPER,
                    left_stick_x: RemoteGamepadState::pack_axis(-0.75),
                    left_stick_y: RemoteGamepadState::pack_axis(0.5),
                    right_stick_x: RemoteGamepadState::pack_axis(1.0),
                    right_stick_y: RemoteGamepadState::pack_axis(-1.0),
                    left_trigger: RemoteGamepadState::pack_trigger(0.25),
                    right_trigger: RemoteGamepadState::pack_trigger(0.9),
                },
                RemoteGamepadState::default(),
            ],
            pointer: RemotePointerState {
                pressed: true,
                x: 24.5,
                y: 13.25,
            },
        };
        let wire = pkt.encode();
        assert_eq!(wire.len(), INPUT_DATAGRAM_LEN);
        assert_eq!(GuestInputPacket::decode(&wire), Some(pkt));
    }

    #[test]
    fn tcp_message_roundtrips_and_rejects_bad_tag() {
        let msg = TcpMessage::DefineGeometry {
            rev: 12,
            id: 77,
            payload: vec![1, 2, 3, 4],
        };
        let bytes = msg.encode().unwrap();
        assert_eq!(TcpMessage::decode(&bytes[4..]).unwrap(), msg);
        assert!(TcpMessage::decode(&[255]).is_err());
    }
}
