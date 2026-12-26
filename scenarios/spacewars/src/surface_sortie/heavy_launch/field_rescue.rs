//! Autonomous field-engineered orbital rescue controller (`FieldRescueLauncher`):
//!
//! 1. `AnchorLeftSill`: stands on the open left tail of unbolted `LEFT_SILL`
//!    over intact solid rock and holds `J / RB` (`1.0 s`) to drive the real
//!    structural rock-anchor bolt into the rotating planet.
//! 2. `AnchorRightSill`: jetpack-hops high above the gantry and parked booster
//!    onto `RIGHT_SILL` behind the sled, settles gently, and holds `J / RB`
//!    (`1.0 s`) to bolt `RIGHT_SILL` dead-level into intact rock.
//! 3. `ExcavateTrench`: hops over the parked booster to the anchored
//!    `RIGHT_SILL` rim beside the `0.42 m` open blast throat and fires the real
//!    aimed `SurfaceMiningAction` laser down into the rotating planet's rock
//!    (`radius = 0` narrow throat, cycling to `radius = 1` deep chamber) until
//!    the real `2.0 m` heavy exhaust corridor is completely clear.
//! 4. `StageBehindSled`: hops back behind the parked `CrawlerSled` handle on
//!    `RIGHT_SILL` and hands straight over to canonical `RendezvousLauncher` +
//!    `CrewLauncher` to roll the sled over the newly excavated pit, lock, clamp
//!    and fuel the heavy booster, launch into a gravity turn, stage separate,
//!    EVA to the orbiting Spacewars starship's cyan airlock, board, and fly away.

use super::*;
use crate::surface_sortie::material::SurfaceMiningAction;

const MINING_STAGE_TICKS: u32 = 1_500;
const MOVE_STAGE_TICKS: u32 = 1_200;
const LEFT_ANCHOR_X: f32 = -3.68;
const RIGHT_ANCHOR_X: f32 = 2.38;
const RIM_STAND_X: f32 = 0.26;
const REQUIRED_TRENCH_DEPTH: f32 = 2.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldRescueStage {
    AnchorLeftSill,
    AnchorRightSill,
    ExcavateTrench,
    StageBehindSled,
    Rendezvous(RendezvousStage),
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct FieldRescueLauncher {
    stage: FieldRescueStage,
    rendezvous: Option<RendezvousLauncher>,
    stage_ticks: u32,
    cycle_cooldown: u8,
    prev_jump: bool,
    sweep: u32,
}

impl FieldRescueLauncher {
    pub fn stage(&self) -> FieldRescueStage {
        self.stage
    }

    pub(crate) fn resume(state: &SurfaceSortieState) -> Option<Self> {
        let obs = state.heavy_launch(0)?;
        if !obs.field_prep {
            return None;
        }
        if obs.broken || (!obs.boarded && obs.target_ship.is_none()) {
            return Some(Self {
                stage: FieldRescueStage::Stopped,
                rendezvous: None,
                stage_ticks: 0,
                cycle_cooldown: 0,
                prev_jump: false,
                sweep: 0,
            });
        }
        if obs.boarded || obs.airborne {
            let rendezvous = RendezvousLauncher::resume_for(state, 0)?;
            return Some(Self {
                stage: FieldRescueStage::Rendezvous(rendezvous.stage()),
                rendezvous: Some(rendezvous),
                stage_ticks: 0,
                cycle_cooldown: 0,
                prev_jump: false,
                sweep: 0,
            });
        }
        let stage = if obs.sills[0].is_none() {
            FieldRescueStage::AnchorLeftSill
        } else if obs.sills[1].is_none() {
            FieldRescueStage::AnchorRightSill
        } else if !obs.trench_clear || obs.trench_depth < REQUIRED_TRENCH_DEPTH {
            FieldRescueStage::ExcavateTrench
        } else {
            let behind_sled = state
                .spaceling_snapshot(0)
                .zip(state.heavy_pad_pose())
                .is_some_and(|(s, (o, _, r))| (s.motion.position - o).dot(r) >= 2.0);
            if obs.sled_locked || behind_sled {
                let rendezvous = RendezvousLauncher::resume_for(state, 0)?;
                return Some(Self {
                    stage: FieldRescueStage::Rendezvous(rendezvous.stage()),
                    rendezvous: Some(rendezvous),
                    stage_ticks: 0,
                    cycle_cooldown: 0,
                    prev_jump: false,
                    sweep: 0,
                });
            }
            FieldRescueStage::StageBehindSled
        };
        Some(Self {
            stage,
            rendezvous: None,
            stage_ticks: 0,
            cycle_cooldown: 0,
            prev_jump: false,
            sweep: 0,
        })
    }

    fn enter(&mut self, next: FieldRescueStage) {
        self.stage = next;
        self.stage_ticks = 0;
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
        if !obs.field_prep {
            self.stage = FieldRescueStage::Stopped;
            return Some(neutral());
        }

        if let FieldRescueStage::Rendezvous(_) = self.stage {
            let rendezvous = self.rendezvous.as_mut()?;
            let mut actions = state.rendezvous_launcher_actions(rendezvous)?.to_vec();
            actions.push(SurfaceMiningAction::default().encode(owner));
            self.stage = FieldRescueStage::Rendezvous(rendezvous.stage());
            return Some(actions);
        }
        if self.stage == FieldRescueStage::Stopped {
            return Some(neutral());
        }
        if obs.broken || obs.target_ship.is_none() {
            self.stage = FieldRescueStage::Stopped;
            return Some(neutral());
        }

        self.stage_ticks = self.stage_ticks.saturating_add(1);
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
        let energy = state
            .pilots
            .first()
            .and_then(SurfacePilot::body)
            .map_or(0.0, SpacelingAssembly::energy);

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

        match self.stage {
            FieldRescueStage::AnchorLeftSill => {
                if obs.sills[0].is_some() {
                    self.enter(if obs.sills[1].is_none() {
                        FieldRescueStage::AnchorRightSill
                    } else {
                        FieldRescueStage::ExcavateTrench
                    });
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = FieldRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_left_sill = suit.support.is_some_and(|s| s.collider.entity == LEFT_SILL);
                if on_left_sill && here.x <= -3.28 && here.x >= -4.15 {
                    let err = LEFT_ANCHOR_X - here.x;
                    if err.abs() > 0.14 {
                        let mut out = SurfaceSortieAction {
                            horizontal: (err * 2.5).clamp(-0.45, 0.45),
                            ..Default::default()
                        }
                        .with_launch(owner, false, false)
                        .to_vec();
                        out.push(SurfaceMiningAction::default().encode(owner));
                        return Some(out);
                    }
                    let steady = suit.relative_speed.abs() <= 0.15;
                    let mut out = SurfaceSortieAction::default()
                        .with_launch(owner, steady, false)
                        .to_vec();
                    out.push(SurfaceMiningAction::default().encode(owner));
                    return Some(out);
                }
                if suit.grounded() && here.x > -3.25 && energy < 0.80 {
                    return Some(neutral());
                }
                let err = LEFT_ANCHOR_X - here.x;
                let over_obstacles = here.x > -3.35 && here.x < 2.05;
                let climbing_clear = over_obstacles && here.y < 1.85 + half_h;
                let brake_landing = !suit.grounded() && here.x <= -3.40 && vy < -2.2;
                let need_lift = (here.x > -3.45 && here.y < 2.05 + half_h) || brake_landing;
                let walk = if climbing_clear {
                    0.0
                } else if suit.grounded() {
                    (err * 2.0).clamp(-0.55, 0.55)
                } else {
                    (err * 0.95).clamp(-0.52, 0.52)
                };
                let mut out = SurfaceSortieAction {
                    horizontal: walk,
                    primary_held: self.jump_if(need_lift, suit.grounded()),
                    ..Default::default()
                }
                .with_launch(owner, false, false)
                .to_vec();
                out.push(SurfaceMiningAction::default().encode(owner));
                Some(out)
            }

            FieldRescueStage::AnchorRightSill => {
                if obs.sills[1].is_some() {
                    self.enter(
                        if !obs.trench_clear || obs.trench_depth < REQUIRED_TRENCH_DEPTH {
                            FieldRescueStage::ExcavateTrench
                        } else {
                            FieldRescueStage::StageBehindSled
                        },
                    );
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = FieldRescueStage::Stopped;
                    return Some(neutral());
                }
                let on_right_sill = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL);
                if on_right_sill && here.x >= 2.08 && here.x <= 3.05 {
                    let err = RIGHT_ANCHOR_X - here.x;
                    if err.abs() > 0.16 {
                        let mut out = SurfaceSortieAction {
                            horizontal: (err * 2.5).clamp(-0.45, 0.45),
                            ..Default::default()
                        }
                        .with_launch(owner, false, false)
                        .to_vec();
                        out.push(SurfaceMiningAction::default().encode(owner));
                        return Some(out);
                    }
                    let steady = suit.relative_speed.abs() <= 0.15;
                    let mut out = SurfaceSortieAction::default()
                        .with_launch(owner, steady, false)
                        .to_vec();
                    out.push(SurfaceMiningAction::default().encode(owner));
                    return Some(out);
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
                let mut out = SurfaceSortieAction {
                    horizontal: walk,
                    primary_held: self.jump_if(need_lift, suit.grounded()),
                    ..Default::default()
                }
                .with_launch(owner, false, false)
                .to_vec();
                out.push(SurfaceMiningAction::default().encode(owner));
                Some(out)
            }

            FieldRescueStage::ExcavateTrench => {
                if obs.trench_clear && obs.trench_depth >= REQUIRED_TRENCH_DEPTH {
                    self.enter(FieldRescueStage::StageBehindSled);
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_STAGE_TICKS {
                    self.stage = FieldRescueStage::Stopped;
                    return Some(neutral());
                }
                let mining = state.mining_observation(0)?;
                let on_rim = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL)
                    && here.x >= 0.18
                    && here.x <= 0.65;
                if !on_rim {
                    if suit.grounded() && here.x > 0.65 && energy < 0.70 {
                        return Some(neutral());
                    }
                    // Hop cleanly over the parked booster (`top = 0.94 m`) onto
                    // the anchored RIGHT_SILL rim `[+0.21, +0.67]`.
                    let err = RIM_STAND_X - here.x;
                    let over_booster = here.x > 0.55 && here.x < 2.10;
                    let climbing_clear = over_booster && here.y < 1.30 + half_h;
                    let brake_landing = !suit.grounded() && here.x <= 0.55 && vy < -2.0;
                    let need_lift = (here.x > 0.45 && here.y < 1.50 + half_h) || brake_landing;
                    let walk = if climbing_clear {
                        0.0
                    } else if suit.grounded() {
                        (err * 2.0).clamp(-0.45, 0.45)
                    } else {
                        (err * 1.1).clamp(-0.45, 0.45)
                    };
                    let mut out = SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    }
                    .with_launch(owner, false, false)
                    .to_vec();
                    out.push(SurfaceMiningAction::default().encode(owner));
                    return Some(out);
                }
                let err = RIM_STAND_X - here.x;
                if err.abs() > 0.025 {
                    let mut out = SurfaceSortieAction {
                        horizontal: (err * 3.0).clamp(-0.35, 0.35),
                        ..Default::default()
                    }
                    .with_launch(owner, false, false)
                    .to_vec();
                    out.push(SurfaceMiningAction::default().encode(owner));
                    return Some(out);
                }
                if pilot.facing > 0.0 {
                    let mut out = SurfaceSortieAction {
                        horizontal: -0.15,
                        ..Default::default()
                    }
                    .with_launch(owner, false, false)
                    .to_vec();
                    out.push(SurfaceMiningAction::default().encode(owner));
                    return Some(out);
                }
                if !mining.armed {
                    return Some(neutral());
                }
                let want_radius = if obs.trench_depth < 1.25 { 0 } else { 1 };
                if mining.radius != want_radius {
                    let cycle = self.cycle_cooldown == 0;
                    if cycle {
                        self.cycle_cooldown = 4;
                    }
                    let mut out = SurfaceSortieAction::default()
                        .with_launch(owner, false, false)
                        .to_vec();
                    out.push(
                        SurfaceMiningAction {
                            aim: -pad_up,
                            held: false,
                            cycle,
                        }
                        .encode(owner),
                    );
                    return Some(out);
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
                    (-0.07, d_mid)
                } else if d_left <= d_right {
                    (-0.14, d_left)
                } else {
                    (-0.02, d_right)
                };
                self.sweep = self.sweep.wrapping_add(1);
                let wobble: f32 = match (self.sweep / 16) % 3 {
                    1 => -0.05,
                    2 => 0.04,
                    _ => 0.0,
                };
                let clipped_right = mining.beam.is_some_and(|(_, hit)| {
                    let h = hit - pad_origin;
                    h.dot(pad_up) >= -0.02 && h.dot(pad_right) >= 0.19
                });
                let shift = if clipped_right { -0.09 } else { 0.0 };
                let origin = suit.motion.position + suit.up * 0.2;
                let target = pad_origin
                    + pad_right * (base_x + wobble + shift).clamp(-0.20_f32, 0.06)
                    - pad_up * (aim_depth + 0.55).max(1.25).min(2.90);
                let aim = (target - origin).normalized();
                let mut out = SurfaceSortieAction::default()
                    .with_launch(owner, false, false)
                    .to_vec();
                out.push(
                    SurfaceMiningAction {
                        aim,
                        held: true,
                        cycle: false,
                    }
                    .encode(owner),
                );
                Some(out)
            }

            FieldRescueStage::StageBehindSled => {
                let on_right_tail = suit
                    .support
                    .is_some_and(|s| s.collider.entity == RIGHT_SILL)
                    && here.x >= 2.08;
                if on_right_tail {
                    if let Some(rendezvous) = RendezvousLauncher::resume_for(state, 0) {
                        self.rendezvous = Some(rendezvous);
                        self.enter(FieldRescueStage::Rendezvous(rendezvous.stage()));
                    } else {
                        self.stage = FieldRescueStage::Stopped;
                    }
                    return Some(neutral());
                }
                if self.stage_ticks > MOVE_STAGE_TICKS {
                    self.stage = FieldRescueStage::Stopped;
                    return Some(neutral());
                }
                if suit.grounded() && here.x < 2.05 && energy < 0.70 {
                    return Some(neutral());
                }
                let err = RIGHT_ANCHOR_X - here.x;
                let over_booster = here.x < 2.05;
                let climbing_clear = over_booster && here.y < 1.30 + half_h;
                let brake_landing = !suit.grounded() && here.x >= 2.10 && vy < -2.0;
                let need_lift = (here.x < 2.15 && here.y < 1.50 + half_h) || brake_landing;
                let walk = if climbing_clear {
                    0.0
                } else if suit.grounded() {
                    (err * 2.0).clamp(-0.45, 0.45)
                } else {
                    (err * 1.1).clamp(-0.50, 0.50)
                };
                let mut out = SurfaceSortieAction {
                    horizontal: walk,
                    primary_held: self.jump_if(need_lift, suit.grounded()),
                    ..Default::default()
                }
                .with_launch(owner, false, false)
                .to_vec();
                out.push(SurfaceMiningAction::default().encode(owner));
                Some(out)
            }

            FieldRescueStage::Rendezvous(_) | FieldRescueStage::Stopped => Some(neutral()),
        }
    }
}
