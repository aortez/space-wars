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
const FOUNDRY_ORE_STAGING_XS: [f32; 2] = [-2.90, -2.44];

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
struct CarryHop {
    carry: Carry,
    target_x: f32,
    base_y: f32,
    lip_x: f32,
    lip_boost: f32,
    to_deck: bool,
    clear_at_height: bool,
    cleared: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IsruRescueLauncher {
    player: usize,
    stage: IsruRescueStage,
    rendezvous: Option<RendezvousLauncher>,
    carry: Option<CarryHop>,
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

    pub(crate) fn resume_for(state: &SurfaceSortieState, player: usize) -> Option<Self> {
        let obs = state.heavy_launch(player)?;
        if !obs.field_prep || !obs.isru_mode {
            return None;
        }
        let mut me = Self {
            player,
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
        if obs.broken || (!obs.boarded && obs.target_ship.is_none() && !obs.scratch_ship) {
            return Some(me);
        }
        if obs.boarded || obs.airborne {
            let rendezvous = RendezvousLauncher::resume_for(state, player)?;
            me.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
            me.rendezvous = Some(rendezvous);
            return Some(me);
        }
        let needed_blocks = ((obs.tank.capacity - obs.tank.fuel) / 0.075).round() as usize;
        let sled_over_vent = state.combat_enabled()
            && state
                .heavy_pad_pose_for(player)
                .is_some_and(|(o, _, r)| (obs.sled - o).dot(r) < 0.70);
        if obs.sills[0].is_none() {
            me.stage = IsruRescueStage::AnchorLeftSill;
        } else if obs.sills[1].is_none() {
            me.stage = IsruRescueStage::AnchorRightSill;
        } else if state.combat_enabled()
            && !obs.tank_on_gantry
            && obs.trench_depth >= REQUIRED_TRENCH_DEPTH
        {
            me.stage = IsruRescueStage::SalvageTank;
        } else if (!obs.trench_clear && !sled_over_vent) || obs.trench_depth < REQUIRED_TRENCH_DEPTH
        {
            me.stage = IsruRescueStage::ExcavateTrench;
        } else if !obs.tank_on_gantry {
            me.stage = IsruRescueStage::SalvageTank;
        } else if obs.ore_on_gantry < needed_blocks {
            if ground_ore_boulder(state, player).is_some() {
                me.stage = IsruRescueStage::HaulOre;
            } else {
                me.stage = IsruRescueStage::MineOre;
            }
        } else {
            let behind_sled = state
                .spaceling_snapshot(player)
                .zip(state.heavy_pad_pose_for(player))
                .is_some_and(|(s, (o, _, r))| (s.motion.position - o).dot(r) >= 2.0);
            if obs.sled_locked || behind_sled {
                let rendezvous = RendezvousLauncher::resume_for(state, player)?;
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
        let player = self.player;
        let pilot = state.pilots.get(player)?;
        let owner = pilot.owner;
        let neutral = || {
            let mut out = SurfaceSortieAction::default()
                .with_launch(owner, false, false)
                .to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let obs = state.heavy_launch(player)?;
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
        if obs.broken || (obs.target_ship.is_none() && !obs.scratch_ship) {
            self.stage = IsruRescueStage::Stopped;
            return Some(neutral());
        }

        self.stage_ticks = self.stage_ticks.saturating_add(1);
        self.grip_cooldown = self.grip_cooldown.saturating_sub(1);
        self.cycle_cooldown = self.cycle_cooldown.saturating_sub(1);

        let heavy = state.world.terrain.heavy_launch(player)?;
        let planet = heavy.planet;
        let ids = heavy.ids;
        let surface_radius = heavy.surface_radius;
        let suit = state.spaceling_snapshot(player)?;
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
        let frame = state.planet_frame(planet);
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
            .is_some_and(|s| s.collider.entity == ids.gantry_deck);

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

        if suit
            .support
            .is_some_and(|s| s.collider.entity == ids.foundry_canopy)
        {
            let mut out = SurfaceSortieAction {
                horizontal: 0.62,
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
                let on_left_sill = suit
                    .support
                    .is_some_and(|s| s.collider.entity == ids.left_sill);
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
                    .is_some_and(|s| s.collider.entity == ids.right_sill);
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
                if state.combat_enabled()
                    && obs.trench_depth >= REQUIRED_TRENCH_DEPTH
                    && !obs.tank_on_gantry
                    && !obs.trench_clear
                {
                    // Rock trench is already deep enough; a fallen HeavyTank
                    // is obstructing the vent slot, so salvage it first.
                    self.enter(IsruRescueStage::SalvageTank);
                    return Some(neutral());
                }
                if obs.trench_clear && obs.trench_depth >= REQUIRED_TRENCH_DEPTH {
                    self.enter(if !obs.tank_on_gantry {
                        IsruRescueStage::SalvageTank
                    } else if obs.ore_on_gantry < needed_blocks {
                        if ground_ore_boulder(state, player).is_some() {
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
                let right_sill_left = if state.combat_enabled() {
                    state
                        .world
                        .physics
                        .world
                        .motion(heavy.sills[1].timber.body)
                        .map_or(0.21, |m| {
                            (m.position - pad_origin).dot(pad_right) - heavy.sills[1].timber.half.x
                        })
                } else {
                    0.21
                };
                let rim_stand_x = if state.combat_enabled() && right_sill_left < 0.150 {
                    (right_sill_left + 0.03).clamp(-0.02, RIM_STAND_X)
                } else {
                    RIM_STAND_X
                };
                let rim_min_x = if state.combat_enabled() && right_sill_left < 0.150 {
                    (right_sill_left - 0.03).min(0.18)
                } else {
                    0.18
                };
                let on_right_rim = suit
                    .support
                    .is_some_and(|s| s.collider.entity == ids.right_sill)
                    && (rim_min_x..=0.66).contains(&here.x);
                let on_booster_or_sled = suit.support.is_some_and(|s| {
                    s.collider.entity == ids.booster || s.collider.entity == ids.sled
                });
                if on_booster_or_sled {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.48,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if !on_right_rim {
                    if suit.grounded() && (here.x > 0.65 || here.x < -3.45) && energy < 0.70 {
                        return Some(neutral());
                    }
                    let err = rim_stand_x - here.x;
                    let over_booster = here.x > 0.55 && here.x < 2.08;
                    let climbing_clear = (over_booster && here.y < 1.85 + half_h)
                        || (here.x < -3.35 && here.y < gantry_top + 0.15 + half_h);
                    let brake_landing =
                        !suit.grounded() && (0.0..=0.60).contains(&here.x) && vy < -2.2;
                    let in_vent = state.combat_enabled()
                        && here.x > -0.35
                        && here.x < 0.30
                        && here.y < SILL_TOP + half_h - 0.12;
                    let need_lift = (here.x > 0.55 && here.y < 2.05 + half_h)
                        || (here.x < -3.20 && here.y < gantry_top + 0.35 + half_h)
                        || in_vent
                        || brake_landing;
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

                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let err = rim_stand_x - here.x;
                let use_wind_rim = state.combat_enabled() && (windy || self.stage_ticks > 600);
                let rim_tol = if use_wind_rim { 0.030 } else { 0.020 };
                if err.abs() > rim_tol {
                    let walk = if use_wind_rim {
                        (err * 4.0).abs().clamp(0.14, 0.30).copysign(err)
                    } else {
                        (err * 3.0).clamp(-0.30, 0.30)
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: walk,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let mining = state.mining_observation(player)?;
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
                            planet,
                            pad_origin + pad_right * dx + pad_up * SILL_TOP,
                            -pad_up,
                            6.0,
                        )
                        .map_or(6.0, |h| (h.distance - SILL_TOP).max(0.0))
                };
                let (d_left, d_mid, d_right) = if obs.foundry.is_some() {
                    (
                        sample_depth(-0.14).min(sample_depth(-0.11)),
                        sample_depth(0.0),
                        sample_depth(0.14).min(sample_depth(0.11)),
                    )
                } else {
                    (sample_depth(-0.13), sample_depth(0.0), sample_depth(0.13))
                };
                let (base_x, aim_depth): (f32, f32) = if d_mid < 2.25 {
                    (-0.08, d_mid)
                } else if d_left <= d_right {
                    (-0.14, d_left)
                } else if obs.foundry.is_some() {
                    (0.09, d_right)
                } else {
                    (-0.04, d_right)
                };
                self.sweep = self.sweep.wrapping_add(1);
                let wobble: f32 = match (self.sweep / 16) % 3 {
                    1 => -0.05,
                    2 => 0.03,
                    _ => 0.0,
                };
                let sill_clip_x = if state.combat_enabled() && right_sill_left < 0.150 {
                    (right_sill_left - 0.03).min(0.18)
                } else {
                    0.18
                };
                let clipped_right = mining.beam.is_some_and(|(_, hit)| {
                    let h = hit - pad_origin;
                    (h.dot(pad_up) >= -0.02 && h.dot(pad_right) >= sill_clip_x)
                        || (use_wind_rim && h.dot(pad_up) >= 0.02 && h.dot(pad_right) >= 0.16)
                        || (state.combat_enabled()
                            && right_sill_left < 0.150
                            && h.dot(pad_up) >= SILL_TOP - 0.04
                            && h.dot(pad_right) >= sill_clip_x)
                });
                let shift = if clipped_right { -0.10 } else { 0.0 };
                let origin = suit.motion.position + suit.up * 0.2;
                let max_x = if obs.foundry.is_some() && d_mid >= 2.25 && d_right < d_left {
                    0.12
                } else {
                    0.02
                };
                let target_x = (base_x + wobble + shift).clamp(-0.18, max_x);
                let depth_bias = if obs.foundry.is_some() && d_mid >= 2.25 {
                    0.20
                } else {
                    0.45
                };
                let target_depth = (aim_depth + depth_bias).clamp(0.45, 3.2);
                let target = pad_origin + pad_right * target_x - pad_up * target_depth;
                let aim = (target - origin).normalized();
                // Damp sideways wind drift in-place on `RIGHT_SILL` without
                // pushing the pilot back into `clipped_right` once aligned.
                let speed_tol = if state.combat_enabled() && windy {
                    0.28
                } else {
                    0.12
                };
                let hold = suit.relative_speed.abs() <= speed_tol && !clipped_right;
                let keep_x = if state.combat_enabled() && windy && suit.relative_speed.abs() > 0.08
                {
                    (-suit.relative_speed * 1.5).clamp(-0.18, 0.18)
                } else {
                    0.0
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: if clipped_right { -0.15 } else { keep_x },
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
                let tank_staged =
                    obs.tank_on_gantry && (obs.foundry.is_none() || tank_loc.x >= -1.45);
                if tank_staged && holding.is_none() {
                    self.enter(if obs.ore_on_gantry < needed_blocks {
                        if ground_ore_boulder(state, player).is_some() {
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
                let tank_collider = heavy.tank.as_ref()?.collider();
                if let Some(g) = holding {
                    if g.collider != tank_collider {
                        return Some(release_wrong_grip(self));
                    }
                    let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                    let mut tank_target_x = if obs.foundry.is_some() {
                        if state.combat_enabled() && (windy || surface_radius < 45.0) {
                            // Leave 0.52 m margin from the -0.28 m right cliff
                            // against live wind, storms, and small-planet
                            // radial slope so the 45 kg tank cannot creep into
                            // the vent trench.
                            -1.08
                        } else {
                            -0.70
                        }
                    } else if obs.scratch_pad {
                        -0.70
                    } else {
                        TANK_STAGING_X
                    };
                    // If SalvageTank re-runs after ore boulders are already
                    // staged on GANTRY_DECK, keep the tank to the right of any
                    // staged boulder when deck room allows so SeatTank never
                    // pushes the tank into a boulder pinned on the booster.
                    if obs.foundry.is_some() && state.combat_enabled() && obs.ore_on_gantry > 0 {
                        let timber_fuel = state.world.terrain.evergreens.fuel_offcuts(
                            &state.world.physics.world,
                            super::super::evergreen::EVERGREEN_FUEL_MIN_MASS,
                        );
                        if let Some(max_ore_x) = heavy
                            .feedstock
                            .iter()
                            .chain(timber_fuel.iter())
                            .filter_map(|p| {
                                let m = state.world.physics.world.motion(p.body)?;
                                let d = m.position - pad_origin;
                                let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                                (loc.y >= gantry_top + 0.10 && (-3.42..=-0.30).contains(&loc.x))
                                    .then_some(loc.x)
                            })
                            .reduce(f32::max)
                            && max_ore_x > tank_target_x - 0.58
                        {
                            tank_target_x = tank_target_x.max((max_ore_x + 0.62).min(-0.62));
                        }
                    }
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
                // If the pilot fell down inside the excavated exhaust vent
                // trench while the tank is still above ground, recharge to full
                // energy at the bottom, center under the open `[-0.21, +0.21]`
                // shaft (`x = 0.0`), and climb straight out instead of wedging
                // underneath `RIGHT_SILL` at `e = 0.0`.
                if state.combat_enabled()
                    && tank_loc.y >= SILL_TOP - 0.45
                    && here.x > -0.60
                    && here.x < 0.85
                    && here.y < SILL_TOP + half_h - 0.15
                {
                    if suit.grounded() && energy < 0.88 {
                        return Some(neutral());
                    }
                    let shaft_x = if here.y < SILL_TOP + 0.10 { 0.0 } else { 0.42 };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ((shaft_x - here.x) * 2.5).clamp(-0.45, 0.45),
                            primary_held: self.jump_if(true, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                // If the tank fell off GANTRY_DECK's `-0.28 m` right edge into
                // the vent slot or rolled onto `RIGHT_SILL` beside the sled,
                // recover it from `RIGHT_SILL` without ever walking into the
                // open exhaust shaft (`[-0.21, +0.21]`).
                let tank_in_vent = state.combat_enabled()
                    && tank_loc.x > -0.45
                    && tank_loc.x <= 1.15
                    && tank_loc.y < gantry_top - 0.15;
                if tank_in_vent {
                    if on_gantry {
                        // Walk off the right edge of GANTRY_DECK onto RIGHT_SILL.
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: 0.55,
                                primary_held: self
                                    .jump_if(here.x > -0.40 && vy < -2.2, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    // If the 45 kg tank dropped deep inside the excavated vent
                    // trench (`y < SILL_TOP - 0.45`), first navigate to the
                    // vent rim (`here.x > -0.55 && here.x < 1.20`), then
                    // descend smoothly into the trench beside it and grip it
                    // so `airlift_to_gantry` can jetpack it back out onto
                    // RIGHT_SILL and GANTRY_DECK.
                    if tank_loc.y < SILL_TOP - 0.45 && here.x > -0.55 && here.x < 1.20 {
                        if state.heavy_grip_ready_for(player, tank_collider)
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
                        let standing_on_tank =
                            suit.support.is_some_and(|s| s.collider == tank_collider);
                        let drop_x = if standing_on_tank {
                            tank_loc.x + 0.34
                        } else {
                            tank_loc.x
                        };
                        let err = drop_x - here.x;
                        let brake_fall = !suit.grounded() && vy < -2.6;
                        let horiz = if !standing_on_tank
                            && (here.y - (tank_loc.y + half_h)).abs() < 0.60
                            && (here.x - tank_loc.x).abs() < 0.55
                            && (tank_loc.x - here.x) * pilot.facing < 0.0
                        {
                            (tank_loc.x - here.x).signum() * 0.16
                        } else {
                            (err * 2.0).clamp(-0.38, 0.38)
                        };
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: horiz,
                                primary_held: self.jump_if(brake_fall, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    // When the tank sits near/over the vent mouth (`<= 0.38`),
                    // approach from its right (`facing = -1`); when it rolled
                    // further right beside the sled (`> 0.38`), stand on solid
                    // `RIGHT_SILL` to its left (`>= 0.32`, clear of the vent)
                    // and face right (`+1`).
                    let approach_from_left = tank_loc.x > 0.38;
                    let approach_x = if approach_from_left {
                        (tank_loc.x - 0.52).max(0.32)
                    } else {
                        (tank_loc.x + 0.52).max(0.28)
                    };
                    let want_facing = if approach_from_left { 1.0 } else { -1.0 };
                    let err = approach_x - here.x;
                    if err.abs() > 0.14 || !suit.grounded() {
                        let hop_over = (!approach_from_left
                            && here.x < tank_loc.x + 0.25
                            && here.y < tank_loc.y + 0.55 + half_h)
                            || (approach_from_left
                                && here.x < 0.25
                                && here.y < SILL_TOP + half_h + 0.35);
                        let brake_landing = !suit.grounded() && vy < -2.2;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: (err * 2.2).clamp(-0.55, 0.55),
                                primary_held: self
                                    .jump_if(hop_over || brake_landing, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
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
                    if state.heavy_grip_ready_for(player, tank_collider) && self.grip_cooldown == 0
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
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.24 * want_facing,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                // Approach just left of the salvaged 45 kg tank on bare ground
                // so we grip its left face facing right (+1.0) and airlift it
                // cleanly rightward onto GANTRY_DECK.
                let approach_x = tank_loc.x - 0.56;
                if here.x > -3.45 && (!obs.foundry.is_some() || tank_loc.x < -3.60) {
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
                    let (left_m, right_m) = if obs.foundry.is_some() {
                        (if suit.grounded() { 0.24 } else { 0.50 }, 1.55)
                    } else {
                        (0.35, 1.15)
                    };
                    if here.x > tank_loc.x - left_m && here.x < tank_loc.x + right_m {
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
                if err.abs() > 0.14 || (obs.canopy.is_some() && !suit.grounded() && vy < -2.2) {
                    let brake_landing = obs.canopy.is_some() && !suit.grounded() && vy < -2.2;
                    let step_up = brake_landing
                        || (obs.foundry.is_some()
                            && (here.y < tank_loc.y - 0.20 + half_h
                                || (here.x < -6.25
                                    && err > 0.0
                                    && here.y < SILL_TOP + half_h + 0.18)
                                || (here.x > -4.85
                                    && here.x < -4.15
                                    && here.y < SILL_TOP + half_h + 0.18)));
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.2).clamp(-0.48, 0.48),
                            primary_held: self.jump_if(step_up, suit.grounded()),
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
                if state.heavy_grip_ready_for(player, tank_collider) && self.grip_cooldown == 0 {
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
                if let Some((boulder, _)) = ground_ore_boulder(state, player) {
                    self.target_ore = Some(boulder.body.entity);
                    self.enter(IsruRescueStage::HaulOre);
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_STAGE_TICKS {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let Some((ore_world, ore_loc)) = state.nearest_surface_ore_cell_for(player) else {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                };
                // Stand ~0.78 m right of the target exposed golden ORE cell so
                // the surgical radius = 0 beam shoots steeply (~50 deg) straight
                // into the ORE top face without grazing intermediate ROCK.
                let min_stand = if obs.turret.is_some() {
                    if surface_radius < 55.0 { -15.5 } else { -22.0 }
                } else if surface_radius < 55.0 {
                    -10.8
                } else {
                    -15.5
                };
                let max_stand = obs.foundry.map_or(-6.55_f32, |f| {
                    let fx = (f.position - pad_origin).dot(pad_right);
                    if (fx - super::super::foundry::FOUNDRY_X).abs() > 0.35 {
                        (fx - super::super::foundry::FOUNDRY_HALF.x - 0.20).min(-6.55)
                    } else {
                        -6.55
                    }
                });
                let mut stand_x = if obs.foundry.is_some() {
                    (ore_loc.x + 0.78).clamp(min_stand, max_stand)
                } else {
                    (ore_loc.x + 0.78).clamp(-8.2, -4.65)
                };
                if obs.foundry.is_some()
                    && self.stage_ticks > 200
                    && state.world.is_world_point_wet(
                        planet,
                        pad_origin + pad_right * stand_x + pad_up * (ore_loc.y + 0.65),
                        0.0,
                    )
                {
                    stand_x = (ore_loc.x + 1.65).clamp(min_stand, max_stand);
                }
                if let Some(t) = obs.turret {
                    let td = t.position - pad_origin;
                    let t_x = td.dot(pad_right);
                    if surface_radius >= 55.0 && ore_loc.x < t_x && stand_x > t_x - 0.85 {
                        stand_x = (t_x - 0.85).clamp(min_stand, -8.40);
                    } else if (stand_x - t_x).abs() < 0.72 {
                        stand_x = (t_x - 0.82).clamp(min_stand, -8.40);
                    }
                }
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
                let on_foundry = obs.foundry.is_some()
                    && suit
                        .support
                        .is_some_and(|s| s.collider.entity == ids.foundry);
                if suit.swimming {
                    // Flooded quarry pit or adjacent lake: jetpack upward out
                    // of the water toward dry shore instead of treading water.
                    let shore_x = if (stand_x - here.x).abs() < 1.2 {
                        -6.8
                    } else {
                        stand_x.max(here.x + 1.5).min(-6.8)
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ((shore_x - here.x) * 1.5).clamp(-0.60, 0.60),
                            primary_held: energy >= 0.25 && vy < 3.2,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let err = stand_x - here.x;
                let stand_tol = if obs.foundry.is_some() && self.stage_ticks > 350 {
                    0.85
                } else {
                    0.32
                };
                if !suit.grounded() || on_foundry || err.abs() > stand_tol {
                    let sy = -(here.x * here.x) / (2.0 * surface_radius);
                    if obs.foundry.is_some() && here.y < sy - 0.15 && err.abs() > 0.85 {
                        if suit.grounded() && energy < 0.65 {
                            return Some(neutral());
                        }
                        let climbing_pit = here.y < sy + 0.20 + half_h;
                        let need_lift = here.y < sy + 0.48 + half_h;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: if climbing_pit {
                                    0.0
                                } else {
                                    (err * 1.6).clamp(-0.52, 0.52)
                                },
                                primary_held: self.jump_if(need_lift, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let hop_out = suit.grounded() && err.abs() > 0.32 && here.y < -0.45;
                    let foundry_gap = obs.foundry.is_some()
                        && err < 0.0
                        && here.x > -4.85
                        && here.x < -4.15
                        && here.y < SILL_TOP + half_h + 0.18;
                    let on_turret = suit
                        .support
                        .is_some_and(|s| s.collider.entity == ids.defense_turret);
                    let over_turret = !on_turret
                        && err.abs() > 0.55
                        && obs.turret.is_some_and(|t| {
                            let td = t.position - pad_origin;
                            let t_loc = Vec2::new(td.dot(pad_right), td.dot(pad_up));
                            (t_loc.x - here.x) * err > -0.20
                                && (here.x - t_loc.x).abs() < 0.68
                                && here.y < t_loc.y + 0.45 + half_h
                        });
                    let stuck_hop = state.combat_enabled()
                        && suit.grounded()
                        && err.abs() > 0.35
                        && suit.relative_speed.abs() < 0.16
                        && energy >= 0.45
                        && (on_turret
                            || (surface_radius >= 55.0 && self.stage_ticks.is_multiple_of(35)));
                    let brake_landing = !suit.grounded() && vy < -2.2;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.0).clamp(-0.55, 0.55),
                            primary_held: self.jump_if(
                                hop_out || foundry_gap || over_turret || stuck_hop || brake_landing,
                                suit.grounded(),
                            ),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let mining = state.mining_observation(player)?;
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
                let haul_limit = if obs.foundry.is_some() {
                    if state.combat_enabled() {
                        MOVE_STAGE_TICKS + 6000
                    } else {
                        MOVE_STAGE_TICKS + 3600
                    }
                } else {
                    MOVE_STAGE_TICKS
                };
                if self.stage_ticks > haul_limit {
                    self.stage = IsruRescueStage::Stopped;
                    return Some(neutral());
                }
                let mut slot_x = if obs.foundry.is_some() {
                    FOUNDRY_ORE_STAGING_XS[obs.ore_on_gantry.min(1)]
                } else {
                    ORE_STAGING_XS[obs.ore_on_gantry.min(1)]
                };
                // If an already-staged boulder settled further right than
                // `-2.85 m`, shift the second slot cleanly past it (`+0.68 m`)
                // so Carry touches down in open deck space instead of punting
                // boulder #1 rightward into the upright heavy tank.
                if obs.foundry.is_some() && obs.ore_on_gantry >= 1 && state.combat_enabled() {
                    let held_entity = holding.map(|g| g.collider.entity);
                    let timber_fuel = state.world.terrain.evergreens.fuel_offcuts(
                        &state.world.physics.world,
                        super::super::evergreen::EVERGREEN_FUEL_MIN_MASS,
                    );
                    if let Some(existing_max_x) = heavy
                        .feedstock
                        .iter()
                        .chain(timber_fuel.iter())
                        .filter(|p| Some(p.body.entity) != held_entity)
                        .filter_map(|p| {
                            let m = state.world.physics.world.motion(p.body)?;
                            let d = m.position - pad_origin;
                            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                            (loc.y >= gantry_top + 0.10 && (-3.42..=-0.30).contains(&loc.x))
                                .then_some(loc.x)
                        })
                        .reduce(f32::max)
                        && existing_max_x > -2.85
                    {
                        slot_x = slot_x.max((existing_max_x + 0.56).min(-2.05));
                    }
                }
                if let Some(g) = holding {
                    let is_ore = heavy.feedstock.iter().any(|p| solid(*p) == g.collider)
                        || state
                            .world
                            .terrain
                            .evergreens
                            .fuel_offcuts(
                                &state.world.physics.world,
                                super::super::evergreen::EVERGREEN_FUEL_MIN_MASS,
                            )
                            .into_iter()
                            .any(|p| solid(p) == g.collider);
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
                let Some((boulder, boulder_loc)) = ground_ore_boulder(state, player) else {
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
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let deck_edge_x = if state.combat_enabled() && (windy || self.stage_ticks > 600) {
                    GANTRY_LEFT_EDGE_X - 0.04
                } else {
                    -3.55
                };
                if on_gantry || (here.x > deck_edge_x && here.y > gantry_top) {
                    let over_deck = here.x > deck_edge_x;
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
                        .material_ground_ray(planet, probe, -pad_up, 3.0)
                        .map_or(3.0, |h| (h.distance - 0.66).abs())
                };
                let boulder_on_foundry = obs.foundry.is_some()
                    && boulder_loc.y >= SILL_TOP + 0.10
                    && boulder_loc.x >= -6.45
                    && boulder_loc.x <= -4.55;
                let harsh_quarry = state.combat_enabled() && windy;
                let against_foundry_wall = obs.foundry.is_some()
                    && boulder_loc.y < SILL_TOP + 0.08
                    && boulder_loc.x >= if harsh_quarry { -7.23 } else { -6.92 }
                    && boulder_loc.x <= -6.10;
                let base_dir: f32 = if boulder_on_foundry {
                    if boulder_loc.x <= -5.20 { 1.0 } else { -1.0 }
                } else if against_foundry_wall {
                    -1.0
                } else if boulder_loc.x >= -3.72 {
                    -1.0
                } else if boulder_loc.x >= -4.35 {
                    1.0
                } else if footing_drop(1.0)
                    <= footing_drop(-1.0) + if obs.foundry.is_some() { 0.55 } else { 0.15 }
                {
                    1.0
                } else {
                    -1.0
                };
                let flip_period = if harsh_quarry { 320 } else { 700 };
                let approach_dir = if obs.foundry.is_some()
                    && !boulder_on_foundry
                    && !against_foundry_wall
                    && (!state.combat_enabled() || boulder_loc.x < -3.95)
                    && (self.stage_ticks / flip_period) % 2 == 1
                {
                    -base_dir
                } else {
                    base_dir
                };
                let on_boulder = suit.support.is_some_and(|s| {
                    (obs.foundry.is_some() || s.normal.dot(pad_up) >= 0.75)
                        && heavy
                            .feedstock
                            .iter()
                            .any(|p| p.body.entity == s.collider.entity)
                });
                if on_boulder {
                    let stuck = obs.foundry.is_some() && suit.relative_speed.abs() < 0.14;
                    let dir = if stuck && (self.stage_ticks / 45) % 2 == 1 {
                        -approach_dir
                    } else {
                        approach_dir
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.45 * dir,
                            primary_held: self.jump_if(stuck && energy >= 0.45, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if suit.swimming {
                    let shore_x = if (boulder_loc.x - here.x).abs() < 1.2 {
                        -6.8
                    } else {
                        boulder_loc.x
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ((shore_x - here.x) * 1.5).clamp(-0.60, 0.60),
                            primary_held: energy >= 0.25 && vy < 3.2,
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
                let near_boulder = (here.x - boulder_loc.x).abs() < 1.25;
                let sy_here = -(here.x * here.x) / (2.0 * surface_radius);
                let in_pit_far =
                    obs.foundry.is_some() && !near_boulder && here.y < sy_here + half_h - 0.25;
                let deep_below = if obs.foundry.is_some() {
                    near_boulder && boulder_loc.y > here.y + 0.25
                } else {
                    boulder_loc.y > here.y + 0.85
                };
                let need_climb = if obs.foundry.is_some() {
                    (near_boulder && boulder_loc.y > here.y + 0.15) || in_pit_far
                } else {
                    boulder_loc.y > here.y + 0.05
                };
                if obs.foundry.is_some()
                    && self.stage_ticks > 450
                    && boulder_vel <= 0.35
                    && state.heavy_grip_ready_for(player, boulder_collider)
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
                if (deep_below || in_pit_far) && suit.grounded() && energy < 0.85 {
                    return Some(neutral());
                }
                let wrong_side_cutoff = if obs.foundry.is_some()
                    && self.stage_ticks > 450
                    && here.y > boulder_loc.y + 0.55
                {
                    0.05
                } else {
                    0.22
                };
                if signed_dx < wrong_side_cutoff {
                    let above_boulder = here.y > boulder_loc.y + 0.45;
                    let climbing_out = (!obs.foundry.is_some() || near_boulder)
                        && !above_boulder
                        && here.y < boulder_loc.y + 0.35 + half_h;
                    let over_foundry_wall = state.combat_enabled()
                        && (windy || self.stage_ticks > 600)
                        && obs.foundry.is_some()
                        && approach_dir > 0.0
                        && here.x >= -6.85
                        && here.x <= -6.28
                        && here.y < SILL_TOP + half_h + 0.18;
                    let wall_blocked = state.combat_enabled()
                        && obs.foundry.is_some()
                        && suit.grounded()
                        && suit.relative_speed.abs() < 0.14
                        && self.stage_ticks > if windy { 60 } else { 300 };
                    let need_lift = if obs.foundry.is_some() && !near_boulder {
                        here.y < sy_here + half_h + 0.30 || over_foundry_wall || wall_blocked
                    } else {
                        (!above_boulder && here.y < boulder_loc.y + 0.50 + half_h)
                            || over_foundry_wall
                            || wall_blocked
                    };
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
                    let err = (boulder_loc.x + 0.44 * approach_dir) - here.x;
                    let over_foundry_wall = state.combat_enabled()
                        && (windy || self.stage_ticks > 600)
                        && obs.foundry.is_some()
                        && err > 0.15
                        && here.x >= -6.85
                        && here.x <= -6.28
                        && here.y < SILL_TOP + half_h + 0.18;
                    let wall_blocked = state.combat_enabled()
                        && obs.foundry.is_some()
                        && suit.grounded()
                        && err.abs() > 0.35
                        && suit.relative_speed.abs() < 0.14
                        && self.stage_ticks > if windy { 60 } else { 300 };
                    let over_turret = !suit
                        .support
                        .is_some_and(|s| s.collider.entity == ids.defense_turret)
                        && err.abs() > 0.55
                        && obs.turret.is_some_and(|t| {
                            let td = t.position - pad_origin;
                            let t_loc = Vec2::new(td.dot(pad_right), td.dot(pad_up));
                            (t_loc.x - here.x) * err > -0.20
                                && (here.x - t_loc.x).abs() < 0.68
                                && here.y < t_loc.y + 0.45 + half_h
                        });
                    let climbing_out = if obs.foundry.is_some() {
                        deep_below && here.y < boulder_loc.y + half_h - 0.20
                    } else {
                        deep_below && here.y < boulder_loc.y + 0.35 + half_h
                    };
                    let lift_target = if obs.foundry.is_some() && deep_below {
                        here.y < boulder_loc.y + half_h - 0.04
                    } else {
                        need_climb
                    };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_out {
                                0.0
                            } else {
                                (err * 2.2).clamp(-0.50, 0.50)
                            },
                            primary_held: self.jump_if(
                                lift_target
                                    || over_foundry_wall
                                    || wall_blocked
                                    || over_turret
                                    || brake_landing,
                                suit.grounded(),
                            ),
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
                    && state.heavy_grip_ready_for(player, boulder_collider)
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
                    .is_some_and(|s| s.collider.entity == ids.right_sill)
                    && here.x >= 2.08;
                if on_right_tail {
                    if let Some(rendezvous) = RendezvousLauncher::resume_for(state, player) {
                        self.stage = IsruRescueStage::Rendezvous(rendezvous.stage());
                        self.rendezvous = Some(rendezvous);
                    } else {
                        self.stage = IsruRescueStage::Stopped;
                    }
                    return Some(neutral());
                }
                if obs.foundry.is_some()
                    && suit.support.is_some_and(|s| s.collider.entity == ids.sled)
                    && here.x >= 1.75
                {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.28,
                            primary_held: self.jump_if(true, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                // In foundry mode, if starting StageBehindSled far back on the
                // left end of GANTRY_DECK (behind both staged ore boulders),
                // first hop strictly up and over the staged ore into the open
                // deck bay behind the tank and recharge to full before jumping
                // over the booster so the jetpack never runs dry above the
                // booster nose (and never shoves the ore boulders into the tank).
                let max_ore_x = heavy
                    .feedstock
                    .iter()
                    .filter_map(|p| state.world.physics.world.motion(p.body))
                    .map(|m| (m.position - pad_origin).dot(pad_right))
                    .filter(|&x| x > GANTRY_LEFT_EDGE_X && x < -1.40)
                    .fold(f32::NEG_INFINITY, f32::max);
                let tank_x = heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.world.physics.world.motion(t.body()))
                    .map_or(-1.00, |m| (m.position - pad_origin).dot(pad_right));
                let bay_x = (tank_x - 0.58).clamp(-1.62, -1.38);
                if obs.foundry.is_some()
                    && here.x < bay_x - 0.08
                    && here.y < 1.95 + half_h
                    && max_ore_x.is_finite()
                {
                    // Recharge after HaulOre's landing before hopping over the
                    // staged ore boulders so the pilot never runs dry mid-hop
                    // and shoves an ore boulder into ClimbGantry's landing bay.
                    if suit.grounded() && energy < 0.80 {
                        return Some(neutral());
                    }
                    let over_boulders = here.x < max_ore_x + 0.44;
                    let climbing_clear = over_boulders && here.y < gantry_top + 0.62 + half_h;
                    let need_hop = over_boulders && here.y < gantry_top + 0.74 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_clear {
                                0.0
                            } else {
                                ((bay_x - here.x) * 1.8).clamp(-0.42, 0.45)
                            },
                            primary_held: self.jump_if(need_hop, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let sled_loc_x = state
                    .world
                    .physics
                    .world
                    .motion(heavy.pad.sled.body())
                    .map_or(1.35, |m| (m.position - pad_origin).dot(pad_right));
                let (clear_x, land_x) = if obs.foundry.is_some() {
                    (
                        (sled_loc_x + 0.85).clamp(2.10, 2.55),
                        (sled_loc_x + 1.05).clamp(2.35, 2.80),
                    )
                } else {
                    (2.05, RIGHT_ANCHOR_X)
                };
                if suit.grounded()
                    && here.x < clear_x
                    && energy < if obs.foundry.is_some() { 0.95 } else { 0.85 }
                {
                    return Some(neutral());
                }
                // Climb strictly vertically clear of the staged tank & ore
                // boulders before cruising rightward across to RIGHT_SILL!
                let err = land_x - here.x;
                let over_obstacles = here.x < clear_x;
                let climbing_clear = over_obstacles && here.y < 2.15 + half_h;
                let brake_landing = !suit.grounded() && here.x >= clear_x + 0.05 && vy < -2.2;
                let need_lift =
                    (here.x < clear_x + 0.10 && here.y < 2.35 + half_h) || brake_landing;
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
        let player = self.player;
        let heavy = state
            .world
            .terrain
            .heavy_launch(player)
            .expect("heavy launch");
        let is_foundry = state.has_foundry_for(player);
        let is_scratch = heavy.scratch_pad;
        let surface_radius = heavy.surface_radius;
        // Can't lift a load while standing directly on top of it BEFORE
        // takeoff: release briefly so the pilot steps off onto solid ground.
        // Never trigger mid-flight (`launched == true`), where a carried tank
        // or boulder naturally brushes the pilot's boots under acceleration.
        if is_foundry
            && self.carry.as_ref().is_none_or(|h| !h.carry.launched())
            && let Some(g) = state
                .pilots
                .get(player)
                .and_then(|p| p.body())
                .and_then(|b| b.grip(&state.world.physics.world))
            && suit.support.is_some_and(|s| s.collider == g.collider)
            && self.grip_cooldown == 0
        {
            self.grip_cooldown = 16;
            self.carry = None;
            return pack_action(SurfaceSortieAction {
                brake_held: true,
                ..Default::default()
            });
        }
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
            // If a heavy landing ever tipped the 45 kg tank onto its side on
            // GANTRY_DECK, lift and nudge it back upright instead of releasing
            // it flat in a loop.
            let tank_upright = state.heavy_pad_pose_for(player).is_none_or(|(_, up, _)| {
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.world.physics.world.motion(t.body()))
                    .is_none_or(|m| Vec2::from_radians(m.angle).dot(up).abs() >= 0.85)
            });
            if is_foundry && !is_ore_load && !tank_upright {
                self.settle_ticks = 0;
                self.carry = None;
                let windy = state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                let (min_ticks, period) = if windy { (180, 120) } else { (600, 240) };
                if state.combat_enabled()
                    && self.stage_ticks > min_ticks
                    && self.stage_ticks % period == 0
                    && self.grip_cooldown == 0
                {
                    // Release briefly so gravity settles the tipped tank cleanly
                    // before regripping upright instead of hopping forever.
                    self.grip_cooldown = 16;
                    return pack_action(SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    });
                }
                let dir = if here.x < -1.55 { 0.45 } else { -0.45 };
                return pack_action(SurfaceSortieAction {
                    horizontal: dir,
                    primary_held: self.jump_if(suit.energy >= 0.55, suit.grounded()),
                    ..Default::default()
                });
            }
            let mut load_err = target_load_x - load_loc.x;
            // Never bulldoze a second ore boulder—or a salvaged HeavyTank
            // already safely inboard on GANTRY_DECK—rightward into an existing
            // staged ore boulder. If blocked ahead, release cleanly in place.
            if load_err > 0.0
                && ((is_ore_load && load_loc.x >= GANTRY_LEFT_EDGE_X + 0.24)
                    || (!is_ore_load && load_loc.x >= -1.40 && load_loc.x <= -0.35))
            {
                let held_entity = state
                    .pilots
                    .get(player)
                    .and_then(|p| p.body())
                    .and_then(|b| b.grip(&state.world.physics.world))
                    .map(|g| g.collider.entity);
                let check_right = if is_ore_load {
                    target_load_x + 0.55
                } else {
                    (load_loc.x + 0.90).min(0.45)
                };
                let blocked_ahead = state.heavy_pad_pose_for(player).is_some_and(|(o, u, r)| {
                    heavy.feedstock.iter().any(|piece| {
                        Some(piece.body.entity) != held_entity
                            && state
                                .world
                                .physics
                                .world
                                .motion(piece.body)
                                .is_some_and(|m| {
                                    let d = m.position - o;
                                    let loc = Vec2::new(d.dot(r), d.dot(u));
                                    loc.y >= gantry_top + 0.05
                                        && loc.x > load_loc.x
                                        && loc.x <= check_right
                                })
                    })
                });
                let stalled_on_deck = !is_ore_load
                    && !heavy.feedstock.is_empty()
                    && self.stage_ticks > 300
                    && suit.relative_speed.abs() < 0.08;
                if blocked_ahead || stalled_on_deck {
                    load_err = 0.0;
                }
            }
            let tol = if !is_ore_load {
                if is_foundry {
                    0.04
                } else if is_scratch {
                    0.04
                } else {
                    0.06
                }
            } else if is_scratch && self.stage_ticks > 600 {
                0.14
            } else {
                0.08
            };
            // Schmitt-trigger hysteresis so a slightly tilted tank rocking back
            // 2–3 mm on release of walk torque never resets `settle_ticks` at
            // the boundary.
            let active_tol = if is_foundry && !is_ore_load && self.settle_ticks > 0 {
                tol + 0.03
            } else {
                tol
            };
            if load_err.abs() > active_tol && here.x <= -0.60 {
                self.settle_ticks = 0;
                let walk = if is_foundry && !is_ore_load {
                    (load_err * 2.2).abs().clamp(0.26, 0.34).copysign(load_err)
                } else if is_scratch && self.stage_ticks > 400 {
                    let floor = if is_ore_load { 0.34 } else { 0.30 };
                    (load_err * 2.4).abs().clamp(floor, 0.42).copysign(load_err)
                } else {
                    (load_err * 2.0).clamp(-0.36, 0.36)
                };
                // If the tank's right edge hooked over GANTRY_DECK's `-0.28 m`
                // lip and stalls pulling left, hop gently to clear the lip.
                let unhook = is_foundry
                    && !is_ore_load
                    && load_err < -tol
                    && load_loc.x > -0.55
                    && self.stage_ticks > 400
                    && suit.relative_speed.abs() < 0.08;
                return pack_action(SurfaceSortieAction {
                    horizontal: walk,
                    primary_held: self.jump_if(unhook, suit.grounded()),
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

        // Still down on the rocky ground, FOUNDRY, or LEFT_SILL: launch cleanly
        // off the ground via Carry so we never ram the gripped load into a
        // quarry lip or the 20 cm vertical step at LEFT_SILL (-4.31 m).
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player).expect("pad pose");
        let frame = state.planet_frame(heavy.planet);

        let load_offset = (load_loc.x - here.x).clamp(-0.48, 0.48);
        let max_pilot_x = if target_load_x < -1.5 {
            if state.combat_enabled() && target_load_x > -2.35 {
                (target_load_x + 0.45).min(-1.62)
            } else {
                -1.78
            }
        } else {
            -1.20
        };
        let surface_y = |x: f32| -(x * x) / (2.0 * surface_radius);
        let suit_right = Vec2::new(suit.up.y, -suit.up.x);
        let (target_pilot_x, target_y, to_deck, ctrl, launched, frame_walk) = if !is_foundry {
            let distant_tank = target_load_x > -1.2 && here.x < -6.20;
            let (tx, ty, approach_side) = if distant_tank {
                (-5.25, half_h - 0.15, -0.60)
            } else {
                let tx =
                    (target_load_x - load_offset).clamp(GANTRY_LEFT_EDGE_X + 0.50, max_pilot_x);
                let ty = if here.x < GANTRY_LEFT_EDGE_X + 0.15 {
                    gantry_top + half_h + 0.80
                } else {
                    gantry_top + half_h
                };
                (tx, ty, (-4.05 - tx).min(-1.0))
            };
            if is_scratch
                && is_ore_load
                && self.stage_ticks > 400
                && !distant_tank
                && !suit.grounded()
                && here.x >= GANTRY_LEFT_EDGE_X + 0.25
                && here.x <= -0.65
                && (here.x - tx).abs() <= 0.35
                && here.y <= gantry_top + half_h + 0.22
                && load_loc.x >= GANTRY_LEFT_EDGE_X + 0.25
            {
                return pack_action(SurfaceSortieAction::default());
            }
            let goal_pos = pad_origin + pad_right * tx + pad_up * ty;
            let goal_vel = motion::point_velocity(frame, goal_pos);
            let hop = self.carry.get_or_insert_with(|| CarryHop {
                carry: Carry::over_ledge(approach_side),
                target_x: tx,
                base_y: ty,
                lip_x: GANTRY_LEFT_EDGE_X + 0.15,
                lip_boost: 0.0,
                to_deck: !distant_tank,
                clear_at_height: false,
                cleared: true,
            });
            let Some(pack) = state.pilots[player]
                .body()
                .and_then(SpacelingAssembly::jetpack)
            else {
                return pack_action(SurfaceSortieAction::default());
            };
            let ctrl = hop.carry.control(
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
            let frame_walk = if state.combat_enabled() {
                (goal_vel - pack.reference_velocity).dot(suit_right)
                    / engine_rapier::spaceling::jetpack::AIR_SPEED
            } else {
                0.0
            };
            (
                tx,
                ty,
                !distant_tank,
                ctrl,
                hop.carry.launched(),
                frame_walk,
            )
        } else {
            // Plan the multi-hop Carry destination ONCE while grounded so crossing
            // a staging threshold in mid-air never teleports the goal mid-flight.
            let has_canopy = heavy.canopy.is_some();
            let hop = self.carry.get_or_insert_with(|| {
                let foundry_tank_to_deck = !is_ore_load && !has_canopy && here.x < -4.35;
                let deep_quarry_pit = is_ore_load
                    && (here.x < -8.60
                        || (state.combat_enabled()
                            && here.x < -7.50
                            && here.y < surface_y(here.x) - 1.5));
                let distant_ore = is_ore_load && !deep_quarry_pit && here.x < -6.65;
                let foundry_to_sill = (!is_ore_load && has_canopy && here.x < -4.35)
                    || (is_ore_load && !deep_quarry_pit && !distant_ore && here.x < -4.35);
                if foundry_tank_to_deck {
                    // Direct 1-hop Carry from FOUNDRY onto the left bay of
                    // GANTRY_DECK (`-2.65 m`): stays well left of the `-3.38 m`
                    // deck overhang during vertical climb, then drops lip_boost
                    // once clear of deck height so it lands softly upright with
                    // plenty of jetpack margin and walks right to `-0.90 m`.
                    let tx = -2.65;
                    let launch_x = (here.x + 0.55).min(-4.65);
                    CarryHop {
                        carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                        target_x: tx,
                        base_y: gantry_top + half_h,
                        lip_x: GANTRY_LEFT_EDGE_X + 0.15,
                        lip_boost: 0.75,
                        to_deck: true,
                        clear_at_height: true,
                        cleared: false,
                    }
                } else if deep_quarry_pit {
                    // Stage 0: climb vertically until the hanging boulder itself
                    // clears the intact rim height, then arc onto a nearby upper
                    // bench well clear of FOUNDRY's `-6.35 m` steel wall.
                    let tx = if state.combat_enabled() {
                        (here.x + 1.15).min(-7.25)
                    } else {
                        (here.x + 1.15).clamp(-8.20, -7.25)
                    };
                    let gy = if state.combat_enabled() {
                        let sy = surface_y(tx);
                        let probe = pad_origin + pad_right * tx + pad_up * (sy + 2.5);
                        state
                            .world
                            .physics
                            .material_ground_ray(heavy.planet, probe, -pad_up, 6.0)
                            .map_or(sy, |h| (h.point - pad_origin).dot(pad_up))
                    } else {
                        surface_y(tx)
                    };
                    let base_y = gy + half_h;
                    let lip_boost = if state.combat_enabled() && base_y - here.y > 1.2 {
                        0.45
                    } else {
                        0.88
                    };
                    let side = (here.x - tx).min(-0.85);
                    CarryHop {
                        carry: Carry::over_ledge(side),
                        target_x: tx,
                        base_y,
                        lip_x: tx - 0.45,
                        lip_boost,
                        to_deck: false,
                        clear_at_height: true,
                        cleared: false,
                    }
                } else if distant_ore {
                    // Stage 1 ferry from foundry quarry (`x < -6.65 m`) onto the
                    // level foundry hearth staging bench (`-5.40 m`), keeping
                    // clearance until over FOUNDRY's `-6.35 m` steel edge.
                    let tx = -5.40;
                    let base_y = SILL_TOP + half_h;
                    let windy = state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                    let lip_boost = if state.combat_enabled()
                        && (windy || self.stage_ticks > 600)
                        && base_y - here.y > 1.2
                    {
                        0.30
                    } else {
                        0.85
                    };
                    let side = (here.x.min(-6.85) - tx).min(-0.75);
                    CarryHop {
                        carry: Carry::over_ledge(side),
                        target_x: tx,
                        base_y,
                        lip_x: -6.25,
                        lip_boost,
                        to_deck: false,
                        clear_at_height: false,
                        cleared: false,
                    }
                } else if foundry_to_sill {
                    // Stage 2 arc across the 34 cm foundry-to-sill gap onto
                    // `LEFT_SILL` (`-3.75 m`) so the final lift onto `GANTRY_DECK`
                    // runs effortlessly within one jetpack tank and completely
                    // outside any overhead `FoundryCanopy` eaves (`x = -4.15 m`).
                    let in_gap = here.y < SILL_TOP + half_h - 0.10;
                    CarryHop {
                        carry: if in_gap {
                            Carry::over_ledge(-0.85)
                        } else {
                            Carry::default()
                        },
                        target_x: -3.75,
                        base_y: SILL_TOP + half_h,
                        lip_x: if in_gap { -4.25 } else { -99.0 },
                        lip_boost: if in_gap { 0.55 } else { 0.0 },
                        to_deck: false,
                        clear_at_height: in_gap,
                        cleared: !in_gap,
                    }
                } else if state.combat_enabled()
                    && !is_ore_load
                    && here.x > -0.45
                    && here.y < SILL_TOP - 0.20
                {
                    // Stage 1 vent-pit extraction: climb vertically out of a
                    // deep exhaust trench onto RIGHT_SILL (`+0.60 m`) so the
                    // next hop lifts cleanly onto GANTRY_DECK with full energy.
                    let tx: f32 = 0.60;
                    CarryHop {
                        carry: Carry::over_ledge((here.x - tx).min(-0.65)),
                        target_x: tx,
                        base_y: SILL_TOP + half_h,
                        lip_x: 0.20,
                        lip_boost: 0.65,
                        to_deck: false,
                        clear_at_height: true,
                        cleared: false,
                    }
                } else if state.combat_enabled() && !is_ore_load && here.x > -0.35 {
                    // Recover a vent-fallen HeavyTank back leftward from RIGHT_SILL
                    // up onto GANTRY_DECK (`-1.25 m`).
                    let tx: f32 = -1.25;
                    CarryHop {
                        carry: Carry::over_ledge((here.x - tx).max(1.0)),
                        target_x: tx,
                        base_y: gantry_top + half_h,
                        lip_x: -0.35,
                        lip_boost: 0.75,
                        to_deck: true,
                        clear_at_height: true,
                        cleared: false,
                    }
                } else if !is_ore_load && has_canopy {
                    // Lift from `LEFT_SILL` onto the safe left bay of
                    // `GANTRY_DECK` (`-2.45 m`) well short of the `-0.28 m`
                    // right cliff, then walk smoothly rightward to `-0.70 m`.
                    let tx: f32 = -2.45;
                    let launch_x: f32 = -4.05;
                    CarryHop {
                        carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                        target_x: tx,
                        base_y: gantry_top + half_h,
                        lip_x: GANTRY_LEFT_EDGE_X + 0.15,
                        lip_boost: 0.72,
                        to_deck: true,
                        clear_at_height: true,
                        cleared: false,
                    }
                } else {
                    let tx =
                        (target_load_x - load_offset).clamp(GANTRY_LEFT_EDGE_X + 0.50, max_pilot_x);
                    let launch_x = if !is_ore_load { -4.30 } else { -4.05 };
                    CarryHop {
                        carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                        target_x: tx,
                        base_y: gantry_top + half_h,
                        lip_x: GANTRY_LEFT_EDGE_X + 0.15,
                        lip_boost: 0.80,
                        to_deck: true,
                        clear_at_height: false,
                        cleared: false,
                    }
                }
            });
            let pit_clear_y = if state.combat_enabled() {
                hop.base_y - half_h + 0.25
            } else {
                surface_y(hop.target_x) + 0.30
            };
            let clear_pit =
                !hop.to_deck && load_loc.y >= pit_clear_y && here.y >= hop.base_y + 0.12;
            let clear_deck = hop.to_deck && here.y >= hop.base_y + 0.42;
            let crossed_lip = if hop.lip_x > hop.target_x {
                here.x <= hop.lip_x
            } else {
                here.x >= hop.lip_x
            };
            if crossed_lip || (hop.clear_at_height && (clear_pit || clear_deck)) {
                hop.cleared = true;
            }
            let target_y = if hop.cleared {
                hop.base_y
            } else {
                hop.base_y + hop.lip_boost
            };
            // If still hovering low right over the gantry deck target after a long
            // lift with the carried boulder touching deck, cut thrust to touch down.
            if is_scratch
                && is_ore_load
                && self.stage_ticks > 400
                && hop.to_deck
                && !suit.grounded()
                && here.x >= GANTRY_LEFT_EDGE_X + 0.25
                && here.x <= -0.65
                && (here.x - hop.target_x).abs() <= 0.35
                && here.y <= gantry_top + half_h + 0.22
                && load_loc.x >= GANTRY_LEFT_EDGE_X + 0.25
            {
                return pack_action(SurfaceSortieAction::default());
            }
            let goal_pos = pad_origin + pad_right * hop.target_x + pad_up * target_y;
            let goal_vel = motion::point_velocity(frame, goal_pos);
            let Some(pack) = state.pilots[player]
                .body()
                .and_then(SpacelingAssembly::jetpack)
            else {
                return pack_action(SurfaceSortieAction::default());
            };
            let ctrl = hop.carry.control(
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
            let frame_walk = if state.combat_enabled() {
                (goal_vel - pack.reference_velocity).dot(suit_right)
                    / engine_rapier::spaceling::jetpack::AIR_SPEED
            } else {
                0.0
            };
            (
                hop.target_x,
                target_y,
                hop.to_deck,
                ctrl,
                hop.carry.launched(),
                frame_walk,
            )
        };
        let _ = (target_pilot_x, target_y, to_deck);
        // If a tilted or wedged load keeps `suit.relative_speed > 0.25` while
        // fully charged and grounded off-deck—or bridges the pilot airborne
        // inside a gap (e.g. between FOUNDRY and LEFT_SILL) before Carry ever
        // launches—release briefly so the load settles and can be regripped
        // cleanly from solid footing.
        let wedged_pre_launch =
            (suit.grounded() && suit.energy >= 0.99 && suit.relative_speed.abs() > 0.25)
                || (state.combat_enabled() && !suit.grounded());
        if is_foundry
            && !on_gantry
            && !launched
            && wedged_pre_launch
            && self.stage_ticks >= 360
            && self.stage_ticks % 90 == 0
            && self.grip_cooldown == 0
        {
            self.grip_cooldown = 16;
            self.carry = None;
            return pack_action(SurfaceSortieAction {
                brake_held: true,
                ..Default::default()
            });
        }
        let facing = state.pilots.get(player).map_or(1.0, |p| p.facing);
        let walk = if is_foundry
            && !launched
            && !on_gantry
            && suit.grounded()
            && self.stage_ticks > if state.combat_enabled() { 60 } else { 200 }
            && suit.relative_speed.abs() > 0.24
        {
            if state.combat_enabled() {
                (-suit.relative_speed * 1.2).clamp(-0.60, 0.60)
            } else {
                (-suit.relative_speed * 0.9).clamp(-0.30, 0.30)
            }
        } else if is_foundry
            && is_ore_load
            && launched
            && !suit.grounded()
            && facing > 0.0
            && ctrl.walk > frame_walk
        {
            let cap = if load_loc.x < here.x + 0.15 {
                0.15
            } else {
                0.42
            };
            ctrl.walk.min((frame_walk + cap).clamp(-1.0, 1.0))
        } else {
            ctrl.walk
        };
        // If Carry landed short (or finished an intermediate staging hop),
        // reset it cleanly so we recharge and take the next lift.
        let reset_period = if is_foundry { 25 } else { 45 };
        if suit.grounded() && !on_gantry && launched && self.stage_ticks % reset_period == 0 {
            self.carry = None;
        }
        // Feather upward jetpack thrust if a heavy 75 kg boulder lags close to
        // `grip::SLIP` (0.76 m) during a steep quarry pit climb.
        let rel_vy = (suit.motion.linear_velocity
            - motion::point_velocity(frame, suit.motion.position))
        .dot(pad_up);
        let load_stretched = state.combat_enabled()
            && is_foundry
            && is_ore_load
            && launched
            && !suit.grounded()
            && rel_vy > 2.0
            && (here.distance_to(load_loc) > 0.60 || here.y - load_loc.y > 0.46);
        pack_action(SurfaceSortieAction {
            horizontal: walk,
            primary_held: ctrl.jump_held && !load_stretched,
            ..Default::default()
        })
    }
}

/// Return the nearest live mined mineral ore boulder or harvested 75 kg
/// Evergreen timber fuel block resting off `GANTRY_DECK` (on bare planetary
/// rock or `LEFT_SILL`) ready to be airlifted onto the deck.
fn ground_ore_boulder(state: &SurfaceSortieState, player: usize) -> Option<(LooseWood, Vec2)> {
    let heavy = state.world.terrain.heavy_launch(player)?;
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
    let gantry_top = state.heavy_gantry_top();
    let world = &state.world.physics.world;
    let timber_fuel = state
        .world
        .terrain
        .evergreens
        .fuel_offcuts(world, super::super::evergreen::EVERGREEN_FUEL_MIN_MASS);
    heavy
        .feedstock
        .iter()
        .chain(timber_fuel.iter())
        .filter_map(|&piece| {
            let pos = world.motion(piece.body)?.position;
            let d = pos - pad_origin;
            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
            let on_deck = (-3.42..=-0.30).contains(&loc.x)
                && (gantry_top + 0.10..=gantry_top + 0.72).contains(&loc.y);
            let min_x = if heavy.turret.is_some() { -22.5 } else { -16.5 };
            let max_x = if state.combat_enabled() {
                -3.45
            } else {
                f32::INFINITY
            };
            // In combat matches, ignore boulders wedged underneath GANTRY_DECK
            // or dropped off the right cliff so HaulOre never bounces against
            // the deck edge; MineOre will cut a fresh quarry block instead.
            (!on_deck && loc.x >= min_x && loc.x <= max_x).then_some((piece, loc))
        })
        // Pick the rightmost ground boulder so the pilot always approaches from
        // the open right quarry bench without stepping over another boulder.
        .max_by(|(a, la), (b, lb)| {
            la.x.total_cmp(&lb.x)
                .then_with(|| b.body.entity.cmp(&a.body.entity))
        })
}
