//! Release throughput benchmark for the unified C3 Spacewars Ship training loop:
//! real 60 Hz Spacewars physics (`FlightControlMode::Learned`) + shared 8 m
//! `PolarSensor` (`ship_polar_v2`) + 6-action `C3Genome::infer_ship` across
//! `OpenFlight`, `PlanetTerrain`, `DuelCombat`, and `ArenaTransfer` worlds.
use engine_common::brain_controls::{BodyProfile, BrainBinding, ShipControls};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_spacewars::surface_sortie::{
    flight_environment::FLIGHT_BODY_LENGTH,
    pilot::MaterialFlightStart,
    ship_episode::{ShipArenaKind, ShipEpisode, ShipEpisodeConfig, ShipOrders},
};
use spacewars_ai::c3::{C3Genome, C3State};
use std::time::Instant;

fn profile_polar(
    label: &str,
    config: ShipEpisodeConfig,
    sensor: &PolarSensor,
    force_zero_angle: bool,
) {
    let ep = ShipEpisode::new(config).expect("valid ship episode");
    let n = 400usize;
    let prof = ep
        .profile_polar(0, sensor, force_zero_angle, n)
        .expect("profiled polar");
    let us = |ns: u64| ns as f64 / (n as f64 * 1000.0);
    let total = prof.broadphase_ns
        + prof.cells_cuboid_ns
        + prof.cells_compound_ns
        + prof.cells_general_ns
        + prof.rays_ns
        + prof.nearest_ns
        + prof.finish_ns;
    println!(
        "  {label:<22} | tot {:5.1} us | broad {:4.1} | cub {:4.1} ({}) | cmp {:5.1} ({}) | gen {:5.1} ({}) | rays {:5.1} | near {:4.1} | fin {:4.1} | nq={}",
        us(total),
        us(prof.broadphase_ns),
        us(prof.cells_cuboid_ns),
        prof.candidates_cuboid / n as u32,
        us(prof.cells_compound_ns),
        prof.candidates_compound / n as u32,
        us(prof.cells_general_ns),
        prof.candidates_general / n as u32,
        us(prof.rays_ns),
        us(prof.nearest_ns),
        us(prof.finish_ns),
        prof.native_queries / n,
    );
}

fn bench_arena(
    label: &str,
    config: ShipEpisodeConfig,
    ticks: usize,
    sensor: &PolarSensor,
    genome: &C3Genome,
    two_brains: bool,
) {
    let body = BodyProfile::ship();
    let mut ep = ShipEpisode::new(config).expect("valid ship episode");
    let mut obs0 = CreatureObservation::default();
    let mut obs1 = CreatureObservation::default();
    let mut state0 = C3State::default();
    let mut state1 = C3State::default();

    // Warm up one tick before timing.
    ep.observe_into(0, sensor, &mut obs0).expect("warm obs0");
    let out0 = genome.infer_ship(&obs0, &mut state0).expect("warm infer0");
    let c0 = ShipControls::decode(&out0, &body).controls;
    ep.step(c0, None);

    let mut obs_ns: u128 = 0;
    let mut infer_ns: u128 = 0;
    let mut step_ns: u128 = 0;
    let mut stepped = 0usize;
    let total_start = Instant::now();

    for _ in 0..ticks {
        if ep.outcome().is_some() {
            ep = ShipEpisode::new(config).expect("reset ship episode");
            state0 = C3State::default();
            state1 = C3State::default();
        }
        let t0 = Instant::now();
        ep.observe_into(0, sensor, &mut obs0).expect("obs0");
        if two_brains {
            ep.observe_into(1, sensor, &mut obs1).expect("obs1");
        }
        obs_ns += t0.elapsed().as_nanos();

        let t1 = Instant::now();
        let out0 = genome.infer_ship(&obs0, &mut state0).expect("infer0");
        let c0 = ShipControls::decode(&out0, &body).controls;
        let c1 = if two_brains {
            let out1 = genome.infer_ship(&obs1, &mut state1).expect("infer1");
            Some(ShipControls::decode(&out1, &body).controls)
        } else {
            None
        };
        infer_ns += t1.elapsed().as_nanos();

        let t2 = Instant::now();
        ep.step(c0, c1);
        step_ns += t2.elapsed().as_nanos();
        stepped += 1;
    }

    let total_s = total_start.elapsed().as_secs_f64();
    let ticks_per_sec = stepped as f64 / total_s;
    let realtime = ticks_per_sec / 60.0;
    let us = |ns: u128| ns as f64 / (stepped.max(1) as f64 * 1000.0);
    // Projected seconds/gen on 24 workers for pop=100 × 20 s (1200 ticks):
    // 800 visits/gen (historical 4-pair baseline) and 1200 visits/gen (default 6-pair preset).
    let ticks_per_visit = 1200.0;
    let sec_per_gen_8v = (800.0 * ticks_per_visit) / (ticks_per_sec * 24.0);
    let sec_per_gen_12v = (1200.0 * ticks_per_visit) / (ticks_per_sec * 24.0);

    println!(
        "{label:<18} | {ticks_per_sec:7.0} ticks/s ({realtime:5.1}x RT) | \
         step {:5.1} us | obs {:5.1} us | infer {:5.1} us | \
         ~{sec_per_gen_8v:4.1}s (8v) / ~{sec_per_gen_12v:4.1}s (12v) per gen on 24w",
        us(step_ns),
        us(obs_ns),
        us(infer_ns),
    );
}

fn main() {
    let sensor = PolarSensor::shared_for_body_length(FLIGHT_BODY_LENGTH).expect("8m polar sensor");
    let genome = C3Genome::random_for_binding(7, 0, BrainBinding::ship());
    let start = MaterialFlightStart {
        bearing: -0.35,
        altitude: 90.0,
        radial_speed: 0.0,
        lateral_speed: 0.0,
        heading_offset: 0.0,
    };
    let opp_start = MaterialFlightStart {
        bearing: 0.35,
        altitude: 90.0,
        radial_speed: 0.0,
        lateral_speed: 0.0,
        heading_offset: 0.0,
    };
    println!(
        "Unified C3 Ship benchmark: {} params, {} actions, 8.0 m body / 300 m polar field",
        genome.parameter_count(),
        genome.action_count()
    );

    bench_arena(
        "T0 OpenFlight",
        ShipEpisodeConfig {
            seed: 1,
            arena: ShipArenaKind::OpenFlight,
            start,
            opponent_start: None,
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: engine_core::Vec2::new(60.0, 40.0),
                ..Default::default()
            },
            max_ticks: 1200,
            fail_on_damage: false,
        },
        1200,
        &sensor,
        &genome,
        false,
    );

    bench_arena(
        "T1/T2 Planet",
        ShipEpisodeConfig {
            seed: 1,
            arena: ShipArenaKind::PlanetTerrain,
            start,
            opponent_start: None,
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: engine_core::Vec2::new(40.0, 140.0),
                ..Default::default()
            },
            max_ticks: 1200,
            fail_on_damage: false,
        },
        1200,
        &sensor,
        &genome,
        false,
    );

    bench_arena(
        "T3/T4 Duel (2xC3)",
        ShipEpisodeConfig {
            seed: 1,
            arena: ShipArenaKind::DuelCombat,
            start,
            opponent_start: Some(opp_start),
            orders: ShipOrders {
                weapons_free: true,
                ..Default::default()
            },
            max_ticks: 1200,
            fail_on_damage: false,
        },
        1200,
        &sensor,
        &genome,
        true,
    );

    bench_arena(
        "Full Arena",
        ShipEpisodeConfig {
            seed: 1,
            arena: ShipArenaKind::ArenaTransfer,
            start,
            opponent_start: None,
            orders: ShipOrders {
                has_nav_goal: true,
                nav_goal: engine_core::Vec2::new(250.0, 0.0),
                ..Default::default()
            },
            max_ticks: 1200,
            fail_on_damage: false,
        },
        1200,
        &sensor,
        &genome,
        false,
    );

    println!("\nPolarSensor stage breakdown (us/tick):");
    let planet_cfg = ShipEpisodeConfig {
        seed: 1,
        arena: ShipArenaKind::PlanetTerrain,
        start,
        opponent_start: None,
        orders: ShipOrders::default(),
        max_ticks: 1200,
        fail_on_damage: false,
    };
    profile_polar("Planet (angle=0)", planet_cfg, &sensor, true);
    profile_polar("Planet (ship angle)", planet_cfg, &sensor, false);
    let arena_cfg = ShipEpisodeConfig {
        seed: 1,
        arena: ShipArenaKind::ArenaTransfer,
        start,
        opponent_start: None,
        orders: ShipOrders::default(),
        max_ticks: 1200,
        fail_on_damage: false,
    };
    profile_polar("Arena (angle=0)", arena_cfg, &sensor, true);
    profile_polar("Arena (ship angle)", arena_cfg, &sensor, false);
}
