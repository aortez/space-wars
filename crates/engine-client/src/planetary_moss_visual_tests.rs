//! Three simultaneous close-ups and an optional orbital view of the same step.
use crate::{
    render::Viewport,
    thruster_visual_tests::{raster, write_png},
};
use engine_common::{
    Camera2, RenderCircle, RenderColor, RenderPoint, RenderPrimitive, Scenario, Stroke,
};
use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
use std::time::Duration;

#[test]
fn rotating_moss_and_grass_share_the_planet_and_sun() {
    let directory = |key| {
        std::env::var_os(key).map(|path| {
            std::fs::create_dir_all(&path).unwrap();
            std::path::PathBuf::from(path)
        })
    };
    let output = directory("SPACEWARS_MOSS_ARTIFACTS");
    let frames = directory("SPACEWARS_MOSS_FRAMES");
    let mut state = SurfaceSortieScenario::init_moss_fixture(7, None).unwrap();
    let viewport = Viewport::new(768., 432.);
    for tick in 0..=126 * 60 {
        if tick != 0 {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let checkpoint = matches!(tick, 0 | 1200 | 3600 | 7560);
        if !checkpoint && (frames.is_none() || tick % 20 != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let moss = bed.moss.as_ref().unwrap();
        let index = tick / 20;
        let tissue = |id| bed.tissues.iter().find(|t| t.id == id).unwrap().pose;
        let point = |p: engine_core::Vec2| RenderPoint::new(p.x, p.y);
        let frame =
            |camera| SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, None);
        assert_eq!(moss.patches.len(), 3);
        for (name, patch) in ["soil", "ore", "rock"].into_iter().zip(&moss.patches) {
            let a = tissue(patch.tissues[0]);
            let b = tissue(patch.tissues[1]);
            let (p, span) = if name == "soil" {
                (bed.position + bed.up * 0.6, 5.8)
            } else {
                ((a.position + b.position) * 0.5 - a.up * 0.25, 4.2)
            };
            let mut camera = Camera2::new(point(p), span);
            camera.rotation = Camera2::rotation_for_up(a.up.x, a.up.y);
            let image = raster(&frame(camera), viewport);
            if checkpoint {
                // Distinguish moss from grass blades, gold links and terrain
                // under both the daytime green and the shaded teal palette.
                let pixels = |bright| {
                    image
                        .as_slice()
                        .iter()
                        .filter(|p| p.r < 55 && p.g > 90 && p.b > 80 && (p.g > 140) == bright)
                        .count()
                };
                assert!(pixels(true) + pixels(false) > 400, "{name} at {tick}");
                if name == "soil" {
                    assert!(pixels(tick != 3600) > 400);
                }
                if let Some(dir) = &output {
                    write_png(&dir.join(format!("moss-{name}-{}.png", tick / 60)), &image);
                }
            }
            if let Some(dir) = &frames {
                write_png(&dir.join(format!("{name}-{index:03}.png")), &image);
            }
        }
        if let Some(dir) = &frames {
            let sun = state.solar_hazard().unwrap().position;
            let mut orbit = frame(Camera2::new(point(sun), 600.));
            let mut ring = |layer, center, radius, color| {
                orbit.push_primitive(
                    layer,
                    RenderPrimitive::Circle(RenderCircle {
                        center: point(center),
                        radius,
                        fill: None,
                        stroke: Some(Stroke::new(color, 2.)),
                    }),
                )
            };
            ring(
                -25,
                sun,
                state.planets()[0].orbit_radius,
                RenderColor::rgb(0.12, 0.2, 0.26),
            );
            for (patch, color) in moss.patches.iter().zip([
                RenderColor::rgb(0.54, 0.97, 0.71),
                RenderColor::rgb(1., 0.81, 0.34),
                RenderColor::rgb(0.47, 0.8, 1.),
            ]) {
                ring(15, tissue(patch.tissues[0]).position, 10., color);
            }
            write_png(
                &dir.join(format!("orbit-{index:03}.png")),
                &raster(&orbit, viewport),
            );
            println!(
                "moss-frame {index} {} {}",
                moss.surfaces.len(),
                bed.tissues
                    .iter()
                    .filter(|t| t.role == engine_core::plants::Role::Shoot)
                    .count()
            );
        }
        assert_eq!(bed, state.grass_observation().unwrap());
    }
}

#[test]
fn a_tank_flattens_exposed_moss_and_grass_on_the_rotating_bed() {
    use engine_core::plants::Role;
    use scenario_spacewars::tanks::TankCommand;

    let frames = std::env::var_os("SPACEWARS_MOSS_DAMAGE_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_moss_fixture(1, None).unwrap();
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..1800 {
        SurfaceSortieScenario::step(&mut state, &[], dt);
    }
    let tank = state.place_grass_tank(-5.).unwrap();
    let mut index = 0;
    for tick in 0..=900 {
        if tick > 0 {
            let driving = (61..=260).contains(&tick);
            assert!(state.command_grass_tank(
                tank,
                TankCommand {
                    drive: if driving { 1. } else { 0. },
                    brake: !driving,
                    ..Default::default()
                }
            ));
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        let checkpoint = matches!(tick, 60 | 300 | 900);
        if !checkpoint && (frames.is_none() || tick % (if tick <= 300 { 2 } else { 6 }) != 0) {
            continue;
        }
        let bed = state.grass_observation().unwrap();
        let center = bed.position + bed.up * 1.15;
        let mut camera = Camera2::new(RenderPoint::new(center.x, center.y), 9.8);
        camera.rotation = Camera2::rotation_for_up(bed.up.x, bed.up.y);
        let frame = SurfaceSortieScenario::player_frame_with_camera(&state, 0, camera, None);
        let image = raster(&frame, Viewport::new(960., 540.));
        if checkpoint {
            let dead = |role| bed.tissues.iter().any(|t| t.role == role && t.health == 0);
            assert_eq!(dead(Role::Moss), tick == 300);
            assert_eq!(dead(Role::Shoot), tick == 300);
            assert_eq!(bed, state.grass_observation().unwrap());
        }
        if let Some(dir) = &frames {
            write_png(&dir.join(format!("tank-{index:03}.png")), &image);
            println!(
                "tank {index} {tick} {} {}",
                bed.damage.failures, bed.retired
            );
            index += 1;
        }
    }
}
