//! Settings file resolution, migration, and safe persistence.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::str;

use engine_common::Settings;
use tempfile::NamedTempFile;

mod document;
use document::Document;
#[cfg(test)]
mod recovery_tests;

/// Environment variable that overrides the platform-default config directory.
///
/// Used by the Pi kiosk build (wants `/var/lib/spacewars/`) and by tests.
pub const CONFIG_DIR_ENV: &str = "SPACEWARS_CONFIG_DIR";

/// Settings filename within the config directory.
pub const SETTINGS_FILENAME: &str = "settings.toml";

/// Settings loaded from disk plus what the loader had to do with the file.
#[derive(Debug, Clone)]
pub struct LoadedSettings {
    pub settings: Settings,
    pub status: LoadStatus,
}

/// Outcome of loading the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// The file existed and already matched the normalized schema.
    Existing,
    /// The file did not exist; defaults should be written.
    Missing,
    /// The file was readable, but needs writeback to include defaults or
    /// normalized formatting.
    Migrated,
    /// Individual fields (or malformed collection records) were defaulted;
    /// unrelated preferences were retained. The original file is backed up.
    RecoveredFields {
        backup_path: PathBuf,
        fields: Vec<String>,
    },
    /// The file was malformed. A byte-for-byte backup was written and defaults
    /// should replace the original file.
    RecoveredMalformed {
        backup_path: PathBuf,
        reason: String,
    },
}

impl LoadStatus {
    pub fn needs_writeback(&self) -> bool {
        !matches!(self, Self::Existing)
    }
}

/// Errors that can arise while loading or saving settings.
#[derive(Debug)]
pub enum SettingsError {
    /// No config directory could be resolved (no home dir, no override).
    NoConfigDir,
    /// Filesystem I/O failed.
    Io(io::Error),
    /// TOML serialization failed.
    Serialize(toml::ser::Error),
    /// The document parsed but safe, bounded field recovery could not finish.
    /// Leave the original file untouched rather than resetting everything.
    Recovery(toml::de::Error),
    /// Too many malformed-file backup names already exist.
    BackupPathExhausted(PathBuf),
}

impl core::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoConfigDir => write!(f, "could not resolve a config directory"),
            Self::Io(e) => write!(f, "settings I/O error: {e}"),
            Self::Serialize(e) => write!(f, "settings serialize error: {e}"),
            Self::Recovery(e) => write!(f, "could not safely recover settings: {e}"),
            Self::BackupPathExhausted(path) => {
                write!(
                    f,
                    "could not choose a backup path for malformed settings at {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Serialize(e) => Some(e),
            Self::Recovery(e) => Some(e),
            Self::NoConfigDir | Self::BackupPathExhausted(_) => None,
        }
    }
}

impl From<io::Error> for SettingsError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<toml::ser::Error> for SettingsError {
    fn from(e: toml::ser::Error) -> Self {
        Self::Serialize(e)
    }
}

/// Resolve the config directory for this install.
///
/// Priority: `$SPACEWARS_CONFIG_DIR`, then the platform default from
/// `directories::ProjectDirs` (e.g., `~/.config/spacewars/` on Linux,
/// `%APPDATA%\spacewars\` on Windows).
pub fn config_dir() -> Result<PathBuf, SettingsError> {
    if let Some(override_dir) = env::var_os(CONFIG_DIR_ENV) {
        return Ok(PathBuf::from(override_dir));
    }
    let dirs =
        directories::ProjectDirs::from("", "", "spacewars").ok_or(SettingsError::NoConfigDir)?;
    Ok(dirs.config_dir().to_path_buf())
}

/// Full path to the settings file.
pub fn settings_path() -> Result<PathBuf, SettingsError> {
    Ok(config_dir()?.join(SETTINGS_FILENAME))
}

/// Load settings from disk. Missing/invalid fields or groups use the defaults
/// declared on Settings and its nested types. Unknown keys survive saves.
///
/// Callers should write the returned settings back when
/// [`LoadStatus::needs_writeback`] is true.
pub fn load_settings(path: &Path) -> Result<LoadedSettings, SettingsError> {
    match fs::read(path) {
        Ok(bytes) => load_settings_from_bytes(path, &bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(LoadedSettings {
            settings: Settings::default(),
            status: LoadStatus::Missing,
        }),
        Err(e) => Err(e.into()),
    }
}

fn load_settings_from_bytes(path: &Path, bytes: &[u8]) -> Result<LoadedSettings, SettingsError> {
    let text = match str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => return recover_malformed(path, bytes, e.to_string()),
    };

    let root = match toml::de::DeTable::parse(text) {
        Ok(root) => root,
        Err(e) => return recover_malformed(path, bytes, e.to_string()),
    };
    let document = Document::decode(root).map_err(SettingsError::Recovery)?;
    let normalized = document::serialize(&document.settings, Some(&document))?;
    let status = if !document.repaired.is_empty() {
        LoadStatus::RecoveredFields {
            backup_path: write_malformed_backup(path, bytes)?,
            fields: document.repaired,
        }
    } else if normalized.as_bytes() == bytes {
        LoadStatus::Existing
    } else {
        LoadStatus::Migrated
    };
    Ok(LoadedSettings {
        settings: document.settings,
        status,
    })
}

fn recover_malformed(
    path: &Path,
    bytes: &[u8],
    reason: String,
) -> Result<LoadedSettings, SettingsError> {
    let backup_path = write_malformed_backup(path, bytes)?;
    Ok(LoadedSettings {
        settings: Settings::default(),
        status: LoadStatus::RecoveredMalformed {
            backup_path,
            reason,
        },
    })
}

/// Save through a temp file, fsync and atomic replace. Re-read the existing
/// document to preserve unknown keys even when callers clear optional fields.
/// Never overwrite an unreadable file, and back up invalid input first.
pub fn save_settings(settings: &Settings, path: &Path) -> Result<(), SettingsError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    fs::create_dir_all(parent)?;

    let bytes = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let previous = if let Some(bytes) = bytes.as_deref() {
        let root = str::from_utf8(bytes)
            .ok()
            .and_then(|text| toml::de::DeTable::parse(text).ok());
        match root {
            Some(root) => {
                let document = Document::decode(root).map_err(SettingsError::Recovery)?;
                if !document.repaired.is_empty() {
                    write_malformed_backup(path, bytes)?;
                }
                Some(document)
            }
            None => {
                write_malformed_backup(path, bytes)?;
                None
            }
        }
    } else {
        None
    };
    let text = document::serialize(settings, previous.as_ref())?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file_mut().sync_all()?;

    temp.into_temp_path()
        .persist(path)
        .map_err(io::Error::from)?;
    sync_parent_dir(parent)?;
    Ok(())
}

fn write_malformed_backup(path: &Path, bytes: &[u8]) -> Result<PathBuf, SettingsError> {
    for attempt in 0..1000 {
        let backup_path = malformed_backup_path(path, attempt);
        if let Some(parent) = backup_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup_path)
        {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.sync_all()?;
                if let Some(parent) = backup_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    sync_parent_dir(parent)?;
                }
                return Ok(backup_path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // Load and its immediate writeback see the same invalid bytes.
                // Reuse that backup instead of creating one on every retry.
                if fs::read(&backup_path).is_ok_and(|existing| existing == bytes) {
                    return Ok(backup_path);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }

    Err(SettingsError::BackupPathExhausted(path.to_path_buf()))
}

fn malformed_backup_path(path: &Path, attempt: usize) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| SETTINGS_FILENAME.into());
    let backup_name = if attempt == 0 {
        format!("{file_name}.bad")
    } else {
        format!("{file_name}.bad.{attempt}")
    };
    path.with_file_name(backup_name)
}

#[cfg(unix)]
fn sync_parent_dir(parent: &Path) -> io::Result<()> {
    fs::File::open(parent)?.sync_all()
}

#[cfg(not(unix))]
fn sync_parent_dir(_parent: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use engine_common::{
        AudioSettings, ClockTimeFormat, LaunchSettings, NesSettings, SpacewarsController,
        SpacewarsSettings, VideoSettings,
    };

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn launcher_filter_defaults_recovers_and_preserves_other_preferences() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        for launcher in ["", "[launcher]\n", "[launcher]\nshow_all = 'invalid'\n"] {
            fs::write(&path, format!("[launch]\nscenario = 'garden-lab'\nseed = 123\n[audio]\nmaster_volume = 0.05\n{launcher}")).unwrap();
            let mut loaded = load_settings(&path).unwrap().settings;
            assert!(!loaded.launcher.show_all);
            for show_all in [true, false] {
                loaded.launcher.show_all = show_all;
                save_settings(&loaded, &path).unwrap();
                let saved = load_settings(&path).unwrap().settings;
                assert_eq!(saved.launcher.show_all, show_all);
                assert_eq!(saved.launch.scenario, "garden-lab");
                assert_eq!(saved.launch.seed, 123);
                assert_eq!(saved.audio.master_volume, 0.05);
            }
        }
        fs::write(
            &path,
            "[launcher]\nshow_all = true\nfuture_view = 'tiles'\n",
        )
        .unwrap();
        let mut loaded = load_settings(&path).unwrap().settings;
        loaded.launcher.show_all = false;
        save_settings(&loaded, &path).unwrap();
        let stored: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(stored["launcher"]["future_view"].as_str(), Some("tiles"));
    }

    #[test]
    fn clock_fonts_migrate_and_preserve_the_selected_pool() {
        use engine_common::{ClockFont, ClockFontPool};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        std::fs::write(
            &path,
            "[clock]\ntime_format='12-hour'\nshow_date=true\n[clock.events]\nrain=false\n",
        )
        .unwrap();
        let mut settings = load_settings(&path).unwrap().settings;
        assert_eq!(settings.clock.fonts.selected, ClockFont::Classic);
        assert!(!settings.clock.fonts.rotate);
        settings.clock.fonts.selected = ClockFont::Serif;
        settings.clock.fonts.rotate = true;
        settings.clock.fonts.pool =
            ClockFontPool::try_from(vec![ClockFont::Sans, ClockFont::Serif]).unwrap();
        save_settings(&settings, &path).unwrap();
        let loaded = load_settings(&path).unwrap().settings;
        assert_eq!(
            serde_json::to_value(&settings).unwrap(),
            serde_json::to_value(&loaded).unwrap()
        );
        assert_eq!(loaded.clock.time_format, ClockTimeFormat::TwelveHour);
        assert!(loaded.clock.show_date && !loaded.clock.events.rain);
        let mut one = ClockFontPool::try_from(vec![ClockFont::Serif]).unwrap();
        one.toggle(ClockFont::Serif);
        assert!(one.contains(ClockFont::Serif));
    }

    #[test]
    fn unsupported_bot_defaults_only_that_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let original = r#"
last_scenario = "spacewars"
[audio]
master_volume = 0.05
muted = true
[autostart]
enabled = true
activity = "spacewars-bots"
[launch]
seed = 12616578969279246616
raster_scale = 2.0
[spacewars]
player_1_controller = "planner-bot"
player_2_controller = "unsupported-bot-test-fixture"
player_health_percent = 200
"#;
        fs::write(&path, original).unwrap();
        let loaded = load_settings(&path).unwrap();
        let LoadStatus::RecoveredFields {
            backup_path,
            fields,
        } = &loaded.status
        else {
            panic!(
                "unknown controller should be recovered: {:?}",
                loaded.status
            );
        };
        assert_eq!(fields, &["spacewars.player_2_controller"]);
        assert_eq!(fs::read_to_string(backup_path).unwrap(), original);
        assert_eq!(loaded.settings.audio.master_volume, 0.05);
        assert!(loaded.settings.audio.muted);
        assert!(loaded.settings.autostart.enabled);
        assert_eq!(loaded.settings.autostart.activity, "spacewars-bots");
        assert_eq!(loaded.settings.launch.seed, 12616578969279246616);
        assert_eq!(
            loaded.settings.spacewars.player_1_controller,
            SpacewarsController::PlannerBot
        );
        assert_eq!(
            loaded.settings.spacewars.player_2_controller,
            SpacewarsSettings::default().player_2_controller
        );
        assert_eq!(loaded.settings.spacewars.player_health_percent, 200);
        save_settings(&loaded.settings, &path).unwrap();
        let reloaded = load_settings(&path).unwrap();
        assert_eq!(reloaded.status, LoadStatus::Existing);
        assert_eq!(reloaded.settings.launch.seed, loaded.settings.launch.seed);
        assert_eq!(reloaded.settings.audio, loaded.settings.audio);
    }

    #[test]
    fn saves_preserve_unknown_settings_but_allow_clearing_known_options() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            r#"
last_scenario = "clock"
future_root = [1, "two"]
[audio]
master_volume = 0.05
future_device = "cabinet"
[nes]
selected_rom_id = "test-rom"
future_palette = "warm"
[future_section]
enabled = true
"#,
        )
        .unwrap();
        let mut loaded = load_settings(&path).unwrap();
        loaded.settings.audio.master_volume = 0.10;
        loaded.settings.last_scenario = None;
        loaded.settings.nes.selected_rom_id = None;
        save_settings(&loaded.settings, &path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let stored: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(stored["audio"]["future_device"].as_str(), Some("cabinet"));
        assert_eq!(stored["nes"]["future_palette"].as_str(), Some("warm"));
        assert_eq!(stored["future_root"].as_array().unwrap().len(), 2);
        assert_eq!(stored["future_section"]["enabled"].as_bool(), Some(true));
        assert!(!stored.contains_key("last_scenario"));
        assert!(stored["nes"].get("selected_rom_id").is_none());
        assert_eq!(load_settings(&path).unwrap().status, LoadStatus::Existing);
    }

    #[test]
    fn fps_counter_defaults_off_and_persists_without_resetting_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[video]\nwidth = 1024\n[audio]\nmaster_volume = 0.05\n[launch]\nscenario = \"clock\"\n").unwrap();
        let mut loaded = load_settings(&path).unwrap();
        assert!(!loaded.settings.video.show_fps);
        assert_eq!(loaded.status, LoadStatus::Migrated);
        loaded.settings.video.show_fps = true;
        save_settings(&loaded.settings, &path).unwrap();
        let reloaded = load_settings(&path).unwrap();
        assert!(reloaded.settings.video.show_fps);
        assert_eq!(reloaded.settings.video.width, 1024);
        assert_eq!(reloaded.settings.audio.master_volume, 0.05);
        assert_eq!(reloaded.settings.launch.scenario, "clock");
        assert_eq!(reloaded.status, LoadStatus::Existing);
    }

    #[test]
    fn clock_message_defaults_migrates_and_round_trips_without_resetting_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[clock]\nmarquee_preset = \"text-ribbon\"\n[clock.events]\nmarquee = false\n",
        )
        .unwrap();
        let mut loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.settings.clock.marquee_message.as_str(), "SPACE WARS");
        assert_eq!(
            loaded.settings.clock.marquee_preset,
            engine_common::ClockMarqueePreset::TextRibbon
        );
        assert!(!loaded.settings.clock.events.marquee);
        loaded.settings.clock.marquee_message = "Hi, it's 12:34!".parse().unwrap();
        save_settings(&loaded.settings, &path).unwrap();
        let reloaded = load_settings(&path).unwrap();
        assert_eq!(reloaded.settings.clock, loaded.settings.clock);
        assert_eq!(reloaded.status, LoadStatus::Existing);
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("marquee_message = \"HI, IT'S 12:34!\"")
        );
    }

    #[test]
    fn invalid_clock_message_is_backed_up_and_only_that_field_is_defaulted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        for text in ["", "   ", "é", "A_B", &"A".repeat(33)] {
            let original = format!(
                "[clock]\nmarquee_message = {text:?}\nshow_date = true\nevent_profile = 'off'\n"
            );
            fs::write(&path, &original).unwrap();
            let loaded = load_settings(&path).unwrap();
            let LoadStatus::RecoveredFields {
                backup_path,
                fields,
            } = loaded.status
            else {
                panic!()
            };
            assert_eq!(fields, ["clock.marquee_message"]);
            assert_eq!(fs::read_to_string(backup_path).unwrap(), original);
            assert_eq!(loaded.settings.clock.marquee_message.as_str(), "SPACE WARS");
            assert!(loaded.settings.clock.show_date);
            assert_eq!(
                loaded.settings.clock.event_profile,
                engine_common::ClockEventProfile::Off
            );
        }
    }

    #[test]
    fn previous_settings_default_to_one_expedition_player_and_both_counts_round_trip() {
        use engine_common::SurfaceExpeditionPlayers;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[launch]\nscenario = \"surface-expedition\"\n").unwrap();
        let mut loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.status, LoadStatus::Migrated);
        assert_eq!(loaded.settings.launch.scenario, "surface-expedition");
        assert_eq!(
            loaded.settings.surface_expedition.players,
            SurfaceExpeditionPlayers::One
        );
        for players in [SurfaceExpeditionPlayers::Two, SurfaceExpeditionPlayers::One] {
            loaded.settings.surface_expedition.players = players;
            save_settings(&loaded.settings, &path).unwrap();
            let reloaded = load_settings(&path).unwrap();
            assert_eq!(reloaded.status, LoadStatus::Existing);
            assert_eq!(reloaded.settings.surface_expedition.players, players);
            assert_eq!(reloaded.settings.launch.scenario, "surface-expedition");
        }
    }

    #[test]
    fn previous_clock_settings_default_to_calm_and_profiles_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[clock]\ntime_format = \"12-hour\"\n").unwrap();
        let mut loaded = load_settings(&path).unwrap();
        assert!(!loaded.settings.clock.show_date);
        for show_date in [true, false] {
            loaded.settings.clock.show_date = show_date;
            save_settings(&loaded.settings, &path).unwrap();
            assert_eq!(
                load_settings(&path).unwrap().settings.clock.show_date,
                show_date
            );
        }
        assert_eq!(
            loaded.settings.clock.event_profile,
            engine_common::ClockEventProfile::Calm
        );
        assert_eq!(
            loaded.settings.clock.time_format,
            ClockTimeFormat::TwelveHour
        );
        assert_eq!(
            loaded.settings.clock.events,
            engine_common::ClockEvents::default()
        );
        for profile in [
            engine_common::ClockEventProfile::Off,
            engine_common::ClockEventProfile::Calm,
            engine_common::ClockEventProfile::Demo,
        ] {
            loaded.settings.clock.event_profile = profile;
            loaded.settings.clock.events = engine_common::ClockEvents {
                falling: false,
                color_cycle: true,
                meltdown: false,
                duck: false,
                marquee: false,
                digit_slide: false,
                rain: false,
                crow: false,
                explosion: false,
                aquarium: false,
                cell_swap: false,
                grass: false,
                slot_machine: false,
                spider: false,
                coins: false,
                tanks: false,
                chess: false,
                snow: false,
                evergreen: false,
                cocoa: false,
                life: false,
                santa: false,
                new_year: false,
                counting_sheep: false,
                calendar: false,
                night_sky: false,
            };
            save_settings(&loaded.settings, &path).unwrap();
            assert_eq!(
                load_settings(&path).unwrap().settings.clock,
                loaded.settings.clock
            );
        }
    }

    #[test]
    fn older_event_switches_keep_their_values_when_meltdown_defaults_on() {
        let settings: Settings =
            toml::from_str("[clock.events]\nfalling = false\ncolor_cycle = false\n").unwrap();
        assert!(!settings.clock.events.falling);
        assert!(!settings.clock.events.color_cycle);
        assert!(settings.clock.events.meltdown);
        assert!(settings.clock.events.duck);
    }

    #[test]
    fn pre_marquee_settings_keep_existing_switches_and_recipes_round_trip() {
        let mut settings:Settings=toml::from_str("[clock]\nevent_profile='off'\n[clock.events]\nfalling=false\ncolor_cycle=true\nmeltdown=false\nduck=false\n").unwrap();
        assert!(settings.clock.events.marquee);
        assert!(!settings.clock.events.duck);
        assert!(!settings.clock.events.falling);
        assert_eq!(
            settings.clock.marquee_preset,
            engine_common::ClockMarqueePreset::Random
        );
        for (preset, serialized) in engine_common::ClockMarqueePreset::ALL.into_iter().zip([
            "clock-chase",
            "clock-wave",
            "clock-spin",
            "digit-spin",
            "text-scroll",
            "text-ribbon",
            "text-spin",
            "random",
        ]) {
            let saved: Settings =
                toml::from_str(&format!("[clock]\nmarquee_preset = '{serialized}'\n")).unwrap();
            assert_eq!(saved.clock.marquee_preset, preset);
            assert_eq!(preset.as_str(), serialized);
            settings.clock.marquee_preset = preset;
            let decoded: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            assert_eq!(decoded.clock, settings.clock);
        }
    }

    #[test]
    fn digit_slide_defaults_on_without_changing_existing_clock_choices() {
        let mut settings: Settings = toml::from_str("[clock]\ntime_format='12-hour'\nevent_profile='off'\nmarquee_preset='text-ribbon'\nmarquee_message='HELLO'\n[clock.events]\nfalling=false\ncolor_cycle=true\nmeltdown=false\nduck=false\nmarquee=false\n").unwrap();
        assert!(settings.clock.events.digit_slide);
        assert!(!settings.clock.events.marquee);
        assert_eq!(
            settings.clock.event_profile,
            engine_common::ClockEventProfile::Off
        );
        assert_eq!(
            settings.clock.time_format,
            engine_common::ClockTimeFormat::TwelveHour
        );
        assert_eq!(settings.clock.marquee_message.as_str(), "HELLO");
        for enabled in [true, false] {
            settings.clock.events.digit_slide = enabled;
            let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            assert_eq!(restored.clock, settings.clock);
        }
    }

    #[test]
    fn rain_defaults_and_round_trips_without_changing_older_clock_choices() {
        use engine_common::ClockRainAmount;
        let mut settings: Settings = toml::from_str("[clock]\ntime_format='12-hour'\nevent_profile='off'\nmarquee_message='HELLO'\n[clock.events]\nduck=false\ndigit_slide=false\n").unwrap();
        assert_eq!(settings.clock.rain_amount, ClockRainAmount::Varied);
        assert!(settings.clock.events.rain);
        assert!(!settings.clock.events.duck);
        assert!(!settings.clock.events.digit_slide);
        assert_eq!(settings.clock.marquee_message.as_str(), "HELLO");
        for amount in ClockRainAmount::ALL {
            for enabled in [false, true] {
                settings.clock.rain_amount = amount;
                settings.clock.events.rain = enabled;
                let restored: Settings =
                    toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
                assert_eq!(settings.clock, restored.clock);
            }
        }
    }

    #[test]
    fn crow_tolerance_defaults_for_old_settings_and_round_trips_all_choices() {
        use engine_common::ClockCrowWaterTolerance;
        let mut settings: Settings =
            toml::from_str("[clock]\nevent_profile = 'off'\n[clock.events]\ncrow = false\n")
                .unwrap();
        assert_eq!(
            settings.clock.crow_water_tolerance,
            ClockCrowWaterTolerance::Varied
        );
        assert!(!settings.clock.events.crow);
        for tolerance in ClockCrowWaterTolerance::ALL {
            settings.clock.crow_water_tolerance = tolerance;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn duck_brains_defaults_to_mix_for_old_settings_and_round_trips_all_choices() {
        use engine_common::{ClockCrowBrainMode, ClockDuckBrainMode, ClockTankBrainMode};
        let mut settings: Settings =
            toml::from_str("[clock]\nevent_profile = 'off'\n[clock.events]\nduck = false\n")
                .unwrap();
        assert_eq!(settings.clock.duck_brains, ClockDuckBrainMode::Mix);
        assert_eq!(settings.clock.crow_brains, ClockCrowBrainMode::Mix);
        assert_eq!(settings.clock.tank_brains, ClockTankBrainMode::Mix);
        assert!(!settings.clock.events.duck);
        for mode in ClockDuckBrainMode::ALL {
            settings.clock.duck_brains = mode;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
        for mode in ClockCrowBrainMode::ALL {
            settings.clock.crow_brains = mode;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
        for mode in ClockTankBrainMode::ALL {
            settings.clock.tank_brains = mode;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn snow_amount_and_cocoa_default_for_old_settings_and_round_trip() {
        use engine_common::ClockSnowAmount;
        let mut settings: Settings =
            toml::from_str("[clock]\nevent_profile = 'off'\n[clock.events]\nsnow = false\n")
                .unwrap();
        assert_eq!(settings.clock.snow_amount, ClockSnowAmount::Varied);
        assert!(settings.clock.events.cocoa);
        assert!(!settings.clock.events.snow);
        for amount in ClockSnowAmount::ALL {
            settings.clock.snow_amount = amount;
            settings.clock.events.cocoa = amount != ClockSnowAmount::Flurry;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn lamps_are_lively_in_old_settings_and_round_trip_both_modes() {
        use engine_common::ClockLampMode;
        let mut settings: Settings =
            toml::from_str("[clock]\nevent_profile = 'off'\nshow_date = true\n").unwrap();
        assert_eq!(settings.clock.lamps, ClockLampMode::Lively);
        assert!(settings.clock.show_date);
        for mode in ClockLampMode::ALL {
            settings.clock.lamps = mode;
            let saved = toml::to_string(&settings).unwrap();
            assert!(saved.contains(&format!("lamps = \"{}\"", mode.label().to_lowercase())));
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn afterglow_defaults_to_random_and_round_trips_each_style() {
        use engine_common::ClockAfterglow;
        let mut settings: Settings = toml::from_str("[clock]\nshow_date = true\n").unwrap();
        assert_eq!(settings.clock.afterglow, ClockAfterglow::Random);
        for style in ClockAfterglow::ALL {
            settings.clock.afterglow = style;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn life_defaults_to_random_and_round_trips_each_performance() {
        use engine_common::ClockLifePreset;
        let mut settings: Settings = toml::from_str("[clock.events]\nrain = false\n").unwrap();
        assert_eq!(settings.clock.life_preset, ClockLifePreset::Random);
        assert!(settings.clock.events.life);
        assert!(!settings.clock.events.rain);
        for preset in ClockLifePreset::ALL {
            settings.clock.life_preset = preset;
            let saved = toml::to_string(&settings).unwrap();
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn calendar_defaults_preserve_existing_preferences_and_round_trip() {
        use engine_common::{ClockEventProfile, ClockTimeFormat, ClockWeekStart};
        let mut settings: Settings = toml::from_str(
            "[clock]\nevent_profile = 'off'\ntime_format = '12-hour'\nshow_date = true\n[clock.events]\ncounting_sheep = false\n"
        ).unwrap();
        assert_eq!(settings.clock.event_profile, ClockEventProfile::Off);
        assert_eq!(settings.clock.time_format, ClockTimeFormat::TwelveHour);
        assert!(settings.clock.show_date);
        assert!(!settings.clock.events.counting_sheep);
        assert!(settings.clock.events.calendar);
        assert_eq!(settings.clock.week_start, ClockWeekStart::Monday);
        settings.clock.events.calendar = false;
        settings.clock.week_start = ClockWeekStart::Sunday;
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.clock, settings.clock);
    }

    #[test]
    fn clock_keeps_old_event_choices_and_saves_the_counting_sheep_switch() {
        let mut settings: Settings = toml::from_str("[clock.events]\nlife = false\n").unwrap();
        assert!(settings.clock.events.counting_sheep);
        assert!(!settings.clock.events.life);
        settings.clock.events.counting_sheep = false;
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.clock, settings.clock);
    }

    #[test]
    fn theme_is_auto_in_old_settings_and_round_trips_every_choice() {
        use engine_common::ClockThemeChoice;
        let mut settings: Settings =
            toml::from_str("[clock]\nevent_profile = 'off'\nshow_date = true\nlamps = 'steady'\n")
                .unwrap();
        assert_eq!(settings.clock.theme, ClockThemeChoice::Auto);
        assert!(settings.clock.show_date);
        assert_eq!(settings.clock.lamps, engine_common::ClockLampMode::Steady);
        for choice in ClockThemeChoice::ALL {
            settings.clock.theme = choice;
            let saved = toml::to_string(&settings).unwrap();
            assert!(saved.contains(&format!("theme = \"{}\"", choice.label().to_lowercase())));
            let loaded: Settings = toml::from_str(&saved).unwrap();
            assert_eq!(loaded.clock, settings.clock);
        }
    }

    #[test]
    fn pre_crow_settings_enable_the_visitor_without_changing_saved_choices() {
        let settings: Settings = toml::from_str("[clock]\nevent_profile = 'off'\nshow_date = true\n[clock.events]\nfalling = false\ncolor_cycle = false\nmeltdown = false\nduck = false\nmarquee = false\ndigit_slide = false\nrain = false\n").unwrap();
        assert!(settings.clock.events.crow);
        assert!(settings.clock.show_date);
        assert_eq!(
            settings.clock.event_profile,
            engine_common::ClockEventProfile::Off
        );
        for event in engine_common::ClockEventKind::ALL {
            assert_eq!(
                settings.clock.events.enabled(event),
                matches!(
                    event,
                    engine_common::ClockEventKind::Crow
                        | engine_common::ClockEventKind::Explosion
                        | engine_common::ClockEventKind::Aquarium
                        | engine_common::ClockEventKind::CellSwap
                        | engine_common::ClockEventKind::Grass
                        | engine_common::ClockEventKind::SlotMachine
                        | engine_common::ClockEventKind::Spider
                        | engine_common::ClockEventKind::Coins
                        | engine_common::ClockEventKind::Tanks
                        | engine_common::ClockEventKind::Chess
                        | engine_common::ClockEventKind::Snow
                        | engine_common::ClockEventKind::Evergreen
                        | engine_common::ClockEventKind::Cocoa
                        | engine_common::ClockEventKind::Life
                        | engine_common::ClockEventKind::Santa
                        | engine_common::ClockEventKind::NewYear
                        | engine_common::ClockEventKind::CountingSheep
                        | engine_common::ClockEventKind::Calendar
                        | engine_common::ClockEventKind::NightSky
                )
            );
        }
        let mut saved = settings;
        saved.clock.events.crow = false;
        let restored: Settings = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
        assert_eq!(restored.clock, saved.clock);
    }

    #[test]
    fn pre_explosion_settings_preserve_old_choices_and_default_new_switches() {
        let settings: Settings = toml::from_str("[clock]\nevent_profile = 'off'\nshow_date = true\n[clock.events]\nfalling = false\ncolor_cycle = false\nmeltdown = false\nduck = false\nmarquee = false\ndigit_slide = false\nrain = false\ncrow = false\n").unwrap();
        assert_eq!(
            settings.clock.event_profile,
            engine_common::ClockEventProfile::Off
        );
        assert!(settings.clock.show_date);
        for kind in engine_common::ClockEventKind::ALL {
            assert_eq!(
                settings.clock.events.enabled(kind),
                matches!(
                    kind,
                    engine_common::ClockEventKind::Explosion
                        | engine_common::ClockEventKind::Aquarium
                        | engine_common::ClockEventKind::CellSwap
                        | engine_common::ClockEventKind::Grass
                        | engine_common::ClockEventKind::SlotMachine
                        | engine_common::ClockEventKind::Spider
                        | engine_common::ClockEventKind::Coins
                        | engine_common::ClockEventKind::Tanks
                        | engine_common::ClockEventKind::Chess
                        | engine_common::ClockEventKind::Snow
                        | engine_common::ClockEventKind::Evergreen
                        | engine_common::ClockEventKind::Cocoa
                        | engine_common::ClockEventKind::Life
                        | engine_common::ClockEventKind::Santa
                        | engine_common::ClockEventKind::NewYear
                        | engine_common::ClockEventKind::CountingSheep
                        | engine_common::ClockEventKind::Calendar
                        | engine_common::ClockEventKind::NightSky
                )
            );
        }
        let mut settings = settings;
        settings.clock.events.explosion = false;
        let loaded: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(loaded.clock, settings.clock);
    }

    #[test]
    fn cell_swap_defaults_on_for_old_settings_and_round_trips_opt_out_with_off_profile() {
        let mut value = toml::Value::try_from(Settings::default()).unwrap();
        value["clock"]["event_profile"] = toml::Value::String("off".into());
        let events = value["clock"]["events"].as_table_mut().unwrap();
        events.remove("cell_swap");
        for (_, enabled) in events.iter_mut() {
            *enabled = toml::Value::Boolean(false);
        }
        let mut settings: Settings = value.try_into().unwrap();
        assert_eq!(
            settings.clock.event_profile,
            engine_common::ClockEventProfile::Off
        );
        for kind in engine_common::ClockEventKind::ALL {
            assert_eq!(
                settings.clock.events.enabled(kind),
                kind == engine_common::ClockEventKind::CellSwap
            );
        }
        settings.clock.events.cell_swap = false;
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.clock, settings.clock);
    }

    #[test]
    fn pre_aquarium_settings_default_the_new_event_and_preserve_a_saved_opt_out() {
        let mut value = toml::Value::try_from(Settings::default()).unwrap();
        let events = value["clock"]["events"].as_table_mut().unwrap();
        events.remove("aquarium");
        for (_, enabled) in events.iter_mut() {
            *enabled = toml::Value::Boolean(false);
        }
        let mut settings: Settings = value.try_into().unwrap();
        for kind in engine_common::ClockEventKind::ALL {
            assert_eq!(
                settings.clock.events.enabled(kind),
                kind == engine_common::ClockEventKind::Aquarium
            );
        }
        settings.clock.events.aquarium = false;
        let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.clock, settings.clock);
    }

    #[test]
    fn pre_duck_settings_preserve_all_existing_switches() {
        let settings: Settings = toml::from_str("[clock]\nevent_profile = 'off'\n[clock.events]\nfalling = false\ncolor_cycle = true\nmeltdown = false\n").unwrap();
        assert!(settings.clock.events.duck);
        assert!(!settings.clock.events.falling);
        assert!(settings.clock.events.color_cycle);
        assert!(!settings.clock.events.meltdown);
        assert_eq!(
            settings.clock.event_profile,
            engine_common::ClockEventProfile::Off
        );
    }

    #[test]
    fn missing_file_yields_defaults_and_needs_writeback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");

        let loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.status, LoadStatus::Missing);
        assert!(loaded.status.needs_writeback());
        assert_eq!(loaded.settings.last_scenario, None);
        assert_eq!(loaded.settings.video.width, 1280);
        assert!(!loaded.settings.video.fullscreen);
        assert_eq!(loaded.settings.launch.scenario, "spacewars");
        assert_eq!(loaded.settings.launch.seed, 0);
        assert_eq!(loaded.settings.spacewars, SpacewarsSettings::default());
        assert_eq!(
            loaded.settings.clock.time_format,
            ClockTimeFormat::TwentyFourHour
        );
        assert!(!path.exists(), "load should not create the file.");
    }

    #[test]
    fn partial_file_uses_defaults_and_migrates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[video]\nwidth = 1920\n").unwrap();

        let loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.status, LoadStatus::Migrated);
        assert_eq!(loaded.settings.video.width, 1920);
        assert_eq!(loaded.settings.video.height, 720);
        assert!(!loaded.settings.video.fullscreen);
        assert_eq!(loaded.settings.audio.master_volume, 0.25);
        assert_eq!(loaded.settings.launch.scenario, "spacewars");
        assert_eq!(loaded.settings.spacewars, SpacewarsSettings::default());
        assert_eq!(loaded.settings.runtime.log_level, "info");

        save_settings(&loaded.settings, &path).unwrap();
        let migrated = fs::read_to_string(&path).unwrap();
        assert!(migrated.contains("[video]"));
        assert!(migrated.contains("width = 1920"));
        assert!(migrated.contains("height = 720"));
        assert!(migrated.contains("fullscreen = false"));
        assert!(migrated.contains("[audio]"));
        assert!(migrated.contains("[launch]"));
        assert!(migrated.contains("[spacewars]"));
        assert!(migrated.contains("[clock]"));
        assert!(migrated.contains("[runtime]"));
    }

    #[test]
    fn audio_load_preserves_saved_levels_and_normalizes_invalid_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        for (raw, expected) in [
            ("0.8", 0.8),
            ("0.0", 0.0),
            ("-1.0", 0.0),
            ("3.0", 1.0),
            ("nan", 0.25),
            ("inf", 0.25),
        ] {
            let text = format!("[audio]\nmaster_volume = {raw}\nmuted = true\n");
            let loaded = load_settings_from_bytes(&path, text.as_bytes()).unwrap();
            assert_eq!(loaded.settings.audio.master_volume, expected, "{raw}");
            assert!(loaded.settings.audio.muted);
            save_settings(&loaded.settings, &path).unwrap();
            assert_eq!(
                load_settings(&path).unwrap().settings.audio,
                loaded.settings.audio
            );
        }
    }

    #[test]
    fn invalid_launch_fields_fall_back_and_migrate_without_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[launch]\nscenario = 99\nseed = -7\nrenderer = \"gpu\"\nraster_scale = \"wide\"\n",
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.status, LoadStatus::Migrated);
        assert_eq!(loaded.settings.launch.scenario, "spacewars");
        assert_eq!(loaded.settings.launch.seed, 0);
        assert!(
            !path.with_file_name("settings.toml.bad").exists(),
            "launch field validation should not trigger malformed-file recovery"
        );
    }

    #[test]
    fn legacy_renderer_and_raster_scale_keys_are_ignored_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[launch]\nscenario = \"clock\"\nseed = 42\nrenderer = \"vector\"\nraster_scale = 2.0\n",
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.settings.launch.scenario, "clock");
        assert_eq!(loaded.settings.launch.seed, 42);
        assert!(!path.with_file_name("settings.toml.bad").exists());
    }

    #[test]
    fn legacy_video_vsync_key_is_ignored_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[video]\nwidth = 800\nheight = 480\nvsync = false\nfullscreen = false\n",
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.settings.video.width, 800);
        assert_eq!(loaded.settings.video.height, 480);
        assert!(!loaded.settings.video.fullscreen);
        assert!(!path.with_file_name("settings.toml.bad").exists());
    }

    #[test]
    fn legacy_combat_breaks_table_in_old_settings_is_ignored_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[launch]\nseed = 42\n\n[combat_breaks]\ninterval_seconds = 8\nduration_seconds = 6\n",
        )
        .unwrap();
        let loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.settings.launch.seed, 42);
        assert!(!path.with_file_name("settings.toml.bad").exists());
    }

    #[test]
    fn legacy_player_selection_defaults_p1_to_human_and_new_bot_choices_roundtrip() {
        use engine_common::SpacewarsController::{
            C3ShipBot, DestinationBot, Human, LearnedFlightBot, PlannerBot, RecoveryBot, RuleBot,
            ValueBot,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[spacewars]\nplayer_2_controller = \"rule-bot\"\n").unwrap();
        let mut loaded = load_settings(&path).unwrap().settings;
        assert_eq!(loaded.spacewars.player_1_controller, Human);
        assert_eq!(loaded.spacewars.player_2_controller, RuleBot);
        assert_eq!(Human.automatic_bot(), RuleBot);
        assert_eq!(RuleBot.automatic_bot(), RuleBot);
        assert_eq!(PlannerBot.automatic_bot(), PlannerBot);
        assert_eq!(DestinationBot.automatic_bot(), DestinationBot);
        assert_eq!(ValueBot.automatic_bot(), ValueBot);
        assert_eq!(RecoveryBot.automatic_bot(), RecoveryBot);
        assert_eq!(LearnedFlightBot.automatic_bot(), LearnedFlightBot);
        assert_eq!(C3ShipBot.automatic_bot(), C3ShipBot);
        loaded.spacewars.player_1_controller = ValueBot;
        loaded.spacewars.player_2_controller = RecoveryBot;
        save_settings(&loaded, &path).unwrap();
        assert_eq!(
            load_settings(&path).unwrap().settings.spacewars,
            loaded.spacewars
        );
        loaded.spacewars.player_1_controller = LearnedFlightBot;
        loaded.spacewars.player_2_controller = C3ShipBot;
        save_settings(&loaded, &path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("player_1_controller = \"learned-flight-bot\""));
        assert!(raw.contains("player_2_controller = \"c3-ship-bot\""));
        assert_eq!(
            load_settings(&path).unwrap().settings.spacewars,
            loaded.spacewars
        );
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/settings.toml");

        let settings = Settings {
            last_scenario: Some("spacewars".into()),
            video: VideoSettings {
                width: 1920,
                fullscreen: true,
                ..Default::default()
            },
            audio: AudioSettings {
                muted: true,
                ..Default::default()
            },
            launch: LaunchSettings {
                scenario: "spacewars".into(),
                seed: 42,
            },
            nes: NesSettings {
                selected_rom_id: Some("0123456789abcdef".into()),
                ..Default::default()
            },
            spacewars: SpacewarsSettings {
                universe_radius: 2400,
                asteroids_enabled: false,
                asteroid_probability_per_sec: 80.0,
                player_health_percent: 250,
                player_2_controller: SpacewarsController::RuleBot,
                ..Default::default()
            },
            ..Default::default()
        };
        save_settings(&settings, &path).unwrap();

        let reloaded = load_settings(&path).unwrap();
        assert_eq!(reloaded.status, LoadStatus::Existing);
        assert_eq!(
            reloaded.settings.last_scenario.as_deref(),
            Some("spacewars")
        );
        assert_eq!(reloaded.settings.video.width, 1920);
        assert!(reloaded.settings.video.fullscreen);
        assert!(reloaded.settings.audio.muted);
        assert_eq!(reloaded.settings.launch.scenario, "spacewars");
        assert_eq!(reloaded.settings.launch.seed, 42);
        assert_eq!(
            reloaded.settings.nes.selected_rom_id.as_deref(),
            Some("0123456789abcdef")
        );
        assert_eq!(reloaded.settings.spacewars.universe_radius, 2400);
        assert!(!reloaded.settings.spacewars.asteroids_enabled);
        assert_eq!(
            reloaded.settings.spacewars.asteroid_probability_per_sec,
            80.0
        );
        assert_eq!(reloaded.settings.spacewars.player_health_percent, 250);
        assert_eq!(
            reloaded.settings.clock.time_format,
            ClockTimeFormat::TwentyFourHour
        );
        assert_eq!(
            reloaded.settings.spacewars.player_2_controller,
            SpacewarsController::RuleBot
        );
    }

    #[test]
    fn malformed_file_is_backed_up_and_defaults_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, b"[runtime]\ncrash_behavior = ???\n").unwrap();

        let loaded = load_settings(&path).unwrap();
        let backup_path = match loaded.status {
            LoadStatus::RecoveredMalformed { backup_path, .. } => backup_path,
            other => panic!("unexpected status: {other:?}"),
        };

        assert_eq!(loaded.settings.video.width, 1280);
        assert_eq!(
            fs::read_to_string(&backup_path).unwrap(),
            "[runtime]\ncrash_behavior = ???\n"
        );

        save_settings(&loaded.settings, &path).unwrap();
        let reloaded = load_settings(&path).unwrap();
        assert_eq!(reloaded.status, LoadStatus::Existing);
    }

    #[test]
    fn config_dir_env_override_wins() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();

        // SAFETY: this test owns SPACEWARS_CONFIG_DIR while ENV_LOCK is held.
        unsafe {
            env::set_var(CONFIG_DIR_ENV, dir.path());
        }
        let resolved = config_dir().unwrap();
        unsafe {
            env::remove_var(CONFIG_DIR_ENV);
        }

        assert_eq!(resolved, dir.path());
    }

    #[test]
    fn spacewars_four_seat_settings_roundtrip_and_old_files_default_to_two_seat() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[spacewars]\nplayer_1_controller = \"human\"\nplayer_2_controller = \"planner-bot\"\n",
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap().settings;
        assert_eq!(loaded.spacewars.active_seat_count(), 2);
        assert_eq!(
            loaded.spacewars.player_1_controller,
            SpacewarsController::Human
        );
        assert_eq!(
            loaded.spacewars.player_2_controller,
            SpacewarsController::PlannerBot
        );
        assert_eq!(
            loaded.spacewars.player_3_controller,
            SpacewarsController::ValueBot
        );
        assert_eq!(
            loaded.spacewars.player_4_controller,
            SpacewarsController::ValueBot
        );
        assert_eq!(loaded.spacewars.seat_sides, [1, 2, 3, 4]);
        assert_eq!(loaded.spacewars.match_mode_label(), "1v1");

        let mut updated = loaded;
        updated
            .spacewars
            .apply_match_mode(engine_common::SpacewarsMatchMode::TwoVsTwo);
        updated.spacewars.player_3_controller = SpacewarsController::RuleBot;
        updated.spacewars.player_4_controller = SpacewarsController::RecoveryBot;
        assert_eq!(updated.spacewars.active_seat_count(), 4);
        assert_eq!(updated.spacewars.seat_sides, [1, 1, 2, 2]);
        assert_eq!(updated.spacewars.match_mode_label(), "2v2 Teams");

        save_settings(&updated, &path).unwrap();
        let reloaded = load_settings(&path).unwrap().settings;
        assert_eq!(reloaded.spacewars, updated.spacewars.normalized());

        let mut degenerate = updated.spacewars.clone();
        degenerate.seat_sides = [1, 1, 1, 1];
        let repaired = degenerate.normalized();
        assert_eq!(repaired.seat_sides[..4], [1, 1, 1, 2]);

        let mut three_ffa = SpacewarsSettings::default();
        three_ffa.apply_match_mode(engine_common::SpacewarsMatchMode::ThreePlayerFfa);
        assert_eq!(three_ffa.active_seat_count(), 3);
        assert_eq!(three_ffa.match_mode_label(), "3P FFA");

        let mut four_ffa = SpacewarsSettings::default();
        four_ffa.apply_match_mode(engine_common::SpacewarsMatchMode::FourPlayerFfa);
        assert_eq!(four_ffa.active_seat_count(), 4);
        assert_eq!(four_ffa.match_mode_label(), "4P FFA");
    }

    #[test]
    fn creature_brain_settings_default_empty_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[clock]\ntime_format = \"24-hour\"\n").unwrap();
        let mut loaded = load_settings(&path).unwrap();
        assert_eq!(loaded.settings.creature_brains.clock_duck_brain, None);
        assert_eq!(loaded.settings.creature_brains.clock_crow_brain, None);
        assert_eq!(loaded.settings.creature_brains.clock_tank_brain, None);
        assert_eq!(loaded.settings.creature_brains.spaceling_lab_brain, None);
        assert_eq!(loaded.settings.creature_brains.surface_pilot_brain, None);
        assert_eq!(loaded.settings.creature_brains.spacewars_ship_brain, None);

        loaded.settings.creature_brains.clock_duck_brain = Some("duck-v13".into());
        loaded.settings.creature_brains.clock_crow_brain = Some("crow-joust-1".into());
        loaded.settings.creature_brains.clock_tank_brain = Some("tank-v3".into());
        loaded.settings.creature_brains.spaceling_lab_brain = Some("spaceling-g42".into());
        loaded.settings.creature_brains.surface_pilot_brain = Some("spaceling-g42".into());
        loaded.settings.creature_brains.spacewars_ship_brain = Some("ship-v1".into());
        save_settings(&loaded.settings, &path).unwrap();
        let reloaded = load_settings(&path).unwrap().settings;
        assert_eq!(reloaded.creature_brains, loaded.settings.creature_brains);
    }

    #[test]
    fn nes_smb_player_mode_defaults_cleanly_and_roundtrips_all_modes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "[nes]\nselected_rom_id = \"deadbeef\"\n").unwrap();

        let loaded = load_settings(&path).unwrap();
        assert_eq!(
            loaded.settings.nes.selected_rom_id.as_deref(),
            Some("deadbeef")
        );
        assert_eq!(
            loaded.settings.nes.smb_player_mode,
            engine_common::NesSmbPlayerMode::Human
        );
        assert!(loaded.settings.nes.smb_ai_overlay);

        for mode in engine_common::NesSmbPlayerMode::ALL {
            let mut settings = loaded.settings.clone();
            settings.nes.smb_player_mode = mode;
            settings.nes.smb_ai_overlay = mode != engine_common::NesSmbPlayerMode::Neural;
            save_settings(&settings, &path).unwrap();
            let reloaded = load_settings(&path).unwrap().settings;
            assert_eq!(reloaded.nes.smb_player_mode, mode);
            assert_eq!(
                reloaded.nes.smb_ai_overlay,
                mode != engine_common::NesSmbPlayerMode::Neural
            );
        }
    }
}
