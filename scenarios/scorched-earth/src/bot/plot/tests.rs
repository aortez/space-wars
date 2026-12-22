use super::*;
use crate::bot_lab::{AimCase, stationary_case};

fn step(state: &mut ScorchedState) {
    state.advance(0.0);
}

/// Steps until the first shell from `player` lands, and returns its record.
fn first_shot(state: &mut ScorchedState, player: usize) -> ShotObservation {
    for _ in 0..1200 {
        step(state);
        if let Some(shot) = state
            .shot_observations()
            .iter()
            .find(|shot| shot.launch.owner == player)
        {
            return *shot;
        }
    }
    panic!("no shell landed, mode {}", state.bots[player].mode);
}

/// A wall halfway between the stationary tanks, too tall for any arc to
/// clear, with no opening.
fn solid_wall(state: &mut ScorchedState) {
    let id = PhysicsId::new(1_000_000);
    let mut part = ColliderSpec::cuboid(ColliderId::new(id, ColliderRole::PRIMARY, 0), 0.5, 62.5);
    part.local_position = Vec2::new(0.0, 57.5);
    assert!(state.physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[part],
    ));
    // Rays meet a body once a step has indexed it.
    let next_shot = state.tanks[0].next_shot;
    state.tanks[0].next_shot = u64::MAX;
    step(state);
    state.tanks[0].next_shot = next_shot.max(state.tick);
}

/// The height at which a fired shell crosses the middle wall. Shells fly
/// exact parabolas between ticks.
fn height_at_wall(shot: &ShotObservation) -> f32 {
    let launch = shot.launch;
    let t = -launch.origin.x / launch.velocity.x;
    launch.origin.y + launch.velocity.y * t - 0.5 * GRAVITY * t * t
}

#[test]
fn a_plotted_shot_goes_through_the_only_opening_in_a_wall() {
    use crate::bot_lab::WALL_WINDOW;
    let through =
        |shot: &ShotObservation| (WALL_WINDOW.0..WALL_WINDOW.1).contains(&height_at_wall(shot));
    for shape in [GrainShape::Round, GrainShape::Hexagon] {
        let mut state = stationary_case(shape, AimCase::Wall, CpuPolicy::Plotted);
        let shot = first_shot(&mut state, 0);
        assert_eq!(shot.termination, "opponent", "{shape:?}: {shot:?}");
        assert_eq!(shot.assessment, "useful hit");
        assert!(through(&shot), "{shape:?}: {}", height_at_wall(&shot));
        let plot = state.bots[0].plot.as_ref().unwrap();
        let band: Vec<_> = plot
            .arcs
            .iter()
            .filter(|arc| arc.reaches())
            .map(|arc| arc.elevation.to_degrees().round() as u16)
            .collect();
        // Only the arcs through the window reach, and the shot took the
        // middle one.
        assert!(band.len() >= 3, "{band:?}");
        assert!(
            band.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "{band:?}"
        );
        assert!(
            band.iter().all(|degrees| (15..40).contains(degrees)),
            "{band:?}"
        );
        assert_eq!(
            shot.launch.elevation.to_degrees().round() as u16,
            band[(band.len() - 1) / 2]
        );
        // The window survives the blast, and the next shot goes through it
        // too.
        while state.shot_observations().len() < 2 {
            step(&mut state);
            assert!(state.tick < 1200, "no second shot");
        }
        let second = state.shot_observations()[1];
        assert_eq!(second.assessment, "useful hit", "{shape:?}: {second:?}");
        assert!(through(&second), "{shape:?}: {}", height_at_wall(&second));

        // Learning's first shot strikes the wall above the window.
        let mut learning = stationary_case(shape, AimCase::Wall, CpuPolicy::Calibrated);
        let shot = first_shot(&mut learning, 0);
        assert_eq!(shot.termination, "terrain", "{shot:?}");
        assert!(shot.end.x.abs() < 1.0, "{shot:?}");
        assert!(shot.end.y > WALL_WINDOW.1, "{shot:?}");
    }
}

#[test]
fn with_no_opening_a_plotted_tank_fires_the_burst_nearest_the_target() {
    let mut state = stationary_case(GrainShape::Hexagon, AimCase::Flat, CpuPolicy::Plotted);
    solid_wall(&mut state);
    let shot = first_shot(&mut state, 0);
    let plot = state.bots[0].plot.as_ref().unwrap();
    assert_eq!(plot.reaching, 0);
    assert_eq!(shot.termination, "terrain");
    let nearest = plot
        .arcs
        .iter()
        .filter_map(|arc| arc.miss)
        .fold(f32::INFINITY, f32::min);
    assert_eq!(plot.chosen.unwrap().miss, Some(nearest));
    assert!((shot.end.x + 0.5).abs() < 0.01, "{shot:?}");
}

#[test]
fn a_plotted_shell_lands_where_its_trace_did() {
    for case in [
        AimCase::Flat,
        AimCase::Uphill,
        AimCase::Downhill,
        AimCase::Ridge,
    ] {
        let mut state = stationary_case(GrainShape::Hexagon, case, CpuPolicy::Plotted);
        let shot = first_shot(&mut state, 0);
        // The fired plot stays until the next shot's begins.
        let plot = state.bots[0].plot.as_ref().unwrap();
        assert!(plot.fired);
        let arc = plot.chosen.unwrap();
        assert_eq!(shot.launch.elevation, arc.elevation, "{case:?}");
        assert_eq!(shot.launch.power, arc.power, "{case:?}");
        assert_eq!(shot.termination, arc.termination, "{case:?}");
        assert!(
            shot.end.distance_to(arc.end) < 5e-3,
            "{case:?}: dist={} {shot:?} {arc:?}",
            shot.end.distance_to(arc.end)
        );
        assert!(arc.reaches(), "{case:?}: {arc:?}");
        assert_eq!(shot.assessment, "useful hit", "{case:?}");
        assert_eq!(state.bots[0].mode, "waiting to plot", "{case:?}");
    }
}

#[test]
fn plotting_spreads_its_rays_over_ticks_and_firing_waits_for_it() {
    let mut state = stationary_case(GrainShape::Round, AimCase::Flat, CpuPolicy::Plotted);
    let mut cast = 0;
    while state.tanks[0].shots == 0 {
        let ready = state.bots[0].plotted_arc().is_some();
        assert_eq!(state.bot_allows_fire(0), ready);
        step(&mut state);
        let plot = state.bots[0].plot.as_ref().unwrap();
        assert!(plot.casts - cast <= CASTS_PER_TICK, "{}", plot.casts - cast);
        cast = plot.casts;
        assert!(state.tick < 600, "never fired");
    }
    let plot = state.bots[0].plot.as_ref().unwrap();
    assert!(plot.fired);
    assert_eq!(
        plot.arcs.len(),
        usize::from(HIGHEST_DEGREES - LOWEST_DEGREES + 1)
    );
    assert!(plot.casts > 4 * CASTS_PER_TICK, "{}", plot.casts);
    assert!(plot.finished.unwrap() < state.tick);
    assert_eq!(state.bots[0].mode, "watching shot");
}

#[test]
fn a_plotted_tank_holds_its_ground_only_while_it_has_a_plotted_hit() {
    let mut state = driving::tests::fixture(GrainShape::Round, BankStrength::Off, |_| -5.0);
    state.config.demo = true;
    state.config.cpu_driving = true;
    state.config.cpu_policy = [CpuPolicy::Plotted; 2];
    let mut plot = Plot::new(&state, &state.physics, 0);
    let mut arc = TracedArc {
        elevation: 45.0_f32.to_radians(),
        power: 30.0,
        end: plot.target,
        termination: "opponent",
        miss: Some(0.0),
        ticks: 60,
    };
    plot.finished = Some(state.tick);
    plot.chosen = Some(arc);
    state.bots[0].plot = Some(plot.clone());
    state.duel.bots[0].hit(state.duel.tick, 10.0);
    assert_eq!(state.bot_drive(0), None);
    assert_eq!(state.bots[0].relocations, 0);
    assert!(state.bot_allows_fire(0));

    arc.termination = "terrain";
    arc.miss = Some(6.0);
    plot.chosen = Some(arc);
    state.bots[0].plot = Some(plot);
    state.duel.bots[0].hit(state.duel.tick, 10.0);
    state.bot_drive(0);
    assert_eq!(state.bots[0].relocations, 1);
    assert!(state.bots[0].plot.is_none(), "moving drops the plot");
    assert!(!state.bot_allows_fire(0));
}

#[test]
fn plotted_duels_clone_replay_and_conserve_both_shapes() {
    for shape in [GrainShape::Round, GrainShape::Hexagon] {
        let mut state = ScorchedState::new(
            ScorchedConfig {
                shape,
                demo: true,
                cpu_footing: [true; 2],
                cpu_policy: [CpuPolicy::Plotted; 2],
                ..Default::default()
            },
            42,
        );
        for _ in 0..330 {
            step(&mut state);
        }
        let mut replay = state.clone();
        for i in 0..1200 {
            step(&mut state);
            step(&mut replay);
            if i % 60 == 0 {
                assert_eq!(state.observation_hash(), replay.observation_hash());
                state.audit().unwrap();
            }
        }
        assert!(state.shots >= 4, "{shape:?}: {}", state.shots);
        assert!(
            state
                .shot_observations()
                .iter()
                .any(|shot| shot.assessment == "useful hit"),
            "{shape:?}"
        );
    }
}

#[test]
fn firing_power_meets_the_target_from_a_still_or_moving_tank() {
    let gravity = GRAVITY;
    for degrees in [15.0_f32, 30.0, 45.0, 60.0, 75.0] {
        let elevation = degrees.to_radians();
        let direction = Vec2::new(libm::cosf(elevation), libm::sinf(elevation));
        let power = firing_power(
            Vec2::ZERO,
            direction,
            Vec2::ZERO,
            Vec2::new(30.0, 0.0),
            cannon::MAX_POWER,
        )
        .unwrap();
        let launch = direction * power;
        let t = 30.0 / launch.x;
        let height = (launch.y - 0.5 * gravity * DT) * t - 0.5 * gravity * t * t;
        assert!(height.abs() < 1e-3, "{degrees}: {height}");
        for (velocity, target) in [
            (Vec2::new(1.5, 0.0), Vec2::new(25.0, -4.0)),
            (Vec2::new(-0.5, 0.3), Vec2::new(18.0, 3.0)),
        ] {
            let power =
                firing_power(Vec2::ZERO, direction, velocity, target, cannon::MAX_POWER).unwrap();
            let launch = direction * power + velocity;
            let t = target.x / launch.x;
            let height = (launch.y - 0.5 * gravity * DT) * t - 0.5 * gravity * t * t;
            assert!((height - target.y).abs() < 1e-3, "{degrees}: {height}");
        }
    }
    // A barrel pointing below the target, or away from it, has no power.
    let flat = Vec2::new(
        libm::cosf(10.0_f32.to_radians()),
        libm::sinf(10.0_f32.to_radians()),
    );
    assert_eq!(
        firing_power(
            Vec2::ZERO,
            flat,
            Vec2::ZERO,
            Vec2::new(10.0, 20.0),
            cannon::MAX_POWER
        ),
        None
    );
    let away = Vec2::new(-flat.x, flat.y);
    assert_eq!(
        firing_power(
            Vec2::ZERO,
            away,
            Vec2::ZERO,
            Vec2::new(10.0, 0.0),
            cannon::MAX_POWER
        ),
        None
    );
}

#[test]
fn firing_power_prefers_an_in_range_speed_when_hull_lift_gives_two() {
    let elevation = 45.0_f32.to_radians();
    let direction = Vec2::new(libm::cosf(elevation), libm::sinf(elevation));
    let lift = Vec2::new(0.0, 12.0);
    let check_hit = |power: f32, target: Vec2| {
        let launch = direction * power + lift;
        let t = target.x / launch.x;
        let height = (launch.y - 0.5 * GRAVITY * DT) * t - 0.5 * GRAVITY * t * t;
        assert!((height - target.y).abs() < 1e-3, "power={power} h={height}");
    };

    // Faster root is ~142 m/s (above MAX_POWER); slower root is ~25.3 m/s (valid).
    let target = Vec2::new(20.0, 22.0);
    let power = firing_power(Vec2::ZERO, direction, lift, target, cannon::MAX_POWER).unwrap();
    assert!(
        (cannon::MIN_POWER..=cannon::MAX_POWER).contains(&power),
        "expected slower in-range speed, got {power}"
    );
    assert!((power - 25.3).abs() < 0.2, "{power}");
    check_hit(power, target);

    // Faster root is ~35.6 m/s (valid); slower root is ~6.3 m/s (below MIN_POWER).
    let close = Vec2::new(5.0, 7.0);
    let power = firing_power(Vec2::ZERO, direction, lift, close, cannon::MAX_POWER).unwrap();
    assert!(
        (cannon::MIN_POWER..=cannon::MAX_POWER).contains(&power),
        "expected faster in-range speed, got {power}"
    );
    assert!((power - 35.6).abs() < 0.2, "{power}");
    check_hit(power, close);

    // Both roots (~38.4 and ~27.8 m/s) are in range: prefer the shorter flight.
    let mid = Vec2::new(15.0, 18.8);
    let power = firing_power(Vec2::ZERO, direction, lift, mid, cannon::MAX_POWER).unwrap();
    assert!((power - 38.4).abs() < 0.2, "{power}");
    check_hit(power, mid);

    // Neither root is in range: pick the one closest to the cannon's limits
    // (142 m/s vs ~11.1 m/s when max_power is 48 and target is slightly closer).
    let near = Vec2::new(9.0, 11.0);
    let power = firing_power(Vec2::ZERO, direction, lift, near, cannon::MAX_POWER).unwrap();
    assert!(
        power < cannon::MIN_POWER,
        "expected closer out-of-range slower root, got {power}"
    );
    check_hit(power, near);
}

#[test]
fn the_choice_is_the_middle_of_the_widest_band_that_reaches() {
    let arc = |degrees: u16, miss: Option<f32>| TracedArc {
        elevation: f32::from(degrees).to_radians(),
        power: 20.0,
        end: Vec2::ZERO,
        termination: if miss.is_some() { "terrain" } else { "self" },
        miss,
        ticks: 60,
    };
    let arcs: Vec<_> = (10..=30)
        .map(|degrees| match degrees {
            12..=14 => arc(degrees, Some(0.0)),
            20..=24 => arc(degrees, Some(1.0)),
            27 => arc(degrees, None),
            _ => arc(degrees, Some(5.0)),
        })
        .collect();
    let chosen = choose(&arcs, None).unwrap();
    assert_eq!(chosen.elevation, 22.0_f32.to_radians());
    assert_eq!(
        choose(&arcs, Some(false)).unwrap().elevation,
        21.0_f32.to_radians()
    );
    assert_eq!(
        choose(&arcs, Some(true)).unwrap().elevation,
        23.0_f32.to_radians()
    );

    // With nothing in reach, the nearest burst wins, and a shell that hits its
    // own tank is never chosen.
    let arcs: Vec<_> = (10..=20)
        .map(|degrees| match degrees {
            15 => arc(degrees, Some(3.0)),
            16 => arc(degrees, None),
            _ => arc(degrees, Some(8.0)),
        })
        .collect();
    assert_eq!(
        choose(&arcs, None).unwrap().elevation,
        15.0_f32.to_radians()
    );
    assert!(choose(&[arc(40, None)], None).is_none());
}

#[test]
fn a_plot_restarts_when_the_hull_velocity_at_the_pivot_changes() {
    let mut state = driving::tests::fixture(GrainShape::Round, BankStrength::Off, |_| -5.0);
    state.config.demo = true;
    state.config.cpu_driving = false;
    state.config.cpu_policy = [CpuPolicy::Plotted; 2];
    let body = state.tanks[0].body;
    assert!(
        state
            .physics
            .set_velocity(body, Vec2::new(0.8, 0.0), 0.0, true)
    );
    let plot = Plot::new(&state.duel, &state.physics, 0);
    // Small jitter within the margin keeps the plot.
    assert!(
        state
            .physics
            .set_velocity(body, Vec2::new(0.5, 0.0), 0.0, true)
    );
    assert!(!plot.moved(&state.duel, &state.physics, 0));

    // Coming to rest shifts the pivot velocity by 0.8 > PIVOT_VELOCITY_MARGIN.
    assert!(state.physics.set_velocity(body, Vec2::ZERO, 0.0, true));
    assert!(plot.moved(&state.duel, &state.physics, 0));

    // Hull spin alone also shifts the pivot's carried velocity (PIVOT_HEIGHT = 0.8).
    let resting = Plot::new(&state.duel, &state.physics, 0);
    assert!(state.physics.set_velocity(body, Vec2::ZERO, 0.4, true));
    assert!(!resting.moved(&state.duel, &state.physics, 0));
    assert!(state.physics.set_velocity(body, Vec2::ZERO, 0.8, true));
    assert!(resting.moved(&state.duel, &state.physics, 0));
}

#[test]
fn a_driving_plotted_tank_waits_for_the_hull_to_settle_before_plotting() {
    let mut state = driving::tests::fixture(GrainShape::Round, BankStrength::Off, |_| -5.0);
    state.config.demo = true;
    state.config.cpu_driving = true;
    state.config.cpu_policy = [CpuPolicy::Plotted; 2];
    state.tanks[0].next_shot = state.tick;
    let body = state.tanks[0].body;
    assert!(
        state
            .physics
            .set_velocity(body, Vec2::new(0.0, -2.0), 0.0, true)
    );
    state.duel.advance_plot(&state.physics, 0);
    assert!(state.bots[0].plot.is_none());
    assert_eq!(state.bots[0].mode, "waiting to plot");

    // Once the hull settles, plotting begins on the next tick.
    assert!(state.physics.set_velocity(body, Vec2::ZERO, 0.0, true));
    state.duel.advance_plot(&state.physics, 0);
    assert!(state.bots[0].plot.is_some());
    assert_eq!(state.bots[0].mode, "plotting");
}

#[test]
fn fired_plotted_arcs_stay_close_to_their_traced_arcs_against_a_still_target() {
    let simulate_arc = |origin: Vec2, mut velocity: Vec2, ticks: u32| -> Vec<Vec2> {
        let mut p = origin;
        let mut pts = Vec::with_capacity(ticks as usize + 1);
        pts.push(p);
        for _ in 0..ticks {
            velocity.y -= GRAVITY * DT;
            p += velocity * DT;
            pts.push(p);
        }
        pts
    };

    let mut checked = 0usize;
    for seed in 1..=8u64 {
        let mut state = ScorchedState::new(
            ScorchedConfig {
                shape: if seed % 2 == 0 {
                    GrainShape::Hexagon
                } else {
                    GrainShape::Round
                },
                demo: true,
                cpu_footing: [true; 2],
                cpu_policy: [CpuPolicy::Plotted; 2],
                ..Default::default()
            },
            seed,
        );
        let mut prev_shots = [0u64; 2];
        while state.tick < 40 * u64::from(FIXED_HZ) && state.winner().is_none() {
            let pre_poses = [
                Pose::of(&state.duel, &state.physics, 0).unwrap(),
                Pose::of(&state.duel, &state.physics, 1).unwrap(),
            ];
            step(&mut state);
            for p in 0..2 {
                if state.tanks[p].shots > prev_shots[p] {
                    prev_shots[p] = state.tanks[p].shots;
                    let pl = state.bots[p].plot.as_ref().unwrap();
                    let arc = pl.chosen.unwrap();
                    let dv = pre_poses[p]
                        .pivot_velocity()
                        .distance_to(pl.shooter.pivot_velocity());
                    assert!(
                        dv <= PIVOT_VELOCITY_MARGIN + 1e-4,
                        "seed {seed} tank {p}: pivot velocity shifted {dv}"
                    );
                    if pre_poses[1 - p].position.distance_to(pl.target) < 0.1 {
                        let sh = state
                            .shells
                            .iter()
                            .rev()
                            .find(|s| s.owner == p)
                            .and_then(|s| s.flight.as_ref())
                            .unwrap();
                        let (b, dir) = barrel(pl.shooter, pl.facing, arc.elevation);
                        let traced_v =
                            cannon::launch_velocity(dir, arc.power, b.pivot, pl.shooter.carriage());
                        let pts_traced = simulate_arc(b.muzzle, traced_v, arc.ticks);
                        let pts_fired =
                            simulate_arc(sh.launch.origin, sh.launch.velocity, arc.ticks);
                        let stray = pts_fired
                            .iter()
                            .map(|a| {
                                pts_traced
                                    .iter()
                                    .map(|b| a.distance_to(*b))
                                    .fold(f32::INFINITY, f32::min)
                            })
                            .fold(0.0_f32, f32::max);
                        assert!(
                            stray < 1.0,
                            "seed {seed} tank {p}: fired arc strayed {stray} from traced arc"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(
        checked >= 20,
        "expected >= 20 still-target shots, got {checked}"
    );
}
