//! The realtime thread polls this UDP socket directly without blocking.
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
const PACKET_LEN: usize = 34;
const PROBES: usize = 90;
const PERIOD: Duration = Duration::from_micros(16_639);

pub(super) struct Transport {
    link: Setup,
    sent: Vec<Instant>,
    round_trips: [Option<Duration>; PROBES],
    next_probe: Instant,
    pub proposed: Option<u8>,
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
            last_sample: None,
        }
    }

    fn send(&self, kind: u8, frame: u64, history: History, advantage: i8) -> Result<(), String> {
        let mut buf = [0; PACKET_LEN];
        buf[..8].copy_from_slice(&self.link.local.to_le_bytes());
        buf[8..16].copy_from_slice(&self.link.remote.to_le_bytes());
        buf[16] = kind;
        buf[17..25].copy_from_slice(&frame.to_le_bytes());
        buf[25..33].copy_from_slice(&history);
        buf[33] = advantage as u8;
        match self.link.socket.send(&buf) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(_) => Err("Could not send NES input".into()),
        }
    }

    pub fn sample(
        &mut self,
        frame: u64,
        buttons: History,
        advantage: i8,
        now: Instant,
    ) -> Result<(), String> {
        if self
            .last_sample
            .is_none_or(|(prev, t)| frame != prev || now.duration_since(t) >= PERIOD)
        {
            self.send(BUTTONS, frame, buttons, advantage)?;
            self.last_sample = Some((frame, now));
        }
        Ok(())
    }

    pub fn poll(
        &mut self,
        now: Instant,
        mut inputs: Option<&mut Inputs>,
    ) -> Result<Option<u8>, String> {
        let mut buf = [0; PACKET_LEN + 1];
        for _ in 0..32 {
            match self.link.socket.recv(&mut buf) {
                Ok(PACKET_LEN) => {}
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
            let advantage = buf[33] as i8;
            match buf[16] {
                PING if frame < PROBES as u64 => self.send(PONG, frame, [0; 8], 0)?,
                PONG if frame < self.sent.len() as u64 && self.proposed.is_none() => {
                    let i = frame as usize;
                    self.round_trips[i].get_or_insert(now.duration_since(self.sent[i]));
                }
                BUTTONS => {
                    if let Some(stream) = inputs.as_deref_mut() {
                        stream.receive(frame, advantage, buf[25..33].try_into().unwrap())?;
                    }
                }
                _ => continue,
            }
        }
        if self.proposed.is_none() && now >= self.next_probe {
            if self.sent.len() < PROBES {
                self.send(PING, self.sent.len() as u64, [0; 8], 0)?;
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

// With 4-frame rollback absorbing transient jitter, healthy LAN/Wi-Fi links
// run at 1 frame (16.6 ms) input delay when p95 RTT is under 24 ms; slower
// links fall back to 2 frames while keeping the worst-case link health gate.
fn choose_delay(samples: &[Option<Duration>]) -> Result<u8, String> {
    let missing = samples.iter().filter(|s| s.is_none()).count();
    let mut received: Vec<Duration> = samples.iter().flatten().copied().collect();
    received.sort_unstable();
    let worst = received.last().copied().unwrap_or(Duration::MAX);
    if missing > 1 || worst > PERIOD * 3 {
        return Err("Link too slow or lossy for NES. Check Wi-Fi and retry.".into());
    }
    let p50 = received[received.len() / 2];
    let p95 = received[((received.len() - 1) * 95) / 100];
    let delay = if p95 < Duration::from_millis(24) {
        1
    } else {
        2
    };
    tracing::info!(
        missing,
        p50_us = p50.as_micros() as u64,
        p95_us = p95.as_micros() as u64,
        worst_us = worst.as_micros() as u64,
        delay,
        "NES station link probe complete"
    );
    Ok(delay)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_and_normal_links_choose_delay_and_poor_links_decline() {
        let mut rtts = [Some(Duration::from_millis(8)); PROBES];
        assert_eq!(choose_delay(&rtts), Ok(1));
        // A single transient spike under 49.9 ms still picks 1-frame delay
        // because 4-frame rollback absorbs rare outliers.
        rtts[0] = Some(Duration::from_millis(32));
        assert_eq!(choose_delay(&rtts), Ok(1));
        // Sustained higher latency (p95 >= 24 ms) falls back to 2-frame delay.
        rtts[..10].fill(Some(Duration::from_millis(30)));
        assert_eq!(choose_delay(&rtts), Ok(2));
        rtts[0] = Some(Duration::from_millis(80));
        assert!(choose_delay(&rtts).is_err());
        rtts[..3].fill(None);
        assert!(choose_delay(&rtts).is_err());
    }
}
