use super::*;

fn standalone(kind: ClockEventKind, elapsed: usize, aspect: f32) -> ClockState {
    standalone_beside(kind, elapsed, aspect, false)
}

/// `soil` admits a layer first, which then keeps the arena as a resident while
/// the event runs apart from it.
fn standalone_beside(kind: ClockEventKind, elapsed: usize, aspect: f32, soil: bool) -> ClockState {
    let mut state = ready(aspect, 42);
    let mut settings = state.settings();
    settings.event_profile = ClockEventProfile::Off;
    settings.time_format = engine_common::ClockTimeFormat::TwelveHour;
    state.configure(settings);
    if soil {
        // Delivered soil enters the arena with the next tick that moves time.
        state.admit_soil();
        tick(&mut state, &[]);
    }
    state.preview_event(kind);
    ticks(&mut state, elapsed);
    state
}

#[test]
fn joining_standalone_falling_preserves_the_event_and_visible_segments() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        let falling = crate::room_ticks(aspect, FALLING_TICKS) as usize;
        let reforming = crate::room_ticks(aspect, REFORMING_TICKS) as usize;
        for elapsed in [
            0,
            130,
            falling - 1,
            falling,
            falling + 87,
            falling + reforming - 1,
        ] {
            let mut state = standalone(ClockEventKind::Falling, elapsed, aspect);
            let before = (state.event_id(), state.event_phase(), state.phase_tick());
            let segments = state.segments.clone();
            toggle(&mut state, 1);
            assert_eq!(state.event_kind(), Some(ClockEventKind::Falling));
            assert_eq!(
                (state.event_id(), state.event_phase(), state.phase_tick()),
                before
            );
            assert_eq!(
                state.segments, segments,
                "joining must not reform/reset bars"
            );
            assert!(state.player_duck_session().is_some());
        }
    }
}

#[test]
fn joining_standalone_meltdown_preserves_material_floor_and_event_time() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        for elapsed in [0, 24, 80, 150, 419, 420, 480, 509] {
            let mut state = standalone(ClockEventKind::Meltdown, elapsed, aspect);
            let before = (state.event_id(), state.event_phase(), state.phase_tick());
            let material = state.meltdown_state().unwrap();
            let segments = state.segments.clone();
            toggle(&mut state, 1);
            assert_eq!(state.event_kind(), Some(ClockEventKind::Meltdown));
            assert_eq!(
                (state.event_id(), state.event_phase(), state.phase_tick()),
                before
            );
            assert_eq!(state.meltdown_state(), Some(material));
            assert_eq!(state.segments, segments);
            assert!(state.player_duck_session().is_some());
        }
    }
}

pub(super) fn visible_polygons(state: &ClockState) -> Vec<(i32, engine_common::RenderPolygon)> {
    ClockScenario::render_frame(state)
        .layers
        .into_iter()
        .flat_map(|layer| {
            layer.primitives.into_iter().filter_map(move |p| match p {
                engine_common::RenderPrimitive::Polygon(p)
                    if p.fill.as_ref().is_some_and(|fill| fill.color.a > 0.0) =>
                {
                    Some((layer.z, p))
                }
                _ => None,
            })
        })
        .collect()
}

#[test]
fn joining_keeps_the_visible_scene_identical_before_time_advances_including_reformation() {
    for (kind, phases) in [
        (
            ClockEventKind::Falling,
            [
                0,
                217,
                FALLING_TICKS as usize,
                FALLING_TICKS as usize + 130,
                FALLING_TICKS as usize + REFORMING_TICKS as usize - 1,
            ],
        ),
        (ClockEventKind::Meltdown, [0, 100, 420, 470, 509]),
    ] {
        for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
            for phase in phases {
                let mut state = standalone(kind, phase, aspect);
                let before = visible_polygons(&state);
                toggle(&mut state, 1);
                assert_eq!(
                    visible_polygons(&state),
                    before,
                    "{kind:?} at {phase} / {aspect}"
                );
            }
        }
    }
}

#[test]
fn adopted_falling_preserves_trajectories_and_steps_once_during_door_opening() {
    use engine_rapier::world::PhysicsId;
    let soil_colliders = |state: &ClockState| {
        let world = state.arena.world().unwrap();
        let soil = PhysicsId::new(crate::grass::SOIL_PHYSICS_ID);
        world.collider_ids().filter(|id| id.entity == soil).count()
    };
    let contacts = |joined: &ClockState,
                    baseline: &ClockState,
                    contacted: &mut std::collections::HashSet<PhysicsId>| {
        // A flap can change the pile enough that a bar contacts it
        // only in the baseline. Free flight requires both paths clear.
        for world in [
            joined.arena.world(),
            baseline
                .active_event
                .as_ref()
                .and_then(|event| event.own_world()),
        ]
        .into_iter()
        .flatten()
        {
            for id in world.collider_ids() {
                if world.surface_contacts(id).next().is_some() {
                    contacted.insert(id.entity);
                }
            }
        }
    };
    let mut free_flight_samples = 0;
    let mut contacts_kept = 0;
    // Soil keeps the arena as a resident once it has material. The event's
    // world still becomes the arena, contacts and all, and the soil moves in.
    for (aspect, soil) in [4.0 / 3.0, 5.0 / 3.0, 0.6]
        .into_iter()
        .flat_map(|aspect| [(aspect, false), (aspect, true)])
    {
        let falling = crate::room_ticks(aspect, FALLING_TICKS) as usize;
        for elapsed in [0, 119, 326, falling - 2, falling + 109] {
            let mut baseline = standalone_beside(ClockEventKind::Falling, elapsed, aspect, soil);
            let mut joined = standalone_beside(ClockEventKind::Falling, elapsed, aspect, soil);
            let bodies = baseline.body_count();
            let resident = soil.then(|| {
                assert!(joined.arena.holds(arena::Owner::Soil));
                assert!(!joined.arena.holds(arena::Owner::Visit));
                soil_colliders(&joined)
            });
            toggle(&mut joined, 1);
            if let Some(colliders) = resident {
                assert!(joined.arena.holds(arena::Owner::Soil));
                assert!(joined.arena.holds(arena::Owner::Visit));
                assert_eq!(soil_colliders(&joined), colliders, "soil is untouched");
                // Bodies moved between worlds would touch nothing until the
                // next step. These are the event's, still in contact.
                let arena = joined.arena.world().unwrap();
                if let Some(own) = baseline.active_event.as_ref().unwrap().own_world() {
                    let mut touching = 0;
                    for id in own.collider_ids() {
                        assert!(arena.surface_contacts(id).eq(own.surface_contacts(id)));
                        touching += own.surface_contacts(id).count();
                    }
                    assert!(own.motions().all(|r| arena.motion(r.id) == Some(r.motion)));
                    contacts_kept += touching;
                }
            }
            if elapsed < falling {
                assert_eq!(
                    joined.body_count(),
                    bodies,
                    "world moves, nothing is rebuilt/inserted"
                );
            }
            let mut contacted = std::collections::HashSet::new();
            for step in 0..35 {
                contacts(&joined, &baseline, &mut contacted);
                tick(&mut baseline, &[]);
                tick(&mut joined, &[]);
                assert_eq!(
                    (joined.event_kind(), joined.phase_tick()),
                    (baseline.event_kind(), baseline.phase_tick())
                );
                // The soil's body changes how a pile settles from then on, even
                // where nothing touches it, so a segment that misses the pile in
                // one run can graze it in the other. The first step after the
                // handoff still shows any reset or extra step.
                if soil && step > 0 {
                    continue;
                }
                contacts(&joined, &baseline, &mut contacted);
                for (a, b) in joined.segments.iter().zip(&baseline.segments) {
                    // Free flight proves momentum and one gravity step survive
                    // handoff. Physical flaps introduce new contacts and solver
                    // batches, so settled/contacting piles need not be identical.
                    if contacted.contains(&crate::physics::body_id(a.id).entity) {
                        continue;
                    }
                    if let (
                        SegmentRepresentation::Rigid {
                            position: p,
                            angle: a,
                        },
                        SegmentRepresentation::Rigid {
                            position: q,
                            angle: b,
                        },
                    ) = (&a.representation, &b.representation)
                    {
                        free_flight_samples += 1;
                        // Bound accumulated free-flight rounding below a pixel.
                        let tolerance = if step == 0 {
                            0.0001
                        } else {
                            Layout::new(aspect).pitch * 0.001
                        };
                        assert!(
                            (*p - *q).length() < tolerance,
                            "no velocity reset or extra step: aspect={aspect}, start={elapsed}, step={step}, p={p:?}, q={q:?}, delta={}",
                            (*p - *q).length()
                        );
                        assert!((a - b).abs() < 0.001, "spin survives handoff");
                    } else {
                        assert_eq!(a, b);
                    }
                }
            }
        }
    }
    assert!(
        free_flight_samples > 100,
        "exercise actual falling trajectories"
    );
    assert!(contacts_kept > 0, "exercise a pile that keeps its contacts");
}

#[test]
fn late_join_keeps_the_floor_visible_after_the_event_ends_and_duck_can_exit() {
    use engine_core::Vec2;
    use engine_rapier::world::{BodyId, BodyRole, PhysicsId};
    let body = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
    for kind in [ClockEventKind::Falling, ClockEventKind::Meltdown] {
        for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
            let end = crate::event_duration_ticks(kind, aspect) as usize;
            let mut state = standalone(kind, end - 1, aspect);
            toggle(&mut state, 1);
            let mut opacity = state.duck_visit.as_ref().unwrap().arena_opacity();
            for _ in 0..90 {
                tick(&mut state, &[]);
                let duck = state.duck_visit.as_ref().expect("player outlives event");
                assert!(duck.arena_opacity() >= opacity);
                opacity = duck.arena_opacity();
            }
            assert_eq!(state.event_kind(), None);
            assert_eq!(opacity, 1.0);
            assert!(state.duck_scene().unwrap().grounded());
            assert!(state.body_count() <= 5 + state.flap_body_count());
            let duck = state.duck_scene().unwrap();
            let start_y = duck.position().unwrap().y;
            let radius = duck.radius;
            let (landed, out) = (state.duck_ticks(80), state.duck_ticks(15));
            let jump = input(&state, 0, true);
            tick(&mut state, &[jump]);
            let mut peak = start_y;
            for _ in 0..landed {
                tick(&mut state, &[]);
                peak = peak.max(state.duck_scene().unwrap().position().unwrap().y);
            }
            assert!(
                (radius * 3.5..radius * 5.5).contains(&(peak - start_y)),
                "calibrated jump survives adopted solver settings"
            );
            assert!(state.duck_scene().unwrap().grounded());
            if kind == ClockEventKind::Falling {
                // Both original walls stay for the bars; the actor exits at the
                // far door's threshold instead of getting stuck behind it.
                let duck = state.duck_visit.as_ref().unwrap();
                let position = duck.render_position(Vec2::new(
                    duck.width - duck.radius * 2.5,
                    duck.layout.floor_y + duck.radius * 1.01,
                ));
                let direction = duck.direction;
                let world = state.arena.world_mut().unwrap();
                world.set_pose(body, position, 0.0, true);
                world.set_velocity(body, Vec2::ZERO, 0.0, true);
                let action = input(&state, (direction * 1000.0) as i16, false);
                tick(&mut state, &[action]);
                ticks(&mut state, out);
                assert_eq!(
                    state.player_duck_state().unwrap().duck.outcome,
                    Some(ClockDuckOutcome::Exited)
                );
            } else {
                toggle(&mut state, 1);
            }
            ticks(&mut state, 30);
            assert!(state.duck_visit.is_none());
            assert_eq!((state.body_count(), state.collider_count()), (0, 0));
            assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
        }
    }
}

#[test]
fn joined_event_handles_pause_dismiss_rejoin_replacement_and_resize() {
    for kind in [ClockEventKind::Falling, ClockEventKind::Meltdown] {
        for elapsed in [0, 80, 150] {
            let mut state = standalone(kind, elapsed, 4.0 / 3.0);
            toggle(&mut state, 1);
            let id = state.event_id();
            let frame = ClockScenario::render_frame(&state);
            let player = state.player_duck_state();
            for _ in 0..10 {
                ClockScenario::step(&mut state, &[], Duration::ZERO);
            }
            assert_eq!(ClockScenario::render_frame(&state), frame);
            assert_eq!(state.player_duck_state(), player);
            toggle(&mut state, 1);
            ticks(&mut state, 30);
            assert!(state.duck_visit.is_none());
            let phase = state.phase_tick();
            let count = state.body_count();
            toggle(&mut state, 2);
            assert_eq!(state.event_id(), id);
            assert_eq!(state.phase_tick(), phase);
            assert_eq!(state.body_count(), count);
            let new_player = state.player_duck_state().unwrap();
            assert_eq!(new_player.player, 2);
            assert_ne!(new_player.session_id, player.unwrap().session_id);
            state.preview_event(ClockEventKind::ColorCycle);
            assert_eq!(
                state.player_duck_state().unwrap().session_id,
                new_player.session_id
            );
            assert!(state.body_count() <= 4, "no event-owned bodies remain");
            state.set_aspect_ratio(0.6);
            assert!(state.duck_visit.is_none());
            assert_eq!(state.body_count(), 0);
            assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
        }
    }
}

#[test]
fn joined_drain_remains_usable_by_subsequent_water_and_physical_events() {
    for kind in [
        ClockEventKind::Rain,
        ClockEventKind::Meltdown,
        ClockEventKind::Falling,
    ] {
        let mut state = standalone(
            ClockEventKind::Falling,
            FALLING_TICKS as usize + REFORMING_TICKS as usize - 20,
            4.0 / 3.0,
        );
        toggle(&mut state, 1);
        ticks(&mut state, 90);
        let session = state.player_duck_session();
        state.preview_event(kind);
        ticks(&mut state, 120);
        assert_eq!(state.player_duck_session(), session);
        assert!(state.body_count() <= 124);
        assert!(state.collider_count() <= 128);
        toggle(&mut state, 1);
        ticks(&mut state, 30);
        state.finish_event();
        assert_eq!((state.body_count(), state.collider_count()), (0, 0));
        assert_eq!(state.floor_mode(), ClockFloorMode::Closed);
    }
}
