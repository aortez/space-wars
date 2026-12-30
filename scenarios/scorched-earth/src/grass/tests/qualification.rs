//! Full-length checks for the same duel that the client presents. Measurements
//! and audits run outside the step. No plants, cuts or damage are injected.
use super::*;
use engine_rapier::profile::Profile;
use serde_json::json;

#[test]
fn the_qualification_seeds_keep_their_shelves_and_clearances() {
    for (seed, no_shelf, occupied, origins) in [
        (19, 16, 0, [[57, 45], [115, 59], [183, 45]]),
        (91, 17, 6, [[50, 48], [109, 62], [182, 44]]),
        (309, 0, 0, [[29, 44], [105, 61], [179, 50]]),
    ] {
        for shape in SHAPES {
            let s = ordinary(seed, Preset::Sparse, shape, WheelTuning::default());
            let g = s.grass().unwrap();
            assert_eq!(g.placement.no_shelf, no_shelf);
            assert_eq!(g.placement.occupied, occupied);
            assert_eq!(g.placement.attempts, no_shelf + occupied + PATCHES);
            assert_eq!(g.origins().map(|(_, p)| p).collect::<Vec<_>>(), origins);
            let o = g.observe();
            assert_eq!(o.config.identity, 3);
            assert_eq!(o.tissues.len(), 24);
            assert!(
                o.tissues
                    .iter()
                    .all(|t| t.policy == plants::grass::POLICY && t.health == 100)
            );
            assert_eq!(total(&o), [252; 3]);
        }
    }
}

fn ordinary(
    seed: u64,
    grass: Preset,
    shape: GrainShape,
    wheel_tuning: WheelTuning,
) -> ScorchedState {
    ScorchedState::new(
        ScorchedConfig {
            grass,
            shape,
            wheel_tuning,
            two_player: true,
            ..Default::default()
        },
        seed,
    )
}

#[test]
fn manual_shot_keeps_its_solid_hit_on_both_suspensions() {
    for shape in SHAPES {
        for tuning in [WheelTuning::default(), WheelTuning::REFERENCE] {
            for (seed, preset, wait) in [(309, Preset::Sparse, 16), (110, Preset::Living, 2)] {
                let mut game = ordinary(seed, preset, shape, tuning);
                let mut bare = ordinary(seed, Preset::Bare, shape, tuning);
                // 50 to 22 degrees and 32 to 36 m/s through the same axes as a pad.
                for frame in 0..=wait * FIXED_HZ {
                    let controls = Controls {
                        aim: if frame < 42 { -1. } else { 0. },
                        power: if frame < 20 { 1. } else { 0. },
                        fire: frame == wait * FIXED_HZ,
                        ..Default::default()
                    };
                    let action = ScorchedAction::Controls(controls).encode();
                    for state in [&mut game, &mut bare] {
                        ScorchedScenario::step(
                            state,
                            std::slice::from_ref(&action),
                            Duration::from_secs_f32(DT),
                        );
                    }
                }
                assert_eq!(game.shells.len(), 1);
                assert_eq!(game.shots, 1);
                for _ in 0..SHELL_LIFETIME_TICKS {
                    assert_eq!(game.shells[0].age, bare.shells[0].age);
                    assert_eq!(game.shells[0].position, bare.shells[0].position);
                    assert_eq!(game.shells[0].velocity, bare.shells[0].velocity);
                    steps(&mut game, 1);
                    steps(&mut bare, 1);
                    assert_eq!(game.shells.len(), bare.shells.len());
                    if game.shells.is_empty() {
                        break;
                    }
                }
                assert_eq!(game.impacts, 1);
                let a = &game.impact_events()[0];
                let b = &bare.impact_events()[0];
                assert_eq!(a.source, b.source);
                assert_eq!(a.collider, b.collider);
                assert_eq!(a.point, b.point);
                assert_eq!(a.velocity, b.velocity);
                assert_eq!(a.absorbed, b.absorbed);
                assert_eq!(game.audit().unwrap(), bare.audit().unwrap());
                let damage = game.grass().unwrap().damage_stats().unwrap();
                assert!(
                    damage.projectile_work > 0.,
                    "{shape:?} {tuning:?} {damage:?}"
                );
                let (cut, burst) = game.grass().unwrap().weapon_losses();
                assert_eq!(damage.failures, cut + burst);
                if preset == Preset::Living {
                    let g = game.grass().unwrap();
                    let o = g.observe();
                    let patch = &g.moss.as_ref().unwrap().patches[1];
                    for id in &patch.tissues {
                        let t = transfers::cell(&o, *id);
                        assert_eq!((t.health, t.stores), (0, [0; 3]), "{shape:?} {tuning:?}");
                    }
                    assert!(cut >= 2);
                    assert!(g.moss_impact().is_none());
                } else {
                    assert!(damage.blast_work > 0.);
                }
            }
        }
    }
}

#[derive(Default, Serialize)]
pub(super) struct Balance {
    initial: plants::Resources,
    intake: plants::Resources,
    upkeep: plants::Resources,
    spent: plants::Resources,
    lost: plants::Resources,
}

impl Balance {
    pub(super) fn new(s: &ScorchedState) -> Self {
        assert_eq!(s.tick, 0);
        Self {
            initial: total(&observed(s)),
            ..Self::default()
        }
    }

    pub(super) fn advance(&mut self, s: &mut ScorchedState) -> plants::Observation {
        steps(s, FIXED_HZ);
        let o = observed(s);
        self.check(s.grass().unwrap(), &o);
        o
    }

    pub(super) fn check(&mut self, g: &Trial, o: &plants::Observation) {
        let remaining = total(o);
        let damage = g.damage_stats().unwrap();
        // Each one-second ledger is new. Mechanical and transfer losses
        // between those boundaries have their own lifetime counters.
        for i in 0..3 {
            self.intake[i] += o.ledger.intake[i];
            self.upkeep[i] += o.ledger.maintenance[i];
            self.spent[i] += o.ledger.growth[i];
            self.lost[i] += o.ledger.loss[i];
            assert_eq!(
                self.initial[i] + self.intake[i],
                remaining[i]
                    + self.upkeep[i]
                    + self.spent[i]
                    + self.lost[i]
                    + damage.loss[i]
                    + g.carriers.lost[i],
                "resource {i} at second {}",
                o.tick
            );
        }
    }
}

#[test]
#[ignore = "two ten-minute simulation runs for Scorched qualification"]
fn ten_minutes_of_combat_and_aftermath() {
    for (seed, winner) in [(19, Some(0)), (91, None)] {
        qualify(
            seed,
            Preset::Sparse,
            ScorchedConfig::default().shape,
            winner,
        );
    }
}

#[test]
#[ignore = "four ten-minute runs comparing full grass physiology with and without moss"]
fn ten_minutes_with_seeds_and_optional_moss() {
    for shape in SHAPES {
        for preset in [Preset::GrassOnly, Preset::Living] {
            qualify(19, preset, shape, Some(0));
        }
    }
}

#[test]
#[ignore = "two ten-minute pine duels including the living aftermath"]
fn ten_minutes_with_pines() {
    for shape in SHAPES {
        qualify(19, Preset::Pines, shape, Some(1));
    }
}

fn qualify(seed: u64, preset: Preset, shape: GrainShape, winner: Option<usize>) {
    let mut s = client_with(seed, preset);
    s.config.shape = shape;
    s.command(Command::Demo);
    s.command(Command::Reset);
    let fresh = s.observation_hash();
    let mut profile = Profile::default();
    let mut balance = Balance::new(&s);
    let mut peak = [0; 10];
    let contact_budget = if preset == Preset::Pines {
        evergreen::CONTACT_BUDGET
    } else {
        engine_rapier::grass::damage::CONTACT_BUDGET
    };
    let mut moss_peak = 0;
    let mut neighbor_peak = 0;
    let mut step_time = Duration::ZERO;
    let mut full = 0;
    let mut quiet = None;
    let mut rays = 0;
    for second in 1..=600 {
        for _ in 0..FIXED_HZ {
            let start = std::time::Instant::now();
            profile.measure(|| steps(&mut s, 1));
            step_time += start.elapsed();
            let g = s.grass().unwrap();
            let d = g.damage_stats().unwrap();
            let work = [
                s.body_count(),
                s.loose_cells(),
                s.fragment_count(),
                g.carriers.clips.len(),
                d.contact_visits,
                d.footprint_tests,
                d.visibility_visits,
                s.physics.joint_count(),
                s.last_physics.contact_pairs,
                s.last_physics.contacts,
            ];
            for (max, n) in peak.iter_mut().zip(work) {
                *max = (*max).max(n);
            }
            assert!(
                s.loose_cells() <= s.config.max_grains
                    && s.fragment_count() <= MAX_TERRAIN_FRAGMENTS
            );
            assert!(s.shells.len() <= MAX_SHELLS && s.shot_observations().len() <= 64);
            assert!(
                d.contact_visits <= contact_budget
                    && d.visibility_visits <= engine_rapier::grass::damage::VISIBILITY_BUDGET
            );
            if !s.fighting() {
                let (_, shots) = *quiet.get_or_insert((s.tick, s.shots));
                assert_eq!(s.shots, shots);
            }
        }
        s.audit().unwrap();
        let g = s.grass().unwrap();
        let o = g.observe();
        assert_eq!(o.tick, second);
        balance.check(g, &o);
        let count = o.tissues.len();
        full += usize::from(count == CAPACITY);
        assert!(
            count <= CAPACITY && o.ledger.results.len() <= PATCHES + usize::from(g.moss.is_some())
        );
        if let Some(bed) = &g.moss {
            let limit = bed.policy.as_ref().unwrap().traits.max_tissues;
            let mats = o.tissues.iter().filter(|t| t.role == Role::Moss).count();
            assert_eq!(mats, g.carriers.mats.len());
            assert!(mats <= limit && bed.last.decisions.len() <= 4 * limit);
            assert!(bed.last.intents.len() <= 1 && bed.displaced.is_empty());
            moss_peak = moss_peak.max(mats);
            neighbor_peak = neighbor_peak.max(bed.last.decisions.len());
        }
        if let Some(r) = &g.recovery {
            assert!(r.offsets.len() <= count && r.points.len() <= CAPACITY);
            assert!(r.trace.0.len() <= 2 * CAPACITY);
            assert!(g.patches.len() <= PATCHES + plants::grass::MAX_OFFSPRING);
        }
        assert!(g.carriers.attached.len() <= count && g.carriers.poses.len() <= count);
        assert!(g.carriers.moves.0.len() <= count && g.carriers.clips.len() <= count);
        let sample = g.inspection();
        let mut canopy_rays = 0;
        if preset == Preset::Pines {
            let grove = &sample["evergreen"];
            let limits = &grove["limits_per_tree"];
            let trees = grove["trees"].as_array().unwrap();
            assert_eq!(trees.len(), 2);
            for tree in trees {
                canopy_rays += tree["queries"].as_u64().unwrap();
                assert_eq!(tree["tick"], second);
                for key in ["wood", "roots", "foliage", "queries"] {
                    assert!(tree[key].as_u64().unwrap() <= limits[key].as_u64().unwrap());
                }
            }
            if second >= 40 {
                assert_eq!(grove["wood_hits"], 2);
                assert!(trees.iter().all(|t| t["breaks"].as_u64().unwrap() > 0));
            }
        }
        let n = sample["rays"].as_u64().unwrap();
        assert!((canopy_rays..=canopy_rays + CAPACITY as u64).contains(&n));
        rays += n;
    }
    let samples = profile.samples();
    assert_eq!(samples["world_step"].calls, 600 * u64::from(FIXED_HZ));
    assert_eq!(samples["grass_light"].calls, 600);
    assert_eq!(samples["grass_biology"].calls, 600);
    assert_eq!(s.winner(), winner);
    assert!(quiet.is_some());
    let g = s.grass().unwrap();
    if preset == Preset::Pines {
        // Under canopy the bed need never fill. All imported wood still
        // consumes its slots, including the pieces broken off during play.
        for pine in &g.grove.as_ref().unwrap().trees {
            assert_eq!(pine.wood.len(), 54);
            assert!(pine.wood.values().any(|b| b.alive));
            assert!(pine.wood.values().any(|b| !b.alive));
            assert!(pine.wood.values().all(|b| s.physics.contains_body(b.body)));
        }
    } else {
        assert!(full > 500);
    }
    let d = g.damage_stats().unwrap();
    assert_eq!((g.refused, d.rejected_contacts, d.rejected_rays), (0, 0, 0));
    assert!(g.carriers.clips.is_empty() && g.retired > 0);
    let end = g.observe();
    let report = json!({
        "preset":format!("{preset:?}"), "shape":format!("{shape:?}"),
        "simulation_ms":step_time.as_secs_f64()*1000., "spans":samples,
        "moss_peak":moss_peak, "neighbor_peak":neighbor_peak,
        "seed":seed, "seconds": end.tick, "first_end_and_shots":quiet,
        "seconds_at_cap":full, "rays":rays, "retired":g.retired,
        "evergreen":g.inspection()["evergreen"],
        "peak":{"joints":peak[7],"pairs":peak[8],"contacts":peak[9],"bodies":peak[0],"grains":peak[1],"fragments":peak[2],"clippings":peak[3],
            "contact_visits":peak[4], "footprint_tests":peak[5], "visibility_visits":peak[6]},
        "transfer":g.inspection()["transfer"], "damage":d,"resources":balance,
        "end":{"stores":total(&end),"bodies":s.body_count(),"loose":s.loose_cells(),
            "tissues":end.tissues.len(),"history":s.shot_observations().len(),
            "hash":format!("{:016x}",s.observation_hash())}
    });
    eprintln!("{report}");
    for _ in 0..8 {
        s.command(Command::Reset);
        assert_eq!(s.observation_hash(), fresh);
        steps(&mut s, FIXED_HZ);
    }
}
