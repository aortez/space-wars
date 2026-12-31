//! Read-only Linux Generic Netlink client for kernel WireGuard (`WG_CMD_GET_DEVICE`).
//!
//! Queries peer latest-handshake timestamps and active kernel endpoints directly
//! from `wireguard.ko` without spawning external binaries or reading secret keys.
use crate::network_wireguard::WireGuardPeer;
use crate::{Error, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;

const WG_GENL_NAME: &[u8] = b"wireguard\0";
const WG_GENL_VERSION: u8 = 1;
const WG_CMD_GET_DEVICE: u8 = 0;

const WGDEVICE_A_IFNAME: u16 = 2;
const WGDEVICE_A_PEERS: u16 = 8;

const WGPEER_A_ENDPOINT: u16 = 4;
const WGPEER_A_LAST_HANDSHAKE_TIME: u16 = 6;

const NLA_TYPE_MASK: u16 = 0x3fff;

const MAX_REPLY_FRAMES: usize = 16;
const MAX_REPLY_BYTES: usize = 64 * 1024;
const SOCKET_TIMEOUT_SECS: libc::time_t = 2;

/// Reads peer handshake timestamps and active endpoints for WireGuard interface
/// `ifname` (e.g. `"wg-sw"`). Returns `Ok(None)` when the kernel WireGuard
/// family or the requested interface is absent.
pub(crate) fn read_peers(ifname: &str) -> Result<Option<Vec<WireGuardPeer>>> {
    if ifname.is_empty() || ifname.len() >= libc::IFNAMSIZ || ifname.bytes().any(|b| b == 0) {
        return Err(Error::Invalid("invalid WireGuard interface name".into()));
    }
    let fd = open_genl_socket()?;
    let Some(family_id) = resolve_family_id(fd.as_raw_fd())? else {
        return Ok(None);
    };
    query_device_peers(fd.as_raw_fd(), family_id, ifname)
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

    let timeout = libc::timeval {
        tv_sec: SOCKET_TIMEOUT_SECS,
        tv_usec: 0,
    };
    for opt in [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO] {
        // SAFETY: Valid fd and `timeval` pointer of matching size.
        let rc = unsafe {
            libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                opt,
                (&timeout as *const libc::timeval).cast(),
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }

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

fn resolve_family_id(fd: i32) -> Result<Option<u16>> {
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
    let frames = recv_netlink_reply(fd, 1)?;
    match frames {
        NetlinkReply::Missing => Ok(None),
        NetlinkReply::Payloads(payloads) => {
            for body in payloads {
                if let Some(id) = parse_genl_family_id(&body) {
                    return Ok(Some(id));
                }
            }
            Ok(None)
        }
    }
}

fn query_device_peers(fd: i32, family_id: u16, ifname: &str) -> Result<Option<Vec<WireGuardPeer>>> {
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
    match recv_netlink_reply(fd, 2)? {
        NetlinkReply::Missing => Ok(None),
        NetlinkReply::Payloads(payloads) => {
            let mut peers = Vec::new();
            for body in payloads {
                peers.extend(parse_wg_device_peers(&body));
            }
            Ok(Some(peers))
        }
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
    buf.extend_from_slice(&0u32.to_ne_bytes()); // pid = 0 (kernel)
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

enum NetlinkReply {
    Missing,
    Payloads(Vec<Vec<u8>>),
}

fn recv_netlink_reply(fd: i32, expected_seq: u32) -> Result<NetlinkReply> {
    let mut payloads = Vec::new();
    let mut total_bytes = 0usize;
    let mut buf = vec![0u8; 16 * 1024];

    for _ in 0..MAX_REPLY_FRAMES {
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
        // Only accept responses originating from the kernel (nl_pid == 0).
        if sender.nl_pid != 0 {
            continue;
        }
        let n = n as usize;
        total_bytes = total_bytes.saturating_add(n);
        if total_bytes > MAX_REPLY_BYTES {
            return Err(Error::Invalid(
                "WireGuard netlink reply exceeded size bound".into(),
            ));
        }

        let mut offset = 0usize;
        let mut finished = false;
        while offset + 16 <= n {
            let nlmsg_len =
                u32::from_ne_bytes(buf[offset..offset + 4].try_into().unwrap()) as usize;
            let nlmsg_type = u16::from_ne_bytes(buf[offset + 4..offset + 6].try_into().unwrap());
            let nlmsg_flags = u16::from_ne_bytes(buf[offset + 6..offset + 8].try_into().unwrap());
            let nlmsg_seq = u32::from_ne_bytes(buf[offset + 8..offset + 12].try_into().unwrap());
            if nlmsg_len < 16 || offset + nlmsg_len > n {
                return Err(Error::Invalid("malformed netlink message length".into()));
            }
            if nlmsg_seq != expected_seq {
                offset += align4(nlmsg_len);
                continue;
            }
            let body = &buf[offset + 16..offset + nlmsg_len];
            if nlmsg_type == libc::NLMSG_ERROR as u16 {
                if body.len() < 4 {
                    return Err(Error::Invalid("truncated netlink error".into()));
                }
                let code = i32::from_ne_bytes(body[0..4].try_into().unwrap());
                if code == 0 {
                    finished = true;
                    break;
                }
                let errno = -code;
                if errno == libc::ENOENT || errno == libc::ENODEV {
                    return Ok(NetlinkReply::Missing);
                }
                return Err(std::io::Error::from_raw_os_error(errno).into());
            }
            if nlmsg_type == libc::NLMSG_DONE as u16 {
                finished = true;
                break;
            }
            // Strip 4-byte genlmsghdr before storing attribute bytes.
            if body.len() >= 4 {
                payloads.push(body[4..].to_vec());
            }
            if (nlmsg_flags & libc::NLM_F_MULTI as u16) == 0 {
                finished = true;
            }
            offset += align4(nlmsg_len);
        }
        if finished {
            return Ok(NetlinkReply::Payloads(payloads));
        }
    }
    Err(Error::Invalid(
        "WireGuard netlink reply exceeded frame bound".into(),
    ))
}

fn align4(len: usize) -> usize {
    (len + 3) & !3
}

struct NlaIter<'a>(&'a [u8]);

impl<'a> Iterator for NlaIter<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.len() < 4 {
            return None;
        }
        let nla_len = u16::from_ne_bytes(self.0[0..2].try_into().ok()?) as usize;
        let nla_type = u16::from_ne_bytes(self.0[2..4].try_into().ok()?) & NLA_TYPE_MASK;
        if nla_len < 4 || nla_len > self.0.len() {
            self.0 = &[];
            return None;
        }
        let payload = &self.0[4..nla_len];
        let step = align4(nla_len).min(self.0.len());
        self.0 = &self.0[step..];
        Some((nla_type, payload))
    }
}

pub(crate) fn parse_genl_family_id(attrs: &[u8]) -> Option<u16> {
    for (attr_type, value) in NlaIter(attrs) {
        if attr_type == CTRL_ATTR_FAMILY_ID && value.len() == 2 {
            return Some(u16::from_ne_bytes([value[0], value[1]]));
        }
    }
    None
}

/// Parses `WG_CMD_GET_DEVICE` attributes into peer snapshots. Secret attributes
/// (`WGDEVICE_A_PRIVATE_KEY`, `WGPEER_A_PRESHARED_KEY`) are explicitly ignored.
pub(crate) fn parse_wg_device_peers(attrs: &[u8]) -> Vec<WireGuardPeer> {
    let mut peers = Vec::new();
    for (attr_type, value) in NlaIter(attrs) {
        if attr_type != WGDEVICE_A_PEERS {
            continue;
        }
        for (_, peer_attrs) in NlaIter(value) {
            if peers.len() >= 32 {
                break;
            }
            let mut last_handshake_sec = 0u64;
            let mut current_endpoint = None;
            for (peer_attr, peer_val) in NlaIter(peer_attrs) {
                match peer_attr {
                    WGPEER_A_LAST_HANDSHAKE_TIME if peer_val.len() >= 16 => {
                        let tv_sec = i64::from_ne_bytes(peer_val[0..8].try_into().unwrap());
                        if tv_sec > 0 {
                            last_handshake_sec = tv_sec as u64;
                        }
                    }
                    WGPEER_A_ENDPOINT => {
                        current_endpoint = parse_sockaddr(peer_val);
                    }
                    // Explicitly ignore WGPEER_A_PRESHARED_KEY and all other attrs.
                    _ => {}
                }
            }
            peers.push(WireGuardPeer {
                last_handshake_sec,
                current_endpoint,
            });
        }
    }
    peers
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

    #[test]
    fn parses_genl_family_id_and_ignores_other_attrs() {
        let mut attrs = Vec::new();
        append_nla(&mut attrs, CTRL_ATTR_FAMILY_NAME, WG_GENL_NAME);
        append_nla(&mut attrs, CTRL_ATTR_FAMILY_ID, &37u16.to_ne_bytes());
        assert_eq!(parse_genl_family_id(&attrs), Some(37));
        assert_eq!(parse_genl_family_id(&[]), None);
    }

    #[test]
    fn parses_ipv4_ipv6_endpoints_and_handshakes_while_ignoring_secrets() {
        // Peer 1: IPv4 endpoint + non-zero handshake + private/preshared noise.
        let mut peer1 = Vec::new();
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

        // Peer 2: IPv6 endpoint + zero handshake.
        let mut peer2 = Vec::new();
        append_nla(&mut peer2, WGPEER_A_LAST_HANDSHAKE_TIME, &[0u8; 16]);
        let mut sa6 = [0u8; 28];
        sa6[0..2].copy_from_slice(&(libc::AF_INET6 as u16).to_ne_bytes());
        sa6[2..4].copy_from_slice(&51820u16.to_be_bytes());
        sa6[8..24].copy_from_slice(&Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 9).octets());
        append_nla(&mut peer2, WGPEER_A_ENDPOINT, &sa6);

        let mut peers_list = Vec::new();
        peers_list.extend(pack_nested(0, &peer1));
        peers_list.extend(pack_nested(1, &peer2));

        let mut device = Vec::new();
        append_nla(
            &mut device,
            3, /* WGDEVICE_A_PRIVATE_KEY */
            &[0xBB; 32],
        );
        append_nla(&mut device, WGDEVICE_A_IFNAME, b"wg-sw\0");
        device.extend(pack_nested(WGDEVICE_A_PEERS, &peers_list));

        let parsed = parse_wg_device_peers(&device);
        assert_eq!(parsed.len(), 2);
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
    fn truncated_or_corrupt_netlink_attributes_never_panic() {
        assert!(parse_wg_device_peers(&[0xff, 0xff, 0x08, 0x00]).is_empty());
        assert!(parse_wg_device_peers(&[0x00, 0x00, 0x08, 0x00]).is_empty());
        assert_eq!(parse_sockaddr(&[0x02, 0x00, 0x00]), None);
    }
}
