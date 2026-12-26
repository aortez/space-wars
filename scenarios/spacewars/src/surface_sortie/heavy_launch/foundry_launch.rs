//! Autonomous Field Foundry / In-Situ Hardware Fabrication planetary rescue
//! controller (`FoundryLauncher`):
//!
//! Starts on intact rotating planetary rock (`removed_cells == 0`) with
//! **zero pre-built gantry parts**, **zero dry propellant tank**, and **zero
//! pre-staged propellant blocks** — only the unbolted Field Foundry hearth,
//! unbolted rail sills, and stranded unliftable 265 kg crawler sled + booster
//! beside a natural exposed golden `ORE` outcrop:
//!
//! 1. `AnchorFoundry` -> `AnchorLeftSill` -> `Erect(AnchorRightSill)`: bolt the
//!    foundry hearth and both rail sills dead-level into intact solid bedrock.
//! 2. Forge-and-erect loop (`MineOreFor` -> `FeedFoundryFor` -> `Smelt` ->
//!    `Erect`) for each structural component in turn:
//!    - `FrontPier` (`72 kg` square steel crib pier) -> bolt at `-0.97 m`
//!    - `RearPier` (`72 kg` square steel crib pier) -> bolt at `-2.88 m`
//!    - `TrussDeck` (`72 kg`, `3.10 m` hollow alloy truss deck) -> launch & bolt
//!    - `HeavyTank` (`45 kg` dry heavy propellant pressure vessel)
//! 3. `HandOff(IsruRescueStage)`: delegate directly to canonical
//!    `IsruRescueLauncher` -> `RendezvousLauncher` -> `CrewLauncher` to dig the
//!    `2.2 m` blast trench, airlift the freshly cast tank onto the hand-forged
//!    truss gantry, quarry two more `75 kg` golden `ORE` boulders (`450 kg` of
//!    planet quarried in total), press `150 kg` of propellant, launch into
//!    orbit, perform microgravity EVA, and board the orbiting Spacewars starship.

use super::super::foundry::{FOUNDRY_X, FoundryRecipe};
use super::*;
use crate::surface_sortie::material::SurfaceMiningAction;
use engine_rapier::{navigation::NavigationGoal, spaceling::jetpack::Carry};

const STAGE_TICKS_LIMIT: u32 = 2_400;
const MINING_TICKS_LIMIT: u32 = 1_600;
const SMELT_STAND_X: f32 = -4.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErectGoal {
    RightSill,
    FrontPier,
    RearPier,
    TrussDeck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundryStage {
    AnchorFoundry,
    AnchorLeftSill,
    MineOreFor(FoundryRecipe),
    FeedFoundryFor(FoundryRecipe),
    Smelt(FoundryRecipe),
    Erect(ScratchPadStage),
    HandOff(IsruRescueStage),
    Stopped,
}

#[derive(Debug, Clone, Copy)]
struct CarryHop {
    carry: Carry,
    target_x: f32,
    base_y: f32,
    lip_x: f32,
    lip_boost: f32,
    to_foundry: bool,
    cleared: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FoundryLauncher {
    player: usize,
    stage: FoundryStage,
    erect_goal: Option<ErectGoal>,
    scratch: Option<ScratchPadLauncher>,
    isru: Option<IsruRescueLauncher>,
    carry: Option<CarryHop>,
    stage_ticks: u32,
    settle_ticks: u16,
    grip_cooldown: u8,
    cycle_cooldown: u8,
    prev_jump: bool,
    unarmed_air_ticks: u8,
    repair_resumes: u8,
}

const MAX_REPAIR_RESUMES: u8 = 8;

impl FoundryLauncher {
    pub fn stage(&self) -> FoundryStage {
        self.stage
    }

    pub(crate) fn resume_for(state: &SurfaceSortieState, player: usize) -> Option<Self> {
        let obs = state.heavy_launch(player)?;
        let foundry = obs.foundry?;
        let heavy = state.world.terrain.heavy_launch(player)?;
        let world = &state.world.physics.world;
        let pad_origin = state.heavy_pad_pose_for(player).map(|(o, _, _)| o);
        let allow_repair = state.combat_enabled();
        let mut me = Self {
            player,
            stage: FoundryStage::Stopped,
            erect_goal: None,
            scratch: None,
            isru: None,
            carry: None,
            stage_ticks: 0,
            settle_ticks: 0,
            grip_cooldown: 0,
            cycle_cooldown: 0,
            prev_jump: false,
            unarmed_air_ticks: 0,
            repair_resumes: 0,
        };
        if (!allow_repair && obs.broken) || (!obs.boarded && obs.target_ship.is_none()) {
            return Some(me);
        }
        if obs.boarded
            || obs.airborne
            || (foundry.anchored
                && obs.sills[0].is_some()
                && obs.sills[1].is_some()
                && obs.piers[0].is_some()
                && obs.piers[1].is_some()
                && obs.deck_bolted
                && obs.tank_cast
                && heavy.recipe_part_exists(
                    world,
                    pad_origin,
                    FoundryRecipe::HeavyTank,
                    allow_repair,
                ))
        {
            let isru = IsruRescueLauncher::resume_for(state, player)?;
            me.stage = FoundryStage::HandOff(isru.stage());
            me.isru = Some(isru);
            return Some(me);
        }
        if !foundry.anchored {
            me.stage = FoundryStage::AnchorFoundry;
        } else if obs.sills[0].is_none() {
            me.stage = FoundryStage::AnchorLeftSill;
        } else if obs.sills[1].is_none() {
            me.enter_erect(ErectGoal::RightSill, ScratchPadStage::AnchorRightSill);
        } else if obs.piers[0].is_none() {
            if heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::FrontPier, allow_repair) {
                me.enter_erect(ErectGoal::FrontPier, ScratchPadStage::PlaceFrontPier);
            } else {
                me.stage =
                    Self::foundry_stage_for(state, player, foundry, FoundryRecipe::FrontPier);
            }
        } else if obs.piers[1].is_none() {
            if heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::RearPier, allow_repair) {
                me.enter_erect(ErectGoal::RearPier, ScratchPadStage::PlaceRearPier);
            } else {
                me.stage = Self::foundry_stage_for(state, player, foundry, FoundryRecipe::RearPier);
            }
        } else if !obs.deck_bolted {
            if heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::TrussDeck, allow_repair) {
                me.enter_erect(ErectGoal::TrussDeck, ScratchPadStage::LaunchDeck);
            } else {
                me.stage =
                    Self::foundry_stage_for(state, player, foundry, FoundryRecipe::TrussDeck);
            }
        } else {
            me.stage = Self::foundry_stage_for(state, player, foundry, FoundryRecipe::HeavyTank);
        }
        Some(me)
    }

    fn try_repair_resume(&mut self, state: &SurfaceSortieState) -> bool {
        if !state.combat_enabled() || self.repair_resumes >= MAX_REPAIR_RESUMES {
            return false;
        }
        let Some(mut resumed) = Self::resume_for(state, self.player) else {
            return false;
        };
        if resumed.stage == FoundryStage::Stopped {
            return false;
        }
        resumed.repair_resumes = self.repair_resumes.saturating_add(1);
        *self = resumed;
        true
    }

    fn advance_to_next_missing(&mut self, state: &SurfaceSortieState) {
        if let Some(mut resumed) = Self::resume_for(state, self.player) {
            resumed.repair_resumes = self.repair_resumes;
            *self = resumed;
        } else {
            self.stage = FoundryStage::Stopped;
        }
    }

    fn foundry_stage_for(
        state: &SurfaceSortieState,
        player: usize,
        foundry: FoundryObservation,
        recipe: FoundryRecipe,
    ) -> FoundryStage {
        if foundry.ore_ready || ore_on_foundry_hearth(state, player) {
            FoundryStage::Smelt(recipe)
        } else if quarry_ore_boulder(state, player).is_some() {
            FoundryStage::FeedFoundryFor(recipe)
        } else {
            FoundryStage::MineOreFor(recipe)
        }
    }

    fn enter(&mut self, next: FoundryStage) {
        self.stage = next;
        self.erect_goal = None;
        self.scratch = None;
        self.carry = None;
        self.stage_ticks = 0;
        self.settle_ticks = 0;
        self.prev_jump = false;
        self.unarmed_air_ticks = 0;
        self.cycle_cooldown = 0;
    }

    fn enter_erect(&mut self, goal: ErectGoal, start: ScratchPadStage) {
        let scratch = ScratchPadLauncher::start_at_for(self.player, start);
        self.stage = FoundryStage::Erect(scratch.stage());
        self.erect_goal = Some(goal);
        self.scratch = Some(scratch);
        self.carry = None;
        self.stage_ticks = 0;
        self.settle_ticks = 0;
        self.prev_jump = false;
        self.unarmed_air_ticks = 0;
        self.cycle_cooldown = 0;
    }

    fn jump_if(&mut self, want: bool, grounded: bool) -> bool {
        let rearm = self.unarmed_air_ticks >= 3;
        let out = want && !((grounded || rearm) && self.prev_jump);
        if rearm {
            self.unarmed_air_ticks = 0;
        }
        self.prev_jump = out;
        out
    }

    fn after_cast(&mut self, state: &SurfaceSortieState, recipe: FoundryRecipe) {
        match recipe {
            FoundryRecipe::FrontPier => {
                self.enter_erect(ErectGoal::FrontPier, ScratchPadStage::PlaceFrontPier);
            }
            FoundryRecipe::RearPier => {
                self.enter_erect(ErectGoal::RearPier, ScratchPadStage::PlaceRearPier);
            }
            FoundryRecipe::TrussDeck => {
                self.enter_erect(ErectGoal::TrussDeck, ScratchPadStage::LaunchDeck);
            }
            FoundryRecipe::HeavyTank => {
                if let Some(isru) = IsruRescueLauncher::resume_for(state, self.player) {
                    self.stage = FoundryStage::HandOff(isru.stage());
                    self.isru = Some(isru);
                    self.erect_goal = None;
                    self.scratch = None;
                    self.carry = None;
                } else {
                    self.stage = FoundryStage::Stopped;
                }
            }
            FoundryRecipe::MineralIngot => {
                self.advance_to_next_missing(state);
            }
        }
    }

    pub(crate) fn actions(&mut self, state: &SurfaceSortieState) -> Option<Vec<Action>> {
        let player = self.player;
        let pilot = state.pilots.get(player)?;
        let owner = pilot.owner;
        let pack_action = |action: SurfaceSortieAction, tool: bool, mine: SurfaceMiningAction| {
            let mut out = action.with_launch(owner, tool, false).to_vec();
            out.push(mine.encode(owner));
            out
        };
        let neutral = || {
            pack_action(
                SurfaceSortieAction::default(),
                false,
                SurfaceMiningAction::default(),
            )
        };
        let obs = state.heavy_launch(player)?;
        let foundry = obs.foundry?;
        if !pilot.controls_armed {
            return Some(neutral());
        }

        if let FoundryStage::HandOff(_) = self.stage {
            if state.combat_enabled()
                && !obs.airborne
                && !obs.boarded
                && obs.target_ship.is_some()
                && (!foundry.anchored
                    || obs.sills[0].is_none()
                    || obs.sills[1].is_none()
                    || obs.piers[0].is_none()
                    || obs.piers[1].is_none()
                    || !obs.deck_bolted
                    || !obs.tank_cast)
                && self.try_repair_resume(state)
            {
                return Some(neutral());
            }
            let (actions, next_stage) = {
                let isru = self.isru.as_mut()?;
                let actions = state.isru_rescue_actions(isru)?;
                (actions, isru.stage())
            };
            if next_stage == IsruRescueStage::Stopped
                && state.combat_enabled()
                && !obs.airborne
                && !obs.boarded
                && obs.target_ship.is_some()
                && self.try_repair_resume(state)
            {
                return Some(neutral());
            }
            self.stage = FoundryStage::HandOff(next_stage);
            return Some(actions);
        }
        if self.stage == FoundryStage::Stopped {
            return Some(neutral());
        }
        if !obs.boarded && obs.target_ship.is_none() {
            self.stage = FoundryStage::Stopped;
            return Some(neutral());
        }
        if obs.broken && !state.combat_enabled() {
            self.stage = FoundryStage::Stopped;
            return Some(neutral());
        }
        if state.combat_enabled() && !obs.airborne && !obs.boarded {
            let missing_earlier = match self.stage {
                FoundryStage::AnchorFoundry => false,
                FoundryStage::AnchorLeftSill => !foundry.anchored,
                FoundryStage::Erect(goal) => {
                    !foundry.anchored
                        || obs.sills[0].is_none()
                        || (goal != ScratchPadStage::AnchorRightSill && obs.sills[1].is_none())
                }
                FoundryStage::MineOreFor(_)
                | FoundryStage::FeedFoundryFor(_)
                | FoundryStage::Smelt(_) => {
                    !foundry.anchored || obs.sills[0].is_none() || obs.sills[1].is_none()
                }
                FoundryStage::HandOff(_) | FoundryStage::Stopped => false,
            };
            if missing_earlier && self.try_repair_resume(state) {
                return Some(neutral());
            }
        }

        if let FoundryStage::Erect(_) = self.stage {
            match self.erect_goal {
                Some(ErectGoal::RightSill) if obs.sills[1].is_some() => {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                Some(ErectGoal::FrontPier) if obs.piers[0].is_some() => {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                Some(ErectGoal::RearPier) if obs.piers[1].is_some() => {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                Some(ErectGoal::TrussDeck) if obs.deck_bolted => {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                _ => {}
            }
            let scratch = self.scratch.as_mut()?;
            let actions = state.scratch_pad_actions(scratch)?;
            if scratch.stage() == ScratchPadStage::Stopped {
                if !self.try_repair_resume(state) {
                    self.stage = FoundryStage::Stopped;
                }
            } else {
                self.stage = FoundryStage::Erect(scratch.stage());
            }
            return Some(actions);
        }

        self.stage_ticks = self.stage_ticks.saturating_add(1);
        self.grip_cooldown = self.grip_cooldown.saturating_sub(1);
        self.cycle_cooldown = self.cycle_cooldown.saturating_sub(1);

        let heavy = state.world.terrain.heavy_launch(player)?;
        let planet = heavy.planet;
        let ids = heavy.ids;
        let surface_radius = heavy.surface_radius;
        let suit = state.spaceling_snapshot(player)?;
        let body = pilot.body()?;
        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
        let frame = state.planet_frame(planet);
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
        let on_foundry = suit
            .support
            .is_some_and(|s| s.collider.entity == ids.foundry);
        let on_left_sill = suit
            .support
            .is_some_and(|s| s.collider.entity == ids.left_sill);
        let on_deck = suit
            .support
            .is_some_and(|s| s.collider.entity == ids.gantry_deck);
        let gantry_top = state.heavy_gantry_top();

        let pack_active = body.jetpack().is_some_and(|p| p.active);
        if self.prev_jump && !suit.grounded() && !pack_active && energy > 0.15 {
            self.unarmed_air_ticks = self.unarmed_air_ticks.saturating_add(1);
        } else {
            self.unarmed_air_ticks = 0;
        }
        if suit.needs_get_up() {
            let p = self.stage_ticks % 18 < 6;
            self.prev_jump = p;
            self.unarmed_air_ticks = 0;
            return Some(pack_action(
                SurfaceSortieAction {
                    primary_held: p,
                    brake_held: holding.is_some() && self.grip_cooldown == 0,
                    ..Default::default()
                },
                false,
                SurfaceMiningAction::default(),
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
                    SurfaceMiningAction::default(),
                )
            } else {
                neutral()
            }
        };

        match self.stage {
            FoundryStage::AnchorFoundry => {
                if foundry.anchored {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let actual_x = to_local(foundry.position).x;
                let hearth_x = if (actual_x - FOUNDRY_X).abs() > 0.35 {
                    actual_x
                } else {
                    FOUNDRY_X
                };
                let err = hearth_x - here.x;
                if on_foundry && err.abs() <= 0.28 {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        true,
                        SurfaceMiningAction::default(),
                    ));
                }
                let gap_hop = !on_foundry
                    && ((here.x > hearth_x + 0.65 && here.x < -4.15)
                        || (here.x < hearth_x - 0.65 && here.x > hearth_x - 1.55))
                    && here.y < SILL_TOP + half_h + 0.18;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.52, 0.52),
                        primary_held: self.jump_if(gap_hop, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            FoundryStage::AnchorLeftSill => {
                if obs.sills[0].is_some() {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                // Climb cleanly above the left corner (`-4.31 m`) of unbolted
                // LEFT_SILL, fly over `-3.85 m`, zero horizontal velocity, and
                // touch down vertically so LEFT_SILL stays dead at `-2.260 m`
                // with its full exhaust slot clearance preserved.
                if on_left_sill && (-4.15..=-3.40).contains(&here.x) {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        true,
                        SurfaceMiningAction::default(),
                    ));
                }
                let vx = rel_vel.dot(pad_right);
                let in_launch_zone = !on_left_sill && here.x >= -4.92 && here.x < -4.00;
                let climbing = in_launch_zone && here.y < SILL_TOP + half_h + 0.48;
                let over_gap = !on_left_sill && here.x >= -4.92 && here.x < -3.95;
                let brake_descent = !suit.grounded() && here.x >= -3.95 && vy < -1.4;
                let need_lift = (over_gap && here.y < SILL_TOP + half_h + 0.58) || brake_descent;
                let walk = if climbing {
                    // Rise strictly vertically clear of LEFT_SILL's left wall.
                    (-vx * 0.8).clamp(-0.45, 0.15)
                } else if !suit.grounded() && here.x >= -3.98 {
                    // Kill rightward velocity completely before vertical touchdown.
                    (-vx * 1.2).clamp(-0.65, 0.35)
                } else if over_gap {
                    0.26
                } else {
                    ((-4.80 - here.x) * 1.4).clamp(-0.35, 0.35)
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

            FoundryStage::MineOreFor(recipe) => {
                if heavy.recipe_part_exists(
                    &state.world.physics.world,
                    Some(pad_origin),
                    recipe,
                    state.combat_enabled(),
                ) {
                    self.after_cast(state, recipe);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                if foundry.ore_ready || ore_on_foundry_hearth(state, player) {
                    self.enter(FoundryStage::Smelt(recipe));
                    return Some(neutral());
                }
                if quarry_ore_boulder(state, player).is_some() {
                    self.enter(FoundryStage::FeedFoundryFor(recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_TICKS_LIMIT {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                }
                let Some((ore_world, ore_loc)) = state.nearest_surface_ore_cell_for(player) else {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                };
                let stand_x = (ore_loc.x + 0.78).clamp(-10.8, -6.55);

                // Navigate cleanly leftward from RIGHT_SILL, gantry deck, or
                // bolted piers back past FOUNDRY into the golden ORE quarry.
                if here.x > 0.35 {
                    if suit.grounded() && here.x > 2.05 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let over_booster = here.x > 0.40 && here.x < 2.25;
                    let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
                    let brake = !suit.grounded() && here.x <= 0.35 && vy < -2.2;
                    let need_lift = (over_booster && here.y < 1.95 + half_h) || brake;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing { 0.0 } else { -0.56 },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if on_deck || (obs.deck_bolted && here.x > -3.55 && here.y > gantry_top - 0.15) {
                    if suit.grounded() && energy < 0.70 {
                        return Some(neutral());
                    }
                    let over_deck = here.x > -3.55;
                    let climbing = over_deck && here.y < gantry_top + 0.55 + half_h;
                    let brake = !suit.grounded() && here.x < -3.80 && vy < -2.0;
                    let need_lift = (over_deck && here.y < gantry_top + 0.75 + half_h) || brake;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing { 0.0 } else { -0.58 },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if here.x > -4.30 {
                    // Hop over the 42 cm vent gap or any bolted pier sitting on LEFT_SILL.
                    let in_vent = !on_left_sill
                        && here.x > -0.35
                        && here.x < 0.40
                        && here.y < SILL_TOP + half_h + 0.28;
                    let over_front_pier = obs.piers[0].is_some()
                        && here.x > -1.45
                        && here.x < if state.combat_enabled() { -0.35 } else { -0.45 }
                        && here.y < 1.08 + half_h;
                    let over_rear_pier = obs.piers[1].is_some()
                        && here.x > -3.35
                        && here.x < if state.combat_enabled() { -2.18 } else { -2.35 }
                        && here.y < 1.08 + half_h;
                    let need_lift = in_vent || over_front_pier || over_rear_pier;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.58,
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let err = stand_x - here.x;
                let stand_tol = if self.stage_ticks > 350 { 0.85 } else { 0.36 };
                if !suit.grounded() || err.abs() > stand_tol {
                    let sy = -(here.x * here.x) / (2.0 * surface_radius);
                    if here.y < sy - 0.15 && err.abs() > 0.85 {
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
                    let gap_hop = !on_foundry
                        && here.x > -4.85
                        && here.x < -4.15
                        && here.y < SILL_TOP + half_h + 0.28;
                    let in_notch = !on_foundry
                        && here.x > -4.68
                        && here.x < -4.28
                        && here.y < SILL_TOP + half_h + 0.14;
                    let hop_out = suit.grounded() && err.abs() > 0.32 && here.y < -0.45;
                    let brake_landing = !suit.grounded() && vy < -2.2;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if in_notch {
                                0.0
                            } else {
                                (err * 2.0).clamp(-0.55, 0.55)
                            },
                            primary_held: self
                                .jump_if(gap_hop || hop_out || brake_landing, suit.grounded()),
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

            FoundryStage::FeedFoundryFor(recipe) => {
                if heavy.recipe_part_exists(
                    &state.world.physics.world,
                    Some(pad_origin),
                    recipe,
                    state.combat_enabled(),
                ) {
                    self.after_cast(state, recipe);
                    return Some(neutral());
                }
                if foundry.ore_ready && holding.is_none() {
                    self.enter(FoundryStage::Smelt(recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT + 2400 {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                }
                if let Some(g) = holding {
                    let is_ore = heavy.feedstock.iter().any(|p| {
                        solid(*p) == g.collider && heavy.ore_boulders.contains(&p.body.entity)
                    });
                    if !is_ore {
                        return Some(release_grip(self));
                    }
                    let boulder_pos = state
                        .world
                        .physics
                        .world
                        .collider_body(g.collider)
                        .and_then(|b| state.world.physics.world.motion(b))
                        .map(|m| m.position)?;
                    let boulder_loc = to_local(boulder_pos);
                    return Some(self.carry_ore_to_foundry(
                        state,
                        &suit,
                        here,
                        boulder_loc,
                        on_foundry,
                        half_h,
                        owner,
                    ));
                }

                self.carry = None;
                let Some((boulder, boulder_loc)) = quarry_ore_boulder(state, player) else {
                    self.enter(FoundryStage::MineOreFor(recipe));
                    return Some(neutral());
                };
                let boulder_collider = solid(boulder);

                // Pick whichever side of the ore boulder has level solid footing.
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
                let against_foundry_wall = boulder_loc.y < SILL_TOP + 0.08
                    && boulder_loc.x >= -6.92
                    && boulder_loc.x <= -6.10;
                let base_dir: f32 = if boulder_loc.y >= SILL_TOP + 0.10
                    && boulder_loc.x >= -6.45
                    && boulder_loc.x <= -4.55
                {
                    if boulder_loc.x <= -5.20 { 1.0 } else { -1.0 }
                } else if against_foundry_wall {
                    -1.0
                } else if footing_drop(1.0) <= footing_drop(-1.0) + 0.55 {
                    // Strongly prefer approaching from the right (`facing = -1`)
                    // so the 75 kg boulder trails behind the pilot's hand while
                    // flying rightward toward FOUNDRY instead of lagging behind
                    // a forward-facing hand.
                    1.0
                } else {
                    -1.0
                };
                let approach_dir = if !against_foundry_wall && (self.stage_ticks / 700) % 2 == 1 {
                    -base_dir
                } else {
                    base_dir
                };
                let on_boulder = suit.support.is_some_and(|s| {
                    heavy
                        .feedstock
                        .iter()
                        .any(|p| p.body.entity == s.collider.entity)
                });
                if on_boulder {
                    let stuck = suit.relative_speed.abs() < 0.14;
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
                let boulder_vel = state
                    .world
                    .physics
                    .world
                    .motion(boulder.body)
                    .map(|m| m.linear_velocity - motion::point_velocity(frame, m.position))
                    .map_or(0.0, Vec2::length);
                let signed_dx = (here.x - boulder_loc.x) * approach_dir;
                let near_boulder = (here.x - boulder_loc.x).abs() < 1.25;
                // On flat ground `here.y = boulder.y + 0.22` (pilot half_h 0.44
                // vs boulder half_h 0.22), so `boulder.y > here.y + 0.15` within
                // 1.25 m means the pilot's feet are >= 37 cm below the boulder's
                // base (ignoring planetary curvature when > 1.25 m away).
                let sy_here = -(here.x * here.x) / (2.0 * surface_radius);
                let in_pit_far = !near_boulder && here.y < sy_here + half_h - 0.25;
                let deep_below = near_boulder && boulder_loc.y > here.y + 0.25;
                let need_climb = (near_boulder && boulder_loc.y > here.y + 0.15) || in_pit_far;
                if boulder_vel <= 0.35
                    && self.stage_ticks > 450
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
                let wrong_side_cutoff = if self.stage_ticks > 450 && here.y > boulder_loc.y + 0.55 {
                    0.05
                } else {
                    0.22
                };
                if signed_dx < wrong_side_cutoff {
                    let above_boulder = here.y > boulder_loc.y + 0.45;
                    let climbing_out =
                        near_boulder && !above_boulder && here.y < boulder_loc.y + half_h + 0.15;
                    let need_lift = if near_boulder {
                        !above_boulder && here.y < boulder_loc.y + half_h + 0.35
                    } else {
                        here.y < sy_here + half_h + 0.30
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
                    let climbing_out = deep_below && here.y < boulder_loc.y + half_h - 0.20;
                    let lift_target = if deep_below {
                        here.y < boulder_loc.y + half_h - 0.04
                    } else {
                        need_climb
                    };
                    let err = (boulder_loc.x + 0.44 * approach_dir) - here.x;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_out {
                                0.0
                            } else {
                                (err * 2.2).clamp(-0.50, 0.50)
                            },
                            primary_held: self
                                .jump_if(lift_target || brake_landing, suit.grounded()),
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

            FoundryStage::Smelt(recipe) => {
                if heavy.recipe_part_exists(
                    &state.world.physics.world,
                    Some(pad_origin),
                    recipe,
                    state.combat_enabled(),
                ) {
                    self.after_cast(state, recipe);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                if !foundry.ore_ready && !ore_on_foundry_hearth(state, player) {
                    self.enter(Self::foundry_stage_for(state, player, foundry, recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                }
                // Stand cleanly on LEFT_SILL (`-4.05 m` entry target, wide
                // `-4.24..=-3.55` hold hysteresis so slight downhill creep on
                // small R = 33 m planets cannot cross the right boundary
                // mid-smelt while staying inside FOUNDRY_REACH_RANGE and clear
                // of all casting molds and RearPier).
                let err = SMELT_STAND_X - here.x;
                let in_smelt_zone = if foundry.smelting {
                    (-4.24..=-3.55).contains(&here.x)
                } else {
                    (-4.18..=-3.82).contains(&here.x)
                };
                if on_left_sill && in_smelt_zone {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    // Recharge briefly if suit induction pool is below 52% before
                    // starting a fresh 1.5 s smelt (`-30%` net draw, `15%` floor).
                    if !foundry.smelting && energy < 0.52 {
                        return Some(neutral());
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        true,
                        SurfaceMiningAction::default(),
                    ));
                }
                // Climb out of any quarry pit left of FOUNDRY, hop cleanly over
                // the staged ore boulder on FOUNDRY, and cross the 34 cm gap.
                if suit.grounded() && here.x < -6.30 && energy < 0.65 {
                    return Some(neutral());
                }
                let climb_out = here.x < -6.30 && here.y < SILL_TOP + 0.55 + half_h;
                let climbing_pit = here.x < -6.30 && here.y < SILL_TOP + 0.25 + half_h;
                let over_boulder = here.x < FOUNDRY_X + 0.45 && here.x > -6.55;
                let gap_hop = !on_left_sill
                    && here.x > -4.85
                    && here.x < -4.15
                    && here.y < SILL_TOP + half_h + 0.28;
                let in_notch = !on_left_sill
                    && here.x > -4.68
                    && here.x < -4.28
                    && here.y < SILL_TOP + half_h + 0.14;
                let need_lift =
                    climb_out || (over_boulder && here.y < SILL_TOP + 0.65 + half_h) || gap_hop;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: if climbing_pit || in_notch {
                            0.0
                        } else {
                            (err * 2.0).clamp(-0.52, 0.52)
                        },
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            FoundryStage::Erect(_) | FoundryStage::HandOff(_) | FoundryStage::Stopped => {
                Some(neutral())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn carry_ore_to_foundry(
        &mut self,
        state: &SurfaceSortieState,
        suit: &SpacelingSnapshot,
        here: Vec2,
        boulder_loc: Vec2,
        on_foundry: bool,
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
        let surface_radius = heavy.surface_radius;
        // Can't lift a boulder while standing directly on top of it BEFORE
        // takeoff (Newton's 3rd law): release briefly so `on_boulder` steps
        // off to solid ground. Never trigger mid-flight (`launched == true`),
        // where a swinging boulder can briefly brush the pilot's boots.
        if self.carry.as_ref().is_none_or(|h| !h.carry.launched())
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
        let on_hearth_area = on_foundry
            || (suit.grounded()
                && here.x >= -6.30
                && here.x <= -4.70
                && here.y >= SILL_TOP + half_h - 0.08);
        if on_hearth_area && boulder_loc.y >= SILL_TOP + 0.08 {
            let err = FOUNDRY_X - boulder_loc.x;
            if err.abs() > 0.35 && here.x >= -6.22 && here.x <= -4.78 {
                self.settle_ticks = 0;
                let walk = (err * 2.2).abs().clamp(0.28, 0.42).copysign(err);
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
            if self.settle_ticks >= 8 && self.grip_cooldown == 0 {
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

        let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player).expect("pad pose");
        let frame = state.planet_frame(heavy.planet);
        let load_offset = (boulder_loc.x - here.x).clamp(-0.48, 0.48);
        let surface_y = |x: f32| -(x * x) / (2.0 * surface_radius);
        let ground_y = |x: f32| -> f32 {
            let sy = surface_y(x);
            let probe = pad_origin + pad_right * x + pad_up * (sy + 2.5);
            state
                .world
                .physics
                .material_ground_ray(heavy.planet, probe, -pad_up, 6.0)
                .map_or(sy, |h| (h.point - pad_origin).dot(pad_up))
        };
        // Plan the hop ONCE while grounded so climbing out of a pit never
        // switches destination mid-flight and pulls the boulder into the rim.
        let hop = self.carry.get_or_insert_with(|| {
            if here.x < -8.60 {
                // Stage 1: climb vertically until the hanging boulder itself
                // clears the intact rim height, then arc onto a nearby upper
                // bench well clear of FOUNDRY's `-6.35 m` left steel wall.
                let tx = if state.combat_enabled() {
                    (here.x + 1.15).min(-7.25)
                } else {
                    (here.x + 1.15).clamp(-8.20, -7.25)
                };
                let gy = if state.combat_enabled() {
                    ground_y(tx)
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
                    to_foundry: false,
                    cleared: false,
                }
            } else if here.x > -4.65 {
                // Boulder overshot onto LEFT_SILL: hop cleanly back leftward
                // across the 34 cm gap onto FOUNDRY's level hearth deck.
                let tx = (FOUNDRY_X - load_offset).clamp(-6.15, -4.85);
                CarryHop {
                    carry: Carry::default(),
                    target_x: tx,
                    base_y: SILL_TOP + half_h,
                    lip_x: -4.75,
                    lip_boost: 0.35,
                    to_foundry: true,
                    cleared: false,
                }
            } else {
                // Direct vertical-first hop onto FOUNDRY: hold vertical ascent
                // until clear of FOUNDRY's `y = 0.20 m` steel hearth edge.
                let tx = (FOUNDRY_X - load_offset).clamp(-6.15, -4.85);
                let base_y = SILL_TOP + half_h;
                let lip_boost = 0.85;
                let launch_x = here.x.min(-6.85);
                let side = (launch_x - tx).min(-0.85);
                CarryHop {
                    carry: Carry::over_ledge(side),
                    target_x: tx,
                    base_y,
                    lip_x: -6.25,
                    lip_boost,
                    to_foundry: true,
                    cleared: false,
                }
            }
        });
        let crossed_lip = if hop.lip_x > FOUNDRY_X {
            here.x <= hop.lip_x
        } else {
            here.x >= hop.lip_x
        };
        if crossed_lip
            || (!hop.to_foundry
                && boulder_loc.y >= hop.base_y - half_h + 0.25
                && here.y >= hop.base_y + 0.12)
        {
            hop.cleared = true;
        }
        let target_y = if hop.cleared {
            hop.base_y
        } else {
            hop.base_y + hop.lip_boost
        };
        if hop.to_foundry
            && self.stage_ticks > 360
            && !suit.grounded()
            && here.x >= -6.25
            && here.x <= -4.75
            && here.y <= SILL_TOP + half_h + 0.25
            && boulder_loc.x >= -6.20
            && boulder_loc.x <= -4.80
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
        let launched = hop.carry.launched();
        // On sloped quarry rock a heavy 75 kg boulder can tug a limp suit
        // downslope at > 0.25 m/s, preventing Carry's steady gate from firing.
        // Brace gently against the slide so `relative_speed` drops under 0.25.
        // While airborne carrying a 75 kg boulder IN FRONT of a right-facing
        // hand (`facing > 0`), cap rightward air speed so inertial lag never
        // stretches the boulder behind the pilot past `grip::SLIP` (0.76 m).
        let facing = state.pilots.get(player).map_or(1.0, |p| p.facing);
        let walk = if !launched
            && !on_foundry
            && suit.grounded()
            && self.stage_ticks > if state.combat_enabled() { 60 } else { 200 }
            && suit.relative_speed.abs() > 0.24
        {
            if state.combat_enabled() {
                (-suit.relative_speed * 1.2).clamp(-0.60, 0.60)
            } else {
                (-suit.relative_speed * 0.9).clamp(-0.30, 0.30)
            }
        } else if launched && !suit.grounded() && facing > 0.0 && ctrl.walk > 0.0 {
            let cap = if boulder_loc.x < here.x + 0.15 {
                0.15
            } else {
                0.42
            };
            ctrl.walk.min(cap)
        } else {
            ctrl.walk
        };
        if !launched
            && !on_foundry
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
        if suit.grounded() && !on_foundry && launched && self.stage_ticks % 25 == 0 {
            self.carry = None;
        }
        // Feather upward jetpack thrust if a heavy 75 kg boulder lags close to
        // `grip::SLIP` (0.76 m) during a steep pit climb (`+22 m/s²` suit climb
        // vs `+11.3 m/s²` max boulder lift under `grip::MAX_FORCE = 2.2 kN`).
        let rel_vy = (suit.motion.linear_velocity
            - motion::point_velocity(frame, suit.motion.position))
        .dot(pad_up);
        let load_stretched = state.combat_enabled()
            && launched
            && !suit.grounded()
            && rel_vy > 2.0
            && (here.distance_to(boulder_loc) > 0.60 || here.y - boulder_loc.y > 0.46);
        pack_action(SurfaceSortieAction {
            horizontal: walk,
            primary_held: ctrl.jump_held && !load_stretched,
            ..Default::default()
        })
    }
}

/// Return true if a mined golden ore boulder is already atop the foundry hearth
/// (even while settling over the first few ticks after touchdown).
fn ore_on_foundry_hearth(state: &SurfaceSortieState, player: usize) -> bool {
    let Some(heavy) = state.world.terrain.heavy_launch(player) else {
        return false;
    };
    let Some((pad_origin, pad_up, pad_right)) = state.heavy_pad_pose_for(player) else {
        return false;
    };
    let world = &state.world.physics.world;
    heavy.feedstock.iter().any(|&piece| {
        heavy.ore_boulders.contains(&piece.body.entity)
            && world.motion(piece.body).is_some_and(|m| {
                let d = m.position - pad_origin;
                let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                (loc.x - FOUNDRY_X).abs() <= 0.78 && loc.y >= SILL_TOP + 0.08
            })
    })
}

/// Return the nearest live mined golden ore boulder resting off the foundry
/// hearth (and off the gantry deck), ready to be fed into the crucible.
fn quarry_ore_boulder(state: &SurfaceSortieState, player: usize) -> Option<(LooseWood, Vec2)> {
    let heavy = state.world.terrain.heavy_launch(player)?;
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
    let world = &state.world.physics.world;
    heavy
        .feedstock
        .iter()
        .filter(|piece| heavy.ore_boulders.contains(&piece.body.entity))
        .filter_map(|&piece| {
            let pos = world.motion(piece.body)?.position;
            let d = pos - pad_origin;
            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
            let on_foundry = (loc.x - FOUNDRY_X).abs() <= 0.78 && loc.y >= SILL_TOP + 0.08;
            let on_deck = loc.x >= -3.45 && loc.y >= 0.85;
            (!on_foundry && !on_deck && loc.x >= -13.5).then_some((piece, loc))
        })
        .max_by(|(a, la), (b, lb)| {
            la.x.total_cmp(&lb.x)
                .then_with(|| b.body.entity.cmp(&a.body.entity))
        })
}
