//! The original tissue and everything growing on it stay on the tip.
//! A bare piece belongs to the grove even after the visitor leaves.
use super::*;
use engine_rapier::spaceling::joinery::PlankCut;
use std::f32::consts::FRAC_PI_2;

/// A hinged outer `Evergreen` branch segment that can be pruned cleanly at its
/// base hinge (`Evergreen::prune_branch`) to yield a `75.0 kg` fuel block once
/// it settles free into `loose_segments`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PrunableBranch {
    pub(crate) body: BodyId,
    pub(crate) parent: BodyId,
    /// True while still connected to the rooted living crown; false when on a
    /// detached multi-segment fallen bough lying on `ARENA_FLOOR`.
    pub(crate) standing: bool,
    /// True when `Crosscut::Half` yields the target fuel block (`0.50 x 0.50 m` square).
    pub(crate) square_half: bool,
    /// World position of the base hinge where the handsaw cuts.
    pub(crate) hinge_pos: Vec2,
    /// World center of the branch segment.
    pub(crate) position: Vec2,
    /// World top surface of the parent bough directly supporting a perch.
    pub(crate) parent_top: Vec2,
    /// Top Y of this branch segment (for clearing its upper face during entry).
    pub(crate) branch_top_y: f32,
}

#[derive(Clone, Copy)]
pub(crate) enum Cut {
    Log(Crosscut),
    Cleat(BodyId),
    Riser { plank: BodyId, cleat: BodyId },
}

impl Cut {
    pub(crate) fn at(self) -> Crosscut {
        match self {
            Self::Log(at) => at,
            Self::Cleat(_) => Crosscut::Quarter,
            Self::Riser { .. } => Crosscut::Half,
        }
    }
}

impl Evergreen {
    pub(crate) fn offcuts(&self) -> &[LooseWood] {
        &self.offcuts
    }

    /// Drop any offcuts whose rigid bodies were consumed from `world` (for
    /// example, pressed into live rocket propellant by `FuelPress`).
    pub(crate) fn prune_missing_offcuts(&mut self, world: &PhysicsWorld) {
        self.offcuts.retain(|piece| world.contains_body(piece.body));
    }

    /// Update a tracked offcut's rendered half-extents after a real resaw pass
    /// trims a `PlankCut::Floor` board off an unclamped workshop stub block.
    pub(crate) fn shrink_offcut(&mut self, body: BodyId, new_half: Vec2) -> bool {
        let Some(piece) = self.offcuts.iter_mut().find(|p| p.body == body) else {
            return false;
        };
        piece.half = new_half;
        true
    }

    /// A loose tip keeps its original cuboid, foliage and mass. It can
    /// serve as the foot of a wall without a second cut or a new body.
    pub(crate) fn loose_tip(&self, world: &PhysicsWorld, body: BodyId) -> Option<LooseWood> {
        if self.catches_snow || !self.loose_segments(world).any(|b| b == body) {
            return None;
        }
        let shape = &self.wood.values().find(|b| b.body == body)?.shape;
        Some(LooseWood {
            body,
            half: Vec2::new(shape.width, shape.length) * 0.5,
            rounded: false,
        })
    }

    fn spare(&self, start: usize) -> BodyId {
        let slot = EVERGREEN.start + (start + self.slot) as u64;
        BodyId::new(PhysicsId::new(slot), BodyRole::PRIMARY)
    }

    fn next_deck(&self, world: &PhysicsWorld, wood: BodyId, cut: PlankCut) -> Option<BodyId> {
        // A second pass spends the remainder of the same block. Keep
        // the first board's identity for the cleat and riser on its log.
        let slot = if cut == PlankCut::Floor
            && wood == self.spare(DECK_START)
            && !world.contains_entity(self.spare(THIRD_DECK).entity)
        {
            SECOND_DECK
        } else if cut == PlankCut::Floor && wood == self.spare(SECOND_DECK) {
            THIRD_DECK
        } else if [SECOND_DECK, THIRD_DECK]
            .into_iter()
            .all(|i| !world.contains_entity(self.spare(i).entity))
        {
            DECK_START
        } else {
            return None;
        };
        let deck = self.spare(slot);
        (!world.contains_entity(deck.entity) && self.offcuts.iter().any(|p| p.body == wood))
            .then_some(deck)
    }

    pub(crate) fn can_saw(&self, world: &PhysicsWorld, wood: BodyId) -> bool {
        self.next_deck(world, wood, PlankCut::Tread).is_some()
    }

    pub(crate) fn can_saw_floor(&self, world: &PhysicsWorld, wood: BodyId) -> bool {
        self.next_deck(world, wood, PlankCut::Floor).is_some()
    }

    pub(crate) fn saw_plank(
        &mut self,
        world: &mut PhysicsWorld,
        pilot: &engine_rapier::spaceling::SpacelingAssembly,
        stand: &mut engine_rapier::spaceling::joinery::TestStand,
        jet: &engine_rapier::thruster::Thruster,
        facing: f32,
        product: PlankCut,
    ) -> Option<LooseWood> {
        let deck = self.next_deck(world, stand.timber.body, product)?;
        let first_cut = deck == self.spare(DECK_START);
        let wood = self
            .offcuts
            .iter_mut()
            .find(|p| p.body == stand.timber.body)?;
        let plank = stand.saw_plank(pilot, world, jet, facing, product, deck)?;
        if first_cut {
            self.plank_stock = Some((plank.body, 2. * wood.half.x));
        }
        *wood = plank;
        self.offcuts.push(stand.timber);
        Some(plank)
    }

    fn cut(
        &self,
        world: &PhysicsWorld,
        body: BodyId,
        cut: Cut,
    ) -> Option<(u64, LooseWood, WoodShape, WoodShape)> {
        if self.catches_snow || !self.loose_segments(world).any(|id| id == body) {
            return None;
        }
        let (&id, branch) = self.wood.iter().find(|(_, b)| b.body == body)?;
        let index = body.entity.value() - root_body(self.slot) - 2;
        let start = EVERGREEN.start + (MAX_TREES * BODIES_PER_TREE + self.slot * MAX_WOOD) as u64;
        let first = BodyId::new(PhysicsId::new(start + index), BodyRole::PRIMARY);
        let length = branch.shape.length;
        let piece = match cut {
            // Ordinary jobs may only take an end from a full segment.
            Cut::Log(at) if length >= 1. && length * (1. - at.fraction()) < 1. => first,
            Cut::Cleat(step) if step == first && world.contains_body(step) => {
                // An ordinary step leaves three quarters. A workshop
                // plank came from a half log, sawn along either axis.
                // After a second cut the tip no longer matches either.
                let end = self.offcuts.iter().find(|p| p.body == step)?;
                let expected = match self.plank_stock {
                    Some((board, half)) if board == step => half,
                    _ => 3. * (2. * end.half.x),
                };
                if (length - expected).abs() > 1e-5 {
                    return None;
                }
                self.spare(CLEAT_START)
            }
            Cut::Riser { plank: step, cleat } if step == first && world.contains_body(step) => {
                // Only the tip of this plank's log, after its cleat.
                // Cutting it in half spends the stock even if the loose
                // riser is later lost and its body slot becomes free.
                let (plank, half) = self.plank_stock?;
                let remaining = half * (1. - Cut::Cleat(step).at().fraction());
                if cleat != self.spare(CLEAT_START) {
                    return None;
                }
                if plank != step || (length - remaining).abs() > 1e-5 || !world.contains_body(cleat)
                {
                    return None;
                }
                self.spare(RISER_START)
            }
            _ => return None,
        };
        if world.contains_entity(piece.entity) {
            return None;
        }
        let (base, tip) = branch.shape.crosscut(cut.at());
        let wood = LooseWood {
            body: piece,
            half: Vec2::new(base.length, base.width) * 0.5,
            rounded: false,
        };
        Some((id, wood, base, tip))
    }

    pub(crate) fn offcut(&self, world: &PhysicsWorld, body: BodyId, cut: Cut) -> Option<WoodShape> {
        self.cut(world, body, cut).map(|(_, _, base, _)| base)
    }

    pub(crate) fn split_log(
        &mut self,
        world: &mut PhysicsWorld,
        body: BodyId,
        cut: Cut,
    ) -> Option<LooseWood> {
        let (id, piece, base, tip) = self.cut(world, body, cut)?;
        let motion = world.motion(body)?;
        let axis = Vec2::Y.rotate_radians(motion.angle);
        let origin = motion.position + axis * (base.length * 0.5);
        // Sample both new centers of mass before editing either shape.
        // The tip can be quite lopsided with all its foliage attached.
        let velocity =
            world.velocity_at_point(body, origin + tip.mass.center.rotate_radians(motion.angle))?;
        let position = motion.position - axis * (tip.length * 0.5);
        let spec = BodySpec {
            angle: motion.angle + FRAC_PI_2,
            angular_velocity: motion.angular_velocity,
            linear_velocity: world.velocity_at_point(body, position)?,
            ccd_enabled: true,
            ..physics::dynamic(position)
        };
        if !piece.insert(world, spec) {
            return None;
        }
        let branch = self.wood.get_mut(&id).unwrap();
        branch.shape = tip;
        assert!(world.replace_colliders(body, ColliderRole::PRIMARY, &[branch.collider()]));
        assert!(world.refresh_mass_properties(body));
        assert!(world.set_pose(body, origin, motion.angle, true));
        assert!(world.set_velocity(body, velocity, motion.angular_velocity, true));
        self.offcuts.push(piece);
        Some(piece)
    }

    /// List outer leaf-tip `Evergreen` branches (zero hinged children, never
    /// trunk/leader, no house pegs) whose base hinge can be pruned to free a
    /// segment that `split_log` will cut into a `[min_mass, max_mass]` fuel
    /// block. Includes both detached multi-segment boughs on `ARENA_FLOOR` and
    /// established standing crown outer tips with clear headroom & drop column.
    pub(crate) fn prunable_branches(
        &self,
        world: &PhysicsWorld,
        min_mass: f32,
        max_mass: f32,
    ) -> Vec<PrunableBranch> {
        if self.catches_snow {
            return Vec::new();
        }
        let rooted = self.rooted(world);
        let connected_wood = if rooted {
            self.wood
                .values()
                .filter(|b| self.connected(world, b))
                .count()
        } else {
            0
        };
        let mut out = Vec::new();
        for (&id, branch) in &self.wood {
            // Never cut trunk segments or treetop leaders; only cut side boughs.
            if branch.shape.rest.0.x.abs() <= 0.1 || !world.contains_joint(branch.hinge()) {
                continue;
            }
            let Some(parent) = self.wood.get(&branch.parent) else {
                continue;
            };
            // Leaf tip only: must have no hinged children.
            if self
                .wood
                .values()
                .any(|child| child.parent == id && world.contains_joint(child.hinge()))
            {
                continue;
            }
            // Never prune a branch carrying a house/loft peg or extra joint.
            if !world.joints_on(branch.body).all(|j| j == branch.hinge()) {
                continue;
            }
            // Verify this branch segment will cleanly crosscut into a valid
            // `[min_mass, max_mass]` fuel block once detached into `loose_segments`.
            let index = branch.body.entity.value() - root_body(self.slot) - 2;
            let start =
                EVERGREEN.start + (MAX_TREES * BODIES_PER_TREE + self.slot * MAX_WOOD) as u64;
            let first = BodyId::new(PhysicsId::new(start + index), BodyRole::PRIMARY);
            if world.contains_entity(first.entity) || branch.shape.length < 1.0 {
                continue;
            }
            let cut_choice = [Crosscut::Half, Crosscut::Quarter]
                .into_iter()
                .find(|&choice| {
                    branch.shape.length * (1.0 - choice.fraction()) < 1.0 && {
                        let (base, _) = branch.shape.crosscut(choice);
                        (min_mass..=max_mass).contains(&base.mass.mass)
                            && base.length <= 0.75
                            && base.width <= 0.75
                    }
                });
            let Some(cut_choice) = cut_choice else {
                continue;
            };

            let standing = rooted && self.connected(world, branch);
            if standing && connected_wood < 12 {
                continue;
            }
            let (Some(pose), Some(parent_pose)) =
                (world.motion(branch.body), world.motion(parent.body))
            else {
                continue;
            };
            if pose.linear_velocity.length() > 0.35 || pose.angular_velocity.abs() > 0.45 {
                continue;
            }
            let parent_col = ColliderId::new(parent.body.entity, ColliderRole::PRIMARY, 0);
            let Some((parent_top, false)) =
                world.nearest_boundary_point(parent_col, parent_pose.position + Vec2::Y)
            else {
                continue;
            };
            let branch_col = ColliderId::new(branch.body.entity, ColliderRole::PRIMARY, 0);
            let branch_top_y = world
                .nearest_boundary_point(branch_col, pose.position + Vec2::Y)
                .map_or(pose.position.y + branch.shape.width * 0.5, |(p, _)| p.y);
            if standing {
                // Parent bough must be reasonably horizontal and have headroom
                // above it (`>= 1.10 m`) so the pilot can perch cleanly.
                let parent_axis = Vec2::Y.rotate_radians(parent_pose.angle);
                if parent_axis.y.abs() > 0.40 {
                    continue;
                }
                let blocked_headroom = self.wood.values().any(|other| {
                    other.body != parent.body
                        && other.body != branch.body
                        && world.body_solid_bounds(other.body).is_some_and(|(lo, hi)| {
                            hi.x > parent_top.x - 0.42
                                && lo.x < parent_top.x + 0.42
                                && lo.y > parent_top.y
                                && lo.y < parent_top.y + 1.10
                        })
                });
                if blocked_headroom {
                    continue;
                }
                // Drop column below `branch` must be clear of lower boughs so
                // the pruned tip falls all the way down to `ARENA_FLOOR`.
                let blocked_drop = self.wood.values().any(|other| {
                    other.body != branch.body
                        && other.body != parent.body
                        && world.body_solid_bounds(other.body).is_some_and(|(lo, hi)| {
                            hi.x > pose.position.x - 0.45
                                && lo.x < pose.position.x + 0.45
                                && hi.y < pose.position.y - 0.15
                        })
                });
                if blocked_drop {
                    continue;
                }
            }
            let axis = Vec2::Y.rotate_radians(pose.angle);
            let hinge_pos = pose.position - axis * (branch.shape.length * 0.5);
            out.push(PrunableBranch {
                body: branch.body,
                parent: parent.body,
                standing,
                square_half: cut_choice == Crosscut::Half,
                hinge_pos,
                position: pose.position,
                parent_top,
                branch_top_y,
            });
        }
        out
    }

    /// Sever an eligible leaf-tip branch's parent hinge through canonical
    /// `Evergreen::separate` (updating live Rapier joints and plant biology so
    /// the standing tree stays healthy and can regrow the freed cell).
    pub(crate) fn prune_branch(&mut self, world: &mut PhysicsWorld, body: BodyId) -> bool {
        if self.catches_snow {
            return false;
        }
        let Some((&id, branch)) = self.wood.iter().find(|(_, b)| b.body == body) else {
            return false;
        };
        if branch.shape.rest.0.x.abs() <= 0.1
            || !world.contains_joint(branch.hinge())
            || !self.wood.contains_key(&branch.parent)
            || self
                .wood
                .values()
                .any(|child| child.parent == id && world.contains_joint(child.hinge()))
            || !world.joints_on(branch.body).all(|j| j == branch.hinge())
        {
            return false;
        }
        let hinge = branch.hinge();
        let parent_body = self.wood[&branch.parent].body;
        let on_floor = !self.connected(world, &self.wood[&branch.parent]);
        self.separate(world, hinge);
        let detached = !world.contains_joint(hinge);
        if detached
            && on_floor
            && let (Some(bm), Some(pm), Some(mb), Some(mp)) = (
                world.motion(body),
                world.motion(parent_body),
                world.body_mass(body),
                world.body_mass(parent_body),
            )
            && mp > 0.0
        {
            // Give a small momentum-conserving saw-kerf nudge so the two free
            // logs part cleanly on ARENA_FLOOR and both enter `loose_segments`.
            let axis = Vec2::Y.rotate_radians(bm.angle);
            let dir = if axis.x.abs() >= 0.25 {
                Vec2::new(axis.x.signum(), 0.0)
            } else {
                axis
            };
            let dv = 0.55;
            let _ = world.set_velocity(
                body,
                bm.linear_velocity + dir * dv,
                bm.angular_velocity,
                true,
            );
            let _ = world.set_velocity(
                parent_body,
                pm.linear_velocity - dir * (dv * (mb / mp)),
                pm.angular_velocity,
                true,
            );
        }
        detached
    }
}
