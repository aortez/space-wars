//! When a digit delivery isn't useful, choose a home for the mill's timber.
//! The two plans share the saw, pilot controls and physical fastening work.
mod bank;
mod loft;
mod timber;

use super::*;
use crate::evergreen::{Cut, Evergreen, house_pin as pin};
use bank::{Bank, suitable};
use engine_rapier::{
    spaceling::{
        grip::HandAction,
        jetpack::Carry,
        joinery::{TimberBeam, TimberEnd, TimberPeg},
        shelter::{
            build::{
                BuildStage, Fastening, ShelterBuilder, ShelterSite,
                stock::{Chock, Gatherer},
            },
            loft::LoftStage,
            mill::{MillView, Sawyer},
        },
    },
    tree::{Crosscut, LooseWood},
};
use loft::{TimberJob, Treehouse};

fn timber_handle(id: ColliderId) -> bool {
    canonical::EVERGREEN.contains(&id.entity.value())
}

enum Home {
    Bank(Box<Bank>),
    Tree(Treehouse),
}

pub(super) struct House {
    home: Home,
    planks: Vec<LooseWood>,
    sawyer: Sawyer,
    fastening: Fastening,
    cut_ready: bool,
    exit: Option<f32>,
}

impl House {
    pub(super) fn survey(
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
        side: f32,
    ) -> Option<Box<Self>> {
        let home = if let Some(tree) = Treehouse::survey(pilot, world, around, bench, side) {
            Home::Tree(tree)
        } else {
            Home::Bank(Box::new(Bank::survey(pilot, world, around, bench, side)?))
        };
        Some(Box::new(Self {
            home,
            planks: Vec::with_capacity(3),
            sawyer: Sawyer::default(),
            fastening: Fastening::default(),
            cut_ready: false,
            exit: None,
        }))
    }

    pub(super) fn clear(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
        side: f32,
    ) -> bool {
        match &self.home {
            Home::Bank(h) => h.clear(pilot, world, around, bench, side),
            Home::Tree(h) => Treehouse::survey(pilot, world, around, bench, side)
                .is_some_and(|now| now.site == h.site),
        }
    }
}

impl Stranded {
    /// A peg can come out after the pilot steps off the branch.
    /// Even if work stops, the suit still needs to brake for the bank.
    pub(super) fn finish_exit(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        if self.flight.is_none() && around.quiet_floor() {
            for offset in [0., 1., -1., 2., -2.] {
                if let Some(to) = self.house_landing(world, around, self.feet.x + offset)
                    && self.can_divert_to(world, to)
                {
                    self.fly(Place::Floor(to));
                    return;
                }
            }
            self.move_on(world, &blocks(self.layout, around.surfaces), around);
        }
    }

    fn house_landing(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        x: f32,
    ) -> Option<Vec2> {
        let to = self.house_footing(world, around, x)?;
        self.clear_crossing(world, to + Vec2::Y * 1.5).then_some(to)
    }

    fn landing_radius(&self) -> f32 {
        self.spaceling.spec().radius + 0.12
    }

    fn house_footing(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        x: f32,
    ) -> Option<Vec2> {
        let to = self.ground(world, around, x)?;
        let radius = self.landing_radius();
        (self.safe_workshop_spot(to, around)
            && self.reachable(world, to)
            && scavenging::lane_clear(world, &[body().entity], x - radius, x + radius, to.y, 2.))
        .then_some(to)
    }
}

impl Workshop {
    /// Open exit direction out from under a completed treehouse eave, if the
    /// pilot is currently occupying a treehouse.
    pub(in crate::stranded) fn home_exit_side(&self) -> Option<f32> {
        let Home::Tree(tree) = &self.house.as_ref()?.home else {
            return None;
        };
        Some(tree.site.side)
    }

    #[cfg(test)]
    pub(in crate::stranded) fn site(&self) -> Option<ShelterSite> {
        let plan = self.house.as_ref()?;
        let Home::Bank(bank) = &plan.home else {
            return None;
        };
        bank.site(&plan.planks)
    }

    pub(in crate::stranded) fn manages_exit(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        matches!(self.stage, Stage::Inside | Stage::Evacuating)
            || (matches!(self.stage, Stage::Building | Stage::Returning)
                && self.house.as_ref().is_some_and(|h| match &h.home {
                    Home::Bank(h) => h.builder.in_doorway(),
                    // Stay with the pilot's own flight controls while
                    // delivering a plank or leaving a moving branch.
                    Home::Tree(tree) => {
                        let visiting = tree.visiting_mill() && !tree.leaving_mill();
                        tree.builder.stage() != LoftStage::Outside
                            || (self.stage == Stage::Building && tree.at_mill())
                            || ((tree.securing_mill() || visiting)
                                && pilot.dry_landing(around).is_some())
                            // The panel can sink below the old mark as
                            // the boots approach it. Finish braking over
                            // a real, reachable patch of dry floor.
                            || (visiting && pilot.recharge_stop(world, around).is_some())
                    }
                }))
    }

    pub(in crate::stranded) fn evacuate(&mut self) {
        if let Some(house) = self.house.as_mut() {
            match &mut house.home {
                Home::Bank(home) => home.builder.evacuate(),
                Home::Tree(home) => home.evacuate(),
            }
        }
    }

    /// The floor can change from a slab to a pair of panels or back
    /// again. Follow only the real anchor under this particular house.
    fn follow_floor(&mut self, world: &PhysicsWorld) -> Option<()> {
        let Home::Bank(house) = &mut self.house.as_mut()?.home else {
            return Some(());
        };
        if let Some(anchor) = world.connection(house.base.foot)
            && anchor.failure.is_none()
            && anchor.body == house.base.timber.body
            && world.collider_body(house.base.support) != Some(anchor.root_body)
        {
            house.base.support = ColliderId::new(anchor.root_body.entity, ColliderRole::PRIMARY, 0);
            house.builder.follow_support(house.base, world)?;
        }
        Some(())
    }

    /// Return to the door or to the next piece of work. Check the
    /// actual footing and anchors again after the flight.
    pub(super) fn return_home(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<()> {
        // After leaving a digit the pilot can be standing at a
        // Place::Floor high above the bank. Only fly the low crossing
        // when the boots are actually on the bank.
        let on_bank = pilot
            .spaceling
            .snapshot(world)?
            .support
            .is_some_and(|s| around.floor_surface(s.collider));
        let plan = self.house.as_mut()?;
        let (to, over_wood) = match &mut plan.home {
            Home::Bank(_) => (pilot.house_landing(world, around, plan.exit?)?, false),
            Home::Tree(tree) => {
                if let TimberJob::Replacing(lost) = tree.job {
                    let Some(pair) = tree.surviving_pair(
                        world,
                        &pilot.spaceling,
                        self.stand?.support,
                        &plan.planks,
                        lost,
                    ) else {
                        self.enter(Stage::Stopped, pilot.age);
                        return None;
                    };
                    plan.planks.truncate(2);
                    plan.planks.copy_from_slice(&pair);
                    tree.job = TimberJob::Interrupted;
                } else if tree.job == TimberJob::Interrupted {
                    let mut loft = tree.loft(&plan.planks, self.stand?.support)?;
                    loft.reassign(&pilot.spaceling, world);
                    plan.planks
                        .copy_from_slice(&[loft.deck.timber, loft.roof.timber]);
                }
                let mill = MillView {
                    stand: self.stand?,
                    jet: &self.jet,
                    planks: &plan.planks,
                };
                let crossing = tree.over_wood(on_bank);
                let landing = tree.landing(mill, pilot, world, around, plan.exit, on_bank);
                if tree.job == TimberJob::Interrupted && landing.is_none() {
                    self.enter(Stage::Stopped, pilot.age);
                    return None;
                }
                (landing?, crossing)
            }
        };
        if over_wood {
            if !pilot.approach_wood(world, to, true) {
                let stop = match self.house.as_mut().map(|h| &mut h.home) {
                    Some(Home::Tree(tree)) => {
                        tree.clear_landing();
                        tree.job == TimberJob::Interrupted
                    }
                    _ => true,
                };
                if stop {
                    self.enter(Stage::Stopped, pilot.age);
                }
                return None;
            }
            pilot.cross_gate(to);
        } else {
            pilot.fly(Place::Floor(to));
        }
        self.enter(Stage::Returning, pilot.age);
        Some(())
    }

    pub(super) fn build(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<()> {
        if self.manages_exit(pilot, world, around) {
            self.follow_floor(world)?;
            pilot.place = Place::Floor(pilot.feet);
        } else if !around.quiet_floor() || !matches!(pilot.place, Place::Floor(_)) {
            return None;
        }
        let (next, action) = match self.stage {
            Stage::Milling | Stage::Gathering | Stage::Securing => {
                self.prepare(pilot, world, around)?
            }
            Stage::Building | Stage::Inside | Stage::Evacuating | Stage::Returning => {
                self.tend_house(pilot, world, around)?
            }
            _ => unreachable!(),
        };
        if let Some(plan) = &mut self.house
            && let Home::Tree(tree) = &mut plan.home
        {
            // From the lip the pilot is already airborne. Hand over
            // the flight now, before the usual pause outside.
            if self.stage == Stage::Evacuating
                && next == Stage::Away
                && tree.leave_for_mill(
                    MillView {
                        stand: self.stand?,
                        jet: &self.jet,
                        planks: &plan.planks,
                    },
                    pilot,
                    world,
                    around,
                )
            {
                self.enter(Stage::Returning, pilot.age);
                return Some(());
            }
            // A temporary peg can finish one trip while another stop
            // is needed. The builder owns a direct flight to the deck.
            if self.stage == Stage::Building
                && next == Stage::Returning
                && tree.builder.stage() == LoftStage::Outside
            {
                // Losing the short route back over a log can cancel a
                // maintenance trip. Keep the completed house and try
                // its usual approach after the pause on the bank.
                let visiting = tree.visiting_mill();
                let result = self.return_home(pilot, world, around);
                if visiting && result.is_none() {
                    self.clear_mill_landing();
                    self.enter(Stage::Away, pilot.age);
                    pilot.pause_on_floor();
                    if !pilot
                        .spaceling
                        .snapshot(world)
                        .is_some_and(|s| s.grounded())
                    {
                        pilot.finish_exit(world, around);
                    }
                    return Some(());
                }
                return result;
            }
        }
        if self.stage != next {
            self.enter(next, pilot.age);
        }
        if next == Stage::Away {
            // Leaving from well outside the lip can skip the last
            // delivery input. Never take a load into the escape flight.
            self.clear_mill_landing();
            pilot.spaceling.release_grip(world);
            pilot.pause_on_floor();
            if !pilot
                .spaceling
                .snapshot(world)
                .is_some_and(|s| s.grounded())
            {
                pilot.finish_exit(world, around);
            }
            return Some(());
        }
        let phase = if action.walk == 0. {
            Phase::Standing
        } else {
            Phase::Walking
        };
        if pilot.phase != phase {
            pilot.enter(phase);
        }
        pilot.spaceling.control_grip(
            world,
            &mut pilot.facing,
            action.walk,
            action.toggle,
            timber_handle,
        );
        pilot.control = SpacelingControl {
            walk: action.walk,
            jump_held: action.jump_held,
        };
        Some(())
    }

    fn tend_house(
        &mut self,
        pilot: &Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<(Stage, HandAction)> {
        let plan = self.house.as_mut()?;
        let Home::Bank(house) = &mut plan.home else {
            return self.tend_loft(pilot, world, around);
        };
        let facing = pilot.facing;
        let suit = &pilot.spaceling;
        let snapshot = suit.snapshot(world)?;
        if self.stage == Stage::Returning && house.builder.stage() == BuildStage::Outside {
            let support = snapshot.support?.collider;
            if !around.floor_surface(support) {
                return None;
            }
            house.base.support = support;
            if !house
                .builder
                .revisit(house.site(&plan.planks)?, world, snapshot.up)
            {
                return None;
            }
        }
        // Rain can interrupt the repair before a new peg exists. The
        // panel under the boots may even reuse the slab's collider ID.
        // Measure the exit in its new frame before starting to retreat.
        if around.raining()
            && house.builder.stage() == BuildStage::Reanchor
            && !house.base.anchored(world)
            && let Some(s) = snapshot
                .support
                .filter(|s| around.floor_surface(s.collider))
        {
            house.base.support = s.collider;
            house.builder.follow_support(house.base, world)?;
        }
        let site = house.site(&plan.planks)?;
        // A roof can turn aside rain but cannot stop a rising pool.
        // A sinking panel gives earlier warning than wet boots.
        if around.raining()
            && (!site.intact(world)
                || snapshot.support.is_some_and(|s| s.velocity.y < -0.003)
                || around.wet(pilot.feet + Vec2::Y * 0.01))
        {
            house.builder.evacuate();
        }
        let before = house.builder.stage();
        let action = house.builder.decide(site, suit, world, facing, DT);
        let next = match house.builder.stage() {
            BuildStage::Stopped => return None,
            BuildStage::Approach if before == BuildStage::Cross && !site.wall_up(world) => {
                // A short landing may leave the pile just out of sight.
                house.chock = house.snag(world, suit).or(house.chock);
                if house.chock.is_some() {
                    Stage::Securing
                } else {
                    Stage::Building
                }
            }
            BuildStage::Outside => {
                // Rain can interrupt a sound repair. If the pilot had
                // to retreat on dry ground, the unpinned wall itself
                // was unsafe. Don't fly back to the same failed fit.
                let interrupted = around.raining() && site.standing_roof(world);
                if !interrupted && !site.intact(world) {
                    return None;
                }
                plan.exit = Some(pilot.feet.x);
                return Some((Stage::Away, HandAction::default()));
            }
            BuildStage::Reanchor | BuildStage::Return if self.stage == Stage::Returning => {
                Stage::Returning
            }
            BuildStage::Inside => Stage::Inside,
            BuildStage::Evacuate | BuildStage::SeekAir => Stage::Evacuating,
            _ => Stage::Building,
        };
        let held = house.builder.fasten_held() && action == HandAction::default();
        plan.fastening.apply(site, suit, world, facing, held, DT);
        self.hand = plan.fastening.hand();
        Some((next, action))
    }
}
