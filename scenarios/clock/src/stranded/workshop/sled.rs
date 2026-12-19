//! One charge, two jobs. After the proof burn the pilot can turn the
//! motor over, clamp it to the heel of the block and launch the pair.
use super::*;
use engine_rapier::{
    spaceling::{JUMP_FULL_ENERGY, joinery::RUNOUT},
    thruster,
};

/// The motor can have arrived at either end, irrespective of the
/// location of the peg or of the pod. Work in the direction of travel.
struct Site {
    back: f32,
    front: f32,
    side: f32,
}

impl Site {
    fn locate(world: &PhysicsWorld, bench: TestStand, jet: &Thruster) -> Option<Self> {
        let (left, right) = world.body_solid_bounds(bench.timber.body)?;
        let x = world.motion(jet.body())?.position.x;
        let (back, front) = if x < left.x {
            (left.x, right.x)
        } else if x > right.x {
            (right.x, left.x)
        } else {
            return None;
        };
        Some(Self {
            back,
            front,
            side: (front - back).signum(),
        })
    }

    fn far_pin(&self, head: Vec2) -> bool {
        (head.x - self.front).abs() < (head.x - self.back).abs()
    }

    /// A short press launches the suit. Release after the first puff
    /// and steer in the air. If the peg is near, no jump is needed.
    fn cross(&self, pilot: &mut Stranded, suit: SpacelingSnapshot, to_front: bool) -> bool {
        let target = if to_front {
            self.front + self.side * 0.6
        } else {
            self.back - self.side * 1.25
        };
        let dx = target - pilot.feet.x;
        let across = (pilot.feet.x - 0.5 * (self.back + self.front)) * self.side;
        if suit.grounded() {
            if (across > 0.) == to_front {
                return false;
            }
            if pilot.still >= STAND_TICKS && suit.energy >= JUMP_FULL_ENERGY {
                pilot.control.jump_held = true;
            }
        } else {
            pilot.control.jump_held =
                pilot.feet.y < pilot.layout.floor_y + 0.18 && suit.motion.linear_velocity.y > 0.;
            pilot.control.walk = (dx * 6.).clamp(-3., 3.) / jetpack::AIR_SPEED;
        }
        pilot.facing = dx.signum();
        true
    }
}

impl Workshop {
    pub(super) fn converting(&self) -> bool {
        matches!(
            self.stage,
            Stage::Unclamping
                | Stage::Turning
                | Stage::Seating
                | Stage::Unpinning
                | Stage::Sawing
                | Stage::Unloading
                | Stage::Clearing
                | Stage::Driving
                | Stage::Coasting
        )
    }

    pub(super) fn can_convert(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(bench) = self.stand else {
            return false;
        };
        let Some(site) = Site::locate(world, bench, &self.jet) else {
            return false;
        };
        let Some(head) = bench.peg_head(world) else {
            return false;
        };
        let rear = site.back - site.side * (RETREAT + 0.35);
        let end = site.front + site.side * RUNOUT;
        let floor = pilot.layout.floor_y;
        let [low, high] = pilot.floor_span();
        let except = [
            body().entity,
            self.jet.body().entity,
            bench.timber.body.entity,
        ];
        self.jet.remaining() > 0.
            && (pilot.feet.x - rear).abs() < 1.
            && [rear, end, site.back, site.front].into_iter().all(|x| {
                let at = Vec2::new(x, floor);
                (low..=high).contains(&x)
                    && !around.wet(at)
                    && !around.near_crow(at, pilot.layout.pitch)
            })
            // Only the sled has to fit beyond the front of the block,
            // unless the operator must jump across to pull the peg.
            && bench.sled_path_clear(&pilot.spaceling, world, &self.jet)
            && scavenging::lane_clear(world, &except, rear, site.front, floor, scavenging::WALK_HEIGHT)
            && (!site.far_pin(head)
                || scavenging::lane_clear(
                    world,
                    &except,
                    site.back - site.side * 1.6,
                    site.front + site.side,
                    floor,
                    3.2,
                ))
    }

    pub(super) fn work_on_sled(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        bench: TestStand,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let site = Site::locate(world, bench, &self.jet)?;
        let side = site.side;
        let age = pilot.age;
        pilot.facing = side;
        let pinned = matches!(
            self.stage,
            Stage::Unclamping | Stage::Turning | Stage::Seating | Stage::Unpinning
        );
        let clamped = !matches!(self.stage, Stage::Turning | Stage::Seating);
        if pinned != bench.anchored(world) || clamped != bench.clamped(world, &self.jet) {
            return None;
        }
        let mut wait = false;
        if let Some(job) = &self.delivery {
            if !job.safe(pilot.layout, around) {
                return None;
            }
            if !job.present(pilot.layout, around) {
                // Finish backing away from the motor, even if the
                // destination disappeared after the cut.
                if self.stage != Stage::Clearing {
                    return None;
                }
                wait = true;
            }
        }
        match self.stage {
            Stage::Unclamping => {
                let dx = site.back - side * 0.82 - pilot.feet.x;
                if dx.abs() > 0.01 {
                    self.hand = None;
                    self.steady = 0;
                    if pilot.phase != Phase::Walking {
                        pilot.enter(Phase::Walking);
                    }
                    pilot.control.walk = (dx * 1.4).clamp(-0.45, 0.45);
                } else {
                    if pilot.phase != Phase::Standing {
                        pilot.enter(Phase::Standing);
                    }
                    self.hand = bench.unclamping_point(&pilot.spaceling, world, &self.jet, side);
                    if self.ready(self.hand.is_some(), SET_CLAMP) {
                        if !bench.unmount(&mut pilot.spaceling, world, &self.jet, side) {
                            return None;
                        }
                        self.start_turn(pilot, world, Stage::Turning, side)?;
                    }
                }
            }
            Stage::Turning => self.turn(pilot, world, Some(site.back))?,
            Stage::Seating => {
                // Nudge the loose casing with a boot. Ease off as soon
                // as its end bears against the timber.
                let reach = 2. * thruster::HALF.x + pilot.spaceling.spec().radius;
                let touching = world
                    .surface_contacts(self.jet.collider())
                    .any(|hit| hit.collider.entity == bench.timber.body.entity);
                let gap = if touching { reach + 0.02 } else { reach - 0.01 };
                let dx = site.back - side * gap - pilot.feet.x;
                pilot.control.walk = (dx * 1.4).clamp(-0.18, 0.18);
                self.hand = bench.sled_mounting_point(&pilot.spaceling, world, &self.jet, side);
                if self.hand.is_some() && pilot.phase != Phase::Standing {
                    pilot.enter(Phase::Standing);
                }
                if self.ready(self.hand.is_some(), SET_CLAMP) {
                    if !bench.mount_low(&pilot.spaceling, world, &self.jet, side) {
                        return None;
                    }
                    self.enter(Stage::Unpinning, age);
                }
            }
            Stage::Unpinning => {
                let far = site.far_pin(bench.peg_head(world)?);
                if far {
                    if site.cross(pilot, suit, true) {
                        self.hand = None;
                        self.steady = 0;
                        return Some(());
                    }
                    pilot.facing = -side;
                    let dx = site.front + side * 0.32 - pilot.feet.x;
                    pilot.control.walk = (dx * 1.4).clamp(-0.35, 0.35);
                }
                self.hand = bench.unpinning_point(&pilot.spaceling, world, pilot.facing);
                if self.ready(self.hand.is_some(), SET_PIN) {
                    if !bench.unpin(&pilot.spaceling, world, pilot.facing) {
                        return None;
                    }
                    self.delivery = freight::Delivery::plan(pilot, world, around, bench, side);
                    self.enter(
                        if self.delivery.is_some() {
                            Stage::Sawing
                        } else {
                            Stage::Clearing
                        },
                        age,
                    );
                }
            }
            Stage::Sawing | Stage::Clearing => {
                if site.cross(pilot, suit, false) {
                    return Some(());
                }
                if self.stage == Stage::Sawing {
                    self.saw(pilot, world, bench, site.back, side);
                } else if self.clear_of_exhaust(pilot, site.back, side) {
                    if self
                        .run
                        .is_some_and(|run| !freight::Delivery::at_start(world, run))
                    {
                        return None;
                    }
                    let load = self.delivery.as_ref().map(|d| d.plank);
                    self.run = Some(bench.launch(&pilot.spaceling, world, &self.jet, load)?);
                    if wait {
                        self.enter(Stage::AwaitingLedge, age);
                        pilot.pause_on_floor();
                    } else {
                        self.travel_mm = Some(0);
                        self.enter(Stage::Driving, age);
                    }
                }
            }
            Stage::Driving | Stage::Coasting | Stage::Unloading => {
                let run = self.run?;
                let (distance, _) = run.motion(world)?;
                self.travel_mm = Some((distance * 1000.).round() as i32);
                if let Some(delivery) = &mut self.delivery {
                    let next = if self.stage == Stage::Unloading {
                        delivery.unload(pilot, world, run, &self.jet, bench)?
                    } else {
                        delivery.drive(pilot, world, run, &self.jet, self.stage)?
                    };
                    if next != self.stage {
                        self.enter(next, age);
                    }
                    return Some(());
                }
                if self.stage == Stage::Driving && self.jet.remaining() <= 0. {
                    self.enter(Stage::Coasting, age);
                }
                if self.stage == Stage::Coasting
                    && self.ready(run.parked(world, &self.jet), SECOND / 4)
                {
                    self.enter(Stage::Parked, age);
                    pilot.pause_on_floor();
                }
            }
            _ => unreachable!(),
        }
        Some(())
    }
}
