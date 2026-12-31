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
const DEFAULT_BACKLIGHT_DIR: &str = "/sys/class/backlight/backlight";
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
    fn set_level(&mut self, level: BacklightLevel);
}

/// Sysfs backlight driver bound to `/sys/class/backlight/backlight`.
pub(crate) struct SysfsBacklight {
    dir: PathBuf,
    last_level: Option<BacklightLevel>,
    logged_error: bool,
}

impl SysfsBacklight {
    pub(crate) fn system() -> Self {
        Self::at(backlight_dir())
    }

    pub(crate) fn at(dir: PathBuf) -> Self {
        Self {
            dir,
            last_level: None,
            logged_error: false,
        }
    }

    fn read_max_brightness(&self) -> Option<u32> {
        let raw = fs::read_to_string(self.dir.join("max_brightness")).ok()?;
        raw.trim().parse::<u32>().ok().filter(|&v| v > 0)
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

    fn write_value(path: &Path, value: u32) -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).open(path)?;
        writeln!(file, "{value}")
    }
}

impl BacklightDevice for SysfsBacklight {
    fn set_level(&mut self, level: BacklightLevel) {
        if self.last_level == Some(level) {
            return;
        }
        let Some(max_brightness) = self.read_max_brightness() else {
            // Desktop, HDMI, Picade, and test hosts have no backlight sysfs node.
            self.last_level = Some(level);
            return;
        };
        let brightness_path = self.dir.join("brightness");
        let target = Self::target_brightness(level, max_brightness);
        // Ensure bl_power stays unblanked (0) on wake so brightness takes effect.
        if level != BacklightLevel::Off {
            let bl_power_path = self.dir.join("bl_power");
            if let Ok(raw) = fs::read_to_string(&bl_power_path)
                && raw.trim() != "0"
            {
                let _ = Self::write_value(&bl_power_path, 0);
            }
        }
        match Self::write_value(&brightness_path, target) {
            Ok(()) => {
                self.last_level = Some(level);
                self.logged_error = false;
            }
            Err(error) => {
                if !self.logged_error {
                    tracing::warn!(
                        %error,
                        path = %brightness_path.display(),
                        target,
                        "could not update display backlight brightness"
                    );
                    self.logged_error = true;
                }
            }
        }
    }
}

impl Drop for SysfsBacklight {
    fn drop(&mut self) {
        if self
            .last_level
            .is_some_and(|level| level != BacklightLevel::Full)
        {
            self.set_level(BacklightLevel::Full);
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
    /// state and whether any menu/overlay/install fence is visible.
    /// Returns `true` when the screen is currently asleep (`Screen off` and not peeking).
    pub(crate) fn sync(
        &mut self,
        mode: ClockBedtimeMode,
        bedtime_active: bool,
        overlay_or_menu_open: bool,
        now: Instant,
    ) -> bool {
        if overlay_or_menu_open || !bedtime_active {
            self.peek_until = None;
            self.asleep = false;
            self.device.set_level(BacklightLevel::Full);
            return false;
        }
        match mode {
            ClockBedtimeMode::Off => {
                self.peek_until = None;
                self.asleep = false;
                self.device.set_level(BacklightLevel::Full);
                false
            }
            ClockBedtimeMode::Dim => {
                self.peek_until = None;
                self.asleep = false;
                self.device.set_level(BacklightLevel::Dim);
                false
            }
            ClockBedtimeMode::ScreenOff => {
                if self.peek_until.is_some_and(|until| now < until) {
                    self.asleep = false;
                    self.device.set_level(BacklightLevel::Dim);
                    false
                } else {
                    self.peek_until = None;
                    self.asleep = true;
                    self.device.set_level(BacklightLevel::Off);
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
        self.device.set_level(BacklightLevel::Dim);
        true
    }

    /// Unconditionally restores full brightness (used when leaving Clock or on shutdown).
    pub(crate) fn wake_full(&mut self) {
        self.peek_until = None;
        self.asleep = false;
        self.device.set_level(BacklightLevel::Full);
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
        fn set_level(&mut self, level: BacklightLevel) {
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
        assert!(ctrl.sync(ClockBedtimeMode::ScreenOff, true, false, start));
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
            start + Duration::from_secs(24),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Dim));

        // Returns to sleep once peek expires.
        assert!(ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            start + Duration::from_secs(25),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Off));

        // Opening a menu or OTA install fence immediately restores Full brightness.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            true,
            start + Duration::from_secs(30),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Full));

        // Closing menu during Bedtime sleeps again.
        assert!(ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            true,
            false,
            start + Duration::from_secs(35),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Off));

        // Morning wake (or unknown time) immediately wakes to Full brightness.
        assert!(!ctrl.sync(
            ClockBedtimeMode::ScreenOff,
            false,
            false,
            start + Duration::from_secs(40),
        ));
        assert_eq!(ctrl.device.levels.last(), Some(&BacklightLevel::Full));
    }

    #[test]
    fn sysfs_backlight_handles_binary_hyperpixel_pwm_dimming_and_drop_restore() {
        // Binary HyperPixel backlight (max_brightness = 1).
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("max_brightness"), "1\n").unwrap();
        fs::write(dir.path().join("brightness"), "1\n").unwrap();
        fs::write(dir.path().join("bl_power"), "4\n").unwrap();

        {
            let mut bl = SysfsBacklight::at(dir.path().to_path_buf());
            bl.set_level(BacklightLevel::Off);
            assert_eq!(
                fs::read_to_string(dir.path().join("brightness"))
                    .unwrap()
                    .trim(),
                "0"
            );
            // Waking into Dim on binary backlight sets brightness=1 and unblanks bl_power=0.
            bl.set_level(BacklightLevel::Dim);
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
            bl.set_level(BacklightLevel::Off);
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
        pwm.set_level(BacklightLevel::Dim);
        let dim_val: u32 = fs::read_to_string(pwm_dir.path().join("brightness"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            (1..=64).contains(&dim_val),
            "expected low PWM dim step, got {dim_val}"
        );
        pwm.set_level(BacklightLevel::Full);
        assert_eq!(
            fs::read_to_string(pwm_dir.path().join("brightness"))
                .unwrap()
                .trim(),
            "255"
        );
    }

    #[test]
    fn slint_clock_tap_to_peek_wakes_without_pausing_and_second_tap_opens_pause_menu() {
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

        let tap = |w: &crate::MainWindow| {
            let pos = slint::LogicalPosition::new(400.0, 240.0);
            w.window().dispatch_event(WindowEvent::PointerPressed {
                position: pos,
                button: PointerEventButton::Left,
            });
            w.window().dispatch_event(WindowEvent::PointerReleased {
                position: pos,
                button: PointerEventButton::Left,
            });
        };

        // Tap 1 while asleep: wakes into Dim peek WITHOUT opening pause menu.
        tap(&window);
        assert!(!window.get_clock_bedtime_asleep());
        assert_eq!(*events.lock().unwrap(), vec!["peek"]);

        // Tap 2 while awake (peeking): opens pause menu normally.
        window.window().take_snapshot().unwrap();
        tap(&window);
        assert_eq!(*events.lock().unwrap(), vec!["peek", "pause"]);
    }
}
