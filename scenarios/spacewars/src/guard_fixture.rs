//! Acceptance scenes for a government tank's guard (#240), on the tanks'
//! proving ground with the smooth surface that the surface games' planets
//! have. Each case scripts what happens around its guards and samples every
//! step. Timing belongs to callers; sampling, checks and replay are outside it.

use std::{
    collections::BTreeMap,
    f32::consts::{FRAC_PI_2, PI, TAU},
    time::Duration,
};

use engine_common::{DirtMode, Scenario};
use engine_core::Vec2;
use engine_rapier::cannon::bracket::Outcome;
use engine_terrain::{Brush, EditMode, TerrainEdit, TerrainSurface};
use serde::Serialize;

use crate::{
    Allegiance, PlayerId, SpacewarsScenario, SpacewarsState,
    surface_sortie::{self, SurfacePilot},
    tanks::{
        GUARD_PLAN_TICKS, GUARD_PLANS_PER_STEP, GuardHalt, GuardHold, GuardLesson, LEASH,
        MAX_OPPONENTS, MAX_TANKS, MOVE_TICKS, MOVES, RETAIN_TICKS, STILL_TICKS, ShotBody, ShotEnd,
        ShotOutcome, ShotStop, TRAVEL, TankCommand, TankId, TankShot, TankShotId,
    },
};

pub const GUARD_FIXTURE_VERSION: &str = "planetary-guard-240-v5";
/// The steps each scene takes, once built, before its guards begin.
const WARMUP_STEPS: usize = 60;
const GOVERNMENT: Allegiance = Allegiance::INITIAL_GOVERNMENT;
const FIRST: Allegiance = Allegiance::Player(PlayerId::PLAYER_1);
const SECOND: Allegiance = Allegiance::Player(PlayerId::PLAYER_2);
/// Where the ships a scene doesn't use are held, far beyond any guard's range.
const PARKED: [Vec2; 2] = [Vec2::new(250.0, 850.0), Vec2::new(750.0, 850.0)];

/// Where a scene puts things, in units along the planet's surface clockwise of
/// its top, as the planet turns.
const SPACELING_ARC: f32 = 14.0;
const CALIBRATION_ARCS: [f32; 2] = [18.0, -21.0];
const LANDED_SHIP_ARC: f32 = -20.0;
/// The covered opponent, the friend that covers it and the open opponent of
/// the choice scene, and where the friend goes.
const CHOICE_ARCS: [f32; 3] = [12.0, 20.0, -16.0];
const FRIEND_GONE_ARC: f32 = 60.0;
/// An opponent the tank tells, hidden beyond the horizon and beyond the
/// guard's pursuit range, and where it comes into sight.
const HIDDEN_ARC: f32 = 50.0;
const SEEN_ARC: f32 = 18.0;
/// An opponent beyond the horizon, within the guard's pursuit range.
const BEYOND_ARC: f32 = 37.0;
/// The middle of the gap, and how many cells across half of it is.
const GAP: (f32, u32) = (10.0, 3);
/// Where the harried guard's two opponents stand in each phase, from where the
/// guard stands as the phase begins: one in sight at first; then, to draw the
/// guard back and forth, one beyond the horizon within its pursuit range on one
/// side and then the other, while the second stays beyond its range, more
/// often than the guard's moves and travel let it drive; and then one in sight
/// on either side again.
const HARRY_PHASES: [[f32; 2]; 13] = [
    [16.0, -50.0],
    [37.0, -50.0],
    [50.0, -37.0],
    [37.0, -50.0],
    [50.0, -37.0],
    [37.0, -50.0],
    [50.0, -37.0],
    [37.0, -50.0],
    [50.0, -37.0],
    [37.0, -50.0],
    [50.0, -37.0],
    [16.0, -50.0],
    [50.0, -16.0],
];

/// The share of the cannon's speed that the calibration scene's rounds fly
/// with, as with a weak charge, which only a guard's rounds can tell it.
const WEAK_CHARGE: f32 = 0.85;
/// The steps of the scripts' turns.
const MOVE_OFF_STEP: usize = 400;
const FRIEND_GOES_STEP: usize = 1500;
const COMES_OUT_STEP: usize = 240;
// Hide again between the second and third hits. The third now
// exhausts the shared armor, leaving no live opponent to remember.
const GOES_BACK_STEP: usize = 540;
/// How often the harried guard's tank is knocked, and its opponents move on to
/// their next places.
const KNOCK_STEPS: usize = 200;
const HARRY_PHASE_STEPS: usize = 300;
/// How fast a knock throws the harried tank along the ground.
const KNOCK_SPEED: f32 = 3.0;
/// The pass, against the turning ground: the ship comes level from
/// [`PASS_ARC`] at [`PASS_HEIGHT`] and [`PASS_SPEED`], and from
/// [`PASS_STEPS`] on climbs at [`CLIMB_SPEED`] as well.
const PASS_ARC: f32 = -25.0;
const PASS_HEIGHT: f32 = 20.0;
const PASS_SPEED: f32 = 2.0;
const CLIMB_SPEED: f32 = 8.0;
const PASS_STEPS: usize = 1500;
/// How far the crowd's ships circle above the surface, and how fast they go
/// round, in radians a second.
const CROWD_SHIPS: [(f32, f32); 2] = [(30.0, 0.12), (40.0, -0.1)];

/// What a scene of the guard fixture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardCase {
    /// A guard strikes a player's spaceling on foot.
    Spaceling,
    /// A guard whose rounds fly short of its reckoning finds the power that
    /// strikes a player's tank, and strikes it again once the tank has moved
    /// off.
    Tank,
    /// A guard attacks the patrol rover of a player's planet as it drives by.
    /// The guard leads only what flies, and its rounds don't catch the rover
    /// as it drives.
    Rover,
    /// A guard strikes a player's landed ship.
    Ship,
    /// A ship passes over a guard and climbs away.
    Pass,
    /// A guard fights the opponent it may before one beside a friend, and that
    /// one once the friend has gone.
    Choice,
    /// An opponent comes out from behind the ground and goes back.
    Occlusion,
    /// A guard drives a short way to fight an opponent beyond its horizon.
    Pursuit,
    /// A gap lies between a guard and an opponent beyond its horizon.
    Gap,
    /// A guard's tank is knocked about while its opponents trade places.
    Harry,
    /// As many tanks as a world holds, all but two of them guarded, among two
    /// players' circling ships and spacelings.
    Crowd,
}

impl GuardCase {
    /// Every case, in the order the lab and the docs list them.
    pub const ALL: [Self; 11] = [
        Self::Spaceling,
        Self::Tank,
        Self::Rover,
        Self::Ship,
        Self::Pass,
        Self::Choice,
        Self::Occlusion,
        Self::Pursuit,
        Self::Gap,
        Self::Harry,
        Self::Crowd,
    ];

    /// The case's name, as the lab takes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spaceling => "spaceling",
            Self::Tank => "tank",
            Self::Rover => "rover",
            Self::Ship => "ship",
            Self::Pass => "pass",
            Self::Choice => "choice",
            Self::Occlusion => "occlusion",
            Self::Pursuit => "pursuit",
            Self::Gap => "gap",
            Self::Harry => "harry",
            Self::Crowd => "crowd",
        }
    }

    /// How many steps the scene runs once its guards begin.
    pub fn steps(self) -> usize {
        match self {
            Self::Spaceling | Self::Ship | Self::Gap | Self::Crowd => 900,
            Self::Occlusion => 1200,
            Self::Pursuit => 1500,
            Self::Rover | Self::Tank => 1800,
            Self::Choice => 2400,
            Self::Pass => 3000,
            Self::Harry => 4200,
        }
    }
}

/// A guarded tank and what its guard is doing, after a step.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuardTrack {
    pub health: f32,
    pub position: [f32; 2],
    pub angle: f32,
    /// Whether the tank stands on its wheels.
    pub supported: bool,
    /// How far round the planet it stands.
    pub arc: f32,
    #[serde(serialize_with = "debug")]
    pub target: Option<ShotBody>,
    #[serde(serialize_with = "debug")]
    pub hold: Option<GuardHold>,
    pub elevation: f32,
    pub power: f32,
    pub lead: f32,
    pub confident: bool,
    #[serde(serialize_with = "debug")]
    pub pending: Option<TankShotId>,
    #[serde(serialize_with = "debug")]
    pub last: Option<GuardLesson>,
    pub fired: u32,
    pub learned: u32,
    pub plans: u32,
    pub drive: Option<f32>,
    #[serde(serialize_with = "debug")]
    pub halt: Option<GuardHalt>,
    pub from_post: f32,
    pub travel: f32,
    pub moves: u32,
}

/// A round that a tank fired, or one that ended, in a step.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotTrack {
    #[serde(serialize_with = "debug")]
    pub shot: TankShotId,
    /// Which of the scene's guards fired it, or none for another tank.
    pub guard: Option<usize>,
    #[serde(serialize_with = "debug")]
    pub target: Option<ShotBody>,
    pub position: [f32; 2],
    pub velocity: [f32; 2],
    /// How it ended, and what it did, once it has.
    #[serde(serialize_with = "debug")]
    pub end: Option<ShotEnd>,
}

impl ShotTrack {
    /// Whether the round harmed `body`.
    fn harmed(&self, body: ShotBody) -> bool {
        self.end.as_ref().is_some_and(|end| {
            end.harm
                .iter()
                .any(|harm| harm.body == body && harm.health > 0.0)
        })
    }

    /// Whether the round burst on `body`.
    fn burst_on(&self, body: ShotBody) -> bool {
        let on = ShotOutcome::Burst {
            on: Some(ShotStop::Body(body)),
        };
        self.end.as_ref().is_some_and(|end| end.outcome == on)
    }
}

fn debug<T: std::fmt::Debug, S: serde::Serializer>(
    value: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&format_args!("{value:?}"))
}

/// The world after a step.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuardSample {
    /// How many steps have run since the guards began.
    pub step: usize,
    /// Each of the scene's guards, or none once its tank is destroyed.
    pub guards: Vec<Option<GuardTrack>>,
    /// The rounds that tanks fired in the step, and those that ended in it.
    pub fired: Vec<ShotTrack>,
    pub ended: Vec<ShotTrack>,
    /// Each ship's position and life.
    pub ships: Vec<[f32; 3]>,
    /// Each other tank's health, in the order the scene placed them.
    pub others: Vec<Option<f32>>,
    pub spacelings: Vec<[f32; 2]>,
    pub rovers: Vec<(u64, f32)>,
    pub guard_plans: usize,
    pub sight_casts: usize,
    pub craters: u64,
    /// A hash of every body's motion in the world.
    pub world: String,
}

/// A scene of the guard fixture.
pub struct GuardFixture {
    pub state: SpacewarsState,
    case: GuardCase,
    /// How many steps have run since the guards began.
    step: usize,
    pilots: Vec<SurfacePilot>,
    guards: Vec<TankId>,
    /// The tanks the scene places that no guard drives.
    others: Vec<TankId>,
    /// The newest shot that a sample has told. Shots are numbered in the order
    /// they're fired.
    newest: Option<TankShotId>,
    /// The newest round that the calibration scene has weakened.
    weakened: Option<TankShotId>,
}

impl GuardFixture {
    /// Builds the scene of `case` from `seed`, with dirt of `shape`, and runs
    /// it until its guards begin.
    pub fn new(seed: u64, shape: DirtMode, case: GuardCase) -> Self {
        let mut state = SpacewarsScenario::init_tank_proving_ground(seed);
        // A player's planet keeps a patrol rover, which only its scene wants.
        if case != GuardCase::Rover {
            state.planets[0].owner_id = None;
        }
        // The ground is smooth, as the surface games' planets are.
        state.terrain.planets.remove(&0);
        state.terrain.surface = TerrainSurface::Interpolated;
        state.enable_planet_terrain(0).expect("smooth ground");
        state
            .enable_loose_terrain(surface_sortie::dirt_config(shape))
            .expect("loose dirt");
        let mut fixture = Self {
            state,
            case,
            step: 0,
            pilots: Vec::new(),
            guards: Vec::new(),
            others: Vec::new(),
            newest: None,
            weakened: None,
        };
        fixture.script_ships();
        if case == GuardCase::Ship {
            // The ship comes down on its tail and stands there.
            let (above, up) = fixture.above(LANDED_SHIP_ARC, 5.0);
            let planet = fixture.state.planets[0];
            let ship = &mut fixture.state.ships[0];
            ship.position = above;
            ship.velocity = crate::planet_surface_velocity(&planet, above);
            ship.direction = up;
            ship.rotation_radians = crate::rotation_for_direction(up);
        }
        let spacelings: &[(PlayerId, f32)] = match case {
            GuardCase::Spaceling => &[(PlayerId::PLAYER_1, SPACELING_ARC)],
            GuardCase::Crowd => &[(PlayerId::PLAYER_1, 12.0), (PlayerId::PLAYER_2, -150.0)],
            _ => &[],
        };
        for &(owner, arc) in spacelings {
            let (above, up) = fixture.above(arc, 3.0);
            let angle = up.y.atan2(up.x) - FRAC_PI_2;
            let pilot = SurfacePilot::standing(&mut fixture.state, owner, above, angle);
            fixture.pilots.push(pilot);
        }
        fixture.host_step();
        fixture.place_cast();
        if case == GuardCase::Gap {
            fixture.cut(GAP.0, GAP.1);
        }
        for _ in 0..WARMUP_STEPS {
            fixture.script_ships();
            fixture.host_step();
        }
        for &id in &fixture.guards {
            assert!(fixture.state.guard_tank(id), "a guard for each");
        }
        fixture
    }

    /// Places the scene's tanks, each held on its brakes.
    fn place_cast(&mut self) {
        // Each guarded tank's arc, and each other tank's with its side.
        let (guards, others): (Vec<f32>, Vec<(f32, Allegiance)>) = match self.case {
            GuardCase::Spaceling | GuardCase::Rover | GuardCase::Ship | GuardCase::Pass => {
                (vec![0.0], vec![])
            }
            GuardCase::Tank => (vec![0.0], vec![(CALIBRATION_ARCS[0], FIRST)]),
            GuardCase::Choice => (
                vec![0.0],
                vec![
                    (CHOICE_ARCS[0], FIRST),
                    (CHOICE_ARCS[1], GOVERNMENT),
                    (CHOICE_ARCS[2], SECOND),
                ],
            ),
            GuardCase::Occlusion => (vec![0.0], vec![(HIDDEN_ARC, FIRST)]),
            GuardCase::Pursuit | GuardCase::Gap => (vec![0.0], vec![(BEYOND_ARC, FIRST)]),
            GuardCase::Harry => (
                vec![0.0],
                vec![(HARRY_PHASES[0][0], FIRST), (HARRY_PHASES[0][1], SECOND)],
            ),
            GuardCase::Crowd => {
                let circumference = TAU * self.state.planets[0].radius;
                let spacing = circumference / MAX_TANKS as f32;
                let arc = |n: usize| n as f32 * spacing;
                let others = [(5, FIRST), (11, SECOND)];
                let guards = (0..MAX_TANKS)
                    .filter(|n| others.iter().all(|&(other, _)| other != *n))
                    .map(arc)
                    .collect();
                let others = others.map(|(n, side)| (arc(n), side));
                (guards, others.to_vec())
            }
        };
        let cast = guards
            .into_iter()
            .map(|arc| (arc, GOVERNMENT, true))
            .chain(others.into_iter().map(|(arc, side)| (arc, side, false)));
        for (arc, side, guarded) in cast {
            let (above, up) = self.above(arc, 5.0);
            if self.case == GuardCase::Crowd && guarded {
                // Tanks come and go before each guard's, so that every guard's
                // id leaves the same remainder by GUARD_PLAN_TICKS: guards that
                // took their turns by their ids alone would all plan together.
                for _ in 1..GUARD_PLAN_TICKS {
                    let id = self.state.place_tank(above, -up, side);
                    assert!(self.state.remove_tank(id.expect("room for a tank")));
                    self.host_step();
                }
            }
            let id = self
                .state
                .place_tank(above, -up, side)
                .expect("room for the tank");
            let command = TankCommand {
                brake: true,
                ..TankCommand::default()
            };
            assert!(self.state.command_tank(id, command));
            if guarded {
                self.guards.push(id);
            } else {
                self.others.push(id);
            }
            self.host_step();
        }
    }

    /// The planet's center, how far it has turned, and its radius.
    fn planet(&self) -> (Vec2, f32, f32) {
        let body = self.state.physics.planet_body(0);
        let motion = self.state.physics.world.motion(body);
        let motion = motion.expect("the planet's body");
        (motion.position, motion.angle, self.state.planets[0].radius)
    }

    /// The point `height` above the planet's surface `arc` units clockwise of
    /// its top, as the planet turns, and the way up there.
    fn above(&self, arc: f32, height: f32) -> (Vec2, Vec2) {
        let (center, angle, radius) = self.planet();
        let up = Vec2::Y.rotate_radians(angle - arc / radius);
        (center + up * (radius + height), up)
    }

    /// How far round the planet `point` stands, as [`Self::above`] counts it.
    fn arc_of(&self, point: Vec2) -> f32 {
        let (center, angle, radius) = self.planet();
        let local = (point - center).rotate_radians(-angle);
        let turn = (local.y.atan2(local.x) - FRAC_PI_2 + PI).rem_euclid(TAU) - PI;
        -turn * radius
    }

    /// Moves the whole of tank `id` round the planet to `arc`, if it lives.
    fn carry(&mut self, id: TankId, arc: f32) {
        let Some(snapshot) = self.state.tank_snapshot(id) else {
            return;
        };
        let (center, _, radius) = self.planet();
        let turn = -(arc - self.arc_of(snapshot.assembly.chassis.position)) / radius;
        let drift = self.state.planets[0];
        for body in self.state.tank_bodies(id).expect("a live tank's bodies") {
            let world = &mut self.state.physics.world;
            let motion = world.motion(body).expect("a live tank's body");
            let position = center + (motion.position - center).rotate_radians(turn);
            // The tank keeps its motion against the ground.
            let ground = crate::planet_surface_velocity(&drift, motion.position);
            let against = (motion.linear_velocity - ground).rotate_radians(turn);
            let velocity = crate::planet_surface_velocity(&drift, position) + against;
            assert!(world.set_pose(body, position, motion.angle + turn, true));
            assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
        }
    }

    /// Knocks tank `id` along the ground, adding [`KNOCK_SPEED`] to its motion
    /// clockwise where `way` is 1 and the other way where it is -1, if it
    /// lives.
    fn knock(&mut self, id: TankId, way: f32) {
        let Some(snapshot) = self.state.tank_snapshot(id) else {
            return;
        };
        let (center, _, _) = self.planet();
        let up = (snapshot.assembly.chassis.position - center).normalized();
        let by = Vec2::new(up.y, -up.x) * (way * KNOCK_SPEED);
        for body in self.state.tank_bodies(id).expect("a live tank's bodies") {
            let world = &mut self.state.physics.world;
            let motion = world.motion(body).expect("a live tank's body");
            let velocity = motion.linear_velocity + by;
            assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
        }
    }

    /// Cuts the material out of a circle of `radius` cells, centered a unit
    /// under the ground at `arc`, and completes the steps the cut takes.
    fn cut(&mut self, arc: f32, radius: u32) {
        let planet = self.state.planets[0];
        let local = Vec2::Y.rotate_radians(-arc / planet.radius) * (planet.radius - 1.0);
        let center = self.state.terrain.planets[&0]
            .field
            .local_to_cell(local)
            .expect("a cell of the planet");
        let edit = TerrainEdit {
            brush: Brush::Circle { center, radius },
            mode: EditMode::Remove,
        };
        self.state.queue_planet_edit(0, edit).expect("a gap");
        self.host_step();
        self.host_step();
    }

    /// Puts ship `n` at `position`, moving at `velocity` with its nose toward
    /// `nose`, whole.
    fn fly(&mut self, n: usize, position: Vec2, velocity: Vec2, nose: Vec2) {
        let ship = &mut self.state.ships[n];
        ship.position = position;
        ship.velocity = velocity;
        ship.direction = nose;
        ship.rotation_radians = crate::rotation_for_direction(nose);
        ship.omega = 0.0;
        ship.life = ship.life_max;
    }

    /// Holds each ship where the scene has it on the step about to run. The
    /// ship that stands on the ground is left to it, and the ships the scene
    /// has no use for are held far off.
    fn script_ships(&mut self) {
        let t = self.step as f32 / 60.0;
        let (center, _, radius) = self.planet();
        for n in 0..self.state.ships.len() {
            match (self.case, n) {
                (GuardCase::Ship, 0) => {}
                (GuardCase::Pass, 1) => {
                    let climbing = t - PASS_STEPS as f32 / 60.0;
                    let climb = if climbing < 0.0 { 0.0 } else { CLIMB_SPEED };
                    let height = PASS_HEIGHT + climb * climbing.max(0.0);
                    // The arc the ship goes round each second, at the surface.
                    let rate = PASS_SPEED * radius / (radius + PASS_HEIGHT);
                    let (position, up) = self.above(PASS_ARC + rate * t, height);
                    let along = Vec2::new(up.y, -up.x) * (rate * (radius + height) / radius);
                    let ground = crate::planet_surface_velocity(&self.state.planets[0], position);
                    let nose = (along + up * climb).normalized();
                    self.fly(n, position, ground + along + up * climb, nose);
                }
                (GuardCase::Crowd, _) => {
                    // The ships start on opposite sides of the planet.
                    let (height, rate) = CROWD_SHIPS[n];
                    let angle = FRAC_PI_2 + n as f32 * PI - rate * t;
                    let out = Vec2::new(angle.cos(), angle.sin());
                    let velocity = Vec2::new(out.y, -out.x) * (rate * (radius + height));
                    let nose = velocity.normalized();
                    self.fly(n, center + out * (radius + height), velocity, nose);
                }
                _ => {
                    let ship = &mut self.state.ships[n];
                    ship.position = PARKED[n];
                    ship.velocity = Vec2::ZERO;
                }
            }
        }
    }

    /// Slows each round the first guard has fired since the last step to
    /// [`WEAK_CHARGE`] of the cannon's speed.
    fn weaken(&mut self) {
        let fired: Vec<(TankShotId, Vec2)> = self
            .state
            .tank_shots(self.guards[0])
            .filter(|shot| Some(shot.id) > self.weakened)
            .map(|shot| {
                let lost = shot.launch.power * (1.0 - WEAK_CHARGE);
                (shot.id, shot.launch.direction * lost)
            })
            .collect();
        for (id, lost) in fired {
            for shell in &mut self.state.debris {
                if shell.tank_round.is_some_and(|round| round.shot == id) {
                    shell.velocity -= lost;
                }
            }
            self.weakened = Some(id);
        }
    }

    /// Makes the scene's changes for the step about to run.
    pub fn prepare_step(&mut self) {
        self.script_ships();
        let step = self.step;
        match self.case {
            GuardCase::Tank => {
                self.weaken();
                if step == MOVE_OFF_STEP {
                    self.carry(self.others[0], CALIBRATION_ARCS[1]);
                }
            }
            GuardCase::Choice if step == FRIEND_GOES_STEP => {
                self.carry(self.others[1], FRIEND_GONE_ARC);
            }
            GuardCase::Occlusion if step == COMES_OUT_STEP => {
                self.carry(self.others[0], SEEN_ARC);
            }
            GuardCase::Occlusion if step == GOES_BACK_STEP => {
                self.carry(self.others[0], HIDDEN_ARC);
            }
            GuardCase::Harry => {
                if step > 0 && step % KNOCK_STEPS == 0 {
                    let way = if (step / KNOCK_STEPS) % 2 == 0 {
                        1.0
                    } else {
                        -1.0
                    };
                    self.knock(self.guards[0], way);
                }
                if step > 0 && step % HARRY_PHASE_STEPS == 0 {
                    let phase = (step / HARRY_PHASE_STEPS).min(HARRY_PHASES.len() - 1);
                    if let Some(tank) = self.state.tank_snapshot(self.guards[0]) {
                        let at = self.arc_of(tank.assembly.chassis.position);
                        for (n, offset) in HARRY_PHASES[phase].into_iter().enumerate() {
                            self.carry(self.others[n], at + offset);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn host_step(&mut self) {
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        if self.pilots.is_empty() {
            SpacewarsScenario::step(&mut self.state, &[], dt);
        } else {
            // Its pilots stand passively, so the world otherwise runs as it
            // does without them.
            SpacewarsScenario::step_with_surface_pilots(
                &mut self.state,
                &[],
                dt,
                &mut self.pilots,
                None,
                None,
                true,
                None,
                None,
            );
        }
    }

    /// Runs the step that [`Self::prepare_step`] prepared, which a caller may
    /// time.
    pub fn step(&mut self) {
        self.host_step();
        self.step += 1;
    }

    /// What the last step left, with the rounds fired and ended in it.
    pub fn sample(&mut self) -> GuardSample {
        let guards = self
            .guards
            .iter()
            .map(|&id| {
                let tank = self.state.tank_snapshot(id)?;
                let guard = self.state.tank_guard(id)?;
                let position = tank.assembly.chassis.position;
                Some(GuardTrack {
                    health: tank.health,
                    position: [position.x, position.y],
                    angle: tank.assembly.chassis.angle,
                    supported: tank.support.is_some(),
                    arc: self.arc_of(position),
                    target: guard.target,
                    hold: guard.hold,
                    elevation: guard.elevation,
                    power: guard.power,
                    lead: guard.lead,
                    confident: guard.confident,
                    pending: guard.pending,
                    last: guard.last,
                    fired: guard.fired,
                    learned: guard.learned,
                    plans: guard.plans,
                    drive: guard.drive,
                    halt: guard.halt,
                    from_post: guard.from_post,
                    travel: guard.travel,
                    moves: guard.moves,
                })
            })
            .collect();
        let track = |guard: Option<usize>, shot: &TankShot| {
            let (position, velocity) = match &shot.end {
                Some(end) => (end.position, shot.flight.velocity),
                None => (shot.launch.position, shot.launch.velocity),
            };
            ShotTrack {
                shot: shot.id,
                guard,
                target: shot.target,
                position: [position.x, position.y],
                velocity: [velocity.x, velocity.y],
                end: shot.end.clone(),
            }
        };
        let mut fired = Vec::new();
        let mut newest = self.newest;
        let tanks = self.guards.iter().enumerate();
        let tanks = tanks.map(|(n, &id)| (Some(n), id));
        let tanks = tanks.chain(self.others.iter().map(|&id| (None, id)));
        for (guard, id) in tanks {
            let shots = self.state.tank_shots(id);
            for shot in shots.filter(|shot| Some(shot.id) > self.newest) {
                fired.push(track(guard, shot));
                newest = newest.max(Some(shot.id));
            }
        }
        self.newest = newest;
        let ended = self.state.tank_shots_ended.iter();
        let ended = ended
            .map(|shot| {
                let guard = self.guards.iter().position(|&id| id == shot.tank);
                track(guard, shot)
            })
            .collect();
        let work = self.state.tank_work();
        let world = self.state.terrain_diagnostics().motion_hash;
        GuardSample {
            step: self.step,
            guards,
            fired,
            ended,
            ships: self
                .state
                .ships
                .iter()
                .map(|ship| [ship.position.x, ship.position.y, ship.life])
                .collect(),
            others: self
                .others
                .iter()
                .map(|&id| Some(self.state.tank_snapshot(id)?.health))
                .collect(),
            spacelings: self
                .pilots
                .iter()
                .filter_map(|pilot| pilot.snapshot(&self.state.physics))
                .map(|pilot| [pilot.motion.position.x, pilot.motion.position.y])
                .collect(),
            rovers: self
                .state
                .rovers
                .iter()
                .map(|rover| (rover.id, rover.life))
                .collect(),
            guard_plans: work.guard_plans,
            sight_casts: work.sight_casts,
            craters: self.state.terrain_cannon_hits(),
            world,
        }
    }

    /// Named checks of what `trace`, the scene's samples from its first step,
    /// shows. Every one holds of a scene that behaves as its case tells.
    pub fn assertions(&self, trace: &[GuardSample]) -> BTreeMap<&'static str, bool> {
        let mut checks = Self::guard_checks(trace);
        let fired: Vec<(usize, &ShotTrack)> = trace
            .iter()
            .flat_map(|sample| sample.fired.iter().map(move |shot| (sample.step, shot)))
            .collect();
        let ended: Vec<(usize, &ShotTrack)> = trace
            .iter()
            .flat_map(|sample| sample.ended.iter().map(move |shot| (sample.step, shot)))
            .collect();
        // No guard's round harms the guard's own tank or another friendly guard.
        // A round from a blocked barrel starts short of the muzzle, where its
        // blast reaches the tank, so a scene in which a guard fires one fails
        // this as well.
        let spared = ended.iter().all(|(_, shot)| {
            let own = shot.guard.map(|n| ShotBody::Tank(self.guards[n]));
            own.is_none_or(|own| !shot.harmed(own))
        });
        checks.insert("spares_itself", spared);
        let friends_spared = ended.iter().all(|(_, shot)| {
            self.guards
                .iter()
                .all(|&guard| !shot.harmed(ShotBody::Tank(guard)))
        });
        checks.insert("spares_friends", friends_spared);
        // What the first guard did, step by step.
        let seen: Vec<(usize, GuardTrack)> = trace
            .iter()
            .filter_map(|sample| Some((sample.step, sample.guards[0].clone()?)))
            .collect();
        let targeted = |body| seen.iter().any(|(_, g)| g.target == Some(body));
        // The rounds that guards fired ahead of their targets.
        let led: Vec<TankShotId> = trace
            .iter()
            .flat_map(|sample| {
                sample.fired.iter().filter(|shot| {
                    let guard = shot.guard.and_then(|n| sample.guards[n].as_ref());
                    guard.is_some_and(|guard| guard.lead > 0.0)
                })
            })
            .map(|shot| shot.shot)
            .collect();
        let struck = |body| ended.iter().any(|(_, shot)| shot.harmed(body));
        let other = |n: usize| ShotBody::Tank(self.others[n]);
        match self.case {
            GuardCase::Spaceling => {
                let body = ShotBody::Spaceling(0);
                checks.insert("acquired", targeted(body));
                // The passive spaceling takes no harm, so the round that
                // strikes it tells.
                let struck = ended.iter().any(|(_, shot)| shot.burst_on(body));
                checks.insert("struck", struck);
            }
            GuardCase::Tank => {
                let body = other(0);
                checks.insert("acquired", targeted(body));
                // The lesson the guard takes from `shot` once it has ended.
                let lesson = |shot: TankShotId| {
                    let flying = |g: &GuardTrack| g.pending == Some(shot);
                    let mut since = seen.iter().skip_while(|(_, g)| !flying(g));
                    since.find(|(_, g)| !flying(g)).and_then(|(_, g)| g.last)
                };
                let short = Some(GuardLesson::Learned(Outcome::Short));
                let first = fired.first();
                let fell_short = first.is_some_and(|(_, first)| lesson(first.shot) == short);
                checks.insert("first_short", fell_short);
                // A round fired with more power strikes the tank before it
                // moves, and so does the first round fired after it moves: the
                // guard keeps the power it found. What a round burst on tells,
                // not the guard's lesson: the blast of a round that falls short
                // can shove the tank, the guard reads a round whose target
                // moved while it flew as stale, and one that strikes the tank
                // wide of its aim as short.
                let strikes = |shot: TankShotId| {
                    let ended = ended.iter().find(|(_, ended)| ended.shot == shot);
                    ended.is_some_and(|(_, ended)| ended.burst_on(body))
                };
                let power = |step: usize| {
                    let at = seen.iter().find(|&&(at, _)| at == step);
                    at.map(|(_, g)| g.power)
                };
                let first_power = first.and_then(|&(step, _)| power(step));
                let found = fired.iter().any(|&(step, shot)| {
                    step <= MOVE_OFF_STEP && power(step) > first_power && strikes(shot.shot)
                });
                checks.insert("calibrated", found);
                let after = fired.iter().find(|&&(step, _)| step > MOVE_OFF_STEP);
                let kept = after.is_some_and(|(_, after)| strikes(after.shot));
                checks.insert("calibration_kept", kept);
            }
            GuardCase::Rover => {
                let rover = |body| matches!(body, Some(ShotBody::Rover(_)));
                let attacked = fired.iter().any(|(_, shot)| rover(shot.target));
                checks.insert("acquired", seen.iter().any(|(_, g)| rover(g.target)));
                checks.insert("attacked", attacked);
            }
            GuardCase::Ship => {
                let body = ShotBody::Ship(0);
                checks.insert("acquired", targeted(body));
                checks.insert("struck", struck(body));
            }
            GuardCase::Pass => {
                let body = ShotBody::Ship(1);
                checks.insert("acquired", targeted(body));
                let attempts = fired.iter().filter(|(_, s)| s.target == Some(body));
                checks.insert("attempts", attempts.count() >= 3);
                let strikes = ended
                    .iter()
                    .any(|(_, s)| led.contains(&s.shot) && s.harmed(body));
                checks.insert("struck_ahead", strikes);
                let gone = seen.last().is_some_and(|(_, g)| g.target.is_none());
                checks.insert("quiet_once_gone", gone);
            }
            GuardCase::Choice => {
                let (covered, friend, open) = (other(0), other(1), other(2));
                let first = fired.first().map(|(_, shot)| shot.target);
                checks.insert("open_first", first == Some(Some(open)));
                let held = seen.iter().any(|(_, g)| {
                    g.target == Some(covered) && g.hold == Some(GuardHold::FriendNear)
                });
                checks.insert("held_for_friend", held);
                let spared = !targeted(friend) && !struck(friend);
                checks.insert("friend_spared", spared);
                let before = fired
                    .iter()
                    .all(|&(step, shot)| step > FRIEND_GOES_STEP || shot.target != Some(covered));
                checks.insert("none_while_covered", before);
                checks.insert("struck_once_clear", struck(covered));
            }
            GuardCase::Occlusion => {
                let body = other(0);
                let last = GOES_BACK_STEP + GUARD_PLAN_TICKS as usize;
                let in_sight = |step: usize| step > COMES_OUT_STEP && step <= last;
                let hidden = fired.iter().all(|&(step, _)| in_sight(step));
                checks.insert("none_while_hidden", hidden);
                checks.insert("struck", struck(body));
                // The guard keeps its target for a while after it goes back, as
                // long as it may retain a target it doesn't see.
                let retained = GOES_BACK_STEP + RETAIN_TICKS as usize;
                let held = seen.iter().any(|(step, g)| {
                    (last + 1..=retained).contains(step) && g.target == Some(body)
                });
                checks.insert("retained", held);
                let dropped = seen
                    .iter()
                    .filter(|&&(step, _)| step > retained + GUARD_PLAN_TICKS as usize)
                    .all(|(_, g)| g.target.is_none());
                checks.insert("dropped", dropped);
            }
            GuardCase::Pursuit => {
                let body = other(0);
                let moved = seen.iter().any(|(_, g)| g.drive.is_some());
                checks.insert("moved", moved);
                let arrived = seen.iter().any(|(_, g)| g.halt == Some(GuardHalt::Arrived));
                checks.insert("arrived", arrived);
                checks.insert("struck", struck(body));
            }
            GuardCase::Gap => {
                let moved = seen.iter().any(|(_, g)| g.drive.is_some());
                checks.insert("moved", moved);
                let refused = seen
                    .last()
                    .is_some_and(|(_, g)| g.halt == Some(GuardHalt::Route));
                checks.insert("refused_the_gap", refused);
                let near = GAP.0 - GAP.1 as f32;
                let back = seen.iter().all(|(_, g)| g.arc < near);
                checks.insert("stayed_back", back);
                let standing = seen.last().is_some_and(|(_, g)| g.supported);
                checks.insert("stood", standing);
            }
            GuardCase::Harry => {
                let mut targets: Vec<ShotBody> =
                    seen.iter().filter_map(|(_, g)| g.target).collect();
                targets.dedup();
                checks.insert("retargeted", targets.len() >= 3);
                checks.insert("moved", seen.iter().any(|(_, g)| g.moves >= 3));
                let limited = seen
                    .iter()
                    .find(|(_, g)| matches!(g.halt, Some(GuardHalt::Leash | GuardHalt::Exhausted)));
                checks.insert("stopped_by_a_limit", limited.is_some());
                // It settles to fire again once it may drive no more.
                let again =
                    limited.is_some_and(|&(since, _)| fired.iter().any(|&(step, _)| step > since));
                checks.insert("fires_once_stopped", again);
                checks.insert("struck", struck(other(0)) || struck(other(1)));
            }
            GuardCase::Crowd => {
                checks.insert("fired_ahead", !led.is_empty());
                checks.insert("fought", fired.len() >= 18);
                let full = trace
                    .iter()
                    .any(|sample| sample.guard_plans == GUARD_PLANS_PER_STEP);
                checks.insert("budget_used", full);
            }
        }
        checks
    }

    /// The checks that every scene's guards pass.
    fn guard_checks(trace: &[GuardSample]) -> BTreeMap<&'static str, bool> {
        let within = |sample: &GuardSample| {
            sample.guard_plans <= GUARD_PLANS_PER_STEP
                && sample.sight_casts <= sample.guard_plans * MAX_OPPONENTS
        };
        let guards = trace.first().map_or(0, |sample| sample.guards.len());
        let of = |n: usize| {
            trace
                .iter()
                .filter_map(move |sample| sample.guards[n].as_ref())
        };
        // Each guard plans once in every run of GUARD_PLAN_TICKS steps.
        let on_time = (0..guards).all(|n| {
            let plans: Vec<u32> = of(n).map(|guard| guard.plans).collect();
            plans
                .windows(GUARD_PLAN_TICKS as usize + 1)
                .all(|run| run[run.len() - 1] == run[0] + 1)
        });
        let one_round = (0..guards).all(|n| {
            let mut flying = 0i64;
            trace.iter().all(|sample| {
                let fired = sample.fired.iter().filter(|shot| shot.guard == Some(n));
                flying += fired.count() as i64;
                let ended = sample.ended.iter().filter(|shot| shot.guard == Some(n));
                flying -= ended.count() as i64;
                flying <= 1
            })
        });
        let only_guards = trace
            .iter()
            .all(|sample| sample.fired.iter().all(|shot| shot.guard.is_some()));
        let standing = trace.iter().all(|sample| {
            sample.fired.iter().all(|shot| {
                let guard = shot.guard.and_then(|n| sample.guards[n].as_ref());
                guard.is_none_or(|guard| guard.drive.is_none())
            })
        });
        // A guard that has driven settles before it fires again.
        let settled = (0..guards).all(|n| {
            let mut drove = None;
            trace.iter().all(|sample| {
                let guard = sample.guards[n].as_ref();
                if guard.is_some_and(|guard| guard.drive.is_some()) {
                    drove = Some(sample.step);
                }
                let fired = sample.fired.iter().any(|shot| shot.guard == Some(n));
                let still = STILL_TICKS as usize;
                !fired || drove.is_none_or(|drove| sample.step >= drove + still)
            })
        });
        // A guard drives on only within its limits. Once stopped, its tank may
        // still slide or be knocked past them.
        let bounded = (0..guards).all(|n| {
            of(n).all(|guard| {
                let within = guard
                    .drive
                    .is_none_or(|way| guard.from_post * way < LEASH && guard.travel < TRAVEL);
                within && guard.moves <= MOVES
            })
        });
        // No move lasts longer than its deadline.
        let timely = (0..guards).all(|n| {
            let mut driving = (0, 0);
            of(n).all(|guard| {
                if guard.drive.is_none() {
                    return true;
                }
                if driving.0 != guard.moves {
                    driving = (guard.moves, 0);
                }
                driving.1 += 1;
                driving.1 <= MOVE_TICKS
            })
        });
        let alive = trace
            .iter()
            .all(|sample| sample.guards.iter().all(Option::is_some));
        BTreeMap::from([
            ("within_budget", trace.iter().all(within)),
            ("plans_on_time", on_time),
            ("one_round_in_flight", one_round),
            ("only_guards_fire", only_guards),
            ("fires_standing", standing),
            ("settles_after_driving", settled),
            ("moves_bounded", bounded),
            ("moves_end_in_time", timely),
            ("guards_live", alive),
        ])
    }

    /// The scene's case.
    pub fn case(&self) -> GuardCase {
        self.case
    }
}

#[cfg(test)]
#[path = "guard_fixture_tests.rs"]
mod tests;
