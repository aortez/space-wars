//! A bounded, event-local obstacle course. The round body is physical; the
//! upright pixel character is presentation. Rigid side doors share the world.

pub(crate) mod arena;
mod controller;
#[cfg(test)]
mod courses_2d_tests;
#[cfg(test)]
mod debris_tests;
mod drain;
pub mod episode;
#[cfg(test)]
mod exit_tests;
#[cfg(test)]
mod flap_tests;
pub(crate) mod flaps;
mod flow;
pub(crate) mod ledge;
#[cfg(test)]
mod ledge_tests;
#[cfg(test)]
mod movement_tests;
pub(crate) mod planner;
#[cfg(test)]
mod platform_tests;
mod player_control;
#[cfg(test)]
mod player_ledge_tests;
mod polar;
mod responsive;
#[cfg(test)]
mod responsive_tests;
mod shared;
pub mod swim_lesson;
pub mod water_transfer;
pub(crate) use shared::{end_lease, leased_terrain, prepare_vacant, synchronize_vacant_digits};
#[cfg(test)]
mod takeover_tests;
mod terrain;
pub(crate) use terrain::ArenaTerrain;
#[cfg(test)]
mod test_duck;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use test_duck::TestDuck;
#[cfg(test)]
pub(crate) mod trace;
mod view;
pub(crate) use view::DuckView;
#[cfg(test)]
mod water_tests;

#[cfg(test)]
pub(crate) use controller::PACE_PULL;
use controller::{Controller, CourseContext};
// The actuator the chess duck walks with as well.
pub(crate) use controller::{Command, Gait, Movement, Observation};
use engine_common::{ClockDuckNavigationState, ClockDuckOutcome, ClockDuckState};
use engine_core::Vec2;
use engine_rapier::buoyancy::{BuoyancyConfig, BuoyancyReport, BuoyantBody, BuoyantMaterial};
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld, PhysicsWorldConfig,
};
#[cfg(test)]
use engine_water::WaterWorld;
use engine_water::{Pool, immersion::HullShape};
use player_control::PlayerControl;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::EventPhase;
// Imported by name: `arena` already denotes this module's own course geometry.
use crate::arena::{ClockArena, Owner, PanelAuthority, ids::canonical};
use crate::floor::responsive::ResponsiveFloor;
use crate::layout::Layout;

/// How long a visit lasts at most, and how long into it its exit appears: 35
/// and 20 seconds at the duck's full pace, and 1.95 times as long at the pace
/// it keeps at the room's pull on the three displays.
pub const DUCK_TICKS: u64 = 68 * 60;
const EXIT_DELAY_TICKS: u64 = 39 * 60;
const OPENING_TICKS: u64 = 36;
/// How long the entrance stays open once the duck is in, and how long a flap
/// takes to close or the exit to open, in ticks at the duck's full pace. The
/// duck's stunts at its doors are timed to them, so they keep its pace.
const DOOR_HOLD_TICKS: u32 = 20;
const DOOR_SWING_TICKS: u32 = 24;
const RESET_TICKS: u64 = 30;
pub(crate) const DT: f32 = 1.0 / 60.0;
const DUCK_ENTITY: PhysicsId = PhysicsId::new(canonical::DUCK.start);
const DUCK_BODY: BodyId = BodyId::new(DUCK_ENTITY, BodyRole::PRIMARY);
pub(crate) const DUCK_COLLIDER: ColliderId = ColliderId::new(DUCK_ENTITY, ColliderRole::PRIMARY, 0);
const DUCK_DENSITY: f32 = 0.45;
const PLAYER_EXIT_DELAY_TICKS: u64 = 44;
// One third of the dry actuator's acceleration. Water drag sets the eventual
// relative speed; enough authority to paddle against ordinary course runoff.
const PADDLE_ACCELERATION: f32 = 2.0;

#[derive(Clone, Copy)]
pub(super) struct WallContact {
    /// Outward horizontal wall normal (`-1.0` or `+1.0`) in world/screen X.
    pub normal_x: f32,
    /// Wall surface velocity in world/screen coordinates.
    pub velocity: Vec2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Obstacle {
    pub start: f32,
    pub end: f32,
    /// Zero is the pit; positive heights are solid hurdles.
    pub height: f32,
}

/// What a visit's tick did before the arena's step, which decides what it does
/// after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisitStep {
    /// The doors are opening, and the character appears after the step that
    /// finishes them.
    Opening,
    /// The character drove itself, or a ledge moved it.
    Running { ledge_driven: bool },
    /// No character moves: the visit is resetting while its doors close.
    Idle,
}

/// Identity carried by a duck that crossed in from another Clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuckVisitor {
    /// Home Clock station name (where the duck set out from).
    pub home: String,
    /// Visit token linking outbound and return crossings.
    pub visit_id: u64,
    /// True when the duck is returning home rather than visiting away.
    pub returning: bool,
    /// Deterministic scarf color index derived from `home`.
    pub scarf: u8,
}

/// Incoming crossing delivered to `ClockState::admit_visiting_duck`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuckTraveler {
    pub visit_id: u64,
    pub home: String,
    pub from: String,
    pub returning: bool,
    pub exited_right: bool,
    pub profile: engine_common::ClockDuckJumpProfile,
    pub scarf: u8,
}

/// Outbound crossing or early end emitted by a departing duck visit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DuckDeparture {
    /// The duck walked out through a hinged side door (`exited_right` = right wall).
    Exited {
        exited_right: bool,
        profile: engine_common::ClockDuckJumpProfile,
        visitor: Option<DuckVisitor>,
    },
    /// A visiting duck from another Clock ended without walking out a side door.
    Ended { visitor: DuckVisitor },
}

pub(crate) struct DuckEvent {
    pub phase: EventPhase,
    pub phase_tick: u64,
    pub tick: u64,
    // The terrain's frame, copied because the character reads it on nearly
    // every line. It changes only with the terrain's, through `adopt_frame`.
    pub layout: Layout,
    pub width: f32,
    pub radius: f32,
    /// Fixed entrance-side course mirroring, not the runner's current facing.
    pub direction: f32,
    pub(crate) terrain: ArenaTerrain,
    spawn_motion: Option<(Vec2, Vec2)>,
    // A physical event can lease the arena across entry, dismissal and exit.
    // It owns its bodies; the visit must remove only the character on reset.
    arena_claimed: bool,
    // An existing floor must not disappear while the new entrance door opens.
    // Joining a fading event restores its opacity smoothly, not in one frame.
    entry_arena_opacity: Option<f32>,
    buoyant: Option<BuoyantBody>,
    water_report: BuoyancyReport,
    paddling: bool,
    movement: Movement,
    controller: Controller,
    jumps: u32,
    wall_jumps: u32,
    wall_slide_ticks: u32,
    wall_sliding: bool,
    /// Unified regenerating organism energy in `[0.0, 1.0]` shared across
    /// running, jumping, wall-jumping, and ledge hanging.
    energy: f32,
    outcome: Option<ClockDuckOutcome>,
    player: Option<PlayerControl>,
    flaps: flaps::Flaps,
    /// Entrance/exit openness for 2D magic door portals (`[0..1]`).
    pub(super) portal_openness: [f32; 2],
    /// Active waypoint index into `terrain.course.waypoints` on 2D portal courses.
    pub(super) active_waypoint: usize,
    ledge: ledge::Ledge,
    visitor: Option<DuckVisitor>,
    departure_reported: bool,
}

impl DuckEvent {
    #[cfg(test)]
    pub fn new_player(
        layout: Layout,
        seed: u64,
        pattern: Option<engine_common::ClockDuckCoursePattern>,
        session_id: u64,
        seat: u8,
    ) -> Self {
        Self::new_player_with_display(layout, seed, pattern, None, session_id, seat)
    }

    pub(crate) fn new_player_with_display(
        layout: Layout,
        seed: u64,
        pattern: Option<engine_common::ClockDuckCoursePattern>,
        display: Option<crate::digits::DisplaySnapshot>,
        session_id: u64,
        seat: u8,
    ) -> Self {
        Self::with_player(
            Self::new_course_with_display(layout, seed, pattern, display),
            session_id,
            seat,
        )
    }

    fn with_player(mut scene: Self, session_id: u64, seat: u8) -> Self {
        scene.player = Some(PlayerControl::new(
            Some((session_id, seat)),
            1.0,
            OPENING_TICKS + PLAYER_EXIT_DELAY_TICKS,
            &scene.movement,
        ));
        scene
    }

    /// Whether a player could take this visit over now: it is an automatic or
    /// neural-brain visit, and it has not begun to reset. A resetting visit has
    /// already removed its actor.
    pub fn can_take_control(&self) -> bool {
        self.player_session().is_none() && self.phase != EventPhase::Resetting
    }

    pub fn is_brain_controlled(&self) -> bool {
        self.player.is_some() && self.player_session().is_none()
    }

    /// Hands an automatic duck visit over to an external neural controller
    /// without altering the actor, course, or physics clock.
    pub fn enable_brain_control(&mut self, world: Option<&mut PhysicsWorld>) -> bool {
        if self.player.is_some() || self.phase == EventPhase::Resetting {
            return false;
        }
        self.clear_ledge_command();
        self.stop_automatic_ledge();
        self.stop_flap_detour();
        if !self.ledge_attached() {
            self.energy = 1.0;
        }
        let exit_at_tick = (self.tick + PLAYER_EXIT_DELAY_TICKS).clamp(
            OPENING_TICKS + PLAYER_EXIT_DELAY_TICKS,
            OPENING_TICKS + EXIT_DELAY_TICKS,
        );
        self.player = Some(PlayerControl::new(
            None,
            self.controller.facing(),
            exit_at_tick,
            &self.movement,
        ));
        if let Some(world) = world {
            self.sync_room_walls(world);
        }
        true
    }

    /// Change the command source, never the actor, course or physics clock.
    /// A resetting visit has already removed its actor and cannot be taken over.
    pub fn take_control(
        &mut self,
        world: Option<&mut PhysicsWorld>,
        session_id: u64,
        seat: u8,
    ) -> bool {
        if !self.can_take_control() {
            return false;
        }
        if let Some(existing) = &mut self.player {
            existing.session = Some((session_id, seat));
            existing.move_milli = 0;
            existing.run_held = false;
            existing.dive_held = false;
            existing.jump_held = false;
            existing.jump_pending = false;
            if let Some(world) = world {
                self.sync_room_walls(world);
            }
            return true;
        }
        self.clear_ledge_command();
        self.stop_automatic_ledge();
        self.stop_flap_detour();
        if !self.ledge_attached() {
            self.energy = 1.0;
        }
        // Keep an open exit open. Otherwise give the player a short delay before
        // its normal opening animation, without changing the current phase.
        let exit_at_tick = (self.tick + PLAYER_EXIT_DELAY_TICKS).clamp(
            OPENING_TICKS + PLAYER_EXIT_DELAY_TICKS,
            OPENING_TICKS + EXIT_DELAY_TICKS,
        );
        self.player = Some(PlayerControl::new(
            Some((session_id, seat)),
            self.controller.facing(),
            exit_at_tick,
            &self.movement,
        ));
        if let Some(world) = world {
            self.sync_room_walls(world);
        }
        true
    }

    pub fn player_session(&self) -> Option<(u64, u8)> {
        self.player.as_ref().and_then(|p| p.session)
    }

    pub fn dive_meter(&self) -> Option<(f32, bool)> {
        let player = self.player.as_ref()?;
        let full = self.movement.ticks(player_control::DIVE_TICKS);
        (player.dive_ticks_left < full).then_some((
            player.dive_ticks_left as f32 / full as f32,
            player.dive_recharging,
        ))
    }

    /// Remaining regenerating organism energy in `[0.0, 1.0]`.
    pub fn energy_fraction(&self) -> f32 {
        self.energy.clamp(0.0, 1.0)
    }

    /// Live read-only post-step immersion fraction (`0.0..=1.0`) measured
    /// directly against `pools` at the duck's current physics pose so water
    /// vision and immersion never desync by a tick at the waterline.
    pub(super) fn submerged_fraction(
        &self,
        world: &PhysicsWorld,
        pools: &[engine_water::Pool],
    ) -> f32 {
        self.buoyant
            .as_ref()
            .map_or(0.0, |hull| hull.submerged_fraction(world, pools))
    }

    /// Pace-adjusted remaining dive budget (`0.0..=1.0`) and recharge lockout flag.
    pub(super) fn dive_reserve_state(&self) -> (f32, bool) {
        let Some(player) = &self.player else {
            return (1.0, false);
        };
        let full = self.movement.ticks(player_control::DIVE_TICKS).max(1) as f32;
        (
            (player.dive_ticks_left as f32 / full).clamp(0.0, 1.0),
            player.dive_recharging,
        )
    }

    /// A person's or a brain's energy while it is less than full.
    pub fn energy_meter(&self) -> Option<f32> {
        let energy = self.energy_fraction();
        (self.player.is_some() && energy < 1.0).then_some(energy)
    }

    pub fn adopt_course(&mut self, geometry: &arena::CourseGeometry) {
        assert_eq!(self.tick, 0);
        assert!(self.player.is_some());
        self.terrain.layout = geometry.layout;
        self.terrain.width = geometry.width;
        self.terrain.radius = geometry.radius;
        self.terrain.direction = geometry.direction;
        self.terrain.course = Some(geometry.course.clone());
        self.terrain.digits_face = geometry.digits_face;
        self.terrain.course_body_slots.clear();
        self.adopt_frame();
        self.fit_movement();
    }

    #[cfg(test)]
    pub fn set_player_input(&mut self, move_milli: i16, jump: bool, run: bool, dive: bool) {
        self.set_controls(engine_common::brain_controls::CreatureControls {
            move_milli,
            jump,
            run,
            dive,
        });
    }

    pub fn set_controls(&mut self, controls: engine_common::brain_controls::CreatureControls) {
        if self.phase == EventPhase::Resetting {
            return;
        }
        let Some(player) = &mut self.player else {
            return;
        };
        player.move_milli = controls.move_milli.clamp(-1000, 1000);
        player.run_held = controls.run;
        player.dive_held = controls.dive;
        // No buffered landing jump or opening-phase jump. A new press must
        // happen while running; holding the button never becomes auto-hop.
        player.jump_pending |= controls.jump
            && !player.jump_held
            && matches!(self.phase, EventPhase::Running | EventPhase::Exiting);
        player.jump_held = controls.jump;
    }

    pub fn dismiss_player(&mut self, world: Option<&mut PhysicsWorld>) {
        if self.player.is_some() && self.phase != EventPhase::Resetting {
            self.reset(world, ClockDuckOutcome::Dismissed);
        }
    }

    pub fn player_diagnostics(
        &self,
        world: Option<&PhysicsWorld>,
    ) -> Option<engine_common::ClockPlayerDuckState> {
        let player = self.player.as_ref()?;
        let (session_id, seat) = player.session?;
        Some(engine_common::ClockPlayerDuckState {
            session_id,
            player: seat,
            phase: self.phase.as_str().into(),
            phase_tick: self.phase_tick,
            move_milli: player.move_milli,
            jump_held: player.jump_held,
            run_held: player.run_held,
            dive_held: player.dive_held,
            swim_strokes: player.swim_strokes,
            swim_cooldown_ticks: player.next_swim_tick.saturating_sub(self.tick) as u32,
            dive_ticks_left: player.dive_ticks_left,
            dive_recharging: player.dive_recharging,
            facing_right: self.facing() * self.direction > 0.0,
            floor_open_milli: self
                .terrain
                .responsive_floor
                .as_ref()
                .map(|f| (f.opening * 1000.0).round() as u32),
            submerged_milli: (self.water_report.submerged_fraction * 1000.0).round() as u32,
            velocity_milli: world.and_then(|w| w.motion(DUCK_BODY)).map(|m| {
                [
                    (m.linear_velocity.x * 1000.0).round() as i32,
                    (m.linear_velocity.y * 1000.0).round() as i32,
                ]
            }),
            duck: self.diagnostics(world),
        })
    }

    #[cfg(test)]
    pub fn new_platforms(layout: Layout, seed: u64) -> Self {
        Self::new_course(
            layout,
            seed,
            Some(engine_common::ClockDuckCoursePattern::Platforms),
        )
    }

    pub fn new_course(
        layout: Layout,
        seed: u64,
        pattern: Option<engine_common::ClockDuckCoursePattern>,
    ) -> Self {
        Self::new_course_with_display(layout, seed, pattern, None)
    }

    pub(crate) fn new_course_with_display(
        layout: Layout,
        seed: u64,
        pattern: Option<engine_common::ClockDuckCoursePattern>,
        display: Option<crate::digits::DisplaySnapshot>,
    ) -> Self {
        let mut event = Self::new(layout, seed);
        let course = planner::Course::varied_for_layout(
            layout,
            event.width,
            event.radius,
            seed,
            pattern,
            display,
        );
        if course.pattern == engine_common::ClockDuckCoursePattern::Digits {
            // Physical digit colliders must always stay un-mirrored so they match
            // the rendered left-to-right clock face.
            event.face(1.0);
            let face = display.unwrap_or(crate::digits::DisplaySnapshot {
                font: engine_common::ClockFont::Classic,
                digits: [Some(1), Some(2), Some(3), Some(4)],
                colon_lit: true,
                meridiem: None,
            });
            event.terrain.digits_face = Some((face.font, face.digits));
        }
        event.terrain.course = Some(course);
        event
    }

    /// Synchronizes an active physical `Digits` course with a new live Clock
    /// `display` (minute rollover, `--:--` unknown time, or font rotation).
    ///
    /// Returns `true` when course colliders were updated. Works both when the
    /// visit owns the arena directly and when a non-segment-holding shared
    /// event (Snow, Aquarium, Coins, Rain) shares the physical arena. No-op
    /// for non-`Digits` visits, resetting visits, responsive/drain floors, or
    /// ordinary second ticks where only the colon blinks.
    pub(crate) fn synchronize_digits(
        &mut self,
        display: crate::digits::DisplaySnapshot,
        arena: &mut ClockArena,
        soil: Option<&mut crate::grass::SoilHabitat>,
    ) -> bool {
        let Some(prev_face) = self.terrain.digits_face else {
            return false;
        };
        let next_face = (display.font, display.digits);
        if prev_face == next_face
            || self.phase == EventPhase::Resetting
            || self.terrain.responsive_floor.is_some()
            || self.terrain.drain_floor.is_some()
        {
            return false;
        }
        let Some(old_course) = self.terrain.course.as_ref() else {
            return false;
        };
        if old_course.pattern != engine_common::ClockDuckCoursePattern::Digits {
            return false;
        }
        self.terrain.digits_face = Some(next_face);

        let spawned = self.phase != EventPhase::Opening;
        let duck_local = arena
            .world()
            .filter(|_| arena.holds(Owner::Visit))
            .and_then(|world| self.position(world))
            .map(|p| (p.x, p.y - self.layout.floor_y));
        let seed = self.terrain.seed.wrapping_add(
            self.terrain
                .course_revision
                .wrapping_add(1)
                .wrapping_mul(0x9E37_79B9),
        );
        let new_course = planner::courses_2d::update_digits_course(
            old_course,
            self.layout,
            self.width,
            self.radius,
            display,
            self.active_waypoint,
            spawned,
            duck_local,
            seed,
        );
        let old_surfaces = old_course.surfaces.clone();
        let old_slots = if self.terrain.course_body_slots.len() == old_surfaces.len() {
            self.terrain.course_body_slots.clone()
        } else {
            (0..old_surfaces.len()).collect()
        };
        let new_surfaces = new_course.surfaces.clone();

        self.terrain.course = Some(new_course);
        self.terrain.course_revision = self.terrain.course_revision.wrapping_add(1);
        self.terrain.synchronize_soil(soil);
        self.controller.invalidate_course_plan();

        if arena.holds(Owner::Visit)
            && let Some(world) = arena.world_mut()
        {
            self.terrain.replace_course_bodies(world, &old_surfaces);
            self.reconcile_course_change(&old_surfaces, &old_slots, &new_surfaces);
            self.unembed_from_course(world, &new_surfaces);
            if self.ledge_facing().is_none()
                && let Some(course) = self.terrain.course.as_ref()
                && let Some(pos) = self.position(world)
                && let Some((ex, ey)) = planner::courses_2d::sealed_digit_escape(
                    course,
                    self.layout,
                    self.width,
                    self.radius,
                    pos.x,
                    pos.y - self.layout.floor_y,
                )
            {
                let world_pos = self.physics_position(Vec2::new(ex, self.layout.floor_y + ey));
                let _ = world.set_pose(DUCK_BODY, world_pos, 0.0, true);
            }
        } else {
            self.reconcile_course_change(&old_surfaces, &old_slots, &new_surfaces);
        }
        true
    }

    /// Gently nudges the duck clear if a newly introduced digit bar or wooden
    /// plank materialized overlapping its hull during a live minute rollover or
    /// font change. Checks every non-floor solid and commits only strictly
    /// clear poses.
    fn unembed_from_course(&self, world: &mut PhysicsWorld, surfaces: &[planner::Surface]) {
        let Some(pos) = self.position(world) else {
            return;
        };
        let r = self.radius;
        let orig_lx = pos.x;
        let orig_ly = pos.y - self.layout.floor_y;
        let min_x = self.layout.frame_width + r * 1.05;
        let max_x = self.width - self.layout.frame_width - r * 1.05;
        let min_y = r * 1.02;
        let max_y = (self.layout.canopy_y - self.layout.floor_y) - r * 1.05;

        let overlaps_slab = |x: f32, y: f32, s: planner::Surface| -> bool {
            let bot = s.bottom.unwrap_or(-100.0);
            let cx = x.clamp(s.start, s.end);
            let cy = y.clamp(bot, s.height);
            let dx = x - cx;
            let dy = y - cy;
            dx * dx + dy * dy < (r * 0.98) * (r * 0.98)
        };
        let overlaps_any =
            |x: f32, y: f32| surfaces.iter().skip(1).any(|&s| overlaps_slab(x, y, s));

        if !overlaps_any(orig_lx, orig_ly) {
            return;
        }
        let in_bounds = |x: f32, y: f32| x >= min_x && x <= max_x && y >= min_y && y <= max_y;

        // 1. Check cardinal and corner clearances around every overlapping slab
        //    (both digit bars and newly introduced wooden planks), rejecting any
        //    candidate that still overlaps another solid.
        let mut best: Option<(f32, f32, f32)> = None;
        for &hit in surfaces
            .iter()
            .skip(1)
            .filter(|&&s| overlaps_slab(orig_lx, orig_ly, s))
        {
            let bot = hit.bottom.unwrap_or(0.0);
            let mid_y = 0.5 * (bot + hit.height);
            let top_y = hit.height + r * 1.08;
            let bot_y = bot - r * 1.08;
            let left_x = hit.start - r * 1.08;
            let right_x = hit.end + r * 1.08;
            let clamped_x = orig_lx.clamp(min_x, max_x);
            let candidates = [
                (clamped_x, top_y),
                (clamped_x, bot_y),
                (left_x, orig_ly),
                (right_x, orig_ly),
                (left_x, top_y),
                (right_x, top_y),
                (left_x, bot_y),
                (right_x, bot_y),
            ];
            for (cx, cy) in candidates {
                if !in_bounds(cx, cy) || overlaps_any(cx, cy) {
                    continue;
                }
                let d = ((cx - orig_lx).powi(2) + (cy - orig_ly).powi(2)).sqrt();
                let score = if orig_ly >= mid_y && cy > hit.height {
                    d * 0.75
                } else {
                    d
                };
                if best.is_none_or(|(bs, _, _)| score < bs) {
                    best = Some((score, cx, cy));
                }
            }
        }

        // 2. If simultaneous overlaps blocked every adjacent exit, search
        //    expanding deterministic grid rings (0.5r step) for the nearest
        //    strictly clear pose.
        if best.is_none() {
            let step = r * 0.5;
            for ring in 1_i32..=24 {
                for dy in -ring..=ring {
                    for dx in -ring..=ring {
                        if dx.abs().max(dy.abs()) != ring {
                            continue;
                        }
                        let cx = orig_lx + dx as f32 * step;
                        let cy = orig_ly + dy as f32 * step;
                        if !in_bounds(cx, cy) || overlaps_any(cx, cy) {
                            continue;
                        }
                        let d = ((cx - orig_lx).powi(2) + (cy - orig_ly).powi(2)).sqrt();
                        let score = if cy >= orig_ly { d * 0.9 } else { d };
                        if best.is_none_or(|(bs, _, _)| score < bs) {
                            best = Some((score, cx, cy));
                        }
                    }
                }
                if best.is_some() {
                    break;
                }
            }
        }

        if let Some((_, nx, ny)) = best {
            debug_assert!(!overlaps_any(nx, ny));
            let world_pos = self.physics_position(Vec2::new(nx, self.layout.floor_y + ny));
            let _ = world.set_pose(DUCK_BODY, world_pos, 0.0, true);
        }
    }

    /// Move as a duck of this frame does. A player's duck, new to it, has a
    /// full dive at its pace.
    fn fit_movement(&mut self) {
        self.movement = Movement::new(self.width, self.radius, crate::arena::gravity(self.layout));
        let full = self.movement.ticks(player_control::DIVE_TICKS);
        if let Some(player) = &mut self.player {
            player.dive_ticks_left = full;
        }
    }

    /// Copy the terrain's frame into the character's.
    fn adopt_frame(&mut self) {
        self.layout = self.terrain.layout;
        self.width = self.terrain.width;
        self.radius = self.terrain.radius;
        self.direction = self.terrain.direction;
    }

    /// Mirror the terrain and the character together, as a seed choosing the
    /// other entrance would have. Only before the world exists.
    pub fn face(&mut self, direction: f32) {
        self.terrain.direction = direction;
        self.adopt_frame();
    }

    pub fn new(layout: Layout, seed: u64) -> Self {
        Self::on_terrain(ArenaTerrain::new(layout, seed))
    }

    /// A character about to enter `terrain`, which may already be in a world.
    fn on_terrain(terrain: ArenaTerrain) -> Self {
        Self {
            phase: EventPhase::Opening,
            phase_tick: 0,
            tick: 0,
            layout: terrain.layout,
            width: terrain.width,
            radius: terrain.radius,
            direction: terrain.direction,
            movement: Movement::new(
                terrain.width,
                terrain.radius,
                crate::arena::gravity(terrain.layout),
            ),
            terrain,
            arena_claimed: false,
            entry_arena_opacity: None,
            buoyant: None,
            water_report: BuoyancyReport::default(),
            paddling: false,
            spawn_motion: None,
            controller: Controller::new(),
            jumps: 0,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            energy: 1.0,
            outcome: None,
            player: None,
            flaps: flaps::Flaps::default(),
            portal_openness: [0.0; 2],
            active_waypoint: 0,
            ledge: ledge::Ledge::default(),
            visitor: None,
            departure_reported: false,
        }
    }

    pub fn set_visitor(&mut self, visitor: DuckVisitor) {
        self.visitor = Some(visitor);
    }

    pub fn visitor(&self) -> Option<&DuckVisitor> {
        self.visitor.as_ref()
    }

    /// True once a departed duck's course has faded out and both hinged doors have closed,
    /// even if the automatic visit's fixed outer envelope has not yet reached `DUCK_TICKS`.
    pub fn is_clear_for_arrival(&self) -> bool {
        self.phase == EventPhase::Resetting
            && self.course_opacity() <= 0.0
            && self.door_panels().iter().all(Option::is_none)
    }

    pub fn take_departure(&mut self) -> Option<DuckDeparture> {
        if self.departure_reported {
            return None;
        }
        let outcome = self.outcome?;
        if outcome == ClockDuckOutcome::Exited && !self.uses_portals() {
            self.departure_reported = true;
            return Some(DuckDeparture::Exited {
                exited_right: self.direction > 0.0,
                profile: self.controller.profile,
                visitor: self.visitor.clone(),
            });
        }
        if let Some(visitor) = self.visitor.clone() {
            self.departure_reported = true;
            return Some(DuckDeparture::Ended { visitor });
        }
        None
    }

    pub fn take_forced_end_departure(&mut self) -> Option<DuckDeparture> {
        if self.departure_reported {
            return None;
        }
        let visitor = self.visitor.clone()?;
        self.departure_reported = true;
        Some(DuckDeparture::Ended { visitor })
    }

    pub fn uses_portals(&self) -> bool {
        self.terrain
            .course
            .as_ref()
            .is_some_and(|c| c.portals.is_some())
    }

    pub fn active_waypoint(&self) -> usize {
        self.active_waypoint
    }

    /// Current 2D portal course objective: `(surface, x)` of the active
    /// waypoint, or the exit portal once all waypoints are claimed.
    pub fn portal_target(&self) -> Option<(usize, f32)> {
        let course = self.terrain.course.as_ref()?;
        let portals = course.portals?;
        if let Some(wp) = course.waypoints.get(self.active_waypoint) {
            Some((wp.surface, wp.x))
        } else {
            Some((portals.exit.surface, portals.exit.x))
        }
    }

    /// World-space position of the active 2D portal/waypoint target.
    pub fn portal_goal_world(&self) -> Option<Vec2> {
        let course = self.terrain.course.as_ref()?;
        let (surface, x) = self.portal_target()?;
        let top = self.layout.floor_y + course.surfaces.get(surface)?.height;
        Some(self.render_position(Vec2::new(x, top + self.radius * 1.5)))
    }

    /// The visit builds the arena on its first step, or when an event claims
    /// it first, and holds it as its owner. When residents already keep the
    /// world, the visit brings its terrain into theirs instead.
    fn ensure_world<'w>(&self, arena: &'w mut ClockArena) -> &'w mut PhysicsWorld {
        if arena.holds(Owner::Visit) {
            return arena.world_mut().unwrap();
        }
        debug_assert_eq!(
            (self.width, self.radius, self.direction),
            (
                self.terrain.width,
                self.terrain.radius,
                self.terrain.direction
            ),
            "a character stands in its terrain's frame"
        );
        // One dynamic character and at most two rigid, kinematic door flaps.
        let count = self
            .terrain
            .course
            .as_ref()
            .map_or(5, |course| course.surfaces.len() + 1);
        let count = if self.terrain.responsive_floor.is_some() {
            4 + usize::from(self.player.is_some()) * 2
        } else if self.uses_portals() || self.player.is_some() {
            count + 2
        } else {
            count
        };
        let world = if arena.idle() {
            let config = crate::arena::mechanics_config(self.layout);
            arena.build(Owner::Visit, PhysicsWorld::new(config))
        } else {
            arena.claim(Owner::Visit)
        };
        // The duck moves at the room's pull, which every arena world has.
        debug_assert_eq!(world.gravity().y, -self.movement.gravity);
        world.reserve(count + 2, count + 2, 0);
        self.terrain.insert_bodies(world);
        if self.uses_portals() || self.player.is_some() {
            self.sync_room_walls(world);
        }
        world
    }

    /// Opens a brain's exit from this tick on. It has no timer: its episode
    /// opens it once the duck has been to the far wall and back.
    pub(crate) fn open_exit(&mut self) {
        let tick = self.tick;
        if let Some(player) = self.player.as_mut().filter(|p| p.session.is_none()) {
            player.exit_at_tick = player.exit_at_tick.min(tick);
        }
    }

    /// Insert or reconcile both edge walls with this visit's current direction
    /// and exit state. Drain-joined Falling visits keep Falling's standalone
    /// bar-containment walls untouched.
    pub(super) fn sync_room_walls(&self, world: &mut PhysicsWorld) {
        if self.terrain.drain_floor.is_some() {
            return;
        }
        self.sync_edge_wall(
            world,
            PhysicsId::new(canonical::ENTRANCE_WALL.start),
            self.layout.frame_width * 0.5,
            false,
        );
        self.sync_edge_wall(
            world,
            PhysicsId::new(canonical::FAR_WALL.start),
            self.width - self.layout.frame_width * 0.5,
            !self.uses_portals() && self.exit_visible(),
        );
    }

    /// Insert or update an edge wall at course-frame `x` matching the visible
    /// wooden frame thickness. When `open_doorway` is true, only the lintel
    /// above the exit doorway remains solid.
    fn sync_edge_wall(
        &self,
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        x: f32,
        open_doorway: bool,
    ) {
        let id = BodyId::new(entity, BodyRole::PRIMARY);
        let collider_id = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let top = self.layout.bounds_max.y;
        let height = top - self.layout.bounds_min.y;
        let middle = (self.layout.bounds_min.y + top) * 0.5;
        let half_width = self.layout.frame_width * 0.5;
        let position = self.physics_position(Vec2::new(x, middle));
        let (half_extents, local_offset) = if open_doorway {
            let lintel = self.doorway_top(self.width);
            (
                Vec2::new(half_width, (top - lintel) * 0.5),
                Vec2::new(0.0, (top + lintel) * 0.5 - middle),
            )
        } else {
            (Vec2::new(half_width, height * 0.5), Vec2::ZERO)
        };
        if world.motion(id).is_some() {
            assert!(world.set_pose(id, position, 0.0, false));
            assert!(world.set_cuboid(collider_id, half_extents, local_offset));
            return;
        }
        let mut wall = ColliderSpec::cuboid(collider_id, half_extents.x, half_extents.y);
        wall.local_position = local_offset;
        wall.friction = 0.0;
        wall.collision_groups = crate::arena::FRAME;
        assert!(world.insert_body(
            id,
            BodySpec {
                kind: BodyKind::Fixed,
                position,
                ..BodySpec::default()
            },
            &[wall],
        ));
    }

    /// Open a player or brain visit's far wall at its doorway. The wall above
    /// the door stays, so the only way out is through the door, under its open flap.
    fn open_far_doorway(&self, world: &mut PhysicsWorld) {
        if self.terrain.drain_floor.is_some() {
            return;
        }
        let entity = PhysicsId::new(canonical::FAR_WALL.start);
        if world
            .motion(BodyId::new(entity, BodyRole::PRIMARY))
            .is_none()
        {
            return;
        }
        self.sync_edge_wall(
            world,
            entity,
            self.width - self.layout.frame_width * 0.5,
            true,
        );
    }

    fn spawn(&mut self, arena: &mut ClockArena) {
        let world = self.ensure_world(arena);
        let (position, linear_velocity) = self
            .spawn_motion
            .take()
            .unwrap_or_else(|| (self.terrain.spawn_position(), Vec2::ZERO));
        let spec = BodySpec {
            position,
            linear_velocity,
            can_sleep: false,
            ccd_enabled: true,
            ..BodySpec::default()
        };
        // Both command sources use the same hull and mass. Taking over never
        // replaces a collider or changes density; dry bots do no water queries.
        self.buoyant = Some(
            BuoyantBody::insert_with_material(
                world,
                DUCK_ENTITY,
                spec,
                HullShape::Circle {
                    radius: self.radius,
                },
                BuoyantMaterial {
                    density: DUCK_DENSITY,
                    friction: 0.0,
                    restitution: 0.0,
                },
            )
            .expect("one bounded duck hull"),
        );
    }

    // Physics always uses screen/world coordinates, regardless of who supplies
    // commands. Planning and movement observations stay entrance-relative.
    fn physics_position(&self, p: Vec2) -> Vec2 {
        self.render_position(p)
    }

    pub fn position(&self, world: &PhysicsWorld) -> Option<Vec2> {
        world.motion(DUCK_BODY).map(|motion| {
            Vec2::new(
                motion.position.x * self.direction + self.width * 0.5,
                motion.position.y,
            )
        })
    }

    /// `ticks` at the duck's full pace, at its pace, as the visit counts them.
    fn paced(&self, ticks: u32) -> u64 {
        u64::from(self.movement.ticks(ticks))
    }

    /// A contact that directly holds the duck up (`normal.y > 0.7`), or the
    /// upward contact of a physically supporting wedge: two opposing contacts
    /// pinning the duck from either side whose combined normal cone has
    /// positive upward support against gravity and that are actually arresting
    /// its downward motion. Single walls, bare corners, vertical chimneys,
    /// departing surfaces, falling speculative contacts, and downward ceiling
    /// pinches do not count as ground.
    pub(super) fn support_contact(
        &self,
        world: &PhysicsWorld,
    ) -> Option<engine_rapier::world::SurfaceContact> {
        if self.ledge_attached() {
            return None;
        }
        const WEDGE_MIN_UP: f32 = 0.02;
        let max_sep = self.radius * 0.05;
        let wedge_touch_sep = self.radius * 0.01;
        let duck_motion = world.motion(DUCK_BODY);
        let duck_vel = duck_motion.map_or(Vec2::ZERO, |motion| motion.linear_velocity);
        let sep_vel_tol = self.radius * 0.1;
        let max_fall_speed = self.radius * 0.5;
        let mut best_right: Option<(f32, engine_rapier::world::SurfaceContact)> = None;
        let mut best_left: Option<(f32, engine_rapier::world::SurfaceContact)> = None;
        for contact in world.surface_contacts(DUCK_COLLIDER) {
            if !contact.impulses_enabled || contact.separation > max_sep {
                continue;
            }
            if contact.normal.y > 0.7 {
                return Some(contact);
            }
            let rel_n = duck_motion.map_or_else(
                || (duck_vel - contact.velocity).dot(contact.normal),
                |motion| Self::contact_rel_normal_vel(motion, contact, contact.velocity),
            );
            if rel_n > sep_vel_tol {
                continue;
            }
            // Speculative contacts beyond tiny solver jitter only participate
            // when the duck is actually closing on them, never when receding or
            // hovering between departing bodies.
            if contact.separation > wedge_touch_sep && rel_n >= -sep_vel_tol {
                continue;
            }
            // Two contacts with n1.x > 0 and n2.x < 0 support gravity above
            // WEDGE_MIN_UP iff (n1.x * n2.y - n2.x * n1.y) / (n1.x - n2.x) > WEDGE_MIN_UP,
            // which separates into (n1.y - min) / n1.x + (n2.y - min) / (-n2.x) > 0.
            if contact.normal.x > 0.1 {
                let score = (contact.normal.y - WEDGE_MIN_UP) / contact.normal.x;
                if best_right.is_none_or(|(best, _)| score > best) {
                    best_right = Some((score, contact));
                }
            } else if contact.normal.x < -0.1 {
                let score = (contact.normal.y - WEDGE_MIN_UP) / -contact.normal.x;
                if best_left.is_none_or(|(best, _)| score > best) {
                    best_left = Some((score, contact));
                }
            }
        }
        let (right_score, right) = best_right?;
        let (left_score, left) = best_left?;
        if right_score + left_score <= 0.0 {
            return None;
        }
        // Require the wedge pair to actually arrest vertical motion relative to
        // the supporting surfaces so a duck plummeting past a gap's lips via
        // speculative contacts cannot midair-jump.
        let denom = right.normal.x - left.normal.x;
        let support_vy =
            (right.normal.x * left.velocity.y - left.normal.x * right.velocity.y) / denom;
        let rel_vy = duck_vel.y - support_vy;
        if rel_vy < -max_fall_speed || rel_vy > sep_vel_tol {
            return None;
        }
        Some(if right.normal.y >= left.normal.y {
            right
        } else {
            left
        })
    }

    pub fn grounded(&self, world: &PhysicsWorld) -> bool {
        self.support_contact(world).is_some()
    }

    pub fn wall_jumps(&self) -> u32 {
        self.wall_jumps
    }

    pub fn wall_slide_ticks(&self) -> u32 {
        self.wall_slide_ticks
    }

    pub fn wall_sliding(&self) -> bool {
        self.wall_sliding
    }

    fn contact_rel_normal_vel(
        motion: engine_rapier::world::BodyMotion,
        contact: engine_rapier::world::SurfaceContact,
        surface_vel: Vec2,
    ) -> f32 {
        let offset = contact.position - motion.position;
        let point_vel =
            motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity;
        (point_vel - surface_vel).dot(contact.normal)
    }

    /// Outward course-frame horizontal normal (`+1` or `-1`) of any steep
    /// vertical wall currently in physical touch, or `0` when free of walls.
    pub fn wall_touch_normal(&self, world: &PhysicsWorld) -> f32 {
        if self.ledge_attached() {
            return 0.0;
        }
        let Some(motion) = world.motion(DUCK_BODY) else {
            return 0.0;
        };
        let touch_sep = self.radius * 0.015;
        let sep_vel_tol = self.radius * 0.1;
        let mut best: Option<(f32, f32)> = None;
        for contact in world.surface_contacts(DUCK_COLLIDER) {
            if !contact.impulses_enabled
                || contact.separation > touch_sep
                || contact.normal.x.abs() <= 0.7
                || contact.normal.y.abs() > 0.4
            {
                continue;
            }
            let surface_vel = self.contact_surface_velocity(world, contact);
            let rel_n = Self::contact_rel_normal_vel(motion, contact, surface_vel);
            if rel_n > sep_vel_tol {
                continue;
            }
            let course_nx = (contact.normal.x * self.direction).signum();
            if best.is_none_or(|(best_sep, _)| contact.separation < best_sep) {
                best = Some((contact.separation, course_nx));
            }
        }
        best.map_or(0.0, |(_, nx)| nx)
    }

    fn contact_surface_velocity(
        &self,
        world: &PhysicsWorld,
        contact: engine_rapier::world::SurfaceContact,
    ) -> Vec2 {
        // A held flap has stopped for this solve. Its previous angular
        // velocity must not give the next jump a spurious boost or penalty.
        let body = world.collider_body(contact.collider);
        if body == Some(flaps::body(0)) || body == Some(flaps::body(1)) {
            let motion = world.incoming_motion(body.unwrap(), DT).unwrap();
            let offset = contact.position - motion.position;
            motion.linear_velocity + Vec2::new(-offset.y, offset.x) * motion.angular_velocity
        } else {
            contact.velocity
        }
    }

    /// A steep vertical wall contact (`|normal.x| > 0.7`, `|normal.y| <= 0.4`)
    /// whose outward horizontal normal matches `desired_normal_sign` in screen X.
    fn wall_contact(&self, world: &PhysicsWorld, desired_normal_sign: f32) -> Option<WallContact> {
        if self.ledge_attached() || desired_normal_sign == 0.0 {
            return None;
        }
        let motion = world.motion(DUCK_BODY)?;
        let max_sep = self.radius * 0.05;
        let touch_sep = self.radius * 0.015;
        let sep_vel_tol = self.radius * 0.1;
        let mut best: Option<(f32, ColliderId, WallContact)> = None;
        for contact in world.surface_contacts(DUCK_COLLIDER) {
            if !contact.impulses_enabled
                || contact.separation > max_sep
                || contact.normal.x.abs() <= 0.7
                || contact.normal.y.abs() > 0.4
                || contact.normal.x * desired_normal_sign <= 0.0
            {
                continue;
            }
            let velocity = self.contact_surface_velocity(world, contact);
            let rel_n = Self::contact_rel_normal_vel(motion, contact, velocity);
            // Reject separating contacts (including speculative contacts within `touch_sep`)
            // and ignore wider speculative contacts unless actively closing on the wall.
            if rel_n > sep_vel_tol {
                continue;
            }
            if contact.separation > touch_sep && rel_n >= -sep_vel_tol {
                continue;
            }
            let candidate = WallContact {
                normal_x: contact.normal.x.signum(),
                velocity,
            };
            let better = match best {
                None => true,
                Some((best_sep, best_id, _)) => contact
                    .separation
                    .total_cmp(&best_sep)
                    .then_with(|| contact.collider.cmp(&best_id))
                    .is_lt(),
            };
            if better {
                best = Some((contact.separation, contact.collider, candidate));
            }
        }
        best.map(|(_, _, wall)| wall)
    }

    pub fn feet_moving(&self, world: &PhysicsWorld) -> bool {
        let Some(motion) = world.motion(DUCK_BODY) else {
            return false;
        };
        if let Some(contact) = self.support_contact(world) {
            // Riding a panel is still standing. Ignore tiny solver corrections.
            (motion.linear_velocity.x - contact.velocity.x).abs() > self.radius * 0.1
        } else {
            // Currents can carry a resting duck or hold an active swimmer still.
            self.paddling
        }
    }

    fn supported_surface(&self, world: &PhysicsWorld) -> Option<usize> {
        let course = self.terrain.course.as_ref()?;
        world.surface_contacts(DUCK_COLLIDER).find_map(|contact| {
            if contact.impulses_enabled
                && contact.normal.y > 0.7
                && contact.separation <= self.radius * 0.05
            {
                if contact.collider.entity.value() == crate::grass::SOIL_PHYSICS_ID {
                    // Soil is a fixed compound at the world origin. Its local
                    // surface point stays on the material even during penetration.
                    return self
                        .terrain
                        .soil_supports
                        .iter()
                        .find_map(|(index, min, max)| {
                            (contact.local_surface.position.x >= min.x
                                && contact.local_surface.position.x <= max.x
                                && (contact.local_surface.position.y - max.y).abs()
                                    <= self.radius * 0.1)
                                .then_some(*index)
                        });
                }
                let index = self
                    .terrain
                    .surface_index_for_entity(contact.collider.entity)?;
                if index >= course.surfaces.len() {
                    return None;
                }
                if let Some(navigation) = &self.terrain.soil_course {
                    let x = contact.position.x * self.direction + self.width * 0.5;
                    navigation
                        .surfaces
                        .iter()
                        .enumerate()
                        .find_map(|(part, s)| {
                            (self.terrain.soil_navigation_owners[part] == index
                                && s.start <= x
                                && x <= s.end
                                && (s.height - course.surfaces[index].height).abs() < 0.01)
                                .then_some(part)
                        })
                } else {
                    Some(index)
                }
            } else {
                None
            }
        })
    }

    /// The character's decisions and drive this tick, up to the arena's step.
    /// Returns whether a ledge moved it instead of its controller.
    fn run(&mut self, world: &mut PhysicsWorld, pools: &[Pool]) -> bool {
        world.clear_forces();
        self.water_report = match (&self.buoyant, pools) {
            (Some(hull), pools) if !pools.is_empty() => hull
                .apply_pool_forces(world, pools, BuoyancyConfig::default(), f64::from(DT))
                .expect("duck hull and non-overlapping course water"),
            _ => BuoyancyReport::default(),
        };
        if self.player.is_none() && self.exit_visible() {
            let motion = world.motion(DUCK_BODY).unwrap();
            let x = motion.position.x * self.direction + self.width * 0.5;
            let wall = self.radius * 3.0;
            // Only finish a tag already within one body length on the same
            // bank. A fresh jump, wet recovery or flap perch gets no detour.
            let near_wall = (wall - self.radius * 0.3..=wall + self.radius * 2.0).contains(&x)
                && motion.linear_velocity.x * self.direction < 0.0
                && self.grounded(world)
                && self.water_report.submerged_fraction <= 0.05
                && self
                    .terrain
                    .course
                    .as_ref()
                    .is_none_or(|_| self.supported_surface(world) == Some(0));
            self.controller
                .notice_exit(self.tick, near_wall, &self.movement);
        }
        let ledge_kick = self.try_ledge_wall_kick(world);
        let wall_kick_candidate = if ledge_kick.is_none()
            && !self.ledge_attached()
            && !self.grounded(world)
            && self.water_report.submerged_fraction < player_control::SWIM_MIN_IMMERSION
            && self.energy >= player_control::WALL_JUMP_MIN_ENERGY
        {
            self.player.as_ref().and_then(|player| {
                let move_screen = f32::from(player.move_milli) / 1000.0;
                if player.jump_pending
                    && move_screen.abs() >= player_control::WALL_JUMP_AWAY_THRESHOLD
                {
                    self.wall_contact(world, move_screen.signum())
                } else {
                    None
                }
            })
        } else {
            None
        };
        self.decide_player_ledge(wall_kick_candidate.is_some());
        self.decide_automatic_ledge(world);
        let detour_command = self.decide_flap_detour(world, pools);
        let ledge_driven = self.drive_ledge(world);
        self.observe_automatic_ledge();
        if ledge_driven {
            self.paddling = false;
            self.wall_sliding = false;
            self.controller.disarm_jump_cut();
            if let Some(player) = &mut self.player {
                player.jump_pending = false;
                player.jump_cut_armed = false;
                player.diving = false;
            }
            return true;
        }
        let contact = self.support_contact(world);
        let grounded = contact.is_some();
        let support = self.supported_surface(world);
        let motion = world.motion(DUCK_BODY).expect("live duck body");
        let screen = self.direction;
        let support_velocity =
            contact.map_or(Vec2::ZERO, |c| self.contact_surface_velocity(world, c));
        let debris = if self.player.is_none() && support.is_none() {
            contact
                .and_then(|c| world.collider_body(c.collider))
                .and_then(|body| world.body_solid_bounds(body))
                .map(|(min, max)| {
                    let a = min.x * screen + self.width * 0.5;
                    let b = max.x * screen + self.width * 0.5;
                    (Vec2::new(a.min(b), min.y), Vec2::new(a.max(b), max.y))
                })
        } else {
            None
        };
        let observed = Observation {
            position: Vec2::new(
                motion.position.x * screen + self.width * 0.5,
                motion.position.y,
            ),
            velocity: Vec2::new(
                (motion.linear_velocity.x - support_velocity.x) * screen,
                motion.linear_velocity.y - support_velocity.y,
            ),
            support_velocity: Vec2::new(support_velocity.x * screen, support_velocity.y),
            debris,
            grounded,
            blocked: world.surface_contacts(DUCK_COLLIDER).any(|contact| {
                contact.impulses_enabled
                    && (contact.normal.x.abs() > 0.3 || contact.normal.y < -0.3)
                    && contact.separation <= self.radius * 0.05
            }),
            support,
        };
        self.controller.retained_soil_steps = !self.terrain.soil_supports.is_empty();
        self.controller.set_energy(self.energy);
        let mut command = if let Some(command) = detour_command {
            command
        } else if let Some(player) = &mut self.player {
            // Translate screen input into the controller's entrance-relative convention.
            let axis = f32::from(player.move_milli) / 1000.0 * self.direction;
            let gait = if player.run_held {
                Gait::Sprint(axis.abs())
            } else {
                Gait::Pace(axis.abs())
            };
            // The duck turns to face a push that moves it. On the floor, a
            // push too weak to beat the friction leaves it facing as it was.
            if axis != 0.0 && (!grounded || self.movement.push_beats_floor(gait)) {
                player.facing = axis.signum();
            }
            Command {
                gait,
                direction: axis.signum(),
                jump: std::mem::take(&mut player.jump_pending),
            }
        } else if let Some(course) = self.terrain.navigation() {
            let context = CourseContext {
                course,
                obstacles: &self.terrain.obstacles,
                width: self.width,
                radius: self.radius,
                floor: self.layout.floor_y,
                portal_target: self.portal_target(),
            };
            self.controller
                .decide_water(observed, self.water_report.submerged_fraction, context)
                .unwrap_or_else(|| self.controller.decide_course(observed, context))
        } else {
            self.controller
                .decide(observed, &self.terrain.obstacles, self.width, self.radius)
        };
        // Track whether Sprint was requested before exhaustion degrades it to Pace
        // so holding Run at 0 energy does not micro-oscillate with walk regen.
        let sprint_requested = matches!(command.gait, Gait::Sprint(share) if share > 0.0);
        // Exhausted sprinting smoothly degrades back to walk speed.
        if let Gait::Sprint(share) = command.gait
            && self.energy <= 0.0
        {
            command.gait = Gait::Pace(share);
        }
        let jumped_this_tick = command.jump && grounded;
        let wall_kick = if !grounded
            && command.jump
            && self.water_report.submerged_fraction < player_control::SWIM_MIN_IMMERSION
            && self.energy >= player_control::WALL_JUMP_MIN_ENERGY
        {
            ledge_kick.or(wall_kick_candidate)
        } else {
            None
        };
        let wall_jumped_this_tick = wall_kick.is_some();
        let any_jumped_this_tick = jumped_this_tick || wall_jumped_this_tick;
        let jump_velocity_scale = if jumped_this_tick {
            let strength = (self.energy / player_control::JUMP_FULL_ENERGY).clamp(0.0, 1.0);
            player_control::JUMP_EXHAUSTED_VELOCITY_SCALE
                + (1.0 - player_control::JUMP_EXHAUSTED_VELOCITY_SCALE) * strength
        } else {
            1.0
        };
        let mut delta = if self.player.is_some() || self.uses_portals() {
            self.movement
                .push_delta_scaled(observed, &command, jump_velocity_scale)
        } else {
            self.movement
                .velocity_delta_scaled(observed, &command, jump_velocity_scale)
        };
        self.paddling = false;
        self.wall_sliding = false;
        if let Some(wall) = wall_kick {
            let strength = ((self.energy - player_control::WALL_JUMP_MIN_ENERGY)
                / (player_control::WALL_JUMP_FULL_ENERGY - player_control::WALL_JUMP_MIN_ENERGY))
                .clamp(0.0, 1.0);
            let wall_scale = player_control::JUMP_EXHAUSTED_VELOCITY_SCALE
                + (1.0 - player_control::JUMP_EXHAUSTED_VELOCITY_SCALE) * strength;
            let v_up = self.movement.jump_speed() * wall_scale;
            let v_away = self.movement.run_speed
                * player_control::WALL_JUMP_AWAY_SPEED_FRACTION
                * wall_scale;
            let current_away = (motion.linear_velocity.x - wall.velocity.x) * wall.normal_x;
            let target_world_vx = wall.velocity.x + wall.normal_x * v_away.max(current_away);
            let target_world_vy = (wall.velocity.y + v_up).max(motion.linear_velocity.y);
            delta.x = (target_world_vx - motion.linear_velocity.x) * screen;
            delta.y = target_world_vy - motion.linear_velocity.y;
        } else if self.water_report.submerged_fraction > 0.05 && !grounded {
            // In water, input supplies a bounded paddling acceleration instead
            // of cancelling flow with a zero-velocity target. Neutral drifts.
            delta.x =
                command.direction * self.movement.speed(command.gait) * DT * PADDLE_ACCELERATION;
            self.paddling = delta.x != 0.0;
        } else if !grounded
            && self.water_report.submerged_fraction < player_control::SWIM_MIN_IMMERSION
            && let Some(player) = &self.player
        {
            let move_screen = f32::from(player.move_milli) / 1000.0;
            if move_screen.abs() > player_control::WALL_SLIDE_PUSH_THRESHOLD
                && let Some(wall) = self.wall_contact(world, -move_screen.signum())
            {
                let rel_vy = motion.linear_velocity.y - wall.velocity.y;
                if rel_vy < 0.0 {
                    let into_push = (-move_screen * wall.normal_x).clamp(0.0, 1.0);
                    let max_slide = self.radius
                        * player_control::WALL_SLIDE_MAX_FALL_RADII
                        * self.movement.pace;
                    let next_rel_vy = rel_vy - self.movement.gravity * DT;
                    if next_rel_vy < -max_slide {
                        let damp =
                            (player_control::WALL_SLIDE_DAMPING * self.movement.pace * DT).min(1.0);
                        let excess = (-max_slide) - rel_vy;
                        let brake =
                            (excess.max(0.0) * damp + self.movement.gravity * DT) * into_push;
                        delta.y += brake.min((-next_rel_vy).max(0.0));
                    }
                    self.wall_sliding = true;
                    self.wall_slide_ticks = self.wall_slide_ticks.saturating_add(1);
                }
            }
        }
        if jumped_this_tick {
            self.jumps += 1;
            self.energy = (self.energy - player_control::JUMP_TAKEOFF_ENERGY).max(0.0);
        } else if wall_jumped_this_tick {
            self.jumps += 1;
            self.wall_jumps += 1;
            self.energy = (self.energy - player_control::WALL_JUMP_TAKEOFF_ENERGY).max(0.0);
        } else if grounded {
            let full = self.full_grip() as f32;
            match command.gait {
                Gait::Sprint(share) if share > 0.0 => {
                    let drain = player_control::SPRINT_DRAIN_PER_SECOND
                        * share.clamp(0.0, 1.0)
                        * DT
                        * self.movement.pace;
                    self.energy = (self.energy - drain).max(0.0);
                }
                _ if sprint_requested => {
                    // Exhausted sprint degraded to Pace: hold at 0 until Run is released.
                }
                _ if self.water_report.submerged_fraction <= 0.55 => {
                    // Standing still refills from empty in half of `GRIP_TICKS` (2 s, +0.50/s);
                    // walking linearly tapers recovery down to `WALK_REGEN_FRACTION` (+0.15/s)
                    // at full walk speed.
                    let cmd_effort = (self.movement.speed(command.gait) / self.movement.run_speed)
                        .clamp(0.0, 1.0);
                    let v_ratio = observed.velocity.x.abs() / self.movement.run_speed;
                    let speed_effort = if v_ratio < 0.05 {
                        0.0
                    } else {
                        v_ratio.min(1.0)
                    };
                    let effort = cmd_effort.max(speed_effort);
                    let regen_scale = 1.0 - effort * (1.0 - player_control::WALK_REGEN_FRACTION);
                    self.energy = (self.energy + regen_scale * 2.0 / full).min(1.0);
                }
                _ => {}
            }
        }
        if let Some(player) = &mut self.player {
            let cut = player.jump_cut_delta(
                observed,
                self.water_report.submerged_fraction,
                any_jumped_this_tick,
            );
            delta.y += cut;
            if !any_jumped_this_tick
                && !grounded
                && observed.velocity.y > 0.0
                && player.jump_cut_armed
                && player.jump_held
            {
                let hold_drain =
                    player_control::JUMP_HOLD_ENERGY_PER_SECOND * DT * self.movement.pace;
                self.energy = (self.energy - hold_drain).max(0.0);
            }
            delta.y += player.water_delta(
                &self.movement,
                self.radius,
                observed,
                self.water_report.submerged_fraction,
                self.tick,
            );
            // Keep the stroke animated between the held swim button's kicks.
            self.paddling |= !grounded
                && self.water_report.submerged_fraction >= player_control::SWIM_MIN_IMMERSION
                && (player.jump_held || player.diving);
        } else {
            delta.y += self.controller.jump_cut_delta(
                observed,
                self.water_report.submerged_fraction,
                jumped_this_tick,
            );
            if !jumped_this_tick
                && !grounded
                && observed.velocity.y > 0.0
                && self.controller.holding_jump_ascent()
            {
                let hold_drain =
                    player_control::JUMP_HOLD_ENERGY_PER_SECOND * DT * self.movement.pace;
                self.energy = (self.energy - hold_drain).max(0.0);
            }
        }
        delta.x *= screen;
        world.apply_velocity_delta(DUCK_BODY, delta, true);
        false
    }

    /// After the arena's step, a ledge that moved the character lets it go.
    fn finish_run(&mut self, world: &mut PhysicsWorld, ledge_driven: bool) {
        if ledge_driven {
            self.finish_ledge_step(world);
            self.observe_automatic_ledge();
        }
    }

    fn enter(&mut self, phase: EventPhase) {
        self.phase = phase;
        self.phase_tick = 0;
    }

    fn reset(&mut self, world: Option<&mut PhysicsWorld>, outcome: ClockDuckOutcome) {
        self.outcome = Some(outcome);
        if let Some(world) = world {
            world.remove_entity(DUCK_ENTITY);
        }
        self.reset_ledge();
        self.buoyant = None;
        self.water_report = BuoyancyReport::default();
        self.paddling = false;
        self.wall_sliding = false;
        if let Some(player) = &mut self.player {
            player.move_milli = 0;
            player.jump_held = false;
            player.jump_pending = false;
            player.jump_cut_armed = false;
            player.run_held = false;
            player.dive_held = false;
            player.diving = false;
        }
        self.enter(EventPhase::Resetting);
    }

    /// The visit's tick up to the arena's one step: it builds or enters the
    /// arena on its first, moves its panels and flaps, and decides and drives
    /// its character.
    pub fn pre_step(
        &mut self,
        arena: &mut ClockArena,
        pools: &[Pool],
        panels: PanelAuthority,
        soil: Option<&mut crate::grass::SoilHabitat>,
    ) -> VisitStep {
        let hull = arena
            .held(Owner::Visit)
            .and_then(|world| self.clearance_hull(world));
        self.terrain
            .advance_panels(arena.held_mut(Owner::Visit), panels, hull);
        self.tick += 1;
        self.phase_tick += 1;
        if self.phase != EventPhase::Resetting {
            self.ensure_world(arena);
        }
        self.terrain.synchronize_soil(soil);
        if self.phase == EventPhase::Opening {
            self.advance_flaps(arena.held_mut(Owner::Visit).unwrap());
            return VisitStep::Opening;
        }
        if self.phase == EventPhase::Running && self.exit_visible() {
            self.enter(EventPhase::Exiting);
            // Open the far doorway under its lintel so both human players and
            // brains exit through the open door while the solid wooden rail
            // above the doorway stays touchable. Portal courses keep room walls closed.
            if self.player.is_some()
                && !self.uses_portals()
                && let Some(world) = arena.held_mut(Owner::Visit)
            {
                self.open_far_doorway(world);
            }
        }
        if self.uses_portals() {
            self.advance_portals();
        } else if let Some(world) = arena.held_mut(Owner::Visit) {
            self.advance_flaps(world);
        }
        match self.phase {
            EventPhase::Running | EventPhase::Exiting => {
                let world = arena
                    .held_mut(Owner::Visit)
                    .expect("a running visit's arena");
                VisitStep::Running {
                    ledge_driven: self.run(world, pools),
                }
            }
            _ => VisitStep::Idle,
        }
    }

    /// The visit's tick after the arena's step: the character appears once the
    /// doors have opened, and one that fell, left or ran out of time resets.
    /// Returns true once the visit has finished, letting the arena go when it
    /// no longer needs it.
    pub fn post_step(&mut self, arena: &mut ClockArena, pools: &[Pool], step: VisitStep) -> bool {
        match step {
            VisitStep::Opening => {
                // Preserve the actor's first simulation tick. Shared scenery
                // steps once before spawning, just as it does before a visit
                // joins.
                if self.phase_tick >= OPENING_TICKS {
                    if self.terrain.responsive_floor.is_some() {
                        self.prepare_responsive_spawn(pools);
                    }
                    self.spawn(arena);
                    self.enter(EventPhase::Running);
                }
                return false;
            }
            VisitStep::Running { ledge_driven } => {
                let world = arena
                    .held_mut(Owner::Visit)
                    .expect("a running visit's arena");
                self.finish_run(world, ledge_driven);
                let position = self.position(world).expect("running duck");
                if !position.x.is_finite()
                    || !position.y.is_finite()
                    || position.y
                        < if self.terrain.responsive_floor.is_some()
                            || self.terrain.drain_floor.is_some()
                        {
                            self.layout.bounds_min.y - self.radius
                        } else {
                            self.layout.floor_y - self.radius * 5.0
                        }
                {
                    self.reset(Some(world), ClockDuckOutcome::Fell);
                } else if self.uses_portals() {
                    let exited = self.check_portal_progress(world, position);
                    if exited {
                        self.reset(Some(world), ClockDuckOutcome::Exited);
                    } else if self.player_session().is_none()
                        && self.tick >= DUCK_TICKS - RESET_TICKS
                    {
                        self.reset(Some(world), ClockDuckOutcome::TimedOut);
                    }
                } else if self.exit_visible()
                    && position.x
                        > self.width
                            + self.radius
                                * if self.terrain.drain_floor.is_some() {
                                    -2.0
                                } else {
                                    2.0
                                }
                {
                    self.reset(Some(world), ClockDuckOutcome::Exited);
                } else if self.player_session().is_none() && self.tick >= DUCK_TICKS - RESET_TICKS {
                    self.reset(Some(world), ClockDuckOutcome::TimedOut);
                }
            }
            VisitStep::Idle => {}
        }
        if self.phase == EventPhase::Resetting
            && !self.arena_claimed
            && self.door_panels().iter().all(Option::is_none)
        {
            arena.release(Owner::Visit);
        }
        // Keep the catalog's fixed envelope even after an early recovery. The
        // course and doors finish closing, and live time continues.
        self.visit_finished()
    }

    pub fn course_opacity(&self) -> f32 {
        match self.phase {
            EventPhase::Opening => self.phase_tick as f32 / OPENING_TICKS as f32,
            EventPhase::Resetting => (1.0 - self.phase_tick as f32 / RESET_TICKS as f32).max(0.0),
            _ => 1.0,
        }
    }

    #[cfg(test)]
    pub fn entrance_visible(&self) -> bool {
        // Finish closing behind the spawned duck, then keep this door hidden
        // for the rest of the visit, including return trips to the entrance wall.
        self.phase == EventPhase::Opening || self.door_openness().0 > 0.0
    }

    pub fn exit_visible(&self) -> bool {
        if let Some(course) = &self.terrain.course
            && course.portals.is_some()
        {
            return self.active_waypoint >= course.waypoints.len();
        }
        self.tick
            >= self
                .player
                .as_ref()
                .map_or(OPENING_TICKS + EXIT_DELAY_TICKS, |p| p.exit_at_tick)
    }

    /// Advances 2D waypoint claims and checks magic exit portal entry.
    /// Returns true when the duck has entered the open exit portal.
    fn check_portal_progress(&mut self, world: &PhysicsWorld, position: Vec2) -> bool {
        let Some(course) = &self.terrain.course else {
            return false;
        };
        let Some(portals) = course.portals else {
            return false;
        };
        let floor = self.layout.floor_y;
        let support = self.supported_surface(world);
        if let Some(&wp) = course.waypoints.get(self.active_waypoint) {
            let slab_top = floor + course.surfaces[wp.surface].height;
            let horiz = (position.x - wp.x).abs() <= self.radius * 2.2;
            let same_side = support == Some(wp.surface)
                || (position.y >= slab_top - self.radius * 0.1
                    && position.y <= slab_top + self.radius * 3.5);
            if horiz && same_side {
                self.active_waypoint += 1;
            }
        }
        if self.active_waypoint >= course.waypoints.len() {
            let exit = portals.exit;
            let slab_top = floor + course.surfaces[exit.surface].height;
            let horiz = (position.x - exit.x).abs() <= self.radius * 1.8;
            let same_side = support == Some(exit.surface)
                || (position.y >= slab_top - self.radius * 0.1
                    && position.y <= slab_top + self.radius * 4.25);
            if horiz && same_side {
                return true;
            }
        }
        false
    }

    /// Character facing is independent of the entrance-side course transform.
    pub fn facing(&self) -> f32 {
        if let Some(facing) = self.ledge_facing() {
            return facing;
        }
        self.player
            .as_ref()
            .map_or_else(|| self.controller.facing(), |p| p.facing)
    }

    pub fn debug_arc(&self) -> Option<[Vec2; 25]> {
        if self.player.is_some() {
            return None;
        }
        let plan = self.controller.navigator.plan?;
        let capabilities = self.controller.capabilities()?;
        let portal = self.uses_portals();
        Some(std::array::from_fn(|i| {
            let frac = i as f32 / 24.0;
            let point = if portal {
                planner::graph::sample_push(plan, self.radius, capabilities, frac)
            } else {
                plan.sample(capabilities, frac)
            };
            point + Vec2::new(0.0, self.layout.floor_y + self.radius)
        }))
    }

    fn requested_door_openness(&self) -> (f32, f32) {
        match self.phase {
            EventPhase::Opening => (self.phase_tick as f32 / OPENING_TICKS as f32, 0.0),
            EventPhase::Running => (self.entrance_request(self.phase_tick), 0.0),
            EventPhase::Exiting => (
                0.0,
                (self.phase_tick as f32 / self.movement.ticks(DOOR_SWING_TICKS) as f32).min(1.0),
            ),
            _ => (0.0, 0.0),
        }
    }

    /// How far open the entrance is asked to be `tick` ticks after the duck
    /// came in: open while it settles, then closing behind it.
    fn entrance_request(&self, tick: u64) -> f32 {
        let hold = u64::from(self.movement.ticks(DOOR_HOLD_TICKS));
        let swing = self.movement.ticks(DOOR_SWING_TICKS) as f32;
        (1.0 - tick.saturating_sub(hold) as f32 / swing).max(0.0)
    }

    /// The most a flap turns in a tick, but for the entrance's opening. While
    /// the duck is in, a flap swings at its pace, as its stunts at the doors
    /// are timed to them. Once it has gone, the doors close as fast as at its
    /// full pace, within the reset.
    fn flap_step(&self) -> f32 {
        let swing = if self.phase == EventPhase::Resetting {
            DOOR_SWING_TICKS
        } else {
            self.movement.ticks(DOOR_SWING_TICKS)
        };
        1.0 / swing as f32
    }

    /// Convert entrance-relative course/planner coordinates to the shared world.
    pub fn render_position(&self, position: Vec2) -> Vec2 {
        Vec2::new((position.x - self.width * 0.5) * self.direction, position.y)
    }

    pub fn diagnostics(&self, world: Option<&PhysicsWorld>) -> ClockDuckState {
        let (entrance, exit) = self.door_openness();
        ClockDuckState {
            visit: Some(engine_common::ClockDuckVisitState {
                phase: match self.phase {
                    EventPhase::Opening => engine_common::ClockDuckPhase::Opening,
                    EventPhase::Running => engine_common::ClockDuckPhase::Running,
                    EventPhase::Exiting => engine_common::ClockDuckPhase::Exiting,
                    EventPhase::Resetting => engine_common::ClockDuckPhase::Resetting,
                    _ => unreachable!("duck visit phase"),
                },
                phase_tick: self.phase_tick,
                tick: self.tick,
                submerged_milli: (self.water_report.submerged_fraction * 1000.0).round() as u32,
                velocity_milli: world.and_then(|w| w.motion(DUCK_BODY)).map(|m| {
                    [
                        (m.linear_velocity.x * 1000.0).round() as i32,
                        (m.linear_velocity.y * 1000.0).round() as i32,
                    ]
                }),
            }),
            left_to_right: self.direction > 0.0,
            position_milli: world.and_then(|w| self.position(w)).map(|p| {
                let p = self.render_position(p);
                [(p.x * 1000.0).round() as i32, (p.y * 1000.0).round() as i32]
            }),
            grounded: world.is_some_and(|w| self.grounded(w)),
            jumps: self.jumps,
            cleared_obstacles: if self.terrain.soil_navigation_owners.is_empty() {
                self.controller.cleared
            } else {
                let last = self.terrain.soil_navigation_owners.len() - 1;
                if self.controller.direction > 0.0 {
                    self.terrain.soil_navigation_owners[self.controller.cleared.min(last)]
                } else {
                    self.terrain.soil_navigation_owners[last]
                        - self.terrain.soil_navigation_owners
                            [last.saturating_sub(self.controller.cleared)]
                }
            },
            obstacle_count: if self.terrain.responsive_floor.is_some() {
                0
            } else {
                self.terrain
                    .course
                    .as_ref()
                    .map_or(self.terrain.obstacles.len(), |course| {
                        course.surfaces.len() - 1
                    })
            },
            entrance_open_milli: (entrance * 1000.0).round() as u32,
            exit_open_milli: (exit * 1000.0).round() as u32,
            flaps: self.flap_diagnostics(world),
            ledge: self.ledge.stats,
            outcome: self.outcome,
            navigation: self.player.is_none().then(|| ClockDuckNavigationState {
                ledge: self.ledge.automatic.stats,
                flap_detour: self.ledge.detour.stats,
                recovery: self.controller.recovery.stats,
                water: self.controller.water.stats,
                jump_profile: self.controller.profile,
                course_seed: self.terrain.seed,
                behavior: self.controller.behavior,
                facing_right: self.controller.facing() * self.direction > 0.0,
                wall_tags: if self.direction > 0.0 {
                    self.controller.wall_tags
                } else {
                    [self.controller.wall_tags[1], self.controller.wall_tags[0]]
                },
                calibrated_jumps: self.controller.heights.count,
                speed_samples: self.controller.speeds.count,
                jump_height_milli: self
                    .controller
                    .heights
                    .median()
                    .map(|h| (h * 1000.0).round() as u32),
                flight_ticks: self
                    .controller
                    .flight_ticks
                    .median()
                    .map(|t| t.round() as u32),
                run_speed_milli: self
                    .controller
                    .speeds
                    .median()
                    .map(|s| (s * 1000.0).round() as u32),
                target_obstacle: self.controller.target_obstacle,
                spawned_ticks: self.tick.saturating_sub(OPENING_TICKS),
                exit_visible: self.exit_visible(),
                body_radius_milli: (self.radius * 1000.0).round() as u32,
                planning: self.terrain.navigation().map(|course| {
                    use engine_common::{
                        ClockDuckPlanState, ClockDuckPlanningState, ClockDuckRejection,
                    };
                    let navigator = &self.controller.navigator;
                    let point = |position: Vec2| {
                        let position =
                            self.render_position(position + Vec2::new(0.0, self.layout.floor_y));
                        [
                            (position.x * 1000.0).round() as i32,
                            (position.y * 1000.0).round() as i32,
                        ]
                    };
                    ClockDuckPlanningState {
                        pattern: course.pattern,
                        surface_count: course.surfaces.len(),
                        support: world.and_then(|w| self.supported_surface(w)),
                        plan: navigator.plan.map(|plan| ClockDuckPlanState {
                            source: plan.source,
                            target: plan.target,
                            takeoff_milli: point(plan.takeoff),
                            landing_milli: point(plan.landing),
                            flight_ticks: (plan.flight / DT).round() as u32,
                            cruise_speed_milli: (plan.cruise * 1000.0).round() as u32,
                            running_takeoff: plan.running,
                            next_target: plan.next_target,
                        }),
                        confirmed_landings: navigator.confirmed,
                        undershoots: navigator.undershoots,
                        overshoots: navigator.overshoots,
                        wrong_surface_landings: navigator.wrong_surface,
                        rejected_plans: navigator.rejected,
                        rejection: navigator.reason.map(|reason| match reason {
                            planner::Rejection::Narrow => ClockDuckRejection::TooNarrow,
                            planner::Rejection::High => ClockDuckRejection::TooHigh,
                            planner::Rejection::Range => ClockDuckRejection::OutOfRange,
                            planner::Rejection::Obstructed => ClockDuckRejection::Obstructed,
                        }),
                        acceleration_milli: self
                            .controller
                            .accelerations
                            .median()
                            .map(|a| (a * 1000.0).round() as u32),
                        generation_attempts: course.attempts,
                        fallback_course: course.fallback,
                        running_jumps: navigator.running_jumps,
                        flowing_fallbacks: navigator.flowing_fallbacks,
                        moving_landings: navigator.moving_landings,
                        skipped_platforms: navigator.skipped_platforms,
                    }
                }),
            }),
        }
    }

    pub fn select_jump_profile(&mut self, profile: Option<engine_common::ClockDuckJumpProfile>) {
        assert_eq!(
            self.tick, 0,
            "personality is selected only at event creation"
        );
        // A separate seeded stream keeps personality independent of course
        // generation, entrance side, and the automatic event schedule.
        self.controller.profile = profile.unwrap_or_else(|| {
            let mut rng = StdRng::seed_from_u64(self.terrain.seed ^ 0x4455_434b_5354_594c);
            if rng.random_bool(0.5) {
                engine_common::ClockDuckJumpProfile::Careful
            } else {
                engine_common::ClockDuckJumpProfile::Flowing
            }
        });
    }
}
