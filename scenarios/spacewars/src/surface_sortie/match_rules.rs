//! Opt-in round rules. A pilot survives asset loss, but never respawns after death.
use super::*;

pub const PILOT_HEALTH: f32 = 100.0;
pub const POD_HULL_HEALTH: f32 = 100.0;
pub(super) const EJECTION_PROTECTION_TICKS: u64 = 180;
const SAFE_IMPACT_SPEED: f32 = 12.0;
pub(super) const POD_EXPOSURE: f32 = 2.0;
pub(super) const ON_FOOT_EXPOSURE: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PilotDamageCause {
    Laser,
    Missile,
    Impact,
    SolarHeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PilotDamageEvent {
    pub tick: u64,
    pub cause: PilotDamageCause,
    pub amount: f32,
    pub contact: Option<PilotDamageContact>,
}

/// The last damaging contact, captured before debris cleanup. This bounded
/// record describes the solver input; it neither changes damage nor runs queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PilotDamageContact {
    pub on_foot: bool,
    pub other_kind: &'static str,
    pub other_id: Option<u64>,
    pub point: Option<Vec2>,
    /// From the pilot toward the other body.
    pub normal: Vec2,
    pub closing_speed: f32,
    pub impulse: f32,
    pub actor_motion: Option<pilot::PilotMotion>,
    pub other_motion: Option<pilot::PilotMotion>,
}

/// Persistent through boarding, ejection and rebuilding; flags do not heal it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PilotVitals {
    pub health: f32,
    pub protected_until_tick: u64,
    pub last_damage: Option<PilotDamageEvent>,
    pub death_tick: Option<u64>,
}

impl Default for PilotVitals {
    fn default() -> Self {
        Self {
            health: PILOT_HEALTH,
            protected_until_tick: 0,
            last_damage: None,
            death_tick: None,
        }
    }
}

impl PilotVitals {
    pub fn alive(self) -> bool {
        self.death_tick.is_none()
    }

    pub(super) fn protect_ejection(&mut self, tick: u64) {
        self.protected_until_tick = tick + EJECTION_PROTECTION_TICKS;
    }

    fn damage(&mut self, amount: f32, cause: PilotDamageCause, tick: u64) {
        if !self.alive() || tick < self.protected_until_tick || !amount.is_finite() || amount <= 0.0
        {
            return;
        }
        let amount = amount.min(self.health);
        self.health -= amount;
        self.last_damage = Some(PilotDamageEvent {
            tick,
            cause,
            amount,
            contact: None,
        });
        if self.health <= 0.0 {
            self.death_tick = Some(tick);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchRoster {
    pub sides: Vec<SideId>,
}

impl MatchRoster {
    pub fn one_vs_one() -> Self {
        Self {
            sides: vec![SideId::SIDE_1, SideId::SIDE_2],
        }
    }

    pub fn two_vs_two() -> Self {
        Self {
            sides: vec![
                SideId::SIDE_1,
                SideId::SIDE_1,
                SideId::SIDE_2,
                SideId::SIDE_2,
            ],
        }
    }

    pub fn free_for_all(seats: usize) -> Self {
        assert!(
            (2..=MAX_SPACEWARS_SEATS).contains(&seats),
            "match roster seats must be in 2..={MAX_SPACEWARS_SEATS}"
        );
        Self {
            sides: SideId::ALL[..seats].to_vec(),
        }
    }

    pub fn teams(sides: &[SideId]) -> Self {
        assert!(
            (2..=MAX_SPACEWARS_SEATS).contains(&sides.len()),
            "match roster seats must be in 2..={MAX_SPACEWARS_SEATS}"
        );
        let distinct: BTreeSet<SideId> = sides.iter().copied().collect();
        assert!(
            distinct.len() >= 2,
            "match roster must include at least two distinct sides"
        );
        Self {
            sides: sides.to_vec(),
        }
    }

    pub fn seat_count(&self) -> usize {
        self.sides.len()
    }

    pub fn distinct_sides(&self) -> Vec<SideId> {
        let unique: BTreeSet<SideId> = self.sides.iter().copied().collect();
        unique.into_iter().collect()
    }

    pub fn is_standard_two_seat(&self) -> bool {
        self.sides == [SideId::SIDE_1, SideId::SIDE_2]
    }
}

/// Default round clock length by seat count. Two-seat matches keep ten minutes;
/// larger matches use a shorter clock so eliminated pilots sit out less.
pub const fn default_match_time_limit(seats: usize) -> Duration {
    match seats {
        0..=2 => Duration::from_secs(600),
        3 => Duration::from_secs(360),
        _ => Duration::from_secs(300),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchOutcome {
    Winner(PlayerId),
    SideWinner(SideId),
    Draw,
}

impl MatchOutcome {
    pub fn winning_side(self, sides: &[SideId]) -> Option<SideId> {
        match self {
            Self::Winner(player) => Some(seat_side_in(sides, player.index())),
            Self::SideWinner(side) => Some(side),
            Self::Draw => None,
        }
    }

    pub fn includes_seat(self, seat: usize, sides: &[SideId]) -> bool {
        self.winning_side(sides)
            .is_some_and(|side| side == seat_side_in(sides, seat))
    }
}

fn outcome_for_side(side: SideId, sides: &[SideId]) -> MatchOutcome {
    let mut members = sides
        .iter()
        .enumerate()
        .filter_map(|(seat, &seat_side)| (seat_side == side).then_some(seat));
    match (members.next(), members.next()) {
        (Some(seat), None) => MatchOutcome::Winner(PlayerId::from_index(seat).unwrap()),
        _ => MatchOutcome::SideWinner(side),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchEndReason {
    PilotDeath,
    SimultaneousDeaths,
    TimeLimit,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct MatchRound {
    time_limit: Option<Duration>,
    elapsed: Duration,
    reason: Option<MatchEndReason>,
    outcome: Option<MatchOutcome>,
    finished_tick: Option<u64>,
}

impl MatchRound {
    fn for_seats(seats: usize) -> Self {
        Self {
            time_limit: Some(default_match_time_limit(seats)),
            elapsed: Duration::ZERO,
            reason: None,
            outcome: None,
            finished_tick: None,
        }
    }
}

impl Default for MatchRound {
    fn default() -> Self {
        Self::for_seats(SPACEWARS_PLAYER_COUNT)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SideStanding {
    pub side: SideId,
    pub owned_planets: usize,
    pub alive_pilots: usize,
    pub total_pilots: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchRosterObservation {
    pub seat_sides: Vec<SideId>,
    pub seat_planets: Vec<usize>,
    pub sides: Vec<SideStanding>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchObservation {
    pub time_limit_seconds: Option<f64>,
    pub elapsed_seconds: f64,
    pub remaining_seconds: Option<f64>,
    pub reason: Option<MatchEndReason>,
    pub owned_planets: [usize; 2],
    pub version: u32,
    pub pilots: Vec<PilotVitals>,
    pub outcome: Option<MatchOutcome>,
    pub finished_tick: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roster: Option<MatchRosterObservation>,
}

impl MatchObservation {
    pub fn seat_count(&self) -> usize {
        self.pilots.len()
    }

    pub fn seat_side(&self, seat: usize) -> SideId {
        if let Some(roster) = &self.roster {
            seat_side_in(&roster.seat_sides, seat)
        } else {
            SideId::from_index(seat).unwrap_or(SideId::SIDE_1)
        }
    }

    pub fn seat_owned_planets(&self, seat: usize) -> usize {
        if let Some(roster) = &self.roster {
            roster.seat_planets.get(seat).copied().unwrap_or(0)
        } else {
            self.owned_planets.get(seat).copied().unwrap_or(0)
        }
    }

    pub fn side_standings(&self) -> Vec<SideStanding> {
        if let Some(roster) = &self.roster {
            return roster.sides.clone();
        }
        (0..self.pilots.len())
            .map(|seat| SideStanding {
                side: SideId::from_index(seat).unwrap_or(SideId::SIDE_1),
                owned_planets: self.owned_planets.get(seat).copied().unwrap_or(0),
                alive_pilots: usize::from(self.pilots[seat].alive()),
                total_pilots: 1,
            })
            .collect()
    }
}

impl SurfaceSortieScenario {
    /// Normal matches start with one government garrison. Player outposts
    /// must build their base and earn the cost of each tank locally.
    pub fn init_material_match(seed: u64) -> SurfaceSortieState {
        Self::with_outposts(Self::init_material_match_without_garrison(seed))
    }

    /// Bare match rules for historical comparisons and development worlds
    /// that configure their own garrison, construction or production.
    pub fn init_material_match_without_garrison(seed: u64) -> SurfaceSortieState {
        let mut state = Self::init_material_arena(seed);
        state.enable_match_rules();
        state
    }

    /// A generated layout using the same outpost rules as the normal match.
    pub fn init_material_match_layout(
        seed: u64,
        layout: mission::ArenaLayout,
    ) -> SurfaceSortieState {
        Self::with_outposts(Self::init_material_match_layout_without_garrison(
            seed, layout,
        ))
    }

    /// A match configured for two to four seats and any valid side table.
    /// Two-seat standard rosters use the 3-planet arena; three- and four-seat
    /// matches use the 5-planet arena and a shorter round clock.
    pub fn init_material_match_roster(seed: u64, roster: MatchRoster) -> SurfaceSortieState {
        let layout = if roster.seat_count() <= 2 {
            mission::ArenaLayout::STANDARD
        } else {
            mission::ArenaLayout::FOUR_SEAT
        };
        Self::init_material_match_roster_layout(seed, layout, roster)
    }

    /// A multi-seat match on an explicit layout with the normal outpost rules.
    pub fn init_material_match_roster_layout(
        seed: u64,
        layout: mission::ArenaLayout,
        roster: MatchRoster,
    ) -> SurfaceSortieState {
        Self::with_outposts(Self::init_material_match_roster_without_garrison(
            seed, layout, roster,
        ))
    }

    /// A multi-seat match on an explicit layout without garrison/base rules.
    pub fn init_material_match_roster_without_garrison(
        seed: u64,
        layout: mission::ArenaLayout,
        roster: MatchRoster,
    ) -> SurfaceSortieState {
        let mut state = Self::init_material_arena_roster(seed, layout, roster);
        state.enable_match_rules();
        state
    }

    fn with_outposts(mut state: SurfaceSortieState) -> SurfaceSortieState {
        state.enable_garrisons();
        state.enable_base_construction(BASE_BUILD_TIME);
        state.enable_tank_production(TankRecipe::default());
        state
    }

    /// A lab layout under the match's rules without a garrison, for the frozen
    /// training and evaluation worlds, which have none.
    pub fn init_material_match_layout_without_garrison(
        seed: u64,
        layout: mission::ArenaLayout,
    ) -> SurfaceSortieState {
        let mut state = Self::init_material_arena_layout(seed, layout);
        state.enable_match_rules();
        state
    }
}

impl SurfaceSortieState {
    /// Select once at initialization. Historical labs and endurance fixtures
    /// retain their survival rules unless their caller explicitly opts in.
    pub fn enable_match_rules(&mut self) {
        assert_eq!(self.world.tick, 0, "select round rules before stepping");
        assert!((2..=MAX_SPACEWARS_SEATS).contains(&self.player_count()));
        let distinct_sides: BTreeSet<SideId> = (0..self.player_count())
            .map(|seat| self.world.seat_side(seat))
            .collect();
        assert!(
            distinct_sides.len() >= 2,
            "match rules require at least two distinct sides"
        );
        assert!(self.combat_enabled());
        assert!(self.pilots.iter().all(|p| p.recovery.is_some()));
        if self.round.is_none() {
            self.round = Some(MatchRound::for_seats(self.player_count()));
            for pilot in &mut self.pilots {
                pilot.vitals = Some(PilotVitals::default());
            }
        }
    }

    pub fn set_match_time_limit(&mut self, limit: Option<Duration>) {
        assert_eq!(self.world.tick, 0, "configure the match before stepping");
        if let Some(round) = &mut self.round {
            round.time_limit = limit;
        }
    }

    pub(super) fn advance_match_time(&mut self, dt: Duration) {
        if let Some(round) = &mut self.round {
            round.elapsed = round.elapsed.saturating_add(dt);
            if let Some(limit) = round.time_limit {
                round.elapsed = round.elapsed.min(limit);
            }
        }
    }

    pub fn match_result_message(&self) -> Option<String> {
        let round = self.round.as_ref()?;
        let outcome = round.outcome?;
        Some(match (outcome, round.reason?) {
            (MatchOutcome::Winner(owner), MatchEndReason::PilotDeath) => {
                format!("Player {} wins / opposing pilot lost", owner.index() + 1)
            }
            (MatchOutcome::Winner(owner), MatchEndReason::TimeLimit) => format!(
                "Player {} wins / time limit / more planets owned",
                owner.index() + 1
            ),
            (MatchOutcome::SideWinner(side), MatchEndReason::PilotDeath) => {
                format!("Side {} wins / opposing side lost", side.number())
            }
            (MatchOutcome::SideWinner(side), MatchEndReason::TimeLimit) => format!(
                "Side {} wins / time limit / more planets owned",
                side.number()
            ),
            (MatchOutcome::Draw, MatchEndReason::TimeLimit) => {
                "Draw / time limit / equal planets".into()
            }
            _ if self.player_count() > 2 => "Draw / all pilots lost".into(),
            _ => "Draw / both pilots lost".into(),
        })
    }

    pub fn match_clock_label(&self) -> Option<String> {
        let round = self.round.as_ref()?;
        Some(match round.time_limit {
            Some(limit) => {
                let seconds = limit.saturating_sub(round.elapsed).as_secs_f64().ceil() as u64;
                format!("Time {:02}:{:02}", seconds / 60, seconds % 60)
            }
            None => "Time unlimited".into(),
        })
    }

    pub(super) fn seat_owned_planet_counts(&self) -> Vec<usize> {
        (0..self.player_count())
            .map(|seat| {
                self.world
                    .planets
                    .iter()
                    .filter(|planet| planet.owner_id == Some(seat))
                    .count()
            })
            .collect()
    }

    fn owned_planet_counts(&self) -> [usize; 2] {
        std::array::from_fn(|seat| {
            self.world
                .planets
                .iter()
                .filter(|planet| planet.owner_id == Some(seat))
                .count()
        })
    }

    fn is_standard_two_seat_roster(&self) -> bool {
        self.player_count() == 2
            && self.world.seat_side(0) == SideId::SIDE_1
            && self.world.seat_side(1) == SideId::SIDE_2
    }

    fn side_standings(&self, seat_planets: &[usize]) -> Vec<SideStanding> {
        let mut by_side: BTreeMap<SideId, SideStanding> = BTreeMap::new();
        for (seat, pilot) in self.pilots.iter().enumerate() {
            let side = self.world.seat_side(seat);
            let entry = by_side.entry(side).or_insert(SideStanding {
                side,
                owned_planets: 0,
                alive_pilots: 0,
                total_pilots: 0,
            });
            entry.owned_planets += seat_planets.get(seat).copied().unwrap_or(0);
            entry.alive_pilots += usize::from(pilot.vitals.is_none_or(PilotVitals::alive));
            entry.total_pilots += 1;
        }
        by_side.into_values().collect()
    }

    pub fn match_outcome(&self) -> Option<MatchOutcome> {
        self.round.as_ref().and_then(|round| round.outcome)
    }

    pub fn match_observation(&self) -> Option<MatchObservation> {
        let round = self.round.as_ref()?;
        let roster = (!self.is_standard_two_seat_roster()).then(|| {
            let seat_planets = self.seat_owned_planet_counts();
            let seat_sides = (0..self.player_count())
                .map(|seat| self.world.seat_side(seat))
                .collect();
            let sides = self.side_standings(&seat_planets);
            MatchRosterObservation {
                seat_sides,
                seat_planets,
                sides,
            }
        });
        Some(MatchObservation {
            version: 2,
            time_limit_seconds: round.time_limit.map(|limit| limit.as_secs_f64()),
            elapsed_seconds: round.elapsed.as_secs_f64(),
            remaining_seconds: round
                .time_limit
                .map(|limit| limit.saturating_sub(round.elapsed).as_secs_f64()),
            reason: round.reason,
            owned_planets: self.owned_planet_counts(),
            pilots: self
                .pilots
                .iter()
                .map(|p| p.vitals.expect("match pilot"))
                .collect(),
            outcome: round.outcome,
            finished_tick: round.finished_tick,
            roster,
        })
    }

    pub(super) fn mission_match_context(&self) -> Option<mission::MissionMatchContext> {
        let round = self.round.as_ref()?;
        let seats = (!self.is_standard_two_seat_roster()).then(|| {
            let seat_planets = self.seat_owned_planet_counts();
            self.pilots
                .iter()
                .enumerate()
                .map(|(seat, pilot)| {
                    let vitals = pilot.vitals.unwrap();
                    mission::SeatMatchContext {
                        owner: pilot.owner,
                        side: self.world.seat_side(seat),
                        owned_planets: seat_planets[seat],
                        alive: vitals.alive(),
                        health: vitals.health,
                    }
                })
                .collect()
        });
        Some(mission::MissionMatchContext {
            remaining_seconds: round
                .time_limit
                .map(|limit| limit.saturating_sub(round.elapsed).as_secs_f64()),
            owned_planets: self.owned_planet_counts(),
            pilots_alive: std::array::from_fn(|i| self.pilots[i].vitals.unwrap().alive()),
            pilot_health: std::array::from_fn(|i| self.pilots[i].vitals.unwrap().health),
            finished: round.outcome.is_some(),
            seats,
        })
    }

    /// Evaluate all pilots only after all damage in the shared physics step.
    pub(super) fn finish_round(&mut self, evaluate_timeout: bool) -> bool {
        if self.round.is_none() {
            return false;
        }
        if let Some(bed) = &mut self.grass {
            for pilot in &mut self.pilots {
                if !pilot.vitals.unwrap().alive()
                    && let Some(seed) = pilot.carried_seed.take()
                {
                    bed.lose_seed(seed);
                }
            }
        }
        let seat_planets = self.seat_owned_planet_counts();
        let standings = self.side_standings(&seat_planets);
        let living_sides: Vec<SideStanding> = standings
            .iter()
            .copied()
            .filter(|side| side.alive_pilots > 0)
            .collect();
        let sides_table = self.world.sides.clone();
        let result = {
            let round = self.round.as_ref().unwrap();
            match living_sides.as_slice() {
                [] => Some((MatchOutcome::Draw, MatchEndReason::SimultaneousDeaths)),
                [only] => Some((
                    outcome_for_side(only.side, &sides_table),
                    MatchEndReason::PilotDeath,
                )),
                _ if evaluate_timeout
                    && round.time_limit.is_some_and(|limit| round.elapsed >= limit) =>
                {
                    let best_planets = living_sides
                        .iter()
                        .map(|side| side.owned_planets)
                        .max()
                        .unwrap_or(0);
                    let leaders: Vec<SideId> = living_sides
                        .iter()
                        .filter(|side| side.owned_planets == best_planets)
                        .map(|side| side.side)
                        .collect();
                    let outcome = match leaders.as_slice() {
                        [winner] => outcome_for_side(*winner, &sides_table),
                        _ => MatchOutcome::Draw,
                    };
                    Some((outcome, MatchEndReason::TimeLimit))
                }
                _ => None,
            }
        };
        if let Some((outcome, reason)) = result {
            let round = self.round.as_mut().unwrap();
            round.outcome = Some(outcome);
            round.reason = Some(reason);
        }
        let outcome = self.round.as_ref().unwrap().outcome;
        if outcome.is_none() {
            // Mark newly eliminated pilots immediately so they sit out while
            // the remaining sides continue the round.
            for pilot in &mut self.pilots {
                if !pilot.vitals.unwrap().alive() {
                    let seat = pilot.owner.index();
                    self.world.players[seat].eliminated = true;
                    pilot.controls_armed = false;
                    pilot.control = SpacelingControl::default();
                    let ship = &mut self.world.ships[pilot.vehicle.0];
                    ship.set_thrust(0.0);
                    ship.set_turn(0.0);
                    ship.set_brake(0.0);
                    ship.set_laser(false);
                    ship.set_cannon(false);
                    ship.laser_beam = None;
                }
            }
            return false;
        }
        self.round.as_mut().unwrap().finished_tick = Some(self.world.tick);
        self.world.winner = match outcome {
            Some(MatchOutcome::Winner(owner)) => Some(owner.index()),
            Some(MatchOutcome::SideWinner(side)) => self
                .pilots
                .iter()
                .find(|p| {
                    p.vitals.unwrap().alive() && self.world.seat_side(p.owner.index()) == side
                })
                .or_else(|| {
                    self.pilots
                        .iter()
                        .find(|p| self.world.seat_side(p.owner.index()) == side)
                })
                .map(|p| p.owner.index()),
            _ => None,
        };
        for pilot in &mut self.pilots {
            self.world.players[pilot.owner.index()].eliminated = !pilot.vitals.unwrap().alive();
            pilot.controls_armed = false;
            pilot.control = SpacelingControl::default();
            let ship = &mut self.world.ships[pilot.vehicle.0];
            ship.set_thrust(0.0);
            ship.set_turn(0.0);
            ship.set_brake(0.0);
            ship.set_laser(false);
            ship.set_cannon(false);
            ship.laser_beam = None;
        }
        true
    }
}

/// Match pods use the vehicle's life as hull health. Historical labs retain
/// their invulnerable pods. An empty pod and its external pilot can both be hit.
fn damage_targets(
    world: &SpacewarsState,
    pilot: &SurfacePilot,
) -> impl Iterator<Item = (MechanicalEntity, f32)> + use<> {
    let ship = &world.ships[pilot.vehicle.0];
    let matched = pilot.vitals.is_some();
    [
        (matched && pilot.on_foot()).then_some((
            MechanicalEntity::Spaceling(pilot.owner.index()),
            ON_FOOT_EXPOSURE,
        )),
        (matched && !ship.dead && ship.form == ShipForm::EscapePod)
            .then_some((MechanicalEntity::Ship(pilot.vehicle.0), POD_EXPOSURE)),
    ]
    .into_iter()
    .flatten()
}

/// A match's pod or pilot on foot that weapons can harm, and whether its
/// ejection protection covers it in this step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Exposed {
    pub entity: MechanicalEntity,
    pub health: f32,
    pub protected: bool,
}

/// The pods and pilots on foot that this step's weapons can harm, as
/// [`damage_target`] would charge them.
pub(crate) fn exposed(world: &SpacewarsState, pilots: &[SurfacePilot]) -> Vec<Exposed> {
    let mut exposed = Vec::new();
    for pilot in pilots {
        let Some(vitals) = pilot.vitals else {
            continue;
        };
        for (entity, _) in damage_targets(world, pilot) {
            exposed.push(Exposed {
                entity,
                health: match entity {
                    MechanicalEntity::Spaceling(_) => vitals.health,
                    _ => world.ships[pilot.vehicle.0].life,
                },
                protected: world.tick + 1 < vitals.protected_until_tick
                    && (pilot.aboard_ship() || matches!(entity, MechanicalEntity::Spaceling(_))),
            });
        }
    }
    exposed
}

fn damage_target(
    world: &mut SpacewarsState,
    pilot: &mut SurfacePilot,
    entity: MechanicalEntity,
    amount: f32,
    cause: PilotDamageCause,
) {
    let vitals = pilot.vitals.as_mut().unwrap();
    if matches!(entity, MechanicalEntity::Spaceling(_)) {
        vitals.damage(amount, cause, world.tick + 1);
    } else if (world.tick + 1 >= vitals.protected_until_tick || !pilot.aboard_ship())
        && amount.is_finite()
        && amount > 0.0
    {
        // The pilot's protection cannot shield a parked pod from afar.
        let ship = &mut world.ships[pilot.vehicle.0];
        if cause == PilotDamageCause::SolarHeat && pilot.aboard_ship() && ship.life > 0.0 {
            pilot.damage.last_solar_damage_tick = Some(world.tick + 1);
        }
        ship.life = (ship.life - amount).max(0.0);
        // Release the occupant only after this shared damage step. No remaining
        // hits or excess damage from the destroyed hull spill into pilot health.
    }
}

/// Called before full-ship deaths change those vehicles into pods. A shot
/// that destroys the full ship never also damages its newly ejected pilot.
pub(crate) fn apply_lasers(world: &mut SpacewarsState, pilots: &mut [SurfacePilot]) {
    for pilot in pilots {
        for (entity, _) in damage_targets(world, pilot) {
            for index in 0..world.laser_hits.len() {
                let hit = world.laser_hits[index];
                let target = match hit.target {
                    LaserTarget::Ship(index) => MechanicalEntity::Ship(index),
                    LaserTarget::Spaceling(index) => MechanicalEntity::Spaceling(index),
                    _ => continue,
                };
                // A beam's charge already counts how exposed the target is.
                if target == entity {
                    damage_target(world, pilot, entity, hit.damage, PilotDamageCause::Laser);
                }
            }
        }
    }
}

/// Charges a match's pods and pilots on foot what payloads' blasts cost them,
/// as [`apply_lasers`] charges a beam's, before full-ship deaths change those
/// vehicles into pods.
pub(crate) fn apply_blasts(world: &mut SpacewarsState, pilots: &mut [SurfacePilot]) {
    for pilot in pilots {
        for (entity, _) in damage_targets(world, pilot) {
            for index in 0..world.blast_hits.len() {
                let hit = world.blast_hits[index];
                // A blast's charge already counts how exposed the target is.
                if hit.target == entity {
                    damage_target(world, pilot, entity, hit.health, PilotDamageCause::Missile);
                }
            }
        }
    }
}

/// Solver contacts supply actual closing speed; resting support and manifold
/// duplicates cannot drain health. Consume a missile once on an exposed actor.
pub(crate) fn apply_contacts(
    world: &mut SpacewarsState,
    pilots: &mut [SurfacePilot],
    contacts: &[MechanicalContact],
) {
    if !pilots.iter().any(|p| p.vitals.is_some()) {
        return;
    }
    let mut spent_shells = BTreeSet::new();
    let mut external_hits = Vec::new();
    for contact in strongest_entity_contacts(contacts).into_values() {
        for pilot in pilots.iter_mut() {
            for (entity, exposure) in damage_targets(world, pilot) {
                let other = if contact.a == entity {
                    contact.b
                } else if contact.b == entity {
                    contact.a
                } else {
                    continue;
                };
                let debris = if let MechanicalEntity::Debris(id) = other {
                    world
                        .debris
                        .iter()
                        .enumerate()
                        .find(|(_, d)| d.physics_id == id)
                        .map(|(index, d)| (index, *d))
                } else {
                    None
                };
                let (amount, cause) = if let Some((index, shell)) =
                    debris.filter(|(_, d)| d.kind == DebrisKind::Shell)
                {
                    // A shell's hit is its shot's, on the body the shot
                    // stopped on alone, even if the shell grazed the body in
                    // the preceding rearm window (#784). Its shell died with
                    // the shot.
                    let Some(amount) = shots::charged(world, shell.physics_id, entity) else {
                        continue;
                    };
                    if !spent_shells.insert(index) {
                        continue;
                    }
                    if matches!(entity, MechanicalEntity::Spaceling(_)) {
                        external_hits.push((pilot.vehicle.0, shell.seat()));
                    }
                    (amount, PilotDamageCause::Missile)
                } else if !contact.started {
                    continue;
                } else if debris.is_some_and(|(_, d)| d.damage_scalar == 0.0) {
                    // Breakup pieces already have zero direct damage in
                    // Spacewars. Their physical shove can still cause a crash.
                    (0.0, PilotDamageCause::Impact)
                } else {
                    (
                        ((contact.closing_speed - SAFE_IMPACT_SPEED) * exposure)
                            .clamp(0.0, PILOT_HEALTH),
                        PilotDamageCause::Impact,
                    )
                };
                let before = pilot.vitals.unwrap().health;
                damage_target(world, pilot, entity, amount, cause);
                let on_foot = pilot.on_foot();
                let vitals = pilot.vitals.as_mut().unwrap();
                if vitals.health < before {
                    let (other_kind, other_id) = match other {
                        MechanicalEntity::World => ("world", None),
                        MechanicalEntity::Body(BodyId::Sun) => ("sun", None),
                        MechanicalEntity::Body(BodyId::Planet(i)) => ("planet", Some(i as u64)),
                        MechanicalEntity::TerrainFragment(i) => ("terrain_fragment", Some(i)),
                        MechanicalEntity::Ship(i) => ("ship", Some(i as u64)),
                        MechanicalEntity::Spaceling(i) => ("spaceling", Some(i as u64)),
                        MechanicalEntity::Tank(i) => ("tank", Some(i)),
                        MechanicalEntity::Base(i) => ("base", Some(i)),
                        MechanicalEntity::Debris(i) => (
                            debris.map_or("debris", |(_, d)| match d.kind {
                                DebrisKind::Shell => "missile",
                                DebrisKind::Asteroid => "asteroid",
                                DebrisKind::Fragment => "wreckage",
                            }),
                            Some(i),
                        ),
                    };
                    let motion = |entity| {
                        world
                            .physics
                            .pre_step_motion(entity)
                            .map(|m| pilot::PilotMotion {
                                position: m.position,
                                velocity: m.linear_velocity,
                                angle: m.angle,
                                spin: m.angular_velocity,
                            })
                    };
                    vitals.last_damage.as_mut().unwrap().contact = Some(PilotDamageContact {
                        on_foot,
                        other_kind,
                        other_id,
                        point: contact.point,
                        normal: if contact.a == entity {
                            contact.normal
                        } else {
                            -contact.normal
                        },
                        closing_speed: contact.closing_speed,
                        impulse: contact.impulse_magnitude,
                        actor_motion: motion(entity),
                        other_motion: motion(other),
                    });
                }
            }
        }
    }
    for index in spent_shells {
        let life = world.debris[index].life;
        world.debris[index].translate_life(-life);
    }
    for (target, shooter) in external_hits {
        combat::record_missile_hit(pilots, target, shooter, world.tick + 1);
    }
}

pub(crate) fn apply_heat(world: &mut SpacewarsState, pilots: &mut [SurfacePilot], dt: f32) {
    let Some(sun) = world.sun else { return };
    for pilot in pilots {
        for (entity, exposure) in damage_targets(world, pilot) {
            let position = if matches!(entity, MechanicalEntity::Spaceling(_)) {
                pilot.snapshot(&world.physics).unwrap().motion.position
            } else {
                world.ships[pilot.vehicle.0].position + POD_PIVOT
            };
            let intensity = solar::intensity_at(sun, position);
            damage_target(
                world,
                pilot,
                entity,
                PILOT_HEALTH * 0.2 * intensity * dt * exposure,
                PilotDamageCause::SolarHeat,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DebrisState, shots::ShotHit};
    use engine_rapier::spaceling::SpacelingAssembly;

    #[test]
    fn charged_shell_hit_applies_to_pod_and_pilot_even_when_contact_did_not_start() {
        let mut state = SurfaceSortieScenario::init_material_match(42);
        // Put seat 0 into an escape pod and seat 1 on foot.
        state.world.ships[0].form = crate::ShipForm::EscapePod;
        state.world.ships[0].life = 100.0;
        let pod_entity = MechanicalEntity::Ship(0);

        let planet = state.world.planets[state.pilots[1].planet];
        let up = (state.world.ships[1].position - planet.position).normalized();
        let foot_pos = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 1.5);
        let body = SpacelingAssembly::insert(
            &mut state.world.physics.world,
            pilot_physics_id(PlayerId::PLAYER_2),
            foot_pos,
            rotation_for_direction(up),
            SurfaceSortieState::spec(),
        )
        .unwrap();
        state.pilots[1].set_on_foot(body);
        let pilot_entity = MechanicalEntity::Spaceling(1);
        let pilot_before = state.pilots[1].vitals.unwrap().health;

        let pod_shell_id = 900_001_u64;
        let pilot_shell_id = 900_002_u64;
        let mut pod_shell =
            DebrisState::new_shell(1, 0, state.world.ships[0].position, Vec2::ZERO, 0.0);
        pod_shell.physics_id = pod_shell_id;
        pod_shell.life = 10.0;
        let mut pilot_shell = DebrisState::new_shell(0, 0, foot_pos, Vec2::ZERO, 0.0);
        pilot_shell.physics_id = pilot_shell_id;
        pilot_shell.life = 10.0;
        let pod_shell_idx = state.world.debris.len();
        state.world.debris.push(pod_shell);
        let pilot_shell_idx = state.world.debris.len();
        state.world.debris.push(pilot_shell);

        state.world.shot_hits.insert(
            pod_shell_id,
            ShotHit {
                target: pod_entity,
                health: 7.5,
            },
        );
        state.world.shot_hits.insert(
            pilot_shell_id,
            ShotHit {
                target: pilot_entity,
                health: 12.25,
            },
        );

        let contacts = [
            // Charged shell hit on pod whose contact did not start this tick (rearm window).
            MechanicalContact {
                a: pod_entity,
                b: MechanicalEntity::Debris(pod_shell_id),
                point: Some(state.world.ships[0].position),
                normal: Vec2::X,
                impulse_magnitude: 4.0,
                closing_speed: 12.0,
                started: false,
            },
            // Charged shell hit on pilot on foot whose contact did not start this tick.
            MechanicalContact {
                a: pilot_entity,
                b: MechanicalEntity::Debris(pilot_shell_id),
                point: Some(foot_pos),
                normal: Vec2::Y,
                impulse_magnitude: 3.0,
                closing_speed: 10.0,
                started: false,
            },
            // Non-shell resting contact (`started = false`) must still deal zero impact damage.
            MechanicalContact {
                a: pod_entity,
                b: MechanicalEntity::Body(BodyId::Planet(0)),
                point: Some(state.world.ships[0].position),
                normal: Vec2::Y,
                impulse_magnitude: 200.0,
                closing_speed: SAFE_IMPACT_SPEED + 40.0,
                started: false,
            },
        ];

        apply_contacts(&mut state.world, &mut state.pilots, &contacts);

        assert!(
            (state.world.ships[0].life - 92.5).abs() < 1e-4,
            "expected pod to take exact shell hit without resting impact damage, life={}",
            state.world.ships[0].life
        );
        assert!(
            (state.pilots[1].vitals.unwrap().health - (pilot_before - 12.25)).abs() < 1e-4,
            "expected pilot on foot to take exact shell hit, health={}",
            state.pilots[1].vitals.unwrap().health
        );
        assert_eq!(state.world.debris[pod_shell_idx].life, 0.0);
        assert_eq!(state.world.debris[pilot_shell_idx].life, 0.0);
        assert_eq!(
            state.pilots[0]
                .combat
                .as_ref()
                .map(|c| c.telemetry.cannon_hits),
            Some(1),
            "expected shooter seat 0 to be credited for the shell hit on pilot 1"
        );
    }
}
