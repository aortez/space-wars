//! A fixed-size, connected UDP path for the two peers named by Stations.
//! The control channel owns its lifetime and exchanges fresh IDs each game.
use super::{
    Setup,
    inputs::{History, Inputs},
};
use std::{
    io::ErrorKind,
    time::{Duration, Instant},
};

const PING: u8 = 1;
const PONG: u8 = 2;
const BUTTONS: u8 = 3;
const PROBES: usize = 90;
const PERIOD: Duration = Duration::from_micros(16_639);

pub(super) struct Transport {
    link: Setup,
    sent: Vec<Instant>,
    round_trips: [Option<Duration>; PROBES],
    next_probe: Instant,
    pub proposed: Option<u8>,
    pub last_seen: Instant,
    last_sample: Option<(u64, Instant)>,
}

impl Transport {
    pub fn new(link: Setup, now: Instant) -> Self {
        Self {
            link,
            sent: Vec::with_capacity(PROBES),
            round_trips: [None; PROBES],
            next_probe: now,
            proposed: None,
            last_seen: now,
            last_sample: None,
        }
    }

    fn send(&self, kind: u8, frame: u64, history: History) -> Result<(), String> {
        let mut buf = [0; 33];
        buf[..8].copy_from_slice(&self.link.local.to_le_bytes());
        buf[8..16].copy_from_slice(&self.link.remote.to_le_bytes());
        buf[16] = kind;
        buf[17..25].copy_from_slice(&frame.to_le_bytes());
        buf[25..].copy_from_slice(&history);
        match self.link.socket.send(&buf) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(_) => Err("Could not send NES input".into()),
        }
    }

    pub fn sample(&mut self, frame: u64, buttons: History, now: Instant) -> Result<(), String> {
        if self
            .last_sample
            .is_none_or(|(prev, t)| frame != prev || now.duration_since(t) >= PERIOD)
        {
            self.send(BUTTONS, frame, buttons)?;
            self.last_sample = Some((frame, now));
        }
        Ok(())
    }

    pub fn poll(
        &mut self,
        now: Instant,
        mut inputs: Option<&mut Inputs>,
    ) -> Result<Option<u8>, String> {
        let mut buf = [0; 34];
        for _ in 0..32 {
            match self.link.socket.recv(&mut buf) {
                Ok(33) => {}
                Ok(_) => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::ConnectionRefused && self.proposed.is_none() => {
                    break;
                }
                Err(_) => return Err("NES peer disconnected".into()),
            }
            if buf[..8] != self.link.remote.to_le_bytes()
                || buf[8..16] != self.link.local.to_le_bytes()
            {
                continue;
            }
            let frame = u64::from_le_bytes(buf[17..25].try_into().unwrap());
            match buf[16] {
                PING if frame < PROBES as u64 => self.send(PONG, frame, [0; 8])?,
                PONG if frame < self.sent.len() as u64 && self.proposed.is_none() => {
                    let i = frame as usize;
                    self.round_trips[i].get_or_insert(now.duration_since(self.sent[i]));
                }
                BUTTONS => {
                    if let Some(stream) = inputs.as_deref_mut() {
                        stream.receive(frame, buf[25..33].try_into().unwrap())?;
                    }
                }
                _ => continue,
            }
            self.last_seen = now;
        }
        if self.proposed.is_none() && now >= self.next_probe {
            if self.sent.len() < PROBES {
                self.send(PING, self.sent.len() as u64, [0; 8])?;
                self.sent.push(now);
                self.next_probe = now + PERIOD;
            } else if now.duration_since(*self.sent.last().unwrap()) >= Duration::from_millis(120) {
                let delay = choose_delay(&self.round_trips)?;
                self.proposed = Some(delay);
                return Ok(Some(delay));
            }
        }
        Ok(None)
    }
}

// A short check can rule out an already struggling link. It cannot rule out
// the five-minute bursts in #877. Keep the measured three-frame margin on Wi-Fi.
fn choose_delay(samples: &[Option<Duration>]) -> Result<u8, String> {
    let missing = samples.iter().filter(|s| s.is_none()).count();
    let worst = samples
        .iter()
        .flatten()
        .max()
        .copied()
        .unwrap_or(Duration::MAX);
    if missing > 1 || worst > PERIOD * 3 {
        Err("Link too slow or lossy for NES. Check Wi-Fi and retry.".into())
    } else if missing == 0 && worst < Duration::from_millis(8) {
        Ok(2)
    } else {
        Ok(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_and_normal_links_choose_delay_and_poor_links_decline() {
        let mut rtts = [Some(Duration::from_millis(2)); PROBES];
        assert_eq!(choose_delay(&rtts), Ok(2));
        rtts[0] = Some(Duration::from_millis(32));
        assert_eq!(choose_delay(&rtts), Ok(3));
        rtts[0] = Some(Duration::from_millis(80));
        assert!(choose_delay(&rtts).is_err());
        rtts[..3].fill(None);
        assert!(choose_delay(&rtts).is_err());
    }
}
