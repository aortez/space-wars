//! Confirmed device Restart and Shut Down controls inside System (#1282).
//!
//! Power transitions are executed through `engine-os-manager`'s authenticated
//! local socket (never via sudo) and require explicit two-step confirmation
//! with `Cancel` focused by default.
use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, SharedString, Timer, TimerMode};
#[cfg(all(target_os = "linux", not(feature = "pi-kiosk")))]
use spacewars_control::device_time::request_power_for_owner;
use spacewars_control::device_time::{DevicePowerAction, request_power};
use spacewars_control::{UiAction, UiControl};

use crate::{MainWindow, ui_navigation};

pub(crate) const SYSTEM_POWER_FOCUS_INDEX: i32 = 12;
const POWER_TIMEOUT: Duration = Duration::from_secs(6);
const UI_WAIT_LIMIT: Duration = Duration::from_secs(8);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

type PowerExchange =
    Arc<dyn Fn(DevicePowerAction) -> Result<DevicePowerAction, String> + Send + Sync>;

struct PowerState {
    busy: bool,
    generation: u64,
    pending_deadline: Option<Instant>,
    wait_limit: Duration,
    confirm_action: Option<DevicePowerAction>,
    last_selected_action: DevicePowerAction,
    request_tx: mpsc::SyncSender<(u64, DevicePowerAction)>,
    response_rx: mpsc::Receiver<(u64, Result<DevicePowerAction, String>)>,
    poll_timer: Timer,
}

pub(crate) fn install(window: &MainWindow) -> io::Result<()> {
    let exchange: PowerExchange = Arc::new(live_power_exchange);
    install_with_exchange(window, exchange, UI_WAIT_LIMIT)
}

fn live_power_exchange(action: DevicePowerAction) -> Result<DevicePowerAction, String> {
    let path = status_socket_path();
    #[cfg(all(target_os = "linux", not(feature = "pi-kiosk")))]
    let result = if allow_non_root_test_socket() {
        request_power_for_owner(&path, None, POWER_TIMEOUT, action)
    } else {
        request_power(&path, POWER_TIMEOUT, action)
    };
    #[cfg(not(all(target_os = "linux", not(feature = "pi-kiosk"))))]
    let result = request_power(&path, POWER_TIMEOUT, action);
    result.map_err(friendly_error)
}

fn status_socket_path() -> PathBuf {
    #[cfg(feature = "pi-kiosk")]
    {
        PathBuf::from(spacewars_control::device_time::STATUS_SOCKET)
    }
    #[cfg(not(feature = "pi-kiosk"))]
    {
        std::env::var_os("SPACEWARS_DEVICE_STATUS_SOCKET")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(spacewars_control::device_time::STATUS_SOCKET))
    }
}

#[cfg(all(target_os = "linux", not(feature = "pi-kiosk")))]
fn allow_non_root_test_socket() -> bool {
    std::env::var_os("SPACEWARS_DEVICE_STATUS_SOCKET").is_some_and(|v| !v.is_empty())
        && std::env::var_os("SPACEWARS_DEVICE_STATUS_ALLOW_CURRENT_UID").is_some_and(|v| v == "1")
}

fn friendly_error(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::Unsupported => {
            "Power controls require the device service.".into()
        }
        io::ErrorKind::PermissionDenied => "Device service owner check failed.".into(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            "Device service did not respond in time.".into()
        }
        _ => error.to_string(),
    }
}

fn install_with_exchange(
    window: &MainWindow,
    exchange: PowerExchange,
    wait_limit: Duration,
) -> io::Result<()> {
    let (request_tx, request_rx) = mpsc::sync_channel::<(u64, DevicePowerAction)>(2);
    let (response_tx, response_rx) = mpsc::channel::<(u64, Result<DevicePowerAction, String>)>();
    thread::Builder::new()
        .name("power-controls".into())
        .spawn(move || {
            while let Ok((generation, action)) = request_rx.recv() {
                let result = exchange(action);
                if response_tx.send((generation, result)).is_err() {
                    break;
                }
            }
        })?;

    let state = Rc::new(RefCell::new(PowerState {
        busy: false,
        generation: 0,
        pending_deadline: None,
        wait_limit,
        confirm_action: None,
        last_selected_action: DevicePowerAction::Restart,
        request_tx,
        response_rx,
        poll_timer: Timer::default(),
    }));

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_open(move || {
            let Some(window) = weak.upgrade() else { return };
            if window.get_launcher_busy()
                || window.get_install_fenced()
                || (!window.get_launcher_visible() && !window.get_ingame_menu_visible())
            {
                return;
            }
            window.set_sound_focus_index(SYSTEM_POWER_FOCUS_INDEX);
            {
                let mut s = state.borrow_mut();
                if !s.busy {
                    s.confirm_action = None;
                    window.set_power_confirm_action("".into());
                    window.set_power_prompt("".into());
                    window.set_power_confirm_label("".into());
                    window.set_power_status("".into());
                    window.set_power_error(false);
                    window.set_power_busy(false);
                    window.set_power_focus_index(0);
                }
            }
            window.set_power_visible(true);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_close(move || {
            let Some(window) = weak.upgrade() else { return };
            if state.borrow().busy {
                return;
            }
            state.borrow_mut().confirm_action = None;
            clear_confirm_ui(&window);
            window.set_power_visible(false);
            window.set_sound_focus_index(SYSTEM_POWER_FOCUS_INDEX);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_choose(move |action_name| {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_power_visible() || window.get_install_fenced() {
                return;
            }
            let Some(action) = DevicePowerAction::parse(action_name.as_str()) else {
                return;
            };
            let mut s = state.borrow_mut();
            if s.busy {
                return;
            }
            s.confirm_action = Some(action);
            s.last_selected_action = action;
            window.set_power_confirm_action(action.as_str().into());
            window.set_power_prompt(
                match action {
                    DevicePowerAction::Restart => "Restart this device now?",
                    DevicePowerAction::ShutDown => {
                        "Shut down this device? Unplug and replug power to turn it back on."
                    }
                }
                .into(),
            );
            window.set_power_confirm_label(
                match action {
                    DevicePowerAction::Restart => "Confirm Restart",
                    DevicePowerAction::ShutDown => "Confirm Shut Down",
                }
                .into(),
            );
            window.set_power_status("".into());
            window.set_power_error(false);
            // Focus Cancel by default so an accidental double-press never powers off.
            window.set_power_focus_index(0);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_cancel_confirm(move || {
            let Some(window) = weak.upgrade() else { return };
            let mut s = state.borrow_mut();
            if s.busy {
                return;
            }
            s.confirm_action = None;
            let focus = match s.last_selected_action {
                DevicePowerAction::Restart => 0,
                DevicePowerAction::ShutDown => 1,
            };
            clear_confirm_ui(&window);
            window.set_power_focus_index(focus);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_confirm(move || {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_power_visible() || window.get_install_fenced() {
                return;
            }
            let action = {
                let mut s = state.borrow_mut();
                if s.busy {
                    return;
                }
                let Some(action) = s.confirm_action else {
                    return;
                };
                let next_gen = s.generation.wrapping_add(1);
                if let Err(err) = s.request_tx.try_send((next_gen, action)) {
                    let msg = match err {
                        mpsc::TrySendError::Full(_) => "Power worker is busy; try again.",
                        mpsc::TrySendError::Disconnected(_) => "Power worker stopped unexpectedly.",
                    };
                    s.confirm_action = None;
                    clear_confirm_ui(&window);
                    window.set_power_error(true);
                    window.set_power_status(msg.into());
                    window.set_power_focus_index(0);
                    return;
                }
                s.generation = next_gen;
                s.busy = true;
                s.pending_deadline = Some(Instant::now() + s.wait_limit);
                action
            };
            window.set_power_busy(true);
            window.set_power_error(false);
            window.set_power_status(
                match action {
                    DevicePowerAction::Restart => "Restarting device...",
                    DevicePowerAction::ShutDown => "Shutting down device...",
                }
                .into(),
            );
            start_poll_timer(&window, Rc::clone(&state));
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        window.on_power_visibility_changed(move || {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_power_visible() {
                let mut s = state.borrow_mut();
                if !s.busy {
                    s.confirm_action = None;
                    clear_confirm_ui(&window);
                }
            }
        });
    }

    Ok(())
}

fn recover_from_failure(
    window: &MainWindow,
    state: &mut PowerState,
    message: impl Into<SharedString>,
) {
    state.poll_timer.stop();
    state.busy = false;
    state.pending_deadline = None;
    state.confirm_action = None;
    clear_confirm_ui(window);
    window.set_power_busy(false);
    window.set_power_error(true);
    window.set_power_status(message.into());
    window.set_power_focus_index(0);
}

fn start_poll_timer(window: &MainWindow, state: Rc<RefCell<PowerState>>) {
    let weak = window.as_weak();
    let poll_state = Rc::clone(&state);
    state
        .borrow()
        .poll_timer
        .start(TimerMode::Repeated, POLL_INTERVAL, move || {
            let Some(window) = weak.upgrade() else {
                poll_state.borrow().poll_timer.stop();
                return;
            };
            let mut s = poll_state.borrow_mut();
            loop {
                match s.response_rx.try_recv() {
                    Ok((generation, reply)) => {
                        if generation != s.generation {
                            continue;
                        }
                        match reply {
                            Ok(action) => {
                                s.poll_timer.stop();
                                s.pending_deadline = None;
                                // Keep busy=true so the user cannot issue a second request while
                                // PID 1 is stopping services for reboot/poweroff.
                                window.set_power_busy(true);
                                window.set_power_error(false);
                                window.set_power_status(
                                    match action {
                                        DevicePowerAction::Restart => {
                                            "Restart requested. Please wait..."
                                        }
                                        DevicePowerAction::ShutDown => {
                                            "Shut down requested. Please wait..."
                                        }
                                    }
                                    .into(),
                                );
                            }
                            Err(message) => {
                                recover_from_failure(&window, &mut s, message);
                            }
                        }
                        return;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        recover_from_failure(&window, &mut s, "Power worker stopped unexpectedly.");
                        return;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        if s.pending_deadline.is_some_and(|d| Instant::now() >= d) {
                            recover_from_failure(
                                &window,
                                &mut s,
                                "Device service did not respond in time.",
                            );
                        }
                        return;
                    }
                }
            }
        });
}

fn clear_confirm_ui(window: &MainWindow) {
    window.set_power_confirm_action("".into());
    window.set_power_prompt("".into());
    window.set_power_confirm_label("".into());
}

fn is_confirming(window: &MainWindow) -> bool {
    !window.get_power_confirm_action().is_empty()
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    if !window.get_power_visible() || window.get_install_fenced() || window.get_power_busy() {
        return;
    }
    if is_confirming(window) {
        let index = window.get_power_focus_index();
        match action {
            UiAction::Up | UiAction::Down | UiAction::Left | UiAction::Right => {
                window.set_power_focus_index(ui_navigation::moved_selection(
                    index,
                    2,
                    if matches!(action, UiAction::Up | UiAction::Left) {
                        -1
                    } else {
                        1
                    },
                ));
            }
            UiAction::Confirm => match index {
                1 => window.invoke_power_confirm(),
                _ => window.invoke_power_cancel_confirm(),
            },
            UiAction::Back | UiAction::Controls => window.invoke_power_cancel_confirm(),
            UiAction::Start => {
                window.invoke_power_cancel_confirm();
                window.invoke_power_close();
                window.set_sound_visible(false);
                if !window.get_launcher_visible() {
                    window.invoke_ingame_resume();
                }
            }
        }
        return;
    }

    let index = window.get_power_focus_index();
    match action {
        UiAction::Up | UiAction::Down => {
            window.set_power_focus_index(ui_navigation::moved_selection(
                index,
                3,
                if action == UiAction::Up { -1 } else { 1 },
            ));
        }
        UiAction::Confirm => match index {
            0 => window.invoke_power_choose("restart".into()),
            1 => window.invoke_power_choose("shut-down".into()),
            _ => window.invoke_power_close(),
        },
        UiAction::Back | UiAction::Controls => window.invoke_power_close(),
        UiAction::Start => {
            window.invoke_power_close();
            window.set_sound_visible(false);
            if !window.get_launcher_visible() {
                window.invoke_ingame_resume();
            }
        }
        _ => {}
    }
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    let enabled = !window.get_power_busy() && !window.get_install_fenced();
    if is_confirming(window) {
        let confirm_label = window.get_power_confirm_label();
        vec![
            UiControl::new("power.cancel", "Cancel", enabled),
            UiControl::new(
                "power.confirm",
                if confirm_label.is_empty() {
                    "Confirm"
                } else {
                    confirm_label.as_str()
                },
                enabled,
            ),
        ]
    } else {
        vec![
            UiControl::new("power.restart", "Restart", enabled),
            UiControl::new("power.shutdown", "Shut Down", enabled),
            UiControl::new("power.back", "Back", enabled),
        ]
    }
}

pub(crate) fn selected_control(window: &MainWindow) -> Option<String> {
    let index = window.get_power_focus_index();
    if is_confirming(window) {
        Some(
            match index {
                1 => "power.confirm",
                _ => "power.cancel",
            }
            .into(),
        )
    } else {
        Some(
            match index {
                0 => "power.restart",
                1 => "power.shutdown",
                _ => "power.back",
            }
            .into(),
        )
    }
}

pub(crate) fn activate(window: &MainWindow, control_id: &str) -> bool {
    if !window.get_power_visible() || window.get_install_fenced() || window.get_power_busy() {
        return false;
    }
    if is_confirming(window) {
        match control_id {
            "power.cancel" => {
                window.set_power_focus_index(0);
                window.invoke_power_cancel_confirm();
                true
            }
            "power.confirm" => {
                window.set_power_focus_index(1);
                window.invoke_power_confirm();
                true
            }
            _ => false,
        }
    } else {
        match control_id {
            "power.restart" => {
                window.set_power_focus_index(0);
                window.invoke_power_choose("restart".into());
                true
            }
            "power.shutdown" => {
                window.set_power_focus_index(1);
                window.invoke_power_choose("shut-down".into());
                true
            }
            "power.back" => {
                window.set_power_focus_index(2);
                window.invoke_power_close();
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::sync::Mutex;

    struct TestPlatform {
        started: Instant,
    }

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
            self.started.elapsed()
        }
    }

    fn test_window() -> MainWindow {
        // Slint's platform registry is thread-local, so every test thread must
        // install TestPlatform independently for parallel headless runs.
        let _ = slint::platform::set_platform(Box::new(TestPlatform {
            started: Instant::now(),
        }));
        let window = MainWindow::new().unwrap();
        window
            .window()
            .set_size(slint::LogicalSize::new(800.0, 480.0));
        window
    }

    fn tap(window: &MainWindow, x: f32, y: f32) {
        let position = slint::LogicalPosition::new(x, y);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
    }

    fn pump_until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !predicate() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for power UI state"
            );
            slint::platform::update_timers_and_animations();
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn restart_and_shutdown_require_confirmation_default_to_cancel_and_preserve_paused_session() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&calls);
        let exchange: PowerExchange = Arc::new(move |action| {
            seen.lock().unwrap().push(action);
            Ok(action)
        });

        let window = test_window();
        install_with_exchange(&window, exchange, UI_WAIT_LIMIT).unwrap();
        window.set_ingame_menu_visible(true);
        window.set_sound_visible(true);
        window.set_sound_focus_index(0);

        window.invoke_power_open();
        assert!(window.get_power_visible());
        assert_eq!(window.get_sound_focus_index(), SYSTEM_POWER_FOCUS_INDEX);
        assert_eq!(selected_control(&window).as_deref(), Some("power.restart"));

        // Selecting Shut Down enters confirmation with Cancel focused by default.
        assert!(activate(&window, "power.shutdown"));
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(selected_control(&window).as_deref(), Some("power.cancel"));
        assert!(window.get_power_prompt().contains("Unplug"));

        // An accidental Confirm on the default focus cancels safely without calling the service.
        handle_action(&window, UiAction::Confirm);
        assert!(calls.lock().unwrap().is_empty());
        assert_eq!(selected_control(&window).as_deref(), Some("power.shutdown"));

        // Back closes Power and leaves System open (paused game stays paused).
        handle_action(&window, UiAction::Back);
        assert!(!window.get_power_visible());
        assert!(window.get_sound_visible());
        assert!(window.get_ingame_menu_visible());
        assert_eq!(window.get_sound_focus_index(), SYSTEM_POWER_FOCUS_INDEX);

        // Reopen, choose Restart, move focus to Confirm, and confirm.
        window.invoke_power_open();
        handle_action(&window, UiAction::Confirm);
        assert_eq!(selected_control(&window).as_deref(), Some("power.cancel"));
        handle_action(&window, UiAction::Right);
        assert_eq!(selected_control(&window).as_deref(), Some("power.confirm"));
        handle_action(&window, UiAction::Confirm);
        assert!(window.get_power_busy());

        pump_until(|| window.get_power_status().contains("Restart requested"));
        assert_eq!(*calls.lock().unwrap(), vec![DevicePowerAction::Restart]);
        // Duplicate confirm while busy does nothing.
        handle_action(&window, UiAction::Confirm);
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn service_refusal_and_worker_timeout_recover_to_idle_with_navigation_restored() {
        let exchange: PowerExchange = Arc::new(|_| {
            Err("an update or recovery operation is in progress; wait for it to finish".into())
        });
        let window = test_window();
        install_with_exchange(&window, exchange, UI_WAIT_LIMIT).unwrap();
        window.set_launcher_visible(true);
        window.set_sound_visible(true);

        window.invoke_power_open();
        assert!(activate(&window, "power.restart"));
        assert!(activate(&window, "power.confirm"));
        assert!(window.get_power_busy());

        pump_until(|| !window.get_power_busy());
        assert!(window.get_power_error());
        assert!(window.get_power_status().contains("update or recovery"));
        assert_eq!(selected_control(&window).as_deref(), Some("power.restart"));

        // Bounded UI timeout recovers if the worker stalls instead of hanging Back forever.
        let stalled: PowerExchange = Arc::new(|_| {
            thread::sleep(Duration::from_millis(400));
            Ok(DevicePowerAction::Restart)
        });
        let window2 = test_window();
        install_with_exchange(&window2, stalled, Duration::from_millis(120)).unwrap();
        window2.set_launcher_visible(true);
        window2.set_sound_visible(true);
        window2.invoke_power_open();
        assert!(activate(&window2, "power.restart"));
        assert!(activate(&window2, "power.confirm"));
        assert!(window2.get_power_busy());

        pump_until(|| !window2.get_power_busy());
        assert!(window2.get_power_error());
        assert!(window2.get_power_status().contains("did not respond"));
        // Back is re-enabled and closes the Power dialog cleanly.
        assert!(activate(&window2, "power.back"));
        assert!(!window2.get_power_visible());
    }

    #[test]
    fn double_tapping_restart_or_shutdown_at_kiosk_resolutions_never_confirms() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&calls);
        let exchange: PowerExchange = Arc::new(move |action| {
            seen.lock().unwrap().push(action);
            Ok(action)
        });

        let window = test_window();
        install_with_exchange(&window, exchange, UI_WAIT_LIMIT).unwrap();
        window.set_launcher_visible(true);
        window.set_sound_visible(true);
        window.show().unwrap();

        for (width, height) in [(800.0f32, 480.0f32), (800.0, 600.0), (480.0, 800.0)] {
            window
                .window()
                .set_size(slint::LogicalSize::new(width, height));
            let compact = width.min(height) <= 540.0;
            let page_height = if compact {
                height - 16.0
            } else {
                (height - 24.0).min(520.0)
            };
            let page_top = (height - page_height) / 2.0;
            let right_x = width * 0.70;
            let btn_h = if compact { 64.0f32 } else { 58.0f32 };
            // Test both the center and bottom edge of Restart (96..96+btn_h)
            // and Shut Down (96+btn_h+14..96+2*btn_h+14), including the right-half
            // coordinates that previously overlapped Confirm Shut Down.
            for (expected_action, y_offsets) in [
                ("restart", [96.0 + btn_h * 0.5, 96.0 + btn_h - 4.0]),
                (
                    "shut-down",
                    [
                        96.0 + btn_h + 14.0 + btn_h * 0.5,
                        96.0 + btn_h + 14.0 + btn_h - 4.0,
                    ],
                ),
            ] {
                for dy in y_offsets {
                    window.invoke_power_open();
                    window.window().take_snapshot().unwrap();
                    let tap_y = page_top + dy;

                    // First tap enters confirmation for the tapped action.
                    tap(&window, right_x, tap_y);
                    assert_eq!(
                        window.get_power_confirm_action().as_str(),
                        expected_action,
                        "{width}x{height} ({right_x}, {tap_y})"
                    );
                    assert!(!window.get_power_busy());

                    // Second tap at the exact same coordinate must NOT hit Confirm or Cancel.
                    window.window().take_snapshot().unwrap();
                    tap(&window, right_x, tap_y);
                    assert_eq!(
                        window.get_power_confirm_action().as_str(),
                        expected_action,
                        "same-point double tap must stay on prompt ({width}x{height} dy={dy})"
                    );
                    assert!(!window.get_power_busy());
                    assert!(calls.lock().unwrap().is_empty());

                    window.invoke_power_cancel_confirm();
                    window.invoke_power_close();
                }
            }
        }
    }
}
