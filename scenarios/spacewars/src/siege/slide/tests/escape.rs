use super::*;
use crate::tanks::TankDamageCause;

fn through(run: Escape, stop: u64) -> Siege {
    let mut g = run.start(7);
    let initial = g.material_cells();
    for _ in 0..stop {
        run.step(&mut g);
        assert_eq!(g.material_cells(), initial);
    }
    let d = g.world.terrain_diagnostics();
    assert_eq!(d.rejected_releases, 0);
    assert!(d.issues.is_empty());
    assert_eq!(g.tunnel_cutter().unwrap().gun.cuts, 0);
    assert!(g.traction.as_ref().unwrap().direct);
    g
}

#[test]
fn the_shot_removes_support_and_sustained_compression_retires_the_tank() {
    let control = through(Escape::HoldFire, Escape::TICKS);
    assert!(control.fault().unwrap().falls.is_empty());
    assert!(control.pressure.unwrap().loss.is_none());
    let shot = through(Escape::Park, 400);
    assert_eq!(shot.world.terrain_cannon_hits(), 1);
    let fall = &shot.fault().unwrap().falls[0];
    assert_eq!(fall.tick, 67);
    assert!((fall.tonnes - 474.5).abs() < 0.001);
    assert_eq!(shot.runout().unwrap().first.unwrap().tick, 348);
    assert!(shot.clearance().is_none());
    let p = shot.pressure.unwrap();
    assert_eq!(p.first_yield, Some(365));
    assert_eq!(p.loss, Some((392, TankDamageCause::Crush)));
    assert_eq!((p.armor, p.frame), (100., 0.));
    assert_eq!(p.impact_kj, 0.);
    assert!((p.steady_kj - 1280.).abs() < 0.001);
}

#[test]
fn one_more_tick_on_the_brake_changes_a_miss_to_a_glancing_blow() {
    let [early, late, _] = Escape::RUNS[1];
    let a = through(early, Escape::TICKS);
    let b = through(late, Escape::TICKS);
    assert!(a.runout().unwrap().first.is_none());
    assert_eq!(b.runout().unwrap().first.unwrap().tick, 356);
    for g in [a, b] {
        assert!(g.clearance().unwrap().gap() > 0.7);
        assert_eq!(g.pressure.unwrap().frame, 1.);
    }
}

#[test]
fn staying_alive_under_the_rock_is_different_from_getting_clear() {
    let [early, late, _] = Escape::RUNS[2];
    let a = through(early, Escape::TICKS);
    let b = through(late, Escape::TICKS);
    assert_eq!(a.runout().unwrap().first.unwrap().tick, 339);
    assert_eq!(b.runout().unwrap().first.unwrap().tick, 339);
    assert!(a.clearance().unwrap().gap() < 0.);
    assert!((0.49..0.50).contains(&a.pressure.unwrap().frame));
    assert_eq!(
        b.pressure.unwrap().loss,
        Some((346, TankDamageCause::Crush))
    );
}
