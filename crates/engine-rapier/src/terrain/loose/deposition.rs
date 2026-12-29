//! Supported groups return to vacant cells at the caller's edit boundary.
use super::*;
use engine_terrain::{Cell, CellCoord, CellDeposit};
use std::collections::BTreeSet;

mod inspection;
mod packing;
mod retry;
pub(super) use retry::Failure;
mod support;
pub use inspection::{
    PackingAttempt, PackingGrain, PackingInspection, PackingObstacle, PackingPatch, PackingSnapshot,
};

const QUIET_SECONDS: f32 = 0.5;
const REPACK_SECONDS: f32 = 1.5;
const MAX_DEPOSITS: usize = 64;

/// Packing work in the latest settling call, separate from the grain-reason
/// partition. A reused failure still consumes the normal candidate allowance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct SettlingWork {
    pub attempted_groups: usize,
    pub attempted_grains: usize,
    pub reused_failures: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(super) enum Reason {
    Unsupported,
    Moving,
    Waiting,
    NoRoom,
    Obstructed,
    Budget,
    Unstable,
}

/// Current reasons that surviving grains have not returned to terrain. These
/// counts partition the loose pool. Rejections remain visible during retry wait.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct SettlingDiagnostics {
    pub unsupported: usize,
    pub moving: usize,
    pub waiting: usize,
    pub no_room: usize,
    pub obstructed: usize,
    pub budget: usize,
    pub unstable: usize,
}
impl SettlingDiagnostics {
    fn counter(&mut self, reason: Reason) -> &mut usize {
        match reason {
            Reason::Unsupported => &mut self.unsupported,
            Reason::Moving => &mut self.moving,
            Reason::Waiting => &mut self.waiting,
            Reason::NoRoom => &mut self.no_room,
            Reason::Obstructed => &mut self.obstructed,
            Reason::Budget => &mut self.budget,
            Reason::Unstable => &mut self.unstable,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SettlingState {
    destination: BodyId,
    anchor: Vec2,
    seconds: f32,
    retry_seconds: f32,
    reason: Reason,
}

#[derive(Debug, Clone)]
pub struct DepositCommit {
    pub body: BodyId,
    pub retired_grains: Vec<PhysicsId>,
    /// Packed destination for each retired grain, in the same order.
    pub cells: Vec<engine_terrain::CellCoord>,
    pub dirty_chunks: Vec<ChunkId>,
    pub rebuilt_chunks: usize,
}

impl LooseTerrain {
    pub(super) fn retire_settling(&mut self, index: usize, id: PhysicsId) {
        let reason = if index < self.settling_reasons.len() {
            self.settling_reasons.remove(index)
        } else {
            // New grains are appended after the last classification.
            Reason::Waiting
        };
        *self.settling_diagnostics.counter(reason) -= 1;
        self.settling.remove(&id);
        self.failed_packing
            .retain(|_, failure| failure.inputs.retained(&self.settling));
    }

    pub fn deposited_cells(&self) -> u64 {
        self.deposited_cells
    }
    pub fn settling_diagnostics(&self) -> SettlingDiagnostics {
        self.settling_diagnostics
    }
    pub fn settling_work(&self) -> SettlingWork {
        self.settling_work
    }

    /// Continuation state for scenario observations. Local anchors, quiet time
    /// and retry state affect future transfers even when current motion matches.
    pub fn settling_hash(&self) -> u64 {
        let mut hash = 0xcbf29ce484222325u64;
        let mut write = |value: u64| {
            for b in value.to_le_bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
            }
        };
        write(self.deposited_cells);
        for (id, state) in &self.settling {
            write(id.value());
            write(state.destination.entity.value());
            write(u64::from(state.destination.role.value()));
            write(state.reason as u64);
            for v in [
                state.anchor.x,
                state.anchor.y,
                state.seconds,
                state.retry_seconds,
            ] {
                write(u64::from(v.to_bits()));
            }
        }
        self.hash_slumping(&mut write);
        self.hash_cohesion(&mut write);
        self.hash_impacts(&mut write);
        hash
    }

    /// Call once per simulation tick after a completed solve. Quiet grains can
    /// be supported through other grains, but each admitted group must have its
    /// own terrain contact. Motion is measured in that terrain body's frame.
    /// Up to 64 candidates are examined per call, oldest first; failed groups
    /// retry after another quiet interval. Prepared local placements preserve
    /// quantity/damage and validate actual added surface against all other bodies.
    pub fn settle<'a>(
        &mut self,
        world: &mut PhysicsWorld,
        destinations: impl IntoIterator<Item = TerrainBodyMut<'a>>,
        dt: f32,
    ) -> Result<Vec<DepositCommit>, TerrainError> {
        let gravity = world.gravity();
        self.settle_with_gravity(world, destinations, |_, _| gravity, dt)
    }

    /// Custom-gravity counterpart to `settle`. When collapse is enabled, new
    /// cells must obey its repose rule under this same local force law.
    pub fn settle_with_gravity<'a>(
        &mut self,
        world: &mut PhysicsWorld,
        destinations: impl IntoIterator<Item = TerrainBodyMut<'a>>,
        gravity: impl FnMut(BodyId, Vec2) -> Vec2,
        dt: f32,
    ) -> Result<Vec<DepositCommit>, TerrainError> {
        self.settle_with_handoff(world, destinations, gravity, dt, |_, _, _| {})
    }

    /// As [`Self::settle_with_gravity`], with a chance to transfer live
    /// joints after each accepted group lands, before retiring its bodies.
    /// The callback may rebind attachments but must leave the bodies and
    /// the remaining packing candidates in place.
    pub fn settle_with_handoff<'a>(
        &mut self,
        world: &mut PhysicsWorld,
        destinations: impl IntoIterator<Item = TerrainBodyMut<'a>>,
        mut gravity: impl FnMut(BodyId, Vec2) -> Vec2,
        dt: f32,
        mut handoff: impl FnMut(&mut PhysicsWorld, &DepositCommit, &Terrain),
    ) -> Result<Vec<DepositCommit>, TerrainError> {
        if !dt.is_finite() || dt <= 0.0 || dt > 0.25 {
            return Err(TerrainError("invalid settling timestep"));
        }
        let _span = crate::profile::span("settle");
        self.settling_work = SettlingWork::default();
        if self.is_empty() {
            return Ok(Vec::new());
        }
        let mut fields = BTreeMap::new();
        for field in destinations {
            let id = field.assembly.body();
            if !world.contains_body(id)
                || !field.geometry.is_current(field.terrain)
                || field.geometry.surface() != field.assembly.spec.surface
                || fields.insert(id, field).is_some()
            {
                return Err(TerrainError("invalid settling destination"));
            }
        }
        if self.grains.iter().any(|g| !world.contains_body(g.body())) {
            return Err(TerrainError("missing loose body"));
        }
        // An invalid destination leaves the previous per-grain readings intact.
        self.settling_diagnostics = SettlingDiagnostics::default();
        let graph = support::ContactGraph::new(world, &self.grains, &fields);
        let mut quiet = BTreeMap::new();
        let mut ready = BTreeSet::new();
        let mut reasons = std::mem::take(&mut self.settling_reasons);
        reasons.clear();
        reasons.resize(self.len(), Reason::Unsupported);
        let dest_frames: crate::world::FastMap<
            BodyId,
            (BodyMotion, crate::world::BodyFrame, f32, f32),
        > = fields
            .keys()
            .map(|&id| {
                let support = world.motion(id).unwrap();
                let frame = world.body_frame(id).unwrap();
                let (sin, cos) = libm::sincosf(-support.angle);
                (id, (support, frame, sin, cos))
            })
            .collect();
        for (i, grain) in self.grains.iter().enumerate() {
            let Some(destination) = graph.destination[i] else {
                continue;
            };
            let field = &fields[&destination];
            if field.terrain.cell_size() != grain.cell_size()
                || field
                    .terrain
                    .material(grain.cell().material)
                    .is_none_or(|m| m.hardness < grain.cell().durability)
            {
                reasons[i] = Reason::NoRoom;
                continue;
            }
            let (position, linear_velocity, angular_velocity) =
                world.kinematics(grain.body()).unwrap();
            let &(support, frame, sin, cos) = &dest_frames[&destination];
            let velocity = frame.velocity_at(position);
            if linear_velocity.distance_to(velocity) > grain.cell_size() * 0.2
                || (angular_velocity - support.angular_velocity).abs() * grain.radius()
                    > grain.cell_size() * 0.2
            {
                reasons[i] = Reason::Moving;
                continue;
            }
            let delta = position - support.position;
            let local = Vec2::new(delta.x * cos - delta.y * sin, delta.x * sin + delta.y * cos);
            let previous = self.settling.get(&grain.id()).filter(|s| {
                s.destination == destination
                    && s.anchor.distance_to(local) <= grain.cell_size() * 0.15
            });
            let mut state = previous.copied().unwrap_or(SettlingState {
                destination,
                anchor: local,
                seconds: 0.0,
                retry_seconds: 0.0,
                reason: Reason::Waiting,
            });
            state.seconds = (state.seconds + dt).min(60.0);
            state.retry_seconds = (state.retry_seconds + dt).min(60.0);
            if state.seconds >= QUIET_SECONDS {
                ready.insert(i);
            }
            reasons[i] = state.reason;
            quiet.insert(grain.id(), state);
        }
        self.settling = quiet;
        let ready = graph.grounded(&ready);
        let mut seeds: Vec<_> = ready
            .iter()
            .copied()
            .filter(|&i| {
                graph.roots[i].contains(&graph.destination[i].unwrap())
                    && self.settling[&self.grains[i].id()].retry_seconds >= QUIET_SECONDS
            })
            .collect();
        seeds.sort_by(|&a, &b| {
            self.settling[&self.grains[b].id()]
                .retry_seconds
                .total_cmp(&self.settling[&self.grains[a].id()].retry_seconds)
                .then(self.grains[a].id().cmp(&self.grains[b].id()))
        });
        let mut attempted = BTreeSet::new();
        let mut retired = BTreeSet::new();
        let mut commits = Vec::new();
        let mut budget = MAX_DEPOSITS;
        for seed in seeds {
            if attempted.contains(&seed) {
                continue;
            }
            if budget == 0 {
                reasons[seed] = Reason::Budget;
                continue;
            }
            let group = graph.group(seed, &ready, &attempted, budget);
            budget -= group.len();
            attempted.extend(group.iter().copied());
            let body = graph.destination[seed].unwrap();
            let field = fields.get_mut(&body).unwrap();
            let grains: Vec<_> = group.iter().map(|&i| &self.grains[i]).collect();
            let mut packing_field = packing::Field::from(&*field).with_repose(
                world,
                &grains,
                self.config.slumping,
                &mut gravity,
            );
            // Give ordinary settling and neighboring moving grains time to
            // finish before attempting a more extensive redistribution.
            packing_field.repacking = grains
                .iter()
                .all(|g| self.settling[&g.id()].seconds >= REPACK_SECONDS);
            let key = grains[0].id();
            let mut inputs = self
                .failed_packing
                .contains_key(&key)
                .then(|| retry::Inputs::capture(world, &packing_field, &grains))
                .flatten();
            let cached = inputs.as_ref().and_then(|inputs| {
                self.failed_packing
                    .get(&key)
                    .filter(|failure| failure.inputs == *inputs)
                    .map(|failure| failure.reason)
            });
            let plan = if let Some(reason) = cached {
                self.settling_work.reused_failures += 1;
                Err(reason)
            } else {
                self.settling_work.attempted_groups += 1;
                self.settling_work.attempted_grains += group.len();
                packing::prepare(world, &packing_field, &grains, None)
            };
            if let Err(&reason) = plan.as_ref()
                && let Some(inputs) = inputs
                    .take()
                    .or_else(|| retry::Inputs::capture(world, &packing_field, &grains))
            {
                if !self.failed_packing.contains_key(&key)
                    && self.failed_packing.len() == retry::MAX_FAILURES
                {
                    self.failed_packing.pop_first();
                }
                self.failed_packing
                    .insert(key, retry::Failure { inputs, reason });
            } else {
                self.failed_packing.remove(&key);
            }
            let reason = match &plan {
                Ok(plan) => plan.remaining_reason,
                Err(reason) => *reason,
            };
            for &i in &group {
                let state = self.settling.get_mut(&self.grains[i].id()).unwrap();
                state.retry_seconds = 0.0;
                state.reason = reason;
                reasons[i] = reason;
            }
            let Ok(plan) = plan else { continue };
            let _span = crate::profile::span("deposit_commit");
            let accepted: Vec<_> = plan.accepted.iter().map(|&i| group[i]).collect();
            let grains: Vec<_> = accepted.iter().map(|&i| &self.grains[i]).collect();
            let mut momentum = Momentum::default();
            momentum.add(world, body);
            for grain in &grains {
                momentum.add(world, grain.body());
            }
            *field.terrain = plan.terrain;
            // Refresh the field's own cache in place, as releases and edits do.
            // A copy shares every chunk, so refreshing the copy duplicates them all.
            let span = crate::profile::span("deposit_geometry");
            let dirty_chunks = field.geometry.refresh(field.terrain);
            drop(span);
            let rebuilt_chunks = field
                .assembly
                .synchronize(world, field.terrain, field.geometry)
                .expect("validated deposit geometry");
            momentum.restore(world, body);
            let commit = DepositCommit {
                body,
                retired_grains: grains.iter().map(|g| g.id()).collect(),
                cells: plan.changed,
                dirty_chunks,
                rebuilt_chunks,
            };
            handoff(world, &commit, field.terrain);
            for id in &commit.retired_grains {
                world.remove_entity(*id);
                self.settling.remove(id);
            }
            self.deposited_cells += commit.retired_grains.len() as u64;
            self.disturb(body, field.terrain, commit.cells.iter().copied());
            retired.extend(accepted);
            commits.push(commit);
        }
        if budget == 0 {
            for i in ready.difference(&attempted) {
                reasons[*i] = Reason::Budget;
            }
        }
        let mut i = 0;
        let mut kept = 0;
        self.grains.retain(|_| {
            let keep = !retired.contains(&i);
            if keep {
                let reason = reasons[i];
                *self.settling_diagnostics.counter(reason) += 1;
                reasons[kept] = reason;
                kept += 1;
            }
            i += 1;
            keep
        });
        reasons.truncate(kept);
        self.settling_reasons = reasons;
        self.failed_packing
            .retain(|_, failure| failure.inputs.retained(&self.settling));
        Ok(commits)
    }
}

/// Inelastic attachment preserves linear/angular momentum for a dynamic field.
/// Prescribed kinematic/fixed terrain retains the caller's motion instead.
#[derive(Default)]
struct Momentum {
    linear: [f64; 2],
    angular: f64,
}
impl Momentum {
    fn add(&mut self, world: &PhysicsWorld, body: BodyId) {
        let motion = world.motion(body).unwrap();
        let center = world.center_of_mass(body).unwrap();
        let mass = f64::from(world.body_mass(body).unwrap());
        let p = [
            mass * f64::from(motion.linear_velocity.x),
            mass * f64::from(motion.linear_velocity.y),
        ];
        self.linear[0] += p[0];
        self.linear[1] += p[1];
        self.angular += f64::from(world.dynamic_body_inertia(body).unwrap_or(0.0))
            * f64::from(motion.angular_velocity)
            + f64::from(center.x) * p[1]
            - f64::from(center.y) * p[0];
    }
    fn restore(&self, world: &mut PhysicsWorld, body: BodyId) {
        let Some(inertia) = world.dynamic_body_inertia(body) else {
            return;
        };
        let mass = f64::from(world.body_mass(body).unwrap());
        let center = world.center_of_mass(body).unwrap();
        let angular = if world.body_rotation_locked(body) == Some(true) || inertia <= 0.0 {
            0.0
        } else {
            ((self.angular - f64::from(center.x) * self.linear[1]
                + f64::from(center.y) * self.linear[0])
                / f64::from(inertia)) as f32
        };
        world.set_velocity(
            body,
            Vec2::new(
                (self.linear[0] / mass) as f32,
                (self.linear[1] / mass) as f32,
            ),
            angular,
            true,
        );
    }
}

#[cfg(test)]
mod tests;
