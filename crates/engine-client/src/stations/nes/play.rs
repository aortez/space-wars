//! The realtime thread owns the emulators. No socket read or queue send
//! blocks that thread, even while the other station is paused or missing.
use super::{
    Channel, Control, OFFER_TIMEOUT,
    inputs::{Inputs, MAX_ROLLBACK, RING_SLOTS},
    transport::Transport,
};
use engine_nes::{ControllerButtons, FrameInput, RollbackSlot, STATE_HASH_VERSION, StateHash};
use scenario_nes::NesScenarioState;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

const CHECK: u64 = 120;
const LIMIT: usize = 128 * 1024;
const CHUNK: usize = 384;
const TIMEOUT: Duration = Duration::from_secs(6);
const CLOSED: &str = "The other station left the NES game.";

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Status {
    pub message: String,
    pub player: u8,
    pub delay: u8,
    pub frame: u64,
    pub last_check: Option<(u64, u64)>,
    pub stalls: u32,
    pub resyncs: u32,
    pub rollbacks: u32,
    pub max_rollback: u8,
}

struct RollbackRing {
    slots: [RollbackSlot; RING_SLOTS],
    check_slot: RollbackSlot,
}

impl RollbackRing {
    fn new(state: &NesScenarioState) -> Result<Self, String> {
        let mut slots = std::array::from_fn(|_| state.rollback_slot());
        let check_slot = state.rollback_slot();
        state.save_rollback_into(&mut slots[0])?;
        Ok(Self { slots, check_slot })
    }

    fn save_frame(&mut self, frame: u64, state: &NesScenarioState) -> Result<(), String> {
        state.save_rollback_into(&mut self.slots[(frame as usize) % RING_SLOTS])
    }

    fn slot(&self, frame: u64) -> &RollbackSlot {
        &self.slots[(frame as usize) % RING_SLOTS]
    }

    fn latch_check(&mut self, frame: u64) -> Result<u64, String> {
        let slot = &self.slots[(frame as usize) % RING_SLOTS];
        debug_assert_eq!(slot.frame_id(), frame + 1);
        self.check_slot
            .copy_from(slot)
            .map_err(|err| err.to_string())?;
        Ok(self.check_slot.state_hash().value)
    }
}

pub struct Game {
    channel: Channel,
    transport: Option<Transport>,
    inputs: Option<Inputs>,
    ring: Option<RollbackRing>,
    peer_delay: Option<u8>,
    next_check: u64,
    #[cfg(debug_assertions)]
    test_divergence: bool,
    paused: bool,
    peer_paused: bool,
    progress: Instant,
    waiting: bool,
    barrier: Barrier,
    status: Status,
}

impl std::fmt::Debug for Game {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.status.fmt(f)
    }
}

impl Game {
    pub(super) fn new(channel: Channel) -> Self {
        Self {
            channel,
            transport: None,
            inputs: None,
            ring: None,
            peer_delay: None,
            next_check: CHECK,
            #[cfg(debug_assertions)]
            test_divergence: false,
            paused: false,
            peer_paused: false,
            progress: Instant::now(),
            waiting: false,
            barrier: Barrier::default(),
            status: Status {
                message: "Waiting for the other station to start the same cartridge…".into(),
                ..Status::default()
            },
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn pacing_delay(&self) -> Duration {
        self.inputs
            .as_ref()
            .map_or(Duration::ZERO, Inputs::pacing_delay)
    }

    // Called after each completed live frame, before sleeping for the next
    // deadline. Saves the post-frame rollback slot and publishes any newly
    // confirmed checkpoint hash.
    pub fn completed(&mut self, state: &NesScenarioState) -> Result<(), String> {
        self.progress = Instant::now();
        self.status.frame += 1;
        let frame = self.status.frame;
        if let Some(ring) = self.ring.as_mut() {
            ring.save_frame(frame, state)?;
        }
        self.publish_confirmed_check()?;
        Ok(())
    }

    pub fn step(
        &mut self,
        state: &mut NesScenarioState,
        buttons: ControllerButtons,
        paused: bool,
    ) -> Result<Option<FrameInput>, String> {
        let now = Instant::now();
        if self.transport.is_none() {
            let link = match self.channel.setup.try_recv() {
                Ok(result) => result?,
                Err(async_channel::TryRecvError::Closed) => return Err(CLOSED.into()),
                Err(_) if now.duration_since(self.progress) > OFFER_TIMEOUT => {
                    return Err("NES invitation expired".into());
                }
                Err(_) => return Ok(None),
            };
            self.status.player = if link.host { 1 } else { 2 };
            self.progress = now;
            #[cfg(debug_assertions)]
            {
                self.test_divergence = !link.host
                    && link.socket.peer_addr().is_ok_and(|a| a.ip().is_loopback())
                    && std::env::var_os("SPACEWARS_TEST_NES_DIVERGE").is_some();
            }
            self.transport = Some(Transport::new(link, now));
            self.status.message = "Checking the station connection…".into();
        }
        let link = self.transport.as_mut().unwrap();
        if self.paused != paused {
            self.channel.send(Control::Pause { paused })?;
            self.paused = paused;
        }
        if let Some(delay) = link.poll(now, self.inputs.as_mut())? {
            self.channel.send(Control::Ready { delay })?;
        }
        self.apply_rollback(state)?;
        self.publish_confirmed_check()?;
        self.reconcile_barrier(state)?;

        for _ in 0..16 {
            match self.channel.from_peer.try_recv() {
                Err(async_channel::TryRecvError::Empty) => break,
                Err(async_channel::TryRecvError::Closed) => return Err(CLOSED.into()),
                Ok(Control::Ready { delay })
                    if (1..=2).contains(&delay) && self.peer_delay.is_none() =>
                {
                    self.peer_delay = Some(delay)
                }
                Ok(Control::Pause { paused }) => self.peer_paused = paused,
                Ok(event) => {
                    let confirmed = self.inputs.as_ref().map_or(0, |i| i.confirmed);
                    let repaired_frame = self.barrier.receive(
                        event,
                        state,
                        self.ring.as_mut(),
                        confirmed,
                        &mut self.status,
                    )?;
                    if let Some(frame) = repaired_frame {
                        self.reset_to_repaired_frame(frame, state)?;
                    }
                    // A hash and the first save chunk can arrive together.
                    self.reconcile_barrier(state)?;
                }
            }
        }
        if paused || self.peer_paused {
            self.progress = now;
            self.status.message = if paused {
                String::new()
            } else {
                "Paused at the other station".into()
            };
            return Ok(None);
        }
        if now.duration_since(self.progress) > TIMEOUT {
            return Err("NES connection timed out".into());
        }
        if self.inputs.is_none() {
            let (Some(ours), Some(theirs)) =
                (self.transport.as_ref().unwrap().proposed, self.peer_delay)
            else {
                return Ok(None);
            };
            self.status.delay = ours.max(theirs);
            self.inputs = Some(Inputs::new(self.status.player == 1, self.status.delay));
            self.ring = Some(RollbackRing::new(state)?);
            self.progress = now;
            self.status.message.clear();
        }
        let (seq, history, advantage) = self.inputs.as_mut().unwrap().sample(buttons);
        self.transport
            .as_mut()
            .unwrap()
            .sample(seq, history, advantage, now)?;

        let barrier_allows = !self.barrier.repairing
            && self
                .barrier
                .local
                .is_none_or(|(frame, _)| self.inputs.as_ref().unwrap().frame < frame + CHECK - 1);
        if barrier_allows && let Some(input) = self.inputs.as_mut().unwrap().take() {
            self.waiting = false;
            self.status.message.clear();
            return Ok(Some(self.apply_test_divergence(input)));
        }
        if self.barrier.repairing {
            self.status.message = "Restoring the host’s NES state…".into();
        } else if now.duration_since(self.progress) >= Duration::from_millis(80) {
            if !self.waiting {
                self.status.stalls += 1;
                self.waiting = true;
            }
            self.status.message = "Waiting for the other station…".into();
        }
        Ok(None)
    }

    fn apply_rollback(&mut self, state: &mut NesScenarioState) -> Result<(), String> {
        if self.barrier.repairing {
            return Ok(());
        }
        let Some(first_dirty) = self.inputs.as_mut().and_then(Inputs::take_rollback) else {
            return Ok(());
        };
        let target = self.inputs.as_ref().unwrap().frame;
        if first_dirty >= target {
            return Ok(());
        }
        let depth = (target - first_dirty).min(u8::MAX as u64) as u8;
        self.status.rollbacks += 1;
        self.status.max_rollback = self.status.max_rollback.max(depth);
        {
            let ring = self.ring.as_ref().unwrap();
            state.restore_rollback(ring.slot(first_dirty))?;
        }
        for f in first_dirty..target {
            let input = self.inputs.as_mut().unwrap().replay_input(f);
            let input = self.apply_test_divergence(input);
            state.advance_frame_headless(input)?;
            self.ring.as_mut().unwrap().save_frame(f + 1, state)?;
            self.publish_confirmed_check()?;
        }
        Ok(())
    }

    fn publish_confirmed_check(&mut self) -> Result<(), String> {
        let Some(inputs) = self.inputs.as_ref() else {
            return Ok(());
        };
        if self.barrier.local.is_some() || inputs.confirmed < self.next_check {
            return Ok(());
        }
        let frame = self.next_check;
        let value = self.ring.as_mut().unwrap().latch_check(frame)?;
        self.barrier.local = Some((frame, value));
        if let Some(inputs) = self.inputs.as_mut() {
            inputs.set_pinned_floor(Some(frame));
        }
        self.channel.send(Control::Hash { frame, value })?;
        self.next_check += CHECK;
        Ok(())
    }

    fn reconcile_barrier(&mut self, state: &mut NesScenarioState) -> Result<(), String> {
        let host_reset = self
            .barrier
            .ready(&self.channel, self.ring.as_ref(), &mut self.status)?;
        if let Some(inputs) = self.inputs.as_mut() {
            inputs.set_pinned_floor(self.barrier.local.map(|(f, _)| f));
        }
        if let Some(frame) = host_reset {
            self.reset_to_repaired_frame(frame, state)?;
        }
        Ok(())
    }

    fn reset_to_repaired_frame(
        &mut self,
        frame: u64,
        state: &mut NesScenarioState,
    ) -> Result<(), String> {
        if self.status.player == 1 {
            // Host returns to its confirmed check_slot so both peers resume
            // from the exact same repaired frame.
            let ring = self.ring.as_ref().unwrap();
            state.restore_rollback(&ring.check_slot)?;
        }
        if let Some(ring) = self.ring.as_mut() {
            ring.save_frame(frame, state)?;
        }
        if let Some(inputs) = self.inputs.as_mut() {
            inputs.reset_to(frame);
        }
        self.status.frame = frame;
        self.next_check = frame + CHECK;
        Ok(())
    }

    fn apply_test_divergence(&self, input: FrameInput) -> FrameInput {
        // Process-level fault fixture, restricted to a debug loopback guest.
        #[cfg(debug_assertions)]
        if self.test_divergence && input.sequence_id == CHECK {
            let mut changed = input;
            changed.controllers[0] = ControllerButtons::from_bits(input.controllers[0].bits() ^ 1);
            return changed;
        }
        input
    }
}

impl Channel {
    fn send(&self, event: Control) -> Result<(), String> {
        self.to_peer.try_send(event).map_err(|_| CLOSED.to_owned())
    }
}

// At most one confirmed checkpoint may be outstanding. A guest may load only at
// a mismatched barrier, and only once, from the host of this station link.
#[derive(Default)]
struct Barrier {
    local: Option<(u64, u64)>,
    remote: Option<(u64, u64)>,
    repairing: bool,
    bytes: Vec<u8>,
}

impl Barrier {
    fn receive(
        &mut self,
        event: Control,
        state: &mut NesScenarioState,
        ring: Option<&mut RollbackRing>,
        confirmed: u64,
        status: &mut Status,
    ) -> Result<Option<u64>, String> {
        let invalid = || "Invalid NES synchronization record".to_string();
        match event {
            Control::Hash { frame, value }
                if self.remote.is_none()
                    && frame != 0
                    && frame.is_multiple_of(CHECK)
                    && status.last_check.is_none_or(|(n, _)| frame > n)
                    && (self.local.is_some_and(|(f, _)| f == frame)
                        || (frame >= confirmed
                            && frame <= confirmed + MAX_ROLLBACK as u64 + 8)) =>
            {
                self.remote = Some((frame, value));
                Ok(None)
            }
            Control::Save {
                frame,
                offset,
                bytes,
                last,
            } if status.player == 2
                && self.repairing
                && self.local.is_some_and(|(f, _)| f == frame)
                && offset == self.bytes.len()
                && !bytes.is_empty()
                && bytes.len() <= CHUNK * 2
                && bytes.len() % 2 == 0
                && bytes.is_ascii()
                && offset + bytes.len() / 2 <= LIMIT =>
            {
                for index in (0..bytes.len()).step_by(2) {
                    self.bytes.push(
                        u8::from_str_radix(&bytes[index..index + 2], 16).map_err(|_| invalid())?,
                    );
                }
                if last {
                    let (_, value) = self.remote.ok_or_else(invalid)?;
                    let ring = ring.ok_or_else(invalid)?;
                    // Rewind the guest machine back to the confirmed barrier frame
                    // before validating and loading the host's savestate.
                    state.restore_rollback(&ring.check_slot)?;
                    state.resync(
                        &self.bytes,
                        StateHash {
                            version: STATE_HASH_VERSION,
                            value,
                        },
                    )?;
                    self.local = Some((frame, value));
                    return Ok(Some(frame));
                }
                Ok(None)
            }
            Control::Restored { frame }
                if status.player == 1
                    && self.repairing
                    && self.local.is_some_and(|(f, _)| f == frame) =>
            {
                let (_, local) = self.local.ok_or_else(invalid)?;
                self.remote = Some((frame, local));
                Ok(None)
            }
            _ => Err(invalid()),
        }
    }

    // Returns `Some(frame)` on the host when a repair has completed and the
    // host should rewind its live machine back to `check_slot`.
    fn ready(
        &mut self,
        channel: &Channel,
        ring: Option<&RollbackRing>,
        status: &mut Status,
    ) -> Result<Option<u64>, String> {
        let Some((local_frame, local)) = self.local else {
            return Ok(None);
        };
        let Some((frame, remote)) = self.remote else {
            return Ok(None);
        };
        if frame != local_frame {
            return Err("Wrong NES synchronization frame".into());
        }
        if local == remote {
            let host_reset = if self.repairing {
                if status.player == 2 {
                    channel.send(Control::Restored { frame })?;
                    None
                } else {
                    Some(frame)
                }
            } else {
                None
            };
            status.last_check = Some((frame, local));
            *self = Self::default();
            return Ok(host_reset);
        }
        if !self.repairing {
            self.repairing = true;
            status.resyncs += 1;
            tracing::error!(
                frame,
                local,
                remote,
                "NES state divergence, synchronizing from the host"
            );
            if status.player == 1 {
                let save = ring
                    .ok_or("Missing NES checkpoint backup for resync")?
                    .check_slot
                    .save_state();
                if save.len() > LIMIT {
                    return Err("NES state exceeds the resync budget".into());
                }
                for (i, chunk) in save.chunks(CHUNK).enumerate() {
                    let mut bytes = String::with_capacity(chunk.len() * 2);
                    for b in chunk {
                        write!(bytes, "{b:02x}").unwrap();
                    }
                    channel.send(Control::Save {
                        frame,
                        offset: i * CHUNK,
                        bytes,
                        last: i * CHUNK + chunk.len() == save.len(),
                    })?;
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stations::nes::Setup;
    use engine_nes::{AudioOutput, test_rom::NromBuilder};
    use std::net::UdpSocket;

    fn test_rom() -> Vec<u8> {
        let mut rom = NromBuilder::new_16k();
        rom.write(
            0x8000,
            &[
                0xa9, 0x80, 0x8d, 0x00, 0x20, // enable NMI
                0x4c, 0x05, 0x80, // spin
            ],
        );
        rom.write(
            0x8100,
            &[
                0xa9, 0x01, 0x8d, 0x16, 0x40, // strobe high
                0xa9, 0x00, 0x8d, 0x16, 0x40, // strobe low
                0xad, 0x16, 0x40, 0x18, 0x65, 0x10, 0x85, 0x10, // accumulate P1
                0xad, 0x17, 0x40, 0x18, 0x65, 0x11, 0x85, 0x11, // accumulate P2
                0x40, // RTI
            ],
        );
        rom.set_vectors(0x8100, 0x8000, 0x8000);
        rom.build()
    }

    fn linked_games(delay: u8, diverge_guest: bool) -> ([Game; 2], [NesScenarioState; 2]) {
        let rom = test_rom();
        let states = [
            NesScenarioState::try_from_ines(&rom, AudioOutput::Disabled).unwrap(),
            NesScenarioState::try_from_ines(&rom, AudioOutput::Disabled).unwrap(),
        ];
        let (a_to_b_tx, a_to_b_rx) = async_channel::bounded(384);
        let (b_to_a_tx, b_to_a_rx) = async_channel::bounded(384);
        let (_s1_tx, s1_rx) = async_channel::bounded(1);
        let (_s2_tx, s2_rx) = async_channel::bounded(1);

        let sock_a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let sock_b = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock_a.set_nonblocking(true).unwrap();
        sock_b.set_nonblocking(true).unwrap();
        sock_a.connect(sock_b.local_addr().unwrap()).unwrap();
        sock_b.connect(sock_a.local_addr().unwrap()).unwrap();

        let now = Instant::now();
        let mut host = Game::new(Channel {
            setup: s1_rx,
            from_peer: b_to_a_rx,
            to_peer: a_to_b_tx,
        });
        let mut guest = Game::new(Channel {
            setup: s2_rx,
            from_peer: a_to_b_rx,
            to_peer: b_to_a_tx,
        });

        let mut ta = Transport::new(
            Setup {
                socket: sock_a,
                host: true,
                local: 1,
                remote: 2,
            },
            now,
        );
        ta.proposed = Some(delay);
        let mut tb = Transport::new(
            Setup {
                socket: sock_b,
                host: false,
                local: 2,
                remote: 1,
            },
            now,
        );
        tb.proposed = Some(delay);

        host.status.player = 1;
        host.status.delay = delay;
        host.peer_delay = Some(delay);
        host.transport = Some(ta);
        host.inputs = Some(Inputs::new(true, delay));
        host.ring = Some(RollbackRing::new(&states[0]).unwrap());

        guest.status.player = 2;
        guest.status.delay = delay;
        guest.peer_delay = Some(delay);
        guest.transport = Some(tb);
        guest.inputs = Some(Inputs::new(false, delay));
        guest.ring = Some(RollbackRing::new(&states[1]).unwrap());
        #[cfg(debug_assertions)]
        {
            guest.test_divergence = diverge_guest;
        }
        #[cfg(not(debug_assertions))]
        let _ = diverge_guest;

        ([host, guest], states)
    }

    #[test]
    fn rollback_across_checkpoint_boundary_agrees_without_resync() {
        let ([mut host, mut guest], [mut s_host, mut s_guest]) = linked_games(1, false);
        let mut deferred_to_guest = Vec::new();
        let mut deferred_to_host = Vec::new();

        for tick in 0..420u64 {
            // Delay UDP packets by 3 frames on a repeating cadence so both peers
            // predict across the frame-120 and frame-240 boundaries and roll back.
            for (peer, state, deferred_out, salt) in [
                (&mut host, &mut s_host, &mut deferred_to_guest, 3u8),
                (&mut guest, &mut s_guest, &mut deferred_to_host, 5u8),
            ] {
                if peer.status.frame < 250 {
                    let bits = ((peer.status.frame / 2) as u8).wrapping_mul(salt);
                    let buttons = ControllerButtons::from_bits(bits);
                    let (seq, history, adv) = peer.inputs.as_mut().unwrap().sample(buttons);
                    // Burst-delay three consecutive packets every 11 ticks so
                    // redundant history cannot arrive until 3 frames later,
                    // exercising multi-frame rollbacks across checkpoints.
                    let lag = if tick % 11 < 3 { 4 } else { 1 };
                    deferred_out.push((tick + lag, seq, adv, history));
                }
                let _ = state;
            }
            deferred_to_host.retain(|&(due, seq, adv, history)| {
                if due > tick {
                    return true;
                }
                host.inputs
                    .as_mut()
                    .unwrap()
                    .receive(seq, adv, history)
                    .unwrap();
                false
            });
            deferred_to_guest.retain(|&(due, seq, adv, history)| {
                if due > tick {
                    return true;
                }
                guest
                    .inputs
                    .as_mut()
                    .unwrap()
                    .receive(seq, adv, history)
                    .unwrap();
                false
            });

            for (peer, state) in [(&mut host, &mut s_host), (&mut guest, &mut s_guest)] {
                peer.apply_rollback(state).unwrap();
                peer.publish_confirmed_check().unwrap();
                peer.reconcile_barrier(state).unwrap();
                while let Ok(event) = peer.channel.from_peer.try_recv() {
                    let confirmed = peer.inputs.as_ref().unwrap().confirmed;
                    let repaired = peer
                        .barrier
                        .receive(
                            event,
                            state,
                            peer.ring.as_mut(),
                            confirmed,
                            &mut peer.status,
                        )
                        .unwrap();
                    if let Some(frame) = repaired {
                        peer.reset_to_repaired_frame(frame, state).unwrap();
                    }
                    peer.reconcile_barrier(state).unwrap();
                }
                if peer.status.frame < 250
                    && !peer.barrier.repairing
                    && let Some(input) = peer.inputs.as_mut().unwrap().take()
                {
                    state.advance_frame(input).unwrap();
                    peer.completed(state).unwrap();
                }
            }
        }

        assert_eq!(host.status.last_check.map(|(f, _)| f), Some(240));
        assert_eq!(host.status.last_check, guest.status.last_check);
        assert_eq!(host.status.resyncs, 0);
        assert_eq!(guest.status.resyncs, 0);
        assert!(host.status.rollbacks > 0 && guest.status.rollbacks > 0);
        assert!(host.status.max_rollback >= 2 && guest.status.max_rollback >= 2);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn divergence_detected_after_predicting_past_checkpoint_repairs_both_peers() {
        let ([mut host, mut guest], [mut s_host, mut s_guest]) = linked_games(1, true);
        let mut deferred_tcp_to_host = Vec::new();
        let mut deferred_tcp_to_guest = Vec::new();

        for tick in 0..420u64 {
            // Exchange UDP inputs immediately so both advance past 120 while TCP
            // Hash delivery is delayed 3 frames (forcing repair from frame 123 -> 120).
            let mut pkt_h = None;
            let mut pkt_g = None;
            if host.status.frame < 250 {
                let bits = ((host.status.frame / 4) as u8).wrapping_mul(3);
                pkt_h = Some(
                    host.inputs
                        .as_mut()
                        .unwrap()
                        .sample(ControllerButtons::from_bits(bits)),
                );
            }
            if guest.status.frame < 250 {
                let bits = ((guest.status.frame / 4) as u8).wrapping_mul(7);
                pkt_g = Some(
                    guest
                        .inputs
                        .as_mut()
                        .unwrap()
                        .sample(ControllerButtons::from_bits(bits)),
                );
            }
            if let Some((seq, hist, adv)) = pkt_h {
                guest
                    .inputs
                    .as_mut()
                    .unwrap()
                    .receive(seq, adv, hist)
                    .unwrap();
            }
            if let Some((seq, hist, adv)) = pkt_g {
                host.inputs
                    .as_mut()
                    .unwrap()
                    .receive(seq, adv, hist)
                    .unwrap();
            }

            // Delay TCP control messages by 3 ticks so both peers run past 120
            // before discovering the mismatch.
            while let Ok(ev) = host.channel.from_peer.try_recv() {
                deferred_tcp_to_host.push((tick + 3, ev));
            }
            while let Ok(ev) = guest.channel.from_peer.try_recv() {
                deferred_tcp_to_guest.push((tick + 3, ev));
            }

            for (peer, state, queue) in [
                (&mut host, &mut s_host, &mut deferred_tcp_to_host),
                (&mut guest, &mut s_guest, &mut deferred_tcp_to_guest),
            ] {
                peer.apply_rollback(state).unwrap();
                peer.publish_confirmed_check().unwrap();
                peer.reconcile_barrier(state).unwrap();
                let mut ready = Vec::new();
                queue.retain_mut(|item| {
                    if item.0 <= tick {
                        ready.push(std::mem::replace(
                            &mut item.1,
                            Control::Pause { paused: false },
                        ));
                        false
                    } else {
                        true
                    }
                });
                for event in ready {
                    let confirmed = peer.inputs.as_ref().unwrap().confirmed;
                    let repaired = peer
                        .barrier
                        .receive(
                            event,
                            state,
                            peer.ring.as_mut(),
                            confirmed,
                            &mut peer.status,
                        )
                        .unwrap();
                    if let Some(frame) = repaired {
                        peer.reset_to_repaired_frame(frame, state).unwrap();
                    }
                    peer.reconcile_barrier(state).unwrap();
                }
                if peer.status.frame < 250
                    && !peer.barrier.repairing
                    && let Some(input) = peer.inputs.as_mut().unwrap().take()
                {
                    let input = peer.apply_test_divergence(input);
                    state.advance_frame(input).unwrap();
                    peer.completed(state).unwrap();
                }
            }
        }

        assert_eq!(host.status.last_check.map(|(f, _)| f), Some(240));
        assert_eq!(host.status.last_check, guest.status.last_check);
        assert_eq!(host.status.resyncs, 1);
        assert_eq!(guest.status.resyncs, 1);
    }
}
