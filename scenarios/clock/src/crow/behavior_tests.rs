use super::*;
use crate::{
    ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState,
    arena::{ids::canonical::ARENA_FLOOR, mechanics_config},
    floor::responsive::ResponsiveFloor,
};
use engine_common::{ClockEventProfile, Scenario};
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
};
use engine_water::{Boundary, Parcel, PoolSpec, WaterWorld};
use std::time::Duration;

/// A world for a crow taken out of its run: its body where the test put the
/// crow, its perches, and a floor across the view, flat or the panels given.
struct Rig {
    world: PhysicsWorld,
    perches: body::Perches,
}

impl Rig {
    fn new(crow: &Crow, panels: Option<&ResponsiveFloor>) -> Self {
        let layout = crow.layout;
        let mut world = PhysicsWorld::new(mechanics_config(layout));
        match panels {
            Some(panels) => panels.insert_panels_at(&mut world, ARENA_FLOOR.start),
            None => {
                let entity = PhysicsId::new(ARENA_FLOOR.start);
                let half = Vec2::new(
                    (layout.bounds_max.x - layout.bounds_min.x) * 0.5,
                    layout.pitch,
                );
                assert!(world.insert_body(
                    BodyId::new(entity, BodyRole::PRIMARY),
                    BodySpec {
                        kind: BodyKind::Fixed,
                        position: Vec2::new(0.0, layout.floor_y - half.y),
                        ..BodySpec::default()
                    },
                    &[ColliderSpec::cuboid(
                        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                        half.x,
                        half.y,
                    )],
                ));
            }
        }
        crow.enter(&mut world);
        Self {
            world,
            perches: body::Perches::default(),
        }
    }

    /// One tick of the crow's, around a step of its world, with the perches
    /// its visit would place for it alone.
    fn step(&mut self, crow: &mut Crow, segments: &[SegmentState], env: Environment<'_>) -> bool {
        let mut feet = [None; MAX_CROWS];
        feet[usize::from(crow.member)] = Some(crow.position);
        self.perches.place(
            &mut self.world,
            &perches(crow.layout, segments, None),
            &feet,
            crow.layout,
        );
        crow.drive(&mut self.world);
        self.world.step(flight::DT);
        crow.step(segments, None, env, &self.world)
    }
}

#[test]
fn hardy_crows_finish_hops_through_rain_puddles_on_digit_tops() {
    use engine_common::{ClockFont, ClockFontSettings, ClockRainAmount};
    let mut wet_hops_by_layout = Vec::new();
    for aspect_ratio in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        let mut layout_hops = 0;
        // At the world's pull the puddles on digit tops are deeper, 1.05 cells
        // at the 95th percentile where they were 0.65, and more are beyond a
        // Hardy crow's 0.85. On portrait the first wet landing is seed 11's.
        for seed in 0..16 {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio,
                    event_profile: ClockEventProfile::Off,
                    crow_water_tolerance: ClockCrowWaterTolerance::Hardy,
                    rain_amount: ClockRainAmount::Heavy,
                    fonts: ClockFontSettings {
                        selected: ClockFont::Matrix,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                seed,
            );
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
                    ClockAction::preview_event(ClockEventKind::Crow),
                ],
                Duration::ZERO,
            );
            let layout = crate::layout::Layout::new(aspect_ratio);
            let mut depths = Vec::new();
            let mut hopping_to = None;
            let mut wet_hops = 0;
            let mut max_hops = 0;
            let mut max_escapes = 0;
            for tick in 0..CROW_TICKS {
                if tick == 180 {
                    ClockScenario::step(
                        &mut state,
                        &[ClockAction::preview_event(ClockEventKind::Rain)],
                        Duration::ZERO,
                    );
                }
                ClockScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
                if let Some(crate::ActiveEvent::Rain(rain)) = &state.active_event {
                    let depth_at = |feet: Vec2| {
                        [-0.25, 0.0, 0.25]
                            .into_iter()
                            .filter_map(|x| {
                                rain.water
                                    .sample(feet + Vec2::new(x, 0.001) * layout.pitch)
                                    .map(|sample| {
                                        (sample.surface_y - f64::from(feet.y))
                                            / f64::from(layout.pitch)
                                    })
                            })
                            .fold(0.0_f64, f64::max)
                    };
                    for p in perches(layout, &state.segments, Some(ClockEventKind::Rain))
                        .iter()
                        .flatten()
                    {
                        depths.push(depth_at(p.feet));
                    }
                    if let Some(crow) = state.crow_visit.as_ref().map(CrowVisit::first) {
                        max_hops = max_hops.max(crow.hops);
                        max_escapes = max_escapes.max(crow.escapes);
                        if let Some(Target::Digit(p)) = crow.target
                            && crow.phase == Phase::Perched
                            && hopping_to == Some(p.key)
                            && depth_at(p.feet) > 0.35
                        {
                            wet_hops += 1;
                        }
                        hopping_to = (crow.phase == Phase::Hopping)
                            .then(|| crow.target.and_then(Target::key))
                            .flatten();
                    }
                }
            }
            depths.sort_by(f64::total_cmp);
            eprintln!(
                "aspect {aspect_ratio} seed {seed}: rain depths p50={:.3} p95={:.3} p99={:.3} max={:.3} cells; {max_hops} hops, {wet_hops} wet hop landings, {max_escapes} escapes",
                depths[depths.len() / 2],
                depths[depths.len() * 95 / 100],
                depths[depths.len() * 99 / 100],
                depths.last().unwrap()
            );
            layout_hops += wet_hops;
            assert!(state.crow_state().is_none());
        }
        wet_hops_by_layout.push(layout_hops);
    }
    assert!(
        wet_hops_by_layout.iter().all(|&hops| hops > 0),
        "{wet_hops_by_layout:?}: Hardy must hop onto rain puddles, not merely remain airborne"
    );
}

fn fixture() -> (ClockState, Crow, Environment<'static>) {
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            crow_water_tolerance: ClockCrowWaterTolerance::Shy,
            ..Default::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[
            ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
            ClockAction::preview_event(ClockEventKind::Crow),
        ],
        Duration::ZERO,
    );
    let mut visit = state.crow_visit.take().unwrap();
    let mut crow = visit.take_first();
    let env = Environment {
        ground_available: true,
        water: None,
        ..Default::default()
    };
    let feet = env.ground_spots(crow.layout, crow.water_tolerance)[0].unwrap();
    crow.target = Some(Target::Ground(feet));
    crow.position = feet;
    crow.to = feet;
    crow.phase = Phase::Pecking;
    crow.duration = PECK_TICKS;
    crow.flight = Flight::default();
    (state, crow, env)
}

fn puddle(feet: Vec2, layout: Layout) -> WaterWorld {
    puddle_at_depth(feet, layout, 0.1)
}

fn puddle_at_depth(feet: Vec2, layout: Layout, depth: f64) -> WaterWorld {
    let pitch = layout.pitch;
    let mut water = WaterWorld::new(
        crate::floor::responsive::water_config(layout),
        vec![PoolSpec {
            left: f64::from(feet.x - pitch),
            column_width: f64::from(pitch * 2.0),
            bed: vec![f64::from(feet.y)],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    water
        .add_to_pool(0, f64::from(feet.x), f64::from(pitch).powi(2) * 2.0 * depth)
        .unwrap();
    water
}

#[test]
fn hardy_hops_between_puddled_digit_tops_while_shy_leaves() {
    for kind in [ClockCrowWaterTolerance::Shy, ClockCrowWaterTolerance::Hardy] {
        let (state, mut crow, env) = fixture();
        let candidates = perches(crow.layout, &state.segments, None);
        let start = candidates
            .iter()
            .flatten()
            .copied()
            .find(|p| {
                candidates.iter().flatten().any(|other| {
                    other.key != p.key
                        && (other.feet.y - p.feet.y).abs() < 0.01
                        && (other.feet.x - p.feet.x).abs() <= crow.layout.pitch * 2.1
                })
            })
            .unwrap();
        let mut water = WaterWorld::new(
            crate::floor::responsive::water_config(crow.layout),
            candidates
                .iter()
                .flatten()
                .map(|p| PoolSpec {
                    left: f64::from(p.feet.x - crow.layout.pitch * 0.4),
                    column_width: f64::from(crow.layout.pitch * 0.8),
                    bed: vec![f64::from(p.feet.y)],
                    boundaries: [Boundary::Closed; 2],
                })
                .collect(),
        )
        .unwrap();
        for (index, p) in candidates.iter().flatten().enumerate() {
            // Every possible destination carries a 0.65-cell puddle.
            water
                .add_to_pool(
                    index,
                    f64::from(p.feet.x),
                    f64::from(crow.layout.pitch).powi(2) * 0.8 * 0.65,
                )
                .unwrap();
        }
        let before = water.stats();
        let wet = Environment {
            water: Some(&water),
            ..env
        };
        crow.water_tolerance = WaterTolerance::new(kind, 0);
        crow.position = start.feet;
        crow.target = Some(Target::Digit(start));
        crow.to = start.feet;
        crow.phase = Phase::Perched;
        crow.duration = 1;
        crow.excursion_attempted = true;
        let mut rig = Rig::new(&crow, None);
        rig.step(&mut crow, &state.segments, wet);
        if kind == ClockCrowWaterTolerance::Shy {
            assert_eq!(crow.phase, Phase::Leaving);
            assert_eq!(crow.wet_departures, 1);
        } else {
            assert_eq!(crow.phase, Phase::Hopping);
            let destination = crow.target.unwrap();
            assert_ne!(destination.key(), Some(start.key));
            for _ in 0..HOP_TICKS {
                rig.step(&mut crow, &state.segments, wet);
            }
            assert_eq!(crow.phase, Phase::Perched);
            // On the perch, as the solver holds it there.
            let rest = crow.position - destination.feet();
            assert!(rest.length() < crow.layout.pitch * 0.02, "{rest:?}");
            assert_eq!(crow.hops, 1);
            assert_eq!(crow.wet_departures, 0);
        }
        assert_eq!(water.stats(), before);
    }
}

#[test]
fn hardy_crow_accepts_shallow_puddles_but_still_leaves_deep_water_or_lost_support() {
    for kind in [ClockCrowWaterTolerance::Shy, ClockCrowWaterTolerance::Hardy] {
        for depth in [0.1, 0.5, 0.8, 1.2] {
            let (state, mut crow, env) = fixture();
            crow.water_tolerance = WaterTolerance::new(kind, 0);
            let water = puddle_at_depth(crow.position, crow.layout, depth);
            let wet = Environment {
                water: Some(&water),
                ..env
            };
            let should_leave = kind == ClockCrowWaterTolerance::Shy || depth > 0.85;
            assert_eq!(
                wet.ground_spots(crow.layout, crow.water_tolerance)[0].is_none(),
                should_leave
            );
            Rig::new(&crow, None).step(&mut crow, &state.segments, wet);
            assert_eq!(crow.phase == Phase::Leaving, should_leave);
            assert_eq!(crow.wet_departures, u32::from(should_leave));
            if !should_leave {
                crow.synchronize(
                    &state.segments,
                    None,
                    Environment {
                        ground_available: false,
                        ..wet
                    },
                );
                assert_eq!(
                    crow.phase,
                    Phase::Leaving,
                    "hardiness must not override support"
                );
                assert!(crow.target.is_none());
            }
        }
    }
}

#[test]
fn hardy_crow_tolerates_ten_times_the_spray_but_eventually_gets_soaked() {
    let mut departure_ticks = Vec::new();
    for kind in [ClockCrowWaterTolerance::Shy, ClockCrowWaterTolerance::Hardy] {
        let (state, mut crow, env) = fixture();
        crow.water_tolerance = WaterTolerance::new(kind, 0);
        // Keep the bird resting under a steady, full-contact stream so the
        // normal end of a pecking visit does not interrupt this sensor test.
        crow.duration = 600;
        let mut water = puddle(crow.position, crow.layout);
        water.reclaim();
        water
            .add_falling(Parcel {
                position: crow.position + Vec2::new(0.0, crow.layout.pitch * 0.6),
                velocity: Vec2::new(0.0, -40.0),
                volume: f64::from(crow.layout.pitch).powi(2) * 0.03,
                duration: 1.0 / 60.0,
                horizontal_bounds: None,
            })
            .unwrap();
        let wet = Environment {
            water: Some(&water),
            ..env
        };
        assert_eq!(
            wet.ground_spots(crow.layout, crow.water_tolerance)[0].is_some(),
            kind == ClockCrowWaterTolerance::Hardy
        );
        let mut rig = Rig::new(&crow, None);
        for tick in 1..=181 {
            rig.step(&mut crow, &state.segments, wet);
            if crow.phase == Phase::Leaving {
                departure_ticks.push(tick);
                assert_eq!(crow.wet_departures, 1);
                assert_eq!(crow.diagnostics().wetness_milli, 1000);
                break;
            }
        }
    }
    assert_eq!(departure_ticks.len(), 2);
    assert!((18..=19).contains(&departure_ticks[0]));
    assert!((180..=181).contains(&departure_ticks[1]));
    eprintln!(
        "steady spray: Shy {} ticks, Hardy {} ticks",
        departure_ticks[0], departure_ticks[1]
    );
}

#[test]
fn dry_ground_pecks_then_departs_but_a_puddle_rejects_that_landing_spot() {
    let (state, mut crow, env) = fixture();
    let mut rig = Rig::new(&crow, None);
    for _ in 0..PECK_TICKS {
        assert!(!rig.step(&mut crow, &state.segments, env));
    }
    assert_eq!(crow.pecks, 2);
    assert_eq!(crow.phase, Phase::Leaving);
    assert!(crow.target.is_none());
    assert!(crow.flight.velocity.y > 0.0);
    let mut finished = false;
    for _ in 0..EXIT_TICKS {
        if rig.step(&mut crow, &state.segments, env) {
            finished = true;
            break;
        }
        assert_eq!(crow.phase, Phase::Leaving);
        assert_eq!(crow.pecks, 2);
    }
    assert!(finished);
    assert!(
        crow.position.x < crow.layout.bounds_min.x || crow.position.x > crow.layout.bounds_max.x
    );
    let spots = env.ground_spots(crow.layout, crow.water_tolerance);
    let water = puddle(spots[0].unwrap(), crow.layout);
    let before = water.stats();
    let wet = Environment {
        water: Some(&water),
        ..env
    };
    assert_eq!(
        wet.ground_spots(crow.layout, crow.water_tolerance),
        [None, spots[1]]
    );
    assert_eq!(water.stats(), before, "sensing must not consume water");
}

#[test]
fn ground_excursion_is_an_occasional_seeded_choice_and_is_not_retried() {
    let (state, original, env) = fixture();
    let mut selected = 0;
    for seed in 0..1000 {
        let mut crow = Crow::new(
            original.layout,
            seed,
            1,
            0,
            ClockCrowWaterTolerance::Shy,
            &perches(original.layout, &state.segments, None),
            Environment::default(),
            None,
        );
        let mut replay = Crow::new(
            original.layout,
            seed,
            1,
            0,
            ClockCrowWaterTolerance::Shy,
            &perches(original.layout, &state.segments, None),
            Environment::default(),
            None,
        );
        for visit in [&mut crow, &mut replay] {
            visit.position = visit.target.unwrap().feet();
            visit.phase = Phase::Perched;
            visit.age = 150;
        }
        let chosen = crow.try_excursion(&state.segments, None, None, env);
        assert_eq!(
            chosen,
            replay.try_excursion(&state.segments, None, None, env)
        );
        assert_eq!(crow.diagnostics(), replay.diagnostics());
        selected += usize::from(chosen);
        let after = crow.diagnostics();
        for _ in 0..10 {
            assert!(!crow.try_excursion(&state.segments, None, None, env));
            assert_eq!(crow.diagnostics(), after);
        }
    }
    assert!(
        (150..=250).contains(&selected),
        "{selected} ground choices / 1000 eligible visits"
    );
    eprintln!("{selected} ground choices / 1000 eligible visits");
}

/// A crow is a body like any other: a ball thrown at it as it perches
/// knocks it off its spot, which counts as an escape, and it takes to the air
/// and finds a perch again, climbing back up through the cells it fell
/// beside.
#[test]
fn a_ball_thrown_at_a_perched_crow_knocks_it_off() {
    let (state, original, env) = fixture();
    let env = Environment {
        ground_available: false,
        ..env
    };
    let layout = original.layout;
    let pitch = layout.pitch;
    let candidates = perches(layout, &state.segments, None);
    // A perch with no cell as tall within a few pitches on its left, so that
    // a ball thrown along the digit tops from there meets the crow first.
    let perch = candidates
        .iter()
        .flatten()
        .find(|p| {
            candidates.iter().flatten().all(|q| {
                q.feet.x >= p.feet.x
                    || q.feet.x < p.feet.x - pitch * 3.0
                    || q.feet.y < p.feet.y - pitch * 0.25
            })
        })
        .copied()
        .expect("a perch open on its left");
    let mut crow = original;
    crow.target = Some(Target::Digit(perch));
    crow.position = perch.feet;
    crow.to = perch.feet;
    crow.phase = Phase::Perched;
    crow.phase_tick = 0;
    crow.duration = 600;
    crow.flight = Flight::default();
    let mut rig = Rig::new(&crow, None);
    for _ in 0..10 {
        rig.step(&mut crow, &state.segments, env);
    }
    assert_eq!((crow.phase, crow.escapes), (Phase::Perched, 0));
    let entity = PhysicsId::new(1 << 40);
    assert!(rig.world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            position: perch.feet + Vec2::new(-pitch * 2.0, pitch * body::RADIUS_PITCH),
            linear_velocity: Vec2::new(pitch * 15.0, 0.0),
            gravity_scale: 0.0,
            ..BodySpec::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            pitch * 0.5,
        )],
    ));
    let knocked = (0..60).find(|_| {
        rig.step(&mut crow, &state.segments, env);
        crow.escapes > 0
    });
    assert!(knocked.is_some(), "the ball did not knock the crow off");
    assert_eq!(crow.phase, Phase::Flying);
    let displaced = (0..15).any(|_| {
        let far = (crow.position - perch.feet).length() > pitch * 0.5;
        if !far {
            rig.step(&mut crow, &state.segments, env);
        }
        far
    });
    assert!(
        displaced,
        "knocked crow should carry displacement beyond half a pitch"
    );
    assert!(
        (0..8 * 60).any(|_| {
            rig.step(&mut crow, &state.segments, env);
            crow.phase == Phase::Perched
        }),
        "the crow found no perch again: {:?}",
        crow.diagnostics()
    );
}

#[test]
fn pooled_water_interrupts_pecking_and_launches_once() {
    let (state, mut crow, env) = fixture();
    let water = puddle(crow.position, crow.layout);
    let wet = Environment {
        water: Some(&water),
        ..env
    };
    let feet = crow.position;
    let mut rig = Rig::new(&crow, None);
    rig.step(&mut crow, &state.segments, wet);
    assert_eq!(crow.phase, Phase::Leaving);
    assert_eq!(crow.wet_departures, 1);
    // The legs push off, and the next step lifts the body.
    assert!(crow.flight.velocity.y > 0.0);
    rig.step(&mut crow, &state.segments, wet);
    assert!(crow.position.y > feet.y);
    assert_eq!(crow.pecks, 0);
    for _ in 0..30 {
        rig.step(&mut crow, &state.segments, wet);
    }
    assert_eq!(crow.wet_departures, 1);
}

#[test]
fn a_new_puddle_aborts_a_last_moment_descent_without_passing_through_the_floor() {
    let (state, mut crow, env) = fixture();
    let water = puddle(crow.position, crow.layout);
    crow.phase = Phase::Flying;
    crow.position.y += 0.01;
    crow.flight.velocity.y = -crow.layout.pitch * 6.0;
    let wet = Environment {
        water: Some(&water),
        ..env
    };
    let mut rig = Rig::new(&crow, None);
    for _ in 0..3 {
        rig.step(&mut crow, &state.segments, wet);
        assert!(matches!(crow.target, Some(Target::Digit(_))));
        assert!(
            crow.position.y >= crow.layout.floor_y - crow.layout.pitch * 0.02,
            "{}",
            (crow.layout.floor_y - crow.position.y) / crow.layout.pitch
        );
    }
    assert_eq!(crow.ground_visits, 0);
    assert_eq!(crow.pecks, 0);
}

#[test]
fn brief_spray_dries_but_sustained_local_spray_makes_the_crow_leave() {
    let (state, mut crow, env) = fixture();
    let mut water = puddle(crow.position, crow.layout);
    water.reclaim();
    water
        .add_falling(Parcel {
            position: crow.position + Vec2::new(0.0, crow.layout.pitch * 0.6),
            velocity: Vec2::new(0.0, -40.0),
            volume: f64::from(crow.layout.pitch).powi(2) * 0.03,
            duration: 1.0 / 60.0,
            horizontal_bounds: None,
        })
        .unwrap();
    let wet = Environment {
        water: Some(&water),
        ..env
    };
    let mut rig = Rig::new(&crow, None);
    rig.step(&mut crow, &state.segments, wet);
    assert!(crow.wetness > 0.0 && crow.wetness < 1.0);
    assert_eq!(crow.phase, Phase::Pecking);
    let frozen = crow.diagnostics();
    for _ in 0..100 {
        crow.synchronize(&state.segments, None, wet);
    }
    assert_eq!(crow.diagnostics(), frozen);
    for _ in 0..12 {
        rig.step(&mut crow, &state.segments, env);
    }
    assert_eq!(crow.wetness, 0.0);
    for _ in 0..20 {
        rig.step(&mut crow, &state.segments, wet);
    }
    assert_eq!(crow.phase, Phase::Leaving);
    assert_eq!(crow.wet_departures, 1);
}

#[test]
fn water_above_a_digit_is_not_a_puddle_on_the_ground_below_it() {
    let (_, crow, env) = fixture();
    let water = puddle(
        crow.position + Vec2::new(0.0, crow.layout.pitch * 4.0),
        crow.layout,
    );
    let wet = Environment {
        water: Some(&water),
        ..env
    };
    assert!(!wet.wet_feet(crow.position, crow.layout, crow.water_tolerance));
    assert_eq!(
        wet.ground_spots(crow.layout, crow.water_tolerance),
        env.ground_spots(crow.layout, crow.water_tolerance)
    );
}

#[test]
fn withdrawing_floor_support_interrupts_pecking_without_advancing_on_pause() {
    let (state, mut crow, env) = fixture();
    let before = crow.diagnostics();
    let moving = Environment {
        ground_available: false,
        ..env
    };
    assert_eq!(
        moving.ground_spots(crow.layout, crow.water_tolerance),
        [None; 2]
    );
    crow.synchronize(&state.segments, None, moving);
    assert_eq!(crow.phase, Phase::Leaving);
    assert_eq!(crow.age, before.age_ticks);
    assert_eq!(crow.diagnostics().position_milli, before.position_milli);
    assert!(crow.flight.velocity.y > 0.0);
    assert!(crow.target.is_none());
}

#[test]
fn opening_panels_still_catch_an_aborted_descent_at_the_real_surface() {
    use crate::floor::responsive::FloorShape;
    let (state, mut crow, env) = fixture();
    let mut panels = ResponsiveFloor::new(FloorShape::clock(crow.layout), 0.0);
    panels.opening = 0.1;
    let env = Environment {
        ground_available: false,
        ..env
    };
    // Where the panels' surface is, beside the drain they open over.
    let surface = |x: f32| {
        (f64::from(x.abs()) > panels.opening * panels.shape.max_gap)
            .then(|| panels.shape.surface_y(f64::from(x), panels.opening) as f32)
    };
    let height = surface(crow.position.x).unwrap();
    assert!(height < crow.layout.floor_y);
    assert!(surface(0.0).is_none(), "the open drain has no support");
    crow.phase = Phase::Flying;
    crow.position.y = height + 0.01;
    crow.flight.velocity.y = -crow.layout.pitch * 6.0;
    let mut rig = Rig::new(&crow, Some(&panels));
    rig.step(&mut crow, &state.segments, env);
    assert!(matches!(crow.target, Some(Target::Digit(_))));
    // The panel holds the feet where it is, below the closed floor, and the
    // legs push off from there.
    assert!(
        (crow.position.y - height).abs() < crow.layout.pitch * 0.02,
        "{}",
        (crow.position.y - height) / crow.layout.pitch
    );
    assert!(crow.flight.velocity.y > 0.0);
    assert_eq!(crow.pecks, 0);
}

/// A crow keeps its gap behind another cruising ahead of it in its lane, the
/// same way: no faster than that crow once at the gap, and slower inside it.
/// It passes a crow slowing to come down, one coming the other way, one
/// behind it, one too far ahead to matter and one out of its lane.
#[test]
fn a_crow_follows_only_a_crow_cruising_ahead_in_its_lane() {
    let layout = Layout::new(16.0 / 9.0);
    let pitch = layout.pitch;
    let me = Vec2::new(0.0, 130.0);
    let speed = Vec2::new(pitch * 10.0, 0.0);
    let ahead = |by: Vec2, moving: Vec2| {
        Claimed {
            positions: [None, Some(me + by), None, None],
            velocities: [None, Some(moving), None, None],
            ..Claimed::default()
        }
        .following(me, speed * 1.5, layout)
    };
    let at_gap = ahead(Vec2::new(pitch * FOLLOW_GAP, 0.0), speed);
    assert!((at_gap - speed.x).abs() < 1e-3, "{at_gap}");
    assert!(ahead(Vec2::new(pitch * 1.5, pitch * 0.5), speed) < speed.x);
    for (by, moving) in [
        (Vec2::new(pitch, 0.0), Vec2::new(pitch * 2.0, -pitch * 3.0)),
        (Vec2::new(pitch, 0.0), -speed),
        (Vec2::new(-pitch, 0.0), speed),
        (Vec2::new(pitch * (FOLLOW_RANGE + 0.5), 0.0), speed),
        (Vec2::new(pitch, pitch * (ROOM_UP + 0.1)), speed),
    ] {
        assert_eq!(ahead(by, moving), f32::INFINITY, "{by:?} {moving:?}");
    }
}
