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

/// Horizontal upwind offset applied to the windy `LaunchDeck` seating target in
/// pad-local coordinates (`+pad_right`). Positive atmosphere wind circulates
/// counter-clockwise (`-pad_right`, see `atmosphere.rs::wind_at`), so `+6 mm`
/// for `wind > 0` and `-6 mm` for `wind < 0` keeps the deck centered inside the
/// physical `[-0.880, -0.838]` bolt window.
pub(crate) fn launch_deck_upwind_bias(wind: i8) -> f32 {
    if wind > 0 {
        0.006
    } else if wind < 0 {
        -0.006
    } else {
        0.0
    }
}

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
    player: usize,
    stage: ScratchPadStage,
    isru: Option<IsruRescueLauncher>,
    carry: Option<Carry>,
    stage_ticks: u32,
    settle_ticks: u16,
    deck_stall_ticks: u16,
    grip_cooldown: u8,
    pier_retries: u8,
    prev_jump: bool,
}

impl ScratchPadLauncher {
    pub fn stage(&self) -> ScratchPadStage {
        self.stage
    }

    pub(super) fn start_at_for(player: usize, stage: ScratchPadStage) -> Self {
        Self {
            player,
            stage,
            isru: None,
            carry: None,
            stage_ticks: 0,
            settle_ticks: 0,
            deck_stall_ticks: 0,
            grip_cooldown: 0,
            pier_retries: 0,
            prev_jump: false,
        }
    }

    pub(crate) fn resume_for(state: &SurfaceSortieState, player: usize) -> Option<Self> {
        let obs = state.heavy_launch(player)?;
        if !obs.scratch_pad {
            return None;
        }
        let mut me = Self {
            player,
            stage: ScratchPadStage::Stopped,
            isru: None,
            carry: None,
            stage_ticks: 0,
            settle_ticks: 0,
            deck_stall_ticks: 0,
            grip_cooldown: 0,
            pier_retries: 0,
            prev_jump: false,
        };
        if obs.broken || (!obs.boarded && obs.target_ship.is_none() && !obs.scratch_ship) {
            return Some(me);
        }
        if obs.boarded || obs.airborne || obs.deck_bolted {
            let isru = IsruRescueLauncher::resume_for(state, player)?;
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
        self.deck_stall_ticks = 0;
        self.prev_jump = false;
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
        let pack_action = |action: SurfaceSortieAction, tool: bool| {
            let mut out = action.with_launch(owner, tool, false).to_vec();
            out.push(SurfaceMiningAction::default().encode(owner));
            out
        };
        let neutral = || pack_action(SurfaceSortieAction::default(), false);
        let obs = state.heavy_launch(player)?;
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
        if obs.broken || (!obs.boarded && obs.target_ship.is_none() && !obs.scratch_ship) {
            self.stage = ScratchPadStage::Stopped;
            return Some(neutral());
        }
        if obs.deck_bolted {
            let isru = IsruRescueLauncher::resume_for(state, player)?;
            self.stage = ScratchPadStage::HandOff(isru.stage());
            self.isru = Some(isru);
            return Some(neutral());
        }

        let heavy = state.world.terrain.heavy_launch(player)?;
        let suit = state.spaceling_snapshot(player)?;
        let body = pilot.body()?;
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
        let frame = state.planet_frame(heavy.planet);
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
                    // When a mid-build orbital raid unbolts `RIGHT_SILL` while
                    // the engineer is out in the quarry or left of an already-
                    // built gantry, climb cleanly over terrain cliffs, the
                    // turret, the foundry notch, and any standing piers/deck on
                    // the way back to `RIGHT_SILL`.
                    let raid_return = state.combat_enabled() && state.has_foundry_for(self.player);
                    let left_of_sill =
                        raid_return && !on_left_sill && !on_right_sill && here.x < -4.15;
                    let turret_ahead = raid_return
                        && obs.turret.is_some_and(|t| {
                            let t_loc = to_local(t.position);
                            here.x > t_loc.x - 1.65
                                && here.x < t_loc.x + 0.85
                                && here.y < t_loc.y + 1.05 + half_h
                        });
                    let climb_quarry =
                        left_of_sill && (here.y < SILL_TOP + half_h + 0.32 || turret_ahead);
                    let has_gantry = raid_return
                        && (obs.deck_bolted || obs.piers[0].is_some() || obs.piers[1].is_some());
                    let over_gantry = has_gantry
                        && here.x > -3.65
                        && here.x < -0.25
                        && here.y
                            < if obs.deck_bolted {
                                gantry_top + half_h + 0.30
                            } else {
                                1.15 + half_h
                            };
                    let climbing_gantry =
                        over_gantry && here.x < -3.05 && here.y < gantry_top + half_h + 0.10;
                    let stuck_hop = raid_return
                        && suit.grounded()
                        && suit.relative_speed.abs() < 0.12
                        && self.stage_ticks > 180
                        && energy >= 0.45;
                    if (climb_quarry || over_gantry) && suit.grounded() && energy < 0.70 {
                        return Some(neutral());
                    }
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_gantry { 0.0 } else { 0.62 },
                            primary_held: self.jump_if(
                                step_lift || climb_quarry || over_gantry || stuck_hop,
                                suit.grounded(),
                            ),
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
                let target_x = if state.has_foundry_for(self.player) {
                    -0.970
                } else {
                    FRONT_PIER_TARGET_X
                };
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
                    target_x,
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
                let windy = state.combat_enabled()
                    && state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                let front_x_max =
                    if state.has_foundry_for(self.player) && (windy || self.pier_retries >= 2) {
                        -0.950
                    } else {
                        -0.952
                    };
                if !(-0.990..=front_x_max).contains(&pier_loc.x)
                    || (pier_loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() > 0.04
                {
                    self.pier_retries = self.pier_retries.saturating_add(1);
                    self.enter(ScratchPadStage::PlaceFrontPier);
                    return Some(neutral());
                }
                let stand_x = if state.has_foundry_for(self.player) && here.x > pier_loc.x {
                    (pier_loc.x + 0.54).min(-0.34)
                } else {
                    pier_loc.x - 0.62
                };
                let err = stand_x - here.x;
                if on_left_sill && err.abs() <= 0.25 {
                    if suit.relative_speed.abs() > 0.14 {
                        let windy = state.combat_enabled()
                            && state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                        if windy {
                            return Some(pack_action(
                                SurfaceSortieAction {
                                    horizontal: (-suit.relative_speed * 1.4).clamp(-0.22, 0.22),
                                    ..Default::default()
                                },
                                false,
                            ));
                        }
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                let step_up = state.has_foundry_for(self.player)
                    && !on_left_sill
                    && here.x > -0.28
                    && here.y < SILL_TOP + half_h + 0.18;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.45, 0.45),
                        primary_held: self.jump_if(step_up, suit.grounded()),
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
                let stand_x = if state.has_foundry_for(self.player) && here.x > pier_loc.x {
                    pier_loc.x + 0.58
                } else {
                    pier_loc.x - 0.62
                };
                let err = stand_x - here.x;
                if on_left_sill && err.abs() <= 0.25 {
                    if suit.relative_speed.abs() > 0.14 {
                        let windy = state.combat_enabled()
                            && state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                        if windy {
                            return Some(pack_action(
                                SurfaceSortieAction {
                                    horizontal: (-suit.relative_speed * 1.4).clamp(-0.22, 0.22),
                                    ..Default::default()
                                },
                                false,
                            ));
                        }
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
                let wind = state.planet_winds().get(heavy.planet).copied().unwrap_or(0);
                let target_deck_x = if state.has_foundry_for(self.player) {
                    if state.combat_enabled() && wind != 0 {
                        front_x - 0.859 + launch_deck_upwind_bias(wind)
                    } else {
                        front_x - 0.869
                    }
                } else {
                    front_x - 0.850
                };
                let deck_pose = state.world.physics.world.motion(deck.body)?;
                let deck_loc = to_local(deck_pose.position);
                let deck_axis = Vec2::from_radians(deck_pose.angle);
                let deck_right_world = deck_pose.position + deck_axis * deck.half.x;
                let deck_right = to_local(deck_right_world);
                let deck_level = Vec2::Y.rotate_radians(deck_pose.angle).dot(pad_up) >= 0.992;
                let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
                let expected_deck_y = SILL_TOP + 2.0 * SCRATCH_PIER_HALF.y + deck_h;
                let deck_seated_min = if state.has_foundry_for(self.player) {
                    front_x - 0.878
                } else {
                    front_x - 0.860
                };
                let deck_seated = (deck_seated_min..=(front_x - 0.842)).contains(&deck_loc.x)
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
                    // The rear pier can be bolted left of its nominal mark.
                    // Keep the loaded pilot 1.5 cm clear of its near face.
                    let rear_x =
                        to_local(state.world.physics.world.motion(rear_pier.body)?.position).x;
                    let contact_x = rear_x - rear_pier.half.x - body.spec().radius;
                    let takeoff_x = (-3.50_f32).min(contact_x - 0.015);
                    return Some(self.incremental_launch_deck(
                        state.has_foundry_for(self.player),
                        &suit,
                        here,
                        vy,
                        energy,
                        half_h,
                        on_left_sill,
                        takeoff_x,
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
                if state.heavy_grip_ready_for(self.player, deck_collider) && self.grip_cooldown == 0
                {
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
                let windy = state.combat_enabled()
                    && state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
                let deck_x_min = if state.has_foundry_for(self.player) {
                    if windy {
                        front_x - 0.880
                    } else {
                        front_x - 0.878
                    }
                } else {
                    front_x - 0.862
                };
                let deck_x_max = if windy && state.has_foundry_for(self.player) {
                    front_x - 0.838
                } else {
                    front_x - 0.840
                };
                if !(deck_x_min..=deck_x_max).contains(&deck_loc.x)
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
                        if windy {
                            return Some(pack_action(
                                SurfaceSortieAction {
                                    horizontal: (-suit.relative_speed * 1.4).clamp(-0.22, 0.22),
                                    ..Default::default()
                                },
                                false,
                            ));
                        }
                        return Some(neutral());
                    }
                    return Some(pack_action(SurfaceSortieAction::default(), true));
                }
                if suit.grounded() && energy < 0.70 {
                    return Some(neutral());
                }
                let target_x = -1.65;
                let climbing = here.x > -0.25 && here.y < gantry_top + half_h + 0.25;
                let brake = !suit.grounded()
                    && here.x <= -1.25
                    && vy < -1.8
                    && (!windy || here.y < gantry_top + half_h + 1.05);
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
        let flat_y = SILL_TOP + SCRATCH_PIER_HALF.y;
        // Engage pier velocity damping on windy planets or after repeated
        // `BoltFrontPier` bounce-backs (`pier_retries >= 2`), basing coasting
        // and settling strictly on measured pier velocity relative to
        // `LEFT_SILL` rather than pilot speed so a stationary heavy pier never
        // stalls while sliding piers settle cleanly inside the bolt window.
        let windy_pier = state
            .world
            .terrain
            .heavy_launch(self.player)
            .is_some_and(|h| state.planet_winds().get(h.planet).copied().unwrap_or(0) != 0);
        let retry_pier_damp = state.combat_enabled()
            && state.has_foundry_for(self.player)
            && bolt_stage == ScratchPadStage::BoltFrontPier
            && (windy_pier || self.pier_retries >= 2);
        let pier_rel_motion = if retry_pier_damp
            && let Some(heavy) = state.world.terrain.heavy_launch(self.player)
            && let Some(sill_pose) = state.world.physics.world.motion(heavy.sills[0].timber.body)
            && let Some(pose) = state.world.physics.world.motion(pier.body)
            && let Some(sill_vel) = state
                .world
                .physics
                .world
                .velocity_at_point(heavy.sills[0].timber.body, pose.position)
            && let Some(pier_vel) = state
                .world
                .physics
                .world
                .velocity_at_point(pier.body, pose.position)
        {
            Some((
                pier_vel - sill_vel,
                (pose.angular_velocity - sill_pose.angular_velocity).abs(),
            ))
        } else {
            None
        };
        let pier_slot_calm = !retry_pier_damp
            || pier_rel_motion.is_none_or(|(v, w)| v.length() <= 0.18 && w <= 0.24);
        let on_sill_slot = slot_x_range.contains(&pier_loc.x)
            && (pier_loc.y - flat_y).abs() <= 0.038
            && pier_slot_calm;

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
                // When towing the front pier from the right (`facing < 0.0`),
                // release once it is well onto flat `LEFT_SILL` (`x >= -1.65`)
                // so the pilot switches to its left face and pushes cleanly to
                // `-0.970 m` without stepping off `LEFT_SILL` into the vent.
                if state.has_foundry_for(self.player)
                    && bolt_stage == ScratchPadStage::BoltFrontPier
                    && state.pilots[self.player].facing < 0.0
                    && pier_loc.x >= -1.65
                {
                    if self.grip_cooldown == 0 {
                        self.grip_cooldown = 14;
                        self.settle_ticks = 0;
                        return pack_action(SurfaceSortieAction {
                            brake_held: true,
                            ..Default::default()
                        });
                    }
                    return pack_action(SurfaceSortieAction::default());
                }
                // A 0.57 m square pier pushed from its left face tilts slightly
                // onto its bottom-right corner (`Δy > 0`, shifting its center
                // ~1.2 * Δy rightward) and rocks back leftward by the same
                // amount on release. Compensate so the flat settled center lands
                // dead-center in the `[-0.990, -0.952]` bolt window.
                let settled_x = if state.has_foundry_for(self.player)
                    && bolt_stage == ScratchPadStage::BoltFrontPier
                {
                    // On windy planets or retries, check the signed lean of
                    // whichever square face currently points closest to
                    // `pad_up`: CW lean (`tilt_right > 0`) rocks back leftward
                    // on release, while CCW lean (`tilt_right < 0`, e.g.
                    // pulling left or wind torque) rocks back rightward.
                    let tilt_sign = if retry_pier_damp {
                        state
                            .world
                            .physics
                            .world
                            .motion(pier.body)
                            .zip(state.heavy_pad_pose_for(self.player))
                            .map_or(1.0_f32, |(pose, (_, pad_up, pad_right))| {
                                let p_up = Vec2::Y.rotate_radians(pose.angle);
                                let p_right = Vec2::new(p_up.y, -p_up.x);
                                let top_face = [p_up, -p_up, p_right, -p_right]
                                    .into_iter()
                                    .max_by(|a, b| a.dot(pad_up).total_cmp(&b.dot(pad_up)))
                                    .unwrap_or(p_up);
                                let tilt_right = top_face.dot(pad_right);
                                if tilt_right.abs() < 0.015 {
                                    0.0
                                } else {
                                    tilt_right.signum()
                                }
                            })
                    } else {
                        1.0
                    };
                    pier_loc.x
                        - tilt_sign * ((pier_loc.y - flat_y - 0.010).max(0.0) * 1.1).min(0.015)
                } else {
                    pier_loc.x
                };
                let err = target_x - settled_x;
                let tilt_drop_y = if retry_pier_damp { 0.032 } else { 0.072 };
                if state.has_foundry_for(self.player)
                    && (retry_pier_damp || self.stage_ticks > 750)
                    && err.abs() <= 0.14
                    && pier_loc.y > flat_y + tilt_drop_y
                    && self.grip_cooldown == 0
                {
                    // Pier tilted up on a sharp corner and wedged against
                    // LEFT_SILL friction: drop briefly so gravity seats it flat.
                    self.grip_cooldown = 18;
                    self.settle_ticks = 0;
                    return pack_action(SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    });
                }
                let in_bolt_window = state.has_foundry_for(self.player)
                    && bolt_stage == ScratchPadStage::BoltFrontPier
                    && self.stage_ticks > 600
                    && (-0.980..=-0.962).contains(&settled_x);
                if err.abs() > release_tol && !in_bolt_window {
                    self.settle_ticks = 0;
                    if retry_pier_damp
                        && err.abs() < 0.08
                        && let Some((rel_vel, _)) = pier_rel_motion
                        && let Some((_, _, pad_right)) = state.heavy_pad_pose_for(self.player)
                    {
                        let pier_vx = rel_vel.dot(pad_right);
                        let coast_speed = if err.abs() < 0.03 { 0.08 } else { 0.20 };
                        if pier_vx * err.signum() > coast_speed {
                            return pack_action(SurfaceSortieAction::default());
                        }
                    }
                    let stuck = suit.relative_speed.abs() < 0.06;
                    let mag: f32 = if state.has_foundry_for(self.player) {
                        if err.abs() > 0.18 || (stuck && self.stage_ticks > 700) {
                            0.48
                        } else if err.abs() > 0.05 || (stuck && self.stage_ticks > 400) {
                            0.38
                        } else if err.abs() > 0.025 {
                            0.30
                        } else {
                            0.22
                        }
                    } else if err.abs() > 0.18 {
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
                let pier_calm =
                    pier_rel_motion.is_none_or(|(v, w)| v.length() <= 0.18 && w <= 0.24);
                if suit.relative_speed.abs() <= 0.16 && pier_calm {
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

            // Still on bare rock or FOUNDRY left of LEFT_SILL: lift cleanly
            // onto LEFT_SILL using canonical Carry::over_ledge (two-hop via
            // FOUNDRY if a pier ever slipped deep into the quarry).
            let heavy = state
                .world
                .terrain
                .heavy_launch(self.player)
                .expect("heavy site");
            let (pad_origin, pad_up, pad_right) =
                state.heavy_pad_pose_for(self.player).expect("pad pose");
            let frame = state.planet_frame(heavy.planet);
            let deep_quarry = heavy.foundry.is_some() && here.x < -6.70;
            let on_foundry_level =
                heavy.foundry.is_some() && here.x >= -6.35 && here.y >= SILL_TOP + half_h - 0.15;
            let (target_pilot_x, target_y, approach_side) = if deep_quarry {
                let suit_right = Vec2::new(suit.up.y, -suit.up.x);
                let tx = (here.x + 1.50).min(-5.50);
                let base_y = if tx > -6.35 {
                    SILL_TOP + half_h
                } else {
                    -(tx * tx) / (2.0 * heavy.surface_radius) + half_h
                };
                let ty = if here.x < -6.25 {
                    base_y + 0.85
                } else {
                    base_y
                };
                let climb_goal = pad_origin + pad_right * tx + pad_up * ty;
                let side = -((climb_goal - suit.motion.position).dot(suit_right)).max(0.85);
                (tx, ty, Some(side))
            } else if on_foundry_level {
                // FOUNDRY and LEFT_SILL share the exact same deck height
                // (`SILL_TOP = 0.20 m`); towing the 72 kg pier behind a
                // left-facing hand lands pilot at `-3.25 m` with pier cleanly
                // on `LEFT_SILL` at `-3.80 m` in one effortless arc.
                let tx = if state.pilots[self.player].facing < 0.0 {
                    -3.25
                } else {
                    -3.65
                };
                (tx, SILL_TOP + half_h, None)
            } else {
                let tx = -3.72;
                let ty = if here.x < LEFT_SILL_EDGE_X + 0.12 {
                    SILL_TOP + half_h + 0.58
                } else {
                    SILL_TOP + half_h
                };
                (tx, ty, Some((LEFT_SILL_EDGE_X - 0.55 - tx).min(-0.8)))
            };
            let goal_pos = pad_origin + pad_right * target_pilot_x + pad_up * target_y;
            let goal_vel = motion::point_velocity(frame, goal_pos);
            let carry = self.carry.get_or_insert_with(|| match approach_side {
                Some(side) => Carry::over_ledge(side),
                None => Carry::default(),
            });
            let Some(pack) = state.pilots[self.player]
                .body()
                .and_then(SpacelingAssembly::jetpack)
            else {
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
            let suit_right = Vec2::new(suit.up.y, -suit.up.x);
            let frame_walk = if state.combat_enabled() {
                (goal_vel - pack.reference_velocity).dot(suit_right)
                    / engine_rapier::spaceling::jetpack::AIR_SPEED
            } else {
                0.0
            };
            let launched = carry.launched();
            let facing = state.pilots[self.player].facing;
            let windy = state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
            let strong_brace = state.combat_enabled() && (windy || heavy.surface_radius < 45.0);
            let walk = if heavy.foundry.is_some()
                && !launched
                && !on_left_sill
                && suit.grounded()
                && self.stage_ticks > 200
                && suit.relative_speed.abs() > 0.24
            {
                if strong_brace {
                    (-suit.relative_speed * 1.2).clamp(-0.60, 0.60)
                } else {
                    (-suit.relative_speed * 0.9).clamp(-0.30, 0.30)
                }
            } else if heavy.foundry.is_some()
                && launched
                && !suit.grounded()
                && facing > 0.0
                && ctrl.walk > frame_walk
            {
                ctrl.walk.min((frame_walk + 0.15).clamp(-1.0, 1.0))
            } else {
                ctrl.walk
            };
            if heavy.foundry.is_some()
                && !launched
                && !on_left_sill
                && suit.grounded()
                && suit.energy >= 0.99
                && suit.relative_speed.abs() > 0.25
                && self.stage_ticks >= 450
                && self.stage_ticks % 120 == 0
                && self.grip_cooldown == 0
            {
                self.grip_cooldown = 16;
                self.carry = None;
                return pack_action(SurfaceSortieAction {
                    brake_held: true,
                    ..Default::default()
                });
            }
            // If the spaceling slipped down into the 34 cm notch between
            // FOUNDRY (`-4.65 m`) and LEFT_SILL (`-4.31 m`) while holding a
            // pier and wedged off its feet (`!suit.grounded()`, >4 cm below
            // deck level), `Carry` cannot satisfy its grounded takeoff gate.
            // Release the pier so the empty-handed notch escape pops up clean.
            if state.combat_enabled()
                && heavy.foundry.is_some()
                && !launched
                && !on_left_sill
                && !suit.grounded()
                && (-4.64..=-4.32).contains(&here.x)
                && here.y < SILL_TOP + half_h - 0.04
                && self.stage_ticks >= 400
                && self.grip_cooldown == 0
            {
                self.grip_cooldown = 16;
                self.carry = None;
                return pack_action(SurfaceSortieAction {
                    brake_held: true,
                    ..Default::default()
                });
            }
            if suit.grounded() && !on_left_sill && launched && self.stage_ticks % 45 == 0 {
                self.carry = None;
            }
            return pack_action(SurfaceSortieAction {
                horizontal: walk,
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

        // In foundry mode approach cast piers from their RIGHT side (`facing =
        // -1.0`) so we step directly from LEFT_SILL onto FOUNDRY without ever
        // jumping over a pier near the quarry cliff, and tow the 72 kg pier
        // cleanly behind our hand during Carry onto LEFT_SILL (no Case-B snap).
        let tow_from_right = state.has_foundry_for(self.player)
            && pier_loc.x
                < if bolt_stage == ScratchPadStage::BoltFrontPier {
                    -1.75
                } else {
                    -1.35
                };
        let mut approach_x = if tow_from_right {
            pier_loc.x + 0.58
        } else {
            pier_loc.x - 0.58
        };
        // Never pick an approach point inside the 34 cm gap between FOUNDRY
        // (`-4.65 m`) and LEFT_SILL (`-4.31 m`); stand on LEFT_SILL's deck edge
        // (`-4.18 m`) where grip reach (`0.76 m`) reaches cleanly across the gap.
        if state.has_foundry_for(self.player) && (-4.66..=-4.24).contains(&approach_x) {
            approach_x = -4.18;
        }
        let grounded_beside = suit.grounded()
            && here.y < pier_loc.y + half_h - 0.05
            && suit.support.is_none_or(|s| s.collider != pier_collider);
        if tow_from_right {
            // Hop cleanly over the pier if we ever ended up on its left side.
            let right_m = if grounded_beside { 0.24 } else { 0.48 };
            if here.x < pier_loc.x + right_m && here.x > pier_loc.x - 1.65 {
                if suit.grounded() && energy < 0.70 {
                    return pack_action(SurfaceSortieAction::default());
                }
                let climbing = here.x < pier_loc.x - 0.35 && here.y < pier_loc.y + 0.68 + half_h;
                let need_lift = here.y < pier_loc.y + 0.85 + half_h;
                return pack_action(SurfaceSortieAction {
                    horizontal: if climbing { 0.0 } else { 0.45 },
                    primary_held: self.jump_if(need_lift, suit.grounded()),
                    ..Default::default()
                });
            }
        } else {
            // Hop cleanly over the pier itself when approaching from its right side.
            let (hop_left_margin, hop_right_margin) = if state.has_foundry_for(self.player) {
                (if grounded_beside { 0.24 } else { 0.48 }, 1.65)
            } else {
                (0.18, 1.15)
            };
            if here.x > pier_loc.x - hop_left_margin && here.x < pier_loc.x + hop_right_margin {
                if suit.grounded() && energy < 0.70 {
                    return pack_action(SurfaceSortieAction::default());
                }
                if state.has_foundry_for(self.player) {
                    let climbing =
                        here.x > pier_loc.x + 0.35 && here.y < pier_loc.y + 0.68 + half_h;
                    let need_lift = here.y < pier_loc.y + 0.85 + half_h;
                    return pack_action(SurfaceSortieAction {
                        horizontal: if climbing { 0.0 } else { -0.45 },
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    });
                }
                let need_lift = here.y < pier_loc.y + 0.52 + half_h;
                return pack_action(SurfaceSortieAction {
                    horizontal: -0.48,
                    primary_held: self.jump_if(need_lift, suit.grounded()),
                    ..Default::default()
                });
            }
        }
        // Walk along LEFT_SILL or bare rock, hopping cleanly up the 20 cm
        // step onto LEFT_SILL if approaching rightward from bare rock (or across
        // the 34 cm foundry/sill gap in foundry mode).
        let err = approach_x - here.x;
        let wedged_in_notch = state.combat_enabled()
            && state.has_foundry_for(self.player)
            && !suit.grounded()
            && (-4.64..=-4.32).contains(&here.x)
            && here.y < SILL_TOP + half_h - 0.04;
        if err.abs() > 0.14 || wedged_in_notch {
            let step_onto_sill = err > 0.0
                && !on_left_sill
                && here.x > LEFT_SILL_EDGE_X - 0.55
                && here.x < LEFT_SILL_EDGE_X + 0.15
                && here.y < SILL_TOP + half_h + 0.25;
            let foundry_gap = state.has_foundry_for(self.player)
                && here.x > -4.85
                && here.x < -4.15
                && here.y < SILL_TOP + half_h + 0.28;
            let in_foundry_notch = state.has_foundry_for(self.player)
                && here.x > -4.68
                && here.x < -4.28
                && here.y < SILL_TOP + half_h + 0.14;
            let climb_pit = state.has_foundry_for(self.player)
                && err > 0.0
                && here.x > -8.50
                && here.x < -6.30
                && here.y < SILL_TOP + half_h + 0.12;
            let wall_blocked = state.combat_enabled()
                && state.has_foundry_for(self.player)
                && !on_left_sill
                && here.x < -4.85
                && suit.grounded()
                && err.abs() > 0.35
                && suit.relative_speed.abs() < 0.14
                && self.stage_ticks > 300;
            let climbing_wall = climb_pit && here.x > -6.75 && here.y < -0.05 + half_h;
            return pack_action(SurfaceSortieAction {
                horizontal: if climbing_wall || in_foundry_notch {
                    0.0
                } else {
                    (err * 2.2).clamp(-0.56, 0.56)
                },
                primary_held: self.jump_if(
                    step_onto_sill || foundry_gap || climb_pit || wall_blocked,
                    suit.grounded(),
                ),
                ..Default::default()
            });
        }
        let want_facing: f32 = if tow_from_right { -1.0 } else { 1.0 };
        let facing = state.pilots[self.player].facing;
        if facing * want_facing < 0.0 {
            return pack_action(SurfaceSortieAction {
                horizontal: 0.14 * want_facing,
                ..Default::default()
            });
        }
        if state.heavy_grip_ready_for(self.player, pier_collider) {
            if self.grip_cooldown == 0 {
                self.grip_cooldown = 14;
                self.carry = None;
                return pack_action(SurfaceSortieAction {
                    brake_held: true,
                    ..Default::default()
                });
            }
            // Already within grip reach while waiting on cooldown: hold still
            // on retries rather than walking into and kicking the unheld pier.
            if retry_pier_damp {
                return pack_action(SurfaceSortieAction::default());
            }
        }
        pack_action(SurfaceSortieAction {
            horizontal: 0.22 * want_facing,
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
        is_foundry: bool,
        suit: &SpacelingSnapshot,
        here: Vec2,
        vy: f32,
        energy: f32,
        half_h: f32,
        on_left_sill: bool,
        takeoff_x: f32,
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
        // Over the vent slot, the grip on the deck lip (`y = 0.86`) can suspend
        // the pilot's boots a few cm off rock; release cleanly once seated.
        let deck_ok_err = |err: f32| {
            if is_foundry {
                (-0.004..=0.004).contains(&err)
            } else {
                err.abs() <= 0.007
            }
        };
        if here.x > -0.45
            && (suit.grounded() || (deck_seated && deck_ok_err(target_deck_x - deck_loc.x)))
        {
            let err = target_deck_x - deck_loc.x;
            if deck_seated && deck_ok_err(err) {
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
                || (err > 0.02 && here.x < 0.24 && here.y < SILL_TOP + half_h + 0.15)
                || (is_foundry
                    && err > 0.008
                    && here.x > 0.00
                    && here.x < 0.24
                    && here.y < SILL_TOP + half_h - 0.05);
            let mag: f32 = if err.abs() > 0.06 { 0.34 } else { 0.26 };
            let walk = if need_lift && err > 0.02 {
                0.42
            } else {
                mag.copysign(err)
            };
            let walk = if is_foundry && here.x >= 0.36 {
                walk.min(0.0)
            } else {
                walk
            };
            return pack_action(SurfaceSortieAction {
                horizontal: walk,
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }

        // Phase 1: drag rightward across bare rock and step onto LEFT_SILL up
        // to the rear pier's left side. Only after 0.75 s of continuous
        // zero-speed stall (`Load stalled` on a tilted Foundry/sill lip) do we
        // jetpack-lift the snagged truss end cleanly onto LEFT_SILL.
        if here.x < takeoff_x {
            let at_sill_lip = !on_left_sill
                && here.x > LEFT_SILL_EDGE_X - 0.55
                && here.x < LEFT_SILL_EDGE_X + 0.25;
            if suit.grounded()
                && suit.relative_speed.abs() < 0.04
                && here.x > LEFT_SILL_EDGE_X - 0.85
            {
                self.deck_stall_ticks = self.deck_stall_ticks.saturating_add(1);
            } else if !suit.grounded() || suit.relative_speed.abs() >= 0.08 {
                self.deck_stall_ticks = 0;
            }
            let snagged_on_lip = self.deck_stall_ticks >= 120 && energy > 0.35;
            let need_lift = (at_sill_lip && here.y < SILL_TOP + half_h + 0.35)
                || (snagged_on_lip && here.y < SILL_TOP + half_h + 0.55);
            return pack_action(SurfaceSortieAction {
                horizontal: 0.58,
                primary_held: self.jump_if(need_lift, suit.grounded()),
                ..Default::default()
            });
        }
        self.deck_stall_ticks = 0;

        // Phase 2: hop UP and RIGHT over the rear pier (`-2.88 m`, top 0.76 m)
        // carrying the truss deck's right tip onto the rear pier, landing in
        // the clear center bay (`here.x in [-2.35, -1.55]`).
        if here.x < -2.30 {
            if suit.grounded() && here.x < -3.20 && energy < 0.88 {
                return pack_action(SurfaceSortieAction::default());
            }
            let lift_clear = here.y < 1.38 + half_h && here.x < -2.55 && (!is_foundry || vy < 2.4);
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
        let lift_clear = here.x < -0.58
            && (here.y < 1.32 + half_h || deck_right.y < 0.86)
            && (!is_foundry || vy < 2.4);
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
