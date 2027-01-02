use crate::input::SurfaceKeys;
use std::sync::Arc;
use std::time::Duration;

use engine_agent::creature_brains::LiveCreatureDriver;
use engine_common::{
    Action, RenderFrame, Scenario, Settings, StepResult, TickModel, brain_controls::BodyProfile,
};
use engine_core::Vec2;
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_spacewars::PlayerId;
use scenario_spacewars::surface_sortie::{
    CrewLauncher, FieldRescueLauncher, FoundryLauncher, IsruRescueLauncher, Launcher,
    PilotLocation, RendezvousLauncher, ScratchPadLauncher, SurfaceFlightAction,
    SurfaceMiningAction, SurfaceMotionPreset, SurfaceSortieAction, SurfaceSortieScenario,
    SurfaceSortieState, SurfaceTankAction, SurfaceWingAction,
    combat::SurfaceWeaponAction,
    impact::{ImpactKind, SurfaceImpactAction},
    pilot::MaterialFlightStart,
    ship_episode::encode_ship_controls,
};
use spacewars_ai::{
    BrainReset,
    combat_pilot::RulePilotV4,
    flight_pilot::RulePilotV2,
    flight_stack::{FlightStack, FlightStackDriver, GoalOutcome, flight_actions, flight_goal},
    jetpack_crossing::JetpackCrossingPilot,
    recovery_pilot::RulePilotV3,
    tactical_capture::TacticalCapturePilot,
};

mod camera;
mod return_trip;
mod siege;
mod starfield;
pub(super) use return_trip::RETURN_REGISTRATION;
mod comparison;
pub(super) use comparison::{
    SURFACE_BLOCKS_REGISTRATION, SURFACE_CONTOUR_REGISTRATION, SURFACE_ROUND_REGISTRATION,
};

mod mission;
pub(super) use mission::{
    ARENA_DUEL_REGISTRATION, ARENA_REGISTRATION, MATCH_REGISTRATION, PLANETARY_REGISTRATION,
    TRAVEL_DUEL_REGISTRATION, TRAVEL_REGISTRATION,
};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::{
    input::ClientInput,
    render::{FrameLayout, Viewport},
};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "surface-sortie",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: false,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Surface Sortie: left/right or A/D turns aboard, walks on foot. A / Space thrusts aboard and jumps on foot. Down / S brakes. Face away from the planet for landing assist; settle on both rear feet. B / X exits or boards at the cyan hatch. Release controls after transferring. Stand beside the amber terminal for 3 seconds to capture; leaving, jumping, or knockdown resets progress. A friendly outpost repairs a nearby landed ship at 5%/s. The ship starts at 75% health. Minimap: red ship, orange spaceling, cyan planet, square outpost (owner color). Start / Esc pauses; R restarts. No weapons or rebuilding.",
    create,
};

/// Another selectable preset of the same scenario, input mapping and renderer.
/// Keeping a distinct registry ID makes the choice persist and remain reachable
/// through ordinary keyboard/gamepad launcher navigation without new buttons.
pub(super) const ORBIT_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "surface-sortie-orbit",
    create: create_orbit,
    ..REGISTRATION
};

pub(super) const GENERATED_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "surface-sortie-generated",
    controls_help: "Compatibility diagnostic, not yet a playable surface preset. Uses ordinary generated gravity and motion with the unchanged lab controls: takeoff and on-foot support can fail. Planet 0, initially away from the sun; use the launch seed to reproduce. A / Space thrusts or jumps; left/right turns or walks; B / X exits or boards a landed ship. Start / Esc pauses; R restarts. Use surface-sortie or surface-sortie-orbit for the tuned gameplay loop.",
    create: create_generated,
    ..REGISTRATION
};

pub(super) const WORLD_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "surface-sortie-world",
    controls_help: "Experimental Surface V1 world: generated planet sizes/layout with gentler gravity, bounded spin, sun-matched orbits and extra flight clearance. Same natural landing, capture and repair controls as Surface Sortie; no change to ordinary Spacewars. Planet 0, initially away from the sun; the launch seed reproduces it. A / Space thrusts or jumps; left/right turns or walks; Down / S brakes; B / X exits or boards beside a landed ship's cyan hatch. Stand by the amber terminal to capture and repair. Start / Esc pauses; R restarts. Passive landings and long-idle support still have known limits; see docs/surface-compatibility.md.",
    create: create_world,
    ..REGISTRATION
};

pub(super) const EXPEDITION_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "surface-expedition",
    controls_help: concat!(
        "Surface Expedition: land rear-first, B / X to get out, then hold D-pad Up / F (P2 Insert) for 3 seconds on the surface to claim a neutral planet. Your flag is planted where you stand. An existing enemy flag must be approached (within 3 units) and lowered for 3 seconds before your own flag can rise for another 3 seconds. Opposing pilots and landed ships anywhere on the planet pause capture; nearby flying ships do not. Releasing, leaving, jumping or losing balance resets the unfinished stage; a fully lowered flag leaves the planet neutral. Minimap colors show planet ownership and triangles locate flags. ",
        "A / Space thrusts or jumps; left/right turns or walks; Down / S brakes; B / X boards your own landed ship or pod at the cyan hatch. Choose 1 or 2 players in Settings. P2 keyboard: numpad 4/6 turns/walks, 8 thrusts/jumps, 5 brakes, 2 boards/exits. Each assigned gamepad controls its own pilot; release controls after transfers and vehicle loss/replacement. Start / Esc pauses; R restarts. ",
        "Loss drill: hold A+B+Down (Space+X+S; P2 numpad 8+2+5) for 3 seconds to destroy your assigned full ship; release early to cancel. An occupied ship leaves a flyable pod; an empty ship leaves the existing spaceling alive, not an empty pod. Land the pod rear-first and exit, even on a neutral planet. With no full ship, stand still on an owned planet for 8 seconds to rebuild nearby; no outpost or flag proximity is required. Losing support, balance or ownership resets progress. If space is blocked, move to another clear spot. Board the replacement normally after it settles. Ships start at full health; pods and spacelings remain invulnerable in this lab. No outposts, repair, weapons, ship swapping or remote rescue; ordinary Spacewars is unchanged."
    ),
    create: create_expedition,
    ..REGISTRATION
};

struct SurfaceOnFootBrain {
    driver: LiveCreatureDriver,
    sensor: Arc<PolarSensor>,
    obs: CreatureObservation,
    was_on_foot: bool,
    decisions: u64,
}

impl SurfaceOnFootBrain {
    fn new(driver: LiveCreatureDriver, state: &SurfaceSortieState) -> Option<Self> {
        let sensor = state.pilot_creature_sensor_shared().ok()?;
        Some(Self {
            driver,
            sensor,
            obs: CreatureObservation::default(),
            was_on_foot: false,
            decisions: 0,
        })
    }
}

struct SurfaceShipBrain {
    driver: LiveCreatureDriver,
    sensor: Arc<PolarSensor>,
    obs: CreatureObservation,
    was_aboard: bool,
    last_health: Option<f32>,
    took_hit_recently: f32,
    decisions: u64,
}

impl SurfaceShipBrain {
    fn new(driver: LiveCreatureDriver, state: &SurfaceSortieState) -> Option<Self> {
        let sensor = state.ship_creature_sensor_shared().ok()?;
        Some(Self {
            driver,
            sensor,
            obs: CreatureObservation::default(),
            was_aboard: false,
            last_health: None,
            took_hit_recently: 0.0,
            decisions: 0,
        })
    }
}

type ResolvedSurfaceTarget = (Vec2, Vec2, Option<f32>, Option<usize>, Option<f32>);

struct SurfaceSortieClientScenario {
    state: SurfaceSortieState,
    cameras: Vec<camera::PlayerCamera>,
    starfield: Option<starfield::Pinpoints>,
    tank_control_lab: bool,
    auto_escape: bool,
    auto_crewed_escape: bool,
    auto_rendezvous: bool,
    auto_field_rescue: bool,
    auto_isru_rescue: bool,
    auto_scratch_pad: bool,
    auto_foundry: bool,
    launcher: Option<Launcher>,
    crew_launcher: Option<CrewLauncher>,
    rendezvous_launcher: Option<RendezvousLauncher>,
    field_rescue_launcher: Option<FieldRescueLauncher>,
    isru_rescue_launcher: Option<IsruRescueLauncher>,
    scratch_pad_launcher: Option<ScratchPadLauncher>,
    foundry_launcher: Option<FoundryLauncher>,
    tour: Option<Box<return_trip::HatchTour>>,
    on_foot_brains: Vec<Option<SurfaceOnFootBrain>>,
    ship_brains: Vec<Option<SurfaceShipBrain>>,
    /// Per-seat flag tracking whether manual human input overrode a C3 brain on
    /// the most recent stepped tick.
    last_human_override: Vec<bool>,
    /// Active bounded-TTL high-level director leases for ships and pilots.
    leases: crate::director::LeaseTable,
}

pub(super) const TERRAIN_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain",
    controls_help: "Destructible Expedition: land on both rear feet, exit, and hold D-pad Up / F (P2 Insert) for 3s to raise your planet flag. Opposing surface forces anywhere on the planet block capture; nearby flying ships do not. A/Space thrusts or jumps; B/X exits or boards. Left/right turns or walks; Down/S brakes. On foot tap D-pad Down, S or Num 5 to grip or release loose material. Hold RB/J to sweep wings and cruise; release to open, then brake for landing. Open wings turn faster; sweeping adds speed. P2 uses PageDown for wings aboard. Right stick aims the mining beam; RT or LB mines; Y changes cut size (one cell, radius 1, radius 3). Keyboard E mines, T changes size; arrows aim. P2 uses numpad 4/6, 8, 5, 2 for move, thrust/jump, brake, transfer; Insert claims, End mines, PageDown changes size. A missing flag footing neutralizes the planet. Land an escape pod and stand on owned ground 8s to rebuild. Gamepad X calls a light asteroid; RB+X calls a heavy one (keyboard K / J+K; P2 Home / PageDown+Home). One rock per press, 3s cooldown. Hold A+B+Down 3s for the loss drill. Select 1 or 2 players in Settings. Start/Esc pauses. No landing pad or repair terminal.",
    create: create_material,
    ..EXPEDITION_REGISTRATION
};

pub(super) const GRIP_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-grip",
    controls_help: concat!(
        "A 75 kg beam blocks the near hatch. Tap D-pad Down or S to grip it.\n",
        "Back up to the right until the cyan boarding spot appears.\n",
        "Stop, tap D-pad Down or S to release, then B or X to board.\n",
        "Move closer if needed. A or Space lifts off. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_grip_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-grip",
                detail: "Could not place a loose beam at the hatch".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const FIELD_BUILD_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-field-build",
    controls_help: concat!(
        "Face the base and hold RB / J for one second to peg it. Repeat to pull a bare peg.\n",
        "Tap Down / S to grip or release. A / Space jumps and powers the jetpack.\n",
        "Stack the second block, then the roof beam. Stand still and hold RB / J at each seam.\n",
        "Pad X / K drops a load on the roof. RT / E mines the ground. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_field_build_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-field-build",
                detail: "Could not place the pilot and timber on the planet".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const WORKSHOP_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-workshop",
    controls_help: concat!(
        "Hold RB / J for a second to peg the block. Jump over the jet with A / Space.\n",
        "Grip its bell with Down / S. Carry it back and hold RB / J to clamp it upright.\n",
        "Stand 2 m clear. Hold pad X / K to fire. At the motor, RB / J opens the latch.\n",
        "Tug and let go. Push the motor flat to the block and hold RB / J to clamp.\n",
        "RB / J pulls the peg from the bare end, then saws from the nozzle end.\n",
        "Pull each cut clear with Down / S. RT / E mines. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_workshop_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-workshop",
                detail: "Could not place the workshop on the planet".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const LAUNCH_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-launch",
    controls_help: concat!(
        "Hold RB / J for a second to peg the stop. Hop left over the vent with A / Space.\n",
        "Walk up to the loading table and hold RB / J to peg it onto the left sill.\n",
        "Tap Down / S to grip the board, slide it flush against the stop, tap to release.\n",
        "Let it settle, then hold RB / J to clamp the board onto the motor nose.\n",
        "Optional proof: hold RB / J to pin the overhang, back 2 m clear, hold pad X / K.\n",
        "Pull the proof pin with RB / J, stand 2 m clear, hold pad X / K to launch.\n",
        "RT / E mines the rock banks. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_launch_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-launch",
                detail: "Could not excavate and crib the planetary launch pad".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const ESCAPE_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-escape",
    controls_help: concat!(
        "A spent 0.0 s motor, dry 12.5 kg tank, and two 11.25 kg workshop boards.\n",
        "Peg the stop (RB / J), hop left over the vent (A / Space), peg the table.\n",
        "Carry one or two boards beside the tank with Down / S; hold RB / J for 1 s\n",
        "facing the tank to press each board into real propellant mass.\n",
        "Slide the tank flush against the stop with Down / S, let it settle, hold RB / J to clamp.\n",
        "Stand 2 m clear on the left bank and hold pad X / K through burnout:\n",
        "1 board reaches ~59 m suborbital apogee; 2 boards escape the 60 m planet. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_escape_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-escape",
                detail: "Could not excavate and crib the planetary escape pad".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const ESCAPE_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-escape-auto",
    controls_help: concat!(
        "Watch the canonical Launcher controller assemble the pad, press both workshop\n",
        "boards into propellant, clamp the tank, retreat clear, and launch to escape.\n",
        "Any movement, grip, tool, valve, or mining input takes manual control immediately.\n",
        "R restarts the autonomous run.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_escape_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-escape-auto",
                detail: "Could not excavate and crib the planetary escape pad".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new_auto_escape(
            state,
        )))
    },
    ..ESCAPE_REGISTRATION
};

pub(super) const CREWED_ESCAPE_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-crewed-escape",
    controls_help: concat!(
        "Ride your 250.7 kg armored spaceling off the rotating 60 m planet.\n",
        "Grip the steel crawler sled handle (Down / S) to roll the 135 kg booster over the pit,\n",
        "release, and hold RB / J to lock the sled. Climb the gantry (A / Space), slide the dry\n",
        "45 kg tank onto the booster nose (Down / S), release, and hold RB / J to clamp.\n",
        "Haul one or two 75 kg blocks beside the tank and hold RB / J to press fuel.\n",
        "Climb onto the tank crew deck and hold RB / J to latch your harness.\n",
        "Hold pad X / K to ignite, steer the nozzle gimbal with A / D, tap Down / S to unlatch\n",
        "and cut thrust (dead-man switch). 1 block flies suborbital; 2 blocks escape. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_crewed_escape_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-crewed-escape",
                detail: "Could not excavate and crib the heavy crewed launch complex".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const CREWED_ESCAPE_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-crewed-escape-auto",
    controls_help: concat!(
        "Watch the canonical CrewLauncher roll the 135 kg heavy booster over the pit on its\n",
        "crawler sled, lock the sled, mount and clamp the heavy tank, press two 75 kg blocks\n",
        "into 150 kg of propellant, board the tank, latch the harness, and ride off the planet.\n",
        "Any movement, grip, tool, valve, or mining input takes manual control immediately.\n",
        "R restarts the autonomous run.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_crewed_escape_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-crewed-escape-auto",
                detail: "Could not excavate and crib the heavy crewed launch complex".into(),
            }
        })?;
        Ok(Box::new(
            SurfaceSortieClientScenario::new_auto_crewed_escape(state),
        ))
    },
    ..CREWED_ESCAPE_REGISTRATION
};

pub(super) const RENDEZVOUS_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-rendezvous",
    controls_help: concat!(
        "Assemble the heavy booster, launch into orbit, EVA to your orbiting Spacewars\n",
        "starship, and board it in zero-g.\n",
        "Pad assembly: S / Down grips, RB / J locks sled, clamps tank, presses 75 kg blocks,\n",
        "and latches harness. Wait for the starship to rise overhead, hold X / K to ignite,\n",
        "steer CW with D for a prograde gravity turn, and release K near apogee for MECO.\n",
        "Tap S / Down to unlatch the crew harness, use A / D + Space for microgravity EVA\n",
        "RCS, and press B / X within 5 m and 8 m/s of either cyan hull airlock to board.\n",
        "Once aboard, fly your Spacewars starship freely. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_crewed_rendezvous_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-rendezvous",
                detail: "Could not initialize orbital rendezvous launch complex".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..CREWED_ESCAPE_REGISTRATION
};

pub(super) const RENDEZVOUS_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-rendezvous-auto",
    controls_help: concat!(
        "Watch the autonomous spaceling assemble and fuel the heavy booster on the rotating\n",
        "planet, wait for the orbiting starship's launch window, fly a gimbaled gravity turn\n",
        "to MECO, separate from the spent stage, fly microgravity EVA to a hull airlock,\n",
        "board the live Spacewars starship, and fire its main engine into deep space.\n",
        "Any movement, grip, tool, valve, transfer, or mining input takes manual control.\n",
        "R restarts the autonomous run.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_crewed_rendezvous_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-rendezvous-auto",
                detail: "Could not initialize orbital rendezvous launch complex".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new_auto_rendezvous(
            state,
        )))
    },
    ..RENDEZVOUS_REGISTRATION
};

pub(super) const FIELD_RESCUE_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-field-rescue",
    controls_help: concat!(
        "Stranded on intact rotating rock with your Spacewars starship orbiting overhead.\n",
        "1. Anchor both unbolted rail sills into intact solid rock with RB / J (1 s each):\n",
        "   first the left rail tail, then the right sill behind the crawler sled.\n",
        "2. Stand on the right rail rim beside the open throat, aim down, and mine a 2.2 m\n",
        "   blast trench with RT / E (Y / T cycles cut width: 1-cell throat, radius-1 chamber).\n",
        "3. Roll the 135 kg booster sled over your trench, lock, clamp & fuel the heavy tank,\n",
        "   latch harness, launch into a gravity turn, EVA to a cyan hull airlock, and board.\n",
        "R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_field_rescue_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-field-rescue",
                detail: "Could not stage field rescue pad on intact planetary rock".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..RENDEZVOUS_REGISTRATION
};

pub(super) const FIELD_RESCUE_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-field-rescue-auto",
    controls_help: concat!(
        "Watch the autonomous spaceling anchor both rail sills into intact rotating rock,\n",
        "mine its own 2.2 m exhaust trench between them, assemble and fuel the heavy booster,\n",
        "launch into orbit, EVA to its orbiting starship, and fly away.\n",
        "Any movement, grip, tool, valve, transfer, or mining input takes manual control.\n",
        "R restarts the autonomous run.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_field_rescue_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-field-rescue-auto",
                detail: "Could not stage field rescue pad on intact planetary rock".into(),
            }
        })?;
        Ok(Box::new(
            SurfaceSortieClientScenario::new_auto_field_rescue(state),
        ))
    },
    ..FIELD_RESCUE_REGISTRATION
};

pub(super) const ISRU_RESCUE_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-isru-rescue",
    controls_help: concat!(
        "Stranded on intact rotating rock with zero pre-staged fuel blocks and an empty gantry.\n",
        "1. Anchor both unbolted rail sills into intact rock with RB / J (1 s each).\n",
        "2. Excavate a 2.2 m blast trench down the throat with RT / E (Y / T cycles cut width).\n",
        "3. Grip the salvaged 45 kg heavy tank on bare planetary rock (Down / S) and jetpack-lift\n",
        "   it onto the cantilevered gantry deck.\n",
        "4. Quarry the golden ORE vein left of the pad (RT / E) to calve two 75 kg mineral ore\n",
        "   boulders, jetpack-lift both onto the gantry, press them into 150 kg of live propellant,\n",
        "   launch into orbit, EVA to your orbiting Spacewars starship, and board. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_isru_rescue_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-isru-rescue",
                detail: "Could not stage ISRU planetary rescue site beside natural ore vein".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..FIELD_RESCUE_REGISTRATION
};

pub(super) const ISRU_RESCUE_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-isru-rescue-auto",
    controls_help: concat!(
        "Watch the autonomous spaceling anchor both rail sills into intact rotating rock,\n",
        "excavate its 2.2 m blast trench, jetpack-airlift its salvaged 45 kg tank from bare rock\n",
        "onto the empty gantry, mine two 75 kg golden ORE boulders straight out of the planet,\n",
        "airlift both onto the gantry, press 150 kg of ore propellant, launch into orbit, EVA to\n",
        "its orbiting starship, and fly away. Any manual input takes control; R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_isru_rescue_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-isru-rescue-auto",
                detail: "Could not stage ISRU planetary rescue site beside natural ore vein".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new_auto_isru_rescue(
            state,
        )))
    },
    ..ISRU_RESCUE_REGISTRATION
};

pub(super) const SCRATCH_PAD_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-scratch-pad",
    controls_help: concat!(
        "Zero pre-built gantry, zero pre-staged fuel, intact rotating rock.\n",
        "1. Anchor both rail sills into solid bedrock with RB / J (1 s each).\n",
        "2. Carry both 72 kg square crib piers onto the left rail sill marks and bolt them.\n",
        "3. Incrementally launch the 72 kg 3.10 m alloy truss deck across both piers and bolt it.\n",
        "4. Mine a 2.2 m blast trench (RT / E), airlift the salvaged 45 kg tank onto your gantry,\n",
        "   quarry golden ORE into two 75 kg boulders, press 150 kg propellant, launch into orbit,\n",
        "   EVA to your orbiting Spacewars starship, and board. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_scratch_pad_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-scratch-pad",
                detail: "Could not stage from-scratch launch pad site beside natural ore vein"
                    .into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..ISRU_RESCUE_REGISTRATION
};

pub(super) const SCRATCH_PAD_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-scratch-pad-auto",
    controls_help: concat!(
        "Watch the autonomous spaceling build its entire Tier-2 launch gantry from scratch on\n",
        "intact rotating rock: bolt both rail sills, erect and bolt both 72 kg crib piers,\n",
        "incrementally launch and bolt the 3.10 m alloy truss deck, mine the 2.2 m blast trench,\n",
        "salvage the 45 kg tank, mine two 75 kg golden ORE boulders, fuel the booster, launch\n",
        "into orbit, EVA to its orbiting starship, and fly away. Any manual input takes control; R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_scratch_pad_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-scratch-pad-auto",
                detail: "Could not stage from-scratch launch pad site beside natural ore vein"
                    .into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new_auto_scratch_pad(
            state,
        )))
    },
    ..SCRATCH_PAD_REGISTRATION
};

pub(super) const FOUNDRY_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-foundry",
    controls_help: concat!(
        "Zero pre-built gantry, zero dry propellant tank, zero pre-staged fuel on intact rock.\n",
        "1. Anchor the Field Foundry hearth and both rail sills into solid bedrock with RB / J (1 s).\n",
        "2. Quarry natural golden ORE (RT / E; 2 cells = 75 kg boulder) and haul it onto the hearth.\n",
        "3. Step onto left rail sill beside the foundry and hold RB / J (1.5 s) to smelt & cast:\n",
        "   Front Crib Pier (72 kg) -> Rear Crib Pier (72 kg) -> 3.10 m Truss Deck (72 kg) -> Tank (45 kg).\n",
        "4. Erect & bolt your forged gantry, mine a 2.2 m blast trench, mine 2 more ORE boulders for\n",
        "   150 kg propellant, launch into orbit, EVA, and board the orbiting Spacewars starship. R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_foundry_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-foundry",
                detail: "Could not stage Field Foundry site beside natural golden ore vein".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new(state)))
    },
    ..SCRATCH_PAD_REGISTRATION
};

pub(super) const FOUNDRY_AUTO_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-foundry-auto",
    controls_help: concat!(
        "Watch the autonomous spaceling quarry 450 kg of golden planetary ORE to forge its own\n",
        "launch gantry piers, 3.10 m steel truss deck, 45 kg propellant pressure tank, and 150 kg\n",
        "of live rocket propellant inside a bedrock-anchored Field Foundry before launching into\n",
        "orbit, flying microgravity EVA, and boarding its orbiting starship. Any input takes control; R restarts.",
    ),
    create: |seed, _, _, _, _| {
        let state = SurfaceSortieScenario::init_foundry_trial(seed).ok_or_else(|| {
            ScenarioCreateError::RuntimeInitialization {
                name: "spacewars-foundry-auto",
                detail: "Could not stage Field Foundry site beside natural golden ore vein".into(),
            }
        })?;
        Ok(Box::new(SurfaceSortieClientScenario::new_auto_foundry(
            state,
        )))
    },
    ..FOUNDRY_REGISTRATION
};

pub(super) const TANK_CONTROL_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-tank-control",
    controls_help: concat!(
        "Choose Human or a bot per seat in Spacewars settings. Bots visit their tank.\n",
        "Exit or board at a hatch with B (X / Num 2). Release controls after boarding.\n",
        "Right drives forward, left reverses. Release to coast. Down brakes.\n",
        "Aim with the right stick or P1 arrows. Pan left/right through straight up.\n",
        "Up/down changes power. Hold Wings to aim with drive and thrust/brake.\n",
        "Pad   Left stick or D-pad, A/Down, RB for Wings. Fire RT, LB or X.\n",
        "P1    A/D, Space/S, J for Wings. Fire E or K.\n",
        "P2    Num 4/6, 8/5, PageDown for Wings. Fire End or Home.",
    ),
    create: |seed, settings, _, _, _| {
        let state =
            SurfaceSortieScenario::init_tank_control_lab(seed, settings.material_combat.dirt_mode)
                .ok_or_else(|| ScenarioCreateError::RuntimeInitialization {
                    name: "spacewars-tank-control",
                    detail: "No supported tank placement near a ship".into(),
                })?;
        Ok(mission::tank_lab(state, seed, settings))
    },
    ..TERRAIN_REGISTRATION
};

pub(super) const PILOT_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-ai",
    controls_help: "Material pilot AI playtest: P1 is human; P2 takes off, flies a fast swept-wing circuit, opens and brakes, returns, lands, exits, claims a neutral planet, boards and departs using the same controls and physics. Watch its goal in the P2 view. After one sortie it holds above the planet. Enemy flag navigation and mining are outside this flight demo; a blocked goal is shown explicitly. Select spacewars-terrain-recovery for the loss and rebuilding demo. P1 controls match Destructible Expedition: A/Space thrusts or jumps; B/X transfers; left/right turns or walks; Down/S brakes; hold RB/J for swept-wing cruise, release to open; right stick aims, RT/LB mines, Y changes size. Start/Esc pauses; R restarts both pilots. Select spacewars-terrain for one or two human pilots.",
    create: create_pilot,
    ..TERRAIN_REGISTRATION
};

/// Host-owned policy. The scenario still consumes only ordinary encoded actions.
struct MaterialPilotClientScenario {
    sortie: SurfaceSortieClientScenario,
    brain: RulePilotV2,
}

pub(super) const RECOVERY_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-recovery",
    controls_help: "Recovery AI playtest: P1 is human; P2 flies a swept-wing circuit, lands, claims and departs. A heavy asteroid then strikes its ship. The bot steadies and lands its escape pod, exits, rebuilds on owned ground, boards and flies again. Watch its goal in the P2 view. Only one automatic strike is scheduled; restart to repeat. Human controls match Destructible Expedition. X on the gamepad (K on keyboard) calls a light asteroid toward your assigned ship; hold RB with X (J+K) for a heavy strike. P2 human keyboard uses Home and PageDown+Home. Each press calls one rock, with a 3s cooldown. These are controlled collision drills. Pods and spacelings remain invulnerable. Enemy flag routes and rescue from arbitrary caverns remain outside this task. Start/Esc pauses; R restarts.",
    create: create_recovery_pilot,
    ..TERRAIN_REGISTRATION
};

struct MaterialRecoveryClientScenario {
    sortie: SurfaceSortieClientScenario,
    brain: RulePilotV3,
    strike_sent: bool,
}

pub(super) const JETPACK_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-jetpack",
    controls_help: "Jetpack crossing trial: P2 exits, flies over its parked ship, lands and claims, recharges, then crosses back and boards. Both pilots have the same jetpack. Tap A/Space to jump or get up; hold while airborne for lift. Left/right steers. With jump released, walking recharges the pack and standing still recharges it faster. B/X transfers at a settled ship's hatch. Watch the jet flames, charge and P2 goal. P1 is human; mining and flight controls match Destructible Expedition. Start/Esc pauses; restart repeats the trial.",
    create: create_jetpack_pilot,
    ..TERRAIN_REGISTRATION
};

struct MaterialJetpackClientScenario {
    sortie: SurfaceSortieClientScenario,
    brain: JetpackCrossingPilot,
}

fn create_jetpack_pilot(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(MaterialJetpackClientScenario {
        sortie: SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material_jetpack(
            seed, 2,
        )),
        brain: JetpackCrossingPilot::new(BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: seed,
        }),
    }))
}

impl ClientScenario for MaterialJetpackClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &JETPACK_REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return self.sortie.step(&[], dt);
        }
        let observation = self
            .sortie
            .state
            .jetpack_crossing_observation(1, self.brain.direction());
        let mut actions = human_pilot_actions(actions);
        actions.push(self.brain.step(&observation).encode(PlayerId::PLAYER_2));
        self.sortie.step(&actions, dt)
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        human_pilot_actions(&self.sortie.map_input(input, benchmark))
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self
            .sortie
            .render_frames_with_camera(viewport, camera_override);
        pilot_hud(&mut frames, self.brain.label());
        frames
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn create_recovery_pilot(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(MaterialRecoveryClientScenario {
        sortie: SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material(seed, 2)),
        brain: RulePilotV3::new(BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: seed,
        }),
        strike_sent: false,
    }))
}

fn create_pilot(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(MaterialPilotClientScenario {
        sortie: SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material(seed, 2)),
        brain: RulePilotV2::new(BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: seed,
        }),
    }))
}

pub(super) const LEARNED_FLIGHT_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-learned-flight",
    controls_help: "Learned flight stack playtest: P1 is human; P2's ship is flown by the composed learned flight stack, a navigation network choosing heading and speed every six ticks over a motor network on the actuators at 60 Hz, with no native controller behind it. The practice planet is stationary and has no gravity, the stack's qualified envelope. P2 flies between eight goals around the planet at its starting altitude, stopping inside the arrival rule at each: within three units of the goal, slower than one unit per second, spinning below 0.2 radians per second, for half a second. Watch its goal, clock and dwell in the P2 view. After an arrival it takes the next goal; a missed deadline retries the same goal; an unsupported ship state, such as a lost ship, is reported and retried every tick. Human controls match Destructible Expedition. Start/Esc pauses; R restarts.",
    create: create_learned_flight,
    ..TERRAIN_REGISTRATION
};

/// Host-owned learned flight stack. The scenario consumes only the ordinary
/// encoded actions the headless environment sends.
struct LearnedFlightClientScenario {
    sortie: SurfaceSortieClientScenario,
    stack: FlightStack,
    driver: FlightStackDriver,
    goals: Vec<engine_core::Vec2>,
    goal: usize,
    goal_id: u64,
    status: LearnedFlightStatus,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct LearnedFlightStatus {
    arrivals: u32,
    deadlines: u32,
    errors: u32,
    last_error: Option<String>,
    label: String,
}

fn create_learned_flight(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let state = SurfaceSortieScenario::init_learned_flight(
        seed,
        2,
        &[(
            PlayerId::PLAYER_2,
            MaterialFlightStart {
                bearing: 0.0,
                altitude: 120.0,
                radial_speed: 0.0,
                lateral_speed: 0.0,
                heading_offset: 0.0,
            },
        )],
    );
    let own = state
        .free_flight_observation(1)
        .expect("learned flight ship");
    let center = own.planet_motion.position;
    let radius = own.ship.position.distance_to(center);
    // Eight stops around the planet at the starting altitude; neighbours are
    // about 140 units apart, inside the stack's 200-unit goal envelope.
    let goals = (1..=8)
        .map(|k| {
            center
                + engine_core::Vec2::Y.rotate_radians(k as f32 * std::f32::consts::FRAC_PI_4)
                    * radius
        })
        .collect();
    Ok(Box::new(LearnedFlightClientScenario {
        sortie: SurfaceSortieClientScenario::new(state),
        stack: FlightStack::retained().expect("retained learned flight stack"),
        driver: FlightStackDriver::new(1).expect("learned flight driver"),
        goals,
        goal: 0,
        goal_id: 1,
        status: LearnedFlightStatus {
            label: "learned flight stack: arming".into(),
            ..Default::default()
        },
    }))
}

impl ClientScenario for LearnedFlightClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &LEARNED_FLIGHT_REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return self.sortie.step(&[], dt);
        }
        let mut actions = human_pilot_actions(actions);
        let goal = flight_goal(self.goal_id, self.goals[self.goal], engine_core::Vec2::ZERO);
        match self.driver.decide(&self.stack, &self.sortie.state, goal) {
            Ok(decision) => {
                actions.extend(flight_actions(decision.action, PlayerId::PLAYER_2));
                let progress = decision.progress;
                let number = self.goal + 1;
                self.status.label = match progress.outcome {
                    Some(GoalOutcome::Arrived) => {
                        self.status.arrivals += 1;
                        self.goal = (self.goal + 1) % self.goals.len();
                        self.goal_id += 1;
                        format!(
                            "learned flight stack: arrived at goal {number} in {} ticks; next goal {}",
                            progress.elapsed_ticks,
                            self.goal + 1
                        )
                    }
                    Some(GoalOutcome::Deadline) => {
                        self.status.deadlines += 1;
                        self.goal_id += 1;
                        format!("learned flight stack: deadline on goal {number}; retrying")
                    }
                    None => format!(
                        "learned flight stack: goal {number} of {}, {} ticks, {:.1} units, dwell {}/{}",
                        self.goals.len(),
                        progress.elapsed_ticks,
                        progress.errors.position,
                        progress.dwell_ticks,
                        goal.arrival
                            .expect("flight goal has a dwell requirement")
                            .dwell_ticks
                    ),
                };
            }
            Err(error) => {
                self.status.errors += 1;
                self.status.label = format!("learned flight stack waiting: {error}");
                self.status.last_error = Some(error.to_string());
                self.goal_id += 1;
            }
        }
        self.sortie.step(&actions, dt)
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        human_pilot_actions(&self.sortie.map_input(input, benchmark))
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self
            .sortie
            .render_frames_with_camera(viewport, camera_override);
        pilot_hud(&mut frames, &self.status.label);
        frames
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub(super) const COMBAT_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-combat",
    controls_help: "Material combat: P1 human versus P2 combat bot. Set Bot mission to Capture in launcher Settings to intercept P2 as it seeks shelter, lands, captures, boards and departs. After its attempt it fights or recovers. A/Space thrusts; left/right or A/D turns; Down/S brakes; hold RB/J to sweep wings and cruise. RT or LB fires the forward laser; X (west face) launches a missile. Keyboard E laser, K missiles. Two visible rounds share an energy supply: each automatic reload costs 25% and takes 2s, one round at a time. Energy regenerates at 10%/s; laser draws 12%/s and resumes at 10% after depletion. Loaded rounds can fire with an empty battery. Recoil is tuned for this flight scale; shells excavate terrain and solid ground blocks laser shots. Land rear-first, B/X to exit or board. On foot, right stick aims, RT/LB mines, Y changes cut size; E/T on keyboard. Stand still 3s to claim neutral ground. Ship loss leaves a pod; land, exit and stand on owned ground 8s to rebuild, then board normally. Destroying the flag footing neutralizes ownership. The bot pursues full occupied ships, routes around the planet and uses the recovery task after losing its ship. Pods and spacelings remain invulnerable. On foot, tap A/Space to jump or get up; hold in the air for jetpack lift and use left/right to steer. With jump released, walking recharges the pack and standing still recharges it faster. Both pilots have the same jetpack. Capture and recovery bots choose measured walking, jumping or flight over their parked ship to reach flags and hatches. Blocked hatches, large gaps and caves can still stop a route. Launcher Settings can enable random asteroids and adjust their arrival interval and strength. In a tipped, grounded pod, hold brake plus thrust for a short recovery lift, then turn upright. Release before another lift. Start/Esc pauses; R restarts.",
    create: create_combat_pilot,
    ..TERRAIN_REGISTRATION
};
struct MaterialCombatClientScenario {
    sortie: SurfaceSortieClientScenario,
    brain: RulePilotV4,
    p1_brain: Option<RulePilotV4>,
    tactical: Option<TacticalCapturePilot>,
    bot_enabled: [bool; 2],
}
fn create_combat_pilot(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(MaterialCombatClientScenario {
        sortie: SurfaceSortieClientScenario::new(material_combat_state(seed, settings)),
        brain: RulePilotV4::new(BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: seed,
        }),
        p1_brain: None,
        tactical: capture_pilot(seed, PlayerId::PLAYER_2, settings),
        bot_enabled: [false, true],
    }))
}

pub(super) const DUEL_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-duel",
    controls_help: "Watch two material combat bots use ordinary controls, weapons and recovery. Damage, pod ejection, landing, claims and rebuilding are physical gameplay; no hits or ownership are scripted. Each view shows its bot's current task. Set Bot mission to Capture in launcher Settings for P1 to attempt a sheltered landing, capture and departure while P2 intercepts. After its attempt P1 fights or recovers. Launcher Settings adjust environmental asteroid arrivals and strength. A tipped pod can use brake plus thrust for a brief recovery lift. Start/Esc pauses; R restarts. Select spacewars-terrain-combat to fly P1 against the bot. A three-minute run may end during another recovery; bots can approach flags and hatches over measured ground or jetpack over their parked ship; blocked hatches, large gaps and caves can still stop a route.",
    create: create_combat_duel,
    ..COMBAT_REGISTRATION
};
fn create_combat_duel(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(MaterialCombatClientScenario {
        sortie: SurfaceSortieClientScenario::new(material_combat_state(seed, settings)),
        brain: RulePilotV4::new(BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: seed,
        }),
        p1_brain: Some(RulePilotV4::new(BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: seed,
        })),
        tactical: capture_pilot(seed, PlayerId::PLAYER_1, settings),
        bot_enabled: [true, true],
    }))
}

impl MaterialCombatClientScenario {
    fn bot_mask(&self) -> [bool; scenario_spacewars::MAX_SPACEWARS_SEATS] {
        let mut mask = [false; scenario_spacewars::MAX_SPACEWARS_SEATS];
        mask[0] = self.bot_enabled[0];
        mask[1] = self.bot_enabled[1];
        mask
    }

    fn bot_labels(&self) -> Vec<String> {
        let p1 = if !self.bot_enabled[0] {
            String::new()
        } else if self.p1_brain.is_some()
            && let Some(tactical) = &self.tactical
        {
            tactical.label().to_owned()
        } else if let Some(brain) = &self.p1_brain {
            brain.label().to_owned()
        } else {
            String::new()
        };
        let p2 = if !self.bot_enabled[1] {
            String::new()
        } else if self.p1_brain.is_none()
            && let Some(tactical) = &self.tactical
        {
            tactical.label().to_owned()
        } else {
            self.brain.label().to_owned()
        };
        vec![p1, p2]
    }
}

fn material_combat_state(seed: u64, settings: &Settings) -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_combat(seed);
    state.set_asteroid_pressure(settings.material_combat.asteroids);
    if settings.material_combat.loose_dirt {
        state.enable_dirt_mode(settings.material_combat.dirt_mode);
    }
    state
}

fn capture_pilot(seed: u64, actor: PlayerId, settings: &Settings) -> Option<TacticalCapturePilot> {
    (settings.material_combat.mission == engine_common::MaterialCombatMission::Capture).then(|| {
        TacticalCapturePilot::new(BrainReset {
            actor,
            episode_seed: seed,
        })
    })
}

fn human_pilot_actions(actions: &[Action]) -> Vec<Action> {
    human_seat_actions(actions, &[false, true])
}

fn human_seat_actions(actions: &[Action], bots: &[bool]) -> Vec<Action> {
    let is_human = |seat: usize| !bots.get(seat).copied().unwrap_or(true);
    actions
        .iter()
        .filter(|action| {
            SurfaceTankAction::decode(action).is_some_and(|(owner, _)| is_human(owner.index()))
                || SurfaceWeaponAction::decode(action)
                    .is_some_and(|(owner, _)| is_human(owner.index()))
                || SurfaceSortieAction::decode(action)
                    .is_some_and(|(owner, _)| is_human(owner.index()))
                || SurfaceWingAction::decode(action)
                    .is_some_and(|(owner, _)| is_human(owner.index()))
                || SurfaceMiningAction::decode(action).is_some_and(|(seat, _)| is_human(seat))
                || SurfaceImpactAction::decode(action)
                    .is_some_and(|(owner, _)| is_human(owner.index()))
        })
        .cloned()
        .collect()
}

impl ClientScenario for MaterialPilotClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &PILOT_REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return self.sortie.step(&[], dt);
        }
        let observation = self
            .sortie
            .state
            .flight_pilot_observation(1, self.brain.site_request());
        let mut actions = human_pilot_actions(actions);
        actions.extend(self.brain.intent(&observation).encode(PlayerId::PLAYER_2));
        self.sortie.step(&actions, dt)
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        human_pilot_actions(&self.sortie.map_input(input, benchmark))
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self
            .sortie
            .render_frames_with_camera(viewport, camera_override);
        pilot_hud(&mut frames, self.brain.label());
        frames
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl ClientScenario for MaterialCombatClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        if self.p1_brain.is_some() {
            &DUEL_REGISTRATION
        } else {
            &COMBAT_REGISTRATION
        }
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return self.sortie.step_with_provenance(&[], &[], dt);
        }
        let human_actions = human_seat_actions(actions, &self.bot_enabled);
        let mut bot_actions = Vec::new();
        if let Some(tactical) = &mut self.tactical {
            let (seat, owner) = if self.p1_brain.is_some() {
                (0, PlayerId::PLAYER_1)
            } else {
                (1, PlayerId::PLAYER_2)
            };
            if self.bot_enabled[seat] {
                let observation = self
                    .sortie
                    .state
                    .tactical_sortie_observation(seat, tactical.site_request());
                bot_actions.extend(tactical.intent(&observation).encode(owner));
            }
            if seat == 0 && self.bot_enabled[1] {
                let opponent = self
                    .sortie
                    .state
                    .combat_observation(1, self.brain.site_request());
                bot_actions.extend(self.brain.intent(&opponent).encode(PlayerId::PLAYER_2));
            }
            return self
                .sortie
                .step_with_provenance(&human_actions, &bot_actions, dt);
        }
        if self.bot_enabled[0]
            && let Some(brain) = &mut self.p1_brain
        {
            let o = self
                .sortie
                .state
                .combat_observation(0, brain.site_request());
            bot_actions.extend(brain.intent(&o).encode(PlayerId::PLAYER_1));
        }
        if self.bot_enabled[1] {
            let observation = self
                .sortie
                .state
                .combat_observation(1, self.brain.site_request());
            bot_actions.extend(self.brain.intent(&observation).encode(PlayerId::PLAYER_2));
        }
        self.sortie
            .step_with_provenance(&human_actions, &bot_actions, dt)
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        if self.bot_enabled.iter().all(|&enabled| enabled) {
            return Vec::new();
        }
        human_seat_actions(&self.sortie.map_input(input, benchmark), &self.bot_enabled)
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self
            .sortie
            .render_frames_with_camera(viewport, camera_override);
        if let Some(tactical) = &self.tactical {
            let seat = if self.p1_brain.is_some() { 0 } else { 1 };
            pilot_hud_for(&mut frames, seat, tactical.label());
            if seat == 0 {
                pilot_hud(&mut frames, self.brain.label());
            }
        } else {
            pilot_hud(&mut frames, self.brain.label());
            if let Some(brain) = &self.p1_brain {
                pilot_hud_for(&mut frames, 0, brain.label());
            }
        }
        frames
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        let bots = self.bot_mask();
        let labels = self.bot_labels();
        Some(
            self.sortie
                .build_scene_state(self.registration().id, Some(&bots), Some(&labels)),
        )
    }
    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, super::SceneBrainError> {
        let (is_ship, seat) = self.sortie.parse_surface_actor_id(&request.actor)?;
        let actor_id = if is_ship {
            format!("spacewars.ship:{seat}")
        } else {
            format!("spacewars.pilot:{seat}")
        };
        let spec = request.brain.trim();
        let (controller, brain, note) = if spec.eq_ignore_ascii_case("human") {
            if is_ship {
                self.sortie.ship_brains[seat] = None;
            } else {
                self.sortie.on_foot_brains[seat] = None;
            }
            if let Some(flag) = self.sortie.last_human_override.get_mut(seat) {
                *flag = false;
            }
            if seat < self.bot_enabled.len() {
                self.bot_enabled[seat] = false;
            }
            self.sortie.state.release_seat_controls(seat);
            (
                spacewars_control::SceneActorController::Human,
                None,
                Some(format!("handed seat {seat} to human control")),
            )
        } else if crate::creature_brain_host::is_scripted_spec(spec) {
            if seat == 0 && self.p1_brain.is_none() {
                return Err(super::SceneBrainError::InvalidRequest(
                    "seat 0 has no scripted combat bot in spacewars-terrain-combat; use human or a C3 brain, or run spacewars-terrain-duel"
                        .into(),
                ));
            }
            if is_ship {
                self.sortie.ship_brains[seat] = None;
            } else {
                self.sortie.on_foot_brains[seat] = None;
            }
            if let Some(flag) = self.sortie.last_human_override.get_mut(seat) {
                *flag = false;
            }
            if seat < self.bot_enabled.len() {
                self.bot_enabled[seat] = true;
            }
            self.sortie.state.release_seat_controls(seat);
            let label = self
                .bot_labels()
                .get(seat)
                .cloned()
                .filter(|s| !s.is_empty());
            (
                spacewars_control::SceneActorController::Scripted,
                label,
                Some(format!("handed {actor_id} to scripted combat bot")),
            )
        } else {
            let (_, controller, brain, note) = self.sortie.swap_surface_brain(request)?;
            (controller, brain, note)
        };
        Ok(spacewars_control::SceneBrainResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: actor_id,
            controller,
            brain,
            note,
            state: self.scene_state().expect("combat scene state"),
        })
    }
    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, super::SceneBrainError> {
        let (actor, lease, note) = self.sortie.direct_surface_scene(request)?;
        Ok(spacewars_control::SceneDirectResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor,
            lease,
            note,
            state: self.scene_state().expect("combat scene state"),
        })
    }
    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, super::SceneBrainError> {
        let cleared = self.sortie.clear_surface_leases(request.actor.as_deref())?;
        Ok(spacewars_control::SceneClearResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            cleared,
            state: self.scene_state().expect("combat scene state"),
        })
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn pilot_hud(frames: &mut [RenderFrame], label: &str) {
    pilot_hud_for(frames, 1, label);
}
fn pilot_hud_for(frames: &mut [RenderFrame], player: usize, label: &str) {
    if hud::bot_diagnostics_enabled() {
        hud::append_bot_diagnostic(frames, player, label);
    }
}

impl ClientScenario for MaterialRecoveryClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &RECOVERY_REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() {
            return self.sortie.step(&[], dt);
        }
        let observation = self
            .sortie
            .state
            .recovery_task_observation(1, self.brain.site_request());
        let mut actions = human_pilot_actions(actions);
        actions.extend(self.brain.intent(&observation).encode(PlayerId::PLAYER_2));
        // The demonstration schedules the hazard. The policy sees the same
        // damage/recovery observations as any future match bot would receive.
        let strike = !self.strike_sent && self.brain.telemetry().flight.completed_tick.is_some();
        self.strike_sent |= strike;
        actions.push(
            SurfaceImpactAction {
                held: strike,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_2),
        );
        self.sortie.step(&actions, dt)
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        human_pilot_actions(&self.sortie.map_input(input, benchmark))
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self
            .sortie
            .render_frames_with_camera(viewport, camera_override);
        pilot_hud(&mut frames, self.brain.label());
        frames
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn create_material(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    if !mode.is_benchmark()
        && let Some(trial) = siege::Trial::from_env(seed)
    {
        return Ok(Box::new(trial));
    }
    Ok(Box::new(
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material(
            seed,
            settings.surface_expedition.players.count(),
        ))
        .with_settings_brains(settings),
    ))
}

fn create_expedition(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_expedition(
            seed,
            settings.surface_expedition.players.count(),
        ))
        .with_settings_brains(settings),
    ))
}

fn create(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init(
            SurfaceMotionPreset::default(),
            seed,
        ))
        .with_settings_brains(settings),
    ))
}

fn create_orbit(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init(
            SurfaceMotionPreset::Orbit,
            seed,
        ))
        .with_settings_brains(settings),
    ))
}

fn create_generated(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(SurfaceSortieClientScenario::new(
        SurfaceSortieScenario::init(SurfaceMotionPreset::Generated, seed),
    )))
}

fn create_world(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init(
            SurfaceMotionPreset::GeneratedSurfaceV1,
            seed,
        ))
        .with_settings_brains(settings),
    ))
}

impl ClientScenario for SurfaceSortieClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        if self.tour.is_some() {
            return &RETURN_REGISTRATION;
        }
        if self.state.is_grip_trial() {
            return &GRIP_REGISTRATION;
        }
        if self.state.is_field_build_trial() {
            return &FIELD_BUILD_REGISTRATION;
        }
        if self.state.is_workshop_trial() {
            return &WORKSHOP_REGISTRATION;
        }
        if self.auto_escape {
            return &ESCAPE_AUTO_REGISTRATION;
        }
        if self.state.is_escape_trial() {
            return &ESCAPE_REGISTRATION;
        }
        if self.auto_foundry {
            return &FOUNDRY_AUTO_REGISTRATION;
        }
        if self.state.is_foundry_trial() {
            return &FOUNDRY_REGISTRATION;
        }
        if self.auto_scratch_pad {
            return &SCRATCH_PAD_AUTO_REGISTRATION;
        }
        if self.state.is_scratch_pad_trial() {
            return &SCRATCH_PAD_REGISTRATION;
        }
        if self.auto_isru_rescue {
            return &ISRU_RESCUE_AUTO_REGISTRATION;
        }
        if self.state.is_isru_rescue_trial() {
            return &ISRU_RESCUE_REGISTRATION;
        }
        if self.auto_field_rescue {
            return &FIELD_RESCUE_AUTO_REGISTRATION;
        }
        if self.state.is_field_rescue_trial() {
            return &FIELD_RESCUE_REGISTRATION;
        }
        if self.auto_rendezvous {
            return &RENDEZVOUS_AUTO_REGISTRATION;
        }
        if self.state.is_crewed_rendezvous_trial() {
            return &RENDEZVOUS_REGISTRATION;
        }
        if self.auto_crewed_escape {
            return &CREWED_ESCAPE_AUTO_REGISTRATION;
        }
        if self.state.is_crewed_escape_trial() {
            return &CREWED_ESCAPE_REGISTRATION;
        }
        if self.state.is_launch_trial() {
            return &LAUNCH_REGISTRATION;
        }
        if self.tank_control_lab {
            return &TANK_CONTROL_REGISTRATION;
        }
        if let Some(surface) = self.state.surface_comparison() {
            return match surface {
                scenario_spacewars::surface_sortie::comparison::TerrainSurface::Blocks => {
                    &SURFACE_BLOCKS_REGISTRATION
                }
                scenario_spacewars::surface_sortie::comparison::TerrainSurface::Contour => {
                    &SURFACE_CONTOUR_REGISTRATION
                }
                scenario_spacewars::surface_sortie::comparison::TerrainSurface::Interpolated => {
                    &SURFACE_ROUND_REGISTRATION
                }
            };
        }
        if self.state.has_material_ground() {
            return &TERRAIN_REGISTRATION;
        }
        if self.state.travel_enabled() {
            return &EXPEDITION_REGISTRATION;
        }
        match self.state.motion_preset() {
            SurfaceMotionPreset::Orbit => &ORBIT_REGISTRATION,
            SurfaceMotionPreset::Generated => &GENERATED_REGISTRATION,
            SurfaceMotionPreset::GeneratedSurfaceV1 => &WORLD_REGISTRATION,
            _ => &REGISTRATION,
        }
    }
    fn tick_model(&self) -> TickModel {
        SurfaceSortieScenario::tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        self.step_with_provenance(actions, &[], dt)
    }
    fn map_input(&self, input: &mut ClientInput, _benchmark: bool) -> Vec<Action> {
        self.controls().actions(input, &self.surface_keys())
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.frames_for_view(viewport, true)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let all: Vec<usize> = (0..self.state.player_count()).collect();
        self.frames_for_seats_with_storage_and_camera(
            viewport,
            &all,
            true,
            None,
            false,
            camera_override,
        )
    }
    fn native_player_panes(
        &self,
        viewport: Viewport,
    ) -> Option<Vec<(engine_common::Camera2, Viewport)>> {
        let all: Vec<usize> = (0..self.state.player_count()).collect();
        Some(self.native_player_panes_for_seats(viewport, &all))
    }
    fn render_frames_reference(&self, viewport: Viewport) -> Option<Vec<RenderFrame>> {
        Some(self.frames_for_view(viewport, false))
    }
    fn render_frames_pooled(
        &self,
        viewport: Viewport,
        points: &mut engine_common::RenderPointPool,
    ) -> Option<Vec<RenderFrame>> {
        Some(self.frames_with_storage(viewport, true, Some(points), crate::gpu_scene::requested()))
    }
    fn runtime_diagnostics(&self) -> String {
        let mut text = String::new();
        if let Some(tour) = &self.tour {
            text.push_str(&tour.diagnostics());
        }
        if let Some(launcher) = self.launcher {
            text.push_str(&format!("launcher_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.crew_launcher {
            text.push_str(&format!("crew_launcher_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.rendezvous_launcher {
            text.push_str(&format!("rendezvous_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.field_rescue_launcher {
            text.push_str(&format!("field_rescue_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.isru_rescue_launcher {
            text.push_str(&format!("isru_rescue_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.scratch_pad_launcher {
            text.push_str(&format!("scratch_pad_stage={:?}\n", launcher.stage()));
        }
        if let Some(launcher) = self.foundry_launcher {
            text.push_str(&format!("foundry_stage={:?}\n", launcher.stage()));
        }
        for player in 0..self.state.player_count() {
            let seat = player + 1;
            if let Some(Some(brain)) = self.ship_brains.get(player) {
                text.push_str(&format!(
                    "ship_p{seat}_brain={}\nship_p{seat}_brain_decisions={}\n",
                    brain.driver.slug(),
                    brain.decisions,
                ));
            }
            let Some(pilot) = self.state.spaceling_snapshot(player) else {
                text.push_str(&format!("spaceling_p{seat}_present=false\n"));
                continue;
            };
            text.push_str(&format!(
                "spaceling_p{seat}_present=true\nspaceling_p{seat}_balance={:?}\nspaceling_p{seat}_grounded={}\nspaceling_p{seat}_contacts={}\nspaceling_p{seat}_needs_get_up={}\nspaceling_p{seat}_get_up_attempts={}\nspaceling_p{seat}_get_up_result={:?}\nspaceling_p{seat}_motion={:?}\nspaceling_p{seat}_up={:?}\nspaceling_p{seat}_support={:?}\n",
                pilot.balance, pilot.grounded(), pilot.contacts, pilot.needs_get_up(),
                pilot.get_up_attempts, pilot.get_up_result, pilot.motion, pilot.up, pilot.support,
            ));
            if let Some(Some(brain)) = self.on_foot_brains.get(player) {
                text.push_str(&format!(
                    "spaceling_p{seat}_brain={}\nspaceling_p{seat}_brain_decisions={}\n",
                    brain.driver.slug(),
                    brain.decisions,
                ));
            }
        }
        text
    }
    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::PlayerViewsWithMinimaps
    }

    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        Some(self.build_scene_state(self.registration().id, None, None))
    }

    fn snapshot_leases(&self) -> Option<crate::director::LeaseTable> {
        Some(self.leases.clone())
    }

    fn restore_leases(&mut self, leases: crate::director::LeaseTable) {
        self.leases = leases;
    }

    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, super::SceneBrainError> {
        let (actor, controller, brain, note) = self.swap_surface_brain(request)?;
        Ok(spacewars_control::SceneBrainResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor,
            controller,
            brain,
            note,
            state: self.build_scene_state(self.registration().id, None, None),
        })
    }

    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, super::SceneBrainError> {
        let (actor, lease, note) = self.direct_surface_scene(request)?;
        Ok(spacewars_control::SceneDirectResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor,
            lease,
            note,
            state: self.build_scene_state(self.registration().id, None, None),
        })
    }

    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, super::SceneBrainError> {
        let cleared = self.clear_surface_leases(request.actor.as_deref())?;
        Ok(spacewars_control::SceneClearResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            cleared,
            state: self.build_scene_state(self.registration().id, None, None),
        })
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl SurfaceSortieClientScenario {
    fn new(state: SurfaceSortieState) -> Self {
        let cameras = (0..state.player_count())
            .map(|player| {
                camera::PlayerCamera::new(SurfaceSortieScenario::camera_target(
                    &state, player, false,
                ))
            })
            .collect();
        let player_count = state.player_count();
        Self {
            state,
            cameras,
            starfield: None,
            tank_control_lab: false,
            auto_escape: false,
            auto_crewed_escape: false,
            auto_rendezvous: false,
            auto_field_rescue: false,
            auto_isru_rescue: false,
            auto_scratch_pad: false,
            auto_foundry: false,
            launcher: None,
            crew_launcher: None,
            rendezvous_launcher: None,
            field_rescue_launcher: None,
            isru_rescue_launcher: None,
            scratch_pad_launcher: None,
            foundry_launcher: None,
            tour: None,
            on_foot_brains: (0..player_count).map(|_| None).collect(),
            ship_brains: (0..player_count).map(|_| None).collect(),
            last_human_override: vec![false; player_count],
            leases: crate::director::LeaseTable::default(),
        }
    }

    fn new_auto_escape(state: SurfaceSortieState) -> Self {
        let launcher = state.launch_controller();
        let mut host = Self::new(state);
        host.auto_escape = true;
        host.launcher = launcher;
        host
    }

    fn new_auto_crewed_escape(state: SurfaceSortieState) -> Self {
        let crew_launcher = state.crew_launch_controller();
        let mut host = Self::new(state);
        host.auto_crewed_escape = true;
        host.crew_launcher = crew_launcher;
        host
    }

    fn new_auto_rendezvous(state: SurfaceSortieState) -> Self {
        let rendezvous_launcher = state.rendezvous_controller();
        let mut host = Self::new(state);
        host.auto_rendezvous = true;
        host.rendezvous_launcher = rendezvous_launcher;
        host
    }

    fn new_auto_field_rescue(state: SurfaceSortieState) -> Self {
        let field_rescue_launcher = state.field_rescue_controller();
        let mut host = Self::new(state);
        host.auto_field_rescue = true;
        host.field_rescue_launcher = field_rescue_launcher;
        host
    }

    fn new_auto_isru_rescue(state: SurfaceSortieState) -> Self {
        let isru_rescue_launcher = state.isru_rescue_controller();
        let mut host = Self::new(state);
        host.auto_isru_rescue = true;
        host.isru_rescue_launcher = isru_rescue_launcher;
        host
    }

    fn new_auto_scratch_pad(state: SurfaceSortieState) -> Self {
        let scratch_pad_launcher = state.scratch_pad_controller();
        let mut host = Self::new(state);
        host.auto_scratch_pad = true;
        host.scratch_pad_launcher = scratch_pad_launcher;
        host
    }

    fn new_auto_foundry(state: SurfaceSortieState) -> Self {
        let foundry_launcher = state.foundry_controller();
        let mut host = Self::new(state);
        host.auto_foundry = true;
        host.foundry_launcher = foundry_launcher;
        host
    }

    fn with_settings_brains(self, settings: &Settings) -> Self {
        let pilot_driver = crate::creature_brain_host::resolve_live_driver(
            settings.creature_brains.surface_pilot_brain.as_deref(),
            crate::creature_brain_host::ENV_SURFACE_PILOT_BRAIN,
            BodyProfile::spaceling(),
        );
        let ship_driver = crate::creature_brain_host::resolve_live_driver(
            settings.creature_brains.spacewars_ship_brain.as_deref(),
            crate::creature_brain_host::ENV_SPACEWARS_SHIP_BRAIN,
            BodyProfile::ship(),
        );
        self.with_on_foot_brain(pilot_driver)
            .with_ship_brain(ship_driver)
    }

    fn with_on_foot_brain(mut self, driver: Option<LiveCreatureDriver>) -> Self {
        if let Some(template) = driver {
            self.on_foot_brains = (0..self.state.player_count())
                .map(|_| SurfaceOnFootBrain::new(template.clone(), &self.state))
                .collect();
        }
        self
    }

    fn with_ship_brain(mut self, driver: Option<LiveCreatureDriver>) -> Self {
        if let Some(template) = driver {
            self.ship_brains = (0..self.state.player_count())
                .map(|_| SurfaceShipBrain::new(template.clone(), &self.state))
                .collect();
        }
        self
    }

    fn has_active_c3_brain(&self, seat: usize) -> bool {
        match self.state.location(seat) {
            PilotLocation::Aboard(_) => {
                self.ship_brains.get(seat).is_some_and(Option::is_some)
                    && self.state.can_drive_ship_c3(seat)
            }
            PilotLocation::OnFoot => {
                self.on_foot_brains.get(seat).is_some_and(Option::is_some)
                    && self.state.pilot_alive(seat)
            }
            PilotLocation::InTank(_) => false,
        }
    }

    /// Steps the sortie keeping human input provenance distinct from
    /// autonomous MissionBot actions (N1) and ensuring active director leases
    /// outrank autonomous demo/launcher controllers (B10).
    pub(super) fn step_with_provenance(
        &mut self,
        human_actions: &[Action],
        bot_actions: &[Action],
        dt: Duration,
    ) -> StepResult {
        let has_executing_lease =
            (0..self.state.player_count()).any(|s| self.has_active_director_lease(s));
        let automatic;
        let launcher_actions;
        let field_actions;
        let brain_actions;
        let combined_actions;
        let actions = if !dt.is_zero() && !has_executing_lease && self.tour.is_some() {
            let Some(action) = self.tour_action(human_actions) else {
                return StepResult::default();
            };
            automatic = [action];
            &automatic[..]
        } else if !dt.is_zero() && !has_executing_lease && self.launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.launcher = None;
                human_actions
            } else if let Some(auto) = self
                .launcher
                .as_mut()
                .and_then(|launcher| self.state.launcher_actions(launcher))
            {
                launcher_actions = auto;
                &launcher_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.crew_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.crew_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .crew_launcher
                .as_mut()
                .and_then(|launcher| self.state.crew_launcher_actions(launcher))
            {
                launcher_actions = auto;
                &launcher_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.foundry_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.foundry_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .foundry_launcher
                .as_mut()
                .and_then(|launcher| self.state.foundry_actions(launcher))
            {
                field_actions = auto;
                &field_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.scratch_pad_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.scratch_pad_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .scratch_pad_launcher
                .as_mut()
                .and_then(|launcher| self.state.scratch_pad_actions(launcher))
            {
                field_actions = auto;
                &field_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.isru_rescue_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.isru_rescue_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .isru_rescue_launcher
                .as_mut()
                .and_then(|launcher| self.state.isru_rescue_actions(launcher))
            {
                field_actions = auto;
                &field_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.field_rescue_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.field_rescue_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .field_rescue_launcher
                .as_mut()
                .and_then(|launcher| self.state.field_rescue_actions(launcher))
            {
                field_actions = auto;
                &field_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero() && !has_executing_lease && self.rendezvous_launcher.is_some() {
            if manual_override_requested(human_actions) {
                self.rendezvous_launcher = None;
                human_actions
            } else if let Some(auto) = self
                .rendezvous_launcher
                .as_mut()
                .and_then(|launcher| self.state.rendezvous_launcher_actions(launcher))
            {
                launcher_actions = auto;
                &launcher_actions[..]
            } else {
                human_actions
            }
        } else if !dt.is_zero()
            && (self.on_foot_brains.iter().any(Option::is_some)
                || self.ship_brains.iter().any(Option::is_some)
                || !self.leases.is_empty())
        {
            brain_actions = self.merge_creature_brain_actions(human_actions, bot_actions);
            &brain_actions[..]
        } else if !bot_actions.is_empty() {
            let mut all = Vec::with_capacity(human_actions.len() + bot_actions.len());
            all.extend_from_slice(human_actions);
            all.extend_from_slice(bot_actions);
            combined_actions = all;
            &combined_actions[..]
        } else {
            human_actions
        };
        let tick = self.state.tick();
        let result = SurfaceSortieScenario::step(&mut self.state, actions, dt);
        if !dt.is_zero() && !self.leases.is_empty() {
            self.reconcile_post_step_leases();
        }
        // Pause and completed rounds do not advance presentation history.
        if self.state.tick() != tick {
            for (player, camera) in self.cameras.iter_mut().enumerate() {
                let viewed = self.state.spectate_target(player).unwrap_or(player);
                let target = SurfaceSortieScenario::camera_target(
                    &self.state,
                    viewed,
                    camera.framed_opponent,
                );
                camera.advance(target, dt);
            }
        }
        result
    }

    fn has_active_director_lease(&self, seat: usize) -> bool {
        match self.state.location(seat) {
            PilotLocation::Aboard(_) => self
                .leases
                .get(&format!("spacewars.ship:{seat}"))
                .is_some_and(crate::director::ActiveLease::is_executing),
            PilotLocation::OnFoot => self
                .leases
                .get(&format!("spacewars.pilot:{seat}"))
                .is_some_and(crate::director::ActiveLease::is_executing),
            PilotLocation::InTank(_) => false,
        }
    }

    fn direct_surface_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<(String, spacewars_control::SceneLeaseStatus, Option<String>), super::SceneBrainError>
    {
        use spacewars_control::DirectorDirective;
        request
            .goal
            .validate()
            .map_err(|e| super::SceneBrainError::InvalidRequest(e.to_string()))?;
        let (is_ship, seat) = self.parse_surface_actor_id(&request.actor)?;
        let directive = request.goal.directive;
        let supported = if is_ship {
            matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::LandOn
                    | DirectorDirective::Engage
                    | DirectorDirective::Escort
                    | DirectorDirective::ExitShip
            )
        } else {
            matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Dwell
                    | DirectorDirective::Grip
                    | DirectorDirective::BoardShip
            )
        };
        if !supported {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "directive {:?} is not supported on {}",
                directive.as_str(),
                if is_ship {
                    "spacewars.ship"
                } else {
                    "spacewars.pilot"
                }
            )));
        }
        let actor_id = if is_ship {
            format!("spacewars.ship:{seat}")
        } else {
            format!("spacewars.pilot:{seat}")
        };
        let snap = self.state.scene_snapshot();
        let self_pos = snap
            .seats
            .get(seat)
            .map(|s| if is_ship { s.ship_pos } else { s.pilot_pos });
        let lease = self
            .leases
            .set(actor_id.clone(), request.goal.clone(), self_pos);
        // Evaluate initial immediate status (e.g. already landed/boarded or target missing).
        self.evaluate_surface_lease_status(is_ship, seat, &snap);
        let status = self.leases.status(&actor_id).unwrap_or(lease);
        let note = match status.status.as_str() {
            "arrived" => Some("goal already satisfied".into()),
            "blocked" => Some("goal currently blocked by actor state".into()),
            "target_lost" => Some("target not currently present in scene".into()),
            _ => None,
        };
        Ok((actor_id, status, note))
    }

    fn clear_surface_leases(
        &mut self,
        actor: Option<&str>,
    ) -> Result<Vec<String>, super::SceneBrainError> {
        let cleared = if let Some(raw) = actor {
            let trimmed = raw.trim();
            if trimmed == "spacewars.ship" || trimmed == "spacewars.pilot" {
                self.leases.clear(Some(trimmed))
            } else {
                let (is_ship, seat) = self.parse_surface_actor_id(trimmed)?;
                let id = if is_ship {
                    format!("spacewars.ship:{seat}")
                } else {
                    format!("spacewars.pilot:{seat}")
                };
                self.leases.clear(Some(&id))
            }
        } else {
            self.leases.clear(None)
        };
        for entry in &cleared {
            if !entry.human_overridden
                && let Ok((_, seat)) = self.parse_surface_actor_id(&entry.actor)
                && !self.last_human_override.get(seat).copied().unwrap_or(false)
            {
                self.state.release_seat_controls(seat);
            }
        }
        Ok(cleared.into_iter().map(|e| e.actor).collect())
    }

    fn resolve_surface_target(
        &self,
        snap: &scenario_spacewars::surface_sortie::SurfaceSceneSnapshot,
        seat: usize,
        actor_pos: Vec2,
        target: &spacewars_control::DirectorTarget,
        latched_self: Option<[f32; 2]>,
    ) -> Option<ResolvedSurfaceTarget> {
        use spacewars_control::DirectorTarget;
        match target {
            DirectorTarget::Point { pos } => {
                Some((Vec2::new(pos[0], pos[1]), Vec2::ZERO, None, None, None))
            }
            DirectorTarget::SelfPos => {
                let p = latched_self.map_or(actor_pos, |[x, y]| Vec2::new(x, y));
                Some((p, Vec2::ZERO, None, None, None))
            }
            DirectorTarget::Planet { id } => {
                let planet = snap.planets.iter().find(|p| p.id == *id)?;
                Some((
                    Vec2::new(planet.pos[0], planet.pos[1]),
                    Vec2::new(planet.vel[0], planet.vel[1]),
                    None,
                    Some(planet.id),
                    Some(planet.radius),
                ))
            }
            // Strictly neutral (unowned) planets only.
            DirectorTarget::NearestUnownedPlanet => {
                let _ = seat;
                let planet = snap
                    .planets
                    .iter()
                    .filter(|p| p.owner.is_none())
                    .min_by(|a, b| {
                        let da = (Vec2::new(a.pos[0], a.pos[1]) - actor_pos).length_squared();
                        let db = (Vec2::new(b.pos[0], b.pos[1]) - actor_pos).length_squared();
                        da.total_cmp(&db)
                    })?;
                Some((
                    Vec2::new(planet.pos[0], planet.pos[1]),
                    Vec2::new(planet.vel[0], planet.vel[1]),
                    None,
                    Some(planet.id),
                    Some(planet.radius),
                ))
            }
            DirectorTarget::Actor { id } => {
                let (target_is_ship, target_seat) = self.parse_surface_actor_id(id).ok()?;
                let seat_info = snap.seats.get(target_seat)?;
                if target_is_ship {
                    if !seat_info.ship_alive {
                        return None;
                    }
                    Some((
                        Vec2::new(seat_info.ship_pos[0], seat_info.ship_pos[1]),
                        Vec2::new(seat_info.ship_vel[0], seat_info.ship_vel[1]),
                        Some(seat_info.ship_health),
                        None,
                        None,
                    ))
                } else {
                    if !seat_info.pilot_alive {
                        return None;
                    }
                    Some((
                        Vec2::new(seat_info.pilot_pos[0], seat_info.pilot_pos[1]),
                        Vec2::new(seat_info.pilot_vel[0], seat_info.pilot_vel[1]),
                        seat_info.pilot_health,
                        None,
                        None,
                    ))
                }
            }
            DirectorTarget::Digit { .. }
            | DirectorTarget::Exit { .. }
            | DirectorTarget::Floor { .. } => None,
        }
    }

    fn evaluate_surface_lease_status(
        &mut self,
        is_ship: bool,
        seat: usize,
        snap: &scenario_spacewars::surface_sortie::SurfaceSceneSnapshot,
    ) {
        use crate::director::LeaseEvalStatus;
        use spacewars_control::{DirectorDirective, DirectorTarget};
        let id = if is_ship {
            format!("spacewars.ship:{seat}")
        } else {
            format!("spacewars.pilot:{seat}")
        };
        let Some(lease) = self.leases.get(&id).cloned() else {
            return;
        };
        let Some(seat_info) = snap.seats.get(seat) else {
            self.leases.set_status(&id, LeaseEvalStatus::Blocked);
            return;
        };
        if is_ship {
            if lease.goal.directive == DirectorDirective::ExitShip {
                if seat_info.location == PilotLocation::OnFoot {
                    self.leases.set_status(&id, LeaseEvalStatus::Arrived);
                } else if !seat_info.ship_alive {
                    self.leases.set_status(&id, LeaseEvalStatus::Blocked);
                } else if matches!(
                    lease.goal.target,
                    DirectorTarget::Planet { .. } | DirectorTarget::NearestUnownedPlanet
                ) {
                    let pos = Vec2::new(seat_info.ship_pos[0], seat_info.ship_pos[1]);
                    if self
                        .resolve_surface_target(
                            snap,
                            seat,
                            pos,
                            &lease.goal.target,
                            lease.latched_self_pos,
                        )
                        .is_some()
                    {
                        self.leases.set_status(&id, LeaseEvalStatus::Active);
                    } else {
                        self.leases.set_status(&id, LeaseEvalStatus::TargetLost);
                    }
                } else if seat_info.ship_landing_phase
                    == scenario_spacewars::surface_sortie::LandingPhase::Landed
                {
                    self.leases.set_status(&id, LeaseEvalStatus::Active);
                } else {
                    self.leases.set_status(&id, LeaseEvalStatus::Blocked);
                }
                return;
            }
            if !seat_info.ship_alive || !matches!(seat_info.location, PilotLocation::Aboard(_)) {
                self.leases.set_status(&id, LeaseEvalStatus::Blocked);
                return;
            }
            let pos = Vec2::new(seat_info.ship_pos[0], seat_info.ship_pos[1]);
            let Some((tpos, _, _, _, prad)) = self.resolve_surface_target(
                snap,
                seat,
                pos,
                &lease.goal.target,
                lease.latched_self_pos,
            ) else {
                self.leases.set_status(&id, LeaseEvalStatus::TargetLost);
                return;
            };
            let arrived = match lease.goal.directive {
                DirectorDirective::LandOn => {
                    seat_info.ship_landing_phase
                        == scenario_spacewars::surface_sortie::LandingPhase::Landed
                        && (pos - tpos).length() <= prad.unwrap_or(0.0) + 20.0
                }
                DirectorDirective::GoTo | DirectorDirective::Hold => {
                    (pos - tpos).length() <= lease.arrival_radius(8.0)
                }
                _ => false,
            };
            self.leases.set_status(
                &id,
                if arrived {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                },
            );
        } else {
            if lease.goal.directive == DirectorDirective::BoardShip {
                if matches!(seat_info.location, PilotLocation::Aboard(_)) {
                    self.leases.set_status(&id, LeaseEvalStatus::Arrived);
                } else if self.state.ship_access_position(seat).is_none() || !seat_info.pilot_alive
                {
                    self.leases.set_status(&id, LeaseEvalStatus::Blocked);
                } else {
                    self.leases.set_status(&id, LeaseEvalStatus::Active);
                }
                return;
            }
            if seat_info.location != PilotLocation::OnFoot || !seat_info.pilot_alive {
                self.leases.set_status(&id, LeaseEvalStatus::Blocked);
                return;
            }
            let pos = Vec2::new(seat_info.pilot_pos[0], seat_info.pilot_pos[1]);
            let Some((tpos, _, _, _, _)) = self.resolve_surface_target(
                snap,
                seat,
                pos,
                &lease.goal.target,
                lease.latched_self_pos,
            ) else {
                self.leases.set_status(&id, LeaseEvalStatus::TargetLost);
                return;
            };
            let want_grip = lease.goal.directive == DirectorDirective::Grip;
            let is_dwell = lease.goal.directive == DirectorDirective::Dwell;
            let arrived = !is_dwell
                && (pos - tpos).length() <= lease.arrival_radius(2.0)
                && (!want_grip || self.state.pilot_gripping(seat));
            self.leases.set_status(
                &id,
                if arrived {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                },
            );
        }
    }

    fn reconcile_post_step_leases(&mut self) {
        use crate::director::LeaseEvalStatus;
        use spacewars_control::DirectorDirective;
        for seat in 0..self.state.player_count() {
            let loc = self.state.location(seat);
            let human_override = self.last_human_override.get(seat).copied().unwrap_or(false);
            let ship_id = format!("spacewars.ship:{seat}");
            if let Some(lease) = self.leases.get_mut(&ship_id)
                && lease.goal.directive == DirectorDirective::ExitShip
                && loc == PilotLocation::OnFoot
                && lease.status != LeaseEvalStatus::Arrived
            {
                lease.status = LeaseEvalStatus::Arrived;
                lease.transfer_edge_sent = false;
                if !human_override {
                    // Release the `interact_held` edge pulse so `controls_armed` rearms cleanly.
                    self.state.release_seat_controls(seat);
                }
            }
            let pilot_id = format!("spacewars.pilot:{seat}");
            if let Some(lease) = self.leases.get_mut(&pilot_id)
                && lease.goal.directive == DirectorDirective::BoardShip
                && matches!(loc, PilotLocation::Aboard(_))
                && lease.status != LeaseEvalStatus::Arrived
            {
                lease.status = LeaseEvalStatus::Arrived;
                lease.transfer_edge_sent = false;
                if !human_override {
                    self.state.release_seat_controls(seat);
                }
            }
        }
        self.leases.sync_completed_leases(self.state.tick());
        let expired = self.leases.tick_all();
        for entry in expired {
            if !entry.human_overridden
                && let Ok((_, seat)) = self.parse_surface_actor_id(&entry.actor)
                && !self.last_human_override.get(seat).copied().unwrap_or(false)
            {
                self.state.release_seat_controls(seat);
            }
        }
    }

    fn parse_surface_actor_id(&self, raw: &str) -> Result<(bool, usize), super::SceneBrainError> {
        let trimmed = raw.trim();
        let (is_ship, seat_str) = if let Some(rest) = trimmed.strip_prefix("spacewars.ship:") {
            (true, rest)
        } else if let Some(rest) = trimmed.strip_prefix("spacewars.pilot:") {
            (false, rest)
        } else {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown Spacewars actor {trimmed:?}; expected \"spacewars.ship:<seat>\" or \"spacewars.pilot:<seat>\""
            )));
        };
        let seat: usize = seat_str.parse().map_err(|_| {
            super::SceneBrainError::InvalidRequest(format!(
                "invalid seat index in actor {trimmed:?}"
            ))
        })?;
        if seat >= self.state.player_count() {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "seat {seat} out of range (scenario has {} seats)",
                self.state.player_count()
            )));
        }
        Ok((is_ship, seat))
    }

    fn swap_surface_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<
        (
            String,
            spacewars_control::SceneActorController,
            Option<String>,
            Option<String>,
        ),
        super::SceneBrainError,
    > {
        let (is_ship, seat) = self.parse_surface_actor_id(&request.actor)?;
        let actor_id = if is_ship {
            format!("spacewars.ship:{seat}")
        } else {
            format!("spacewars.pilot:{seat}")
        };
        let spec = request.brain.trim();
        if spec.eq_ignore_ascii_case("human") || crate::creature_brain_host::is_scripted_spec(spec)
        {
            if is_ship {
                self.ship_brains[seat] = None;
            } else {
                self.on_foot_brains[seat] = None;
            }
            if let Some(flag) = self.last_human_override.get_mut(seat) {
                *flag = false;
            }
            self.state.release_seat_controls(seat);
            return Ok((
                actor_id,
                spacewars_control::SceneActorController::Human,
                None,
                Some("cleared C3 brain".into()),
            ));
        }
        let (task, body) = if is_ship {
            (
                Some(engine_common::CreatureTask::SpacewarsShip),
                BodyProfile::ship(),
            )
        } else {
            (
                Some(engine_common::CreatureTask::Spaceling),
                BodyProfile::spaceling(),
            )
        };
        let driver = crate::creature_brain_host::resolve_explicit_driver(spec, task, body)
            .map_err(super::SceneBrainError::InvalidRequest)?
            .ok_or_else(|| {
                super::SceneBrainError::InvalidRequest("brain specifier resolved to none".into())
            })?;
        let slug = driver.slug().to_owned();
        if is_ship {
            let host = SurfaceShipBrain::new(driver, &self.state).ok_or_else(|| {
                super::SceneBrainError::ActionUnavailable(
                    "failed to build ship polar sensor".into(),
                )
            })?;
            self.ship_brains[seat] = Some(host);
        } else {
            let host = SurfaceOnFootBrain::new(driver, &self.state).ok_or_else(|| {
                super::SceneBrainError::ActionUnavailable(
                    "failed to build pilot polar sensor".into(),
                )
            })?;
            self.on_foot_brains[seat] = Some(host);
        }
        if let Some(flag) = self.last_human_override.get_mut(seat) {
            *flag = false;
        }
        self.state.release_seat_controls(seat);
        Ok((
            actor_id,
            spacewars_control::SceneActorController::C3,
            Some(slug),
            Some("applied live C3 brain".into()),
        ))
    }

    fn build_scene_state(
        &self,
        scenario_id: &str,
        bots: Option<&[bool; scenario_spacewars::MAX_SPACEWARS_SEATS]>,
        bot_labels: Option<&[String]>,
    ) -> spacewars_control::SceneState {
        let snap = self.state.scene_snapshot();
        let planets = snap
            .planets
            .iter()
            .map(|p| spacewars_control::ScenePlanetSummary {
                id: p.id,
                pos: p.pos,
                vel: p.vel,
                radius: p.radius,
                owner: p.owner,
                flag_pos: p.flag_pos,
            })
            .collect();
        let mut scores = Vec::with_capacity(snap.seats.len());
        let mut actors = Vec::with_capacity(snap.seats.len() * 2);
        for seat_info in &snap.seats {
            let seat = seat_info.seat;
            scores.push(spacewars_control::SceneSeatScore {
                seat,
                side: seat_info.side,
                owned_planets: seat_info.owned_planets,
                alive: seat_info.pilot_alive,
            });
            let is_bot = bots.is_some_and(|b| b.get(seat).copied().unwrap_or(false));
            let bot_label = bot_labels
                .and_then(|labels| labels.get(seat))
                .filter(|label| !label.is_empty())
                .cloned();

            let ship_posture = if !seat_info.ship_alive {
                "destroyed"
            } else {
                let aboard = matches!(seat_info.location, PilotLocation::Aboard(_));
                let landed = seat_info.ship_landing_phase
                    == scenario_spacewars::surface_sortie::LandingPhase::Landed;
                match (seat_info.ship_form, aboard, landed) {
                    (scenario_spacewars::ShipForm::EscapePod, _, true) => "pod_landed",
                    (scenario_spacewars::ShipForm::EscapePod, _, false) => "pod_flying",
                    (scenario_spacewars::ShipForm::Ship, true, true) => "landed",
                    (scenario_spacewars::ShipForm::Ship, true, false) => "flying",
                    (scenario_spacewars::ShipForm::Ship, false, true) => "unmanned_landed",
                    (scenario_spacewars::ShipForm::Ship, false, false) => "unmanned_flying",
                }
            };
            let ship_id = format!("spacewars.ship:{seat}");
            let ship_lease_overridden = self
                .leases
                .get(&ship_id)
                .is_some_and(|l| l.human_overridden);
            let ship_lease_active = self.leases.get(&ship_id).filter(|l| l.is_executing());
            let human_override = self.last_human_override.get(seat).copied().unwrap_or(false);
            let ship_human_override = human_override || ship_lease_overridden;
            let ship_c3_installed = self
                .ship_brains
                .get(seat)
                .and_then(Option::as_ref)
                .map(|b| b.driver.slug().to_owned());
            let (ship_controller, ship_brain) = if ship_human_override {
                (
                    spacewars_control::SceneActorController::Human,
                    ship_c3_installed,
                )
            } else if seat_info.ship_available
                && let Some(slug) = ship_c3_installed
            {
                (spacewars_control::SceneActorController::C3, Some(slug))
            } else if ship_lease_active.is_some()
                && matches!(seat_info.location, PilotLocation::Aboard(_))
            {
                (
                    spacewars_control::SceneActorController::Scripted,
                    bot_label.clone().or_else(|| Some("scripted".into())),
                )
            } else if is_bot {
                (
                    spacewars_control::SceneActorController::Scripted,
                    bot_label.clone(),
                )
            } else {
                (
                    spacewars_control::SceneActorController::Human,
                    ship_c3_installed,
                )
            };
            let ship_goal = ship_lease_active
                .filter(|_| !ship_human_override)
                .and_then(|lease| {
                    let pos = Vec2::new(seat_info.ship_pos[0], seat_info.ship_pos[1]);
                    self.resolve_surface_target(
                        &snap,
                        seat,
                        pos,
                        &lease.goal.target,
                        lease.latched_self_pos,
                    )
                    .map(|(tpos, _, _, _, _)| {
                        spacewars_control::SceneGoalSummary {
                            kind: lease.goal.directive.as_str().into(),
                            pos: Some([tpos.x, tpos.y]),
                            label: Some(lease.goal.target.format_compact()),
                        }
                    })
                })
                .or_else(|| {
                    (ship_controller == spacewars_control::SceneActorController::C3)
                        .then_some(seat_info.ship_orders)
                        .flatten()
                        .and_then(|orders| {
                            if let Some(target) = orders.fire_target {
                                Some(spacewars_control::SceneGoalSummary {
                                    kind: "engage".into(),
                                    pos: Some([target.position.x, target.position.y]),
                                    label: None,
                                })
                            } else if orders.has_nav_goal {
                                Some(spacewars_control::SceneGoalSummary {
                                    kind: if orders.want_land { "land" } else { "navigate" }.into(),
                                    pos: Some([orders.nav_goal.x, orders.nav_goal.y]),
                                    label: None,
                                })
                            } else {
                                None
                            }
                        })
                });
            actors.push(spacewars_control::SceneActor {
                id: ship_id.clone(),
                kind: spacewars_control::SceneActorKind::Ship,
                seat: Some(seat),
                pos: seat_info.ship_pos,
                vel: seat_info.ship_vel,
                posture: ship_posture.into(),
                health: Some(seat_info.ship_health),
                energy: None,
                controller: ship_controller,
                brain: ship_brain,
                facing: None,
                saying: None,
                detail: None,
                current_goal: ship_goal,
                lease: self.leases.status(&ship_id),
            });

            let pilot_id = format!("spacewars.pilot:{seat}");
            let pilot_lease_overridden = self
                .leases
                .get(&pilot_id)
                .is_some_and(|l| l.human_overridden);
            let pilot_human_override = human_override || pilot_lease_overridden;
            let pilot_lease_active = self.leases.get(&pilot_id).filter(|l| l.is_executing());
            let pilot_c3_installed = self
                .on_foot_brains
                .get(seat)
                .and_then(Option::as_ref)
                .map(|b| b.driver.slug().to_owned());
            let (pilot_controller, pilot_brain) = if pilot_human_override {
                (
                    spacewars_control::SceneActorController::Human,
                    pilot_c3_installed,
                )
            } else if seat_info.pilot_alive
                && let Some(slug) = pilot_c3_installed
            {
                (spacewars_control::SceneActorController::C3, Some(slug))
            } else if pilot_lease_active.is_some()
                && seat_info.location == PilotLocation::OnFoot
                && seat_info.pilot_alive
            {
                (
                    spacewars_control::SceneActorController::Scripted,
                    bot_label.or_else(|| Some("scripted".into())),
                )
            } else if is_bot {
                (spacewars_control::SceneActorController::Scripted, bot_label)
            } else {
                (
                    spacewars_control::SceneActorController::Human,
                    pilot_c3_installed,
                )
            };
            let pilot_goal = pilot_lease_active
                .filter(|_| !pilot_human_override)
                .and_then(|lease| {
                    let pos = Vec2::new(seat_info.pilot_pos[0], seat_info.pilot_pos[1]);
                    self.resolve_surface_target(
                        &snap,
                        seat,
                        pos,
                        &lease.goal.target,
                        lease.latched_self_pos,
                    )
                    .map(|(tpos, _, _, _, _)| {
                        spacewars_control::SceneGoalSummary {
                            kind: lease.goal.directive.as_str().into(),
                            pos: Some([tpos.x, tpos.y]),
                            label: Some(lease.goal.target.format_compact()),
                        }
                    })
                })
                .or_else(|| {
                    (pilot_controller == spacewars_control::SceneActorController::C3)
                        .then_some(seat_info.pilot_goal)
                        .flatten()
                        .map(|pos| spacewars_control::SceneGoalSummary {
                            kind: "surface_waypoint".into(),
                            pos: Some(pos),
                            label: None,
                        })
                });
            actors.push(spacewars_control::SceneActor {
                id: pilot_id.clone(),
                kind: spacewars_control::SceneActorKind::Spaceling,
                seat: Some(seat),
                pos: seat_info.pilot_pos,
                vel: seat_info.pilot_vel,
                posture: seat_info.pilot_posture.into(),
                health: seat_info.pilot_health,
                energy: None,
                controller: pilot_controller,
                brain: pilot_brain,
                facing: None,
                saying: None,
                detail: None,
                current_goal: pilot_goal,
                lease: self.leases.status(&pilot_id),
            });
        }

        spacewars_control::SceneState {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            scenario: scenario_id.into(),
            scenario_revision: 0,
            tick: snap.tick,
            paused: false,
            game_over: snap.match_over,
            camera: None,
            audio: None,
            clock: None,
            spacewars: Some(spacewars_control::SceneSpacewarsSummary {
                planets,
                scores,
                match_over: snap.match_over,
                winner: snap.winner,
            }),
            actors,
            completed_leases: self.leases.completed_leases(),
        }
    }

    fn merge_creature_brain_actions(
        &mut self,
        human_actions: &[Action],
        bot_actions: &[Action],
    ) -> Vec<Action> {
        let players = self.state.player_count();
        let combat_enabled = self.state.combat_enabled();
        let mut merged: Vec<Action> =
            Vec::with_capacity(human_actions.len() + bot_actions.len() + players * 4);
        let mut human_active = vec![false; players];
        // N1: Infer human override strictly from human-sourced actions (never MissionBot),
        // including mining and impact actions.
        for action in human_actions {
            if let Some((owner, decoded)) = SurfaceSortieAction::decode(action) {
                let idx = owner.index();
                if idx < human_active.len()
                    && (decoded.horizontal != 0.0
                        || decoded.primary_held
                        || decoded.interact_held
                        || decoded.brake_held
                        || decoded.claim_held)
                {
                    human_active[idx] = true;
                }
            } else if let Some((owner, decoded)) = SurfaceFlightAction::decode(action) {
                let idx = owner.index();
                if idx < human_active.len() && (decoded.thrust > 0.0 || decoded.brake > 0.0) {
                    human_active[idx] = true;
                }
            } else if let Some((owner, decoded)) = SurfaceWingAction::decode(action) {
                let idx = owner.index();
                if idx < human_active.len() && decoded.closed {
                    human_active[idx] = true;
                }
            } else if let Some((owner, decoded)) = SurfaceWeaponAction::decode(action) {
                let idx = owner.index();
                if idx < human_active.len() && (decoded.cannon || decoded.laser) {
                    human_active[idx] = true;
                }
            } else if let Some((seat, decoded)) = SurfaceMiningAction::decode(action) {
                if seat < human_active.len()
                    && (decoded.held || decoded.cycle || decoded.aim.length_squared() > 0.01)
                {
                    human_active[seat] = true;
                }
            } else if let Some((owner, decoded)) = SurfaceImpactAction::decode(action) {
                let idx = owner.index();
                if idx < human_active.len() && decoded.held {
                    human_active[idx] = true;
                }
            }
        }
        if self.last_human_override.len() != players {
            self.last_human_override.resize(players, false);
        }
        self.last_human_override.copy_from_slice(&human_active);
        // Any human input on a seat latches `human_override` on active leases
        // for that seat's ship and pilot so releasing keys never fights the player.
        for (player, &active) in human_active.iter().enumerate() {
            if active {
                self.leases
                    .latch_human_override(&format!("spacewars.ship:{player}"));
                self.leases
                    .latch_human_override(&format!("spacewars.pilot:{player}"));
            }
        }
        let mut on_foot_seats = vec![false; players];
        let mut ship_seats = vec![false; players];
        let mut injected = Vec::new();
        let snap = (!self.leases.is_empty()).then(|| self.state.scene_snapshot());
        for player in 0..players {
            let location = self.state.location(player);
            let pilot_id = format!("spacewars.pilot:{player}");

            if location != PilotLocation::OnFoot {
                if let Some(Some(brain)) = self.on_foot_brains.get_mut(player)
                    && brain.was_on_foot
                {
                    brain.driver.reset();
                    brain.was_on_foot = false;
                }
                if let Some(lease) = self.leases.get(&pilot_id)
                    && lease.is_executing()
                {
                    if lease.goal.directive == spacewars_control::DirectorDirective::BoardShip
                        && matches!(location, PilotLocation::Aboard(_))
                    {
                        self.leases
                            .set_status(&pilot_id, crate::director::LeaseEvalStatus::Arrived);
                    } else if lease.goal.directive
                        != spacewars_control::DirectorDirective::BoardShip
                    {
                        self.leases
                            .set_status(&pilot_id, crate::director::LeaseEvalStatus::Blocked);
                    }
                }
                continue;
            }
            if let Some(Some(brain)) = self.on_foot_brains.get_mut(player) {
                brain.was_on_foot = true;
            }
            let pilot_overridden = self
                .leases
                .get(&pilot_id)
                .is_some_and(|l| l.human_overridden);
            if human_active[player] || pilot_overridden {
                continue;
            }
            let pilot_lease = self
                .leases
                .get(&pilot_id)
                .filter(|l| l.is_executing())
                .cloned();
            let Some(owner) = PlayerId::from_index(player) else {
                continue;
            };
            if let Some(lease) = pilot_lease {
                use crate::director::LeaseEvalStatus;
                use spacewars_control::DirectorDirective;
                if !self.state.pilot_alive(player) {
                    self.leases.set_status(&pilot_id, LeaseEvalStatus::Blocked);
                    on_foot_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                }
                if !self.state.controls_armed(player) {
                    on_foot_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                }
                let Some(pilot_snap) = self.state.spaceling_snapshot(player) else {
                    self.leases.set_status(&pilot_id, LeaseEvalStatus::Blocked);
                    on_foot_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                };
                if lease.goal.directive == DirectorDirective::BoardShip {
                    let Some(hatch) = self.state.ship_access_position(player) else {
                        self.leases.set_status(&pilot_id, LeaseEvalStatus::Blocked);
                        on_foot_seats[player] = true;
                        push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                        continue;
                    };
                    let dist = (pilot_snap.motion.position - hatch).length();
                    if dist <= 2.8 && pilot_snap.grounded() {
                        let send_edge = !lease.transfer_edge_sent;
                        if let Some(live) = self.leases.get_mut(&pilot_id) {
                            live.transfer_edge_sent = send_edge;
                            live.status = LeaseEvalStatus::Active;
                        }
                        on_foot_seats[player] = true;
                        injected.push(
                            SurfaceSortieAction {
                                interact_held: send_edge,
                                ..SurfaceSortieAction::default()
                            }
                            .encode(owner),
                        );
                        continue;
                    }
                    if let Some(live) = self.leases.get_mut(&pilot_id) {
                        live.transfer_edge_sent = false;
                        live.status = LeaseEvalStatus::Active;
                    }
                    let goal =
                        engine_rapier::navigation::NavigationGoal::target(1, hatch, Vec2::ZERO);
                    if let Some(Some(brain)) = self.on_foot_brains.get_mut(player)
                        && self
                            .state
                            .pilot_creature_observation_into(
                                player,
                                &brain.sensor,
                                Some(goal),
                                brain.driver.last_spaceling_controls(),
                                &mut brain.obs,
                            )
                            .is_ok()
                    {
                        let controls = brain.driver.decide_spaceling(&brain.obs);
                        brain.decisions += 1;
                        on_foot_seats[player] = true;
                        injected.push(
                            SurfaceSortieAction {
                                horizontal: f32::from(controls.move_milli) / 1000.0,
                                primary_held: controls.jump,
                                brake_held: controls.grip,
                                ..SurfaceSortieAction::default()
                            }
                            .encode(owner),
                        );
                    } else {
                        let gravity = snap.as_ref().and_then(|s| s.planets.first()).map_or(
                            Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY),
                            |p| {
                                let d = Vec2::new(p.pos[0], p.pos[1]) - pilot_snap.motion.position;
                                if d.length_squared() > 1e-4 {
                                    d.normalized() * engine_rapier::SURFACE_GRAVITY
                                } else {
                                    Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY)
                                }
                            },
                        );
                        let (walk, jump, grip) = crate::director::scripted_spaceling_controls(
                            &pilot_snap,
                            gravity,
                            hatch,
                            false,
                            1.5,
                        );
                        on_foot_seats[player] = true;
                        injected.push(
                            SurfaceSortieAction {
                                horizontal: walk,
                                primary_held: jump,
                                brake_held: grip,
                                ..SurfaceSortieAction::default()
                            }
                            .encode(owner),
                        );
                    }
                    continue;
                }

                let resolved = snap.as_ref().and_then(|s| {
                    self.resolve_surface_target(
                        s,
                        player,
                        pilot_snap.motion.position,
                        &lease.goal.target,
                        lease.latched_self_pos,
                    )
                });
                let Some((tpos, tvel, _, _, _)) = resolved else {
                    self.leases
                        .set_status(&pilot_id, LeaseEvalStatus::TargetLost);
                    on_foot_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                };
                let goal_pos = if lease.goal.directive == DirectorDirective::Follow {
                    crate::director::standoff_point(
                        pilot_snap.motion.position,
                        tpos,
                        lease.stand_off(2.5),
                    )
                } else {
                    tpos
                };
                let arrival = lease.arrival_radius(2.0);
                let dist = (pilot_snap.motion.position - goal_pos).length();
                let want_grip = lease.goal.directive == DirectorDirective::Grip;
                let gripping = self.state.pilot_gripping(player);
                let arrived = if lease.goal.directive == DirectorDirective::Dwell {
                    let settled = pilot_snap.grounded()
                        && pilot_snap.motion.linear_velocity.length()
                            <= crate::director::DWELL_MAX_SPEED;
                    self.leases.get_mut(&pilot_id).is_some_and(|live| {
                        live.update_dwell(
                            dist <= arrival,
                            settled,
                            crate::director::PILOT_DWELL_TICKS,
                        )
                    })
                } else {
                    dist <= arrival && (!want_grip || gripping)
                };
                self.leases.set_status(
                    &pilot_id,
                    if arrived {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                );
                // N6: Grip responds to a rising edge on brake_held; pulse only in range while ungripped.
                let pulse_grip = want_grip
                    && dist <= arrival
                    && !gripping
                    && !self.state.pilot_brake_held(player);
                let goal = engine_rapier::navigation::NavigationGoal::target(99, goal_pos, tvel);
                if let Some(Some(brain)) = self.on_foot_brains.get_mut(player)
                    && self
                        .state
                        .pilot_creature_observation_into(
                            player,
                            &brain.sensor,
                            Some(goal),
                            brain.driver.last_spaceling_controls(),
                            &mut brain.obs,
                        )
                        .is_ok()
                {
                    let controls = brain.driver.decide_spaceling(&brain.obs);
                    brain.decisions += 1;
                    on_foot_seats[player] = true;
                    injected.push(
                        SurfaceSortieAction {
                            horizontal: f32::from(controls.move_milli) / 1000.0,
                            primary_held: controls.jump,
                            brake_held: if want_grip { pulse_grip } else { controls.grip },
                            ..SurfaceSortieAction::default()
                        }
                        .encode(owner),
                    );
                } else {
                    let gravity = self.state.free_flight_observation(player).map_or(
                        Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY),
                        |f| {
                            let d = f.planet_motion.position - pilot_snap.motion.position;
                            if d.length_squared() > 1e-4 {
                                d.normalized() * engine_rapier::SURFACE_GRAVITY
                            } else {
                                Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY)
                            }
                        },
                    );
                    let (walk, jump, _) = crate::director::scripted_spaceling_controls(
                        &pilot_snap,
                        gravity,
                        goal_pos,
                        false,
                        arrival,
                    );
                    on_foot_seats[player] = true;
                    injected.push(
                        SurfaceSortieAction {
                            horizontal: walk,
                            primary_held: jump,
                            brake_held: pulse_grip,
                            ..SurfaceSortieAction::default()
                        }
                        .encode(owner),
                    );
                }
                continue;
            }

            let Some(Some(brain)) = self.on_foot_brains.get_mut(player) else {
                continue;
            };
            if !self.state.controls_armed(player) {
                on_foot_seats[player] = true;
                push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                continue;
            }
            if self
                .state
                .pilot_creature_observation_into(
                    player,
                    &brain.sensor,
                    None,
                    brain.driver.last_spaceling_controls(),
                    &mut brain.obs,
                )
                .is_ok()
            {
                let controls = brain.driver.decide_spaceling(&brain.obs);
                brain.decisions += 1;
                on_foot_seats[player] = true;
                injected.push(
                    SurfaceSortieAction {
                        horizontal: f32::from(controls.move_milli) / 1000.0,
                        primary_held: controls.jump,
                        brake_held: controls.grip,
                        ..SurfaceSortieAction::default()
                    }
                    .encode(owner),
                );
            }
        }
        for player in 0..players {
            let location = self.state.location(player);
            let ship_id = format!("spacewars.ship:{player}");
            if !matches!(location, PilotLocation::Aboard(_)) {
                if let Some(Some(brain)) = self.ship_brains.get_mut(player)
                    && brain.was_aboard
                {
                    brain.driver.reset();
                    brain.was_aboard = false;
                    brain.last_health = None;
                    brain.took_hit_recently = 0.0;
                }
                if let Some(lease) = self.leases.get(&ship_id)
                    && lease.is_executing()
                {
                    if lease.goal.directive == spacewars_control::DirectorDirective::ExitShip
                        && location == PilotLocation::OnFoot
                    {
                        self.leases
                            .set_status(&ship_id, crate::director::LeaseEvalStatus::Arrived);
                    } else if lease.goal.directive != spacewars_control::DirectorDirective::ExitShip
                    {
                        self.leases
                            .set_status(&ship_id, crate::director::LeaseEvalStatus::Blocked);
                    }
                }
                continue;
            }
            if let Some(Some(brain)) = self.ship_brains.get_mut(player) {
                brain.was_aboard = true;
                brain.took_hit_recently *= 0.96;
                if let Some(flight) = self.state.free_flight_observation(player) {
                    if let Some(prev) = brain.last_health
                        && flight.health + 1e-4 < prev
                    {
                        brain.took_hit_recently = 1.0;
                    }
                    brain.last_health = Some(flight.health);
                }
            }
            let ship_overridden = self
                .leases
                .get(&ship_id)
                .is_some_and(|l| l.human_overridden);
            if human_active[player] || ship_overridden {
                continue;
            }
            let ship_lease = self
                .leases
                .get(&ship_id)
                .filter(|l| l.is_executing())
                .cloned();
            let Some(owner) = PlayerId::from_index(player) else {
                continue;
            };
            if let Some(lease) = ship_lease {
                use crate::director::LeaseEvalStatus;
                use scenario_spacewars::surface_sortie::ship_episode::{
                    ShipFireTarget, ShipOrders,
                };
                use spacewars_control::{DirectorDirective, DirectorTarget};
                let Some(flight) = self.state.free_flight_observation(player) else {
                    self.leases.set_status(&ship_id, LeaseEvalStatus::Blocked);
                    ship_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                };
                if !self.state.controls_armed(player) {
                    ship_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                }
                if lease.goal.directive == DirectorDirective::ExitShip {
                    let is_planet_target = matches!(
                        lease.goal.target,
                        DirectorTarget::Planet { .. } | DirectorTarget::NearestUnownedPlanet
                    );
                    if is_planet_target {
                        // B4: Resolve target planet FIRST, even if already landed somewhere else.
                        let resolved = snap.as_ref().and_then(|s| {
                            self.resolve_surface_target(
                                s,
                                player,
                                flight.ship.position,
                                &lease.goal.target,
                                lease.latched_self_pos,
                            )
                        });
                        let Some((ppos, pvel, _, _, prad)) = resolved else {
                            self.leases
                                .set_status(&ship_id, LeaseEvalStatus::TargetLost);
                            ship_seats[player] = true;
                            push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                            continue;
                        };
                        let landed_on_target = flight.landing.phase
                            == scenario_spacewars::surface_sortie::LandingPhase::Landed
                            && (flight.ship.position - ppos).length() <= prad.unwrap_or(0.0) + 24.0;
                        if landed_on_target {
                            let send_edge = !lease.transfer_edge_sent;
                            if let Some(live) = self.leases.get_mut(&ship_id) {
                                live.transfer_edge_sent = send_edge;
                                live.status = LeaseEvalStatus::Active;
                            }
                            ship_seats[player] = true;
                            push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                            injected.push(
                                SurfaceSortieAction {
                                    interact_held: send_edge,
                                    ..SurfaceSortieAction::default()
                                }
                                .encode(owner),
                            );
                            continue;
                        }
                        let dir = {
                            let d = flight.ship.position - ppos;
                            if d.length_squared() > 1e-4 {
                                d.normalized()
                            } else {
                                Vec2::Y
                            }
                        };
                        let goal = ppos + dir * (prad.unwrap_or(60.0) + 6.0);
                        let orders = ShipOrders {
                            has_nav_goal: true,
                            nav_goal: goal,
                            nav_goal_velocity: pvel,
                            want_land: true,
                            weapons_free: false,
                            fire_target: None,
                        };
                        self.leases.set_status(&ship_id, LeaseEvalStatus::Active);
                        let mut controls = if self.state.can_drive_ship_c3(player)
                            && let Some(Some(brain)) = self.ship_brains.get_mut(player)
                            && self
                                .state
                                .ship_creature_observation_with_orders_into(
                                    player,
                                    &brain.sensor,
                                    orders,
                                    brain.driver.last_ship_controls(),
                                    brain.took_hit_recently,
                                    &mut brain.obs,
                                )
                                .is_ok()
                        {
                            brain.decisions += 1;
                            brain.driver.decide_ship(&brain.obs)
                        } else {
                            crate::director::scripted_ship_controls(&flight, &orders, 8.0)
                        };
                        // B6: Always enforce weapons hold on landing-for-exit path too.
                        controls.laser = false;
                        controls.cannon = false;
                        ship_seats[player] = true;
                        let encoded = encode_ship_controls(owner, controls);
                        if combat_enabled {
                            injected.extend(encoded);
                        } else {
                            injected.extend(encoded.into_iter().take(3));
                        }
                        continue;
                    }
                    if flight.landing.phase
                        == scenario_spacewars::surface_sortie::LandingPhase::Landed
                    {
                        let send_edge = !lease.transfer_edge_sent;
                        if let Some(live) = self.leases.get_mut(&ship_id) {
                            live.transfer_edge_sent = send_edge;
                            live.status = LeaseEvalStatus::Active;
                        }
                        ship_seats[player] = true;
                        push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                        injected.push(
                            SurfaceSortieAction {
                                interact_held: send_edge,
                                ..SurfaceSortieAction::default()
                            }
                            .encode(owner),
                        );
                        continue;
                    }
                    self.leases.set_status(&ship_id, LeaseEvalStatus::Blocked);
                    ship_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                }

                if lease.goal.directive == DirectorDirective::Engage && !combat_enabled {
                    self.leases.set_status(&ship_id, LeaseEvalStatus::Blocked);
                    ship_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                }
                let resolved = snap.as_ref().and_then(|s| {
                    self.resolve_surface_target(
                        s,
                        player,
                        flight.ship.position,
                        &lease.goal.target,
                        lease.latched_self_pos,
                    )
                });
                let Some((tpos, tvel, thealth, _, prad)) = resolved else {
                    self.leases
                        .set_status(&ship_id, LeaseEvalStatus::TargetLost);
                    ship_seats[player] = true;
                    push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                    continue;
                };
                let arrival = lease.arrival_radius(8.0);
                let weapons_free = combat_enabled && lease.weapons_free();
                let (orders, arrived) = match lease.goal.directive {
                    DirectorDirective::LandOn => {
                        let dir = {
                            let d = flight.ship.position - tpos;
                            if d.length_squared() > 1e-4 {
                                d.normalized()
                            } else {
                                Vec2::Y
                            }
                        };
                        let goal = if let Some(radius) = prad {
                            tpos + dir * (radius + 6.0)
                        } else {
                            tpos
                        };
                        let landed = flight.landing.phase
                            == scenario_spacewars::surface_sortie::LandingPhase::Landed
                            && (flight.ship.position - tpos).length() <= prad.unwrap_or(0.0) + 20.0;
                        (
                            ShipOrders {
                                has_nav_goal: true,
                                nav_goal: goal,
                                nav_goal_velocity: tvel,
                                want_land: true,
                                weapons_free,
                                fire_target: None,
                            },
                            landed,
                        )
                    }
                    DirectorDirective::Engage => (
                        ShipOrders {
                            has_nav_goal: false,
                            nav_goal: Vec2::ZERO,
                            nav_goal_velocity: Vec2::ZERO,
                            want_land: false,
                            weapons_free,
                            fire_target: weapons_free.then_some(ShipFireTarget {
                                position: tpos,
                                velocity: tvel,
                                health_fraction: thealth.unwrap_or(1.0),
                            }),
                        },
                        false,
                    ),
                    DirectorDirective::Follow | DirectorDirective::Escort => {
                        let goal = crate::director::standoff_point(
                            flight.ship.position,
                            tpos,
                            lease.stand_off(24.0),
                        );
                        let fire_target = weapons_free
                            .then(|| {
                                self.state
                                    .ship_live_orders(player)
                                    .and_then(|o| o.fire_target)
                            })
                            .flatten();
                        (
                            ShipOrders {
                                has_nav_goal: true,
                                nav_goal: goal,
                                nav_goal_velocity: tvel,
                                want_land: false,
                                weapons_free,
                                fire_target,
                            },
                            (flight.ship.position - goal).length() <= arrival,
                        )
                    }
                    _ => {
                        let dist = (flight.ship.position - tpos).length();
                        let fire_target = weapons_free.then_some(ShipFireTarget {
                            position: tpos,
                            velocity: tvel,
                            health_fraction: thealth.unwrap_or(1.0),
                        });
                        (
                            ShipOrders {
                                has_nav_goal: true,
                                nav_goal: tpos,
                                nav_goal_velocity: tvel,
                                want_land: false,
                                weapons_free,
                                fire_target,
                            },
                            dist <= arrival,
                        )
                    }
                };
                self.leases.set_status(
                    &ship_id,
                    if arrived {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                );
                let mut controls = if self.state.can_drive_ship_c3(player)
                    && let Some(Some(brain)) = self.ship_brains.get_mut(player)
                    && self
                        .state
                        .ship_creature_observation_with_orders_into(
                            player,
                            &brain.sensor,
                            orders,
                            brain.driver.last_ship_controls(),
                            brain.took_hit_recently,
                            &mut brain.obs,
                        )
                        .is_ok()
                {
                    brain.decisions += 1;
                    brain.driver.decide_ship(&brain.obs)
                } else {
                    crate::director::scripted_ship_controls(&flight, &orders, arrival)
                };
                if !orders.weapons_free {
                    controls.laser = false;
                    controls.cannon = false;
                }
                ship_seats[player] = true;
                let encoded = encode_ship_controls(owner, controls);
                if combat_enabled {
                    injected.extend(encoded);
                } else {
                    injected.extend(encoded.into_iter().take(3));
                }
                continue;
            }

            let Some(Some(brain)) = self.ship_brains.get_mut(player) else {
                continue;
            };
            if !self.state.can_drive_ship_c3(player) {
                continue;
            }
            if !self.state.controls_armed(player) {
                ship_seats[player] = true;
                push_neutral_seat_controls(owner, combat_enabled, &mut injected);
                continue;
            }
            if self
                .state
                .ship_creature_observation_into(
                    player,
                    &brain.sensor,
                    brain.driver.last_ship_controls(),
                    brain.took_hit_recently,
                    &mut brain.obs,
                )
                .is_ok()
            {
                let controls = brain.driver.decide_ship(&brain.obs);
                brain.decisions += 1;
                ship_seats[player] = true;
                let encoded = encode_ship_controls(owner, controls);
                if combat_enabled {
                    injected.extend(encoded);
                } else {
                    injected.extend(encoded.into_iter().take(3));
                }
            }
        }
        for action in human_actions.iter().chain(bot_actions.iter()) {
            let replaced_seat = |idx: usize| {
                on_foot_seats.get(idx).copied().unwrap_or(false)
                    || ship_seats.get(idx).copied().unwrap_or(false)
            };
            if let Some((owner, _)) = SurfaceSortieAction::decode(action)
                && replaced_seat(owner.index())
            {
                continue;
            }
            if let Some((owner, _)) = SurfaceFlightAction::decode(action)
                && replaced_seat(owner.index())
            {
                continue;
            }
            if let Some((owner, _)) = SurfaceWingAction::decode(action)
                && replaced_seat(owner.index())
            {
                continue;
            }
            if let Some((owner, _)) = SurfaceWeaponAction::decode(action)
                && replaced_seat(owner.index())
            {
                continue;
            }
            merged.push(action.clone());
        }
        merged.extend(injected);
        merged
    }

    fn controls(&self) -> SortieControls {
        SortieControls {
            players: self.state.player_count(),
            material_ground: self.state.has_material_ground(),
            combat: self.state.combat_enabled(),
        }
    }

    fn surface_keys(&self) -> [SurfaceKeys; scenario_spacewars::MAX_SPACEWARS_SEATS] {
        std::array::from_fn(|player| {
            if player >= self.state.player_count() {
                return SurfaceKeys::Standard;
            }
            match self.state.location(player) {
                PilotLocation::Aboard(_) => SurfaceKeys::Standard,
                PilotLocation::OnFoot => SurfaceKeys::OnFoot,
                PilotLocation::InTank(_) => SurfaceKeys::InTank,
            }
        })
    }

    fn frames_for_view(&self, viewport: Viewport, cull: bool) -> Vec<RenderFrame> {
        self.frames_with_storage(viewport, cull, None, false)
    }

    fn frames_with_storage(
        &self,
        viewport: Viewport,
        cull: bool,
        points: Option<&mut engine_common::RenderPointPool>,
        defer_retained: bool,
    ) -> Vec<RenderFrame> {
        let all: Vec<usize> = (0..self.state.player_count()).collect();
        self.frames_for_seats_with_storage(viewport, &all, cull, points, defer_retained)
    }

    fn frames_for_seats_with_storage(
        &self,
        viewport: Viewport,
        seats: &[usize],
        cull: bool,
        points: Option<&mut engine_common::RenderPointPool>,
        defer_retained: bool,
    ) -> Vec<RenderFrame> {
        self.frames_for_seats_with_storage_and_camera(
            viewport,
            seats,
            cull,
            points,
            defer_retained,
            None,
        )
    }

    /// Computes each visible player pane's native `(Camera2, Viewport)` without
    /// constructing terrain, starfield, or minimap polygons.
    pub(super) fn native_player_panes_for_seats(
        &self,
        viewport: Viewport,
        seats: &[usize],
    ) -> Vec<(engine_common::Camera2, Viewport)> {
        let visible: Vec<usize> = if seats.is_empty() {
            (0..self.state.player_count().min(2)).collect()
        } else {
            seats
                .iter()
                .copied()
                .filter(|&seat| seat < self.state.player_count())
                .take(2)
                .collect()
        };
        let count = visible.len().max(1);
        let aspect = viewport.aspect_ratio() / count as f32;
        let pane = engine_common::RenderPoint::new(viewport.width / count as f32, viewport.height);
        let panes = crate::render::frame_viewports(viewport, count * 2 + 1, self.frame_layout());
        visible
            .iter()
            .enumerate()
            .map(|(pane_idx, &viewer)| {
                let viewed = self.state.spectate_target(viewer).unwrap_or(viewer);
                let player_camera = &self.cameras[viewer];
                let mut camera = player_camera.displayed(aspect);
                if self.tour.is_some() && aspect > 0. {
                    camera.height = camera.height.max(8. / aspect);
                }
                let camera = crate::camera_probe::camera(camera, viewed, self.state.tick());
                let pane_vp = panes
                    .get(pane_idx)
                    .copied()
                    .unwrap_or_else(|| Viewport::new(pane.x, pane.y));
                (camera, pane_vp)
            })
            .collect()
    }

    fn frames_for_seats_with_storage_and_camera(
        &self,
        viewport: Viewport,
        seats: &[usize],
        cull: bool,
        mut points: Option<&mut engine_common::RenderPointPool>,
        defer_retained: bool,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let visible: Vec<usize> = if seats.is_empty() {
            (0..self.state.player_count().min(2)).collect()
        } else {
            seats
                .iter()
                .copied()
                .filter(|&seat| seat < self.state.player_count())
                .take(2)
                .collect()
        };
        let count = visible.len().max(1);
        let aspect = viewport.aspect_ratio() / count as f32;
        let pane = engine_common::RenderPoint::new(viewport.width / count as f32, viewport.height);
        let panes = crate::render::frame_viewports(viewport, count * 2 + 1, self.frame_layout());
        let mut frames = Vec::with_capacity(count * 2 + 1);
        for (pane_idx, &viewer) in visible.iter().enumerate() {
            let viewed = self.state.spectate_target(viewer).unwrap_or(viewer);
            let player_camera = &self.cameras[viewer];
            let mut camera = player_camera.displayed(aspect);
            if self.tour.is_some() && aspect > 0. {
                // Keep the full log in view when the pilot turns away
                // from the hatch, even on a narrow portrait display.
                camera.height = camera.height.max(8. / aspect);
            }
            let mut camera = crate::camera_probe::camera(camera, viewed, self.state.tick());
            if let Some(transform) = camera_override {
                let pane_vp = panes
                    .get(pane_idx)
                    .copied()
                    .unwrap_or_else(|| Viewport::new(pane.x, pane.y));
                camera = transform(pane_idx, camera, pane_vp);
            }
            let mut frame = match points.as_deref_mut() {
                Some(points) if defer_retained => SurfaceSortieScenario::player_frame_deferred(
                    &self.state,
                    viewed,
                    camera,
                    cull.then_some(pane),
                    points,
                ),
                Some(points) => SurfaceSortieScenario::player_frame_with_storage(
                    &self.state,
                    viewed,
                    camera,
                    cull.then_some(pane),
                    points,
                ),
                None => SurfaceSortieScenario::player_frame_with_camera(
                    &self.state,
                    viewed,
                    camera,
                    cull.then_some(pane),
                ),
            };
            if let Some(stars) = &self.starfield {
                stars.draw(&mut frame, aspect, player_camera.sky_anchor());
            }
            frames.push(frame);
        }
        for (pane_idx, &viewer) in visible.iter().enumerate() {
            let viewed = self.state.spectate_target(viewer).unwrap_or(viewer);
            frames.push(SurfaceSortieScenario::minimap_frame_with_camera(
                &self.state,
                viewed,
                aspect,
                frames[pane_idx].camera,
            ));
        }
        let auto_launch = self
            .launcher
            .map(|l| hud::AutoLaunchOverlay::Small(l.stage()))
            .or_else(|| {
                self.crew_launcher
                    .map(|l| hud::AutoLaunchOverlay::Crew(l.stage()))
            })
            .or_else(|| {
                self.rendezvous_launcher
                    .map(|l| hud::AutoLaunchOverlay::Rendezvous(l.stage()))
            });
        frames.push(hud::frame_for_seats(
            &self.state,
            viewport,
            &visible,
            self.tour.as_deref(),
            auto_launch,
        ));
        frames
    }
}

/// Emits a complete neutral control set for an undrivable leased body (B2).
fn push_neutral_seat_controls(owner: PlayerId, combat_enabled: bool, out: &mut Vec<Action>) {
    out.push(SurfaceSortieAction::default().encode(owner));
    out.push(SurfaceFlightAction::default().encode(owner));
    out.push(SurfaceWingAction { closed: false }.encode(owner));
    if combat_enabled {
        out.push(SurfaceWeaponAction::default().encode(owner));
    }
}

fn manual_override_requested(actions: &[Action]) -> bool {
    actions.iter().any(|action| {
        if let Some((_, pilot)) = SurfaceSortieAction::decode(action) {
            return pilot.horizontal != 0.0
                || pilot.primary_held
                || pilot.brake_held
                || pilot.interact_held
                || pilot.claim_held;
        }
        if let Some((_, wing)) = SurfaceWingAction::decode(action) {
            return wing.closed;
        }
        if let Some((_, impact)) = SurfaceImpactAction::decode(action) {
            return impact.held;
        }
        if let Some((_, mining)) = SurfaceMiningAction::decode(action) {
            return mining.held || mining.cycle || mining.aim.length_squared() > 0.01;
        }
        false
    })
}

/// The controls a sortie reads for each update. The layout is fixed when it
/// starts; per-seat controls is passed from the latest state so input
/// can be mapped away from the sortie's state.
#[derive(Clone, Copy)]
struct SortieControls {
    players: usize,
    material_ground: bool,
    combat: bool,
}

impl SortieControls {
    /// The state of every seat's controls now, as one update's actions.
    fn actions(self, input: &ClientInput, modes: &[SurfaceKeys]) -> Vec<Action> {
        let mut actions = Vec::with_capacity(self.players);
        for player in 0..self.players {
            let owner = PlayerId::from_index(player).expect("bounded player seat");
            let mode = modes.get(player).copied().unwrap_or_default();
            let pilot = input.surface_pilot_input(player, mode);
            actions.push(pilot.encode(owner));
            if mode == SurfaceKeys::InTank {
                actions.push(input.surface_tank_input(player, pilot).encode(owner));
            }
        }
        if self.material_ground {
            for player in 0..self.players {
                let (aim, held, cycle) = input.surface_mining_input(player);
                if self.combat {
                    actions.push(
                        SurfaceWeaponAction {
                            laser: held,
                            cannon: input.surface_impact_held(player),
                        }
                        .encode(PlayerId::from_index(player).expect("bounded seat")),
                    );
                } else {
                    actions.push(
                        SurfaceImpactAction {
                            held: input.surface_impact_held(player),
                            kind: if input.surface_wings_held(player) {
                                ImpactKind::Heavy
                            } else {
                                ImpactKind::Light
                            },
                            oblique: false,
                        }
                        .encode(PlayerId::from_index(player).expect("bounded seat")),
                    );
                }
                actions.push(
                    SurfaceWingAction {
                        closed: input.surface_wings_held(player),
                    }
                    .encode(PlayerId::from_index(player).expect("bounded seat")),
                );
                actions.push(
                    SurfaceMiningAction { aim, held, cycle }
                        .encode(PlayerId::from_index(player).expect("bounded seat")),
                );
            }
        }
        actions
    }
}
#[cfg(test)]
mod culling_tests;

mod hud;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{GameKey, GamepadInput, GamepadSeatInput};
    use scenario_spacewars::surface_sortie::{CrewLaunchStage, LaunchStage, RendezvousStage};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn launch_shares_the_tool_and_valve_between_keyboard_and_pad() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = LAUNCH_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-launch");
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());
        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        input.press(GameKey::P1Wing);
        for tick in 0..60 {
            if tick == 30 {
                input.release(GameKey::P1Wing);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        right_bumper: true,
                        ..Default::default()
                    },
                );
            }
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.state.launch(0).unwrap().guides[1].is_some());
        for pad in [false, true] {
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: pad,
                    west: pad,
                    ..Default::default()
                },
            );
            if !pad {
                input.press(GameKey::P1Cannon);
            }
            let actions = host.map_input(&mut input, false);
            assert!(
                actions
                    .iter()
                    .find_map(SurfaceImpactAction::decode)
                    .unwrap()
                    .1
                    .held
            );
            assert!(
                !actions
                    .iter()
                    .find_map(SurfaceMiningAction::decode)
                    .unwrap()
                    .1
                    .held
            );
            assert_eq!(
                actions
                    .iter()
                    .find_map(SurfaceSortieAction::decode)
                    .unwrap()
                    .1,
                SurfaceSortieAction::default()
            );
            input.release(GameKey::P1Cannon);
        }
        let restarted = LAUNCH_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn escape_shares_the_tool_and_valve_between_keyboard_and_pad() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = ESCAPE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-escape");
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());
        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let start = host.state.launch(0).unwrap();
        assert!(start.tank.is_some());
        assert_eq!(start.remaining, 0.0);
        assert_eq!(start.feedstock_count, 2);
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        input.press(GameKey::P1Wing);
        for tick in 0..60 {
            if tick == 30 {
                input.release(GameKey::P1Wing);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        right_bumper: true,
                        ..Default::default()
                    },
                );
            }
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.state.launch(0).unwrap().guides[1].is_some());
        let restarted = ESCAPE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn escape_auto_registers_runs_launcher_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = ESCAPE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-escape-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("launcher_stage=PegStop")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));

        // Hands-free stepping drives the stop peg autonomously via Launcher.
        for _ in 0..90 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.launcher.is_some());
        assert!(
            host.state.launch(0).unwrap().guides[1].is_some(),
            "spacewars-escape-auto should peg the stop unassisted"
        );
        assert_ne!(host.launcher.unwrap().stage(), LaunchStage::PegStop);

        // Any manual control yields control cleanly while keeping the auto registration for R-restart.
        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-escape-auto");
        assert!(!host.runtime_diagnostics().contains("launcher_stage="));

        let restarted = ESCAPE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn crewed_escape_registers_maps_controls_and_renders() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = CREWED_ESCAPE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-crewed-escape");
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let start = host.state.heavy_launch(0).unwrap();
        assert!(!start.sled_locked);
        assert!(!start.mounted);
        assert!(!start.harnessed);
        assert_eq!(start.tank.fuel, 0.0);
        assert_eq!(start.feedstock_count, 2);

        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        for pad in [false, true] {
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: pad,
                    right_bumper: pad,
                    west: pad,
                    ..Default::default()
                },
            );
            if !pad {
                input.press(GameKey::P1Wing);
                input.press(GameKey::P1Cannon);
            }
            let actions = host.map_input(&mut input, false);
            assert!(
                actions
                    .iter()
                    .find_map(SurfaceWingAction::decode)
                    .unwrap()
                    .1
                    .closed
            );
            assert!(
                actions
                    .iter()
                    .find_map(SurfaceImpactAction::decode)
                    .unwrap()
                    .1
                    .held
            );
            input.release(GameKey::P1Wing);
            input.release(GameKey::P1Cannon);
        }

        let restarted = CREWED_ESCAPE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn crewed_escape_auto_registers_runs_crew_launcher_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = CREWED_ESCAPE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-crewed-escape-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("crew_launcher_stage=ApproachSled")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));

        // Hands-free stepping rolls the 135 kg booster over the pit and locks the crawler sled.
        for _ in 0..420 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.crew_launcher.is_some());
        assert!(
            host.state.heavy_launch(0).unwrap().sled_locked,
            "spacewars-crewed-escape-auto should roll and lock the sled unassisted"
        );
        assert_ne!(
            host.crew_launcher.unwrap().stage(),
            CrewLaunchStage::ApproachSled
        );

        // Any manual control yields cleanly while keeping the auto registration for R-restart.
        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.crew_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-crewed-escape-auto");
        assert!(!host.runtime_diagnostics().contains("crew_launcher_stage="));

        let restarted = CREWED_ESCAPE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn rendezvous_registers_maps_controls_and_renders_orbiting_starship() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = RENDEZVOUS_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-rendezvous");
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let start = host.state.heavy_launch(0).unwrap();
        assert!(start.orbital_target);
        assert!(start.target_ship.is_some());
        assert!(!start.boarded);
        assert!(!start.sled_locked);

        let restarted = RENDEZVOUS_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn rendezvous_auto_registers_advances_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let mut scenario = RENDEZVOUS_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-rendezvous-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("rendezvous_stage=Assemble(ApproachSled)")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));

        for _ in 0..420 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.rendezvous_launcher.is_some());
        assert!(host.state.heavy_launch(0).unwrap().sled_locked);
        assert_ne!(
            host.rendezvous_launcher.unwrap().stage(),
            RendezvousStage::Assemble(CrewLaunchStage::ApproachSled)
        );

        // Any manual control yields immediately while preserving R-restart.
        input.press(GameKey::P1TurnRight);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.rendezvous_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-rendezvous-auto");
        assert!(!host.runtime_diagnostics().contains("rendezvous_stage="));

        let restarted = RENDEZVOUS_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn field_rescue_registers_excavates_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let manual = FIELD_RESCUE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(manual.registration().id, "spacewars-field-rescue");
        assert!(!manual.render_frames(viewport).is_empty());

        let mut scenario = FIELD_RESCUE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-field-rescue-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("field_rescue_stage=AnchorLeftSill")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        assert_eq!(host.state.mining_observation(0).unwrap().removed_cells, 0);
        assert_eq!(host.state.heavy_launch(0).unwrap().sills, [None, None]);
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));

        for _ in 0..900 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
            if host
                .state
                .heavy_launch(0)
                .is_some_and(|obs| obs.sills[0].is_some() && obs.sills[1].is_some())
                && host
                    .state
                    .mining_observation(0)
                    .is_some_and(|m| m.removed_cells > 0)
            {
                break;
            }
        }
        assert!(host.field_rescue_launcher.is_some());
        let obs = host.state.heavy_launch(0).unwrap();
        assert!(
            obs.sills[0].is_some() && obs.sills[1].is_some(),
            "spacewars-field-rescue-auto should anchor both rail sills unassisted"
        );
        assert!(
            host.state.mining_observation(0).unwrap().removed_cells > 0,
            "spacewars-field-rescue-auto should mine real rock cells unassisted"
        );

        // Any manual control yields immediately while preserving R-restart.
        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.field_rescue_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-field-rescue-auto");
        assert!(!host.runtime_diagnostics().contains("field_rescue_stage="));

        let restarted = FIELD_RESCUE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn isru_rescue_registers_anchors_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let manual = ISRU_RESCUE_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(manual.registration().id, "spacewars-isru-rescue");
        assert!(!manual.render_frames(viewport).is_empty());

        let mut scenario = ISRU_RESCUE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-isru-rescue-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("isru_rescue_stage=AnchorLeftSill")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        assert_eq!(host.state.mining_observation(0).unwrap().removed_cells, 0);
        let start_obs = host.state.heavy_launch(0).unwrap();
        assert!(start_obs.isru_mode);
        assert_eq!(start_obs.feedstock_count, 0);
        assert!(!start_obs.tank_on_gantry);
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));

        for _ in 0..900 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
            if host
                .state
                .heavy_launch(0)
                .is_some_and(|obs| obs.sills[0].is_some() && obs.sills[1].is_some())
                && host
                    .state
                    .mining_observation(0)
                    .is_some_and(|m| m.removed_cells > 0)
            {
                break;
            }
        }
        assert!(host.isru_rescue_launcher.is_some());
        let obs = host.state.heavy_launch(0).unwrap();
        assert!(obs.sills[0].is_some() && obs.sills[1].is_some());
        assert!(host.state.mining_observation(0).unwrap().removed_cells > 0);

        // Any manual control yields immediately while preserving R-restart.
        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.isru_rescue_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-isru-rescue-auto");
        assert!(!host.runtime_diagnostics().contains("isru_rescue_stage="));

        let restarted = ISRU_RESCUE_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn scratch_pad_registers_erects_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let manual = SCRATCH_PAD_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(manual.registration().id, "spacewars-scratch-pad");
        assert!(!manual.render_frames(viewport).is_empty());

        let mut scenario = SCRATCH_PAD_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-scratch-pad-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("scratch_pad_stage=AnchorLeftSill")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let start_obs = host.state.heavy_launch(0).unwrap();
        assert!(start_obs.scratch_pad);
        assert_eq!(start_obs.piers, [None, None]);
        assert!(!start_obs.deck_bolted);
        assert_eq!(start_obs.feedstock_count, 0);

        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        for _ in 0..700 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
            if host
                .state
                .heavy_launch(0)
                .is_some_and(|obs| obs.sills[0].is_some() && obs.sills[1].is_some())
            {
                break;
            }
        }
        assert!(host.scratch_pad_launcher.is_some());
        let obs = host.state.heavy_launch(0).unwrap();
        assert!(obs.sills[0].is_some() && obs.sills[1].is_some());

        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.scratch_pad_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-scratch-pad-auto");
        assert!(!host.runtime_diagnostics().contains("scratch_pad_stage="));

        let restarted = SCRATCH_PAD_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn foundry_registers_anchors_and_yields_to_manual_input() {
        let viewport = Viewport::new(800., 480.);
        let manual = FOUNDRY_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(manual.registration().id, "spacewars-foundry");
        assert!(!manual.render_frames(viewport).is_empty());

        let mut scenario = FOUNDRY_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-foundry-auto");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("foundry_stage=AnchorFoundry")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let start_obs = host.state.heavy_launch(0).unwrap();
        let start_foundry = start_obs.foundry.expect("foundry observation");
        assert!(!start_foundry.anchored);
        assert!(!start_obs.tank_cast);
        assert_eq!(start_obs.piers, [None, None]);
        assert!(!start_obs.deck_bolted);
        assert_eq!(start_obs.feedstock_count, 0);

        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        for _ in 0..400 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
            if host.state.heavy_launch(0).is_some_and(|obs| {
                obs.foundry.is_some_and(|f| f.anchored) && obs.sills[0].is_some()
            }) {
                break;
            }
        }
        assert!(host.foundry_launcher.is_some());
        let obs = host.state.heavy_launch(0).unwrap();
        assert!(obs.foundry.unwrap().anchored);
        assert!(obs.sills[0].is_some());

        input.press(GameKey::P1TurnLeft);
        let actions = host.map_input(&mut input, false);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert!(host.foundry_launcher.is_none());
        assert_eq!(host.registration().id, "spacewars-foundry-auto");
        assert!(!host.runtime_diagnostics().contains("foundry_stage="));

        let restarted = FOUNDRY_AUTO_REGISTRATION
            .create(
                42,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(initial, restarted.render_frames(viewport));
    }

    #[test]
    fn workshop_shares_the_tool_and_valve_between_keyboard_and_pad() {
        let mut scenario = WORKSHOP_REGISTRATION
            .create(
                42,
                &Settings::default(),
                Viewport::new(800., 480.),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-workshop");
        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        input.press(GameKey::P1Wing);
        for tick in 0..60 {
            if tick == 30 {
                input.release(GameKey::P1Wing);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        right_bumper: true,
                        ..Default::default()
                    },
                );
            }
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.state.workshop(0).unwrap().foot.is_some());
        for pad in [false, true] {
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: pad,
                    west: pad,
                    ..Default::default()
                },
            );
            if !pad {
                input.press(GameKey::P1Cannon);
            }
            let actions = host.map_input(&mut input, false);
            assert!(
                actions
                    .iter()
                    .find_map(SurfaceImpactAction::decode)
                    .unwrap()
                    .1
                    .held
            );
            assert!(
                !actions
                    .iter()
                    .find_map(SurfaceMiningAction::decode)
                    .unwrap()
                    .1
                    .held
            );
            assert_eq!(
                actions
                    .iter()
                    .find_map(SurfaceSortieAction::decode)
                    .unwrap()
                    .1,
                SurfaceSortieAction::default()
            );
            input.release(GameKey::P1Cannon);
        }
    }

    #[test]
    fn field_trial_drives_the_peg_with_the_wing_key() {
        let mut host = SurfaceSortieClientScenario::new(
            SurfaceSortieScenario::init_field_build_trial(42).unwrap(),
        );
        assert_eq!(host.registration().id, "spacewars-field-build");
        let mut input = ClientInput::new(Rc::new(RefCell::new(GamepadInput::default())));
        input.press(GameKey::P1Wing);
        for _ in 0..60 {
            let actions = host.map_input(&mut input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        }
        assert!(host.state.field_build(0).unwrap().pins[0].is_some());
    }

    #[test]
    fn grip_practice_uses_the_normal_pilot_controls_and_keeps_the_arrows_for_aim() {
        use scenario_spacewars::surface_sortie::SurfaceHand;
        let mut scenario = GRIP_REGISTRATION
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(scenario.registration().id, "spacewars-grip");
        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        input.press(GameKey::NesDown);
        let actions = host.map_input(&mut input, false);
        assert!(
            !SurfaceSortieAction::decode(&actions[0])
                .unwrap()
                .1
                .brake_held
        );
        assert_eq!(
            actions
                .iter()
                .find_map(SurfaceMiningAction::decode)
                .unwrap()
                .1
                .aim
                .y,
            -1.
        );
        let step = |host: &mut SurfaceSortieClientScenario, input: &mut ClientInput| {
            let actions = host.map_input(input, false);
            host.step(&actions, Duration::from_nanos(16_666_667));
        };
        step(host, &mut input);
        assert!(matches!(
            host.state.hand(0),
            Some(SurfaceHand::Reachable { .. })
        ));
        input.release(GameKey::NesDown);
        input.press(GameKey::P1Brake);
        step(host, &mut input);
        input.release(GameKey::P1Brake);
        step(host, &mut input);
        assert!(matches!(
            host.state.hand(0),
            Some(SurfaceHand::Holding { .. })
        ));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_down: true,
                ..Default::default()
            },
        );
        step(host, &mut input);
        assert!(!matches!(
            host.state.hand(0),
            Some(SurfaceHand::Holding { .. })
        ));
    }

    #[test]
    fn the_second_pilot_has_an_independent_hand_button() {
        let controls = SortieControls {
            players: 2,
            material_ground: true,
            combat: false,
        };
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let buttons = |input: &ClientInput| {
            let actions = controls.actions(input, &[SurfaceKeys::OnFoot; 2]);
            [0, 1].map(|i| {
                SurfaceSortieAction::decode(&actions[i])
                    .unwrap()
                    .1
                    .brake_held
            })
        };
        input.press(GameKey::P2Brake);
        assert_eq!(buttons(&input), [false, true]);
        input.release(GameKey::P2Brake);
        pads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                dpad_down: true,
                ..Default::default()
            },
        );
        assert_eq!(buttons(&input), [false, true]);
        input.press(GameKey::P1Brake);
        assert_eq!(buttons(&input), [true, true]);
    }

    #[test]
    fn tank_control_lab_boards_both_seats_through_the_client() {
        let viewport = Viewport::new(800.0, 480.0);
        let create = || {
            TANK_CONTROL_REGISTRATION
                .create(
                    42,
                    &Settings::default(),
                    viewport,
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        let mut scenario = create();
        assert_eq!(scenario.registration().id, TANK_CONTROL_REGISTRATION.id);
        let host = scenario
            .as_any_mut()
            .downcast_mut::<SurfaceSortieClientScenario>()
            .unwrap();
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let advance = |host: &mut SurfaceSortieClientScenario, input: &mut ClientInput, ticks| {
            for _ in 0..ticks {
                let actions = host.map_input(input, false);
                host.step(&actions, Duration::from_nanos(16_666_667));
            }
        };
        advance(host, &mut input, 200);
        for (seat, interact, walk) in [
            (0, GameKey::P1Reverse, GameKey::P1TurnRight),
            (1, GameKey::P2Reverse, GameKey::P2TurnRight),
        ] {
            input.press(interact);
            advance(host, &mut input, 1);
            input.release(interact);
            advance(host, &mut input, 30);
            assert_eq!(host.state.location(seat), PilotLocation::OnFoot);
            input.press(walk);
            for _ in 0..600 {
                advance(host, &mut input, 1);
                if host
                    .state
                    .player_hud(seat)
                    .prompt
                    .is_some_and(|p| p.title == "At your tank's hatch")
                {
                    break;
                }
            }
            input.release(walk);
            advance(host, &mut input, 40);
            input.press(interact);
            advance(host, &mut input, 1);
            input.release(interact);
            advance(host, &mut input, 120);
            assert!(
                matches!(host.state.location(seat), PilotLocation::InTank(_)),
                "seat {seat}: {:?}",
                host.state.player_hud(seat)
            );
        }
        // Exercise the same keys used for wing sweep, brake and steering
        // aboard the ships, through the simulation and both HUDs.
        let aim = [
            GameKey::P1Wing,
            GameKey::P1Brake,
            GameKey::P2Wing,
            GameKey::P2TurnRight,
        ];
        for key in aim {
            input.press(key);
        }
        advance(host, &mut input, 30);
        for key in aim {
            input.release(key);
        }
        for (seat, expected) in ["R45° Pwr 24", "R25° Pwr 30"].into_iter().enumerate() {
            let current = host.state.player_hud(seat).note;
            assert!(
                current.contains(expected) && current.ends_with("m/s"),
                "{current}"
            );
        }
        // Keep driving forward as the turret pans over to the left.
        input.press(GameKey::P1TurnRight);
        input.press(GameKey::NesLeft);
        advance(host, &mut input, 135);
        let current = host.state.player_hud(0).note;
        assert!(current.contains("L45° Pwr 24 +"), "{current}");
        pads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                right_stick_y: 1.0,
                ..Default::default()
            },
        );
        let actions = host.map_input(&mut input, false);
        let manual: Vec<_> = actions
            .iter()
            .filter_map(SurfaceTankAction::decode)
            .collect();
        assert_eq!(manual.len(), 2);
        assert_eq!((manual[0].0, manual[0].1.aim), (PlayerId::PLAYER_1, -1.0));
        assert_eq!(manual[0].1.drive, 1.0);
        assert_eq!((manual[1].0, manual[1].1.power), (PlayerId::PLAYER_2, 1.0));
        assert_eq!(
            human_pilot_actions(&actions)
                .iter()
                .filter_map(SurfaceTankAction::decode)
                .collect::<Vec<_>>(),
            manual[..1]
        );
        assert!(!host.render_frames(viewport).is_empty());
        let fresh = create();
        let fresh = fresh
            .as_any()
            .downcast_ref::<SurfaceSortieClientScenario>()
            .unwrap();
        assert!((0..2).all(|seat| matches!(fresh.state.location(seat), PilotLocation::Aboard(_))));
    }

    #[test]
    fn learned_flight_preset_flies_goal_to_goal_and_ignores_human_interference() {
        let mut host = LEARNED_FLIGHT_REGISTRATION
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        let host = host
            .as_any_mut()
            .downcast_mut::<LearnedFlightClientScenario>()
            .unwrap();
        let interference = [SurfaceSortieAction {
            primary_held: true,
            horizontal: 1.0,
            interact_held: true,
            brake_held: true,
            claim_held: false,
        }
        .encode(PlayerId::PLAYER_2)];
        let mut first_arrival = None;
        for tick in 0..240 * 60 {
            host.step(&interference, Duration::from_nanos(16_666_667));
            if host.status.arrivals >= 1 && first_arrival.is_none() {
                first_arrival = Some(tick);
                assert!(host.status.label.contains("arrived at goal 1"));
            }
            if host.status.arrivals >= 2 {
                break;
            }
        }
        assert!(host.status.arrivals >= 2, "{:?}", host.status);
        assert_eq!(host.status.deadlines, 0, "{:?}", host.status);
        // Only the arming tick, before the controls accept input, is refused.
        assert!(host.status.errors <= 1, "{:?}", host.status);
        assert!(first_arrival.is_some_and(|tick| tick < 1800));
        assert_eq!(host.goal, 2);
        let before = host.status.clone();
        host.step(&[], Duration::ZERO);
        assert_eq!(host.status, before);
        let frames = host.render_frames(Viewport::new(800.0, 480.0));
        assert_eq!(
            hud::has_bot_diagnostic(&frames, 1),
            hud::bot_diagnostics_enabled()
        );
    }

    #[test]
    fn capture_mission_owns_the_expected_seat_and_pause_restart_preserve_boundaries() {
        for registration in [&COMBAT_REGISTRATION, &DUEL_REGISTRATION] {
            let make = || {
                registration
                    .create(
                        42,
                        &Settings {
                            material_combat: engine_common::MaterialCombatSettings {
                                mission: engine_common::MaterialCombatMission::Capture,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        Viewport::new(800.0, 480.0),
                        ScenarioStartMode::Normal,
                    )
                    .unwrap()
            };
            let mut host = make();
            let host = host
                .as_any_mut()
                .downcast_mut::<MaterialCombatClientScenario>()
                .unwrap();
            let seat = if registration.id == DUEL_REGISTRATION.id {
                0
            } else {
                1
            };
            let initial = host.tactical.as_ref().unwrap().telemetry().clone();
            let input = [SurfaceWeaponAction {
                laser: true,
                cannon: true,
            }
            .encode(PlayerId::from_index(seat).unwrap())];
            host.step(&input, Duration::ZERO);
            assert_eq!(host.tactical.as_ref().unwrap().telemetry(), &initial);
            assert_eq!(host.sortie.state.observation(0).tick, 0);
            for _ in 0..120 {
                host.step(&input, Duration::from_nanos(16_666_667));
            }
            assert!(
                host.tactical
                    .as_ref()
                    .unwrap()
                    .telemetry()
                    .started_tick
                    .is_some()
            );
            assert_eq!(host.sortie.state.combat_telemetry(seat).shells_fired, 0);
            assert_eq!(host.sortie.state.combat_telemetry(seat).laser_hit_ticks, 0);
            let frames = host.render_frames(Viewport::new(800.0, 480.0));
            assert_eq!(
                hud::has_bot_diagnostic(&frames, seat),
                hud::bot_diagnostics_enabled()
            );
            let reset = make();
            let reset = reset
                .as_any()
                .downcast_ref::<MaterialCombatClientScenario>()
                .unwrap();
            assert_eq!(reset.tactical.as_ref().unwrap().telemetry(), &initial);
        }
    }

    #[test]
    fn combat_host_maps_weapons_owns_p2_and_pauses_without_advancing_policy() {
        let mut host = COMBAT_REGISTRATION
            .create(
                42,
                &Settings::default(),
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        let host = host
            .as_any_mut()
            .downcast_mut::<MaterialCombatClientScenario>()
            .unwrap();
        let mut input = ClientInput::default();
        input.press(GameKey::TerrainDrill);
        input.press(GameKey::P1Cannon);
        let actions = host.map_input(&mut input, false);
        assert_eq!(
            actions
                .iter()
                .filter_map(SurfaceWeaponAction::decode)
                .collect::<Vec<_>>(),
            vec![(
                PlayerId::PLAYER_1,
                SurfaceWeaponAction {
                    laser: true,
                    cannon: true
                }
            )]
        );
        assert!(
            !actions
                .iter()
                .any(|a| SurfaceImpactAction::decode(a).is_some())
        );
        let interference = SurfaceWeaponAction {
            laser: true,
            cannon: true,
        }
        .encode(PlayerId::PLAYER_2);
        assert!(human_pilot_actions(&[interference]).is_empty());
        let before = host.brain.telemetry().clone();
        host.step(&actions, Duration::ZERO);
        assert_eq!(host.brain.telemetry(), &before);
        assert_eq!(host.sortie.state.observation(0).tick, 0);
        host.step(&actions, Duration::from_nanos(16_666_667));
        assert_eq!(host.sortie.state.observation(0).tick, 1);
        let frames = host.render_frames(Viewport::new(800.0, 480.0));
        assert_eq!(frames.len(), 5);
    }

    #[test]
    fn recovery_host_owns_p2_actions_and_resets_the_single_strike_driver() {
        let make = || {
            RECOVERY_REGISTRATION
                .create(
                    42,
                    &Settings::default(),
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        let mut host = make();
        let host = host
            .as_any_mut()
            .downcast_mut::<MaterialRecoveryClientScenario>()
            .unwrap();
        let initial = host.brain.telemetry().clone();
        let interference = [
            SurfaceImpactAction {
                held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_2),
            SurfaceSortieAction {
                primary_held: true,
                horizontal: 1.0,
                interact_held: true,
                brake_held: true,
                claim_held: false,
            }
            .encode(PlayerId::PLAYER_2),
        ];
        host.step(&interference, Duration::ZERO);
        assert_eq!(host.brain.telemetry(), &initial);
        assert!(!host.strike_sent);
        for _ in 0..180 * 60 {
            // Let the human leave while P2 captures; an idle landed opponent
            // now defends the planet. P2's interference must still be ignored.
            let mut actions = interference.to_vec();
            actions.push(
                SurfaceSortieAction {
                    primary_held: host.sortie.state.location(1)
                        == scenario_spacewars::surface_sortie::PilotLocation::OnFoot,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1),
            );
            host.step(&actions, Duration::from_nanos(16_666_667));
            if host.brain.telemetry().departed_tick.is_some() {
                break;
            }
        }
        assert!(
            host.brain.telemetry().departed_tick.is_some(),
            "{:?}",
            host.brain.telemetry()
        );
        assert_eq!(host.sortie.state.damage_observation(1).strikes, 1);
        assert_eq!(host.sortie.state.damage_observation(0).strikes, 0);
        let before = host.brain.telemetry().clone();
        host.step(&[], Duration::ZERO);
        assert_eq!(host.brain.telemetry(), &before);
        let frames = host.render_frames(Viewport::new(800.0, 480.0));
        assert_eq!(host.brain.label(), "recovered / flying again");
        assert_eq!(
            hud::has_bot_diagnostic(&frames, 1),
            hud::bot_diagnostics_enabled()
        );
        let fresh = make();
        let fresh = fresh
            .as_any()
            .downcast_ref::<MaterialRecoveryClientScenario>()
            .unwrap();
        assert_eq!(fresh.brain.telemetry(), &initial);
        assert!(!fresh.strike_sent);
    }

    #[test]
    fn impact_keys_and_gamepads_are_seat_local_and_release_on_disconnect() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let host = SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material(42, 2));
        input.press(GameKey::P1Cannon);
        input.press(GameKey::P1Wing);
        input.press(GameKey::P2ZoomOut);
        let impacts = |actions: Vec<Action>| {
            actions
                .iter()
                .filter_map(SurfaceImpactAction::decode)
                .collect::<Vec<_>>()
        };
        let actions = impacts(host.map_input(&mut input, false));
        assert_eq!(
            (actions[0].0, actions[0].1.held, actions[0].1.kind),
            (PlayerId::PLAYER_1, true, ImpactKind::Heavy)
        );
        assert_eq!(
            (actions[1].0, actions[1].1.held, actions[1].1.kind),
            (PlayerId::PLAYER_2, true, ImpactKind::Light)
        );
        input.release(GameKey::P1Cannon);
        input.release(GameKey::P1Wing);
        input.release(GameKey::P2ZoomOut);
        pads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                west: true,
                right_bumper: true,
                ..Default::default()
            },
        );
        let actions = impacts(host.map_input(&mut input, false));
        assert!(!actions[0].1.held);
        assert!(actions[1].1.held);
        assert_eq!(actions[1].1.kind, ImpactKind::Heavy);
        pads.borrow_mut().disconnect_seat(1);
        assert!(
            impacts(host.map_input(&mut input, false))
                .iter()
                .all(|(_, action)| !action.held)
        );
    }

    #[test]
    fn material_ai_host_ignores_p2_hardware_pauses_and_restarts_its_policy() {
        let make = || {
            PILOT_REGISTRATION
                .create(
                    42,
                    &Settings::default(),
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        let mut host = make();
        let host = host
            .as_any_mut()
            .downcast_mut::<MaterialPilotClientScenario>()
            .unwrap();
        let mut reference = host.sortie.state.clone();
        let mut brain = host.brain.clone();
        let interfering = [
            SurfaceWingAction { closed: true }.encode(PlayerId::PLAYER_2),
            SurfaceSortieAction {
                horizontal: 1.0,
                primary_held: true,
                interact_held: true,
                brake_held: true,
                claim_held: false,
            }
            .encode(PlayerId::PLAYER_2),
            SurfaceMiningAction {
                aim: engine_core::Vec2::Y,
                held: true,
                cycle: true,
            }
            .encode(PlayerId::PLAYER_2),
        ];
        let before = host.brain.telemetry().clone();
        host.step(&interfering, Duration::ZERO);
        assert_eq!(host.brain.telemetry(), &before);
        assert_eq!(host.sortie.state.observation(1).tick, 0);
        for _ in 0..180 * 60 {
            let o = reference.flight_pilot_observation(1, brain.site_request());
            let action = brain.intent(&o);
            // Identical real P1 takeoff in both controls keeps the capture
            // unopposed while the test still rejects all direct P2 inputs.
            let departure = SurfaceSortieAction {
                primary_held: reference.location(1)
                    == scenario_spacewars::surface_sortie::PilotLocation::OnFoot,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1);
            let mut expected = action.encode(PlayerId::PLAYER_2).to_vec();
            expected.push(departure.clone());
            SurfaceSortieScenario::step(
                &mut reference,
                &expected,
                Duration::from_nanos(16_666_667),
            );
            let mut actions = interfering.to_vec();
            actions.push(departure);
            host.step(&actions, Duration::from_nanos(16_666_667));
            assert_eq!(host.sortie.state.observation(1), reference.observation(1));
            if host.brain.telemetry().completed_tick.is_some() {
                break;
            }
        }
        assert!(
            host.brain.telemetry().completed_tick.is_some(),
            "{:?}",
            host.brain.telemetry()
        );
        let frames = host.render_frames(Viewport::new(800.0, 480.0));
        assert_eq!(frames.len(), 5);
        assert_eq!(
            hud::has_bot_diagnostic(&frames, 1),
            hud::bot_diagnostics_enabled()
        );
        let restarted = make();
        let restarted = restarted
            .as_any()
            .downcast_ref::<MaterialPilotClientScenario>()
            .unwrap();
        assert_eq!(restarted.brain.telemetry(), &before);
        assert_eq!(restarted.sortie.state.observation(1).tick, 0);
    }

    #[test]
    fn material_seats_map_mining_without_ship_weapons_and_release_on_disconnect() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let mut settings = Settings::default();
        settings.surface_expedition.players = engine_common::SurfaceExpeditionPlayers::Two;
        let mut scenario = TERRAIN_REGISTRATION
            .create(
                42,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        pads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                right_stick_y: -1.0,
                right_trigger: 1.0,
                right_bumper: true,
                north: true,
                ..Default::default()
            },
        );
        let actions = scenario.map_input(&mut input, false);
        let mining: Vec<_> = actions
            .iter()
            .filter_map(SurfaceMiningAction::decode)
            .collect();
        let wings: Vec<_> = actions
            .iter()
            .filter_map(SurfaceWingAction::decode)
            .collect();
        assert_eq!(
            wings,
            vec![
                (PlayerId::PLAYER_1, SurfaceWingAction::default()),
                (PlayerId::PLAYER_2, SurfaceWingAction { closed: true })
            ]
        );
        assert_eq!(mining[0], (0, SurfaceMiningAction::default()));
        assert_eq!(
            mining[1],
            (
                1,
                SurfaceMiningAction {
                    aim: -engine_core::Vec2::Y,
                    held: true,
                    cycle: true
                }
            )
        );
        assert!(
            actions
                .iter()
                .all(|a| scenario_spacewars::SpacewarsAction::decode(a).is_none())
        );
        scenario.step(&actions, Duration::from_secs_f64(1.0 / 60.0));
        assert_eq!(scenario.registration().id, "spacewars-terrain");
        assert_eq!(scenario.render_frames(Viewport::new(800.0, 480.0)).len(), 5);
        pads.borrow_mut().disconnect_seat(1);
        let released = scenario.map_input(&mut input, false);
        assert!(
            released
                .iter()
                .filter_map(SurfaceWingAction::decode)
                .all(|(_, a)| !a.closed)
        );
        assert!(
            released
                .iter()
                .filter_map(SurfaceMiningAction::decode)
                .all(|(_, action)| action == SurfaceMiningAction::default())
        );
    }

    #[test]
    fn material_claim_and_excavation_render_with_the_shared_pilot_hud() {
        let mut scenario =
            SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material(42, 1));
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        scenario.step(
            &[SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        scenario.step(
            &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
            dt,
        );
        for _ in 0..220 {
            scenario.step(
                &[SurfaceSortieAction {
                    claim_held: true,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1)],
                dt,
            );
        }
        let observation = scenario.state.observation(0);
        assert_eq!(
            observation.planet_claim.as_ref().unwrap().owner,
            Some(PlayerId::PLAYER_1)
        );
        check_render(
            &scenario,
            Viewport::new(800.0, 480.0),
            "on-foot-material-claimed",
        );
        let flag = observation.planet_claim.unwrap().flag.unwrap();
        for tick in 0..25 {
            scenario.step(
                &[SurfaceMiningAction {
                    aim: flag.position - scenario.state.observation(0).position,
                    held: tick > 1,
                    cycle: tick == 0,
                }
                .encode(PlayerId::PLAYER_1)],
                dt,
            );
        }
        assert!(scenario.state.terrain_diagnostics().removed_cells > 0);
        check_render(
            &scenario,
            Viewport::new(800.0, 480.0),
            "on-foot-material-excavated",
        );
    }

    #[test]
    fn expedition_seats_have_independent_keyboard_pad_and_disconnect_controls() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let settings = Settings {
            surface_expedition: engine_common::SurfaceExpeditionSettings {
                players: engine_common::SurfaceExpeditionPlayers::Two,
            },
            ..Settings::default()
        };
        let scenario = EXPEDITION_REGISTRATION
            .create(
                0,
                &settings,
                Viewport::new(1280.0, 720.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        input.press(GameKey::P2TurnLeft);
        input.press(GameKey::P2Thrust);
        input.press(GameKey::P2Reverse);
        let actions = scenario.map_input(&mut input, false);
        assert_eq!(actions.len(), 2);
        assert_eq!(
            SurfaceSortieAction::decode(&actions[0]),
            Some((PlayerId::PLAYER_1, SurfaceSortieAction::default()))
        );
        assert_eq!(
            SurfaceSortieAction::decode(&actions[1]),
            Some((
                PlayerId::PLAYER_2,
                SurfaceSortieAction {
                    horizontal: -1.0,
                    primary_held: true,
                    interact_held: true,
                    brake_held: false,
                    claim_held: false,
                }
            ))
        );
        input.release(GameKey::P2TurnLeft);
        input.release(GameKey::P2Thrust);
        input.release(GameKey::P2Reverse);
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                ..GamepadSeatInput::default()
            },
        );
        pads.borrow_mut().set_seat(
            1,
            GamepadSeatInput {
                connected: true,
                dpad_left: true,
                dpad_down: true,
                south: true,
                east: true,
                ..GamepadSeatInput::default()
            },
        );
        let actions = scenario.map_input(&mut input, false);
        assert_eq!(
            SurfaceSortieAction::decode(&actions[0])
                .unwrap()
                .1
                .horizontal,
            1.0
        );
        assert_eq!(
            SurfaceSortieAction::decode(&actions[1]).unwrap().1,
            SurfaceSortieAction {
                horizontal: -1.0,
                primary_held: true,
                interact_held: true,
                brake_held: true,
                claim_held: false,
            }
        );
        pads.borrow_mut().disconnect_seat(1);
        let actions = scenario.map_input(&mut input, false);
        assert_eq!(
            SurfaceSortieAction::decode(&actions[1]).unwrap().1,
            SurfaceSortieAction::default()
        );
        assert_eq!(
            SurfaceSortieAction::decode(&actions[0])
                .unwrap()
                .1
                .horizontal,
            1.0
        );
        let solo = EXPEDITION_REGISTRATION
            .create(
                0,
                &Settings::default(),
                Viewport::new(1280.0, 720.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(solo.map_input(&mut input, false).len(), 1);
        let fixture = REGISTRATION
            .create(
                0,
                &settings,
                Viewport::new(1280.0, 720.0),
                ScenarioStartMode::Normal,
            )
            .unwrap();
        assert_eq!(
            fixture.map_input(&mut input, false).len(),
            1,
            "Expedition settings cannot change the pinned labs"
        );
    }

    #[test]
    fn expedition_two_player_frames_have_separate_cameras_maps_and_readable_huds() {
        let mut scenario =
            SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_expedition(0, 2));
        for _ in 0..120 {
            scenario.step(&[], Duration::from_secs_f64(1.0 / 60.0));
        }
        for on_foot in [false, true] {
            if on_foot {
                scenario.step(
                    &[PlayerId::PLAYER_1, PlayerId::PLAYER_2].map(|player| {
                        SurfaceSortieAction {
                            interact_held: true,
                            ..Default::default()
                        }
                        .encode(player)
                    }),
                    Duration::from_secs_f64(1.0 / 60.0),
                );
                for player in 0..2 {
                    assert_eq!(
                        scenario.state.location(player),
                        scenario_spacewars::surface_sortie::PilotLocation::OnFoot
                    );
                }
            }
            for viewport in [
                Viewport::new(1280.0, 720.0),
                Viewport::new(800.0, 480.0),
                Viewport::new(800.0, 1280.0),
            ] {
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames.len(), 5);
                assert_ne!(frames[0].camera.center, frames[1].camera.center);
                let layout = scenario.frame_layout();
                let panes = crate::render::frame_viewports(viewport, 4, layout);
                assert_eq!(panes[0].width, viewport.width / 2.0);
                assert_eq!(panes[1].x, viewport.width / 2.0);
                for player in 0..2 {
                    assert!(panes[player + 2].x >= panes[player].x);
                    assert!(
                        panes[player + 2].x + panes[player + 2].width
                            <= panes[player].x + panes[player].width
                    );
                    let footprint = frames[player + 2]
                        .ordered_layers()
                        .into_iter()
                        .find(|layer| layer.z == 0)
                        .unwrap();
                    let engine_common::RenderPrimitive::Polygon(polygon) = &footprint.primitives[0]
                    else {
                        panic!("camera footprint");
                    };
                    let width = (polygon.points[1].x - polygon.points[0].x)
                        .hypot(polygon.points[1].y - polygon.points[0].y);
                    assert!(
                        (width - frames[player].camera.height * panes[player].aspect_ratio()).abs()
                            < 0.001
                    );
                    assert_eq!(
                        polygon.points.as_slice(),
                        frames[player]
                            .camera
                            .viewport_corners(panes[player].aspect_ratio())
                            .as_slice()
                    );
                }
                assert_eq!(frames.len(), 5);
                assert!(
                    frames[2..4]
                        .iter()
                        .all(|map| crate::raster::primitive_count(std::slice::from_ref(map)) > 0)
                );
                let overlay = crate::render::raster_text_overlay(&frames, viewport, layout);
                for player in 0..2 {
                    let label = format!(
                        "P{} · {}",
                        player + 1,
                        if on_foot { "ON FOOT" } else { "SHIP" }
                    );
                    assert!(
                        overlay
                            .iter()
                            .any(|primitive| primitive.text.starts_with(&label))
                    );
                }
                let image = crate::raster::RasterRenderer::new().image_from_frames_with_layout(
                    &frames,
                    viewport,
                    layout,
                    crate::raster::RasterOptions::default(),
                );
                let pixels = image.to_rgb8().unwrap();
                for player in 0..2 {
                    let count = pixels
                        .as_slice()
                        .iter()
                        .enumerate()
                        .filter(|(i, pixel)| {
                            let x = i % pixels.width() as usize;
                            let y = i / pixels.width() as usize;
                            let own_color = if player == 0 {
                                pixel.r > 200 && pixel.g < 80
                            } else {
                                pixel.g > 200 && pixel.r < 80
                            };
                            x / (pixels.width() as usize / 2) == player
                                && y > pixels.height() as usize / 3
                                && y < pixels.height() as usize * 3 / 4
                                && own_color
                                && pixel.b < 80
                        })
                        .count();
                    assert!(
                        count > 100,
                        "player {player} geometry missing at {viewport:?}: {count}"
                    );
                }
                if let Some(directory) = std::env::var_os("SPACEWARS_SORTIE_ARTIFACTS") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let file = std::fs::File::create(directory.join(format!(
                        "expedition-pair-{}x{}-foot-{on_foot}.png",
                        viewport.width, viewport.height
                    )))
                    .unwrap();
                    let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                    encoder.set_color(png::ColorType::Rgb);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(pixels.as_bytes())
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn generated_diagnostic_is_selectable_reproducible_and_renders_the_whole_world() {
        use scenario_spacewars::surface_sortie::compatibility::GeneratedSurfaceCase;
        for seed in [0, 2] {
            let mut scenario = GENERATED_REGISTRATION
                .create(
                    seed,
                    &Settings::default(),
                    Viewport::new(1280.0, 720.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap();
            assert_eq!(scenario.registration().id, "surface-sortie-generated");
            for _ in 0..60 {
                scenario.step(
                    &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                    Duration::from_secs_f64(1.0 / 60.0),
                );
            }
            let scenario = scenario
                .as_any()
                .downcast_ref::<SurfaceSortieClientScenario>()
                .unwrap();
            assert_eq!(
                scenario.state.observation(0).generated_case,
                Some(GeneratedSurfaceCase::new(seed, 0, 0))
            );
            let mut replay = SurfaceSortieClientScenario::new(
                GeneratedSurfaceCase::new(seed, 0, 0).init().unwrap(),
            );
            for _ in 0..60 {
                replay.step(
                    &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                    Duration::from_secs_f64(1.0 / 60.0),
                );
            }
            assert_eq!(scenario.state.observation(0), replay.state.observation(0));
            for viewport in [Viewport::new(1280.0, 720.0), Viewport::new(1280.0, 1400.0)] {
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames, scenario.render_frames(viewport));
                let overlay =
                    crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout());
                assert!(
                    overlay
                        .iter()
                        .any(|primitive| primitive.text.starts_with("GENERATED / UNTUNED"))
                );
                let planets = frames[1]
                    .ordered_layers()
                    .iter()
                    .filter(|layer| layer.z == -10)
                    .map(|layer| layer.primitives.len())
                    .sum::<usize>();
                assert_eq!(planets, GeneratedSurfaceCase::planet_count(seed));
                check_render(
                    scenario,
                    viewport,
                    &format!(
                        "generated-seed{seed}-{}x{}",
                        viewport.width, viewport.height
                    ),
                );
            }
        }
    }

    #[test]
    fn keyboard_and_nes_pad_produce_the_same_context_neutral_intent() {
        let scenario = SurfaceSortieClientScenario::new(SurfaceSortieScenario::init(
            SurfaceMotionPreset::default(),
            0,
        ));
        let mut keyboard = ClientInput::default();
        for key in [
            GameKey::P1TurnLeft,
            GameKey::P1Laser,
            GameKey::P1Reverse,
            GameKey::P1Brake,
        ] {
            keyboard.press(key);
        }
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_left: true,
                dpad_down: true,
                south: true,
                east: true,
                ..GamepadSeatInput::default()
            },
        );
        let mut input = ClientInput::new(Rc::clone(&pads));
        assert_eq!(
            scenario.map_input(&mut keyboard, false),
            scenario.map_input(&mut input, false)
        );
        pads.borrow_mut().set_seat(0, GamepadSeatInput::default());
        assert_eq!(
            scenario.map_input(&mut input, false),
            vec![SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)]
        );
    }

    #[test]
    fn outpost_capture_progress_and_owner_flag_render_in_both_backends() {
        for state in [
            SurfaceMotionPreset::Stationary,
            SurfaceMotionPreset::Orbit,
            SurfaceMotionPreset::GeneratedSurfaceV1,
        ]
        .map(|preset| SurfaceSortieScenario::init(preset, 0))
        .into_iter()
        {
            let mut scenario = SurfaceSortieClientScenario::new(state);
            let dt = Duration::from_secs_f64(1.0 / 60.0);
            for frame in 0..120 {
                scenario.step(
                    &[SurfaceSortieAction {
                        interact_held: frame == 60,
                        ..SurfaceSortieAction::default()
                    }
                    .encode(PlayerId::PLAYER_1)],
                    dt,
                );
            }
            for _ in 0..600 {
                let observation = scenario.state.observation(0);
                if observation
                    .position
                    .distance_to(observation.outpost.as_ref().unwrap().position)
                    < 2.35
                {
                    break;
                }
                scenario.step(
                    &[SurfaceSortieAction {
                        horizontal: 1.0,
                        ..SurfaceSortieAction::default()
                    }
                    .encode(PlayerId::PLAYER_1)],
                    dt,
                );
            }
            for _ in 0..60 {
                scenario.step(
                    &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                    dt,
                );
            }
            let partial = scenario.state.observation(0).outpost.unwrap();
            assert!(partial.capture_progress > 0.0 && partial.capture_progress < 1.0);
            let viewport = Viewport::new(1280.0, 720.0);
            check_render(&scenario, viewport, "on-foot-capturing");
            for _ in 0..180 {
                scenario.step(
                    &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                    dt,
                );
            }
            let observation = scenario.state.observation(0);
            assert_eq!(
                observation.outpost.as_ref().unwrap().owner,
                Some(observation.owner)
            );
            assert!(observation.outpost.as_ref().unwrap().repaired_health > 0.0);
            for viewport in [viewport, Viewport::new(1280.0, 1400.0)] {
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames, scenario.render_frames(viewport));
                let overlay =
                    crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout());
                assert!(
                    !overlay
                        .iter()
                        .any(|p| p.text == "capturing; stay beside the terminal"),
                    "completed capture prompt should clear"
                );
                assert!(
                    overlay
                        .iter()
                        .any(|primitive| primitive.text == "P1 OUTPOST")
                );
                let name = if viewport.height > viewport.width {
                    "on-foot-secured-portrait"
                } else {
                    "on-foot-secured"
                };
                check_render(&scenario, viewport, name);
                // Check the actual owner-colored flag, not just a text/model entry.
                let up = observation.outpost.as_ref().unwrap().surface_normal;
                let flag = observation.outpost.as_ref().unwrap().position
                    + up * 3.15
                    + engine_core::Vec2::new(up.y, -up.x) * 1.3;
                let projected = frames[0].camera.world_to_viewport(
                    engine_common::RenderPoint::new(flag.x, flag.y),
                    viewport.aspect_ratio(),
                );
                let image = crate::raster::RasterRenderer::new().image_from_frames_with_layout(
                    &frames,
                    viewport,
                    scenario.frame_layout(),
                    crate::raster::RasterOptions::default(),
                );
                let pixels = image.to_rgb8().unwrap();
                let x = (projected.x * pixels.width() as f32) as usize;
                let y = (projected.y * pixels.height() as f32) as usize;
                let pixel = pixels.as_slice()[y * pixels.width() as usize + x];
                assert!(
                    pixel.r > 200 && pixel.g < 80 && pixel.b < 80,
                    "missing owner flag: {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn expedition_flags_and_planet_ownership_render_without_outposts() {
        use engine_common::{RenderColor, RenderPrimitive};
        use scenario_spacewars::surface_sortie::PlanetClaimPhase;
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for players in [1, 2] {
            let mut scenario = SurfaceSortieClientScenario::new(
                SurfaceSortieScenario::init_expedition(0, players),
            );
            for _ in 0..120 {
                scenario.step(&[], dt);
            }
            scenario.step(
                &[SurfaceSortieAction {
                    interact_held: true,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1)],
                dt,
            );
            scenario.step(
                &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                dt,
            );
            for secured in [false, true] {
                for _ in 0..if secured { 180 } else { 90 } {
                    scenario.step(
                        &[SurfaceSortieAction {
                            claim_held: true,
                            ..Default::default()
                        }
                        .encode(PlayerId::PLAYER_1)],
                        dt,
                    );
                }
                let observation = scenario.state.observation(0);
                assert!(observation.outposts.is_empty());
                assert!(observation.outpost.is_none());
                let claim = observation.planet_claim.as_ref().unwrap();
                let flag = claim.flag.unwrap();
                assert_eq!(claim.owner, secured.then_some(PlayerId::PLAYER_1));
                assert_eq!(
                    claim.phase,
                    if secured {
                        PlanetClaimPhase::Idle
                    } else {
                        PlanetClaimPhase::Raising
                    }
                );
                if !secured {
                    assert!(flag.raised_fraction > 0.25 && flag.raised_fraction < 1.0);
                }
                for viewport in [
                    Viewport::new(1280.0, 720.0),
                    Viewport::new(800.0, 480.0),
                    Viewport::new(800.0, 1280.0),
                ] {
                    let frames = scenario.render_frames(viewport);
                    let layout = scenario.frame_layout();
                    let panes = crate::render::frame_viewports(viewport, frames.len(), layout);
                    assert_eq!(frames.len(), players * 2 + 1);
                    let overlay = crate::render::raster_text_overlay(&frames, viewport, layout);
                    assert_eq!(
                        overlay.iter().any(|p| p.text == "Raising your flag"),
                        !secured
                    );
                    if !secured {
                        assert!(
                            overlay
                                .iter()
                                .any(|p| p.text == format!("{:.0}%", claim.progress * 100.0))
                        );
                    }
                    assert!(
                        overlay
                            .iter()
                            .all(|p| !p.text.to_lowercase().contains("terminal")
                                && !p.text.to_lowercase().contains("repair"))
                    );
                    // Both overviews agree: only the claimed planet changes color.
                    for map in &frames[players..players * 2] {
                        let planets = map
                            .ordered_layers()
                            .into_iter()
                            .find(|layer| layer.z == -10)
                            .unwrap();
                        assert_eq!(planets.primitives.len(), observation.planet_claims.len());
                        for (planet, primitive) in planets.primitives.iter().enumerate() {
                            let RenderPrimitive::Circle(circle) = primitive else {
                                panic!("planet circle");
                            };
                            let color = circle.fill.unwrap().color;
                            if secured && planet == 0 {
                                assert_eq!(color, RenderColor::rgb(1.0, 0.0, 0.0));
                            } else {
                                assert_eq!(color, RenderColor::rgb(0.25, 0.93, 0.8));
                            }
                        }
                        let markers = map
                            .ordered_layers()
                            .into_iter()
                            .find(|layer| layer.z == 2)
                            .unwrap();
                        assert!(markers.primitives.iter().any(|p| matches!(p, RenderPrimitive::Polygon(polygon) if polygon.points.len() == 3 && polygon.fill.unwrap().color == RenderColor::rgb(1.0, 0.0, 0.0))));
                    }
                    let image = crate::raster::RasterRenderer::new().image_from_frames_with_layout(
                        &frames,
                        viewport,
                        layout,
                        crate::raster::RasterOptions::default(),
                    );
                    let pixels = image.to_rgb8().unwrap();
                    // Sample inside the actual flag cloth, above the spaceling.
                    let up = flag.normal;
                    let point = flag.position
                        + up * (0.45 + flag.raised_fraction * 2.7)
                        + engine_core::Vec2::new(up.y, -up.x) * 0.6;
                    let projected = frames[0].camera.world_to_viewport(
                        engine_common::RenderPoint::new(point.x, point.y),
                        panes[0].aspect_ratio(),
                    );
                    let x = (panes[0].x + projected.x * panes[0].width) as usize;
                    let y = (panes[0].y + projected.y * panes[0].height) as usize;
                    let pixel = pixels.as_slice()[y * pixels.width() as usize + x];
                    assert!(
                        pixel.r > 200 && pixel.g < 80 && pixel.b < 80,
                        "missing flag cloth: players={players} secured={secured} viewport={viewport:?} {pixel:?}"
                    );
                    if let Some(directory) = std::env::var_os("SPACEWARS_SORTIE_ARTIFACTS") {
                        let directory = std::path::PathBuf::from(directory);
                        std::fs::create_dir_all(&directory).unwrap();
                        let file = std::fs::File::create(directory.join(format!(
                            "planet-claim-p{players}-secured-{secured}-{}x{}.png",
                            viewport.width, viewport.height
                        )))
                        .unwrap();
                        let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                        encoder.set_color(png::ColorType::Rgb);
                        encoder.set_depth(png::BitDepth::Eight);
                        encoder
                            .write_header()
                            .unwrap()
                            .write_image_data(pixels.as_bytes())
                            .unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn expedition_recovery_is_playable_with_the_minimal_pad_and_visible_in_both_backends() {
        use scenario_spacewars::ShipForm;
        use scenario_spacewars::surface_sortie::{LandingPhase, PilotLocation};
        let mut scenario =
            SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_expedition(0, 2));
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let advance =
            |scenario: &mut SurfaceSortieClientScenario, input: &mut ClientInput, ticks| {
                for _ in 0..ticks {
                    let actions = scenario.map_input(input, false);
                    scenario.step(&actions, Duration::from_secs_f64(1.0 / 60.0));
                }
            };
        advance(&mut scenario, &mut input, 120);
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                south: true,
                east: true,
                dpad_down: true,
                ..Default::default()
            },
        );
        advance(&mut scenario, &mut input, 181);
        assert_eq!(
            scenario.state.observation(0).vehicle_form,
            ShipForm::EscapePod
        );
        assert!(scenario.state.observation(1).ship_available);
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                ..Default::default()
            },
        );
        advance(&mut scenario, &mut input, 300);
        assert_eq!(
            scenario.state.observation(0).landing.phase,
            LandingPhase::Landed
        );
        for stage in ["pod", "rebuilding", "replacement"] {
            if stage == "rebuilding" {
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        east: true,
                        ..Default::default()
                    },
                );
                advance(&mut scenario, &mut input, 1);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        ..Default::default()
                    },
                );
                advance(&mut scenario, &mut input, 1);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        dpad_up: true,
                        ..Default::default()
                    },
                );
                advance(&mut scenario, &mut input, 220);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        ..Default::default()
                    },
                );
                advance(&mut scenario, &mut input, 179);
                assert_eq!(
                    scenario.state.observation(0).location,
                    PilotLocation::OnFoot
                );
                let progress = scenario
                    .state
                    .observation(0)
                    .recovery
                    .unwrap()
                    .rebuild_progress;
                assert!(progress > 0.1 && progress < 0.9, "{progress}");
            } else if stage == "replacement" {
                advance(&mut scenario, &mut input, 500);
                assert!(scenario.state.observation(0).ship_available);
                assert_eq!(scenario.state.observation(0).recovery.unwrap().rebuilds, 1);
            }
            for viewport in [
                Viewport::new(1280.0, 720.0),
                Viewport::new(800.0, 480.0),
                Viewport::new(800.0, 1280.0),
            ] {
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames.len(), 5);
                let labels =
                    crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout());
                assert!(labels.iter().any(|p| p.text.starts_with(if stage == "pod" {
                    "P1 · POD"
                } else {
                    "P1 · ON FOOT"
                })));
                assert!(labels.iter().any(|p| p.text.starts_with("P2 · SHIP")));
                assert!(
                    !labels
                        .iter()
                        .any(|p| p.text.contains("Vehicle lost; restart"))
                );
                if stage == "rebuilding" {
                    assert!(labels.iter().any(|p| p.text == "Rebuilding ship"));
                }
                let image = crate::raster::RasterRenderer::new().image_from_frames_with_layout(
                    &frames,
                    viewport,
                    scenario.frame_layout(),
                    crate::raster::RasterOptions::default(),
                );
                let pixels = image.to_rgb8().unwrap();
                assert!(
                    pixels
                        .as_slice()
                        .iter()
                        .filter(|p| if stage == "pod" {
                            // The existing pod mesh has a blue cockpit/nose.
                            p.b > 200 && p.r < 80 && p.g < 80
                        } else {
                            p.r > 200 && p.g < 80 && p.b < 80
                        })
                        .count()
                        > 20,
                    "missing P1 actor: {stage} {viewport:?}"
                );
                if let Some(directory) = std::env::var_os("SPACEWARS_SORTIE_ARTIFACTS") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let file = std::fs::File::create(directory.join(format!(
                        "recovery-{stage}-{}x{}.png",
                        viewport.width, viewport.height
                    )))
                    .unwrap();
                    let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                    encoder.set_color(png::ColorType::Rgb);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(pixels.as_bytes())
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn registered_fixture_renders_and_restarts_in_both_backends() {
        for registration in [
            &REGISTRATION,
            &ORBIT_REGISTRATION,
            &WORLD_REGISTRATION,
            &EXPEDITION_REGISTRATION,
            &TERRAIN_REGISTRATION,
        ] {
            let viewport = Viewport::new(1280.0, 720.0);
            let mut scenario = registration
                .create(0, &Settings::default(), viewport, ScenarioStartMode::Normal)
                .unwrap();
            let initial = scenario.render_frames(viewport);
            for tick in 0..90 {
                scenario.step(
                    &[SurfaceSortieAction {
                        interact_held: tick == 60,
                        ..SurfaceSortieAction::default()
                    }
                    .encode(PlayerId::PLAYER_1)],
                    Duration::from_secs_f64(1.0 / 60.0),
                );
                if tick == 59 {
                    check_render(&*scenario, viewport, "aboard");
                    check_render(&*scenario, Viewport::new(1280.0, 1400.0), "aboard-portrait");
                }
            }
            let frames = scenario.render_frames(viewport);
            assert_eq!(frames, scenario.render_frames(viewport));
            assert_ne!(frames, initial);
            check_render(&*scenario, viewport, "on-foot");
            check_render(
                &*scenario,
                Viewport::new(1280.0, 1400.0),
                "on-foot-portrait",
            );
            assert!(matches!(
                scenario
                    .as_any()
                    .downcast_ref::<SurfaceSortieClientScenario>()
                    .unwrap()
                    .state
                    .location(0),
                scenario_spacewars::surface_sortie::PilotLocation::OnFoot
            ));
            let fresh = registration
                .create(0, &Settings::default(), viewport, ScenarioStartMode::Normal)
                .unwrap();
            assert_eq!(initial, fresh.render_frames(viewport));
        }
    }

    fn check_render(scenario: &dyn ClientScenario, viewport: Viewport, name: &str) {
        use crate::raster::{RasterOptions, RasterRenderer};
        let frames = scenario.render_frames(viewport);
        assert_eq!(frames.len(), 3);
        assert!(crate::raster::primitive_count(&frames[..1]) > 0);
        assert!(crate::raster::primitive_count(&frames[1..2]) > 0);
        let overlay =
            crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout());
        let label = if name.starts_with("on-foot") {
            "P1 · ON FOOT"
        } else {
            "P1 · SHIP"
        };
        assert!(overlay.iter().any(|p| p.text.starts_with(label)));
        let image = RasterRenderer::new().image_from_frames_with_layout(
            &frames,
            viewport,
            scenario.frame_layout(),
            RasterOptions::default(),
        );
        let pixels = image.to_rgb8().unwrap();
        // Preserve failing frames too: visibility assertions should be inspectable.
        if let Some(directory) = std::env::var_os("SPACEWARS_SORTIE_ARTIFACTS") {
            let directory = std::path::PathBuf::from(directory);
            let directory = if directory.is_absolute() {
                directory
            } else {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .join(directory)
            };
            std::fs::create_dir_all(&directory).unwrap();
            let file = std::fs::File::create(
                directory.join(format!("{name}-{}.png", scenario.registration().id)),
            )
            .unwrap();
            let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(pixels.as_bytes())
                .unwrap();
        }
        let ship_pixels = pixels
            .as_slice()
            .iter()
            .filter(|p| p.r > 200 && p.g < 80 && p.b < 80)
            .count();
        assert!(ship_pixels > 100, "missing ship in {name}: {ship_pixels}");
        if name.starts_with("on-foot") {
            let position = scenario
                .as_any()
                .downcast_ref::<SurfaceSortieClientScenario>()
                .unwrap()
                .state
                .observation(0)
                .position;
            let projected = frames[0].camera.world_to_viewport(
                engine_common::RenderPoint::new(position.x, position.y),
                viewport.aspect_ratio(),
            );
            let center_x = projected.x * pixels.width() as f32;
            let center_y = projected.y * pixels.height() as f32;
            let suit_pixels = pixels
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, p)| {
                    let x = i % pixels.width() as usize;
                    let y = i / pixels.width() as usize;
                    (x as f32 - center_x).abs() < 60.0
                        && (y as f32 - center_y).abs() < 60.0
                        && p.r > 200
                        && p.g > 80
                        && p.g < 190
                        && p.b < 100
                })
                .count();
            // This checks suit fill, not its white limbs/helmet. At half size
            // its projected area is a quarter of the original fixture's suit.
            let minimum = (20.0 * scenario_spacewars::spaceling_geometry::SCALE.powi(2)) as usize;
            assert!(
                suit_pixels >= minimum,
                "missing on-foot actor: {suit_pixels}"
            );
        }
    }

    #[test]
    fn neural_brain_drives_on_foot_surface_expedition_pilot_and_yields_to_human() {
        let mut state = SurfaceSortieScenario::init(SurfaceMotionPreset::default(), 0);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        // Settle the ship and disembark pilot 0 onto the planet surface.
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction {
                interact_held: true,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert_eq!(state.location(0), PilotLocation::OnFoot);
        // Release the exit button so the transfer gate rearms before measuring
        // 30 consecutive armed neural decisions.
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert!(state.controls_armed(0));
        for _ in 0..30 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }

        let genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            23,
            0,
            engine_common::brain_controls::BrainBinding::spaceling(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "sortie-sp",
            "Sortie SP",
            genome,
            BodyProfile::spaceling(),
        )
        .unwrap();
        let mut scenario = SurfaceSortieClientScenario::new(state).with_on_foot_brain(Some(driver));
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(diag.contains("spaceling_p1_brain=sortie-sp"), "{diag}");
        assert!(diag.contains("spaceling_p1_brain_decisions=30"), "{diag}");

        // Non-neutral human movement yields cleanly without incrementing brain decisions.
        scenario.step(
            &[SurfaceSortieAction {
                horizontal: 1.0,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("spaceling_p1_brain_decisions=30")
        );
    }

    #[test]
    fn spacewars_ship_brain_drives_live_ship_and_yields_to_human_input() {
        let dt = Duration::from_nanos(16_666_667);
        let mut state = SurfaceSortieScenario::init_material(17, 1);
        assert!(matches!(state.location(0), PilotLocation::Aboard(_)));
        // Synchronize initial material query pipeline before attaching the live brain.
        SurfaceSortieScenario::step(&mut state, &[], dt);

        let genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            29,
            0,
            engine_common::brain_controls::BrainBinding::ship(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "sortie-ship",
            "Sortie Ship",
            genome,
            BodyProfile::ship(),
        )
        .unwrap();
        let mut scenario = SurfaceSortieClientScenario::new(state).with_ship_brain(Some(driver));
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(diag.contains("ship_p1_brain=sortie-ship"), "{diag}");
        assert!(diag.contains("ship_p1_brain_decisions=30"), "{diag}");

        // Non-neutral human flight/wing input yields cleanly without incrementing ship brain decisions.
        scenario.step(
            &[SurfaceSortieAction {
                horizontal: 1.0,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        scenario.step(
            &[SurfaceWingAction { closed: true }.encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("ship_p1_brain_decisions=30")
        );
    }

    #[test]
    fn c3_pilot_rearms_transfer_gate_and_yields_scene_controller_to_human() {
        let dt = Duration::from_nanos(16_666_667);
        let mut state = SurfaceSortieScenario::init_material(17, 1);
        SurfaceSortieScenario::step(&mut state, &[], dt);

        let genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            41,
            0,
            engine_common::brain_controls::BrainBinding::spaceling(),
        ));
        let driver = LiveCreatureDriver::from_genome(
            "sortie-pilot-rearm",
            "Sortie Pilot Rearm",
            genome,
            BodyProfile::spaceling(),
        )
        .unwrap();
        let mut scenario = SurfaceSortieClientScenario::new(state).with_on_foot_brain(Some(driver));

        // Idle human aboard ship must NOT be reported with a C3 ship goal (N3).
        let idle_scene = scenario.scene_state().unwrap();
        let idle_ship = idle_scene
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap();
        assert_eq!(
            idle_ship.controller,
            spacewars_control::SceneActorController::Human
        );
        assert!(idle_ship.current_goal.is_none());

        // Let the ship settle, then exit onto the planet surface so controls_armed flips false.
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        scenario.step(
            &[SurfaceSortieAction {
                interact_held: true,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert_eq!(scenario.state.location(0), PilotLocation::OnFoot);
        assert!(!scenario.state.controls_armed(0));

        // B5: Neutral input + C3 pilot must rearm controls_armed on the next tick
        // instead of holding it disarmed forever.
        for _ in 0..10 {
            scenario.step(&[], dt);
        }
        assert!(
            scenario.state.controls_armed(0),
            "C3 pilot must rearm controls_armed after exiting ship (B5)"
        );
        let c3_scene = scenario.scene_state().unwrap();
        let pilot_c3 = c3_scene
            .actors
            .iter()
            .find(|a| a.id == "spacewars.pilot:0")
            .unwrap();
        assert_eq!(
            pilot_c3.controller,
            spacewars_control::SceneActorController::C3
        );
        assert!(scenario.on_foot_brains[0].as_ref().unwrap().decisions > 0);

        // N3: Active manual input must flip scene_state controller to Human and clear C3 goal.
        scenario.step(
            &[SurfaceSortieAction {
                horizontal: 1.0,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        let manual_scene = scenario.scene_state().unwrap();
        let pilot_manual = manual_scene
            .actors
            .iter()
            .find(|a| a.id == "spacewars.pilot:0")
            .unwrap();
        assert_eq!(
            pilot_manual.controller,
            spacewars_control::SceneActorController::Human
        );
        assert!(pilot_manual.current_goal.is_none());
    }

    #[test]
    fn director_leases_cover_ship_pilot_and_hatch_transfers() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneClearRequest, SceneDirectRequest,
        };

        let dt = Duration::from_nanos(16_666_667);
        let mut state = SurfaceSortieScenario::init_material(17, 1);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let mut scenario = SurfaceSortieClientScenario::new(state);

        // Let the ship settle onto the starting planet surface so it is landed.
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(matches!(
            scenario.state.location(0),
            PilotLocation::Aboard(_)
        ));

        // 1. Discrete `exit_ship` on landed ship transitions pilot from Aboard -> OnFoot -> arrived.
        let exit_res = scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(DirectorDirective::ExitShip, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(exit_res.actor, "spacewars.ship:0");
        for _ in 0..20 {
            scenario.step(&[], dt);
            if scenario.state.location(0) == PilotLocation::OnFoot {
                break;
            }
        }
        assert_eq!(
            scenario.state.location(0),
            PilotLocation::OnFoot,
            "exit_ship lease must transition landed ship pilot to OnFoot via ordinary interact edge"
        );
        // Step a few ticks so lease reconciles to arrived and transfer gate rearms.
        for _ in 0..5 {
            scenario.step(&[], dt);
        }
        let after_exit = scenario.scene_state().unwrap();
        let ship_actor = after_exit
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap();
        assert_eq!(ship_actor.lease.as_ref().unwrap().status, "arrived");
        assert!(scenario.state.controls_armed(0));

        // 2. Clear ship lease and direct pilot `go_to`, checking human override priority.
        let cleared = scenario
            .clear_scene_leases(&SceneClearRequest::new(Some("spacewars.ship:0".into())))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["spacewars.ship:0".to_owned()]);
        let pilot_pos = scenario
            .scene_state()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "spacewars.pilot:0")
            .unwrap()
            .pos;
        scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.pilot:0",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point {
                        pos: [pilot_pos[0] + 5.0, pilot_pos[1]],
                    },
                    3_000,
                ),
            ))
            .unwrap();
        for _ in 0..5 {
            scenario.step(&[], dt);
        }
        assert_eq!(
            scenario.leases.status("spacewars.pilot:0").unwrap().status,
            "active"
        );
        // Human movement immediately reports human_override and LATCHES across
        // subsequent released ticks until replaced by a new `scene direct`.
        scenario.step(
            &[SurfaceSortieAction {
                horizontal: -1.0,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        assert_eq!(
            scenario.leases.status("spacewars.pilot:0").unwrap().status,
            "human_override"
        );
        // Releasing keys on subsequent ticks must stay in `human_override` with Human controller.
        for _ in 0..5 {
            scenario.step(
                &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
                dt,
            );
        }
        let latched_state = scenario.scene_state().unwrap();
        let latched_pilot = latched_state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.pilot:0")
            .unwrap();
        assert_eq!(
            latched_pilot.lease.as_ref().unwrap().status,
            "human_override"
        );
        assert_eq!(
            latched_pilot.controller,
            spacewars_control::SceneActorController::Human
        );
        let prev_lease_id = latched_pilot.lease.as_ref().unwrap().lease_id;

        // 3. Discrete `board_ship` replaces the latched lease with a higher lease_id
        // and walks pilot back to hatch and boards -> Aboard -> arrived.
        let board_res = scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.pilot:0",
                DirectorGoal::new(DirectorDirective::BoardShip, DirectorTarget::SelfPos, 6_000),
            ))
            .unwrap();
        assert!(board_res.lease.lease_id > prev_lease_id);
        for _ in 0..180 {
            scenario.step(&[], dt);
            if matches!(scenario.state.location(0), PilotLocation::Aboard(_)) {
                break;
            }
        }
        assert!(
            matches!(scenario.state.location(0), PilotLocation::Aboard(_)),
            "board_ship lease must transition OnFoot pilot back Aboard"
        );
        for _ in 0..5 {
            scenario.step(&[], dt);
        }
        assert_eq!(
            scenario.leases.status("spacewars.pilot:0").unwrap().status,
            "arrived"
        );

        // 4. Lift off with a short `go_to` high above the planet, then confirm
        // `exit_ship self` while airborne reports `blocked`.
        scenario
            .clear_scene_leases(&SceneClearRequest::new(None))
            .unwrap();
        let ship_pos = scenario
            .scene_state()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap()
            .pos;
        scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point {
                        pos: [ship_pos[0], ship_pos[1] + 80.0],
                    },
                    3_000,
                ),
            ))
            .unwrap();
        for _ in 0..60 {
            scenario.step(&[], dt);
        }
        let airborne_exit = scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(DirectorDirective::ExitShip, DirectorTarget::SelfPos, 2_000),
            ))
            .unwrap();
        assert_eq!(
            airborne_exit.lease.status, "blocked",
            "exit_ship with self target while airborne must report blocked"
        );
    }

    #[test]
    fn director_spacewars_regressions_transfer_terminal_planet_exit_neutral_and_steering() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneClearRequest, SceneDirectRequest,
        };

        let dt = Duration::from_nanos(16_666_667);
        let mut state = SurfaceSortieScenario::init_material(17, 1);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let mut scenario = SurfaceSortieClientScenario::new(state);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }

        // B4: `exit_ship planet(999)` on a settled ship must report `target_lost`
        // and must NOT exit onto the current planet.
        let bad_exit = scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(
                    DirectorDirective::ExitShip,
                    DirectorTarget::Planet { id: 999 },
                    4_000,
                ),
            ))
            .unwrap();
        assert_eq!(bad_exit.lease.status, "target_lost");
        for _ in 0..10 {
            scenario.step(&[], dt);
        }
        assert!(
            matches!(scenario.state.location(0), PilotLocation::Aboard(_)),
            "exit_ship planet(999) must not disembark on wrong planet (B4)"
        );

        // B3: Overlapping `exit_ship self` followed by `board_ship self` WITHOUT clearing
        // the ship lease must complete once each (never oscillating back and forth).
        scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(DirectorDirective::ExitShip, DirectorTarget::SelfPos, 6_000),
            ))
            .unwrap();
        for _ in 0..20 {
            scenario.step(&[], dt);
            if scenario.state.location(0) == PilotLocation::OnFoot {
                break;
            }
        }
        assert_eq!(scenario.state.location(0), PilotLocation::OnFoot);
        // Do NOT clear `spacewars.ship:0`; immediately issue `board_ship self`.
        scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.pilot:0",
                DirectorGoal::new(DirectorDirective::BoardShip, DirectorTarget::SelfPos, 5_000),
            ))
            .unwrap();
        for _ in 0..120 {
            scenario.step(&[], dt);
        }
        assert!(
            matches!(scenario.state.location(0), PilotLocation::Aboard(_)),
            "completed exit_ship lease must remain terminal and never re-exit after board_ship (B3)"
        );
        assert_eq!(
            scenario.leases.status("spacewars.ship:0").unwrap().status,
            "arrived"
        );
        assert_eq!(
            scenario.leases.status("spacewars.pilot:0").unwrap().status,
            "arrived"
        );

        // Prefix clear `spacewars.ship` clears ship lease while leaving pilot lease intact.
        let cleared_ships = scenario
            .clear_scene_leases(&SceneClearRequest::new(Some("spacewars.ship".into())))
            .unwrap();
        assert_eq!(cleared_ships.cleared, vec!["spacewars.ship:0".to_owned()]);
        assert!(scenario.leases.status("spacewars.pilot:0").is_some());
        scenario
            .clear_scene_leases(&SceneClearRequest::new(None))
            .unwrap();

        // B5 + B2: Open-space ship turns clockwise (negative angle) toward a +X target
        // and immediately neutralizes controls when switched to a lost target.
        let open_state = SurfaceSortieScenario::init_open_space_flight(5, 1, &[]);
        let mut open = SurfaceSortieClientScenario::new(open_state);
        open.step(&[], dt);
        let start = open.state.free_flight_observation(0).unwrap().ship.position;
        let right_goal = Vec2::new(start.x + 60.0, start.y);
        open.direct_scene(&SceneDirectRequest::new(
            "spacewars.ship:0",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point {
                    pos: [right_goal.x, right_goal.y],
                },
                5_000,
            ),
        ))
        .unwrap();
        for _ in 0..90 {
            open.step(&[], dt);
        }
        let after = open.state.free_flight_observation(0).unwrap().ship;
        assert!(
            after.angle < -0.2 && (after.position - right_goal).length() < 55.0,
            "scripted ship must turn right (negative angle) and close distance (B5): angle={}, dist={}",
            after.angle,
            (after.position - right_goal).length()
        );

        // B2: Switching to `planet(999)` (`target_lost`) must immediately emit neutral controls.
        open.direct_scene(&SceneDirectRequest::new(
            "spacewars.ship:0",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Planet { id: 999 },
                2_000,
            ),
        ))
        .unwrap();
        for _ in 0..3 {
            open.step(&[], dt);
        }
        let lost = open.state.free_flight_observation(0).unwrap();
        assert_eq!(
            open.leases.status("spacewars.ship:0").unwrap().status,
            "target_lost"
        );
        assert_eq!(
            lost.applied,
            [0.0, 0.0, 0.0],
            "target_lost lease must neutralize ship controls instead of leaving them latched (B2)"
        );
    }

    #[test]
    fn material_combat_and_duel_delegate_scene_state_brain_and_director_leases() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneActorController,
            SceneBrainRequest, SceneClearRequest, SceneDirectRequest,
        };

        let settings = Settings::default();
        let viewport = Viewport::new(800.0, 480.0);
        let dt = Duration::from_secs_f64(1.0 / 60.0);

        let mut combat = create_combat_pilot(
            13,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let initial = combat.scene_state().expect("combat scene state");
        assert_eq!(initial.scenario, "spacewars-terrain-combat");
        let p1 = initial
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap();
        let p2 = initial
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap();
        assert_eq!(p1.controller, SceneActorController::Human);
        assert_eq!(p2.controller, SceneActorController::Scripted);

        // Directing P2 bot seat executes without misclassifying bot actions as human_override.
        let dir = combat
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:1",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(dir.lease.lease_id, 1);
        for _ in 0..10 {
            combat.step(&[], dt);
        }
        let after = combat.scene_state().unwrap();
        let p2_after = after
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap();
        assert_ne!(
            p2_after.lease.as_ref().unwrap().status,
            "human_override",
            "RulePilotV4 bot actions must never trigger human_override on combat seat 1"
        );
        let cleared = combat
            .clear_scene_leases(&SceneClearRequest::new(Some("spacewars.ship:1".into())))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["spacewars.ship:1".to_owned()]);

        // Swapping P2 to human hands seat 1 to human control; swapping back restores scripted bot.
        let to_human = combat
            .swap_scene_brain(&SceneBrainRequest::new("spacewars.ship:1", "human"))
            .unwrap();
        assert_eq!(to_human.controller, SceneActorController::Human);
        let to_bot = combat
            .swap_scene_brain(&SceneBrainRequest::new("spacewars.ship:1", "scripted"))
            .unwrap();
        assert_eq!(to_bot.controller, SceneActorController::Scripted);

        // Duel mode exposes both seats as scripted and accepts directives on both.
        let duel = create_combat_duel(
            13,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let duel_state = duel.scene_state().expect("duel scene state");
        assert_eq!(duel_state.scenario, "spacewars-terrain-duel");
        assert!(
            duel_state
                .actors
                .iter()
                .filter(|a| a.id.starts_with("spacewars.ship:"))
                .all(|a| a.controller == SceneActorController::Scripted)
        );
    }
}
