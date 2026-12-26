//! A held, interruptible action. Only this part of the build writes
//! to the physics world. A player and a scripted pilot use it alike.
use super::*;
use crate::{
    spaceling::joinery::{FuelPress, GAP, HeavyLaunchPad, LaunchCradle},
    thruster::{PropellantTank, Thruster},
};
use crate::{
    spaceling::shelter::{loft::Loft, mill::MillView},
    world::{AnchorSpec, BodyId, PhysicsId},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Pin(JointId),
    Board(JointId, BodyId, BodyId),
    Withdraw(JointId, BodyId, BodyId),
    MillPeg {
        block: BodyId,
        foot: JointId,
        clamp: JointId,
        support: BodyId,
        withdraw: bool,
    },
    Nose(JointId, BodyId, BodyId),
    PayloadClamp(JointId, BodyId, BodyId),
    PressFuel(BodyId, BodyId),
    LockSled(JointId, BodyId, BodyId),
    Harness(JointId, BodyId, BodyId),
    WaitForRelease,
    Brace(JointId, BraceHole),
    Cut(BodyId),
}

/// Time on one joint does not count toward any other joint. Releasing
/// the control, losing the bearing face or taking a grip resets the fit.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fastening {
    job: Option<Job>,
    hand: Option<Vec2>,
    seat: Option<[Vec2; 2]>,
    // Accumulating 60 steps of 1/60 in f32 can cost a whole extra tick.
    elapsed: f64,
}

impl Fastening {
    pub(in crate::spaceling::shelter) const PRESS_SECONDS: f32 = 1.;

    pub fn hand(&self) -> Option<Vec2> {
        self.hand
    }

    pub fn sawing(&self) -> bool {
        matches!(self.job, Some(Job::Cut(_)))
    }

    pub fn pressing_fuel(&self) -> bool {
        matches!(self.job, Some(Job::PressFuel(..)))
    }

    pub fn locking_sled(&self) -> bool {
        matches!(self.job, Some(Job::LockSled(..)))
    }

    pub fn clamping_payload(&self) -> bool {
        matches!(self.job, Some(Job::PayloadClamp(..)))
    }

    pub fn harnessing(&self) -> bool {
        matches!(self.job, Some(Job::Harness(..)))
    }

    pub fn withdrawing(&self) -> bool {
        matches!(
            self.job,
            Some(Job::Withdraw(..) | Job::MillPeg { withdraw: true, .. })
        )
    }

    pub fn progress(&self) -> f32 {
        self.elapsed as f32
    }

    /// An unavailable tool loses all partial work. A completed press
    /// still needs a real release before it can reverse the operation.
    pub fn interrupt(&mut self, held: bool) {
        if !held || self.job != Some(Job::WaitForRelease) {
            *self = Self::default();
        }
    }

    fn start(&mut self, job: Job) {
        if self.job != Some(job) {
            *self = Self {
                job: Some(job),
                ..Self::default()
            };
        }
    }

    fn press(&mut self, hand: Vec2, dt: f32) -> bool {
        self.hand = Some(hand);
        self.elapsed += f64::from(dt);
        // The caller's step can be rounded to the nearest nanosecond.
        self.elapsed >= f64::from(Self::PRESS_SECONDS - f32::EPSILON)
    }

    fn tool_held(&mut self, held: bool, dt: f32) -> bool {
        if !held || !dt.is_finite() || dt <= 0. {
            *self = Self::default();
            return false;
        }
        self.job != Some(Job::WaitForRelease)
    }

    fn wait_for_release(&mut self) {
        *self = Self {
            job: Some(Job::WaitForRelease),
            ..Self::default()
        };
    }

    /// Fit a plank directly to a bearing face. A change of ledge or
    /// board starts a fresh press, even if the button stays down.
    pub fn plank(
        &mut self,
        peg: TimberPeg,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        if !self.tool_held(held, dt) {
            return;
        }
        if let Some(point) = peg.floor_point(pilot, world, facing)
            && let Some(support) = world.collider_body(peg.support)
        {
            self.start(Job::Board(peg.foot, peg.timber.body, support));
            if !self.press(point, dt) {
                return;
            }
            if peg.fasten_floor(pilot, world, facing) {
                self.wait_for_release();
                return;
            }
        }
        *self = Self::default();
    }

    /// On a ledge the tool fits that ledge's board. On the bank it
    /// can also pull a waiting board's temporary peg. One sustained
    /// press performs one operation, even when the head stays in reach.
    pub fn loft(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        if !self.tool_held(held, dt) {
            return;
        }
        let underfoot = pilot
            .snapshot(world)
            .and_then(|s| s.support)
            .map(|s| s.collider);
        if underfoot != Some(loft.ground) {
            let peg = if underfoot == Some(loft.deck.support) {
                loft.deck
            } else {
                loft.roof
            };
            self.plank(peg, pilot, world, facing, held, dt);
            return;
        }
        let deck = loft.stock_peg();
        let roof = loft.on_bank(loft.roof);
        // Store the deck first. A pilot at the other board can
        // then use the same tool without disturbing the first peg.
        let peg = if roof.floor_unpin_point(pilot, world, facing).is_some()
            || (deck.floor_unpin_point(pilot, world, facing).is_none()
                && deck.floor_point(pilot, world, facing).is_none())
        {
            roof
        } else {
            deck
        };
        if peg.anchored(world) {
            let (Some(head), Some(support)) = (
                peg.floor_unpin_point(pilot, world, facing),
                world.collider_body(peg.support),
            ) else {
                *self = Self::default();
                return;
            };
            self.start(Job::Withdraw(peg.foot, peg.timber.body, support));
            if !self.press(head, dt) {
                return;
            }
            peg.unpin_floor(pilot, world, facing);
        } else {
            self.plank(peg, pilot, world, facing, held, dt);
            if !peg.anchored(world) {
                return;
            }
        }
        self.wait_for_release();
    }

    /// Drive the reachable guide peg, then clamp the nose board. The
    /// operator has to let go of the board before starting a press.
    pub fn work_launch(
        &mut self,
        cradle: LaunchCradle,
        jet: &Thruster,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        let _ = self.work_launch_with_press(cradle, jet, None, &[], pilot, world, facing, held, dt);
    }

    /// Same single-tool workflow as [`Self::work_launch`], plus mass-conserving
    /// fuel pressing whenever loose feedstock sits beside a [`PropellantTank`]
    /// with remaining capacity. Returns the consumed feedstock entity ID when
    /// a press completes.
    #[allow(clippy::too_many_arguments)]
    pub fn work_launch_with_press(
        &mut self,
        cradle: LaunchCradle,
        jet: &Thruster,
        mut tank: Option<&mut PropellantTank>,
        feedstock: &[LooseWood],
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) -> Option<PhysicsId> {
        if !self.tool_held(held, dt) {
            return None;
        }
        let peg = cradle
            .guides
            .into_iter()
            .filter_map(|peg| {
                Some((
                    peg,
                    world.collider_body(peg.support)?,
                    peg.fastening_point(pilot, world, facing)?,
                ))
            })
            .min_by_key(|(peg, _, _)| peg.foot);
        if let Some((peg, support, hand)) = peg {
            self.start(Job::Board(peg.foot, peg.timber.body, support));
            if !self.press(hand, dt) {
                return None;
            }
            if peg.fasten(pilot, world, facing) {
                self.wait_for_release();
                return None;
            }
        } else if let Some(tank) = tank.as_deref_mut()
            && let Some((index, hand)) =
                (FuelPress { feedstock }).candidate(tank, pilot, world, facing)
        {
            self.start(Job::PressFuel(tank.body(), feedstock[index].body));
            if !self.press(hand, dt) {
                return None;
            }
            if let Some(consumed) = (FuelPress { feedstock }).press(tank, pilot, world, facing) {
                self.wait_for_release();
                return Some(consumed);
            }
        } else if let Some((point, spec)) = cradle.fit(pilot, world, jet, facing) {
            self.start(Job::Nose(cradle.clamp, spec.root_body, spec.body));
            if !self.press(point, dt) {
                return None;
            }
            if world.insert_connection(cradle.clamp, spec).is_ok() {
                self.wait_for_release();
                return None;
            }
        } else if let Some((head, spec)) = cradle.tie(pilot, world, jet, facing) {
            let id = cradle.restraint;
            let pull = cradle.restrained(world);
            self.start(if pull {
                Job::Withdraw(id, spec.body, spec.root_body)
            } else {
                Job::Board(id, spec.body, spec.root_body)
            });
            if !self.press(head, dt) {
                return None;
            }
            let finished = if pull {
                world.remove_connection(id)
            } else {
                world.insert_connection(id, spec).is_ok()
            };
            if finished {
                self.wait_for_release();
                return None;
            }
        }
        *self = Self::default();
        None
    }

    /// Single-tool workflow for [`HeavyLaunchPad`]: lock the crawler sled over
    /// the exhaust pit, clamp the heavy tank onto the booster nose, press
    /// workshop blocks into live propellant, or latch the pilot harness while
    /// standing on the tank's crew deck. Returns the consumed feedstock entity
    /// ID when a fuel press completes.
    #[allow(clippy::too_many_arguments)]
    pub fn work_heavy_launch(
        &mut self,
        pad: HeavyLaunchPad,
        booster: &Thruster,
        tank: &mut PropellantTank,
        feedstock: &[LooseWood],
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) -> Option<PhysicsId> {
        if !self.tool_held(held, dt) {
            return None;
        }
        if let Some((hand, spec)) = pad.lock_fit(pilot, world, booster, facing) {
            self.start(Job::LockSled(pad.sled_lock, spec.body, spec.root_body));
            if !self.press(hand, dt) {
                return None;
            }
            if world.insert_connection(pad.sled_lock, spec).is_ok() {
                self.wait_for_release();
                return None;
            }
        } else if let Some((hand, spec)) = pad.clamp_fit(pilot, world, booster, tank, facing) {
            self.start(Job::Nose(pad.clamp, spec.root_body, spec.body));
            if !self.press(hand, dt) {
                return None;
            }
            if world.insert_connection(pad.clamp, spec).is_ok() {
                self.wait_for_release();
                return None;
            }
        } else if let Some((index, hand)) =
            (FuelPress { feedstock }).candidate(tank, pilot, world, facing)
        {
            self.start(Job::PressFuel(tank.body(), feedstock[index].body));
            if !self.press(hand, dt) {
                return None;
            }
            if let Some(consumed) = (FuelPress { feedstock }).press(tank, pilot, world, facing) {
                self.wait_for_release();
                return Some(consumed);
            }
        } else if let Some((hand, spec)) =
            pad.payload_clamp_fit(pilot, world, booster, tank, facing)
        {
            let clamp = pad.payload.unwrap().clamp;
            self.start(Job::PayloadClamp(clamp, spec.root_body, spec.body));
            if !self.press(hand, dt) {
                return None;
            }
            if world.insert_connection(clamp, spec).is_ok() {
                self.wait_for_release();
                return None;
            }
        } else if let Some((hand, spec)) = pad.harness_fit(pilot, world, booster, tank) {
            self.start(Job::Harness(pad.harness, spec.root_body, spec.body));
            if !self.press(hand, dt) {
                return None;
            }
            if world.insert_connection(pad.harness, spec).is_ok() {
                if pilot.attach_harness(world, pad.harness) {
                    self.wait_for_release();
                    return None;
                }
                world.remove_connection(pad.harness);
            }
        }
        *self = Self::default();
        None
    }

    /// Assemble a test stand from loose parts, then work the mill.
    /// The latch transfers the casing directly between clamp and hand.
    /// Keep it closed until the pilot releases the button again.
    pub fn work_stand(
        &mut self,
        mill: MillView<'_>,
        pilot: &mut SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) -> bool {
        if !self.tool_held(held, dt) {
            return false;
        }
        let stand = mill.stand;
        if stand.clamped(world, mill.jet) {
            if stand.unmount(pilot, world, mill.jet, facing) {
                self.wait_for_release();
                return false;
            }
            return self.work_mill(mill, pilot, world, facing, held, dt);
        }
        if stand.anchored(world) {
            if stand.mount(pilot, world, mill.jet)
                || stand.mount_low(pilot, world, mill.jet, facing)
            {
                self.wait_for_release();
            } else {
                *self = Self::default();
            }
        } else if let (Some(hand), Some(support)) = (
            stand.fastening_point(pilot, world, facing),
            world.collider_body(stand.support),
        ) {
            self.start(Job::MillPeg {
                block: stand.timber.body,
                foot: stand.foot,
                clamp: stand.clamp,
                support,
                withdraw: false,
            });
            if self.press(hand, dt) && stand.fasten(pilot, world, facing) {
                self.wait_for_release();
            }
        } else {
            *self = Self::default();
        }
        false
    }

    /// The tool at the nozzle signals a finished cut to the host,
    /// which supplies the new wood's identity. At the bare end of
    /// the block it fits or withdraws a peg without moving the clamp.
    pub fn work_mill(
        &mut self,
        mill: MillView<'_>,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) -> bool {
        if !self.tool_held(held, dt) {
            return false;
        }
        let stand = mill.stand;
        if !mill.full()
            && let Some(point) = stand.sawing_point(pilot, world, mill.jet, facing, PlankCut::Floor)
        {
            self.start(Job::Cut(stand.timber.body));
            if !self.press(point, dt) {
                return false;
            }
            self.wait_for_release();
            return true;
        }
        let withdraw = stand.anchored(world);
        let Some(support) = world.collider_body(stand.support) else {
            *self = Self::default();
            return false;
        };
        self.start(Job::MillPeg {
            block: stand.timber.body,
            foot: stand.foot,
            clamp: stand.clamp,
            support,
            withdraw,
        });
        if withdraw {
            if stand.mill_stance(pilot, world, mill.jet).is_some()
                && let Some(head) = stand.unpinning_point(pilot, world, facing)
            {
                if self.press(head, dt) {
                    if stand.unpin(pilot, world, facing) {
                        self.wait_for_release();
                    } else {
                        *self = Self::default();
                    }
                }
                return false;
            }
        } else if let Some((hand, anchor)) = stand.mill_fit(pilot, world, mill.jet, facing) {
            if self.press(hand, dt) {
                if world.insert_anchor(stand.foot, anchor).is_ok() {
                    self.wait_for_release();
                } else {
                    *self = Self::default();
                }
            }
            return false;
        }
        *self = Self::default();
        false
    }

    /// Both ends of the centre plank must stay put relative to the
    /// post for the whole press, including on moving ground.
    fn steady_seat(&mut self, stack: TimberStack, world: &PhysicsWorld) -> bool {
        let plank = stack.upper.middle;
        let Some(pose) = world.motion(plank.body) else {
            return false;
        };
        let dx = roof::along(plank, pose.angle) * (roof::length(plank) * 0.5);
        let [Some(a), Some(b)] = [pose.position - dx, pose.position + dx]
            .map(|p| world.world_point_to_body(stack.lower.body, p))
        else {
            return false;
        };
        let [start, end] = *self.seat.get_or_insert([a, b]);
        a.distance_to(start) <= GAP && b.distance_to(end) <= GAP
    }

    /// The floor carries the pilot while it braces the other side of
    /// the post. Never drill a second time at this end.
    fn brace_point(
        &self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<(JointId, BraceHole, Vec2, AnchorSpec)> {
        let id = site.inside_foot?;
        let floor = site.floor?;
        if world.connection(id).is_some()
            || world
                .joints_on(site.base.timber.body)
                .any(|j| j != site.base.foot && j != site.wall_joint)
        {
            return None;
        }
        // Keep the current hole while it fits. If the post rocks away,
        // a different hole is a fresh job with its own full second.
        use BraceHole::{Inset, Wide};
        let order = match self.job {
            Some(Job::Brace(pin, Inset)) if pin == id => [Inset, Wide],
            _ => [Wide, Inset],
        };
        order.into_iter().find_map(|hole| {
            let (hand, anchor) = site.base.inside_fit(floor, pilot, world, facing, hole)?;
            Some((id, hole, hand, anchor))
        })
    }

    /// A reversible start to a shelter. A second press can pull the
    /// exposed peg while the base is still bare. Once loaded, the same
    /// control fits the next seam as usual.
    pub fn work_shelter(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        if !self.tool_held(held, dt) {
            return;
        }
        let peg = site.base;
        let anchored = peg.anchored(world);
        if anchored
            && let Some(head) = peg.unpinning_point(pilot, world, facing)
            && let Some(support) = world.collider_body(peg.support)
        {
            self.start(Job::Withdraw(peg.foot, peg.timber.body, support));
            if self.press(head, dt) {
                world.remove_connection(peg.foot);
                self.wait_for_release();
            }
            return;
        }
        self.apply(site, pilot, world, facing, true, dt);
        if !anchored && peg.anchored(world) {
            self.wait_for_release();
        }
    }

    pub fn apply(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        if !held || dt <= 0. || !dt.is_finite() {
            *self = Self::default();
            return;
        }
        if site.intact(world) {
            if let Some((id, hole, hand, anchor)) = self.brace_point(site, pilot, world, facing) {
                self.start(Job::Brace(id, hole));
                if !self.press(hand, dt) {
                    return;
                }
                let _ = world.insert_anchor(id, anchor);
            }
            *self = Self::default();
            return;
        }
        let anchored = site.base.anchored(world);
        if !anchored && site.standing_roof(world) {
            if let Some((hand, spec)) = site.base.refit(pilot, world, facing, site.wall_joint) {
                self.start(Job::Pin(site.base.foot));
                if !self.press(hand, dt) {
                    return;
                }
                let _ = world.insert_anchor(site.base.foot, spec);
            }
            *self = Self::default();
            return;
        }
        let wall = site.wall_up(world);
        let (stack, seam) = site.layer(wall);
        let floor = site.floor.filter(|_| wall && !site.floor_down(world));
        let end = site
            .roof
            .next_end(world)
            .filter(|_| wall && site.floor_down(world));
        let (joint, hand) = if let Some(end) = end {
            (
                end.seam,
                site.roof
                    .splicing_point(pilot, world, site.base.support, facing),
            )
        } else if let Some(board) = floor {
            (board.foot, site.floor_point(board, pilot, world, facing))
        } else if anchored {
            (seam, stack.fitting_point(pilot, world, facing))
        } else {
            (
                site.base.foot,
                site.base.fastening_point(pilot, world, facing),
            )
        };
        let Some(hand) = hand else {
            *self = Self::default();
            return;
        };
        self.start(Job::Pin(joint));
        if joint == site.roof_joint && site.roof.ends.is_some() && !self.steady_seat(stack, world) {
            *self = Self::default();
            return;
        }
        if self.press(hand, dt) {
            if end.is_some() {
                site.roof.splice(pilot, world, site.base.support, facing);
            } else if let Some(board) = floor {
                board.fasten_floor(pilot, world, facing);
            } else if anchored {
                if !stack.fasten(pilot, world, facing, seam) && self.seat.is_some() {
                    // Hold the fit for a quiet instant. Any loss of
                    // contact, reach or alignment still cancels it.
                    self.elapsed = f64::from(Self::PRESS_SECONDS);
                    return;
                }
            } else {
                site.base.fasten(pilot, world, facing);
            }
            *self = Self::default();
        }
    }
}

impl ShelterBuilder {
    /// Nudge the upper block flush with a slow walk. A recessed top
    /// block puts the roof seam out of reach on a moving board.
    pub(super) fn align_wall(&mut self, v: &SiteView, raised: bool) -> f32 {
        let flush = if self.alignment > 0. && raised {
            0.01
        } else {
            0.03
        };
        if v.wall.x * self.alignment > flush {
            -0.075 * self.alignment * v.side
        } else {
            self.begin(Fit);
            0.
        }
    }

    /// The suit must be stationary for the full second of work.
    /// On a moving board, start a little closer to the wall so the
    /// hand is still in reach as the boots drift back.
    pub(super) fn fit_roof(
        &mut self,
        v: &SiteView,
        inside: f32,
        spec: SpacelingSpec,
        facing: f32,
        reachable: bool,
    ) -> HandAction {
        let target = inside + 0.5 * v.trim.max(0.) * spec.walk_speed;
        let close = v.here.x >= target - 0.005;
        if v.deck.is_none() {
            if reachable || (v.there(inside) && facing * v.side > 0.) {
                return HandAction::default();
            }
        } else if (close || self.steady > 0.) && reachable {
            self.steady = self.elapsed;
            return HandAction::default();
        }
        self.steady = 0.;
        self.aim(v, target, spec.half_height() + v.deck_height);
        if close && facing * v.side < 0. {
            HandAction {
                walk: v.side * 0.015,
                ..Default::default()
            }
        } else {
            v.walk(target)
        }
    }
}
