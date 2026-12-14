//! Optional Avahi mDNS advertisement and LAN browsing for `_spacewars-trainer._tcp`.
//! Missing `avahi-publish-service` / `avahi-browse` tools degrade gracefully to
//! manual or saved host addresses without failing server startup.

use super::wire::{MDNS_SERVICE, valid_host_label};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    net::IpAddr,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredTrainer {
    pub name: String,
    pub host: String,
    pub address: String,
    pub port: u16,
}

impl DiscoveredTrainer {
    pub fn socket_addr(&self) -> String {
        if self.address.contains(':') {
            format!("[{}]:{}", self.address, self.port)
        } else {
            format!("{}:{}", self.address, self.port)
        }
    }
}

/// Returns a short display label derived from this host's Linux hostname.
pub fn default_host_name() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(raw) = std::fs::read_to_string("/etc/hostname") {
        let short = raw.trim().split('.').next().unwrap_or("").trim();
        if valid_host_label(short) {
            return short.to_string();
        }
    }
    if let Ok(raw) = std::env::var("HOSTNAME") {
        let short = raw.trim().split('.').next().unwrap_or("").trim();
        if valid_host_label(short) {
            return short.to_string();
        }
    }
    "trainer".to_string()
}

/// Keeps an `avahi-publish-service` child alive until dropped.
pub struct MdnsPublisher {
    child: Child,
}

impl MdnsPublisher {
    pub fn start(name: &str, port: u16) -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            if !valid_host_label(name) || port == 0 {
                return None;
            }
            let port_str = port.to_string();
            let child = Command::new("avahi-publish-service")
                .args([name, MDNS_SERVICE, &port_str])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            Some(Self { child })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (name, port);
            None
        }
    }
}

impl Drop for MdnsPublisher {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Background LAN browser for `_spacewars-trainer._tcp` via `avahi-browse`.
pub struct MdnsBrowser {
    stop: Arc<AtomicBool>,
    found: Arc<Mutex<BTreeMap<String, DiscoveredTrainer>>>,
    child_pid: Arc<Mutex<Option<Child>>>,
    thread: Option<JoinHandle<()>>,
}

impl MdnsBrowser {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let found = Arc::new(Mutex::new(BTreeMap::new()));
        let child_pid: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        #[cfg(target_os = "linux")]
        let thread = {
            let stop_flag = Arc::clone(&stop);
            let found_map = Arc::clone(&found);
            let child_slot = Arc::clone(&child_pid);
            thread::Builder::new()
                .name("trainer-mdns-browse".into())
                .spawn(move || browse_loop(stop_flag, found_map, child_slot))
                .ok()
        };
        #[cfg(not(target_os = "linux"))]
        let thread = None;
        Self {
            stop,
            found,
            child_pid,
            thread,
        }
    }

    pub fn snapshot(&self) -> Vec<DiscoveredTrainer> {
        let mut list: Vec<DiscoveredTrainer> =
            self.found.lock().unwrap().values().cloned().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.address.cmp(&b.address)));
        list
    }
}

impl Drop for MdnsBrowser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child_pid.lock()
            && let Some(child) = guard.as_mut()
        {
            let _ = child.kill();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn browse_loop(
    stop: Arc<AtomicBool>,
    found: Arc<Mutex<BTreeMap<String, DiscoveredTrainer>>>,
    child_slot: Arc<Mutex<Option<Child>>>,
) {
    while !stop.load(Ordering::Relaxed) {
        let Ok(mut child) = Command::new("avahi-browse")
            .args(["-pr", "-d", "local", MDNS_SERVICE])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            // Avahi tools unavailable; stay quiet and let manual/saved hosts work.
            return;
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return;
        };
        *child_slot.lock().unwrap() = Some(child);
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let Ok(line) = line else { break };
            apply_avahi_line(&line, &mut found.lock().unwrap());
        }
        if let Some(mut child) = child_slot.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // Back off before restarting if avahi-daemon restarted.
        for _ in 0..30 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Parses one parsable (`-pr`) line from `avahi-browse`.
fn apply_avahi_line(line: &str, found: &mut BTreeMap<String, DiscoveredTrainer>) {
    let fields: Vec<&str> = line.split(';').collect();
    if fields.len() < 6 {
        return;
    }
    let event = fields[0];
    let proto = fields[2];
    if proto != "IPv4" {
        return;
    }
    let service = fields[4];
    if service != MDNS_SERVICE {
        return;
    }
    let name = unescape_avahi(fields[3]);
    let key = format!("{}|{}", fields[1], name);
    match event {
        "-" => {
            found.remove(&key);
        }
        "=" if fields.len() >= 9 => {
            let host = fields[6].trim().to_string();
            let ip_str = fields[7].trim();
            let Ok(ip) = ip_str.parse::<IpAddr>() else {
                return;
            };
            if ip.is_unspecified() {
                return;
            }
            let Ok(port) = fields[8].trim().parse::<u16>() else {
                return;
            };
            if port == 0 {
                return;
            }
            // Avahi can briefly emit an unscoped IPv6 link-local address (`fe80::/10`)
            // even on an `IPv4` browse record before the IPv4 record arrives; bare
            // link-local IPv6 fails `TcpStream::connect` without `%iface`, so fall back
            // to the mDNS hostname (e.g. `garden.local`) and prefer IPv4 once resolved.
            let is_link_local_v6 = matches!(
                ip,
                IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80
            );
            let address = if is_link_local_v6 {
                if found
                    .get(&key)
                    .is_some_and(|e| e.address.parse::<std::net::Ipv4Addr>().is_ok())
                {
                    return;
                }
                if host.is_empty() {
                    return;
                }
                host.clone()
            } else {
                ip.to_string()
            };
            let display = if valid_host_label(&name) {
                name
            } else {
                host.split('.').next().unwrap_or("trainer").to_string()
            };
            found.insert(
                key,
                DiscoveredTrainer {
                    name: display,
                    host,
                    address,
                    port,
                },
            );
        }
        _ => {}
    }
}

/// Decodes Avahi's `\DDD` decimal byte escapes (for example `\032` for space).
fn unescape_avahi(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let slice = &bytes[i + 1..i + 4];
            if slice.iter().all(|b| b.is_ascii_digit())
                && let Ok(text) = std::str::from_utf8(slice)
                && let Ok(val) = text.parse::<u8>()
            {
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_avahi_resolved_and_removed_lines() {
        let mut map = BTreeMap::new();
        apply_avahi_line(
            "=;eth0;IPv4;framework\\032box;_spacewars-trainer._tcp;local;framework.local;192.168.1.42;7878;",
            &mut map,
        );
        assert_eq!(map.len(), 1);
        let item = map.values().next().unwrap();
        assert_eq!(item.name, "framework box");
        assert_eq!(item.host, "framework.local");
        assert_eq!(item.socket_addr(), "192.168.1.42:7878");

        apply_avahi_line(
            "-;eth0;IPv4;framework\\032box;_spacewars-trainer._tcp;local",
            &mut map,
        );
        assert!(map.is_empty());

        // Unscoped IPv6 link-local on an IPv4 record falls back to hostname, then upgrades to IPv4.
        apply_avahi_line(
            "=;eth0;IPv4;garden;_spacewars-trainer._tcp;local;garden.local;fe80::9858:ec51:2b8a:ff2e;7878;",
            &mut map,
        );
        assert_eq!(
            map.values().next().unwrap().socket_addr(),
            "garden.local:7878"
        );
        apply_avahi_line(
            "=;eth0;IPv4;garden;_spacewars-trainer._tcp;local;garden.local;192.168.1.129;7878;",
            &mut map,
        );
        assert_eq!(
            map.values().next().unwrap().socket_addr(),
            "192.168.1.129:7878"
        );
    }
}
