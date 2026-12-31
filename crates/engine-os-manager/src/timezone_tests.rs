use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::{Arc, Barrier};
use std::thread;

#[test]
fn valid_zone_syntax_rejects_traversal_and_meta_entries() {
    for good in [
        "America/Los_Angeles",
        "America/New_York",
        "America/Indiana/Indianapolis",
        "America/Argentina/Buenos_Aires",
        "Etc/GMT+8",
        "Etc/GMT-5",
        "UTC",
        "Pacific/Honolulu",
    ] {
        assert!(valid_zone_syntax(good), "expected valid: {good}");
    }
    for bad in [
        "",
        "/America/New_York",
        "America/New_York/",
        "../etc/passwd",
        "America/../Etc/UTC",
        "America//New_York",
        ".hidden",
        "America/.hidden",
        "posix/America/New_York",
        "right/America/New_York",
        "localtime",
        "posixrules",
        "tzdata.zi",
        "zone.tab",
        "America/New York",
        "America/New\nYork",
    ] {
        assert!(!valid_zone_syntax(bad), "expected invalid: {bad}");
    }
}

#[test]
fn initial_preference_creates_no_directory_and_defaults_to_pacific() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");

    let pref = Preference::open_with_paths(&state_dir, Path::new(ZONEINFO_ROOT), &localtime);
    assert!(!state_dir.exists());
    assert_eq!(
        pref.status(),
        Some(Status {
            generation: 0,
            zone: DEFAULT_TIMEZONE.into(),
            runtime_error: None,
        })
    );
    pref.apply_runtime_localtime();
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join(DEFAULT_TIMEZONE)).unwrap()
    );
    assert!(!state_dir.exists());
}

#[test]
fn change_persists_survives_reopen_and_updates_runtime_localtime() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");

    let pref = Preference::open_with_paths(&state_dir, Path::new(ZONEINFO_ROOT), &localtime);
    let saved = pref.change("America/New_York").unwrap();
    assert_eq!(
        saved,
        Status {
            generation: 1,
            zone: "America/New_York".into(),
            runtime_error: None,
        }
    );
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join("America/New_York")).unwrap()
    );
    assert_eq!(
        pref.active_zone().unwrap().iana_name(),
        Some("America/New_York")
    );

    // Repeating the same value writes nothing and keeps generation 1.
    let same = pref.change("America/New_York").unwrap();
    assert_eq!(same.generation, 1);

    // Reopening from persisted /data storage restores the saved zone and reapplies localtime.
    drop(pref);
    fs::remove_file(&localtime).unwrap();
    let reopened = Preference::open_with_paths(&state_dir, Path::new(ZONEINFO_ROOT), &localtime);
    assert_eq!(
        reopened.status(),
        Some(Status {
            generation: 1,
            zone: "America/New_York".into(),
            runtime_error: None,
        })
    );
    reopened.apply_runtime_localtime();
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join("America/New_York")).unwrap()
    );

    // Changing again advances generation and replaces the symlink atomically.
    let next = reopened.change("America/Chicago").unwrap();
    assert_eq!(next.generation, 2);
    assert_eq!(next.zone, "America/Chicago");
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join("America/Chicago")).unwrap()
    );
}

#[test]
fn concurrent_changes_keep_saved_status_and_runtime_localtime_synchronized() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");

    let pref = Arc::new(Preference::open_with_paths(
        &state_dir,
        Path::new(ZONEINFO_ROOT),
        &localtime,
    ));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));

    let p1 = Arc::clone(&pref);
    let entered1 = Arc::clone(&entered);
    let release1 = Arc::clone(&release);
    let t1 = thread::spawn(move || {
        p1.change_with_hook("America/New_York", || {
            entered1.wait();
            // Hold briefly while t2 attempts to race past us before our rename.
            release1.wait();
        })
        .unwrap()
    });

    // Wait until t1 has persisted New York and is right before rename().
    entered.wait();
    let p2 = Arc::clone(&pref);
    let t2 = thread::spawn(move || p2.change("Asia/Tokyo").unwrap());
    // Give t2 time to block on the writer lock, then let t1 finish its rename.
    thread::sleep(std::time::Duration::from_millis(50));
    release.wait();

    let s1 = t1.join().unwrap();
    let s2 = t2.join().unwrap();
    assert_eq!(s1.generation, 1);
    assert_eq!(s2.generation, 2);

    let final_status = pref.status().unwrap();
    assert_eq!(final_status.generation, 2);
    assert_eq!(final_status.zone, "Asia/Tokyo");
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join("Asia/Tokyo")).unwrap()
    );
}

#[test]
fn retired_or_missing_saved_zone_returns_none_and_gates_automatic_install_as_time_unknown() {
    use crate::install_admission::{Gate, Gatekeeper, History, Moment};
    use crate::install_policy::{Change, Mode, Preference as PolicyPreference};

    let temp = tempfile::tempdir().unwrap();
    let zoneinfo = temp.path().join("zoneinfo");
    fs::create_dir_all(zoneinfo.join("Test")).unwrap();
    let tzif_bytes = fs::read(Path::new(ZONEINFO_ROOT).join("UTC")).unwrap();
    let custom_zone = zoneinfo.join("Test/Retired");
    fs::write(&custom_zone, &tzif_bytes).unwrap();
    // Also install default Pacific so any hidden fallback would resolve.
    fs::create_dir_all(zoneinfo.join("America")).unwrap();
    fs::write(
        zoneinfo.join("America/Los_Angeles"),
        fs::read(Path::new(ZONEINFO_ROOT).join("America/Los_Angeles")).unwrap(),
    )
    .unwrap();

    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");

    let pref = Preference::open_with_paths(&state_dir, &zoneinfo, &localtime);
    assert_eq!(pref.change("Test/Retired").unwrap().zone, "Test/Retired");
    assert!(pref.active_zone().is_some());
    drop(pref);

    // Simulate a rollback or tzdata removal of the saved zone while /etc/localtime
    // points back at Pacific.
    fs::remove_file(&custom_zone).unwrap();
    fs::remove_file(&localtime).unwrap();
    symlink(zoneinfo.join("America/Los_Angeles"), &localtime).unwrap();

    let reopened = Arc::new(Preference::open_with_paths(
        &state_dir, &zoneinfo, &localtime,
    ));
    assert_eq!(reopened.status().unwrap().zone, "Test/Retired");
    assert!(
        reopened.active_zone().is_none(),
        "missing saved zone must never fall back to host/system timezone"
    );

    let policy = Arc::new(PolicyPreference::open(&temp.path().join("policy")));
    policy
        .change(Change {
            mode: Some(Mode::Automatic),
            window: None,
        })
        .unwrap();
    let history = History::open(&temp.path().join("admission"));
    let tz_for_gate = Arc::clone(&reopened);
    let gatekeeper = Gatekeeper::new(
        policy,
        history,
        Arc::new(move || {
            let zone = tz_for_gate.active_zone()?;
            Some(Moment::at(
                engine_ota::UsableTime(jiff::Timestamp::from_second(1_767_168_000).unwrap()),
                &zone,
            ))
        }),
    );
    let status = gatekeeper.status(Some("image-a"));
    assert_eq!(status.gate, Gate::TimeUnknown);
}

#[test]
fn runtime_localtime_failure_is_reported_retains_saved_zone_and_recovers_on_retry() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");
    // Place a directory at the symlink path so rename() fails with EISDIR.
    fs::create_dir(&localtime).unwrap();

    let pref = Preference::open_with_paths(&state_dir, Path::new(ZONEINFO_ROOT), &localtime);
    assert!(pref.change("Europe/Paris").is_err());

    let status = pref.status().unwrap();
    assert_eq!(status.generation, 1);
    assert_eq!(status.zone, "Europe/Paris");
    assert!(status.runtime_error.is_some());

    // Once the obstruction clears, retry applies the persisted zone and clears runtime_error.
    fs::remove_dir(&localtime).unwrap();
    pref.retry_runtime_localtime();
    let recovered = pref.status().unwrap();
    assert_eq!(recovered.zone, "Europe/Paris");
    assert_eq!(recovered.runtime_error, None);
    assert_eq!(
        fs::canonicalize(&localtime).unwrap(),
        fs::canonicalize(Path::new(ZONEINFO_ROOT).join("Europe/Paris")).unwrap()
    );
}

#[test]
fn invalid_or_missing_zones_are_rejected_without_touching_state() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    let run_dir = temp.path().join("run");
    fs::create_dir(&run_dir).unwrap();
    let localtime = run_dir.join("localtime");

    let pref = Preference::open_with_paths(&state_dir, Path::new(ZONEINFO_ROOT), &localtime);
    assert!(pref.change("Mars/Olympus_Mons").is_err());
    assert!(pref.change("../etc/passwd").is_err());
    assert!(pref.change("America").is_err());
    assert!(pref.change("localtime").is_err());
    assert!(!state_dir.exists());
    assert!(!localtime.exists());
}

#[test]
fn corrupt_saved_state_becomes_unavailable_and_refuses_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let state_dir = temp.path().join("timezone");
    fs::create_dir(&state_dir).unwrap();
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(state_dir.join("state.json"), b"{not valid json").unwrap();
    fs::set_permissions(
        state_dir.join("state.json"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();

    let pref = Preference::open_with_paths(
        &state_dir,
        Path::new(ZONEINFO_ROOT),
        &temp.path().join("missing-run/localtime"),
    );
    assert!(pref.status().is_none());
    assert!(pref.change("UTC").is_err());
}
