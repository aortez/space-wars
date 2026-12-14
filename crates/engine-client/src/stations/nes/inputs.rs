//! All frame numbers are relative to the shared reset. The first `delay`
//! frames have neutral input on both ports. Unconfirmed remote frames predict
//! the last confirmed remote buttons up to `MAX_ROLLBACK` frames ahead.
use engine_nes::{ControllerButtons, FrameInput};
use std::{collections::BTreeMap, time::Duration};

pub(super) const HISTORY: usize = 8;
pub(super) const MAX_ROLLBACK: usize = 4;
pub(super) const RING_SLOTS: usize = MAX_ROLLBACK + 2;
pub(super) type History = [u8; HISTORY];

pub(super) struct Inputs {
    pub frame: u64,
    pub confirmed: u64,
    pub delay: u8,
    host: bool,
    local: BTreeMap<u64, u8>,
    local_newest: u64,
    sampled: bool,
    remote_confirmed: BTreeMap<u64, u8>,
    remote_used: BTreeMap<u64, u8>,
    last_remote_confirmed: u8,
    remote_max_newest: u64,
    remote_advantage: i8,
    has_remote_packet: bool,
    skew_samples: [i32; 8],
    skew_cursor: usize,
    skew_count: usize,
    pinned_floor: Option<u64>,
    rollback_to: Option<u64>,
}

impl Inputs {
    pub fn new(host: bool, delay: u8) -> Self {
        assert!((1..=2).contains(&delay));
        let mut local = BTreeMap::new();
        let mut remote_confirmed = BTreeMap::new();
        for f in 0..u64::from(delay) {
            local.insert(f, 0);
            remote_confirmed.insert(f, 0);
        }
        Self {
            frame: 0,
            confirmed: 0,
            delay,
            host,
            local,
            local_newest: 0,
            sampled: false,
            remote_confirmed,
            remote_used: BTreeMap::new(),
            last_remote_confirmed: 0,
            remote_max_newest: 0,
            remote_advantage: 0,
            has_remote_packet: false,
            skew_samples: [0; 8],
            skew_cursor: 0,
            skew_count: 0,
            pinned_floor: None,
            rollback_to: None,
        }
    }

    pub fn set_pinned_floor(&mut self, floor: Option<u64>) {
        self.pinned_floor = floor;
        if floor.is_none() {
            self.prune();
        }
    }

    pub fn local_advantage(&self) -> i8 {
        if !self.has_remote_packet {
            return 0;
        }
        let remote_sim = self.remote_max_newest.saturating_sub(u64::from(self.delay));
        (self.frame as i64 - remote_sim as i64).clamp(-16, 16) as i8
    }

    /// Gentle pacing delay when this station is consistently ahead of the peer,
    /// using latency-cancelled frame advantage `(local_adv - remote_adv) / 2`.
    pub fn pacing_delay(&self) -> Duration {
        if self.skew_count < 4 {
            return Duration::ZERO;
        }
        let sum: i32 = self.skew_samples[..self.skew_count].iter().sum();
        let avg_diff = sum / (self.skew_count as i32);
        if avg_diff >= 4 {
            Duration::from_millis(2)
        } else if avg_diff >= 2 {
            Duration::from_millis(1)
        } else {
            Duration::ZERO
        }
    }

    // The newest sample plus a sliding window covering delay + rollback + loss.
    pub fn sample(&mut self, buttons: ControllerButtons) -> (u64, History, i8) {
        if !self.sampled {
            let target = self.frame + u64::from(self.delay);
            // Never overwrite an input already committed and transmitted before
            // a divergence repair rolled the clock back.
            self.local.entry(target).or_insert(buttons.bits());
            self.local_newest = self.local_newest.max(target);
            self.sampled = true;
        }
        let mut history = [0; HISTORY];
        for (age, slot) in history.iter_mut().enumerate() {
            if let Some(frame) = self.local_newest.checked_sub(age as u64) {
                *slot = self.local.get(&frame).copied().unwrap_or(0);
            }
        }
        (self.local_newest, history, self.local_advantage())
    }

    pub fn receive(
        &mut self,
        newest: u64,
        remote_advantage: i8,
        history: History,
    ) -> Result<(), String> {
        let delay = u64::from(self.delay);
        let max_allowed = self.frame + 2 * (delay + MAX_ROLLBACK as u64) + 2;
        if newest < delay || newest > max_allowed {
            return Err("Invalid NES frame number".into());
        }
        for (age, buttons) in history.into_iter().enumerate() {
            let Some(frame) = newest.checked_sub(age as u64) else {
                break;
            };
            if frame < self.confirmed.max(delay) {
                break;
            }
            if self
                .remote_confirmed
                .insert(frame, buttons)
                .is_some_and(|old| old != buttons)
            {
                return Err("Station changed a recorded input".into());
            }
        }
        if !self.has_remote_packet || newest >= self.remote_max_newest {
            self.has_remote_packet = true;
            self.remote_max_newest = newest;
            self.remote_advantage = remote_advantage;
            let diff = i32::from(self.local_advantage()) - i32::from(remote_advantage);
            self.skew_samples[self.skew_cursor] = diff;
            self.skew_cursor = (self.skew_cursor + 1) % self.skew_samples.len();
            self.skew_count = (self.skew_count + 1).min(self.skew_samples.len());
        }
        self.scan_predictions();
        Ok(())
    }

    pub fn take_rollback(&mut self) -> Option<u64> {
        self.rollback_to.take()
    }

    /// Builds the corrected input for one replayed frame `frame < self.frame`.
    pub fn replay_input(&mut self, frame: u64) -> FrameInput {
        debug_assert!(frame < self.frame);
        let local = self.local[&frame];
        let remote = if let Some(&real) = self.remote_confirmed.get(&frame) {
            if frame == self.confirmed {
                self.last_remote_confirmed = real;
                self.remote_used.remove(&frame);
                self.confirmed = frame + 1;
            } else {
                self.remote_used.insert(frame, real);
            }
            real
        } else {
            let predicted = self.predict_remote(frame);
            self.remote_used.insert(frame, predicted);
            predicted
        };
        self.prune();
        self.pack(frame + 1, local, remote)
    }

    /// Advances by one frame, predicting missing remote buttons up to
    /// `MAX_ROLLBACK` frames beyond `confirmed`.
    pub fn take(&mut self) -> Option<FrameInput> {
        if !self.sampled || self.rollback_to.is_some() {
            return None;
        }
        if self.frame >= self.confirmed + MAX_ROLLBACK as u64 {
            return None;
        }
        let frame = self.frame;
        let local = self.local[&frame];
        let remote = if let Some(&real) = self.remote_confirmed.get(&frame) {
            if frame == self.confirmed {
                self.last_remote_confirmed = real;
                self.confirmed = frame + 1;
            } else {
                self.remote_used.insert(frame, real);
            }
            real
        } else {
            let predicted = self.predict_remote(frame);
            self.remote_used.insert(frame, predicted);
            predicted
        };
        self.frame += 1;
        self.sampled = false;
        self.prune();
        Some(self.pack(self.frame, local, remote))
    }

    /// Resets the frame cursor back to a confirmed barrier after a savestate
    /// repair, keeping already-recorded local/remote frames intact.
    pub fn reset_to(&mut self, frame: u64) {
        self.frame = frame;
        self.confirmed = frame;
        self.sampled = false;
        self.rollback_to = None;
        self.remote_used.clear();
        self.last_remote_confirmed = frame
            .checked_sub(1)
            .and_then(|prev| self.remote_confirmed.get(&prev).copied())
            .unwrap_or(0);
        self.has_remote_packet = false;
        self.skew_cursor = 0;
        self.skew_count = 0;
    }

    fn scan_predictions(&mut self) {
        if self.rollback_to.is_some() {
            return;
        }
        while self.confirmed < self.frame {
            let frame = self.confirmed;
            let Some(&real) = self.remote_confirmed.get(&frame) else {
                break;
            };
            if self.remote_used.get(&frame).copied() == Some(real) {
                self.last_remote_confirmed = real;
                self.remote_used.remove(&frame);
                self.confirmed = frame + 1;
            } else {
                self.rollback_to = Some(frame);
                break;
            }
        }
        self.prune();
    }

    fn predict_remote(&self, frame: u64) -> u8 {
        self.remote_confirmed
            .range(..frame)
            .next_back()
            .map(|(_, &buttons)| buttons)
            .unwrap_or(self.last_remote_confirmed)
    }

    fn pack(&self, sequence_id: u64, local: u8, remote: u8) -> FrameInput {
        let mut buttons = [local, remote];
        if !self.host {
            buttons.swap(0, 1);
        }
        FrameInput::new(sequence_id, buttons.map(ControllerButtons::from_bits))
    }

    fn prune(&mut self) {
        let mut keep_local = self
            .confirmed
            .min(self.local_newest.saturating_sub(HISTORY as u64))
            .saturating_sub(2);
        let mut keep_remote = self.confirmed.saturating_sub(HISTORY as u64 + 2);
        if let Some(floor) = self.pinned_floor {
            keep_local = keep_local.min(floor);
            keep_remote = keep_remote.min(floor);
        }
        self.local.retain(|&f, _| f >= keep_local);
        self.remote_confirmed.retain(|&f, _| f >= keep_remote);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_nes::{CartridgeImage, MachineConfig, NesMachine, test_rom::NromBuilder};

    #[test]
    fn rollback_prediction_and_headless_replay_converge_under_loss_reordering_and_outage() {
        let mut rom = NromBuilder::new_16k();
        // Read controller 1 & 2 into RAM every frame so any button difference
        // changes machine state hash immediately.
        rom.write(
            0x8000,
            &[
                0xa9, 0x80, 0x8d, 0x00, 0x20, // enable NMI
                0x4c, 0x05, 0x80, // JMP spin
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
        let image = CartridgeImage::parse(&rom.build()).unwrap();
        let mut machines = [
            NesMachine::power_on(image.clone(), MachineConfig::default()),
            NesMachine::power_on(image, MachineConfig::default()),
        ];
        let mut rings = [
            std::array::from_fn::<_, RING_SLOTS, _>(|_| machines[0].rollback_slot()),
            std::array::from_fn::<_, RING_SLOTS, _>(|_| machines[1].rollback_slot()),
        ];
        for i in 0..2 {
            machines[i].save_rollback_into(&mut rings[i][0]).unwrap();
        }
        let mut ports = [Inputs::new(true, 1), Inputs::new(false, 1)];
        let mut confirmed_hashes = [BTreeMap::new(), BTreeMap::new()];
        let mut pending = Vec::new();
        let mut rollbacks = [0u32; 2];

        for tick in 0..320 {
            for (i, port) in ports.iter_mut().enumerate() {
                // Deliberately toggle buttons rapidly so mispredictions happen!
                let bits = ((port.frame / 3) as u8).wrapping_mul(5 + i as u8);
                let (seq, buttons, adv) = port.sample(ControllerButtons::from_bits(bits));
                if tick % 7 != 3 && !(40..75).contains(&tick) {
                    let lag = if tick % 3 == 0 { 4 } else { 1 };
                    pending.push((tick + lag, 1 - i, seq, adv, buttons));
                }
            }
            pending.retain(|&(due, index, seq, adv, buttons)| {
                if due > tick {
                    return true;
                }
                ports[index].receive(seq, adv, buttons).unwrap();
                false
            });
            for i in 0..2 {
                if let Some(first_dirty) = ports[i].take_rollback() {
                    rollbacks[i] += 1;
                    let target = ports[i].frame;
                    machines[i]
                        .restore_rollback(&rings[i][(first_dirty as usize) % RING_SLOTS])
                        .unwrap();
                    for f in first_dirty..target {
                        let input = ports[i].replay_input(f);
                        machines[i].run_frame_headless(input).unwrap();
                        machines[i]
                            .save_rollback_into(&mut rings[i][((f + 1) as usize) % RING_SLOTS])
                            .unwrap();
                    }
                }
                for f in 1..=ports[i].confirmed {
                    confirmed_hashes[i]
                        .entry(f)
                        .or_insert_with(|| rings[i][(f as usize) % RING_SLOTS].state_hash().value);
                }
                if ports[i].frame < 90
                    && let Some(input) = ports[i].take()
                {
                    let f = ports[i].frame;
                    machines[i].run_frame_with_input(input).unwrap();
                    machines[i]
                        .save_rollback_into(&mut rings[i][(f as usize) % RING_SLOTS])
                        .unwrap();
                    if ports[i].confirmed == f {
                        confirmed_hashes[i]
                            .entry(f)
                            .or_insert_with(|| machines[i].state_hash().value);
                    }
                }
            }
        }
        assert_eq!(ports[0].frame, 90);
        assert_eq!(ports[1].frame, 90);
        assert_eq!(ports[0].confirmed, 90);
        assert_eq!(ports[1].confirmed, 90);
        assert!(rollbacks[0] > 0 && rollbacks[1] > 0);
        assert_eq!(confirmed_hashes[0], confirmed_hashes[1]);
        assert_eq!(machines[0].state_hash(), machines[1].state_hash());
    }

    #[test]
    fn an_input_cannot_be_rewritten_or_buffered_far_in_the_future() {
        let mut port = Inputs::new(true, 1);
        port.receive(2, 0, [1, 2, 0, 0, 0, 0, 0, 0]).unwrap();
        assert!(port.receive(2, 0, [9, 2, 0, 0, 0, 0, 0, 0]).is_err());
        assert!(port.receive(0, 0, [0; HISTORY]).is_err());
        assert!(port.receive(30, 0, [0; HISTORY]).is_err());
    }

    #[test]
    fn frame_advantage_cancels_network_latency_and_detects_true_skew() {
        let mut ahead = Inputs::new(true, 1);
        let mut behind = Inputs::new(false, 1);
        // Simulate 2 frames of true skew plus 1 frame of symmetric one-way latency:
        // ahead sees remote 3 frames behind (adv=+3), behind sees remote 1 frame ahead (adv=-1).
        ahead.frame = 20;
        behind.frame = 18;
        for step in 0..6u64 {
            ahead.frame = 20 + step;
            behind.frame = 18 + step;
            // Peer's newest arrives 1 frame late.
            ahead.receive(behind.frame, -1, [0; HISTORY]).unwrap();
            behind.receive(ahead.frame, 3, [0; HISTORY]).unwrap();
        }
        // diff = (local_adv - remote_adv) = (3 - (-1)) = 4 for ahead, (-1 - 3) = -4 for behind.
        assert!(ahead.pacing_delay() > Duration::ZERO);
        assert_eq!(behind.pacing_delay(), Duration::ZERO);
    }
}
