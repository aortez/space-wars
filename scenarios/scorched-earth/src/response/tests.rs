use super::*;
use engine_rapier::{terrain::PreparedRelease, world::ContactPoint};
use engine_terrain::CellCoord;

mod cascade;
mod crossing;
mod demolition;
mod erosion;
mod fault;
mod fines;
mod flood;
mod flooded;
mod fracture;
mod laser;
mod moon;
mod mud;
mod press;
mod ruts;
mod seam;
mod stress;
mod valley;

pub(super) fn step(state: &mut ScorchedState, fire: bool, drive: f32) {
    let action = ScorchedAction::Controls(Controls {
        fire,
        drive,
        ..Default::default()
    })
    .encode();
    ScorchedScenario::step(
        state,
        &[action],
        Duration::from_secs_f64(1. / FIXED_HZ as f64),
    );
}

pub(super) fn ready(scene: Landscape) -> ScorchedState {
    let mut state = ScorchedState::terrain_trial(scene, 7);
    for _ in 0..90 {
        step(&mut state, false, 0.);
    }
    state.audit().unwrap();
    state
}

fn first_hit(state: &mut ScorchedState) {
    for tick in 0..90 {
        step(state, tick == 0, 0.);
        if state.impacts == 1 {
            assert_eq!(state.shots, 1);
            state.audit().unwrap();
            return;
        }
    }
    panic!("missed the face of the trial bank");
}

fn position(state: &ScorchedState, player: usize) -> Vec2 {
    state
        .physics
        .motion(state.tanks[player].body)
        .unwrap()
        .position
}

#[test]
fn two_rounds_colliding_above_the_floor_do_not_spend_their_bursts_on_dirt() {
    let mut s = ready(Landscape::Bank);
    let floor = s.terrain[0].terrain.hash();
    for (owner, direction) in [(0, 1.), (1, -1.)] {
        s.duel.spawn_shell(
            &mut s.physics,
            owner,
            Vec2::new(-12. - direction, -4.),
            Vec2::X * (direction * 24.),
            10,
            None,
            1 + owner as u64,
            None,
        );
    }
    let rounds = s.shells.iter().map(|s| s.body.entity).collect::<Vec<_>>();
    for _ in 0..5 {
        step(&mut s, false, 0.);
        if s.shells.is_empty() {
            break;
        }
    }
    assert_eq!(s.impacts, 2);
    assert_eq!(s.impact_events.len(), 2);
    for hit in &s.impact_events {
        assert!(rounds.contains(&hit.collider.entity));
        assert!(hit.intercepted.is_empty());
    }
    assert_eq!(s.response_report().unwrap().work, 0.);
    assert_eq!(s.terrain[0].terrain.hash(), floor);
    assert_eq!(s.loose_cells(), 0);
    s.audit().unwrap();
}

#[test]
fn same_contact_cannot_break_the_far_face_across_an_air_gap() {
    let mut bank = ready(Landscape::Bank);
    let mut split = ready(Landscape::Split);
    let original = split.terrain[0].terrain.clone();
    first_hit(&mut bank);
    first_hit(&mut split);
    assert!(
        bank.flashes
            .last()
            .unwrap()
            .0
            .distance_to(split.flashes.last().unwrap().0)
            < 0.001
    );
    let work = bank.response_report().unwrap().work;
    assert!((work - split.response_report().unwrap().work).abs() < 0.01);
    // In both fields the wall starts at x = -3.5 m. Only one has a
    // continuous path to x = -1.5 m. Check before grains fly across.
    for state in [&bank, &split] {
        let report = state.response_report().unwrap();
        assert!(report.released > 0 && report.cracked > 0);
        assert!(report.kinetic > 0. && report.fracture > 0.);
        assert!(report.kinetic + report.fracture <= report.work);
        assert_eq!(state.loose_cells(), report.released);
        let far = state
            .loose
            .iter()
            .any(|g| state.physics.motion(g.body()).unwrap().position.x >= -1.5);
        assert_eq!(
            far,
            state.response.as_ref().unwrap().scene == Landscape::Bank
        );
    }
    for y in 0..FIELD_HEIGHT as i32 {
        for x in FIELD_WIDTH as i32 / 2 - 3..FIELD_WIDTH as i32 {
            let cell = CellCoord::new(x, y);
            assert_eq!(split.terrain[0].terrain.cell(cell), original.cell(cell));
        }
    }
}

#[test]
fn elastic_response_then_visible_wear_then_breakage_at_the_same_face() {
    let mut state = ready(Landscape::Bank);
    let entry = CellCoord::new(FIELD_WIDTH as i32 / 2 - 7, FIELD_HEIGHT as i32 / 2);
    assert!(
        pulse::solve(
            &state.terrain[0].terrain,
            entry,
            -Vec2::X,
            1.,
            Some(10),
            &mut []
        )
        .edits
        .is_empty()
    );
    for hit in 1..=2 {
        let field = &state.terrain[0].terrain;
        let result = pulse::solve(field, entry, -Vec2::X, 10., Some(10), &mut []);
        assert!(result.fracture > 0. && result.fracture <= 10.);
        let plan = PreparedRelease::new(field, &result.edits).unwrap();
        assert_eq!(plan.grain_count(), result.kicks.len());
        assert!(
            state
                .duel
                .commit_releases(&mut state.physics, vec![(0, plan)])
        );
        let cell = state.terrain[0].terrain.cell(entry).unwrap();
        if hit == 1 {
            assert!((1..HARDNESS).contains(&cell.durability));
            assert!(state.loose.is_empty());
        } else {
            assert_eq!(cell.material, MaterialId::VOID);
            assert!(!state.loose.is_empty());
        }
        state.audit().unwrap();
    }
}

#[test]
fn refused_release_leaves_even_partial_cracks_and_ids_untouched() {
    let mut state = ready(Landscape::Canopy);
    state.duel.loose = LooseTerrain::new(LooseTerrainConfig {
        max_grains: 1,
        ..state.loose.config()
    })
    .unwrap();
    let before = (
        state.terrain[0].terrain.hash(),
        state.next_id,
        state.audit().unwrap(),
    );
    first_hit(&mut state);
    let report = state.response_report().unwrap();
    assert!(report.refused && report.work > 0.);
    assert_eq!(
        (report.fracture, report.kinetic, report.detached),
        (0., 0., 0)
    );
    assert_eq!(state.rejected_blasts, 1);
    assert_eq!(state.terrain.len(), 1);
    assert_eq!(
        (
            state.terrain[0].terrain.hash(),
            state.next_id,
            state.audit().unwrap()
        ),
        before
    );
}

#[test]
fn only_the_struck_grain_or_free_piece_recoils() {
    let mut state = ready(Landscape::Bank);
    first_hit(&mut state);
    let grain = state.loose.iter().next().unwrap();
    let grain_id = grain.body();
    let other = state.loose.iter().nth(1).unwrap().body();
    let fragment = &state.terrain[1];
    let piece = fragment.assembly.body();
    assert!((state.physics.body_mass(piece).unwrap() - CELL_SIZE * CELL_SIZE).abs() < 0.001);
    let ground = state.terrain[0].terrain.hash();
    let still = state.physics.motion(other).unwrap().linear_velocity;
    for body in [grain_id, piece] {
        let start = state.physics.motion(body).unwrap();
        let contact = ContactPoint {
            position: start.position - Vec2::X * (CELL_SIZE / 2.),
            normal: -Vec2::X,
        };
        state.duel.displace(&mut state.physics, body, contact, 10.);
        let delta = state.physics.motion(body).unwrap().linear_velocity - start.linear_velocity;
        let report = state.response_report().unwrap();
        assert!(delta.x > 0. && delta.y == 0.);
        assert!(
            (0.5 * state.physics.body_mass(body).unwrap() * delta.length_squared()
                - report.kinetic)
                .abs()
                < 0.001
        );
        assert!(report.kinetic <= report.work);
        assert_eq!(state.physics.motion(other).unwrap().linear_velocity, still);
        assert_eq!(state.terrain[0].terrain.hash(), ground);
        state.audit().unwrap();
    }
}

#[test]
fn one_shot_opens_a_route_over_the_ridge_and_grains_settle() {
    let mut open = ready(Landscape::Ridge);
    let mut intact = open.clone();
    for tick in 0..1100 {
        let drive = if tick >= 4 * FIXED_HZ { 1. } else { 0. };
        step(&mut open, tick == 0, drive);
        step(&mut intact, false, drive);
        if tick % 60 == 0 {
            open.audit().unwrap();
            intact.audit().unwrap();
        }
    }
    assert_eq!((open.impacts, intact.impacts), (1, 0));
    assert!(position(&intact, 0).x < -3.5);
    assert!(position(&open, 0).x > 2.);
    assert!(open.deposited_cells() > 0);
    assert_eq!(
        open.audit().unwrap().initial,
        intact.audit().unwrap().initial
    );
}

#[test]
fn falling_load_breaks_a_braced_frame_and_can_be_escaped() {
    let mut braced = ready(Landscape::Canopy);
    let mut escaping = braced.clone();
    let mut slab = None;
    let mut dropped = false;
    for tick in 0..300 {
        if tick == 1 {
            escaping.command(Command::Select);
        }
        step(
            &mut escaping,
            tick == 0,
            if (2..=196).contains(&tick) { 1. } else { 0. },
        );
        step(&mut braced, tick == 0, 0.);
        if braced.impacts == 1 && slab.is_none() {
            let part = braced
                .terrain
                .iter()
                .skip(1)
                .map(|f| f.assembly.body())
                .find(|&b| braced.physics.body_mass(b).unwrap() > 60.)
                .expect("the disconnected roof has a rigid body");
            assert!(braced.response_report().unwrap().detached_tonnes > 60.);
            assert_eq!(braced.tanks[1].health, 100.);
            slab = Some(part);
        }
        if let Some(body) = slab
            && let Some(m) = braced.physics.motion(body)
        {
            dropped |= m.position.y < -6. && m.linear_velocity.y < -10.;
        }
        if tick % 30 == 0 {
            braced.audit().unwrap();
            escaping.audit().unwrap();
        }
    }
    assert!(dropped);
    assert_eq!((braced.impacts, escaping.impacts), (1, 1));
    assert!(braced.tanks[1].frame.failed());
    assert_eq!(braced.tanks[1].health, 0.);
    assert!(!braced.playable(1) && braced.playable(0));
    assert!(position(&escaping, 1).x > 12.);
    assert!(escaping.tanks[1].health > 95.);
    assert!(!escaping.tanks[1].frame.failed());
    let d = escaping.dust_report().unwrap();
    assert!(d.landing_cells >= d.landing_fines && d.landing_fines > 0);
    // The slab breaks in its own right without replacing the shot report.
    let shot = escaping.response_report().unwrap();
    assert!(shot.detached_tonnes > 60.);
    assert_eq!(d.produced_cells, d.landing_fines + shot.pulverized as u64);
}

#[test]
fn either_tank_can_take_the_first_turn_without_a_bot_delay() {
    let mut s = ready(Landscape::Split);
    s.command(Command::Select);
    step(&mut s, true, 0.);
    step(&mut s, true, 0.);
    assert_eq!(s.tank_summary(1).3, 1);
    assert_eq!(s.tank_summary(0).3, 0);
    s.command(Command::Select);
    step(&mut s, true, 0.);
    assert_eq!(s.tank_summary(0).3, 1);
    assert_eq!(s.shots, 2);
    for _ in 0..360 {
        step(&mut s, false, 0.);
    }
    assert_eq!(s.shots, 2);
    s.audit().unwrap();
}

#[test]
fn trial_controls_reset_only_the_trial_and_preserve_the_seats() {
    let normal = ScorchedState::new(Default::default(), 7);
    assert!(normal.response_report().is_none());
    let mut s = ready(Landscape::Bank);
    first_hit(&mut s);
    let hash = s.observation_hash();
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(s.observation_hash(), hash);
    s.set_two_player(true);
    s.set_seat_labels([Some("One".into()), Some("Two".into())]);
    for scene in [
        Landscape::Ridge,
        Landscape::Canopy,
        Landscape::Split,
        Landscape::Valley,
        Landscape::Dam,
        Landscape::Quarry,
        Landscape::Cascade,
        Landscape::Flooded,
        Landscape::Seam(Formation::Clay),
        Landscape::Press(Press::Heavy),
        Landscape::Fracture(Span::BRIDGE),
        Landscape::Faults(Outcrop::Right),
        Landscape::Crossing(Crossing::Upper),
        Landscape::Demolition(Site::Tower),
        Landscape::MOON,
        Landscape::Bank,
    ] {
        s.command(Command::Demo);
        assert_eq!(s.response.as_ref().unwrap().scene, scene);
        s.command(Command::Shape);
        assert_eq!(s.response.as_ref().unwrap().scene, scene);
        assert!(s.config.two_player);
        assert_eq!(s.seat_labels[1].as_deref(), Some("Two"));
        assert_eq!(s.shots, 0);
        assert_eq!(s.response_report().unwrap().work, 0.);
        s.audit().unwrap();
    }
}
