use super::*;

fn initial_jet() -> ScorchedState {
    let mut s = ready(Landscape::Dam);
    s.command(Command::Strength);
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    s
}

#[test]
fn the_jet_cuts_a_channel_and_quiet_sediment_becomes_ground_without_a_shell() {
    let mut s = initial_jet();
    let original = s.audit().unwrap();
    let mut fixed = ready(Landscape::Dam);
    assert!(fixed.sediment_report().is_none());
    assert_ne!(s.observation_hash(), fixed.observation_hash());
    let mut lifted = false;
    for tick in 0..480 {
        for state in [&mut s, &mut fixed] {
            step(state, tick < 192, 0.);
        }
        let r = s.sediment_report().unwrap();
        lifted |= r.suspended > 0;
        assert_eq!(
            r.eroded_cells * 16,
            r.packed_cells * 16 + (r.resting + r.suspended) as u64
        );
        if tick % 20 == 0 {
            s.audit().unwrap();
        }
    }
    let r = s.sediment_report().unwrap();
    assert!(lifted && r.farthest_m > 2.);
    assert_eq!(s.shots, 0);
    assert_eq!(r.suspended, 0);
    assert!(r.packed_cells > 0 && r.resting > 0);
    assert_eq!(s.sediment_deposits().count() as u64, r.packed_cells);
    // Some samples can refill the cut. At least one deposit has to stand
    // above the original floor farther down the slope.
    assert!(s.sediment_deposits().any(|p| {
        let c = fixed.terrain[0].terrain.local_to_cell(p).unwrap();
        p.x > -4.5
            && p.x < 0.
            && fixed.terrain[0].terrain.cell(c) == Some(engine_terrain::Cell::VOID)
    }));
    assert_eq!(s.deposited_cells(), r.packed_cells);
    assert_eq!(fixed.audit().unwrap(), original);
    let channel = |s: &ScorchedState| {
        s.water().unwrap().pools()[0]
            .columns_in_range(-6.25, -4.25)
            .map(|c| c.bed)
            .sum::<f64>()
    };
    assert!(channel(&s) < channel(&fixed));
    for _ in 0..300 {
        step(&mut s, false, 0.);
    }
    assert_eq!(s.sediment_report().unwrap(), r);
    assert_eq!(s.audit().unwrap().initial, original.initial);
    s.command(Command::Reset);
    assert_eq!(s.sediment_report().unwrap(), SedimentReport::default());
    assert_eq!(s.audit().unwrap(), original);
    s.command(Command::Strength);
    assert!(s.sediment_report().is_none());
    s.command(Command::Strength);
    s.command(Command::Bank);
    assert!(s.sediment_report().is_none());
}

#[test]
fn after_the_same_impact_the_current_alone_can_lower_the_step() {
    let mut fixed = ready(Landscape::Dam);
    for i in 0..480 {
        step(&mut fixed, i < 192, 0.);
    }
    fixed.command(Command::Select);
    for _ in 0..6 {
        fixed.command(Command::AimUp);
    }
    first_hit(&mut fixed);
    let mut mobile = fixed.clone();
    mobile.flood_mut().unwrap().enable_erosion();
    let crest = |s: &ScorchedState| {
        s.water().unwrap().pools()[0]
            .columns_in_range(0.75, 2.75)
            .map(|c| c.bed)
            .reduce(f64::max)
            .unwrap()
    };
    assert_eq!(fixed.flood_report(), mobile.flood_report());
    assert_eq!(fixed.terrain[0].hash, mobile.terrain[0].hash);
    assert_eq!(crest(&fixed), crest(&mobile));
    for i in 0..720 {
        for s in [&mut mobile, &mut fixed] {
            step(s, false, 0.);
            if i % 30 == 0 {
                s.audit().unwrap();
            }
        }
    }
    assert_eq!(mobile.impacts, 1);
    assert_eq!(fixed.impacts, 1);
    assert!(crest(&mobile) < crest(&fixed));
    assert!(
        mobile.flood_report().unwrap().downstream > fixed.flood_report().unwrap().downstream + 5.
    );
    assert!(mobile.sediment_report().unwrap().eroded_cells > 0);
    assert_eq!(
        mobile.audit().unwrap().initial,
        fixed.audit().unwrap().initial
    );
}

#[test]
fn active_sediment_survives_pause_and_clone_and_can_be_picked_up_again() {
    let mut s = initial_jet();
    for _ in 0..192 {
        step(&mut s, true, 0.);
    }
    assert!(s.sediment_report().unwrap().suspended > 0);
    let hash = s.observation_hash();
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(hash, s.observation_hash());
    let mut other = s.clone();
    for _ in 192..480 {
        step(&mut s, false, 0.);
        step(&mut other, false, 0.);
    }
    assert!(s.sediment_report().unwrap().lifted_again > 0);
    assert_eq!(s.observation_hash(), other.observation_hash());
    assert_eq!(s.audit().unwrap(), other.audit().unwrap());
}
