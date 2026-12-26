use crate::alloc_prelude::*;
use crate::dynamics::{IntegrationParameters, RigidBodySet};
use crate::geometry::pair_bits::PairBits;
use crate::geometry::{Aabb, BroadPhasePairEvent, ColliderHandle, ColliderPair, ColliderSet};
use crate::math::Real;
use parry::partitioning::{Bvh, BvhWorkspace};
use parry::utils::hashmap::HashMap;

/// The broad-phase collision detector that quickly filters out distant object pairs.
///
/// The broad-phase is the "first pass" of collision detection. It uses a hierarchical
/// bounding volume tree (BVH) to quickly identify which collider pairs are close enough
/// to potentially collide, avoiding expensive narrow-phase checks for distant objects.
///
/// Think of it as a "spatial index" that answers: "Which objects are near each other?"
///
/// You typically don't interact with this directly - it's managed by [`PhysicsPipeline`](crate::pipeline::PhysicsPipeline).
/// However, you can use it to create a [`QueryPipeline`](crate::pipeline::QueryPipeline) for spatial queries.
#[derive(Default, Clone)]
#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
pub struct BroadPhaseBvh {
    pub(crate) tree: Bvh,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    workspace: BvhWorkspace,
    pairs: Vec<((ColliderHandle, ColliderHandle), u32)>,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    active_bits: PairBits,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    seen_bits: PairBits,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    overflow_pairs: HashMap<(ColliderHandle, ColliderHandle), usize>,
    #[cfg_attr(feature = "serde-serialize", serde(skip))]
    bits_synced: bool,
    frame_index: u32,
    optimization_strategy: BvhOptimizationStrategy,
}

// TODO: would be interesting to try out:
// "Fast Insertion-Based Optimization of Bounding Volume Hierarchies"
// by Bittner et al.
/// Selection of strategies to maintain through time the broad-phase BVH in shape that remains
/// efficient for collision-detection and scene queries.
#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum BvhOptimizationStrategy {
    /// Different sub-trees of the BVH will be optimized at each frame.
    #[default]
    SubtreeOptimizer,
    /// Disables incremental BVH optimization (discouraged).
    ///
    /// This should not be used except for debugging purpose.
    None,
}

const ENABLE_TREE_VALIDITY_CHECK: bool = false;

impl BroadPhaseBvh {
    const CHANGE_DETECTION_ENABLED: bool = true;
    const CHANGE_DETECTION_FACTOR: Real = 1.0e-2;

    /// Initializes a new empty broad-phase.
    pub fn new() -> Self {
        Self::default()
    }

    /// Initializes a new empty broad-phase with the specified strategy for incremental
    /// BVH optimization.
    pub fn with_optimization_strategy(optimization_strategy: BvhOptimizationStrategy) -> Self {
        Self {
            optimization_strategy,
            ..Default::default()
        }
    }

    /// Updates the broad-phase.
    ///
    /// The results are output through the `events` struct. The broad-phase algorithm is only
    /// required to generate new events (i.e. no need to re-send an `AddPair` event if it was already
    /// sent previously and no `RemovePair` happened since then). Sending redundant events is allowed
    /// but can result in a slight computational overhead.
    ///
    /// # Parameters
    /// - `params`: the integration parameters governing the simulation.
    /// - `colliders`: the set of colliders. Change detection with `collider.needs_broad_phase_update()`
    ///   can be relied on at this stage.
    /// - `modified_colliders`: colliders that are know to be modified since the last update.
    /// - `removed_colliders`: colliders that got removed since the last update. Any associated data
    ///   in the broad-phase should be removed by this call to `update`.
    /// - `events`: the broad-phase’s output. They indicate what collision pairs need to be created
    ///   and what pairs need to be removed. It is OK to create pairs for colliders that don’t
    ///   actually collide (though this can increase computational overhead in the narrow-phase)
    ///   but it is important not to indicate removal of a collision pair if the underlying colliders
    ///   are still touching or closer than `prediction_distance`.
    pub fn update(
        &mut self,
        params: &IntegrationParameters,
        colliders: &ColliderSet,
        bodies: &RigidBodySet,
        modified_colliders: &[ColliderHandle],
        removed_colliders: &[ColliderHandle],
        events: &mut Vec<BroadPhasePairEvent>,
    ) {
        self.frame_index = self.frame_index.overflowing_add(1).0;

        // Removals must be handled first, in case another collider in
        // `modified_colliders` shares the same index.
        for handle in removed_colliders {
            self.tree.remove(handle.into_raw_parts().0);
        }

        // if modified_colliders.is_empty() {
        //     return;
        // }

        let first_pass = self.tree.is_empty();

        // let t0 = std::time::Instant::now();
        for modified in modified_colliders {
            if let Some(collider) = colliders.get(*modified) {
                if !collider.is_enabled() || !collider.changes.needs_broad_phase_update() {
                    continue;
                }

                let aabb = collider.compute_broad_phase_aabb(params, bodies);

                let change_detection_skin = if Self::CHANGE_DETECTION_ENABLED {
                    Self::CHANGE_DETECTION_FACTOR * params.length_unit
                } else {
                    0.0
                };

                self.tree.insert_or_update_partially(
                    aabb,
                    modified.into_raw_parts().0,
                    change_detection_skin,
                );
            }
        }

        if ENABLE_TREE_VALIDITY_CHECK {
            if first_pass {
                self.tree.assert_well_formed();
            }

            self.tree.assert_well_formed_topology_only();
        }

        // let t0 = std::time::Instant::now();
        match self.optimization_strategy {
            BvhOptimizationStrategy::SubtreeOptimizer => {
                self.tree.optimize_incremental(&mut self.workspace);
            }
            BvhOptimizationStrategy::None => {}
        };
        // println!(
        //     "Incremental optimization: {}",
        //     t0.elapsed().as_secs_f32() * 1000.0
        // );

        // NOTE: we run refit after optimization so we can skip updating internal nodes during
        //       optimization, and so we can reorder the tree in memory (in depth-first order)
        //       to make it more cache friendly after the rebuild shuffling everything around.
        // let t0 = std::time::Instant::now();
        self.tree.refit(&mut self.workspace);

        if ENABLE_TREE_VALIDITY_CHECK {
            self.tree.assert_well_formed();
        }

        // println!("Refit: {}", t0.elapsed().as_secs_f32() * 1000.0);
        // println!(
        //     "leaf count: {}/{} (changed: {})",
        //     self.tree.leaf_count(),
        //     self.tree.reachable_leaf_count(0),
        //     self.tree.changed_leaf_count(0),
        // );
        // self.tree.assert_is_depth_first();
        // self.tree.assert_well_formed();
        // println!(
        //     "Is well formed. Tree height: {}",
        //     self.tree.subtree_height(0),
        // );
        // // println!("Tree quality: {}", self.tree.quality_metric());

        if !self.bits_synced {
            self.active_bits.clear_all();
            self.overflow_pairs.clear();
            for (idx, &((h0, h1), _)) in self.pairs.iter().enumerate() {
                let s0 = h0.into_raw_parts().0;
                let s1 = h1.into_raw_parts().0;
                if self.active_bits.insert_raw(s0, s1).is_none() {
                    self.overflow_pairs.insert((h0, h1), idx);
                }
            }
            self.bits_synced = true;
        }

        // Purge dead pairs before BVH traversal so reused arena slots cannot
        // collide with stale `active_bits`. Mirrors the silent drop in the
        // outdated-pair pass below (no DeletePair emitted for removed handles).
        if !removed_colliders.is_empty() && !self.pairs.is_empty() {
            let active_bits = &mut self.active_bits;
            let mut removed_any = false;
            self.pairs.retain(|&((h0, h1), _)| {
                if colliders.contains(h0) && colliders.contains(h1) {
                    true
                } else {
                    active_bits.remove_raw(h0.into_raw_parts().0, h1.into_raw_parts().0);
                    removed_any = true;
                    false
                }
            });
            if removed_any && !self.overflow_pairs.is_empty() {
                self.overflow_pairs.clear();
                for (idx, &((h0, h1), _)) in self.pairs.iter().enumerate() {
                    let s0 = h0.into_raw_parts().0;
                    let s1 = h1.into_raw_parts().0;
                    if !PairBits::in_bounds_raw(s0, s1) {
                        self.overflow_pairs.insert((h0, h1), idx);
                    }
                }
            }
        }

        self.seen_bits.clear_and_match_len(&self.active_bits);
        let frame_index = self.frame_index;
        let has_removals = !removed_colliders.is_empty();
        let active_bits = &mut self.active_bits;
        let seen_bits = &mut self.seen_bits;
        let pairs = &mut self.pairs;
        let overflow_pairs = &mut self.overflow_pairs;

        let mut pairs_collector = |co1: u32, co2: u32| {
            assert_ne!(co1, co2);

            if let Some((hi, word, mask)) = PairBits::location_raw(co1, co2) {
                if active_bits.contains_loc(word, mask) {
                    seen_bits.set_loc(hi, word, mask);
                    return;
                }
                let Some((_, mut handle1)) = colliders.get_unknown_gen(co1) else {
                    return;
                };
                let Some((_, mut handle2)) = colliders.get_unknown_gen(co2) else {
                    return;
                };
                if co1 > co2 {
                    core::mem::swap(&mut handle1, &mut handle2);
                }
                active_bits.set_loc(hi, word, mask);
                seen_bits.set_loc(hi, word, mask);
                pairs.push(((handle1, handle2), frame_index));
                events.push(BroadPhasePairEvent::AddPair(ColliderPair::new(
                    handle1, handle2,
                )));
                return;
            }

            let Some((_, mut handle1)) = colliders.get_unknown_gen(co1) else {
                return;
            };
            let Some((_, mut handle2)) = colliders.get_unknown_gen(co2) else {
                return;
            };

            if co1 > co2 {
                core::mem::swap(&mut handle1, &mut handle2);
            }

            if let Some(&idx) = overflow_pairs.get(&(handle1, handle2)) {
                pairs[idx].1 = frame_index;
            } else {
                let idx = pairs.len();
                pairs.push(((handle1, handle2), frame_index));
                overflow_pairs.insert((handle1, handle2), idx);
                events.push(BroadPhasePairEvent::AddPair(ColliderPair::new(
                    handle1, handle2,
                )));
            }
        };

        // let t0 = std::time::Instant::now();
        self.tree
            .traverse_bvtt_single_tree::<{ Self::CHANGE_DETECTION_ENABLED }>(
                &mut self.workspace,
                &mut pairs_collector,
            );
        // println!("Detection: {}", t0.elapsed().as_secs_f32() * 1000.0);
        // println!(">>>>>> Num events: {}", events.iter().len());

        // Find outdated entries in deterministic insertion order using a linear
        // compaction pass over `self.pairs` instead of rehashing an IndexMap.
        let mut removed_any = false;
        let tree = &self.tree;
        let active_bits = &mut self.active_bits;
        let seen_bits = &self.seen_bits;
        self.pairs.retain_mut(|((h0, h1), timestamp)| {
            let s0 = h0.into_raw_parts().0;
            let s1 = h1.into_raw_parts().0;
            let loc = PairBits::location_ordered_raw(s0, s1);
            let seen = match loc {
                Some((word, mask)) => {
                    if seen_bits.contains_loc(word, mask) {
                        *timestamp = frame_index;
                        true
                    } else {
                        false
                    }
                }
                None => *timestamp == frame_index,
            };
            if !seen {
                let (Some(node0), Some(node1)) = (tree.leaf_node(s0), tree.leaf_node(s1)) else {
                    if let Some((word, mask)) = loc {
                        active_bits.remove_loc(word, mask);
                    }
                    removed_any = true;
                    return false;
                };

                if !has_removals
                    && Self::CHANGE_DETECTION_ENABLED
                    && !node0.is_changed()
                    && !node1.is_changed()
                {
                    return true;
                }

                if has_removals && (!colliders.contains(*h0) || !colliders.contains(*h1)) {
                    if let Some((word, mask)) = loc {
                        active_bits.remove_loc(word, mask);
                    }
                    removed_any = true;
                    return false;
                }

                if (!Self::CHANGE_DETECTION_ENABLED || node0.is_changed() || node1.is_changed())
                    && !node0.intersects(node1)
                {
                    if let Some((word, mask)) = loc {
                        active_bits.remove_loc(word, mask);
                    }
                    removed_any = true;
                    events.push(BroadPhasePairEvent::DeletePair(ColliderPair::new(*h0, *h1)));
                    false
                } else {
                    true
                }
            } else {
                true
            }
        });

        if removed_any && !self.overflow_pairs.is_empty() {
            self.overflow_pairs.clear();
            for (idx, &((h0, h1), _)) in self.pairs.iter().enumerate() {
                let s0 = h0.into_raw_parts().0;
                let s1 = h1.into_raw_parts().0;
                if !PairBits::in_bounds_raw(s0, s1) {
                    self.overflow_pairs.insert((h0, h1), idx);
                }
            }
        }

        // println!(
        //     "Post-filtering: {} (added pairs: {}, removed pairs: {})",
        //     t0.elapsed().as_secs_f32() * 1000.0,
        //     added_pairs,
        //     removed_pairs
        // );
    }

    /// Sets the AABB associated to the given collider.
    ///
    /// The AABB change will be immediately applied and propagated through the underlying BVH.
    /// Change detection will automatically take it into account during the next broad-phase update.
    pub fn set_aabb(&mut self, params: &IntegrationParameters, handle: ColliderHandle, aabb: Aabb) {
        let change_detection_skin = if Self::CHANGE_DETECTION_ENABLED {
            Self::CHANGE_DETECTION_FACTOR * params.length_unit
        } else {
            0.0
        };
        self.tree.insert_with_change_detection(
            aabb,
            handle.into_raw_parts().0,
            change_detection_skin,
        );
    }
}
