//! Playable single-body character testbed, independent of Spacewars services.

use std::time::Duration;

use engine_common::{Action, Observation, RenderFrame, Scenario, StepResult, TickModel};
use engine_core::Vec2;
use engine_gravity::{
    GravityBackend, GravityConfig, GravityId, GravityParticipant, GravitySolver,
    GravitySourcePolicy,
};
use engine_rapier::{
    navigation::{ArrivalCriteria, NavigationGoal},
    rover::{BumpSpec, PlanetAssembly, PlanetSpec},
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSnapshot, SpacelingSpec,
        shelter::build::Fastening,
    },
    world::{
        ColliderId, PhysicsId, PhysicsWorld, PhysicsWorldConfig,
        polar::{
            PolarSensor,
            policy::{
                CreatureBody, CreatureContext, CreatureLandmark, CreatureObservation, ObjectKind,
            },
        },
    },
};

mod launch;
mod planet_training;
mod render;
mod shelter;
pub mod training;
mod wood;
use wood::WOOD;

pub const FIXED_HZ: u32 = 60;
const CONTROL_V1: u32 = 1;
const CONTROL_V2: u32 = 2;
const CONTROL_V3: u32 = 3;
const CONTROL_V4: u32 = 4;
const CONTROL_V5: u32 = 5;
const CONTROL_V6: u32 = 6;
const CONTROL_V7: u32 = 7;
const CONTROL_V8: u32 = 8;
const PLANET_ID: PhysicsId = PhysicsId::new(1);
const SPACELING_ID: PhysicsId = PhysicsId::new(2);
const PLANET_RADIUS: f32 = 20.0;
const BUMPS: [BumpSpec; 2] = [
    BumpSpec {
        surface_angle: 1.08,
        half_width: 2.0,
        half_height: 0.45,
    },
    BumpSpec {
        surface_angle: 2.1,
        half_width: 1.6,
        half_height: 0.3,
    },
];

pub struct SpacelingLabScenario;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacelingLabConfig {
    pub planet_angular_velocity: f32,
    pub gravity_acceleration: f32,
}

impl Default for SpacelingLabConfig {
    fn default() -> Self {
        Self {
            planet_angular_velocity: 0.025,
            gravity_acceleration: engine_rapier::SURFACE_GRAVITY,
        }
    }
}

enum Ground {
    Planet(PlanetAssembly),
    Bank(Box<shelter::Trial>),
    Launch(Box<launch::Course>),
}

/// The live driver's next point on the surface. Its id changes only on capture.
pub struct PlanetBeacon {
    number: u64,
    angle: f32,
}

impl Default for PlanetBeacon {
    fn default() -> Self {
        Self {
            number: 1,
            // Start 60 degrees clockwise from the spawn point.
            angle: std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_3,
        }
    }
}

pub struct SpacelingLabState {
    pub config: SpacelingLabConfig,
    pub tick: u64,
    pub planet: PlanetSpec,
    pub spaceling_spec: SpacelingSpec,
    pub control: SpacelingControl,
    pub gravity: Vec2,
    pub airborne_ticks: u64,
    pub last_airtime_ticks: u64,
    pub landings: u64,
    pub shove_held: bool,
    pub grip_held: bool,
    pub shoves: u64,
    pub slips: u64,
    pub last_shove: Option<ShoveDiagnostic>,
    shove_was_held: bool,
    grip_was_held: bool,
    fasten_held: bool,
    fastening: Fastening,
    gait_phase: f32,
    facing: f32,
    was_grounded: bool,
    ground: Ground,
    switch_held: bool,
    counterweight_held: bool,
    scavenge_held: bool,
    builder_held: bool,
    builder: Option<shelter::Builder>,
    /// Optional world-space waypoint rendered when a live C3 neural brain drives the lab.
    pub brain_goal: Option<Vec2>,
    spaceling: SpacelingAssembly,
    physics: PhysicsWorld,
    gravity_solver: GravitySolver,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShoveDiagnostic {
    pub tick: u64,
    pub point: Vec2,
    pub velocity_delta: Vec2,
}

impl SpacelingLabState {
    pub fn is_launch_trial(&self) -> bool {
        matches!(self.ground, Ground::Launch(_))
    }

    /// Cancels autonomous launch demonstrations and shelter builder routines so
    /// an active director lease (including a neutral `hold`) retains control.
    pub fn suppress_autonomous_demo(&mut self) {
        if let Ground::Launch(course) = &mut self.ground {
            course.demo = false;
        }
        self.builder = None;
    }

    pub fn is_construction_trial(&self) -> bool {
        self.is_launch_trial() || matches!(&self.ground, Ground::Bank(t) if t.layout.is_build())
    }

    pub fn is_scavenging_trial(&self) -> bool {
        use shelter::Layout::*;
        matches!(&self.ground, Ground::Bank(t)
            if t.layout.is_build() || matches!(t.layout, Scavenge | OutOfSight | BlockedPath))
    }

    /// The builder's current request for a precise approach, if any.
    /// The planner still owns the grip and the choice of material.
    pub fn builder_goal(&self) -> Option<NavigationGoal> {
        match self.builder? {
            shelter::Builder::Bank(b) => b.regrip_goal(self),
            shelter::Builder::Construction(b) => b.goal(),
            shelter::Builder::Mill(b) => b.goal(),
            shelter::Builder::Loft(b) => b.goal(),
        }
    }

    /// The same builder decisions and shower that the player sees, for
    /// watching a visit through the client's status command.
    pub fn shelter_diagnostics(&self) -> String {
        if let Ground::Launch(c) = &self.ground {
            return format!(
                "launch_height={:.2}\nlaunch_apogee={:.2}\nlaunch_charge={:.3}\nlaunch_burning={}\n",
                c.height(&self.physics),
                c.apogee,
                c.jet.remaining(),
                c.burning
            );
        }
        let Ground::Bank(trial) = &self.ground else {
            return String::new();
        };
        let stage = match self.builder {
            Some(shelter::Builder::Bank(b)) => format!("{:?}", b.stage),
            Some(shelter::Builder::Mill(b)) => format!("{:?}", b.stage()),
            Some(shelter::Builder::Loft(b)) => format!("{:?}", b.stage()),
            Some(shelter::Builder::Construction(b)) => format!("{:?}", b.stage()),
            None => "Manual".into(),
        };
        let mut result = format!(
            "shelter_layout={:?}\nshelter_stage={stage}\nshelter_tick={}\nshelter_wet_ticks={}\n",
            trial.layout, self.tick, trial.contact_ticks,
        );
        if let Some(mill) = &trial.mill {
            result.push_str(&format!("shelter_planks={}\n", mill.planks.len()));
        }
        if let Some(loft) = trial.loft {
            result.push_str(&format!(
                "shelter_deck={}\nshelter_roof={}\n",
                loft.deck.anchored(&self.physics),
                loft.roof.anchored(&self.physics)
            ));
        }
        if let Some(site) = trial.site() {
            result.push_str(&format!(
                "shelter_peg={}\nshelter_wall={}\nshelter_roof={}\n",
                site.base.anchored(&self.physics),
                site.wall_up(&self.physics),
                site.intact(&self.physics),
            ));
            if site.roof.ends.is_some() {
                result.push_str(&format!(
                    "shelter_beam={}\nshelter_braced={}\n",
                    site.roof.intact(&self.physics),
                    site.reinforced(&self.physics)
                ));
            }
            if let Some(board) = site.floor {
                result.push_str(&format!(
                    "shelter_floor={}\n",
                    board.anchored(&self.physics)
                ));
            }
        }
        if let Some(job) = self.bank_builder().and_then(|b| b.fetch()) {
            result.push_str(&format!(
                "shelter_fetch={:?}\nshelter_seen={}\nshelter_rejected={}\n",
                job.step(),
                job.sightings().count(),
                job.sightings().filter(|s| s.rejected).count(),
            ));
            if let Some(target) = job.target() {
                result.push_str(&format!("shelter_target={target}\n"));
            }
            if job.step() == engine_rapier::spaceling::fetch::FetchStep::ClearPath
                && let Some(task) = job.clearance()
            {
                result.push_str(&format!(
                    "shelter_clearance={:?}\nshelter_obstacle={}\n",
                    task.step(),
                    task.obstacle().unwrap()
                ));
            }
        }
        result
    }

    fn wood(&self) -> &[wood::Sample] {
        match &self.ground {
            Ground::Planet(_) => &WOOD,
            Ground::Bank(trial) => &trial.samples,
            Ground::Launch(course) => course.stock(),
        }
    }

    /// The planet supplies a local gravity field. On the bank Rapier
    /// supplies uniform surface gravity to every dynamic body directly.
    fn advance_ground(&mut self, dt: f32) -> Vec2 {
        let Ground::Planet(planet) = &self.ground else {
            self.gravity = shelter::GRAVITY;
            return Vec2::ZERO;
        };
        self.planet.angle = (self.planet.angle + self.config.planet_angular_velocity * dt)
            .rem_euclid(std::f32::consts::TAU);
        planet.set_next_pose(&mut self.physics, self.planet.center, self.planet.angle);
        self.physics.clear_forces();
        let position = self.spaceling_snapshot().motion.position;
        let reference_radius = self.planet.radius + self.spaceling_spec.half_height();
        let mut participants =
            [GravityParticipant::target(GravityId::new(2), position, 1.0); 2 + WOOD.len()];
        participants[0] = GravityParticipant {
            id: GravityId::new(1),
            position: self.planet.center,
            source_mass: self.config.gravity_acceleration * reference_radius * reference_radius,
            response_scale: 0.0,
            source_policy: GravitySourcePolicy::Direct,
            source_shape: engine_gravity::GravitySourceShape::Point,
        };
        for (target, sample) in participants[2..].iter_mut().zip(WOOD) {
            let motion = self.physics.motion(sample.body).unwrap();
            *target = GravityParticipant::target(
                GravityId::new(sample.body.entity.value()),
                motion.position,
                1.0,
            );
        }
        let gravity = self
            .gravity_solver
            .solve(
                &participants,
                GravityConfig {
                    backend: GravityBackend::Exact,
                    softening: 0.05,
                    interaction_scale: dt,
                },
            )
            .expect("valid lab gravity");
        for (response, sample) in gravity[2..].iter().zip(WOOD) {
            self.physics
                .apply_acceleration(sample.body, response.velocity_delta / dt, true);
        }
        let delta = gravity[1].velocity_delta;
        self.gravity = delta / dt;
        delta
    }

    fn drive(&mut self, mut input: Option<SpacelingLabAction>, dt: f32) {
        if let Ground::Launch(course) = &mut self.ground {
            if input.is_some_and(|a| a.takes_control() || a.shove_held || a.builder_held) {
                course.demo = false;
            }
            if course.demo {
                input = Some(launch::demonstration(
                    self.tick,
                    self.spaceling_snapshot().motion.position.x,
                ));
            }
        }
        if let Some(action) = input {
            let toggle_builder = action.builder_held && !self.builder_held;
            if action.scavenge_held && !self.scavenge_held {
                let layout = match &self.ground {
                    Ground::Bank(t) if t.layout == shelter::Layout::Scavenge => {
                        shelter::Layout::OutOfSight
                    }
                    Ground::Bank(t) if t.layout == shelter::Layout::OutOfSight => {
                        shelter::Layout::BlockedPath
                    }
                    Ground::Bank(t) if t.layout == shelter::Layout::BlockedPath => {
                        shelter::Layout::Construction
                    }
                    Ground::Bank(t) if t.layout == shelter::Layout::Construction => {
                        shelter::Layout::Raised
                    }
                    Ground::Bank(t) if t.layout == shelter::Layout::Raised => {
                        shelter::Layout::Spliced
                    }
                    Ground::Bank(t) if t.layout == shelter::Layout::Spliced => {
                        shelter::Layout::Loft
                    }
                    _ => shelter::Layout::Scavenge,
                };
                *self = Self::new(self.config, Some(layout));
                self.builder = shelter::Builder::resume(self);
            } else if action.counterweight_held && !self.counterweight_held {
                *self = Self::new(self.config, Some(shelter::Layout::Counterweight));
            } else if action.switch_held && !self.switch_held {
                let layout =
                    matches!(self.ground, Ground::Planet(_)).then_some(shelter::Layout::Bough);
                *self = Self::new(self.config, layout);
            }
            self.switch_held = action.switch_held;
            self.counterweight_held = action.counterweight_held;
            self.scavenge_held = action.scavenge_held;
            self.shove_held = action.shove_held;
            if action.takes_control() {
                self.builder = None;
            } else if toggle_builder {
                self.builder = if self.builder.is_some() {
                    None
                } else {
                    shelter::Builder::resume(self)
                };
            }
            self.builder_held = action.builder_held;
        }
        input = self.build(dt).or(input);
        if let Some(action) = input {
            self.control = SpacelingControl {
                walk: action.walk,
                jump_held: action.jump_held,
            };
            self.grip_held = action.grip_held;
            self.fasten_held = action.fasten_held;
        }
    }

    fn handles(ground: &Ground) -> impl Fn(ColliderId) -> bool {
        move |id| {
            if let Ground::Launch(course) = ground {
                return id.entity == course.cradle.board.body.entity;
            }
            if let Ground::Bank(trial) = ground
                && let Some(mill) = &trial.mill
            {
                // The casing and its mounted deck stay on the stand.
                if id.entity == mill.jet.body().entity || id.entity == mill.stand.timber.body.entity
                {
                    return false;
                }
            }
            id.entity != PLANET_ID || (matches!(ground, Ground::Planet(_)) && id.part != 0)
        }
    }

    fn handle_grip(&mut self) {
        let toggle = self.grip_held && !self.grip_was_held;
        self.grip_was_held = self.grip_held;
        self.spaceling.control_grip(
            &mut self.physics,
            &mut self.facing,
            self.control.walk,
            toggle,
            Self::handles(&self.ground),
        );
    }

    fn target(&self) -> Option<(ColliderId, Vec2)> {
        self.spaceling
            .grip_target(&self.physics, self.facing, Self::handles(&self.ground))
    }

    pub fn grip(&self) -> Option<engine_rapier::spaceling::grip::GripSnapshot> {
        self.spaceling.grip(&self.physics)
    }

    pub fn grip_loss(&self) -> Option<engine_rapier::spaceling::grip::GripLoss> {
        self.spaceling.grip_loss()
    }

    pub fn spaceling_snapshot(&self) -> SpacelingSnapshot {
        self.spaceling
            .snapshot(&self.physics)
            .expect("lab retains its spaceling")
    }

    pub fn is_planet_mode(&self) -> bool {
        matches!(self.ground, Ground::Planet(_))
    }

    pub fn creature_sensor_shared(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(2.0 * self.spaceling_spec.half_height())
    }

    /// Computes a live navigation target for an autonomous C3 brain in Spaceling Lab.
    /// On the rotating planet, advances a surface beacon 60° around the rim each time
    /// the spaceling reaches it; on the shelter bank, guides toward the dry shelter refuge.
    pub fn advance_brain_goal(&mut self, beacon: &mut PlanetBeacon) -> NavigationGoal {
        let goal = match &self.ground {
            Ground::Planet(_) => {
                let waypoint = |beacon: &PlanetBeacon| {
                    let a = self.planet.angle + beacon.angle;
                    let radius = self.planet.radius + self.spaceling_spec.half_height() + 0.2;
                    let position =
                        self.planet.center + Vec2::new(libm::cosf(a), libm::sinf(a)) * radius;
                    let offset = position - self.planet.center;
                    let velocity =
                        Vec2::new(-offset.y, offset.x) * self.config.planet_angular_velocity;
                    NavigationGoal {
                        arrival: Some(ArrivalCriteria::within(1.8)),
                        ..NavigationGoal::target(beacon.number, position, velocity)
                    }
                };
                let current = waypoint(beacon);
                if current.qualifies(self.spaceling_snapshot().navigation_sample(self.facing)) {
                    beacon.number += 1;
                    beacon.angle = (beacon.angle - std::f32::consts::FRAC_PI_3)
                        .rem_euclid(std::f32::consts::TAU);
                    waypoint(beacon)
                } else {
                    current
                }
            }
            Ground::Bank(_) | Ground::Launch(_) => {
                NavigationGoal::target(0, Vec2::new(0.0, 0.8), Vec2::ZERO)
            }
        };
        self.brain_goal = Some(goal.position);
        goal
    }

    /// Emits a `spaceling_polar_v1` observation for the live lab spaceling,
    /// rotated automatically to the local gravity-aligned upright frame.
    pub fn creature_observation_into(
        &self,
        sensor: &PolarSensor,
        goal: NavigationGoal,
        previous: engine_common::brain_controls::SpacelingControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let snap = self
            .spaceling
            .snapshot(&self.physics)
            .ok_or("spaceling missing")?;
        let gravity = if self.gravity.length_squared() > 1e-6 {
            self.gravity
        } else {
            match &self.ground {
                Ground::Planet(_) => {
                    let radial = (self.planet.center - snap.motion.position).normalized();
                    radial * self.config.gravity_acceleration
                }
                Ground::Bank(_) | Ground::Launch(_) => shelter::GRAVITY,
            }
        };
        let gravity_mag = gravity.length().max(1.0);
        let height = 2.0 * self.spaceling_spec.half_height();
        let jump_height =
            (self.spaceling_spec.jump_speed * self.spaceling_spec.jump_speed) / (2.0 * gravity_mag);
        let body = CreatureBody {
            id: self.spaceling.body(),
            body_length: height,
            width: 2.0 * self.spaceling_spec.radius,
            height,
            top_speed: self.spaceling_spec.walk_speed,
            jump_height,
            gravity,
            health_fraction: match snap.balance {
                SpacelingBalance::Balanced => 1.0,
                SpacelingBalance::Recovering => 0.65,
                SpacelingBalance::KnockedDown => 0.25,
            },
            support: snap.support,
            energy_fraction: self.spaceling.energy(),
            can_run: false,
            can_dive: false,
        };
        let context = CreatureContext {
            goal,
            remaining_seconds: 30.0,
            previous_move: f32::from(previous.move_milli) / 1000.0,
            previous_jump: previous.jump,
            previous_run: false,
            previous_dive: false,
        };
        let landmarks = [CreatureLandmark {
            kind: ObjectKind::ClockExit,
            position: goal.position,
            velocity: goal.velocity,
            radius: 0.75,
        }];
        let is_planet = matches!(self.ground, Ground::Planet(_));
        body.observe_with_landmarks_into(
            &self.physics,
            sensor,
            context,
            &landmarks,
            |id| {
                if is_planet && id.entity == PLANET_ID {
                    ObjectKind::Planet
                } else {
                    ObjectKind::OtherSolid
                }
            },
            out,
        )?;
        out.self_goal[27] = f32::from(previous.move_milli) / 1000.0;
        out.self_goal[28] = if previous.jump { 1.0 } else { 0.0 };
        out.self_goal[29] = if previous.grip { 1.0 } else { 0.0 };
        out.self_goal[30] = if previous.tool { 1.0 } else { 0.0 };
        let pack = self.spaceling.jetpack();
        let grip = self.spaceling.grip(&self.physics);
        let hand_holding = grip.is_some();
        let hand_stalled = grip.is_some_and(|g| {
            matches!(
                g.motion,
                engine_rapier::spaceling::grip::GripMotion::Stalled
            )
        });
        out.spaceling_extras = [
            if pack.is_some() { 1.0 } else { 0.0 },
            if pack.is_some_and(|p| p.active) {
                1.0
            } else {
                0.0
            },
            match snap.balance {
                SpacelingBalance::Balanced => 0.0,
                SpacelingBalance::Recovering => 0.5,
                SpacelingBalance::KnockedDown => 1.0,
            },
            0.0,
            0.0,
            0.0,
            0.0,
            if hand_holding { 1.0 } else { 0.0 },
            if hand_stalled { 1.0 } else { 0.0 },
            0.0,
        ];
        Ok(())
    }
}

/// Versioned, held-state controls. The last valid action in a tick wins.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpacelingLabAction {
    pub walk: f32,
    pub jump_held: bool,
    pub shove_held: bool,
    pub grip_held: bool,
    pub switch_held: bool,
    pub builder_held: bool,
    pub counterweight_held: bool,
    pub scavenge_held: bool,
    pub fasten_held: bool,
}

impl SpacelingLabAction {
    /// The same inputs give the player control from either automatic driver.
    pub fn takes_control(self) -> bool {
        self.walk != 0. || self.jump_held || self.grip_held || self.fasten_held
    }

    pub fn control(walk: f32, jump_held: bool) -> Action {
        Self::with_shove(walk, jump_held, false)
    }

    pub fn with_shove(walk: f32, jump_held: bool, shove_held: bool) -> Action {
        let mut payload = walk.to_le_bytes().to_vec();
        payload.push(u8::from(jump_held));
        payload.push(u8::from(shove_held));
        Action::scenario(CONTROL_V2, payload)
    }

    pub fn with_grip(walk: f32, jump_held: bool, shove_held: bool, grip_held: bool) -> Action {
        let mut payload = walk.to_le_bytes().to_vec();
        payload.extend([
            u8::from(jump_held),
            u8::from(shove_held),
            u8::from(grip_held),
        ]);
        Action::scenario(CONTROL_V3, payload)
    }

    pub fn encode(self) -> Action {
        let mut payload = self.walk.to_le_bytes().to_vec();
        payload.extend(
            [
                self.jump_held,
                self.shove_held,
                self.grip_held,
                self.switch_held,
                self.builder_held,
                self.counterweight_held,
                self.scavenge_held,
                self.fasten_held,
            ]
            .map(u8::from),
        );
        Action::scenario(CONTROL_V8, payload)
    }

    pub fn decode(action: &Action) -> Option<Self> {
        let Action::Scenario { kind, payload } = action else {
            return None;
        };
        let expected_length = match *kind {
            CONTROL_V1 => 5,
            CONTROL_V2 => 6,
            CONTROL_V3 => 7,
            CONTROL_V4 => 8,
            CONTROL_V5 => 9,
            CONTROL_V6 => 10,
            CONTROL_V7 => 11,
            CONTROL_V8 => 12,
            _ => return None,
        };
        if payload.len() != expected_length || payload[4..].iter().any(|value| *value > 1) {
            return None;
        }
        let walk = f32::from_le_bytes(payload[..4].try_into().ok()?);
        walk.is_finite().then_some(Self {
            walk: walk.clamp(-1.0, 1.0),
            jump_held: payload[4] != 0,
            shove_held: payload.get(5).is_some_and(|value| *value != 0),
            grip_held: payload.get(6).is_some_and(|value| *value != 0),
            switch_held: payload.get(7).is_some_and(|value| *value != 0),
            builder_held: payload.get(8).is_some_and(|value| *value != 0),
            counterweight_held: payload.get(9).is_some_and(|value| *value != 0),
            scavenge_held: payload.get(10).is_some_and(|value| *value != 0),
            fasten_held: payload.get(11).is_some_and(|value| *value != 0),
        })
    }
}

impl SpacelingLabState {
    fn new(config: SpacelingLabConfig, bank: Option<shelter::Layout>) -> Self {
        Self::on_ground(config, |physics, planet| match bank {
            Some(layout) => Ground::Bank(Box::new(shelter::Trial::new(physics, layout))),
            None => Ground::Planet(
                PlanetAssembly::insert(physics, PLANET_ID, planet, &BUMPS)
                    .expect("valid lab planet"),
            ),
        })
    }

    fn on_ground(
        config: SpacelingLabConfig,
        prepare: impl FnOnce(&mut PhysicsWorld, PlanetSpec) -> Ground,
    ) -> Self {
        // This fixture is intentionally unrandomized; seed remains a host/replay input.
        let defaults = SpacelingLabConfig::default();
        let config = SpacelingLabConfig {
            planet_angular_velocity: if config.planet_angular_velocity.is_finite() {
                config.planet_angular_velocity.clamp(-0.5, 0.5)
            } else {
                defaults.planet_angular_velocity
            },
            gravity_acceleration: if config.gravity_acceleration.is_finite() {
                config.gravity_acceleration.clamp(0.0, 100.0)
            } else {
                defaults.gravity_acceleration
            },
        };
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig {
            solver_iterations: 8,
            internal_stabilization_iterations: 2,
            max_ccd_substeps: 2,
            // Character support queries the local narrow phase directly.
            collect_events: false,
            ..PhysicsWorldConfig::default()
        });
        let planet = PlanetSpec {
            center: Vec2::ZERO,
            radius: PLANET_RADIUS,
            angle: 0.0,
        };
        let mut ground = prepare(&mut physics, planet);
        let spaceling_spec = SpacelingSpec::default();
        let start = match &ground {
            Ground::Planet(_) => Vec2::new(0., PLANET_RADIUS + spaceling_spec.half_height() + 0.15),
            Ground::Bank(t) => t.layout.start(),
            Ground::Launch(_) => launch::START,
        };
        let mut spaceling =
            SpacelingAssembly::insert(&mut physics, SPACELING_ID, start, 0.0, spaceling_spec)
                .expect("valid lab spaceling");
        let building = matches!(&ground, Ground::Bank(t) if t.layout.is_build())
            || matches!(ground, Ground::Launch(_));
        if building {
            assert!(spaceling.equip_jetpack(1.));
        }
        if let Ground::Bank(trial) = &mut ground
            && trial.layout == shelter::Layout::Loft
        {
            trial.loft = shelter::loft::survey(&physics, &spaceling, shelter::loft::HIGH_WATER);
        }
        if matches!(ground, Ground::Planet(_)) {
            for sample in WOOD {
                sample.insert(&mut physics, config.planet_angular_velocity);
            }
        }
        SpacelingLabState {
            config,
            tick: 0,
            planet,
            spaceling_spec,
            control: SpacelingControl::default(),
            gravity: Vec2::ZERO,
            airborne_ticks: 0,
            last_airtime_ticks: 0,
            landings: 0,
            shove_held: false,
            shove_was_held: false,
            grip_held: false,
            grip_was_held: false,
            fasten_held: false,
            fastening: Default::default(),
            slips: 0,
            shoves: 0,
            last_shove: None,
            gait_phase: 0.0,
            facing: if building { -1. } else { 1. },
            was_grounded: false,
            ground,
            switch_held: false,
            counterweight_held: false,
            scavenge_held: false,
            builder_held: false,
            builder: None,
            brain_goal: None,
            spaceling,
            physics,
            gravity_solver: GravitySolver::new(),
        }
    }
}

impl SpacelingLabScenario {
    pub fn vertical_launch(config: SpacelingLabConfig, demo: bool) -> SpacelingLabState {
        SpacelingLabState::on_ground(config, |world, _| {
            Ground::Launch(Box::new(launch::Course::new(world, demo)))
        })
    }
}

impl Scenario for SpacelingLabScenario {
    type State = SpacelingLabState;
    type Config = SpacelingLabConfig;

    fn init(config: Self::Config, _seed: u64) -> Self::State {
        SpacelingLabState::new(config, None)
    }

    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        let dt = dt.as_secs_f32();
        if dt <= 0.0 || !dt.is_finite() {
            return StepResult::default();
        }
        state.drive(
            actions
                .iter()
                .filter_map(SpacelingLabAction::decode)
                .next_back(),
            dt,
        );
        state.handle_grip();
        if let Ground::Bank(trial) = &mut state.ground {
            let fastening = state.fasten_held
                && !state.grip_held
                && !state.control.jump_held
                && state.control.walk == 0.;
            if let Some(mill) = trial.mill.as_ref().filter(|mill| !mill.full()) {
                if state.fastening.work_mill(
                    mill.view(),
                    &state.spaceling,
                    &mut state.physics,
                    state.facing,
                    fastening,
                    dt,
                ) {
                    trial.cut(&state.spaceling, &mut state.physics, state.facing);
                }
            } else if let Some(loft) = trial.loft {
                state.fastening.loft(
                    loft,
                    &state.spaceling,
                    &mut state.physics,
                    state.facing,
                    fastening,
                    dt,
                );
            } else if let Some(site) = trial.site() {
                state.fastening.apply(
                    site,
                    &state.spaceling,
                    &mut state.physics,
                    state.facing,
                    fastening,
                    dt,
                );
            }
        }
        let had_grip = state.grip().is_some();
        let delta = state.advance_ground(dt);
        if let Ground::Launch(course) = &mut state.ground {
            let free = !state.grip_held && !state.control.jump_held && state.control.walk == 0.;
            if free && !state.shove_held && course.flight.is_none() {
                state.fastening.work_launch(
                    course.cradle,
                    &course.jet,
                    &state.spaceling,
                    &mut state.physics,
                    state.facing,
                    state.fasten_held,
                    dt,
                );
            } else {
                state.fastening.interrupt(state.fasten_held);
            }
            course.valve(
                &state.spaceling,
                &mut state.physics,
                free && state.shove_held && !state.fasten_held,
                dt,
            );
        } else if state.shove_held && !state.shove_was_held {
            let snapshot = state.spaceling_snapshot();
            let up = if state.gravity.length_squared() > 1e-6 {
                state.gravity.normalized() * -1.0
            } else {
                snapshot.up
            };
            let velocity_delta = Vec2::new(up.y, -up.x) * (4.0 * state.facing) + up * 6.0;
            let point = snapshot.motion.position
                + Vec2::new(0.0, state.spaceling_spec.half_segment)
                    .rotate_radians(snapshot.motion.angle);
            let mass = state
                .physics
                .body_mass(state.spaceling.body())
                .expect("lab body exists");
            if state.physics.apply_impulse_at_point(
                state.spaceling.body(),
                velocity_delta * mass,
                point,
                true,
            ) {
                state.shoves += 1;
                state.last_shove = Some(ShoveDiagnostic {
                    tick: state.tick,
                    point,
                    velocity_delta,
                });
            }
        }
        state.shove_was_held = state.shove_held;
        state
            .spaceling
            .apply_control(&mut state.physics, state.control, state.gravity, dt);
        state
            .physics
            .apply_velocity_delta(state.spaceling.body(), delta, true);
        if had_grip && state.grip().is_none() {
            state.slips += 1;
        }
        state.physics.step(dt);
        if let Ground::Launch(course) = &mut state.ground {
            state.physics.clear_body_forces(course.jet.body());
            if course.flight.is_some() {
                course.apogee = course.apogee.max(course.height(&state.physics));
            }
        }
        let spaceling = state.spaceling_snapshot();
        if let Ground::Bank(trial) = &mut state.ground {
            trial.step(
                &state.physics,
                state.tick,
                state.spaceling_spec,
                spaceling.motion,
            );
        }
        state.tick += 1;

        if spaceling.grounded() {
            if !state.was_grounded {
                state.last_airtime_ticks = state.airborne_ticks;
                state.landings += 1;
            }
            state.airborne_ticks = 0;
            state.gait_phase = (state.gait_phase + spaceling.relative_speed.abs() * dt * 5.0)
                .rem_euclid(std::f32::consts::TAU);
        } else {
            state.airborne_ticks += 1;
        }
        state.was_grounded = spaceling.grounded();
        StepResult::default()
    }

    fn observe(state: &Self::State) -> Observation {
        let spaceling = state.spaceling_snapshot();
        let mut payload = vec![
            11,
            u8::from(state.switch_held),
            u8::from(state.counterweight_held),
            u8::from(state.scavenge_held),
            u8::from(state.builder_held),
            match &state.ground {
                Ground::Planet(_) => 0,
                Ground::Launch(_) => 10,
                Ground::Bank(t) => match t.layout {
                    shelter::Layout::Bough => 1,
                    shelter::Layout::Counterweight => 2,
                    shelter::Layout::Scavenge => 3,
                    shelter::Layout::OutOfSight => 4,
                    shelter::Layout::BlockedPath => 5,
                    shelter::Layout::Construction => 6,
                    shelter::Layout::Raised => 7,
                    shelter::Layout::Spliced => 8,
                    shelter::Layout::Loft => 9,
                },
            },
        ];
        for value in [
            state.tick,
            spaceling.jumps,
            state.landings,
            state.airborne_ticks,
            state.shoves,
            spaceling.knockdowns,
            spaceling.recoveries,
            spaceling.get_up_attempts,
        ] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        for value in [
            spaceling.motion.position.x,
            spaceling.motion.position.y,
            spaceling.motion.angle,
            spaceling.motion.linear_velocity.x,
            spaceling.motion.linear_velocity.y,
            spaceling.motion.angular_velocity,
            spaceling.up.x,
            spaceling.up.y,
            spaceling.relative_speed,
            state.gravity.x,
            state.gravity.y,
            state.planet.angle,
            state.control.walk,
            spaceling.recovery_progress,
            spaceling.settled_seconds,
        ] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.push(u8::from(state.control.jump_held));
        payload.push(u8::from(state.shove_held));
        payload.push(spaceling.get_up_result as u8);
        payload.push(match spaceling.balance {
            engine_rapier::spaceling::SpacelingBalance::Balanced => 0,
            engine_rapier::spaceling::SpacelingBalance::KnockedDown => 1,
            engine_rapier::spaceling::SpacelingBalance::Recovering => 2,
        });
        payload.push(u8::from(spaceling.last_knockdown.is_some()));
        if let Some(disturbance) = spaceling.last_knockdown {
            payload.extend_from_slice(&disturbance.velocity_change.to_le_bytes());
            payload.extend_from_slice(&disturbance.angular_speed.to_le_bytes());
        }
        payload.push(u8::from(spaceling.grounded()));
        if let Some(support) = spaceling.support {
            payload.extend_from_slice(&support.collider.entity.value().to_le_bytes());
            payload.extend_from_slice(&support.collider.role.value().to_le_bytes());
            payload.extend_from_slice(&support.collider.part.to_le_bytes());
            for value in [
                support.normal.x,
                support.normal.y,
                support.velocity.x,
                support.velocity.y,
                support.angular_velocity,
            ] {
                payload.extend_from_slice(&value.to_le_bytes());
            }
        }
        payload.push(u8::from(state.grip_held));
        payload.extend_from_slice(&state.facing.to_le_bytes());
        payload.extend_from_slice(&state.slips.to_le_bytes());
        payload.push(state.grip_loss().map_or(0, |loss| loss as u8));
        let grip = state.grip();
        payload.push(u8::from(grip.is_some()));
        if let Some(grip) = grip {
            payload.extend_from_slice(&grip.collider.entity.value().to_le_bytes());
            payload.extend_from_slice(&grip.collider.part.to_le_bytes());
            payload.push(grip.motion as u8);
            for value in [grip.point.x, grip.point.y, grip.force] {
                payload.extend_from_slice(&value.to_le_bytes());
            }
        }
        for sample in state.wood() {
            let motion = state.physics.motion(sample.body).unwrap();
            for value in [
                motion.position.x,
                motion.position.y,
                motion.angle,
                motion.linear_velocity.x,
                motion.linear_velocity.y,
                motion.angular_velocity,
            ] {
                payload.extend_from_slice(&value.to_le_bytes());
            }
        }
        if let Ground::Bank(trial) = &state.ground {
            for drops in trial.catches() {
                payload.extend_from_slice(&drops.to_le_bytes());
            }
            payload.push(u8::from(trial.clear(&state.physics)));
            payload.extend_from_slice(&trial.contact_ticks.to_le_bytes());
            payload.push(u8::from(trial.hit));
            payload.push(u8::from(state.builder.is_some()));
            if let Some(builder) = state.bank_builder() {
                builder.observe(&mut payload);
            }
            if let Some(mill) = &trial.mill {
                payload.push(mill.planks.len() as u8);
                if let Some(shelter::Builder::Mill(sawyer)) = state.builder {
                    payload.push(sawyer.stage() as u8);
                }
            }
            if let Some(loft) = trial.loft {
                if let Some(shelter::Builder::Loft(b)) = state.builder {
                    payload.extend([b.stage() as u8, u8::from(b.working_on_deck())]);
                }
                payload.extend([
                    u8::from(loft.deck.anchored(&state.physics)),
                    u8::from(loft.roof.anchored(&state.physics)),
                ]);
                payload.extend(state.spaceling.energy().to_le_bytes());
                payload.extend(state.fastening.progress().to_le_bytes());
            }
            if let Some(site) = trial.site() {
                if let Some(b) = state.construction() {
                    payload.extend([b.stage() as u8, u8::from(b.building_roof())]);
                }
                payload.extend([
                    u8::from(site.base.anchored(&state.physics)),
                    u8::from(site.wall_up(&state.physics)),
                    u8::from(site.intact(&state.physics)),
                ]);
                if let Some(ends) = site.roof.ends {
                    for end in ends {
                        payload.push(u8::from(state.physics.contains_joint(end.seam)));
                    }
                }
                if let Some(board) = site.floor {
                    payload.push(u8::from(board.anchored(&state.physics)));
                }
                payload.extend(state.spaceling.energy().to_le_bytes());
                payload.extend(state.fastening.progress().to_le_bytes());
            }
        }
        if let Ground::Launch(c) = &state.ground {
            let m = state.physics.motion(c.jet.body()).unwrap();
            payload.extend(
                c.cradle
                    .guides
                    .map(|peg| u8::from(peg.anchored(&state.physics))),
            );
            payload.extend([
                u8::from(c.demo),
                u8::from(c.cradle.mounted(&state.physics, &c.jet)),
                u8::from(c.cradle.restrained(&state.physics)),
                u8::from(c.burning),
                u8::from(c.flight.is_some()),
            ]);
            for value in [
                m.position.x,
                m.position.y,
                m.angle,
                m.linear_velocity.x,
                m.linear_velocity.y,
                m.angular_velocity,
                c.jet.remaining(),
                c.height(&state.physics),
                c.apogee,
                state.fastening.progress(),
            ] {
                payload.extend(value.to_le_bytes());
            }
        }
        Observation { payload }
    }

    fn render_frame(state: &Self::State) -> RenderFrame {
        render::frame(state)
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: FIXED_HZ }
    }
}

#[cfg(test)]
mod tests;
