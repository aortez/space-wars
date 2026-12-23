//! A saw without a useful digit delivery can supply a house on the bank.
//! The heavy tip of the workshop log stays on the ground. The pilot must
//! still mill the roof, set the post and fetch a second block before it
//! has all the material the shared builder requires.
mod timber;

use super::*;
use crate::evergreen::{Cut, Evergreen, house_pin as pin};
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
            mill::Sawyer,
        },
    },
    tree::{Crosscut, LooseWood},
};

pub(super) struct House {
    base: TimberPeg,
    log: BodyId,
    planks: Vec<LooseWood>,
    block: Option<LooseWood>,
    sawyer: Sawyer,
    gatherer: Gatherer,
    chock: Option<Chock>,
    builder: ShelterBuilder,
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
            planks: Vec::with_capacity(3),
            block: None,
            sawyer: Sawyer::default(),
            gatherer: Gatherer::default(),
            chock: None,
            builder: ShelterBuilder::from_mill(),
            fastening: Fastening::default(),
            cut_ready: false,
            exit: None,
        };
        plan.clear(pilot, world, around, bench, side)
            .then(|| Box::new(plan))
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
    fn snag(&self, world: &PhysicsWorld, pilot: &SpacelingAssembly) -> Option<Chock> {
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

    fn site(&self) -> Option<ShelterSite> {
        let [far, middle, near] = self.planks[..] else {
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
fn suitable(world: &PhysicsWorld, grove: &[Evergreen], log: BodyId, side: f32) -> bool {
    let Some(motion) = world.motion(log) else {
        return false;
    };
    motion.angle.sin() * side > 0.98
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

impl Workshop {
    #[cfg(test)]
    pub(in crate::stranded) fn site(&self) -> Option<ShelterSite> {
        self.house.as_ref()?.site()
    }

    pub(in crate::stranded) fn occupied(&self) -> bool {
        matches!(self.stage, Stage::Inside | Stage::Evacuating)
            || (matches!(self.stage, Stage::Building | Stage::Returning)
                && self.house.as_ref().is_some_and(|h| h.builder.in_doorway()))
    }

    pub(in crate::stranded) fn evacuate(&mut self) {
        if let Some(house) = self.house.as_mut() {
            house.builder.evacuate();
        }
    }

    /// The floor can change from a slab to a pair of panels or back
    /// again. Follow only the real anchor under this particular house.
    fn follow_floor(&mut self, world: &PhysicsWorld) -> Option<()> {
        let house = self.house.as_mut()?;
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

    /// Return to the last safe spot beyond the door. Whether there
    /// is still a house to live in is a question for after landing.
    pub(super) fn return_home(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let x = self.house.as_ref()?.exit?;
        let to = pilot.ground(world, around, x)?;
        let radius = pilot.spaceling.spec().radius + 0.12;
        if !pilot.safe_workshop_spot(to, around)
            || !pilot.reachable(world, to)
            || !pilot.clear_crossing(world, to + Vec2::Y * 1.5)
            || !scavenging::lane_clear(world, &[body().entity], x - radius, x + radius, to.y, 2.)
        {
            return None;
        }
        pilot.fly(Place::Floor(to));
        self.enter(Stage::Returning, pilot.age);
        Some(())
    }

    pub(super) fn build(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<()> {
        if self.occupied() {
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
        if self.stage != next {
            self.enter(next, pilot.age);
        }
        if next == Stage::Away {
            pilot.pause_on_floor();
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
        pilot
            .spaceling
            .control_grip(world, &mut pilot.facing, action.walk, action.toggle, |c| {
                canonical::EVERGREEN.contains(&c.entity.value())
            });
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
        let house = self.house.as_mut()?;
        let facing = pilot.facing;
        let suit = &pilot.spaceling;
        let snapshot = suit.snapshot(world)?;
        if self.stage == Stage::Returning && house.builder.stage() == BuildStage::Outside {
            let support = snapshot.support?.collider;
            if !around.floor_surface(support) {
                return None;
            }
            house.base.support = support;
            if !house.builder.revisit(house.site()?, world, snapshot.up) {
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
        let site = house.site()?;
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
                house.exit = Some(pilot.feet.x);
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
        house.fastening.apply(site, suit, world, facing, held, DT);
        self.hand = house.fastening.hand();
        Some((next, action))
    }
}
