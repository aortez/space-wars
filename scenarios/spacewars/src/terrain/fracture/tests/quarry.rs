use crate::siege::{Floor, Hill, QuarryCut, Siege, Site};
use engine_rapier::terrain::{
    cutter::{Laser, LaserStop},
    fines::PER_CELL,
};

fn chamber() -> Siege {
    Siege::new(7, Site::Shock(Hill::Keystone(Floor::Quarry)))
}

fn play(game: &mut Siege, cut: QuarryCut, pan: u64, until: u64) {
    let start = game.material_cells();
    while game.tick() < until {
        let tick = game.tick() + 1;
        let (angle, fire) = cut.input(tick);
        game.aim_tunnel(angle, fire);
        game.step(Default::default(), Hill::input(pan, tick));
        game.tunnel_cutter().unwrap().gun.audit().unwrap();
    }
    assert!(game.world.terrain_diagnostics().issues.is_empty());
    assert_eq!(game.material_cells(), start);
}

#[test]
fn a_pulse_is_paid_once_and_a_refused_break_keeps_the_stone() {
    let mut g = chamber();
    let count = g.material_cells();
    for _ in 0..19 {
        g.aim_tunnel(255, true);
        g.step(Default::default(), Hill::input(0, 1));
    }
    let tool = g.tunnel_cutter().unwrap();
    assert_eq!(tool.degrees, 90);
    assert_eq!(tool.gun.beam.unwrap().durability, Some(5));
    assert_eq!(tool.gun.cuts, 0);
    let mut denied = g.clone();
    let before = denied.world.terrain.planets[&0].field.hash();
    denied.world.terrain.next_fragment = u64::MAX;
    denied.aim_tunnel(90, true);
    denied.step(Default::default(), Hill::input(0, 1));
    let shot = &denied.tunnel_cutter().unwrap().gun;
    assert_eq!(shot.beam.unwrap().stop, LaserStop::Full);
    assert_eq!(shot.charge_kj, Laser::CAPACITY_KJ - 20. * Laser::PULSE);
    assert_eq!(denied.world.terrain.planets[&0].field.hash(), before);
    assert_eq!(denied.material_cells(), count);
    let grains = g.dust().packets;
    g.aim_tunnel(90, true);
    g.step(Default::default(), Hill::input(0, 1));
    let shot = &g.tunnel_cutter().unwrap().gun;
    assert_eq!((shot.cuts, shot.charge_kj), (1, 65.));
    assert_eq!(g.dust().packets, grains + PER_CELL);
    g.step(Default::default(), Hill::input(0, 1));
    let tool = g.tunnel_cutter().unwrap();
    assert!(tool.gun.beam.is_none() && tool.sight.y > 22.);
    assert_eq!(tool.gun.charge_kj, 65.);
    assert_eq!(g.material_cells(), count);
}

#[test]
fn last_pulse_redirects_the_load_before_any_panel_falls() {
    let ([short, through], pan) = QuarryCut::PAIRS[2];
    let mut a = chamber();
    play(&mut a, short, pan, 259);
    assert_eq!(
        a.tunnel_cutter().unwrap().gun.beam.unwrap().durability,
        Some(5)
    );
    let mut b = a.clone();
    play(&mut a, short, pan, 261);
    play(&mut b, through, pan, 261);
    let reactions = |g: &Siege| {
        let f = g.flexure().unwrap();
        assert_eq!(f.latest.unwrap().tick, 261);
        assert!(f.opened.is_none());
        assert_eq!(f.refused, 0);
        f.stress_map().unwrap().reactions
    };
    let (left, right) = (reactions(&a), reactions(&b));
    assert!(left[0].y > 60.);
    assert_eq!(right[0].y, 0.);
    assert!(right[2].y > left[2].y + 100.);
    assert_eq!(a.tunnel_cutter().unwrap().gun.cuts, 3);
    assert_eq!(b.tunnel_cutter().unwrap().gun.cuts, 4);
    assert_eq!(b.below_floor(), 0.);
    play(&mut a, short, pan, 480);
    play(&mut b, through, pan, 480);
    assert_eq!(b.flexure().unwrap().opened, Some(293));
    assert!(b.shelves().any(|s| s.first_release == Some(316)));
    assert_eq!((a.below_floor(), b.below_floor()), (0., 8.25));
    assert_eq!(a.material_cells(), b.material_cells());
}

#[test]
fn pier_cut_is_a_real_sight_line_and_the_later_loss_needs_no_more_energy() {
    let ([idle, chip], pan) = QuarryCut::PAIRS[0];
    let mut g = chamber();
    play(&mut g, idle, pan, 180);
    let mut uncut = g.clone();
    play(&mut g, chip, pan, 200);
    let tool = g.tunnel_cutter().unwrap();
    assert_eq!((tool.gun.cuts, tool.gun.charge_kj), (1, 65.));
    assert!((tool.sight.x + 2.25).abs() < 0.02);
    assert!(g.flexure().unwrap().opened.is_none());
    play(&mut g, chip, pan, 320);
    play(&mut uncut, idle, pan, 320);
    assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, 65.);
    assert_eq!(g.flexure().unwrap().opened, Some(294));
    assert_eq!(uncut.flexure().unwrap().damage, 0);
    assert_eq!(g.material_cells(), uncut.material_cells());
}

fn rupture() -> Siege {
    Siege::new(7, Site::Shock(Hill::Keystone(Floor::Rupture)))
}

#[test]
fn a_cut_loads_two_panels_and_breaking_one_preserves_the_other_window() {
    let mut g = Siege::new(7, Site::Shock(Hill::Keystone(Floor::Divide)));
    let cut = QuarryCut::Roof(50);
    play(&mut g, cut, 0, 240);
    let f = g.flexure().unwrap();
    assert_eq!((f.breach, f.panel_count(), f.handoff), (Some(240), 2, None));
    assert!(f.failures.is_empty());
    play(&mut g, cut, 0, 251);
    assert!(g.flexure().unwrap().latest.is_none());
    play(&mut g, cut, 0, 252);
    let map = g.flexure().unwrap().stress_map().unwrap();
    let [left, right] = map.panels.as_slice() else {
        panic!()
    };
    assert_eq!(left.cells.end, right.cells.start);
    assert_eq!(left.reactions[1].y, 0.);
    assert_eq!(left.reactions[2].y, 0.);
    assert_eq!(right.reactions[0].y, 0.);
    assert_eq!(right.cells.len(), 57);
    assert!(left.pressure > 150. && right.pressure > 0.);
    for p in [left, right] {
        let sum = p.reactions.iter().copied().fold(p.weight, |a, b| a + b);
        assert!(sum.x.abs() < 0.001 && (sum.y - p.pressure).abs() < 0.001);
    }
    play(&mut g, cut, 0, 452);
    let f = g.flexure().unwrap();
    let map = f.stress_map().unwrap();
    // A deposit has joined the right panel since the first reading.
    assert_eq!(map.panels[1].cells.len(), 58);
    assert_eq!(map.panels[0].damage, 6);
    assert_eq!(map.panels[1].damage, 6);
    assert_eq!(map.panels[0].remaining, 16);
    assert_eq!(map.panels[1].remaining, 3);
    play(&mut g, cut, 0, 453);
    let mut denied = g.clone();
    denied.world.terrain.next_fragment = u64::MAX;
    super::super::commit(&mut denied.world);
    let f = denied.flexure().unwrap();
    assert_eq!((f.refused, f.failures.len(), f.panel_count()), (1, 2, 2));
    assert_eq!(denied.material_cells(), g.material_cells());

    play(&mut g, cut, 0, 455);
    let f = g.flexure().unwrap();
    assert_eq!(f.failures[2].tick, 454);
    let map = f.stress_map().unwrap();
    assert_eq!(map.panels.len(), 1);
    assert_eq!(map.panels[0].remaining, 10);
    assert_eq!(map.panels[0].damage, 6);
    play(&mut g, cut, 0, 460);
    let f = g.flexure().unwrap();
    assert_eq!(f.failures[3].tick, 460);
    assert_eq!(f.panel_count(), 1);
    assert_eq!(f.handoff, None);
    play(&mut g, cut, 0, QuarryCut::DIVIDE_TICKS);
    let f = g.flexure().unwrap();
    assert_eq!(f.failures.len(), 7);
    assert_eq!(g.below_floor(), 8.75);
    assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, 39.);
}

#[test]
fn an_unloaded_cantilever_still_carries_its_own_weight() {
    let mut g = Siege::new(7, Site::Shock(Hill::Keystone(Floor::Divide)));
    play(&mut g, QuarryCut::Roof(62), 0, QuarryCut::DIVIDE_TICKS);
    let map = g.flexure().unwrap().stress_map().unwrap();
    let right = &map.panels[1];
    assert_eq!(right.pressure, 0.);
    assert_eq!(right.cells.len(), 7);
    assert!(right.weight.y < -18.);
    assert!((right.reactions[1] + right.weight).length() < 0.001);
    assert!(map.cells[right.peak].stress > 0.);
    assert_eq!(right.remaining, 100);
}

#[test]
fn a_direct_breach_can_leave_two_anchored_sections_without_a_laser() {
    let mut g = Siege::new(7, Site::Shock(Hill::Keystone(Floor::Divide)));
    play(&mut g, QuarryCut::Idle, 18, 240);
    let f = g.flexure().unwrap();
    assert_eq!((f.breach, f.panel_count(), f.handoff), (Some(140), 2, None));
    assert_eq!(f.stress_map().unwrap().panels.len(), 2);
    assert!(f.failures.is_empty());
    assert!(g.shelves().all(|s| s.first_release.is_none()));
    assert_eq!(g.below_floor(), 1.);
    assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, Laser::CAPACITY_KJ);
}

#[test]
fn a_direct_breach_hands_off_without_counting_a_pressure_break() {
    let mut g = rupture();
    play(&mut g, QuarryCut::Idle, 18, 240);
    let f = g.flexure().unwrap();
    assert_eq!(f.handoff, Some(140));
    assert!(f.failures.is_empty() && f.opened.is_none());
    assert_eq!(f.damage, 0);
    assert!(g.shelves().any(|s| s.first_release == Some(151)));
    assert_eq!(g.below_floor(), 7.);
}

#[test]
fn the_surviving_pier_needs_a_fresh_window_before_the_walls_take_the_load() {
    let mut g = rupture();
    let cut = QuarryCut::Short;
    play(&mut g, cut, 0, 296);
    let f = g.flexure().unwrap();
    assert_eq!((f.opened, f.handoff, f.damage), (Some(296), None, 100));
    let initial = f.stress_map().unwrap().cells.len();
    let charge = g.tunnel_cutter().unwrap().gun.charge_kj;
    for t in 297..308 {
        play(&mut g, cut, 0, t);
        let f = g.flexure().unwrap();
        assert!(f.latest.is_none() && f.stress_map().is_none());
        assert_eq!(f.damage, 100);
    }
    play(&mut g, cut, 0, 308);
    let f = g.flexure().unwrap();
    let map = f.stress_map().unwrap();
    assert_eq!(map.cells.len(), initial - 1);
    let lost = f.failures[0].stone.local;
    assert!(map.cells.iter().all(|c| c.local != lost));
    assert_eq!(map.cells[map.peak].local.x, lost.x + 0.5);
    assert!(map.reactions[2].y > 160.);
    play(&mut g, cut, 0, 373);
    let f = g.flexure().unwrap();
    assert_eq!((f.failures.len(), f.handoff), (2, None));
    let map = f.stress_map().unwrap();
    assert_eq!(map.cells.len(), initial - 2);
    assert_eq!(map.reactions[2].y, 0.);
    assert!(map.cells[map.peak].stress > 0.);
    assert!(map.reactions[0].y > 100. && map.reactions[1].y > 80.);

    play(&mut g, cut, 0, QuarryCut::RUPTURE_TICKS);
    let f = g.flexure().unwrap();
    assert_eq!((f.opened, f.handoff, f.damage), (Some(296), Some(429), 300));
    assert_eq!(
        f.failures.iter().map(|b| b.tick).collect::<Vec<_>>(),
        [296, 361, 429]
    );
    assert!(f.failures[0].stone.stress < 0. && f.failures[1].stone.stress < 0.);
    assert!(f.failures[2].stone.stress > 0.);
    assert_eq!(f.latest.unwrap().tick, 429);
    assert!(g.shelves().any(|s| s.first_release == Some(442)));
    assert_eq!(g.below_floor(), 8.);
    assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, charge);
}

#[test]
fn the_last_brace_releases_the_deferred_ledge_only_after_an_admitted_break() {
    let mut g = rupture();
    let cut = QuarryCut::Through;
    play(&mut g, cut, 0, 354);
    let f = g.flexure().unwrap();
    assert_eq!((f.opened, f.handoff), (Some(293), None));
    let damage = f.damage;
    let mut denied = g.clone();
    let before = denied.world.terrain.planets[&0].field.hash();
    denied.world.terrain.next_fragment = u64::MAX;
    super::super::commit(&mut denied.world);
    let f = denied.flexure().unwrap();
    assert_eq!(
        (f.refused, f.damage, f.failures.len(), f.handoff),
        (1, damage, 1, None)
    );
    assert_eq!(denied.world.terrain.planets[&0].field.hash(), before);
    assert_eq!(denied.material_cells(), g.material_cells());

    play(&mut g, cut, 0, 480);
    let f = g.flexure().unwrap();
    assert_eq!((f.handoff, f.damage, f.failures.len()), (Some(355), 200, 2));
    assert!(
        g.shelves()
            .any(|s| s.formed == 355 && s.first_release == Some(369))
    );
    assert!(g.below_floor() > 1.);
}

#[test]
fn the_uncut_roof_can_lose_four_stones_without_a_cave_in() {
    let mut g = rupture();
    play(&mut g, QuarryCut::Idle, 0, QuarryCut::RUPTURE_TICKS);
    let f = g.flexure().unwrap();
    assert_eq!(
        f.failures.iter().map(|b| b.tick).collect::<Vec<_>>(),
        [315, 381, 515, 618]
    );
    assert_eq!((f.handoff, f.refused, f.limited), (Some(618), 0, 0));
    assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, Laser::CAPACITY_KJ);
    assert_eq!(g.below_floor(), 0.25);
}
