use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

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
        })
    );
    pref.apply_runtime_localtime();
    assert_eq!(
        fs::read_link(&localtime).unwrap(),
        Path::new(ZONEINFO_ROOT).join(DEFAULT_TIMEZONE)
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
        }
    );
    assert_eq!(
        fs::read_link(&localtime).unwrap(),
        Path::new(ZONEINFO_ROOT).join("America/New_York")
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
        })
    );
    reopened.apply_runtime_localtime();
    assert_eq!(
        fs::read_link(&localtime).unwrap(),
        Path::new(ZONEINFO_ROOT).join("America/New_York")
    );

    // Changing again advances generation and replaces the symlink atomically.
    let next = reopened.change("America/Chicago").unwrap();
    assert_eq!(next.generation, 2);
    assert_eq!(next.zone, "America/Chicago");
    assert_eq!(
        fs::read_link(&localtime).unwrap(),
        Path::new(ZONEINFO_ROOT).join("America/Chicago")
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
