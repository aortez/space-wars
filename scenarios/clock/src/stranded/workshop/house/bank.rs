//! Two heavy feet, a post cut from another log and a three-board roof.
use super::*;

pub(super) struct Bank {
    pub(super) base: TimberPeg,
    pub(super) log: BodyId,
    pub(super) block: Option<LooseWood>,
    pub(super) gatherer: Gatherer,
    pub(super) chock: Option<Chock>,
    pub(super) builder: ShelterBuilder,
}

impl Bank {
    pub(super) fn survey(
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
        side: f32,
    ) -> Option<Self> {
        let tip = pilot.trip?.stump()?;
        let timber = around
            .grove
            .iter()
            .find_map(|tree| tree.loose_tip(world, tip))?;
        let base = TimberPeg {
            timber,
            foot: pin(tip),
            support: bench.support,
        };
        let post = world.motion(tip)?.position;
        let log = around
            .grove
            .iter()
            .flat_map(|tree| tree.loose_segments(world))
            .filter(|&log| log != tip && suitable(world, around.grove, log, side))
            .filter_map(|log| {
                let distance = (post.x - world.motion(log)?.position.x) * side;
                // Allow a boot push, a landing, and room for a lifting grip.
                (3.5..=7.).contains(&distance).then_some((log, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        let plan = Self {
            base,
            log,
            block: None,
            gatherer: Gatherer::default(),
            chock: None,
            builder: ShelterBuilder::from_mill(),
        };
        plan.clear(pilot, world, around, bench, side)
            .then_some(plan)
    }

    pub(super) fn clear(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
        side: f32,
    ) -> bool {
        let tip = self.base.timber;
        let (Some(stump), Some(deck), Some(log)) = (
            world.motion(tip.body),
            world.motion(bench.timber.body),
            world.motion(self.log),
        ) else {
            return false;
        };
        let floor = pilot.layout.floor_y;
        let gap = (deck.position.x - stump.position.x) * side;
        let from = log.position.x + side * 0.5;
        let except = [
            body().entity,
            self.log.entity,
            tip.body.entity,
            bench.timber.body.entity,
            bench.clamp.entity,
        ];
        // Room between the post and motor for all three boards and a
        // landing. Check the whole air lane, including the hanging beam.
        (3.5..=5.5).contains(&gap)
            && (3.5..=7.).contains(&((stump.position.x - log.position.x) * side))
            && tip.half == Vec2::new(0.25, 0.25)
            && bench.timber.half == tip.half
            && !Carry::can_lift(world.body_mass(tip.body).unwrap_or_default(), pilot.fall)
            && scavenging::resting(world, tip.body, stump)
            && world.joints_on(tip.body).next().is_none()
            && around
                .grove
                .iter()
                .any(|tree| tree.can_saw(world, bench.timber.body))
            && suitable(world, around.grove, self.log, side)
            && [from, stump.position.x, deck.position.x]
                .into_iter()
                .all(|x| pilot.safe_workshop_spot(Vec2::new(x, floor), around))
            && scavenging::lane_clear(world, &except, from, deck.position.x, floor, 3.2)
    }

    /// Look back into the original pile as the block comes away.
    /// A broken branch can share a collision group with the donor
    /// until the two have actually separated. Only take a visible
    /// end that is lying on the ground and has no hinges left.
    pub(super) fn snag(&self, world: &PhysicsWorld, pilot: &SpacelingAssembly) -> Option<Chock> {
        let block = self.block?;
        let pile = self.log.entity;
        let (id, mark) = pilot
            .visible_material(world, |c| {
                c.entity != pile
                    && canonical::EVERGREEN.contains(&c.entity.value())
                    && world.piece_of(c.entity) == Some(pile.value())
            })
            .into_iter()
            .next()?;
        let timber = BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
        let motion = world.motion(timber)?;
        (world.joints_on(timber).next().is_none() && scavenging::resting(world, timber, motion))
            .then(|| Chock::new(timber, mark, block))
    }

    pub(super) fn site(&self, planks: &[LooseWood]) -> Option<ShelterSite> {
        let [far, middle, near] = planks[..] else {
            return None;
        };
        let block = self.block?;
        Some(ShelterSite {
            base: self.base,
            block,
            floor: None,
            inside_foot: None,
            roof: TimberBeam {
                middle,
                ends: Some([far, near].map(|plank| TimberEnd {
                    plank,
                    seam: pin(plank.body),
                })),
            },
            wall_joint: pin(block.body),
            roof_joint: pin(middle.body),
        })
    }
}

// A full loose segment, bare end toward the post. Ask the grove what
// this particular cut would weigh, including the width of the branch.
pub(super) fn suitable(world: &PhysicsWorld, grove: &[Evergreen], log: BodyId, side: f32) -> bool {
    let Some(motion) = world.motion(log) else {
        return false;
    };
    libm::sinf(motion.angle) * side > 0.98
        && scavenging::resting(world, log, motion)
        && world.joints_on(log).next().is_none()
        && grove
            .iter()
            .find_map(|t| t.offcut(world, log, Cut::Log(Crosscut::Half)))
            .is_some_and(|shape| {
                shape.width == 0.5
                    && shape.length == 0.5
                    && Carry::can_lift(shape.mass.mass, -world.gravity().y)
            })
}
