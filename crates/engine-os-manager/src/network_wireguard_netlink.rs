//! Read-only Linux Generic Netlink client for kernel WireGuard (`WG_CMD_GET_DEVICE`).
//!
//! Queries peer latest-handshake timestamps and active kernel endpoints directly
//! from `wireguard.ko` without spawning external binaries. Kernel `GET_DEVICE`
//! replies include key attributes; this client parses peer metadata in place,
//! discards secret attributes without copying, logging, or persisting them, and
//! zeroizes its receive buffer on every exit path.
use crate::network_wireguard::WireGuardPeer;
use crate::{Error, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{Ordering, compiler_fence};
use std::time::{Duration, Instant};

const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;

const WG_GENL_NAME: &[u8] = b"wireguard\0";
const WG_GENL_VERSION: u8 = 1;
const WG_CMD_GET_DEVICE: u8 = 0;

const WGDEVICE_A_IFNAME: u16 = 2;
const WGDEVICE_A_PEERS: u16 = 8;

const WGPEER_A_PUBLIC_KEY: u16 = 1;
const WGPEER_A_ENDPOINT: u16 = 4;
const WGPEER_A_LAST_HANDSHAKE_TIME: u16 = 6;

const NLA_TYPE_MASK: u16 = 0x3fff;

const MAX_REPLY_FRAMES: usize = 16;
const MAX_REPLY_BYTES: usize = 64 * 1024;
const MAX_PEERS: usize = 32;
const TOTAL_DEADLINE: Duration = Duration::from_secs(2);

struct ZeroizeBuf(Vec<u8>);

impl ZeroizeBuf {
    fn new(len: usize) -> Self {
        Self(vec![0u8; len])
    }
}

impl Drop for ZeroizeBuf {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: Valid mutable reference to owned Vec element; volatile
            // write prevents dead-store elimination of secret-bearing bytes.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Reads peer handshake timestamps and active endpoints for WireGuard interface
/// `ifname` (e.g. `"wg-sw"`). Returns `Ok(None)` when the kernel WireGuard
/// family or the requested interface is absent.
pub(crate) fn read_peers(ifname: &str) -> Result<Option<Vec<WireGuardPeer>>> {
    if ifname.is_empty() || ifname.len() >= libc::IFNAMSIZ || ifname.bytes().any(|b| b == 0) {
        return Err(Error::Invalid("invalid WireGuard interface name".into()));
    }
    let deadline = Instant::now() + TOTAL_DEADLINE;
    let fd = open_genl_socket()?;
    let Some(family_id) = resolve_family_id(fd.as_raw_fd(), deadline)? else {
        return Ok(None);
    };
    query_device_peers(fd.as_raw_fd(), family_id, ifname, deadline)
}

fn open_genl_socket() -> Result<OwnedFd> {
    // SAFETY: Standard Linux netlink socket creation with CLOEXEC; errors checked.
    let raw = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            libc::NETLINK_GENERIC,
        )
    };
    if raw < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: `raw` is a valid newly opened file descriptor owned exclusively here.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    set_socket_timeout(fd.as_raw_fd(), libc::SO_SNDTIMEO, TOTAL_DEADLINE)?;
    set_socket_timeout(fd.as_raw_fd(), libc::SO_RCVTIMEO, TOTAL_DEADLINE)?;

    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;
    // SAFETY: Valid fd and `sockaddr_nl` pointer of matching size.
    let rc = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_nl).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(fd)
}

fn set_socket_timeout(fd: i32, opt: libc::c_int, remaining: Duration) -> Result<()> {
    let clamped = remaining.max(Duration::from_millis(1));
    let timeout = libc::timeval {
        tv_sec: clamped.as_secs() as libc::time_t,
        tv_usec: clamped.subsec_micros() as libc::suseconds_t,
    };
    // SAFETY: Valid fd and `timeval` pointer of matching size.
    let rc = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            opt,
            (&timeout as *const libc::timeval).cast(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn resolve_family_id(fd: i32, deadline: Instant) -> Result<Option<u16>> {
    let mut payload = Vec::with_capacity(64);
    append_nla(&mut payload, CTRL_ATTR_FAMILY_NAME, WG_GENL_NAME);
    let request = build_genl_message(
        GENL_ID_CTRL,
        libc::NLM_F_REQUEST as u16,
        1,
        CTRL_CMD_GETFAMILY,
        1,
        &payload,
    );
    send_netlink(fd, &request)?;

    let mut buf = ZeroizeBuf::new(4 * 1024);
    for _ in 0..MAX_REPLY_FRAMES {
        let n = recv_kernel_frame(fd, &mut buf.0, deadline)?;
        match parse_single_family_frame(&buf.0[..n], 1)? {
            SingleFrameOutcome::Ignore => continue,
            SingleFrameOutcome::Missing => return Ok(None),
            SingleFrameOutcome::Family(id) => return Ok(Some(id)),
        }
    }
    Err(Error::Invalid(
        "WireGuard netlink family lookup exceeded frame bound".into(),
    ))
}

fn query_device_peers(
    fd: i32,
    family_id: u16,
    ifname: &str,
    deadline: Instant,
) -> Result<Option<Vec<WireGuardPeer>>> {
    let mut ifname_nul = Vec::with_capacity(ifname.len() + 1);
    ifname_nul.extend_from_slice(ifname.as_bytes());
    ifname_nul.push(0);
    let mut payload = Vec::with_capacity(32);
    append_nla(&mut payload, WGDEVICE_A_IFNAME, &ifname_nul);
    let request = build_genl_message(
        family_id,
        (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16,
        2,
        WG_CMD_GET_DEVICE,
        WG_GENL_VERSION,
        &payload,
    );
    send_netlink(fd, &request)?;

    // Single receive buffer wiped on Drop; parse peer metadata in place so
    // key attributes are never copied into extra heap allocations.
    let mut buf = ZeroizeBuf::new(16 * 1024);
    let mut acc = DumpAccumulator::default();
    let mut total_bytes = 0usize;

    for _ in 0..MAX_REPLY_FRAMES {
        let n = recv_kernel_frame(fd, &mut buf.0, deadline)?;
        total_bytes = total_bytes.saturating_add(n);
        if total_bytes > MAX_REPLY_BYTES {
            return Err(Error::Invalid(
                "WireGuard netlink reply exceeded size bound".into(),
            ));
        }
        match acc.process_frame(&buf.0[..n], 2)? {
            DumpFrameOutcome::Continue => {}
            DumpFrameOutcome::Missing => return Ok(None),
            DumpFrameOutcome::Done => return Ok(Some(acc.finish())),
        }
    }
    Err(Error::Invalid(
        "WireGuard netlink dump exceeded frame bound".into(),
    ))
}

fn recv_kernel_frame(fd: i32, buf: &mut [u8], deadline: Instant) -> Result<usize> {
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(Error::Invalid("WireGuard netlink query timed out".into()));
        };
        set_socket_timeout(fd, libc::SO_RCVTIMEO, remaining)?;
        let mut sender: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        let mut sender_len = std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t;
        // SAFETY: Valid netlink socket and buffer with matching length.
        let n = unsafe {
            libc::recvfrom(
                fd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                0,
                (&mut sender as *mut libc::sockaddr_nl).cast(),
                &mut sender_len,
            )
        };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.into());
        }
        if sender.nl_pid != 0 {
            continue;
        }
        return Ok(n as usize);
    }
}

enum SingleFrameOutcome {
    Ignore,
    Missing,
    Family(u16),
}

fn parse_single_family_frame(frame: &[u8], expected_seq: u32) -> Result<SingleFrameOutcome> {
    let mut offset = 0usize;
    while offset + 16 <= frame.len() {
        let nlmsg_len = u32::from_ne_bytes(frame[offset..offset + 4].try_into().unwrap()) as usize;
        let nlmsg_type = u16::from_ne_bytes(frame[offset + 4..offset + 6].try_into().unwrap());
        let nlmsg_seq = u32::from_ne_bytes(frame[offset + 8..offset + 12].try_into().unwrap());
        if nlmsg_len < 16 || offset + nlmsg_len > frame.len() {
            return Err(Error::Invalid("malformed netlink message length".into()));
        }
        let body = &frame[offset + 16..offset + nlmsg_len];
        offset += align4(nlmsg_len);
        if nlmsg_seq != expected_seq {
            continue;
        }
        if nlmsg_type == libc::NLMSG_ERROR as u16 {
            if body.len() < 4 {
                return Err(Error::Invalid("truncated netlink error".into()));
            }
            let code = i32::from_ne_bytes(body[0..4].try_into().unwrap());
            if code == 0 {
                return Err(Error::Invalid(
                    "unexpected empty ACK during family lookup".into(),
                ));
            }
            let errno = -code;
            if errno == libc::ENOENT || errno == libc::ENODEV {
                return Ok(SingleFrameOutcome::Missing);
            }
            return Err(std::io::Error::from_raw_os_error(errno).into());
        }
        if body.len() < 4 {
            return Err(Error::Invalid("truncated genl reply header".into()));
        }
        let Some(id) = parse_genl_family_id(&body[4..])? else {
            return Err(Error::Invalid("WireGuard family reply omitted ID".into()));
        };
        return Ok(SingleFrameOutcome::Family(id));
    }
    if offset < frame.len() {
        return Err(Error::Invalid("trailing truncated netlink header".into()));
    }
    Ok(SingleFrameOutcome::Ignore)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DumpFrameOutcome {
    Continue,
    Missing,
    Done,
}

#[derive(Default)]
pub(crate) struct DumpAccumulator {
    /// Peers indexed in first-seen order alongside their public key (when
    /// present) so multi-frame continuation peer entries merge cleanly without
    /// duplicating peers or clobbering handshake metadata with `0`.
    peers: Vec<(Option<[u8; 32]>, WireGuardPeer)>,
}

impl DumpAccumulator {
    pub(crate) fn process_frame(
        &mut self,
        frame: &[u8],
        expected_seq: u32,
    ) -> Result<DumpFrameOutcome> {
        let mut offset = 0usize;
        while offset + 16 <= frame.len() {
            let nlmsg_len =
                u32::from_ne_bytes(frame[offset..offset + 4].try_into().unwrap()) as usize;
            let nlmsg_type = u16::from_ne_bytes(frame[offset + 4..offset + 6].try_into().unwrap());
            let nlmsg_flags = u16::from_ne_bytes(frame[offset + 6..offset + 8].try_into().unwrap());
            let nlmsg_seq = u32::from_ne_bytes(frame[offset + 8..offset + 12].try_into().unwrap());
            if nlmsg_len < 16 || offset + nlmsg_len > frame.len() {
                return Err(Error::Invalid("malformed netlink message length".into()));
            }
            let body = &frame[offset + 16..offset + nlmsg_len];
            offset += align4(nlmsg_len);
            if nlmsg_seq != expected_seq {
                continue;
            }
            if (nlmsg_flags & libc::NLM_F_DUMP_INTR as u16) != 0 {
                return Err(Error::Invalid("WireGuard netlink dump interrupted".into()));
            }
            if nlmsg_type == libc::NLMSG_ERROR as u16 {
                if body.len() < 4 {
                    return Err(Error::Invalid("truncated netlink error".into()));
                }
                let code = i32::from_ne_bytes(body[0..4].try_into().unwrap());
                if code == 0 {
                    return Err(Error::Invalid(
                        "unexpected ACK frame inside WireGuard dump".into(),
                    ));
                }
                let errno = -code;
                if errno == libc::ENOENT || errno == libc::ENODEV {
                    return Ok(DumpFrameOutcome::Missing);
                }
                return Err(std::io::Error::from_raw_os_error(errno).into());
            }
            if nlmsg_type == libc::NLMSG_DONE as u16 {
                // Linux `wireguard.h` / netlink dump completion carries a signed
                // status word in `NLMSG_DONE`. Reject negative completion codes.
                if body.len() >= 4 {
                    let status = i32::from_ne_bytes(body[0..4].try_into().unwrap());
                    if status < 0 {
                        let errno = -status;
                        if errno == libc::ENOENT || errno == libc::ENODEV {
                            return Ok(DumpFrameOutcome::Missing);
                        }
                        return Err(std::io::Error::from_raw_os_error(errno).into());
                    }
                }
                return Ok(DumpFrameOutcome::Done);
            }
            if body.len() < 4 {
                return Err(Error::Invalid("truncated genl dump header".into()));
            }
            self.merge_device_attrs(&body[4..])?;
        }
        if offset < frame.len() {
            return Err(Error::Invalid("trailing truncated netlink header".into()));
        }
        Ok(DumpFrameOutcome::Continue)
    }

    pub(crate) fn merge_device_attrs(&mut self, attrs: &[u8]) -> Result<()> {
        for (attr_type, value) in parse_nlas(attrs)? {
            if attr_type != WGDEVICE_A_PEERS {
                continue;
            }
            for (_, peer_attrs) in parse_nlas(value)? {
                let mut pubkey: Option<[u8; 32]> = None;
                let mut last_handshake_sec: Option<u64> = None;
                let mut current_endpoint: Option<SocketAddr> = None;
                for (peer_attr, peer_val) in parse_nlas(peer_attrs)? {
                    match peer_attr {
                        WGPEER_A_PUBLIC_KEY => {
                            if peer_val.len() != 32 {
                                return Err(Error::Invalid(
                                    "malformed WireGuard peer public key".into(),
                                ));
                            }
                            let mut key = [0u8; 32];
                            key.copy_from_slice(peer_val);
                            pubkey = Some(key);
                        }
                        WGPEER_A_LAST_HANDSHAKE_TIME => {
                            if peer_val.len() < 16 {
                                return Err(Error::Invalid(
                                    "truncated WireGuard handshake timestamp".into(),
                                ));
                            }
                            let tv_sec = i64::from_ne_bytes(peer_val[0..8].try_into().unwrap());
                            last_handshake_sec = Some(tv_sec.max(0) as u64);
                        }
                        WGPEER_A_ENDPOINT => {
                            current_endpoint = parse_sockaddr(peer_val);
                        }
                        // Explicitly discard WGPEER_A_PRESHARED_KEY and all other attrs.
                        _ => {}
                    }
                }

                // Multi-frame continuation fragments for an existing peer repeat
                // `WGPEER_A_PUBLIC_KEY` with only remaining `ALLOWEDIPS`. Merge
                // into the existing peer entry instead of duplicating it as zero.
                if let Some(key) = pubkey
                    && let Some((_, existing)) = self
                        .peers
                        .iter_mut()
                        .find(|(k, _)| k.as_ref() == Some(&key))
                {
                    if let Some(hs) = last_handshake_sec {
                        existing.last_handshake_sec = hs;
                    }
                    if let Some(ep) = current_endpoint {
                        existing.current_endpoint = Some(ep);
                    }
                    continue;
                }

                // Ignore continuation-only fragments that carry neither a handshake
                // attribute nor an endpoint when we already saw peers.
                if last_handshake_sec.is_none()
                    && current_endpoint.is_none()
                    && !self.peers.is_empty()
                {
                    continue;
                }

                if self.peers.len() >= MAX_PEERS {
                    break;
                }
                self.peers.push((
                    pubkey,
                    WireGuardPeer {
                        last_handshake_sec: last_handshake_sec.unwrap_or(0),
                        current_endpoint,
                    },
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<WireGuardPeer> {
        self.peers.into_iter().map(|(_, peer)| peer).collect()
    }
}

fn build_genl_message(
    nlmsg_type: u16,
    nlmsg_flags: u16,
    seq: u32,
    genl_cmd: u8,
    genl_version: u8,
    attrs: &[u8],
) -> Vec<u8> {
    let total_len = (16 + 4 + attrs.len()) as u32;
    let mut buf = Vec::with_capacity(total_len as usize);
    // nlmsghdr (16 bytes)
    buf.extend_from_slice(&total_len.to_ne_bytes());
    buf.extend_from_slice(&nlmsg_type.to_ne_bytes());
    buf.extend_from_slice(&nlmsg_flags.to_ne_bytes());
    buf.extend_from_slice(&seq.to_ne_bytes());
    buf.extend_from_slice(&0u32.to_ne_bytes());
    // genlmsghdr (4 bytes)
    buf.push(genl_cmd);
    buf.push(genl_version);
    buf.extend_from_slice(&0u16.to_ne_bytes());
    buf.extend_from_slice(attrs);
    buf
}

fn append_nla(buf: &mut Vec<u8>, attr_type: u16, value: &[u8]) {
    let nla_len = (4 + value.len()) as u16;
    buf.extend_from_slice(&nla_len.to_ne_bytes());
    buf.extend_from_slice(&attr_type.to_ne_bytes());
    buf.extend_from_slice(value);
    let pad = align4(value.len()) - value.len();
    buf.resize(buf.len() + pad, 0);
}

fn send_netlink(fd: i32, packet: &[u8]) -> Result<()> {
    let mut kernel: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    kernel.nl_family = libc::AF_NETLINK as u16;
    // SAFETY: Valid bound netlink socket and valid buffer/address pointers.
    let sent = unsafe {
        libc::sendto(
            fd,
            packet.as_ptr().cast(),
            packet.len(),
            0,
            (&kernel as *const libc::sockaddr_nl).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if sent < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if sent as usize != packet.len() {
        return Err(Error::Invalid("truncated netlink send".into()));
    }
    Ok(())
}

fn align4(len: usize) -> usize {
    (len + 3) & !3
}

/// Strictly parses a sequence of Netlink attributes, returning `Err` on any
/// truncated header, zero/undersized length, or out-of-bounds payload length.
fn parse_nlas(mut bytes: &[u8]) -> Result<Vec<(u16, &[u8])>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        if bytes.len() < 4 {
            return Err(Error::Invalid("truncated netlink attribute header".into()));
        }
        let nla_len = u16::from_ne_bytes([bytes[0], bytes[1]]) as usize;
        let nla_type = u16::from_ne_bytes([bytes[2], bytes[3]]) & NLA_TYPE_MASK;
        if nla_len < 4 || nla_len > bytes.len() {
            return Err(Error::Invalid("malformed netlink attribute length".into()));
        }
        let payload = &bytes[4..nla_len];
        out.push((nla_type, payload));
        let step = align4(nla_len);
        if step >= bytes.len() {
            break;
        }
        bytes = &bytes[step..];
    }
    Ok(out)
}

pub(crate) fn parse_genl_family_id(attrs: &[u8]) -> Result<Option<u16>> {
    for (attr_type, value) in parse_nlas(attrs)? {
        if attr_type == CTRL_ATTR_FAMILY_ID && value.len() == 2 {
            return Ok(Some(u16::from_ne_bytes([value[0], value[1]])));
        }
    }
    Ok(None)
}

fn parse_sockaddr(bytes: &[u8]) -> Option<SocketAddr> {
    if bytes.len() < 2 {
        return None;
    }
    let family = u16::from_ne_bytes([bytes[0], bytes[1]]) as i32;
    if family == libc::AF_INET && bytes.len() >= 16 {
        let port = u16::from_be_bytes([bytes[2], bytes[3]]);
        let ip = Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]);
        return Some(SocketAddr::new(IpAddr::V4(ip), port));
    }
    if family == libc::AF_INET6 && bytes.len() >= 28 {
        let port = u16::from_be_bytes([bytes[2], bytes[3]]);
        let octets: [u8; 16] = bytes[8..24].try_into().ok()?;
        let ip = Ipv6Addr::from(octets);
        return Some(SocketAddr::new(IpAddr::V6(ip), port));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const NLA_F_NESTED: u16 = 1 << 15;

    fn pack_nested(attr_type: u16, inner: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        append_nla(&mut out, attr_type | NLA_F_NESTED, inner);
        out
    }

    fn nlmsg(nlmsg_type: u16, flags: u16, seq: u32, body: &[u8]) -> Vec<u8> {
        let len = (16 + body.len()) as u32;
        let mut out = Vec::with_capacity(align4(len as usize));
        out.extend_from_slice(&len.to_ne_bytes());
        out.extend_from_slice(&nlmsg_type.to_ne_bytes());
        out.extend_from_slice(&flags.to_ne_bytes());
        out.extend_from_slice(&seq.to_ne_bytes());
        out.extend_from_slice(&0u32.to_ne_bytes());
        out.extend_from_slice(body);
        out.resize(align4(out.len()), 0);
        out
    }

    fn genl_dump_msg(flags: u16, seq: u32, attrs: &[u8]) -> Vec<u8> {
        let mut body = vec![WG_CMD_GET_DEVICE, WG_GENL_VERSION, 0, 0];
        body.extend_from_slice(attrs);
        nlmsg(37, flags, seq, &body)
    }

    #[test]
    fn parses_genl_family_id_and_rejects_malformed_attrs() {
        let mut attrs = Vec::new();
        append_nla(&mut attrs, CTRL_ATTR_FAMILY_NAME, WG_GENL_NAME);
        append_nla(&mut attrs, CTRL_ATTR_FAMILY_ID, &37u16.to_ne_bytes());
        assert_eq!(parse_genl_family_id(&attrs).unwrap(), Some(37));
        assert_eq!(parse_genl_family_id(&[]).unwrap(), None);
        assert!(parse_genl_family_id(&[0xff, 0xff, 0x01, 0x00]).is_err());
    }

    #[test]
    fn parses_ipv4_ipv6_endpoints_handshakes_and_merges_continuation_fragments() {
        let key1 = [0x11u8; 32];
        let key2 = [0x22u8; 32];

        // Frame 1: Peer 1 (IPv4 + handshake + secret noise) + Peer 2 (IPv6 + zero handshake).
        let mut peer1 = Vec::new();
        append_nla(&mut peer1, WGPEER_A_PUBLIC_KEY, &key1);
        append_nla(&mut peer1, 2 /* WGPEER_A_PRESHARED_KEY */, &[0xAA; 32]);
        let mut ts = Vec::new();
        ts.extend_from_slice(&1_798_681_234i64.to_ne_bytes());
        ts.extend_from_slice(&500_000i64.to_ne_bytes());
        append_nla(&mut peer1, WGPEER_A_LAST_HANDSHAKE_TIME, &ts);
        let mut sa4 = [0u8; 16];
        sa4[0..2].copy_from_slice(&(libc::AF_INET as u16).to_ne_bytes());
        sa4[2..4].copy_from_slice(&51820u16.to_be_bytes());
        sa4[4..8].copy_from_slice(&[203, 0, 113, 42]);
        append_nla(&mut peer1, WGPEER_A_ENDPOINT, &sa4);

        let mut peer2 = Vec::new();
        append_nla(&mut peer2, WGPEER_A_PUBLIC_KEY, &key2);
        append_nla(&mut peer2, WGPEER_A_LAST_HANDSHAKE_TIME, &[0u8; 16]);
        let mut sa6 = [0u8; 28];
        sa6[0..2].copy_from_slice(&(libc::AF_INET6 as u16).to_ne_bytes());
        sa6[2..4].copy_from_slice(&51820u16.to_be_bytes());
        sa6[8..24].copy_from_slice(&Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 9).octets());
        append_nla(&mut peer2, WGPEER_A_ENDPOINT, &sa6);

        let mut peers_list = Vec::new();
        peers_list.extend(pack_nested(0, &peer1));
        peers_list.extend(pack_nested(1, &peer2));

        let mut device1 = Vec::new();
        append_nla(
            &mut device1,
            3, /* WGDEVICE_A_PRIVATE_KEY */
            &[0xBB; 32],
        );
        append_nla(&mut device1, WGDEVICE_A_IFNAME, b"wg-sw\0");
        device1.extend(pack_nested(WGDEVICE_A_PEERS, &peers_list));

        // Frame 2: Continuation fragment for peer 1 carrying ONLY pubkey + allowedips.
        let mut peer1_cont = Vec::new();
        append_nla(&mut peer1_cont, WGPEER_A_PUBLIC_KEY, &key1);
        append_nla(&mut peer1_cont, 9 /* WGPEER_A_ALLOWEDIPS */, &[]);
        let mut device2 = Vec::new();
        device2.extend(pack_nested(WGDEVICE_A_PEERS, &pack_nested(0, &peer1_cont)));

        let mut acc = DumpAccumulator::default();
        assert_eq!(
            acc.process_frame(&genl_dump_msg(libc::NLM_F_MULTI as u16, 2, &device1), 2)
                .unwrap(),
            DumpFrameOutcome::Continue
        );
        assert_eq!(
            acc.process_frame(&genl_dump_msg(libc::NLM_F_MULTI as u16, 2, &device2), 2)
                .unwrap(),
            DumpFrameOutcome::Continue
        );
        assert_eq!(
            acc.process_frame(
                &nlmsg(
                    libc::NLMSG_DONE as u16,
                    libc::NLM_F_MULTI as u16,
                    2,
                    &0i32.to_ne_bytes()
                ),
                2
            )
            .unwrap(),
            DumpFrameOutcome::Done
        );

        let parsed = acc.finish();
        assert_eq!(parsed.len(), 2, "continuation must not duplicate peer");
        assert_eq!(parsed[0].last_handshake_sec, 1_798_681_234);
        assert_eq!(
            parsed[0].current_endpoint,
            Some("203.0.113.42:51820".parse().unwrap())
        );
        assert_eq!(parsed[1].last_handshake_sec, 0);
        assert_eq!(
            parsed[1].current_endpoint,
            Some("[2001:db8::9]:51820".parse().unwrap())
        );
    }

    #[test]
    fn rejects_failed_done_interrupted_dump_unexpected_ack_and_malformed_attrs() {
        // 1. NLMSG_DONE(-EIO) fails.
        let mut acc = DumpAccumulator::default();
        let done_err = nlmsg(
            libc::NLMSG_DONE as u16,
            libc::NLM_F_MULTI as u16,
            2,
            &(-libc::EIO).to_ne_bytes(),
        );
        assert!(acc.process_frame(&done_err, 2).is_err());

        // 2. Data followed by NLMSG_DONE(-EIO) fails and discards partial data.
        let mut acc = DumpAccumulator::default();
        let mut valid_dev = Vec::new();
        append_nla(&mut valid_dev, WGDEVICE_A_IFNAME, b"wg-sw\0");
        let mut combined = genl_dump_msg(libc::NLM_F_MULTI as u16, 2, &valid_dev);
        combined.extend_from_slice(&done_err);
        assert!(acc.process_frame(&combined, 2).is_err());

        // 3. NLM_F_DUMP_INTR on data or completion fails.
        let mut acc = DumpAccumulator::default();
        let intr_data = genl_dump_msg(
            (libc::NLM_F_MULTI | libc::NLM_F_DUMP_INTR) as u16,
            2,
            &valid_dev,
        );
        assert!(acc.process_frame(&intr_data, 2).is_err());
        let mut acc = DumpAccumulator::default();
        let intr_done = nlmsg(
            libc::NLMSG_DONE as u16,
            (libc::NLM_F_MULTI | libc::NLM_F_DUMP_INTR) as u16,
            2,
            &0i32.to_ne_bytes(),
        );
        assert!(acc.process_frame(&intr_done, 2).is_err());

        // 4. Unexpected NLMSG_ERROR(0) ACK during dump fails instead of returning empty.
        let mut acc = DumpAccumulator::default();
        let ack = nlmsg(libc::NLMSG_ERROR as u16, 0, 2, &0i32.to_ne_bytes());
        assert!(acc.process_frame(&ack, 2).is_err());

        // 5. Malformed nested attributes fail instead of silently producing zero handshakes.
        let mut acc = DumpAccumulator::default();
        assert!(acc.merge_device_attrs(&[0xff, 0xff, 0x08, 0x00]).is_err());
        assert!(acc.merge_device_attrs(&[0x00, 0x00, 0x08, 0x00]).is_err());
        assert_eq!(parse_sockaddr(&[0x02, 0x00, 0x00]), None);
    }
}
