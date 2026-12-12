//! Avahi owns multicast. Dropping the publisher withdraws this service.
//! A missing daemon leaves saved addresses usable.
use super::{Address, Station, valid_address, wire::valid_name};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::process::Child;
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SERVICE: &str = "_spacewars._tcp";

struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
fn spawn(program: &str, args: &[&str], browse: bool) -> io::Result<Helper> {
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::libc;
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(if browse {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let parent = std::process::id();
    // SAFETY: only async-signal-safe system calls between fork and exec.
    // A killed client must not leave a service advertised indefinitely.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
                || libc::getppid() as u32 != parent
            {
                return Err(io::Error::from_raw_os_error(libc::ECHILD));
            }
            Ok(())
        });
    }
    let child = Helper(command.spawn()?);
    if let Some(out) = &child.0.stdout {
        fcntl(out, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    }
    Ok(child)
}

#[cfg(not(target_os = "linux"))]
fn spawn(_: &str, _: &[&str], _: bool) -> io::Result<Helper> {
    Err(io::ErrorKind::Unsupported.into())
}

type Key = (String, String);

enum Entry {
    Ready(Station),
    Lookup {
        host: String,
        port: u16,
    },
    Resolving {
        host: String,
        port: u16,
        started: Instant,
        child: Helper,
    },
}

pub(super) struct Discovery {
    next_lookup: Instant,
    retry_at: Instant,
    browser: Option<Helper>,
    publisher: Option<Helper>,
    line: Vec<u8>,
    found: BTreeMap<Key, Entry>,
}

impl Discovery {
    pub fn open(local: &Station) -> Self {
        Self {
            next_lookup: Instant::now(),
            browser: Self::browse(),
            publisher: Self::publish(local),
            line: Vec::new(),
            found: BTreeMap::new(),
            retry_at: Instant::now() + Duration::from_secs(4),
        }
    }

    fn browse() -> Option<Helper> {
        // The kiosk builds Avahi without its optional service type database,
        // so avahi-browse has no -k switch. Our private type needs no lookup.
        spawn("avahi-browse", &["-pr", "-d", "local", SERVICE], true).ok()
    }

    fn publish(local: &Station) -> Option<Helper> {
        let port = local.address.port().to_string();
        spawn(
            "avahi-publish-service",
            &[&local.name, SERVICE, &port],
            false,
        )
        .ok()
    }

    pub fn read(&mut self, local: &Station) -> bool {
        if let Some(publisher) = &mut self.publisher
            && !matches!(publisher.0.try_wait(), Ok(None))
        {
            self.publisher = None;
        }
        if !self.read_browser(local) {
            self.browser = None;
            self.found.clear();
        }
        self.resolve();
        // A service announcement can arrive without a resolved address.
        // Ask Avahi for a fresh snapshot on an empty list, without dropping
        // the advertisement other stations are using. Bound retries if the
        // daemon or its tools are unavailable.
        let now = Instant::now();
        if now >= self.retry_at {
            if self.found.is_empty() {
                self.line.clear();
                self.browser = Self::browse();
            }
            if self.publisher.is_none() {
                self.publisher = Self::publish(local);
            }
            self.retry_at = now + Duration::from_secs(30);
        }
        self.browser.is_some() && self.publisher.is_some()
    }

    fn read_browser(&mut self, local: &Station) -> bool {
        let Some(out) = self
            .browser
            .as_mut()
            .and_then(|browser| browser.0.stdout.as_mut())
        else {
            return false;
        };
        let mut buf = [0; 4096];
        let n = match out.read(&mut buf) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(e) => return e.kind() == io::ErrorKind::WouldBlock,
        };
        for &byte in &buf[..n] {
            if byte == b'\n' {
                if self.line.len() < 1024
                    && let Ok(line) = std::str::from_utf8(&self.line)
                {
                    parse(&mut self.found, line, local);
                }
                self.line.clear();
            } else if self.line.len() < 1024 {
                self.line.push(byte);
            }
        }
        true
    }

    // The protocol column is the multicast transport. The resolved host
    // address can still be IPv6. Ask the same daemon for an IPv4 address
    // without blocking the session worker or opening another listener.
    fn resolve(&mut self) {
        let now = Instant::now();
        self.found.retain(|(_, name), entry| {
            let Entry::Resolving {
                host,
                port,
                started,
                child,
            } = entry
            else {
                return true;
            };
            match child.0.try_wait() {
                Ok(None) => return now.duration_since(*started) < Duration::from_secs(5),
                Ok(Some(status)) if status.success() => {}
                _ => return false,
            }
            let Some(out) = child.0.stdout.as_mut() else {
                return false;
            };
            let mut line = String::new();
            if out.take(513).read_to_string(&mut line).is_err() {
                return false;
            }
            let Some(address) = resolved(&line, host, *port) else {
                return false;
            };
            *entry = Entry::Ready(Station {
                name: name.clone(),
                address,
            });
            true
        });
        // Bound both the number of helpers and the rate at which untrusted
        // advertisements can start them. Withdrawal drops the helper too.
        if now < self.next_lookup
            || self
                .found
                .values()
                .any(|e| matches!(e, Entry::Resolving { .. }))
        {
            return;
        }
        if let Some(entry) = self
            .found
            .values_mut()
            .find(|e| matches!(e, Entry::Lookup { .. }))
            && let Entry::Lookup { host, port } = entry
        {
            self.next_lookup = now + Duration::from_millis(250);
            if let Ok(child) = spawn("avahi-resolve-host-name", &["-4", host], true) {
                *entry = Entry::Resolving {
                    host: std::mem::take(host),
                    port: *port,
                    started: now,
                    child,
                };
            } else {
                self.next_lookup = now + Duration::from_secs(30);
            }
        }
    }

    pub fn stations(&self) -> impl Iterator<Item = &Station> {
        self.found.values().filter_map(|entry| match entry {
            Entry::Ready(station) => Some(station),
            _ => None,
        })
    }
}

fn resolved(line: &str, host: &str, port: u16) -> Option<Address> {
    let mut fields = line.split_whitespace();
    if line.len() > 512 || !fields.next()?.eq_ignore_ascii_case(host) {
        return None;
    }
    let ip = fields.next()?.parse::<Ipv4Addr>().ok()?;
    let address = Address::new(ip, port);
    (fields.next().is_none() && valid_address(address, false)).then_some(address)
}

fn parse(found: &mut BTreeMap<Key, Entry>, line: &str, local: &Station) {
    let fields: Vec<_> = line.split(';').collect();
    let [event, interface, "IPv4", name, SERVICE, "local", rest @ ..] = fields.as_slice() else {
        return;
    };
    if !valid_name(name) || *name == local.name || interface.len() > 32 {
        return;
    }
    let key = (interface.to_string(), name.to_string());
    if *event == "-" {
        found.remove(&key);
        return;
    }
    let [host, ip, port, ..] = rest else { return };
    let Ok(port) = port.parse::<u16>() else {
        return;
    };
    if *event != "=" || port < 1024 || (found.len() >= 32 && !found.contains_key(&key)) {
        return;
    }
    let entry = match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            let address = Address::new(ip, port);
            if !valid_address(address, false) {
                return;
            }
            Entry::Ready(Station {
                name: name.to_string(),
                address,
            })
        }
        Ok(IpAddr::V6(_)) if host.strip_suffix(".local").is_some_and(valid_name) => Entry::Lookup {
            host: host.to_string(),
            port,
        },
        _ => return,
    };
    found.insert(key, entry);
}

#[cfg(test)]
#[test]
fn only_resolved_local_stations_survive_until_withdrawal() {
    let local = Station {
        name: "Here".into(),
        address: "127.0.0.1:43587".parse().unwrap(),
    };
    let mut found = BTreeMap::new();
    let event = "=;wlan0;IPv4;Other;_spacewars._tcp;local;other.local;192.168.10.3;43587;";
    for invalid in [
        event.replace("Other", "Here"),
        event.replace("Other", "bad name"),
        event.replace("192.168.10.3", "224.0.0.1"),
        event.replace("43587", "80"),
        event.replace("=", "+"),
    ] {
        parse(&mut found, &invalid, &local);
        assert!(found.is_empty());
    }
    parse(&mut found, event, &local);
    assert_eq!(found.len(), 1);
    parse(
        &mut found,
        "-;wlan0;IPv4;Other;_spacewars._tcp;local",
        &local,
    );
    assert!(found.is_empty());
}

#[cfg(test)]
#[test]
fn ipv4_service_with_an_ipv6_answer_uses_only_its_own_local_ipv4_result() {
    let local = Station {
        name: "Here".into(),
        address: "127.0.0.1:43587".parse().unwrap(),
    };
    let mut found = BTreeMap::new();
    let line = "=;wlan0;IPv4;Other;_spacewars._tcp;local;other.local;fe80::42;43587;";
    for bad in ["-flag.local", "outside.example", "bad name.local"] {
        parse(&mut found, &line.replace("other.local", bad), &local);
    }
    assert!(found.is_empty());
    parse(&mut found, line, &local);
    let Entry::Lookup { host, port } = found.values().next().unwrap() else {
        panic!()
    };
    assert_eq!(
        resolved("other.local\t192.168.10.3\n", host, *port),
        Some("192.168.10.3:43587".parse().unwrap())
    );
    for wrong in [
        "wrong.local 192.168.10.3",
        "other.local 127.0.0.1",
        "other.local fe80::42",
        "other.local 192.168.10.3 extra",
    ] {
        assert_eq!(resolved(wrong, host, *port), None);
    }
    parse(
        &mut found,
        "-;wlan0;IPv4;Other;_spacewars._tcp;local",
        &local,
    );
    assert!(found.is_empty());
}
