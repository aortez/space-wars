//! The client camera has no roll. Rotate the finished draw list around the
//! camera center to check the same bed from the opposite side of the screen.
use crate::{
    render::Viewport,
    thruster_visual_tests::{raster, write_png},
};
use engine_common::{Camera2, RenderFrame, RenderPoint, RenderPrimitive, Scenario};
use scenario_spacewars::surface_sortie::{SurfaceSortieScenario, SurfaceSortieState};
use std::time::Duration;

fn half_turn(frame: &mut RenderFrame) {
    let center = frame.camera.center;
    let turn = |p: &mut RenderPoint| {
        p.x = 2. * center.x - p.x;
        p.y = 2. * center.y - p.y;
    };
    frame.geometry_hints.clear();
    for primitive in frame.layers.iter_mut().flat_map(|l| &mut l.primitives) {
        match primitive {
            RenderPrimitive::Circle(c) => turn(&mut c.center),
            RenderPrimitive::Line(l) => {
                turn(&mut l.start);
                turn(&mut l.end);
            }
            RenderPrimitive::Polygon(p) => p.points.iter_mut().for_each(turn),
            RenderPrimitive::Text(t) => turn(&mut t.position),
        }
    }
}

fn close_up(state: &SurfaceSortieState) -> RenderFrame {
    let p = state.grass_observation().unwrap().position;
    let camera = Camera2::new(RenderPoint::new(p.x, p.y), 5.4);
    SurfaceSortieScenario::player_frame_with_camera(state, 0, camera, None)
}

#[test]
fn planetary_grass_tracks_the_rotating_bed_and_loses_excavated_shoots() {
    let output = std::env::var_os("SPACEWARS_GRASS_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut state = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
    let frames = std::env::var_os("SPACEWARS_GRASS_FRAMES").map(std::path::PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut green = vec![];
    for (name, tick) in [
        ("seed", 0),
        ("sprout", 60),
        ("spread", 600),
        ("grown", 1200),
        ("cut", 1201),
    ] {
        if name == "cut" {
            state.cut_grass_bed().unwrap();
        }
        while state.tick() < tick {
            if let Some(dir) = &frames
                && state.tick().is_multiple_of(6)
            {
                let mut frame = close_up(&state);
                half_turn(&mut frame);
                write_png(
                    &dir.join(format!("{:03}.png", state.tick() / 6)),
                    &raster(&frame, Viewport::new(960., 540.)),
                );
            }
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let bed = state.grass_observation().unwrap();
        let mut frame = close_up(&state);
        let count = |frame: &RenderFrame| {
            let image = raster(frame, Viewport::new(960., 540.));
            let blades = image
                .as_slice()
                .iter()
                .filter(|p| p.g > 135 && p.g > p.r && p.b < 100)
                .count();
            (image, blades)
        };
        let (_, normal) = count(&frame);
        half_turn(&mut frame);
        let (image, rotated) = count(&frame);
        assert!(
            normal.abs_diff(rotated) < 150,
            "{name}: {normal} vs {rotated}"
        );
        assert_eq!(bed, state.grass_observation().unwrap());
        green.push(rotated);
        if let Some(dir) = &output {
            write_png(&dir.join(format!("{name}.png")), &image);
        }
    }
    assert_eq!(green[0], 0);
    assert!(green[..4].windows(2).all(|p| p[0] < p[1]), "{green:?}");
    assert!(green[4] > 0 && green[4] < green[3], "{green:?}");
}
