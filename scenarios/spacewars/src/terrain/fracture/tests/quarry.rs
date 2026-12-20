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
