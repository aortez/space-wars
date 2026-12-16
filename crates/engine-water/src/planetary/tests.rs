use std::f64::consts::{FRAC_PI_2, PI, TAU};

use engine_core::Vec2;

use super::*;

fn spacewars_planet(center: Vec2, radius: f64, columns: usize) -> PlanetWaterSpec {
    PlanetWaterSpec::uniform_circle(
        PlanetPose {
            center,
            velocity: Vec2::ZERO,
            angle: 0.0,
            omega: 0.0,
        },
        radius,
        columns,
        18.0,
    )
}

#[test]
fn annular_volume_and_surface_radius_round_trip_exactly() {
    let dtheta = TAU / 128.0;
    for &(r_bed, r_surf) in &[(15.0, 15.5), (60.0, 64.0), (120.0, 132.5)] {
        let v = annular_volume(r_bed, r_surf, dtheta);
        assert!(v > 0.0);
        let recovered = surface_radius(r_bed, v, dtheta);
        assert!(
            (recovered - r_surf).abs() < 1e-12,
            "{recovered} != {r_surf}"
        );
    }
    assert_eq!(annular_volume(60.0, 60.0, dtheta), 0.0);
    assert_eq!(annular_volume(60.0, 55.0, dtheta), 0.0);
    assert_eq!(surface_radius(60.0, 0.0, dtheta), 60.0);
}

#[test]
fn concentric_ocean_stays_at_exact_hydrostatic_equilibrium() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 128)],
    )
    .unwrap();
    let added = world.fill_to_surface_radius(0, 64.0).unwrap();
    let expected = PI * (64.0_f64.powi(2) - 60.0_f64.powi(2));
    assert!((added - expected).abs() < 1e-8);

    for _ in 0..180 {
        world.step(1.0 / 60.0);
    }

    let planet = &world.planets()[0];
    assert!((world.total_volume() - added).abs() < 1e-9);
    for col in 0..planet.columns() {
        assert!(
            (planet.surface_radius_at(col) - 64.0).abs() < 1e-10,
            "col {col} drifted to {}",
            planet.surface_radius_at(col)
        );
        assert!(planet.face_velocities()[col].abs() < 1e-10);
    }
}

#[test]
fn periodic_wrap_symmetry_across_zero_seam() {
    let mut at_seam = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 96)],
    )
    .unwrap();
    let mut opposite = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 96)],
    )
    .unwrap();

    at_seam.fill_to_surface_radius(0, 63.0).unwrap();
    opposite.fill_to_surface_radius(0, 63.0).unwrap();
    at_seam.add_column_volume(0, 0, 18.0).unwrap();
    opposite.add_column_volume(0, 48, 18.0).unwrap();

    for _ in 0..120 {
        at_seam.step(1.0 / 60.0);
        opposite.step(1.0 / 60.0);
    }

    let a = &at_seam.planets()[0];
    let b = &opposite.planets()[0];
    for col in 0..96 {
        let shifted = (col + 48) % 96;
        assert!(
            (a.volumes()[col] - b.volumes()[shifted]).abs() < 1e-9,
            "seam asymmetry at col {col}: {} vs {}",
            a.volumes()[col],
            b.volumes()[shifted]
        );
    }
}

#[test]
fn dry_ridge_isolates_separate_planetary_lakes() {
    let n = 64;
    let mut bed = vec![60.0; n];
    // Raise two dry continents on opposite sides of the planet.
    for col in (0..8).chain(32..40) {
        bed[col] = 66.0;
    }
    let spec = PlanetWaterSpec {
        pose: PlanetPose::default(),
        bed_radius: bed,
        reference_radius: 60.0,
        surface_gravity: 18.0,
        min_bed_radius: 6.0,
    };
    let mut world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec]).unwrap();

    // Fill only the northern basin (columns 8..32, centered at 5π/8) below the
    // 66 m continent ridge, with a sloped initial surface so water must level.
    let north_center = 20.0 * TAU / n as f64;
    let north_added = world
        .fill_arc_to_surface_radius(0, north_center - 0.3, 0.75, 64.0)
        .unwrap();
    assert!(north_added > 0.0);

    // 141 m wide basin at damping = 0.45 /s: 90 s allows the dam-break wave to
    // cross the dry seabed, reflect off the continent wall, and level flat.
    for _ in 0..5400 {
        world.step(1.0 / 60.0);
    }

    let planet = &world.planets()[0];
    assert!((world.total_volume() - north_added).abs() < 1e-9);
    // Southern basin (columns 40..64) must remain completely dry.
    for col in 40..64 {
        assert_eq!(
            planet.volumes()[col],
            0.0,
            "leaked into dry basin col {col}"
        );
    }
    // Northern basin should level to a uniform surface radius.
    let wet_surfaces: Vec<f64> = (8..32).map(|c| planet.surface_radius_at(c)).collect();
    let min_s = wet_surfaces.iter().copied().fold(f64::INFINITY, f64::min);
    let max_s = wet_surfaces.iter().copied().fold(0.0, f64::max);
    assert!(
        max_s - min_s < 0.08,
        "northern lake did not level: {min_s}..{max_s}"
    );
}

#[test]
fn crater_blast_draws_surrounding_ocean_in_and_conserves_exact_volume() {
    let n = 128;
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, n)],
    )
    .unwrap();
    let initial_vol = world.fill_to_surface_radius(0, 64.0).unwrap();

    // Blast a 10-meter-deep crater across a 16-column arc centered at θ = π/2.
    let mut new_bed = vec![60.0; n];
    for (col, slot) in new_bed.iter_mut().enumerate().take(40).skip(24) {
        let t = (col as f64 - 31.5) / 8.0;
        let depth = (1.0 - t * t).max(0.0) * 10.0;
        *slot = 60.0 - depth;
    }
    world.update_bed_radii(0, &new_bed).unwrap();
    assert!((world.total_volume() - initial_vol).abs() < 1e-9);

    // Step 65 seconds across the 377 m circumference so the crater-infill wave
    // settles globally to the analytical equilibrium radius.
    for _ in 0..3900 {
        world.step(1.0 / 60.0);
    }

    assert!(
        (world.total_volume() - initial_vol).abs() < 1e-8,
        "volume drift after crater infill: {} vs {}",
        world.total_volume(),
        initial_vol
    );

    // Analytical equilibrium radius R_eq satisfies sum(0.5*(R_eq² - r_bed[i]²)*dtheta) == V.
    let dtheta = TAU / n as f64;
    let sum_bed_sq: f64 = new_bed.iter().map(|r| r * r).sum();
    let r_eq = ((sum_bed_sq + 2.0 * initial_vol / dtheta) / n as f64).sqrt();
    assert!(r_eq < 64.0 && r_eq > 61.0);

    let planet = &world.planets()[0];
    // Crater columns must have gained substantial depth (> 10 m at crater center).
    assert!(
        planet.depth_at(32) > 10.0,
        "crater center did not fill: depth={}",
        planet.depth_at(32)
    );
    for col in 0..n {
        let s = planet.surface_radius_at(col);
        assert!(
            (s - r_eq).abs() < 0.25,
            "col {col} surface {s:.3} far from equilibrium {r_eq:.3}"
        );
    }
}

#[test]
fn scale_selective_settling_damps_nyquist_ripple_cleanly() {
    let n = 128;
    let mut base = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            lateral_viscosity: 0.0,
            surface_tension: 0.0,
            damping: 0.0,
            ..PlanetaryWaterConfig::default()
        },
        vec![spacewars_planet(Vec2::ZERO, 60.0, n)],
    )
    .unwrap();
    let mut settled = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            damping: 0.0,
            ..PlanetaryWaterConfig::default()
        },
        vec![spacewars_planet(Vec2::ZERO, 60.0, n)],
    )
    .unwrap();

    for w in [&mut base, &mut settled] {
        w.fill_to_surface_radius(0, 63.0).unwrap();
        for col in 0..n {
            if col % 2 == 0 {
                w.add_column_volume(0, col, 2.5).unwrap();
            }
        }
    }

    for _ in 0..360 {
        base.step(1.0 / 60.0);
        settled.step(1.0 / 60.0);
    }

    // Measure peak surface roughness + kinetic energy over one full wave cycle
    // (60 ticks) so phase zero-crossings do not skew the comparison.
    let mut peak_base = 0.0_f64;
    let mut peak_settled = 0.0_f64;
    let roughness = |w: &PlanetaryWaterWorld| -> f64 {
        let p = &w.planets()[0];
        (0..n)
            .map(|c| (p.surface_radius_at(c) - p.surface_radius_at((c + 1) % n)).abs())
            .sum::<f64>()
            / n as f64
    };
    for _ in 0..60 {
        base.step(1.0 / 60.0);
        settled.step(1.0 / 60.0);
        peak_base = peak_base.max(roughness(&base));
        peak_settled = peak_settled.max(roughness(&settled));
    }
    assert!(
        peak_settled < peak_base * 0.25,
        "expected settling to damp Nyquist ripple: settled={peak_settled} base={peak_base}"
    );
}

#[test]
fn crust_breach_releases_unsupported_water_as_droplets_without_losing_volume() {
    let n = 64;
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 50.0, n)],
    )
    .unwrap();
    let initial = world.fill_to_surface_radius(0, 53.0).unwrap();

    let mut breached = vec![50.0; n];
    breached[10] = 0.0;
    breached[11] = 0.0;
    world.update_bed_radii(0, &breached).unwrap();

    assert_eq!(world.droplets().len(), 2);
    assert!(world.ledger().breach_released > 0.0);
    assert!((world.total_volume() - initial).abs() < 1e-9);
    assert_eq!(world.planets()[0].volumes()[10], 0.0);
    assert_eq!(world.planets()[0].volumes()[11], 0.0);
}

#[test]
fn multi_gravity_splash_transfers_from_moon_to_planet_with_exact_conservation() {
    let planet_spec = spacewars_planet(Vec2::new(0.0, 0.0), 60.0, 128);
    let moon_spec = PlanetWaterSpec::uniform_circle(
        PlanetPose {
            center: Vec2::new(175.0, 0.0),
            velocity: Vec2::ZERO,
            angle: 0.0,
            omega: 0.0,
        },
        20.0,
        64,
        6.0,
    );
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![planet_spec, moon_spec],
    )
    .unwrap();

    let planet_initial = world.fill_to_surface_radius(0, 62.5).unwrap();
    let moon_initial = world.fill_to_surface_radius(1, 22.0).unwrap();
    let total_initial = planet_initial + moon_initial;

    // Kick a strong splash from the planet-facing side (local angle = π) of the moon
    // fast enough to escape the moon's shallow gravity well and fall onto the planet.
    let ejected = world
        .kick_splash(
            1,
            SplashImpulse {
                local_angle: PI,
                half_arc: 0.45,
                eject_fraction: 0.65,
                radial_speed: 22.0,
                tangential_spread: 2.0,
                max_drops: 10,
            },
        )
        .unwrap();
    assert!(ejected > 1.0);
    assert!(!world.droplets().is_empty());

    for _ in 0..480 {
        world.step(1.0 / 60.0);
    }

    assert!(
        (world.total_volume() - total_initial).abs() < 1e-7,
        "global volume drift across two bodies: {} vs {}",
        world.total_volume(),
        total_initial
    );
    assert!(
        world.ledger().inter_body_transfers > 0,
        "expected moon droplets to land on main planet; ledger={:?}",
        world.ledger()
    );
    assert!(
        world.planets()[0].total_volume() > planet_initial + 0.5,
        "main planet volume did not grow after moon splash transfer"
    );
}

#[test]
fn rotating_planet_keeps_calm_ocean_and_imparts_tangent_velocity_to_splashes() {
    let omega = 0.25_f64; // sub-critical spin: omega^2 * 63 = 3.94 < 18 m/s^2
    let mut pose = PlanetPose {
        center: Vec2::new(10.0, -5.0),
        velocity: Vec2::new(4.0, 0.0),
        angle: 0.0,
        omega,
    };
    let spec = PlanetWaterSpec::uniform_circle(pose, 60.0, 96, 18.0);
    let mut world = PlanetaryWaterWorld::new(PlanetaryWaterConfig::default(), vec![spec]).unwrap();
    let initial = world.fill_to_surface_radius(0, 63.0).unwrap();

    let dt = 1.0 / 60.0;
    for _ in 0..60 {
        pose.center += pose.velocity * dt as f32;
        pose.angle += pose.omega * dt;
        world.set_planet_pose(0, pose).unwrap();
        world.step(dt);
    }

    assert!((world.total_volume() - initial).abs() < 1e-9);
    assert_eq!(world.droplets().len(), 0);

    // Kick one droplet at local angle 0; verify it inherits planet translation + rotation.
    world
        .kick_splash(
            0,
            SplashImpulse {
                local_angle: 0.0,
                half_arc: 0.12,
                eject_fraction: 0.5,
                radial_speed: 10.0,
                tangential_spread: 0.0,
                max_drops: 1,
            },
        )
        .unwrap();
    let drop = world.droplets()[0];
    let expected_tang = pose.surface_velocity(63.35, 0.0);
    let radial = pose.radial_dir(0.0);
    let rel = drop.velocity - expected_tang;
    assert!(
        rel.dot(radial) > 9.0,
        "expected radial eject speed ~10 m/s in rotating frame, got {:?}",
        rel
    );
}

#[test]
fn radial_buoyancy_floats_light_hull_and_sinks_heavy_hull_in_every_quadrant() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 128)],
    )
    .unwrap();
    world.fill_to_surface_radius(0, 72.0).unwrap();

    let radius = 2.0_f32;
    let area = PI * f64::from(radius).powi(2);

    // Light hull (density 0.45 t/m² < 1.0) vs heavy hull (density 2.2 t/m² > 1.0)
    // tested across all four cardinal directions around the planet.
    for angle in [0.0_f64, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
        let r_dir = Vec2::new(angle.cos() as f32, angle.sin() as f32);
        let mut light_pos = r_dir * 71.0;
        let mut light_vel = Vec2::ZERO;
        let mut heavy_pos = r_dir * 71.0;
        let mut heavy_vel = Vec2::ZERO;
        let light_mass = (0.45 * area) as f32;
        let heavy_mass = (2.2 * area) as f32;
        let dt = 1.0 / 60.0_f32;

        for _ in 0..360 {
            // Integrate light hull.
            let imm = world.immersion(PlanetaryBodyQuery {
                center: light_pos,
                radius,
                velocity: light_vel,
                angular_velocity: 0.0,
            });
            let g_pull = -light_pos.normalized() * (18.0 * light_mass);
            let accel = (g_pull + imm.buoyancy_force + imm.drag_force) / light_mass;
            light_vel += accel * dt;
            light_pos += light_vel * dt;
            if light_pos.length() < 60.0 + radius {
                light_pos = light_pos.normalized() * (60.0 + radius);
                light_vel = Vec2::ZERO;
            }

            // Integrate heavy hull.
            let imm = world.immersion(PlanetaryBodyQuery {
                center: heavy_pos,
                radius,
                velocity: heavy_vel,
                angular_velocity: 0.0,
            });
            let g_pull = -heavy_pos.normalized() * (18.0 * heavy_mass);
            let accel = (g_pull + imm.buoyancy_force + imm.drag_force) / heavy_mass;
            heavy_vel += accel * dt;
            heavy_pos += heavy_vel * dt;
            if heavy_pos.length() < 60.0 + radius {
                heavy_pos = heavy_pos.normalized() * (60.0 + radius);
                heavy_vel = Vec2::ZERO;
            }
        }

        let light_r = light_pos.length();
        let heavy_r = heavy_pos.length();
        assert!(
            (70.5..=73.5).contains(&light_r),
            "light hull failed to float at waterline (angle={angle:.2}): r={light_r}"
        );
        assert!(
            heavy_r <= 62.2,
            "heavy hull failed to sink to seabed (angle={angle:.2}): r={heavy_r}"
        );
    }
}

#[test]
fn render_arcs_split_full_rings_respect_lod_and_droplet_area_is_exact() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 256)],
    )
    .unwrap();
    world.fill_to_surface_radius(0, 64.0).unwrap();
    world
        .kick_splash(
            0,
            SplashImpulse {
                local_angle: 0.5,
                half_arc: 0.25,
                eject_fraction: 0.4,
                radial_speed: 12.0,
                tangential_spread: 3.0,
                max_drops: 6,
            },
        )
        .unwrap();

    // Close-up landing view (stride = 1) vs zoomed-out orbital view (stride > 1).
    let closeup = world.render_arcs(120.0, 720.0);
    let orbital = world.render_arcs(1800.0, 480.0);
    assert_eq!(
        closeup.len(),
        2,
        "full ocean must split into two clean half-rings"
    );
    assert_eq!(orbital.len(), 2);
    let closeup_verts: usize = closeup.iter().map(|a| a.polygon.len()).sum();
    let orbital_verts: usize = orbital.iter().map(|a| a.polygon.len()).sum();
    assert!(
        orbital_verts < closeup_verts / 2,
        "orbital LOD should decimate vertices: orbital={orbital_verts} closeup={closeup_verts}"
    );
    for arc in closeup.iter().chain(orbital.iter()) {
        assert!(arc.polygon.len() >= 6);
        assert!(
            arc.polygon
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        );
        assert!(arc.rim.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    }

    // Compact droplet shapes must preserve exact liquid volume.
    let shapes = world.droplet_shapes();
    assert_eq!(shapes.len(), world.droplets().len());
    for shape in shapes {
        let outline = shape.outline();
        let area = polygon_area(&outline);
        assert!(
            (area - shape.volume).abs() / shape.volume.max(1e-9) < 1e-4,
            "droplet outline area {area} != volume {}",
            shape.volume
        );
    }
}

fn polygon_area(pts: &[Vec2]) -> f64 {
    let mut sum = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y);
    }
    0.5 * sum.abs()
}
