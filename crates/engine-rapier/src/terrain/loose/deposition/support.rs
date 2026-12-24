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
        let ids: crate::world::FastMap<_, _> = grains
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id(), i))
            .collect();
        let field_entries: Vec<(BodyId, &Terrain, &TerrainGeometry, BodyMotion, f32, f32)> = fields
            .iter()
            .map(|(&body, field)| {
                let motion = world.motion(body).expect("terrain body");
                let (s, c) = libm::sincosf(-motion.angle);
                (body, &*field.terrain, &*field.geometry, motion, s, c)
            })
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
        for (i, grain) in grains.iter().enumerate() {
            let position = graph.positions[i];
            let cell_size = grain.cell_size();
            let radius = grain.radius();
            let max_sep = cell_size * 0.05;
            world.visit_support_contacts_filtered(
                grain.collider(),
                max_sep,
                |other_col, body| {
                    ids.contains_key(&other_col.entity)
                        || field_entries.iter().any(|&(b, ..)| b == body)
                },
                |other_col, body, local_fn| {
                    if let Some(&j) = ids.get(&other_col.entity) {
                        let other_position = graph.positions[j];
                        let limit = radius + grains[j].radius() + max_sep;
                        if position.distance_to(other_position) <= limit {
                            if !graph.neighbors[i].contains(&j) {
                                graph.neighbors[i].push(j);
                            }
                            if !graph.neighbors[j].contains(&i) {
                                graph.neighbors[j].push(i);
                            }
                        }
                    } else if !graph.roots[i].contains(&body)
                        && let Some(&(_, terrain, geometry, motion, s, c)) =
                            field_entries.iter().find(|&&(b, ..)| b == body)
                    {
                        let delta = position - motion.position;
                        let local = Vec2::new(delta.x * c - delta.y * s, delta.x * s + delta.y * c);
                        let point = local_fn();
                        if local.distance_to(point.position) <= cell_size * 0.7
                            && geometry
                                .contact_cell(terrain, point.position, point.normal)
                                .is_some()
                        {
                            graph.roots[i].push(body);
                        }
                    }
                },
            );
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
