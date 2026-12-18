use super::*;

fn fallen_tip() -> (ClockState, BodyId) {
    let mut state = grown();
    advance(&mut state, 30);
    let log = state.break_branch([6, 3]);
    advance(&mut state, 240);
    (state, log)
}

#[test]
fn cutting_a_turning_log_keeps_its_mass_momentum_and_foliage() {
    for choice in [Crosscut::Half, Crosscut::Quarter] {
        let (mut state, log) = fallen_tip();
        check_cut(&mut state, log, Cut::Log(choice));
    }
}

#[test]
fn a_cleat_takes_only_a_quarter_of_the_matching_remainder() {
    let (mut state, log) = fallen_tip();
    let tree = &mut state.grove[0];
    let world = state.arena.world_mut().unwrap();
    let step = tree
        .split_log(world, log, Cut::Log(Crosscut::Quarter))
        .unwrap();
    assert!(tree.offcut(world, log, Cut::Cleat(log)).is_none());
    let cut = Cut::Cleat(step.body);
    let stock = tree.offcut(world, log, cut).unwrap();
    assert_eq!(stock.length, 0.1875);
    assert!((stock.mass.mass - 0.028125).abs() < 1e-6);
    check_cut(&mut state, log, cut);
}

fn check_cut(state: &mut ClockState, log: BodyId, choice: Cut) {
    let tree = &mut state.grove[0];
    let world = state.arena.world_mut().unwrap();
    let source = tree.wood.values().find(|b| b.body == log).unwrap();
    let original = source.shape.length;
    let old = source.frame(world);
    assert!(!source.foliage.is_empty());
    let root_of_needles = old.point(cell(source.foliage[0].cell));
    let count = world.body_count();
    let old_mass = world.body_mass(log).unwrap();
    let old_center = world.center_of_mass(log).unwrap();
    let old_inertia = world.dynamic_body_inertia(log).unwrap();
    let velocity = Vec2::new(2., 1.);
    let spin = -3.;
    assert!(world.set_velocity(log, velocity, spin, true));
    let piece = tree.split_log(world, log, choice).unwrap();
    assert_eq!(world.body_count(), count + 1);
    assert!(
        tree.split_log(world, log, Cut::Log(Crosscut::Half))
            .is_none()
    );
    assert!(tree.split_log(world, log, choice).is_none());
    let length = original * choice.at().fraction();
    assert_eq!(piece.half, Vec2::new(length * 0.5, 0.25));
    assert!((world.body_mass(piece.body).unwrap() - 0.150 * length).abs() < 1e-6);
    let tip = tree.wood.values().find(|b| b.body == log).unwrap();
    let needle = tip.frame(world).point(cell(tip.foliage[0].cell));
    assert!(needle.distance_to(root_of_needles) < 1e-5);
    assert_eq!(tip.shape.length, original - length);
    let cut = world
        .body_point_to_world(log, Vec2::Y * (-tip.shape.length * 0.5))
        .unwrap();
    let other = world
        .body_point_to_world(piece.body, Vec2::X * piece.half.x)
        .unwrap();
    assert!(cut.distance_to(other) < 1e-5);

    let mut total = 0.;
    let mut moment = Vec2::ZERO;
    let mut momentum = Vec2::ZERO;
    let mut angular = 0.;
    for body in [log, piece.body] {
        let motion = world.motion(body).unwrap();
        let mass = world.body_mass(body).unwrap();
        let offset = world.center_of_mass(body).unwrap() - old_center;
        let linear = motion.linear_velocity * mass;
        total += mass;
        moment += offset * mass;
        momentum += linear;
        angular += world.dynamic_body_inertia(body).unwrap() * motion.angular_velocity
            + offset.x * linear.y
            - offset.y * linear.x;
    }
    assert!((total - old_mass).abs() < 1e-6);
    assert!(moment.length() < 1e-5);
    assert!(momentum.distance_to(velocity * old_mass) < 1e-5);
    assert!((angular - spin * old_inertia).abs() < 1e-5);
}

#[test]
fn growth_preserves_the_cut_and_the_offcut_floats_and_retires_independently() {
    let (mut state, log) = fallen_tip();
    let tree = &mut state.grove[0];
    let world = state.arena.world_mut().unwrap();
    let piece = tree
        .split_log(world, log, Cut::Log(Crosscut::Half))
        .unwrap()
        .body;
    assert!(tree.offcut(world, log, Cut::Cleat(piece)).is_none());
    let mass = world.body_mass(log).unwrap();
    let before = state.evergreen().unwrap();
    advance(&mut state, 720);
    let after = state.evergreen().unwrap();
    assert!(after.age > before.age);
    let tip = after.wood.iter().find(|b| b.body == log).unwrap();
    assert_eq!(tip.mass, mass);
    assert_eq!(tip.half.y, 0.25);
    let offcut = after.wood.iter().find(|b| b.body == piece).unwrap();
    assert!(offcut.tissue.is_none() && !offcut.attached);
    let low = offcut.motion.position.y;
    state.preview_event(Event::Aquarium);
    for _ in 0..1200 {
        advance(&mut state, 1);
        if state
            .arena
            .world()
            .unwrap()
            .motion(piece)
            .unwrap()
            .position
            .y
            > low + 1.
        {
            break;
        }
    }
    let world = state.arena.world_mut().unwrap();
    assert!(world.motion(piece).unwrap().position.y > low + 1.);
    assert!(world.set_pose(piece, Vec2::new(0., -200.), 0., true));
    advance(&mut state, 1);
    assert!(state.grove[0].offcuts.is_empty());
    let world = state.arena.world().unwrap();
    assert!(!world.contains_body(piece) && world.contains_body(log));
}

#[test]
fn a_connected_limb_is_not_stock_for_a_cut() {
    let mut state = grown();
    let tree = &mut state.grove[0];
    let world = state.arena.world_mut().unwrap();
    let bodies = world.body_count();
    let branch = tree.wood.values().next().unwrap().body;
    assert!(
        tree.split_log(world, branch, Cut::Log(Crosscut::Half))
            .is_none()
    );
    assert_eq!(world.body_count(), bodies);
    assert!(tree.offcuts.is_empty());
}
