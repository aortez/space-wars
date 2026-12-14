//! Watch one assignment in four different starting conditions. The case
//! selector feeds the world constructor and captions only. Every pilot
//! receives exactly the same order and uses the match recovery controller.
use super::*;
use engine_rapier::spaceling::clearance::ClearanceStep;
use scenario_spacewars::surface_sortie::{
    HatchTrial, LandingPhase, SurfaceHand,
    hud::{HudPrompt, PlayerHud},
};
use spacewars_ai::{
    ground_task::GroundGoal,
    recovery_task::{RecoverShipTask, TaskStatus},
};

pub(in crate::client_scenarios) const RETURN_REGISTRATION: ScenarioRegistration =
    ScenarioRegistration {
        id: "spacewars-return",
        controls_help: concat!(
            "Watch the pilot find a way back aboard and lift off.\n",
            "Hand work plays at one-third speed. The four trials repeat.\n",
            "Left/right or A/D changes trial.\n",
            "A or Space replays the current trial. Start or Esc pauses.",
        ),
        create: |seed, _, _, _, _| {
            let host = HatchTour::start(seed, 0, 0).ok_or_else(|| {
                ScenarioCreateError::RuntimeInitialization {
                    name: "spacewars-return",
                    detail: "Could not set up the return to the ship".into(),
                }
            })?;
            Ok(Box::new(host))
        },
        ..GRIP_REGISTRATION
    };

const TRIALS: [HatchTrial; 4] = [
    HatchTrial::Jammed,
    HatchTrial::Rock,
    HatchTrial::Clear,
    HatchTrial::Beam,
];

#[derive(Debug, PartialEq)]
enum Stage {
    Preview,
    Returning,
    Launch,
    Departed,
    Stranded,
}

pub(super) struct HatchTour {
    seed: u64,
    index: usize,
    button: i8,
    pilot: RecoverShipTask,
    stage: Stage,
    elapsed: u64,
    launch_radius: f32,
    first_hold: Option<u64>,
    moved_other: bool,
    boarded_far: bool,
}

impl SurfaceSortieClientScenario {
    pub(super) fn tour_action(&mut self, actions: &[Action]) -> Option<Action> {
        let tour = self.tour.as_mut()?;
        let change = tour.selection(actions);
        if let Some(index) = change {
            if let Some(next) = HatchTour::start(tour.seed, index, tour.button) {
                *self = next;
            } else {
                tour.enter(Stage::Stranded);
            }
            return None;
        }
        tour.drive(&self.state)
            .map(|a| a.encode(PlayerId::PLAYER_1))
    }
}

impl HatchTour {
    fn start(seed: u64, index: usize, button: i8) -> Option<SurfaceSortieClientScenario> {
        let state = SurfaceSortieScenario::init_hatch_trial(seed, TRIALS[index])?;
        let mut host = SurfaceSortieClientScenario::new(state);
        host.tour = Some(Box::new(Self {
            seed,
            index,
            button,
            pilot: RecoverShipTask::new(BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: seed,
            }),
            stage: Stage::Preview,
            elapsed: 0,
            launch_radius: 0.,
            first_hold: None,
            moved_other: false,
            boarded_far: false,
        }));
        Some(host)
    }

    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.elapsed = 0;
    }

    fn selection(&mut self, actions: &[Action]) -> Option<usize> {
        let input = actions
            .iter()
            .filter_map(SurfaceSortieAction::decode)
            .find(|(id, _)| *id == PlayerId::PLAYER_1)
            .map(|(_, a)| a)
            .unwrap_or_default();
        let button = if input.primary_held {
            2
        } else {
            input.horizontal.round() as i8
        };
        let pressed = button != 0 && button != self.button;
        self.button = button;
        if pressed && button == 2 {
            return Some(self.index);
        }
        let done = matches!(self.stage, Stage::Departed | Stage::Stranded) && self.elapsed >= 120;
        (pressed || done).then(|| {
            let step = if pressed && button < 0 {
                TRIALS.len() - 1
            } else {
                1
            };
            (self.index + step) % TRIALS.len()
        })
    }

    fn slow_motion(&self) -> bool {
        self.stage == Stage::Returning
            && self
                .pilot
                .telemetry()
                .ground
                .as_ref()
                .is_some_and(|g| g.goal == GroundGoal::ClearHatch)
    }

    fn drive(&mut self, state: &SurfaceSortieState) -> Option<SurfaceSortieAction> {
        self.elapsed += 1;
        match self.stage {
            Stage::Departed | Stage::Stranded => return None,
            // Hold the initial frame for the viewer. The simulation and
            // pilot clocks both start together after the preview.
            Stage::Preview if self.elapsed <= 90 => return None,
            Stage::Preview => self.enter(Stage::Returning),
            // Hold each frame through a grip for three display ticks.
            // No repeated inputs and no change to the physics step.
            Stage::Returning if self.slow_motion() && !self.elapsed.is_multiple_of(3) => {
                return None;
            }
            _ => {}
        }
        let o = state.ground_task_observation(0);
        let p = &o.flight.pilot;
        let radius = p.ship.position.distance_to(p.planet.motion.position);
        if self.stage == Stage::Returning {
            let intent = self.pilot.step(&o);
            if let Some(SurfaceHand::Holding { object, .. }) = p.hand {
                self.moved_other |= object != *self.first_hold.get_or_insert(object);
            }
            if intent.controls.interact_held
                && let Some(actor) = p.actor
            {
                self.boarded_far =
                    p.nearest_boarding_hatch(actor.position) == p.boarding_hatches[1];
            }
            match self.pilot.telemetry().status {
                TaskStatus::Running => return Some(intent.controls),
                TaskStatus::Blocked => {
                    self.enter(Stage::Stranded);
                    return None;
                }
                TaskStatus::Succeeded => {
                    self.launch_radius = radius;
                    self.enter(Stage::Launch);
                }
            }
        }
        if p.location != PilotLocation::Aboard(p.vehicle) || !p.ship_available || self.elapsed > 300
        {
            self.enter(Stage::Stranded);
            return None;
        }
        if p.landing.phase == LandingPhase::Flying && radius - self.launch_radius >= 8. {
            self.enter(Stage::Departed);
            return None;
        }
        Some(SurfaceSortieAction {
            primary_held: p.controls_armed && self.elapsed >= 30,
            ..Default::default()
        })
    }

    pub(super) fn diagnostics(&self) -> String {
        let ground = self.pilot.telemetry().ground.as_ref();
        format!(
            "return_trial={:?}\nreturn_stage={:?}\nreturn_ground={:?}\nreturn_clearance={:?}\n",
            TRIALS[self.index],
            self.stage,
            ground.map(|g| g.goal),
            ground.and_then(|g| g.clearance)
        )
    }

    pub(super) fn describe(&self, hud: &mut PlayerHud) {
        let (name, setup) = match TRIALS[self.index] {
            HatchTrial::Clear => ("Open hatch", "A loose log lies within reach."),
            HatchTrial::Beam => ("Loose beam", "A beam covers the entrance."),
            HatchTrial::Jammed => (
                "Two pieces",
                "A beam blocks the door. A log leaves little room to pull.",
            ),
            HatchTrial::Rock => ("Heavy rock", "Two tonnes of rock cover the near entrance."),
        };
        let (title, detail) = match self.stage {
            Stage::Preview => ("Get back aboard", setup),
            Stage::Returning => self.decision(),
            Stage::Launch => ("Pilot aboard", "Lifting off from the planet."),
            Stage::Departed => (
                "Liftoff",
                if self.boarded_far {
                    "The pilot used the far hatch."
                } else if self.moved_other {
                    "Moving the second piece made room for the first."
                } else if self.first_hold.is_some() {
                    "One pull opened the near hatch."
                } else {
                    "The pilot left the log alone."
                },
            ),
            Stage::Stranded => ("Still stranded", "The pilot could not get away."),
        };
        hud.mode = name;
        hud.note = if self.slow_motion() {
            "Slow motion · 1/3 speed"
        } else {
            "A/D change · Space replay"
        }
        .into();
        hud.prompt = Some(HudPrompt {
            title: title.into(),
            detail: detail.into(),
            progress: None,
            warning: matches!(self.stage, Stage::Stranded),
        });
    }

    fn decision(&self) -> (&'static str, &'static str) {
        use ClearanceStep::*;
        let Some(ground) = self.pilot.telemetry().ground.as_ref() else {
            return ("Hatch open", "Boarding the ship.");
        };
        match ground.goal {
            GroundGoal::ClearHatch => match ground.clearance {
                Some(Pull) => ("Hatch blocked", "Trying a pull."),
                Some(Recheck | LookAhead) => ("Pull stalled", "Letting go to check for room."),
                Some(PushAside) => ("Making room", "Moving a second piece aside."),
                Some(Return | Retry) => ("Trying again", "Going back for the first piece."),
                Some(Clear) => ("Hatch open", "Stepping back toward the door."),
                _ => ("Still blocked", "Looking for another way in."),
            },
            GroundGoal::JetpackLift | GroundGoal::JetpackCross => {
                ("Going over", "Flying to the far hatch.")
            }
            GroundGoal::JetpackLand => ("Coming down", "Finding a place to stand."),
            GroundGoal::GetUp | GroundGoal::Crawl | GroundGoal::Settle => {
                ("Finding footing", "Waiting for a steady stance.")
            }
            GroundGoal::Walk if ground.clearance == Some(Clear) => {
                ("Hatch open", "Stepping into boarding range.")
            }
            _ => ("Back to the ship", ground.goal.label()),
        }
    }
}

#[cfg(test)]
mod tests;
