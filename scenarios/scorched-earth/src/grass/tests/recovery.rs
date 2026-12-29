//! Seed 455 is a real Demo, including its releases, flights and crater.
//! The small beds below separate individual failure modes from aim and timing.
use super::*;
use crate::grass::recovery::Rooting;
use engine_core::plants::grass::rooting::{Phase, SETTLE};
use engine_rapier::profile::Profile;
use qualification::Balance;
use transfers::release;

fn duel(shape: GrainShape, preset: Preset) -> ScorchedState {
    let mut s = client_with(455, preset);
    s.config.shape = shape;
    s.command(Command::Demo);
    s.command(Command::Reset);
    s
}

fn roots(s: &ScorchedState) -> &Rooting {
    s.grass().unwrap().recovery.as_ref().unwrap()
}

fn tissue(o: &plants::Observation, id: u64) -> &Tissue {
    o.tissues.iter().find(|t| t.id == id).unwrap()
}

#[test]
fn a_duel_runner_buys_one_root_after_the_blast_without_changing_the_shot() {
    for (shape, second, cell) in [
        (GrainShape::Round, 20, [122, 46]),
        (GrainShape::Hexagon, 21, [123, 46]),
    ] {
        let mut s = duel(shape, Preset::Recovering);
        let mut control = duel(shape, Preset::Sparse);
        let original = observed(&s);
        steps(&mut s, 17 * FIXED_HZ);
        let before = observed(&s);
        let old = tissue(&before, 35);
        assert!(old.support.is_some() && old.role == Role::Runner);
        let impacts = s.impacts;
        steps(&mut s, 2 * FIXED_HZ);
        assert!(s.impacts > impacts && s.fighting());
        let loose = observed(&s);
        assert!(tissue(&loose, 35).support.is_none());
        assert_eq!(tissue(&loose, 35).stores, [8; 3]);
        assert_eq!(roots(&s).committed, 0);
        let at = roots(&s).policy.attempt(35).unwrap();
        assert_eq!(at.site.cell, cell);
        assert!(at.settled > Duration::ZERO && at.growth.is_zero());
        let site = at.site;
        let position = s.grass().unwrap().pose(35).unwrap().position;
        let paused = s.grass().unwrap().inspection();
        steps(&mut control, 19 * FIXED_HZ);
        for _ in 0..8 {
            ScorchedScenario::step(&mut s, &[], Duration::ZERO);
            ScorchedScenario::render_frame(&s);
            assert_eq!(s.grass().unwrap().inspection(), paused);
            assert_eq!(s.tick, 19 * u64::from(FIXED_HZ));
            ScorchedScenario::step(&mut control, &[], Duration::ZERO);
        }
        let mut replay = s.clone();
        for game in [&mut s, &mut replay] {
            steps(game, (second - 19) * FIXED_HZ);
        }
        steps(&mut control, (second - 19) * FIXED_HZ);
        assert_eq!(s.observation_hash(), replay.observation_hash());
        assert_eq!(
            s.duel.observe(&s.physics).payload,
            control.duel.observe(&control.physics).payload
        );
        assert_eq!(s.audit().unwrap(), control.audit().unwrap());
        let o = observed(&s);
        let parent = tissue(&o, 35);
        assert_eq!((parent.organism, parent.health), (old.organism, old.health));
        assert_eq!((parent.support, parent.cell), (Some(site.support), cell));
        assert_eq!(roots(&s).last, Some((second as u64, 35, site)));
        assert_eq!(roots(&s).committed, 1);
        assert!(roots(&s).policy.attempt(35).is_none());
        assert!(
            s.grass()
                .unwrap()
                .pose(35)
                .unwrap()
                .position
                .distance_to(position)
                < 0.001
        );
        let root = o
            .tissues
            .iter()
            .find(|t| t.support == parent.support && Some(t.cell) == site.below())
            .unwrap();
        assert_eq!(
            (root.role, root.size, root.organism),
            (Role::Root, 2, old.organism)
        );
        assert!(o.connections.contains(&(35, root.id)));
        assert!(!o.ledger.roots.contains_key(&root.id));
        for i in 0..3 {
            assert_eq!(
                parent.stores[i] + root.stores[i],
                8 - u64::from(second - 19) - 6
            );
        }
        steps(&mut s, FIXED_HZ);
        assert!(observed(&s).ledger.roots[&root.id].eligible);
        let mut paid = s.clone();
        steps(&mut s, FIXED_HZ);
        steps(&mut paid, FIXED_HZ);
        assert_eq!(s.observation_hash(), paid.observation_hash());
        s.command(Command::Reset);
        assert_eq!(observed(&s), original);
        assert!(
            roots(&s).points.is_empty() && roots(&s).offsets.is_empty() && roots(&s).last.is_none()
        );
    }
}

#[test]
fn the_same_clipping_can_finish_in_play_or_after_a_win_or_draw() {
    for shape in SHAPES {
        let mut s = duel(shape, Preset::Recovering);
        steps(&mut s, 19 * FIXED_HZ);
        let record = s.grass().unwrap().inspection();
        for command in [Command::Demo, Command::Select, Command::CpuDrive] {
            s.command(command);
            assert_eq!(s.grass().unwrap().inspection(), record);
        }
        for destroyed in 0..=2 {
            let mut game = s.clone();
            game.set_two_player(true);
            // Isolate the result boundary between the real impact and payment.
            for tank in &mut game.duel.tanks[..destroyed] {
                tank.absorb(tank.armor.remaining());
            }
            let shots = game.shots;
            steps(&mut game, 2 * FIXED_HZ);
            assert_eq!(game.fighting(), destroyed == 0);
            assert_eq!(game.winner(), (destroyed == 1).then_some(1));
            assert_eq!(game.shots, shots);
            assert_eq!(roots(&game).last.unwrap().1, 35);
        }
    }
}

// Admit a known clipping at a free shelf. Its stores, light and dirt are
// real. Release by the same topology pass as a plant losing its last root.
fn small_bed(shape: GrainShape, shoot: bool, reserves: u64) -> ScorchedState {
    bed_with_limit(shape, shoot, reserves, CAPACITY)
}

fn bed_with_limit(shape: GrainShape, shoot: bool, reserves: u64, limit: usize) -> ScorchedState {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            shape,
            two_player: true,
            ..Default::default()
        },
        309,
    );
    let mut g = s.duel.grass.take().unwrap();
    let mut policy = g.patches[1].1.clone();
    let mut spec = plants::grass::established_patch([0, 1]);
    spec.tissues.truncate(if shoot { 2 } else { 1 });
    spec.tissues[0].role = Role::Runner;
    spec.tissues[0].size = 1;
    spec.tissues[0].stores = [reserves; 3];
    if shoot {
        spec.tissues[1].stores = [12, 12, 0];
    }
    spec.connections.truncate(usize::from(shoot));
    let land = Land::new(&s.duel, &s.physics);
    let mut config = g.observe().config;
    config.max_tissues = limit;
    config.max_organisms = config.max_organisms.min(limit);
    let mut plants = Plants::new(config, 309).unwrap();
    let c = Carriers::default();
    let env = Habitat {
        land,
        light: None,
        current: &[],
        carriers: &c,
    };
    let batch = plants
        .admit(&spec, policy.origin, Some(policy.support), &env)
        .unwrap();
    policy.traits = traits();
    g.patches = vec![(batch.organism, policy.clone())];
    g.plants = plants;
    g.carriers = Carriers::default();
    g.enable_damage();
    g.bind(land);
    g.reconcile(land);
    let at = foot(
        &land.field(GROUND.value()).unwrap(),
        [policy.origin[0], policy.origin[1] + 1],
    );
    let rise = at.y + 0.6 - g.carriers.poses[&1].position.y;
    for pose in g.carriers.poses.values_mut() {
        pose.position.y += rise;
    }
    s.duel.grass = Some(g);
    s
}

#[test]
fn a_funded_clipping_and_a_spent_one_share_the_same_ground() {
    for shape in SHAPES {
        let mut full = small_bed(shape, false, 10);
        let mut poor = small_bed(shape, false, 1);
        for s in [&mut full, &mut poor] {
            steps(s, FIXED_HZ);
            let a = roots(s).policy.attempt(1).unwrap();
            assert!(a.settled == SETTLE && a.growth > Duration::ZERO);
            assert_eq!(observed(s).ledger.intake, [0; 3]);
            steps(s, FIXED_HZ);
        }
        assert_eq!(roots(&full).committed, 1);
        assert_eq!(observed(&full).ledger.growth, [6; 3]);
        assert_eq!(total(&observed(&full)), [2; 3]);
        assert_eq!(
            roots(&poor).policy.attempt(1).unwrap().phase,
            Phase::Refused(plants::Rejection::Unaffordable)
        );
        assert_eq!(total(&observed(&poor)), [0; 3]);
        assert_eq!(observed(&poor).ledger.growth, [0; 3]);
        steps(&mut poor, 165 * FIXED_HZ);
        assert_eq!(roots(&poor).committed, 0);
        assert!(observed(&poor).tissues.is_empty());
        assert!(roots(&poor).points.is_empty() && roots(&poor).trace.0.is_empty());
    }
}

#[test]
#[ignore = "two ten-minute seed 455 duels with automatic rooting"]
fn bounded_rooting_through_combat_and_aftermath() {
    for shape in SHAPES {
        let mut game = duel(shape, Preset::Recovering);
        let mut balance = Balance::default();
        let mut profile = Profile::default();
        let mut peaks = [0; 7];
        let mut capped = 0;
        let mut ended = None;
        for sec in 1..=600 {
            for _ in 0..FIXED_HZ {
                profile.measure(|| steps(&mut game, 1));
                let g = game.grass().unwrap();
                let r = roots(&game);
                let work = [
                    r.points.len(),
                    r.trace.0.len(),
                    r.offsets.len(),
                    g.carriers.clips.len(),
                    game.body_count(),
                    game.loose_cells(),
                    game.fragment_count(),
                ];
                for (max, value) in peaks.iter_mut().zip(work) {
                    *max = (*max).max(value);
                }
                assert!(
                    work[0] <= CAPACITY
                        && work[1] <= 2 * CAPACITY
                        && work[2] <= CAPACITY
                        && work[3] <= CAPACITY
                );
                assert!(work[5] <= game.config.max_grains && work[6] <= MAX_TERRAIN_FRAGMENTS);
                if !game.fighting() {
                    let (_, shots) = ended.get_or_insert((game.tick, game.shots));
                    assert_eq!(*shots, game.shots);
                }
            }
            let o = observed(&game);
            assert_eq!(o.tick, sec);
            assert!(o.tissues.len() <= CAPACITY && o.ledger.results.len() <= PATCHES);
            capped += usize::from(o.tissues.len() == CAPACITY);
            balance.check(game.grass().unwrap(), &o);
            game.audit().unwrap();
        }
        assert!(ended.is_some() && capped > 0);
        let g = game.grass().unwrap();
        let d = g.damage_stats().unwrap();
        assert_eq!((g.refused, d.rejected_contacts, d.rejected_rays), (0, 0, 0));
        assert_eq!(roots(&game).committed, 1);
        for name in ["grass_rooting", "world_step"] {
            assert_eq!(profile.samples()[name].calls, 36000);
        }
        for name in ["grass_biology", "grass_light"] {
            assert_eq!(profile.samples()[name].calls, 600);
        }
        eprintln!(
            "{shape:?} 455 peaks={peaks:?} result={ended:?} capped={capped} final={} retired={} commits={} clips={} shots={}",
            g.observe().tissues.len(),
            g.retired,
            roots(&game).committed,
            g.carriers.clips.len(),
            game.shot_observations().len()
        );
    }
}

fn break_tissue(s: &mut ScorchedState, id: u64) {
    let damage = s.duel.grass.as_mut().unwrap().damage.as_mut().unwrap();
    assert!(damage.absorb(engine_rapier::grass::damage::TISSUE | id, 1.));
    s.duel.finish_grass_damage(&s.physics, &[]);
    assert_eq!(tissue(&observed(s), id).health, 0);
}

#[test]
fn the_shoot_can_power_a_new_root_but_needs_a_live_runner_and_light() {
    for shape in SHAPES {
        for aftermath in [false, true] {
            let mut lit = small_bed(shape, true, 5);
            if aftermath {
                let tank = &mut lit.duel.tanks[0];
                tank.absorb(tank.armor.remaining());
            }
            steps(&mut lit, FIXED_HZ / 2);
            assert_ne!(lit.fighting(), aftermath);
            let mut shade = lit.clone();
            let at = shade.grass().unwrap().pose(2).unwrap().position;
            screen(&mut shade, at + Vec2::Y * 4.);
            let mut orphan = lit.clone();
            break_tissue(&mut orphan, 1);
            for s in [&mut lit, &mut shade, &mut orphan] {
                steps(s, FIXED_HZ * 2 - FIXED_HZ / 2);
            }
            assert_eq!(lit.grass().unwrap().sunlight(2).unwrap().intensity, 1000.);
            assert_eq!(shade.grass().unwrap().sunlight(2).unwrap().intensity, 0.);
            assert_eq!(
                roots(&lit).committed,
                1,
                "{shape:?} {:?}",
                roots(&lit).inspect()
            );
            assert_eq!(roots(&shade).committed, 0);
            assert_eq!(roots(&orphan).committed, 0);
            assert_eq!(total(&observed(&shade))[2], 0);
            assert!(tissue(&observed(&orphan), 2).support.is_none());
            assert!(roots(&orphan).policy.attempt(2).is_none());
            steps(&mut lit, 10 * FIXED_HZ);
            assert!(
                observed(&lit).tissues.len() > 3,
                "{shape:?} {:?}",
                observed(&lit).ledger
            );
        }
    }
}

#[test]
fn losing_the_tip_or_the_parent_interrupts_work_and_breaking_a_paid_root_never_refunds_it() {
    for shape in SHAPES {
        let mut s = small_bed(shape, false, 10);
        steps(&mut s, FIXED_HZ);
        let site = roots(&s).policy.attempt(1).unwrap().site;
        let mut crater = s.clone();
        assert!(release(&mut crater, 0, site.below().unwrap()));
        assert!(roots(&crater).policy.attempt(1).is_none());
        steps(&mut crater, FIXED_HZ);
        assert_eq!(roots(&crater).committed, 0);
        let mut hit = s.clone();
        break_tissue(&mut hit, 1);
        assert!(roots(&hit).policy.attempt(1).is_none());
        steps(&mut hit, FIXED_HZ);
        assert_eq!(roots(&hit).committed, 0);
        steps(&mut s, FIXED_HZ + 1);
        assert_eq!(roots(&s).committed, 1);
        let mut carried = s.clone();
        assert!(release(&mut carried, 0, site.below().unwrap()));
        let o = observed(&carried);
        let moved = tissue(&o, 2);
        assert!(moved.support.is_some() && moved.support != Some(site.support));
        assert_eq!(moved.cell, [0, 0]);
        assert_eq!(roots(&carried).committed, 1);
        assert_eq!(total(&o), [2; 3]);
        steps(&mut carried, 4 * FIXED_HZ);
        let settled = observed(&carried);
        assert_eq!(carried.loose.deposited_cells(), 1);
        assert_eq!(tissue(&settled, 2).support, Some(site.support));
        assert_eq!(tissue(&settled, 2).cell, site.below().unwrap());
        assert!(settled.ledger.roots[&2].eligible);
        assert_eq!(roots(&carried).committed, 1);
        let before = total(&observed(&s));
        break_tissue(&mut s, 2);
        assert!(tissue(&observed(&s), 1).support.is_none());
        assert!(roots(&s).offsets.is_empty());
        assert_eq!(observed(&s).ledger.growth, [6; 3]);
        assert!(
            total(&observed(&s))
                .iter()
                .zip(before)
                .all(|(&left, right)| left <= right)
        );
        steps(&mut s, 3 * FIXED_HZ);
        assert_eq!(roots(&s).committed, 1);
    }
}

#[test]
fn a_glancing_pass_does_not_start_the_settling_timer() {
    for shape in SHAPES {
        let mut s = small_bed(shape, false, 10);
        let g = s.duel.grass.as_mut().unwrap();
        let p = g.carriers.poses.get_mut(&1).unwrap();
        p.position.y -= 0.51;
        p.velocity = Vec2::new(12., -1.);
        let start = p.position;
        steps(&mut s, 4);
        let end = s.grass().unwrap().pose(1).unwrap();
        assert!(
            end.position.x - start.x > 0.45,
            "{shape:?} {start:?} {end:?}"
        );
        assert!(roots(&s).policy.attempt(1).is_none());
        assert!(roots(&s).points.is_empty());
    }
}

#[test]
fn a_slice_keeps_the_settling_clock_in_its_own_frame() {
    use engine_rapier::terrain::PreparedRelease;
    use engine_terrain::{Brush, EditMode, TerrainEdit};
    for shape in SHAPES {
        let mut s = small_bed(shape, false, 10);
        steps(&mut s, FIXED_HZ);
        let first = *roots(&s).policy.attempt(1).unwrap();
        let [x, y] = first.site.cell;
        let edits =
            [(-3, -3, 3, -3), (-3, -2, -3, 3), (3, -2, 3, 3)].map(|(a, b, c, d)| TerrainEdit {
                brush: Brush::Capsule {
                    start: CellCoord::new(x + a, y + b),
                    end: CellCoord::new(x + c, y + d),
                    radius: 0,
                },
                mode: EditMode::Remove,
            });
        let plan = PreparedRelease::new(&s.terrain[0].terrain, &edits).unwrap();
        assert!(s.duel.commit_releases(&mut s.physics, vec![(0, plan)]));
        let next = *roots(&s).policy.attempt(1).unwrap();
        assert_ne!(next.site.support, first.site.support);
        assert_ne!(next.site.cell, first.site.cell);
        assert_eq!(first.growth, next.growth);
        assert_eq!(first.settled, next.settled);
        let slab = transfer::body(next.site.support);
        assert!(s.physics.set_velocity(slab, Vec2::new(0., 13.), 0., true));
        steps(&mut s, FIXED_HZ);
        assert_eq!(
            roots(&s).last,
            Some((2, 1, next.site)),
            "{shape:?} {:?}",
            roots(&s).inspect()
        );
        assert!(s.grass().unwrap().pose(1).unwrap().velocity.length() > 1.);
        assert_eq!(tissue(&observed(&s), 2).support, Some(next.site.support));
    }
}

#[test]
fn a_full_bed_or_a_new_neighbor_refuses_a_root_without_eviction_or_spending() {
    for shape in SHAPES {
        let mut full = bed_with_limit(shape, false, 10, 1);
        let mut occupied = small_bed(shape, false, 10);
        steps(&mut occupied, FIXED_HZ);
        let site = roots(&occupied).policy.attempt(1).unwrap().site;
        let mut g = occupied.duel.grass.take().unwrap();
        let land = Land::new(&occupied.duel, &occupied.physics);
        let env = Habitat {
            land,
            light: None,
            current: &[],
            carriers: &g.carriers,
        };
        let id = g
            .plants
            .seed(
                plants::grass::POLICY,
                Role::Root,
                2,
                site.below().unwrap(),
                Some(site.support),
                [10; 3],
                &env,
            )
            .unwrap();
        g.bind(land);
        occupied.duel.grass = Some(g);
        steps(&mut full, 2 * FIXED_HZ);
        steps(&mut occupied, FIXED_HZ);
        for (s, reason) in [
            (&full, plants::Rejection::TissueLimit),
            (&occupied, plants::Rejection::Space),
        ] {
            let o = observed(s);
            assert_eq!(roots(s).committed, 0);
            assert_eq!(
                roots(s).policy.attempt(1).unwrap().phase,
                Phase::Refused(reason)
            );
            assert_eq!(o.ledger.growth, [0; 3]);
            assert_eq!(tissue(&o, 1).stores, [8; 3]);
            assert!(tissue(&o, 1).support.is_none());
        }
        assert_eq!(tissue(&observed(&occupied), id).cell, site.below().unwrap());
    }
}

#[test]
fn the_rooted_runner_stays_visible_when_two_others_land_in_the_same_spot() {
    use engine_common::RenderPrimitive;

    let mut s = duel(GrainShape::Hexagon, Preset::Recovering);
    steps(&mut s, 22 * FIXED_HZ);
    let at = s.grass().unwrap().pose(35).unwrap().position;
    let frame = ScorchedScenario::render_frame(&s);
    let mut colors = Vec::new();
    for layer in frame.layers {
        for primitive in layer.primitives {
            if let RenderPrimitive::Polygon(p) = primitive
                && p.points.len() == 4
                && p.points
                    .iter()
                    .all(|v| Vec2::new(v.x, v.y).distance_to(at) < CELL_SIZE * 0.5)
            {
                colors.push((layer.z, p.fill.unwrap().color));
            }
        }
    }
    colors.sort_by_key(|&(z, _)| z);
    assert_eq!(colors.len(), 3);
    assert!(colors[0].1.r > colors[0].1.g && colors[1].1.r > colors[1].1.g);
    assert!(colors[2].0 > colors[1].0 && colors[2].1.g > colors[2].1.r);
}
