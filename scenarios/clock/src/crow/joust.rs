//! Modified NES *Joust* flight, energy, solid-digit bounce, and pecking
//! mechanics for a player- or brain-controlled Clock Crow (`crow_controls_v1`).
use engine_common::{
    ClockCrowPhase as Phase, ClockEventKind, ClockPlayerCrowState, brain_controls::CrowControls,
};
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};

use super::{
    body::{self, Bird, CELL_HALF_PITCH, RADIUS_PITCH},
    flight::DT,
};
use crate::{SegmentRepresentation, SegmentState, arena::ids::canonical, layout::Layout};

/// Total duration of one snappy Joust wingbeat stroke, in fixed 60 Hz ticks
/// (`0.20 s`, max 5.0 flaps/s).
pub(crate) const STROKE_TICKS: u8 = 12;
const STROKE_RAISE_TICKS: u8 = 1;
const STROKE_POWER_TICKS: u8 = 4;

/// Peak vertical flap impulse (`±1.0` vertical stick) in cell pitches/s.
/// At `pitch = 4.0 m`, this is `14.4 m/s` (`+7.2 m/s` for a neutral flap).
pub(crate) const MAX_FLAP_IMPULSE_PITCHES: f32 = 3.6;
/// Light vertical air drag (`1/s`) with zero artificial passive hover lift.
const VERTICAL_DRAG: f32 = 0.45;
/// CCD-safe vertical speed clamp in pitches/s (`36.0 m/s` at `pitch = 4.0 m`).
const MAX_VERTICAL_SPEED_PITCHES: f32 = 9.0;

/// Continuous horizontal air acceleration at full stick (`32.0 m/s²`).
const AIR_ACCEL_PITCHES: f32 = 8.0;
/// Maximum horizontal flight speed (`26.0 m/s`).
const AIR_MAX_SPEED_PITCHES: f32 = 6.5;
/// Gentle horizontal drag (`1/s`) while coasting with neutral `move_x`.
const AIR_COAST_DRAG: f32 = 0.65;

/// Ground/perch waddle top speed (`10.0 m/s`) and skid braking (`40.0 m/s²`).
const WALK_MAX_SPEED_PITCHES: f32 = 2.5;
const WALK_ACCEL_PITCHES: f32 = 10.0;

/// Duck-style grounded leg jump: full held apex height in cell pitches (`4.6 m`),
/// early-release velocity cut factor (matching Duck's `JUMP_CUT_VELOCITY_SCALE`),
/// energy cost, and low-energy velocity floor (matching Duck's `0.65x`).
pub(crate) const JUMP_HEIGHT_PITCHES: f32 = 1.15;
const JUMP_CUT_VELOCITY_SCALE: f32 = 0.5;
pub(crate) const JUMP_ENERGY_COST: f32 = 0.08;
const JUMP_EXHAUSTED_VELOCITY_SCALE: f32 = 0.65;
/// Fall speed (in pitches/s) at which a crow that stepped off a ledge spreads
/// its wings into a glide even before its first midair flap.
const AUTO_GLIDE_FALL_PITCHES: f32 = 2.5;

/// Normalized flight energy regeneration rates (`1/s`).
/// Energy recovers while gliding between strokes or resting on a support,
/// never during an active wingbeat stroke.
pub(crate) const GLIDE_REGEN_PER_SEC: f32 = 0.50;
pub(crate) const PERCH_REGEN_PER_SEC: f32 = 0.65;
pub(crate) const WALK_REGEN_PER_SEC: f32 = 0.48;

/// Flap energy cost parameters: `cost(s) = FLAP_BASE_COST + FLAP_SCALE_COST * s²`.
/// Neutral (`s = 0.5`) costs `0.0825`; full Up/Down (`|s| = 1.0`) costs `0.18`
/// (`2.18×` neutral).
pub(crate) const FLAP_BASE_COST: f32 = 0.05;
pub(crate) const FLAP_SCALE_COST: f32 = 0.13;
/// Exhausted flutter floor as a fraction of neutral flap strength (`0.15 * 0.5`).
pub(crate) const EXHAUSTED_FLUTTER_FLOOR: f32 = 0.15;

/// Joust side/underside solid-contact bounce constants.
const BOUNCE_MIN_CLOSING_PITCHES: f32 = 0.5;
const BOUNCE_RESTITUTION: f32 = 0.55;
const BOUNCE_MIN_REBOUND_PITCHES: f32 = 0.8;

/// Grounded/perched and midair peck timings (in 60 Hz ticks).
const GROUND_PECK_ACTIVE_TICKS: u8 = 16;
const GROUND_PECK_COOLDOWN_TICKS: u8 = 22;
const MIDAIR_PECK_ACTIVE_TICKS: u8 = 12;
const MIDAIR_PECK_COOLDOWN_TICKS: u8 = 18;
const PECK_NUDGE_PITCHES: f32 = 1.6;

/// Solid digit compound friction (zero restitution so top landings stick cleanly).
const DIGIT_FRICTION: f32 = 0.65;

/// Biased vertical flap curve mapping continuous `flap_y ∈ [-1, 1]` to a signed
/// vertical force scale `s ∈ [-1, 1]`:
/// - `y = +1.0` → `+1.0` (strong power climb)
/// - `y =  0.0` → `+0.5` (gentle neutral Joust flap)
/// - `y = -1/3` → ` 0.0` (zero vertical thrust)
/// - `y = -1.0` → `-1.0` (full downward dive-flap, matching upward peak force)
pub(crate) fn biased_flap_scale(flap_y: f32) -> f32 {
    let y = flap_y.clamp(-1.0, 1.0);
    if y >= 0.0 {
        0.5 + 0.5 * y
    } else {
        0.5 + 1.5 * y
    }
}

/// Energy cost for a wingbeat of signed vertical scale `scale ∈ [-1, 1]`.
pub(crate) fn flap_energy_cost(scale: f32) -> f32 {
    let s = scale.clamp(-1.0, 1.0);
    FLAP_BASE_COST + FLAP_SCALE_COST * s * s
}

/// Computes the actual signed flap scale and energy spent for a requested flap
/// given the current normalized `energy ∈ [0, 1]`.
///
/// Full energy pays `cost` and yields `requested`. Low energy drains the
/// remainder and smoothly scales output down to a tired-flutter floor so
/// mashing on empty cannot out-climb gravity.
pub(crate) fn effective_flap_scale(requested: f32, energy: f32) -> (f32, f32) {
    let energy = energy.clamp(0.0, 1.0);
    let cost = flap_energy_cost(requested);
    if energy >= cost {
        return (requested, cost);
    }
    let ratio = (energy / cost).clamp(0.0, 1.0);
    let mag_req = requested.abs();
    if mag_req <= 1e-6 {
        return (0.0, energy);
    }
    let floor = (EXHAUSTED_FLUTTER_FLOOR * 0.5).min(mag_req);
    let mag = floor + (mag_req - floor) * ratio;
    (mag.copysign(requested), energy)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct JoustStroke {
    tick: u8,
    /// Total signed vertical velocity impulse delivered across powered ticks.
    impulse_y: f32,
    /// Visual wing sweep amplitude in `0.2..=1.0`.
    amplitude: f32,
    /// True when the flap pushes downward (`impulse_y < 0`), folding into a stoop.
    dive: bool,
}

impl JoustStroke {
    fn power_weight(power_index: u8) -> f32 {
        let mut sum = 0.0;
        let mut i = 0;
        while i < STROKE_POWER_TICKS {
            let phase = std::f32::consts::PI * (f32::from(i) + 0.5) / f32::from(STROKE_POWER_TICKS);
            sum += libm::sinf(phase);
            i += 1;
        }
        let phase =
            std::f32::consts::PI * (f32::from(power_index) + 0.5) / f32::from(STROKE_POWER_TICKS);
        libm::sinf(phase) / sum
    }

    fn step(&mut self) -> (f32, f32, bool) {
        let tick = self.tick;
        self.tick += 1;
        let power_end = STROKE_RAISE_TICKS + STROKE_POWER_TICKS;
        let (delta_v, wing) = if tick < STROKE_RAISE_TICKS {
            let t = f32::from(tick + 1) / f32::from(STROKE_RAISE_TICKS);
            let wing = if self.dive {
                0.85 * self.amplitude * t
            } else {
                self.amplitude * t
            };
            (0.0, wing)
        } else if tick < power_end {
            let idx = tick - STROKE_RAISE_TICKS;
            let t = f32::from(idx + 1) / f32::from(STROKE_POWER_TICKS);
            let delta_v = self.impulse_y * Self::power_weight(idx);
            let wing = if self.dive {
                // Fold sharply upward/tucked during a downward dive-flap.
                self.amplitude * (0.85 - 0.35 * t)
            } else {
                self.amplitude * (1.0 - 2.0 * t)
            };
            (delta_v, wing)
        } else {
            let rec_ticks = STROKE_TICKS - power_end;
            let t = f32::from(tick - power_end + 1) / f32::from(rec_ticks);
            let wing = if self.dive {
                self.amplitude * 0.5 * (1.0 - t)
            } else {
                -self.amplitude * (1.0 - t)
            };
            (0.0, wing)
        };
        let done = self.tick >= STROKE_TICKS;
        (delta_v, wing, done)
    }
}

/// Fixed compound collider mirroring every anchored lit digit cell so a
/// controlled Joust crow can perch on tops and Joust-bounce off sides/undersides.
#[derive(Debug, Default)]
pub(crate) struct CrowDigits {
    cells: Vec<(Vec2, Vec2)>,
}

const CROW_DIGITS_ID: PhysicsId = PhysicsId::new(canonical::CROW_DIGITS.start);

impl CrowDigits {
    fn collect_cells(
        layout: Layout,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        world: &PhysicsWorld,
    ) -> Vec<(Vec2, Vec2)> {
        if matches!(
            event,
            Some(
                ClockEventKind::Falling
                    | ClockEventKind::Meltdown
                    | ClockEventKind::DigitSlide
                    | ClockEventKind::CellSwap
                    | ClockEventKind::Marquee
                    | ClockEventKind::Explosion
                    | ClockEventKind::Coins
            )
        ) {
            return Vec::new();
        }
        // Avoid duplicating solid faces owned by Aquarium, Tanks, or Snow.
        // Keep `CROW_DIGITS` alive alongside Spider (with `!SPIDER_BODY`
        // filtering) so neither Joust crows nor ducks ever lose digit support
        // when a spider enters or departs.
        let other_face_present = world
            .contains_entity(PhysicsId::new(canonical::AQUARIUM_DIGITS.start))
            || world.contains_entity(PhysicsId::new(canonical::TANKS_DIGITS.start))
            || world.contains_entity(PhysicsId::new(canonical::SNOW_DIGITS.start));
        if other_face_present {
            return Vec::new();
        }
        let half = Vec2::splat(layout.pitch * CELL_HALF_PITCH);
        let mut cells = Vec::new();
        for segment in segments
            .iter()
            .filter(|s| s.lit && s.representation == SegmentRepresentation::Anchored)
        {
            for cell in segment.cells() {
                let center = layout.cell_center(segment.id, cell);
                let bounds = (center - half, center + half);
                if !cells.contains(&bounds) {
                    cells.push(bounds);
                }
            }
        }
        cells
    }

    pub fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        crow_body: Bird,
    ) {
        self.synchronize_many(world, layout, segments, event, &[crow_body]);
    }

    pub fn synchronize_many(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        crow_bodies: &[Bird],
    ) {
        let next = Self::collect_cells(layout, segments, event, world);
        if self.cells == next {
            return;
        }
        let body = BodyId::new(CROW_DIGITS_ID, BodyRole::PRIMARY);
        if next.is_empty() {
            if world.contains_entity(CROW_DIGITS_ID) {
                world.remove_entity(CROW_DIGITS_ID);
            }
            self.cells.clear();
            return;
        }
        assert!(next.len() <= crate::fonts::MAX_DIGIT_CELLS);
        let colliders: Vec<_> = next
            .iter()
            .enumerate()
            .map(|(index, (min, max))| {
                let half = (*max - *min) * 0.5;
                let mut spec = ColliderSpec::cuboid(
                    ColliderId::new(CROW_DIGITS_ID, ColliderRole::PRIMARY, index as u16),
                    half.x,
                    half.y,
                );
                spec.local_position = (*min + *max) * 0.5;
                spec.friction = DIGIT_FRICTION;
                spec.restitution = 0.0;
                spec.collision_groups = crate::arena::CROW_PERCH_ALL;
                spec
            })
            .collect();
        if world.contains_entity(CROW_DIGITS_ID) {
            assert!(world.replace_colliders(body, ColliderRole::PRIMARY, &colliders));
        } else {
            assert!(world.insert_body(
                body,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..BodySpec::default()
                },
                &colliders,
            ));
        }
        self.cells = next;
        for &crow_body in crow_bodies {
            self.clear_overlap(world, layout, crow_body);
        }
    }

    /// If a clock reading rollover lights a cell over the crow's disc, shift
    /// the crow to the nearest clear side before stepping instead of letting
    /// solver penetration launch it.
    fn clear_overlap(&self, world: &mut PhysicsWorld, layout: Layout, crow_body: Bird) {
        let Some((feet, velocity)) = crow_body.motion(world) else {
            return;
        };
        let radius = layout.pitch * RADIUS_PITCH;
        let center = feet + Vec2::new(0.0, radius);
        let is_clear = |c: Vec2| {
            self.cells.iter().all(|(min, max)| {
                let near = Vec2::new(c.x.clamp(min.x, max.x), c.y.clamp(min.y, max.y));
                (c - near).length_squared() >= radius * radius
            })
        };
        if is_clear(center) {
            return;
        }
        let margin = radius + layout.pitch * 0.02;
        let left_bound = layout.bounds_min.x + layout.frame_width + radius;
        let right_bound = layout.bounds_max.x - layout.frame_width - radius;
        let bottom_bound = layout.floor_y + radius;
        let top_bound = layout.canopy_y - radius;
        let mut candidates: Vec<Vec2> = self
            .cells
            .iter()
            .flat_map(|(min, max)| {
                [
                    Vec2::new(center.x, max.y + margin),
                    Vec2::new(min.x - margin, center.y),
                    Vec2::new(max.x + margin, center.y),
                    Vec2::new(center.x, min.y - margin),
                ]
            })
            .filter(|c| {
                c.x >= left_bound
                    && c.x <= right_bound
                    && c.y >= bottom_bound
                    && c.y <= top_bound
                    && is_clear(*c)
            })
            .collect();
        candidates.sort_by(|a, b| {
            (*a - center)
                .length_squared()
                .total_cmp(&(*b - center).length_squared())
        });
        if let Some(next_center) = candidates.into_iter().next() {
            let next_feet = next_center - Vec2::new(0.0, radius);
            let _ = world.set_pose(crow_body.body_id(), next_feet, 0.0, true);
            crow_body.drive(world, velocity * 0.25);
        }
    }

    pub fn clear(&mut self, world: &mut PhysicsWorld) {
        if world.contains_entity(CROW_DIGITS_ID) {
            world.remove_entity(CROW_DIGITS_ID);
        }
        self.cells.clear();
    }
}

/// A player-controlled (and future brain-controlled) Clock Crow driven by
/// `crow_controls_v1` in the live Clock arena.
pub(crate) struct PlayerCrow {
    layout: Layout,
    session_id: u64,
    player: u8,
    body: Bird,
    digits: CrowDigits,
    pub phase: Phase,
    pub phase_tick: u64,
    pub age: u64,
    pub position: Vec2,
    pub velocity: Vec2,
    pub facing_right: bool,
    pub grounded: bool,
    pub energy: f32,
    controls: CrowControls,
    flap_prev: bool,
    flap_pending: bool,
    jump_cut_armed: bool,
    wings_open: bool,
    peck_prev: bool,
    peck_pending: bool,
    stroke: Option<JoustStroke>,
    peck_ticks_left: u8,
    peck_cooldown_left: u8,
    midair_peck: bool,
    pub wing: f32,
    pub jumps: u32,
    pub flaps: u32,
    pub pecks: u32,
    pub bounces: u32,
    pub on_snow: bool,
}

impl PlayerCrow {
    #[cfg(test)]
    pub(crate) fn set_test_air_velocity(&mut self, position: Vec2, velocity: Vec2) {
        self.position = position;
        self.velocity = velocity;
        self.grounded = false;
        self.phase = Phase::Flying;
    }

    pub fn new_with_standing(
        layout: Layout,
        session_id: u64,
        player: u8,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
        standing: Option<[Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT]>,
    ) -> Self {
        let candidates = super::perches_with_standing(layout, segments, event, standing);
        // Prefer spawning cleanly perched near the center of the top digit
        // silhouette; otherwise start hovering in clear upper airspace.
        let spawn_perch = candidates.iter().flatten().copied().min_by(|a, b| {
            let score = |p: super::Perch| p.feet.x.abs() - p.feet.y * 0.25;
            score(*a).total_cmp(&score(*b))
        });
        let (position, grounded) = match spawn_perch {
            Some(perch) => (perch.feet, true),
            None => (
                Vec2::new(
                    0.0,
                    (layout.pitch * 5.2).min(layout.canopy_y - layout.pitch * 2.0),
                ),
                false,
            ),
        };
        let gravity = crate::arena::gravity(layout);
        Self {
            layout,
            session_id,
            player,
            body: body::joust_crow(),
            digits: CrowDigits::default(),
            phase: if grounded {
                Phase::Perched
            } else {
                Phase::Flying
            },
            phase_tick: 0,
            age: 0,
            position,
            velocity: if grounded {
                Vec2::new(0.0, -gravity * DT)
            } else {
                Vec2::ZERO
            },
            facing_right: true,
            grounded,
            energy: 1.0,
            controls: CrowControls::default(),
            flap_prev: false,
            flap_pending: false,
            jump_cut_armed: false,
            wings_open: !grounded,
            peck_prev: false,
            peck_pending: false,
            stroke: None,
            peck_ticks_left: 0,
            peck_cooldown_left: 0,
            midair_peck: false,
            wing: 0.0,
            jumps: 0,
            flaps: 0,
            pecks: 0,
            bounces: 0,
            on_snow: false,
        }
    }

    pub(crate) fn new_member_at(
        layout: Layout,
        member: usize,
        position: Vec2,
        velocity: Vec2,
        grounded: bool,
        facing_right: bool,
    ) -> Self {
        let gravity = crate::arena::gravity(layout);
        Self {
            layout,
            session_id: 0,
            player: 0,
            body: body::joust_crow_member(member),
            digits: CrowDigits::default(),
            phase: if grounded {
                Phase::Perched
            } else {
                Phase::Flying
            },
            phase_tick: 0,
            age: 0,
            position,
            velocity: if grounded {
                Vec2::new(velocity.x, -gravity * DT)
            } else {
                velocity
            },
            facing_right,
            grounded,
            energy: 1.0,
            controls: CrowControls::default(),
            flap_prev: false,
            flap_pending: false,
            jump_cut_armed: false,
            wings_open: !grounded,
            peck_prev: false,
            peck_pending: false,
            stroke: None,
            peck_ticks_left: 0,
            peck_cooldown_left: 0,
            midair_peck: false,
            wing: 0.0,
            jumps: 0,
            flaps: 0,
            pecks: 0,
            bounces: 0,
            on_snow: false,
        }
    }

    pub fn session(&self) -> (u64, u8) {
        (self.session_id, self.player)
    }

    pub(super) fn body(&self) -> Bird {
        self.body
    }

    pub(super) fn stroke_ready(&self) -> bool {
        self.stroke.is_none()
    }

    pub(super) fn stroke_progress(&self) -> f32 {
        self.stroke
            .map_or(0.0, |s| f32::from(s.tick) / f32::from(STROKE_TICKS))
    }

    pub(super) fn wings_open(&self) -> bool {
        self.wings_open
    }

    pub(super) fn peck_ready(&self) -> bool {
        self.peck_cooldown_left == 0
    }

    pub(super) fn support_contact(
        &self,
        world: &PhysicsWorld,
    ) -> Option<engine_rapier::world::SurfaceContact> {
        if !self.grounded {
            return None;
        }
        let work = std::cell::Cell::new(64);
        let max_sep = self.layout.pitch * 0.30;
        world
            .surface_contacts_bounded(self.body.collider_id(), &work)
            .filter(|c| c.normal.y >= 0.55 && (c.normal_impulse > 0.0 || c.separation <= max_sep))
            .max_by(|a, b| a.normal.y.total_cmp(&b.normal.y))
    }

    pub(super) fn place_at(
        &mut self,
        world: &mut PhysicsWorld,
        feet: Vec2,
        grounded: bool,
        facing_right: bool,
    ) {
        let gravity = crate::arena::gravity(self.layout);
        self.position = feet;
        self.grounded = grounded;
        self.facing_right = facing_right;
        self.wings_open = !grounded;
        self.jump_cut_armed = false;
        self.stroke = None;
        self.velocity = if grounded {
            Vec2::new(0.0, -gravity * DT)
        } else {
            Vec2::ZERO
        };
        self.phase = if grounded {
            Phase::Perched
        } else {
            Phase::Flying
        };
        self.phase_tick = 0;
        let _ = world.set_pose(self.body.body_id(), feet, 0.0, true);
        self.body.drive(world, self.velocity);
    }

    pub(super) fn solid_cells(&self) -> &[(Vec2, Vec2)] {
        &self.digits.cells
    }

    pub fn set_controls(&mut self, controls: CrowControls) {
        if controls.flap && !self.flap_prev {
            self.flap_pending = true;
        }
        if controls.peck && !self.peck_prev {
            self.peck_pending = true;
        }
        self.flap_prev = controls.flap;
        self.peck_prev = controls.peck;
        self.controls = controls;
    }

    pub(crate) fn enter_body(&mut self, world: &mut PhysicsWorld) {
        self.body
            .insert(world, self.position, self.velocity, self.layout);
    }

    pub(crate) fn exit_body(&mut self, world: &mut PhysicsWorld) {
        self.body.remove(world);
    }

    pub(crate) fn drive_body(&mut self, world: &mut PhysicsWorld) {
        self.body.drive(world, self.velocity);
    }

    pub(crate) fn synchronize_body(&mut self, world: &PhysicsWorld) {
        if let Some((position, velocity)) = self.body.motion(world) {
            self.position = position;
            self.velocity = velocity;
        }
    }

    pub fn enter(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
    ) {
        self.body
            .insert(world, self.position, self.velocity, self.layout);
        self.digits
            .synchronize(world, self.layout, segments, event, self.body);
    }

    pub fn exit(&mut self, world: &mut PhysicsWorld) {
        self.digits.clear(world);
        self.body.remove(world);
    }

    /// Pre-step hook: keep solid digits aligned with the face and push the
    /// crow's chosen velocity into its dynamic body.
    pub fn drive(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
    ) {
        self.digits
            .synchronize(world, self.layout, segments, event, self.body);
        self.body.drive(world, self.velocity);
    }

    /// Zero-dt synchronization when the clock face changes while paused.
    pub fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        segments: &[SegmentState],
        event: Option<ClockEventKind>,
    ) {
        self.digits
            .synchronize(world, self.layout, segments, event, self.body);
        if let Some((position, velocity)) = self.body.motion(world) {
            self.position = position;
            self.velocity = velocity;
        }
    }

    /// Post-step tick: reads back contacts & motion, applies Joust solid-digit
    /// and frame bounces, updates energy, processes fresh-press flap & peck
    /// controls, and integrates gravity/drag/steering for the next tick.
    pub fn step(&mut self, world: &mut PhysicsWorld, event: Option<ClockEventKind>) {
        let pre_velocity = self.velocity;
        let gravity = crate::arena::gravity(self.layout);
        if let Some((position, velocity)) = self.body.motion(world) {
            self.position = position;
            self.velocity = velocity;
        }
        let footing = self.body.footing(world, gravity) && self.has_floor_contact(world);
        self.on_snow = matches!(
            event,
            Some(ClockEventKind::Snow | ClockEventKind::Evergreen)
        ) && self.body.on_snow(world);

        // Joust bounces off solid digit sides/undersides and the room frame.
        self.apply_solid_bounces(world, pre_velocity, footing);
        self.apply_room_bounds(world);

        self.grounded = footing && self.velocity.y <= self.layout.pitch * 0.4;
        if self.grounded {
            self.jump_cut_armed = false;
            self.wings_open = false;
        }
        self.age += 1;

        // Tick down active peck & cooldown timers.
        self.peck_ticks_left = self.peck_ticks_left.saturating_sub(1);
        self.peck_cooldown_left = self.peck_cooldown_left.saturating_sub(1);
        if self.peck_ticks_left == 0 {
            self.midair_peck = false;
        }

        // Consume fresh-press inputs for this tick (no hidden input queue).
        let flap_pressed = std::mem::take(&mut self.flap_pending);
        let peck_pressed = std::mem::take(&mut self.peck_pending);
        let mut jumped_this_tick = false;

        if flap_pressed {
            if self.grounded {
                // Grounded first press launches a crisp Duck-style leg jump
                // (wings stay folded; releasing and pressing again midair
                // enters Joust flap time).
                let full_speed =
                    libm::sqrtf(2.0 * gravity * (JUMP_HEIGHT_PITCHES * self.layout.pitch));
                let ratio = (self.energy / JUMP_ENERGY_COST).clamp(0.0, 1.0);
                let vel_scale =
                    JUMP_EXHAUSTED_VELOCITY_SCALE + (1.0 - JUMP_EXHAUSTED_VELOCITY_SCALE) * ratio;
                self.energy = (self.energy - JUMP_ENERGY_COST).max(0.0);
                self.velocity.y = full_speed * vel_scale;
                self.grounded = false;
                self.jump_cut_armed = true;
                self.wings_open = false;
                self.stroke = None;
                self.jumps += 1;
                jumped_this_tick = true;
                if !self.midair_peck {
                    self.peck_ticks_left = 0;
                }
            } else if self.stroke.is_none() {
                // Airborne fresh press after releasing the jump enters Joust
                // flap time, using the biased vertical stick curve.
                let flap_y = f32::from(self.controls.flap_y_milli) / 1000.0;
                let requested = biased_flap_scale(flap_y);
                let (actual_scale, spent) = effective_flap_scale(requested, self.energy);
                self.energy = (self.energy - spent).clamp(0.0, 1.0);
                let impulse_y = actual_scale * MAX_FLAP_IMPULSE_PITCHES * self.layout.pitch;
                let amplitude = actual_scale.abs().clamp(0.2, 1.0);
                self.stroke = Some(JoustStroke {
                    tick: 0,
                    impulse_y,
                    amplitude,
                    dive: actual_scale < 0.0,
                });
                self.wings_open = true;
                self.jump_cut_armed = false;
                self.flaps += 1;
            }
        }

        // Duck-style variable jump height: releasing the button early while
        // still ascending from a ground leg jump cuts upward velocity once.
        if self.jump_cut_armed && !jumped_this_tick {
            if self.velocity.y <= 0.0 {
                self.jump_cut_armed = false;
            } else if !self.controls.flap {
                self.velocity.y *= JUMP_CUT_VELOCITY_SCALE;
                self.jump_cut_armed = false;
            }
        }

        if peck_pressed && self.peck_cooldown_left == 0 {
            self.pecks += 1;
            if self.grounded {
                self.midair_peck = false;
                self.peck_ticks_left = GROUND_PECK_ACTIVE_TICKS;
                self.peck_cooldown_left = GROUND_PECK_COOLDOWN_TICKS;
            } else {
                self.midair_peck = true;
                self.peck_ticks_left = MIDAIR_PECK_ACTIVE_TICKS;
                self.peck_cooldown_left = MIDAIR_PECK_COOLDOWN_TICKS;
            }
            self.apply_beak_nudge(world);
        }

        // Regenerate energy only between wingbeat strokes (gliding or perched).
        if self.stroke.is_none() {
            let regen = if self.grounded {
                let walk_max = WALK_MAX_SPEED_PITCHES * self.layout.pitch;
                let walk_frac = (self.velocity.x.abs() / walk_max).clamp(0.0, 1.0);
                PERCH_REGEN_PER_SEC + (WALK_REGEN_PER_SEC - PERCH_REGEN_PER_SEC) * walk_frac
            } else {
                GLIDE_REGEN_PER_SEC
            };
            self.energy = (self.energy + regen * DT).min(1.0);
        }

        // Continuous horizontal steering (flight momentum or perch waddle/skid).
        let move_x = (f32::from(self.controls.move_x_milli) / 1000.0).clamp(-1.0, 1.0);
        if move_x.abs() > 0.05 {
            self.facing_right = move_x > 0.0;
        }
        if self.grounded {
            let max_walk = WALK_MAX_SPEED_PITCHES * self.layout.pitch;
            let target_vx = move_x * max_walk;
            let max_delta = WALK_ACCEL_PITCHES * self.layout.pitch * DT;
            let delta = (target_vx - self.velocity.x).clamp(-max_delta, max_delta);
            self.velocity.x += delta;
        } else {
            let max_air = AIR_MAX_SPEED_PITCHES * self.layout.pitch;
            if move_x.abs() > 1e-4 {
                let delta_x = move_x * AIR_ACCEL_PITCHES * self.layout.pitch * DT;
                // Preserve high external knockback momentum (e.g. a tank shell
                // hit) instead of clamping it down to `max_air` in a single
                // tick, applying consistent coast drag before opposing
                // countersteer so weak opposing input always slows faster than
                // neutral coasting.
                if self.velocity.x.abs() > max_air {
                    let prev_sign = self.velocity.x.signum();
                    self.velocity.x *= (1.0 - AIR_COAST_DRAG * DT).max(0.0);
                    if delta_x * prev_sign < 0.0 {
                        self.velocity.x += delta_x;
                    }
                } else {
                    self.velocity.x = (self.velocity.x + delta_x).clamp(-max_air, max_air);
                }
            } else {
                self.velocity.x *= (1.0 - AIR_COAST_DRAG * DT).max(0.0);
            }
        }

        // Apply active wingbeat impulse and wing pose.
        if let Some(mut stroke) = self.stroke {
            let (delta_vy, wing, done) = stroke.step();
            self.velocity.y += delta_vy;
            self.wing = wing;
            self.stroke = (!done).then_some(stroke);
        } else {
            // Smoothly settle wings to a natural glide when coasting.
            let target_wing = if self.grounded {
                0.0
            } else {
                (-self.velocity.y / (MAX_VERTICAL_SPEED_PITCHES * self.layout.pitch))
                    .clamp(-0.25, 0.35)
            };
            self.wing += (target_wing - self.wing) * 0.25;
        }

        // Integrate room gravity & vertical air drag (zero passive hover lift).
        if self.grounded {
            self.velocity.y = -gravity * DT;
        } else {
            self.velocity.y -= gravity * DT;
            self.velocity.y *= (1.0 - VERTICAL_DRAG * DT).max(0.0);
            let max_vy = MAX_VERTICAL_SPEED_PITCHES * self.layout.pitch;
            self.velocity.y = self.velocity.y.clamp(-max_vy, max_vy);
            if self.velocity.y < -AUTO_GLIDE_FALL_PITCHES * self.layout.pitch {
                self.wings_open = true;
            }
        }

        // Keep phase synchronized for rendering & diagnostics.
        let next_phase = if self.grounded && self.peck_ticks_left > 0 && !self.midair_peck {
            Phase::Pecking
        } else if self.grounded {
            Phase::Perched
        } else if self.wings_open || self.stroke.is_some() {
            Phase::Flying
        } else {
            Phase::Hopping
        };
        if next_phase == self.phase {
            self.phase_tick += 1;
        } else {
            self.phase = next_phase;
            self.phase_tick = 0;
        }
    }

    /// True when at least one active surface contact faces upward enough to
    /// hold the crow's feet (prevents vertical wall friction from registering
    /// as standing on a perch).
    fn has_floor_contact(&self, world: &PhysicsWorld) -> bool {
        let work = std::cell::Cell::new(64);
        let max_sep = self.layout.pitch * 0.30;
        world
            .surface_contacts_bounded(self.body.collider_id(), &work)
            .any(|c| c.normal.y >= 0.55 && (c.normal_impulse > 0.0 || c.separation <= max_sep))
    }

    fn apply_solid_bounces(&mut self, world: &PhysicsWorld, pre_velocity: Vec2, footing: bool) {
        if footing && pre_velocity.x.abs() < BOUNCE_MIN_CLOSING_PITCHES * self.layout.pitch {
            return;
        }
        let work = std::cell::Cell::new(64);
        let min_closing = BOUNCE_MIN_CLOSING_PITCHES * self.layout.pitch;
        let min_rebound = BOUNCE_MIN_REBOUND_PITCHES * self.layout.pitch;
        let max_sep = self.layout.pitch * 0.30;
        let mut strongest: Option<(Vec2, f32)> = None;
        for contact in world.surface_contacts_bounded(self.body.collider_id(), &work) {
            if contact.separation > max_sep {
                continue;
            }
            // Only bounce off contacts that actually pushed back or closed
            // flush (soft-CCD impacts carry solver impulse before separation
            // reaches zero).
            if contact.normal_impulse <= 0.0 && contact.separation > 0.05 {
                continue;
            }
            // Top landings (normal.y >= 0.45) stick cleanly; sides and
            // undersides bounce like Joust platforms.
            if contact.normal.y >= 0.45 {
                continue;
            }
            let closing = -pre_velocity.dot(contact.normal);
            if closing >= min_closing && strongest.is_none_or(|(_, best)| closing > best) {
                strongest = Some((contact.normal, closing));
            }
        }
        if let Some((normal, closing)) = strongest {
            let rebound = (closing * BOUNCE_RESTITUTION).max(min_rebound);
            let current_along = self.velocity.dot(normal);
            if current_along < rebound {
                self.velocity += normal * (rebound - current_along);
            }
            if normal.x.abs() > 0.5 && self.velocity.x.abs() > self.layout.pitch * 0.2 {
                self.facing_right = self.velocity.x > 0.0;
            }
            self.bounces += 1;
        }
    }

    fn apply_room_bounds(&mut self, world: &mut PhysicsWorld) {
        let radius = self.layout.pitch * RADIUS_PITCH;
        let left = self.layout.bounds_min.x + self.layout.frame_width + radius;
        let right = self.layout.bounds_max.x - self.layout.frame_width - radius;
        let top = self.layout.canopy_y - 2.0 * radius;
        let min_closing = BOUNCE_MIN_CLOSING_PITCHES * self.layout.pitch;
        let min_rebound = BOUNCE_MIN_REBOUND_PITCHES * self.layout.pitch;
        let mut clamped = false;

        if self.position.x < left {
            self.position.x = left;
            clamped = true;
            if self.velocity.x < 0.0 {
                let closing = -self.velocity.x;
                self.velocity.x = if closing >= min_closing {
                    self.bounces += 1;
                    self.facing_right = true;
                    (closing * BOUNCE_RESTITUTION).max(min_rebound)
                } else {
                    0.0
                };
            }
        } else if self.position.x > right {
            self.position.x = right;
            clamped = true;
            if self.velocity.x > 0.0 {
                let closing = self.velocity.x;
                self.velocity.x = if closing >= min_closing {
                    self.bounces += 1;
                    self.facing_right = false;
                    -(closing * BOUNCE_RESTITUTION).max(min_rebound)
                } else {
                    0.0
                };
            }
        }

        if self.position.y > top {
            self.position.y = top;
            clamped = true;
            if self.velocity.y > 0.0 {
                let closing = self.velocity.y;
                self.velocity.y = if closing >= min_closing {
                    self.bounces += 1;
                    -(closing * BOUNCE_RESTITUTION).max(min_rebound * 0.75)
                } else {
                    0.0
                };
            }
        }
        if clamped {
            let _ = world.set_pose(self.body.body_id(), self.position, 0.0, true);
        }
    }

    /// Gently nudges a nearby loose dynamic body (coins, snow, falling
    /// debris, or fixture balls) right in front of the beak when pecking.
    fn apply_beak_nudge(&self, world: &mut PhysicsWorld) {
        let dir = if self.facing_right { 1.0 } else { -1.0 };
        let beak = self.position
            + Vec2::new(
                dir * self.layout.pitch * 0.85,
                self.layout.pitch * if self.midair_peck { 0.55 } else { 0.25 },
            );
        let reach_sq = (self.layout.pitch * 0.75).powi(2);
        let nudgeable = |id: u64| {
            canonical::COIN_CELLS.contains(&id)
                || canonical::SNOW.contains(&id)
                || canonical::FALLING_SEGMENTS.contains(&id)
                || canonical::FIXTURE_BALLS.contains(&id)
        };
        let target = world
            .body_ids()
            .filter(|id| nudgeable(id.entity.value()))
            .filter_map(|id| {
                let motion = world.motion(id)?;
                let dist_sq = (motion.position - beak).length_squared();
                (dist_sq <= reach_sq).then_some((id, motion.linear_velocity, dist_sq))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((id, velocity, _)) = target {
            let kick = Vec2::new(
                dir * PECK_NUDGE_PITCHES * self.layout.pitch,
                0.55 * PECK_NUDGE_PITCHES * self.layout.pitch,
            );
            let _ = world.set_velocity(id, velocity + kick, 0.0, true);
        }
    }

    /// Overhead energy meter fraction (`None` while full, matching Duck).
    pub fn energy_meter(&self) -> Option<f32> {
        (self.energy < 0.999).then_some(self.energy)
    }

    /// True while grounded/perched and showing the downward `PECKING` pose.
    pub fn pecking_pose(&self) -> bool {
        !self.midair_peck && self.peck_ticks_left > 0
    }

    /// Forward head-bob / beak-jab lean in `0..=1` during a midair peck.
    pub fn lean(&self) -> f32 {
        if self.midair_peck && self.peck_ticks_left > 0 {
            let t = 1.0 - f32::from(self.peck_ticks_left) / f32::from(MIDAIR_PECK_ACTIVE_TICKS);
            libm::sinf(std::f32::consts::PI * t).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Wing pose while flying (`None` while perched or during a leg jump before
    /// the wings open into flight).
    pub fn wing_pose(&self) -> Option<f32> {
        (!self.grounded && (self.wings_open || self.stroke.is_some())).then_some(self.wing)
    }

    pub fn diagnostics(&self) -> ClockPlayerCrowState {
        ClockPlayerCrowState {
            session_id: self.session_id,
            player: self.player,
            phase: self.phase,
            phase_tick: self.phase_tick,
            move_x_milli: self.controls.move_x_milli,
            flap_y_milli: self.controls.flap_y_milli,
            flap_held: self.controls.flap,
            peck_held: self.controls.peck,
            facing_right: self.facing_right,
            grounded: self.grounded,
            energy_milli: (self.energy * 1000.0).round() as u16,
            position_milli: [self.position.x, self.position.y].map(|v| (v * 1000.0).round() as i32),
            velocity_milli: [self.velocity.x, self.velocity.y].map(|v| (v * 1000.0).round() as i32),
            jumps: self.jumps,
            flaps: self.flaps,
            pecks: self.pecks,
            bounces: self.bounces,
            stroke_ticks_left: self
                .stroke
                .map_or(0, |s| STROKE_TICKS.saturating_sub(s.tick)),
            peck_ticks_left: self.peck_ticks_left,
            midair_peck: self.midair_peck,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClockAction, ClockConfig, ClockCrowInput, ClockReading, ClockScenario, ClockState,
    };
    use engine_common::{ClockEventProfile, Scenario};
    use std::time::Duration;

    const TICK: Duration = Duration::from_nanos(16_666_667);

    fn crow_clock() -> (ClockState, u64) {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 4.0 / 3.0,
                event_profile: ClockEventProfile::Off,
                ..Default::default()
            },
            7,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 56).unwrap()),
                ClockAction::toggle_player_crow(1),
            ],
            Duration::ZERO,
        );
        let (session_id, player) = state.player_crow_session().expect("player crow spawned");
        assert_eq!(player, 1);
        (state, session_id)
    }

    fn send(
        state: &mut ClockState,
        session_id: u64,
        move_x_milli: i16,
        flap_y_milli: i16,
        flap: bool,
        peck: bool,
    ) {
        ClockScenario::step(
            state,
            &[ClockAction::player_crow_input(ClockCrowInput {
                session_id,
                player: 1,
                move_x_milli,
                flap_y_milli,
                flap,
                peck,
            })],
            TICK,
        );
    }

    #[test]
    fn biased_flap_curve_and_energy_costs_match_spec() {
        assert!((biased_flap_scale(1.0) - 1.0).abs() < 1e-6);
        assert!((biased_flap_scale(0.0) - 0.5).abs() < 1e-6);
        assert!(biased_flap_scale(-1.0 / 3.0).abs() < 1e-5);
        assert!((biased_flap_scale(-1.0) + 1.0).abs() < 1e-6);
        // Strictly monotonic across [-1, 1].
        let mut prev = biased_flap_scale(-1.0);
        for i in -99..=100 {
            let next = biased_flap_scale(i as f32 / 100.0);
            assert!(next >= prev);
            prev = next;
        }
        // Up+flap and Down+flap cost the same, and more than 2x neutral flap.
        let neutral = flap_energy_cost(biased_flap_scale(0.0));
        let up = flap_energy_cost(biased_flap_scale(1.0));
        let down = flap_energy_cost(biased_flap_scale(-1.0));
        assert!((up - down).abs() < 1e-6);
        assert!(
            up > neutral * 2.0,
            "up={up} should exceed 2x neutral={neutral}"
        );
    }

    #[test]
    fn continuous_neutral_cruise_is_energy_sustainable_indefinitely() {
        let (mut state, session) = crow_clock();
        // Take off with one Up+Flap so the crow is clearly airborne above digits.
        send(&mut state, session, 0, 1000, true, false);
        for _ in 0..14 {
            send(&mut state, session, 0, 0, false, false);
        }
        let start_y = state.player_crow_state().unwrap().position_milli[1];
        // Settle past the initial Up+Flap takeoff into steady 2.5 Hz neutral
        // cruise (tap every 24 ticks) for 10 seconds, and verify neutral flight
        // recharges and stays indefinitely sustainable.
        let mut cruise_min_energy = 1000u16;
        for tick in 0..600 {
            let flap = tick % 24 == 0;
            send(&mut state, session, 0, 0, flap, false);
            let diag = state.player_crow_state().unwrap();
            if tick >= 120 {
                cruise_min_energy = cruise_min_energy.min(diag.energy_milli);
            }
            assert!(
                !diag.grounded,
                "tick {tick}: cruising crow should stay airborne, y={}",
                diag.position_milli[1]
            );
        }
        let end = state.player_crow_state().unwrap();
        assert!(
            cruise_min_energy >= 850,
            "settled neutral cruise should stay sustainably energized, min={cruise_min_energy}"
        );
        assert!(
            end.energy_milli >= 910,
            "neutral cruise should recharge to high reserve, end={}",
            end.energy_milli
        );
        assert!(
            end.position_milli[1] >= start_y - 4_000,
            "neutral cruise should sustain altitude without sinking: start={start_y} end={}",
            end.position_milli[1]
        );
    }

    #[test]
    fn spam_up_flapping_drains_energy_and_exhausted_spam_cannot_climb() {
        let (mut state, session) = crow_clock();
        // Rapid max-cadence Up+Flap spam (every 12 ticks = 5 Hz).
        for tick in 0..140 {
            let flap = tick % usize::from(STROKE_TICKS) == 0;
            send(&mut state, session, 0, 1000, flap, false);
        }
        let drained = state.player_crow_state().unwrap();
        assert!(
            drained.energy_milli <= 20,
            "max-rate up+flap spam should empty energy, got {}",
            drained.energy_milli
        );
        // Continuing to mash at 5 Hz on empty must not gain net upward velocity.
        let y_before = drained.position_milli[1];
        for tick in 0..60 {
            let flap = tick % usize::from(STROKE_TICKS) == 0;
            send(&mut state, session, 0, 1000, flap, false);
        }
        let after_spam = state.player_crow_state().unwrap();
        assert!(
            after_spam.energy_milli <= 20,
            "spamming with zero glide time must not recharge, got {}",
            after_spam.energy_milli
        );
        assert!(
            after_spam.position_milli[1] <= y_before,
            "exhausted spam must not out-climb gravity: before={y_before} after={}",
            after_spam.position_milli[1]
        );
        // Gliding briefly restores stamina for crisp flapping again.
        for _ in 0..24 {
            send(&mut state, session, 0, 0, false, false);
        }
        assert!(
            state.player_crow_state().unwrap().energy_milli >= 150,
            "gliding between strokes must recharge energy"
        );
    }

    #[test]
    fn up_and_down_flap_deliver_equal_opposite_impulse_and_dive_tucks_wing() {
        let (mut up_state, up_session) = crow_clock();
        let (mut down_state, down_session) = crow_clock();
        // Lift both crows high into clear open air above the digits (full held
        // leg jump + one upward flap so a downward dive-flap won't hit a perch).
        for (state, session) in [(&mut up_state, up_session), (&mut down_state, down_session)] {
            for _ in 0..16 {
                send(state, session, 0, 0, true, false);
            }
            send(state, session, 0, 0, false, false);
            send(state, session, 0, 1000, true, false);
            for _ in 0..16 {
                send(state, session, 0, 0, false, false);
            }
            state.player_crow.as_mut().unwrap().energy = 1.0;
            state.player_crow.as_mut().unwrap().velocity = Vec2::ZERO;
        }
        // Trigger Up+Flap (+1000) vs Down+Flap (-1000) and run one full stroke.
        send(&mut up_state, up_session, 0, 1000, true, false);
        send(&mut down_state, down_session, 0, -1000, true, false);
        let mut dive_wing_peak = 0.0_f32;
        for _ in 0..(STROKE_TICKS - 1) {
            send(&mut up_state, up_session, 0, 1000, false, false);
            send(&mut down_state, down_session, 0, -1000, false, false);
            dive_wing_peak = dive_wing_peak.max(down_state.player_crow.as_ref().unwrap().wing);
        }
        let vy_up = up_state.player_crow.as_ref().unwrap().velocity.y;
        let vy_down = down_state.player_crow.as_ref().unwrap().velocity.y;
        // Both experience the exact same downward gravity + drag; compare against a no-flap baseline.
        let (mut coast_state, coast_session) = crow_clock();
        for _ in 0..16 {
            send(&mut coast_state, coast_session, 0, 0, true, false);
        }
        send(&mut coast_state, coast_session, 0, 0, false, false);
        send(&mut coast_state, coast_session, 0, 1000, true, false);
        for _ in 0..16 {
            send(&mut coast_state, coast_session, 0, 0, false, false);
        }
        coast_state.player_crow.as_mut().unwrap().energy = 1.0;
        coast_state.player_crow.as_mut().unwrap().velocity = Vec2::ZERO;
        for _ in 0..STROKE_TICKS {
            send(&mut coast_state, coast_session, 0, 0, false, false);
        }
        let vy_coast = coast_state.player_crow.as_ref().unwrap().velocity.y;
        let delta_up = vy_up - vy_coast;
        let delta_down = vy_coast - vy_down;
        assert!(
            delta_up > 10.0,
            "up flap should add strong lift: {delta_up}"
        );
        assert!(
            (delta_up - delta_down).abs() < 0.25,
            "up (+{delta_up}) and down (-{delta_down}) peak forces must match"
        );
        assert!(
            dive_wing_peak > 0.5,
            "downward dive-flap should fold/tuck wing upward: {dive_wing_peak}"
        );
    }

    #[test]
    fn continuous_horizontal_steering_and_no_auto_repeat_flap() {
        let (mut slow, s_slow) = crow_clock();
        let (mut fast, s_fast) = crow_clock();
        for (state, session) in [(&mut slow, s_slow), (&mut fast, s_fast)] {
            send(state, session, 0, 1000, true, false);
            for _ in 0..14 {
                send(state, session, 0, 0, false, false);
            }
        }
        // Hold flap continuously while steering at 40% vs 100%.
        for _ in 0..20 {
            send(&mut slow, s_slow, 400, 0, true, false);
            send(&mut fast, s_fast, 1000, 0, true, false);
        }
        let d_slow = slow.player_crow_state().unwrap();
        let d_fast = fast.player_crow_state().unwrap();
        assert_eq!(d_slow.jumps, 1, "initial takeoff is a leg jump");
        assert_eq!(d_slow.flaps, 1, "holding flap midair must not auto-repeat");
        assert!(
            d_slow.velocity_milli[0] > 0 && d_fast.velocity_milli[0] > d_slow.velocity_milli[0] * 2,
            "continuous move_x should scale analog speed: slow={} fast={}",
            d_slow.velocity_milli[0],
            d_fast.velocity_milli[0]
        );
    }

    #[test]
    fn ground_press_jumps_like_duck_then_release_and_repress_enters_flap_time() {
        let (mut held_state, held_session) = crow_clock();
        let (mut short_state, short_session) = crow_clock();
        let base_y = held_state.player_crow_state().unwrap().position_milli[1];

        // First press on perch triggers a leg jump (wings folded, Phase::Hopping,
        // zero wingbeats). Holding the button must NOT auto-flap.
        send(&mut held_state, held_session, 0, 0, true, false);
        send(&mut short_state, short_session, 0, 0, true, false);
        let jump_start = held_state.player_crow_state().unwrap();
        assert_eq!(jump_start.jumps, 1);
        assert_eq!(jump_start.flaps, 0);
        assert_eq!(jump_start.phase, Phase::Hopping);
        assert!(
            held_state
                .player_crow
                .as_ref()
                .unwrap()
                .wing_pose()
                .is_none()
        );

        // Short hop releases immediately; full jump holds through ascent.
        let mut held_peak = base_y;
        let mut short_peak = base_y;
        for _ in 0..35 {
            send(&mut held_state, held_session, 0, 0, true, false);
            send(&mut short_state, short_session, 0, 0, false, false);
            let h = held_state.player_crow_state().unwrap();
            let s = short_state.player_crow_state().unwrap();
            held_peak = held_peak.max(h.position_milli[1]);
            short_peak = short_peak.max(s.position_milli[1]);
            assert_eq!(h.flaps, 0, "holding ground jump must never auto-flap");
        }
        assert!(
            held_peak - base_y > (short_peak - base_y) * 2,
            "releasing jump early should produce a Duck-style short hop: held={} short={}",
            held_peak - base_y,
            short_peak - base_y
        );

        // Now release and press again midair -> immediately enters Joust flap time!
        send(&mut held_state, held_session, 0, 0, false, false);
        send(&mut held_state, held_session, 0, 1000, true, false);
        let flapping = held_state.player_crow_state().unwrap();
        assert_eq!(flapping.jumps, 1);
        assert_eq!(
            flapping.flaps, 1,
            "re-pressing after release enters flap time"
        );
        assert_eq!(flapping.phase, Phase::Flying);
        assert!(
            held_state
                .player_crow
                .as_ref()
                .unwrap()
                .wing_pose()
                .is_some()
        );
    }

    #[test]
    fn ground_and_midair_peck_both_trigger_expected_poses() {
        let (mut state, session) = crow_clock();
        // Grounded/perched peck.
        send(&mut state, session, 0, 0, false, true);
        let perched = state.player_crow_state().unwrap();
        assert_eq!(perched.pecks, 1);
        assert!(!perched.midair_peck);
        assert_eq!(perched.phase, Phase::Pecking);
        assert!(state.player_crow.as_ref().unwrap().pecking_pose());

        // Let cooldown finish, jump off the perch, enter flight with a flap,
        // and peck midair.
        for _ in 0..25 {
            send(&mut state, session, 0, 0, false, false);
        }
        send(&mut state, session, 0, 0, true, false);
        send(&mut state, session, 0, 0, false, false);
        send(&mut state, session, 0, 1000, true, false);
        for _ in 0..4 {
            send(&mut state, session, 0, 0, false, false);
        }
        send(&mut state, session, 0, 0, false, true);
        let air = state.player_crow_state().unwrap();
        assert_eq!(air.pecks, 2);
        assert!(air.midair_peck);
        assert!(!state.player_crow.as_ref().unwrap().pecking_pose());
        assert!(
            state.player_crow.as_ref().unwrap().wing_pose().is_some(),
            "wings remain visible during midair peck"
        );
        // Midair peck drives a readable forward head-bob lean.
        let mut peak_lean = 0.0_f32;
        for _ in 0..MIDAIR_PECK_ACTIVE_TICKS {
            peak_lean = peak_lean.max(state.player_crow.as_ref().unwrap().lean());
            send(&mut state, session, 0, 0, false, false);
        }
        assert!(peak_lean > 0.7, "midair peck should head-bob: {peak_lean}");
    }

    #[test]
    fn solid_digit_side_impact_triggers_joust_bounce() {
        let (mut state, session) = crow_clock();
        // Place the crow just left of digit 2's solid vertical bar at face mid-height
        // and fly rapidly right into the side of the digit.
        let layout = Layout::new(state.aspect_ratio());
        let first_cell = state
            .player_crow
            .as_ref()
            .unwrap()
            .digits
            .cells
            .iter()
            .copied()
            .find(|(min, _)| min.x > 0.0)
            .expect("lit digit cells present");
        let start_feet = Vec2::new(
            first_cell.0.x - layout.pitch * 1.4,
            (first_cell.0.y + first_cell.1.y) * 0.5 - layout.pitch * RADIUS_PITCH,
        );
        {
            let world = state.arena.held_mut(crate::arena::Owner::Crow).unwrap();
            let crow = state.player_crow.as_mut().unwrap();
            crow.position = start_feet;
            crow.velocity = Vec2::new(layout.pitch * 5.0, 0.0);
            crow.grounded = false;
            let _ = world.set_pose(crow.body.body_id(), start_feet, 0.0, true);
            crow.body.drive(world, crow.velocity);
        }
        let mut saw_bounce = false;
        for _ in 0..20 {
            send(&mut state, session, 1000, 0, false, false);
            let diag = state.player_crow_state().unwrap();
            if diag.bounces > 0 && diag.velocity_milli[0] < 0 {
                saw_bounce = true;
                break;
            }
        }
        assert!(
            saw_bounce,
            "striking a solid digit side should Joust-bounce horizontally"
        );
    }

    #[test]
    fn player_crow_action_codec_render_and_arena_cleanup() {
        let input = ClockCrowInput {
            session_id: 9,
            player: 2,
            move_x_milli: -625,
            flap_y_milli: -1000,
            flap: true,
            peck: true,
        };
        let encoded = ClockAction::player_crow_input(input);
        assert_eq!(
            ClockAction::decode(&encoded),
            Some(ClockAction::PlayerCrowInput(input))
        );
        let invalid = ClockAction::player_crow_input(ClockCrowInput {
            move_x_milli: 1500,
            ..input
        });
        assert_eq!(ClockAction::decode(&invalid), None);

        let (mut state, session) = crow_clock();
        assert!(state.arena.holds(crate::arena::Owner::Crow));
        let full_frame = ClockScenario::render_frame(&state);
        assert!(full_frame.layers.iter().any(|l| !l.primitives.is_empty()));
        assert!(state.player_crow.as_ref().unwrap().energy_meter().is_none());

        // Burn stamina and confirm energy meter renders.
        send(&mut state, session, 0, 1000, true, false);
        assert!(state.player_crow.as_ref().unwrap().energy_meter().is_some());
        let tired_frame = ClockScenario::render_frame(&state);
        let prim_count = |f: &engine_common::RenderFrame| -> usize {
            f.layers.iter().map(|l| l.primitives.len()).sum()
        };
        assert!(
            prim_count(&tired_frame) > prim_count(&full_frame),
            "energy meter should add overhead bar primitives while below 1.0"
        );

        // Toggle off cleanly removes body, CROW_DIGITS, and arena ownership.
        ClockScenario::step(
            &mut state,
            &[ClockAction::toggle_player_crow(1)],
            Duration::ZERO,
        );
        assert!(!state.has_player_crow());
        assert!(!state.arena.holds(crate::arena::Owner::Crow));
    }
}
