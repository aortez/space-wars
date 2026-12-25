//! Living Clock progression from a completed home and powered workshop mill to
//! an autonomous rocket launch:
//!
//! 1. After a stranded spaceling builds its home (e.g. a treehouse in real
//!    evergreen boughs) and settles quietly inside for `HOME_DWELL_BEFORE_LAUNCH`,
//!    it checks that its horizontal workshop mill on the Clock floor still has
//!    a salvaged thruster (`>= 0.25 s` remaining charge) and uncut `PlankCut::Floor`
//!    stock (`THIRD_DECK`), plus a clear bank site for an elevated launch trestle.
//! 2. It exits its treehouse cleanly, flies down to its mill, unpins the mill
//!    block if previously secured against a storm, saws one real `11.25 kg`
//!    `PlankCut::Floor` board via canonical `Sawyer` + `Evergreen::saw_plank`,
//!    and unclamps its same salvaged `pod::POD_JET` via `TestStand::unmount_low`.
//! 3. It constructs the elevated timber launch trestle (`PadLaunch::insert_with_parts`)
//!    with that exact salvaged thruster and freshly milled `Evergreen` board
//!    (leaving its treehouse intact), flies onto the deck, and hands off to
//!    canonical `Launcher` to press the board into `1.50 s` of propellant and
//!    launch straight out the top of the Clock frame (`~73 m` apogee).

use super::*;
use crate::evergreen::Evergreen;
use engine_rapier::spaceling::{
    joinery::{PlankCut, TestStand},
    shelter::mill::{MillView, SawStage, Sawyer},
};

/// Continuous quiet ticks spent inside a completed home before the spaceling
/// advances to milling rocket propellant and building a launch trestle
/// (`4 minutes`, well beyond existing inter-storm shelter tests and well inside
/// the 20-minute living Clock visit).
pub(crate) const HOME_DWELL_BEFORE_LAUNCH: u64 = 4 * 60 * SECOND;

const SET_PIN: u64 = SECOND;
const SET_CLAMP: u64 = 3 * SECOND / 10;
const MIN_MOTOR_CHARGE: f32 = 0.25;
const PREP_STAGE_TIMEOUT: u64 = 45 * SECOND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrepStage {
    DescendToMill,
    UnpinMill,
    MillPropellant,
    UnclampMotor,
    ResawSecondBoard,
    BuildTrestle,
    Stopped,
}

pub(crate) struct LaunchPrep {
    pub(crate) stage: PrepStage,
    pub(crate) stand: TestStand,
    pub(crate) jet: Thruster,
    pub(crate) pad_x: f32,
    exit_side: Option<f32>,
    sawyer: Sawyer,
    fastening: Fastening,
    cut_ready: bool,
    pub(crate) fuel_boards: Vec<LooseWood>,
    steady: u64,
    pub(crate) hand: Option<Vec2>,
    since: u64,
    paused: bool,
}

impl LaunchPrep {
    fn new(stand: TestStand, jet: Thruster, pad_x: f32, exit_side: Option<f32>, age: u64) -> Self {
        Self {
            stage: PrepStage::DescendToMill,
            stand,
            jet,
            pad_x,
            exit_side,
            sawyer: Sawyer::replacement(),
            fastening: Fastening::default(),
            cut_ready: false,
            fuel_boards: Vec::with_capacity(2),
            steady: 0,
            hand: None,
            since: age,
            paused: false,
        }
    }

    fn enter(&mut self, stage: PrepStage, age: u64) {
        self.stage = stage;
        self.since = age;
        self.steady = 0;
        self.hand = None;
        self.cut_ready = false;
        self.fastening = Fastening::default();
    }

    pub(crate) fn saw_progress(&self) -> Option<(Vec2, f32)> {
        if self.stage == PrepStage::ResawSecondBoard {
            let hand = self.hand?;
            return Some((hand, (self.steady as f32 / SET_PIN as f32).clamp(0.0, 1.0)));
        }
        self.fastening
            .sawing()
            .then_some((self.fastening.hand()?, self.fastening.progress()))
    }

    pub(crate) fn pause(&mut self, world: &mut PhysicsWorld, spaceling: &mut SpacelingAssembly) {
        if self.stage == PrepStage::Stopped {
            return;
        }
        spaceling.release_grip(world);
        self.fastening = Fastening::default();
        self.cut_ready = false;
        self.steady = 0;
        self.hand = None;
        self.paused = true;
    }

    /// Execute a completed saw pass once `grove` becomes mutable after step
    /// decisions, matching `Workshop::cut_stock`.
    pub(crate) fn cut_stock(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        grove: &mut [Evergreen],
        facing: f32,
    ) -> bool {
        if !std::mem::take(&mut self.cut_ready) {
            return true;
        }
        if self.stage == PrepStage::ResawSecondBoard {
            return self.resaw_unclamped_stub(world, grove);
        }
        if self.stage != PrepStage::MillPropellant {
            return true;
        }
        let Some(plank) = grove.iter_mut().find_map(|tree| {
            tree.saw_plank(
                world,
                pilot,
                &mut self.stand,
                &self.jet,
                facing,
                PlankCut::Floor,
            )
        }) else {
            return false;
        };
        self.stand.foot = house_pin(self.stand.timber.body);
        self.fuel_boards.push(plank);
        true
    }

    /// Hand-saw one final `11.25 kg` (`0.075 m`) `PlankCut::Floor` board off
    /// the now-unclamped `41.25 kg` (`0.275 m × 0.50 m`) mill stub block,
    /// conserving exact timber mass (`41.25 -> 30.00 kg + 11.25 kg`).
    fn resaw_unclamped_stub(&mut self, world: &mut PhysicsWorld, grove: &mut [Evergreen]) -> bool {
        let wood = self.stand.timber;
        let Some(pose) = world.motion(wood.body) else {
            return false;
        };
        let x = Vec2::from_radians(pose.angle);
        let local = if x.dot(Vec2::Y).abs() > 0.5 {
            Vec2::X
        } else {
            Vec2::Y
        };
        let normal = local.rotate_radians(pose.angle);
        let normal = normal * normal.dot(Vec2::Y).signum();
        let height = wood.half.dot(local);
        let cut = PlankCut::Floor.thickness() * 0.5;
        if height <= cut + 0.04 {
            return false;
        }
        let new_stub_half = wood.half - local * cut;
        let board_half = wood.half - local * (height - cut);
        let stub_pos = pose.position - normal * cut;
        let board_pos = pose.position + normal * (height - cut);

        let mut stub_collider = ColliderSpec::cuboid(
            ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0),
            new_stub_half.x,
            new_stub_half.y,
        );
        stub_collider.density = 0.30;
        stub_collider.friction = 0.7;
        stub_collider.restitution = 0.0;
        if !world.replace_colliders(wood.body, ColliderRole::PRIMARY, &[stub_collider])
            || !world.refresh_mass_properties(wood.body)
            || !world.set_pose(wood.body, stub_pos, pose.angle, true)
        {
            return false;
        }
        self.stand.timber.half = new_stub_half;
        for tree in grove.iter_mut() {
            if tree.shrink_offcut(wood.body, new_stub_half) {
                break;
            }
        }
        let Some(board) = insert_timber(world, FEEDSTOCK[1], board_half, board_pos, pose.angle, 0)
        else {
            return false;
        };
        self.fuel_boards.push(board);
        true
    }

    fn mill_approach_x(&self, world: &PhysicsWorld) -> Option<f32> {
        let block_x = world.motion(self.stand.timber.body)?.position.x;
        let jet_x = world.motion(self.jet.body())?.position.x;
        let out = (jet_x - block_x).signum();
        if self.stand.anchored(world) {
            // Stand on the bare end to withdraw the storm pin first.
            Some(block_x - out * 0.72)
        } else {
            // Stand behind the motor nozzle ready for Sawyer and unclamping.
            Some(jet_x + out * 0.65)
        }
    }
}

/// Choose a clear bank x-coordinate for the elevated timber launch trestle on
/// the live Clock floor, clear of the drain, evergreen trunks, the horizontal
/// workshop mill, the pilot's home, and any loose floor timber.
pub(crate) fn choose_pad_x(
    layout: Layout,
    grove: &[Evergreen],
    world: &PhysicsWorld,
    mill_x: f32,
    home_x: f32,
    except: &[PhysicsId],
) -> Option<f32> {
    let floor_y = layout.floor_y;
    let min_x = layout.bounds_min.x + layout.frame_width + 4.2;
    let max_x = layout.bounds_max.x - layout.frame_width - 2.2;
    let drain = layout.drain_half_width() + 0.5;
    let tree_xs: Vec<f32> = grove
        .iter()
        .filter_map(|tree| world.motion(tree.ball()).map(|m| m.position.x))
        .collect();

    let mut best: Option<(f32, f32)> = None;
    let mut x = min_x;
    while x <= max_x {
        let left_edge = x - LEFT_SILL_OUTER - 0.15;
        let right_edge = x + VENT_HALF + 2.0 * RIGHT_SILL_HALF_X + 0.15;
        let clear_of_drain = left_edge > drain || right_edge < -drain;
        let clear_of_trees = tree_xs.iter().all(|&tx| (tx - x).abs() > 6.5);
        let clear_of_mill = (mill_x - x).abs() > 4.6;
        let clear_of_home = (home_x - x).abs() > 4.6;
        let slabs_ok = find_floor_body(world, x + LEFT_SILL_CENTER_X, floor_y).is_some()
            && find_floor_body(world, x + RIGHT_SILL_CENTER_X, floor_y).is_some();
        let lane_ok = clear_of_drain
            && clear_of_trees
            && clear_of_mill
            && clear_of_home
            && slabs_ok
            && scavenging::lane_clear(world, except, left_edge, right_edge, floor_y, 2.8);
        if lane_ok {
            let dist = (x - mill_x).abs();
            if best.is_none_or(|(_, best_dist)| dist < best_dist) {
                best = Some((x, dist));
            }
        }
        x += 1.0;
    }
    best.map(|(x, _)| x)
}

fn timber_handle(id: ColliderId) -> bool {
    canonical::EVERGREEN.contains(&id.entity.value())
}

impl Stranded {
    #[cfg(test)]
    pub(crate) fn fast_forward_home_dwell(&mut self) {
        self.home_quiet_ticks = HOME_DWELL_BEFORE_LAUNCH;
    }

    pub(in crate::stranded) fn pause_launch_prep(&mut self, world: &mut PhysicsWorld) {
        if let Some(prep) = &mut self.launch_prep {
            prep.pause(world, &mut self.spaceling);
        }
    }

    /// After dwelling quietly inside a finished treehouse/home with an intact
    /// horizontal mill (`can_saw_floor`) and a fueled salvaged pod thruster,
    /// transition into milling rocket propellant and building the launch pad.
    pub(in crate::stranded) fn try_start_launch_prep(
        &mut self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        if self.launch.is_some() || self.launch_prep.is_some() {
            self.home_quiet_ticks = 0;
            return false;
        }
        let inside_home = self
            .workshop
            .as_ref()
            .is_some_and(|shop| shop.stage == workshop::Stage::Inside);
        if !inside_home || !around.quiet_floor() {
            self.home_quiet_ticks = 0;
            return false;
        }
        if suit.grounded() && !suit.needs_get_up() {
            self.home_quiet_ticks += 1;
        }
        if self.home_quiet_ticks < HOME_DWELL_BEFORE_LAUNCH || self.spaceling.energy() < 0.90 {
            return false;
        }
        let Some(shop) = self.workshop.as_ref() else {
            return false;
        };
        let Some(stand) = shop.stand else {
            return false;
        };
        if !stand.clamped(world, &shop.jet) || shop.jet.remaining() < MIN_MOTOR_CHARGE {
            return false;
        }
        let Some(mill_pose) = world.motion(stand.timber.body) else {
            return false;
        };
        let floor_y = self.layout.floor_y;
        if (mill_pose.position.y - floor_y).abs() > 0.65 {
            return false;
        }
        let has_stock = around
            .grove
            .iter()
            .any(|tree| tree.can_saw_floor(world, stand.timber.body));
        if !has_stock {
            return false;
        }
        let except = [body().entity, shop.jet.body().entity];
        let Some(pad_x) = choose_pad_x(
            self.layout,
            around.grove,
            world,
            mill_pose.position.x,
            self.feet.x,
            &except,
        ) else {
            return false;
        };
        let exit_side = shop.home_exit_side();
        let shop = self.workshop.take().expect("checked workshop");
        self.home_quiet_ticks = 0;
        self.launch_prep = Some(LaunchPrep::new(stand, shop.jet, pad_x, exit_side, self.age));
        true
    }

    pub(in crate::stranded) fn tend_launch_prep(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(mut prep) = self.launch_prep.take() else {
            return false;
        };
        if prep.stage == PrepStage::Stopped {
            self.launch_prep = Some(prep);
            return false;
        }
        if !around.quiet_floor() {
            prep.pause(world, &mut self.spaceling);
            self.launch_prep = Some(prep);
            return false;
        }
        if !world.contains_body(prep.jet.body())
            || !world.contains_body(prep.stand.timber.body)
            || self.age.saturating_sub(prep.since) > PREP_STAGE_TIMEOUT
        {
            prep.enter(PrepStage::Stopped, self.age);
            self.launch_prep = Some(prep);
            return false;
        }
        if prep.paused {
            prep.paused = false;
            prep.since = self.age;
            if prep.stage != PrepStage::BuildTrestle {
                prep.stage = PrepStage::DescendToMill;
            }
        }

        let floor_y = self.layout.floor_y;
        match prep.stage {
            PrepStage::DescendToMill => {
                // Step smoothly out from under a treehouse roof eave before
                // engaging the jetpack down to the floor mill.
                if let Some(side) = prep.exit_side {
                    if suit.grounded() && self.feet.y > floor_y + 0.55 {
                        self.facing = side;
                        self.control.walk = side * 0.45;
                        if self.phase != Phase::Walking {
                            self.enter(Phase::Walking);
                        }
                        self.place = Place::Floor(self.feet);
                        self.launch_prep = Some(prep);
                        return true;
                    }
                    prep.exit_side = None;
                }
                let Some(target_x) = prep.mill_approach_x(world) else {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                };
                let target = Vec2::new(target_x, floor_y);
                let on_floor = suit.grounded() && (self.feet.y - floor_y).abs() <= 0.35;
                if !on_floor || (self.feet.x - target_x).abs() > 1.8 {
                    if suit.grounded() && !suit.needs_get_up() && self.spaceling.energy() < 0.70 {
                        // Recharge briefly on the floor before hopping over.
                        if self.phase != Phase::Standing {
                            self.enter(Phase::Standing);
                        }
                        self.launch_prep = Some(prep);
                        return true;
                    }
                    let hop = if self.reachable(world, target) {
                        target
                    } else {
                        Vec2::new((self.feet.x + target_x) * 0.5, floor_y)
                    };
                    self.fly(Place::Floor(hop));
                    self.launch_prep = Some(prep);
                    return true;
                }
                if prep.stand.anchored(world) {
                    prep.enter(PrepStage::UnpinMill, self.age);
                } else if prep.fuel_boards.len() >= 2 && !prep.stand.clamped(world, &prep.jet) {
                    prep.enter(PrepStage::BuildTrestle, self.age);
                } else if !prep.fuel_boards.is_empty() && !prep.stand.clamped(world, &prep.jet) {
                    prep.enter(PrepStage::ResawSecondBoard, self.age);
                } else if !prep.fuel_boards.is_empty() {
                    prep.enter(PrepStage::UnclampMotor, self.age);
                } else {
                    prep.sawyer = Sawyer::replacement();
                    prep.enter(PrepStage::MillPropellant, self.age);
                }
                self.launch_prep = Some(prep);
                return true;
            }
            PrepStage::UnpinMill => {
                if !prep.stand.anchored(world) {
                    prep.sawyer = Sawyer::replacement();
                    prep.enter(PrepStage::MillPropellant, self.age);
                    self.launch_prep = Some(prep);
                    return true;
                }
                let Some(block_x) = world.motion(prep.stand.timber.body).map(|m| m.position.x)
                else {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                };
                let Some(jet_x) = world.motion(prep.jet.body()).map(|m| m.position.x) else {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                };
                let out = (jet_x - block_x).signum();
                let stand_x = block_x - out * 0.62;
                let dx = stand_x - self.feet.x;
                self.facing = out;
                if dx.abs() > 0.08 {
                    prep.steady = 0;
                    prep.hand = None;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control.walk = (dx * 1.6).clamp(-0.35, 0.35);
                } else {
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    prep.hand = prep
                        .stand
                        .unpinning_point(&self.spaceling, world, self.facing);
                    prep.steady = if prep.hand.is_some() {
                        prep.steady + 1
                    } else {
                        0
                    };
                    if prep.steady >= SET_PIN {
                        if prep.stand.unpin(&self.spaceling, world, self.facing) {
                            prep.sawyer = Sawyer::replacement();
                            prep.enter(PrepStage::MillPropellant, self.age);
                        } else {
                            prep.enter(PrepStage::Stopped, self.age);
                            self.launch_prep = Some(prep);
                            return false;
                        }
                    }
                }
                self.place = Place::Floor(self.feet);
                self.launch_prep = Some(prep);
                return true;
            }
            PrepStage::MillPropellant => {
                prep.fuel_boards.retain(|p| world.contains_body(p.body));
                if !prep.fuel_boards.is_empty() {
                    self.spaceling.release_grip(world);
                    prep.enter(PrepStage::UnclampMotor, self.age);
                    self.launch_prep = Some(prep);
                    return true;
                }
                if !prep.stand.clamped(world, &prep.jet) {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                }
                let mill = MillView {
                    stand: prep.stand,
                    jet: &prep.jet,
                    planks: &prep.fuel_boards,
                };
                let action = prep
                    .sawyer
                    .decide(mill, &self.spaceling, world, self.facing, DT);
                if prep.sawyer.stage() == SawStage::Stopped {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                }
                prep.cut_ready = prep.fastening.work_mill(
                    mill,
                    &self.spaceling,
                    world,
                    self.facing,
                    prep.sawyer.tool_held(),
                    DT,
                );
                prep.hand = prep.fastening.hand();
                let phase = if action.walk == 0.0 {
                    Phase::Standing
                } else {
                    Phase::Walking
                };
                if self.phase != phase {
                    self.enter(phase);
                }
                self.spaceling.control_grip(
                    world,
                    &mut self.facing,
                    action.walk,
                    action.toggle,
                    timber_handle,
                );
                self.control = SpacelingControl {
                    walk: action.walk,
                    jump_held: action.jump_held,
                };
                self.place = Place::Floor(self.feet);
                self.launch_prep = Some(prep);
                return true;
            }
            PrepStage::UnclampMotor => {
                prep.fuel_boards.retain(|p| world.contains_body(p.body));
                if prep.fuel_boards.is_empty() {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                }
                if !prep.stand.clamped(world, &prep.jet) {
                    prep.enter(PrepStage::ResawSecondBoard, self.age);
                    self.launch_prep = Some(prep);
                    return true;
                }
                let (Some(block_x), Some(jet_x)) = (
                    world.motion(prep.stand.timber.body).map(|m| m.position.x),
                    world.motion(prep.jet.body()).map(|m| m.position.x),
                ) else {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                };
                let out = (jet_x - block_x).signum();
                let desired_x = jet_x + out * 0.36;
                let dx = desired_x - self.feet.x;
                self.facing = -out;
                prep.hand =
                    prep.stand
                        .low_unclamping_point(&self.spaceling, world, &prep.jet, self.facing);
                if prep.hand.is_none() && dx.abs() > 0.015 {
                    prep.steady = 0;
                    if self.phase != Phase::Walking {
                        self.enter(Phase::Walking);
                    }
                    self.control.walk = (dx * 1.5).clamp(-0.20, 0.20);
                } else {
                    if self.phase != Phase::Standing {
                        self.enter(Phase::Standing);
                    }
                    prep.steady = if prep.hand.is_some() {
                        prep.steady + 1
                    } else {
                        0
                    };
                    if prep.steady >= SET_CLAMP {
                        if prep.stand.unmount_low(
                            &mut self.spaceling,
                            world,
                            &prep.jet,
                            self.facing,
                        ) {
                            prep.enter(PrepStage::ResawSecondBoard, self.age);
                        } else {
                            prep.enter(PrepStage::Stopped, self.age);
                            self.launch_prep = Some(prep);
                            return false;
                        }
                    }
                }
                self.place = Place::Floor(self.feet);
                self.launch_prep = Some(prep);
                return true;
            }
            PrepStage::ResawSecondBoard => {
                prep.fuel_boards.retain(|p| world.contains_body(p.body));
                if prep.fuel_boards.len() >= 2 {
                    prep.enter(PrepStage::BuildTrestle, self.age);
                    self.launch_prep = Some(prep);
                    return true;
                }
                let Some(pose) = world.motion(prep.stand.timber.body) else {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                };
                if self.phase != Phase::Standing {
                    self.enter(Phase::Standing);
                }
                let side = (pose.position.x - self.feet.x).signum();
                self.facing = if side == 0.0 { 1.0 } else { side };
                prep.hand = Some(pose.position + Vec2::Y * 0.06);
                prep.steady += 1;
                if prep.steady >= SET_PIN {
                    prep.cut_ready = true;
                }
                self.place = Place::Floor(self.feet);
                self.launch_prep = Some(prep);
                return true;
            }
            PrepStage::BuildTrestle => {
                prep.fuel_boards.retain(|p| world.contains_body(p.body));
                if prep.fuel_boards.is_empty() {
                    prep.enter(PrepStage::Stopped, self.age);
                    self.launch_prep = Some(prep);
                    return false;
                }
                let charge = prep.jet.remaining();
                let mut except = vec![body().entity, prep.jet.body().entity];
                except.extend(prep.fuel_boards.iter().map(|b| b.body.entity));
                let mill_x = world
                    .motion(prep.stand.timber.body)
                    .map_or(self.feet.x, |m| m.position.x);
                let pad_x = choose_pad_x(
                    self.layout,
                    around.grove,
                    world,
                    mill_x,
                    self.feet.x,
                    &except,
                )
                .unwrap_or(prep.pad_x);
                let Some(mut pad) = PadLaunch::insert_with_parts(
                    world,
                    self.layout,
                    pad_x,
                    charge,
                    Some(prep.jet),
                    Some(prep.fuel_boards),
                ) else {
                    return false;
                };
                // Pilot starts on the floor beside its old workshop mill and
                // physically flies up onto the launch trestle to assemble it.
                pad.paused = true;
                self.launch = Some(pad);
                return true;
            }
            PrepStage::Stopped => {
                self.launch_prep = Some(prep);
                return false;
            }
        }
    }
}
