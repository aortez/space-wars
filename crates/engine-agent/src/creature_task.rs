//! Shared creature training task seam decoupling `Trainer`, `remote`,
//! `duck_analysis`, and `engine-client` playback from any single scenario.
//!
//! Adding a new creature training task (e.g. curved planets or grip/hand
//! manipulation) implements one variant here and automatically inherits
//! multi-island evolution, remote heads, live Brain Inspector, and offline
//! lesion/memory analysis.

use crate::{
    evolution::EvolutionError,
    nes_training::{
        NesBubbleBobbleCase, NesContraCase, NesEpisode, NesFallingCase, NesLifeForceCase,
        NesSmb2Case, NesSmb3Case, NesSmbCase, NesSmbGymCase, smb,
        smb::sketch_sim::SmbSketchEpisode,
    },
};
use engine_common::{
    ClockCrowCoursePattern, ClockDuckCoursePattern, ClockTankCoursePattern, CoursePattern,
    CreatureTask, NativeVideoFrame, NesBubbleBobbleCoursePattern, NesContraCoursePattern,
    NesFallingCoursePattern, NesLifeForceCoursePattern, NesSmb2CoursePattern, NesSmb3CoursePattern,
    NesSmbCoursePattern, NesSmbGymCoursePattern, RenderFrame, SpacelingCoursePattern,
    SpacewarsShipCoursePattern, ViewerGoalMarker, ViewerGoalOverlay,
    brain_controls::{
        BUBBLE_BOBBLE_PROFILE, BodyProfile, BrainBinding, BubbleBobbleControls, CONTRA_PROFILE,
        CROW_PROFILE, ContraControls, CreatureControls, CrowControls, LIFE_FORCE_PROFILE,
        LifeForceControls, SHIP_PROFILE, SMB2_PROFILE, SMB3_PROFILE, SPACELING_PROFILE,
        ShipControls, Smb2Controls, Smb3Controls, SpacelingControls, TANK_PROFILE, TankControls,
    },
};
use engine_core::Vec2;
use engine_nes::VideoOutput;
use scenario_clock::{
    crow_training::{CrowCase, CrowDriver, CrowEpisode},
    duck_training::{DuckCase, DuckDriver, DuckEpisode, DuckProgress},
    tank_training::{TankCase, TankDriver, TankEpisode, TankOpponentDriver},
};
use scenario_spaceling_lab::training::{
    SpacelingCase, SpacelingDriver, SpacelingEpisode, SpacelingProgress,
};
use scenario_spacewars::surface_sortie::ship_training::{
    ShipCase, ShipDriver, ShipOpponentDriver, ShipProgress, ShipTrainingEpisode,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::c3::{CreatureObservation, PolarSensor};
use std::{collections::BTreeMap, sync::Arc};

pub const CLOCK_DUCK_RECIPE: &str = crate::duck_recipe::RECIPE;
pub const CLOCK_CROW_RECIPE: &str = "clock_crow_joust_v2";
pub const CLOCK_TANK_RECIPE: &str = "clock_tank_duel_v6";
/// Unified flat + rotating-planet Spaceling parkour/survival/grip motor brain.
pub const SPACELING_RECIPE: &str = "spaceling_parkour_v1";
/// Unified 6-output Spacewars Ship flight, landing, and dogfight C3 brain.
pub const SPACEWARS_SHIP_RECIPE: &str = "spacewars_ship_v5";
pub const NES_FALLING_RECIPE: &str = "nes_falling_survival_v1";
pub const NES_SMB_RECIPE: &str = "nes_smb_clear_v3";
pub const NES_SMB_GYM_RECIPE: &str = "nes_smb_gym_v4";
pub const NES_CONTRA_RECIPE: &str = "nes_contra_clear_v1";
pub const NES_SMB2_RECIPE: &str = "nes_smb2_clear_v2";
pub const NES_BUBBLE_BOBBLE_RECIPE: &str = "nes_bubble_bobble_coop_v1";
pub const NES_SMB3_RECIPE: &str = "nes_smb3_clear_v2";
pub const NES_LIFE_FORCE_RECIPE: &str = "nes_life_force_coop_v1";
pub const SHARED_SCORE_ID: &str = "exits_crossings_gaps_gap_reached_progress_ticks_v5";

/// Unified case descriptor across all creature training tasks.
/// Uses `#[serde(untagged)]` because each variant's `pattern` values and fields
/// are disjoint, keeping Clock Duck checkpoints and `:7878` wire payloads
/// byte-for-byte identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CreatureCase {
    ClockDuck(DuckCase),
    ClockCrow(CrowCase),
    ClockTank(TankCase),
    Spaceling(SpacelingCase),
    SpacewarsShip(ShipCase),
    NesFalling(NesFallingCase),
    NesSmb(NesSmbCase),
    NesSmbGym(NesSmbGymCase),
    NesContra(NesContraCase),
    NesSmb2(NesSmb2Case),
    NesBubbleBobble(NesBubbleBobbleCase),
    NesSmb3(NesSmb3Case),
    NesLifeForce(NesLifeForceCase),
}

impl From<DuckCase> for CreatureCase {
    fn from(case: DuckCase) -> Self {
        Self::ClockDuck(case)
    }
}

impl From<CrowCase> for CreatureCase {
    fn from(case: CrowCase) -> Self {
        Self::ClockCrow(case)
    }
}

impl From<TankCase> for CreatureCase {
    fn from(case: TankCase) -> Self {
        Self::ClockTank(case)
    }
}

impl From<SpacelingCase> for CreatureCase {
    fn from(case: SpacelingCase) -> Self {
        Self::Spaceling(case)
    }
}

impl From<ShipCase> for CreatureCase {
    fn from(case: ShipCase) -> Self {
        Self::SpacewarsShip(case)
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

impl From<NesSmbGymCase> for CreatureCase {
    fn from(case: NesSmbGymCase) -> Self {
        Self::NesSmbGym(case)
    }
}

impl From<NesContraCase> for CreatureCase {
    fn from(case: NesContraCase) -> Self {
        Self::NesContra(case)
    }
}

impl From<NesSmb2Case> for CreatureCase {
    fn from(case: NesSmb2Case) -> Self {
        Self::NesSmb2(case)
    }
}

impl From<NesBubbleBobbleCase> for CreatureCase {
    fn from(case: NesBubbleBobbleCase) -> Self {
        Self::NesBubbleBobble(case)
    }
}

impl From<NesSmb3Case> for CreatureCase {
    fn from(case: NesSmb3Case) -> Self {
        Self::NesSmb3(case)
    }
}

impl From<NesLifeForceCase> for CreatureCase {
    fn from(case: NesLifeForceCase) -> Self {
        Self::NesLifeForce(case)
    }
}

impl CreatureCase {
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

    pub const fn pattern(self) -> CoursePattern {
        match self {
            Self::ClockDuck(c) => CoursePattern::ClockDuck(c.pattern),
            Self::ClockCrow(c) => CoursePattern::ClockCrow(c.pattern),
            Self::ClockTank(c) => CoursePattern::ClockTank(c.pattern),
            Self::Spaceling(c) => CoursePattern::Spaceling(c.pattern),
            Self::SpacewarsShip(c) => CoursePattern::SpacewarsShip(c.pattern),
            Self::NesFalling(c) => CoursePattern::NesFalling(c.pattern),
            Self::NesSmb(c) => CoursePattern::NesSmb(c.pattern),
            Self::NesSmbGym(c) => CoursePattern::NesSmbGym(c.pattern),
            Self::NesContra(c) => CoursePattern::NesContra(c.pattern),
            Self::NesSmb2(c) => CoursePattern::NesSmb2(c.pattern),
            Self::NesBubbleBobble(c) => CoursePattern::NesBubbleBobble(c.pattern),
            Self::NesSmb3(c) => CoursePattern::NesSmb3(c.pattern),
            Self::NesLifeForce(c) => CoursePattern::NesLifeForce(c.pattern),
        }
    }

    pub const fn seed(self) -> u64 {
        match self {
            Self::ClockDuck(c) => c.seed,
            Self::ClockCrow(c) => c.seed,
            Self::ClockTank(c) => c.seed,
            Self::Spaceling(c) => c.seed,
            Self::SpacewarsShip(c) => c.seed,
            Self::NesFalling(c) => c.seed,
            Self::NesSmb(c) => c.seed,
            Self::NesSmbGym(c) => c.seed,
            Self::NesContra(c) => c.seed,
            Self::NesSmb2(c) => c.seed,
            Self::NesBubbleBobble(c) => c.seed,
            Self::NesSmb3(c) => c.seed,
            Self::NesLifeForce(c) => c.seed,
        }
    }

    pub const fn entrance_right(self) -> bool {
        match self {
            Self::ClockDuck(c) => c.entrance_right,
            Self::ClockCrow(c) => c.entrance_right,
            Self::ClockTank(c) => c.entrance_right,
            Self::Spaceling(c) => c.entrance_right,
            Self::SpacewarsShip(c) => c.entrance_right,
            Self::NesFalling(c) => c.entrance_right,
            Self::NesSmb(c) => c.entrance_right,
            Self::NesSmbGym(c) => c.entrance_right,
            Self::NesContra(c) => c.entrance_right,
            Self::NesSmb2(c) => c.entrance_right,
            Self::NesBubbleBobble(c) => c.entrance_right,
            Self::NesSmb3(c) => c.entrance_right,
            Self::NesLifeForce(c) => c.entrance_right,
        }
    }

    pub const fn with_entrance_right(self, entrance_right: bool) -> Self {
        match self {
            Self::ClockDuck(c) => Self::ClockDuck(DuckCase {
                entrance_right,
                ..c
            }),
            Self::ClockCrow(c) => Self::ClockCrow(CrowCase {
                entrance_right,
                ..c
            }),
            Self::ClockTank(c) => Self::ClockTank(TankCase {
                entrance_right,
                ..c
            }),
            Self::Spaceling(c) => Self::Spaceling(SpacelingCase {
                entrance_right,
                ..c
            }),
            Self::SpacewarsShip(c) => Self::SpacewarsShip(ShipCase {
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
            Self::NesSmbGym(c) => Self::NesSmbGym(NesSmbGymCase {
                entrance_right,
                ..c
            }),
            Self::NesContra(c) => Self::NesContra(NesContraCase {
                entrance_right,
                ..c
            }),
            Self::NesSmb2(c) => Self::NesSmb2(NesSmb2Case {
                entrance_right,
                ..c
            }),
            Self::NesBubbleBobble(c) => Self::NesBubbleBobble(NesBubbleBobbleCase {
                entrance_right,
                ..c
            }),
            Self::NesSmb3(c) => Self::NesSmb3(NesSmb3Case {
                entrance_right,
                ..c
            }),
            Self::NesLifeForce(c) => Self::NesLifeForce(NesLifeForceCase {
                entrance_right,
                ..c
            }),
        }
    }

    pub const fn width(self) -> u16 {
        match self {
            Self::ClockDuck(c) => c.width,
            Self::ClockCrow(c) => c.width,
            Self::ClockTank(c) => c.width,
            Self::Spaceling(c) => c.width,
            Self::SpacewarsShip(c) => c.width,
            Self::NesFalling(c) => c.width,
            Self::NesSmb(c) => c.width,
            Self::NesSmbGym(c) => c.width,
            Self::NesContra(c) => c.width,
            Self::NesSmb2(c) => c.width,
            Self::NesBubbleBobble(c) => c.width,
            Self::NesSmb3(c) => c.width,
            Self::NesLifeForce(c) => c.width,
        }
    }

    pub const fn height(self) -> u16 {
        match self {
            Self::ClockDuck(c) => c.height,
            Self::ClockCrow(c) => c.height,
            Self::ClockTank(c) => c.height,
            Self::Spaceling(c) => c.height,
            Self::SpacewarsShip(c) => c.height,
            Self::NesFalling(c) => c.height,
            Self::NesSmb(c) => c.height,
            Self::NesSmbGym(c) => c.height,
            Self::NesContra(c) => c.height,
            Self::NesSmb2(c) => c.height,
            Self::NesBubbleBobble(c) => c.height,
            Self::NesSmb3(c) => c.height,
            Self::NesLifeForce(c) => c.height,
        }
    }

    pub const fn max_visit_ticks(self) -> u64 {
        match self {
            Self::ClockDuck(_) => scenario_clock::duck_training::VISIT_TICKS,
            Self::ClockCrow(_) => scenario_clock::crow_training::VISIT_TICKS,
            Self::ClockTank(_) => scenario_clock::tank_training::VISIT_TICKS,
            Self::Spaceling(_) => scenario_spaceling_lab::training::VISIT_TICKS,
            Self::SpacewarsShip(_) => {
                scenario_spacewars::surface_sortie::ship_training::VISIT_TICKS
            }
            Self::NesFalling(c) => c.visit_ticks(),
            Self::NesSmb(c) => c.visit_ticks(),
            Self::NesSmbGym(c) => c.visit_ticks(),
            Self::NesContra(c) => c.visit_ticks(),
            Self::NesSmb2(c) => c.visit_ticks(),
            Self::NesBubbleBobble(c) => c.visit_ticks(),
            Self::NesSmb3(c) => c.visit_ticks(),
            Self::NesLifeForce(c) => c.visit_ticks(),
        }
    }

    pub const fn max_total_ticks(self) -> u64 {
        match self {
            Self::ClockDuck(_) => scenario_clock::DUCK_TICKS,
            Self::ClockCrow(_) => scenario_clock::crow_training::VISIT_TICKS,
            Self::ClockTank(_) => scenario_clock::tank_training::VISIT_TICKS,
            Self::Spaceling(_) => scenario_spaceling_lab::training::VISIT_TICKS,
            Self::SpacewarsShip(_) => {
                scenario_spacewars::surface_sortie::ship_training::VISIT_TICKS
            }
            Self::NesFalling(c) => c.visit_ticks(),
            Self::NesSmb(c) => c.visit_ticks(),
            Self::NesSmbGym(c) => c.visit_ticks(),
            Self::NesContra(c) => c.visit_ticks(),
            Self::NesSmb2(c) => c.visit_ticks(),
            Self::NesBubbleBobble(c) => c.visit_ticks(),
            Self::NesSmb3(c) => c.visit_ticks(),
            Self::NesLifeForce(c) => c.visit_ticks(),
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
            Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_)
            | Self::NesSmbGym(_)
            | Self::NesContra(_)
            | Self::NesSmb2(_)
            | Self::NesBubbleBobble(_)
            | Self::NesSmb3(_)
            | Self::NesLifeForce(_) => None,
        }
    }

    pub fn default_for_task(task: CreatureTask, seed: u64) -> Self {
        match task {
            CreatureTask::ClockDuck => Self::ClockDuck(DuckCase {
                pattern: ClockDuckCoursePattern::Steps,
                ..DuckCase::seeded(seed)
            }),
            CreatureTask::ClockCrow => Self::ClockCrow(CrowCase::seeded(
                seed,
                ClockCrowCoursePattern::CrowFlight,
                false,
            )),
            CreatureTask::ClockTank => Self::ClockTank(TankCase::seeded(
                seed,
                ClockTankCoursePattern::TankPatrol,
                false,
            )),
            CreatureTask::Spaceling => Self::Spaceling(SpacelingCase::seeded(
                seed,
                SpacelingCoursePattern::SpacelingFooting,
                false,
            )),
            CreatureTask::SpacewarsShip => Self::SpacewarsShip(ShipCase::seeded(
                seed,
                SpacewarsShipCoursePattern::ShipFlight,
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
            CreatureTask::NesSmbGym => Self::NesSmbGym(NesSmbGymCase::seeded(
                seed,
                NesSmbGymCoursePattern::GymBasics,
                false,
            )),
            CreatureTask::NesContra => Self::NesContra(NesContraCase::seeded(
                seed,
                NesContraCoursePattern::ContraStage1,
                false,
            )),
            CreatureTask::NesSmb2 => Self::NesSmb2(NesSmb2Case::seeded(
                seed,
                NesSmb2CoursePattern::Smb2_1_1,
                false,
            )),
            CreatureTask::NesBubbleBobble => Self::NesBubbleBobble(NesBubbleBobbleCase::seeded(
                seed,
                NesBubbleBobbleCoursePattern::BbRound1,
                false,
            )),
            CreatureTask::NesSmb3 => Self::NesSmb3(NesSmb3Case::seeded(
                seed,
                NesSmb3CoursePattern::Smb3_1_1,
                false,
            )),
            CreatureTask::NesLifeForce => Self::NesLifeForce(NesLifeForceCase::seeded(
                seed,
                NesLifeForceCoursePattern::LfStage1,
                false,
            )),
        }
    }
}

pub fn binding_for_task(task: CreatureTask) -> BrainBinding {
    match task {
        CreatureTask::ClockCrow => BrainBinding::crow(),
        CreatureTask::ClockTank => BrainBinding::tank(),
        CreatureTask::Spaceling => BrainBinding::spaceling(),
        CreatureTask::SpacewarsShip => BrainBinding::ship(),
        CreatureTask::NesContra => BrainBinding::contra(),
        CreatureTask::NesSmb2 => BrainBinding::smb2(),
        CreatureTask::NesBubbleBobble => BrainBinding::bubble_bobble(),
        CreatureTask::NesSmb3 => BrainBinding::smb3(),
        CreatureTask::NesLifeForce => BrainBinding::life_force(),
        CreatureTask::ClockDuck
        | CreatureTask::NesFalling
        | CreatureTask::NesSmb
        | CreatureTask::NesSmbGym => BrainBinding::creature(),
    }
}

/// Decoded action across creature control profiles (`creature_controls_v1`,
/// `crow_controls_v1`, `tank_controls_v1`, `spaceling_controls_v1`,
/// `ship_controls_v1`, `contra_controls_v1`, `smb2_controls_v1`,
/// `bubble_bobble_controls_v1`, `smb3_controls_v1`, and `life_force_controls_v1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatureAction {
    Creature(CreatureControls),
    Crow(CrowControls),
    Tank(TankControls),
    Spaceling(SpacelingControls),
    Ship(ShipControls),
    Contra(ContraControls),
    Smb2(Smb2Controls),
    BubbleBobble(BubbleBobbleControls),
    Smb3(Smb3Controls),
    LifeForce(LifeForceControls),
}

impl Default for CreatureAction {
    fn default() -> Self {
        Self::Creature(CreatureControls::default())
    }
}

impl CreatureAction {
    pub const fn neutral_for(task: CreatureTask) -> Self {
        match task {
            CreatureTask::ClockCrow => Self::Crow(CrowControls {
                move_x_milli: 0,
                flap_y_milli: 0,
                flap: false,
                peck: false,
            }),
            CreatureTask::ClockTank => Self::Tank(TankControls {
                drive_milli: 0,
                aim_milli: 0,
                power_milli: 0,
                fire: false,
            }),
            CreatureTask::Spaceling => Self::Spaceling(SpacelingControls {
                move_milli: 0,
                jump: false,
                grip: false,
                tool: false,
            }),
            CreatureTask::SpacewarsShip => Self::Ship(ShipControls {
                turn_milli: 0,
                thrust_milli: 0,
                brake_milli: 0,
                wings: false,
                cannon: false,
                laser: false,
            }),
            CreatureTask::NesContra => Self::Contra(ContraControls {
                move_x_milli: 0,
                aim_y_milli: 0,
                jump: false,
                fire: false,
            }),
            CreatureTask::NesSmb2 => Self::Smb2(Smb2Controls {
                move_x_milli: 0,
                move_y_milli: 0,
                jump: false,
                action: false,
            }),
            CreatureTask::NesBubbleBobble => Self::BubbleBobble(BubbleBobbleControls {
                move_x_milli: 0,
                jump: false,
                bubble: false,
            }),
            CreatureTask::NesSmb3 => Self::Smb3(Smb3Controls {
                move_x_milli: 0,
                move_y_milli: 0,
                jump: false,
                action: false,
            }),
            CreatureTask::NesLifeForce => Self::LifeForce(LifeForceControls {
                move_x_milli: 0,
                move_y_milli: 0,
                fire: false,
                power_up: false,
            }),
            CreatureTask::ClockDuck
            | CreatureTask::NesFalling
            | CreatureTask::NesSmb
            | CreatureTask::NesSmbGym => Self::Creature(CreatureControls {
                move_milli: 0,
                jump: false,
                run: false,
                dive: false,
            }),
        }
    }

    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> (Self, bool) {
        if body.profile == CROW_PROFILE {
            let decision = CrowControls::decode(output, body);
            (Self::Crow(decision.controls), decision.invalid)
        } else if body.profile == TANK_PROFILE {
            let decision = TankControls::decode(output, body);
            (Self::Tank(decision.controls), decision.invalid)
        } else if body.profile == SPACELING_PROFILE {
            let decision = SpacelingControls::decode(output, body);
            (Self::Spaceling(decision.controls), decision.invalid)
        } else if body.profile == SHIP_PROFILE {
            let decision = ShipControls::decode(output, body);
            (Self::Ship(decision.controls), decision.invalid)
        } else if body.profile == CONTRA_PROFILE {
            let decision = ContraControls::decode(output, body);
            (Self::Contra(decision.controls), decision.invalid)
        } else if body.profile == SMB2_PROFILE {
            let decision = Smb2Controls::decode(output, body);
            (Self::Smb2(decision.controls), decision.invalid)
        } else if body.profile == BUBBLE_BOBBLE_PROFILE {
            let decision = BubbleBobbleControls::decode(output, body);
            (Self::BubbleBobble(decision.controls), decision.invalid)
        } else if body.profile == SMB3_PROFILE {
            let decision = Smb3Controls::decode(output, body);
            (Self::Smb3(decision.controls), decision.invalid)
        } else if body.profile == LIFE_FORCE_PROFILE {
            let decision = LifeForceControls::decode(output, body);
            (Self::LifeForce(decision.controls), decision.invalid)
        } else {
            let decision = CreatureControls::decode(output, body);
            (Self::Creature(decision.controls), decision.invalid)
        }
    }

    /// Projection into `CreatureControls` for shared behavior telemetry.
    pub const fn as_telemetry_controls(self) -> CreatureControls {
        match self {
            Self::Creature(c) => c,
            Self::Crow(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.flap,
                run: c.flap_y_milli > 250 || c.flap_y_milli < -250,
                dive: c.peck,
            },
            Self::Tank(c) => CreatureControls {
                move_milli: c.drive_milli,
                jump: c.fire,
                run: c.aim_milli > 250 || c.aim_milli < -250,
                dive: c.power_milli > 250 || c.power_milli < -250,
            },
            Self::Spaceling(c) => CreatureControls {
                move_milli: c.move_milli,
                jump: c.jump,
                run: c.grip,
                dive: c.tool,
            },
            Self::Ship(c) => CreatureControls {
                move_milli: c.turn_milli,
                jump: c.thrust_milli > 150,
                run: c.brake_milli > 150 || c.wings,
                dive: c.cannon || c.laser,
            },
            Self::Contra(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.jump,
                run: c.fire,
                dive: c.aim_y_milli > 250 || c.aim_y_milli < -250,
            },
            Self::Smb2(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.jump,
                run: c.action,
                dive: c.move_y_milli < -250,
            },
            Self::BubbleBobble(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.jump,
                run: c.bubble,
                dive: false,
            },
            Self::Smb3(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.jump,
                run: c.action,
                dive: c.move_y_milli < -250,
            },
            Self::LifeForce(c) => CreatureControls {
                move_milli: c.move_x_milli,
                jump: c.fire,
                run: c.power_up,
                dive: c.move_y_milli < -250,
            },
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
    pub blast_knocks: u32,
}

pub enum CreatureEpisode {
    ClockDuck(Box<DuckEpisode>),
    ClockCrow(Box<CrowEpisode>),
    ClockTank(Box<TankEpisode>),
    Spaceling(Box<SpacelingEpisode>),
    SpacewarsShip(Box<ShipTrainingEpisode>),
    NesFalling(Box<NesEpisode>),
    NesSmb(Box<NesEpisode>),
    NesSmbGym(Box<NesEpisode>),
    NesSmbGymSketch(Box<SmbSketchEpisode>),
    NesContra(Box<NesEpisode>),
    NesSmb2(Box<NesEpisode>),
    NesBubbleBobble(Box<NesEpisode>),
    NesSmb3(Box<NesEpisode>),
    NesLifeForce(Box<NesEpisode>),
}

impl CreatureEpisode {
    pub fn new(case: CreatureCase, driver: EpisodeDriver) -> Result<Self, String> {
        Self::new_with_video_rom_and_smb_sim(case, driver, VideoOutput::Disabled, None, false)
    }

    /// Constructs an episode with an explicit immutable SMB cartridge image
    /// when `case` is [`CreatureCase::NesSmb`], avoiding any process-global
    /// ROM lookup.
    pub fn new_with_rom(
        case: CreatureCase,
        driver: EpisodeDriver,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        Self::new_with_video_rom_and_smb_sim(case, driver, VideoOutput::Disabled, smb_rom, false)
    }

    /// Constructs a headless episode, optionally routing verified 1-screen
    /// Small-Mario `NesSmbGym` rooms through `SmbSketchEpisode` when
    /// `use_sketch` is true (transparently falling back to `NesEpisode` for
    /// scrolling, Big-Mario, or non-gym cases).
    pub fn new_with_rom_and_smb_sim(
        case: CreatureCase,
        driver: EpisodeDriver,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
        use_sketch: bool,
    ) -> Result<Self, String> {
        Self::new_with_video_rom_and_smb_sim(
            case,
            driver,
            VideoOutput::Disabled,
            smb_rom,
            use_sketch,
        )
    }

    /// Constructs an episode with PPU framebuffer output enabled for NES tasks,
    /// allowing the Training view to present crisp native NES frames directly.
    pub fn new_for_display(case: CreatureCase, driver: EpisodeDriver) -> Result<Self, String> {
        Self::new_with_video_rom_and_smb_sim(case, driver, VideoOutput::Enabled, None, false)
    }

    /// Constructs a display episode using an explicit immutable SMB cartridge
    /// image when `case` is [`CreatureCase::NesSmb`].
    pub fn new_for_display_with_rom(
        case: CreatureCase,
        driver: EpisodeDriver,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
    ) -> Result<Self, String> {
        Self::new_with_video_rom_and_smb_sim(case, driver, VideoOutput::Enabled, smb_rom, false)
    }

    fn new_with_video_rom_and_smb_sim(
        case: CreatureCase,
        driver: EpisodeDriver,
        video: VideoOutput,
        smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
        use_sketch: bool,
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
            CreatureCase::ClockCrow(c) => {
                let d = match driver {
                    EpisodeDriver::External => CrowDriver::External,
                    EpisodeDriver::Scripted => CrowDriver::Scripted,
                };
                Ok(Self::ClockCrow(Box::new(CrowEpisode::new(c, d)?)))
            }
            CreatureCase::ClockTank(c) => {
                let d = match driver {
                    EpisodeDriver::External => TankDriver::External,
                    EpisodeDriver::Scripted => TankDriver::Scripted,
                };
                Ok(Self::ClockTank(Box::new(TankEpisode::new(c, d)?)))
            }
            CreatureCase::Spaceling(c) => {
                let d = match driver {
                    EpisodeDriver::External => SpacelingDriver::External,
                    EpisodeDriver::Scripted => SpacelingDriver::Scripted,
                };
                Ok(Self::Spaceling(Box::new(
                    SpacelingEpisode::new(c, d).map_err(str::to_owned)?,
                )))
            }
            CreatureCase::SpacewarsShip(c) => {
                let d = match driver {
                    EpisodeDriver::External => ShipDriver::External,
                    EpisodeDriver::Scripted => ShipDriver::Scripted,
                };
                Ok(Self::SpacewarsShip(Box::new(
                    ShipTrainingEpisode::new(c, d).map_err(str::to_owned)?,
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
            CreatureCase::NesSmbGym(c) => {
                if use_sketch
                    && matches!(driver, EpisodeDriver::External)
                    && matches!(video, VideoOutput::Disabled)
                {
                    let img = match smb_rom {
                        Some(img) => img,
                        None => smb::resolve_rom()?,
                    };
                    if let Some(sk) = SmbSketchEpisode::try_new_with_rom(c, Arc::clone(&img))? {
                        return Ok(Self::NesSmbGymSketch(Box::new(sk)));
                    }
                    let ep = NesEpisode::new_smb_gym_with_rom(c, driver, video, img)?;
                    return Ok(Self::NesSmbGym(Box::new(ep)));
                }
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_smb_gym_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_smb_gym(c, driver, video)?,
                };
                Ok(Self::NesSmbGym(Box::new(ep)))
            }
            CreatureCase::NesContra(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_contra_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_contra(c, driver, video)?,
                };
                Ok(Self::NesContra(Box::new(ep)))
            }
            CreatureCase::NesSmb2(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_smb2_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_smb2(c, driver, video)?,
                };
                Ok(Self::NesSmb2(Box::new(ep)))
            }
            CreatureCase::NesBubbleBobble(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_bubble_bobble_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_bubble_bobble(c, driver, video)?,
                };
                Ok(Self::NesBubbleBobble(Box::new(ep)))
            }
            CreatureCase::NesSmb3(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_smb3_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_smb3(c, driver, video)?,
                };
                Ok(Self::NesSmb3(Box::new(ep)))
            }
            CreatureCase::NesLifeForce(c) => {
                let ep = match smb_rom {
                    Some(img) => NesEpisode::new_life_force_with_rom(c, driver, video, img)?,
                    None => NesEpisode::new_life_force(c, driver, video)?,
                };
                Ok(Self::NesLifeForce(Box::new(ep)))
            }
        }
    }

    pub fn new_tank_with_opponent(
        case: TankCase,
        driver: EpisodeDriver,
        opponent: TankOpponentDriver,
    ) -> Result<Self, &'static str> {
        let d = match driver {
            EpisodeDriver::External => TankDriver::External,
            EpisodeDriver::Scripted => TankDriver::Scripted,
        };
        Ok(Self::ClockTank(Box::new(TankEpisode::new_with_opponent(
            case, d, opponent,
        )?)))
    }

    pub fn new_ship_with_opponent(
        case: ShipCase,
        driver: EpisodeDriver,
        opponent: ShipOpponentDriver,
    ) -> Result<Self, &'static str> {
        let d = match driver {
            EpisodeDriver::External => ShipDriver::External,
            EpisodeDriver::Scripted => ShipDriver::Scripted,
        };
        Ok(Self::SpacewarsShip(Box::new(
            ShipTrainingEpisode::new_with_opponent(case, d, opponent)?,
        )))
    }

    pub fn supports_second_seat(&self) -> bool {
        matches!(
            self,
            Self::NesBubbleBobble(ep) | Self::NesLifeForce(ep) if ep.supports_second_seat()
        )
    }

    pub fn detail_label(&self) -> Option<&str> {
        match self {
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.detail_label(),
            Self::NesSmbGymSketch(ep) => ep.detail_label(),
            _ => None,
        }
    }

    pub fn enemy_observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        match self {
            Self::ClockTank(ep) => ep.enemy_observation_into(sensor, out),
            Self::SpacewarsShip(ep) => ep.enemy_observation_into(sensor, out),
            Self::NesBubbleBobble(ep) | Self::NesLifeForce(ep) => ep.partner_observation_into(out),
            _ => Err("enemy/partner observation is only supported for dual-seat episodes"),
        }
    }

    pub fn step_bubble_bobble_pair(
        &mut self,
        p1: BubbleBobbleControls,
        p2: BubbleBobbleControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::NesBubbleBobble(ep) => Ok(ep.step_action_pair(
                CreatureAction::BubbleBobble(p1),
                CreatureAction::BubbleBobble(p2),
            )),
            _ => Err("step_bubble_bobble_pair is only supported for NES Bubble Bobble episodes"),
        }
    }

    pub fn step_headless_bubble_bobble_pair(
        &mut self,
        p1: BubbleBobbleControls,
        p2: BubbleBobbleControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::NesBubbleBobble(ep) => Ok(ep.step_headless_action_pair(
                CreatureAction::BubbleBobble(p1),
                CreatureAction::BubbleBobble(p2),
            )),
            _ => Err(
                "step_headless_bubble_bobble_pair is only supported for NES Bubble Bobble episodes",
            ),
        }
    }

    pub fn step_life_force_pair(
        &mut self,
        p1: LifeForceControls,
        p2: LifeForceControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::NesLifeForce(ep) => {
                Ok(ep
                    .step_action_pair(CreatureAction::LifeForce(p1), CreatureAction::LifeForce(p2)))
            }
            _ => Err("step_life_force_pair is only supported for NES Life Force episodes"),
        }
    }

    pub fn step_headless_life_force_pair(
        &mut self,
        p1: LifeForceControls,
        p2: LifeForceControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::NesLifeForce(ep) => Ok(ep.step_headless_action_pair(
                CreatureAction::LifeForce(p1),
                CreatureAction::LifeForce(p2),
            )),
            _ => Err("step_headless_life_force_pair is only supported for NES Life Force episodes"),
        }
    }

    pub fn step_headless_action_pair(
        &mut self,
        p1: CreatureAction,
        p2: CreatureAction,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::NesBubbleBobble(ep) | Self::NesLifeForce(ep) => {
                Ok(ep.step_headless_action_pair(p1, p2))
            }
            _ => Err("step_headless_action_pair is only supported for 2P co-op NES episodes"),
        }
    }

    pub fn step_tank_pair(
        &mut self,
        own: TankControls,
        enemy: TankControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::ClockTank(ep) => Ok(ep.step_pair(own, enemy)),
            _ => Err("step_tank_pair is only supported for Clock Tank episodes"),
        }
    }

    pub fn step_ship_pair(
        &mut self,
        own: ShipControls,
        enemy: ShipControls,
    ) -> Result<DuckProgress, &'static str> {
        match self {
            Self::SpacewarsShip(ep) => Ok(ship_progress_to_duck(ep.step_pair(own, enemy))),
            _ => Err("step_ship_pair is only supported for Spacewars Ship episodes"),
        }
    }

    pub const fn task(&self) -> CreatureTask {
        match self {
            Self::ClockDuck(_) => CreatureTask::ClockDuck,
            Self::ClockCrow(_) => CreatureTask::ClockCrow,
            Self::ClockTank(_) => CreatureTask::ClockTank,
            Self::Spaceling(_) => CreatureTask::Spaceling,
            Self::SpacewarsShip(_) => CreatureTask::SpacewarsShip,
            Self::NesFalling(_) => CreatureTask::NesFalling,
            Self::NesSmb(_) => CreatureTask::NesSmb,
            Self::NesSmbGym(_) | Self::NesSmbGymSketch(_) => CreatureTask::NesSmbGym,
            Self::NesContra(_) => CreatureTask::NesContra,
            Self::NesSmb2(_) => CreatureTask::NesSmb2,
            Self::NesBubbleBobble(_) => CreatureTask::NesBubbleBobble,
            Self::NesSmb3(_) => CreatureTask::NesSmb3,
            Self::NesLifeForce(_) => CreatureTask::NesLifeForce,
        }
    }

    pub fn is_spaceling_planet(&self) -> bool {
        matches!(self, Self::Spaceling(ep) if ep.is_planet())
    }

    pub const fn body_profile(&self) -> BodyProfile<'static> {
        self.task().body_profile()
    }

    pub fn progress(&self) -> DuckProgress {
        match self {
            Self::ClockDuck(ep) => ep.progress(),
            Self::ClockCrow(ep) => ep.progress(),
            Self::ClockTank(ep) => ep.progress(),
            Self::Spaceling(ep) => spaceling_progress_to_duck(ep.progress()),
            Self::SpacewarsShip(ep) => ship_progress_to_duck(ep.progress()),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.progress(),
            Self::NesSmbGymSketch(ep) => ep.progress(),
        }
    }

    pub fn controls_active(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.controls_active(),
            Self::ClockCrow(ep) => ep.controls_active(),
            Self::ClockTank(ep) => ep.controls_active(),
            Self::Spaceling(ep) => ep.controls_active(),
            Self::SpacewarsShip(ep) => ep.controls_active(),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.controls_active(),
            Self::NesSmbGymSketch(ep) => ep.controls_active(),
        }
    }

    /// Secondary contact/posture flag for behavior telemetry and timeline pins:
    /// ledge hang on Clock Duck, open-wing flight on Clock Crow, reload-ready
    /// on Clock Tank, knockdown on Spaceling, swept wings on Spacewars Ship,
    /// invulnerability on Falling, powered-up state on SMB/SMB3, upgraded weapon
    /// on Contra, holding an item on SMB2, bubble-contact/special-breath on
    /// Bubble Bobble, or upgraded weapon/Options/Force Field on Life Force.
    pub fn secondary_posture(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.ledge_attached(),
            Self::ClockCrow(ep) => ep.wings_open(),
            Self::ClockTank(ep) => ep.tick_sample().is_some_and(|s| s.reload_ready),
            Self::Spaceling(ep) => ep.tick_sample().is_some_and(|s| s.knocked_down),
            Self::SpacewarsShip(ep) => ep.tick_sample().is_some_and(|s| s.wings_swept),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.secondary_posture(),
            Self::NesSmbGymSketch(ep) => ep.secondary_posture(),
        }
    }

    pub fn wall_jumps(&self) -> u32 {
        match self {
            Self::ClockDuck(ep) => ep.wall_jumps(),
            Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_)
            | Self::NesSmbGym(_)
            | Self::NesSmbGymSketch(_)
            | Self::NesContra(_)
            | Self::NesSmb2(_)
            | Self::NesBubbleBobble(_)
            | Self::NesSmb3(_)
            | Self::NesLifeForce(_) => 0,
        }
    }

    pub fn wall_slide_ticks(&self) -> u32 {
        match self {
            Self::ClockDuck(ep) => ep.wall_slide_ticks(),
            Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_)
            | Self::NesSmbGym(_)
            | Self::NesSmbGymSketch(_)
            | Self::NesContra(_)
            | Self::NesSmb2(_)
            | Self::NesBubbleBobble(_)
            | Self::NesSmb3(_)
            | Self::NesLifeForce(_) => 0,
        }
    }

    pub fn wall_sliding(&self) -> bool {
        match self {
            Self::ClockDuck(ep) => ep.wall_sliding(),
            Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_)
            | Self::NesSmbGym(_)
            | Self::NesSmbGymSketch(_)
            | Self::NesContra(_)
            | Self::NesSmb2(_)
            | Self::NesBubbleBobble(_)
            | Self::NesSmb3(_)
            | Self::NesLifeForce(_) => false,
        }
    }

    pub fn blast_knocks(&self) -> u32 {
        match self {
            Self::ClockDuck(ep) => ep.blast_knocks(),
            Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesFalling(_)
            | Self::NesSmb(_)
            | Self::NesSmbGym(_)
            | Self::NesSmbGymSketch(_)
            | Self::NesContra(_)
            | Self::NesSmb2(_)
            | Self::NesBubbleBobble(_)
            | Self::NesSmb3(_)
            | Self::NesLifeForce(_) => 0,
        }
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        match self {
            Self::ClockDuck(ep) => ep.shared_sensor(),
            Self::ClockCrow(ep) => ep.shared_sensor(),
            Self::ClockTank(ep) => ep.shared_sensor(),
            Self::Spaceling(ep) => ep.polar_sensor_shared(),
            Self::SpacewarsShip(ep) => ep.shared_sensor(),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.shared_sensor(),
            Self::NesSmbGymSketch(ep) => ep.shared_sensor(),
        }
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        match self {
            Self::ClockDuck(ep) => ep.observation_into(sensor, out),
            Self::ClockCrow(ep) => ep.observation_into(sensor, out),
            Self::ClockTank(ep) => ep.observation_into(sensor, out),
            Self::Spaceling(ep) => ep.polar_observation_into(sensor, out),
            Self::SpacewarsShip(ep) => ep.observation_into(sensor, out),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.observation_into(out),
            Self::NesSmbGymSketch(ep) => ep.observation_into(out),
        }
    }

    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.observation_into(sensor, &mut out)?;
        Ok(out)
    }

    pub fn step(&mut self, controls: CreatureControls) -> DuckProgress {
        self.step_action(CreatureAction::Creature(controls))
    }

    /// Advances one simulation tick while skipping video rendering for NES
    /// episodes. Non-NES tasks do not render during `step`, so they delegate
    /// directly to [`Self::step`].
    pub fn step_headless(&mut self, controls: CreatureControls) -> DuckProgress {
        self.step_headless_action(CreatureAction::Creature(controls))
    }

    pub fn step_headless_action(&mut self, action: CreatureAction) -> DuckProgress {
        match self {
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.step_headless_action(action),
            Self::NesSmbGymSketch(ep) => ep.step_headless_action(action),
            _ => self.step_action(action),
        }
    }

    pub fn step_action(&mut self, action: CreatureAction) -> DuckProgress {
        match (self, action) {
            (Self::ClockDuck(ep), CreatureAction::Creature(controls)) => ep.step(controls),
            (Self::ClockCrow(ep), CreatureAction::Crow(controls)) => ep.step(controls),
            (Self::ClockTank(ep), CreatureAction::Tank(controls)) => ep.step(controls),
            (Self::Spaceling(ep), CreatureAction::Spaceling(controls)) => {
                spaceling_progress_to_duck(ep.step(controls))
            }
            (Self::SpacewarsShip(ep), CreatureAction::Ship(controls)) => {
                ship_progress_to_duck(ep.step(controls))
            }
            (
                Self::NesFalling(ep) | Self::NesSmb(ep) | Self::NesSmbGym(ep),
                CreatureAction::Creature(controls),
            ) => ep.step(controls),
            (
                Self::NesContra(ep)
                | Self::NesSmb2(ep)
                | Self::NesBubbleBobble(ep)
                | Self::NesSmb3(ep)
                | Self::NesLifeForce(ep),
                action,
            ) => ep.step_action(action),
            (Self::Spaceling(ep), CreatureAction::Creature(controls)) => {
                spaceling_progress_to_duck(ep.step(SpacelingControls {
                    move_milli: controls.move_milli,
                    jump: controls.jump,
                    grip: controls.run,
                    tool: controls.dive,
                }))
            }
            (Self::ClockCrow(ep), CreatureAction::Creature(controls)) => ep.step(CrowControls {
                move_x_milli: controls.move_milli,
                flap_y_milli: 0,
                flap: controls.jump,
                peck: controls.dive,
            }),
            (Self::ClockTank(ep), CreatureAction::Creature(controls)) => ep.step(TankControls {
                drive_milli: controls.move_milli,
                aim_milli: 0,
                power_milli: 0,
                fire: controls.jump,
            }),
            (Self::ClockTank(ep), CreatureAction::Crow(controls)) => ep.step(TankControls {
                drive_milli: controls.move_x_milli,
                aim_milli: controls.flap_y_milli,
                power_milli: 0,
                fire: controls.flap,
            }),
            (Self::ClockCrow(ep), CreatureAction::Tank(controls)) => ep.step(CrowControls {
                move_x_milli: controls.drive_milli,
                flap_y_milli: controls.aim_milli,
                flap: controls.fire,
                peck: false,
            }),
            (Self::SpacewarsShip(ep), other) => {
                let c = other.as_telemetry_controls();
                ship_progress_to_duck(ep.step(ShipControls {
                    turn_milli: c.move_milli,
                    thrust_milli: if c.jump { 1000 } else { 0 },
                    brake_milli: if c.run { 1000 } else { 0 },
                    wings: false,
                    cannon: c.dive,
                    laser: false,
                }))
            }
            (Self::ClockDuck(ep), other) => ep.step(other.as_telemetry_controls()),
            (Self::NesFalling(ep) | Self::NesSmb(ep) | Self::NesSmbGym(ep), other) => {
                ep.step(other.as_telemetry_controls())
            }
            (Self::NesSmbGymSketch(ep), other) => ep.step_headless_action(other),
            (Self::ClockCrow(ep), other) => {
                let c = other.as_telemetry_controls();
                ep.step(CrowControls {
                    move_x_milli: c.move_milli,
                    flap_y_milli: 0,
                    flap: c.jump,
                    peck: c.dive,
                })
            }
            (Self::ClockTank(ep), other) => {
                let c = other.as_telemetry_controls();
                ep.step(TankControls {
                    drive_milli: c.move_milli,
                    aim_milli: 0,
                    power_milli: 0,
                    fire: c.jump,
                })
            }
            (Self::Spaceling(ep), other) => {
                let c = other.as_telemetry_controls();
                spaceling_progress_to_duck(ep.step(SpacelingControls {
                    move_milli: c.move_milli,
                    jump: c.jump,
                    grip: c.run,
                    tool: c.dive,
                }))
            }
        }
    }

    pub fn native_video_frame(&self) -> Option<NativeVideoFrame<'_>> {
        match self {
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.native_video_frame(),
            Self::ClockDuck(_)
            | Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_)
            | Self::NesSmbGymSketch(_) => None,
        }
    }

    pub fn render_frame(&self) -> RenderFrame {
        match self {
            Self::ClockDuck(ep) => ep.render(),
            Self::ClockCrow(ep) => ep.render_frame(),
            Self::ClockTank(ep) => ep.render_frame(),
            Self::Spaceling(ep) => ep.render_frame(),
            Self::SpacewarsShip(ep) => ep.render_frame(),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.render_frame(),
            Self::NesSmbGymSketch(_) => RenderFrame::default(),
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
                blast_knocks: s.blast_knocks,
            }),
            Self::ClockCrow(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.wings_open,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
                blast_knocks: 0,
            }),
            Self::ClockTank(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.move_goal.unwrap_or(s.enemy_position),
                radius: 2.0,
                grounded: s.supported,
                ledge_attached: s.reload_ready,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
                blast_knocks: 0,
            }),
            Self::Spaceling(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.knocked_down,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
                blast_knocks: 0,
            }),
            Self::SpacewarsShip(ep) => ep.tick_sample().map(|s| CreatureTickSample {
                position: s.position,
                velocity: s.velocity,
                goal: s.goal,
                radius: s.radius,
                grounded: s.grounded,
                ledge_attached: s.wings_swept,
                wall_jumps: 0,
                wall_slide_ticks: 0,
                wall_sliding: false,
                blast_knocks: 0,
            }),
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.tick_sample(),
            Self::NesSmbGymSketch(ep) => ep.tick_sample(),
        }
    }

    /// Purely viewer-side goal markers for playback rendering (never called
    /// during headless training or fed into neural observations).
    pub fn viewer_goal_overlay(&self) -> ViewerGoalOverlay {
        let task = self.task();
        if !task.shows_viewer_goal_overlay() {
            return if task.is_nes() {
                ViewerGoalOverlay::empty_native()
            } else {
                ViewerGoalOverlay::empty_world()
            };
        }
        match self {
            Self::NesFalling(ep)
            | Self::NesSmb(ep)
            | Self::NesSmbGym(ep)
            | Self::NesContra(ep)
            | Self::NesSmb2(ep)
            | Self::NesBubbleBobble(ep)
            | Self::NesSmb3(ep)
            | Self::NesLifeForce(ep) => ep.viewer_goal_overlay(),
            Self::NesSmbGymSketch(_) => ViewerGoalOverlay::empty_native(),
            Self::ClockDuck(_)
            | Self::ClockCrow(_)
            | Self::ClockTank(_)
            | Self::Spaceling(_)
            | Self::SpacewarsShip(_) => {
                let mut overlay = ViewerGoalOverlay::empty_world();
                if let Some(sample) = self.tick_sample()
                    && sample.goal.x.is_finite()
                    && sample.goal.y.is_finite()
                {
                    overlay
                        .markers
                        .push(ViewerGoalMarker::active(sample.goal.x, sample.goal.y));
                }
                overlay
            }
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

fn ship_progress_to_duck(p: ShipProgress) -> DuckProgress {
    DuckProgress {
        tick: p.tick,
        crossings: p.crossings,
        crossing_milli: p.crossing_milli,
        cleared: p.cleared,
        crossing_cleared: p.crossing_cleared,
        gap_reached: p.gap_reached,
        landings: p.landings,
        outcome: p.outcome,
        portal_course: true,
    }
}

pub const fn recipe_id(task: CreatureTask) -> &'static str {
    match task {
        CreatureTask::ClockDuck => CLOCK_DUCK_RECIPE,
        CreatureTask::ClockCrow => CLOCK_CROW_RECIPE,
        CreatureTask::ClockTank => CLOCK_TANK_RECIPE,
        CreatureTask::Spaceling => SPACELING_RECIPE,
        CreatureTask::SpacewarsShip => SPACEWARS_SHIP_RECIPE,
        CreatureTask::NesFalling => NES_FALLING_RECIPE,
        CreatureTask::NesSmb => NES_SMB_RECIPE,
        CreatureTask::NesSmbGym => NES_SMB_GYM_RECIPE,
        CreatureTask::NesContra => NES_CONTRA_RECIPE,
        CreatureTask::NesSmb2 => NES_SMB2_RECIPE,
        CreatureTask::NesBubbleBobble => NES_BUBBLE_BOBBLE_RECIPE,
        CreatureTask::NesSmb3 => NES_SMB3_RECIPE,
        CreatureTask::NesLifeForce => NES_LIFE_FORCE_RECIPE,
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
        CreatureTask::ClockCrow => [
            "Visits",
            "Stops",
            "Milestones",
            "Zone reached",
            "Approach",
            "Tick score",
        ],
        CreatureTask::ClockTank => [
            "Successes",
            "Milestones",
            "Hits",
            "Near goal",
            "Progress",
            "Tick score",
        ],
        CreatureTask::Spaceling => [
            "Exits",
            "Legs",
            "Obstacles",
            "Zone reached",
            "Progress",
            "Tick score",
        ],
        CreatureTask::SpacewarsShip => [
            "Success",
            "Milestones",
            "Hits",
            "Zone",
            "Progress",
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
        CreatureTask::NesSmb | CreatureTask::NesSmbGym => [
            "Clears",
            "Zones",
            "Segments",
            "Midpoint",
            "Distance",
            "Tick score",
        ],
        CreatureTask::NesContra => [
            "Clears",
            "Zones",
            "Segments",
            "Midpoint",
            "Advance",
            "Tick score",
        ],
        CreatureTask::NesSmb2 => [
            "Clears",
            "Zones",
            "Segments",
            "Midpoint",
            "Progress",
            "Tick score",
        ],
        CreatureTask::NesBubbleBobble => [
            "Clears",
            "Zones",
            "Milestones",
            "Midpoint",
            "Progress",
            "Tick score",
        ],
        CreatureTask::NesSmb3 => [
            "Clears",
            "Zones",
            "Segments",
            "Midpoint",
            "Progress",
            "Tick score",
        ],
        CreatureTask::NesLifeForce => [
            "Clears",
            "Zones",
            "Milestones",
            "Midpoint",
            "Progress",
            "Tick score",
        ],
    }
}

/// Self-describing scoring contract emitted alongside inspection telemetry so
/// CLI/chat consumers interpret lexicographic terms and tier-specific inactive
/// metrics from the source of truth rather than hardcoding game rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScoringContract {
    pub order: &'static str,
    pub term_priority: [&'static str; 6],
    pub resetting_residual_terms: Vec<&'static str>,
    pub inactive_terms: Vec<&'static str>,
    pub note: &'static str,
    pub tier_focus: String,
}

pub fn scoring_contract(
    task: CreatureTask,
    is_2d: bool,
    case_mix: &[CoursePattern],
) -> ScoringContract {
    let term_priority = term_names(task, is_2d);
    let mix_list = if case_mix.is_empty() {
        "default mix".to_owned()
    } else {
        case_mix
            .iter()
            .map(|p| p.slug())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let (resetting_residual_terms, inactive_terms, note, tier_focus) = match task {
        CreatureTask::SpacewarsShip => {
            use engine_common::SpacewarsShipCoursePattern as P;
            let has_combat = case_mix.iter().any(|p| {
                matches!(
                    p,
                    CoursePattern::SpacewarsShip(P::ShipGunnery | P::ShipDogfight)
                )
            });
            let focus = if case_mix
                .iter()
                .all(|p| matches!(p, CoursePattern::SpacewarsShip(P::ShipFlight)))
                && !case_mix.is_empty()
            {
                "T0 open-space waypoint flight, braking dwell, and hold-fire discipline (no enemies). Term #2 ('Hits' in the shared ship 6-tuple) counts dwell-started episodes (best_settle_ticks > 0), not weapon hits. Milestones (0..=3/ep): approach >= 50%, inside 12m zone, dwell started. Progress is 55% approach (saturating at the 4m arrival ring) + 25% sustained in-zone stabilization (speed & spin damping) + 20% dwell (800/1000 max per episode while dwell == 0). Success requires holding inside the arrival ring below speed and spin limits for full dwell ticks without firing.".to_owned()
            } else if case_mix
                .iter()
                .all(|p| matches!(p, CoursePattern::SpacewarsShip(P::ShipTerrain)))
                && !case_mix.is_empty()
            {
                "T1 planetary terrain navigation and gravity transfers (no enemies). Term #2 ('Hits' in the shared ship 6-tuple) counts dwell-started episodes (best_settle_ticks > 0), not weapon hits. Progress is 55% approach (saturating at the 4.5m arrival ring) + 25% sustained in-zone stabilization (speed & spin damping) + 20% dwell (800/1000 max per episode while dwell == 0).".to_owned()
            } else if case_mix
                .iter()
                .all(|p| matches!(p, CoursePattern::SpacewarsShip(P::ShipLanding)))
                && !case_mix.is_empty()
            {
                "T2 upright low-impact pad landing and tilted lift-off (no enemies). Term #2 ('Hits' in the shared ship 6-tuple) counts pad-settle-started episodes (best_settle_ticks > 0), not weapon hits. Progress is 55% approach + 25% sustained in-zone stabilization (speed, spin, upright attitude, foot contact) + 20% pad settle (800/1000 max per episode while settle == 0).".to_owned()
            } else if case_mix
                .iter()
                .any(|p| matches!(p, CoursePattern::SpacewarsShip(P::ShipDogfight)))
            {
                format!(
                    "Armed 1v1 combat around a destructible planet ({mix_list}); Success = opponent destroyed, Milestones = damage quarters (0..=4/ep), Hits/Zone = episodes with >= 1 weapon hit, Progress = 80% damage + 20% aim/range shaping."
                )
            } else if has_combat {
                format!(
                    "Armed gunnery target destruction ({mix_list}); Success = target destroyed, Milestones = damage quarters (0..=4/ep), Hits/Zone = episodes with >= 1 weapon hit, Progress = 80% damage + 20% aim/range shaping."
                )
            } else {
                format!(
                    "Spacewars ship curriculum ({mix_list}); on navigation tiers (T0-T2) term #2 ('Hits') counts dwell/settle-started episodes, and on combat tiers (T3-T4) it counts weapon-hit episodes."
                )
            };
            (
                vec!["Milestones", "Hits", "Zone", "Progress"],
                Vec::new(),
                "Terms are compared lexicographically left-to-right (Success > Milestones > Hits > Zone > Progress > Tick score). Milestones, Hits, Zone, and Progress track residual progress on non-Success episodes and reset to 0 on episodes that achieve Success. On navigation tiers (T0-T2), 'Hits' counts dwell/settle-started episodes (not weapon hits) and Progress caps at 800/1000 per episode (550 approach + 250 sustained in-zone stabilization) until dwell starts. On curriculum tiers with earlier-tier review slots, once worse-side primary successes reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary successes above the bar before normal lexicographic ordering resumes.",
                focus,
            )
        }
        CreatureTask::ClockTank => (
            vec!["Milestones", "Hits", "Near goal", "Progress"],
            Vec::new(),
            "Success requires both patrol stops without firing or a credited kill in combat. Each patrol leg earns two approach milestones and a third for stopping. Combat milestones count damage quarters. Near goal measures patrol proximity or a near miss. Shell progress starts at launch and excludes blocked or self-damaging rounds. All four residual terms reset on success. Tick score rewards faster completion. On curriculum tiers with earlier-tier review slots, once worse-side primary successes reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary successes above the bar before normal lexicographic ordering resumes.",
            format!(
                "Clock tanks ({mix_list}). Successes count two-stop patrols and credited kills."
            ),
        ),
        CreatureTask::NesFalling => (
            vec!["Stage progress"],
            Vec::new(),
            "Terms are compared lexicographically left-to-right (Survived > Stages > Coins > Lives > Stage progress > Ticks alive). Stage progress resets at each stage boundary. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
            format!("NES Falling survival & stage progression ({mix_list})."),
        ),
        CreatureTask::ClockDuck => (
            vec![term_priority[2], term_priority[3], term_priority[4]],
            Vec::new(),
            "Terms are compared lexicographically left-to-right (term 0 > term 1 > ... > term 5). Lower-order terms measure residual progress within the current higher-order waypoint/crossing and reset when a higher-order milestone increments; a champion with higher Waypoints/Crossings and lower residual Geodesic/Progress strictly outranks a population mean with lower Waypoints/Crossings. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
            format!("Clock duck navigation ({mix_list})."),
        ),
        CreatureTask::ClockCrow => (
            vec!["Milestones", "Zone reached", "Approach"],
            Vec::new(),
            "Terms are compared lexicographically left-to-right (Visits > Stops > Milestones > Zone reached > Approach > Tick score). Lower-order approach terms reset at each Stop/Milestone boundary. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
            format!("Clock crow flight & foraging ({mix_list})."),
        ),
        CreatureTask::Spaceling => (
            vec!["Obstacles", "Zone reached", "Progress"],
            Vec::new(),
            "Terms are compared lexicographically left-to-right (Exits > Legs > Obstacles > Zone reached > Progress > Tick score). Residual progress resets at each Leg/Obstacle boundary. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
            format!("Spaceling locomotion & recovery ({mix_list})."),
        ),
        CreatureTask::NesSmbGym => {
            use engine_common::NesSmbGymCoursePattern as P;
            let purely_bidirectional = !case_mix.is_empty()
                && case_mix
                    .iter()
                    .all(|p| matches!(p, CoursePattern::NesSmbGym(P::GymBasics | P::GymRooms)));
            let purely_scrolling = !case_mix.is_empty()
                && case_mix.iter().all(|p| {
                    matches!(p, CoursePattern::NesSmbGym(P::GymScroll | P::GymRealSlices))
                });
            if purely_bidirectional {
                (
                    vec!["Distance"],
                    vec!["Segments"],
                    "Terms are compared lexicographically left-to-right (Clears > Zones > Segments > Midpoint > Distance > Tick score). Bidirectional 1-screen Gym rooms keep Segments inactive (0) and use Midpoint as a persistent off-spawn liveness milestone (latched once Mario advances >= 2 tiles toward Leg 0's waypoint and reaches >= 12.5% geodesic progress) rather than a resetting sub-leg slice. Distance resets to 0 when a Zone waypoint or room Clear completes. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
                    format!("Bidirectional SMB Gym rooms ({mix_list})."),
                )
            } else if purely_scrolling {
                (
                    vec![term_priority[2], term_priority[3], term_priority[4]],
                    Vec::new(),
                    "Terms are compared lexicographically left-to-right (Clears > Zones > Segments > Midpoint > Distance > Tick score). Distance, Midpoint, and Segments reset to 0 whenever a higher-order Zone checkpoint or stage Clear increments. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
                    format!("Scrolling SMB Gym courses ({mix_list})."),
                )
            } else {
                (
                    vec![term_priority[2], term_priority[3], term_priority[4]],
                    Vec::new(),
                    "Terms are compared lexicographically left-to-right (Clears > Zones > Segments > Midpoint > Distance > Tick score). Scrolling courses use active Segments/Midpoint (resetting at Zone checkpoints or Clears), while bidirectional 1-screen rooms (GymBasics, GymRooms, and T3 overhang switchbacks) keep Segments inactive (0) with a persistent off-spawn liveness Midpoint bit so fractional geodesic Distance never vetoes opposite-door clears. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
                    format!("Mixed SMB Gym curriculum ({mix_list})."),
                )
            }
        }
        CreatureTask::NesSmb
        | CreatureTask::NesContra
        | CreatureTask::NesSmb2
        | CreatureTask::NesBubbleBobble
        | CreatureTask::NesSmb3
        | CreatureTask::NesLifeForce => (
            vec![term_priority[2], term_priority[3], term_priority[4]],
            Vec::new(),
            "Terms are compared lexicographically left-to-right (Clears > Zones > Segments/Milestones > Midpoint > Distance/Progress > Tick score). Distance/Progress and Segments reset to 0 whenever a higher-order Zone checkpoint or stage Clear increments; therefore a champion with higher Zones and smaller residual Distance strictly outranks a population mean with fewer Zones and larger Distance. On curriculum tiers with earlier-tier review slots, once worse-side primary clears reach the 75% graduation bar, review retention up to 50% ranks ahead of extra primary clears above the bar before normal lexicographic ordering resumes.",
            format!("NES stage progression on {mix_list}."),
        ),
    };

    ScoringContract {
        order: "lexicographic",
        term_priority,
        resetting_residual_terms,
        inactive_terms,
        note,
        tier_focus,
    }
}

/// Projects shared checkpoint `GenerationBehavior` slots into task-authentic
/// metric names matching `CreatureAction::as_telemetry_controls` and
/// `CreatureEpisode::secondary_posture`, omitting slots that are structurally
/// inapplicable for `task` so Clock Duck field names never leak onto ships,
/// tanks, crows, spacelings, or NES runs.
pub fn labeled_behavior(
    task: CreatureTask,
    b: crate::trainer::GenerationBehavior,
) -> BTreeMap<String, f64> {
    let r = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0;
    let mut m = BTreeMap::new();
    match task {
        CreatureTask::ClockDuck => {
            m.insert("run_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("dive_fraction".into(), r(b.dive_fraction));
            m.insert("ledge_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("fall_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("left_exit_fraction".into(), r(b.left_exit_fraction));
            m.insert("right_exit_fraction".into(), r(b.right_exit_fraction));
            m.insert("wall_jumps_per_visit".into(), r(b.wall_jumps_per_visit));
            m.insert("wall_slide_fraction".into(), r(b.wall_slide_fraction));
            m.insert("blast_knocks_per_visit".into(), r(b.blast_knocks_per_visit));
        }
        CreatureTask::SpacewarsShip => {
            m.insert("thrust_fraction".into(), r(b.jump_fraction));
            m.insert("thrust_pulse_hz".into(), r(b.jump_press_hz));
            m.insert("brake_or_wings_fraction".into(), r(b.run_fraction));
            m.insert("weapon_fire_fraction".into(), r(b.dive_fraction));
            m.insert("wings_swept_fraction".into(), r(b.ledge_fraction));
            m.insert("in_flight_fraction".into(), r(b.airborne_fraction));
            m.insert("crash_fraction".into(), r(b.fall_fraction));
            m.insert("mirror_a_success_fraction".into(), r(b.left_exit_fraction));
            m.insert("mirror_b_success_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::ClockTank => {
            m.insert("aim_input_fraction".into(), r(b.run_fraction));
            m.insert("fire_held_fraction".into(), r(b.jump_fraction));
            m.insert("fire_press_hz".into(), r(b.jump_press_hz));
            m.insert("power_input_fraction".into(), r(b.dive_fraction));
            m.insert("reload_ready_fraction".into(), r(b.ledge_fraction));
            m.insert("unsupported_fraction".into(), r(b.airborne_fraction));
            m.insert("destroyed_fraction".into(), r(b.fall_fraction));
            m.insert("drive_toward_goal_fraction".into(), r(b.goal_push_fraction));
            m.insert("left_success_fraction".into(), r(b.left_exit_fraction));
            m.insert("right_success_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::ClockCrow => {
            m.insert("vertical_flap_input_fraction".into(), r(b.run_fraction));
            m.insert("flap_held_fraction".into(), r(b.jump_fraction));
            m.insert("flap_press_hz".into(), r(b.jump_press_hz));
            m.insert("takeoff_flap_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("peck_fraction".into(), r(b.dive_fraction));
            m.insert("wings_open_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("failure_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("left_visit_fraction".into(), r(b.left_exit_fraction));
            m.insert("right_visit_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::Spaceling => {
            m.insert("grip_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("tool_fraction".into(), r(b.dive_fraction));
            m.insert("knocked_down_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("fall_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("left_exit_fraction".into(), r(b.left_exit_fraction));
            m.insert("right_exit_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesFalling => {
            m.insert("run_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("dive_fraction".into(), r(b.dive_fraction));
            m.insert("invulnerable_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_survive_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_survive_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesSmb => {
            m.insert("run_b_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("jumps_per_visit".into(), r(b.jumps_per_visit));
            m.insert("jumps_per_clear".into(), r(b.jumps_per_clear));
            m.insert("left_move_fraction".into(), r(b.left_move_fraction));
            m.insert("crouch_down_fraction".into(), r(b.dive_fraction));
            m.insert("powered_up_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesSmbGym => {
            m.insert("run_b_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("jumps_per_visit".into(), r(b.jumps_per_visit));
            m.insert("jumps_per_clear".into(), r(b.jumps_per_clear));
            m.insert("left_move_fraction".into(), r(b.left_move_fraction));
            m.insert("crouch_down_fraction".into(), r(b.dive_fraction));
            m.insert("powered_up_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("side_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("side_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesContra => {
            m.insert("fire_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("vertical_aim_fraction".into(), r(b.dive_fraction));
            m.insert("upgraded_weapon_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesSmb2 => {
            m.insert("action_b_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("crouch_charge_fraction".into(), r(b.dive_fraction));
            m.insert("carrying_item_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesBubbleBobble => {
            m.insert("bubble_fire_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("bubble_special_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesSmb3 => {
            m.insert("action_b_fraction".into(), r(b.run_fraction));
            m.insert("jump_fraction".into(), r(b.jump_fraction));
            m.insert("jump_press_hz".into(), r(b.jump_press_hz));
            m.insert("grounded_jump_fraction".into(), r(b.grounded_jump_fraction));
            m.insert("crouch_down_fraction".into(), r(b.dive_fraction));
            m.insert("powered_up_fraction".into(), r(b.ledge_fraction));
            m.insert("airborne_fraction".into(), r(b.airborne_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
        CreatureTask::NesLifeForce => {
            m.insert("power_up_fraction".into(), r(b.run_fraction));
            m.insert("fire_fraction".into(), r(b.jump_fraction));
            m.insert("fire_press_hz".into(), r(b.jump_press_hz));
            m.insert("move_down_fraction".into(), r(b.dive_fraction));
            m.insert("upgraded_fraction".into(), r(b.ledge_fraction));
            m.insert("death_fraction".into(), r(b.fall_fraction));
            m.insert("goal_push_fraction".into(), r(b.goal_push_fraction));
            m.insert("phase_a_clear_fraction".into(), r(b.left_exit_fraction));
            m.insert("phase_b_clear_fraction".into(), r(b.right_exit_fraction));
        }
    }
    m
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
        CreatureTask::ClockCrow => hash.update(b"spacewars.clock_crow_cases.v1\0"),
        CreatureTask::ClockTank => hash.update(b"spacewars.clock_tank_cases.v2\0"),
        CreatureTask::Spaceling => hash.update(b"spacewars.spaceling_cases.v2\0"),
        CreatureTask::SpacewarsShip => hash.update(b"spacewars.spacewars_ship_cases.v1\0"),
        CreatureTask::NesFalling => hash.update(b"spacewars.nes_falling_cases.v1\0"),
        CreatureTask::NesSmb => hash.update(b"spacewars.nes_smb_cases.v1\0"),
        CreatureTask::NesSmbGym => hash.update(b"spacewars.nes_smb_gym_cases.v3\0"),
        CreatureTask::NesContra => hash.update(b"spacewars.nes_contra_cases.v1\0"),
        CreatureTask::NesSmb2 => hash.update(b"spacewars.nes_smb2_cases.v1\0"),
        CreatureTask::NesBubbleBobble => hash.update(b"spacewars.nes_bubble_bobble_cases.v1\0"),
        CreatureTask::NesSmb3 => hash.update(b"spacewars.nes_smb3_cases.v1\0"),
        CreatureTask::NesLifeForce => hash.update(b"spacewars.nes_life_force_cases.v1\0"),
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
        CoursePattern::ClockCrow(p) => CreatureCase::ClockCrow(CrowCase::seeded(seed, p, false)),
        CoursePattern::ClockTank(p) => CreatureCase::ClockTank(TankCase::seeded(seed, p, false)),
        CoursePattern::Spaceling(p) => {
            CreatureCase::Spaceling(SpacelingCase::seeded(seed, p, false))
        }
        CoursePattern::SpacewarsShip(p) => {
            CreatureCase::SpacewarsShip(ShipCase::seeded(seed, p, false))
        }
        CoursePattern::NesFalling(p) => {
            CreatureCase::NesFalling(NesFallingCase::seeded(seed, p, false))
        }
        CoursePattern::NesSmb(p) => CreatureCase::NesSmb(NesSmbCase::seeded(seed, p, false)),
        CoursePattern::NesSmbGym(p) => {
            CreatureCase::NesSmbGym(NesSmbGymCase::seeded(seed, p, false))
        }
        CoursePattern::NesContra(p) => {
            CreatureCase::NesContra(NesContraCase::seeded(seed, p, false))
        }
        CoursePattern::NesSmb2(p) => CreatureCase::NesSmb2(NesSmb2Case::seeded(seed, p, false)),
        CoursePattern::NesBubbleBobble(p) => {
            CreatureCase::NesBubbleBobble(NesBubbleBobbleCase::seeded(seed, p, false))
        }
        CoursePattern::NesSmb3(p) => CreatureCase::NesSmb3(NesSmb3Case::seeded(seed, p, false)),
        CoursePattern::NesLifeForce(p) => {
            CreatureCase::NesLifeForce(NesLifeForceCase::seeded(seed, p, false))
        }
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

/// Balances parity-split `SpacewarsShip` sub-tasks (T0 stationary/moving,
/// T2 touchdown/lift-off, T3 hover/weave) across every multi-slot batch, plus
/// T2's grounded-pad vs. tilted lift-off subtype on bit 1, while preserving
/// the upper domain bits (`62..63`) and SHA-256 entropy in bits `2..61`.
///
/// Singleton batches (`count <= 1`) use independent phase bits (`phase & 1`
/// for parity, `(phase >> 1) & 1` for lift-off subtype) so 4 consecutive
/// phases visit `[even, odd+grounded, even, odd+tilted]`.
fn balance_ship_seed(seed: u64, slot: usize, count: usize, phase: u64) -> u64 {
    let parity = if count <= 1 {
        phase & 1
    } else {
        (slot as u64) & 1
    };
    if parity == 1 {
        let subtype = if count <= 1 {
            (phase >> 1) & 1
        } else {
            let odd_count = count / 2;
            if odd_count <= 1 {
                phase & 1
            } else {
                ((slot / 2) as u64) & 1
            }
        };
        (seed & !3) | 1 | (subtype << 1)
    } else {
        (seed & !1) | parity
    }
}

/// Balances `SpacewarsShip` parity and lift-off subtype independently within
/// each chosen ship pattern in `entries`, preventing fixed review or mixed
/// pattern slots from pinning any pattern to one parity.
fn balance_ship_batch(entries: &mut [(u64, CoursePattern)], phase: u64) {
    let mut counts = [0usize; SpacewarsShipCoursePattern::ALL.len()];
    for &(_, pattern) in entries.iter() {
        if let CoursePattern::SpacewarsShip(p) = pattern {
            counts[usize::from(p.tier())] += 1;
        }
    }
    let mut seen = [0usize; SpacewarsShipCoursePattern::ALL.len()];
    for (seed, pattern) in entries.iter_mut() {
        if let CoursePattern::SpacewarsShip(p) = *pattern {
            let idx = usize::from(p.tier());
            let slot = seen[idx];
            seen[idx] += 1;
            *seed = balance_ship_seed(*seed, slot, counts[idx], phase);
        }
    }
}

/// Rotate the opening variant, including singleton reviews, independently
/// within each tank tier. Never change the two seed-domain bits.
///
/// For `TankRange` (T1), rotate across all four `(range, fire_delay)` cells of
/// the 2×2 (`bit 10` = short/long range, `bit 11` = immediate/delayed fire) so
/// every 5-pair T1 generation covers all four combinations plus a rotating 5th
/// pair, every 8-pair T1 exam covers 2/2/2/2, T2 range reviews cycle cleanly
/// through all four combinations, and T3+ range reviews sample across all four
/// cells when selected.
fn balance_tank_seed(seed: u64, pattern: ClockTankCoursePattern, slot: usize, phase: u64) -> u64 {
    let bit = TankCase::variant_bit(pattern);
    if pattern == ClockTankCoursePattern::TankRange {
        let delay_bit = TankCase::RANGE_CEASEFIRE_BIT;
        let cell = phase.wrapping_add(slot as u64) & 3;
        let seed = if (cell & 1) == 0 {
            seed & !bit
        } else {
            seed | bit
        };
        if ((cell >> 1) & 1) == 0 {
            seed & !delay_bit
        } else {
            seed | delay_bit
        }
    } else if (phase ^ slot as u64) & 1 == 0 {
        seed & !bit
    } else {
        seed | bit
    }
}

fn balance_tank_batch(entries: &mut [(u64, CoursePattern)], phase: u64) {
    let mut seen = [0; ClockTankCoursePattern::ALL.len()];
    for (seed, pattern) in entries {
        if let CoursePattern::ClockTank(p) = *pattern {
            let slot = &mut seen[usize::from(p.tier())];
            *seed = balance_tank_seed(*seed, p, *slot, phase);
            *slot += 1;
        }
    }
}

/// Shared leftward-movement predicate used consistently by both per-generation
/// telemetry (`VisitBehavior`) and offline `duck_analysis` (`ControlProfile`).
/// For SMB1 / SMB1 Gym, matches the actual applied NES D-pad Left threshold
/// (`move_milli < -250` in `SmbAdapter::controls_to_nes_buttons`); for analog
/// tasks, matches `MOVE_ACTIVE_MILLI` (`move_milli <= -100`).
pub const fn is_left_move_active(task: CreatureTask, move_milli: i16) -> bool {
    match task {
        CreatureTask::NesSmb | CreatureTask::NesSmbGym => move_milli < -250,
        _ => move_milli <= -100,
    }
}

/// Returns the major obstacle category index for an SMB Gym case so the
/// graduation exam can require at least one paired clear per category in
/// addition to the overall 75% worse-side exit threshold:
/// - T0 (`GymBasics`): `0` = Narrow–Medium Pit (2–4t), `1` = Wide Sprint Pit
///   (7t, requires `Run/B`), `2` = Pipe Vault (h=2–4), `3` = Tall Sprint Pipe
///   (h=5, requires `Run/B`).
/// - T1 (`GymRooms`): `0` = Low-Ceiling Pit, `1` = 2-Waypoint Switchback,
///   `2` = 3-Waypoint Zig-Zag Arena, `3` = 3-Waypoint Dual-Wing Arena.
/// - T2 (`GymScroll`): `None` (pure 4-screen scrolling runs).
/// - T3 (`GymCombos`): `0` = Underground Ceiling & `$1F` Pipe,
///   `1` = Staircases, `2` = Islands & Patrol Lift, `3` = Tight Combos,
///   `4` = 2-Waypoint Overhang Switchback.
pub(crate) const fn smb_gym_exam_category(case: CreatureCase) -> Option<u8> {
    match case {
        CreatureCase::NesSmbGym(c) => match c.pattern {
            NesSmbGymCoursePattern::GymBasics => Some(
                crate::nes_training::smb::gym::gym_t0_basics_archetype(c.seed),
            ),
            NesSmbGymCoursePattern::GymRooms => {
                Some(crate::nes_training::smb::gym::gym_t1_room_archetype(c.seed))
            }
            NesSmbGymCoursePattern::GymScroll | NesSmbGymCoursePattern::GymRealSlices => None,
            NesSmbGymCoursePattern::GymCombos => {
                let (motif, overhang) = crate::nes_training::smb::gym::gym_t3_motif(c.seed);
                Some(if motif == 3 && overhang { 4 } else { motif })
            }
        },
        _ => None,
    }
}

/// Balances `NesSmbGym` subtypes within each tier (`GymBasics` & `GymRooms`
/// rotated cleanly across all 4 bidirectional archetypes in bits `0..=1`;
/// `GymCombos` balanced across all 4 motifs with uncorrelated motif-3
/// subvariant rotation in bit 2) while preserving upper domain bits.
fn balance_smb_gym_seed(
    seed: u64,
    pattern: NesSmbGymCoursePattern,
    slot: usize,
    phase: u64,
) -> u64 {
    match pattern {
        NesSmbGymCoursePattern::GymBasics | NesSmbGymCoursePattern::GymRooms => {
            let cycle = phase.wrapping_add(slot as u64);
            let arch = cycle & 3;
            (seed & !0x03) | arch
        }
        NesSmbGymCoursePattern::GymScroll | NesSmbGymCoursePattern::GymRealSlices => seed,
        NesSmbGymCoursePattern::GymCombos => {
            // 8-state cycle `(motif 0..=3, sub 0..=1)` so singleton review slots
            // rotate cleanly through both motif-3 subvariants (Tight & Overhang).
            let cycle = phase.wrapping_add(slot as u64);
            let motif = cycle & 3;
            let sub = ((cycle >> 2) & 1) << 2;
            (seed & !0x07) | motif | sub
        }
    }
}

fn balance_smb_gym_batch(entries: &mut [(u64, CoursePattern)], phase: u64) {
    let mut seen = [0usize; NesSmbGymCoursePattern::ALL.len()];
    for (seed, pattern) in entries {
        if let CoursePattern::NesSmbGym(p) = *pattern {
            let slot = &mut seen[usize::from(p.tier())];
            *seed = balance_smb_gym_seed(*seed, p, *slot, phase);
            *slot += 1;
        }
    }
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
        CreatureTask::ClockCrow => ClockCrowCoursePattern::ALL.len(),
        CreatureTask::ClockTank => ClockTankCoursePattern::ALL.len(),
        CreatureTask::Spaceling => SpacelingCoursePattern::ALL.len(),
        CreatureTask::SpacewarsShip => SpacewarsShipCoursePattern::ALL.len(),
        CreatureTask::NesFalling => NesFallingCoursePattern::ALL.len(),
        CreatureTask::NesSmb => NesSmbCoursePattern::ALL.len(),
        CreatureTask::NesSmbGym => NesSmbGymCoursePattern::ALL.len(),
        CreatureTask::NesContra => NesContraCoursePattern::ALL.len(),
        CreatureTask::NesSmb2 => NesSmb2CoursePattern::ALL.len(),
        CreatureTask::NesBubbleBobble => NesBubbleBobbleCoursePattern::ALL.len(),
        CreatureTask::NesSmb3 => NesSmb3CoursePattern::ALL.len(),
        CreatureTask::NesLifeForce => NesLifeForceCoursePattern::ALL.len(),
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
    let batch_idx = (first / count) as u64;
    let phase = generation.wrapping_add(batch_idx);
    let mut entries: Vec<(u64, CoursePattern)> = (0..count)
        .map(|slot| {
            let s = case_seed(task, seed, generation, first + slot, set);
            let pattern = mix[(s % mix.len() as u64) as usize];
            (s, pattern)
        })
        .collect();
    if task == CreatureTask::SpacewarsShip {
        balance_ship_batch(&mut entries, phase);
    } else if task == CreatureTask::ClockTank {
        balance_tank_batch(&mut entries, phase);
    } else if task == CreatureTask::NesSmbGym {
        balance_smb_gym_batch(&mut entries, phase);
    }
    Ok(entries
        .into_iter()
        .map(|(s, pattern)| mirrored(build_case(s, pattern)))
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
            let s = if task == CreatureTask::SpacewarsShip {
                balance_ship_seed(s, slot, count, generation)
            } else if let CoursePattern::ClockTank(p) = pattern {
                balance_tank_seed(s, p, slot, generation)
            } else if let CoursePattern::NesSmbGym(p) = pattern {
                balance_smb_gym_seed(s, p, slot, generation)
            } else {
                s
            };
            mirrored(build_case(s, pattern))
        })
        .collect())
}

/// Returns whether `pattern` plays one fixed NES stage per episode (so high
/// configured case counts only repeat the same level with shifted Start delay).
pub const fn is_single_stage_nes_pattern(pattern: CoursePattern) -> bool {
    match pattern {
        CoursePattern::NesSmb(p) => !p.has_multiple_levels(),
        CoursePattern::NesContra(p) => !p.has_multiple_stages(),
        CoursePattern::NesSmb2(p) => !p.has_multiple_levels(),
        CoursePattern::NesBubbleBobble(p) => !p.has_multiple_rounds(),
        CoursePattern::NesSmb3(p) => !p.has_multiple_stages(),
        CoursePattern::NesLifeForce(p) => p.stages_to_clear() == 1,
        _ => false,
    }
}

/// Effective case pairs evaluated per generation on curriculum `tier` given
/// `configured_count`. Procedural and multi-stage tiers use `configured_count`
/// unchanged; single-stage NES tiers cap redundant repeats of the same fixed
/// level (`2` on T0 / `3` on T1+ for SMB1, Contra, and Bubble Bobble; `3` on
/// T0 / `4` on T1+ for SMB2 to preserve 4-character coverage) while expanding
/// back to `configured_count` on multi-stage tiers.
pub const fn effective_curriculum_cases(
    task: CreatureTask,
    tier: u8,
    configured_count: usize,
) -> usize {
    let max_tier = (task.tier_count() - 1) as u8;
    let clamped = if tier < max_tier { tier } else { max_tier };
    let Some(pattern) = CoursePattern::from_task_tier(task, clamped) else {
        return configured_count;
    };
    if !is_single_stage_nes_pattern(pattern) {
        return configured_count;
    }
    let cap = match task {
        CreatureTask::NesSmb2 => {
            if clamped == 0 {
                3
            } else {
                4
            }
        }
        _ => {
            if clamped == 0 {
                2
            } else {
                3
            }
        }
    };
    if configured_count < cap {
        configured_count
    } else {
        cap
    }
}

/// Number of earlier-tier review slots reserved in a `count`-case curriculum
/// batch at active `tier`.
pub const fn curriculum_review_slots(tier: u8, count: usize) -> usize {
    if tier == 0 || count < 2 {
        0
    } else if tier >= 2 && count >= 6 {
        let third = count / 3;
        let with_floor = if third > 2 { third } else { 2 };
        let max_review = count - 2;
        if with_floor < max_review {
            with_floor
        } else {
            max_review
        }
    } else {
        let quarter = count / 4;
        let with_floor = if quarter > 1 { quarter } else { 1 };
        let max_review = count - 1;
        if with_floor < max_review {
            with_floor
        } else {
            max_review
        }
    }
}

/// Number of active primary-tier slots in a `count`-case curriculum batch at
/// active `tier`. Primary slots occupy `0..primary_slots`; review slots occupy
/// `primary_slots..count`.
pub const fn curriculum_primary_slots(tier: u8, count: usize) -> usize {
    count.saturating_sub(curriculum_review_slots(tier, count))
}

/// Active primary-tier slots for `task` on curriculum `tier`, accounting for
/// single-stage NES case capping.
pub const fn curriculum_primary_slots_for_task(
    task: CreatureTask,
    tier: u8,
    configured_count: usize,
) -> usize {
    let eff = effective_curriculum_cases(task, tier, configured_count);
    curriculum_primary_slots(tier, eff)
}

/// Number of case pairs whose exits and terms are aggregated into
/// `Fitness.worse` (`curriculum_primary_slots_for_task` under auto-curriculum,
/// or `configured_count` when auto-curriculum is off).
pub const fn scored_case_count(
    task: CreatureTask,
    configured_count: usize,
    tier: Option<u8>,
    auto_curriculum: bool,
) -> usize {
    if auto_curriculum {
        let t = match tier {
            Some(t) => t,
            None => 0,
        };
        curriculum_primary_slots_for_task(task, t, configured_count)
    } else {
        configured_count
    }
}

/// Picks the curriculum tier for `slot` in a `count`-case batch at active `tier`.
/// For `tier >= 2` and `count >= 6`, reserves two stratified review slots —
/// always including `tier - 1` plus an earlier tier from `0..tier - 1` — so
/// harder tiers cannot catastrophically forget preceding skills.
pub(crate) fn curriculum_slot_tier(tier: u8, count: usize, slot: usize, seed: u64) -> u8 {
    let review_slots = curriculum_review_slots(tier, count);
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
    let eff_count = effective_curriculum_cases(task, tier, count);
    let primary_slots = curriculum_primary_slots(tier, eff_count);
    let batch_idx = (first / eff_count.max(1)) as u64;
    let phase = generation.wrapping_add(batch_idx);
    let mut entries: Vec<(u64, CoursePattern)> = (0..eff_count)
        .map(|slot| {
            let s = case_seed(task, seed, generation, first + slot, set);
            let chosen_tier = curriculum_slot_tier(tier, eff_count, slot, s);
            let pattern =
                CoursePattern::from_task_tier(task, chosen_tier).expect("clamped curriculum tier");
            (s, pattern)
        })
        .collect();
    if task == CreatureTask::SpacewarsShip {
        balance_ship_batch(&mut entries[..primary_slots], phase);
        balance_ship_batch(&mut entries[primary_slots..], phase);
    } else if task == CreatureTask::ClockTank {
        balance_tank_batch(&mut entries, phase);
    } else if task == CreatureTask::NesSmbGym {
        balance_smb_gym_batch(&mut entries[..primary_slots], phase);
        balance_smb_gym_batch(&mut entries[primary_slots..], phase);
    }
    Ok(entries
        .into_iter()
        .map(|(s, pattern)| mirrored(build_case(s, pattern)))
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
        && patterns.iter().all(|p| {
            matches!(p, CoursePattern::ClockDuck(d) if ClockDuckCoursePattern::LEGACY.contains(d))
        })
    {
        let duck_patterns: Vec<ClockDuckCoursePattern> = patterns
            .iter()
            .filter_map(|p| match p {
                CoursePattern::ClockDuck(d) => Some(*d),
                CoursePattern::ClockCrow(_)
                | CoursePattern::ClockTank(_)
                | CoursePattern::Spaceling(_)
                | CoursePattern::SpacewarsShip(_)
                | CoursePattern::NesFalling(_)
                | CoursePattern::NesSmb(_)
                | CoursePattern::NesSmbGym(_)
                | CoursePattern::NesContra(_)
                | CoursePattern::NesSmb2(_)
                | CoursePattern::NesBubbleBobble(_)
                | CoursePattern::NesSmb3(_)
                | CoursePattern::NesLifeForce(_) => None,
            })
            .collect();
        (0..)
            .map(|i| DuckCase::seeded(case_seed(task, seed, 0, i, QUALIFICATION)))
            .filter(|case| duck_patterns.contains(&case.pattern))
            .take(count)
            .map(|c| mirrored(CreatureCase::ClockDuck(c)))
            .collect()
    } else {
        let mut entries: Vec<(u64, CoursePattern)> = (0..count)
            .map(|i| {
                let s = case_seed(task, seed, 0, i, QUALIFICATION);
                let pattern = patterns[(s % patterns.len() as u64) as usize];
                (s, pattern)
            })
            .collect();
        if task == CreatureTask::SpacewarsShip {
            balance_ship_batch(&mut entries, seed);
        } else if task == CreatureTask::ClockTank {
            balance_tank_batch(&mut entries, seed);
        } else if task == CreatureTask::NesSmbGym {
            balance_smb_gym_batch(&mut entries, seed);
        }
        entries
            .into_iter()
            .map(|(s, pattern)| mirrored(build_case(s, pattern)))
            .collect()
    }
}
