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

fn profile(num: u32) -> ProfileIdentity {
    ProfileIdentity {
        path: format!("/org/freedesktop/NetworkManager/Settings/{num}"),
        uuid: format!("{num}0000000-0000-4000-8000-000000000000"),
    }
}

fn active_wg(last_handshake_sec: u64) -> WireGuardStatus {
    WireGuardStatus {
        profile: profile(7),
        active_connection: Some("/org/freedesktop/NetworkManager/ActiveConnection/9".into()),
        activating: false,
        configured_endpoint: "wg.example.invalid:51820".into(),
        peers: vec![WireGuardPeer {
            last_handshake_sec,
            current_endpoint: Some(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)),
                51820,
            )),
        }],
    }
}

fn step(
    recovery: &mut WireGuardRecovery,
    seconds: u64,
    probe: &WireGuardProbe,
) -> Option<RecoveryReason> {
    let clock = at(seconds);
    recovery.observe_link(&clock, true, 0);
    if !recovery.check(&clock) {
        return None;
    }
    let action = recovery.due(&clock, probe)?;
    let outcome = Ok(WireGuardRefresh::Refreshed {
        resolved: None,
        endpoint_changed: false,
    });
    recovery.attempted(&clock, &action, &outcome);
    Some(action.reason)
}

#[test]
fn healthy_rekeying_tunnel_never_triggers_recovery() {
    let mut recovery = WireGuardRecovery::default();
    let base_wall = 1_798_680_000u64;
    for seconds in (0..=1800).step_by(30) {
        let latest = base_wall + (seconds / 120) * 120;
        let probe = WireGuardProbe::Present(active_wg(latest));
        assert_eq!(
            step(&mut recovery, seconds, &probe),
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
    let stale = WireGuardProbe::Present(active_wg(base_wall));
    assert_eq!(step(&mut recovery, 0, &stale), None);

    let mut attempts = Vec::new();
    for seconds in (30..=5000).step_by(30) {
        if let Some(reason) = step(&mut recovery, seconds, &stale) {
            attempts.push((seconds, reason));
        }
    }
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
    let healed = WireGuardProbe::Present(active_wg(base_wall + 5000));
    assert_eq!(step(&mut recovery, 5010, &healed), None);
    assert_eq!(recovery.attempts(), 0);
}

#[test]
fn first_sample_is_purely_monotonic_and_immune_to_prior_ntp_clock_jumps() {
    let mut recovery = WireGuardRecovery::default();
    // Even at 900s uptime with an old wall-clock handshake timestamp (e.g., after
    // a 1-hour forward NTP jump before the first observation), the first sample
    // starts a clean 5-minute monotonic grace rather than firing immediately.
    let old_handshake = WireGuardProbe::Present(active_wg(1_700_000_000));
    assert_eq!(step(&mut recovery, 900, &old_handshake), None);
    assert_eq!(step(&mut recovery, 1170, &old_handshake), None);
    assert_eq!(
        step(&mut recovery, 1200, &old_handshake),
        Some(RecoveryReason::HandshakeStale)
    );
}

#[test]
fn brief_link_drop_between_sampling_intervals_restarts_monotonic_grace() {
    let mut recovery = WireGuardRecovery::default();
    let never = WireGuardProbe::Present(active_wg(0));
    assert_eq!(step(&mut recovery, 0, &never), None);
    assert_eq!(step(&mut recovery, 270, &never), None);

    // Wi-Fi disconnects at t=272s and reconnects at t=298s (between the 270s
    // and 300s sampling ticks); ineligible_seq increments on the drop.
    recovery.observe_link(&at(272), false, 1);
    recovery.observe_link(&at(298), true, 1);
    assert!(recovery.check(&at(300)));
    assert_eq!(
        recovery.due(&at(300), &never),
        None,
        "reconnection at 298s must start a fresh 300s grace window"
    );
    assert_eq!(recovery.due(&at(570), &never), None);
    assert_eq!(
        recovery.due(&at(600), &never).map(|a| a.reason),
        Some(RecoveryReason::NeverHandshaked)
    );
}

#[test]
fn transient_unavailable_observation_preserves_established_backoff() {
    let mut recovery = WireGuardRecovery::default();
    let never = WireGuardProbe::Present(active_wg(0));
    for seconds in (0..=2100).step_by(30) {
        let _ = step(&mut recovery, seconds, &never);
    }
    // 300, 420, 660, 1140, 2100 -> 5 attempts, next backoff at 2100 + 1800 = 3900.
    assert_eq!(recovery.attempts(), 5);

    // A single unavailable observation at t=2130s must NOT reset the 30-min backoff.
    assert_eq!(
        step(&mut recovery, 2130, &WireGuardProbe::Unavailable),
        None
    );
    assert_eq!(recovery.attempts(), 5);

    for seconds in (2160..=3870).step_by(30) {
        assert_eq!(
            step(&mut recovery, seconds, &never),
            None,
            "backoff must remain intact until 3900s (failed at {seconds}s)"
        );
    }
    assert_eq!(
        step(&mut recovery, 3900, &never),
        Some(RecoveryReason::NeverHandshaked)
    );
}

#[test]
fn failed_reactivation_retains_obligation_across_dns_and_async_failures_until_activated_or_replaced()
 {
    let mut recovery = WireGuardRecovery::default();
    let never = WireGuardProbe::Present(active_wg(0));
    assert_eq!(recovery.due(&at(0), &never), None);
    let action = recovery.due(&at(300), &never).expect("stale recovery due");
    recovery.attempted(
        &at(300),
        &action,
        &Ok(WireGuardRefresh::DeactivatedThenFailed),
    );
    assert_eq!(recovery.pending_reactivation(), Some(&profile(7)));

    let mut inactive = active_wg(0);
    inactive.active_connection = None;
    inactive.peers.clear();
    let inactive_probe = WireGuardProbe::Present(inactive.clone());

    // At 420s, ReactivateMissing hits DnsUnavailable -> obligation MUST remain!
    let retry1 = recovery
        .due(&at(420), &inactive_probe)
        .expect("first missing reactivation due");
    assert_eq!(retry1.reason, RecoveryReason::ReactivateMissing);
    recovery.attempted(&at(420), &retry1, &Ok(WireGuardRefresh::DnsUnavailable));
    assert_eq!(
        recovery.pending_reactivation(),
        Some(&profile(7)),
        "DNS failure must not drop reactivation obligation"
    );

    // At 660s (420 + 240), NM accepts ActivateConnection (Refreshed), then async
    // activation fails leaving active_connection = None -> obligation MUST remain!
    let retry2 = recovery
        .due(&at(660), &inactive_probe)
        .expect("second missing reactivation due after DNS recovery");
    assert_eq!(retry2.reason, RecoveryReason::ReactivateMissing);
    recovery.attempted(
        &at(660),
        &retry2,
        &Ok(WireGuardRefresh::Refreshed {
            resolved: None,
            endpoint_changed: false,
        }),
    );
    assert_eq!(recovery.pending_reactivation(), Some(&profile(7)));

    // Still inactive at 1140s (660 + 480) -> retries again!
    let retry3 = recovery
        .due(&at(1140), &inactive_probe)
        .expect("must retry after asynchronous activation failure");
    assert_eq!(retry3.reason, RecoveryReason::ReactivateMissing);

    // Replacing profile 7 with a new inactive profile 8 clears the old obligation
    // and never activates the unrelated replacement profile.
    let mut replaced = inactive;
    replaced.profile = profile(8);
    assert_eq!(
        recovery.due(&at(1170), &WireGuardProbe::Present(replaced)),
        None
    );
    assert_eq!(recovery.pending_reactivation(), None);
}

#[test]
fn new_boot_resets_everything_cleanly() {
    let mut recovery = WireGuardRecovery::default();
    let never = WireGuardProbe::Present(active_wg(0));
    assert_eq!(step(&mut recovery, 0, &never), None);
    assert_eq!(
        step(&mut recovery, 300, &never),
        Some(RecoveryReason::NeverHandshaked)
    );
    assert_eq!(recovery.attempts(), 1);

    let next = Clock {
        boot_id: NEXT_BOOT.into(),
        ms: 30_000,
    };
    recovery.observe_link(&next, true, 0);
    assert!(recovery.check(&next));
    assert_eq!(recovery.attempts(), 0);
    assert_eq!(recovery.pending_reactivation(), None);
}
