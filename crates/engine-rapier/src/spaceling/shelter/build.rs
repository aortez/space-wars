//! Raise a wall, lay an optional floor and draw a beam across the top.
//! The host supplies loose stock on an open site and runs the hand and suit
//! controls. Only the empty-handed fastening operations change a joint.
use super::super::{
    SpacelingAssembly, SpacelingSnapshot, SpacelingSpec,
    grip::{HAND_OFFSET, HandAction, REACH},
    jetpack::{self, Carry, JetpackSnapshot},
    joinery::{BraceHole, PlankCut, TimberBeam, TimberPeg, TimberStack},
    right,
};
use crate::{
    navigation::NavigationGoal,
    tree::LooseWood,
    world::{ColliderId, ColliderRole, JointId, PhysicsWorld},
};
use engine_core::Vec2;

mod fastening;
mod flight;
mod floor;
mod refuge;
mod roof;
pub mod stock;
pub use fastening::Fastening;

/// Half extents in the timber frame, before standing the base upright
/// and laying the board flat. Both come from half-metre square stock.
pub const RAISED_BASE_HALF: Vec2 = Vec2::new(0.5625 / 2., 0.25);
pub const FLOORBOARD_HALF: Vec2 = Vec2::new(PlankCut::Floor.thickness() / 2., 0.25);

/// The first log marks the site. The other block and the branch start
/// on opposite sides. Leave a landing between the branch and the board.
#[derive(Clone, Copy, Debug)]
pub struct ShelterSite {
    pub base: TimberPeg,
    pub floor: Option<TimberPeg>,
    pub block: LooseWood,
    pub roof: TimberBeam,
    pub wall_joint: JointId,
    pub roof_joint: JointId,
    /// An optional second ground pin, driven from the floor after the
    /// pilot has checked the door. The shelter is usable before this.
    pub inside_foot: Option<JointId>,
}

impl ShelterSite {
    pub fn pins(self) -> impl Iterator<Item = JointId> {
        [self.base.foot, self.wall_joint]
            .into_iter()
            .chain(self.floor.map(|board| board.foot))
            .chain(self.roof.ends.into_iter().flatten().map(|end| end.seam))
            .chain([self.roof_joint])
            .chain(self.inside_foot)
    }

    fn layer(self, roof: bool) -> (TimberStack, JointId) {
        if roof {
            (
                TimberStack {
                    lower: self.block,
                    upper: self.roof,
                    support: self.wall_joint,
                },
                self.roof_joint,
            )
        } else {
            (
                TimberStack {
                    lower: self.base.timber,
                    upper: self.block.into(),
                    support: self.base.foot,
                },
                self.wall_joint,
            )
        }
    }

    pub fn wall_up(self, world: &PhysicsWorld) -> bool {
        let (wall, id) = self.layer(false);
        self.base.anchored(world) && wall.secured(world, id)
    }

    fn roof_up(self, world: &PhysicsWorld) -> bool {
        let (roof, id) = self.layer(true);
        roof.secured(world, id)
    }

    pub fn intact(self, world: &PhysicsWorld) -> bool {
        self.wall_up(world) && self.floor_down(world) && self.roof_up(world)
    }

    pub fn reinforced(self, world: &PhysicsWorld) -> bool {
        self.inside_foot.is_some_and(|foot| {
            foot != self.base.foot
                && self.base.anchored(world)
                && TimberPeg { foot, ..self.base }.anchored(world)
        })
    }

    pub fn floor_down(self, world: &PhysicsWorld) -> bool {
        self.floor
            .is_none_or(|board| board.support == self.base.support && board.anchored(world))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum BuildStage {
    #[default]
    Peg,
    Cross,
    Approach,
    Grip,
    Lift,
    Lower,
    Pull,
    Land,
    GoAround,
    Align,
    Fit,
    Leave,
    Return,
    Inside,
    Evacuate,
    Outside,
    Stopped,
    CrossFloor,
    PushFloor,
    PinFloor,
    CrossStock,
    PushStock,
    Mount,
    Splice,
    CrossBase,
    Brace,
    SeekAir,
    Reanchor,
}

use BuildStage::*;

/// Coordinates follow the footing. Positive X points toward the second
/// block, so the whole operation can be mirrored without changing inputs.
struct SiteView {
    origin: Vec2,
    out: Vec2,
    up: Vec2,
    side: f32,
    here: Vec2,
    wall: Vec2,
    base_size: Vec2,
    load: Vec2,
    half_length: f32,
    thickness: f32,
    spliced: bool,
    drag: f32,
    velocity: Vec2,
    spin: f32,
    suit: SpacelingSnapshot,
    pack: JetpackSnapshot,
    on_ground: bool,
    deck: Option<ColliderId>,
    deck_height: f32,
    trim: f32,
}

impl SiteView {
    /// Height above the standard half-metre footing for both lifts.
    fn rise(&self) -> f32 {
        self.base_size.y - 0.50
    }

    fn floor(&self) -> bool {
        self.on_ground
            || self
                .suit
                .support
                .is_some_and(|s| Some(s.collider) == self.deck)
    }

    fn walk(&self, to: f32) -> HandAction {
        // Slow down a little to step over the board's edge.
        let pace = if self.deck.is_some() { 0.19 } else { 0.22 };
        HandAction {
            walk: self.side * ((to - self.here.x) * 1.45 + self.trim).clamp(-pace, pace),
            ..Default::default()
        }
    }

    fn there(&self, x: f32) -> bool {
        // The target follows the footing. The pinned board can slip
        // a little under boots that are keeping pace with the target.
        let speed = if self
            .suit
            .support
            .is_some_and(|s| Some(s.collider) == self.deck)
        {
            (self.suit.motion.linear_velocity - self.velocity).dot(self.out)
        } else {
            self.suit.relative_speed
        };
        self.floor() && (self.here.x - x).abs() < 0.005 && speed.abs() < 0.05
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShelterBuilder {
    stage: BuildStage,
    elapsed: f32,
    steady: f32,
    airborne: bool,
    roof: bool,
    // Footing-local origin and the direction to the first pickup.
    start: Option<(Vec2, f32)>,
    alignment: f32,
    setback: f32,
    eave_height: Option<f32>,
    goal: Option<NavigationGoal>,
}

impl ShelterBuilder {
    /// A pilot at the saw first needs to cross the yard to the base.
    pub fn from_mill() -> Self {
        Self {
            stage: CrossBase,
            ..Self::default()
        }
    }

    /// A floor may change physical frames under an intact footing.
    /// Keep the door direction and the measured eave height.
    pub fn follow_support(&mut self, base: TimberPeg, world: &PhysicsWorld) -> Option<()> {
        let (_, side) = self.start?;
        let floor = world.collider_body(base.support)?;
        let post = world.motion(base.timber.body)?.position;
        let (foot, _) = world.nearest_boundary_point(base.support, post)?;
        self.start = Some((world.world_point_to_body(floor, foot)?, side));
        Some(())
    }

    pub fn stage(self) -> BuildStage {
        self.stage
    }

    pub fn building_roof(self) -> bool {
        self.roof
    }

    /// Hold the same fastening control available to a player. Walk to
    /// the seam first if the current hand cannot reach it.
    pub fn fasten_held(&self) -> bool {
        matches!(self.stage, Peg | Fit | PinFloor | Splice | Brace | Reanchor)
            && self.goal.is_none()
    }

    pub fn goal(self) -> Option<NavigationGoal> {
        self.goal
    }

    fn begin(&mut self, stage: BuildStage) {
        self.stage = stage;
        self.elapsed = 0.;
        self.steady = 0.;
        self.airborne = false;
    }

    fn view(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> Option<SiteView> {
        let suit = pilot.snapshot(world)?;
        let pack = pilot.jetpack()?;
        let support = site.base.support;
        let floor = world.collider_body(support)?;
        let up = suit.up;
        let base = world.motion(site.base.timber.body)?.position;
        let block = world.motion(site.block.body)?.position;
        let branch = world.motion(site.roof.middle.body)?.position;
        let (point, side) = match self.start {
            Some(start) => start,
            None => {
                let (at, _) = world.nearest_boundary_point(support, base)?;
                // A yard can be pegged from inside, opposite the pickup.
                // Once the wall is up the roof stock marks the inside,
                // unless the roof is already mounted over the wall.
                // For a partially seated block prefer the inside stock
                // before falling back to the original peg.
                let base_width = site.base.size(world, up)?.x;
                let roof_is_inside = (branch - base).dot(right(up)).abs() >= base_width;
                let marker = if site.roof_up(world) {
                    if let Some(floor_peg) = site.floor
                        && let Some(floor_pos) =
                            world.motion(floor_peg.timber.body).map(|m| m.position)
                    {
                        base + (base - floor_pos)
                    } else if let Some(ends) = site.roof.ends
                        && let Some(near_pos) = world.motion(ends[1].plank.body).map(|m| m.position)
                    {
                        base + (base - near_pos)
                    } else {
                        world.connection_pose(site.base.foot)?.0
                    }
                } else if site.wall_up(world) {
                    base + (base - branch)
                } else if site.base.anchored(world)
                    && (block - base).dot(right(up)).abs() < base_width
                {
                    if roof_is_inside {
                        base + (base - branch)
                    } else {
                        world.connection_pose(site.base.foot)?.0
                    }
                } else {
                    block
                };
                let side = (marker - base).dot(right(up)).signum();
                let start = (world.world_point_to_body(floor, at)?, side);
                self.start = Some(start);
                start
            }
        };
        let origin = world.body_point_to_world(floor, point)?;
        let out = right(up) * side;
        let local = |p: Vec2| Vec2::new((p - origin).dot(out), (p - origin).dot(up));
        let timber = if self.roof {
            site.roof.middle
        } else {
            site.block
        };
        let velocity = world.velocity_at_point(floor, suit.motion.position)?;
        // Linear damping acts in the world frame. When the floor moves
        // toward the block, drag pulls the block away from the hand and
        // the hanging branch short of the wall on the return flight.
        let drag = if self.stage == Lift {
            world.damping(timber.body)?.0 * velocity.dot(out).max(0.)
        } else {
            0.
        };
        let board = site.floor.filter(|board| board.anchored(world));
        let deck =
            board.map(|board| ColliderId::new(board.timber.body.entity, ColliderRole::PRIMARY, 0));
        let deck_height = if let Some(board) = board {
            let center = world.motion(board.timber.body)?.position;
            local(center).y + board.size(world, up)?.y * 0.5
        } else {
            0.
        };
        // On a moving site the board's damping can make the boots
        // drift away from the wall. Counter that slip without turning
        // an empty hand away from the seam.
        let trim = if let Some(boots) = suit.support.filter(|c| Some(c.collider) == deck) {
            let slip = world.velocity_at_point(floor, boots.position)? - boots.velocity;
            (slip.dot(out) / pilot.spec().walk_speed).clamp(-0.01, 0.01)
        } else {
            0.
        };
        Some(SiteView {
            origin,
            out,
            up,
            side,
            // Crossing a collider seam on a single rigid floor is still walking on it.
            on_ground: suit
                .support
                .is_some_and(|c| world.collider_body(c.collider) == Some(floor)),
            deck,
            deck_height,
            trim,
            suit,
            pack,
            here: local(suit.motion.position),
            wall: local(block),
            base_size: site.base.size(world, up)?,
            load: local(if self.roof { branch } else { block }),
            half_length: if self.roof {
                site.roof.half_span()
            } else {
                timber.half.x
            },
            thickness: 2. * timber.half.x.min(timber.half.y),
            spliced: self.roof && site.roof.ends.is_some(),
            drag,
            velocity,
            spin: world.motion(floor)?.angular_velocity,
        })
    }

    fn aim(&mut self, v: &SiteView, x: f32, height: f32) -> NavigationGoal {
        let id = self.stage as u64 + if self.roof { 32 } else { 0 };
        let point = v.origin + v.out * x + v.up * height;
        let delta = point - v.suit.motion.position;
        let velocity = v.velocity + Vec2::new(-delta.y, delta.x) * v.spin;
        let goal = NavigationGoal::target(id, point, velocity);
        self.goal = Some(goal);
        goal
    }

    /// Call before applying controls. A lost load, lost footing or stale
    /// inventory ends this attempt. Release a held piece once on abort.
    pub fn decide(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        if self.stage == Stopped || dt <= 0. || !dt.is_finite() {
            return HandAction::default();
        }
        self.elapsed += dt;
        self.goal = None;
        let holding = pilot.grip(world);
        let stop = |job: &mut Self| {
            job.begin(Stopped);
            HandAction {
                toggle: holding.is_some(),
                ..Default::default()
            }
        };
        if matches!(
            self.stage,
            Leave | Return | Brace | Inside | Evacuate | Outside | Reanchor
        ) && pilot.is_swimming()
        {
            self.begin(SeekAir);
        } else if matches!(self.stage, Leave | Return | Brace | Inside | Reanchor)
            && self.unsafe_roof(site, pilot, world)
        {
            self.begin(Evacuate);
        }
        if self.stage == Outside {
            if !site.falling_timber(pilot, world) {
                return HandAction::default();
            }
            self.setback += 2. * site.roof.half_span();
            self.begin(Evacuate);
        }
        if matches!(self.stage, Evacuate | SeekAir) {
            return self
                .retreat(site, pilot, world, dt)
                .unwrap_or_else(|| stop(self));
        }
        let Some(v) = self.view(site, pilot, world) else {
            return stop(self);
        };
        if v.suit.needs_get_up()
            || v.suit.swimming
            || (self.stage != Inside && self.elapsed > 8.)
            || (!matches!(self.stage, Peg | CrossBase | Reanchor) && !site.base.anchored(world))
            || (self.roof && self.stage != Reanchor && !site.wall_up(world))
        {
            return stop(self);
        }
        let (layer, seam) = site.layer(self.roof);
        let piece = ColliderId::new(layer.upper.handle().body.entity, ColliderRole::PRIMARY, 0);
        let loaded = matches!(self.stage, Grip | Lift | Lower | Pull);
        if holding.map(|g| g.collider) != loaded.then_some(piece) {
            return stop(self);
        }
        let mut input = HandAction::default();
        let floor = pilot.spec().half_height();
        if matches!(self.stage, CrossFloor | PushFloor | PinFloor) {
            return self
                .lay_floor(&v, site, world, facing, pilot.spec())
                .unwrap_or_else(|| stop(self));
        }
        if self.roof && !site.floor_down(world) {
            return stop(self);
        }
        if matches!(self.stage, CrossStock | PushStock | Mount | Splice) {
            return self
                .assemble_beam(&v, site.roof, world, facing, pilot.spec(), dt)
                .unwrap_or_else(|| stop(self));
        }
        if self.roof && !site.roof.intact(world) {
            return stop(self);
        }
        let back = if self.roof { -1. } else { 1. };
        // Come close enough to take the top face of a thin plank.
        // From farther away the hand can only see its very corner.
        let reach = if v.spliced {
            pilot.spec().radius
        } else {
            HAND_OFFSET + 0.01
        };
        let pickup = v.load.x + back * (v.half_length + reach);
        let inside = v.wall.x - 0.46;
        match self.stage {
            Reanchor => {
                if site.intact(world) {
                    self.begin(Return);
                } else if !v.floor() {
                    return stop(self);
                } else if site
                    .base
                    .refit(pilot, world, facing, site.wall_joint)
                    .is_none()
                {
                    self.aim(&v, inside, floor);
                    if facing * v.side < 0. && v.there(inside) {
                        input.walk = 0.02 * v.side;
                    } else {
                        return v.walk(inside);
                    }
                }
            }
            CrossBase => return self.cross(&v, v.base_size.x * 0.5 + 0.38, floor),
            Peg => {
                if site.base.anchored(world) {
                    self.roof = site.wall_up(world);
                    self.begin(if site.intact(world) {
                        Return
                    } else if self.roof {
                        site.roof_stage(world)
                    } else if v.wall.y > 0.60 && v.wall.x.abs() < 0.25 {
                        Land
                    } else {
                        Cross
                    });
                } else if facing * v.side > 0. {
                    self.aim(&v, 0., floor);
                    input.walk = -v.side * 0.02;
                }
            }
            Cross | GoAround => {
                let target = if self.stage == GoAround {
                    // Land between the wall and the loose board.
                    if site.floor.is_some() { -0.57 } else { -0.74 }
                } else {
                    pickup
                };
                return self.cross(&v, target, floor);
            }
            Approach => {
                self.aim(&v, pickup, floor);
                // The last plank can tilt slightly as the floor carries
                // it. If the corner hides its top face, inch forward until
                // the shoulder clears the corner or the toe meets it.
                let edging = v.spliced
                    && self.steady >= 0.5
                    && v.floor()
                    && (-0.005..=0.025).contains(&(v.here.x - pickup));
                if !(edging || v.there(pickup)) || v.suit.energy < 0.999 {
                    self.steady = 0.;
                    return v.walk(pickup);
                }
                if facing * v.side * back > 0. {
                    input.walk = -0.02 * back * v.side;
                    return input;
                }
                self.steady += dt;
                if self.steady >= 0.5 {
                    let Some(mass) = layer.upper.lift_mass(world) else {
                        return stop(self);
                    };
                    if !Carry::can_lift(mass, crate::SURFACE_GRAVITY) {
                        return stop(self);
                    }
                    if pilot.grip_point(world, piece, facing).is_none() {
                        if !v.spliced {
                            return stop(self);
                        }
                        if self.steady > 0.6 {
                            input.walk = v.side * 0.02;
                        }
                        return input;
                    }
                    self.begin(Grip);
                    input.toggle = true;
                }
            }
            Grip => {
                if v.floor() && v.suit.relative_speed.abs() < 0.12 && self.elapsed >= 0.55 {
                    self.begin(Lift);
                    input.jump_held = true;
                }
            }
            Lift | Lower | Pull => {
                if v.floor() || v.suit.energy <= 0. {
                    return stop(self);
                }
                if self.roof {
                    let Some(tip) = holding.and_then(|grip| site.roof.tip(world, grip.point))
                    else {
                        return stop(self);
                    };
                    let delta = tip - v.origin;
                    let tip = Vec2::new(delta.dot(v.out), delta.dot(v.up));
                    return self.fly_branch(&v, tip);
                }
                return self.fly_block(&v);
            }
            Land => {
                if !v.floor() {
                    return self.land(&v);
                }
                if self.roof {
                    self.begin(Fit);
                } else if v.wall.y < 0.60 {
                    return stop(self);
                } else if self.elapsed >= 1.
                    && v.wall.y < 0.78 + v.rise()
                    && world
                        .motion(site.block.body)
                        .is_some_and(|block| (block.angular_velocity - v.spin).abs() < 0.35)
                {
                    // A leaning post can hide a flush seam from the
                    // other side. Use this side if it already fits.
                    self.alignment = if v.wall.x.abs() <= 0.03
                        && layer.fitting_point(pilot, world, -v.side).is_some()
                    {
                        1.
                    } else {
                        v.wall.x.signum()
                    };
                    self.begin(if self.alignment < 0. { GoAround } else { Align });
                }
            }
            Align => {
                if !v.floor() || v.wall.y < 0.60 {
                    return stop(self);
                }
                input.walk = self.align_wall(&v, site.floor.is_some());
            }
            Fit => {
                if layer.secured(world, seam) {
                    if self.roof {
                        self.begin(Leave);
                    } else {
                        self.roof = true;
                        self.begin(site.roof_stage(world));
                    }
                } else if self.roof {
                    let reachable = layer.fitting_point(pilot, world, facing).is_some();
                    return self.fit_roof(&v, inside, pilot.spec(), facing, reachable);
                } else if facing * v.side * v.here.x > 0. {
                    // After going around, an already aligned block
                    // needs no push. Turn back to face its seam.
                    self.aim(&v, v.wall.x, floor);
                    input.walk = -v.side * v.here.x.signum() * 0.025;
                }
            }
            Leave | Return | Inside => {
                return self.check_door(&v, site, world, inside, pilot.spec());
            }
            Brace => return self.brace(&v, site, pilot, world, facing),
            Evacuate | SeekAir | Outside | Stopped | CrossFloor | PushFloor | PinFloor
            | CrossStock | PushStock | Mount | Splice => unreachable!(),
        }
        input
    }
}
