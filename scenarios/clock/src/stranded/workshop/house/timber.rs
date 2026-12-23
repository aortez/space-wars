//! Clock owns the cut list. The shared pilot decides how to move each
//! piece, and the tree updates its own inventory after all decisions.
use super::*;
use engine_rapier::spaceling::{
    joinery::PlankCut,
    shelter::{
        build::stock::{GatherStage, Yard},
        mill::{MillView, SawStage},
    },
};

impl Workshop {
    pub(super) fn prepare(
        &mut self,
        pilot: &Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<(Stage, HandAction)> {
        let house = self.house.as_mut()?;
        let facing = pilot.facing;
        let suit = &pilot.spaceling;
        let mut next = self.stage;
        let action = match self.stage {
            Stage::Milling => {
                let mill = MillView {
                    stand: self.stand?,
                    jet: &self.jet,
                    planks: &house.planks,
                };
                let action = house.sawyer.decide(mill, suit, world, facing, DT);
                match house.sawyer.stage() {
                    SawStage::Stopped => return None,
                    SawStage::Ready => next = Stage::Gathering,
                    _ => {}
                }
                house.cut_ready = house.fastening.work_mill(
                    mill,
                    suit,
                    world,
                    facing,
                    house.sawyer.tool_held(),
                    DT,
                );
                self.hand = house.fastening.hand();
                action
            }
            Stage::Gathering => {
                let yard = Yard {
                    base: house.base,
                    first: *house.planks.first()?,
                    log: house.log,
                    block: house.block,
                };
                let action = house.gatherer.decide(yard, suit, world, facing, DT);
                self.hand = house.gatherer.hand();
                self.steady = if self.hand.is_some() {
                    self.steady + 1
                } else {
                    0
                };
                match house.gatherer.stage() {
                    GatherStage::Stopped => return None,
                    GatherStage::MakeRoom if self.steady >= SET_PIN => {
                        if !house.base.fasten(suit, world, facing) {
                            return None;
                        }
                        self.steady = 0;
                    }
                    GatherStage::Cut if self.hand.is_some() => {
                        if !suitable(world, around.grove, house.log, -facing) {
                            return None;
                        }
                        house.cut_ready = self.steady >= SECOND;
                    }
                    GatherStage::Haul if house.chock.is_none() => {
                        house.chock = house.snag(world, suit);
                    }
                    GatherStage::Ready => next = Stage::Building,
                    _ => {}
                }
                action
            }
            Stage::Securing => {
                let chock = house.chock.as_mut()?;
                let log = chock.log();
                let peg = around
                    .grove
                    .iter()
                    .find_map(|tree| tree.loose_tip(world, log))
                    .map(|timber| TimberPeg {
                        timber,
                        foot: pin(log),
                        support: house.base.support,
                    });
                let input = chock.decide(suit, world, facing, peg, DT);
                self.hand = chock.hand();
                if input.is_none() {
                    next = Stage::Building;
                } else if self.ready(self.hand.is_some(), SET_PIN) {
                    // If the fit went bad, resume the lift without the stop.
                    peg?.fasten(suit, world, facing);
                    next = Stage::Building;
                }
                input.unwrap_or_else(|| HandAction {
                    toggle: suit.grip(world).is_some(),
                    ..Default::default()
                })
            }
            _ => unreachable!(),
        };
        Some((next, action))
    }

    pub(in crate::stranded) fn crosscut(&self) -> Option<(BodyId, Vec2, f32, Crosscut)> {
        let house = self.house.as_ref()?;
        if self.stage != Stage::Gathering || house.gatherer.stage() != GatherStage::Cut {
            return None;
        }
        Some((
            house.log,
            self.hand?,
            self.steady as f32 / SECOND as f32,
            Crosscut::Half,
        ))
    }

    pub(in crate::stranded::workshop) fn roof_saw(&self) -> Option<(Vec2, f32)> {
        let work = &self.house.as_ref()?.fastening;
        Some((work.hand()?, work.progress()))
    }

    /// The grove owns every piece before, during and after the visit.
    pub(in crate::stranded::workshop) fn cut_stock(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        grove: &mut [Evergreen],
        facing: f32,
    ) -> Option<()> {
        let house = self.house.as_mut()?;
        if !std::mem::take(&mut house.cut_ready) {
            return Some(());
        }
        match self.stage {
            Stage::Milling => {
                let bench = self.stand.as_mut()?;
                let plank = grove.iter_mut().find_map(|tree| {
                    tree.saw_plank(world, pilot, bench, &self.jet, facing, PlankCut::Floor)
                })?;
                house.planks.push(plank);
            }
            Stage::Gathering => {
                if !suitable(world, grove, house.log, -facing) {
                    return None;
                }
                house.block =
                    Some(grove.iter_mut().find_map(|tree| {
                        tree.split_log(world, house.log, Cut::Log(Crosscut::Half))
                    })?);
                self.reset_action();
            }
            _ => return None,
        }
        Some(())
    }
}
