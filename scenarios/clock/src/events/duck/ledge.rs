//! Shared movement actuator. Command adapters (#282/#283) supply intent;
//! contacts, one dynamic hull and the visit's existing world own the motion.
use super::*;
use engine_common::{
    ClockDuckLedgePhase as Phase, ClockDuckLedgeReason as Reason, ClockDuckLedgeState,
};

mod automatic;
#[cfg(test)]
mod automatic_tests;
#[cfg(test)]
mod direct_flap_tests;
mod flap_detour;
#[cfg(test)]
mod flap_detour_capture_tests;
#[cfg(test)]
mod flap_detour_tests;
mod geometry;
use geometry::{Edge, clear_path, edges};

// Rates, speeds, accelerations and ticks at the duck's full pace. At its
// pace they go as the pace, the pace again for accelerations, and inversely
// for ticks.
const REACH_RADII: f32 = 2.5;
const DRIVE_GAIN: f32 = 16.0;
const MAX_SPEED_RADII: f32 = 8.0;
const MAX_ACCELERATION_RADII: f32 = 240.0;
const DISRUPTION_SPEED_RADII: f32 = 32.0;
const MAX_ERROR_RADII: f32 = 1.25;
const CAPTURE_TICKS: u32 = 30;
const CLIMB_TICKS: u32 = 120;
const REARM_TICKS: u32 = 12;
/// A full tank of energy holds a ledge for four seconds at the duck's full pace.
/// Standing still on dry ground refills it in half that time (`+0.50/s`).
pub(super) const GRIP_TICKS: u32 = 4 * 60;

/// Each command lasts one simulation tick. Idle leaves a valid hang intact
/// while the grip lasts.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum LedgeCommand {
    #[default]
    Idle,
    Catch,
    Climb,
    Release,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Catching,
    Hanging,
    Rise,
    Across,
    Settle,
}

#[derive(Clone, Copy)]
struct Attachment {
    edge: Edge,
    stage: Stage,
    ticks: u32,
}

#[derive(Default)]
pub(super) struct Ledge {
    command: LedgeCommand,
    catch_target: Option<Edge>,
    attachment: Option<Attachment>,
    pub stats: ClockDuckLedgeState,
    pub automatic: automatic::Automatic,
    pub detour: flap_detour::Detour,
}

impl DuckEvent {
    /// Shared seam for command adapters and replay fixtures.
    pub fn set_ledge_command(&mut self, command: LedgeCommand) {
        if matches!(self.phase, EventPhase::Running | EventPhase::Exiting) {
            self.ledge.command = command;
            self.ledge.catch_target = None;
        }
    }

    pub(super) fn clear_ledge_command(&mut self) {
        self.ledge.command = LedgeCommand::Idle;
        self.ledge.catch_target = None;
    }

    pub(super) fn try_ledge_wall_kick(&mut self, world: &PhysicsWorld) -> Option<WallContact> {
        let player = self.player.as_ref()?;
        if !player.jump_pending
            || player.dive_held
            || self.ledge.command != LedgeCommand::Idle
            || self.water_report.submerged_fraction >= player_control::SWIM_MIN_IMMERSION
            || self.energy < player_control::WALL_JUMP_MIN_ENERGY
        {
            return None;
        }
        let attachment = self.ledge.attachment?;
        if !matches!(attachment.stage, Stage::Catching | Stage::Hanging) {
            return None;
        }
        let move_screen = f32::from(player.move_milli) / 1000.0;
        if move_screen * attachment.edge.outward < player_control::WALL_JUMP_AWAY_THRESHOLD {
            return None;
        }
        if !attachment.edge.valid(self, world) {
            return None;
        }
        let velocity = attachment.edge.velocity(world).unwrap_or(Vec2::ZERO);
        let normal_x = attachment.edge.outward.signum();
        self.drop_ledge(Reason::Released);
        Some(WallContact { normal_x, velocity })
    }

    pub(super) fn decide_player_ledge(&mut self, suppress_catch: bool) {
        let Some(player) = &self.player else { return };
        // An explicit actuator command already owns this tick.
        if self.ledge.command != LedgeCommand::Idle {
            return;
        }
        let command = if self.ledge_attached() {
            if player.dive_held {
                LedgeCommand::Release
            } else if player.jump_pending {
                LedgeCommand::Climb
            } else {
                LedgeCommand::Idle
            }
        } else if player.jump_held && !suppress_catch {
            // Keep requesting Catch after a drop so the shared rearm gate stays
            // closed until Jump is actually released. Idle alone rearms it.
            LedgeCommand::Catch
        } else {
            LedgeCommand::Idle
        };
        self.set_ledge_command(command);
    }

    pub(super) fn ledge_attached(&self) -> bool {
        self.ledge.attachment.is_some()
    }

    pub(super) fn reset_ledge(&mut self) {
        self.release_flap_attachment();
        self.ledge = Ledge::default();
        self.energy = 1.0;
    }

    /// Reconciles active ledge hangs and pending catches after a live `Digits`
    /// minute rollover or font change replaces course surface bodies.
    ///
    /// If the duck is hanging on a surface whose geometry survived unchanged,
    /// its attachment body ID is remapped cleanly so the hang continues; if the
    /// digit bar vanished, the hang releases naturally (`LostSupport`).
    pub(super) fn reconcile_course_change(
        &mut self,
        old_surfaces: &[planner::Surface],
        old_slots: &[usize],
        new_surfaces: &[planner::Surface],
    ) {
        self.ledge.catch_target = None;
        let remapped = self.ledge.attachment.and_then(|att| {
            // Look up the exact surface the duck was hanging from BEFORE
            // `replace_course_bodies`, then verify that the current body at
            // `att.edge.body` (or remapped surface) still has `same_surface`.
            // This prevents a recycled physical slot from keeping a stale hang.
            let old_slot = canonical::course_surface_index(att.edge.body.entity)?;
            let old_idx = old_slots.iter().position(|&s| s == old_slot)?;
            let old_s = *old_surfaces.get(old_idx)?;
            if !self.terrain.course_body_slots.is_empty() {
                let new_idx = self
                    .terrain
                    .surface_index_for_entity(att.edge.body.entity)?;
                let new_s = *new_surfaces.get(new_idx)?;
                planner::courses_2d::same_surface(old_s, new_s).then_some(att.edge.body)
            } else {
                let new_idx = new_surfaces
                    .iter()
                    .position(|&s| planner::courses_2d::same_surface(s, old_s))?;
                Some(BodyId::new(
                    self.terrain.course_surface_entity(new_idx),
                    BodyRole::PRIMARY,
                ))
            }
        });
        if let Some(att) = &mut self.ledge.attachment {
            if canonical::course_surface_index(att.edge.body.entity).is_some() {
                if let Some(new_body) = remapped {
                    att.edge.body = new_body;
                    self.ledge.stats.support_body = Some(new_body.entity.value());
                } else {
                    self.drop_ledge(Reason::SupportLost);
                    self.stop_automatic_ledge();
                }
            }
        } else {
            self.stop_automatic_ledge();
        }
    }

    pub fn ledge_facing(&self) -> Option<f32> {
        self.ledge
            .attachment
            .map(|a| -a.edge.outward * self.direction)
    }

    /// Active ledge-hang side in upright screen/local X: `+1.0` when gripping a
    /// ledge on the right (`outward = -1`), `-1.0` on the left (`outward = +1`),
    /// `0.0` when free.
    pub(super) fn ledge_grip_local(&self) -> f32 {
        self.ledge
            .attachment
            .map_or(0.0, |a| -a.edge.outward.signum())
    }

    pub fn ledge_state(&self) -> ClockDuckLedgeState {
        self.ledge.stats
    }

    /// The ticks a full grip lasts at the duck's pace.
    pub(super) fn full_grip(&self) -> u32 {
        self.movement.ticks(GRIP_TICKS)
    }

    pub fn ledge_anchor(&self, world: &PhysicsWorld) -> Option<Vec2> {
        self.ledge.attachment?.edge.anchor(world)
    }

    fn drop_ledge(&mut self, reason: Reason) {
        self.ledge.attachment = None;
        self.release_flap_attachment();
        let rearm = self.movement.ticks(REARM_TICKS);
        let stats = &mut self.ledge.stats;
        stats.phase = Phase::Dropping;
        stats.reason = Some(reason);
        stats.support_body = None;
        stats.anchor_milli = None;
        stats.progress_milli = 0;
        stats.rearm_required = true;
        stats.cooldown_ticks = rearm;
        stats.releases = stats.releases.saturating_add(1);
        // The dynamic hull retains its actual velocity, forces and contacts.
    }

    /// True consumes this tick's movement action, including a release tick.
    /// Buoyancy has already been applied; the caller performs the single solve.
    pub(super) fn drive_ledge(&mut self, world: &mut PhysicsWorld) -> bool {
        let full_grip = self.full_grip();
        let command = std::mem::take(&mut self.ledge.command);
        let catch_target = self.ledge.catch_target.take();
        let stats = &mut self.ledge.stats;
        stats.candidates_checked = 0;
        stats.clearance_queries = 0;
        stats.cooldown_ticks = stats.cooldown_ticks.saturating_sub(1);
        if command == LedgeCommand::Idle {
            stats.rearm_required = false;
        }
        if self.ledge.attachment.is_none() {
            stats.phase = if stats.cooldown_ticks > 0 && stats.phase == Phase::Dropping {
                Phase::Dropping
            } else {
                Phase::Free
            };
            if command != LedgeCommand::Catch
                || stats.rearm_required
                || stats.cooldown_ticks > 0
                || self.energy <= 0.0
                || self.grounded(world)
            {
                return false;
            }
            self.ledge.stats.phase = Phase::Reaching;
            self.try_catch(world, catch_target);
        }
        let Some(mut attachment) = self.ledge.attachment else {
            return false;
        };
        if command == LedgeCommand::Release {
            self.drop_ledge(Reason::Released);
            return true;
        }
        if !attachment.edge.valid(self, world) {
            self.drop_ledge(Reason::SupportLost);
            return true;
        }
        let motion = world.motion(DUCK_BODY).unwrap();
        let edge = attachment.edge;
        let anchor = edge.anchor(world).unwrap();
        let support = edge.velocity(world).unwrap();
        let r = self.radius;
        let pace = self.movement.pace;
        let hang = anchor + Vec2::new(edge.outward * 1.12 * r, -0.9 * r);
        let up = anchor + Vec2::new(edge.outward * 1.12 * r, 1.15 * r);
        let across = anchor + Vec2::new(-edge.outward * 1.5 * r, 1.15 * r);
        let landing = anchor + Vec2::new(-edge.outward * 1.5 * r, 0.98 * r);
        let queries = &mut self.ledge.stats.clearance_queries;
        if (motion.position - anchor).length() > r * REACH_RADII
            || (motion.linear_velocity - support).length() > r * DISRUPTION_SPEED_RADII * pace
            || !clear_path(
                world,
                motion.position,
                motion.position,
                r * 0.99,
                None,
                queries,
            )
        {
            self.drop_ledge(Reason::Disrupted);
            return true;
        }
        if command == LedgeCommand::Climb && attachment.stage == Stage::Hanging {
            if clear_path(world, motion.position, up, r, None, queries)
                && clear_path(world, up, across, r, None, queries)
                && clear_path(world, across, landing, r, Some(edge.body), queries)
            {
                attachment.stage = Stage::Rise;
                attachment.ticks = 0;
                self.ledge.stats.reason = None;
            } else {
                self.ledge.stats.reason = Some(Reason::ClimbBlocked);
            }
        }
        // Holding on spends unified energy (full tank lasts `full_grip` ticks).
        // A climb, once started, spends none.
        if matches!(attachment.stage, Stage::Catching | Stage::Hanging) {
            self.energy = (self.energy - 1.0 / full_grip as f32).max(0.0);
            if self.energy <= 1e-6 {
                self.energy = 0.0;
                self.drop_ledge(Reason::OutOfGrip);
                return true;
            }
        }
        let target = match attachment.stage {
            Stage::Catching | Stage::Hanging => hang,
            Stage::Rise => up,
            Stage::Across => across,
            Stage::Settle => landing,
        };
        let error = (target - motion.position).length();
        if attachment.stage == Stage::Hanging && error > r * MAX_ERROR_RADII {
            self.drop_ledge(Reason::Disrupted);
            return true;
        }
        if !clear_path(
            world,
            motion.position,
            target,
            r,
            (attachment.stage == Stage::Settle).then_some(edge.body),
            queries,
        ) {
            self.drop_ledge(Reason::Obstructed);
            return true;
        }
        attachment.ticks = attachment.ticks.saturating_add(1);
        if attachment.stage == Stage::Catching
            && attachment.ticks > self.movement.ticks(CAPTURE_TICKS)
        {
            self.drop_ledge(Reason::CaptureFailed);
            return true;
        }
        if matches!(
            attachment.stage,
            Stage::Rise | Stage::Across | Stage::Settle
        ) && attachment.ticks > self.movement.ticks(CLIMB_TICKS)
        {
            self.drop_ledge(Reason::ClimbTimeout);
            return true;
        }
        if error < r * 0.1 && (motion.linear_velocity - support).length() < r * pace {
            attachment.stage = match attachment.stage {
                Stage::Catching => Stage::Hanging,
                Stage::Rise => Stage::Across,
                Stage::Across => Stage::Settle,
                stage => stage,
            };
        }
        let desired = limited(
            (target - motion.position) * DRIVE_GAIN * pace,
            r * MAX_SPEED_RADII * pace,
        ) + support;
        let delta = desired + Vec2::new(0.0, self.movement.gravity * DT) - motion.linear_velocity;
        world.apply_velocity_delta(
            DUCK_BODY,
            limited(delta, r * MAX_ACCELERATION_RADII * pace * pace * DT),
            true,
        );
        self.ledge.attachment = Some(attachment);
        let stats = &mut self.ledge.stats;
        stats.phase = match attachment.stage {
            Stage::Catching => Phase::Reaching,
            Stage::Hanging => Phase::Hanging,
            _ => Phase::Climbing,
        };
        stats.anchor_milli = Some([
            (anchor.x * 1000.0).round() as i32,
            (anchor.y * 1000.0).round() as i32,
        ]);
        stats.progress_milli = match attachment.stage {
            Stage::Rise => 250,
            Stage::Across => 600,
            Stage::Settle => 900,
            _ => 0,
        };
        true
    }

    fn try_catch(&mut self, world: &PhysicsWorld, target: Option<Edge>) {
        let motion = world.motion(DUCK_BODY).unwrap();
        let r = self.radius;
        self.ledge.stats.reason = Some(Reason::NoEligibleEdge);
        let candidates = if let Some(target) = target {
            let mut candidates = [None; geometry::MAX_EDGES];
            candidates[0] = Some(target);
            candidates
        } else {
            edges(self, world)
        };
        for edge in candidates.into_iter().flatten() {
            self.ledge.stats.candidates_checked += 1;
            let anchor = edge.anchor(world).unwrap();
            if !edge.in_reach(self, world) {
                continue;
            }
            let hang = anchor + Vec2::new(edge.outward * 1.12 * r, -0.9 * r);
            let landing = anchor + Vec2::new(-edge.outward * 1.5 * r, 1.05 * r);
            let queries = &mut self.ledge.stats.clearance_queries;
            if !clear_path(world, motion.position, hang, r, None, queries)
                || !clear_path(world, landing, landing, r, None, queries)
                || !geometry::hand_clear(world, motion.position, anchor, edge.body, r, queries)
            {
                self.ledge.stats.reason = Some(Reason::Obstructed);
                continue;
            }
            // Registration validates the same local anchor and flap generation.
            if let Some((_, handle)) = edge.flap
                && !self.attach_to_flap(world, handle, edge.local_anchor)
            {
                return;
            }
            self.ledge.attachment = Some(Attachment {
                edge,
                stage: Stage::Catching,
                ticks: 0,
            });
            let stats = &mut self.ledge.stats;
            stats.catches = stats.catches.saturating_add(1);
            stats.support_body = Some(edge.body.entity.value());
            stats.reason = None;
            return;
        }
    }

    pub(super) fn finish_ledge_step(&mut self, world: &PhysicsWorld) {
        let Some(attachment) = self.ledge.attachment else {
            return;
        };
        self.ledge.stats.anchor_milli = attachment.edge.anchor(world).map(|anchor| {
            [
                (anchor.x * 1000.0).round() as i32,
                (anchor.y * 1000.0).round() as i32,
            ]
        });
        if attachment.stage == Stage::Settle
            && world.surface_contacts(DUCK_COLLIDER).any(|c| {
                c.collider.entity == attachment.edge.body.entity
                    && c.normal.y > 0.7
                    && c.separation <= self.radius * 0.05
            })
        {
            self.ledge.attachment = None;
            self.release_flap_attachment();
            let rearm = self.movement.ticks(REARM_TICKS);
            let stats = &mut self.ledge.stats;
            stats.climbs = stats.climbs.saturating_add(1);
            stats.phase = Phase::Free;
            stats.reason = None;
            stats.support_body = None;
            stats.anchor_milli = None;
            stats.progress_milli = 1000;
            stats.rearm_required = true;
            stats.cooldown_ticks = rearm;
        }
    }
}

fn limited(vector: Vec2, limit: f32) -> Vec2 {
    let length = vector.length();
    if length > limit {
        vector * (limit / length)
    } else {
        vector
    }
}
