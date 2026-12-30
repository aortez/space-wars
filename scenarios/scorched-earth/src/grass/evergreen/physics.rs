//! A root plate carries the roots' mass. Its only support is the finite
//! grip of those roots on the hill. Each wood segment owns its own hinge.
use super::*;
use engine_material::{Beam, Connection, WOOD};
use engine_rapier::world::{AnchorSpec, ConnectionSpec};

fn dynamic(position: Vec2) -> BodySpec {
    BodySpec {
        kind: BodyKind::Dynamic,
        position,
        linear_damping: structure::DRAG,
        angular_damping: structure::DRAG,
        ..Default::default()
    }
}

pub(super) fn collider(body: BodyId) -> ColliderId {
    ColliderId::new(body.entity, ColliderRole::PRIMARY, 0)
}

impl Branch {
    pub(super) fn hinge(&self) -> JointId {
        JointId::new(self.body.entity, JointRole::new(1))
    }

    fn collider(&self) -> ColliderSpec {
        ColliderSpec {
            mass_properties: Some(self.shape.mass),
            ..ColliderSpec::cuboid(
                collider(self.body),
                self.shape.width * 0.5,
                self.shape.length * 0.5,
            )
        }
    }

    fn beam(&self) -> Beam {
        Beam::new(self.shape.width, self.shape.width, self.shape.length)
    }

    fn frame(&self, world: &PhysicsWorld) -> Frame {
        let m = Frame::of(world, self.body);
        let angle = m.angle - self.shape.rest.1;
        Frame {
            at: m.at - self.shape.rest.0.rotate_radians(angle),
            angle,
        }
    }

    pub(crate) fn tip(&self, world: &PhysicsWorld, tissue: &Tissue) -> Vec2 {
        self.frame(world).point(cell(tissue.cell))
    }
}

impl Grove {
    pub(in crate::grass) fn sync(&mut self, world: &mut PhysicsWorld) {
        for tree in &mut self.trees {
            tree.sync(world);
        }
    }

    pub(crate) fn after_step(&mut self, world: &mut PhysicsWorld) {
        for b in self.trees.iter_mut().flat_map(|p| p.wood.values_mut()) {
            if let Some(hinge) = world.connection(b.hinge()) {
                b.material = *hinge.connection.region();
            }
        }
        for joint in world.severed_connections().to_vec() {
            for tree in &mut self.trees {
                tree.separate(world, joint);
            }
        }
        for tree in &self.trees {
            if tree.breaks > 0 {
                tree.free_clear_pieces(world);
            }
        }
    }
}

impl Pine {
    pub(super) fn sync(&mut self, world: &mut PhysicsWorld) {
        let o = self.plants.observe();
        let by_id: BTreeMap<_, _> = o.tissues.iter().map(|t| (t.id, t)).collect();
        let parents: BTreeMap<_, _> = o.connections.iter().map(|&(p, c)| (c, by_id[&p])).collect();
        let roots: Vec<_> = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Root)
            .map(|t| (t, parents.get(&t.id).copied()))
            .collect();
        self.sync_roots(world, &roots);
        // Wood outlives its tissue. Shedding frees the bough at its base
        // only. Keep its internal joints, geometry, mass and velocity.
        for (&id, b) in &mut self.wood {
            b.alive = by_id.get(&id).is_some_and(|t| t.health > 0);
            if !by_id.contains_key(&id)
                && by_id.contains_key(&b.parent)
                && world.remove_connection(b.hinge())
            {
                world.end_pass_through(b.body.entity);
                self.breaks += 1;
            }
        }
        for t in o.tissues.iter().filter(|t| t.role == Role::Wood) {
            // A detached branch still has its original geometry even
            // though it no longer shares stores with its former parent.
            let Some(&parent) = parents
                .get(&t.id)
                .or_else(|| self.wood.get(&t.id).and_then(|b| by_id.get(&b.parent)))
            else {
                continue;
            };
            let on: Vec<_> = o
                .tissues
                .iter()
                .filter(|c| {
                    matches!(c.role, Role::Shoot | Role::Cone)
                        && parents.get(&c.id).is_some_and(|p| p.id == t.id)
                })
                .collect();
            let shape = structure::wood_shape(cell, t, parent, &on);
            let foliage = on.into_iter().cloned().collect();
            if let Some(b) = self.wood.get_mut(&t.id) {
                b.foliage = foliage;
                if shape != b.shape {
                    b.shape = shape;
                    assert!(world.replace_colliders(
                        b.body,
                        ColliderRole::PRIMARY,
                        &[b.collider()]
                    ));
                    world.refresh_mass_properties(b.body);
                    b.bind(world);
                    if world.contains_joint(b.hinge()) {
                        world
                            .reshape_connection(b.hinge(), b.beam())
                            .expect("existing wood thickens");
                        b.material = *world.connection(b.hinge()).unwrap().connection.region();
                    }
                }
                continue;
            }
            assert!(self.wood.len() < MAX_WOOD);
            let entity = PhysicsId::new(self.plate.entity.value() + 1 + self.wood.len() as u64);
            let beam = Beam::new(shape.width, shape.width, shape.length);
            let connection = Connection::new(WOOD, beam).unwrap();
            let mut b = Branch {
                source: None,
                material: *connection.region(),
                body: BodyId::new(entity, BodyRole::PRIMARY),
                parent: parent.id,
                shape,
                foliage,
                alive: t.health > 0,
            };
            let (holder, frame) = self
                .wood
                .get(&parent.id)
                .map(|p| (p.body, p.frame(world)))
                .unwrap_or_else(|| (self.plate, Frame::of(world, self.plate)));
            let center = frame.point(shape.rest.0);
            assert!(world.insert_body(
                b.body,
                BodySpec {
                    angle: frame.angle + shape.rest.1,
                    linear_velocity: world.velocity_at_point(holder, center).unwrap(),
                    angular_velocity: world.motion(holder).unwrap().angular_velocity,
                    ..dynamic(center)
                },
                &[b.collider()]
            ));
            b.bind(world);
            world.join_piece(entity, self.plate.entity.value());
            if holder == self.plate {
                // The foot starts within the top layer of the dirt.
                if let Some(s) = self.trace.0.iter().find(|s| s.tissue == parent.id) {
                    world.pass_through(entity, s.body);
                }
            }
            let root = frame.point(cell(parent.cell));
            world
                .insert_connection(
                    b.hinge(),
                    ConnectionSpec {
                        root_body: holder,
                        body: b.body,
                        root,
                        axis: frame.point(cell(t.cell)) - root,
                        connection,
                        bends: true,
                    },
                )
                .expect("fresh tree hinge");
            self.wood.insert(t.id, b);
        }
        self.balance = self
            .mechanics(world, &o)
            .balance
            .get(&self.imported.organism)
            .copied()
            .unwrap_or_default();
    }

    fn sync_roots(&mut self, world: &mut PhysicsWorld, roots: &[(&Tissue, Option<&Tissue>)]) {
        if !self
            .roots
            .iter()
            .map(|r| (r.id, r.size))
            .eq(roots.iter().map(|(r, _)| (r.id, r.size)))
        {
            let plate = ColliderSpec {
                mass_properties: Some(structure::root_mass(cell, Vec2::ZERO, roots)),
                sensor: true,
                collision_groups: CollisionGroups::NONE,
                ..ColliderSpec::cuboid(collider(self.plate), 0.25, 0.25)
            };
            if !world.contains_body(self.plate) {
                assert!(world.insert_body(self.plate, dynamic(self.origin), &[plate]));
            } else {
                assert!(world.replace_colliders(self.plate, ColliderRole::PRIMARY, &[plate]));
                world.refresh_mass_properties(self.plate);
            }
        }
        self.roots = roots.iter().map(|(t, _)| (*t).clone()).collect();
        self.root_links = roots
            .iter()
            .filter_map(|(t, parent)| Some(((*parent)?.id, t.id)))
            .collect();
        self.pulled
            .retain(|id| self.roots.iter().any(|t| t.id == *id));
        self.trace
            .0
            .retain(|s| self.roots.iter().any(|t| t.id == s.tissue));
        self.anchors.retain(|id, j| {
            let keep = self.roots.iter().any(|t| t.id == *id);
            if !keep {
                world.remove_connection(*j);
            }
            keep
        });
        let pose = Frame::of(world, self.plate);
        for &(t, parent) in roots {
            if self.anchors.contains_key(&t.id) || self.pulled.contains(&t.id) {
                continue;
            }
            // Only new, dirt-checked growth gets a fresh grip.
            let s = self
                .trace
                .0
                .iter()
                .find(|s| s.tissue == t.id)
                .expect("new grip");
            let joint = (1..=MAX_ROOTS as u32)
                .map(|i| JointId::new(self.plate.entity, JointRole::new(i)))
                .find(|j| !world.contains_joint(*j))
                .expect("one slot per root");
            world
                .insert_anchor(
                    joint,
                    AnchorSpec {
                        support: BodyId::new(s.body, BodyRole::PRIMARY),
                        body: self.plate,
                        at: pose.point(cell(t.cell)),
                        axis: parent
                            .map_or(-Vec2::Y, |p| cell(t.cell) - cell(p.cell))
                            .rotate_radians(pose.angle),
                        connection: structure::root_grip(t.size),
                    },
                )
                .expect("root on hill");
            self.anchors.insert(t.id, joint);
        }
    }

    pub(super) fn separate(&mut self, world: &mut PhysicsWorld, joint: JointId) {
        if let Some((&id, _)) = self.anchors.iter().find(|(_, j)| **j == joint) {
            world.remove_connection(joint);
            self.anchors.remove(&id);
            self.trace.0.retain(|s| s.tissue != id);
            self.foot_contact(world, id, None);
            self.pulled.insert(id);
            if self.anchors.is_empty() {
                // An uprooted foot must collide with the hill like any
                // other falling segment.
                for branch in self.wood.values() {
                    world.end_pass_through(branch.body.entity);
                }
                let lost: Vec<_> = self
                    .tree
                    .own(&self.plants.observe())
                    .map(|t| t.id)
                    .collect();
                self.plants.damage_many(&lost, 100).unwrap();
                self.sync(world);
            }
        } else if let Some((&id, b)) = self.wood.iter().find(|(_, b)| b.hinge() == joint)
            && world.remove_connection(joint)
        {
            world.end_pass_through(b.body.entity);
            self.breaks += 1;
            if self.plants.observe().connections.contains(&(b.parent, id)) {
                self.plants
                    .detach(b.parent, id)
                    .expect("a reserved fragment for each hinge");
            }
        }
    }

    // Neighbouring boxes overlap at their hinge. Let a broken piece clear
    // the old joint before enabling contacts against its former neighbours.
    fn free_clear_pieces(&self, world: &mut PhysicsWorld) {
        let mut pieces = BTreeMap::new();
        let mut boxes = Vec::new();
        for (&id, b) in &self.wood {
            let piece = if world.contains_joint(b.hinge()) {
                *pieces.get(&b.parent).unwrap_or(&self.plate.entity.value())
            } else {
                b.body.entity.value()
            };
            pieces.insert(id, piece);
            let (min, max) = world.body_solid_bounds(b.body).unwrap();
            boxes.push((piece, b.body.entity, min, max));
        }
        let mut waiting = BTreeSet::new();
        for &(piece, entity, min, max) in &boxes {
            let old = world.piece_of(entity);
            if old != Some(piece)
                && boxes.iter().any(|&(p, e, lo, hi)| {
                    piece != p
                        && world.piece_of(e) == old
                        && min.x < hi.x
                        && max.x > lo.x
                        && min.y < hi.y
                        && max.y > lo.y
                })
            {
                waiting.insert(piece);
            }
        }
        for (piece, entity, _, _) in boxes {
            if !waiting.contains(&piece) {
                world.join_piece(entity, piece);
            }
        }
    }

    pub(super) fn mechanics(
        &self,
        world: &PhysicsWorld,
        o: &plants::Observation,
    ) -> tree::Mechanics {
        let mut result = tree::Mechanics::default();
        let wood: Vec<_> = self
            .tree
            .own(o)
            .filter_map(|t| self.wood.get(&t.id).map(|b| (t.id, b.body, b.hinge())))
            .collect();
        let anchors: Vec<_> = self.anchors.iter().map(|(&t, &j)| (t, j)).collect();
        structure::measure(
            world,
            &structure::TreeBody {
                organism: self.imported.organism,
                roots: self.plate,
                foot: Vec2::ZERO,
                up: Vec2::Y,
                cell: 1.,
                wood: &wood,
                anchors: &anchors,
                carried: &[],
                lost: self.pulled.len() as u16,
            },
            &mut result,
        );
        result
    }
}
