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
        let r_dir = Vec2::new(libm::cos(angle) as f32, libm::sin(angle) as f32);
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

fn analytic_circle_overlap_fraction(dist: f64, hull_r: f64, surf_r: f64) -> f64 {
    if dist + hull_r <= surf_r {
        1.0
    } else if dist >= hull_r + surf_r {
        0.0
    } else {
        let x = ((dist * dist + hull_r * hull_r - surf_r * surf_r) / (2.0 * dist * hull_r))
            .clamp(-1.0, 1.0);
        let y = ((dist * dist + surf_r * surf_r - hull_r * hull_r) / (2.0 * dist * surf_r))
            .clamp(-1.0, 1.0);
        let lens = hull_r * hull_r * libm::acos(x) + surf_r * surf_r * libm::acos(y)
            - 0.5
                * ((-dist + hull_r + surf_r)
                    * (dist + hull_r - surf_r)
                    * (dist - hull_r + surf_r)
                    * (dist + hull_r + surf_r))
                    .max(0.0)
                    .sqrt();
        (lens / (PI * hull_r * hull_r)).clamp(0.0, 1.0)
    }
}

#[test]
fn rejects_zero_droplet_capacity_and_preserves_sub_epsilon_secondary_splash() {
    let bad = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            max_droplets: 0,
            ..PlanetaryWaterConfig::default()
        },
        vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
    );
    assert_eq!(bad.unwrap_err(), PlanetaryWaterError::InvalidConfig);

    // Tiny fast droplet whose secondary splash children would fall below
    // DROPLET_EPSILON must deposit its full volume into the ocean with zero loss.
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
    )
    .unwrap();
    let ocean = world.fill_to_surface_radius(0, 62.0).unwrap();
    let tiny = 1e-11_f64;
    world
        .spawn_droplet(Vec2::new(62.2, 0.0), Vec2::new(-30.0, 0.0), tiny, None)
        .unwrap();
    let expected = ocean + tiny;
    for _ in 0..10 {
        world.step(1.0 / 60.0);
    }
    assert_eq!(world.ledger().droplets_landed, 1);
    assert!(
        (world.total_volume() - expected).abs() < 1e-13,
        "sub-epsilon secondary splash lost volume: {} vs {expected}",
        world.total_volume()
    );
}

#[test]
fn capacity_saturation_never_causes_impossible_interplanetary_transfers() {
    let make_world = |cap: usize| {
        let p0 = PlanetWaterSpec::uniform_circle(
            PlanetPose {
                center: Vec2::new(0.0, 0.0),
                velocity: Vec2::ZERO,
                angle: 0.0,
                omega: 0.45,
            },
            100.0,
            1024,
            18.0,
        );
        let p1 = PlanetWaterSpec::uniform_circle(
            PlanetPose {
                center: Vec2::new(500.0, 0.0),
                velocity: Vec2::ZERO,
                angle: 0.0,
                omega: 0.45,
            },
            100.0,
            1024,
            18.0,
        );
        let mut world = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig {
                max_droplets: cap,
                ..PlanetaryWaterConfig::default()
            },
            vec![p0, p1],
        )
        .unwrap();
        world.fill_to_surface_radius(0, 104.0).unwrap();
        world.fill_to_surface_radius(1, 104.0).unwrap();
        world
    };

    let mut w1024 = make_world(1024);
    let mut w2048 = make_world(2048);
    let init = w1024.total_volume();

    for _ in 0..3 {
        w1024.step(1.0 / 60.0);
        w2048.step(1.0 / 60.0);
    }

    assert_eq!(w1024.ledger().inter_body_transfers, 0);
    assert_eq!(w2048.ledger().inter_body_transfers, 0);
    assert!((w1024.total_volume() - init).abs() < 1e-6);
    assert!(
        (w1024.planets()[0].total_volume() - w1024.planets()[1].total_volume()).abs() < 1e-6,
        "planets diverged asymmetrically: {} vs {}",
        w1024.planets()[0].total_volume(),
        w1024.planets()[1].total_volume()
    );

    // Even when a tiny droplet pool is completely filled by Planet 0, Planet 1
    // kicking a splash 500 m away must never merge across space or fake a transfer.
    let mut tight = make_world(8);
    let tight_init = tight.total_volume();
    for _ in 0..20 {
        tight.step(1.0 / 60.0);
    }
    assert_eq!(tight.ledger().inter_body_transfers, 0);
    assert!((tight.total_volume() - tight_init).abs() < 1e-6);
    assert!(tight.droplets().len() <= 8);
}

#[test]
fn continuous_swept_capture_handles_fast_crossings_comoving_planets_and_rotating_ledges() {
    // 1. Fast 60 m/s droplet crossing a single raised sector on a 15 m, 1024-col planet.
    let mut bed = vec![15.0; 1024];
    bed[256] = 17.5; // raised spire at θ ≈ π/2
    let mut fast_world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![PlanetWaterSpec {
            pose: PlanetPose::default(),
            bed_radius: bed.clone(),
            reference_radius: 15.0,
            surface_gravity: 18.0,
            min_bed_radius: 2.0,
        }],
    )
    .unwrap();
    fast_world
        .spawn_droplet(Vec2::new(-0.2, 16.5), Vec2::new(60.0, 0.0), 0.5, None)
        .unwrap();
    fast_world.step_with_gravity(1.0 / 60.0, |_| Vec2::ZERO);
    assert_eq!(
        fast_world.ledger().droplets_landed,
        1,
        "fast droplet tunneled past raised sector without capture"
    );

    // 2. Co-moving planet + droplet at 24 m/s with constant 0.2 m clearance
    //    must NOT produce a false landing under end-pose-first stepping.
    let mut pose = PlanetPose {
        center: Vec2::ZERO,
        velocity: Vec2::new(24.0, 0.0),
        angle: 0.0,
        omega: 0.0,
    };
    let mut comoving = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![PlanetWaterSpec::uniform_circle(pose, 60.0, 128, 18.0)],
    )
    .unwrap();
    comoving.fill_to_surface_radius(0, 62.0).unwrap();
    comoving
        .spawn_droplet(Vec2::new(-62.2, 0.0), Vec2::new(24.0, 0.0), 0.5, None)
        .unwrap();
    let dt = 1.0 / 60.0;
    for _ in 0..15 {
        pose.center += pose.velocity * dt as f32;
        comoving.set_planet_pose(0, pose).unwrap();
        comoving.step_with_gravity(dt, |_| Vec2::ZERO);
    }
    assert_eq!(
        comoving.ledger().droplets_landed,
        0,
        "co-moving droplet falsely captured despite constant 0.2 m clearance"
    );

    // 3. Raised sector rotating at 0.5 rad/s sweeping through a stationary droplet.
    let mut rot_pose = PlanetPose {
        center: Vec2::ZERO,
        velocity: Vec2::ZERO,
        angle: 0.0,
        omega: 0.5,
    };
    let mut rot_world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![PlanetWaterSpec {
            pose: rot_pose,
            bed_radius: bed,
            reference_radius: 15.0,
            surface_gravity: 18.0,
            min_bed_radius: 2.0,
        }],
    )
    .unwrap();
    // Place stationary droplet just ahead (CCW) of sector 256 so rotating by
    // 0.5 * (1/60) ≈ 0.00833 rad sweeps the raised spire right through it.
    let spire_angle = rot_world.planets()[0].column_angle(256);
    let drop_angle = spire_angle + 0.004;
    rot_world
        .spawn_droplet(
            Vec2::new(
                (16.5 * libm::cos(drop_angle)) as f32,
                (16.5 * libm::sin(drop_angle)) as f32,
            ),
            Vec2::ZERO,
            0.5,
            None,
        )
        .unwrap();
    rot_pose.angle += rot_pose.omega * dt;
    rot_world.set_planet_pose(0, rot_pose).unwrap();
    rot_world.step_with_gravity(dt, |_| Vec2::ZERO);
    assert_eq!(
        rot_world.ledger().droplets_landed,
        1,
        "rotating raised sector swept past stationary droplet without capturing it"
    );
}

#[test]
fn polar_solver_stays_stable_at_max_resolution_with_deep_crater() {
    let n = MAX_POLAR_COLUMNS;
    let mut bed = vec![15.0; n];
    for slot in bed.iter_mut().take(64) {
        *slot = 2.0;
    }
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![PlanetWaterSpec {
            pose: PlanetPose::default(),
            bed_radius: bed,
            reference_radius: 15.0,
            surface_gravity: 18.0,
            min_bed_radius: 1.0,
        }],
    )
    .unwrap();
    let dtheta = TAU / n as f64;
    let base_vol = world.fill_to_surface_radius(0, 15.01).unwrap();
    let perturb = annular_volume(15.01, 15.01001, dtheta);
    world.add_column_volume(0, 32, perturb).unwrap();
    let expected_vol = base_vol + perturb;

    for _ in 0..60 {
        world.step(1.0 / 60.0);
    }

    assert!((world.total_volume() - expected_vol).abs() < 1e-9);
    let planet = &world.planets()[0];
    let max_dev = (0..n)
        .map(|c| (planet.surface_radius_at(c) - 15.01).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        max_dev < 0.005,
        "polar solver amplified tiny disturbance at N=1024 deep crater: max_dev={max_dev}"
    );
}

#[test]
fn donor_limiting_is_symmetric_across_periodic_seam_and_all_columns() {
    let n = 1024;
    for source_col in [0usize, 512, n - 1] {
        let mut world = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig {
                damping: 0.0,
                lateral_viscosity: 0.0,
                surface_tension: 0.0,
                ..PlanetaryWaterConfig::default()
            },
            vec![spacewars_planet(Vec2::ZERO, 60.0, n)],
        )
        .unwrap();
        let initial = 10.0;
        world.add_column_volume(0, source_col, initial).unwrap();
        // Set equal and opposite outward velocities large enough to saturate
        // donor scaling on both faces simultaneously.
        let left_face = source_col;
        let right_face = (source_col + 1) % n;
        world.planets[0].velocity[left_face] = -80.0;
        world.planets[0].velocity[right_face] = 80.0;
        let cfg = world.config();
        world.planets[0].step_polar_substep(cfg, 1.0 / 240.0);

        let left_col = (source_col + n - 1) % n;
        let right_col = (source_col + 1) % n;
        let sent_left = world.planets()[0].volumes()[left_col];
        let sent_right = world.planets()[0].volumes()[right_col];
        assert!(sent_left > 0.0 && sent_right > 0.0);
        assert!(
            (sent_left - sent_right).abs() < 1e-12,
            "asymmetric donor limiting at col {source_col}: left={sent_left} right={sent_right}"
        );
    }
}

#[test]
fn repeated_droplet_impacts_conserve_tangential_momentum_without_amplification() {
    let total_vol = 4.0_f64;
    let tang_v = 10.0_f32;
    let mut currents = Vec::new();
    for splits in [1usize, 2, 4] {
        let mut world = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig {
                damping: 0.0,
                lateral_viscosity: 0.0,
                surface_tension: 0.0,
                splash_fraction: 0.0,
                ..PlanetaryWaterConfig::default()
            },
            vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
        )
        .unwrap();
        let vol_each = total_vol / splits as f64;
        for _ in 0..splits {
            world
                .spawn_droplet(
                    Vec2::new(60.02, 0.0),
                    Vec2::new(-10.0, tang_v),
                    vol_each,
                    None,
                )
                .unwrap();
        }
        world.step_with_gravity(1.0 / 240.0, |_| Vec2::ZERO);
        assert_eq!(world.ledger().droplets_landed, splits as u64);
        let col = world.planets()[0].angle_to_column(0.0);
        let cur = world.planets()[0].column_tangential_velocity(col);
        currents.push(cur);
    }
    for (idx, &cur) in currents.iter().enumerate() {
        assert!(
            (cur - f64::from(tang_v)).abs() < 0.05,
            "split case {idx} failed tangential momentum conservation: {cur} != {tang_v} (all={currents:?})"
        );
    }

    // Opposing equal-mass droplet cancels existing tangential current.
    let mut opposed = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            damping: 0.0,
            lateral_viscosity: 0.0,
            surface_tension: 0.0,
            splash_fraction: 0.0,
            ..PlanetaryWaterConfig::default()
        },
        vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
    )
    .unwrap();
    let angle = opposed.planets()[0].column_angle(0);
    let r_dir = opposed.planets()[0].pose().radial_dir(angle);
    let t_dir = opposed.planets()[0].pose().tangent_dir(angle);
    let start = r_dir * 60.02;
    opposed
        .spawn_droplet(start, -r_dir * 10.0 + t_dir * 10.0, 2.0, None)
        .unwrap();
    opposed
        .spawn_droplet(start, -r_dir * 10.0 - t_dir * 10.0, 2.0, None)
        .unwrap();
    opposed.step_with_gravity(1.0 / 240.0, |_| Vec2::ZERO);
    let cur = opposed.planets()[0].column_tangential_velocity(0);
    assert!(
        cur.abs() < 0.05,
        "opposing droplets failed to cancel tangential momentum: {cur}"
    );
}

#[test]
fn immersion_covers_small_submerged_hulls_and_matches_analytic_circle_overlap_at_every_phase() {
    let cases = [
        (60.0_f64, 128usize, 0.45_f64, -0.15_f64),
        (60.0, 128, 1.8, -0.5),
        (120.0, 128, 0.45, -1.0),
        (120.0, 128, 1.8, -0.5),
        (120.0, 1024, 0.45, -0.15),
    ];
    for (r, n, hull, offset) in cases {
        let mut world = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig::default(),
            vec![spacewars_planet(Vec2::ZERO, r, n)],
        )
        .unwrap();
        let surf = r + 6.0;
        world.fill_to_surface_radius(0, surf).unwrap();
        let dist = surf + offset;
        let expected = analytic_circle_overlap_fraction(dist, hull, surf);

        for i in 0..256 {
            world
                .set_planet_pose(
                    0,
                    PlanetPose {
                        angle: TAU * i as f64 / (256.0 * n as f64),
                        ..PlanetPose::default()
                    },
                )
                .unwrap();
            let imm = world.immersion(PlanetaryBodyQuery {
                center: Vec2::new(dist as f32, 0.0),
                radius: hull as f32,
                velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            });
            assert_eq!(
                imm.planet,
                Some(0),
                "missed submerged hull at R={r} N={n} hull={hull} phase={i}"
            );
            assert!(
                (imm.submerged_fraction - expected).abs() < 5e-4,
                "immersion error at R={r} N={n} hull={hull} offset={offset} phase={i}: actual={} expected={}",
                imm.submerged_fraction,
                expected
            );
        }
    }
}

#[test]
fn corotating_hull_experiences_zero_artificial_drag() {
    let omega = 0.25_f64;
    let pose = PlanetPose {
        center: Vec2::new(12.0, -7.0),
        velocity: Vec2::new(3.0, -2.0),
        angle: 0.4,
        omega,
    };
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![PlanetWaterSpec::uniform_circle(pose, 60.0, 128, 18.0)],
    )
    .unwrap();
    world.fill_to_surface_radius(0, 64.0).unwrap();

    let body_r = 64.5_f64;
    let local_angle = 1.1_f64;
    let center = pose.world_point(body_r, local_angle);
    let body_vel = pose.surface_velocity(body_r, local_angle);

    let imm = world.immersion(PlanetaryBodyQuery {
        center,
        radius: 2.0,
        velocity: body_vel,
        angular_velocity: omega as f32,
    });
    assert!(imm.submerged_fraction > 0.1 && imm.submerged_fraction < 0.9);
    assert!(
        imm.drag_force.length() < 1e-3,
        "co-rotating hull experienced artificial drag force: {:?}",
        imm.drag_force
    );
    assert!(
        imm.drag_torque.abs() < 1e-3,
        "co-rotating hull experienced artificial drag torque: {}",
        imm.drag_torque
    );
}

#[test]
fn supercritical_spin_shedding_is_invariant_to_timestep_splitting() {
    let make = || {
        let mut w = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig::default(),
            vec![PlanetWaterSpec::uniform_circle(
                PlanetPose {
                    omega: 0.43,
                    ..PlanetPose::default()
                },
                100.0,
                128,
                18.0,
            )],
        )
        .unwrap();
        let init = w.fill_to_surface_radius(0, 104.0).unwrap();
        (w, init)
    };
    let (mut w_exact, init) = make();
    let (mut w_rounded, _) = make();
    w_exact.step(1.0 / 60.0);
    w_rounded.step(0.016_666_667);

    let frac_exact = w_exact.ledger().spin_released / init;
    let frac_rounded = w_rounded.ledger().spin_released / init;
    assert!(frac_exact > 0.0);
    assert!(
        (frac_exact - frac_rounded).abs() < 1e-4,
        "spin shedding depended strongly on substep rounding: {frac_exact} vs {frac_rounded}"
    );
}

#[test]
fn adjacent_crust_breaches_preserve_identical_pre_breach_tangential_velocity() {
    let n = 64;
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 50.0, n)],
    )
    .unwrap();
    world.fill_to_surface_radius(0, 53.0).unwrap();
    world.planets[0].velocity.fill(1.75);

    let mut breached = vec![50.0; n];
    breached[10] = 0.0;
    breached[11] = 0.0;
    world.update_bed_radii(0, &breached).unwrap();
    assert_eq!(world.droplets().len(), 2);
    for (idx, drop) in world.droplets().iter().enumerate() {
        let col = 10 + idx;
        let t_dir = world.planets()[0]
            .pose()
            .tangent_dir(world.planets()[0].column_angle(col));
        let tang = f64::from(drop.velocity.dot(t_dir));
        assert!(
            (tang - 1.75).abs() < 1e-4,
            "breached column {col} lost pre-breach tangential velocity: {tang}"
        );
    }
}

#[test]
fn full_ring_render_arcs_share_exact_endpoints_across_nonuniform_artificial_cuts() {
    let n = 128;
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, n)],
    )
    .unwrap();
    world.fill_to_surface_radius(0, 64.0).unwrap();
    // Create a sharp 4 m step immediately after BOTH artificial cuts (col 0 and col n/2).
    let dtheta = TAU / n as f64;
    let bump = annular_volume(64.0, 68.0, dtheta);
    world.add_column_volume(0, 0, bump).unwrap();
    world.add_column_volume(0, n / 2, bump).unwrap();

    for (cam_h, vp_h) in [(120.0, 720.0), (1800.0, 480.0)] {
        let arcs = world.render_arcs(cam_h, vp_h);
        assert_eq!(arcs.len(), 2);
        let a = &arcs[0];
        let b = &arcs[1];
        // Cut at θ = π: end of Arc A == start of Arc B (rim and bed).
        assert_eq!(a.rim.last().unwrap(), b.rim.first().unwrap());
        let a_bed_end = a.polygon[a.rim.len()];
        let b_bed_start = *b.polygon.last().unwrap();
        assert_eq!(a_bed_end, b_bed_start);
        // Cut at θ = 0: end of Arc B == start of Arc A (rim and bed).
        assert_eq!(b.rim.last().unwrap(), a.rim.first().unwrap());
        let b_bed_end = b.polygon[b.rim.len()];
        let a_bed_start = *a.polygon.last().unwrap();
        assert_eq!(b_bed_end, a_bed_start);
    }
}

#[test]
fn secondary_splash_capacity_counts_released_parent_slot() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            max_droplets: 2,
            ..PlanetaryWaterConfig::default()
        },
        vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
    )
    .unwrap();
    let ocean = world.fill_to_surface_radius(0, 62.0).unwrap();
    world
        .spawn_droplet(Vec2::new(62.2, 0.0), Vec2::new(-30.0, 0.0), 2.0, None)
        .unwrap();
    let expected = ocean + 2.0;

    world.step_with_gravity(1.0 / 60.0, |_| Vec2::ZERO);
    assert_eq!(world.ledger().droplets_landed, 1);
    assert_eq!(
        world.droplets().len(),
        2,
        "secondary splash failed to reuse parent's released slot at capacity 2"
    );
    assert!((world.total_volume() - expected).abs() < 1e-9);
}

#[test]
fn add_planet_preserves_existing_oceans_and_droplets() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 64)],
    )
    .unwrap();
    let v0 = world.fill_to_surface_radius(0, 64.0).unwrap();
    world
        .spawn_droplet(Vec2::new(75.0, 0.0), Vec2::ZERO, 2.0, Some(0))
        .unwrap();

    let moon_idx = world
        .add_planet(spacewars_planet(Vec2::new(180.0, 0.0), 20.0, 64))
        .unwrap();
    assert_eq!(moon_idx, 1);
    let v1 = world.fill_to_surface_radius(moon_idx, 22.0).unwrap();

    assert!((world.planets()[0].total_volume() - v0).abs() < 1e-9);
    assert!((world.planets()[1].total_volume() - v1).abs() < 1e-9);
    assert_eq!(world.droplets().len(), 1);
    assert!((world.total_volume() - (v0 + v1 + 2.0)).abs() < 1e-9);
}

#[test]
fn evaporation_transfers_an_annular_slice_to_only_the_source_planet() {
    let mut w = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![
            spacewars_planet(Vec2::ZERO, 60., 64),
            spacewars_planet(Vec2::new(200., 0.), 40., 32),
        ],
    )
    .unwrap();
    w.fill_to_surface_radius(0, 63.).unwrap();
    w.fill_to_surface_radius(1, 42.).unwrap();
    w.spawn_droplet(Vec2::new(75., 0.), Vec2::ZERO, 2., Some(0))
        .unwrap();
    let before = w.ledger();
    let moved = w
        .evaporate(0, 1000., |_, col| match col {
            0 => 0.25,
            1 => 30.,
            2 => -1.,
            _ => f64::NAN,
        })
        .unwrap();
    let p = &w.planets()[0];
    let expected = annular_volume(62.75, 63., p.dtheta()) + annular_volume(60., 63., p.dtheta());
    assert!((moved - expected).abs() < 1e-10);
    assert_eq!(p.volumes()[1], 0.);
    assert_eq!(p.vapor_volume(), moved);
    assert_eq!(w.planets()[1].vapor_volume(), 0.);
    assert_eq!(w.ledger().vapor_volume, moved);
    assert_eq!(w.ledger().droplet_volume, before.droplet_volume);
    assert_eq!(w.ledger().added, before.added);
    assert_eq!(w.ledger().removed, before.removed);
    assert!((w.total_volume() - before.total_volume).abs() < 1e-9);

    let limit = moved + 1.;
    assert!((w.evaporate(0, limit, |_, _| 4.).unwrap() - 1.).abs() < 1e-10);
    assert_eq!(w.evaporate(0, limit, |_, _| 4.).unwrap(), 0.);
    let full = w.ledger();
    assert_eq!(
        w.evaporate(0, f64::NAN, |_, _| 1.),
        Err(PlanetaryWaterError::InvalidAmount)
    );
    assert_eq!(
        w.evaporate(2, limit, |_, _| 1.),
        Err(PlanetaryWaterError::InvalidIndex)
    );
    assert_eq!(full, w.ledger());
    w.step(1. / 60.);
    assert!((w.total_volume() - before.total_volume).abs() < 1e-9);
    assert_eq!(w.ledger().vapor_volume, full.vapor_volume);
}

#[test]
fn rain_waits_for_a_slot_then_returns_condensed_water_to_the_spinning_pool() {
    let mut spec = spacewars_planet(Vec2::ZERO, 60., 64);
    spec.pose.omega = 0.012;
    let mut w = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig {
            max_droplets: 1,
            ..Default::default()
        },
        vec![spec],
    )
    .unwrap();
    let initial = w.fill_to_surface_radius(0, 63.).unwrap();
    assert_eq!(w.condense(0, 2.).unwrap(), 0.);
    assert_eq!(w.rain(0, 0., 70., 1.).unwrap(), 0.);
    let moved = w.evaporate(0, 1., |_, _| 1.).unwrap();
    assert_eq!(w.condense(0, 2.).unwrap(), moved);
    assert_eq!(w.ledger().vapor_volume, 0.);
    assert_eq!(w.ledger().cloud_volume, moved);
    assert_eq!(w.rain(0, 0., 60., moved).unwrap(), 0.);
    let half = moved / 2.;
    assert_eq!(w.rain(0, 0., 70., half).unwrap(), half);
    assert_eq!(
        w.droplets()[0].velocity,
        w.planets()[0].pose().surface_velocity(70., 0.)
    );
    assert!(w.droplets()[0].from_cloud);
    let busy = w.ledger();
    assert_eq!(w.rain(0, 1., 70., half).unwrap(), 0.);
    assert_eq!(w.ledger(), busy);
    assert_eq!(busy.droplet_volume, half);
    assert_eq!(busy.cloud_volume, half);
    assert_eq!(busy.rainfall, half);
    for _ in 0..90 {
        w.step(1. / 60.);
    }
    let before = w.ledger();
    assert!(w.rain_with_wind(0, 1., 70., 10., f32::NAN).is_err());
    assert_eq!(w.ledger(), before);
    assert_eq!(w.rain_with_wind(0, 1., 70., 10., -6.).unwrap(), half);
    let pose = w.planets()[0].pose();
    assert_eq!(
        w.droplets()[0].velocity,
        pose.surface_velocity(70., 1.) - pose.tangent_dir(1.) * 6.
    );
    for _ in 0..90 {
        w.step(1. / 60.);
    }
    let done = w.ledger();
    assert_eq!(done.cloud_volume, 0.);
    assert_eq!(done.rainfall, moved);
    assert_eq!(done.droplets_landed, 2);
    assert_eq!(done.added, initial);
    assert_eq!(done.removed, 0.);
    assert!((done.planet_volume - initial).abs() < 1e-8);
    assert!((done.total_volume - initial).abs() < 1e-8);
    assert_eq!(
        w.condense(0, f64::NAN),
        Err(PlanetaryWaterError::InvalidAmount)
    );
    assert_eq!(
        w.rain(1, 0., 70., 1.),
        Err(PlanetaryWaterError::InvalidIndex)
    );
    assert_eq!(
        w.rain(0, f64::NAN, 70., 1.),
        Err(PlanetaryWaterError::InvalidAmount)
    );
    assert_eq!(w.ledger(), done);
}

#[test]
fn porous_beds_limit_infiltration_and_release_water_on_edits() {
    let mut w = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 32., 64)],
    )
    .unwrap();
    w.add_column_volume(0, 1, 2.).unwrap();
    w.add_column_volume(0, 2, 1.).unwrap();
    w.set_soil_columns(0, &[1, 1, 3]).unwrap();
    w.infiltrate(0, 0.1, 0.025).unwrap();
    let arc = 32. * w.planets()[0].dtheta();
    assert_eq!(w.planets()[0].soil_water(1), 0.025 * arc);
    assert_eq!(w.planets()[0].soil_water(2), 0.); // rock
    assert_eq!(w.planets()[0].soil_water(3), 0.); // dry
    w.infiltrate(0, 0.1, 1.).unwrap();
    w.infiltrate(0, 0.1, 1.).unwrap();
    assert_eq!(w.ledger().soil_volume, 0.1 * arc);
    assert!((w.planets()[0].volumes()[1] - (2. - 0.1 * arc)).abs() < 1e-10);

    let mut edited = w.clone();
    edited.set_soil_columns(0, &[3]).unwrap();
    assert_eq!(edited.ledger().soil_volume, 0.);
    assert_eq!(edited.total_volume(), 3.);
    let mut bed = w.planets()[0].bed_radii().to_vec();
    bed[2] -= 1.;
    w.update_bed_radii(0, &bed).unwrap();
    assert_eq!(w.planets()[0].soil_water(1), 0.1 * arc);
    bed[1] = 0.;
    w.update_bed_radii(0, &bed).unwrap();
    assert_eq!(w.ledger().soil_volume, 0.);
    assert!((w.ledger().droplet_volume - 2.).abs() < 1e-10);
    assert_eq!(w.total_volume(), 3.);
}

#[test]
fn soil_evaporation_and_transpiration_have_one_finite_source() {
    let mut w = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 32., 64)],
    )
    .unwrap();
    w.set_soil_columns(0, &[0]).unwrap();
    w.add_column_volume(0, 0, 0.25).unwrap();
    w.infiltrate(0, 1., 1.).unwrap();
    assert_eq!(w.ledger().planet_volume, 0.);
    assert_eq!(w.planets()[0].depth_at(0), 0.);
    assert_eq!(w.evaporate(0, 0.01, |_, _| 1.).unwrap(), 0.01);
    assert_eq!(w.evaporate(0, 0.01, |_, _| 1.).unwrap(), 0.);
    assert_eq!(w.transpire(0, 0, 1.).unwrap(), 0.24);
    assert_eq!(w.transpire(0, 0, 1.).unwrap(), 0.);
    assert_eq!(w.ledger().transpiration, 0.24);
    assert_eq!(w.ledger().soil_volume, 0.);
    assert_eq!(w.ledger().vapor_volume, 0.25);
    assert_eq!(w.total_volume(), w.ledger().added);
}

#[test]
fn gust_pushes_only_wet_faces_and_waves_settle_without_losing_water() {
    let mut world = PlanetaryWaterWorld::new(
        PlanetaryWaterConfig::default(),
        vec![spacewars_planet(Vec2::ZERO, 60.0, 256)],
    )
    .unwrap();
    let dt = 1. / 60.;
    world.drive_surface_wind(0, dt, |_| 6.).unwrap();
    assert!(
        world.planets()[0]
            .face_velocities()
            .iter()
            .all(|&v| v == 0.)
    );
    let volume = world.fill_to_surface_radius(0, 63.).unwrap();
    let gust = |a: f64| (6. * (1. - a.min(TAU - a) / 0.5).max(0.)) as f32;
    world.drive_surface_wind(0, dt, gust).unwrap();
    let velocities = world.planets()[0].face_velocities();
    assert!(velocities[0] > 0. && velocities[0] <= 3. * dt);
    assert_eq!(velocities[128], 0.);
    let amplitude = |world: &PlanetaryWaterWorld| {
        let p = &world.planets()[0];
        (0..p.columns())
            .map(|i| (p.surface_radius_at(i) - 63.).abs())
            .fold(0., f64::max)
    };
    for _ in 0..180 {
        world.drive_surface_wind(0, dt, gust).unwrap();
        world.step(dt);
    }
    let peak = amplitude(&world);
    assert!(peak > 0.05 && peak < 2., "peak {peak}");
    for _ in 0..1800 {
        world.step(dt);
    }
    assert!(amplitude(&world) < peak * 0.1);
    assert!((world.total_volume() - volume).abs() < 1e-6);
}
