use super::*;
use std::net::{IpAddr, Ipv4Addr};

const BOOT: &str = "11111111-2222-3333-4444-555555555555";
const NEXT_BOOT: &str = "66666666-7777-8888-9999-aaaaaaaaaaaa";

fn at(seconds: u64) -> Clock {
    Clock {
        boot_id: BOOT.into(),
        ms: seconds * 1000,
    }
}

fn active_wg(last_handshake_sec: u64, wall_clock_sec: Option<u64>) -> WireGuardStatus {
    WireGuardStatus {
        profile_path: "/org/freedesktop/NetworkManager/Settings/7".into(),
        active_connection: Some("/org/freedesktop/NetworkManager/ActiveConnection/9".into()),
        activating: false,
        configured_endpoint: Some("wg.example.invalid:51820".into()),
        peers: vec![WireGuardPeer {
            last_handshake_sec,
            current_endpoint: Some(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)),
                51820,
            )),
        }],
        wall_clock_sec,
    }
}

fn step(
    recovery: &mut WireGuardRecovery,
    seconds: u64,
    status: Option<&WireGuardStatus>,
) -> Option<RecoveryReason> {
    let clock = at(seconds);
    if !recovery.check(&clock) {
        return None;
    }
    let action = recovery.due(&clock, status)?;
    recovery.attempted(&clock, false);
    Some(action.reason)
}

#[test]
fn healthy_rekeying_tunnel_never_triggers_recovery() {
    let mut recovery = WireGuardRecovery::default();
    let base_wall = 1_798_680_000u64;
    for seconds in (0..=1800).step_by(30) {
        // WireGuard rekeys every 120 seconds with persistent-keepalive=25.
        let latest = base_wall + (seconds / 120) * 120;
        let status = active_wg(latest, Some(base_wall + seconds));
        assert_eq!(
            step(&mut recovery, seconds, Some(&status)),
            None,
            "healthy rekeying tunnel must stay untouched at t={seconds}s"
        );
    }
    assert_eq!(recovery.attempts(), 0);
}

#[test]
fn stale_handshake_recovers_after_five_minutes_with_bounded_exponential_backoff() {
    let mut recovery = WireGuardRecovery::default();
    let base_wall = 1_798_680_000u64;
    // Initial fresh handshake at t=0.
    assert_eq!(
        step(
            &mut recovery,
            0,
            Some(&active_wg(base_wall, Some(base_wall)))
        ),
        None
    );

    // Hub IP changes at t=30s; handshake stops advancing while tunnel stays active.
    let mut attempts = Vec::new();
    for seconds in (30..=5000).step_by(30) {
        let status = active_wg(base_wall, Some(base_wall + seconds));
        if let Some(reason) = step(&mut recovery, seconds, Some(&status)) {
            attempts.push((seconds, reason));
        }
    }
    // 300s stale threshold -> +120s (420) -> +240s (660) -> +480s (1140) -> +960s (2100)
    // -> +1800s cap (3900).
    assert_eq!(
        attempts,
        vec![
            (300, RecoveryReason::HandshakeStale),
            (420, RecoveryReason::HandshakeStale),
            (660, RecoveryReason::HandshakeStale),
            (1140, RecoveryReason::HandshakeStale),
            (2100, RecoveryReason::HandshakeStale),
            (3900, RecoveryReason::HandshakeStale),
        ]
    );
    assert_eq!(recovery.attempts(), 6);

    // Once a new handshake completes, attempts and backoff reset cleanly.
    let healed = active_wg(base_wall + 5000, Some(base_wall + 5010));
    assert_eq!(step(&mut recovery, 5010, Some(&healed)), None);
    assert_eq!(recovery.attempts(), 0);
}

#[test]
fn never_handshaked_tunnel_recovers_after_five_minutes_and_resets_when_handshake_arrives() {
    let mut recovery = WireGuardRecovery::default();
    let never = active_wg(0, Some(1_798_680_000));
    let mut attempts = Vec::new();
    for seconds in (0..=1200).step_by(30) {
        if let Some(reason) = step(&mut recovery, seconds, Some(&never)) {
            attempts.push((seconds, reason));
        }
    }
    assert_eq!(
        attempts,
        vec![
            (300, RecoveryReason::NeverHandshaked),
            (420, RecoveryReason::NeverHandshaked),
            (660, RecoveryReason::NeverHandshaked),
            (1140, RecoveryReason::NeverHandshaked),
        ]
    );

    // Even if wall clock is skewed/unsynced, moving from 0 -> non-zero resets backoff.
    let healed_skewed = active_wg(1_798_685_000, Some(1_700_000_000));
    assert_eq!(step(&mut recovery, 1230, Some(&healed_skewed)), None);
    assert_eq!(recovery.attempts(), 0);
}

#[test]
fn ntp_clock_jump_does_not_cause_false_positive_recovery() {
    let mut recovery = WireGuardRecovery::default();
    let base_wall = 1_798_680_000u64;
    assert_eq!(
        step(
            &mut recovery,
            0,
            Some(&active_wg(base_wall, Some(base_wall)))
        ),
        None
    );
    // Wall clock jumps forward by 1 hour at t=60s (e.g. NTP sync after boot);
    // monotonic age since handshake observation is only 60s, so no false recovery.
    let jumped = active_wg(base_wall, Some(base_wall + 3600));
    assert_eq!(step(&mut recovery, 60, Some(&jumped)), None);
    assert_eq!(step(&mut recovery, 270, Some(&jumped)), None);
    // Once monotonic 300s passes without a new handshake, it recovers.
    assert_eq!(
        step(&mut recovery, 300, Some(&jumped)),
        Some(RecoveryReason::HandshakeStale)
    );
}

#[test]
fn deactivated_recovery_failure_reactivates_missing_connection_on_next_backoff() {
    let mut recovery = WireGuardRecovery::default();
    let never = active_wg(0, None);
    assert_eq!(recovery.due(&at(0), Some(&never)), None);
    let action = recovery
        .due(&at(300), Some(&never))
        .expect("stale recovery due");
    assert_eq!(action.reason, RecoveryReason::NeverHandshaked);
    recovery.attempted(&at(300), true);

    let mut inactive = active_wg(0, None);
    inactive.active_connection = None;
    inactive.peers.clear();
    // Respects backoff before reactivating.
    assert_eq!(recovery.due(&at(390), Some(&inactive)), None);
    let reactivate = recovery
        .due(&at(420), Some(&inactive))
        .expect("must reactivate profile left inactive after failed refresh");
    assert_eq!(reactivate.reason, RecoveryReason::ReactivateMissing);
    assert_eq!(reactivate.active_connection, None);

    // Manually inactive profile without prior failed recovery is left alone.
    let mut fresh = WireGuardRecovery::default();
    assert_eq!(fresh.due(&at(600), Some(&inactive)), None);
}

#[test]
fn link_drop_or_new_boot_resets_stale_timer_and_backoff() {
    let mut recovery = WireGuardRecovery::default();
    let never = active_wg(0, None);
    assert_eq!(step(&mut recovery, 0, Some(&never)), None);
    assert_eq!(
        step(&mut recovery, 300, Some(&never)),
        Some(RecoveryReason::NeverHandshaked)
    );
    assert_eq!(recovery.attempts(), 1);

    // Wi-Fi drops (or Setup hold starts) -> resets timer and backoff.
    assert_eq!(step(&mut recovery, 330, None), None);
    assert_eq!(recovery.attempts(), 0);
    // Reconnecting starts a fresh 5-minute window.
    assert_eq!(step(&mut recovery, 360, Some(&never)), None);
    assert_eq!(step(&mut recovery, 630, Some(&never)), None);
    assert_eq!(
        step(&mut recovery, 660, Some(&never)),
        Some(RecoveryReason::NeverHandshaked)
    );

    // New boot resets everything cleanly.
    let next = Clock {
        boot_id: NEXT_BOOT.into(),
        ms: 30_000,
    };
    assert!(recovery.check(&next));
    assert_eq!(recovery.attempts(), 0);
}
