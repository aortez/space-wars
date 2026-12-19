use super::*;
use Outcrop::*;

fn follow(s: &mut ScorchedState, ticks: usize, shot: bool) {
    let total = s.audit().unwrap().initial;
    for t in 0..ticks {
        step(s, shot && t == 0, 0.);
        let r = s.fault_report().unwrap();
        assert!(!r.refused && !s.response_report().unwrap().refused);
        assert!(r.spent <= r.reserved + 0.001 && r.reserved <= r.input);
        assert!((r.spent + r.pending + r.dissipated - r.reserved).abs() < 0.001);
        if t % 15 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    s.audit().unwrap();
}

fn blast(kind: Outcrop, ticks: usize) -> ScorchedState {
    let mut s = ready(Landscape::Faults(kind));
    follow(&mut s, ticks, true);
    s
}

#[test]
fn mirrored_seams_steer_the_same_hit_and_leave_different_masses() {
    let mut matched = None;
    for (kind, trend, mass) in [(Right, 1., 51.), (Left, -1., 43.5), (Plain, 0., 47.25)] {
        let mut s = ready(Landscape::Faults(kind));
        first_hit(&mut s);
        let report = s.response_report().unwrap();
        let f = s.fault_report().unwrap();
        let hit = (s.impact_events()[0].point, report.work);
        assert_eq!(*matched.get_or_insert(hit), hit);
        assert!(report.fracture + report.kinetic + f.reserved <= report.work);
        assert!(f.steps.is_empty() && f.release == 0 && f.pending > 0.);
        follow(&mut s, 18, false);
        let r = s.fault_report().unwrap();
        assert!(r.scatter_kj > 0. && r.spent >= r.scatter_kj);
        assert!(r.release > r.hit + 4 && r.active == 0);
        assert!((r.released_tonnes - mass).abs() < 0.001);
        assert!(r.steps.windows(2).all(|p| p[1].y > p[0].y
            && (p[1].x - p[0].x).abs() <= CELL_SIZE
            && (p[1].x - p[0].x) * trend >= 0.));
        if trend != 0. {
            assert!(
                r.steps
                    .iter()
                    .all(|j| j.material == crate::response::seam::CLAY)
            );
            assert!((r.steps.last().unwrap().x - r.steps[0].x) * trend > 1.);
        }
        let pieces = s.fault_pieces().collect::<Vec<_>>();
        assert_eq!(pieces.len(), 1);
        assert!((pieces[0].0 - mass).abs() < 0.001);
    }
}

#[test]
fn arrested_tip_is_stable_and_shares_the_next_impacts_reserve() {
    let mut s = blast(Band, 99);
    let r = s.fault_report().unwrap();
    let tip = r.steps.last().unwrap().clone();
    assert!(!tip.removed && r.release == 0 && r.pending == 0.);
    let mut quiet = s.clone();
    follow(&mut quiet, 210, false);
    assert_eq!(quiet.fault_report().unwrap().count, r.count);
    assert_eq!(quiet.fault_report().unwrap().release, 0);
    follow(&mut s, 100, true);
    let f = s.fault_report().unwrap();
    let reopened = f.steps.iter().find(|j| j.branch).unwrap();
    assert_eq!((reopened.x, reopened.y), (tip.x, tip.y));
    assert!(reopened.removed && f.release > reopened.tick);
    assert!(
        f.steps
            .iter()
            .any(|j| j.tick == reopened.tick && !j.branch && j.x != tip.x)
    );
    assert!(
        f.branch_kj > 0.
            && f.steps
                .iter()
                .filter(|j| j.branch)
                .map(|j| j.spent)
                .sum::<f32>()
                <= f.branch_kj
    );
    assert!(f.released_tonnes > 40.);
}

#[test]
fn the_falling_wedge_splits_on_a_spur_and_replays_mid_crack() {
    let mut s = blast(Tooth, 119);
    let f = s.fault_report().unwrap();
    assert!(f.landing > f.release && f.split == 0 && f.pending > 0.);
    let mut replay = s.clone();
    for scene in [&mut s, &mut replay] {
        follow(scene, 150, false);
        let f = scene.fault_report().unwrap();
        assert!(f.split > f.landing && f.split_tonnes > 10.);
        assert!(scene.fault_pieces().filter(|(m, _, _)| *m > 10.).count() >= 2);
    }
    assert_eq!(s.observation_hash(), replay.observation_hash());
    let flat = blast(Flat, 269);
    let control = flat.fault_report().unwrap();
    assert_eq!(
        control.released_tonnes,
        s.fault_report().unwrap().released_tonnes
    );
    assert_eq!(control.split, 0);
}

#[test]
fn refusal_before_the_next_step_leaves_material_and_crack_work_untouched() {
    let mut s = ready(Landscape::Faults(Right));
    first_hit(&mut s);
    let before = s.terrain[0].terrain.hash();
    s.next_id = s.placement.material_ids_end();
    step(&mut s, false, 0.);
    let f = s.fault_report().unwrap();
    assert!(f.refused && f.steps.is_empty());
    assert_eq!(f.spent, 0.);
    assert_eq!(f.reserved, f.dissipated);
    assert_eq!(s.terrain[0].terrain.hash(), before);
    s.audit().unwrap();
}

#[test]
fn changing_rock_or_resetting_clears_all_fronts() {
    let mut s = blast(Right, 42);
    assert!(s.fault_report().unwrap().active > 0);
    for kind in [Left, Plain, Band, Tooth, Flat, Lens, Right] {
        s.command(Command::Strength);
        s.command(Command::Reset);
        let f = s.fault_report().unwrap();
        assert_eq!(f.kind, kind);
        assert_eq!((f.count, f.active, f.reserved), (0, 0, 0.));
        assert!(!s.lasers().unwrap()[0].enabled);
        s.audit().unwrap();
    }
    s.command(Command::Demo);
    assert!(s.fault_report().is_none());
}

#[test]
fn two_shells_can_leave_separate_notches_without_reopening_either() {
    let mut s = ready(Landscape::Faults(Band));
    s.command(Command::PowerDown);
    follow(&mut s, 99, true);
    let first = s.fault_report().unwrap().count as usize;
    follow(&mut s, 110, true);
    let f = s.fault_report().unwrap();
    assert_eq!(s.impacts, 2);
    assert!(first > 0 && f.steps.len() > first);
    assert!(f.steps[first].x > f.steps[first - 1].x + CELL_SIZE);
    assert_eq!((f.branch_kj, f.release, f.active), (0., 0, 0));
}

#[test]
fn moving_the_hit_along_the_ledge_can_buckle_an_armored_tank() {
    let safe = blast(Right, 180);
    let mut heavy = ready(Landscape::Faults(Right));
    heavy.command(Command::PowerDown);
    follow(&mut heavy, 180, true);
    assert!(
        heavy.fault_report().unwrap().released_tonnes
            > safe.fault_report().unwrap().released_tonnes
    );
    assert_eq!(safe.press_report().unwrap().integrity, 1.);
    let r = heavy.press_report().unwrap();
    assert_eq!((r.integrity, r.armor, r.steady_kj), (0., 100., 0.));
    assert!(r.impact_kj > 0.);
    assert_eq!(heavy.tank_summary(1).0, 0.);
}
