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

pub(super) enum Order {
    Tread(freight::Delivery),
    Shelter(Box<house::House>),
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

    pub(super) fn plan_conversion(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<Order> {
        let bench = self.stand?;
        let site = Site::locate(world, bench, &self.jet)?;
        let head = bench.peg_head(world)?;
        // Preserve a useful digit delivery. Only commit the whole deck
        // to a roof if there is no such delivery from this end.
        let route = freight::Delivery::plan(pilot, world, around, bench, Some(site.side), None);
        let rear = site.back - site.side * (RETREAT + 0.35);
        let run = route.as_ref().is_some_and(|job| !job.direct());
        let end = if !run {
            site.front
        } else {
            site.front + site.side * RUNOUT
        };
        let floor = pilot.layout.floor_y;
        let except = [
            body().entity,
            self.jet.body().entity,
            bench.timber.body.entity,
        ];
        let clear = self.jet.remaining() > 0.
            && (pilot.feet.x - rear).abs() < 1.
            && [rear, end, site.back, site.front].into_iter()
                .all(|x| pilot.safe_workshop_spot(Vec2::new(x, floor), around))
            // Only the sled has to fit beyond the front of the block,
            // unless the operator must jump across to pull the peg.
            && (!run || bench.sled_path_clear(&pilot.spaceling, world, &self.jet))
            && scavenging::lane_clear(world, &except, rear, site.front, floor, scavenging::WALK_HEIGHT)
            && (!site.far_pin(head)
                || scavenging::lane_clear(
                    world,
                    &except,
                    site.back - site.side * 1.6,
                    site.front + site.side,
                    floor,
                    3.2,
                ));
        if !clear {
            return None;
        }
        if let Some(job) = route {
            return Some(Order::Tread(job));
        }
        house::House::survey(pilot, world, around, bench, site.side).map(Order::Shelter)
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
        if !pinned && !(self.stage == Stage::Sawing && self.house.is_some()) {
            let job = self.delivery.as_ref()?;
            // Under power the destination must be present. After cutoff
            // coast to the original mark even if the digit turns.
            if !job.safe(pilot.layout, around)
                || (self.stage == Stage::Driving && !job.present(pilot.layout, around))
            {
                return None;
            }
        }
        match self.stage {
            Stage::Unclamping => {
                let dx = site.back - side * 0.82 - pilot.feet.x;
                if dx.abs() > 0.01 {
                    self.reset_action();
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
                        self.reset_action();
                        return Some(());
                    }
                    pilot.facing = -side;
                    let dx = site.front + side * 0.32 - pilot.feet.x;
                    pilot.control.walk = (dx * 1.4).clamp(-0.35, 0.35);
                }
                self.hand = bench.unpinning_point(&pilot.spaceling, world, pilot.facing);
                if self.ready(self.hand.is_some(), SET_PIN) {
                    // A gate or debris can arrive while the motor is being
                    // turned. Keep the peg in until the route is usable.
                    if let Some(house) = &self.house {
                        if !house.clear(pilot, world, around, bench, side) {
                            return None;
                        }
                    } else {
                        let job = freight::Delivery::plan(
                            pilot,
                            world,
                            around,
                            bench,
                            Some(side),
                            self.delivery.as_ref(),
                        );
                        let Some(job) = job.filter(|job| {
                            job.direct()
                                || bench.sled_path_clear(&pilot.spaceling, world, &self.jet)
                        }) else {
                            self.reset_action();
                            return Some(());
                        };
                        self.delivery = Some(job);
                    }
                    if !bench.unpin(&pilot.spaceling, world, pilot.facing) {
                        return None;
                    }
                    self.enter(Stage::Sawing, age);
                }
            }
            Stage::Sawing | Stage::Clearing => {
                if site.cross(pilot, suit, false) {
                    // A bump can lift the pilot even after the saw is in contact.
                    self.reset_action();
                } else if self.stage == Stage::Sawing {
                    self.saw(pilot, world, bench, site.back, side);
                } else if self.clear_of_exhaust(pilot, site.back, side) {
                    return self.dispatch(pilot, world, around, bench);
                }
                // A direct lift needs consecutive sightings at the mark.
                if self.stage == Stage::Clearing {
                    self.delivery.as_mut()?.reset_dwell();
                }
            }
            Stage::Driving | Stage::Coasting | Stage::Unloading => {
                let run = self.run?;
                let (distance, _) = run.motion(world)?;
                let delivery = self.delivery.as_mut()?;
                if !delivery.direct() {
                    self.travel_mm = Some((distance * 1000.).round() as i32);
                }
                let next = if self.stage == Stage::Unloading {
                    delivery.unload(pilot, world, run, &self.jet, bench, around)?
                } else {
                    delivery.drive(pilot, world, run, &self.jet, self.stage)?
                };
                if next != self.stage {
                    self.enter(next, age);
                }
            }
            _ => unreachable!(),
        }
        Some(())
    }
}
