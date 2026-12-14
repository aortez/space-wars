use super::*;
use crate::render::{self, FrameLayout};
use scenario_spacewars::bases::stores::BaseStores;
use scenario_spacewars::surface_sortie::hud::{HudMeter, HudPrompt};

fn readout(player: usize) -> PlayerHud {
    let empty = Store {
        amount: 0.,
        capacity: 100.,
        income_per_second: 0.,
        credited: 0.,
        spent: 0.,
    };
    PlayerHud {
        player,
        side: None,
        spectating_for: None,
        color: if player == 0 {
            RenderColor::RED
        } else {
            RenderColor::GREEN
        },
        mode: if player == 0 { "ON FOOT" } else { "SHIP" },
        health: HudMeter {
            label: if player == 0 { "Pilot" } else { "Hull" },
            fraction: if player == 0 { 0.96 } else { 1.0 },
        },
        resource: Some(HudMeter {
            label: if player == 0 { "Jetpack" } else { "Energy" },
            fraction: if player == 0 { 0.72 } else { 1.0 },
        }),
        rounds_loaded: (player == 1).then_some(2),
        note: if player == 0 {
            "Ship lost"
        } else {
            "OPEN 34 u/s"
        }
        .into(),
        base: Some(format!("P{} base · building 42%", player + 1)),
        base_integrity: Some(81.5),
        stores: Some(BaseStores {
            energy: empty,
            minerals: empty,
            expenses: Default::default(),
        }),
        production: None,
        production_detail: None,
        prompt: (player == 0).then(|| HudPrompt {
            title: "Rebuild blocked".into(),
            detail: "Move to clear ground".into(),
            progress: Some(1.0),
            warning: true,
        }),
    }
}

#[test]
fn the_hud_distinguishes_producing_paused_and_full_stores() {
    let mut stock = Store {
        amount: 8.75,
        capacity: 100.,
        income_per_second: 1.,
        credited: 8.75,
        spent: 0.,
    };
    assert_eq!(store_line("Energy", stock), "Energy 8/100 +1/s");
    stock.income_per_second = 0.;
    assert_eq!(store_line("Energy", stock), "Energy 8/100");
    stock.amount = stock.capacity;
    stock.credited = stock.capacity;
    assert_eq!(store_line("Minerals", stock), "Minerals 100/100 full");
}

#[test]
fn instruments_mirror_beside_the_radars_and_leave_the_center_clear() {
    for viewport in [
        Viewport::new(1024.0, 768.0),
        Viewport::new(800.0, 480.0),
        Viewport::new(480.0, 800.0),
    ] {
        for count in [1, 2] {
            for (player, pane) in viewport.split_horizontally(count).into_iter().enumerate() {
                let layout = player_hud_layout(pane, player);
                for r in [layout.radar, layout.vitals, layout.prompt] {
                    assert!(r.x >= pane.x && r.x + r.width <= pane.x + pane.width);
                    assert!(r.y >= pane.y && r.y + r.height <= pane.y + pane.height);
                }
                assert!(layout.radar.y >= pane.height * 0.75);
                if player == 0 {
                    assert!(layout.radar.x + layout.radar.width < layout.vitals.x);
                } else {
                    assert!(layout.vitals.x + layout.vitals.width < layout.radar.x);
                }
            }
        }
    }
}

#[test]
fn controller_and_outpost_labels_leave_the_middle_clear_on_both_sides() {
    for viewport in [
        Viewport::new(1024., 768.),
        Viewport::new(800., 480.),
        Viewport::new(480., 800.),
    ] {
        let mut players = [readout(0), readout(1)];
        players[0].production = Some("T2 50% · paid 50M 25E".into());
        players[0].production_detail = Some("P1 · armor 100%".into());
        let mut frames = vec![RenderFrame::default(); 4];
        frames.push(compose(&players, None, viewport));
        for (seat, name) in ["Human", "Learned flight bot v1"].into_iter().enumerate() {
            append_controller_identity(&mut frames, viewport, seat, name);
            let pane = viewport.split_horizontally(2)[seat];
            let v = player_hud_layout(pane, seat).vitals;
            let mut rows: Vec<_> = frames[4]
                .layers
                .iter()
                .flat_map(|l| &l.primitives)
                .filter_map(|p| match p {
                    RenderPrimitive::Text(t)
                        if t.color != SHADOW
                            && (pane.x..pane.x + pane.width).contains(&t.position.x)
                            && (pane.height * 0.5..v.y).contains(&-t.position.y) =>
                    {
                        Some(t)
                    }
                    _ => None,
                })
                .collect();
            rows.sort_by(|a, b| a.position.y.total_cmp(&b.position.y));
            assert_eq!(rows.len(), if seat == 0 { 7 } else { 5 });
            assert_eq!(rows[0].text, name);
            assert_eq!(rows[0].position.x, v.x);
            for (i, row) in rows.iter().enumerate() {
                let x = row.position.x;
                assert!(x >= pane.x && x + v.width <= pane.x + pane.width);
                assert!(-row.position.y >= pane.height * 0.625, "{}", row.text);
                for other in &rows[..i] {
                    assert!(
                        (other.position.x - x).abs() >= v.width
                            || row.position.y - other.position.y >= row.size + 2.,
                        "{} and {} overlap",
                        other.text,
                        row.text
                    );
                }
            }
        }
    }
}

#[test]
fn overlay_has_one_shared_clock_no_vitals_panels_and_optional_diagnostics() {
    let viewport = Viewport::new(1024.0, 768.0);
    let overlay = compose(&[readout(0), readout(1)], Some("Time 02:06"), viewport);
    let labels: Vec<_> = overlay
        .layers
        .iter()
        .flat_map(|l| &l.primitives)
        .filter_map(|p| match p {
            RenderPrimitive::Text(t) if t.color != SHADOW => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(labels.iter().filter(|t| t.text == "Time 02:06").count(), 1);
    assert!(!labels.iter().any(|t| t.text.starts_with("AI:")));
    assert_eq!(
        labels.iter().filter(|t| t.text == "Integrity 82%").count(),
        2
    );
    for player in 1..=2 {
        let expected = format!("P{player} base · building 42%");
        assert_eq!(
            labels.iter().filter(|label| label.text == expected).count(),
            1
        );
    }
    assert!(
        labels
            .iter()
            .any(|t| t.text == "Rebuild blocked" && -t.position.y < 100.0)
    );
    assert!(
        labels
            .iter()
            .any(|t| t.text == "P1 · ON FOOT" && -t.position.y > 600.0)
    );
    for p in overlay.layers.iter().flat_map(|l| &l.primitives) {
        if let RenderPrimitive::Polygon(p) = p {
            let width = p.points[1].x - p.points[0].x;
            let height = p.points[0].y - p.points[2].y;
            // Bottom shapes are meter tracks or missile pips, never panels.
            if -p.points[0].y > 200.0 {
                assert!(height <= 6.0 || width <= 1.0);
            }
        }
    }
    let world = RenderFrame::default();
    let mut frames = vec![world.clone(), world.clone(), world.clone(), world, overlay];
    append_bot_diagnostic(&mut frames, 1, "Testing optional diagnostics");
    assert!(frames[4].layers.iter().flat_map(|l| &l.primitives).any(
        |p| matches!(p, RenderPrimitive::Text(t) if t.text == "AI: Testing optional diagnostics")
    ));
    let presentation = render::scene_presentation_from_frames_with_layout(
        &frames,
        viewport,
        FrameLayout::PlayerViewsWithMinimaps,
    );
    assert_eq!(presentation.minimaps.len(), 2);
    assert_eq!(
        render::frame_projections(&frames, viewport, FrameLayout::PlayerViewsWithMinimaps).len(),
        2
    );
    let rows = render::raster_text_overlay(&frames, viewport, FrameLayout::PlayerViewsWithMinimaps);
    let vector_rows: Vec<_> = presentation
        .main_primitives
        .into_iter()
        .filter(|p| p.kind == crate::PrimitiveKind::Text)
        .collect();
    assert_eq!(rows, vector_rows);
}

#[test]
fn hud_visual_fixture_captures_production_ui_at_device_sizes() {
    use crate::{
        MainWindow, client_scenarios::ClientScenario, host::RenderBackend, raster::RasterRenderer,
    };
    use scenario_spacewars::{
        PlayerId,
        surface_sortie::{SurfaceSortieAction, SurfaceSortieScenario},
    };
    use slint::{
        ComponentHandle,
        platform::{
            Platform, PlatformError, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };
    use std::{rc::Rc, time::Duration};
    struct TestPlatform;
    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.show().unwrap();
    window.set_performance_overlay_enabled(true);
    window.set_performance_overlay_text("FPS 60 | UPS 60".into());
    window.set_autostart_running(true);
    let output = std::env::var_os("SPACEWARS_HUD_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }
    let dt = Duration::from_nanos(16_666_667);
    let mut sortie = super::super::SurfaceSortieClientScenario::new(
        SurfaceSortieScenario::init_expedition(0, 2),
    );
    for _ in 0..240 {
        sortie.step(&[], dt);
    }
    sortie.step(
        &[SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)],
        dt,
    );
    for _ in 0..90 {
        sortie.step(
            &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
            dt,
        );
    }
    assert_eq!(sortie.state.player_hud(0).mode, "ON FOOT");
    // Exercise the match host with real contacts and controls, rather than
    // prescribing a claim prompt or ownership for the screenshots.
    let mut state = SurfaceSortieScenario::init_material_combat_flight(42, &[]);
    state.enable_match_rules();
    state.enable_base_construction(scenario_spacewars::surface_sortie::BASE_BUILD_TIME);
    let mut opposition = super::super::SurfaceSortieClientScenario::new(state);
    for _ in 0..240 {
        opposition.step(&[], dt);
    }
    opposition.step(
        &[SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)],
        dt,
    );
    for _ in 0..240 {
        opposition.step(
            &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
            dt,
        );
    }
    let claim = opposition.state.observation(0).planet_claim.unwrap();
    assert_eq!(
        claim.status,
        scenario_spacewars::surface_sortie::PlanetClaimStatus::OpposingSurfaceForces
    );
    assert_eq!(claim.owner, None);
    assert!(claim.base.unwrap().id.is_none());
    assert_eq!(
        opposition.state.player_hud(0).prompt.unwrap().title,
        "Opposing surface forces"
    );
    let mut secured = super::super::SurfaceSortieClientScenario::new(opposition.state.clone());
    for _ in 0..241 {
        secured.step(
            &[SurfaceSortieAction {
                primary_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_2)],
            dt,
        );
    }
    assert_eq!(
        secured.state.observation(0).planet_claim.unwrap().owner,
        Some(PlayerId::PLAYER_1)
    );
    assert!(
        secured
            .state
            .player_hud(0)
            .prompt
            .is_none_or(|p| p.title != "Opposing surface forces")
    );
    assert!(secured.state.base_project(0).unwrap().id.is_some());
    let mut settings = engine_common::Settings::default();
    settings.spacewars.player_1_controller = engine_common::SpacewarsController::RuleBot;
    settings.spacewars.player_2_controller = engine_common::SpacewarsController::PlannerBot;
    let mut flight = (super::super::MATCH_REGISTRATION.create)(
        42,
        &settings,
        Viewport::new(1024.0, 768.0),
        super::super::ScenarioStartMode::Normal,
        &super::super::ScenarioAsset::None,
    )
    .unwrap();
    flight.step(&[], dt);
    let profiles = [
        ("picade", Viewport::new(1024.0, 768.0)),
        ("hyperpixel", Viewport::new(800.0, 480.0)),
        ("portrait", Viewport::new(480.0, 800.0)),
    ];
    let snapshot = |name: &str| {
        let pixels = window.window().take_snapshot().unwrap();
        if let Some(path) = &output {
            let file = std::fs::File::create(path.join(format!("{name}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(pixels.as_bytes())
                .unwrap();
        }
        pixels
    };
    let capture = |name: &str, scenario: &dyn ClientScenario| {
        for (profile, viewport) in profiles {
            window
                .window()
                .set_size(slint::LogicalSize::new(viewport.width, viewport.height));
            window.set_performance_overlay_enabled(matches!(name, "on-foot" | "flight"));
            assert_eq!(
                scenario.render_frames(RenderBackend::Raster, viewport),
                scenario.render_frames(RenderBackend::Vector, viewport)
            );
            for (backend, scale, suffix) in [
                (RenderBackend::Raster, 1.0, "raster-1x"),
                (RenderBackend::Raster, 2.0, "raster-2x"),
            ] {
                let frames = scenario.render_frames(backend, viewport);
                crate::host::present_frames(
                    &window,
                    frames,
                    scenario.frame_layout(),
                    backend,
                    scale,
                    &mut RasterRenderer::new(),
                );
                let pixels = snapshot(&format!("{profile}-{name}-{suffix}"));
                assert_eq!(
                    (pixels.width(), pixels.height()),
                    (viewport.width as u32, viewport.height as u32)
                );
            }
        }
    };
    capture("on-foot", &sortie);
    capture("flight", flight.as_ref());
    capture("opposition-blocked", &opposition);
    capture("opposition-cleared", &secured);
    super::super::mission::base_trip::visit(capture);
    assembly_pictures(capture);
    super::super::mission::tank_trip::visit(engine_common::DirtMode::Round, false, capture);
    for (profile, viewport) in profiles {
        window
            .window()
            .set_size(slint::LogicalSize::new(viewport.width, viewport.height));
        // A prescribed blocked prompt exercises dense/critical UI without
        // waiting for a random match to happen to produce a blocked rebuild.
        let mut frames = sortie.render_frames(RenderBackend::Raster, viewport);
        *frames.last_mut().unwrap() =
            compose(&[readout(0), readout(1)], Some("Time 02:06"), viewport);
        crate::host::present_frames(
            &window,
            frames,
            sortie.frame_layout(),
            RenderBackend::Raster,
            1.0,
            &mut RasterRenderer::new(),
        );
        snapshot(&format!("{profile}-blocked-fixture"));
    }

    // The real instructions used to lose their last three lines. Check
    // the final word reaches the screen, not just the backing property.
    window.set_launcher_scenario("spacewars".into());
    window.set_launcher_scenario_title("Spacewars".into());
    window.set_performance_overlay_enabled(false);
    let help = super::super::MATCH_REGISTRATION.controls_help;
    let (without_last_word, _) = help.rsplit_once(' ').unwrap();
    for (menu, launcher) in [("launcher", true), ("pause", false)] {
        window.set_launcher_visible(launcher);
        window.set_launcher_controls_visible(launcher);
        window.set_ingame_menu_visible(!launcher);
        window.set_ingame_controls_visible(!launcher);
        for (profile, viewport) in profiles {
            window
                .window()
                .set_size(slint::LogicalSize::new(viewport.width, viewport.height));
            window.set_scenario_controls_help(help.into());
            let full = snapshot(&format!("{profile}-{menu}-controls"));
            window.set_scenario_controls_help(without_last_word.into());
            let shortened = window.window().take_snapshot().unwrap();
            assert!(
                full.as_bytes() != shortened.as_bytes(),
                "clipped help on {profile} {menu}"
            );
        }
    }
}

/// A separate two-seat match with the entrance in view even in portrait.
/// Ordinary match production runs without a build action from the pilot.
fn assembly_pictures(mut picture: impl FnMut(&str, &dyn crate::client_scenarios::ClientScenario)) {
    use super::super::mission::base_trip::{keyboard, pause, start, state};
    use crate::{
        client_scenarios::ClientScenario, host::RenderBackend,
        input::GameKey::P1Reverse as Transfer,
    };
    use engine_common::{DirtMode, Settings};
    use scenario_spacewars::{
        surface_sortie::{LandingPhase, PilotLocation, TankProduction, TankRecipe},
        tanks::TankPhase,
    };
    let mut settings = Settings::default();
    settings.material_combat.loose_dirt = true;
    settings.material_combat.dirt_mode = DirtMode::Round;
    let client = &mut *start(36, &settings);
    let mut hold = keyboard();
    let initial = state(client).tank_production(0).unwrap();
    assert!(matches!(initial, TankProduction::Waiting { .. }));
    let pilot = state(client).observation(0).spaceling;
    let mut exited = false;
    let mut saving = false;
    for _ in 0..6000 {
        let exit = !exited && state(client).observation(0).landing.phase == LandingPhase::Landed;
        exited |= exit;
        hold(client, 1, if exit { &[Transfer] } else { &[] });
        let production = state(client).tank_production(0).unwrap();
        if !saving
            && state(client)
                .base_project(0)
                .unwrap()
                .stores
                .is_some_and(|s| s.minerals.amount >= 42.)
        {
            let hud = state(client).player_hud(0);
            assert_eq!(hud.production.as_deref(), Some("Tank · 8 minerals short"));
            assert_eq!(hud.production_detail.as_deref(), Some("Cost 50M 25E · 20s"));
            picture("tank-saving", client);
            saving = true;
        }
        if production.occupant().is_some() {
            break;
        }
    }
    assert!(saving);
    let job = state(client)
        .tank_production(0)
        .unwrap()
        .occupant()
        .unwrap();
    assert_eq!(job.recipe, TankRecipe::default());
    let id = job.id;
    let mut capture = |name, client: &dyn ClientScenario| {
        let portrait = Viewport::new(480., 800.);
        let camera = client.render_frames(RenderBackend::Raster, portrait)[0].camera;
        let chassis = state(client).tank_snapshot(id).unwrap().assembly.chassis;
        let hud = state(client).player_hud(0);
        assert_eq!(hud.production_detail.as_deref(), Some("P1 · armor 100%"));
        let paid = hud.stores.unwrap().expenses;
        assert_eq!((paid.tank_minerals, paid.tank_energy), (50., 25.));
        assert_eq!(state(client).observation(0).spaceling, pilot);
        // Leave 3.5 m either side for the wheels and the completed barrel.
        let edge = camera.visible_width(0.5 * portrait.width / portrait.height) * 0.5;
        assert!((chassis.position.x - camera.center.x).abs() + 3.5 < edge);
        picture(name, client);
    };
    hold(client, 12, &[]);
    capture("tank-frame", client);
    let mut halfway = false;
    for _ in 0..1800 {
        hold(client, 1, &[]);
        match state(client).tank_snapshot(id).unwrap().phase {
            TankPhase::Assembling(build) if !halfway && build.progress() >= 0.5 => {
                halfway = true;
                pause(client);
                capture("tank-half", client);
            }
            TankPhase::Operational { .. } => {
                assert!(halfway);
                assert_eq!(
                    state(client).tank_production(0),
                    Some(TankProduction::Assigned {
                        job,
                        owner: job.payer
                    })
                );
                assert!(
                    state(client)
                        .player_hud(0)
                        .production
                        .unwrap()
                        .ends_with("guarding")
                );
                capture("tank-active", client);
                // The same hatch is now usable. A change of driver leaves
                // the tank assigned to its outpost and the receipt intact.
                hold(client, 1, &[Transfer]);
                for _ in 0..120 {
                    if state(client).location(0) == PilotLocation::InTank(id) {
                        break;
                    }
                    hold(client, 1, &[]);
                }
                assert_eq!(state(client).location(0), PilotLocation::InTank(id));
                assert_eq!(
                    state(client).tank_production(0),
                    Some(TankProduction::Assigned {
                        job,
                        owner: job.payer
                    })
                );
                assert!(
                    state(client)
                        .player_hud(0)
                        .production
                        .unwrap()
                        .ends_with("piloted")
                );
                capture("tank-boarded", client);
                let fresh = start(36, &settings);
                assert_eq!(state(&*fresh).tank_production(0), Some(initial));
                assert!(state(&*fresh).tank_snapshot(id).is_none());
                assert!(state(&*fresh).base_project(0).unwrap().stores.is_none());
                return;
            }
            _ => {}
        }
    }
    panic!(
        "assembly did not finish: {:?}",
        state(client).tank_snapshot(id).unwrap().phase
    );
}
