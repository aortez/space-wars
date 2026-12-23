//! Alternate order at the running workshop. Leave the regular visitor
//! in charge until it reaches the saw. Then follow the same pilot and
//! the same timber through a short job on the ground beside the motor.
use super::*;
use engine_rapier::{
    spaceling::{
        SpacelingControl,
        joinery::{PlankCut, TimberPeg},
        shelter::{
            build::Fastening,
            mill::{RoofMill, SawStage, Sawyer},
        },
    },
    world::{JointId, JointRole},
};

#[test]
fn cut_a_floorboard_pull_it_clear_of_the_motor_and_stand_on_it() {
    for side in [-1., 1.] {
        let mut state = at_saw(side);
        order_floor(&mut state, side);
    }
}

fn at_saw(side: f32) -> ClockState {
    let mut state = if side < 0. {
        Bank::East.timber()
    } else {
        tested_at(12249, [12, 28, 10], 0).expect("duel did not supply a test stand")
    };
    wait_for(&mut state, Work::Sawing, 85);
    for _ in 0..5 * SECOND {
        if workshop(&state).saw_progress().is_some() {
            return state;
        }
        advance_clock(&mut state);
    }
    panic!("could not reach the cut");
}

fn order_floor(state: &mut ClockState, side: f32) {
    let operator = state.stranded.spaceling.take().unwrap();
    let floor_y = operator.layout.floor_y;
    let mut pilot = operator.spaceling;
    let mut facing = operator.facing;
    assert_eq!(facing, side);
    let shop = operator.workshop.unwrap();
    let jet = shop.jet;
    let mut stand = shop.stand.unwrap();
    let original = stand.timber.body;
    let world = state.arena.held(Owner::Stranded).unwrap();
    let start = world.motion(original).unwrap().position;
    let before = pilot.snapshot(world).unwrap();
    let product = PlankCut::Floor;
    // Start a fresh second of reach at the higher cut.
    for _ in 0..SECOND {
        let world = state.arena.held_mut(Owner::Stranded).unwrap();
        assert!(
            stand
                .sawing_point(&pilot, world, &jet, facing, product)
                .is_some()
        );
        pilot.apply_control(world, SpacelingControl::default(), world.gravity(), DT);
        advance_clock(state);
    }
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let timber = state
        .grove
        .iter_mut()
        .find_map(|tree| tree.saw_plank(world, &pilot, &mut stand, &jet, facing, product))
        .unwrap();
    assert_eq!(timber.body, original);
    assert!((world.body_mass(original).unwrap() - 0.01125).abs() < 1e-6);
    assert!((world.body_mass(stand.timber.body).unwrap() - 0.06375).abs() < 1e-6);
    let board = TimberPeg {
        timber,
        foot: JointId::new(original.entity, JointRole::PRIMARY),
        support: stand.support,
    };
    // Give the new cut a physics tick before querying the hand.
    pilot.apply_control(world, SpacelingControl::default(), world.gravity(), DT);
    advance_clock(state);
    let mut released = false;
    let mut steady = 0;
    let mut standing = 0;
    for _ in 0..8 * SECOND {
        let world = state.arena.held_mut(Owner::Stranded).unwrap();
        let suit = pilot.snapshot(world).unwrap();
        assert_eq!(suit.knockdowns, before.knockdowns);
        assert!(stand.clamped(world, &jet));
        let pos = world.motion(original).unwrap().position;
        let gap = (world.motion(jet.body()).unwrap().position.x - pos.x) * side;
        let ahead = (pos.x - suit.motion.position.x) * side;
        // Let go after the tail clears the nozzle, before the grip can
        // tip the board upright. Back out of its way until it comes down.
        let carrying = pilot.grip(world).is_some();
        let take = !released && !carrying;
        let drop = carrying && gap >= 0.50;
        let walk = if board.anchored(world) {
            if ahead > 0.015 {
                (1.6 * ahead).min(0.25)
            } else {
                0.
            }
        } else if take {
            0.
        } else if carrying || pos.y - floor_y > 0.09 {
            -0.20
        } else if ahead > 0.43 {
            (2. * (ahead - 0.43)).clamp(0.025, 0.12)
        } else {
            0.
        } * side;
        pilot.control_grip(world, &mut facing, walk, take || drop, |id| {
            id.entity == original.entity
        });
        if take {
            assert_eq!(pilot.grip(world).unwrap().collider.entity, original.entity);
        }
        released |= drop;
        if released && walk == 0. && board.floor_point(&pilot, world, facing).is_some() {
            steady += 1;
            if steady == SECOND {
                assert!(board.fasten_floor(&pilot, world, facing));
            }
        } else {
            steady = 0;
        }
        if walk == 0.
            && board.anchored(world)
            && suit
                .support
                .is_some_and(|s| s.collider.entity == original.entity)
        {
            assert!((start.x - pos.x) * side > 1.);
            assert!(ahead.abs() < 0.03);
            assert!(suit.motion.position.y - before.motion.position.y > 0.05);
            standing += 1;
        } else {
            standing = 0;
        }
        pilot.apply_control(
            world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            world.gravity(),
            DT,
        );
        advance_clock(state);
    }
    assert!(standing >= 4 * SECOND);
    assert!(board.anchored(state.arena.world().unwrap()));
    assert!(state.grove.iter().any(|tree| {
        [timber, stand.timber].iter().all(|piece| {
            tree.offcuts()
                .iter()
                .any(|p| p.body == piece.body && p.half == piece.half)
        })
    }));
}

#[test]
fn the_roof_order_yields_three_separate_boards_and_keeps_the_motor_on_the_remainder() {
    for side in [-1., 1.] {
        let mut state = at_saw(side);
        let operator = state.stranded.spaceling.take().unwrap();
        let mut pilot = operator.spaceling;
        let mut facing = operator.facing;
        assert_eq!(facing, side);
        let shop = operator.workshop.unwrap();
        let mut mill = RoofMill::new(shop.stand.unwrap(), shop.jet);
        let original = mill.stand.timber.body;
        let mut sawyer = Sawyer::default();
        let mut work = Fastening::default();
        let world = state.arena.held(Owner::Stranded).unwrap();
        let start = world.motion(original).unwrap().position;
        let before = pilot.snapshot(world).unwrap();
        let out = -facing;
        let mut grips = vec![];
        for _ in 0..16 * SECOND {
            let world = state.arena.held_mut(Owner::Stranded).unwrap();
            assert!(mill.stand.clamped(world, &mill.jet));
            assert_eq!(pilot.snapshot(world).unwrap().knockdowns, before.knockdowns);
            let action = sawyer.decide(mill.view(), &pilot, world, facing, DT);
            assert_ne!(sawyer.stage(), SawStage::Stopped);
            if sawyer.stage() == SawStage::Ready {
                break;
            }
            pilot.control_grip(world, &mut facing, action.walk, action.toggle, |id| {
                mill.planks.iter().any(|p| p.body.entity == id.entity)
            });
            if action.toggle
                && let Some(grip) = pilot.grip(world)
            {
                grips.push(grip.collider.entity);
            }
            let held = sawyer.tool_held() && action.walk == 0.;
            if work.work_mill(mill.view(), &pilot, world, facing, held, DT) {
                let plank = state
                    .grove
                    .iter_mut()
                    .find_map(|tree| {
                        tree.saw_plank(
                            world,
                            &pilot,
                            &mut mill.stand,
                            &mill.jet,
                            facing,
                            PlankCut::Floor,
                        )
                    })
                    .unwrap();
                mill.planks.push(plank);
            }
            pilot.apply_control(
                world,
                SpacelingControl {
                    walk: action.walk,
                    jump_held: action.jump_held,
                },
                world.gravity(),
                DT,
            );
            advance_clock(&mut state);
        }
        assert_eq!(sawyer.stage(), SawStage::Ready);
        assert_eq!(mill.planks[0].body, original);
        assert_eq!(grips.len(), 3);
        let world = state.arena.held(Owner::Stranded).unwrap();
        let mut previous = f32::INFINITY;
        for (i, piece) in mill.planks.iter().enumerate() {
            assert_eq!(grips[i], piece.body.entity);
            assert!((world.body_mass(piece.body).unwrap() - 0.01125).abs() < 1e-6);
            let pos = world.motion(piece.body).unwrap().position;
            let distance = (pos.x - start.x) * out;
            assert!(
                distance > 1.25 && previous - distance > 0.5,
                "{previous} {distance}"
            );
            assert!((pos.y - operator.layout.floor_y - 0.0375).abs() < 0.01);
            previous = distance;
        }
        assert!((world.body_mass(mill.stand.timber.body).unwrap() - 0.04125).abs() < 1e-6);
        assert!(state.grove.iter().any(|tree| {
            mill.planks.iter().chain([&mill.stand.timber]).all(|piece| {
                tree.offcuts()
                    .iter()
                    .any(|p| p.body == piece.body && p.half == piece.half)
            })
        }));
    }
}
