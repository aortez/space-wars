//! Deterministic low-resolution clock scenario.

mod activity;
#[cfg(test)]
mod activity_tests;
mod arena;
#[cfg(test)]
mod arena_contract;
pub mod arena_fixture;
#[cfg(test)]
mod autonomous_tests;
#[cfg(test)]
mod bedtime_tests;
mod calendar;
#[cfg(test)]
mod calendar_tests;
pub mod ceiling;
#[cfg(test)]
mod cell_swap_tests;
pub mod chess;
#[cfg(test)]
mod coins_tests;
mod crow;
#[cfg(test)]
mod crow_flock_events_tests;
#[cfg(test)]
mod crow_flock_tests;
#[cfg(test)]
mod crow_group_tests;
#[cfg(test)]
mod crow_tests;
pub mod evergreen;
pub use calendar::ClockDate;
pub use crow::DirectedCrowEmote as ClockCrowEmote;
pub use events::duck::{DuckDeparture, DuckTraveler, DuckVisitor};
pub use spider::visit::DirectedSpiderGoal as ClockSpiderGoal;
#[cfg(test)]
mod digit_slide_tests;
#[cfg(test)]
mod digit_surface_tests;
pub mod digit_surfaces;
mod digits;
#[cfg(test)]
mod event_tests;
mod events;
#[cfg(test)]
mod explosion_tests;
mod floor;
#[cfg(test)]
mod floor_tests;
#[cfg(test)]
mod font_tests;
mod fonts;
pub mod grass;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod lamp_light_tests;
mod lamps;
#[cfg(test)]
mod lamps_tests;
mod layout;
pub mod lighting_fixture;
#[cfg(test)]
mod live_tests;
mod meridiem;
mod physics;
mod player;
#[cfg(test)]
mod player_tests;
mod presentation;
mod presents;
mod rain;
mod render;
pub use render::creature_art;
pub mod spider;
mod stranded;
mod theme;
#[cfg(test)]
mod unknown_time_tests;
pub mod water_fixture;

use rand::{Rng, SeedableRng, rngs::StdRng};
use std::time::Duration;

pub use activity::{
    ActivityAnswer, ActivityChoice, ActivityGroup, ActivityRequest, ActivityResult, ClockActivity,
    Outcome as ActivityOutcome, Outlook as ActivityOutlook, Refusal as ActivityRefusal,
};
pub use arena::{
    ARENA_CAPACITY, ArenaAccounting, MAX_ARENA_CLAIMS, MAX_RESIDENT_CLAIMS, Population, Remap,
    Unavailable,
};
/// Each event's switch travels as one bit of the Configure action's 32-bit
/// field, at the bit its kind's number names, and decoding refuses a bit
/// that names no kind. Both follow the catalog, so a new event kind needs
/// only a bit to spare.
const _: () = assert!(ClockEventKind::ALL.len() <= u32::BITS as usize);

pub use digit_surfaces::{
    DigitSurface, Footprint, Retirement, SurfaceAccounting, SurfaceChange, SurfaceChangeKind,
    SurfaceId, SurfaceSource,
};
pub use digits::{
    DASH, DIGIT_SLOT_COUNT, DisplaySnapshot, GridCell, Reformation, SegmentId, SegmentKind,
    SegmentRepresentation, SegmentState,
};

pub use chess::RemoteRole as ClockChessRemoteRole;
pub use crow::episode as crow_training;
use engine_common::{
    Action, ClockAfterglow, ClockBedtimeMode, ClockBedtimeSettings, ClockCalendarBlock,
    ClockCrowBrainMode, ClockCrowWaterTolerance, ClockDuckBrainMode, ClockEventKind,
    ClockEventProfile, ClockEvents, ClockFont, ClockFontPool, ClockFontSettings, ClockLampMode,
    ClockLifePreset, ClockMarqueeMessage, ClockMarqueePreset, ClockRainAmount, ClockSettings,
    ClockSnowAmount, ClockTankBrainMode, ClockTheme, ClockThemeChoice, ClockTimeFormat,
    ClockWeekStart, Observation, RenderFrame, Scenario, StepResult, TickModel,
};
pub use events::cell_swap::{CELL_SWAP_FADE_TICKS, CELL_SWAP_MAX_TICKS, CELL_SWAP_TICKS};
pub use events::digit_slide::DIGIT_SLIDE_TICKS;
pub use events::duck::{DUCK_TICKS, episode as duck_training};
pub use events::tanks::episode as tank_training;

/// Parameters to admit a two-Clock birds' chess visit (one Clock's duck vs
/// the other Clock's crow).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteChessVisit {
    pub match_id: u64,
    pub duck_white: bool,
    pub expected_actions: u32,
    pub local_bird: chess::Bird,
    pub peer: String,
    pub peer_scarf: u8,
    /// When `true` (unsolicited peer invite), refuses admission if Chess is
    /// disabled in this Clock's event settings.
    pub require_enabled: bool,
}

/// Outbound networking events emitted by `ClockState` for two-Clock birds'
/// chess.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClockChessNetEvent {
    /// This Clock wants to start a birds' chess visit while Clock peers are
    /// online. The station bridge should try inviting a peer, or fall back to
    /// local `admit_chess_visit` if no peer accepts.
    InviteRequested,
    /// This Clock's local bird chose and started reaching for `action` at
    /// `actions`.
    LocalMove {
        peer: String,
        match_id: u64,
        actions: u16,
        action: String,
    },
    /// A two-Clock chess visit packed up early or ended unexpectedly on this
    /// Clock, so the peer should pack up too.
    Pack { peer: String, match_id: u64 },
}
pub use events::marquee::MARQUEE_TICKS;
pub use events::meltdown::{
    DRAINING_TICKS, MAX_MELTDOWN_CELLS, MAX_SPILL_PARCELS, MELTING_TICKS, REFILLING_TICKS,
    WATER_COLUMNS,
};
use events::{ActiveEvent, EventContext, EventSchedule};
pub use events::{
    COLOR_CYCLE_TICKS, COOLDOWN_TICKS, DigitPalette, EVENT_CATALOG, EventDefinition, EventEffect,
    EventLifecycle, EventPhase, FALLING_TICKS, FIXED_HZ, REFORMING_TICKS,
};
use layout::Layout;
/// How long a spider's visit may go on past its budget on its way out.
pub use spider::visit::EXIT_GRACE_TICKS as SPIDER_EXIT_GRACE_TICKS;
/// How long a change of theme takes to fade in (#457).
pub use theme::FADE_TICKS as THEME_FADE_TICKS;

/// How long `kind` lasts on a display of `aspect_ratio`: its catalog length
/// on the cabinet, and with what was made for the room's old pull at the
/// room's pace on another.
pub fn event_duration_ticks(kind: ClockEventKind, aspect_ratio: f32) -> u64 {
    events::duration_ticks(kind, Layout::new(aspect_ratio))
}

/// The ticks on a display of `aspect_ratio` of what takes `ticks` on the
/// cabinet at the room's pace, `Layout::room_ticks`.
pub fn room_ticks(aspect_ratio: f32, ticks: u64) -> u64 {
    Layout::new(aspect_ratio).room_ticks(ticks)
}

/// How tall the room is on a display of `aspect_ratio`: the height of the
/// view, which the display's height shows.
pub fn room_height(aspect_ratio: f32) -> f32 {
    Layout::new(aspect_ratio).room_height()
}

/// Whether a chess visit on a display of `aspect_ratio` lifts and compacts the
/// clock digits into a top header band to make room for a larger board.
pub fn chess_uses_compact_face(aspect_ratio: f32) -> bool {
    Layout::new(aspect_ratio).compact_chess_face().is_some()
}

pub const CLOCK_ACTION_VERSION: u16 = 26;
pub const CLOCK_ACTION_SET_READING: u32 = 1;
pub const CLOCK_ACTION_TRIGGER_EVENT: u32 = 3;
pub const CLOCK_ACTION_CONFIGURE: u32 = 4;
pub const CLOCK_ACTION_PREVIEW_EVENT: u32 = 5;
pub const CLOCK_ACTION_NEXT_EVENT: u32 = 6;
pub const CLOCK_ACTION_TOGGLE_PLAYER_DUCK: u32 = 7;
pub const CLOCK_ACTION_PLAYER_DUCK_INPUT: u32 = 8;
pub const CLOCK_ACTION_SET_TIME_UNKNOWN: u32 = 9;
// Kind 10 carried a theme on its own (#457) until the theme became a setting
// (#458). It is not reused.
pub const CLOCK_ACTION_ACTIVITY: u32 = 11;
pub const CLOCK_ACTION_PRESENTS: u32 = 12;
pub const CLOCK_ACTION_TOGGLE_PLAYER_CROW: u32 = 13;
pub const CLOCK_ACTION_PLAYER_CROW_INPUT: u32 = 14;
pub const CLOCK_ACTION_SET_OFFLINE_NETWORK: u32 = 15;
pub use player::{ClockCrowInput, ClockDuckInput};
pub const CLOCK_OBSERVATION_VERSION: u16 = 2;

/// Wait before scrolling the first offline setup marquee after time becomes
/// unknown, so `--:--` reads cleanly first and fast boot NTP syncs stay quiet.
pub const OFFLINE_MARQUEE_INITIAL_DELAY_TICKS: u64 = 8 * FIXED_HZ as u64;
/// Calm `--:--` pause between offline setup marquee messages.
pub const OFFLINE_MARQUEE_GAP_TICKS: u64 = 12 * FIXED_HZ as u64;
/// Short prompt delay after offline connectivity changes (for example, once
/// Wi-Fi connects and time sync is pending).
pub const OFFLINE_MARQUEE_CHANGE_DELAY_TICKS: u64 = 2 * FIXED_HZ as u64;

/// Read-only connectivity state used while time is unknown (`--:--`) to pick
/// actionable setup marquee instructions (#1284).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockOfflineNetwork {
    /// Connectivity is unknown (desktop preview, missing service, or early boot).
    #[default]
    Unknown = 0,
    /// Neither Wi-Fi nor Ethernet is connected.
    NoNetwork = 1,
    /// Wi-Fi is connected and waiting for NTP / internet time sync.
    WifiConnected = 2,
    /// Ethernet is connected (without Wi-Fi) and waiting for time sync.
    EthernetConnected = 3,
}

impl ClockOfflineNetwork {
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Unknown),
            1 => Some(Self::NoNetwork),
            2 => Some(Self::WifiConnected),
            3 => Some(Self::EthernetConnected),
            _ => None,
        }
    }

    /// Validated ASCII setup messages scrolled periodically while time is unknown.
    pub const fn setup_messages(self) -> &'static [&'static str] {
        match self {
            Self::NoNetwork => &[
                "NO WI-FI - WAITING FOR TIME",
                "TAP: MORE - SYSTEM - NETWORK",
            ],
            Self::Unknown => &[
                "WAITING FOR TIME - TAP FOR MENU",
                "MORE - SYSTEM - NETWORK: WI-FI",
            ],
            Self::WifiConnected => &["WI-FI ON - WAITING FOR TIME", "WAITING FOR INTERNET TIME"],
            Self::EthernetConnected => &[
                "ETHERNET ON - WAITING FOR TIME",
                "WAITING FOR INTERNET TIME",
            ],
        }
    }
}

const DEFAULT_ASPECT_RATIO: f32 = 800.0 / 480.0;
const MIN_ASPECT_RATIO: f32 = 0.25;
const MAX_ASPECT_RATIO: f32 = 4.0;
const CONFIGURE_HEADER: usize = 30;
const MIN_CONFIGURE_BYTES: usize = CONFIGURE_HEADER + 1;
const MAX_CONFIGURE_BYTES: usize = CONFIGURE_HEADER + engine_common::MAX_CLOCK_MESSAGE_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    hour: u8,
    minute: u8,
    second: u8,
    date: Option<ClockDate>,
}

impl ClockReading {
    pub const fn new(hour: u8, minute: u8, second: u8) -> Option<Self> {
        if hour < 24 && minute < 60 && second < 60 {
            Some(Self {
                hour,
                minute,
                second,
                date: None,
            })
        } else {
            None
        }
    }

    pub const fn hour(self) -> u8 {
        self.hour
    }

    pub const fn minute(self) -> u8 {
        self.minute
    }

    pub const fn second(self) -> u8 {
        self.second
    }

    pub const fn with_date(mut self, date: ClockDate) -> Self {
        self.date = Some(date);
        self
    }

    /// The time `reading` tells, as the face shows it in `format`: 14:05, or
    /// 2:05 PM.
    pub fn time_label(self, format: ClockTimeFormat) -> String {
        match format {
            ClockTimeFormat::TwentyFourHour => {
                format!("{:02}:{:02}", self.hour(), self.minute())
            }
            ClockTimeFormat::TwelveHour => {
                let hour = match self.hour() % 12 {
                    0 => 12,
                    hour => hour,
                };
                let meridiem = if self.hour() < 12 { "AM" } else { "PM" };
                format!("{hour}:{:02} {meridiem}", self.minute())
            }
        }
    }

    pub const fn date(self) -> Option<ClockDate> {
        self.date
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockAction {
    SetReading(ClockReading),
    /// The time's source can't vouch for the host's time. The face shows
    /// `--:--` until the next reading.
    SetTimeUnknown,
    /// Read-only link state used to pick offline setup marquee text while time
    /// is unknown (#1284).
    SetOfflineNetwork(ClockOfflineNetwork),
    TriggerEvent(ClockEventKind),
    Configure(ClockSettings),
    PreviewEvent(ClockEventKind),
    NextEvent,
    TogglePlayerDuck(u8),
    PlayerDuckInput(ClockDuckInput),
    TogglePlayerCrow(u8),
    PlayerCrowInput(ClockCrowInput),
    /// A numbered choice from a menu of activities (#409).
    Activity(ActivityRequest),
    /// On-demand preview/operator lifecycle controls for Christmas presents.
    Presents(engine_common::ClockPresentsAction),
}

impl ClockAction {
    pub fn next_event() -> Action {
        Action::scenario(
            CLOCK_ACTION_NEXT_EVENT,
            CLOCK_ACTION_VERSION.to_le_bytes().to_vec(),
        )
    }

    pub fn configure(settings: ClockSettings) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(match settings.time_format {
            ClockTimeFormat::TwelveHour => 12,
            ClockTimeFormat::TwentyFourHour => 24,
        });
        payload.push(match settings.event_profile {
            ClockEventProfile::Off => 0,
            ClockEventProfile::Calm => 1,
            ClockEventProfile::Demo => 2,
        });
        let flags = ClockEventKind::ALL.into_iter().fold(0u32, |flags, kind| {
            flags | (u32::from(settings.events.enabled(kind)) << kind as u8)
        });
        payload.extend_from_slice(&flags.to_le_bytes());
        payload.push(settings.marquee_preset as u8);
        payload.push(settings.rain_amount as u8);
        payload.push(u8::from(settings.show_date));
        payload.extend_from_slice(&[
            settings.fonts.selected as u8,
            u8::from(settings.fonts.rotate),
            settings.fonts.pool.bits(),
        ]);
        payload.push(settings.crow_water_tolerance as u8);
        payload.push(settings.lamps as u8);
        payload.push(settings.theme as u8);
        payload.push(settings.duck_brains as u8);
        payload.push(settings.snow_amount as u8);
        payload.push(settings.afterglow as u8);
        payload.push(settings.life_preset as u8);
        payload.push(settings.week_start as u8);
        payload.push(settings.crow_brains as u8);
        payload.push(settings.tank_brains as u8);
        let bedtime = settings.bedtime.normalized();
        payload.push(bedtime.mode as u8);
        payload.push(u8::from(bedtime.quiet_nights));
        payload.extend_from_slice(&bedtime.start_minute.to_le_bytes());
        payload.extend_from_slice(&bedtime.end_minute.to_le_bytes());
        debug_assert_eq!(payload.len(), CONFIGURE_HEADER);
        payload.extend_from_slice(settings.marquee_message.as_str().as_bytes());
        Action::scenario(CLOCK_ACTION_CONFIGURE, payload)
    }

    pub fn preview_event(kind: ClockEventKind) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(kind as u8);
        Action::scenario(CLOCK_ACTION_PREVIEW_EVENT, payload)
    }

    pub fn trigger_event(kind: ClockEventKind) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(kind as u8);
        Action::scenario(CLOCK_ACTION_TRIGGER_EVENT, payload)
    }

    pub fn set_reading(reading: ClockReading) -> Action {
        let mut payload = Vec::with_capacity(9);
        payload.extend_from_slice(&CLOCK_ACTION_VERSION.to_le_bytes());
        payload.extend_from_slice(&[reading.hour, reading.minute, reading.second]);
        if let Some(date) = reading.date {
            let [year, month, day] = date.parts();
            payload.extend_from_slice(&year.to_le_bytes());
            payload.extend_from_slice(&[month as u8, day as u8]);
        }
        Action::scenario(CLOCK_ACTION_SET_READING, payload)
    }

    pub fn set_time_unknown() -> Action {
        Action::scenario(
            CLOCK_ACTION_SET_TIME_UNKNOWN,
            CLOCK_ACTION_VERSION.to_le_bytes().to_vec(),
        )
    }

    pub fn set_offline_network(network: ClockOfflineNetwork) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(network as u8);
        Action::scenario(CLOCK_ACTION_SET_OFFLINE_NETWORK, payload)
    }

    pub fn presents(action: engine_common::ClockPresentsAction) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(action.code());
        Action::scenario(CLOCK_ACTION_PRESENTS, payload)
    }

    pub fn decode(action: &Action) -> Option<Self> {
        let Action::Scenario { kind, payload } = action else {
            return None;
        };
        let version = u16::from_le_bytes(payload.get(0..2)?.try_into().ok()?);
        if version != CLOCK_ACTION_VERSION {
            return None;
        }
        match (*kind, payload.len()) {
            (CLOCK_ACTION_TOGGLE_PLAYER_DUCK, 3) if (1..=2).contains(&payload[2]) => {
                Some(Self::TogglePlayerDuck(payload[2]))
            }
            (CLOCK_ACTION_PLAYER_DUCK_INPUT, 16) => {
                ClockDuckInput::decode(&payload[2..]).map(Self::PlayerDuckInput)
            }
            (CLOCK_ACTION_TOGGLE_PLAYER_CROW, 3) if (1..=2).contains(&payload[2]) => {
                Some(Self::TogglePlayerCrow(payload[2]))
            }
            (CLOCK_ACTION_PLAYER_CROW_INPUT, 17) => {
                ClockCrowInput::decode(&payload[2..]).map(Self::PlayerCrowInput)
            }
            (CLOCK_ACTION_ACTIVITY, 14) => Self::decode_activity(&payload[2..]),
            (CLOCK_ACTION_PRESENTS, 3) => {
                engine_common::ClockPresentsAction::from_code(payload[2]).map(Self::Presents)
            }
            (CLOCK_ACTION_NEXT_EVENT, 2) => Some(Self::NextEvent),
            (CLOCK_ACTION_SET_TIME_UNKNOWN, 2) => Some(Self::SetTimeUnknown),
            (CLOCK_ACTION_SET_OFFLINE_NETWORK, 3) => {
                ClockOfflineNetwork::from_code(payload[2]).map(Self::SetOfflineNetwork)
            }
            (CLOCK_ACTION_SET_READING, 5) => {
                ClockReading::new(payload[2], payload[3], payload[4]).map(Self::SetReading)
            }
            (CLOCK_ACTION_SET_READING, 9) => {
                let date = ClockDate::new(
                    u16::from_le_bytes([payload[5], payload[6]]),
                    payload[7],
                    payload[8],
                )?;
                Some(Self::SetReading(
                    ClockReading::new(payload[2], payload[3], payload[4])?.with_date(date),
                ))
            }
            (CLOCK_ACTION_TRIGGER_EVENT, 3) => ClockEventKind::ALL
                .into_iter()
                .find(|kind| *kind as u8 == payload[2])
                .map(Self::TriggerEvent),
            (CLOCK_ACTION_PREVIEW_EVENT, 3) => ClockEventKind::ALL
                .into_iter()
                .find(|kind| *kind as u8 == payload[2])
                .map(Self::PreviewEvent),
            (CLOCK_ACTION_CONFIGURE, MIN_CONFIGURE_BYTES..=MAX_CONFIGURE_BYTES)
                if payload[10] <= 1 && payload[12] <= 1 =>
            {
                let flags = u32::from_le_bytes(payload[4..8].try_into().ok()?);
                if flags >> ClockEventKind::ALL.len() != 0 {
                    return None;
                }
                let on = |kind: ClockEventKind| flags & (1 << kind as u8) != 0;
                Some(Self::Configure(ClockSettings {
                    fonts: ClockFontSettings {
                        selected: *ClockFont::ALL.get(usize::from(payload[11]))?,
                        rotate: payload[12] != 0,
                        pool: ClockFontPool::from_bits(payload[13])?,
                    },
                    time_format: match payload[2] {
                        12 => ClockTimeFormat::TwelveHour,
                        24 => ClockTimeFormat::TwentyFourHour,
                        _ => return None,
                    },
                    event_profile: match payload[3] {
                        0 => ClockEventProfile::Off,
                        1 => ClockEventProfile::Calm,
                        2 => ClockEventProfile::Demo,
                        _ => return None,
                    },
                    events: ClockEvents {
                        falling: on(ClockEventKind::Falling),
                        color_cycle: on(ClockEventKind::ColorCycle),
                        meltdown: on(ClockEventKind::Meltdown),
                        duck: on(ClockEventKind::Duck),
                        marquee: on(ClockEventKind::Marquee),
                        digit_slide: on(ClockEventKind::DigitSlide),
                        rain: on(ClockEventKind::Rain),
                        crow: on(ClockEventKind::Crow),
                        explosion: on(ClockEventKind::Explosion),
                        aquarium: on(ClockEventKind::Aquarium),
                        cell_swap: on(ClockEventKind::CellSwap),
                        grass: on(ClockEventKind::Grass),
                        slot_machine: on(ClockEventKind::SlotMachine),
                        spider: on(ClockEventKind::Spider),
                        coins: on(ClockEventKind::Coins),
                        tanks: on(ClockEventKind::Tanks),
                        chess: on(ClockEventKind::Chess),
                        snow: on(ClockEventKind::Snow),
                        evergreen: on(ClockEventKind::Evergreen),
                        cocoa: on(ClockEventKind::Cocoa),
                        life: on(ClockEventKind::Life),
                        santa: on(ClockEventKind::Santa),
                        new_year: on(ClockEventKind::NewYear),
                        counting_sheep: on(ClockEventKind::CountingSheep),
                        calendar: on(ClockEventKind::Calendar),
                        night_sky: on(ClockEventKind::NightSky),
                    },
                    marquee_preset: *ClockMarqueePreset::ALL.get(usize::from(payload[8]))?,
                    rain_amount: *ClockRainAmount::ALL.get(usize::from(payload[9]))?,
                    snow_amount: *ClockSnowAmount::ALL.get(usize::from(payload[18]))?,
                    crow_water_tolerance: *ClockCrowWaterTolerance::ALL
                        .get(usize::from(payload[14]))?,
                    crow_brains: *ClockCrowBrainMode::ALL.get(usize::from(payload[22]))?,
                    tank_brains: *ClockTankBrainMode::ALL.get(usize::from(payload[23]))?,
                    duck_brains: *ClockDuckBrainMode::ALL.get(usize::from(payload[17]))?,
                    lamps: *ClockLampMode::ALL.get(usize::from(payload[15]))?,
                    afterglow: *ClockAfterglow::ALL.get(usize::from(payload[19]))?,
                    life_preset: *ClockLifePreset::ALL.get(usize::from(payload[20]))?,
                    theme: *ClockThemeChoice::ALL.get(usize::from(payload[16]))?,
                    bedtime: {
                        let mode = *ClockBedtimeMode::ALL.get(usize::from(payload[24]))?;
                        if payload[25] > 1 {
                            return None;
                        }
                        let start_minute = u16::from_le_bytes([payload[26], payload[27]]);
                        let end_minute = u16::from_le_bytes([payload[28], payload[29]]);
                        if start_minute >= 24 * 60 || end_minute >= 24 * 60 {
                            return None;
                        }
                        ClockBedtimeSettings {
                            mode,
                            start_minute,
                            end_minute,
                            quiet_nights: payload[25] != 0,
                        }
                    },
                    show_date: payload[10] != 0,
                    week_start: *ClockWeekStart::ALL.get(usize::from(payload[21]))?,
                    marquee_message: std::str::from_utf8(&payload[CONFIGURE_HEADER..])
                        .ok()?
                        .parse()
                        .ok()?,
                }))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ClockWaterLab {
    #[default]
    Off,
    Cascade,
    Displacement,
    DisplacementControl,
    Floating,
    FloatingControl,
    Sinking,
    Rotating,
    RotatingControl,
    Multiple,
    MultipleControl,
    Spilling,
    SpillingControl,
}

impl ClockWaterLab {
    pub fn from_override(value: Option<&str>) -> Self {
        match value {
            Some("1" | "cascade") => Self::Cascade,
            Some("displacement") => Self::Displacement,
            Some("displacement-control") => Self::DisplacementControl,
            Some("floating") => Self::Floating,
            Some("floating-control") => Self::FloatingControl,
            Some("sinking") => Self::Sinking,
            Some("rotating") => Self::Rotating,
            Some("rotating-control") => Self::RotatingControl,
            Some("multiple") => Self::Multiple,
            Some("multiple-control") => Self::MultipleControl,
            Some("spilling") => Self::Spilling,
            Some("spilling-control") => Self::SpillingControl,
            _ => Self::Off,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "normal",
            Self::Cascade => "collecting-pool",
            Self::Displacement => "displacement",
            Self::DisplacementControl => "displacement-control",
            Self::Floating => "floating",
            Self::FloatingControl => "floating-control",
            Self::Sinking => "sinking",
            Self::Rotating => "rotating",
            Self::RotatingControl => "rotating-control",
            Self::Multiple => "multiple",
            Self::MultipleControl => "multiple-control",
            Self::Spilling => "spilling",
            Self::SpillingControl => "spilling-control",
        }
    }
    pub const fn is_tank(self) -> bool {
        matches!(self, Self::Displacement | Self::DisplacementControl) || self.is_dynamic_tank()
    }
    pub const fn is_dynamic_tank(self) -> bool {
        matches!(self, Self::Floating | Self::FloatingControl | Self::Sinking)
            || self.is_rotating_tank()
            || self.is_multiple_tank()
    }
    pub const fn is_rotating_tank(self) -> bool {
        matches!(self, Self::Rotating | Self::RotatingControl)
    }
    pub const fn is_multiple_tank(self) -> bool {
        matches!(self, Self::Multiple | Self::MultipleControl) || self.is_spilling_tank()
    }
    pub const fn is_spilling_tank(self) -> bool {
        matches!(self, Self::Spilling | Self::SpillingControl)
    }
    pub const fn has_displacement(self) -> bool {
        matches!(
            self,
            Self::Displacement
                | Self::Floating
                | Self::Sinking
                | Self::Rotating
                | Self::Multiple
                | Self::Spilling
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockConfig {
    pub fonts: ClockFontSettings,
    pub aspect_ratio: f32,
    pub duck_debug_overlay: bool,
    /// Opt-in direct-landing experiment, independent of saved Clock settings.
    pub duck_direct_flap_landing: bool,
    /// Development-only water fixtures using the Meltdown lifecycle.
    pub water_lab: ClockWaterLab,
    /// Development-only arena fixtures, residents from the run's start.
    pub arena_fixture: arena_fixture::FixtureStart,
    /// A live Clock may recover Christmas morning gifts after a reboot.
    /// Caller-directed previews start on clear ground.
    pub restore_presents: bool,
    /// Development-only: where the run's first chess match starts.
    pub chess_fixture: chess::Fixture,
    /// Explicit reproducible full-sun fixture; ordinary Clock remains dim.
    pub favorable_grass_fixture: bool,
    /// Isolate the pre-existing zero-input physiology fixture from sunlight.
    /// Ordinary Clock always enables aperture illumination.
    pub ceiling_sunlight: bool,
    /// Isolate fixtures from the corner lamps' light on the plants, as
    /// `ceiling_sunlight` does from the sun's. Ordinary Clock always lets the
    /// lamps light the plants.
    pub lamp_plant_light: bool,
    /// Isolate fixtures that look at Rain's water from its lightning.
    /// Ordinary Clock always has lightning in heavier rain.
    pub lightning: bool,
    /// Publish fresh per-tick sunlight optics in the grass state. Diagnostic
    /// workflows only; ordinary Clock skips that per-frame geometry query.
    pub ceiling_optics: bool,
    /// Read-only material-coordinate cutaway below the Clock face.
    pub grass_inspection: bool,
    /// None chooses a seeded personality once per Duck event.
    pub duck_jump_profile: Option<engine_common::ClockDuckJumpProfile>,
    /// None selects a seeded course pattern, independently of personality.
    pub duck_course_pattern: Option<engine_common::ClockDuckCoursePattern>,
    pub time_format: ClockTimeFormat,
    pub show_date: bool,
    pub week_start: ClockWeekStart,
    pub event_profile: ClockEventProfile,
    pub events: ClockEvents,
    pub marquee_preset: ClockMarqueePreset,
    pub marquee_message: ClockMarqueeMessage,
    pub rain_amount: ClockRainAmount,
    pub snow_amount: ClockSnowAmount,
    pub crow_water_tolerance: ClockCrowWaterTolerance,
    pub crow_brains: ClockCrowBrainMode,
    pub tank_brains: ClockTankBrainMode,
    pub duck_brains: ClockDuckBrainMode,
    pub lamps: ClockLampMode,
    pub afterglow: ClockAfterglow,
    pub life_preset: ClockLifePreset,
    /// The look the Clock wears (#455). The client passes the saved choice
    /// (#458); fixtures keep Normal unless they choose another.
    pub theme: ClockThemeChoice,
    /// Nighttime bedroom screen comfort schedule and mode (#1283).
    pub bedtime: ClockBedtimeSettings,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            fonts: ClockFontSettings::default(),
            aspect_ratio: DEFAULT_ASPECT_RATIO,
            duck_debug_overlay: false,
            duck_direct_flap_landing: false,
            water_lab: ClockWaterLab::Off,
            arena_fixture: arena_fixture::FixtureStart::None,
            restore_presents: true,
            chess_fixture: chess::Fixture::None,
            favorable_grass_fixture: false,
            ceiling_sunlight: true,
            lamp_plant_light: true,
            lightning: true,
            ceiling_optics: false,
            grass_inspection: false,
            duck_jump_profile: None,
            duck_course_pattern: None,
            time_format: ClockTimeFormat::TwentyFourHour,
            show_date: false,
            week_start: ClockWeekStart::default(),
            event_profile: ClockEventProfile::default(),
            events: ClockEvents::default(),
            marquee_preset: ClockMarqueePreset::default(),
            marquee_message: ClockMarqueeMessage::default(),
            rain_amount: ClockRainAmount::default(),
            snow_amount: ClockSnowAmount::default(),
            crow_water_tolerance: ClockCrowWaterTolerance::default(),
            crow_brains: ClockCrowBrainMode::default(),
            tank_brains: ClockTankBrainMode::default(),
            duck_brains: ClockDuckBrainMode::default(),
            lamps: ClockLampMode::default(),
            afterglow: ClockAfterglow::default(),
            life_preset: ClockLifePreset::default(),
            theme: ClockThemeChoice::Normal,
            bedtime: ClockBedtimeSettings::default(),
        }
    }
}

impl ClockConfig {
    fn normalized(self) -> Self {
        Self {
            fonts: self.fonts,
            aspect_ratio: normalize_aspect_ratio(self.aspect_ratio),
            duck_debug_overlay: self.duck_debug_overlay,
            duck_direct_flap_landing: self.duck_direct_flap_landing,
            water_lab: self.water_lab,
            arena_fixture: self.arena_fixture,
            restore_presents: self.restore_presents,
            chess_fixture: self.chess_fixture,
            favorable_grass_fixture: self.favorable_grass_fixture,
            ceiling_sunlight: self.ceiling_sunlight,
            lamp_plant_light: self.lamp_plant_light,
            lightning: self.lightning,
            ceiling_optics: self.ceiling_optics,
            grass_inspection: self.grass_inspection,
            duck_jump_profile: self.duck_jump_profile,
            duck_course_pattern: self.duck_course_pattern,
            time_format: self.time_format,
            show_date: self.show_date,
            week_start: self.week_start,
            event_profile: self.event_profile,
            events: self.events,
            marquee_preset: self.marquee_preset,
            marquee_message: self.marquee_message,
            rain_amount: self.rain_amount,
            snow_amount: self.snow_amount,
            crow_water_tolerance: self.crow_water_tolerance,
            crow_brains: self.crow_brains,
            tank_brains: self.tank_brains,
            duck_brains: self.duck_brains,
            lamps: self.lamps,
            afterglow: self.afterglow,
            life_preset: self.life_preset,
            theme: self.theme,
            bedtime: self.bedtime.normalized(),
        }
    }
}

pub struct ClockState {
    config: ClockConfig,
    reading: Option<ClockReading>,
    /// The time's source said it can't be trusted, and no reading has come
    /// since. The face shows `--:--`, no reading or date is kept, and events
    /// on the digits wait until a reading arrives.
    time_unknown: bool,
    /// Read-only connectivity state for helpful offline setup marquee text (#1284).
    offline_network: ClockOfflineNetwork,
    /// Periodic setup guidance marquee while `time_unknown` is true, kept
    /// separate from `EventSchedule` so digit-event scheduling and cooldowns
    /// remain untouched.
    offline_marquee: Option<Box<events::marquee::MarqueeEvent>>,
    offline_marquee_ready_at: u64,
    offline_marquee_index: usize,
    offline_marquee_shown: bool,
    /// The latest reading, kept while the time is unknown, so the lamps hold
    /// their light instead of jumping to the day.
    lamp_reading: Option<ClockReading>,
    /// The look on the face, fading toward the theme the Clock wears (#457).
    look: theme::Look,
    date_label: Option<String>,
    viewport: events::month::Viewport,
    display: DisplaySnapshot,
    segments: Vec<SegmentState>,
    // Who the lit digit cells are and what has happened to them. The face
    // and the active event say where they are.
    surfaces: digit_surfaces::SurfaceLedger,
    // Where they stood at the end of the last step, as the ledger observed
    // them there.
    published: Vec<DigitSurface>,
    // Cache key `(sequence, aspect_bits, held_mask)` for the last settled
    // anchored face so idle steps skip rebuilding unchanged `DigitSurface`s.
    published_anchored: Option<(u64, u32, u8, u32)>,
    schedule: EventSchedule,
    active_event: Option<ActiveEvent>,
    /// The current event's draw, kept even while a fixed style overrides it.
    random_afterglow: ClockAfterglow,
    floor: floor::FloorManager,
    ceiling: ceiling::Ceiling,
    soil: Option<grass::SoilHabitat>,
    plants: grass::ClockPlants,
    grass_refusal: Option<&'static str>,
    grass_seeded: usize,
    last_started_event: Option<ClockEventKind>,
    event_notice: Option<(&'static str, u64)>,
    visitor_notice: Option<(String, u64)>,
    pending_duck_departures: Vec<DuckDeparture>,
    has_clock_peers: bool,
    chess_invite_pending_until: Option<u64>,
    chess_pack_notified: bool,
    pending_chess_net_events: Vec<ClockChessNetEvent>,
    // One physical visit, independent of the event scheduler and command source.
    // Automatic ducks keep their own bounded lifetime; players may stay longer.
    duck_visit: Option<Box<events::duck::DuckEvent>>,
    // The shared rigid world and who holds it. A visit builds it on its first
    // step or when an event claims it, and it stays while that visit or an
    // event leasing it needs it. Standalone events keep their own worlds.
    arena: arena::ClockArena,
    // Residents of the arena for checking its standard, admitted only on
    // request.
    arena_fixtures: Vec<arena_fixture::ArenaFixture>,
    grove: Vec<evergreen::Evergreen>,
    presents: presents::Presents,
    presents_action_sequence: u64,
    santa_visited_year: Option<u16>,
    presents_decayed_year: Option<u16>,
    new_year_celebrated_year: Option<u16>,
    // The spider in the arena, admitted only on request, and what became of
    // the spiders the run has had.
    spider: Option<spider::SpiderFixture>,
    // The brain of a spider admitted as a visit, which decides the spider's
    // intent each tick. A spider admitted for a test has none.
    spider_visit: Option<spider::visit::SpiderVisit>,
    /// Physical departure flag `(visit_id, departed_cleanly)` recorded when the
    /// most recent spider visit finishes, so directors distinguish physical exit
    /// from timeout/cancellation.
    last_spider_departure: Option<(u64, bool)>,
    spider_accounting: spider::SpiderAccounting,
    crow_visit: Option<crow::CrowVisit>,
    /// Physical departure flags `(visit_id, departed_per_member)` recorded when
    /// the most recent crow visit ends, so directors distinguish physical exit
    /// from timeout.
    last_crow_departures: Option<(u64, [bool; crow::MAX_CROWS])>,
    player_crow: Option<crow::PlayerCrow>,
    // How many crows the next crow visit brings, when `preview_crows` or a
    // staged trigger asks for a number. Otherwise the admission draws it from
    // the visit's seed.
    crow_visit_size: Option<usize>,
    /// One-shot staging overrides consumed when a staged Duck visit starts.
    duck_flat_stage_next: bool,
    duck_entry_right_next: Option<bool>,
    /// While true, automatic background Clock events pause so a directed
    /// performance isn't interrupted mid-scene. Explicit triggers still run.
    director_auto_events_held: bool,
    // The match the crow and the duck play over their visits, kept for the
    // run.
    last_snow: Option<engine_common::ClockSnowState>,
    last_sheep: Option<engine_common::ClockSheepState>,
    chess: chess::Exhibition,
    // The visit to the board, from its admission until its birds and its
    // board have gone.
    chess_visit: Option<chess::Visit>,
    /// Smooth 0..=1 glide progress lifting and compacting the clock face into
    /// a top header band during a chess visit on tight landscape views.
    chess_face_blend: f32,
    // The last visit to the board to have gone, and how it ended.
    chess_departure: Option<engine_common::ClockChessDeparture>,
    // The last visit to the board asked for that was turned away, and why.
    chess_refused: Option<engine_common::ClockChessRefused>,
    // The spaceling a Tanks fight's hills left behind, the flag one planted,
    // and what became of those the run has had.
    stranded: stranded::Scene,
    // The corner lamps' minds, on their own seeded stream.
    lamps: lamps::Lamps,
    /// The lamps' light along the floor, sampled every few ticks for drawing.
    floor_light: Vec<lamps::light::FloorSample>,
    player_duck_sequence: u64,
    player_crow_sequence: u64,
    player_seed: u64,
    /// The answer to the latest activity request the run has taken.
    activity_answer: Option<ActivityAnswer>,
    font_rng: StdRng,
    font_change_pending: bool,
    font_rotation_pending: bool,
}

impl ClockState {
    pub fn grass_state(&self) -> engine_common::ClockGrassState {
        let o = self.plants.plants.observe();
        // The two organisms share one runtime, so every per-tissue count names
        // which one it is about. Only the resource ledger below stays a runtime
        // total, because intake and upkeep are pooled before they are spent.
        let is_moss = |t: &&engine_core::plants::Tissue| t.role == engine_core::plants::Role::Moss;
        let grass = o.tissues.iter().filter(move |t| !is_moss(t));
        let moss = o.tissues.iter().filter(is_moss);
        let soil = self
            .soil
            .as_ref()
            .map(|s| s.accounting())
            .unwrap_or_default();
        engine_common::ClockGrassState {
            loose_tissues: self.plants.clips.len(),
            active_contacts: self.plants.clips.contacts(),
            recovered: self.plants.clips.recovered,
            growth: o.ledger.growth,
            ceiling_optics: render::ceiling::optical_evidence(self),
            ceiling_phase: format!("{:?}", self.ceiling.phase).to_lowercase(),
            ceiling_elapsed_ms: self.ceiling.elapsed.as_millis().min(u64::MAX as u128) as u64,
            ceiling_opening_milli: (self.ceiling.fraction() * 1000.0).round() as u16,
            ceiling_sequence: self.ceiling.sequence,
            ceiling_deliveries: self.ceiling.deliveries,
            ceiling_cancellations: self.ceiling.cancellations,
            ceiling_pending_material: self.ceiling.material.len(),
            ceiling_planned_material: self.ceiling.planned_material,
            ceiling_committed_material: self.ceiling.committed_material,
            ceiling_cancelled_material: self.ceiling.cancelled_material,
            stressed_tissues: grass
                .clone()
                .filter(|t| t.health > 0 && (t.shade_ticks > 0 || t.shortage_ticks > 0))
                .count(),
            dead_tissues: grass.clone().filter(|t| t.health == 0).count(),
            moss_tissues: moss.clone().filter(|t| t.health > 0).count(),
            moss_stressed: moss
                .clone()
                .filter(|t| t.health > 0 && (t.shade_ticks > 0 || t.shortage_ticks > 0))
                .count(),
            moss_dead: moss.clone().filter(|t| t.health == 0).count(),
            biology_tick: o.tick,
            soil_added: soil.added,
            soil_retained: soil.retained,
            soil_exported: soil.exported,
            living_tissues: grass.clone().filter(|t| t.health > 0).count(),
            mature_blades: grass
                .clone()
                .filter(|t| {
                    t.role == engine_core::plants::Role::Shoot && t.size >= 3 && t.health > 0
                })
                .count(),
            shoots: grass
                .clone()
                .filter(|t| t.role == engine_core::plants::Role::Shoot && t.health > 0)
                .count(),
            organisms: o
                .tissues
                .iter()
                .filter(|t| t.health > 0)
                .map(|t| t.organism)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            reserves: std::array::from_fn(|i| o.tissues.iter().map(|t| t.stores[i]).sum()),
            intake: o.ledger.intake,
            maintenance: o.ledger.maintenance,
            development: std::array::from_fn(|i| o.tissues.iter().map(|t| t.invested[i]).sum()),
            seeded: self.grass_seeded,
            refusal: self.grass_refusal.map(str::to_owned),
            intensity: self.plants.intensity,
            optical_refusals: self.plants.optical_refusals,
            inspection: grass::inspection::snapshot(self),
        }
    }

    fn introduce_grass(&mut self) {
        self.grass_seeded = 0;
        let refusal = if !self.config.events.grass {
            Some("Future grass seeding is disabled")
        } else if self.plants.grass_tissues() > 0 {
            Some("Grass resident capacity is occupied")
        } else {
            None
        };
        self.grass_refusal = refusal;
        if refusal.is_none() {
            self.admit_soil_delivery(true);
            let soil = self.soil.as_ref().unwrap();
            let width = soil.terrain().width() as i32;
            let layout = Layout::new(self.aspect_ratio());
            // One lit window per opening. The fixture keeps its own fixed
            // habitat, which no opening geometry decides.
            let windows: Vec<(f32, f32)> = if self.config.favorable_grass_fixture {
                vec![(f32::NEG_INFINITY, f32::INFINITY)]
            } else {
                self.ceiling
                    .sources(layout)
                    .iter()
                    .map(|a| (a.left, a.right))
                    .collect()
            };
            // Seeds are shared between the openings, so the resident budget is
            // the same whether the ceiling broke once or several times. A lone
            // opening keeps the original spaced batch.
            let (sites, found_habitat) = {
                let eligible = |x, window: (f32, f32)| {
                    let cell = [x, grass::SOIL_DEPTH_CELLS as i32 - 1];
                    soil.terrain()
                        .cell(engine_terrain::CellCoord::new(cell[0], cell[1]))
                        .is_some_and(|c| c.material == grass::CLOCK_DIRT)
                        && soil
                            .world_point(cell)
                            .is_some_and(|p| p.x >= window.0 && p.x <= window.1)
                };
                let mut sites: Vec<i32> = Vec::new();
                let mut found = false;
                for (index, window) in windows.iter().enumerate() {
                    let start = if self.config.favorable_grass_fixture {
                        10
                    } else {
                        soil.column_at((window.0 + window.1) * 0.5)
                    };
                    let Some(center) = (0..width)
                        .map(|i| (start + i).rem_euclid(width))
                        .find(|x| eligible(*x, *window))
                    else {
                        continue;
                    };
                    found = true;
                    let share = grass::SEED_BATCH / windows.len()
                        + usize::from(index < grass::SEED_BATCH % windows.len());
                    // Spacing follows the opening's own lit width. Fixed wide
                    // spacing would place the side seeds outside a narrow
                    // patch, where the light that has to feed them never
                    // reaches. A roomy opening keeps the original spacing.
                    let columns = soil
                        .columns_within(window.0, window.1)
                        .map_or(grass::SEED_SPACING_CELLS * 3, |(low, high)| {
                            high.saturating_sub(low).saturating_add(1)
                        });
                    let step = (columns / 3).clamp(1, grass::SEED_SPACING_CELLS);
                    let chosen: Vec<_> = [0, -step, step]
                        .into_iter()
                        .take(share)
                        .map(|offset| center + offset)
                        .filter(|x| eligible(*x, *window) && !sites.contains(x))
                        .collect();
                    sites.extend(chosen);
                }
                (sites, found)
            };
            for x in sites {
                if self.plant_grass(x).is_ok() {
                    self.grass_seeded += 1;
                }
            }
            if !found_habitat {
                self.grass_refusal = Some("No safe dirt habitat fits a seed");
            } else if self.grass_seeded == 0 {
                self.grass_refusal = Some("No seed capacity or safe dirt contact");
            }
        }
        self.event_notice = Some((
            self.grass_refusal.unwrap_or("Grass seeds planted"),
            self.schedule.tick + grass::INTRODUCTION_TICKS,
        ));
    }
    pub fn plants(&self) -> &grass::ClockPlants {
        &self.plants
    }
    pub fn set_plant_playback(&mut self, playback: grass::PlantPlayback) {
        self.plants.playback = playback;
    }
    pub fn set_plant_conditions(&mut self, intensity: u16, availability: [u16; 2]) -> bool {
        if intensity > 1000 || availability.into_iter().any(|x| x > 1000) {
            return false;
        }
        self.plants.intensity = intensity;
        self.plants.availability = availability;
        true
    }
    /// Explicit seed-admission seam; the periodic introduction will call this.
    pub fn plant_grass(&mut self, column: i32) -> Result<u64, engine_core::plants::Rejection> {
        self.synchronize_soil();
        self.plants.plant(
            self.soil
                .as_ref()
                .ok_or(engine_core::plants::Rejection::Space)?,
            column,
        )
    }

    /// Diagnostic launch from an ordinary paid seed. The default clock
    /// never schedules this impulse, grants extra stores or changes pace.
    pub fn start_grass_recovery_trial(&mut self) {
        self.admit_soil();
        let column = self.soil.as_ref().unwrap().column_at(0.) - 2;
        if self.plant_grass(column).is_ok() {
            self.plants.trial_at = Some(1);
        }
    }

    fn advance_plants(&mut self, dt: Duration) {
        if dt.is_zero() {
            return;
        }
        let growing = self.advance_grow_in();
        if self.soil.is_none() && self.grove.is_empty() {
            return;
        }
        let actors = render::plant_actor_polygons(self);
        if let Some(soil) = self.soil.as_ref() {
            let world =
                arena::canonical_world(&self.active_event, self.duck_visit.is_some(), &self.arena);
            self.plants.trample(soil, world, &actors, dt);
        }
        let mut actors = Some(actors);
        for (physical, biology, tick) in self.plants.intervals(dt) {
            if let Some(soil) = &self.soil {
                self.plants.advance_clips(soil, physical, biology);
            }
            if !tick {
                continue;
            }
            if let Some(actors) = actors.take() {
                self.plants.host_polygons = render::plant_face_polygons(self);
                self.plants.host_polygons.extend(actors);
            }
            // Copy the grass before it grows, so all the plants see the
            // same shade at the start of their biology step.
            let grass_shade = self
                .soil
                .as_ref()
                .filter(|_| !self.grove.is_empty() && !growing)
                .map(|soil| {
                    grass::residents::tissue_polygons(
                        &self.plants,
                        &self.plants.plants.observe(),
                        soil,
                    )
                })
                .unwrap_or_default();
            if let Some(soil) = self.soil.as_ref() {
                let world = arena::canonical_world(
                    &self.active_event,
                    self.duck_visit.is_some(),
                    &self.arena,
                );
                let transparent: Vec<_> = world
                    .into_iter()
                    .flat_map(|w| w.collider_ids())
                    .filter(|id| {
                        id.entity.value() == grass::SOIL_PHYSICS_ID
                            || evergreen::needle_catcher(*id)
                    })
                    .collect();
                let geometry = world.map(|w| w.query_snapshot());
                let host = self.plants.host_polygons.len();
                if let Some(world) = self.arena.world() {
                    for tree in &self.grove {
                        self.plants
                            .host_polygons
                            .extend(tree.foliage(world).into_iter().map(|(_, p)| p));
                    }
                }
                let optics = geometry.as_ref().map(|g| match self.active_event {
                    Some(ActiveEvent::Tanks(_)) => grass::residents::OpticalWorld::Hills(g),
                    _ => grass::residents::OpticalWorld::Room(g),
                });
                self.plants.tick(soil, optics, &transparent, Vec::new());
                self.plants.host_polygons.truncate(host);
            }
            if !growing && !self.grove.is_empty() {
                evergreen::Evergreen::tick_grove(
                    &mut self.grove,
                    self.arena.held_mut(arena::Owner::Evergreen).unwrap(),
                    &mut self.plants,
                    self.soil.as_ref(),
                    grass_shade,
                );
            }
        }
    }
    pub fn soil(&self) -> Option<&grass::SoilHabitat> {
        self.soil.as_ref()
    }

    /// Material commitment seam for the forthcoming seeding introduction.
    /// Admission alone does not introduce seeds or modify the event schedule.
    pub fn admit_soil(&mut self) -> grass::SoilAdmissionPlan {
        self.admit_soil_delivery(false)
    }
    /// The layer covers every actual horizontal support, not a lit region: an
    /// aperture decides where plants can live, never where material may rest.
    /// `planned_only` commits just the sites the ceiling planned at its start.
    fn admit_soil_delivery(&mut self, planned_only: bool) -> grass::SoilAdmissionPlan {
        let allowed = planned_only.then(|| {
            self.ceiling
                .material
                .iter()
                .map(|s| (s.column, s.row))
                .collect::<std::collections::BTreeSet<_>>()
        });
        self.admit_soil_where(|site| {
            allowed
                .as_ref()
                .is_none_or(|sites| sites.contains(&(site.column, site.row)))
        })
    }

    /// Commits soil to the empty sites over actual support that `wanted`
    /// picks.
    fn admit_soil_where(
        &mut self,
        wanted: impl Fn(&grass::SoilSite) -> bool,
    ) -> grass::SoilAdmissionPlan {
        use engine_rapier::world::{CollisionGroups, PhysicsId};
        let layout = Layout::new(self.aspect_ratio());
        self.synchronize_soil();
        let (surfaces, _) = self.soil_surfaces();
        let supports: Vec<_> = surfaces
            .iter()
            .map(|s| (s.left, s.right))
            .filter(|(a, b)| a < b)
            .collect();
        let world =
            arena::canonical_world(&self.active_event, self.duck_visit.is_some(), &self.arena);
        let soil = self
            .soil
            .get_or_insert_with(|| grass::SoilHabitat::new(layout));
        let plan = soil.admit(&supports, |site| {
            if !wanted(&site) {
                return true;
            }
            let Some(surface) = surfaces.iter().find(|s| s.covers(site.min.x, site.max.x)) else {
                return true;
            };
            if site.inside_support(layout.floor_y) {
                return false;
            }
            world.is_some_and(|w| {
                !w.current_cuboid_is_clear(
                    surface.map((site.min + site.max) * 0.5),
                    surface.angle,
                    (site.max - site.min) * 0.5 - engine_core::Vec2::new(0.001, 0.001),
                    CollisionGroups::ALL,
                    &[PhysicsId::new(grass::SOIL_PHYSICS_ID)],
                )
            })
        });
        self.synchronize_soil();
        plan
    }

    fn soil_surfaces(&self) -> (Vec<grass::surfaces::Surface>, grass::SoilSupportState) {
        use grass::{SoilSupportState, surfaces};
        let layout = Layout::new(self.aspect_ratio());
        let terrain = self
            .duck_visit
            .as_deref()
            .map(|visit| &visit.terrain)
            .or(self.arena.vacant.as_ref());
        if let Some(terrain) = terrain {
            let authoritative = match &self.active_event {
                Some(ActiveEvent::Rain(e)) => e.responsive_floor(),
                Some(ActiveEvent::Meltdown(e)) => e.floor.as_ref(),
                Some(ActiveEvent::Aquarium(e)) if terrain.responsive_floor().is_some() => {
                    Some(&e.floor)
                }
                _ => None,
            };
            if let Some(floor) = authoritative {
                return (
                    surfaces::responsive(layout, floor),
                    SoilSupportState::Responsive,
                );
            }
            return (surfaces::terrain(terrain), terrain.support_state());
        }
        let floor = match &self.active_event {
            Some(ActiveEvent::Rain(e)) => {
                if let Some(course) = e.course() {
                    return (surfaces::course(course), SoilSupportState::Course);
                }
                e.responsive_floor()
            }
            Some(ActiveEvent::Meltdown(e)) => e.floor.as_ref(),
            Some(ActiveEvent::Aquarium(e)) => Some(&e.floor),
            _ => None,
        };
        if let Some(floor) = floor {
            (
                surfaces::responsive(layout, floor),
                SoilSupportState::Responsive,
            )
        } else {
            (
                surfaces::ordinary(self.floor.geometry(layout)),
                if self.floor.mode() == engine_common::ClockFloorMode::DrainOpen {
                    SoilSupportState::Drain
                } else {
                    SoilSupportState::Ordinary
                },
            )
        }
    }

    /// Where the soil rests now, and which plants it still holds. Its body
    /// follows at the next tick that moves time, in `ClockArena::bind_soil`,
    /// so a paused clock never changes the arena for it.
    fn synchronize_soil(&mut self) {
        if self.soil.is_none() {
            return;
        }
        let (surfaces, kind) = self.soil_surfaces();
        // The soil lies in the floor the arena keeps, which keeps the layout
        // resting residents last fitted while they do not fit the view.
        let floor_y = self
            .arena
            .floor_layout(Layout::new(self.aspect_ratio()))
            .floor_y;
        let soil = self.soil.as_mut().unwrap();
        soil.follow_floor(floor_y);
        soil.set_surfaces(surfaces, kind);
        self.plants.revalidate(soil);
    }

    pub fn settings(&self) -> ClockSettings {
        ClockSettings {
            fonts: self.config.fonts,
            time_format: self.config.time_format,
            show_date: self.config.show_date,
            week_start: self.config.week_start,
            event_profile: self.config.event_profile,
            events: self.config.events,
            marquee_preset: self.config.marquee_preset,
            marquee_message: self.config.marquee_message,
            rain_amount: self.config.rain_amount,
            snow_amount: self.config.snow_amount,
            crow_water_tolerance: self.config.crow_water_tolerance,
            crow_brains: self.config.crow_brains,
            tank_brains: self.config.tank_brains,
            duck_brains: self.config.duck_brains,
            lamps: self.config.lamps,
            afterglow: self.config.afterglow,
            life_preset: self.config.life_preset,
            theme: self.config.theme,
            bedtime: self.config.bedtime,
        }
    }

    pub fn bedtime_mode(&self) -> ClockBedtimeMode {
        self.config.bedtime.mode
    }

    /// Whether scheduled Bedtime comfort mode is active right now. Stays off
    /// when `bedtime.mode == Off` or while local time is unknown (`--:--`).
    pub fn bedtime_active(&self) -> bool {
        self.heard_the_time()
            && self
                .config
                .bedtime
                .is_active(self.reading.map(|r| (r.hour(), r.minute())))
    }

    /// Whether the warm, low-luminance nightlight palette should be rendered.
    /// True in both Dim and Screen off modes so tap-to-peek wakes gently in Dim.
    pub fn bedtime_dim_active(&self) -> bool {
        self.bedtime_active()
    }

    /// Whether Quiet Nights automatic event suppression is active right now.
    pub fn bedtime_quiet_active(&self) -> bool {
        self.heard_the_time()
            && self
                .config
                .bedtime
                .quiet_active(self.reading.map(|r| (r.hour(), r.minute())))
    }

    /// Whether a local player is currently controlling a duck or crow in the Clock.
    pub fn has_player_session(&self) -> bool {
        self.player_duck_session().is_some() || self.player_crow.is_some()
    }

    fn configure(&mut self, settings: ClockSettings) {
        // Only a change to the events' switches or profile re-syncs the
        // schedule. A re-sync counts an event blocked at that moment, as Chess
        // is during the Digit Slide, as switched off, and during a time-change
        // event that starts a new wait, so a change of theme would move the
        // next event.
        let events_changed = self.config.event_profile != settings.event_profile
            || self.config.events != settings.events;
        if self.config.fonts != settings.fonts {
            self.font_change_pending = true;
            self.font_rotation_pending = false;
        }
        self.config.fonts = settings.fonts;
        self.config.time_format = settings.time_format;
        self.config.show_date = settings.show_date;
        self.config.week_start = settings.week_start;
        self.config.event_profile = settings.event_profile;
        if !settings.events.grass {
            self.ceiling.disable_delivery();
        }
        // Switched off, Chess sends the birds at the board home, and they
        // take their board with them. A visit previewed while it was off
        // stays for any other change.
        if self.config.events.chess && !settings.events.chess {
            self.pack_chess_visit(chess::Ending::SwitchedOff);
        }
        self.config.events = settings.events;
        self.config.marquee_preset = settings.marquee_preset;
        self.config.marquee_message = settings.marquee_message;
        self.config.rain_amount = settings.rain_amount;
        self.config.snow_amount = settings.snow_amount;
        self.config.crow_water_tolerance = settings.crow_water_tolerance;
        self.config.crow_brains = settings.crow_brains;
        self.config.tank_brains = settings.tank_brains;
        self.config.duck_brains = settings.duck_brains;
        self.config.lamps = settings.lamps;
        self.config.afterglow = settings.afterglow;
        self.config.life_preset = settings.life_preset;
        // Only the look follows a new theme, fading after the step's actions.
        self.config.theme = settings.theme;
        self.config.bedtime = settings.bedtime.normalized();
        if events_changed {
            self.sync_event_schedule();
        }
        if let Some(reading) = self.reading {
            self.apply_reading(reading, false);
        } else if self.time_unknown {
            // With no reading to carry it, a new font reaches `--:--` here.
            self.apply_pending_font();
        }
    }

    pub fn reading(&self) -> Option<ClockReading> {
        self.reading
    }

    /// Whether the face shows `--:--` because the time can't be trusted.
    pub fn time_unknown(&self) -> bool {
        self.time_unknown
    }

    pub fn offline_network(&self) -> ClockOfflineNetwork {
        self.offline_network
    }

    pub fn offline_marquee_active(&self) -> bool {
        self.offline_marquee.is_some()
    }

    pub(crate) fn active_marquee(&self) -> Option<&events::marquee::MarqueeEvent> {
        match &self.active_event {
            Some(ActiveEvent::Marquee(event)) => Some(event),
            None => self.offline_marquee.as_deref(),
            _ => None,
        }
    }

    pub fn date_label(&self) -> Option<&str> {
        self.date_label.as_deref()
    }

    pub fn display(&self) -> DisplaySnapshot {
        self.display
    }

    pub fn active_font(&self) -> ClockFont {
        self.display.font
    }

    /// Change geometry only between timed effects; visitors keep their worlds.
    fn apply_pending_font(&mut self) {
        if ((self.active_event.is_some() || self.offline_marquee.is_some())
            && !self.life_active()
            && !self.sheep_active()
            && !self.calendar_active())
            || !(self.font_change_pending || self.font_rotation_pending)
        {
            return;
        }
        let settings = self.config.fonts;
        let previous = self.display.font;
        let next = if !settings.rotate
            || self.font_change_pending && settings.pool.contains(settings.selected)
        {
            settings.selected
        } else {
            let choices: Vec<_> = settings
                .pool
                .fonts()
                .filter(|font| *font != previous)
                .collect();
            if choices.is_empty() {
                previous
            } else {
                choices[self.font_rng.random_range(0..choices.len())]
            }
        };
        self.display.font = next;
        self.font_change_pending = false;
        self.font_rotation_pending = false;
        if !self.life_active() {
            digits::apply_snapshot(&mut self.segments, self.display);
        }
    }

    pub fn segments(&self) -> &[SegmentState] {
        &self.segments
    }

    /// Every lit digit cell as a surface something can attach to, where it
    /// stood at the end of the last step: the face's slots in order, then the
    /// pieces of whatever event holds the rest.
    pub fn digit_surfaces(&self) -> Vec<DigitSurface> {
        self.published.clone()
    }

    /// The lifecycle changes the ledger still retains, oldest first. A
    /// consumer that finds a gap in their sequence numbers has missed some,
    /// and catches up from `digit_surfaces`: a surface it holds that is not
    /// published there has been retired.
    pub fn surface_changes(&self) -> impl ExactSizeIterator<Item = &SurfaceChange> + Clone {
        self.surfaces.changes()
    }

    pub fn surface_accounting(&self) -> SurfaceAccounting {
        self.surfaces.accounting()
    }

    /// The digit surfaces as Clock's state publishes them.
    pub fn digit_surface_state(&self) -> engine_common::ClockDigitSurfaceState {
        digit_surfaces::diagnostics(self)
    }

    /// Brings the face's surfaces up to what it draws, publishes them and
    /// records what the publication shows, before anything reads the step.
    fn settle_surfaces(&mut self) {
        let source = self.active_event.as_ref().map_or_else(
            || {
                if self.offline_marquee.is_some() {
                    SurfaceSource::Marquee
                } else {
                    SurfaceSource::Anchored
                }
            },
            ActiveEvent::face_source,
        );
        self.surfaces.reconcile(&self.segments, source);
        // Calendar covers the face without moving or holding any surfaces.
        // A new reading or a resize still invalidates the anchored poses.
        if (self.active_event.is_none() && self.offline_marquee.is_none()) || self.calendar_active()
        {
            let aspect_bits = self.aspect_ratio().to_bits();
            let blend_bits = self.chess_face_blend.to_bits();
            let key = (
                self.surfaces.accounting().sequence,
                aspect_bits,
                self.surfaces.held_mask(),
                blend_bits,
            );
            if self.published_anchored == Some(key) {
                return;
            }
            self.published = digit_surfaces::publish(self);
            self.surfaces.observe(&self.published);
            self.published_anchored = Some((
                self.surfaces.accounting().sequence,
                aspect_bits,
                self.surfaces.held_mask(),
                blend_bits,
            ));
            return;
        }
        self.published_anchored = None;
        self.published = digit_surfaces::publish(self);
        self.surfaces.observe(&self.published);
    }

    pub fn time_format(&self) -> ClockTimeFormat {
        self.config.time_format
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.config.aspect_ratio
    }

    /// Walkable room bounds `[min_x, floor_y, max_x, canopy_y]` in canonical meters.
    pub fn scene_arena_bounds(&self) -> [f32; 4] {
        let layout = Layout::new(self.config.aspect_ratio);
        [
            layout.bounds_min.x,
            layout.floor_y,
            layout.bounds_max.x,
            layout.canopy_y,
        ]
    }

    /// Digit slot rectangles `[min_x, min_y, max_x, max_y]` in canonical meters.
    pub fn scene_digit_bounds(&self) -> [[f32; 4]; digits::DIGIT_SLOT_COUNT] {
        let layout = Layout::new(self.config.aspect_ratio);
        let width = 6.0 * layout.pitch;
        let height = layout::FACE_HEIGHT_UNITS * layout.pitch;
        std::array::from_fn(|slot| {
            let origin = layout.digit_origin(slot);
            [origin.x, origin.y, origin.x + width, origin.y + height]
        })
    }

    /// Top lit anchored perch foot positions for digit `slot` (left to right),
    /// matching the physical perch colliders built by [`crow::CrowVisit`].
    pub(crate) fn active_tanks_standing(
        &self,
    ) -> Option<[Option<fonts::CellMask>; DIGIT_SLOT_COUNT]> {
        match &self.active_event {
            Some(ActiveEvent::Tanks(tanks)) => Some(tanks.standing_cells()),
            _ => None,
        }
    }

    /// Loose/damaged cell counts per clock digit slot `[0..4]` while Tanks
    /// owns the face.
    pub fn tanks_damaged_digit_counts(&self) -> Option<[u32; DIGIT_SLOT_COUNT]> {
        match &self.active_event {
            Some(ActiveEvent::Tanks(tanks)) => Some(tanks.damaged_digit_counts()),
            _ => None,
        }
    }

    pub fn scene_digit_perches(&self, slot: usize) -> Vec<engine_core::Vec2> {
        let layout = Layout::new(self.config.aspect_ratio);
        crow::digit_perches(
            layout,
            &self.segments,
            self.event_kind(),
            self.active_tanks_standing(),
            slot,
        )
    }

    /// Canonical stage floor surface height in meters.
    pub fn scene_floor_y(&self) -> f32 {
        Layout::new(self.config.aspect_ratio).floor_y
    }

    /// World Y of the live Duck's exit doorway floor (tracks raised hill
    /// surface heights when the Duck joined `Tanks` on its hills).
    pub fn duck_exit_door_y(&self) -> Option<f32> {
        self.duck_visit
            .as_deref()
            .map(events::duck::DuckEvent::exit_door_y)
    }

    /// Live walkable ground surface height at world `x` in meters for Crow
    /// landing spots. During `Tanks`, checks both terrain height and tank
    /// obstruction/digit headroom (returning `None` when obstructed).
    pub fn scene_ground_y_at(&self, x: f32) -> Option<f32> {
        if let Some(ActiveEvent::Tanks(tanks)) = &self.active_event {
            let world = self.arena.world()?;
            return tanks.surface_y_at(world, x);
        }
        Some(self.scene_floor_y())
    }

    /// Live walkable ground surface height at world `x` in meters for Spider
    /// `perch floor(x)` queries: identical to [`Self::scene_ground_y_at`]
    /// except it ignores `SPIDER_BODY` so the Spider never blocks its own ray.
    pub fn scene_spider_ground_y_at(&self, x: f32) -> Option<f32> {
        if let Some(ActiveEvent::Tanks(tanks)) = &self.active_event {
            let world = self.arena.world()?;
            return tanks.spider_surface_y_at(world, x);
        }
        Some(self.scene_floor_y())
    }

    /// Supporting ground surface height at world `x` for ground-actor
    /// navigation targets (`clock.duck` and `clock.tank:*`), immune to actors
    /// standing at `x` so `floor(x)` leases remain stable on arrival and dwell.
    pub fn scene_navigation_ground_y_at(&self, x: f32) -> Option<f32> {
        if let Some(ActiveEvent::Tanks(tanks)) = &self.active_event {
            if tanks.has_own_terrain() {
                let world = self.arena.world()?;
                return tanks.navigation_ground_y_at(world, x);
            }
            if let Some(terrain) = self
                .duck_visit
                .as_deref()
                .map(|d| &d.terrain)
                .or(self.arena.vacant.as_ref())
            {
                return terrain.support_at(x).or_else(|| {
                    let layout = Layout::new(self.config.aspect_ratio);
                    let min_x = layout.bounds_min.x + layout.frame_width;
                    let max_x = layout.bounds_max.x - layout.frame_width;
                    (min_x..=max_x).contains(&x).then_some(layout.floor_y)
                });
            }
        }
        Some(self.scene_floor_y())
    }

    /// Holds or releases automatic background Clock event starts while a
    /// director lease is active.
    pub fn set_director_auto_events_hold(&mut self, hold: bool) {
        self.director_auto_events_held = hold;
    }

    /// Aims ceiling lamp `lamp` (`0` = left, `1` = right) at `target_world` in
    /// canonical meters with the requested `narrow` (`0..=1`) and `brightness`
    /// (`0..=1.2`).
    pub fn set_lamp_director_look(
        &mut self,
        lamp: usize,
        target_world: engine_core::Vec2,
        narrow: f32,
        brightness: f32,
    ) {
        let layout = Layout::new(self.config.aspect_ratio);
        self.lamps
            .set_director_look(lamp, target_world, narrow, brightness, &layout);
    }

    /// Returns ceiling lamp `lamp` (`0` = left, `1` = right) to its autonomous
    /// lamp brain.
    pub fn clear_lamp_director_look(&mut self, lamp: usize) {
        self.lamps.clear_director_look(lamp);
    }

    /// Compact scene state for ceiling lamp `lamp` (`0` = left, `1` = right):
    /// `(head_world, target_world, narrow, brightness, directed)`.
    pub fn scene_lamp_state(
        &self,
        lamp: usize,
    ) -> (engine_core::Vec2, engine_core::Vec2, f32, f32, bool) {
        let layout = Layout::new(self.config.aspect_ratio);
        let head = lamps::head(lamp, &layout);
        let look = self.lamps.look(lamp);
        let beam = lamps::beam(lamp, look, &layout);
        (
            head,
            beam.target,
            look.narrow,
            look.brightness,
            self.lamps.director_active(lamp),
        )
    }

    pub fn floor_mode(&self) -> engine_common::ClockFloorMode {
        self.floor.mode()
    }

    /// The logical viewport is needed for legibility even when the aspect
    /// ratio has not changed. Aspect-only callers use the cabinet short side.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.resize(
            normalize_aspect_ratio(width / height),
            events::month::Viewport { width, height },
        );
    }

    pub fn set_aspect_ratio(&mut self, aspect_ratio: f32) {
        let aspect_ratio = normalize_aspect_ratio(aspect_ratio);
        self.resize(aspect_ratio, events::month::Viewport::nominal(aspect_ratio));
    }

    fn resize(&mut self, aspect_ratio: f32, viewport: events::month::Viewport) {
        let was_supported = self.viewport.fits();
        if self.viewport != viewport {
            self.viewport = viewport;
            self.sync_calendar();
        }
        if self.config.aspect_ratio == aspect_ratio {
            if was_supported != viewport.fits() {
                self.sync_event_schedule();
            }
            return;
        }
        let previous = Layout::new(self.config.aspect_ratio);
        self.cancel_ceiling();
        self.cancel_spider();
        self.config.aspect_ratio = aspect_ratio;
        // A resize changes both anchors and floor geometry. Visits and events
        // finish at once instead of leaving bodies in the old arena or
        // teleporting colliders. The run's residents stay, brought within the
        // new view if they can come in as they are.
        self.finish_duck_visit();
        self.visitor_notice = None;
        self.chess_invite_pending_until = None;
        self.finish_crow_visit();
        self.finish_player_crow();
        self.finish_chess_visit(Some(chess::Ending::Resized));
        self.chess_face_blend = 0.0;
        self.clear_stranded();
        if self.active_event.is_some() && !self.calendar_active() {
            self.finish_event();
        }
        let layout = Layout::new(aspect_ratio);
        self.arena.remap(self.floor.geometry(layout), previous);
        self.sync_event_schedule();
        self.synchronize_soil();
        // A resize lands between steps, and whatever reads next must find the
        // event's pieces already given back to the face.
        self.settle_surfaces();
    }

    pub fn lifecycle(&self) -> EventLifecycle {
        self.schedule.lifecycle
    }
    /// The event under way: the active event, or Chess while a visit to the
    /// board holds the event slot.
    pub fn event_kind(&self) -> Option<ClockEventKind> {
        self.active_event
            .as_ref()
            .map(ActiveEvent::kind)
            .or(self.chess_visit.as_ref().map(|_| ClockEventKind::Chess))
    }
    pub fn event_phase(&self) -> Option<EventPhase> {
        self.active_event
            .as_ref()
            .map(ActiveEvent::phase)
            .or(self.chess_visit.as_ref().map(|visit| visit.phase().into()))
    }
    pub fn phase_tick(&self) -> u64 {
        match (&self.active_event, &self.chess_visit) {
            (Some(event), _) => event.phase_tick(),
            (None, Some(visit)) => visit.ticks(),
            (None, None) => self.schedule.lifecycle_tick,
        }
    }
    /// The digits' colors now: the look's, as the running event colors them
    /// (#457).
    pub fn palette(&self) -> DigitPalette {
        let base = self.appearance().digits;
        self.active_event
            .as_ref()
            .map_or(base, |event| event.palette(base))
    }
    /// The theme the Clock wears (#455): the chosen theme at the latest
    /// reading. A change of theme fades in over half a second (#457).
    pub fn theme(&self) -> ClockTheme {
        theme::resolve(self.config.theme, self.reading)
    }
    /// What the Clock draws now: the look on its way to the theme, under
    /// every event alike (#457).
    pub(crate) fn appearance(&self) -> theme::Appearance {
        self.look.drawn()
    }
    /// The theme on the face, for diagnostics (#458): the theme the choice
    /// wears, the one Auto would, and how far the fade to it has come.
    pub fn theme_state(&self) -> engine_common::ClockThemeState {
        engine_common::ClockThemeState {
            theme: self.theme(),
            auto: theme::resolve(ClockThemeChoice::Auto, self.reading),
            fade_milli: self.look.fade_milli(),
        }
    }
    pub fn event_enabled(&self, kind: ClockEventKind) -> bool {
        self.config.events.enabled(kind)
    }
    /// How long `kind` lasts on this display: its catalog length on the
    /// cabinet, and with what was made for the room's old pull at the room's
    /// pace on another. For Snow, returns the latched duration of an active
    /// snowfall, `TICKS` for Flurry, or `DEEP_TICKS` for Deep / Varied.
    pub fn event_duration_ticks(&self, kind: ClockEventKind) -> u64 {
        if kind == ClockEventKind::Snow {
            if let Some(ActiveEvent::Snow(snow)) = &self.active_event
                && snow.kind == ClockEventKind::Snow
            {
                return snow.total_ticks();
            }
            return match self.config.snow_amount {
                engine_common::ClockSnowAmount::Flurry => events::snow::TICKS,
                engine_common::ClockSnowAmount::Varied | engine_common::ClockSnowAmount::Deep => {
                    events::snow::DEEP_TICKS
                }
            };
        }
        event_duration_ticks(kind, self.aspect_ratio())
    }
    /// The ticks on this display of what takes `ticks` on the cabinet at the
    /// room's pace.
    pub fn room_ticks(&self, ticks: u64) -> u64 {
        room_ticks(self.aspect_ratio(), ticks)
    }
    pub fn event_ready_at_tick(&self, kind: ClockEventKind) -> u64 {
        self.schedule.ready_at[kind as usize]
    }
    pub fn simulation_tick(&self) -> u64 {
        self.schedule.tick
    }
    pub fn event_id(&self) -> u64 {
        self.schedule.event_id
    }
    pub fn next_event_tick(&self) -> Option<u64> {
        self.schedule.next_event_tick
    }
    pub fn event_profile(&self) -> ClockEventProfile {
        self.config.event_profile
    }
    pub fn body_count(&self) -> usize {
        self.active_event
            .as_ref()
            .map_or(0, |event| event.physics_counts().0)
            + self.arena.world().map_or(0, |world| world.body_count())
    }
    pub fn collider_count(&self) -> usize {
        self.active_event
            .as_ref()
            .map_or(0, |event| event.physics_counts().1)
            + self.arena.world().map_or(0, |world| world.collider_count())
    }

    /// The run's arena alone: its claims and population now, and its steps
    /// over the run.
    pub fn arena_accounting(&self) -> ArenaAccounting {
        self.arena.accounting()
    }

    /// The run's arena as Clock's state publishes it.
    pub fn arena_state(&self) -> engine_common::ClockArenaState {
        let mut state = self.arena.state();
        let mut trees = self.grove.iter().map(evergreen::Evergreen::summary);
        state.evergreen = trees.next();
        state.additional_evergreens = trees.collect();
        state
    }

    /// Number of persistent Christmas presents currently resting in the arena.
    pub fn presents_count(&self) -> usize {
        self.presents.len()
    }

    /// Summary of persistent Christmas presents and their Christmas-day lifecycle.
    pub fn presents_state(&self) -> Option<engine_common::ClockPresentsState> {
        self.presents.snapshot(self.presents_can_unwrap())
    }

    fn presents_can_unwrap(&self) -> bool {
        if self.presents.unwrap_preview_enabled() {
            return true;
        }
        let Some(reading) = self.reading else {
            return false;
        };
        let Some(date) = reading.date() else {
            return false;
        };
        date.month() == 12
            && date.day() == 25
            && reading.hour() >= presents::UNWRAP_HOUR
            && reading.hour() < presents::DIRT_HOUR
    }

    fn presents_should_turn_to_dirt(&self) -> bool {
        if self.presents.decay_preview_requested() {
            return true;
        }
        let Some(reading) = self.reading else {
            return false;
        };
        let Some(date) = reading.date() else {
            return false;
        };
        date.month() == 12 && date.day() == 25 && reading.hour() >= presents::DIRT_HOUR
    }

    fn evergreen_sites(&self) -> Vec<(f32, usize)> {
        self.arena
            .world()
            .map(|world| {
                self.grove
                    .iter()
                    .filter_map(|tree| {
                        let x = world.motion(tree.ball())?.position.x;
                        Some((x, tree.summary().live_wood))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn presents_action_sequence(&self) -> u64 {
        self.presents_action_sequence
    }

    /// Why claiming `Owner::Presents` would be refused right now, if it would.
    pub fn presents_blocked_by_arena(&self) -> Option<Unavailable> {
        if self.arena.layout_incompatible() {
            return Some(Unavailable::LayoutIncompatible);
        }
        let mut owners = self.arena_owners();
        if !owners.contains(&arena::Owner::Presents) {
            owners.push(arena::Owner::Presents);
        }
        self.arena.admissible(&owners).err()
    }

    fn seed_christmas_presents(&mut self, placed_on: Option<ClockDate>) -> bool {
        if self.life_active() {
            return false;
        }
        let mut owners = self.arena_owners();
        if !owners.contains(&arena::Owner::Presents) {
            owners.push(arena::Owner::Presents);
        }
        if self.arena.layout_incompatible() || self.arena.admit(&owners).is_err() {
            return false;
        }
        let layout = Layout::new(self.aspect_ratio());
        let evergreens = self.evergreen_sites();
        let seed = self
            .player_seed
            .wrapping_add(self.schedule.tick.wrapping_mul(0x9e37_79b9))
            ^ 0x1225_5eed;
        self.presents.clear(&mut self.arena);
        events::santa::seed_christmas_presents(
            &mut self.arena,
            layout,
            seed,
            &evergreens,
            placed_on,
            &mut self.presents,
        );
        self.sync_event_schedule();
        true
    }

    fn apply_presents_action(&mut self, action: engine_common::ClockPresentsAction) {
        self.presents_action_sequence = self.presents_action_sequence.wrapping_add(1);
        if self.life_active() {
            return;
        }
        let placed_on = self.reading.and_then(ClockReading::date);
        match action {
            engine_common::ClockPresentsAction::Seed => {
                self.seed_christmas_presents(placed_on);
            }
            engine_common::ClockPresentsAction::Unwrap => {
                if self.presents.is_empty() && !self.seed_christmas_presents(placed_on) {
                    return;
                }
                self.presents.enable_unwrap_preview();
            }
            engine_common::ClockPresentsAction::Decay => {
                if !self.presents.is_empty() {
                    self.presents.request_decay_preview();
                }
            }
        }
    }

    fn deposit_present_dirt(&mut self, x: f32) {
        let layout = Layout::new(self.aspect_ratio());
        let cell = self
            .soil
            .as_ref()
            .map_or(grass::SOIL_CELL_SIZE, grass::SoilHabitat::cell);
        let reach = 2.0 * cell;
        let inset = layout.frame_width + reach + cell;
        let x = x.clamp(layout.bounds_min.x + inset, layout.bounds_max.x - inset);
        self.admit_soil_where(|site| site.min.x - reach <= x && x < site.max.x + reach);
        let Some(soil) = &self.soil else {
            return;
        };
        let column = soil.column_at(x);
        let dirt = soil
            .terrain()
            .cell(engine_terrain::CellCoord::new(
                column,
                grass::SOIL_DEPTH_CELLS as i32 - 1,
            ))
            .is_some_and(|cell| cell.material == grass::CLOCK_DIRT);
        if dirt && self.config.events.grass && self.plants.grass_tissues() == 0 {
            let _ = self.plant_grass(column);
        }
    }

    fn active_drain_open(&self) -> bool {
        if self.floor.mode() == engine_common::ClockFloorMode::DrainOpen {
            return true;
        }
        match &self.active_event {
            Some(ActiveEvent::Rain(rain)) => {
                rain.responsive_floor().is_some_and(|f| f.opening > 0.01)
            }
            Some(ActiveEvent::Meltdown(meltdown)) => {
                meltdown.floor.as_ref().is_some_and(|f| f.opening > 0.01)
            }
            _ => false,
        }
    }

    /// Timings and populations from this tick's arena step, or none on a
    /// tick that did not step the arena.
    pub fn last_arena_step_metrics(&self) -> engine_rapier::world::PhysicsStepMetrics {
        self.arena.metrics()
    }

    /// The arena fixture's ordinary balls at this layout: one to each side of
    /// the face and one over the drain.
    pub fn default_arena_fixture(&self) -> Vec<arena_fixture::FixtureBall> {
        arena_fixture::ArenaFixture::default_balls(Layout::new(self.aspect_ratio()))
    }

    /// A ball on the floor `from` cells in from the view's left edge, rolling
    /// at `speed` cells a second, to the right when it is positive.
    pub fn rolling_arena_ball(&self, from: f32, speed: f32) -> arena_fixture::FixtureBall {
        arena_fixture::ArenaFixture::rolling(Layout::new(self.aspect_ratio()), from, speed)
    }

    /// Admits an arena fixture with `balls`, a resident that keeps the arena
    /// until it is removed or the last of them falls out of the view. Returns
    /// its index, or why the arena cannot take it, changing nothing.
    pub fn admit_arena_fixture(
        &mut self,
        balls: &[arena_fixture::FixtureBall],
    ) -> Result<usize, Unavailable> {
        if self.life_active() || self.sheep_active() {
            return Err(Unavailable::Placement);
        }
        let index = (0..arena_fixture::MAX_FIXTURES as u8)
            .find(|index| !self.arena.holds(arena::Owner::Fixture(*index)))
            .expect("the arena holds fewer residents than there are fixtures");
        let mut owners = self.arena_owners();
        owners.push(arena::Owner::Fixture(index));
        self.arena.admit(&owners)?;
        let layout = Layout::new(self.aspect_ratio());
        let fixture = arena_fixture::ArenaFixture::admit(&mut self.arena, layout, index, balls);
        self.arena_fixtures.push(fixture);
        self.sync_event_schedule();
        Ok(usize::from(index))
    }

    /// Takes arena fixture `index` out of the arena with its balls, leaving
    /// every other owner as it is. Returns false when there is no such
    /// fixture.
    pub fn remove_arena_fixture(&mut self, index: usize) -> bool {
        if self.life_active() || self.sheep_active() {
            return false;
        }
        let Some(position) = self
            .arena_fixtures
            .iter()
            .position(|fixture| fixture.index() == index)
        else {
            return false;
        };
        self.arena_fixtures.remove(position).remove(&mut self.arena);
        self.sync_event_schedule();
        true
    }

    /// Arena fixture `index`'s balls, while it has any.
    pub fn arena_fixture(&self, index: usize) -> Option<arena_fixture::ArenaFixtureState> {
        self.arena_fixtures
            .iter()
            .find(|fixture| fixture.index() == index)
            .map(|fixture| fixture.state(&self.arena))
    }

    /// Every arena fixture's balls, in the order they were admitted.
    pub fn arena_fixtures(&self) -> Vec<arena_fixture::ArenaFixtureState> {
        self.arena_fixtures
            .iter()
            .map(|fixture| fixture.state(&self.arena))
            .collect()
    }

    /// Admits a spider at `position`, free and at rest, with its frame and a
    /// proxy for every digit surface the face publishes. It stays until it is
    /// removed or a resize cancels it. Refused, changing nothing, while there
    /// is one, when the arena cannot take it, or when the start is inside
    /// something solid or outside the room.
    pub fn admit_spider(
        &mut self,
        position: engine_core::Vec2,
    ) -> Result<(), spider::SpiderRefusal> {
        let refused = |accounting: &mut spider::SpiderAccounting, refusal| {
            accounting.refused += 1;
            Err(refusal)
        };
        if self.life_active() || self.sheep_active() || self.calendar_active() {
            return refused(&mut self.spider_accounting, spider::SpiderRefusal::Blocked);
        }
        if self.spider.is_some() {
            return refused(&mut self.spider_accounting, spider::SpiderRefusal::Present);
        }
        let mut owners = self.arena_owners();
        owners.push(arena::Owner::Spider);
        if let Err(unavailable) = self.arena.admit(&owners) {
            return refused(
                &mut self.spider_accounting,
                spider::SpiderRefusal::Arena(unavailable),
            );
        }
        let layout = Layout::new(self.aspect_ratio());
        let slabs: Vec<_> = self.floor.geometry(layout).support().collect();
        match spider::SpiderFixture::admit(
            &mut self.arena,
            layout,
            &slabs,
            &self.published,
            position,
        ) {
            Ok(mut fixture) => {
                let terrain = self.active_tanks_terrain();
                fixture.sync_terrain(&terrain);
                self.spider = Some(fixture);
                self.spider_accounting.admitted += 1;
                self.sync_event_schedule();
                Ok(())
            }
            Err(refusal) => refused(&mut self.spider_accounting, refusal),
        }
    }

    /// Sets or clears a physical director goal on the live spider visit.
    /// Returns `true` when an active spider visit accepted the command.
    pub fn direct_spider(&mut self, goal: Option<ClockSpiderGoal>) -> bool {
        let Some(visit) = self.spider_visit.as_mut() else {
            return false;
        };
        visit.set_director_goal(goal);
        true
    }

    /// Visit ID of the currently active spider visit, if any.
    pub fn spider_visit_id(&self) -> Option<u64> {
        self.spider_visit.as_ref().map(|visit| visit.visit_id())
    }

    /// True if spider visit `visit_id` physically exited cleanly through the
    /// ceiling hatch (as opposed to expiring or being cancelled).
    pub fn spider_departed_physically(&self, visit_id: u64) -> bool {
        self.last_spider_departure == Some((visit_id, true))
    }

    /// Physical spider body radius in meters at the current Clock aspect ratio.
    pub fn spider_body_radius(&self) -> f32 {
        spider::SpiderFixture::radius(Layout::new(self.aspect_ratio()))
    }

    /// Center of the ceiling hatch where the spider enters and exits.
    pub fn scene_spider_hatch_point(&self) -> engine_core::Vec2 {
        engine_core::Vec2::new(0.0, Layout::new(self.aspect_ratio()).canopy_y)
    }

    /// What the spider is asked to do on the next moving tick. False when
    /// there is no spider.
    pub fn set_spider_intent(&mut self, intent: engine_rapier::spider::SpiderIntent) -> bool {
        match &mut self.spider {
            Some(spider) if self.spider_visit.is_none() => {
                spider.set_intent(intent);
                true
            }
            _ => false,
        }
    }

    /// The spider as Clock has it now, while there is one.
    pub fn spider_fixture_state(&self) -> Option<spider::SpiderFixtureState> {
        self.spider
            .as_ref()
            .map(|spider| spider.state(&self.arena, &self.published))
    }

    /// The run's chess: the match the crow and the duck play over their
    /// visits.
    pub fn chess(&self) -> &chess::Exhibition {
        &self.chess
    }

    /// The visit to the board, from the packed case's arrival to its
    /// departure.
    pub fn chess_visit(&self) -> Option<&chess::Visit> {
        self.chess_visit.as_ref()
    }

    /// The face layout used to render and publish anchored clock digits,
    /// lifted and compacted into the top band during a chess visit on tight
    /// views.
    pub(crate) fn face_layout(&self, layout: Layout) -> Layout {
        if self.chess_face_blend <= 0.0 || self.active_event.is_some() {
            return layout;
        }
        layout.compact_chess_face().map_or(layout, |compact| {
            layout.lerp_face(compact, self.chess_face_blend)
        })
    }

    /// Play at the board, while the birds play there.
    pub fn chess_play(&self) -> Option<&chess::Play> {
        self.chess_visit.as_ref().and_then(chess::Visit::play)
    }

    /// The visit to the board as Clock's state publishes it, while there is
    /// one: its board, and its birds that are in the scene. They are the
    /// visit's own, and appear in no other bird's state.
    pub fn chess_state(&self) -> Option<engine_common::ClockChessState> {
        self.chess_visit
            .as_ref()
            .map(|visit| visit.state(&self.chess))
    }

    /// The run's chess as Clock's state publishes it, between visits as well
    /// as during them: the match in hand, the last visit to have gone and
    /// how it ended, and the last visit asked for that was turned away.
    pub fn chess_run_state(&self) -> engine_common::ClockChessRunState {
        engine_common::ClockChessRunState {
            visits: self.chess.visits(),
            current_match: self.chess.current().map(chess::Match::state),
            last_departure: self.chess_departure,
            last_refusal: self.chess_refused,
        }
    }

    /// Admits a visit to the board where a stage stands clear below the
    /// digits. Its duck comes from the edge of the view on its side with the
    /// board packed, to set it up there, and its crow from the edge on the
    /// other side. The visit plays the run's unfinished match, or a new one,
    /// with the duck at the left where it can be. The birds have the scene to
    /// themselves: their visit holds the event slot, as an event does, until
    /// they and their board have gone, and every other visitor and event
    /// waits for them. Refused for each reason a [`chess::Refusal`] names:
    /// while anyone else visits or an event is under way, where no stage
    /// stands clear, supported and dry, and when the arena cannot take the
    /// visit. A refusal changes nothing but the run's record of the last.
    pub fn admit_chess_visit(&mut self) -> Result<(), chess::Refusal> {
        self.bring_chess_visit()
            .inspect_err(|refusal| self.note_chess_refusal(*refusal))
    }

    /// Admits a visit to the board, as
    /// [`admit_chess_visit`](Self::admit_chess_visit) says, or says why not.
    fn bring_chess_visit(&mut self) -> Result<(), chess::Refusal> {
        let stage = self.chess_admission().inspect_err(|refusal| {
            if matches!(refusal, chess::Refusal::Arena(_)) {
                self.arena.count_refusal();
            }
        })?;
        // Only an event or a duck's visit takes the floor, and the birds
        // wait for both.
        debug_assert_eq!(self.floor.mode(), engine_common::ClockFloorMode::Closed);
        let layout = Layout::new(self.aspect_ratio());
        // The ceiling closes without seeding new moss, so nothing comes down
        // on the board or obstructs the stage that `chess_admission` validated.
        self.cancel_ceiling();
        let cleared_offline_marquee = self.clear_offline_marquee();
        self.schedule.start(ClockEventKind::Chess);
        self.chess.admit();
        let world = self.arena.claim_resident(arena::Owner::Chess, layout);
        self.chess_visit = Some(chess::Visit::new(stage, layout, &self.chess, world));
        self.sync_event_schedule();
        if cleared_offline_marquee {
            self.settle_surfaces();
        }
        Ok(())
    }

    /// Where a visit to the board asked for now would set up, or why it is
    /// turned away, as [`admit_chess_visit`](Self::admit_chess_visit)
    /// decides. Changes nothing.
    fn chess_admission(&self) -> Result<chess::stage::Stage, chess::Refusal> {
        if let Some(refusal) = self.chess_refusal() {
            return Err(refusal);
        }
        // While the residents do not fit the view, the world keeps a floor
        // of another height than the view's, so no stage is looked for on it.
        if self.arena.layout_incompatible() {
            return Err(chess::Refusal::Arena(Unavailable::LayoutIncompatible));
        }
        let layout = Layout::new(self.aspect_ratio());
        let stage = self.chess_stage(layout).map_err(chess::Refusal::Stage)?;
        let mut owners = self.arena_owners();
        owners.push(arena::Owner::Chess);
        self.arena
            .admissible(&owners)
            .map_err(chess::Refusal::Arena)?;
        Ok(stage)
    }

    /// Keeps `refusal` as the run's record of the last visit to the board
    /// asked for and turned away, in this tick.
    fn note_chess_refusal(&mut self, refusal: chess::Refusal) {
        self.chess_refused = Some(engine_common::ClockChessRefused {
            tick: self.simulation_tick(),
            refusal: refusal.published(),
        });
    }

    /// Why a visit to the board cannot come now, its stage and the arena
    /// aside, if it cannot: the birds wait for every other visitor and event
    /// to go, so that they have the scene to themselves.
    fn chess_refusal(&self) -> Option<chess::Refusal> {
        use chess::Refusal;
        if self.chess_visit.is_some() {
            Some(Refusal::Busy)
        } else if self.player_duck_session().is_some() {
            Some(Refusal::Player)
        } else if self.duck_visit.is_some() {
            Some(Refusal::Duck)
        } else if self.crow_visit.is_some() || self.player_crow.is_some() {
            Some(Refusal::Crow)
        } else if self.spider_visit.is_some() {
            Some(Refusal::Spider)
        } else if self.stranded.spaceling.is_some() {
            Some(Refusal::Stranded)
        } else if self.active_event.is_some() {
            Some(Refusal::Event)
        } else {
            None
        }
    }

    /// Where a visit to the board would set up now in the view `layout` lays
    /// out: on a stage the floor holds up, clear of the plants, of water and
    /// of every body.
    fn chess_stage(&self, layout: Layout) -> Result<chess::stage::Stage, chess::stage::Refusal> {
        use chess::stage::{Side, Stage};
        self.with_stage(layout, |scene| Stage::find(scene, Side::Left))
    }

    fn sheep_course(&self) -> Option<events::sheep::Course> {
        if self.floor.mode() != engine_common::ClockFloorMode::Closed {
            return None;
        }
        let seed = self.schedule.next_seed(ClockEventKind::CountingSheep);
        self.with_stage(Layout::new(self.aspect_ratio()), |scene| {
            events::sheep::Course::find(scene, seed)
        })
    }

    /// Borrow the same ground, residents, plants and water for both visits.
    fn with_stage<T>(
        &self,
        layout: Layout,
        inspect: impl FnOnce(&chess::stage::Scene<'_>) -> T,
    ) -> T {
        let support: Vec<_> = self.floor.geometry(layout).support().collect();
        let plants = self.plant_areas();
        // The residents stay in the arena's world while an event simulates
        // apart from it in its own, so the stage keeps clear of both.
        let worlds: Vec<_> = Self::scene_worlds(&self.arena, self.active_event.as_ref())
            .into_iter()
            .flatten()
            .collect();
        let scene = chess::stage::Scene {
            layout,
            support: &support,
            worlds: &worlds,
            plants: &plants,
            water: self.scene_water(),
        };
        inspect(&scene)
    }

    /// Whether the birds are at the chess board, so that every event waits
    /// for them and their board to go, Chess among them.
    pub fn events_blocked_by_chess(&self) -> bool {
        self.chess_visit.is_some()
    }

    /// What anyone the birds at the board turn away is told, while they are
    /// there.
    fn chess_notice(&self) -> Option<&'static str> {
        self.chess_visit.as_ref().map(|visit| {
            ActivityRefusal::ChessVisit {
                packing: visit.packing(),
            }
            .text()
        })
    }

    /// Asks the visit at the board to pack up and go before its time is up,
    /// for `why`. No action is searched for or taken after this, and the
    /// match keeps every action its game accepted. False when there is no
    /// visit, or it is packing up already.
    pub fn pack_chess_visit(&mut self, why: chess::Ending) -> bool {
        let packed = self
            .chess_visit
            .as_mut()
            .is_some_and(|visit| visit.pack(why));
        if packed {
            self.note_chess_pack_if_needed();
        }
        packed
    }

    /// Tells `ClockState` whether another joined station is currently running
    /// the Clock scenario (used to invite a peer for two-Clock birds' chess).
    pub fn set_has_clock_peers(&mut self, has_peers: bool) {
        self.has_clock_peers = has_peers;
        if !has_peers {
            self.chess_invite_pending_until = None;
        }
    }

    /// Clears any in-flight two-Clock chess invite guard (for example when the
    /// bridge falls back to local single-Clock chess or cancels a raced invite).
    pub fn clear_pending_chess_invite(&mut self) {
        self.chess_invite_pending_until = None;
    }

    /// Peer identity and local bird role for the active chess visit, if it is a
    /// two-Clock match.
    pub fn chess_remote_role(&self) -> Option<&chess::RemoteRole> {
        self.chess_visit.as_ref().and_then(chess::Visit::remote)
    }

    /// Match session ID (`match_id`) of the active chess visit, if any.
    pub fn chess_active_match_id(&self) -> Option<u64> {
        self.chess_visit.as_ref().map(chess::Visit::session)
    }

    /// Drains pending outbound networking events for two-Clock birds' chess.
    pub fn take_chess_net_events(&mut self) -> Vec<ClockChessNetEvent> {
        std::mem::take(&mut self.pending_chess_net_events)
    }

    /// Admits a two-Clock birds' chess visit (one Clock's duck vs the other
    /// Clock's crow). Returns `false` without mutating state if Chess is
    /// disabled, the scene is busy/ineligible, or a resume invite's match ID /
    /// action count does not match this Clock's unfinished match.
    pub fn admit_remote_chess_visit(&mut self, spec: RemoteChessVisit) -> bool {
        if spec.require_enabled && (!self.config.events.chess || self.bedtime_quiet_active()) {
            return false;
        }
        let Ok(stage) = self.chess_admission() else {
            return false;
        };
        if self
            .chess
            .admit_remote(spec.match_id, spec.duck_white, spec.expected_actions)
            .is_none()
        {
            return false;
        }
        debug_assert_eq!(self.floor.mode(), engine_common::ClockFloorMode::Closed);
        self.chess_invite_pending_until = None;
        self.chess_pack_notified = false;
        let layout = Layout::new(self.aspect_ratio());
        self.cancel_ceiling();
        let cleared_offline_marquee = self.clear_offline_marquee();
        self.schedule.start(ClockEventKind::Chess);
        let world = self.arena.claim_resident(arena::Owner::Chess, layout);
        self.chess_visit = Some(chess::Visit::new_remote(
            stage,
            layout,
            &self.chess,
            world,
            chess::RemoteRole {
                peer: spec.peer.clone(),
                local_bird: spec.local_bird,
                peer_scarf: spec.peer_scarf,
            },
        ));
        let notice = match spec.local_bird {
            chess::Bird::Duck => format!("Duck vs {}'s Crow", spec.peer),
            chess::Bird::Crow => format!("{}'s Duck vs Crow", spec.peer),
        };
        self.visitor_notice = Some((notice, self.schedule.tick + 5 * u64::from(FIXED_HZ)));
        self.sync_event_schedule();
        if cleared_offline_marquee {
            self.settle_surfaces();
        }
        true
    }

    /// Delivers a remote bird's action received from the peer Clock. Returns
    /// `true` if queued for the active matching two-Clock visit.
    pub fn deliver_remote_chess_move(&mut self, match_id: u64, actions: u16, action: &str) -> bool {
        let Some(visit) = &mut self.chess_visit else {
            return false;
        };
        if visit.session() != match_id || visit.remote().is_none() {
            return false;
        }
        let Some(decoded) = chess::decode_action(action) else {
            return false;
        };
        visit.push_remote_move(u32::from(actions), decoded);
        true
    }

    /// Packs up an active two-Clock chess visit when the peer packed up or
    /// disconnected, without echoing a `ChessPack` back.
    pub fn pack_remote_chess(&mut self, match_id: u64) -> bool {
        let Some(visit) = &mut self.chess_visit else {
            return false;
        };
        if visit.session() != match_id || visit.remote().is_none() {
            return false;
        }
        self.chess_pack_notified = true;
        visit.pack(chess::Ending::Next)
    }

    fn note_chess_pack_if_needed(&mut self) {
        if self.chess_pack_notified {
            return;
        }
        let Some(visit) = &self.chess_visit else {
            return;
        };
        let Some(remote) = visit.remote() else {
            return;
        };
        if (visit.packing() || visit.abandoned()) && visit.ending() != Some(chess::Ending::GameOver)
        {
            self.chess_pack_notified = true;
            self.pending_chess_net_events
                .push(ClockChessNetEvent::Pack {
                    peer: remote.peer.clone(),
                    match_id: visit.session(),
                });
        }
    }

    /// Takes the visit to the board away at once, with whatever of it is in
    /// the arena, its board and its birds, as when it is over or a resize
    /// ends it, and records how it ended. `cut_short` is why the Clock takes
    /// it away before it is over, as a resize does, if it does. The event
    /// slot it held goes into the cooldown every event's does, and Chess into
    /// its reuse delay.
    fn finish_chess_visit(&mut self, cut_short: Option<chess::Ending>) {
        if let Some(visit) = self.chess_visit.take() {
            if !self.chess_pack_notified
                && let Some(remote) = visit.remote()
                && (cut_short.is_some()
                    || visit.abandoned()
                    || visit.ending() != Some(chess::Ending::GameOver))
            {
                self.pending_chess_net_events
                    .push(ClockChessNetEvent::Pack {
                        peer: remote.peer.clone(),
                        match_id: visit.session(),
                    });
            }
            self.chess_pack_notified = false;
            self.chess_face_blend = 0.0;
            self.chess_departure = Some(visit.departure(self.simulation_tick(), cut_short));
            self.arena.release(arena::Owner::Chess);
            self.schedule.finish(ClockEventKind::Chess);
            self.sync_event_schedule();
        }
    }

    /// Where the plants' tissue rises above the ground, for a stage to keep
    /// clear of. Roots stay in the soil.
    fn plant_areas(&self) -> Vec<chess::stage::Area> {
        use engine_core::plants::Role;
        let Some(soil) = &self.soil else {
            return Vec::new();
        };
        let observation = self.plants.plants.observe();
        observation
            .tissues
            .iter()
            .filter(|tissue| tissue.role != Role::Root)
            .filter_map(|tissue| {
                let drawn = match tissue.role {
                    Role::Shoot => {
                        grass::residents::shoot_polygon(&self.plants, tissue, &observation, soil)
                    }
                    Role::Moss => grass::residents::moss_polygon(tissue, soil),
                    _ => None,
                };
                let points = match drawn {
                    Some(points) => points,
                    None => {
                        let center = soil.world_point(tissue.cell)?;
                        let half = engine_core::Vec2::splat(soil.cell() * 0.5);
                        vec![center - half, center + half]
                    }
                };
                chess::stage::Area::around(&points)
            })
            .collect()
    }

    /// The water the active event holds, if it holds any.
    fn scene_water(&self) -> Option<&engine_water::WaterWorld> {
        Self::event_water(self.active_event.as_ref())
    }

    /// The water `event` holds, if it holds any.
    fn event_water(event: Option<&ActiveEvent>) -> Option<&engine_water::WaterWorld> {
        match event {
            Some(ActiveEvent::Aquarium(event)) => Some(&event.water),
            Some(ActiveEvent::Rain(rain)) => Some(&rain.water),
            Some(ActiveEvent::Snow(event)) => Some(&event.water),
            Some(ActiveEvent::Meltdown(melt)) => Some(&melt.water),
            _ => None,
        }
    }

    pub fn spider_accounting(&self) -> spider::SpiderAccounting {
        self.spider_accounting
    }

    /// Takes the spider out of the arena with its line, its frame and its
    /// proxies, leaving every other owner as it is, and ends its visit if it
    /// was on one. False when there is none.
    pub fn remove_spider(&mut self) -> bool {
        let Some(spider) = self.spider.take() else {
            return false;
        };
        spider.remove(&mut self.arena);
        self.spider_accounting.removed += 1;
        if let Some(visit) = self.spider_visit.take() {
            self.last_spider_departure = Some((visit.visit_id(), false));
            self.schedule.retire(ClockEventKind::Spider);
        }
        self.sync_event_schedule();
        true
    }

    /// A resize ends the spider's stay, because its frame is the old view's.
    fn cancel_spider(&mut self) {
        let visit = self.spider_visit.take();
        if let Some(spider) = self.spider.take() {
            spider.remove(&mut self.arena);
            self.spider_accounting.cancelled += 1;
        }
        if let Some(visit) = visit {
            self.last_spider_departure = Some((visit.visit_id(), false));
            self.schedule.retire(ClockEventKind::Spider);
        }
    }

    /// The owners holding the arena, and a visit, which claims it at its
    /// first step and so counts from the moment it starts.
    fn arena_owners(&self) -> Vec<arena::Owner> {
        let mut owners = self.arena.owners().to_vec();
        if self.duck_visit.is_some() && !owners.contains(&arena::Owner::Visit) {
            owners.push(arena::Owner::Visit);
        }
        owners
    }

    /// The owners that would hold the arena once `kind` started, if it needs
    /// the arena at all. A visit claims it, and so does an event that shares
    /// a visit's arena. Starting an event finishes the one it replaces first,
    /// which takes a vacant arena's terrain with it. The crow replaces no
    /// event: it comes beside the one under way, and the terrain stays. Nor
    /// does a visit to the chess board, which waits for the event instead.
    fn arena_owners_for_event(&self, kind: ClockEventKind) -> Option<Vec<arena::Owner>> {
        let beside = matches!(
            kind,
            ClockEventKind::Crow | ClockEventKind::Spider | ClockEventKind::Chess
        ) || (kind == ClockEventKind::Duck
            && self.event_kind() == Some(ClockEventKind::Tanks));
        let adding = match kind {
            ClockEventKind::Duck => vec![arena::Owner::Visit],
            ClockEventKind::Spider => vec![arena::Owner::Spider],
            ClockEventKind::Crow => vec![arena::Owner::Crow],
            ClockEventKind::Chess => vec![arena::Owner::Chess],
            ClockEventKind::Tanks if self.duck_visit.is_some() => {
                vec![arena::Owner::Visit, arena::Owner::Event(kind)]
            }
            ClockEventKind::Tanks
            | ClockEventKind::Cocoa
            | ClockEventKind::CountingSheep
            | ClockEventKind::NightSky => {
                vec![arena::Owner::Event(kind)]
            }
            ClockEventKind::Santa => vec![arena::Owner::Event(kind), arena::Owner::Presents],
            ClockEventKind::Evergreen if self.grove.is_empty() => vec![
                arena::Owner::Visit,
                arena::Owner::Event(kind),
                arena::Owner::Evergreen,
            ],
            ClockEventKind::Snow | ClockEventKind::Evergreen => {
                vec![arena::Owner::Visit, arena::Owner::Event(kind)]
            }
            ClockEventKind::Aquarium
            | ClockEventKind::Explosion
            | ClockEventKind::Coins
            | ClockEventKind::Falling
            | ClockEventKind::Meltdown
                if self.duck_visit.is_some() =>
            {
                vec![arena::Owner::Visit, arena::Owner::Event(kind)]
            }
            _ => return None,
        };
        let mut owners: Vec<_> = self
            .arena_owners()
            .into_iter()
            .filter(|owner| match owner {
                // The event a preview would replace, and the vacant terrain
                // it takes with it. The crow comes beside them instead.
                arena::Owner::Event(_) => beside,
                arena::Owner::Visit => self.duck_visit.is_some() || beside,
                _ => true,
            })
            .collect();
        owners.extend(adding);
        Some(owners)
    }

    /// Physics entities that belong to an outgoing event (and any vacant arena
    /// terrain it releases) so replacement placement queries ignore them while
    /// still checking all resident geometry.
    fn outgoing_event_ids(&self) -> Vec<engine_rapier::world::PhysicsId> {
        let Some(world) = self.arena.world() else {
            return Vec::new();
        };
        let Some(active) = self.event_kind() else {
            return Vec::new();
        };
        let event_ranges = arena::Owner::Event(active).ranges();
        let vacant_ranges = if self.duck_visit.is_none() {
            arena::Owner::Visit.ranges()
        } else {
            &[]
        };
        world
            .entity_ids()
            .filter(|id| {
                let v = id.value();
                event_ranges.iter().any(|r| r.contains(&v))
                    || vacant_ranges.iter().any(|r| r.contains(&v))
            })
            .collect()
    }

    /// Why the arena would refuse to start `kind`, if it would: it has no
    /// room for what `kind` adds, or `kind` uses the floor while the resting
    /// residents do not fit the view, so that its floor would be one they do
    /// not stand on.
    pub fn event_blocked_by_arena(&self, kind: ClockEventKind) -> Option<Unavailable> {
        // The birds' board stands on the floor too, and a stage is looked for
        // on the view's floor, which the world does not have meanwhile.
        if self.arena.layout_incompatible()
            && (EVENT_CATALOG[kind as usize].uses_floor() || kind == ClockEventKind::Chess)
        {
            return Some(Unavailable::LayoutIncompatible);
        }
        if kind == ClockEventKind::CountingSheep
            && !self.event_blocked_by_sheep(kind)
            && self.sheep_course().is_none()
        {
            return Some(Unavailable::Placement);
        }
        if kind == ClockEventKind::Evergreen && self.grove.is_empty() {
            let outgoing = self.outgoing_event_ids();
            if self.seed_site_excluding(0, &outgoing).is_none() {
                return Some(Unavailable::Placement);
            }
        }
        if kind == ClockEventKind::Tanks {
            let outgoing = self.outgoing_event_ids();
            let layout = Layout::new(self.aspect_ratio());
            let seed = Some(self.schedule.next_seed(ClockEventKind::Tanks));
            let placed = if let Some(duck) = &self.duck_visit {
                events::tanks::placement_on_duck_terrain(
                    layout,
                    self.arena.world(),
                    &duck.terrain,
                    seed,
                    &outgoing,
                )
            } else {
                events::tanks::placement_excluding(layout, self.arena.world(), seed, &outgoing)
            };
            if placed.is_none() {
                return Some(Unavailable::Placement);
            }
        }
        // A visit to the board needs a stage, and a floor no stranded
        // spaceling roams. While the birds are at the board, Chess waits for
        // them as every event does.
        if kind == ClockEventKind::Chess
            && self.chess_visit.is_none()
            && (self.stranded.spaceling.is_some()
                || self.chess_stage(Layout::new(self.aspect_ratio())).is_err())
        {
            return Some(Unavailable::Placement);
        }
        let owners = self.arena_owners_for_event(kind)?;
        self.arena.admissible(&owners).err()
    }
    pub fn meltdown_state(&self) -> Option<engine_common::ClockMeltdownState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Meltdown(event) => Some(event.diagnostics()),
            _ => None,
        }
    }

    pub fn duck_state(&self) -> Option<engine_common::ClockDuckState> {
        let duck = self.duck_scene()?;
        duck.player_session().is_none().then(|| duck.diagnostics())
    }

    pub fn duck_visitor(&self) -> Option<&DuckVisitor> {
        self.duck_visit
            .as_deref()
            .and_then(events::duck::DuckEvent::visitor)
    }

    pub fn take_duck_departures(&mut self) -> Vec<DuckDeparture> {
        std::mem::take(&mut self.pending_duck_departures)
    }

    /// Whether a visiting duck from another Clock can enter through a hinged side door now.
    pub fn can_admit_visiting_duck(&self) -> bool {
        let duck_slot_free = self
            .duck_visit
            .as_deref()
            .is_none_or(events::duck::DuckEvent::is_clear_for_arrival);
        self.config.events.duck
            && !self.bedtime_quiet_active()
            && duck_slot_free
            && self.active_event.is_none()
            && !self.arena.holds(arena::Owner::Visit)
            && self.chess_visit.is_none()
            && !self.event_blocked_by_tanks(ClockEventKind::Duck)
            && !self.event_blocked_by_crow(ClockEventKind::Duck)
            && self.event_blocked_by_arena(ClockEventKind::Duck).is_none()
    }

    /// Admits a duck arriving from another Clock through the opposite hinged side door,
    /// carrying its jump personality and home identity while keeping this Clock's own world.
    pub fn admit_visiting_duck(&mut self, traveler: DuckTraveler) -> bool {
        if !self.can_admit_visiting_duck() {
            return false;
        }
        if self.duck_visit.is_some() {
            self.finish_duck_visit();
        }
        let layout = Layout::new(self.aspect_ratio());
        let seed = self.schedule.tick.wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ traveler.visit_id.rotate_left(17)
            ^ 0x434c_4f43_4b56;
        let side_door_pattern = self
            .config
            .duck_course_pattern
            .filter(|pattern| !pattern.is_2d());
        let mut duck = events::duck::DuckEvent::new_course(layout, seed, side_door_pattern);
        // Exiting the peer's right door enters this Clock's left door (direction = +1.0),
        // and exiting the peer's left door enters this Clock's right door (direction = -1.0).
        duck.face(if traveler.exited_right { 1.0 } else { -1.0 });
        duck.select_jump_profile(Some(traveler.profile));
        duck.select_direct_flap_landing(self.config.duck_direct_flap_landing);
        let notice = if traveler.returning {
            format!("Duck back from {}", traveler.from)
        } else {
            format!("Duck visiting from {}", traveler.home)
        };
        duck.set_visitor(DuckVisitor {
            home: traveler.home,
            visit_id: traveler.visit_id,
            returning: traveler.returning,
            scarf: traveler.scarf,
        });
        duck.set_visit_id(traveler.visit_id);
        assert!(
            !self.arena.holds(arena::Owner::Visit),
            "one visit holds the arena at a time"
        );
        let cleared_offline_marquee = self.clear_offline_marquee();
        self.floor.acquire_visit();
        self.duck_visit = Some(Box::new(duck));
        self.visitor_notice = Some((notice, self.schedule.tick + 3 * u64::from(FIXED_HZ)));
        self.sync_event_schedule();
        if cleared_offline_marquee {
            self.settle_surfaces();
        }
        true
    }
    pub fn marquee_state(&self) -> Option<engine_common::ClockMarqueeState> {
        self.active_marquee()
            .map(events::marquee::MarqueeEvent::diagnostics)
    }
    pub fn lamps_state(&self) -> engine_common::ClockLampsState {
        engine_common::ClockLampsState {
            output_milli: (self.lamp_output() * 1000.0).round() as u16,
            ..self.lamps.state()
        }
    }

    /// Starts `activity` on a lamp now, for previews and captures: an
    /// outage, unless the other lamp is out, a startle, a present of the
    /// digits on its side, or rest. The others need a mover, and do nothing
    /// here. Lively lamps carry the activity on; Steady ones calm it at the
    /// next step, as they calm everything.
    pub fn preview_lamp(
        &mut self,
        activity: engine_common::ClockLampActivity,
        lamp: engine_common::ClockLampSide,
    ) {
        self.lamps.preview(activity, lamp);
    }

    /// The crow with the lowest member of a visit's crows that have not
    /// left, for readers that know of only one crow.
    pub fn crow_state(&self) -> Option<engine_common::ClockCrowState> {
        self.crow_visit
            .as_ref()
            .and_then(|visit| visit.diagnostics().into_iter().next())
    }

    /// The first crow of the visit that has not left, if a crow visits.
    #[cfg(test)]
    pub(crate) fn crow(&self) -> Option<&crow::Crow> {
        self.crow_visit.as_ref().map(crow::CrowVisit::first)
    }

    /// The first crow of the visit that has not left, to change.
    #[cfg(test)]
    pub(crate) fn crow_mut(&mut self) -> Option<&mut crow::Crow> {
        self.crow_visit.as_mut().map(crow::CrowVisit::first_mut)
    }

    /// Each crow of a visit that has not left, by member.
    pub fn crow_states(&self) -> Vec<engine_common::ClockCrowState> {
        self.crow_visit
            .as_ref()
            .map_or_else(Vec::new, crow::CrowVisit::diagnostics)
    }

    /// Previews a visit of `size` crows, as previewing the Crow event does,
    /// and refused as that preview would be, but with as many crows as asked
    /// for instead of as many as the visit's seed draws. True when the visit
    /// came. This is the fixture for a visit of a known size.
    pub fn preview_crows(&mut self, size: usize) -> bool {
        assert!(
            (1..=crow::MAX_CROWS).contains(&size),
            "a visit of one to {} crows, not {size}",
            crow::MAX_CROWS
        );
        if self.crow_visit.is_some() {
            return false;
        }
        self.crow_visit_size = Some(size);
        self.preview_event(ClockEventKind::Crow);
        self.crow_visit_size = None;
        self.crow_visit.is_some()
    }

    /// The spaceling a Tanks fight's hills left behind, the flag one planted
    /// and what became of those the run has had, once it has had one.
    pub fn stranded_state(&self) -> Option<engine_common::ClockStrandedState> {
        self.stranded
            .state(self.schedule.tick, self.arena.world(), &self.grove)
    }

    /// Linear velocity (m/s) of the live stranded spaceling, when present.
    pub fn stranded_scene_velocity(&self) -> Option<[f32; 2]> {
        self.stranded.spaceling_velocity(self.arena.world())
    }

    pub fn explosion_state(&self) -> Option<engine_common::ClockExplosionState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Explosion(event) => Some(event.diagnostics()),
            _ => None,
        }
    }

    pub fn tanks_state(&self) -> Option<engine_common::ClockTanksState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Tanks(event) => Some(event.diagnostics(&self.arena)),
            _ => None,
        }
    }

    /// What a Tanks fight's contact charges took this tick, while one is
    /// under way.
    pub fn tanks_contact_times(&self) -> Option<scenario_scorched_earth::host::ContactTimes> {
        match self.active_event.as_ref()? {
            ActiveEvent::Tanks(event) => Some(event.contact_times()),
            _ => None,
        }
    }

    pub(crate) fn start_training_tanks(
        &mut self,
        case: tank_training::TankCase,
        config: scenario_scorched_earth::ScorchedConfig,
    ) -> Result<(), Unavailable> {
        let layout = Layout::new(self.aspect_ratio());
        let event = events::tanks::TanksEvent::new_training(
            &mut self.arena,
            layout,
            self.display,
            case,
            config,
        )?;
        self.floor.acquire(ClockEventKind::Tanks);
        self.active_event = Some(ActiveEvent::Tanks(Box::new(event)));
        Ok(())
    }

    pub fn coins_state(&self) -> Option<engine_common::ClockCoinsState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Coins(event) => Some(event.coins_diagnostics()),
            _ => None,
        }
    }

    pub fn event_blocked_by_crow(&self, kind: ClockEventKind) -> bool {
        (matches!(
            kind,
            ClockEventKind::Crow
                | ClockEventKind::Chess
                | ClockEventKind::Cocoa
                | ClockEventKind::Santa
                | ClockEventKind::Life
                | ClockEventKind::CountingSheep
        ) && (self.crow_visit.is_some() || self.player_crow.is_some()))
            || (kind == ClockEventKind::Crow
                && matches!(
                    self.event_kind(),
                    Some(ClockEventKind::Cocoa | ClockEventKind::Santa)
                ))
    }

    pub fn event_blocked_by_tanks(&self, kind: ClockEventKind) -> bool {
        matches!(
            kind,
            ClockEventKind::Chess | ClockEventKind::Cocoa | ClockEventKind::Santa
        ) && self.event_kind() == Some(ClockEventKind::Tanks)
    }

    /// The spider visit as Clock's state publishes it, while there is one.
    pub fn spider_state(&self) -> Option<engine_common::ClockSpiderState> {
        let (visit, spider) = (self.spider_visit.as_ref()?, self.spider.as_ref()?);
        Some(visit.diagnostics(&spider.state(&self.arena, &self.published)))
    }

    /// The spider rule, both ways: while the spider visits, every event the
    /// visit does not keep live waits for it, and another spider does; and
    /// the spider itself waits for any event it would not keep live. Ducks
    /// and crows share the arena with the spider.
    pub fn event_blocked_by_spider(&self, kind: ClockEventKind) -> bool {
        if self.spider_visit.is_some() {
            return !spider::visit::compatible_event(kind);
        }
        kind == ClockEventKind::Spider
            && self
                .event_kind()
                .is_some_and(|kind| !spider::visit::compatible_event(kind))
    }

    fn finish_spider_visit(&mut self) {
        let Some(visit) = self.spider_visit.take() else {
            return;
        };
        let departed_cleanly = !visit.failed_exit();
        self.last_spider_departure = Some((visit.visit_id(), departed_cleanly));
        if visit.failed_exit() {
            self.spider_accounting.failed_exits += 1;
        } else {
            self.spider_accounting.departed += 1;
        }
        if let Some(spider) = self.spider.take() {
            spider.remove(&mut self.arena);
        }
        self.schedule.retire(ClockEventKind::Spider);
        self.sync_event_schedule();
    }

    fn life_active(&self) -> bool {
        matches!(self.active_event, Some(ActiveEvent::Life(_)))
    }

    /// A Life preview never replaces a performance or evicts a visitor.
    /// A running visit owns the room until it returns or Next cancels it.
    pub fn event_blocked_by_life(&self, kind: ClockEventKind) -> bool {
        self.life_active() || (kind == ClockEventKind::Life && self.room_busy())
    }

    fn room_busy(&self) -> bool {
        self.active_event.is_some()
            || self.chess_visit.is_some()
            || self.duck_visit.is_some()
            || self.crow_visit.is_some()
            || self.player_crow.is_some()
            || self.spider.is_some()
            || self.stranded.spaceling.is_some()
            || self.ceiling.phase != ceiling::Phase::Closed
    }

    fn sheep_active(&self) -> bool {
        matches!(self.active_event, Some(ActiveEvent::CountingSheep(_)))
    }

    pub fn event_blocked_by_sheep(&self, kind: ClockEventKind) -> bool {
        self.sheep_active()
            || (kind == ClockEventKind::CountingSheep
                && (self.room_busy() || self.chess_invite_pending_until.is_some()))
    }

    fn calendar_active(&self) -> bool {
        matches!(self.active_event, Some(ActiveEvent::Calendar(_)))
    }

    /// A visitor cannot join a Calendar, nor can Calendar remove a visitor
    /// or interrupt another performance. Ordinary explicit replacements can
    /// give the face back first.
    pub fn calendar_block(&self, kind: ClockEventKind) -> Option<ClockCalendarBlock> {
        if self.calendar_active()
            && (Self::comes_beside(kind)
                || matches!(kind, ClockEventKind::Duck | ClockEventKind::Calendar))
        {
            return Some(ClockCalendarBlock::Active);
        }
        if kind != ClockEventKind::Calendar {
            return None;
        }
        if self.reading.and_then(ClockReading::date).is_none() {
            return Some(ClockCalendarBlock::NoDate);
        }
        if !self.viewport.fits() {
            return Some(ClockCalendarBlock::TooSmall);
        }
        (self.room_busy() || self.chess_invite_pending_until.is_some())
            .then_some(ClockCalendarBlock::Busy)
    }

    pub fn calendar_state(&self) -> Option<engine_common::ClockCalendarState> {
        match &self.active_event {
            Some(ActiveEvent::Calendar(event)) => Some(event.diagnostics()),
            _ => None,
        }
    }

    pub fn night_sky_state(&self) -> Option<engine_common::ClockNightSkyState> {
        match &self.active_event {
            Some(ActiveEvent::NightSky(event)) => Some(event.diagnostics()),
            _ => None,
        }
    }

    fn sync_calendar(&mut self) {
        if let Some(ActiveEvent::Calendar(event)) = &mut self.active_event {
            if let Some(reading) = self.reading
                && reading.date().is_some()
                && self.viewport.fits()
            {
                event.sync(
                    reading,
                    self.config.time_format,
                    self.config.week_start,
                    self.viewport,
                );
            } else {
                self.finish_event();
            }
        }
    }

    fn event_blocked(&self, kind: ClockEventKind) -> bool {
        self.event_blocked_by_life(kind)
            || self.event_blocked_by_sheep(kind)
            || self.calendar_block(kind).is_some()
            || self.events_blocked_by_chess()
            || self.event_blocked_by_tanks(kind)
            || self.event_blocked_by_duck(kind)
            || self.event_blocked_by_crow(kind)
            || self.event_blocked_by_spider(kind)
            || self.event_blocked_by_arena(kind).is_some()
            || kind == ClockEventKind::Grass && self.ceiling.phase != ceiling::Phase::Closed
            || kind == ClockEventKind::Chess && self.chess_refusal().is_some()
            || self.event_blocked_by_unknown_time(kind)
    }

    /// While the time is unknown, an event that works on the digits waits for
    /// it (#257). Visitors and the rest of the scene carry on.
    pub fn event_blocked_by_unknown_time(&self, kind: ClockEventKind) -> bool {
        self.time_unknown && EVENT_CATALOG[kind as usize].effect.waits_for_the_time()
    }

    /// Whether the clock has word on the time: a reading, or that there's
    /// none it can trust.
    fn heard_the_time(&self) -> bool {
        self.reading.is_some() || self.time_unknown
    }

    /// While the time is unknown, whether every enabled event waits for it.
    fn every_enabled_event_waits_for_the_time(&self) -> bool {
        let mut enabled = ClockEventKind::ALL
            .into_iter()
            .filter(|kind| self.config.events.enabled(*kind))
            .peekable();
        enabled.peek().is_some() && enabled.all(|kind| self.event_blocked_by_unknown_time(kind))
    }

    /// The crow leaves the arena with its perches.
    fn finish_crow_visit(&mut self) {
        if let Some(visit) = self.crow_visit.take() {
            self.last_crow_departures = Some((visit.visit_id(), visit.departed_physically()));
            if let Some(ActiveEvent::Tanks(tanks)) = &mut self.active_event {
                tanks.clear_crow_perches(&mut self.arena);
            }
            self.arena.release(arena::Owner::Crow);
            self.schedule.retire(ClockEventKind::Crow);
            self.sync_event_schedule();
        }
    }

    /// A resize ends a stranded spaceling's stay at once, and takes the flag
    /// with the block it stood on.
    fn clear_stranded(&mut self) {
        if let Some(world) = self.arena.held_mut(arena::Owner::Evergreen) {
            self.stranded.clear_ledges(world);
        }
        self.stranded.flag = None;
        self.stranded.monument = None;
        self.stranded.recovery_drop = None;
        if self.stranded.spaceling.is_some() {
            let world = self
                .arena
                .held_mut(arena::Owner::Stranded)
                .expect("the stranded pilot holds the arena");
            self.stranded.end(world, stranded::Gone::Cleared);
            self.arena.release(arena::Owner::Stranded);
        } else if self.arena.held_mut(arena::Owner::Stranded).is_some() {
            self.arena.release(arena::Owner::Stranded);
        }
    }

    /// A swimmer enters the basins. Runoff waiting to drip off a digit
    /// stays on that surface even as a pilot flies past it.
    fn stranded_pools(event: Option<&ActiveEvent>) -> &[engine_water::Pool] {
        match event {
            Some(ActiveEvent::Rain(rain)) => rain.floor_pools(),
            _ => Self::event_water(event).map_or(&[], engine_water::WaterWorld::pools),
        }
    }

    /// What a stranded spaceling goes by, apart from the surfaces and pools.
    fn stranded_view(&self) -> stranded::Surroundings<'static> {
        let event = self.event_kind();
        let ordinary = self.duck_visit.is_none() && !self.arena.holds(arena::Owner::Visit);
        stranded::Surroundings {
            surfaces: &[],
            pools: &[],
            rain_step: None,
            event,
            // A course, an open drain or an event's own panels are not the
            // floor it walks, nor are a fight's hills over it.
            floor: ordinary
                && self.floor.mode() == engine_common::ClockFloorMode::Closed
                && event != Some(ClockEventKind::Tanks),
            // A storm leases a visit's panels even without a duck.
            snow_panels: matches!(self.active_event, Some(ActiveEvent::Snow(_)))
                && self
                    .arena
                    .vacant
                    .as_ref()
                    .is_some_and(|terrain| terrain.responsive_floor().is_some()),
            rain_panels: matches!(&self.active_event, Some(ActiveEvent::Rain(rain))
                if rain.responsive_floor().is_some()),
            // An open drain leaves it a bank on either side.
            drain: (ordinary && self.floor.mode() == engine_common::ClockFloorMode::DrainOpen)
                .then(|| Layout::new(self.aspect_ratio()).drain_half_width()),
            falling: self
                .arena
                .holds(arena::Owner::Event(ClockEventKind::Falling)),
            // The crow at the chess board never comes while a spaceling is
            // stranded, so the crows that visit the face are all it meets.
            birds: {
                let mut birds = [None; stranded::BIRDS];
                if let Some(visit) = &self.crow_visit {
                    for (bird, crow) in birds.chunks_exact_mut(2).zip(visit.crows()) {
                        bird[0] = Some(crow.position);
                        bird[1] = crow.destination();
                    }
                }
                birds
            },
            digits: self.display.digits,
            tick: self.schedule.tick,
            grove: &[],
        }
    }

    /// Takes the spaceling a Tanks fight's hills leave behind as they begin
    /// to withdraw: from then it is a visitor with its own claim on the
    /// arena. The arena keeps the room for one.
    fn take_strand(&mut self, layout: Layout) {
        let Some(ActiveEvent::Tanks(event)) = &mut self.active_event else {
            return;
        };
        let Some(strand) = event.strand.take() else {
            return;
        };
        let mut owners = self.arena.owners().to_vec();
        if !owners.contains(&arena::Owner::Stranded) {
            owners.push(arena::Owner::Stranded);
        }
        if self.stranded.spaceling.is_some() || self.arena.admit(&owners).is_err() {
            return;
        }
        let around = stranded::Surroundings {
            surfaces: &self.published,
            pools: Self::stranded_pools(self.active_event.as_ref()),
            ..self.stranded_view()
        };
        let world = self.arena.ensure_resident(arena::Owner::Stranded, layout);
        self.stranded
            .admit(world, layout, strand, self.schedule.event_id, around);
    }

    /// The stranded spaceling's tick after the arena's step, or, between
    /// ticks, its look at what has changed around it. Its stay over, it
    /// leaves the arena with its perch. The flag stands until its block goes.
    fn update_stranded(&mut self, advance: bool) {
        let layout = Layout::new(self.aspect_ratio());
        self.stranded.tend_flag(layout, &self.published);
        if let Some(world) = self.arena.held_mut(arena::Owner::Evergreen) {
            self.stranded
                .tend_ledges(world, layout, &self.published, &self.grove);
        }
        if self.stranded.spaceling.is_none() && self.stranded.monument.is_none() {
            return;
        }
        let around = stranded::Surroundings {
            grove: &self.grove,
            surfaces: &self.published,
            pools: Self::stranded_pools(self.active_event.as_ref()),
            rain_step: match &self.active_event {
                Some(ActiveEvent::Rain(rain)) if advance => Some(rain),
                _ => None,
            },
            ..self.stranded_view()
        };
        let world = self
            .arena
            .held_mut(arena::Owner::Stranded)
            .expect("the stranded spaceling's claim keeps a world");
        if advance {
            let gone = self.stranded.step(world, around);
            self.stranded.step_monument(world, layout);
            self.stranded
                .finish_monument_timber_cut(world, &mut self.grove);
            if let Some(pilot) = &mut self.stranded.spaceling {
                pilot.finish_cut(world, &mut self.grove);
                pilot.finish_plank(world, &mut self.grove);
            }
            for tree in &mut self.grove {
                tree.prune_missing_offcuts(world);
            }
            if let Some(x) = self.stranded.take_burial() {
                self.bury_stranded(x);
            }
            if gone && self.stranded.monument.is_none() {
                self.arena.release(arena::Owner::Stranded);
            }
        } else if let Some(spaceling) = &mut self.stranded.spaceling {
            spaceling.synchronize(world, around);
        }
    }

    /// A dead spaceling's remains turn to dirt in the floor's soil at `x`, or
    /// as near it as the floor shows where a side of the frame hides `x`: in
    /// the column there and those beside it, wherever the floor holds soil.
    /// Where the middle one took dirt, a grass seed takes root in it while
    /// Grass is on and no grass grows yet: as the Grass event's seeds, it is
    /// the clock's grass while it lives.
    fn bury_stranded(&mut self, x: f32) {
        let layout = Layout::new(self.aspect_ratio());
        // The soil's cell, or the one soil made now would have.
        let cell = self
            .soil
            .as_ref()
            .map_or(grass::SOIL_CELL_SIZE, grass::SoilHabitat::cell);
        let reach = stranded::REMAINS_REACH as f32 * cell;
        // A blow can throw its remains against a wall, under the frame.
        let inset = layout.frame_width + reach + cell;
        let x = x.clamp(layout.bounds_min.x + inset, layout.bounds_max.x - inset);
        self.admit_soil_where(|site| site.min.x - reach <= x && x < site.max.x + reach);
        let Some(soil) = &self.soil else {
            return;
        };
        let column = soil.column_at(x);
        let dirt = soil
            .terrain()
            .cell(engine_terrain::CellCoord::new(
                column,
                grass::SOIL_DEPTH_CELLS as i32 - 1,
            ))
            .is_some_and(|cell| cell.material == grass::CLOCK_DIRT);
        if dirt && self.config.events.grass && self.plants.grass_tissues() == 0 {
            // The plants refuse it when they have no room for it.
            let _ = self.plant_grass(column);
        }
    }

    pub fn sheep_state(&self) -> Option<engine_common::ClockSheepState> {
        match &self.active_event {
            Some(ActiveEvent::CountingSheep(visit)) => Some(visit.diagnostics(false)),
            _ => self.last_sheep.clone(),
        }
    }

    pub fn life_state(&self) -> Option<engine_common::ClockLifeState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Life(event) => Some(event.diagnostics()),
            _ => None,
        }
    }

    pub fn cell_swap_state(&self) -> Option<engine_common::ClockCellSwapState> {
        match self.active_event.as_ref()? {
            ActiveEvent::CellSwap(event) => Some(event.diagnostics()),
            _ => None,
        }
    }
    pub fn digit_slide_state(&self) -> Option<engine_common::ClockDigitSlideState> {
        match self.active_event.as_ref()? {
            ActiveEvent::DigitSlide(event) => Some(event.diagnostics()),
            _ => None,
        }
    }
    pub fn slot_machine_state(&self) -> Option<engine_common::ClockSlotMachineState> {
        match self.active_event.as_ref()? {
            ActiveEvent::SlotMachine(event) => Some(event.diagnostics()),
            _ => None,
        }
    }
    pub fn can_trigger_event(&self) -> bool {
        self.heard_the_time() && self.lifecycle() == EventLifecycle::Idle
    }

    /// Whether `kind` can be triggered right now, honoring Clock's co-staging
    /// contract (`Crow` and `Spider` come beside compatible active events and
    /// visits; `Duck` can enter beside an active `Crow` or `Spider` even during
    /// the brief post-admission cooldown).
    pub fn can_trigger_event_kind(&self, kind: ClockEventKind) -> bool {
        if !self.heard_the_time() || self.event_blocked(kind) {
            return false;
        }
        if matches!(kind, ClockEventKind::Crow | ClockEventKind::Spider) {
            return true;
        }
        if kind == ClockEventKind::Duck {
            return matches!(
                self.lifecycle(),
                EventLifecycle::Idle | EventLifecycle::Cooldown
            ) || self.event_kind() == Some(ClockEventKind::Tanks);
        }
        self.lifecycle() == EventLifecycle::Idle
    }

    /// Triggers an event with optional director staging parameters (`crow_count`
    /// for `Crow`, `flat_stage` and `entry_right` for `Duck`).
    pub fn trigger_staged_event(
        &mut self,
        kind: ClockEventKind,
        crow_count: Option<u8>,
        flat_stage: bool,
        entry_right: Option<bool>,
    ) -> bool {
        // Explicit director staging may start a timed event (e.g. Tanks) on
        // the same tick after admitting a resident visitor (e.g. Crow) whose
        // admission leaves `active_event == None` in `Cooldown`.
        let staged_admissible = self.can_trigger_event_kind(kind)
            || (self.heard_the_time()
                && !self.event_blocked(kind)
                && self.active_event.is_none()
                && self.lifecycle() == EventLifecycle::Cooldown);
        if !staged_admissible {
            self.trigger_event(kind);
            return false;
        }
        // Reject an incompatible entrance-side override when reclaiming an
        // asymmetric leased course (e.g. Tanks fighting on a departed Duck's
        // asymmetric course) rather than silently spawning on the wrong side.
        if kind == ClockEventKind::Duck
            && let Some(vacant) = self.arena.vacant.as_ref()
            && !events::duck::DuckEvent::vacant_accepts_entry_right(vacant, entry_right)
        {
            return false;
        }
        self.crow_visit_size = (kind == ClockEventKind::Crow)
            .then_some(crow_count)
            .flatten()
            .map(|n| usize::from(n).clamp(1, crow::MAX_CROWS));
        self.duck_flat_stage_next = kind == ClockEventKind::Duck && flat_stage;
        self.duck_entry_right_next = (kind == ClockEventKind::Duck)
            .then_some(entry_right)
            .flatten();
        if matches!(kind, ClockEventKind::Santa | ClockEventKind::NewYear) {
            self.start_preview(kind);
        } else {
            self.start_event(kind);
        }
        self.crow_visit_size = None;
        self.duck_flat_stage_next = false;
        self.duck_entry_right_next = None;
        true
    }

    /// The live ledger, or the last one closed by completion or interruption.
    pub fn snow_state(&self) -> Option<engine_common::ClockSnowState> {
        match &self.active_event {
            Some(ActiveEvent::Snow(snow)) => Some(snow.diagnostics()),
            _ => self.last_snow,
        }
    }

    pub fn rain_state(&self) -> Option<engine_common::ClockRainState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Rain(event) => Some(event.diagnostics()),
            _ => None,
        }
    }

    pub fn aquarium_state(&self) -> Option<engine_common::ClockAquariumState> {
        match self.active_event.as_ref()? {
            ActiveEvent::Aquarium(event) => Some(event.diagnostics()),
            _ => None,
        }
    }

    fn trigger_event(&mut self, kind: ClockEventKind) {
        if self.can_trigger_event() && !self.event_blocked(kind) {
            if matches!(kind, ClockEventKind::Santa | ClockEventKind::NewYear) {
                self.start_preview(kind);
            } else {
                self.start_event(kind);
            }
        } else if self.event_blocked_by_unknown_time(kind) {
            self.refuse_while_time_unknown();
        } else if kind == ClockEventKind::Tanks {
            let notice = self.event_blocked_by_arena(kind).map_or(
                "Tanks is waiting for the current visitor or event",
                Unavailable::notice,
            );
            self.event_notice = Some((notice, self.schedule.tick + 120));
        } else if kind == ClockEventKind::Chess
            && let Err(refusal) = self.chess_admission()
        {
            // Turned away for a reason of the visit's own, which the run
            // keeps.
            self.note_chess_refusal(refusal);
        }
    }

    /// Why an event on the digits doesn't start while the face shows `--:--`.
    const TIME_UNKNOWN_NOTICE: &'static str = "Digit events wait until the clock knows the time";

    /// Says why a request did nothing, if the time is unknown.
    fn refuse_while_time_unknown(&mut self) {
        if self.time_unknown {
            self.event_notice = Some((
                Self::TIME_UNKNOWN_NOTICE,
                self.schedule.tick + 2 * u64::from(FIXED_HZ),
            ));
        }
    }

    fn preview_event(&mut self, kind: ClockEventKind) {
        // A visit to the board that is turned away leaves a record of why,
        // for the same reason the notice gives.
        if kind == ClockEventKind::Chess
            && self.heard_the_time()
            && !self.event_blocked_by_unknown_time(kind)
            && let Err(refusal) = self.chess_admission()
        {
            self.note_chess_refusal(refusal);
        }
        match self.event_refusal(kind) {
            None => self.begin_preview(kind),
            Some(refusal) => self.refuse_preview(kind, refusal),
        }
    }

    /// Why the deliberate preview of `kind` cannot start now, if it cannot.
    /// It changes nothing, so a menu can ask it of every event.
    pub(crate) fn event_refusal(&self, kind: ClockEventKind) -> Option<ActivityRefusal> {
        if self.event_blocked_by_unknown_time(kind) {
            return Some(ActivityRefusal::TimeUnknown);
        }
        if !self.heard_the_time() {
            return Some(ActivityRefusal::NoTime);
        }
        // The birds at the chess board have the scene to themselves, and no
        // preview takes it from them.
        if let Some(visit) = &self.chess_visit {
            return Some(ActivityRefusal::ChessVisit {
                packing: visit.packing(),
            });
        }
        // Chess waits for everyone else to go, the event under way among
        // them: a preview of it replaces nothing.
        if kind == ClockEventKind::Chess
            && let Some(refusal) = self.chess_refusal()
        {
            return Some(ActivityRefusal::Chess(refusal));
        }
        if self.event_blocked_by_tanks(kind) {
            return Some(ActivityRefusal::Tanks);
        }
        if kind == ClockEventKind::Grass && !self.config.events.grass {
            return Some(ActivityRefusal::GrassOff);
        }
        if kind == ClockEventKind::Grass && self.ceiling.phase != ceiling::Phase::Closed {
            return Some(ActivityRefusal::CeilingOpen);
        }
        if self.event_blocked_by_crow(kind) {
            return Some(ActivityRefusal::Crow);
        }
        if self.event_blocked_by_spider(kind) {
            return Some(if self.spider_visit.is_some() {
                ActivityRefusal::SpiderVisiting
            } else {
                ActivityRefusal::SpiderWaits
            });
        }
        if self.event_blocked_by_duck(kind) {
            return Some(match self.player_duck_session() {
                Some((_, seat)) => ActivityRefusal::PlayerDuck(seat),
                None => ActivityRefusal::Duck,
            });
        }
        if let Some(block) = self.calendar_block(kind) {
            return Some(ActivityRefusal::Calendar(block));
        }
        if self.event_blocked_by_life(kind) {
            return Some(if self.life_active() {
                ActivityRefusal::Life
            } else {
                ActivityRefusal::LifeWaits
            });
        }
        if self.event_blocked_by_sheep(kind) {
            return Some(if self.sheep_active() {
                ActivityRefusal::Sheep
            } else {
                ActivityRefusal::SheepWaits
            });
        }
        // The arena refuses before anything changes, the event this one
        // would replace included.
        match self.event_blocked_by_arena(kind) {
            Some(Unavailable::Placement) if kind == ClockEventKind::CountingSheep => {
                Some(ActivityRefusal::SheepCourse)
            }
            other => other.map(ActivityRefusal::Arena),
        }
    }

    /// Says over the scene why the preview of `kind` did not start.
    fn refuse_preview(&mut self, kind: ClockEventKind, refusal: ActivityRefusal) {
        let soon = self.schedule.tick + 2 * u64::from(FIXED_HZ);
        let notice = match refusal {
            // Nothing is said before the clock has word on the time.
            ActivityRefusal::NoTime => return,
            ActivityRefusal::TimeUnknown => return self.refuse_while_time_unknown(),
            ActivityRefusal::GrassOff | ActivityRefusal::CeilingOpen => {
                self.grass_refusal = Some(refusal.text());
                return;
            }
            ActivityRefusal::Tanks | ActivityRefusal::Crow => {
                (refusal.text(), self.schedule.tick + 120)
            }
            ActivityRefusal::SpiderVisiting if kind == ClockEventKind::Spider => {
                ("Spider is already visiting", soon)
            }
            ActivityRefusal::Duck => ("Wait for the duck, or take control and dismiss it", soon),
            ActivityRefusal::PlayerDuck(_) => ("Dismiss your duck to preview this event", soon),
            ActivityRefusal::Arena(_) => {
                self.arena.count_refusal();
                (refusal.text(), soon)
            }
            _ => (refusal.text(), soon),
        };
        self.event_notice = Some(notice);
    }

    /// Starts the deliberate preview of `kind`, which nothing refuses. It
    /// replaces the event under way, including its temporary physics and
    /// appearance, but keeps the instance, clock and event IDs. A visitor
    /// comes in beside whatever is running, and the birds come to the board
    /// only when nothing is.
    fn begin_preview(&mut self, kind: ClockEventKind) {
        let joins_tanks =
            kind == ClockEventKind::Duck && self.event_kind() == Some(ClockEventKind::Tanks);
        if !Self::comes_beside(kind) && !joins_tanks {
            self.finish_event();
        }
        self.start_preview(kind);
    }

    fn next_event(&mut self) {
        if self.life_active() || self.sheep_active() || self.calendar_active() {
            self.finish_event();
            return;
        }
        // Cycling with Calendar as the only choice is a Calendar request,
        // including when a visit, open ceiling or missing date prevents it.
        if self.config.events.calendar
            && ClockEventKind::ALL
                .into_iter()
                .all(|kind| kind == ClockEventKind::Calendar || !self.config.events.enabled(kind))
        {
            self.preview_event(ClockEventKind::Calendar);
            return;
        }
        // Next sends the birds at the chess board home, and nothing else
        // starts until they and their board have gone. Another Next while
        // they pack up only says so.
        if self.chess_visit.is_some() {
            self.pack_chess_visit(chess::Ending::Next);
            self.event_notice = self
                .chess_notice()
                .map(|notice| (notice, self.schedule.tick + 2 * u64::from(FIXED_HZ)));
            return;
        }
        // With only events on the digits enabled, nothing can start while the
        // time is unknown; Next says so and leaves an open ceiling be.
        if self.every_enabled_event_waits_for_the_time() {
            self.refuse_while_time_unknown();
            return;
        }
        // Cycling normally closes an open ceiling. That must not turn a
        // blocked Calendar into the chosen event in the same action.
        let ceiling_open = self.ceiling.phase != ceiling::Phase::Closed;
        self.cancel_ceiling();
        if !self.heard_the_time() {
            return;
        }
        let kinds = ClockEventKind::ALL;
        let start = self.last_started_event.map_or(0, |kind| kind as usize + 1);
        let next = (0..kinds.len())
            .map(|offset| kinds[(start + offset) % kinds.len()])
            .find(|kind| {
                self.config.events.enabled(*kind)
                    && !(ceiling_open && *kind == ClockEventKind::Calendar)
                    && !self.event_blocked(*kind)
            });
        let message = if let Some(kind) = next {
            // The preview path owns cancellation/restoration for every event.
            // Manual cycling ignores automatic cooldowns, not enabled switches.
            self.preview_event(kind);
            kind.label()
        } else if self.duck_visit.is_some()
            && ClockEventKind::ALL
                .into_iter()
                .any(|kind| self.config.events.enabled(kind))
        {
            "Waiting for the duck to leave"
        } else if ClockEventKind::ALL
            .into_iter()
            .any(|kind| self.config.events.enabled(kind) && self.event_blocked_by_crow(kind))
        {
            "Crow is already visiting"
        } else if self.event_kind() == Some(ClockEventKind::Tanks)
            && ClockEventKind::ALL
                .into_iter()
                .any(|kind| self.config.events.enabled(kind) && self.event_blocked_by_tanks(kind))
        {
            "Tanks are active"
        } else if self.spider_visit.is_some()
            && ClockEventKind::ALL
                .into_iter()
                .any(|kind| self.config.events.enabled(kind))
        {
            "Spider is visiting"
        } else if let Some(unavailable) = ClockEventKind::ALL
            .into_iter()
            .filter(|kind| self.config.events.enabled(*kind))
            .find_map(|kind| self.event_blocked_by_arena(kind))
        {
            unavailable.notice()
        } else {
            "No events enabled"
        };
        self.event_notice = Some((message, self.schedule.tick + 2 * u64::from(FIXED_HZ)));
    }

    fn start_event(&mut self, kind: ClockEventKind) {
        self.start_event_from(kind, None, false);
    }

    /// A person asked for this one. Only the admission knows that, so events
    /// that report it cannot infer it from the absence of a previous reading.
    fn start_preview(&mut self, kind: ClockEventKind) {
        self.start_event_from(kind, None, true);
    }

    fn start_event_from(
        &mut self,
        kind: ClockEventKind,
        previous_display: Option<DisplaySnapshot>,
        preview: bool,
    ) {
        debug_assert!(!self.event_blocked(kind));
        self.clear_offline_marquee();
        self.last_started_event = Some(kind);
        self.event_notice = None;
        if kind == ClockEventKind::Crow {
            let seed = self.schedule.admit_resident(kind);
            let layout = Layout::new(self.aspect_ratio());
            let mut owners = self.arena_owners();
            owners.push(arena::Owner::Crow);
            match self.arena.admit(&owners) {
                Ok(()) => {
                    let standing = self.active_tanks_standing();
                    let spider = self.spider_body_position();
                    let visit = crow::CrowVisit::new(
                        layout,
                        seed,
                        self.schedule.event_id,
                        self.crow_visit_size
                            .unwrap_or_else(|| crow::visit_size(seed)),
                        self.config.crow_water_tolerance,
                        &self.segments,
                        self.event_kind(),
                        standing,
                        spider,
                    );
                    visit.enter(self.arena.claim_resident(arena::Owner::Crow, layout));
                    self.crow_visit = Some(visit);
                }
                Err(unavailable) => {
                    // Nothing of the crow stays, and the reuse delay runs as
                    // after a visit.
                    self.event_notice = Some((
                        unavailable.notice(),
                        self.schedule.tick + 2 * u64::from(FIXED_HZ),
                    ));
                }
            }
            self.sync_event_schedule();
            return;
        }
        if kind == ClockEventKind::Spider {
            let seed = self.schedule.admit_resident(kind);
            let layout = Layout::new(self.aspect_ratio());
            match self.admit_spider(spider::SpiderFixture::visit_start(layout)) {
                Ok(()) => {
                    self.spider_visit = Some(spider::visit::SpiderVisit::new(
                        layout,
                        seed,
                        self.schedule.event_id,
                    ));
                }
                Err(refusal) => {
                    // Nothing of the spider stays, and the reuse delay runs
                    // as after a visit.
                    self.event_notice = Some((
                        refusal.notice(),
                        self.schedule.tick + 2 * u64::from(FIXED_HZ),
                    ));
                }
            }
            self.sync_event_schedule();
            return;
        }
        if kind == ClockEventKind::Chess {
            if self.has_clock_peers {
                match self.chess_admission() {
                    Ok(_) => {
                        self.chess_invite_pending_until =
                            Some(self.schedule.tick + 2 * u64::from(FIXED_HZ));
                        self.pending_chess_net_events
                            .push(ClockChessNetEvent::InviteRequested);
                    }
                    Err(refusal) => {
                        if matches!(refusal, chess::Refusal::Arena(_)) {
                            self.arena.count_refusal();
                        }
                        self.note_chess_refusal(refusal);
                        self.event_notice = Some((
                            refusal.notice(),
                            self.schedule.tick + 2 * u64::from(FIXED_HZ),
                        ));
                    }
                }
                return;
            }
            // The visit comes, and holds the event slot until the birds and
            // their board have gone.
            if let Err(refusal) = self.admit_chess_visit() {
                self.event_notice = Some((
                    refusal.notice(),
                    self.schedule.tick + 2 * u64::from(FIXED_HZ),
                ));
            }
            return;
        }
        if !ceiling::compatible_event(kind) {
            self.retire_ceiling_for_event();
        }
        self.chess_face_blend = 0.0;
        if kind == ClockEventKind::Calendar {
            self.schedule.start(kind);
            self.active_event = Some(ActiveEvent::Calendar(Box::new(
                events::month::Calendar::new(
                    self.reading.expect("Calendar needs a dated reading"),
                    self.config.time_format,
                    self.config.week_start,
                    self.viewport,
                ),
            )));
            return;
        }
        if kind == ClockEventKind::CountingSheep {
            let course = self.sheep_course().expect("a clear course at admission");
            let layout = Layout::new(self.aspect_ratio());
            let seed = self.schedule.start(kind);
            self.floor.acquire(kind);
            self.last_sheep = None;
            self.active_event = Some(ActiveEvent::CountingSheep(Box::new(
                events::sheep::Visit::new(&mut self.arena, layout, course, seed),
            )));
            return;
        }
        if kind == ClockEventKind::Life {
            self.settle_surfaces();
            let seed = self.schedule.next_seed(kind);
            let event = Box::new(events::life::LifeEvent::capture(self, seed));
            self.schedule.start(kind);
            self.random_afterglow = render::random_afterglow(seed);
            self.active_event = Some(ActiveEvent::Life(event));
            return;
        }
        if kind == ClockEventKind::Duck {
            let layout = Layout::new(self.aspect_ratio());
            let joining_tanks = matches!(self.active_event, Some(ActiveEvent::Tanks(_)));
            let seed = if joining_tanks {
                self.schedule.admit_resident(kind)
            } else {
                self.schedule.start(kind)
            };
            self.random_afterglow = render::random_afterglow(seed);
            let mut duck = if let Some(ActiveEvent::Tanks(tanks)) = &self.active_event {
                if tanks.has_own_terrain() {
                    let door_y = self
                        .arena
                        .world()
                        .map_or([layout.floor_y; 2], |w| tanks.door_heights(w));
                    let mut d = events::duck::DuckEvent::new_tanks_visit(layout, seed, door_y);
                    if let Some(entry_right) = self.duck_entry_right_next {
                        d.face(if entry_right { -1.0 } else { 1.0 });
                    }
                    d
                } else if let Some(d) = events::duck::DuckEvent::rejoin_visit(
                    &mut self.arena,
                    1.0,
                    self.duck_entry_right_next,
                ) {
                    d
                } else {
                    let mut d = events::duck::DuckEvent::new_flat_stage(layout, seed);
                    if let Some(entry_right) = self.duck_entry_right_next {
                        d.face(if entry_right { -1.0 } else { 1.0 });
                    }
                    d
                }
            } else {
                let mut d = if self.duck_flat_stage_next {
                    events::duck::DuckEvent::new_flat_stage(layout, seed)
                } else {
                    events::duck::DuckEvent::new_course(
                        layout,
                        seed,
                        self.config.duck_course_pattern,
                    )
                };
                if let Some(entry_right) = self.duck_entry_right_next {
                    // Entering from the right means travelling left (`direction = -1.0`);
                    // entering from the left means travelling right (`direction = +1.0`).
                    d.face(if entry_right { -1.0 } else { 1.0 });
                }
                d
            };
            duck.set_visit_id(self.schedule.event_id);
            duck.select_jump_profile(self.config.duck_jump_profile);
            duck.select_direct_flap_landing(self.config.duck_direct_flap_landing);
            if !duck.arena_claimed() {
                assert!(
                    !self.arena.holds(arena::Owner::Visit),
                    "one visit holds the arena at a time"
                );
            }
            self.floor.acquire_visit();
            self.duck_visit = Some(Box::new(duck));
            if !joining_tanks {
                // Admission uses the ordinary cadence/cooldown, but does not hold
                // the timed-event slot for the actor's entire 35-second visit.
                self.schedule.finish(kind);
            }
            self.sync_event_schedule();
            return;
        }
        let seed = self.schedule.start(kind);
        self.random_afterglow = render::random_afterglow(seed);
        if kind == ClockEventKind::Grass && self.config.events.grass && self.ceiling.start(seed) {
            self.ceiling.preview = preview;
            self.plan_ceiling_material();
            // Delivery belongs to the aperture, not the short notice event.
            self.event_notice = Some(("Ceiling opening", self.schedule.tick + 360));
        }
        let layout = Layout::new(self.aspect_ratio());
        if kind == ClockEventKind::Tanks {
            let result = if let Some(duck) = self.duck_visit.as_deref_mut() {
                events::tanks::TanksEvent::new_on_duck_terrain(
                    &mut self.arena,
                    duck,
                    layout,
                    self.display,
                    seed,
                )
            } else {
                events::tanks::TanksEvent::new(&mut self.arena, layout, self.display, seed)
            };
            match result {
                Ok(event) => {
                    if self.duck_visit.is_some() {
                        self.floor.acquire_visit_event(kind);
                    } else {
                        self.floor.acquire(kind);
                    }
                    self.active_event = Some(ActiveEvent::Tanks(Box::new(event)));
                }
                Err(reason) => {
                    self.schedule.finish(kind);
                    self.event_notice = Some((reason.notice(), self.schedule.tick + 120));
                }
            }
            self.sync_event_schedule();
            return;
        }
        if matches!(kind, ClockEventKind::Snow | ClockEventKind::Evergreen) {
            use events::snow::Start;
            let start = if kind == ClockEventKind::Snow {
                Start::Snow
            } else if !self.grove.is_empty() {
                Start::Resident
            } else {
                match self.plant_evergreen(seed) {
                    Ok(growth) => Start::Seed(growth),
                    Err(reason) => {
                        self.schedule.finish(kind);
                        self.event_notice = Some((reason.notice(), self.schedule.tick + 120));
                        self.sync_event_schedule();
                        return;
                    }
                }
            };
            if self.duck_visit.is_some() {
                self.floor.acquire_visit_event(kind);
            } else {
                self.floor.acquire(kind);
            }
            let december = self
                .reading
                .and_then(ClockReading::date)
                .is_some_and(|d| d.month() == 12);
            for tree in &mut self.grove {
                tree.catch_snow(self.arena.world_mut().unwrap(), true);
            }
            self.last_snow = None;
            self.active_event = Some(ActiveEvent::Snow(Box::new(events::snow::Snow::new(
                start,
                self.config.snow_amount,
                december,
                &mut self.arena,
                self.duck_visit.as_deref_mut(),
                layout,
                seed,
                self.display,
                &mut self.segments,
            ))));
            return;
        }
        if kind == ClockEventKind::NightSky {
            self.active_event = Some(ActiveEvent::NightSky(Box::new(
                events::night_sky::NightSkyEvent::new(&mut self.arena, layout, seed),
            )));
            return;
        }
        if kind == ClockEventKind::Cocoa {
            let evergreen_xs: Vec<f32> = self
                .arena
                .world()
                .map(|world| {
                    self.grove
                        .iter()
                        .filter_map(|tree| world.motion(tree.ball()).map(|m| m.position.x))
                        .collect()
                })
                .unwrap_or_default();
            self.floor.acquire(kind);
            self.active_event = Some(ActiveEvent::Cocoa(Box::new(
                events::cocoa::CocoaVisit::new(&mut self.arena, layout, seed, &evergreen_xs),
            )));
            return;
        }
        if kind == ClockEventKind::Santa {
            self.presents.clear(&mut self.arena);
            let evergreens: Vec<(f32, usize)> = self
                .arena
                .world()
                .map(|world| {
                    self.grove
                        .iter()
                        .filter_map(|tree| {
                            let x = world.motion(tree.ball())?.position.x;
                            Some((x, tree.summary().live_wood))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let placed_on = self.reading.and_then(ClockReading::date);
            self.floor.acquire(kind);
            self.active_event = Some(ActiveEvent::Santa(Box::new(
                events::santa::SantaVisit::new(
                    &mut self.arena,
                    layout,
                    seed,
                    &evergreens,
                    placed_on,
                ),
            )));
            return;
        }
        if kind == ClockEventKind::NewYear {
            self.floor.acquire(kind);
            for slot in 0..DIGIT_SLOT_COUNT {
                self.surfaces
                    .hold_empty(slot, digit_surfaces::Retirement::Replaced);
            }
            let event = events::new_year::NewYearEvent::new(
                layout,
                seed,
                self.reading,
                self.display.font,
                preview,
            );
            if !preview && event.in_show() {
                self.new_year_celebrated_year = Some(event.target_year);
            }
            self.active_event = Some(ActiveEvent::NewYear(Box::new(event)));
            return;
        }
        if kind == ClockEventKind::Rain
            && let Some(duck) = &self.duck_visit
        {
            self.floor.acquire_visit_event(kind);
            let rain = if let Some(floor) = duck.terrain.responsive_floor() {
                rain::RainEvent::on_responsive_floor(
                    layout,
                    seed,
                    self.config.rain_amount,
                    self.display,
                    floor.clone(),
                )
            } else {
                rain::RainEvent::on_course(
                    events::duck::arena::CourseGeometry::from_terrain(&duck.terrain),
                    seed,
                    self.config.rain_amount,
                    self.display,
                )
            };
            let rain = if self.config.lightning {
                rain
            } else {
                rain.without_lightning()
            };
            self.active_event = Some(ActiveEvent::Rain(Box::new(rain)));
            return;
        }
        // Beside a stranded spaceling, Falling's bars fall in the arena it
        // stands in, where they can meet it, and it sees them go before they
        // move. Without room for them there, they fall in a world of their
        // own and its beam comes for it.
        if kind == ClockEventKind::Falling
            && self.duck_visit.is_none()
            && self.stranded.spaceling.is_some()
        {
            let mut owners = self.arena_owners();
            owners.push(arena::Owner::Event(kind));
            if self.arena.admit(&owners).is_ok() {
                self.floor.acquire(kind);
                let context = EventContext {
                    segments: &mut self.segments,
                    surfaces: &mut self.surfaces,
                    display: self.display,
                    layout,
                    floor: self.floor.geometry(layout),
                };
                self.active_event = Some(ActiveEvent::Falling(
                    events::falling::FallingEvent::in_arena(context, seed, &mut self.arena),
                ));
                self.update_stranded(false);
                return;
            }
        }
        if matches!(
            kind,
            ClockEventKind::Falling
                | ClockEventKind::Meltdown
                | ClockEventKind::Explosion
                | ClockEventKind::Coins
                | ClockEventKind::Aquarium
        ) && let Some(duck) = &mut self.duck_visit
        {
            self.floor.acquire_visit_event(kind);
            let context = EventContext {
                segments: &mut self.segments,
                surfaces: &mut self.surfaces,
                display: self.display,
                layout,
                floor: self.floor.geometry(layout),
            };
            let arena = &mut self.arena;
            self.active_event = Some(match kind {
                ClockEventKind::Aquarium => ActiveEvent::Aquarium(Box::new(
                    events::aquarium::AquariumEvent::with_visit(context, seed, duck, arena),
                )),
                ClockEventKind::Falling => ActiveEvent::Falling(
                    events::falling::FallingEvent::with_visit(context, seed, duck, arena),
                ),
                ClockEventKind::Explosion => ActiveEvent::Explosion(
                    events::explosion::ExplosionEvent::with_visit(context, seed, duck, arena),
                ),
                ClockEventKind::Coins => ActiveEvent::Coins(
                    events::explosion::ExplosionEvent::coins_with_visit(context, seed, duck, arena),
                ),
                ClockEventKind::Meltdown => ActiveEvent::Meltdown(Box::new(
                    events::meltdown::MeltdownEvent::with_visit(context, seed, duck, arena),
                )),
                _ => unreachable!(),
            });
            return;
        }
        self.floor.acquire(kind);
        self.active_event = Some(ActiveEvent::new(
            kind,
            EventContext {
                segments: &mut self.segments,
                surfaces: &mut self.surfaces,
                display: self.display,
                layout,
                floor: self.floor.geometry(layout),
            },
            seed,
            self.config,
            previous_display,
            preview,
        ));
    }

    fn finish_event(&mut self) {
        if let Some(mut event) = self.active_event.take() {
            let kind = event.kind();
            if kind == ClockEventKind::Grass {
                self.event_notice = None;
            }
            if matches!(event, ActiveEvent::Snow(_)) {
                for tree in &mut self.grove {
                    tree.catch_snow(self.arena.world_mut().unwrap(), false);
                }
            }
            if let ActiveEvent::Santa(visit) = &event {
                if visit.placed_count() > 0
                    && let Some(year) = self.reading.and_then(events::santa::midnight_window_year)
                {
                    self.santa_visited_year = Some(year);
                }
                if let Some(date) = self.reading.and_then(ClockReading::date)
                    && self.presents.should_expire(date)
                {
                    self.presents.clear(&mut self.arena);
                    self.sync_event_schedule();
                }
            }
            event.release_arena(self.duck_visit.as_deref_mut(), &mut self.arena);
            if let ActiveEvent::CountingSheep(visit) = &event {
                self.last_sheep = Some(visit.diagnostics(true));
            }
            if let ActiveEvent::Snow(snow) = &event {
                self.last_snow = Some(snow.diagnostics());
            }
            if let ActiveEvent::Rain(rain) = &event
                && let Some(floor) = rain.responsive_floor()
                && let Some(duck) = &mut self.duck_visit
            {
                duck.terrain.sync_responsive_floor(floor);
            }
            event.release_surfaces(&self.segments, &mut self.surfaces);
            for slot in 0..DIGIT_SLOT_COUNT {
                if self.surfaces.held(slot) {
                    self.surfaces.release(slot);
                }
            }
            drop(event);
            debug_assert!(
                self.duck_visit.is_some() || !self.arena.holds(arena::Owner::Visit),
                "the terrain the event kept after its visit left went with its lease"
            );
            self.schedule.finish(kind);
            self.floor.release(kind);
            if matches!(
                kind,
                ClockEventKind::Tanks
                    | ClockEventKind::Life
                    | ClockEventKind::CountingSheep
                    | ClockEventKind::Calendar
            ) {
                self.sync_event_schedule();
            }
        }
        // Visual-event cleanup never releases the visit's physical arena.
        for segment in &mut self.segments {
            segment.representation = SegmentRepresentation::Anchored;
        }
        self.apply_pending_font();
        digits::apply_snapshot(&mut self.segments, self.display);
    }

    fn advance_tick(&mut self) {
        self.schedule.advance_tick();
        self.look.advance();
        if self
            .event_notice
            .is_some_and(|(_, until)| self.schedule.tick >= until)
        {
            self.event_notice = None;
        }
        if self
            .visitor_notice
            .as_ref()
            .is_some_and(|(_, until)| self.schedule.tick >= *until)
        {
            self.visitor_notice = None;
        }
        if self
            .chess_invite_pending_until
            .is_some_and(|until| self.schedule.tick >= until)
        {
            self.chess_invite_pending_until = None;
        }
        if let Some(ActiveEvent::Life(event)) = &mut self.active_event {
            if event.step(Layout::new(self.config.aspect_ratio), self.display) {
                self.finish_event();
                self.surfaces.set_tick(self.schedule.tick);
                self.settle_surfaces();
            }
            return;
        }
        // Resident motion can open or close a placement without changing owners.
        if self.active_event.is_none() && self.schedule.tick.is_multiple_of(FIXED_HZ as u64) {
            self.sync_event_schedule();
        }
        self.surfaces.set_tick(self.schedule.tick);
        let layout = Layout::new(self.aspect_ratio());
        let hull = self.duck_scene().and_then(|duck| duck.clearance_hull());
        if let Some(ActiveEvent::Rain(rain)) = &mut self.active_event {
            rain.set_duck_hull(hull);
        }
        // Step or start a due offline setup marquee before automatic event
        // admission so fast profiles (Demo) cannot starve setup instructions.
        self.step_offline_marquee();
        let stepping = if self.active_event.is_some() {
            true
        } else {
            // Automatic reboot recovery on Christmas Day (Dec 25 00:31..13:59):
            // if the Clock boots or restarts after Santa's midnight arrival window
            // and before 2:00 PM dirt cleanup, wait a brief live settle window
            // before restoring the wrapped presents under the tree so initial
            // `Duration::ZERO` syncs and immediate startup pause/configuration
            // changes never leave unexpected bodies in `ClockArena`.
            if self.config.restore_presents
                && let Some(reading) = self.reading
                && let Some(date) = reading.date
                && self.heard_the_time()
                && self.schedule.tick >= presents::REBOOT_RESTORE_DELAY_TICKS
                && date.month() == 12
                && date.day() == 25
                && (reading.hour() > 0 || reading.minute() > 30)
                && reading.hour() < presents::DIRT_HOUR
                && self.config.event_profile != ClockEventProfile::Off
                && self.config.events.santa
                && self.presents.is_empty()
                && self.santa_visited_year != Some(date.year())
                && self.presents_decayed_year != Some(date.year())
                && self.presents_blocked_by_arena().is_none()
                && self.seed_christmas_presents(Some(date))
            {
                self.santa_visited_year = Some(date.year());
            }
            let new_year_due = self
                .reading
                .and_then(events::new_year::trigger_window)
                .filter(|&(year, _)| {
                    self.heard_the_time()
                        && self.config.event_profile != ClockEventProfile::Off
                        && self.config.events.new_year
                        && self.chess_invite_pending_until.is_none()
                        && self.new_year_celebrated_year != Some(year)
                        && self.schedule.tick >= self.event_ready_at_tick(ClockEventKind::NewYear)
                        && !self.event_blocked(ClockEventKind::NewYear)
                });
            let santa_year = self
                .reading
                .and_then(events::santa::midnight_window_year)
                .filter(|&year| {
                    self.heard_the_time()
                        && self.config.event_profile != ClockEventProfile::Off
                        && self.config.events.santa
                        && self.chess_invite_pending_until.is_none()
                        && self.santa_visited_year != Some(year)
                        && self.schedule.tick >= self.event_ready_at_tick(ClockEventKind::Santa)
                        && !self.event_blocked(ClockEventKind::Santa)
                });
            let holiday_hush = self.config.event_profile != ClockEventProfile::Off
                && ((self.config.events.santa
                    && self
                        .reading
                        .is_some_and(events::santa::in_pre_midnight_hush))
                    || (self.config.events.new_year
                        && self
                            .reading
                            .is_some_and(events::new_year::in_pre_countdown_hush)));
            let quiet_night = self.bedtime_quiet_active();
            if !self.director_auto_events_held && !quiet_night && new_year_due.is_some() {
                self.start_event(ClockEventKind::NewYear);
            } else if !self.director_auto_events_held && !quiet_night && santa_year.is_some() {
                self.start_event(ClockEventKind::Santa);
            } else if !holiday_hush
                && !self.director_auto_events_held
                && self.chess_invite_pending_until.is_none()
                && self.offline_marquee.is_none()
                && let Some(kind) = self.schedule.due_event_at(
                    self.heard_the_time(),
                    self.reading,
                    self.config.life_preset,
                    quiet_night,
                )
            {
                if self.can_trigger_event() && !self.event_blocked(kind) {
                    self.start_event(kind);
                }
            }
            // A newly inserted shared batch must be advanced/read back with
            // the character this tick too; otherwise the rendered bars lag
            // their colliders until the first regular event step.
            self.active_event
                .as_ref()
                .is_some_and(ActiveEvent::shares_visit_arena)
        };
        // Automatic admission happened above, before the arena's step.
        if self.life_active() {
            return;
        }
        let panels = arena::PanelAuthority::of(self.active_event.as_ref());
        let shared = if stepping {
            self.step_active_event(layout)
        } else {
            None
        };
        // The spider's part of the tick before the step: the face is
        // published early, where the event has put it for this step, so the
        // spider's proxies take the poses the step ends at, and the spider
        // acts on its intent.
        if self.spider.is_some() {
            self.settle_surfaces();
            let terrain = self.active_tanks_terrain();
            let surroundings = self.spider_surroundings(layout);
            let spider = self.spider.as_mut().expect("a spider");
            spider.sync_terrain(&terrain);
            if let Some(visit) = &mut self.spider_visit {
                let state = spider.state(&self.arena, &self.published);
                spider.set_intent(visit.decide(&state, &self.published, surroundings));
            }
            spider.drive(&mut self.arena, &self.published, events::duck::DT);
        }
        // Keep a Tanks-joined Duck's side doorways and spawn height aligned
        // with Tanks' live rising/cratered hills before `duck.pre_step`.
        if let (Some(ActiveEvent::Tanks(tanks)), Some(duck)) =
            (&self.active_event, &mut self.duck_visit)
            && tanks.has_own_terrain()
            && duck.terrain.uses_tanks_terrain()
            && let Some(world) = self.arena.world()
        {
            let door_y = tanks.door_heights(world);
            let spawn_x = duck
                .terrain
                .render_position(engine_core::Vec2::new(duck.radius * 6.0, 0.0))
                .x;
            let spawn_y = Some(tanks.hill_surface_y(world, spawn_x));
            duck.sync_tanks_terrain(&mut self.arena, door_y, spawn_y);
        }
        // Water advances once, then the one duck mechanics world samples only
        // the floor or course basins, never runoff held on digit cells.
        let visit = {
            let water_pools = match &self.active_event {
                Some(ActiveEvent::Rain(rain)) => {
                    if let Some(duck) = &mut self.duck_visit
                        && let Some(floor) = rain.responsive_floor()
                    {
                        duck.terrain.sync_responsive_floor(floor);
                    }
                    rain.floor_pools()
                }
                Some(ActiveEvent::Snow(event)) => event.water.pools(),
                Some(ActiveEvent::Aquarium(event)) if shared.is_some() => event.water.pools(),
                Some(ActiveEvent::Meltdown(event)) if shared.is_some() => event.water.pools(),
                _ => &[],
            };
            match &mut self.duck_visit {
                Some(duck) => {
                    Some(duck.pre_step(&mut self.arena, water_pools, panels, self.soil.as_mut()))
                }
                None => {
                    if self.arena.vacant.is_some() {
                        events::duck::prepare_vacant(&mut self.arena, panels, self.soil.as_mut());
                    }
                    None
                }
            }
        };
        // Soil with material is a resident of the arena, which it keeps for
        // the rest of the run, and its body takes its shape only here.
        if let Some(soil) = &mut self.soil {
            self.arena.bind_soil(soil, layout);
        }
        // So does the floor under resting residents, which keeps the layout
        // they last fitted while they do not fit the view.
        let fitted = self.arena.floor_layout(layout);
        self.arena
            .bind_floor(self.active_event.as_ref(), self.floor.geometry(fitted));
        // Protect persistent Christmas presents from newly raised Duck course
        // banks and (while still wrapped overnight) from open floor drains.
        if !self.presents.is_empty() {
            if let Some(duck) = &self.duck_visit
                && duck.terrain.course.is_some()
            {
                let slabs =
                    events::duck::arena::CourseGeometry::from_terrain(&duck.terrain).slabs();
                self.presents
                    .lift_onto_slabs(&mut self.arena, layout, &slabs);
            }
            if self.active_drain_open() {
                let (surfaces, _) = self.soil_surfaces();
                self.presents
                    .protect_wrapped_from_drain(&mut self.arena, layout, &surfaces);
            }
        }
        // The crows' perches take the face as the step will find it, and each
        // crow's body the velocity it chose after the last step. During Tanks,
        // `TANKS_DIGITS` holds scripted crows directly so there is only one
        // physical collider per digit cell.
        let tanks_standing = self.active_tanks_standing();
        let event_kind = self.active_event.as_ref().map(ActiveEvent::kind);
        let scripted_feet = self
            .crow_visit
            .as_ref()
            .and_then(crow::CrowVisit::scripted_perch_feet);
        if let Some(crow) = &mut self.crow_visit {
            let world = self
                .arena
                .held_mut(arena::Owner::Crow)
                .expect("the crow's claim keeps a world");
            crow.drive(world, &self.segments, event_kind, tanks_standing);
        }
        if let Some(ActiveEvent::Tanks(tanks)) = &mut self.active_event {
            if let Some(feet) = scripted_feet {
                let wanted =
                    crow::perches_with_standing(layout, &self.segments, event_kind, tanks_standing);
                tanks.sync_crow_perches(&mut self.arena, &wanted, &feet);
            } else {
                tanks.clear_crow_perches(&mut self.arena);
            }
        }
        if let Some(crow) = &mut self.player_crow {
            let world = self
                .arena
                .held_mut(arena::Owner::Crow)
                .expect("the player crow's claim keeps a world");
            crow.drive(world, &self.segments, event_kind);
        }
        // A stranded spaceling's perch goes where it stands or is going, and
        // its body takes what it does next.
        let around = self.stranded_view();
        if self.stranded.spaceling.is_some() || self.stranded.recovery_drop.is_some() {
            let world = self
                .arena
                .held_mut(arena::Owner::Stranded)
                .expect("the stranded spaceling's claim keeps a world");
            if let Some(spaceling) = &mut self.stranded.spaceling {
                spaceling.drive(
                    world,
                    stranded::Surroundings {
                        pools: Self::stranded_pools(self.active_event.as_ref()),
                        ..around
                    },
                );
            }
            self.stranded.drive_recovery_drop(world, layout);
        }
        self.stranded
            .drive_ledges(&mut self.arena, layout, self.spider.as_ref());
        // The visit to the board checks its stage against the scene as it is
        // now. Then the board takes the shape it has now, its case or its
        // square, and the birds at it steer for the step.
        if let Some(looks) = self.chess_visit.as_ref().map(chess::Visit::looks_now) {
            // The stage stands on the floor's own slabs, and a floor that an
            // event or a duck's visit has taken has none.
            let support: Vec<_> = self.floor.geometry(layout).slabs().collect();
            let plants = if looks {
                self.plant_areas()
            } else {
                Vec::new()
            };
            let worlds: Vec<_> = Self::scene_worlds(&self.arena, self.active_event.as_ref())
                .into_iter()
                .flatten()
                .collect();
            let scene = chess::stage::Scene {
                layout,
                support: &support,
                worlds: &worlds,
                plants: &plants,
                water: Self::event_water(self.active_event.as_ref()).filter(|_| looks),
            };
            if let Some(visit) = &mut self.chess_visit {
                visit.recheck(&scene);
            }
        }
        if let Some(visit) = &mut self.chess_visit {
            let world = self
                .arena
                .held_mut(arena::Owner::Chess)
                .expect("the chess visit's claim keeps a world");
            visit.drive(world);
        }
        for tree in &mut self.grove {
            tree.water(
                self.arena.held_mut(arena::Owner::Evergreen).unwrap(),
                Self::event_water(self.active_event.as_ref()),
            );
        }
        // The arena's one rigid step this tick, whoever holds it.
        self.arena.step(events::duck::DT);
        let trees = self.grove.len();
        let presents_before = self.presents.len();
        if let Some(world) = self.arena.held_mut(arena::Owner::Evergreen) {
            self.grove.retain_mut(|tree| {
                if tree.observe(world, layout) {
                    tree.remove(world);
                    return false;
                }
                true
            });
            if self.grove.is_empty() {
                self.stranded.clear_ledges(world);
                self.arena.release(arena::Owner::Evergreen);
            }
        }
        let mut present_visitors = Vec::new();
        if let Some(duck) = &self.duck_visit
            && let Some(world) = self.arena.world()
            && let Some(pos) = duck.world_position(world)
        {
            present_visitors.push((pos, events::santa::DUCK_RADIUS + 0.45));
        }
        if let Some(visit) = &self.crow_visit {
            for crow in visit.crows() {
                present_visitors.push((crow.position, 1.15));
            }
        }
        if let Some(spaceling) = &self.stranded.spaceling
            && spaceling.is_alive()
        {
            present_visitors.push((spaceling.motion().position, 1.15));
        }
        let can_unwrap = self.presents_can_unwrap();
        let trigger_dirt = self.presents_should_turn_to_dirt();
        let dirt_sites = self.presents.step(
            &mut self.arena,
            layout,
            &present_visitors,
            can_unwrap,
            trigger_dirt,
        );
        if let Some(spider) = &mut self.spider {
            spider.observe();
        }
        // Fixture balls that fell out of the view leave the arena, and a
        // fixture with none left lets it go.
        let fixtures = self.arena_fixtures.len();
        self.arena_fixtures
            .retain_mut(|fixture| !fixture.observe(&mut self.arena, layout));
        let fixture_left = self.arena_fixtures.len() < fixtures;
        let visit_finished = match (&mut self.duck_visit, visit) {
            (Some(duck), Some(step)) => {
                let water_pools = match &self.active_event {
                    Some(ActiveEvent::Rain(rain)) => rain.floor_pools(),
                    Some(ActiveEvent::Snow(event)) => event.water.pools(),
                    Some(ActiveEvent::Aquarium(event)) if shared.is_some() => event.water.pools(),
                    Some(ActiveEvent::Meltdown(event)) if shared.is_some() => event.water.pools(),
                    _ => &[],
                };
                let finished = duck.post_step(&mut self.arena, water_pools, step);
                if let Some(departure) = duck.take_departure() {
                    self.pending_duck_departures.push(departure);
                }
                finished
            }
            _ => false,
        };
        for x in dirt_sites {
            self.deposit_present_dirt(x);
            if let Some(date) = self.reading.and_then(ClockReading::date)
                && date.month() == 12
                && date.day() == 25
                && self
                    .reading
                    .is_some_and(|r| r.hour() >= presents::DIRT_HOUR)
            {
                self.presents_decayed_year = Some(date.year());
            }
        }
        if let Some(finished) = shared {
            let finished = self.observe_active_event(layout) || finished;
            if let Some(ActiveEvent::Tanks(tanks)) = &mut self.active_event {
                let knocks = tanks.take_duck_knocked();
                if knocks > 0
                    && let Some(duck) = &mut self.duck_visit
                {
                    duck.on_blast_knocks(knocks);
                }
            }
            self.take_strand(layout);
            if finished {
                self.finish_event();
            }
        }
        if visit_finished {
            self.finish_duck_visit();
        }
        // A spider visit that got out, or ran out of time getting out,
        // leaves the arena with its spider.
        if self.spider_visit.as_ref().is_some_and(|visit| visit.done()) {
            self.finish_spider_visit();
        }
        if fixture_left || self.grove.len() < trees || self.presents.len() < presents_before {
            self.sync_event_schedule();
        }
        self.update_crow(true);
        self.update_stranded(true);
        self.sync_ledge_wood();
        // The visit to the board takes its tick, and play there with it. Its
        // birds read their bodies back from the step. A visit that is over
        // leaves the arena.
        if let Some(visit) = &mut self.chess_visit {
            let world = self
                .arena
                .held(arena::Owner::Chess)
                .expect("the chess visit's claim keeps a world");
            let pre_actions = self
                .chess
                .current()
                .map_or(0, |current| current.game().revision().actions);
            let event = visit.tick(&mut self.chess, world);
            if let (Some(chess::Event::Reach { bird, action }), Some(remote)) =
                (event, visit.remote())
                && bird == remote.local_bird
                && let Ok(actions) = u16::try_from(pre_actions)
            {
                self.pending_chess_net_events
                    .push(ClockChessNetEvent::LocalMove {
                        peer: remote.peer.clone(),
                        match_id: visit.session(),
                        actions,
                        action: chess::encode_action(action),
                    });
            }
            let done = visit.done();
            self.note_chess_pack_if_needed();
            if done {
                self.finish_chess_visit(None);
            }
        }
        const CHESS_FACE_GLIDE_TICKS: f32 = 45.0;
        let step = 1.0 / CHESS_FACE_GLIDE_TICKS;
        let compact_chess_face = self
            .chess_visit
            .as_ref()
            .is_some_and(|visit| !matches!(visit.phase(), chess::Phase::Leaving))
            && layout.compact_chess_face().is_some();
        if compact_chess_face {
            self.chess_face_blend = (self.chess_face_blend + step).min(1.0);
        } else if self.active_event.is_some() {
            self.chess_face_blend = 0.0;
        } else if self.chess_face_blend > 0.0 {
            self.chess_face_blend = (self.chess_face_blend - step).max(0.0);
        }
        let (view, facts) = self.lamp_sight(&layout);
        self.lamps.perceive(
            &Self::scene_worlds(&self.arena, self.active_event.as_ref()),
            view,
            facts,
        );
        self.lamps.step(
            Self::lamp_stage(&layout),
            self.config.lamps == ClockLampMode::Lively,
        );
    }

    /// Every physics world the scene simulates in: the arena's, where the
    /// residents stay, and the event's own while it simulates apart. Each
    /// keeps its place in the list, empty while it is gone, and steps every
    /// tick before the lamps look, so the contacts they read are this tick's.
    fn scene_worlds<'a>(
        arena: &'a arena::ClockArena,
        event: Option<&'a ActiveEvent>,
    ) -> [Option<&'a engine_rapier::world::PhysicsWorld>; 2] {
        [arena.world(), event.and_then(ActiveEvent::own_world)]
    }

    /// Where the lamps look, and what the scene shows them besides its
    /// bodies.
    fn lamp_sight(&self, layout: &Layout) -> (lamps::View, lamps::Facts) {
        let view = lamps::View {
            min: engine_core::Vec2::new(layout.bounds_min.x, layout.bounds_min.y),
            max: engine_core::Vec2::new(layout.bounds_max.x, layout.bounds_max.y),
            pitch: layout.pitch,
        };
        let facts = lamps::Facts {
            event: self.event_kind(),
            events_started: self.schedule.events_started,
            font: self.display.font,
            digits: self.display.digits,
            ceiling_open: self.ceiling.phase != ceiling::Phase::Closed,
            reading: self.reading,
            bolt: match &self.active_event {
                Some(ActiveEvent::Rain(rain)) => rain
                    .storm()
                    .began(rain.tick)
                    .map(|strike| [strike.top(), strike.ground()]),
                _ => None,
            },
        };
        (view, facts)
    }

    /// The share of their light the lamps give at the reading's time of day.
    /// While the time is unknown they hold the light of the last reading.
    /// During Bedtime hours they stay at their low nighttime glow immediately.
    pub(crate) fn lamp_output(&self) -> f32 {
        if self.bedtime_dim_active() {
            return lamps::light::output(0.0);
        }
        lamps::light::output(lamps::light::daylight(self.lamp_reading))
    }

    /// What the lamps give the plants this tick.
    fn lamp_plant_sources(&self) -> Vec<engine_core::lighting::LocalSource> {
        let layout = Layout::new(self.aspect_ratio());
        let output = self.lamp_output();
        (0..2)
            .flat_map(|lamp| lamps::light::sources(lamp, self.lamps.look(lamp), &layout, output))
            .collect()
    }

    /// Samples the lamps' light along the floor for drawing, from the same
    /// sources and through the same solids as the plants' light, but for the
    /// plants themselves: the floor under a lit patch is drawn lit. Only a
    /// floor with soil shows it, so a bare floor is not sampled.
    fn sample_floor_light(&mut self) {
        use engine_core::lighting::{FULL_SUN, MAX_RECEIVERS, Receiver};
        self.floor_light.clear();
        if self.plants.lamps.is_empty() || self.soil.is_none() {
            return;
        }
        let layout = Layout::new(self.aspect_ratio());
        let lift = self.soil.as_ref().map_or(0.0, |soil| soil.cell() * 0.5);
        let (surfaces, _) = self.soil_surfaces();
        let spacing = layout.pitch * lamps::light::FLOOR_SPACING_CELLS;
        for (stretch, surface) in surfaces.iter().enumerate() {
            let run = surface.right - surface.left;
            if run <= 0.0 {
                continue;
            }
            let count = (run / spacing).ceil() as usize;
            let width = run / count as f32;
            for i in 0..count {
                let x = surface.left + width * (i as f32 + 0.5);
                self.floor_light.push(lamps::light::FloorSample {
                    stretch,
                    position: surface.map(engine_core::Vec2::new(x, layout.floor_y + lift)),
                    angle: surface.angle,
                    width,
                    light: 0.0,
                });
            }
        }
        self.floor_light.truncate(lamps::light::MAX_FLOOR_SAMPLES);
        let optics = render::ceiling::HostOptics::capture_ground(self);
        let tick = self.simulation_tick();
        let receivers: Vec<_> = self
            .floor_light
            .iter()
            .map(|sample| Receiver {
                position: sample.position,
                surface: None,
            })
            .collect();
        let mut lit = Vec::with_capacity(receivers.len());
        for chunk in receivers.chunks(MAX_RECEIVERS) {
            match optics
                .scene()
                .query_light_with_lamps(tick, 0, &[], &self.plants.lamps, chunk)
            {
                Ok(exposures) => lit.extend(exposures.into_iter().map(|e| e.local.min(FULL_SUN))),
                // A refused query draws no light, rather than a guess.
                Err(_) => {
                    self.floor_light.clear();
                    return;
                }
            }
        }
        for (sample, light) in self.floor_light.iter_mut().zip(lit) {
            sample.light = light;
        }
    }

    /// Where the lamps hang and what they light.
    fn lamp_stage(layout: &Layout) -> lamps::Stage {
        lamps::Stage {
            heads: [lamps::head(0, layout), lamps::head(1, layout)],
            min: engine_core::Vec2::new(layout.bounds_min.x, layout.bounds_min.y),
            max: engine_core::Vec2::new(layout.bounds_max.x, layout.bounds_max.y),
            pitch: layout.pitch,
            face_origin: engine_core::Vec2::new(layout.face_origin.x, layout.face_origin.y),
        }
    }

    pub(crate) fn crow_ground_available(&self) -> bool {
        self.duck_visit.is_none()
            && !matches!(self.active_event, Some(ActiveEvent::Tanks(_)))
            && (self.floor.mode() == engine_common::ClockFloorMode::Closed
                || (matches!(self.active_event, Some(ActiveEvent::Snow(_)))
                    && self
                        .arena
                        .vacant
                        .as_ref()
                        .and_then(events::duck::ArenaTerrain::responsive_floor)
                        .is_some_and(|floor| floor.opening <= 1e-6))
                || matches!(&self.active_event, Some(ActiveEvent::Aquarium(event)) if event.floor.opening <= 1e-6)
                || matches!(&self.active_event, Some(ActiveEvent::Rain(rain))
                    if rain.responsive_floor().is_some_and(|floor| floor.opening <= 1e-6)))
    }

    fn spider_body_position(&self) -> Option<engine_core::Vec2> {
        self.spider
            .as_ref()
            .and_then(|spider| spider.body_position(&self.arena))
    }

    fn active_tanks_terrain(&self) -> Vec<engine_rapier::world::PhysicsId> {
        match &self.active_event {
            Some(ActiveEvent::Tanks(tanks)) => tanks.terrain_ids(),
            _ => Vec::new(),
        }
    }

    fn spider_surroundings(&self, layout: Layout) -> spider::visit::Surroundings {
        let mut actors = [None; 1 + crow::MAX_CROWS + 2];
        actors[0] = self.duck_visit.as_deref().and_then(|duck| {
            let world = self.arena.held(arena::Owner::Visit)?;
            duck.world_position(world)
        });
        let crow_radius = layout.pitch * crow::body::RADIUS_PITCH;
        if let Some(crow_visit) = &self.crow_visit {
            for (slot, state) in actors[1..1 + crow::MAX_CROWS]
                .iter_mut()
                .zip(crow_visit.diagnostics())
            {
                *slot = Some(engine_core::Vec2::new(
                    state.position_milli[0] as f32 / 1000.0,
                    state.position_milli[1] as f32 / 1000.0 + crow_radius,
                ));
            }
        } else if let Some(player_crow) = &self.player_crow {
            actors[1] = Some(player_crow.position + engine_core::Vec2::new(0.0, crow_radius));
        }
        if let Some(ActiveEvent::Tanks(tanks)) = &self.active_event
            && let Some(world) = self.arena.world()
        {
            let tank_pos = tanks.tank_positions(world);
            actors[1 + crow::MAX_CROWS] = tank_pos[0];
            actors[1 + crow::MAX_CROWS + 1] = tank_pos[1];
        }
        spider::visit::Surroundings {
            actors,
            duck_course: self.duck_visit.is_some()
                || self.arena.vacant.is_some()
                || self.has_tanks_event(),
        }
    }

    fn update_crow(&mut self, advance: bool) {
        let kind = self.event_kind();
        if let Some(player_crow) = &mut self.player_crow {
            let world = self
                .arena
                .held_mut(arena::Owner::Crow)
                .expect("the player crow's claim keeps a world");
            if advance {
                player_crow.step(world, kind);
            } else {
                player_crow.synchronize(world, &self.segments, kind);
            }
            return;
        }
        let ground_available = self.crow_ground_available();
        let standing = self.active_tanks_standing();
        let spider = self.spider_body_position();
        let Some(crow) = &mut self.crow_visit else {
            return;
        };
        let environment = crow::Environment {
            water: Self::event_water(self.active_event.as_ref()),
            treetops: std::array::from_fn(|i| self.grove.get(i)?.treetop(self.arena.world()?)),
            // A course or moving panel is not the ordinary level ground. The
            // crow yields immediately instead of standing on imaginary support.
            ground_available,
            // The visit adds what each crow's companions have claimed.
            claimed: crow::Claimed::default(),
            spider,
        };
        let world = self
            .arena
            .held_mut(arena::Owner::Crow)
            .expect("the crow's claim keeps a world");
        if advance {
            if crow.step(&self.segments, kind, standing, environment, world) {
                self.finish_crow_visit();
            }
        } else {
            crow.synchronize(&self.segments, kind, standing, environment, world);
        }
    }

    fn sync_ledge_wood(&mut self) {
        if let Some(ActiveEvent::Rain(rain)) = &mut self.active_event {
            rain.sync_wood(self.arena.world(), &self.grove);
        }
    }

    /// The active event's part of the tick before the arena's step. Any event
    /// but one sharing the arena finishes its tick here. One sharing it reads
    /// the arena back after the step, so this returns whether it has finished
    /// so far.
    fn step_active_event(&mut self, layout: Layout) -> Option<bool> {
        self.synchronize_soil();
        if let Some(ActiveEvent::Santa(visit)) = &mut self.active_event {
            let finished = visit.step(&mut self.arena, &mut self.presents);
            return Some(finished);
        }
        let course_blocked = matches!(&self.active_event,
            Some(ActiveEvent::CountingSheep(visit)) if visit.needs_check()
                && (self.floor.mode() != engine_common::ClockFloorMode::Closed
                    || !self.with_stage(layout, |scene| visit.clear(scene)))
        );
        let event = self.active_event.as_mut().expect("active event");
        if course_blocked && let ActiveEvent::CountingSheep(visit) = event {
            visit.blocked();
        }
        if let ActiveEvent::Aquarium(aquarium) = event {
            aquarium.set_swimmer(
                self.stranded
                    .spaceling
                    .as_ref()
                    .and_then(|s| s.swimmer_hull()),
            );
        }
        let shared = event.shares_visit_arena();
        let context = EventContext {
            segments: &mut self.segments,
            surfaces: &mut self.surfaces,
            display: self.display,
            layout,
            floor: self.floor.geometry(layout),
        };
        let finished = event.step(context, self.duck_visit.as_deref_mut(), &mut self.arena);
        if shared {
            return Some(finished);
        }
        if finished {
            self.finish_event();
        }
        None
    }

    /// What the event sharing the arena reads back after the arena's step.
    /// Returns true when it has finished.
    fn observe_active_event(&mut self, layout: Layout) -> bool {
        let event = self.active_event.as_mut().expect("active event");
        let context = EventContext {
            segments: &mut self.segments,
            surfaces: &mut self.surfaces,
            display: self.display,
            layout,
            floor: self.floor.geometry(layout),
        };
        event.observe(context, self.duck_visit.as_deref(), &mut self.arena)
    }

    fn apply_reading(&mut self, reading: ClockReading, animate: bool) {
        let previous = self.display;
        let mut next = digits::snapshot(reading, self.config.time_format);
        next.font = self.display.font;
        let minute_changed = previous.digits != next.digits;
        if animate && self.reading.is_some() && minute_changed && self.config.fonts.rotate {
            self.font_rotation_pending = true;
        }
        // Only near-contiguous forward readings animate. Initial sync, skipped
        // minutes, backwards corrections and paused control synchronization snap
        // straight to the truth; there is no backlog of stale transitions.
        let slide = animate
            && minute_changed
            && self.reading.is_some_and(|old| {
                let seconds = |r: ClockReading| {
                    u32::from(r.hour()) * 3600 + u32::from(r.minute()) * 60 + u32::from(r.second())
                };
                let delta = match (old.date, reading.date) {
                    (Some(old_date), Some(date)) => {
                        i64::from(date.ordinal() - old_date.ordinal()) * 86400
                            + i64::from(seconds(reading))
                            - i64::from(seconds(old))
                    }
                    // Time-only fixtures retain the midnight wrap behavior.
                    (None, None) => i64::from((seconds(reading) + 86400 - seconds(old)) % 86400),
                    _ => return false,
                };
                (1..=3).contains(&delta)
            });
        if self.reading.and_then(ClockReading::date) != reading.date {
            self.date_label = reading.date.map(ClockDate::label);
            if let Some(date) = reading.date {
                self.presents.adopt_date_if_missing(date);
                if self.presents.should_expire(date)
                    && !matches!(self.active_event, Some(ActiveEvent::Santa(_)))
                {
                    self.presents.clear(&mut self.arena);
                    self.sync_event_schedule();
                }
            }
        }
        let date_available_changed =
            self.reading.and_then(ClockReading::date).is_some() != reading.date.is_some();
        self.reading = Some(reading);
        self.sync_calendar();
        self.lamp_reading = Some(reading);
        let quiet_night = self.bedtime_quiet_active();
        let mut cancel_stale_new_year = false;
        let mut celebrated_year = None;
        if let Some(ActiveEvent::NewYear(event)) = &mut self.active_event {
            if event.is_live_sync() && !event.in_show() && quiet_night {
                cancel_stale_new_year = true;
            } else if event.sync_reading(reading) {
                cancel_stale_new_year = true;
            } else if event.is_live_sync() && event.in_show() {
                celebrated_year = Some(event.target_year);
            }
        }
        if let Some(year) = celebrated_year {
            self.new_year_celebrated_year = Some(year);
        }
        if cancel_stale_new_year {
            self.finish_event();
            self.schedule.clear_cooldown(ClockEventKind::NewYear);
        }
        // The digit events come back into the schedule, which starts a fresh
        // wait if it is idle rather than fire a deadline that passed meanwhile.
        self.offline_network = ClockOfflineNetwork::Unknown;
        if std::mem::take(&mut self.time_unknown) || date_available_changed {
            self.clear_offline_marquee();
            self.offline_marquee_index = 0;
            self.offline_marquee_shown = false;
            self.offline_marquee_ready_at = 0;
            self.sync_event_schedule();
        }
        // Re-read the active font in case ending an event or offline marquee
        // above flushed a pending font selection.
        next.font = self.display.font;
        self.show(next, minute_changed);
        if slide
            && !self.director_auto_events_held
            && !self.bedtime_quiet_active()
            && let Some(kind) = self.schedule.time_change_event()
        {
            self.start_event_from(kind, Some(previous), false);
        }
    }

    /// Updates read-only connectivity state for offline setup marquee prompts.
    fn set_offline_network(&mut self, network: ClockOfflineNetwork) {
        if self.offline_network == network {
            return;
        }
        self.offline_network = network;
        if !self.time_unknown {
            return;
        }
        self.offline_marquee_index = 0;
        let soon = self.schedule.tick + OFFLINE_MARQUEE_CHANGE_DELAY_TICKS;
        if self.offline_marquee.is_some() {
            self.clear_offline_marquee();
            self.offline_marquee_ready_at = soon;
        } else if (self.offline_marquee_shown
            || matches!(
                network,
                ClockOfflineNetwork::WifiConnected | ClockOfflineNetwork::EthernetConnected
            ))
            && self.offline_marquee_ready_at > soon
        {
            self.offline_marquee_ready_at = soon;
        }
    }

    fn clear_offline_marquee(&mut self) -> bool {
        if let Some(event) = self.offline_marquee.take() {
            event.release_surfaces(&mut self.surfaces);
            for slot in 0..DIGIT_SLOT_COUNT {
                if self.surfaces.held(slot) {
                    self.surfaces.release(slot);
                }
            }
            self.apply_pending_font();
            true
        } else {
            false
        }
    }

    fn step_offline_marquee(&mut self) {
        if !self.time_unknown
            || self.room_busy()
            || self.director_auto_events_held
            || self.chess_invite_pending_until.is_some()
        {
            if self.offline_marquee.is_some() {
                self.clear_offline_marquee();
            }
            return;
        }
        if let Some(event) = &mut self.offline_marquee {
            if event.step() {
                self.offline_marquee = None;
                self.offline_marquee_index = self.offline_marquee_index.wrapping_add(1);
                self.offline_marquee_ready_at = self.schedule.tick + OFFLINE_MARQUEE_GAP_TICKS;
                self.apply_pending_font();
            }
            return;
        }
        if self.schedule.lifecycle == EventLifecycle::Idle
            && self.schedule.tick >= self.offline_marquee_ready_at
        {
            let messages = self.offline_network.setup_messages();
            let text = messages[self.offline_marquee_index % messages.len()];
            let message: ClockMarqueeMessage = text
                .parse()
                .expect("built-in offline setup marquee message is valid");
            self.offline_marquee = Some(Box::new(
                events::marquee::MarqueeEvent::new_offline_setup(message, self.display),
            ));
            self.offline_marquee_shown = true;
        }
    }

    /// The time's source can't vouch for the time. The face changes to
    /// `--:--` the way it follows any new reading, so an event in flight runs
    /// its course and settles on the dashes, and the date and AM/PM go with
    /// the digits. Saying so again changes nothing.
    fn forget_time(&mut self) {
        if self.time_unknown {
            return;
        }
        self.time_unknown = true;
        self.offline_marquee_index = 0;
        self.offline_marquee_shown = false;
        self.offline_marquee_ready_at = self.schedule.tick + OFFLINE_MARQUEE_INITIAL_DELAY_TICKS;
        self.reading = None;
        self.date_label = None;
        self.sync_calendar();
        // The digit events leave the schedule until the time returns.
        self.sync_event_schedule();
        let next = DisplaySnapshot::unknown(self.display.font);
        let changed = self.display.digits != next.digits;
        self.show(next, changed);
        // The explosion's warning, which the coins call minting, holds the old
        // time whole before any of it moves. Nothing is in flight to bring
        // home, so the event ends here and the dashes show at once.
        if matches!(
            self.event_phase(),
            Some(EventPhase::Warning | EventPhase::Minting)
        ) {
            let aborted_live_countdown = matches!(
                &self.active_event,
                Some(ActiveEvent::NewYear(event)) if event.is_live_sync() && !event.in_show()
            );
            self.finish_event();
            if aborted_live_countdown {
                self.schedule.clear_cooldown(ClockEventKind::NewYear);
            }
        }
    }

    /// Puts a new target on the face and hands it to the event in flight.
    fn show(&mut self, next: DisplaySnapshot, minute_changed: bool) {
        self.display = next;
        self.apply_pending_font();
        if let Some(ActiveEvent::Life(event)) = &mut self.active_event {
            event.synchronize(Layout::new(self.config.aspect_ratio), self.display);
            // Drop stale numeric ink immediately. The surface ledger stays
            // frozen until the return, even when the source recovers first.
            if self.display.is_unknown() {
                digits::apply_snapshot(&mut self.segments, self.display);
            }
            return;
        }
        // A second changed target supersedes a slide instead of letting old
        // digits finish over a newer reading. Ordinary seconds don't restart it.
        if matches!(self.active_event, Some(ActiveEvent::DigitSlide(_))) && minute_changed {
            self.finish_event();
        }
        if let Some(ActiveEvent::CellSwap(event)) = &mut self.active_event {
            event.synchronize(self.display, &mut self.surfaces);
        }
        if let Some(ActiveEvent::SlotMachine(event)) = &mut self.active_event {
            event.synchronize(self.display);
            event.carry_surfaces(&mut self.surfaces);
        }
        if let Some(ActiveEvent::Marquee(event)) = &mut self.active_event {
            event.synchronize(self.display);
        }
        if let Some(event) = &mut self.offline_marquee {
            event.synchronize(self.display);
        }
        if let Some(ActiveEvent::Aquarium(event)) = &mut self.active_event {
            event.synchronize(self.display, &mut self.segments);
        }
        if let Some(ActiveEvent::Snow(event)) = &mut self.active_event {
            event.synchronize(self.display, &mut self.segments, &mut self.arena);
        }
        if let Some(ActiveEvent::Rain(event)) = &mut self.active_event {
            // A control-only update may transfer wet support into free water,
            // but never advances time, consumes rain RNG, or integrates motion.
            event.synchronize(self.display, &mut self.segments);
        }
        if !self
            .active_event
            .as_ref()
            .is_some_and(ActiveEvent::holds_lit_segments)
        {
            digits::apply_snapshot(&mut self.segments, self.display);
        }
        if let Some(ActiveEvent::Tanks(event)) = &mut self.active_event {
            event.synchronize(
                &mut self.arena,
                self.display,
                &mut self.segments,
                &mut self.surfaces,
            );
        }
        if let Some(ActiveEvent::Meltdown(event)) = &mut self.active_event {
            event.synchronize(&self.segments, &mut self.surfaces);
        }
        if let Some(ActiveEvent::NightSky(event)) = &mut self.active_event {
            event.synchronize(
                Layout::new(self.config.aspect_ratio),
                self.display,
                &self.segments,
                &mut self.arena,
            );
        }
    }
}

pub struct ClockScenario;

impl ClockScenario {
    /// A small real clock scene for the font picker, without a live instance.
    pub fn font_preview(font: ClockFont) -> RenderFrame {
        let mut state = Self::init(
            ClockConfig {
                aspect_ratio: 3.4,
                event_profile: ClockEventProfile::Off,
                fonts: ClockFontSettings {
                    selected: font,
                    ..Default::default()
                },
                ..Default::default()
            },
            0,
        );
        state.apply_reading(ClockReading::new(12, 34, 0).unwrap(), false);
        let mut frame = Self::render_frame(&state);
        // Two thirds of the room's height, close in on the face.
        let view = Layout::new(state.aspect_ratio()).room_height() / 1.5;
        frame.camera = engine_common::Camera2::new(engine_common::RenderPoint::ZERO, view);
        frame
    }
}

impl Scenario for ClockScenario {
    type State = ClockState;
    type Config = ClockConfig;

    fn init(config: Self::Config, seed: u64) -> Self::State {
        let mut plants = grass::ClockPlants::new(seed);
        if config.favorable_grass_fixture {
            plants.playback = grass::PlantPlayback::OnePerSecond;
            plants.intensity = 1000;
            // Full-sun ambient feeds the whole habitat, so no opening gates it.
            plants.light_bounded = false;
        }
        let look = theme::Look::settled(theme::resolve(config.theme, None));
        let mut state = ClockState {
            config: config.normalized(),
            reading: None,
            time_unknown: false,
            offline_network: ClockOfflineNetwork::Unknown,
            offline_marquee: None,
            offline_marquee_ready_at: 0,
            offline_marquee_index: 0,
            offline_marquee_shown: false,
            lamp_reading: None,
            look,
            date_label: None,
            viewport: events::month::Viewport::nominal(normalize_aspect_ratio(config.aspect_ratio)),
            display: DisplaySnapshot::unsynchronized(),
            segments: digits::create_segments(),
            surfaces: digit_surfaces::SurfaceLedger::new(),
            published: Vec::new(),
            published_anchored: None,
            // No date has arrived yet. Do not schedule an ineligible Calendar
            // and then move the deadline at the first eligibility refresh.
            schedule: EventSchedule::new(
                config.event_profile,
                ClockEvents {
                    calendar: false,
                    ..config.events
                },
                seed,
            ),
            active_event: None,
            random_afterglow: ClockAfterglow::Off,
            floor: floor::FloorManager::default(),
            soil: None,
            plants,
            ceiling: ceiling::Ceiling::default(),
            grass_refusal: None,
            grass_seeded: 0,
            last_started_event: None,
            event_notice: None,
            visitor_notice: None,
            pending_duck_departures: Vec::new(),
            has_clock_peers: false,
            chess_invite_pending_until: None,
            chess_pack_notified: false,
            pending_chess_net_events: Vec::new(),
            duck_visit: None,
            arena: arena::ClockArena::default(),
            arena_fixtures: Vec::new(),
            grove: Vec::new(),
            presents: presents::Presents::default(),
            presents_action_sequence: 0,
            santa_visited_year: None,
            presents_decayed_year: None,
            new_year_celebrated_year: None,
            spider: None,
            spider_visit: None,
            last_spider_departure: None,
            spider_accounting: spider::SpiderAccounting::default(),
            crow_visit: None,
            last_crow_departures: None,
            player_crow: None,
            crow_visit_size: None,
            duck_flat_stage_next: false,
            duck_entry_right_next: None,
            director_auto_events_held: false,
            last_snow: None,
            last_sheep: None,
            chess: chess::Exhibition::with_fixture(
                seed ^ 0x4348_4553_5300_0000,
                config.chess_fixture,
            ),
            chess_visit: None,
            chess_face_blend: 0.0,
            chess_departure: None,
            chess_refused: None,
            stranded: stranded::Scene::default(),
            lamps: lamps::Lamps::new(seed),
            floor_light: Vec::new(),
            player_duck_sequence: 0,
            player_crow_sequence: 0,
            player_seed: seed ^ 0x504c_4159_4455_434b,
            activity_answer: None,
            font_rng: StdRng::seed_from_u64(seed ^ 0x464f_4e54),
            font_change_pending: true,
            font_rotation_pending: false,
        };
        let layout = Layout::new(state.aspect_ratio());
        if state.config.arena_fixture == arena_fixture::FixtureStart::Evergreen {
            state
                .admit_evergreen()
                .expect("the grown evergreen fits an empty room");
        }
        for balls in state.config.arena_fixture.owners(layout) {
            state
                .admit_arena_fixture(&balls)
                .expect("an empty arena takes the fixtures a run starts with");
        }
        state
    }

    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        state.surfaces.set_tick(state.schedule.tick);
        for action in actions.iter().filter_map(ClockAction::decode) {
            match action {
                ClockAction::SetReading(reading) => state.apply_reading(reading, !dt.is_zero()),
                ClockAction::SetTimeUnknown => state.forget_time(),
                ClockAction::SetOfflineNetwork(network) => state.set_offline_network(network),
                ClockAction::TriggerEvent(kind) => state.trigger_event(kind),
                ClockAction::Configure(settings) => state.configure(settings),
                ClockAction::PreviewEvent(kind) => state.preview_event(kind),
                ClockAction::NextEvent => state.next_event(),
                ClockAction::TogglePlayerDuck(player) => state.toggle_player_duck(player),
                ClockAction::PlayerDuckInput(input) => state.apply_player_duck_input(input),
                ClockAction::TogglePlayerCrow(player) => state.toggle_player_crow(player),
                ClockAction::PlayerCrowInput(input) => state.apply_player_crow_input(input),
                ClockAction::Activity(request) => state.apply_activity(request),
                ClockAction::Presents(action) => state.apply_presents_action(action),
            }
        }
        // A reading or the settings may have changed the theme. Before the
        // scene's first tick there is no look on show to fade from, so it
        // takes the theme at once.
        let theme = state.theme();
        if state.schedule.tick == 0 {
            state.look = theme::Look::settled(theme);
        } else {
            state.look.head_for(theme);
        }
        // A paused call still accepts readings and control changes. No
        // elapsed time is banked for a resident, including on the last tick.
        if state.life_active() {
            if !dt.is_zero() {
                state.advance_tick();
            }
            return StepResult::default();
        }
        if state.bedtime_quiet_active() {
            // Entering Quiet Nights cancels pending automatic ceiling deliveries
            // and live New Year countdowns while preserving explicit previews.
            if !state.ceiling.preview && state.ceiling.phase != ceiling::Phase::Closed {
                state.cancel_ceiling();
            }
            if matches!(
                &state.active_event,
                Some(ActiveEvent::NewYear(event)) if event.is_live_sync() && !event.in_show()
            ) {
                state.finish_event();
                state.schedule.clear_cooldown(ClockEventKind::NewYear);
            }
        }
        let closing = state.ceiling.phase == ceiling::Phase::Closing;
        if state.ceiling.advance(dt) {
            let before = state
                .soil
                .as_ref()
                .map(|s| s.accounting().added)
                .unwrap_or(0);
            state.introduce_grass();
            let added = state
                .soil
                .as_ref()
                .map(|s| s.accounting().added)
                .unwrap_or(0)
                - before;
            state.ceiling.committed_material += added;
            state.ceiling.cancelled_material +=
                (state.ceiling.material.len() as u64).saturating_sub(added);
            state.ceiling.material.clear();
        }
        // Succession runs at the natural end of a delivered hold. A cancelled
        // ceiling is already Closed before this point, and an opening whose
        // delivery was disabled never delivered, so neither seeds a mat.
        if closing
            && state.ceiling.phase == ceiling::Phase::Closed
            && state.ceiling.take_delivered()
        {
            state.introduce_moss();
        }
        state.synchronize_soil();
        // The fixed-timestep host supplies one tick per call. Zero duration is
        // used to synchronize inputs/control actions without advancing physics.
        if dt.is_zero() {
            state.update_crow(false);
        } else {
            // The visitor revalidates support after the timed event updates it.
            state.advance_tick();
            if state.life_active() {
                return StepResult::default();
            }
        }
        if let Some(soil) = state.soil.as_mut() {
            soil.advance_loss(dt);
        }
        state.synchronize_soil();
        state.plants.apertures = if state.config.ceiling_sunlight {
            state.ceiling.sources(Layout::new(state.aspect_ratio()))
        } else {
            Vec::new()
        };
        state.plants.lamps = if state.config.lamp_plant_light {
            state.lamp_plant_sources()
        } else {
            Vec::new()
        };
        state.advance_plants(dt);
        if !dt.is_zero() && state.simulation_tick() % lamps::light::FLOOR_TICKS == 0 {
            state.sample_floor_light();
        }
        state.settle_surfaces();
        // A stranded spaceling goes by the face as it now stands.
        state.update_stranded(false);
        // A preview can add a solid face or start rain between ticks.
        // Keep the arena and runoff up to date even while paused.
        if dt.is_zero() {
            let layout = Layout::new(state.aspect_ratio());
            state
                .stranded
                .drive_ledges(&mut state.arena, layout, state.spider.as_ref());
            state.sync_ledge_wood();
        }
        StepResult::default()
    }

    fn observe(state: &Self::State) -> Observation {
        let mut payload = Vec::with_capacity(12);
        payload.extend_from_slice(&CLOCK_OBSERVATION_VERSION.to_le_bytes());
        payload.push(u8::from(state.reading.is_some()));
        if let Some(reading) = state.reading {
            payload.extend_from_slice(&[reading.hour, reading.minute, reading.second]);
        } else {
            payload.extend_from_slice(&[u8::MAX; 3]);
        }
        payload.push(match state.config.time_format {
            ClockTimeFormat::TwelveHour => 12,
            ClockTimeFormat::TwentyFourHour => 24,
        });
        payload.push(u8::from(state.config.show_date));
        let [year, month, day] = state
            .reading
            .and_then(ClockReading::date)
            .map(ClockDate::parts)
            .unwrap_or([0; 3]);
        payload.extend_from_slice(&year.to_le_bytes());
        payload.extend_from_slice(&[month as u8, day as u8]);
        Observation { payload }
    }

    fn render_frame(state: &Self::State) -> RenderFrame {
        render::render_frame(state)
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: FIXED_HZ }
    }
}

fn normalize_aspect_ratio(aspect_ratio: f32) -> f32 {
    if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
        aspect_ratio.clamp(MIN_ASPECT_RATIO, MAX_ASPECT_RATIO)
    } else {
        DEFAULT_ASPECT_RATIO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_lab_overrides_are_explicit_and_normal_startup_is_unchanged() {
        for (value, expected) in [
            ("1", ClockWaterLab::Cascade),
            ("cascade", ClockWaterLab::Cascade),
            ("displacement", ClockWaterLab::Displacement),
            ("displacement-control", ClockWaterLab::DisplacementControl),
            ("floating", ClockWaterLab::Floating),
            ("floating-control", ClockWaterLab::FloatingControl),
            ("sinking", ClockWaterLab::Sinking),
            ("rotating", ClockWaterLab::Rotating),
            ("rotating-control", ClockWaterLab::RotatingControl),
            ("multiple", ClockWaterLab::Multiple),
            ("multiple-control", ClockWaterLab::MultipleControl),
            ("spilling", ClockWaterLab::Spilling),
            ("spilling-control", ClockWaterLab::SpillingControl),
        ] {
            assert_eq!(ClockWaterLab::from_override(Some(value)), expected);
        }
        for value in [None, Some(""), Some("0"), Some("unknown")] {
            assert_eq!(ClockWaterLab::from_override(value), ClockWaterLab::Off);
        }
        assert_eq!(ClockConfig::default().water_lab, ClockWaterLab::Off);
    }

    fn reading(hour: u8, minute: u8, second: u8) -> ClockReading {
        ClockReading::new(hour, minute, second).unwrap()
    }

    #[test]
    fn reading_action_round_trips_and_rejects_invalid_payloads() {
        let action = ClockAction::set_reading(reading(19, 42, 7));
        assert_eq!(
            ClockAction::decode(&action),
            Some(ClockAction::SetReading(reading(19, 42, 7)))
        );

        assert_eq!(
            ClockAction::decode(&Action::scenario(
                CLOCK_ACTION_SET_READING,
                vec![2, 0, 24, 0, 0],
            )),
            None
        );
        assert_eq!(
            ClockAction::decode(&Action::scenario(
                CLOCK_ACTION_SET_READING,
                vec![1, 0, 19, 42, 7],
            )),
            None
        );
    }

    #[test]
    fn latest_valid_reading_wins_without_advancing_wall_time() {
        let mut state = ClockScenario::init(ClockConfig::default(), 9);
        let original_ids = state
            .segments()
            .iter()
            .map(|segment| segment.id)
            .collect::<Vec<_>>();
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading(10, 11, 12)),
                Action::scenario(CLOCK_ACTION_SET_READING, vec![1, 0, 99, 0, 0]),
                ClockAction::set_reading(reading(10, 12, 13)),
            ],
            Duration::from_secs(30),
        );

        assert_eq!(state.reading(), Some(reading(10, 12, 13)));
        assert_eq!(state.display().digits, [Some(1), Some(0), Some(1), Some(2)]);
        assert!(!state.display().colon_lit);
        assert_eq!(
            state
                .segments()
                .iter()
                .map(|segment| segment.id)
                .collect::<Vec<_>>(),
            original_ids
        );

        ClockScenario::step(&mut state, &[], Duration::from_secs(60));
        assert_eq!(state.reading(), Some(reading(10, 12, 13)));
    }

    #[test]
    fn observation_reports_sync_state_reading_and_format() {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 16.0 / 9.0,
                time_format: ClockTimeFormat::TwelveHour,
                ..ClockConfig::default()
            },
            0,
        );
        assert_eq!(
            ClockScenario::observe(&state).payload,
            vec![2, 0, 0, 255, 255, 255, 12, 0, 0, 0, 0, 0]
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading(23, 59, 58))],
            Duration::ZERO,
        );
        assert_eq!(
            ClockScenario::observe(&state).payload,
            vec![2, 0, 1, 23, 59, 58, 12, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn aspect_ratio_is_normalized_on_init_and_resize() {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: f32::NAN,
                ..ClockConfig::default()
            },
            0,
        );
        assert_eq!(state.aspect_ratio(), DEFAULT_ASPECT_RATIO);
        state.set_aspect_ratio(100.0);
        assert_eq!(state.aspect_ratio(), MAX_ASPECT_RATIO);
        state.set_aspect_ratio(0.0);
        assert_eq!(state.aspect_ratio(), DEFAULT_ASPECT_RATIO);
    }
}
