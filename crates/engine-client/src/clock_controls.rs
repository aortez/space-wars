//! The Clock's pages in both menus: its pause menu over the paused Clock,
//! where the host applies a change to a setting at a simulation boundary, and
//! the launcher's Scenario Settings, which keep their changes on the pages
//! until Start saves them. Touch, keyboard, gamepad and guarded UI control all
//! enter here.

use std::rc::Rc;
use std::sync::{Arc, RwLock};

use engine_common::{ClockSettings, Settings};
use slint::{ComponentHandle, Model};
use spacewars_control::UiAction;

use crate::clock_menu::{self, Menu};
use crate::{MainWindow, SettingsRowKind, clock_settings_table, host};

/// Shows `settings` on the pages of both menus, and in the fonts picker.
pub(crate) fn publish_settings(window: &MainWindow, settings: ClockSettings) {
    use crate::raster::{RasterOptions, RasterRenderer};
    use crate::render::{FrameLayout, Viewport};
    if clock_menu::settings(window).is_none_or(|old| {
        old.afterglow != settings.afterglow
            || old.fonts.selected != settings.fonts.selected
            || old.theme != settings.theme
    }) {
        let sample = scenario_clock::ClockScenario::afterglow_preview(&settings);
        window.set_clock_afterglow_preview(RasterRenderer::new().image_from_frames_with_layout(
            &[sample],
            Viewport::new(136.0, 40.0),
            FrameLayout::EqualHorizontal,
            RasterOptions::default(),
        ));
    }
    crate::clock_fonts::publish(window, settings.fonts);
    clock_menu::publish(window, &settings);
}

pub(crate) fn install(
    window: &MainWindow,
    controls: host::SharedScenarioControls,
    settings: Arc<RwLock<Settings>>,
    writer: crate::settings_writer::SettingsWriter,
) {
    crate::clock_fonts::install(window, Rc::clone(&controls));
    let weak = window.as_weak();
    let open_controls = Rc::clone(&controls);
    // C/F1 in play pauses the Clock, and the host shows its pause menu, on its
    // first page, as for any pause.
    window.on_ingame_clock_open(move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_install_fenced() {
            return;
        }
        if window.get_launcher_visible() || window.get_launcher_scenario() != "clock" {
            return;
        }
        open_controls.borrow_mut().request_pause();
    });

    let weak = window.as_weak();
    let peek_controls = Rc::clone(&controls);
    window.on_clock_bedtime_peek(move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_install_fenced() {
            return;
        }
        peek_controls.borrow().wake_bedtime_for_peek(&window);
    });

    let weak = window.as_weak();
    let adjust_controls = Rc::clone(&controls);
    window.on_clock_menu_adjust(move |index, delta| {
        let Some(window) = weak.upgrade() else { return };
        let Some(menu) = takes_input(&window) else {
            return;
        };
        menu.set_focus(&window, index);
        let Some(row) = clock_menu::row(&window, menu, index) else {
            return;
        };
        if row.id == "art-pack" {
            let trial = window.get_art_trial() && !window.get_art_local();
            window.invoke_art_select(if trial {
                delta > 0
            } else {
                !window.get_art_local()
            });
            return;
        }
        if menu == Menu::Launcher {
            adjust_launcher_row(&window, &row.id, delta);
            return;
        }
        // Play as has a seat for each player, and either way steps to the
        // other.
        if clock_menu::page(&window) == clock_menu::Page::Play && row.id == "seat" {
            clock_menu::choose_seat(&window, 3 - clock_menu::seat(&window));
            return;
        }
        let Some(setting) = clock_settings_table::find(&row.id) else {
            return;
        };
        let mut controls = adjust_controls.borrow_mut();
        let Some(state) = controls.clock_state() else {
            return;
        };
        let settings = clock_settings_table::stepped(setting, state.settings, delta);
        if controls.request_clock_settings(settings) {
            window.set_clock_controls_pending(true);
        }
    });

    let weak = window.as_weak();
    let play_controls = Rc::clone(&controls);
    window.on_clock_menu_play(move |index| {
        let Some(window) = weak.upgrade() else { return };
        if takes_input(&window) != Some(Menu::Pause) {
            return;
        }
        Menu::Pause.set_focus(&window, index);
        let Some(activity) = clock_menu::row(&window, Menu::Pause, index)
            .and_then(|row| clock_menu::activity(&window, &row.id))
        else {
            return;
        };
        // The Clock makes the choice, and play resumes, or it says why not,
        // and the menu stays open.
        if play_controls.borrow_mut().request_clock_activity(activity) {
            window.set_clock_activity_refusal("".into());
            window.set_clock_controls_pending(true);
        }
    });

    let weak = window.as_weak();
    window.on_clock_menu_activate(move |index| {
        let Some(window) = weak.upgrade() else { return };
        if let Some(menu) = takes_input(&window) {
            menu.set_focus(&window, index);
            match clock_menu::row(&window, menu, index) {
                Some(row) if row.kind == SettingsRowKind::Action => {
                    clock_menu::press(&window, menu, index)
                }
                _ => clock_menu::open_row(&window, menu, index),
            }
        }
    });

    let weak = window.as_weak();
    window.on_clock_menu_back(move || {
        let Some(window) = weak.upgrade() else { return };
        if let Some(menu) = takes_input(&window) {
            clock_menu::back(&window, menu);
        }
    });

    let weak = window.as_weak();
    window.on_clock_settings_applied(move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_install_fenced() {
            return;
        }
        let Some(clock) = clock_menu::settings(&window) else {
            return;
        };
        let snapshot = {
            let mut settings = settings.write().unwrap();
            log_settings_change(settings.clock, clock, "live_clock_controls");
            settings.clock = clock;
            settings.clone()
        };
        writer.save(snapshot);
        window.set_settings_save_pending(true);
        window.set_settings_save_error("".into());
        window.set_clock_settings_error("".into());
    });
}

/// Changes the launcher's row named `id` by `delta`: a Clock setting, which
/// the pages keep until Start saves it.
fn adjust_launcher_row(window: &MainWindow, id: &str, delta: i32) {
    let Some(settings) = clock_menu::settings(window) else {
        return;
    };
    if let Some(setting) = clock_settings_table::find(id) {
        publish_settings(
            window,
            clock_settings_table::stepped(setting, settings, delta),
        );
    }
}

pub(crate) fn log_settings_change(previous: ClockSettings, next: ClockSettings, source: &str) {
    if previous == next {
        return;
    }
    // Only settings changes, never ticks. Do not include user-supplied text.
    tracing::info!(source,
        old_fonts = ?previous.fonts, new_fonts = ?next.fonts,
        old_profile = ?previous.event_profile, new_profile = ?next.event_profile,
        old_events = ?previous.events, new_events = ?next.events,
        old_rain = ?previous.rain_amount, new_rain = ?next.rain_amount,
        old_snow = ?previous.snow_amount, new_snow = ?next.snow_amount,
        old_crow_water = ?previous.crow_water_tolerance, new_crow_water = ?next.crow_water_tolerance,
        old_crow_brains = ?previous.crow_brains, new_crow_brains = ?next.crow_brains,
        old_tank_brains = ?previous.tank_brains, new_tank_brains = ?next.tank_brains,
        old_duck_brains = ?previous.duck_brains, new_duck_brains = ?next.duck_brains,
        old_lamps = ?previous.lamps, new_lamps = ?next.lamps,
        old_afterglow = ?previous.afterglow, new_afterglow = ?next.afterglow,
        old_theme = ?previous.theme, new_theme = ?next.theme,
        old_format = ?previous.time_format, new_format = ?next.time_format,
        old_show_date = previous.show_date, new_show_date = next.show_date,
        old_marquee = ?previous.marquee_preset, new_marquee = ?next.marquee_preset,
        message_changed = previous.marquee_message != next.marquee_message,
        "Clock settings changed.");
}

/// The menu showing the pages, if it takes a tap or a press now: not while
/// the host applies a change from the pause menu.
fn takes_input(window: &MainWindow) -> Option<Menu> {
    if window.get_install_fenced() || window.get_clock_controls_pending() {
        return None;
    }
    Menu::showing(window)
}

/// A press on the pages in `menu`. Up and Down move between the rows and
/// Back. Left and Right change a row's setting or Play as's seat, and Right
/// opens a page. A / Enter does what an action row names, asks the Clock for
/// an activity, plays an event's row in the pause menu, opens a page, steps a
/// setting on, or presses Back. Back goes up a page, and from the pause menu's
/// first page resumes. Controls shows the help over the pause menu, or turns
/// Scenario Settings to the launcher's Controls. Start resumes the Clock, or
/// starts it.
pub(crate) fn handle_action(window: &MainWindow, menu: Menu, action: UiAction) {
    if window.get_clock_controls_pending() {
        return;
    }
    let index = menu.focus(window);
    let row = clock_menu::row(window, menu, index);
    match action {
        UiAction::Up | UiAction::Down => {
            let rows = clock_menu::page_rows(window, menu)
                .iter()
                .collect::<Vec<_>>();
            let back = clock_menu::page(window).has_back();
            menu.set_focus(window, clock_menu::moved_focus(&rows, back, index, action));
        }
        UiAction::Left | UiAction::Right => match row.map(|row| row.kind) {
            Some(SettingsRowKind::Choice | SettingsRowKind::Switch) => window
                .invoke_clock_menu_adjust(index, if action == UiAction::Left { -1 } else { 1 }),
            Some(SettingsRowKind::Page) if action == UiAction::Right => {
                clock_menu::open_row(window, menu, index)
            }
            _ => {}
        },
        UiAction::Confirm => match row {
            None => clock_menu::back(window, menu),
            Some(row) if row.kind == SettingsRowKind::Action => {
                clock_menu::press(window, menu, index)
            }
            Some(row) if row.playable => window.invoke_clock_menu_play(index),
            Some(row) if row.kind == SettingsRowKind::Page => {
                clock_menu::open_row(window, menu, index)
            }
            Some(_) => window.invoke_clock_menu_adjust(index, 1),
        },
        UiAction::Back => clock_menu::back(window, menu),
        UiAction::Controls => match menu {
            Menu::Pause => window.set_ingame_controls_visible(true),
            Menu::Launcher => {
                window.set_launcher_settings_visible(false);
                window.set_launcher_controls_visible(true);
            }
        },
        UiAction::Start => match menu {
            Menu::Pause => window.invoke_ingame_resume(),
            Menu::Launcher => window.invoke_launcher_start_game(),
        },
    }
}

#[cfg(test)]
mod tests {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;

    struct TestPlatform;

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
        }
    }

    /// In the launcher, a row's ‹ and › step its setting as the settings table
    /// does, and the pages keep it for Start to save.
    #[test]
    fn launcher_rows_step_their_settings_and_keep_them_on_the_pages() {
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        for setting in clock_settings_table::SETTINGS {
            for start in clock_settings_table::starting_points() {
                for delta in [1, -1] {
                    publish_settings(&window, start);
                    adjust_launcher_row(&window, setting.id(), delta);
                    assert_eq!(
                        clock_menu::settings(&window),
                        Some(clock_settings_table::stepped(setting, start, delta)),
                        "{} by {delta}",
                        setting.id()
                    );
                }
            }
        }
    }
}
