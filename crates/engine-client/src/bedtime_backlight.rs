//! Display backlight sleep/wake and tap-to-peek controller for Clock Bedtime mode (#1283).
//!
//! On HyperPixel 4.0 (`/sys/class/backlight/backlight`, `max_brightness = 1`),
//! writing `0` to `brightness` turns off the LED backlight while keeping the
//! Goodix touch controller alive for tap-to-peek. When hardware PWM dimming
//! (`max_brightness > 1`, #737) is present, Dim mode also steps hardware
//! brightness down alongside the warm software nightlight palette.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_common::ClockBedtimeMode;

/// How long a tap wakes the Clock in Dim mode during Screen off Bedtime hours.
pub(crate) const PEEK_DURATION: Duration = Duration::from_secs(20);
/// How long an explicitly started Clock activity (preview, color cycle, etc.)
/// keeps the display gently awake in Dim mode during Screen off Bedtime hours.
pub(crate) const ACTIVITY_PEEK_DURATION: Duration = Duration::from_secs(45);
const DEFAULT_BACKLIGHT_DIR: &str = "/sys/class/backlight/backlight";
/// Minimum spacing between repeated retries when a sysfs write or read fails
/// for the same target level, preventing 60 Hz spam while still recovering
/// promptly after transient sysfs errors.
const DEFAULT_RETRY_BACKOFF: Duration = Duration::from_secs(1);
/// Target hardware brightness share when a PWM-capable backlight (`max_brightness > 1`)
/// is running in Dim or Tap-to-Peek mode.
const PWM_DIM_FRACTION: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BacklightLevel {
    Full,
    Dim,
    Off,
}

pub(crate) trait BacklightDevice {
    fn set_level(&mut self, level: BacklightLevel, now: Instant);
}

/// Sysfs backlight driver bound to `/sys/class/backlight/backlight`.
pub(crate) struct SysfsBacklight {
    dir: PathBuf,
    last_applied: Option<BacklightLevel>,
    last_failed: Option<(BacklightLevel, Instant)>,
    touched_non_full: bool,
    logged_error: bool,
    retry_backoff: Duration,
}

impl SysfsBacklight {
    pub(crate) fn system() -> Self {
        Self::at(backlight_dir())
    }

    pub(crate) fn at(dir: PathBuf) -> Self {
        Self {
            dir,
            last_applied: None,
            last_failed: None,
            touched_non_full: false,
            logged_error: false,
            retry_backoff: DEFAULT_RETRY_BACKOFF,
        }
    }

    fn read_max_brightness(&self) -> std::io::Result<u32> {
        let raw = fs::read_to_string(self.dir.join("max_brightness"))?;
        raw.trim()
            .parse::<u32>()
            .ok()
            .filter(|&v| v > 0)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "invalid max_brightness value",
                )
            })
    }

    fn target_brightness(level: BacklightLevel, max_brightness: u32) -> u32 {
        match level {
            BacklightLevel::Full => max_brightness,
            BacklightLevel::Dim => {
                if max_brightness <= 1 {
                    max_brightness
                } else {
                    ((max_brightness as f32 * PWM_DIM_FRACTION).round() as u32)
                        .clamp(1, max_brightness)
                }
            }
            BacklightLevel::Off => 0,
        }
    }

    /// Formats the complete numeric value with trailing newline before writing
    /// so sysfs `brightness_store()` / `bl_power_store()` receives one single
    /// `write()` syscall rather than a split value + standalone `"\n"` (`EINVAL`).
    fn write_sysfs_u32(writer: &mut impl Write, value: u32) -> std::io::Result<()> {
        let buf = format!("{value}\n");
        writer.write_all(buf.as_bytes())
    }

    fn write_value(path: &Path, value: u32) -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).open(path)?;
        Self::write_sysfs_u32(&mut file, value)
    }

    fn apply_level(&mut self, level: BacklightLevel, now: Instant, force: bool) {
        if self.last_applied == Some(level) {
            return;
        }
        if !force
            && let Some((failed_level, failed_at)) = self.last_failed
            && failed_level == level
            && now.saturating_duration_since(failed_at) < self.retry_backoff
        {
            return;
        }
        let max_brightness = match self.read_max_brightness() {
            Ok(value) => value,
            Err(error) => {
                self.last_failed = Some((level, now));
                // Desktop, HDMI, Picade, and test hosts have no backlight sysfs directory;
                // stay quiet unless the directory exists or we previously touched hardware.
                if (self.dir.exists() || self.last_applied.is_some() || self.touched_non_full)
                    && !self.logged_error
                {
                    tracing::warn!(
                        %error,
                        path = %self.dir.join("max_brightness").display(),
                        "could not read display backlight max_brightness"
                    );
                    self.logged_error = true;
                }
                return;
            }
        };

        let mut bl_power_error: Option<(PathBuf, std::io::Error)> = None;
        if level != BacklightLevel::Off {
            let bl_power_path = self.dir.join("bl_power");
            match fs::read_to_string(&bl_power_path) {
                Ok(raw) if raw.trim() != "0" => {
                    if let Err(error) = Self::write_value(&bl_power_path, 0) {
                        bl_power_error = Some((bl_power_path, error));
                    }
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    bl_power_error = Some((bl_power_path, error));
                }
            }
        }

        if level != BacklightLevel::Full {
            self.touched_non_full = true;
        }
        let brightness_path = self.dir.join("brightness");
        let target = Self::target_brightness(level, max_brightness);
        let brightness_error = Self::write_value(&brightness_path, target).err();

        match (bl_power_error, brightness_error) {
            (None, None) => {
                self.last_applied = Some(level);
                self.last_failed = None;
                self.logged_error = false;
                if level == BacklightLevel::Full {
                    self.touched_non_full = false;
                }
            }
            (bl_err, br_err) => {
                self.last_failed = Some((level, now));
                if !self.logged_error {
                    if let Some((path, error)) = bl_err {
                        tracing::warn!(
                            %error,
                            path = %path.display(),
                            "could not unblank display backlight bl_power"
                        );
                    }
                    if let Some(error) = br_err {
                        tracing::warn!(
                            %error,
                            path = %brightness_path.display(),
                            target,
                            "could not update display backlight brightness"
                        );
                    }
                    self.logged_error = true;
                }
            }
        }
    }
}

impl BacklightDevice for SysfsBacklight {
    fn set_level(&mut self, level: BacklightLevel, now: Instant) {
        self.apply_level(level, now, false);
    }
}

impl Drop for SysfsBacklight {
    fn drop(&mut self) {
        if self.touched_non_full
            || self
                .last_applied
                .is_some_and(|level| level != BacklightLevel::Full)
        {
            self.apply_level(BacklightLevel::Full, Instant::now(), true);
        }
    }
}

fn backlight_dir() -> PathBuf {
    #[cfg(feature = "pi-kiosk")]
    {
        PathBuf::from(DEFAULT_BACKLIGHT_DIR)
    }
    #[cfg(not(feature = "pi-kiosk"))]
    {
        std::env::var_os("SPACEWARS_BACKLIGHT_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_BACKLIGHT_DIR))
    }
}

/// Drives display backlight sleep/wake and tap-to-peek state for the Clock.
pub(crate) struct BedtimeScreenController<D: BacklightDevice = SysfsBacklight> {
    device: D,
    peek_until: Option<Instant>,
    asleep: bool,
    peek_duration: Duration,
}

impl BedtimeScreenController<SysfsBacklight> {
    pub(crate) fn system() -> Self {
        Self::with_device(SysfsBacklight::system(), PEEK_DURATION)
    }
}

impl<D: BacklightDevice> BedtimeScreenController<D> {
    pub(crate) fn with_device(device: D, peek_duration: Duration) -> Self {
        Self {
            device,
            peek_until: None,
            asleep: false,
            peek_duration,
        }
    }

    /// Reconciles display backlight power with the Clock's current Bedtime
    /// state, whether a full-brightness menu/overlay/install fence is visible,
    /// and whether a gentle-wake surface (OTA postpone countdown, Art Studio
    /// trial, or active Play as Duck/Crow session) needs the display awake in
    /// warm Dim mode. Returns `true` when the screen is currently asleep.
    pub(crate) fn sync(
        &mut self,
        mode: ClockBedtimeMode,
        bedtime_active: bool,
        overlay_or_menu_open: bool,
        keep_awake_dim: bool,
        now: Instant,
    ) -> bool {
        if overlay_or_menu_open || !bedtime_active {
            self.peek_until = None;
            self.asleep = false;
            self.device.set_level(BacklightLevel::Full, now);
            return false;
        }
        match mode {
            ClockBedtimeMode::Off => {
                self.peek_until = None;
                self.asleep = false;
                self.device.set_level(BacklightLevel::Full, now);
                false
            }
            ClockBedtimeMode::Dim => {
                self.peek_until = None;
                self.asleep = false;
                self.device.set_level(BacklightLevel::Dim, now);
                false
            }
            ClockBedtimeMode::ScreenOff => {
                if keep_awake_dim || self.peek_until.is_some_and(|until| now < until) {
                    self.asleep = false;
                    self.device.set_level(BacklightLevel::Dim, now);
                    false
                } else {
                    self.peek_until = None;
                    self.asleep = true;
                    self.device.set_level(BacklightLevel::Off, now);
                    true
                }
            }
        }
    }

    /// Consumes a screen tap while asleep to wake the display in warm Dim mode
    /// for `PEEK_DURATION` without opening the pause menu. Returns `true` if
    /// this tap woke the display from sleep.
    pub(crate) fn wake_for_peek(&mut self, now: Instant) -> bool {
        if !self.asleep {
            return false;
        }
        self.peek_until = Some(now + self.peek_duration);
        self.asleep = false;
        self.device.set_level(BacklightLevel::Dim, now);
        true
    }

    /// Grants a warm Dim wake window after the user explicitly starts a Clock
    /// activity (Play as Duck, Event preview, Art Studio trial) from the Pause
    /// menu during Screen off Bedtime.
    pub(crate) fn wake_for_activity(&mut self, now: Instant) {
        self.peek_until = Some(now + ACTIVITY_PEEK_DURATION);
        self.asleep = false;
        self.device.set_level(BacklightLevel::Dim, now);
    }

    /// Unconditionally restores full brightness (used when leaving Clock or on shutdown).
    pub(crate) fn wake_full(&mut self) {
        self.peek_until = None;
        self.asleep = false;
        self.device.set_level(BacklightLevel::Full, Instant::now());
    }

    #[cfg(test)]
    pub(crate) fn is_asleep(&self) -> bool {
        self.asleep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeBacklight {
        levels: Vec<BacklightLevel>,
    }

    impl BacklightDevice for FakeBacklight {
        fn set_level(&mut self, level: BacklightLevel, _now: Instant) {
            if self.levels.last().copied() != Some(level) {
                self.levels.push(level);
            }
        }
    }

    #[test]
    fn screen_off_sleeps_immediately_peeks_on_tap_returns_to_sleep_and_wakes_in_morning() {
        let start = Instant::now();
        let mut ctrl =
            BedtimeScreenController::with_device(FakeBacklight::default(), Duration::from_secs(20));

        // Booting during Bedtime with usable time enters sleep right away.
        assert!(ctrl.sync(ClockBedtimeMode::ScreenOff, true, false, false, start));
        assert!(ctrl.is_asleep());
        assert_eq!(ctrl.device.levels, vec![BacklightLevel::Off]);

        // First tap wakes in Dim mode without opening the pause menu.
        assert!(ctrl.wake_for_peek(start + Duration::from_secs(5)));
        assert!(!ctrl.is_asleep());
        assert_eq!(
            ctrl.device.levels,
            vec![BacklightLevel::Off, BacklightLevel::Dim]
        );

        // Second tap while already peeking is NOT consumed (allows opening menu).
        assert!(!ctrl.wake_for_peek(start + Duration::from_secs(6)));

        // Remains awake in Dim during the 20s peek window.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            false,
            start + Duration::from_secs(24),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Dim));

        // Returns to sleep once peek expires.
        assert!(ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            false,
            start + Duration::from_secs(25),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Off));

        // OTA postpone countdown wakes gently in Dim without blinding the room.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            true,
            start + Duration::from_secs(28),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Dim));

        // Opening a menu or OTA install fence immediately restores Full brightness.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            true,
            false,
            start + Duration::from_secs(30),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Full));

        // Ordinary Resume (closing menu without activity) sleeps again immediately.
        assert!(ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            false,
            start + Duration::from_secs(35),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Off));

        // Explicitly starting an activity keeps the display gently awake in Dim.
        ctrl.wake_for_activity(start + Duration::from_secs(36));
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            false,
            start + Duration::from_secs(60),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Dim));
        assert!(ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            false,
            start + Duration::from_secs(82),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Off));

        // Morning wake (or unknown time) immediately wakes to Full brightness.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            false,
            false,
            false,
            start + Duration::from_secs(90),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Full));
    }

    #[test]
    fn sysfs_u32_writer_issues_single_write_call_accepted_by_kernel_kstrtoul() {
        /// Emulates Linux sysfs `brightness_store()` (`kstrtoul()`), which
        /// parses every `write()` call independently and rejects a standalone `"\n"`.
        #[derive(Default)]
        struct StrictSysfsAttr {
            writes: Vec<Vec<u8>>,
        }

        impl Write for StrictSysfsAttr {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                let text = std::str::from_utf8(buf)
                    .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
                let trimmed = text.trim_end_matches('\n');
                if trimmed.is_empty() || trimmed.parse::<u32>().is_err() {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
                }
                self.writes.push(buf.to_vec());
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut attr = StrictSysfsAttr::default();
        SysfsBacklight::write_sysfs_u32(&mut attr, 0).expect("single write must succeed");
        SysfsBacklight::write_sysfs_u32(&mut attr, 1).expect("single write must succeed");
        SysfsBacklight::write_sysfs_u32(&mut attr, 255).expect("single write must succeed");
        assert_eq!(
            attr.writes,
            vec![b"0\n".to_vec(), b"1\n".to_vec(), b"255\n".to_vec()]
        );
    }

    #[test]
    fn sysfs_backlight_handles_binary_hyperpixel_pwm_dimming_and_drop_restore() {
        let now = Instant::now();
        // Binary HyperPixel backlight (max_brightness = 1).
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("max_brightness"), "1\n").unwrap();
        fs::write(dir.path().join("brightness"), "1\n").unwrap();
        fs::write(dir.path().join("bl_power"), "4\n").unwrap();

        {
            let mut bl = SysfsBacklight::at(dir.path().to_path_buf());
            bl.set_level(BacklightLevel::Off, now);
            assert_eq!(
                fs::read_to_string(dir.path().join("brightness"))
                    .unwrap()
                    .trim(),
                "0"
            );
            assert_eq!(bl.last_applied, Some(BacklightLevel::Off));

            // Waking into Dim on binary backlight sets brightness=1 and unblanks bl_power=0.
            bl.set_level(BacklightLevel::Dim, now);
            assert_eq!(
                fs::read_to_string(dir.path().join("brightness"))
                    .unwrap()
                    .trim(),
                "1"
            );
            assert_eq!(
                fs::read_to_string(dir.path().join("bl_power"))
                    .unwrap()
                    .trim(),
                "0"
            );
            // Dropping while Off restores Full brightness so screen never strands dark.
            bl.set_level(BacklightLevel::Off, now);
            assert_eq!(
                fs::read_to_string(dir.path().join("brightness"))
                    .unwrap()
                    .trim(),
                "0"
            );
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("brightness"))
                .unwrap()
                .trim(),
            "1"
        );

        // Future PWM-capable backlight (#737, max_brightness = 255).
        let pwm_dir = tempfile::tempdir().unwrap();
        fs::write(pwm_dir.path().join("max_brightness"), "255\n").unwrap();
        fs::write(pwm_dir.path().join("brightness"), "255\n").unwrap();
        let mut pwm = SysfsBacklight::at(pwm_dir.path().to_path_buf());
        pwm.set_level(BacklightLevel::Dim, now);
        let dim_val: u32 = fs::read_to_string(pwm_dir.path().join("brightness"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            (1..=64).contains(&dim_val),
            "expected low PWM dim step, got {dim_val}"
        );
        pwm.set_level(BacklightLevel::Full, now);
        assert_eq!(
            fs::read_to_string(pwm_dir.path().join("brightness"))
                .unwrap()
                .trim(),
            "255"
        );
    }

    #[test]
    fn sysfs_backlight_recovers_after_transient_max_brightness_and_bl_power_errors() {
        let start = Instant::now();
        let dir = tempfile::tempdir().unwrap();
        let max_path = dir.path().join("max_brightness");
        let brightness_path = dir.path().join("brightness");
        let bl_power_path = dir.path().join("bl_power");
        fs::write(&max_path, "1\n").unwrap();
        fs::write(&brightness_path, "1\n").unwrap();
        fs::write(&bl_power_path, "0\n").unwrap();

        let mut bl = SysfsBacklight::at(dir.path().to_path_buf());
        bl.set_level(BacklightLevel::Off, start);
        assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "0");

        // Simulate transient missing max_brightness during a wake attempt.
        fs::remove_file(&max_path).unwrap();
        bl.set_level(BacklightLevel::Full, start + Duration::from_millis(100));
        assert_eq!(bl.last_applied, Some(BacklightLevel::Off));
        assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "0");

        // Once max_brightness returns, retry after backoff wakes the screen to Full.
        fs::write(&max_path, "1\n").unwrap();
        bl.set_level(BacklightLevel::Full, start + Duration::from_millis(200));
        assert_eq!(
            fs::read_to_string(&brightness_path).unwrap().trim(),
            "0",
            "bounded retry backoff avoids 60 Hz spam within the backoff window"
        );
        bl.set_level(BacklightLevel::Full, start + Duration::from_secs(2));
        assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "1");
        assert_eq!(bl.last_applied, Some(BacklightLevel::Full));

        // Simulate bl_power stuck blanked and temporarily unwritable.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            bl.set_level(BacklightLevel::Off, start + Duration::from_secs(3));
            fs::write(&bl_power_path, "4\n").unwrap();
            fs::set_permissions(&bl_power_path, fs::Permissions::from_mode(0o444)).unwrap();

            bl.set_level(BacklightLevel::Full, start + Duration::from_secs(4));
            assert_eq!(
                bl.last_applied,
                Some(BacklightLevel::Off),
                "bl_power unblank error must prevent caching Full"
            );

            fs::set_permissions(&bl_power_path, fs::Permissions::from_mode(0o644)).unwrap();
            bl.set_level(BacklightLevel::Full, start + Duration::from_secs(6));
            assert_eq!(fs::read_to_string(&bl_power_path).unwrap().trim(), "0");
            assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "1");
            assert_eq!(bl.last_applied, Some(BacklightLevel::Full));
        }
    }

    #[test]
    fn direct_screen_off_sync_never_flashes_full_when_backlight_starts_off() {
        let start = Instant::now();
        let dir = tempfile::tempdir().unwrap();
        let brightness_path = dir.path().join("brightness");
        fs::write(dir.path().join("max_brightness"), "1\n").unwrap();
        fs::write(&brightness_path, "0\n").unwrap();

        let mut controls = crate::host::ScenarioControls::default();
        // Clearing controls before direct scenario launch must not force a Full flash.
        controls.clear();
        assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "0");

        let mut ctrl = BedtimeScreenController::with_device(
            SysfsBacklight::at(dir.path().to_path_buf()),
            PEEK_DURATION,
        );
        assert!(ctrl.sync(ClockBedtimeMode::ScreenOff, true, false, false, start));
        assert_eq!(fs::read_to_string(&brightness_path).unwrap().trim(), "0");
        // Explicitly drop ctrl after returning to Full to avoid touching tempdir post-assert.
        ctrl.wake_full();
    }

    #[test]
    fn slint_clock_tap_to_peek_wakes_without_pausing_and_resets_latch_on_drag_out_or_right_click() {
        use slint::ComponentHandle;
        use slint::platform::{PointerEventButton, WindowEvent};
        use std::rc::Rc;
        use std::sync::{Arc, Mutex};

        struct TestPlatform(Instant);
        impl slint::platform::Platform for TestPlatform {
            fn create_window_adapter(
                &self,
            ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
                Ok(
                    slint::platform::software_renderer::MinimalSoftwareWindow::new(
                        slint::platform::software_renderer::RepaintBufferType::ReusedBuffer,
                    ),
                )
            }
            fn duration_since_start(&self) -> Duration {
                self.0.elapsed()
            }
        }
        let _ = slint::platform::set_platform(Box::new(TestPlatform(Instant::now())));
        let window = crate::MainWindow::new().unwrap();
        window
            .window()
            .set_size(slint::LogicalSize::new(800.0, 480.0));

        let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let peek_events = Arc::clone(&events);
        let weak = window.as_weak();
        window.on_clock_bedtime_peek(move || {
            peek_events.lock().unwrap().push("peek");
            if let Some(w) = weak.upgrade() {
                w.set_clock_bedtime_asleep(false);
            }
        });
        let key_events = Arc::clone(&events);
        window.on_keyboard_action(move |code, _| {
            if code == 8 {
                key_events.lock().unwrap().push("pause");
            }
        });

        window.set_launcher_scenario("clock".into());
        window.set_launcher_visible(false);
        window.set_ingame_menu_visible(false);
        window.set_clock_bedtime_asleep(true);
        window.show().unwrap();
        window.window().take_snapshot().unwrap();

        let inside = slint::LogicalPosition::new(400.0, 240.0);
        let outside = slint::LogicalPosition::new(900.0, 600.0);
        let tap = |w: &crate::MainWindow| {
            w.window().dispatch_event(WindowEvent::PointerPressed {
                position: inside,
                button: PointerEventButton::Left,
            });
            w.window().dispatch_event(WindowEvent::PointerReleased {
                position: inside,
                button: PointerEventButton::Left,
            });
        };

        // 1. Ordinary tap while asleep: wakes into Dim peek WITHOUT opening pause menu.
        tap(&window);
        assert!(!window.get_clock_bedtime_asleep());
        assert_eq!(*events.lock().unwrap(), vec!["peek"]);

        // Second tap while awake opens pause menu normally.
        window.window().take_snapshot().unwrap();
        tap(&window);
        assert_eq!(*events.lock().unwrap(), vec!["peek", "pause"]);

        // 2. Press inside while asleep, drag outside and release: wakes screen and
        //    clears the wake latch so the very next ordinary tap opens pause.
        events.lock().unwrap().clear();
        window.set_clock_bedtime_asleep(true);
        window.window().take_snapshot().unwrap();
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: inside,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position: outside });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: outside,
                button: PointerEventButton::Left,
            });
        assert!(!window.get_clock_bedtime_asleep());
        assert_eq!(*events.lock().unwrap(), vec!["peek"]);

        window.window().take_snapshot().unwrap();
        tap(&window);
        assert_eq!(*events.lock().unwrap(), vec!["peek", "pause"]);

        // 3. Right-click while asleep wakes screen without leaving a stale latch.
        events.lock().unwrap().clear();
        window.set_clock_bedtime_asleep(true);
        window.window().take_snapshot().unwrap();
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: inside,
            button: PointerEventButton::Right,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: inside,
                button: PointerEventButton::Right,
            });
        assert!(!window.get_clock_bedtime_asleep());
        assert_eq!(*events.lock().unwrap(), vec!["peek"]);

        window.window().take_snapshot().unwrap();
        tap(&window);
        assert_eq!(*events.lock().unwrap(), vec!["peek", "pause"]);
    }
}
