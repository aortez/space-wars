//! Build one supported terrain cell from a patch of settled grains.
use super::*;
use crate::world::CollisionGroups;
use engine_terrain::{Cell, CellDeposit};

impl Dust {
    pub fn pack(&mut self, world: &mut PhysicsWorld, ground: &mut TerrainFragment) {
        if let Some(chunks) = self.pack_on(world, ground.into()) {
            ground.edited_chunks = chunks;
            ground.hash = ground.terrain.hash();
        }
    }

    pub(super) fn pack_on(
        &mut self,
        world: &mut PhysicsWorld,
        ground: TerrainBodyMut<'_>,
    ) -> Option<Vec<ChunkId>> {
        let id = ground.assembly.body();
        let pose = world.motion(id).unwrap();
        let frame = self.frame.cache(world);
        let inv_sc = self.rotation.sin_cos(-pose.angle);
        let field = &*ground.terrain;
        let mut sites = BTreeSet::new();
        let mut ready = Vec::new();
        let mut resting: Vec<_> = self
            .packets
            .iter()
            .filter(|p| p.resting())
            .map(|p| {
                let point = world.motion(p.grain.body()).unwrap().position;
                let local = GrainRotation::rotate_with(point - pose.position, inv_sc);
                let height = if self.frame.planet.is_some() {
                    local.length_squared()
                } else {
                    local.y
                };
                (&p.grain, point, local, height)
            })
            .collect();
        if resting.len() < PER_CELL {
            return None;
        }
        // The lowest grains stand directly on the bank. Work upwards so
        // only grains supported by that bank or this resting pile qualify.
        // A tank, falling slab or unrelated ledge cannot donate its dust.
        resting.sort_by(|a, b| a.3.total_cmp(&b.3).then(a.0.id().cmp(&b.0.id())));
        let mut supported = BTreeSet::new();
        for (grain, pos, point, _) in resting {
            let up = frame.up(pos);
            let Some(cell) = field.local_to_cell(point) else {
                continue;
            };
            let mut on_floor = false;
            let mut on_pile = false;
            world.visit_active_contacts(
                grain.collider(),
                |other_entity, c_pos, normal, sep, other_vel| {
                    if frame.supports_contact(c_pos, normal, sep, up, other_vel) {
                        on_floor |= other_entity == id.entity && normal.dot(up) > 0.5;
                        on_pile |= supported.contains(&other_entity);
                    }
                    on_floor && on_pile
                },
            );
            if !on_floor && !on_pile {
                continue;
            }
            supported.insert(grain.id());
            ready.push((grain.id(), point, grain.cell()));
            if on_floor {
                // A cell needs a solid face on its downhill side. On a
                // diagonal both grid directions can carry that load.
                let radial = GrainRotation::rotate_with(up, inv_sc);
                for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                    if radial.dot(Vec2::new(dx as f32, dy as f32)) <= 0.5 {
                        continue;
                    }
                    for side in -1..=1 {
                        let at = CellCoord::new(cell.x + dy * side, cell.y - dx * side);
                        if field.cell(at) == Some(Cell::VOID)
                            && field
                                .cell(CellCoord::new(at.x - dx, at.y - dy))
                                .is_some_and(|c| c.material != MaterialId::VOID)
                        {
                            sites.insert((at.y, at.x, dx != 0));
                        }
                    }
                }
            }
        }
        if ready.len() < PER_CELL || sites.is_empty() {
            return None;
        }
        // Rotate a small preview budget so one permanently blocked pile
        // cannot starve all the others. Publish at most one cell per pass.
        let start = self.cursor % sites.len();
        let sites_vec: Vec<_> = sites
            .iter()
            .copied()
            .cycle()
            .skip(start)
            .take(sites.len().min(3))
            .collect();
        let sites_len = sites.len();
        for (y, x, sideways) in sites_vec {
            self.cursor = (self.cursor + 1) % sites_len;
            let at = CellCoord::new(x, y);
            let center = ground.terrain.cell_center(at);
            let mut local: Vec<_> = ready
                .iter()
                .filter_map(|&(id, p, c)| {
                    let d = p - center;
                    let (across, above) = if sideways { (d.y, d.x) } else { (d.x, d.y) };
                    (across.abs() <= CELL_SIZE * 1.5 && above.abs() <= CELL_SIZE * 0.65)
                        .then_some((id, d.x.abs().max(d.y.abs()), c))
                })
                .collect();
            if local.len() < PER_CELL {
                continue;
            }
            local.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            let cell = local[0].2;
            local.retain(|g| g.2 == cell);
            if local.len() < PER_CELL {
                continue;
            }
            // The reconstructed surface may reach beyond the square.
            // Prioritize every grain it covers, including corner contacts.
            let deposit = CellDeposit {
                coordinate: at,
                cell,
                cell_size: CELL_SIZE,
            };
            let patches = ground
                .geometry
                .surface()
                .preview_single_deposit(ground.terrain, deposit)
                .expect("vacant, supported deposit");
            let overlaps = world.current_polygon_obstacles(
                pose.position,
                pose.angle,
                &patches,
                CollisionGroups::ALL,
                &[id.entity],
            );
            // Invalid geometry reports `(false, empty)` and vetoes the deposit.
            if overlaps.iter().any(|(clear, cs)| !clear && cs.is_empty()) {
                continue;
            }
            let inside = overlaps
                .iter()
                .flat_map(|(_, cs)| cs.iter().map(|c| c.entity))
                .collect::<BTreeSet<_>>();
            if inside.is_empty() || inside.len() > PER_CELL {
                continue;
            }
            local.sort_by_key(|g| !inside.contains(&g.0));
            // A moving grain, a tank, or any other obstacle outside the
            // selected sixteen vetoes this deposit, even on a patch edge.
            // `overlaps` already collected every blocking collider against the
            // same patches, so clearance equals every `inside` entity appearing
            // among the selected sixteen.
            let selected = &local[..PER_CELL];
            if !inside
                .iter()
                .all(|entity| selected.iter().any(|g| g.0 == *entity))
            {
                continue;
            }
            let mut excluded = Vec::with_capacity(PER_CELL + 1);
            excluded.push(id.entity);
            excluded.extend(selected.iter().map(|g| g.0));
            ground
                .terrain
                .deposit_cells(&[deposit])
                .expect("vacant, supported deposit");
            let chunks = ground.geometry.refresh(ground.terrain);
            ground
                .assembly
                .synchronize(world, ground.terrain, ground.geometry)
                .expect("valid deposit");
            self.packets
                .retain(|p| !excluded[1..].contains(&p.grain.id()));
            for id in &excluded[1..] {
                assert!(world.remove_entity(*id));
            }
            self.totals.packed_cells += 1;
            self.deposits.insert((x, y));
            return Some(chunks);
        }
        None
    }
}
