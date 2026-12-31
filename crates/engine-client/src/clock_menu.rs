//! The Clock's pages of rows. The Clock's pause menu opens on its own page,
//! which resumes, and leads to the activities, to the settings and to More
//! (Controls, Restart, Return to Launcher and App Settings). The activities are
//! Play as, Invite and Events. Each of their rows says what its choice would
//! do now, or why it can't happen, and a press asks the Clock to make it. The
//! settings are a top page and the two it opens, Look and Events, and two
//! menus show them. In the pause menu they can also play each event from its
//! row. The settings' rows come from the settings
//! table, so a setting added there appears on its page in both menus, with
//! nothing to change here.
//!
//! The window holds which page shows, the focused row and the seat Play as is
//! for, and the rows' models hold the settings or the activities they show.
//! Keyboard, gamepad, touch and control-ID activation all move between pages
//! through here.

use std::any::Any;

use engine_common::{ClockEventKind, ClockSettings};
use scenario_clock::{
    ActivityChoice, ActivityGroup, ActivityOutcome, ActivityOutlook, ActivityRefusal, ClockActivity,
};
use slint::{Model, ModelRc, ModelTracker, VecModel};
use spacewars_control::{UiAction, UiControl, UiScreen};

use crate::clock_settings_table::{self, ClockSetting, Section};
use crate::{ClockMenuPages, MainWindow, SettingsListRow, SettingsRowKind};

/// A menu that shows the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    /// The Clock's pause menu, over the paused Clock.
    Pause,
    /// The Clock's Scenario Settings, in the launcher.
    Launcher,
}

impl Menu {
    /// The menu showing the pages, if one is. The help covers the pause
    /// menu's pages while it shows.
    pub(crate) fn showing(window: &MainWindow) -> Option<Self> {
        if window.get_launcher_visible() {
            (window.get_launcher_settings_visible() && window.get_launcher_scenario() == "clock")
                .then_some(Self::Launcher)
        } else {
            (window.get_ingame_clock_visible() && !window.get_ingame_controls_visible())
                .then_some(Self::Pause)
        }
    }

    /// The page the menu opens on.
    pub(crate) const fn first_page(self) -> Page {
        match self {
            Self::Pause => Page::Activities,
            Self::Launcher => Page::Top,
        }
    }

    /// The focused row on the page showing, or Back after the last row.
    pub(crate) fn focus(self, window: &MainWindow) -> i32 {
        match self {
            Self::Pause => window.get_ingame_clock_focus_index(),
            Self::Launcher => window.get_launcher_settings_focus_index(),
        }
    }

    pub(crate) fn set_focus(self, window: &MainWindow, index: i32) {
        match self {
            Self::Pause => {
                // A refusal is about the row it was asked of.
                if index != window.get_ingame_clock_focus_index() {
                    window.set_clock_activity_refusal("".into());
                }
                window.set_ingame_clock_focus_index(index);
            }
            Self::Launcher => window.set_launcher_settings_focus_index(index),
        }
    }

    /// The control API's name for the row named `id` on `page`, or for its
    /// Back. The pause menu's first page and More keep the names the pause
    /// menu's controls have in every scenario, and Settings is `pause.clock`.
    /// The activities' rows are named after their page: `pause.play.`,
    /// `pause.invite.` and `pause.events.`. In the launcher, Back keeps the
    /// name it has in every scenario's settings.
    fn control(self, page: Page, id: &str) -> String {
        match (self, page, id) {
            (Self::Pause, Page::Activities, "settings") => "pause.clock".into(),
            (Self::Pause, Page::Activities, _) => format!("pause.{id}"),
            (Self::Pause, Page::Play, _) => format!("pause.play.{id}"),
            (Self::Pause, Page::Invite, _) => format!("pause.invite.{id}"),
            (Self::Pause, Page::Start, _) => format!("pause.events.{id}"),
            (Self::Pause, Page::More, "back") => "pause.more.back".into(),
            (Self::Pause, Page::More, _) => format!("pause.{id}"),
            (Self::Pause, _, _) => format!("pause.clock.{id}"),
            (Self::Launcher, _, "back") => "launcher.settings.back".into(),
            (Self::Launcher, _, _) => format!("launcher.settings.clock.{id}"),
        }
    }

    /// The menu's pages, as the window holds them.
    fn pages(self, window: &MainWindow) -> ClockMenuPages {
        match self {
            Self::Pause => window.get_clock_menu_pause(),
            Self::Launcher => window.get_clock_menu_launcher(),
        }
    }
}

/// A Clock page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    /// The pause menu's first page: Resume, the activities, Settings and
    /// More.
    Activities,
    /// Play as: the seat, the characters it can play, and Stop playing while
    /// it plays one.
    Play,
    /// Invite: the visitors that come in by themselves.
    Invite,
    /// Events, to start one now: every event that isn't a visitor. The
    /// settings' Events page is [`Page::Events`].
    Start,
    /// The pause menu's Controls, Restart, Return to Launcher and App
    /// Settings.
    More,
    /// The settings' top page, which the launcher's Scenario Settings open
    /// on.
    #[default]
    Top,
    Look,
    Bedtime,
    Artwork,
    Events,
}

impl Page {
    /// The window's name for the page, in `clock-menu-page`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Activities => "activities",
            Self::Play => "play",
            Self::Invite => "invite",
            Self::Start => "start",
            Self::More => "more",
            Self::Top => "top",
            Self::Look => "look",
            Self::Bedtime => "bedtime",
            Self::Artwork => "artwork",
            Self::Events => "events",
        }
    }

    /// The page the window names, or the top page for a name it doesn't know.
    pub(crate) fn named(name: &str) -> Self {
        match name {
            "activities" => Self::Activities,
            "play" => Self::Play,
            "invite" => Self::Invite,
            "start" => Self::Start,
            "more" => Self::More,
            "look" => Self::Look,
            "bedtime" => Self::Bedtime,
            "artwork" => Self::Artwork,
            "events" => Self::Events,
            _ => Self::Top,
        }
    }

    /// The screen the control API reports while `menu` shows the page. The
    /// Clock's first page is its pause menu, `pause.main`.
    pub(crate) const fn screen(self, menu: Menu) -> UiScreen {
        match (menu, self) {
            (Menu::Pause, Self::Activities) => UiScreen::PauseMain,
            (Menu::Pause, Self::Play) => UiScreen::PausePlay,
            (Menu::Pause, Self::Invite) => UiScreen::PauseInvite,
            (Menu::Pause, Self::Start) => UiScreen::PauseEvents,
            (Menu::Pause, Self::More) => UiScreen::PauseMore,
            (Menu::Pause, Self::Top) => UiScreen::PauseClock,
            (Menu::Pause, Self::Look) => UiScreen::PauseClockLook,
            (Menu::Pause, Self::Bedtime) => UiScreen::PauseClockBedtime,
            (Menu::Pause, Self::Artwork) => UiScreen::PauseClockArtwork,
            (Menu::Pause, Self::Events) => UiScreen::PauseClockEvents,
            (
                Menu::Launcher,
                Self::Activities | Self::Play | Self::Invite | Self::Start | Self::More | Self::Top,
            ) => UiScreen::LauncherSettings,
            (Menu::Launcher, Self::Look) => UiScreen::LauncherClockLook,
            (Menu::Launcher, Self::Bedtime) => UiScreen::LauncherClockBedtime,
            (Menu::Launcher, Self::Artwork) => UiScreen::LauncherClockArtwork,
            (Menu::Launcher, Self::Events) => UiScreen::LauncherClockEvents,
        }
    }

    /// The page that opens this one in `menu`, and its row that does.
    const fn parent(self, menu: Menu) -> Option<(Self, &'static str)> {
        match (menu, self) {
            (Menu::Pause, Self::Play) => Some((Self::Activities, "play")),
            (Menu::Pause, Self::Invite) => Some((Self::Activities, "invite")),
            (Menu::Pause, Self::Start) => Some((Self::Activities, "events")),
            (Menu::Pause, Self::More) => Some((Self::Activities, "more")),
            (Menu::Pause, Self::Top) => Some((Self::Activities, "settings")),
            (_, Self::Bedtime) => Some((Self::Look, "bedtime")),
            (_, Self::Artwork) => Some((Self::Look, "artwork")),
            (_, Self::Look) => Some((Self::Top, "look")),
            (_, Self::Events) => Some((Self::Top, "events")),
            (
                _,
                Self::Activities | Self::Play | Self::Invite | Self::Start | Self::More | Self::Top,
            ) => None,
        }
    }

    /// Whether the page ends in Back. The pause menu's first page doesn't:
    /// Resume leaves it.
    pub(crate) const fn has_back(self) -> bool {
        !matches!(self, Self::Activities)
    }
}

/// Shows every page's rows for `settings` in both menus, and keeps the
/// settings with the rows for [`settings`] to read back. The activity pages
/// keep what they show, and the Clock card shows a line about the time and the
/// events.
pub(crate) fn publish(window: &MainWindow, settings: &ClockSettings) {
    let model = |rows| -> ModelRc<SettingsListRow> {
        ModelRc::new(PageRows {
            shown: *settings,
            rows: VecModel::from(rows),
        })
    };
    let pack = if window.get_art_local() {
        "Local PNGs"
    } else if window.get_art_trial() {
        "Trial PNGs"
    } else {
        "Original"
    };
    let pages = |menu, activities| ClockMenuPages {
        activities: model(rows(menu, Page::Activities, settings, pack)),
        more: model(rows(menu, Page::More, settings, pack)),
        top: model(rows(menu, Page::Top, settings, pack)),
        look: model(rows(menu, Page::Look, settings, pack)),
        bedtime: model(rows(menu, Page::Bedtime, settings, pack)),
        artwork: model(rows(menu, Page::Artwork, settings, pack)),
        events: model(rows(menu, Page::Events, settings, pack)),
        ..activities
    };
    window.set_clock_menu_pause(pages(Menu::Pause, window.get_clock_menu_pause()));
    window.set_clock_menu_launcher(pages(Menu::Launcher, ClockMenuPages::default()));
    window.set_clock_menu_summary(
        format!(
            "{}  ·  local time  ·  {} events",
            value("time-format", settings),
            value("event-profile", settings)
        )
        .into(),
    );
}

/// The settings the pages show, as last published.
pub(crate) fn settings(window: &MainWindow) -> Option<ClockSettings> {
    window
        .get_clock_menu_pause()
        .top
        .as_any()
        .downcast_ref::<PageRows<ClockSettings>>()
        .map(|rows| rows.shown)
}

/// Shows what each activity would do now, as the paused Clock says, on the
/// pause menu's activity pages, Play as for the seat it is for. Pages that
/// already show it are left as they are.
pub(crate) fn publish_activities(window: &MainWindow, activities: &[ActivityChoice]) {
    let seat = seat(window);
    let pages = window.get_clock_menu_pause();
    if pages
        .play
        .as_any()
        .downcast_ref::<PageRows<Choices>>()
        .is_some_and(|rows| rows.shown.seat == seat && rows.shown.activities == activities)
    {
        return;
    }
    let shown = Choices {
        activities: activities.to_vec(),
        seat,
    };
    let model = |page| -> ModelRc<SettingsListRow> {
        ModelRc::new(PageRows {
            rows: VecModel::from(choice_rows(page, &shown)),
            shown: shown.clone(),
        })
    };
    window.set_clock_menu_pause(ClockMenuPages {
        play: model(Page::Play),
        invite: model(Page::Invite),
        start: model(Page::Start),
        ..pages
    });
}

/// The seat that Play as is for: 1 or 2.
pub(crate) fn seat(window: &MainWindow) -> u8 {
    if window.get_clock_play_seat() == 2 {
        2
    } else {
        1
    }
}

/// Points Play as at `seat`, and lists that seat's choices.
pub(crate) fn choose_seat(window: &MainWindow, seat: u8) {
    window.set_clock_play_seat(seat.into());
    let activities = window
        .get_clock_menu_pause()
        .play
        .as_any()
        .downcast_ref::<PageRows<Choices>>()
        .map(|rows| rows.shown.activities.clone())
        .unwrap_or_default();
    publish_activities(window, &activities);
}

/// The activity that the pause menu's row named `id`, on the page showing,
/// asks the Clock for: a choice on an activity page, or by its Play, the
/// event that a row of the settings' Events page switches.
pub(crate) fn activity(window: &MainWindow, id: &str) -> Option<ClockActivity> {
    match (page(window), id) {
        (Page::Play, "duck") => Some(ClockActivity::PlayDuck(seat(window))),
        (Page::Play, "stop") => Some(ClockActivity::StopPlaying(seat(window))),
        (Page::Invite | Page::Start | Page::Events, id) => event(id).map(ClockActivity::Event),
        _ => None,
    }
}

/// The Clock's rows on `page` in `menu`, each named by its control's ID after
/// the page's prefix: `pause.`, `pause.clock.` or `launcher.settings.clock.`.
/// The pause menu's first page and More have no rows in the launcher, and the
/// activity pages' rows come from the activities, through
/// [`publish_activities`].
pub(crate) fn rows(
    menu: Menu,
    page: Page,
    settings: &ClockSettings,
    pack: &str,
) -> Vec<SettingsListRow> {
    let mut rows = Rows {
        playable: menu == Menu::Pause,
        ..Rows::default()
    };
    match page {
        Page::Play | Page::Invite | Page::Start => {}
        Page::Activities | Page::More if menu == Menu::Launcher => {}
        Page::Activities => {
            rows.action("resume", "Resume", "Back to the Clock, as it was.");
            rows.page(
                "play",
                "Play as…",
                &group_summary(ActivityGroup::Play),
                "Play as a character, with Player 1's or Player 2's controls.",
            );
            rows.page(
                "invite",
                "Invite…",
                &group_summary(ActivityGroup::Invite),
                "Bring in a visitor now.",
            );
            rows.page(
                "events",
                "Events…",
                &group_summary(ActivityGroup::Events),
                "Start one of the Clock's events now.",
            );
            rows.page(
                "settings",
                "Settings",
                "Look · Events",
                "The Clock's look, and which events come and how often.",
            );
            rows.page(
                "more",
                "More…",
                "Controls · Restart · Launcher · System",
                "Controls, Restart, Return to Launcher and System.",
            );
        }
        Page::More => {
            rows.action("controls", "Controls", "What each key and button does.");
            rows.action(
                "restart",
                "Restart",
                "Starts the Clock over, with its settings.",
            );
            rows.action(
                "return-to-launcher",
                "Return to Launcher",
                "Leaves the Clock.",
            );
            rows.action(
                "sound",
                "System",
                "Sound, controllers, the network and more, for every scenario.",
            );
        }
        Page::Top => {
            rows.page(
                "look",
                "Look",
                &look_summary(settings),
                "Time, date, theme, lamps, afterglow, fonts and artwork.",
            );
            rows.page(
                "events",
                "Events",
                &events_summary(settings),
                match menu {
                    Menu::Pause => "How often events come, which ones, and Play to see one now.",
                    Menu::Launcher => "How often events come, and which ones.",
                },
            );
        }
        Page::Look => {
            for setting in clock_settings_table::SETTINGS {
                if setting.about().section == Section::Look {
                    rows.setting(setting, settings);
                }
            }
            rows.page(
                "bedtime",
                "Bedtime",
                &settings.bedtime.summary(settings.time_format),
                "Nighttime dim palette, screen sleep with tap-to-peek, and quiet nights.",
            );
            rows.page(
                "fonts",
                "Fonts",
                &fonts_summary(settings),
                "The digits' font, or a different one each minute.",
            );
            rows.page(
                "artwork",
                "Artwork",
                pack,
                "Choose creature artwork or open Art Studio.",
            );
        }
        Page::Bedtime => {
            for setting in clock_settings_table::SETTINGS {
                if setting.about().section == Section::Bedtime {
                    rows.setting(setting, settings);
                }
            }
        }
        Page::Artwork => {
            rows.push(
                "art-pack",
                "Active art pack",
                pack,
                if pack == "Trial PNGs" {
                    "Right keeps the local PNGs. Left returns to the originals."
                } else {
                    "Local PNGs update as you save them. This choice is saved on this device."
                },
                SettingsRowKind::Choice,
                false,
            );
            rows.action(
                "art-studio",
                "Open Art Studio",
                "Compare your PNGs with the originals and try them in Clock.",
            );
            rows.action(
                "restore-art",
                "Restore defaults",
                "Use original artwork. Your PNG files stay in their folder.",
            );
        }
        Page::Events => {
            let mut section = None;
            for setting in clock_settings_table::SETTINGS {
                let about = setting.about();
                if matches!(about.section, Section::Look | Section::Bedtime) {
                    continue;
                }
                if section != Some(about.section) {
                    section = Some(about.section);
                    if let Some(heading) = about.section.heading() {
                        rows.heading(heading);
                    }
                }
                rows.setting(setting, settings);
            }
        }
    }
    rows.rows
}

/// The event a setting switches, which its row can play.
pub(crate) fn event(id: &str) -> Option<ClockEventKind> {
    ClockEventKind::ALL
        .into_iter()
        .find(|kind| kind.as_str() == id)
}

/// The page showing.
pub(crate) fn page(window: &MainWindow) -> Page {
    Page::named(&window.get_clock_menu_page())
}

/// The rows of the page showing in `menu`.
pub(crate) fn page_rows(window: &MainWindow, menu: Menu) -> ModelRc<SettingsListRow> {
    let pages = menu.pages(window);
    match page(window) {
        Page::Activities => pages.activities,
        Page::Play => pages.play,
        Page::Invite => pages.invite,
        Page::Start => pages.start,
        Page::More => pages.more,
        Page::Top => pages.top,
        Page::Look => pages.look,
        Page::Bedtime => pages.bedtime,
        Page::Artwork => pages.artwork,
        Page::Events => pages.events,
    }
}

/// The row at `index` on the page showing in `menu`, or `None` for Back,
/// which follows the rows.
pub(crate) fn row(window: &MainWindow, menu: Menu, index: i32) -> Option<SettingsListRow> {
    let index = usize::try_from(index).ok()?;
    page_rows(window, menu).row_data(index)
}

/// Shows `page` in `menu`, focused on its row named `focus`, or on its first
/// row.
pub(crate) fn show(window: &MainWindow, menu: Menu, page: Page, focus: Option<&str>) {
    if menu == Menu::Pause {
        window.set_clock_activity_refusal("".into());
    }
    window.set_clock_menu_page(page.name().into());
    let index = focus
        .and_then(|id| page_rows(window, menu).iter().position(|row| row.id == id))
        .unwrap_or(0);
    menu.set_focus(window, index as i32);
}

/// Starts `menu` over on its first page. The pause menu starts over each time
/// it opens, with Play as for Player 1. Scenario Settings start over each time
/// the launcher shows, or its scenario changes.
pub(crate) fn reset(window: &MainWindow, menu: Menu) {
    if menu == Menu::Pause {
        choose_seat(window, 1);
    }
    show(window, menu, menu.first_page(), None);
}

/// Keeps the page and row of the pause menu's Settings showing as the menu
/// closes, so that Settings reopen there, even after Restart.
pub(crate) fn leave_settings(window: &MainWindow) {
    let page = page(window);
    if matches!(
        page,
        Page::Top | Page::Look | Page::Bedtime | Page::Artwork | Page::Events
    ) {
        window.set_clock_settings_left_page(page.name().into());
        window.set_clock_settings_left_focus(Menu::Pause.focus(window));
    }
}

/// Starts the pause menu's Settings over on their top page: each launch of
/// the Clock does, and Back out of them.
pub(crate) fn forget_settings(window: &MainWindow) {
    window.set_clock_settings_left_page("".into());
    window.set_clock_settings_left_focus(0);
}

/// Opens the page that the row at `index` names, if it names one.
pub(crate) fn open_row(window: &MainWindow, menu: Menu, index: i32) {
    let Some(row) = row(window, menu, index) else {
        return;
    };
    match (page(window), row.id.as_str()) {
        (_, "settings") => {
            show(
                window,
                menu,
                Page::named(&window.get_clock_settings_left_page()),
                None,
            );
            menu.set_focus(window, window.get_clock_settings_left_focus());
        }
        (Page::Activities, "play") => show(window, menu, Page::Play, None),
        (Page::Activities, "invite") => show(window, menu, Page::Invite, None),
        (Page::Activities, "events") => show(window, menu, Page::Start, None),
        (_, "more") => show(window, menu, Page::More, None),
        (_, "look") => show(window, menu, Page::Look, None),
        (_, "events") => show(window, menu, Page::Events, None),
        (Page::Look, "bedtime") => show(window, menu, Page::Bedtime, None),
        (Page::Look, "artwork") => show(window, menu, Page::Artwork, None),
        (_, "fonts") => window.invoke_clock_fonts_open(),
        _ => {}
    }
}

/// Presses the menu's action row at `index`. An activity's row asks the
/// Clock to make its choice, as Play does, and the others do what they name.
pub(crate) fn press(window: &MainWindow, menu: Menu, index: i32) {
    let Some(row) = row(window, menu, index) else {
        return;
    };
    if activity(window, &row.id).is_some() {
        window.invoke_clock_menu_play(index);
        return;
    }
    match row.id.as_str() {
        "art-studio" => window.invoke_art_open(),
        "restore-art" => window.invoke_art_select(false),
        "resume" => window.invoke_ingame_resume(),
        "controls" => window.set_ingame_controls_visible(true),
        "restart" => window.invoke_ingame_restart(),
        "return-to-launcher" => window.invoke_ingame_return_launcher(),
        "sound" => window.invoke_sound_open(),
        _ => {}
    }
}

/// Back: to the page that opens this one, on the row that opens it. Back out
/// of the pause menu's Settings starts them over on their top page. From the
/// pause menu's first page Back resumes the Clock, and from the launcher's top
/// page it leaves the settings, which next open on their first row.
pub(crate) fn back(window: &MainWindow, menu: Menu) {
    let page = page(window);
    match page.parent(menu) {
        Some((parent, row)) => {
            if page == Page::Top {
                forget_settings(window);
            }
            show(window, menu, parent, Some(row));
        }
        None => match menu {
            Menu::Pause => window.invoke_ingame_resume(),
            Menu::Launcher => {
                reset(window, menu);
                window.set_launcher_settings_visible(false);
            }
        },
    }
}

/// Where Up or Down takes the focus from `focus`: the next row that way that
/// isn't a heading, with Back after the last row where the page has one, and
/// around from either end.
pub(crate) fn moved_focus(
    rows: &[SettingsListRow],
    back: bool,
    focus: i32,
    action: UiAction,
) -> i32 {
    let stops = (0..rows.len() + usize::from(back))
        .filter(|&index| {
            rows.get(index)
                .is_none_or(|row| row.kind != SettingsRowKind::Heading)
        })
        .collect::<Vec<_>>();
    let at = stops
        .iter()
        .position(|&stop| stop as i32 == focus)
        .unwrap_or(0);
    let next = match action {
        UiAction::Up => at + stops.len() - 1,
        UiAction::Down => at + 1,
        _ => at,
    };
    stops[next % stops.len()] as i32
}

/// The controls on the page showing in `menu`, as the control API lists them,
/// each with its row and the action that presses it there: a switch by its
/// name, a choice by its ‹ and ›, a page or an action by its name, Play, and
/// Back where the page has it.
pub(crate) fn targets(window: &MainWindow, menu: Menu) -> Vec<(UiControl, i32, UiAction)> {
    let page = page(window);
    let rows = page_rows(window, menu);
    let mut targets = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let index = index as i32;
        let id = menu.control(page, &row.id);
        let named = |label: &str| UiControl::new(id.as_str(), label, row.enabled);
        match row.kind {
            SettingsRowKind::Heading => continue,
            SettingsRowKind::Choice => {
                for (end, label, action) in [
                    ("previous", "‹", UiAction::Left),
                    ("next", "›", UiAction::Right),
                ] {
                    let control = UiControl::new(format!("{id}.{end}"), label, row.enabled);
                    targets.push((control.with_value(row.value.as_str()), index, action));
                }
            }
            SettingsRowKind::Switch => targets.push((
                named(&row.label).with_value(row.value.as_str()),
                index,
                UiAction::Right,
            )),
            SettingsRowKind::Page => targets.push((
                named(&row.label).with_value(row.value.as_str()),
                index,
                UiAction::Confirm,
            )),
            // An activity's row says what its choice would do now.
            SettingsRowKind::Action if !row.value.is_empty() => targets.push((
                named(&row.label).with_value(row.value.as_str()),
                index,
                UiAction::Confirm,
            )),
            SettingsRowKind::Action => targets.push((named(&row.label), index, UiAction::Confirm)),
        }
        if row.playable {
            let control = UiControl::new(format!("{id}.play"), "Play", row.enabled);
            targets.push((control, index, UiAction::Confirm));
        }
    }
    if page.has_back() {
        targets.push((
            UiControl::new(menu.control(page, "back"), "Back", true),
            rows.row_count() as i32,
            UiAction::Confirm,
        ));
    }
    targets
}

/// The focused row in `menu`, as the control API names it.
pub(crate) fn selected(window: &MainWindow, menu: Menu) -> String {
    let page = page(window);
    row(window, menu, menu.focus(window)).map_or_else(
        || menu.control(page, "back"),
        |row| menu.control(page, &row.id),
    )
}

/// The label of the setting's current value.
fn value(id: &str, settings: &ClockSettings) -> &'static str {
    let setting = clock_settings_table::find(id).expect("a setting in the table");
    setting.labels()[setting.index(settings)]
}

/// What the Look page holds, as its row on the top page shows it.
fn look_summary(settings: &ClockSettings) -> String {
    format!(
        "{} · Date {} · {}",
        value("time-format", settings),
        value("show-date", settings),
        value("theme", settings)
    )
}

/// How often events come, and how many of them are on.
fn events_summary(settings: &ClockSettings) -> String {
    let on = ClockEventKind::ALL
        .iter()
        .filter(|kind| settings.events.enabled(**kind))
        .count();
    format!(
        "{} · {on} of {} on",
        value("event-profile", settings),
        ClockEventKind::ALL.len()
    )
}

/// The chosen font, and whether it changes each minute.
fn fonts_summary(settings: &ClockSettings) -> String {
    let font = settings.fonts.selected.label();
    if settings.fonts.rotate {
        format!("{font} · rotates")
    } else {
        font.to_owned()
    }
}

/// What the activities' rows list for each page: each activity in the page's
/// group, in the order the Clock lists them, saying what its choice would do
/// now or why it can't happen. Play as starts with the seat it is for, and
/// lists Stop playing only while that seat plays.
fn choice_rows(page: Page, shown: &Choices) -> Vec<SettingsListRow> {
    let mut rows = Rows::default();
    let group = match page {
        Page::Play => {
            rows.push(
                "seat",
                "Seat",
                seat_label(shown.seat),
                "Whose controls play: Player 1's or Player 2's.",
                SettingsRowKind::Choice,
                false,
            );
            ActivityGroup::Play
        }
        Page::Invite => ActivityGroup::Invite,
        Page::Start => ActivityGroup::Events,
        _ => return Vec::new(),
    };
    for choice in &shown.activities {
        let activity = choice.activity;
        if activity.group() != group || activity.seat().is_some_and(|seat| seat != shown.seat) {
            continue;
        }
        if let (
            ClockActivity::StopPlaying(_),
            ActivityOutlook::Refused(ActivityRefusal::NotPlaying(_)),
        ) = (activity, choice.outlook)
        {
            continue;
        }
        let id = match activity {
            ClockActivity::PlayDuck(_) => "duck",
            ClockActivity::StopPlaying(_) => "stop",
            ClockActivity::Event(kind) => kind.as_str(),
            ClockActivity::PreviewSpaceling => continue,
        };
        let (value, help) = outlook_text(*choice, group);
        rows.push(
            id,
            activity.label(),
            &value,
            &help,
            SettingsRowKind::Action,
            false,
        );
    }
    rows.rows
}

/// What an activity's row says of its choice: a word or two on the row, and a
/// sentence under the page while the row is focused. A refused choice says
/// whether something in the scene is in the way, and then what.
fn outlook_text(choice: ActivityChoice, group: ActivityGroup) -> (String, String) {
    let outcome = match choice.outlook {
        ActivityOutlook::Ready(outcome) => outcome,
        ActivityOutlook::Refused(refusal) => {
            let value = if refusal.busy() {
                "Busy"
            } else {
                "Unavailable"
            };
            return (value.into(), format!("{}.", refusal.text()));
        }
    };
    let player = choice.activity.seat().map_or("", seat_label);
    let (value, help) = match (choice.activity, outcome) {
        (ClockActivity::StopPlaying(_), _) => ("Duck".into(), format!("{player}'s duck leaves.")),
        (ClockActivity::PlayDuck(_), ActivityOutcome::TakeControl) => (
            "Take control".into(),
            format!("{player} takes over the visiting duck."),
        ),
        (ClockActivity::PlayDuck(_), ActivityOutcome::Current) => {
            ("Playing".into(), format!("{player} is playing the duck."))
        }
        (ClockActivity::PlayDuck(_), ActivityOutcome::Join(kind)) => (
            "Join".into(),
            format!("{player}'s duck comes in, and {} goes on.", kind.label()),
        ),
        (ClockActivity::PlayDuck(_), ActivityOutcome::Replace(kind)) => (
            format!("Replaces {}", kind.label()),
            format!("{} ends, and {player}'s duck comes in.", kind.label()),
        ),
        (ClockActivity::PlayDuck(_), _) => ("Join".into(), format!("{player}'s duck comes in.")),
        (ClockActivity::Event(kind), ActivityOutcome::Replace(current)) if kind == current => (
            "Starts over".into(),
            format!("{} starts over.", kind.label()),
        ),
        (ClockActivity::Event(_), ActivityOutcome::Replace(kind)) => (
            format!("Replaces {}", kind.label()),
            format!("{} ends, and this starts in its place.", kind.label()),
        ),
        (ClockActivity::Event(_), _) if group == ActivityGroup::Invite => {
            ("Invite".into(), "Comes in now.".into())
        }
        (ClockActivity::Event(_), _) => ("Start".into(), "Starts now.".into()),
        (ClockActivity::PreviewSpaceling, _) => unreachable!("only shown in Art Studio"),
    };
    (value, help)
}

/// What an activity page lists, as its row on the first page shows it: the
/// characters and the visitors by name, and how many events there are.
fn group_summary(group: ActivityGroup) -> String {
    let mut labels = Vec::new();
    for activity in ClockActivity::all() {
        if activity.group() == group
            && !matches!(activity, ClockActivity::StopPlaying(_))
            && !labels.contains(&activity.label())
        {
            labels.push(activity.label());
        }
    }
    match group {
        ActivityGroup::Events => format!("{} events", labels.len()),
        ActivityGroup::Play | ActivityGroup::Invite | ActivityGroup::Studio => labels.join(" · "),
    }
}

const fn seat_label(seat: u8) -> &'static str {
    if seat == 2 { "Player 2" } else { "Player 1" }
}

/// What the activity pages show: what each activity would do now, as the
/// paused Clock last said, and the seat Play as is for.
#[derive(Clone)]
struct Choices {
    activities: Vec<ActivityChoice>,
    seat: u8,
}

/// A page's rows, with the settings or the activities they show. The window
/// holds both, so a press steps the setting itself rather than reading it back
/// from its label, and a new seat lists its own choices without asking the
/// Clock again.
struct PageRows<T> {
    shown: T,
    rows: VecModel<SettingsListRow>,
}

impl<T: 'static> Model for PageRows<T> {
    type Data = SettingsListRow;

    fn row_count(&self) -> usize {
        self.rows.row_count()
    }

    fn row_data(&self, row: usize) -> Option<SettingsListRow> {
        self.rows.row_data(row)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        self.rows.model_tracker()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A page's rows as they are added, counting the headings so far.
#[derive(Default)]
struct Rows {
    rows: Vec<SettingsListRow>,
    headings: i32,
    /// Whether an event's row has a Play button.
    playable: bool,
}

impl Rows {
    /// A setting's row: a switch or a choice, playable where it is an event.
    fn setting(&mut self, setting: &dyn ClockSetting, settings: &ClockSettings) {
        let about = setting.about();
        let kind = if setting.is_switch() {
            SettingsRowKind::Switch
        } else {
            SettingsRowKind::Choice
        };
        let label = setting.value_label(settings);
        self.push(
            about.id,
            about.label,
            &label,
            about.help,
            kind,
            self.playable && event(about.id).is_some(),
        );
    }

    fn page(&mut self, id: &str, label: &str, summary: &str, help: &str) {
        self.push(id, label, summary, help, SettingsRowKind::Page, false);
    }

    fn action(&mut self, id: &str, label: &str, help: &str) {
        self.push(id, label, "", help, SettingsRowKind::Action, false);
    }

    fn heading(&mut self, label: &str) {
        self.push("", label, "", "", SettingsRowKind::Heading, false);
        self.headings += 1;
    }

    fn push(
        &mut self,
        id: &str,
        label: &str,
        value: &str,
        help: &str,
        kind: SettingsRowKind,
        playable: bool,
    ) {
        self.rows.push(SettingsListRow {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            help: help.into(),
            kind,
            playable,
            enabled: kind != SettingsRowKind::Heading,
            headings_before: self.headings,
        });
    }
}
