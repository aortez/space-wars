//! Draw a protruding log free of a pile, then hold it down as a stop
//! for sliding debris. Leave a clear strip beside the upcoming lift.
use super::*;
use crate::spaceling::grip::HAND_OFFSET;

#[derive(Clone, Copy, Debug, Default)]
enum Stage {
    #[default]
    Reach,
    Pull,
    Pin,
}

#[derive(Clone, Copy, Debug)]
pub struct Chock {
    log: BodyId,
    mark: Vec2,
    block: LooseWood,
    stage: Stage,
    elapsed: f32,
    hand: Option<Vec2>,
}

impl Chock {
    pub fn new(log: BodyId, mark: Vec2, block: LooseWood) -> Self {
        Self {
            log,
            mark,
            block,
            stage: Stage::default(),
            elapsed: 0.,
            hand: None,
        }
    }

    pub fn log(&self) -> BodyId {
        self.log
    }

    pub fn hand(&self) -> Option<Vec2> {
        self.hand
    }

    /// The host offers a footing only after the log clears its neighbours.
    /// A failed attempt leaves the original lift available.
    pub fn decide(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        peg: Option<TimberPeg>,
        dt: f32,
    ) -> Option<HandAction> {
        self.hand = None;
        if dt <= 0. || !dt.is_finite() {
            return Some(HandAction::default());
        }
        self.elapsed += dt;
        let suit = pilot.snapshot(world)?;
        let block = world.motion(self.block.body)?.position;
        let along = right(suit.up);
        let here = suit.motion.position;
        let solid = ColliderId::new(self.log.entity, ColliderRole::PRIMARY, 0);
        let grip = pilot.grip(world);
        if self.elapsed > 6.
            || suit.needs_get_up()
            || suit.swimming
            || grip.map(|g| g.collider) != matches!(self.stage, Stage::Pull).then_some(solid)
        {
            return None;
        }
        // The block may have hidden the log on the way back. Walk to
        // the last sighting, but don't follow unseen wood or grab blind.
        let visible = !matches!(self.stage, Stage::Reach)
            || !pilot.visible_material(world, |c| c == solid).is_empty();
        if visible {
            self.mark = world.nearest_boundary_point(solid, here)?.0;
        }
        let side = (self.mark - block).dot(along).signum();
        let room = (here - block).dot(along) * side;
        let reach = (self.mark - here).dot(along) * side;
        if reach <= 0. || room <= self.block.half.x || (!visible && reach <= HAND_OFFSET + 0.10) {
            return None;
        }
        let mut input = HandAction::default();
        match self.stage {
            Stage::Reach => {
                if reach > HAND_OFFSET + 0.10
                    || facing * side < 0.
                    || pilot.grip_point(world, solid, facing).is_none()
                {
                    input.walk = side * 0.26;
                } else {
                    self.stage = Stage::Pull;
                    input.toggle = true;
                }
            }
            Stage::Pull => {
                // Stop early if the load is still tangled. Don't back
                // the suit into the wall stock for the sake of a peg.
                let clearance = self.block.half.x + pilot.spec().radius;
                if room < clearance + 0.13 || (peg.is_some() && room < clearance + 1.) {
                    self.stage = Stage::Pin;
                    input.toggle = true;
                } else {
                    input.walk = -side * 0.25;
                }
            }
            Stage::Pin => {
                let peg = peg.filter(|p| p.timber.body == self.log)?;
                self.hand = peg.fastening_point(pilot, world, facing);
                if self.hand.is_none() && (reach > HAND_OFFSET - 0.12 || facing * side < 0.) {
                    input.walk = side * 0.05;
                }
            }
        }
        Some(input)
    }
}
