use super::*;

mod bank;
mod chain;
mod escape;
mod second;

fn through(run: SlideTrial, slope: Slope, ticks: u64) -> Siege {
    let mut g = run.start(7, slope);
    let initial = g.material_cells();
    for _ in 0..ticks {
        run.step(&mut g);
        assert_eq!(initial, g.material_cells());
        if let Some(h) = g
            .landings()
            .unwrap()
            .last
            .as_ref()
            .filter(|h| h.tick == g.tick())
        {
            let b = g.shatter().unwrap().latest.as_ref().unwrap();
            assert_eq!(b.tick, h.tick);
            assert_eq!(b.work + h.impact.work, h.contact.loss);
            assert!((b.mass - b.pieces.iter().sum::<f32>()).abs() < 0.001);
            assert!(b.fracture + b.kinetic <= b.work + 0.001);
        }
    }
    let d = g.world.terrain_diagnostics();
    assert!(d.issues.is_empty());
    let l = g.landings().unwrap();
    let b = g.shatter().unwrap();
    assert_eq!(
        (
            d.rejected_releases,
            l.stale,
            b.stale,
            b.refused,
            g.fault().unwrap().refused
        ),
        (0, 0, 0, 0, 0)
    );
    g.tunnel_cutter().unwrap().gun.audit().unwrap();
    g
}

#[test]
fn one_last_pulse_can_start_a_slide_after_switch_off() {
    let held = through(SlideTrial::Cut(76), Slope::Steps, SlideTrial::TICKS);
    assert_eq!(held.tunnel_cutter().unwrap().gun.cuts, 3);
    assert!(held.fault().unwrap().cracks.is_empty());
    assert_eq!(held.landings().unwrap().count, 0);
    let g = through(SlideTrial::Cut(77), Slope::Steps, 108);
    let f = g.fault().unwrap();
    assert!(g.tunnel_cutter().unwrap().gun.beam.is_none());
    assert_eq!(g.tunnel_cutter().unwrap().gun.cuts, 3);
    assert_eq!((f.cracks.len(), f.cracks[0].tick), (2, 107));
    assert_eq!(
        (f.falls.len(), f.falls[0].tick, f.falls[0].tonnes),
        (1, 108, 23.5)
    );
    assert!(g.runout().unwrap().stages.is_empty());
}

#[test]
fn the_second_shelf_hits_the_tank_before_the_summit() {
    let g = through(SlideTrial::Cut(77), Slope::Steps, SlideTrial::TICKS);
    let r = g.runout().unwrap();
    let [upper, lower] = r.stages.as_slice() else {
        panic!("expected two releases")
    };
    assert_eq!(
        (upper.tick, upper.incoming, upper.tonnes),
        (165, 23.5, 4.75)
    );
    assert_eq!(
        (lower.tick, lower.incoming, lower.tonnes),
        (203, upper.tonnes, 2.5)
    );
    assert!(upper.point.x < lower.point.x && upper.point.y > lower.point.y);
    assert_eq!(g.landings().unwrap().detached, upper.total + lower.total);
    let first = r.first.unwrap();
    let largest = r.strongest.unwrap();
    assert_eq!(
        (first.tick, first.depth, first.tonnes),
        (283, 2, lower.tonnes)
    );
    assert_eq!(
        (largest.tick, largest.depth, largest.tonnes),
        (335, 0, 23.25)
    );
    assert!(largest.impulse > first.impulse && first.impulse > 0.);
    assert!(g.world.tank_snapshot(g.tank).is_some());
}

#[test]
fn a_different_profile_can_arrest_the_same_release() {
    let g = through(SlideTrial::Cut(77), Slope::Catch, SlideTrial::TICKS);
    assert_eq!(g.fault().unwrap().falls[0].tonnes, 23.5);
    assert!(g.landings().unwrap().opened > 0 && g.shatter().unwrap().splits > 0);
    let r = g.runout().unwrap();
    assert!(r.stages.is_empty() && r.first.is_none());
}

#[test]
fn ordinary_drive_can_clear_both_direct_hits() {
    let g = through(SlideTrial::Drive(210), Slope::Steps, SlideTrial::TICKS);
    assert_eq!(g.runout().unwrap().stages.len(), 2);
    assert!(g.runout().unwrap().first.is_none());
    let tank = g.world.tank_snapshot(g.tank).unwrap();
    assert!(g.local(tank.assembly.chassis.position).x >= SlideTrial::LINE);
}

#[test]
fn secondary_splits_inherit_the_source_without_counting_new_rock() {
    let mut r = Runout::default();
    r.depths.insert(1, 2);
    r.inherit(1, true, [3, 4].into_iter());
    r.inherit(4, false, [5, 6].into_iter());
    assert_eq!(r.depths, BTreeMap::from([(1, 2), (3, 2), (5, 2), (6, 2)]));
    assert!(r.stages.is_empty());
}
