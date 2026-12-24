use crate::alloc_prelude::*;
#[cfg(feature = "parallel")]
use rayon::prelude::*;

use crate::data::Coarena;
use crate::data::graph::EdgeIndex;
use crate::dynamics::{
    CoefficientCombineRule, ImpulseJointSet, IslandManager, RigidBodyDominance, RigidBodyHandle,
    RigidBodySet, RigidBodyType,
};
use crate::geometry::pair_bits::PairBits;
use crate::geometry::{
    BoundingVolume, BroadPhasePairEvent, ColliderChanges, ColliderGraphIndex, ColliderHandle,
    ColliderPair, ColliderSet, CollisionEvent, ContactData, ContactManifold, ContactManifoldData,
    ContactPair, InteractionGraph, IntersectionPair, SolverContact, SolverFlags,
    TemporaryInteractionIndex,
};
use crate::math::{MAX_MANIFOLD_POINTS, Real};
use crate::pipeline::{
    ActiveEvents, ActiveHooks, ContactModificationContext, EventHandler, PairFilterContext,
    PhysicsHooks,
};
use crate::prelude::{CollisionEventFlags, MultibodyJointSet};
use alloc::sync::Arc;
use parry::query::{DefaultQueryDispatcher, PersistentQueryDispatcher};
use parry::utils::PoseOpt;
use parry::utils::hashmap::HashMap;

#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
struct ColliderGraphIndices {
    contact_graph_index: ColliderGraphIndex,
    intersection_graph_index: ColliderGraphIndex,
}

impl ColliderGraphIndices {
    fn invalid() -> Self {
        Self {
            contact_graph_index: InteractionGraph::<(), ()>::invalid_graph_index(),
            intersection_graph_index: InteractionGraph::<(), ()>::invalid_graph_index(),
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum PairRemovalMode {
    FromContactGraph,
    FromIntersectionGraph,
    Auto,
}

/// The narrow-phase collision detector that computes precise contact points between colliders.
///
/// After the broad-phase quickly filters out distant object pairs, the narrow-phase performs
/// detailed geometric computations to find exact:
/// - Contact points (where surfaces touch)
/// - Contact normals (which direction surfaces face)
/// - Penetration depths (how much objects overlap)
///
/// You typically don't interact with this directly - it's managed by [`PhysicsPipeline::step`](crate::pipeline::PhysicsPipeline::step).
/// However, you can access it to query contact information or intersection state between specific colliders.
///
/// **For spatial queries** (raycasts, shape casts), use [`QueryPipeline`](crate::pipeline::QueryPipeline) instead.
#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Clone)]
pub struct NarrowPhase {
    #[cfg_attr(
        feature = "serde-serialize",
        serde(skip, default = "crate::geometry::default_persistent_query_dispatcher")
    )]
    query_dispatcher: Arc<dyn PersistentQueryDispatcher<ContactManifoldData, ContactData>>,
    contact_graph: InteractionGraph<ColliderHandle, ContactPair>,
    intersection_graph: InteractionGraph<ColliderHandle, IntersectionPair>,
    graph_indices: Coarena<ColliderGraphIndices>,
    // Derived from the contact graph. A restored snapshot needs one lazy rebuild.
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    contact_slots: Option<PairBits>,
    // Opt-in flag for Spacewars' specialized 2D narrow-phase paths (direct
    // ball-ball, convex-polygon-ball, polyline clear-disk, and stateless
    // compound traversal). Default false and reset by `set_query_dispatcher`
    // so custom dispatchers are never bypassed.
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    fast_2d_narrow_phase: bool,
    // When true (with `fast_2d_narrow_phase`), separated ball-ball pairs with
    // no existing manifold or workspace skip allocating an empty manifold,
    // matching dispatchers that only allocate when a contact point exists.
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    skip_empty_ball_manifolds: bool,
    // Optional bounded fork-join callback for deterministic 2-thread contact
    // updates. Pairs with custom hooks and all island/event transitions replay
    // sequentially in exact edge order on the calling thread.
    #[cfg(not(feature = "parallel"))]
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    parallel_join: Option<fn(&mut (dyn FnMut() + Send), &mut (dyn FnMut() + Send))>,
    /// Ascending indices into `contact_graph.graph.edges` for edges that may
    /// hold active contacts after `compute_contacts`. Invalidated on any graph
    /// edge/node removal or deserialization.
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    active_edge_indices: Vec<u32>,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    active_edges_valid: bool,
}

pub enum ActiveContactPairs<'a> {
    Indexed {
        edges: &'a [crate::data::graph::Edge<ContactPair>],
        indices: core::slice::Iter<'a, u32>,
    },
    Full(core::slice::Iter<'a, crate::data::graph::Edge<ContactPair>>),
}

impl<'a> Iterator for ActiveContactPairs<'a> {
    type Item = &'a ContactPair;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            ActiveContactPairs::Indexed { edges, indices } => {
                for &idx in indices.by_ref() {
                    let pair = &edges[idx as usize].weight;
                    if !pair.no_active_contacts && !pair.manifolds.is_empty() {
                        return Some(pair);
                    }
                }
                None
            }
            ActiveContactPairs::Full(iter) => {
                for edge in iter.by_ref() {
                    if !edge.weight.no_active_contacts && !edge.weight.manifolds.is_empty() {
                        return Some(&edge.weight);
                    }
                }
                None
            }
        }
    }
}

pub(crate) type ContactManifoldIndex = usize;

impl Default for NarrowPhase {
    fn default() -> Self {
        Self::new()
    }
}

impl NarrowPhase {
    /// Creates a new empty narrow-phase.
    pub fn new() -> Self {
        Self::with_query_dispatcher(DefaultQueryDispatcher)
    }

    /// Creates a new empty narrow-phase with a custom query dispatcher.
    pub fn with_query_dispatcher<D>(d: D) -> Self
    where
        D: 'static + PersistentQueryDispatcher<ContactManifoldData, ContactData>,
    {
        Self {
            query_dispatcher: Arc::new(d),
            contact_graph: InteractionGraph::new(),
            intersection_graph: InteractionGraph::new(),
            graph_indices: Coarena::new(),
            contact_slots: Some(PairBits::default()),
            fast_2d_narrow_phase: false,
            skip_empty_ball_manifolds: false,
            #[cfg(not(feature = "parallel"))]
            parallel_join: None,
            active_edge_indices: Vec::new(),
            active_edges_valid: true,
        }
    }

    /// The query dispatcher used by this narrow-phase to select the right collision-detection
    /// algorithms depending on the shape types.
    pub fn query_dispatcher(
        &self,
    ) -> &dyn PersistentQueryDispatcher<ContactManifoldData, ContactData> {
        &*self.query_dispatcher
    }

    /// Replace the query dispatcher without discarding the contact graph.
    /// The new dispatcher must accept the existing contact-manifold workspaces.
    pub fn set_query_dispatcher<D>(&mut self, dispatcher: D)
    where
        D: 'static + PersistentQueryDispatcher<ContactManifoldData, ContactData>,
    {
        self.query_dispatcher = Arc::new(dispatcher);
        self.fast_2d_narrow_phase = false;
        self.skip_empty_ball_manifolds = false;
    }

    /// Opt into specialized 2D narrow-phase fast paths compatible with
    /// `DefaultQueryDispatcher`. Reset automatically by `set_query_dispatcher`.
    pub fn set_fast_2d_narrow_phase(&mut self, enabled: bool) {
        self.fast_2d_narrow_phase = enabled;
    }

    /// Register a bounded fork-join runner for deterministic parallel contact
    /// detection when built without the `parallel` (rayon) feature.
    #[cfg(not(feature = "parallel"))]
    pub fn set_parallel_join(
        &mut self,
        join: Option<fn(&mut (dyn FnMut() + Send), &mut (dyn FnMut() + Send))>,
    ) {
        self.parallel_join = join;
    }

    /// Opt into skipping empty manifold allocation for separated ball-ball
    /// pairs that have no existing manifold or workspace.
    pub fn set_skip_empty_ball_manifolds(&mut self, skip: bool) {
        self.skip_empty_ball_manifolds = skip;
    }

    /// The contact graph containing all contact pairs and their contact information.
    pub fn contact_graph(&self) -> &InteractionGraph<ColliderHandle, ContactPair> {
        &self.contact_graph
    }

    /// The intersection graph containing all intersection pairs and their intersection information.
    pub fn intersection_graph(&self) -> &InteractionGraph<ColliderHandle, IntersectionPair> {
        &self.intersection_graph
    }

    /// All the contacts involving the given collider.
    ///
    /// It is strongly recommended to use the [`NarrowPhase::contact_pairs_with`] method instead. This
    /// method can be used if the generation number of the collider handle isn't known.
    #[inline]
    pub fn contact_pairs_with_unknown_gen(
        &self,
        collider: u32,
    ) -> impl Iterator<Item = &ContactPair> {
        self.graph_indices
            .get_unknown_gen(collider)
            .map(|id| {
                self.contact_graph
                    .graph
                    .edges(id.contact_graph_index)
                    .map(|e| e.weight())
            })
            .into_iter()
            .flatten()
    }

    /// All the contact pairs involving the given collider.
    ///
    /// The returned contact pairs identify pairs of colliders with intersecting bounding-volumes.
    /// To check if any geometric contact happened between the collider shapes, check
    /// [`ContactPair::has_any_active_contact`].
    #[inline]
    pub fn contact_pairs_with(
        &self,
        collider: ColliderHandle,
    ) -> impl Iterator<Item = &ContactPair> {
        self.graph_indices
            .get(collider.0)
            .map(|id| {
                self.contact_graph
                    .graph
                    .edges(id.contact_graph_index)
                    .map(|e| e.weight())
            })
            .into_iter()
            .flatten()
    }

    /// Visits each contact pair incident to `collider` without iterator adapter
    /// overhead or unused endpoint lookups. Stops early when `visit` returns
    /// `true`.
    #[inline]
    pub fn try_for_each_contact_pair_with(
        &self,
        collider: ColliderHandle,
        mut visit: impl FnMut(&ContactPair) -> bool,
    ) -> bool {
        let Some(id) = self.graph_indices.get(collider.0) else {
            return false;
        };
        for edge in self.contact_graph.graph.edges(id.contact_graph_index) {
            if visit(edge.weight()) {
                return true;
            }
        }
        false
    }

    /// All the intersection pairs involving the given collider.
    ///
    /// It is strongly recommended to use the [`NarrowPhase::intersection_pairs_with`]  method instead.
    /// This method can be used if the generation number of the collider handle isn't known.
    pub fn intersection_pairs_with_unknown_gen(
        &self,
        collider: u32,
    ) -> impl Iterator<Item = (ColliderHandle, ColliderHandle, bool)> + '_ {
        self.graph_indices
            .get_unknown_gen(collider)
            .map(|id| id.intersection_graph_index)
            .into_iter()
            .flat_map(move |id| {
                self.intersection_graph
                    .interactions_with(id)
                    .map(|e| (e.0, e.1, e.2.intersecting))
            })
    }

    /// All the intersection pairs involving the given collider, where at least one collider
    /// involved in the intersection is a sensor.
    ///
    /// The returned contact pairs identify pairs of colliders (where at least one is a sensor) with
    /// intersecting bounding-volumes. To check if any geometric overlap happened between the collider shapes, check
    /// the returned boolean.
    pub fn intersection_pairs_with(
        &self,
        collider: ColliderHandle,
    ) -> impl Iterator<Item = (ColliderHandle, ColliderHandle, bool)> + '_ {
        self.graph_indices
            .get(collider.0)
            .map(|id| id.intersection_graph_index)
            .into_iter()
            .flat_map(move |id| {
                self.intersection_graph
                    .interactions_with(id)
                    .map(|e| (e.0, e.1, e.2.intersecting))
            })
    }

    /// Returns the contact pair at the given temporary index.
    pub fn contact_pair_at_index(&self, id: TemporaryInteractionIndex) -> &ContactPair {
        &self.contact_graph.graph.edges[id.index()].weight
    }

    /// The contact pair involving two specific colliders.
    ///
    /// It is strongly recommended to use the [`NarrowPhase::contact_pair`] method instead. This
    /// method can be used if the generation number of the collider handle isn't known.
    ///
    /// If this returns `None`, there is no contact between the two colliders.
    /// If this returns `Some`, then there may be a contact between the two colliders. Check the
    /// result [`ContactPair::has_any_active_contact`] method to see if there is an actual contact.
    pub fn contact_pair_unknown_gen(&self, collider1: u32, collider2: u32) -> Option<&ContactPair> {
        let id1 = self.graph_indices.get_unknown_gen(collider1)?;
        let id2 = self.graph_indices.get_unknown_gen(collider2)?;
        self.contact_graph
            .interaction_pair(id1.contact_graph_index, id2.contact_graph_index)
            .map(|c| c.2)
    }

    /// The contact pair involving two specific colliders.
    ///
    /// If this returns `None`, there is no contact between the two colliders.
    /// If this returns `Some`, then there may be a contact between the two colliders. Check the
    /// result [`ContactPair::has_any_active_contact`] method to see if there is an actual contact.
    pub fn contact_pair(
        &self,
        collider1: ColliderHandle,
        collider2: ColliderHandle,
    ) -> Option<&ContactPair> {
        let id1 = self.graph_indices.get(collider1.0)?;
        let id2 = self.graph_indices.get(collider2.0)?;
        self.contact_graph
            .interaction_pair(id1.contact_graph_index, id2.contact_graph_index)
            .map(|c| c.2)
    }

    /// Sets `restitution` on all existing solver contacts of one manifold
    /// without altering contact-graph topology or active-contact presence,
    /// preserving `active_edge_indices`.
    pub(crate) fn set_manifold_restitution(
        &mut self,
        collider1: ColliderHandle,
        collider2: ColliderHandle,
        manifold: usize,
        coefficient: Real,
    ) -> bool {
        let Some(id1) = self.graph_indices.get(collider1.0) else {
            return false;
        };
        let Some(id2) = self.graph_indices.get(collider2.0) else {
            return false;
        };
        let Some(manifold) = self
            .contact_graph
            .interaction_pair_mut(id1.contact_graph_index, id2.contact_graph_index)
            .and_then(|(_, _, pair)| pair.manifolds.get_mut(manifold))
        else {
            return false;
        };
        for contact in &mut manifold.data.solver_contacts {
            contact.restitution = coefficient;
        }
        true
    }

    /// Clears restitution and warmstart impulses on one existing solver
    /// contact without altering contact-graph topology or active-contact
    /// presence, preserving `active_edge_indices`.
    #[cfg(all(feature = "alloc", feature = "dim2"))]
    pub(crate) fn clear_solver_contact_warmstart(
        &mut self,
        collider1: ColliderHandle,
        collider2: ColliderHandle,
        manifold: usize,
        contact: usize,
    ) {
        let id1 = self.graph_indices.get(collider1.0).unwrap();
        let id2 = self.graph_indices.get(collider2.0).unwrap();
        let pair = self
            .contact_graph
            .interaction_pair_mut(id1.contact_graph_index, id2.contact_graph_index)
            .unwrap()
            .2;
        let manifold = &mut pair.manifolds[manifold];
        let sc = &mut manifold.data.solver_contacts[contact];
        sc.restitution = 0.0;
        sc.warmstart_impulse = 0.0;
        sc.warmstart_tangent_impulse = na::zero();
        sc.warmstart_twist_impulse = 0.0;
        manifold.points[sc.contact_id[0] as usize].data = Default::default();
    }

    /// The intersection pair involving two specific colliders.
    ///
    /// It is strongly recommended to use the [`NarrowPhase::intersection_pair`] method instead. This
    /// method can be used if the generation number of the collider handle isn't known.
    ///
    /// If this returns `None` or `Some(false)`, then there is no intersection between the two colliders.
    /// If this returns `Some(true)`, then there may be an intersection between the two colliders.
    pub fn intersection_pair_unknown_gen(&self, collider1: u32, collider2: u32) -> Option<bool> {
        let id1 = self.graph_indices.get_unknown_gen(collider1)?;
        let id2 = self.graph_indices.get_unknown_gen(collider2)?;
        self.intersection_graph
            .interaction_pair(id1.intersection_graph_index, id2.intersection_graph_index)
            .map(|c| c.2.intersecting)
    }

    /// The intersection pair involving two specific colliders.
    ///
    /// If this returns `None` or `Some(false)`, then there is no intersection between the two colliders.
    /// If this returns `Some(true)`, then there may be an intersection between the two colliders.
    pub fn intersection_pair(
        &self,
        collider1: ColliderHandle,
        collider2: ColliderHandle,
    ) -> Option<bool> {
        let id1 = self.graph_indices.get(collider1.0)?;
        let id2 = self.graph_indices.get(collider2.0)?;
        self.intersection_graph
            .interaction_pair(id1.intersection_graph_index, id2.intersection_graph_index)
            .map(|c| c.2.intersecting)
    }

    /// All the contact pairs maintained by this narrow-phase.
    pub fn contact_pairs(&self) -> impl Iterator<Item = &ContactPair> {
        self.contact_graph.interactions()
    }

    /// Number of contact pairs currently tracked by this narrow-phase.
    #[inline]
    pub fn contact_pair_count(&self) -> usize {
        self.contact_graph.graph.edges.len()
    }

    /// Contact pairs that may hold at least one active solver contact.
    ///
    /// Uses the compact active-edge index populated by `compute_contacts` when
    /// valid, falling back to a full edge scan after graph mutations or
    /// snapshot restoration.
    #[inline]
    pub fn active_contact_pairs(&self) -> ActiveContactPairs<'_> {
        let edges = &self.contact_graph.graph.edges;
        if self.active_edges_valid {
            ActiveContactPairs::Indexed {
                edges,
                indices: self.active_edge_indices.iter(),
            }
        } else {
            ActiveContactPairs::Full(edges.iter())
        }
    }

    /// All the intersection pairs maintained by this narrow-phase.
    pub fn intersection_pairs(
        &self,
    ) -> impl Iterator<Item = (ColliderHandle, ColliderHandle, bool)> + '_ {
        self.intersection_graph
            .interactions_with_endpoints()
            .map(|e| (e.0, e.1, e.2.intersecting))
    }

    // #[cfg(feature = "parallel")]
    // pub(crate) fn contact_pairs_vec_mut(&mut self) -> &mut Vec<ContactPair> {
    //     &mut self.contact_graph.interactions
    // }

    /// Maintain the narrow-phase internal state by taking collider removal into account.
    #[profiling::function]
    pub fn handle_user_changes(
        &mut self,
        mut islands: Option<&mut IslandManager>,
        modified_colliders: &[ColliderHandle],
        removed_colliders: &[ColliderHandle],
        colliders: &mut ColliderSet,
        bodies: &mut RigidBodySet,
        events: &dyn EventHandler,
    ) {
        // TODO: avoid these hash-maps.
        // They are necessary to handle the swap-remove done internally
        // by the contact/intersection graphs when a node is removed.
        let mut prox_id_remap = HashMap::default();
        let mut contact_id_remap = HashMap::default();

        for collider in removed_colliders {
            // NOTE: if the collider does not have any graph indices currently, there is nothing
            // to remove in the narrow-phase for this collider.
            if let Some(graph_idx) = self
                .graph_indices
                .remove(collider.0, ColliderGraphIndices::invalid())
            {
                let intersection_graph_id = prox_id_remap
                    .get(collider)
                    .copied()
                    .unwrap_or(graph_idx.intersection_graph_index);
                let contact_graph_id = contact_id_remap
                    .get(collider)
                    .copied()
                    .unwrap_or(graph_idx.contact_graph_index);

                self.remove_collider(
                    intersection_graph_id,
                    contact_graph_id,
                    islands.as_deref_mut(),
                    colliders,
                    bodies,
                    &mut prox_id_remap,
                    &mut contact_id_remap,
                    events,
                );
            }
        }

        self.handle_user_changes_on_colliders(
            islands,
            modified_colliders,
            colliders,
            bodies,
            events,
        );
    }

    #[profiling::function]
    pub(crate) fn remove_collider(
        &mut self,
        intersection_graph_id: ColliderGraphIndex,
        contact_graph_id: ColliderGraphIndex,
        islands: Option<&mut IslandManager>,
        colliders: &mut ColliderSet,
        bodies: &mut RigidBodySet,
        prox_id_remap: &mut HashMap<ColliderHandle, ColliderGraphIndex>,
        contact_id_remap: &mut HashMap<ColliderHandle, ColliderGraphIndex>,
        events: &dyn EventHandler,
    ) {
        self.active_edges_valid = false;
        // Wake up every body in contact with the deleted collider and generate Stopped collision events.
        if let Some(islands) = islands {
            for (a, b, pair) in self.contact_graph.interactions_with(contact_graph_id) {
                if let Some(slots) = &mut self.contact_slots {
                    slots.remove(a, b);
                }
                if let Some(parent) = colliders.get(a).and_then(|c| c.parent.as_ref()) {
                    islands.wake_up(bodies, parent.handle, true)
                }

                if let Some(parent) = colliders.get(b).and_then(|c| c.parent.as_ref()) {
                    islands.wake_up(bodies, parent.handle, true)
                }

                if pair.start_event_emitted {
                    events.handle_collision_event(
                        bodies,
                        colliders,
                        CollisionEvent::Stopped(a, b, CollisionEventFlags::REMOVED),
                        Some(pair),
                    );
                }
            }
        } else {
            // If there is no island, don’t wake-up bodies, but do send the Stopped collision event.
            for (a, b, pair) in self.contact_graph.interactions_with(contact_graph_id) {
                if let Some(slots) = &mut self.contact_slots {
                    slots.remove(a, b);
                }
                if pair.start_event_emitted {
                    events.handle_collision_event(
                        bodies,
                        colliders,
                        CollisionEvent::Stopped(a, b, CollisionEventFlags::REMOVED),
                        Some(pair),
                    );
                }
            }
        }

        // Generate Stopped collision events for intersections.
        for (a, b, pair) in self
            .intersection_graph
            .interactions_with(intersection_graph_id)
        {
            if pair.start_event_emitted {
                events.handle_collision_event(
                    bodies,
                    colliders,
                    CollisionEvent::Stopped(
                        a,
                        b,
                        CollisionEventFlags::REMOVED | CollisionEventFlags::SENSOR,
                    ),
                    None,
                );
            }
        }

        // We have to manage the fact that one other collider will
        // have its graph index changed because of the node's swap-remove.
        if let Some(replacement) = self.intersection_graph.remove_node(intersection_graph_id) {
            if let Some(replacement) = self.graph_indices.get_mut(replacement.0) {
                replacement.intersection_graph_index = intersection_graph_id;
            } else {
                prox_id_remap.insert(replacement, intersection_graph_id);
                // I feel like this should never happen now that the narrow-phase is the one owning
                // the graph_indices. Let's put an unreachable in there and see if anybody still manages
                // to reach it. If nobody does, we will remove this.
                unreachable!();
            }
        }

        if let Some(replacement) = self.contact_graph.remove_node(contact_graph_id) {
            if let Some(replacement) = self.graph_indices.get_mut(replacement.0) {
                replacement.contact_graph_index = contact_graph_id;
            } else {
                contact_id_remap.insert(replacement, contact_graph_id);
                // I feel like this should never happen now that the narrow-phase is the one owning
                // the graph_indices. Let's put an unreachable in there and see if anybody still manages
                // to reach it. If nobody does, we will remove this.
                unreachable!();
            }
        }
    }

    #[profiling::function]
    pub(crate) fn handle_user_changes_on_colliders(
        &mut self,
        mut islands: Option<&mut IslandManager>,
        modified_colliders: &[ColliderHandle],
        colliders: &ColliderSet,
        bodies: &mut RigidBodySet,
        events: &dyn EventHandler,
    ) {
        let mut pairs_to_remove = vec![];

        for handle in modified_colliders {
            // NOTE: we use `get` because the collider may no longer
            //       exist if it has been removed.
            if let Some(co) = colliders.get(*handle) {
                if !co.changes.needs_narrow_phase_update() {
                    // No flag relevant to the narrow-phase is enabled for this collider.
                    continue;
                }

                if let Some(gid) = self.graph_indices.get(handle.0) {
                    // For each modified colliders, we need to wake-up the bodies it is in contact with
                    // so that the narrow-phase properly takes into account the change in, e.g.,
                    // collision groups. Waking up the modified collider's parent isn't enough because
                    // it could be a fixed or kinematic body which don't propagate the wake-up state.
                    if let Some(islands) = islands.as_deref_mut() {
                        if let Some(co_parent) = &co.parent {
                            islands.wake_up(bodies, co_parent.handle, true);
                        }

                        for inter in self
                            .contact_graph
                            .interactions_with(gid.contact_graph_index)
                        {
                            let other_handle = if *handle == inter.0 { inter.1 } else { inter.0 };
                            let other_parent = colliders
                                .get(other_handle)
                                .and_then(|co| co.parent.as_ref());

                            if let Some(other_parent) = other_parent {
                                islands.wake_up(bodies, other_parent.handle, true);
                            }
                        }
                    }

                    // For each collider which had their sensor status modified, we need
                    // to transfer their contact/intersection graph edges to the intersection/contact graph.
                    // To achieve this we will remove the relevant contact/intersection pairs form the
                    // contact/intersection graphs, and then add them into the other graph.
                    if co.changes.intersects(ColliderChanges::TYPE) {
                        if co.is_sensor() {
                            // Find the contact pairs for this collider and
                            // push them to `pairs_to_remove`.
                            for inter in self
                                .contact_graph
                                .interactions_with(gid.contact_graph_index)
                            {
                                pairs_to_remove.push((
                                    ColliderPair::new(inter.0, inter.1),
                                    PairRemovalMode::FromContactGraph,
                                ));
                            }
                        } else {
                            // Find the contact pairs for this collider and
                            // push them to `pairs_to_remove` if both involved
                            // colliders are not sensors.
                            for inter in self
                                .intersection_graph
                                .interactions_with(gid.intersection_graph_index)
                                .filter(|(h1, h2, _)| {
                                    !colliders[*h1].is_sensor() && !colliders[*h2].is_sensor()
                                })
                            {
                                pairs_to_remove.push((
                                    ColliderPair::new(inter.0, inter.1),
                                    PairRemovalMode::FromIntersectionGraph,
                                ));
                            }
                        }
                    }

                    // NOTE: if a collider only changed parent, we don’t need to remove it from any
                    //       of the graphs as re-parenting doesn’t change the sensor status of a
                    //       collider. If needed, their collision/intersection data will be
                    //       updated/removed automatically in the contact or intersection update
                    //       functions.
                }
            }
        }

        // Remove the pair from the relevant graph.
        for pair in &pairs_to_remove {
            self.remove_pair(
                islands.as_deref_mut(),
                colliders,
                bodies,
                &pair.0,
                events,
                pair.1,
            );
        }

        // Add the removed pair to the relevant graph.
        for pair in pairs_to_remove {
            self.add_pair(colliders, &pair.0);
        }
    }

    #[profiling::function]
    fn remove_pair(
        &mut self,
        islands: Option<&mut IslandManager>,
        colliders: &ColliderSet,
        bodies: &mut RigidBodySet,
        pair: &ColliderPair,
        events: &dyn EventHandler,
        mode: PairRemovalMode,
    ) {
        if let (Some(co1), Some(co2)) =
            (colliders.get(pair.collider1), colliders.get(pair.collider2))
        {
            // TODO: could we just unwrap here?
            // Don't we have the guarantee that we will get a `AddPair` before a `DeletePair`?
            if let (Some(gid1), Some(gid2)) = (
                self.graph_indices.get(pair.collider1.0),
                self.graph_indices.get(pair.collider2.0),
            ) {
                if mode == PairRemovalMode::FromIntersectionGraph
                    || (mode == PairRemovalMode::Auto && (co1.is_sensor() || co2.is_sensor()))
                {
                    let intersection = self
                        .intersection_graph
                        .remove_edge(gid1.intersection_graph_index, gid2.intersection_graph_index);

                    // Emit an intersection lost event if we had an intersection before removing the edge.
                    if let Some(mut intersection) = intersection {
                        if intersection.intersecting
                            && (co1.flags.active_events | co2.flags.active_events)
                                .contains(ActiveEvents::COLLISION_EVENTS)
                        {
                            intersection.emit_stop_event(
                                bodies,
                                colliders,
                                pair.collider1,
                                pair.collider2,
                                events,
                            )
                        }
                    }
                } else {
                    let contact_pair = self
                        .contact_graph
                        .remove_edge(gid1.contact_graph_index, gid2.contact_graph_index);

                    // Emit a contact stopped event if we had a contact before removing the edge.
                    // Also wake up the dynamic bodies that were in contact.
                    if let Some(mut ctct) = contact_pair {
                        self.active_edges_valid = false;
                        if let Some(slots) = &mut self.contact_slots {
                            slots.remove(pair.collider1, pair.collider2);
                        }
                        if ctct.has_any_active_contact() {
                            if let Some(islands) = islands {
                                if let Some(co_parent1) = &co1.parent {
                                    islands.wake_up(bodies, co_parent1.handle, true);
                                }

                                if let Some(co_parent2) = co2.parent {
                                    islands.wake_up(bodies, co_parent2.handle, true);
                                }
                            }

                            if (co1.flags.active_events | co2.flags.active_events)
                                .contains(ActiveEvents::COLLISION_EVENTS)
                            {
                                ctct.emit_stop_event(bodies, colliders, events);
                            }
                        }
                    }
                }
            }
        }
    }

    #[profiling::function]
    fn add_pair(&mut self, colliders: &ColliderSet, pair: &ColliderPair) {
        if let (Some(co1), Some(co2)) =
            (colliders.get(pair.collider1), colliders.get(pair.collider2))
        {
            // These colliders have no parents - continue.

            let (gid1, gid2) = self.graph_indices.ensure_pair_exists(
                pair.collider1.0,
                pair.collider2.0,
                ColliderGraphIndices::invalid(),
            );

            if co1.is_sensor() || co2.is_sensor() {
                // NOTE: the collider won't have a graph index as long
                // as it does not interact with anything.
                if !InteractionGraph::<(), ()>::is_graph_index_valid(gid1.intersection_graph_index)
                {
                    gid1.intersection_graph_index =
                        self.intersection_graph.graph.add_node(pair.collider1);
                }

                if !InteractionGraph::<(), ()>::is_graph_index_valid(gid2.intersection_graph_index)
                {
                    gid2.intersection_graph_index =
                        self.intersection_graph.graph.add_node(pair.collider2);
                }

                if self
                    .intersection_graph
                    .graph
                    .find_edge(gid1.intersection_graph_index, gid2.intersection_graph_index)
                    .is_none()
                {
                    let _ = self.intersection_graph.add_edge(
                        gid1.intersection_graph_index,
                        gid2.intersection_graph_index,
                        IntersectionPair::new(),
                    );
                }
            } else {
                // NOTE: same code as above, but for the contact graph.
                // TODO: refactor both pieces of code somehow?

                // NOTE: the collider won't have a graph index as long
                // as it does not interact with anything.
                if !InteractionGraph::<(), ()>::is_graph_index_valid(gid1.contact_graph_index) {
                    gid1.contact_graph_index = self.contact_graph.graph.add_node(pair.collider1);
                }

                if !InteractionGraph::<(), ()>::is_graph_index_valid(gid2.contact_graph_index) {
                    gid2.contact_graph_index = self.contact_graph.graph.add_node(pair.collider2);
                }

                // Each live collider owns a distinct arena slot. Removing a
                // collider clears its incident pairs before a slot is reused.
                // A clear bit proves absence. Keep the original duplicate
                // check for possible repeats and out-of-range slots.
                let slots = self.contact_slots.get_or_insert_with(|| {
                    let mut bits = PairBits::default();
                    for (a, b, _) in self.contact_graph.interactions_with_endpoints() {
                        bits.insert(a, b);
                    }
                    bits
                });
                if slots.insert(pair.collider1, pair.collider2) == Some(true)
                    || self
                        .contact_graph
                        .graph
                        .find_edge(gid1.contact_graph_index, gid2.contact_graph_index)
                        .is_none()
                {
                    let interaction = ContactPair::new(pair.collider1, pair.collider2);
                    let _ = self.contact_graph.add_edge(
                        gid1.contact_graph_index,
                        gid2.contact_graph_index,
                        interaction,
                    );
                }
            }
        }
    }

    pub(crate) fn register_pairs(
        &mut self,
        mut islands: Option<&mut IslandManager>,
        colliders: &ColliderSet,
        bodies: &mut RigidBodySet,
        broad_phase_events: &[BroadPhasePairEvent],
        events: &dyn EventHandler,
    ) {
        for event in broad_phase_events {
            match event {
                BroadPhasePairEvent::AddPair(pair) => {
                    self.add_pair(colliders, pair);
                }
                BroadPhasePairEvent::DeletePair(pair) => {
                    self.remove_pair(
                        islands.as_deref_mut(),
                        colliders,
                        bodies,
                        pair,
                        events,
                        PairRemovalMode::Auto,
                    );
                }
            }
        }
    }

    #[profiling::function]
    pub(crate) fn compute_intersections(
        &mut self,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        hooks: &dyn PhysicsHooks,
        events: &dyn EventHandler,
    ) {
        let nodes = &self.intersection_graph.graph.nodes;
        let query_dispatcher = &*self.query_dispatcher;

        // TODO: don't iterate on all the edges.
        par_iter_mut!(&mut self.intersection_graph.graph.edges).for_each(|edge| {
            let handle1 = nodes[edge.source().index()].weight;
            let handle2 = nodes[edge.target().index()].weight;
            let had_intersection = edge.weight.intersecting;
            let co1 = &colliders[handle1];
            let co2 = &colliders[handle2];
            let rb_handle1 = co1.parent.map(|p| p.handle);
            let rb_handle2 = co2.parent.map(|p| p.handle);

            'emit_events: {
                if !co1.changes.needs_narrow_phase_update()
                    && !co2.changes.needs_narrow_phase_update()
                {
                    // No update needed for these colliders.
                    return;
                }

                if rb_handle1 == rb_handle2 && co1.parent.is_some() {
                    // Same parents. Ignore collisions.
                    edge.weight.intersecting = false;
                    break 'emit_events;
                }
                // TODO: avoid lookup into bodies.
                let mut rb_type1 = RigidBodyType::Fixed;
                let mut rb_type2 = RigidBodyType::Fixed;

                if let Some(co_parent1) = &co1.parent {
                    rb_type1 = bodies[co_parent1.handle].body_type;
                }

                if let Some(co_parent2) = &co2.parent {
                    rb_type2 = bodies[co_parent2.handle].body_type;
                }

                // Filter based on the rigid-body types.
                if !co1.flags.active_collision_types.test(rb_type1, rb_type2)
                    && !co2.flags.active_collision_types.test(rb_type1, rb_type2)
                {
                    edge.weight.intersecting = false;
                    break 'emit_events;
                }

                // Filter based on collision groups.
                if !co1.flags.collision_groups.test(co2.flags.collision_groups) {
                    edge.weight.intersecting = false;
                    break 'emit_events;
                }

                let active_hooks = co1.flags.active_hooks | co2.flags.active_hooks;

                if active_hooks.contains(ActiveHooks::FILTER_INTERSECTION_PAIR) {
                    let context = PairFilterContext {
                        bodies,
                        colliders,
                        rigid_body1: rb_handle1,
                        rigid_body2: rb_handle2,
                        collider1: handle1,
                        collider2: handle2,
                    };

                    if !hooks.filter_intersection_pair(&context) {
                        // No intersection allowed.
                        edge.weight.intersecting = false;
                        break 'emit_events;
                    }
                }

                let pos12 = co1.pos.inv_mul(&co2.pos);
                edge.weight.intersecting = query_dispatcher
                    .intersection_test(&pos12, &*co1.shape, &*co2.shape)
                    .unwrap_or(false);
            }

            let active_events = co1.flags.active_events | co2.flags.active_events;

            if active_events.contains(ActiveEvents::COLLISION_EVENTS)
                && had_intersection != edge.weight.intersecting
            {
                if edge.weight.intersecting {
                    edge.weight
                        .emit_start_event(bodies, colliders, handle1, handle2, events);
                } else {
                    edge.weight
                        .emit_stop_event(bodies, colliders, handle1, handle2, events);
                }
            }
        });
    }

    #[profiling::function]
    pub(crate) fn compute_contacts(
        &mut self,
        prediction_distance: Real,
        dt: Real,
        islands: &mut IslandManager,
        bodies: &mut RigidBodySet,
        colliders: &ColliderSet,
        impulse_joints: &ImpulseJointSet,
        multibody_joints: &MultibodyJointSet,
        hooks: &dyn PhysicsHooks,
        events: &dyn EventHandler,
    ) {
        // Invalidate the cached active-edge index before mutating pairs or
        // invoking user hooks so a caught panic falls back to a full scan.
        self.active_edges_valid = false;

        let query_dispatcher = &*self.query_dispatcher;
        #[cfg(feature = "dim2")]
        let fast_2d_narrow_phase = self.fast_2d_narrow_phase;
        #[cfg(feature = "dim2")]
        let skip_empty_ball_manifolds = fast_2d_narrow_phase && self.skip_empty_ball_manifolds;
        #[cfg(feature = "dim2")]
        let any_soft_ccd = skip_empty_ball_manifolds
            && bodies.iter().any(|(_, rb)| rb.soft_ccd_prediction() > 0.0);
        let has_disabled_impulse_joints = !impulse_joints.is_empty()
            && impulse_joints.iter().any(|(_, j)| !j.data.contacts_enabled);
        let mut disabled_joint_bits = [0u64; 16];
        let mut disabled_joint_overflow = false;
        if has_disabled_impulse_joints {
            for (_, j) in impulse_joints.iter() {
                if !j.data.contacts_enabled {
                    for h in [j.body1, j.body2] {
                        let slot = h.into_raw_parts().0 as usize;
                        if slot < 1024 {
                            disabled_joint_bits[slot >> 6] |= 1u64 << (slot & 63);
                        } else {
                            disabled_joint_overflow = true;
                        }
                    }
                }
            }
        }
        let has_multibody_joints = !multibody_joints.multibodies.is_empty();

        // Only wake the helper thread once contact-graph density enters dense
        // debris/rubble; quiet scenes and ordinary gameplay (< 1,000 edges)
        // finish well under frame budget on a single core with zero wakeups.
        const PARALLEL_MIN_EDGES: usize = 1_000;
        #[cfg(not(feature = "parallel"))]
        if let Some(join_fn) = self.parallel_join
            && self.contact_graph.graph.edges.len() >= PARALLEL_MIN_EDGES
        {
            use core::sync::atomic::{AtomicUsize, Ordering};

            const CHUNK_SIZE: usize = 64;
            let edges = &mut self.contact_graph.graph.edges;
            let edge_len = edges.len();
            assert!(edge_len <= u32::MAX as usize);
            let num_chunks = edge_len.div_ceil(CHUNK_SIZE);
            let next_chunk = AtomicUsize::new(0);

            #[derive(Copy, Clone)]
            struct SendEdgesPtr(*mut crate::data::graph::Edge<ContactPair>);
            impl SendEdgesPtr {
                #[inline(always)]
                fn as_ptr(self) -> *mut crate::data::graph::Edge<ContactPair> {
                    self.0
                }
            }
            // SAFETY: Each chunk index in `0..num_chunks` is claimed at most
            // once via bounded `compare_exchange_weak` (never wrapping past
            // `num_chunks`), so `[chunk*CHUNK_SIZE..end)` is disjoint across
            // all workers.
            unsafe impl Send for SendEdgesPtr {}
            unsafe impl Sync for SendEdgesPtr {}
            let edges_ptr = SendEdgesPtr(edges.as_mut_ptr());

            let mut def_l = Vec::<usize>::new();
            let mut def_r = Vec::<usize>::new();
            let mut tr_l = Vec::<(usize, Option<RigidBodyHandle>, Option<RigidBodyHandle>, bool)>::new();
            let mut tr_r = Vec::<(usize, Option<RigidBodyHandle>, Option<RigidBodyHandle>, bool)>::new();
            let mut act_l = core::mem::take(&mut self.active_edge_indices);
            act_l.clear();
            let mut act_r = Vec::<u32>::new();

            let bodies_ref: &RigidBodySet = bodies;
            let workers_completed = {
                let run_worker = |def: &mut Vec<usize>,
                                  tr: &mut Vec<(
                    usize,
                    Option<RigidBodyHandle>,
                    Option<RigidBodyHandle>,
                    bool,
                )>,
                                  act: &mut Vec<u32>| {
                    #[cfg(feature = "dim2")]
                    let mut cached_polyline_disk = None;
                    loop {
                        let chunk_id = loop {
                            let cur = next_chunk.load(Ordering::Relaxed);
                            if cur >= num_chunks {
                                break None;
                            }
                            if next_chunk
                                .compare_exchange_weak(
                                    cur,
                                    cur + 1,
                                    Ordering::Relaxed,
                                    Ordering::Relaxed,
                                )
                                .is_ok()
                            {
                                break Some(cur);
                            }
                        };
                        let Some(chunk_id) = chunk_id else {
                            break;
                        };
                        let start = chunk_id * CHUNK_SIZE;
                        let end = (start + CHUNK_SIZE).min(edge_len);
                        // SAFETY: `chunk_id` is uniquely claimed once in `0..num_chunks`,
                        // so `[start..end)` is disjoint from every other chunk and within `edge_len`.
                        let slice = unsafe {
                            core::slice::from_raw_parts_mut(
                                edges_ptr.as_ptr().add(start),
                                end - start,
                            )
                        };
                        for (local_i, edge) in slice.iter_mut().enumerate() {
                            let edge_idx = start + local_i;
                            match compute_contact_pair::<false>(
                                &mut edge.weight,
                                prediction_distance,
                                dt,
                                bodies_ref,
                                colliders,
                                impulse_joints,
                                multibody_joints,
                                query_dispatcher,
                                None,
                                #[cfg(feature = "dim2")]
                                fast_2d_narrow_phase,
                                #[cfg(feature = "dim2")]
                                skip_empty_ball_manifolds,
                                #[cfg(feature = "dim2")]
                                any_soft_ccd,
                                has_disabled_impulse_joints,
                                &disabled_joint_bits,
                                disabled_joint_overflow,
                                has_multibody_joints,
                                #[cfg(feature = "dim2")]
                                &mut cached_polyline_disk,
                            ) {
                                PairOutcome::Unchanged => {
                                    if !edge.weight.no_active_contacts
                                        && !edge.weight.manifolds.is_empty()
                                    {
                                        act.push(edge_idx as u32);
                                    }
                                }
                                PairOutcome::DeferredHook => def.push(edge_idx),
                                PairOutcome::Transition(rb1, rb2, active) => {
                                    tr.push((edge_idx, rb1, rb2, active));
                                    if !edge.weight.no_active_contacts
                                        && !edge.weight.manifolds.is_empty()
                                    {
                                        act.push(edge_idx as u32);
                                    }
                                }
                            }
                        }
                    }
                };
                let mut ran_l = false;
                let mut ran_r = false;
                let mut done_l = false;
                let mut done_r = false;
                let mut run_left = || {
                    if !ran_l {
                        ran_l = true;
                        run_worker(&mut def_l, &mut tr_l, &mut act_l);
                        done_l = true;
                    }
                };
                let mut run_right = || {
                    if !ran_r {
                        ran_r = true;
                        run_worker(&mut def_r, &mut tr_r, &mut act_r);
                        done_r = true;
                    }
                };
                join_fn(&mut run_left, &mut run_right);
                let completed = (!ran_l || done_l) && (!ran_r || done_r);
                // If a custom safe `join_fn` omitted invoking a worker, drain
                // any unclaimed chunks on the calling thread.
                if next_chunk.load(Ordering::Relaxed) < num_chunks {
                    run_worker(&mut def_l, &mut tr_l, &mut act_l);
                }
                completed
            };

            // Restore strict ascending edge order before replaying hooks,
            // events, and island transitions so results are 100% bit-exact.
            tr_l.extend(tr_r);
            tr_l.sort_unstable_by_key(|t| t.0);
            def_l.extend(def_r);
            def_l.sort_unstable();
            act_l.extend(act_r);

            let apply_transition = |edge_idx: usize,
                                    rb_handle1: Option<RigidBodyHandle>,
                                    rb_handle2: Option<RigidBodyHandle>,
                                    has_any_active_contact: bool,
                                    edges: &mut [crate::data::graph::Edge<ContactPair>],
                                    islands: &mut IslandManager,
                                    bodies: &mut RigidBodySet| {
                let pair = &mut edges[edge_idx].weight;
                let co1 = &colliders[pair.collider1];
                let co2 = &colliders[pair.collider2];
                let active_events = co1.flags.active_events | co2.flags.active_events;
                if active_events.contains(ActiveEvents::COLLISION_EVENTS) {
                    if has_any_active_contact {
                        pair.emit_start_event(bodies, colliders, events);
                    } else {
                        pair.emit_stop_event(bodies, colliders, events);
                    }
                }
                islands.interaction_started_or_stopped(
                    bodies,
                    rb_handle1,
                    rb_handle2,
                    has_any_active_contact,
                    true,
                );
            };

            if def_l.is_empty() {
                for (edge_idx, rb1, rb2, active) in tr_l {
                    apply_transition(edge_idx, rb1, rb2, active, edges, islands, bodies);
                }
            } else {
                #[cfg(feature = "dim2")]
                let mut cached_polyline_disk = None;
                let mut def_iter = def_l.into_iter().peekable();
                let mut tr_iter = tr_l.into_iter().peekable();
                loop {
                    let take_def = match (def_iter.peek(), tr_iter.peek()) {
                        (Some(&di), Some(&(ti, _, _, _))) => di < ti,
                        (Some(_), None) => true,
                        (None, Some(_)) => false,
                        (None, None) => break,
                    };
                    if take_def {
                        let edge_idx = def_iter.next().unwrap();
                        let outcome = compute_contact_pair::<true>(
                            &mut edges[edge_idx].weight,
                            prediction_distance,
                            dt,
                            bodies,
                            colliders,
                            impulse_joints,
                            multibody_joints,
                            query_dispatcher,
                            Some(hooks),
                            #[cfg(feature = "dim2")]
                            fast_2d_narrow_phase,
                            #[cfg(feature = "dim2")]
                            skip_empty_ball_manifolds,
                            #[cfg(feature = "dim2")]
                            any_soft_ccd,
                            has_disabled_impulse_joints,
                            &disabled_joint_bits,
                            disabled_joint_overflow,
                            has_multibody_joints,
                            #[cfg(feature = "dim2")]
                            &mut cached_polyline_disk,
                        );
                        if !edges[edge_idx].weight.no_active_contacts
                            && !edges[edge_idx].weight.manifolds.is_empty()
                        {
                            act_l.push(edge_idx as u32);
                        }
                        if let PairOutcome::Transition(rb1, rb2, active) = outcome {
                            apply_transition(edge_idx, rb1, rb2, active, edges, islands, bodies);
                        }
                    } else {
                        let (edge_idx, rb1, rb2, active) = tr_iter.next().unwrap();
                        apply_transition(edge_idx, rb1, rb2, active, edges, islands, bodies);
                    }
                }
            }
            if workers_completed {
                act_l.sort_unstable();
                self.active_edge_indices = act_l;
                self.active_edges_valid = true;
            } else {
                self.active_edge_indices.clear();
                self.active_edges_valid = false;
            }
            return;
        }

        #[cfg(not(feature = "parallel"))]
        {
            #[cfg(feature = "dim2")]
            let mut cached_polyline_disk: Option<(
                ColliderHandle,
                Option<(crate::math::Vector, Real)>,
            )> = None;
            self.active_edge_indices.clear();
            assert!(self.contact_graph.graph.edges.len() <= u32::MAX as usize);
            for (edge_idx, edge) in self.contact_graph.graph.edges.iter_mut().enumerate() {
                let outcome = compute_contact_pair::<true>(
                    &mut edge.weight,
                    prediction_distance,
                    dt,
                    bodies,
                    colliders,
                    impulse_joints,
                    multibody_joints,
                    query_dispatcher,
                    Some(hooks),
                    #[cfg(feature = "dim2")]
                    fast_2d_narrow_phase,
                    #[cfg(feature = "dim2")]
                    skip_empty_ball_manifolds,
                    #[cfg(feature = "dim2")]
                    any_soft_ccd,
                    has_disabled_impulse_joints,
                    &disabled_joint_bits,
                    disabled_joint_overflow,
                    has_multibody_joints,
                    #[cfg(feature = "dim2")]
                    &mut cached_polyline_disk,
                );
                if !edge.weight.no_active_contacts && !edge.weight.manifolds.is_empty() {
                    self.active_edge_indices.push(edge_idx as u32);
                }
                if let PairOutcome::Transition(rb_handle1, rb_handle2, has_any_active_contact) =
                    outcome
                {
                    let pair = &mut edge.weight;
                    let co1 = &colliders[pair.collider1];
                    let co2 = &colliders[pair.collider2];
                    let active_events = co1.flags.active_events | co2.flags.active_events;
                    if active_events.contains(ActiveEvents::COLLISION_EVENTS) {
                        if has_any_active_contact {
                            pair.emit_start_event(bodies, colliders, events);
                        } else {
                            pair.emit_stop_event(bodies, colliders, events);
                        }
                    }
                    islands.interaction_started_or_stopped(
                        bodies,
                        rb_handle1,
                        rb_handle2,
                        has_any_active_contact,
                        true,
                    );
                }
            }
            self.active_edges_valid = true;
            return;
        }

        #[cfg(feature = "parallel")]
        {
            self.active_edges_valid = false;
            let (snd, rcv) = std::sync::mpsc::channel();

            // TODO PERF: don't iterate on all the edges.
            par_iter_mut!(&mut self.contact_graph.graph.edges).for_each(|edge| {
                let outcome = compute_contact_pair::<true>(
                    &mut edge.weight,
                    prediction_distance,
                    dt,
                    bodies,
                    colliders,
                    impulse_joints,
                    multibody_joints,
                    query_dispatcher,
                    Some(hooks),
                    #[cfg(feature = "dim2")]
                    fast_2d_narrow_phase,
                    #[cfg(feature = "dim2")]
                    skip_empty_ball_manifolds,
                    #[cfg(feature = "dim2")]
                    any_soft_ccd,
                    has_disabled_impulse_joints,
                    &disabled_joint_bits,
                    disabled_joint_overflow,
                    has_multibody_joints,
                );
                if let PairOutcome::Transition(rb_handle1, rb_handle2, has_any_active_contact) =
                    outcome
                {
                    let pair = &mut edge.weight;
                    let co1 = &colliders[pair.collider1];
                    let co2 = &colliders[pair.collider2];
                    let active_events = co1.flags.active_events | co2.flags.active_events;
                    if active_events.contains(ActiveEvents::COLLISION_EVENTS) {
                        if has_any_active_contact {
                            pair.emit_start_event(bodies, colliders, events);
                        } else {
                            pair.emit_stop_event(bodies, colliders, events);
                        }
                    }

                    // When running in parallel mode, defer the islands call after the loop.
                    let _ = snd.send((rb_handle1, rb_handle2, has_any_active_contact));
                }
            });

            drop(snd);
            for (parent1, parent2, any_active_contact) in rcv.iter() {
                islands.interaction_started_or_stopped(
                    bodies,
                    parent1,
                    parent2,
                    any_active_contact,
                    true,
                );
            }
        }
    }

    /// Retrieve all the interactions with at least one contact point, happening between two active bodies.
    // NOTE: this is very similar to the code from ImpulseJointSet::select_active_interactions.
    pub(crate) fn select_active_contacts<'a>(
        &'a mut self,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        out_contact_pairs: &mut Vec<TemporaryInteractionIndex>,
        out_manifolds: &mut Vec<&'a mut ContactManifold>,
        out: &mut [Vec<ContactManifoldIndex>],
    ) {
        let num_active_islands = islands.active_islands().len();
        for out_island in &mut out[..num_active_islands] {
            out_island.clear();
        }
        if num_active_islands == 0 {
            return;
        }
        let single_island = num_active_islands == 1;

        let mut process_pair = |pair_id: usize, pair: &'a mut ContactPair| {
            if pair.no_active_contacts || pair.manifolds.is_empty() {
                return;
            }

            let mut push_pair = false;
            let mut resolved_island: Option<Option<usize>> = None;

            for manifold in &mut pair.manifolds {
                if manifold
                    .data
                    .solver_flags
                    .contains(SolverFlags::COMPUTE_IMPULSES)
                    && manifold.data.num_active_contacts() != 0
                {
                    let island_awake_index = *resolved_island.get_or_insert_with(|| {
                        let (active_island_id1, rb_type1, sleeping1) =
                            if let Some(handle1) = manifold.data.rigid_body1 {
                                let rb1 = &bodies[handle1];
                                (
                                    rb1.ids.active_island_id,
                                    rb1.body_type,
                                    rb1.activation.sleeping,
                                )
                            } else {
                                (0, RigidBodyType::Fixed, true)
                            };

                        let (active_island_id2, rb_type2, sleeping2) =
                            if let Some(handle2) = manifold.data.rigid_body2 {
                                let rb2 = &bodies[handle2];
                                (
                                    rb2.ids.active_island_id,
                                    rb2.body_type,
                                    rb2.activation.sleeping,
                                )
                            } else {
                                (0, RigidBodyType::Fixed, true)
                            };

                        if (rb_type1.is_dynamic() || rb_type2.is_dynamic())
                            && (!rb_type1.is_dynamic() || !sleeping1)
                            && (!rb_type2.is_dynamic() || !sleeping2)
                        {
                            Some(if single_island {
                                0
                            } else if !rb_type1.is_dynamic() {
                                islands.islands[active_island_id2]
                                    .id_in_awake_list()
                                    .expect("Internal error: island should be awake.")
                            } else {
                                islands.islands[active_island_id1]
                                    .id_in_awake_list()
                                    .expect("Internal error: island should be awake.")
                            })
                        } else {
                            None
                        }
                    });

                    if let Some(idx) = island_awake_index {
                        out[idx].push(out_manifolds.len());
                        out_manifolds.push(manifold);
                        push_pair = true;
                    } else {
                        break;
                    }
                }
            }

            if push_pair {
                out_contact_pairs.push(EdgeIndex::new(pair_id as u32));
            }
        };

        if self.active_edges_valid {
            // Walk strictly ascending indices by splitting the mutable slice
            // so Rust statically enforces disjoint manifold borrows.
            let mut rest = self.contact_graph.graph.edges.as_mut_slice();
            let mut cursor = 0usize;
            for &idx in &self.active_edge_indices {
                let pair_id = idx as usize;
                let skip = pair_id
                    .checked_sub(cursor)
                    .expect("active_edge_indices must be strictly ascending");
                let (_, tail) = rest.split_at_mut(skip);
                let (edge, next_rest) = tail
                    .split_first_mut()
                    .expect("active_edge_indices entry out of bounds");
                process_pair(pair_id, &mut edge.weight);
                rest = next_rest;
                cursor = pair_id + 1;
            }
        } else {
            for (pair_id, inter) in self.contact_graph.graph.edges.iter_mut().enumerate() {
                process_pair(pair_id, &mut inter.weight);
            }
        }
    }
}

#[cfg(test)]
#[cfg(feature = "f32")]
#[cfg(feature = "dim3")]
mod test {
    #[allow(unused_imports)]
    use crate::alloc_prelude::*;
    use crate::math::Vector;
    use crate::prelude::{
        CCDSolver, ColliderBuilder, DefaultBroadPhase, IntegrationParameters, PhysicsPipeline,
        RigidBodyBuilder,
    };
    use std::println;

    use super::*;

    /// Test for https://github.com/dimforge/rapier/issues/734.
    #[test]
    pub fn collider_set_parent_depenetration() {
        // This tests the scenario:
        // 1. Body A has two colliders attached (and overlapping), Body B has none.
        // 2. One of the colliders from Body A gets re-parented to Body B.
        //    -> Collision is properly detected between the colliders of A and B.
        let mut rigid_body_set = RigidBodySet::new();
        let mut collider_set = ColliderSet::new();

        /* Create the ground. */
        let collider = ColliderBuilder::ball(0.5);

        /* Create body 1, which will contain both colliders at first. */
        let rigid_body_1 = RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 0.0, 0.0))
            .build();
        let body_1_handle = rigid_body_set.insert(rigid_body_1);

        /* Create collider 1. Parent it to rigid body 1. */
        let collider_1_handle =
            collider_set.insert_with_parent(collider.build(), body_1_handle, &mut rigid_body_set);

        /* Create collider 2. Parent it to rigid body 1. */
        let collider_2_handle =
            collider_set.insert_with_parent(collider.build(), body_1_handle, &mut rigid_body_set);

        /* Create body 2. No attached colliders yet. */
        let rigid_body_2 = RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 0.0, 0.0))
            .build();
        let body_2_handle = rigid_body_set.insert(rigid_body_2);

        /* Create other structures necessary for the simulation. */
        let gravity = Vector::ZERO;
        let integration_parameters = IntegrationParameters::default();
        let mut physics_pipeline = PhysicsPipeline::new();
        let mut island_manager = IslandManager::new();
        let mut broad_phase = DefaultBroadPhase::new();
        let mut narrow_phase = NarrowPhase::new();
        let mut impulse_joint_set = ImpulseJointSet::new();
        let mut multibody_joint_set = MultibodyJointSet::new();
        let mut ccd_solver = CCDSolver::new();
        let physics_hooks = ();
        let event_handler = ();

        physics_pipeline.step(
            gravity,
            &integration_parameters,
            &mut island_manager,
            &mut broad_phase,
            &mut narrow_phase,
            &mut rigid_body_set,
            &mut collider_set,
            &mut impulse_joint_set,
            &mut multibody_joint_set,
            &mut ccd_solver,
            &physics_hooks,
            &event_handler,
        );
        let collider_1_position = collider_set.get(collider_1_handle).unwrap().pos;
        let collider_2_position = collider_set.get(collider_2_handle).unwrap().pos;
        assert!(
            (collider_1_position.translation - collider_2_position.translation).length() < 0.5f32
        );

        let contact_pair = narrow_phase
            .contact_pair(collider_1_handle, collider_2_handle)
            .expect("The contact pair should exist.");
        assert_eq!(contact_pair.manifolds.len(), 0);
        assert!(
            narrow_phase
                .intersection_pair(collider_1_handle, collider_2_handle)
                .is_none(),
            "Interaction pair is for sensors"
        );
        /* Parent collider 2 to body 2. */
        collider_set.set_parent(collider_2_handle, Some(body_2_handle), &mut rigid_body_set);

        physics_pipeline.step(
            gravity,
            &integration_parameters,
            &mut island_manager,
            &mut broad_phase,
            &mut narrow_phase,
            &mut rigid_body_set,
            &mut collider_set,
            &mut impulse_joint_set,
            &mut multibody_joint_set,
            &mut ccd_solver,
            &physics_hooks,
            &event_handler,
        );

        let contact_pair = narrow_phase
            .contact_pair(collider_1_handle, collider_2_handle)
            .expect("The contact pair should exist.");
        assert_eq!(contact_pair.manifolds.len(), 1);
        assert!(
            narrow_phase
                .intersection_pair(collider_1_handle, collider_2_handle)
                .is_none(),
            "Interaction pair is for sensors"
        );

        /* Run the game loop, stepping the simulation once per frame. */
        for _ in 0..200 {
            physics_pipeline.step(
                gravity,
                &integration_parameters,
                &mut island_manager,
                &mut broad_phase,
                &mut narrow_phase,
                &mut rigid_body_set,
                &mut collider_set,
                &mut impulse_joint_set,
                &mut multibody_joint_set,
                &mut ccd_solver,
                &physics_hooks,
                &event_handler,
            );

            let collider_1_position = collider_set.get(collider_1_handle).unwrap().pos;
            let collider_2_position = collider_set.get(collider_2_handle).unwrap().pos;
            println!("collider 1 position: {}", collider_1_position.translation);
            println!("collider 2 position: {}", collider_2_position.translation);
        }

        let collider_1_position = collider_set.get(collider_1_handle).unwrap().pos;
        let collider_2_position = collider_set.get(collider_2_handle).unwrap().pos;
        println!("collider 2 position: {}", collider_2_position.translation);
        assert!(
            (collider_1_position.translation - collider_2_position.translation).length() >= 0.5f32,
            "colliders should no longer be penetrating."
        );
    }

    /// Test for https://github.com/dimforge/rapier/issues/734.
    #[test]
    pub fn collider_set_parent_no_self_intersection() {
        // This tests the scenario:
        // 1. Body A and Body B each have one collider attached.
        //    -> There should be a collision detected between A and B.
        // 2. The collider from Body B gets attached to Body A.
        //    -> There should no longer be any collision between A and B.
        // 3. Re-parent one of the collider from Body A to Body B again.
        //    -> There should a collision again.
        let mut rigid_body_set = RigidBodySet::new();
        let mut collider_set = ColliderSet::new();

        /* Create the ground. */
        let collider = ColliderBuilder::ball(0.5);

        /* Create body 1, which will contain collider 1. */
        let rigid_body_1 = RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 0.0, 0.0))
            .build();
        let body_1_handle = rigid_body_set.insert(rigid_body_1);

        /* Create collider 1. Parent it to rigid body 1. */
        let collider_1_handle =
            collider_set.insert_with_parent(collider.build(), body_1_handle, &mut rigid_body_set);

        /* Create body 2, which will contain collider 2 at first. */
        let rigid_body_2 = RigidBodyBuilder::dynamic()
            .translation(Vector::new(0.0, 0.0, 0.0))
            .build();
        let body_2_handle = rigid_body_set.insert(rigid_body_2);

        /* Create collider 2. Parent it to rigid body 2. */
        let collider_2_handle =
            collider_set.insert_with_parent(collider.build(), body_2_handle, &mut rigid_body_set);

        /* Create other structures necessary for the simulation. */
        let gravity = Vector::ZERO;
        let integration_parameters = IntegrationParameters::default();
        let mut physics_pipeline = PhysicsPipeline::new();
        let mut island_manager = IslandManager::new();
        let mut broad_phase = DefaultBroadPhase::new();
        let mut narrow_phase = NarrowPhase::new();
        let mut impulse_joint_set = ImpulseJointSet::new();
        let mut multibody_joint_set = MultibodyJointSet::new();
        let mut ccd_solver = CCDSolver::new();
        let physics_hooks = ();
        let event_handler = ();

        physics_pipeline.step(
            gravity,
            &integration_parameters,
            &mut island_manager,
            &mut broad_phase,
            &mut narrow_phase,
            &mut rigid_body_set,
            &mut collider_set,
            &mut impulse_joint_set,
            &mut multibody_joint_set,
            &mut ccd_solver,
            &physics_hooks,
            &event_handler,
        );

        let contact_pair = narrow_phase
            .contact_pair(collider_1_handle, collider_2_handle)
            .expect("The contact pair should exist.");
        assert_eq!(
            contact_pair.manifolds.len(),
            1,
            "There should be a contact manifold."
        );

        let collider_1_position = collider_set.get(collider_1_handle).unwrap().pos;
        let collider_2_position = collider_set.get(collider_2_handle).unwrap().pos;
        assert!(
            (collider_1_position.translation - collider_2_position.translation).length() < 0.5f32
        );

        /* Parent collider 2 to body 1. */
        collider_set.set_parent(collider_2_handle, Some(body_1_handle), &mut rigid_body_set);
        physics_pipeline.step(
            gravity,
            &integration_parameters,
            &mut island_manager,
            &mut broad_phase,
            &mut narrow_phase,
            &mut rigid_body_set,
            &mut collider_set,
            &mut impulse_joint_set,
            &mut multibody_joint_set,
            &mut ccd_solver,
            &physics_hooks,
            &event_handler,
        );

        let contact_pair = narrow_phase
            .contact_pair(collider_1_handle, collider_2_handle)
            .expect("The contact pair should no longer exist.");
        assert_eq!(
            contact_pair.manifolds.len(),
            0,
            "Colliders with same parent should not be in contact together."
        );

        /* Parent collider 2 back to body 1. */
        collider_set.set_parent(collider_2_handle, Some(body_2_handle), &mut rigid_body_set);
        physics_pipeline.step(
            gravity,
            &integration_parameters,
            &mut island_manager,
            &mut broad_phase,
            &mut narrow_phase,
            &mut rigid_body_set,
            &mut collider_set,
            &mut impulse_joint_set,
            &mut multibody_joint_set,
            &mut ccd_solver,
            &physics_hooks,
            &event_handler,
        );

        let contact_pair = narrow_phase
            .contact_pair(collider_1_handle, collider_2_handle)
            .expect("The contact pair should exist.");
        assert_eq!(
            contact_pair.manifolds.len(),
            1,
            "There should be a contact manifold."
        );
    }
}

enum PairOutcome {
    Unchanged,
    #[cfg(not(feature = "parallel"))]
    DeferredHook,
    Transition(Option<RigidBodyHandle>, Option<RigidBodyHandle>, bool),
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn compute_contact_pair<const ALLOW_HOOKS: bool>(
    pair: &mut ContactPair,
    prediction_distance: Real,
    dt: Real,
    bodies: &RigidBodySet,
    colliders: &ColliderSet,
    impulse_joints: &ImpulseJointSet,
    multibody_joints: &MultibodyJointSet,
    query_dispatcher: &dyn PersistentQueryDispatcher<ContactManifoldData, ContactData>,
    hooks: Option<&dyn PhysicsHooks>,
    #[cfg(feature = "dim2")] fast_2d_narrow_phase: bool,
    #[cfg(feature = "dim2")] skip_empty_ball_manifolds: bool,
    #[cfg(feature = "dim2")] any_soft_ccd: bool,
    has_disabled_impulse_joints: bool,
    disabled_joint_bits: &[u64; 16],
    disabled_joint_overflow: bool,
    has_multibody_joints: bool,
    #[cfg(all(feature = "dim2", not(feature = "parallel")))] cached_polyline_disk: &mut Option<(
        ColliderHandle,
        Option<(crate::math::Vector, Real)>,
    )>,
) -> PairOutcome {
    let co1 = &colliders[pair.collider1];
    let co2 = &colliders[pair.collider2];

    if !co1.changes.needs_narrow_phase_update() && !co2.changes.needs_narrow_phase_update() {
        return PairOutcome::Unchanged;
    }

    let active_hooks = co1.flags.active_hooks | co2.flags.active_hooks;
    #[cfg(not(feature = "parallel"))]
    if !ALLOW_HOOKS
        && active_hooks
            .intersects(ActiveHooks::FILTER_CONTACT_PAIRS | ActiveHooks::MODIFY_SOLVER_CONTACTS)
    {
        return PairOutcome::DeferredHook;
    }

    // Use inline cached Ball radii first so separated (and contacting) Ball-Ball
    // pairs bypass virtual `as_typed_shape()` calls and `Arc<dyn Shape>` loads.
    #[cfg(feature = "dim2")]
    let inline_ball1 = if fast_2d_narrow_phase {
        co1.ball_radius_inline().map(parry::shape::Ball::new)
    } else {
        None
    };
    #[cfg(feature = "dim2")]
    let inline_ball2 = if fast_2d_narrow_phase {
        co2.ball_radius_inline().map(parry::shape::Ball::new)
    } else {
        None
    };

    // Early reject for separated Ball-Ball pairs that carry no active
    // contacts yet. When no body uses soft CCD and no pair hooks are
    // attached, all downstream branches leave the pair empty with no
    // events or island transitions.
    #[cfg(feature = "dim2")]
    let mut deferred_typed_shapes: Option<(
        parry::shape::TypedShape<'_>,
        parry::shape::TypedShape<'_>,
    )> = None;
    #[cfg(feature = "dim2")]
    if skip_empty_ball_manifolds
        && !any_soft_ccd
        && pair.workspace.is_none()
        && !active_hooks
            .intersects(ActiveHooks::FILTER_CONTACT_PAIRS | ActiveHooks::MODIFY_SOLVER_CONTACTS)
        && (pair.manifolds.is_empty()
            || (pair.manifolds.len() == 1
                && pair.manifolds[0].points.is_empty()
                && pair.manifolds[0].data.solver_contacts.is_empty()))
    {
        let fast_balls = match (inline_ball1, inline_ball2) {
            (Some(b1), Some(b2)) => Some((b1, b2)),
            (Some(b1), None) if co2.ball_radius_unknown() => {
                let ts2 = co2.shape.as_typed_shape();
                match ts2 {
                    parry::shape::TypedShape::Ball(b2) => Some((b1, *b2)),
                    _ => None,
                }
            }
            (None, Some(b2)) if co1.ball_radius_unknown() => {
                let ts1 = co1.shape.as_typed_shape();
                match ts1 {
                    parry::shape::TypedShape::Ball(b1) => Some((*b1, b2)),
                    _ => None,
                }
            }
            (None, None) if co1.ball_radius_unknown() && co2.ball_radius_unknown() => {
                let ts = (co1.shape.as_typed_shape(), co2.shape.as_typed_shape());
                deferred_typed_shapes = Some(ts);
                match ts {
                    (parry::shape::TypedShape::Ball(b1), parry::shape::TypedShape::Ball(b2)) => {
                        Some((*b1, *b2))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((ball1, ball2)) = fast_balls {
            let d = co2.pos.translation - co1.pos.translation;
            let max_dist = ball1.radius
                + ball2.radius
                + prediction_distance
                + co1.contact_skin()
                + co2.contact_skin();
            let coord_scale = co1.pos.translation.x.abs() + co1.pos.translation.y.abs();
            let safe = max_dist * 1.001 + 1.0e-4 + coord_scale * 4.0e-6;
            if d.length_squared() > safe * safe {
                if !pair.manifolds.is_empty() {
                    let m = &mut pair.manifolds[0];
                    let rb_handle1 = co1.parent.map(|p| p.handle);
                    let rb_handle2 = co2.parent.map(|p| p.handle);
                    if rb_handle1 != rb_handle2 || co1.parent.is_none() {
                        m.data.rigid_body1 = rb_handle1;
                        m.data.rigid_body2 = rb_handle2;
                        m.data.normal = co1.pos.rotation * m.local_n1;
                        pair.no_active_contacts = true;
                        return PairOutcome::Unchanged;
                    }
                } else {
                    pair.no_active_contacts = true;
                    return PairOutcome::Unchanged;
                }
            }
        }
    }

    let had_any_active_contact = !pair.no_active_contacts && pair.has_any_active_contact();
    let rb_handle1 = co1.parent.map(|p| p.handle);
    let rb_handle2 = co2.parent.map(|p| p.handle);

    'emit_events: {
        if rb_handle1 == rb_handle2 && co1.parent.is_some() {
            pair.clear();
            break 'emit_events;
        }

        let rb1 = co1.parent.map(|co_parent1| &bodies[co_parent1.handle]);
        let rb2 = co2.parent.map(|co_parent2| &bodies[co_parent2.handle]);

        let rb_type1 = rb1.map(|rb| rb.body_type).unwrap_or(RigidBodyType::Fixed);
        let rb_type2 = rb2.map(|rb| rb.body_type).unwrap_or(RigidBodyType::Fixed);

        if (has_disabled_impulse_joints || has_multibody_joints)
            && let (Some(co_parent1), Some(co_parent2)) = (&co1.parent, &co2.parent)
        {
            if has_disabled_impulse_joints {
                let s1 = co_parent1.handle.into_raw_parts().0 as usize;
                let s2 = co_parent2.handle.into_raw_parts().0 as usize;
                let maybe_jointed = disabled_joint_overflow
                    || (s1 < 1024
                        && s2 < 1024
                        && ((disabled_joint_bits[s1 >> 6] >> (s1 & 63)) & 1) != 0
                        && ((disabled_joint_bits[s2 >> 6] >> (s2 & 63)) & 1) != 0);
                if maybe_jointed {
                    for (_, joint) in
                        impulse_joints.joints_between(co_parent1.handle, co_parent2.handle)
                    {
                        if !joint.data.contacts_enabled {
                            pair.clear();
                            break 'emit_events;
                        }
                    }
                }
            }

            if has_multibody_joints {
                let link1 = multibody_joints.rigid_body_link(co_parent1.handle);
                let link2 = multibody_joints.rigid_body_link(co_parent2.handle);

                if let (Some(link1), Some(link2)) = (link1, link2) {
                    if link1.multibody == link2.multibody {
                        if let Some(mb) = multibody_joints.get_multibody(link1.multibody) {
                            if !mb.self_contacts_enabled() {
                                pair.clear();
                                break 'emit_events;
                            }
                        }

                        if let Some((_, _, mb_link)) =
                            multibody_joints.joint_between(co_parent1.handle, co_parent2.handle)
                        {
                            if !mb_link.joint.data.contacts_enabled {
                                pair.clear();
                                break 'emit_events;
                            }
                        }
                    }
                }
            }
        }

        if !co1.flags.active_collision_types.test(rb_type1, rb_type2)
            && !co2.flags.active_collision_types.test(rb_type1, rb_type2)
        {
            pair.clear();
            break 'emit_events;
        }

        if !co1.flags.collision_groups.test(co2.flags.collision_groups) {
            pair.clear();
            break 'emit_events;
        }

        let mut solver_flags =
            if ALLOW_HOOKS && active_hooks.contains(ActiveHooks::FILTER_CONTACT_PAIRS) {
            let context = PairFilterContext {
                bodies,
                colliders,
                rigid_body1: rb_handle1,
                rigid_body2: rb_handle2,
                collider1: pair.collider1,
                collider2: pair.collider2,
            };

            if let Some(solver_flags) = hooks
                .expect("hook pair must run on calling thread")
                .filter_contact_pair(&context)
            {
                solver_flags
            } else {
                pair.clear();
                break 'emit_events;
            }
        } else {
            SolverFlags::default()
        };

        if !co1.flags.solver_groups.test(co2.flags.solver_groups) {
            solver_flags.remove(SolverFlags::COMPUTE_IMPULSES);
        }

        if co1.changes.contains(ColliderChanges::SHAPE)
            || co2.changes.contains(ColliderChanges::SHAPE)
        {
            pair.workspace = None;
            #[cfg(feature = "dim2")]
            if fast_2d_narrow_phase
                && (co1.shape.as_composite_shape().is_some()
                    || co2.shape.as_composite_shape().is_some())
            {
                pair.manifolds.clear();
            }
        }

        let contact_skin_sum = co1.contact_skin() + co2.contact_skin();
        let soft_ccd_prediction1 = rb1.map(|rb| rb.soft_ccd_prediction()).unwrap_or(0.0);
        let soft_ccd_prediction2 = rb2.map(|rb| rb.soft_ccd_prediction()).unwrap_or(0.0);
        let effective_prediction_distance =
            if soft_ccd_prediction1 > 0.0 || soft_ccd_prediction2 > 0.0 {
                let aabb1 = co1.compute_collision_aabb(0.0);
                let aabb2 = co2.compute_collision_aabb(0.0);
                let inv_dt = crate::utils::inv(dt);

                let linvel1 = rb1
                    .map(|rb| rb.linvel().clamp_length_max(soft_ccd_prediction1 * inv_dt))
                    .unwrap_or_default();
                let linvel2 = rb2
                    .map(|rb| rb.linvel().clamp_length_max(soft_ccd_prediction2 * inv_dt))
                    .unwrap_or_default();

                if !aabb1.intersects(&aabb2)
                    && !aabb1.intersects_moving_aabb(&aabb2, linvel2 - linvel1)
                {
                    pair.clear();
                    break 'emit_events;
                }

                prediction_distance.max(dt * (linvel1 - linvel2).length()) + contact_skin_sum
            } else {
                prediction_distance + contact_skin_sum
            };

        #[cfg(feature = "dim2")]
        let typed_shapes = if fast_2d_narrow_phase {
            if let (Some(b1), Some(b2)) = (&inline_ball1, &inline_ball2) {
                Some((
                    parry::shape::TypedShape::Ball(b1),
                    parry::shape::TypedShape::Ball(b2),
                ))
            } else if let Some(ts) = deferred_typed_shapes {
                Some(ts)
            } else {
                let ts1 = match &inline_ball1 {
                    Some(b1) => parry::shape::TypedShape::Ball(b1),
                    None => co1.shape.as_typed_shape(),
                };
                let ts2 = match &inline_ball2 {
                    Some(b2) => parry::shape::TypedShape::Ball(b2),
                    None => co2.shape.as_typed_shape(),
                };
                Some((ts1, ts2))
            }
        } else {
            None
        };

        #[cfg(feature = "dim2")]
        if let Some((ts1, ts2)) = typed_shapes {
            use parry::shape::TypedShape;
            if let (TypedShape::Ball(ball1), TypedShape::Ball(ball2)) = (ts1, ts2) {
                let d = co2.pos.translation - co1.pos.translation;
                let max_dist = ball1.radius + ball2.radius + effective_prediction_distance;
                let coord_scale = co1.pos.translation.x.abs() + co1.pos.translation.y.abs();
                let safe = max_dist * 1.001 + 1.0e-4 + coord_scale * 4.0e-6;
                if d.length_squared() > safe * safe {
                    if pair.manifolds.is_empty() {
                        if skip_empty_ball_manifolds && pair.workspace.is_none() {
                            if !had_any_active_contact {
                                pair.no_active_contacts = true;
                                return PairOutcome::Unchanged;
                            }
                            break 'emit_events;
                        }
                    } else if !active_hooks.contains(ActiveHooks::MODIFY_SOLVER_CONTACTS) {
                        pair.manifolds[0].points.clear();
                        pair.manifolds[0].data.solver_contacts.clear();
                        break 'emit_events;
                    }
                }

                let pos12 = co1.pos.inv_mul(&co2.pos);
                if pair.manifolds.is_empty()
                    && pair.workspace.is_none()
                    && skip_empty_ball_manifolds
                {
                    let mut candidate = ContactManifold::new();
                    parry::query::details::contact_manifold_ball_ball(
                        &pos12,
                        ball1,
                        ball2,
                        effective_prediction_distance,
                        &mut candidate,
                    );
                    if !candidate.points.is_empty() {
                        pair.manifolds.push(candidate);
                    }
                } else {
                    if pair.manifolds.is_empty() {
                        pair.manifolds.push(ContactManifold::new());
                    }
                    parry::query::details::contact_manifold_ball_ball(
                        &pos12,
                        ball1,
                        ball2,
                        effective_prediction_distance,
                        &mut pair.manifolds[0],
                    );
                }
                if pair.manifolds.is_empty() {
                    break 'emit_events;
                }
            } else {
                #[cfg(not(feature = "parallel"))]
                {
                    let poly_pair = match (ts1, ts2) {
                        (_, TypedShape::Polyline(line)) => {
                            Some((pair.collider2, co2, line, co1, ts1))
                        }
                        (TypedShape::Polyline(line), _) => {
                            Some((pair.collider1, co1, line, co2, ts2))
                        }
                        _ => None,
                    };
                    if let Some((poly_handle, poly_co, line, other_co, other_ts)) = poly_pair {
                        let disk = match *cached_polyline_disk {
                            Some((h, d)) if h == poly_handle => d,
                            _ => {
                                let d = polyline_aabb_clear_disk(line, &poly_co.pos.0);
                                if cached_polyline_disk.is_none() {
                                    *cached_polyline_disk = Some((poly_handle, d));
                                }
                                d
                            }
                        };
                        if let Some((center, r_in)) = disk {
                            let pad_other = 1.0e-3_f32.max(
                                other_co
                                    .pos
                                    .translation
                                    .abs()
                                    .max_element()
                                    .max(r_in)
                                    * (32.0 * Real::EPSILON),
                            );
                            let far_inside = if let TypedShape::Ball(ball) = other_ts {
                                let h = ball.radius + effective_prediction_distance + pad_other;
                                let dx = (other_co.pos.translation.x - center.x).abs() + h;
                                let dy = (other_co.pos.translation.y - center.y).abs() + h;
                                let d2 = dx * dx + dy * dy;
                                d2.is_finite() && d2 < r_in * r_in
                            } else {
                                let aabb = other_co
                                    .compute_aabb()
                                    .loosened(effective_prediction_distance + pad_other);
                                let dx = (aabb.mins.x - center.x)
                                    .abs()
                                    .max((aabb.maxs.x - center.x).abs());
                                let dy = (aabb.mins.y - center.y)
                                    .abs()
                                    .max((aabb.maxs.y - center.y).abs());
                                let d2 = dx * dx + dy * dy;
                                d2.is_finite() && d2 < r_in * r_in
                            };
                            if far_inside {
                                if pair.manifolds.is_empty() && !had_any_active_contact {
                                    pair.no_active_contacts = true;
                                    return PairOutcome::Unchanged;
                                }
                                pair.clear();
                                break 'emit_events;
                            }
                        }
                    }
                }

                let pos12 = co1.pos.inv_mul(&co2.pos);
                match (ts1, ts2) {
                    (TypedShape::Compound(c1), b_ts) if is_simple_convex_typed(b_ts) => {
                        contact_manifolds_compound_convex(
                            query_dispatcher,
                            &pos12,
                            c1,
                            &*co2.shape,
                            match b_ts {
                                TypedShape::Ball(b) => Some(b),
                                _ => None,
                            },
                            effective_prediction_distance,
                            &mut pair.manifolds,
                            &mut pair.workspace,
                            false,
                        );
                    }
                    (a_ts, TypedShape::Compound(c2)) if is_simple_convex_typed(a_ts) => {
                        contact_manifolds_compound_convex(
                            query_dispatcher,
                            &pos12,
                            c2,
                            &*co1.shape,
                            match a_ts {
                                TypedShape::Ball(b) => Some(b),
                                _ => None,
                            },
                            effective_prediction_distance,
                            &mut pair.manifolds,
                            &mut pair.workspace,
                            true,
                        );
                    }
                    (TypedShape::Compound(c1), TypedShape::Compound(c2)) => {
                        contact_manifolds_compound_compound(
                            query_dispatcher,
                            &pos12,
                            c1,
                            c2,
                            effective_prediction_distance,
                            &mut pair.manifolds,
                            &mut pair.workspace,
                        );
                    }
                    (TypedShape::ConvexPolygon(poly), TypedShape::Ball(ball)) => {
                        if pair.manifolds.is_empty() {
                            pair.manifolds.push(ContactManifold::new());
                        }
                        contact_manifold_convex_polygon_ball(
                            &pos12,
                            poly,
                            ball,
                            effective_prediction_distance,
                            &mut pair.manifolds[0],
                            false,
                        );
                    }
                    (TypedShape::Ball(ball), TypedShape::ConvexPolygon(poly)) => {
                        if pair.manifolds.is_empty() {
                            pair.manifolds.push(ContactManifold::new());
                        }
                        contact_manifold_convex_polygon_ball(
                            &pos12.inverse(),
                            poly,
                            ball,
                            effective_prediction_distance,
                            &mut pair.manifolds[0],
                            true,
                        );
                    }
                    (TypedShape::Polyline(line), b_ts) if is_simple_convex_typed(b_ts) => {
                        let ls_aabb = co2
                            .shape
                            .compute_aabb(&pos12)
                            .loosened(effective_prediction_distance);
                        if line.bvh().intersect_aabb(&ls_aabb).next().is_none() {
                            pair.manifolds.clear();
                            pair.workspace = None;
                        } else {
                            let _ = query_dispatcher.contact_manifolds(
                                &pos12,
                                &*co1.shape,
                                &*co2.shape,
                                effective_prediction_distance,
                                &mut pair.manifolds,
                                &mut pair.workspace,
                            );
                        }
                    }
                    (a_ts, TypedShape::Polyline(line)) if is_simple_convex_typed(a_ts) => {
                        let ls_aabb = co1
                            .shape
                            .compute_aabb(&pos12.inverse())
                            .loosened(effective_prediction_distance);
                        if line.bvh().intersect_aabb(&ls_aabb).next().is_none() {
                            pair.manifolds.clear();
                            pair.workspace = None;
                        } else {
                            let _ = query_dispatcher.contact_manifolds(
                                &pos12,
                                &*co1.shape,
                                &*co2.shape,
                                effective_prediction_distance,
                                &mut pair.manifolds,
                                &mut pair.workspace,
                            );
                        }
                    }
                    _ => {
                        let _ = query_dispatcher.contact_manifolds(
                            &pos12,
                            &*co1.shape,
                            &*co2.shape,
                            effective_prediction_distance,
                            &mut pair.manifolds,
                            &mut pair.workspace,
                        );
                    }
                }
                if pair.manifolds.is_empty() {
                    break 'emit_events;
                }
            }
        } else {
            let pos12 = co1.pos.inv_mul(&co2.pos);
            let _ = query_dispatcher.contact_manifolds(
                &pos12,
                &*co1.shape,
                &*co2.shape,
                effective_prediction_distance,
                &mut pair.manifolds,
                &mut pair.workspace,
            );
            if pair.manifolds.is_empty() {
                break 'emit_events;
            }
        }
        #[cfg(not(feature = "dim2"))]
        {
            let pos12 = co1.pos.inv_mul(&co2.pos);
            let _ = query_dispatcher.contact_manifolds(
                &pos12,
                &*co1.shape,
                &*co2.shape,
                effective_prediction_distance,
                &mut pair.manifolds,
                &mut pair.workspace,
            );
            if pair.manifolds.is_empty() {
                break 'emit_events;
            }
        }

        let friction = CoefficientCombineRule::combine(
            co1.material.friction,
            co2.material.friction,
            co1.material.friction_combine_rule,
            co2.material.friction_combine_rule,
        );
        let restitution = CoefficientCombineRule::combine(
            co1.material.restitution,
            co2.material.restitution,
            co1.material.restitution_combine_rule,
            co2.material.restitution_combine_rule,
        );

        let zero = RigidBodyDominance(0);
        let dominance1 = rb1.map(|rb| rb.dominance).unwrap_or(zero);
        let dominance2 = rb2.map(|rb| rb.dominance).unwrap_or(zero);

        for manifold in &mut pair.manifolds {
            manifold.data.solver_contacts.clear();
            manifold.data.rigid_body1 = rb_handle1;
            manifold.data.rigid_body2 = rb_handle2;
            manifold.data.solver_flags = solver_flags;
            manifold.data.relative_dominance =
                dominance1.effective_group(&rb_type1) - dominance2.effective_group(&rb_type2);

            if manifold.points.is_empty() {
                let rot1 = match manifold.subshape_pos1 {
                    Some(sub) => co1.pos.rotation * sub.rotation,
                    None => co1.pos.rotation,
                };
                manifold.data.normal = rot1 * manifold.local_n1;
                if !active_hooks.contains(ActiveHooks::MODIFY_SOLVER_CONTACTS) {
                    continue;
                }
            } else {
                let world_pos1 = manifold.subshape_pos1.prepend_to(&co1.pos);
                let world_pos2 = manifold.subshape_pos2.prepend_to(&co2.pos);
                manifold.data.normal = world_pos1.rotation * manifold.local_n1;

                #[allow(unused_mut)]
                let mut selected = [0, 1, 2, 3];
                #[allow(unused_mut)]
                let mut num_selected = MAX_MANIFOLD_POINTS.min(manifold.points.len());

                #[cfg(feature = "dim3")]
                super::manifold_reduction::reduce_manifold_naive(
                    manifold,
                    &mut selected,
                    &mut num_selected,
                    prediction_distance,
                );

                for contact_id in &selected[..num_selected] {
                    let contact = &manifold.points[*contact_id];
                    let effective_contact_dist =
                        contact.dist - co1.contact_skin() - co2.contact_skin();

                    let keep_solver_contact = effective_contact_dist < prediction_distance || {
                        let world_pt1 = world_pos1 * contact.local_p1;
                        let world_pt2 = world_pos2 * contact.local_p2;
                        let vel1 = rb1
                            .map(|rb| rb.velocity_at_point(world_pt1))
                            .unwrap_or_default();
                        let vel2 = rb2
                            .map(|rb| rb.velocity_at_point(world_pt2))
                            .unwrap_or_default();
                        effective_contact_dist + (vel2 - vel1).dot(manifold.data.normal) * dt
                            < prediction_distance
                    };

                    if keep_solver_contact {
                        let world_pt1 = world_pos1 * contact.local_p1;
                        let world_pt2 = world_pos2 * contact.local_p2;

                        let effective_point = world_pt1.midpoint(world_pt2);

                        let solver_contact = SolverContact {
                            contact_id: [*contact_id as u32],
                            point: effective_point,
                            dist: effective_contact_dist,
                            friction,
                            restitution,
                            tangent_velocity: Default::default(),
                            is_new: (contact.data.impulse == 0.0) as u32 as Real,
                            warmstart_impulse: contact.data.warmstart_impulse,
                            warmstart_tangent_impulse: contact.data.warmstart_tangent_impulse,
                            #[cfg(feature = "dim2")]
                            warmstart_twist_impulse: na::zero(),
                            #[cfg(feature = "dim3")]
                            warmstart_twist_impulse: contact.data.warmstart_twist_impulse,
                            #[cfg(feature = "dim3")]
                            padding: Default::default(),
                        };

                        manifold.data.solver_contacts.push(solver_contact);
                    }
                }
            }

            if ALLOW_HOOKS && active_hooks.contains(ActiveHooks::MODIFY_SOLVER_CONTACTS) {
                let mut modifiable_solver_contacts =
                    core::mem::take(&mut manifold.data.solver_contacts);
                let mut modifiable_user_data = manifold.data.user_data;
                let mut modifiable_normal = manifold.data.normal;

                let mut context = ContactModificationContext {
                    bodies,
                    colliders,
                    rigid_body1: rb_handle1,
                    rigid_body2: rb_handle2,
                    collider1: pair.collider1,
                    collider2: pair.collider2,
                    manifold,
                    solver_contacts: &mut modifiable_solver_contacts,
                    normal: &mut modifiable_normal,
                    user_data: &mut modifiable_user_data,
                };

                hooks
                    .expect("hook pair must run on calling thread")
                    .modify_solver_contacts(&mut context);

                manifold.data.solver_contacts = modifiable_solver_contacts;
                manifold.data.normal = modifiable_normal;
                manifold.data.user_data = modifiable_user_data;
            }
        }
    }

    let has_any_active_contact = pair.has_any_active_contact();
    pair.no_active_contacts = !has_any_active_contact;
    if has_any_active_contact != had_any_active_contact {
        PairOutcome::Transition(rb_handle1, rb_handle2, has_any_active_contact)
    } else {
        PairOutcome::Unchanged
    }
}

/// Returns `(world_center, r_in)` for an unrotated polyline where `r_in` lies
/// strictly inside every BVH leaf AABB (not just the underlying segment). Any
/// shape whose loosened world AABB fits inside this disk is guaranteed to have
/// an empty `line.bvh().intersect_aabb(&ls_aabb)` traversal, preserving Parry's
/// empty-manifold GJK/SAT warm-start (`local_n1`) whenever a diagonal segment
/// leaf AABB overlaps the shape's AABB.
#[cfg(all(feature = "dim2", not(feature = "parallel")))]
fn polyline_aabb_clear_disk(
    line: &parry::shape::Polyline,
    pose: &crate::math::Pose,
) -> Option<(crate::math::Vector, Real)> {
    if line.num_segments() == 0 || pose.rotation != crate::math::Rotation::IDENTITY {
        return None;
    }
    let bvh = line.bvh();
    let root = bvh.root_aabb();
    let local_center = root.center();
    if !local_center.x.is_finite() || !local_center.y.is_finite() {
        return None;
    }
    let mut min_dist_sq = Real::INFINITY;
    for i in 0..line.num_segments() {
        let node = bvh.leaf_node(i as u32)?;
        let aabb = node.aabb();
        let closest = local_center.clamp(aabb.mins, aabb.maxs);
        let dist_sq = (local_center - closest).length_squared();
        if dist_sq < min_dist_sq {
            min_dist_sq = dist_sq;
        }
    }
    if !min_dist_sq.is_finite() {
        return None;
    }
    let world_center = pose.translation + local_center;
    if !world_center.x.is_finite() || !world_center.y.is_finite() {
        return None;
    }
    let scale = (pose.translation.abs() + root.mins.abs().max(root.maxs.abs()))
        .max_element()
        .max(1.0);
    let pad = 1.0e-2_f32.max(scale * (64.0 * Real::EPSILON));
    let r_in = min_dist_sq.sqrt() - pad;
    (r_in.is_finite() && r_in > 0.0).then_some((world_center, r_in))
}

#[cfg(feature = "dim2")]
#[inline]
fn is_simple_convex_typed(shape: parry::shape::TypedShape<'_>) -> bool {
    use parry::shape::TypedShape;
    matches!(
        shape,
        TypedShape::Ball(_)
            | TypedShape::Cuboid(_)
            | TypedShape::Capsule(_)
            | TypedShape::Segment(_)
            | TypedShape::Triangle(_)
            | TypedShape::ConvexPolygon(_)
            | TypedShape::RoundCuboid(_)
            | TypedShape::RoundTriangle(_)
            | TypedShape::RoundConvexPolygon(_)
    )
}

#[cfg(feature = "dim2")]
#[allow(clippy::too_many_arguments)]
fn contact_manifolds_compound_convex(
    dispatcher: &dyn PersistentQueryDispatcher<ContactManifoldData, ContactData>,
    pos12: &crate::math::Pose,
    compound: &parry::shape::Compound,
    other: &dyn parry::shape::Shape,
    other_ball: Option<&parry::shape::Ball>,
    prediction: Real,
    manifolds: &mut Vec<ContactManifold>,
    workspace: &mut Option<parry::query::ContactManifoldsWorkspace>,
    flipped: bool,
) {
    use parry::bounding_volume::{Aabb, BoundingVolume};
    use parry::query::details::{contact_manifold_ball_ball, contact_manifold_convex_ball};

    *workspace = None;

    let (pos_c2, pos_2c) = if flipped {
        let p_c2 = pos12.inverse();
        (p_c2, p_c2.inverse())
    } else {
        (*pos12, crate::math::Pose::IDENTITY)
    };

    let ls_aabb = if let Some(ball) = other_ball {
        let r = crate::math::Vector::splat(ball.radius);
        Aabb::new(pos_c2.translation - r, pos_c2.translation + r).loosened(prediction)
    } else {
        other.compute_aabb(&pos_c2).loosened(prediction)
    };
    let mut leaves_buf = [0u32; 32];
    let mut overflow: Option<Vec<u32>> = None;
    let mut count = 0usize;

    for leaf_id in compound.bvh().intersect_aabb(&ls_aabb) {
        if let Some(vec) = &mut overflow {
            vec.push(leaf_id);
        } else if count < leaves_buf.len() {
            leaves_buf[count] = leaf_id;
            count += 1;
        } else {
            let mut vec = Vec::with_capacity(64);
            vec.extend_from_slice(&leaves_buf);
            vec.push(leaf_id);
            overflow = Some(vec);
        }
    }

    let leaves: &[u32] = match &overflow {
        Some(vec) => vec.as_slice(),
        None => &leaves_buf[..count],
    };

    if leaves.is_empty() {
        manifolds.clear();
        return;
    }

    let shapes = compound.shapes();

    for (out_idx, &leaf) in leaves.iter().enumerate() {
        let Some((part_pos, part_shape)) = shapes.get(leaf as usize) else {
            continue;
        };

        let found = manifolds[out_idx..].iter().position(|m| {
            if flipped {
                m.subshape2 == leaf
            } else {
                m.subshape1 == leaf
            }
        });
        if let Some(rel) = found {
            if rel != 0 {
                manifolds.swap(out_idx, out_idx + rel);
            }
        } else {
            let mut manifold = ContactManifold::new();
            if flipped {
                manifold.subshape1 = 0;
                manifold.subshape2 = leaf;
                manifold.subshape_pos2 = Some(*part_pos);
            } else {
                manifold.subshape1 = leaf;
                manifold.subshape2 = 0;
                manifold.subshape_pos1 = Some(*part_pos);
            }
            manifolds.push(manifold);
            let last = manifolds.len() - 1;
            if out_idx != last {
                manifolds.swap(out_idx, last);
            }
        }

        let manifold = &mut manifolds[out_idx];
        let part_ref = part_shape.as_ref();

        if flipped {
            let part_pose = pos_2c * *part_pos;
            if let Some(ball) = other_ball {
                match part_ref.as_typed_shape() {
                    parry::shape::TypedShape::Ball(part_ball) => {
                        contact_manifold_ball_ball(
                            &part_pose, ball, part_ball, prediction, manifold,
                        );
                    }
                    parry::shape::TypedShape::ConvexPolygon(poly) => {
                        let ball_pose = part_pose.inverse();
                        contact_manifold_convex_polygon_ball(
                            &ball_pose, poly, ball, prediction, manifold, true,
                        );
                    }
                    _ => {
                        let ball_pose = part_pose.inverse();
                        contact_manifold_convex_ball(
                            &ball_pose, part_ref, ball, None, None, prediction, manifold, true,
                        );
                    }
                }
            } else {
                let _ = dispatcher.contact_manifold_convex_convex(
                    &part_pose, other, part_ref, None, None, prediction, manifold,
                );
            }
        } else {
            let part_pose = part_pos.inv_mul(&pos_c2);
            if let Some(ball) = other_ball {
                match part_ref.as_typed_shape() {
                    parry::shape::TypedShape::Ball(part_ball) => {
                        contact_manifold_ball_ball(
                            &part_pose, part_ball, ball, prediction, manifold,
                        );
                    }
                    parry::shape::TypedShape::ConvexPolygon(poly) => {
                        contact_manifold_convex_polygon_ball(
                            &part_pose, poly, ball, prediction, manifold, false,
                        );
                    }
                    _ => {
                        contact_manifold_convex_ball(
                            &part_pose, part_ref, ball, None, None, prediction, manifold, false,
                        );
                    }
                }
            } else {
                let _ = dispatcher.contact_manifold_convex_convex(
                    &part_pose, part_ref, other, None, None, prediction, manifold,
                );
            }
        }
    }

    manifolds.truncate(leaves.len());
}

/// Fast 2D `(ConvexPolygon, Ball)` contact manifold: rejects edge- and
/// corner-separated pairs before GJK, and runs an inlined, zero-`Pose` /
/// zero-`sincosf` specialization of Parry's exterior GJK point projection for
/// contacting leaves, producing bit-identical results to
/// `contact_manifold_convex_ball`.
#[cfg(feature = "dim2")]
#[inline]
fn contact_manifold_convex_polygon_ball(
    pos12: &crate::math::Pose,
    poly: &parry::shape::ConvexPolygon,
    ball: &parry::shape::Ball,
    prediction: Real,
    manifold: &mut ContactManifold,
    flipped: bool,
) {
    use parry::query::TrackedContact;
    use parry::query::details::contact_manifold_convex_ball;
    use parry::shape::{FeatureId, PackedFeatureId};

    // Match `ConvexPolygon::support_feature_id_toward`'s `cos(pi / 180.0)` threshold
    // without calling `libm::cosf` on every contact.
    #[cfg(feature = "f32")]
    const FACE_COS_EPS: Real = 0.999_847_7;
    #[cfg(feature = "f64")]
    const FACE_COS_EPS: Real = 0.999_847_695_156_391_3;
    #[cfg(feature = "f32")]
    debug_assert_eq!(FACE_COS_EPS, (core::f32::consts::PI / 180.0).cos());

    let local_p2_1 = pos12.translation;
    let max_dist = ball.radius + prediction;
    let safe_dist = max_dist * 1.0001 + 1.0e-5;
    let pts = poly.points();
    let normals = poly.normals();
    let n = pts.len();

    let mut outside_mask = 0u32;
    let mut outside = false;
    if n <= 32 {
        for i in 0..n {
            let signed = (local_p2_1 - pts[i]).dot(normals[i]);
            if signed > safe_dist {
                manifold.clear();
                return;
            }
            if signed > 0.0 {
                outside = true;
                outside_mask |= 1u32 << i;
            }
        }
    } else {
        for i in 0..n {
            let signed = (local_p2_1 - pts[i]).dot(normals[i]);
            if signed > safe_dist {
                manifold.clear();
                return;
            }
            if signed > 0.0 {
                outside = true;
            }
        }
    }

    if !outside {
        contact_manifold_convex_ball(pos12, poly, ball, None, None, prediction, manifold, flipped);
        return;
    }

    let mut has_edge = false;
    let mut best_d2 = Real::MAX;
    if n <= 32 {
        let mut mask = outside_mask;
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let a = pts[i];
            let ap = local_p2_1 - a;
            let next = if i + 1 == n { 0 } else { i + 1 };
            let b = pts[next];
            let ab = b - a;
            let ab_ap = ab.dot(ap);
            let sqnab = ab.length_squared();
            if ab_ap > 0.0 && ab_ap < sqnab {
                has_edge = true;
                break;
            } else if ab_ap <= 0.0 {
                let d2 = ap.length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                }
            } else {
                let d2 = (local_p2_1 - b).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                }
            }
        }
    } else {
        for i in 0..n {
            let a = pts[i];
            let ap = local_p2_1 - a;
            if ap.dot(normals[i]) > 0.0 {
                let next = if i + 1 == n { 0 } else { i + 1 };
                let b = pts[next];
                let ab = b - a;
                let ab_ap = ab.dot(ap);
                let sqnab = ab.length_squared();
                if ab_ap > 0.0 && ab_ap < sqnab {
                    has_edge = true;
                    break;
                } else if ab_ap <= 0.0 {
                    let d2 = ap.length_squared();
                    if d2 < best_d2 {
                        best_d2 = d2;
                    }
                } else {
                    let d2 = (local_p2_1 - b).length_squared();
                    if d2 < best_d2 {
                        best_d2 = d2;
                    }
                }
            }
        }
    }

    if !has_edge && best_d2 > safe_dist * safe_dist {
        manifold.clear();
        return;
    }

    let Some(local_p1) = project_point_convex_polygon_exterior(pts, local_p2_1) else {
        contact_manifold_convex_ball(pos12, poly, ball, None, None, prediction, manifold, flipped);
        return;
    };

    let dpos = local_p2_1 - local_p1;
    let dist = dpos.length();
    if dist > max_dist {
        manifold.clear();
        return;
    }

    let local_n1 = if dist == 0.0 {
        local_p2_1.normalize_or(crate::math::Vector::Y)
    } else {
        dpos / dist
    };

    let rcp = dist.recip();
    let fid1 = if rcp.is_finite() && rcp > 0.0 {
        let local_dir = dpos * rcp;
        let mut found = None;
        for (i, normal) in normals.iter().enumerate() {
            if normal.dot(local_dir) >= FACE_COS_EPS {
                found = Some(FeatureId::Face(i as u32));
                break;
            }
        }
        found.unwrap_or_else(|| {
            FeatureId::Vertex(point_cloud_support_id_2d(local_dir, pts) as u32)
        })
    } else {
        FeatureId::Unknown
    };

    let local_n2 = pos12.rotation.inverse() * -local_n1;
    let local_p2 = local_n2 * ball.radius;

    let contact_point = TrackedContact::flipped(
        local_p1,
        local_p2,
        fid1.into(),
        PackedFeatureId::face(0),
        dist - ball.radius,
        flipped,
    );

    if manifold.points.len() != 1 {
        manifold.clear();
        manifold.points.push(contact_point);
    } else {
        manifold.points[0].copy_geometry_from(contact_point);
    }

    if flipped {
        manifold.local_n1 = local_n2;
        manifold.local_n2 = local_n1;
    } else {
        manifold.local_n1 = local_n1;
        manifold.local_n2 = local_n2;
    }
}

#[cfg(feature = "dim2")]
#[inline(always)]
fn point_cloud_support_id_2d(dir: crate::math::Vector, pts: &[crate::math::Vector]) -> usize {
    let mut best_pt = 0;
    let mut best_dot = pts[0].dot(dir);
    for (i, &p) in pts.iter().enumerate().skip(1) {
        let dot = p.dot(dir);
        if dot > best_dot {
            best_dot = dot;
            best_pt = i;
        }
    }
    best_pt
}

/// Bit-exact specialization of Parry's `local_point_projection_on_support_map`
/// for an exterior 2D `ConvexPolygon` point, avoiding `Pose::new(..., 0.0)`
/// (`sincosf`), virtual dispatch, and redundant `ConstantOrigin` transforms.
#[cfg(feature = "dim2")]
#[inline]
fn project_point_convex_polygon_exterior(
    pts: &[crate::math::Vector],
    point: crate::math::Vector,
) -> Option<crate::math::Vector> {
    use crate::math::Vector;
    use parry::query::PointQueryWithLocation;
    use parry::shape::{Triangle, TrianglePointLocation};

    let eps_tol: Real = parry::query::gjk::eps_tol();
    let eps_rel: Real = eps_tol.sqrt();

    let dir0 = point.try_normalize().unwrap_or(Vector::X);
    let sp0 = pts[point_cloud_support_id_2d(dir0, pts)];

    let mut orig1 = [Vector::ZERO; 3];
    let mut cso = [Vector::ZERO; 3];
    orig1[0] = sp0;
    cso[0] = sp0 - point;

    let mut proj_coords = [1.0 as Real, 0.0];
    let mut dim: usize = 0;
    let mut prev_vertices = [0usize, 1, 2];
    let mut prev_dim: usize = 0;
    let mut prev_proj = [0.0 as Real; 2];

    let mut proj = cso[0];
    if proj.try_normalize().is_none() {
        return None;
    }

    let mut max_bound = Real::MAX;
    let mut niter = 0u32;

    loop {
        let old_max_bound = max_bound;
        let (dir, dist) = (-proj).normalize_and_length();
        if dist <= eps_tol {
            return None;
        }
        max_bound = dist;

        if max_bound >= old_max_bound {
            let mut res = Vector::ZERO;
            for i in 0..=prev_dim {
                res += orig1[prev_vertices[i]] * prev_proj[i];
            }
            return Some(res);
        }

        let sp = pts[point_cloud_support_id_2d(dir, pts)];
        let cso_pt = sp - point;
        let min_bound = -dir.dot(cso_pt);

        if max_bound - min_bound <= eps_rel * max_bound {
            let mut res = Vector::ZERO;
            for i in 0..=dim {
                res += orig1[i] * proj_coords[i];
            }
            return Some(res);
        }

        prev_dim = dim;
        prev_proj = proj_coords;
        prev_vertices = [0, 1, 2];
        let mut duplicate = false;
        for i in 0..=dim {
            if (cso[i] - cso_pt).length_squared() < eps_tol {
                duplicate = true;
                break;
            }
        }
        if duplicate {
            let mut res = Vector::ZERO;
            for i in 0..=dim {
                res += orig1[i] * proj_coords[i];
            }
            return Some(res);
        }

        dim += 1;
        orig1[dim] = sp;
        cso[dim] = cso_pt;

        proj = if dim == 1 {
            let a = cso[0];
            let b = cso[1];
            let ab = b - a;
            let ap = Vector::ZERO - a;
            let ab_ap = ab.dot(ap);
            let sqnab = ab.length_squared();
            if ab_ap <= 0.0 {
                proj_coords[0] = 1.0;
                dim = 0;
                a
            } else if ab_ap >= sqnab {
                proj_coords[0] = 1.0;
                orig1.swap(0, 1);
                cso.swap(0, 1);
                prev_vertices.swap(0, 1);
                dim = 0;
                b
            } else {
                let u = ab_ap / sqnab;
                proj_coords = [1.0 - u, u];
                a + ab * u
            }
        } else {
            let (tri_proj, location) = Triangle::new(cso[0], cso[1], cso[2])
                .project_local_point_and_get_location(Vector::ZERO, true);
            match location {
                TrianglePointLocation::OnVertex(i) => {
                    let idx = i as usize;
                    orig1.swap(0, idx);
                    cso.swap(0, idx);
                    prev_vertices.swap(0, idx);
                    proj_coords[0] = 1.0;
                    dim = 0;
                }
                TrianglePointLocation::OnEdge(0, coords) => {
                    proj_coords = coords;
                    dim = 1;
                }
                TrianglePointLocation::OnEdge(1, coords) => {
                    orig1.swap(0, 2);
                    cso.swap(0, 2);
                    prev_vertices.swap(0, 2);
                    proj_coords[0] = coords[1];
                    proj_coords[1] = coords[0];
                    dim = 1;
                }
                TrianglePointLocation::OnEdge(2, coords) => {
                    orig1.swap(1, 2);
                    cso.swap(1, 2);
                    prev_vertices.swap(1, 2);
                    proj_coords = coords;
                    dim = 1;
                }
                _ => {}
            }
            tri_proj.point
        };

        if dim == 2 {
            if min_bound >= eps_tol {
                let mut res = Vector::ZERO;
                for i in 0..=prev_dim {
                    res += orig1[prev_vertices[i]] * prev_proj[i];
                }
                return Some(res);
            } else {
                return None;
            }
        }

        niter += 1;
        if niter == 100 {
            return None;
        }
    }
}

#[cfg(feature = "dim2")]
fn contact_manifolds_compound_compound(
    dispatcher: &dyn PersistentQueryDispatcher<ContactManifoldData, ContactData>,
    pos12: &crate::math::Pose,
    compound1: &parry::shape::Compound,
    compound2: &parry::shape::Compound,
    prediction: Real,
    manifolds: &mut Vec<ContactManifold>,
    workspace: &mut Option<parry::query::ContactManifoldsWorkspace>,
) {
    use parry::bounding_volume::BoundingVolume;

    *workspace = None;

    let mut c1 = compound1;
    let mut c2 = compound2;
    let mut pos12 = *pos12;
    let mut pos21 = pos12.inverse();

    let ls_aabb1 = c1.bvh().root_aabb();
    let ls_aabb2 = c2.bvh().root_aabb();
    let flipped =
        ls_aabb1.half_extents().length_squared() < ls_aabb2.half_extents().length_squared();

    let ls_aabb2 = if flipped {
        core::mem::swap(&mut c1, &mut c2);
        core::mem::swap(&mut pos12, &mut pos21);
        ls_aabb1
    } else {
        ls_aabb2
    };

    let ls_aabb2_1 = ls_aabb2.transform_by(&pos12).loosened(prediction);
    let shapes1 = c1.shapes();
    let shapes2 = c2.shapes();
    let bvh2 = c2.bvh();
    let mut out_idx = 0usize;

    for leaf1 in c1.bvh().intersect_aabb(&ls_aabb2_1) {
        let Some((part_pos1, part_shape1)) = shapes1.get(leaf1 as usize) else {
            continue;
        };
        let pos211 = pos21 * *part_pos1;
        let ls_part_aabb1_2 = part_shape1.compute_aabb(&pos211).loosened(prediction);

        for leaf2 in bvh2.intersect_aabb(&ls_part_aabb1_2) {
            let Some((part_pos2, part_shape2)) = shapes2.get(leaf2 as usize) else {
                continue;
            };
            let pos2211 = part_pos2.inv_mul(&pos211);
            let (s1, s2) = if flipped {
                (leaf2, leaf1)
            } else {
                (leaf1, leaf2)
            };

            let found = manifolds[out_idx..]
                .iter()
                .position(|m| m.subshape1 == s1 && m.subshape2 == s2);
            if let Some(rel) = found {
                if rel != 0 {
                    manifolds.swap(out_idx, out_idx + rel);
                }
            } else {
                let mut manifold = ContactManifold::new();
                manifold.subshape1 = s1;
                manifold.subshape2 = s2;
                if flipped {
                    manifold.subshape_pos1 = Some(*part_pos2);
                    manifold.subshape_pos2 = Some(*part_pos1);
                } else {
                    manifold.subshape_pos1 = Some(*part_pos1);
                    manifold.subshape_pos2 = Some(*part_pos2);
                }
                manifolds.push(manifold);
                let last = manifolds.len() - 1;
                if out_idx != last {
                    manifolds.swap(out_idx, last);
                }
            }

            let manifold = &mut manifolds[out_idx];
            if flipped {
                let _ = dispatcher.contact_manifold_convex_convex(
                    &pos2211,
                    part_shape2.as_ref(),
                    part_shape1.as_ref(),
                    None,
                    None,
                    prediction,
                    manifold,
                );
            } else {
                let _ = dispatcher.contact_manifold_convex_convex(
                    &pos2211.inverse(),
                    part_shape1.as_ref(),
                    part_shape2.as_ref(),
                    None,
                    None,
                    prediction,
                    manifold,
                );
            }
            out_idx += 1;
        }
    }

    manifolds.truncate(out_idx);
}
