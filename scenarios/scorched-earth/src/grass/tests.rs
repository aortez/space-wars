use super::*;

const SHAPES: [GrainShape; 2] = [GrainShape::Round, GrainShape::Hexagon];

fn client(seed: u64) -> ScorchedState {
    client_with(seed, ScorchedConfig::default().grass)
}

pub(super) fn client_with(seed: u64, grass: Preset) -> ScorchedState {
    ScorchedScenario::init(
        ScorchedConfig {
            grass,
            cpu_footing: [true; 2],
            cpu_policy: [CpuPolicy::Reactive; 2],
            course_goal_driving: true,
            ..Default::default()
        },
        seed,
    )
}

fn configured(config: ScorchedConfig) -> ScorchedState {
    ScorchedState::new(
        ScorchedConfig {
            grass: Preset::Trial,
            cpu_driving: false,
            ..config
        },
        309,
    )
}

pub(super) fn steps(state: &mut ScorchedState, n: u32) {
    for _ in 0..n {
        ScorchedScenario::step(state, &[], Duration::from_secs_f32(DT));
    }
}

fn observed(state: &ScorchedState) -> plants::Observation {
    state.grass().unwrap().observe()
}

fn live_shoots(s: &ScorchedState, patch: u64) -> usize {
    observed(s)
        .tissues
        .iter()
        .filter(|t| t.organism == patch && t.health > 0 && t.role == Role::Shoot)
        .count()
}

fn play_to_result(s: &mut ScorchedState) {
    s.command(Command::Demo);
    for _ in 0..55 * FIXED_HZ {
        steps(s, 1);
        if !s.fighting() {
            return;
        }
    }
    panic!("duel did not end");
}

pub(super) fn total(o: &plants::Observation) -> plants::Resources {
    let seed = o
        .grass_seeds
        .pending
        .as_ref()
        .map_or([0; 3], |s| s.grass.traits.starting_reserves);
    std::array::from_fn(|i| seed[i] + o.tissues.iter().map(|t| t.stores[i]).sum::<u64>())
}

#[test]
fn sparse_placement_preserves_both_hill_fields_tanks_and_rng() {
    for shape in SHAPES {
        for seed in [0, 1, 7, 17, 42, 309, 991] {
            let s = ScorchedState::grass_trial(shape, seed);
            let ordinary = ScorchedState::new(
                ScorchedConfig {
                    grass: Preset::Bare,
                    ..s.config
                },
                seed,
            );
            assert!(ordinary.grass().is_none());
            assert_eq!(
                s.duel.observe(&s.physics).payload,
                ScorchedScenario::observe(&ordinary).payload
            );
            let g = s.grass().unwrap();
            assert_eq!(
                g.patches.len(),
                PATCHES,
                "seed {seed}, {shape:?}, {:?}",
                g.placement
            );
            assert!(g.placement.attempts <= FIELD_WIDTH as usize);
            let o = g.observe();
            assert_eq!(o.tissues.len(), PATCHES * 8);
            assert_eq!(total(&o), [84 * PATCHES as u64; 3]);
            assert_eq!(o.ledger.intake, [0; 3]);
            assert_eq!(o.ledger.growth, [0; 3]);
            let soil = ground(&s.duel, &s.physics).unwrap();
            for (_, [x, y]) in g.origins() {
                let center = foot(&soil, [x, y + 1]);
                for (i, tank) in s.tanks.iter().enumerate() {
                    assert!(
                        (center.x - s.physics.motion(tank.body).unwrap().position.x).abs() >= 4.
                    );
                    assert!(center.distance_to(s.barrel(i).muzzle) >= 3.);
                }
            }
            for t in &o.tissues {
                assert_eq!(t.support, Some(soil.assembly.plant_support()));
                assert_eq!(soil.exposure(t).dirt_contact, t.role == Role::Root);
            }
            let repeat = ScorchedState::grass_trial(shape, seed);
            assert_eq!(repeat.grass().unwrap().inspection(), g.inspection());
        }
    }
}

#[test]
fn one_payment_boundary_with_fresh_light_and_no_render_or_pause_credit() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        let initial = observed(&s);
        steps(&mut s, FIXED_HZ - 1);
        assert_eq!(observed(&s), initial);
        let before = ScorchedScenario::observe(&s);
        for _ in 0..3 {
            let mut frame = ScorchedScenario::render_frame(&s);
            frame.camera.height *= 2.;
            ScorchedScenario::step(&mut s, &[], Duration::ZERO);
            assert_eq!(ScorchedScenario::observe(&s).payload, before.payload);
        }
        steps(&mut s, 1);
        let o = observed(&s);
        assert_eq!(o.tick, 1);
        assert_eq!(o.ledger.roots.len(), 9);
        assert!(
            o.ledger
                .roots
                .values()
                .all(|r| r.eligible && r.offered == [16, 16, 0])
        );
        assert!(o.ledger.intake.iter().all(|n| *n > 0));
        assert_eq!(
            o.tissues.iter().filter(|t| t.role == Role::Runner).count(),
            9
        );
        assert_eq!(o.ledger.growth, [6; 3]);
        for i in 0..3 {
            assert_eq!(
                total(&initial)[i] + o.ledger.intake[i],
                total(&o)[i] + o.ledger.maintenance[i] + o.ledger.growth[i] + o.ledger.loss[i]
            );
        }
        let report = s.grass().unwrap().inspection();
        assert_eq!(report["rays"], 9);
        assert_eq!(report["sample_tick"], 60);
        assert_eq!(report["refused"], 0);
        for t in &initial.tissues {
            let light = s.grass().unwrap().sunlight(t.id);
            if t.role == Role::Shoot {
                assert_eq!(light.unwrap().intensity, engine_core::lighting::FULL_SUN);
            } else {
                assert!(light.is_none());
            }
        }
        let mut fork = s.clone();
        for i in 2..=9 {
            steps(&mut s, FIXED_HZ);
            steps(&mut fork, FIXED_HZ);
            assert_eq!(observed(&s).tick, i);
            assert_eq!(
                ScorchedScenario::observe(&s).payload,
                ScorchedScenario::observe(&fork).payload
            );
        }
        assert!(
            observed(&s)
                .tissues
                .iter()
                .filter(|t| t.role == Role::Shoot)
                .count()
                > 9
        );
        assert_eq!(s.shots, 0);
        s.command(Command::Reset);
        assert_eq!(observed(&s), initial);
    }
}

fn screen(state: &mut ScorchedState, at: Vec2) -> BodyId {
    let id = PhysicsId::new(800_309);
    let body = BodyId::new(id, BodyRole::PRIMARY);
    let cover = ColliderSpec::cuboid(ColliderId::new(id, ColliderRole::PRIMARY, 0), 0.16, 0.08);
    assert!(state.physics.insert_body(
        body,
        BodySpec {
            position: at,
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[cover]
    ));
    body
}

#[test]
fn moving_an_opaque_cover_can_save_one_shoot_or_kill_it_beside_lit_neighbors() {
    let mut s = ScorchedState::grass_trial(GrainShape::Round, 309);
    let middle = observed(&s).tissues[9].clone();
    assert_eq!(middle.role, Role::Shoot);
    let at = foot(&ground(&s.duel, &s.physics).unwrap(), middle.cell) + Vec2::Y * 5.;
    let shade = screen(&mut s, at);
    let shoot = |state: &ScorchedState| {
        observed(state)
            .tissues
            .into_iter()
            .find(|t| t.id == middle.id)
            .unwrap()
    };
    steps(&mut s, FIXED_HZ);
    let dark = s.grass().unwrap().sunlight(middle.id).unwrap();
    assert_eq!(dark.first_blocker.unwrap().0, shade.entity.value());
    assert_eq!(dark.intensity, 0.);
    assert_eq!(shoot(&s).shade_ticks, 1);
    steps(&mut s, FIXED_HZ * 60);
    assert_eq!(shoot(&s).health, 99);
    let mut rescued = s.clone();
    assert!(rescued.physics.set_pose(shade, at + Vec2::X * 8., 0., true));
    steps(&mut rescued, FIXED_HZ);
    let lit = rescued.grass().unwrap().sunlight(middle.id).unwrap();
    assert_eq!(lit.first_blocker, None);
    assert_eq!(shoot(&rescued).shade_ticks, 0);
    assert_eq!(shoot(&rescued).health, 100);
    steps(&mut s, FIXED_HZ * 99);
    let o = observed(&s);
    assert_eq!(shoot(&s).health, 0);
    let others: Vec<_> = o
        .tissues
        .iter()
        .filter(|t| t.organism == middle.organism && t.id != middle.id)
        .collect();
    assert!(
        others
            .iter()
            .any(|t| t.role == Role::Shoot && t.health == 100 && t.stores[2] > 0)
    );
    assert!(
        others
            .iter()
            .filter(|t| t.role != Role::Shoot)
            .all(|t| t.shade_ticks == 0)
    );
    assert_eq!(o.tick, 160);
    assert!(o.tissues.len() <= CAPACITY);
    assert!(o.ledger.results.len() <= PATCHES);
    let report = s.grass().unwrap().inspection();
    assert!(report["rays"].as_u64().unwrap() <= CAPACITY as u64);
    assert_eq!(report["refused"], 0);
    assert!(s.physics.remove_entity(shade.entity));
    steps(&mut s, FIXED_HZ * 5);
    assert!(observed(&s).tissues.iter().all(|t| t.id != middle.id));
}

#[test]
fn the_live_tank_footprint_blocks_a_shoot_without_changing_the_dirt() {
    let mut s = ScorchedState::grass_trial(GrainShape::Hexagon, 309);
    let hull = s.tanks[0].body;
    let [x, y] = s.grass().unwrap().patches[1].1.origin;
    let soil = ground(&s.duel, &s.physics).unwrap();
    let cell = [x, y + 1];
    let position = foot(&soil, cell) + Vec2::Y * 0.5;
    let available = |s: &ScorchedState| {
        let env = Habitat::new(Land::new(&s.duel, &s.physics), &s.grass().unwrap().carriers);
        assert!(env.space_available([x, y], Role::Root, 2));
        env.space_available(cell, Role::Shoot, 2)
    };
    assert!(available(&s));
    assert!(s.physics.set_pose(hull, position, 0., true));
    assert!(!available(&s));
    assert!(s.physics.set_pose(hull, position + Vec2::X * 10., 0., true));
    assert!(available(&s));
}

#[test]
fn driving_over_the_left_patch_shades_it_until_the_tank_backs_away() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        steps(&mut s, 8 * FIXED_HZ);
        let first = s.grass().unwrap().patches[0].0;
        let drive = |s: &mut ScorchedState, drive| {
            let actions = [ScorchedAction::Controls(Controls {
                drive,
                fire: true,
                ..Default::default()
            })
            .encode()];
            for _ in 0..3 * FIXED_HZ / 2 {
                ScorchedScenario::step(s, &actions, Duration::from_secs_f32(DT));
            }
            steps(s, 3 * FIXED_HZ + FIXED_HZ / 2);
        };
        drive(&mut s, -1.);
        let o = observed(&s);
        let shaded: Vec<_> = o.tissues.iter().filter(|t| t.shade_ticks > 0).collect();
        assert!(!shaded.is_empty());
        for t in shaded {
            assert_eq!(t.organism, first);
            assert_eq!(t.role, Role::Shoot);
            assert!(
                s.grass()
                    .unwrap()
                    .sunlight(t.id)
                    .unwrap()
                    .first_blocker
                    .is_some()
            );
        }
        drive(&mut s, 1.);
        assert!(observed(&s).tissues.iter().all(|t| t.shade_ticks == 0));
        assert_eq!(s.shots, 0);
        s.command(Command::Select);
        assert_eq!(s.selected, 1);
        s.command(Command::Shape);
        assert_ne!(s.config.shape, shape);
        assert_eq!(observed(&s).tick, 0);
    }
}

fn paint(s: &mut ScorchedState, cells: &[CellCoord], material: MaterialId) {
    let f = &mut s.duel.terrain[0];
    if f.terrain.material(material).is_none() {
        f.terrain
            .register_material(Material {
                id: material,
                hardness: 100,
            })
            .unwrap();
    }
    assert_eq!(
        f.terrain.replace_material(cells, material).unwrap(),
        cells.len()
    );
    f.geometry.refresh(&f.terrain);
    f.assembly
        .synchronize(&mut s.physics, &f.terrain, &f.geometry)
        .unwrap();
    f.hash = f.terrain.hash();
}

#[test]
fn an_ineligible_hill_stops_uptake_and_fresh_dirt_does_not_plant_itself() {
    let mut s = ScorchedState::grass_trial(GrainShape::Round, 309);
    steps(&mut s, FIXED_HZ);
    let cells: Vec<_> = (0..FIELD_WIDTH as i32)
        .flat_map(|x| (0..FIELD_HEIGHT as i32).map(move |y| CellCoord::new(x, y)))
        .filter(|c| s.terrain[0].terrain.cell(*c).unwrap().material == DIRT)
        .collect();
    paint(&mut s, &cells, MaterialId(7));
    let bare = Trial::new(&s.duel, &s.physics);
    assert!(bare.patches.is_empty());
    assert!(bare.placement.attempts <= FIELD_WIDTH as usize);
    assert_eq!(bare.placement.attempts, bare.placement.no_shelf);
    steps(&mut s, 1);
    let o = observed(&s);
    assert!(!o.tissues.is_empty());
    assert!(o.tissues.iter().all(|t| t.support.is_none()));
    steps(&mut s, FIXED_HZ - 1);
    let o = observed(&s);
    assert!(o.ledger.roots.values().all(|r| !r.eligible));
    assert_eq!(o.ledger.intake[0..2], [0, 0]);
    paint(&mut s, &cells, DIRT);
    steps(&mut s, FIXED_HZ * 2);
    assert!(observed(&s).ledger.roots.values().all(|r| !r.eligible));
    assert_eq!(s.grass().unwrap().placement.attempts, 3);
}

#[test]
fn a_crater_carries_its_roots_on_the_released_dirt() {
    let mut s = ScorchedState::grass_trial(GrainShape::Hexagon, 309);
    let initial = observed(&s);
    let center = foot(
        &ground(&s.duel, &s.physics).unwrap(),
        initial.tissues[9].cell,
    );
    s.explode(center);
    steps(&mut s, FIXED_HZ);
    let o = observed(&s);
    assert!(s.impacts > 0);
    let root = o
        .tissues
        .iter()
        .find(|t| t.id == initial.tissues[8].id)
        .unwrap();
    assert!(o.ledger.roots[&root.id].eligible);
    assert_ne!(root.support, initial.tissues[8].support);
    assert!(
        o.tissues
            .iter()
            .any(|t| t.id == initial.tissues[9].id && t.support == root.support)
    );
    assert!(o.ledger.roots[&initial.tissues[0].id].eligible);
    assert!(o.ledger.roots[&initial.tissues[16].id].eligible);
    assert!(s.grass().unwrap().carriers.released > 0);
}

#[test]
fn hill_light_refuses_an_extra_batch_and_a_repeated_step() {
    use engine_core::lighting::LightingError;
    let state = ScorchedState::grass_trial(GrainShape::Round, 309);
    let soil = ground(&state.duel, &state.physics).unwrap();
    let mut publisher = LightingPublisher::default();
    let tissues = observed(&state).tissues;
    let sample = |publisher: &mut LightingPublisher, batch: &[Tissue]| {
        PlantLight::publish_terrain(
            publisher,
            60,
            full_sun(Vec2::Y),
            &soil,
            batch,
            OPTICAL_NAMESPACE,
            &|_| None,
        )
        .map(|_| ())
    };
    assert_eq!(
        sample(&mut publisher, &vec![tissues[0].clone(); CAPACITY + 1]),
        Err(LightingError::Capacity)
    );
    assert!(publisher.snapshot().is_none());
    sample(&mut publisher, &tissues).unwrap();
    assert_eq!(sample(&mut publisher, &tissues), Err(LightingError::Stale));
}

mod combat;
pub(super) mod duel;
mod moss;
mod qualification;
mod recovery;
mod seeds;
mod transfers;
