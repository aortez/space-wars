//! Read the actual launches and outcomes from either host. Absolute duel
//! ticks include the initial settling steps. Exports use visit-relative ticks.
use engine_core::Vec2;
use scenario_scorched_earth::{Duel, Launch};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct End {
    pub tick: u64,
    pub kind: &'static str,
    pub position: Vec2,
    pub closest_m: f32,
    pub self_damage: f32,
    pub damage: f32,
}

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Round {
    pub id: u64,
    pub tick: u64,
    pub elevation_deg: f32,
    pub power_mps: f32,
    pub power_pct: f32,
    pub origin: Vec2,
    pub shooter: Vec2,
    pub target: Vec2,
    pub blocked: bool,
    pub end: Option<End>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Response {
    pub after_id: u64,
    pub next_id: u64,
    pub delay_ticks: u64,
    pub elevation_change_deg: f32,
    pub power_change_mps: f32,
    pub displacement_m: f32,
    pub hurt_again: Option<bool>,
    pub hit_enemy: Option<bool>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Gunnery {
    pub start_height_m: f32,
    pub rounds: Vec<Round>,
    pub after_self_hit: Option<Response>,
    #[serde(skip)]
    last_tick: Option<u64>,
}

impl Gunnery {
    pub fn start(height: f32) -> Self {
        Self {
            start_height_m: height,
            rounds: Vec::new(),
            after_self_hit: None,
            last_tick: None,
        }
    }

    pub fn ground(&self) -> &'static str {
        if self.start_height_m.abs() < 0.5 {
            "level"
        } else if self.start_height_m > 0. {
            "higher"
        } else {
            "lower"
        }
    }

    /// Include grazing hits in both the HP total and the recovery analysis.
    pub fn self_damage(&self) -> f32 {
        self.rounds
            .iter()
            .filter_map(|s| s.end)
            .map(|e| e.self_damage)
            .sum()
    }

    fn record(&mut self, duel: &Duel, launch: Launch, start: u64, end: Option<End>) {
        let ctrl = duel.pilot_control(launch.owner);
        self.rounds.push(Round {
            id: launch.id,
            tick: launch.tick - start,
            elevation_deg: launch.elevation.to_degrees(),
            power_mps: launch.power,
            power_pct: 100. * (launch.power - ctrl.min_power) / (ctrl.max_power - ctrl.min_power),
            origin: launch.origin,
            shooter: launch.shooter,
            target: launch.target,
            blocked: launch.blocked_barrel,
            end,
        });
    }

    // Long standalone matches can exceed the duel's 64-result history.
    pub fn observe(&mut self, duel: &Duel, seat: usize, start: u64, digit: impl Fn(u64) -> bool) {
        let prev = self.last_tick.unwrap_or(start);
        if duel.tick <= prev {
            return;
        }
        self.last_tick = Some(duel.tick);
        for shot in duel
            .shot_observations()
            .iter()
            .rev()
            .take_while(|s| s.tick >= prev && s.tick < duel.tick)
        {
            if shot.launch.owner != seat || self.rounds.iter().any(|r| r.id == shot.launch.id) {
                continue;
            }
            self.record(
                duel,
                shot.launch,
                start,
                Some(End {
                    tick: shot.tick - start,
                    kind: if digit(shot.launch.id) {
                        "digit"
                    } else {
                        shot.termination
                    },
                    position: shot.end,
                    closest_m: shot.closest,
                    self_damage: shot.damage[seat],
                    damage: shot.damage[1 - seat],
                }),
            );
        }
    }

    pub fn finish(mut self, duel: &Duel, seat: usize, start: u64) -> Result<Self, String> {
        for launch in duel.pending_launches().filter(|l| l.owner == seat) {
            if self.rounds.iter().all(|r| r.id != launch.id) {
                self.record(duel, launch, start, None);
            }
        }
        self.rounds.sort_by_key(|s| (s.tick, s.id));
        if self.rounds.len() as u64 != duel.pilot_control(seat).shots {
            return Err("Incomplete tank launch history".into());
        }
        self.after_self_hit = first_response(&self.rounds);
        Ok(self)
    }
}

// A launch on the impact tick was decided before that impact was visible.
// Choose the first new launch, even when an older round ends in between.
fn first_response(rounds: &[Round]) -> Option<Response> {
    let (earlier, impact) = rounds
        .iter()
        .filter_map(|s| Some((s, s.end?)))
        .filter(|(_, e)| e.self_damage > 0.)
        .min_by_key(|(_, e)| e.tick)?;
    let next = rounds.iter().find(|s| s.tick > impact.tick)?;
    Some(Response {
        after_id: earlier.id,
        next_id: next.id,
        delay_ticks: next.tick - impact.tick,
        elevation_change_deg: next.elevation_deg - earlier.elevation_deg,
        power_change_mps: next.power_mps - earlier.power_mps,
        displacement_m: next.shooter.distance_to(earlier.shooter),
        hurt_again: next.end.map(|e| e.self_damage > 0.),
        hit_enemy: next.end.map(|e| e.damage > 0.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_starts_after_impact_including_an_unresolved_followup() {
        let shot = |id, tick, angle, end| Round {
            id,
            tick,
            elevation_deg: angle,
            power_mps: 40.,
            power_pct: 70.,
            origin: Vec2::ZERO,
            shooter: Vec2::ZERO,
            target: Vec2::X,
            blocked: false,
            end,
        };
        let hurt = |tick| {
            Some(End {
                tick,
                kind: "wood",
                position: Vec2::ZERO,
                closest_m: 50.,
                self_damage: 10.,
                damage: 0.,
            })
        };
        let mut shots = [
            shot(1, 0, 15., hurt(190)),
            shot(2, 75, 5., hurt(150)),
            shot(3, 150, 6., hurt(155)),
            shot(4, 225, 25., None),
        ];
        assert_eq!(first_response(&shots[..3]), None);
        let r = first_response(&shots).unwrap();
        assert_eq!((r.after_id, r.next_id, r.delay_ticks), (2, 4, 75));
        assert_eq!((r.elevation_change_deg, r.hurt_again), (20., None));
        shots[3].end = hurt(255);
        assert_eq!(first_response(&shots).unwrap().hurt_again, Some(true));
        shots[3].end.as_mut().unwrap().self_damage = 0.25;
        let mut gunnery = Gunnery::start(0.);
        gunnery.rounds.extend(shots);
        assert_eq!(gunnery.self_damage(), 30.25);
        assert_eq!(
            first_response(&gunnery.rounds).unwrap().hurt_again,
            Some(true)
        );
    }

    #[test]
    fn observe_ignores_frozen_duel_tick_without_duplicating_shots() {
        let mut state = scenario_scorched_earth::ScorchedState::new(
            scenario_scorched_earth::ScorchedConfig {
                demo: true,
                ..scenario_scorched_earth::ScorchedConfig::playable()
            },
            42,
        );
        state.enable_pilots(engine_common::ClockTankBrainMode::Mix);
        let dt = std::time::Duration::from_secs_f64(1.0 / 60.0);
        let mut gunnery = Gunnery::start(0.0);
        let fire = engine_common::brain_controls::TankControls {
            drive_milli: 0,
            aim_milli: -1000,
            power_milli: 1000,
            fire: true,
        };
        let idle = engine_common::brain_controls::TankControls::default();
        while state.shot_observations().is_empty() && state.tick < 600 {
            let controls = [
                Some(if state.pilot_control(0).shots == 0 {
                    fire
                } else {
                    idle
                }),
                Some(idle),
            ];
            scenario_scorched_earth::ScorchedScenario::step_with_pilots(
                &mut state,
                &[],
                dt,
                |_| controls,
            );
            gunnery.observe(&state, 0, 0, |_| false);
        }
        assert_eq!(state.pilot_control(0).shots, 1);
        assert_eq!(gunnery.rounds.len(), 1);
        // Repeating observe() while duel.tick is frozen (as during Clock aftermath)
        // must not duplicate the resolved shot or break finish().
        for _ in 0..5 {
            gunnery.observe(&state, 0, 0, |_| false);
        }
        let finished = gunnery.finish(&state, 0, 0).unwrap();
        assert_eq!(finished.rounds.len(), 1);
    }
}
