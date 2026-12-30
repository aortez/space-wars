use super::*;
use Crossing::*;

fn bridge(kind: Crossing) -> ScorchedState {
    ready(Landscape::Crossing(kind))
}

fn drive(s: &mut ScorchedState, from: u64, to: u64, change: u64, reverse: bool) {
    let initial = s.audit().unwrap().initial;
    for tick in from..=to {
        if tick == 260 {
            s.command(Command::Select);
        }
        let throttle = if tick > 260 && tick < change {
            -1.
        } else if reverse && (change..change + 200).contains(&tick) {
            1.
        } else {
            0.
        };
        step(s, tick <= 20, throttle);
        let r = s.crossing_report().unwrap();
        assert!(!r.refused && !s.response_report().unwrap().refused);
        if r.damage > 0 {
            assert!(r.cracked > r.landed);
        }
        if tick % 90 == 0 {
            assert_eq!(s.audit().unwrap().initial, initial);
        }
    }
    s.audit().unwrap();
}

#[test]
fn cutting_the_foot_releases_one_unjointed_spire_and_gravity_turns_it() {
    let mut s = bridge(Upper);
    drive(&mut s, 1, 19, 0, false);
    assert_eq!(s.moving_terrain().count(), 0);
    let mut intact = s.clone();
    for _ in 0..300 {
        step(&mut intact, false, 0.);
    }
    assert_eq!(intact.moving_terrain().count(), 0);
    drive(&mut s, 20, 20, 0, false);
    assert_eq!(s.moving_terrain().count(), 1);
    let (m, c, a) = s.moving_terrain().next().unwrap();
    assert!((m - 32.5).abs() < 0.001 && c.y > 1. && a.abs() < 0.01);
    drive(&mut s, 21, 160, 0, false);
    let r = s.crossing_report().unwrap();
    assert_eq!((r.damage, r.landed, r.borne), (0, 0, 0.));
    assert!(s.moving_terrain().next().unwrap().2 < -0.25);
    drive(&mut s, 161, 350, 0, false);
    let r = s.crossing_report().unwrap();
    assert!(r.landed > 0 && r.right[0] - r.left[0] > 10.);
    assert_eq!(r.peak_load, 0.);
    assert!(s.moving_terrain().next().unwrap().2 < -1.4);
}

#[test]
fn driving_over_the_same_damaged_stone_can_be_safer_than_stopping() {
    let mut moving = bridge(Upper);
    drive(&mut moving, 1, 669, 1060, false);
    let mut parked = moving.clone();
    drive(&mut moving, 670, 1100, 1060, false);
    drive(&mut parked, 670, 1100, 670, false);
    let a = moving.crossing_report().unwrap();
    let b = parked.crossing_report().unwrap();
    assert_eq!(a.loaded, b.loaded);
    assert!(a.peak_load > 32. && a.peak_load < 34. && a.peak > 1.);
    assert!(a.damage > 0 && a.split == 0 && a.borne == 0.);
    assert!(b.cracked > b.loaded && b.split > b.cracked && b.split_tonnes > 10.);
    assert!(position(&moving, 1).x < -11. && position(&moving, 1).y > -9.);
    assert!(position(&parked, 1).y < -13.);
}

#[test]
fn the_material_in_the_waist_changes_failure_under_the_same_load() {
    let mut clay = bridge(Clay);
    let mut hard = bridge(Bedrock);
    let mut stone = bridge(Lower);
    for s in [&mut clay, &mut hard, &mut stone] {
        drive(s, 1, 1100, 1060, false);
        assert_eq!(s.lasers().unwrap()[0].detached_tonnes, 32.5);
    }
    let c = clay.crossing_report().unwrap();
    let h = hard.crossing_report().unwrap();
    let a = stone.crossing_report().unwrap();
    assert_eq!((a.landed, h.landed), (c.landed, c.landed));
    assert!(c.split > c.landed && c.split < a.loaded);
    assert!(a.loaded < a.cracked && a.cracked < a.split);
    assert!(h.peak_load > 32. && h.peak < 1. && h.damage == 0);
    assert!(position(&hard, 1).x < -11.);
    assert!(position(&stone, 1).y < -13.);
}

#[test]
fn backing_away_arrests_one_crack_and_replays_a_later_split() {
    let mut s = bridge(Lower);
    drive(&mut s, 1, 628, 1060, false);
    let mut early = s.clone();
    drive(&mut early, 629, 1100, 629, true);
    let r = early.crossing_report().unwrap();
    assert!(r.damage > 0 && r.damage < 100 && r.split == 0 && r.ratio < 1.);
    drive(&mut s, 629, 700, 630, true);
    assert!(s.crossing_report().unwrap().damage > 0);
    let mut replay = s.clone();
    for state in [&mut s, &mut replay] {
        drive(state, 701, 1100, 630, true);
        assert!(state.crossing_report().unwrap().split > 90 + 830);
        assert!(position(state, 1).x > 8.);
    }
    assert_eq!(s.observation_hash(), replay.observation_hash());
}

#[test]
fn reset_and_material_selection_clear_traffic_and_wear() {
    let mut s = bridge(Upper);
    drive(&mut s, 1, 735, 670, false);
    assert!(s.crossing_report().unwrap().damage > 0);
    for mode in [Lower, Bedrock, Clay, Upper] {
        s.command(Command::Strength);
        s.command(Command::Reset);
        let r = s.crossing_report().unwrap();
        assert_eq!(r.mode, mode);
        assert_eq!((r.landed, r.loaded, r.damage, r.split), (0, 0, 0, 0));
        s.audit().unwrap();
    }
    s.command(Command::Demo);
    assert!(s.crossing_report().is_none());
}

#[test]
fn the_same_split_can_leave_a_driver_on_the_bank_or_in_the_pit() {
    let mut early = bridge(Lower);
    // With the wheels still turning as the slab tips, tick 661 is the
    // last chance to reverse onto the bank. Wait one tick and fall in.
    drive(&mut early, 1, 660, 1060, false);
    let mut late = early.clone();
    drive(&mut early, 661, 1100, 661, true);
    drive(&mut late, 661, 1100, 662, true);
    let a = early.crossing_report().unwrap();
    let b = late.crossing_report().unwrap();
    assert!(a.split > 0 && a.split == b.split);
    assert_eq!(a.damage, b.damage);
    assert!(position(&early, 1).x > 7. && position(&early, 1).y > -8.);
    assert!(position(&late, 1).y < -13.);
}

#[test]
fn a_supported_slab_carries_a_tank_even_with_chips_under_the_bearing() {
    let mut s = bridge(Upper);
    drive(&mut s, 1, 600, 1060, false);
    let report = s.crossing_report().unwrap();
    assert!(s.dust_report().unwrap().landing_cells > 0);
    assert!(report.borne > 32. && report.ratio > 0.5);
    assert!(report.left[0] < report.axis[0] && report.axis[0] < report.right[0]);
}

#[test]
fn refusing_a_cut_preserves_the_last_worn_cell_and_all_its_mass() {
    let mut s = bridge(Upper);
    drive(&mut s, 1, 669, 670, false);
    for _ in 0..170 {
        step(&mut s, false, 0.);
        if s.crossing_report().unwrap().damage == 95 {
            break;
        }
    }
    assert_eq!(s.crossing_report().unwrap().damage, 95);
    let before = s.terrain[1].terrain.hash();
    s.next_id = s.placement.material_ids_end();
    for _ in 0..20 {
        step(&mut s, false, 0.);
        if s.crossing_report().unwrap().refused {
            break;
        }
    }
    let stopped = s.crossing_report().unwrap();
    assert!(stopped.refused && stopped.shed == 0 && stopped.split == 0);
    assert_eq!(stopped.damage, 95);
    assert_eq!(s.terrain[1].terrain.hash(), before);
    s.audit().unwrap();
}
