//! A real face hit supplies the cell, its surface and its loading binding.
//! Vary where it falls so the same duel tests both a strike and a miss.
use super::*;
use crate::digit_surfaces::CELL_HALF;
use engine_rapier::tank;

fn released() -> (ClockState, BodyId) {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    to_the_first_face_hit(&mut state);
    let body = tanks(&state).damage.blocks()[0].1;
    (state, body)
}

fn quiet() -> (ClockState, BodyId) {
    let (mut state, id) = released();
    let duel = &mut event(&mut state).duel;
    duel.set_firing(false);
    duel.set_driving(false);
    while tanks(&state).duel.active_shells() > 0 {
        tick(&mut state);
    }
    // Hold any other cell from the same burst clear of the landing.
    for (_, other) in tanks(&state).damage.blocks() {
        if other != id {
            assert!(state.arena.held_mut(OWNER).unwrap().set_body_kind(
                other,
                BodyKind::Fixed,
                false
            ));
        }
    }
    (state, id)
}

fn place(state: &mut ClockState, id: BodyId, at: Vec2, angle: f32) {
    let world = state.arena.held_mut(OWNER).unwrap();
    assert!(world.set_pose(id, at, angle, true));
    assert!(world.set_velocity(id, Vec2::ZERO, 0.0, true));
}

#[test]
fn a_falling_cell_charges_the_armor_through_contact_alone() {
    // Drop from below the standing clock face so the block falls unobstructed
    // onto tank 0 (or misses beside it).
    for (height, offset) in [(10.0, 0.0), (0.1, 0.0), (10.0, 20.0)] {
        let (mut state, id) = quiet();
        let target = tanks(&state).duel.tanks(arena(&state))[0];
        let half = CELL_HALF * tanks(&state).layout.pitch;
        let x = target.motion.position.x + offset;
        let y = target.bounds.unwrap().max.y + half + height;
        assert!(
            y + half < digits::bottom(tanks(&state).layout),
            "test drop starts below the face"
        );
        place(&mut state, id, Vec2::new(x, y), 0.0);
        let mut contacts = 0;
        let mut expected = tank::armor();
        let mut spent = 0.0;
        for _ in 0..210 {
            tick(&mut state);
            let duel = &tanks(&state).duel;
            assert_eq!(duel.active_shells(), 0);
            assert!(duel.impacts().is_empty());
            for c in duel
                .contacts()
                .iter()
                .filter(|c| c.entities.contains(&id.entity))
            {
                let side = c.tanks.iter().position(|slot| *slot == Some(0)).unwrap();
                assert!(c.unpriced.is_none(), "{c:?}");
                assert!(c.absorbed[side] <= c.energy);
                expected.absorb(c.absorbed[side]).unwrap();
                spent += c.absorbed[side];
                contacts += 1;
            }
            assert!((healths(&state)[0] - expected.normalized_health()).abs() < 0.001);
        }
        assert_eq!(contacts > 0, offset == 0.0);
        assert_eq!(spent > 0.0, offset == 0.0 && height > 1.0);
        assert_eq!(healths(&state)[1], tank::FULL_HEALTH);
    }
}

#[test]
fn a_cell_pins_the_left_tank_and_its_cold_panels_still_become_dirt() {
    // Let the tanks fight. A loose cell pins and crushes the left tank,
    // buckling its frame long before its armor plate would fail.
    let mut state = ready(16.0 / 9.0, 119, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).survivors.rolls = [None; 2];
    let mut pinned = false;
    while tanks(&state).result.is_none() {
        tick(&mut state);
        let duel = &tanks(&state).duel;
        if let Some(hit) = duel.contacts().iter().find(|hit| {
            hit.tanks.contains(&Some(0))
                && hit
                    .entities
                    .iter()
                    .any(|id| canonical::TANKS_CELLS.contains(&id.value()))
        }) {
            assert_eq!(hit.unpriced, None);
            assert!(
                hit.absorbed[0] < 0.02 * tank::armor().capacity() as f32,
                "{:?}",
                hit.absorbed
            );
            pinned = true;
        }
    }
    assert!(pinned);
    let t = tanks(&state);
    assert_eq!(t.result, Some(ResultKind::Right));
    let left = t.duel.tanks(arena(&state))[0];
    assert_eq!(left.frame_integrity, 0.0);
    assert_eq!(left.health, 0.0);
    assert!(!left.present);
    assert!(t.wreck.blasts.is_empty());
    assert_eq!(t.wreck.pieces.len(), wreck::PIECES_PER_TANK);
    for piece in &t.wreck.pieces {
        assert!(piece.crushed);
        assert_eq!(piece.heat(t.tick), 0.0);
        assert!(!matches!(piece.shape, wreck::Shape::Turret { .. }));
    }
    // While the crush is fresh, loose blocks keep their bodies against the
    // crushed wreck before flying home.
    let crushed_blocks: Vec<_> = t.damage.blocks().iter().map(|&(_, id)| id).collect();
    assert!(!crushed_blocks.is_empty());
    let mut held_while_fresh = false;
    while tanks(&state).wreck.fresh_crush(tanks(&state).tick) {
        for &id in &crushed_blocks {
            assert!(arena(&state).contains_body(id));
        }
        held_while_fresh = true;
        tick(&mut state);
    }
    assert!(held_while_fresh);
    while state.event_phase() == Some(EventPhase::BlowingUp) {
        tick(&mut state);
        assert!(tanks(&state).wreck.puffs.is_empty());
    }
    assert!(tanks(&state).wreck.all_dirt(0));
    assert_eq!(tanks(&state).converted.len(), DIRT_PER_TANK);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    assert!(state.arena.idle());
}

#[test]
fn a_cell_crushing_a_tank_while_its_shot_is_in_flight_breaks_it_before_resolution() {
    // Drop a loose digit cell directly onto tank 0 right after tank 0 fires so
    // the frame gives way during FinishingShots while the shell is still in flight.
    let (mut state, id) = quiet();
    event(&mut state).survivors.rolls = [None; 2];
    event(&mut state).duel.set_firing(true);
    for _ in 0..600 {
        tick(&mut state);
        if tanks(&state).duel.active_shells() > 0 {
            break;
        }
    }
    assert!(
        tanks(&state).duel.active_shells() > 0,
        "expected an airborne shell before dropping the loose cell"
    );
    event(&mut state).duel.set_firing(false);
    let target = tanks(&state).duel.tanks(arena(&state))[0];
    let half = CELL_HALF * tanks(&state).layout.pitch;
    // Drop the 25.6 t rock block onto tank 0's roof at the speed of a fall from
    // the upper clock face (30 m/s) so its frame buckles while the airborne
    // shell is still in flight.
    place(
        &mut state,
        id,
        Vec2::new(
            target.motion.position.x,
            target.bounds.unwrap().max.y + half + 0.1,
        ),
        0.0,
    );
    assert!(state.arena.held_mut(OWNER).unwrap().set_velocity(
        id,
        Vec2::new(0.0, -50.0),
        0.0,
        true
    ));
    let mut broke_in_flight = false;
    while tanks(&state).result.is_none() {
        tick(&mut state);
        let t = tanks(&state);
        let left = t.duel.tanks(arena(&state))[0];
        if left.frame_integrity == 0.0 && t.duel.active_shells() > 0 {
            assert_eq!(state.event_phase(), Some(EventPhase::FinishingShots));
            assert!(
                !left.present,
                "crushed tank must disappear immediately during FinishingShots"
            );
            assert_eq!(t.wreck.pieces.len(), wreck::PIECES_PER_TANK);
            for piece in &t.wreck.pieces {
                assert!(piece.crushed);
                assert_eq!(piece.heat(t.tick), 0.0);
            }
            broke_in_flight = true;
        }
    }
    assert!(
        broke_in_flight,
        "loose cell should crush tank 0 and spawn cold panels while a shell is still airborne"
    );
    state.finish_event();
    ClockScenario::step(&mut state, &[], Duration::ZERO);
    assert!(state.arena.idle());
}

#[test]
fn crumpling_carries_the_mass_motion_and_spin_of_the_tank_into_its_pieces() {
    // About the same origin before and after releasing the joints.
    fn balance(world: &PhysicsWorld, bodies: impl Iterator<Item = BodyId>) -> [f32; 7] {
        let mut sum = [0.0; 7];
        for body in bodies {
            let m = world.body_mass(body).unwrap();
            let i = world.dynamic_body_inertia(body).unwrap();
            let p = world.center_of_mass(body).unwrap();
            let motion = world.motion(body).unwrap();
            let v = motion.linear_velocity;
            let w = motion.angular_velocity;
            sum[0] += m;
            sum[1] += m * p.x;
            sum[2] += m * p.y;
            sum[3] += m * v.x;
            sum[4] += m * v.y;
            sum[5] += m * (p.x * v.y - p.y * v.x) + i * w;
            sum[6] += 0.5 * (m * v.dot(v) + i * w * w);
        }
        sum
    }

    let mut state = ready(5.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    let Some(ActiveEvent::Tanks(t)) = state.active_event.as_mut() else {
        unreachable!()
    };
    let world = state.arena.held_mut(OWNER).unwrap();
    for (i, body) in t.duel.tank_bodies(0).enumerate() {
        let speed = i as f32 + 1.0;
        assert!(world.set_velocity(body, Vec2::new(3.0, -speed), 2.5 * speed, true));
    }
    let before = balance(world, t.duel.tank_bodies(0));
    let mut tank = t.duel.tanks(world)[0];
    tank.frame_integrity = 0.0;
    let gear = t.duel.running_gear(world, 0).unwrap();
    t.duel.retire_tank(world, 0).unwrap();
    let loser = wreck::Loser {
        slot: 0,
        tank,
        gear,
    };
    t.wreck
        .break_apart(world, loser, t.tick, &mut t.duel.conversion_ids());
    let after = balance(world, t.wreck.pieces.iter().map(|p| p.body));
    for (a, b) in before.into_iter().zip(after) {
        assert!(
            (a - b).abs() < 1.0e-5 * a.abs().max(1.0),
            "{before:?} {after:?}"
        );
    }
}

#[test]
fn only_a_hard_landing_chips_the_hill_and_conserves_the_dirt() {
    for (height, enabled) in [(0.1, true), (20.0, false), (20.0, true)] {
        let (mut state, id) = quiet();
        if !enabled {
            event(&mut state).duel.set_ground_strikers(0..0);
        }
        let t = tanks(&state);
        let half = CELL_HALF * t.layout.pitch;
        let ground = arena(&state)
            .cast_ray(
                t.duel.placement().origin + Vec2::Y * 2.0,
                -Vec2::Y,
                RayCastOptions {
                    max_distance: 16.,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            ground.collider.entity,
            t.ground.expect("Tanks own terrain").entity
        );
        let before = t.duel.material_balance(arena(&state)).unwrap();
        let hash = t.duel.terrain()[0].hash;
        place(
            &mut state,
            id,
            ground.point + Vec2::Y * (height + half),
            0.0,
        );
        let mut first = None;
        for frame in 0..210 {
            tick(&mut state);
            let t = tanks(&state);
            assert!(t.duel.impacts().is_empty());
            let field = &t.duel.terrain()[0];
            if first.is_none() && field.hash != hash {
                let balance = t.duel.material_balance(arena(&state)).unwrap();
                assert_eq!(balance.initial, balance.solid + balance.loose);
                let grains = balance.loose - before.loose;
                assert!((1..=16).contains(&grains), "released {grains}");
                for grain in t.duel.grains() {
                    let p = arena(&state).motion(grain.body()).unwrap().position;
                    assert!(p.distance_to(ground.point) < 5.0, "{p:?}");
                }
                first = Some(frame);
            }
        }
        assert_eq!(first.is_some(), enabled && height > 1.0);
        let balance = tanks(&state).duel.material_balance(arena(&state)).unwrap();
        assert_eq!(balance.initial, balance.solid + balance.loose);
    }
}

#[test]
fn a_shot_and_its_predicted_landing_stop_on_the_same_loose_cell() {
    let (mut state, id) = released();
    // Interpose a loose block just ahead of a round already in flight.
    let shell = loop {
        tick(&mut state);
        assert!(tanks(&state).result.is_none());
        if let Some(shot) = tanks(&state).duel.shells().find(|s| s.age == 15) {
            break shot;
        }
    };
    let half = CELL_HALF * tanks(&state).layout.pitch;
    let aim = shell.velocity.normalized();
    let center = shell.position + aim * (half + 1.5 * shell.velocity.length() / 60.0);
    place(&mut state, id, center, libm::atan2f(aim.y, aim.x));
    // A full solve publishes the moved collider to the world's queries.
    tick(&mut state);
    let face_hits = tanks(&state).face_hits;
    let loose = tanks(&state).damage.knocked_loose();
    let predicted = tanks(&state)
        .duel
        .landing(arena(&state), shell.source, None)
        .unwrap();
    tick(&mut state);
    let t = tanks(&state);
    let impact = t
        .duel
        .impacts()
        .iter()
        .find(|i| i.source == shell.source)
        .unwrap();
    assert_eq!(impact.collider.entity, id.entity);
    assert!(
        impact.point.distance_to(predicted) < 0.02,
        "{:?} vs {predicted:?}",
        impact.point
    );
    assert_eq!(t.face_hits, face_hits);
    assert_eq!(t.damage.knocked_loose(), loose);
    assert!(!t.duel.shells().any(|s| s.source == shell.source));
    let world = arena(&state);
    let impulse = t.duel.placement().debris_impulse(impact.point);
    let motion = world.motion(id).unwrap();
    let delta = motion.linear_velocity - world.gravity() * (2.0 / 60.0);
    assert!(delta.dot(aim) > 0.0);
    assert!(delta.length() <= impulse.speed);
    let stopped = impact
        .intercepted
        .iter()
        .find(|(body, _)| *body == id)
        .unwrap()
        .1;
    assert!(stopped <= impact.unmodeled);
    assert!(
        0.5 * world.body_mass(id).unwrap() * delta.length_squared()
            <= stopped * t.duel.placement().scale.powi(4) + 0.1
    );
    assert_face_agreement(&state, "the struck cell keeps its marking");
}

#[test]
fn the_loose_cell_sinks_even_under_full_buoyancy() {
    use engine_rapier::buoyancy::{BuoyancyConfig, BuoyantBody};
    use engine_water::{Boundary, PoolSpec, WaterWorld};
    // Rain and Tanks are separate events. Lend the actual released cell to
    // a full, still pool using Rain's forces and the Clock's own gravity.
    let (mut state, id) = released();
    let layout = tanks(&state).layout;
    let size = 2.0 * CELL_HALF * layout.pitch;
    place(&mut state, id, Vec2::ZERO, 0.0);
    let mut water = WaterWorld::new(
        crate::floor::responsive::water_config(layout),
        vec![PoolSpec {
            left: -8.,
            column_width: 1.,
            bed: vec![-10.; 16],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for i in 0..16 {
        water.add_to_pool(0, i as f64 - 7.5, 14.).unwrap();
    }
    let world = &mut arena(&state).clone();
    let dt = 1.0 / f64::from(FIXED_HZ);
    for _ in 0..60 {
        world.clear_forces();
        let report =
            BuoyantBody::apply_box_forces(world, id, &water, BuoyancyConfig::default(), dt)
                .unwrap();
        assert!((report.submerged_fraction - 1.).abs() < 1e-5);
        assert!(report.force.y > 0.0);
        world.step(dt as f32);
    }
    let motion = world.motion(id).unwrap();
    assert!(motion.position.y < -size * 0.5 && motion.linear_velocity.y < 0.);
    assert!(
        (world.body_mass(id).unwrap() - engine_material::ROCK.density * size * size).abs() < 1e-4
    );
}

/// Let the CPUs hit the same cell repeatedly. No teleports or test shots.
fn to_a_split(seed: u64) -> (ClockState, BodyId) {
    let mut state = ready(5.0 / 3.0, seed, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    let mut strikes = [0; MAX_LOOSE];
    let mut first_marks = [None; MAX_LOOSE];
    loop {
        assert!(
            tanks(&state).result.is_none(),
            "a cell breaks before the result"
        );
        tick(&mut state);
        let t = tanks(&state);
        for hit in t.duel.impacts() {
            let intercepted = hit.intercepted.iter().map(|(_, work)| work).sum::<f32>();
            assert!(intercepted <= hit.unmodeled + 0.01);
            let Some(&(id, _)) = hit
                .intercepted
                .iter()
                .find(|(id, _)| id.entity == hit.collider.entity)
            else {
                continue;
            };
            let index = (id.entity.value() - canonical::TANKS_CELLS.start) as usize;
            strikes[index] += 1;
            let visible = assert_face_agreement(&state, "the struck cell");
            let mark = visible.iter().find(|s| s.body == Some(id)).unwrap();
            let group: Vec<_> = visible
                .iter()
                .filter(|s| s.slot == mark.slot && s.cell == mark.cell)
                .collect();
            let binding = arena(&state).loading_binding(hit.collider).unwrap();
            if group.len() == 1 {
                if strikes[index] == 1 {
                    first_marks[index] = Some((mark.id, binding));
                    let crack = t
                        .cracks()
                        .find(|(_, center, _)| *center == mark.origin)
                        .unwrap();
                    assert!(crack.0.distance_to(hit.point) < 1e-3);
                    assert!((0.0..1.0).contains(&crack.2));
                }
                continue;
            }
            assert!(strikes[index] > 1, "a fresh cell withstands the first hit");
            assert_eq!(group.len(), 4);
            let (original, source) = first_marks[index].unwrap();
            assert_eq!(original, mark.id);
            assert_ne!(source, binding, "even the reused slot is a fresh body");
            let world = arena(&state);
            assert!(!world.loading_region_is_live(source.region));
            let side = 2.0 * CELL_HALF * t.layout.pitch;
            for piece in group {
                assert_eq!(piece.source, SurfaceSource::Rigid);
                let body = piece.body.unwrap();
                let mass = world.body_mass(body).unwrap();
                assert!((4.0 * mass - engine_material::ROCK.density * side * side).abs() < 1e-4);
                assert!((piece.footprint.max.x - CELL_HALF / 2.0).abs() < 1e-4);
                let token = world
                    .loading_binding(ColliderId::new(body.entity, ColliderRole::PRIMARY, 0))
                    .unwrap();
                assert!(world.loading_region_is_live(token.region));
            }
            return (state, id);
        }
    }
}

#[test]
fn the_four_pieces_keep_their_surfaces_into_the_return_then_merge() {
    let (mut state, id) = to_a_split(2);
    let before = state.digit_surfaces();
    let mark = *before.iter().find(|s| s.body == Some(id)).unwrap();
    let group: Vec<_> = before
        .iter()
        .filter(|s| s.slot == mark.slot && s.cell == mark.cell)
        .collect();
    let mut hit_a_quarter = false;
    let mut shared = false;
    let mut weakened = false;
    while tanks(&state).result.is_none() {
        tick(&mut state);
        let tank_list = tanks(&state).duel.tanks(arena(&state));
        if tank_list.iter().any(|t| {
            t.frame_integrity > 0.0 && t.frame_integrity < 1.0 && t.health > 0.0 && t.present
        }) && !weakened
        {
            weakened = true;
        }
        for hit in tanks(&state).duel.impacts() {
            hit_a_quarter |= group
                .iter()
                .any(|s| s.body.unwrap().entity == hit.collider.entity);
            shared |= hit
                .intercepted
                .iter()
                .filter(|(_, work)| *work > 0.0)
                .count()
                > 1;
        }
    }
    assert!(hit_a_quarter && shared && weakened);
    while tanks(&state).wreck.fresh_crush(tanks(&state).tick) {
        for piece in &group {
            assert!(arena(&state).contains_body(piece.body.unwrap()));
        }
        tick(&mut state);
    }
    let moving = assert_face_agreement(&state, "the pieces fly home");
    for piece in &group {
        assert!(!arena(&state).contains_body(piece.body.unwrap()));
        let flying = moving.iter().find(|s| s.id == piece.id).unwrap();
        assert_eq!(flying.source, SurfaceSource::Return);
        assert_eq!(flying.departing, piece.id != mark.id);
    }
    for _ in 0..RETURN_TICKS {
        tick(&mut state);
    }
    let home = assert_face_agreement(&state, "one cell again");
    let cell = home.iter().find(|s| s.id == mark.id).unwrap();
    assert_eq!(cell.source, SurfaceSource::Anchored);
    assert_eq!(
        cell.origin,
        tanks(&state)
            .layout
            .slot_cell_center(usize::from(mark.slot), mark.cell)
    );
    for piece in group.iter().filter(|p| p.id != mark.id) {
        assert!(!home.iter().any(|s| s.id == piece.id));
    }
}

#[test]
fn a_paused_reading_change_then_cancel_retires_all_the_pieces() {
    let (mut state, _) = to_a_split(4);
    // A quarter of the second broken cell takes another pair of hits.
    // One of its chips then strikes a tank before the reading changes.
    let mut marked = Vec::new();
    let chips = 'fight: loop {
        tick(&mut state);
        let t = tanks(&state);
        assert!(t.result.is_none(), "a quarter breaks before the result");
        for hit in t.duel.impacts() {
            let visible = assert_face_agreement(&state, "a second fracture");
            let Some(piece) = visible.iter().find(|s| {
                s.source == SurfaceSource::Rigid
                    && s.body.is_some_and(|id| id.entity == hit.collider.entity)
            }) else {
                continue;
            };
            if piece.footprint.max.x == CELL_HALF / 2.0
                && t.cracks().any(|(_, center, _)| center == piece.origin)
            {
                marked.push(piece.id);
            }
            if piece.footprint.max.x == CELL_HALF / 4.0 {
                assert!(marked.contains(&piece.id));
                break 'fight visible
                    .iter()
                    .filter(|s| s.slot == piece.slot && s.cell == piece.cell)
                    .filter(|s| s.footprint.max.x == CELL_HALF / 4.0)
                    .map(|s| s.body.unwrap())
                    .collect::<Vec<_>>();
            }
        }
    };
    assert_eq!(chips.len(), 4);
    for &id in &chips {
        assert!((arena(&state).body_mass(id).unwrap() - 1.6).abs() < 1e-4);
    }
    assert!((0..60).any(|_| {
        tick(&mut state);
        tanks(&state).duel.contacts().iter().any(|c| {
            chips.iter().any(|id| c.entities.contains(&id.entity))
                && c.unpriced.is_none()
                && c.absorbed.iter().sum::<f32>() > 0.0
        })
    }));
    let before = state.digit_surfaces();
    let counts = state.surface_accounting();
    ClockScenario::step(&mut state, &[], Duration::ZERO);
    assert_eq!(state.digit_surfaces(), before);
    assert_eq!(state.surface_accounting(), counts);
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(0, 0, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    let flying = assert_face_agreement(&state, "midnight");
    for old in before.iter().filter(|s| s.source == SurfaceSource::Rigid) {
        assert!(!arena(&state).contains_body(old.body.unwrap()));
        let current = flying.iter().find(|s| s.id == old.id).unwrap();
        assert_eq!(current.source, SurfaceSource::Return);
        assert!(old.origin.distance_to(current.origin) < 1e-4);
    }
    state.finish_event();
    ClockScenario::step(&mut state, &[], Duration::ZERO);
    assert_face_agreement(&state, "after a canceled return");
    assert_eq!((state.body_count(), state.collider_count()), (0, 0));
    assert_eq!(
        state.surface_accounting().live,
        state.digit_surfaces().len()
    );
}
