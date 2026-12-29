use super::*;

fn cushions(o: &plants::Observation) -> impl Iterator<Item = &Tissue> {
    o.tissues.iter().filter(|t| t.role == Role::Moss)
}

#[test]
fn seeded_shelves_preserve_grass_physics_and_start_on_finite_reserves() {
    for shape in SHAPES {
        let mut sizes = [0; PATCHES + 1];
        let mut tried = 0;
        for seed in 0..64 {
            let s = ScorchedState::moss_trial(shape, seed);
            let ordinary = ScorchedState::grass_trial(shape, seed);
            assert_eq!(
                s.duel.observe(&s.physics).payload,
                ordinary.duel.observe(&ordinary.physics).payload
            );
            assert_eq!(
                (s.body_count(), s.collider_count()),
                (ordinary.body_count(), ordinary.collider_count())
            );
            let g = s.grass().unwrap();
            let o = g.observe();
            let bed = g.moss.as_ref().unwrap();
            let count = bed.patches.len();
            let soil = ground(&s.duel, &s.physics).unwrap();
            assert!(bed.placement.attempts <= PATCHES * 50);
            assert_eq!(
                bed.placement.attempts,
                count + bed.placement.refused + bed.placement.occupied + bed.placement.no_shelf
            );
            tried += bed.placement.attempts;
            sizes[count] += 1;
            let base = observed(&ordinary);
            assert_eq!(&o.tissues[..base.tissues.len()], &base.tissues);
            assert_eq!(cushions(&o).count(), count * 2);
            assert_eq!(total(&o), total(&base).map(|n| n + 24 * count as u64));
            for t in cushions(&o) {
                let face = bed.hill.contact(&soil, t.cell).unwrap();
                assert_eq!(face.up, [0, 1]);
                assert_eq!(face.material, DIRT);
                assert_eq!(t.stores, [12; 3]);
                assert_eq!(t.support, Some(soil.assembly.plant_support()));
            }
            assert_eq!(o.ledger.intake, [0; 3]);
        }
        println!("{shape:?} patches {sizes:?}, tried {tried}");
        assert!(sizes[3] >= 60);
    }
}

fn drive(s: &mut ScorchedState, speed: f32, frames: u32) {
    let actions = [ScorchedAction::Controls(Controls {
        drive: speed,
        ..Default::default()
    })
    .encode()];
    for _ in 0..frames {
        ScorchedScenario::step(s, &actions, Duration::from_secs_f32(DT));
    }
}
#[test]
fn one_ledger_pays_for_surface_spread_without_overwriting_grass() {
    for shape in SHAPES {
        let mut s = ScorchedState::moss_trial(shape, 309);
        let initial = observed(&s);
        let mut repeat = ScorchedState::moss_trial(shape, 309);
        s.command(Command::Fire);
        steps(&mut s, FIXED_HZ - 1);
        assert_eq!(initial, observed(&s));
        let before = s.grass().unwrap().inspection();
        for _ in 0..3 {
            let _ = ScorchedScenario::render_frame(&s);
            ScorchedScenario::step(&mut s, &[], Duration::ZERO);
            assert_eq!(before, s.grass().unwrap().inspection());
        }
        steps(&mut s, 1);
        let first = observed(&s);
        assert_eq!(first.ledger.surfaces.len(), 6);
        assert!(
            first
                .ledger
                .surfaces
                .values()
                .all(|c| c.eligible && c.offered == [2, 2, 0] && c.accepted == c.offered)
        );
        assert_eq!(first.ledger.growth, [26; 3]); // three runners plus one cushion
        assert_eq!(cushions(&first).count(), 7);
        let child = cushions(&first).last().unwrap();
        assert!(cushions(&initial).any(|t| t.organism == child.organism
            && t.cell[0].abs_diff(child.cell[0]) + t.cell[1].abs_diff(child.cell[1]) == 1));
        assert_eq!(s.grass().unwrap().inspection()["rays"], 15);
        let mut last = initial.clone();
        let mut occupied = false;
        for tick in 1..=17 {
            if tick > 1 {
                steps(&mut s, FIXED_HZ);
            }
            steps(&mut repeat, FIXED_HZ);
            let g = s.grass().unwrap();
            let o = g.observe();
            assert_eq!(o.tick, tick);
            assert_eq!(g.inspection(), repeat.grass().unwrap().inspection());
            assert!(o.tissues.len() <= CAPACITY && o.ledger.results.len() <= PATCHES + 1);
            assert!(g.inspection()["rays"].as_u64().unwrap() <= CAPACITY as u64);
            assert_eq!(g.refused, 0);
            let bed = g.moss.as_ref().unwrap();
            assert!(bed.last.decisions.len() <= 4 * 24);
            occupied |= bed.last.decisions.iter().any(|d| {
                d.limit == plants::Limit::Occupied
                    && last
                        .tissues
                        .iter()
                        .any(|t| t.cell == d.cell && t.role == Role::Shoot)
            });
            for t in &last.tissues {
                assert!(o.tissues.iter().any(|n| n.id == t.id
                    && n.health == 100
                    && n.cell == t.cell
                    && n.role == t.role));
            }
            for i in 0..3 {
                assert_eq!(
                    total(&last)[i] + o.ledger.intake[i],
                    total(&o)[i] + o.ledger.maintenance[i] + o.ledger.growth[i] + o.ledger.loss[i]
                );
            }
            last = o;
        }
        assert!(occupied);
        assert_eq!(last.tissues.len(), CAPACITY);
        assert_eq!(cushions(&last).count(), 9);
        assert!(
            s.grass()
                .unwrap()
                .moss
                .as_ref()
                .unwrap()
                .last
                .decisions
                .iter()
                .all(|d| d.limit == plants::Limit::Population)
        );
        assert_eq!(s.shots, 0);
        s.command(Command::Reset);
        assert_eq!(observed(&s), initial);
    }
}

#[test]
fn a_moving_tank_casts_real_shade_and_cannot_supply_a_surface() {
    let mut s = ScorchedState::moss_trial(GrainShape::Hexagon, 21);
    steps(&mut s, FIXED_HZ * 8);
    drive(&mut s, 1., FIXED_HZ * 2);
    steps(&mut s, FIXED_HZ * 3);
    let o = observed(&s);
    let g = s.grass().unwrap();
    let bed = g.moss.as_ref().unwrap();
    let mut env = Habitat::new(Land::new(&s.duel, &s.physics), &g.carriers);
    env.hill = Some(bed.hill);
    let tank = s.tanks[0].body;
    let shaded: Vec<_> = cushions(&o).filter(|t| t.shade_ticks > 0).collect();
    assert!(
        shaded
            .iter()
            .any(|t| !env.space_available(t.cell, Role::Moss, 1))
    );
    assert!(shaded.len() >= 2);
    for t in shaded {
        assert!(o.ledger.surfaces[&t.id].eligible);
        assert_eq!(
            g.sunlight(t.id).unwrap().first_blocker.unwrap().0,
            tank.entity.value()
        );
        let fake = Support {
            body: tank.entity.value(),
            ..bed.hill.support
        };
        assert!(!env.space_available_on(Some(fake), t.cell, Role::Moss, 1));
    }
    assert!(
        o.tissues
            .iter()
            .any(|t| t.role == Role::Shoot && t.shade_ticks > 0)
    );
    drive(&mut s, -1., FIXED_HZ * 2);
    steps(&mut s, FIXED_HZ * 3);
    assert!(cushions(&observed(&s)).all(|t| t.shade_ticks == 0 && t.health == 100));
}

#[test]
fn local_darkness_outlasts_shared_food_but_can_be_reversed_before_death() {
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    let pair = s.grass().unwrap().moss.as_ref().unwrap().patches[1].clone();
    let id = pair.tissues[0];
    let at = s.grass().unwrap().pose(id).unwrap().position + Vec2::Y * 4.;
    let cover = screen(&mut s, at);
    let local = |state: &ScorchedState| {
        observed(state)
            .tissues
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    };
    steps(&mut s, FIXED_HZ * 61);
    let dark = local(&s);
    assert_eq!((dark.shade_ticks, dark.health), (61, 99));
    assert_eq!(
        s.grass()
            .unwrap()
            .sunlight(id)
            .unwrap()
            .first_blocker
            .unwrap()
            .0,
        cover.entity.value()
    );
    let mut rescued = s.clone();
    assert!(rescued.physics.remove_entity(cover.entity));
    steps(&mut rescued, FIXED_HZ);
    assert_eq!(
        (local(&rescued).shade_ticks, local(&rescued).health),
        (0, 100)
    );
    steps(&mut s, FIXED_HZ * 99);
    assert_eq!(local(&s).health, 0);
    assert!(
        cushions(&observed(&s))
            .any(|t| t.organism == pair.organism && t.health == 100 && t.stores[2] > 0)
    );
    assert!(s.physics.remove_entity(cover.entity));
    steps(&mut s, FIXED_HZ * 5);
    assert!(!cushions(&observed(&s)).any(|t| t.id == id));
}

#[test]
fn one_paid_winner_for_a_gap_between_shoots_even_at_the_tissue_limit() {
    use plants::Rejection;
    for (start, winner, price) in [(0, Role::Moss, 20), (4, Role::Shoot, 4)] {
        let mut s = ScorchedState::moss_trial(GrainShape::Hexagon, 309);
        let mut g = s.duel.grass.take().unwrap();
        let land = Land::new(&s.duel, &s.physics);
        let mut env = Habitat::new(land, &g.carriers);
        let bed = g.moss.as_mut().unwrap();
        env.hill = Some(bed.hill);
        let grass = g.patches[0].1.clone();
        let [x, y] = grass.origin;
        let moss =
            plants::moss::Moss::new(Default::default(), [x - 1, y + 1], grass.support).unwrap();
        // Give the field one last free slot. A grass root and its moss
        // neighbor both have enough food to claim the opening above it.
        let mut plants = Plants::new(
            plants::Config {
                max_tissues: 7,
                max_organisms: 4,
                max_intents: 2,
                ..plants::grass::physiology()
            },
            309,
        )
        .unwrap();
        for i in 0..start {
            plants.tick(i, false, 1, &[], &env).unwrap();
        }
        grass.plant(&mut plants, &env).unwrap();
        moss.place(&mut plants, &env).unwrap();
        let mut blade = plants::grass::established_patch(grass.up);
        blade.tissues.truncate(2);
        blade.connections.truncate(1);
        for col in [x - 2, x + 1] {
            plants
                .admit(&blade, [col, y], Some(grass.support), &env)
                .unwrap();
        }
        let before = plants.observe();
        g.patches = vec![(before.tissues[0].organism, grass)];
        bed.policy = Some(moss);
        bed.patches.clear();
        g.plants = plants;
        g.bind(land);
        s.duel.grass = Some(g);
        steps(&mut s, FIXED_HZ);
        let o = observed(&s);
        assert_eq!(s.grass().unwrap().moss.as_ref().unwrap().simultaneous, 1);
        assert_eq!(o.tissues.len(), 7);
        assert_eq!(o.ledger.results, vec![Ok(()), Err(Rejection::Space)]);
        assert_eq!(o.ledger.growth, [price; 3]);
        let n = o.tissues.last().unwrap();
        assert_eq!((n.cell, n.role), ([x, y + 1], winner));
        for t in &before.tissues {
            assert!(
                o.tissues
                    .iter()
                    .any(|p| p.id == t.id && p.role == t.role && p.health == 100)
            );
        }
        steps(&mut s, FIXED_HZ);
        let sun = s.grass().unwrap().sunlight(n.id).unwrap();
        assert_eq!(sun.intensity, engine_core::lighting::FULL_SUN);
        assert_eq!(
            observed(&s).ledger.surfaces.contains_key(&n.id),
            winner == Role::Moss
        );
    }
}

#[test]
fn rock_requires_a_natural_hill_and_the_exact_live_support() {
    use crate::response::seam::SANDSTONE;
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    let dirt: Vec<_> = (0..FIELD_WIDTH as i32)
        .flat_map(|x| (0..FIELD_HEIGHT as i32).map(move |y| CellCoord::new(x, y)))
        .filter(|&at| s.terrain[0].terrain.cell(at).unwrap().material == DIRT)
        .collect();
    paint(&mut s, &dirt, SANDSTONE);
    let g = s.grass().unwrap();
    let land = Land::new(&s.duel, &s.physics);
    let r = ground(&s.duel, &s.physics).unwrap();
    let bed = g.moss.as_ref().unwrap();
    let patch = &bed.patches[0];
    let mut env = Habitat::new(land, &g.carriers);
    let site = patch.origin;
    let [x, y] = site;
    let probe = cushions(&observed(&s)).next().unwrap().clone();
    assert!(r.exposure(&probe).surface_contact);
    assert!(r.soil([x, y - 1]).is_none());
    // Neither a solid neighbor alone nor a registered matching ID
    // authorizes a site. The host has to supply the natural rock layer.
    assert!(!env.space_available(site, Role::Moss, 1));
    env.hill = Some(bed.hill);
    assert!(!env.exposure(&probe).surface_contact);
    assert!(!env.space_available(site, Role::Moss, 1));
    let hill = super::super::moss::Hill {
        rock: Some(SANDSTONE),
        ..bed.hill
    };
    env.hill = Some(hill);
    assert!(env.space_available(site, Role::Moss, 1));
    // Replacing the material cannot convert the old dirt attachment
    // into a rock attachment. Admit a new pair on the authorized rock.
    assert!(!env.exposure(&probe).surface_contact);
    assert!(!env.space_available([x, y + 6], Role::Moss, 1));
    assert!(!env.space_available([x, y - 1], Role::Moss, 1));
    let stale = Support {
        generation: hill.support.generation + 1,
        ..hill.support
    };
    assert!(!env.space_available_on(Some(stale), site, Role::Moss, 1));
    assert!(
        !env.exposure(&Tissue {
            support: Some(stale),
            ..probe.clone()
        })
        .surface_contact
    );
    let mut carriers = Carriers::default();
    let mut plants = Plants::new(plants::grass::physiology(), 309).unwrap();
    let pair = plants::moss::established_pair([0, 1], [24; 3]);
    plants.admit(&pair, site, Some(hill.support), &env).unwrap();
    for t in plants.observe().tissues {
        carriers
            .mats
            .insert(t.id, hill.contact(&r, t.cell).unwrap());
    }
    env.carriers = &carriers;
    plants.tick(0, false, 1, &[], &env).unwrap();
    let o = plants.observe();
    assert_eq!(o.ledger.intake, [4, 4, 0]);
    assert_eq!(o.ledger.surfaces.len(), 2);
    assert!(o.ledger.roots.is_empty());
}

#[test]
fn removing_deep_shade_cannot_reseed_a_dead_patch() {
    let mut s = ScorchedState::moss_trial(GrainShape::Hexagon, 309);
    let pair = s.grass().unwrap().moss.as_ref().unwrap().patches[0].clone();
    let at = s.grass().unwrap().pose(pair.tissues[0]).unwrap().position + Vec2::Y * 4.;
    let id = PhysicsId::new(800_316);
    let cover = ColliderSpec::cuboid(ColliderId::new(id, ColliderRole::PRIMARY, 0), 1., 0.08);
    assert!(s.physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            position: at,
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[cover]
    ));
    steps(&mut s, 61 * FIXED_HZ);
    let o = observed(&s);
    assert!(
        cushions(&o)
            .any(|t| t.organism == pair.organism && t.shortage_ticks > 0 && t.shade_ticks == 61)
    );
    steps(&mut s, 99 * FIXED_HZ);
    let o = observed(&s);
    assert_eq!(
        cushions(&o)
            .filter(|t| t.organism == pair.organism && t.health == 0)
            .count(),
        2
    );
    assert!(s.physics.remove_entity(id));
    steps(&mut s, 20 * FIXED_HZ);
    let o = observed(&s);
    assert!(!cushions(&o).any(|t| t.organism == pair.organism));
    assert!(cushions(&o).any(|t| t.health == 100));
}

#[test]
fn a_passing_blade_blocks_light_but_cannot_give_moss_a_foothold() {
    use engine_core::plants::grass::transfer::Destination;
    use engine_rapier::grass::clipping::Clipping;
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    steps(&mut s, FIXED_HZ - 1);
    let mut g = s.duel.grass.take().unwrap();
    let o = g.observe();
    let blade = o.tissues.iter().find(|t| t.role == Role::Shoot).unwrap();
    let moss = cushions(&o).next().unwrap();
    let land = Land::new(&s.duel, &s.physics);
    let cut = g.plants.transfer_ground_plants(|t| {
        if t.id == blade.id {
            Destination::Free
        } else {
            Destination::Attached(t.support.unwrap(), t.cell)
        }
    });
    assert_eq!(cut.released, vec![vec![blade.id]]);
    g.bind(land);
    g.carriers.clips.push(Clipping::new(vec![blade.id], None));
    let at = g.pose(moss.id).unwrap().position + Vec2::Y * (6. * CELL_SIZE);
    g.carriers.poses.get_mut(&blade.id).unwrap().position = at;
    let mut env = Habitat::new(land, &g.carriers);
    env.hill = Some(g.moss.as_ref().unwrap().hill);
    assert!(!env.space_available([moss.cell[0], moss.cell[1] + 7], Role::Moss, 1));
    s.duel.grass = Some(g);
    steps(&mut s, 1);
    let g = s.grass().unwrap();
    let sun = g.sunlight(moss.id).unwrap();
    let blocker = sun.first_blocker.unwrap();
    assert_eq!((blocker.0, blocker.1), (OPTICAL_NAMESPACE, blade.id));
    assert_eq!(sun.intensity, 0.);
    assert!(g.observe().ledger.surfaces[&moss.id].eligible);
    steps(&mut s, FIXED_HZ);
    assert!(s.grass().unwrap().sunlight(moss.id).unwrap().intensity > 0.);
}

fn labels(s: &ScorchedState) -> Vec<String> {
    use engine_common::RenderPrimitive;
    ScorchedScenario::render_frame(s)
        .layers
        .into_iter()
        .flat_map(|l| l.primitives)
        .filter_map(|p| match p {
            RenderPrimitive::Text(t) => Some(t.text),
            _ => None,
        })
        .collect::<Vec<_>>()
}

#[test]
fn the_enlarged_view_follows_tank_selection_and_keeps_the_guns_parked() {
    let mut s = ScorchedState::moss_trial(GrainShape::Hexagon, 21);
    let initial = observed(&s);
    assert!(labels(&s).iter().any(|l| l == "Sampling light and soil"));
    steps(&mut s, FIXED_HZ * 8);
    drive(&mut s, 1., FIXED_HZ * 2);
    steps(&mut s, FIXED_HZ * 3);
    let first = labels(&s);
    assert!(first.iter().any(|l| l == "0 in sun  ·  4 shaded"));
    assert!(first.iter().any(|l| l == "Cut hills"));
    assert!(first.iter().any(|l| l == "Live fire"));
    let button = |s: &ScorchedState, x| {
        render::grass_button(Vec2::new(x, -28.), s.grass().unwrap()).unwrap()
    };
    assert_eq!(button(&s, -13.), Command::Select);
    s.command(button(&s, -13.));
    assert!(labels(&s).iter().any(|l| l.ends_with("·  0 shaded")));
    s.command(button(&s, 36.));
    assert_eq!(observed(&s), initial);
}

mod craters;
mod ground_changes;
