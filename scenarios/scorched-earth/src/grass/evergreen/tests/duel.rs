//! Ordinary hills and the same CPU pair as the client. No placement or policy overrides.
use super::*;
use crate::grass::tests::client_with;

const SEEDS: [u64; 11] = [19, 320, 455, 0, 1, 2, 3, 4, 5, 6, 7];

fn demo(seed: u64, preset: Preset, shape: GrainShape) -> ScorchedState {
    let mut s = client_with(seed, preset);
    s.config.shape = shape;
    s.command(Command::Demo);
    s.command(Command::Reset);
    assert!(s.is_cpu_controlled(0) && s.is_cpu_controlled(1));
    s
}

#[test]
#[ignore = "paired pine playtest for #323"]
fn paired_cpu_duels() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        for seed in SEEDS {
            for preset in [Preset::Living, Preset::Pines] {
                play(seed, preset, shape);
            }
        }
    }
}

fn play(seed: u64, preset: Preset, shape: GrainShape) {
    let mut s = demo(seed, preset, shape);
    let mut end = None;
    let mut damaging = [0; 2];
    let mut wood_contacts = 0;
    let mut hits = 0;
    let mut peak = 0;
    let mut splash = 0;
    for _ in 0..120 * FIXED_HZ {
        steps(&mut s, 1);
        let field = s.grass().unwrap();
        peak = peak.max(field.damage_stats().unwrap().contact_visits);
        let wood = |entity| field.grove.as_ref().is_some_and(|g| g.wood(entity));
        for e in s.impact_events() {
            let owner = usize::from(e.source.owner == s.tanks[1].body.entity);
            let hurt = e.absorbed[1 - owner] > 0.;
            damaging[owner] += usize::from(hurt);
            if wood(e.collider.entity) {
                hits += 1;
                splash += usize::from(hurt);
            }
        }
        for c in s.contacts() {
            if c.tanks.iter().any(Option::is_some) && c.entities.iter().copied().any(wood) {
                wood_contacts += 1;
                assert_eq!(c.unpriced, None);
                assert_eq!(c.absorbed, [0.; 2]);
            }
        }
        // An incoming round can still turn a win into a draw.
        if !s.fighting() && s.shells.is_empty() {
            let tick = *end.get_or_insert(s.tick);
            if s.tick >= tick + 3 * u64::from(FIXED_HZ) {
                break;
            }
        }
    }
    s.audit().unwrap();
    let field = s.grass().unwrap();
    let trees = field.grove.as_ref();
    assert_eq!(hits, trees.map_or(0, |g| g.wood_hits));
    let breaks = trees.map_or(0, |g| g.trees.iter().map(|p| p.breaks).sum::<u64>());
    let d = s.contact_diagnostics();
    assert_eq!((d.rejected_batches, d.refused_bindings), (0, 0));
    let rejected = field.damage_stats().unwrap().rejected_contacts;
    assert_eq!(rejected, 0, "{shape:?} {seed} {preset:?}");
    println!(
        "{}",
        serde_json::json!({
            "seed":seed, "shape":format!("{shape:?}"), "preset":format!("{preset:?}"),
            "end_tick":end, "winner":s.winner(), "shots":s.shots, "damaging_shots":damaging,
            "wood_hits":hits,"splash":splash,"breaks":breaks,"wood_contacts":wood_contacts,
            "peak_visits":peak,"rejected":rejected,"unpriced":d.unpriced,
        })
    );
    assert!(end.is_some(), "{shape:?} {seed} {preset:?}");
}

#[test]
fn the_preset_preserves_the_duel_and_bed_even_when_a_site_is_empty() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        for seed in [19, 320, 640, 995, u64::MAX] {
            let s = demo(seed, Preset::Pines, shape);
            let plain = demo(seed, Preset::Living, shape);
            let mut scene: serde_json::Value =
                serde_json::from_slice(&s.duel.observe(s.world()).payload).unwrap();
            assert_eq!(
                scene.as_object_mut().unwrap().remove("pine_duel"),
                Some(true.into())
            );
            assert_eq!(
                scene,
                serde_json::from_slice::<serde_json::Value>(
                    &plain.duel.observe(plain.world()).payload
                )
                .unwrap()
            );
            let bed = s.grass().unwrap();
            assert!(bed.armed() && s.grass_experiment().is_none());
            assert_eq!(bed.observe(), plain.grass().unwrap().observe());
            let count = grove(&s).trees.len();
            if seed != u64::MAX {
                assert_eq!(
                    count,
                    match seed {
                        995 => 0,
                        640 => 1,
                        _ => 2,
                    }
                );
            }
            assert_eq!(s.body_count(), plain.body_count() + 55 * count);
            assert_eq!(
                s.physics.joint_count(),
                plain.physics.joint_count() + 82 * count
            );
        }
    }
}

fn pad(s: &mut ScorchedState, controls: Controls) {
    ScorchedScenario::step(
        s,
        &[ScorchedAction::Controls(controls).encode()],
        Duration::from_secs_f32(DT),
    );
}

#[test]
fn health_labels_keep_their_contrast_over_the_crown_at_different_view_sizes() {
    use engine_common::RenderPrimitive;

    let s = client_with(6, Preset::Pines);
    let mut sizes = Vec::new();
    for (width, height) in [(800., 480.), (1440., 900.), (800., 1280.)] {
        let frame = s.render_view(width, height);
        let primitives = || frame.layers.iter().flat_map(|l| &l.primitives);
        let label = primitives()
            .find_map(|p| match p {
                RenderPrimitive::Text(t) if t.text == "YOU · 100" => Some(t),
                _ => None,
            })
            .unwrap();
        let backing = primitives()
            .find_map(|p| {
                let RenderPrimitive::Polygon(p) = p else {
                    return None;
                };
                let [lo, _, hi, _] = p.points.as_slice() else {
                    return None;
                };
                let c = p.fill?.color;
                (c.g < 0.1
                    && c.a >= 0.8
                    && c.a < 1.
                    && lo.x < label.position.x
                    && hi.x > label.position.x
                    && lo.y < label.position.y
                    && hi.y > label.position.y)
                    .then_some(Vec2::new(hi.x - lo.x, hi.y - lo.y))
            })
            .unwrap();
        sizes.push(backing * (height / frame.camera.height));
    }
    assert!(sizes[0].x > 50. && sizes[0].y >= 14.);
    assert!(sizes.iter().all(|size| size.distance_to(sizes[0]) < 0.01));
}

#[test]
fn manual_fire_can_pick_a_branch_or_trunk_without_arming_the_range() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        for wheel_tuning in [WheelTuning::default(), WheelTuning::REFERENCE] {
            for aim_ticks in [36, 9] {
                let mut s = ScorchedState::new(
                    ScorchedConfig {
                        grass: Preset::Pines,
                        two_player: true,
                        shape,
                        wheel_tuning,
                        ..Default::default()
                    },
                    320,
                );
                for frame in 0..=3 * FIXED_HZ {
                    pad(
                        &mut s,
                        Controls {
                            aim: if frame < aim_ticks { -1. } else { 0. },
                            power: if frame < 20 { 1. } else { 0. },
                            fire: frame == 3 * FIXED_HZ,
                            ..Default::default()
                        },
                    );
                }
                assert_eq!(s.shots, 1);
                let hit = super::fire::land(&mut s);
                let g = grove(&s);
                assert_eq!(g.wood_hits, 1);
                let pine = &g.trees[0];
                let b = pine
                    .wood
                    .values()
                    .find(|b| b.body.entity == hit.collider.entity)
                    .unwrap();

                assert_eq!(b.shape.rest.1.abs() < 0.01, aim_ticks == 9);
                assert!(pine.breaks > 0);
                super::cuts::audit(&s);
            }
        }
    }
}

#[test]
fn played_trees_survive_selection_and_leave_with_the_field() {
    use crate::grass::tests::duel::assert_fresh;
    let mut s = client_with(19, Preset::Pines);
    assert!(!s.is_cpu_controlled(0) && s.is_cpu_controlled(1));
    s.command(Command::Demo);
    steps(&mut s, 8 * FIXED_HZ);
    let field = s.grass().unwrap().inspection();
    assert!(grove(&s).wood_hits > 0);
    for c in [
        Command::Demo,
        Command::Select,
        Command::CpuDrive,
        Command::Demo,
    ] {
        s.command(c);
        assert_eq!(s.grass().unwrap().inspection(), field);
    }
    for c in [
        Command::Reset,
        Command::Shape,
        Command::Collapse,
        Command::Strength,
        Command::CpuAim,
    ] {
        s.command(c);
        assert_eq!(s.config.grass, Preset::Pines);
        assert_fresh(&s);
        steps(&mut s, FIXED_HZ);
    }
    for _ in 0..3 {
        s.command(Command::Barrage);
        assert!(s.grass().is_none());
        steps(&mut s, 5);
        s.command(Command::Demo);
        assert_fresh(&s);
        assert_eq!(
            s.physics.joint_count(),
            ScorchedState::new(s.config, s.seed).physics.joint_count()
        );
        steps(&mut s, FIXED_HZ);
    }
}

#[test]
fn a_trunk_can_stop_a_tank_that_can_back_away_at_full_health() {
    for preset in [Preset::Living, Preset::Pines] {
        let mut s = ScorchedState::new(
            ScorchedConfig {
                grass: preset,
                two_player: true,
                ..Default::default()
            },
            19,
        );
        steps(&mut s, 3 * FIXED_HZ);
        let x = |s: &ScorchedState| s.physics.motion(s.tanks[0].body).unwrap().position.x;
        for _ in 0..10 * FIXED_HZ {
            if s.physics
                .motion(s.tanks[0].body)
                .unwrap()
                .angle
                .to_degrees()
                > 40.
            {
                break;
            }
            pad(
                &mut s,
                Controls {
                    drive: 1.,
                    ..Default::default()
                },
            );
        }
        let stop = x(&s);
        if preset == Preset::Pines {
            let p = &grove(&s).trees[0];
            assert!(p.breaks > 0 && stop < p.origin.x);
        } else {
            assert!(stop > -10.);
        }
        for _ in 0..6 * FIXED_HZ {
            pad(
                &mut s,
                Controls {
                    drive: -1.,
                    ..Default::default()
                },
            );
        }
        assert!(x(&s) < stop - 8.);
        assert_eq!(s.tanks[0].health, 100.);
    }
}

#[test]
fn backing_off_when_the_nose_lifts_prevents_a_rollover() {
    let drive = |s: &mut ScorchedState, axis: f32, ticks| {
        let action = ScorchedAction::SeatControls {
            player: 1,
            controls: SeatControls {
                drive: axis,
                ..Default::default()
            },
        }
        .encode();
        for _ in 0..ticks {
            ScorchedScenario::step(
                s,
                std::slice::from_ref(&action),
                Duration::from_secs_f32(DT),
            );
        }
    };
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        let mut s = demo(7, Preset::Pines, shape);
        s.set_two_player(true);
        steps(&mut s, 3);
        let body = s.tanks[1].body;
        for _ in 0..10 * FIXED_HZ {
            drive(&mut s, -1., 1);
            if s.physics.motion(body).unwrap().angle.to_degrees() < -40. {
                break;
            }
        }
        let stop = s.physics.motion(body).unwrap();
        assert!(stop.angle.to_degrees() < -40.);
        assert!(!s.has_track_support(1));
        assert_eq!(
            crate::driving_lab::snapshot(&s, 1, 1.).cpu_downhill,
            Some(1.)
        );
        let reference = crate::driving_lab::snapshot_with_support(
            &s,
            1,
            1.,
            crate::driving_lab::SupportCheck::Reference,
        );
        assert_eq!(reference.cpu_downhill, None);
        let mut held = s.clone();
        drive(&mut held, -1., 3 * FIXED_HZ);
        assert!(held.driving[1].diagnostics.track_speed < -2.);
        assert!(libm::cosf(held.physics.motion(body).unwrap().angle) < 0.);
        drive(&mut s, 1., 6 * FIXED_HZ);
        assert!(s.physics.motion(body).unwrap().position.x > stop.position.x + 8.);
        assert!(s.has_track_support(1));
        assert_eq!(s.tanks[1].health, 100.);
        assert_eq!(s.shots, 0);
        s.audit().unwrap();
    }
}

#[test]
fn a_cpu_backs_down_only_when_the_route_is_clear() {
    // Craters on the left hill leave both a clear retreat and a drop.
    let mut s = demo(430, Preset::Pines, GrainShape::Round);
    let mut backed = false;
    let mut refused = false;
    for _ in 0..60 * FIXED_HZ {
        let crate::driving::DriveSupport::Downhill(direction) = s.duel.drive_support(&s.physics, 0)
        else {
            steps(&mut s, 1);
            continue;
        };
        assert!(!s.ready_to_shoot(0, crate::driving_lab::SupportCheck::Current));
        let clear = s.safe_drive_direction(0, direction);
        steps(&mut s, 1);
        let speed = s.driving[0].diagnostics.track_speed;
        if clear {
            assert!(speed * direction > 0.);
            backed = true;
        } else {
            assert_eq!(speed, 0.);
            refused = true;
        }
        if backed && refused {
            return;
        }
    }
    panic!("expected both a safe retreat and a refusal, got {backed} and {refused}");
}

#[test]
fn victory_and_mutual_destruction_keep_the_broken_wood_through_pause_and_replay() {
    for (seed, winner) in [(19, Some(1)), (2, None)] {
        let mut s = demo(seed, Preset::Pines, GrainShape::Hexagon);
        steps(&mut s, 40 * FIXED_HZ);
        assert!(!s.fighting() && s.shells.is_empty());
        assert_eq!(s.winner(), winner);
        if winner.is_none() {
            assert_eq!(s.tanks.map(|t| t.health), [0.; 2]);
        }
        let bodies: Vec<_> = grove(&s)
            .trees
            .iter()
            .flat_map(|p| p.wood.values().map(|b| b.body))
            .collect();
        assert!(grove(&s).trees.iter().any(|p| {
            p.wood
                .values()
                .any(|b| !b.alive && !s.physics.contains_joint(b.hinge()))
        }));
        let before = s.grass().unwrap().inspection();
        let frame = ScorchedScenario::render_frame(&s);
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(frame, ScorchedScenario::render_frame(&s));
        assert_eq!(before, s.grass().unwrap().inspection());
        let shots = s.shots;
        let mut replay = s.clone();
        steps(&mut s, 2 * FIXED_HZ);
        steps(&mut replay, 2 * FIXED_HZ);
        assert_eq!(s.shots, shots);
        assert_eq!(s.observation_hash(), replay.observation_hash());
        super::cuts::audit(&s);
        for body in bodies {
            assert!(s.physics.contains_body(body));
            assert_eq!(s.physics.motion(body), replay.physics.motion(body));
        }
        for p in &grove(&s).trees {
            assert_eq!(p.plants.observe().tick, 42);
        }
    }
}

// Measure the room to reverse without making a particular obstruction a
// permanent requirement. An intact tree on the same hill is a third control.
#[test]
#[ignore = "manual takeover across the paired fields for #323"]
fn backing_out_after_the_first_volley() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        for seed in SEEDS {
            for (preset, seconds) in [(Preset::Living, 9), (Preset::Pines, 9), (Preset::Pines, 0)] {
                let mut s = demo(seed, preset, shape);
                steps(&mut s, seconds * FIXED_HZ);
                s.set_two_player(true);
                steps(&mut s, 3);
                let shots = s.shots;
                let x = |s: &ScorchedState| s.physics.motion(s.tanks[0].body).unwrap().position.x;
                let mut detached = BTreeSet::new();
                let mut stop = 0.;
                for t in 0..16 * FIXED_HZ {
                    if t == 10 * FIXED_HZ {
                        stop = x(&s);
                    }
                    let drive = if t < 10 * FIXED_HZ { 1. } else { -1. };
                    pad(
                        &mut s,
                        Controls {
                            drive,
                            ..Default::default()
                        },
                    );
                    if let Some(g) = s.grass().unwrap().grove.as_ref() {
                        for c in s.contacts().iter().filter(|c| c.tanks.contains(&Some(0))) {
                            for b in g.trees.iter().flat_map(|p| p.wood.values()) {
                                if c.entities.contains(&b.body.entity)
                                    && !s.physics.contains_joint(b.hinge())
                                {
                                    detached.insert(b.body);
                                }
                            }
                        }
                    }
                }
                assert_eq!(s.shots, shots);
                s.audit().unwrap();
                let reverse = stop - x(&s);
                // Give a stalled driver time to rock free.
                if reverse < 1. {
                    for _ in 0..14 * FIXED_HZ {
                        pad(
                            &mut s,
                            Controls {
                                drive: -1.,
                                ..Default::default()
                            },
                        );
                    }
                }
                println!(
                    "{}",
                    serde_json::json!({"seed":seed,"shape":format!("{shape:?}"),"preset":format!("{preset:?}"),
                "takeover":seconds,"stop":stop,"reverse":reverse,"final_x":x(&s),"detached":detached.len(),"health":s.tanks[0].health})
                );
            }
        }
    }
}
