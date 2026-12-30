use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::{
    input::{ClientInput, GameKey},
    render::{FrameLayout, Viewport},
};
use engine_common::{Action, RenderFrame, Scenario, Settings, StepResult, TickModel};
use engine_rapier::profile::{Profile, span};
use scenario_scorched_earth::{
    Controls, CpuPolicy, Landscape, ScorchedAction, ScorchedConfig, ScorchedScenario,
    ScorchedState, SeatControls, grass::Preset,
};
use std::time::Duration;

mod pilots;
use pilots::TankPilots;

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "scorched-earth",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(2),
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: true,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Scorched Earth: A/D drives; Left/Right adjusts elevation; Up/Down or W/S adjusts power. Hold Space to fire. Tap/release Tab to select the other tank, or hold Tab+Left/Right to drive. V toggles Demo; the CPU drives into range, stops and shoots. When stopped on tilted terrain, it can seek nearby flatter footing and hold it for a shot. CPU drive ON/stationary provides a stationary comparison. The bottom-right button cycles scripted pilots and, with saved Clock tank brains, Mix and Neural. NN marks a neural tank. Choose Neural to play against one, then V to watch two fight. Changing pilots restarts the same hills. Learning corrects aim from real shots; Learning + move can briefly relocate after a hit while its aim is uncertain. Plotting + move traces a trial shell for each angle before every shot, so it can fire through an opening, and moves after hits as Learning + move does. Labels above CPU tanks show ranging, watching a shot, acquired aim, plotting, or relocation. Hold the on-screen Drive buttons to move. Pines can block a shot or catch a wheel. Reverse as the nose rises to avoid rolling over. Wheels have limited motor torque and real spring/damper travel. T switches Round/Angular dirt and resets. K toggles collapse; Drive course cycles flat, step, slope, trench and rubble, then returns to the duel. Courses disable firing and park the far tank; V switches CPU/manual and Reset repeats the obstacle. The course driver button cycles Goal driver, stationary and Range driver. Goal driver travels to the flag, stops there, and can retreat for a bounded retry; changing drivers preserves its retry history until Reset. The HUD shows progress, support, route refusal and spring lengths. J cycles duel, barrage, bank, low drop, high drop, hillside, roof and the driving courses. Hillside Demo fires three shots; Roof fires one shot under a bridge. Turn Demo off to drive/aim/fire manually in those encounters. Bank/Drop/Barrage retain their stationary fixtures. In hillside/roof, K cycles combined physics; in bank/drop it cycles strength. Hold Tab+T for the bank test or Tab+K for physics. R restarts with the same seed. Gamepad: left stick drives; right stick aims/power. D-pad aims/power; hold left face (Tank) with horizontal d-pad to drive on a Picade. Tap/release left face selects a tank; bottom face/right trigger fires, top face switches dirt, right shoulder toggles Demo; left shoulder cycles scenes. Right face toggles collapse/strength; Tank+top face opens Bank, Tank+right face changes physics. Start/Esc pauses. Wheels can spin even in the air. The tank cannot right itself automatically. Destroy the opponent or its footing. Material capacity rejections preserve dirt; combat damage still applies.",
    create,
};

struct ScorchedClient {
    state: ScorchedState,
    pilots: Option<Box<TankPilots>>,
    profile: Option<Profile>,
}
fn create(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let profile =
        (std::env::var("SPACEWARS_SCORCHED_PROFILE").as_deref() == Ok("1")).then(Profile::default);
    let trial = std::env::var("SPACEWARS_SCORCHED_TRIAL").ok();
    let mut state = launch_state(seed, trial.as_deref());
    let pilots = TankPilots::load(&mut state, settings, seed, None);
    Ok(Box::new(ScorchedClient {
        state,
        pilots,
        profile,
    }))
}

fn launch_state(seed: u64, trial: Option<&str>) -> ScorchedState {
    let mut config = ScorchedConfig {
        grass: Preset::Pines,
        cpu_footing: [true; 2],
        cpu_policy: [CpuPolicy::Reactive; 2],
        course_goal_driving: true,
        ..Default::default()
    };
    if let Some(choice) = trial {
        use engine_rapier::terrain::GrainShape;
        let trial = match choice.to_ascii_lowercase().as_str() {
            "bare" => {
                config.grass = Preset::Bare;
                None
            }
            "pines" => None,
            "mixed" => {
                config.grass = Preset::Living;
                None
            }
            "grass-only" => {
                config.grass = Preset::GrassOnly;
                None
            }
            "rooting" => {
                config.grass = Preset::Recovering;
                None
            }
            "established" => {
                config.grass = Preset::Sparse;
                None
            }
            "evergreen-round" => Some(ScorchedState::evergreen_trial(GrainShape::Round, seed)),
            "evergreen" | "evergreen-angular" => {
                Some(ScorchedState::evergreen_trial(GrainShape::Hexagon, seed))
            }
            "moss-round" => Some(ScorchedState::moss_trial(GrainShape::Round, seed)),
            "moss" | "moss-angular" => Some(ScorchedState::moss_trial(GrainShape::Hexagon, seed)),
            "grass-round" => Some(ScorchedState::grass_trial(GrainShape::Round, seed)),
            "grass" | "grass-angular" => {
                Some(ScorchedState::grass_trial(GrainShape::Hexagon, seed))
            }
            _ => Landscape::ALL
                .into_iter()
                .find(|s| s.label().eq_ignore_ascii_case(choice))
                .map(|scene| ScorchedState::terrain_trial(scene, seed)),
        };
        if let Some(state) = trial {
            return state;
        }
    }
    ScorchedScenario::init(config, seed)
}
impl ClientScenario for ScorchedClient {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }
    fn tick_model(&self) -> TickModel {
        ScorchedScenario::tick_model()
    }
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        let mut step = || match &mut self.pilots {
            Some(pilots) => {
                ScorchedScenario::step_with_pilots(&mut self.state, actions, dt, |state| {
                    pilots.decide(state)
                })
            }
            None => ScorchedScenario::step(&mut self.state, actions, dt),
        };
        let Some(profile) = self.profile.as_mut().filter(|_| !dt.is_zero()) else {
            return step();
        };
        let result = profile.measure(|| {
            let _span = span("update");
            step()
        });
        let physics = self.state.last_physics;
        profile.record("rapier", physics.rapier_step_time);
        profile.record("solver", physics.solver_time);
        if let Some(ccd) = physics.ccd_time {
            profile.record("ccd", ccd);
        }
        profile.record("contact_price", self.state.contact_times().price);
        result
    }
    fn map_input(&self, input: &mut ClientInput, _benchmark: bool) -> Vec<Action> {
        let mut primary = controls(input);
        if self.state.grass().is_some_and(|g| !g.armed()) {
            // The observation trial holds fire. Let the D-pad drive the
            // shading tank directly, including on a single-stick cabinet.
            if primary.drive == 0.0 {
                primary.drive = primary.aim;
            }
            primary.aim = 0.0;
        }
        let mut actions = vec![ScorchedAction::Controls(primary).encode()];
        if self.state.config.two_player || input.is_gamepad_seat_connected(1) {
            actions.push(
                ScorchedAction::SeatControls {
                    player: 1,
                    controls: seat_2_controls(input),
                }
                .encode(),
            );
        }
        actions
    }
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        let names = std::array::from_fn(|i| self.pilots.as_ref()?.caption(i));
        vec![
            self.state
                .render_with_pilots(viewport.width, viewport.height, names),
        ]
    }
    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }
    fn reset_round(&mut self) -> bool {
        self.state.command(scenario_scorched_earth::Command::Reset);
        if let Some(pilots) = &mut self.pilots {
            pilots.reset();
        }
        true
    }
    fn configure_remote_seats(
        &mut self,
        _local_views: Vec<usize>,
        seat_labels: [Option<String>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    ) {
        if seat_labels[1].is_some() {
            self.state.set_two_player(true);
            if let Some(pilots) = &mut self.pilots {
                pilots.reset();
            }
        }
        let [p1, p2, ..] = seat_labels;
        self.state.set_seat_labels([p1, p2]);
    }
    fn hand_seat_to_bot(&mut self, seat: usize) -> bool {
        if seat == 1 && self.state.config.two_player {
            self.state.set_two_player(false);
            self.state.set_seat_labels([None, None]);
            return true;
        }
        false
    }
    fn runtime_diagnostics(&self) -> String {
        let (hp1, elev1, _, shots1) = self.state.tank_summary(0);
        let (hp2, elev2, _, shots2) = self.state.tank_summary(1);
        let mut status = format!(
            "scorched_two_player={}\nscorched_t1_hp={hp1:.0}\nscorched_t2_hp={hp2:.0}\nscorched_t1_elev_deg={elev1:.1}\nscorched_t2_elev_deg={elev2:.1}\nscorched_t1_shots={shots1}\nscorched_t2_shots={shots2}",
            self.state.config.two_player
        );
        for slot in 0..2 {
            let (label, decisions) = self
                .pilots
                .as_ref()
                .and_then(|p| p.status(slot))
                .unwrap_or((
                    if self.state.bot_seat(slot) {
                        "scripted"
                    } else {
                        "human"
                    },
                    0,
                ));
            let n = slot + 1;
            status.push_str(&format!(
                "\nscorched_t{n}_brain={label}\nscorched_t{n}_brain_decisions={decisions}"
            ));
        }
        if self.state.config.grass == Preset::Pines {
            status.push_str("\nscorched_pine_duel=true");
        }
        if let Some(trial) = self.state.grass() {
            status.push_str(&format!("\nscorched_grass={}", trial.inspection()));
        }
        if let Some(profile) = &self.profile {
            // Inclusive cumulative spans. Take differences between reports on
            // the same client, without clearing samples when a reader polls.
            let report = serde_json::json!({
                "tick": self.state.tick, "bodies": self.state.body_count(),
                "colliders": self.state.collider_count(), "fragments": self.state.fragment_count(),
                "joints": self.state.world().joint_count(), "contacts": self.state.last_physics.contacts,
                "contact_pairs": self.state.last_physics.contact_pairs,
                "rejected_batches": self.state.contact_diagnostics().rejected_batches,
                "unpriced": self.state.contact_diagnostics().unpriced,
                "loose": self.state.loose_cells(), "deposited": self.state.deposited_cells(),
                "impacts": self.state.impacts, "rejected": self.state.rejected_blasts,
                "spans": profile.samples()
            });
            status.push_str(&format!("\nscorched_profile={report}"));
        }
        status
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
fn controls(input: &ClientInput) -> Controls {
    let (_, fire, collapse) = input.spaceling_gamepad_input(0);
    let (drive, horizontal) = input.scorched_gamepad_motion();
    let (stick, trigger, vertical) = input.terrain_gamepad_mining();
    let tools = input.terrain_gamepad_tools();
    let pressed = |a, b| input.is_pressed(a) || input.is_pressed(b);
    let axis = |negative, positive, fallback| match (negative, positive) {
        (true, false) => -1.0,
        (false, true) => 1.0,
        (true, true) => 0.0,
        _ => fallback,
    };
    Controls {
        drive: axis(
            input.is_pressed(GameKey::P1TurnLeft)
                || (input.is_pressed(GameKey::NesSelect) && input.is_pressed(GameKey::NesLeft)),
            input.is_pressed(GameKey::P1TurnRight)
                || (input.is_pressed(GameKey::NesSelect) && input.is_pressed(GameKey::NesRight)),
            drive,
        ),
        aim: axis(
            input.is_pressed(GameKey::NesLeft) && !input.is_pressed(GameKey::NesSelect),
            input.is_pressed(GameKey::NesRight) && !input.is_pressed(GameKey::NesSelect),
            if stick.x != 0.0 { stick.x } else { horizontal },
        ),
        power: axis(
            pressed(GameKey::P1Brake, GameKey::NesDown),
            pressed(GameKey::P1Thrust, GameKey::NesUp),
            if stick.y != 0.0 { stick.y } else { vertical },
        ),
        fire: fire
            || (trigger && !input.scorched_gamepad_barrage())
            || input.is_pressed(GameKey::P1Laser),
        collapse: collapse || input.is_pressed(GameKey::P1Cannon),
        barrage: input.scorched_gamepad_barrage() || input.is_pressed(GameKey::P1Wing),
        select: tools.tunnel || input.is_pressed(GameKey::NesSelect),
        shape: tools.cycle_tool || input.is_pressed(GameKey::TerrainTool),
        demo: tools.cycle_view || input.is_pressed(GameKey::TerrainView),
    }
}

fn seat_2_controls(input: &ClientInput) -> SeatControls {
    let (drive, aim, power, fire) = input.scorched_seat_gamepad(1);
    if input.is_remote_seat(1) {
        return SeatControls {
            drive,
            aim,
            power,
            fire,
        };
    }
    let axis = |neg, pos, fallback| match (neg, pos) {
        (true, false) => -1.0,
        (false, true) => 1.0,
        (true, true) => 0.0,
        _ => fallback,
    };
    SeatControls {
        drive: axis(
            input.is_pressed(GameKey::P2TurnLeft) && input.is_pressed(GameKey::P2Wing),
            input.is_pressed(GameKey::P2TurnRight) && input.is_pressed(GameKey::P2Wing),
            drive,
        ),
        aim: axis(
            input.is_pressed(GameKey::P2TurnLeft) && !input.is_pressed(GameKey::P2Wing),
            input.is_pressed(GameKey::P2TurnRight) && !input.is_pressed(GameKey::P2Wing),
            aim,
        ),
        power: axis(
            input.is_pressed(GameKey::P2Brake),
            input.is_pressed(GameKey::P2Thrust),
            power,
        ),
        fire: fire || input.is_pressed(GameKey::P2Laser),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{GamepadInput, GamepadSeatInput};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn playable_hills_start_with_pines_and_keep_the_chosen_bed_on_restart() {
        use scenario_scorched_earth::Command;
        let mut game = launch_state(19, None);
        let pine = launch_state(19, Some("pines"));
        let mut mixed = launch_state(19, Some("mixed"));
        assert_eq!(game.observation_hash(), pine.observation_hash());
        assert_eq!(game.config.grass, Preset::Pines);
        assert_eq!(mixed.config.grass, Preset::Living);
        for command in [Command::Shape, Command::Reset] {
            game.command(command);
            mixed.command(command);
            let bed = game.grass().unwrap();
            let plain = mixed.grass().unwrap();
            assert!(bed.armed() && plain.armed());
            assert_eq!(bed.observe(), plain.observe());
            assert!(bed.inspection()["evergreen"].is_object());
            assert!(plain.inspection()["evergreen"].is_null());
        }
    }

    #[test]
    fn profiling_counts_the_actual_solves_and_light_batches_without_advancing_on_pause() {
        for grass in [
            Preset::Bare,
            Preset::Sparse,
            Preset::Recovering,
            Preset::GrassOnly,
            Preset::Living,
            Preset::Pines,
        ] {
            let mut client = ScorchedClient {
                pilots: None,
                state: ScorchedScenario::init(
                    ScorchedConfig {
                        grass,
                        ..Default::default()
                    },
                    19,
                ),
                profile: Some(Profile::default()),
            };
            let mut control = client.state.clone();
            let dt = Duration::from_secs_f64(1. / 60.);
            for _ in 0..120 {
                client.step(&[], dt);
                ScorchedScenario::step(&mut control, &[], dt);
            }
            assert_eq!(client.state.observation_hash(), control.observation_hash());
            let report = client.runtime_diagnostics();
            client.step(&[], Duration::ZERO);
            assert_eq!(client.runtime_diagnostics(), report);
            let plants = report
                .lines()
                .find_map(|line| line.strip_prefix("scorched_grass="));
            assert_eq!(plants.is_some(), grass != Preset::Bare);
            if let Some(data) = plants {
                let g: serde_json::Value = serde_json::from_str(data).unwrap();
                assert_eq!(g["recovery"].is_object(), grass != Preset::Sparse);
                assert_eq!(
                    g["seeds"].is_object(),
                    matches!(grass, Preset::Living | Preset::Pines | Preset::GrassOnly)
                );
                assert_eq!(
                    g["moss"].is_object(),
                    matches!(grass, Preset::Living | Preset::Pines)
                );
                assert_eq!(g["evergreen"].is_object(), grass == Preset::Pines);
                assert_eq!(
                    report.contains("scorched_pine_duel=true"),
                    grass == Preset::Pines
                );
            }
            let (_, json) = report.rsplit_once("scorched_profile=").unwrap();
            let profile: serde_json::Value = serde_json::from_str(json).unwrap();
            let spans = &profile["spans"];
            assert_eq!(profile["tick"], 120);
            assert_eq!(spans["update"]["calls"], 120);
            assert_eq!(spans["world_step"]["calls"], 120);
            if grass == Preset::Bare {
                assert!(spans["grass_motion"].is_null());
                assert!(spans["grass_biology"].is_null());
            } else {
                assert_eq!(spans["grass_motion"]["calls"], 120);
                assert_eq!(spans["grass_biology"]["calls"], 2);
                assert_eq!(spans["grass_light"]["calls"], 2);
            }
        }
    }

    #[test]
    fn controller_buttons_and_axes_release_after_disconnect() {
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let input = ClientInput::new(Rc::clone(&pads));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                south: true,
                east: true,
                left_bumper: true,
                west: true,
                north: true,
                right_bumper: true,
                right_stick_x: 0.8,
                right_stick_y: 0.7,
                left_stick_x: 0.9,
                ..Default::default()
            },
        );
        let c = controls(&input);
        assert!(c.fire && c.select && c.shape && c.demo && c.collapse && c.barrage);
        assert!(c.aim > 0.0 && c.power > 0.0);
        assert!(c.drive > 0.0);
        pads.borrow_mut().set_seat(0, GamepadSeatInput::default());
        assert_eq!(controls(&input), Controls::default());
    }

    #[test]
    fn keyboard_and_picade_dpad_use_the_same_controls() {
        let mut keyboard = ClientInput::default();
        for key in [GameKey::NesRight, GameKey::NesUp, GameKey::P1Laser] {
            keyboard.press(key);
        }
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let pad = ClientInput::new(Rc::clone(&pads));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                dpad_right: true,
                dpad_up: true,
                south: true,
                ..Default::default()
            },
        );
        assert_eq!(controls(&keyboard), controls(&pad));
        keyboard.clear();
        assert_eq!(controls(&keyboard), Controls::default());
    }

    #[test]
    fn grass_trial_drives_with_the_d_pad_alone() {
        let mut keyboard = ClientInput::default();
        keyboard.press(GameKey::NesLeft);
        let scene = ScorchedClient {
            pilots: None,
            profile: None,
            state: ScorchedState::grass_trial(engine_rapier::terrain::GrainShape::Round, 309),
        };
        let actions = scene.map_input(&mut keyboard, false);
        let Some(ScorchedAction::Controls(c)) = ScorchedAction::decode(&actions[0]) else {
            panic!("expected tank controls");
        };
        assert_eq!((c.drive, c.aim), (-1., 0.));
    }

    #[test]
    fn live_fire_returns_the_d_pad_to_aim_and_keeps_the_other_tank_parked() {
        let mut client = ScorchedClient {
            pilots: None,
            profile: None,
            state: ScorchedState::grass_trial(engine_rapier::terrain::GrainShape::Round, 309),
        };
        let mut keys = ClientInput::default();
        let mut step = |input: &mut ClientInput| {
            let actions = client.map_input(input, false);
            client.step(&actions, Duration::from_secs_f32(1. / 60.));
            client.state.tank_summary(0)
        };
        keys.press(GameKey::P1Wing);
        let start = step(&mut keys);
        keys.clear();
        keys.press(GameKey::NesLeft);
        assert!(step(&mut keys).1 < start.1);
        keys.clear();
        keys.press(GameKey::P1Laser);
        assert_eq!(step(&mut keys).3, 1);
        keys.clear();
        for _ in 0..320 {
            step(&mut keys);
        }
        assert_eq!(client.state.tank_summary(1).3, 0);
        assert!(client.state.grass().unwrap().armed());
    }

    #[test]
    fn drive_and_aim_are_independent_and_picade_chord_only_drives() {
        let mut keyboard = ClientInput::default();
        keyboard.press(GameKey::P1TurnRight);
        keyboard.press(GameKey::NesLeft);
        let c = controls(&keyboard);
        assert_eq!((c.drive, c.aim), (1.0, -1.0));
        let pads = Rc::new(RefCell::new(GamepadInput::default()));
        let pad = ClientInput::new(Rc::clone(&pads));
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                left_stick_x: 1.0,
                right_stick_x: -1.0,
                ..Default::default()
            },
        );
        assert_eq!(controls(&pad), c);
        keyboard.clear();
        keyboard.press(GameKey::NesSelect);
        keyboard.press(GameKey::NesRight);
        pads.borrow_mut().set_seat(
            0,
            GamepadSeatInput {
                connected: true,
                west: true,
                dpad_right: true,
                ..Default::default()
            },
        );
        assert_eq!(controls(&pad), controls(&keyboard));
        let c = controls(&pad);
        assert_eq!((c.drive, c.aim), (1.0, 0.0));
        assert!(c.select);
    }

    #[test]
    fn tanks_and_controls_remain_visible_in_landscape_and_portrait() {
        use crate::raster::{RasterOptions, RasterRenderer};
        let scene = ScorchedClient {
            pilots: None,
            profile: None,
            state: ScorchedScenario::init(ScorchedConfig::default(), 42),
        };
        for viewport in [Viewport::new(800.0, 480.0), Viewport::new(800.0, 1280.0)] {
            let frames = scene.render_frames(viewport);
            assert_eq!(frames, scene.render_frames(viewport));
            let overlay =
                crate::render::raster_text_overlay(&frames, viewport, scene.frame_layout());
            for label in [
                "YOU · 100",
                "CPU · 100",
                "Angle −",
                "Reset",
                "Hills",
                "Physics: off",
                "Drop test",
                "Drive left",
                "Drive right",
                "CPU drive ON",
                "Drive course",
            ] {
                let item = overlay.iter().find(|p| p.text == label).expect(label);
                assert!(item.x >= 0.0 && item.x < viewport.width, "{label}");
                assert!(item.y >= 0.0 && item.y < viewport.height, "{label}");
            }
            let image = RasterRenderer::new().image_from_frames_with_layout(
                &frames,
                viewport,
                scene.frame_layout(),
                RasterOptions::default(),
            );
            let pixels = image.to_rgb8().unwrap();
            // Green blades share the ordinary tank view at either aspect ratio.
            let green = pixels
                .as_slice()
                .iter()
                .filter(|p| p.g > 200 && p.r < 165 && p.b < 130)
                .count();
            assert!(green > 15, "{green} grass pixels at {viewport:?}");
            for (r, g, b) in [(97_u8, 207_u8, 171_u8), (245, 135, 79)] {
                assert!(
                    pixels
                        .as_slice()
                        .iter()
                        .filter(|p| p.r.abs_diff(r) <= 1
                            && p.g.abs_diff(g) <= 1
                            && p.b.abs_diff(b) <= 1)
                        .count()
                        > 80,
                    "both physical tank hulls must be visible"
                );
            }
        }
    }

    #[test]
    fn evergreen_trial_shows_roots_both_tanks_and_failed_sites() {
        use crate::raster::{RasterOptions, RasterRenderer};
        for (seed, grips, label) in [(320, 56, "2 trees"), (640, 28, "Skipped 1")] {
            let mut scene = ScorchedClient {
                pilots: None,
                profile: None,
                state: ScorchedState::evergreen_trial(
                    engine_rapier::terrain::GrainShape::Hexagon,
                    seed,
                ),
            };
            for viewport in [Viewport::new(800., 480.), Viewport::new(1024., 768.)] {
                let frames = scene.render_frames(viewport);
                let overlay =
                    crate::render::raster_text_overlay(&frames, viewport, scene.frame_layout());
                for caption in [
                    "EVERGREENS",
                    label,
                    "PARKED",
                    "YOU",
                    "Cut bank",
                    "Reset",
                    &format!("{grips} root grips"),
                ] {
                    assert!(
                        overlay.iter().any(|t| t.text.contains(caption)),
                        "{caption}"
                    );
                }
                assert!(overlay.iter().any(|t| t.text == "Live fire"));
                let image = RasterRenderer::new().image_from_frames_with_layout(
                    &frames,
                    viewport,
                    scene.frame_layout(),
                    RasterOptions::default(),
                );
                let pixels = image.to_rgb8().unwrap();
                let count = pixels
                    .as_slice()
                    .iter()
                    .filter(|p| {
                        p.g.abs_diff(128) <= 1 && p.r.abs_diff(23) <= 1 && p.b.abs_diff(90) <= 1
                    })
                    .count();
                assert!(count > 40, "evergreen sprays at {viewport:?}");
            }
            scene
                .state
                .command(scenario_scorched_earth::Command::Barrage);
            let viewport = Viewport::new(800., 480.);
            let frames = scene.render_frames(viewport);
            let overlay =
                crate::render::raster_text_overlay(&frames, viewport, scene.frame_layout());
            for caption in [
                "26°",
                "Ready",
                "Wood breaks 0",
                "Foliage lost 0",
                "Aim +",
                "Fire",
            ] {
                assert!(
                    overlay.iter().any(|t| t.text.contains(caption)),
                    "{caption}"
                );
            }
        }
    }

    #[test]
    fn evergreen_cut_tracks_only_the_undermined_pine() {
        use scenario_scorched_earth::Command;
        let mut scene = ScorchedClient {
            pilots: None,
            profile: None,
            state: ScorchedState::evergreen_trial(engine_rapier::terrain::GrainShape::Hexagon, 320),
        };
        let viewport = Viewport::new(800., 480.);
        for labels in [
            ["Cut 1 of 2", "On hill 23", "On debris 5", "Undercut"],
            ["Cut 2 of 2", "On hill 0", "On debris 28", "Cut done"],
        ] {
            scene.state.command(Command::Collapse);
            let frames = scene.render_frames(viewport);
            let overlay =
                crate::render::raster_text_overlay(&frames, viewport, scene.frame_layout());
            for label in labels {
                assert!(overlay.iter().any(|t| t.text.contains(label)), "{label}");
            }
        }
    }

    #[test]
    fn all_three_mats_change_the_hill_pixels_at_kiosk_resolution() {
        use crate::raster::{RasterOptions, RasterRenderer};
        for viewport in [Viewport::new(800., 480.), Viewport::new(1024., 768.)] {
            let raster = |grass| {
                let scene = ScorchedClient {
                    pilots: None,
                    profile: None,
                    state: ScorchedScenario::init(
                        ScorchedConfig {
                            grass,
                            ..Default::default()
                        },
                        19,
                    ),
                };
                RasterRenderer::new()
                    .image_from_frames_with_layout(
                        &scene.render_frames(viewport),
                        viewport,
                        scene.frame_layout(),
                        RasterOptions::default(),
                    )
                    .to_rgb8()
                    .unwrap()
            };
            let control = raster(Preset::GrassOnly);
            let mixed = raster(Preset::Living);
            // Compare with the same grass and terrain. Look for a distinct
            // patch of green in each third, even at the smaller resolution.
            let mut changed = [0; 3];
            let width = mixed.width() as usize;
            for (i, (a, b)) in control.as_slice().iter().zip(mixed.as_slice()).enumerate() {
                if a != b && b.g > b.r && b.g > b.b {
                    changed[3 * (i % width) / width] += 1;
                }
            }
            assert!(
                changed.iter().all(|n| *n >= 2),
                "{changed:?} at {viewport:?}"
            );
        }
    }

    #[test]
    fn remote_seat_drives_tank_2_independently_and_hands_back_to_cpu() {
        use crate::stations::remote::RemoteGamepadState;
        let (input, _pads) = crate::input::new_shared_input();
        let mut scene = ScorchedClient {
            pilots: None,
            profile: None,
            state: ScorchedScenario::init(ScorchedConfig::default(), 42),
        };
        scene.configure_remote_seats(Vec::new(), [None, Some("Guest · P1".into()), None, None]);
        assert!(scene.state.config.two_player);

        // Remote seat holds D-pad right + South; local P2 keyboard is isolated.
        input.borrow_mut().press(GameKey::P2TurnLeft);
        input.borrow_mut().set_remote_seat_pad(
            1,
            Some(RemoteGamepadState {
                buttons: RemoteGamepadState::BIT_CONNECTED
                    | RemoteGamepadState::BIT_DPAD_RIGHT
                    | RemoteGamepadState::BIT_SOUTH,
                ..RemoteGamepadState::default()
            }),
        );
        let actions = scene.map_input(&mut input.borrow_mut(), false);
        let p2 = actions
            .iter()
            .filter_map(ScorchedAction::decode)
            .find_map(|a| match a {
                ScorchedAction::SeatControls {
                    player: 1,
                    controls,
                } => Some(controls),
                _ => None,
            })
            .expect("seat 2 action emitted");
        assert_eq!(p2.aim, 1.0);
        assert!(p2.fire);

        scene.step(&actions, Duration::from_secs_f32(1.0 / 60.0));
        assert!(scene.state.tank_summary(1).3 >= 1);

        assert!(scene.hand_seat_to_bot(1));
        assert!(!scene.state.config.two_player);
    }
}
