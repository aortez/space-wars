//! Measure sustained LAN/Wi-Fi throughput, packet/frame loss and latency growth
//! for paced frame-rate traffic between two stations (#879).
//!
//! No game, discovery, controller or kiosk access is required.
//! Usage:
//!   wifi_throughput_probe server BIND_IP:PORT
//!   wifi_throughput_probe client LOCAL_IP:PORT PEER_IP:PORT [STEP_SECONDS]

use std::{
    collections::HashMap,
    env,
    error::Error,
    io::{self, Read, Write},
    net::{SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    thread,
    time::{Duration, Instant},
};

const MAGIC_FRAG: [u8; 4] = *b"SWF1";
const MAGIC_ACK: [u8; 4] = *b"SWA1";
const MAGIC_TCP: [u8; 4] = *b"SWT1";
const MAX_UDP_PAYLOAD: usize = 1200;
const FRAG_HEADER: usize = 20;
const ACK_LEN: usize = 20;

fn pct_f64(sorted: &[f64], num: usize, den: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[(sorted.len() * num / den).min(sorted.len() - 1)]
}

struct Reassembly {
    step_id: u32,
    received_mask: Vec<bool>,
    received_count: u16,
    total_frags: u16,
    acked: bool,
}

fn run_udp_server(bind: SocketAddrV4) -> io::Result<()> {
    let socket = UdpSocket::bind(bind)?;
    let mut buf = vec![0u8; MAX_UDP_PAYLOAD + FRAG_HEADER + 64];
    let mut pending: HashMap<u64, Reassembly> = HashMap::new();
    let mut last_step = 0u32;
    loop {
        let (len, src) = match socket.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if len < FRAG_HEADER || buf[..4] != MAGIC_FRAG {
            continue;
        }
        let step_id = u32::from_le_bytes(buf[4..8].try_into().unwrap());
        let frame_id = u32::from_le_bytes(buf[8..12].try_into().unwrap());
        let frag_idx = u16::from_le_bytes(buf[12..14].try_into().unwrap());
        let total_frags = u16::from_le_bytes(buf[14..16].try_into().unwrap());
        if total_frags == 0 || frag_idx >= total_frags {
            continue;
        }
        if step_id != last_step {
            pending.clear();
            last_step = step_id;
        }
        if pending.len() > 256 {
            let cutoff = frame_id.saturating_sub(128);
            pending.retain(|&k, _| (k as u32) >= cutoff);
        }
        let key = (u64::from(step_id) << 32) | u64::from(frame_id);
        let entry = pending.entry(key).or_insert_with(|| Reassembly {
            step_id,
            received_mask: vec![false; usize::from(total_frags)],
            received_count: 0,
            total_frags,
            acked: false,
        });
        if entry.step_id == step_id
            && entry.total_frags == total_frags
            && !entry.received_mask[usize::from(frag_idx)]
        {
            entry.received_mask[usize::from(frag_idx)] = true;
            entry.received_count += 1;
            if entry.received_count == entry.total_frags && !entry.acked {
                entry.acked = true;
                let mut ack = [0u8; ACK_LEN];
                ack[..4].copy_from_slice(&MAGIC_ACK);
                ack[4..8].copy_from_slice(&step_id.to_le_bytes());
                ack[8..12].copy_from_slice(&frame_id.to_le_bytes());
                ack[12..14].copy_from_slice(&entry.received_count.to_le_bytes());
                ack[14..16].copy_from_slice(&entry.total_frags.to_le_bytes());
                let _ = socket.send_to(&ack, src);
            }
        }
    }
}

fn handle_tcp_client(mut stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let mut header = [0u8; 16];
    let mut payload = Vec::new();
    while stream.read_exact(&mut header).is_ok() {
        if header[..4] != MAGIC_TCP {
            break;
        }
        let step_id = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let frame_id = u32::from_le_bytes(header[8..12].try_into().unwrap());
        let len = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
        if len > 4 * 1024 * 1024 {
            break;
        }
        if payload.len() < len {
            payload.resize(len, 0);
        }
        if stream.read_exact(&mut payload[..len]).is_err() {
            break;
        }
        // Only send per-frame ACK for paced mode (step_id < 1000); bulk mode
        // sends a final summary ACK on len == 0.
        if step_id < 1000 || len == 0 {
            let mut ack = [0u8; 12];
            ack[..4].copy_from_slice(&MAGIC_ACK);
            ack[4..8].copy_from_slice(&step_id.to_le_bytes());
            ack[8..12].copy_from_slice(&frame_id.to_le_bytes());
            if stream.write_all(&ack).is_err() {
                break;
            }
        }
    }
}

fn run_server(bind: SocketAddrV4) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind(bind)?;
    eprintln!("wifi_throughput_probe server listening on UDP+TCP {bind}");
    let udp_thread = thread::spawn(move || {
        if let Err(e) = run_udp_server(bind) {
            eprintln!("udp server error: {e}");
        }
    });
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                thread::spawn(move || handle_tcp_client(stream));
            }
            Err(e) => eprintln!("tcp accept error: {e}"),
        }
    }
    let _ = udp_thread.join();
    Ok(())
}

fn run_udp_step(
    socket: &UdpSocket,
    step_id: u32,
    hz: u32,
    frame_bytes: usize,
    seconds: u64,
) -> io::Result<()> {
    let total_frames = (u64::from(hz) * seconds) as usize;
    let frag_payload = MAX_UDP_PAYLOAD;
    let total_frags = frame_bytes.div_ceil(frag_payload).max(1) as u16;
    let slot_ns = 1_000_000_000u64 / u64::from(hz);

    let mut sent_ns = vec![0u64; total_frames];
    let mut ack_ns = vec![0u64; total_frames];
    let start = Instant::now();
    let stop_recv = start + Duration::from_secs(seconds) + Duration::from_millis(250);

    let (frags_sent, send_errors) = thread::scope(|scope| -> io::Result<(usize, usize)> {
        let recv_sock = socket.try_clone()?;
        let ack_ref = &mut ack_ns;
        let rx = scope.spawn(move || {
            let mut buf = [0u8; 64];
            while Instant::now() < stop_recv {
                match recv_sock.recv(&mut buf) {
                    Ok(n) if n >= ACK_LEN && buf[..4] == MAGIC_ACK => {
                        let s = u32::from_le_bytes(buf[4..8].try_into().unwrap());
                        let f = u32::from_le_bytes(buf[8..12].try_into().unwrap()) as usize;
                        if s == step_id && f < ack_ref.len() && ack_ref[f] == 0 {
                            ack_ref[f] = start.elapsed().as_nanos() as u64;
                        }
                    }
                    Ok(_) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                                | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(_) => break,
                }
            }
        });

        let mut pkt = vec![0u8; FRAG_HEADER + frag_payload];
        pkt[..4].copy_from_slice(&MAGIC_FRAG);
        pkt[4..8].copy_from_slice(&step_id.to_le_bytes());
        pkt[14..16].copy_from_slice(&total_frags.to_le_bytes());
        for (i, b) in pkt[FRAG_HEADER..].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(31).wrapping_add(7);
        }

        let mut frags_sent = 0usize;
        let mut send_errors = 0usize;
        for (frame_id, slot_sent) in sent_ns.iter_mut().enumerate() {
            let deadline = start + Duration::from_nanos(frame_id as u64 * slot_ns);
            let now = Instant::now();
            if deadline > now {
                thread::sleep(deadline - now);
            }
            *slot_sent = start.elapsed().as_nanos() as u64;
            pkt[8..12].copy_from_slice(&(frame_id as u32).to_le_bytes());
            let mut remaining = frame_bytes;
            for frag_idx in 0..total_frags {
                let chunk = remaining.min(frag_payload);
                remaining -= chunk;
                pkt[12..14].copy_from_slice(&frag_idx.to_le_bytes());
                match socket.send(&pkt[..FRAG_HEADER + chunk]) {
                    Ok(_) => frags_sent += 1,
                    Err(_) => send_errors += 1,
                }
            }
        }
        rx.join().expect("udp receiver panicked");
        Ok((frags_sent, send_errors))
    })?;

    let mut rtts_ms = Vec::with_capacity(total_frames);
    let mut completed = 0usize;
    let mut late_16 = 0usize;
    let mut late_33 = 0usize;
    let mut late_50 = 0usize;
    for (&s, &a) in sent_ns.iter().zip(ack_ns.iter()) {
        if a > 0 && a >= s {
            completed += 1;
            let rtt = (a - s) as f64 / 1_000_000.0;
            rtts_ms.push(rtt);
            if rtt > 16.67 {
                late_16 += 1;
            }
            if rtt > 33.33 {
                late_33 += 1;
            }
            if rtt > 50.0 {
                late_50 += 1;
            }
        }
    }
    rtts_ms.sort_by(f64::total_cmp);
    let offered_kib_s = (frame_bytes * usize::try_from(hz).unwrap()) as f64 / 1024.0;
    let delivered_kib_s = (completed * frame_bytes) as f64 / (seconds as f64 * 1024.0);
    let frame_loss_pct = (total_frames - completed) as f64 * 100.0 / total_frames as f64;
    println!(
        "udp,{hz},{frame_bytes},{total_frags},{offered_kib_s:.1},{delivered_kib_s:.1},{total_frames},{completed},{frame_loss_pct:.2},{:.2},{:.2},{:.2},{:.2},{late_16},{late_33},{late_50},{frags_sent},{send_errors}",
        pct_f64(&rtts_ms, 50, 100),
        pct_f64(&rtts_ms, 95, 100),
        pct_f64(&rtts_ms, 99, 100),
        rtts_ms.last().copied().unwrap_or(0.0),
    );
    Ok(())
}

fn run_tcp_paced_step(
    peer: SocketAddrV4,
    step_id: u32,
    hz: u32,
    frame_bytes: usize,
    seconds: u64,
) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&peer.into(), Duration::from_secs(5))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = stream.try_clone()?;

    let total_frames = (u64::from(hz) * seconds) as usize;
    let slot_ns = 1_000_000_000u64 / u64::from(hz);
    let mut sent_ns = vec![0u64; total_frames];
    let mut ack_ns = vec![0u64; total_frames];
    let start = Instant::now();

    thread::scope(|scope| -> io::Result<()> {
        let ack_ref = &mut ack_ns;
        let rx = scope.spawn(move || {
            let mut ack = [0u8; 12];
            for slot in ack_ref.iter_mut() {
                if reader.read_exact(&mut ack).is_err() {
                    break;
                }
                if ack[..4] == MAGIC_ACK {
                    *slot = start.elapsed().as_nanos() as u64;
                }
            }
        });

        let mut msg = vec![0u8; 16 + frame_bytes];
        msg[..4].copy_from_slice(&MAGIC_TCP);
        msg[4..8].copy_from_slice(&step_id.to_le_bytes());
        msg[12..16].copy_from_slice(&(frame_bytes as u32).to_le_bytes());
        for (i, b) in msg[16..].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(17).wrapping_add(3);
        }
        for (frame_id, slot_sent) in sent_ns.iter_mut().enumerate() {
            let deadline = start + Duration::from_nanos(frame_id as u64 * slot_ns);
            let now = Instant::now();
            if deadline > now {
                thread::sleep(deadline - now);
            }
            *slot_sent = start.elapsed().as_nanos() as u64;
            msg[8..12].copy_from_slice(&(frame_id as u32).to_le_bytes());
            if stream.write_all(&msg).is_err() {
                break;
            }
        }
        rx.join().expect("tcp receiver panicked");
        Ok(())
    })?;

    let elapsed_s = start.elapsed().as_secs_f64().max(0.001);
    let mut rtts_ms = Vec::with_capacity(total_frames);
    let mut completed = 0usize;
    let mut late_16 = 0usize;
    let mut late_33 = 0usize;
    let mut late_50 = 0usize;
    for (&s, &a) in sent_ns.iter().zip(ack_ns.iter()) {
        if a > 0 && a >= s {
            completed += 1;
            let rtt = (a - s) as f64 / 1_000_000.0;
            rtts_ms.push(rtt);
            if rtt > 16.67 {
                late_16 += 1;
            }
            if rtt > 33.33 {
                late_33 += 1;
            }
            if rtt > 50.0 {
                late_50 += 1;
            }
        }
    }
    rtts_ms.sort_by(f64::total_cmp);
    let offered_kib_s = (frame_bytes * usize::try_from(hz).unwrap()) as f64 / 1024.0;
    let delivered_kib_s = (completed * frame_bytes) as f64 / (elapsed_s * 1024.0);
    let frame_loss_pct = (total_frames - completed) as f64 * 100.0 / total_frames as f64;
    println!(
        "tcp,{hz},{frame_bytes},1,{offered_kib_s:.1},{delivered_kib_s:.1},{total_frames},{completed},{frame_loss_pct:.2},{:.2},{:.2},{:.2},{:.2},{late_16},{late_33},{late_50},0,0",
        pct_f64(&rtts_ms, 50, 100),
        pct_f64(&rtts_ms, 95, 100),
        pct_f64(&rtts_ms, 99, 100),
        rtts_ms.last().copied().unwrap_or(0.0),
    );
    Ok(())
}

fn run_tcp_bulk(peer: SocketAddrV4, seconds: u64) -> io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&peer.into(), Duration::from_secs(5))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let chunk_bytes = 65_536usize;
    let mut msg = vec![0u8; 16 + chunk_bytes];
    msg[..4].copy_from_slice(&MAGIC_TCP);
    msg[4..8].copy_from_slice(&1000u32.to_le_bytes());
    msg[12..16].copy_from_slice(&(chunk_bytes as u32).to_le_bytes());
    let start = Instant::now();
    let stop = start + Duration::from_secs(seconds);
    let mut chunks = 0u64;
    while Instant::now() < stop {
        msg[8..12].copy_from_slice(&(chunks as u32).to_le_bytes());
        stream.write_all(&msg)?;
        chunks += 1;
    }
    // Zero-length sentinel triggers final server ACK once all bytes are read.
    let mut sentinel = [0u8; 16];
    sentinel[..4].copy_from_slice(&MAGIC_TCP);
    sentinel[4..8].copy_from_slice(&1000u32.to_le_bytes());
    sentinel[8..12].copy_from_slice(&(chunks as u32).to_le_bytes());
    stream.write_all(&sentinel)?;
    let mut ack = [0u8; 12];
    stream.read_exact(&mut ack)?;
    let elapsed_s = start.elapsed().as_secs_f64().max(0.001);
    let kib_s = (chunks as f64 * chunk_bytes as f64) / (elapsed_s * 1024.0);
    println!(
        "tcp_bulk,0,{chunk_bytes},1,0.0,{kib_s:.1},{chunks},{chunks},0.00,0.00,0.00,0.00,0.00,0,0,0,0,0"
    );
    Ok(())
}

fn run_client(
    local: SocketAddrV4,
    peer: SocketAddrV4,
    step_seconds: u64,
) -> Result<(), Box<dyn Error>> {
    let socket = UdpSocket::bind(local)?;
    socket.connect(peer)?;
    socket.set_read_timeout(Some(Duration::from_millis(50)))?;

    println!(
        "proto,hz,frame_bytes,frags,offered_kib_s,delivered_kib_s,frames_sent,frames_acked,frame_loss_pct,rtt_med_ms,rtt_p95_ms,rtt_p99_ms,rtt_max_ms,late_16ms,late_33ms,late_50ms,frags_sent,send_errors"
    );
    let mut step_id = 1u32;
    for &(hz, bytes) in &[
        (60, 2 * 1024),
        (60, 4 * 1024),
        (60, 8 * 1024),
        (60, 16 * 1024),
        (60, 32 * 1024),
        (60, 48 * 1024),
        (60, 64 * 1024),
        (60, 96 * 1024),
        (60, 128 * 1024),
        (30, 32 * 1024),
        (30, 64 * 1024),
        (30, 128 * 1024),
    ] {
        run_udp_step(&socket, step_id, hz, bytes, step_seconds)?;
        step_id += 1;
        thread::sleep(Duration::from_millis(300));
    }
    for &(hz, bytes) in &[
        (60, 4 * 1024),
        (60, 16 * 1024),
        (60, 32 * 1024),
        (60, 64 * 1024),
        (60, 128 * 1024),
    ] {
        run_tcp_paced_step(peer, step_id, hz, bytes, step_seconds)?;
        step_id += 1;
        thread::sleep(Duration::from_millis(300));
    }
    run_tcp_bulk(peer, 5)?;
    Ok(())
}

fn check_private(addr: SocketAddrV4) -> Result<(), Box<dyn Error>> {
    if !(addr.ip().is_private() || addr.ip().is_loopback()) || addr.port() <= 1023 {
        return Err(format!("use private/loopback IPv4 and port > 1023, got {addr}").into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("server") if args.len() == 2 => {
            let bind: SocketAddrV4 = args[1].parse()?;
            check_private(bind)?;
            run_server(bind)
        }
        Some("client") if args.len() == 3 || args.len() == 4 => {
            let local: SocketAddrV4 = args[1].parse()?;
            let peer: SocketAddrV4 = args[2].parse()?;
            check_private(local)?;
            check_private(peer)?;
            let step_seconds: u64 = args.get(3).map_or(Ok(8), |s| s.parse())?;
            if !(1..=120).contains(&step_seconds) {
                return Err("step_seconds must be in 1..=120".into());
            }
            run_client(local, peer, step_seconds)
        }
        _ => Err(
            "usage: wifi_throughput_probe server IP:PORT | client LOCAL_IP:PORT PEER_IP:PORT [STEP_SECONDS]"
                .into(),
        ),
    }
}
