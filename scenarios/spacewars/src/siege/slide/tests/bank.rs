use super::*;

const DEEP: Slope = Slope::Bank(Bank::Deep);

#[test]
fn the_bank_starts_clear_and_stops_short_without_a_release() {
    let dry = SlideTrial::Cut(0).start(7, Slope::Bank(Bank::Empty));
    let fresh = SlideTrial::Cut(0).start(7, DEEP);
    assert_eq!(fresh.material_cells(), dry.material_cells() + 82);
    let clods = &fresh.flow.as_ref().unwrap().loose;
    for (i, c) in clods.iter().enumerate() {
        assert!(c.at.x < Flow::GAUGE);
        assert!(clods[..i].iter().all(|q| c.at.distance_to(q.at) > 0.5));
    }
    // One clod in the untouched bank rolls past the gauge before it
    // packs. A gauge crossing alone cannot establish a tank strike.
    for (n, arrival, peak) in [(0, Some(166), 1), (76, None, 0)] {
        let g = through(SlideTrial::Cut(n), DEEP, 600);
        let f = g.flow.as_ref().unwrap();
        assert!(g.fault().unwrap().falls.is_empty());
        assert_eq!((f.strike, f.arrival, f.touch), (None, arrival, None));
        assert_eq!((f.peak, f.blocked_ticks), (peak, 0));
        assert_eq!(f.loose.len() + f.packed.len(), f.initial());
    }
}

#[test]
fn clods_reach_the_tank_without_a_direct_rock_hit() {
    let run = SlideTrial::Cut(77);
    let g = through(run, DEEP, 600);
    let f = g.flow.as_ref().unwrap();
    assert_eq!(
        (f.strike, f.arrival, f.touch),
        (Some(199), Some(219), Some(225))
    );
    assert_eq!(f.obstructed, Some(227));
    assert_eq!((f.loose.len(), f.beyond, f.above), (82, 11, 5));
    assert!(g.rockfall().unwrap().clod && g.rockfall().unwrap().buried > 2.7);
    assert!(g.runout().unwrap().first.is_none());

    let shallow = through(run, Slope::Bank(Bank::Shallow), 300);
    let f = shallow.flow.as_ref().unwrap();
    assert_eq!((f.initial(), f.touch), (67, Some(226)));
    assert_eq!(shallow.runout().unwrap().first.unwrap().tick, 286);
    let empty = through(run, Slope::Bank(Bank::Empty), 300);
    assert!(empty.flow.as_ref().unwrap().touch.is_none());
    assert_eq!(empty.runout().unwrap().first.unwrap().tick, 271);
}

#[test]
fn tank_cutter_clears_two_actual_grains_and_the_sight_updates_after_the_cut() {
    let run = SlideTrial::Clear(40);
    let mut g = through(run, DEEP, 298);
    let cells = g.material_cells();
    let dust = g.dust().packets;
    for tick in 299..=320 {
        run.step(&mut g);
        let count = if tick < 319 { 1 } else { 2 };
        let obstacle = g.rockfall().unwrap();
        assert_eq!(obstacle.clods_cut, count);
        assert_eq!(obstacle.clod, tick < 320);
        assert_eq!(g.flow.as_ref().unwrap().loose.len(), 82 - count as usize);
        assert_eq!(g.dust().packets, dust + 16 * count as usize);
        assert_eq!(g.material_cells(), cells);
    }
    let laser = &g.lasers().unwrap()[1];
    assert_eq!((laser.cuts, laser.charge_kj), (2, 52.));
    laser.audit().unwrap();
}

#[test]
fn packed_ground_excludes_material_attached_to_the_boulder() {
    let g = through(SlideTrial::Drive(220), DEEP, 600);
    let f = g.flow.as_ref().unwrap();
    let on_rock = g
        .world
        .terrain_fragments()
        .flat_map(|r| r.terrain.cells())
        .filter(|c| c.material == MaterialId(2))
        .count();
    assert_eq!((f.loose.len(), f.packed.len(), on_rock), (55, 26, 1));
    let field = g.world.planet_terrain(0).unwrap();
    for &at in &f.packed {
        assert_eq!(
            field
                .cell(field.local_to_cell(at).unwrap())
                .unwrap()
                .material,
            MaterialId(2)
        );
    }
    assert!(f.beyond == 0 && f.peak > 0);
    let late = through(SlideTrial::Drive(250), DEEP, 600);
    let f = late.flow.as_ref().unwrap();
    assert_eq!(f.above, 3);
    assert!(f.loose.iter().any(|c| c.at.x > SlideTrial::LINE));
}
