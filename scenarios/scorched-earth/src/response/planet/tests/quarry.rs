use super::*;

fn settle(spin: f32, site: Gallery, ticks: usize) -> PlanetTrial {
    let mut t = PlanetTrial::quarry(spin, site);
    let initial = t.audit().unwrap().initial;
    assert_eq!(t.fields().count(), 5);
    assert!(t.block().is_none());
    for _ in 0..ticks {
        t.step();
    }
    assert_eq!(t.audit().unwrap().initial, initial);
    assert_eq!(t.gallery_report().unwrap().damage, 0);
    assert_eq!(t.dust_report().landing_cells, 0);
    t
}

fn cut(t: &mut PlanetTrial) {
    assert!(t.fire((-9_f32).to_radians(), 18.));
    for _ in 0..20 {
        t.step();
    }
    let shot = t.impact().unwrap();
    assert_eq!(shot.target, Target::Crust);
    assert_eq!(shot.report.detached, 1);
    assert!(!shot.report.refused);
    assert!((t.block().unwrap().tonnes - 19.75).abs() < 1e-3);
    assert_eq!(t.gallery_report().unwrap().damage, 0);
    t.audit().unwrap();
}

#[test]
fn bearings_follow_the_moon_and_unload_as_spin_increases() {
    let still = settle(0., Gallery::Standard, 90);
    let turning = settle(0.24, Gallery::Standard, 90);
    let fast = settle(0.45, Gallery::Standard, 90);
    let load = |t: &PlanetTrial| t.gallery_report().unwrap().force_kn;
    assert!(load(&still) > load(&turning) && load(&turning) > load(&fast));
}

#[test]
fn the_underside_can_still_carry_and_split() {
    let mut inverted = settle(-0.24, Gallery::Standard, 785);
    let p = inverted.pose();
    let r = inverted.gallery_report().unwrap();
    assert_eq!(r.depth, 3);
    assert!(
        r.paths
            .iter()
            .all(|l| l.point[1] < p.position.y && l.tonnes >= 0.)
    );
    cut(&mut inverted);
    for _ in 20..310 {
        inverted.step();
    }
    let r = inverted.gallery_report().unwrap();
    assert!(r.split > r.cracked && r.cracked > 785);
    assert!(!r.refused);
    inverted.audit().unwrap();
}

#[test]
fn moving_stone_can_punch_through_before_static_wear() {
    let mut t = settle(0.24, Gallery::Standard, 90);
    cut(&mut t);
    for _ in 20..120 {
        t.step();
    }
    let r = t.gallery_report().unwrap();
    assert!(r.chipped > 110 && t.dust_report().landing_cells > 0);
    assert_eq!(r.impact_breaks, 2);
    assert_eq!((r.damage, r.breaks), (0, 0));
    assert!(!r.refused);
    assert!(t.block().unwrap().position.length() < 9.);
    t.audit().unwrap();
}

#[test]
fn bending_can_split_both_decks_before_the_next_hard_collision() {
    let mut t = settle(-0.24, Gallery::Standard, 90);
    cut(&mut t);
    for _ in 20..180 {
        t.step();
    }
    let r = t.gallery_report().unwrap();
    assert_eq!((r.depth, r.damage), (4, 0));
    assert!(r.force_kn > 370. && r.ratio > 1.);
    for _ in 180..390 {
        t.step();
    }
    let r = t.gallery_report().unwrap();
    assert_eq!((r.breaks, r.impact_breaks), (2, 0));
    assert!(r.cracked > 270 && r.split > r.cracked && !r.refused);
    assert_eq!(t.dust_report().landing_cells, 0);
    t.audit().unwrap();
}

#[test]
fn a_faster_turn_carries_the_block_through_inversion_and_packs_dust() {
    let mut t = settle(0.45, Gallery::Standard, 90);
    cut(&mut t);
    for i in 21..=600 {
        t.step();
        if i == 330 || i == 600 {
            let r = t.gallery_report().unwrap();
            assert_eq!((r.damage, r.impact_breaks, r.depth), (0, 0, 4));
            assert!(!r.refused && (328.0..332.0).contains(&r.force_kn));
            if i == 330 {
                assert!(t.block().unwrap().position.y < -12.);
            }
            t.audit().unwrap();
        }
    }
    assert!(t.deposits().count() > 0);
}

#[test]
fn a_turning_arm_can_kick_a_bound_block_past_escape_speed() {
    for spin in [0.82, -0.82] {
        let mut t = settle(spin, Gallery::Raised, 90);
        cut(&mut t);
        let mut caught = false;
        let mut farthest = 0_f32;
        for i in 21..=720 {
            t.step();
            let b = t.block().unwrap();
            let r = b.position.length();
            farthest = farthest.max(r);
            if i == 120 {
                assert!(b.velocity.length() < 13. && !b.escaping());
            }
            if (120..180).contains(&i) {
                caught |= t
                    .world
                    .collider_ids()
                    .filter(|id| id.entity == b.id)
                    .any(|id| {
                        t.world.surface_contacts(id).any(|c| {
                            c.collider.entity == GROUND && local(t.pose(), c.position).y > 19.
                        })
                    });
            }
        }
        let b = t.block().unwrap();
        if spin > 0. {
            assert!(!caught && !b.escaping());
            assert!(farthest > 26. && b.position.length() < 19.);
        } else {
            assert!(caught && b.escaping());
            assert!(b.position.length() > 100.);
        }
        assert_eq!(t.gallery_report().unwrap().damage, 0);
        t.audit().unwrap();
    }
}

#[test]
fn one_degree_changes_the_supports_after_the_same_loaded_turn() {
    for aim in [29_f32, 30.] {
        let mut t = settle(0.45, Gallery::Standard, 90);
        cut(&mut t);
        for _ in 20..720 {
            t.step();
        }
        assert_eq!(t.gallery_report().unwrap().damage, 0);
        assert_eq!(t.deposits().count(), 1);
        let id = t.block().unwrap().id;
        assert!(t.fire(aim.to_radians(), 28.));
        for _ in 0..420 {
            t.step();
        }
        let hit = t.impact().unwrap();
        let block = t.block().unwrap();
        let r = t.gallery_report().unwrap();
        assert_eq!(hit.target, Target::Fragment);
        assert!(!hit.report.refused && !r.refused);
        assert_eq!(block.id, id);
        assert!((block.tonnes - 19.75).abs() < 1e-3);
        if aim == 29. {
            assert_eq!(hit.report.released, 7);
            assert_eq!(r.breaks, 1);
            assert!(r.cracked > 810 && r.split > r.cracked);
            assert!(block.position.length() < 7.);
        } else {
            assert_eq!(hit.report.released, 9);
            assert_eq!(r.damage, 0);
            assert!(block.position.length() > 12.);
        }
        t.audit().unwrap();
    }
}
