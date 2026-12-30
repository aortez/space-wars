//! Autonomous Tier-2 crewed heavy launch controller: rolls the unliftable
//! 135 kg booster across the excavated exhaust pit on its crawler sled, locks
//! the sled, mounts and clamps the 45 kg heavy tank, hauls and presses two
//! 75 kg workshop blocks into live propellant, climbs onto the tank's crew
//! deck, bolts the structural pilot harness, and rides the 14.4 kN burn off
//! the pad using only ordinary 60 Hz player controls.
use super::super::{
    SpacelingAssembly,
    grip::HandAction,
    joinery::{
        FEED_RANGE, FuelPress, HeavyLaunchPad, ground_root,
        heavy_launch::{GANTRY_DECK_EDGE_X, SLED_DECK_HEIGHT, SLED_OUTER_HALF},
    },
    right,
};
use crate::{
    thruster::{PropellantTank, Thruster, ThrusterSpec},
    tree::LooseWood,
    world::{BodyKind, ColliderId, ColliderRole, PhysicsId, PhysicsWorld},
};
use engine_core::Vec2;

/// Live snapshot of the heavy launch pad passed to [`CrewLauncher::decide`]
/// and [`CrewLauncher::resume`] each tick.
#[derive(Clone, Copy)]
pub struct CrewLaunchView<'a> {
    pub pad: HeavyLaunchPad,
    pub booster: &'a Thruster,
    pub tank: &'a PropellantTank,
    pub feedstock: &'a [LooseWood],
    pub airborne: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrewLaunchStage {
    #[default]
    ApproachSled,
    GripSled,
    RollSled,
    LockSled,
    ClimbGantry,
    GripTank,
    SeatTank,
    ClampTank,
    FetchBlock,
    CarryBlock,
    PressBlock,
    BoardTank,
    LatchHarness,
    Ignite,
    Launched,
    Stopped,
}

use CrewLaunchStage::*;

const STAGE_TIMEOUT: f32 = 16.0;
const RELEASE_COOLDOWN: f32 = 0.08;

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CrewLauncher {
    stage: CrewLaunchStage,
    tool: bool,
    fire: bool,
    prev_jump: bool,
    elapsed: f32,
    settle: f32,
    cooldown: f32,
    grip_wait: f32,
    crosswind_seat_assist: bool,
    boulder_clear_assist: bool,
    seat_bias: f32,
    target_block: Option<PhysicsId>,
}

struct HeavyPadFrame {
    origin: Vec2,
    up: Vec2,
    to_right: Vec2,
    side: f32,
    deck_top_y: f32,
    deck_left_x: f32,
    deck_right_x: f32,
    sled_x: f32,
    booster_x: f32,
    tank_x: f32,
    tank_top_y: f32,
    harness_collider: ColliderId,
    harness_x: f32,
    harness_top_y: f32,
}

impl HeavyPadFrame {
    fn read(view: CrewLaunchView<'_>, world: &PhysicsWorld) -> Option<Self> {
        let deck_pose = world.motion(view.pad.gantry_deck.body)?;
        let sled_pose = world.motion(view.pad.sled.body())?;
        let booster_pose = world.motion(view.booster.body())?;
        let tank_pose = world.motion(view.tank.body())?;
        let sill = world.collider_body(view.pad.sled_support)?;
        let ground = ground_root(world, sill);
        if world.body_kind(ground) == Some(BodyKind::Dynamic)
            || ground_root(world, view.pad.gantry_deck.body) != ground
        {
            return None;
        }
        let up = Vec2::Y.rotate_radians(deck_pose.angle);
        let across = right(up);
        let side = (sled_pose.position - deck_pose.position)
            .dot(across)
            .signum();
        if side == 0.0 {
            return None;
        }
        let to_right = across * side;
        let deck_half_w = view.pad.gantry_deck.half.x;
        let deck_half_h = view.pad.gantry_deck.half.y;
        let deck_top_y = SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;
        // Origin lies at the center of the exhaust pit flush with the rail sills.
        let pit_at_deck_top =
            deck_pose.position + to_right * (deck_half_w + GANTRY_DECK_EDGE_X) + up * deck_half_h;
        let origin = pit_at_deck_top - up * deck_top_y;
        let local_x = |p: Vec2| (p - origin).dot(to_right);
        let local_y = |p: Vec2| (p - origin).dot(up);
        let tank_y = local_y(tank_pose.position);
        let tank_x = local_x(tank_pose.position);
        let tank_top_y = tank_y + view.tank.spec().half.x;
        let (harness_collider, harness_x, harness_top_y) = if let Some(stage) = view.pad.payload
            && view.pad.payload_mounted(world, view.tank)
            && let Some(core_pose) = world.motion(stage.body.body)
        {
            (
                stage.collider(),
                local_x(core_pose.position),
                local_y(core_pose.position) + stage.body.half.y,
            )
        } else {
            (view.tank.collider(), tank_x, tank_top_y)
        };
        Some(Self {
            origin,
            up,
            to_right,
            side,
            deck_top_y,
            deck_left_x: -GANTRY_DECK_EDGE_X - 2.0 * deck_half_w,
            deck_right_x: -GANTRY_DECK_EDGE_X,
            sled_x: local_x(sled_pose.position),
            booster_x: local_x(booster_pose.position),
            tank_x,
            tank_top_y,
            harness_collider,
            harness_x,
            harness_top_y,
        })
    }

    fn local(&self, world_pos: Vec2) -> Vec2 {
        let d = world_pos - self.origin;
        Vec2::new(d.dot(self.to_right), d.dot(self.up))
    }

    fn walk_to(&self, here_x: f32, target_x: f32, max_speed: f32) -> f32 {
        let err = target_x - here_x;
        if err.abs() <= 0.015 {
            0.0
        } else {
            (err * 3.0).clamp(-max_speed, max_speed) * self.side
        }
    }

    fn on_deck_feedstock(&self, loc: Vec2) -> bool {
        loc.y >= self.deck_top_y - 0.08
            && loc.x >= self.deck_left_x - 0.25
            && loc.x <= self.deck_right_x + 0.15
    }

    /// Leftmost dynamic feedstock block resting on the gantry deck between the
    /// spaceling and the unmounted dry tank (or crowding the tank's left face).
    fn blocking_feedstock_left_of_tank(
        &self,
        view: CrewLaunchView<'_>,
        world: &PhysicsWorld,
        here_x: f32,
    ) -> Option<(LooseWood, Vec2)> {
        view.feedstock
            .iter()
            .filter_map(|&piece| {
                if world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                    || world.joints_on(piece.body).next().is_some()
                {
                    return None;
                }
                let pos = world.motion(piece.body)?.position;
                let loc = self.local(pos);
                let elevated = loc.y >= self.deck_top_y - 0.08
                    && loc.x >= self.deck_left_x - 0.25
                    && loc.x <= self.booster_x + 0.45;
                if !elevated {
                    return None;
                }
                let ahead_of_suit = loc.x > here_x + 0.08 && loc.x < self.tank_x + 0.05;
                ahead_of_suit.then_some((piece, loc))
            })
            .min_by(|(a, la), (b, lb)| {
                la.x.total_cmp(&lb.x)
                    .then_with(|| a.body.entity.cmp(&b.body.entity))
            })
    }

    /// Leftmost dynamic feedstock block resting on the gantry deck or atop the
    /// booster to the RIGHT of the unmounted dry tank (blocking `SeatTank`).
    fn blocking_feedstock_right_of_tank(
        &self,
        view: CrewLaunchView<'_>,
        world: &PhysicsWorld,
    ) -> Option<(LooseWood, Vec2)> {
        view.feedstock
            .iter()
            .filter_map(|&piece| {
                if world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                    || world.joints_on(piece.body).next().is_some()
                {
                    return None;
                }
                let pos = world.motion(piece.body)?.position;
                let loc = self.local(pos);
                let blocking = loc.y >= self.deck_top_y - 0.08
                    && loc.x > self.tank_x + 0.12
                    && loc.x <= self.booster_x + 0.45;
                blocking.then_some((piece, loc))
            })
            .min_by(|(a, la), (b, lb)| {
                la.x.total_cmp(&lb.x)
                    .then_with(|| a.body.entity.cmp(&b.body.entity))
            })
    }

    fn has_eligible_feedstock(&self, view: CrewLaunchView<'_>, world: &PhysicsWorld) -> bool {
        let room = view.tank.remaining_capacity();
        if room <= 1e-4 {
            return false;
        }
        view.feedstock.iter().any(|p| {
            world.body_kind(p.body) == Some(BodyKind::Dynamic)
                && world.joints_on(p.body).next().is_none()
                && world
                    .body_mass(p.body)
                    .is_some_and(|m| m.is_finite() && m > 0.0 && m <= room + 1e-5)
        })
    }

    fn nearest_feedstock(
        &self,
        view: CrewLaunchView<'_>,
        world: &PhysicsWorld,
    ) -> Option<(LooseWood, Vec2)> {
        let room = view.tank.remaining_capacity();
        if room <= 1e-4 {
            return None;
        }
        view.feedstock
            .iter()
            .filter_map(|&piece| {
                if world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                    || world.joints_on(piece.body).next().is_some()
                {
                    return None;
                }
                let mass = world.body_mass(piece.body)?;
                if !mass.is_finite() || mass <= 0.0 || mass > room + 1e-5 {
                    return None;
                }
                let pos = world.motion(piece.body)?.position;
                let loc = self.local(pos);
                Some((piece, loc))
            })
            // Prefer blocks already staged on the gantry deck over any stray
            // boulder fallen onto `RIGHT_SILL`, then pick the rightmost block.
            .max_by(|(a, la), (b, lb)| {
                self.on_deck_feedstock(*la)
                    .cmp(&self.on_deck_feedstock(*lb))
                    .then_with(|| la.x.total_cmp(&lb.x))
                    .then_with(|| b.body.entity.cmp(&a.body.entity))
            })
    }
}

impl CrewLauncher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enable tilt-compensated tank seating and post-release drift adaptation
    /// for live orbiting/windy planetary pads while keeping calm pads unchanged.
    pub fn set_crosswind_seat_assist(&mut self, enabled: bool) {
        self.crosswind_seat_assist = enabled;
        if !enabled {
            self.seat_bias = 0.0;
        }
    }

    /// Enable stalled deck-boulder clearance during `GripTank` / `SeatTank`
    /// for live Spacewars combat pads while keeping Clock pads bit-exact.
    pub fn set_boulder_clear_assist(&mut self, enabled: bool) {
        self.boulder_clear_assist = enabled;
    }

    /// Inspect live pad state and resume cleanly from any partial manual setup.
    pub fn resume(
        view: CrewLaunchView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
    ) -> Self {
        let mut me = Self::new();
        if view.airborne {
            let has_fuel = view.tank.fuel() > 0.0 || view.booster.remaining() > 0.0;
            me.stage = if has_fuel && view.pad.harnessed(pilot, world, view.tank) {
                Ignite
            } else {
                Launched
            };
            return me;
        }
        if !view.pad.pad_intact(world) {
            me.stage = Stopped;
            return me;
        }
        let Some(frame) = HeavyPadFrame::read(view, world) else {
            me.stage = Stopped;
            return me;
        };
        if view.pad.harnessed(pilot, world, view.tank) {
            me.stage = Ignite;
            return me;
        }
        if !view.pad.sled_locked(world) {
            if frame.sled_x <= 0.03 && view.booster.exhaust_clear(world) {
                me.stage = LockSled;
            } else if pilot
                .grip(world)
                .is_some_and(|g| view.pad.sled.is_collider(g.collider))
            {
                me.stage = RollSled;
            } else {
                me.stage = ApproachSled;
            }
            return me;
        }
        let on_gantry_or_tank = pilot.snapshot(world).is_some_and(|s| {
            let loc = frame.local(s.motion.position);
            s.support.is_some_and(|c| {
                c.collider == solid(view.pad.gantry_deck)
                    || c.collider == view.tank.collider()
                    || c.collider == frame.harness_collider
            }) || (loc.y > frame.deck_top_y + 0.25 && loc.x < frame.deck_right_x + 0.35)
        });
        if !on_gantry_or_tank {
            me.stage = ClimbGantry;
            return me;
        }
        if !view.pad.mounted(world, view.booster, view.tank) {
            if (frame.tank_x - frame.booster_x).abs() <= 0.015 {
                me.stage = ClampTank;
            } else if pilot
                .grip(world)
                .is_some_and(|g| g.collider == view.tank.collider())
            {
                me.stage = SeatTank;
            } else {
                me.stage = GripTank;
            }
            return me;
        }
        if frame.has_eligible_feedstock(view, world) {
            if pilot
                .grip(world)
                .is_some_and(|g| view.feedstock.iter().any(|p| solid(*p) == g.collider))
            {
                me.stage = CarryBlock;
            } else {
                me.stage = FetchBlock;
            }
            return me;
        }
        let on_tank = pilot
            .snapshot(world)
            .and_then(|s| s.support)
            .is_some_and(|c| c.collider == frame.harness_collider);
        me.stage = if on_tank { LatchHarness } else { BoardTank };
        me
    }

    pub fn stage(&self) -> CrewLaunchStage {
        self.stage
    }

    pub fn tool_held(&self) -> bool {
        self.tool
    }

    pub fn fire_held(&self) -> bool {
        self.fire
    }

    pub fn finished(&self) -> bool {
        matches!(self.stage, Launched | Stopped)
    }

    fn enter(&mut self, next: CrewLaunchStage) {
        self.stage = next;
        self.tool = false;
        self.fire = false;
        self.prev_jump = false;
        self.elapsed = 0.0;
        self.settle = 0.0;
        self.grip_wait = 0.0;
        self.cooldown = RELEASE_COOLDOWN;
    }

    fn jump_if(&mut self, want: bool, grounded: bool) -> bool {
        let out = want && !(grounded && self.prev_jump);
        self.prev_jump = out;
        out
    }

    fn stop(&mut self) -> HandAction {
        self.stage = Stopped;
        self.tool = false;
        self.fire = false;
        self.prev_jump = false;
        HandAction::default()
    }

    /// Produce one 60 Hz on-foot hand/tool/valve control packet from the live
    /// physics world without any privileged world mutations.
    pub fn decide(
        &mut self,
        view: CrewLaunchView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        let was_tool = self.tool;
        self.tool = false;
        self.fire = false;
        if !dt.is_finite() || dt <= 0.0 {
            return HandAction::default();
        }
        if matches!(self.stage, Launched | Stopped) {
            return HandAction::default();
        }
        if view.airborne {
            let has_fuel = view.tank.fuel() > 0.0 || view.booster.remaining() > 0.0;
            if has_fuel
                && view.pad.harnessed(pilot, world, view.tank)
                && view.booster.nozzle_clear(world)
            {
                self.stage = Ignite;
                self.fire = true;
                return HandAction::default();
            }
            self.stage = Launched;
            return HandAction::default();
        }
        if !view.pad.pad_intact(world) {
            return self.stop();
        }
        let Some(frame) = HeavyPadFrame::read(view, world) else {
            return self.stop();
        };
        let Some(suit) = pilot.snapshot(world) else {
            return self.stop();
        };

        self.elapsed += dt;
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.elapsed > STAGE_TIMEOUT {
            return self.stop();
        }
        if suit.needs_get_up() && pilot.harness(world).is_none() {
            return HandAction {
                walk: 0.0,
                jump_held: self.elapsed.rem_euclid(0.3) < 0.1,
                toggle: pilot.grip(world).is_some(),
            };
        }

        let here = frame.local(suit.motion.position);
        let half_h = pilot.spec().half_height();
        let holding = pilot.grip(world);
        let on_gantry = suit
            .support
            .is_some_and(|s| s.collider == solid(view.pad.gantry_deck));
        let on_tank = suit
            .support
            .is_some_and(|s| s.collider == frame.harness_collider);

        match self.stage {
            ApproachSled => {
                if view.pad.sled_locked(world) {
                    self.enter(ClimbGantry);
                    return HandAction::default();
                }
                if frame.sled_x <= 0.025 && view.booster.exhaust_clear(world) {
                    self.enter(LockSled);
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                let target_x = frame.sled_x + SLED_OUTER_HALF + 0.18;
                let err = target_x - here.x;
                if err.abs() <= 0.08 {
                    if facing * frame.side > 0.0 {
                        return HandAction {
                            walk: -0.15 * frame.side,
                            ..Default::default()
                        };
                    }
                    if suit.relative_speed.abs() <= 0.25 {
                        self.enter(GripSled);
                    }
                    return HandAction::default();
                }
                HandAction {
                    walk: frame.walk_to(here.x, target_x, 0.70),
                    ..Default::default()
                }
            }

            GripSled => {
                if let Some(g) = holding {
                    if view.pad.sled.is_collider(g.collider) {
                        self.enter(RollSled);
                        return HandAction::default();
                    }
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if facing * frame.side > 0.0 {
                    return HandAction {
                        walk: -0.15 * frame.side,
                        ..Default::default()
                    };
                }
                // Always grip the waist-height alignment post handle while
                // keeping both boots solidly on the rail sill behind the runner.
                let reachable = pilot
                    .grip_point(world, view.pad.sled.handle_collider(), facing)
                    .is_some();
                if reachable && self.cooldown <= 0.0 {
                    self.cooldown = 0.20;
                    return HandAction {
                        toggle: true,
                        ..Default::default()
                    };
                }
                let target_x = frame.sled_x + SLED_OUTER_HALF + 0.16;
                HandAction {
                    walk: frame.walk_to(here.x, target_x, 0.35),
                    ..Default::default()
                }
            }

            RollSled => {
                if view.pad.sled_locked(world) {
                    self.enter(ClimbGantry);
                    return HandAction::default();
                }
                let Some(g) = holding else {
                    self.enter(ApproachSled);
                    return HandAction::default();
                };
                if !view.pad.sled.is_collider(g.collider) {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if frame.sled_x <= 0.025 && view.booster.exhaust_clear(world) {
                    self.settle += dt;
                    if self.settle >= 0.15 && self.cooldown <= 0.0 {
                        self.enter(LockSled);
                        return HandAction {
                            toggle: true,
                            ..Default::default()
                        };
                    }
                    return HandAction::default();
                }
                self.settle = 0.0;
                // Push steadily left across the vent until the sled kisses the
                // lower gantry pier at x = 0.0 without jerking or wheelieing.
                let speed = if frame.sled_x > 0.15 { 0.35 } else { 0.20 };
                HandAction {
                    walk: -speed * frame.side,
                    ..Default::default()
                }
            }

            LockSled => {
                if view.pad.sled_locked(world) {
                    self.enter(ClimbGantry);
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if frame.sled_x > 0.04 {
                    self.enter(ApproachSled);
                    return HandAction::default();
                }
                if !view.booster.exhaust_clear(world) {
                    self.settle += dt;
                    if self.settle > 1.0 {
                        return self.stop();
                    }
                    return HandAction::default();
                }
                let target_x = frame.sled_x + SLED_OUTER_HALF + 0.22;
                let lock_tol = if was_tool { 0.16 } else { 0.08 };
                if (here.x - target_x).abs() > lock_tol {
                    return HandAction {
                        walk: frame.walk_to(here.x, target_x, 0.45),
                        ..Default::default()
                    };
                }
                if facing * frame.side > 0.0 {
                    return HandAction {
                        walk: -0.10 * frame.side,
                        ..Default::default()
                    };
                }
                if view
                    .pad
                    .lock_fit(pilot, world, view.booster, facing)
                    .is_some()
                {
                    if self.cooldown <= 0.0 {
                        self.tool = true;
                    }
                    return HandAction::default();
                }
                // Wait briefly for the heavy sled/booster to finish settling.
                HandAction::default()
            }

            ClimbGantry => {
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                // Target just left of the dry tank (when unmounted) so we can
                // push it straight onto the booster nose, or right beside the
                // clamped tank (when already mounted) to haul blocks.
                let target_x = if view.pad.mounted(world, view.booster, view.tank) {
                    (frame.deck_right_x - 0.22).max(frame.deck_left_x + 0.35)
                } else {
                    (frame.tank_x - view.tank.spec().half.y - 0.24).max(frame.deck_left_x + 0.30)
                };
                let on_low_plank = suit.grounded()
                    && !on_gantry
                    && here.y >= frame.deck_top_y + half_h + 0.12
                    && here.y <= frame.deck_top_y + half_h + 0.35
                    && here.x <= frame.deck_right_x + 0.15;
                let arrived = if view.pad.mounted(world, view.booster, view.tank) {
                    on_gantry && (here.x - target_x).abs() <= 0.35
                } else {
                    (on_gantry || (on_low_plank && (here.x - target_x).abs() <= 0.16))
                        && here.x <= frame.tank_x - view.tank.spec().half.y - 0.14
                        && here.x >= frame.deck_left_x + 0.20
                };
                if arrived {
                    if view.pad.mounted(world, view.booster, view.tank) {
                        if frame.has_eligible_feedstock(view, world) {
                            self.enter(FetchBlock);
                        } else {
                            self.enter(BoardTank);
                        }
                    } else {
                        self.enter(GripTank);
                    }
                    return HandAction::default();
                }
                // Walk up near the booster right cheek before jumping up & over
                // the booster and dry tank onto the gantry loading deck. If a
                // loose boulder or obstacle blocks `RIGHT_SILL` ahead of us,
                // jump over it instead of pushing into it forever.
                if here.x > 0.55 && here.y < frame.deck_top_y {
                    let launch_x = 0.50;
                    let blocked =
                        suit.grounded() && suit.relative_speed.abs() < 0.25 && self.elapsed > 1.2;
                    if here.x > launch_x + 0.15 && !blocked {
                        return HandAction {
                            walk: frame.walk_to(here.x, launch_x, 0.70),
                            ..Default::default()
                        };
                    }
                }
                let obstacle_top = if here.x > frame.tank_x - view.tank.spec().half.y - 0.25
                    && here.x < frame.tank_x + view.tank.spec().half.y + 0.40
                    && !view.pad.mounted(world, view.booster, view.tank)
                {
                    frame.tank_top_y + 0.16
                } else if here.x > frame.deck_right_x - 0.05 {
                    frame.deck_top_y + 0.18
                } else {
                    frame.deck_top_y + 0.04
                };
                let need_lift = here.y < obstacle_top + half_h;
                let standing_on_obstacle = suit.grounded()
                    && !on_gantry
                    && here.y >= frame.deck_top_y + half_h + 0.16
                    && here.x <= frame.deck_right_x + 0.15;
                let want_jump =
                    if on_gantry && (here.x - target_x).abs() > 0.25 && here.x > target_x {
                        // Hop cleanly over the dry tank sitting between us and target_x.
                        !view.pad.mounted(world, view.booster, view.tank)
                            && here.x > frame.tank_x - view.tank.spec().half.y
                    } else if standing_on_obstacle {
                        // Standing atop a 0.50 m block or the 0.48 m dry tank: step
                        // smoothly down to the gantry deck without bouncing up.
                        false
                    } else {
                        need_lift || (suit.grounded() && here.y < frame.deck_top_y + half_h - 0.04)
                    };
                let walk = if standing_on_obstacle && (here.x - target_x).abs() <= 0.22 {
                    // Never park atop a block or the dry tank if it sits right
                    // under target_x: walk cleanly off its side onto the deck.
                    let dir = if here.x <= frame.tank_x - view.tank.spec().half.y {
                        1.0
                    } else {
                        -1.0
                    };
                    dir * 0.45 * frame.side
                } else {
                    frame.walk_to(here.x, target_x, if suit.grounded() { 0.70 } else { 0.85 })
                };
                HandAction {
                    walk,
                    jump_held: self.jump_if(want_jump, suit.grounded()),
                    toggle: false,
                }
            }

            GripTank => {
                if view.pad.mounted(world, view.booster, view.tank) {
                    self.enter(if frame.has_eligible_feedstock(view, world) {
                        FetchBlock
                    } else {
                        BoardTank
                    });
                    return HandAction::default();
                }
                if let Some(g) = holding {
                    if g.collider == view.tank.collider() {
                        self.enter(SeatTank);
                        return HandAction::default();
                    }
                    if self.boulder_clear_assist
                        && let Some(piece) =
                            view.feedstock.iter().find(|p| solid(**p) == g.collider)
                        && let Some(pos) = world.motion(piece.body).map(|m| m.position)
                    {
                        self.grip_wait += dt;
                        let bloc = frame.local(pos);
                        let bx = bloc.x;
                        let by = bloc.y;
                        let other_left_boulders = view
                            .feedstock
                            .iter()
                            .filter(|p| {
                                p.body.entity != piece.body.entity
                                    && world.body_kind(p.body) == Some(BodyKind::Dynamic)
                                    && world.joints_on(p.body).next().is_none()
                                    && world.motion(p.body).is_some_and(|m| {
                                        let l = frame.local(m.position);
                                        l.y >= frame.deck_top_y - 0.08
                                            && l.x >= frame.deck_left_x - 0.25
                                            && l.x < frame.tank_x
                                    })
                            })
                            .count();
                        if bx > frame.tank_x && other_left_boulders >= 2 && self.grip_wait < 6.0 {
                            // Two fuel boulders are already staged left of the
                            // tank; lift & push this surplus boulder off the
                            // right side of the booster instead of crowding the deck.
                            if bx <= frame.booster_x + 0.45 && here.x <= frame.booster_x + 0.15 {
                                let clear_stop =
                                    by < frame.deck_top_y + 0.34 && bx < frame.booster_x + 0.35;
                                let climbing = clear_stop && by < frame.deck_top_y + 0.28;
                                return HandAction {
                                    walk: if climbing { 0.0 } else { 0.55 * frame.side },
                                    jump_held: self.jump_if(clear_stop, suit.grounded()),
                                    ..Default::default()
                                };
                            }
                        } else {
                            let clear_x = (frame.tank_x - 0.98).max(frame.deck_left_x + 0.55);
                            if bx > clear_x
                                && here.x > frame.deck_left_x + 0.35
                                && self.grip_wait < 6.0
                            {
                                let needs_tank_hop = bx > frame.tank_x - 0.55;
                                // Recharge grounded before lifting a 75 kg
                                // boulder over the 0.48 m dry tank so the hop
                                // never stalls out of jetpack energy mid-arc.
                                if needs_tank_hop && suit.grounded() && suit.energy < 0.90 {
                                    return HandAction::default();
                                }
                                // Rise vertically clear of the tank top before
                                // moving left so the heavy boulder never shoves
                                // the unmounted 45 kg tank across the deck.
                                let climbing_over_tank = needs_tank_hop
                                    && here.x > frame.tank_x - 0.20
                                    && by < frame.tank_top_y + 0.32;
                                let over_tank = needs_tank_hop
                                    && (by < frame.tank_top_y + 0.36
                                        || here.y < frame.tank_top_y + 0.18 + half_h);
                                return HandAction {
                                    walk: if climbing_over_tank {
                                        0.0
                                    } else {
                                        -0.55 * frame.side
                                    },
                                    jump_held: self.jump_if(over_tank, suit.grounded()),
                                    ..Default::default()
                                };
                            }
                        }
                    }
                    let toggle = self.cooldown <= 0.0;
                    if toggle {
                        self.cooldown = 0.25;
                        self.grip_wait = 0.0;
                    }
                    return HandAction {
                        toggle,
                        ..Default::default()
                    };
                }
                if self.boulder_clear_assist
                    && here.y >= frame.deck_top_y - 0.05
                    && here.x >= frame.deck_left_x + 0.15
                    && here.x <= frame.booster_x + 0.45
                    && let Some((piece, bloc)) = frame.blocking_feedstock_right_of_tank(view, world)
                {
                    // A feedstock boulder sits between the unmounted tank and
                    // the booster nose: hop over the tank, grip the boulder,
                    // and lift it left behind the tank so SeatTank has a clear
                    // runway onto the booster.
                    if bloc.x - frame.tank_x < 0.78
                        && frame.tank_x > frame.deck_left_x + 1.10
                        && here.x < frame.tank_x
                    {
                        // Stand left of the tank first to grip & pull the tank
                        // left if there isn't room between tank and boulder yet.
                    } else if here.x < frame.tank_x + 0.12 {
                        if suit.grounded() && suit.energy < 0.65 {
                            return HandAction::default();
                        }
                        let land_x = (bloc.x - 0.44).max(frame.tank_x + 0.40);
                        let need_lift = here.y < frame.tank_top_y + 0.18 + half_h
                            && here.x > frame.tank_x - 0.55
                            && here.x < frame.tank_x + 0.34;
                        return HandAction {
                            walk: frame.walk_to(here.x, land_x, 0.55),
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                            toggle: false,
                        };
                    } else if !suit.grounded() {
                        // Finish the hop cleanly onto the deck between tank and
                        // boulder rather than bouncing back into ClimbGantry.
                        let land_x = (bloc.x - 0.44).max(frame.tank_x + 0.36);
                        return HandAction {
                            walk: frame.walk_to(here.x, land_x, 0.45),
                            ..Default::default()
                        };
                    } else {
                        let approach_x = (bloc.x - 0.42).max(frame.tank_x + 0.25);
                        if (here.x - approach_x).abs() > 0.12 {
                            return HandAction {
                                walk: frame.walk_to(here.x, approach_x, 0.45),
                                ..Default::default()
                            };
                        }
                        if facing * frame.side < 0.0 {
                            return HandAction {
                                walk: 0.15 * frame.side,
                                ..Default::default()
                            };
                        }
                        if pilot.grip_point(world, solid(piece), facing).is_some()
                            && self.cooldown <= 0.0
                        {
                            self.cooldown = 0.20;
                            self.grip_wait = 0.0;
                            return HandAction {
                                toggle: true,
                                ..Default::default()
                            };
                        }
                        return HandAction {
                            walk: 0.20 * frame.side,
                            ..Default::default()
                        };
                    }
                }
                if self.boulder_clear_assist
                    && here.y >= frame.deck_top_y - 0.05
                    && here.x >= frame.deck_left_x + 0.15
                    && here.x <= frame.deck_right_x + 0.10
                    && let Some((piece, bloc)) = frame.blocking_feedstock_left_of_tank(
                        view,
                        world,
                        if suit.grounded() {
                            here.x
                        } else {
                            here.x - 0.28
                        },
                    )
                {
                    // If a 75 kg ore boulder sits between the spaceling and the
                    // unmounted dry tank, never bulldoze it into the tank: hop
                    // cleanly over it whenever landing space exists on its
                    // right, or grip and pull it left when wedged against the
                    // tank's left face.
                    let gap_right = frame.tank_x - bloc.x;
                    if gap_right >= 0.72 {
                        let land_x =
                            (frame.tank_x - view.tank.spec().half.y - 0.22).max(bloc.x + 0.44);
                        let need_lift = here.y < frame.deck_top_y + 0.56 + half_h
                            && here.x > bloc.x - 0.65
                            && here.x < bloc.x + 0.28;
                        return HandAction {
                            walk: frame.walk_to(here.x, land_x, 0.55),
                            jump_held: self.jump_if(need_lift, suit.grounded()),
                            toggle: false,
                        };
                    }
                    if on_gantry {
                        let approach_x = (bloc.x - 0.44).max(frame.deck_left_x + 0.25);
                        if (here.x - approach_x).abs() > 0.12 {
                            return HandAction {
                                walk: frame.walk_to(here.x, approach_x, 0.45),
                                ..Default::default()
                            };
                        }
                        if facing * frame.side < 0.0 {
                            return HandAction {
                                walk: 0.15 * frame.side,
                                ..Default::default()
                            };
                        }
                        if pilot.grip_point(world, solid(piece), facing).is_some()
                            && self.cooldown <= 0.0
                        {
                            self.cooldown = 0.20;
                            self.grip_wait = 0.0;
                            return HandAction {
                                toggle: true,
                                ..Default::default()
                            };
                        }
                        return HandAction {
                            walk: 0.20 * frame.side,
                            ..Default::default()
                        };
                    }
                }
                let target_x = frame.tank_x - view.tank.spec().half.y - 0.22;
                if self.boulder_clear_assist
                    && !suit.grounded()
                    && here.y >= frame.deck_top_y
                    && here.x >= frame.deck_left_x + 0.20
                    && here.x <= frame.tank_x - view.tank.spec().half.y - 0.05
                {
                    // Finish a boulder-clearance hop cleanly onto the open bay
                    // left of the dry tank instead of aborting into ClimbGantry.
                    return HandAction {
                        walk: frame.walk_to(here.x, target_x, 0.45),
                        ..Default::default()
                    };
                }
                let on_low_plank = suit.grounded()
                    && !on_gantry
                    && here.y >= frame.deck_top_y + half_h + 0.12
                    && here.y <= frame.deck_top_y + half_h + 0.35
                    && here.x >= frame.deck_left_x + 0.20
                    && here.x <= frame.tank_x - view.tank.spec().half.y - 0.05;
                if !on_gantry && !on_low_plank {
                    self.enter(ClimbGantry);
                    return HandAction::default();
                }
                if here.x > frame.tank_x - view.tank.spec().half.y - 0.05 {
                    self.enter(ClimbGantry);
                    return HandAction::default();
                }
                if (here.x - target_x).abs() > 0.10 {
                    return HandAction {
                        walk: frame.walk_to(here.x, target_x, 0.50),
                        ..Default::default()
                    };
                }
                if facing * frame.side < 0.0 {
                    return HandAction {
                        walk: 0.15 * frame.side,
                        ..Default::default()
                    };
                }
                if pilot
                    .grip_point(world, view.tank.collider(), facing)
                    .is_some()
                    && self.cooldown <= 0.0
                {
                    self.cooldown = 0.20;
                    return HandAction {
                        toggle: true,
                        ..Default::default()
                    };
                }
                HandAction {
                    walk: 0.20 * frame.side,
                    ..Default::default()
                }
            }

            SeatTank => {
                if view.pad.mounted(world, view.booster, view.tank) {
                    self.seat_bias = 0.0;
                    self.enter(if frame.has_eligible_feedstock(view, world) {
                        FetchBlock
                    } else {
                        BoardTank
                    });
                    return HandAction::default();
                }
                let Some(g) = holding else {
                    if (frame.tank_x - frame.booster_x).abs() <= 0.015 {
                        self.enter(ClampTank);
                    } else {
                        self.enter(GripTank);
                    }
                    return HandAction::default();
                };
                if g.collider != view.tank.collider() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                // Push dry 45 kg tank rightward across the 4.4 cm gap until its
                // left edge clears the gantry deck (-0.284) and it rests flush
                // against the right alignment stop (+0.284), then let the hand
                // spring relax before releasing so it doesn't rebound left.
                // When crosswind seat assist is enabled on orbiting/windy pads,
                // project partway down from the grip-tilted tank center and
                // adapt `seat_bias` against any post-release ClampTank drift.
                let measured_x = if self.crosswind_seat_assist {
                    world.motion(view.tank.body()).map_or(frame.tank_x, |tm| {
                        let along = Vec2::from_radians(tm.angle);
                        let sign = along.dot(frame.up).signum();
                        if sign == 0.0 {
                            frame.tank_x
                        } else {
                            frame
                                .local(
                                    tm.position - along * (sign * view.tank.spec().half.x * 0.60),
                                )
                                .x
                        }
                    })
                } else {
                    frame.tank_x
                };
                let goal_x = frame.booster_x + self.seat_bias;
                let tank_err = measured_x - goal_x;
                let min_err = if self.elapsed > 1.5 { -0.012 } else { -0.004 };
                if (min_err..=0.014).contains(&tank_err) {
                    self.settle += dt;
                    if self.settle >= 0.15 && self.cooldown <= 0.0 {
                        self.enter(ClampTank);
                        return HandAction {
                            toggle: true,
                            ..Default::default()
                        };
                    }
                    return HandAction::default();
                }
                self.settle = 0.0;
                // If a feedstock boulder sits to the right of the unmounted
                // tank (blocking the runway onto the booster), pull the tank
                // left to create room if needed, then release so GripTank can
                // lift that boulder behind the tank.
                if self.boulder_clear_assist
                    && self.elapsed > 1.5
                    && tank_err < -0.10
                    && let Some((_, bloc)) = frame.blocking_feedstock_right_of_tank(view, world)
                {
                    if bloc.x - frame.tank_x < 0.85
                        && frame.tank_x > frame.deck_left_x + 1.05
                        && here.x > frame.deck_left_x + 0.35
                    {
                        return HandAction {
                            walk: -0.50 * frame.side,
                            ..Default::default()
                        };
                    }
                    if self.cooldown <= 0.0 {
                        self.cooldown = 0.45;
                        self.enter(GripTank);
                        return HandAction {
                            toggle: true,
                            ..Default::default()
                        };
                    }
                }
                // If the dry tank snagged at an angle on the booster's left
                // nose corner and stalled against the grip limit, release
                // briefly so gravity seats it flat before re-gripping. Also
                // rescue a prolonged stall in `(-0.04, -0.012)` (e.g. tilted
                // against the right stop post) without affecting normal seating.
                if ((self.elapsed > 2.5 && tank_err < -0.04)
                    || (self.elapsed > 6.0 && !(min_err..=0.014).contains(&tank_err)))
                    && suit.relative_speed.abs() < 0.08
                    && self.cooldown <= 0.0
                {
                    self.cooldown = 0.65;
                    self.enter(GripTank);
                    return HandAction {
                        toggle: true,
                        ..Default::default()
                    };
                }
                let err = (goal_x + 0.004) - measured_x;
                let speed = if err.abs() > 0.12 { 0.55 } else { 0.35 };
                HandAction {
                    walk: err.signum() * speed * frame.side,
                    ..Default::default()
                }
            }

            ClampTank => {
                if view.pad.mounted(world, view.booster, view.tank) {
                    self.seat_bias = 0.0;
                    self.enter(if frame.has_eligible_feedstock(view, world) {
                        FetchBlock
                    } else {
                        BoardTank
                    });
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                let flat_err = frame.tank_x - frame.booster_x;
                let settle_grace = if self.crosswind_seat_assist {
                    0.35
                } else {
                    0.0
                };
                if flat_err.abs() > 0.020 && self.elapsed >= settle_grace {
                    if self.crosswind_seat_assist {
                        if flat_err < -0.020 {
                            self.seat_bias = (self.seat_bias + 0.008).min(0.022);
                        } else {
                            self.seat_bias = (self.seat_bias - 0.008).max(-0.015);
                        }
                    }
                    self.enter(GripTank);
                    return HandAction::default();
                }
                let target_x = frame.deck_right_x - 0.20;
                let clamp_tol = if was_tool { 0.18 } else { 0.08 };
                if (here.x - target_x).abs() > clamp_tol {
                    return HandAction {
                        walk: frame.walk_to(here.x, target_x, 0.40),
                        ..Default::default()
                    };
                }
                if facing * frame.side < 0.0 {
                    return HandAction {
                        walk: 0.10 * frame.side,
                        ..Default::default()
                    };
                }
                if view
                    .pad
                    .clamp_fit(pilot, world, view.booster, view.tank, facing)
                    .is_some()
                {
                    self.grip_wait = 0.0;
                    if self.cooldown <= 0.0 {
                        self.tool = true;
                    }
                    return HandAction::default();
                }
                self.grip_wait += dt;
                if self.grip_wait > 0.80 {
                    self.enter(GripTank);
                }
                HandAction::default()
            }

            FetchBlock => {
                if let Some(g) = holding {
                    if view.feedstock.iter().any(|p| solid(*p) == g.collider) {
                        self.target_block = Some(g.collider.entity);
                        self.enter(CarryBlock);
                        return HandAction::default();
                    }
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if !frame.has_eligible_feedstock(view, world) {
                    self.enter(BoardTank);
                    return HandAction::default();
                }
                // If an eligible block is already within FEED_RANGE of the tank,
                // go straight to pressing it without moving it again.
                let press_ready = view.feedstock.iter().any(|p| {
                    let Some(pos) = world.motion(p.body).map(|m| m.position) else {
                        return false;
                    };
                    let Some((nearest, _)) =
                        world.nearest_boundary_point(view.tank.collider(), pos)
                    else {
                        return false;
                    };
                    let block_loc = frame.local(pos);
                    nearest.distance_to(pos) <= FEED_RANGE - 0.04
                        && block_loc.x <= frame.deck_right_x - 0.52
                });
                if press_ready {
                    self.enter(PressBlock);
                    return HandAction::default();
                }
                let Some((block, loc)) = frame.nearest_feedstock(view, world) else {
                    self.enter(BoardTank);
                    return HandAction::default();
                };
                self.target_block = Some(block.body.entity);
                // Approach the right face of the 75 kg block (accounting for
                // rotation when rectangular Evergreen offcuts lie on their side)
                // to pull it rightward while staying between block and tank.
                let half_x = if (block.half.x - block.half.y).abs() < 1e-3 {
                    block.half.x
                } else {
                    world.motion(block.body).map_or(block.half.x, |m| {
                        let bx = Vec2::from_radians(m.angle);
                        let by = Vec2::new(-bx.y, bx.x);
                        block.half.x * bx.dot(frame.to_right).abs()
                            + block.half.y * by.dot(frame.to_right).abs()
                    })
                };
                let target_x = loc.x + half_x + 0.24;
                if (here.x - target_x).abs() > 0.10 {
                    return HandAction {
                        walk: frame.walk_to(here.x, target_x, 0.65),
                        ..Default::default()
                    };
                }
                if facing * frame.side > 0.0 {
                    return HandAction {
                        walk: -0.15 * frame.side,
                        ..Default::default()
                    };
                }
                if pilot.grip_point(world, solid(block), facing).is_some() && self.cooldown <= 0.0 {
                    self.cooldown = 0.20;
                    return HandAction {
                        toggle: true,
                        ..Default::default()
                    };
                }
                HandAction {
                    walk: -0.20 * frame.side,
                    ..Default::default()
                }
            }

            CarryBlock => {
                let Some(g) = holding else {
                    self.enter(FetchBlock);
                    return HandAction::default();
                };
                let Some(block_pos) = world
                    .collider_body(g.collider)
                    .and_then(|b| world.motion(b))
                    .map(|m| m.position)
                else {
                    self.enter(FetchBlock);
                    return HandAction::default();
                };
                let block_loc = frame.local(block_pos);
                let dist_to_tank = world
                    .nearest_boundary_point(view.tank.collider(), block_pos)
                    .map_or(f32::INFINITY, |(p, _)| p.distance_to(block_pos));
                // Stop once the 75 kg block is well inside FEED_RANGE (0.75 m)
                // while leaving room (~0.45 m) for the pilot between block and tank.
                let target_block_x = -0.90;
                if (dist_to_tank <= FEED_RANGE - 0.08 && block_loc.x >= target_block_x - 0.06)
                    || here.x >= frame.deck_right_x - 0.18
                {
                    self.settle += dt;
                    if self.settle >= 0.12 && self.cooldown <= 0.0 {
                        self.enter(PressBlock);
                        return HandAction {
                            toggle: true,
                            ..Default::default()
                        };
                    }
                    return HandAction::default();
                }
                self.settle = 0.0;
                // Pull backward (walk right while facing left) at steady effort.
                let speed = if block_loc.x < target_block_x - 0.20 {
                    0.65
                } else {
                    0.35
                };
                HandAction {
                    walk: speed * frame.side,
                    ..Default::default()
                }
            }

            PressBlock => {
                if !frame.has_eligible_feedstock(view, world) {
                    self.enter(BoardTank);
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                let stand_x = frame.deck_right_x - 0.20;
                let press_tol = if was_tool { 0.18 } else { 0.08 };
                if (here.x - stand_x).abs() > press_tol {
                    return HandAction {
                        walk: frame.walk_to(here.x, stand_x, 0.45),
                        ..Default::default()
                    };
                }
                if facing * frame.side < 0.0 {
                    return HandAction {
                        walk: 0.12 * frame.side,
                        ..Default::default()
                    };
                }
                let press = FuelPress {
                    feedstock: view.feedstock,
                };
                if press.candidate(view.tank, pilot, world, facing).is_some() {
                    self.grip_wait = 0.0;
                    if self.cooldown <= 0.0 {
                        self.tool = true;
                    }
                    return HandAction::default();
                }
                // Either we just finished pressing a block (wait briefly for
                // WaitForRelease / next fetch) or the block slipped out of range.
                self.grip_wait += dt;
                if self.grip_wait > 0.65 {
                    self.enter(FetchBlock);
                }
                HandAction::default()
            }

            BoardTank => {
                if view.pad.harnessed(pilot, world, view.tank) {
                    self.enter(Ignite);
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if on_tank {
                    self.enter(LatchHarness);
                    return HandAction::default();
                }
                // Stand near the right edge of the gantry deck, then hop cleanly
                // up onto the flat crew deck atop the heavy tank (or bolted
                // upper-stage spacecraft core).
                let launch_x = frame.deck_right_x - 0.22;
                if on_gantry && here.x < launch_x - 0.14 {
                    return HandAction {
                        walk: frame.walk_to(here.x, launch_x, 0.55),
                        ..Default::default()
                    };
                }
                let target_x = frame.harness_x;
                let clear_y = frame.harness_top_y + half_h + 0.10;
                let need_lift = here.y < clear_y && here.x < frame.harness_x - 0.05;
                let walk = if here.y >= frame.harness_top_y + half_h - 0.08 || !on_gantry {
                    frame.walk_to(here.x, target_x, 0.45)
                } else {
                    0.20 * frame.side
                };
                let want_jump = need_lift || (on_gantry && here.x >= launch_x - 0.16);
                HandAction {
                    walk,
                    jump_held: self.jump_if(want_jump, suit.grounded()),
                    toggle: false,
                }
            }

            LatchHarness => {
                if view.pad.harnessed(pilot, world, view.tank) {
                    self.enter(Ignite);
                    return HandAction::default();
                }
                if holding.is_some() {
                    return HandAction {
                        toggle: self.cooldown <= 0.0,
                        ..Default::default()
                    };
                }
                if !on_tank {
                    self.enter(BoardTank);
                    return HandAction::default();
                }
                let dx = frame.harness_x - here.x;
                let harness_tol = if was_tool { 0.08 } else { 0.06 };
                if dx.abs() > harness_tol {
                    return HandAction {
                        walk: (dx * 2.5).clamp(-0.22, 0.22) * frame.side,
                        ..Default::default()
                    };
                }
                if view
                    .pad
                    .harness_fit(pilot, world, view.booster, view.tank)
                    .is_some()
                {
                    if self.cooldown <= 0.0 {
                        self.tool = true;
                    }
                    return HandAction::default();
                }
                HandAction::default()
            }

            Ignite => {
                if !view.pad.harnessed(pilot, world, view.tank) {
                    self.enter(BoardTank);
                    return HandAction::default();
                }
                if !view.booster.exhaust_clear(world)
                    || (view.tank.fuel() <= 0.0 && view.booster.remaining() <= 0.0)
                {
                    return self.stop();
                }
                if self.cooldown <= 0.0 && view.pad.ready(pilot, world, view.booster, view.tank) {
                    self.fire = true;
                }
                HandAction::default()
            }

            Launched | Stopped => HandAction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SURFACE_GRAVITY,
        spaceling::{SpacelingControl, SpacelingSpec, shelter::build::Fastening},
        thruster::{TankSpec, ThrusterSpec},
        world::{
            BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole,
            ColliderSpec, ConnectionSpec, JointId, JointRole, PhysicsWorldConfig,
        },
    };
    use engine_material::{Beam, Connection, WOOD};
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;
    const VENT_HALF: f32 = 0.21;
    const SILL_TOP: f32 = 0.20;
    const GANTRY_TOP: f32 = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;

    struct CrewPadHarness {
        world: PhysicsWorld,
        gravity: Vec2,
        up: Vec2,
        pad: HeavyLaunchPad,
        booster: Thruster,
        tank: PropellantTank,
        feedstock: Vec<LooseWood>,
        pilot: SpacelingAssembly,
        facing: f32,
        tool: Fastening,
        flight: Option<crate::spaceling::joinery::CrewedFlight>,
        burning: bool,
    }

    impl CrewPadHarness {
        fn new(tilt: f32, sled_x: f32, tank_x: f32, pilot_x: f32, pilot_y: f32) -> Self {
            let turn = |v: Vec2| v.rotate_radians(tilt);
            let up = turn(Vec2::Y);
            let gravity = -up * SURFACE_GRAVITY;
            let mut world = PhysicsWorld::new(PhysicsWorldConfig {
                gravity,
                solver_iterations: 8,
                ..Default::default()
            });
            let ground = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
            let left_sill = ColliderId::new(ground.entity, ColliderRole::PRIMARY, 0);
            let right_sill = ColliderId::new(ground.entity, ColliderRole::PRIMARY, 1);
            let mut ls = ColliderSpec::cuboid(left_sill, 1.8, SILL_TOP * 0.5);
            ls.local_position = Vec2::new(-VENT_HALF - 1.8, SILL_TOP * 0.5);
            let mut rs = ColliderSpec::cuboid(right_sill, 1.8, SILL_TOP * 0.5);
            rs.local_position = Vec2::new(VENT_HALF + 1.8, SILL_TOP * 0.5);
            assert!(world.insert_body(
                ground,
                BodySpec {
                    kind: BodyKind::Fixed,
                    angle: tilt,
                    ..Default::default()
                },
                &[ls, rs],
            ));

            let pier = LooseWood {
                body: BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY),
                half: Vec2::new(1.2, 0.28),
                rounded: false,
            };
            let pier_local = Vec2::new(
                -(crate::spaceling::joinery::heavy_launch::SLED_OUTER_HALF + 0.004) - pier.half.x,
                SILL_TOP + pier.half.y,
            );
            assert!(pier.insert(
                &mut world,
                BodySpec {
                    position: turn(pier_local),
                    angle: tilt,
                    ..Default::default()
                },
            ));
            world
                .insert_connection(
                    JointId::new(pier.body.entity, JointRole::PRIMARY),
                    ConnectionSpec {
                        root_body: ground,
                        body: pier.body,
                        root: turn(Vec2::new(pier_local.x, SILL_TOP)),
                        axis: up,
                        connection: Connection::new(WOOD, Beam::new(0.40, 0.40, 0.56)).unwrap(),
                        bends: false,
                    },
                )
                .unwrap();

            let deck_h = (GANTRY_TOP - (SILL_TOP + 0.56)) * 0.5;
            let gantry_deck = LooseWood {
                body: BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY),
                half: Vec2::new(1.55, deck_h),
                rounded: false,
            };
            let deck_local = Vec2::new(
                -GANTRY_DECK_EDGE_X - gantry_deck.half.x,
                GANTRY_TOP - deck_h,
            );
            assert!(gantry_deck.insert(
                &mut world,
                BodySpec {
                    position: turn(deck_local),
                    angle: tilt,
                    ..Default::default()
                },
            ));
            world
                .insert_connection(
                    JointId::new(gantry_deck.body.entity, JointRole::PRIMARY),
                    ConnectionSpec {
                        root_body: pier.body,
                        body: gantry_deck.body,
                        root: turn(Vec2::new(pier_local.x, SILL_TOP + 0.56)),
                        axis: up,
                        connection: Connection::new(WOOD, Beam::new(0.40, 0.40, deck_h * 2.0))
                            .unwrap(),
                        bends: false,
                    },
                )
                .unwrap();

            let sled = crate::spaceling::joinery::CrawlerSled::insert(
                &mut world,
                PhysicsId::new(4),
                BodyMotion {
                    position: turn(Vec2::new(
                        sled_x,
                        SILL_TOP + crate::spaceling::joinery::heavy_launch::SLED_SKID_HALF_Y,
                    )),
                    angle: tilt,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
            )
            .unwrap();
            let booster = Thruster::insert_with_spec(
                &mut world,
                PhysicsId::new(5),
                BodyMotion {
                    position: turn(Vec2::new(
                        sled_x,
                        SILL_TOP + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x,
                    )),
                    angle: tilt + FRAC_PI_2,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                ThrusterSpec::HEAVY,
                0.0,
            )
            .unwrap();
            let tank = PropellantTank::insert_with_spec(
                &mut world,
                PhysicsId::new(6),
                BodyMotion {
                    position: turn(Vec2::new(tank_x, GANTRY_TOP + TankSpec::HEAVY.half.x)),
                    angle: tilt + FRAC_PI_2,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                TankSpec::HEAVY,
                0.0,
            )
            .unwrap();

            let mut feedstock = Vec::new();
            for (i, x) in [-2.05_f32, -2.75].into_iter().enumerate() {
                let block = LooseWood {
                    body: BodyId::new(PhysicsId::new(10 + i as u64), BodyRole::PRIMARY),
                    half: Vec2::splat(0.25),
                    rounded: false,
                };
                assert!(block.insert(
                    &mut world,
                    BodySpec {
                        position: turn(Vec2::new(x, GANTRY_TOP + 0.25)),
                        angle: tilt,
                        ..Default::default()
                    },
                ));
                feedstock.push(block);
            }

            let spec = SpacelingSpec::default();
            let mut pilot = SpacelingAssembly::insert(
                &mut world,
                PhysicsId::new(20),
                turn(Vec2::new(pilot_x, pilot_y + spec.half_height() + 0.02)),
                tilt,
                spec,
            )
            .unwrap();
            assert!(pilot.equip_jetpack(1.0));
            for _ in 0..45 {
                pilot.apply_control(&mut world, SpacelingControl::default(), gravity, DT);
                world.step(DT);
            }

            let pad = HeavyLaunchPad {
                sled,
                sled_support: right_sill,
                sled_lock: JointId::new(sled.body().entity, JointRole::PRIMARY),
                gantry_deck,
                clamp: JointId::new(booster.body().entity, JointRole::PRIMARY),
                harness: JointId::new(pilot.body().entity, JointRole::new(31)),
                payload: None,
            };
            Self {
                world,
                gravity,
                up,
                pad,
                booster,
                tank,
                feedstock,
                pilot,
                facing: -1.0,
                tool: Fastening::default(),
                flight: None,
                burning: false,
            }
        }

        fn view(&self) -> CrewLaunchView<'_> {
            CrewLaunchView {
                pad: self.pad,
                booster: &self.booster,
                tank: &self.tank,
                feedstock: &self.feedstock,
                airborne: self.flight.is_some(),
            }
        }

        fn step(&mut self, launcher: &mut CrewLauncher) {
            let input = launcher.decide(self.view(), &self.pilot, &self.world, self.facing, DT);
            let tool = launcher.tool_held();
            let fire = launcher.fire_held();

            if self.pilot.harness(&self.world).is_none() {
                let sled = self.pad.sled;
                let tank_col = self.tank.collider();
                let stock_ids: Vec<_> = self.feedstock.iter().map(|p| solid(*p)).collect();
                let eligible = |id: ColliderId| {
                    sled.is_handle(id) || id == tank_col || stock_ids.contains(&id)
                };
                self.pilot.control_grip(
                    &mut self.world,
                    &mut self.facing,
                    input.walk,
                    input.toggle,
                    eligible,
                );
            }

            if fire {
                self.tool.interrupt(false);
                if let Some(flight) = &self.flight {
                    self.burning = self.burning
                        && flight.fire(&mut self.world, &mut self.booster, &mut self.tank, 0.0, DT)
                            > 0.0;
                } else {
                    self.flight = self.pad.ignite(
                        &self.pilot,
                        &mut self.world,
                        &mut self.booster,
                        &mut self.tank,
                        0.0,
                        DT,
                    );
                    self.burning = self.flight.is_some();
                }
            } else {
                self.burning = false;
                if self.flight.is_none()
                    && let Some(consumed) = self.tool.work_heavy_launch(
                        self.pad,
                        &self.booster,
                        &mut self.tank,
                        &self.feedstock,
                        &mut self.pilot,
                        &mut self.world,
                        self.facing,
                        tool,
                        DT,
                    )
                {
                    self.feedstock.retain(|p| p.body.entity != consumed);
                }
            }

            self.pilot.apply_control(
                &mut self.world,
                SpacelingControl {
                    walk: input.walk,
                    jump_held: input.jump_held,
                },
                self.gravity,
                DT,
            );
            self.world.step(DT);
            self.world.clear_body_forces(self.booster.body());
        }
    }

    #[test]
    fn crew_launcher_rolls_sled_clamps_tank_presses_fuel_latches_harness_and_launches_on_tilted_pad()
     {
        let mut h = CrewPadHarness::new(0.38, 0.95, -0.86, 1.90, SILL_TOP);
        let mut launcher = CrewLauncher::new();
        let start_pilot_h = h.world.motion(h.pilot.body()).unwrap().position.dot(h.up);

        let mut max_pilot_climb = 0.0_f32;
        for _ in 0..3600 {
            let before = launcher.stage();
            h.step(&mut launcher);
            let climb = h.world.motion(h.pilot.body()).unwrap().position.dot(h.up) - start_pilot_h;
            max_pilot_climb = max_pilot_climb.max(climb);
            if launcher.stage() == Launched {
                break;
            }
            assert_ne!(
                launcher.stage(),
                Stopped,
                "CrewLauncher halted unexpectedly on tilted pad from {before:?}"
            );
        }

        assert_eq!(launcher.stage(), Launched);
        assert!(h.pad.sled_locked(&h.world));
        assert!(h.pad.mounted(&h.world, &h.booster, &h.tank));
        assert!(h.pad.harnessed(&h.pilot, &h.world, &h.tank));
        assert!(
            h.feedstock.is_empty(),
            "both 75 kg blocks should be pressed"
        );
        assert_eq!(h.tank.fuel(), 0.0, "full 150 kg burn should complete");
        assert!(
            max_pilot_climb > 25.0,
            "250.7 kg armored pilot should climb > 25 m during 3.0 s burn under 18 m/s^2 gravity, got {max_pilot_climb:.2} m"
        );
    }

    #[test]
    fn crew_launcher_resumes_mid_assembly_and_halts_cleanly_if_exhaust_is_blocked() {
        // 1. Blocked exhaust pit: sled starts over pit, loose block sits inside
        //    the exhaust shaft -> CrewLauncher must halt cleanly without firing.
        let mut blocked = CrewPadHarness::new(0.0, 0.0, -0.86, 0.90, SILL_TOP);
        let plug = LooseWood {
            body: BodyId::new(PhysicsId::new(99), BodyRole::PRIMARY),
            half: Vec2::new(0.14, 0.14),
            rounded: false,
        };
        assert!(plug.insert(
            &mut blocked.world,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0.0, -0.40),
                ..Default::default()
            },
        ));
        let mut launcher = CrewLauncher::resume(blocked.view(), &blocked.pilot, &blocked.world);
        for _ in 0..1200 {
            blocked.step(&mut launcher);
            if launcher.finished() {
                break;
            }
        }
        assert_eq!(launcher.stage(), Stopped);
        assert!(blocked.flight.is_none());
        assert_eq!(blocked.tank.fuel(), 0.0);

        // 2. Resume mid-assembly (sled already rolled to 0.0, tank already seated):
        let mut mid = CrewPadHarness::new(0.0, 0.0, 0.0, 0.90, SILL_TOP);
        let mut launcher = CrewLauncher::resume(mid.view(), &mid.pilot, &mid.world);
        assert_eq!(launcher.stage(), LockSled);
        let start_pilot_y = mid.world.motion(mid.pilot.body()).unwrap().position.y;
        for _ in 0..3200 {
            let before = launcher.stage();
            mid.step(&mut launcher);
            if launcher.stage() == Launched {
                break;
            }
            assert_ne!(launcher.stage(), Stopped, "stopped from {before:?}");
        }
        let climb = mid.world.motion(mid.pilot.body()).unwrap().position.y - start_pilot_y;
        assert_eq!(launcher.stage(), Launched);
        assert!(mid.pad.harnessed(&mid.pilot, &mid.world, &mid.tank));
        assert!(
            mid.feedstock.is_empty(),
            "both 75 kg blocks should be pressed"
        );
        assert_eq!(mid.tank.fuel(), 0.0, "full 3.0 s burn should complete");
        assert!(climb > 25.0, "expected > 25 m climb, got {climb:.2} m");
    }
}
