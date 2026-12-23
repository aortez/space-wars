//! Clock owns the cut list. The shared pilot decides how to move each
//! piece, and the tree updates its own inventory after all decisions.
use super::*;
use engine_rapier::spaceling::{
    joinery::PlankCut,
    shelter::{
        build::stock::{GatherStage, Yard},
        loft::{BoardWork, LoftBuilder},
        mill::SawStage,
    },
};

impl Treehouse {
    /// An abandoned cut can leave three boards in the world. Try the
    /// original pair, then the new cut in place of the intended board.
    /// Never start another cut to recover from a failed one.
    pub(super) fn surviving_pair(
        &self,
        world: &PhysicsWorld,
        pilot: &SpacelingAssembly,
        ground: ColliderId,
        planks: &[LooseWood],
        lost: BodyId,
    ) -> Option<[LooseWood; 2]> {
        let [deck, roof, rest @ ..] = planks else {
            return None;
        };
        let usable = |pair: [LooseWood; 2]| {
            let mut loft = self.loft(&pair, ground)?;
            loft.reassign(pilot, world);
            (loft.inspect(pilot, world)? != BoardWork::Replace)
                .then_some([loft.deck.timber, loft.roof.timber])
        };
        let mut pair = [*deck, *roof];
        usable(pair).or_else(|| {
            *pair.iter_mut().find(|p| p.body == lost)? = *rest.first()?;
            usable(pair)
        })
    }
}

impl Workshop {
    /// The saw stops on interruption. A pilot replacing an existing
    /// board still knows two deliveries to check when it returns.
    pub(in crate::stranded::workshop) fn interrupt_replacement(&mut self) -> bool {
        if self.stage != Stage::Milling {
            return false;
        }
        let Some(plan) = &mut self.house else {
            return false;
        };
        let Home::Tree(tree) = &mut plan.home else {
            return false;
        };
        if !matches!(tree.job, TimberJob::Replacing(_)) {
            return false;
        }
        plan.cut_ready = false;
        plan.fastening = Fastening::default();
        tree.builder = LoftBuilder::away();
        true
    }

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
                let replacing =
                    matches!(&house.home, Home::Tree(t) if matches!(t.job,TimberJob::Replacing(_)));
                let mill = MillView {
                    stand: self.stand?,
                    jet: &self.jet,
                    // The other boards are out in the world. The sawyer
                    // only has to clear the new stock from this pass.
                    planks: if replacing {
                        house.planks.get(2..)?
                    } else {
                        &house.planks
                    },
                };
                let action = house.sawyer.decide(mill, suit, world, facing, DT);
                if house.sawyer.stage() == SawStage::Saw
                    && mill.planks.len() == 1
                    && let Home::Tree(tree) = &mut house.home
                    && let TimberJob::Replacing(lost) = tree.job
                {
                    tree.job = TimberJob::Building;
                    let i = house.planks.iter().position(|b| b.body == lost)?;
                    // Drop the old assignment only. Any displaced board
                    // still belongs to the grove.
                    house.planks.swap_remove(i);
                    let loft = tree.loft(&house.planks, self.stand?.support)?;
                    tree.builder = LoftBuilder::resume(loft, suit, world);
                    return Some((Stage::Building, action));
                }
                match house.sawyer.stage() {
                    SawStage::Stopped => return None,
                    SawStage::Ready => next = Stage::Gathering,
                    // Wait until the pilot has cleared the second board
                    // and come back to the switch. Leave the rest clamped.
                    SawStage::Saw
                        if mill.planks.len() == 2 && matches!(house.home, Home::Tree(_)) =>
                    {
                        next = Stage::Building;
                    }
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
                let Home::Bank(bank) = &mut house.home else {
                    return None;
                };
                let yard = Yard {
                    base: bank.base,
                    first: *house.planks.first()?,
                    log: bank.log,
                    block: bank.block,
                };
                let action = bank.gatherer.decide(yard, suit, world, facing, DT);
                self.hand = bank.gatherer.hand();
                self.steady = if self.hand.is_some() {
                    self.steady + 1
                } else {
                    0
                };
                match bank.gatherer.stage() {
                    GatherStage::Stopped => return None,
                    GatherStage::MakeRoom if self.steady >= SET_PIN => {
                        if !bank.base.fasten(suit, world, facing) {
                            return None;
                        }
                        self.steady = 0;
                    }
                    GatherStage::Cut if self.hand.is_some() => {
                        if !suitable(world, around.grove, bank.log, -facing) {
                            return None;
                        }
                        house.cut_ready = self.steady >= SECOND;
                    }
                    GatherStage::Haul if bank.chock.is_none() => {
                        bank.chock = bank.snag(world, suit);
                    }
                    GatherStage::Ready => next = Stage::Building,
                    _ => {}
                }
                action
            }
            Stage::Securing => {
                let Home::Bank(bank) = &mut house.home else {
                    return None;
                };
                let chock = bank.chock.as_mut()?;
                let log = chock.log();
                let peg = around
                    .grove
                    .iter()
                    .find_map(|tree| tree.loose_tip(world, log))
                    .map(|timber| TimberPeg {
                        timber,
                        foot: pin(log),
                        support: bank.base.support,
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
        let Home::Bank(bank) = &house.home else {
            return None;
        };
        if self.stage != Stage::Gathering || bank.gatherer.stage() != GatherStage::Cut {
            return None;
        }
        Some((
            bank.log,
            self.hand?,
            self.steady as f32 / SECOND as f32,
            Crosscut::Half,
        ))
    }

    pub(in crate::stranded::workshop) fn roof_saw(&self) -> Option<(Vec2, f32)> {
        let work = &self.house.as_ref()?.fastening;
        work.sawing().then_some((work.hand()?, work.progress()))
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
                // The test fixture is gone. A new peg belongs to the
                // remaining block and follows the bank when it opens.
                bench.foot = pin(bench.timber.body);
                house.planks.push(plank);
            }
            Stage::Gathering => {
                let Home::Bank(bank) = &mut house.home else {
                    return None;
                };
                if !suitable(world, grove, bank.log, -facing) {
                    return None;
                }
                bank.block =
                    Some(grove.iter_mut().find_map(|tree| {
                        tree.split_log(world, bank.log, Cut::Log(Crosscut::Half))
                    })?);
                self.reset_action();
            }
            _ => return None,
        }
        Some(())
    }
}
