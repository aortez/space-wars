//! Stable control inventory for each externally visible UI screen.

use spacewars_control::{UiAction, UiControl, UiScreen};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScreenVisibility {
    pub(crate) updates: bool,
    pub(crate) autostart: bool,
    pub(crate) timezone: bool,
    pub(crate) power: bool,
    pub(crate) launcher_busy: bool,
    pub(crate) sound: bool,
    pub(crate) device_info: bool,
    pub(crate) controllers: bool,
    pub(crate) network: bool,
    pub(crate) stations: bool,
    pub(crate) launcher: bool,
    pub(crate) training: bool,
    pub(crate) art_studio: bool,
    pub(crate) launcher_controls: bool,
    pub(crate) launcher_settings: bool,
    pub(crate) touch_test: bool,
    pub(crate) ingame_menu: bool,
    pub(crate) ingame_controls: bool,
    pub(crate) ingame_clock: bool,
    /// The Clock's page in the menu showing it, or the top page when neither
    /// does.
    pub(crate) clock_page: crate::clock_menu::Page,
    pub(crate) clock_fonts: bool,
    pub(crate) game_over: bool,
}

pub(crate) fn classify_screen(visibility: ScreenVisibility) -> UiScreen {
    if visibility.updates {
        if visibility.launcher {
            UiScreen::LauncherUpdates
        } else {
            UiScreen::PauseUpdates
        }
    } else if visibility.launcher_busy {
        UiScreen::LauncherBusy
    } else if visibility.art_studio {
        if visibility.launcher {
            UiScreen::LauncherArtStudio
        } else {
            UiScreen::PauseArtStudio
        }
    } else if visibility.touch_test {
        UiScreen::LauncherTouchTest
    } else if visibility.launcher {
        if visibility.training {
            UiScreen::LauncherTraining
        } else if visibility.clock_fonts {
            UiScreen::LauncherClockFonts
        } else if visibility.stations {
            UiScreen::LauncherStations
        } else if visibility.sound && visibility.network {
            UiScreen::LauncherNetwork
        } else if visibility.sound && visibility.controllers {
            UiScreen::LauncherControllers
        } else if visibility.sound && visibility.timezone {
            UiScreen::LauncherTimezone
        } else if visibility.sound && visibility.power {
            UiScreen::LauncherPower
        } else if visibility.sound && visibility.autostart {
            UiScreen::LauncherAutostart
        } else if visibility.sound && visibility.device_info {
            UiScreen::LauncherInfo
        } else if visibility.sound {
            UiScreen::LauncherSound
        } else if visibility.launcher_controls {
            UiScreen::LauncherControls
        } else if visibility.launcher_settings {
            visibility
                .clock_page
                .screen(crate::clock_menu::Menu::Launcher)
        } else {
            UiScreen::LauncherMain
        }
    } else if visibility.game_over {
        UiScreen::GameOver
    } else if visibility.ingame_menu && visibility.clock_fonts {
        UiScreen::PauseClockFonts
    } else if visibility.ingame_menu && visibility.stations {
        UiScreen::PauseStations
    } else if visibility.ingame_menu && visibility.sound && visibility.network {
        UiScreen::PauseNetwork
    } else if visibility.ingame_menu && visibility.sound && visibility.controllers {
        UiScreen::PauseControllers
    } else if visibility.ingame_menu && visibility.sound && visibility.timezone {
        UiScreen::PauseTimezone
    } else if visibility.ingame_menu && visibility.sound && visibility.power {
        UiScreen::PausePower
    } else if visibility.ingame_menu && visibility.sound && visibility.autostart {
        UiScreen::PauseAutostart
    } else if visibility.ingame_menu && visibility.sound && visibility.device_info {
        UiScreen::PauseInfo
    } else if visibility.ingame_menu && visibility.sound {
        UiScreen::PauseSound
    } else if visibility.ingame_controls {
        // The help covers the pause menu, the Clock's pages included.
        UiScreen::PauseControls
    } else if visibility.ingame_menu && visibility.ingame_clock {
        visibility.clock_page.screen(crate::clock_menu::Menu::Pause)
    } else if visibility.ingame_menu {
        UiScreen::PauseMain
    } else {
        UiScreen::Gameplay
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct UiInventoryContext {
    pub(crate) art_focus: i32,
    pub(crate) art_controls: Vec<UiControl>,
    pub(crate) updates_controls: Vec<UiControl>,
    pub(crate) updates_selected: Option<String>,
    pub(crate) updates_message: String,
    pub(crate) updates_busy: bool,
    pub(crate) updates_progress_percent: Option<u32>,
    pub(crate) training_controls: Vec<UiControl>,
    pub(crate) training_selected: String,
    pub(crate) training_error: Option<String>,
    pub(crate) training_launcher_label: String,
    pub(crate) scoreboard_controls: Vec<UiControl>,
    pub(crate) font_controls: Vec<UiControl>,
    pub(crate) font_focus: i32,
    pub(crate) automatic: bool,
    pub(crate) autostart_controls: Vec<UiControl>,
    pub(crate) autostart_focus: i32,
    pub(crate) timezone_controls: Vec<UiControl>,
    pub(crate) timezone_selected: Option<String>,
    pub(crate) timezone_error: Option<String>,
    pub(crate) power_controls: Vec<UiControl>,
    pub(crate) power_selected: Option<String>,
    pub(crate) power_error: Option<String>,
    pub(crate) device_info_controls: Vec<UiControl>,
    pub(crate) controller_controls: Vec<UiControl>,
    pub(crate) controller_focus: i32,
    pub(crate) network_controls: Vec<UiControl>,
    pub(crate) network_focus: i32,
    pub(crate) station_controls: Vec<UiControl>,
    pub(crate) station_focus: i32,
    pub(crate) launcher_busy_stage: String,
    pub(crate) launcher_busy_elapsed: String,
    pub(crate) sound_focus_index: i32,
    pub(crate) sound_volume_percent: i32,
    pub(crate) sound_muted: bool,
    pub(crate) performance_overlay_enabled: bool,
    pub(crate) settings_save_pending: bool,
    pub(crate) settings_save_error: Option<String>,
    pub(crate) selected_scenario: String,
    pub(crate) world_seed: String,
    pub(crate) launcher_focus_index: i32,
    pub(crate) launcher_show_all: bool,
    pub(crate) launcher_quit_hidden: bool,
    pub(crate) launcher_settings_focus_index: i32,
    pub(crate) launcher_controls_focus_index: i32,
    pub(crate) ingame_menu_focus_index: i32,
    /// The controls on the Clock's page showing, in either menu.
    pub(crate) clock_controls: Vec<UiControl>,
    pub(crate) clock_selected: Option<String>,
    pub(crate) clock_controls_pending: bool,
    pub(crate) clock_settings_error: Option<String>,
    /// Why the event last chosen with Play in the Clock's pause menu did
    /// not start.
    pub(crate) clock_activity_refusal: Option<String>,
    pub(crate) game_over_focus_index: i32,
    /// What chess's screen offers, and the control the cursor is on, while
    /// chess is played.
    pub(crate) chess_controls: Vec<UiControl>,
    pub(crate) chess_selected: Option<String>,
    pub(crate) benchmark_available: bool,
    pub(crate) launch_available: bool,
    pub(crate) launcher_error: Option<String>,
    pub(crate) scenario_error: Option<String>,
    pub(crate) match_length: String,
    pub(crate) match_starfield: String,
    pub(crate) match_water: bool,
    pub(crate) match_atmospheres: bool,
    pub(crate) match_wind: bool,
    pub(crate) match_storms: bool,
    pub(crate) match_plants: bool,
    pub(crate) match_wildlife: bool,
    pub(crate) match_climate: String,
    pub(crate) match_start: String,
    pub(crate) combat_break_interval: String,
    pub(crate) combat_break_duration: String,
    pub(crate) loose_dirt: bool,
    pub(crate) dirt_mode: String,
    pub(crate) combat_mission: String,
    pub(crate) combat_asteroid_interval: String,
    pub(crate) combat_asteroid_strength: String,
    pub(crate) expedition_players: String,
    pub(crate) spacewars_preset: String,
    pub(crate) spacewars_planets: String,
    pub(crate) spacewars_asteroids: String,
    pub(crate) spacewars_player_health: String,
    pub(crate) spacewars_player_1: String,
    pub(crate) spacewars_player_2: String,
    pub(crate) spacewars_player_3: String,
    pub(crate) spacewars_player_4: String,
    pub(crate) spacewars_seat_count: usize,
    pub(crate) spacewars_match_mode: String,
    pub(crate) spacewars_sides: [String; 4],
    pub(crate) pizza_desired_balls: String,
    pub(crate) pizza_live_ball_limit: String,
    pub(crate) pizza_spawn_rate: String,
    pub(crate) pizza_automatic_events: bool,
    pub(crate) pizza_event_available: bool,
    pub(crate) pizza_event_can_trigger: bool,
    pub(crate) pizza_event_status: String,
    pub(crate) nes_cartridge_name: String,
    pub(crate) nes_peer: String,
    pub(crate) remote_guest_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UiInventory {
    pub(crate) selected_control: Option<String>,
    pub(crate) controls: Vec<UiControl>,
    pub(crate) actions: Vec<UiAction>,
    pub(crate) error: Option<String>,
}

pub(crate) fn inventory_for_screen(screen: UiScreen, context: &UiInventoryContext) -> UiInventory {
    let inventory = match screen {
        UiScreen::LauncherUpdates | UiScreen::PauseUpdates => UiInventory {
            selected_control: context.updates_selected.clone(),
            controls: {
                let mut c = context.updates_controls.clone();
                c.push(
                    UiControl::new("updates.status", "Status", false)
                        .with_value(context.updates_message.clone()),
                );
                if context.updates_busy {
                    c.push(
                        UiControl::new("updates.progress", "Progress", false).with_value(
                            match context.updates_progress_percent {
                                Some(percent) => format!("{percent}%"),
                                None => "working".to_owned(),
                            },
                        ),
                    );
                }
                c
            },
            // Left and Right reach Automatic install and change its rows.
            actions: vec![
                UiAction::Up,
                UiAction::Down,
                UiAction::Left,
                UiAction::Right,
                UiAction::Confirm,
                UiAction::Back,
            ],
            error: None,
        },
        UiScreen::LauncherBusy => UiInventory {
            selected_control: None,
            controls: vec![
                UiControl::new("launcher.busy.stage", "Launch stage", false)
                    .with_value(context.launcher_busy_stage.clone()),
                UiControl::new("launcher.busy.elapsed", "Elapsed", false)
                    .with_value(context.launcher_busy_elapsed.clone()),
            ],
            actions: Vec::new(),
            error: None,
        },
        UiScreen::LauncherMain => launcher_main_inventory(context),
        UiScreen::LauncherArtStudio | UiScreen::PauseArtStudio => UiInventory {
            selected_control: context
                .art_controls
                .get(context.art_focus as usize)
                .map(|c| c.id.clone()),
            controls: context.art_controls.clone(),
            actions: UiAction::ALL.to_vec(),
            error: None,
        },
        UiScreen::LauncherTraining => UiInventory {
            selected_control: Some(context.training_selected.clone()),
            controls: context.training_controls.clone(),
            actions: vec![
                UiAction::Up,
                UiAction::Down,
                UiAction::Left,
                UiAction::Right,
                UiAction::Confirm,
                UiAction::Back,
            ],
            error: context.training_error.clone(),
        },
        UiScreen::LauncherSound | UiScreen::PauseSound => sound_inventory(context),
        UiScreen::LauncherStations | UiScreen::PauseStations => UiInventory {
            selected_control: context
                .station_controls
                .get(context.station_focus as usize)
                .map(|c| c.id.clone()),
            controls: context.station_controls.clone(),
            actions: vec![
                UiAction::Up,
                UiAction::Down,
                UiAction::Left,
                UiAction::Right,
                UiAction::Confirm,
                UiAction::Start,
                UiAction::Back,
            ],
            error: None,
        },
        UiScreen::LauncherNetwork | UiScreen::PauseNetwork => UiInventory {
            selected_control: context
                .network_controls
                .get(context.network_focus as usize)
                .filter(|control| control.enabled)
                .map(|control| control.id.clone()),
            controls: context.network_controls.clone(),
            actions: {
                let mut actions = vec![
                    UiAction::Up,
                    UiAction::Down,
                    UiAction::Left,
                    UiAction::Right,
                    UiAction::Confirm,
                    UiAction::Back,
                ];
                if context
                    .network_controls
                    .iter()
                    .any(|c| c.id == "network.connect-password")
                {
                    actions.extend([UiAction::Start, UiAction::Controls]);
                }
                actions
            },
            error: None,
        },
        UiScreen::LauncherControllers | UiScreen::PauseControllers => UiInventory {
            selected_control: context
                .controller_controls
                .get(context.controller_focus as usize)
                .filter(|control| control.enabled)
                .map(|control| control.id.clone()),
            controls: context.controller_controls.clone(),
            actions: vec![
                UiAction::Up,
                UiAction::Down,
                UiAction::Confirm,
                UiAction::Back,
            ],
            error: context.settings_save_error.clone(),
        },
        UiScreen::LauncherInfo | UiScreen::PauseInfo => UiInventory {
            selected_control: Some("info.back".into()),
            controls: context.device_info_controls.clone(),
            actions: UiAction::ALL.to_vec(),
            error: None,
        },
        UiScreen::LauncherTimezone | UiScreen::PauseTimezone => UiInventory {
            selected_control: context.timezone_selected.clone(),
            controls: context.timezone_controls.clone(),
            actions: UiAction::ALL.to_vec(),
            error: context.timezone_error.clone(),
        },
        UiScreen::LauncherPower | UiScreen::PausePower => UiInventory {
            selected_control: context.power_selected.clone(),
            controls: context.power_controls.clone(),
            actions: UiAction::ALL.to_vec(),
            error: context.power_error.clone(),
        },
        UiScreen::LauncherAutostart | UiScreen::PauseAutostart => UiInventory {
            selected_control: selected_from_index(
                &[
                    "autostart.activity",
                    "autostart.delay",
                    "autostart.start-now",
                    "autostart.back",
                ],
                context.autostart_focus,
            ),
            controls: context.autostart_controls.clone(),
            actions: UiAction::ALL.to_vec(),
            error: context.settings_save_error.clone(),
        },
        UiScreen::LauncherSettings if context.selected_scenario == "clock" => {
            launcher_clock_inventory(context)
        }
        UiScreen::LauncherClockLook
        | UiScreen::LauncherClockBedtime
        | UiScreen::LauncherClockArtwork
        | UiScreen::LauncherClockEvents => launcher_clock_inventory(context),
        UiScreen::LauncherSettings => launcher_settings_inventory(context),
        UiScreen::LauncherControls => launcher_controls_inventory(context),
        UiScreen::LauncherTouchTest => UiInventory {
            selected_control: None,
            controls: vec![UiControl::new("launcher.touch-test.done", "Done", true)],
            actions: vec![UiAction::Back, UiAction::Controls],
            error: None,
        },
        UiScreen::Gameplay => UiInventory {
            selected_control: context.chess_selected.clone(),
            controls: if context.selected_scenario == "clock" {
                vec![UiControl::new(
                    "gameplay.clock-controls",
                    "Pause Menu",
                    true,
                )]
            } else {
                context.chess_controls.clone()
            },
            actions: if context.selected_scenario == "clock" {
                vec![UiAction::Controls]
            } else {
                Vec::new()
            },
            error: context.scenario_error.clone(),
        },
        // The Clock's pause menu is its own first page.
        UiScreen::PauseMain if context.selected_scenario == "clock" => {
            pause_clock_inventory(context)
        }
        UiScreen::PauseMain => pause_main_inventory(context),
        UiScreen::PausePlay
        | UiScreen::PauseInvite
        | UiScreen::PauseEvents
        | UiScreen::PauseMore
        | UiScreen::PauseClock
        | UiScreen::PauseClockLook
        | UiScreen::PauseClockBedtime
        | UiScreen::PauseClockArtwork
        | UiScreen::PauseClockEvents => pause_clock_inventory(context),
        UiScreen::LauncherClockFonts | UiScreen::PauseClockFonts => UiInventory {
            selected_control: context
                .font_controls
                .get(context.font_focus as usize)
                .map(|control| control.id.clone()),
            controls: context.font_controls.clone(),
            actions: if context.clock_controls_pending {
                vec![]
            } else {
                UiAction::ALL.to_vec()
            },
            error: context.clock_settings_error.clone(),
        },
        UiScreen::PauseControls => UiInventory {
            selected_control: Some("pause.controls.back".into()),
            controls: vec![
                UiControl::new("pause.controls.back", "Back", true),
                UiControl::new("pause.controls.resume", "Resume", true),
            ],
            actions: vec![
                UiAction::Confirm,
                UiAction::Back,
                UiAction::Start,
                UiAction::Controls,
            ],
            error: context.scenario_error.clone(),
        },
        UiScreen::GameOver => game_over_inventory(context),
    };
    inventory
}

fn world_control(
    id: &str,
    match_label: &str,
    other_label: &str,
    context: &UiInventoryContext,
) -> UiControl {
    if context.selected_scenario == "spacewars" {
        UiControl::new(id, match_label, true).with_value(context.world_seed.clone())
    } else {
        UiControl::new(id, other_label, true)
    }
}

fn game_over_inventory(context: &UiInventoryContext) -> UiInventory {
    if context.remote_guest_active {
        let mut controls = vec![UiControl::new(
            "game-over.return-to-launcher",
            "Leave",
            true,
        )];
        controls.extend(context.scoreboard_controls.clone());
        return UiInventory {
            selected_control: Some("game-over.return-to-launcher".into()),
            controls,
            actions: vec![UiAction::Confirm, UiAction::Back],
            error: context.scenario_error.clone(),
        };
    }
    let mut ids = vec!["game-over.play-again"];
    let mut controls = vec![world_control(
        "game-over.play-again",
        "Rematch",
        "Play Again",
        context,
    )];
    if context.selected_scenario == "spacewars" {
        ids.push("game-over.new-match");
        controls.push(UiControl::new("game-over.new-match", "New Match", true));
    }
    ids.push("game-over.return-to-launcher");
    controls.push(UiControl::new(
        "game-over.return-to-launcher",
        "Launcher",
        true,
    ));
    if context.automatic {
        // Preserve existing repeat-loop telemetry, not a special input policy.
        controls.push(
            UiControl::new("game-over.world-seed", "World seed", false)
                .with_value(context.world_seed.clone()),
        );
    }
    controls.extend(context.scoreboard_controls.clone());
    UiInventory {
        selected_control: selected_from_index(&ids, context.game_over_focus_index),
        controls,
        actions: vec![
            UiAction::Up,
            UiAction::Down,
            UiAction::Left,
            UiAction::Right,
            UiAction::Confirm,
            UiAction::Back,
            UiAction::Start,
        ],
        error: context.scenario_error.clone(),
    }
}

fn launcher_main_inventory(context: &UiInventoryContext) -> UiInventory {
    let material_match = context.selected_scenario == "spacewars";
    let mut controls = vec![
        UiControl::new("launcher.scenario.previous", "‹", true)
            .with_value(context.selected_scenario.clone()),
        UiControl::new("launcher.scenario.next", "›", true)
            .with_value(context.selected_scenario.clone()),
        UiControl::new("launcher.scenarios.show_all", "Show all", true).with_value(
            if context.launcher_show_all {
                "On"
            } else {
                "Off"
            },
        ),
        if material_match {
            world_control("launcher.start", "Play", "Play", context)
        } else {
            UiControl::new("launcher.start", "Play", context.launch_available)
        },
        UiControl::new("launcher.settings", "Options", true),
        UiControl::new("launcher.controls", "Controls", true),
        UiControl::new("launcher.multiplayer", "Multiplayer", true),
        UiControl::new("launcher.sound", "System", true),
    ];
    if !context.launcher_quit_hidden {
        controls.push(UiControl::new("launcher.quit", "Quit", true));
    }
    controls.push(UiControl::new("launcher.art-studio", "Art Studio", true));
    controls.push(UiControl::new(
        "launcher.training",
        if context.training_launcher_label.is_empty() {
            "Training"
        } else {
            context.training_launcher_label.as_str()
        },
        true,
    ));
    let mut inventory = UiInventory {
        selected_control: if context.launcher_quit_hidden && context.launcher_focus_index == 4 {
            None
        } else {
            selected_from_index(
                &[
                    "launcher.scenario",
                    "launcher.start",
                    "launcher.settings",
                    "launcher.controls",
                    "launcher.quit",
                    "launcher.sound",
                ],
                context.launcher_focus_index,
            )
        },
        controls,
        actions: vec![
            UiAction::Up,
            UiAction::Down,
            UiAction::Left,
            UiAction::Right,
            UiAction::Confirm,
            UiAction::Start,
            UiAction::Controls,
        ],
        error: context
            .launcher_error
            .clone()
            .or_else(|| context.settings_save_error.clone()),
    };
    if material_match {
        inventory
            .controls
            .push(UiControl::new("launcher.new-match", "Play New World", true));
        if context.launcher_focus_index == 6 {
            inventory.selected_control = Some("launcher.new-match".into());
        }
    }
    if context.launcher_focus_index == 11 {
        inventory.selected_control = Some("launcher.art-studio".into());
    }
    if context.launcher_focus_index == 10 {
        inventory.selected_control = Some("launcher.multiplayer".into());
    }
    if context.launcher_focus_index == 9 {
        inventory.selected_control = Some("launcher.scenarios.show_all".into());
    }
    if context.launcher_focus_index == 7 {
        inventory.selected_control = Some("launcher.training".into());
    }
    inventory
}

pub(crate) fn material_match_setting_ids(seat_count: usize) -> &'static [&'static str] {
    match seat_count {
        3 => &[
            "launcher.settings.match.mode",
            "launcher.settings.match.player-1",
            "launcher.settings.match.side-1",
            "launcher.settings.match.player-2",
            "launcher.settings.match.side-2",
            "launcher.settings.match.player-3",
            "launcher.settings.match.side-3",
            "launcher.settings.match.break-interval",
            "launcher.settings.match.break-duration",
            "launcher.settings.match.asteroid-interval",
            "launcher.settings.match.asteroid-strength",
            "launcher.settings.match.length",
            "launcher.settings.match.loose-dirt",
            "launcher.settings.match.starfield",
            "launcher.settings.match.water",
            "launcher.settings.match.atmospheres",
            "launcher.settings.match.wind",
            "launcher.settings.match.storms",
            "launcher.settings.match.start",
            "launcher.settings.match.plants",
            "launcher.settings.match.wildlife",
            "launcher.settings.match.climate",
            "launcher.settings.back",
        ],
        4 => &[
            "launcher.settings.match.mode",
            "launcher.settings.match.player-1",
            "launcher.settings.match.side-1",
            "launcher.settings.match.player-2",
            "launcher.settings.match.side-2",
            "launcher.settings.match.player-3",
            "launcher.settings.match.side-3",
            "launcher.settings.match.player-4",
            "launcher.settings.match.side-4",
            "launcher.settings.match.break-interval",
            "launcher.settings.match.break-duration",
            "launcher.settings.match.asteroid-interval",
            "launcher.settings.match.asteroid-strength",
            "launcher.settings.match.length",
            "launcher.settings.match.loose-dirt",
            "launcher.settings.match.starfield",
            "launcher.settings.match.water",
            "launcher.settings.match.atmospheres",
            "launcher.settings.match.wind",
            "launcher.settings.match.storms",
            "launcher.settings.match.start",
            "launcher.settings.match.plants",
            "launcher.settings.match.wildlife",
            "launcher.settings.match.climate",
            "launcher.settings.back",
        ],
        _ => &[
            "launcher.settings.match.mode",
            "launcher.settings.match.player-1",
            "launcher.settings.match.player-2",
            "launcher.settings.match.break-interval",
            "launcher.settings.match.break-duration",
            "launcher.settings.match.asteroid-interval",
            "launcher.settings.match.asteroid-strength",
            "launcher.settings.match.length",
            "launcher.settings.match.loose-dirt",
            "launcher.settings.match.starfield",
            "launcher.settings.match.water",
            "launcher.settings.match.atmospheres",
            "launcher.settings.match.wind",
            "launcher.settings.match.storms",
            "launcher.settings.match.start",
            "launcher.settings.match.plants",
            "launcher.settings.match.wildlife",
            "launcher.settings.match.climate",
            "launcher.settings.back",
        ],
    }
}

fn launcher_settings_inventory(context: &UiInventoryContext) -> UiInventory {
    let mut controls = Vec::new();
    let selected_ids: &[&str] = match context.selected_scenario.as_str() {
        "spacewars" => {
            let seats = context.spacewars_seat_count.clamp(2, 4);
            let ids = material_match_setting_ids(seats);
            let loose_value = if context.loose_dirt {
                context.dirt_mode.as_str()
            } else {
                "Off"
            };
            for &id in ids {
                let value = match id {
                    "launcher.settings.match.mode" => context.spacewars_match_mode.as_str(),
                    "launcher.settings.match.player-1" => context.spacewars_player_1.as_str(),
                    "launcher.settings.match.side-1" => context.spacewars_sides[0].as_str(),
                    "launcher.settings.match.player-2" => context.spacewars_player_2.as_str(),
                    "launcher.settings.match.side-2" => context.spacewars_sides[1].as_str(),
                    "launcher.settings.match.player-3" => context.spacewars_player_3.as_str(),
                    "launcher.settings.match.side-3" => context.spacewars_sides[2].as_str(),
                    "launcher.settings.match.player-4" => context.spacewars_player_4.as_str(),
                    "launcher.settings.match.side-4" => context.spacewars_sides[3].as_str(),
                    "launcher.settings.match.break-interval" => {
                        context.combat_break_interval.as_str()
                    }
                    "launcher.settings.match.break-duration" => {
                        context.combat_break_duration.as_str()
                    }
                    "launcher.settings.match.asteroid-interval" => {
                        context.combat_asteroid_interval.as_str()
                    }
                    "launcher.settings.match.asteroid-strength" => {
                        context.combat_asteroid_strength.as_str()
                    }
                    "launcher.settings.match.length" => context.match_length.as_str(),
                    "launcher.settings.match.loose-dirt" => loose_value,
                    "launcher.settings.match.starfield" => context.match_starfield.as_str(),
                    "launcher.settings.match.atmospheres" => {
                        if context.match_atmospheres {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    "launcher.settings.match.wind" => {
                        if context.match_wind {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    "launcher.settings.match.storms" => {
                        if context.match_storms {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    "launcher.settings.match.start" => context.match_start.as_str(),
                    "launcher.settings.match.climate" => context.match_climate.as_str(),
                    "launcher.settings.match.plants" => {
                        if context.match_plants {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    "launcher.settings.match.wildlife" => {
                        if context.match_wildlife {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    "launcher.settings.match.water" => {
                        if context.match_water {
                            "On"
                        } else {
                            "Off"
                        }
                    }
                    _ => continue,
                };
                push_choice(&mut controls, id, value);
            }
            ids
        }
        "spacewars-classic" => {
            push_choice(
                &mut controls,
                "launcher.settings.spacewars.preset",
                &context.spacewars_preset,
            );
            push_choice(
                &mut controls,
                "launcher.settings.spacewars.planets",
                &context.spacewars_planets,
            );
            push_choice(
                &mut controls,
                "launcher.settings.spacewars.asteroids",
                &context.spacewars_asteroids,
            );
            push_choice(
                &mut controls,
                "launcher.settings.spacewars.player-health",
                &format!("{}%", context.spacewars_player_health),
            );
            push_choice(
                &mut controls,
                "launcher.settings.spacewars.player-2",
                &context.spacewars_player_2,
            );
            &[
                "launcher.settings.spacewars.preset",
                "launcher.settings.spacewars.planets",
                "launcher.settings.spacewars.asteroids",
                "launcher.settings.spacewars.player-health",
                "launcher.settings.spacewars.player-2",
                "launcher.settings.back",
            ]
        }
        "spacewars-terrain-combat" | "spacewars-terrain-duel" => {
            push_choice(
                &mut controls,
                "launcher.settings.combat.break-interval",
                &context.combat_break_interval,
            );
            push_choice(
                &mut controls,
                "launcher.settings.combat.break-duration",
                &context.combat_break_duration,
            );
            push_choice(
                &mut controls,
                "launcher.settings.combat.mission",
                &context.combat_mission,
            );
            push_choice(
                &mut controls,
                "launcher.settings.combat.asteroid-interval",
                &context.combat_asteroid_interval,
            );
            push_choice(
                &mut controls,
                "launcher.settings.combat.asteroid-strength",
                &context.combat_asteroid_strength,
            );
            push_choice(
                &mut controls,
                "launcher.settings.combat.loose-dirt",
                if context.loose_dirt {
                    &context.dirt_mode
                } else {
                    "Off"
                },
            );
            &[
                "launcher.settings.combat.break-interval",
                "launcher.settings.combat.break-duration",
                "launcher.settings.combat.mission",
                "launcher.settings.combat.asteroid-interval",
                "launcher.settings.combat.asteroid-strength",
                "launcher.settings.combat.loose-dirt",
                "launcher.settings.back",
            ]
        }
        "spacewars-terrain-travel"
        | "spacewars-terrain-travel-duel"
        | "spacewars-terrain-arena"
        | "spacewars-terrain-arena-duel" => {
            push_choice(
                &mut controls,
                "launcher.settings.travel.asteroid-interval",
                &context.combat_asteroid_interval,
            );
            push_choice(
                &mut controls,
                "launcher.settings.travel.asteroid-strength",
                &context.combat_asteroid_strength,
            );
            push_choice(
                &mut controls,
                "launcher.settings.travel.loose-dirt",
                if context.loose_dirt {
                    &context.dirt_mode
                } else {
                    "Off"
                },
            );
            &[
                "launcher.settings.travel.asteroid-interval",
                "launcher.settings.travel.asteroid-strength",
                "launcher.settings.travel.loose-dirt",
                "launcher.settings.back",
            ]
        }
        "pizza" => {
            push_choice(
                &mut controls,
                "launcher.settings.pizza.desired-balls",
                &context.pizza_desired_balls,
            );
            push_choice(
                &mut controls,
                "launcher.settings.pizza.spawn-rate",
                &context.pizza_spawn_rate,
            );
            push_choice(
                &mut controls,
                "launcher.settings.pizza.automatic-events",
                if context.pizza_automatic_events {
                    "On"
                } else {
                    "Off"
                },
            );
            push_choice(
                &mut controls,
                "launcher.settings.pizza.live-ball-limit",
                &context.pizza_live_ball_limit,
            );
            &[
                "launcher.settings.pizza.desired-balls",
                "launcher.settings.pizza.spawn-rate",
                "launcher.settings.pizza.automatic-events",
                "launcher.settings.pizza.live-ball-limit",
                "launcher.settings.back",
            ]
        }
        "surface-expedition"
        | "spacewars-terrain"
        | "spacewars-surface-blocks"
        | "spacewars-surface-contour"
        | "spacewars-surface-round" => {
            push_choice(
                &mut controls,
                "launcher.settings.expedition.players",
                &context.expedition_players,
            );
            &[
                "launcher.settings.expedition.players",
                "launcher.settings.back",
            ]
        }
        "falling" => &["launcher.settings.back"],
        "nes" => {
            push_choice(
                &mut controls,
                "launcher.settings.nes.cartridge",
                &context.nes_cartridge_name,
            );
            push_choice(
                &mut controls,
                "launcher.settings.nes.peer",
                &context.nes_peer,
            );
            &[
                "launcher.settings.nes.cartridge",
                "launcher.settings.nes.peer",
                "launcher.settings.back",
            ]
        }
        _ => &["launcher.settings.back"],
    };

    controls.push(UiControl::new("launcher.settings.back", "Back", true));
    controls.push(UiControl::new(
        "launcher.settings.start",
        if context.selected_scenario == "spacewars" {
            "Play World"
        } else {
            "Start Game"
        },
        context.launch_available,
    ));

    UiInventory {
        selected_control: selected_from_index(selected_ids, context.launcher_settings_focus_index),
        controls,
        actions: UiAction::ALL.to_vec(),
        error: context.launcher_error.clone(),
    }
}

fn launcher_controls_inventory(context: &UiInventoryContext) -> UiInventory {
    UiInventory {
        selected_control: selected_from_index(
            &[
                "launcher.controls.back",
                "launcher.controls.touch-test",
                "launcher.controls.start",
            ],
            context.launcher_controls_focus_index,
        ),
        controls: vec![
            UiControl::new("launcher.controls.back", "Back", true),
            UiControl::new("launcher.controls.touch-test", "Touch Test", true),
            UiControl::new(
                "launcher.controls.start",
                if context.selected_scenario == "spacewars" {
                    "Play World"
                } else {
                    "Start Game"
                },
                context.launch_available,
            ),
        ],
        actions: UiAction::ALL.to_vec(),
        error: context.launcher_error.clone(),
    }
}

fn pause_main_inventory(context: &UiInventoryContext) -> UiInventory {
    if context.remote_guest_active {
        let ids = ["pause.resume", "pause.return-to-launcher", "pause.sound"];
        let controls = vec![
            UiControl::new("pause.resume", "Resume", true),
            UiControl::new("pause.return-to-launcher", "Leave Game", true),
            UiControl::new("pause.sound", "System", true),
        ];
        return UiInventory {
            selected_control: selected_from_index(&ids, context.ingame_menu_focus_index),
            controls,
            actions: UiAction::ALL.to_vec(),
            error: context.scenario_error.clone(),
        };
    }
    let mut ids = vec!["pause.resume", "pause.restart"];
    let mut controls = vec![
        UiControl::new("pause.resume", "Resume", true),
        world_control("pause.restart", "Rematch", "Restart Round", context),
    ];
    if context.benchmark_available {
        ids.push("pause.benchmark");
        controls.push(UiControl::new("pause.benchmark", "Benchmark", true));
    }
    ids.extend(["pause.controls", "pause.return-to-launcher"]);
    controls.extend([
        UiControl::new("pause.controls", "Controls", true),
        UiControl::new("pause.return-to-launcher", "Return to Launcher", true),
    ]);

    if context.selected_scenario == "spacewars" {
        ids.push("pause.new-match");
        controls.push(UiControl::new(
            "pause.new-match",
            "New Match · New World",
            true,
        ));
    }

    ids.push("pause.sound");
    controls.push(UiControl::new("pause.sound", "System", true));
    if context.selected_scenario == "pizza" && context.pizza_event_available {
        ids.push("pause.pizza.gravity");
        controls.push(
            UiControl::new(
                "pause.pizza.gravity",
                "Run gravity & resume",
                context.pizza_event_can_trigger,
            )
            .with_value(&context.pizza_event_status),
        );
    }

    UiInventory {
        selected_control: selected_from_index(&ids, context.ingame_menu_focus_index),
        controls,
        actions: UiAction::ALL.to_vec(),
        error: context.scenario_error.clone(),
    }
}

fn push_choice(controls: &mut Vec<UiControl>, id: &str, value: &str) {
    controls.push(UiControl::new(format!("{id}.previous"), "‹", true).with_value(value));
    controls.push(UiControl::new(format!("{id}.next"), "›", true).with_value(value));
}

fn sound_inventory(context: &UiInventoryContext) -> UiInventory {
    let mut controls = Vec::new();
    for (id, label) in [("sound.volume.previous", "-"), ("sound.volume.next", "+")] {
        controls.push(
            UiControl::new(id, label, true)
                .with_value(format!("{}%", context.sound_volume_percent)),
        );
    }
    controls.push(
        UiControl::new("sound.mute", "Mute", true).with_value(if context.sound_muted {
            "on"
        } else {
            "off"
        }),
    );
    controls.push(
        UiControl::new("settings.fps-counter", "Performance Overlay", true).with_value(
            if context.performance_overlay_enabled {
                "on"
            } else {
                "off"
            },
        ),
    );
    controls.push(UiControl::new("settings.device-info", "Device Info", true));
    controls.push(UiControl::new("settings.autostart", "Auto-start", true));
    controls.push(UiControl::new("settings.timezone", "Time Zone", true));
    controls.push(UiControl::new("settings.controllers", "Controllers", true));
    controls.push(UiControl::new("settings.network", "Network", true));
    controls.push(UiControl::new("settings.stations", "Multiplayer", true));
    controls.push(UiControl::new("settings.updates", "Updates", true));
    controls.push(UiControl::new("settings.power", "Power", true));
    controls.push(UiControl::new("sound.back", "Back", true));
    let mut ids = vec![
        "sound.volume",
        "sound.mute",
        "settings.fps-counter",
        "settings.device-info",
        "settings.autostart",
        "sound.back",
    ];
    if context.settings_save_error.is_some() {
        ids.push("sound.retry");
        controls.push(UiControl::new("sound.retry", "Retry Save", true));
    }
    controls.push(
        UiControl::new("sound.save-status", "Settings save", false).with_value(
            if context.settings_save_pending {
                "saving"
            } else if context.settings_save_error.is_some() {
                "error"
            } else {
                "saved"
            },
        ),
    );
    UiInventory {
        selected_control: if context.sound_focus_index == 12 {
            Some("settings.power".into())
        } else if context.sound_focus_index == 11 {
            Some("settings.timezone".into())
        } else if context.sound_focus_index == 10 {
            Some("settings.stations".into())
        } else if context.sound_focus_index == 9 {
            Some("settings.updates".into())
        } else if context.sound_focus_index == 7 {
            Some("settings.controllers".into())
        } else if context.sound_focus_index == 8 {
            Some("settings.network".into())
        } else {
            selected_from_index(&ids, context.sound_focus_index)
        },
        controls,
        actions: UiAction::ALL.to_vec(),
        error: context.settings_save_error.clone(),
    }
}

/// The Clock's Scenario Settings page showing: its rows' controls and Back,
/// with the focused one selected, and Start Game.
fn launcher_clock_inventory(context: &UiInventoryContext) -> UiInventory {
    let mut controls = context.clock_controls.clone();
    controls.push(UiControl::new(
        "launcher.settings.start",
        "Start Game",
        context.launch_available,
    ));
    UiInventory {
        selected_control: context.clock_selected.clone(),
        controls,
        actions: UiAction::ALL.to_vec(),
        error: context.launcher_error.clone(),
    }
}

/// The Clock's page showing in its pause menu: its rows' controls, with the
/// focused row selected. None of them take a press while the host applies a
/// change.
fn pause_clock_inventory(context: &UiInventoryContext) -> UiInventory {
    let mut controls = context.clock_controls.clone();
    for control in &mut controls {
        control.enabled = !context.clock_controls_pending;
    }
    UiInventory {
        selected_control: context.clock_selected.clone(),
        controls,
        actions: if context.clock_controls_pending {
            vec![]
        } else {
            UiAction::ALL.to_vec()
        },
        error: context
            .clock_settings_error
            .clone()
            .or_else(|| context.clock_activity_refusal.clone())
            .or_else(|| context.scenario_error.clone()),
    }
}

fn selected_from_index(ids: &[&str], index: i32) -> Option<String> {
    usize::try_from(index)
        .ok()
        .and_then(|index| ids.get(index))
        .map(|id| (*id).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(scenario: &str) -> UiInventoryContext {
        UiInventoryContext {
            selected_scenario: scenario.into(),
            launch_available: true,
            match_start: "Ships".into(),
            match_climate: "Varied".into(),
            combat_break_interval: "15".into(),
            combat_break_duration: "4".into(),
            combat_mission: "Dogfight".into(),
            spacewars_preset: "Small Duel".into(),
            spacewars_planets: "on".into(),
            spacewars_asteroids: "off".into(),
            spacewars_player_health: "125".into(),
            spacewars_player_1: "human".into(),
            spacewars_player_2: "rule bot".into(),
            spacewars_player_3: "value v13".into(),
            spacewars_player_4: "value v13".into(),
            spacewars_seat_count: 2,
            spacewars_match_mode: "1v1".into(),
            spacewars_sides: [
                "Side 1".into(),
                "Side 2".into(),
                "Side 3".into(),
                "Side 4".into(),
            ],
            pizza_desired_balls: "75".into(),
            pizza_live_ball_limit: "500".into(),
            pizza_spawn_rate: "0.10".into(),
            pizza_automatic_events: true,
            pizza_event_available: false,
            pizza_event_can_trigger: false,
            pizza_event_status: String::new(),
            nes_cartridge_name: "Demo Cartridge".into(),
            nes_peer: "Local".into(),
            ..Default::default()
        }
    }

    fn control_ids(inventory: &UiInventory) -> Vec<&str> {
        inventory
            .controls
            .iter()
            .map(|control| control.id.as_str())
            .collect()
    }

    #[test]
    fn classifies_all_ui_screens() {
        let cases = [
            (
                ScreenVisibility {
                    launcher: true,
                    training: true,
                    ..Default::default()
                },
                UiScreen::LauncherTraining,
            ),
            (
                ScreenVisibility {
                    launcher: true,
                    ..Default::default()
                },
                UiScreen::LauncherMain,
            ),
            (
                ScreenVisibility {
                    launcher: true,
                    launcher_settings: true,
                    ..Default::default()
                },
                UiScreen::LauncherSettings,
            ),
            (
                ScreenVisibility {
                    launcher: true,
                    launcher_controls: true,
                    ..Default::default()
                },
                UiScreen::LauncherControls,
            ),
            (
                ScreenVisibility {
                    launcher: true,
                    touch_test: true,
                    ..Default::default()
                },
                UiScreen::LauncherTouchTest,
            ),
            (ScreenVisibility::default(), UiScreen::Gameplay),
            (
                ScreenVisibility {
                    ingame_menu: true,
                    ..Default::default()
                },
                UiScreen::PauseMain,
            ),
            (
                ScreenVisibility {
                    ingame_menu: true,
                    ingame_controls: true,
                    ..Default::default()
                },
                UiScreen::PauseControls,
            ),
            (
                ScreenVisibility {
                    game_over: true,
                    ..Default::default()
                },
                UiScreen::GameOver,
            ),
        ];

        for (visibility, expected) in cases {
            assert_eq!(classify_screen(visibility), expected);
        }
    }

    #[test]
    fn classification_uses_visible_layer_order() {
        for (launcher, expected) in [(true, UiScreen::LauncherInfo), (false, UiScreen::PauseInfo)] {
            assert_eq!(
                classify_screen(ScreenVisibility {
                    launcher,
                    sound: true,
                    device_info: true,
                    ingame_menu: !launcher,
                    ..Default::default()
                }),
                expected
            );
        }
        assert_eq!(
            classify_screen(ScreenVisibility {
                device_info: true,
                ..Default::default()
            }),
            UiScreen::Gameplay,
            "a stale child flag alone must not hide gameplay"
        );
        assert_eq!(
            classify_screen(ScreenVisibility {
                launcher_busy: true,
                launcher: true,
                launcher_settings: true,
                touch_test: true,
                ..Default::default()
            }),
            UiScreen::LauncherBusy
        );
        assert_eq!(
            classify_screen(ScreenVisibility {
                launcher_busy: false,
                updates: false,
                sound: false,
                device_info: false,
                controllers: false,
                network: false,
                stations: false,
                autostart: false,
                timezone: false,
                power: false,
                launcher: true,
                launcher_controls: true,
                launcher_settings: true,
                touch_test: true,
                ingame_menu: true,
                ingame_controls: true,
                game_over: true,
                ingame_clock: true,
                clock_page: crate::clock_menu::Page::Top,
                clock_fonts: false,
                training: false,
                art_studio: false,
            }),
            UiScreen::LauncherTouchTest
        );
        assert_eq!(
            classify_screen(ScreenVisibility {
                launcher: true,
                launcher_controls: true,
                launcher_settings: true,
                game_over: true,
                ..Default::default()
            }),
            UiScreen::LauncherControls
        );
        assert_eq!(
            classify_screen(ScreenVisibility {
                ingame_menu: true,
                ingame_controls: true,
                game_over: true,
                ..Default::default()
            }),
            UiScreen::GameOver
        );
    }

    #[test]
    fn busy_inventory_reports_progress_without_exposing_menu_actions() {
        let mut context = context("pizza");
        context.launcher_busy_stage = "saving_settings".into();
        context.launcher_busy_elapsed = "12.4 s".into();
        let inventory = inventory_for_screen(UiScreen::LauncherBusy, &context);
        assert!(inventory.actions.is_empty());
        assert!(inventory.selected_control.is_none());
        assert!(inventory.controls.iter().all(|control| !control.enabled));
        assert_eq!(
            inventory.controls[0].value.as_deref(),
            Some("saving_settings")
        );
        assert_eq!(inventory.controls[1].value.as_deref(), Some("12.4 s"));
    }

    #[test]
    fn launcher_main_reports_actions_selection_readiness_and_error() {
        let mut context = context("nes");
        context.launcher_focus_index = 0;
        context.launch_available = false;
        context.launcher_error = Some("No cartridge selected".into());
        context.settings_save_error = Some("Storage is not writable".into());

        let inventory = inventory_for_screen(UiScreen::LauncherMain, &context);

        assert_eq!(
            inventory.selected_control.as_deref(),
            Some("launcher.scenario")
        );
        assert_eq!(
            control_ids(&inventory),
            [
                "launcher.scenario.previous",
                "launcher.scenario.next",
                "launcher.scenarios.show_all",
                "launcher.start",
                "launcher.settings",
                "launcher.controls",
                "launcher.multiplayer",
                "launcher.sound",
                "launcher.quit",
                "launcher.art-studio",
                "launcher.training",
            ]
        );
        assert!(!inventory.controls[3].enabled);
        assert_eq!(inventory.controls[0].value.as_deref(), Some("nes"));
        assert_eq!(inventory.error.as_deref(), Some("No cartridge selected"));

        context.launcher_error = None;
        assert_eq!(
            inventory_for_screen(UiScreen::LauncherMain, &context)
                .error
                .as_deref(),
            Some("Storage is not writable"),
        );
        context.settings_save_error = None;
        assert!(
            inventory_for_screen(UiScreen::LauncherMain, &context)
                .error
                .is_none()
        );
    }

    #[test]
    fn settings_inventory_matches_each_scenario() {
        let cases = [
            ("spacewars", 38, "launcher.settings.match.player-2"),
            (
                "spacewars-classic",
                12,
                "launcher.settings.spacewars.player-2",
            ),
            ("pizza", 10, "launcher.settings.pizza.live-ball-limit"),
            ("rover-lab", 2, "launcher.settings.back"),
            (
                "spacewars-surface-blocks",
                4,
                "launcher.settings.expedition.players",
            ),
            (
                "spacewars-surface-contour",
                4,
                "launcher.settings.expedition.players",
            ),
            (
                "spacewars-surface-round",
                4,
                "launcher.settings.expedition.players",
            ),
            ("falling", 2, "launcher.settings.back"),
            ("nes", 6, "launcher.settings.nes.cartridge"),
            (
                "surface-expedition",
                4,
                "launcher.settings.expedition.players",
            ),
        ];

        for (scenario, control_count, selected) in cases {
            let mut context = context(scenario);
            context.launcher_settings_focus_index = match scenario {
                "surface-expedition"
                | "spacewars-terrain"
                | "spacewars-surface-blocks"
                | "spacewars-surface-contour"
                | "spacewars-surface-round" => 0,
                "spacewars" => 2,
                "spacewars-classic" => 4,
                "pizza" => 3,
                "rover-lab" => 0,
                "falling" => 0,
                "nes" => 0,
                _ => unreachable!(),
            };
            let inventory = inventory_for_screen(UiScreen::LauncherSettings, &context);

            assert_eq!(inventory.controls.len(), control_count);
            assert_eq!(inventory.selected_control.as_deref(), Some(selected));
            assert_eq!(
                control_ids(&inventory)[control_count - 2..],
                ["launcher.settings.back", "launcher.settings.start"]
            );
        }
    }

    /// Confirm leaves the settings page only on its final index, so the focus
    /// order must name one control for every index the launcher can reach and
    /// end on Back. A missing entry slides Back onto a switch, which then both
    /// reports and toggles the wrong control.
    #[test]
    fn launcher_settings_focus_order_names_every_index_and_ends_on_back() {
        for scenario in [
            "nes",
            "pizza",
            "spacewars",
            "spacewars-classic",
            "spacewars-terrain-combat",
            "spacewars-terrain-travel",
            "surface-expedition",
        ] {
            let mut context = context(scenario);
            let mut named = Vec::new();
            for focus in 0..crate::launcher_settings_item_count_for(scenario) {
                context.launcher_settings_focus_index = focus;
                named.push(
                    launcher_settings_inventory(&context)
                        .selected_control
                        .unwrap_or_else(|| panic!("{scenario} index {focus} names no control")),
                );
            }
            assert_eq!(
                named.last().map(String::as_str),
                Some("launcher.settings.back"),
                "{scenario} must end on Back"
            );
            let mut unique = named.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), named.len(), "{scenario} repeats a control");
        }
    }

    #[test]
    fn settings_choices_expose_the_visible_value() {
        let inventory =
            inventory_for_screen(UiScreen::LauncherSettings, &context("spacewars-classic"));
        let value = |id: &str| {
            inventory
                .controls
                .iter()
                .find(|control| control.id == id)
                .and_then(|control| control.value.as_deref())
        };

        assert_eq!(
            value("launcher.settings.spacewars.preset.previous"),
            Some("Small Duel")
        );
        assert_eq!(
            value("launcher.settings.spacewars.player-health.next"),
            Some("125%")
        );
    }

    #[test]
    fn pause_inventory_tracks_dynamic_benchmark_and_selection() {
        let mut context = context("pizza");
        context.benchmark_available = true;
        context.ingame_menu_focus_index = 2;
        let with_benchmark = inventory_for_screen(UiScreen::PauseMain, &context);
        assert_eq!(
            with_benchmark.selected_control.as_deref(),
            Some("pause.benchmark")
        );
        assert!(control_ids(&with_benchmark).contains(&"pause.benchmark"));

        context.benchmark_available = false;
        let without_benchmark = inventory_for_screen(UiScreen::PauseMain, &context);
        assert_eq!(
            without_benchmark.selected_control.as_deref(),
            Some("pause.controls")
        );
        assert!(!control_ids(&without_benchmark).contains(&"pause.benchmark"));
    }

    #[test]
    fn static_screens_report_their_visible_controls() {
        let mut context = context("spacewars-classic");
        context.launcher_controls_focus_index = 1;
        context.game_over_focus_index = 1;

        let cases = [
            (
                UiScreen::LauncherControls,
                Some("launcher.controls.touch-test"),
                vec![
                    "launcher.controls.back",
                    "launcher.controls.touch-test",
                    "launcher.controls.start",
                ],
            ),
            (
                UiScreen::LauncherTouchTest,
                None,
                vec!["launcher.touch-test.done"],
            ),
            (UiScreen::Gameplay, None, vec![]),
            (
                UiScreen::PauseControls,
                Some("pause.controls.back"),
                vec!["pause.controls.back", "pause.controls.resume"],
            ),
            (
                UiScreen::GameOver,
                Some("game-over.return-to-launcher"),
                vec!["game-over.play-again", "game-over.return-to-launcher"],
            ),
        ];

        for (screen, selected, ids) in cases {
            let inventory = inventory_for_screen(screen, &context);
            assert_eq!(inventory.selected_control.as_deref(), selected);
            assert_eq!(control_ids(&inventory), ids);
        }
    }

    #[test]
    fn reports_only_actions_handled_by_each_screen() {
        let context = context("spacewars");
        let cases = [
            (
                UiScreen::LauncherMain,
                vec![
                    UiAction::Up,
                    UiAction::Down,
                    UiAction::Left,
                    UiAction::Right,
                    UiAction::Confirm,
                    UiAction::Start,
                    UiAction::Controls,
                ],
            ),
            (UiScreen::LauncherSettings, UiAction::ALL.to_vec()),
            (UiScreen::LauncherControls, UiAction::ALL.to_vec()),
            (
                UiScreen::LauncherTouchTest,
                vec![UiAction::Back, UiAction::Controls],
            ),
            (UiScreen::Gameplay, vec![]),
            (UiScreen::PauseMain, UiAction::ALL.to_vec()),
            (
                UiScreen::PauseControls,
                vec![
                    UiAction::Confirm,
                    UiAction::Back,
                    UiAction::Start,
                    UiAction::Controls,
                ],
            ),
            (
                UiScreen::GameOver,
                vec![
                    UiAction::Up,
                    UiAction::Down,
                    UiAction::Left,
                    UiAction::Right,
                    UiAction::Confirm,
                    UiAction::Back,
                    UiAction::Start,
                ],
            ),
        ];

        for (screen, expected) in cases {
            assert_eq!(inventory_for_screen(screen, &context).actions, expected);
        }
    }

    #[test]
    fn every_enabled_control_has_a_semantic_activation_mapping() {
        for scenario in [
            "spacewars",
            "pizza",
            "clock",
            "rover-lab",
            "falling",
            "nes",
            "spacewars-terrain-combat",
            "spacewars-terrain-duel",
            "spacewars-terrain-travel",
            "spacewars-terrain-travel-duel",
            "spacewars-terrain-arena",
            "spacewars-terrain-arena-duel",
        ] {
            let context = context(scenario);
            for screen in [
                UiScreen::LauncherMain,
                UiScreen::LauncherSettings,
                UiScreen::LauncherSound,
                UiScreen::LauncherControls,
                UiScreen::LauncherTouchTest,
                UiScreen::Gameplay,
                UiScreen::PauseMain,
                UiScreen::PauseSound,
            ] {
                assert_inventory_is_activatable(screen, &context);
            }
        }

        for benchmark_available in [false, true] {
            let mut context = context("spacewars");
            context.benchmark_available = benchmark_available;
            for screen in [
                UiScreen::Gameplay,
                UiScreen::PauseMain,
                UiScreen::PauseControls,
                UiScreen::GameOver,
            ] {
                assert_inventory_is_activatable(screen, &context);
            }
        }
    }

    /// Each menu's Clock pages list the page's controls, with Back among
    /// them, and report the page's screen. The pause menu's pages take no
    /// press while the host applies a change, and Scenario Settings add Start
    /// Game.
    #[test]
    fn clock_pages_report_their_controls_selection_and_screen_in_both_menus() {
        use crate::clock_menu::{Menu, Page};
        let mut pause = context("clock");
        pause.clock_controls = vec![
            UiControl::new("pause.clock.falling", "Falling", true).with_value("On"),
            UiControl::new("pause.clock.falling.play", "Play", true),
            UiControl::new("pause.clock.back", "Back", true),
        ];
        pause.clock_selected = Some("pause.clock.falling".into());
        let inventory = inventory_for_screen(UiScreen::PauseClockEvents, &pause);
        assert_eq!(
            inventory.selected_control.as_deref(),
            Some("pause.clock.falling")
        );
        assert_eq!(inventory.controls, pause.clock_controls);
        assert_eq!(inventory.actions, UiAction::ALL.to_vec());
        pause.clock_controls_pending = true;
        let pending = inventory_for_screen(UiScreen::PauseClockEvents, &pause);
        assert!(pending.controls.iter().all(|control| !control.enabled));
        assert!(pending.actions.is_empty());
        // A refused Play says why, as the page does.
        pause.clock_controls_pending = false;
        pause.clock_activity_refusal = Some("Crow is already visiting".into());
        let refused = inventory_for_screen(UiScreen::PauseClockEvents, &pause);
        assert_eq!(refused.error.as_deref(), Some("Crow is already visiting"));
        pause.clock_activity_refusal = None;

        let mut launcher = context("clock");
        launcher.clock_controls = vec![
            UiControl::new("launcher.settings.clock.falling", "Falling", true).with_value("On"),
            UiControl::new("launcher.settings.back", "Back", true),
        ];
        launcher.clock_selected = Some("launcher.settings.back".into());
        for screen in [
            UiScreen::LauncherSettings,
            UiScreen::LauncherClockLook,
            UiScreen::LauncherClockBedtime,
            UiScreen::LauncherClockEvents,
        ] {
            let inventory = inventory_for_screen(screen, &launcher);
            assert_eq!(
                inventory.selected_control.as_deref(),
                Some("launcher.settings.back"),
                "{screen}"
            );
            assert_eq!(
                control_ids(&inventory),
                [
                    "launcher.settings.clock.falling",
                    "launcher.settings.back",
                    "launcher.settings.start"
                ],
                "{screen}"
            );
            assert_eq!(inventory.actions, UiAction::ALL.to_vec(), "{screen}");
        }

        for page in [Page::Top, Page::Look, Page::Bedtime, Page::Events] {
            assert_eq!(
                classify_screen(ScreenVisibility {
                    ingame_menu: true,
                    ingame_clock: true,
                    clock_page: page,
                    ..Default::default()
                }),
                page.screen(Menu::Pause)
            );
            assert_eq!(
                classify_screen(ScreenVisibility {
                    launcher: true,
                    launcher_settings: true,
                    clock_page: page,
                    ..Default::default()
                }),
                page.screen(Menu::Launcher)
            );
        }
    }

    #[test]
    fn automatic_match_results_keep_normal_selection_and_actions() {
        let mut context = context("spacewars");
        for selected in 0..3 {
            context.game_over_focus_index = selected;
            context.automatic = false;
            let manual = inventory_for_screen(UiScreen::GameOver, &context);
            context.automatic = true;
            let automatic = inventory_for_screen(UiScreen::GameOver, &context);
            assert_eq!(automatic.selected_control, manual.selected_control);
            assert_eq!(automatic.actions, manual.actions);
            assert_eq!(
                automatic
                    .controls
                    .iter()
                    .filter(|c| c.enabled)
                    .collect::<Vec<_>>(),
                manual
                    .controls
                    .iter()
                    .filter(|c| c.enabled)
                    .collect::<Vec<_>>()
            );
        }
    }

    fn assert_inventory_is_activatable(screen: UiScreen, context: &UiInventoryContext) {
        for control in inventory_for_screen(screen, context)
            .controls
            .into_iter()
            .filter(|control| control.enabled)
        {
            assert!(
                crate::ui_activation::supports(&control.id, context.benchmark_available),
                "{} on {screen} has no semantic activation mapping",
                control.id
            );
        }
    }

    #[test]
    fn errors_follow_the_screen_that_displays_them() {
        let mut context = context("spacewars");
        context.launcher_error = Some("launcher failed".into());
        context.scenario_error = Some("scenario failed".into());

        assert_eq!(
            inventory_for_screen(UiScreen::LauncherSettings, &context)
                .error
                .as_deref(),
            Some("launcher failed")
        );
        assert_eq!(
            inventory_for_screen(UiScreen::Gameplay, &context)
                .error
                .as_deref(),
            Some("scenario failed")
        );
        assert_eq!(
            inventory_for_screen(UiScreen::LauncherTouchTest, &context).error,
            None
        );
    }

    #[test]
    fn remote_guest_menus_keep_host_actions_hidden() {
        let mut context = context("remote");
        context.remote_guest_active = true;
        context.benchmark_available = true;
        context.ingame_menu_focus_index = 1;
        let pause = inventory_for_screen(UiScreen::PauseMain, &context);
        let pause_ids: Vec<&str> = pause.controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            pause_ids,
            vec!["pause.resume", "pause.return-to-launcher", "pause.sound"]
        );
        assert_eq!(
            pause.selected_control.as_deref(),
            Some("pause.return-to-launcher")
        );

        let over = inventory_for_screen(UiScreen::GameOver, &context);
        let over_ids: Vec<&str> = over.controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(over_ids, vec!["game-over.return-to-launcher"]);
        assert_eq!(
            over.selected_control.as_deref(),
            Some("game-over.return-to-launcher")
        );
    }

    #[test]
    fn material_match_settings_inventory_tracks_two_three_and_four_seats() {
        for seat_count in [2usize, 3, 4] {
            let mut ctx = context("spacewars");
            ctx.spacewars_seat_count = seat_count;
            let expected_ids = material_match_setting_ids(seat_count);
            let mut named = Vec::new();
            for focus in 0..expected_ids.len() as i32 {
                ctx.launcher_settings_focus_index = focus;
                named.push(
                    launcher_settings_inventory(&ctx)
                        .selected_control
                        .unwrap_or_else(|| {
                            panic!("spacewars ({seat_count} seats) focus {focus} names no control")
                        }),
                );
            }
            assert_eq!(
                named.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_ids
            );
            assert_eq!(
                named.last().map(String::as_str),
                Some("launcher.settings.back")
            );

            let inv = inventory_for_screen(UiScreen::LauncherSettings, &ctx);
            let ids = control_ids(&inv);
            assert!(ids.contains(&"launcher.settings.match.starfield.next"));
            assert!(ids.contains(&"launcher.settings.match.starfield.previous"));
            assert!(ids.contains(&"launcher.settings.match.water.next"));
            assert!(ids.contains(&"launcher.settings.match.water.previous"));
            assert!(ids.contains(&"launcher.settings.match.atmospheres.next"));
            assert!(ids.contains(&"launcher.settings.match.atmospheres.previous"));
            assert!(ids.contains(&"launcher.settings.match.wind.next"));
            assert!(ids.contains(&"launcher.settings.match.wind.previous"));
            assert!(ids.contains(&"launcher.settings.match.storms.next"));
            assert!(ids.contains(&"launcher.settings.match.storms.previous"));
            assert!(ids.contains(&"launcher.settings.match.start.next"));
            assert!(ids.contains(&"launcher.settings.match.start.previous"));
            assert!(ids.contains(&"launcher.settings.match.plants.previous"));
            assert!(ids.contains(&"launcher.settings.match.wildlife.previous"));
            assert!(ids.contains(&"launcher.settings.match.plants.next"));
            assert!(ids.contains(&"launcher.settings.match.wildlife.next"));
            assert!(ids.contains(&"launcher.settings.match.climate.previous"));
            assert!(ids.contains(&"launcher.settings.match.climate.next"));
            assert_eq!(
                ids.contains(&"launcher.settings.match.player-3.next"),
                seat_count >= 3
            );
            assert_eq!(
                ids.contains(&"launcher.settings.match.side-3.next"),
                seat_count >= 3
            );
            assert_eq!(
                ids.contains(&"launcher.settings.match.player-4.next"),
                seat_count == 4
            );
            assert_eq!(
                ids.contains(&"launcher.settings.match.side-4.next"),
                seat_count == 4
            );
            for control in inv.controls.iter().filter(|c| c.enabled) {
                assert!(
                    crate::ui_activation::supports_for_seats(&control.id, false, seat_count),
                    "{} missing activation target for {seat_count} seats",
                    control.id
                );
            }
        }
    }
}
