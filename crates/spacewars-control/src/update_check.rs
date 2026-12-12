//! Read download progress and request recovery through the device service.
//! These operations never request an install or change its policy.
use crate::device_time::STATUS_SOCKET;
use crate::network::{NETWORK_SOCKET, exchange};
use serde_json::{Value, json};
use std::{io, path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Status,
    Check,
    ResumeProfiles(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    WaitingForNetwork,
    PartialOffline,
    WaitingForTime,
    Checking,
    Downloading,
    Verifying,
    Ready,
    NetworkRefused,
    Suspended,
    ProfilesChanged(u64),
    Failed,
    Unavailable,
}

impl Request {
    pub async fn send(self) -> io::Result<State> {
        self.send_to(Path::new(STATUS_SOCKET), Path::new(NETWORK_SOCKET), 0)
            .await
    }

    async fn send_to(self, status: &Path, network: &Path, uid: u32) -> io::Result<State> {
        let timeout = Duration::from_secs(4);
        match self {
            Self::Status => {}
            Self::Check => {
                let reply = exchange(
                    status,
                    uid,
                    json!({"schema":1,"command":"check-updates"}),
                    timeout,
                )
                .await?;
                if reply["schema"] != 1
                    || !reply["received_ms"].is_u64()
                    || !reply["coalesced"].is_boolean()
                {
                    return Err(io::Error::other("update check refused"));
                }
                return Ok(State::Checking);
            }
            Self::ResumeProfiles(generation) => {
                let reply = exchange(
                    network,
                    uid,
                    json!({"schema":1,"command":"resume","generation":generation}),
                    Duration::from_secs(35),
                )
                .await?;
                let cleared =
                    |value: &Value, name: &str| value.get(name).is_some_and(Value::is_null);
                if reply["schema"] != 1
                    || !cleared(&reply, "error")
                    || !cleared(&reply["status"], "suspended")
                    || !cleared(&reply["status"], "pending")
                {
                    return Err(io::Error::other("network control still suspended"));
                }
            }
        }
        let reply = exchange(status, uid, json!({"schema":1,"command":"status"}), timeout).await?;
        Ok(state(&reply))
    }
}

fn state(reply: &Value) -> State {
    let update = &reply["update"];
    if reply["schema"] != 1
        || reply["service_healthy"] != true
        || !update["manual_pending"].is_boolean()
    {
        return State::Unavailable;
    }
    if update["manual_pending"] == true {
        return State::Checking;
    }
    match update["phase"].as_str() {
        Some("waiting-for-network") if update["reason"] == "partial-offline" => {
            State::PartialOffline
        }
        Some("waiting-for-network") => State::WaitingForNetwork,
        Some("waiting-for-time") => State::WaitingForTime,
        Some("preparing" | "checking" | "starting" | "stopping") => State::Checking,
        Some("downloading") => State::Downloading,
        Some("verifying") => State::Verifying,
        Some("ready") => State::Ready,
        Some("idle") => match update["reason"].as_str() {
            Some("network-suspended") => update["resume_generation"]
                .as_u64()
                .map_or(State::Suspended, State::ProfilesChanged),
            Some("network-unavailable") => State::NetworkRefused,
            Some("time-unavailable") => State::WaitingForTime,
            Some(_) => State::Failed,
            None => match update["schedule"]["completion"].as_str() {
                Some("no-candidate" | "ineligible") | None => State::Idle,
                _ => State::Failed,
            },
        },
        _ => State::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    fn status(update: Value) -> Value {
        json!({"schema":1, "service_healthy":true, "update":update})
    }

    #[test]
    fn only_a_healthy_suspended_service_can_offer_a_profile_resume() {
        let mut reply =
            status(json!({"phase":"idle","reason":"network-suspended","manual_pending":false}));
        assert_eq!(state(&reply), State::Suspended);
        reply["update"]["resume_generation"] = json!(42);
        assert_eq!(state(&reply), State::ProfilesChanged(42));
        reply["update"]["phase"] = json!("downloading");
        assert_eq!(state(&reply), State::Downloading);
        reply["update"]["phase"] = json!("idle");
        reply["service_healthy"] = json!(false);
        assert_eq!(state(&reply), State::Unavailable);
    }

    #[test]
    fn resume_sends_the_displayed_generation_and_reads_back_without_requesting_a_check() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("device.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            for (request, reply) in [
                (
                    json!({"schema":1,"command":"resume","generation":41}),
                    json!({"schema":1,"error":"rejected"}),
                ),
                (
                    json!({"schema":1,"command":"resume","generation":42}),
                    json!({"schema":1,"error":null,"status":{"pending":null,"suspended":null}}),
                ),
                (
                    json!({"schema":1,"command":"status"}),
                    status(json!({"phase":"waiting-for-network","manual_pending":false})),
                ),
                (
                    json!({"schema":1,"command":"check-updates"}),
                    json!({"schema":1,"received_ms":20,"coalesced":false}),
                ),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), request);
                writeln!(stream, "{reply}").unwrap();
            }
        });
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let send =
            |request: Request| futures_lite::future::block_on(request.send_to(&path, &path, uid));
        assert!(send(Request::ResumeProfiles(41)).is_err());
        assert_eq!(
            send(Request::ResumeProfiles(42)).unwrap(),
            State::WaitingForNetwork
        );
        assert_eq!(send(Request::Check).unwrap(), State::Checking);
        server.join().unwrap();
    }
}
