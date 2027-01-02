use super::*;
use engine_agent::c3_ship_host::{C3ShipHost, c3_combat_enabled_from_env};
use engine_core::planning::Work;
use scenario_spacewars::{
    MAX_SPACEWARS_SEATS, SideId,
    surface_sortie::{
        ForwardOutpostBuilder, ForwardOutpostStage, FoundryLauncher, FoundryStage, IsruRescueStage,
        PilotLocation, RendezvousStage, ScratchPadStage,
        live_planning::{FlagSurveyPlanner, LiveObjectivePlanner},
        match_rules::MatchRoster,
    },
};
use spacewars_ai::mission_evaluation::{DEFAULT_WORK, FlagValueShadow, MissionEvaluator};
use spacewars_ai::mission_learned_transfer::LearnedTransferHost;
use spacewars_ai::mission_policy::{MissionBot, MissionPolicy, MissionRecoveryProfile};
use std::time::Instant;

const OBSERVATION_WORK: Work = Work {
    graph: DEFAULT_WORK.graph,
    physics_queries: 384,
};

#[cfg(test)]
mod atmosphere_trials;
#[cfg(test)]
pub(super) mod base_trip;
#[cfg(test)]
mod guidance_approach;
#[cfg(test)]
mod guidance_census;
#[cfg(test)]
mod guidance_match;
#[cfg(test)]
mod guidance_perception;
#[cfg(test)]
mod guidance_training_cost;
#[cfg(test)]
mod guidance_worlds;
#[cfg(test)]
mod guidance_worlds_parity;
#[cfg(test)]
mod learned_transfer_matches;
mod profiling;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
pub(super) mod tank_trip;
mod worker;

pub(crate) const MATCH_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(1),
    controls_help: concat!(
        "Pad   Left/right, A thrust/jump, Down brake/grip, B board/exit, Up flag.\n",
        "Hold A in air for jetpack. RB cruise, RT/LB laser/mine, X missile, Y cut size.\n",
        "P1    A/D move, Space thrust/jump, S brake/grip, X board/exit, F flag.\n",
        "J cruise, E laser/mine, K missile, T cut size. Aim with right stick or P1 arrows.\n",
        "P2    Num 4/6 move, 8 thrust/jump, 5 brake/grip, 2 board/exit, Insert flag.\n",
        "PageDown cruise/size, End laser/mine, Home missile. Release after transfers.\n",
        "Land on both feet. Hold Up / F (P2 Insert) 3s to claim or stand 8s to rebuild on owned ground.\n",
        "Enemy ground forces block claims. Bases take 30s. Walk in to heal (1 energy/HP).\n",
        "After healing, a base builds one tank for 50 minerals and 25 energy (20s).\n",
        "Board your finished tank. Left reverses, right drives forward. Release to coast.\n",
        "Pan left/right, up/down for power. Hold cruise to use steering and thrust/brake.\n",
        "Either fire button shoots. Brake, then exit to leave the tank on guard.\n",
        "Ship/tank ejection protects for 3s. Pilot death ends the round."
    ),
    create: create_match,
    ..ARENA_REGISTRATION
};

pub(crate) const PLANETARY_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-planetary",
    controls_help: concat!(
        "Spacewars Planetary Start: every pilot begins stranded on foot atop an unbolted\n",
        "Field Foundry on their own orbiting planet with zero pre-placed ship in orbit.\n",
        "Anchor foundry & rail sills (J / RB, 1s), claim planet (F / D-pad Up, 3s),\n",
        "quarry golden ORE (E / RT), smelt gantry & 45 kg tank (T / Y cycles mold),\n",
        "dig the blast trench, fuel, bolt the 45 kg Starship Core, ignite, and press X / B in space!\n",
        "Pad: A jump/jetpack, Down grip/unlatch, Up claim, RB tool/smelt, RT mine, Y cycle, X fire, B deploy.\n",
        "P1:  A/D move, Space jump/jetpack, S grip/unlatch, F claim, J tool/smelt, E mine, T cycle, K fire, X deploy."
    ),
    create: create_planetary_match,
    ..ARENA_REGISTRATION
};

fn is_material_match_registration(id: &str) -> bool {
    id == MATCH_REGISTRATION.id || id == PLANETARY_REGISTRATION.id
}

/// Removes any pre-sensed or held actions belonging to `seat` while leaving
/// the rest of the tick intact (live planners reject double-advance).
pub(super) fn strip_seat_actions(actions: &mut Vec<Action>, seat: usize) {
    actions.retain(|action| {
        if SurfaceSortieAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
            || SurfaceFlightAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
            || SurfaceWingAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
            || SurfaceWeaponAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
            || SurfaceTankAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
            || SurfaceMiningAction::decode(action).is_some_and(|(owner, _)| owner == seat)
            || SurfaceImpactAction::decode(action).is_some_and(|(owner, _)| owner.index() == seat)
        {
            return false;
        }
        true
    });
}

fn foundry_stage_summary(stage: FoundryStage) -> &'static str {
    match stage {
        FoundryStage::ClaimHomeworld => "Claim Homeworld",
        FoundryStage::AnchorFoundry => "Anchor Foundry",
        FoundryStage::AnchorLeftSill => "Anchor Left Sill",
        FoundryStage::SalvageWreck(_) => "Salvage Wreck",
        FoundryStage::MineOreFor(
            scenario_spacewars::surface_sortie::FoundryRecipe::FoundryCanopy
            | scenario_spacewars::surface_sortie::FoundryRecipe::DefenseTurret,
        ) => "Mine Defense Ore",
        FoundryStage::MineOreFor(_) => "Mine Ore",
        FoundryStage::FeedFoundryFor(
            scenario_spacewars::surface_sortie::FoundryRecipe::FoundryCanopy
            | scenario_spacewars::surface_sortie::FoundryRecipe::DefenseTurret,
        ) => "Feed Defense Ore",
        FoundryStage::FeedFoundryFor(_) => "Feed Foundry",
        FoundryStage::Smelt(scenario_spacewars::surface_sortie::FoundryRecipe::FoundryCanopy) => {
            "Forge Blast Canopy"
        }
        FoundryStage::Smelt(scenario_spacewars::surface_sortie::FoundryRecipe::DefenseTurret) => {
            "Forge Defense Turret"
        }
        FoundryStage::Smelt(_) => "Smelt Hardware",
        FoundryStage::PlaceTurret => "Deploy Defense Turret",
        FoundryStage::Erect(ScratchPadStage::AnchorRightSill) => "Anchor Right Sill",
        FoundryStage::Erect(ScratchPadStage::PlaceFrontPier | ScratchPadStage::BoltFrontPier) => {
            "Erect Front Pier"
        }
        FoundryStage::Erect(ScratchPadStage::PlaceRearPier | ScratchPadStage::BoltRearPier) => {
            "Erect Rear Pier"
        }
        FoundryStage::Erect(ScratchPadStage::LaunchDeck | ScratchPadStage::BoltDeck) => {
            "Erect Truss Deck"
        }
        FoundryStage::Erect(_) => "Erect Gantry",
        FoundryStage::AirliftCore => "Airlift Starship Core",
        FoundryStage::MountCore => "Mount Starship Core",
        FoundryStage::HandOff(IsruRescueStage::ExcavateTrench) => "Mine Blast Trench",
        FoundryStage::HandOff(IsruRescueStage::SalvageTank) => "Airlift Tank",
        FoundryStage::HandOff(IsruRescueStage::MineOre) => "Mine Fuel Ore",
        FoundryStage::HandOff(IsruRescueStage::HaulOre) => "Haul Fuel Ore",
        FoundryStage::HandOff(IsruRescueStage::StageBehindSled) => "Stage Launch",
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Assemble(_))) => {
            "Assemble & Fuel"
        }
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::WaitWindow)) => {
            "Launch Window"
        }
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::GravityTurn)) => {
            "Orbital Ascent"
        }
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Coast)) => {
            "Coast to Apogee"
        }
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(
            RendezvousStage::Separate | RendezvousStage::EvaApproach,
        )) => "Orbital EVA",
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::BoardShip)) => {
            "Board Starship"
        }
        FoundryStage::HandOff(_) => "Orbital Launch",
        FoundryStage::Stopped => "Standby",
    }
}

fn forward_outpost_stage_summary(stage: ForwardOutpostStage) -> &'static str {
    match stage {
        ForwardOutpostStage::DeployFoundry => "Deploy Foundry",
        ForwardOutpostStage::SalvageWreck => "Salvage Wreck",
        ForwardOutpostStage::MineOre => "Mine Ore",
        ForwardOutpostStage::HaulOre => "Haul Ore",
        ForwardOutpostStage::SmeltTurret => "Smelt Turret",
        ForwardOutpostStage::DeployTurret => "Deploy Turret",
        ForwardOutpostStage::SmeltCanopy => "Smelt Canopy",
        ForwardOutpostStage::SmeltMinerals => "Smelt Minerals",
        ForwardOutpostStage::BoardShip => "Board Ship",
        ForwardOutpostStage::Done => "Standby",
    }
}

pub(crate) const TRAVEL_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-travel",
    controls_help: "Two-planet playtest: P1 human, P2 mission bot. Both start beside different neutral planets. The bot chooses another unowned planet, takes off, travels there, lands, exits, claims, boards and departs before choosing again. Once both planets are owned it patrols and fights; losing ownership creates a new objective. Ship loss delegates to the same pod and rebuilding controls. Watch its destination and current task. A/Space thrusts or jumps; left/right turns or walks; Down/S brakes; B/X exits or boards. Hold RB/J for swept cruise. RT/LB or E fires the laser aboard and mines on foot; gamepad X or K launches a missile. On foot, right stick aims, Y/T changes cut size, and holding A in the air uses the jetpack. Stand still to claim or rebuild. Settings adjust asteroid arrivals and strength across both planets; Off gives a quiet route trial. Start/Esc pauses; R restarts. This controlled experiment has no match victory screen; pods and spacelings remain invulnerable. Select spacewars-terrain-travel-duel to watch two mission bots.",
    create: create_human,
    ..TERRAIN_REGISTRATION
};
pub(crate) const TRAVEL_DUEL_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-travel-duel",
    controls_help: TRAVEL_REGISTRATION.controls_help,
    create: create_duel,
    ..TRAVEL_REGISTRATION
};

pub(crate) const ARENA_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-arena",
    capabilities: ScenarioCapabilities {
        game_over: true,
        ..TRAVEL_REGISTRATION.capabilities
    },
    controls_help: "Generated three-planet arena: P1 human, P2 mission bot. The launch seed reproduces planet sizes, spacing and motion. Land, exit and raise a flag where you stand; destroying its footing returns ownership to neutral. A government tank guards the planet where no one starts, fires at both players and blocks claims there. The bot chooses destinations, captures on foot, boards and travels onward. A/Space thrusts or jumps; left/right turns or walks; Down/S brakes; B/X exits or boards. Hold RB/J for swept cruise. RT/LB or E fires the laser aboard and mines on foot; gamepad X or K launches a missile. On foot, right stick aims, Y/T changes cut size, and holding A in the air uses the jetpack. Stand still on owned ground to rebuild after losing your ship. Hold A+B+Down for three seconds to scuttle a stranded full ship. Settings adjust asteroid arrivals and strength across all three planets. Start/Esc pauses; R restarts the same seed. Ship and pod hulls absorb damage without harming the occupant. The pod is weaker than a full ship; losing it releases the pilot with their existing health and motion. Pilot health persists through boarding, ejection and rebuilding without healing, and boarding never repairs a pod. Ship loss ejects you with 3 seconds of protection; pod loss does not renew it. On foot, laser, missile, hard-impact and solar heat damage can kill the fragile pilot. Pilot death ends the round even with owned planets; simultaneous deaths draw. Losing your ship and flags alone does not eliminate you. Use Play again to restart the same seed. Select spacewars-terrain-arena-duel to watch two mission bots.",
    create: create_arena_human,
    ..TRAVEL_REGISTRATION
};
pub(crate) const ARENA_DUEL_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-terrain-arena-duel",
    create: create_arena_duel,
    ..ARENA_REGISTRATION
};

/// Client-local action ID for cycling the watched seat in all-bot single-view
/// spectator matches without passing synthetic gameplay controls into physics.
const SPECTATE_CYCLE_ACTION: u32 = 0x5355_00F0;

fn encode_spectate_cycle(delta: i8) -> Action {
    Action::scenario(SPECTATE_CYCLE_ACTION, vec![if delta >= 0 { 1 } else { 2 }])
}

fn decode_spectate_cycle(action: &Action) -> Option<i8> {
    let Action::Scenario { kind, payload } = action else {
        return None;
    };
    if *kind != SPECTATE_CYCLE_ACTION {
        return None;
    }
    match payload.as_slice() {
        [1] => Some(1),
        [2] => Some(-1),
        _ => None,
    }
}

/// Show a single full-screen seat view (following `spectate_seat` and its
/// spectate target if eliminated) when no explicit remote `local_views` are active.
struct MaterialMissionClientScenario {
    sortie: SurfaceSortieClientScenario,
    pilots: Vec<MissionBot>,
    planetary_launchers: [Option<FoundryLauncher>; MAX_SPACEWARS_SEATS],
    outpost_builders: [Option<ForwardOutpostBuilder>; MAX_SPACEWARS_SEATS],
    recovery_profiles: Vec<MissionRecoveryProfile>,
    bots: [bool; MAX_SPACEWARS_SEATS],
    registration: &'static ScenarioRegistration,
    seed: u64,
    profile: profiling::Profile,
    evaluation: MissionEvaluator,
    surveys: LiveObjectivePlanner,
    flag_surveys: Option<FlagSurveyPlanner>,
    flag_value_shadow: FlagValueShadow,
    /// Present when a seat's transfer and climb legs are flown by the
    /// learned stack.
    learned: Option<LearnedTransferHost>,
    /// Present when a seat is configured as [`SpacewarsController::C3ShipBot`],
    /// pairing `MissionBot`'s strategic [`ShipOrders`] with a unified C3 ship
    /// brain.
    c3_ship: Option<C3ShipHost>,
    /// The bots' part of the next update, when it was sensed ahead.
    sensed: Option<Sensed>,
    /// Player seats displayed on the host's own screen (empty = auto up to 2).
    local_views: Vec<usize>,
    /// Show a single full-screen seat view (following `spectate_seat` and its
    /// spectate target if eliminated) when no explicit remote `local_views` are active.
    single_view: bool,
    /// Watched seat index in single-view spectator mode (cycled via A/D, arrows, or LB/RB).
    spectate_seat: usize,
    /// Edge-detection latch for `(prev, next)` camera switch inputs in direct mode.
    spectate_prev_next: std::cell::Cell<(bool, bool)>,
    /// Optional remote-station display names for each seat's HUD and scoreboard.
    seat_labels: [Option<String>; MAX_SPACEWARS_SEATS],
}

/// What the bots sensed and decided for the update from `tick`, with that
/// part of the update's timings.
struct Sensed {
    tick: u64,
    actions: Vec<Action>,
    sample: profiling::Sample,
    elapsed: Duration,
    /// The bots' HUD labels as they stood before sensing, which pictures of
    /// `tick` keep showing.
    labels: [String; MAX_SPACEWARS_SEATS],
}

impl MaterialMissionClientScenario {
    fn controller_name(&self, seat: usize) -> &'static str {
        if !self.bots[seat] {
            "Human"
        } else if self
            .c3_ship
            .as_ref()
            .is_some_and(|host| host.seat_enabled(seat))
        {
            "C3 ship bot"
        } else if self.pilots[seat].learned_transfer() {
            "Learned flight bot v1"
        } else if self.recovery_profiles[seat]
            == MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1
        {
            "Recovery bot v1"
        } else {
            self.pilots[seat].policy().display_name()
        }
    }

    fn controller_display(&self, seat: usize) -> String {
        if let Some(label) = &self.seat_labels[seat] {
            return label.clone();
        }
        self.controller_name(seat).to_owned()
    }

    pub(super) fn spectate_single_view(&self) -> bool {
        let count = self.sortie.state.player_count();
        is_material_match_registration(self.registration.id)
            && self.local_views.is_empty()
            && count > 0
            && (self.single_view || (count > 2 && self.bots[..count].iter().all(|&b| b)))
    }

    pub(super) fn cycle_spectate_seat(&mut self, delta: i8) -> usize {
        let count = self.sortie.state.player_count();
        if count <= 1 || delta == 0 {
            self.spectate_seat = self.spectate_seat.min(count.saturating_sub(1));
            return self.spectate_seat;
        }
        let current = self.spectate_seat.min(count - 1);
        let current = self
            .sortie
            .state
            .spectate_target(current)
            .unwrap_or(current);
        let step = if delta > 0 { 1 } else { count - 1 };
        for offset in 1..=count {
            let candidate = (current + step * offset) % count;
            if self.sortie.state.spectate_target(candidate).is_none() {
                self.spectate_seat = candidate;
                return candidate;
            }
        }
        self.spectate_seat = (current + step) % count;
        self.spectate_seat
    }

    fn visible_seats(&self, seats: &[usize]) -> Vec<usize> {
        let count = self.sortie.state.player_count();
        if !seats.is_empty() {
            return seats
                .iter()
                .copied()
                .filter(|&seat| seat < count)
                .take(2)
                .collect();
        }
        if self.spectate_single_view() && count > 0 {
            return vec![self.spectate_seat.min(count - 1)];
        }
        if count <= 2 {
            return (0..count).collect();
        }
        // A station shows at most two views: local human seats first, then
        // remaining seats in order so a 3- or 4-seat match fills both panes.
        let mut chosen: Vec<usize> = (0..count)
            .filter(|&seat| !self.bots[seat])
            .take(2)
            .collect();
        for seat in 0..count {
            if chosen.len() >= 2 {
                break;
            }
            if !chosen.contains(&seat) {
                chosen.push(seat);
            }
        }
        chosen
    }

    fn append_controller_hud_for(
        &self,
        frames: &mut [RenderFrame],
        viewport: Viewport,
        seats: &[usize],
    ) {
        let visible = self.visible_seats(seats);
        let show_cam_hint = self.spectate_single_view() && self.sortie.state.player_count() > 1;
        let seat_count = self.sortie.state.player_count();
        for (pane_idx, viewer) in visible.into_iter().enumerate() {
            let seat = self.sortie.state.spectate_target(viewer).unwrap_or(viewer);
            let identity = if show_cam_hint {
                format!(
                    "{} · Cam P{}/{} (A/D · LB/RB)",
                    self.controller_display(seat),
                    seat + 1,
                    seat_count
                )
            } else {
                self.controller_display(seat)
            };
            super::hud::append_controller_identity(frames, viewport, pane_idx, &identity);
            if self.bots[seat] {
                let label = match &self.sensed {
                    Some(sensed) => sensed.labels[seat].clone(),
                    None => self.bot_label(seat),
                };
                pilot_hud_for(frames, pane_idx, &label);
            }
        }
    }

    pub(super) fn configure_remote_seats_inner(
        &mut self,
        local_views: Vec<usize>,
        seat_labels: [Option<String>; MAX_SPACEWARS_SEATS],
    ) {
        self.local_views = local_views;
        self.seat_labels = seat_labels;
    }

    pub(super) fn hand_seat_to_bot_inner(&mut self, seat: usize) -> bool {
        if seat >= self.pilots.len() || self.bots[seat] {
            return false;
        }
        self.bots[seat] = true;
        self.seat_labels[seat] = None;
        self.initialize_bot_controllers_for_seat(seat);
        // Leave any already-sensed tick intact: live planners reject being
        // advanced twice at the same tick, so the bot begins on the next tick.
        true
    }

    fn initialize_bot_controllers_for_seat(&mut self, seat: usize) {
        if !self.sortie.state.is_planetary_start() {
            return;
        }
        if self
            .sortie
            .state
            .heavy_launch(seat)
            .is_some_and(|obs| !obs.boarded && !obs.launch_phase_complete())
        {
            if self.planetary_launchers[seat].is_none() {
                let doctrine = self.pilots[seat].planetary_doctrine();
                self.planetary_launchers[seat] = self
                    .sortie
                    .state
                    .foundry_controller_for_with_doctrine(seat, doctrine);
            }
        } else if self.sortie.state.location(seat) == PilotLocation::OnFoot
            && self.outpost_builders[seat].is_none()
            && let Some(planet) = self
                .sortie
                .state
                .forward_outpost_deploy_observation(seat)
                .and_then(|d| d.planet)
                .or_else(|| {
                    let m = self.sortie.state.mission_observation(seat, None);
                    let p = m.local.combat.recovery.flight.pilot.planet.index;
                    m.outpost_opportunities
                        .iter()
                        .find(|opp| opp.planet == p)
                        .map(|opp| opp.planet)
                })
        {
            self.outpost_builders[seat] = self
                .sortie
                .state
                .forward_outpost_controller_for(seat, planet);
        }
    }

    pub(super) fn frames_for_seats(
        &self,
        viewport: Viewport,
        seats: &[usize],
        points: Option<&mut engine_common::RenderPointPool>,
        defer_retained: bool,
    ) -> Vec<RenderFrame> {
        let visible = self.visible_seats(seats);
        let mut frames = self.sortie.frames_for_seats_with_storage(
            viewport,
            &visible,
            true,
            points,
            defer_retained,
        );
        self.append_controller_hud_for(&mut frames, viewport, &visible);
        frames
    }

    fn bot_label(&self, seat: usize) -> String {
        if let Some(launcher) = self.planetary_launchers[seat] {
            if self.pilots.len() > 2 {
                return format!(
                    "Planetary · {} · {}",
                    launcher.doctrine().label(),
                    foundry_stage_summary(launcher.stage())
                );
            }
            return format!("Planetary · {}", foundry_stage_summary(launcher.stage()));
        }
        if let Some(builder) = self.outpost_builders[seat].as_ref() {
            return format!(
                "Outpost · {}",
                forward_outpost_stage_summary(builder.stage())
            );
        }
        let mut label = self.pilots[seat].label();
        if let Some(line) = self.c3_ship.as_ref().and_then(|host| host.label(seat)) {
            label = format!("{label} | {line}");
        } else if let Some(line) = self.learned.as_ref().and_then(|host| host.label(seat)) {
            label = format!("{label} | {line}");
        }
        label
    }

    /// Senses the bots' next update ahead of it, so that the update itself
    /// only steps the world. Nothing but an update changes what the bots
    /// read, so they decide as they would at the update, and pictures of the
    /// current tick show what they did before.
    pub(super) fn sense_ahead(&mut self) {
        if self.sensed.is_some() || self.is_game_over() {
            return;
        }
        let labels = std::array::from_fn(|seat| {
            if seat < self.pilots.len() && self.bots[seat] {
                self.bot_label(seat)
            } else {
                String::new()
            }
        });
        self.sensed = Some(Sensed {
            labels,
            ..self.sense()
        });
    }

    /// Reads each bot's sensors and decides its actions for the update from
    /// the current tick, then advances the live planners.
    fn sense(&mut self) -> Sensed {
        let started = Instant::now();
        let tick = self.sortie.state.tick();
        let mut sample = profiling::Sample::default();
        let mut actions = Vec::new();
        for seat in 0..self.pilots.len() {
            if !self.bots[seat]
                || self.sortie.has_active_c3_brain(seat)
                || self.sortie.has_active_director_lease(seat)
            {
                continue;
            }
            if self
                .sortie
                .state
                .observation(seat)
                .pilot_vitals
                .is_some_and(|v| !v.alive())
            {
                self.planetary_launchers[seat] = None;
                self.outpost_builders[seat] = None;
                continue;
            }
            if let Some(mut launcher) = self.planetary_launchers[seat] {
                if self
                    .sortie
                    .state
                    .heavy_launch(seat)
                    .is_none_or(|obs| obs.boarded || obs.launch_phase_complete())
                {
                    self.planetary_launchers[seat] = None;
                } else {
                    if let Some(seat_actions) = self.sortie.state.foundry_actions(&mut launcher) {
                        actions.extend(seat_actions);
                    }
                    if launcher.stage() == FoundryStage::Stopped
                        && self
                            .sortie
                            .state
                            .heavy_launch(seat)
                            .is_some_and(|obs| obs.launch_phase_complete())
                    {
                        self.planetary_launchers[seat] = None;
                    } else {
                        self.planetary_launchers[seat] = Some(launcher);
                        continue;
                    }
                }
            }
            if self.outpost_builders[seat].is_none()
                && self.sortie.state.is_planetary_start()
                && self.pilots[seat].telemetry().goal
                    == spacewars_ai::mission_pilot::MissionGoal::Colonize
                && let Some(sortie) = self.pilots[seat].telemetry().colonize
                && self.sortie.state.location(seat) == PilotLocation::OnFoot
            {
                self.outpost_builders[seat] = self
                    .sortie
                    .state
                    .forward_outpost_controller_for(seat, sortie.planet);
            }
            if let Some(mut builder) = self.outpost_builders[seat].take()
                && self.sortie.state.location(seat) == PilotLocation::OnFoot
                && !builder.is_done()
            {
                if let Some(seat_actions) = self.sortie.state.forward_outpost_actions(&mut builder)
                {
                    actions.extend(seat_actions);
                }
                if !builder.is_done() {
                    self.outpost_builders[seat] = Some(builder);
                    continue;
                }
            }
            let site = self.pilots[seat].site_request();
            let clock = Instant::now();
            let (mut o, intent) =
                if self.recovery_profiles[seat] != MissionRecoveryProfile::Standard {
                    let (o, intent, sensors, policy) = self.pilots[seat]
                        .decide_with_terrain_recovery_timed(
                            &mut self.sortie.state,
                            Default::default(),
                            &self.evaluation,
                        );
                    sample.sensors[seat] = sensors;
                    sample.policies[seat] = policy;
                    (o, intent)
                } else {
                    let o = self.sortie.state.mission_observation_with_cadence(
                        seat,
                        self.pilots[seat].sensor_request(),
                        Default::default(),
                    );
                    sample.sensors[seat] = clock.elapsed();
                    let clock = Instant::now();
                    let intent = self.pilots[seat].intent_with_evaluation(&o, &self.evaluation);
                    sample.policies[seat] = clock.elapsed();
                    (o, intent)
                };
            if let Some(c3_ship) = &mut self.c3_ship
                && c3_ship.seat_enabled(seat)
            {
                let clock = Instant::now();
                let orders = self.pilots[seat].ship_orders();
                actions.extend(c3_ship.actions(seat, &mut self.sortie.state, orders, intent));
                sample.policies[seat] += clock.elapsed();
            } else if let Some(learned) = &mut self.learned
                && self.pilots[seat].learned_transfer()
            {
                let clock = Instant::now();
                let leg = self.pilots[seat].flight_leg();
                actions.extend(learned.actions(seat, &mut self.sortie.state, leg, intent));
                sample.policies[seat] += clock.elapsed();
            } else {
                actions.extend(intent.encode(PlayerId::from_index(seat).unwrap()));
            }
            sample.seats[seat] = Some(profiling::Seat::read(&o, site));
            let clock = Instant::now();
            let request = self
                .evaluation
                .alternative_request(&o, self.pilots[seat].telemetry());
            self.surveys
                .observe_destination_cover(&self.sortie.state, seat, &mut o, request);
            self.evaluation.observe(&o, self.pilots[seat].telemetry());
            if let Some(flags) = &mut self.flag_surveys {
                let request = if self.pilots[seat].policy() == MissionPolicy::ValuePlanner {
                    self.evaluation
                        .flag_request(&o, self.pilots[seat].telemetry())
                } else {
                    None
                };
                flags.observe(&self.sortie.state, seat, &o, request);
                self.flag_value_shadow
                    .observe(&o, &self.evaluation, request, &flags.samples());
            }
            sample.planning += clock.elapsed();
        }
        let clock = Instant::now();
        let allocation = self.surveys.advance_with_state(&self.sortie.state).unwrap();
        let evaluated = self.evaluation.advance(
            self.sortie.state.tick(),
            Work {
                graph: OBSERVATION_WORK.graph - allocation.charged.graph,
                physics_queries: OBSERVATION_WORK.physics_queries
                    - allocation.charged.physics_queries,
            },
        );
        if let Some(flags) = &mut self.flag_surveys {
            let busy: Vec<_> = allocation
                .jobs
                .iter()
                .filter(|j| j.charged.physics_queries > 0)
                .map(|j| j.request.actor as usize)
                .collect();
            let remaining = Work {
                graph: OBSERVATION_WORK.graph - allocation.charged.graph - evaluated.graph,
                physics_queries: OBSERVATION_WORK.physics_queries
                    - allocation.charged.physics_queries,
            };
            let surveyed = flags.advance(&self.sortie.state, remaining, &busy).unwrap();
            self.flag_value_shadow.advance(
                self.sortie.state.tick(),
                Work {
                    graph: remaining.graph - surveyed.charged.graph,
                    physics_queries: 0,
                },
            );
        }
        sample.planning += clock.elapsed();
        Sensed {
            tick,
            actions,
            sample,
            elapsed: started.elapsed(),
            labels: Default::default(),
        }
    }
}
fn create(seed: u64, settings: &Settings, duel: bool, arena: bool) -> Box<dyn ClientScenario> {
    let registration = match (duel, arena) {
        (false, false) => &TRAVEL_REGISTRATION,
        (true, false) => &TRAVEL_DUEL_REGISTRATION,
        (false, true) => &ARENA_REGISTRATION,
        (true, true) => &ARENA_DUEL_REGISTRATION,
    };
    create_with_seats(
        seed,
        settings,
        [duel, true, false, false],
        arena,
        registration,
    )
}

/// The seats that the settings give to bots.
fn bot_seats(settings: &Settings) -> [bool; MAX_SPACEWARS_SEATS] {
    let setup = settings.spacewars.normalized();
    std::array::from_fn(|seat| {
        if seat >= setup.active_seat_count() {
            false
        } else {
            setup.controller(seat) != engine_common::SpacewarsController::Human
        }
    })
}

fn roster_from_settings(setup: &engine_common::SpacewarsSettings) -> MatchRoster {
    let setup = setup.normalized();
    let count = setup.active_seat_count();
    if count <= 2 {
        return MatchRoster::one_vs_one();
    }
    let sides: Vec<SideId> = (0..count)
        .map(|seat| {
            SideId::from_index(usize::from(setup.side(seat).saturating_sub(1)))
                .unwrap_or(SideId::SIDE_1)
        })
        .collect();
    MatchRoster::teams(&sides)
}

fn create_with_seats(
    seed: u64,
    settings: &Settings,
    bots: [bool; MAX_SPACEWARS_SEATS],
    arena: bool,
    registration: &'static ScenarioRegistration,
) -> Box<dyn ClientScenario> {
    let state = if arena {
        SurfaceSortieScenario::init_material_match(seed)
    } else {
        SurfaceSortieScenario::init_material_travel(seed, false)
    };
    Box::new(with_seats(state, seed, settings, bots, arena, registration))
}

/// A lab layout with the match's rules and controllers but no garrison, for
/// training and evaluation worlds, whose frozen sets have none. The launcher
/// offers only the standard layout.
#[cfg(test)]
fn create_layout_match(
    seed: u64,
    settings: &Settings,
    layout: scenario_spacewars::surface_sortie::mission::ArenaLayout,
) -> MaterialMissionClientScenario {
    with_seats(
        SurfaceSortieScenario::init_material_match_layout_without_garrison(seed, layout),
        seed,
        settings,
        bot_seats(settings),
        true,
        &MATCH_REGISTRATION,
    )
}

pub(super) fn tank_lab(
    state: SurfaceSortieState,
    seed: u64,
    settings: &Settings,
) -> Box<dyn ClientScenario> {
    let bots = bot_seats(settings);
    let seat_count = state.player_count();
    if !(0..seat_count).any(|seat| bots[seat]) {
        let mut scenario = SurfaceSortieClientScenario::new(state);
        scenario.tank_control_lab = true;
        scenario.starfield =
            super::starfield::Pinpoints::new(seed, settings.spacewars_match.starfield);
        return Box::new(scenario);
    }
    let mut host = with_seats(
        state,
        seed,
        settings,
        bots,
        false,
        &TANK_CONTROL_REGISTRATION,
    );
    host.sortie.tank_control_lab = true;
    for seat in (0..host.pilots.len()).filter(|&seat| bots[seat]) {
        let view = host.sortie.state.mission_observation(seat, None);
        if let Some(tank) = view.tanks.iter().find(|tank| tank.station.is_some()) {
            host.pilots[seat].request_tank_trip(tank.id);
        }
    }
    Box::new(host)
}

fn with_seats(
    mut state: SurfaceSortieState,
    seed: u64,
    settings: &Settings,
    mut bots: [bool; MAX_SPACEWARS_SEATS],
    arena: bool,
    registration: &'static ScenarioRegistration,
) -> MaterialMissionClientScenario {
    let seat_count = state.player_count();
    for seat in seat_count..MAX_SPACEWARS_SEATS {
        bots[seat] = false;
    }
    if arena {
        let seconds = settings.spacewars_match.normalized().time_limit_seconds;
        state.set_match_time_limit((seconds != 0).then(|| Duration::from_secs(seconds.into())));
    }
    // The lab has already selected its dirt and its two nearby tanks.
    let tank_lab = registration.id == TANK_CONTROL_REGISTRATION.id;
    if !tank_lab {
        state.set_asteroid_pressure(settings.material_combat.asteroids);
        if settings.material_combat.water && is_material_match_registration(registration.id) {
            state.enable_seeded_planet_water(seed);
            state.enable_water_cycle(settings.spacewars_match.climate);
        }
        if settings.material_combat.loose_dirt {
            state.enable_dirt_mode(settings.material_combat.dirt_mode);
        }
        let planetary_start = is_material_match_registration(registration.id)
            && (registration.id == PLANETARY_REGISTRATION.id
                || settings.spacewars_match.start == engine_common::MatchStart::Planetary);
        if planetary_start {
            let ok = state.enable_planetary_start();
            debug_assert!(ok, "Planetary Start must initialize on generated match");
        }
    }
    let uses_controllers = tank_lab || is_material_match_registration(registration.id);
    let setup = settings.spacewars.normalized();
    let controllers: Vec<_> = (0..seat_count).map(|seat| setup.controller(seat)).collect();
    let recovery_profiles: Vec<_> = controllers
        .iter()
        .map(|&controller| {
            if uses_controllers
                && matches!(
                    controller,
                    engine_common::SpacewarsController::RecoveryBot
                        | engine_common::SpacewarsController::LearnedFlightBot
                        | engine_common::SpacewarsController::C3ShipBot
                )
            {
                MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1
            } else {
                MissionRecoveryProfile::Standard
            }
        })
        .collect();
    // The learned flight bot is the recovery bot with its transfer and climb
    // legs flown by the retained v2 stack; the stack loads only when a seat
    // uses it.
    let learned_seats: Vec<bool> = controllers
        .iter()
        .map(|&controller| {
            uses_controllers && controller == engine_common::SpacewarsController::LearnedFlightBot
        })
        .collect();
    let c3_ship_seats: Vec<bool> = controllers
        .iter()
        .map(|&controller| {
            uses_controllers && controller == engine_common::SpacewarsController::C3ShipBot
        })
        .collect();
    let mut sortie = SurfaceSortieClientScenario::new(state);
    if arena || tank_lab {
        sortie.starfield =
            super::starfield::Pinpoints::new(seed, settings.spacewars_match.starfield);
    }
    let planetary_doctrines: [scenario_spacewars::surface_sortie::PlanetaryDoctrine;
        MAX_SPACEWARS_SEATS] = std::array::from_fn(|seat| {
        if seat < seat_count && sortie.state.is_planetary_start() {
            scenario_spacewars::surface_sortie::PlanetaryDoctrine::for_multi_seat(
                seed, seat, seat_count,
            )
        } else {
            scenario_spacewars::surface_sortie::PlanetaryDoctrine::Balanced
        }
    });
    let planetary_launchers = std::array::from_fn(|seat| {
        (seat < seat_count && bots[seat] && sortie.state.is_planetary_start())
            .then(|| {
                sortie
                    .state
                    .foundry_controller_for_with_doctrine(seat, planetary_doctrines[seat])
            })
            .flatten()
    });
    let c3_ship = c3_ship_seats.contains(&true).then(|| {
        let driver = crate::creature_brain_host::resolve_c3_ship_driver(
            settings.creature_brains.spacewars_ship_brain.as_deref(),
        );
        C3ShipHost::with_driver(
            &c3_ship_seats,
            &sortie.state,
            driver,
            None,
            c3_combat_enabled_from_env(),
        )
    });
    MaterialMissionClientScenario {
        sortie,
        bots,
        planetary_launchers,
        outpost_builders: std::array::from_fn(|_| None),
        registration,
        seed,
        profile: profiling::Profile::default(),
        evaluation: MissionEvaluator::new(seat_count),
        flag_value_shadow: FlagValueShadow::new(seat_count),
        surveys: LiveObjectivePlanner::new(seat_count, OBSERVATION_WORK),
        flag_surveys: controllers
            .iter()
            .any(|controller| {
                matches!(
                    controller,
                    engine_common::SpacewarsController::ValueBot
                        | engine_common::SpacewarsController::RecoveryBot
                )
            })
            .then(|| FlagSurveyPlanner::new(seat_count)),
        pilots: (0..seat_count)
            .map(|seat| {
                MissionBot::new(
                    if uses_controllers {
                        match controllers[seat] {
                            engine_common::SpacewarsController::PlannerBot => {
                                MissionPolicy::Planner
                            }
                            engine_common::SpacewarsController::DestinationBot => {
                                MissionPolicy::DestinationPlanner
                            }
                            engine_common::SpacewarsController::ValueBot
                            | engine_common::SpacewarsController::RecoveryBot
                            | engine_common::SpacewarsController::LearnedFlightBot
                            | engine_common::SpacewarsController::C3ShipBot => {
                                MissionPolicy::ValuePlanner
                            }
                            _ => MissionPolicy::Legacy,
                        }
                    } else {
                        MissionPolicy::Legacy
                    },
                    BrainReset {
                        actor: PlayerId::from_index(seat).unwrap(),
                        episode_seed: seed,
                    },
                )
                .with_recovery_profile(recovery_profiles[seat])
                .with_hunt_clearance_handoff(
                    recovery_profiles[seat]
                        == MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1,
                )
                .with_learned_transfer(learned_seats[seat])
                .with_planetary_doctrine(planetary_doctrines[seat])
            })
            .collect(),
        recovery_profiles,
        learned: learned_seats.contains(&true).then(|| {
            LearnedTransferHost::new(seat_count).expect("the retained learned flight stack")
        }),
        c3_ship,
        sensed: None,
        local_views: Vec::new(),
        single_view: is_material_match_registration(registration.id)
            && (setup.autostart_single_view
                || (seat_count > 2 && bots[..seat_count].iter().all(|&b| b))),
        spectate_seat: 0,
        spectate_prev_next: std::cell::Cell::new((false, false)),
        seat_labels: std::array::from_fn(|_| None),
    }
}

fn create_match(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    create_match_for(seed, settings, viewport, mode, asset, &MATCH_REGISTRATION)
}

fn create_planetary_match(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let mut planetary = settings.clone();
    planetary.spacewars_match.start = engine_common::MatchStart::Planetary;
    create_match_for(
        seed,
        &planetary,
        viewport,
        mode,
        asset,
        &PLANETARY_REGISTRATION,
    )
}

fn create_match_for(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    _: &ScenarioAsset,
    registration: &'static ScenarioRegistration,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let roster = roster_from_settings(&settings.spacewars);
    let mut state = if roster.is_standard_two_seat() {
        SurfaceSortieScenario::init_material_match(seed)
    } else {
        SurfaceSortieScenario::init_material_match_roster(seed, roster)
    };
    if settings.spacewars_match.atmospheres {
        state.enable_seeded_atmospheres(seed);
        if settings.spacewars_match.wind {
            state.enable_seeded_wind(seed);
            if settings.spacewars_match.storms {
                state.enable_seeded_storms(seed);
            }
        }
    }
    let mut scenario = with_seats(
        state,
        seed,
        settings,
        bot_seats(settings),
        true,
        registration,
    );
    if settings.spacewars_match.wildlife {
        scenario.sortie.state.enable_lake_wildlife();
    }
    if settings.spacewars_match.plants {
        let state = &mut scenario.sortie.state;
        let climate = settings.spacewars_match.climate;
        #[cfg(feature = "plant-qualification")]
        if std::env::var("SPACEWARS_PLANT_GRASS_ONLY").as_deref() == Ok("1") {
            state.enable_grass_control(climate);
        } else {
            state.enable_match_plants_with_climate(climate);
            state.enable_planetary_evergreens(seed);
        }
        #[cfg(not(feature = "plant-qualification"))]
        {
            state.enable_match_plants_with_climate(climate);
            state.enable_planetary_evergreens(seed);
        }
    }
    if mode == ScenarioStartMode::Live && worker::requested() {
        let worker =
            worker::MatchWorkerClientScenario::spawn(scenario, viewport).map_err(|error| {
                ScenarioCreateError::RuntimeInitialization {
                    name: registration.id,
                    detail: format!("could not start the simulation worker: {error}"),
                }
            })?;
        return Ok(Box::new(worker));
    }
    Ok(Box::new(scenario))
}
/// The normal match without its garrison, for tests that replay or compare
/// with matches that had none, or need every planet open to the bots.
#[cfg(test)]
fn create_match_without_garrison(
    seed: u64,
    settings: &Settings,
    _: Viewport,
    _: ScenarioStartMode,
    _: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(with_seats(
        SurfaceSortieScenario::init_material_match_without_garrison(seed),
        seed,
        settings,
        bot_seats(settings),
        true,
        &MATCH_REGISTRATION,
    )))
}
fn create_human(
    seed: u64,
    settings: &Settings,
    _: Viewport,
    _: ScenarioStartMode,
    _: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(create(seed, settings, false, false))
}
fn create_duel(
    seed: u64,
    settings: &Settings,
    _: Viewport,
    _: ScenarioStartMode,
    _: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(create(seed, settings, true, false))
}
fn create_arena_human(
    seed: u64,
    settings: &Settings,
    _: Viewport,
    _: ScenarioStartMode,
    _: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(create(seed, settings, false, true))
}
fn create_arena_duel(
    seed: u64,
    settings: &Settings,
    _: Viewport,
    _: ScenarioStartMode,
    _: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(create(seed, settings, true, true))
}
impl ClientScenario for MaterialMissionClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        self.registration
    }
    fn tick_model(&self) -> TickModel {
        self.sortie.tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        for delta in actions.iter().filter_map(decode_spectate_cycle) {
            self.cycle_spectate_seat(delta);
        }
        if dt.is_zero() || self.is_game_over() {
            return self.sortie.step(&[], dt);
        }
        // Sensing advances the bots and planners, so what was sensed ahead is
        // used, never sensed again.
        let sensed = match self.sensed.take() {
            Some(sensed) => {
                debug_assert_eq!(sensed.tick, self.sortie.state.tick());
                sensed
            }
            None => self.sense(),
        };
        let started = Instant::now();
        let mut sample = sensed.sample;
        // Keep human-sourced actions separate from MissionBot actions so human
        // override detection never misclassifies autonomous bots (N1).
        let human = human_seat_actions(actions, &self.bots);
        let clock = Instant::now();
        #[cfg(feature = "plant-qualification")]
        if self.registration.id == MATCH_REGISTRATION.id
            && self.seed == 42
            && self.sortie.state.player_count() == 2
            && matches!(self.sortie.state.tick(), 0 | 1800)
        {
            let state = &mut self.sortie.state;
            match (
                state.tick(),
                std::env::var("SPACEWARS_PLANT_CUT").as_deref(),
            ) {
                (0, Ok("recovery")) => state.queue_recovery_cut(),
                (1800, Ok("1")) => state.queue_qualification_cut(),
                _ => Ok(()),
            }
            .expect("plant qualification fixture");
        }
        let result = self
            .sortie
            .step_with_provenance(&human, &sensed.actions, dt);
        sample.scenario = clock.elapsed();
        sample.total = sensed.elapsed + started.elapsed();
        sample.world = self.sortie.state.last_step_metrics();
        sample.tick = self.sortie.state.tick();
        self.profile.record(sample);
        result
    }
    fn map_input(&self, input: &mut ClientInput, benchmark: bool) -> Vec<Action> {
        let mut actions = human_seat_actions(&self.sortie.map_input(input, benchmark), &self.bots);
        if self.spectate_single_view() {
            let (prev, next) = input.spectate_switch_held();
            let (was_prev, was_next) = self.spectate_prev_next.replace((prev, next));
            if next && !was_next {
                actions.push(encode_spectate_cycle(1));
            } else if prev && !was_prev {
                actions.push(encode_spectate_cycle(-1));
            }
        } else {
            self.spectate_prev_next.set((false, false));
        }
        actions
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.frames(viewport)
    }
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let visible = self.visible_seats(&self.local_views);
        let mut frames = self.sortie.frames_for_seats_with_storage_and_camera(
            viewport,
            &visible,
            true,
            None,
            false,
            camera_override,
        );
        self.append_controller_hud_for(&mut frames, viewport, &visible);
        frames
    }
    fn native_player_panes(
        &self,
        viewport: Viewport,
    ) -> Option<Vec<(engine_common::Camera2, Viewport)>> {
        Some(self.native_player_panes_inner(viewport))
    }
    fn render_frames_pooled(
        &self,
        viewport: Viewport,
        points: &mut engine_common::RenderPointPool,
    ) -> Option<Vec<RenderFrame>> {
        Some(self.frames_pooled(viewport, points, crate::gpu_scene::requested()))
    }
    fn frame_layout(&self) -> FrameLayout {
        self.sortie.frame_layout()
    }
    fn render_frames_reference(&self, viewport: Viewport) -> Option<Vec<RenderFrame>> {
        let visible = self.visible_seats(&self.local_views);
        let mut frames = self
            .sortie
            .frames_for_seats_with_storage(viewport, &visible, false, None, false);
        self.append_controller_hud_for(&mut frames, viewport, &visible);
        Some(frames)
    }
    fn is_game_over(&self) -> bool {
        self.sortie.state.match_outcome().is_some()
    }
    fn game_over_message(&self) -> Option<String> {
        self.sortie.state.match_result_message()
    }
    fn round_result(&self) -> Option<crate::scoreboard::RoundResult> {
        let round = self.sortie.state.match_observation()?;
        let outcome = round.outcome?;
        let seats = if let Some(roster) = &round.roster {
            (0..self.sortie.state.player_count())
                .map(|seat| {
                    let alive = self.sortie.state.player_hud(seat).mode != "DEAD";
                    crate::scoreboard::SeatRoundResult {
                        seat,
                        side: roster
                            .seat_sides
                            .get(seat)
                            .copied()
                            .unwrap_or_else(|| self.sortie.state.seat_side(seat)),
                        controller: self.controller_display(seat),
                        planets: roster.seat_planets.get(seat).copied().unwrap_or(0),
                        alive,
                        color: self.sortie.state.seat_color(seat),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(crate::scoreboard::RoundResult {
            outcome,
            elapsed: Duration::from_secs_f64(round.elapsed_seconds),
            planets: round.owned_planets,
            controllers: std::array::from_fn(|seat| self.controller_display(seat)),
            seats,
        })
    }
    fn configure_remote_seats(
        &mut self,
        local_views: Vec<usize>,
        seat_labels: [Option<String>; MAX_SPACEWARS_SEATS],
    ) {
        self.configure_remote_seats_inner(local_views, seat_labels);
    }
    fn hand_seat_to_bot(&mut self, seat: usize) -> bool {
        self.hand_seat_to_bot_inner(seat)
    }
    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        let labels: Vec<String> = (0..self.pilots.len())
            .map(|seat| {
                if self.bots[seat] {
                    self.controller_name(seat).to_owned()
                } else {
                    String::new()
                }
            })
            .collect();
        Some(
            self.sortie
                .build_scene_state(self.registration.id, Some(&self.bots), Some(&labels)),
        )
    }
    fn snapshot_leases(&self) -> Option<crate::director::LeaseTable> {
        self.sortie.snapshot_leases()
    }
    fn restore_leases(&mut self, leases: crate::director::LeaseTable) {
        self.sortie.restore_leases(leases);
    }
    fn preflight_scene_cue_op(
        &self,
        op: &super::super::WorkerSceneOp,
    ) -> Result<(), super::super::SceneBrainError> {
        self.preflight_worker_scene_op(op)
    }
    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, super::super::SceneBrainError> {
        let (is_ship, seat) = self.sortie.parse_surface_actor_id(&request.actor)?;
        let actor_id = if is_ship {
            format!("spacewars.ship:{seat}")
        } else {
            format!("spacewars.pilot:{seat}")
        };
        let spec = request.brain.trim();
        let (controller, brain, note) = if spec.eq_ignore_ascii_case("human") {
            if is_ship {
                self.sortie.ship_brains[seat] = None;
                if let Some(c3_ship) = &mut self.c3_ship {
                    c3_ship.release_seat(seat, &mut self.sortie.state);
                }
            } else {
                self.sortie.on_foot_brains[seat] = None;
            }
            if let Some(flag) = self.sortie.last_human_override.get_mut(seat) {
                *flag = false;
            }
            self.bots[seat] = false;
            self.planetary_launchers[seat] = None;
            self.outpost_builders[seat] = None;
            self.sortie.state.release_seat_controls(seat);
            if let Some(sensed) = &mut self.sensed {
                strip_seat_actions(&mut sensed.actions, seat);
            }
            (
                spacewars_control::SceneActorController::Human,
                None,
                Some(format!("handed seat {seat} to human control")),
            )
        } else if crate::creature_brain_host::is_scripted_spec(spec) {
            if is_ship {
                self.sortie.ship_brains[seat] = None;
                if let Some(c3_ship) = &mut self.c3_ship {
                    c3_ship.release_seat(seat, &mut self.sortie.state);
                }
            } else {
                self.sortie.on_foot_brains[seat] = None;
            }
            if let Some(flag) = self.sortie.last_human_override.get_mut(seat) {
                *flag = false;
            }
            self.bots[seat] = true;
            self.seat_labels[seat] = None;
            self.initialize_bot_controllers_for_seat(seat);
            self.sortie.state.release_seat_controls(seat);
            if let Some(sensed) = &mut self.sensed {
                strip_seat_actions(&mut sensed.actions, seat);
            }
            // Leave any already-sensed tick intact: live planners reject being
            // advanced twice at the same tick, so the bot resumes on the next tick.
            (
                spacewars_control::SceneActorController::Scripted,
                Some(self.controller_name(seat).to_owned()),
                Some(format!("handed {actor_id} to scripted MissionBot")),
            )
        } else if is_ship
            && self.bots[seat]
            && self
                .c3_ship
                .as_ref()
                .is_some_and(|host| host.seat_enabled(seat))
        {
            let driver = crate::creature_brain_host::resolve_explicit_driver(
                spec,
                Some(engine_common::CreatureTask::SpacewarsShip),
                BodyProfile::ship(),
            )
            .map_err(super::super::SceneBrainError::InvalidRequest)?
            .ok_or_else(|| {
                super::super::SceneBrainError::InvalidRequest(
                    "expected a ship brain specifier".into(),
                )
            })?;
            let slug = driver.slug().to_owned();
            self.sortie.ship_brains[seat] = None;
            self.c3_ship
                .as_mut()
                .expect("c3_ship host present")
                .set_driver(seat, &mut self.sortie.state, driver);
            if let Some(sensed) = &mut self.sensed {
                strip_seat_actions(&mut sensed.actions, seat);
            }
            (
                spacewars_control::SceneActorController::C3,
                Some(slug.clone()),
                Some(format!(
                    "bound C3 ship brain '{slug}' to {actor_id} under MissionBot orders"
                )),
            )
        } else {
            let (_, controller, brain, note) = self.sortie.swap_surface_brain(request)?;
            if let Some(sensed) = &mut self.sensed {
                strip_seat_actions(&mut sensed.actions, seat);
            }
            (controller, brain, note)
        };
        Ok(spacewars_control::SceneBrainResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: actor_id,
            controller,
            brain,
            note,
            state: self.scene_state().expect("mission scene state"),
        })
    }
    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, super::super::SceneBrainError> {
        let (_, seat) = self.sortie.parse_surface_actor_id(&request.actor)?;
        let (actor, lease, note) = self.sortie.direct_surface_scene(request)?;
        if let Some(sensed) = &mut self.sensed {
            strip_seat_actions(&mut sensed.actions, seat);
        }
        Ok(spacewars_control::SceneDirectResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor,
            lease,
            note,
            state: self.scene_state().expect("mission scene state"),
        })
    }
    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, super::super::SceneBrainError> {
        let cleared = self.sortie.clear_surface_leases(request.actor.as_deref())?;
        if let Some(sensed) = &mut self.sensed {
            for id in &cleared {
                if let Ok((_, seat)) = self.sortie.parse_surface_actor_id(id) {
                    strip_seat_actions(&mut sensed.actions, seat);
                }
            }
        }
        Ok(spacewars_control::SceneClearResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            cleared,
            state: self.scene_state().expect("mission scene state"),
        })
    }
    fn render_guest_views(
        &mut self,
        targets: &[crate::stations::remote::GuestViewTarget],
    ) -> Option<Vec<(u64, Vec<RenderFrame>)>> {
        let mut out = Vec::with_capacity(targets.len());
        for target in targets {
            let vp = Viewport::new(
                f32::from(target.viewport.0.max(160)),
                f32::from(target.viewport.1.max(120)),
            );
            out.push((
                target.guest_id,
                self.frames_for_seats(vp, &target.seats, None, false),
            ));
        }
        Some(out)
    }
    fn runtime_diagnostics(&self) -> String {
        let Some(round) = self.sortie.state.match_observation() else {
            return String::new();
        };
        let drag = self.sortie.state.last_step_metrics().drag;
        let profiles = self.sortie.state.atmosphere_profiles();
        let mut air_line = if !is_material_match_registration(self.registration.id) {
            String::new()
        } else if profiles.is_empty() {
            "\nmatch_atmospheres=off".to_owned()
        } else {
            use scenario_spacewars::atmosphere::Profile;
            let names = profiles
                .iter()
                .map(|profile| match profile {
                    Profile::Airless => "airless",
                    Profile::Thin => "thin",
                    Profile::Thick => "thick",
                })
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "\nmatch_atmospheres=on\nplanet_atmospheres={names}\nair_drag_candidates={}\nair_drag_in_air={}\nair_drag_affected={}\nair_drag_rejected={}\nair_drag_peak_density={:.6}\nair_drag_peak_relative_speed={:.4}\nair_drag_total_impulse={:.6}\nair_drag_us={}",
                drag.candidates,
                drag.in_air,
                drag.affected,
                drag.rejected,
                drag.peak_density,
                drag.peak_relative_speed,
                drag.total_impulse,
                drag.elapsed.as_micros(),
            )
        };
        if !air_line.is_empty() {
            air_line.push_str(if self.sortie.state.storms_enabled() {
                "\nmatch_storms=on"
            } else {
                "\nmatch_storms=off"
            });
            let winds = self.sortie.state.planet_winds();
            if winds.is_empty() {
                air_line.push_str("\nmatch_wind=off");
            } else {
                let speeds = winds
                    .iter()
                    .map(i8::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                air_line.push_str(&format!("\nmatch_wind=on\nplanet_wind_m_s={speeds}"));
            }
        }
        if scenario_spacewars::atmosphere::profiling::enabled() {
            use std::fmt::Write;
            let counts = self.sortie.state.air_workload();
            let _ = write!(
                air_line,
                "\nair_bodies={}\nair_debris={}\nair_loose_cells={}\nair_fragments={}\nair_removed_cells={}\nair_deposited_cells={}",
                counts.bodies,
                counts.debris,
                counts.loose,
                counts.fragments,
                counts.removed,
                counts.deposited
            );
        }
        let water_line =
            self.sortie
                .state
                .planetary_water_diagnostics()
                .map_or_else(String::new, |d| {
                    format!(
                        concat!(
                            "\nplanetary_water_planets={}\nplanetary_water_volume={:.1}",
                            "\nplanetary_water_surface={:.3}\nplanetary_water_droplets={:.3}\nplanetary_water_vapor={:.3}",
                            "\nplanetary_water_cloud={:.3}\nplanetary_water_rainfall={:.3}",
                            "\nplanetary_water_soil={:.4}\nplanetary_water_transpiration={:.4}"
                        ),
                        d.planets, d.total_volume, d.surface_volume, d.droplet_volume, d.vapor_volume, d.cloud_volume, d.rainfall, d.soil_volume, d.transpiration
                    )
                });
        let mut start_line = if is_material_match_registration(self.registration.id) {
            format!(
                "\nmatch_start={}",
                if self.sortie.state.is_planetary_start() {
                    "planetary"
                } else {
                    "ships"
                }
            )
        } else {
            String::new()
        };
        if is_material_match_registration(self.registration.id) {
            use std::fmt::Write;
            let state = &self.sortie.state;
            let _ = write!(
                start_line,
                "\nmatch_wildlife={}\nlake_fish={}",
                if state.wildlife_enabled() {
                    "on"
                } else {
                    "off"
                },
                state.lake_fish().count()
            );
            if let Some(setup) = self.sortie.state.match_planting() {
                let _ = write!(
                    start_line,
                    concat!(
                        "\nmatch_plants=on\nplant_hash={:016x}\nplant_policy={:016x}\nplant_patches={}\nplant_barren={:?}\nplant_skipped={:?}\nplant_rejected_sites={}",
                        "\nplant_moss_patches={}\nplant_moss_rejected_sites={}"
                    ),
                    setup.hash,
                    setup.policy,
                    setup.patches.len(),
                    setup.barren.iter().map(|b| b.planet).collect::<Vec<_>>(),
                    setup.skipped_planets,
                    setup.rejected_sites,
                    setup.moss.len(),
                    setup.moss_rejected_sites,
                );
                let _ = write!(
                    start_line,
                    "\nmatch_climate={}\nplanet_climates={}",
                    setup.climate.label(),
                    setup
                        .planet_climates
                        .iter()
                        .map(|c| c.label())
                        .collect::<Vec<_>>()
                        .join(","),
                );
                if let Some(grass) = self.sortie.state.grass_observation() {
                    let _ = write!(
                        start_line,
                        "\nplant_tick={}\nplant_tissues={}\nplant_rejected_growth={}\nplant_retired={}\nplant_crushed={}\nplant_rejected_contacts={}\nplant_rejected_rays={}",
                        grass.tick,
                        grass.tissues.len(),
                        grass.rejected_growth,
                        grass.retired,
                        grass.crushed,
                        grass.damage.rejected_contacts,
                        grass.damage.rejected_rays,
                    );
                    let mut stores = [0u64; 3];
                    let mut moss_cells = 0;
                    for tissue in &grass.tissues {
                        moss_cells += usize::from(tissue.role == engine_core::plants::Role::Moss);
                        for (total, n) in stores.iter_mut().zip(tissue.stores) {
                            *total += n;
                        }
                    }
                    let _ = write!(
                        start_line,
                        "\nplant_moss_cells={}\nplant_stores={:?}\nplant_growth={:?}\nplant_loss={:?}\nplant_failures={}",
                        moss_cells, stores, grass.growth, grass.loss, grass.damage.failures
                    );
                    if let Some(moss) = &grass.moss {
                        let _ = write!(
                            start_line,
                            "\nplant_moss_attached={}\nplant_moss_accepted={:?}\nplant_moss_neighbors={}",
                            moss.surfaces.len(),
                            moss.accepted,
                            moss.neighbor_checks
                        );
                    }
                    #[cfg(feature = "plant-qualification")]
                    if let Some(p) = self.sortie.state.grass_profile() {
                        use scenario_spacewars::surface_sortie::grass::qualification::DRAW;
                        let (calls, ns) = DRAW.totals();
                        let _ = write!(
                            start_line,
                            concat!(
                                "\nplant_steps={}\nplant_track_ns={}\nplant_prepare_ns={}\nplant_advance_ns={}\nplant_peak_step_ns={}",
                                "\nplant_batches={}\nplant_light_ns={}\nplant_peak_light_ns={}\nplant_rejected_batches={}",
                                "\nplant_peak_samples={}\nplant_peak_colliders={}\nplant_peak_footprints={}",
                                "\nplant_stale_support={}\nplant_severed={}\nplant_clippings={}\nplant_detached={}",
                                "\nplant_rooting={}\nplant_recovered={}",
                                "\nplant_draw_calls={}\nplant_draw_ns={}",
                            ),
                            p.steps,
                            p.track.as_nanos(),
                            p.prepare.as_nanos(),
                            p.advance.as_nanos(),
                            p.peak_step.as_nanos(),
                            p.batches,
                            p.light.as_nanos(),
                            p.peak_light.as_nanos(),
                            p.rejected_batches,
                            p.peak_samples,
                            p.peak_colliders,
                            p.peak_footprints,
                            grass.stale_support,
                            grass.severed,
                            grass.clippings,
                            grass.detached,
                            grass.rooting.len(),
                            grass.recovered,
                            calls,
                            ns
                        );
                    }
                }
            } else {
                start_line.push_str("\nmatch_plants=off");
            }
            let evergreens = self.sortie.state.evergreen_trees();
            let evergreen_rooted = evergreens.iter().filter(|t| t.rooted).count();
            let evergreen_offcuts = self.sortie.state.evergreen_offcuts().len();
            let _ = write!(
                start_line,
                "\nevergreen_trees={}\nevergreen_rooted={}\nevergreen_offcuts={}",
                evergreens.len(),
                evergreen_rooted,
                evergreen_offcuts,
            );
        }
        start_line.push_str(&format!(
            "\nmatch_seats={}\nmatch_visible_views={}",
            self.pilots.len(),
            self.visible_seats(&self.local_views).len()
        ));
        if self.spectate_single_view() {
            let viewed = self.visible_seats(&self.local_views)[0];
            let viewed = self.sortie.state.spectate_target(viewed).unwrap_or(viewed);
            start_line.push_str(&format!("\nmatch_spectate_seat={}", viewed + 1));
        }
        for seat in 2..self.pilots.len() {
            start_line.push_str(&format!(
                "\nmatch_player_{}={}",
                seat + 1,
                if self.bots[seat] {
                    self.pilots[seat].telemetry().policy
                } else {
                    "human"
                }
            ));
        }
        for seat in 0..self.pilots.len() {
            if let Some(launcher) = self.planetary_launchers[seat] {
                start_line.push_str(&format!(
                    "\nplanetary_p{}_doctrine={}\nplanetary_p{}_stage={:?}",
                    seat + 1,
                    launcher.doctrine().label(),
                    seat + 1,
                    launcher.stage()
                ));
            }
            if let Some(builder) = self.outpost_builders[seat].as_ref() {
                start_line.push_str(&format!(
                    "\noutpost_p{}_stage={:?}",
                    seat + 1,
                    builder.stage()
                ));
            }
        }
        format!(
            "match_seed={}\nmatch_tick={}\nmatch_player_1={}\nmatch_player_2={}\nmatch_remaining_seconds={}\nmatch_owned_planets={},{}\nmatch_finish_reason={:?}\nmatch_result={}\n{}\n{}{}{}{}",
            self.seed,
            self.sortie.state.tick(),
            if self.bots[0] {
                self.pilots[0].telemetry().policy
            } else {
                "human"
            },
            if self.bots[1] {
                self.pilots[1].telemetry().policy
            } else {
                "human"
            },
            round
                .remaining_seconds
                .map_or_else(|| "unlimited".into(), |n| format!("{n:.3}")),
            round.owned_planets[0],
            round.owned_planets[1],
            round.reason,
            self.sortie
                .state
                .match_result_message()
                .unwrap_or_else(|| "in_progress".into()),
            format_args!(
                "{}\nmission_recovery_profile_p1={}\nmission_recovery_profile_p2={}\nmission_hunt_clearance_handoff_p1={}\nmission_hunt_clearance_handoff_p2={}\nmission_learned_transfer_p1={}\nmission_learned_transfer_p2={}\nmission_c3_ship_p1={}\nmission_c3_ship_p2={}\nmission_evaluation_models={}\nmission_evaluation_work={}\nmission_evaluation_p1={}\nmission_evaluation_p2={}\nmission_alternative_survey={}\nmission_flag_survey={}\nmission_flag_value_shadow={}",
                self.profile.diagnostics(&self.pilots),
                self.recovery_profiles[0].id(),
                self.recovery_profiles[1].id(),
                self.pilots[0]
                    .telemetry()
                    .hunt_clearance_handoff
                    .unwrap_or("off"),
                self.pilots[1]
                    .telemetry()
                    .hunt_clearance_handoff
                    .unwrap_or("off"),
                self.learned_diagnostic(0),
                self.learned_diagnostic(1),
                self.c3_ship_diagnostic(0),
                self.c3_ship_diagnostic(1),
                serde_json::to_string(
                    &self
                        .pilots
                        .iter()
                        .map(|p| {
                            spacewars_ai::mission_evaluation::model_for_policy(p.telemetry().policy)
                        })
                        .collect::<Vec<_>>(),
                )
                .unwrap(),
                self.evaluation.charged_total,
                serde_json::to_string(&self.evaluation.latest(PlayerId::PLAYER_1)).unwrap(),
                serde_json::to_string(&self.evaluation.latest(PlayerId::PLAYER_2)).unwrap(),
                serde_json::to_string(self.surveys.destination_cover_telemetry()).unwrap(),
                serde_json::to_string(&self.flag_surveys.as_ref().map(|s| serde_json::json!({
                    "model":"remote_flag_walk_patch_v1", "observational":true,
                    "telemetry":s.telemetry(), "samples":s.samples(),
                })))
                .unwrap(),
                serde_json::to_string(&serde_json::json!({
                    "model":"capture_flag_value_shadow_v1", "observational":true,
                    "charged":self.flag_value_shadow.charged_total,
                    "completed":self.flag_value_shadow.completed_total,
                    "deferred_source_observations":self.flag_value_shadow.deferred_source_total,
                    "p1":self.flag_value_shadow.latest(PlayerId::PLAYER_1),
                    "p2":self.flag_value_shadow.latest(PlayerId::PLAYER_2),
                }))
                .unwrap()
            ),
            self.sortie.runtime_diagnostics(),
            water_line,
            air_line,
            start_line,
        )
    }
    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
impl MaterialMissionClientScenario {
    /// The picture of the match, which both renderers draw.
    fn frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.frames_for_seats(viewport, &self.local_views, None, false)
    }

    /// The same picture, with its polygons' points in vectors from `points`.
    fn frames_pooled(
        &self,
        viewport: Viewport,
        points: &mut engine_common::RenderPointPool,
        defer_retained: bool,
    ) -> Vec<RenderFrame> {
        self.frames_for_seats(viewport, &self.local_views, Some(points), defer_retained)
    }

    /// Pooled picture with an optional purely visual stage camera override
    /// applied before terrain culling, starfields, and minimap footprints.
    pub(super) fn frames_pooled_with_camera(
        &self,
        viewport: Viewport,
        points: &mut engine_common::RenderPointPool,
        defer_retained: bool,
        camera_override: Option<&super::super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let visible = self.visible_seats(&self.local_views);
        let mut frames = self.sortie.frames_for_seats_with_storage_and_camera(
            viewport,
            &visible,
            true,
            Some(points),
            defer_retained,
            camera_override,
        );
        self.append_controller_hud_for(&mut frames, viewport, &visible);
        frames
    }

    /// Side-channel native `(Camera2, Viewport)` for every visible local player
    /// pane without allocating terrain, starfield, or minimap polygons.
    pub(super) fn native_player_panes_inner(
        &self,
        viewport: Viewport,
    ) -> Vec<(engine_common::Camera2, Viewport)> {
        let visible = self.visible_seats(&self.local_views);
        self.sortie
            .native_player_panes_for_seats(viewport, &visible)
    }

    /// Preflights a bundled [`WorkerSceneOp`] before mutating scenario state so
    /// multi-beat worker cues never leave partial brain/control mutations on error.
    pub(super) fn preflight_worker_scene_op(
        &self,
        op: &crate::client_scenarios::WorkerSceneOp,
    ) -> Result<(), crate::client_scenarios::SceneBrainError> {
        use crate::client_scenarios::WorkerSceneOp;
        match op {
            WorkerSceneOp::Brain { request, .. } => {
                let (is_ship, _) = self.sortie.parse_surface_actor_id(&request.actor)?;
                let spec = request.brain.trim();
                if !spec.eq_ignore_ascii_case("human")
                    && !crate::creature_brain_host::is_scripted_spec(spec)
                {
                    let (task, body) = if is_ship {
                        (
                            Some(engine_common::CreatureTask::SpacewarsShip),
                            BodyProfile::ship(),
                        )
                    } else {
                        (
                            Some(engine_common::CreatureTask::Spaceling),
                            BodyProfile::spaceling(),
                        )
                    };
                    crate::creature_brain_host::resolve_explicit_driver(spec, task, body)
                        .map_err(crate::client_scenarios::SceneBrainError::InvalidRequest)?
                        .ok_or_else(|| {
                            crate::client_scenarios::SceneBrainError::InvalidRequest(
                                "brain specifier resolved to none".into(),
                            )
                        })?;
                }
                Ok(())
            }
            WorkerSceneOp::Direct { request, .. } => {
                use spacewars_control::DirectorDirective;
                request.goal.validate().map_err(|e| {
                    crate::client_scenarios::SceneBrainError::InvalidRequest(e.to_string())
                })?;
                let (is_ship, _) = self.sortie.parse_surface_actor_id(&request.actor)?;
                let directive = request.goal.directive;
                let supported = if is_ship {
                    matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::LandOn
                            | DirectorDirective::Engage
                            | DirectorDirective::Escort
                            | DirectorDirective::ExitShip
                    )
                } else {
                    matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::Dwell
                            | DirectorDirective::Grip
                            | DirectorDirective::BoardShip
                    )
                };
                if !supported {
                    return Err(crate::client_scenarios::SceneBrainError::InvalidRequest(
                        format!(
                            "directive {:?} is not supported on {}",
                            directive.as_str(),
                            if is_ship {
                                "spacewars.ship"
                            } else {
                                "spacewars.pilot"
                            }
                        ),
                    ));
                }
                Ok(())
            }
            WorkerSceneOp::Clear { request, .. } => {
                if let Some(raw) = request.actor.as_deref() {
                    let trimmed = raw.trim();
                    if trimmed != "spacewars.ship" && trimmed != "spacewars.pilot" {
                        self.sortie.parse_surface_actor_id(trimmed)?;
                    }
                }
                Ok(())
            }
        }
    }

    fn learned_diagnostic(&self, seat: usize) -> String {
        match &self.learned {
            Some(host) if self.pilots[seat].learned_transfer() => {
                serde_json::to_string(host.telemetry(seat)).unwrap()
            }
            _ => "off".into(),
        }
    }

    fn c3_ship_diagnostic(&self, seat: usize) -> String {
        match self.c3_ship.as_ref().and_then(|host| host.telemetry(seat)) {
            Some(telemetry) => serde_json::to_string(telemetry).unwrap(),
            None => "off".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{GamepadInput, GamepadSeatInput};
    use engine_common::SpacewarsController::{
        DestinationBot, Human, LearnedFlightBot, PlannerBot, RecoveryBot, RuleBot, ValueBot,
    };
    use scenario_spacewars::surface_sortie::garrison::GarrisonStatus;
    use scenario_spacewars::surface_sortie::match_rules::{MatchEndReason, MatchOutcome};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn tank_lab_bots_control_only_their_seats_and_give_the_tanks_back() {
        let viewport = Viewport::new(800.0, 480.0);
        for (first, second) in [
            (RuleBot, LearnedFlightBot),
            (Human, RuleBot),
            (LearnedFlightBot, Human),
        ] {
            let mut settings = Settings::default();
            settings.spacewars.player_1_controller = first;
            settings.spacewars.player_2_controller = second;
            let mut scenario = TANK_CONTROL_REGISTRATION
                .create(42, &settings, viewport, ScenarioStartMode::Normal)
                .unwrap();
            assert_eq!(scenario.registration().id, TANK_CONTROL_REGISTRATION.id);
            let host = scenario
                .as_any_mut()
                .downcast_mut::<MaterialMissionClientScenario>()
                .unwrap();
            let bots = [first != Human, second != Human];
            assert_eq!(&host.bots[..2], &bots);
            assert_eq!(
                host.learned.is_some(),
                [first, second].contains(&LearnedFlightBot)
            );
            let tick = host.sortie.state.tick();
            host.step(&[], Duration::ZERO);
            assert_eq!(tick, host.sortie.state.tick());
            let mut visited = [false; 2];
            let mut returned = [false; 2];
            // Even directly supplied brake and thrust cannot steer a bot seat.
            let noisy: Vec<_> = (0..2)
                .filter(|&seat| bots[seat])
                .map(|seat| {
                    SurfaceSortieAction {
                        primary_held: true,
                        brake_held: true,
                        ..Default::default()
                    }
                    .encode(PlayerId::from_index(seat).unwrap())
                })
                .collect();
            for _ in 0..720 {
                host.step(&noisy, Duration::from_nanos(16_666_667));
                for seat in 0..2 {
                    let location = host.sortie.state.location(seat);
                    visited[seat] |= matches!(location, PilotLocation::InTank(_));
                    returned[seat] |= visited[seat] && matches!(location, PilotLocation::Aboard(_));
                }
                if returned == bots {
                    break;
                }
            }
            assert_eq!(visited, bots);
            assert_eq!(returned, bots);
        }
    }

    #[test]
    fn alternative_surveys_preserve_live_v9_v10_controls_and_physical_round() {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = RuleBot;
        settings.spacewars.player_2_controller = PlannerBot;
        settings.material_combat.asteroids.interval_seconds = 3;
        let create = || {
            create_match(
                42,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap()
        };
        let mut baseline = create();
        let mut surveyed = create();
        let baseline = baseline
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        let surveyed = surveyed
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        // Zero query fuel leaves the native synchronous controls and evaluator
        // intact while denying only the observational remote measurements.
        baseline.surveys = LiveObjectivePlanner::new(2, Work::default());
        for _ in 0..180 * 60 {
            let dt = Duration::from_nanos(16_666_667);
            baseline.step(&[], dt);
            surveyed.step(&[], dt);
            for seat in 0..2 {
                assert_eq!(
                    baseline.pilots[seat].telemetry(),
                    surveyed.pilots[seat].telemetry()
                );
                assert_eq!(
                    baseline.sortie.state.observation(seat),
                    surveyed.sortie.state.observation(seat)
                );
            }
            assert_eq!(baseline.is_game_over(), surveyed.is_game_over());
            if baseline.is_game_over() {
                break;
            }
        }
        assert_eq!(baseline.surveys.destination_cover_telemetry().checks, 0);
        assert!(surveyed.surveys.destination_cover_telemetry().measured > 0);
        assert_eq!(
            baseline.sortie.state.match_observation(),
            surveyed.sortie.state.match_observation()
        );
    }

    #[test]
    #[ignore = "explicit three-minute normal-entry versus arena comparison"]
    fn normal_match_reproduces_the_arena_in_bounded_physical_rounds() {
        let mut reports = Vec::new();
        for seed in [0, 7, 42] {
            for interval in [0, 3] {
                let mut settings = Settings::default();
                settings.spacewars.player_1_controller = RuleBot;
                settings.spacewars.player_2_controller = RuleBot;
                // The arena has no seeded lakes. Compare both entry points
                // on the same dry planets, including their orbital motion.
                settings.material_combat.water = false;
                settings.spacewars_match.atmospheres = false;
                settings.material_combat.asteroids.interval_seconds = interval;
                let mut normal = create_match(
                    seed,
                    &settings,
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                    &ScenarioAsset::None,
                )
                .unwrap();
                let mut arena = create(seed, &settings, true, true);
                let initial = normal
                    .as_any()
                    .downcast_ref::<MaterialMissionClientScenario>()
                    .unwrap()
                    .sortie
                    .state
                    .terrain_diagnostics()
                    .occupied_cells;
                let mut samples = Vec::new();
                for tick in 1..=180 * 60 {
                    normal.step(&[], Duration::from_nanos(16_666_667));
                    arena.step(&[], Duration::from_nanos(16_666_667));
                    if tick % 60 == 0 || normal.is_game_over() || arena.is_game_over() {
                        let n = normal
                            .as_any()
                            .downcast_ref::<MaterialMissionClientScenario>()
                            .unwrap();
                        let a = arena
                            .as_any()
                            .downcast_ref::<MaterialMissionClientScenario>()
                            .unwrap();
                        assert_eq!(
                            SurfaceSortieScenario::observe(&n.sortie.state).payload,
                            SurfaceSortieScenario::observe(&a.sortie.state).payload,
                            "seed {seed}, asteroid interval {interval}, tick {tick}"
                        );
                        assert_eq!(
                            n.pilots.iter().map(|p| p.telemetry()).collect::<Vec<_>>(),
                            a.pilots.iter().map(|p| p.telemetry()).collect::<Vec<_>>()
                        );
                        assert_eq!(n.game_over_message(), a.game_over_message());
                        let audit = n.sortie.state.terrain_diagnostics();
                        assert!(audit.issues.is_empty(), "{audit:?}");
                        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
                        assert!(audit.max_speed < 500.0);
                        samples.push(serde_json::json!({"tick":tick, "round":n.sortie.state.match_observation(), "audit":audit}));
                    }
                    if normal.is_game_over() {
                        break;
                    }
                }
                reports.push(serde_json::json!({"seed":seed, "asteroid_interval":interval, "atmospheres":settings.spacewars_match.atmospheres,
                    "termination":if normal.is_game_over() {"round_finished"} else {"budget_exhausted"},
                    "outcome":normal.game_over_message(), "samples":samples}));
            }
        }
        if let Some(directory) = std::env::var_os("SPACEWARS_MATCH_ARTIFACTS") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(
                directory.join("normal-arena-parity.json"),
                serde_json::to_vec_pretty(&reports).unwrap(),
            )
            .unwrap();
        }
    }

    #[test]
    fn learned_flight_bot_flies_its_transfer_legs_with_the_stack_and_hands_off() {
        use scenario_spacewars::surface_sortie::flight::FlightControlMode;
        use spacewars_ai::mission_pilot::MissionGoal;
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = RecoveryBot;
        settings.spacewars.player_2_controller = LearnedFlightBot;
        let mut client = create_match(
            42,
            &settings,
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let host = client
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        assert_eq!(host.controller_name(0), "Recovery bot v1");
        assert_eq!(host.controller_name(1), "Learned flight bot v1");
        assert!(host.learned.is_some());
        assert!(!host.pilots[0].learned_transfer() && host.pilots[1].learned_transfer());
        assert!(
            host.runtime_diagnostics().contains(
                "mission_learned_transfer_p1=off\nmission_learned_transfer_p2={\"legs\":0,"
            )
        );
        let mut flown = 0;
        let mut labelled = 0;
        let mut handoff = false;
        for _ in 0..90 * 60 {
            host.step(&[], Duration::from_nanos(16_666_667));
            let learned = host.learned.as_ref().unwrap();
            assert_eq!(
                host.sortie.state.flight_control_mode(0),
                Some(FlightControlMode::Standard)
            );
            if learned.flying(1) {
                flown += 1;
                assert_eq!(
                    host.sortie.state.flight_control_mode(1),
                    Some(FlightControlMode::Learned)
                );
                // The climb out of the launch band is the stack's too.
                let prefix = match host.pilots[1].telemetry().goal {
                    MissionGoal::Launch | MissionGoal::Hunt => "climb ",
                    MissionGoal::Transfer => "stack ",
                    goal => panic!("the stack flew under {goal:?}"),
                };
                labelled += usize::from(learned.label(1).is_some_and(|l| l.starts_with(prefix)));
            } else {
                assert_eq!(
                    host.sortie.state.flight_control_mode(1),
                    Some(FlightControlMode::Standard)
                );
                assert_eq!(learned.label(1), None);
            }
            if flown > 0 && host.pilots[1].telemetry().goal == MissionGoal::Capture {
                handoff = true;
                break;
            }
        }
        assert!(flown > 120 && labelled == flown, "{flown} {labelled}");
        assert!(handoff);
        let telemetry = host.learned.as_ref().unwrap().telemetry(1);
        assert_eq!(telemetry.legs, 1);
        assert!(
            telemetry.climbs >= 1 && telemetry.climb_ticks > 0,
            "{telemetry:?}"
        );
        assert_eq!(telemetry.flown_ticks, flown as u64);
        assert!(
            telemetry.native_ticks * 10 < telemetry.flown_ticks,
            "{telemetry:?}"
        );
        assert_eq!(host.learned_diagnostic(0), "off");
        assert_eq!(
            host.learned_diagnostic(1),
            serde_json::to_string(telemetry).unwrap()
        );
        assert!(host.round_result().is_none());
    }

    #[test]
    fn normal_match_gives_each_seat_exclusively_to_its_selected_controller() {
        for controllers in [
            [Human, Human],
            [Human, RuleBot],
            [RuleBot, Human],
            [RuleBot, RuleBot],
            [Human, PlannerBot],
            [PlannerBot, Human],
            [PlannerBot, PlannerBot],
            [PlannerBot, RuleBot],
            [RuleBot, PlannerBot],
            [ValueBot, Human],
            [Human, ValueBot],
            [ValueBot, ValueBot],
            [RecoveryBot, Human],
            [Human, RecoveryBot],
            [RecoveryBot, ValueBot],
            [ValueBot, RecoveryBot],
            [RecoveryBot, RecoveryBot],
            [ValueBot, DestinationBot],
            [DestinationBot, ValueBot],
            [DestinationBot, Human],
            [Human, DestinationBot],
            [DestinationBot, DestinationBot],
            [DestinationBot, PlannerBot],
            [PlannerBot, DestinationBot],
            [LearnedFlightBot, Human],
            [Human, LearnedFlightBot],
            [LearnedFlightBot, RecoveryBot],
            [LearnedFlightBot, LearnedFlightBot],
        ] {
            let mut settings = Settings::default();
            settings.spacewars.player_1_controller = controllers[0];
            settings.spacewars.player_2_controller = controllers[1];
            let mut client = super::super::super::registration("spacewars")
                .unwrap()
                .create(
                    42,
                    &settings,
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap();
            assert_eq!(client.registration().id, "spacewars");
            assert!(client.registration().capabilities.game_over);
            assert!(!client.registration().capabilities.benchmark);
            let client = client
                .as_any_mut()
                .downcast_mut::<MaterialMissionClientScenario>()
                .unwrap();
            assert_eq!(
                client
                    .sortie
                    .state
                    .mission_observation(0, None)
                    .planets
                    .len(),
                3
            );
            for (seat, controller) in controllers.iter().enumerate() {
                let policy = match controller {
                    PlannerBot => MissionPolicy::Planner,
                    DestinationBot => MissionPolicy::DestinationPlanner,
                    ValueBot | RecoveryBot | LearnedFlightBot => MissionPolicy::ValuePlanner,
                    _ => MissionPolicy::Legacy,
                };
                assert_eq!(client.pilots[seat].telemetry().policy, policy.id());
                let recovery = if matches!(controller, RecoveryBot | LearnedFlightBot) {
                    MissionRecoveryProfile::SupportedHatchOrdinaryOffsetsV1
                } else {
                    MissionRecoveryProfile::Standard
                };
                assert_eq!(client.recovery_profiles[seat], recovery);
                assert_eq!(
                    client.pilots[seat].learned_transfer(),
                    *controller == LearnedFlightBot
                );
                let expected = MissionBot::new(
                    policy,
                    BrainReset {
                        actor: PlayerId::from_index(seat).unwrap(),
                        episode_seed: 42,
                    },
                )
                .with_recovery_profile(recovery)
                .with_hunt_clearance_handoff(matches!(controller, RecoveryBot | LearnedFlightBot))
                .with_learned_transfer(*controller == LearnedFlightBot);
                assert_eq!(
                    format!("{:?}", client.pilots[seat]),
                    format!("{expected:?}")
                );
                assert_eq!(
                    client.pilots[seat].sensor_request().objective_planning,
                    policy.objective_planning()
                );
            }
            let before: Vec<_> = client
                .pilots
                .iter()
                .map(|p| p.telemetry().clone())
                .collect();
            let pads = Rc::new(RefCell::new(GamepadInput::default()));
            for seat in 0..2 {
                pads.borrow_mut().set_seat(
                    seat,
                    GamepadSeatInput {
                        connected: true,
                        dpad_left: seat == 0,
                        dpad_right: seat == 1,
                        west: true,
                        left_bumper: true,
                        ..Default::default()
                    },
                );
            }
            let mut input = ClientInput::new(Rc::clone(&pads));
            let actions = client.map_input(&mut input, false);
            let moves: Vec<_> = actions
                .iter()
                .filter_map(SurfaceSortieAction::decode)
                .collect();
            for seat in 0..2 {
                let movement = moves.iter().find(|(owner, _)| owner.index() == seat);
                assert_eq!(movement.is_some(), controllers[seat] == Human);
                if let Some((_, movement)) = movement {
                    assert_eq!(movement.horizontal, if seat == 0 { -1.0 } else { 1.0 });
                }
            }
            client.step(&actions, Duration::ZERO);
            assert_eq!(
                client
                    .pilots
                    .iter()
                    .map(|p| p.telemetry().clone())
                    .collect::<Vec<_>>(),
                before
            );
            // The launch/transfer gate must see released controls before firing.
            client.step(&[], Duration::from_nanos(16_666_667));
            // Even actions supplied directly to the adapter cannot take a bot seat.
            let interference: Vec<_> = (0..2)
                .map(|seat| {
                    SurfaceWeaponAction {
                        laser: true,
                        cannon: true,
                    }
                    .encode(PlayerId::from_index(seat).unwrap())
                })
                .collect();
            for _ in 0..30 {
                client.step(&interference, Duration::from_nanos(16_666_667));
            }
            let diagnostics = client.runtime_diagnostics();
            assert!(diagnostics.contains("match_seed=42\nmatch_tick=31\n"));
            assert!(diagnostics.contains("mission_profile_samples=31\n"));
            assert!(diagnostics.contains("\nspaceling_p1_present=false\n"));
            assert!(diagnostics.contains("\nspaceling_p2_present=false\n"));
            for seat in 0..2 {
                assert!(diagnostics.contains(&format!(
                    "mission_p{}_bot_observations={}",
                    seat + 1,
                    if controllers[seat] != Human { 31 } else { 0 }
                )));
                let handoff = if matches!(controllers[seat], RecoveryBot | LearnedFlightBot) {
                    "material_hunt_clearance_handoff_v1"
                } else {
                    "off"
                };
                assert!(diagnostics.lines().any(|line| {
                    line == format!("mission_hunt_clearance_handoff_p{}={handoff}", seat + 1)
                }));
                let learned = if controllers[seat] == LearnedFlightBot {
                    serde_json::to_string(client.learned.as_ref().unwrap().telemetry(seat)).unwrap()
                } else {
                    "off".into()
                };
                assert!(diagnostics.lines().any(|line| {
                    line == format!("mission_learned_transfer_p{}={learned}", seat + 1)
                }));
            }
            let frames = client.render_frames(Viewport::new(800.0, 480.0));
            for seat in 0..2 {
                let bot = controllers[seat] != Human;
                assert_eq!(client.pilots[seat].telemetry() != &before[seat], bot);
                assert_eq!(
                    client.sortie.state.combat_telemetry(seat).shells_fired > 0,
                    !bot
                );
                assert_eq!(
                    super::hud::has_bot_diagnostic(&frames, seat),
                    bot && super::hud::bot_diagnostics_enabled()
                );
            }
            // Disconnecting the human's pad releases its action stream.
            for seat in 0..2 {
                pads.borrow_mut()
                    .set_seat(seat, GamepadSeatInput::default());
            }
            assert!(
                client
                    .map_input(&mut input, false)
                    .iter()
                    .filter_map(SurfaceSortieAction::decode)
                    .all(|(_, a)| a == SurfaceSortieAction::default())
            );
            let reset = create_match(
                42,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap();
            let reset = reset
                .as_any()
                .downcast_ref::<MaterialMissionClientScenario>()
                .unwrap();
            assert_eq!(reset.bots, client.bots);
            assert_eq!(
                reset
                    .pilots
                    .iter()
                    .map(|p| p.telemetry().clone())
                    .collect::<Vec<_>>(),
                before
            );
            assert!(
                reset
                    .sortie
                    .state
                    .match_observation()
                    .unwrap()
                    .pilots
                    .iter()
                    .all(|p| p.alive() && p.health == 100.0)
            );
        }
    }

    #[test]
    fn legacy_mission_presets_do_not_select_recovery_handoff() {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = RecoveryBot;
        settings.spacewars.player_2_controller = RecoveryBot;
        for registration in [
            &TRAVEL_REGISTRATION,
            &TRAVEL_DUEL_REGISTRATION,
            &ARENA_REGISTRATION,
            &ARENA_DUEL_REGISTRATION,
        ] {
            let mut client = (registration.create)(
                42,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap();
            client.step(&[], Duration::from_nanos(16_666_667));
            let client = client
                .as_any()
                .downcast_ref::<MaterialMissionClientScenario>()
                .unwrap();
            assert_eq!(
                client.recovery_profiles,
                [MissionRecoveryProfile::Standard; 2]
            );
            for pilot in &client.pilots {
                assert_eq!(pilot.policy(), MissionPolicy::Legacy);
                assert_eq!(pilot.telemetry().hunt_clearance_handoff, None);
            }
        }
    }

    #[test]
    fn mission_timing_is_read_only_and_preserves_unprofiled_controls_and_state() {
        let settings = Settings::default();
        let mut measured = create_with_seats(
            7,
            &settings,
            [true, true, false, false],
            true,
            &MATCH_REGISTRATION,
        );
        let mut reference = create_with_seats(
            7,
            &settings,
            [true, true, false, false],
            true,
            &MATCH_REGISTRATION,
        );
        let reference = reference
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        let dt = Duration::from_nanos(16_666_667);
        for tick in 1..=300 {
            let mut actions = Vec::new();
            for seat in 0..2 {
                let o = reference.sortie.state.mission_observation_with_cadence(
                    seat,
                    reference.pilots[seat].sensor_request(),
                    Default::default(),
                );
                actions.extend(
                    reference.pilots[seat]
                        .intent(&o)
                        .encode(PlayerId::from_index(seat).unwrap()),
                );
            }
            reference.sortie.step(&actions, dt);
            measured.step(&[], dt);
            let measured = measured
                .as_any()
                .downcast_ref::<MaterialMissionClientScenario>()
                .unwrap();
            assert_eq!(
                measured
                    .pilots
                    .iter()
                    .map(|p| p.telemetry())
                    .collect::<Vec<_>>(),
                reference
                    .pilots
                    .iter()
                    .map(|p| p.telemetry())
                    .collect::<Vec<_>>()
            );
            if tick % 30 == 0 {
                let state = SurfaceSortieScenario::observe(&measured.sortie.state).payload;
                assert_eq!(
                    state,
                    SurfaceSortieScenario::observe(&reference.sortie.state).payload
                );
                let diagnostics = measured.runtime_diagnostics();
                assert_eq!(diagnostics, measured.runtime_diagnostics());
                assert!(diagnostics.contains("mission_profile_version=3\n"));
                assert!(diagnostics.lines().any(|line| {
                    line == format!("mission_rapier_ccd_samples={}", tick.min(120))
                }));
                assert!(diagnostics.contains("\nmission_rapier_ccd_avg_ms="));
                assert_eq!(
                    state,
                    SurfaceSortieScenario::observe(&measured.sortie.state).payload
                );
                for (key, value) in diagnostics.lines().filter_map(|line| line.split_once('=')) {
                    if key.starts_with("mission_") && key.ends_with("_ms") {
                        let value: f64 = value.parse().unwrap();
                        assert!(value.is_finite() && value >= 0.0);
                    }
                }
            }
        }
    }

    #[test]
    fn finished_match_scoreboard_identifies_humans_and_all_bot_policies() {
        let choices = [
            (Human, "Human"),
            (RuleBot, "Legacy bot v9"),
            (PlannerBot, "Planner bot v10"),
            (DestinationBot, "Destination bot v12"),
            (ValueBot, "Value bot v13"),
            (RecoveryBot, "Recovery bot v1"),
        ];
        for (p1, label1) in choices {
            for (p2, label2) in choices {
                let mut settings = Settings::default();
                settings.spacewars.player_1_controller = p1;
                settings.spacewars.player_2_controller = p2;
                settings.spacewars_match.time_limit_seconds = 1;
                let mut client = create_match(
                    7,
                    &settings,
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                    &ScenarioAsset::None,
                )
                .unwrap();
                assert_eq!(client.round_result(), None);
                for _ in 0..60 {
                    client.step(&[], Duration::from_nanos(16_666_667));
                }
                let result = client.round_result().unwrap();
                assert_eq!(result.controllers, [label1, label2]);
                assert_eq!(result.elapsed, Duration::from_secs(1));
                assert_eq!(result.outcome, MatchOutcome::Draw);
                assert_eq!(result.planets, [0, 0]);
            }
        }
    }

    #[test]
    fn physical_finished_match_supplies_menu_result_freezes_bots_and_restarts_healthy() {
        // Physical combat exercises the terminal UI, not a prescribed winner:
        // changes such as missile mount placement can alter the fight's result.
        let mut state = SurfaceSortieScenario::init_material_combat(7);
        state.enable_match_rules();
        let mut fighters = [0, 1].map(|seat| {
            RulePilotV4::new(BrainReset {
                actor: PlayerId::from_index(seat).unwrap(),
                episode_seed: 7,
            })
        });
        for _ in 0..180 * 60 {
            let mut actions = Vec::new();
            for (seat, brain) in fighters.iter_mut().enumerate() {
                let o = state.combat_observation(seat, brain.site_request());
                actions.extend(brain.intent(&o).encode(PlayerId::from_index(seat).unwrap()));
            }
            SurfaceSortieScenario::step(&mut state, &actions, Duration::from_nanos(16_666_667));
            if state.match_outcome().is_some() {
                break;
            }
        }
        let Some(MatchOutcome::Winner(winner)) = state.match_outcome() else {
            panic!("physical match did not finish with a winner");
        };
        let round = state.match_observation().unwrap();
        assert_eq!(round.reason, Some(MatchEndReason::PilotDeath));
        for (seat, pilot) in round.pilots.iter().enumerate() {
            assert_eq!(pilot.alive(), seat == winner.index());
        }
        let expected_message = format!("Player {} wins / opposing pilot lost", winner.index() + 1);
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = RuleBot;
        settings.spacewars.player_2_controller = RuleBot;
        let mut client = create_match(
            42,
            &settings,
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let client = client
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        client.sortie = SurfaceSortieClientScenario::new(state);
        assert!(client.is_game_over());
        let score = client.round_result().unwrap();
        assert_eq!(score.outcome, MatchOutcome::Winner(winner));
        assert_eq!(score.planets, round.owned_planets);
        assert_eq!(score.elapsed.as_secs_f64(), round.elapsed_seconds);
        assert_eq!(score.controllers, ["Legacy bot v9", "Legacy bot v9"]);
        assert_eq!(
            client.game_over_message().as_deref(),
            Some(expected_message.as_str())
        );
        let before = SurfaceSortieScenario::observe(&client.sortie.state);
        let brains_before: Vec<_> = client
            .pilots
            .iter()
            .map(|p| p.telemetry().clone())
            .collect();
        client.step(
            &[SurfaceSortieAction {
                primary_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            Duration::from_secs(1),
        );
        assert_eq!(
            SurfaceSortieScenario::observe(&client.sortie.state).payload,
            before.payload
        );
        assert_eq!(
            client
                .pilots
                .iter()
                .map(|p| p.telemetry().clone())
                .collect::<Vec<_>>(),
            brains_before
        );
        let reset = create_match(
            42,
            &settings,
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        assert!(!reset.is_game_over());
        assert_eq!(reset.game_over_message(), None);
        assert_eq!(reset.round_result(), None);
        let reset = reset
            .as_any()
            .downcast_ref::<MaterialMissionClientScenario>()
            .unwrap();
        assert_eq!(reset.sortie.state.observation(0).tick, 0);
        assert!(
            reset
                .sortie
                .state
                .match_observation()
                .unwrap()
                .pilots
                .iter()
                .all(|p| p.alive() && p.health == 100.0)
        );
    }

    #[test]
    fn mission_hosts_own_bot_inputs_preserve_pause_and_reset_and_render_destinations() {
        for (duel, arena) in [(false, false), (true, false), (false, true), (true, true)] {
            let settings = Settings::default();
            let mut host = create(42, &settings, duel, arena);
            let host = host
                .as_any_mut()
                .downcast_mut::<MaterialMissionClientScenario>()
                .unwrap();
            let before = host.pilots[1].telemetry().clone();
            assert_eq!(host.registration().capabilities.game_over, arena);
            assert_eq!(host.sortie.state.match_observation().is_some(), arena);
            assert!(!host.is_game_over());
            let input = [SurfaceWeaponAction {
                laser: true,
                cannon: true,
            }
            .encode(PlayerId::PLAYER_2)];
            host.step(&input, Duration::ZERO);
            assert_eq!(host.pilots[1].telemetry(), &before);
            assert_eq!(host.sortie.state.observation(0).tick, 0);
            for _ in 0..120 {
                host.step(&input, Duration::from_nanos(16_666_667));
            }
            if arena {
                assert_eq!(
                    host.sortie.state.mission_observation(0, None).planets.len(),
                    3
                );
                assert!(host.pilots[1].telemetry().target.is_some());
                assert_eq!(host.pilots[0].telemetry().target.is_some(), duel);
            } else {
                assert_eq!(host.pilots[1].telemetry().target, Some(0));
                assert_eq!(
                    host.pilots[0].telemetry().target,
                    if duel { Some(1) } else { None }
                );
            }
            assert_eq!(host.sortie.state.combat_telemetry(1).shells_fired, 0);
            let frames = host.render_frames(Viewport::new(800.0, 480.0));
            assert_eq!(
                super::hud::has_bot_diagnostic(&frames, 1),
                super::hud::bot_diagnostics_enabled()
            );
            let reset = create(42, &settings, duel, arena);
            let reset = reset
                .as_any()
                .downcast_ref::<MaterialMissionClientScenario>()
                .unwrap();
            assert_eq!(reset.pilots[1].telemetry(), &before);
            assert!(!reset.is_game_over());
            if arena {
                assert!(
                    reset
                        .sortie
                        .state
                        .match_observation()
                        .unwrap()
                        .pilots
                        .iter()
                        .all(|p| p.health == 100.0 && p.alive())
                );
            }
        }
    }

    fn match_state(client: &dyn ClientScenario) -> &SurfaceSortieState {
        let client = client.as_any();
        let client = client.downcast_ref::<MaterialMissionClientScenario>();
        &client.unwrap().sortie.state
    }

    #[test]
    fn wildlife_needs_water_and_repeats_on_rematch_for_both_start_modes() {
        let start = |registration: &'static ScenarioRegistration, water, wildlife| {
            let mut settings = Settings::default();
            settings.material_combat.water = water;
            settings.spacewars_match.wildlife = wildlife;
            settings.spacewars_match.plants = false;
            registration
                .create(
                    18,
                    &settings,
                    Viewport::new(800., 480.),
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        for registration in [&MATCH_REGISTRATION, &PLANETARY_REGISTRATION] {
            let dry = start(registration, false, true);
            let empty = start(registration, true, false);
            let live = start(registration, true, true);
            let repeat = start(registration, true, true);
            for disabled in [dry, empty] {
                assert!(
                    disabled
                        .runtime_diagnostics()
                        .contains("match_wildlife=off")
                );
                assert_eq!(match_state(&*disabled).lake_fish().count(), 0);
            }
            assert!(live.runtime_diagnostics().contains("match_wildlife=on"));
            assert!(live.runtime_diagnostics().contains("lake_fish=6"));
            assert!(
                match_state(&*live)
                    .lake_fish()
                    .eq(match_state(&*repeat).lake_fish())
            );
        }
    }

    #[test]
    fn lake_climate_applies_with_plants_off_and_requires_an_atmosphere() {
        use engine_common::MatchClimate;
        let run = |climate, air, plants| {
            let mut settings = Settings::default();
            settings.spacewars_match.climate = climate;
            settings.spacewars_match.atmospheres = air;
            settings.spacewars_match.plants = plants;
            let mut client = MATCH_REGISTRATION
                .create(
                    18,
                    &settings,
                    Viewport::new(800., 480.),
                    ScenarioStartMode::Normal,
                )
                .unwrap();
            assert!(
                client
                    .runtime_diagnostics()
                    .contains("planetary_water_vapor=0.000")
            );
            for _ in 0..60 {
                client.step(&[], Duration::from_nanos(16_666_667));
            }
            let state = match_state(&*client);
            assert_eq!(state.match_planting().is_some(), plants);
            state.planetary_water_diagnostics().unwrap().vapor_volume
        };
        let arid = run(MatchClimate::Arid, true, false);
        let humid = run(MatchClimate::Humid, true, false);
        assert!(arid > humid && humid > 0.);
        assert_eq!(arid, run(MatchClimate::Arid, true, true));
        assert_eq!(run(MatchClimate::Arid, false, false), 0.);
    }

    #[test]
    fn plants_apply_only_when_a_material_match_is_created() {
        let mut settings = Settings::default();
        assert!(
            settings.spacewars_match.plants,
            "plants default to on in fresh Spacewars match settings"
        );
        settings.spacewars_match.plants = false;
        let start = |registration: &'static ScenarioRegistration, seed, settings: &Settings| {
            registration
                .create(
                    seed,
                    settings,
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        let plain = start(&MATCH_REGISTRATION, 7, &settings);
        assert!(plain.runtime_diagnostics().contains("match_plants=off"));
        assert!(match_state(&*plain).grass_observation().is_none());
        settings.spacewars_match.plants = true;
        let mut planted = start(&MATCH_REGISTRATION, 7, &settings);
        let initial = match_state(&*planted).grass_observation().unwrap();
        let sites = match_state(&*planted).match_planting().unwrap().clone();
        assert_eq!(sites.patches.len(), 2);
        assert_eq!(sites.barren.len(), 1);
        assert!(
            planted
                .runtime_diagnostics()
                .contains(&format!("plant_barren=[{}]", sites.barren[0].planet))
        );
        assert_eq!(sites.moss.len(), 3);
        assert!(planted.runtime_diagnostics().contains("plant_moss_cells=6"));
        assert!(
            planted
                .runtime_diagnostics()
                .contains("plant_stores=[240, 240, 240]")
        );
        assert_eq!(
            match_state(&*plain).planets(),
            match_state(&*planted).planets()
        );
        assert_eq!(
            match_state(&*plain).wet_planet_indices(),
            match_state(&*planted).wet_planet_indices()
        );
        for _ in 0..60 {
            planted.step(&[], Duration::from_nanos(16_666_667));
        }
        let rematch = start(&MATCH_REGISTRATION, 7, &settings);
        assert_eq!(match_state(&*rematch).match_planting(), Some(&sites));
        assert_eq!(match_state(&*rematch).grass_observation(), Some(initial));
        let other = start(&MATCH_REGISTRATION, 42, &settings);
        assert_ne!(
            match_state(&*other).match_planting().unwrap().patches,
            sites.patches
        );
        settings.spacewars_match.climate = engine_common::MatchClimate::Arid;
        let planetary = start(&PLANETARY_REGISTRATION, 7, &settings);
        assert!(match_state(&*planetary).grass_observation().is_some());
        assert!(
            planetary
                .runtime_diagnostics()
                .contains("match_climate=Arid")
        );
        assert!(
            planted
                .runtime_diagnostics()
                .contains("match_climate=Varied")
        );
        let mut lab_settings = settings.clone();
        lab_settings.spacewars.player_1_controller = RuleBot;
        let lab = start(&TANK_CONTROL_REGISTRATION, 7, &lab_settings);
        assert!(!lab.runtime_diagnostics().contains("match_plants"));
        assert!(match_state(&*lab).match_planting().is_none());

        settings.spacewars_match.plants = false;
        assert!(planted.runtime_diagnostics().contains("match_plants=on"));
        assert!(planted.runtime_diagnostics().contains("plant_tick=1"));
        let reset = start(&MATCH_REGISTRATION, 7, &settings);
        let viewport = Viewport::new(800., 480.);
        assert_eq!(reset.render_frames(viewport), plain.render_frames(viewport));
        assert!(match_state(&*reset).match_planting().is_none());
        assert!(!reset.runtime_diagnostics().contains("match_climate="));
        assert!(match_state(&*reset).grass_observation().is_none());
    }

    #[test]
    fn only_the_match_opts_into_atmospheres_and_rematches_repeat_them() {
        let mut settings = Settings::default();
        settings.spacewars_match.plants = false;
        settings.spacewars.player_1_controller = RuleBot;
        let start = |registration: &'static ScenarioRegistration, settings: &Settings| {
            registration
                .create(
                    7,
                    settings,
                    Viewport::new(800.0, 480.0),
                    ScenarioStartMode::Normal,
                )
                .unwrap()
        };
        settings.material_combat.water = false;
        settings.spacewars_match.wind = true;
        let dry = start(&MATCH_REGISTRATION, &settings);
        let winds = match_state(&*dry).planet_winds();
        assert!(winds.iter().any(|&speed| speed != 0));
        let profiles = match_state(&*dry).atmosphere_profiles();
        assert_eq!(profiles.len(), match_state(&*dry).planets().len());
        assert!(
            !match_state(&*dry)
                .atmosphere_field()
                .unwrap()
                .layers()
                .is_empty()
        );
        settings.material_combat.water = true;
        let mut wet = start(&MATCH_REGISTRATION, &settings);
        let mut steady = settings.clone();
        steady.spacewars_match.storms = false;
        let steady = start(&MATCH_REGISTRATION, &steady);
        assert!(steady.runtime_diagnostics().contains("match_storms=off"));
        assert_eq!(match_state(&*steady).planet_winds(), winds);
        assert_eq!(
            match_state(&*steady).planets(),
            match_state(&*wet).planets()
        );
        assert!(!match_state(&*wet).wet_planet_indices().is_empty());
        assert_eq!(match_state(&*wet).atmosphere_profiles(), profiles);
        for _ in 0..10 {
            wet.step(&[], Duration::from_nanos(16_666_667));
        }
        let drag = match_state(&*wet).last_step_metrics().drag;
        // Two ships and the three separate bodies of the garrison tank.
        assert_eq!(drag.candidates, 5);
        assert!(drag.in_air > 0);
        assert_eq!(drag.rejected, 0);
        assert!(wet.runtime_diagnostics().contains("air_drag_candidates=5"));
        let active = wet.runtime_diagnostics();
        assert!(active.contains("match_atmospheres=on"));
        assert!(active.contains("match_wind=on"));
        assert!(active.contains("match_storms=on"));
        assert!(active.contains(&format!(
                "planet_wind_m_s={}",
                winds
                    .iter()
                    .map(i8::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            )));
        assert_eq!(match_state(&*wet).planet_winds(), winds);
        let names = active
            .lines()
            .find_map(|l| l.strip_prefix("planet_atmospheres="))
            .unwrap();
        assert_eq!(
            names,
            profiles
                .iter()
                .map(|p| format!("{p:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(",")
        );

        // A changed preference only applies on the next construction.
        settings.spacewars_match.atmospheres = false;
        let mut off = start(&MATCH_REGISTRATION, &settings);
        assert_eq!(match_state(&*wet).atmosphere_profiles(), profiles);
        assert!(match_state(&*off).atmosphere_profiles().is_empty());
        let mut on = settings.clone();
        on.spacewars_match.atmospheres = true;
        let fresh = start(&MATCH_REGISTRATION, &on);
        assert_eq!(match_state(&*off).planets(), match_state(&*fresh).planets());
        assert!(match_state(&*off).planet_winds().is_empty());
        assert!(off.runtime_diagnostics().contains("match_wind=off"));
        assert_eq!(match_state(&*fresh).planet_winds(), winds);
        let mut calm = on.clone();
        calm.spacewars_match.wind = false;
        let calm = start(&MATCH_REGISTRATION, &calm);
        assert!(match_state(&*calm).planet_winds().is_empty());
        assert!(calm.runtime_diagnostics().contains("match_wind=off"));
        assert!(calm.runtime_diagnostics().contains("match_storms=off"));
        assert_eq!(match_state(&*calm).atmosphere_profiles(), profiles);
        assert_eq!(
            match_state(&*calm).planets(),
            match_state(&*fresh).planets()
        );
        assert_eq!(
            match_state(&*calm).wet_planet_indices(),
            match_state(&*fresh).wet_planet_indices()
        );
        assert_eq!(
            match_state(&*off).wet_planet_indices(),
            match_state(&*fresh).wet_planet_indices()
        );
        off.step(&[], Duration::from_nanos(16_666_667));
        assert_eq!(match_state(&*off).last_step_metrics().drag.candidates, 0);
        let diagnostics = off.runtime_diagnostics();
        assert!(diagnostics.contains("match_atmospheres=off"));
        assert!(!diagnostics.contains("planet_atmospheres="));
        assert!(!diagnostics.contains("air_drag_candidates"));
        let lab = start(&TANK_CONTROL_REGISTRATION, &on);
        assert!(!lab.runtime_diagnostics().contains("match_atmospheres"));
        assert!(!lab.runtime_diagnostics().contains("match_wind"));
        assert!(!lab.runtime_diagnostics().contains("air_drag_candidates"));
        assert!(match_state(&*lab).atmosphere_profiles().is_empty());
    }

    /// The host doesn't step a paused match, as its own tests check. Here a
    /// pause is steps of no time, which change nothing in the normal match or
    /// its garrison, and play takes up from there as though it had never
    /// stopped. A rematch builds the match afresh from its seed and admits the
    /// garrison again in its second step, as the same tank at the same site,
    /// whole.
    #[test]
    fn a_pause_holds_the_garrison_and_a_rematch_admits_it_afresh() {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = RuleBot;
        settings.spacewars.player_2_controller = PlannerBot;
        let dt = Duration::from_nanos(16_666_667);
        let start = || {
            create_match(
                7,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap()
        };
        let payload = |client: &dyn ClientScenario| {
            SurfaceSortieScenario::observe(match_state(client)).payload
        };
        let tanks =
            |client: &dyn ClientScenario| match_state(client).mission_observation(0, None).tanks;
        let mut paused = start();
        let mut played = start();
        for _ in 0..120 {
            paused.step(&[], dt);
            played.step(&[], dt);
        }
        let admission = match_state(&*paused).garrison().unwrap().status;
        let GarrisonStatus::Admitted { tank, tick, .. } = admission else {
            panic!("{admission:?}");
        };
        assert_eq!(tick, 2);
        let before = (payload(&*paused), tanks(&*paused));
        assert_eq!(before.1.len(), 1);
        for _ in 0..600 {
            paused.step(&[], Duration::ZERO);
        }
        assert_eq!((payload(&*paused), tanks(&*paused)), before);
        for _ in 0..600 {
            paused.step(&[], dt);
            played.step(&[], dt);
        }
        let resumed = (payload(&*paused), tanks(&*paused));
        assert_eq!(resumed, (payload(&*played), tanks(&*played)));

        let mut rematch = start();
        let state = match_state(&*rematch);
        assert_eq!(state.observation(0).tick, 0);
        assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
        assert!(tanks(&*rematch).is_empty());
        rematch.step(&[], dt);
        rematch.step(&[], dt);
        assert_eq!(match_state(&*rematch).garrison().unwrap().status, admission);
        let fresh = tanks(&*rematch);
        assert_eq!(fresh.len(), 1);
        assert_eq!((fresh[0].id, fresh[0].health_fraction), (tank, 1.0));
    }
}
#[test]
fn flag_surveys_preserve_v13_controls_evaluation_and_physics() {
    let mut settings = Settings::default();
    settings.spacewars.player_1_controller = engine_common::SpacewarsController::ValueBot;
    settings.spacewars.player_2_controller = engine_common::SpacewarsController::ValueBot;
    settings.material_combat.asteroids.interval_seconds = 0;
    // Whether a match's shadow uses a survey depends on how the match goes,
    // so matches run seed by seed until one's does. Surveys change nothing in
    // any of them. The bots survey no planet they keep off, as they keep off
    // one a garrison holds, so these matches have none.
    let mut shadow_used_survey = false;
    for seed in [1, 99, 0] {
        let create = || {
            create_match_without_garrison(
                seed,
                &settings,
                Viewport::new(800.0, 480.0),
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap()
        };
        let mut baseline = create();
        let mut surveyed = create();
        let baseline = baseline
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        let surveyed = surveyed
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .unwrap();
        baseline.flag_surveys = None;
        for _ in 0..180 * 60 {
            let dt = Duration::from_nanos(16_666_667);
            baseline.step(&[], dt);
            surveyed.step(&[], dt);
            for seat in 0..2 {
                let owner = PlayerId::from_index(seat).unwrap();
                assert_eq!(
                    baseline.pilots[seat].telemetry(),
                    surveyed.pilots[seat].telemetry(),
                    "seed {seed}"
                );
                assert_eq!(
                    baseline.evaluation.latest(owner),
                    surveyed.evaluation.latest(owner),
                    "seed {seed}"
                );
                assert_eq!(
                    baseline.sortie.state.observation(seat),
                    surveyed.sortie.state.observation(seat),
                    "seed {seed}"
                );
                shadow_used_survey |= surveyed
                    .flag_value_shadow
                    .latest(owner)
                    .is_some_and(|r| r.admissions.iter().any(|a| a.used));
            }
            if baseline.is_game_over() {
                break;
            }
        }
        assert_eq!(
            baseline.sortie.state.match_observation(),
            surveyed.sortie.state.match_observation(),
            "seed {seed}"
        );
        if shadow_used_survey {
            assert!(surveyed.flag_surveys.as_ref().unwrap().telemetry().started > 0);
            break;
        }
    }
    assert!(shadow_used_survey);
}

#[test]
fn remote_seats_use_per_station_views_identical_actions_and_bot_takeover() {
    use crate::stations::remote::{GuestViewTarget, RemoteGamepadState};

    let mut settings = Settings::default();
    settings.spacewars.player_1_controller = engine_common::SpacewarsController::Human;
    settings.spacewars.player_2_controller = engine_common::SpacewarsController::RuleBot;
    let vp = Viewport::new(800.0, 480.0);

    let mut local_run = with_seats(
        SurfaceSortieScenario::init_material_match(19),
        19,
        &settings,
        bot_seats(&settings),
        true,
        &MATCH_REGISTRATION,
    );
    let mut remote_run = with_seats(
        SurfaceSortieScenario::init_material_match(19),
        19,
        &settings,
        bot_seats(&settings),
        true,
        &MATCH_REGISTRATION,
    );

    // Per-station views: 1-player view has 3 frames (camera + minimap + HUD),
    // spectator view (empty seats) has 5 frames (2 cameras + 2 minimaps + HUD).
    remote_run.configure_remote_seats(vec![], [Some("Guest · P1".into()), None, None, None]);
    let guest_views = remote_run
        .render_guest_views(&[
            GuestViewTarget {
                guest_id: 1,
                station: "Guest".into(),
                seats: vec![0],
                viewport: (800, 480),
            },
            GuestViewTarget {
                guest_id: 2,
                station: "Watcher".into(),
                seats: vec![],
                viewport: (480, 800),
            },
        ])
        .unwrap();
    assert_eq!(guest_views.len(), 2);
    assert_eq!(guest_views[0].1.len(), 3);
    assert_eq!(guest_views[1].1.len(), 5);
    assert_eq!(remote_run.frames(vp).len(), 5);

    // Drive seat 0 identically via local pad vs remote pad override.
    let (local_input, local_pads) = crate::input::new_shared_input();
    let (remote_input, _) = crate::input::new_shared_input();
    local_pads.borrow_mut().set_seat(
        0,
        crate::input::GamepadSeatInput {
            connected: true,
            south: true,
            dpad_left: true,
            ..Default::default()
        },
    );
    remote_input.borrow_mut().set_remote_seat_pad(
        0,
        Some(RemoteGamepadState {
            buttons: RemoteGamepadState::BIT_CONNECTED
                | RemoteGamepadState::BIT_SOUTH
                | RemoteGamepadState::BIT_DPAD_LEFT,
            ..Default::default()
        }),
    );
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..30 {
        let a_local = local_run.map_input(&mut local_input.borrow_mut(), false);
        let a_remote = remote_run.map_input(&mut remote_input.borrow_mut(), false);
        assert_eq!(a_local, a_remote);
        local_run.step(&a_local, dt);
        remote_run.step(&a_remote, dt);
    }
    assert_eq!(
        local_run.sortie.state.observation(0),
        remote_run.sortie.state.observation(0)
    );

    // Lost remote guest hands seat 0 cleanly over to a bot.
    assert!(!remote_run.bots[0]);
    assert!(remote_run.hand_seat_to_bot(0));
    assert!(remote_run.bots[0]);
    assert!(remote_run.seat_labels[0].is_none());
}

#[test]
fn four_seat_team_and_ffa_matches_build_distinct_colors_views_and_results() {
    use engine_common::{SpacewarsController, SpacewarsMatchMode};

    let vp = Viewport::new(800.0, 480.0);
    let dt = Duration::from_nanos(16_666_667);

    // 2v2 Teams: 2 local humans on Side 1 vs 2 bots on Side 2.
    let mut team_settings = Settings::default();
    team_settings
        .spacewars
        .apply_match_mode(SpacewarsMatchMode::TwoVsTwo);
    team_settings.spacewars.player_1_controller = SpacewarsController::Human;
    team_settings.spacewars.player_2_controller = SpacewarsController::Human;
    team_settings.spacewars.player_3_controller = SpacewarsController::ValueBot;
    team_settings.spacewars.player_4_controller = SpacewarsController::RecoveryBot;

    let mut team_box = MATCH_REGISTRATION
        .create(11, &team_settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    let team = team_box
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .unwrap();
    assert_eq!(team.sortie.state.player_count(), 4);
    assert!(team.sortie.state.has_teams());
    assert_eq!(team.pilots.len(), 4);
    assert_eq!(team.bots, [false, false, true, true]);
    assert_eq!(
        team.sortie.state.mission_observation(0, None).planets.len(),
        5
    );
    // All four seats receive distinct colors.
    let team_colors: Vec<_> = (0..4).map(|s| team.sortie.state.seat_color(s)).collect();
    for i in 0..4 {
        for j in (i + 1)..4 {
            assert_ne!(team_colors[i], team_colors[j]);
        }
    }
    // Single station still renders at most two panes (2 cameras + 2 minimaps + HUD).
    let frames = team.frames(vp);
    assert_eq!(frames.len(), 5);
    let overlay_texts: Vec<&str> = frames
        .last()
        .unwrap()
        .layers
        .iter()
        .flat_map(|l| &l.primitives)
        .filter_map(|p| match p {
            engine_common::RenderPrimitive::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        overlay_texts.iter().any(|t| t.starts_with("P1 · T1 · ")),
        "expected team tag on P1 HUD: {overlay_texts:?}"
    );
    assert!(
        overlay_texts.iter().any(|t| t.starts_with("P2 · T1 · ")),
        "expected team tag on P2 HUD: {overlay_texts:?}"
    );
    for _ in 0..30 {
        team.step(&[], dt);
    }

    // 4P FFA: 1 human + 3 bots on 4 distinct sides.
    let mut ffa_settings = Settings::default();
    ffa_settings
        .spacewars
        .apply_match_mode(SpacewarsMatchMode::FourPlayerFfa);
    ffa_settings.spacewars.player_1_controller = SpacewarsController::Human;
    ffa_settings.spacewars.player_2_controller = SpacewarsController::ValueBot;
    ffa_settings.spacewars.player_3_controller = SpacewarsController::RuleBot;
    ffa_settings.spacewars.player_4_controller = SpacewarsController::RecoveryBot;

    let mut ffa_box = MATCH_REGISTRATION
        .create(11, &ffa_settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    let ffa = ffa_box
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .unwrap();
    assert_eq!(ffa.sortie.state.player_count(), 4);
    assert!(!ffa.sortie.state.has_teams());
    assert_eq!(ffa.bots, [false, true, true, true]);
    let ffa_frames = ffa.frames(vp);
    assert_eq!(ffa_frames.len(), 5);
    for _ in 0..30 {
        ffa.step(&[], dt);
    }
}

#[test]
fn three_station_four_seat_match_drives_all_four_seats_renders_per_station_views_and_hands_off() {
    use crate::stations::remote::{GuestViewTarget, RemoteGamepadState};
    use engine_common::{SpacewarsController, SpacewarsMatchMode};

    let vp = Viewport::new(800.0, 480.0);
    let dt = Duration::from_nanos(16_666_667);

    // 4-seat 2v2 across 3 stations:
    //   Host:   P1 (local human, Side 1)
    //   GuestB: P2 (remote human, Side 1) at 800x480
    //   GuestA: P3 & P4 (two remote humans sharing a cabinet, Side 2) at 1024x768
    let mut settings = Settings::default();
    settings
        .spacewars
        .apply_match_mode(SpacewarsMatchMode::TwoVsTwo);
    settings.spacewars.player_1_controller = SpacewarsController::Human;
    settings.spacewars.player_2_controller = SpacewarsController::Human;
    settings.spacewars.player_3_controller = SpacewarsController::Human;
    settings.spacewars.player_4_controller = SpacewarsController::Human;

    let mut match_box = MATCH_REGISTRATION
        .create(23, &settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    let host = match_box
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .unwrap();
    assert_eq!(host.bots, [false, false, false, false]);

    host.configure_remote_seats(
        vec![0],
        [
            None,
            Some("GuestB · P1".into()),
            Some("GuestA · P1".into()),
            Some("GuestA · P2".into()),
        ],
    );

    // Host has 1 local human -> 1 full-screen pane (3 frames).
    assert_eq!(host.frames(vp).len(), 3);

    // GuestA (2 seats) gets 5 frames; GuestB (1 seat) gets 3 frames.
    let guest_views = host
        .render_guest_views(&[
            GuestViewTarget {
                guest_id: 1,
                station: "GuestA".into(),
                seats: vec![2, 3],
                viewport: (1024, 768),
            },
            GuestViewTarget {
                guest_id: 2,
                station: "GuestB".into(),
                seats: vec![1],
                viewport: (800, 480),
            },
        ])
        .unwrap();
    assert_eq!(guest_views.len(), 2);
    assert_eq!(guest_views[0].1.len(), 5);
    assert_eq!(guest_views[1].1.len(), 3);

    // Drive all 4 seats simultaneously (local pad 0 + remote pads 1, 2, 3).
    let (input, local_pads) = crate::input::new_shared_input();
    local_pads.borrow_mut().set_seat(
        0,
        crate::input::GamepadSeatInput {
            connected: true,
            dpad_left: true,
            ..Default::default()
        },
    );
    input.borrow_mut().set_remote_seat_pad(
        1,
        Some(RemoteGamepadState {
            buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_DPAD_RIGHT,
            ..Default::default()
        }),
    );
    input.borrow_mut().set_remote_seat_pad(
        2,
        Some(RemoteGamepadState {
            buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_SOUTH,
            ..Default::default()
        }),
    );
    input.borrow_mut().set_remote_seat_pad(
        3,
        Some(RemoteGamepadState {
            buttons: RemoteGamepadState::BIT_CONNECTED | RemoteGamepadState::BIT_DPAD_LEFT,
            ..Default::default()
        }),
    );

    let actions = host.map_input(&mut input.borrow_mut(), false);
    let moves: Vec<_> = actions
        .iter()
        .filter_map(SurfaceSortieAction::decode)
        .collect();
    assert_eq!(moves.len(), 4);
    assert_eq!(
        moves
            .iter()
            .find(|(p, _)| *p == PlayerId::PLAYER_1)
            .unwrap()
            .1
            .horizontal,
        -1.0
    );
    assert_eq!(
        moves
            .iter()
            .find(|(p, _)| *p == PlayerId::PLAYER_2)
            .unwrap()
            .1
            .horizontal,
        1.0
    );
    assert!(
        moves
            .iter()
            .find(|(p, _)| *p == PlayerId::PLAYER_3)
            .unwrap()
            .1
            .primary_held
    );
    assert_eq!(
        moves
            .iter()
            .find(|(p, _)| *p == PlayerId::PLAYER_4)
            .unwrap()
            .1
            .horizontal,
        -1.0
    );
    for _ in 0..20 {
        let a = host.map_input(&mut input.borrow_mut(), false);
        host.step(&a, dt);
    }

    // Lost GuestA hands both of its seats (2 and 3) over to bots cleanly.
    assert!(host.hand_seat_to_bot(2));
    assert!(host.hand_seat_to_bot(3));
    assert_eq!(host.bots, [false, false, true, true]);
    assert!(host.seat_labels[2].is_none());
    assert!(host.seat_labels[3].is_none());
    assert_eq!(host.seat_labels[1].as_deref(), Some("GuestB · P1"));
}

#[cfg(test)]
#[test]
fn planetary_start_setting_and_shortcut_launch_live_match_with_foundry_bot_handoff() {
    let viewport = Viewport::new(800.0, 480.0);
    let dt = Duration::from_nanos(16_666_667);
    fn state_of(client: &dyn ClientScenario) -> &SurfaceSortieState {
        &client
            .as_any()
            .downcast_ref::<MaterialMissionClientScenario>()
            .expect("MaterialMissionClientScenario")
            .sortie
            .state
    }

    // Default Ships start preserves existing Spacewars match behavior verbatim.
    let default_settings = Settings::default();
    let default_box = MATCH_REGISTRATION
        .create(42, &default_settings, viewport, ScenarioStartMode::Normal)
        .expect("default spacewars match");
    let default_diag = default_box.runtime_diagnostics();
    assert!(default_diag.contains("match_start=ships"));
    assert!(!default_diag.contains("planetary_p"));
    assert!(!state_of(&*default_box).is_planetary_start());

    // Opt-in MatchStart::Planetary via Spacewars Settings starts both seats on
    // foot atop unbolted Field Foundries on their distinct orbiting planets.
    let mut settings = Settings::default();
    settings.spacewars.player_1_controller = engine_common::SpacewarsController::Human;
    settings.spacewars.player_2_controller = engine_common::SpacewarsController::ValueBot;
    settings.spacewars_match.start = engine_common::MatchStart::Planetary;

    let mut match_box = MATCH_REGISTRATION
        .create(42, &settings, viewport, ScenarioStartMode::Normal)
        .expect("planetary start spacewars match");
    let diag = match_box.runtime_diagnostics();
    assert!(diag.contains("match_start=planetary"));
    assert!(!diag.contains("planetary_p1_stage="));
    assert!(diag.contains("planetary_p2_stage=AnchorFoundry"));
    assert!(!match_box.render_frames(viewport).is_empty());

    let host = match_box
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .expect("MaterialMissionClientScenario");
    assert!(host.sortie.state.is_planetary_start());
    assert!(host.planetary_launchers[0].is_none());
    assert!(host.planetary_launchers[1].is_some());
    assert!(host.bot_label(1).starts_with("Planetary · "));

    // Step 100 ticks: P2's autonomous FoundryLauncher anchors its Field Foundry
    // on its moving planet while P1 remains under human control.
    for _ in 0..100 {
        host.step(&[], dt);
    }
    assert!(
        host.sortie
            .state
            .heavy_launch(1)
            .unwrap()
            .foundry
            .unwrap()
            .anchored,
        "bot seat 1 should anchor its Field Foundry during Planetary Start"
    );
    // Handing human seat 0 to a bot mid-match resumes FoundryLauncher cleanly.
    assert!(host.hand_seat_to_bot(0));
    assert!(host.planetary_launchers[0].is_some());
    assert!(host.runtime_diagnostics().contains("planetary_p1_stage="));

    // Continue stepping until seat 1 finishes smelting (including the 45 kg
    // StarshipCore), launches through the atmosphere, stage-separates into its
    // live Spacewars starship, and hands off seamlessly to MissionBot.
    assert!(
        host.sortie
            .state
            .heavy_launch(1)
            .is_some_and(|o| o.scratch_ship && o.target_ship.is_none())
    );
    let mut handed_off = false;
    for _ in 0..32_000 {
        host.step(&[], dt);
        if host.sortie.state.heavy_launch(1).is_some_and(|o| o.boarded)
            && host.planetary_launchers[1].is_none()
        {
            handed_off = true;
            break;
        }
    }
    assert!(
        handed_off,
        "bot seat 1 should complete Planetary Start, board its orbiting starship, and hand off to MissionBot: stages=[{:?}, {:?}], obs0={:?}, obs1={:?}",
        host.planetary_launchers[0].map(|l| l.stage()),
        host.planetary_launchers[1].map(|l| l.stage()),
        host.sortie.state.heavy_launch(0),
        host.sortie.state.heavy_launch(1),
    );
    assert!(!host.bot_label(1).starts_with("Planetary · "));
    assert_eq!(
        host.sortie.state.location(1),
        scenario_spacewars::surface_sortie::PilotLocation::Aboard(
            scenario_spacewars::surface_sortie::VehicleId(1)
        )
    );
    // Step 60 more ticks under MissionBot to verify live post-boarding flight.
    for _ in 0..60 {
        host.step(&[], dt);
    }
    assert!(host.planetary_launchers[1].is_none());
    assert!(host.outpost_builders[1].is_none());
    assert_eq!(
        forward_outpost_stage_summary(ForwardOutpostStage::DeployFoundry),
        "Deploy Foundry"
    );
    assert_eq!(
        forward_outpost_stage_summary(ForwardOutpostStage::BoardShip),
        "Board Ship"
    );
    assert!(!host.render_frames(viewport).is_empty());

    // The `spacewars-planetary` shortcut launches Planetary Start even when
    // saved MatchSettings.start is still Ships.
    let shortcut = PLANETARY_REGISTRATION
        .create(7, &default_settings, viewport, ScenarioStartMode::Normal)
        .expect("spacewars-planetary shortcut");
    assert_eq!(shortcut.registration().id, "spacewars-planetary");
    assert!(
        shortcut
            .runtime_diagnostics()
            .contains("match_start=planetary")
    );
    assert!(state_of(&*shortcut).is_planetary_start());
}

#[cfg(test)]
#[test]
fn planetary_start_has_zero_pre_placed_ships_and_blocks_pre_launch_recovery() {
    let viewport = Viewport::new(1024.0, 768.0);
    let dt = Duration::from_nanos(16_666_667);
    let mut settings = Settings::default();
    settings.spacewars_match.start = engine_common::MatchStart::Planetary;
    settings.spacewars.player_1_controller = engine_common::SpacewarsController::Human;
    settings.spacewars.player_2_controller = engine_common::SpacewarsController::RuleBot;

    let mut scenario = MATCH_REGISTRATION
        .create(42, &settings, viewport, ScenarioStartMode::Normal)
        .expect("planetary start bot match");
    let host = scenario
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .expect("MaterialMissionClientScenario");
    assert!(host.planetary_launchers[0].is_none());
    assert!(host.planetary_launchers[1].is_some());

    // Zero pre-placed starships in orbit at tick 0: neither seat has a live
    // vehicle to scuttle, and standing idle never conjures a free starship.
    assert!(!host.sortie.state.scuttle_vehicle(0));
    assert!(!host.sortie.state.scuttle_vehicle(1));
    for _ in 0..360 {
        host.step(&[], dt);
    }
    assert!(
        host.sortie
            .state
            .heavy_launch(0)
            .is_some_and(|obs| obs.scratch_ship && obs.target_ship.is_none() && !obs.boarded)
    );
    assert!(
        host.planetary_launchers[1].is_some(),
        "bot seat 1 stays in FoundryLauncher until first scratch-built launch completes"
    );
    assert!(
        host.sortie
            .state
            .observation(0)
            .recovery
            .is_some_and(|r| r.rebuilds == 0),
        "human seat 0 must not conjure a free ship via recovery before launching"
    );
}

#[cfg(test)]
#[test]
fn four_seat_all_bot_planetary_start_initializes_renders_and_anchors_cleanly() {
    use engine_common::{MatchStart, SpacewarsController, SpacewarsMatchMode};

    let vp = Viewport::new(1280.0, 720.0);
    let dt = Duration::from_nanos(16_666_667);

    for (mode, seed) in [
        (SpacewarsMatchMode::FourPlayerFfa, 42u64),
        (SpacewarsMatchMode::TwoVsTwo, 7u64),
    ] {
        let mut settings = Settings::default();
        settings.spacewars.apply_match_mode(mode);
        settings.spacewars_match.start = MatchStart::Planetary;
        settings.spacewars.player_1_controller = SpacewarsController::ValueBot;
        settings.spacewars.player_2_controller = SpacewarsController::ValueBot;
        settings.spacewars.player_3_controller = SpacewarsController::ValueBot;
        settings.spacewars.player_4_controller = SpacewarsController::ValueBot;

        let mut match_box = MATCH_REGISTRATION
            .create(seed, &settings, vp, ScenarioStartMode::Normal)
            .expect("4-seat all-bot Planetary Start match");
        let diag = match_box.runtime_diagnostics();
        assert!(diag.contains("match_start=planetary"), "{diag}");
        for seat in 1..=4 {
            assert!(
                diag.contains(&format!("planetary_p{seat}_stage=AnchorFoundry")),
                "mode={mode:?} seed={seed} missing P{seat} planetary launcher: {diag}"
            );
            assert!(
                diag.contains(&format!("planetary_p{seat}_doctrine=")),
                "mode={mode:?} seed={seed} missing P{seat} planetary doctrine: {diag}"
            );
        }

        let host = match_box
            .as_any_mut()
            .downcast_mut::<MaterialMissionClientScenario>()
            .expect("MaterialMissionClientScenario");
        assert_eq!(host.sortie.state.player_count(), 4);
        assert_eq!(host.bots, [true, true, true, true]);
        assert!(host.planetary_launchers.iter().all(Option::is_some));
        let assigned_doctrines: Vec<_> = (0..4)
            .map(|seat| {
                let d = host.planetary_launchers[seat].unwrap().doctrine();
                assert_eq!(d, host.pilots[seat].planetary_doctrine());
                d
            })
            .collect();
        assert!(
            assigned_doctrines
                .contains(&scenario_spacewars::surface_sortie::PlanetaryDoctrine::Rusher)
                && assigned_doctrines
                    .contains(&scenario_spacewars::surface_sortie::PlanetaryDoctrine::Balanced)
                && assigned_doctrines
                    .contains(&scenario_spacewars::surface_sortie::PlanetaryDoctrine::Fortifier),
            "4-seat match should mix Rusher, Balanced, and Fortifier doctrines: {assigned_doctrines:?}"
        );
        assert_eq!(host.frames(vp).len(), 3);
        assert!(host.spectate_single_view());
        assert!(!host.render_frames(vp).is_empty());

        for _ in 0..120 {
            host.step(&[], dt);
        }
        for seat in 0..4 {
            assert!(
                host.sortie
                    .state
                    .heavy_launch(seat)
                    .and_then(|o| o.foundry)
                    .is_some_and(|f| f.anchored),
                "mode={mode:?} seed={seed} seat {seat} must anchor its Field Foundry within 2 s"
            );
        }
        let audit = host.sortie.state.terrain_diagnostics();
        assert!(
            audit.issues.is_empty(),
            "mode={mode:?} seed={seed} terrain audit failed: {audit:?}"
        );
    }
}

#[cfg(test)]
#[test]
fn autostart_single_view_four_bot_match_renders_one_pane_even_after_remote_sync() {
    use engine_common::{SpacewarsController, SpacewarsMatchMode};

    let vp = Viewport::new(1280.0, 720.0);
    let mut settings = Settings::default();
    settings
        .spacewars
        .apply_match_mode(SpacewarsMatchMode::FourPlayerFfa);
    settings.spacewars.player_1_controller = SpacewarsController::RuleBot;
    settings.spacewars.player_2_controller = SpacewarsController::RuleBot;
    settings.spacewars.player_3_controller = SpacewarsController::ValueBot;
    settings.spacewars.player_4_controller = SpacewarsController::ValueBot;
    settings.spacewars.autostart_single_view = true;

    let mut scenario = MATCH_REGISTRATION
        .create(42, &settings, vp, ScenarioStartMode::Normal)
        .expect("single-view 4-bot match");
    assert_eq!(
        scenario.frame_layout(),
        FrameLayout::PlayerViewsWithMinimaps
    );
    assert_eq!(scenario.render_frames(vp).len(), 3);
    assert_eq!(scenario.render_frames_reference(vp).unwrap().len(), 3);
    let mut pool = engine_common::RenderPointPool::new(1 << 20);
    assert_eq!(
        scenario.render_frames_pooled(vp, &mut pool).unwrap().len(),
        3
    );

    let diag = scenario.runtime_diagnostics();
    assert!(diag.contains("match_seats=4"), "{diag}");
    assert!(diag.contains("match_visible_views=1"), "{diag}");
    assert!(
        diag.contains("match_player_1=material_mission_v9"),
        "{diag}"
    );
    assert!(
        diag.contains("match_player_2=material_mission_v9"),
        "{diag}"
    );
    assert!(
        diag.contains("match_player_3=material_mission_v13"),
        "{diag}"
    );
    assert!(
        diag.contains("match_player_4=material_mission_v13"),
        "{diag}"
    );

    // RemoteHostBridge::apply_to_scenario calls configure_remote_seats(vec![], ...)
    // on every launch and NewMatch when no remote stations are seated; that must
    // not clear the single-view autoplay layout.
    scenario.configure_remote_seats(Vec::new(), std::array::from_fn(|_| None));
    assert_eq!(scenario.render_frames(vp).len(), 3);
    assert_eq!(scenario.render_frames_reference(vp).unwrap().len(), 3);

    // The single camera pane occupies the full viewport, not a split-screen half.
    let panes = crate::render::frame_viewports(vp, 3, FrameLayout::PlayerViewsWithMinimaps);
    assert_eq!(panes[0], vp);

    // Verify the simulation worker preserves single-view across initial picture and remote sync.
    let host = scenario
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .unwrap();
    assert_eq!(host.sortie.state.player_count(), 4);
    assert_eq!(host.bots, [true, true, true, true]);

    let roster = roster_from_settings(&settings.spacewars);
    let state = SurfaceSortieScenario::init_material_match_roster(42, roster.clone());
    let owned_host = with_seats(
        state,
        42,
        &settings,
        bot_seats(&settings),
        true,
        &MATCH_REGISTRATION,
    );
    let mut worker = worker::MatchWorkerClientScenario::spawn(owned_host, vp).unwrap();
    assert_eq!(worker.render_frames(vp).len(), 3);
    worker.configure_remote_seats(Vec::new(), std::array::from_fn(|_| None));
    assert_eq!(worker.render_frames(vp).len(), 3);
    worker.shutdown_realtime();

    // An Options-configured 4-bot match (without autostart_single_view) also
    // uses the full-screen single-view spectator camera and supports live seat
    // switching via keyboard (A/D, arrows) and gamepad (LB/RB, D-pad) in both
    // direct and simulation-worker modes.
    settings.spacewars.autostart_single_view = false;
    let mut manual_all_bots = MATCH_REGISTRATION
        .create(42, &settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    assert_eq!(manual_all_bots.render_frames(vp).len(), 3);
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_visible_views=1")
    );
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_spectate_seat=1")
    );

    let pads = crate::input::SharedGamepadInput::default();
    let mut input = crate::input::ClientInput::new(pads.clone());
    input.press(crate::input::GameKey::P1TurnRight);
    let step_next = manual_all_bots.map_input(&mut input, false);
    manual_all_bots.step(&step_next, Duration::ZERO);
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_spectate_seat=2")
    );
    // Holding the key must not auto-repeat camera switches.
    let held_again = manual_all_bots.map_input(&mut input, false);
    manual_all_bots.step(&held_again, Duration::ZERO);
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_spectate_seat=2")
    );
    input.release(crate::input::GameKey::P1TurnRight);
    let _ = manual_all_bots.map_input(&mut input, false);

    // Gamepad RB advances to seat 3, and LB steps back to seat 2.
    pads.borrow_mut().replace_seats([
        crate::input::GamepadSeatInput {
            connected: true,
            right_bumper: true,
            ..Default::default()
        },
        Default::default(),
    ]);
    let pad_next = manual_all_bots.map_input(&mut input, false);
    manual_all_bots.step(&pad_next, Duration::ZERO);
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_spectate_seat=3")
    );
    pads.borrow_mut().replace_seats([
        crate::input::GamepadSeatInput {
            connected: true,
            left_bumper: true,
            ..Default::default()
        },
        Default::default(),
    ]);
    let pad_prev = manual_all_bots.map_input(&mut input, false);
    manual_all_bots.step(&pad_prev, Duration::ZERO);
    assert!(
        manual_all_bots
            .runtime_diagnostics()
            .contains("match_spectate_seat=2")
    );

    // Worker mode switches seats even while paused.
    let owned_all_bots = with_seats(
        SurfaceSortieScenario::init_material_match_roster(42, roster),
        42,
        &settings,
        bot_seats(&settings),
        true,
        &MATCH_REGISTRATION,
    );
    let mut spectate_worker = worker::MatchWorkerClientScenario::spawn(owned_all_bots, vp).unwrap();
    spectate_worker.set_realtime_paused(true);
    let worker_pads = crate::input::SharedGamepadInput::default();
    let mut worker_input = crate::input::ClientInput::new(worker_pads.clone());
    worker_input.press(crate::input::GameKey::P1TurnRight);
    let _ = spectate_worker.map_input(&mut worker_input, false);
    // Wait for worker to apply SpectateStep and publish updated diagnostics.
    let mut switched = false;
    for _ in 0..40 {
        let diag = spectate_worker.runtime_diagnostics();
        if diag.contains("match_spectate_seat=2") {
            switched = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        switched,
        "worker mode must switch spectator seat cleanly while paused"
    );
    spectate_worker.shutdown_realtime();

    // Mixed human + bot 4-seat match keeps its normal 2-pane split screen.
    settings.spacewars.player_1_controller = SpacewarsController::Human;
    let split = MATCH_REGISTRATION
        .create(42, &settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    assert_eq!(split.render_frames(vp).len(), 5);
    assert!(
        split
            .runtime_diagnostics()
            .contains("match_visible_views=2")
    );
}

#[test]
fn c3_ship_bot_flies_mission_orders_and_falls_back_cleanly_without_brain() {
    use engine_agent::creature_brains::{
        CreatureBrainEntry, CreatureBrainOrigin, LiveCreatureDriver,
    };
    use engine_common::{
        CreatureTask, SpacewarsController::C3ShipBot, SpacewarsController::RecoveryBot,
    };
    use scenario_spacewars::surface_sortie::flight::FlightControlMode;
    use spacewars_ai::c3::C3Genome;

    let vp = Viewport::new(800.0, 480.0);

    // 1. With a bound SpacewarsShip C3 brain, seat 0 drives live ticks under
    //    MissionBot's ShipOrders and switches to FlightControlMode::Learned.
    let mut settings = Settings::default();
    settings.spacewars.player_1_controller = C3ShipBot;
    settings.spacewars.player_2_controller = RecoveryBot;
    // Pin explicit "scripted" in settings first so host library state never leaks into tests.
    settings.creature_brains.spacewars_ship_brain = Some("scripted".into());
    let mut scenario = MATCH_REGISTRATION
        .create(42, &settings, vp, ScenarioStartMode::Normal)
        .unwrap();
    let host = scenario
        .as_any_mut()
        .downcast_mut::<MaterialMissionClientScenario>()
        .unwrap();
    assert_eq!(host.controller_name(0), "C3 ship bot");
    assert_eq!(host.controller_name(1), "Recovery bot v1");
    assert!(host.c3_ship.as_ref().is_some_and(|h| h.seat_enabled(0)));
    assert!(host.c3_ship.as_ref().is_some_and(|h| !h.seat_enabled(1)));

    // Step 15 ticks in fallback mode (no brain loaded) -> handback_ticks > 0, Standard mode.
    for _ in 0..15 {
        host.step(&[], Duration::from_nanos(16_666_667));
    }
    let fallback_tel = host.c3_ship.as_ref().unwrap().telemetry(0).unwrap().clone();
    assert_eq!(fallback_tel.c3_ticks, 0);
    assert!(fallback_tel.handback_ticks >= 15);
    assert_eq!(fallback_tel.last_mode, "fallback");
    assert_eq!(
        host.sortie.state.flight_control_mode(0),
        Some(FlightControlMode::Standard)
    );

    // Bind a synthetic SpacewarsShip brain directly and step 20 ticks -> C3 drives live orders.
    let genome =
        C3Genome::random_for_binding(7, 0, engine_common::brain_controls::BrainBinding::ship());
    let entry = CreatureBrainEntry::new(
        "test-ship",
        CreatureBrainOrigin {
            name: "Test Ship".into(),
            task: CreatureTask::SpacewarsShip,
            source_run_id: Some("test-run".into()),
            generation: Some(42),
            recipe: None,
            notes: None,
        },
        genome,
    )
    .unwrap();
    let driver = LiveCreatureDriver::from_entry(&entry, BodyProfile::ship()).unwrap();
    host.c3_ship
        .as_mut()
        .unwrap()
        .set_driver(0, &mut host.sortie.state, driver);
    for _ in 0..20 {
        host.step(&[], Duration::from_nanos(16_666_667));
    }
    let active_tel = host.c3_ship.as_ref().unwrap().telemetry(0).unwrap().clone();
    assert_eq!(active_tel.brain.as_deref(), Some("test-ship"));
    assert!(
        active_tel.c3_ticks > 0,
        "expected C3 ship brain to drive MissionBot orders, got {active_tel:?}"
    );
    assert_eq!(
        host.sortie.state.flight_control_mode(0),
        Some(FlightControlMode::Learned)
    );
    let diag = host.runtime_diagnostics();
    assert!(
        diag.contains("mission_c3_ship_p1={") && diag.contains("\"brain\":\"test-ship\""),
        "{diag}"
    );
    assert!(diag.contains("mission_c3_ship_p2=off"), "{diag}");
}
