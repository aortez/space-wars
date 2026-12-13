//! All frame numbers are relative to the shared reset. The first delay
//! frames have neutral input on both ports. Never predict a missing button.
use engine_nes::{ControllerButtons, FrameInput};
use std::collections::BTreeMap;

const HISTORY: usize = 8;
pub(super) type History = [u8; HISTORY];

pub(super) struct Inputs {
    pub frame: u64,
    pub delay: u8,
    host: bool,
    local: History,
    sampled: bool,
    remote: BTreeMap<u64, u8>,
}

impl Inputs {
    pub fn new(host: bool, delay: u8) -> Self {
        assert!((2..=3).contains(&delay));
        Self {
            frame: 0,
            delay,
            host,
            local: [0; HISTORY],
            sampled: false,
            remote: BTreeMap::new(),
        }
    }

    // The newest sample plus a sliding window. Retain enough for a peer
    // that stopped just before an outage, even when we ran three frames on.
    pub fn sample(&mut self, buttons: ControllerButtons) -> (u64, History) {
        if !self.sampled {
            self.local.rotate_right(1);
            self.local[0] = buttons.bits();
            self.sampled = true;
        }
        (self.frame + u64::from(self.delay), self.local)
    }

    pub fn receive(&mut self, newest: u64, history: History) -> Result<(), String> {
        let delay = u64::from(self.delay);
        if newest < delay || newest > self.frame + 2 * delay + 1 {
            return Err("Invalid NES frame number".into());
        }
        for (age, buttons) in history.into_iter().enumerate() {
            let Some(frame) = newest.checked_sub(age as u64) else {
                break;
            };
            if frame < self.frame.max(delay) {
                break;
            }
            if self
                .remote
                .insert(frame, buttons)
                .is_some_and(|old| old != buttons)
            {
                return Err("Station changed a recorded input".into());
            }
        }
        Ok(())
    }

    pub fn take(&mut self) -> Option<FrameInput> {
        if !self.sampled {
            return None;
        }
        let remote = if self.frame < u64::from(self.delay) {
            0
        } else {
            self.remote.remove(&self.frame)?
        };
        let mut buttons = [self.local[self.delay as usize], remote];
        if !self.host {
            buttons.swap(0, 1);
        }
        self.frame += 1;
        self.sampled = false;
        Some(FrameInput::new(
            self.frame,
            buttons.map(ControllerButtons::from_bits),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_nes::{CartridgeImage, MachineConfig, NesMachine, test_rom::NromBuilder};

    #[test]
    fn two_cores_wait_through_a_stall_and_reordered_repeated_inputs_recover_loss() {
        let mut rom = NromBuilder::new_16k();
        rom.write(0x8000, &[0x4c, 0, 0x80]);
        rom.set_vectors(0x8000, 0x8000, 0x8000);
        let image = CartridgeImage::parse(&rom.build()).unwrap();
        let mut machines = [
            NesMachine::power_on(image.clone(), MachineConfig::default()),
            NesMachine::power_on(image, MachineConfig::default()),
        ];
        let mut ports = [Inputs::new(true, 3), Inputs::new(false, 3)];
        let mut history = [Vec::new(), Vec::new()];
        let mut pending = Vec::new();
        let mut stopped = [0; 2];
        for tick in 0..240 {
            for (i, port) in ports.iter_mut().enumerate() {
                let (seq, buttons) = port.sample(ControllerButtons::from_bits(
                    (port.frame as u8).wrapping_mul(3 + i as u8),
                ));
                if tick % 9 != 4 && !(20..70).contains(&tick) {
                    pending.push((
                        tick + if tick % 4 == 0 { 4 } else { 1 },
                        1 - i,
                        seq,
                        buttons,
                    ));
                }
            }
            pending.retain(|&(due, index, seq, buttons)| {
                if due > tick {
                    return true;
                }
                ports[index].receive(seq, buttons).unwrap();
                false
            });
            for (i, port) in ports.iter_mut().enumerate() {
                if history[i].len() < 75
                    && let Some(input) = port.take()
                {
                    let expected = if input.sequence_id <= 3 {
                        [0, 0]
                    } else {
                        let frame = (input.sequence_id - 4) as u8;
                        [frame.wrapping_mul(3), frame.wrapping_mul(4)]
                    };
                    assert_eq!(input.controllers.map(ControllerButtons::bits), expected);
                    machines[i].run_frame_with_input(input).unwrap();
                    history[i].push(machines[i].state_hash());
                }
                if tick == 35 {
                    stopped[i] = port.frame;
                }
                if tick == 65 {
                    assert_eq!(port.frame, stopped[i]);
                }
            }
            if history.iter().all(|h| h.len() == 75) {
                break;
            }
        }
        assert_eq!(history[0].len(), 75);
        assert_eq!(history[0], history[1]);
    }

    #[test]
    fn an_input_cannot_be_rewritten_or_buffered_far_in_the_future() {
        let mut inputs = Inputs::new(true, 3);
        inputs.receive(3, [0; 8]).unwrap();
        assert!(inputs.receive(3, [1; 8]).is_err());
        assert!(inputs.receive(u64::MAX, [0; 8]).is_err());
    }
}
