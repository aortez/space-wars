use super::*;

fn wait(s: &mut ScorchedState, ticks: usize) {
    for _ in 0..ticks {
        step(s, false, 0.);
        assert!(!s.seam_report().unwrap().refused);
        assert!(!s.support_report().unwrap().refused);
    }
    assert_eq!(s.reservoir_report().unwrap().rejected, 0);
    s.audit().unwrap();
}

#[test]
fn a_sealed_pool_does_not_weather_buried_clay_and_reset_keeps_the_formation() {
    let mut s = ready(Landscape::Flooded);
    s.command(Command::Demo);
    for kind in [
        Formation::Clay,
        Formation::Dry,
        Formation::Sandstone,
        Formation::Bedrock,
    ] {
        assert_eq!(s.seam_report().unwrap().formation, kind);
        let mass = s.audit().unwrap();
        assert_eq!(
            s.seam_report().unwrap().initial.iter().sum::<u64>(),
            mass.initial
        );
        assert!(s.water_guns().is_none() && s.soil_report().is_none());
        let dry = kind == Formation::Dry;
        let water = s.flood_report().unwrap();
        assert_eq!(water.pooled, if dry { 0. } else { 24. });
        assert_eq!(water.pooled + water.stored, 48.);
        let hash = s.terrain[0].hash;
        wait(&mut s, 240);
        let r = s.seam_report().unwrap();
        assert_eq!((r.wet_faces, r.wet_damage, r.washed), (0, 0, 0));
        assert_eq!(s.wet_clay().count(), 0);
        assert_eq!(s.terrain[0].hash, hash);
        assert_eq!(s.audit().unwrap(), mass);
        assert_eq!(s.support_report().unwrap().damage, 0);
        s.command(Command::Barrage);
        assert!(s.lasers().unwrap()[0].enabled);
        s.command(Command::Reset);
        assert!(!s.lasers().unwrap()[0].enabled);
        assert_eq!(s.seam_report().unwrap().formation, kind);
        s.command(Command::Strength);
    }
    assert_eq!(s.seam_report().unwrap().formation, Formation::Clay);
    s.command(Command::Demo);
    assert!(s.seam_report().is_none() && s.water().is_none() && s.support_report().is_none());
}

#[test]
fn matched_hits_spend_more_fracture_work_in_harder_foundations() {
    let mut last = None;
    for kind in [Formation::Clay, Formation::Sandstone, Formation::Bedrock] {
        let mut s = ready(Landscape::Seam(kind));
        first_hit(&mut s);
        let p = s.impact_events()[0].point;
        let r = s.response_report().unwrap();
        assert!(r.kinetic + r.fracture <= r.work + 0.001 && !r.refused);
        if let Some((point, work, cells, cost)) = last {
            assert_eq!((p, r.work), (point, work));
            assert!(r.released < cells && r.fracture > cost);
        }
        last = Some((p, r.work, r.released, r.fracture));
        wait(&mut s, 120);
        assert_eq!(
            s.seam_report().unwrap().wet_damage > 0,
            kind == Formation::Clay
        );
    }
}

#[test]
fn the_pool_reaches_the_notch_before_the_loaded_shelf_lets_go() {
    let mut wet = ready(Landscape::Seam(Formation::Clay));
    let mut dry = ready(Landscape::Seam(Formation::Dry));
    first_hit(&mut wet);
    first_hit(&mut dry);
    assert_eq!(wet.terrain[0].hash, dry.terrain[0].hash);
    assert_eq!(wet.impact_events()[0].point, dry.impact_events()[0].point);
    assert_eq!(wet.seam_report().unwrap().wet_damage, 0);
    wait(&mut wet, 3);
    assert!(wet.wet_clay().count() > 0);
    assert_eq!(wet.seam_report().unwrap().wet_damage, 0);
    wait(&mut wet, 220);
    assert!(wet.seam_report().unwrap().wet_damage > 0);
    assert_eq!(wet.support_report().unwrap().detached_tonnes, 0.);
    assert!(position(&wet, 1).y > 3.);
    wait(&mut wet, 500);
    wait(&mut dry, 723);
    assert_eq!((wet.shots, wet.impacts), (1, 1));
    assert_eq!(dry.seam_report().unwrap().wet_damage, 0);
    assert!(position(&dry, 1).y > 3. && dry.support_report().unwrap().detached_tonnes == 0.);
    assert!(wet.seam_report().unwrap().washed > 0);
    assert!(wet.support_report().unwrap().detached_tonnes > 30.);
    assert!(position(&wet, 1).y < 0.);
    assert!(wet.dust_report().unwrap().kept_coarse > 0);
    assert_eq!(wet.audit().unwrap().initial, dry.audit().unwrap().initial);
}

#[test]
fn partial_wear_replays_and_changing_a_stratum_fails_the_audit() {
    let mut s = ready(Landscape::Seam(Formation::Clay));
    first_hit(&mut s);
    wait(&mut s, 37);
    let mut copy = s.clone();
    let hash = s.observation_hash();
    let _ = ScorchedScenario::render_frame(&s);
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(s.observation_hash(), hash);
    wait(&mut s, 150);
    wait(&mut copy, 150);
    assert_eq!(copy.observation_hash(), s.observation_hash());
    let report = &mut copy
        .response
        .as_mut()
        .unwrap()
        .seam
        .as_mut()
        .unwrap()
        .report;
    report.initial[0] -= 1;
    report.initial[1] += 1;
    assert!(copy.audit().is_err());
}

#[test]
fn moving_back_over_the_support_buys_time_while_the_clay_keeps_softening() {
    let mut s = ready(Landscape::Seam(Formation::Clay));
    step(&mut s, true, 0.);
    wait(&mut s, 69);
    s.command(Command::Select);
    step(&mut s, false, 0.);
    for _ in 0..150 {
        step(&mut s, false, -1.);
    }
    wait(&mut s, 979);
    let x = position(&s, 1).x;
    assert!((4.0..5.5).contains(&x) && position(&s, 1).y > 3.);
    assert!(s.seam_report().unwrap().washed > 0 && s.support_report().unwrap().shed > 0);
    assert_eq!(s.support_report().unwrap().detached_tonnes, 0.);
    let damage = s.seam_report().unwrap().wet_damage;
    wait(&mut s, 510);
    assert!(s.seam_report().unwrap().wet_damage > damage);
    assert!(s.support_report().unwrap().detached_tonnes > 30.);
    assert!(position(&s, 1).y < 0.);
}

#[test]
fn weathering_retries_the_same_cut_after_debris_space_returns() {
    let mut s = ready(Landscape::Seam(Formation::Clay));
    first_hit(&mut s);
    wait(&mut s, 3);
    // Freeze the waterline and wheel load to isolate the edit that would
    // release the first cell. Earlier partial scoring needs no bodies.
    let next = s.next_id;
    s.next_id = s.placement.material_ids_end();
    for _ in 0..600 {
        let field = s.terrain[0].hash;
        let damage = s.seam_report().unwrap().wet_damage;
        s.duel.weather_seam(&mut s.physics);
        if !s.seam_report().unwrap().refused {
            continue;
        }
        assert_eq!(s.terrain[0].hash, field);
        assert_eq!(s.seam_report().unwrap().wet_damage, damage);
        assert_eq!(s.seam_report().unwrap().washed, 0);
        s.next_id = next;
        s.duel.weather_seam(&mut s.physics);
        let report = s.seam_report().unwrap();
        assert!(!report.refused);
        assert_eq!(report.washed, 1);
        assert_ne!(s.terrain[0].hash, field);
        s.audit().unwrap();
        return;
    }
    panic!("no exposed cell reached the release threshold");
}
