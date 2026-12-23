//! The original tissue and everything growing on it stay on the tip.
//! A bare piece belongs to the grove even after the visitor leaves.
use super::*;
use engine_rapier::spaceling::joinery::PlankCut;
use std::f32::consts::FRAC_PI_2;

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

    fn spare(&self, start: usize) -> BodyId {
        let slot = EVERGREEN.start + (start + self.slot) as u64;
        BodyId::new(PhysicsId::new(slot), BodyRole::PRIMARY)
    }

    pub(crate) fn can_saw(&self, world: &PhysicsWorld, wood: BodyId) -> bool {
        !world.contains_entity(self.spare(DECK_START).entity)
            && self.offcuts.iter().any(|p| p.body == wood)
    }

    pub(crate) fn saw_plank(
        &mut self,
        world: &mut PhysicsWorld,
        pilot: &engine_rapier::spaceling::SpacelingAssembly,
        stand: &mut engine_rapier::spaceling::joinery::TestStand,
        jet: &engine_rapier::thruster::Thruster,
        facing: f32,
    ) -> Option<LooseWood> {
        let deck = self.spare(DECK_START);
        let wood = self
            .offcuts
            .iter_mut()
            .find(|p| p.body == stand.timber.body)?;
        let plank = stand.saw_plank(pilot, world, jet, facing, PlankCut::Tread, deck)?;
        self.plank_stock = Some((plank.body, 2. * wood.half.x));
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
}
