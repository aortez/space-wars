//! Stable control-ID activation routed through the ordinary menu-action path.

use spacewars_control::UiAction;

use crate::{MainWindow, handle_ui_action};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivationFocus {
    Launcher(i32),
    LauncherSettings(Option<i32>),
    LauncherControls(i32),
    TouchTest,
    PauseMain(i32),
    PauseSound,
    Sound(i32),
    Autostart(i32),
    DeviceInfo,
    PauseControls,
    ClockFonts(i32),
    GameOver(i32),
    Gameplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ActivationTarget {
    focus: ActivationFocus,
    action: UiAction,
}

pub(crate) fn activate(window: &MainWindow, control_id: &str) -> bool {
    if window.get_updates_visible() || window.get_install_fenced() {
        return crate::updates::activate(window, control_id);
    }
    if window.get_art_visible() {
        return crate::clock_art::activate(window, control_id);
    }
    if window.get_training_visible()
        && crate::training_controls::inventory(window)
            .iter()
            .any(|c| c.id == control_id && c.enabled)
    {
        window.invoke_training_command(control_id.into());
        return true;
    }
    if window.get_stations_visible() {
        if let Some(base) = control_id.strip_suffix(".previous")
            && crate::station_controls::inventory(window)
                .iter()
                .any(|control| control.id == base && control.enabled)
        {
            window.invoke_stations_adjust(base.into(), -1);
            return true;
        }
        if let Some(base) = control_id.strip_suffix(".next")
            && crate::station_controls::inventory(window)
                .iter()
                .any(|control| control.id == base && control.enabled)
        {
            window.invoke_stations_adjust(base.into(), 1);
            return true;
        }
        if crate::station_controls::inventory(window)
            .iter()
            .any(|control| control.id == control_id && control.enabled)
        {
            window.invoke_stations_command(control_id.into());
            return true;
        }
    }
    if window.get_network_visible()
        && crate::network_controls::inventory(window)
            .iter()
            .any(|control| control.id == control_id && control.enabled)
    {
        window.invoke_network_command(control_id.into());
        return true;
    }
    if window.get_controllers_visible()
        && crate::controller_controls::inventory(window)
            .iter()
            .any(|control| control.id == control_id && control.enabled)
    {
        window.invoke_controllers_command(control_id.into());
        return true;
    }
    if window.get_timezone_visible() {
        return crate::timezone_controls::activate(window, control_id);
    }
    if window.get_power_visible() {
        return crate::power_controls::activate(window, control_id);
    }
    if control_id == "launcher.quit" && !window.get_launcher_quit_available() {
        return false;
    }
    // The Clock's pages, in its pause menu and in its Scenario Settings, name
    // their controls from the page's rows: focus the row, then press there as
    // a key would.
    if !window.get_clock_fonts_visible()
        && let Some(menu) = crate::clock_menu::Menu::showing(window)
        && let Some((_, index, action)) = crate::clock_menu::targets(window, menu)
            .into_iter()
            .find(|(control, _, _)| control.id == control_id)
    {
        menu.set_focus(window, index);
        handle_ui_action(window, action);
        return true;
    }
    if window.get_remote_guest_active() {
        match control_id {
            "pause.resume" => {
                window.set_ingame_menu_focus_index(0);
                handle_ui_action(window, UiAction::Confirm);
                return true;
            }
            "pause.return-to-launcher" => {
                window.set_ingame_menu_focus_index(1);
                handle_ui_action(window, UiAction::Confirm);
                return true;
            }
            "pause.sound" => {
                window.set_ingame_menu_focus_index(2);
                handle_ui_action(window, UiAction::Confirm);
                return true;
            }
            "game-over.return-to-launcher" => {
                window.set_game_over_focus_index(0);
                handle_ui_action(window, UiAction::Confirm);
                return true;
            }
            _ => {}
        }
    }
    let Some(target) = activation_target(
        control_id,
        window.get_scenario_benchmark_available(),
        window.get_launcher_scenario() == "spacewars",
        window.get_launcher_match_seat_count() as usize,
    ) else {
        return false;
    };

    match target.focus {
        ActivationFocus::Launcher(index) => window.set_launcher_focus_index(index),
        ActivationFocus::LauncherSettings(index) => {
            if let Some(index) = index {
                window.set_launcher_settings_focus_index(index);
            }
        }
        ActivationFocus::LauncherControls(index) => {
            window.set_launcher_controls_focus_index(index);
        }
        ActivationFocus::TouchTest
        | ActivationFocus::PauseControls
        | ActivationFocus::Gameplay
        | ActivationFocus::DeviceInfo => {}
        ActivationFocus::PauseMain(index) => window.set_ingame_menu_focus_index(index),
        ActivationFocus::PauseSound => window.set_ingame_menu_focus_index(
            4 + i32::from(
                window.get_scenario_benchmark_available()
                    || window.get_launcher_scenario() == "spacewars",
            ),
        ),
        ActivationFocus::Sound(index) => window.set_sound_focus_index(index),
        ActivationFocus::Autostart(index) => window.set_autostart_focus_index(index),
        ActivationFocus::ClockFonts(index) => window.set_clock_font_focus(index),
        ActivationFocus::GameOver(index) => window.set_game_over_focus_index(index),
    }
    handle_ui_action(window, target.action);
    true
}

#[cfg(test)]
pub(crate) fn supports(control_id: &str, benchmark_available: bool) -> bool {
    activation_target(control_id, benchmark_available, false, 2).is_some()
        || activation_target(control_id, benchmark_available, true, 4).is_some()
}

#[cfg(test)]
pub(crate) fn supports_for_seats(
    control_id: &str,
    benchmark_available: bool,
    match_seat_count: usize,
) -> bool {
    activation_target(control_id, benchmark_available, true, match_seat_count).is_some()
}

fn activation_target(
    control_id: &str,
    benchmark_available: bool,
    material_match: bool,
    match_seat_count: usize,
) -> Option<ActivationTarget> {
    if let Some(index) = [
        "clock.fonts.select.classic",
        "clock.fonts.select.matrix",
        "clock.fonts.select.sans",
        "clock.fonts.select.serif",
        "clock.fonts.pool.classic",
        "clock.fonts.pool.matrix",
        "clock.fonts.pool.sans",
        "clock.fonts.pool.serif",
        "clock.fonts.rotate",
        "clock.fonts.back",
    ]
    .iter()
    .position(|id| *id == control_id)
    {
        return Some(ActivationTarget {
            focus: ActivationFocus::ClockFonts(index as i32),
            action: UiAction::Confirm,
        });
    }
    let target = match control_id {
        "gameplay.clock-controls" => ActivationTarget {
            focus: ActivationFocus::Gameplay,
            action: UiAction::Controls,
        },
        "launcher.scenario.previous" => launcher(0, UiAction::Left),
        "launcher.scenario.next" => launcher(0, UiAction::Right),
        "launcher.scenarios.show_all" => launcher(9, UiAction::Confirm),
        "launcher.start" => launcher(1, UiAction::Confirm),
        "launcher.new-match" => launcher(6, UiAction::Confirm),
        "launcher.settings" => launcher(2, UiAction::Confirm),
        "launcher.controls" => launcher(3, UiAction::Confirm),
        "launcher.multiplayer" => launcher(10, UiAction::Confirm),
        "launcher.quit" => launcher(4, UiAction::Confirm),
        "launcher.sound" => launcher(5, UiAction::Confirm),
        "launcher.training" => launcher(7, UiAction::Confirm),
        "launcher.art-studio" => launcher(11, UiAction::Confirm),
        "pause.sound" => ActivationTarget {
            focus: ActivationFocus::PauseSound,
            action: UiAction::Confirm,
        },
        "sound.volume.previous" => sound(0, UiAction::Left),
        "sound.volume.next" => sound(0, UiAction::Right),
        "sound.mute" => sound(1, UiAction::Confirm),
        "settings.fps-counter" => sound(2, UiAction::Confirm),
        "settings.device-info" => sound(3, UiAction::Confirm),
        "settings.autostart" => sound(4, UiAction::Confirm),
        "settings.timezone" => sound(11, UiAction::Confirm),
        "settings.controllers" => sound(7, UiAction::Confirm),
        "settings.stations" => sound(10, UiAction::Confirm),
        "settings.network" => sound(8, UiAction::Confirm),
        "settings.updates" => sound(9, UiAction::Confirm),
        "settings.power" => sound(12, UiAction::Confirm),
        "sound.back" => sound(5, UiAction::Confirm),
        "sound.retry" => sound(6, UiAction::Confirm),
        "autostart.activity.previous" => ActivationTarget {
            focus: ActivationFocus::Autostart(0),
            action: UiAction::Left,
        },
        "autostart.activity.next" => ActivationTarget {
            focus: ActivationFocus::Autostart(0),
            action: UiAction::Right,
        },
        "autostart.delay.previous" => ActivationTarget {
            focus: ActivationFocus::Autostart(1),
            action: UiAction::Left,
        },
        "autostart.delay.next" => ActivationTarget {
            focus: ActivationFocus::Autostart(1),
            action: UiAction::Right,
        },
        "autostart.start-now" => ActivationTarget {
            focus: ActivationFocus::Autostart(2),
            action: UiAction::Confirm,
        },
        "autostart.back" => ActivationTarget {
            focus: ActivationFocus::Autostart(3),
            action: UiAction::Confirm,
        },
        "info.back" => ActivationTarget {
            focus: ActivationFocus::DeviceInfo,
            action: UiAction::Back,
        },
        "info.scroll-up" => ActivationTarget {
            focus: ActivationFocus::DeviceInfo,
            action: UiAction::Up,
        },
        "info.scroll-down" => ActivationTarget {
            focus: ActivationFocus::DeviceInfo,
            action: UiAction::Down,
        },
        "launcher.settings.back" => launcher_settings(None, UiAction::Back),
        "launcher.settings.start" => launcher_settings(None, UiAction::Start),
        "launcher.controls.back" => launcher_controls(0),
        "launcher.controls.touch-test" => launcher_controls(1),
        "launcher.controls.start" => launcher_controls(2),
        "launcher.touch-test.done" => ActivationTarget {
            focus: ActivationFocus::TouchTest,
            action: UiAction::Back,
        },
        "pause.pizza.gravity" => pause_main(6),
        "pause.resume" => pause_main(0),
        "pause.restart" => pause_main(1),
        "pause.new-match" => pause_main(4),
        "pause.benchmark" => pause_main(2),
        "pause.controls" => pause_main(2 + i32::from(benchmark_available)),
        "pause.return-to-launcher" => pause_main(3 + i32::from(benchmark_available)),
        "pause.controls.back" => ActivationTarget {
            focus: ActivationFocus::PauseControls,
            action: UiAction::Back,
        },
        "pause.controls.resume" => ActivationTarget {
            focus: ActivationFocus::PauseControls,
            action: UiAction::Start,
        },
        "game-over.play-again" => game_over(0),
        "game-over.new-match" => game_over(1),
        "game-over.return-to-launcher" => game_over(if material_match { 2 } else { 1 }),
        _ => return launcher_setting_target(control_id, material_match, match_seat_count),
    };
    Some(target)
}

fn launcher_setting_target(
    control_id: &str,
    material_match: bool,
    match_seat_count: usize,
) -> Option<ActivationTarget> {
    let (setting_id, action) = control_id
        .strip_suffix(".previous")
        .map(|id| (id, UiAction::Left))
        .or_else(|| {
            control_id
                .strip_suffix(".next")
                .map(|id| (id, UiAction::Right))
        })?;
    if material_match
        && let Some(index) = crate::ui_inventory::material_match_setting_ids(match_seat_count)
            .iter()
            .position(|&id| id == setting_id)
    {
        return Some(launcher_settings(Some(index as i32), action));
    }
    let focus_index = match setting_id {
        "launcher.settings.nes.cartridge"
        | "launcher.settings.spacewars.preset"
        | "launcher.settings.travel.asteroid-interval"
        | "launcher.settings.combat.break-interval"
        | "launcher.settings.expedition.players"
        | "launcher.settings.pizza.desired-balls" => 0,
        "launcher.settings.nes.peer"
        | "launcher.settings.spacewars.planets"
        | "launcher.settings.travel.asteroid-strength"
        | "launcher.settings.combat.break-duration"
        | "launcher.settings.pizza.spawn-rate" => 1,
        "launcher.settings.pizza.automatic-events"
        | "launcher.settings.travel.loose-dirt"
        | "launcher.settings.spacewars.asteroids"
        | "launcher.settings.combat.mission" => 2,
        "launcher.settings.pizza.live-ball-limit"
        | "launcher.settings.spacewars.player-health"
        | "launcher.settings.combat.asteroid-interval" => 3,
        "launcher.settings.spacewars.player-2" | "launcher.settings.combat.asteroid-strength" => 4,
        "launcher.settings.combat.loose-dirt" => 5,
        _ => return None,
    };
    Some(launcher_settings(Some(focus_index), action))
}

const fn launcher(index: i32, action: UiAction) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::Launcher(index),
        action,
    }
}

const fn sound(index: i32, action: UiAction) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::Sound(index),
        action,
    }
}

const fn launcher_settings(index: Option<i32>, action: UiAction) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::LauncherSettings(index),
        action,
    }
}

const fn launcher_controls(index: i32) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::LauncherControls(index),
        action: UiAction::Confirm,
    }
}

const fn pause_main(index: i32) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::PauseMain(index),
        action: UiAction::Confirm,
    }
}

const fn game_over(index: i32) -> ActivationTarget {
    ActivationTarget {
        focus: ActivationFocus::GameOver(index),
        action: UiAction::Confirm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_targets_account_for_the_optional_benchmark() {
        assert_eq!(
            activation_target("pause.controls", true, false, 2),
            Some(pause_main(3))
        );
        assert_eq!(
            activation_target("pause.controls", false, false, 2),
            Some(pause_main(2))
        );
        assert_eq!(
            activation_target("pause.return-to-launcher", true, false, 2),
            Some(pause_main(4))
        );
        assert_eq!(
            activation_target("pause.return-to-launcher", false, false, 2),
            Some(pause_main(3))
        );
    }

    #[test]
    fn settings_targets_select_the_visible_row_and_direction() {
        assert_eq!(
            activation_target(
                "launcher.settings.spacewars.player-health.previous",
                false,
                false,
                2
            ),
            Some(launcher_settings(Some(3), UiAction::Left))
        );
        assert_eq!(
            activation_target("launcher.settings.pizza.spawn-rate.next", false, false, 2),
            Some(launcher_settings(Some(1), UiAction::Right))
        );
        assert_eq!(
            activation_target("launcher.settings.unknown.next", false, false, 2),
            None
        );
    }

    #[test]
    fn material_match_targets_follow_the_active_seat_count() {
        assert_eq!(
            activation_target("launcher.settings.match.mode.next", false, true, 2),
            Some(launcher_settings(Some(0), UiAction::Right))
        );
        assert_eq!(
            activation_target("launcher.settings.match.player-3.next", false, true, 2),
            None
        );
        assert_eq!(
            activation_target("launcher.settings.match.player-3.next", false, true, 3),
            Some(launcher_settings(Some(5), UiAction::Right))
        );
        assert_eq!(
            activation_target("launcher.settings.match.side-3.previous", false, true, 3),
            Some(launcher_settings(Some(6), UiAction::Left))
        );
        assert_eq!(
            activation_target("launcher.settings.match.player-4.next", false, true, 4),
            Some(launcher_settings(Some(7), UiAction::Right))
        );
        assert_eq!(
            activation_target("launcher.settings.match.side-4.next", false, true, 4),
            Some(launcher_settings(Some(8), UiAction::Right))
        );
    }
}
