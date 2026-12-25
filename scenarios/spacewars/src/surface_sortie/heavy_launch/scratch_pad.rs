//! Autonomous from-scratch launch pad construction + ISRU planetary rescue
//! controller (`ScratchPadLauncher`):
//!
//! Starts on intact rotating planetary rock (`removed_cells == 0`) with
//! **zero pre-built gantry**, zero pre-staged propellant blocks, and zero
//! structural bolts. Both unbolted rail sills rest on rock, while two 72 kg
//! modular square crib piers (`0.57 × 0.57 m`), a 72 kg `3.10 m` hollow steel
//! truss loading deck, and a dry 45 kg heavy tank sit loose on bare planetary
//! rock beside a natural exposed golden `ORE` deposit:
//!
//! 1. `AnchorLeftSill` -> `AnchorRightSill`: bolt both unanchored rail sills
//!    dead-level into intact rotating rock (`RB / J`, `1.0 s` each).
//! 2. `PlaceFrontPier` -> `BoltFrontPier`: carry and jetpack-lift the 72 kg
//!    front crib pier onto `LEFT_SILL` near `x = -0.969 m` (right face near
//!    `-0.684 m` forms the real physical stop for the 265 kg crawler sled) and
//!    bolt it.
//! 3. `PlaceRearPier` -> `BoltRearPier`: carry and lift the 72 kg rear crib
//!    pier onto `LEFT_SILL` near `x = -2.88 m` and bolt it.
//! 4. `LaunchDeck` -> `BoltDeck`: grip the right tip of the 72 kg `3.10 m`
//!    truss bridge girder, incrementally launch it rightward across the rear
//!    pier and front pier until indexed to the bolted front pier
//!    (`front_x - 0.85 m`), release flat, and bolt it to both piers (`RB / J`,
//!    `1.0 s`).
//! 5. `HandOff(IsruRescueStage)`: delegate directly to canonical
//!    `IsruRescueLauncher` -> `RendezvousLauncher` -> `CrewLauncher` to mine
//!    the 2.2 m blast trench, salvage the 45 kg tank, quarry real golden `ORE`
//!    into two 75 kg mineral ore boulders, airlift both onto the hand-built
//!    gantry, press 150 kg of propellant, launch into orbit, fly microgravity
//!    EVA, and board the orbiting Spacewars starship.

use super::*;
use crate::surface_sortie::material::SurfaceMiningAction;
use engine_rapier::{navigation::NavigationGoal, spaceling::jetpack::Carry};

const STAGE_TICKS_LIMIT: u32 = 2_400;
const LEFT_ANCHOR_X: f32 = -3.68;
const RIGHT_ANCHOR_X: f32 = 2.38;
const FRONT_PIER_TARGET_X: f32 = -0.986;
const REAR_PIER_TARGET_X: f32 = SCRATCH_REAR_PIER_X;
const LEFT_SILL_EDGE_X: f32 = -4.31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScratchPadStage {
    AnchorLeftSill,
    AnchorRightSill,
    PlaceFrontPier,
    BoltFrontPier,
    PlaceRearPier,
    BoltRearPier,
    LaunchDeck,
    BoltDeck,
    HandOff(IsruRescueStage),
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct ScratchPadLauncher {
    stage: ScratchPadStage,
    isru: Option<IsruRescueLauncher>,
    carry: Option<Carry>,
    stage_ticks: u32,
    settle_ticks: u16,
    grip_cooldown: u8,
    prev_jump: bool,
}

impl ScratchPadLauncher {
    pub fn stage(&self) -> ScratchPadStage {
        self.stage
    }

    pub(crate) fn resume(state: &SurfaceSortieState) -> Option<Self> {
        let obs = state.heavy_launch(0)?;
        if !obs.scratch_pad {
            return None;
        }
        let mut me = Self {
            stage: ScratchPadStage::Stopped,
            isru: None,
            carry: None,
            stage_ticks: 0,
            settle_ticks: 0,
            grip_cooldown: 0,
            prev_jump: false,
        };
        if obs.broken || (!obs.boarded && obs.target_ship.is_none()) {
            return Some(me);
        }
        if obs.boarded || obs.airborne || obs.deck_bolted {
            let isru = IsruRescueLauncher::resume(state)?;
            me.stage = ScratchPadStage::HandOff(isru.stage());
            me.isru = Some(isru);
            return Some(me);
        }
        if obs.sills[0].is_none() {
            me.stage = ScratchPadStage::AnchorLeftSill;
        } else if obs.sills[1].is_none() {
            me.stage = ScratchPadStage::AnchorRightSill;
        } else if obs.piers[0].is_none() {
            me.stage = ScratchPadStage::PlaceFrontPier;
        } else if obs.piers[1].is_none() {
            me.stage = ScratchPadStage::PlaceRearPier;
        } else {
            me.stage = ScratchPadStage::LaunchDeck;
        }
        Some(me)
    }

    fn enter(&mut self, next: ScratchPadStage) {
        self.stage = next;
        self.carry = None;
        self.stage_ticks = 0;
        self.settle_ticks = 0;
        self.prev_jump = false;
    }

    fn jump_if(&mut self, want: bool, grounded: bool) -> bool {
        let out = want && !(grounded && self.prev_jump);
        self.prev_jump = out;
        out
    }

    pub(crate) fn actions(&mut self, state: &SurfaceSortieState) -> Option<Vec<Action>> {
        let pilot = state.pilots.first()?;
        let owner = pilot.owner;
        let pack_action = |action: SurfaceSortieAction, tool: bool| {
            let mut out = action.with_launch(owner, tool, false).to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let neutral = || pack_action(SurfaceSortieAction::default(), false);
        let obs = state.heavy_launch(0)?;
        if !obs.scratch_pad {
            self.stage = ScratchPadStage::Stopped;
            return Some(neutral());
        }

        if let ScratchPadStage::HandOff(_) = self.stage {
            let isru = self.isru.as_mut()?;
            let actions = state.isru_rescue_actions(isru)?;
            self.stage = ScratchPadStage::HandOff(isru.stage());
            return Some(actions);
        }
        if self.stage == ScratchPadStage::Stopped {
            return Some(neutral());
        }
        if obs.broken || (!obs.boarded && obs.target_ship.is_none()) {
            self.stage = ScratchPadStage::Stopped;
            return Some(neutral());
        }
        if obs.deck_bolted {
            let isru = IsruRescueLauncher::resume(state)?;
            self.stage = ScratchPadStage::HandOff(isru.stage());
            self.isru = Some(isru);
            return Some(neutral());
        }

        let suit = state.spaceling_snapshot(0)?;
        let body = pilot.body()?;
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose()?;
        let frame = state.planet_motion(0);
        let to_local = |p: Vec2| {
            let d = p - pad_origin;
            Vec2::new(d.dot(pad_right), d.dot(pad_up))
        };
        let here = to_local(suit.motion.position);
        let rel_vel =
            suit.motion.linear_velocity - motion::point_velocity(frame, suit.motion.position);
        let vy = rel_vel.dot(pad_up);
        let half_h = body.spec().half_height();
        let energy = suit.energy;
        let holding = body.grip(&state.world.physics.world);
        let heavy = state.world.terrain.heavy_launch.as_ref()?;
        let left_sill_entity = heavy.sills[0].timber.body.entity;
        let right_sill_entity = heavy.sills[1].timber.body.entity;
        let front_pier = heavy.pier.timber;
        let rear_pier = heavy.rear_pier?.timber;
        let deck = heavy.pad.gantry_deck;
        let on_left_sill = suit
            .support
            .is_some_and(|s| s.collider.entity == left_sill_entity);
        let on_right_sill = suit
            .support
            .is_some_and(|s| s.collider.entity == right_sill_entity);
        let on_deck = suit
            .support
            .is_some_and(|s| s.collider.entity == deck.body.entity);
        let gantry_top = state.heavy_gantry_top();

        self.stage_ticks = self.stage_ticks.saturating_add(1);
        self.grip_cooldown = self.grip_cooldown.saturating_sub(1);
        if self.stage_ticks > STAGE_TICKS_LIMIT {
            self.stage = ScratchPadStage::Stopped;
            return Some(neutral());
        }

        if suit.needs_get_up() {
            return Some(pack_action(
                SurfaceSortieAction {
                    primary_held: self.stage_ticks % 18 < 6,
                    brake_held: holding.is_some() && self.grip_cooldown == 0,
                    ..Default::default()
                },
                false,
            ));
        }

        let release_grip = |me: &mut Self| -> Vec<Action> {
            if me.grip_cooldown == 0 {
                me.grip_cooldown = 12;
                me.carry = None;
                pack_action(
                    SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    },
                    false,
                )
            } else {
                neutral()
            }
        };

        match self.stage {
            ScratchPadStage::AnchorLeftSill => {
                if obs.sills[0].is_some() {
                    self.enter(ScratchPadStage::AnchorRightSill);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let err = LEFT_ANCHOR_X - here.x;
                if on_left_sill && err.abs() <= 0.14 {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                // Hop smoothly over the 20 cm step at the left end of LEFT_SILL.
                let need_hop = !on_left_sill
                    && here.x < LEFT_SILL_EDGE_X + 0.18
                    && here.x > LEFT_SILL_EDGE_X - 0.55;
                let need_lift = need_hop && here.y < SILL_TOP + half_h + 0.35;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.55, 0.55),
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::AnchorRightSill => {
                if obs.sills[1].is_some() {
                    self.enter(ScratchPadStage::PlaceFrontPier);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let err = RIGHT_ANCHOR_X - here.x;
                if on_right_sill && err.abs() <= 0.16 {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                // Walk right along bare LEFT_SILL, hop across the 0.42 m vent
                // step onto RIGHT_SILL, then hop cleanly over the 1.0 m-tall
                // booster/sled parked at x = +1.35 m onto RIGHT_SILL (+2.38 m).
                if here.x < 0.38 {
                    let at_vent_step = !on_right_sill && here.x > -0.42;
                    let step_lift = at_vent_step && here.y < SILL_TOP + half_h + 0.32;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.62,
                            primary_held: self.jump_if(step_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                    ));
                }
                if suit.grounded() && here.x < 0.70 && energy < 0.85 {
                    return Some(neutral());
                }
                let over_booster = here.x > 0.40 && here.x < 2.20;
                let brake = !suit.grounded() && here.x >= 2.15 && vy < -2.2;
                let need_lift = (over_booster && here.y < 1.95 + half_h) || brake;
                let climbing = over_booster && here.y < 1.75 + half_h && here.x < 0.85;
                let walk = if climbing {
                    0.0
                } else {
                    (err * 1.1).clamp(-0.56, 0.56)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::PlaceFrontPier => {
                if obs.piers[0].is_some() {
                    self.enter(ScratchPadStage::PlaceRearPier);
                    return Some(neutral());
                }
                let pier_pose = state.world.physics.world.motion(front_pier.body)?;
                let pier_loc = to_local(pier_pose.position);
                Some(self.place_pier(
                    state,
                    &suit,
                    here,
                    vy,
                    energy,
                    half_h,
                    on_left_sill,
                    holding,
                    front_pier,
                    pier_loc,
                    FRONT_PIER_TARGET_X,
                    ScratchPadStage::BoltFrontPier,
                    owner,
                ))
            }

            ScratchPadStage::BoltFrontPier => {
                if obs.piers[0].is_some() {
                    self.enter(ScratchPadStage::PlaceRearPier);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let pier_pose = state.world.physics.world.motion(front_pier.body)?;
                let pier_loc = to_local(pier_pose.position);
                if !(-0.990..=-0.952).contains(&pier_loc.x)
                    || (pier_loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() > 0.04
                {
                    self.enter(ScratchPadStage::PlaceFrontPier);
                    return Some(neutral());
                }
                let stand_x = pier_loc.x - 0.62;
                let err = stand_x - here.x;
                if on_left_sill && err.abs() <= 0.25 {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.45, 0.45),
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::PlaceRearPier => {
                if obs.piers[1].is_some() {
                    self.enter(ScratchPadStage::LaunchDeck);
                    return Some(neutral());
                }
                let pier_pose = state.world.physics.world.motion(rear_pier.body)?;
                let pier_loc = to_local(pier_pose.position);
                Some(self.place_pier(
                    state,
                    &suit,
                    here,
                    vy,
                    energy,
                    half_h,
                    on_left_sill,
                    holding,
                    rear_pier,
                    pier_loc,
                    REAR_PIER_TARGET_X,
                    ScratchPadStage::BoltRearPier,
                    owner,
                ))
            }

            ScratchPadStage::BoltRearPier => {
                if obs.piers[1].is_some() {
                    self.enter(ScratchPadStage::LaunchDeck);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let pier_pose = state.world.physics.world.motion(rear_pier.body)?;
                let pier_loc = to_local(pier_pose.position);
                if !(-3.11..=-2.56).contains(&pier_loc.x)
                    || (pier_loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() > 0.04
                {
                    self.enter(ScratchPadStage::PlaceRearPier);
                    return Some(neutral());
                }
                let stand_x = pier_loc.x - 0.62;
                let err = stand_x - here.x;
                if on_left_sill && err.abs() <= 0.25 {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.45, 0.45),
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::LaunchDeck => {
                let front_x =
                    to_local(state.world.physics.world.motion(front_pier.body)?.position).x;
                let target_deck_x = front_x - 0.850;
                let deck_pose = state.world.physics.world.motion(deck.body)?;
                let deck_loc = to_local(deck_pose.position);
                let deck_axis = Vec2::from_radians(deck_pose.angle);
                let deck_right_world = deck_pose.position + deck_axis * deck.half.x;
                let deck_right = to_local(deck_right_world);
                let deck_level = Vec2::Y.rotate_radians(deck_pose.angle).dot(pad_up) >= 0.992;
                let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
                let expected_deck_y = SILL_TOP + 2.0 * SCRATCH_PIER_HALF.y + deck_h;
                let deck_seated = ((front_x - 0.860)..=(front_x - 0.842)).contains(&deck_loc.x)
                    && (deck_loc.y - expected_deck_y).abs() <= 0.04
                    && deck_level;

                if deck_seated && holding.is_none() {
                    self.enter(ScratchPadStage::BoltDeck);
                    return Some(neutral());
                }

                let deck_collider = solid(deck);
                if let Some(g) = holding {
                    if g.collider != deck_collider {
                        return Some(release_grip(self));
                    }
                    return Some(self.incremental_launch_deck(
                        &suit,
                        here,
                        vy,
                        energy,
                        half_h,
                        on_left_sill,
                        deck_loc,
                        deck_right,
                        target_deck_x,
                        deck_level,
                        deck_seated,
                        owner,
                    ));
                }

                // Empty-handed approach to the right tip of GANTRY_DECK so we
                // grip its right face facing LEFT (-1.0) and back up rightward
                // to incrementally launch the truss bridge across both piers.
                let approach_x = deck_right.x + 0.44;
                // Hop cleanly over the bolted rear pier at -2.88 m only when
                // the deck's right tip is still left of the rear pier.
                if here.x > -2.45 && approach_x < -2.45 {
                    if suit.grounded() && here.x > -2.55 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let over_pier = here.x > -3.35 && here.x < -0.55;
                    let need_lift = over_pier && here.y < 1.15 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.60,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                    ));
                }
                // Hop over the rear pier if currently just right of it.
                if here.x > -3.35 && approach_x < -3.35 {
                    if suit.grounded() && energy < 0.80 {
                        return Some(neutral());
                    }
                    let need_lift = here.x > -3.30 && here.y < 1.15 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.55,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                    ));
                }
                // If somehow left of the right tip, hop back to its right side.
                if here.x < deck_right.x + 0.10 {
                    let need_lift = here.y < deck_right.y + 0.35 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.45,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                    ));
                }

                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let in_vent = !on_left_sill
                        && !on_right_sill
                        && !on_deck
                        && here.x > -0.30
                        && here.x < 0.30
                        && here.y < SILL_TOP + half_h + 0.25;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.2).clamp(-0.52, 0.52),
                            primary_held: self.jump_if(in_vent, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                    ));
                }
                if pilot.facing > 0.0 {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.14,
                            ..Default::default()
                        },
                        false,
                    ));
                }
                if state.heavy_grip_ready(deck_collider) && self.grip_cooldown == 0 {
                    self.grip_cooldown = 14;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            brake_held: true,
                            ..Default::default()
                        },
                        false,
                    ));
                }
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: -0.22,
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::BoltDeck => {
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let front_x =
                    to_local(state.world.physics.world.motion(front_pier.body)?.position).x;
                let deck_pose = state.world.physics.world.motion(deck.body)?;
                let deck_loc = to_local(deck_pose.position);
                let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
                let expected_deck_y = SILL_TOP + 2.0 * SCRATCH_PIER_HALF.y + deck_h;
                let deck_level = Vec2::Y.rotate_radians(deck_pose.angle).dot(pad_up) >= 0.992;
                if !((front_x - 0.862)..=(front_x - 0.840)).contains(&deck_loc.x)
                    || (deck_loc.y - expected_deck_y).abs() > 0.045
                    || !deck_level
                {
                    self.enter(ScratchPadStage::LaunchDeck);
                    return Some(neutral());
                }
                // Hop cleanly up onto the supported middle span of GANTRY_DECK
                // (between rear_pier and front_pier, never on the cantilevered
                // right overhang) and drop vertically with zero shear impulse.
                if on_deck {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                if suit.grounded() && energy < 0.70 {
                    return Some(neutral());
                }
                let target_x = -1.65;
                let climbing = here.x > -0.25 && here.y < gantry_top + half_h + 0.25;
                let brake = !suit.grounded() && here.x <= -1.25 && vy < -1.8;
                let need_lift = (here.x > -1.25 && here.y < gantry_top + half_h + 0.35) || brake;
                let walk = if climbing || (!suit.grounded() && here.x <= -1.45) {
                    0.0
                } else {
                    ((target_x - here.x) * 0.90).clamp(-0.42, 0.42)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: walk,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                ))
            }

            ScratchPadStage::HandOff(_) | ScratchPadStage::Stopped => Some(neutral()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_pier(
        &mut self,
        state: &SurfaceSortieState,
        suit: &SpacelingSnapshot,
        here: Vec2,
        vy: f32,
        energy: f32,
        half_h: f32,
        on_left_sill: bool,
        holding: Option<engine_rapier::spaceling::grip::GripSnapshot>,
        pier: LooseWood,
        pier_loc: Vec2,
        target_x: f32,
        bolt_stage: ScratchPadStage,
        owner: PlayerId,
    ) -> Vec<Action> {
        let pack_action = |action: SurfaceSortieAction| {
            let mut out = action.with_launch(owner, false, false).to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let pier_collider = solid(pier);
        let (release_tol, slot_x_range) = if bolt_stage == ScratchPadStage::BoltFrontPier {
            (0.008, -0.988..=-0.954)
        } else {
            (0.12, -3.08..=-2.59)
        };
        let on_sill_slot = slot_x_range.contains(&pier_loc.x)
            && (pier_loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() <= 0.038;

        if on_sill_slot && holding.is_none() {
            self.enter(bolt_stage);
            return pack_action(SurfaceSortieAction::default());
        }

        if let Some(g) = holding {
            if g.collider != pier_collider {
                if self.grip_cooldown == 0 {
                    self.grip_cooldown = 12;
                    self.carry = None;
                    return pack_action(SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    });
                }
                return pack_action(SurfaceSortieAction::default());
            }
            // Once both pilot and pier are on LEFT_SILL, slide the 72 kg pier
            // smoothly right to its exact station mark, settle, and release.
            let pier_on_sill =
                pier_loc.x >= LEFT_SILL_EDGE_X + 0.30 && pier_loc.y >= SILL_TOP + 0.16;
            if on_left_sill && pier_on_sill && here.x >= LEFT_SILL_EDGE_X + 0.12 {
                self.carry = None;
                let err = target_x - pier_loc.x;
                if err.abs() > release_tol {
                    self.settle_ticks = 0;
                    let mag: f32 = if err.abs() > 0.18 {
                        0.48
                    } else if err.abs() > 0.05 {
                        0.36
                    } else {
                        0.30
                    };
                    return pack_action(SurfaceSortieAction {
                        horizontal: mag.copysign(err),
                        ..Default::default()
                    });
                }
                if suit.relative_speed.abs() <= 0.16 {
                    self.settle_ticks = self.settle_ticks.saturating_add(1);
                } else {
                    self.settle_ticks = 0;
                }
                if self.settle_ticks >= 6 && self.grip_cooldown == 0 {
                    self.grip_cooldown = 14;
                    self.settle_ticks = 0;
                    return pack_action(SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    });
                }
                return pack_action(SurfaceSortieAction::default());
            }

            // Still on bare rock left of LEFT_SILL: lift cleanly over the 20 cm
            // sill step onto LEFT_SILL using canonical Carry::over_ledge.
            let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose().expect("pad pose");
            let frame = state.planet_motion(0);
            let target_pilot_x = -3.72;
            let target_y = if here.x < LEFT_SILL_EDGE_X + 0.12 {
                SILL_TOP + half_h + 0.58
            } else {
                SILL_TOP + half_h
            };
            let goal_pos = pad_origin + pad_right * target_pilot_x + pad_up * target_y;
            let goal_vel = motion::point_velocity(frame, goal_pos);
            let approach_side = (LEFT_SILL_EDGE_X - 0.55 - target_pilot_x).min(-0.8);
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
            if suit.grounded() && !on_left_sill && carry.launched() && self.stage_ticks % 45 == 0 {
                self.carry = None;
            }
            return pack_action(SurfaceSortieAction {
                horizontal: ctrl.walk,
                primary_held: ctrl.jump_held,
                ..Default::default()
            });
        }

        // Empty-handed approach to the left side of the target pier.
        // First hop left over the booster if starting from RIGHT_SILL, and
        // hop across the 0.42 m vent step if standing in the vent gap.
        if here.x > -0.25 {
            if suit.grounded() && here.x > 2.05 && energy < 0.85 {
                return pack_action(SurfaceSortieAction::default());
            }
            let over_booster = here.x > 0.40 && here.x < 2.25;
            let in_vent = !on_left_sill && here.x <= 0.45 && here.y < SILL_TOP + half_h + 0.30;
            let brake = !suit.grounded() && here.x <= 0.35 && vy < -2.2;
            let need_lift = (over_booster && here.y < 1.95 + half_h) || in_vent || brake;
            let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
            return pack_action(SurfaceSortieAction {
                horizontal: if climbing { 0.0 } else { -0.56 },
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }

        let approach_x = pier_loc.x - 0.58;
        // Hop cleanly over the pier itself when approaching from its right side.
        if here.x > pier_loc.x - 0.18 && here.x < pier_loc.x + 1.15 {
            if suit.grounded() && energy < 0.70 {
                return pack_action(SurfaceSortieAction::default());
            }
            let need_lift = here.y < pier_loc.y + 0.52 + half_h;
            return pack_action(SurfaceSortieAction {
                horizontal: -0.48,
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }
        // Walk along LEFT_SILL or bare rock, hopping cleanly up the 20 cm
        // step onto LEFT_SILL if approaching rightward from bare rock.
        let err = approach_x - here.x;
        if err.abs() > 0.14 {
            let step_onto_sill = err > 0.0
                && !on_left_sill
                && here.x > LEFT_SILL_EDGE_X - 0.55
                && here.x < LEFT_SILL_EDGE_X + 0.15
                && here.y < SILL_TOP + half_h + 0.25;
            return pack_action(SurfaceSortieAction {
                horizontal: (err * 2.2).clamp(-0.56, 0.56),
                primary_held: self.jump_if(step_onto_sill, suit.grounded()),
                ..Default::default()
            });
        }
        let facing = state.pilots[0].facing;
        if facing < 0.0 {
            return pack_action(SurfaceSortieAction {
                horizontal: 0.14,
                ..Default::default()
            });
        }
        if state.heavy_grip_ready(pier_collider) && self.grip_cooldown == 0 {
            self.grip_cooldown = 14;
            self.carry = None;
            return pack_action(SurfaceSortieAction {
                brake_held: true,
                ..Default::default()
            });
        }
        pack_action(SurfaceSortieAction {
            horizontal: 0.22,
            ..Default::default()
        })
    }

    /// Incrementally launch the 72 kg, 3.10 m truss bridge rightward across
    /// both bolted piers while holding its right tip (facing LEFT, walking /
    /// hopping RIGHTWARD):
    /// 1. Drag across rock & step onto `LEFT_SILL` up to the rear pier.
    /// 2. Short jetpack hop over rear pier (`-2.88 m`), landing the right end
    ///    of the truss deck onto the rear pier top (`y = 0.76 m`) and walking
    ///    across the center bay (`-2.2 m` -> `-1.5 m`).
    /// 3. Short jetpack hop over front pier (`-0.964 m`) onto intact rock /
    ///    `RIGHT_SILL` (`+0.15 m`), sliding the truss deck flat across both
    ///    piers until centered at `x = -1.834 m`, then settling & releasing.
    #[allow(clippy::too_many_arguments)]
    fn incremental_launch_deck(
        &mut self,
        suit: &SpacelingSnapshot,
        here: Vec2,
        vy: f32,
        energy: f32,
        half_h: f32,
        on_left_sill: bool,
        deck_loc: Vec2,
        deck_right: Vec2,
        target_deck_x: f32,
        deck_level: bool,
        deck_seated: bool,
        owner: PlayerId,
    ) -> Vec<Action> {
        let pack_action = |action: SurfaceSortieAction| {
            let mut out = action.with_launch(owner, false, false).to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };

        // Final fine-positioning once the pilot has crossed the front pier onto
        // intact rock (`here.x > -0.45`) with the deck resting across both piers.
        if here.x > -0.45 && suit.grounded() {
            let err = target_deck_x - deck_loc.x;
            if deck_seated && err.abs() <= 0.007 {
                self.settle_ticks = self.settle_ticks.saturating_add(1);
                if self.settle_ticks >= 6 && self.grip_cooldown == 0 {
                    self.grip_cooldown = 14;
                    self.settle_ticks = 0;
                    return pack_action(SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    });
                }
                return pack_action(SurfaceSortieAction::default());
            }
            self.settle_ticks = 0;
            // Only lift when tilted (to un-lever the deck) or stepping up out
            // of the vent onto RIGHT_SILL; when already level on both piers,
            // slide smoothly grounded without losing grip.
            let need_lift = (!deck_level && err < -0.04 && here.y < 0.85 + half_h)
                || (err > 0.02 && here.x < 0.24 && here.y < SILL_TOP + half_h + 0.15);
            let mag: f32 = if err.abs() > 0.06 { 0.34 } else { 0.26 };
            let walk = if need_lift && err > 0.02 {
                0.42
            } else {
                mag.copysign(err)
            };
            return pack_action(SurfaceSortieAction {
                horizontal: walk,
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }

        // Phase 1: drag rightward across bare rock and step onto LEFT_SILL up
        // to the rear pier's left side (`here.x < -3.45`).
        if here.x < -3.50 {
            let at_sill_lip = !on_left_sill
                && here.x > LEFT_SILL_EDGE_X - 0.55
                && here.x < LEFT_SILL_EDGE_X + 0.25;
            let need_lift = at_sill_lip && here.y < SILL_TOP + half_h + 0.35;
            return pack_action(SurfaceSortieAction {
                horizontal: 0.58,
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }

        // Phase 2: hop UP and RIGHT over the rear pier (`-2.88 m`, top 0.76 m)
        // carrying the truss deck's right tip onto the rear pier, landing in
        // the clear center bay (`here.x in [-2.35, -1.55]`).
        if here.x < -2.30 {
            if suit.grounded() && here.x < -3.20 && energy < 0.88 {
                return pack_action(SurfaceSortieAction::default());
            }
            let lift_clear = here.y < 1.38 + half_h && here.x < -2.55;
            let climbing = here.x < -3.10 && here.y < 1.15 + half_h;
            let brake = !suit.grounded() && here.x >= -2.55 && vy < -2.0;
            let walk = if climbing { 0.08 } else { 0.46 };
            return pack_action(SurfaceSortieAction {
                horizontal: walk,
                primary_held: self.jump_if(lift_clear || brake, suit.grounded()),
                ..Default::default()
            });
        }

        // Phase 2b: walk smoothly right across the open bay between both piers,
        // sliding the truss deck across the rear pier top until right beside
        // the front pier (`here.x ~ -1.52`).
        if here.x < -1.56 && suit.grounded() {
            return pack_action(SurfaceSortieAction {
                horizontal: 0.62,
                ..Default::default()
            });
        }

        // Phase 3: hop UP and RIGHT over the front pier (`-0.964 m`, top 0.76 m)
        // to `x = +0.10 m` so the truss deck's right tip (`x - 0.40 = -0.30 m`)
        // lands squarely on `SCRATCH_DECK_X = -1.834 m` without overshooting.
        if suit.grounded() && here.x < -1.30 && energy < 0.88 {
            return pack_action(SurfaceSortieAction::default());
        }
        let target_land_x = target_deck_x + 1.55 + 0.40;
        let lift_clear = here.x < -0.58 && (here.y < 1.32 + half_h || deck_right.y < 0.86);
        let climbing = here.x < -1.25 && here.y < 1.12 + half_h;
        let brake = !suit.grounded() && here.x >= -0.55 && vy < -2.0;
        let walk = if climbing {
            0.08
        } else if deck_loc.x >= target_deck_x - 0.02 {
            ((target_deck_x - deck_loc.x) * 1.8).clamp(-0.30, 0.08)
        } else {
            ((target_land_x - here.x) * 1.1).clamp(-0.35, 0.46)
        };
        pack_action(SurfaceSortieAction {
            horizontal: walk,
            primary_held: self.jump_if(lift_clear || brake, suit.grounded()),
            ..Default::default()
        })
    }
}
