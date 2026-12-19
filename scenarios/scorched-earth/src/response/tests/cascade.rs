use super::*;

fn run(s: &mut ScorchedState, ticks: u32, fire: bool) {
    for _ in 0..ticks {
        step(s, fire, 0.);
    }
    s.audit().unwrap();
}

#[test]
fn switches_restart_the_trial_without_leaking_into_quarry() {
    let mut s = ready(Landscape::Quarry);
    s.command(Command::Demo);
    for mode in [
        CascadeMode::Both,
        CascadeMode::Impact,
        CascadeMode::Weight,
        CascadeMode::Off,
    ] {
        assert_eq!(s.cascade_report().unwrap().mode, mode);
        assert!(!s.support_report().unwrap().on_top);
        step(&mut s, true, 0.);
        s.command(Command::Reset);
        assert_eq!(s.cascade_report().unwrap().mode, mode);
        assert_eq!(s.tick, 0);
        s.command(Command::Strength);
    }
    assert_eq!(s.cascade_report().unwrap().mode, CascadeMode::Both);
    run(&mut s, 180, false);
    assert_eq!(s.cascade_report().unwrap().hits, 0);
    let stable = s.support_report().unwrap();
    assert!(stable.ratio < 1. && stable.damage == 0);
    s.command(Command::Quarry);
    assert!(s.cascade_report().is_none() && s.support_report().is_none());
}

#[test]
fn the_same_fall_can_shatter_the_shelf_overload_it_later_or_leave_it_standing() {
    let mut s = ready(Landscape::Cascade);
    let total = s.audit().unwrap().initial;
    run(&mut s, 30, true);
    run(&mut s, 321, false);
    assert_eq!(s.cascade_report().unwrap().hits, 0);
    assert_eq!(s.support_report().unwrap().detached_tonnes, 55.);
    // Fork immediately before the same physical contact. No time or pose
    // injection, and no second pulse from the parked slab.
    let mut control = s.clone();
    control
        .response
        .as_mut()
        .unwrap()
        .cascade
        .as_mut()
        .unwrap()
        .mode = CascadeMode::Off;
    let mut weight = s.clone();
    weight
        .response
        .as_mut()
        .unwrap()
        .cascade
        .as_mut()
        .unwrap()
        .mode = CascadeMode::Weight;
    for state in [&mut s, &mut control, &mut weight] {
        run(state, 1, false);
        let c = state.cascade_report().unwrap();
        assert_eq!((c.hits, c.lower_hits, c.first_tick), (1, 1, state.tick));
        assert!(c.speed > 18. && c.speed < 19.);
        assert!((c.incoming_kj - 330.).abs() < 1. && (c.received_kj - 2239.).abs() < 1.);
        assert!(state.dust_report().unwrap().landing_cells > 0);
        assert_eq!(c.carried_tonnes, 0.);
    }
    let hit = s.cascade_report().unwrap();
    assert!(hit.cracked > 0 && hit.released > 0 && hit.fracture_kj > 0. && hit.ejection_kj > 0.);
    assert!(hit.fracture_kj + hit.ejection_kj <= hit.first_received_kj);
    assert_eq!(hit.secondary_tonnes, 11.25);
    assert_ne!(s.terrain[0].hash, control.terrain[0].hash);
    assert_eq!(weight.terrain[0].hash, control.terrain[0].hash);
    run(&mut control, 180, false);
    let c = control.cascade_report().unwrap();
    assert_eq!(
        (c.hits, c.released, c.secondary_tonnes, c.lower_damage),
        (1, 0, 0., 0)
    );
    run(&mut weight, 98, false);
    let loaded = weight.cascade_report().unwrap();
    assert!(loaded.carried_tonnes > 25. && loaded.carried_tonnes < 35.);
    assert!(loaded.lower_damage > 0 && loaded.secondary_tonnes == 0.);
    let mut replay = weight.clone();
    run(&mut weight, 60, false);
    run(&mut replay, 60, false);
    assert_eq!(weight.observation_hash(), replay.observation_hash());
    let c = weight.cascade_report().unwrap();
    assert_eq!((c.lower_shed, c.secondary_tonnes), (2, 34.25));
    assert_eq!((c.hits, c.fracture_kj, c.ejection_kj), (1, 0., 0.));
    for state in [s, control, weight] {
        assert_eq!(state.audit().unwrap().initial, total);
        assert_eq!((state.shots, state.impacts), (0, 0));
    }
}

#[test]
fn stale_or_refused_strikes_leave_the_fixed_rock_and_its_inventory_alone() {
    let mut s = ready(Landscape::Cascade);
    let before = (s.terrain[0].terrain.hash(), s.audit().unwrap());
    let strike = |revision| armor::contacts::GroundImpact {
        revision,
        contact: ContactPoint {
            position: Vec2::new(9., -6.75),
            normal: Vec2::Y,
        },
        work: 2239.,
        speed: 18.7,
    };
    let revision = s.terrain[0].terrain.revision();
    s.duel
        .receive_impact(&mut s.physics, strike(revision + 1), 330.);
    assert_eq!(s.cascade_report().unwrap().hits, 0);
    s.next_id = s.placement.material_ids_end();
    s.duel
        .receive_impact(&mut s.physics, strike(revision), 330.);
    let c = s.cascade_report().unwrap();
    assert_eq!((c.hits, c.refused, c.released, c.cracked), (1, 1, 0, 0));
    assert_eq!(s.next_id, s.placement.material_ids_end());
    assert_eq!((s.terrain[0].terrain.hash(), s.audit().unwrap()), before);
}
