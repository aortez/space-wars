use super::*;

fn run(s: &mut ScorchedState, ticks: u32, fire: bool) {
    let total = s.audit().unwrap().initial;
    for i in 1..=ticks {
        step(s, fire, 0.);
        if i % 20 == 0 || i == ticks {
            assert_eq!(s.audit().unwrap().initial, total);
            let f = s.flood_report().unwrap();
            assert_eq!(f.stored + f.in_flight + f.drained, 0.);
            assert_eq!(s.reservoir_report().unwrap().rejected, 0);
        }
    }
}

fn cut(mode: ReservoirMode) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Flooded, 7);
    for _ in 0..4 {
        if s.reservoir_report().unwrap().mode == mode {
            break;
        }
        s.command(Command::Strength);
    }
    assert_eq!(s.reservoir_report().unwrap().mode, mode);
    for _ in 0..90 {
        ScorchedScenario::step(
            &mut s,
            &[],
            Duration::from_secs_f64(1. / f64::from(FIXED_HZ)),
        );
    }
    run(&mut s, 28, true);
    s
}

#[test]
fn water_stays_under_the_roof_and_resets_do_not_leak_into_the_dam_trial() {
    let mut s = ready(Landscape::Flooded);
    assert!(s.water_guns().is_none());
    assert!(s.lasers().unwrap()[0].enabled);
    let before = s.audit().unwrap();
    run(&mut s, 1200, false);
    let f = s.flood_report().unwrap();
    assert!(f.downstream == 0. && (f.pooled - 48.).abs() < 1e-8);
    let wet: Vec<_> = s.water().unwrap().pools()[0]
        .columns()
        .filter(|c| c.volume > 0.)
        .collect();
    assert_eq!(wet.len(), 25);
    assert!(wet.iter().all(|c| (c.surface + 12.07).abs() < 1e-8));
    assert_eq!(
        (
            s.soil_report().unwrap().slips,
            s.sediment_report().unwrap().eroded_cells
        ),
        (0, 0)
    );
    assert_eq!(s.audit().unwrap(), before);
    s.command(Command::Strength);
    s.command(Command::Barrage);
    step(&mut s, true, 0.);
    assert_eq!(s.shots, 1);
    s.command(Command::Reset);
    assert_eq!(s.reservoir_report().unwrap().mode, ReservoirMode::OneWay);
    assert!(s.lasers().unwrap()[0].enabled);
    s.command(Command::Course);
    assert!(
        s.reservoir_report().is_none() && s.lasers().is_none() && s.sediment_report().is_none()
    );
    assert_eq!(s.flood_report().unwrap().stored, 48.);
}

#[test]
fn the_water_pushes_back_at_the_wet_corner_only_after_entry() {
    let mut full = cut(ReservoirMode::Coupled);
    let mut one = cut(ReservoirMode::OneWay);
    for s in [&mut full, &mut one] {
        run(s, 379, false);
        let r = s.reservoir_report().unwrap();
        assert_eq!((r.mass_t, r.wet_m3, r.peak_lift_kn), (55., 0., 0.));
    }
    assert_eq!(
        full.reservoir_report().unwrap().speed_y,
        one.reservoir_report().unwrap().speed_y
    );
    run(&mut full, 13, false);
    run(&mut one, 13, false);
    let r = full.reservoir_report().unwrap();
    let off = one.reservoir_report().unwrap();
    assert!(r.wet_m3 > 10. && off.wet_m3 > 10.);
    assert!((r.lift_kn - r.wet_m3 * f64::from(GRAVITY)).abs() < 1e-5);
    assert!(r.lift_center.unwrap()[1] < r.y && r.peak_torque_kn_m > 0.);
    assert_eq!((off.peak_lift_kn, off.peak_torque_kn_m), (0., 0.));
    assert!(r.speed_y > off.speed_y + 2. && r.spin.abs() < off.spin.abs());
    let mut copy = full.clone();
    run(&mut full, 120, false);
    run(&mut copy, 120, false);
    assert_eq!(full.observation_hash(), copy.observation_hash());
    assert!(full.flood_report().unwrap().downstream > 0.);
    assert!(full.reservoir_report().unwrap().peak_immersed > 0.);
}

#[test]
fn same_slab_different_current_and_wet_wall_failure() {
    let mut full = cut(ReservoirMode::Coupled);
    let mut stable = cut(ReservoirMode::NoScour);
    let mut still = cut(ReservoirMode::Still);
    for s in [&mut full, &mut stable, &mut still] {
        run(s, 452, false);
        assert_eq!(s.support_report().unwrap().detached_tonnes, 55.);
        assert_eq!(s.sediment_report().unwrap().eroded_cells, 0);
        assert_eq!(s.soil_report().unwrap().slips, 0);
    }
    assert_eq!(full.flood_report(), stable.flood_report());
    assert!(full.flood_report().unwrap().downstream > 0.);
    for s in [&mut full, &mut stable, &mut still] {
        run(s, 720, false);
    }
    assert!(full.reservoir_report().unwrap().peak_downstream_m3 > 30.);
    assert!(full.sediment_report().unwrap().eroded_cells > 20);
    assert!(full.soil_report().unwrap().detached > 0);
    assert!(stable.soil_report().unwrap().slides);
    assert_eq!(stable.sediment_report().unwrap().eroded_cells, 0);
    assert_eq!(stable.soil_report().unwrap().slips, 0);
    assert!(stable.flood_report().unwrap().downstream > 15.);
    let r = still.reservoir_report().unwrap();
    assert!(r.peak_wet_m3 > 10.);
    assert_eq!(
        (r.peak_downstream_m3, r.peak_immersed, r.peak_displaced_m3),
        (0., 0., 0.)
    );
}
