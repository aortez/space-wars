use super::*;

fn fixture() -> GardenLabState {
    let mut s = GardenLabScenario::init((), 42);
    for cmd in [
        Command::Previous,
        Command::Previous,
        Command::Previous,
        Command::Activate,
    ] {
        GardenLabScenario::step(&mut s, &[cmd.action()], Duration::ZERO);
    }
    assert!(s.paused && s.clippings.is_some());
    s
}

fn total(o: &Observation) -> plants::Resources {
    std::array::from_fn(|i| o.tissues.iter().map(|t| t.stores[i]).sum())
}

fn checked_step(s: &mut GardenLabState) -> Observation {
    let before = s.plants.observe();
    let swept = s.clippings.as_ref().unwrap().swept;
    s.command(Command::Step);
    let o = s.plants.observe();
    let trial = s.clippings.as_ref().unwrap();
    assert_eq!(o.tick, before.tick + 1);
    for i in 0..3 {
        assert_eq!(
            total(&before)[i] + o.ledger.intake[i],
            total(&o)[i]
                + o.ledger.growth[i]
                + o.ledger.maintenance[i]
                + o.ledger.loss[i]
                + trial.swept[i]
                - swept[i]
        );
    }
    assert!(o.tissues.len() <= o.config.max_tissues);
    assert!(trial.loose.len() <= o.tissues.len());
    for t in &o.tissues {
        assert_eq!(t.support.is_none(), trial.loose.contains_key(&t.id));
    }
    o
}

#[test]
fn finite_cuttings_pay_for_roots_without_a_seed_or_new_organism() {
    let mut s = fixture();
    let start = s.plants.observe();
    assert_eq!(s.clippings.as_ref().unwrap().age_at_cut, 24);
    let member = |i, role| {
        start
            .tissues
            .iter()
            .find(|t| t.organism == i && t.role == role)
            .unwrap()
            .id
    };
    let root = member(1, Role::Root);
    let runner = member(2, Role::Runner);
    let first = checked_step(&mut s);
    assert_eq!(first.ledger.roots[&root].offered, [8, 8, 0]);
    assert!(first.ledger.roots[&root].accepted[0] > 0);
    assert!(!first.ledger.roots.contains_key(&runner));
    assert_eq!(s.clippings.as_ref().unwrap().established, [0; 5]);
    let second = checked_step(&mut s);
    let trial = s.clippings.as_ref().unwrap();
    assert_eq!(trial.established, [1, 1, 0, 0, 0]);
    for t in &start.tissues {
        let after = second.tissues.iter().find(|u| u.id == t.id).unwrap();
        assert_eq!(
            (t.organism, t.cell, t.policy, t.health),
            (after.organism, after.cell, after.policy, after.health)
        );
        assert_eq!(after.support.is_some(), matches!(t.organism, 1 | 2 | 5));
        if t.organism == 5 {
            assert_eq!(after.support, t.support);
        }
    }
    for id in [root, runner] {
        let new = second
            .connections
            .iter()
            .find_map(|&(a, b)| {
                (a == id)
                    .then(|| {
                        second
                            .tissues
                            .iter()
                            .find(|t| t.role == Role::Root && t.id == b)
                    })
                    .flatten()
            })
            .unwrap();
        assert_eq!(new.size, s.grass.traits.root_size);
        assert!(!second.ledger.roots.contains_key(&new.id));
    }
    assert_eq!(second.ledger.growth, [16; 3]); // two roots and the intact turf's shoot
    assert!(second.parents.is_empty());
    let third = checked_step(&mut s);
    assert!(third.tissues.iter().any(|t| {
        t.organism == 2
            && third
                .ledger
                .roots
                .get(&t.id)
                .is_some_and(|r| r.accepted[1] > 0)
    }));
    for _ in 0..3 {
        checked_step(&mut s);
    }
    let end = s.plants.observe();
    assert!(end.tissues.iter().all(|t| t.organism != 4));
    assert!(
        end.tissues
            .iter()
            .filter(|t| t.organism == 1 && t.role == Role::Shoot)
            .count()
            > 1
    );
    assert_eq!(s.clippings.as_ref().unwrap().established, [1, 1, 0, 0, 0]);
}

#[test]
fn interrupted_growth_and_second_uproot_keep_the_paid_root_and_the_damage() {
    let mut s = fixture();
    for _ in 0..8 {
        s.command(Command::ShortStep);
    }
    let state = s.plants.clone();
    let a = *s.clippings.as_ref().unwrap().recovery.attempt(1).unwrap();
    assert_eq!(a.growth, Duration::from_millis(600));
    for _ in 0..10 {
        s.advance(Duration::from_secs(1));
        let _ = GardenLabScenario::render_frame(&s);
    }
    assert_eq!(s.plants, state);
    assert_eq!(s.clippings.as_ref().unwrap().recovery.attempt(1), Some(&a));
    s.command(Command::Lift);
    assert_eq!(s.plants.observe().tissues, state.observe().tissues);
    assert!(s.clippings.as_ref().unwrap().recovery.attempt(1).is_none());
    checked_step(&mut s);
    assert_eq!(s.clippings.as_ref().unwrap().established, [0; 5]);
    for _ in 0..2 {
        checked_step(&mut s);
    }
    let o = s.plants.observe();
    let anchor = o
        .tissues
        .iter()
        .find(|t| t.organism == 1 && t.cell == [2, 2])
        .unwrap()
        .id;
    s.plants.damage(anchor, 53).unwrap();
    let paid = s.plants.observe();
    s.command(Command::Lift);
    let released = s.plants.observe();
    assert_eq!(paid.ledger.growth, released.ledger.growth);
    assert_eq!(total(&paid), total(&released));
    assert_eq!(
        released
            .tissues
            .iter()
            .find(|t| t.id == anchor)
            .unwrap()
            .health,
        47
    );
    checked_step(&mut s);
    let again = checked_step(&mut s);
    assert_eq!(s.clippings.as_ref().unwrap().established[0], 2);
    assert!(
        again
            .connections
            .iter()
            .any(|&(a, b)| a == anchor
                && again.tissues.iter().any(|t| t.id == b && t.cell == [2, 1]))
    );
    assert_eq!(
        again
            .tissues
            .iter()
            .find(|t| t.id == anchor)
            .unwrap()
            .health,
        67
    );
}

#[test]
fn fast_biology_does_not_shorten_physical_settling_and_equal_plant_time_replays() {
    let mut a = fixture();
    let mut b = fixture();
    let mut c = fixture();
    for s in [&mut a, &mut b, &mut c] {
        s.command(Command::MoveSoil);
        s.command(Command::Pause);
        s.advance(Duration::ZERO);
        assert_eq!(s.clippings.as_ref().unwrap().physical, Duration::ZERO);
    }
    c.command(Command::Faster);
    c.command(Command::Faster);
    c.advance(Duration::from_millis(800));
    assert_eq!(
        c.clippings
            .as_ref()
            .unwrap()
            .recovery
            .attempt(1)
            .unwrap()
            .settled,
        Duration::from_millis(300)
    );
    assert_eq!(c.clippings.as_ref().unwrap().established, [0; 5]);
    a.advance(Duration::from_secs(2));
    for _ in 0..125 {
        b.advance(Duration::from_millis(16));
    }
    assert_eq!(a.plants, b.plants);
    assert_eq!(a.clippings.as_ref().unwrap().established, [1, 1, 0, 0, 0]);
    assert_ne!(a.world.motion(a.assembly.body()).unwrap().angle, 0.);
    assert_eq!(
        a.clippings.as_ref().unwrap().recovery,
        b.clippings.as_ref().unwrap().recovery
    );
    for s in [&mut a, &mut b] {
        s.command(Command::MoveSoil);
    }
    b.command(Command::Faster);
    b.command(Command::Faster);
    a.advance(Duration::from_secs(4));
    b.advance(Duration::from_secs(1));
    assert_eq!(a.plants, b.plants);
    assert_eq!(
        a.clippings.as_ref().unwrap().physical,
        Duration::from_secs(6)
    );
    assert_eq!(
        b.clippings.as_ref().unwrap().physical,
        Duration::from_secs(3)
    );
}

#[test]
fn cut_crush_capacity_sweep_and_reset() {
    let mut s = fixture();
    s.command(Command::Cut);
    s.command(Command::Crush);
    for _ in 0..6 {
        checked_step(&mut s);
    }
    assert_eq!(s.clippings.as_ref().unwrap().established[0], 0);
    assert!(
        !s.plants
            .observe()
            .tissues
            .iter()
            .any(|t| matches!(t.organism, 1 | 3 | 4))
    );
    s.command(Command::ClippingTrial);
    assert_eq!(s.plants, fixture().plants);
    s.grass.traits.max_tissues = s.plants.observe().tissues.len();
    checked_step(&mut s);
    let capped = checked_step(&mut s);
    assert_eq!(capped.ledger.growth, [0; 3]);
    assert_eq!(
        s.clippings
            .as_ref()
            .unwrap()
            .recovery
            .attempt(1)
            .unwrap()
            .phase,
        Phase::Refused(plants::Rejection::TissueLimit)
    );
    // The intact turf buys its shoot before the two ready clippings.
    // With two free slots only one clipping can then buy a root.
    let mut one_slot = fixture();
    let first = checked_step(&mut one_slot);
    one_slot.grass.traits.max_tissues = first.tissues.len() + 2;
    let admitted = checked_step(&mut one_slot);
    assert_eq!(admitted.ledger.growth, [10; 3]);
    assert_eq!(admitted.tissues.len(), one_slot.grass.traits.max_tissues);
    assert_eq!(
        one_slot.clippings.as_ref().unwrap().established,
        [1, 0, 0, 0, 0]
    );
    s.command(Command::Sweep);
    for _ in 0..3 {
        checked_step(&mut s);
    }
    let trial = s.clippings.as_ref().unwrap();
    assert!(trial.loose.is_empty() && trial.sweep.is_empty());
    assert!(s.plants.observe().tissues.iter().all(|t| t.organism == 5));
    assert_eq!(trial.established, [0; 5]);
    s.command(Command::Reset);
    assert!(s.clippings.is_none());
}

#[test]
fn local_shade_and_independent_soil_controls_do_not_replace_reserves() {
    for (cmd, i) in [(Command::Nutrients, 0), (Command::Water, 1)] {
        let mut s = fixture();
        s.command(cmd);
        let o = checked_step(&mut s);
        let offered = o.ledger.roots[&1].offered;
        assert_eq!(offered[i], 0);
        assert_eq!(offered[1 - i], 8);
        for _ in 0..60 {
            checked_step(&mut s);
        }
        assert!(
            s.plants
                .observe()
                .tissues
                .iter()
                .any(|t| t.organism == 1 && t.shortage_ticks > 0)
        );
    }
    let mut s = fixture();
    s.command(Command::Shade);
    for _ in 0..100 {
        checked_step(&mut s);
    }
    let o = s.plants.observe();
    let health = |org, role| {
        o.tissues
            .iter()
            .find(|t| t.organism == org && t.role == role)
            .unwrap()
            .health
    };
    assert!(health(1, Role::Shoot) < health(1, Role::Root));
    assert_eq!(health(5, Role::Shoot), 100);
    for _ in 100..160 {
        checked_step(&mut s);
    }
    let old = s.plants.observe();
    assert!(old.tissues.iter().any(|t| t.id == 2 && t.health == 0));
    assert!(old.tissues.iter().any(|t| t.id == 1 && t.health > 0));
    assert!(
        old.tissues
            .iter()
            .all(|t| t.organism != 3 || t.support.is_none())
    );
}

#[test]
fn changing_speed_partway_through_a_tick_never_loses_a_step() {
    let mut s = fixture();
    s.command(Command::Pause);
    let mut biological = 0;
    let dt = Duration::from_nanos(STEP_NS);
    for i in 0..180 {
        s.command(if i % 8 < 4 {
            Command::Faster
        } else {
            Command::Slower
        });
        biological += STEP_NS * s.speed;
        s.advance(dt);
        let trial = s.clippings.as_ref().unwrap();
        let elapsed = trial.physical.as_nanos() as u64;
        assert_eq!(elapsed + trial.pending, (i + 1) * STEP_NS);
        assert_eq!(
            s.plants.observe().tick * SECOND + s.pending_ns + trial.pending * s.speed,
            biological
        );
    }
}

#[test]
fn measured_moving_trial_is_bounded_and_replayable() {
    let run = || {
        let mut s = fixture();
        s.command(Command::MoveSoil);
        let start = std::time::Instant::now();
        let mut peak = 0;
        let mut rays = 0;
        let mut colliders = 0;
        let mut footprints = 0;
        for _ in 0..30 {
            s.command(Command::Step);
            peak = peak.max(s.plants.observe().tissues.len());
            rays = rays.max(s.work.rays);
            colliders = colliders.max(s.work.collider_records);
            footprints = footprints.max(s.work.footprint_tests);
        }
        let elapsed = start.elapsed();
        let trial = s.clippings.as_ref().unwrap();
        let samples = trial.samples;
        eprintln!(
            "moving seed 42, 30 ticks in {elapsed:?}, peak {peak} tissues, {samples} point samples, peak {rays} rays {footprints} footprint tests {colliders} collider records"
        );
        assert!(peak <= s.grass.traits.max_tissues);
        assert!(samples <= 30 * 80 * 5);
        assert_eq!(trial.physical, Duration::from_secs(30));
        (s.plants, trial.recovery.clone(), samples, trial.established)
    };
    assert_eq!(run(), run());
}
