//! Fixed-input atmosphere comparison in the normal material simulation.
//! Run with SPACEWARS_AIR_PROFILE=1 for the optional phase timers.
use engine_common::{DirtMode, MaterialAsteroidSettings, MaterialAsteroidSeverity, Scenario};
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{
        SurfaceSortieAction, SurfaceSortieScenario, SurfaceWingAction, combat::SurfaceWeaponAction,
    },
};
use std::time::{Duration, Instant};

fn main() {
    for mode in [DirtMode::Round, DirtMode::WeakAngular] {
        for air in [false, true] {
            run(mode, air);
        }
    }
}

fn run(mode: DirtMode, air: bool) {
    let seed = 7;
    let mut state = SurfaceSortieScenario::init_material_match(seed);
    if air {
        state.enable_seeded_atmospheres(seed);
    }
    state.enable_seeded_planet_water(seed);
    state.enable_dirt_mode(mode);
    let initial = state.terrain_diagnostics().occupied_cells;
    let mut samples = Vec::new();
    let mut peak = 0;
    let mut peak_bodies = 0;
    let mut crossed = [false; 2];
    let mut touched = [false; 2];
    let mut drag = Duration::ZERO;
    let mut measured = [Duration::ZERO; 3];
    let mut exits = [0; 2];
    for tick in 0..3600 {
        if tick == 0 || tick == 1200 {
            state.set_asteroid_pressure(MaterialAsteroidSettings {
                interval_seconds: if tick == 0 { 1 } else { 0 },
                severity: MaterialAsteroidSeverity::Heavy,
            });
        }
        let mut commands = Vec::new();
        for seat in 0..2 {
            let player = PlayerId::from_index(seat).unwrap();
            let controls = SurfaceSortieAction {
                primary_held: (10..140).contains(&tick),
                brake_held: (140..250).contains(&tick),
                ..Default::default()
            };
            commands.push(controls.encode(player));
            commands.push(
                SurfaceWingAction {
                    closed: (88..123).contains(&tick),
                }
                .encode(player),
            );
            commands.push(
                SurfaceWeaponAction {
                    cannon: (21..160).contains(&tick),
                    laser: (60..80).contains(&tick),
                }
                .encode(player),
            );
        }
        let before = Instant::now();
        SurfaceSortieScenario::step(&mut state, &commands, Duration::from_nanos(16_666_667));
        let elapsed = before.elapsed();
        let d = state.last_step_metrics().drag;
        assert_eq!(d.rejected, 0);
        drag += d.elapsed;
        if let Some(t) = d.stages {
            measured[0] += t.sampling;
            measured[1] += t.projection;
            measured[2] += t.impulse;
        }
        let c = state.air_workload();
        peak = peak.max(c.loose);
        peak_bodies = peak_bodies.max(c.bodies);
        samples.push(elapsed);
        if tick < 300 {
            for seat in 0..2 {
                let obs = state.pilot_observation(seat, None);
                if let Some(a) = obs.atmosphere {
                    if a.density > 0. {
                        touched[seat] = true;
                    } else if touched[seat] && !crossed[seat] {
                        crossed[seat] = true;
                        exits[seat] = tick + 1;
                    }
                }
            }
        }
        if [159, 1199, 2399, 3599].contains(&tick) {
            assert_eq!(state.tick(), tick + 1);
            assert_eq!(
                [0, 1].map(|i| state.combat_telemetry(i).shells_fired),
                [3, 3]
            );
            let terrain = state.terrain_diagnostics();
            assert!(terrain.issues.is_empty(), "{:?}", terrain.issues);
            assert_eq!(
                terrain.occupied_cells + terrain.loose_cells as u64 + terrain.removed_cells,
                initial
            );
            samples.sort_unstable();
            let n = samples.len();
            let us = |t: Duration| t.as_secs_f64() * 1e6 / n as f64;
            println!(
                "mode={mode:?} air={air} tick={} count={n} exit={exits:?} rounds={:?} terrain_hits={} cells={initial} loose={} peak={peak} deposited={} bodies={} peak_bodies={peak_bodies} step_p95_us={} drag_mean_us={:.2} phases_us={:?} outcome={:?}",
                state.tick(),
                [0, 1].map(|i| state.combat_telemetry(i).shells_fired),
                state.asteroid_pressure().terrain_contacts,
                c.loose,
                c.deposited,
                c.bodies,
                samples[(n * 95).div_ceil(100) - 1].as_micros(),
                us(drag),
                measured.map(us),
                state.match_outcome()
            );
            peak = 0;
            peak_bodies = 0;
            samples.clear();
            drag = Duration::ZERO;
            measured = [Duration::ZERO; 3];
        }
    }
    assert_eq!(state.tick(), 3600);
    assert!(state.asteroid_pressure().terrain_contacts > 0);
    assert!(state.air_workload().deposited > 0);
    if air {
        assert_eq!(crossed, [true, true]);
    }
}
