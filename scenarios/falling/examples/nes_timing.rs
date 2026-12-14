//! Pair two LAN endpoints to measure frame-rate traffic. No game, discovery,
//! clock synchronization service, controller or kiosk access is required.
//! See docs/nes-validation.md for the measurement and interpretation.
use engine_nes::{NTSC_MASTER_CLOCK_NUMERATOR_HZ, NTSC_PPU_CLOCK_DENOMINATOR};
use std::{
    env,
    error::Error,
    io::{self, BufWriter, Write},
    net::{SocketAddrV4, UdpSocket},
    thread,
    time::{Duration, Instant},
};

// Mean of the alternating 89,342/89,341 PPU clocks in a rendered NTSC pair.
// Accumulate the exact fraction, as the client's RationalPacer does.
fn deadline_ns(frame: u64) -> u64 {
    let numerator = 178_683u128 * u128::from(NTSC_PPU_CLOCK_DENOMINATOR) * 1_000_000_000;
    (numerator * u128::from(frame) / (2 * u128::from(NTSC_MASTER_CLOCK_NUMERATOR_HZ))) as u64
}

#[derive(Clone, Copy, Default)]
struct Received {
    request: u64,
    reply_sent: u64,
    reply_received: u64,
}

fn now_ns(start: Instant) -> u64 {
    start.elapsed().as_nanos() as u64
}

fn send(socket: &UdpSocket, packet: &[u8]) -> io::Result<()> {
    match socket.send(packet) {
        // The second process may start a little later. Keep missing slots visible.
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(()),
        other => other.map(|_| ()),
    }
}

fn receive(
    socket: &UdpSocket,
    start: Instant,
    stop: Instant,
    cookie: [u8; 8],
    count: usize,
) -> io::Result<Vec<Received>> {
    let mut data = vec![Received::default(); count];
    let mut buf = [0; 25];
    while Instant::now() < stop {
        let len = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::ConnectionRefused
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        let now = now_ns(start);
        if len != 24 || buf[..8] != cookie {
            continue;
        }
        let seq = u32::from_le_bytes(buf[8..12].try_into().unwrap()) as usize;
        let Some(row) = data.get_mut(seq) else {
            continue;
        };
        match buf[12] {
            0 if row.request == 0 => {
                row.request = now;
                buf[12] = 1;
                row.reply_sent = now_ns(start);
                send(socket, &buf[..24])?;
            }
            1 if row.reply_received == 0 => row.reply_received = now,
            _ => {}
        }
    }
    Ok(data)
}

fn run(local: SocketAddrV4, peer: SocketAddrV4, cookie: [u8; 8], seconds: u64) -> io::Result<()> {
    let socket = UdpSocket::bind(local)?;
    socket.connect(peer)?;
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    let duration = Duration::from_secs(seconds);
    let count = (0..)
        .take_while(|&i| deadline_ns(i) < duration.as_nanos() as u64)
        .count();
    let mut sent = vec![0; count];
    let mut packet = [0; 24];
    packet[..8].copy_from_slice(&cookie);
    let start = Instant::now();
    let stop = start + duration + Duration::from_secs(1);
    let received = thread::scope(|scope| {
        let receiver = scope.spawn(|| receive(&socket, start, stop, cookie, count));
        for (seq, time) in sent.iter_mut().enumerate() {
            let deadline = start + Duration::from_nanos(deadline_ns(seq as u64));
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
            if deadline.elapsed() >= Duration::from_nanos(deadline_ns(1)) {
                continue; // Never send a burst to make up a missed slot.
            }
            packet[8..12].copy_from_slice(&(seq as u32).to_le_bytes());
            *time = now_ns(start);
            send(&socket, &packet)?;
        }
        receiver.join().expect("receiver thread panicked")
    })?;

    // Keep SSH and file I/O outside the observation interval.
    let mut out = BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "seq,deadline_ns,sent_ns,echo_ns,peer_request_ns,reply_sent_ns"
    )?;
    for (seq, (time, row)) in sent.iter().zip(received).enumerate() {
        writeln!(
            out,
            "{seq},{},{time},{},{},{}",
            deadline_ns(seq as u64),
            row.reply_received,
            row.request,
            row.reply_sent
        )?;
    }
    out.flush()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [local, peer, cookie, seconds] = args.as_slice() else {
        return Err("usage: nes_timing LOCAL_IP:PORT PEER_IP:PORT RUN_ID_HEX SECONDS".into());
    };
    let local: SocketAddrV4 = local.parse()?;
    let peer: SocketAddrV4 = peer.parse()?;
    let cookie = u64::from_str_radix(cookie, 16)?;
    let seconds: u64 = seconds.parse()?;
    if ![local, peer]
        .iter()
        .all(|a| (a.ip().is_private() || a.ip().is_loopback()) && a.port() > 1023)
        || local == peer
        || cookie == 0
        || !(1..=1800).contains(&seconds)
    {
        return Err(
            "use distinct LAN endpoints on high ports, a nonzero run ID and 1–1800 seconds".into(),
        );
    }
    run(local, peer, cookie.to_le_bytes(), seconds)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_accumulates_the_ntsc_fraction_over_ten_minutes() {
        assert_eq!(deadline_ns(2_000), 33_278_526_984);
        assert!(deadline_ns(36_059) < 600_000_000_000);
        assert!(deadline_ns(36_060) >= 600_000_000_000);
    }
}
