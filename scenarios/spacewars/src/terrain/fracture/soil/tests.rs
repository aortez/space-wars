use super::*;
use crate::siege::{Bed, Siege, Site};

fn run(bed: Bed, second: bool, mut inspect: impl FnMut(&Siege)) -> Siege {
    let mut g = Siege::new(7, Site::Soil(bed));
    let cells = g.material_cells();
    for tick in 1..=360 {
        g.step(Default::default(), bed.input(second, tick));
        inspect(&g);
        if tick % 30 == 0 {
            let d = g.world.terrain_diagnostics();
            assert!(d.issues.is_empty(), "{:?}", d.issues);
            assert_eq!(d.rejected_releases, 0);
            assert_eq!(g.material_cells(), cells);
            let soil = g.soil.as_ref().unwrap();
            assert!(soil.kinetic <= soil.work * 0.25 + 0.001);
            let dust = g.dust();
            assert_eq!(soil.cuts as u64, dust.produced_cells);
            assert_eq!(
                dust.packets / PER_CELL + dust.packed_cells as usize,
                soil.cuts as usize
            );
        }
    }
    g
}

#[test]
fn a_pause_tamps_the_launch_patch_before_the_motors_spin() {
    let mut fresh = Siege::new(7, Site::Soil(Bed::Flat));
    for tick in 1..=30 {
        fresh.step(Default::default(), Bed::Flat.input(true, tick));
    }
    let soil = fresh.soil.as_ref().unwrap();
    assert_eq!(soil.work, 0.);
    assert!(soil.patches().filter(|(_, level, _)| *level == 1.).count() >= 2);
    // Same poses and velocities, discard only the accumulated loading.
    let mut tamped = fresh.clone();
    fresh.soil = Some(Soil::default());
    for tick in 31..=120 {
        for g in [&mut fresh, &mut tamped] {
            g.step(Default::default(), Bed::Flat.input(true, tick));
        }
    }
    assert!(fresh.soil.unwrap().cuts >= 1);
    assert_eq!(tamped.soil.as_ref().unwrap().cuts, 0);
    let m = tamped.traction.unwrap();
    assert!(m.travel > 3.);
    assert!(m.slip.into_iter().all(|v| v.is_some_and(|s| s < 0.03)));
}

#[test]
fn same_throttle_clears_the_step_if_the_bed_cannot_yield() {
    let mut solid = Siege::new(7, Site::Soil(Bed::Step));
    let mut loose = solid.clone();
    solid.soil = None;
    for tick in 1..=360 {
        let input = Bed::Step.input(false, tick);
        for g in [&mut solid, &mut loose] {
            g.step(Default::default(), input);
        }
        let a = solid.traction.as_ref().unwrap();
        let b = loose.traction.as_ref().unwrap();
        assert_eq!(a.throttle, b.throttle);
        assert_eq!(a.brake, b.brake);
        if tick <= 2 {
            assert_eq!(a.travel, b.travel);
        }
    }
    assert_eq!(solid.dust().packets, 0);
    assert_eq!(solid.material_cells(), loose.material_cells());
    let hard = solid.traction.unwrap().travel;
    let soft = loose.traction.unwrap().travel;
    eprintln!("Full throttle on the same step. Rigid {hard:.3} m, yielding {soft:.3} m.");
    assert!(hard > 10. && soft < 4.5);
}

#[test]
fn less_throttle_gets_over_the_step_while_full_power_digs() {
    let mut origins = BTreeMap::new();
    let mut backward = 0f32;
    let mut up = 0f32;
    let mut deepest = 0f32;
    let mut travel = 0.;
    let mut first_leg = 0.;
    let fast = run(Bed::Step, false, |g| {
        let soil = g.soil.as_ref().unwrap();
        let dust = &g.world.terrain.fracture.as_ref().unwrap().dust;
        let pos = |p: &engine_rapier::terrain::fines::Packet| {
            g.local(
                g.world
                    .physics
                    .world
                    .motion(p.grain.body())
                    .unwrap()
                    .position,
            )
        };
        if let Some((tick, _, dir)) = soil.last
            && tick == g.elapsed()
        {
            for p in dust.packets.iter().rev().take(PER_CELL) {
                origins.insert(p.grain.id(), (pos(p), dir, tick));
            }
        }
        for p in &dust.packets {
            let (origin, dir, when) = origins[&p.grain.id()];
            if dir < 0. && g.elapsed() - when <= 60 {
                let d = pos(p) - origin;
                backward = backward.max(-d.x);
                up = up.max(d.y);
            }
        }
        for c in soil.open() {
            let top = Bed::Step.surface((c.x * 2.) as i32);
            deepest = deepest.max((top + 1) as f32 * 0.5 - c.y);
        }
        let x = g.traction.as_ref().unwrap().travel;
        match g.elapsed() {
            60 => first_leg = x,
            240 => travel = x,
            300 => travel = x - travel,
            _ => {}
        }
    });
    let gentle = run(Bed::Step, true, |_| {});
    eprintln!(
        "One-second displacement maxima {backward:.3} m back, {up:.3} m up. Deepest open cut {deepest:.2} m. First and last second of full throttle {first_leg:.3} m, {travel:.3} m."
    );
    assert!(backward > 0.5 && up > 0.2 && deepest >= 1.);
    assert!(first_leg > 2. && travel < 0.5);
    assert!(fast.soil.unwrap().cuts >= 8);
    assert_eq!(gentle.soil.unwrap().cuts, 0);
    assert!(fast.traction.unwrap().travel < 4.5);
    assert!(gentle.traction.unwrap().travel > 7.);
}

#[test]
fn reversing_can_break_the_lip_and_loose_grains_can_repack() {
    for (second, reverse) in [(false, 90), (true, 180)] {
        let mut start = 0.;
        let mut cuts = 0;
        let g = run(Bed::Bank, second, |g| {
            let x = g.traction.as_ref().unwrap().travel;
            let count = g.soil.as_ref().unwrap().cuts;
            if g.elapsed() == reverse {
                start = x;
                cuts = count;
            } else if g.elapsed() == reverse + 60 {
                if second {
                    assert!(start - x > 1.2);
                    assert_eq!(count, cuts);
                } else {
                    assert!(start - x < 0.8);
                    assert!(count > cuts);
                }
            }
        });
        if second {
            let soil = g.soil.as_ref().unwrap();
            assert!(g.dust().packed_cells > 0);
            assert!(soil.open().len() < soil.cuts as usize);
        }
    }
}

#[test]
fn exhausted_ids_leave_the_loaded_cell_and_its_mass_in_place() {
    let mut g = Siege::new(7, Site::Soil(Bed::Flat));
    let before = g.world.terrain.planets[&0].field.hash();
    let cells = g.material_cells();
    g.world.terrain.next_fragment = u64::MAX;
    for t in 1..=4 {
        g.step(Default::default(), Bed::Flat.input(false, t));
    }
    assert!(g.world.terrain.rejected_releases > 0);
    assert_eq!(g.world.terrain.planets[&0].field.hash(), before);
    assert_eq!(g.material_cells(), cells);
    assert_eq!(g.dust().packets, 0);
    assert_eq!(g.soil.unwrap().cuts, 0);
}

#[test]
fn reverse_mirrors_the_spray_and_both_directions_respect_the_budget() {
    let mut patch = Patch::default();
    assert_eq!(patch.press(20., 0.1), 0.);
    assert_eq!(patch.press(0., 10.), 0.);
    for work in [0., 1., 6., 100.] {
        let left = eject(-1., work);
        let right = eject(1., work);
        let mut kinetic = 0.;
        for (i, l) in left.into_iter().enumerate() {
            let r = right[(i / DIVISIONS + 1) * DIVISIONS - 1 - i % DIVISIONS];
            assert!((l.x + r.x).abs() < 0.00001 && (l.y - r.y).abs() < 0.00001);
            assert!(l.x <= 0. && l.y >= 0.);
            kinetic += 0.5 * WIDTH * WIDTH * l.length_squared();
        }
        assert!(kinetic <= 0.25 * work + 0.00001);
    }
}
