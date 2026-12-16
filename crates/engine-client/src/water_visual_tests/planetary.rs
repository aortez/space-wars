//! Headless visual & primitive-budget verification for Spacewars planetary
//! polar oceans, crater infill, multi-gravity moon-to-planet droplets, and
//! radial buoyancy hulls (#1044).

use super::{is_water, raster, svg, write_png};
use crate::render::Viewport;
use scenario_spacewars::planetary_water::PlanetaryWaterFixture;

#[test]
fn planetary_water_fixture_renders_orbital_transfer_crater_infill_and_buoyancy() {
    let output =
        std::env::var_os("SPACEWARS_PLANETARY_WATER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let mut fixture = PlanetaryWaterFixture::new();
    fixture.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 5);
    fixture.trigger_moon_splash();

    let viewport = Viewport::new(800.0, 480.0);
    let mut saw_midflight_droplets = false;

    for tick in 1..=360 {
        fixture.step(1.0 / 60.0);
        if tick == 45 {
            assert!(
                !fixture.water.droplets().is_empty(),
                "expected mid-flight multi-gravity droplets at tick 45"
            );
            saw_midflight_droplets = true;
        }
        if ![45, 180, 360].contains(&tick) {
            continue;
        }
        for (label, camera) in [
            ("orbital", PlanetaryWaterFixture::orbital_camera()),
            ("closeup", PlanetaryWaterFixture::crater_closeup_camera()),
        ] {
            let frame = fixture.frame(camera, viewport.height);
            let primitives = crate::raster::primitive_count(std::slice::from_ref(&frame));
            assert!(
                primitives < 800,
                "{label} tick {tick} exceeded primitive budget: {primitives}"
            );
            let export = svg(&frame, viewport);
            assert!(
                !export.contains("NaN") && !export.contains("inf"),
                "{label} tick {tick} produced non-finite SVG coordinates"
            );
            let pixels = raster(&frame, viewport);
            let water_pixels = pixels.as_slice().iter().filter(|p| is_water(**p)).count();
            assert!(
                water_pixels > 500,
                "{label} tick {tick} rendered too few water pixels: {water_pixels}"
            );
            if let Some(dir) = &output {
                let stem = format!("planetary-{label}-tick-{tick:03}");
                write_png(&dir.join(format!("{stem}.png")), &pixels);
                std::fs::write(dir.join(format!("{stem}.svg")), export).unwrap();
            }
        }
    }

    assert!(saw_midflight_droplets);
    assert!(
        (fixture.water.total_volume() - fixture.initial_volume).abs() < 1e-6,
        "planetary fixture volume drifted: {} vs {}",
        fixture.water.total_volume(),
        fixture.initial_volume
    );
    assert!(fixture.water.ledger().inter_body_transfers > 0);
}
