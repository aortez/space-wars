//! Shared types and traits across engine crates and scenarios.
//!
//! Stable contracts live here: the [`Scenario`] trait, input / observation
//! types, render primitives, and user [`Settings`].

use std::time::Duration;

use serde::{
    Deserialize, Serialize,
    de::{IgnoredAny, MapAccess, SeqAccess, Visitor},
};

mod activity_settings;
pub mod background;
pub mod brain_controls;
mod clock_arena;
mod clock_chess;
mod clock_digit_surfaces;
mod clock_font;
mod clock_message;
mod controller;
mod dirt_settings;
pub use activity_settings::{
    AutostartSettings, ChessSettings, ChessStrengthRange, ChessStrengthStop, MatchClimate,
    MatchSettings, MatchStart, Starfield,
};
pub use clock_arena::{
    ClockArenaAccounting, ClockArenaClaim, ClockArenaLimits, ClockArenaOwner, ClockArenaPopulation,
    ClockArenaRemap, ClockArenaState, ClockArenaStep, ClockArenaUnavailable, ClockBranchRecovery,
    ClockEvergreen,
};
pub use clock_chess::{
    ClockChessActor, ClockChessBird, ClockChessColor, ClockChessDecider, ClockChessDeparture,
    ClockChessEnding, ClockChessMatchState, ClockChessPhase, ClockChessPose, ClockChessPositions,
    ClockChessRefusal, ClockChessRefused, ClockChessResult, ClockChessRunState, ClockChessState,
};
pub use clock_digit_surfaces::{
    ClockDigitSurface, ClockDigitSurfaceState, ClockSurfaceAccounting, ClockSurfaceChange,
    ClockSurfaceChangeKind, ClockSurfaceLimits, ClockSurfaceRetirement, ClockSurfaceRetirements,
    ClockSurfaceSource, ClockSurfaceSourceCount,
};
pub use clock_font::{ClockFont, ClockFontPool, ClockFontSettings};
pub use controller::{ControllerBinding, ControllerControl, ControllerProfile, ControllerSource};
pub use dirt_settings::DirtMode;
pub mod render;

pub use clock_message::{ClockMarqueeMessage, ClockMessageError, MAX_CLOCK_MESSAGE_BYTES};
pub use render::*;

pub const DEFAULT_CONTROL_SOCKET: &str = "/tmp/spacewars-control.sock";

// -- Scenario trait -----------------------------------------------------------

/// A scenario is a runnable world hosted by the client or agent.
///
/// Implementors live under `scenarios/`. The host calls [`Scenario::step`] at
/// the cadence declared by [`Scenario::tick_model`] and reads observation /
/// render data between steps.
pub trait Scenario {
    type State;
    type Config;

    fn init(config: Self::Config, seed: u64) -> Self::State;
    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult;
    fn observe(state: &Self::State) -> Observation;
    fn render_frame(state: &Self::State) -> RenderFrame;

    /// Declared up front; the host's game loop honors it.
    fn tick_model() -> TickModel;
}

/// Tick model a scenario declares to the host.
#[derive(Debug, Clone, Copy)]
pub enum TickModel {
    /// Step at a fixed rate; host calls step() at this cadence.
    FixedTimestep { hz: u32 },
    /// Step called with whatever dt the host has accumulated.
    Variable,
    /// One step advances one native clock quantum (for example, one NTSC NES
    /// frame); realtime hosts pace those quanta independently of UI callbacks.
    EmulatorClock,
}

/// Result of a scenario step.
#[derive(Debug, Clone, Default)]
pub struct StepResult {
    pub terminated: bool,
}

// -- Actions & observations ---------------------------------------------------

/// A player, pointer, or agent action.
///
/// Scenario-specific actions retain the compact discriminant/payload shape.
/// Pointer input is shared so clients can unproject it once without teaching
/// simulations about window-system events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Scenario { kind: u32, payload: Vec<u8> },
    Pointer(PointerAction),
}

impl Action {
    pub fn scenario(kind: u32, payload: Vec<u8>) -> Self {
        Self::Scenario { kind, payload }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointerAction {
    pub position: RenderPoint,
    pub phase: PointerPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointerPhase {
    Press,
    Drag,
    Release,
    Cancel,
}

/// What a scenario hands to an agent each tick. Shape is per-scenario; the
/// container/transport is shared.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub payload: Vec<u8>,
}

// -- Errors -------------------------------------------------------------------

/// Expected simulation failures. Invariant violations should `panic!`, not
/// return this.
#[derive(Debug)]
pub enum SimError {
    InvalidAction,
}

impl core::fmt::Display for SimError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SimError::InvalidAction => write!(f, "invalid action for current state"),
        }
    }
}

impl std::error::Error for SimError {}

// -- Settings -----------------------------------------------------------------

/// User-persisted app settings. Loaded/saved by `engine-client`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub autostart: AutostartSettings,
    pub spacewars_match: MatchSettings,
    pub video: VideoSettings,
    pub audio: AudioSettings,
    pub controls: ControlBindings,
    pub launch: LaunchSettings,
    pub launcher: LauncherSettings,
    pub clock: ClockSettings,
    /// Local presentation preference. PNGs never enter the simulated Clock.
    pub local_clock_art: bool,
    pub chess: ChessSettings,
    pub nes: NesSettings,
    pub spacewars: SpacewarsSettings,
    pub surface_expedition: SurfaceExpeditionSettings,
    pub material_combat: MaterialCombatSettings,
    pub pizza: PizzaSettings,
    pub creature_brains: CreatureBrainSettings,
    pub runtime: RuntimeSettings,
    pub last_scenario: Option<String>,
}

/// Optional saved C3 creature brain slugs bound to live scenarios (`None` uses
/// the built-in scripted controller or human input).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatureBrainSettings {
    /// C3 brain slug (or JSON path) driving automatic Clock duck visits.
    pub clock_duck_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving automatic Clock crow visits.
    pub clock_crow_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving tanks in live Clock Tanks events.
    pub clock_tank_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving Spaceling Lab in autonomous mode.
    pub spaceling_lab_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving on-foot pilots in Spacewars surface scenarios.
    pub surface_pilot_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving ships aboard in Spacewars surface scenarios.
    pub spacewars_ship_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving autonomous play in the Falling NES scenario.
    pub falling_brain: Option<String>,
    /// C3 brain slug (or JSON path) driving autonomous play in user-supplied NES ROMs (e.g. SMB1).
    pub nes_brain: Option<String>,
}

/// Device-wide launcher presentation, independent of launch and simulation settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub show_all: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialCombatSettings {
    /// Experimental conserved dirt from impacts; opt-in for existing saves.
    pub loose_dirt: bool,
    pub dirt_mode: DirtMode,
    /// Seeded continental lakes and seas on Material Spacewars planets (#1044).
    pub water: bool,
    pub mission: MaterialCombatMission,
    pub asteroids: MaterialAsteroidSettings,
}

impl Default for MaterialCombatSettings {
    fn default() -> Self {
        Self {
            loose_dirt: false,
            dirt_mode: DirtMode::default(),
            water: true,
            mission: MaterialCombatMission::default(),
            asteroids: MaterialAsteroidSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialAsteroidSettings {
    /// Mean time between arrivals; zero disables the environmental stream.
    pub interval_seconds: u32,
    pub severity: MaterialAsteroidSeverity,
}
impl MaterialAsteroidSettings {
    pub fn normalized(self) -> Self {
        Self {
            interval_seconds: self.interval_seconds.min(60),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaterialAsteroidSeverity {
    Light,
    #[default]
    Mixed,
    Heavy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaterialCombatMission {
    #[default]
    Dogfight,
    Capture,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceExpeditionSettings {
    pub players: SurfaceExpeditionPlayers,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceExpeditionPlayers {
    #[default]
    #[serde(rename = "one")]
    One,
    #[serde(rename = "two")]
    Two,
}

impl SurfaceExpeditionPlayers {
    pub fn count(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    /// Show the host's submitted-frame and simulation-update rates in every scenario.
    pub show_fps: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fullscreen: false,
            show_fps: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub master_volume: f32,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master_volume: 0.25,
            muted: false,
        }
    }
}

impl AudioSettings {
    pub fn normalized(self) -> Self {
        Self {
            master_volume: if self.master_volume.is_finite() {
                self.master_volume.clamp(0.0, 1.0)
            } else {
                Self::default().master_volume
            },
            ..self
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlBindings {
    /// Local to this installation. Matching controller models share a profile;
    /// connection order and player assignments are deliberately not identities.
    pub controller_profiles: Vec<ControllerProfile>,
    /// Preferred device models, not connection IDs. Identical controllers can
    /// be assigned for the current session but cannot be uniquely remembered.
    pub player_1_device: Option<String>,
    pub player_2_device: Option<String>,
}

/// Player / AI mode when playing Super Mario Bros. in the NES Library.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesSmbPlayerMode {
    /// Manual human play (or configured `creature_brains.nes_brain` if set).
    #[default]
    Human,
    /// Real-time asynchronous Cadence predictive planner with live takeover.
    Cadence,
    /// Saved C3 neural network brain (configured `nes_brain` or highest-gen local SMB1 brain).
    Neural,
    /// Synchronized split-screen race: Cadence vs. Neural network.
    RaceCadenceVsNeural,
}

impl NesSmbPlayerMode {
    pub const ALL: [Self; 4] = [
        Self::Human,
        Self::Cadence,
        Self::Neural,
        Self::RaceCadenceVsNeural,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Human => "Human",
            Self::Cadence => "Cadence",
            Self::Neural => "Neural",
            Self::RaceCadenceVsNeural => "Race: Cadence vs Neural",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.label().eq_ignore_ascii_case(label.trim()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NesSettings {
    /// SHA-256 identity of the last user cartridge selected in the launcher.
    pub selected_rom_id: Option<String>,
    /// P1 controller / showcase mode for Super Mario Bros. cartridges.
    pub smb_player_mode: NesSmbPlayerMode,
    /// Show the live Cadence trajectory / Neural polar radar overlay.
    pub smb_ai_overlay: bool,
}

impl Default for NesSettings {
    fn default() -> Self {
        Self {
            selected_rom_id: None,
            smb_player_mode: NesSmbPlayerMode::Human,
            smb_ai_overlay: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClockTimeFormat {
    #[serde(rename = "12-hour")]
    TwelveHour,
    #[default]
    #[serde(rename = "24-hour")]
    TwentyFourHour,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockSettings {
    pub fonts: ClockFontSettings,
    pub time_format: ClockTimeFormat,
    /// Optional local weekday/date in the Clock's upper band; off in old settings.
    pub show_date: bool,
    pub week_start: ClockWeekStart,
    pub event_profile: ClockEventProfile,
    pub events: ClockEvents,
    pub marquee_preset: ClockMarqueePreset,
    pub marquee_message: ClockMarqueeMessage,
    pub rain_amount: ClockRainAmount,
    /// Chosen once per snowfall; live setting changes affect the next storm.
    pub snow_amount: ClockSnowAmount,
    /// Chosen once at admission; live setting changes affect the next crow.
    pub crow_water_tolerance: ClockCrowWaterTolerance,
    /// Chosen once per visit; live setting changes affect the next crow.
    pub crow_brains: ClockCrowBrainMode,
    /// Chosen once per event; live setting changes affect the next Tanks duel.
    pub tank_brains: ClockTankBrainMode,
    /// Chosen once per visit; live setting changes affect the next duck.
    pub duck_brains: ClockDuckBrainMode,
    /// Whether the corner lamps act on what they see, whatever the event
    /// profile; lively in old settings.
    pub lamps: ClockLampMode,
    /// A faint reading while an event carries the digit cells away.
    pub afterglow: ClockAfterglow,
    pub life_preset: ClockLifePreset,
    /// The look the Clock wears (#458); Auto in old settings.
    pub theme: ClockThemeChoice,
    /// Nighttime bedroom screen comfort schedule and mode (#1283); Off in old settings.
    pub bedtime: ClockBedtimeSettings,
}

/// Default Bedtime start: 20:00 (8:00 PM) local time.
pub const DEFAULT_CLOCK_BEDTIME_START_MINUTE: u16 = 20 * 60;
/// Default Bedtime end: 07:00 (7:00 AM) local time.
pub const DEFAULT_CLOCK_BEDTIME_END_MINUTE: u16 = 7 * 60;
/// Bedtime time-picker increment in minutes.
pub const CLOCK_BEDTIME_STEP_MINUTES: u16 = 30;
/// Number of half-hour stops in a 24-hour day (00:00..23:30).
pub const CLOCK_BEDTIME_STOPS: usize = 48;

/// How the Clock handles bedroom screen comfort during scheduled Bedtime hours (#1283).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockBedtimeMode {
    /// Always run at ordinary brightness and full event cadence.
    #[default]
    Off = 0,
    /// Render with a warm, low-luminance nightlight palette during Bedtime hours.
    Dim = 1,
    /// Sleep the display backlight during Bedtime hours; tap to peek in Dim mode.
    ScreenOff = 2,
}

impl ClockBedtimeMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Dim, Self::ScreenOff];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Dim => "Dim",
            Self::ScreenOff => "Screen off",
        }
    }
}

/// Persistent Bedtime schedule and quiet-nights settings (#1283).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockBedtimeSettings {
    pub mode: ClockBedtimeMode,
    /// Local Bedtime start in minutes since midnight (`0..1440`). Default `20:00`.
    pub start_minute: u16,
    /// Local Bedtime end in minutes since midnight (`0..1440`). Default `07:00`.
    pub end_minute: u16,
    /// Suppress bright/jarring automatic Clock events during Bedtime hours.
    pub quiet_nights: bool,
}

impl Default for ClockBedtimeSettings {
    fn default() -> Self {
        Self {
            mode: ClockBedtimeMode::Off,
            start_minute: DEFAULT_CLOCK_BEDTIME_START_MINUTE,
            end_minute: DEFAULT_CLOCK_BEDTIME_END_MINUTE,
            quiet_nights: true,
        }
    }
}

impl ClockBedtimeSettings {
    /// Clamps out-of-range persisted minute fields back to their defaults.
    pub const fn normalized(self) -> Self {
        Self {
            mode: self.mode,
            start_minute: if self.start_minute < 24 * 60 {
                self.start_minute
            } else {
                DEFAULT_CLOCK_BEDTIME_START_MINUTE
            },
            end_minute: if self.end_minute < 24 * 60 {
                self.end_minute
            } else {
                DEFAULT_CLOCK_BEDTIME_END_MINUTE
            },
            quiet_nights: self.quiet_nights,
        }
    }

    /// Whether `(hour, minute)` falls inside the half-open `[start, end)` window.
    /// Windows where `start > end` cross midnight cleanly; `start == end` is empty.
    pub const fn in_window(self, hour: u8, minute: u8) -> bool {
        if hour >= 24 || minute >= 60 {
            return false;
        }
        let s = self.normalized();
        if s.start_minute == s.end_minute {
            return false;
        }
        let now = (hour as u16) * 60 + (minute as u16);
        if s.start_minute < s.end_minute {
            now >= s.start_minute && now < s.end_minute
        } else {
            now >= s.start_minute || now < s.end_minute
        }
    }

    /// Whether Bedtime comfort mode is currently active. Stays inactive when
    /// `mode == Off` or local time is unknown (`None`).
    pub const fn is_active(self, reading_hm: Option<(u8, u8)>) -> bool {
        if matches!(self.mode, ClockBedtimeMode::Off) {
            return false;
        }
        match reading_hm {
            Some((hour, minute)) => self.in_window(hour, minute),
            None => false,
        }
    }

    /// Whether Quiet Nights event suppression is currently active.
    pub const fn quiet_active(self, reading_hm: Option<(u8, u8)>) -> bool {
        self.quiet_nights && self.is_active(reading_hm)
    }

    /// Formats a minute-of-day (`0..1440`) using the Clock's 12-hour or 24-hour format.
    pub fn format_minute(minute_of_day: u16, format: ClockTimeFormat) -> String {
        let clamped = minute_of_day % (24 * 60);
        let hour = clamped / 60;
        let minute = clamped % 60;
        match format {
            ClockTimeFormat::TwentyFourHour => format!("{hour:02}:{minute:02}"),
            ClockTimeFormat::TwelveHour => {
                let meridiem = if hour < 12 { "AM" } else { "PM" };
                let hour12 = match hour % 12 {
                    0 => 12,
                    value => value,
                };
                format!("{hour12}:{minute:02} {meridiem}")
            }
        }
    }

    /// Compact summary shown on the Clock Look page's Bedtime row.
    pub fn summary(self, format: ClockTimeFormat) -> String {
        let s = self.normalized();
        if s.mode == ClockBedtimeMode::Off {
            return "Off".into();
        }
        format!(
            "{} · {}–{}",
            s.mode.label(),
            Self::format_minute(s.start_minute, format),
            Self::format_minute(s.end_minute, format)
        )
    }
}

/// First column of the Clock's local month view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockWeekStart {
    #[default]
    Monday,
    Sunday,
}

impl ClockWeekStart {
    pub const ALL: [Self; 2] = [Self::Monday, Self::Sunday];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Monday => "Monday",
            Self::Sunday => "Sunday",
        }
    }
}

/// What the Calendar is showing, sampled at the same tick as the Clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCalendarState {
    pub ticks: u64,
    pub phase: String,
    pub opacity_milli: u16,
    /// Local year, month and day.
    pub date: [u16; 3],
    pub time: String,
    pub week_start: ClockWeekStart,
    /// Zero-based position of today in the six rows, in reading order.
    pub today_index: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockCalendarBlock {
    Active,
    Busy,
    NoDate,
    TooSmall,
}

impl ClockCalendarBlock {
    pub const fn notice(self) -> &'static str {
        match self {
            Self::Active => "Calendar is showing. Use Next to return to Clock.",
            Self::Busy => "Calendar waits for a quiet room",
            Self::NoDate => "Calendar needs the local date",
            Self::TooSmall => "Calendar needs a larger window",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockLifePreset {
    #[default]
    Random,
    Bloom,
    Quick,
    Rewind,
    LongRewind,
}

impl ClockLifePreset {
    pub const ALL: [Self; 5] = [
        Self::Random,
        Self::Bloom,
        Self::Quick,
        Self::Rewind,
        Self::LongRewind,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Random => "Random",
            Self::Bloom => "Bloom",
            Self::Quick => "Quick",
            Self::Rewind => "Rewind",
            Self::LongRewind => "Long rewind",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLifeEnding {
    Extinction,
    Still,
    Cycle(u8),
    Timeout,
    TimeUnknown,
}

/// A live reading of the cellular performance. The retained world is suspended
/// for the lifetime of this record. Generation counts run down during rewind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLifeState {
    pub preset: ClockLifePreset,
    pub seed: u64,
    pub ticks: u64,
    pub tick_limit: u64,
    pub generation_ticks: u64,
    pub grid: [usize; 2],
    pub digit_cells: usize,
    pub scenery_cells: usize,
    pub generation: usize,
    pub live: usize,
    pub ending: Option<ClockLifeEnding>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockAfterglow {
    Off = 0,
    Pinpoints = 1,
    Embers = 2,
    GhostDigits = 3,
    Constellations = 4,
    /// Pick once for each event that carries the face away.
    #[default]
    Random = 5,
}

impl ClockAfterglow {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Pinpoints,
        Self::Embers,
        Self::GhostDigits,
        Self::Constellations,
        Self::Random,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Pinpoints => "Pinpoints",
            Self::Embers => "Embers",
            Self::GhostDigits => "Ghost digits",
            Self::Constellations => "Constellations",
            Self::Random => "Random",
        }
    }
}

/// How the corner lamps behave, apart from the events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockLampMode {
    /// They rest at their steady glow.
    Steady = 0,
    /// They notice what moves and follow it, startle at knocks, light the
    /// digits that change and go out when their bulbs get too hot.
    #[default]
    Lively = 1,
}

impl ClockLampMode {
    pub const ALL: [Self; 2] = [Self::Steady, Self::Lively];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Steady => "Steady",
            Self::Lively => "Lively",
        }
    }
}

/// The look the Clock wears: its ordinary one or a season's (#455).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockTheme {
    /// Cyan digits on the dark wall.
    #[default]
    Normal = 0,
    /// Warm-white digits, red and green accents, and a string of colored
    /// lights under the canopy (#460).
    Christmas = 1,
}

impl ClockTheme {
    pub const ALL: [Self; 2] = [Self::Normal, Self::Christmas];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Christmas => "Christmas",
        }
    }
}

/// The look chosen for the Clock (#455). Auto wears a season's look on that
/// season's nights and the ordinary one otherwise. Any other choice holds at
/// every date and time, and with no time at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockThemeChoice {
    #[default]
    Auto = 0,
    Normal = 1,
    Christmas = 2,
}

impl ClockThemeChoice {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Normal, Self::Christmas];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Normal => "Normal",
            Self::Christmas => "Christmas",
        }
    }
}

/// Most visitors dislike rain; an occasional hardy bird tolerates much more.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockCrowWaterTolerance {
    #[default]
    Varied = 0,
    Shy = 1,
    Hardy = 2,
}

impl ClockCrowWaterTolerance {
    pub const ALL: [Self; 3] = [Self::Varied, Self::Shy, Self::Hardy];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Varied => "Varied",
            Self::Shy => "Shy",
            Self::Hardy => "Hardy",
        }
    }
}

/// How Clock duck visits choose between trained neural brains and scripted
/// (`Careful` / `Flowing`) ducks. `Mix` blends all installed brains with
/// scripted visits and falls back cleanly to scripted when no brains exist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockDuckBrainMode {
    #[default]
    Mix = 0,
    Neural = 1,
    Scripted = 2,
}

impl ClockDuckBrainMode {
    pub const ALL: [Self; 3] = [Self::Mix, Self::Neural, Self::Scripted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mix => "Mix",
            Self::Neural => "Neural",
            Self::Scripted => "Scripted",
        }
    }

    pub const fn roster_spec(self) -> Option<&'static str> {
        match self {
            Self::Mix => Some("mix"),
            Self::Neural => Some("neural"),
            Self::Scripted => None,
        }
    }
}

/// How Clock crow visits choose between trained neural Joust brains and
/// scripted crows. `Mix` blends all installed crow brains with scripted visits
/// and falls back cleanly to scripted when no crow brains exist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockCrowBrainMode {
    #[default]
    Mix = 0,
    Neural = 1,
    Scripted = 2,
}

impl ClockCrowBrainMode {
    pub const ALL: [Self; 3] = [Self::Mix, Self::Neural, Self::Scripted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mix => "Mix",
            Self::Neural => "Neural",
            Self::Scripted => "Scripted",
        }
    }

    pub const fn roster_spec(self) -> Option<&'static str> {
        match self {
            Self::Mix => Some("mix"),
            Self::Neural => Some("neural"),
            Self::Scripted => None,
        }
    }
}

/// How Clock Tanks events choose between trained neural tank brains and
/// scripted Scorched Earth AI. `Mix` blends all installed tank brains with
/// scripted seats and falls back cleanly to scripted when no tank brains exist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockTankBrainMode {
    #[default]
    Mix = 0,
    Neural = 1,
    Scripted = 2,
}

impl ClockTankBrainMode {
    pub const ALL: [Self; 3] = [Self::Mix, Self::Neural, Self::Scripted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mix => "Mix",
            Self::Neural => "Neural",
            Self::Scripted => "Scripted",
        }
    }

    pub const fn roster_spec(self) -> Option<&'static str> {
        match self {
            Self::Mix => Some("mix"),
            Self::Neural => Some("neural"),
            Self::Scripted => None,
        }
    }
}

/// Amount per Rain visit, independent of the global event frequency.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockRainAmount {
    #[default]
    Varied = 0,
    Light = 1,
    Medium = 2,
    Heavy = 3,
}

impl ClockRainAmount {
    pub const ALL: [Self; 4] = [Self::Varied, Self::Light, Self::Medium, Self::Heavy];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Varied => "Varied",
            Self::Light => "Light",
            Self::Medium => "Medium",
            Self::Heavy => "Heavy",
        }
    }
}

/// Depth per Snow visit, independent of the global event frequency.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockSnowAmount {
    #[default]
    Varied = 0,
    Flurry = 1,
    Deep = 2,
}

impl ClockSnowAmount {
    pub const ALL: [Self; 3] = [Self::Varied, Self::Flurry, Self::Deep];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Varied => "Varied",
            Self::Flurry => "Flurry",
            Self::Deep => "Deep",
        }
    }
}

/// Ownership of Clock's ordinary floor, not the geometry of a custom event arena.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockFloorMode {
    #[default]
    Closed,
    DrainOpen,
    EventOwned,
}

impl ClockFloorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::DrainOpen => "drain-open",
            Self::EventOwned => "event-owned",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockRainDuckPhase {
    Waiting,
    Opening,
    Floating,
    Exited,
    NotSpawned,
    Reclaimed,
    HandedOff,
}

/// Versioned Clock water physics profile reported in live event diagnostics.
/// Older pre-#446 payloads omit this field and deserialize as `BaselineV1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockWaterProfile {
    #[default]
    BaselineV1,
    CandidateV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockRainState {
    /// Physical water profile active in this event's `WaterWorld`.
    #[serde(default)]
    pub water_profile: ClockWaterProfile,
    /// Conservative connected-stream breakup transitions recorded in this event.
    #[serde(default)]
    pub stream_breakups: u64,
    /// Rain uses a stable visiting duck's course instead of its responsive floor
    /// and passive duck. The course outlives the visiting actor until Rain ends.
    #[serde(default)]
    pub duck_course: bool,
    /// This event has hosted an automatic/player visit; no extra passive duck.
    #[serde(default)]
    pub duck_joined: bool,
    pub seed: u64,
    /// The resolved amount for this visit; settings may still say Varied.
    pub amount: ClockRainAmount,
    pub requested_microunits: u64,
    /// Requested source budget whose delivery time has arrived, not yet liquid.
    pub scheduled_microunits: u64,
    pub injected_microunits: u64,
    pub pooled_microunits: u64,
    pub in_flight_microunits: u64,
    pub drained_microunits: u64,
    pub reclaimed_microunits: u64,
    pub parcels: usize,
    pub source_limited_ticks: u64,
    pub water_limited_ticks: u64,
    #[serde(default)]
    pub drain_splash_bursts: u64,
    /// Cumulative redirected water, not an additional volume-ledger category.
    #[serde(default)]
    pub drain_splash_microunits: u64,
    #[serde(default)]
    pub drain_splash_suppressed: u64,
    /// Applied physical/visible digits; a rare capacity deferral can lag the reading.
    #[serde(default)]
    pub surface_digits: [Option<u8>; 4],
    #[serde(default)]
    pub surface_water_microunits: u64,
    #[serde(default)]
    pub drip_parcels_emitted: u64,
    /// Collected parcels that imparted a local wet-surface impulse.
    #[serde(default)]
    pub surface_impacts: u64,
    #[serde(default)]
    pub surface_change_pending: bool,
    /// Deferred update attempts, including control-only time corrections.
    #[serde(default)]
    pub surface_change_deferrals: u64,
    /// Event-owned floor opening, 0 (flat/closed) to 1000 (fully open).
    #[serde(default)]
    pub floor_open_milli: u32,
    /// Floor volume / original floor width, in world units × 1000.
    /// Excludes airborne water and water still held on digit ledges.
    #[serde(default)]
    pub floor_load_milli: u32,
    #[serde(default)]
    pub floor_motion_deferrals: u64,
    #[serde(default)]
    pub floor_clearance_holds: u64,
    pub entry_depth_milli: u32,
    pub required_depth_milli: u32,
    pub duck_phase: ClockRainDuckPhase,
    pub duck_spawns: u32,
    pub duck_position_milli: Option<[i32; 2]>,
    pub duck_velocity_milli: Option<[i32; 2]>,
    pub duck_angle_milli: Option<i32>,
    pub submerged_milli: u32,
    pub door_open_milli: u32,
    /// The lightning strikes this shower plans, none in light rain, and how
    /// many have struck.
    #[serde(default)]
    pub strikes_planned: u32,
    #[serde(default)]
    pub strikes: u32,
    /// How bright the room flashes this tick, 0 to 1000.
    #[serde(default)]
    pub flash_milli: u32,
    #[serde(default)]
    pub last_strike: Option<ClockRainStrike>,
}

/// What a lightning bolt struck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockStrikeTarget {
    /// The top of a lit cell.
    Digit,
    /// Water standing on the floor.
    Water,
    Floor,
}

/// A shower's latest lightning strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockRainStrike {
    /// The shower's tick it struck on.
    pub tick: u64,
    pub strokes: u32,
    /// Where the bolt left the canopy and where it struck, in world units ×
    /// 1000.
    pub top_milli: [i32; 2],
    pub ground_milli: [i32; 2],
    pub target: ClockStrikeTarget,
}

/// Bounded recipes, not separate scheduler events. The choice is captured when
/// Marquee starts; changing it does not interrupt an animation already playing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockMarqueePreset {
    ClockChase = 0,
    ClockWave = 1,
    ClockSpin = 2,
    DigitSpin = 3,
    TextScroll = 4,
    TextRibbon = 5,
    TextSpin = 6,
    #[default]
    Random = 7,
}

impl ClockMarqueePreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClockChase => "clock-chase",
            Self::ClockWave => "clock-wave",
            Self::ClockSpin => "clock-spin",
            Self::DigitSpin => "digit-spin",
            Self::TextScroll => "text-scroll",
            Self::TextRibbon => "text-ribbon",
            Self::TextSpin => "text-spin",
            Self::Random => "random",
        }
    }

    pub const CONCRETE: [Self; 7] = [
        Self::ClockChase,
        Self::ClockWave,
        Self::ClockSpin,
        Self::DigitSpin,
        Self::TextScroll,
        Self::TextRibbon,
        Self::TextSpin,
    ];

    pub const ALL: [Self; 8] = [
        Self::ClockChase,
        Self::ClockWave,
        Self::ClockSpin,
        Self::DigitSpin,
        Self::TextScroll,
        Self::TextRibbon,
        Self::TextSpin,
        Self::Random,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ClockChase => "Clock chase",
            Self::ClockWave => "Clock wave",
            Self::ClockSpin => "Clock spin",
            Self::DigitSpin => "Digit spin",
            Self::TextScroll => "Text scroll",
            Self::TextRibbon => "Text ribbon",
            Self::TextSpin => "Text spin",
            Self::Random => "Random",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockMarqueeState {
    pub preset: ClockMarqueePreset,
    pub content: String,
    pub cell_count: usize,
    pub group_count: usize,
    pub progress_milli: u32,
    pub scrolling: bool,
    pub waving: bool,
    pub rotation_target: Option<String>,
    pub lighting: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockEventTrigger {
    Periodic,
    TimeChange,
    Calendar,
}

impl ClockEventTrigger {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Periodic => "periodic",
            Self::TimeChange => "time-change",
            Self::Calendar => "calendar",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockCellSwapPattern {
    Shuffle,
    MirrorHorizontal,
    MirrorVertical,
}

impl ClockCellSwapPattern {
    pub const ALL: [Self; 3] = [Self::Shuffle, Self::MirrorHorizontal, Self::MirrorVertical];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCellSwapState {
    pub pattern: ClockCellSwapPattern,
    pub from_digits: [Option<u8>; 4],
    pub to_digits: [Option<u8>; 4],
    pub elapsed_ticks: u64,
    pub progress_milli: u32,
    pub participating_cells: u32,
    pub moving_cells: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDigitSlideState {
    pub from_digits: [Option<u8>; 4],
    pub to_digits: [Option<u8>; 4],
    pub changed_slots: [bool; 4],
    pub progress_milli: u32,
    /// Manual previews roll the current digits, without fabricating a reading.
    pub preview: bool,
}

/// Reel phase and lock progress for the Slot Machine event. `retargets` counts
/// the readings adopted mid-spin, which is how the event proves it lands on live
/// time rather than on a snapshot taken when it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSlotMachineState {
    pub phase: ClockSlotMachinePhase,
    pub target_digits: [Option<u8>; 4],
    pub locked_slots: [bool; 4],
    /// Thousandths of a glyph each reel has travelled past its last whole stop.
    pub reel_offset_milli: [u32; 4],
    pub glyphs_passed: [u32; 4],
    pub retargets: u32,
    /// Manual previews spin the live reading, without fabricating a time.
    pub preview: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ClockSlotMachinePhase {
    #[default]
    SpinUp,
    Spinning,
    Settling,
    Payout,
}

impl ClockSlotMachinePhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpinUp => "spin-up",
            Self::Spinning => "spinning",
            Self::Settling => "settling",
            Self::Payout => "payout",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum ClockEventKind {
    Falling = 0,
    ColorCycle = 1,
    Meltdown = 2,
    Duck = 3,
    Marquee = 4,
    DigitSlide = 5,
    Rain = 6,
    Crow = 7,
    Explosion = 8,
    Aquarium = 9,
    CellSwap = 10,
    Grass = 11,
    SlotMachine = 12,
    Spider = 13,
    Coins = 14,
    Tanks = 15,
    Chess = 16,
    Snow = 17,
    Evergreen = 18,
    Cocoa = 19,
    Life = 20,
    Santa = 21,
    NewYear = 22,
    CountingSheep = 23,
    Calendar = 24,
    NightSky = 25,
}

impl ClockEventKind {
    pub const ALL: [Self; 26] = [
        Self::Falling,
        Self::ColorCycle,
        Self::Meltdown,
        Self::Duck,
        Self::Marquee,
        Self::DigitSlide,
        Self::Rain,
        Self::Crow,
        Self::Explosion,
        Self::Aquarium,
        Self::CellSwap,
        Self::Grass,
        Self::SlotMachine,
        Self::Spider,
        Self::Coins,
        Self::Tanks,
        Self::Chess,
        Self::Snow,
        Self::Evergreen,
        Self::Cocoa,
        Self::Life,
        Self::Santa,
        Self::NewYear,
        Self::CountingSheep,
        Self::Calendar,
        Self::NightSky,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Falling => "falling",
            Self::ColorCycle => "color-cycle",
            Self::Meltdown => "meltdown",
            Self::Duck => "duck",
            Self::Marquee => "marquee",
            Self::DigitSlide => "digit-slide",
            Self::Rain => "rain",
            Self::Crow => "crow",
            Self::Explosion => "explosion",
            Self::Aquarium => "aquarium",
            Self::CellSwap => "cell-swap",
            Self::Grass => "grass",
            Self::SlotMachine => "slot-machine",
            Self::Spider => "spider",
            Self::Coins => "coins",
            Self::Tanks => "tanks",
            Self::Chess => "chess",
            Self::Snow => "snow",
            Self::Evergreen => "evergreen",
            Self::Cocoa => "cocoa",
            Self::Life => "life",
            Self::Santa => "santa",
            Self::NewYear => "new-year",
            Self::CountingSheep => "counting-sheep",
            Self::Calendar => "calendar",
            Self::NightSky => "night-sky",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Falling => "Falling",
            Self::ColorCycle => "Color Cycle",
            Self::Meltdown => "Meltdown",
            Self::Duck => "Duck",
            Self::Marquee => "Marquee",
            Self::DigitSlide => "Digit Slide",
            Self::Rain => "Rain",
            Self::Crow => "Crow",
            Self::Explosion => "Explosion",
            Self::Aquarium => "Aquarium",
            Self::CellSwap => "Cell Swap",
            Self::Grass => "Grass",
            Self::SlotMachine => "Slot Machine",
            Self::Spider => "Spider",
            Self::Coins => "Coins",
            Self::Tanks => "Tanks",
            Self::Chess => "Chess",
            Self::Snow => "Snow",
            Self::Evergreen => "Evergreen",
            Self::Cocoa => "Cocoa",
            Self::Life => "Game of Life",
            Self::Santa => "Santa",
            Self::NewYear => "New Year",
            Self::CountingSheep => "Counting Sheep",
            Self::Calendar => "Calendar",
            Self::NightSky => "Night Sky",
        }
    }
}

/// Live diagnostics for the Night Sky aurora and meteor shower appearance event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockNightSkyState {
    pub ticks: u64,
    /// Combined sky effect strength in 0..=1000.
    pub strength_milli: u32,
    pub star_count: u32,
    pub active_meteors: u32,
    pub meteors_seen: u32,
    pub bolides_seen: u32,
    pub wake_embers: u32,
    #[serde(default)]
    pub active_meteorites: u32,
    #[serde(default)]
    pub meteorites_spawned: u32,
    #[serde(default)]
    pub digit_bounces: u32,
    #[serde(default)]
    pub floor_bounces: u32,
    #[serde(default)]
    pub spark_bounces: u32,
}

/// Physical snow and the water it became. Areas are millionths of a square
/// meter of meltwater, including the equivalent carried by frozen parcels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSnowState {
    pub ticks: u64,
    pub finished: bool,
    pub interrupted: bool,
    pub emitted: usize,
    pub airborne: usize,
    pub on_digits: usize,
    pub on_floor: usize,
    pub on_tree: usize,
    pub on_actor: usize,
    pub tree_load_kg: u64,
    pub peak_tree_load_kg: u64,
    pub shed: u64,
    pub peak_live: usize,
    pub peak_contacts: usize,
    pub peak_water_parcels: usize,
    pub throttled: u64,
    pub deferred: u64,
    pub admitted: u64,
    pub frozen: u64,
    pub exited: u64,
    pub melted: u64,
    pub pooled: u64,
    pub in_flight: u64,
    pub drained: u64,
    pub reclaimed_water: u64,
    pub reclaimed_snow: u64,
    /// Whether this snowfall uses deep snowpack accumulation.
    #[serde(default)]
    pub deep_drift: bool,
    /// Peak packed snowdrift crest height above the floor, in millimeters.
    #[serde(default)]
    pub peak_drift_milli: u32,
}

/// Snapshot of one member of the flock, with a stable one-based number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSheepMotion {
    pub number: u8,
    pub position_mm: [i32; 2],
    pub velocity_mm_s: [i32; 2],
    pub grounded: bool,
    pub in_flight: bool,
    pub attempts: u8,
    pub cleared: bool,
    pub landed: bool,
    pub blocked: bool,
    pub exited: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockSheepEnding {
    Completed,
    Blocked,
    TimedOut,
    Cancelled,
}

/// The active flock, or its last result until the next visit or restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSheepState {
    pub phase: String,
    pub ticks: u64,
    pub moving_right: bool,
    pub fence_x_mm: i32,
    pub fence_height_mm: u32,
    pub admitted: u8,
    pub crossed: u8,
    pub exited: u8,
    pub ending: Option<ClockSheepEnding>,
    pub flock: Vec<ClockSheepMotion>,
}

/// Automatic event selection. Explicit previews also work for disabled events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockEvents {
    pub falling: bool,
    pub color_cycle: bool,
    pub meltdown: bool,
    pub duck: bool,
    pub marquee: bool,
    pub digit_slide: bool,
    pub rain: bool,
    pub crow: bool,
    pub explosion: bool,
    pub aquarium: bool,
    pub cell_swap: bool,
    pub grass: bool,
    pub slot_machine: bool,
    pub spider: bool,
    pub coins: bool,
    pub tanks: bool,
    pub chess: bool,
    pub snow: bool,
    pub evergreen: bool,
    pub cocoa: bool,
    pub life: bool,
    pub santa: bool,
    pub new_year: bool,
    pub counting_sheep: bool,
    pub calendar: bool,
    pub night_sky: bool,
}

impl Default for ClockEvents {
    fn default() -> Self {
        Self {
            falling: true,
            color_cycle: true,
            meltdown: true,
            duck: true,
            marquee: true,
            digit_slide: true,
            rain: true,
            crow: true,
            explosion: true,
            aquarium: true,
            cell_swap: true,
            grass: true,
            slot_machine: true,
            spider: true,
            coins: true,
            tanks: true,
            chess: true,
            snow: true,
            evergreen: true,
            cocoa: true,
            life: true,
            santa: true,
            new_year: true,
            counting_sheep: true,
            calendar: true,
            night_sky: true,
        }
    }
}

impl ClockEvents {
    pub const fn enabled(self, kind: ClockEventKind) -> bool {
        match kind {
            ClockEventKind::Falling => self.falling,
            ClockEventKind::ColorCycle => self.color_cycle,
            ClockEventKind::Meltdown => self.meltdown,
            ClockEventKind::Duck => self.duck,
            ClockEventKind::Marquee => self.marquee,
            ClockEventKind::DigitSlide => self.digit_slide,
            ClockEventKind::Rain => self.rain,
            ClockEventKind::Crow => self.crow,
            ClockEventKind::Explosion => self.explosion,
            ClockEventKind::Aquarium => self.aquarium,
            ClockEventKind::CellSwap => self.cell_swap,
            ClockEventKind::Grass => self.grass,
            ClockEventKind::SlotMachine => self.slot_machine,
            ClockEventKind::Spider => self.spider,
            ClockEventKind::Coins => self.coins,
            ClockEventKind::Tanks => self.tanks,
            ClockEventKind::Chess => self.chess,
            ClockEventKind::Snow => self.snow,
            ClockEventKind::Evergreen => self.evergreen,
            ClockEventKind::Cocoa => self.cocoa,
            ClockEventKind::Life => self.life,
            ClockEventKind::Santa => self.santa,
            ClockEventKind::NewYear => self.new_year,
            ClockEventKind::CountingSheep => self.counting_sheep,
            ClockEventKind::Calendar => self.calendar,
            ClockEventKind::NightSky => self.night_sky,
        }
    }
}

/// On-demand preview/operator actions for Christmas presents in the Clock room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockPresentsAction {
    /// Place a fresh wrapped set of Christmas presents under the tree (or floor flank).
    Seed,
    /// Enable Christmas-morning visitor-contact unwrapping immediately (seeding
    /// wrapped presents first if none are on the floor).
    Unwrap,
    /// Start the 2:00 PM turn-to-dirt crumble animation for all presents on the floor.
    Decay,
}

impl ClockPresentsAction {
    pub const ALL: [Self; 3] = [Self::Seed, Self::Unwrap, Self::Decay];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::Unwrap => "unwrap",
            Self::Decay => "decay",
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Self::Seed => 0,
            Self::Unwrap => 1,
            Self::Decay => 2,
        }
    }

    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Seed),
            1 => Some(Self::Unwrap),
            2 => Some(Self::Decay),
            _ => None,
        }
    }
}

/// Live summary of Santa's Christmas presents in the Clock room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ClockPresentsState {
    pub total: usize,
    pub wrapped: usize,
    pub opening: usize,
    pub opened: usize,
    pub turning_to_dirt: usize,
    /// True when Christmas-morning unwrapping is active (Dec 25 09:00–13:59 or preview).
    pub unwrap_ready: bool,
}

/// Persistent Clock habitat and paid plant diagnostics, including between events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockGrassState {
    #[serde(default)]
    pub loose_tissues: usize,
    #[serde(default)]
    pub active_contacts: usize,
    #[serde(default)]
    pub recovered: u64,
    #[serde(default)]
    pub growth: [u64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling_optics: Option<ClockCeilingOptics>,
    #[serde(default)]
    pub ceiling_phase: String,
    #[serde(default)]
    pub ceiling_elapsed_ms: u64,
    #[serde(default)]
    pub ceiling_opening_milli: u16,
    #[serde(default)]
    pub ceiling_sequence: u64,
    #[serde(default)]
    pub ceiling_deliveries: u64,
    #[serde(default)]
    pub ceiling_cancellations: u64,
    #[serde(default)]
    pub ceiling_pending_material: usize,
    #[serde(default)]
    pub ceiling_planned_material: u64,
    #[serde(default)]
    pub ceiling_committed_material: u64,
    #[serde(default)]
    pub ceiling_cancelled_material: u64,
    /// Grass tissue only. A retained moss mat outlives the patch it succeeded,
    /// so it is counted on its own rather than folded into these totals.
    #[serde(default)]
    pub stressed_tissues: usize,
    #[serde(default)]
    pub dead_tissues: usize,
    #[serde(default)]
    pub moss_tissues: usize,
    #[serde(default)]
    pub moss_stressed: usize,
    #[serde(default)]
    pub moss_dead: usize,
    pub biology_tick: u64,
    pub soil_added: u64,
    pub soil_retained: usize,
    pub soil_exported: u64,
    pub living_tissues: usize,
    pub mature_blades: usize,
    pub shoots: usize,
    pub organisms: Vec<u64>,
    pub reserves: [u64; 3],
    pub intake: [u64; 3],
    pub maintenance: [u64; 3],
    pub development: [u64; 3],
    pub seeded: usize,
    pub refusal: Option<String>,
    pub intensity: u16,
    pub optical_refusals: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspection: Option<ClockGrassInspection>,
}

/// Same completed simulation boundary used by sunlight presentation and queries.
/// Coordinates are world units ×1000; intensities are ordinary 0–1000 units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCeilingOptics {
    pub simulation_tick: u64,
    pub geometry_generation: u64,
    /// First opening's identity and its left, right and ceiling coordinates.
    /// Retained so a state written by the single-opening build still loads.
    pub source_id: [u64; 2],
    pub aperture_milli: [i32; 3],
    /// Every live opening, left to right. Empty in a state written before the
    /// ceiling could break in more than one place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apertures: Vec<ClockCeilingAperture>,
    pub collider_generations: Vec<[u64; 4]>,
    pub moving_blocker: Option<[u64; 2]>,
    pub silhouettes_milli: Vec<Vec<[i32; 2]>>,
    pub samples: Vec<ClockCeilingSample>,
}

/// One ceiling opening, in the same world mill units as the samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCeilingAperture {
    pub source_id: [u64; 2],
    pub aperture_milli: [i32; 3],
}

/// One fresh receiver: total and aperture-only intensity plus its first blocker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCeilingSample {
    pub position_milli: [i32; 2],
    pub intensity: u16,
    pub sunlight: u16,
    pub first_blocker: Option<[u64; 2]>,
}

/// Bounded read-only view of one retained organism, in stable material cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockGrassInspection {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooting: Vec<ClockRootAttempt>,
    pub organism: Option<u64>,
    pub tissues: Vec<ClockGrassTissue>,
    pub connections: Vec<[u64; 2]>,
    pub soil_cells: Vec<[i32; 2]>,
    pub development_per_size: [u64; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockRootAttempt {
    pub parent: u64,
    pub tip: [i32; 2],
    pub settled_ms: u64,
    pub growth_ms: u64,
    pub phase: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockGrassTissue {
    #[serde(default)]
    pub stores: [u64; 3],
    pub id: u64,
    pub cell: [i32; 2],
    pub role: String,
    pub size: u16,
    pub health: u16,
    pub development: [u64; 3],
    pub invested: [u64; 3],
    pub support: Option<[u64; 2]>,
}

/// Aquarium actors are steering agents, not native physics bodies. Water uses
/// the shared height-column solver; glyphs obstruct fish without displacing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockAquariumState {
    /// Physical water profile active in this event's `WaterWorld`.
    #[serde(default)]
    pub water_profile: ClockWaterProfile,
    /// Conservative connected-stream breakup transitions recorded in this event.
    #[serde(default)]
    pub stream_breakups: u64,
    pub seed: u64,
    pub admitted: u32,
    /// Neon tetras, zebra danios, corydoras, in that order.
    pub live_by_species: [u32; 3],
    pub exited: u32,
    /// Deadline cleanup is a failed departure, never counted as an exit.
    pub failed_exits: u32,
    pub scatter_events: u64,
    pub regroup_events: u64,
    pub geometry_revisions: u64,
    pub clearance_corrections: u64,
    #[serde(default)]
    pub duck_clearance_corrections: u64,
    pub navigation_searches: u64,
    pub shared_arena: bool,
    pub water_steps: u64,
    pub native_steps: u64,
    #[serde(default)]
    pub water_parcels: usize,
    /// Highest parcel count after a water step, before residual cleanup.
    #[serde(default)]
    pub peak_water_parcels: usize,
    pub floor_open_milli: u32,
    #[serde(default)]
    pub floor_tilt_millidegrees: u32,
    pub injected_microunits: u64,
    pub pooled_microunits: u64,
    pub in_flight_microunits: u64,
    pub drained_microunits: u64,
    pub reclaimed_microunits: u64,
    pub water_limited_ticks: u64,
}

/// Bounded physical debris diagnostics; phase/timing live on the timed event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockExplosionState {
    pub cells: u32,
    pub live_cells: u32,
    pub max_cells: u32,
    pub shared_arena: bool,
}

/// Bounded coin diagnostics; phase/timing live on the timed event. The
/// batch is Explosion's, so the first fields are its fields; the rest are
/// the magpie's, which gathers from the pile while the batch holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCoinsState {
    pub cells: u32,
    pub live_cells: u32,
    pub max_cells: u32,
    pub shared_arena: bool,
    /// Coins the magpie has carried out of view. They do not come home.
    #[serde(default)]
    pub taken: u32,
    /// The guest, from the moment the coins have landed until it is gone.
    #[serde(default)]
    pub magpie: Option<ClockMagpieState>,
}

/// Where the magpie is in its visit. `Away` is between trips, and after the
/// last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockMagpiePhase {
    Away,
    Entering,
    Flying,
    Landed,
    Hopping,
    Taking,
    Leaving,
}

impl ClockMagpiePhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Away => "away",
            Self::Entering => "entering",
            Self::Flying => "flying",
            Self::Landed => "landed",
            Self::Hopping => "hopping",
            Self::Taking => "taking",
            Self::Leaving => "leaving",
        }
    }
}

/// The magpie that gathers coins: a drawn bird on the crow's flight
/// controller, never a rigid body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockMagpieState {
    pub phase: ClockMagpiePhase,
    pub phase_tick: u64,
    /// Its feet, in world mill units.
    pub position_milli: [i32; 2],
    pub facing_right: bool,
    /// Which side of the view it comes from and carries its coins to.
    pub home_right: bool,
    /// The coin it is after, by its place in the batch.
    pub target: Option<u32>,
    /// Whether a coin is in its beak.
    pub carrying: bool,
    /// Trips that carried a coin out of view.
    pub trips: u32,
    /// Trips it gave up: the coin was gone, or the approach ran out of time.
    pub abandoned: u32,
}

/// The two CPU tanks and their bounded event-owned material in Clock's arena.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockTanksState {
    pub seed: u64,
    pub tick: u64,
    pub combat_ticks: u64,
    pub scale_milli: u32,
    pub health_milli: [u32; 2],
    pub present: [bool; 2],
    pub supported: [bool; 2],
    pub positions_milli: [[i32; 2]; 2],
    pub tank_ids: [u64; 2],
    pub terrain_ids: Vec<u64>,
    pub bodies: u32,
    pub terrain_cells: u64,
    pub loose_cells: u32,
    pub shells: u32,
    pub shots: u64,
    /// The shells each tank has fired, a rebuilt tank's before and after it
    /// blew up.
    #[serde(default)]
    pub tank_shots: [u64; 2],
    pub result: Option<String>,
    pub converted_cells: u32,
    /// Pieces of the losers still whole, not yet turned to dirt.
    #[serde(default)]
    pub pieces: u32,
    pub retired_tank_mass_milli: u32,
    pub conversion_area_milli: u32,
    pub entry_failure: Option<String>,
    /// The two CPUs, as Scorched Earth's bot button names them.
    #[serde(default)]
    pub cpu: [String; 2],
    /// Whether each CPU is dodging a shell, from when it sets off until the
    /// shell lands.
    #[serde(default)]
    pub dodging: [bool; 2],
    /// Shells the face has stopped.
    #[serde(default)]
    pub face_hits: u32,
    /// Digit cells the shells have knocked loose.
    #[serde(default)]
    pub knocked_loose: u32,
    /// How each side's spaceling gets out if its tank blows up, as the
    /// fight's seed rolled it, or none for one that does not get out.
    #[serde(default)]
    pub ejections: [Option<ClockTanksEjection>; 2],
    /// Each side's spaceling, once it has got out.
    #[serde(default)]
    pub survivors: [Option<ClockTanksSurvivor>; 2],
    /// A loser's tank being rebuilt from its dirt, from when the cells start
    /// back, and the sudden-death round it fights.
    #[serde(default)]
    pub rebuild: Option<ClockTanksRebuild>,
}

/// A loser's spaceling rebuilding its tank from the tank's dirt, and the
/// sudden-death round the rebuilt tank fights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockTanksRebuild {
    /// The side whose tank is rebuilt.
    pub slot: u8,
    pub stage: ClockTanksRebuildStage,
    /// The fight's first result, which the sudden death reopens.
    pub first_result: String,
    /// Whether the winner fired at the dirt as it crawled back.
    pub fired: bool,
    /// How long the sudden death has lasted, in ticks.
    pub sudden_death_ticks: u64,
}

/// How far a rebuild has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTanksRebuildStage {
    /// The dirt crawling back into the tank.
    Crawling,
    /// The tank rebuilt, from when its cells are all home.
    Rebuilt,
    /// The winner's shell scattered the dirt first.
    Scattered,
    /// The aftermath ran out first, and the dirt fell where it was.
    Abandoned,
}

impl ClockTanksRebuildStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crawling => "crawling",
            Self::Rebuilt => "rebuilt",
            Self::Scattered => "scattered",
            Self::Abandoned => "abandoned",
        }
    }
}

/// How a losing tank's spaceling gets out as the tank blows up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTanksEjection {
    /// The blast throws it clear.
    Thrown,
    /// It rides out in an escape pod.
    Pod,
}

impl ClockTanksEjection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Thrown => "thrown",
            Self::Pod => "pod",
        }
    }
}

/// How a surviving spaceling leaves the battlefield.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTanksEnding {
    /// A beam comes down on it and lifts it out.
    #[default]
    RescueBeam,
    /// It runs to the winner, climbs onto its roof and rides out with it.
    Stowaway,
    /// It raises a white flag, and the winner's beam takes it along.
    Surrender,
    /// The winner fires one last shell at it, and it dodges and flees out of
    /// view.
    PartingShot,
    /// It rebuilds its tank from the tank's dirt, unless the winner's shell
    /// scatters the dirt first, and fights the winner again in a
    /// sudden-death round.
    Rebuild,
    /// No beam comes for it. The hills leave without it, and it stays on the
    /// clock for a while.
    Stranded,
}

impl ClockTanksEnding {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RescueBeam => "rescue-beam",
            Self::Stowaway => "stowaway",
            Self::Surrender => "surrender",
            Self::PartingShot => "parting-shot",
            Self::Rebuild => "rebuild",
            Self::Stranded => "stranded",
        }
    }
}

/// Why a surviving spaceling's ending fell back to the rescue beam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTanksFallback {
    /// No way over the hills, to the winner or out of view: a step higher
    /// than it jumps, a drop deeper than it lands from on its feet, or
    /// something in the way.
    NoWay,
    /// It could not finish before the aftermath ran out.
    OutOfTime,
    /// The winner had no shot at it: too near the winner, with no arc that
    /// reaches it, or with the winner off its wheels or out of view.
    NoShot,
    /// The winner's shell scattered its tank's dirt before the dirt had
    /// crawled back into the tank.
    Scattered,
    /// Some of its tank's dirt was lost out of view, so the tank could not
    /// be rebuilt.
    DirtLost,
}

impl ClockTanksFallback {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoWay => "no-way",
            Self::OutOfTime => "out-of-time",
            Self::NoShot => "no-shot",
            Self::Scattered => "scattered",
            Self::DirtLost => "dirt-lost",
        }
    }
}

/// Where a surviving spaceling is in getting out and away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTanksSurvivorPhase {
    /// Sealed in its pod, in flight or where the pod came down.
    Sealed,
    /// Its pod opening.
    Opening,
    /// Out of its pod, and not yet standing.
    ClimbingOut,
    /// Thrown clear, and not yet down.
    Flying,
    /// Down where it landed, and not yet standing.
    GettingUp,
    /// Standing, looking around.
    LookingAround,
    /// Standing, waving.
    Waving,
    /// Running to the winner.
    Running,
    /// Climbing onto the winner's roof.
    Climbing,
    /// On the winner's roof, riding it out.
    Riding,
    /// Standing with a white flag raised.
    Surrendering,
    /// Drawn to the winner's side in the winner's beam, its flag still up.
    Taken,
    /// Standing, facing the winner, as the winner's turret turns onto it and
    /// fires.
    Covered,
    /// Running clear of where the winner's shell will burst, or waiting
    /// there for it to land.
    Dodging,
    /// Running off the side of the battlefield, once the shell has landed.
    Fleeing,
    /// Rising up and out of view on a jetpack, once the shell has landed.
    Hopping,
    /// Running to its tank's dirt, to rebuild the tank.
    Returning,
    /// Standing beside its tank's dirt as the cells crawl back into the
    /// tank.
    Rebuilding,
    /// Climbing into its rebuilt tank.
    Boarding,
    /// In its rebuilt tank, fighting on.
    Aboard,
    /// Left behind, standing as the winner goes up and the hills withdraw.
    Stranded,
    /// Lifted out by its beam, or by the winner's.
    BeamedUp,
    /// Gone out of view the way it fled.
    Fled,
    /// Gone out of view.
    Lost,
}

impl ClockTanksSurvivorPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sealed => "sealed",
            Self::Opening => "opening",
            Self::ClimbingOut => "climbing-out",
            Self::Flying => "flying",
            Self::GettingUp => "getting-up",
            Self::LookingAround => "looking-around",
            Self::Waving => "waving",
            Self::Running => "running",
            Self::Climbing => "climbing",
            Self::Riding => "riding",
            Self::Surrendering => "surrendering",
            Self::Taken => "taken",
            Self::Covered => "covered",
            Self::Dodging => "dodging",
            Self::Fleeing => "fleeing",
            Self::Hopping => "hopping",
            Self::Returning => "returning",
            Self::Rebuilding => "rebuilding",
            Self::Boarding => "boarding",
            Self::Aboard => "aboard",
            Self::Stranded => "stranded",
            Self::BeamedUp => "beamed-up",
            Self::Fled => "fled",
            Self::Lost => "lost",
        }
    }
}

/// A losing tank's spaceling that got out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockTanksSurvivor {
    pub ejection: ClockTanksEjection,
    /// The ending it is on: the one it drew, or the rescue beam once that
    /// ending has fallen back.
    pub ending: ClockTanksEnding,
    /// The ending its roll drew from those that fit the fight.
    #[serde(default)]
    pub drawn: ClockTanksEnding,
    /// Why its ending fell back to the rescue beam, if it did.
    #[serde(default)]
    pub fallback: Option<ClockTanksFallback>,
    pub phase: ClockTanksSurvivorPhase,
    /// The spaceling, or its pod while it is sealed in, in world milli
    /// units.
    pub position_milli: [i32; 2],
    /// Whether it has stood up since it got out.
    pub stood_up: bool,
    /// The times the blast or a fall has knocked it down.
    pub knockdowns: u32,
}

/// One of the two lamps in the upper corners of the Clock's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLampSide {
    Left,
    Right,
}

impl ClockLampSide {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// What a corner lamp is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLampActivity {
    /// It glows dim and steady, and fidgets now and then.
    #[default]
    Rest,
    /// It turns toward a mover that caught its eye and brightens a little.
    Notice,
    /// It narrows its light into a spotlight that follows a mover.
    Track,
    /// It sweeps where the mover it followed was last seen.
    Search,
    /// It flares or flickers at a knock near it.
    Startle,
    /// It sputters out, stays dark for a few seconds and sputters back on.
    Out,
    /// It lights the digits that changed on its side.
    Present,
}

impl ClockLampActivity {
    pub const ALL: [Self; 7] = [
        Self::Rest,
        Self::Notice,
        Self::Track,
        Self::Search,
        Self::Startle,
        Self::Out,
        Self::Present,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Notice => "notice",
            Self::Track => "track",
            Self::Search => "search",
            Self::Startle => "startle",
            Self::Out => "out",
            Self::Present => "present",
        }
    }
}

/// How a corner lamp takes to what it sees, drawn from the run's seed: one
/// lamp is eager and the other lazy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLampTemperament {
    /// It notices less, turns more slowly and tires sooner.
    #[default]
    Lazy,
    /// It notices more, turns faster and follows longer.
    Eager,
}

impl ClockLampTemperament {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lazy => "lazy",
            Self::Eager => "eager",
        }
    }
}

/// The theme on the face (#458). The choice is in the settings; this is what
/// it comes to now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockThemeState {
    /// The theme the choice wears at the latest reading, which the face shows
    /// or fades to.
    pub theme: ClockTheme,
    /// The theme Auto wears at the latest reading: a season's on its nights,
    /// and Normal otherwise or with no usable date.
    pub auto: ClockTheme,
    /// Thousandths of the fade's half second gone since the theme last
    /// changed: 1000 once it is over. A pause holds it.
    pub fade_milli: u16,
}

/// The corner lamps: what each is doing, how many times the run's lamps have
/// done each thing, and what they perceive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockLampsState {
    pub left: ClockLampBrainState,
    pub right: ClockLampBrainState,
    /// Thousandths of their light the lamps give at the reading's time of
    /// day: all of it from 07:00 to 22:00 and a glow at night, with half an
    /// hour of dawn and of dusk between. It dims what they light and what
    /// they give the plants.
    pub output_milli: u16,
    pub notices: u32,
    pub tracks: u32,
    /// Movers one lamp handed to the other on that lamp's side, most as they
    /// crossed the middle.
    pub handoffs: u32,
    pub startles: u32,
    pub outages: u32,
    pub presents: u32,
    pub fidgets: u32,
    /// Knocks big enough to dip the power to both lamps.
    pub dips: u32,
    pub perceived: ClockLampPercepts,
}

/// One corner lamp: its temperament, what it is doing and to what, where
/// its light points and the drives that steer it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampBrainState {
    pub temperament: ClockLampTemperament,
    pub state: ClockLampActivity,
    /// Ticks since it began.
    pub state_ticks: u32,
    /// The mover it notices, follows or searches for.
    pub target: Option<ClockLampTarget>,
    /// Where its light points, in thousandths of a view unit. It means
    /// nothing while the light is not narrowed.
    pub aim_milli: [i32; 2],
    /// Thousandths of how far its light is narrowed into a spotlight.
    pub narrow_milli: u16,
    /// The bulb's brightness in thousandths of its full light. A resting
    /// lamp gives less than full, and a spotlight a little more.
    pub brightness_milli: u16,
    pub drives: ClockLampDrives,
}

/// The drives that steer a lamp, in thousandths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampDrives {
    /// How much what it sees holds its eye: it notices at 1000.
    pub interest_milli: u16,
    /// How tired it is of the mover it follows: it gives up at 1000.
    pub boredom_milli: u16,
    /// How hot its bulb is from burning bright: it goes out at 1000.
    pub heat_milli: u16,
}

/// The body a lamp attends to, named as the lamps' percepts name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampTarget {
    pub world: u8,
    pub entity: u64,
    pub role: u32,
}

/// What the corner lamps perceive this tick: the bodies moving in view, the
/// knocks bodies took and what changed in the scene. Positions and sizes are
/// in thousandths of a view unit, and velocities in thousandths of one a
/// second.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampPercepts {
    /// The most salient movers, most salient first.
    pub movers: Vec<ClockLampMover>,
    /// The strongest impacts, strongest first.
    pub impacts: Vec<ClockLampImpact>,
    pub event: Option<ClockEventKind>,
    /// The event under way began this tick, though the one before was of
    /// its kind.
    pub event_began: bool,
    /// The event that ended this tick.
    pub event_ended: Option<ClockEventKind>,
    /// The slots of the face whose digit changed this tick, and when the font
    /// changed, every slot that shows a digit.
    pub changed_digits: Vec<u8>,
    pub ceiling_open: bool,
    /// Thousandths of the day gone, when the clock has a reading.
    pub time_of_day_milli: Option<u32>,
    /// The bodies looked at this tick, across every world.
    pub bodies_visited: u32,
    /// A lightning bolt that struck this tick: where it left the canopy and
    /// where it struck, in world units × 1000.
    #[serde(default)]
    pub bolt_milli: Option<[[i32; 2]; 2]>,
}

/// A body the lamps see moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampMover {
    /// The world it is in, by its place in the scene's list: 0 for the
    /// arena, 1 for an event's own.
    pub world: u8,
    pub entity: u64,
    pub role: u32,
    /// The middle of its solid bounds, and its velocity there.
    pub position_milli: [i32; 2],
    pub velocity_milli: [i32; 2],
    /// Half the longer side of its solid bounds.
    pub size_milli: i32,
    /// Ticks since it started moving. A pause of under five seconds does
    /// not stop it.
    pub age_ticks: u64,
    /// Thousandths of its speed in cells a second times its size in cells,
    /// up to twice that while it is new.
    pub salience_milli: i32,
}

/// A body the lamps saw knocked by its contacts in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLampImpact {
    /// The world it is in, as for a mover.
    pub world: u8,
    pub entity: u64,
    pub role: u32,
    /// Where the contact that pushed it hardest touches it.
    pub position_milli: [i32; 2],
    /// Thousandths of how much its velocity changed along its contacts'
    /// push, and no more than the push, in cells a second.
    pub strength_milli: i32,
}

/// The most crows one Clock crow visit holds.
pub const CLOCK_MAX_CROWS: usize = 4;

/// Bounded diagnostics of one crow of a Crow visit, independent of the timed
/// animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCrowState {
    /// The visit's identity, which all its crows share.
    pub visit_id: u64,
    /// The crow's identity in its visit, below [`CLOCK_MAX_CROWS`], which it
    /// keeps when others leave. Older payloads described a visit's only crow,
    /// the first.
    #[serde(default)]
    pub member: u8,
    /// Resolved temperament, fixed for this visit. Older crows were all rain-shy.
    #[serde(default = "shy_crow_water_tolerance")]
    pub water_tolerance: ClockCrowWaterTolerance,
    pub phase: ClockCrowPhase,
    pub phase_tick: u64,
    pub age_ticks: u64,
    pub position_milli: [i32; 2],
    pub facing_right: bool,
    /// Digit slot, grid column, grid row of the intended foot support.
    pub target: Option<[u8; 3]>,
    /// The living wood body targeted in a treetop approach or perch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub treetop_body: Option<u64>,
    /// Intended ground foot support in world mill units; absent for digit perches.
    #[serde(default)]
    pub ground_target_milli: Option<[i32; 2]>,
    #[serde(default)]
    pub ground_visits: u32,
    #[serde(default)]
    pub pecks: u32,
    /// Fraction of this visitor's spray tolerance used, 0..=1000.
    #[serde(default)]
    pub wetness_milli: u16,
    #[serde(default)]
    pub wet_departures: u32,
    pub hops: u32,
    pub escapes: u32,
}

fn shy_crow_water_tolerance() -> ClockCrowWaterTolerance {
    ClockCrowWaterTolerance::Shy
}

/// What a spaceling the hills left behind is doing on the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockStrandedPhase {
    /// Making a jetpack trip, including waiting to charge before launch.
    Flying,
    /// Held aloft by its jetpack, with nowhere to stand for the moment.
    Hovering,
    /// Standing, looking around.
    Standing,
    /// Walking along the floor.
    Walking,
    /// Planting its flag on the digit it stands on.
    Planting,
    /// Standing under a lit block of a digit, out of the rain.
    Sheltering,
    /// Knocked off its feet, and not yet standing.
    GettingUp,
    /// Lifted out by its beam.
    BeamedUp,
    /// Running along the floor from Falling's bars as they come down.
    Dodging,
    /// Paddling up through a pool or treading water until it can land.
    Swimming,
    /// Killed by a blow, lying where it fell until it turns to dirt.
    Dead,
}

impl ClockStrandedPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flying => "flying",
            Self::Hovering => "hovering",
            Self::Standing => "standing",
            Self::Walking => "walking",
            Self::Planting => "planting",
            Self::Sheltering => "sheltering",
            Self::Swimming => "swimming",
            Self::GettingUp => "getting-up",
            Self::BeamedUp => "beamed-up",
            Self::Dodging => "dodging",
            Self::Dead => "dead",
        }
    }
}

/// Why a stranded spaceling's beam came for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockStrandedDeparture {
    /// It had stayed as long as it may, and the time changed.
    TimeUp,
    /// An event that leaves it no digit to stand on began.
    Event,
    /// It ran out of breath before it could surface.
    OutOfAir,
    /// It had nowhere to stand for as long as its jetpack holds it aloft.
    NoPlace,
}

impl ClockStrandedDeparture {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TimeUp => "time-up",
            Self::Event => "event",
            Self::OutOfAir => "out-of-air",
            Self::NoPlace => "no-place",
        }
    }
}

/// An attempt to bring fallen wood to a clearing or a sheltered ledge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockWoodStage {
    Approaching,
    Cutting,
    Pulling,
    Carrying,
    Settling,
    Climbing,
    Delivered,
    Abandoned,
    /// Fitting a wooden cleat from the top of the delivered block.
    Fitting,
    /// Working the seam of a fallen pair before taking up the step.
    Dismantling,
    /// Drawing a loose step toward the block before fitting the two.
    Aligning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockWoodTrip {
    pub stage: ClockWoodStage,
    pub entity: u64,
    /// When carrying the bare piece, the original log left behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_from: Option<u64>,
    /// When pulling a shortened tip, the bare piece left behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offcut: Option<u64>,
    /// Digit slot, column and row when building a step above runoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_on: Option<[u8; 3]>,
    /// The wood's original, intended and last seen horizontal center, in mm.
    pub from_milli: i32,
    pub goal_milli: i32,
    pub at_milli: i32,
}

/// What the stranded pilot is doing with the engine from its escape pod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockWorkshopStage {
    Loose,
    Pinning,
    Fetching,
    /// Tip a loose engine off its end before taking the hauling grip.
    Tipping,
    Carrying,
    Retreating,
    Firing,
    Tested,
    /// Saw boards for a bank shelter or treehouse, including replacements.
    Milling,
    /// Make room at the post and bring the second block back.
    Gathering,
    /// Pull a snag free and pin it to stop other logs sliding into the wall.
    Securing,
    Building,
    /// The pilot has entered the bank shelter or reached the treehouse deck.
    /// Water can still reach the pilot in either shelter.
    Inside,
    Evacuating,
    /// Shelter work is on hold until the pilot can return safely.
    Away,
    Returning,
    Unclamping,
    Turning,
    Seating,
    Unpinning,
    Sawing,
    Clearing,
    Driving,
    Coasting,
    /// Loaded, with the motor still cold. Waiting for a usable route to the ledge.
    AwaitingLedge,
    /// The sled has settled. The pilot may leave and come back for the load.
    AwaitingPickup,
    Unloading,
    Parked,
    Stopped,
}

/// How the pilot intends to get the plank to the start of its climb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockPlankRoute {
    Direct,
    Sled,
}

/// The first survey can change as the pilot fits the motor and checks
/// the bank. All positions are world X in millimeters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockPlankDelivery {
    pub route: ClockPlankRoute,
    pub site: [u8; 3],
    pub plank: u64,
    pub target_mm: i32,
    pub pickup_mm: i32,
    /// Signed miss toward the pickup until the hand closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_mm: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockWorkshop {
    pub stage: ClockWorkshopStage,
    pub engine: u64,
    /// The wood holding the motor. A cut leaves the motor on the lower piece.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timber: Option<u64>,
    /// Milliseconds of thrust remaining in the engine's own charge.
    pub remaining_ms: u16,
    /// The engine delivered thrust during this physics step.
    pub firing: bool,
    /// Block displacement along the launch direction in the floor's frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel_mm: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<ClockPlankDelivery>,
}

/// What the stranded pilot is doing on an elevated timber launch trestle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockLaunchStage {
    PegStop,
    CrossToTable,
    PegTable,
    FetchFuel,
    CarryFuel,
    PressFuel,
    GripPayload,
    SeatPayload,
    ClampPayload,
    UnpinProof,
    Retreat,
    Ignite,
    Launched,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockLaunch {
    pub stage: ClockLaunchStage,
    /// Propellant currently stored in the rocket tank, in grams.
    pub fuel_grams: u16,
    /// Milliseconds of thrust remaining in the salvaged pod motor's own charge.
    pub remaining_ms: u16,
    /// The motor delivered thrust during this physics step.
    pub firing: bool,
    /// The vehicle has lifted off the trestle into vertical flight.
    pub airborne: bool,
    /// Altitude above the trestle deck in millimeters.
    pub height_milli: i32,
    /// Highest altitude reached above the trestle deck in millimeters.
    pub apogee_milli: i32,
    /// The rocket cleared the top of the Clock frame into space.
    pub departed: bool,
}

/// What the stranded pilot is doing on an elevated Tier-2 heavy launch complex
/// with its Field Foundry and two-stage starship escape out the top of the Clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockCrewLaunchStage {
    AnchorFoundry,
    FetchOreCanopy,
    SmeltCanopy,
    FetchOreTank,
    SmeltTank,
    AirliftTank,
    ApproachSled,
    GripSled,
    RollSled,
    LockSled,
    ClimbGantry,
    GripTank,
    SeatTank,
    ClampTank,
    FetchBlock,
    CarryBlock,
    PressBlock,
    FetchOreCore,
    SmeltCore,
    AirliftCore,
    MountCore,
    BoardTank,
    LatchHarness,
    Ignite,
    BoosterBurn,
    StageSeparation,
    JetpackClimb,
    StarshipClimb,
    Escaped,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockCrewLaunch {
    pub stage: ClockCrewLaunchStage,
    /// The Field Foundry hearth is structurally bolted to the heavy trestle / floor.
    pub foundry_anchored: bool,
    /// Overhead 72 kg alloy blast canopy is forged and structurally bolted above the hearth.
    #[serde(default)]
    pub canopy_mounted: bool,
    /// Number of alloy hardware casts completed on the Field Foundry (`0..=3`).
    pub casts_completed: u8,
    /// The forged 45 kg StarshipCore is structurally clamped atop the HeavyTank.
    pub core_mounted: bool,
    /// Propellant currently stored in the heavy rocket tank, in grams.
    pub fuel_grams: u32,
    /// The heavy booster or upper-stage starship delivered thrust during this physics step.
    pub firing: bool,
    /// The pilot's real structural crew harness is bolted to the heavy rocket / core.
    pub harnessed: bool,
    /// The crewed stack has lifted off the heavy trestle into vertical flight.
    pub airborne: bool,
    /// Stage 1 burned out and separated from the upper stage.
    pub separated: bool,
    /// Pilot altitude above the heavy trestle deck in millimeters.
    pub height_milli: i32,
    /// Highest altitude reached above the heavy trestle deck in millimeters.
    pub apogee_milli: i32,
    /// The spaceling cleared the top of the Clock frame under its own power.
    pub escaped: bool,
}

/// A losing tank's spaceling that the hills left behind, staying on the
/// clock for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockStrandedSpaceling {
    /// The event ID of the fight that left it behind.
    pub fight_id: u64,
    /// The side its tank fought on: 0 for the left, 1 for the right.
    pub slot: u8,
    pub phase: ClockStrandedPhase,
    pub phase_tick: u64,
    pub age_ticks: u64,
    /// Its feet, in world milli units.
    pub position_milli: [i32; 2],
    pub facing_right: bool,
    /// The digit block it stands on or is going to: digit slot, grid column
    /// and grid row. None while it is on the floor or going there.
    pub perch: Option<[u8; 3]>,
    /// The current or last attempt, if this visitor has found loose wood.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wood_trip: Option<ClockWoodTrip>,
    /// Present when this pilot's pod released its auxiliary engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workshop: Option<ClockWorkshop>,
    /// Present when this pilot is assembling or launching a rocket from the Clock floor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<ClockLaunch>,
    /// Present when this pilot is assembling or riding a Tier-2 crewed heavy
    /// rocket out of the Clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crew_launch: Option<ClockCrewLaunch>,
    /// The flags it has planted.
    pub flags: u32,
    /// The times its jetpack has carried it to another place.
    pub flights: u32,
    /// Energy shared by jumping and jetpack lift, from 0 to 1000.
    #[serde(default)]
    pub energy_milli: u16,
    /// The jetpack delivered thrust on this step.
    #[serde(default)]
    pub jetpack_active: bool,
    /// The times something has knocked it down.
    pub knockdowns: u32,
    /// The times it has run from Falling's bars.
    #[serde(default)]
    pub dodges: u32,
    /// Ticks of air spent underwater. Breathing pays them back.
    #[serde(default)]
    pub breath_used_ticks: u32,
    /// Why its beam came, once it has.
    pub leaving: Option<ClockStrandedDeparture>,
}

/// The flag a stranded spaceling planted on a digit block, which stands
/// until that block goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockStrandedFlag {
    /// The side the spaceling that planted it fought on.
    pub slot: u8,
    /// The digit block it stands on: digit slot, grid column and grid row.
    pub block: [u8; 3],
    /// How long it has stood.
    pub age_ticks: u64,
}

/// What became of the spacelings the run's fights left behind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockStrandedAccounting {
    /// The spacelings left behind.
    pub stranded: u32,
    /// Those a beam lifted out once they had stayed as long as they may.
    pub time_up: u32,
    /// Those a beam lifted out as an event that left them no digit to stand
    /// on began.
    pub event: u32,
    /// Those the beam rescued when they ran out of air.
    #[serde(default)]
    pub out_of_air: u32,
    /// Those a beam lifted out with nowhere left to stand.
    pub no_place: u32,
    /// Those whose stay a resize ended.
    pub cleared: u32,
    /// Those that left the view.
    pub lost: u32,
    /// Those a blow killed.
    #[serde(default)]
    pub died: u32,
    /// Rockets assembled, fueled, and launched out the top of the Clock frame.
    #[serde(default)]
    pub rockets_launched: u32,
    /// Stranded spacelings that built and rode a crewed rocket out the top of
    /// the Clock frame under their own power.
    #[serde(default)]
    pub escaped_by_rocket: u32,
}

/// Persistent Field Foundry & elevated heavy launch complex left standing on
/// the Clock floor after a stranded spaceling escapes by rocket, ready to be
/// inspected or recommissioned by a later stranded survivor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSpaceportMonument {
    /// Pad centerline x coordinate in millimeters.
    pub pad_x_milli: i32,
    /// Total crewed starships launched out of the Clock from this complex.
    pub launches_completed: u32,
    /// True while both trestle floor anchors and the cantilevered gantry
    /// structure remain intact and rooted to the floor.
    pub intact: bool,
    /// True when at least one trestle floor anchor sheared off while the
    /// trestles and gantry remain upright over solid floor and can be re-bolted.
    #[serde(default)]
    pub repairable: bool,
    /// True while the Field Foundry hearth remains bolted to the left trestle.
    pub foundry_anchored: bool,
    /// True while the overhead Field Foundry alloy blast canopy remains bolted above the hearth.
    #[serde(default)]
    pub canopy_intact: bool,
    /// True while the CrawlerSled remains locked over the exhaust blast shaft.
    pub sled_locked: bool,
    /// True when the prior flight's returned empty Stage-1 `HeavyTank` is
    /// physically intact on the Clock floor/trestle and ready to salvage.
    #[serde(default)]
    pub tank_salvageable: bool,
    /// True once the returned Stage-1 `HeavyTank` has been unbolted and staged
    /// onto the spaceport loading bay for direct reuse on the next flight.
    #[serde(default)]
    pub tank_salvaged: bool,
    /// True when the prior flight's spent Stage-1 `HeavyBooster` (or its cut
    /// `75 kg` alloy ingot) is intact inside Clock bounds and ready to recycle.
    #[serde(default)]
    pub booster_salvageable: bool,
    /// True once a `75 kg` alloy ingot cut from the spent Stage-1
    /// `HeavyBooster` has been carried onto the left foundry apron for reuse.
    #[serde(default)]
    pub ingot_salvaged: bool,
    /// True when local Clock `Evergreen` timber can still supply at least one
    /// more `75 kg` heavy-rocket fuel block (`timber_salvaged < 2`).
    #[serde(default)]
    pub timber_salvageable: bool,
    /// Number (`0..=2`) of local `75 kg` Clock `Evergreen` timber fuel blocks
    /// physically harvested and staged on `gantry_deck` for the next flight.
    #[serde(default)]
    pub timber_salvaged: u8,
}

/// The spaceling a Tanks fight's hills left behind, the flag one planted,
/// any persistent spaceport left on the floor, and what became of those the
/// run has had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockStrandedState {
    /// The spaceling, while it stays.
    pub spaceling: Option<ClockStrandedSpaceling>,
    /// The flag, while it stands.
    pub flag: Option<ClockStrandedFlag>,
    /// Persistent Field Foundry & heavy launch complex left behind on the
    /// Clock floor after a crewed rocket escape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monument: Option<ClockSpaceportMonument>,
    pub accounting: ClockStrandedAccounting,
}

/// Bounded Spider visitor diagnostics, independent of the timed animation.
/// The spider is the one visitor that moves in the run's physics arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSpiderState {
    pub visit_id: u64,
    pub seed: u64,
    pub phase: ClockSpiderPhase,
    pub phase_tick: u64,
    pub age_ticks: u64,
    /// Ticks left before the visit must be leaving, by its budget.
    pub remaining_ticks: u64,
    pub position_milli: [i32; 2],
    pub velocity_milli: [i32; 2],
    /// The way the spider's back faces, in thousandths of a unit vector.
    pub up_milli: [i32; 2],
    pub mode: ClockSpiderMode,
    /// What the legs hold, if anything.
    pub support: Option<ClockSpiderHold>,
    /// What the silk line is tied to, if it is tied.
    pub anchor: Option<ClockSpiderHold>,
    /// Whether a shot's line is on its way.
    pub shooting: bool,
    pub line_length_milli: Option<u32>,
    pub climbs: u32,
    pub swings: u32,
    pub falls: u32,
    pub recoveries: u32,
    /// The visit ran out of time without getting out, and was retired where
    /// it stood.
    pub failed_exit: bool,
    pub proxies: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockSpiderPhase {
    Descending,
    Crossing,
    Climbing,
    Crawling,
    Swinging,
    Recovering,
    Leaving,
}

impl ClockSpiderPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Descending => "descending",
            Self::Crossing => "crossing",
            Self::Climbing => "climbing",
            Self::Crawling => "crawling",
            Self::Swinging => "swinging",
            Self::Recovering => "recovering",
            Self::Leaving => "leaving",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockSpiderMode {
    Free,
    Crawling,
    Hanging,
}

impl ClockSpiderMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Crawling => "crawling",
            Self::Hanging => "hanging",
        }
    }
}

/// What the spider holds or is tied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ClockSpiderHold {
    /// A lit digit cell, by its surface id.
    Surface {
        id: u32,
        departing: bool,
    },
    /// A rigid body carrying digit cells, by its entity.
    Rigid {
        entity: u64,
    },
    /// A part of the frame: a rail, the ceiling beside the hatch, or the beam.
    Frame {
        part: ClockSpiderFramePart,
    },
    Floor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockSpiderFramePart {
    LeftRail,
    RightRail,
    CeilingLeft,
    CeilingRight,
    Beam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockCrowPhase {
    Entering,
    Perched,
    Pecking,
    Hopping,
    Flying,
    Leaving,
}

impl ClockCrowPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entering => "entering",
            Self::Perched => "perched",
            Self::Pecking => "pecking",
            Self::Hopping => "hopping",
            Self::Flying => "flying",
            Self::Leaving => "leaving",
        }
    }
}

/// Bounded Clock-local material, not Rapier bodies. One full-size digit square is
/// 1,000,000 volume units; AM/PM pixels contribute their smaller area. The sum of
/// rounded solid/water aggregates can differ from the initial volume by three units.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockMeltdownState {
    /// Physical water profile active in this event's `WaterWorld`.
    #[serde(default)]
    pub water_profile: ClockWaterProfile,
    /// Conservative connected-stream breakup transitions recorded in this event.
    #[serde(default)]
    pub stream_breakups: u64,
    pub initial_cells: usize,
    /// Initial material volume; cell counts alone cannot describe mixed sizes.
    #[serde(default)]
    pub initial_microunits: u64,
    /// Material still in waiting or airborne solid cells.
    #[serde(default)]
    pub solid_microunits: u64,
    pub waiting_cells: usize,
    pub airborne_cells: usize,
    pub water_columns: usize,
    pub pooled_microunits: u64,
    /// Water physically in flight, not yet deposited or drained.
    #[serde(default)]
    pub spilling_microunits: u64,
    /// Occupied body space in the displacement lab, NOT liquid volume.
    #[serde(default)]
    pub displaced_microunits: u64,
    #[serde(default)]
    pub spill_parcels: usize,
    #[serde(default)]
    pub capacity_limited_ticks: u64,
    #[serde(default)]
    pub drain_splash_bursts: u64,
    /// Cumulative redirected water, not an additional volume-ledger category.
    #[serde(default)]
    pub drain_splash_microunits: u64,
    #[serde(default)]
    pub drain_splash_suppressed: u64,
    /// All material physically exiting the arena: liquid plus solid blocks.
    pub drained_microunits: u64,
    /// Subset of drained_microunits that left as solid blocks, NOT extra volume.
    #[serde(default)]
    pub exited_solid_microunits: u64,
    /// Water/cells reclaimed during reformation, not counted as drainage.
    pub reclaimed_microunits: u64,
    /// Event-owned hatch opening in thousandths (0..=1000); zero in water labs.
    #[serde(default)]
    pub floor_open_milli: u32,
    /// Average depth on the floor in thousandths of world units.
    #[serde(default)]
    pub floor_load_milli: u32,
    #[serde(default)]
    pub floor_motion_deferrals: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckOutcome {
    Exited,
    Fell,
    TimedOut,
    Dismissed,
}

/// Movement personality, independent of event scheduling and course geometry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckJumpProfile {
    #[default]
    Careful,
    Flowing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckCoursePattern {
    #[default]
    Platforms,
    Terraces,
    TwoJump,
    Shortcut,
    /// Random long gaps, towers to catch and climb, and raised platforms.
    Parkour,
    /// Tier 0: solid floor with low stepped tiers and magic door portals.
    Steps,
    /// Tier 1: two-story floating overhangs, climbable ledges, and switchbacks.
    Overhangs,
    /// Tier 2: multi-story branching forks with walls/caps and rare pits.
    Forks,
    /// Tier 3: full 2D parkour combining overhangs, forks, long gaps, and pits.
    #[serde(rename = "parkour-2d")]
    Parkour2d,
    /// Tier 4: dense digit-scale bars and multi-story corridors.
    #[serde(rename = "dense-2d")]
    Dense2d,
    /// Tier 5: live Clock Tanks duel (raised hills and duck-platform shelves).
    Tanks,
}

impl ClockDuckCoursePattern {
    pub const LEGACY: [Self; 5] = [
        Self::Platforms,
        Self::Terraces,
        Self::TwoJump,
        Self::Shortcut,
        Self::Parkour,
    ];

    pub const CURRICULUM_2D: [Self; 5] = [
        Self::Steps,
        Self::Overhangs,
        Self::Forks,
        Self::Parkour2d,
        Self::Dense2d,
    ];

    /// Full ordered Clock Duck auto-curriculum ladder (T0–T4 2D portal tiers
    /// followed by T5 live Tanks coexistence).
    pub const CURRICULUM: [Self; 6] = [
        Self::Steps,
        Self::Overhangs,
        Self::Forks,
        Self::Parkour2d,
        Self::Dense2d,
        Self::Tanks,
    ];

    pub const ALL: [Self; 11] = [
        Self::Platforms,
        Self::Terraces,
        Self::TwoJump,
        Self::Shortcut,
        Self::Parkour,
        Self::Steps,
        Self::Overhangs,
        Self::Forks,
        Self::Parkour2d,
        Self::Dense2d,
        Self::Tanks,
    ];

    pub const fn is_2d(self) -> bool {
        self.tier_2d().is_some()
    }

    pub const fn tier_2d(self) -> Option<u8> {
        match self {
            Self::Steps => Some(0),
            Self::Overhangs => Some(1),
            Self::Forks => Some(2),
            Self::Parkour2d => Some(3),
            Self::Dense2d => Some(4),
            _ => None,
        }
    }

    pub const fn from_tier_2d(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::Steps),
            1 => Some(Self::Overhangs),
            2 => Some(Self::Forks),
            3 => Some(Self::Parkour2d),
            4 => Some(Self::Dense2d),
            _ => None,
        }
    }

    pub const fn tier(self) -> Option<u8> {
        match self {
            Self::Steps => Some(0),
            Self::Overhangs => Some(1),
            Self::Forks => Some(2),
            Self::Parkour2d => Some(3),
            Self::Dense2d => Some(4),
            Self::Tanks => Some(5),
            _ => None,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::Steps),
            1 => Some(Self::Overhangs),
            2 => Some(Self::Forks),
            3 => Some(Self::Parkour2d),
            4 => Some(Self::Dense2d),
            5 => Some(Self::Tanks),
            _ => None,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Platforms => "platforms",
            Self::Terraces => "terraces",
            Self::TwoJump => "two-jump",
            Self::Shortcut => "shortcut",
            Self::Parkour => "parkour",
            Self::Steps => "steps",
            Self::Overhangs => "overhangs",
            Self::Forks => "forks",
            Self::Parkour2d => "parkour-2d",
            Self::Dense2d => "dense-2d",
            Self::Tanks => "tanks",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Platforms => "Platforms",
            Self::Terraces => "Terraces",
            Self::TwoJump => "TwoJump",
            Self::Shortcut => "Shortcut",
            Self::Parkour => "Parkour",
            Self::Steps => "Steps (2D T0)",
            Self::Overhangs => "Overhangs (2D T1)",
            Self::Forks => "Forks (2D T2)",
            Self::Parkour2d => "Parkour 2D (T3)",
            Self::Dense2d => "Dense 2D (T4)",
            Self::Tanks => "Tanks (T5)",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "platforms" => Some(Self::Platforms),
            "terraces" => Some(Self::Terraces),
            "two-jump" | "two_jump" | "twojump" => Some(Self::TwoJump),
            "shortcut" => Some(Self::Shortcut),
            "parkour" => Some(Self::Parkour),
            "steps" | "tier0" | "t0" => Some(Self::Steps),
            "overhangs" | "tier1" | "t1" => Some(Self::Overhangs),
            "forks" | "tier2" | "t2" => Some(Self::Forks),
            "parkour-2d" | "parkour_2d" | "parkour2d" | "tier3" | "t3" => Some(Self::Parkour2d),
            "dense-2d" | "dense_2d" | "dense2d" | "tier4" | "t4" => Some(Self::Dense2d),
            "tanks" | "tier5" | "t5" => Some(Self::Tanks),
            _ => None,
        }
    }
}

/// Identifies which training task / organism a run, case, or analysis targets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CreatureTask {
    #[default]
    ClockDuck,
    ClockCrow,
    ClockTank,
    Spaceling,
    SpacewarsShip,
    NesFalling,
    NesSmb,
    NesSmbGym,
    NesContra,
    NesSmb2,
    NesBubbleBobble,
    NesSmb3,
    NesLifeForce,
}

impl CreatureTask {
    pub const ALL: [Self; 13] = [
        Self::ClockDuck,
        Self::ClockCrow,
        Self::ClockTank,
        Self::Spaceling,
        Self::SpacewarsShip,
        Self::NesFalling,
        Self::NesSmb,
        Self::NesSmbGym,
        Self::NesContra,
        Self::NesSmb2,
        Self::NesBubbleBobble,
        Self::NesSmb3,
        Self::NesLifeForce,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::ClockDuck => "clock-duck",
            Self::ClockCrow => "clock-crow",
            Self::ClockTank => "clock-tank",
            Self::Spaceling => "spaceling",
            Self::SpacewarsShip => "spacewars-ship",
            Self::NesFalling => "nes-falling",
            Self::NesSmb => "nes-smb",
            Self::NesSmbGym => "nes-smb-gym",
            Self::NesContra => "nes-contra",
            Self::NesSmb2 => "nes-smb2",
            Self::NesBubbleBobble => "nes-bubble-bobble",
            Self::NesSmb3 => "nes-smb3",
            Self::NesLifeForce => "nes-life-force",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ClockDuck => "Clock Duck",
            Self::ClockCrow => "Clock Crow",
            Self::ClockTank => "Clock Tank",
            Self::Spaceling => "Spaceling",
            Self::SpacewarsShip => "Spacewars Ship",
            Self::NesFalling => "NES Falling",
            Self::NesSmb => "NES Super Mario Bros.",
            Self::NesSmbGym => "NES Super Mario Bros. Gym",
            Self::NesContra => "NES Contra",
            Self::NesSmb2 => "NES Super Mario Bros. 2",
            Self::NesBubbleBobble => "NES Bubble Bobble",
            Self::NesSmb3 => "NES Super Mario Bros. 3",
            Self::NesLifeForce => "NES Life Force",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::ClockDuck => "Duck",
            Self::ClockCrow => "Crow",
            Self::ClockTank => "Tank",
            Self::Spaceling => "Spaceling",
            Self::SpacewarsShip => "Ship",
            Self::NesFalling => "Falling",
            Self::NesSmb => "SMB",
            Self::NesSmbGym => "SMB Gym",
            Self::NesContra => "Contra",
            Self::NesSmb2 => "SMB2",
            Self::NesBubbleBobble => "BubBob",
            Self::NesSmb3 => "SMB3",
            Self::NesLifeForce => "LifeForce",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::ClockDuck => Self::ClockCrow,
            Self::ClockCrow => Self::ClockTank,
            Self::ClockTank => Self::Spaceling,
            Self::Spaceling => Self::SpacewarsShip,
            Self::SpacewarsShip => Self::NesFalling,
            Self::NesFalling => Self::NesSmb,
            Self::NesSmb => Self::NesSmbGym,
            Self::NesSmbGym => Self::NesContra,
            Self::NesContra => Self::NesSmb2,
            Self::NesSmb2 => Self::NesBubbleBobble,
            Self::NesBubbleBobble => Self::NesSmb3,
            Self::NesSmb3 => Self::NesLifeForce,
            Self::NesLifeForce => Self::ClockDuck,
        }
    }

    pub const fn is_nes(self) -> bool {
        matches!(
            self,
            Self::NesFalling
                | Self::NesSmb
                | Self::NesSmbGym
                | Self::NesContra
                | Self::NesSmb2
                | Self::NesBubbleBobble
                | Self::NesSmb3
                | Self::NesLifeForce
        )
    }

    /// Whether the training playback viewer renders live goal markers for this
    /// task when the global `Goals` overlay toggle is enabled. Pure survival
    /// tasks with no spatial navigation target opt out here.
    pub const fn shows_viewer_goal_overlay(self) -> bool {
        !matches!(self, Self::NesFalling)
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "clock-duck" | "clock_duck" | "duck" | "clock" => Some(Self::ClockDuck),
            "clock-crow" | "clock_crow" | "crow" => Some(Self::ClockCrow),
            "clock-tank" | "clock_tank" | "tank" | "tanks" => Some(Self::ClockTank),
            "spaceling" | "spacelings" | "spaceling-flat" | "spaceling_flat"
            | "spaceling-planet" | "spaceling_planet" | "planet" => Some(Self::Spaceling),
            "spacewars-ship" | "spacewars_ship" | "ship" | "ships" | "ship-spacewars" => {
                Some(Self::SpacewarsShip)
            }
            "nes-falling" | "nes_falling" | "falling" => Some(Self::NesFalling),
            "nes-smb" | "nes_smb" | "smb" | "smb1" | "mario" => Some(Self::NesSmb),
            "nes-smb-gym" | "nes_smb_gym" | "smb-gym" | "smb_gym" | "mario-gym" => {
                Some(Self::NesSmbGym)
            }
            "nes-contra" | "nes_contra" | "contra" => Some(Self::NesContra),
            "nes-smb2" | "nes_smb2" | "smb2" | "mario2" => Some(Self::NesSmb2),
            "nes-bubble-bobble" | "nes_bubble_bobble" | "bubble-bobble" | "bubble_bobble"
            | "bubbob" | "bb" => Some(Self::NesBubbleBobble),
            "nes-smb3" | "nes_smb3" | "smb3" | "mario3" => Some(Self::NesSmb3),
            "nes-life-force" | "nes_life_force" | "life-force" | "life_force" | "lifeforce"
            | "salamander" | "lf" => Some(Self::NesLifeForce),
            _ => None,
        }
    }

    pub const fn body_profile(self) -> brain_controls::BodyProfile<'static> {
        match self {
            Self::ClockDuck => brain_controls::BodyProfile::duck(),
            Self::ClockCrow => brain_controls::BodyProfile::crow(),
            Self::ClockTank => brain_controls::BodyProfile::tank(),
            Self::Spaceling => brain_controls::BodyProfile::spaceling(),
            Self::SpacewarsShip => brain_controls::BodyProfile::ship(),
            Self::NesFalling => brain_controls::BodyProfile::nes_falling(),
            Self::NesSmb | Self::NesSmbGym => brain_controls::BodyProfile::nes_smb(),
            Self::NesContra => brain_controls::BodyProfile::nes_contra(),
            Self::NesSmb2 => brain_controls::BodyProfile::nes_smb2(),
            Self::NesBubbleBobble => brain_controls::BodyProfile::nes_bubble_bobble(),
            Self::NesSmb3 => brain_controls::BodyProfile::nes_smb3(),
            Self::NesLifeForce => brain_controls::BodyProfile::nes_life_force(),
        }
    }

    pub const fn tier_count(self) -> usize {
        match self {
            Self::ClockDuck => ClockDuckCoursePattern::CURRICULUM.len(),
            Self::ClockCrow => ClockCrowCoursePattern::CURRICULUM.len(),
            Self::ClockTank => ClockTankCoursePattern::CURRICULUM.len(),
            Self::Spaceling => SpacelingCoursePattern::CURRICULUM.len(),
            Self::SpacewarsShip => SpacewarsShipCoursePattern::CURRICULUM.len(),
            Self::NesFalling => NesFallingCoursePattern::CURRICULUM.len(),
            Self::NesSmb => NesSmbCoursePattern::CURRICULUM.len(),
            Self::NesSmbGym => NesSmbGymCoursePattern::CURRICULUM.len(),
            Self::NesContra => NesContraCoursePattern::CURRICULUM.len(),
            Self::NesSmb2 => NesSmb2CoursePattern::CURRICULUM.len(),
            Self::NesBubbleBobble => NesBubbleBobbleCoursePattern::CURRICULUM.len(),
            Self::NesSmb3 => NesSmb3CoursePattern::CURRICULUM.len(),
            Self::NesLifeForce => NesLifeForceCoursePattern::CURRICULUM.len(),
        }
    }

    pub fn curriculum_tiers(self) -> Vec<CoursePattern> {
        match self {
            Self::ClockDuck => ClockDuckCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::ClockDuck)
                .collect(),
            Self::ClockCrow => ClockCrowCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::ClockCrow)
                .collect(),
            Self::ClockTank => ClockTankCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::ClockTank)
                .collect(),
            Self::Spaceling => SpacelingCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::Spaceling)
                .collect(),
            Self::SpacewarsShip => SpacewarsShipCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::SpacewarsShip)
                .collect(),
            Self::NesFalling => NesFallingCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesFalling)
                .collect(),
            Self::NesSmb => NesSmbCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesSmb)
                .collect(),
            Self::NesSmbGym => NesSmbGymCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesSmbGym)
                .collect(),
            Self::NesContra => NesContraCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesContra)
                .collect(),
            Self::NesSmb2 => NesSmb2CoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesSmb2)
                .collect(),
            Self::NesBubbleBobble => NesBubbleBobbleCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesBubbleBobble)
                .collect(),
            Self::NesSmb3 => NesSmb3CoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesSmb3)
                .collect(),
            Self::NesLifeForce => NesLifeForceCoursePattern::CURRICULUM
                .into_iter()
                .map(CoursePattern::NesLifeForce)
                .collect(),
        }
    }

    pub fn default_pattern(self) -> CoursePattern {
        match self {
            Self::ClockDuck => CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps),
            Self::ClockCrow => CoursePattern::ClockCrow(ClockCrowCoursePattern::CrowFlight),
            Self::ClockTank => CoursePattern::ClockTank(ClockTankCoursePattern::TankPatrol),
            Self::Spaceling => CoursePattern::Spaceling(SpacelingCoursePattern::SpacelingFooting),
            Self::SpacewarsShip => {
                CoursePattern::SpacewarsShip(SpacewarsShipCoursePattern::ShipFlight)
            }
            Self::NesFalling => CoursePattern::NesFalling(NesFallingCoursePattern::FallingSurvive),
            Self::NesSmb => CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_1),
            Self::NesSmbGym => CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics),
            Self::NesContra => CoursePattern::NesContra(NesContraCoursePattern::ContraStage1),
            Self::NesSmb2 => CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_1),
            Self::NesBubbleBobble => {
                CoursePattern::NesBubbleBobble(NesBubbleBobbleCoursePattern::BbRound1)
            }
            Self::NesSmb3 => CoursePattern::NesSmb3(NesSmb3CoursePattern::Smb3_1_1),
            Self::NesLifeForce => CoursePattern::NesLifeForce(NesLifeForceCoursePattern::LfStage1),
        }
    }
}

/// Coordinate space of a purely viewer-side [`ViewerGoalOverlay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerGoalSpace {
    /// Uncropped native video pixels `(x, y)` (Y-down, e.g. NES `0..256 × 0..240`).
    NativeScreenPx,
    /// Scenario world coordinates `(x, y)` (Y-up meters/units, matching `RenderFrame.camera`).
    World,
}

/// Visual priority of a viewer-only goal marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerGoalKind {
    /// Live target the brain's `goal` sensor is currently chasing.
    Active,
    /// Upcoming sequential waypoint (rendered muted so the planned route is
    /// readable without competing with the active target).
    Upcoming,
}

/// Purely viewer-side goal marker (never fed into physics, RAM, or neural senses).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewerGoalMarker {
    pub x: f32,
    pub y: f32,
    pub kind: ViewerGoalKind,
    /// Optional 1-based sequence badge (`1`, `2`, `3`, …) for multi-leg routes.
    pub step: Option<u8>,
    /// Optional horizontal landing/capture half-width in overlay coordinates.
    pub span_half_width: Option<f32>,
    /// Optional landing surface coordinate (`screen_y` for native, `world_y` for world)
    /// used to draw grounded capture-zone bars on ledge waypoints.
    pub surface_y: Option<f32>,
    /// True when the target lies outside the current visible viewport (rendered
    /// as a directional border chevron).
    pub offscreen: bool,
}

impl ViewerGoalMarker {
    #[inline]
    pub const fn active(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            kind: ViewerGoalKind::Active,
            step: None,
            span_half_width: None,
            surface_y: None,
            offscreen: false,
        }
    }

    #[inline]
    pub const fn upcoming(x: f32, y: f32, step: Option<u8>) -> Self {
        Self {
            x,
            y,
            kind: ViewerGoalKind::Upcoming,
            step,
            span_half_width: None,
            surface_y: None,
            offscreen: false,
        }
    }
}

/// Purely viewer-side goal markers emitted for a single playback frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewerGoalOverlay {
    pub space: ViewerGoalSpace,
    pub markers: Vec<ViewerGoalMarker>,
}

impl ViewerGoalOverlay {
    #[inline]
    pub const fn empty_native() -> Self {
        Self {
            space: ViewerGoalSpace::NativeScreenPx,
            markers: Vec::new(),
        }
    }

    #[inline]
    pub const fn empty_world() -> Self {
        Self {
            space: ViewerGoalSpace::World,
            markers: Vec::new(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }
}

/// Curriculum course tiers for the Joust-flight Clock Crow trainer.
/// Serde slugs stay disjoint from Duck and Spaceling patterns for untagged
/// [`CoursePattern`] roundtrips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockCrowCoursePattern {
    /// Tier 0: jump-to-flap takeoff, horizontal steering, precision perch landing, reverse takeoff, exit.
    #[default]
    CrowFlight,
    /// Tier 1: multi-perch cross-room circuit across both sides of the digit face before exit.
    CrowPerches,
    /// Tier 2: all four Clock fonts, solid-digit obstacles, floor dive/climb, mid-visit rollover.
    CrowDigits,
    /// Tier 3: mixed perch and ground/midair forage peck visits without peck-spamming on perches.
    CrowForage,
}

impl ClockCrowCoursePattern {
    pub const CURRICULUM: [Self; 4] = [
        Self::CrowFlight,
        Self::CrowPerches,
        Self::CrowDigits,
        Self::CrowForage,
    ];

    pub const ALL: [Self; 4] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::CrowFlight => 0,
            Self::CrowPerches => 1,
            Self::CrowDigits => 2,
            Self::CrowForage => 3,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::CrowFlight),
            1 => Some(Self::CrowPerches),
            2 => Some(Self::CrowDigits),
            3 => Some(Self::CrowForage),
            _ => None,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::CrowFlight => "crow-flight",
            Self::CrowPerches => "crow-perches",
            Self::CrowDigits => "crow-digits",
            Self::CrowForage => "crow-forage",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CrowFlight => "Flight",
            Self::CrowPerches => "Perches",
            Self::CrowDigits => "Digits",
            Self::CrowForage => "Forage",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "crow-flight" | "crow_flight" | "flight" => Some(Self::CrowFlight),
            "crow-perches" | "crow_perches" | "perches" => Some(Self::CrowPerches),
            "crow-digits" | "crow_digits" => Some(Self::CrowDigits),
            "crow-forage" | "crow_forage" | "forage" => Some(Self::CrowForage),
            _ => None,
        }
    }
}

/// Curriculum tiers for Clock Tanks / Scorched Earth (`tank_controls_v1` +
/// `tank_polar_v5`). Serde slugs stay disjoint from Duck, Crow, and Spaceling
/// patterns for untagged [`CoursePattern`] roundtrips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockTankCoursePattern {
    /// T0. Stop at a waypoint and return to the start without firing.
    #[default]
    TankPatrol,
    /// T1. Shoot stationary targets at varying distances on level ground.
    TankRange,
    /// T2. Fire across an open valley, once from each end.
    TankHills,
    /// T3. Negotiate standing Clock digits or a standalone Scorched pine grove.
    TankCover,
    /// T4. Return fire against Sweep and Reactive pilots in Clock.
    TankDigits,
    /// T5. Dodging Reactive and Plotted pilots, plus league opponents.
    TankDuel,
}

impl ClockTankCoursePattern {
    pub const CURRICULUM: [Self; 6] = [
        Self::TankPatrol,
        Self::TankRange,
        Self::TankHills,
        Self::TankCover,
        Self::TankDigits,
        Self::TankDuel,
    ];

    pub const ALL: [Self; 6] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        self as u8
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        if (tier as usize) < Self::CURRICULUM.len() {
            Some(Self::CURRICULUM[tier as usize])
        } else {
            None
        }
    }

    pub const fn live_opponent(self) -> bool {
        matches!(self, Self::TankDigits | Self::TankDuel)
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::TankPatrol => "tank-patrol",
            Self::TankRange => "tank-range",
            Self::TankHills => "tank-hills",
            Self::TankCover => "tank-cover",
            Self::TankDigits => "tank-digits",
            Self::TankDuel => "tank-duel",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TankPatrol => "Patrol",
            Self::TankRange => "Range",
            Self::TankHills => "Hills",
            Self::TankCover => "Cover",
            Self::TankDigits => "Digits",
            Self::TankDuel => "Duel",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tank-patrol" | "tank_patrol" => Some(Self::TankPatrol),
            "tank-range" | "tank_range" | "range" => Some(Self::TankRange),
            "tank-hills" | "tank_hills" => Some(Self::TankHills),
            "tank-cover" | "tank_cover" => Some(Self::TankCover),
            "tank-digits" | "tank_digits" => Some(Self::TankDigits),
            "tank-duel" | "tank_duel" | "duel" => Some(Self::TankDuel),
            _ => None,
        }
    }
}

/// Curriculum course tiers for the unified Spacewars-scale Spaceling motor
/// trainer (mixing flat Spacewars/Clock decks and curved rotating planets
/// under one gravity-aligned `spaceling_polar_v1` brain).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpacelingCoursePattern {
    /// Tier 0: flat steps/boulders + rotating planet ridges; Reach & Dwell stops (no pits).
    #[default]
    SpacelingFooting,
    /// Tier 1: flat lethal gaps + Clock-style low overhangs + steep rotating planet ridges.
    SpacelingGaps,
    /// Tier 2: mixed jetpack/unequipped chasms, tall vertical climbs, recharge pads, elevated dwells.
    SpacelingJetpack,
    /// Tier 3: knockdown shoves, real water pools (swimming & bank exit), and Clock-style overhangs.
    SpacelingRecovery,
    /// Tier 4 (Option B strawman): approach tagged movable object, grip toggle, pull/carry to drop zone.
    SpacelingCarry,
}

impl SpacelingCoursePattern {
    pub const CURRICULUM: [Self; 5] = [
        Self::SpacelingFooting,
        Self::SpacelingGaps,
        Self::SpacelingJetpack,
        Self::SpacelingRecovery,
        Self::SpacelingCarry,
    ];

    pub const ALL: [Self; 5] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::SpacelingFooting => 0,
            Self::SpacelingGaps => 1,
            Self::SpacelingJetpack => 2,
            Self::SpacelingRecovery => 3,
            Self::SpacelingCarry => 4,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::SpacelingFooting),
            1 => Some(Self::SpacelingGaps),
            2 => Some(Self::SpacelingJetpack),
            3 => Some(Self::SpacelingRecovery),
            4 => Some(Self::SpacelingCarry),
            _ => None,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::SpacelingFooting => "spaceling-footing",
            Self::SpacelingGaps => "spaceling-gaps",
            Self::SpacelingJetpack => "spaceling-jetpack",
            Self::SpacelingRecovery => "spaceling-recovery",
            Self::SpacelingCarry => "spaceling-carry",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::SpacelingFooting => "Footing & Stops (T0)",
            Self::SpacelingGaps => "Gaps & Overhangs (T1)",
            Self::SpacelingJetpack => "Jetpack & Recharge (T2)",
            Self::SpacelingRecovery => "Hazards & Water (T3)",
            Self::SpacelingCarry => "Hand & Carry (T4)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::SpacelingFooting => "Footing",
            Self::SpacelingGaps => "Gaps",
            Self::SpacelingJetpack => "Jetpack",
            Self::SpacelingRecovery => "Recovery",
            Self::SpacelingCarry => "Carry",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "spaceling-footing" | "spaceling_footing" | "footing" => Some(Self::SpacelingFooting),
            "spaceling-gaps" | "spaceling_gaps" | "gaps" => Some(Self::SpacelingGaps),
            "spaceling-jetpack" | "spaceling_jetpack" | "jetpack" => Some(Self::SpacelingJetpack),
            "spaceling-recovery" | "spaceling_recovery" | "recovery" | "water" => {
                Some(Self::SpacelingRecovery)
            }
            "spaceling-carry" | "spaceling_carry" | "carry" | "grip" => Some(Self::SpacelingCarry),
            _ => None,
        }
    }
}

/// Curriculum tiers for the unified Spacewars Ship C3 brain
/// (`ship_controls_v1` + `ship_polar_v2`). Serde slugs stay disjoint from
/// Duck, Crow, Tank, and Spaceling patterns for untagged [`CoursePattern`]
/// roundtrips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpacewarsShipCoursePattern {
    /// Tier 0: open-space waypoint flight, analog thrust/brake dwell, and hold-fire discipline.
    #[default]
    ShipFlight,
    /// Tier 1: destructible planet terrain, real gravity & spinning frame transfers, hold-fire discipline.
    ShipTerrain,
    /// Tier 2: upright low-impact touchdown onto planet surface pads and low-altitude tilted lift-off.
    ShipLanding,
    /// Tier 3: armed gunnery & moving-target intercept around a planet; hold-fire discipline is retained via T0–T2 review.
    ShipGunnery,
    /// Tier 4: full 1v1 combat around a destructible planet vs. scripted fighters and neural self-play.
    ShipDogfight,
}

impl SpacewarsShipCoursePattern {
    pub const CURRICULUM: [Self; 5] = [
        Self::ShipFlight,
        Self::ShipTerrain,
        Self::ShipLanding,
        Self::ShipGunnery,
        Self::ShipDogfight,
    ];

    pub const ALL: [Self; 5] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::ShipFlight => 0,
            Self::ShipTerrain => 1,
            Self::ShipLanding => 2,
            Self::ShipGunnery => 3,
            Self::ShipDogfight => 4,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::ShipFlight),
            1 => Some(Self::ShipTerrain),
            2 => Some(Self::ShipLanding),
            3 => Some(Self::ShipGunnery),
            4 => Some(Self::ShipDogfight),
            _ => None,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::ShipFlight => "ship-flight",
            Self::ShipTerrain => "ship-terrain",
            Self::ShipLanding => "ship-landing",
            Self::ShipGunnery => "ship-gunnery",
            Self::ShipDogfight => "ship-dogfight",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ShipFlight => "Flight",
            Self::ShipTerrain => "Terrain",
            Self::ShipLanding => "Landing",
            Self::ShipGunnery => "Gunnery",
            Self::ShipDogfight => "Dogfight",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ship-flight" | "ship_flight" => Some(Self::ShipFlight),
            "ship-terrain" | "ship_terrain" => Some(Self::ShipTerrain),
            "ship-landing" | "ship_landing" | "landing" => Some(Self::ShipLanding),
            "ship-gunnery" | "ship_gunnery" | "gunnery" => Some(Self::ShipGunnery),
            "ship-dogfight" | "ship_dogfight" | "dogfight" => Some(Self::ShipDogfight),
            _ => None,
        }
    }
}

/// Curriculum tiers for bundled NES `falling.nes` training.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesFallingCoursePattern {
    /// Tier 0: 30s survival and coin collection in mode 0.
    #[default]
    FallingSurvive,
    /// Tier 1: 45s deeper speed-ramp survival and coin collection in mode 0.
    FallingArcade,
    /// Tier 2: 45s survival and coin collection in mode 1.
    FallingNight,
    /// Tier 3: 60s endurance survival and coin hunt in mode 2.
    FallingTurbo,
}

impl NesFallingCoursePattern {
    pub const CURRICULUM: [Self; 4] = [
        Self::FallingSurvive,
        Self::FallingArcade,
        Self::FallingNight,
        Self::FallingTurbo,
    ];

    pub const ALL: [Self; 4] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::FallingSurvive => 0,
            Self::FallingArcade => 1,
            Self::FallingNight => 2,
            Self::FallingTurbo => 3,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::FallingSurvive),
            1 => Some(Self::FallingArcade),
            2 => Some(Self::FallingNight),
            3 => Some(Self::FallingTurbo),
            _ => None,
        }
    }

    /// Title screen mode index (`0..=2`) selected via D-pad Down before Start.
    pub const fn game_mode(self) -> u8 {
        match self {
            Self::FallingSurvive | Self::FallingArcade => 0,
            Self::FallingNight => 1,
            Self::FallingTurbo => 2,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::FallingSurvive => 1_800,
            Self::FallingArcade | Self::FallingNight => 2_700,
            Self::FallingTurbo => 3_600,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::FallingSurvive => "falling-survive",
            Self::FallingArcade => "falling-arcade",
            Self::FallingNight => "falling-night",
            Self::FallingTurbo => "falling-turbo",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FallingSurvive => "Falling 30s (T0)",
            Self::FallingArcade => "Falling 45s (T1)",
            Self::FallingNight => "Falling Night (T2)",
            Self::FallingTurbo => "Falling 60s (T3)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::FallingSurvive => "30s",
            Self::FallingArcade => "45s",
            Self::FallingNight => "Night",
            Self::FallingTurbo => "60s",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "falling-survive" | "falling_survive" | "survive" => Some(Self::FallingSurvive),
            "falling-arcade" | "falling_arcade" | "arcade" => Some(Self::FallingArcade),
            "falling-night" | "falling_night" | "night" => Some(Self::FallingNight),
            "falling-turbo" | "falling_turbo" | "turbo" => Some(Self::FallingTurbo),
            _ => None,
        }
    }
}

/// Curriculum tiers for external user-supplied Super Mario Bros. (NTSC NES) training.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesSmbCoursePattern {
    /// Tier 0: World 1-1 full clear (60s budget, 4s stall cutoff).
    #[default]
    #[serde(rename = "smb-1-1")]
    Smb1_1,
    /// Tier 1: World 1-2 underground, pipes & vertical elevators (60s budget).
    #[serde(rename = "smb-1-2")]
    Smb1_2,
    /// Tier 2: World 1-3 treetops, wide gaps & moving platforms (60s budget).
    #[serde(rename = "smb-1-3")]
    Smb1_3,
    /// Tier 3: World 1-4 castle, firebars, lava, Bowser & axe (60s budget).
    #[serde(rename = "smb-1-4")]
    Smb1_4,
    /// Tier 4: Continuous cold-boot World 1 gauntlet (1-1 → 1-4, 180s budget).
    #[serde(rename = "smb-world-1")]
    SmbWorld1,
    /// Tier 5: Underwater swimming levels (2-2 & 7-2: Bloopers, Cheep-Cheeps, whirlpools, 80s).
    #[serde(rename = "smb-water")]
    SmbWater,
    /// Tier 6: World 2 mix (2-1..2-4: springs, water, flying Cheep-Cheeps, castle lifts, 75s).
    #[serde(rename = "smb-world-2")]
    SmbWorld2,
    /// Tier 7: Worlds 3–5 mix (3-1..5-4: Hammer Bros, Lakitu, Bullet Bills, 4-4 maze, 80s).
    #[serde(rename = "smb-mid-game")]
    SmbMidGame,
    /// Tier 8: Worlds 6–8 mix (6-1..8-4: fast narrow lifts, 12-ball firebars, 7-4/8-4 mazes, 90s).
    #[serde(rename = "smb-late-game")]
    SmbLateGame,
    /// Tier 9: Full-game mastery across all 32 starts (Worlds 1–8, 120s budget).
    #[serde(rename = "smb-full-game")]
    SmbFullGame,
}

impl NesSmbCoursePattern {
    pub const CURRICULUM: [Self; 10] = [
        Self::Smb1_1,
        Self::Smb1_2,
        Self::Smb1_3,
        Self::Smb1_4,
        Self::SmbWorld1,
        Self::SmbWater,
        Self::SmbWorld2,
        Self::SmbMidGame,
        Self::SmbLateGame,
        Self::SmbFullGame,
    ];

    pub const ALL: [Self; 10] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::Smb1_1 => 0,
            Self::Smb1_2 => 1,
            Self::Smb1_3 => 2,
            Self::Smb1_4 => 3,
            Self::SmbWorld1 => 4,
            Self::SmbWater => 5,
            Self::SmbWorld2 => 6,
            Self::SmbMidGame => 7,
            Self::SmbLateGame => 8,
            Self::SmbFullGame => 9,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::Smb1_1),
            1 => Some(Self::Smb1_2),
            2 => Some(Self::Smb1_3),
            3 => Some(Self::Smb1_4),
            4 => Some(Self::SmbWorld1),
            5 => Some(Self::SmbWater),
            6 => Some(Self::SmbWorld2),
            7 => Some(Self::SmbMidGame),
            8 => Some(Self::SmbLateGame),
            9 => Some(Self::SmbFullGame),
            _ => None,
        }
    }

    /// 1-based `(world, level)` (`1..=8`, `1..=4`) booted for this tier and case seed.
    /// Mixes `seed` with an independent SplitMix64 finalizer so level selection is
    /// uncorrelated with upstream `seed % mix.len()` pattern selection while keeping
    /// paired timing variants (identical `seed`, opposite `entrance_right`) on the
    /// exact same stage.
    pub const fn start_level(self, seed: u64) -> (u8, u8) {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let mixed = z ^ (z >> 31);
        match self {
            Self::Smb1_1 | Self::SmbWorld1 => (1, 1),
            Self::Smb1_2 => (1, 2),
            Self::Smb1_3 => (1, 3),
            Self::Smb1_4 => (1, 4),
            Self::SmbWater => {
                if (mixed & 1) == 0 {
                    (2, 2)
                } else {
                    (7, 2)
                }
            }
            Self::SmbWorld2 => (2, (mixed % 4) as u8 + 1),
            Self::SmbMidGame => {
                let idx = (mixed % 12) as u8;
                (3 + idx / 4, (idx % 4) + 1)
            }
            Self::SmbLateGame => {
                let idx = (mixed % 12) as u8;
                (6 + idx / 4, (idx % 4) + 1)
            }
            Self::SmbFullGame => {
                let idx = (mixed % 32) as u8;
                (1 + idx / 4, (idx % 4) + 1)
            }
        }
    }

    /// True when this tier samples across multiple starting levels by case seed.
    pub const fn has_multiple_levels(self) -> bool {
        matches!(
            self,
            Self::SmbWater
                | Self::SmbWorld2
                | Self::SmbMidGame
                | Self::SmbLateGame
                | Self::SmbFullGame
        )
    }

    /// Number of consecutive levels Mario must clear to finish an episode on this tier.
    pub const fn levels_to_clear(self) -> u8 {
        match self {
            Self::SmbWorld1 => 4,
            Self::Smb1_1
            | Self::Smb1_2
            | Self::Smb1_3
            | Self::Smb1_4
            | Self::SmbWater
            | Self::SmbWorld2
            | Self::SmbMidGame
            | Self::SmbLateGame
            | Self::SmbFullGame => 1,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::Smb1_1 | Self::Smb1_2 | Self::Smb1_3 | Self::Smb1_4 => 3_600,
            Self::SmbWorld1 => 10_800,
            Self::SmbWater | Self::SmbMidGame => 4_800,
            Self::SmbWorld2 => 4_500,
            Self::SmbLateGame => 5_400,
            Self::SmbFullGame => 7_200,
        }
    }

    pub const fn stall_ticks(self) -> u64 {
        match self {
            Self::Smb1_1 => 240,
            Self::Smb1_2
            | Self::Smb1_3
            | Self::Smb1_4
            | Self::SmbWorld1
            | Self::SmbWater
            | Self::SmbWorld2
            | Self::SmbMidGame
            | Self::SmbLateGame
            | Self::SmbFullGame => 300,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Smb1_1 => "smb-1-1",
            Self::Smb1_2 => "smb-1-2",
            Self::Smb1_3 => "smb-1-3",
            Self::Smb1_4 => "smb-1-4",
            Self::SmbWorld1 => "smb-world-1",
            Self::SmbWater => "smb-water",
            Self::SmbWorld2 => "smb-world-2",
            Self::SmbMidGame => "smb-mid-game",
            Self::SmbLateGame => "smb-late-game",
            Self::SmbFullGame => "smb-full-game",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Smb1_1 => "SMB 1-1 (T0)",
            Self::Smb1_2 => "SMB 1-2 (T1)",
            Self::Smb1_3 => "SMB 1-3 (T2)",
            Self::Smb1_4 => "SMB 1-4 (T3)",
            Self::SmbWorld1 => "SMB World 1 (T4)",
            Self::SmbWater => "SMB Water (T5)",
            Self::SmbWorld2 => "SMB World 2 (T6)",
            Self::SmbMidGame => "SMB Worlds 3–5 (T7)",
            Self::SmbLateGame => "SMB Worlds 6–8 (T8)",
            Self::SmbFullGame => "SMB Full Game (T9)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Smb1_1 => "1-1",
            Self::Smb1_2 => "1-2",
            Self::Smb1_3 => "1-3",
            Self::Smb1_4 => "1-4",
            Self::SmbWorld1 => "W1",
            Self::SmbWater => "Water",
            Self::SmbWorld2 => "W2",
            Self::SmbMidGame => "W3-5",
            Self::SmbLateGame => "W6-8",
            Self::SmbFullGame => "Full",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smb-1-1" | "smb_1_1" | "1-1" | "w1-1" => Some(Self::Smb1_1),
            "smb-1-2" | "smb_1_2" | "1-2" | "w1-2" => Some(Self::Smb1_2),
            "smb-1-3" | "smb_1_3" | "1-3" | "w1-3" => Some(Self::Smb1_3),
            "smb-1-4" | "smb_1_4" | "1-4" | "w1-4" => Some(Self::Smb1_4),
            "smb-world-1" | "smb_world_1" | "world-1" | "w1" => Some(Self::SmbWorld1),
            "smb-water" | "smb_water" | "water" => Some(Self::SmbWater),
            "smb-world-2" | "smb_world_2" | "world-2" | "w2" => Some(Self::SmbWorld2),
            "smb-mid-game" | "smb_mid_game" | "mid-game" | "w3-5" => Some(Self::SmbMidGame),
            "smb-late-game" | "smb_late_game" | "late-game" | "w6-8" => Some(Self::SmbLateGame),
            "smb-full-game" | "smb_full_game" | "full-game" | "full" => Some(Self::SmbFullGame),
            _ => None,
        }
    }
}

/// 5-tier procedural SMB1 Gym curriculum built inside the authentic SMB1 NES
/// engine (`creature_controls_v1` / `creature_polar_v2` — directly transferable
/// to unmodified `nes-smb` stages).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesSmbGymCoursePattern {
    /// Tier 0: 100% 1-screen mirrored bidirectional 1-waypoint rooms focused on
    /// decisive L↔R traversal, running (`B`) for wide pits and tall `h=5` pipes,
    /// and clean jump timing (no low ceilings or multi-waypoint switchbacks).
    #[default]
    #[serde(rename = "smb-gym-basics")]
    GymBasics,
    /// Tier 1: 100% 1-screen mirrored bidirectional rooms for short-hop ceiling
    /// clearance, 2-waypoint switchbacks, and 3-waypoint Duck-style platform
    /// arenas (with T0 wide sprint pits & tall pipes retained in review so
    /// Mario learns when to slow down without losing `Run/B`).
    #[serde(rename = "smb-gym-rooms")]
    GymRooms,
    /// Tier 2: 4-screen randomized scrolling obstacle runs (pipes, 2–6 tile
    /// pits, Goombas, Koopas, and 2-Goomba squads at irregular 6–10 tile
    /// spacing) ending at a flagpole, with earlier 1-screen tiers in review.
    #[serde(rename = "smb-gym-scroll")]
    GymScroll,
    /// Tier 3: low brick ceilings & underground sideways exit pipes, staircases
    /// over pits, elevated islands with moving lifts, and tight obstacle combos
    /// / 2-waypoint overhang switchbacks (~20% Big Mario starts).
    #[serde(rename = "smb-gym-combos")]
    GymCombos,
    /// Tier 4: perturbed 3–4 screen slices drawn from all 19 unique dry non-maze
    /// Worlds 2–8 SMB1 stages (holding out World 1 for zero-shot transfer) with
    /// random reachable 2D waypoints and authentic endings.
    #[serde(rename = "smb-gym-real")]
    GymRealSlices,
}

impl NesSmbGymCoursePattern {
    pub const CURRICULUM: [Self; 5] = [
        Self::GymBasics,
        Self::GymRooms,
        Self::GymScroll,
        Self::GymCombos,
        Self::GymRealSlices,
    ];

    pub const ALL: [Self; 5] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::GymBasics => 0,
            Self::GymRooms => 1,
            Self::GymScroll => 2,
            Self::GymCombos => 3,
            Self::GymRealSlices => 4,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::GymBasics),
            1 => Some(Self::GymRooms),
            2 => Some(Self::GymScroll),
            3 => Some(Self::GymCombos),
            4 => Some(Self::GymRealSlices),
            _ => None,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::GymBasics => 1_200,     // 20 s
            Self::GymRooms => 1_200,      // 20 s
            Self::GymScroll => 1_200,     // 20 s
            Self::GymCombos => 1_500,     // 25 s
            Self::GymRealSlices => 1_800, // 30 s
        }
    }

    pub const fn stall_ticks(self) -> u64 {
        240 // 4 s of active play without progress
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::GymBasics => "smb-gym-basics",
            Self::GymRooms => "smb-gym-rooms",
            Self::GymScroll => "smb-gym-scroll",
            Self::GymCombos => "smb-gym-combos",
            Self::GymRealSlices => "smb-gym-real",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::GymBasics => "SMB Gym Basics (T0)",
            Self::GymRooms => "SMB Gym Rooms (T1)",
            Self::GymScroll => "SMB Gym Scroll (T2)",
            Self::GymCombos => "SMB Gym Combos (T3)",
            Self::GymRealSlices => "SMB Gym Real Slices (T4)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::GymBasics => "Basics",
            Self::GymRooms => "Rooms",
            Self::GymScroll => "Scroll",
            Self::GymCombos => "Combos",
            Self::GymRealSlices => "Real",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smb-gym-basics" | "smb_gym_basics" | "gym-basics" | "gym_basics" => {
                Some(Self::GymBasics)
            }
            "smb-gym-rooms" | "smb_gym_rooms" | "gym-rooms" | "gym_rooms" => Some(Self::GymRooms),
            "smb-gym-scroll" | "smb_gym_scroll" | "gym-scroll" | "gym_scroll" => {
                Some(Self::GymScroll)
            }
            "smb-gym-combos" | "smb_gym_combos" | "gym-combos" | "gym_combos" => {
                Some(Self::GymCombos)
            }
            "smb-gym-real" | "smb_gym_real" | "gym-real" | "gym_real" | "gym-slices" => {
                Some(Self::GymRealSlices)
            }
            _ => None,
        }
    }
}

/// Curriculum tiers for external user-supplied Contra (US NTSC NES) training.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesContraCoursePattern {
    /// Tier 0: Stage 1 — Jungle (horizontal outdoor, water, bridges, Defense Wall boss).
    #[default]
    #[serde(rename = "contra-1")]
    ContraStage1,
    /// Tier 1: Stage 2 — Base 1 (pseudo-3D indoor corridor, wall cores, Boss Eye).
    #[serde(rename = "contra-2")]
    ContraStage2,
    /// Tier 2: Stage 3 — Waterfall (vertical climb, moving rock platforms, Dragon boss).
    #[serde(rename = "contra-3")]
    ContraStage3,
    /// Tier 3: Stage 4 — Base 2 (pseudo-3D indoor corridor, plated cores, Godomuga twin boss).
    #[serde(rename = "contra-4")]
    ContraStage4,
    /// Tier 4: Stage 5 — Snow Field (tanks, ice grenades, Alien Carrier UFO boss).
    #[serde(rename = "contra-5")]
    ContraStage5,
    /// Tier 5: Stage 6 — Energy Zone (solid walls, fire beams, Giant Boss Soldier).
    #[serde(rename = "contra-6")]
    ContraStage6,
    /// Tier 6: Stage 7 — Hangar (claws, spiked walls, mine carts, Armored Door & mortars).
    #[serde(rename = "contra-7")]
    ContraStage7,
    /// Tier 7: Stage 8 — Alien's Lair (alien swarm, final Alien Heart Gomeramos King boss).
    #[serde(rename = "contra-8")]
    ContraStage8,
    /// Tier 8: 2-stage gauntlet starting from any of Stages 1–7 (tests transitions & weapon carry-over).
    #[serde(rename = "contra-gauntlet")]
    ContraGauntlet,
    /// Tier 9: Full 1-life 8-stage clear (Stages 1 → 8 consecutively from Jungle through Alien Heart).
    #[serde(rename = "contra-full-game")]
    ContraFullGame,
}

impl NesContraCoursePattern {
    pub const CURRICULUM: [Self; 10] = [
        Self::ContraStage1,
        Self::ContraStage2,
        Self::ContraStage3,
        Self::ContraStage4,
        Self::ContraStage5,
        Self::ContraStage6,
        Self::ContraStage7,
        Self::ContraStage8,
        Self::ContraGauntlet,
        Self::ContraFullGame,
    ];

    pub const ALL: [Self; 10] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::ContraStage1 => 0,
            Self::ContraStage2 => 1,
            Self::ContraStage3 => 2,
            Self::ContraStage4 => 3,
            Self::ContraStage5 => 4,
            Self::ContraStage6 => 5,
            Self::ContraStage7 => 6,
            Self::ContraStage8 => 7,
            Self::ContraGauntlet => 8,
            Self::ContraFullGame => 9,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::ContraStage1),
            1 => Some(Self::ContraStage2),
            2 => Some(Self::ContraStage3),
            3 => Some(Self::ContraStage4),
            4 => Some(Self::ContraStage5),
            5 => Some(Self::ContraStage6),
            6 => Some(Self::ContraStage7),
            7 => Some(Self::ContraStage8),
            8 => Some(Self::ContraGauntlet),
            9 => Some(Self::ContraFullGame),
            _ => None,
        }
    }

    /// 1-based Contra stage (`1..=8`) booted for this tier and case seed.
    /// Uses an independent SplitMix64 finalizer for `ContraGauntlet` so start
    /// stage sampling is uncorrelated with upstream `seed % mix.len()`.
    pub const fn start_stage(self, seed: u64) -> u8 {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let mixed = z ^ (z >> 31);
        match self {
            Self::ContraStage1 | Self::ContraFullGame => 1,
            Self::ContraStage2 => 2,
            Self::ContraStage3 => 3,
            Self::ContraStage4 => 4,
            Self::ContraStage5 => 5,
            Self::ContraStage6 => 6,
            Self::ContraStage7 => 7,
            Self::ContraStage8 => 8,
            Self::ContraGauntlet => (mixed % 7) as u8 + 1,
        }
    }

    pub const fn has_multiple_stages(self) -> bool {
        matches!(self, Self::ContraGauntlet)
    }

    /// Number of consecutive stages Bill must clear to finish an episode on this tier.
    pub const fn stages_to_clear(self) -> u8 {
        match self {
            Self::ContraGauntlet => 2,
            Self::ContraFullGame => 8,
            Self::ContraStage1
            | Self::ContraStage2
            | Self::ContraStage3
            | Self::ContraStage4
            | Self::ContraStage5
            | Self::ContraStage6
            | Self::ContraStage7
            | Self::ContraStage8 => 1,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::ContraStage1
            | Self::ContraStage2
            | Self::ContraStage3
            | Self::ContraStage4
            | Self::ContraStage6
            | Self::ContraStage8 => 7_200,
            Self::ContraStage5 | Self::ContraStage7 => 9_000,
            Self::ContraGauntlet => 16_200,
            Self::ContraFullGame => 54_000,
        }
    }

    /// Active-play ticks without forward/damage progress before timing out.
    pub const fn stall_ticks(self) -> u64 {
        match self {
            Self::ContraStage2 | Self::ContraStage4 => 600,
            Self::ContraStage1
            | Self::ContraStage3
            | Self::ContraStage5
            | Self::ContraStage6
            | Self::ContraStage7
            | Self::ContraStage8
            | Self::ContraGauntlet
            | Self::ContraFullGame => 480,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::ContraStage1 => "contra-1",
            Self::ContraStage2 => "contra-2",
            Self::ContraStage3 => "contra-3",
            Self::ContraStage4 => "contra-4",
            Self::ContraStage5 => "contra-5",
            Self::ContraStage6 => "contra-6",
            Self::ContraStage7 => "contra-7",
            Self::ContraStage8 => "contra-8",
            Self::ContraGauntlet => "contra-gauntlet",
            Self::ContraFullGame => "contra-full-game",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ContraStage1 => "Jungle (T0)",
            Self::ContraStage2 => "Base 1 (T1)",
            Self::ContraStage3 => "Waterfall (T2)",
            Self::ContraStage4 => "Base 2 (T3)",
            Self::ContraStage5 => "Snow Field (T4)",
            Self::ContraStage6 => "Energy Zone (T5)",
            Self::ContraStage7 => "Hangar (T6)",
            Self::ContraStage8 => "Alien's Lair (T7)",
            Self::ContraGauntlet => "2-Stage Gauntlet (T8)",
            Self::ContraFullGame => "Full Game 1–8 (T9)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::ContraStage1 => "S1",
            Self::ContraStage2 => "S2",
            Self::ContraStage3 => "S3",
            Self::ContraStage4 => "S4",
            Self::ContraStage5 => "S5",
            Self::ContraStage6 => "S6",
            Self::ContraStage7 => "S7",
            Self::ContraStage8 => "S8",
            Self::ContraGauntlet => "2-Stg",
            Self::ContraFullGame => "Full",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "contra-1" | "contra_1" | "jungle" | "s1" => Some(Self::ContraStage1),
            "contra-2" | "contra_2" | "base-1" | "base1" | "s2" => Some(Self::ContraStage2),
            "contra-3" | "contra_3" | "waterfall" | "s3" => Some(Self::ContraStage3),
            "contra-4" | "contra_4" | "base-2" | "base2" | "s4" => Some(Self::ContraStage4),
            "contra-5" | "contra_5" | "snow-field" | "snow" | "s5" => Some(Self::ContraStage5),
            "contra-6" | "contra_6" | "energy-zone" | "energy" | "s6" => Some(Self::ContraStage6),
            "contra-7" | "contra_7" | "hangar" | "s7" => Some(Self::ContraStage7),
            "contra-8" | "contra_8" | "aliens-lair" | "lair" | "s8" => Some(Self::ContraStage8),
            "contra-gauntlet" | "contra_gauntlet" | "gauntlet" => Some(Self::ContraGauntlet),
            "contra-full-game" | "contra_full_game" | "contra-full" => Some(Self::ContraFullGame),
            _ => None,
        }
    }
}

/// Curriculum tiers for external user-supplied Super Mario Bros. 2 (US NTSC NES)
/// training across all 20 stages (Worlds 1-1 through 7-2) and all 4 playable
/// characters rotated deterministically by case seed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesSmb2CoursePattern {
    /// Tier 0: World 1-1 (sky drop, door, vine climb, falling logs, Birdo, Crystal, Hawkmouth).
    #[default]
    #[serde(rename = "smb2-1-1")]
    Smb2_1_1,
    /// Tier 1: World 1-2 (Pidgit flying carpet, key + Phanto + locked door, Birdo).
    #[serde(rename = "smb2-1-2")]
    Smb2_1_2,
    /// Tier 2: World 1-3 (overworld run, Spark fortress climb, Mouser bomb boss).
    #[serde(rename = "smb2-1-3")]
    Smb2_1_3,
    /// Tier 3: World 1 gauntlet (1-1 -> 1-2 -> 1-3 consecutive, warps disallowed).
    #[serde(rename = "smb2-world1")]
    Smb2World1,
    /// Tier 4: World 2 desert stages (2-1..2-3: sand digging, quicksand, Cobrats, Tryclyde).
    #[serde(rename = "smb2-desert")]
    Smb2Desert,
    /// Tier 5: World 3 stages (3-1..3-3: waterfalls, clouds, key fortress, Mouser).
    #[serde(rename = "smb2-world3")]
    Smb2World3,
    /// Tier 6: World 4 ice stages (4-1..4-3: slippery ice, Autobombs, whales, Fryguy).
    #[serde(rename = "smb2-ice")]
    Smb2Ice,
    /// Tier 7: World 5 night stages (5-1..5-3: falling logs, Albatoss, Clawgrip).
    #[serde(rename = "smb2-midgame")]
    Smb2MidGame,
    /// Tier 8: Worlds 6 & 7 late-game stages (6-1..7-2: pyramids, sky climb, Wart's castle).
    #[serde(rename = "smb2-lategame")]
    Smb2LateGame,
    /// Tier 9: Full game warpless run (1-1 through 7-2, all 20 stages).
    #[serde(rename = "smb2-full-game")]
    Smb2FullGame,
}

impl NesSmb2CoursePattern {
    pub const CURRICULUM: [Self; 10] = [
        Self::Smb2_1_1,
        Self::Smb2_1_2,
        Self::Smb2_1_3,
        Self::Smb2World1,
        Self::Smb2Desert,
        Self::Smb2World3,
        Self::Smb2Ice,
        Self::Smb2MidGame,
        Self::Smb2LateGame,
        Self::Smb2FullGame,
    ];

    pub const ALL: [Self; 10] = Self::CURRICULUM;

    /// `WorldStartingLevel` table from US SMB2 (`0..=19` -> Worlds 1-1..7-2).
    pub const WORLD_STARTING_LEVEL: [u8; 8] = [0, 3, 6, 9, 12, 15, 18, 20];

    pub const fn tier(self) -> u8 {
        match self {
            Self::Smb2_1_1 => 0,
            Self::Smb2_1_2 => 1,
            Self::Smb2_1_3 => 2,
            Self::Smb2World1 => 3,
            Self::Smb2Desert => 4,
            Self::Smb2World3 => 5,
            Self::Smb2Ice => 6,
            Self::Smb2MidGame => 7,
            Self::Smb2LateGame => 8,
            Self::Smb2FullGame => 9,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::Smb2_1_1),
            1 => Some(Self::Smb2_1_2),
            2 => Some(Self::Smb2_1_3),
            3 => Some(Self::Smb2World1),
            4 => Some(Self::Smb2Desert),
            5 => Some(Self::Smb2World3),
            6 => Some(Self::Smb2Ice),
            7 => Some(Self::Smb2MidGame),
            8 => Some(Self::Smb2LateGame),
            9 => Some(Self::Smb2FullGame),
            _ => None,
        }
    }

    /// Maps an absolute 0-based SMB2 level index (`0..=19`) to `(world_0based, stage_in_world_0based)`.
    pub const fn level_to_world_stage(level_idx: u8) -> (u8, u8) {
        let mut world = 0_usize;
        while world < 6 && level_idx >= Self::WORLD_STARTING_LEVEL[world + 1] {
            world += 1;
        }
        (world as u8, level_idx - Self::WORLD_STARTING_LEVEL[world])
    }

    /// 0-based SMB2 level index (`0..=19`, matching `$0531 CurrentLevel`) booted
    /// for this tier and case seed. Uses an independent SplitMix64 finalizer so
    /// multi-level tier sampling stays uncorrelated with upstream `seed % mix.len()`.
    pub const fn start_level_index(self, seed: u64) -> u8 {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let mixed = z ^ (z >> 31);
        match self {
            Self::Smb2_1_1 | Self::Smb2World1 | Self::Smb2FullGame => 0,
            Self::Smb2_1_2 => 1,
            Self::Smb2_1_3 => 2,
            Self::Smb2Desert => 3 + (mixed % 3) as u8,
            Self::Smb2World3 => 6 + (mixed % 3) as u8,
            Self::Smb2Ice => 9 + (mixed % 3) as u8,
            Self::Smb2MidGame => 12 + (mixed % 3) as u8,
            Self::Smb2LateGame => 15 + (mixed % 5) as u8,
        }
    }

    /// 0-based playable SMB2 character (`0` Mario, `1` Princess, `2` Toad, `3` Luigi)
    /// rotated evenly across seeds using an independent SplitMix64 salt so character
    /// choice is uncorrelated with stage sampling.
    pub const fn start_character(seed: u64) -> u8 {
        let mut z = seed.wrapping_add(0xd1b5_4a32_d192_ed03);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) & 0x03) as u8
    }

    pub const fn character_name(character: u8) -> &'static str {
        match character & 0x03 {
            0 => "Mario",
            1 => "Princess",
            2 => "Toad",
            _ => "Luigi",
        }
    }

    pub const fn has_multiple_levels(self) -> bool {
        matches!(
            self,
            Self::Smb2Desert
                | Self::Smb2World3
                | Self::Smb2Ice
                | Self::Smb2MidGame
                | Self::Smb2LateGame
        )
    }

    /// Number of consecutive stages the player must clear to finish an episode on this tier.
    pub const fn stages_to_clear(self) -> u8 {
        match self {
            Self::Smb2World1 => 3,
            Self::Smb2FullGame => 20,
            Self::Smb2_1_1
            | Self::Smb2_1_2
            | Self::Smb2_1_3
            | Self::Smb2Desert
            | Self::Smb2World3
            | Self::Smb2Ice
            | Self::Smb2MidGame
            | Self::Smb2LateGame => 1,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::Smb2_1_1
            | Self::Smb2_1_2
            | Self::Smb2_1_3
            | Self::Smb2Desert
            | Self::Smb2World3
            | Self::Smb2Ice
            | Self::Smb2MidGame => 10_800,
            Self::Smb2LateGame => 12_000,
            Self::Smb2World1 => 25_200,
            Self::Smb2FullGame => 54_000,
        }
    }

    /// Active-play ticks without forward/area/boss progress before timing out.
    pub const fn stall_ticks(self) -> u64 {
        720
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Smb2_1_1 => "smb2-1-1",
            Self::Smb2_1_2 => "smb2-1-2",
            Self::Smb2_1_3 => "smb2-1-3",
            Self::Smb2World1 => "smb2-world1",
            Self::Smb2Desert => "smb2-desert",
            Self::Smb2World3 => "smb2-world3",
            Self::Smb2Ice => "smb2-ice",
            Self::Smb2MidGame => "smb2-midgame",
            Self::Smb2LateGame => "smb2-lategame",
            Self::Smb2FullGame => "smb2-full-game",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Smb2_1_1 => "World 1-1 (T0)",
            Self::Smb2_1_2 => "World 1-2 (T1)",
            Self::Smb2_1_3 => "World 1-3 (T2)",
            Self::Smb2World1 => "World 1 1-1..1-3 (T3)",
            Self::Smb2Desert => "World 2 Desert (T4)",
            Self::Smb2World3 => "World 3 Skies (T5)",
            Self::Smb2Ice => "World 4 Ice (T6)",
            Self::Smb2MidGame => "World 5 Night (T7)",
            Self::Smb2LateGame => "Worlds 6–7 Late (T8)",
            Self::Smb2FullGame => "Full Game 1-1..7-2 (T9)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Smb2_1_1 => "1-1",
            Self::Smb2_1_2 => "1-2",
            Self::Smb2_1_3 => "1-3",
            Self::Smb2World1 => "W1",
            Self::Smb2Desert => "W2",
            Self::Smb2World3 => "W3",
            Self::Smb2Ice => "W4",
            Self::Smb2MidGame => "W5",
            Self::Smb2LateGame => "W6-7",
            Self::Smb2FullGame => "Full",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smb2-1-1" | "smb2_1_1" | "smb2-1" => Some(Self::Smb2_1_1),
            "smb2-1-2" | "smb2_1_2" | "smb2-2" => Some(Self::Smb2_1_2),
            "smb2-1-3" | "smb2_1_3" | "smb2-3" => Some(Self::Smb2_1_3),
            "smb2-world1" | "smb2_world1" | "smb2-w1" => Some(Self::Smb2World1),
            "smb2-desert" | "smb2_desert" | "smb2-w2" => Some(Self::Smb2Desert),
            "smb2-world3" | "smb2_world3" | "smb2-w3" => Some(Self::Smb2World3),
            "smb2-ice" | "smb2_ice" | "smb2-w4" => Some(Self::Smb2Ice),
            "smb2-midgame" | "smb2_midgame" | "smb2-w5" => Some(Self::Smb2MidGame),
            "smb2-lategame" | "smb2_lategame" | "smb2-w6-7" => Some(Self::Smb2LateGame),
            "smb2-full-game" | "smb2_full_game" | "smb2-full" => Some(Self::Smb2FullGame),
            _ => None,
        }
    }
}

/// 10-tier curriculum for US NTSC Bubble Bobble (NES) spanning all 112 normal
/// & secret rounds plus the Super Drunk final boss (`round = 113`), mixing
/// solo 1P Bub and 2P Co-Op Bub+Bob across normal tiers and using 2P Co-Op on
/// Super Drunk and Full Run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesBubbleBobbleCoursePattern {
    /// Tier 0: Round 1 (3 Zen-Chans — learn trapping, popping, and bubble-bouncing).
    #[default]
    #[serde(rename = "bb-round1")]
    BbRound1,
    /// Tier 1: Rounds 1–9 (Zen-Chans + Mighta projectile enemies, single rounds).
    #[serde(rename = "bb-early")]
    BbEarly,
    /// Tier 2: Rounds 10–24 (Hidegons, Monstas, wrap holes & climbs; 2-round chains).
    #[serde(rename = "bb-r10-24")]
    BbRounds10To24,
    /// Tier 3: Rounds 25–48 (Banebou hoppers + Drunk boomerang throwers; 2-round chains).
    #[serde(rename = "bb-r25-48")]
    BbRounds25To48,
    /// Tier 4: Rounds 49–74 (full 8-species roster incl. Invaders & Pulpuls; 2-round chains).
    #[serde(rename = "bb-r49-74")]
    BbRounds49To74,
    /// Tier 5: Rounds 75–99 (late-game high-speed arenas & strong currents; 2-round chains).
    #[serde(rename = "bb-r75-99")]
    BbRounds75To99,
    /// Tier 6: Rounds 100–112 (`A0–B2`, the 13 NES-exclusive extended rounds; 2-round chains).
    #[serde(rename = "bb-secret")]
    BbSecretRounds,
    /// Tier 7: Round 113 (Super Drunk final boss in 2P Co-Op — grab Lightning Potion & defeat).
    #[serde(rename = "bb-super-drunk")]
    BbSuperDrunk,
    /// Tier 8: 10-round consecutive endurance gauntlet sampled from Rounds 1–112 (1P/2P mix).
    #[serde(rename = "bb-gauntlet10")]
    BbGauntlet10,
    /// Tier 9: Full consecutive run from Round 1 through Round 99 + Super Drunk (2P Co-Op).
    #[serde(rename = "bb-full-run")]
    BbFullRun,
}

impl NesBubbleBobbleCoursePattern {
    pub const CURRICULUM: [Self; 10] = [
        Self::BbRound1,
        Self::BbEarly,
        Self::BbRounds10To24,
        Self::BbRounds25To48,
        Self::BbRounds49To74,
        Self::BbRounds75To99,
        Self::BbSecretRounds,
        Self::BbSuperDrunk,
        Self::BbGauntlet10,
        Self::BbFullRun,
    ];

    pub const ALL: [Self; 10] = Self::CURRICULUM;

    /// Total normal + extended rounds before Super Drunk (`1..=112`), plus `113` = Super Drunk.
    pub const NORMAL_ROUND_COUNT: u8 = 112;
    pub const SUPER_DRUNK_ROUND: u8 = 113;

    pub const fn tier(self) -> u8 {
        match self {
            Self::BbRound1 => 0,
            Self::BbEarly => 1,
            Self::BbRounds10To24 => 2,
            Self::BbRounds25To48 => 3,
            Self::BbRounds49To74 => 4,
            Self::BbRounds75To99 => 5,
            Self::BbSecretRounds => 6,
            Self::BbSuperDrunk => 7,
            Self::BbGauntlet10 => 8,
            Self::BbFullRun => 9,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::BbRound1),
            1 => Some(Self::BbEarly),
            2 => Some(Self::BbRounds10To24),
            3 => Some(Self::BbRounds25To48),
            4 => Some(Self::BbRounds49To74),
            5 => Some(Self::BbRounds75To99),
            6 => Some(Self::BbSecretRounds),
            7 => Some(Self::BbSuperDrunk),
            8 => Some(Self::BbGauntlet10),
            9 => Some(Self::BbFullRun),
            _ => None,
        }
    }

    /// 1-based starting round (`1..=112`, or `113` for Super Drunk) for this tier and seed.
    pub const fn start_round(self, seed: u64) -> u8 {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let mixed = z ^ (z >> 31);
        match self {
            Self::BbRound1 | Self::BbFullRun => 1,
            Self::BbEarly => 1 + (mixed % 9) as u8,
            Self::BbRounds10To24 => 10 + (mixed % 15) as u8,
            Self::BbRounds25To48 => 25 + (mixed % 24) as u8,
            Self::BbRounds49To74 => 49 + (mixed % 26) as u8,
            Self::BbRounds75To99 => 75 + (mixed % 24) as u8, // 75..=98 so 2-round chains stay <= 99
            Self::BbSecretRounds => 100 + (mixed % 12) as u8, // 100..=111 so 2-round chains stay <= 112
            Self::BbSuperDrunk => Self::SUPER_DRUNK_ROUND,
            // 10-round endurance chains stay within 1..=99 (1..=90) or 100..=112 (100..=103).
            Self::BbGauntlet10 => {
                let slot = (mixed % 94) as u8;
                if slot < 90 {
                    1 + slot
                } else {
                    100 + (slot - 90)
                }
            }
        }
    }

    /// Whether this case runs 2-player co-op (Bub + Bob, two instances of the
    /// same genome with independent recurrent states) or 1-player solo Bub.
    /// Uses an independent SplitMix64 salt so 1P/2P selection is uncorrelated
    /// with starting round selection.
    pub const fn start_two_player(self, seed: u64) -> bool {
        match self {
            Self::BbSuperDrunk | Self::BbFullRun => true,
            Self::BbRound1
            | Self::BbEarly
            | Self::BbRounds10To24
            | Self::BbRounds25To48
            | Self::BbRounds49To74
            | Self::BbRounds75To99
            | Self::BbSecretRounds
            | Self::BbGauntlet10 => {
                let mut z = seed.wrapping_add(0xd1b5_4a32_d192_ed03);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((z ^ (z >> 31)) & 1) != 0
            }
        }
    }

    pub const fn has_multiple_rounds(self) -> bool {
        matches!(
            self,
            Self::BbEarly
                | Self::BbRounds10To24
                | Self::BbRounds25To48
                | Self::BbRounds49To74
                | Self::BbRounds75To99
                | Self::BbSecretRounds
                | Self::BbGauntlet10
        )
    }

    /// Consecutive stages to clear to finish an episode on this tier.
    /// `BbFullRun` clears Rounds 1..99 plus Super Drunk (100 stages total).
    pub const fn stages_to_clear(self) -> u8 {
        match self {
            Self::BbRound1 | Self::BbEarly | Self::BbSuperDrunk => 1,
            Self::BbRounds10To24
            | Self::BbRounds25To48
            | Self::BbRounds49To74
            | Self::BbRounds75To99
            | Self::BbSecretRounds => 2,
            Self::BbGauntlet10 => 10,
            Self::BbFullRun => 100,
        }
    }

    /// Total visit tick budget at 60 Hz.
    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::BbRound1 | Self::BbEarly => 4_500, // 75 s
            Self::BbRounds10To24
            | Self::BbRounds25To48
            | Self::BbRounds49To74
            | Self::BbRounds75To99
            | Self::BbSecretRounds => 9_000, // 150 s
            Self::BbSuperDrunk => 9_000,             // 150 s
            Self::BbGauntlet10 => 36_000,            // 10 min
            Self::BbFullRun => 180_000, // 50 min: ~62.5k mandatory stage transitions + combat & boss
        }
    }

    /// Active-play ticks without a progress milestone (trap/kill/boss-hit/clear) before timeout.
    pub const fn stall_ticks(self) -> u64 {
        match self {
            Self::BbSuperDrunk => 1_500, // 25 s
            _ => 1_080,                  // 18 s
        }
    }

    pub fn format_round(round: u8) -> String {
        if round >= Self::SUPER_DRUNK_ROUND {
            "Boss".into()
        } else if round >= 100 {
            let ext = round - 100;
            let letter = (b'A' + (ext / 10)) as char;
            format!("{letter}{}", ext % 10)
        } else {
            format!("R{round}")
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::BbRound1 => "bb-round1",
            Self::BbEarly => "bb-early",
            Self::BbRounds10To24 => "bb-r10-24",
            Self::BbRounds25To48 => "bb-r25-48",
            Self::BbRounds49To74 => "bb-r49-74",
            Self::BbRounds75To99 => "bb-r75-99",
            Self::BbSecretRounds => "bb-secret",
            Self::BbSuperDrunk => "bb-super-drunk",
            Self::BbGauntlet10 => "bb-gauntlet10",
            Self::BbFullRun => "bb-full-run",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::BbRound1 => "Round 1 (T0)",
            Self::BbEarly => "Rounds 1–9 (T1)",
            Self::BbRounds10To24 => "Rounds 10–24 (T2)",
            Self::BbRounds25To48 => "Rounds 25–48 (T3)",
            Self::BbRounds49To74 => "Rounds 49–74 (T4)",
            Self::BbRounds75To99 => "Rounds 75–99 (T5)",
            Self::BbSecretRounds => "Rounds A0–B2 Secret (T6)",
            Self::BbSuperDrunk => "Super Drunk Boss (T7)",
            Self::BbGauntlet10 => "10-Round Gauntlet (T8)",
            Self::BbFullRun => "Full Run R1–Boss (T9)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::BbRound1 => "R1",
            Self::BbEarly => "R1-9",
            Self::BbRounds10To24 => "R10-24",
            Self::BbRounds25To48 => "R25-48",
            Self::BbRounds49To74 => "R49-74",
            Self::BbRounds75To99 => "R75-99",
            Self::BbSecretRounds => "A0-B2",
            Self::BbSuperDrunk => "Boss",
            Self::BbGauntlet10 => "G10",
            Self::BbFullRun => "Full",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "bb-round1" | "bb_round1" | "bb-r1" | "bb-1" => Some(Self::BbRound1),
            "bb-early" | "bb_early" | "bb-r1-9" => Some(Self::BbEarly),
            "bb-r10-24" | "bb_r10_24" => Some(Self::BbRounds10To24),
            "bb-r25-48" | "bb_r25_48" => Some(Self::BbRounds25To48),
            "bb-r49-74" | "bb_r49_74" => Some(Self::BbRounds49To74),
            "bb-r75-99" | "bb_r75_99" => Some(Self::BbRounds75To99),
            "bb-secret" | "bb_secret" | "bb-a0-b2" => Some(Self::BbSecretRounds),
            "bb-super-drunk" | "bb_super_drunk" | "bb-boss" => Some(Self::BbSuperDrunk),
            "bb-gauntlet10" | "bb_gauntlet10" | "bb-g10" => Some(Self::BbGauntlet10),
            "bb-full-run" | "bb_full_run" | "bb-full" => Some(Self::BbFullRun),
            _ => None,
        }
    }
}

/// 10-tier curriculum for external user-supplied Super Mario Bros. 3 (US NTSC
/// NES) training across all 8 worlds (numbered stages, Fortresses, Airships,
/// Desert Pyramid/Quicksand, Sky Tower, Piranha Traps, Tanks, Navy, Hand Traps,
/// and Bowser's Castle). Mario always starts Small naturally; the harness
/// handles World Map stage entry and Warp Whistles are disallowed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesSmb3CoursePattern {
    /// Tier 0: World 1-1 (Goombas, Koopas, Super Leaf, P-meter, Goal Roulette).
    #[default]
    #[serde(rename = "smb3-1-1")]
    Smb3_1_1,
    /// Tier 1: World 1 action stages (`1-1, 1-2, 1-3, 1-5, 1-6` — slopes, sliding, underground, lifts).
    #[serde(rename = "smb3-w1-core")]
    Smb3World1Core,
    /// Tier 2: World 1 autoscroll & boss stages (`1-4, 1-F, 1-Airship` — autoscroller, Boom Boom, Larry).
    #[serde(rename = "smb3-w1-boss")]
    Smb3World1Boss,
    /// Tier 3: World 1 continuous gauntlet (`1-1 -> 1-2 -> 1-3 -> 1-4 -> 1-F -> 1-5 -> 1-6 -> 1-Airship`).
    #[serde(rename = "smb3-world1")]
    Smb3World1,
    /// Tier 4: World 2 Desert Land (`2-1..2-5, 2-F, 2-Quicksand, 2-Pyramid, 2-Airship`).
    #[serde(rename = "smb3-world2")]
    Smb3World2,
    /// Tier 5: World 3 Water Land (`3-1..3-9, 3-F1, 3-F2, 3-Airship` — swimming & rising water).
    #[serde(rename = "smb3-world3")]
    Smb3World3,
    /// Tier 6: World 4 Giant Land (`4-1..4-6, 4-F1, 4-F2, 4-Airship`).
    #[serde(rename = "smb3-world4")]
    Smb3World4,
    /// Tier 7: Worlds 5–6 Sky & Ice Land (Kuribo's Shoe, Spiral Tower, ice physics, Roy & Lemmy).
    #[serde(rename = "smb3-w5-w6")]
    Smb3Worlds5To6,
    /// Tier 8: Worlds 7–8 Pipe & Dark Land (pipe mazes, Tanks, Navy, Hand Traps, Bowser's Castle).
    #[serde(rename = "smb3-w7-w8")]
    Smb3Worlds7To8,
    /// Tier 9: Full 8-World warpless campaign from World 1-1 through Bowser's Castle (1 life, no whistles).
    #[serde(rename = "smb3-full-game")]
    Smb3FullGame,
}

impl NesSmb3CoursePattern {
    pub const CURRICULUM: [Self; 10] = [
        Self::Smb3_1_1,
        Self::Smb3World1Core,
        Self::Smb3World1Boss,
        Self::Smb3World1,
        Self::Smb3World2,
        Self::Smb3World3,
        Self::Smb3World4,
        Self::Smb3Worlds5To6,
        Self::Smb3Worlds7To8,
        Self::Smb3FullGame,
    ];

    pub const ALL: [Self; 10] = Self::CURRICULUM;

    /// Number of consecutive stages in the continuous warpless campaign (`Smb3FullGame`).
    /// Covers every world's core route, Fortresses, Airships, World 8 vehicles, and Bowser's Castle.
    pub const FULL_CAMPAIGN_STAGE_COUNT: u8 = 40;

    pub const fn tier(self) -> u8 {
        match self {
            Self::Smb3_1_1 => 0,
            Self::Smb3World1Core => 1,
            Self::Smb3World1Boss => 2,
            Self::Smb3World1 => 3,
            Self::Smb3World2 => 4,
            Self::Smb3World3 => 5,
            Self::Smb3World4 => 6,
            Self::Smb3Worlds5To6 => 7,
            Self::Smb3Worlds7To8 => 8,
            Self::Smb3FullGame => 9,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::Smb3_1_1),
            1 => Some(Self::Smb3World1Core),
            2 => Some(Self::Smb3World1Boss),
            3 => Some(Self::Smb3World1),
            4 => Some(Self::Smb3World2),
            5 => Some(Self::Smb3World3),
            6 => Some(Self::Smb3World4),
            7 => Some(Self::Smb3Worlds5To6),
            8 => Some(Self::Smb3Worlds7To8),
            9 => Some(Self::Smb3FullGame),
            _ => None,
        }
    }

    /// Independent SplitMix64 hash of `seed` for deterministic stage selection
    /// within multi-stage sampling tiers, uncorrelated with upstream pattern modulo.
    pub const fn mix_seed(seed: u64) -> u64 {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// True when this tier samples across multiple stages by case seed.
    pub const fn has_multiple_stages(self) -> bool {
        matches!(
            self,
            Self::Smb3World1Core
                | Self::Smb3World1Boss
                | Self::Smb3World2
                | Self::Smb3World3
                | Self::Smb3World4
                | Self::Smb3Worlds5To6
                | Self::Smb3Worlds7To8
        )
    }

    /// Number of consecutive stages Mario must clear to finish an episode on this tier.
    pub const fn stages_to_clear(self) -> u8 {
        match self {
            Self::Smb3World1 => 8,
            Self::Smb3FullGame => Self::FULL_CAMPAIGN_STAGE_COUNT,
            Self::Smb3_1_1
            | Self::Smb3World1Core
            | Self::Smb3World1Boss
            | Self::Smb3World2
            | Self::Smb3World3
            | Self::Smb3World4
            | Self::Smb3Worlds5To6
            | Self::Smb3Worlds7To8 => 1,
        }
    }

    /// Total episode tick budget at 60 Hz (including World Map auto-walk transitions
    /// on multi-stage tiers).
    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::Smb3_1_1 | Self::Smb3World1Core => 5_400, // 90 s
            Self::Smb3World1Boss => 7_200,                  // 120 s (autoscroll + boss)
            Self::Smb3World1 => 36_000,                     // 10 min (8 stages + map walks)
            Self::Smb3World2 | Self::Smb3World3 | Self::Smb3World4 => 7_200,
            Self::Smb3Worlds5To6 | Self::Smb3Worlds7To8 => 9_000, // 150 s (towers/fortresses/Bowser)
            Self::Smb3FullGame => 120_000, // 33 min (40 stages + map transitions)
        }
    }

    /// Active-play ticks without horizontal/vertical/sub-area/boss progress before timeout.
    pub const fn stall_ticks(self) -> u64 {
        match self {
            Self::Smb3_1_1 => 360,                                                 // 6 s
            Self::Smb3World1Core | Self::Smb3World1Boss | Self::Smb3World1 => 480, // 8 s
            _ => 600, // 10 s (fortress doors, autoscroll holds, boss phases)
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Smb3_1_1 => "smb3-1-1",
            Self::Smb3World1Core => "smb3-w1-core",
            Self::Smb3World1Boss => "smb3-w1-boss",
            Self::Smb3World1 => "smb3-world1",
            Self::Smb3World2 => "smb3-world2",
            Self::Smb3World3 => "smb3-world3",
            Self::Smb3World4 => "smb3-world4",
            Self::Smb3Worlds5To6 => "smb3-w5-w6",
            Self::Smb3Worlds7To8 => "smb3-w7-w8",
            Self::Smb3FullGame => "smb3-full-game",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Smb3_1_1 => "World 1-1 (T0)",
            Self::Smb3World1Core => "W1 Core Stages (T1)",
            Self::Smb3World1Boss => "W1 Boss & Scroll (T2)",
            Self::Smb3World1 => "World 1 Full (T3)",
            Self::Smb3World2 => "World 2 Desert (T4)",
            Self::Smb3World3 => "World 3 Water (T5)",
            Self::Smb3World4 => "World 4 Giant (T6)",
            Self::Smb3Worlds5To6 => "Worlds 5–6 Sky/Ice (T7)",
            Self::Smb3Worlds7To8 => "Worlds 7–8 Pipe/Dark (T8)",
            Self::Smb3FullGame => "Full 8-World Campaign (T9)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Smb3_1_1 => "1-1",
            Self::Smb3World1Core => "W1-Core",
            Self::Smb3World1Boss => "W1-Boss",
            Self::Smb3World1 => "W1",
            Self::Smb3World2 => "W2",
            Self::Smb3World3 => "W3",
            Self::Smb3World4 => "W4",
            Self::Smb3Worlds5To6 => "W5-6",
            Self::Smb3Worlds7To8 => "W7-8",
            Self::Smb3FullGame => "Full",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smb3-1-1" | "smb3_1_1" | "smb3-1" => Some(Self::Smb3_1_1),
            "smb3-w1-core" | "smb3_w1_core" | "smb3-core" => Some(Self::Smb3World1Core),
            "smb3-w1-boss" | "smb3_w1_boss" | "smb3-boss" => Some(Self::Smb3World1Boss),
            "smb3-world1" | "smb3_world1" | "smb3-w1" => Some(Self::Smb3World1),
            "smb3-world2" | "smb3_world2" | "smb3-w2" | "smb3-desert" => Some(Self::Smb3World2),
            "smb3-world3" | "smb3_world3" | "smb3-w3" | "smb3-water" => Some(Self::Smb3World3),
            "smb3-world4" | "smb3_world4" | "smb3-w4" | "smb3-giant" => Some(Self::Smb3World4),
            "smb3-w5-w6" | "smb3_w5_w6" | "smb3-w5-6" => Some(Self::Smb3Worlds5To6),
            "smb3-w7-w8" | "smb3_w7_w8" | "smb3-w7-8" => Some(Self::Smb3Worlds7To8),
            "smb3-full-game" | "smb3_full_game" | "smb3-full" => Some(Self::Smb3FullGame),
            _ => None,
        }
    }
}

/// Unified course pattern across all creature training tasks.
/// Uses `#[serde(untagged)]` because each task's pattern slugs are disjoint,
/// preserving exact wire/checkpoint compatibility for Clock Duck runs.
/// 9-tier curriculum for external user-supplied US NTSC Life Force (Konami,
/// Mapper 2 UxROM) spanning all 6 alternating horizontal/vertical stages,
/// Gradius power-up bar economy, every stage boss plus the Stage 6 escape
/// tunnel, and both solo 1P Vic Viper and 2P Co-Op (Vic Viper + Lord British).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NesLifeForceCoursePattern {
    /// Tier 0: Stage 1 — Organic (Horizontal, pulsing flesh walls, Golem boss; 1P/2P mix).
    #[default]
    #[serde(rename = "lf-1")]
    LfStage1,
    /// Tier 1: Stage 2 — Asteroid (Vertical, meteor storm, Tetran 4-arm boss; 1P/2P mix).
    #[serde(rename = "lf-2")]
    LfStage2,
    /// Tier 2: Stage 3 — Prominence (Horizontal, solar flares, Intruder boss; 1P/2P mix).
    #[serde(rename = "lf-3")]
    LfStage3,
    /// Tier 3: Stage 4 — Cell (Vertical, high-speed warp tunnel & cells, Cranium boss; 1P/2P mix).
    #[serde(rename = "lf-4")]
    LfStage4,
    /// Tier 4: Stage 5 — Egyptian (Horizontal, Moai/statue labyrinth, Pharaoh boss; 1P/2P mix).
    #[serde(rename = "lf-5")]
    LfStage5,
    /// Tier 5: Stage 6 — Fortress (Vertical, Zelos Core + high-speed escape tunnel; 1P/2P mix).
    #[serde(rename = "lf-6")]
    LfStage6,
    /// Tier 6: 2-stage consecutive H↔V gauntlet from Stages 1–5 (power-up carryover; 1P/2P mix).
    #[serde(rename = "lf-gauntlet")]
    LfGauntlet2,
    /// Tier 7: Full 1-life 6-stage Solo 1P clear (Stages 1 → 6 + Escape, Vic Viper).
    #[serde(rename = "lf-full-1p")]
    LfFullSolo,
    /// Tier 8: Full 1-life 6-stage 2P Co-Op clear (Stages 1 → 6 + Escape, Vic Viper + Lord British).
    #[serde(rename = "lf-full-2p")]
    LfFullCoop,
}

impl NesLifeForceCoursePattern {
    pub const CURRICULUM: [Self; 9] = [
        Self::LfStage1,
        Self::LfStage2,
        Self::LfStage3,
        Self::LfStage4,
        Self::LfStage5,
        Self::LfStage6,
        Self::LfGauntlet2,
        Self::LfFullSolo,
        Self::LfFullCoop,
    ];

    pub const ALL: [Self; 9] = Self::CURRICULUM;

    pub const fn tier(self) -> u8 {
        match self {
            Self::LfStage1 => 0,
            Self::LfStage2 => 1,
            Self::LfStage3 => 2,
            Self::LfStage4 => 3,
            Self::LfStage5 => 4,
            Self::LfStage6 => 5,
            Self::LfGauntlet2 => 6,
            Self::LfFullSolo => 7,
            Self::LfFullCoop => 8,
        }
    }

    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 => Some(Self::LfStage1),
            1 => Some(Self::LfStage2),
            2 => Some(Self::LfStage3),
            3 => Some(Self::LfStage4),
            4 => Some(Self::LfStage5),
            5 => Some(Self::LfStage6),
            6 => Some(Self::LfGauntlet2),
            7 => Some(Self::LfFullSolo),
            8 => Some(Self::LfFullCoop),
            _ => None,
        }
    }

    /// 1-based starting stage (`1..=6`) booted for this tier and case seed.
    pub const fn start_stage(self, seed: u64) -> u8 {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let mixed = z ^ (z >> 31);
        match self {
            Self::LfStage1 | Self::LfFullSolo | Self::LfFullCoop => 1,
            Self::LfStage2 => 2,
            Self::LfStage3 => 3,
            Self::LfStage4 => 4,
            Self::LfStage5 => 5,
            Self::LfStage6 => 6,
            Self::LfGauntlet2 => 1 + (mixed % 5) as u8, // 1..=5 so 2-stage chain stays within 1..=6
        }
    }

    /// Whether this case runs 2-player co-op (Vic Viper + Lord British) or
    /// 1-player solo Vic Viper, using an independent SplitMix64 salt so 1P/2P
    /// selection is uncorrelated with gauntlet starting stage selection.
    pub const fn start_two_player(self, seed: u64) -> bool {
        match self {
            Self::LfFullSolo => false,
            Self::LfFullCoop => true,
            Self::LfStage1
            | Self::LfStage2
            | Self::LfStage3
            | Self::LfStage4
            | Self::LfStage5
            | Self::LfStage6
            | Self::LfGauntlet2 => {
                let mut z = seed.wrapping_add(0xd1b5_4a32_d192_ed03);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((z ^ (z >> 31)) & 1) != 0
            }
        }
    }

    pub const fn stages_to_clear(self) -> u8 {
        match self {
            Self::LfStage1
            | Self::LfStage2
            | Self::LfStage3
            | Self::LfStage4
            | Self::LfStage5
            | Self::LfStage6 => 1,
            Self::LfGauntlet2 => 2,
            Self::LfFullSolo | Self::LfFullCoop => 6,
        }
    }

    /// Total visit tick budget at 60 Hz, calibrated from real US NTSC ROM clear
    /// timings (Stage 5 Pharaoh intro + fight ~19.5k ticks; Stage 5–6 gauntlet
    /// ~37.4k ticks) with margin for unassisted play and boss fights.
    pub const fn visit_ticks(self) -> u64 {
        match self {
            Self::LfStage1
            | Self::LfStage2
            | Self::LfStage3
            | Self::LfStage4
            | Self::LfStage5
            | Self::LfStage6 => 24_000, // 6m40s per autoscroll stage + boss
            Self::LfGauntlet2 => 48_000,                    // 13m20s
            Self::LfFullSolo | Self::LfFullCoop => 126_000, // 35m full 6-stage + escape clear
        }
    }

    /// Boss-fight ticks without boss damage before timing out (only ticked while
    /// scroll is locked on an active boss, not during autoscroll or timed wave locks).
    pub const fn boss_stall_ticks(self) -> u64 {
        2_400 // 40 s
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::LfStage1 => "lf-1",
            Self::LfStage2 => "lf-2",
            Self::LfStage3 => "lf-3",
            Self::LfStage4 => "lf-4",
            Self::LfStage5 => "lf-5",
            Self::LfStage6 => "lf-6",
            Self::LfGauntlet2 => "lf-gauntlet",
            Self::LfFullSolo => "lf-full-1p",
            Self::LfFullCoop => "lf-full-2p",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::LfStage1 => "Stage 1 Organic (T0)",
            Self::LfStage2 => "Stage 2 Asteroid (T1)",
            Self::LfStage3 => "Stage 3 Prominence (T2)",
            Self::LfStage4 => "Stage 4 Cell (T3)",
            Self::LfStage5 => "Stage 5 Egyptian (T4)",
            Self::LfStage6 => "Stage 6 Fortress (T5)",
            Self::LfGauntlet2 => "2-Stage H↔V Gauntlet (T6)",
            Self::LfFullSolo => "Full 6-Stage Solo 1P (T7)",
            Self::LfFullCoop => "Full 6-Stage Co-Op 2P (T8)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::LfStage1 => "S1",
            Self::LfStage2 => "S2",
            Self::LfStage3 => "S3",
            Self::LfStage4 => "S4",
            Self::LfStage5 => "S5",
            Self::LfStage6 => "S6",
            Self::LfGauntlet2 => "2-Stg",
            Self::LfFullSolo => "1P",
            Self::LfFullCoop => "2P",
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "lf-1" | "lf_1" | "lf-stage1" | "lf-s1" => Some(Self::LfStage1),
            "lf-2" | "lf_2" | "lf-stage2" | "lf-s2" => Some(Self::LfStage2),
            "lf-3" | "lf_3" | "lf-stage3" | "lf-s3" => Some(Self::LfStage3),
            "lf-4" | "lf_4" | "lf-stage4" | "lf-s4" => Some(Self::LfStage4),
            "lf-5" | "lf_5" | "lf-stage5" | "lf-s5" => Some(Self::LfStage5),
            "lf-6" | "lf_6" | "lf-stage6" | "lf-s6" => Some(Self::LfStage6),
            "lf-gauntlet" | "lf_gauntlet" | "lf-g2" => Some(Self::LfGauntlet2),
            "lf-full-1p" | "lf_full_1p" | "lf-1p" | "lf-solo" => Some(Self::LfFullSolo),
            "lf-full-2p" | "lf_full_2p" | "lf-2p" | "lf-coop" | "lf-full" => Some(Self::LfFullCoop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CoursePattern {
    ClockDuck(ClockDuckCoursePattern),
    ClockCrow(ClockCrowCoursePattern),
    ClockTank(ClockTankCoursePattern),
    Spaceling(SpacelingCoursePattern),
    SpacewarsShip(SpacewarsShipCoursePattern),
    NesFalling(NesFallingCoursePattern),
    NesSmb(NesSmbCoursePattern),
    NesSmbGym(NesSmbGymCoursePattern),
    NesContra(NesContraCoursePattern),
    NesSmb2(NesSmb2CoursePattern),
    NesBubbleBobble(NesBubbleBobbleCoursePattern),
    NesSmb3(NesSmb3CoursePattern),
    NesLifeForce(NesLifeForceCoursePattern),
}

impl Default for CoursePattern {
    fn default() -> Self {
        Self::ClockDuck(ClockDuckCoursePattern::default())
    }
}

impl CoursePattern {
    pub const fn task(self) -> CreatureTask {
        match self {
            Self::ClockDuck(_) => CreatureTask::ClockDuck,
            Self::ClockCrow(_) => CreatureTask::ClockCrow,
            Self::ClockTank(_) => CreatureTask::ClockTank,
            Self::Spaceling(_) => CreatureTask::Spaceling,
            Self::SpacewarsShip(_) => CreatureTask::SpacewarsShip,
            Self::NesFalling(_) => CreatureTask::NesFalling,
            Self::NesSmb(_) => CreatureTask::NesSmb,
            Self::NesSmbGym(_) => CreatureTask::NesSmbGym,
            Self::NesContra(_) => CreatureTask::NesContra,
            Self::NesSmb2(_) => CreatureTask::NesSmb2,
            Self::NesBubbleBobble(_) => CreatureTask::NesBubbleBobble,
            Self::NesSmb3(_) => CreatureTask::NesSmb3,
            Self::NesLifeForce(_) => CreatureTask::NesLifeForce,
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::ClockDuck(p) => p.slug(),
            Self::ClockCrow(p) => p.slug(),
            Self::ClockTank(p) => p.slug(),
            Self::Spaceling(p) => p.slug(),
            Self::SpacewarsShip(p) => p.slug(),
            Self::NesFalling(p) => p.slug(),
            Self::NesSmb(p) => p.slug(),
            Self::NesSmbGym(p) => p.slug(),
            Self::NesContra(p) => p.slug(),
            Self::NesSmb2(p) => p.slug(),
            Self::NesBubbleBobble(p) => p.slug(),
            Self::NesSmb3(p) => p.slug(),
            Self::NesLifeForce(p) => p.slug(),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ClockDuck(p) => p.label(),
            Self::ClockCrow(p) => p.label(),
            Self::ClockTank(p) => p.label(),
            Self::Spaceling(p) => p.label(),
            Self::SpacewarsShip(p) => p.label(),
            Self::NesFalling(p) => p.label(),
            Self::NesSmb(p) => p.label(),
            Self::NesSmbGym(p) => p.label(),
            Self::NesContra(p) => p.label(),
            Self::NesSmb2(p) => p.label(),
            Self::NesBubbleBobble(p) => p.label(),
            Self::NesSmb3(p) => p.label(),
            Self::NesLifeForce(p) => p.label(),
        }
    }

    pub const fn curriculum_tier(self) -> Option<u8> {
        match self {
            Self::ClockDuck(p) => p.tier(),
            Self::ClockCrow(p) => Some(p.tier()),
            Self::ClockTank(p) => Some(p.tier()),
            Self::Spaceling(p) => Some(p.tier()),
            Self::SpacewarsShip(p) => Some(p.tier()),
            Self::NesFalling(p) => Some(p.tier()),
            Self::NesSmb(p) => Some(p.tier()),
            Self::NesSmbGym(p) => Some(p.tier()),
            Self::NesContra(p) => Some(p.tier()),
            Self::NesSmb2(p) => Some(p.tier()),
            Self::NesBubbleBobble(p) => Some(p.tier()),
            Self::NesSmb3(p) => Some(p.tier()),
            Self::NesLifeForce(p) => Some(p.tier()),
        }
    }

    pub const fn is_2d(self) -> bool {
        matches!(self, Self::ClockDuck(p) if p.is_2d())
    }

    pub const fn from_task_tier(task: CreatureTask, tier: u8) -> Option<Self> {
        match task {
            CreatureTask::ClockDuck => match ClockDuckCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::ClockDuck(p)),
                None => None,
            },
            CreatureTask::ClockCrow => match ClockCrowCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::ClockCrow(p)),
                None => None,
            },
            CreatureTask::ClockTank => match ClockTankCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::ClockTank(p)),
                None => None,
            },
            CreatureTask::Spaceling => match SpacelingCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::Spaceling(p)),
                None => None,
            },
            CreatureTask::SpacewarsShip => match SpacewarsShipCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::SpacewarsShip(p)),
                None => None,
            },
            CreatureTask::NesFalling => match NesFallingCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesFalling(p)),
                None => None,
            },
            CreatureTask::NesSmb => match NesSmbCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesSmb(p)),
                None => None,
            },
            CreatureTask::NesSmbGym => match NesSmbGymCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesSmbGym(p)),
                None => None,
            },
            CreatureTask::NesContra => match NesContraCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesContra(p)),
                None => None,
            },
            CreatureTask::NesSmb2 => match NesSmb2CoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesSmb2(p)),
                None => None,
            },
            CreatureTask::NesBubbleBobble => match NesBubbleBobbleCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesBubbleBobble(p)),
                None => None,
            },
            CreatureTask::NesSmb3 => match NesSmb3CoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesSmb3(p)),
                None => None,
            },
            CreatureTask::NesLifeForce => match NesLifeForceCoursePattern::from_tier(tier) {
                Some(p) => Some(Self::NesLifeForce(p)),
                None => None,
            },
        }
    }

    pub fn parse_slug(value: &str) -> Option<Self> {
        SpacewarsShipCoursePattern::parse_slug(value)
            .map(Self::SpacewarsShip)
            .or_else(|| ClockTankCoursePattern::parse_slug(value).map(Self::ClockTank))
            .or_else(|| ClockCrowCoursePattern::parse_slug(value).map(Self::ClockCrow))
            .or_else(|| SpacelingCoursePattern::parse_slug(value).map(Self::Spaceling))
            .or_else(|| NesFallingCoursePattern::parse_slug(value).map(Self::NesFalling))
            .or_else(|| NesSmbGymCoursePattern::parse_slug(value).map(Self::NesSmbGym))
            .or_else(|| NesSmb3CoursePattern::parse_slug(value).map(Self::NesSmb3))
            .or_else(|| NesSmb2CoursePattern::parse_slug(value).map(Self::NesSmb2))
            .or_else(|| NesSmbCoursePattern::parse_slug(value).map(Self::NesSmb))
            .or_else(|| NesContraCoursePattern::parse_slug(value).map(Self::NesContra))
            .or_else(|| NesBubbleBobbleCoursePattern::parse_slug(value).map(Self::NesBubbleBobble))
            .or_else(|| NesLifeForceCoursePattern::parse_slug(value).map(Self::NesLifeForce))
            .or_else(|| ClockDuckCoursePattern::parse_slug(value).map(Self::ClockDuck))
    }

    pub fn parse_for_task(task: CreatureTask, value: &str) -> Option<Self> {
        let lower = value.trim().to_ascii_lowercase();
        if let Some(tier_str) = lower
            .strip_prefix("tier")
            .or_else(|| lower.strip_prefix('t'))
            && let Ok(tier) = tier_str.parse::<u8>()
            && let Some(p) = Self::from_task_tier(task, tier)
        {
            return Some(p);
        }
        match task {
            CreatureTask::ClockDuck => {
                ClockDuckCoursePattern::parse_slug(&lower).map(Self::ClockDuck)
            }
            CreatureTask::ClockCrow => match lower.as_str() {
                "digits" => Some(Self::ClockCrow(ClockCrowCoursePattern::CrowDigits)),
                _ => ClockCrowCoursePattern::parse_slug(&lower).map(Self::ClockCrow),
            },
            CreatureTask::ClockTank => match lower.as_str() {
                "patrol" => Some(Self::ClockTank(ClockTankCoursePattern::TankPatrol)),
                "hills" => Some(Self::ClockTank(ClockTankCoursePattern::TankHills)),
                "cover" => Some(Self::ClockTank(ClockTankCoursePattern::TankCover)),
                "digits" => Some(Self::ClockTank(ClockTankCoursePattern::TankDigits)),
                _ => ClockTankCoursePattern::parse_slug(&lower).map(Self::ClockTank),
            },
            CreatureTask::Spaceling => {
                SpacelingCoursePattern::parse_slug(&lower).map(Self::Spaceling)
            }
            CreatureTask::SpacewarsShip => match lower.as_str() {
                "flight" => Some(Self::SpacewarsShip(SpacewarsShipCoursePattern::ShipFlight)),
                "terrain" => Some(Self::SpacewarsShip(SpacewarsShipCoursePattern::ShipTerrain)),
                _ => SpacewarsShipCoursePattern::parse_slug(&lower).map(Self::SpacewarsShip),
            },
            CreatureTask::NesFalling => {
                NesFallingCoursePattern::parse_slug(&lower).map(Self::NesFalling)
            }
            CreatureTask::NesSmb => NesSmbCoursePattern::parse_slug(&lower).map(Self::NesSmb),
            CreatureTask::NesSmbGym => match lower.as_str() {
                "basics" => Some(Self::NesSmbGym(NesSmbGymCoursePattern::GymBasics)),
                "rooms" => Some(Self::NesSmbGym(NesSmbGymCoursePattern::GymRooms)),
                "scroll" => Some(Self::NesSmbGym(NesSmbGymCoursePattern::GymScroll)),
                "combos" => Some(Self::NesSmbGym(NesSmbGymCoursePattern::GymCombos)),
                "real" | "real-slices" | "slices" => {
                    Some(Self::NesSmbGym(NesSmbGymCoursePattern::GymRealSlices))
                }
                _ => NesSmbGymCoursePattern::parse_slug(&lower).map(Self::NesSmbGym),
            },
            CreatureTask::NesContra => {
                NesContraCoursePattern::parse_slug(&lower).map(Self::NesContra)
            }
            CreatureTask::NesSmb2 => NesSmb2CoursePattern::parse_slug(&lower).map(Self::NesSmb2),
            CreatureTask::NesBubbleBobble => {
                NesBubbleBobbleCoursePattern::parse_slug(&lower).map(Self::NesBubbleBobble)
            }
            CreatureTask::NesSmb3 => NesSmb3CoursePattern::parse_slug(&lower).map(Self::NesSmb3),
            CreatureTask::NesLifeForce => {
                NesLifeForceCoursePattern::parse_slug(&lower).map(Self::NesLifeForce)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckBehavior {
    WarmingUp,
    MeasuringRun,
    Running,
    Turning,
    Exiting,
    Approaching,
    Jumping,
    Landing,
    Blocked,
    Paddling,
    Recovering,
    SeekingSupport,
}

/// Collision recovery is separate from water recovery and ordinary jump plans.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckRecoveryState {
    pub active: bool,
    pub interrupted_jumps: u32,
    pub lost_support: u32,
    pub unstable_support: u32,
    pub wrong_landings: u32,
    pub recoveries: u32,
    pub ticks: u64,
    pub no_target_ticks: u64,
    pub escape_jumps: u32,
    pub target_surface: Option<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckWaterState {
    pub interruptions: u32,
    pub recoveries: u32,
    pub paddling_ticks: u64,
    pub recovering_ticks: u64,
    /// Course-relative safe bank selected for water recovery, not a jump plan.
    pub target_surface: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckPhase {
    Opening,
    Running,
    Exiting,
    Resetting,
}

impl ClockDuckPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Running => "running",
            Self::Exiting => "exiting",
            Self::Resetting => "resetting",
        }
    }
}

/// The visit's clock is independent of any concurrent timed event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckVisitState {
    #[serde(default)]
    pub visit_id: u64,
    pub phase: ClockDuckPhase,
    pub phase_tick: u64,
    pub tick: u64,
    pub submerged_milli: u32,
    /// Screen-relative physical velocity, including drift from water.
    pub velocity_milli: Option<[i32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckPlanState {
    pub source: usize,
    pub target: usize,
    pub takeoff_milli: [i32; 2],
    pub landing_milli: [i32; 2],
    pub flight_ticks: u32,
    pub cruise_speed_milli: u32,
    #[serde(default)]
    pub running_takeoff: bool,
    #[serde(default)]
    pub next_target: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckPlanningState {
    #[serde(default)]
    pub pattern: ClockDuckCoursePattern,
    pub surface_count: usize,
    pub support: Option<usize>,
    pub plan: Option<ClockDuckPlanState>,
    pub confirmed_landings: u32,
    pub undershoots: u32,
    pub overshoots: u32,
    pub wrong_surface_landings: u32,
    pub rejected_plans: u32,
    pub rejection: Option<ClockDuckRejection>,
    pub acceleration_milli: Option<u32>,
    pub generation_attempts: u32,
    pub fallback_course: bool,
    #[serde(default)]
    pub running_jumps: u32,
    #[serde(default)]
    pub flowing_fallbacks: u32,
    #[serde(default)]
    pub moving_landings: u32,
    #[serde(default)]
    pub skipped_platforms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckRejection {
    TooNarrow,
    TooHigh,
    OutOfRange,
    Obstructed,
}

/// Bounded controller diagnostics; measurements come from actual body motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckNavigationState {
    #[serde(default)]
    pub jump_profile: ClockDuckJumpProfile,
    pub course_seed: u64,
    pub behavior: ClockDuckBehavior,
    pub facing_right: bool,
    /// Render-space left/right wall tags, independent of the entrance side.
    pub wall_tags: [u32; 2],
    pub calibrated_jumps: usize,
    pub speed_samples: usize,
    pub jump_height_milli: Option<u32>,
    pub flight_ticks: Option<u32>,
    pub run_speed_milli: Option<u32>,
    pub target_obstacle: Option<usize>,
    pub spawned_ticks: u64,
    pub exit_visible: bool,
    #[serde(default)]
    pub body_radius_milli: u32,
    #[serde(default)]
    pub planning: Option<ClockDuckPlanningState>,
    #[serde(default)]
    pub water: ClockDuckWaterState,
    #[serde(default)]
    pub recovery: ClockDuckRecoveryState,
    #[serde(default)]
    pub ledge: ClockDuckAutoLedgeState,
    #[serde(default)]
    pub flap_detour: ClockDuckFlapDetourState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckFlapDetourPhase {
    #[default]
    Pending,
    Approaching,
    Recovering,
    Perching,
    Returning,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckFlapDetourOutcome {
    NotSelected,
    Unsafe,
    Expired,
    Wet,
    Blocked,
    Interrupted,
    TimedOut,
    Deadline,
    TakenOver,
    Returned,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckFlapDetourState {
    /// Development-only route selection; ordinary visits retain pull-ups.
    #[serde(default)]
    pub direct_landing: bool,
    pub phase: ClockDuckFlapDetourPhase,
    pub attempts: u32,
    pub ticks: u32,
    pub perch_ticks: u32,
    pub clearance_queries: u32,
    pub outcome: Option<ClockDuckFlapDetourOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckAutoLedgeOutcome {
    Climbed,
    Missed,
    Blocked,
    Wet,
    Deadline,
    TimedOut,
    Interrupted,
    TakenOver,
}

/// Automatic decisions are separate from the shared physical ledge state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckAutoLedgeState {
    pub active: bool,
    pub target_body: Option<u64>,
    pub attempts: u32,
    pub completed: u32,
    pub failed: u32,
    pub attempt_ticks: u32,
    pub hang_ticks: u32,
    pub cooldown_ticks: u32,
    pub candidates_checked: u32,
    pub outcome: Option<ClockDuckAutoLedgeOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDuckFlapHold {
    Standing,
    Attachment,
    Obstructed,
}

/// One rigid door flap. A missing body means the panel has closed or retired.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckFlapState {
    pub generation: u64,
    pub body_id: Option<u64>,
    pub requested_open_milli: u32,
    pub open_milli: u32,
    pub hinge_milli: [i32; 2],
    pub angle_milliradians: i32,
    pub velocity_milli: [i32; 2],
    pub angular_velocity_milliradians: i32,
    pub hold: Option<ClockDuckFlapHold>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckLedgePhase {
    #[default]
    Free,
    Reaching,
    Hanging,
    Climbing,
    Dropping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockDuckLedgeReason {
    NoEligibleEdge,
    Obstructed,
    SupportLost,
    Disrupted,
    Released,
    ClimbBlocked,
    CaptureFailed,
    ClimbTimeout,
    /// The duck held on until its grip ran out.
    OutOfGrip,
}

/// One authoritative attachment, fixed-size counters, and per-tick query work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckLedgeState {
    pub phase: ClockDuckLedgePhase,
    pub support_body: Option<u64>,
    pub anchor_milli: Option<[i32; 2]>,
    pub progress_milli: u32,
    pub rearm_required: bool,
    pub cooldown_ticks: u32,
    pub candidates_checked: u32,
    pub clearance_queries: u32,
    pub catches: u32,
    pub climbs: u32,
    pub releases: u32,
    pub reason: Option<ClockDuckLedgeReason>,
}

/// Temporary course/controller telemetry. Position is in thousandths of render
/// world units. The character is absent during opening/resetting; its doors
/// can still be moving in the shared physics world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDuckState {
    #[serde(default)]
    pub visit: Option<ClockDuckVisitState>,
    pub left_to_right: bool,
    pub position_milli: Option<[i32; 2]>,
    pub grounded: bool,
    pub jumps: u32,
    pub cleared_obstacles: usize,
    pub obstacle_count: usize,
    pub entrance_open_milli: u32,
    pub exit_open_milli: u32,
    /// Entrance then exit, independent of screen-side mirroring.
    #[serde(default)]
    pub flaps: [ClockDuckFlapState; 2],
    #[serde(default)]
    pub ledge: ClockDuckLedgeState,
    pub outcome: Option<ClockDuckOutcome>,
    /// Additive diagnostics: old schema-8 payloads may omit this object.
    #[serde(default)]
    pub navigation: Option<ClockDuckNavigationState>,
}

/// A player visit has its own identity/lifetime, independent of timed events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockPlayerDuckState {
    pub session_id: u64,
    /// One-based controller seat; keyboard controls belong to player one.
    pub player: u8,
    pub phase: String,
    pub phase_tick: u64,
    pub move_milli: i16,
    pub jump_held: bool,
    #[serde(default)]
    pub run_held: bool,
    #[serde(default)]
    pub dive_held: bool,
    #[serde(default)]
    pub swim_strokes: u32,
    #[serde(default)]
    pub swim_cooldown_ticks: u32,
    /// Remaining downward-stroke allowance at the fixed 60 Hz simulation rate.
    #[serde(default)]
    pub dive_ticks_left: u32,
    #[serde(default)]
    pub dive_recharging: bool,
    pub facing_right: bool,
    /// Some(opening) for the moving Rain panels, None for a fixed course.
    #[serde(default)]
    pub floor_open_milli: Option<u32>,
    #[serde(default)]
    pub submerged_milli: u32,
    /// Screen-relative physical velocity, including drift from water.
    #[serde(default)]
    pub velocity_milli: Option<[i32; 2]>,
    pub duck: ClockDuckState,
}

/// A player-controlled Joust crow session in Clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockPlayerCrowState {
    pub session_id: u64,
    /// One-based controller seat; keyboard controls belong to player one.
    pub player: u8,
    pub phase: ClockCrowPhase,
    pub phase_tick: u64,
    pub move_x_milli: i16,
    pub flap_y_milli: i16,
    pub flap_held: bool,
    pub peck_held: bool,
    pub facing_right: bool,
    pub grounded: bool,
    /// Normalized flight energy reserve, 0..=1000.
    pub energy_milli: u16,
    pub position_milli: [i32; 2],
    pub velocity_milli: [i32; 2],
    #[serde(default)]
    pub jumps: u32,
    pub flaps: u32,
    pub pecks: u32,
    pub bounces: u32,
    pub stroke_ticks_left: u8,
    pub peck_ticks_left: u8,
    pub midair_peck: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockEventProfile {
    Off,
    #[default]
    Calm,
    Demo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchSettings {
    #[serde(
        default = "default_launch_scenario",
        deserialize_with = "deserialize_launch_scenario"
    )]
    pub scenario: String,
    #[serde(
        default = "default_launch_seed",
        deserialize_with = "deserialize_launch_seed"
    )]
    pub seed: u64,
}

impl Default for LaunchSettings {
    fn default() -> Self {
        Self {
            scenario: "spacewars".into(),
            seed: 0,
        }
    }
}

fn default_launch_scenario() -> String {
    "spacewars".into()
}

const fn default_launch_seed() -> u64 {
    0
}

fn deserialize_launch_scenario<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserializer.deserialize_any(LaunchScenarioVisitor)
}

struct LaunchScenarioVisitor;

impl<'de> Visitor<'de> for LaunchScenarioVisitor {
    type Value = String;

    fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("a scenario name")
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(value.into())
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(value)
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_scenario())
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_scenario())
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_scenario())
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_scenario())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_scenario())
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(default_launch_scenario())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(default_launch_scenario())
    }
}

fn deserialize_launch_seed<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserializer.deserialize_any(LaunchSeedVisitor)
}

struct LaunchSeedVisitor;

impl<'de> Visitor<'de> for LaunchSeedVisitor {
    type Value = u64;

    fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("a non-negative integer seed")
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(value)
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(u64::try_from(value).unwrap_or_else(|_| default_launch_seed()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= u64::MAX as f64 {
            Ok(value as u64)
        } else {
            Ok(default_launch_seed())
        }
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(value
            .trim()
            .parse()
            .unwrap_or_else(|_| default_launch_seed()))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        self.visit_str(value.as_str())
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_seed())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(default_launch_seed())
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(default_launch_seed())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(default_launch_seed())
    }
}

pub const DEFAULT_SPACEWARS_UNIVERSE_RADIUS: u32 = 1200;
pub const MIN_SPACEWARS_UNIVERSE_RADIUS: u32 = 300;
pub const MAX_SPACEWARS_UNIVERSE_RADIUS: u32 = 10_000;
pub const DEFAULT_SPACEWARS_USE_PLANETS: bool = true;
pub const DEFAULT_SPACEWARS_ASTEROIDS_ENABLED: bool = true;
pub const DEFAULT_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC: f32 = 20.0;
pub const MIN_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC: f32 = 0.0;
pub const MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC: f32 = 1000.0;
pub const DEFAULT_SPACEWARS_PLAYER_HEALTH_PERCENT: u32 = 100;
pub const MIN_SPACEWARS_PLAYER_HEALTH_PERCENT: u32 = 1;
pub const MAX_SPACEWARS_PLAYER_HEALTH_PERCENT: u32 = 500;
pub const DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT: f32 = 320.0;
pub const MIN_SPACEWARS_PLAYER_VIEW_HEIGHT: f32 = 15.0;
pub const MAX_SPACEWARS_PLAYER_VIEW_HEIGHT: f32 = 30_000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpacewarsController {
    #[default]
    Human,
    RuleBot,
    PlannerBot,
    DestinationBot,
    ValueBot,
    RecoveryBot,
    /// The recovery bot with its transfer legs flown by the learned flight stack.
    LearnedFlightBot,
    /// Strategic `MissionBot` executive paired with a unified C3 ship brain.
    C3ShipBot,
}
impl SpacewarsController {
    /// Automatic matches fill human seats but retain an explicitly chosen bot.
    pub fn automatic_bot(self) -> Self {
        match self {
            Self::Human => Self::RuleBot,
            bot => bot,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpacewarsMatchMode {
    #[default]
    OneVsOne,
    TwoVsTwo,
    ThreePlayerFfa,
    FourPlayerFfa,
}

impl SpacewarsMatchMode {
    pub const ALL: [Self; 4] = [
        Self::OneVsOne,
        Self::TwoVsTwo,
        Self::ThreePlayerFfa,
        Self::FourPlayerFfa,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::OneVsOne => "1v1",
            Self::TwoVsTwo => "2v2 Teams",
            Self::ThreePlayerFfa => "3P FFA",
            Self::FourPlayerFfa => "4P FFA",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label.trim() {
            "1v1" => Some(Self::OneVsOne),
            "2v2 Teams" => Some(Self::TwoVsTwo),
            "3P FFA" => Some(Self::ThreePlayerFfa),
            "4P FFA" => Some(Self::FourPlayerFfa),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpacewarsSettings {
    #[serde(default = "default_spacewars_universe_radius")]
    pub universe_radius: u32,
    #[serde(default = "default_spacewars_use_planets")]
    pub use_planets: bool,
    #[serde(default = "default_spacewars_asteroids_enabled")]
    pub asteroids_enabled: bool,
    #[serde(default = "default_spacewars_asteroid_probability_per_sec")]
    pub asteroid_probability_per_sec: f32,
    #[serde(default = "default_spacewars_player_health_percent")]
    pub player_health_percent: u32,
    #[serde(default = "default_spacewars_player_view_height")]
    pub player_1_view_height: f32,
    #[serde(default = "default_spacewars_player_view_height")]
    pub player_2_view_height: f32,
    #[serde(default)]
    pub player_1_controller: SpacewarsController,
    #[serde(default)]
    pub player_2_controller: SpacewarsController,
    #[serde(default = "default_spacewars_extra_seat_controller")]
    pub player_3_controller: SpacewarsController,
    #[serde(default = "default_spacewars_extra_seat_controller")]
    pub player_4_controller: SpacewarsController,
    #[serde(default = "default_spacewars_seat_count")]
    pub seat_count: u8,
    /// 1-based side numbers (`1..=4`) for seats 1..=4.
    #[serde(default = "default_spacewars_seat_sides")]
    pub seat_sides: [u8; 4],
    /// Ephemeral view override set by Auto-start so unattended Spacewars bot
    /// matches show a single full-screen bot view instead of split screen.
    #[serde(skip)]
    pub autostart_single_view: bool,
}

impl Default for SpacewarsSettings {
    fn default() -> Self {
        Self {
            universe_radius: DEFAULT_SPACEWARS_UNIVERSE_RADIUS,
            use_planets: DEFAULT_SPACEWARS_USE_PLANETS,
            asteroids_enabled: DEFAULT_SPACEWARS_ASTEROIDS_ENABLED,
            asteroid_probability_per_sec: DEFAULT_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
            player_health_percent: DEFAULT_SPACEWARS_PLAYER_HEALTH_PERCENT,
            player_1_view_height: DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT,
            player_2_view_height: DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT,
            player_1_controller: SpacewarsController::Human,
            player_2_controller: SpacewarsController::Human,
            player_3_controller: default_spacewars_extra_seat_controller(),
            player_4_controller: default_spacewars_extra_seat_controller(),
            seat_count: default_spacewars_seat_count(),
            seat_sides: default_spacewars_seat_sides(),
            autostart_single_view: false,
        }
    }
}

impl SpacewarsSettings {
    pub fn normalized(&self) -> Self {
        let seat_count = self.seat_count.clamp(2, 4);
        let mut seat_sides = self.seat_sides.map(|side| side.clamp(1, 4));
        if seat_count == 2 {
            seat_sides[0] = 1;
            seat_sides[1] = 2;
        } else {
            let active = usize::from(seat_count);
            let first = seat_sides[0];
            if seat_sides[..active].iter().all(|&side| side == first) {
                seat_sides[active - 1] = if first == 1 { 2 } else { 1 };
            }
        }
        Self {
            universe_radius: self
                .universe_radius
                .clamp(MIN_SPACEWARS_UNIVERSE_RADIUS, MAX_SPACEWARS_UNIVERSE_RADIUS),
            use_planets: self.use_planets,
            asteroids_enabled: self.asteroids_enabled,
            asteroid_probability_per_sec: normalize_spacewars_asteroid_probability(
                self.asteroid_probability_per_sec,
            ),
            player_health_percent: self.player_health_percent.clamp(
                MIN_SPACEWARS_PLAYER_HEALTH_PERCENT,
                MAX_SPACEWARS_PLAYER_HEALTH_PERCENT,
            ),
            player_1_view_height: normalize_spacewars_player_view_height(self.player_1_view_height),
            player_2_view_height: normalize_spacewars_player_view_height(self.player_2_view_height),
            player_1_controller: self.player_1_controller,
            player_2_controller: self.player_2_controller,
            player_3_controller: self.player_3_controller,
            player_4_controller: self.player_4_controller,
            seat_count,
            seat_sides,
            autostart_single_view: self.autostart_single_view,
        }
    }

    pub fn active_seat_count(&self) -> usize {
        usize::from(self.seat_count.clamp(2, 4))
    }

    pub fn controller(&self, seat: usize) -> SpacewarsController {
        match seat {
            0 => self.player_1_controller,
            1 => self.player_2_controller,
            2 => self.player_3_controller,
            _ => self.player_4_controller,
        }
    }

    pub fn set_controller(&mut self, seat: usize, controller: SpacewarsController) {
        match seat {
            0 => self.player_1_controller = controller,
            1 => self.player_2_controller = controller,
            2 => self.player_3_controller = controller,
            3 => self.player_4_controller = controller,
            _ => {}
        }
    }

    pub fn side(&self, seat: usize) -> u8 {
        self.seat_sides.get(seat).copied().unwrap_or(1).clamp(1, 4)
    }

    pub fn set_side(&mut self, seat: usize, side: u8) {
        if seat < self.seat_sides.len() {
            self.seat_sides[seat] = side.clamp(1, 4);
        }
    }

    pub fn apply_match_mode(&mut self, mode: SpacewarsMatchMode) {
        match mode {
            SpacewarsMatchMode::OneVsOne => {
                self.seat_count = 2;
                self.seat_sides = [1, 2, 3, 4];
            }
            SpacewarsMatchMode::TwoVsTwo => {
                self.seat_count = 4;
                self.seat_sides = [1, 1, 2, 2];
            }
            SpacewarsMatchMode::ThreePlayerFfa => {
                self.seat_count = 3;
                self.seat_sides = [1, 2, 3, 4];
            }
            SpacewarsMatchMode::FourPlayerFfa => {
                self.seat_count = 4;
                self.seat_sides = [1, 2, 3, 4];
            }
        }
    }

    pub fn match_mode_label(&self) -> &'static str {
        let normalized = self.normalized();
        let active = &normalized.seat_sides[..normalized.active_seat_count()];
        if active.len() == 2 {
            return SpacewarsMatchMode::OneVsOne.label();
        }
        let mut counts = [0u8; 5];
        for &side in active {
            counts[usize::from(side)] += 1;
        }
        let distinct_sides = counts.iter().filter(|&&c| c > 0).count();
        if active.len() == 4 && distinct_sides == 2 && counts.iter().all(|&c| c == 0 || c == 2) {
            return SpacewarsMatchMode::TwoVsTwo.label();
        }
        if distinct_sides == active.len() {
            return if active.len() == 3 {
                SpacewarsMatchMode::ThreePlayerFfa.label()
            } else {
                SpacewarsMatchMode::FourPlayerFfa.label()
            };
        }
        if active.len() == 3 {
            "3P Custom"
        } else {
            "4P Custom"
        }
    }
}

const fn default_spacewars_extra_seat_controller() -> SpacewarsController {
    SpacewarsController::ValueBot
}

const fn default_spacewars_seat_count() -> u8 {
    2
}

const fn default_spacewars_seat_sides() -> [u8; 4] {
    [1, 2, 3, 4]
}

const fn default_spacewars_universe_radius() -> u32 {
    DEFAULT_SPACEWARS_UNIVERSE_RADIUS
}

const fn default_spacewars_use_planets() -> bool {
    DEFAULT_SPACEWARS_USE_PLANETS
}

const fn default_spacewars_asteroids_enabled() -> bool {
    DEFAULT_SPACEWARS_ASTEROIDS_ENABLED
}

const fn default_spacewars_asteroid_probability_per_sec() -> f32 {
    DEFAULT_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC
}

const fn default_spacewars_player_health_percent() -> u32 {
    DEFAULT_SPACEWARS_PLAYER_HEALTH_PERCENT
}

const fn default_spacewars_player_view_height() -> f32 {
    DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT
}

fn normalize_spacewars_asteroid_probability(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(
            MIN_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
            MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
        )
    } else {
        DEFAULT_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC
    }
}

fn normalize_spacewars_player_view_height(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(
            MIN_SPACEWARS_PLAYER_VIEW_HEIGHT,
            MAX_SPACEWARS_PLAYER_VIEW_HEIGHT,
        )
    } else {
        DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT
    }
}

pub const DEFAULT_PIZZA_DESIRED_BALLS: u32 = 24;
/// Experimental ceiling, not a recommended sustained population on a Pi.
pub const MAX_PIZZA_LIVE_BALLS: u32 = 5_000;
pub const DEFAULT_PIZZA_LIVE_BALL_LIMIT: u32 = 500;
pub const MAX_PIZZA_DESIRED_BALLS: u32 = MAX_PIZZA_LIVE_BALLS;
pub const DEFAULT_PIZZA_BALL_SPAWN_RATE: f32 = 0.10;
pub const MIN_PIZZA_BALL_SPAWN_RATE: f32 = 0.01;
pub const MAX_PIZZA_BALL_SPAWN_RATE: f32 = 0.99;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PizzaSettings {
    /// Includes spawned balls, fragments and the held ball.
    pub live_ball_limit: u32,
    #[serde(default = "default_pizza_desired_balls")]
    pub desired_balls: u32,
    #[serde(default = "default_pizza_ball_spawn_rate")]
    pub ball_spawn_rate: f32,
    pub automatic_events: bool,
}

impl Default for PizzaSettings {
    fn default() -> Self {
        Self {
            live_ball_limit: DEFAULT_PIZZA_LIVE_BALL_LIMIT,
            desired_balls: DEFAULT_PIZZA_DESIRED_BALLS,
            ball_spawn_rate: DEFAULT_PIZZA_BALL_SPAWN_RATE,
            automatic_events: true,
        }
    }
}

impl PizzaSettings {
    pub fn normalized(&self) -> Self {
        let live_ball_limit = self.live_ball_limit.clamp(1, MAX_PIZZA_LIVE_BALLS);
        Self {
            live_ball_limit,
            desired_balls: self.desired_balls.min(live_ball_limit),
            ball_spawn_rate: normalize_pizza_ball_spawn_rate(self.ball_spawn_rate),
            automatic_events: self.automatic_events,
        }
    }
}

const fn default_pizza_desired_balls() -> u32 {
    DEFAULT_PIZZA_DESIRED_BALLS
}

const fn default_pizza_ball_spawn_rate() -> f32 {
    DEFAULT_PIZZA_BALL_SPAWN_RATE
}

fn normalize_pizza_ball_spawn_rate(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_PIZZA_BALL_SPAWN_RATE, MAX_PIZZA_BALL_SPAWN_RATE)
    } else {
        DEFAULT_PIZZA_BALL_SPAWN_RATE
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeSettings {
    pub crash_behavior: CrashBehavior,
    pub log_level: String,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            crash_behavior: CrashBehavior::default_for_platform(),
            log_level: "info".into(),
        }
    }
}

/// What happens when the client panics.
///
/// On Pi we want the kiosk process to die and let systemd restart it; on the
/// desktop we want to freeze and show a debug overlay.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum CrashBehavior {
    /// Panic propagates up, process exits, systemd restarts. Pi default.
    Reboot,
    /// Top-level handler catches unwind, shows debug overlay, waits for the
    /// user. Desktop default.
    Freeze,
}

impl CrashBehavior {
    /// Default per target. Pi builds override this via their bundled
    /// `settings.toml`.
    pub const fn default_for_platform() -> Self {
        Self::Freeze
    }
}

impl Default for CrashBehavior {
    fn default() -> Self {
        Self::default_for_platform()
    }
}

#[cfg(test)]
mod spacewars_settings_tests {
    use super::*;

    #[test]
    fn autostart_single_view_is_ephemeral_and_preserved_by_normalize() {
        let mut settings = SpacewarsSettings::default();
        assert!(!settings.autostart_single_view);
        settings.apply_match_mode(SpacewarsMatchMode::FourPlayerFfa);
        settings.autostart_single_view = true;

        let normalized = settings.normalized();
        assert!(normalized.autostart_single_view);
        assert_eq!(normalized.seat_count, 4);

        let encoded = toml::to_string(&normalized).unwrap();
        assert!(!encoded.contains("autostart_single_view"));
        let reloaded: SpacewarsSettings = toml::from_str(&encoded).unwrap();
        assert!(!reloaded.autostart_single_view);
    }

    #[test]
    fn clock_bedtime_schedule_handles_midnight_same_day_unknown_time_and_toml_defaults() {
        let mut bedtime = ClockBedtimeSettings::default();
        assert_eq!(bedtime.mode, ClockBedtimeMode::Off);
        assert_eq!(bedtime.start_minute, 20 * 60);
        assert_eq!(bedtime.end_minute, 7 * 60);
        assert!(bedtime.quiet_nights);
        assert!(!bedtime.is_active(Some((22, 0))));
        assert!(!bedtime.quiet_active(Some((22, 0))));
        assert_eq!(bedtime.summary(ClockTimeFormat::TwentyFourHour), "Off");

        bedtime.mode = ClockBedtimeMode::Dim;
        assert!(!bedtime.is_active(None));
        assert!(!bedtime.is_active(Some((19, 59))));
        assert!(bedtime.is_active(Some((20, 0))));
        assert!(bedtime.is_active(Some((23, 59))));
        assert!(bedtime.is_active(Some((0, 0))));
        assert!(bedtime.is_active(Some((6, 59))));
        assert!(!bedtime.is_active(Some((7, 0))));
        assert!(bedtime.quiet_active(Some((23, 30))));
        assert_eq!(
            bedtime.summary(ClockTimeFormat::TwentyFourHour),
            "Dim · 20:00–07:00"
        );
        assert_eq!(
            bedtime.summary(ClockTimeFormat::TwelveHour),
            "Dim · 8:00 PM–7:00 AM"
        );

        let nap = ClockBedtimeSettings {
            mode: ClockBedtimeMode::ScreenOff,
            start_minute: 13 * 60,
            end_minute: 15 * 60,
            quiet_nights: false,
        };
        assert!(!nap.is_active(Some((12, 59))));
        assert!(nap.is_active(Some((13, 0))));
        assert!(nap.is_active(Some((14, 59))));
        assert!(!nap.is_active(Some((15, 0))));
        assert!(!nap.quiet_active(Some((14, 0))));

        let empty = ClockBedtimeSettings {
            mode: ClockBedtimeMode::ScreenOff,
            start_minute: 20 * 60,
            end_minute: 20 * 60,
            quiet_nights: true,
        };
        assert!(!empty.is_active(Some((20, 0))));

        let bad = ClockBedtimeSettings {
            mode: ClockBedtimeMode::Dim,
            start_minute: 25 * 60,
            end_minute: 9999,
            quiet_nights: true,
        }
        .normalized();
        assert_eq!(bad.start_minute, DEFAULT_CLOCK_BEDTIME_START_MINUTE);
        assert_eq!(bad.end_minute, DEFAULT_CLOCK_BEDTIME_END_MINUTE);

        let from_old_toml: ClockSettings = toml::from_str("show_date = true\n").unwrap();
        assert_eq!(from_old_toml.bedtime, ClockBedtimeSettings::default());
        let encoded = toml::to_string(&ClockSettings {
            bedtime: nap,
            ..ClockSettings::default()
        })
        .unwrap();
        let reloaded: ClockSettings = toml::from_str(&encoded).unwrap();
        assert_eq!(reloaded.bedtime, nap);
    }
}
