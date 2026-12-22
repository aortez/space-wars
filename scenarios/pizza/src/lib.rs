//! Deterministic Rust port of the allan.pizza ball simulation.
//!
//! Rapier owns rigid-body motion and contacts. The shared engine gravity
//! solver supplies either exact O(n²) gravity or deterministic Barnes-Hut
//! gravity, making this scenario both an interactive toy and a scale lab.

mod capacity;
pub mod capacity_lab;
#[cfg(test)]
mod capacity_tests;
#[cfg(test)]
mod event_tests;
mod events;
mod field;
pub mod profile;

pub use events::{
    DIRECTIONAL_GRAVITY_TICKS, FIXED_HZ, MAX_EVENT_GAP_TICKS, MIN_EVENT_GAP_TICKS,
    PIZZA_ACTION_HAND, PIZZA_ACTION_TRIGGER_EVENT, PIZZA_ACTION_VERSION, PIZZA_OBSERVATION_VERSION,
    PizzaAction, PizzaEventDirection, PizzaEventKind, PizzaEventState, PizzaEventTrigger,
    PizzaHandAction, PizzaObservation,
};

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use engine_common::{
    Action, Camera2, Observation, PointerAction, PointerPhase, RenderCircle, RenderColor,
    RenderFrame, RenderLine, RenderPoint, RenderPrimitive, RenderText, Scenario, StepResult,
    Stroke, TextAnchor, TickModel,
};
use engine_core::{Color, Vec2};
use engine_gravity::{
    GravityBackend, GravityConfig, GravityId, GravityParticipant, GravitySolver,
    GravitySourceShape, GravityStepMetrics,
};
use engine_material::WOOD;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsStepMetrics, PhysicsWorld, PhysicsWorldConfig,
};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

pub const MAX_BALLS: usize = engine_common::MAX_PIZZA_LIVE_BALLS as usize;
pub const DEFAULT_LIVE_BALL_LIMIT: usize = engine_common::DEFAULT_PIZZA_LIVE_BALL_LIMIT as usize;
pub use capacity::{PizzaBirthCounts, PizzaPopulation};
pub const MAX_BENCHMARK_BALLS: usize = 10_000;
pub const DEFAULT_BENCHMARK_BALLS: usize = 300;
pub const MIN_SPAWN_RATE: f32 = 0.01;
pub const MAX_SPAWN_RATE: f32 = 0.99;

/// The playfield's longest side, m. The directional event pulls the ground's
/// 18 m/s², 0.3 of it a second².
const FIELD: f32 = 60.0;
/// The world's gravitational constant, m³/(t·s²): Spacewars' pull per 60 Hz
/// tick, `engine_core::constants::GRAVITY`, over a second.
const GRAVITATIONAL_CONSTANT: f32 = 60.0 * engine_core::constants::GRAVITY;
/// The balls' pull on each other in one update: the constant times the
/// physics' step, `G·dt`.
const GRAVITY: f32 = GRAVITATIONAL_CONSTANT * WORLD_TIME_SCALE / FIXED_HZ as f32;
/// How hard every ball pulls at its surface, m/s², whatever its size. Pizza's
/// balls have always pulled 1/30 of the playfield's longest side a second² of
/// physics time.
const SURFACE_PULL: f32 = FIELD / 30.0;
/// How deep each ball's disc of wood is, m, about 3.54. At this depth the
/// world's constant gives every ball `SURFACE_PULL` at its surface, and a
/// ball's mass goes with the square of its radius as it always has, so the
/// depth keeps Pizza's play as it was.
///
/// Wooden spheres are the alternative. Their mass goes with the cube of the
/// radius, and they change the play. At 16:9 with seed 7, 3 s into ordinary
/// play, they had left 40 balls rather than 127. Over seeds 1 to 20, a median
/// of 2,048 balls had exploded by 10 s rather than 902, and 37,882 by 60 s
/// rather than 26,722. The capacity lab's mixed fixture exploded 1,368 times
/// rather than 3,924.
const BALL_DEPTH: f32 =
    SURFACE_PULL / (GRAVITATIONAL_CONSTANT * WOOD.density * std::f32::consts::PI);
const GRAVITY_SOFTENING: f32 = 0.000_06;
const WALL_ELASTICITY: f32 = 0.9;
const WALL_FUDGE: f32 = 0.000_6;
const COLLISION_ELASTICITY: f32 = 0.9;
const DAMAGE_SCALAR: f32 = 0.01;
const MIN_BALL_RADIUS: f32 = 0.12;
const MIN_FRAGMENT_RADIUS: f32 = 0.012;
const MAX_RANDOM_BALL_RADIUS: f32 = 4.8;
const MIN_RANDOM_BALL_RADIUS: f32 = 0.6;
const EXPLOSION_DIVISIONS: usize = 2;
const EXPLOSION_VELOCITY_FACTOR: f32 = 0.1;
const EXPLOSION_SIZE_FACTOR: f32 = 1.5;
const EXPLOSION_PARENT_VELOCITY_FACTOR: f32 = 0.5;
/// The hand's pull on a held ball, m²/s. The ball heads for the pointer at this
/// over its radius squared, times the pointer's distance up to one radius.
const CURSOR_PULL: f32 = 180.0;
const CURSOR_SMOOTHING: f32 = 0.80;
/// Speed of a joystick/D-pad hand cursor across the playfield, m/s.
const CONTROLLER_HAND_SPEED: f32 = FIELD * 0.65;
const WORLD_TIME_SCALE: f32 = 0.9;
const CURSOR_TIME_SCALE: f32 = 3.0;
const BALL_LAYER: i32 = 0;
const HAND_LAYER: i32 = 5;
const BENCHMARK_LABEL_LAYER: i32 = 10;
pub const MAX_HANDS: usize = 10;
const BENCHMARK_CHURN_INTERVAL_TICKS: u64 = 120;
const BENCHMARK_CHURN_NUMERATOR: usize = 3;
const BENCHMARK_CHURN_DENOMINATOR: usize = 4;
const WALL_ENTITY: PhysicsId = PhysicsId::new(0);
const WALL_BODY: BodyId = BodyId::new(WALL_ENTITY, BodyRole::new(1));
const WALL_COLLIDER_ROLE: ColliderRole = ColliderRole::new(1);
const BALL_BODY_ROLE: BodyRole = BodyRole::new(2);
const BALL_COLLIDER_ROLE: ColliderRole = ColliderRole::new(2);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PizzaPhysicsBackend {
    Classic,
    #[default]
    Rapier,
}

impl PizzaPhysicsBackend {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Rapier => "rapier",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PizzaGravityModel {
    Exact,
    Full,
    #[default]
    Fast,
}

impl PizzaGravityModel {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Full => "barnes-hut-full",
            Self::Fast => "barnes-hut-fast",
        }
    }

    const fn backend(self) -> GravityBackend {
        match self {
            Self::Exact => GravityBackend::Exact,
            Self::Full => GravityBackend::BarnesHut { theta: 0.5 },
            Self::Fast => GravityBackend::BarnesHut { theta: 0.7 },
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PizzaBenchmarkWorkload {
    Sparse,
    #[default]
    Dense,
    Churn,
}

impl PizzaBenchmarkWorkload {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sparse => "sparse",
            Self::Dense => "dense",
            Self::Churn => "churn",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PizzaBenchmarkConfig {
    pub backend: PizzaPhysicsBackend,
    pub gravity: PizzaGravityModel,
    pub workload: PizzaBenchmarkWorkload,
    pub ball_count: usize,
}

impl PizzaBenchmarkConfig {
    pub fn normalized(self) -> Self {
        Self {
            ball_count: self.ball_count.min(MAX_BENCHMARK_BALLS),
            ..self
        }
    }
}

impl Default for PizzaBenchmarkConfig {
    fn default() -> Self {
        Self {
            backend: PizzaPhysicsBackend::Rapier,
            gravity: PizzaGravityModel::Fast,
            workload: PizzaBenchmarkWorkload::Dense,
            ball_count: DEFAULT_BENCHMARK_BALLS,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PizzaStepMetrics {
    pub total_time: Duration,
    pub spawning_time: Duration,
    pub damage_time: Duration,
    pub workload_time: Duration,
    pub lifecycle_time: Duration,
    pub gravity_time: Duration,
    pub collision_time: Duration,
    pub physics_time: Duration,
    /// Complete canonical step, including contact collection and metrics.
    pub physics_total_time: Duration,
    pub snapshot_time: Duration,
    pub added: usize,
    pub removed: usize,
    pub gravity: GravityStepMetrics,
    pub rapier: PhysicsStepMetrics,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PizzaBenchmarkCounts {
    pub balls: usize,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub candidate_pairs: usize,
    pub contact_pairs: usize,
    pub contacts: usize,
    pub added: usize,
    pub removed: usize,
}

pub struct PizzaScenario;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PizzaBounds {
    pub width: f32,
    pub height: f32,
}

impl PizzaBounds {
    pub fn from_aspect_ratio(aspect_ratio: f32) -> Self {
        let aspect_ratio = if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            aspect_ratio
        } else {
            16.0 / 9.0
        };
        if aspect_ratio >= 1.0 {
            Self {
                width: FIELD,
                height: FIELD / aspect_ratio,
            }
        } else {
            Self {
                width: FIELD * aspect_ratio,
                height: FIELD,
            }
        }
    }

    fn center(self) -> Vec2 {
        Vec2::new(self.width * 0.5, self.height * 0.5)
    }
}

impl Default for PizzaBounds {
    fn default() -> Self {
        Self::from_aspect_ratio(16.0 / 9.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PizzaConfig {
    pub live_ball_limit: usize,
    pub desired_ball_count: usize,
    pub ball_spawn_rate: f32,
    pub bounds: PizzaBounds,
    pub gravity: PizzaGravityModel,
    /// Applied when the run is created. Manual requests remain available when off.
    pub automatic_events: bool,
    pub benchmark: Option<PizzaBenchmarkConfig>,
}

impl PizzaConfig {
    pub fn normalized(&self) -> Self {
        let benchmark = self.benchmark.map(PizzaBenchmarkConfig::normalized);
        let live_ball_limit = self.live_ball_limit.clamp(1, MAX_BALLS);
        let maximum_balls = if benchmark.is_some() {
            MAX_BENCHMARK_BALLS
        } else {
            live_ball_limit
        };
        Self {
            live_ball_limit,
            desired_ball_count: benchmark
                .map(|benchmark| benchmark.ball_count)
                .unwrap_or(self.desired_ball_count)
                .min(maximum_balls),
            ball_spawn_rate: if self.ball_spawn_rate.is_finite() {
                self.ball_spawn_rate.clamp(MIN_SPAWN_RATE, MAX_SPAWN_RATE)
            } else {
                0.10
            },
            bounds: PizzaBounds::from_aspect_ratio(self.bounds.width / self.bounds.height),
            gravity: benchmark
                .map(|benchmark| benchmark.gravity)
                .unwrap_or(self.gravity),
            automatic_events: self.automatic_events && benchmark.is_none(),
            benchmark,
        }
    }

    pub fn benchmark(benchmark: PizzaBenchmarkConfig, bounds: PizzaBounds) -> Self {
        let benchmark = benchmark.normalized();
        Self {
            live_ball_limit: DEFAULT_LIVE_BALL_LIMIT,
            desired_ball_count: benchmark.ball_count,
            ball_spawn_rate: MAX_SPAWN_RATE,
            bounds,
            gravity: benchmark.gravity,
            automatic_events: false,
            benchmark: Some(benchmark),
        }
    }
}

impl Default for PizzaConfig {
    fn default() -> Self {
        Self {
            live_ball_limit: DEFAULT_LIVE_BALL_LIMIT,
            desired_ball_count: 24,
            ball_spawn_rate: 0.10,
            bounds: PizzaBounds::default(),
            gravity: PizzaGravityModel::Fast,
            automatic_events: true,
            benchmark: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallState {
    /// Diagnostic ancestry only; never consulted by physics or damage.
    pub fragment_generation: u8,
    pub id: u64,
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub color: Color,
    pub hp: f32,
    pub moving: bool,
    pub invincible: bool,
}

impl BallState {
    fn new(id: u64, position: Vec2, radius: f32, color: Color) -> Self {
        Self {
            fragment_generation: 0,
            id,
            position,
            velocity: Vec2::ZERO,
            radius,
            color,
            hp: radius,
            moving: true,
            invincible: false,
        }
    }

    /// A ball is a disc of wood `BALL_DEPTH` deep, t.
    fn mass(self) -> f32 {
        WOOD.density * BALL_DEPTH * std::f32::consts::PI * self.radius * self.radius
    }
}

/// State of one player's hand in the Pizza sandbox.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PizzaHandState {
    pub hand: u8,
    pub position: Vec2,
    pub cursor_velocity: Vec2,
    pub held_ball_id: Option<u64>,
    pub move_input: Vec2,
    pub grab_held: bool,
    pub visible_cursor: bool,
}

impl PizzaHandState {
    fn new(hand: u8, position: Vec2, visible_cursor: bool) -> Self {
        Self {
            hand,
            position,
            cursor_velocity: Vec2::ZERO,
            held_ball_id: None,
            move_input: Vec2::ZERO,
            grab_held: false,
            visible_cursor,
        }
    }
}

pub struct PizzaState {
    pub config: PizzaConfig,
    pub balls: Vec<BallState>,
    pub tick: u64,
    /// Primary (hand 0) mirrors kept for backward compatibility with single-pointer callers.
    pub held_ball_id: Option<u64>,
    pub pointer_position: Vec2,
    pub cursor_velocity: Vec2,
    /// All active player hands indexed by stable hand ID (0 = local pointer, 1.. = controllers/remote).
    pub hands: BTreeMap<u8, PizzaHandState>,
    bounds_locked: bool,
    pub last_step_metrics: PizzaStepMetrics,
    birth_counts: PizzaBirthCounts,
    // Normal gameplay only: contact damage needs ID lookup, benchmarks do not.
    ball_indices: Option<HashMap<u64, usize>>,
    seed: u64,
    next_ball_id: u64,
    rng: StdRng,
    events: events::Events,
    physics: Option<PhysicsWorld>,
    gravity_solver: GravitySolver,
    gravity_participants: Vec<GravityParticipant>,
}

impl PizzaState {
    pub fn event_state(&self) -> PizzaEventState {
        self.events.state()
    }

    pub fn set_bounds_locked(&mut self, locked: bool) {
        self.bounds_locked = locked;
    }

    pub fn bounds_locked(&self) -> bool {
        self.bounds_locked
    }

    pub fn active_hand_count(&self) -> usize {
        self.hands.len()
    }

    pub fn is_ball_held(&self, id: u64) -> bool {
        self.hands
            .values()
            .any(|hand| hand.held_ball_id == Some(id))
    }

    pub fn hand_holding_ball(&self, id: u64) -> Option<u8> {
        self.hands
            .values()
            .find(|hand| hand.held_ball_id == Some(id))
            .map(|hand| hand.hand)
    }

    pub fn set_aspect_ratio(&mut self, aspect_ratio: f32) {
        // Benchmark walls, fixtures, and shared-sandbox sessions keep a fixed
        // world shape so resizing one screen cannot reshape another's sandbox.
        if self.config.benchmark.is_some() || self.bounds_locked {
            return;
        }
        let bounds = PizzaBounds::from_aspect_ratio(aspect_ratio);
        // The host refreshes the viewport every UI tick. Rebuilding an unchanged
        // world discards solver/contact history and makes physics depend on how
        // fixed updates happened to be grouped into rendered frames.
        if self.config.bounds == bounds {
            return;
        }
        self.config.bounds = bounds;
        for ball in &mut self.balls {
            contain_ball(ball, self.config.bounds);
        }
        for hand in self.hands.values_mut() {
            hand.position = clamp_hand_position(hand.position, self.config.bounds);
        }
        self.sync_primary_hand_fields();
        self.rebuild_physics();
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    fn allocate_ball(&mut self, position: Vec2, radius: f32, color: Color) -> BallState {
        let id = self.next_ball_id;
        self.next_ball_id += 1;
        BallState::new(id, position, radius, color)
    }

    fn random_ball(&mut self) -> BallState {
        let bounds = self.config.bounds;
        let max_radius = MAX_RANDOM_BALL_RADIUS
            .min(bounds.width * 0.5)
            .min(bounds.height * 0.5);
        let min_radius = MIN_RANDOM_BALL_RADIUS.min(max_radius);
        let radius = self.rng.random_range(min_radius..=max_radius);
        let x = random_position_component(&mut self.rng, radius, bounds.width);
        let y = random_position_component(&mut self.rng, radius, bounds.height);
        let color = random_color(&mut self.rng);
        self.allocate_ball(Vec2::new(x, y), radius, color)
    }

    fn initialize_benchmark(&mut self) {
        let Some(benchmark) = self.config.benchmark else {
            return;
        };

        self.balls.reserve(benchmark.ball_count);
        for _ in 0..benchmark.ball_count {
            let ball = self.random_benchmark_ball(benchmark);
            self.insert_benchmark_ball(ball);
        }
    }

    fn random_benchmark_ball(&mut self, benchmark: PizzaBenchmarkConfig) -> BallState {
        let bounds = self.config.bounds;
        let count = benchmark.ball_count.max(1) as f32;
        let ideal_radius = ((bounds.width * bounds.height) / (std::f32::consts::PI * count)).sqrt();
        let radius_factor = match benchmark.workload {
            PizzaBenchmarkWorkload::Sparse => 0.22,
            PizzaBenchmarkWorkload::Dense | PizzaBenchmarkWorkload::Churn => 0.72,
        };
        let radius = (ideal_radius * radius_factor * self.rng.random_range(0.55..=1.45))
            .clamp(MIN_FRAGMENT_RADIUS, bounds.width.min(bounds.height) * 0.1);
        let (minimum_x, maximum_x, minimum_y, maximum_y) = match benchmark.workload {
            PizzaBenchmarkWorkload::Sparse => (
                radius,
                (bounds.width - radius).max(radius),
                radius,
                (bounds.height - radius).max(radius),
            ),
            PizzaBenchmarkWorkload::Dense | PizzaBenchmarkWorkload::Churn => (
                bounds.width * 0.12 + radius,
                (bounds.width * 0.88 - radius).max(bounds.width * 0.12 + radius),
                bounds.height * 0.34 + radius,
                (bounds.height * 0.94 - radius).max(bounds.height * 0.34 + radius),
            ),
        };
        let position = Vec2::new(
            self.rng.random_range(minimum_x..=maximum_x),
            self.rng.random_range(minimum_y..=maximum_y),
        );
        let angle = self.rng.random::<f32>() * std::f32::consts::TAU;
        let speed = match benchmark.workload {
            PizzaBenchmarkWorkload::Sparse => self.rng.random_range(1.2..=6.0),
            PizzaBenchmarkWorkload::Dense | PizzaBenchmarkWorkload::Churn => {
                self.rng.random_range(0.0..=2.1)
            }
        };
        let color = random_color(&mut self.rng);
        let mut ball = self.allocate_ball(position, radius, color);
        ball.velocity = Vec2::new(libm::cosf(angle), libm::sinf(angle)) * speed;
        // Controlled benchmark churn owns lifecycle. Collision damage must not
        // make Classic and Rapier receive different population schedules.
        ball.hp = f32::INFINITY;
        ball
    }

    fn insert_benchmark_ball(&mut self, ball: BallState) {
        self.push_ball(ball);
    }

    fn advance_benchmark_churn(&mut self) -> PizzaStepMetrics {
        let Some(benchmark) = self.config.benchmark else {
            return PizzaStepMetrics::default();
        };
        if benchmark.workload != PizzaBenchmarkWorkload::Churn
            || self.tick == 0
            || !self.tick.is_multiple_of(BENCHMARK_CHURN_INTERVAL_TICKS)
            || self.balls.is_empty()
        {
            return PizzaStepMetrics::default();
        }

        let started = Instant::now();
        let removed =
            (self.balls.len() * BENCHMARK_CHURN_NUMERATOR / BENCHMARK_CHURN_DENOMINATOR).max(1);
        for _ in 0..removed {
            let index = self.rng.random_range(0..self.balls.len());
            self.swap_remove_ball(index);
        }
        for _ in 0..removed {
            let ball = self.random_benchmark_ball(benchmark);
            self.insert_benchmark_ball(ball);
        }

        PizzaStepMetrics {
            lifecycle_time: started.elapsed(),
            added: removed,
            removed,
            ..PizzaStepMetrics::default()
        }
    }

    fn sync_from_rapier(&mut self) {
        let Some(physics) = &self.physics else {
            return;
        };
        let mut motions = physics
            .motions()
            .filter(|record| record.id.role == BALL_BODY_ROLE);
        for ball in &mut self.balls {
            let motion = motions
                .next()
                .expect("Pizza metadata and physics bodies stay aligned");
            assert_eq!(ball.id, motion.id.entity.value());
            ball.position = motion.motion.position;
            ball.velocity = motion.motion.linear_velocity;
        }
        assert!(motions.next().is_none());
    }

    pub fn benchmark_config(&self) -> Option<PizzaBenchmarkConfig> {
        self.config.benchmark
    }

    pub fn benchmark_counts(&self) -> PizzaBenchmarkCounts {
        if self.config.benchmark.is_none() {
            return PizzaBenchmarkCounts::default();
        }
        let rapier = self.last_step_metrics.rapier;
        PizzaBenchmarkCounts {
            balls: self.balls.len(),
            active_bodies: if self.physics.is_some() {
                rapier.active_bodies
            } else {
                self.balls.len()
            },
            sleeping_bodies: rapier.sleeping_bodies,
            candidate_pairs: rapier.candidate_pairs,
            contact_pairs: rapier.contact_pairs,
            contacts: rapier.contacts,
            added: self.last_step_metrics.added,
            removed: self.last_step_metrics.removed,
        }
    }

    fn uses_rapier(&self) -> bool {
        self.config
            .benchmark
            .is_none_or(|benchmark| benchmark.backend == PizzaPhysicsBackend::Rapier)
    }

    fn rebuild_physics(&mut self) {
        if !self.uses_rapier() {
            self.physics = None;
            return;
        }
        let mut physics = create_physics_world(&self.config);
        for ball in &self.balls {
            assert!(insert_physics_ball(
                &mut physics,
                *ball,
                self.is_ball_held(ball.id),
                self.config.benchmark.is_none(),
            ));
        }
        self.physics = Some(physics);
    }

    fn push_ball(&mut self, ball: BallState) {
        let held = self.is_ball_held(ball.id);
        if let Some(physics) = &mut self.physics {
            assert!(
                insert_physics_ball(physics, ball, held, self.config.benchmark.is_none()),
                "Pizza generated an invalid or duplicate physics ball"
            );
        }
        if let Some(indices) = &mut self.ball_indices {
            assert!(indices.insert(ball.id, self.balls.len()).is_none());
        }
        self.balls.push(ball);
    }

    fn swap_remove_ball(&mut self, index: usize) -> Option<BallState> {
        if index >= self.balls.len() {
            return None;
        }
        let id = self.balls[index].id;
        if let Some(physics) = &mut self.physics {
            assert!(
                physics.remove_entity(PhysicsId::new(id)),
                "Pizza metadata and physics lifecycle stay aligned"
            );
        }
        let removed = self.balls.swap_remove(index);
        if let Some(indices) = &mut self.ball_indices {
            assert_eq!(indices.remove(&id), Some(index));
            if let Some(moved) = self.balls.get(index) {
                indices.insert(moved.id, index);
            }
        }
        Some(removed)
    }

    fn advance_spawner(&mut self) {
        if self.balls.len() >= self.config.desired_ball_count
            || self.balls.len() >= self.config.live_ball_limit
            || self.rng.random::<f32>() >= self.config.ball_spawn_rate
        {
            return;
        }
        let ball = self.random_ball();
        self.push_ball(ball);
        self.birth_counts.spawned += 1;
    }

    fn sync_primary_hand_fields(&mut self) {
        if let Some(primary) = self.hands.get(&0) {
            self.held_ball_id = primary.held_ball_id;
            self.pointer_position = primary.position;
            self.cursor_velocity = primary.cursor_velocity;
        } else {
            self.held_ball_id = None;
            self.cursor_velocity = Vec2::ZERO;
        }
    }

    fn ensure_hand(&mut self, hand_id: u8, initial_position: Vec2, visible_cursor: bool) -> bool {
        if self.hands.contains_key(&hand_id) {
            return true;
        }
        if self.hands.len() >= MAX_HANDS {
            return false;
        }
        self.hands.insert(
            hand_id,
            PizzaHandState::new(hand_id, initial_position, visible_cursor),
        );
        true
    }

    #[cfg(test)]
    fn release_pointer(&mut self) {
        self.release_hand(0);
    }

    #[cfg(test)]
    fn cancel_pointer(&mut self) {
        self.cancel_hand(0);
    }

    fn apply_pointer_action(&mut self, action: PointerAction) {
        self.apply_hand_action(PizzaHandAction::Pointer {
            hand: 0,
            position: Vec2::new(action.position.x, action.position.y),
            phase: action.phase,
        });
    }

    fn apply_hand_action(&mut self, action: PizzaHandAction) {
        match action {
            PizzaHandAction::Pointer {
                hand,
                position,
                phase,
            } => {
                if !position.x.is_finite() || !position.y.is_finite() {
                    return;
                }
                if !self.ensure_hand(hand, position, hand != 0) {
                    return;
                }
                if let Some(slot) = self.hands.get_mut(&hand) {
                    slot.position = position;
                    slot.move_input = Vec2::ZERO;
                    slot.visible_cursor =
                        hand != 0 && matches!(phase, PointerPhase::Press | PointerPhase::Drag);
                    slot.grab_held = matches!(phase, PointerPhase::Press | PointerPhase::Drag);
                }
                match phase {
                    PointerPhase::Press => self.press_hand(hand),
                    PointerPhase::Drag => {}
                    PointerPhase::Release => self.release_hand(hand),
                    PointerPhase::Cancel => self.cancel_hand(hand),
                }
            }
            PizzaHandAction::Controller {
                hand,
                move_x,
                move_y,
                grab,
            } => {
                if !move_x.is_finite() || !move_y.is_finite() {
                    return;
                }
                let start = default_hand_position(self.config.bounds, hand);
                if !self.ensure_hand(hand, start, true) {
                    return;
                }
                let mut mv = Vec2::new(move_x.clamp(-1.0, 1.0), move_y.clamp(-1.0, 1.0));
                let len = mv.length();
                if len > 1.0 {
                    mv /= len;
                }
                let was_grab = self.hands.get(&hand).is_some_and(|h| h.grab_held);
                if let Some(slot) = self.hands.get_mut(&hand) {
                    slot.move_input = mv;
                    slot.grab_held = grab;
                    slot.visible_cursor = true;
                }
                if !was_grab && grab {
                    self.press_hand(hand);
                } else if was_grab && !grab {
                    self.release_hand(hand);
                }
            }
            PizzaHandAction::Disconnect { hand } => {
                self.cancel_hand(hand);
                self.hands.remove(&hand);
            }
        }
        self.sync_primary_hand_fields();
    }

    fn press_hand(&mut self, hand_id: u8) {
        let Some(hand) = self.hands.get(&hand_id).copied() else {
            return;
        };
        if hand.held_ball_id.is_some() {
            return;
        }

        // First look for an unheld ball under this hand. If the cursor only
        // touches a ball already held by another hand, refuse to steal it or
        // spawn a duplicate ball directly inside it.
        let mut touched_held_by_other = false;
        let mut selected = None;
        for ball in &self.balls {
            if ball.position.distance_to(hand.position) <= ball.radius {
                if self.is_ball_held(ball.id) {
                    touched_held_by_other = true;
                } else {
                    selected = Some(ball.id);
                    break;
                }
            }
        }
        if selected.is_none() && touched_held_by_other {
            return;
        }
        let id = if let Some(id) = selected {
            id
        } else {
            if self.balls.len() >= self.config.live_ball_limit {
                self.remove_replaceable_ball();
                self.birth_counts.pointer_replaced += 1;
            }
            let max_radius = MAX_RANDOM_BALL_RADIUS
                .min(self.config.bounds.width * 0.5)
                .min(self.config.bounds.height * 0.5);
            let min_radius = MIN_RANDOM_BALL_RADIUS.min(max_radius);
            let radius = self.rng.random_range(min_radius..=max_radius);
            let color = random_color(&mut self.rng);
            let ball = self.allocate_ball(hand.position, radius, color);
            let id = ball.id;
            self.push_ball(ball);
            self.birth_counts.pointer_created += 1;
            id
        };

        if let Some(slot) = self.hands.get_mut(&hand_id) {
            slot.held_ball_id = Some(id);
        }
        if let Some(ball) = self.ball_mut(id) {
            ball.moving = false;
            ball.invincible = true;
        }
        if let Some(physics) = &mut self.physics {
            let body = ball_body_id(id);
            assert!(physics.set_body_kind(body, BodyKind::KinematicPosition, true));
            assert!(physics.set_velocity(body, Vec2::ZERO, 0.0, true));
        }
        self.sync_primary_hand_fields();
    }

    fn release_hand(&mut self, hand_id: u8) {
        let Some((id, cursor_velocity)) = self.hands.get_mut(&hand_id).and_then(|slot| {
            let id = slot.held_ball_id.take()?;
            let vel = slot.cursor_velocity;
            slot.cursor_velocity = Vec2::ZERO;
            Some((id, vel))
        }) else {
            return;
        };
        if let Some(ball) = self.ball_mut(id) {
            ball.hp = ball.radius;
            ball.velocity = cursor_velocity;
            ball.moving = true;
            ball.invincible = false;
        }
        if let Some(physics) = &mut self.physics {
            let body = ball_body_id(id);
            assert!(physics.set_body_kind(body, BodyKind::Dynamic, true));
            assert!(physics.set_velocity(body, cursor_velocity, 0.0, true));
        }
        self.sync_primary_hand_fields();
    }

    fn cancel_hand(&mut self, hand_id: u8) {
        let Some(id) = self.hands.get_mut(&hand_id).and_then(|slot| {
            slot.cursor_velocity = Vec2::ZERO;
            slot.grab_held = false;
            slot.held_ball_id.take()
        }) else {
            return;
        };
        if let Some(ball) = self.ball_mut(id) {
            ball.hp = ball.radius;
            ball.velocity = Vec2::ZERO;
            ball.moving = true;
            ball.invincible = false;
        }
        if let Some(physics) = &mut self.physics {
            let body = ball_body_id(id);
            assert!(physics.set_body_kind(body, BodyKind::Dynamic, true));
            assert!(physics.set_velocity(body, Vec2::ZERO, 0.0, true));
        }
        self.sync_primary_hand_fields();
    }

    fn advance_held_balls(&mut self, dt: f32) {
        let hand_ids: Vec<u8> = self.hands.keys().copied().collect();
        for hand_id in hand_ids {
            let Some(mut hand) = self.hands.get(&hand_id).copied() else {
                continue;
            };
            if hand.move_input != Vec2::ZERO {
                hand.position = clamp_hand_position(
                    hand.position + hand.move_input * (CONTROLLER_HAND_SPEED * dt),
                    self.config.bounds,
                );
            }
            if let Some(id) = hand.held_ball_id {
                if let Some(ball_index) = self.balls.iter().position(|ball| ball.id == id) {
                    let ball = self.balls[ball_index];
                    let displacement = hand.position - ball.position;
                    let distance = displacement.length();
                    let direction = if distance > 0.0 {
                        displacement / distance
                    } else {
                        Vec2::ZERO
                    };
                    let target_velocity = direction
                        * (CURSOR_PULL / (ball.radius * ball.radius))
                        * distance.min(ball.radius);
                    hand.cursor_velocity = hand.cursor_velocity * CURSOR_SMOOTHING
                        + target_velocity * (1.0 - CURSOR_SMOOTHING);
                    let ball = &mut self.balls[ball_index];
                    ball.velocity = hand.cursor_velocity;
                    ball.position += hand.cursor_velocity * (dt * CURSOR_TIME_SCALE);
                    contain_ball(ball, self.config.bounds);
                    if let Some(physics) = &mut self.physics {
                        assert!(physics.set_next_kinematic_pose(
                            ball_body_id(id),
                            ball.position,
                            0.0,
                        ));
                    }
                } else {
                    hand.held_ball_id = None;
                    hand.cursor_velocity = Vec2::ZERO;
                }
            }
            if let Some(slot) = self.hands.get_mut(&hand_id) {
                *slot = hand;
            }
        }
        self.sync_primary_hand_fields();
    }

    fn ball_mut(&mut self, id: u64) -> Option<&mut BallState> {
        match &self.ball_indices {
            Some(indices) => indices.get(&id).map(|index| &mut self.balls[*index]),
            None => self.balls.iter_mut().find(|ball| ball.id == id),
        }
    }

    fn remove_replaceable_ball(&mut self) {
        let candidates = self
            .balls
            .iter()
            .enumerate()
            .filter(|(_, ball)| !self.is_ball_held(ball.id))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if !candidates.is_empty() {
            let candidate = self.rng.random_range(0..candidates.len());
            self.swap_remove_ball(candidates[candidate]);
        }
    }
}

fn wall_thickness(bounds: PizzaBounds) -> f32 {
    (bounds.width.min(bounds.height) * 0.02).max(0.06)
}

fn create_physics_world(config: &PizzaConfig) -> PhysicsWorld {
    let mut physics = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        length_unit: config.bounds.width.min(config.bounds.height).max(0.06),
        solver_iterations: 4,
        internal_stabilization_iterations: 1,
        max_ccd_substeps: 1,
        collect_events: config.benchmark.is_none(),
    });
    physics.reserve(
        config.desired_ball_count + 1,
        config.desired_ball_count + 4,
        0,
    );

    let thickness = wall_thickness(config.bounds);
    let half_width = config.bounds.width * 0.5;
    let half_height = config.bounds.height * 0.5;
    let wall_geometry = [
        (
            Vec2::new(half_width, -thickness * 0.5),
            half_width + thickness,
            thickness * 0.5,
        ),
        (
            Vec2::new(half_width, config.bounds.height + thickness * 0.5),
            half_width + thickness,
            thickness * 0.5,
        ),
        (
            Vec2::new(-thickness * 0.5, half_height),
            thickness * 0.5,
            half_height + thickness,
        ),
        (
            Vec2::new(config.bounds.width + thickness * 0.5, half_height),
            thickness * 0.5,
            half_height + thickness,
        ),
    ];
    let walls = wall_geometry
        .into_iter()
        .enumerate()
        .map(|(index, (position, wall_half_width, wall_half_height))| {
            let mut collider = ColliderSpec::cuboid(
                ColliderId::new(
                    WALL_ENTITY,
                    WALL_COLLIDER_ROLE,
                    u16::try_from(index).expect("four walls fit in u16"),
                ),
                wall_half_width,
                wall_half_height,
            );
            collider.local_position = position;
            collider.friction = 0.4;
            collider.restitution = WALL_ELASTICITY;
            collider
        })
        .collect::<Vec<_>>();
    assert!(physics.insert_body(
        WALL_BODY,
        BodySpec {
            kind: BodyKind::Fixed,
            ..BodySpec::default()
        },
        &walls,
    ));
    physics
}

fn ball_body_id(id: u64) -> BodyId {
    BodyId::new(PhysicsId::new(id), BALL_BODY_ROLE)
}

fn ball_collider_id(id: u64) -> ColliderId {
    ColliderId::new(PhysicsId::new(id), BALL_COLLIDER_ROLE, 0)
}

fn insert_physics_ball(physics: &mut PhysicsWorld, ball: BallState, held: bool, ccd: bool) -> bool {
    let mut collider = ColliderSpec::ball(ball_collider_id(ball.id), ball.radius);
    // Rapier's disc of this density weighs what the ball does.
    collider.density = WOOD.density * BALL_DEPTH;
    collider.friction = 0.3;
    collider.restitution = COLLISION_ELASTICITY;
    physics.insert_body(
        ball_body_id(ball.id),
        BodySpec {
            kind: if held {
                BodyKind::KinematicPosition
            } else {
                BodyKind::Dynamic
            },
            position: ball.position,
            linear_velocity: ball.velocity,
            can_sleep: false,
            // Keep fast bodies inside physical walls without a frame-dependent
            // containment/rebuild pass. Benchmark collision settings stay fixed.
            ccd_enabled: ccd,
            ..BodySpec::default()
        },
        &[collider],
    )
}

fn pizza_gravity_config(model: PizzaGravityModel) -> GravityConfig {
    GravityConfig {
        backend: model.backend(),
        softening: GRAVITY_SOFTENING,
        interaction_scale: GRAVITY,
    }
}

fn collect_gravity_participants(
    participants: &mut Vec<GravityParticipant>,
    balls: &[BallState],
    bounded_interior: bool,
) {
    participants.clear();
    participants.extend(balls.iter().map(|ball| {
        let mut participant =
            GravityParticipant::dynamic(GravityId::new(ball.id), ball.position, ball.mass());
        // A ball center inside another ball would otherwise feel a nearly
        // singular point-mass pull and gain an extreme single-update kick.
        if bounded_interior {
            participant.source_shape = GravitySourceShape::UniformSphere {
                radius: ball.radius,
            };
        }
        if !ball.moving {
            participant.response_scale = 0.0;
        }
        participant
    }));
}

fn apply_gravity_to_physics(state: &mut PizzaState) -> GravityStepMetrics {
    let PizzaState {
        config,
        balls,
        physics,
        gravity_solver,
        gravity_participants,
        ..
    } = state;
    // Benchmarks keep their legacy point-mass workload.
    collect_gravity_participants(gravity_participants, balls, config.benchmark.is_none());
    let outputs = gravity_solver
        .solve(gravity_participants, pizza_gravity_config(config.gravity))
        .expect("normalized Pizza bodies form valid gravity participants");
    let physics = physics
        .as_mut()
        .expect("Rapier Pizza uses canonical physics");
    for (ball, output) in balls.iter().zip(outputs) {
        debug_assert_eq!(output.id, GravityId::new(ball.id));
        if ball.moving {
            assert!(physics.apply_velocity_delta(
                ball_body_id(ball.id),
                output.velocity_delta,
                true,
            ));
        }
    }
    gravity_solver.metrics()
}

fn apply_gravity_to_classic(state: &mut PizzaState) -> GravityStepMetrics {
    let PizzaState {
        config,
        balls,
        gravity_solver,
        gravity_participants,
        ..
    } = state;
    collect_gravity_participants(gravity_participants, balls, false);
    let outputs = gravity_solver
        .solve(gravity_participants, pizza_gravity_config(config.gravity))
        .expect("normalized Pizza balls form valid gravity participants");
    for (ball, output) in balls.iter_mut().zip(outputs) {
        debug_assert_eq!(output.id, GravityId::new(ball.id));
        ball.velocity += output.velocity_delta;
    }
    gravity_solver.metrics()
}

fn apply_contact_damage(state: &mut PizzaState) {
    let physics = state
        .physics
        .as_ref()
        .expect("interactive Pizza uses canonical physics");
    let indices = state
        .ball_indices
        .as_ref()
        .expect("normal Pizza indexes its live metadata");
    // Borrow contacts directly. Preserve contact order and the separate, ordered
    // subtraction for each participant; never aggregate impulses or change mass.
    for contact in physics.contact_events() {
        if contact.collider_a.role != BALL_COLLIDER_ROLE
            || contact.collider_b.role != BALL_COLLIDER_ROLE
        {
            continue;
        }
        for entity in [contact.collider_a.entity, contact.collider_b.entity] {
            let id = entity.value();
            let mass = physics
                .body_mass(ball_body_id(id))
                .unwrap_or(1.0)
                .max(f32::EPSILON);
            if let Some(index) = indices.get(&id) {
                let ball = &mut state.balls[*index];
                debug_assert_eq!(ball.id, id);
                if !ball.invincible {
                    ball.hp -= contact.impulse_magnitude / mass * DAMAGE_SCALAR;
                }
            }
        }
    }
}

impl Scenario for PizzaScenario {
    type State = PizzaState;
    type Config = PizzaConfig;

    fn init(config: Self::Config, seed: u64) -> Self::State {
        let config = config.normalized();
        let events = events::Events::new(seed, config.automatic_events, config.benchmark.is_some());
        let ball_indices = config.benchmark.is_none().then(HashMap::new);
        let mut state = PizzaState {
            ball_indices,
            config,
            balls: Vec::new(),
            tick: 0,
            held_ball_id: None,
            pointer_position: Vec2::ZERO,
            cursor_velocity: Vec2::ZERO,
            hands: BTreeMap::new(),
            bounds_locked: false,
            last_step_metrics: PizzaStepMetrics::default(),
            birth_counts: PizzaBirthCounts::default(),
            seed,
            next_ball_id: 1,
            rng: StdRng::seed_from_u64(seed),
            events,
            physics: None,
            gravity_solver: GravitySolver::new(),
            gravity_participants: Vec::new(),
        };
        state.rebuild_physics();
        state.initialize_benchmark();
        state
    }

    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        if state.config.benchmark.is_none() {
            for action in actions {
                if let Action::Pointer(pointer) = action {
                    state.apply_pointer_action(*pointer);
                } else if let Some(decoded) = PizzaAction::decode(action) {
                    match decoded {
                        PizzaAction::TriggerEvent(kind) => {
                            state.events.request(kind);
                        }
                        PizzaAction::Hand(hand_action) => {
                            state.apply_hand_action(hand_action);
                        }
                    }
                }
            }
        }

        if dt.is_zero() {
            return StepResult::default();
        }

        let dt = dt.as_secs_f32();
        if let Some(benchmark) = state.config.benchmark {
            let mut metrics = state.advance_benchmark_churn();
            match benchmark.backend {
                PizzaPhysicsBackend::Classic => {
                    let workload_started = Instant::now();
                    let movement_dt = dt * WORLD_TIME_SCALE;
                    for ball in &mut state.balls {
                        ball.position += ball.velocity * movement_dt;
                        contain_ball(ball, state.config.bounds);
                    }
                    metrics.workload_time = workload_started.elapsed();

                    let gravity_started = Instant::now();
                    metrics.gravity = apply_gravity_to_classic(state);
                    metrics.gravity_time = gravity_started.elapsed();

                    let collision_started = Instant::now();
                    resolve_collisions(&mut state.balls);
                    for ball in &mut state.balls {
                        contain_ball(ball, state.config.bounds);
                    }
                    metrics.collision_time = collision_started.elapsed();
                    metrics.physics_time = metrics.gravity_time + metrics.collision_time;
                }
                PizzaPhysicsBackend::Rapier => {
                    let gravity_started = Instant::now();
                    metrics.gravity = apply_gravity_to_physics(state);
                    metrics.gravity_time = gravity_started.elapsed();

                    let physics = state
                        .physics
                        .as_mut()
                        .expect("Rapier benchmark initializes a Rapier world");
                    metrics.rapier = physics.step(dt * WORLD_TIME_SCALE);
                    metrics.physics_time = metrics.rapier.wall_time;

                    let snapshot_started = Instant::now();
                    state.sync_from_rapier();
                    metrics.snapshot_time = snapshot_started.elapsed();
                }
            }
            state.last_step_metrics = metrics;
            state.tick += 1;
            return StepResult::default();
        }

        let total_started = Instant::now();
        state.events.begin_tick();
        let mut metrics = PizzaStepMetrics::default();
        let spawning_started = Instant::now();
        state.advance_held_balls(dt);
        state.advance_spawner();
        metrics.spawning_time = spawning_started.elapsed();

        let gravity_started = Instant::now();
        metrics.gravity = apply_gravity_to_physics(state);
        let field_applied = field::apply(state);
        metrics.gravity_time = gravity_started.elapsed();

        let physics = state
            .physics
            .as_mut()
            .expect("interactive Pizza uses the canonical physics world");
        let physics_started = Instant::now();
        metrics.rapier = physics.step(dt * WORLD_TIME_SCALE);
        metrics.physics_total_time = physics_started.elapsed();
        // The event owns only this update's acceleration. Clear even on its
        // final update, leaving no persistent force during pause or afterward.
        if field_applied {
            physics.clear_forces();
        }
        metrics.physics_time = metrics.rapier.wall_time;
        metrics.collision_time = metrics.rapier.narrow_phase_time + metrics.rapier.solver_time;

        let snapshot_started = Instant::now();
        state.sync_from_rapier();
        metrics.snapshot_time = snapshot_started.elapsed();
        let damage_started = Instant::now();
        apply_contact_damage(state);
        metrics.damage_time = damage_started.elapsed();

        let lifecycle_started = Instant::now();
        let births_before = state.birth_counts;
        explode_dead_balls(state);
        metrics.lifecycle_time = lifecycle_started.elapsed();
        metrics.added =
            (state.birth_counts.fragments_created - births_before.fragments_created) as usize;
        metrics.removed = (state.birth_counts.exploded - births_before.exploded) as usize;
        metrics.total_time = total_started.elapsed();
        state.last_step_metrics = metrics;
        state.events.finish_tick();
        state.tick += 1;
        StepResult::default()
    }

    fn observe(state: &Self::State) -> Observation {
        Observation {
            payload: serde_json::to_vec(&PizzaObservation {
                version: PIZZA_OBSERVATION_VERSION,
                tick: state.tick,
                event: state.event_state(),
            })
            .expect("Pizza observation contains only bounded integers and enums"),
        }
    }

    fn render_frame(state: &Self::State) -> RenderFrame {
        let bounds = state.config.bounds;
        let mut frame = RenderFrame::new(Camera2::new(
            RenderPoint::new(bounds.center().x, bounds.center().y),
            bounds.height,
        ));
        for ball in &state.balls {
            let color = RenderColor::rgba(ball.color.r, ball.color.g, ball.color.b, ball.color.a);
            let (stroke_color, stroke_width) = if let Some(owner) = state.hand_holding_ball(ball.id)
            {
                if owner == 0 {
                    (RenderColor::WHITE, 1.0)
                } else {
                    (hand_color(owner), 2.0)
                }
            } else if ball.invincible {
                (RenderColor::WHITE, 1.0)
            } else {
                (RenderColor::rgba(0.08, 0.08, 0.12, 0.9), 1.0)
            };
            frame.push_primitive(
                BALL_LAYER,
                RenderPrimitive::Circle(RenderCircle {
                    center: RenderPoint::new(ball.position.x, ball.position.y),
                    radius: ball.radius,
                    fill: Some(engine_common::Fill::new(color)),
                    stroke: Some(Stroke::new(stroke_color, stroke_width)),
                }),
            );
        }
        render_hands(state, &mut frame);
        field::render_cue(state, &mut frame);
        if let Some(benchmark) = state.config.benchmark {
            let counts = state.benchmark_counts();
            let mut text = RenderText::new(
                RenderPoint::new(bounds.width * 0.01, bounds.height * 0.99),
                format!(
                    "Pizza lab | {} + {} | {} | {} balls | {} active | {} contacts",
                    benchmark.backend.label(),
                    benchmark.gravity.label(),
                    benchmark.workload.label(),
                    counts.balls,
                    counts.active_bodies,
                    counts.contacts,
                ),
            );
            text.color = RenderColor::rgb(0.92, 0.95, 1.0);
            text.size = 14.0;
            text.anchor = TextAnchor::TopLeft;
            frame.push_primitive(BENCHMARK_LABEL_LAYER, RenderPrimitive::Text(text));
        }
        frame
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: FIXED_HZ }
    }
}

fn random_position_component(rng: &mut StdRng, radius: f32, maximum: f32) -> f32 {
    let available = (maximum - radius * 2.0).max(0.0);
    radius + rng.random::<f32>() * available
}

fn clamp_hand_position(position: Vec2, bounds: PizzaBounds) -> Vec2 {
    let margin = 0.5_f32.min(bounds.width * 0.25).min(bounds.height * 0.25);
    Vec2::new(
        position
            .x
            .clamp(margin, (bounds.width - margin).max(margin)),
        position
            .y
            .clamp(margin, (bounds.height - margin).max(margin)),
    )
}

fn default_hand_position(bounds: PizzaBounds, hand: u8) -> Vec2 {
    const ANCHORS: [(f32, f32); 8] = [
        (0.50, 0.50),
        (0.35, 0.50),
        (0.65, 0.50),
        (0.50, 0.35),
        (0.50, 0.65),
        (0.28, 0.35),
        (0.72, 0.65),
        (0.72, 0.35),
    ];
    let (fx, fy) = ANCHORS[usize::from(hand) % ANCHORS.len()];
    Vec2::new(bounds.width * fx, bounds.height * fy)
}

fn hand_color(hand: u8) -> RenderColor {
    match hand % 6 {
        0 => RenderColor::WHITE,
        1 => RenderColor::rgb(0.28, 0.90, 1.00), // cyan
        2 => RenderColor::rgb(1.00, 0.45, 0.36), // coral
        3 => RenderColor::rgb(0.42, 0.96, 0.48), // lime
        4 => RenderColor::rgb(1.00, 0.82, 0.28), // gold
        _ => RenderColor::rgb(0.80, 0.52, 1.00), // violet
    }
}

fn render_hands(state: &PizzaState, frame: &mut RenderFrame) {
    if state.config.benchmark.is_some() {
        return;
    }
    for hand in state.hands.values() {
        if !hand.visible_cursor {
            continue;
        }
        let color = hand_color(hand.hand);
        if let Some(ball_id) = hand.held_ball_id
            && let Some(ball) = state.balls.iter().find(|b| b.id == ball_id)
            && ball.position.distance_to(hand.position) > 0.3
        {
            frame.push_primitive(
                HAND_LAYER,
                RenderPrimitive::Line(RenderLine {
                    start: RenderPoint::new(ball.position.x, ball.position.y),
                    end: RenderPoint::new(hand.position.x, hand.position.y),
                    stroke: Stroke::new(RenderColor::rgba(color.r, color.g, color.b, 0.65), 1.5),
                }),
            );
        }
        let ring_radius = if hand.grab_held { 0.85 } else { 1.15 };
        frame.push_primitive(
            HAND_LAYER,
            RenderPrimitive::Circle(RenderCircle {
                center: RenderPoint::new(hand.position.x, hand.position.y),
                radius: ring_radius,
                fill: Some(engine_common::Fill::new(RenderColor::rgba(
                    color.r,
                    color.g,
                    color.b,
                    if hand.grab_held { 0.28 } else { 0.10 },
                ))),
                stroke: Some(Stroke::new(color, 2.0)),
            }),
        );
        frame.push_primitive(
            HAND_LAYER,
            RenderPrimitive::Circle(RenderCircle {
                center: RenderPoint::new(hand.position.x, hand.position.y),
                radius: 0.22,
                fill: Some(engine_common::Fill::new(color)),
                stroke: None,
            }),
        );
    }
}

fn random_color(rng: &mut StdRng) -> Color {
    Color::rgb(rng.random(), rng.random(), rng.random())
}

fn contain_ball(ball: &mut BallState, bounds: PizzaBounds) {
    let max_x = (bounds.width - ball.radius - WALL_FUDGE).max(ball.radius);
    let max_y = (bounds.height - ball.radius - WALL_FUDGE).max(ball.radius);
    if ball.position.x + ball.radius >= bounds.width {
        ball.position.x = max_x;
        ball.velocity.x = -ball.velocity.x * WALL_ELASTICITY;
    }
    if ball.position.y + ball.radius >= bounds.height {
        ball.position.y = max_y;
        ball.velocity.y = -ball.velocity.y * WALL_ELASTICITY;
    }
    if ball.position.x - ball.radius <= 0.0 {
        ball.position.x = ball.radius + WALL_FUDGE;
        ball.velocity.x = -ball.velocity.x * WALL_ELASTICITY;
    }
    if ball.position.y - ball.radius <= 0.0 {
        ball.position.y = ball.radius + WALL_FUDGE;
        ball.velocity.y = -ball.velocity.y * WALL_ELASTICITY;
    }
}

fn resolve_collisions(balls: &mut [BallState]) {
    for left_index in 0..balls.len() {
        for right_index in left_index + 1..balls.len() {
            let (left_slice, right_slice) = balls.split_at_mut(right_index);
            let left = &mut left_slice[left_index];
            let right = &mut right_slice[0];
            if left.position.distance_to(right.position) < left.radius + right.radius {
                collide_balls(left, right);
            }
        }
    }
}

fn collide_balls(left: &mut BallState, right: &mut BallState) {
    let delta_vector = left.position - right.position;
    let delta = delta_vector.length();
    let normal = if delta == 0.0 {
        Vec2::X
    } else {
        delta_vector / delta
    };
    let translation = normal * (left.radius + right.radius - delta);
    let left_mass = left.mass();
    let right_mass = right.mass();
    let total_mass = left_mass + right_mass;

    if !left.moving {
        right.position -= translation;
    } else if !right.moving {
        left.position += translation;
    } else {
        left.position += translation * (right_mass / total_mass);
        right.position -= translation * (left_mass / total_mass);
    }
    if !left.moving && !right.moving {
        return;
    }

    let tangent = Vec2::new(normal.y, -normal.x);
    let left_normal = normal * left.velocity.dot(normal);
    let left_tangent = tangent * left.velocity.dot(tangent);
    let right_normal = normal * right.velocity.dot(normal);
    let right_tangent = tangent * right.velocity.dot(tangent);
    let left_delta_scale = (right_mass - left_mass) / total_mass * left_normal.length()
        + 2.0 * right_mass / total_mass * right_normal.length();
    let right_delta_scale = (left_mass - right_mass) / total_mass * right_normal.length()
        + 2.0 * left_mass / total_mass * left_normal.length();
    let raw_left_delta = normal * left_delta_scale;
    let raw_right_delta = normal * right_delta_scale;
    let left_delta = raw_left_delta * COLLISION_ELASTICITY;
    let right_delta = raw_right_delta * COLLISION_ELASTICITY;

    if left.moving {
        left.velocity = left_tangent + left_delta;
    }
    if right.moving {
        right.velocity = right_tangent - right_delta;
    }
    if !left.invincible {
        left.hp -= if left.moving {
            left_delta.length()
        } else {
            raw_left_delta.length()
        } * DAMAGE_SCALAR;
    }
    if !right.invincible {
        right.hp -= if right.moving {
            right_delta.length()
        } else {
            raw_right_delta.length()
        } * DAMAGE_SCALAR;
    }
}

fn explode_dead_balls(state: &mut PizzaState) {
    let dead_indices = state
        .balls
        .iter()
        .enumerate()
        .filter(|(_, ball)| !ball.invincible && ball.hp <= 0.0)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let mut dead = Vec::with_capacity(dead_indices.len());
    for index in dead_indices.into_iter().rev() {
        dead.push(
            state
                .swap_remove_ball(index)
                .expect("dead Pizza index remains valid"),
        );
    }
    dead.reverse();

    state.birth_counts.exploded += dead.len() as u64;
    for parent in &dead {
        state.birth_counts.exploded_by_generation
            [usize::from(parent.fragment_generation).min(3)] += 1;
        state.birth_counts.exploded_by_size[profile::size_band(parent.radius)] += 1;
    }
    let parent_count = dead.len();
    for (parent_index, parent) in dead.into_iter().enumerate() {
        if state.balls.len() >= state.config.live_ball_limit {
            state.birth_counts.fragment_parents_skipped += (parent_count - parent_index) as u64;
            break;
        }
        let division_size = parent.radius / EXPLOSION_DIVISIONS as f32;
        for y_index in 0..EXPLOSION_DIVISIONS * 2 {
            for x_index in 0..EXPLOSION_DIVISIONS * 2 {
                let offset = Vec2::new(
                    -parent.radius + x_index as f32 * division_size,
                    -parent.radius + y_index as f32 * division_size,
                );
                if offset.length() > parent.radius {
                    continue;
                }
                let radius =
                    division_size * EXPLOSION_SIZE_FACTOR * state.rng.random_range(0.1..=1.0);
                if radius < MIN_FRAGMENT_RADIUS || radius < MIN_BALL_RADIUS {
                    continue;
                }
                let velocity_scale = state.rng.random::<f32>() * EXPLOSION_VELOCITY_FACTOR;
                let velocity =
                    (offset + parent.velocity * EXPLOSION_PARENT_VELOCITY_FACTOR) * velocity_scale;
                let color = parent.color.random_variation(100.0 / 255.0, &mut state.rng);
                let mut fragment = state.allocate_ball(parent.position + offset, radius, color);
                fragment.fragment_generation = parent.fragment_generation.saturating_add(1);
                fragment.velocity = velocity;
                contain_ball(&mut fragment, state.config.bounds);
                state.push_ball(fragment);
                state.birth_counts.fragments_created += 1;
                if state.balls.len() >= state.config.live_ball_limit {
                    state.birth_counts.fragment_capacity_stops += 1;
                    state.birth_counts.fragment_parents_skipped +=
                        (parent_count - parent_index - 1) as u64;
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXED_DT: Duration = Duration::from_nanos(16_666_667);

    fn step(state: &mut PizzaState, actions: &[Action]) {
        PizzaScenario::step(state, actions, FIXED_DT);
    }

    fn pointer(x: f32, y: f32, phase: PointerPhase) -> Action {
        Action::Pointer(PointerAction {
            position: RenderPoint::new(x, y),
            phase,
        })
    }

    #[test]
    fn seeded_spawner_is_deterministic_and_capped() {
        let config = PizzaConfig {
            desired_ball_count: 8,
            ball_spawn_rate: MAX_SPAWN_RATE,
            ..PizzaConfig::default()
        };
        let mut left = PizzaScenario::init(config.clone(), 42);
        let mut right = PizzaScenario::init(config, 42);
        for _ in 0..120 {
            step(&mut left, &[]);
            step(&mut right, &[]);
            assert!(left.balls.len() <= 8);
            assert_eq!(left.balls, right.balls);
        }
        assert_eq!(left.balls.len(), 8);
    }

    #[test]
    fn pointer_press_creates_holds_and_releases_a_ball() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            7,
        );
        step(&mut state, &[pointer(30.0, 15.0, PointerPhase::Press)]);
        assert_eq!(state.balls.len(), 1);
        assert!(state.balls[0].invincible);
        assert!(!state.balls[0].moving);

        step(&mut state, &[pointer(42.0, 15.0, PointerPhase::Drag)]);
        assert!(state.balls[0].velocity.x > 0.0);
        step(&mut state, &[pointer(42.0, 15.0, PointerPhase::Release)]);
        assert!(!state.balls[0].invincible);
        assert!(state.balls[0].moving);
        assert!(state.balls[0].velocity.x > 0.0);
    }

    #[test]
    fn pointer_cancel_releases_without_throwing_the_ball() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            7,
        );
        step(&mut state, &[pointer(30.0, 15.0, PointerPhase::Press)]);
        step(&mut state, &[pointer(42.0, 15.0, PointerPhase::Drag)]);
        assert!(state.balls[0].velocity.x > 0.0);
        let tick = state.tick;

        PizzaScenario::step(
            &mut state,
            &[pointer(42.0, 15.0, PointerPhase::Cancel)],
            Duration::ZERO,
        );

        assert_eq!(state.tick, tick);
        assert!(state.held_ball_id.is_none());
        assert!(!state.balls[0].invincible);
        assert!(state.balls[0].moving);
        assert_eq!(state.balls[0].velocity, Vec2::ZERO);
    }

    #[test]
    fn collision_separates_by_mass_and_applies_damage() {
        let mut left = BallState::new(1, Vec2::new(24.0, 18.0), 4.8, Color::RED);
        let mut right = BallState::new(2, Vec2::new(30.0, 18.0), 2.4, Color::BLUE);
        left.velocity = Vec2::new(1.8, 0.0);
        right.velocity = Vec2::new(-0.6, 0.0);
        collide_balls(&mut left, &mut right);
        assert!(left.position.distance_to(right.position) >= left.radius + right.radius - 6.0e-5);
        assert!(left.hp < left.radius);
        assert!(right.hp < right.radius);
    }

    #[test]
    fn interactive_collisions_use_canonical_rapier_motion_and_damage() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            11,
        );
        let mut left = state.allocate_ball(Vec2::new(24.0, 18.0), 4.8, Color::RED);
        let mut right = state.allocate_ball(Vec2::new(30.0, 18.0), 2.4, Color::BLUE);
        left.velocity = Vec2::new(1.8, 0.0);
        right.velocity = Vec2::new(-0.6, 0.0);
        state.push_ball(left);
        state.push_ball(right);

        for _ in 0..3 {
            step(&mut state, &[]);
        }

        assert!(state.balls[0].hp < state.balls[0].radius);
        assert!(state.balls[1].hp < state.balls[1].radius);
        assert!(state.balls[0].position.distance_to(state.balls[1].position) > 6.0);
        assert_eq!(
            state.physics.as_ref().unwrap().body_count(),
            state.balls.len() + 1
        );
    }

    #[test]
    fn dead_ball_explodes_into_capped_fragments() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            3,
        );
        let mut ball = state.allocate_ball(Vec2::new(30.0, 15.0), 4.8, Color::GREEN);
        ball.hp = 0.0;
        state.push_ball(ball);
        explode_dead_balls(&mut state);
        assert!(!state.balls.is_empty());
        assert!(state.balls.len() <= MAX_BALLS);
        assert!(state.balls.iter().all(|fragment| fragment.radius < 4.8));
        assert_eq!(
            state.physics.as_ref().unwrap().body_count(),
            state.balls.len() + 1
        );
    }

    #[test]
    fn camera_tracks_normalized_bounds_for_window_aspect() {
        let mut state = PizzaScenario::init(PizzaConfig::default(), 0);
        state.set_aspect_ratio(2.0);
        let frame = PizzaScenario::render_frame(&state);
        assert_eq!(frame.camera.center, RenderPoint::new(30.0, 15.0));
        assert_eq!(frame.camera.height, 30.0);
        assert_eq!(frame.camera.visible_width(2.0), 60.0);
        assert_eq!(
            state.physics.as_ref().unwrap().body_count(),
            state.balls.len() + 1
        );
    }

    #[test]
    fn benchmark_fixture_is_immediate_and_deterministic() {
        let benchmark = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Classic,
            gravity: PizzaGravityModel::Fast,
            workload: PizzaBenchmarkWorkload::Dense,
            ball_count: 300,
        };
        let config = PizzaConfig::benchmark(benchmark, PizzaBounds::default());
        let left = PizzaScenario::init(config.clone(), 91);
        let replay = PizzaScenario::init(config, 91);
        let rapier = PizzaScenario::init(
            PizzaConfig::benchmark(
                PizzaBenchmarkConfig {
                    backend: PizzaPhysicsBackend::Rapier,
                    ..benchmark
                },
                PizzaBounds::default(),
            ),
            91,
        );

        assert_eq!(left.balls.len(), 300);
        assert_eq!(left.balls, replay.balls);
        assert_eq!(left.balls, rapier.balls);
        assert!(left.balls.iter().all(|ball| ball.hp.is_infinite()));
    }

    #[test]
    fn rapier_benchmark_uses_the_same_world_time_scale_as_classic() {
        let benchmark = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Rapier,
            gravity: PizzaGravityModel::Exact,
            workload: PizzaBenchmarkWorkload::Sparse,
            ball_count: 1,
        };
        let mut state =
            PizzaScenario::init(PizzaConfig::benchmark(benchmark, PizzaBounds::default()), 7);
        let position = Vec2::new(30.0, 15.0);
        let velocity = Vec2::new(6.0, 0.0);
        let ball_id = state.balls[0].id;
        state.balls[0].position = position;
        state.balls[0].velocity = velocity;
        let physics = state.physics.as_mut().unwrap();
        assert!(physics.set_pose(ball_body_id(ball_id), position, 0.0, true));
        assert!(physics.set_velocity(ball_body_id(ball_id), velocity, 0.0, true));

        step(&mut state, &[]);

        let expected = position + velocity * (FIXED_DT.as_secs_f32() * WORLD_TIME_SCALE);
        assert!(state.balls[0].position.distance_to(expected) < 6.0e-5);
    }

    #[test]
    fn benchmark_can_compare_exact_and_barnes_hut_gravity() {
        let base = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Classic,
            gravity: PizzaGravityModel::Exact,
            workload: PizzaBenchmarkWorkload::Sparse,
            ball_count: 300,
        };
        let mut exact =
            PizzaScenario::init(PizzaConfig::benchmark(base, PizzaBounds::default()), 0xA11A);
        let mut approximate = PizzaScenario::init(
            PizzaConfig::benchmark(
                PizzaBenchmarkConfig {
                    gravity: PizzaGravityModel::Fast,
                    ..base
                },
                PizzaBounds::default(),
            ),
            0xA11A,
        );

        let exact_metrics = apply_gravity_to_classic(&mut exact);
        let approximate_metrics = apply_gravity_to_classic(&mut approximate);

        assert_eq!(exact_metrics.approximations, 0);
        assert_eq!(exact_metrics.exact_interactions, 300 * 299 / 2);
        assert!(approximate_metrics.approximations > 0);
        assert!(approximate_metrics.applied_sources < exact_metrics.applied_sources);
        assert!(
            approximate
                .balls
                .iter()
                .all(|ball| ball.velocity.x.is_finite() && ball.velocity.y.is_finite())
        );
    }

    #[test]
    fn normal_play_bounds_gravity_between_overlapping_centers() {
        // Overlapping fragments can bring two centers this close together.
        let positions = [Vec2::new(30.0, 15.0), Vec2::new(30.0 + 1.56e-4, 15.0)];
        let mut normal = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            7,
        );
        for position in positions {
            let ball = normal.allocate_ball(position, 0.18, Color::WHITE);
            normal.push_ball(ball);
        }
        apply_gravity_to_physics(&mut normal);
        normal.sync_from_rapier();

        // The legacy benchmark keeps its point-mass workload.
        let mut benchmark = PizzaScenario::init(
            PizzaConfig::benchmark(
                PizzaBenchmarkConfig {
                    backend: PizzaPhysicsBackend::Classic,
                    gravity: PizzaGravityModel::Fast,
                    workload: PizzaBenchmarkWorkload::Sparse,
                    ball_count: 2,
                },
                PizzaBounds::default(),
            ),
            7,
        );
        for (ball, position) in benchmark.balls.iter_mut().zip(positions) {
            ball.position = position;
            ball.radius = 0.18;
            ball.velocity = Vec2::ZERO;
        }
        apply_gravity_to_classic(&mut benchmark);

        for ball in &normal.balls {
            assert!(ball.velocity.length() < 6.0e-4, "{:?}", ball.velocity);
        }
        for ball in &benchmark.balls {
            assert!(ball.velocity.length() > 6_000.0, "{:?}", ball.velocity);
        }
    }

    #[test]
    fn rapier_benchmark_steps_and_reports_contacts() {
        let benchmark = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Rapier,
            gravity: PizzaGravityModel::Fast,
            workload: PizzaBenchmarkWorkload::Dense,
            ball_count: 64,
        };
        let mut state = PizzaScenario::init(
            PizzaConfig::benchmark(benchmark, PizzaBounds::default()),
            17,
        );

        let mut maximum_contact_pairs = 0;
        for _ in 0..5 {
            step(&mut state, &[]);
            maximum_contact_pairs =
                maximum_contact_pairs.max(state.benchmark_counts().contact_pairs);
        }

        let counts = state.benchmark_counts();
        assert_eq!(counts.balls, 64);
        assert_eq!(counts.active_bodies, 64);
        assert!(maximum_contact_pairs > 0);
        assert!(
            state
                .balls
                .iter()
                .all(|ball| ball.position.x.is_finite() && ball.position.y.is_finite())
        );
    }

    #[test]
    fn controlled_churn_replaces_three_quarters_without_changing_population() {
        let benchmark = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Rapier,
            gravity: PizzaGravityModel::Fast,
            workload: PizzaBenchmarkWorkload::Churn,
            ball_count: 40,
        };
        let mut state = PizzaScenario::init(
            PizzaConfig::benchmark(benchmark, PizzaBounds::default()),
            19,
        );
        let initial_ids = state.balls.iter().map(|ball| ball.id).collect::<Vec<_>>();
        for _ in 0..=BENCHMARK_CHURN_INTERVAL_TICKS {
            step(&mut state, &[]);
        }

        assert_eq!(state.balls.len(), 40);
        assert_eq!(state.last_step_metrics.removed, 30);
        assert_eq!(state.last_step_metrics.added, 30);
        assert!(
            state
                .balls
                .iter()
                .any(|ball| !initial_ids.contains(&ball.id))
        );
    }

    #[test]
    fn benchmark_frame_identifies_the_visible_workload() {
        let benchmark = PizzaBenchmarkConfig {
            backend: PizzaPhysicsBackend::Rapier,
            gravity: PizzaGravityModel::Fast,
            workload: PizzaBenchmarkWorkload::Dense,
            ball_count: 12,
        };
        let state =
            PizzaScenario::init(PizzaConfig::benchmark(benchmark, PizzaBounds::default()), 5);
        let frame = PizzaScenario::render_frame(&state);
        assert!(
            frame
                .layers
                .iter()
                .flat_map(|layer| &layer.primitives)
                .any(|primitive| matches!(
                    primitive,
                    RenderPrimitive::Text(text)
                        if text
                            .text
                            .contains("rapier + barnes-hut-fast | dense | 12 balls")
                ))
        );
    }

    #[test]
    fn multiple_hands_hold_move_and_fling_separate_balls_without_stealing() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            23,
        );

        // Hand 0 (pointer) creates and holds ball A; Hand 1 (controller) creates and holds ball B.
        step(&mut state, &[pointer(12.0, 15.0, PointerPhase::Press)]);
        assert_eq!(state.balls.len(), 1);
        let ball_a = state.held_ball_id.unwrap();

        let h1_grab = PizzaAction::Hand(PizzaHandAction::Controller {
            hand: 1,
            move_x: 0.0,
            move_y: 0.0,
            grab: true,
        })
        .encode();
        step(&mut state, &[h1_grab]);
        assert_eq!(state.balls.len(), 2);
        let ball_b = state.hands.get(&1).unwrap().held_ball_id.unwrap();
        assert_ne!(ball_a, ball_b);
        assert!(state.is_ball_held(ball_a));
        assert!(state.is_ball_held(ball_b));

        // Hand 2 trying to grab ball A directly cannot steal it or spawn inside it.
        let pos_a = state
            .balls
            .iter()
            .find(|b| b.id == ball_a)
            .unwrap()
            .position;
        let h2_steal = PizzaAction::Hand(PizzaHandAction::Pointer {
            hand: 2,
            position: pos_a,
            phase: PointerPhase::Press,
        })
        .encode();
        step(&mut state, &[h2_steal]);
        assert_eq!(state.balls.len(), 2);
        assert_eq!(state.hand_holding_ball(ball_a), Some(0));
        assert_eq!(state.hands.get(&2).unwrap().held_ball_id, None);

        // Hand 1 moves right while holding ball B and then releases to fling it.
        let h1_move = PizzaAction::Hand(PizzaHandAction::Controller {
            hand: 1,
            move_x: 1.0,
            move_y: 0.0,
            grab: true,
        })
        .encode();
        for _ in 0..8 {
            step(&mut state, &[h1_move.clone()]);
        }
        let h1_release = PizzaAction::Hand(PizzaHandAction::Controller {
            hand: 1,
            move_x: 0.0,
            move_y: 0.0,
            grab: false,
        })
        .encode();
        step(&mut state, &[h1_release]);
        let b_state = state.balls.iter().find(|b| b.id == ball_b).unwrap();
        assert!(!b_state.invincible);
        assert!(b_state.moving);
        assert!(b_state.velocity.x > 0.0);
        // Hand 0 still holds ball A undisturbed.
        assert_eq!(state.hand_holding_ball(ball_a), Some(0));
    }

    #[test]
    fn hand_disconnect_releases_without_fling_and_hides_cursor() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                desired_ball_count: 0,
                ..PizzaConfig::default()
            },
            29,
        );
        let grab = PizzaAction::Hand(PizzaHandAction::Controller {
            hand: 3,
            move_x: 1.0,
            move_y: 0.0,
            grab: true,
        })
        .encode();
        for _ in 0..5 {
            step(&mut state, &[grab.clone()]);
        }
        let held_id = state.hands.get(&3).unwrap().held_ball_id.unwrap();
        let frame_with_hand = PizzaScenario::render_frame(&state);
        assert!(
            frame_with_hand
                .layers
                .iter()
                .any(|layer| layer.z == HAND_LAYER && !layer.primitives.is_empty())
        );

        let disconnect = PizzaAction::Hand(PizzaHandAction::Disconnect { hand: 3 }).encode();
        step(&mut state, &[disconnect]);
        assert!(!state.hands.contains_key(&3));
        assert!(!state.is_ball_held(held_id));
        let ball = state.balls.iter().find(|b| b.id == held_id).unwrap();
        assert_eq!(ball.velocity, Vec2::ZERO);
        assert!(ball.moving);
    }

    #[test]
    fn locked_bounds_ignore_aspect_ratio_changes_for_shared_sandbox() {
        let mut state = PizzaScenario::init(
            PizzaConfig {
                bounds: PizzaBounds::from_aspect_ratio(4.0 / 3.0),
                ..PizzaConfig::default()
            },
            31,
        );
        let original = state.config.bounds;
        state.set_bounds_locked(true);
        state.set_aspect_ratio(16.0 / 9.0);
        assert_eq!(state.config.bounds, original);
        state.set_bounds_locked(false);
        state.set_aspect_ratio(16.0 / 9.0);
        assert_ne!(state.config.bounds, original);
    }

    #[test]
    fn hand_action_encoding_roundtrips_and_rejects_nonfinite_inputs() {
        let actions = [
            PizzaAction::Hand(PizzaHandAction::Pointer {
                hand: 2,
                position: Vec2::new(12.5, 24.25),
                phase: PointerPhase::Drag,
            }),
            PizzaAction::Hand(PizzaHandAction::Controller {
                hand: 4,
                move_x: -0.5,
                move_y: 0.75,
                grab: true,
            }),
            PizzaAction::Hand(PizzaHandAction::Disconnect { hand: 5 }),
        ];
        for action in actions {
            assert_eq!(PizzaAction::decode(&action.encode()), Some(action));
        }
        let nan_action = PizzaAction::Hand(PizzaHandAction::Pointer {
            hand: 1,
            position: Vec2::new(f32::NAN, 10.0),
            phase: PointerPhase::Press,
        })
        .encode();
        assert_eq!(PizzaAction::decode(&nan_action), None);
    }
}
