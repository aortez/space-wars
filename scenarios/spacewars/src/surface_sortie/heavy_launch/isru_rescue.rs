//! Autonomous In-Situ Resource Utilization (ISRU) planetary rescue controller
//! (`IsruRescueLauncher`):
//!
//! Starts on intact, unexcavated rotating planetary rock with **zero**
//! pre-staged propellant blocks, an empty cantilevered gantry, unanchored rail
//! sills, and the salvaged dry 45 kg heavy tank scattered on bare planetary
//! rock beside a natural golden `ORE` deposit:
//!
//! 1. `AnchorLeftSill` -> `AnchorRightSill`: bolt both unanchored rail sills
//!    dead-level into solid intact rotating rock (`RB / J`, `1.0 s` each).
//! 2. `ExcavateTrench`: mine a real `2.2 m` heavy exhaust trench through the
//!    `0.42 m` open throat with the aimed `SurfaceMiningAction` laser until
//!    read-only `current_cuboid_is_clear` confirms `>= 2.0 m` exhaust clearance.
//! 3. `SalvageTank`: traverse off the pad to the salvaged dry 45 kg heavy tank
//!    on bare planetary rock, grip it (`Down / S`), and jetpack-airlift it over
//!    the `1.6 m` gantry lip onto `GANTRY_DECK` using canonical `Carry::over_ledge`.
//! 4. `MineOre` -> `HaulOre` (×2): quarry real golden `ORE` (`MaterialId(2)`,
//!    hardness `180`) cells out of the natural surface vein to calve two real
//!    75 kg mineral ore boulders, then grip and jetpack-airlift each 75 kg ore
//!    boulder up onto `GANTRY_DECK`.
//! 5. `StageBehindSled` -> `Rendezvous`: hop behind the crawler sled and hand
//!    straight over to canonical `RendezvousLauncher` + `CrewLauncher` to roll
//!    the booster over the hand-mined pit, lock, clamp the salvaged tank, press
//!    both self-mined ore boulders into 150 kg of live propellant, launch into
//!    a gimbaled gravity turn, stage separate, fly microgravity EVA to a cyan
//!    hull airlock, board the orbiting Spacewars starship, and fly away.

use super::*;
use crate::surface_sortie::material::SurfaceMiningAction;
use engine_rapier::{navigation::NavigationGoal, spaceling::jetpack::Carry};

const MINING_STAGE_TICKS: u32 = 1_600;
const MOVE_STAGE_TICKS: u32 = 2_800;
const LEFT_ANCHOR_X: f32 = -3.68;
const RIGHT_ANCHOR_X: f32 = 2.38;
const RIM_STAND_X: f32 = 0.24;
const REQUIRED_TRENCH_DEPTH: f32 = 2.15;
const GANTRY_LEFT_EDGE_X: f32 = -3.384;
const TANK_STAGING_X: f32 = -0.74;
const ORE_STAGING_XS: [f32; 2] = [-2.82, -2.18];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsruRescueStage {
    AnchorLeftSill,
    AnchorRightSill,
    ExcavateTrench,
    SalvageTank,
    MineOre,
    HaulOre,
    StageBehindSled,
    Rendezvous(RendezvousStage),
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct IsruRescueLauncher {
    stage: IsruRescueStage,
    rendezvous: Option<RendezvousLauncher>,
    carry: Option<Carry>,
    target_ore: Option<PhysicsId>,
    stage_ticks: u32,
    settle_ticks: u16,
    grip_cooldown: u8,
    cycle_cooldown: u8,
    prev_jump: bool,
    sweep: u32,
}

impl IsruRescueLauncher {
    pub fn stage(&self) -> IsruRescueStage {
        self.stage
    }

    pub(crate) fn resume(state: &SurfaceSortieState) -> Option<Self> {
        let obs = state.heavy_launch(0)?;
        if !obs.field_prep || !obs.isru_mode {
            return None;
        }
        let mut me = Self {
            stage: IsruRescueStage::Stopped,
            rendezvous: None,
            carry: None,
            target_ore: None,
            stage_ticks: 0,
            settle_ticks: 0,
            grip_cooldown: 0,
            cycle_cooldown: 0,
            prev_jump: false,
            sweep: 0,
        };
        if obs.broken || (!obs.boarded && obs.target_ship.is_none()) {
            return Some(me);
        }
        if obs.boarded || obs.airborne {
            let rendezvous = RendezvousLauncher::resume(state)?;
            me.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
            me.rendezvous = Some(rendezvous);
            return Some(me);
        }
        let needed_blocks = ((obs.tank.capacity - obs.tank.fuel) / 0.075).round() as usize;
        if obs.sills[0].is_none() {
            me.stage = IsruRescueStage::AnchorLeftSill;
        } else if obs.sills[1].is_none() {
            me.stage = IsruRescueStage::AnchorRightSill;
        } else if !obs.trench_clear || obs.trench_depth < REQUIRED_TRENCH_DEPTH {
            me.stage = IsruRescueStage::ExcavateTrench;
        } else if !obs.tank_on_gantry {
            me.stage = IsruRescueStage::SalvageTank;
        } else if obs.ore_on_gantry < needed_blocks {
            if ground_ore_boulder(state).is_some() {
                me.stage = IsruRescueStage::HaulOre;
            } else {
                me.stage = IsruRescueStage::MineOre;
            }
        } else {
            let behind_sled = state
                .spaceling_snapshot(0)
                .zip(state.heavy_pad_pose())
                .is_some_and(|(s, (o, _, r))| (s.motion.position - o).dot(r) >= 2.0);
            if obs.sled_locked || behind_sled {
                let rendezvous = RendezvousLauncher::resume(state)?;
                me.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
                me.rendezvous = Some(rendezvous);
            } else {
                me.stage = IsruRescueStage::StageBehindSled;
            }
        }
        Some(me)
    }

    fn enter(&mut self, next: IsruRescueStage) {
        self.stage = next;
        self.carry = None;
        self.stage_ticks = 0;
        self.settle_ticks = 0;
        self.prev_jump = false;
        self.cycle_cooldown = 0;
    }

    fn jump_if(&mut self, want: bool, grounded: bool) -> bool {
        let out = want && !(grounded && self.prev_jump);
        self.prev_jump = out;
        out
    }

    pub(crate) fn actions(&mut self, state: &SurfaceSortieState) -> Option<Vec<Action>> {
        let pilot = state.pilots.first()?;
        let owner = pilot.owner;
        let neutral = || {
            let mut out = SurfaceSortieAction::default()
                .with_launch(owner, false, false)
                .to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let obs = state.heavy_launch(0)?;
        if !obs.field_prep || !obs.isru_mode {
            self.stage = IsruRescueStage::Stopped;
            return Some(neutral());
        }

        if let IsruRescueStage::Rendezvous(_) = self.stage {
            let rendezvous = self.rendezvous.as_mut()?;
            let mut actions = state.rendezvous_launcher_actions(rendezvous)?.to_vec();
            actions.push(SurfaceMiningAction::default().encode(owner));
            self.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
            return Some(actions);
        }
        if self.stage == IsruRescueStage::Stopped {
            return Some(neutral());
        }
        if obs.broken || obs.target_ship.is_none() {
            self.stage = IsruRescueStage::Stopped;
            return Some(neutral());
        }

        self.stage_ticks = self.stage_ticks.saturating_add(1);
        self.grip_cooldown = self.grip_cooldown.saturating_sub(1);
        self.cycle_cooldown = self.cycle_cooldown.saturating_sub(1);

        let suit = state.spaceling_snapshot(0)?;
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose()?;
        let frame = state.planet_motion(0);
        let rel = suit.motion.position - pad_origin;
        let here = Vec2::new(rel.dot(pad_right), rel.dot(pad_up));
        let rel_v =
            suit.motion.linear_velocity - motion::point_velocity(frame, suit.motion.position);
        let vy = rel_v.dot(pad_up);
        let half_h = SurfaceSortieState::spec().half_height();
        let gantry_top = state.heavy_gantry_top();
        let pilot_body = pilot.body()?;
        let energy = pilot_body.energy();
        let holding = pilot_body.grip(&state.world.physics.world);
        let on_gantry = suit
            .support
            .is_some_and(|s| s.collider.entity == GANTRY_DECK);

        if suit.needs_get_up() {
            let mut out = SurfaceSortieAction {
                primary_held: self.stage_ticks % 18 < 6,
                ..Default::default()
            }
            .with_launch(owner, false, false)
            .to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            return Some(out);
        }

        let pack_action = |action: SurfaceSortieAction, tool: bool, mine: SurfaceMiningAction| {
            let mut out = action.with_launch(owner, tool, false).to_vec();
            out.push(mine.encode(owner));
            out
        };

        let release_wrong_grip = |this: &mut Self| {
            let toggle = this.grip_cooldown == 0;
            if toggle {
                this.grip_cooldown = 12;
            }
            pack_action(
                SurfaceSortieAction {
                    brake_held: toggle,
                    ..Default::default()
                },
                false,
                SurfaceMiningAction::default(),
            )
        };

        let tank_rel = obs.tank.position - pad_origin;
        let tank_loc = Vec2::new(tank_rel.dot(pad_right), tank_rel.dot(pad_up));
        let needed_blocks = ((obs.tank.capacity - obs.tank.fuel) / 0.075).round() as usize;

        match self.stage {
            IsruRescueStage::AnchorLeftSill => {
                if holding.is_some() {
                    return Some(release_wrong_grip(self));
                }
                if obs.sills[0].is_some() {
                    self.enter(if obs.sills[1].is_none() {
                        IsruRescueStage::AnchorRightSill
                    } else {
                        IsruRescueStage::ExcavateTrench
                    });
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_left_sill = suit.support.is_some_and(|s| s.collider.entity == LEFT_SILL);
                if on_left_sill && here.x <= -3.28 && here.x >= -4.15 {
                    let err = LEFT_ANCHOR_X - here.x;
                    if err.abs() > 0.14 {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: (err * 2.5).clamp(-0.45, 0.45),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let steady = suit.relative_speed.abs() <= 0.15;
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        steady,
                        SurfaceMiningAction::default(),
                    ));
                }
                // Hop cleanly over the scattered salvaged tank sitting at -5.15 m
                // between our spawn (-5.95 m) and LEFT_SILL (-3.68 m).
                let near_tank =
                    !obs.tank_on_gantry && (here.x - tank_loc.x).abs() < 0.85 && here.x < -4.10;
                let err = LEFT_ANCHOR_X - here.x;
                let need_lift = (near_tank && here.y < tank_loc.y + 0.55 + half_h)
                    || (here.x < -4.25 && here.x > -4.55 && here.y < SILL_TOP + 0.25 + half_h)
                    || (!suit.grounded() && here.x >= -4.05 && vy < -2.2);
                let walk = if suit.grounded() {
                    (err * 2.0).clamp(-0.55, 0.55)
                } else {
                    (err * 0.95).clamp(-0.55, 0.55)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            IsruRescueStage::AnchorRightSill => {
                if holding.is_some() {
                    return Some(release_wrong_grip(self));
                }
                if obs.sills[1].is_some() {
                    self.enter(
                        if !obs.trench_clear || obs.trench_depth < REQUIRED_TRENCH_DEPTH {
                            IsruRescueStage::ExcavateTrench
                        } else {
                            IsruRescueStage::SalvageTank
                        },
                    );
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_right_sill = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL);
                if on_right_sill && here.x >= 2.08 && here.x <= 3.05 {
                    let err = RIGHT_ANCHOR_X - here.x;
                    if err.abs() > 0.16 {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: (err * 2.5).clamp(-0.45, 0.45),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let steady = suit.relative_speed.abs() <= 0.15;
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        steady,
                        SurfaceMiningAction::default(),
                    ));
                }
                if suit.grounded() && here.x < 2.05 && energy < 0.85 {
                    return Some(neutral());
                }
                let err = RIGHT_ANCHOR_X - here.x;
                let over_obstacles = here.x < 2.05;
                let climbing_clear = over_obstacles && here.y < 1.85 + half_h;
                let brake_landing = !suit.grounded() && here.x >= 2.10 && vy < -2.2;
                let need_lift = (here.x < 2.15 && here.y < 2.15 + half_h) || brake_landing;
                let walk = if climbing_clear {
                    0.0
                } else if suit.grounded() {
                    (err * 2.0).clamp(-0.55, 0.55)
                } else {
                    (err * 1.0).clamp(-0.58, 0.58)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            IsruRescueStage::ExcavateTrench => {
                if holding.is_some() {
                    return Some(release_wrong_grip(self));
                }
                if obs.trench_clear && obs.trench_depth >= REQUIRED_TRENCH_DEPTH {
                    self.enter(if !obs.tank_on_gantry {
                        IsruRescueStage::SalvageTank
                    } else if obs.ore_on_gantry < needed_blocks {
                        if ground_ore_boulder(state).is_some() {
                            IsruRescueStage::HaulOre
                        } else {
                            IsruRescueStage::MineOre
                        }
                    } else {
                        IsruRescueStage::StageBehindSled
                    });
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_right_rim = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL)
                    && (0.18..=0.66).contains(&here.x);
                if !on_right_rim {
                    if suit.grounded() && here.x > 0.65 && energy < 0.70 {
                        return Some(neutral());
                    }
                    let err = RIM_STAND_X - here.x;
                    let over_booster = here.x > 0.55 && here.x < 2.08;
                    let climbing_clear = over_booster && here.y < 1.85 + half_h;
                    let brake_landing = !suit.grounded() && here.x <= 0.60 && vy < -2.2;
                    let need_lift = (here.x > 0.55 && here.y < 2.05 + half_h) || brake_landing;
                    let walk = if climbing_clear {
                        0.0
                    } else if suit.grounded() {
                        (err * 2.0).clamp(-0.50, 0.50)
                    } else {
                        (err * 0.90).clamp(-0.48, 0.48)
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: walk,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                let err = RIM_STAND_X - here.x;
                if err.abs() > 0.020 {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 3.0).clamp(-0.30, 0.30),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let mining = state.mining_observation(0)?;
                if !mining.armed {
                    return Some(neutral());
                }
                let want_radius = if obs.trench_depth < 1.25 { 0 } else { 1 };
                if mining.radius != want_radius {
                    let cycle = self.cycle_cooldown == 0;
                    if cycle {
                        self.cycle_cooldown = 4;
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        false,
                        SurfaceMiningAction {
                            aim: -pad_up,
                            held: false,
                            cycle,
                        },
                    ));
                }
                let sample_depth = |dx: f32| {
                    state
                        .world
                        .physics
                        .material_ground_ray(
                            0,
                            pad_origin + pad_right * dx + pad_up * SILL_TOP,
                            -pad_up,
                            6.0,
                        )
                        .map_or(6.0, |h| (h.distance - SILL_TOP).max(0.0))
                };
                let d_left = sample_depth(-0.13);
                let d_mid = sample_depth(0.0);
                let d_right = sample_depth(0.13);
                let (base_x, aim_depth): (f32, f32) = if d_mid < 2.25 {
                    (-0.08, d_mid)
                } else if d_left <= d_right {
                    (-0.14, d_left)
                } else {
                    (-0.04, d_right)
                };
                self.sweep = self.sweep.wrapping_add(1);
                let wobble: f32 = match (self.sweep / 16) % 3 {
                    1 => -0.05,
                    2 => 0.03,
                    _ => 0.0,
                };
                let clipped_right = mining.beam.is_some_and(|(_, hit)| {
                    let h = hit - pad_origin;
                    h.dot(pad_up) >= -0.02 && h.dot(pad_right) >= 0.18
                });
                let shift = if clipped_right { -0.10 } else { 0.0 };
                let origin = suit.motion.position + suit.up * 0.2;
                let target_x = (base_x + wobble + shift).clamp(-0.18, 0.02);
                let target_depth = (aim_depth + 0.45).clamp(0.45, 3.2);
                let target = pad_origin + pad_right * target_x - pad_up * target_depth;
                let aim = (target - origin).normalized();
                let hold = suit.relative_speed.abs() <= 0.12 && !clipped_right;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: if clipped_right { -0.15 } else { 0.0 },
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction {
                        aim,
                        held: hold,
                        cycle: false,
                    },
                ))
            }

            IsruRescueStage::SalvageTank => {
                if obs.tank_on_gantry && holding.is_none() {
                    self.enter(if obs.ore_on_gantry < needed_blocks {
                        if ground_ore_boulder(state).is_some() {
                            IsruRescueStage::HaulOre
                        } else {
                            IsruRescueStage::MineOre
                        }
                    } else {
                        IsruRescueStage::StageBehindSled
                    });
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let tank_collider = state.world.terrain.heavy_launch.as_ref()?.tank.collider();
                if let Some(g) = holding {
                    if g.collider != tank_collider {
                        return Some(release_wrong_grip(self));
                    }
                    let tank_target_x = if obs.scratch_pad {
                        -0.70
                    } else {
                        TANK_STAGING_X
                    };
                    return Some(self.airlift_to_gantry(
                        state,
                        &suit,
                        here,
                        tank_loc,
                        tank_target_x,
                        on_gantry,
                        gantry_top,
                        half_h,
                        owner,
                    ));
                }

                self.carry = None;
                // Approach just left of the salvaged 45 kg tank on bare ground
                // so we grip its left face facing right (+1.0) and airlift it
                // cleanly rightward onto GANTRY_DECK.
                let approach_x = tank_loc.x - 0.56;
                if here.x > -3.45 {
                    if suit.grounded() && energy < 0.85 {
                        return Some(neutral());
                    }
                    let over_pad = here.x > -3.55;
                    let climbing_clear = over_pad && here.y < 1.85 + half_h;
                    let brake_landing = !suit.grounded() && here.x <= -3.70 && vy < -2.2;
                    let need_lift = (over_pad && here.y < 2.15 + half_h) || brake_landing;
                    let walk = if climbing_clear {
                        0.0
                    } else {
                        ((approach_x - here.x) * 0.95).clamp(-0.62, 0.62)
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: walk,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // Hop cleanly over the tank if we are right next to its right side.
                if obs.scratch_pad {
                    if here.x > tank_loc.x - 0.35 && here.x < tank_loc.x + 1.15 {
                        if suit.grounded() && here.x > tank_loc.x + 0.45 && energy < 0.65 {
                            return Some(neutral());
                        }
                        let climbing =
                            here.x > tank_loc.x + 0.35 && here.y < tank_loc.y + 0.72 + half_h;
                        let need_lift = here.y < tank_loc.y + 0.92 + half_h;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: if climbing { 0.0 } else { -0.48 },
                                primary_held: self.jump_if(need_lift, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                } else if here.x > tank_loc.x - 0.20 {
                    let need_lift = here.y < tank_loc.y + 0.55 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.45,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.2).clamp(-0.48, 0.48),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if pilot.facing < 0.0 {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.14,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if state.heavy_grip_ready(tank_collider) && self.grip_cooldown == 0 {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            brake_held: true,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: 0.22,
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            IsruRescueStage::MineOre => {
                if holding.is_some() {
                    return Some(release_wrong_grip(self));
                }
                if obs.ore_on_gantry >= needed_blocks {
                    self.enter(if !obs.tank_on_gantry {
                        IsruRescueStage::SalvageTank
                    } else {
                        IsruRescueStage::StageBehindSled
                    });
                    return Some(neutral());
                }
                if let Some((boulder, _)) = ground_ore_boulder(state) {
                    self.target_ore = Some(boulder.body.entity);
                    self.enter(IsruRescueStage::HaulOre);
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let Some((ore_world, ore_loc)) = state.nearest_surface_ore_cell() else {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                };
                // Stand ~0.78 m right of the target exposed golden ORE cell so
                // the surgical radius = 0 beam shoots steeply (~50 deg) straight
                // into the ORE top face without grazing intermediate ROCK.
                let stand_x = (ore_loc.x + 0.78).clamp(-8.2, -4.65);
                if on_gantry || (here.x > -3.55 && here.y > gantry_top) {
                    if suit.grounded() && energy < 0.70 {
                        return Some(neutral());
                    }
                    let over_deck = here.x > -3.55;
                    let climbing_clear = over_deck && here.y < gantry_top + 0.75 + half_h;
                    let brake_landing = !suit.grounded() && here.x < -3.80 && vy < -2.0;
                    let need_lift =
                        (over_deck && here.y < gantry_top + 0.95 + half_h) || brake_landing;
                    let err = stand_x - here.x;
                    let walk = if climbing_clear {
                        0.0
                    } else {
                        (err * 0.90).clamp(-0.58, 0.58)
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: walk,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let err = stand_x - here.x;
                if !suit.grounded() || err.abs() > 0.32 {
                    let hop_out = suit.grounded() && err.abs() > 0.32 && here.y < -0.45;
                    let brake_landing = !suit.grounded() && vy < -2.2;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.0).clamp(-0.55, 0.55),
                            primary_held: self.jump_if(hop_out || brake_landing, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let mining = state.mining_observation(0)?;
                if !mining.armed {
                    return Some(neutral());
                }
                if mining.radius != 0 {
                    let cycle = self.cycle_cooldown == 0;
                    if cycle {
                        self.cycle_cooldown = 4;
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        false,
                        SurfaceMiningAction {
                            aim: (ore_world - (suit.motion.position + suit.up * 0.2)).normalized(),
                            held: false,
                            cycle,
                        },
                    ));
                }
                let origin = suit.motion.position + suit.up * 0.2;
                let aim = (ore_world - origin).normalized();
                let hold = suit.relative_speed.abs() <= 0.45;
                Some(pack_action(
                    SurfaceSortieAction::default(),
                    false,
                    SurfaceMiningAction {
                        aim,
                        held: hold,
                        cycle: false,
                    },
                ))
            }

            IsruRescueStage::HaulOre => {
                if obs.ore_on_gantry >= needed_blocks && holding.is_none() {
                    self.enter(if !obs.tank_on_gantry {
                        IsruRescueStage::SalvageTank
                    } else {
                        IsruRescueStage::StageBehindSled
                    });
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let slot_x = ORE_STAGING_XS[obs.ore_on_gantry.min(1)];
                if let Some(g) = holding {
                    let is_ore = state
                        .world
                        .terrain
                        .heavy_launch
                        .as_ref()
                        .is_some_and(|h| h.feedstock.iter().any(|p| solid(*p) == g.collider));
                    if !is_ore {
                        return Some(release_wrong_grip(self));
                    }
                    let boulder_pos = state
                        .world
                        .physics
                        .world
                        .collider_body(g.collider)
                        .and_then(|b| state.world.physics.world.motion(b))
                        .map(|m| m.position)?;
                    let bd = boulder_pos - pad_origin;
                    let boulder_loc = Vec2::new(bd.dot(pad_right), bd.dot(pad_up));
                    return Some(self.airlift_to_gantry(
                        state,
                        &suit,
                        here,
                        boulder_loc,
                        slot_x,
                        on_gantry,
                        gantry_top,
                        half_h,
                        owner,
                    ));
                }

                self.carry = None;
                let Some((boulder, boulder_loc)) = ground_ore_boulder(state) else {
                    self.enter(if obs.ore_on_gantry < needed_blocks {
                        IsruRescueStage::MineOre
                    } else {
                        IsruRescueStage::StageBehindSled
                    });
                    return Some(neutral());
                };
                self.target_ore = Some(boulder.body.entity);
                let boulder_collider = solid(boulder);

                // Descend off GANTRY_DECK cleanly over any staged ore boulders.
                if on_gantry || (here.x > -3.55 && here.y > gantry_top) {
                    let over_deck = here.x > -3.55;
                    let climbing_clear = over_deck && here.y < gantry_top + 0.75 + half_h;
                    let brake_landing = !suit.grounded() && here.x < -3.70 && vy < -2.2;
                    let need_lift =
                        (over_deck && here.y < gantry_top + 0.95 + half_h) || brake_landing;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_clear { 0.0 } else { -0.56 },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // Pick whichever side of the boulder has solid level footing
                // (never stepping into an adjacent pit or against GANTRY_PIER).
                let footing_drop = |side: f32| -> f32 {
                    let probe = pad_origin
                        + pad_right * (boulder_loc.x + 0.44 * side)
                        + pad_up * (boulder_loc.y + 0.45);
                    state
                        .world
                        .physics
                        .material_ground_ray(0, probe, -pad_up, 3.0)
                        .map_or(3.0, |h| (h.distance - 0.66).abs())
                };
                let approach_dir: f32 = if boulder_loc.x >= -3.72 {
                    -1.0
                } else if boulder_loc.x >= -4.35 {
                    1.0
                } else if footing_drop(1.0) <= footing_drop(-1.0) + 0.15 {
                    1.0
                } else {
                    -1.0
                };
                let on_boulder = suit.support.is_some_and(|s| {
                    s.normal.dot(pad_up) >= 0.75
                        && state.world.terrain.heavy_launch.as_ref().is_some_and(|h| {
                            h.feedstock
                                .iter()
                                .any(|p| p.body.entity == s.collider.entity)
                        })
                });
                if on_boulder {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.45 * approach_dir,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let boulder_vel = state
                    .world
                    .physics
                    .world
                    .motion(boulder.body)
                    .map(|m| m.linear_velocity - motion::point_velocity(frame, m.position))
                    .map_or(0.0, Vec2::length);
                let signed_dx = (here.x - boulder_loc.x) * approach_dir;
                let deep_below = boulder_loc.y > here.y + 0.85;
                let need_climb = boulder_loc.y > here.y + 0.05;
                if deep_below && suit.grounded() && energy < 0.85 {
                    return Some(neutral());
                }
                if signed_dx < 0.22 {
                    let above_boulder = here.y > boulder_loc.y + 0.45;
                    let climbing_out = !above_boulder && here.y < boulder_loc.y + 0.35 + half_h;
                    let need_lift = !above_boulder && here.y < boulder_loc.y + 0.50 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if deep_below && climbing_out {
                                0.0
                            } else {
                                0.52 * approach_dir
                            },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if !suit.grounded() || signed_dx > 0.62 || need_climb {
                    let brake_landing = !suit.grounded() && vy < -2.2;
                    let climbing_out = deep_below && here.y < boulder_loc.y + 0.35 + half_h;
                    let err = (boulder_loc.x + 0.44 * approach_dir) - here.x;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_out {
                                0.0
                            } else {
                                (err * 2.2).clamp(-0.50, 0.50)
                            },
                            primary_held: self
                                .jump_if(need_climb || brake_landing, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let want_facing = -approach_dir;
                if pilot.facing * want_facing < 0.0 {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.14 * want_facing,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if boulder_vel <= 0.35
                    && state.heavy_grip_ready(boulder_collider)
                    && self.grip_cooldown == 0
                {
                    self.grip_cooldown = 14;
                    self.carry = None;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            brake_held: true,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: if boulder_vel > 0.35 {
                            0.0
                        } else {
                            0.26 * want_facing
                        },
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            IsruRescueStage::StageBehindSled => {
                if holding.is_some() {
                    return Some(release_wrong_grip(self));
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_right_tail = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL)
                    && here.x >= 2.08;
                if on_right_tail {
                    if let Some(rendezvous) = RendezvousLauncher::resume(state) {
                        self.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
                        self.rendezvous = Some(rendezvous);
                    } else {
                        self.stage = IsruRescueStage::Stopped;
                    }
                    return Some(neutral());
                }
                if suit.grounded() && here.x < 2.05 && energy < 0.85 {
                    return Some(neutral());
                }
                // Climb strictly vertically clear of the staged tank & ore
                // boulders before cruising rightward across to RIGHT_SILL!
                let err = RIGHT_ANCHOR_X - here.x;
                let over_obstacles = here.x < 2.05;
                let climbing_clear = over_obstacles && here.y < 2.15 + half_h;
                let brake_landing = !suit.grounded() && here.x >= 2.10 && vy < -2.2;
                let need_lift = (here.x < 2.15 && here.y < 2.35 + half_h) || brake_landing;
                let walk = if climbing_clear {
                    0.0
                } else if suit.grounded() {
                    (err * 2.0).clamp(-0.50, 0.50)
                } else {
                    (err * 1.0).clamp(-0.56, 0.56)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            IsruRescueStage::Rendezvous(_) | IsruRescueStage::Stopped => Some(neutral()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn airlift_to_gantry(
        &mut self,
        state: &SurfaceSortieState,
        suit: &SpacelingSnapshot,
        here: Vec2,
        load_loc: Vec2,
        target_load_x: f32,
        on_gantry: bool,
        gantry_top: f32,
        half_h: f32,
        owner: PlayerId,
    ) -> Vec<Action> {
        let pack_action = |action: SurfaceSortieAction| {
            let mut out = action.with_launch(owner, false, false).to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let is_scratch = state.is_scratch_pad_trial();
        // Once grounded on GANTRY_DECK (or, in scratch-pad fallback, atop an
        // already-staged boulder on deck) with the load in hand, walk smoothly
        // until the load sits inside its target slot, pause, then release.
        let is_ore_load = target_load_x < -1.5;
        let grounded_on_deck_area = on_gantry
            || (is_scratch
                && is_ore_load
                && self.stage_ticks > 400
                && suit.grounded()
                && here.x >= GANTRY_LEFT_EDGE_X + 0.05
                && here.x <= -0.60
                && here.y >= gantry_top + half_h - 0.10
                && load_loc.x >= GANTRY_LEFT_EDGE_X + 0.25
                && load_loc.x <= -0.55);
        let min_x = if is_scratch {
            GANTRY_LEFT_EDGE_X + 0.02
        } else {
            GANTRY_LEFT_EDGE_X + 0.14
        };
        if grounded_on_deck_area && here.x >= min_x {
            let load_err = target_load_x - load_loc.x;
            let tol = if !is_ore_load {
                if is_scratch { 0.04 } else { 0.06 }
            } else if is_scratch && self.stage_ticks > 600 {
                0.14
            } else {
                0.08
            };
            if load_err.abs() > tol && here.x <= -0.60 {
                self.settle_ticks = 0;
                let walk = if is_scratch && self.stage_ticks > 400 {
                    let floor = if is_ore_load { 0.34 } else { 0.30 };
                    (load_err * 2.4).abs().clamp(floor, 0.42).copysign(load_err)
                } else {
                    (load_err * 2.0).clamp(-0.36, 0.36)
                };
                return pack_action(SurfaceSortieAction {
                    horizontal: walk,
                    ..Default::default()
                });
            }
            if suit.relative_speed.abs() <= 0.20 {
                self.settle_ticks = self.settle_ticks.saturating_add(1);
            } else {
                self.settle_ticks = 0;
            }
            if self.settle_ticks >= 10 && self.grip_cooldown == 0 {
                self.grip_cooldown = 14;
                self.carry = None;
                self.settle_ticks = 0;
                return pack_action(SurfaceSortieAction {
                    brake_held: true,
                    ..Default::default()
                });
            }
            return pack_action(SurfaceSortieAction::default());
        }

        // Still down on the rocky ground or LEFT_SILL: launch cleanly straight
        // off the ground via Carry::over_ledge so we never ram the gripped load
        // into a quarry lip or the 20 cm vertical step at LEFT_SILL (-4.31 m).
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose().expect("pad pose");
        let frame = state.planet_motion(0);

        let load_offset = (load_loc.x - here.x).clamp(-0.48, 0.48);
        let max_pilot_x = if target_load_x < -1.5 { -1.78 } else { -1.20 };
        let distant_tank = target_load_x > -1.2 && here.x < -6.20;
        let (target_pilot_x, target_y, approach_side) = if distant_tank {
            // Two-hop closed-loop ferry for distant salvage (-10.85 m): first
            // hop to the -5.25 m staging bench, then lift onto GANTRY_DECK.
            (-5.25, half_h - 0.15, -0.60)
        } else {
            let tx = (target_load_x - load_offset).clamp(GANTRY_LEFT_EDGE_X + 0.50, max_pilot_x);
            // Keep the climb goal cleanly above `gantry_top` (`0.94 m`) until the
            // pilot crosses the left lip of `GANTRY_DECK` (`-3.384 m`) so the
            // hanging 75 kg ore boulder clears the deck well within one jetpack tank.
            let ty = if here.x < GANTRY_LEFT_EDGE_X + 0.15 {
                gantry_top + half_h + 0.80
            } else {
                gantry_top + half_h
            };
            (tx, ty, (-4.05 - tx).min(-1.0))
        };
        // If still hovering low right over the gantry deck target after a long
        // lift with the carried boulder touching deck, cut thrust to touch down.
        if is_scratch
            && is_ore_load
            && self.stage_ticks > 400
            && !distant_tank
            && !suit.grounded()
            && here.x >= GANTRY_LEFT_EDGE_X + 0.25
            && here.x <= -0.65
            && (here.x - target_pilot_x).abs() <= 0.35
            && here.y <= gantry_top + half_h + 0.22
            && load_loc.x >= GANTRY_LEFT_EDGE_X + 0.25
        {
            return pack_action(SurfaceSortieAction::default());
        }
        let goal_pos = pad_origin + pad_right * target_pilot_x + pad_up * target_y;
        let goal_vel = motion::point_velocity(frame, goal_pos);
        let carry = self
            .carry
            .get_or_insert_with(|| Carry::over_ledge(approach_side));
        let Some(pack) = state.pilots[0].body().and_then(SpacelingAssembly::jetpack) else {
            return pack_action(SurfaceSortieAction::default());
        };
        let ctrl = carry.control(
            suit,
            pack,
            NavigationGoal {
                id: 0,
                position: goal_pos,
                velocity: goal_vel,
                arrival: None,
                deadline_ticks: None,
            },
            STEP.as_secs_f32(),
        );
        // If Carry landed short on the ground/LEFT_SILL after a hop, reset it
        // cleanly so we recharge and take a fresh lift cleanly.
        if suit.grounded() && !on_gantry && carry.launched() && self.stage_ticks % 45 == 0 {
            self.carry = None;
        }
        pack_action(SurfaceSortieAction {
            horizontal: ctrl.walk,
            primary_held: ctrl.jump_held,
            ..Default::default()
        })
    }
}

/// Return the nearest live mined mineral ore boulder resting off `GANTRY_DECK`
/// (on bare planetary rock or `LEFT_SILL`) ready to be airlifted onto the deck.
fn ground_ore_boulder(state: &SurfaceSortieState) -> Option<(LooseWood, Vec2)> {
    let heavy = state.world.terrain.heavy_launch.as_ref()?;
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose()?;
    let gantry_top = state.heavy_gantry_top();
    let world = &state.world.physics.world;
    heavy
        .feedstock
        .iter()
        .filter_map(|&piece| {
            let pos = world.motion(piece.body)?.position;
            let d = pos - pad_origin;
            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
            let on_deck = (-3.42..=-0.30).contains(&loc.x)
                && (gantry_top + 0.10..=gantry_top + 0.72).contains(&loc.y);
            (!on_deck && loc.x >= -10.5).then_some((piece, loc))
        })
        // Pick the rightmost ground boulder so the pilot always approaches from
        // the open right quarry bench without stepping over another boulder.
        .max_by(|(a, la), (b, lb)| {
            la.x.total_cmp(&lb.x)
                .then_with(|| b.body.entity.cmp(&a.body.entity))
        })
}
