//! The realtime thread owns the emulators. No socket read or queue send
//! blocks that thread, even while the other station is paused or missing.
use super::{Channel, Control, OFFER_TIMEOUT, inputs::Inputs, transport::Transport};
use engine_nes::{ControllerButtons, FrameInput, STATE_HASH_VERSION, StateHash};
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
}

pub struct Game {
    channel: Channel,
    transport: Option<Transport>,
    inputs: Option<Inputs>,
    peer_delay: Option<u8>,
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
            peer_delay: None,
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

    // Called after each completed frame, before sleeping for the next
    // deadline. Both peers can exchange the hash during that sleep.
    pub fn completed(&mut self, state: &NesScenarioState) -> Result<(), String> {
        self.progress = Instant::now();
        self.status.frame += 1;
        let frame = self.status.frame;
        if frame.is_multiple_of(CHECK) {
            let value = state.machine().state_hash().value;
            self.barrier.local = Some(value);
            self.channel.send(Control::Hash { frame, value })?;
        }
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
        // The remote hash can arrive a few frames before our checkpoint.
        // Finish that comparison before consuming an already queued save.
        self.barrier.ready(&self.channel, state, &mut self.status)?;
        for _ in 0..16 {
            match self.channel.from_peer.try_recv() {
                Err(async_channel::TryRecvError::Empty) => break,
                Err(async_channel::TryRecvError::Closed) => return Err(CLOSED.into()),
                Ok(Control::Ready { delay })
                    if (2..=3).contains(&delay) && self.peer_delay.is_none() =>
                {
                    self.peer_delay = Some(delay)
                }
                Ok(Control::Pause { paused }) => self.peer_paused = paused,
                Ok(event) => {
                    self.barrier.receive(event, state, &mut self.status)?;
                    // A hash and the first save chunk can arrive together.
                    self.barrier.ready(&self.channel, state, &mut self.status)?;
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
            let (Some(ours), Some(theirs)) = (link.proposed, self.peer_delay) else {
                return Ok(None);
            };
            self.status.delay = ours.max(theirs);
            self.inputs = Some(Inputs::new(self.status.player == 1, self.status.delay));
            self.progress = now;
            self.status.message.clear();
        }
        let inputs = self.inputs.as_mut().unwrap();
        let (seq, history) = inputs.sample(buttons);
        link.sample(seq, history, now)?;
        if self.barrier.ready(&self.channel, state, &mut self.status)?
            && let Some(input) = inputs.take()
        {
            self.waiting = false;
            self.status.message.clear();
            // Process-level fault fixture, restricted to a debug loopback guest.
            #[cfg(debug_assertions)]
            let input = if self.test_divergence && input.sequence_id == CHECK {
                let mut changed = input;
                changed.controllers[0] =
                    ControllerButtons::from_bits(input.controllers[0].bits() ^ 1);
                changed
            } else {
                input
            };
            return Ok(Some(input));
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
}

impl Channel {
    fn send(&self, event: Control) -> Result<(), String> {
        self.to_peer.try_send(event).map_err(|_| CLOSED.to_owned())
    }
}

// At most one checkpoint may be outstanding. A guest may load only at a
// mismatched barrier, and only once, from the host of this station link.
#[derive(Default)]
struct Barrier {
    local: Option<u64>,
    remote: Option<(u64, u64)>,
    repairing: bool,
    bytes: Vec<u8>,
}

impl Barrier {
    fn receive(
        &mut self,
        event: Control,
        state: &mut NesScenarioState,
        status: &mut Status,
    ) -> Result<(), String> {
        let invalid = || "Invalid NES synchronization record".to_string();
        match event {
            Control::Hash { frame, value }
                if self.remote.is_none()
                    && frame != 0
                    && frame.is_multiple_of(CHECK)
                    && frame >= status.frame
                    && frame <= status.frame + 4
                    && status.last_check.is_none_or(|(n, _)| n != frame) =>
            {
                self.remote = Some((frame, value));
            }
            Control::Save {
                frame,
                offset,
                bytes,
                last,
            } if status.player == 2
                && self.repairing
                && frame == status.frame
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
                    state.resync(
                        &self.bytes,
                        StateHash {
                            version: STATE_HASH_VERSION,
                            value,
                        },
                    )?;
                    self.local = Some(value);
                }
            }
            Control::Restored { frame }
                if status.player == 1 && self.repairing && frame == status.frame =>
            {
                self.remote = Some((frame, self.local.ok_or_else(invalid)?));
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }

    fn ready(
        &mut self,
        channel: &Channel,
        state: &NesScenarioState,
        status: &mut Status,
    ) -> Result<bool, String> {
        let Some(local) = self.local else {
            return Ok(true);
        };
        let Some((frame, remote)) = self.remote else {
            return Ok(false);
        };
        if frame != status.frame {
            return Err("Wrong NES synchronization frame".into());
        }
        if local == remote {
            if self.repairing && status.player == 2 {
                channel.send(Control::Restored { frame })?;
            }
            status.last_check = Some((frame, local));
            *self = Self::default();
            return Ok(true);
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
                let save = state.machine().save_state();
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
        Ok(false)
    }
}
