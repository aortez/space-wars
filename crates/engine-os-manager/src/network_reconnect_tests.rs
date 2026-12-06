use super::*;

const BOOT: &str = "11111111-2222-3333-4444-555555555555";
const NEXT_BOOT: &str = "66666666-7777-8888-9999-aaaaaaaaaaaa";

fn at(seconds: u64) -> Clock {
    Clock {
        boot_id: BOOT.into(),
        ms: seconds * 1000,
    }
}

fn candidate(path: &str, priority: i32, timestamp: u64) -> Candidate {
    Candidate {
        path: format!("/org/freedesktop/NetworkManager/Settings/{path}"),
        uuid: format!("{path}0000000-0000-0000-0000-000000000000"),
        priority,
        timestamp,
    }
}

fn wifi(state: u32) -> Wifi {
    Wifi {
        device: "/org/freedesktop/NetworkManager/Devices/3".into(),
        state,
        autoconnect: true,
        candidates: vec![candidate("1", 0, 0), candidate("2", 0, 0)],
    }
}

/// Runs one check at `seconds` and returns the candidate it would activate.
fn step(reconnect: &mut Reconnect, seconds: u64, wifi: Option<&Wifi>) -> Option<String> {
    let clock = at(seconds);
    if !reconnect.check(&clock) {
        return None;
    }
    let path = reconnect.due(&clock, wifi).map(|c| c.path.clone());
    if path.is_some() {
        reconnect.attempted(&clock);
    }
    path.map(|path| path.rsplit('/').next().unwrap().into())
}

#[test]
fn waits_a_minute_disconnected_with_a_network_in_range_then_backs_off_to_ten_minutes() {
    let mut reconnect = Reconnect::default();
    let down = wifi(DISCONNECTED);
    let mut attempts = Vec::new();
    for seconds in (0..=2200).step_by(10) {
        if let Some(path) = step(&mut reconnect, seconds, Some(&down)) {
            attempts.push((seconds, path));
        }
    }
    // Retries start two minutes after the first and alternate between networks.
    assert_eq!(
        attempts,
        [
            (60, "1".to_string()),
            (180, "2".into()),
            (420, "1".into()),
            (900, "2".into()),
            (1500, "1".into()),
            (2100, "2".into()),
        ]
    );
    assert_eq!(reconnect.attempts(), 6);
}

#[test]
fn activity_restarts_the_grace_and_a_connection_resets_the_backoff() {
    let mut reconnect = Reconnect::default();
    let down = wifi(DISCONNECTED);
    assert_eq!(step(&mut reconnect, 0, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 60, Some(&down)).as_deref(), Some("1"));
    // NetworkManager tries and fails; the next request waits for the backoff
    // and for another minute disconnected.
    assert_eq!(step(&mut reconnect, 70, Some(&wifi(70))), None);
    assert_eq!(step(&mut reconnect, 150, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 200, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 210, Some(&down)).as_deref(), Some("2"));
    assert_eq!(step(&mut reconnect, 220, Some(&wifi(ACTIVATED))), None);
    assert_eq!(reconnect.attempts(), 0);
    assert_eq!(step(&mut reconnect, 230, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 290, Some(&down)).as_deref(), Some("1"));
}

#[test]
fn nothing_is_due_without_a_candidate_with_device_autoconnect_off_or_without_a_read() {
    let mut reconnect = Reconnect::default();
    let mut idle = wifi(DISCONNECTED);
    idle.candidates.clear();
    let mut manual = wifi(DISCONNECTED);
    manual.autoconnect = false;
    let down = wifi(DISCONNECTED);
    for seconds in (0..=600).step_by(10) {
        let view = match seconds / 100 {
            0 | 1 => Some(&idle),
            2 | 3 => Some(&manual),
            _ => None,
        };
        assert_eq!(step(&mut reconnect, seconds, view), None);
    }
    // Each of those restarts the grace.
    assert_eq!(step(&mut reconnect, 610, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 660, Some(&down)), None);
    assert_eq!(step(&mut reconnect, 670, Some(&down)).as_deref(), Some("1"));
}

#[test]
fn reads_are_ten_seconds_apart_and_a_new_boot_starts_over() {
    let mut reconnect = Reconnect::default();
    let down = wifi(DISCONNECTED);
    assert!(reconnect.check(&at(0)));
    assert!(!reconnect.check(&at(9)));
    assert!(reconnect.check(&at(10)));
    for seconds in (20..=190).step_by(10) {
        step(&mut reconnect, seconds, Some(&down));
    }
    assert_eq!(reconnect.attempts(), 1);
    let next = Clock {
        boot_id: NEXT_BOOT.into(),
        ms: 5000,
    };
    assert!(reconnect.check(&next));
    assert_eq!(reconnect.attempts(), 0);
    assert_eq!(reconnect.due(&next, Some(&down)), None);
}

#[test]
fn candidates_rank_by_priority_then_most_recent_connection() {
    let mut candidates = vec![
        candidate("1", 0, 300),
        candidate("2", 5, 100),
        candidate("3", 0, 900),
        candidate("4", 5, 100),
        candidate("5", -1, 1000),
    ];
    rank(&mut candidates);
    let order: Vec<_> = candidates
        .iter()
        .map(|c| c.path.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(order, ["2", "4", "3", "1", "5"]);
}
