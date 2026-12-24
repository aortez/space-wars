//! Only the trial constructor places the parts. Walk, fly, grip, clamp,
//! fire and cut through the same action packets as a human pilot.
use super::*;
use engine_rapier::{
    navigation::NavigationGoal,
    spaceling::{jetpack::Carry, shelter::mill::SawStage},
    world::{ColliderId, ColliderRole},
};
use engine_terrain::{Brush, CellCoord, EditMode, TerrainEdit};

type State = SurfaceSortieState;

fn mill(s: &State) -> &RoofMill {
    &s.world.terrain.workshop.as_ref().unwrap().mill
}

fn world(s: &State) -> &PhysicsWorld {
    &s.world.physics.world
}

fn step(s: &mut State, input: SurfaceSortieAction, tool: bool, fire: bool) {
    let actions = input.with_workshop(PlayerId::PLAYER_1, tool, fire);
    SurfaceSortieScenario::step(s, &actions, STEP);
}

fn hold(s: &mut State, n: usize, tool: bool, fire: bool) {
    for _ in 0..n {
        step(s, Default::default(), tool, fire);
    }
}

fn relative(s: &State, at: Vec2) -> Vec2 {
    let m = world(s).motion(mill(s).stand.timber.body).unwrap();
    (at - m.position).rotate_radians(-m.angle)
}

fn walk(s: &mut State, target: f32, ticks: usize, max: f32, tool: bool) {
    for _ in 0..ticks {
        let offset = relative(s, s.spaceling_snapshot(0).unwrap().motion.position);
        let horizontal = (1.4 * (target - offset.x)).clamp(-0.65, max);
        step(
            s,
            SurfaceSortieAction {
                horizontal,
                ..Default::default()
            },
            tool,
            false,
        );
    }
}

fn grip(s: &mut State) {
    step(
        s,
        SurfaceSortieAction {
            brake_held: true,
            ..Default::default()
        },
        false,
        false,
    );
}

#[test]
fn the_tool_restarts_after_interruption_and_only_runs_in_the_workshop() {
    let mut s = SurfaceSortieScenario::init_workshop_trial(42).unwrap();
    hold(&mut s, 30, true, false);
    let work = s.observation(0).workshop.unwrap();
    assert_eq!(s.pilot_observation(0, None).workshop, Some(work));
    assert_eq!(work.progress, 0.5);
    assert_eq!(s.player_hud(0).prompt.unwrap().progress, Some(0.5));
    assert!(s.observation(0).field_build.is_none());
    let mut other = s.clone();
    grip(&mut other);
    assert_eq!(other.workshop(0).unwrap().progress, 0.);
    assert!(
        matches!(other.hand(0), Some(SurfaceHand::Holding { object, .. }) if object == STOCK.value())
    );
    hold(&mut s, 1, true, true);
    assert_eq!(s.workshop(0).unwrap().progress, 0.);
    hold(&mut s, 59, true, false);
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle {
                    center: CellCoord::new(60, 60),
                    radius: 1,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    hold(&mut s, 1, true, false);
    let work = s.workshop(0).unwrap();
    assert!(work.foot.is_none() && work.progress == 0.);
    let field = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    assert!(field.workshop(0).is_none());
    assert!(
        !String::from_utf8(SurfaceSortieScenario::observe(&field).payload)
            .unwrap()
            .contains("workshop")
    );
}

fn mounted() -> State {
    let mut s = SurfaceSortieScenario::init_workshop_trial(42).unwrap();
    let faces = world(&s)
        .surface_contacts(ColliderId::new(STOCK, ColliderRole::PRIMARY, 0))
        .filter(|c| {
            c.impulses_enabled
                && c.separation < 0.01
                && physics::is_planet_surface_support(c.collider, 0)
        })
        .map(|c| c.collider)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(faces.len(), 2);
    hold(&mut s, 60, true, false);
    assert!(mill(&s).stand.anchored(world(&s)));
    let root = s.workshop(0).unwrap().foot.unwrap();

    // Cross the block and land beyond the nozzle in the planet's moving frame.
    let mut fly = Carry::default();
    for _ in 0..200 {
        let p = s.spaceling_snapshot(0).unwrap();
        let jet = s.workshop(0).unwrap().motor;
        let frame = s.planet_motion(0);
        let up = (jet - frame.position).normalized();
        let at = jet - Vec2::new(up.y, -up.x) * 0.62 + up * 0.30;
        let goal = NavigationGoal::target(0, at, motion::point_velocity(frame, at));
        let pack = s.pilots[0].body().unwrap().jetpack().unwrap();
        let a = fly.control(&p, pack, goal, STEP.as_secs_f32());
        step(
            &mut s,
            SurfaceSortieAction {
                horizontal: a.walk,
                primary_held: a.jump_held,
                ..Default::default()
            },
            false,
            false,
        );
    }
    walk(&mut s, -2.77, 5, 0.6, false);
    grip(&mut s);
    let start = relative(&s, s.workshop(0).unwrap().motor);
    for _ in 0..200 {
        assert!(matches!(s.hand(0),Some(SurfaceHand::Holding{object,..}) if object==MOTOR.value()));
        walk(&mut s, -0.64, 1, 0.6, true);
        if mill(&s).stand.secured(world(&s), &mill(&s).jet) {
            break;
        }
    }
    let work = s.workshop(0).unwrap();
    assert!(work.clamp.is_some() && !work.carrying_motor && !work.low);
    assert!(relative(&s, work.motor).distance_to(start) > 1.8);
    assert!(work.foot.unwrap().distance_to(root) > 4.);
    assert_eq!(s.spaceling_snapshot(0).unwrap().knockdowns, 0);
    s
}

fn at_valve() -> State {
    let mut s = mounted();
    walk(&mut s, -2.75, 120, 0.6, false);
    assert!(s.workshop(0).unwrap().ready);
    s
}

#[test]
fn proof_load_passes_through_both_joints_and_stops_with_the_trigger() {
    let mut s = at_valve();
    let stand = mill(&s).stand;
    let loads = |s: &State| {
        [
            world(s).connection(stand.clamp).unwrap().load.shear,
            world(s).connection(stand.foot).unwrap().load.axial,
        ]
    };
    let mut cold = s.clone();
    let mut change = [0.; 2];
    for _ in 0..30 {
        hold(&mut cold, 1, false, false);
        hold(&mut s, 1, false, true);
        let [a, b] = loads(&s);
        let [c, d] = loads(&cold);
        change[0] += (a - c) / 30.;
        change[1] += (b - d) / 30.;
    }
    assert!((change[0] - thruster::THRUST).abs() < 0.12, "{change:?}");
    assert!((change[1] + thruster::THRUST).abs() < 0.12, "{change:?}");
    let hot = s.workshop(0).unwrap();
    assert!(hot.burning && (hot.remaining - 0.5).abs() < 1e-5);
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Proof burn");
    let tip =
        hot.motor - Vec2::from_radians(hot.angle) * (thruster::HALF.x + thruster::EXHAUST_LENGTH);
    let frame = SurfaceSortieScenario::render_frame(&s);
    assert!(frame.layers.iter().flat_map(|l| &l.primitives).any(|p|
        matches!(p,RenderPrimitive::Polygon(poly) if poly.points.iter().any(|p| Vec2::new(p.x,p.y).distance_to(tip) < 0.001))));

    // Step copies directly without Spacewars' next pre-gravity reset.
    // An extra force clear must have no effect after even the last pulse.
    let jet = mill(&s).jet.body();
    let mut check = world(&s).clone();
    assert!(check.remove_connection(stand.clamp));
    let mut cleared = check.clone();
    cleared.clear_body_forces(jet);
    check.step(STEP.as_secs_f32());
    cleared.step(STEP.as_secs_f32());
    assert_eq!(check.motion(jet), cleared.motion(jet));
    hold(&mut s, 4, false, false);
    assert!(!s.workshop(0).unwrap().burning);
    assert_eq!(s.workshop(0).unwrap().remaining, hot.remaining);
    hold(&mut s, 40, false, true);
    assert_eq!(s.workshop(0).unwrap().remaining, 0.);
    assert!(!s.workshop(0).unwrap().burning);
}

#[test]
fn a_blocked_exhaust_or_missing_footing_shuts_the_valve() {
    let mut near = mounted();
    hold(&mut near, 6, false, true);
    assert_eq!(mill(&near).jet.remaining(), thruster::BURN_SECONDS);
    let mut s = at_valve();
    let stand = mill(&s).stand;
    let work = s.workshop(0).unwrap();
    let mut conflict = s.clone();
    hold(&mut conflict, 1, true, true);
    let owner = PlayerId::PLAYER_1;
    let [pilot, tool, fire] = SurfaceSortieAction::default().with_workshop(owner, false, true);
    let mine = SurfaceMiningAction {
        held: true,
        ..Default::default()
    }
    .encode(owner);
    SurfaceSortieScenario::step(&mut conflict, &[pilot, tool, fire, mine], STEP);
    assert_eq!(mill(&conflict).jet.remaining(), work.remaining);

    let up = -Vec2::from_radians(work.angle);
    let mut blocked = s.clone();
    blocked
        .lay_wood(42_010, Vec2::splat(0.08), work.motor + up, up)
        .unwrap();
    hold(&mut blocked, 1, false, true);
    assert_eq!(mill(&blocked).jet.remaining(), work.remaining);
    assert!(!blocked.workshop(0).unwrap().ready);

    let frame = s.planet_motion(0);
    let hole = (work.foot.unwrap() - frame.position).rotate_radians(-frame.angle);
    let mut blast = s.clone();
    blast.world.queue_fixture_release(0, hole, 2).unwrap();
    let planet = &s.world.terrain.planets[&0];
    let center = planet
        .geometry
        .contact_cell(&planet.field, hole, hole.normalized())
        .unwrap();
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle { center, radius: 2 },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    for trial in [&mut blast, &mut s] {
        hold(trial, 1, false, true);
        assert!(world(trial).connection(stand.foot).is_none());
        assert!(stand.clamped(world(trial), &mill(trial).jet));
        assert_eq!(mill(trial).jet.remaining(), work.remaining);
        assert!(!trial.workshop(0).unwrap().broken);
    }
    hold(&mut s, 25, false, true);
    assert!(
        s.workshop(0).unwrap().motor.distance_to(frame.position)
            < work.motor.distance_to(frame.position) - 0.5
    );
    assert_eq!(mill(&s).jet.remaining(), work.remaining);
}

#[test]
fn an_overloaded_clamp_keeps_its_failure_record() {
    let mut s = at_valve();
    let stand = mill(&s).stand;
    let work = s.workshop(0).unwrap();
    let jet = mill(&s).jet.body();
    let impulse = Vec2::from_radians(work.clamp.unwrap().1) * 8.;
    assert!(s.world.physics.world.apply_impulse(jet, impulse, true));
    hold(&mut s, 1, false, false);
    assert!(s.workshop(0).unwrap().broken);
    assert!(!world(&s).contains_joint(stand.clamp));
    hold(&mut s, 60, false, true);
    assert!(world(&s).connection(stand.clamp).unwrap().failure.is_some());
    assert_eq!(mill(&s).jet.remaining(), work.remaining);
}

pub(crate) fn low_mill_ready() -> State {
    let mut s = at_valve();
    hold(&mut s, 30, false, true);
    walk(&mut s, -1.07, 170, 0.6, false);
    hold(&mut s, 1, true, false);
    assert!(s.workshop(0).unwrap().carrying_motor);
    // A backward tug starts the turn. Let the loose motor settle on
    // its side, then push the flat end against the pinned timber.
    walk(&mut s, -1.37, 1, 0.6, false);
    grip(&mut s);
    walk(&mut s, -1.23, 68, 0.6, false);
    let seat = -0.25 - 2. * thruster::HALF.x - SurfaceSortieState::spec().radius + 0.006;
    for _ in 0..220 {
        walk(&mut s, seat, 1, 0.18, true);
        if s.workshop(0).unwrap().low {
            break;
        }
    }
    let work = s.workshop(0).unwrap();
    assert!(work.low && work.foot.is_some() && !work.ready);
    s
}

#[test]
fn refit_the_same_jet_saw_three_boards_and_pin_the_first() {
    let mut s = low_mill_ready();
    let work = s.workshop(0).unwrap();
    let mut crater = s.clone();
    let frame = s.planet_motion(0);
    let hole = (work.foot.unwrap() - frame.position).rotate_radians(-frame.angle);
    crater.world.queue_fixture_release(0, hole, 2).unwrap();
    hold(&mut crater, 1, false, true);
    let loose = crater.workshop(0).unwrap();
    assert!(loose.foot.is_none() && loose.low && !loose.broken);
    assert_eq!(loose.remaining, work.remaining);

    hold(&mut s, 1, false, false);
    let mass = world(&s).body_mass(mill(&s).stand.timber.body).unwrap();
    let mut sawyer = s.workshop_sawyer().unwrap();
    let mut pulled = std::collections::BTreeSet::new();
    let mut withdrew = false;
    for _ in 0..2500 {
        let actions = s.sawyer_actions(&mut sawyer).unwrap();
        SurfaceSortieScenario::step(&mut s, &actions, STEP);
        let shop = s.workshop(0).unwrap();
        withdrew |= shop.withdrawing;
        if shop.sawing {
            assert!(shop.foot.is_none());
        }
        if let Some(SurfaceHand::Holding { object, .. }) = s.hand(0) {
            pulled.insert(object);
        }
        if matches!(sawyer.stage(), SawStage::Ready | SawStage::Stopped) {
            break;
        }
    }
    assert_eq!(sawyer.stage(), SawStage::Ready);
    let m = mill(&s);
    assert!(withdrew && m.full() && m.stand.clamped(world(&s), &m.jet));
    assert_eq!(m.jet.remaining(), work.remaining);
    assert_eq!(m.planks[0].body.entity, STOCK);
    assert_eq!(s.world.terrain.wood.len(), 4);
    for cut in &m.planks {
        assert!(pulled.contains(&cut.body.entity.value()));
        assert_eq!(s.world.terrain.wood[&cut.body.entity].half, cut.half);
        assert!((2. * cut.half.y - PlankCut::Floor.thickness()).abs() < 1e-6);
    }
    let total: f32 = s
        .world
        .terrain
        .wood
        .values()
        .map(|b| world(&s).body_mass(b.body).unwrap())
        .sum();
    assert!((total - mass).abs() < 1e-5);
    walk(&mut s, -2.32, 65, 0.6, false);
    hold(&mut s, 4, false, false);
    hold(&mut s, 60, true, false);
    assert!(s.workshop(0).unwrap().board_pins[0].is_some());
    assert_eq!(s.spaceling_snapshot(0).unwrap().knockdowns, 0);
}
