use super::*;

#[test]
fn ordinary_seeds_start_sparse_and_leave_initial_tanks_and_dirt_alone() {
    for shape in SHAPES {
        for seed in (0..64).chain([309, u64::MAX]) {
            let config = ScorchedConfig {
                shape,
                ..Default::default()
            };
            let s = ScorchedState::new(config, seed);
            let bare = ScorchedState::new(
                ScorchedConfig {
                    grass: Preset::Bare,
                    ..config
                },
                seed,
            );
            let field = s.grass().unwrap();
            assert!(field.armed() && s.grass_experiment().is_none());
            assert_eq!(field.patches.len(), PATCHES, "{shape:?} {seed}");
            let bed = field.moss.as_ref().unwrap();
            assert_eq!(bed.patches.len(), PATCHES, "{shape:?} {seed}");
            assert_eq!(total(&observed(&s)), [324; 3]);
            assert_eq!(
                s.duel.observe(s.world()).payload,
                bare.duel.observe(bare.world()).payload
            );
            assert_eq!(s.body_count(), bare.body_count());
            assert_eq!(s.collider_count(), bare.collider_count());
        }
    }
}

#[test]
fn cpu_victory_keeps_damage_and_pays_for_new_shoots_after_pause() {
    let mut s = client(19);
    play_to_result(&mut s);
    let damage = s.grass().unwrap().damage_stats().unwrap();
    assert!(damage.blast_work > 0. && damage.crush_work > 0.);
    assert_eq!(s.winner(), Some(0));
    let initial = observed(&s);
    let shoots_at_win = live_shoots(&s, 2);
    assert!(shoots_at_win > 0);
    // A pause clears drive inputs, but neither the plants nor their carriers
    // can move. Clone after that input boundary to replay the same controls.
    let paused = s.grass().unwrap().inspection();
    let at_win = s.tick;
    for _ in 0..3 {
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        ScorchedScenario::render_frame(&s);
        assert_eq!(at_win, s.tick);
        assert_eq!(paused, s.grass().unwrap().inspection());
    }
    let mut replay = s.clone();
    let shots = s.shots;
    let last_id_at_win = initial.tissues.iter().map(|t| t.id).max().unwrap();
    let mut paid = 0;
    for _ in 0..8 {
        s.command(Command::Fire);
        steps(&mut s, FIXED_HZ);
        steps(&mut replay, FIXED_HZ);
        assert_eq!(s.observation_hash(), replay.observation_hash());
        let o = observed(&s);
        let new = o
            .tissues
            .iter()
            .filter(|t| t.organism == 2 && t.role == Role::Shoot && t.id > last_id_at_win)
            .count();
        if new > paid {
            assert!(o.ledger.growth.iter().all(|&n| n >= 4));
            paid = new;
        }
    }
    let later = observed(&s);
    assert_eq!(paid, 2);
    assert_eq!(live_shoots(&s, 2), shoots_at_win + paid);
    assert_eq!(later.tick, initial.tick + 8);
    assert!(initial.tissues.iter().any(|t| {
        t.role == Role::Root
            && t.organism == 2
            && t.health > 0
            && later
                .tissues
                .iter()
                .any(|r| r.id == t.id && r.health > 0 && r.support == t.support)
    }));
    assert_eq!(s.winner(), Some(0));
    assert_eq!(s.shots, shots);
    assert_eq!(s.grass().unwrap().refused, 0);
}

#[test]
fn a_late_shell_turns_a_win_into_a_draw_and_wreckage_crushes_grass_before_regrowth() {
    let mut s = client(63);
    steps(&mut s, 2 * FIXED_HZ);
    play_to_result(&mut s);
    assert_eq!(s.winner(), Some(0));
    assert_eq!(s.shells.len(), 1);
    let shots = s.shots;
    let impacts = s.impacts;
    let round = s.shells[0].source;
    let old = s.grass().unwrap().damage_stats().unwrap();
    let before = live_shoots(&s, 2);
    for _ in 0..2 * FIXED_HZ {
        steps(&mut s, 1);
        if s.shells.is_empty() {
            break;
        }
    }
    assert!(s.shells.is_empty());
    assert_eq!(s.impacts, impacts + 1);
    assert_eq!(s.impact_events()[0].source.id, round);
    assert_eq!(s.tanks.map(|t| t.health), [0.; 2]);
    assert_eq!(s.winner(), None);
    assert_eq!(
        s.grass().unwrap().damage_stats().unwrap().failures,
        old.failures
    );

    // The shell hit the tank. It takes a few more steps for the wreck to
    // bear down on the plants. No further shot or explosion is required.
    steps(&mut s, FIXED_HZ);
    let after = s.grass().unwrap().damage_stats().unwrap();
    assert!(after.crush_work > old.crush_work);
    assert_eq!(after.blast_work, old.blast_work);
    assert_eq!(after.projectile_work, old.projectile_work);
    let cut = live_shoots(&s, 2);
    assert!(cut < before);
    steps(&mut s, 10 * FIXED_HZ);
    assert!(live_shoots(&s, 2) > cut);
    assert_eq!(s.winner(), None);
    assert_eq!(s.shots, shots);
    s.audit().unwrap();
}

pub(in crate::grass) fn assert_fresh(s: &ScorchedState) {
    let mut fresh = ScorchedState::new(s.config, s.seed);
    fresh.set_seat_labels(s.seat_labels.clone());
    assert_eq!(
        ScorchedScenario::render_frame(s),
        ScorchedScenario::render_frame(&fresh)
    );
    assert_eq!(s.tick, 0);
    assert_eq!(s.observation_hash(), fresh.observation_hash());
    assert_eq!(
        s.grass().unwrap().inspection(),
        fresh.grass().unwrap().inspection()
    );
    assert_eq!(s.body_count(), fresh.body_count());
    assert_eq!(s.collider_count(), fresh.collider_count());
}

#[test]
fn reset_restores_the_current_setup_and_leaves_old_fragments_behind() {
    let mut s = client(91);
    s.set_seat_labels([Some("East".into()), Some("West".into())]);
    let ground = observed(&s).tissues[0].support.unwrap().body;
    s.command(Command::Demo);
    let mut shaded = false;
    let mut carried = false;
    for _ in 0..40 {
        steps(&mut s, FIXED_HZ);
        let o = observed(&s);
        shaded |= o.tissues.iter().any(|t| t.shade_ticks > 0);
        carried |= o.tissues.iter().any(|t| {
            t.role == Role::Root
                && t.health > 0
                && t.support.is_some_and(|soil| soil.body != ground)
                && o.ledger
                    .roots
                    .get(&t.id)
                    .is_some_and(|r| r.eligible && r.accepted[1] > 0)
                && s.grass().unwrap().pose(t.id).unwrap().velocity.length() > 0.01
        });
        if shaded && carried && !s.grass().unwrap().carriers.clips.is_empty() {
            break;
        }
    }
    assert!(shaded);
    assert!(carried);
    let g = s.grass().unwrap();
    assert!(!g.carriers.clips.is_empty() && g.damage_stats().unwrap().failures > 0);
    let field = g.inspection();
    for command in [
        Command::Demo,
        Command::Select,
        Command::CpuDrive,
        Command::Demo,
    ] {
        s.command(command);
        assert_eq!(s.grass().unwrap().inspection(), field);
    }
    assert!(s.config.demo);
    s.command(Command::Reset);
    assert!(s.config.demo && !s.config.cpu_driving);
    assert_eq!(s.seat_labels[1].as_deref(), Some("West"));
    assert_fresh(&s);
    for tuning in [WheelTuning::REFERENCE, WheelTuning::default()] {
        s.config.wheel_tuning = tuning;
        for command in [
            Command::Reset,
            Command::Shape,
            Command::Strength,
            Command::CpuAim,
            Command::Collapse,
        ] {
            steps(&mut s, FIXED_HZ);
            s.command(command);
            assert_eq!(s.config.wheel_tuning, tuning);
            assert_fresh(&s);
        }
    }
}

#[test]
fn labs_use_their_own_terrain_and_return_to_a_fresh_duel() {
    let mut s = client(42);
    for _ in 0..2 {
        steps(&mut s, FIXED_HZ);
        // Barrage, bank, both drops, hillside, roof, then the five courses.
        for _ in 0..6 + DrivingCourse::ALL.len() {
            s.command(Command::Barrage);
            assert!(s.grass().is_none());
            steps(&mut s, 5);
        }
        s.command(Command::Barrage);
        assert_fresh(&s);
    }
    for c in [Command::Bank, Command::Hillside, Command::Roof] {
        s.command(c);
        assert!(s.grass().is_none());
        s.command(c);
        assert_fresh(&s);
    }
    let lab = ScorchedState::terrain_trial(Landscape::Quarry, 42);
    assert!(lab.grass().is_none());
}

#[test]
fn after_a_win_or_draw_only_the_surviving_mat_can_spread() {
    for (seed, result, purchase) in [(19, Some(0), 25), (455, None, 45)] {
        let mut s = client(seed);
        s.command(Command::Demo);
        s.command(Command::Reset);
        let mut balance = qualification::Balance::new(&s);
        for _ in 1..purchase {
            balance.advance(&mut s);
        }
        assert!(!s.fighting());
        assert_eq!(s.winner(), result);
        let shots = s.shots;
        let before = observed(&s);
        let field = s.grass().unwrap();
        let bed = field.moss.as_ref().unwrap();
        let survivor = bed.patches[2].organism;
        let live = |t: &&Tissue| t.role == Role::Moss && t.health > 0;
        assert!(
            before
                .tissues
                .iter()
                .filter(live)
                .all(|t| t.organism == survivor)
        );
        if seed == 19 {
            assert_eq!(before.grass_seeds.sprouted, 1);
        }
        let frozen = field.inspection();
        let frame = ScorchedScenario::render_frame(&s);
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(s.grass().unwrap().inspection(), frozen);
        assert_eq!(ScorchedScenario::render_frame(&s), frame);
        let mut replay = s.clone();
        let after = balance.advance(&mut s);
        let bed = s.grass().unwrap().moss.as_ref().unwrap();
        let decision = bed.last.decisions.last().unwrap();
        let parent = transfers::cell(&before, decision.parent);
        assert_eq!(parent.organism, survivor);
        assert!(parent.health > 0 && parent.support.is_some());
        let child = after
            .tissues
            .iter()
            .filter(live)
            .find(|t| t.cell == decision.cell && t.support == parent.support)
            .unwrap();
        assert_eq!(child.organism, survivor);
        assert!(!before.tissues.iter().any(|t| t.id == child.id));
        assert!(after.connections.contains(&(parent.id, child.id)));
        assert_eq!(decision.cost, [20; 3]);
        assert!(after.ledger.growth.iter().all(|n| *n >= 20));
        for _ in 0..8 {
            let o = balance.advance(&mut s);
            assert!(
                o.tissues
                    .iter()
                    .filter(live)
                    .all(|t| t.organism == survivor)
            );
        }
        steps(&mut replay, 9 * FIXED_HZ);
        assert_eq!(observed(&s), observed(&replay));
        assert_eq!(
            s.grass().unwrap().inspection(),
            replay.grass().unwrap().inspection()
        );
        assert_eq!(
            ScorchedScenario::render_frame(&s),
            ScorchedScenario::render_frame(&replay)
        );
        assert_eq!((s.winner(), s.shots), (result, shots));
    }
}

#[test]
fn a_live_cushion_follows_the_crater_dirt_even_when_its_neighbors_die() {
    let mut s = client(54);
    s.command(Command::Demo);
    s.command(Command::Reset);
    let mut shade = false;
    for _ in 0..17 {
        steps(&mut s, FIXED_HZ);
        let g = s.grass().unwrap();
        shade |= g.observe().tissues.iter().any(|t| {
            t.role == Role::Moss
                && t.shade_ticks > 0
                && g.sunlight(t.id)
                    .is_some_and(|sun| sun.first_blocker.is_some())
        });
    }
    assert!(shade);
    let g = s.grass().unwrap();
    let o = g.observe();
    let mat = &g.moss.as_ref().unwrap().patches[1];
    let survivor = o
        .tissues
        .iter()
        .find(|t| t.organism == mat.organism && t.health > 0)
        .unwrap();
    assert!(
        survivor
            .support
            .is_some_and(|soil| soil.body != GROUND.value())
    );
    assert!(g.carriers.mats[&survivor.id].loose);
    assert!(o.ledger.surfaces[&survivor.id].eligible);
    for id in &mat.tissues {
        assert_eq!(transfers::cell(&o, *id).health, 0);
    }
    let snapshot = g.inspection();
    for command in [Command::Select, Command::Demo, Command::CpuDrive] {
        s.command(command);
        assert_eq!(s.grass().unwrap().inspection(), snapshot);
    }
    s.command(Command::Reset);
    assert_fresh(&s);
}
