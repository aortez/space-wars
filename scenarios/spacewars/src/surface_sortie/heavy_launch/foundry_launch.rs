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

use super::super::foundry::{FOUNDRY_HALF, FOUNDRY_X, FoundryRecipe, STARSHIP_CORE_HALF};
use super::defense::{MAX_AUTO_DEFENSE_CASTS, turret_target_x};
use super::*;
use crate::surface_sortie::material::SurfaceMiningAction;
use engine_rapier::{navigation::NavigationGoal, spaceling::jetpack::Carry};

const STAGE_TICKS_LIMIT: u32 = 2_400;
const MINING_TICKS_LIMIT: u32 = 1_600;
const SMELT_STAND_X: f32 = -4.05;
const CLAIM_STAND_X: f32 = 3.70;
const CLAIM_STAGE_TICKS_LIMIT: u32 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErectGoal {
    RightSill,
    FrontPier,
    RearPier,
    TrussDeck,
}

/// Strategic playstyle doctrine for autonomous Planetary Start bots, orthogonal
/// to flight/planning capability (`SpacewarsController` / `MissionPolicy`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PlanetaryDoctrine {
    /// Pure race-to-space gamble: never pauses on the surface to forge
    /// defenses; once in orbit, presses homeworld raids aggressively even
    /// against flak-defended pads.
    Rusher,
    /// Default adaptive doctrine: races to space normally, bolts a reactive
    /// anti-air `DefenseTurret` (and `FoundryCanopy` if early) when a rival
    /// reaches orbit; in orbit, hits unguarded pads first and weighs neutral
    /// expansion against flak-guarded raids.
    #[default]
    Balanced,
    /// Safety-first builder: bolts an early `DefenseTurret` on its homeworld
    /// right after claiming bedrock (before erecting the gantry) to punish
    /// greedy rushes, then favors neutral expansion and forward strongholds in
    /// orbit over diving into enemy flak.
    Fortifier,
}

impl PlanetaryDoctrine {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rusher => "Rusher",
            Self::Balanced => "Balanced",
            Self::Fortifier => "Fortifier",
        }
    }

    /// Deterministic mixed doctrine assignment for multi-bot matches (3–4
    /// seats) so all three playstyles appear naturally without stacking two
    /// `Fortifier`s on the same 2v2 team. 1v1 matches default to `Balanced`.
    pub const fn for_multi_seat(seed: u64, seat: usize, seat_count: usize) -> Self {
        if seat_count <= 2 {
            return Self::Balanced;
        }
        if seat_count == 3 {
            let three = [Self::Rusher, Self::Fortifier, Self::Balanced];
            return three[(seat + (seed as usize)) % three.len()];
        }
        let four = [
            Self::Rusher,
            Self::Fortifier,
            Self::Balanced,
            Self::Balanced,
        ];
        four[(seat + (seed as usize)) % four.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundryStage {
    ClaimHomeworld,
    AnchorFoundry,
    AnchorLeftSill,
    SalvageWreck(FoundryRecipe),
    MineOreFor(FoundryRecipe),
    FeedFoundryFor(FoundryRecipe),
    Smelt(FoundryRecipe),
    PlaceTurret,
    Erect(ScratchPadStage),
    AirliftCore,
    MountCore,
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
    doctrine: PlanetaryDoctrine,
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

    pub fn doctrine(&self) -> PlanetaryDoctrine {
        self.doctrine
    }

    pub(crate) fn resume_for(state: &SurfaceSortieState, player: usize) -> Option<Self> {
        Self::resume_for_with_doctrine(state, player, PlanetaryDoctrine::Balanced)
    }

    pub(crate) fn resume_for_with_doctrine(
        state: &SurfaceSortieState,
        player: usize,
        doctrine: PlanetaryDoctrine,
    ) -> Option<Self> {
        let obs = state.heavy_launch(player)?;
        let foundry = obs.foundry?;
        let heavy = state.world.terrain.heavy_launch(player)?;
        let world = &state.world.physics.world;
        let pad_origin = state.heavy_pad_pose_for(player).map(|(o, _, _)| o);
        let allow_repair = state.combat_enabled();
        let mut me = Self {
            player,
            doctrine,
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
        if (!allow_repair && obs.broken)
            || (!obs.boarded && obs.target_ship.is_none() && !obs.scratch_ship)
        {
            return Some(me);
        }
        let need_fortify = Self::fortification_stage(state, player, doctrine, obs, foundry);
        let need_scratch_core = obs.scratch_ship
            && !obs.boarded
            && !obs.airborne
            && obs.mounted
            && obs.tank.fuel >= obs.tank.capacity - 1e-4
            && !obs.core_mounted;
        if obs.boarded
            || obs.airborne
            || (foundry.anchored
                && obs.sills[0].is_some()
                && obs.sills[1].is_some()
                && need_fortify.is_none()
                && obs.piers[0].is_some()
                && obs.piers[1].is_some()
                && obs.deck_bolted
                && obs.tank_cast
                && !need_scratch_core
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
        let claim_homeworld_needed = foundry.anchored
            && obs.sills[0].is_some()
            && obs.sills[1].is_some()
            && obs.piers[0].is_none()
            && !obs.rival_in_orbit
            && state
                .claim_observation(heavy.planet, player)
                .is_some_and(|c| {
                    c.owner
                        .is_none_or(|o| !state.world.same_side(o.index(), player))
                        && c.flag.is_none()
                        && c.opposition.is_empty()
                });
        if !foundry.anchored {
            me.stage = FoundryStage::AnchorFoundry;
        } else if obs.sills[0].is_none() {
            me.stage = FoundryStage::AnchorLeftSill;
        } else if obs.sills[1].is_none() {
            me.enter_erect(ErectGoal::RightSill, ScratchPadStage::AnchorRightSill);
        } else if claim_homeworld_needed {
            me.stage = FoundryStage::ClaimHomeworld;
        } else if let Some(fortify) = need_fortify {
            me.stage = fortify;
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
        } else if !heavy.recipe_part_exists(
            world,
            pad_origin,
            FoundryRecipe::HeavyTank,
            allow_repair,
        ) {
            me.stage = Self::foundry_stage_for(state, player, foundry, FoundryRecipe::HeavyTank);
        } else if need_scratch_core {
            if !heavy.recipe_part_exists(
                world,
                pad_origin,
                FoundryRecipe::StarshipCore,
                allow_repair,
            ) {
                me.stage =
                    Self::foundry_stage_for(state, player, foundry, FoundryRecipe::StarshipCore);
            } else if obs.core_on_gantry
                || obs.core_position.is_some_and(|(pos, _)| {
                    pad_origin.is_some_and(|o| {
                        let (_, up, right) = state.heavy_pad_pose_for(player).unwrap();
                        let d = pos - o;
                        d.dot(right) > -3.45 && d.dot(up) >= state.heavy_gantry_top()
                    })
                })
            {
                me.stage = FoundryStage::MountCore;
            } else {
                me.stage = FoundryStage::AirliftCore;
            }
        } else {
            let isru = IsruRescueLauncher::resume_for(state, player)?;
            me.stage = FoundryStage::HandOff(isru.stage());
            me.isru = Some(isru);
        }
        Some(me)
    }

    fn try_repair_resume(&mut self, state: &SurfaceSortieState) -> bool {
        if !state.combat_enabled() || self.repair_resumes >= MAX_REPAIR_RESUMES {
            return false;
        }
        let Some(mut resumed) = Self::resume_for_with_doctrine(state, self.player, self.doctrine)
        else {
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
        if let Some(mut resumed) = Self::resume_for_with_doctrine(state, self.player, self.doctrine)
        {
            resumed.repair_resumes = self.repair_resumes;
            *self = resumed;
        } else {
            self.stage = FoundryStage::Stopped;
        }
    }

    /// Return the next surface fortification stage according to `doctrine` and
    /// live orbital threat (capped per defense type so bombardment cannot cause
    /// an infinite rebuild loop):
    ///
    /// - `Rusher`: skips homeworld defenses to maximize launch speed.
    /// - `Balanced`: reacts once a rival reaches orbit—bolting an anti-air
    ///   `DefenseTurret` first to contest incoming raids immediately, then
    ///   forging overhead `FoundryCanopy` cover before launch staging begins.
    /// - `Fortifier`: proactively bolts an early `DefenseTurret` right after
    ///   anchoring sills & claiming bedrock (before `FrontPier`), then adds
    ///   reactive `FoundryCanopy` cover if a rival reaches orbit pre-staging.
    fn fortification_stage(
        state: &SurfaceSortieState,
        player: usize,
        doctrine: PlanetaryDoctrine,
        obs: HeavyLaunchObservation,
        foundry: FoundryObservation,
    ) -> Option<FoundryStage> {
        if !state.combat_enabled()
            || obs.boarded
            || obs.airborne
            || obs.harnessed
            || obs.ready
            || !foundry.anchored
            || obs.sills[0].is_none()
            || obs.sills[1].is_none()
        {
            return None;
        }
        let heavy = state.world.terrain.heavy_launch(player)?;
        // Always finish bolting a turret that has already been cast.
        if obs.turret.is_some_and(|t| !t.anchored) {
            return Some(FoundryStage::PlaceTurret);
        }
        if doctrine == PlanetaryDoctrine::Rusher {
            return None;
        }
        let proactive_turret = doctrine == PlanetaryDoctrine::Fortifier
            && !obs.rival_in_orbit
            && obs.turret.is_none()
            && heavy.turret_casts == 0
            && obs.piers[0].is_none();
        if !obs.rival_in_orbit && !proactive_turret {
            return None;
        }
        // Never preempt to cast a new defense while a freshly cast structural
        // part is still sitting unbolted on the casting bed (it blocks
        // `bed_clear` and deadlocks smelting the defense).
        let world = &state.world.physics.world;
        let pad_origin = obs.pad_origin;
        let unbolted_cast_on_pad = (obs.piers[0].is_none()
            && heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::FrontPier, true))
            || (obs.piers[1].is_none()
                && heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::RearPier, true))
            || (!obs.deck_bolted
                && heavy.recipe_part_exists(world, pad_origin, FoundryRecipe::TrussDeck, true))
            || (obs.tank_cast && !obs.tank_on_gantry && !obs.mounted);
        if unbolted_cast_on_pad {
            return None;
        }
        // Once the blast trench is open or loose tank/fuel hardware is already
        // staged atop the gantry deck, press straight on to liftoff rather than
        // trampling staged hardware back across the deck or risking dropping a
        // late turret into a deep quarry pit.
        let launch_staging_active = obs.tank_cast
            && (obs.trench_depth >= 0.5 || obs.tank_on_gantry || obs.ore_on_gantry > 0);
        if launch_staging_active {
            return None;
        }
        // Proactive `Fortifier` bolts `DefenseTurret` first before `FrontPier`
        // while the skies are clear so 130 m anti-air flak is already armed
        // before any rusher reaches orbit.
        if proactive_turret {
            return Some(Self::foundry_stage_for(
                state,
                player,
                foundry,
                FoundryRecipe::DefenseTurret,
            ));
        }
        // Reactive defense once a rival is already in orbit: bolt anti-air
        // `DefenseTurret` first so the pad can contest incoming orbital cannon
        // salvos immediately (~16 s), then forge overhead `FoundryCanopy`
        // blast armor over the hearth under its flak umbrella.
        if obs.rival_in_orbit && obs.turret.is_none() && heavy.turret_casts < MAX_AUTO_DEFENSE_CASTS
        {
            return Some(Self::foundry_stage_for(
                state,
                player,
                foundry,
                FoundryRecipe::DefenseTurret,
            ));
        }
        if obs.rival_in_orbit && obs.canopy.is_none() && heavy.canopy_casts < MAX_AUTO_DEFENSE_CASTS
        {
            return Some(Self::foundry_stage_for(
                state,
                player,
                foundry,
                FoundryRecipe::FoundryCanopy,
            ));
        }
        None
    }

    fn foundry_stage_for(
        state: &SurfaceSortieState,
        player: usize,
        foundry: FoundryObservation,
        recipe: FoundryRecipe,
    ) -> FoundryStage {
        if foundry.ore_ready || ore_on_foundry_hearth(state, player, recipe) {
            FoundryStage::Smelt(recipe)
        } else if quarry_ore_boulder(state, player, recipe).is_some() {
            FoundryStage::FeedFoundryFor(recipe)
        } else if homeworld_salvage_target(state, player, recipe).is_some() {
            FoundryStage::SalvageWreck(recipe)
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
            FoundryRecipe::StarshipCore => {
                self.enter(FoundryStage::AirliftCore);
            }
            FoundryRecipe::FoundryCanopy => {
                self.advance_to_next_missing(state);
            }
            FoundryRecipe::DefenseTurret => {
                self.enter(FoundryStage::PlaceTurret);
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

        // If a high jetpack arc ever lands the engineer on top of the solid
        // overhead FoundryCanopy roof, step straight off the right eave back
        // down onto flat LEFT_SILL so every downstream stage works underneath.
        if !obs.airborne
            && !obs.boarded
            && !obs.harnessed
            && let Some(heavy) = state.world.terrain.heavy_launch(player)
            && let Some(suit) = state.spaceling_snapshot(player)
            && suit
                .support
                .is_some_and(|s| s.collider.entity == heavy.ids.foundry_canopy)
        {
            if suit.needs_get_up() {
                return Some(pack_action(
                    SurfaceSortieAction {
                        primary_held: self.stage_ticks % 18 < 6,
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ));
            }
            return Some(pack_action(
                SurfaceSortieAction {
                    horizontal: 0.62,
                    ..Default::default()
                },
                false,
                SurfaceMiningAction::default(),
            ));
        }

        if let FoundryStage::HandOff(isru_stage) = self.stage {
            // In scratch-ship Planetary Start, once the HeavyTank is mounted
            // and fueled to capacity, intercept right before CrewLauncher
            // attempts to board so the engineer forges, airlifts, and bolts
            // the 45 kg StarshipCore atop the tank first.
            if obs.scratch_ship
                && !obs.airborne
                && !obs.boarded
                && obs.mounted
                && obs.tank.fuel >= obs.tank.capacity - 1e-4
                && !obs.core_mounted
            {
                self.advance_to_next_missing(state);
                return Some(neutral());
            }
            // If an opposing seat reaches orbit while we are still excavating
            // or hauling ore/tank (not already assembling/launching the rocket),
            // pause to forge the overhead blast canopy and anti-air turret.
            let not_launching_yet = !matches!(isru_stage, IsruRescueStage::Rendezvous(_));
            let pilot_empty_handed = pilot
                .body()
                .is_none_or(|b| b.grip(&state.world.physics.world).is_none());
            if not_launching_yet
                && pilot_empty_handed
                && Self::fortification_stage(state, player, self.doctrine, obs, foundry).is_some()
            {
                self.advance_to_next_missing(state);
                return Some(neutral());
            }
            if state.combat_enabled()
                && !obs.airborne
                && !obs.boarded
                && (obs.target_ship.is_some() || obs.scratch_ship)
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
            if matches!(
                next_stage,
                IsruRescueStage::Stopped | IsruRescueStage::Rendezvous(RendezvousStage::Stopped)
            ) {
                if state.combat_enabled()
                    && !obs.airborne
                    && !obs.boarded
                    && (obs.target_ship.is_some() || obs.scratch_ship)
                    && self.try_repair_resume(state)
                {
                    return Some(neutral());
                }
                self.stage = FoundryStage::Stopped;
                return Some(actions);
            }
            self.stage = FoundryStage::HandOff(next_stage);
            return Some(actions);
        }
        if self.stage == FoundryStage::Stopped {
            return Some(neutral());
        }
        if !obs.boarded && obs.target_ship.is_none() && !obs.scratch_ship {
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
                FoundryStage::ClaimHomeworld => {
                    !foundry.anchored || obs.sills[0].is_none() || obs.sills[1].is_none()
                }
                FoundryStage::Erect(goal) => {
                    !foundry.anchored
                        || obs.sills[0].is_none()
                        || (goal != ScratchPadStage::AnchorRightSill && obs.sills[1].is_none())
                }
                FoundryStage::SalvageWreck(_)
                | FoundryStage::MineOreFor(_)
                | FoundryStage::FeedFoundryFor(_)
                | FoundryStage::Smelt(_) => {
                    !foundry.anchored || obs.sills[0].is_none() || obs.sills[1].is_none()
                }
                // Never abandon bolting an already-cast `DefenseTurret` if an
                // orbital strike unbolts the foundry or sills mid-deployment;
                // arming anti-air flak first protects subsequent pad repairs.
                FoundryStage::PlaceTurret => false,
                FoundryStage::AirliftCore | FoundryStage::MountCore => {
                    !foundry.anchored
                        || obs.sills[0].is_none()
                        || obs.sills[1].is_none()
                        || obs.piers[0].is_none()
                        || obs.piers[1].is_none()
                        || !obs.deck_bolted
                        || !obs.mounted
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
            let pilot_empty_handed = pilot
                .body()
                .is_none_or(|b| b.grip(&state.world.physics.world).is_none());
            if self.erect_goal != Some(ErectGoal::RightSill)
                && pilot_empty_handed
                && !obs.bolting_gantry
                && Self::fortification_stage(state, player, self.doctrine, obs, foundry).is_some()
            {
                self.advance_to_next_missing(state);
                return Some(neutral());
            }
            let scratch = self.scratch.as_mut()?;
            let actions = state.scratch_pad_actions(scratch)?;
            match scratch.stage() {
                ScratchPadStage::Stopped => {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                }
                ScratchPadStage::HandOff(_) => {
                    // `ScratchPadLauncher` hands off once `deck_bolted` is true.
                    // `FoundryLauncher` owns casting the tank/core and its own
                    // `IsruRescueLauncher` handoff, so return control here.
                    self.advance_to_next_missing(state);
                }
                other => {
                    self.stage = FoundryStage::Erect(other);
                }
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
        let on_right_sill = suit
            .support
            .is_some_and(|s| s.collider.entity == ids.right_sill);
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
            let blocked = state.combat_enabled()
                && suit.get_up_attempts >= 8
                && matches!(
                    suit.get_up_result,
                    engine_rapier::spaceling::SpacelingGetUpResult::NoSupport
                        | engine_rapier::spaceling::SpacelingGetUpResult::Blocked
                );
            let wiggle = if blocked {
                // Crawl steadily clear of a quarry V-notch, hearth edge, or
                // overhang without creating a sign-flip trap at `FOUNDRY_X`.
                let base_dir = if here.x < FOUNDRY_X - 1.5 { 1.0 } else { -1.0 };
                let flip = if (self.stage_ticks / 150).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                0.85 * base_dir * flip
            } else if matches!(self.stage, FoundryStage::MountCore)
                && self.stage_ticks > 120
                && (self.stage_ticks / 90) % 2 == 1
            {
                -0.45
            } else {
                0.0
            };
            return Some(pack_action(
                SurfaceSortieAction {
                    horizontal: wiggle,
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
            FoundryStage::ClaimHomeworld => {
                let claim = state.claim_observation(heavy.planet, player);
                let claim_done = claim.as_ref().is_none_or(|c| {
                    c.owner
                        .is_some_and(|o| state.world.same_side(o.index(), player))
                        || !c.opposition.is_empty()
                        || c.flag.is_some_and(|f| f.player != owner)
                });
                if claim_done || obs.rival_in_orbit || self.stage_ticks > CLAIM_STAGE_TICKS_LIMIT {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                if holding.is_some() {
                    return Some(release_grip(self));
                }
                let on_clear_rock = !on_foundry
                    && !on_left_sill
                    && !on_right_sill
                    && suit.support.is_some_and(|s| {
                        physics::is_planet_surface_support(s.collider, heavy.planet)
                    })
                    && here.x >= 3.32
                    && (here.x - CLAIM_STAND_X).abs() <= 0.55;
                if on_clear_rock
                    || claim.as_ref().is_some_and(|c| {
                        matches!(c.status, PlanetClaimStatus::Raising) && here.x >= 3.32
                    })
                {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            claim_held: true,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let over_booster = here.x > 0.35 && here.x < 2.25 && here.y < 1.95 + half_h;
                let err = CLAIM_STAND_X - here.x;
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * 2.0).clamp(-0.55, 0.55),
                        primary_held: self.jump_if(over_booster, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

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
                let anchor_ok = if self.stage_ticks > 180 {
                    foundry.anchoring || err.abs() <= 0.82
                } else {
                    err.abs() <= 0.28
                };
                let speed_tol = if self.stage_ticks > 180 { 0.16 } else { 0.14 };
                if on_foundry && anchor_ok {
                    if suit.relative_speed.abs() > speed_tol {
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
                let walk_gain = if on_foundry && self.stage_ticks > 180 {
                    2.5
                } else {
                    2.0
                };
                let walk_cap = if self.stage_ticks > 180 { 0.55 } else { 0.52 };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: (err * walk_gain).clamp(-walk_cap, walk_cap),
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

            FoundryStage::SalvageWreck(recipe) => {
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
                if foundry.ore_ready || ore_on_foundry_hearth(state, player, recipe) {
                    self.enter(FoundryStage::Smelt(recipe));
                    return Some(neutral());
                }
                if quarry_ore_boulder(state, player, recipe).is_some() {
                    self.enter(FoundryStage::FeedFoundryFor(recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_TICKS_LIMIT {
                    self.enter(FoundryStage::MineOreFor(recipe));
                    return Some(neutral());
                }
                let Some((_, wreck_pos, _)) = homeworld_salvage_target(state, player, recipe)
                else {
                    self.enter(FoundryStage::MineOreFor(recipe));
                    return Some(neutral());
                };
                let wreck_loc = to_local(wreck_pos);
                let dist = suit.motion.position.distance_to(wreck_pos);
                let cutting = state.salvage_observation(player).is_some_and(|s| s.cutting);
                if dist <= super::super::salvage::TORCH_REACH_RANGE - 0.30 || cutting {
                    if suit.grounded()
                        && suit.relative_speed.abs() <= 0.20
                        && (cutting || energy >= 0.72)
                    {
                        return Some(pack_action(
                            SurfaceSortieAction::default(),
                            true,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    return Some(neutral());
                }
                let dx = wreck_loc.x - here.x;
                // Navigate cleanly leftward over the unliftable HeavyBooster on
                // RIGHT_SILL (just like MineOreFor) when crossing to the left apron.
                if here.x > 0.35 && wreck_loc.x < 0.0 {
                    if suit.grounded() && here.x > 2.05 && here.x <= 3.15 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let right_sill_lip = !on_right_sill
                        && here.x > 3.10
                        && here.x < 3.65
                        && here.y < SILL_TOP + half_h + 0.18;
                    let over_booster = here.x > 0.40 && here.x < 2.25;
                    let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
                    let brake = !suit.grounded() && here.x <= 0.35 && vy < -2.2;
                    let need_lift =
                        right_sill_lip || (over_booster && here.y < 1.95 + half_h) || brake;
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
                let dir = if dx.abs() > 0.05 { dx.signum() } else { 1.0 };
                let need_hop = suit.grounded()
                    && suit.relative_speed.abs() < 0.06
                    && (wreck_loc.y > here.y + 0.35 || self.stage_ticks.is_multiple_of(35));
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal: dir * 0.75,
                        primary_held: self.jump_if(need_hop && energy >= 0.45, suit.grounded()),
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
                if foundry.ore_ready || ore_on_foundry_hearth(state, player, recipe) {
                    self.enter(FoundryStage::Smelt(recipe));
                    return Some(neutral());
                }
                if quarry_ore_boulder(state, player, recipe).is_some() {
                    self.enter(FoundryStage::FeedFoundryFor(recipe));
                    return Some(neutral());
                }
                if homeworld_salvage_target(state, player, recipe).is_some() {
                    self.enter(FoundryStage::SalvageWreck(recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > MINING_TICKS_LIMIT {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                let Some((ore_world, ore_loc)) = state.nearest_surface_ore_cell_for(player) else {
                    self.stage = FoundryStage::Stopped;
                    return Some(neutral());
                };
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let (fx, _) = foundry_hearth_pose(state, player);
                let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                let min_stand = if obs.turret.is_some() {
                    if surface_radius < 55.0 { -15.5 } else { -22.0 }
                } else if surface_radius < 55.0 {
                    -10.8
                } else {
                    -15.5
                };
                // On tightly curved small homeworlds (`r < 30 m`), stay clear
                // of the foundry hearth's left bedrock footing so early surface
                // mining never undercuts our own anchored foundry.
                let protect_foundry_footing =
                    state.combat_enabled() && surface_radius < 30.0 && obs.turret.is_none();
                let foundry_clear_x = (fx - FOUNDRY_HALF.x - 0.50).min(-6.95);
                let max_stand = if shifted_foundry {
                    (fx - FOUNDRY_HALF.x - 0.20).min(-6.55)
                } else if protect_foundry_footing {
                    foundry_clear_x
                } else {
                    -6.55
                };
                let mut stand_x = (ore_loc.x + 0.78).clamp(min_stand, max_stand);
                if self.stage_ticks > 200
                    && state.world.is_world_point_wet(
                        planet,
                        pad_origin + pad_right * stand_x + pad_up * (ore_loc.y + 0.65),
                        0.0,
                    )
                {
                    stand_x = (ore_loc.x + 1.65).clamp(min_stand, max_stand);
                }
                if let Some(t) = obs.turret {
                    let t_x = to_local(t.position).x;
                    if surface_radius >= 55.0 && ore_loc.x < t_x && stand_x > t_x - 0.85 {
                        stand_x = (t_x - 0.85).clamp(min_stand, -8.40);
                    } else if (stand_x - t_x).abs() < 0.72 {
                        stand_x = (t_x - 0.82).clamp(min_stand, -8.40);
                    }
                }

                // Navigate cleanly leftward from RIGHT_SILL, gantry deck, or
                // bolted piers back past FOUNDRY into the golden ORE quarry.
                if here.x > 0.35 {
                    if suit.grounded() && here.x > 2.05 && here.x <= 3.15 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let right_sill_lip = !on_right_sill
                        && here.x > 3.10
                        && here.x < 3.65
                        && here.y < SILL_TOP + half_h + 0.18;
                    let over_booster = here.x > 0.40 && here.x < 2.25;
                    let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
                    let brake = !suit.grounded()
                        && (here.x <= 0.35
                            || (state.combat_enabled() && (windy || shifted_foundry)))
                        && vy < -2.2;
                    let need_lift =
                        right_sill_lip || (over_booster && here.y < 1.95 + half_h) || brake;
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
                    if recipe == FoundryRecipe::StarshipCore && on_deck && here.x > -2.95 {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: -0.55,
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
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
                // When mining ore for a proactive `DefenseTurret` (skies still
                // clear, before `rival_in_orbit` activates apron preservation),
                // stop at the anchored foundry hearth to dial `DefenseTurret`
                // first so `nearest_surface_ore_cell_for` keeps the bedrock
                // apron around `turret_target_x` intact instead of cratering it.
                if state.combat_enabled()
                    && !obs.rival_in_orbit
                    && recipe == FoundryRecipe::DefenseTurret
                    && foundry.active_recipe != Some(recipe)
                    && self.stage_ticks < 600
                {
                    let stand_x = if shifted_foundry {
                        fx + 1.45
                    } else {
                        SMELT_STAND_X
                    };
                    let in_reach = (on_left_sill || on_foundry)
                        && suit.grounded()
                        && suit.motion.position.distance_to(foundry.position)
                            <= super::super::foundry::FOUNDRY_REACH_RANGE - 0.15;
                    if in_reach {
                        if suit.relative_speed.abs() > 0.14 {
                            return Some(neutral());
                        }
                        let cycle = self.cycle_cooldown == 0;
                        if cycle {
                            self.cycle_cooldown = 4;
                        }
                        return Some(pack_action(
                            SurfaceSortieAction::default(),
                            false,
                            SurfaceMiningAction {
                                aim: Vec2::ZERO,
                                held: false,
                                cycle,
                            },
                        ));
                    }
                    let err = stand_x - here.x;
                    let in_vent = !on_left_sill
                        && here.x > -0.35
                        && here.x < 0.40
                        && here.y < SILL_TOP + half_h + 0.28;
                    let gap_hop = !on_left_sill
                        && !on_foundry
                        && here.x < -4.25
                        && here.x > fx - FOUNDRY_HALF.x - 0.55
                        && here.y < SILL_TOP + half_h + 0.28;
                    let brake = !suit.grounded() && vy < -2.2;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.0).clamp(-0.55, 0.55),
                            primary_held: self
                                .jump_if(in_vent || gap_hop || brake, suit.grounded()),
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
                    let over_shifted_foundry = shifted_foundry
                        && here.x < fx + FOUNDRY_HALF.x + 0.55
                        && here.y < SILL_TOP + 0.45 + half_h;
                    let brake = state.combat_enabled()
                        && (windy || shifted_foundry)
                        && !suit.grounded()
                        && vy < -2.2;
                    let need_lift = in_vent
                        || over_front_pier
                        || over_rear_pier
                        || over_shifted_foundry
                        || brake;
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
                if suit.swimming {
                    // Flooded quarry pit or adjacent lake: jetpack upward out
                    // of the water toward dry shore instead of treading water.
                    let shore_x = if (stand_x - here.x).abs() < 1.2 {
                        (fx - FOUNDRY_HALF.x - 0.65).min(-6.8)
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
                let stand_tol = if self.stage_ticks > 350 { 0.85 } else { 0.36 };
                let too_close_to_foundry =
                    protect_foundry_footing && here.x > fx - FOUNDRY_HALF.x - 0.42;
                if !suit.grounded() || on_foundry || too_close_to_foundry || err.abs() > stand_tol {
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
                    let f_right = fx + FOUNDRY_HALF.x;
                    let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                    let gap_hop = !on_foundry
                        && ((here.x > -4.85 && here.x < -4.15)
                            || (shifted_foundry
                                && here.x > f_right - 0.15
                                && here.x < f_right + 0.65))
                        && here.y < SILL_TOP + half_h + 0.28;
                    let on_turret = suit
                        .support
                        .is_some_and(|s| s.collider.entity == ids.defense_turret);
                    let over_turret = !on_turret
                        && err.abs() > 0.55
                        && obs.turret.is_some_and(|t| {
                            let t_loc = to_local(t.position);
                            (t_loc.x - here.x) * err > -0.20
                                && (here.x - t_loc.x).abs() < 0.68
                                && here.y < t_loc.y + 0.45 + half_h
                        });
                    let in_notch = !on_foundry
                        && here.x > -4.68
                        && here.x < -4.28
                        && here.y < SILL_TOP + half_h + 0.14;
                    let hop_out = suit.grounded() && err.abs() > 0.32 && here.y < -0.45;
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
                            horizontal: if in_notch {
                                0.0
                            } else {
                                (err * 2.0).clamp(-0.55, 0.55)
                            },
                            primary_held: self.jump_if(
                                gap_hop || over_turret || hop_out || stuck_hop || brake_landing,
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
                let feed_limit = if state.combat_enabled() {
                    STAGE_TICKS_LIMIT + 5600
                } else {
                    STAGE_TICKS_LIMIT + 2400
                };
                if self.stage_ticks > feed_limit {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                if let Some(g) = holding {
                    let is_ore = heavy.feedstock.iter().any(|p| {
                        solid(*p) == g.collider && heavy.ore_boulders.contains(&p.body.entity)
                    }) || state
                        .world
                        .terrain
                        .salvage
                        .ingots
                        .contains_key(&g.collider.entity);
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
                let Some((boulder, boulder_loc)) = quarry_ore_boulder(state, player, recipe) else {
                    if homeworld_salvage_target(state, player, recipe).is_some() {
                        self.enter(FoundryStage::SalvageWreck(recipe));
                    } else {
                        self.enter(FoundryStage::MineOreFor(recipe));
                    }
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
                let (fx, ft) = foundry_hearth_pose(state, player);
                let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                let f_left = fx - FOUNDRY_HALF.x;
                let f_right = fx + FOUNDRY_HALF.x;
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let harsh_quarry = state.combat_enabled() && windy;
                let against_foundry_wall = boulder_loc.y < ft + 0.08
                    && boulder_loc.x >= f_left - if harsh_quarry { 0.88 } else { 0.57 }
                    && boulder_loc.x <= f_left + 0.25;
                let on_top_margin = if shifted_foundry { -0.04 } else { 0.10 };
                let base_dir: f32 = if boulder_loc.y >= ft + on_top_margin
                    && boulder_loc.x >= f_left - 0.10
                    && boulder_loc.x <= f_right + 0.10
                {
                    if boulder_loc.x <= fx + 0.30 {
                        1.0
                    } else {
                        -1.0
                    }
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
                let flip_period = if harsh_quarry { 320 } else { 700 };
                let approach_dir =
                    if !against_foundry_wall && (self.stage_ticks / flip_period) % 2 == 1 {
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
                if suit.swimming {
                    let shore_x = if (boulder_loc.x - here.x).abs() < 1.2 {
                        (f_left - 0.55).min(-6.8)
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
                    let on_turret = suit
                        .support
                        .is_some_and(|s| s.collider.entity == ids.defense_turret);
                    let over_turret = !on_turret
                        && err.abs() > 0.55
                        && obs.turret.is_some_and(|t| {
                            let t_loc = to_local(t.position);
                            (t_loc.x - here.x) * err > -0.20
                                && (here.x - t_loc.x).abs() < 0.68
                                && here.y < t_loc.y + 0.45 + half_h
                        });
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_out {
                                0.0
                            } else {
                                (err * 2.2).clamp(-0.50, 0.50)
                            },
                            primary_held: self.jump_if(
                                lift_target || over_turret || brake_landing,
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
                if !foundry.ore_ready && !ore_on_foundry_hearth(state, player, recipe) {
                    self.enter(Self::foundry_stage_for(state, player, foundry, recipe));
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                // Stand cleanly on LEFT_SILL (`-4.05 m` entry target, wide
                // `-4.24..=-3.55` hold hysteresis) when FOUNDRY is near its
                // nominal slot, or right beside a shifted FOUNDRY (`fx + 1.45`)
                // so the pilot always stays inside `FOUNDRY_REACH_RANGE` and
                // clear of all casting molds.
                let (fx, ft) = foundry_hearth_pose(state, player);
                let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                let stand_x = if shifted_foundry {
                    fx + 1.45
                } else {
                    SMELT_STAND_X
                };
                let err = stand_x - here.x;
                let in_smelt_zone = if shifted_foundry {
                    suit.grounded()
                        && !on_foundry
                        && (here.x - stand_x).abs() <= if foundry.smelting { 0.42 } else { 0.26 }
                } else if foundry.smelting {
                    on_left_sill && (-4.24..=-3.55).contains(&here.x)
                } else {
                    on_left_sill && (-4.18..=-3.82).contains(&here.x)
                };
                if in_smelt_zone {
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    // If the foundry mold is set to another recipe, tap Y / T
                    // while standing beside the hearth to cycle to `recipe`.
                    if foundry.active_recipe != Some(recipe) {
                        let cycle = self.cycle_cooldown == 0;
                        if cycle {
                            self.cycle_cooldown = 4;
                        }
                        return Some(pack_action(
                            SurfaceSortieAction::default(),
                            false,
                            SurfaceMiningAction {
                                aim: Vec2::ZERO,
                                held: false,
                                cycle,
                            },
                        ));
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
                // If reactive fortification preempted a right-side stage (e.g.
                // ExcavateTrench or SalvageTank on RIGHT_SILL or GANTRY_DECK),
                // navigate cleanly leftward over the booster, deck, vent, and
                // bolted piers back to LEFT_SILL (`-4.05 m`).
                if state.combat_enabled() && here.x > 0.35 {
                    if suit.grounded() && here.x > 2.05 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let over_booster = here.x > 0.40 && here.x < 2.25;
                    let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
                    let brake = !suit.grounded() && vy < -2.2;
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
                if state.combat_enabled()
                    && (on_deck
                        || (obs.deck_bolted && here.x > -3.55 && here.y > gantry_top - 0.15))
                {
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
                if state.combat_enabled() && here.x > -3.40 {
                    let in_vent = !on_left_sill
                        && here.x > -0.35
                        && here.x < 0.40
                        && here.y < SILL_TOP + half_h + 0.28;
                    let over_front_pier = obs.piers[0].is_some()
                        && here.x > -1.45
                        && here.x < -0.35
                        && here.y < 1.08 + half_h;
                    let over_rear_pier = obs.piers[1].is_some()
                        && here.x > -3.35
                        && here.x < -2.18
                        && here.y < 1.08 + half_h;
                    // Hop over loose raid-dislodged hardware (e.g. HeavyTank
                    // knocked into the vent slot) blocking leftward walking.
                    let blocked_on_sill = suit.grounded()
                        && suit.relative_speed.abs() < 0.08
                        && energy >= 0.45
                        && self.stage_ticks > 20;
                    let brake = !suit.grounded() && vy < -2.2;
                    let need_lift =
                        in_vent || over_front_pier || over_rear_pier || blocked_on_sill || brake;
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
                // Climb out of any quarry pit left of FOUNDRY, hop cleanly over
                // the staged ore boulder on FOUNDRY (and any deployed turret),
                // and cross the 34 cm gap.
                let f_left = fx - FOUNDRY_HALF.x;
                if suit.grounded() && here.x < f_left + 0.05 && energy < 0.65 {
                    return Some(neutral());
                }
                let climb_out = here.x < f_left + 0.05 && here.y < ft + 0.55 + half_h;
                let climbing_pit = here.x < f_left + 0.05 && here.y < ft + 0.25 + half_h;
                let over_turret = obs.turret.is_some_and(|t| {
                    let t_loc = to_local(t.position);
                    (here.x - t_loc.x).abs() < 0.72 && here.y < t_loc.y + 0.45 + half_h
                });
                let over_boulder = here.x < fx + 0.45 && here.x > f_left - 0.20;
                let gap_hop = !on_left_sill
                    && !shifted_foundry
                    && here.x > -4.85
                    && here.x < -4.15
                    && here.y < SILL_TOP + half_h + 0.28;
                let in_notch = !on_left_sill
                    && !shifted_foundry
                    && here.x > -4.68
                    && here.x < -4.28
                    && here.y < SILL_TOP + half_h + 0.14;
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let brake_landing = state.combat_enabled()
                    && (windy || shifted_foundry)
                    && !suit.grounded()
                    && vy < -2.2;
                let need_lift = climb_out
                    || over_turret
                    || (over_boulder && here.y < ft + 0.65 + half_h)
                    || gap_hop
                    || brake_landing;
                let vx = rel_vel.dot(pad_right);
                let horizontal = if climbing_pit || in_notch {
                    0.0
                } else if recipe == FoundryRecipe::StarshipCore
                    && !suit.grounded()
                    && here.x >= -4.20
                {
                    (-vx * 1.1).clamp(-0.55, 0.25)
                } else {
                    (err * 2.0).clamp(-0.52, 0.52)
                };
                Some(pack_action(
                    SurfaceSortieAction {
                        horizontal,
                        primary_held: self.jump_if(need_lift, suit.grounded()),
                        ..Default::default()
                    },
                    false,
                    SurfaceMiningAction::default(),
                ))
            }

            FoundryStage::PlaceTurret => {
                if obs.turret.is_some_and(|t| t.anchored) {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                let Some(turret) = heavy.turret.as_ref() else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                let Some(turret_pose) = state.world.physics.world.motion(turret.body.body) else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                if self.stage_ticks > STAGE_TICKS_LIMIT * 2 {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                let turret_collider = solid(turret.body);
                let turret_loc = to_local(turret_pose.position);
                let turret_rel_vel = turret_pose.linear_velocity
                    - motion::point_velocity(frame, turret_pose.position);
                let local_up = (turret_pose.position - frame.position).normalized();
                let turret_flat =
                    defense::DefenseTurret::flat_mount_offset(turret_pose.angle, local_up)
                        .is_some();
                let touching_foundry = state
                    .world
                    .physics
                    .world
                    .surface_contacts(turret_collider)
                    .any(|c| c.collider.entity == ids.foundry);
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                let (fx, ft) = foundry_hearth_pose(state, player);
                let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                let (f_left, f_right) = if shifted_foundry {
                    (fx - FOUNDRY_HALF.x, fx + FOUNDRY_HALF.x)
                } else {
                    (-6.35, -4.65)
                };
                let apron_max_x = if !obs.deck_bolted && surface_radius >= 55.0 {
                    // On flatter large planets where `TrussDeck` casts inside
                    // `[fx - 2.10, fx + 1.00]`, keep pre-deck turrets strictly
                    // left of the mold (`fx - 2.10 - TURRET_HALF.x = fx - 2.36`)
                    // so wind can never seat a turret inside `bed_clear`.
                    (fx - 2.36).min(-7.86)
                } else if shifted_foundry {
                    (f_left - 0.13).min(-6.48)
                } else {
                    -6.48
                };
                let apron_min_x = if shifted_foundry { -12.50 } else { -11.50 };
                let seated_on_apron = !touching_foundry
                    && (apron_min_x..=apron_max_x).contains(&turret_loc.x)
                    && turret_flat;

                // 1. Turret is already flat on intact planetary bedrock left of
                //    FOUNDRY: release grip, stand grounded & calm within 1.40 m,
                //    and hold J / RB for 1.0 s to bolt turret_pin.
                if seated_on_apron {
                    if holding.is_some() {
                        return Some(release_grip(self));
                    }
                    if suit.support.is_some_and(|s| s.collider == turret_collider) {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: -0.45,
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let dist = suit.motion.position.distance_to(turret_pose.position);
                    if dist <= 1.50 {
                        if !suit.grounded()
                            || suit.relative_speed.abs() > 0.16
                            || turret_rel_vel.length() > 0.26
                        {
                            return Some(neutral());
                        }
                        return Some(pack_action(
                            SurfaceSortieAction::default(),
                            true,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let stand_x = if here.x <= turret_loc.x && here.y >= turret_loc.y - 0.35 {
                        turret_loc.x - 0.58
                    } else if turret_loc.x >= f_left - 0.90 {
                        f_left + 0.20
                    } else {
                        (turret_loc.x + 0.68).clamp(-11.80, f_left + 0.35)
                    };
                    let err = stand_x - here.x;
                    let climb_pit = here.y < turret_loc.y - 0.35;
                    let over_turret = (turret_loc.x - here.x) * err > 0.0
                        && (here.x - turret_loc.x).abs() < 0.72
                        && here.y < turret_loc.y + 0.55 + half_h;
                    let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
                    let over_foundry_right = shifted_foundry
                        && !on_foundry
                        && err < -0.15
                        && here.x > f_right - 0.10
                        && here.x < f_right + 0.65
                        && here.y < ft + half_h + 0.24;
                    let wall_blocked = state.combat_enabled()
                        && suit.grounded()
                        && err.abs() > 0.35
                        && suit.relative_speed.abs() < 0.14
                        && self.stage_ticks > 300;
                    let step_up = climb_pit
                        || over_turret
                        || over_foundry_right
                        || wall_blocked
                        || (!on_foundry
                            && here.x > -4.85
                            && here.x < -3.95
                            && here.y < SILL_TOP + half_h + 0.26);
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climb_pit && here.y < turret_loc.y - 0.45 {
                                0.0
                            } else {
                                (err * 2.0).clamp(-0.48, 0.48)
                            },
                            primary_held: self.jump_if(step_up, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // 2. Holding the 72 kg DefenseTurret (gripped from its LEFT
                //    face, facing RIGHT): use canonical Carry to hop cleanly
                //    leftward so the trailing turret sets down squarely onto
                //    the intact bedrock apron (`-6.92 m` on compact curved
                //    worlds, `-7.95 m` on flatter large worlds clear of
                //    `TrussDeck`'s `[-7.60, -4.50]` casting volume).
                if let Some(g) = holding {
                    if g.collider != turret_collider {
                        return Some(release_grip(self));
                    }
                    let base_tx = turret_target_x(surface_radius);
                    let left_offset = (FOUNDRY_X - FOUNDRY_HALF.x - base_tx).max(0.57);
                    let target_x = (f_left - left_offset).min(base_tx);
                    let release_x = (target_x + 0.28).min(f_left - 0.29);
                    let walk_left_x = (target_x + 0.24).min(f_left - 0.33);
                    let rock_y = -(target_x * target_x) / (2.0 * surface_radius);
                    if !touching_foundry
                        && turret_loc.x <= release_x
                        && turret_loc.x >= -12.40
                        && (suit.grounded() || turret_loc.y <= rock_y + 0.95)
                        && turret_rel_vel.length() <= 0.60
                        && suit.relative_speed.abs() <= 0.35
                        && self.grip_cooldown == 0
                    {
                        return Some(release_grip(self));
                    }
                    if suit.grounded()
                        && !on_foundry
                        && (touching_foundry || turret_loc.x > walk_left_x)
                        && here.x <= f_left - 0.05
                    {
                        self.carry = None;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: -0.42,
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let hop = self.carry.get_or_insert_with(|| {
                        if turret_loc.x < -12.40 {
                            let tx = (target_x - 1.28).max(-11.0);
                            CarryHop {
                                carry: Carry::over_ledge((here.x - tx).min(-0.65)),
                                target_x: tx,
                                base_y: rock_y + half_h,
                                lip_x: tx - 0.40,
                                lip_boost: 0.90,
                                to_foundry: true,
                                cleared: false,
                            }
                        } else {
                            let tx = target_x - 0.56;
                            let from_right_of_foundry = here.x > f_right - 0.20;
                            // Stepping leftward off the foundry hearth onto
                            // lower bedrock needs no tall upward `over_ledge`
                            // climb; `Carry::default()` launches at 70% charge
                            // instead of stalling at 99% under incoming raid fire.
                            let carry = if state.combat_enabled() && !from_right_of_foundry {
                                Carry::default()
                            } else {
                                Carry::over_ledge((here.x - tx).max(0.65))
                            };
                            CarryHop {
                                carry,
                                target_x: tx,
                                base_y: rock_y + half_h,
                                lip_x: (f_left - 0.10).min(-6.45),
                                lip_boost: if from_right_of_foundry { 0.72 } else { 0.36 },
                                to_foundry: false,
                                cleared: false,
                            }
                        }
                    });
                    let crossed = if hop.to_foundry {
                        here.x >= hop.lip_x
                    } else {
                        here.x <= hop.lip_x
                    };
                    if crossed {
                        hop.cleared = true;
                    }
                    let ty = if hop.cleared {
                        hop.base_y
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = pad_origin + pad_right * hop.target_x + pad_up * ty;
                    let goal_vel = motion::point_velocity(frame, goal_pos);
                    let Some(pack) = body.jetpack() else {
                        return Some(neutral());
                    };
                    let ctrl = hop.carry.control(
                        &suit,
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
                    if suit.grounded()
                        && hop.carry.launched()
                        && self.stage_ticks.is_multiple_of(25)
                    {
                        self.carry = None;
                    }
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ctrl.walk,
                            primary_held: ctrl.jump_held,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // 3. Not holding turret: first navigate back from RIGHT_SILL,
                //    GANTRY_DECK, or bolted piers toward the turret's bay when
                //    the turret sits left of the pad (or well left of the pilot).
                if here.x > 0.35 && turret_loc.x < here.x - 0.85 {
                    if suit.grounded() && here.x > 2.05 && energy < 0.85 {
                        return Some(neutral());
                    }
                    let over_booster = here.x > 0.40 && here.x < 2.25;
                    let climbing = over_booster && here.y < 1.75 + half_h && here.x > 1.85;
                    let brake = !suit.grounded()
                        && (here.x <= 0.35
                            || (state.combat_enabled() && (windy || shifted_foundry)))
                        && vy < -2.2;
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
                if (on_deck || (obs.deck_bolted && here.x > -3.55 && here.y > gantry_top - 0.15))
                    && turret_loc.x < -3.65
                {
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
                if here.x > -4.15 && turret_loc.x < -4.25 {
                    let in_vent = !on_left_sill
                        && here.x > -0.35
                        && here.x < 0.40
                        && here.y < SILL_TOP + half_h + 0.28;
                    let over_front_pier = obs.piers[0].is_some()
                        && here.x > -1.45
                        && here.x < -0.35
                        && here.y < 1.08 + half_h;
                    let over_rear_pier = obs.piers[1].is_some()
                        && here.x > -3.35
                        && here.x < -2.18
                        && here.y < 1.08 + half_h;
                    let brake = state.combat_enabled()
                        && (windy || shifted_foundry)
                        && !suit.grounded()
                        && vy < -2.2;
                    let need_lift = in_vent || over_front_pier || over_rear_pier || brake;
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

                // Step off if standing on the turret itself, then approach from
                // the LEFT (`turret_loc.x - 0.54`, facing RIGHT `+1.0`) so we
                // stay clear of the `-4.65..-4.31` notch and trail the 72 kg
                // turret cleanly behind our hand during the leftward hop.
                if suit.support.is_some_and(|s| s.collider == turret_collider) {
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: -0.45,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let approach_x = (turret_loc.x - 0.54).clamp(-12.50, 2.40);
                if here.x > turret_loc.x - 0.18 {
                    // Pilot is right of turret (e.g., on LEFT_SILL): hop cleanly
                    // across the gap and over the turret to its left side.
                    if suit.grounded() && here.x > turret_loc.x + 0.45 && energy < 0.65 {
                        return Some(neutral());
                    }
                    let climbing =
                        here.x > turret_loc.x + 0.30 && here.y < turret_loc.y + 0.65 + half_h;
                    let need_lift = here.y < turret_loc.y + 0.85 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing { 0.0 } else { -0.52 },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let over_notch_right = err > 0.0
                        && here.x > -4.85
                        && here.x < -4.15
                        && here.y < SILL_TOP + half_h + 0.24;
                    let over_pier_right = err > 0.0
                        && ((obs.piers[1].is_some()
                            && here.x > -3.45
                            && here.x < -2.30
                            && here.y < 1.08 + half_h)
                            || (obs.piers[0].is_some()
                                && here.x > -1.55
                                && here.x < -0.45
                                && here.y < 1.08 + half_h));
                    let step_up = here.y < turret_loc.y - 0.15 + half_h
                        || (here.x < f_left + 0.10 && err > 0.0 && here.y < ft + half_h + 0.18)
                        || over_notch_right
                        || over_pier_right;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.0).clamp(-0.46, 0.46),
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
                if state.heavy_grip_ready_for(player, turret_collider) && self.grip_cooldown == 0 {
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

            FoundryStage::AirliftCore => {
                if obs.core_mounted {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                let Some(core) = heavy.starship_core else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                let Some(core_pose) = state.world.physics.world.motion(core.body) else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                if obs.core_on_gantry && holding.is_none() {
                    self.enter(FoundryStage::MountCore);
                    return Some(neutral());
                }
                if self.stage_ticks > STAGE_TICKS_LIMIT * 2 {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                let core_collider = solid(core);
                let core_loc = to_local(core_pose.position);
                if let Some(g) = holding {
                    if g.collider != core_collider {
                        return Some(release_grip(self));
                    }
                    // Already landed on the empty gantry deck: release cleanly
                    // and enter MountCore.
                    if on_deck && core_loc.x >= -3.15 && core_loc.x <= -0.50 {
                        if suit.relative_speed.abs() <= 0.30 {
                            self.enter(FoundryStage::MountCore);
                            return Some(release_grip(self));
                        }
                        return Some(neutral());
                    }
                    // Under an overhead `FoundryCanopy`, ferry the 45 kg core
                    // across the 34 cm gap onto `LEFT_SILL` (`-3.75 m`) first so
                    // the vertical climb onto `GANTRY_DECK` clears the canopy eaves.
                    let hop = self.carry.get_or_insert_with(|| {
                        if obs.canopy.is_some() && here.x < -4.35 {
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
                                to_foundry: false,
                                cleared: !in_gap,
                            }
                        } else {
                            let tx = -2.15;
                            let launch_x = if here.x < -4.35 {
                                (here.x + 0.55).min(-4.65)
                            } else {
                                -4.05
                            };
                            CarryHop {
                                carry: Carry::over_ledge((launch_x - tx).min(-1.0)),
                                target_x: tx,
                                base_y: gantry_top + half_h,
                                lip_x: -3.23,
                                lip_boost: 0.78,
                                to_foundry: false,
                                cleared: false,
                            }
                        }
                    });
                    if here.x >= hop.lip_x || here.y >= hop.base_y + 0.42 {
                        hop.cleared = true;
                    }
                    let target_y = if hop.cleared {
                        hop.base_y
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = pad_origin + pad_right * hop.target_x + pad_up * target_y;
                    let goal_vel = motion::point_velocity(frame, goal_pos);
                    let Some(pack) = body.jetpack() else {
                        return Some(neutral());
                    };
                    let ctrl = hop.carry.control(
                        &suit,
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
                    if suit.grounded()
                        && !on_deck
                        && hop.carry.launched()
                        && self.stage_ticks % 25 == 0
                    {
                        self.carry = None;
                    }
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ctrl.walk,
                            primary_held: ctrl.jump_held,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // Walk to the left side of the freshly cast 45 kg StarshipCore
                // on FOUNDRY hearth and grip it facing right.
                let approach_x = core_loc.x - 0.52;
                if here.x > core_loc.x - 0.20 && here.x < core_loc.x + 1.65 {
                    if suit.grounded() && here.x > core_loc.x + 0.45 && energy < 0.65 {
                        return Some(neutral());
                    }
                    let climbing =
                        here.x > core_loc.x + 0.30 && here.y < core_loc.y + 0.65 + half_h;
                    let need_lift = here.y < core_loc.y + 0.85 + half_h;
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
                let err = approach_x - here.x;
                if err.abs() > 0.14 {
                    let step_up = here.y < core_loc.y - 0.15 + half_h
                        || (here.x < -6.25 && err > 0.0 && here.y < SILL_TOP + half_h + 0.18)
                        || (here.x > -4.85 && here.x < -4.15 && here.y < SILL_TOP + half_h + 0.18);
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
                if state.heavy_grip_ready_for(player, core_collider) && self.grip_cooldown == 0 {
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

            FoundryStage::MountCore => {
                if obs.core_mounted {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                }
                let Some(core) = heavy.starship_core else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                let Some(core_pose) = state.world.physics.world.motion(core.body) else {
                    self.advance_to_next_missing(state);
                    return Some(neutral());
                };
                if self.stage_ticks > STAGE_TICKS_LIMIT * 2 {
                    if !self.try_repair_resume(state) {
                        self.stage = FoundryStage::Stopped;
                    }
                    return Some(neutral());
                }
                let core_collider = solid(core);
                let core_loc = to_local(core_pose.position);
                let tank_loc = to_local(obs.tank.position);
                let tank_x = tank_loc.x;
                let tank_top_y = tank_loc.y + TankSpec::HEAVY.half.x;
                let core_seated_y = tank_top_y + STARSHIP_CORE_HALF.y;
                let core_up = Vec2::Y.rotate_radians(core_pose.angle).dot(pad_up);
                let core_right = Vec2::X.rotate_radians(core_pose.angle).dot(pad_up);
                let core_flat = core_up.abs() >= 0.96 || core_right.abs() >= 0.96;
                let core_rel_v =
                    core_pose.linear_velocity - motion::point_velocity(frame, core_pose.position);
                let core_vx = core_rel_v.dot(pad_right);

                let core_centered_on_tank = (core_loc.x - tank_x).abs() <= 0.055
                    && (core_loc.y - core_seated_y).abs() <= 0.05
                    && core_flat;

                // 1. Core is seated flush atop HeavyTank: stand on the right
                //    edge of GANTRY_DECK facing right and bolt core_clamp.
                if core_centered_on_tank {
                    if holding.is_some() {
                        return Some(release_grip(self));
                    }
                    let stand_x = -0.64;
                    let err = stand_x - here.x;
                    if !on_deck {
                        // Return onto the empty gantry deck cleanly.
                        let climbing = here.y < gantry_top + half_h + 0.12;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: (err * 1.8).clamp(-0.45, 0.45),
                                primary_held: self.jump_if(climbing, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    if err.abs() > 0.14 {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: (err * 2.2).clamp(-0.35, 0.35),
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
                    if suit.relative_speed.abs() > 0.14 {
                        return Some(neutral());
                    }
                    return Some(pack_action(
                        SurfaceSortieAction::default(),
                        true,
                        SurfaceMiningAction::default(),
                    ));
                }

                // 2. If the core fell off the left side back down to the
                //    foundry/sill level, return to AirliftCore cleanly so any
                //    overhead FoundryCanopy eaves are cleared before climbing.
                if core_loc.x < -3.45 && core_loc.y < gantry_top - 0.15 {
                    self.enter(FoundryStage::AirliftCore);
                    return Some(neutral());
                }

                // 3. Holding the 45 kg StarshipCore: walk near HeavyTank on
                //    GANTRY_DECK, then use canonical `Carry` to lift it cleanly
                //    ~16 cm above HeavyTank's flat top flange without tearing
                //    the grip loose, center over `tank_x`, and release.
                if let Some(g) = holding {
                    if g.collider != core_collider
                        || (state.combat_enabled()
                            && here.x >= tank_x - 1.35
                            && core_loc.x < here.x - 0.08
                            && core_loc.x < tank_x - 0.20)
                    {
                        return Some(release_grip(self));
                    }
                    // Walk right along empty GANTRY_DECK until positioned
                    // ~1.25 m left of HeavyTank (well clear of HeavyTank's
                    // -0.28 m left wall) before initiating Carry lift.
                    if on_deck && self.carry.is_none() && here.x < tank_x - 1.25 {
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: 0.42,
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let dx = tank_x - core_loc.x;
                    // Drop cleanly only when calm and dead-center right over
                    // HeavyTank's flat top flange so the core lands squarely
                    // inside payload_clamp_fit's ±6.5 cm alignment band.
                    if dx.abs() <= 0.04
                        && core_loc.y >= core_seated_y - 0.02
                        && core_loc.y <= core_seated_y + 0.18
                        && core_vx.abs() <= 0.25
                        && self.grip_cooldown == 0
                    {
                        return Some(release_grip(self));
                    }
                    let load_offset = (core_loc.x - here.x).clamp(0.22, 0.56);
                    let hop = self.carry.get_or_insert_with(|| {
                        let tx = (tank_x - load_offset).clamp(-0.92, -0.34);
                        let launch_x = here.x.min(-0.85);
                        CarryHop {
                            carry: Carry::over_ledge((launch_x - tx).min(-0.40)),
                            target_x: tx,
                            base_y: core_seated_y + 0.34,
                            lip_x: tank_x - 0.56,
                            lip_boost: 0.32,
                            to_foundry: false,
                            cleared: false,
                        }
                    });
                    if core_loc.y >= core_seated_y + 0.18 || here.x >= hop.lip_x {
                        hop.cleared = true;
                    }
                    let target_x = if hop.cleared {
                        (tank_x - load_offset).clamp(-0.92, -0.30)
                    } else {
                        hop.target_x
                    };
                    let target_y = if hop.cleared {
                        if dx.abs() <= 0.12 {
                            core_seated_y + 0.14
                        } else {
                            hop.base_y
                        }
                    } else {
                        hop.base_y + hop.lip_boost
                    };
                    let goal_pos = pad_origin + pad_right * target_x + pad_up * target_y;
                    let goal_vel = motion::point_velocity(frame, goal_pos);
                    let Some(pack) = body.jetpack() else {
                        return Some(neutral());
                    };
                    let ctrl = hop.carry.control(
                        &suit,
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
                    if suit.grounded()
                        && hop.carry.launched()
                        && self.stage_ticks.is_multiple_of(25)
                    {
                        self.carry = None;
                    }
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: ctrl.walk,
                            primary_held: ctrl.jump_held,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }

                // 4. Not holding StarshipCore: step off if standing on top of
                //    the core itself, then approach it on GANTRY_DECK (or hop
                //    up if it rests off-center atop HeavyTank / RIGHT_SILL)
                //    and grip it cleanly.
                if suit.support.is_some_and(|s| s.collider == core_collider) {
                    let step_dir = if core_loc.x < -2.40 { 1.0 } else { -1.0 };
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: 0.45 * step_dir,
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if !on_deck && core_loc.x <= -0.25 && core_loc.y >= gantry_top {
                    // Climb back onto GANTRY_DECK from the left or right,
                    // staying below any FoundryCanopy eaves (`-4.15 m`) until
                    // clear on `LEFT_SILL` (`-3.85 m`) before climbing vertically
                    // over the `-3.38 m` gantry lip.
                    if here.x < -4.15 {
                        let err = -3.85 - here.x;
                        let in_notch = !on_foundry
                            && here.x > -4.72
                            && here.x < -4.25
                            && here.y < SILL_TOP + half_h + 0.28;
                        let need_lift = in_notch || here.y < SILL_TOP + half_h + 0.16;
                        return Some(pack_action(
                            SurfaceSortieAction {
                                horizontal: if in_notch && here.y < SILL_TOP + half_h + 0.08 {
                                    0.0
                                } else {
                                    (err * 2.0).clamp(-0.50, 0.50)
                                },
                                primary_held: self.jump_if(need_lift, suit.grounded()),
                                ..Default::default()
                            },
                            false,
                            SurfaceMiningAction::default(),
                        ));
                    }
                    let target_x = (core_loc.x - 0.50).clamp(-3.10, -0.75);
                    let err = target_x - here.x;
                    let climbing_lip = here.x < -3.42 && here.y < gantry_top + half_h + 0.12;
                    let need_lift = here.y < gantry_top + half_h + 0.28;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: if climbing_lip {
                                0.0
                            } else {
                                (err * 1.8).clamp(-0.50, 0.50)
                            },
                            primary_held: self.jump_if(need_lift, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                let on_tank_top =
                    core_loc.y >= tank_top_y - 0.04 && (core_loc.x - tank_x).abs() < 0.45;
                let approach_side = if core_loc.x > tank_x + 0.25 {
                    1.0
                } else {
                    -1.0
                };
                let approach_x = (core_loc.x + approach_side * 0.52).clamp(-3.20, 2.55);
                let want_facing = -approach_side;
                let err = approach_x - here.x;
                let windy = state.planet_winds().get(planet).copied().unwrap_or(0) != 0;
                if (!(state.combat_enabled() && (windy || self.stage_ticks > 600))
                    || pilot.facing * want_facing > 0.0
                    || core_loc.x < -2.55)
                    && state.heavy_grip_ready_for(player, core_collider)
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
                if on_tank_top && err.abs() <= 0.30 {
                    // Hop slightly so the suit hand rises above HeavyTank's lip
                    // to re-grip an off-center core resting on top of the tank.
                    let need_hop = here.y < core_loc.y + 0.05;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 1.8).clamp(-0.35, 0.35),
                            primary_held: self.jump_if(need_hop, suit.grounded()),
                            ..Default::default()
                        },
                        false,
                        SurfaceMiningAction::default(),
                    ));
                }
                if err.abs() > 0.14 {
                    let over_core = (here.x - core_loc.x) * approach_side < -0.10
                        && (here.x - core_loc.x).abs() < 0.70;
                    let hop = over_core && here.y < core_loc.y + 0.55 + half_h;
                    return Some(pack_action(
                        SurfaceSortieAction {
                            horizontal: (err * 2.2).clamp(-0.45, 0.45),
                            primary_held: self.jump_if(hop, suit.grounded()),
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
                if state.heavy_grip_ready_for(player, core_collider) && self.grip_cooldown == 0 {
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
                        horizontal: 0.22 * want_facing,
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
        let (fx, foundry_top) = foundry_hearth_pose(state, player);
        let shifted_foundry = (fx - FOUNDRY_X).abs() > 0.35;
        let (f_left, f_right) = if shifted_foundry {
            (fx - FOUNDRY_HALF.x, fx + FOUNDRY_HALF.x)
        } else {
            (-6.35, -4.65)
        };
        let (hearth_min_x, hearth_max_x, walk_min_x, walk_max_x) = if shifted_foundry {
            (f_left + 0.05, f_right - 0.05, f_left + 0.13, f_right - 0.13)
        } else {
            (-6.30, -4.70, -6.22, -4.78)
        };
        let y_margin = if shifted_foundry { 0.14 } else { 0.08 };
        let boulder_margin = if shifted_foundry { -0.04 } else { 0.08 };
        let on_hearth_area = on_foundry
            || (suit.grounded()
                && here.x >= hearth_min_x
                && here.x <= hearth_max_x
                && here.y >= foundry_top + half_h - y_margin);
        if on_hearth_area && boulder_loc.y >= foundry_top + boulder_margin {
            let err = fx - boulder_loc.x;
            if err.abs() > 0.35 && here.x >= walk_min_x && here.x <= walk_max_x {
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
        let windy = state.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
        let deep_retry = windy || shifted_foundry || self.stage_ticks > 600;
        let hop = self.carry.get_or_insert_with(|| {
            // In multi-boulder combat quarries (7+ boulders mined), the entire
            // strip from `-9.5 m..-6.6 m` can be excavated pit. Only take an
            // intermediate quarry-rim stop when an intact high rim actually
            // exists ahead (or when > 4.3 m left of FOUNDRY); otherwise climb
            // straight onto the level `FOUNDRY` hearth in one clean hop.
            let pit_cutoff_x = if shifted_foundry { fx - 3.10 } else { -8.60 };
            let intermediate_rim = if here.x < pit_cutoff_x {
                let rim_min_x = if shifted_foundry { fx - 2.70 } else { -8.20 };
                let rim_max_x = if shifted_foundry {
                    f_left - 0.90
                } else {
                    -7.25
                };
                let candidate = if state.combat_enabled() {
                    (here.x + 1.15).min(rim_max_x)
                } else {
                    (here.x + 1.15).clamp(rim_min_x, rim_max_x)
                };
                let gy = if state.combat_enabled() {
                    ground_y(candidate)
                } else {
                    surface_y(candidate)
                };
                if !state.combat_enabled()
                    || !deep_retry
                    || here.x < fx - 4.30
                    || gy >= surface_y(candidate) - 0.45
                {
                    Some((candidate, gy))
                } else {
                    None
                }
            } else {
                None
            };
            let (tx_min, tx_max, direct_launch_max, direct_lip_x, over_lip_x) = if shifted_foundry {
                (
                    f_left + 0.20,
                    f_right - 0.20,
                    f_left - 0.50,
                    f_left + 0.10,
                    f_right - 0.10,
                )
            } else {
                (-6.15, -4.85, -6.85, -6.25, -4.75)
            };
            if let Some((tx, gy)) = intermediate_rim {
                // Stage 1: climb vertically until the hanging boulder itself
                // clears the intact rim height, then arc onto a nearby upper
                // bench well clear of FOUNDRY's left steel wall.
                let base_y = gy + half_h;
                let lip_boost = if state.combat_enabled() && (deep_retry || base_y - here.y > 1.2) {
                    if self.stage_ticks > 900 { 0.15 } else { 0.35 }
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
            } else if here.x > f_right {
                // Boulder overshot right of FOUNDRY (onto LEFT_SILL or open
                // rock): hop cleanly back leftward onto FOUNDRY's hearth deck.
                let tx = (fx - load_offset).clamp(tx_min, tx_max);
                CarryHop {
                    carry: Carry::default(),
                    target_x: tx,
                    base_y: foundry_top + half_h,
                    lip_x: over_lip_x,
                    lip_boost: 0.35,
                    to_foundry: true,
                    cleared: false,
                }
            } else {
                // Direct vertical-first hop onto FOUNDRY: hold vertical ascent
                // until clear of FOUNDRY's steel hearth edge.
                let tx = (fx - load_offset).clamp(tx_min, tx_max);
                let base_y = foundry_top + half_h;
                // `Carry::over_ledge` already adds `+Carry::RISE` (1.5 m), so
                // trim extra `lip_boost` when climbing out of a deep multi-boulder
                // quarry pit to stay cleanly inside one jetpack tank's energy.
                let lip_boost = if state.combat_enabled() && deep_retry && base_y - here.y > 1.2 {
                    0.30
                } else {
                    0.85
                };
                let launch_x = here.x.min(direct_launch_max);
                let side = (launch_x - tx).min(-0.85);
                CarryHop {
                    carry: Carry::over_ledge(side),
                    target_x: tx,
                    base_y,
                    lip_x: direct_lip_x,
                    lip_boost,
                    to_foundry: true,
                    cleared: false,
                }
            }
        });
        let crossed_lip = if hop.lip_x > fx {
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
            && here.x >= f_left + 0.10
            && here.x <= f_right - 0.10
            && here.y <= foundry_top + half_h + 0.25
            && boulder_loc.x >= f_left + 0.15
            && boulder_loc.x <= f_right - 0.15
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
        let suit_right = Vec2::new(suit.up.y, -suit.up.x);
        let frame_walk = if state.combat_enabled() {
            (goal_vel - pack.reference_velocity).dot(suit_right)
                / engine_rapier::spaceling::jetpack::AIR_SPEED
        } else {
            0.0
        };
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
        } else if launched && !suit.grounded() && facing > 0.0 && ctrl.walk > frame_walk {
            let cap = if boulder_loc.x < here.x + 0.15 {
                0.15
            } else {
                0.42
            };
            ctrl.walk.min((frame_walk + cap).clamp(-1.0, 1.0))
        } else {
            ctrl.walk
        };
        if !launched
            && !on_foundry
            && suit.grounded()
            && suit.energy >= 0.99
            && (suit.relative_speed.abs() > 0.25 || self.stage_ticks >= 900)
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
        // In live Planetary Start matches, if a 75 kg ore boulder snags inside
        // a deep quarry pocket and pins the pilot grounded after Carry's 1-tick
        // takeoff impulse, briefly sustain jetpack lift to pop free cleanly.
        let unstick_pit = state.combat_enabled()
            && launched
            && suit.grounded()
            && !on_foundry
            && here.x < -8.40
            && suit.energy >= 0.70;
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
            primary_held: (ctrl.jump_held || unstick_pit) && !load_stretched,
            ..Default::default()
        })
    }
}

/// Live pad-local `(center_x, top_y)` of the player's Field Foundry hearth
/// (tracks unbolted foundry drift on sloped/windy small planets).
fn foundry_hearth_pose(state: &SurfaceSortieState, player: usize) -> (f32, f32) {
    if !state.combat_enabled() {
        return (FOUNDRY_X, SILL_TOP);
    }
    let Some(heavy) = state.world.terrain.heavy_launch(player) else {
        return (FOUNDRY_X, SILL_TOP);
    };
    let Some(foundry) = heavy.foundry.as_ref() else {
        return (FOUNDRY_X, SILL_TOP);
    };
    let Some((pad_origin, pad_up, pad_right)) = state.heavy_pad_pose_for(player) else {
        return (FOUNDRY_X, SILL_TOP);
    };
    state
        .world
        .physics
        .world
        .motion(foundry.hearth.timber.body)
        .map_or((FOUNDRY_X, SILL_TOP), |m| {
            let d = m.position - pad_origin;
            let fx = d.dot(pad_right);
            if (fx - FOUNDRY_X).abs() > 0.35 {
                (fx, d.dot(pad_up) + FOUNDRY_HALF.y)
            } else {
                (FOUNDRY_X, SILL_TOP)
            }
        })
}

/// Find a nearby cuttable battlefield wreck or spent booster on `player`'s
/// homeworld pad in Planetary Start whose alloy yield can contribute to `recipe`.
fn homeworld_salvage_target(
    state: &SurfaceSortieState,
    player: usize,
    recipe: FoundryRecipe,
) -> Option<(PhysicsId, Vec2, super::super::salvage::SalvageTargetKind)> {
    if !state.combat_enabled() {
        return None;
    }
    let heavy = state.world.terrain.heavy_launch(player)?;
    let foundry = heavy.foundry.as_ref()?;
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
    let hearth_pos = state
        .world
        .physics
        .world
        .motion(foundry.hearth.timber.body)?
        .position;
    let crucible = hearth_pos + pad_up * (FOUNDRY_HALF.y + 0.22);
    let staged = state.staged_hopper_salvage_mass(crucible);
    let min_yield =
        if staged + super::super::salvage::SALVAGE_PLATE_MASS + 1e-5 >= recipe.output_mass() {
            super::super::salvage::SALVAGE_PLATE_MASS
        } else {
            recipe.output_mass()
        };
    let (id, pos, kind) =
        state.nearest_cuttable_salvage_on_planet(heavy.planet, hearth_pos, 14.0, min_yield)?;
    let lx = (pos - pad_origin).dot(pad_right);
    (-16.0..=3.0).contains(&lx).then_some((id, pos, kind))
}

/// Return true if enough mined golden ore or salvaged alloy ingot(s) are
/// already atop the foundry hearth for `recipe` (even while settling over the
/// first few ticks after touchdown).
fn ore_on_foundry_hearth(state: &SurfaceSortieState, player: usize, recipe: FoundryRecipe) -> bool {
    let Some(heavy) = state.world.terrain.heavy_launch(player) else {
        return false;
    };
    let Some((pad_origin, pad_up, pad_right)) = state.heavy_pad_pose_for(player) else {
        return false;
    };
    let (fx, foundry_top) = foundry_hearth_pose(state, player);
    let y_off = if (fx - FOUNDRY_X).abs() > 0.35 {
        -0.04
    } else {
        0.08
    };
    let world = &state.world.physics.world;
    let has_ore = heavy.feedstock.iter().any(|&piece| {
        heavy.ore_boulders.contains(&piece.body.entity)
            && world.motion(piece.body).is_some_and(|m| {
                let d = m.position - pad_origin;
                let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                (loc.x - fx).abs() <= 0.78 && loc.y >= foundry_top + y_off
            })
    });
    if has_ore {
        return true;
    }
    let salvage_mass: f32 = state
        .world
        .terrain
        .salvage
        .ingots
        .values()
        .filter_map(|ingot| {
            let m = world.motion(ingot.piece.body)?;
            let d = m.position - pad_origin;
            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
            ((loc.x - fx).abs() <= 0.78 && loc.y >= foundry_top + y_off).then_some(ingot.mass)
        })
        .sum();
    salvage_mass + 1e-5 >= recipe.output_mass()
}

/// Return the nearest live mined golden ore boulder or qualifying salvaged
/// alloy ingot resting off the foundry hearth (and off the gantry deck),
/// ready to be fed into the crucible.
fn quarry_ore_boulder(
    state: &SurfaceSortieState,
    player: usize,
    recipe: FoundryRecipe,
) -> Option<(LooseWood, Vec2)> {
    let heavy = state.world.terrain.heavy_launch(player)?;
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(player)?;
    let (fx, foundry_top) = foundry_hearth_pose(state, player);
    let y_off = if (fx - FOUNDRY_X).abs() > 0.35 {
        -0.04
    } else {
        0.08
    };
    let max_x = if state.combat_enabled() {
        -3.45
    } else {
        f32::INFINITY
    };
    let world = &state.world.physics.world;
    let min_x = if heavy.turret.is_some() { -22.5 } else { -16.5 };

    // Prefer a loose qualifying salvaged alloy ingot on the homeworld pad in
    // Planetary Start before walking farther into the ore quarry.
    if state.combat_enabled()
        && let Some(foundry) = heavy.foundry.as_ref()
        && let Some(hearth_pose) = world.motion(foundry.hearth.timber.body)
    {
        let crucible = hearth_pose.position + pad_up * (FOUNDRY_HALF.y + 0.22);
        let staged = state.staged_hopper_salvage_mass(crucible);
        let min_mass = (recipe.output_mass() - staged).max(0.025);
        let salvage_pick = state
            .world
            .terrain
            .salvage
            .ingots
            .values()
            .filter(|ingot| {
                ingot.mass + 1e-5 >= min_mass && world.joints_on(ingot.piece.body).next().is_none()
            })
            .filter_map(|ingot| {
                let pos = world.motion(ingot.piece.body)?.position;
                if pos.distance_to(crucible) <= super::super::foundry::FOUNDRY_HOPPER_RANGE {
                    return None;
                }
                let d = pos - pad_origin;
                let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                let on_foundry = (loc.x - fx).abs() <= 0.78 && loc.y >= foundry_top + y_off;
                let on_deck = loc.x >= -3.45 && loc.y >= 0.85;
                (!on_foundry && !on_deck && loc.x >= min_x && loc.x <= max_x)
                    .then_some((ingot.piece, loc))
            })
            .max_by(|(a, la), (b, lb)| {
                la.x.total_cmp(&lb.x)
                    .then_with(|| b.body.entity.cmp(&a.body.entity))
            });
        if salvage_pick.is_some() {
            return salvage_pick;
        }
    }

    let planet_center = state.planet_frame(heavy.planet).position;
    let can_mine_fresh =
        state.combat_enabled() && state.nearest_surface_ore_cell_for(player).is_some();
    heavy
        .feedstock
        .iter()
        .filter(|piece| heavy.ore_boulders.contains(&piece.body.entity))
        .filter_map(|&piece| {
            let pos = world.motion(piece.body)?.position;
            let d = pos - pad_origin;
            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
            let on_foundry = (loc.x - fx).abs() <= 0.78 && loc.y >= foundry_top + y_off;
            let on_deck = loc.x >= -3.45 && loc.y >= 0.85;
            let radial_depth = (heavy.surface_radius - (pos - planet_center).length()).max(0.0);
            let too_deep = can_mine_fresh && radial_depth > 5.0;
            (!on_foundry && !on_deck && !too_deep && loc.x >= min_x && loc.x <= max_x)
                .then_some((piece, loc))
        })
        .max_by(|(a, la), (b, lb)| {
            la.x.total_cmp(&lb.x)
                .then_with(|| b.body.entity.cmp(&a.body.entity))
        })
}
