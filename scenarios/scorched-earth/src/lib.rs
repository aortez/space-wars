//! A small artillery scene consuming the same terrain lifecycle as Spacewars.
//! Terrain, loose material and tanks share one canonical mechanics world.
use std::time::Duration;

use engine_common::{
    Action, Camera2, Observation, PointerPhase, RenderFrame, RenderPoint, Scenario, StepResult,
    TickModel,
};
use engine_core::Vec2;
use engine_material::Region;
use engine_rapier::{
    cannon::{self, Barrel, Carriage},
    terrain::{
        GrainShape, LooseTerrain, LooseTerrainConfig, TerrainAssembly, TerrainFragment, TerrainSpec,
    },
    world::{
        BallCastHit, BallCastOptions, BodyId, BodyKind, BodyRole, BodySpec, ColliderId,
        ColliderRole, ColliderSpec, PhysicsId, PhysicsStepMetrics, PhysicsWorld,
        PhysicsWorldConfig, RayCastOptions,
        weapon::{Prepared, Weapons},
    },
};
use engine_terrain::{Material, MaterialId, Terrain, TerrainGeometry, TerrainSurface};
use serde::Serialize;

mod action;
mod armor;
mod bank;
mod bot;
pub mod bot_lab;
mod course;
mod driving;
pub mod driving_lab;
mod drop_test;
mod duel;
pub mod grass;
mod hillside;
pub mod host;
mod material;
pub mod pilot;
mod render;
mod response;
mod roof;
mod suspension;
#[cfg(test)]
mod tests;
pub use action::{Command, Controls, ScorchedAction, SeatControls};
pub use bot::{CpuPolicy, Launch, ShotObservation};
pub use course::DrivingCourse;
pub use driving::{DrivingDiagnostics, FiringRange};
pub use drop_test::DropHeight;
pub use engine_rapier::terrain::DirtStrength as BankStrength;
pub use material::MaterialBalance;
pub use response::planet;
pub use response::{
    BeamTrace, Bearing, CascadeMode, CascadeReport, Crossing, CrossingReport, DemolitionReport,
    DirtFeed, DirtGun, DustReport, FaultReport, FaultStep, FloodReport, Formation, FractureReport,
    JointReading, Landscape, Laser, LaserStop, LoadPath, MudReport, Outcrop, Press, PressReport,
    ReservoirMode, ReservoirReport, ResponseReport, SeamReport, SedimentReport, Site, SoilReport,
    Span, Stone, SupportLayout, SupportReport, WaterGun,
};
pub use suspension::WheelTuning;

pub const FIXED_HZ: u32 = 60;
const DT: f32 = 1.0 / FIXED_HZ as f32;
const GRAVITY: f32 = engine_rapier::SURFACE_GRAVITY;
const GROUND: PhysicsId = PhysicsId::new(1);
const DIRT: MaterialId = MaterialId(1);
const CELL_SIZE: f32 = 0.5;
const FIELD_WIDTH: u32 = 193;
const FIELD_HEIGHT: u32 = 129;
const BLAST_RADIUS: f32 = 2.5;
/// The most shells in flight in a duel, the cannon's limit on a world's
/// rounds.
pub const MAX_SHELLS: usize = cannon::MAX_ROUNDS;
/// The ticks a shell flies before it expires, the cannon's round lifetime.
pub const SHELL_LIFETIME_TICKS: u32 = cannon::ROUND_LIFETIME_TICKS;
pub const MAX_TERRAIN_FRAGMENTS: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct ScorchedConfig {
    pub shape: GrainShape,
    /// Standalone hills only. Hosted battles supply their own vegetation.
    pub grass: grass::Preset,
    pub max_grains: usize,
    pub demo: bool,
    /// Two independent human seats (Tank 1 = P1, Tank 2 = P2), locally or across stations.
    pub two_player: bool,
    /// After each hit, drive out from under the next shell fired at the tank,
    /// in place of the small move after a hit. Only the CPUs that move dodge.
    pub cpu_dodging: [bool; 2],
    /// Local CPU repositioning; disable for the retained stationary duel.
    pub cpu_driving: bool,
    /// Seek nearby flatter firing positions; per-tank switches permit isolated
    /// comparisons with the retained range-only CPU.
    pub cpu_footing: [bool; 2],
    /// Retain the sweep for controlled comparisons and scripted fixtures.
    pub cpu_policy: [CpuPolicy; 2],
    /// How far from the other tank driving CPUs hold.
    pub cpu_range: FiringRange,
    /// The tank whose first shot comes due at once; the other's comes five
    /// seconds later.
    pub first_to_fire: usize,
    /// Explicit wheel experiments; the default retains the established assembly.
    pub wheel_tuning: WheelTuning,
    /// Repeatable driving obstacle, with firing disabled and the far tank parked.
    pub course: Option<DrivingCourse>,
    /// Course-only travel controller; ordinary combat retains its range policy.
    pub course_goal_driving: bool,
    /// Zero selects the normal duel. Otherwise rain scripted shells for this
    /// duration, then keep solving the altered world without new impacts.
    pub bombardment_seconds: u32,
    pub slumping: bool,
    pub cohesion: BankStrength,
    /// Repeatable support cut, isolated from the artillery scripts.
    pub undercut: bool,
    /// Playable ledge encounter, undermined only by normal tank shells.
    pub hillside: bool,
    /// Two-ended roof thinned by one ordinary tank shot.
    pub roof: bool,
    pub drop_height: Option<DropHeight>,
    /// Enable contact breakup independently of connected-bank failure.
    pub breakup: bool,
}
impl ScorchedConfig {
    /// Starting hills and driving policy of the standalone client.
    pub fn playable() -> Self {
        Self {
            grass: grass::Preset::Pines,
            cpu_footing: [true; 2],
            cpu_policy: [CpuPolicy::Reactive; 2],
            course_goal_driving: true,
            ..Default::default()
        }
    }
}

impl Default for ScorchedConfig {
    fn default() -> Self {
        Self {
            shape: GrainShape::Hexagon,
            grass: grass::Preset::Living,
            max_grains: 192,
            demo: false,
            two_player: false,
            cpu_dodging: [false; 2],
            cpu_driving: true,
            cpu_footing: [false; 2],
            cpu_policy: [CpuPolicy::Sweep; 2],
            cpu_range: FiringRange::default(),
            first_to_fire: 0,
            wheel_tuning: WheelTuning::default(),
            course: None,
            course_goal_driving: false,
            bombardment_seconds: 0,
            slumping: false,
            cohesion: BankStrength::Off,
            undercut: false,
            hillside: false,
            roof: false,
            drop_height: None,
            breakup: false,
        }
    }
}

#[derive(Clone, Copy, Serialize)]
struct Tank {
    body: BodyId,
    elevation: f32,
    speed: f32,
    facing: f32,
    /// Remaining armor on the 0 to 100 scale, or 0 once a scenario rule has
    /// ended the tank.
    health: f32,
    next_shot: u64,
    /// The mechanical reload ends here. A scripted pilot can plan to wait longer.
    #[serde(skip)]
    reloaded_at: u64,
    shots: u64,
    /// The hull's armor, whose integrity sets `health`.
    #[serde(skip)]
    armor: Region,
    #[serde(skip)]
    frame: engine_rapier::tank::Frame,
}
impl Tank {
    fn direction(self) -> Vec2 {
        cannon::direction(self.elevation, self.facing, Vec2::Y)
    }
}

#[derive(Clone, Serialize)]
struct Shell {
    owner: usize,
    position: Vec2,
    velocity: Vec2,
    age: u32,
    // Included separately in observations when the learned policy is enabled,
    // preserving the established sweep's physical replay identities.
    #[serde(skip)]
    flight: Option<bot::Flight>,
    /// The shot's identity in `Duel::weapons`.
    #[serde(skip)]
    source: u64,
    /// The dynamic body carrying this round in `PhysicsWorld`.
    #[serde(skip)]
    body: BodyId,
    /// True when this round was launched as a recorded shot by a CPU-controlled tank.
    #[serde(skip)]
    cpu_shot: bool,
}

#[derive(Clone)]
/// World-independent simulation state. Standalone inspection fields remain
/// available through `ScorchedState`; hosts use `host::HostedDuel`.
pub struct Duel {
    pub tick: u64,
    response: Option<Box<response::Trial>>,
    pub config: ScorchedConfig,
    pub impacts: u64,
    pub rejected_blasts: u64,
    /// Most recent grain-capacity refusal, sampled before the blast response.
    /// Inspection only; it does not participate in simulation decisions/hashes.
    pub last_capacity_rejection: Option<engine_rapier::terrain::ReleaseCapacity>,
    pub shots: u64,
    pub last_physics: PhysicsStepMetrics,
    seed: u64,
    placement: host::Placement,
    firing: bool,
    retired: [Option<engine_rapier::world::BodyMotion>; 2],
    impact_events: Vec<host::Impact>,
    contacts: armor::contacts::Contacts,
    contact_events: Vec<host::Contact>,
    terrain: Vec<TerrainFragment>,
    grass: Option<Box<grass::Trial>>,
    loose: LooseTerrain,
    next_id: u64,
    initial_cells: u64,
    tanks: [Tank; 2],
    shells: Vec<Shell>,
    weapons: Weapons,
    prepared_shots: Option<Prepared>,
    host_keys: armor::HostKeys,
    bots: [bot::Bot; 2],
    shot_observations: Vec<ShotObservation>,
    selected: usize,
    previous: Controls,
    driving: [driving::TankDrive; 2],
    course_goal: Option<driving_lab::TravelGoal>,
    course_decision: Option<driving_lab::GoalDecision>,
    running_gear: [engine_rapier::rover::RoverAssembly; 2],
    manual_drive_armed: bool,
    select_used: bool,
    pointer_drive: f32,
    nudge_drive: f32,
    nudge_until: u64,
    flashes: Vec<(Vec2, u64)>,
    status: &'static str,
    seat_labels: [Option<String>; 2],
    /// Per-slot external controls (e.g. a learned `tank_controls_v1` brain or
    /// host-routed human player). When `Some`, that slot bypasses CPU logic
    /// and uses the exact same continuous `SeatControls` actuators as a human.
    external_seats: [Option<SeatControls>; 2],
    terrain_art: std::cell::RefCell<render::TerrainArtCache>,
}

#[derive(Clone)]
pub struct ScorchedState {
    physics: PhysicsWorld,
    duel: Duel,
    /// None when the client has no compatible saved tanks.
    pilot_mode: Option<engine_common::ClockTankBrainMode>,
}

impl std::ops::Deref for ScorchedState {
    type Target = Duel;
    fn deref(&self) -> &Duel {
        &self.duel
    }
}
impl std::ops::DerefMut for ScorchedState {
    fn deref_mut(&mut self) -> &mut Duel {
        &mut self.duel
    }
}

pub struct ScorchedScenario;

fn hill(x: f32, seed: u64) -> f32 {
    let phase = (seed % 1000) as f32 * 0.006;
    -5.0 + 3.8 * libm::sinf(x * 0.09 + phase) + 1.3 * libm::cosf(x * 0.22 - phase)
}

impl ScorchedState {
    pub fn new(config: ScorchedConfig, seed: u64) -> Self {
        let mut physics = Self::mechanics();
        let priced = host::capture_contacts(&mut physics);
        debug_assert!(priced, "a new world prices contacts");
        Self::in_world(physics, config, seed)
    }
    /// An empty world with standalone Scorched's settings.
    fn mechanics() -> PhysicsWorld {
        PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -GRAVITY),
            solver_iterations: 8,
            internal_stabilization_iterations: 2,
            max_ccd_substeps: 4,
            ..Default::default()
        })
    }
    /// A duel in `physics`, a world from [`Self::mechanics`]. Its contacts
    /// charge the tanks only if the world captures them.
    fn in_world(physics: PhysicsWorld, config: ScorchedConfig, seed: u64) -> Self {
        let mut state = Self::standalone(physics, config, seed, None);
        state.plant_hills();
        state
    }
    fn standalone(
        mut physics: PhysicsWorld,
        config: ScorchedConfig,
        seed: u64,
        landscape: Option<Landscape>,
    ) -> Self {
        if landscape.and_then(Landscape::arena).is_some() {
            physics.set_gravity(Vec2::ZERO);
        }
        let mut duel = Duel::insert(
            &mut physics,
            config,
            seed,
            host::Placement::standalone(),
            landscape,
        );
        physics.step(DT);
        duel.driving = std::array::from_fn(|i| {
            driving::TankDrive::new(physics.motion(duel.tanks[i].body).unwrap().position)
        });
        let mut state = Self {
            physics,
            duel,
            pilot_mode: None,
        };
        if state.config.course == Some(DrivingCourse::Rubble) {
            state.release_course_rubble();
        }
        if state.config.roof {
            state.aim_at_roof();
        } else if state.config.hillside {
            state.aim_at_hillside();
        }
        state
    }
    pub fn world(&self) -> &PhysicsWorld {
        &self.physics
    }
    pub fn set_two_player(&mut self, enabled: bool) {
        if enabled != self.config.two_player {
            self.driving[1].handoff();
            if enabled && (self.selected != 0 || self.config.demo) {
                self.driving[0].handoff();
                self.clear_driving_input();
            }
        }
        self.config.two_player = enabled;
        if enabled {
            for slot in 0..2 {
                self.duel.set_external_seat(slot, None);
            }
            self.config.demo = false;
            self.selected = 0;
            if self.ordinary_duel() {
                self.release_scripted_waits();
            } else if self.config.course.is_none() {
                for tank in &mut self.duel.tanks {
                    tank.next_shot = tank.next_shot.min(self.duel.tick);
                }
            }
        }
    }
    pub fn set_seat_labels(&mut self, labels: [Option<String>; 2]) {
        self.duel.seat_labels = labels;
    }
    pub fn tank_summary(&self, player: usize) -> (f32, f32, f32, u64) {
        let t = self.duel.tanks[player.min(1)];
        (t.health, t.elevation.to_degrees(), t.speed, t.shots)
    }
    /// True while the top of the hull points below the horizon.
    pub fn tank_overturned(&self, player: usize) -> bool {
        self.physics
            .motion(self.tanks[player].body)
            .is_some_and(|m| m.angle.abs() > std::f32::consts::FRAC_PI_2)
    }
    fn rebuild_preserving_labels(&mut self) {
        let labels = std::mem::take(&mut self.duel.seat_labels);
        let pilot_mode = self.pilot_mode;
        *self = Self::new(self.config, self.seed);
        self.pilot_mode = pilot_mode;
        self.duel.seat_labels = labels;
    }
    fn advance(&mut self, drive: f32) {
        self.advance_pair([drive, 0.0]);
    }
    fn advance_pair(&mut self, drives_in: [f32; 2]) {
        let drives = self
            .duel
            .prepare_controls_pair(&mut self.physics, drives_in);
        self.solve(&drives);
    }
    // Combat and aftermath share one fixed step, including diagnostic forks.
    fn solve(&mut self, drives: &[engine_rapier::world::SurfaceDrive]) {
        self.duel.last_physics = self.physics.step_with_surface_drives(DT, drives);
        // Retire exhausted grips before any of their carriers can change.
        if let Some(grove) = self.duel.grass.as_mut().and_then(|g| g.grove.as_mut()) {
            grove.after_step(&mut self.physics);
        }
        self.duel.move_grass(&self.physics);
        self.duel.finish_step(
            &mut self.physics,
            &mut armor::NoRecipients,
            &mut armor::contacts::NoSurfaces,
        );
        self.duel.advance_grass(&mut self.physics);
    }
    fn advance_with_drive_override(
        &mut self,
        drive: f32,
        axis: Option<(usize, driving_lab::DriveOverride)>,
        ground: [driving::GroundCheckFn; 2],
        support: [driving_lab::SupportCheck; 2],
    ) {
        let drives = self.duel.prepare_with_drive_override(
            &mut self.physics,
            [drive, 0.0],
            axis,
            ground,
            support,
        );
        self.solve(&drives);
    }

    pub fn camera(&self) -> Camera2 {
        if let Some(trial) = &self.response {
            return if trial.scene.deep() {
                Camera2::new(RenderPoint::new(0., -5.), 40.)
            } else {
                Camera2::new(RenderPoint::new(0., 0.), 32.)
            };
        }
        Camera2::new(RenderPoint::new(0.0, 0.0), 64.0)
    }
    pub fn body_count(&self) -> usize {
        self.physics.body_count()
    }
    pub fn collider_count(&self) -> usize {
        self.physics.collider_count()
    }
    pub fn command(&mut self, command: Command) {
        if let Some(trial) = self.grass_experiment() {
            match command {
                Command::Barrage if trial.grove.is_some() && trial.armed() => {}
                Command::Collapse if trial.grove.is_some() => {
                    return self.duel.undermine(&mut self.physics);
                }
                Command::Barrage => return self.duel.arm_grass(),
                Command::Collapse if !trial.armed() => {
                    return self.duel.cut_hills(&mut self.physics);
                }
                Command::Fire
                | Command::AimUp
                | Command::AimDown
                | Command::PowerUp
                | Command::PowerDown
                    if trial.armed() => {}
                Command::Select
                | Command::Reset
                | Command::Shape
                | Command::DriveLeft
                | Command::DriveRight => {}
                _ => return,
            }
        }
        if self.response.is_some() && self.trial_command(command) {
            return;
        }
        match command {
            Command::AimDown => self
                .duel
                .adjust_aim(self.duel.selected, -3.0_f32.to_radians()),
            Command::AimUp => self
                .duel
                .adjust_aim(self.duel.selected, 3.0_f32.to_radians()),
            Command::PowerDown => self.duel.tanks[self.duel.selected].speed -= 1.0,
            Command::PowerUp => self.duel.tanks[self.duel.selected].speed += 1.0,
            Command::Fire => self.fire(self.selected),
            Command::Select => {
                if !self.config.two_player && self.config.course.is_none() {
                    self.selected = 1 - self.selected;
                    self.release_scripted_waits();
                }
                self.clear_driving_input();
            }
            Command::Demo => {
                self.clear_driving_input();
                self.config.demo = !self.config.demo;
                self.release_scripted_waits();
                if self.config.hillside || self.config.roof {
                    self.rebuild_preserving_labels();
                } else if self.config.bombardment_seconds > 0
                    || self.config.undercut
                    || self.config.drop_height.is_some()
                {
                    self.config.bombardment_seconds = 0;
                    self.config.undercut = false;
                    self.config.drop_height = None;
                    self.rebuild_preserving_labels();
                }
            }
            Command::Collapse => {
                if self.config.hillside || self.config.roof {
                    self.config = self.config.with_destruction(self.config.cohesion.next());
                } else if self.config.undercut || self.config.drop_height.is_some() {
                    self.config.cohesion = self.config.cohesion.next();
                } else {
                    self.config.slumping = !self.config.slumping;
                }
                self.rebuild_preserving_labels();
            }
            Command::Barrage => {
                if let Some(course) = self.config.course {
                    self.config.course = course.next();
                } else if self.config.roof {
                    self.config.roof = false;
                    self.config.course = Some(DrivingCourse::Flat);
                } else if self.config.hillside {
                    self.config.hillside = false;
                    self.config.roof = true;
                    self.config = self.config.with_destruction(BankStrength::Weak);
                } else if self.config.drop_height == Some(DropHeight::High) {
                    self.config.drop_height = None;
                    self.config.hillside = true;
                    self.config = self.config.with_destruction(BankStrength::Weak);
                } else if self.config.drop_height.is_some() {
                    self.config.drop_height = match self.config.drop_height {
                        Some(DropHeight::Low) => Some(DropHeight::High),
                        _ => None,
                    };
                } else if self.config.undercut {
                    self.config.undercut = false;
                    self.config.drop_height = Some(DropHeight::Low);
                    self.config.breakup = true;
                } else if self.config.bombardment_seconds > 0 {
                    self.config.undercut = true;
                    self.config.breakup = true;
                    self.config.bombardment_seconds = 0;
                    self.config.slumping = false;
                    if self.config.cohesion == BankStrength::Off {
                        self.config.cohesion = BankStrength::Weak;
                    }
                } else {
                    self.config.bombardment_seconds = 60;
                }
                if self.config.course.is_none() {
                    self.config.demo = self.config.hillside || self.config.roof;
                }
                self.rebuild_preserving_labels();
            }
            Command::Shape => {
                self.config.shape = match self.config.shape {
                    GrainShape::Round => GrainShape::Hexagon,
                    _ => GrainShape::Round,
                };
                self.rebuild_preserving_labels();
            }
            Command::Reset => self.rebuild_preserving_labels(),
            Command::Roof => {
                self.config.course = None;
                self.config.roof = !self.config.roof;
                self.config.demo = self.config.roof;
                self.config.hillside = false;
                self.config.undercut = false;
                self.config.drop_height = None;
                self.config.bombardment_seconds = 0;
                if self.config.roof {
                    self.config = self.config.with_destruction(BankStrength::Weak);
                }
                self.rebuild_preserving_labels();
            }
            Command::Hillside => {
                self.config.course = None;
                self.config.roof = false;
                self.config.hillside = !self.config.hillside;
                self.config.demo = self.config.hillside;
                self.config.undercut = false;
                self.config.drop_height = None;
                self.config.bombardment_seconds = 0;
                if self.config.hillside || self.config.roof {
                    self.config = self.config.with_destruction(BankStrength::Weak);
                }
                self.rebuild_preserving_labels();
            }
            Command::Bank => {
                self.config.course = None;
                self.config.roof = false;
                self.config.hillside = false;
                self.config.undercut = !self.config.undercut;
                self.config.drop_height = None;
                if self.config.undercut {
                    self.config.breakup = true;
                    self.config.slumping = false;
                    if self.config.cohesion == BankStrength::Off {
                        self.config.cohesion = BankStrength::Weak;
                    }
                }
                self.rebuild_preserving_labels();
            }
            Command::Drop => {
                self.config.course = None;
                self.config.roof = false;
                self.config.hillside = false;
                self.config.drop_height = match self.config.drop_height {
                    None => Some(DropHeight::Low),
                    Some(DropHeight::Low) => Some(DropHeight::High),
                    Some(DropHeight::High) => None,
                };
                self.config.undercut = false;
                self.config.breakup = true;
                self.config.slumping = false;
                self.config.bombardment_seconds = 0;
                if self.config.cohesion == BankStrength::Off {
                    self.config.cohesion = BankStrength::Weak;
                }
                self.rebuild_preserving_labels();
            }
            Command::Strength => {
                if self.config.undercut || self.config.drop_height.is_some() {
                    self.config.cohesion = self.config.cohesion.next();
                } else {
                    self.config = self.config.with_destruction(self.config.cohesion.next());
                }
                self.rebuild_preserving_labels();
            }
            Command::DriveLeft | Command::DriveRight => {
                self.nudge_drive = if command == Command::DriveLeft {
                    -1.0
                } else {
                    1.0
                };
                self.nudge_until = self.tick + 20;
                self.manual_drive_armed = true;
            }
            Command::Mud
            | Command::Debris
            | Command::Ruts
            | Command::Slides
            | Command::Quarry
            | Command::Cascade
            | Command::Flooded
            | Command::Seam
            | Command::Press
            | Command::Fracture
            | Command::Faults
            | Command::Crossing
            | Command::Demolition
            | Command::Moon => {
                return;
            }
            Command::CpuDrive => {
                if self.config.course.is_some()
                    && self.config.cpu_driving
                    && !self.config.course_goal_driving
                {
                    self.config.course_goal_driving = true;
                } else {
                    self.config.cpu_driving = !self.config.cpu_driving;
                    if self.config.cpu_driving && self.config.course.is_some() {
                        self.config.course_goal_driving = false;
                    }
                }
                self.clear_driving_input();
            }
            Command::CpuAim => {
                self.next_pilot();
                self.rebuild_preserving_labels();
            }
            Command::Course => {
                self.config.course = self
                    .config
                    .course
                    .map_or(Some(DrivingCourse::Flat), |c| c.next());
                self.config.roof = false;
                self.config.hillside = false;
                self.config.undercut = false;
                self.config.drop_height = None;
                self.config.bombardment_seconds = 0;
                self.rebuild_preserving_labels();
            }
        }
        self.clamp_aim();
    }
    pub fn observation_hash(&self) -> u64 {
        ScorchedScenario::observe(self)
            .payload
            .into_iter()
            .fold(0xcbf29ce484222325, |h, b| {
                (h ^ b as u64).wrapping_mul(0x100000001b3)
            })
    }
}

impl Scenario for ScorchedScenario {
    type State = ScorchedState;
    type Config = ScorchedConfig;
    fn init(config: Self::Config, seed: u64) -> Self::State {
        ScorchedState::new(config, seed)
    }
    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: FIXED_HZ }
    }
    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        Self::step_with_pilots(state, actions, dt, |_| [None; 2])
    }
    fn observe(state: &Self::State) -> Observation {
        state
            .duel
            .observe_with_grass(&state.physics, state.grass.as_deref())
    }
    fn render_frame(state: &Self::State) -> RenderFrame {
        state.render_view(800., 480.)
    }
}

impl ScorchedScenario {
    /// Resolve the two optional neural seats after handling this tick's input.
    /// A missing decision leaves the scripted CPU in charge.
    pub fn step_with_pilots(
        state: &mut ScorchedState,
        actions: &[Action],
        dt: Duration,
        pilots: impl FnOnce(&ScorchedState) -> [Option<engine_common::brain_controls::TankControls>; 2],
    ) -> StepResult {
        if dt.is_zero() {
            state.previous = Controls::default();
            state.clear_driving_input();
            state.select_used = false;
            return StepResult::default();
        }
        let mut controls = Controls::default();
        let mut seat_controls: [Option<SeatControls>; 2] = [None, None];
        for action in actions {
            match ScorchedAction::decode(action) {
                Some(ScorchedAction::Controls(c)) => controls = c,
                Some(ScorchedAction::Command(c)) => state.command(c),
                Some(ScorchedAction::SeatControls {
                    player,
                    controls: sc,
                }) => {
                    seat_controls[usize::from(player)] = Some(sc);
                }
                None => {}
            }
            if let Action::Pointer(p) = action {
                let at = Vec2::new(p.position.x, p.position.y);
                let command = if let Some(trial) = state.grass_experiment() {
                    render::grass_button(at, trial)
                } else if let Some(trial) = &state.response {
                    render::response_button(at, trial.scene)
                } else {
                    render::button_at(at)
                };
                match p.phase {
                    PointerPhase::Press => match command {
                        Some(Command::DriveLeft | Command::DriveRight) => {
                            state.pointer_drive = if command == Some(Command::DriveLeft) {
                                -1.0
                            } else {
                                1.0
                            };
                            state.manual_drive_armed = true;
                        }
                        Some(c) => state.command(c),
                        None => {}
                    },
                    PointerPhase::Drag
                        if command
                            != Some(if state.pointer_drive < 0.0 {
                                Command::DriveLeft
                            } else {
                                Command::DriveRight
                            }) =>
                    {
                        state.pointer_drive = 0.0
                    }
                    PointerPhase::Release | PointerPhase::Cancel => state.pointer_drive = 0.0,
                    _ => {}
                }
            }
        }
        // Defer a tap until release so a later joystick/chord press cannot
        // inadvertently transfer control to the other tank first.
        let select_used = state.select_used
            || (controls.select && (controls.shape || controls.collapse || controls.drive != 0.0));
        if !controls.select && state.previous.select && !select_used {
            state.command(Command::Select);
        }
        for (held, before, command) in [
            (controls.demo, state.previous.demo, Command::Demo),
            (
                controls.shape && !controls.select,
                state.previous.shape,
                Command::Shape,
            ),
            (
                controls.collapse && !controls.select,
                state.previous.collapse,
                Command::Collapse,
            ),
            (controls.barrage, state.previous.barrage, Command::Barrage),
            (
                controls.select && controls.shape,
                state.previous.select && state.previous.shape,
                Command::Bank,
            ),
            (
                controls.select && controls.collapse,
                state.previous.select && state.previous.collapse,
                Command::Strength,
            ),
        ] {
            if held && !before {
                state.command(command)
            }
        }
        state.select_used = controls.select && select_used;
        // A second player pressing their controller in an ordinary duel
        // smoothly promotes the duel to two-player mode.
        if !state.config.two_player
            && !state.config.demo
            && state.config.course.is_none()
            && seat_controls[1].is_some_and(SeatControls::is_active)
        {
            state.set_two_player(true);
        }
        // Decide from one snapshot, once ownership is settled, before either
        // player has fired or moved. No stale controls on the handoff tick.
        if state.pilot_mode.is_some() {
            let seats = pilots(state);
            for (slot, controls) in seats.into_iter().enumerate() {
                let controls = controls
                    .filter(|_| state.pilot_seat(slot))
                    .map(SeatControls::from);
                state.duel.set_external_seat(slot, controls);
            }
            state.release_scripted_waits();
        }
        if controls.drive == 0.0 {
            state.manual_drive_armed = true;
        }
        let manual_drive = if state.manual_drive_armed {
            if controls.drive != 0.0 {
                controls.drive
            } else if state.pointer_drive != 0.0 {
                state.pointer_drive
            } else if state.tick < state.nudge_until {
                state.nudge_drive
            } else {
                0.0
            }
        } else {
            0.0
        };
        if !state.config.demo {
            if state.config.two_player {
                let p1 = seat_controls[0].unwrap_or(SeatControls {
                    drive: manual_drive,
                    aim: controls.aim,
                    power: controls.power,
                    fire: controls.fire,
                });
                let p2 = seat_controls[1].unwrap_or_default();
                for (player, sc) in [(0usize, p1), (1usize, p2)] {
                    state
                        .duel
                        .adjust_aim(player, sc.aim * DT * 40.0_f32.to_radians());
                    state.duel.tanks[player].speed += sc.power * DT * 12.0;
                    state.clamp_aim_for(player);
                    if sc.fire {
                        state.fire(player);
                    }
                }
                state.previous = controls;
                let d0 = if seat_controls[0].is_some() {
                    p1.drive
                } else {
                    manual_drive
                };
                state.advance_pair([d0, p2.drive]);
                return StepResult::default();
            } else {
                state.duel.adjust_aim(
                    state.duel.selected,
                    controls.aim * DT * 40.0_f32.to_radians(),
                );
                state.duel.tanks[state.duel.selected].speed += controls.power * DT * 12.0;
                state.clamp_aim();
                if controls.fire {
                    state.fire(state.selected)
                }
            }
        }
        state.previous = controls;
        state.advance(manual_drive);
        StepResult::default()
    }
}
