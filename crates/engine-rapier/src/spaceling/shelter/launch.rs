//! Autonomous launch-pad assembly, propellant pressing, clamping, retreat,
//! and ignition using only ordinary hand, tool, and valve inputs. Works on
//! flat labs as well as tilted or rotating planetary pads.
use super::super::{
    SpacelingAssembly,
    grip::HandAction,
    jetpack::Carry,
    joinery::{FEED_RANGE, FuelPress, LaunchCradle, ground_root},
    right,
};
use crate::{
    navigation::NavigationGoal,
    thruster::{PropellantTank, Thruster},
    tree::LooseWood,
    world::{BodyKind, ColliderId, ColliderRole, PhysicsId, PhysicsWorld},
};
use engine_core::Vec2;

/// Live snapshot of the pad passed to [`Launcher::decide`] and
/// [`Launcher::resume`] each tick. The host retains full ownership of physics,
/// fastening progress, and ignition.
#[derive(Clone, Copy)]
pub struct LaunchView<'a> {
    pub cradle: LaunchCradle,
    pub jet: &'a Thruster,
    pub tank: Option<&'a PropellantTank>,
    pub feedstock: &'a [LooseWood],
    pub airborne: bool,
}

impl LaunchView<'_> {
    fn has_fuel(&self) -> bool {
        self.jet.remaining() > 0.0
            || self
                .tank
                .is_some_and(|t| t.body() == self.cradle.board.body && t.fuel() > 0.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchStage {
    #[default]
    PegStop,
    CrossToTable,
    PegTable,
    FetchFuel,
    CarryFuel,
    PressFuel,
    GripPayload,
    SeatPayload,
    ClampPayload,
    UnpinProof,
    Retreat,
    Ignite,
    Launched,
    Stopped,
}

use LaunchStage::*;

const STAGE_TIMEOUT: f32 = 12.0;
const RELEASE_COOLDOWN: f32 = 0.08;
const SAFE_STANDOFF: f32 = 2.65;

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Launcher {
    stage: LaunchStage,
    tool: bool,
    fire: bool,
    elapsed: f32,
    settle: f32,
    cooldown: f32,
    grip_wait: f32,
    carry: Carry,
    target_board: Option<PhysicsId>,
    goal: Option<NavigationGoal>,
}

struct PadFrame {
    origin: Vec2,
    up: Vec2,
    to_stop: Vec2,
    side: f32,
    ground: crate::world::BodyId,
    table_x: f32,
    table_half_w: f32,
    stop_x: f32,
    stop_half_w: f32,
    payload_x: f32,
    payload_half_w: f32,
}

impl PadFrame {
    fn read(view: LaunchView<'_>, world: &PhysicsWorld) -> Option<Self> {
        let motor = world.motion(view.jet.body())?;
        let table = world.motion(view.cradle.guides[0].timber.body)?;
        let stop = world.motion(view.cradle.guides[1].timber.body)?;
        let payload = world.motion(view.cradle.board.body)?;
        let up = Vec2::from_radians(motor.angle);
        let across = right(up);
        let side = (stop.position - motor.position).dot(across).signum();
        if side == 0.0 {
            return None;
        }
        let to_stop = across * side;
        let ground = ground_root(world, world.collider_body(view.cradle.guides[0].support)?);
        if world.body_kind(ground) == Some(BodyKind::Dynamic) {
            return None;
        }
        let half_w = |piece: LooseWood, angle: f32| {
            let along = Vec2::from_radians(angle);
            if along.dot(up).abs() < 0.5 {
                piece.half.x
            } else {
                piece.half.y
            }
        };
        let table_x = (table.position - motor.position).dot(to_stop);
        let stop_x = (stop.position - motor.position).dot(to_stop);
        let payload_x = (payload.position - motor.position).dot(to_stop);
        Some(Self {
            origin: motor.position,
            up,
            to_stop,
            side,
            ground,
            table_x,
            table_half_w: half_w(view.cradle.guides[0].timber, table.angle),
            stop_x,
            stop_half_w: half_w(view.cradle.guides[1].timber, stop.angle),
            payload_x,
            payload_half_w: half_w(view.cradle.board, payload.angle),
        })
    }

    fn px(&self, pos: Vec2) -> f32 {
        (pos - self.origin).dot(self.to_stop)
    }

    fn py(&self, pos: Vec2) -> f32 {
        (pos - self.origin).dot(self.up)
    }

    fn world_point(&self, px: f32, py: f32) -> Vec2 {
        self.origin + self.to_stop * px + self.up * py
    }

    fn walk_dir(&self, dx: f32, gain: f32, limit: f32) -> f32 {
        self.side * (dx * gain).clamp(-limit, limit)
    }

    fn table_outer_x(&self) -> f32 {
        self.table_x - self.table_half_w
    }

    /// Pick the next loose feedstock board that fits in the tank, preferring a
    /// board already close to the tank and always taking the topmost board of a
    /// stack first.
    fn pick_feedstock(
        &self,
        view: LaunchView<'_>,
        world: &PhysicsWorld,
    ) -> Option<(LooseWood, f32)> {
        let tank = view.tank?;
        let room = tank.remaining_capacity();
        if room <= 1e-5 {
            return None;
        }
        let mut best: Option<(LooseWood, f32, f32, PhysicsId)> = None;
        for &piece in view.feedstock {
            if piece.body == tank.body()
                || world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                || world.joints_on(piece.body).next().is_some()
            {
                continue;
            }
            let Some(pose) = world.motion(piece.body) else {
                continue;
            };
            let Some(mass) = world.body_mass(piece.body) else {
                continue;
            };
            if !mass.is_finite() || mass <= 0.0 || mass > room + 1e-5 {
                continue;
            }
            let Some((nearest, _)) = world.nearest_boundary_point(tank.collider(), pose.position)
            else {
                continue;
            };
            let dist = nearest.distance_to(pose.position);
            let py = self.py(pose.position);
            let better = match best {
                None => true,
                Some((_, best_dist, best_py, best_id)) => {
                    // Within the same stack/pile, always pick the higher board first.
                    if (dist - best_dist).abs() < 0.12 {
                        py > best_py + 0.01
                            || ((py - best_py).abs() <= 0.01 && piece.body.entity < best_id)
                    } else {
                        dist < best_dist
                    }
                }
            };
            if better {
                best = Some((piece, dist, py, piece.body.entity));
            }
        }
        best.map(|(piece, dist, _, _)| (piece, dist))
    }
}

impl Launcher {
    /// Inspect the live pad and pilot pose to resume seamlessly after manual
    /// play or partial assembly.
    pub fn resume(view: LaunchView<'_>, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Self {
        let mut job = Self::default();
        if view.airborne {
            job.stage = if view.has_fuel() { Ignite } else { Launched };
            return job;
        }
        let Some(frame) = PadFrame::read(view, world) else {
            job.stage = Stopped;
            return job;
        };
        let Some(suit) = pilot.snapshot(world) else {
            job.stage = Stopped;
            return job;
        };
        let pilot_px = frame.px(suit.motion.position);
        let [table_peg, stop_peg] = view.cradle.guides;
        if !stop_peg.anchored(world) {
            job.stage = PegStop;
            return job;
        }
        if !table_peg.anchored(world) {
            job.stage = if pilot_px > frame.table_outer_x() - 0.15 {
                CrossToTable
            } else {
                PegTable
            };
            return job;
        }
        if view.cradle.restrained(world) {
            job.stage = UnpinProof;
            return job;
        }
        if let Some(grip) = pilot.grip(world) {
            if grip.collider.entity == view.cradle.board.body.entity {
                job.stage = SeatPayload;
                return job;
            }
            if view
                .feedstock
                .iter()
                .any(|piece| piece.body.entity == grip.collider.entity)
            {
                job.stage = CarryFuel;
                job.target_board = Some(grip.collider.entity);
                return job;
            }
        }
        if view.cradle.mounted(world, view.jet) {
            job.stage = if view.has_fuel() {
                Retreat
            } else if let Some((_, dist)) = frame.pick_feedstock(view, world) {
                if dist <= FEED_RANGE - 0.04 {
                    PressFuel
                } else {
                    FetchFuel
                }
            } else {
                Stopped
            };
            return job;
        }
        job.stage = job.next_table_stage(&frame, view, world);
        job
    }

    pub fn stage(self) -> LaunchStage {
        self.stage
    }

    pub fn tool_held(self) -> bool {
        self.tool
    }

    pub fn fire_held(self) -> bool {
        self.fire
    }

    pub fn goal(self) -> Option<NavigationGoal> {
        self.goal
    }

    fn begin(&mut self, stage: LaunchStage) {
        self.stage = stage;
        self.elapsed = 0.0;
        self.settle = 0.0;
        self.grip_wait = 0.0;
        self.tool = false;
        self.fire = false;
        self.carry = Carry::default();
        if !matches!(stage, FetchFuel | CarryFuel) {
            self.target_board = None;
        }
    }

    fn next_table_stage(
        &self,
        frame: &PadFrame,
        view: LaunchView<'_>,
        world: &PhysicsWorld,
    ) -> LaunchStage {
        if let Some((_, dist)) = frame.pick_feedstock(view, world) {
            return if dist <= FEED_RANGE - 0.04 {
                PressFuel
            } else {
                FetchFuel
            };
        }
        if view.cradle.mounted(world, view.jet) {
            return if view.cradle.restrained(world) {
                UnpinProof
            } else if view.has_fuel() {
                Retreat
            } else {
                Stopped
            };
        }
        if frame.payload_x.abs() < 0.008 {
            ClampPayload
        } else {
            GripPayload
        }
    }

    pub fn decide(
        &mut self,
        view: LaunchView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        if matches!(self.stage, Launched | Stopped) || !dt.is_finite() || dt <= 0.0 {
            self.tool = false;
            self.fire = false;
            self.goal = None;
            return HandAction::default();
        }
        self.elapsed += dt;
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.grip_wait = (self.grip_wait - dt).max(0.0);
        self.tool = false;
        self.fire = false;
        self.goal = None;

        if view.airborne {
            if view.has_fuel() && self.elapsed < 6.0 {
                self.stage = Ignite;
                self.fire = true;
            } else {
                self.begin(Launched);
            }
            return HandAction::default();
        }

        let Some(action) = self.work(view, pilot, world, facing, dt) else {
            self.begin(Stopped);
            return HandAction {
                toggle: pilot.grip(world).is_some(),
                ..Default::default()
            };
        };
        action
    }

    fn fly_to(
        &mut self,
        frame: &PadFrame,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        goal_id: u64,
        target_px: f32,
        target_py: f32,
        dt: f32,
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        let at = frame.world_point(target_px, target_py);
        let vel = world.velocity_at_point(frame.ground, at)?;
        let goal = NavigationGoal::target(goal_id, at, vel);
        self.goal = Some(goal);
        if let Some(pack) = pilot.jetpack() {
            let control = self.carry.control(&suit, pack, goal, dt);
            Some(HandAction {
                walk: control.walk,
                jump_held: control.jump_held,
                toggle: false,
            })
        } else {
            let dx = target_px - frame.px(suit.motion.position);
            let jump_held = suit.grounded() && dx.abs() > 0.45 && self.elapsed < 0.25;
            Some(HandAction {
                walk: frame.walk_dir(dx, 1.8, 0.65),
                jump_held,
                toggle: false,
            })
        }
    }

    fn work(
        &mut self,
        view: LaunchView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        if self.elapsed > STAGE_TIMEOUT || suit.needs_get_up() || suit.swimming {
            return None;
        }
        let frame = PadFrame::read(view, world)?;
        let pilot_px = frame.px(suit.motion.position);
        let grip = pilot.grip(world);
        let [table_peg, stop_peg] = view.cradle.guides;

        match self.stage {
            PegStop => {
                if stop_peg.anchored(world) {
                    self.cooldown = RELEASE_COOLDOWN;
                    self.begin(CrossToTable);
                    return Some(HandAction::default());
                }
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let stand_x = frame.stop_x + frame.stop_half_w + pilot.spec().radius + 0.18;
                let dx = stand_x - pilot_px;
                if facing * frame.side > 0.0 {
                    return Some(HandAction {
                        walk: -frame.side * 0.05,
                        ..Default::default()
                    });
                }
                if stop_peg.fastening_point(pilot, world, facing).is_some()
                    && suit.relative_speed.abs() < 0.08
                    && self.cooldown <= 0.0
                {
                    self.tool = true;
                    return Some(HandAction::default());
                }
                Some(HandAction {
                    walk: frame.walk_dir(dx, 1.8, 0.25),
                    ..Default::default()
                })
            }

            CrossToTable => {
                if self.cooldown > 0.0 {
                    return Some(HandAction::default());
                }
                let land_x = frame.table_outer_x() - 0.76;
                if suit.grounded() && pilot_px < frame.table_outer_x() - 0.53 && self.elapsed > 0.25
                {
                    let next = if !table_peg.anchored(world) {
                        PegTable
                    } else {
                        self.next_table_stage(&frame, view, world)
                    };
                    self.begin(next);
                    return Some(HandAction::default());
                }
                self.fly_to(
                    &frame,
                    pilot,
                    world,
                    table_peg.timber.body.entity.value(),
                    land_x,
                    0.12,
                    dt,
                )
            }

            PegTable => {
                if table_peg.anchored(world) {
                    self.cooldown = RELEASE_COOLDOWN;
                    let next = self.next_table_stage(&frame, view, world);
                    self.begin(next);
                    return Some(HandAction::default());
                }
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let stand_x = frame.table_outer_x() - pilot.spec().radius - 0.225;
                let dx = stand_x - pilot_px;
                if facing * frame.side < 0.0 && dx.abs() <= 0.06 {
                    return Some(HandAction {
                        walk: frame.side * 0.05,
                        ..Default::default()
                    });
                }
                if table_peg.fastening_point(pilot, world, facing).is_some()
                    && suit.relative_speed.abs() < 0.08
                    && self.cooldown <= 0.0
                {
                    self.tool = true;
                    return Some(HandAction::default());
                }
                if dx.abs() > 0.015 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.25),
                        ..Default::default()
                    });
                }
                Some(HandAction::default())
            }

            FetchFuel => {
                if let Some(g) = grip {
                    if view
                        .feedstock
                        .iter()
                        .any(|piece| piece.body.entity == g.collider.entity)
                    {
                        self.target_board = Some(g.collider.entity);
                        self.begin(CarryFuel);
                        return Some(HandAction::default());
                    }
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let Some((board, dist)) = frame.pick_feedstock(view, world) else {
                    let next = self.next_table_stage(&frame, view, world);
                    self.begin(next);
                    return Some(HandAction::default());
                };
                if dist <= FEED_RANGE - 0.04 {
                    self.begin(PressFuel);
                    return Some(HandAction::default());
                }
                let board_pose = world.motion(board.body)?;
                let board_x = frame.px(board_pose.position);
                let board_half_w = board.half.x.max(board.half.y);
                let approach_x = board_x + board_half_w + pilot.spec().radius + 0.07;
                let dx = approach_x - pilot_px;
                if dx.abs() > 0.05 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.30),
                        ..Default::default()
                    });
                }
                if facing * frame.side > 0.0 {
                    return Some(HandAction {
                        walk: -frame.side * 0.05,
                        ..Default::default()
                    });
                }
                if suit.relative_speed.abs() < 0.10
                    && self.grip_wait <= 0.0
                    && pilot.grip_point(world, solid(board), facing).is_some()
                {
                    self.target_board = Some(board.body.entity);
                    self.grip_wait = 0.15;
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                Some(HandAction::default())
            }

            CarryFuel => {
                let Some(g) = grip else {
                    self.begin(FetchFuel);
                    return Some(HandAction::default());
                };
                let board_dist = view
                    .tank
                    .and_then(|tank| {
                        let bpos = world.motion(crate::world::BodyId::new(
                            g.collider.entity,
                            crate::world::BodyRole::PRIMARY,
                        ))?;
                        let (nearest, _) =
                            world.nearest_boundary_point(tank.collider(), bpos.position)?;
                        Some(nearest.distance_to(bpos.position))
                    })
                    .unwrap_or(f32::INFINITY);
                let drop_x = frame.table_outer_x() - 0.37;
                let dx = drop_x - pilot_px;
                if self.settle == 0.0 && board_dist > FEED_RANGE - 0.18 && dx.abs() > 0.015 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.28),
                        ..Default::default()
                    });
                }
                // Pause briefly so the carried board hangs level and lays flat on release.
                self.settle += dt;
                if self.settle < 0.25 {
                    return Some(HandAction::default());
                }
                self.begin(PressFuel);
                Some(HandAction {
                    toggle: true,
                    ..Default::default()
                })
            }

            PressFuel => {
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let Some(tank) = view.tank else {
                    let next = self.next_table_stage(&frame, view, world);
                    self.begin(next);
                    return Some(HandAction::default());
                };
                match frame.pick_feedstock(view, world) {
                    None => {
                        self.cooldown = RELEASE_COOLDOWN;
                        let next = self.next_table_stage(&frame, view, world);
                        self.begin(next);
                        return Some(HandAction::default());
                    }
                    Some((_, dist)) if dist > FEED_RANGE => {
                        self.cooldown = RELEASE_COOLDOWN;
                        self.begin(FetchFuel);
                        return Some(HandAction::default());
                    }
                    Some(_) => {}
                }
                let press_x = frame.table_outer_x() - 0.42;
                let dx = press_x - pilot_px;
                if self.settle == 0.0 && dx.abs() > 0.05 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.20),
                        ..Default::default()
                    });
                }
                if facing * frame.side <= 0.0 {
                    return Some(HandAction {
                        walk: frame.side * 0.05,
                        ..Default::default()
                    });
                }
                self.settle += dt;
                if self.settle >= 0.45
                    && self.cooldown <= 0.0
                    && (FuelPress {
                        feedstock: view.feedstock,
                    })
                    .candidate(tank, pilot, world, facing)
                    .is_some()
                {
                    self.tool = true;
                }
                Some(HandAction::default())
            }

            GripPayload => {
                if view.cradle.mounted(world, view.jet) {
                    self.begin(Retreat);
                    return Some(HandAction::default());
                }
                if let Some(g) = grip {
                    if g.collider.entity == view.cradle.board.body.entity {
                        self.begin(SeatPayload);
                        return Some(HandAction::default());
                    }
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                if frame.payload_x.abs() < 0.002 && self.elapsed > 0.25 {
                    self.begin(ClampPayload);
                    return Some(HandAction::default());
                }
                if facing * frame.side > 0.0
                    && suit.relative_speed.abs() < 0.08
                    && self.cooldown <= 0.0
                    && self.grip_wait <= 0.0
                    && pilot
                        .grip_point(world, solid(view.cradle.board), facing)
                        .is_some()
                {
                    self.begin(SeatPayload);
                    self.grip_wait = 0.15;
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let grip_x = (frame.payload_x - frame.payload_half_w - pilot.spec().radius - 0.035)
                    .min(frame.table_outer_x() - pilot.spec().radius - 0.04);
                let dx = grip_x - pilot_px;
                if dx.abs() > 0.04 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.25),
                        ..Default::default()
                    });
                }
                if facing * frame.side <= 0.0 {
                    return Some(HandAction {
                        walk: frame.side * 0.02,
                        ..Default::default()
                    });
                }
                Some(HandAction::default())
            }

            SeatPayload => {
                if grip.is_none() {
                    let next = if frame.payload_x.abs() < 0.008 {
                        ClampPayload
                    } else {
                        GripPayload
                    };
                    self.begin(next);
                    return Some(HandAction::default());
                }
                // Slide any payload (board or propellant tank) gently flush
                // against the pegged stop using live pad-frame position error.
                // A taller 35 kg tank needs modest extra lead to clear floor
                // friction and settle flat; a thin 11.25 kg board stops with
                // lighter preload so it does not rebound off the wooden stop.
                let is_tank = view.tank.is_some();
                let seat_x = -frame.payload_half_w
                    - pilot.spec().radius
                    - if is_tank { 0.20 } else { 0.236 };
                let dx = seat_x - pilot_px;
                let gap_to_stop = (0.0005 - frame.payload_x).max(0.0);
                let pace = if gap_to_stop < 0.06 {
                    (gap_to_stop * 2.5).clamp(0.035, 0.14)
                } else {
                    0.20
                };
                let payload_speed = world
                    .motion(view.cradle.board.body)
                    .zip(world.velocity_at_point(
                        frame.ground,
                        world.motion(view.cradle.board.body)?.position,
                    ))
                    .map_or(1.0, |(p, g)| (p.linear_velocity - g).length());
                let seated = frame.payload_x >= -0.0008 && payload_speed < 0.03;
                if seated || (dx.abs() < 0.015 && self.elapsed >= 2.2) {
                    self.settle += dt;
                } else {
                    self.settle = 0.0;
                }
                if self.settle >= 0.20 {
                    self.begin(ClampPayload);
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                Some(HandAction {
                    walk: if seated {
                        if is_tank { frame.side * 0.03 } else { 0.0 }
                    } else {
                        frame.walk_dir(dx, 1.8, pace)
                    },
                    ..Default::default()
                })
            }

            ClampPayload => {
                if view.cradle.mounted(world, view.jet) {
                    self.cooldown = RELEASE_COOLDOWN;
                    self.begin(Retreat);
                    return Some(HandAction::default());
                }
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                if facing * frame.side <= 0.0 {
                    return Some(HandAction {
                        walk: frame.side * 0.05,
                        ..Default::default()
                    });
                }
                self.settle += dt;
                // Wait for the payload to settle flush on the motor nose before clamping.
                if self.settle >= 2.42
                    && self.cooldown <= 0.0
                    && view.cradle.fit(pilot, world, view.jet, facing).is_some()
                {
                    self.tool = true;
                }
                Some(HandAction::default())
            }

            UnpinProof => {
                if !view.cradle.restrained(world) {
                    self.cooldown = RELEASE_COOLDOWN;
                    self.begin(Retreat);
                    return Some(HandAction::default());
                }
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let stand_x = frame.table_outer_x() - 0.24;
                let dx = stand_x - pilot_px;
                if dx.abs() > 0.08 {
                    return Some(HandAction {
                        walk: frame.walk_dir(dx, 1.8, 0.35),
                        ..Default::default()
                    });
                }
                if facing * frame.side <= 0.0 {
                    return Some(HandAction {
                        walk: frame.side * 0.05,
                        ..Default::default()
                    });
                }
                if self.cooldown <= 0.0 && view.cradle.tie(pilot, world, view.jet, facing).is_some()
                {
                    self.tool = true;
                }
                Some(HandAction::default())
            }

            Retreat => {
                if !view.has_fuel() {
                    return None;
                }
                if grip.is_some() {
                    return Some(HandAction {
                        toggle: true,
                        ..Default::default()
                    });
                }
                let standoff = -SAFE_STANDOFF;
                if suit.grounded() && pilot_px <= -2.25 {
                    let ready = view
                        .cradle
                        .ready_with_tank(pilot, world, view.jet, view.tank);
                    if ready && suit.relative_speed.abs() < 0.06 {
                        self.settle += dt;
                        if self.settle >= 0.60 {
                            self.begin(Ignite);
                            return Some(HandAction::default());
                        }
                    } else if !ready && suit.relative_speed.abs() < 0.05 {
                        // Abort cleanly if the pad is broken or exhaust is blocked
                        // once the pilot has settled clear of the pad.
                        self.settle += dt;
                        if self.settle > 1.5 {
                            return None;
                        }
                    }
                    let dx = standoff - pilot_px;
                    return Some(HandAction {
                        walk: if dx.abs() > 0.15 {
                            frame.walk_dir(dx, 1.8, 0.45)
                        } else {
                            0.0
                        },
                        ..Default::default()
                    });
                }
                // Hop cleanly over staged feedstock boards or longer escape sills
                // when jetpack is available; walk off a clear standard sill so
                // takeoff thrust does not disturb a light ungimbaled nose board.
                if pilot.jetpack().is_some()
                    && (view.tank.is_some() || !view.feedstock.is_empty())
                    && pilot_px > -2.30
                {
                    return self.fly_to(
                        &frame,
                        pilot,
                        world,
                        view.jet.body().entity.value(),
                        standoff,
                        0.18,
                        dt,
                    );
                }
                let dx = standoff - pilot_px;
                Some(HandAction {
                    walk: frame.walk_dir(dx, 1.8, 0.65),
                    ..Default::default()
                })
            }

            Ignite => {
                if !view.has_fuel() {
                    self.begin(Launched);
                    return Some(HandAction::default());
                }
                if !view
                    .cradle
                    .ready_with_tank(pilot, world, view.jet, view.tank)
                {
                    if self.elapsed > 0.35 {
                        return None;
                    }
                    return Some(HandAction::default());
                }
                self.fire = true;
                Some(HandAction::default())
            }

            Launched | Stopped => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SURFACE_GRAVITY,
        spaceling::{
            SpacelingControl, SpacelingSpec,
            joinery::{TimberPeg, VerticalFlight},
            shelter::build::{FLOORBOARD_HALF, Fastening},
        },
        thruster::{self, tank},
        world::{
            BodyId, BodyMotion, BodyRole, BodySpec, ColliderSpec, ConnectionSpec, JointId,
            JointRole, PhysicsWorldConfig,
        },
    };
    use engine_material::{Beam, Connection, WOOD};
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;

    fn timber(n: u64, half: Vec2) -> LooseWood {
        LooseWood {
            body: BodyId::new(PhysicsId::new(n), BodyRole::PRIMARY),
            half,
            rounded: false,
        }
    }

    #[test]
    fn launcher_assembles_refuels_clamps_and_fires_on_a_tilted_pad() {
        let angle = 0.28_f32;
        let turn = |v: Vec2| v.rotate_radians(angle);
        let up = turn(Vec2::Y);
        let gravity = up * -SURFACE_GRAVITY;
        let mut w = PhysicsWorld::new(PhysicsWorldConfig {
            gravity,
            solver_iterations: 8,
            ..Default::default()
        });
        let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let face = |part| ColliderId::new(floor.entity, ColliderRole::PRIMARY, part);
        let slab = |part, x, y: f32, hx, hy| {
            let mut c = ColliderSpec::cuboid(face(part), hx, hy);
            c.local_position = Vec2::new(x, y);
            c
        };
        let seat = 0.14;
        let vent = 0.112;
        let slot = thruster::HALF.y + 0.002;
        let stop_off = 0.2495;
        let table_top = seat + 2.0 * thruster::HALF.x;
        assert!(w.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                angle,
                ..Default::default()
            },
            &[
                slab(0, -3.0 - vent, seat * 0.5, 3.0, seat * 0.5),
                slab(1, 3.0 + vent, seat * 0.5, 3.0, seat * 0.5),
                slab(
                    2,
                    (slot + stop_off - 0.002) * 0.5,
                    seat + (thruster::HALF.x - 0.0015),
                    (stop_off - 0.002 - slot) * 0.5,
                    thruster::HALF.x - 0.0015,
                ),
            ],
        ));
        let table_half = Vec2::new(0.151, thruster::HALF.x);
        let stop_half = Vec2::new(0.16, 0.195);
        let table = timber(3, table_half);
        let stop = timber(4, stop_half);
        assert!(table.insert(
            &mut w,
            BodySpec {
                position: turn(Vec2::new(-slot - table_half.x, seat + table_half.y)),
                angle,
                ..Default::default()
            },
        ));
        assert!(stop.insert(
            &mut w,
            BodySpec {
                position: turn(Vec2::new(stop_off + stop_half.x, seat + stop_half.y)),
                angle,
                ..Default::default()
            },
        ));
        w.set_damping(table.body, crate::tree::DRAG, crate::tree::DRAG);
        w.set_damping(stop.body, crate::tree::DRAG, crate::tree::DRAG);

        let mut jet = Thruster::insert_with_charge(
            &mut w,
            PhysicsId::new(5),
            BodyMotion {
                position: turn(Vec2::Y * (seat + thruster::HALF.x)),
                angle: angle + FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )
        .unwrap();
        let mut tank = PropellantTank::insert(
            &mut w,
            PhysicsId::new(6),
            BodyMotion {
                position: turn(Vec2::new(-0.38, table_top + tank::HALF.x)),
                angle: angle + FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )
        .unwrap();
        let mut feedstock = Vec::new();
        for i in 0..2 {
            let piece = timber(10 + i as u64, FLOORBOARD_HALF);
            assert!(piece.insert(
                &mut w,
                BodySpec {
                    position: turn(Vec2::new(
                        -1.72,
                        seat + (2 * i + 1) as f32 * FLOORBOARD_HALF.x,
                    )),
                    angle: angle + FRAC_PI_2,
                    ..Default::default()
                },
            ));
            feedstock.push(piece);
        }
        let cradle = LaunchCradle {
            guides: [
                TimberPeg {
                    timber: table,
                    support: face(0),
                    foot: JointId::new(table.body.entity, JointRole::PRIMARY),
                },
                TimberPeg {
                    timber: stop,
                    support: face(1),
                    foot: JointId::new(stop.body.entity, JointRole::PRIMARY),
                },
            ],
            board: tank.as_payload(),
            clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
            restraint: JointId::new(tank.body().entity, JointRole::PRIMARY),
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut w,
            PhysicsId::new(2),
            turn(Vec2::new(0.92, seat + 0.45)),
            angle,
            SpacelingSpec::default(),
        )
        .unwrap();
        assert!(pilot.equip_jetpack(1.0));
        let mut facing = -1.0_f32;
        let mut tool = Fastening::default();
        let mut launcher = Launcher::default();
        let mut flight: Option<VerticalFlight> = None;
        let mut burning = false;
        let start_y = w.motion(jet.body()).unwrap().position.dot(up);

        for _ in 0..2400 {
            let view = LaunchView {
                cradle,
                jet: &jet,
                tank: Some(&tank),
                feedstock: &feedstock,
                airborne: flight.is_some(),
            };
            let hand = launcher.decide(view, &pilot, &w, facing, DT);
            let eligible = |id: ColliderId| {
                id == tank.collider() || feedstock.iter().any(|p| p.body.entity == id.entity)
            };
            pilot.control_grip(&mut w, &mut facing, hand.walk, hand.toggle, eligible);
            if launcher.tool_held() && flight.is_none() {
                if let Some(consumed) = tool.work_launch_with_press(
                    cradle,
                    &jet,
                    Some(&mut tank),
                    &feedstock,
                    &pilot,
                    &mut w,
                    facing,
                    true,
                    DT,
                ) {
                    feedstock.retain(|p| p.body.entity != consumed);
                }
            } else {
                tool.interrupt(false);
            }
            burning = if !launcher.fire_held() {
                false
            } else if let Some(ref f) = flight {
                burning && f.fire_with_tank(&mut w, &mut jet, Some(&mut tank), DT) > 0.0
            } else {
                flight = cradle.ignite_with_tank(&pilot, &mut w, &mut jet, Some(&mut tank), DT);
                flight.is_some()
            };
            pilot.apply_control(
                &mut w,
                SpacelingControl {
                    walk: hand.walk,
                    jump_held: hand.jump_held,
                },
                gravity,
                DT,
            );
            w.step(DT);
            w.clear_body_forces(jet.body());
            if launcher.stage() == LaunchStage::Launched {
                break;
            }
        }
        assert_eq!(
            launcher.stage(),
            LaunchStage::Launched,
            "launcher stalled at {:?}",
            launcher.stage()
        );
        assert!(flight.is_some(), "expected liftoff");
        assert_eq!(feedstock.len(), 0, "expected both boards pressed into fuel");
        assert_eq!(tank.fuel(), 0.0, "expected full 3 s burn");
        let climb = w.motion(jet.body()).unwrap().position.dot(up) - start_y;
        assert!(
            climb > 35.0,
            "expected >35 m climb on flat gravity, got {climb:.2} m"
        );
    }

    #[test]
    fn launcher_assembles_and_fires_a_sealed_motor_without_a_tank() {
        let gravity = -Vec2::Y * SURFACE_GRAVITY;
        let mut w = PhysicsWorld::new(PhysicsWorldConfig {
            gravity,
            solver_iterations: 8,
            ..Default::default()
        });
        let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let face = |part| ColliderId::new(floor.entity, ColliderRole::PRIMARY, part);
        let seat = 0.14;
        let vent = 0.11;
        let slot = thruster::HALF.y + 0.002;
        let stop_off = 0.25;
        let table_top = seat + 2.0 * thruster::HALF.x;
        let rect = |part, l: f32, r: f32, b: f32, t: f32| {
            let mut c = ColliderSpec::cuboid(face(part), (r - l) * 0.5, (t - b) * 0.5);
            c.local_position = Vec2::new((l + r) * 0.5, (b + t) * 0.5);
            c
        };
        assert!(w.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[
                rect(0, -12.0, -0.30, -2.0, 0.0),
                rect(1, 0.30, 12.0, -2.0, 0.0),
                rect(2, -0.495, -vent, 0.0, seat),
                rect(3, vent, 0.58, 0.0, seat),
                rect(4, slot, stop_off, seat, table_top - 0.003),
            ],
        ));
        let table_half = Vec2::new(0.151, thruster::HALF.x);
        let stop_half = Vec2::new(0.16, 0.25);
        let table = timber(3, table_half);
        let stop = timber(4, stop_half);
        let board = timber(6, FLOORBOARD_HALF);
        assert!(table.insert(
            &mut w,
            BodySpec {
                position: Vec2::new(-slot - table_half.x, seat + table_half.y),
                ..Default::default()
            },
        ));
        assert!(stop.insert(
            &mut w,
            BodySpec {
                position: Vec2::new(stop_off + stop_half.x, seat + stop_half.y),
                ..Default::default()
            },
        ));
        assert!(board.insert(
            &mut w,
            BodySpec {
                position: Vec2::new(-0.38, table_top + FLOORBOARD_HALF.x),
                angle: FRAC_PI_2,
                ..Default::default()
            },
        ));
        let mut jet = Thruster::insert(
            &mut w,
            PhysicsId::new(5),
            BodyMotion {
                position: Vec2::Y * (seat + thruster::HALF.x),
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
        )
        .unwrap();
        let cradle = LaunchCradle {
            guides: [
                TimberPeg {
                    timber: table,
                    support: face(2),
                    foot: JointId::new(table.body.entity, JointRole::PRIMARY),
                },
                TimberPeg {
                    timber: stop,
                    support: face(3),
                    foot: JointId::new(stop.body.entity, JointRole::PRIMARY),
                },
            ],
            board,
            clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
            restraint: JointId::new(board.body.entity, JointRole::PRIMARY),
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut w,
            PhysicsId::new(2),
            Vec2::new(0.92, 0.45),
            0.0,
            SpacelingSpec::default(),
        )
        .unwrap();
        assert!(pilot.equip_jetpack(1.0));
        let mut facing = -1.0_f32;
        let mut tool = Fastening::default();
        let mut launcher = Launcher::default();
        let mut flight: Option<VerticalFlight> = None;
        let mut burning = false;
        let mut apogee = 0.0_f32;
        let start_y = w.motion(jet.body()).unwrap().position.y;

        for tick in 0..1600 {
            let prev = launcher.stage();
            let view = LaunchView {
                cradle,
                jet: &jet,
                tank: None,
                feedstock: &[],
                airborne: flight.is_some(),
            };
            let hand = launcher.decide(view, &pilot, &w, facing, DT);
            assert_ne!(
                launcher.stage(),
                Stopped,
                "sealed-motor launcher halted at tick {tick} from {prev:?} (px={:?}, bx={:?}, g0={}, g1={}, fit={}, mounted={}, ready={}, ex={})",
                w.motion(pilot.body()).map(|m| m.position.x),
                w.motion(board.body).map(|m| m.position.x),
                cradle.guides[0].anchored(&w),
                cradle.guides[1].anchored(&w),
                cradle.fit(&pilot, &w, &jet, facing).is_some(),
                cradle.mounted(&w, &jet),
                cradle.ready(&pilot, &w, &jet),
                jet.exhaust_clear(&w),
            );
            assert!(
                !matches!(launcher.stage(), FetchFuel | CarryFuel | PressFuel),
                "sealed-motor launch must skip refueling stages"
            );
            pilot.control_grip(&mut w, &mut facing, hand.walk, hand.toggle, |id| {
                id == solid(board)
            });
            if launcher.tool_held() && flight.is_none() {
                tool.work_launch(cradle, &jet, &pilot, &mut w, facing, true, DT);
            } else {
                tool.interrupt(false);
            }
            burning = if !launcher.fire_held() {
                false
            } else if let Some(ref f) = flight {
                burning && f.fire(&mut w, &mut jet, DT) > 0.0
            } else {
                flight = cradle.ignite(&pilot, &mut w, &mut jet, DT);
                flight.is_some()
            };
            pilot.apply_control(
                &mut w,
                SpacelingControl {
                    walk: hand.walk,
                    jump_held: hand.jump_held,
                },
                gravity,
                DT,
            );
            w.step(DT);
            w.clear_body_forces(jet.body());
            apogee = apogee.max(w.motion(jet.body()).unwrap().position.y - start_y);
            if launcher.stage() == LaunchStage::Launched {
                break;
            }
        }
        for _ in 0..180 {
            w.step(DT);
            apogee = apogee.max(w.motion(jet.body()).unwrap().position.y - start_y);
        }
        assert_eq!(launcher.stage(), LaunchStage::Launched);
        assert!(flight.is_some(), "expected sealed-motor liftoff");
        assert_eq!(jet.remaining(), 0.0, "expected full 1 s burn");
        assert!(
            apogee > 15.0 && apogee < 26.0,
            "expected ~19 m sealed-motor apogee, got {apogee:.2} m"
        );
    }

    #[test]
    fn launcher_halts_cleanly_if_exhaust_is_blocked_without_spending_propellant() {
        let gravity = -Vec2::Y * SURFACE_GRAVITY;
        let mut w = PhysicsWorld::new(PhysicsWorldConfig {
            gravity,
            solver_iterations: 8,
            ..Default::default()
        });
        let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let face = |part| ColliderId::new(floor.entity, ColliderRole::PRIMARY, part);
        // Solid rock right beneath the nozzle: exhaust is permanently blocked!
        let mut solid_ground = ColliderSpec::cuboid(face(0), 5.0, 0.25);
        solid_ground.local_position = Vec2::new(0.0, -0.25);
        assert!(w.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[solid_ground],
        ));
        let table = timber(3, Vec2::new(0.151, thruster::HALF.x));
        let stop = timber(4, Vec2::new(0.16, 0.22));
        for (piece, x) in [(table, -0.273), (stop, 0.41)] {
            let y = piece.half.y;
            assert!(piece.insert(
                &mut w,
                BodySpec {
                    position: Vec2::new(x, y),
                    ..Default::default()
                },
            ));
            let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
            w.insert_connection(
                foot,
                ConnectionSpec {
                    root_body: floor,
                    body: piece.body,
                    root: Vec2::new(x, 0.0),
                    axis: Vec2::Y,
                    connection: Connection::new(WOOD, Beam::new(0.15, 0.15, 2.0 * y)).unwrap(),
                    bends: false,
                },
            )
            .unwrap();
        }
        let jet = Thruster::insert(
            &mut w,
            PhysicsId::new(5),
            BodyMotion {
                position: Vec2::Y * thruster::HALF.x,
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
        )
        .unwrap();
        let board = timber(6, FLOORBOARD_HALF);
        assert!(board.insert(
            &mut w,
            BodySpec {
                position: Vec2::Y * (2.0 * thruster::HALF.x + FLOORBOARD_HALF.x),
                angle: FRAC_PI_2,
                ..Default::default()
            },
        ));
        let clamp = JointId::new(jet.body().entity, JointRole::PRIMARY);
        w.insert_connection(
            clamp,
            ConnectionSpec {
                root_body: board.body,
                body: jet.body(),
                root: Vec2::Y * (2.0 * thruster::HALF.x),
                axis: -Vec2::Y,
                connection: Connection::new(
                    WOOD,
                    Beam::new(0.10, thruster::HALF.y, thruster::HALF.x),
                )
                .unwrap(),
                bends: false,
            },
        )
        .unwrap();
        let cradle = LaunchCradle {
            guides: [
                TimberPeg {
                    timber: table,
                    support: face(0),
                    foot: JointId::new(table.body.entity, JointRole::PRIMARY),
                },
                TimberPeg {
                    timber: stop,
                    support: face(0),
                    foot: JointId::new(stop.body.entity, JointRole::PRIMARY),
                },
            ],
            board,
            clamp,
            restraint: JointId::new(board.body.entity, JointRole::PRIMARY),
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut w,
            PhysicsId::new(2),
            Vec2::new(-2.65, 0.45),
            0.0,
            SpacelingSpec::default(),
        )
        .unwrap();
        let view = LaunchView {
            cradle,
            jet: &jet,
            tank: None,
            feedstock: &[],
            airborne: false,
        };
        let mut launcher = Launcher::resume(view, &pilot, &w);
        assert_eq!(launcher.stage(), LaunchStage::Retreat);
        for _ in 0..240 {
            let hand = launcher.decide(view, &pilot, &w, 1.0, DT);
            pilot.apply_control(
                &mut w,
                SpacelingControl {
                    walk: hand.walk,
                    jump_held: hand.jump_held,
                },
                gravity,
                DT,
            );
            w.step(DT);
            if launcher.stage() == LaunchStage::Stopped {
                break;
            }
        }
        assert_eq!(launcher.stage(), LaunchStage::Stopped);
        assert!(!launcher.fire_held());
        assert_eq!(jet.remaining(), thruster::BURN_SECONDS);
    }
}
