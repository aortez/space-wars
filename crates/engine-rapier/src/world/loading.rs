//! Opt-in pre-solve contact capture, with a separately enabled experimental
//! material response. Capture alone is read-only. Sources are physical surface patches;
//! independent patches must have different source IDs even on the same region.

use super::*;
use rapier2d::prelude::{
    ContactModificationContext, PairFilterContext, PhysicsHooks, SolverContactBatchContext,
    SolverFlags,
};

pub mod charges;
pub mod response;

/// A logical material region, independent of collider partitioning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionId {
    pub entity: PhysicsId,
    pub part: u32,
}

/// World-issued incarnation. Retired tokens cannot resolve to a replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionToken {
    pub id: RegionId,
    incarnation: u64,
}

/// One physical surface patch. Equivalent collider parts share this identity;
/// independently contacting patches use distinct values of `patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContactSource {
    pub region: RegionToken,
    pub patch: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EpisodeId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeTransition {
    /// A new episode, touching or arriving, with positive relative approach.
    /// This is a candidate impact, not permission to spend a separate budget
    /// per point.
    Impact,
    Support,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EpisodeEvent {
    pub id: EpisodeId,
    pub sources: [ContactSource; 2],
    pub transition: EpisodeTransition,
    pub closing_speed: f32,
}

/// Motion at the solver contact point before this substep's solve. Inverse
/// properties reflect locked axes; fixed/kinematic bodies contribute zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactBodyState {
    pub body: BodyId,
    pub kind: BodyKind,
    pub center_of_mass: Vec2,
    pub point_velocity: Vec2,
    pub angular_velocity: f32,
    pub inverse_mass: Vec2,
    pub inverse_inertia: f32,
    pub sleeping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactRecord {
    pub sources: [ContactSource; 2],
    pub colliders: [ColliderId; 2],
    pub subshapes: [Option<u32>; 2],
    pub bodies: [ContactBodyState; 2],
    pub point: Vec2,
    /// Unit normal from source 0 to source 1. Positive closing speed means
    /// approach; tangent is (-normal.y, normal.x).
    pub normal: Vec2,
    pub separation: f32,
    pub closing_speed: f32,
    pub tangent_speed: f32,
    pub episode: Option<EpisodeId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContactBatch {
    pub substep: usize,
    pub duration: f32,
    pub contacts: Vec<ContactRecord>,
    /// One transition per source pair, not per contact point or collider.
    pub events: Vec<EpisodeEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CaptureConfig {
    pub max_regions: usize,
    pub max_bindings: usize,
    /// Counts a visit for each pair, unbound ones included, and for each
    /// manifold and point of a bound pair with solver contacts.
    pub max_visits_per_batch: usize,
    pub max_contacts_per_batch: usize,
    pub max_episodes: usize,
    pub max_batches_per_step: usize,
    /// Combined contact records and episode transitions over all CCD substeps.
    pub max_records_per_step: usize,
    pub touch_tolerance: f32,
    pub min_approach_speed: f32,
    /// Absent-contact grace period. A complete scan can still observe
    /// separation when the new pairs exceed the episode limit.
    pub separation_grace_seconds: f32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            max_regions: 1024,
            max_bindings: 4096,
            max_visits_per_batch: 16384,
            max_contacts_per_batch: 2048,
            max_episodes: 1024,
            max_batches_per_step: 16,
            max_records_per_step: 8192,
            touch_tolerance: 1.0e-5,
            min_approach_speed: 1.0e-4,
            separation_grace_seconds: 1.0 / 60.0,
        }
    }
}

impl CaptureConfig {
    fn valid(self) -> bool {
        [
            self.max_regions,
            self.max_bindings,
            self.max_visits_per_batch,
            self.max_contacts_per_batch,
            self.max_episodes,
            self.max_batches_per_step,
            self.max_records_per_step,
        ]
        .into_iter()
        .all(|n| (1..=65536).contains(&n))
            && self.touch_tolerance.is_finite()
            && (0.0..=0.01).contains(&self.touch_tolerance)
            && self.min_approach_speed.is_finite()
            && (0.0..=1.0).contains(&self.min_approach_speed)
            && self.separation_grace_seconds.is_finite()
            && (0.0..=1.0).contains(&self.separation_grace_seconds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureRejection {
    VisitLimit,
    ContactLimit,
    EpisodeLimit,
    StepLimit,
    NonFinite,
    IdentityExhausted,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureDiagnostics {
    pub batches_seen: usize,
    pub rejected_batches: usize,
    pub last_rejection: Option<CaptureRejection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadingError {
    InvalidConfig,
    AlreadyEnabled,
    Disabled,
    UnknownBody,
    RegionExists,
    StaleRegion,
    InvalidBinding,
    Capacity,
    IdentityExhausted,
    ResponseDisabled,
    MaterialExists,
    InvalidMaterial,
    /// A contact episode involves the region, so it cannot be split or moved.
    RegionInContact,
    /// The material response and speculative arrivals exclude each other: the
    /// response admits only touching contacts.
    Incompatible,
    /// Contact charges need a capture that admits speculative arrivals, so each
    /// impact is priced on the approach the bodies brought into it.
    ArrivalsDisabled,
}

impl std::fmt::Display for LoadingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "loading capture: {self:?}")
    }
}
impl std::error::Error for LoadingError {}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct RegionEntry {
    token: RegionToken,
    body: BodyId,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Episode {
    id: EpisodeId,
    absent_seconds: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct LoadingState {
    config: CaptureConfig,
    next_region: u64,
    next_episode: u64,
    regions: BTreeMap<RegionId, RegionEntry>,
    bindings: BTreeMap<ColliderId, ContactSource>,
    episodes: BTreeMap<[ContactSource; 2], Episode>,
    // A tagged section after the versioned payloads carries this, so the v2
    // capture payload is unchanged.
    #[serde(skip)]
    pub(in crate::world) speculative_arrivals: bool,
    #[serde(skip)]
    batches: Vec<ContactBatch>,
    // Whether the host has priced this step's impacts.
    #[serde(skip)]
    charged: bool,
    // Whether the host has priced this step's supports.
    #[serde(skip)]
    supported: bool,
    #[serde(skip)]
    diagnostics: CaptureDiagnostics,
    #[serde(skip)]
    records: usize,
    // How long the step's capture took, for profiling.
    #[serde(skip)]
    capture_time: std::time::Duration,
    // Stored separately in snapshot v3, keeping the capture-only v2 layout.
    #[serde(skip)]
    response: Option<response::ResponseState>,
    // Snapshot v4 appends this after the unchanged v2/v3 payloads.
    #[serde(skip)]
    pub(in crate::world) arrival_departures: Option<response::ball_arrival::DepartureTracker>,
    // Snapshot v5 has a separate tail for optional ball and flat evidence.
    #[serde(skip)]
    pub(in crate::world) flat_departures: Option<response::flat_arrival::DepartureTracker>,
    // Snapshots v6 (pair) and v7 (stack) retain even invalidated gravity history.
    #[serde(skip)]
    pub(in crate::world) gravity: Option<response::gravity::Continuation>,
    // v14 appends compression history without changing the v2 capture payload.
    #[serde(skip)]
    pub(in crate::world) compression: Option<response::compression::Continuation>,
    // v15 retains finite-mass compression, without changing earlier payloads.
    #[serde(skip)]
    pub(in crate::world) dynamic_compression: Option<response::dynamic_compression::Continuation>,
    #[serde(skip)]
    bound_handles: Vec<ColliderHandle>,
    /// Per collider arena slot: 0 = unbound, 1 = bound (walked), 2 = bound on
    /// the single highest-collider-count body (skipped during walk and visited
    /// from its partner's edges, since same-body colliders never contact).
    #[serde(skip)]
    bound_slots: Vec<u8>,
    #[serde(skip)]
    handles_synced: bool,
}

impl LoadingState {
    fn new(config: CaptureConfig) -> Self {
        Self {
            config,
            next_region: 1,
            next_episode: 1,
            regions: BTreeMap::new(),
            bindings: BTreeMap::new(),
            episodes: BTreeMap::new(),
            speculative_arrivals: false,
            batches: Vec::new(),
            charged: false,
            supported: false,
            diagnostics: CaptureDiagnostics::default(),
            records: 0,
            capture_time: std::time::Duration::ZERO,
            response: None,
            arrival_departures: None,
            flat_departures: None,
            gravity: None,
            compression: None,
            dynamic_compression: None,
            bound_handles: Vec::new(),
            bound_slots: Vec::new(),
            handles_synced: false,
        }
    }

    pub(super) fn sync_handles(
        &mut self,
        collider_indices: &super::FastMap<ColliderId, usize>,
        colliders: &[super::ColliderEntry],
    ) {
        self.bound_handles.clear();
        self.bound_slots.fill(0);
        // Skip walking the single bound body with the most bound colliders
        // (typically a multi-chunk terrain planet with hundreds of unbound
        // dust contacts). Because two colliders on the same body never produce
        // a contact pair in Rapier, every valid bound-bound pair touches at
        // least one collider outside `skip_body`.
        let mut body_counts: Vec<(BodyId, usize)> = Vec::new();
        let mut body_index: super::FastMap<BodyId, usize> = super::FastMap::default();
        for id in self.bindings.keys() {
            let Some(&index) = collider_indices.get(id) else {
                continue;
            };
            let parent = colliders[index].parent;
            if let Some(&pos) = body_index.get(&parent) {
                body_counts[pos].1 += 1;
            } else {
                body_index.insert(parent, body_counts.len());
                body_counts.push((parent, 1));
            }
        }
        let skip_body = body_counts
            .into_iter()
            .max_by_key(|&(_, count)| count)
            .filter(|&(_, count)| count >= 2)
            .map(|(body, _)| body);

        for id in self.bindings.keys() {
            let Some(&index) = collider_indices.get(id) else {
                continue;
            };
            let entry = colliders[index];
            let handle = entry.handle;
            let skipped = skip_body == Some(entry.parent);
            if !skipped {
                self.bound_handles.push(handle);
            }
            let slot = handle.into_raw_parts().0 as usize;
            if slot >= self.bound_slots.len() {
                self.bound_slots.resize(slot + 1, 0);
            }
            self.bound_slots[slot] = if skipped { 2 } else { 1 };
        }
        self.handles_synced = true;
    }

    pub(super) fn begin_step(&mut self) {
        self.batches.clear();
        self.charged = false;
        self.supported = false;
        self.diagnostics = CaptureDiagnostics::default();
        self.records = 0;
        self.capture_time = std::time::Duration::ZERO;
        self.handles_synced = false;
        if let Some(response) = &mut self.response {
            response.begin_step();
        }
    }

    /// How long capture took in the last step, the material response's work
    /// included.
    pub(super) fn capture_time(&self) -> std::time::Duration {
        self.capture_time
    }

    pub(super) fn unbind(&mut self, collider: ColliderId) {
        self.invalidate_arrival_proofs();
        self.bindings.remove(&collider);
    }

    pub(in crate::world) fn invalidate_arrival_proofs(&mut self) {
        self.invalidate_gravity(response::gravity::Invalidation::ExternalEdit);
        if let Some(tracker) = &mut self.arrival_departures {
            tracker.clear();
        }
        if let Some(tracker) = &mut self.flat_departures {
            tracker.clear();
        }
    }

    pub(in crate::world) fn invalidate_gravity(&mut self, reason: response::gravity::Invalidation) {
        if let Some(state) = &mut self.gravity {
            state.invalidate(reason);
        }
        if let Some(state) = &mut self.compression {
            state.invalidate(reason);
        }
        if let Some(state) = &mut self.dynamic_compression {
            state.invalidate(reason);
        }
    }

    pub(super) fn retire_entity(&mut self, entity: PhysicsId) {
        let tokens: Vec<_> = self
            .regions
            .values()
            .filter(|r| r.body.entity == entity)
            .map(|r| r.token)
            .collect();
        for token in tokens {
            self.retire(token);
        }
    }

    /// Whether `record` starts or continues an episode in a substep of `dt`:
    /// it touches or, with speculative arrivals, its approach closes its gap
    /// within the substep, which Rapier's solver acts on.
    fn acting(&self, record: &ContactRecord, dt: f32) -> bool {
        record.separation <= self.config.touch_tolerance
            || (self.speculative_arrivals && record.closing_speed * dt > record.separation)
    }

    fn live(&self, token: RegionToken) -> bool {
        self.regions
            .get(&token.id)
            .is_some_and(|r| r.token == token)
    }

    /// The token a new region `id` would receive, for an edit that adds
    /// `growth` regions in all. Nothing changes until [`Self::admit`].
    fn next_token(&self, id: RegionId, growth: usize) -> Result<RegionToken, LoadingError> {
        if self.regions.contains_key(&id) {
            return Err(LoadingError::RegionExists);
        }
        if self.regions.len() + growth > self.config.max_regions {
            return Err(LoadingError::Capacity);
        }
        if self.next_region.checked_add(1).is_none() {
            return Err(LoadingError::IdentityExhausted);
        }
        Ok(RegionToken {
            id,
            incarnation: self.next_region,
        })
    }

    fn admit(&mut self, token: RegionToken, body: BodyId) {
        self.next_region = token.incarnation + 1;
        self.regions.insert(token.id, RegionEntry { token, body });
    }

    fn in_contact(&self, token: RegionToken) -> bool {
        self.episodes.keys().flatten().any(|s| s.region == token)
    }

    fn retire(&mut self, token: RegionToken) -> bool {
        if !self.live(token) {
            return false;
        }
        self.regions.remove(&token.id);
        self.invalidate_arrival_proofs();
        if let Some(response) = &mut self.response {
            response.retire(token);
        }
        self.bindings.retain(|_, source| source.region != token);
        self.episodes
            .retain(|sources, _| sources.iter().all(|s| s.region != token));
        true
    }

    pub(super) fn valid_for(&self, world: &PhysicsWorld) -> bool {
        self.config.valid()
            && !(self.speculative_arrivals && self.response.is_some())
            && self.dynamic_compression.as_ref().is_none_or(|c| {
                self.gravity.is_none()
                    && self.compression.is_none()
                    && self.response.is_some()
                    && c.valid_for(world)
            })
            && self.compression.as_ref().is_none_or(|c| {
                self.gravity.is_none() && self.response.is_some() && c.valid_for(world)
            })
            && self.response.as_ref().is_none_or(|r| r.valid_for(self))
            && self
                .gravity
                .as_ref()
                .is_none_or(|g| self.response.is_some() && g.valid_for(self))
            && self
                .arrival_departures
                .as_ref()
                .is_none_or(|s| self.response.is_some() && s.valid_for(self))
            && self
                .flat_departures
                .as_ref()
                .is_none_or(|s| self.response.is_some() && s.valid_for(self))
            && (self
                .arrival_departures
                .as_ref()
                .is_none_or(|s| s.is_empty())
                || self.flat_departures.as_ref().is_none_or(|s| s.is_empty()))
            && self.next_region > 0
            && self.next_episode > 0
            && self.regions.len() <= self.config.max_regions
            && self.bindings.len() <= self.config.max_bindings
            && self.episodes.len() <= self.config.max_episodes
            && self.regions.iter().all(|(id, r)| {
                r.token.id == *id
                    && r.body.entity == id.entity
                    && r.token.incarnation > 0
                    && r.token.incarnation < self.next_region
                    && world.contains_body(r.body)
            })
            && self.bindings.iter().all(|(id, source)| {
                self.live(source.region)
                    && world.collider_indices.get(id).is_some_and(|i| {
                        world.colliders[*i].parent == self.regions[&source.region.id].body
                    })
            })
            && self.episodes.iter().all(|(sources, e)| {
                sources[0] < sources[1]
                    && sources.iter().all(|s| self.live(s.region))
                    && e.id.0 > 0
                    && e.id.0 < self.next_episode
                    && e.absent_seconds.is_finite()
                    && e.absent_seconds >= 0.0
            })
    }

    fn capture(&mut self, context: &mut SolverContactBatchContext<'_>, external_constraints: bool) {
        let started = std::time::Instant::now();
        let substep = self.diagnostics.batches_seen;
        self.diagnostics.batches_seen = substep.saturating_add(1);
        let result = if substep >= self.config.max_batches_per_step {
            Err(CaptureRejection::StepLimit)
        } else {
            self.capture_batch(context, substep)
        };
        match result {
            Ok(()) => {
                if let Some(mut response) = self.response.take() {
                    response.respond(context, self, external_constraints);
                    self.response = Some(response);
                }
            }
            Err(reason) => {
                self.diagnostics.rejected_batches =
                    self.diagnostics.rejected_batches.saturating_add(1);
                self.diagnostics.last_rejection = Some(reason);
                if let Some(response) = &mut self.response {
                    response.reject(substep, response::ResponseRejection::Capture(reason));
                }
            }
        }
        self.capture_time += started.elapsed();
    }

    // Only a complete scan can establish which pairs have separated.
    fn contacts(
        &self,
        context: &SolverContactBatchContext<'_>,
    ) -> Result<Vec<ContactRecord>, CaptureRejection> {
        let mut contacts = Vec::new();
        let mut visits = if self.handles_synced {
            // Every pair in the graph still counts as one visit, preserving
            // VisitLimit semantics while skipping unbound pairs in O(1).
            let total = context.contact_pair_count();
            if total > self.config.max_visits_per_batch {
                return Err(CaptureRejection::VisitLimit);
            }
            total
        } else {
            0
        };
        let mut visit = || {
            visits += 1;
            if visits > self.config.max_visits_per_batch {
                Err(CaptureRejection::VisitLimit)
            } else {
                Ok(())
            }
        };
        let mut record_pair = |pair: &rapier2d::geometry::ContactPair,
                               count_pair: bool|
         -> Result<(), CaptureRejection> {
            if count_pair {
                visit()?;
            }
            // Most pairs in a busy world are only near each other. A pair
            // without solver contacts has nothing to record, so it is passed
            // over before its colliders are looked up.
            if !pair.has_any_active_contact() {
                return Ok(());
            }
            let raw = [
                &context.colliders[pair.collider1],
                &context.colliders[pair.collider2],
            ];
            let Some(ids) =
                decode_collider(raw[0].user_data).zip(decode_collider(raw[1].user_data))
            else {
                return Ok(());
            };
            let Some((a, b)) = self.bindings.get(&ids.0).zip(self.bindings.get(&ids.1)) else {
                return Ok(());
            };
            if a == b {
                return Ok(());
            }
            let order = if a < b { [0, 1] } else { [1, 0] };
            let sources = if a < b { [*a, *b] } else { [*b, *a] };
            let colliders = [ids.0, ids.1];
            for manifold in &pair.manifolds {
                visit()?;
                let subshapes = [
                    raw[0].shape().as_compound().map(|_| manifold.subshape1),
                    raw[1].shape().as_compound().map(|_| manifold.subshape2),
                ];
                let normal =
                    from_rapier(manifold.data.normal) * if order[0] == 0 { 1.0 } else { -1.0 };
                for contact in &manifold.data.solver_contacts {
                    visit()?;
                    if contacts.len() == self.config.max_contacts_per_batch {
                        return Err(CaptureRejection::ContactLimit);
                    }
                    let bodies = [0, 1].map(|i| {
                        body_state(
                            &context.bodies()[raw[order[i]].parent().unwrap()],
                            contact.point,
                            self.regions[&sources[i].region.id].body,
                        )
                    });
                    let relative = bodies[0].point_velocity - bodies[1].point_velocity;
                    let record = ContactRecord {
                        sources,
                        colliders: order.map(|i| colliders[i]),
                        subshapes: order.map(|i| subshapes[i]),
                        bodies,
                        point: from_rapier(contact.point),
                        normal,
                        separation: contact.dist,
                        closing_speed: relative.dot(normal),
                        tangent_speed: relative.dot(Vec2::new(-normal.y, normal.x)),
                        episode: None,
                    };
                    if !finite_record(&record) {
                        return Err(CaptureRejection::NonFinite);
                    }
                    contacts.push(record);
                }
            }
            Ok(())
        };
        if self.handles_synced {
            for &handle in &self.bound_handles {
                for pair in context.contact_pairs_with(handle) {
                    let other = if pair.collider1 == handle {
                        pair.collider2
                    } else {
                        pair.collider1
                    };
                    let other_slot = other.into_raw_parts().0 as usize;
                    let state = self.bound_slots.get(other_slot).copied().unwrap_or(0);
                    if state == 0 || (state == 1 && pair.collider1 != handle) {
                        continue;
                    }
                    record_pair(pair, false)?;
                }
            }
        } else {
            for pair in context.contact_pairs() {
                record_pair(pair, true)?;
            }
        }
        contacts.sort_by(|a, b| {
            a.sources
                .cmp(&b.sources)
                .then(a.colliders.cmp(&b.colliders))
                .then(a.subshapes.cmp(&b.subshapes))
                .then(a.normal.x.total_cmp(&b.normal.x))
                .then(a.normal.y.total_cmp(&b.normal.y))
                .then(a.point.x.total_cmp(&b.point.x))
                .then(a.point.y.total_cmp(&b.point.y))
                .then(a.separation.total_cmp(&b.separation))
        });
        Ok(contacts)
    }

    fn record(&mut self, batch: ContactBatch) -> Result<(), CaptureRejection> {
        let records = self.records + batch.contacts.len() + batch.events.len();
        if records > self.config.max_records_per_step {
            return Err(CaptureRejection::StepLimit);
        }
        self.records = records;
        self.batches.push(batch);
        Ok(())
    }

    fn capture_batch(
        &mut self,
        context: &SolverContactBatchContext<'_>,
        substep: usize,
    ) -> Result<(), CaptureRejection> {
        let mut contacts = self.contacts(context)?;
        // The pairs that start or continue an episode, with their fastest
        // approach.
        let mut acting = BTreeMap::<_, f32>::new();
        for record in &contacts {
            if self.acting(record, context.dt) {
                acting
                    .entry(record.sources)
                    .and_modify(|speed| *speed = speed.max(record.closing_speed))
                    .or_insert(record.closing_speed);
            }
        }
        let mut episodes = self.episodes.clone();
        let mut events = Vec::new();
        episodes.retain(|sources, episode| {
            if acting.remove(sources).is_some() {
                episode.absent_seconds = 0.0;
                return true;
            }
            episode.absent_seconds += f64::from(context.dt);
            if episode.absent_seconds < f64::from(self.config.separation_grace_seconds) {
                return true;
            }
            events.push(EpisodeEvent {
                id: episode.id,
                sources: *sources,
                transition: EpisodeTransition::End,
                closing_speed: 0.0,
            });
            false
        });
        // Only new pairs remain in acting. Admit all of them or none, so
        // traversal order cannot choose which impacts get charged. Even if
        // they don't fit, the scan saw every old pair. Keep its timers and
        // report its ends together, within the same step's record budget.
        if episodes.len() + acting.len() > self.config.max_episodes {
            if !events.is_empty() {
                self.record(ContactBatch {
                    substep,
                    duration: context.dt,
                    contacts: Vec::new(),
                    events,
                })?;
            }
            self.episodes = episodes;
            return Err(CaptureRejection::EpisodeLimit);
        }
        let mut next_episode = self.next_episode;
        for (sources, speed) in acting {
            let id = EpisodeId(next_episode);
            next_episode = next_episode
                .checked_add(1)
                .ok_or(CaptureRejection::IdentityExhausted)?;
            episodes.insert(
                sources,
                Episode {
                    id,
                    absent_seconds: 0.0,
                },
            );
            events.push(EpisodeEvent {
                id,
                sources,
                closing_speed: speed,
                transition: if speed > self.config.min_approach_speed {
                    EpisodeTransition::Impact
                } else {
                    EpisodeTransition::Support
                },
            });
        }
        events.sort_by_key(|e| e.sources);
        for record in &mut contacts {
            record.episode = episodes.get(&record.sources).map(|e| e.id);
        }
        self.record(ContactBatch {
            substep,
            duration: context.dt,
            contacts,
            events,
        })?;
        self.episodes = episodes;
        self.next_episode = next_episode;
        Ok(())
    }
}

fn body_state(body: &RigidBody, point: Vector, id: BodyId) -> ContactBodyState {
    let dynamic = body.is_dynamic();
    // Rapier refreshes `center_of_mass()` in the solve, after this hook, so
    // after a CCD substep it is still where the body was a substep earlier.
    let center = body
        .mass_properties()
        .local_mprops
        .world_com(body.position());
    ContactBodyState {
        body: id,
        kind: match body.body_type() {
            RigidBodyType::Dynamic => BodyKind::Dynamic,
            RigidBodyType::Fixed => BodyKind::Fixed,
            RigidBodyType::KinematicPositionBased => BodyKind::KinematicPosition,
            RigidBodyType::KinematicVelocityBased => BodyKind::KinematicVelocity,
        },
        center_of_mass: from_rapier(center),
        point_velocity: from_rapier(body.vels().velocity_at_point(point, center)),
        angular_velocity: body.angvel(),
        inverse_mass: if dynamic {
            from_rapier(body.mass_properties().effective_inv_mass)
        } else {
            Vec2::ZERO
        },
        inverse_inertia: if dynamic {
            body.mass_properties().effective_world_inv_inertia
        } else {
            0.0
        },
        sleeping: body.is_sleeping(),
    }
}

fn finite_record(r: &ContactRecord) -> bool {
    finite_vec2(r.point)
        && finite_vec2(r.normal)
        && r.separation.is_finite()
        && r.closing_speed.is_finite()
        && r.tangent_speed.is_finite()
        && r.bodies.iter().all(|b| {
            finite_vec2(b.center_of_mass)
                && finite_vec2(b.point_velocity)
                && finite_vec2(b.inverse_mass)
                && b.inverse_inertia.is_finite()
                && b.angular_velocity.is_finite()
        })
}

/// Temporary controls supplied only by a fully admitted arrival operation.
pub(super) trait ArrivalControl: Sync {
    fn preview(&self) -> bool;
    fn filter(&self, context: &mut ContactModificationContext);
    fn observe(&self, context: &SolverContactBatchContext);
}

/// Filters speculative solver contacts generated by `soft_ccd_prediction` when
/// the two subshapes' swept motion over the step does not actually intersect.
#[derive(Clone, Copy)]
struct SweptSide<'a> {
    collider: &'a Collider,
    subshape: u32,
    subshape_pos: Option<Pose>,
    body: Option<&'a RigidBody>,
    velocity: Vector,
    angvel: f32,
}

impl<'a> SweptSide<'a> {
    fn with_velocity(self, velocity: Vector) -> Self {
        Self { velocity, ..self }
    }

    fn world_pose(self, local: Option<Pose>) -> Pose {
        match local {
            Some(local) => *self.collider.position() * local,
            None => *self.collider.position(),
        }
    }

    fn motion(
        self,
        local: Option<Pose>,
        world: Pose,
    ) -> rapier2d::parry::query::NonlinearRigidMotion {
        use rapier2d::parry::query::NonlinearRigidMotion;

        let Some(rb) = self.body else {
            return NonlinearRigidMotion::constant_position(world);
        };
        let wrt_body = match (self.collider.position_wrt_parent(), local) {
            (Some(p), Some(s)) => *p * s,
            (Some(p), None) => *p,
            (None, Some(s)) => s,
            (None, None) => Pose::IDENTITY,
        };
        NonlinearRigidMotion::new(
            *rb.position(),
            rb.local_center_of_mass(),
            self.velocity,
            self.angvel,
        )
        .prepend(wrt_body)
    }
}

/// Linearized speculative contact planes otherwise stop fast projectiles on
/// convex corners that their true swept path clears.
#[derive(Clone, Copy)]
pub(super) struct SpeculativeSweep {
    pub gravity: Vector,
    pub dt: f32,
    pub solver_iterations: usize,
}

impl SpeculativeSweep {
    pub(super) const DISABLED: Self = Self {
        gravity: Vector::ZERO,
        dt: 0.0,
        solver_iterations: 1,
    };

    fn chord_velocity(self, body: &RigidBody, with_gravity: bool) -> Vector {
        if body.is_fixed() {
            return Vector::ZERO;
        }
        if body.body_type() == RigidBodyType::KinematicPositionBased {
            let center = body.local_center_of_mass();
            return (*body.next_position() * center - *body.position() * center) / self.dt;
        }
        let mut vel = body.linvel();
        if with_gravity && body.is_dynamic() {
            let sub_dt = self.dt / self.solver_iterations.max(1) as f32;
            vel += self.gravity * (0.5 * body.gravity_scale() * (self.dt + sub_dt));
        }
        vel
    }

    fn angular_velocity(self, body: &RigidBody) -> f32 {
        if body.is_fixed() {
            return 0.0;
        }
        if body.body_type() == RigidBodyType::KinematicPositionBased {
            return (body.next_position().rotation * body.rotation().inverse()).angle() / self.dt;
        }
        body.angvel()
    }

    fn subshape_hits(self, first: SweptSide<'_>, second: SweptSide<'_>) -> bool {
        use rapier2d::parry::query::{
            DefaultQueryDispatcher, QueryDispatcher, ShapeCastOptions, cast_shapes,
        };
        use rapier2d::parry::shape::Shape;

        let ang1 = first.angvel;
        let ang2 = second.angvel;
        let test =
            |local1: Option<Pose>, shape1: &dyn Shape, local2: Option<Pose>, shape2: &dyn Shape| {
                let world1 = first.world_pose(local1);
                let world2 = second.world_pose(local2);
                if ang1 == 0.0 && ang2 == 0.0 {
                    let options = ShapeCastOptions {
                        max_time_of_impact: self.dt,
                        stop_at_penetration: true,
                        ..Default::default()
                    };
                    !matches!(
                        cast_shapes(
                            &world1,
                            first.velocity,
                            shape1,
                            &world2,
                            second.velocity,
                            shape2,
                            options,
                        ),
                        Ok(None)
                    )
                } else {
                    let m1 = first.motion(local1, world1);
                    let m2 = second.motion(local2, world2);
                    !matches!(
                        DefaultQueryDispatcher
                            .cast_shapes_nonlinear(&m1, shape1, &m2, shape2, 0.0, self.dt, true,),
                        Ok(None)
                    )
                }
            };

        let with_sub2 = |local1: Option<Pose>, shape1: &dyn Shape| {
            let s2 = second.collider.shape();
            if let Some(comp2) = s2.as_composite_shape() {
                let mut hit = true;
                comp2.map_part_at(second.subshape, &mut |part_pos, part_shape, _| {
                    hit = test(
                        local1,
                        shape1,
                        second.subshape_pos.or(part_pos.copied()),
                        part_shape,
                    );
                });
                hit
            } else {
                test(local1, shape1, second.subshape_pos, s2)
            }
        };

        let s1 = first.collider.shape();
        if let Some(comp1) = s1.as_composite_shape() {
            let mut hit = true;
            comp1.map_part_at(first.subshape, &mut |part_pos, part_shape, _| {
                hit = with_sub2(first.subshape_pos.or(part_pos.copied()), part_shape);
            });
            hit
        } else {
            with_sub2(first.subshape_pos, s1)
        }
    }

    fn prune(self, context: &mut ContactModificationContext) {
        if self.dt <= 0.0
            || context.solver_contacts.is_empty()
            || !context.solver_contacts.iter().all(|c| c.dist > 0.0)
        {
            return;
        }
        let rb1 = context.rigid_body1.and_then(|h| context.bodies.get(h));
        let rb2 = context.rigid_body2.and_then(|h| context.bodies.get(h));
        let soft1 = rb1.is_some_and(|rb| rb.soft_ccd_prediction() > 0.0);
        let soft2 = rb2.is_some_and(|rb| rb.soft_ccd_prediction() > 0.0);
        if !soft1 && !soft2 {
            return;
        }
        // Applied forces or torques curve the step away from the gravity-only
        // chord; retain speculative contacts conservatively when present.
        let has_applied_loads = |rb: Option<&RigidBody>| {
            rb.is_some_and(|rb| {
                rb.is_dynamic() && (rb.user_force() != Vector::ZERO || rb.user_torque() != 0.0)
            })
        };
        if has_applied_loads(rb1) || has_applied_loads(rb2) {
            return;
        }
        let first = SweptSide {
            collider: &context.colliders[context.collider1],
            subshape: context.manifold.subshape1,
            subshape_pos: context.manifold.subshape_pos1,
            body: rb1,
            velocity: rb1.map_or(Vector::ZERO, |rb| self.chord_velocity(rb, true)),
            angvel: rb1.map_or(0.0, |rb| self.angular_velocity(rb)),
        };
        let second = SweptSide {
            collider: &context.colliders[context.collider2],
            subshape: context.manifold.subshape2,
            subshape_pos: context.manifold.subshape_pos2,
            body: rb2,
            velocity: rb2.map_or(Vector::ZERO, |rb| self.chord_velocity(rb, true)),
            angvel: rb2.map_or(0.0, |rb| self.angular_velocity(rb)),
        };
        if self.subshape_hits(first, second) {
            return;
        }
        // A non-soft-CCD dynamic body (e.g. a grounded tank) may be supported
        // against gravity during the step; keep the contact if the sweep still
        // meets it at its unsupported-free velocity too.
        if self.gravity != Vector::ZERO {
            if !soft1
                && let Some(rb) = rb1
                && rb.is_dynamic()
                && rb.gravity_scale() != 0.0
                && self.subshape_hits(first.with_velocity(rb.linvel()), second)
            {
                return;
            }
            if !soft2
                && let Some(rb) = rb2
                && rb.is_dynamic()
                && rb.gravity_scale() != 0.0
                && self.subshape_hits(first, second.with_velocity(rb.linvel()))
            {
                return;
            }
        }
        context.solver_contacts.clear();
    }
}

pub(super) struct Hooks<'a> {
    pub report_applied_contact_impulses: bool,
    pub arrival: Option<&'a dyn ArrivalControl>,
    pub flight: Option<&'a std::sync::atomic::AtomicBool>,
    pub speculative: SpeculativeSweep,
    pub drives: surface_drive::DriveHooks<'a>,
    pub loading: Option<Mutex<&'a mut LoadingState>>,
    pub external_constraints: bool,
    /// The entities that pass through each other, which make no contact.
    pub passes: PassThrough<'a>,
}

impl PhysicsHooks for Hooks<'_> {
    fn report_applied_contact_impulses(&self) -> bool {
        self.report_applied_contact_impulses
    }

    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        (!self
            .passes
            .between(context.colliders, context.collider1, context.collider2))
        .then_some(SolverFlags::COMPUTE_IMPULSES)
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        if let Some(arrival) = self.arrival {
            arrival.filter(context);
        }
        if let Some(failed) = self.flight {
            if context
                .solver_contacts
                .iter()
                .any(|c| !c.dist.is_finite() || c.dist <= 0.0)
            {
                failed.store(true, std::sync::atomic::Ordering::Relaxed);
            } else {
                context.solver_contacts.clear();
            }
        }
        self.speculative.prune(context);
        self.drives.modify_solver_contacts(context);
    }
    fn modify_solver_contacts_batch(&self, context: &mut SolverContactBatchContext) {
        if self.arrival.is_some_and(ArrivalControl::preview) {
            context.dt = 0.0;
        }
        if let Some(state) = &self.loading {
            state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .capture(context, self.external_constraints);
        }
        if let Some(arrival) = self.arrival {
            arrival.observe(context);
        }
    }
}

impl PhysicsWorld {
    /// Enable once for this world's lifetime. Reconfiguration cannot reset
    /// incarnation counters and accidentally revive stale tokens.
    pub fn enable_loading_capture(&mut self, config: CaptureConfig) -> Result<(), LoadingError> {
        if !config.valid() {
            return Err(LoadingError::InvalidConfig);
        }
        if self.loading.is_some() {
            return Err(LoadingError::AlreadyEnabled);
        }
        self.loading = Some(LoadingState::new(config));
        Ok(())
    }

    /// Let a speculative contact whose approach closes its gap within the
    /// substep start or continue an episode, as a touching contact does.
    /// Rapier's solver stops most impacts on such a contact before the bodies
    /// touch, so without this an impact's episode starts on whatever approach
    /// the solver left, if it starts at all. Physics is unchanged. The
    /// material response admits only touching contacts, so a world uses one
    /// or the other. Snapshots and clones keep the setting.
    pub fn enable_speculative_arrivals(&mut self) -> Result<(), LoadingError> {
        let state = self.loading.as_mut().ok_or(LoadingError::Disabled)?;
        if state.speculative_arrivals {
            return Err(LoadingError::AlreadyEnabled);
        }
        if state.response.is_some() {
            return Err(LoadingError::Incompatible);
        }
        state.speculative_arrivals = true;
        Ok(())
    }

    /// Whether this world's capture admits speculative arrivals.
    pub fn admits_speculative_arrivals(&self) -> bool {
        self.loading
            .as_ref()
            .is_some_and(|s| s.speculative_arrivals)
    }

    pub fn create_loading_region(
        &mut self,
        id: RegionId,
        body: BodyId,
    ) -> Result<RegionToken, LoadingError> {
        if id.entity != body.entity || !self.contains_body(body) {
            return Err(LoadingError::UnknownBody);
        }
        let state = self.loading.as_mut().ok_or(LoadingError::Disabled)?;
        let token = state.next_token(id, 1)?;
        state.admit(token, body);
        state.invalidate_gravity(response::gravity::Invalidation::ExternalEdit);
        Ok(token)
    }

    /// One collider describes one host-declared physical patch in this slice.
    /// Compound subshape IDs remain in records, but independent subshapes must
    /// use separate colliders/sources until per-feature binding is implemented.
    pub fn bind_loading_collider(
        &mut self,
        collider: ColliderId,
        source: ContactSource,
    ) -> Result<(), LoadingError> {
        let parent = self
            .collider_indices
            .get(&collider)
            .map(|i| self.colliders[*i].parent)
            .ok_or(LoadingError::InvalidBinding)?;
        let state = self.loading.as_mut().ok_or(LoadingError::Disabled)?;
        if !state.live(source.region) {
            return Err(LoadingError::StaleRegion);
        }
        if state.regions[&source.region.id].body != parent {
            return Err(LoadingError::InvalidBinding);
        }
        if state
            .bindings
            .get(&collider)
            .is_some_and(|old| *old != source)
        {
            return Err(LoadingError::InvalidBinding);
        }
        if !state.bindings.contains_key(&collider)
            && state.bindings.len() == state.config.max_bindings
        {
            return Err(LoadingError::Capacity);
        }
        if state.bindings.insert(collider, source).is_none() {
            state.invalidate_arrival_proofs();
        }
        Ok(())
    }

    /// The patch a collider is bound to, if any.
    pub fn loading_binding(&self, collider: ColliderId) -> Option<ContactSource> {
        self.loading.as_ref()?.bindings.get(&collider).copied()
    }

    pub fn retire_loading_region(&mut self, token: RegionToken) -> bool {
        self.loading.as_mut().is_some_and(|s| s.retire(token))
    }
    pub fn loading_region_is_live(&self, token: RegionToken) -> bool {
        self.loading.as_ref().is_some_and(|s| s.live(token))
    }
    /// The body a live region belongs to.
    pub fn loading_region_body(&self, token: RegionToken) -> Option<BodyId> {
        let entry = self.loading.as_ref()?.regions.get(&token.id)?;
        (entry.token == token).then_some(entry.body)
    }
    /// Last positive step's captures, or empty after a paused/invalid step.
    /// A substep refused at the episode limit can still report confirmed
    /// ends, with no contacts or starts. See [`Self::loading_diagnostics`].
    pub fn loading_batches(&self) -> &[ContactBatch] {
        self.loading.as_ref().map_or(&[], |s| &s.batches)
    }
    pub fn loading_diagnostics(&self) -> CaptureDiagnostics {
        self.loading
            .as_ref()
            .map_or(CaptureDiagnostics::default(), |s| s.diagnostics)
    }
}

#[cfg(test)]
mod tests;
