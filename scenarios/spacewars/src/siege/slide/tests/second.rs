use super::*;

fn advance(g: &mut Siege, run: SecondStrike, stop: u64) {
    let total = g.material_cells();
    while g.tick() < stop {
        run.step(g);
        let bank = g.flow.as_deref().unwrap();
        assert_eq!(bank.accounted_packets(), bank.initial_packets());
        assert_eq!(g.material_cells(), total);
        let impact = g.impact().unwrap();
        assert!(!impact.refused);
        assert!(impact.fracture + impact.kinetic <= impact.work + 0.001);
    }
    let d = g.world.terrain_diagnostics();
    assert_eq!(d.rejected_releases, 0);
    assert!(d.issues.is_empty());
}

#[test]
fn shell_lifts_packed_fill_as_clods_packets_and_solid_pieces() {
    let [control, shot, _] = SecondStrike::RUNS[0];
    let mut g = shot.start(7);
    advance(&mut g, shot, shot.trigger() - 1);
    let mut uncut = g.clone();
    advance(&mut uncut, control, 811);
    assert_eq!(uncut.world.terrain_cannon_hits(), 0);
    assert_eq!(uncut.flow.as_ref().unwrap().packed.len(), 27);
    advance(&mut g, shot, 810);
    assert_eq!(g.world.terrain_cannon_hits(), 1);
    assert!(g.impact().unwrap().excavated.is_none());
    let before = g.flow.as_deref().unwrap().clone();
    advance(&mut g, shot, 811);
    let cut = g.impact().unwrap().excavated.as_deref().unwrap();
    assert_eq!(cut.tick, 811);
    assert_eq!((cut.coarse.len(), cut.fine.len(), cut.detached), (12, 9, 3));
    let f = g.flow.as_deref().unwrap();
    for at in cut.coarse.iter().chain(&cut.fine) {
        assert!(before.packed.contains(at) && !f.packed.contains(at));
    }
    assert_eq!(before.packed.len() - f.packed.len(), cut.cells());
    assert_eq!(f.loose.len() - before.loose.len(), 12);
    assert_eq!(f.fines.len(), 144);
    assert_eq!(f.on_rocks - before.on_rocks, 3);
    assert!(f.reformed.is_empty());
    advance(&mut g, shot, 960);
    assert!(g.landings().unwrap().count > uncut.landings().unwrap().count);
    assert!(g.flow.as_ref().unwrap().fines.iter().any(|v| v.y > 37.));
}

#[test]
fn the_same_aim_at_a_second_trigger_reopens_seven_new_ground_sites() {
    let [hold, shot, lower] = SecondStrike::RUNS[2];
    let mut g = shot.start(7);
    advance(&mut g, shot, 812);
    let f = g.flow.as_ref().unwrap();
    let first = g.impact().unwrap().excavated.as_ref().unwrap();
    assert_eq!((first.tick, first.cells(), f.packed.len()), (812, 15, 12));
    let floor = f.packed.clone();
    advance(&mut g, shot, 1146);
    let f = g.flow.as_ref().unwrap();
    let filled = f.reformed.clone();
    assert_eq!((filled.len(), f.packed.len()), (13, 25));
    assert!(
        filled
            .iter()
            .all(|at| f.packed.contains(at) && !floor.contains(at))
    );
    for (run, hits, packed, tick, reopened) in [
        (hold, 1, 25, 812, 0),
        (shot, 2, 14, 1281, 7),
        (lower, 2, 14, 1278, 8),
    ] {
        let mut branch = g.clone();
        advance(&mut branch, run, 1300);
        let f = branch.flow.as_ref().unwrap();
        assert_eq!(branch.world.terrain_cannon_hits(), hits);
        assert_eq!((f.packed.len(), f.reopened), (packed, reopened));
        let cut = branch.impact().unwrap().excavated.as_ref().unwrap();
        assert_eq!(cut.tick, tick);
        if run.fire {
            assert_eq!(
                filled.iter().filter(|at| !f.packed.contains(at)).count(),
                reopened
            );
        }
    }
}

#[test]
fn the_same_summit_turns_in_opposite_directions_with_and_without_the_lob() {
    let [control, shot, _] = SecondStrike::RUNS[1];
    let mut g = shot.start(7);
    advance(&mut g, shot, shot.trigger() - 1);
    let rock = |s: &Siege| s.flow.as_ref().unwrap().summit.unwrap();
    let start = rock(&g);
    let mut uncut = g.clone();
    advance(&mut uncut, control, SecondStrike::TICKS);
    advance(&mut g, shot, SecondStrike::TICKS);
    let (left, right) = (rock(&uncut), rock(&g));
    for r in [left, right] {
        assert_eq!((r.id, r.tonnes), (start.id, 23.25));
    }
    assert!(left.angle > start.angle && right.angle < start.angle);
    assert!(right.at.x - left.at.x > 0.5);
    assert!(g.runout().unwrap().first.is_none());
}
