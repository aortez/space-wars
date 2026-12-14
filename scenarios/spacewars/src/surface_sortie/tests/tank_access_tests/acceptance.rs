//! #250's acceptance: a pilot's trip from its ship to its tank and back on
//! the material planet, the prompts between the two, two pilots answered in
//! one step, the ground dug away at a tank's hatches, and a paused or cloned
//! round.
use super::*;
use crate::surface_sortie::tank_access::TANK_BOARDING_RANGE;
use engine_common::DirtMode;
use engine_rapier::cannon;
use engine_terrain::{Brush, CellCoord, EditMode, TerrainEdit};

const NEUTRAL: SurfaceSortieAction = SurfaceSortieAction {
    horizontal: 0.0,
    primary_held: false,
    interact_held: false,
    brake_held: false,
};
const PRESS: SurfaceSortieAction = SurfaceSortieAction {
    interact_held: true,
    ..NEUTRAL
};

/// The way up from the first planet's middle `degrees` round from where
/// seat 0's ship's entrance now stands, clockwise if negative.
fn from_entrance(state: &SurfaceSortieState, degrees: f32) -> Vec2 {
    planet_up(state, state.access_position(0)).rotate_radians(degrees.to_radians())
}

/// Steps the round with seat `i` given `inputs[i]`, and checks that each
/// pilot is one spaceling, with a body in the world while on foot and none
/// otherwise, and that the tanks' leases and the pilots agree: a tank a
/// pilot holds is the one it rides or waits for, and a tank a pilot rides or
/// waits for is live and held by it.
fn step(state: &mut SurfaceSortieState, inputs: &[SurfaceSortieAction]) {
    let actions: Vec<Action> = inputs
        .iter()
        .enumerate()
        .map(|(seat, input)| input.encode(PlayerId::from_index(seat).unwrap()))
        .collect();
    SurfaceSortieScenario::step(state, &actions, Duration::from_secs_f64(1.0 / 60.0));
    for (seat, pilot) in state.pilots.iter().enumerate() {
        let bodies = state
            .world
            .physics
            .world
            .entity_bodies(pilot_physics_id(pilot.owner))
            .len();
        assert_eq!(bodies, usize::from(pilot.on_foot()), "seat {seat}");
    }
    for tank in state.world.tank_ids() {
        let holder = |id| state.pilots.iter().find(|pilot| pilot.id == id);
        match lease(state, tank).unwrap() {
            TankLease::Ai => assert!(state.pilots.iter().all(|pilot| {
                pilot.tank() != Some(tank)
                    && pilot
                        .tank_boarding
                        .is_none_or(|request| request.tank != tank)
            })),
            TankLease::Boarding(id) => assert_eq!(
                holder(id)
                    .and_then(|pilot| pilot.tank_boarding)
                    .map(|request| request.tank),
                Some(tank)
            ),
            TankLease::Crewed(id) => {
                assert_eq!(holder(id).and_then(|pilot| pilot.tank()), Some(tank));
            }
        }
    }
    for pilot in &state.pilots {
        if let Some(tank) = pilot.tank() {
            assert_eq!(lease(state, tank), Some(TankLease::Crewed(pilot.id)));
        }
        if let Some(request) = pilot.tank_boarding {
            let held = lease(state, request.tank);
            assert_eq!(held, Some(TankLease::Boarding(pilot.id)));
        }
    }
}

fn wait(state: &mut SurfaceSortieState, ticks: usize) {
    let inputs = vec![NEUTRAL; state.player_count()];
    for _ in 0..ticks {
        step(state, &inputs);
    }
}

/// Walks seat 0's pilot along the ground until it stands within `within` of
/// where `target` finds, as the ground turns, and lets it settle there.
/// Before each step, `look` sees the round as the pilot walks.
fn walk_to(
    state: &mut SurfaceSortieState,
    target: impl Fn(&SurfaceSortieState) -> Vec2,
    within: f32,
    mut look: impl FnMut(&SurfaceSortieState),
) {
    for _ in 0..900 {
        look(state);
        let pilot = state.spaceling_snapshot(0).unwrap();
        let offset = target(state) - pilot.motion.position;
        if offset.length() <= within {
            break;
        }
        let right = Vec2::new(pilot.up.y, -pilot.up.x);
        let walk = SurfaceSortieAction {
            horizontal: offset.dot(right).signum(),
            ..NEUTRAL
        };
        step(state, &[walk]);
    }
    wait(state, 60);
    let pilot = state.spaceling_snapshot(0).unwrap().motion.position;
    let target = target(state);
    assert!(
        pilot.distance_to(target) <= within + 0.5,
        "{pilot:?} {target:?}"
    );
}

/// Digs away the ground at tank `tank`'s hatch `side` and just beyond it, six
/// cells deep. The cells go in the coming step.
fn dig_hatch(state: &mut SurfaceSortieState, tank: TankId, side: usize) {
    let (_, hatches) = state.tank_hatches(tank, None).unwrap();
    let floor = hatches[side].expect("floor at the hatch");
    let frame = motion::SurfaceFrame::read(&state.world.physics, 0);
    let local = |v: Vec2| v.rotate_radians(-frame.angle);
    // The cells run along the planet's axes. Dig down the one nearest the
    // way down at the hatch, and step out along the other, away from the
    // hull.
    let up = local(floor.normal);
    let out = local(floor.point - chassis(state, tank).position);
    let (down, beyond) = if up.y.abs() > up.x.abs() {
        ((0, -up.y.signum() as i32), (out.x.signum() as i32, 0))
    } else {
        ((-up.x.signum() as i32, 0), (0, out.y.signum() as i32))
    };
    let top = state.world.terrain.planets[&0]
        .field
        .local_to_cell(local(floor.point - floor.normal * 0.5 - frame.position))
        .unwrap();
    for column in 0..2 {
        let start = CellCoord::new(top.x + beyond.0 * column, top.y + beyond.1 * column);
        let end = CellCoord::new(start.x + down.0 * 5, start.y + down.1 * 5);
        let edit = TerrainEdit {
            brush: Brush::Capsule {
                start,
                end,
                radius: 0,
            },
            mode: EditMode::Remove,
        };
        state.world.queue_planet_edit(0, edit).unwrap();
    }
}

/// Where seat `seat`'s pilot stands, in tank `tank`'s frame.
fn out_of(state: &SurfaceSortieState, seat: usize, tank: TankId) -> Vec2 {
    let hull = chassis(state, tank);
    let pilot = state.spaceling_snapshot(seat).unwrap().motion.position;
    (pilot - hull.position).rotate_radians(-hull.angle)
}

/// #250's acceptance trip. A pilot gets out of its ship, landed on the
/// material planet, and walks to its own tank, which brakes for it to board
/// as it slides. The pilot gets out at the hatch beyond, then at the nearer
/// hatch once the ground at the first is dug away, and walks back aboard its
/// ship. It stays one spaceling with the health and jetpack charge it had,
/// and its ship and tank stay as they were.
#[test]
fn a_pilot_goes_from_its_ship_to_its_tank_and_back_as_one_spaceling() {
    let mut state = round();
    // The tank stands a short walk round from the ship's entrance, its gun
    // aimed.
    let up = from_entrance(&state, -6.8);
    let tank = place(&mut state, up, OWN);
    let aim = TankCommand {
        brake: true,
        elevation: 0.5,
        facing: -1.0,
        ..TankCommand::default()
    };
    assert!(state.world.command_tank(tank, aim));
    wait(&mut state, 30);
    let ship = state.pilots[0].vehicle;
    let identity = state.observation(0).spaceling;
    state.pilots[0].jetpack_charge = Some(0.6);
    state.pilots[0].vitals.as_mut().unwrap().health = 73.0;
    // Where `position` is on the turning planet.
    let local = |state: &SurfaceSortieState, position: Vec2| {
        let frame = state.planet_motion(0);
        (position - frame.position).rotate_radians(-frame.angle)
    };
    // Where the ship's and the tank's hulls stand on it.
    let hulls = |state: &SurfaceSortieState| {
        let physics = &state.world.physics;
        let ship = physics.world.motion(physics.ship_body(ship.0)).unwrap();
        [ship.position, chassis(state, tank).position].map(|hull| local(state, hull))
    };
    let parked = hulls(&state)[0];
    let health = |state: &SurfaceSortieState| state.observation(0).pilot_vitals.unwrap().health;
    let charge = |state: &SurfaceSortieState| {
        state.pilots[0]
            .body()
            .map_or(state.pilots[0].jetpack_charge, |body| {
                body.jetpack().map(|pack| pack.charge)
            })
            .unwrap()
    };
    // A press answered with `result`, after which the pilot has the health
    // and jetpack charge it had, and the ship and tank stand where they did.
    let transfer = |state: &mut SurfaceSortieState, result| {
        let (carried, stood) = (charge(state), hulls(state));
        step(state, &[PRESS]);
        assert_eq!(state.pilots[0].last_transfer, result);
        assert_eq!(health(state), 73.0);
        assert!((charge(state) - carried).abs() < 0.01);
        for (before, after) in stood.into_iter().zip(hulls(state)) {
            assert!(before.distance_to(after) < 0.01, "{before:?} {after:?}");
        }
    };

    assert_eq!(state.pilots[0].landing.phase, LandingPhase::Landed);
    transfer(&mut state, TransferResult::Exited);
    wait(&mut state, 30);

    // To the tank's nearer hatch.
    let exclude = Some(pilot_physics_id(state.pilots[0].owner));
    let hatch = |state: &SurfaceSortieState| {
        state.tank_hatches(tank, exclude).unwrap().1[1]
            .unwrap()
            .point
    };
    walk_to(&mut state, hatch, 0.8, |_| {});
    assert_eq!(state.tank_target(0), Some(tank));
    assert_eq!(state.transfer_readiness(0), TransferResult::Ready);

    // The tank slides off, toward its hull's +x end and away from the pilot,
    // and the pilot's press brakes it to board.
    slide(&mut state, tank, -1.5);
    assert_eq!(state.transfer_readiness(0), TransferResult::TankNotSettled);
    step(&mut state, &[PRESS]);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let id = state.pilots[0].id;
    let mut carried = charge(&state);
    for _ in 0..120 {
        if state.location(0) != PilotLocation::OnFoot {
            break;
        }
        assert_eq!(lease(&state, tank), Some(TankLease::Boarding(id)));
        assert_eq!(state.player_hud(0).prompt.unwrap().title, "Tank braking");
        carried = charge(&state);
        wait(&mut state, 1);
    }
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert!((charge(&state) - carried).abs() < 0.01);
    assert_eq!(health(&state), 73.0);
    wait(&mut state, 60);

    // Out at the hatch beyond, and back in.
    transfer(&mut state, TransferResult::Exited);
    assert!(out_of(&state, 0, tank).x > 0.0);
    wait(&mut state, 60);
    transfer(&mut state, TransferResult::Boarded);
    wait(&mut state, 30);

    // With the ground at that hatch dug away, out at the nearer one, though
    // not in the step the ground changed.
    dig_hatch(&mut state, tank, 0);
    transfer(&mut state, TransferResult::ExitBlocked);
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "Exit blocked");
    wait(&mut state, 1);
    assert_eq!(state.player_hud(0).prompt.unwrap().title, "In your tank");
    assert!(state.tank_hatches(tank, None).unwrap().1[0].is_none());
    transfer(&mut state, TransferResult::Exited);
    assert!(out_of(&state, 0, tank).x < 0.0);
    wait(&mut state, 30);

    // Back aboard the ship.
    let entrance = |state: &SurfaceSortieState| state.access_position(0);
    walk_to(&mut state, entrance, 1.0, |_| {});
    transfer(&mut state, TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(ship));
    let o = state.observation(0);
    assert_eq!((o.spaceling, o.transfers), (identity, 6));
    let shifted = hulls(&state)[0].distance_to(parked);
    assert!(shifted < 0.05, "{shifted}");
    let vessel = &state.world.ships[ship.0];
    assert_eq!(
        (vessel.life, vessel.dead, vessel.form),
        (vessel.life_max, false, ShipForm::Ship)
    );
    let snapshot = state.world.tank_snapshot(tank).unwrap();
    assert_eq!((snapshot.health, snapshot.last_damage), (TANK_HEALTH, None));
    assert_eq!(snapshot.lease, TankLease::Ai);
    let held = snapshot.command;
    assert_eq!((held.elevation, held.facing), (aim.elevation, aim.facing));
}

/// A pilot walking from its ship's hatch to its tank's hears which of the two
/// its press would board: the ship while it stands nearer the ship's hatch,
/// and the tank once it stands within reach of the tank's and nearer it,
/// though within reach of the ship's too. Its press then boards the tank.
#[test]
fn a_pilot_between_its_ship_and_its_tank_hears_which_its_press_boards() {
    let mut state = lab();
    // The floor at the tank's hatch 1 lies about 4 units round from the
    // ship's entrance, more than the entrance's reach and less than both
    // reaches together. A pilot walking from one to the other passes where
    // only the entrance reaches it, then where both do, then where only the
    // hatch does.
    let up = from_entrance(&state, -6.5);
    let tank = place(&mut state, up, OWN);
    // The pilot's side holds the planet, so no prompt to claim it shows.
    state.world.planets[0].owner_id = Some(state.pilots[0].owner.index());
    step(&mut state, &[PRESS]);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
    wait(&mut state, 30);
    let exclude = Some(pilot_physics_id(state.pilots[0].owner));
    let hatch = |state: &SurfaceSortieState| {
        state.tank_hatches(tank, exclude).unwrap().1[1]
            .unwrap()
            .point
    };
    let mut heard = [false; 3];
    walk_to(&mut state, hatch, 0.8, |state| {
        let o = state.observation(0);
        let pilot = state.spaceling_snapshot(0).unwrap().motion.position;
        let to_hatch = pilot.distance_to(hatch(state));
        let to_ship = pilot.distance_to(o.access_position);
        let title = state.player_hud(0).prompt.map(|prompt| prompt.title);
        if to_hatch <= TANK_BOARDING_RANGE && to_hatch < to_ship {
            assert_eq!(state.tank_target(0), Some(tank));
            assert_eq!(title.as_deref(), Some("At your tank's hatch"));
            heard[usize::from(to_ship <= BOARDING_RANGE)] = true;
        } else if to_ship <= BOARDING_RANGE {
            assert_eq!(state.tank_target(0), None);
            assert_eq!(title.as_deref(), Some("At your hatch"));
            heard[2] = true;
        }
    });
    assert_eq!(heard, [true; 3]);
    step(&mut state, &[PRESS]);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
}

/// Two pilots pressing in one step each ask their own sliding tank to brake,
/// board it once it is still, and get out of it in one step.
#[test]
fn two_pilots_pressing_in_one_step_each_board_and_leave_their_own_tank() {
    let mut state = round();
    let tanks = [
        place(&mut state, Vec2::X, OWN),
        place(&mut state, -Vec2::X, THEIRS),
    ];
    for (seat, &tank) in tanks.iter().enumerate() {
        stand_beside(&mut state, seat, tank, 1.0);
    }
    for tank in tanks {
        slide(&mut state, tank, 1.5);
    }
    step(&mut state, &[PRESS; 2]);
    for seat in 0..2 {
        assert_eq!(
            state.pilots[seat].last_transfer,
            TransferResult::BoardingRequested,
            "seat {seat}"
        );
    }
    for _ in 0..120 {
        if (0..2).all(|seat| state.location(seat) != PilotLocation::OnFoot) {
            break;
        }
        wait(&mut state, 1);
    }
    for (seat, &tank) in tanks.iter().enumerate() {
        assert_eq!(state.location(seat), PilotLocation::InTank(tank));
        let id = state.pilots[seat].id;
        assert_eq!(lease(&state, tank), Some(TankLease::Crewed(id)));
    }
    wait(&mut state, 30);
    step(&mut state, &[PRESS; 2]);
    for (seat, &tank) in tanks.iter().enumerate() {
        assert_eq!(state.pilots[seat].last_transfer, TransferResult::Exited);
        assert_eq!(lease(&state, tank), Some(TankLease::Ai));
    }
}

/// Two pilots getting out in one step onto one spot, one from its tank and
/// one from its ship, don't both stand there. The step answers seat 0's
/// press first. A pilot getting out of its ship finds the spot taken by one
/// just out of its tank, and a pilot getting out of its tank onto a spot
/// just taken gets out over the hull instead.
#[test]
fn two_pilots_getting_out_onto_one_spot_in_one_step_do_not_both_stand_there() {
    let spec = SurfaceSortieState::spec();
    for rider in 0..2 {
        let other = 1 - rider;
        let mut state = round();
        // The rider's tank stands so that the floor at its hatch 1 is where
        // the other pilot gets out of its ship. Its hatch 0 is blocked.
        let exit = state.access_position(other);
        let up = planet_up(&state, exit);
        let tank = place(
            &mut state,
            up.rotate_radians(-2.3_f32.to_radians()),
            [OWN, THEIRS][rider],
        );
        ride(&mut state, rider, tank);
        block(&mut state, tank, &[(3.5, -0.4)]);
        wait(&mut state, 2);
        let spot =
            state.access_position(other) + state.access_up(other) * (spec.half_height() + 0.12);
        let (_, hatches) = state.tank_hatches(tank, None).unwrap();
        assert!(hatches[0].is_none());
        let floor = hatches[1].unwrap();
        let hatch = floor.point + floor.normal * (spec.half_height() + 0.12);
        assert!(hatch.distance_to(spot) < 0.5, "{}", hatch.distance_to(spot));
        for seat in 0..2 {
            assert_eq!(state.transfer_readiness(seat), TransferResult::Ready);
        }
        step(&mut state, &[PRESS; 2]);
        assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
        let pilot = |seat| state.spaceling_snapshot(seat).unwrap().motion.position;
        if rider == 0 {
            assert_eq!(state.pilots[1].last_transfer, TransferResult::ExitBlocked);
            assert!(state.pilots[1].aboard_ship());
            assert!(pilot(0).distance_to(hatch) < 0.1);
        } else {
            assert_eq!(state.pilots[1].last_transfer, TransferResult::Exited);
            assert!(pilot(0).distance_to(spot) < 0.1);
            let roof = physics::tank_spec().chassis_half_height;
            let out = out_of(&state, 1, tank);
            assert!(
                out.x.abs() < 0.5 && out.y > roof + spec.half_height(),
                "{out:?}"
            );
        }
    }
}

/// A pilot whose tank's ground is dug away at one hatch gets out at the
/// other, though not in the step the ground changed, and once the ground at
/// both is dug away, over the hull.
#[test]
fn a_pilot_gets_out_where_ground_is_left_as_its_tanks_hatches_are_dug_away() {
    let (mut state, tank) = beside_own_tank(lab());
    step(&mut state, &[PRESS]);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    wait(&mut state, 30);
    let spec = physics::tank_spec();
    for side in 0..2 {
        dig_hatch(&mut state, tank, side);
        step(&mut state, &[PRESS]);
        assert_eq!(state.pilots[0].last_transfer, TransferResult::ExitBlocked);
        assert_eq!(state.location(0), PilotLocation::InTank(tank));
        wait(&mut state, 1);
        let (_, hatches) = state.tank_hatches(tank, None).unwrap();
        assert!(hatches[side].is_none());
        assert!(state.tank_still(tank, true));
        step(&mut state, &[PRESS]);
        assert_eq!(state.pilots[0].last_transfer, TransferResult::Exited);
        let out = out_of(&state, 0, tank);
        if side == 0 {
            assert!(out.x < -spec.chassis_half_width, "{out:?}");
            wait(&mut state, 60);
            step(&mut state, &[PRESS]);
            assert_eq!(state.location(0), PilotLocation::InTank(tank));
            wait(&mut state, 30);
        } else {
            let pilot = SurfaceSortieState::spec();
            assert!(
                out.x.abs() < 0.5 && out.y > spec.chassis_half_height + pilot.half_height(),
                "{out:?}"
            );
        }
    }
}

/// A request to board waits through the ground being dug away at the tank's
/// other hatch, and boards. It ends once the ground at the pilot's own hatch
/// is dug away, or at both.
#[test]
fn a_request_waits_through_digging_at_the_other_hatch_but_not_under_the_pilot() {
    // The pilot stands at hatch 0.
    for dug in [&[1][..], &[0], &[0, 1]] {
        let own = dug.contains(&0);
        let (mut state, tank) = beside_own_tank(lab());
        lift(&mut state, tank);
        step(&mut state, &[PRESS]);
        assert_eq!(
            state.pilots[0].last_transfer,
            TransferResult::BoardingRequested
        );
        for &side in dug {
            dig_hatch(&mut state, tank, side);
        }
        for _ in 0..5 {
            if state.pilots[0].last_transfer != TransferResult::BoardingRequested {
                break;
            }
            lift(&mut state, tank);
            wait(&mut state, 1);
        }
        if own {
            assert_eq!(state.pilots[0].last_transfer, TransferResult::TooFar);
            assert_eq!(lease(&state, tank), Some(TankLease::Ai));
            assert_eq!(state.location(0), PilotLocation::OnFoot);
            continue;
        }
        assert_eq!(
            state.pilots[0].last_transfer,
            TransferResult::BoardingRequested
        );
        for _ in 0..120 {
            if state.location(0) != PilotLocation::OnFoot {
                break;
            }
            wait(&mut state, 1);
        }
        assert_eq!(state.location(0), PilotLocation::InTank(tank));
    }
}

/// A paused round changes nothing about a pilot waiting to board its tank,
/// though the pilot presses, and a clone of the round goes on as the round
/// does, through boarding and getting out.
#[test]
fn a_paused_or_cloned_round_keeps_its_requests_and_riders() {
    let (mut state, tank) = beside_own_tank(round());
    slide(&mut state, tank, 1.5);
    step(&mut state, &[PRESS, NEUTRAL]);
    assert_eq!(
        state.pilots[0].last_transfer,
        TransferResult::BoardingRequested
    );
    let observe = |state: &SurfaceSortieState| SurfaceSortieScenario::observe(state).payload;
    let before = (observe(&state), state.world.physics.world.body_count());
    let request = state.pilots[0].tank_boarding;
    for input in [PRESS, NEUTRAL, PRESS] {
        SurfaceSortieScenario::step(
            &mut state,
            &[input.encode(PlayerId::PLAYER_1)],
            Duration::ZERO,
        );
    }
    let after = (observe(&state), state.world.physics.world.body_count());
    assert!(before == after);
    assert_eq!(state.pilots[0].tank_boarding, request);
    let mut clone = state.clone();
    for frame in 0..240 {
        let input = if frame == 180 { PRESS } else { NEUTRAL };
        step(&mut state, &[input, NEUTRAL]);
        step(&mut clone, &[input, NEUTRAL]);
        assert!(observe(&state) == observe(&clone), "frame {frame}");
        assert_eq!(lease(&state, tank), lease(&clone, tank));
    }
    let o = state.observation(0);
    assert_eq!((o.location, o.transfers), (PilotLocation::OnFoot, 2));
}

#[test]
fn tank_control_lab_runs_from_ship_to_manual_drive_and_local_defense() {
    let mut state = SurfaceSortieScenario::init_tank_control_lab(42, DirtMode::Round).unwrap();
    wait(&mut state, 200);
    let tank = state
        .world
        .tank_ids()
        .find(|&id| state.world.physics.tanks.allegiance(id) == Some(OWN))
        .unwrap();
    let other = state.world.tank_ids().find(|&id| id != tank).unwrap();
    assert_eq!(state.world.physics.tanks.allegiance(other), Some(THEIRS));
    assert_eq!(state.pilots[0].landing.phase, LandingPhase::Landed);
    step(&mut state, &[PRESS]);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    wait(&mut state, 30);
    walk_to(
        &mut state,
        |state| {
            let position = state.spaceling_snapshot(0).unwrap().motion.position;
            state
                .tank_hatches(tank, Some(pilot_physics_id(PlayerId::PLAYER_1)))
                .unwrap()
                .1
                .into_iter()
                .flatten()
                .min_by(|a, b| {
                    position
                        .distance_to(a.point)
                        .total_cmp(&position.distance_to(b.point))
                })
                .unwrap()
                .point
        },
        1.5,
        |_| {},
    );
    step(&mut state, &[PRESS]);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    let guard = state.world.tank_guard(tank).unwrap();
    let tick = Duration::from_secs_f64(1.0 / 60.0);
    let command = |state: &mut SurfaceSortieState, input: SurfaceTankAction, transfer: bool, dt| {
        SurfaceSortieScenario::step(
            state,
            &[
                input.encode(PlayerId::PLAYER_1),
                SurfaceSortieAction {
                    interact_held: transfer,
                    ..NEUTRAL
                }
                .encode(PlayerId::PLAYER_1),
            ],
            dt,
        );
    };
    let pad = SurfaceTankAction {
        pad_connected: true,
        ..Default::default()
    };
    let drive = SurfaceTankAction {
        drive: 1.0,
        aim: -1.0,
        power: 1.0,
        fire: true,
        ..pad
    };
    let before = state.world.tank_snapshot(tank).unwrap();
    command(&mut state, drive, false, tick);
    assert_eq!(
        state.world.tank_snapshot(tank).unwrap().command,
        before.command
    );
    command(&mut state, pad, false, tick);
    command(&mut state, drive, false, Duration::ZERO);
    assert_eq!(state.world.tank_shots(tank).count(), 0);
    command(&mut state, drive, false, tick);
    let after = state.world.tank_snapshot(tank).unwrap().command;
    assert_eq!(after.drive, 1.0);
    assert_eq!(after.facing, 1.0);
    assert!(after.elevation > before.command.elevation && after.power > before.command.power);
    assert_eq!(state.world.tank_shots(tank).count(), 1);
    assert_eq!(state.world.tank_shots(other).count(), 0);
    command(&mut state, SurfaceTankAction::default(), false, tick);
    let stopped = state.world.tank_snapshot(tank).unwrap().command;
    assert!(stopped.brake && !stopped.fire && stopped.drive == 0.0);
    command(&mut state, SurfaceTankAction::default(), false, tick);
    assert_eq!(state.world.tank_snapshot(tank).unwrap().command, stopped);
    command(&mut state, drive, true, tick);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(state.world.tank_snapshot(tank).unwrap().command, stopped);
    command(&mut state, pad, false, tick);
    command(
        &mut state,
        SurfaceTankAction { drive: -1.0, ..pad },
        false,
        tick,
    );
    let reversing = state.world.tank_snapshot(tank).unwrap().command;
    assert_eq!((reversing.drive, reversing.facing), (-1.0, 1.0));
    assert_eq!(reversing.elevation, after.elevation);
    command(
        &mut state,
        SurfaceTankAction { aim: 1.0, ..pad },
        false,
        tick,
    );
    let aiming = state.world.tank_snapshot(tank).unwrap().command;
    assert_eq!((aiming.drive, aiming.facing), (0.0, 1.0));
    assert!(aiming.elevation < reversing.elevation);
    let local = |state: &SurfaceSortieState| {
        let frame = state.planet_motion(0);
        (chassis(state, tank).position - frame.position).rotate_radians(-frame.angle)
    };
    let start = local(&state);
    for _ in 0..480 {
        command(
            &mut state,
            SurfaceTankAction { drive: 1.0, ..pad },
            false,
            tick,
        );
        if local(&state).distance_to(start) > 8.0 {
            break;
        }
    }
    assert!(
        local(&state).distance_to(start) > 8.0,
        "start {start:?}, end {:?}, tank {:?}",
        local(&state),
        state.world.tank_snapshot(tank)
    );
    for _ in 0..300 {
        command(
            &mut state,
            SurfaceTankAction { brake: true, ..pad },
            false,
            tick,
        );
        if state.transfer_readiness(0) == TransferResult::Ready {
            break;
        }
    }
    assert_eq!(state.world.tank_guard(tank).unwrap().plans, guard.plans);
    command(&mut state, pad, true, tick);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    wait(&mut state, 30);
    let resumed = state.world.tank_guard(tank).unwrap();
    assert!(resumed.plans > guard.plans);
    assert!(resumed.from_post.abs() < 1.0);
    assert_eq!(resumed.fired, guard.fired);
}

fn ride_lab_tank(mode: DirtMode) -> (SurfaceSortieState, TankId) {
    let mut state = SurfaceSortieScenario::init_tank_control_lab(42, mode).unwrap();
    wait(&mut state, 200);
    let tank = state
        .world
        .tank_ids()
        .find(|&id| state.world.physics.tanks.allegiance(id) == Some(OWN))
        .unwrap();
    ride(&mut state, 0, tank);
    (state, tank)
}

fn tank_step(state: &mut SurfaceSortieState, input: SurfaceTankAction) {
    SurfaceSortieScenario::step(
        state,
        &[input.encode(PlayerId::PLAYER_1)],
        Duration::from_secs_f64(1.0 / 60.0),
    );
}

#[test]
fn a_quick_exit_and_reboard_keeps_damage_reload_and_the_round_in_flight() {
    let (mut state, tank) = ride_lab_tank(DirtMode::Round);
    let player = PlayerId::PLAYER_1;
    let damage = TankDamage {
        tick: state.world.tick,
        cause: TankDamageCause::Contact,
        amount: 17.0,
        source: None,
    };
    state.world.physics.tanks.damage(tank, damage);
    state.pilots[0].vitals.as_mut().unwrap().health = 73.0;
    let neutral = SurfaceTankAction::default();
    let fire = SurfaceTankAction {
        fire: true,
        ..neutral
    };
    tank_step(&mut state, neutral);
    // The same seat also sends the ship's controls. Only the tank responds.
    let dt = Duration::from_secs_f64(1.0 / 60.0);
    SurfaceSortieScenario::step(
        &mut state,
        &[
            fire.encode(player),
            SurfaceSortieAction {
                primary_held: true,
                horizontal: 1.0,
                ..NEUTRAL
            }
            .encode(player),
            combat::SurfaceWeaponAction {
                laser: true,
                cannon: true,
            }
            .encode(player),
        ],
        dt,
    );
    let ship = &state.world.ships[0];
    assert!(!ship.dead && !ship.laser_firing && !ship.cannon_firing);
    assert_eq!((ship.thrust, ship.turn), (0.0, 0.0));
    let shot = state.world.tank_shots(tank).next().unwrap().clone();
    assert_eq!(shot.allegiance, OWN);
    SurfaceSortieScenario::step(
        &mut state,
        &[neutral.encode(player), PRESS.encode(player)],
        dt,
    );
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(
        SurfaceSortieScenario::camera_target(&state, 0, false).focus,
        camera::CameraFocus::Spaceling
    );
    // The fire buttons are still down. Release them before boarding again.
    step(&mut state, &[NEUTRAL]);
    assert!(!state.observation(0).controls_armed);
    SurfaceSortieScenario::step(
        &mut state,
        &[combat::SurfaceWeaponAction::default().encode(player)],
        dt,
    );
    wait(&mut state, 30);
    step(&mut state, &[PRESS]);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    step(&mut state, &[NEUTRAL]);
    tank_step(&mut state, neutral);
    let held = state.world.tank_snapshot(tank).unwrap();
    assert_eq!(
        (held.health, held.last_damage),
        (TANK_HEALTH - damage.amount, Some(damage))
    );
    assert_eq!(state.observation(0).pilot_vitals.unwrap().health, 73.0);
    let flying = state.world.tank_shots(tank).next().unwrap();
    assert_eq!(
        (flying.id, flying.tank, flying.allegiance),
        (shot.id, tank, OWN)
    );
    assert!(flying.end.is_none() && flying.flight.steps > shot.flight.steps);
    let ready = shot.launch.tick + cannon::RELOAD_TICKS;
    assert!(state.world.tick < ready);
    while state.world.tick < ready {
        tank_step(&mut state, fire);
        assert_eq!(state.world.tank_shots(tank).count(), 1);
    }
    tank_step(&mut state, fire);
    assert_eq!(state.world.tank_shots(tank).count(), 2);
}

#[test]
fn tank_coasts_then_reverses_under_power_without_turning_its_turret() {
    for pad_connected in [false, true] {
        let (mut state, tank) = ride_lab_tank(DirtMode::Round);
        let neutral = SurfaceTankAction {
            pad_connected,
            ..Default::default()
        };
        tank_step(&mut state, neutral);
        let initial = state.world.tank_snapshot(tank).unwrap().command;
        let speed = |state: &SurfaceSortieState| {
            let o = state.observation(0);
            o.motion
                .relative_velocity
                .dot(Vec2::X.rotate_radians(o.angle))
        };
        for _ in 0..60 {
            tank_step(
                &mut state,
                SurfaceTankAction {
                    drive: 1.0,
                    ..neutral
                },
            );
        }
        assert!(speed(&state) > 1.0);
        for _ in 0..6 {
            tank_step(&mut state, neutral);
        }
        let rolling = state.world.tank_snapshot(tank).unwrap().command;
        assert!(!rolling.brake && rolling.drive == 0.0);
        let coast = speed(&state);
        assert!(coast > 0.5, "coast {coast}");
        let reverse = SurfaceTankAction {
            drive: -1.0,
            ..neutral
        };
        tank_step(&mut state, reverse);
        let slowing = speed(&state);
        assert!(
            slowing > 0.0 && slowing < coast,
            "coast {coast}, slowing {slowing}"
        );
        for _ in 0..60 {
            tank_step(&mut state, reverse);
        }
        assert!(speed(&state) < -1.0);
        let backwards = state.world.tank_snapshot(tank).unwrap().command;
        assert_eq!(backwards.facing, initial.facing);
        assert_eq!(backwards.elevation, initial.elevation);
        for _ in 0..60 {
            tank_step(
                &mut state,
                SurfaceTankAction {
                    brake: true,
                    ..neutral
                },
            );
        }
        assert!(speed(&state).abs() < 0.5);
    }
}

#[test]
fn keyboard_can_drive_and_coast_after_a_pad_disconnect() {
    let (mut state, tank) = ride_lab_tank(DirtMode::Round);
    let keyboard = SurfaceTankAction::default();
    let pad = SurfaceTankAction {
        pad_connected: true,
        ..keyboard
    };
    let drive = SurfaceTankAction {
        drive: 1.0,
        ..keyboard
    };
    let command = |state: &SurfaceSortieState| state.world.tank_snapshot(tank).unwrap().command;
    tank_step(&mut state, pad);
    // A held key at disconnect must be released before taking over.
    tank_step(&mut state, drive);
    assert!(command(&state).brake);
    tank_step(&mut state, keyboard);
    assert!(command(&state).brake);
    tank_step(&mut state, drive);
    assert_eq!(command(&state).drive, 1.0);
    tank_step(&mut state, keyboard);
    assert!(!command(&state).brake);
    assert_eq!(command(&state).drive, 0.0);
}

#[test]
fn turret_pans_smoothly_overhead_and_stops_on_either_side() {
    let (mut state, tank) = ride_lab_tank(DirtMode::Round);
    let neutral = SurfaceTankAction::default();
    tank_step(&mut state, neutral);
    // Measure the actual barrel angle from local up as the planet turns.
    let pan = |state: &SurfaceSortieState| {
        let s = state.world.tank_snapshot(tank).unwrap();
        let right = Vec2::new(s.up.y, -s.up.x);
        s.muzzle_direction
            .dot(right)
            .atan2(s.muzzle_direction.dot(s.up))
            .to_degrees()
    };
    let limit = 90.0 - cannon::MIN_ELEVATION.to_degrees();
    for aim in [-1.0, 1.0] {
        let start = pan(&state);
        for tick in 1..=270 {
            tank_step(&mut state, SurfaceTankAction { aim, ..neutral });
            let expected = (start + aim * tick as f32 * 40.0 / 60.0).clamp(-limit, limit);
            let actual = pan(&state);
            assert!(
                (actual - expected).abs() < 0.001,
                "tick {tick}: {actual} vs {expected}"
            );
        }
        tank_step(
            &mut state,
            SurfaceTankAction {
                drive: -aim,
                ..neutral
            },
        );
        let moving = state.world.tank_snapshot(tank).unwrap().command;
        assert_eq!(
            (moving.facing, moving.elevation),
            (aim, cannon::MIN_ELEVATION)
        );
    }
}

#[test]
fn tank_control_lab_throws_dirt_from_a_round_into_the_ground() {
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let (mut state, _) = ride_lab_tank(mode);
        tank_step(&mut state, SurfaceTankAction::default());
        // Keep the shot close enough to fall back onto this planet.
        for _ in 0..100 {
            tank_step(
                &mut state,
                SurfaceTankAction {
                    power: -1.0,
                    ..Default::default()
                },
            );
        }
        let before = state.terrain_diagnostics();
        assert_eq!(before.loose_cells, 0);
        tank_step(
            &mut state,
            SurfaceTankAction {
                fire: true,
                ..Default::default()
            },
        );
        for _ in 0..240 {
            tank_step(&mut state, SurfaceTankAction::default());
            if !state.world.loose_terrain().unwrap().is_empty() {
                break;
            }
        }
        let after = state.terrain_diagnostics();
        assert_eq!(after.cannon_hits, before.cannon_hits + 1);
        assert!(after.loose_cells > 0, "{mode:?}: {after:?}");
        assert_eq!(
            after.occupied_cells + after.loose_cells as u64,
            before.occupied_cells
        );
        let ground = motion::SurfaceFrame::read(&state.world.physics, 0);
        assert!(
            state.world.loose_terrain().unwrap().iter().any(|grain| {
                let body = state.world.physics.world.motion(grain.body()).unwrap();
                let relative = body.linear_velocity - motion::point_velocity(ground, body.position);
                relative.dot((body.position - ground.position).normalized()) > 1.0
            }),
            "{mode:?}: no grains flying up from the crater"
        );
    }
}
