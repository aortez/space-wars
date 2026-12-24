//! Contact graph rooted in real terrain. Actors are obstacles, not transfer
//! destinations or shortcuts for assigning a pile to a terrain body.
use super::*;
use std::collections::VecDeque;

pub(super) struct ContactGraph {
    pub neighbors: Vec<Vec<usize>>,
    pub roots: Vec<Vec<BodyId>>,
    pub destination: Vec<Option<BodyId>>,
    positions: Vec<Vec2>,
    sizes: Vec<f32>,
}

impl ContactGraph {
    pub fn new(
        world: &PhysicsWorld,
        grains: &[TerrainGrain],
        fields: &BTreeMap<BodyId, TerrainBodyMut<'_>>,
    ) -> Self {
        let _span = crate::profile::span("support_graph");
        let field_entries: Vec<(BodyId, &Terrain, &TerrainGeometry, BodyMotion, f32, f32)> = fields
            .iter()
            .map(|(&body, field)| {
                let motion = world.motion(body).expect("terrain body");
                let (s, c) = libm::sincosf(-motion.angle);
                (body, &*field.terrain, &*field.geometry, motion, s, c)
            })
            .collect();
        let field_body_handles: Vec<_> = field_entries
            .iter()
            .map(|&(body, ..)| world.body_handle(body).expect("terrain body handle"))
            .collect();
        let mut graph = Self {
            neighbors: vec![Vec::new(); grains.len()],
            roots: vec![Vec::new(); grains.len()],
            destination: vec![None; grains.len()],
            positions: grains
                .iter()
                .map(|g| world.kinematics(g.body()).unwrap().0)
                .collect(),
            sizes: grains.iter().map(|g| g.cell_size()).collect(),
        };
        if !grains.is_empty() {
            let mut grain_handles = Vec::with_capacity(grains.len());
            let mut grain_max_sep = Vec::with_capacity(grains.len());
            let mut max_slot = 0usize;
            let mut any_live_collider = false;
            for g in grains {
                if let Some(handle) = world.collider_handle(g.collider()) {
                    max_slot = max_slot.max(handle.into_raw_parts().0 as usize);
                    grain_handles.push(handle);
                    any_live_collider = true;
                } else {
                    // Grains whose primary collider was removed stay unsupported
                    // while keeping original grain indices aligned.
                    grain_handles.push(rapier2d::prelude::ColliderHandle::invalid());
                }
                grain_max_sep.push(g.cell_size() * 0.05);
            }
            if any_live_collider {
                let mut slot_to_grain = vec![u32::MAX; max_slot + 1];
                for (i, &handle) in grain_handles.iter().enumerate() {
                    if handle != rapier2d::prelude::ColliderHandle::invalid() {
                        slot_to_grain[handle.into_raw_parts().0 as usize] = i as u32;
                    }
                }
                let positions = &graph.positions;
                let neighbors = &mut graph.neighbors;
                let roots = &mut graph.roots;
                world.visit_loose_support_pairs(
                    &grain_handles,
                    &grain_max_sep,
                    &slot_to_grain,
                    &field_body_handles,
                    |i, j, min_dist| {
                        let dist = positions[i].distance_to(positions[j]);
                        let r_sum = grains[i].radius() + grains[j].radius();
                        let ok_i = min_dist <= grain_max_sep[i] && dist <= r_sum + grain_max_sep[i];
                        let ok_j = min_dist <= grain_max_sep[j] && dist <= r_sum + grain_max_sep[j];
                        if ok_i || ok_j {
                            if !neighbors[i].contains(&j) {
                                neighbors[i].push(j);
                            }
                            if !neighbors[j].contains(&i) {
                                neighbors[j].push(i);
                            }
                        }
                    },
                    |i, field_idx, local_fn| {
                        let (body, terrain, geometry, motion, s, c) = field_entries[field_idx];
                        if roots[i].contains(&body) {
                            return true;
                        }
                        let delta = positions[i] - motion.position;
                        let local = Vec2::new(delta.x * c - delta.y * s, delta.x * s + delta.y * c);
                        let point = local_fn();
                        if local.distance_to(point.position) <= grains[i].cell_size() * 0.7
                            && geometry
                                .contact_cell(terrain, point.position, point.normal)
                                .is_some()
                        {
                            roots[i].push(body);
                            return true;
                        }
                        false
                    },
                );
            }
        }
        for n in &mut graph.neighbors {
            n.sort_unstable();
        }
        // Stable multi-source breadth-first traversal prefers the closest root;
        // body/grain identity breaks equal-depth ties independently of Rapier handles.
        let mut roots: Vec<_> = graph
            .roots
            .iter()
            .enumerate()
            .flat_map(|(i, roots)| roots.iter().map(move |&body| (body, grains[i].id(), i)))
            .collect();
        roots.sort();
        let mut queue = VecDeque::new();
        for (body, _, i) in roots {
            if graph.destination[i].is_none() {
                graph.destination[i] = Some(body);
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            let body = graph.destination[i];
            for &j in &graph.neighbors[i] {
                if graph.destination[j].is_none() {
                    graph.destination[j] = body;
                    queue.push_back(j);
                }
            }
        }
        graph
    }

    pub fn grounded(&self, ready: &BTreeSet<usize>) -> BTreeSet<usize> {
        let mut grounded = BTreeSet::new();
        let mut queue = VecDeque::new();
        for &i in ready {
            if self.destination[i].is_some_and(|body| self.roots[i].contains(&body)) {
                grounded.insert(i);
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            for &j in &self.neighbors[i] {
                if ready.contains(&j)
                    && self.destination[j] == self.destination[i]
                    && grounded.insert(j)
                {
                    queue.push_back(j);
                }
            }
        }
        grounded
    }

    pub fn group(
        &self,
        seed: usize,
        ready: &BTreeSet<usize>,
        attempted: &BTreeSet<usize>,
        limit: usize,
    ) -> Vec<usize> {
        let mut seen = BTreeSet::from([seed]);
        let mut queue = VecDeque::from([seed]);
        let mut group = Vec::new();
        while let Some(i) = queue.pop_front() {
            if !ready.contains(&i)
                || attempted.contains(&i)
                || self.destination[i] != self.destination[seed]
            {
                continue;
            }
            group.push(i);
            if group.len() == limit {
                break;
            }
            // Small gaps between supported proxies still require coordinated
            // placement. Scan only on an attempted group, not every physics tick.
            for &j in ready {
                if self.positions[i].distance_to(self.positions[j]) <= self.sizes[i] * 2.5
                    && seen.insert(j)
                {
                    queue.push_back(j);
                }
            }
        }
        group
    }
}
