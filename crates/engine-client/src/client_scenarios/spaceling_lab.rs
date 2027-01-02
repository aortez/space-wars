use std::sync::Arc;
use std::time::Duration;

use engine_agent::creature_brains::LiveCreatureDriver;
use engine_common::{
    Action, RenderFrame, Scenario, Settings, StepResult, TickModel, brain_controls::BodyProfile,
};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_spaceling_lab::{
    PlanetBeacon, SpacelingLabAction, SpacelingLabConfig, SpacelingLabScenario, SpacelingLabState,
};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spaceling-lab",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: false,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Use the d-pad or left stick to walk, the bottom face button to jump or get up, and B to shove. Tap down to grip or release. K or the west face button switches between the planet and the rain shelter trial. W or D-pad up starts or resets the counterweight trial. U or the left bumper starts the builder and cycles through three searches for missing wood and four building trials (Build a shelter, Raised floor, Spliced roof and High ground). In the building trials, hold jump to use the jetpack; stand still with an empty hand and hold I or the top face button for one second to saw, fasten or pull a peg. A cyan arrow marks its target and a red cross marks a piece it gave up on. J or the right bumper toggles the shelter builder. Walk, jump, grip or fasten to take over. Back up to drag. A/D or arrows walk, Space jumps or gets up, X shoves, S or down arrow grips or releases. Start or Esc pauses. R restarts. Strong impacts cause knockdown. Tap jump to get up once supported. Movement during recovery crawls at reduced speed. Cyan shows support; orange shows gravity.",
    create,
};

pub(super) const LAUNCH_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spaceling-launch",
    controls_help: concat!(
        "Watch the flight or take over with J / RB. R restarts.\n",
        "Hold I / top face for 1 s to peg each guide. Jump left with Space / A.\n",
        "Grip with S / Down, slide the board right, release, then hold I to clamp.\n",
        "Back away 2 m. Hold X / B to fire. Releasing ends the burn.\n",
        "For a static test, use I again to pin the overhang. Pull it before launch.",
    ),
    create: |_, _, _, _, _| {
        Ok(Box::new(SpacelingLabClientScenario {
            state: SpacelingLabScenario::vertical_launch(Default::default(), true),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        }))
    },
    ..REGISTRATION
};

struct SpacelingBrainHost {
    driver: LiveCreatureDriver,
    sensor: Arc<PolarSensor>,
    obs: CreatureObservation,
    active: bool,
    beacon: PlanetBeacon,
    builder_was_held: bool,
    decisions: u64,
}

impl SpacelingBrainHost {
    fn new(driver: LiveCreatureDriver, state: &SpacelingLabState) -> Option<Self> {
        let sensor = state.creature_sensor_shared().ok()?;
        Some(Self {
            driver,
            sensor,
            obs: CreatureObservation::default(),
            active: true,
            beacon: PlanetBeacon::default(),
            builder_was_held: false,
            decisions: 0,
        })
    }
}

struct SpacelingLabClientScenario {
    state: SpacelingLabState,
    brain: Option<SpacelingBrainHost>,
    leases: crate::director::LeaseTable,
}

impl SpacelingLabClientScenario {
    fn local_gravity(
        &self,
        snap: &engine_rapier::spaceling::SpacelingSnapshot,
    ) -> engine_core::Vec2 {
        if self.state.gravity.length_squared() > 1e-6 {
            self.state.gravity
        } else if self.state.is_planet_mode() {
            let radial = (self.state.planet.center - snap.motion.position).normalized();
            radial * self.state.config.gravity_acceleration
        } else {
            engine_core::Vec2::new(0.0, -engine_rapier::SURFACE_GRAVITY)
        }
    }

    fn resolve_spaceling_target(
        &self,
        lease: &crate::director::ActiveLease,
    ) -> Option<engine_core::Vec2> {
        use engine_core::Vec2;
        use spacewars_control::DirectorTarget;
        match &lease.goal.target {
            DirectorTarget::Point { pos } => Some(Vec2::new(pos[0], pos[1])),
            DirectorTarget::SelfPos => lease
                .latched_self_pos
                .map(|p| Vec2::new(p[0], p[1]))
                .or_else(|| Some(self.state.spaceling_snapshot().motion.position)),
            DirectorTarget::Actor { id } if id == "spaceling_lab.spaceling" => {
                Some(self.state.spaceling_snapshot().motion.position)
            }
            DirectorTarget::Planet { id: 0 } if self.state.is_planet_mode() => {
                let snap = self.state.spaceling_snapshot();
                let delta = snap.motion.position - self.state.planet.center;
                let dir = if delta.length_squared() > 1e-4 {
                    delta.normalized()
                } else {
                    Vec2::Y
                };
                let radius =
                    self.state.planet.radius + self.state.spaceling_spec.half_height() + 0.2;
                Some(self.state.planet.center + dir * radius)
            }
            _ => None,
        }
    }

    fn evaluate_spaceling_lease_status(&mut self) {
        let Some(lease) = self.leases.get("spaceling_lab.spaceling").cloned() else {
            return;
        };
        let snap = self.state.spaceling_snapshot();
        let Some(raw_target) = self.resolve_spaceling_target(&lease) else {
            self.leases.set_status(
                "spaceling_lab.spaceling",
                crate::director::LeaseEvalStatus::TargetLost,
            );
            return;
        };
        let goal_pos = match lease.goal.directive {
            spacewars_control::DirectorDirective::Follow => crate::director::standoff_point(
                snap.motion.position,
                raw_target,
                lease.stand_off(2.0),
            ),
            _ => raw_target,
        };
        let arrival_radius = lease.arrival_radius(1.5);
        let dist = (goal_pos - snap.motion.position).length();
        let want_grip = lease.goal.directive == spacewars_control::DirectorDirective::Grip;
        let is_dwell = lease.goal.directive == spacewars_control::DirectorDirective::Dwell;
        let arrived =
            !is_dwell && dist <= arrival_radius && (!want_grip || self.state.grip().is_some());
        self.leases.set_status(
            "spaceling_lab.spaceling",
            if arrived {
                crate::director::LeaseEvalStatus::Arrived
            } else {
                crate::director::LeaseEvalStatus::Active
            },
        );
    }
}

fn create(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let state = SpacelingLabScenario::init(SpacelingLabConfig::default(), seed);
    let brain = crate::creature_brain_host::resolve_live_driver(
        settings.creature_brains.spaceling_lab_brain.as_deref(),
        crate::creature_brain_host::ENV_SPACELING_BRAIN,
        BodyProfile::spaceling(),
    )
    .and_then(|driver| SpacelingBrainHost::new(driver, &state));
    Ok(Box::new(SpacelingLabClientScenario {
        state,
        brain,
        leases: crate::director::LeaseTable::default(),
    }))
}

impl ClientScenario for SpacelingLabClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        if self.state.is_launch_trial() {
            &LAUNCH_REGISTRATION
        } else {
            &REGISTRATION
        }
    }

    fn tick_model(&self) -> TickModel {
        SpacelingLabScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if dt.is_zero() || (self.brain.is_none() && self.leases.is_empty()) {
            return SpacelingLabScenario::step(&mut self.state, actions, dt);
        }
        let mut incoming = actions
            .iter()
            .rev()
            .find_map(SpacelingLabAction::decode)
            .unwrap_or_default();
        // The beacon/director driver must yield before producing movement. The
        // scenario would otherwise see its controls as a human takeover and
        // cancel the builder on the same tick that it starts.
        let builder_requested =
            incoming.scavenge_held || (incoming.builder_held && !self.state.is_planet_mode());
        let human_took_over = incoming.takes_control() || builder_requested;

        if let Some(brain) = &mut self.brain {
            let toggle_edge = incoming.builder_held && !brain.builder_was_held;
            brain.builder_was_held = incoming.builder_held;
            if human_took_over {
                brain.active = false;
                self.state.brain_goal = None;
            } else if toggle_edge && self.state.is_planet_mode() {
                brain.active = !brain.active;
                if brain.active {
                    brain.driver.reset();
                } else {
                    self.state.brain_goal = None;
                }
            }
        }

        // Priority 1: human input always overrides active director leases and
        // latches `human_override` until replaced by a new `scene direct`,
        // cleared, or expired so releasing keys never fights the player.
        let mut injected = false;
        if human_took_over {
            self.leases.latch_human_override("spaceling_lab.spaceling");
        } else if !incoming.switch_held && !incoming.counterweight_held {
            if let Some(lease) = self
                .leases
                .get("spaceling_lab.spaceling")
                .filter(|l| l.is_executing())
                .cloned()
            {
                // Active director lease strictly outranks autonomous demo/builder
                // routines, even when emitting neutral controls (e.g. `hold self`).
                self.state.suppress_autonomous_demo();
                let snap = self.state.spaceling_snapshot();
                if let Some(raw_target) = self.resolve_spaceling_target(&lease) {
                    let goal_pos = match lease.goal.directive {
                        spacewars_control::DirectorDirective::Follow => {
                            crate::director::standoff_point(
                                snap.motion.position,
                                raw_target,
                                lease.stand_off(2.0),
                            )
                        }
                        _ => raw_target,
                    };
                    let arrival_radius = lease.arrival_radius(1.5);
                    let dist = (goal_pos - snap.motion.position).length();
                    let want_grip =
                        lease.goal.directive == spacewars_control::DirectorDirective::Grip;
                    let already_gripping = self.state.grip().is_some();
                    let arrived =
                        if lease.goal.directive == spacewars_control::DirectorDirective::Dwell {
                            let settled = snap.grounded()
                                && snap.motion.linear_velocity.length()
                                    <= crate::director::DWELL_MAX_SPEED;
                            self.leases
                                .get_mut("spaceling_lab.spaceling")
                                .is_some_and(|live| {
                                    live.update_dwell(
                                        dist <= arrival_radius,
                                        settled,
                                        crate::director::CREATURE_DWELL_TICKS,
                                    )
                                })
                        } else {
                            dist <= arrival_radius && (!want_grip || already_gripping)
                        };
                    self.leases.set_status(
                        "spaceling_lab.spaceling",
                        if arrived {
                            crate::director::LeaseEvalStatus::Arrived
                        } else {
                            crate::director::LeaseEvalStatus::Active
                        },
                    );
                    self.state.brain_goal = Some(goal_pos);
                    // Grip is a rising-edge toggle in SpacelingLabState.
                    let pulse_grip = want_grip
                        && dist <= arrival_radius
                        && !already_gripping
                        && !self.state.grip_held;
                    if let Some(brain) = &mut self.brain
                        && brain.active
                    {
                        let goal = engine_rapier::navigation::NavigationGoal {
                            arrival: Some(engine_rapier::navigation::ArrivalCriteria::within(
                                arrival_radius,
                            )),
                            ..engine_rapier::navigation::NavigationGoal::target(
                                1,
                                goal_pos,
                                engine_core::Vec2::ZERO,
                            )
                        };
                        if self
                            .state
                            .creature_observation_into(
                                &brain.sensor,
                                goal,
                                brain.driver.last_spaceling_controls(),
                                &mut brain.obs,
                            )
                            .is_ok()
                        {
                            let controls = brain.driver.decide_spaceling(&brain.obs);
                            brain.decisions += 1;
                            incoming.walk = f32::from(controls.move_milli) / 1000.0;
                            incoming.jump_held = controls.jump;
                            incoming.grip_held = if want_grip { pulse_grip } else { controls.grip };
                            injected = true;
                        }
                    } else {
                        let gravity = self.local_gravity(&snap);
                        let (walk, jump, _) = crate::director::scripted_spaceling_controls(
                            &snap,
                            gravity,
                            goal_pos,
                            false,
                            arrival_radius,
                        );
                        incoming.walk = walk;
                        incoming.jump_held = jump;
                        incoming.grip_held = pulse_grip;
                        injected = true;
                    }
                } else {
                    self.leases.set_status(
                        "spaceling_lab.spaceling",
                        crate::director::LeaseEvalStatus::TargetLost,
                    );
                    incoming.walk = 0.0;
                    incoming.jump_held = false;
                    incoming.grip_held = false;
                    injected = true;
                }
            } else if let Some(brain) = &mut self.brain
                && brain.active
            {
                let goal = self.state.advance_brain_goal(&mut brain.beacon);
                if self
                    .state
                    .creature_observation_into(
                        &brain.sensor,
                        goal,
                        brain.driver.last_spaceling_controls(),
                        &mut brain.obs,
                    )
                    .is_ok()
                {
                    let controls = brain.driver.decide_spaceling(&brain.obs);
                    brain.decisions += 1;
                    incoming.walk = f32::from(controls.move_milli) / 1000.0;
                    incoming.jump_held = controls.jump;
                    incoming.grip_held = controls.grip;
                    injected = true;
                }
            }
        }

        let previous_tick = self.state.tick;
        let result = if injected {
            let encoded = [incoming.encode()];
            SpacelingLabScenario::step(&mut self.state, &encoded, dt)
        } else {
            SpacelingLabScenario::step(&mut self.state, actions, dt)
        };
        // The Lab owns the button edges. Only a fresh trial can restart the
        // tick counter, including a restart of the same counterweight layout.
        if self.state.tick <= previous_tick {
            if let Some(brain) = &mut self.brain {
                brain.driver.reset();
                brain.beacon = PlanetBeacon::default();
            }
            self.leases.clear(None);
            self.state.brain_goal = None;
        } else {
            self.leases.sync_completed_leases(self.state.tick);
            let expired = self.leases.tick_all();
            if expired.iter().any(|e| !e.human_overridden)
                && self.brain.as_ref().is_none_or(|b| !b.active)
            {
                self.state.brain_goal = None;
                self.state.control = Default::default();
                self.state.grip_held = false;
            }
        }
        result
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let (walk, jump, shove, grip) = spaceling_controls(input);
        let switch_layout = !self.state.is_launch_trial();
        vec![
            SpacelingLabAction {
                walk,
                jump_held: jump,
                shove_held: shove,
                grip_held: grip,
                switch_held: switch_layout && input.surface_impact_held(0),
                builder_held: input.surface_wings_held(0),
                counterweight_held: switch_layout && input.spaceling_counterweight_held(),
                scavenge_held: switch_layout && input.spaceling_scavenge_held(),
                fasten_held: self.state.is_construction_trial() && input.spaceling_fasten_held(),
            }
            .encode(),
        ]
    }

    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        let mut frame = SpacelingLabScenario::render_frame(&self.state);
        // Keep the whole shelf and both gauges in view on narrower displays.
        if self.state.is_scavenging_trial() {
            let view = viewport.with_default_if_empty();
            frame.camera.height = frame.camera.height.max(11.6 / view.aspect_ratio());
            if view.width < 800. {
                for layer in &mut frame.layers {
                    for primitive in &mut layer.primitives {
                        if let engine_common::RenderPrimitive::Text(text) = primitive {
                            text.size *= view.width / 800.;
                        }
                    }
                }
            }
        }
        vec![frame]
    }

    fn runtime_diagnostics(&self) -> String {
        let mut text = self.state.shelter_diagnostics();
        if let Some(brain) = &self.brain {
            text.push_str(&format!(
                "spaceling_brain={}\nspaceling_brain_active={}\nspaceling_brain_decisions={}\n",
                brain.driver.slug(),
                brain.active,
                brain.decisions,
            ));
        }
        text
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn snapshot_leases(&self) -> Option<crate::director::LeaseTable> {
        Some(self.leases.clone())
    }

    fn restore_leases(&mut self, leases: crate::director::LeaseTable) {
        self.leases = leases;
    }

    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        let snap = self.state.spaceling_snapshot();
        let posture = match snap.balance {
            engine_rapier::spaceling::SpacelingBalance::KnockedDown => "knocked_down",
            engine_rapier::spaceling::SpacelingBalance::Recovering => "recovering",
            engine_rapier::spaceling::SpacelingBalance::Balanced if snap.grounded() => "grounded",
            engine_rapier::spaceling::SpacelingBalance::Balanced => "airborne",
        };
        let active_lease = self.leases.get("spaceling_lab.spaceling");
        let lease_driving = active_lease.is_some_and(crate::director::ActiveLease::is_executing);
        let (controller, brain) = match &self.brain {
            Some(host) if host.active => (
                spacewars_control::SceneActorController::C3,
                Some(host.driver.slug().to_owned()),
            ),
            Some(host) if lease_driving => (
                spacewars_control::SceneActorController::Scripted,
                Some(host.driver.slug().to_owned()),
            ),
            Some(host) => (
                spacewars_control::SceneActorController::Human,
                Some(host.driver.slug().to_owned()),
            ),
            None if lease_driving => (
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
            ),
            None => (spacewars_control::SceneActorController::Human, None),
        };
        let current_goal = active_lease
            .filter(|l| l.is_executing())
            .and_then(|lease| {
                self.resolve_spaceling_target(lease)
                    .map(|p| spacewars_control::SceneGoalSummary {
                        kind: lease.goal.directive.as_str().into(),
                        pos: Some([p.x, p.y]),
                        label: Some(lease.goal.target.format_compact()),
                    })
            })
            .or_else(|| {
                self.state
                    .brain_goal
                    .map(|p| spacewars_control::SceneGoalSummary {
                        kind: "beacon".into(),
                        pos: Some([p.x, p.y]),
                        label: None,
                    })
            })
            .or_else(|| {
                self.state
                    .builder_goal()
                    .map(|g| spacewars_control::SceneGoalSummary {
                        kind: "builder".into(),
                        pos: Some([g.position.x, g.position.y]),
                        label: None,
                    })
            });
        Some(spacewars_control::SceneState {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            scenario: self.registration().id.into(),
            scenario_revision: 0,
            tick: self.state.tick,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: None,
            spacewars: None,
            actors: vec![spacewars_control::SceneActor {
                id: "spaceling_lab.spaceling".into(),
                kind: spacewars_control::SceneActorKind::Spaceling,
                seat: Some(0),
                pos: [snap.motion.position.x, snap.motion.position.y],
                vel: [snap.motion.linear_velocity.x, snap.motion.linear_velocity.y],
                posture: posture.into(),
                health: None,
                energy: None,
                controller,
                brain,
                facing: None,
                saying: None,
                detail: None,
                current_goal,
                lease: self.leases.status("spaceling_lab.spaceling"),
            }],
            completed_leases: self.leases.completed_leases(),
        })
    }

    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, super::SceneBrainError> {
        let actor = request.actor.trim();
        if actor != "spaceling_lab.spaceling" {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown actor {actor:?} in {}; expected \"spaceling_lab.spaceling\"",
                self.registration().id
            )));
        }
        let spec = request.brain.trim();
        if spec.eq_ignore_ascii_case("human") || crate::creature_brain_host::is_scripted_spec(spec)
        {
            self.brain = None;
            self.state.brain_goal = None;
            return Ok(spacewars_control::SceneBrainResult {
                schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
                actor: "spaceling_lab.spaceling".into(),
                controller: spacewars_control::SceneActorController::Human,
                brain: None,
                note: Some("cleared C3 brain; spaceling is under human control".into()),
                state: self.scene_state().expect("spaceling-lab scene state"),
            });
        }
        let driver = crate::creature_brain_host::resolve_explicit_driver(
            spec,
            Some(engine_common::CreatureTask::Spaceling),
            BodyProfile::spaceling(),
        )
        .map_err(super::SceneBrainError::InvalidRequest)?
        .ok_or_else(|| {
            super::SceneBrainError::InvalidRequest("brain specifier resolved to none".to_owned())
        })?;
        let slug = driver.slug().to_owned();
        let host = SpacelingBrainHost::new(driver, &self.state).ok_or_else(|| {
            super::SceneBrainError::ActionUnavailable(
                "failed to build spaceling polar sensor".to_owned(),
            )
        })?;
        self.brain = Some(host);
        Ok(spacewars_control::SceneBrainResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: "spaceling_lab.spaceling".into(),
            controller: spacewars_control::SceneActorController::C3,
            brain: Some(slug),
            note: Some("applied live to spaceling_lab.spaceling".into()),
            state: self.scene_state().expect("spaceling-lab scene state"),
        })
    }

    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, super::SceneBrainError> {
        use spacewars_control::DirectorDirective;
        let actor = request.actor.trim();
        if actor != "spaceling_lab.spaceling" {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown actor {actor:?} in {}; expected \"spaceling_lab.spaceling\"",
                self.registration().id
            )));
        }
        request
            .goal
            .validate()
            .map_err(|e| super::SceneBrainError::InvalidRequest(e.to_string()))?;
        if !matches!(
            request.goal.directive,
            DirectorDirective::GoTo
                | DirectorDirective::Follow
                | DirectorDirective::Hold
                | DirectorDirective::Dwell
                | DirectorDirective::Grip
        ) {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "directive {:?} is not supported on spaceling_lab.spaceling",
                request.goal.directive.as_str()
            )));
        }
        let pos = self.state.spaceling_snapshot().motion.position;
        self.state.suppress_autonomous_demo();
        if let Some(brain) = &mut self.brain {
            brain.active = true;
        }
        let lease = self.leases.set(
            "spaceling_lab.spaceling",
            request.goal.clone(),
            Some([pos.x, pos.y]),
        );
        self.evaluate_spaceling_lease_status();
        let status = self
            .leases
            .status("spaceling_lab.spaceling")
            .unwrap_or(lease);
        let note = match status.status.as_str() {
            "arrived" => Some("goal already satisfied".into()),
            "target_lost" => Some("target not currently present in scene".into()),
            _ => None,
        };
        Ok(spacewars_control::SceneDirectResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: "spaceling_lab.spaceling".into(),
            lease: status,
            note,
            state: self.scene_state().expect("spaceling-lab scene state"),
        })
    }

    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, super::SceneBrainError> {
        let actor = request
            .actor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(actor) = actor
            && actor != "spaceling_lab.spaceling"
        {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown actor {actor:?} in {}; expected \"spaceling_lab.spaceling\"",
                self.registration().id
            )));
        }
        let cleared = self.leases.clear(actor);
        if cleared.iter().any(|e| !e.human_overridden)
            && self.brain.as_ref().is_none_or(|b| !b.active)
        {
            self.state.brain_goal = None;
            self.state.control = Default::default();
            self.state.grip_held = false;
        }
        Ok(spacewars_control::SceneClearResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            cleared: cleared.into_iter().map(|e| e.actor).collect(),
            state: self.scene_state().expect("spaceling-lab scene state"),
        })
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

fn spaceling_controls(input: &ClientInput) -> (f32, bool, bool, bool) {
    let pilot = input.surface_pilot_input(0, crate::input::SurfaceKeys::Standard);
    (
        pilot.horizontal,
        pilot.primary_held,
        pilot.interact_held,
        pilot.brake_held,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{GameKey, GamepadInput, GamepadSeatInput};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn keyboard_walk_jump_and_opposites() {
        for (left, right) in [
            (GameKey::P1TurnLeft, GameKey::P1TurnRight),
            (GameKey::NesLeft, GameKey::NesRight),
        ] {
            let mut input = ClientInput::default();
            input.press(left);
            assert_eq!(spaceling_controls(&input), (-1.0, false, false, false));
            input.press(GameKey::P1Laser);
            assert_eq!(spaceling_controls(&input), (-1.0, true, false, false));
            input.press(GameKey::P1Reverse);
            assert_eq!(spaceling_controls(&input), (-1.0, true, true, false));
            input.release(GameKey::P1Reverse);
            for down in [GameKey::P1Brake, GameKey::NesDown] {
                input.press(down);
                assert_eq!(spaceling_controls(&input), (-1.0, true, false, true));
                input.release(down);
            }
            input.press(right);
            assert_eq!(spaceling_controls(&input), (0.0, true, false, false));
            input.release(left);
            input.release(GameKey::P1Laser);
            assert_eq!(spaceling_controls(&input), (1.0, false, false, false));
        }
    }

    #[test]
    fn gamepad_axes_buttons_release_and_disconnect() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(Rc::clone(&pads));
        for direction in [-1.0, 1.0] {
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: true,
                    dpad_left: direction < 0.0,
                    dpad_right: direction > 0.0,
                    south: true,
                    east: true,
                    dpad_down: true,
                    ..GamepadSeatInput::default()
                },
            );
            assert_eq!(spaceling_controls(&input), (direction, true, true, true));
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: true,
                    left_stick_x: direction,
                    ..GamepadSeatInput::default()
                },
            );
            assert_eq!(spaceling_controls(&input), (direction, false, false, false));
        }
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                ..GamepadSeatInput::default()
            },
        );
        assert_eq!(spaceling_controls(&input), (0.0, false, false, false));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: false,
                dpad_left: true,
                dpad_down: true,
                south: true,
                east: true,
                ..GamepadSeatInput::default()
            },
        );
        assert_eq!(spaceling_controls(&input), (0.0, false, false, false));
    }

    #[test]
    fn registry_creates_reproducible_lab_and_both_render_paths() {
        let viewport = Viewport::new(1280.0, 720.0);
        let mut lab = REGISTRATION
            .create(0, &Settings::default(), viewport, ScenarioStartMode::Normal)
            .unwrap();
        let initial = lab.render_frames(viewport);
        assert_eq!(initial, lab.render_frames(viewport));
        for _ in 0..60 {
            lab.step(
                &[SpacelingLabAction::control(1.0, false)],
                Duration::from_secs_f64(1.0 / 60.0),
            );
        }
        assert_ne!(initial, lab.render_frames(viewport));
        let fresh = REGISTRATION
            .create(0, &Settings::default(), viewport, ScenarioStartMode::Normal)
            .unwrap();
        assert_eq!(initial, fresh.render_frames(viewport));
        assert!(
            REGISTRATION
                .create(
                    0,
                    &Settings::default(),
                    viewport,
                    ScenarioStartMode::Benchmark(super::super::BenchmarkConfiguration::default())
                )
                .is_err()
        );
    }

    #[test]
    fn launch_demo_hands_the_live_valve_to_keyboard_and_pad() {
        let viewport = Viewport::new(800., 480.);
        let mut lab = LAUNCH_REGISTRATION
            .create(0, &Settings::default(), viewport, ScenarioStartMode::Normal)
            .unwrap();
        assert_eq!(lab.registration().id, "spaceling-launch");
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let dt = Duration::from_nanos(16_666_667);
        let step = |lab: &mut dyn ClientScenario, input: &mut ClientInput| {
            let actions = lab.map_input(input, false);
            lab.step(&actions, dt);
        };
        for _ in 0..717 {
            step(lab.as_mut(), &mut input);
        }
        input.press(GameKey::P1Reverse);
        step(lab.as_mut(), &mut input);
        assert!(lab.runtime_diagnostics().contains("launch_burning=true"));
        input.release(GameKey::P1Reverse);
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                east: true,
                ..Default::default()
            },
        );
        for _ in 0..59 {
            step(lab.as_mut(), &mut input);
        }
        assert!(lab.runtime_diagnostics().contains("launch_charge=0.000"));
        let frames = lab.render_frames(viewport);
        let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
        assert!(overlay.iter().any(|l| l.text == "ASCENT"));
        pads.borrow_mut().set_seat(0, GamepadSeatInput::default());
        for _ in 0..65 {
            step(lab.as_mut(), &mut input);
        }
        assert!(lab.render_frames(viewport)[0].camera.center.y > 19.);
    }

    #[test]
    fn keyboard_and_west_button_each_switch_trials_once_per_press() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        input.press(GameKey::P1Cannon);
        for title in ["RAIN SHELTER", "SPACELING LAB"] {
            for _ in 0..60 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            assert_eq!(lab.state.tick, 60);
            let frames = lab.render_frames(viewport);
            assert_eq!(frames, lab.render_frames(viewport));
            let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
            assert!(overlay.iter().any(|line| line.text == title));
            if title == "RAIN SHELTER" {
                for label in ["BANK", "OPEN", "Suit contact", "Bough"] {
                    assert!(overlay.iter().any(|line| line.text.starts_with(label)));
                }
                input.release(GameKey::P1Cannon);
                lab.step(&lab.map_input(&mut input, false), dt);
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        west: true,
                        ..GamepadSeatInput::default()
                    },
                );
            }
        }
    }

    #[test]
    fn keyboard_and_right_bumper_toggle_the_builder_once_per_press() {
        let viewport = Viewport::new(800., 480.);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let dt = Duration::from_secs_f64(1. / 60.);
        input.press(GameKey::P1Cannon);
        lab.step(&lab.map_input(&mut input, false), dt);
        input.release(GameKey::P1Cannon);
        input.press(GameKey::P1Wing);
        for title in ["SHELTER BUILDER", "RAIN SHELTER"] {
            for _ in 0..30 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            let frames = lab.render_frames(viewport);
            assert_eq!(frames, lab.render_frames(viewport));
            let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
            assert!(overlay.iter().any(|line| line.text == title));
            assert!(overlay.iter().any(|line| line.text.starts_with("J / RB")));
            input.release(GameKey::P1Wing);
            lab.step(&lab.map_input(&mut input, false), dt);
            pads.borrow_mut().set_seat(
                0,
                GamepadSeatInput {
                    connected: true,
                    right_bumper: true,
                    ..GamepadSeatInput::default()
                },
            );
        }
    }

    #[test]
    fn up_opens_and_restarts_counterweight_once_per_press() {
        let viewport = Viewport::new(800., 480.);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let dt = Duration::from_secs_f64(1. / 60.);
        for key in [Some(GameKey::P1Thrust), Some(GameKey::NesUp), None] {
            if let Some(key) = key {
                input.press(key);
            } else {
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        dpad_up: true,
                        ..Default::default()
                    },
                );
            }
            for _ in 0..30 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            assert_eq!(lab.state.tick, 30);
            let frames = lab.render_frames(viewport);
            assert_eq!(frames, lab.render_frames(viewport));
            let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
            for label in ["COUNTERWEIGHT", "Half log", "Branch center"] {
                assert!(overlay.iter().any(|line| line.text.starts_with(label)));
            }
            if let Some(key) = key {
                input.release(key);
            }
            lab.step(&lab.map_input(&mut input, false), dt);
        }
    }

    #[test]
    fn a_player_can_take_over_with_the_fastening_button_on_keyboard_or_gamepad() {
        let dt = Duration::from_secs_f64(1. / 60.);
        for keyboard in [true, false] {
            let mut lab = SpacelingLabClientScenario {
                state: SpacelingLabScenario::init(Default::default(), 0),
                brain: None,
                leases: crate::director::LeaseTable::default(),
            };
            let pads = Rc::new(RefCell::new(GamepadInput::default()));
            let mut input = ClientInput::new(Rc::clone(&pads));
            for _ in 0..4 {
                input.press(GameKey::P1ZoomIn);
                lab.step(&lab.map_input(&mut input, false), dt);
                input.release(GameKey::P1ZoomIn);
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            if keyboard {
                input.press(GameKey::P1ZoomOut);
            } else {
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        north: true,
                        ..Default::default()
                    },
                );
            }
            for _ in 0..70 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            let status = lab.runtime_diagnostics();
            assert!(status.contains("shelter_stage=Manual"), "{status}");
            assert!(status.contains("shelter_peg=true"));
            assert!(status.contains("shelter_wall=false"));
        }
    }

    #[test]
    fn u_and_left_bumper_cycle_the_searches_once_per_press() {
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let mut input = ClientInput::new(Rc::clone(&pads));
        let dt = Duration::from_secs_f64(1. / 60.);
        for (keyboard, title) in [
            (true, "1 / 7"),
            (false, "2 / 7"),
            (true, "3 / 7"),
            (false, "4 / 7"),
            (true, "5 / 7"),
            (false, "6 / 7"),
            (true, "7 / 7"),
            (false, "1 / 7"),
        ] {
            if keyboard {
                input.press(GameKey::P1ZoomIn);
            } else {
                pads.borrow_mut().set_seat(
                    0,
                    GamepadSeatInput {
                        connected: true,
                        left_bumper: true,
                        ..Default::default()
                    },
                );
            }
            for _ in 0..35 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            assert_eq!(lab.state.tick, 35);
            let (heading, stage, gauge) = if title == "7 / 7" {
                ("HIGH GROUND", "shelter_stage=Approach", "BELOW")
            } else if title == "6 / 7" {
                ("SPLICED ROOF", "shelter_stage=Saw", "INSIDE")
            } else if title == "5 / 7" {
                ("RAISED FLOOR", "shelter_stage=Peg", "INSIDE")
            } else if title == "4 / 7" {
                ("BUILD A SHELTER", "shelter_stage=Peg", "INSIDE")
            } else {
                ("MISSING COUNTERWEIGHT", "shelter_stage=Fetch", "BANK")
            };
            assert!(lab.runtime_diagnostics().contains(stage));
            for viewport in [
                Viewport::new(800., 480.),
                Viewport::new(800., 600.),
                Viewport::new(480., 800.),
            ] {
                let frames = lab.render_frames(viewport);
                assert_eq!(frames, lab.render_frames(viewport));
                let camera = frames[0].camera;
                assert!(camera.visible_width(viewport.aspect_ratio()) >= 11.59);
                let overlay =
                    crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
                assert!(
                    overlay
                        .iter()
                        .any(|line| line.text.starts_with(heading) && line.text.ends_with(title))
                );
                for label in ["U / LB  next", "J / RB  manual", gauge, "OPEN"] {
                    assert!(overlay.iter().any(|line| line.text == label));
                }
            }
            input.release(GameKey::P1ZoomIn);
            pads.borrow_mut().set_seat(0, GamepadSeatInput::default());
            lab.step(&lab.map_input(&mut input, false), dt);
        }
        input.press(GameKey::P1Wing);
        lab.step(&lab.map_input(&mut input, false), dt);
        assert!(lab.runtime_diagnostics().contains("shelter_stage=Manual"));
    }

    #[test]
    fn down_grips_the_stick_and_the_overlay_offers_release() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let mut input = ClientInput::default();
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..120 {
            lab.step(&[], dt);
        }
        for prompt in ["to grip", "to release", "to grip"] {
            let frames = lab.render_frames(viewport);
            assert_eq!(frames, lab.render_frames(viewport));
            let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
            assert!(
                overlay
                    .iter()
                    .any(|text| text.text.starts_with("Stick") && text.text.contains(prompt))
            );
            input.press(GameKey::NesDown);
            for _ in 0..25 {
                lab.step(&lab.map_input(&mut input, false), dt);
            }
            input.release(GameKey::NesDown);
            lab.step(&lab.map_input(&mut input, false), dt);
        }
    }

    #[test]
    fn knockback_frames_reach_both_renderers() {
        use crate::raster::{RasterOptions, RasterRenderer};

        let viewport = Viewport::new(1280.0, 720.0);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(SpacelingLabConfig::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        for _ in 0..120 {
            lab.step(&[SpacelingLabAction::control(0.0, false)], dt);
        }
        let mut captured = [false; 3];
        let mut raster = RasterRenderer::new();
        for tick in 0..1200 {
            lab.step(&[SpacelingLabAction::with_shove(0.0, false, tick == 0)], dt);
            let snapshot = lab.state.spaceling_snapshot();
            let index = if snapshot.recoveries > 0 {
                2
            } else if snapshot.recovery_progress > 0.35 {
                1
            } else if snapshot.knockdowns > 0 && snapshot.motion.angle.abs() > 0.9 {
                0
            } else {
                continue;
            };
            if captured[index] {
                continue;
            }
            let frames = lab.render_frames(viewport);
            assert!(crate::raster::primitive_count(&frames) > 20);
            let overlay = crate::render::raster_text_overlay(&frames, viewport, lab.frame_layout());
            let label = ["KNOCKED DOWN", "RECOVERING", "BALANCED"][index];
            assert!(
                overlay
                    .iter()
                    .any(|primitive| primitive.text.starts_with(label))
            );
            let image = raster.image_from_frames_with_layout(
                &frames,
                viewport,
                lab.frame_layout(),
                RasterOptions::default(),
            );
            let pixels = image.to_rgb8().unwrap();
            let suit_pixels = pixels
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, pixel)| {
                    let x = i % 1280;
                    let y = i / 1280;
                    (550..730).contains(&x)
                        && (260..460).contains(&y)
                        && pixel.r > 200
                        && pixel.b < 120
                })
                .count();
            assert!(suit_pixels > 60, "missing {label} pose: {suit_pixels}");
            if let Some(directory) = std::env::var_os("SPACEWARS_SPACELING_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                let name = ["knocked-down", "recovering", "balanced"][index];
                let file = std::fs::File::create(directory.join(format!("{name}.png"))).unwrap();
                let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                encoder.set_color(png::ColorType::Rgb);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(pixels.as_bytes())
                    .unwrap();
            }
            captured[index] = true;
            if captured.iter().all(|value| *value) {
                break;
            }
        }
        assert_eq!(captured, [true; 3]);
    }

    fn lab_with_brain() -> SpacelingLabClientScenario {
        let state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
        let genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            42,
            0,
            engine_common::brain_controls::BrainBinding::spaceling(),
        ));
        let driver =
            LiveCreatureDriver::from_genome("test-sp", "Test SP", genome, BodyProfile::spaceling())
                .unwrap();
        let brain = SpacelingBrainHost::new(driver, &state).unwrap();
        SpacelingLabClientScenario {
            state,
            brain: Some(brain),
            leases: crate::director::LeaseTable::default(),
        }
    }

    #[test]
    fn a_new_lab_trial_starts_with_fresh_brain_memory_and_beacon() {
        let mut lab = lab_with_brain();
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        let brain = lab.brain.as_mut().unwrap();
        let fresh = brain.driver.clone();

        // Capture a beacon before handing the planet to the live driver.
        let walk = [SpacelingLabAction::control(1., false)];
        for _ in 0..600 {
            SpacelingLabScenario::step(&mut lab.state, &walk, dt);
            if lab.state.advance_brain_goal(&mut brain.beacon).id == 2 {
                break;
            }
        }
        assert_eq!(lab.state.advance_brain_goal(&mut brain.beacon).id, 2);
        for _ in 0..12 {
            lab.step(&[], dt);
        }

        let switch = SpacelingLabAction {
            switch_held: true,
            ..Default::default()
        };
        let weight = SpacelingLabAction {
            counterweight_held: true,
            ..Default::default()
        };
        // Include a restart of the same bank layout, then return to the planet.
        for action in [switch, weight, weight, switch] {
            let decisions = lab.brain.as_ref().unwrap().decisions;
            for tick in 1..=2 {
                lab.step(&[action.encode()], dt);
                assert_eq!(lab.state.tick, tick);
                assert!(lab.state.brain_goal.is_none());
                let brain = lab.brain.as_ref().unwrap();
                assert_eq!(brain.decisions, decisions);
                assert_eq!(
                    brain.driver.last_spaceling_controls(),
                    fresh.last_spaceling_controls()
                );
            }
            let mut expected = fresh.clone();
            for i in 1..=5 {
                lab.step(&[], dt);
                let brain = lab.brain.as_ref().unwrap();
                assert_eq!(brain.decisions, decisions + i);
                assert_eq!(
                    brain.driver.last_spaceling_controls(),
                    expected.decide_spaceling(&brain.obs)
                );
            }
        }
        assert!(lab.state.is_planet_mode());
        let brain = lab.brain.as_mut().unwrap();
        assert_eq!(
            lab.state.advance_brain_goal(&mut brain.beacon),
            lab.state.advance_brain_goal(&mut PlanetBeacon::default())
        );
    }

    #[test]
    fn the_builder_can_take_over_from_a_live_beacon_brain() {
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for scavenge in [true, false] {
            let mut lab = lab_with_brain();
            lab.step(&[], dt);
            assert!(lab.state.brain_goal.is_some());
            if !scavenge {
                lab.step(
                    &[SpacelingLabAction {
                        counterweight_held: true,
                        ..Default::default()
                    }
                    .encode()],
                    dt,
                );
            }
            let decisions = lab.brain.as_ref().unwrap().decisions;
            lab.step(
                &[SpacelingLabAction {
                    scavenge_held: scavenge,
                    builder_held: !scavenge,
                    ..Default::default()
                }
                .encode()],
                dt,
            );
            for _ in 0..1800 {
                lab.step(&[SpacelingLabAction::control(0., false)], dt);
            }
            assert_eq!(lab.brain.as_ref().unwrap().decisions, decisions);
            assert!(
                lab.runtime_diagnostics().contains("shelter_stage=Dry"),
                "{}",
                lab.runtime_diagnostics()
            );
            assert!(lab.state.brain_goal.is_none());
            lab.step(&[SpacelingLabAction::control(0.2, false)], dt);
            assert!(lab.runtime_diagnostics().contains("shelter_stage=Manual"));
        }
    }

    #[test]
    fn neural_brain_drives_spaceling_lab_planet_and_yields_to_human_input() {
        let mut lab = lab_with_brain();
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..30 {
            lab.step(&[], dt);
        }
        assert!(lab.state.brain_goal.is_some());
        let diag = lab.runtime_diagnostics();
        assert!(diag.contains("spaceling_brain=test-sp"));
        assert!(diag.contains("spaceling_brain_active=true"));
        assert!(diag.contains("spaceling_brain_decisions=30"));
        // Rendering includes the brain goal beacon without panicking on either backend.
        let viewport = Viewport::new(800.0, 480.0);
        let frames = lab.render_frames(viewport);
        assert_eq!(frames, lab.render_frames(viewport));

        // Human movement immediately pauses autonomous brain control.
        lab.step(&[SpacelingLabAction::control(1.0, false)], dt);
        assert!(lab.state.brain_goal.is_none());
        assert!(
            lab.runtime_diagnostics()
                .contains("spaceling_brain_active=false")
        );

        // Pressing J / RB (builder_held) on the planet re-enables the brain cleanly.
        lab.step(
            &[SpacelingLabAction {
                builder_held: true,
                ..SpacelingLabAction::default()
            }
            .encode()],
            dt,
        );
        assert!(
            lab.runtime_diagnostics()
                .contains("spaceling_brain_active=true")
        );
    }

    #[test]
    fn scene_state_and_brain_hot_swap_work_on_spaceling_lab() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::CreatureTask;
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest};

        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "spaceling-swap",
            CreatureBrainOrigin {
                name: "Spaceling Swap".into(),
                task: CreatureTask::Spaceling,
                source_run_id: None,
                generation: Some(3),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random_for_binding(55, 0, BrainBinding::spaceling()),
        )
        .unwrap();
        let path = creature_brains::save_compressed(dir.path(), &entry, false).unwrap();

        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let initial = lab.scene_state().expect("spaceling-lab scene state");
        assert_eq!(initial.actors.len(), 1);
        assert_eq!(initial.actors[0].id, "spaceling_lab.spaceling");
        assert_eq!(initial.actors[0].controller, SceneActorController::Human);

        let swapped = lab
            .swap_scene_brain(&SceneBrainRequest::new(
                "spaceling_lab.spaceling",
                path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(swapped.controller, SceneActorController::C3);
        assert_eq!(swapped.brain.as_deref(), Some("spaceling-swap"));
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..5 {
            lab.step(&[], dt);
        }
        assert!(lab.scene_state().unwrap().actors[0].controller == SceneActorController::C3);
        assert!(lab.brain.as_ref().unwrap().decisions >= 5);

        let cleared = lab
            .swap_scene_brain(&SceneBrainRequest::new("spaceling_lab.spaceling", "human"))
            .unwrap();
        assert_eq!(cleared.controller, SceneActorController::Human);
        assert!(lab.brain.is_none());
    }

    #[test]
    fn director_lease_drives_scripted_and_c3_spaceling_with_human_priority_and_expiry() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneActorController,
            SceneClearRequest, SceneDirectRequest,
        };

        let dt = Duration::from_secs_f64(1.0 / 60.0);
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        for _ in 0..30 {
            lab.step(&[], dt);
        }

        // Unsupported directive is rejected cleanly.
        let bad = lab
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(DirectorDirective::Engage, DirectorTarget::SelfPos, 1_000),
            ))
            .unwrap_err();
        assert_eq!(
            bad.code(),
            spacewars_control::ControlFailureCode::InvalidRequest
        );

        // Scripted testbed go_to lease moves the spaceling and pauses countdown when dt == 0.
        let start_pos = lab.state.spaceling_snapshot().motion.position;
        let target = [start_pos.x + 3.0, start_pos.y];
        let directed = lab
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: target },
                    100, // 6 simulation ticks at 60 Hz
                ),
            ))
            .unwrap();
        assert_eq!(directed.actor, "spaceling_lab.spaceling");
        assert_eq!(directed.lease.status, "active");

        // Zero-dt (paused) steps must not consume TTL ticks.
        let before_pause = lab
            .leases
            .get("spaceling_lab.spaceling")
            .unwrap()
            .remaining_ticks;
        for _ in 0..10 {
            lab.step(&[], Duration::ZERO);
        }
        assert_eq!(
            lab.leases
                .get("spaceling_lab.spaceling")
                .unwrap()
                .remaining_ticks,
            before_pause
        );

        // Step 3 ticks: scripted lease drives the spaceling.
        for _ in 0..3 {
            lab.step(&[], dt);
        }
        let mid = lab.scene_state().unwrap();
        assert_eq!(mid.actors[0].controller, SceneActorController::Scripted);
        assert!(mid.actors[0].lease.is_some());

        // Human input strictly overrides active lease and latches `human_override`
        // across released frames so releasing keys never fights the player.
        lab.step(&[SpacelingLabAction::control(-1.0, false)], dt);
        let overridden = lab.scene_state().unwrap();
        assert_eq!(
            overridden.actors[0].lease.as_ref().unwrap().status,
            "human_override"
        );
        assert_eq!(overridden.actors[0].controller, SceneActorController::Human);

        // Releasing keys on the next tick stays in `human_override` and keeps human control.
        lab.step(&[SpacelingLabAction::default().encode()], dt);
        let released = lab.scene_state().unwrap();
        assert_eq!(
            released.actors[0].lease.as_ref().unwrap().status,
            "human_override"
        );
        assert_eq!(released.actors[0].controller, SceneActorController::Human);
        assert_eq!(lab.state.control.walk, 0.0);

        // Final tick expires the 6-tick lease cleanly without fighting human input.
        lab.step(&[SpacelingLabAction::default().encode()], dt);
        assert!(lab.scene_state().unwrap().actors[0].lease.is_none());
        assert_eq!(lab.state.control.walk, 0.0);

        // C3 brain executes leased goal, latches human override cleanly without falling
        // back to scripted, re-arms on a new `scene direct`, and restores beacon on clear.
        let mut c3_lab = lab_with_brain();
        let goal_pt = [start_pos.x + 2.5, start_pos.y];
        let res = c3_lab
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: goal_pt },
                    2_000,
                ),
            ))
            .unwrap();
        assert_eq!(res.lease.lease_id, 1);
        assert_eq!(res.lease.status, "active");
        for _ in 0..10 {
            c3_lab.step(&[], dt);
        }
        assert!(c3_lab.brain.as_ref().unwrap().decisions >= 10);
        assert_eq!(
            c3_lab.state.brain_goal,
            Some(engine_core::Vec2::new(goal_pt[0], goal_pt[1]))
        );
        // Human touches control -> latches human_override; releasing keys must NOT fall back to scripted.
        c3_lab.step(&[SpacelingLabAction::control(-1.0, false)], dt);
        c3_lab.step(&[SpacelingLabAction::default().encode()], dt);
        let after_release = c3_lab.scene_state().unwrap();
        assert_eq!(
            after_release.actors[0].lease.as_ref().unwrap().status,
            "human_override"
        );
        assert_eq!(
            after_release.actors[0].controller,
            SceneActorController::Human
        );
        // A new `scene direct` allocates lease_id 2 and re-arms the installed C3 brain.
        let res2 = c3_lab
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(DirectorDirective::Dwell, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(res2.lease.lease_id, 2);
        assert_eq!(res2.lease.status, "active");
        assert!(c3_lab.brain.as_ref().unwrap().active);
        let cleared = c3_lab
            .clear_scene_leases(&SceneClearRequest::new(Some(
                "spaceling_lab.spaceling".into(),
            )))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["spaceling_lab.spaceling".to_owned()]);
        assert!(c3_lab.scene_state().unwrap().actors[0].lease.is_none());

        // Real Dwell on scripted spaceling stays `active` before CREATURE_DWELL_TICKS and
        // transitions to `arrived` after holding still inside arrival_radius.
        let mut dwell_lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(SpacelingLabConfig::default(), 7),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        for _ in 0..20 {
            dwell_lab.step(&[], dt);
        }
        let d_res = dwell_lab
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(DirectorDirective::Dwell, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(d_res.lease.status, "active");
        for _ in 0..30 {
            dwell_lab.step(&[], dt);
        }
        assert_eq!(
            dwell_lab.scene_state().unwrap().actors[0]
                .lease
                .as_ref()
                .unwrap()
                .status,
            "active"
        );
        for _ in 0..90 {
            dwell_lab.step(&[], dt);
        }
        assert_eq!(
            dwell_lab.scene_state().unwrap().actors[0]
                .lease
                .as_ref()
                .unwrap()
                .status,
            "arrived"
        );
    }

    #[test]
    fn director_hold_lease_overrides_spaceling_launch_demo_and_neutralizes_lost_target() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneDirectRequest,
        };

        let dt = Duration::from_secs_f64(1.0 / 60.0);
        // B10: `hold self` in `spaceling-launch` must suppress the autonomous launch demo.
        let mut launch = SpacelingLabClientScenario {
            state: SpacelingLabScenario::vertical_launch(Default::default(), true),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        for _ in 0..20 {
            launch.step(&[], dt);
        }
        let start_y = launch.state.spaceling_snapshot().motion.position.y;
        let held = launch
            .direct_scene(&SceneDirectRequest::new(
                "spaceling_lab.spaceling",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(held.lease.status, "arrived");
        for _ in 0..120 {
            launch.step(&[], dt);
        }
        let end_y = launch.state.spaceling_snapshot().motion.position.y;
        assert!(
            (end_y - start_y).abs() < 0.8,
            "hold self lease must suppress spaceling-launch demo (start_y={start_y}, end_y={end_y})"
        );
        assert_eq!(launch.state.control.walk, 0.0);
        assert!(!launch.state.control.jump_held);

        // B2: TargetLost neutralizes previous walk controls instead of leaving them latched.
        let mut lab = SpacelingLabClientScenario {
            state: SpacelingLabScenario::init(Default::default(), 0),
            brain: None,
            leases: crate::director::LeaseTable::default(),
        };
        let pos = lab.state.spaceling_snapshot().motion.position;
        lab.direct_scene(&SceneDirectRequest::new(
            "spaceling_lab.spaceling",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point {
                    pos: [pos.x + 5.0, pos.y],
                },
                2_000,
            ),
        ))
        .unwrap();
        for _ in 0..5 {
            lab.step(&[], dt);
        }
        lab.direct_scene(&SceneDirectRequest::new(
            "spaceling_lab.spaceling",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Actor {
                    id: "nonexistent".into(),
                },
                2_000,
            ),
        ))
        .unwrap();
        lab.step(&[], dt);
        assert_eq!(
            lab.scene_state().unwrap().actors[0]
                .lease
                .as_ref()
                .unwrap()
                .status,
            "target_lost"
        );
        assert_eq!(lab.state.control.walk, 0.0);
        assert!(!lab.state.control.jump_held);
    }
}
