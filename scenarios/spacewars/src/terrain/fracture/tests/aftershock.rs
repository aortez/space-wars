use super::*;
use crate::siege::Hill;

fn hill(site: Hill) -> Siege {
    Siege::new(7, Site::Shock(site))
}

#[test]
fn the_same_blast_can_leave_a_roof_which_then_breaks_under_its_own_weight() {
    let mut fixed = hill(Hill::Bank);
    let mut live = hill(Hill::Overhang);
    let initial = fixed.material_cells();
    for g in [&mut fixed, &mut live] {
        advance(g, false, 64);
        assert!(g.roof().is_none());
        assert_eq!(g.world.terrain_fragments().count(), 0);
    }
    assert_eq!(
        fixed.world.planet_terrain(0).unwrap().hash(),
        live.world.planet_terrain(0).unwrap().hash()
    );
    for g in [&mut fixed, &mut live] {
        advance(g, false, 65);
        assert_eq!(g.impact().unwrap().detached_tonnes, 0.25);
        assert_eq!(g.wave().unwrap().failures.len(), 19);
        assert_eq!(g.detached_tonnes(), 0.25);
        check(g, initial);
    }
    assert_eq!(fixed.impact().unwrap().work, live.impact().unwrap().work);
    let roof = live.roof().unwrap();
    assert_eq!(roof.attached, 28.25);
    assert_eq!(roof.report.joints.len(), 5);
    assert_eq!(roof.report.formed, 65);
    assert_eq!(roof.report.length, 9.5);
    // Partial bearing on the left, connected lips at the crater on the right.
    let root = &roof.report.joints[0];
    assert_eq!(root.height, 1.5);
    assert!(root.face < 1. && root.face > 0.7);
    assert!((root.face.powi(3) - root.integrity).abs() < 1e-5);
    assert!(roof.report.first_crack.is_none());
    advance(&mut live, false, 72);
    let roof = live.roof().unwrap();
    assert_eq!(roof.report.first_crack, Some(72));
    assert!(roof.report.joints[0].load > 1.);
    assert!(roof.report.sag > 0.15);
    assert_eq!(roof.attached, 28.25);
    advance(&mut live, false, 76);
    let roof = live.roof().unwrap();
    assert_eq!(roof.report.first_release, Some(76));
    assert_eq!(roof.attached, 0.);
    assert!(roof.report.max_sag > 0.35);
    assert!(roof.report.joints[0].work_kj > 0.);
    for g in [&mut fixed, &mut live] {
        advance(g, false, 180);
        assert_eq!(g.world.terrain_cannon_hits(), 1);
        check(g, initial);
    }
    assert!(fixed.roof().is_none());
    assert!(fixed.marked().all(|p| p.y > 40.7));
    assert!(live.marked().any(|p| p.y < 40.));
}

#[test]
fn changing_the_pier_by_one_cell_moves_the_contact_and_delays_failure() {
    let mut west = hill(Hill::WestPier);
    let mut east = hill(Hill::EastPier);
    let initial = west.material_cells();
    for g in [&mut west, &mut east] {
        advance(g, false, 120);
        let r = g.roof().unwrap();
        assert_eq!(r.report.discovered_tonnes, 28.25);
        assert!(r.brace.unwrap().impulse > 1.);
        assert!(r.report.first_break.is_none());
        check(g, initial);
    }
    let contact = |g: &Siege| g.roof().unwrap().brace.unwrap().local.x;
    assert!((contact(&east) - contact(&west) - 0.5).abs() < 0.05);
    assert!(west.roof().unwrap().report.first_crack.is_some());
    assert!(east.roof().unwrap().report.first_crack.is_none());
    for g in [&mut west, &mut east] {
        advance(g, false, 180);
    }
    assert_eq!(west.roof().unwrap().report.first_release, Some(129));
    assert_eq!(east.roof().unwrap().attached, 28.25);
    advance(&mut east, false, 256);
    let s = east.roof().unwrap().report;
    assert_eq!(s.first_crack, Some(250));
    assert_eq!(s.first_release, Some(256));
    check(&west, initial);
    check(&east, initial);
}

#[test]
fn the_second_hit_can_separate_the_tip_before_the_bank_gives_way() {
    let mut holds = hill(Hill::Salvo);
    let initial = holds.material_cells();
    advance(&mut holds, false, 76);
    let mut breaks = holds.clone();
    advance(&mut holds, false, 191);
    advance(&mut breaks, true, 191);
    let r = breaks.roof().unwrap();
    assert_eq!(r.report.first_release, Some(191));
    assert!(r.report.joints[0].broken.is_none());
    assert_eq!(r.attached, 19.75);
    for (g, reply) in [(&mut holds, false), (&mut breaks, true)] {
        advance(g, reply, 360);
        assert_eq!(g.world.terrain_cannon_hits(), 2);
        assert_eq!(g.impact().unwrap().detached_tonnes, 0.25);
        assert_eq!(g.shelves().count(), 1);
        check(g, initial);
    }
    assert_eq!(holds.roof().unwrap().attached, 26.25);
    assert_eq!(breaks.roof().unwrap().report.joints[0].broken, Some(203));
    assert_eq!(breaks.roof().unwrap().attached, 0.);
}

#[test]
fn rock_already_freed_by_the_pulse_gets_no_springs() {
    let mut g = hill(Hill::Overhang);
    let initial = g.material_cells();
    for t in 1..=120 {
        g.step(Default::default(), Hill::input(11, t));
    }
    assert_eq!(g.impact().unwrap().detached_tonnes, 28.25);
    assert!(g.roof().is_none());
    check(&g, initial);
}

#[test]
fn refusing_the_panel_partition_keeps_the_post_impact_shape_and_grains() {
    let mut g = hill(Hill::Overhang);
    let initial = g.material_cells();
    let survey = g.world.terrain.fracture.as_mut().unwrap().survey.take();
    advance(&mut g, false, 65);
    let before = g.world.planet_terrain(0).unwrap().hash();
    let count = g.world.terrain_fragments().count();
    g.world.terrain.fracture.as_mut().unwrap().survey = survey;
    g.world.terrain.next_fragment = u64::MAX;
    shelf::advance(&mut g.world, 65);
    assert!(g.roof().is_none());
    assert_eq!(g.world.planet_terrain(0).unwrap().hash(), before);
    assert_eq!(g.world.terrain_fragments().count(), count);
    assert_eq!(g.world.terrain_diagnostics().rejected_releases, 1);
    check(&g, initial);
}
