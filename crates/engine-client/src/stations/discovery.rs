//! Avahi owns multicast. Dropping the publisher withdraws this service.
//! A missing daemon leaves saved addresses usable.
use super::{Station, valid_address, wire::valid_name};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::process::Child;
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};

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

#[derive(Default)]
pub(super) struct Discovery {
    browser: Option<Helper>,
    publisher: Option<Helper>,
    line: Vec<u8>,
    found: BTreeMap<(String, String), Station>,
}

impl Discovery {
    pub fn open(local: &Station) -> Self {
        let port = local.address.port().to_string();
        Self {
            browser: spawn("avahi-browse", &["-prk", "-d", "local", SERVICE], true).ok(),
            publisher: spawn(
                "avahi-publish-service",
                &[&local.name, SERVICE, &port],
                false,
            )
            .ok(),
            ..Self::default()
        }
    }

    pub fn read(&mut self, local: &Station) -> bool {
        let (Some(browser), Some(publisher)) = (&mut self.browser, &mut self.publisher) else {
            return false;
        };
        if !matches!(publisher.0.try_wait(), Ok(None)) {
            return false;
        }
        let Some(out) = &mut browser.0.stdout else {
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

    pub fn stations(&self) -> impl Iterator<Item = &Station> {
        self.found.values()
    }
}

fn parse(found: &mut BTreeMap<(String, String), Station>, line: &str, local: &Station) {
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
    } else if *event == "="
        && let [_, ip, port, ..] = rest
        && let Ok(address) = format!("{ip}:{port}").parse()
        && valid_address(address, false)
        && (found.len() < 32 || found.contains_key(&key))
    {
        found.insert(
            key,
            Station {
                name: name.to_string(),
                address,
            },
        );
    }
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
