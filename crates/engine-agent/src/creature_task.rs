//! Shared creature training task seam decoupling `Trainer`, `remote`,
//! `duck_analysis`, and `engine-client` playback from any single scenario.
//!
//! Adding a new creature training task (e.g. curved planets or grip/hand
//! manipulation) implements one variant here and automatically inherits
//! multi-island evolution, remote heads, live Brain Inspector, and offline
//! lesion/memory analysis.

use crate::{
    evolution::EvolutionError,
    nes_training::{NesEpisode, NesFallingCase, NesSmbCase},
};
use engine_common::{
    ClockDuckCoursePattern, CoursePattern, CreatureTask, NativeVideoFrame, NesFallingCoursePattern,
    NesSmbCoursePattern, RenderFrame, SpacelingCoursePattern, SpacelingPlanetCoursePattern,
    brain_controls::{BodyProfile, CreatureControls},
};
use engine_core::Vec2;
use engine_nes::VideoOutput;
use scenario_clock::duck_training::{DuckCase, DuckDriver, DuckEpisode, DuckProgress};
use scenario_spaceling_lab::{
    planet_training::{SpacelingPlanetCase, SpacelingPlanetEpisode},
    training::{SpacelingCase, SpacelingDriver, SpacelingEpisode, SpacelingProgress},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::c3::{CreatureObservation, PolarSensor};
use std::sync::Arc;

pub const CLOCK_DUCK_RECIPE: &str = crate::duck_recipe::RECIPE;
/// Both v3 tasks recover jump and jetpack energy while walking, including
/// at full speed. This changes when a pilot can launch again.
pub const SPACELING_FLAT_RECIPE: &str = "spaceling_flat_arrival_v3";
pub const SPACELING_PLANET_RECIPE: &str = "spaceling_planet_arrival_v3";
pub const NES_FALLING_RECIPE: &str = "nes_falling_survival_v1";
pub const NES_SMB_RECIPE: &str = "nes_smb_clear_v1";
pub const SHARED_SCORE_ID: &str = "exits_crossings_gaps_gap_reached_progress_ticks_v5";

/// Unified case descriptor across all creature training tasks.
/// Uses `#[serde(untagged)]` because each variant's `pattern` values and fields
/// are disjoint, keeping Clock Duck checkpoints and `:7878` wire payloads
/// byte-for-byte identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CreatureCase {
    ClockDuck(DuckCase),
    SpacelingFlat(SpacelingCase),
    SpacelingPlanet(SpacelingPlanetCase),
    NesFalling(NesFallingCase),
    NesSmb(NesSmbCase),
}

impl From<DuckCase> for CreatureCase {
    fn from(case: DuckCase) -> Self {
        Self::ClockDuck(case)
    }
}

impl From<SpacelingCase> for CreatureCase {
    fn from(case: SpacelingCase) -> Self {
        Self::SpacelingFlat(case)
    }
}

impl From<SpacelingPlanetCase> for CreatureCase {
    fn from(case: SpacelingPlanetCase) -> Self {
        Self::SpacelingPlanet(case)
    }
}

impl From<NesFallingCase> for CreatureCase {
    fn from(case: NesFallingCase) -> Self {
        Self::NesFalling(case)
    }
}

impl From<NesSmbCase> for CreatureCase {
    fn from(case: NesSmbCase) -> Self {
        Self::NesSmb(case)
    }
}

impl CreatureCase {
    pub const fn task(self) -> CreatureTask {
        match self {
            Self::ClockDuck(_) => CreatureTask::ClockDuck,
            Self::SpacelingFlat(_) => CreatureTask::SpacelingFlat,
            Self::SpacelingPlanet(_) => CreatureTask::SpacelingPlanet,
            Self::NesFalling(_) => CreatureTask::NesFalling,
            Self::NesSmb(_) => CreatureTask::NesSmb,
        }
    }

    pub const fn pattern(self) -> CoursePattern {
        match self {
            Self::ClockDuck(c) => CoursePattern::ClockDuck(c.pattern),
            Self::SpacelingFlat(c) => CoursePattern::SpacelingFlat(c.pattern),
            Self::SpacelingPlanet(c) => CoursePattern::SpacelingPlanet(c.pattern),
            Self::NesFalling(c) => CoursePattern::NesFalling(c.pattern),
            Self::NesSmb(c) => CoursePattern::NesSmb(c.pattern),
        }
    }

    pub const fn seed(self) -> u64 {
        match self {
            Self::ClockDuck(c) => c.seed,
            Self::SpacelingFlat(c) => c.seed,
            Self::SpacelingPlanet(c) => c.seed,
            Self::NesFalling(c) => c.seed,
            Self::NesSmb(c) => c.seed,
        }
    }

    pub const fn entrance_right(self) -> bool {
        match self {
            Self::ClockDuck(c) => c.entrance_right,
            Self::SpacelingFlat(c) => c.entrance_right,
            Self::SpacelingPlanet(c) => c.entrance_right,
            Self::NesFalling(c) => c.entrance_right,
            Self::NesSmb(c) => c.entrance_right,
        }
    }

    pub const fn with_entrance_right(self, entrance_right: bool) -> Self {
        match self {
            Self::ClockDuck(c) => Self::ClockDuck(DuckCase {
                entrance_right,
                ..c
            }),
            Self::SpacelingFlat(c) => Self::SpacelingFlat(SpacelingCase {
                entrance_right,
                ..c
            }),
            Self::SpacelingPlanet(c) => Self::SpacelingPlanet(SpacelingPlanetCase {
                entrance_right,
                ..c
            }),
            Self::NesFalling(c) => Self::NesFalling(NesFallingCase {
                entrance_right,
                ..c
            }),
            Self::NesSmb(c) => Self::NesSmb(NesSmbCase {
                entrance_right,
                ..c
            }),
        }
    }

    pub const fn width(self) -> u16 {
        match self {
            Self::ClockDuck(c) => c.width,
            Self::SpacelingFlat(c) => c.width,
            Self::SpacelingPlanet(c) => c.width,
            Self::NesFalling(c) => c.width,
            Self::NesSmb(c) => c.width,
        }
    }

    pub const fn height(self) -> u16 {
        match self {
            Self::ClockDuck(c) => c.height,
            Self::SpacelingFlat(c) => c.height,
            Self::SpacelingPlanet(c) => c.height,
            Self::NesFalling(c) => c.height,
            Self::NesSmb(c) => c.height,
        }
    }

    pub const fn max_visit_ticks(self) -> u64 {
        match self {
            Self::ClockDuck(_) => scenario_clock::duck_training::VISIT_TICKS,
            Self::SpacelingFlat(_) => scenario_spaceling_lab::training::VISIT_TICKS,
            Self::SpacelingPlanet(_) => scenario_spaceling_lab::planet_training::VISIT_TICKS,
            Self::NesFalling(c) => c.visit_ticks(),
            Self::NesSmb(c) => c.visit_ticks(),
        }
    }

    pub const fn max_total_ticks(self) -> u64 {
        match self {
            Self::ClockDuck(_) => scenario_clock::DUCK_TICKS,
            Self::SpacelingFlat(_) => scenario_spaceling_lab::training::VISIT_TICKS,
            Self::SpacelingPlanet(_) => scenario_spaceling_lab::planet_training::VISIT_TICKS,
            Self::NesFalling(c) => c.visit_ticks(),
            Self::NesSmb(c) => c.visit_ticks(),
        }
    }

    pub const fn body_profile(self) -> BodyProfile<'static> {
        self.task().body_profile()
    }

    pub const fn is_duck(self) -> bool {
        matches!(self, Self::ClockDuck(_))
    }

    pub const fn as_duck(self) -> Option<DuckCase> {
        match self {
            Self::ClockDuck(c) => Some(c),
            Self::SpacelingFlat(_)
            | Self::SpacelingPlanet(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_) => None,
        }
    }

    pub fn default_for_task(task: CreatureTask, seed: u64) -> Self {
        match task {
            CreatureTask::ClockDuck => Self::ClockDuck(DuckCase {
                pattern: ClockDuckCoursePattern::Steps,
                ..DuckCase::seeded(seed)
            }),
            CreatureTask::SpacelingFlat => Self::SpacelingFlat(SpacelingCase::seeded(
                seed,
                SpacelingCoursePattern::FlatGaps,
                false,
            )),
            CreatureTask::SpacelingPlanet => Self::SpacelingPlanet(SpacelingPlanetCase::seeded(
                seed,
                SpacelingPlanetCoursePattern::PlanetLoop,
                false,
            )),
            CreatureTask::NesFalling => Self::NesFalling(NesFallingCase::seeded(
                seed,
                NesFallingCoursePattern::FallingSurvive,
                false,
            )),
            CreatureTask::NesSmb => {
                Self::NesSmb(NesSmbCase::seeded(seed, NesSmbCoursePattern::Smb1_1, false))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeDriver {
    External,
    Scripted,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CreatureTickSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub goal: Vec2,
    pub radius: f32,
    pub grounded: bool,
    pub ledge_attached: bool,
    pub wall_jumps: u32,
    pub wall_slide_ticks: u32,
    pub wall_sliding: bool,
}

pub enum CreatureEpisode {
    ClockDuck(Box<DuckEpisode>),
    SpacelingFlat(Box<SpacelingEpisode>),
    SpacelingPlanet(Box<SpacelingPlanetEpisode>),
    NesFalling(Box<NesEpisode>),
    NesSmb(Box<NesEpisode>),
}

impl CreatureEpisode {
    pub fn new(case: CreatureCase, driver: EpisodeDriver) -> Result<Self, String> {
        Self::new_with_video_and_rom(case, driver, VideoOutput::Disabled, None)
    }

    /// Constructs an episode with an explicit immutable SMB cartridge image
    /// when `case` is [`CreatureCase::NesSmb`], avoiding any process-global
    /// ROM lookup.
    pub fn new_with_rom(
        case: CreatureCase,
        driver: EpisodeDriver,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        Self::new_with_video_and_rom(case, driver, VideoOutput::Disabled, smb_rom)
    }

    /// Constructs an episode with PPU framebuffer output enabled for NES tasks,
    /// allowing the Training view to present crisp native NES frames directly.
    pub fn new_for_display(case: CreatureCase, driver: EpisodeDriver) -> Result<Self, String> {
        Self::new_with_video_and_rom(case, driver, VideoOutput::Enabled, None)
    }

    /// Constructs a display episode using an explicit immutable SMB cartridge
    /// image when `case` is [`CreatureCase::NesSmb`].
    pub fn new_for_display_with_rom(
        case: CreatureCase,
        driver: EpisodeDriver,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        Self::new_with_video_and_rom(case, driver, VideoOutput::Enabled, smb_rom)
    }

    fn new_with_video_and_rom(
        case: CreatureCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        match case {
            CreatureCase::ClockDuck(c) => {
                let d = match driver {
                    EpisodeDriver::External => DuckDriver::External,
                    EpisodeDriver::Scripted => DuckDriver::Scripted,
                };
                Ok(Self::ClockDuck(Box::new(
                    DuckEpisode::new(c, d).map_err(str::to_owned)?,
                )))
            }
            CreatureCase::SpacelingFlat(c) => {
                let d = match driver {
                    EpisodeDriver::External => SpacelingDriver::External,
                    EpisodeDriver::Scripted => SpacelingDriver::Scripted,
                };
                Ok(Self::SpacelingFlat(Box::new(
                    SpacelingEpisode::new(c, d).map_err(str::to_owned)?,
                )))
            }
            CreatureCase::SpacelingPlanet(c) => {
                let d = match driver {
                    EpisodeDriver::External => SpacelingDriver::External,
                    EpisodeDriver::Scripted => SpacelingDriver::Scripted,
                };
                Ok(Self::SpacelingPlanet(Box::new(
                    SpacelingPlanetEpisode::new(c, d).map_err(str::to_owned)?,
                )))
            }
            CreatureCase::NesFalling(c) => Ok(Self::NesFalling(Box::new(NesEpisode::new_falling(
                c, driver, video,
            )?))),
            CreatureCase::NesSmb(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_smb_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_smb(c, driver, video)?,
                };
                Ok(Self::NesSmb(Box::new(ep)))
            }
        }
    }

    pub const fn task(&self) -> CreatureTask {
        match self {
            Self::ClockDuck(_) => CreatureTask::ClockDuck,
            Self::SpacelingFlat(_) => CreatureTask::SpacelingFlat,
            Self::SpacelingPlanet(_) => CreatureTask::SpacelingPlanet,
            Self::NesFalling(_) => CreatureTask::NesFalling,
            Self::NesSmb(_) => CreatureTask::NesSmb,
        }
    }

    pub const fn body_profile(&self) -> BodyProfile<'static> {
        self.task().body_profile()
    }

    pub fn progress(&self) -> DuckProgress {
        match self {
            Self::ClockDuck(ep) => ep.progress(),
            Self::SpacelingFlat(ep) => spaceling_progress_to_duck(ep.progress()),
            Self::SpacelingPlanet(ep) => spaceling_progress_to_duck(ep.progress()),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.progress(),
        }
    }

    pub fn controls_active(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.controls_active(),
            Self::SpacelingFlat(ep) => ep.controls_active(),
            Self::SpacelingPlanet(ep) => ep.controls_active(),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.controls_active(),
        }
    }

    /// Secondary contact/posture flag for behavior telemetry and timeline pins:
    /// ledge hang on Clock Duck, knockdown/recovery state on Spaceling,
    /// invulnerability on Falling, or powered-up state on SMB.
    pub fn secondary_posture(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.ledge_attached(),
            Self::SpacelingFlat(ep) => ep.tick_sample().is_some_and(|s| s.knocked_down),
            Self::SpacelingPlanet(ep) => ep.tick_sample().is_some_and(|s| s.knocked_down),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.secondary_posture(),
        }
    }

    pub fn wall_jumps(&self) -> u32 {
        match self {
            Self::ClockDuck(ep) => ep.wall_jumps(),
            Self::SpacelingFlat(_)
            | Self::SpacelingPlanet(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_) => 0,
        }
    }

    pub fn wall_slide_ticks(&self) -> u32 {
        match self {
            Self::ClockDuck(ep) => ep.wall_slide_ticks(),
            Self::SpacelingFlat(_)
            | Self::SpacelingPlanet(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_) => 0,
        }
    }

    pub fn wall_sliding(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.wall_sliding(),
            Self::SpacelingFlat(_)
            | Self::SpacelingPlanet(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_) => false,
        }
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        match self {
            Self::ClockDuck(ep) => ep.shared_sensor(),
            Self::SpacelingFlat(ep) => ep.polar_sensor_shared(),
            Self::SpacelingPlanet(ep) => ep.polar_sensor_shared(),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.shared_sensor(),
        }
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        match self {
            Self::ClockDuck(ep) => ep.observation_into(sensor, out),
            Self::SpacelingFlat(ep) => ep.polar_observation_into(sensor, out),
            Self::SpacelingPlanet(ep) => ep.polar_observation_into(sensor, out),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.observation_into(out),
        }
    }

    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.observation_into(sensor, &mut out)?;
        Ok(out)
    }

    pub fn step(&mut self, controls: CreatureControls) -> DuckProgress {
        match self {
            Self::ClockDuck(ep) => ep.step(controls),
            Self::SpacelingFlat(ep) => spaceling_progress_to_duck(ep.step(controls)),
            Self::SpacelingPlanet(ep) => spaceling_progress_to_duck(ep.step(controls)),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.step(controls),
        }
    }

    /// Advances one simulation tick while skipping video rendering for NES
    /// episodes. Non-NES tasks do not render during `step`, so they delegate
    /// directly to [`Self::step`].
    pub fn step_headless(&mut self, controls: CreatureControls) -> DuckProgress {
        match self {
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.step_headless(controls),
            Self::ClockDuck(_) | Self::SpacelingFlat(_) | Self::SpacelingPlanet(_) => {
                self.step(controls)
            }
        }
    }

    pub fn native_video_frame(&self) -> Option<NativeVideoFrame<'_>> {
        match self {
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.native_video_frame(),
            Self::ClockDuck(_) | Self::SpacelingFlat(_) | Self::SpacelingPlanet(_) => None,
        }
    }

    pub fn render_frame(&self) -> RenderFrame {
        match self {
            Self::ClockDuck(ep) => ep.render(),
            Self::SpacelingFlat(ep) => ep.render_frame(),
            Self::SpacelingPlanet(ep) => ep.render_frame(),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.render_frame(),
        }
    }

    pub fn tick_sample(&self) -> Option<CreatureTickSample> {
        match self {
            Self::ClockDuck(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.ledge_attached,
                wall_jumps: s.wall_jumps,
                wall_slide_ticks: s.wall_slide_ticks,
                wall_sliding: s.wall_sliding,
            }),
            Self::SpacelingFlat(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.knocked_down,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
            }),
            Self::SpacelingPlanet(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.knocked_down,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
            }),
            Self::NesFalling(ep) | Self::NesSmb(ep) => ep.tick_sample(),
        }
    }
}

fn spaceling_progress_to_duck(p: SpacelingProgress) -> DuckProgress {
    DuckProgress {
        tick: p.tick,
        crossings: p.crossings,
        crossing_milli: p.crossing_milli,
        cleared: p.cleared,
        crossing_cleared: p.crossing_cleared,
        gap_reached: p.gap_reached,
        landings: p.landings,
        outcome: p.outcome,
        portal_course: false,
    }
}

pub const fn recipe_id(task: CreatureTask) -> &'static str {
    match task {
        CreatureTask::ClockDuck => CLOCK_DUCK_RECIPE,
        CreatureTask::SpacelingFlat => SPACELING_FLAT_RECIPE,
        CreatureTask::SpacelingPlanet => SPACELING_PLANET_RECIPE,
        CreatureTask::NesFalling => NES_FALLING_RECIPE,
        CreatureTask::NesSmb => NES_SMB_RECIPE,
    }
}

pub const fn score_id(_task: CreatureTask) -> &'static str {
    SHARED_SCORE_ID
}

pub const fn term_names(task: CreatureTask, is_2d: bool) -> [&'static str; 6] {
    match task {
        CreatureTask::ClockDuck if is_2d => [
            "Exits",
            "Waypoints",
            "Hops",
            "Edge reached",
            "Geodesic",
            "Tick score",
        ],
        CreatureTask::ClockDuck => [
            "Exits",
            "Crossings",
            "Gaps",
            "Gap reached",
            "Progress",
            "Tick score",
        ],
        CreatureTask::SpacelingFlat => [
            "Exits",
            "Legs",
            "Segments",
            "Edge reached",
            "Progress",
            "Tick score",
        ],
        CreatureTask::SpacelingPlanet => [
            "Exits",
            "Legs",
            "Ridges",
            "Ridge reached",
            "Arc",
            "Tick score",
        ],
        CreatureTask::NesFalling => [
            "Survived",
            "Stages",
            "Coins",
            "Lives",
            "Stage progress",
            "Ticks alive",
        ],
        CreatureTask::NesSmb => [
            "Clears",
            "Zones",
            "Segments",
            "Midpoint",
            "Distance",
            "Tick score",
        ],
    }
}

// Disjoint seed streams for training, robust check, and held-out qualification.
const TRAINING: u64 = 0;
const ROBUST: u64 = 1;
const QUALIFICATION: u64 = 2;
const GRADUATION_CASE_OFFSET: usize = 1_000_000;

fn case_seed(task: CreatureTask, run: u64, generation: u64, index: usize, set: u64) -> u64 {
    let mut hash = Sha256::new();
    match task {
        // Keep Clock Duck's exact seed domain string bit-for-bit unchanged.
        CreatureTask::ClockDuck => hash.update(b"spacewars.clock_duck_cases.v1\0"),
        CreatureTask::SpacelingFlat => hash.update(b"spacewars.spaceling_flat_cases.v1\0"),
        CreatureTask::SpacelingPlanet => hash.update(b"spacewars.spaceling_planet_cases.v1\0"),
        CreatureTask::NesFalling => hash.update(b"spacewars.nes_falling_cases.v1\0"),
        CreatureTask::NesSmb => hash.update(b"spacewars.nes_smb_cases.v1\0"),
    }
    for term in [run, generation, index as u64, set] {
        hash.update(term.to_le_bytes());
    }
    (u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap()) >> 2) | (set << 62)
}

fn mirrored(case: CreatureCase) -> [CreatureCase; 2] {
    [
        case.with_entrance_right(false),
        case.with_entrance_right(true),
    ]
}

/// Constructs a single seeded course for `pattern` and entrance side.
pub fn seeded_case(seed: u64, pattern: CoursePattern, entrance_right: bool) -> CreatureCase {
    build_case(seed, pattern).with_entrance_right(entrance_right)
}

fn build_case(seed: u64, pattern: CoursePattern) -> CreatureCase {
    match pattern {
        CoursePattern::ClockDuck(p) => {
            let mut case = DuckCase::seeded(seed);
            case.pattern = p;
            CreatureCase::ClockDuck(case)
        }
        CoursePattern::SpacelingFlat(p) => {
            CreatureCase::SpacelingFlat(SpacelingCase::seeded(seed, p, false))
        }
        CoursePattern::SpacelingPlanet(p) => {
            CreatureCase::SpacelingPlanet(SpacelingPlanetCase::seeded(seed, p, false))
        }
        CoursePattern::NesFalling(p) => {
            CreatureCase::NesFalling(NesFallingCase::seeded(seed, p, false))
        }
        CoursePattern::NesSmb(p) => CreatureCase::NesSmb(NesSmbCase::seeded(seed, p, false)),
    }
}

pub fn training_cases(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    mix: &[CoursePattern],
    count: usize,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    courses(task, seed, generation, 0, mix, count, TRAINING)
}

pub fn robust_cases(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    sample: usize,
    mix: &[CoursePattern],
    count: usize,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    courses(task, seed, generation, sample * count, mix, count, ROBUST)
}

fn courses(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    first: usize,
    mix: &[CoursePattern],
    count: usize,
    set: u64,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    let max_patterns = match task {
        CreatureTask::ClockDuck => ClockDuckCoursePattern::ALL.len(),
        CreatureTask::SpacelingFlat => SpacelingCoursePattern::ALL.len(),
        CreatureTask::SpacelingPlanet => SpacelingPlanetCoursePattern::ALL.len(),
        CreatureTask::NesFalling => NesFallingCoursePattern::ALL.len(),
        CreatureTask::NesSmb => NesSmbCoursePattern::ALL.len(),
    };
    if count == 0
        || mix.is_empty()
        || mix.len() > max_patterns
        || mix.iter().any(|p| p.task() != task)
        || mix.iter().enumerate().any(|(i, p)| mix[..i].contains(p))
    {
        return Err(EvolutionError(
            "Choose at least one training case and distinct course patterns for this task".into(),
        ));
    }
    Ok((first..first + count)
        .map(|i| {
            let s = case_seed(task, seed, generation, i, set);
            let pattern = mix[(s % mix.len() as u64) as usize];
            mirrored(build_case(s, pattern))
        })
        .collect())
}

pub fn curriculum_training_cases(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    tier: u8,
    count: usize,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    curriculum_courses(task, seed, generation, 0, tier, count, TRAINING)
}

pub fn curriculum_robust_cases(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    sample: usize,
    tier: u8,
    count: usize,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    curriculum_courses(task, seed, generation, sample * count, tier, count, ROBUST)
}

pub fn curriculum_graduation_cases(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    tier: u8,
    count: usize,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    if count == 0 {
        return Err(EvolutionError("Choose at least one graduation case".into()));
    }
    let max_tier = (task.tier_count() - 1) as u8;
    let tier = tier.min(max_tier);
    let pattern = CoursePattern::from_task_tier(task, tier).expect("clamped curriculum tier");
    Ok((0..count)
        .map(|slot| {
            let s = case_seed(
                task,
                seed,
                generation,
                GRADUATION_CASE_OFFSET + slot,
                ROBUST,
            );
            mirrored(build_case(s, pattern))
        })
        .collect())
}

/// Picks the curriculum tier for `slot` in a `count`-case batch at active `tier`.
/// For `tier >= 2` and `count >= 6`, reserves two stratified review slots —
/// always including `tier - 1` plus an earlier tier from `0..tier - 1` — so
/// harder tiers cannot catastrophically forget preceding skills.
pub(crate) fn curriculum_slot_tier(tier: u8, count: usize, slot: usize, seed: u64) -> u8 {
    let review_slots = if tier == 0 || count < 2 {
        0
    } else if tier >= 2 && count >= 6 {
        (count / 3).max(2).min(count - 2)
    } else {
        (count / 4).max(1).min(count - 1)
    };
    let primary_slots = count - review_slots;
    if slot < primary_slots {
        tier
    } else if slot == primary_slots && review_slots >= 2 {
        tier - 1
    } else if review_slots >= 2 && tier >= 2 {
        (seed % u64::from(tier - 1)) as u8
    } else {
        (seed % u64::from(tier)) as u8
    }
}

fn curriculum_courses(
    task: CreatureTask,
    seed: u64,
    generation: u64,
    first: usize,
    tier: u8,
    count: usize,
    set: u64,
) -> Result<Vec<[CreatureCase; 2]>, EvolutionError> {
    if count == 0 {
        return Err(EvolutionError("Choose at least one training case".into()));
    }
    let max_tier = (task.tier_count() - 1) as u8;
    let tier = tier.min(max_tier);
    Ok((0..count)
        .map(|slot| {
            let s = case_seed(task, seed, generation, first + slot, set);
            let chosen_tier = curriculum_slot_tier(tier, count, slot, s);
            let pattern =
                CoursePattern::from_task_tier(task, chosen_tier).expect("clamped curriculum tier");
            mirrored(build_case(s, pattern))
        })
        .collect())
}

pub fn qualification_cases(
    task: CreatureTask,
    seed: u64,
    count: usize,
    patterns: &[CoursePattern],
) -> Vec<[CreatureCase; 2]> {
    if patterns.is_empty() {
        return Vec::new();
    }
    if task == CreatureTask::ClockDuck
        && patterns
            .iter()
            .all(|p| matches!(p, CoursePattern::ClockDuck(d) if !d.is_2d()))
    {
        let duck_patterns: Vec<ClockDuckCoursePattern> = patterns
            .iter()
            .filter_map(|p| match p {
                CoursePattern::ClockDuck(d) => Some(*d),
                CoursePattern::SpacelingFlat(_)
                | CoursePattern::SpacelingPlanet(_)
                | CoursePattern::NesFalling(_)
                | CoursePattern::NesSmb(_) => None,
            })
            .collect();
        (0..)
            .map(|i| DuckCase::seeded(case_seed(task, seed, 0, i, QUALIFICATION)))
            .filter(|case| duck_patterns.contains(&case.pattern))
            .take(count)
            .map(|c| mirrored(CreatureCase::ClockDuck(c)))
            .collect()
    } else {
        (0..count)
            .map(|i| {
                let s = case_seed(task, seed, 0, i, QUALIFICATION);
                let pattern = patterns[(s % patterns.len() as u64) as usize];
                mirrored(build_case(s, pattern))
            })
            .collect()
    }
}
