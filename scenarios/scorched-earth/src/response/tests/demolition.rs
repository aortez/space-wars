use super::*;
use Site::*;

fn site(kind: Site) -> ScorchedState {
    ready(Landscape::Demolition(kind))
}

fn run(s: &mut ScorchedState, hold: usize, steps: usize) {
    let total = s.audit().unwrap().initial;
    for i in 0..steps {
        step(s, i < hold, 0.);
        assert!(!s.demolition_report().unwrap().refused && !s.response_report().unwrap().refused);
        if i % 20 == 19 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
}

#[test]
fn bearings_balance_the_entire_stack_once_at_the_ground() {
    for (kind, levels) in [(Tower, 4), (Stack, 6), (Crown, 3)] {
        let s = site(kind);
        let r = s.demolition_report().unwrap();
        assert_eq!(r.depth, levels);
        let mut mass = 0.;
        let mut moment = 0.;
        for (m, p, _) in s.moving_terrain() {
            mass += m;
            moment += m * p.x;
        }
        assert!(r.paths.iter().all(|p| p.tonnes >= 0.));
        for p in r.paths.iter().filter(|p| p.ground) {
            mass -= p.tonnes;
            moment -= p.point[0] * p.tonnes;
        }
        assert!(
            mass.abs() < 0.001 && moment.abs() < 0.01,
            "{kind:?} {mass} {moment}"
        );
    }
}

#[test]
fn an_incomplete_cut_keeps_the_load_path_but_breakthrough_reaches_both_decks() {
    let mut s = site(Stack);
    let before = s.demolition_report().unwrap().borne;
    run(&mut s, 19, 19);
    let mut idle = s.clone();
    run(&mut idle, 0, 600);
    assert_eq!(idle.demolition_report().unwrap().damage, 0);
    assert_eq!(idle.lasers().unwrap()[0].cuts, 0);
    run(&mut s, 1, 15);
    let r = s.demolition_report().unwrap();
    assert!(r.borne > before + 10. && r.damage > 0 && r.axis[1] > -4.);
    assert_eq!(s.lasers().unwrap()[0].cuts, 1);
    run(&mut s, 0, 500);
    let r = s.demolition_report().unwrap();
    assert!(r.split > r.cracked && r.breaks >= 2 && r.shed == 3);
    assert!(s.dust_report().unwrap().landing_cells > 0);
}

#[test]
fn a_half_metre_at_each_end_of_the_rib_changes_the_failure() {
    let mut short = site(Rib);
    let mut long = site(Braced);
    for s in [&mut short, &mut long] {
        run(s, 20, 580);
    }
    let a = short.demolition_report().unwrap();
    let b = long.demolition_report().unwrap();
    assert_eq!(a.initial.iter().sum::<u64>(), b.initial.iter().sum::<u64>());
    assert!(a.breaks >= 2 && a.peak > 1.);
    assert!(b.damage == 0 && b.peak < 1. && b.depth == 6);
    assert!((a.peak_load - b.peak_load).abs() < 0.01);
}

#[test]
fn the_same_spire_can_ruin_a_ceiling_or_settle_on_the_rubble() {
    let mut thin = site(Tower);
    let mut thick = site(Vault);
    for s in [&mut thin, &mut thick] {
        run(s, 20, 780);
        assert_eq!(s.lasers().unwrap()[0].detached_tonnes, 34.);
        assert!(s.dust_report().unwrap().landing_cells > 0);
        assert!(s.moving_terrain().any(|(m, _, a)| m > 30. && a.abs() > 1.));
    }
    assert!(thin.demolition_report().unwrap().breaks >= 2);
    let vault = thick.demolition_report().unwrap();
    assert_eq!(vault.damage, 0);
    assert!(vault.peak_load >= 34. && vault.peak < 1.);
}

#[test]
fn props_take_the_load_off_the_tank() {
    let mut bare = site(Crown);
    let mut supported = site(Props);
    for s in [&mut bare, &mut supported] {
        run(s, 20, 240);
        assert_eq!(s.lasers().unwrap()[0].detached_tonnes, 80.25);
        assert_eq!(s.press_report().unwrap().armor, 100.);
    }
    let crushed = bare.press_report().unwrap();
    assert!(crushed.steady_kj > 0. && crushed.integrity == 0.);
    assert_eq!(supported.press_report().unwrap().integrity, 1.);
    assert!((supported.demolition_report().unwrap().borne - 240.).abs() < 0.01);
}

#[test]
fn changing_site_clears_the_entire_structure_and_preserves_the_trial() {
    let mut s = site(Stack);
    run(&mut s, 20, 170);
    assert!(s.demolition_report().unwrap().breaks > 0);
    s.command(Command::Reset);
    for kind in [Stack, Rib, Braced, Crown, Props, Tower, Vault] {
        let r = s.demolition_report().unwrap();
        assert_eq!(r.site, kind);
        assert!(r.paths.is_empty() && r.damage == 0 && r.breaks == 0);
        assert_eq!(s.press_report().unwrap().integrity, 1.);
        s.audit().unwrap();
        s.command(Command::Strength);
    }
    s.command(Command::Demo);
    assert_eq!(s.arena(), Some(planet::Arena::Crag));
    assert_eq!(s.demolition_report().unwrap().breaks, 0);
    s.command(Command::Demo);
    assert!(s.demolition_report().is_none());
}

#[test]
fn one_ordinary_shell_at_the_starting_angle_also_brings_down_the_stack() {
    let mut s = site(Stack);
    s.command(Command::Barrage);
    run(&mut s, 1, 31);
    assert_eq!((s.shots, s.impacts), (1, 1));
    assert!(s.response_report().unwrap().released > 0);
    assert!(s.demolition_report().unwrap().ratio > 1.);
    run(&mut s, 0, 929);
    let report = s.demolition_report().unwrap();
    assert!(report.cracked > 90 + 31 && report.split > report.cracked);
    assert_eq!(report.breaks, 2);
    assert_eq!(s.lasers().unwrap()[0].cuts, 0);
    assert!(s.dust_report().unwrap().landing_cells > 0);
}
