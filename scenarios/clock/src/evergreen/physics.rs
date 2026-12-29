//! Articulation in the Clock arena. Each woody root grips only the moving
//! dirt it touches. No connection goes to a floor or to the world.
use super::*;
use engine_material::{Beam, Connection, WOOD};
use engine_rapier::tree::{self as structure, TreeBody, measure};

fn collider(body: BodyId) -> ColliderId {
    ColliderId::new(body.entity, ColliderRole::PRIMARY, 0)
}
pub(super) fn dynamic(position: Vec2) -> BodySpec {
    BodySpec {
        kind: BodyKind::Dynamic,
        position,
        linear_damping: structure::DRAG,
        angular_damping: structure::DRAG,
        // The tree's island gets Garden Lab's eight solver iterations.
        additional_solver_iterations: 4,
        ..Default::default()
    }
}
impl Branch {
    pub(super) fn collider(&self) -> ColliderSpec {
        ColliderSpec {
            mass_properties: Some(self.shape.mass),
            ..ColliderSpec::cuboid(
                collider(self.body),
                self.shape.width * 0.5,
                self.shape.length * 0.5,
            )
        }
    }
    /// A shoot catches snow on its actual fan. These massless surfaces
    /// belong to the existing wood body, so an off-center hit also twists
    /// that branch. The beam already includes the foliage's own mass.
    fn snow_surfaces(&self, world: &mut PhysicsWorld, enabled: bool) {
        let local = Frame::of(world, self.body);
        let pose = self.frame(world);
        let specs: Vec<_> = self
            .foliage
            .iter()
            .filter(|t| enabled && t.role == Role::Shoot)
            .enumerate()
            .map(|(i, t)| {
                let points = render::spray(self, pose, t)
                    .into_iter()
                    .map(|p| local.local(p))
                    .collect();
                ColliderSpec {
                    density: 0.,
                    friction: 1.0,
                    collision_groups: crate::arena::SNOW_CATCH_COLLISION,
                    solver_groups: crate::events::snow::CATCH,
                    ..ColliderSpec::convex_polygon(
                        ColliderId::new(self.body.entity, FOLIAGE, i as u16),
                        points,
                    )
                }
            })
            .collect();
        assert!(world.replace_colliders(self.body, FOLIAGE, &specs));
    }

    fn beam(&self) -> Beam {
        Beam::new(self.shape.width, self.shape.width, self.shape.length)
    }
}

impl Evergreen {
    /// A broken limb can stay green on its reserves. Check the whole
    /// chain immediately, even before the next six-second plant step.
    pub(super) fn connected<'a>(&'a self, world: &PhysicsWorld, mut branch: &'a Branch) -> bool {
        if !self.loose_wood {
            return true;
        }
        loop {
            if !world.contains_joint(branch.hinge()) {
                return false;
            }
            let Some(parent) = self.wood.get(&branch.parent) else {
                return true;
            };
            branch = parent;
        }
    }

    /// Only a bough still connected to a rooted trunk can carry a home.
    /// The pilot checks this again after each flight and during floods.
    pub(crate) fn boughs<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = ColliderId> + 'a {
        let rooted = self.rooted(world);
        self.wood.values().filter_map(move |branch| {
            (rooted && self.connected(world, branch)).then_some(collider(branch.body))
        })
    }

    pub(super) fn rooted(&self, world: &PhysicsWorld) -> bool {
        self.anchors
            .values()
            .any(|&joint| world.contains_joint(joint))
    }

    pub(crate) fn bears(&self, world: &PhysicsWorld, id: ColliderId) -> bool {
        self.rooted(world)
            && self
                .wood
                .values()
                .find(|b| collider(b.body) == id)
                .is_some_and(|b| self.connected(world, b))
    }

    /// A free end must have parted from its parent and have no hinged
    /// children. Wait for the wood to clear its former neighbours too.
    pub(crate) fn loose_segments<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = BodyId> + 'a {
        self.wood.iter().filter_map(move |(&id, branch)| {
            (self.loose_wood
                && world.piece_of(branch.body.entity) == Some(branch.body.entity.value())
                && !world.contains_joint(branch.hinge())
                && !self
                    .wood
                    .values()
                    .any(|b| b.parent == id && world.contains_joint(b.hinge())))
            .then_some(branch.body)
        })
    }

    /// A crow's full weight will snap an outer bough. Only offer the
    /// upright leader once it has grown a live needle fan at its tip.
    pub(crate) fn treetop(&self, world: &PhysicsWorld) -> Option<Treetop> {
        let leader = self.wood.values().rev().find(|b| {
            b.alive
                && b.shape.rest.0.x == 0.0
                && b.foliage
                    .iter()
                    .any(|t| t.role == Role::Shoot && t.health > 0 && t.cell[0] == 0)
        })?;
        let pose = Frame::of(world, leader.body);
        let up = Vec2::Y.rotate_radians(pose.angle);
        if up.y < 0.98 || !self.connected(world, leader) {
            return None;
        }
        Some(Treetop {
            body: leader.body,
            feet: pose.at + up * (leader.shape.length * 0.5),
        })
    }

    pub(crate) fn catch_snow(&mut self, world: &mut PhysicsWorld, enabled: bool) {
        if self.catches_snow == enabled {
            return;
        }
        self.catches_snow = enabled;
        for b in self.wood.values().filter(|b| !b.foliage.is_empty()) {
            b.snow_surfaces(world, enabled);
        }
    }

    pub(super) fn place(&mut self, world: &mut PhysicsWorld, origin: Vec2) {
        let mass = 1.6 * 4. * HALF.x * HALF.y;
        let dirt = ColliderSpec {
            mass_properties: Some(ColliderMassProperties {
                center: SOIL_CENTER,
                mass,
                inertia: mass * HALF.length_squared() / 3.,
            }),
            friction: 0.8,
            ..ColliderSpec::cuboid(collider(self.ball()), SURFACE.x, SURFACE.y)
        };
        assert!(world.insert_body(
            self.ball(),
            BodySpec {
                kind: BodyKind::Dynamic,
                position: origin + OFFSET - SOIL_CENTER,
                ..Default::default()
            },
            &[dirt]
        ));
        self.sync(world);
    }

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
        self.sync_plate(world, &roots);
        // As in Garden Lab, a shed bough parts where it met the tree.
        // Keep the hinges within the bough, its mass and its motion.
        // A withered fragment has already lost its hinge at the break.
        for (&id, b) in &mut self.wood {
            let tissue = by_id.get(&id);
            b.alive = tissue.is_some_and(|t| t.health > 0);
            if tissue.is_none()
                && by_id.contains_key(&b.parent)
                && world.remove_connection(b.hinge())
            {
                self.loose_wood = true;
            }
        }
        for t in o.tissues.iter().filter(|t| t.role == Role::Wood) {
            // A detached branch has no parent edge at the break. Its
            // resting shape remains the one it had before separation.
            let Some(&parent) = parents.get(&t.id) else {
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
                let changed = b.shape != shape || b.foliage != foliage;
                b.foliage = foliage;
                if b.shape != shape {
                    b.shape = shape;
                    assert!(world.replace_colliders(
                        b.body,
                        ColliderRole::PRIMARY,
                        &[b.collider()]
                    ));
                    world.refresh_mass_properties(b.body);
                    if world.contains_joint(b.hinge()) {
                        world
                            .reshape_connection(b.hinge(), b.beam())
                            .expect("wood only thickens");
                    }
                }
                if changed && self.catches_snow {
                    b.snow_surfaces(world, true);
                }
                continue;
            }
            assert!(self.wood.len() + self.fallen < MAX_WOOD);
            let b = Branch {
                body: self.body(2 + self.wood.len() + self.fallen),
                parent: parent.id,
                shape,
                foliage,
                alive: t.health > 0,
            };
            let (holder, frame) = self
                .wood
                .get(&parent.id)
                .map(|p| (p.body, p.frame(world)))
                .unwrap_or_else(|| (self.plate(), Frame::of(world, self.plate())));
            let center = frame.point(shape.rest.0);
            assert!(world.insert_body(
                b.body,
                BodySpec {
                    angle: shape.rest.1 + frame.angle,
                    angular_velocity: world.motion(holder).unwrap().angular_velocity,
                    linear_velocity: world.velocity_at_point(holder, center).unwrap(),
                    ..dynamic(center)
                },
                &[b.collider()]
            ));
            // The boxes overlap at their hinges. Once a broken branch
            // has cleared this piece it can land on the rest of the tree.
            world.join_piece(b.body.entity, self.plate().entity.value());
            if holder == self.plate() {
                world.pass_through(b.body.entity, self.ball().entity);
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
                        connection: Connection::new(WOOD, b.beam()).unwrap(),
                        bends: true,
                    },
                )
                .expect("fresh wood hinge");
            if self.catches_snow && !b.foliage.is_empty() {
                b.snow_surfaces(world, true);
            }
            self.wood.insert(t.id, b);
            if t.organism == self.imported.organism {
                self.recovery.new_wood(t, parent.id);
            }
        }
        self.recovery
            .observe(&o.tissues, &parents, self.imported.organism);
    }

    fn sync_plate(&mut self, world: &mut PhysicsWorld, roots: &[(&Tissue, Option<&Tissue>)]) {
        if roots.is_empty() {
            return;
        }
        let changed = self.roots.len() != roots.len()
            || roots
                .iter()
                .zip(&self.roots)
                .any(|((t, _), old)| (t.id, t.size) != (old.id, old.size));
        if changed {
            let plate = ColliderSpec {
                mass_properties: Some(structure::root_mass(cell, Vec2::ZERO, roots)),
                sensor: true,
                collision_groups: CollisionGroups::NONE,
                ..ColliderSpec::cuboid(collider(self.plate()), 0.25, 0.25)
            };
            if self.roots.is_empty() {
                let origin = self.soil(world).point(-OFFSET);
                assert!(world.insert_body(self.plate(), dynamic(origin), &[plate]));
            } else {
                assert!(world.replace_colliders(self.plate(), ColliderRole::PRIMARY, &[plate]));
                world.refresh_mass_properties(self.plate());
            }
        }
        self.root_links = roots
            .iter()
            .filter_map(|(t, p)| Some((cell((*p)?.cell), cell(t.cell))))
            .collect();
        self.roots = roots.iter().map(|(t, _)| (*t).clone()).collect();
        self.pulled
            .retain(|id| self.roots.iter().any(|t| t.id == *id));
        self.anchors.retain(|id, joint| {
            if self.roots.iter().any(|t| t.id == *id) {
                return true;
            }
            world.remove_connection(*joint);
            false
        });
        let plate = Frame::of(world, self.plate());
        let ball = self.soil(world);
        for &(t, parent) in roots {
            let at = plate.point(cell(t.cell));
            if self.anchors.contains_key(&t.id)
                || self.pulled.contains(&t.id)
                || !inside(ball.local(at))
            {
                continue;
            }
            let joint = (1..=MAX_ROOTS as u32)
                .map(|i| JointId::new(self.plate().entity, JointRole::new(i)))
                .find(|j| !world.contains_joint(*j))
                .unwrap();
            let axis = parent
                .map_or(-Vec2::Y, |p| cell(t.cell) - cell(p.cell))
                .rotate_radians(plate.angle);
            world
                .insert_anchor(
                    joint,
                    AnchorSpec {
                        support: self.ball(),
                        body: self.plate(),
                        at,
                        axis,
                        connection: structure::root_grip(t.size),
                    },
                )
                .expect("root inside dirt");
            self.anchors.insert(t.id, joint);
        }
    }

    fn wood_bodies(&self) -> impl Iterator<Item = BodyId> + '_ {
        self.wood
            .values()
            .map(|b| b.body)
            .chain(self.offcuts.iter().map(|p| p.body))
    }

    /// One immersion sample per solid. The root plate has no displaced
    /// volume of its own. Like the visiting duck this reads the event's
    /// completed pools and leaves the water simulation to their owner.
    pub(crate) fn water(
        &mut self,
        world: &mut PhysicsWorld,
        water: Option<&engine_water::WaterWorld>,
    ) {
        use engine_rapier::buoyancy::{BuoyancyConfig, BuoyantBody};
        self.wet = 0;
        let Some(water) = water else { return };
        let mut wet = 0;
        for body in std::iter::once(self.ball()).chain(self.wood_bodies()) {
            let report = BuoyantBody::apply_box_forces(
                world,
                body,
                water,
                BuoyancyConfig::default(),
                f64::from(crate::events::duck::DT),
            );
            if report.is_some_and(|r| r.submerged_area > 0.) {
                wet += 1;
            }
        }
        self.wet = wet;
    }

    pub(crate) fn remove(&self, world: &mut PhysicsWorld) {
        for body in self.wood_bodies() {
            world.remove_entity(body.entity);
        }
        world.remove_entity(self.plate().entity);
        world.remove_entity(self.ball().entity);
    }

    pub(crate) fn observe(&mut self, world: &mut PhysicsWorld, layout: Layout) -> bool {
        if self.wet != 0 {
            world.clear_body_forces(self.ball());
            for body in self.wood_bodies() {
                world.clear_body_forces(body);
            }
        }
        for joint in world.severed_connections().to_vec() {
            self.separate(world, joint);
        }
        let below = layout.debris_cutoff();
        if self.loose_wood {
            self.settle_fragments(world, below);
        }
        self.offcuts.retain(|piece| {
            let Some((_, max)) = world.body_solid_bounds(piece.body) else {
                return false;
            };
            if max.y < below {
                world.remove_entity(piece.body.entity);
                return false;
            }
            true
        });
        // Retire this tree only when the entire assembly has left the room.
        self.soil(world).at.y + HALF.length() < below
            && Frame::of(world, self.plate()).at.y + 7. < below
            && self.offcuts.is_empty()
            && self.wood.values().all(|b| {
                world
                    .body_solid_bounds(b.body)
                    .is_some_and(|(_, max)| max.y < below)
            })
    }

    /// A branch and all its still-hinged children move as one piece.
    /// Wait until its boxes clear their old neighbours before turning
    /// contacts on. A piece entirely below the room can retire as a unit.
    fn settle_fragments(&mut self, world: &mut PhysicsWorld, below: f32) {
        let mut pieces = BTreeMap::new();
        for (&id, b) in &self.wood {
            let piece = if world.contains_joint(b.hinge()) {
                pieces.get(&b.parent).copied().unwrap_or(0)
            } else {
                id
            };
            pieces.insert(id, piece);
        }

        let boxes: Vec<_> = self
            .wood
            .iter()
            .map(|(id, b)| {
                let (min, max) = world.body_solid_bounds(b.body).expect("wood box");
                (pieces[id], b.body.entity, min, max)
            })
            .collect();
        let mut held = BTreeSet::new();
        let mut touching = BTreeSet::new();
        for &(piece, entity, min, max) in &boxes {
            if piece == 0 {
                continue;
            }
            if max.y >= below {
                held.insert(piece);
            }
            let next = self.wood[&piece].body.entity.value();
            let old = world.piece_of(entity);
            if old == Some(next) {
                continue;
            }
            if boxes.iter().any(|&(p, e, lo, hi)| {
                p != piece
                    && min.x < hi.x
                    && max.x > lo.x
                    && min.y < hi.y
                    && max.y > lo.y
                    && world.piece_of(e) == old
            }) {
                touching.insert(piece);
            }
        }
        for &(piece, entity, _, _) in &boxes {
            if piece != 0 && !touching.contains(&piece) {
                world.join_piece(entity, self.wood[&piece].body.entity.value());
            }
        }
        self.loose_wood = !held.is_empty();
        let mut lost = BTreeSet::new();
        self.wood.retain(|id, b| {
            let piece = pieces[id];
            if piece == 0 || held.contains(&piece) {
                return true;
            }
            lost.insert(*id);
            lost.extend(b.foliage.iter().map(|t| t.id));
            world.remove_entity(b.body.entity);
            self.fallen += 1;
            false
        });
        if !lost.is_empty() {
            let gone = self
                .plants
                .observe()
                .tissues
                .into_iter()
                .filter(|t| lost.contains(&t.id))
                .map(|t| t.id)
                .collect::<Vec<_>>();
            self.plants.remove_many(&gone).unwrap();
        }
    }

    pub(super) fn separate(&mut self, world: &mut PhysicsWorld, joint: JointId) {
        if let Some((&id, _)) = self.anchors.iter().find(|(_, j)| **j == joint) {
            world.remove_connection(joint);
            self.anchors.remove(&id);
            self.pulled.insert(id);
            if self.anchors.is_empty() {
                // An uprooted tree dies where it lies, as in the tree bed.
                let o = self.plants.observe();
                for t in self.tree.own(&o) {
                    self.plants.damage(t.id, 100).unwrap();
                }
                self.sync(world);
            }
        } else if let Some((&id, b)) = self.wood.iter().find(|(_, b)| b.hinge() == joint) {
            world.remove_connection(joint);
            self.breaks += 1;
            self.loose_wood = true;
            let o = self.plants.observe();
            if o.connections.contains(&(b.parent, id)) {
                self.plants
                    .detach(b.parent, id)
                    .expect("a fragment for each hinge");
            }
        } else if joint.role == JointRole::new(2)
            && self
                .offcuts
                .iter()
                .any(|wood| wood.body.entity == joint.entity)
        {
            // Clear severed house/mill pegs so a free board or cutting block
            // can take a fresh peg later instead of staying permanently poisoned.
            world.remove_connection(joint);
        }
    }

    pub(super) fn mechanics(&self, world: &PhysicsWorld, o: &Observation) -> tree::Mechanics {
        let mut mechanics = tree::Mechanics::default();
        let wood: Vec<_> = self
            .tree
            .own(o)
            .filter_map(|t| self.wood.get(&t.id).map(|b| (t.id, b.body, b.hinge())))
            .collect();
        let anchors: Vec<_> = self.anchors.iter().map(|(&t, &j)| (t, j)).collect();
        measure(
            world,
            &TreeBody {
                organism: self.imported.organism,
                roots: self.plate(),
                foot: Vec2::ZERO,
                up: Vec2::Y,
                cell: 1.,
                wood: &wood,
                anchors: &anchors,
                carried: &[],
                lost: self.pulled.len() as u16,
            },
            &mut mechanics,
        );
        mechanics
    }
}
pub(super) fn inside(local: Vec2) -> bool {
    local.x.abs() <= HALF.x && local.y.abs() <= HALF.y
}
