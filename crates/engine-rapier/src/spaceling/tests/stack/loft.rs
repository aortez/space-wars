//! Move the whole yard along the local tangent. The pilot must be
//! able to deliver from either side with gravity pointing off-axis.
use super::*;
use crate::{
    spaceling::shelter::{
        build::FLOORBOARD_HALF,
        loft::{BoardWork, Loft, LoftBuilder, LoftSite, LoftStage},
    },
    tree::DRAG,
};

#[test]
fn fly_both_loads_above_a_moving_bank_in_local_gravity() {
    carry_from_bank(Visit::Build);
}

#[test]
fn resume_with_both_boards_washed_down_a_moving_bank() {
    carry_from_bank(Visit::Recover);
}

#[test]
fn a_bank_that_keeps_both_pegs_still_allows_both_deliveries() {
    carry_from_bank(Visit::Stashed);
}

#[test]
fn aim_downhill_under_the_roof_on_both_sides_of_a_moving_bank() {
    carry_from_bank(Visit::Runoff);
}

#[test]
fn lift_the_roof_only_when_the_stack_is_still_relative_to_the_bank() {
    carry_from_bank(Visit::Stack);
}

#[test]
fn recharge_with_the_roof_in_hand_on_a_moving_bank_and_return_empty() {
    carry_from_bank(Visit::Crossing);
}

#[test]
fn shorten_a_loaded_flight_onto_the_nearer_replacement_floor() {
    carry_from_bank(Visit::Brake);
}

#[test]
fn brake_for_cover_on_the_way_back_to_the_deck_on_a_moving_bank() {
    carry_from_bank(Visit::EmptyReturn);
}

#[test]
fn pull_a_board_off_a_moving_log_only_if_there_is_room_behind_it() {
    carry_from_bank(Visit::OnLog);
}

#[test]
fn lift_a_balanced_overhang_without_using_it_as_a_bearing_for_a_peg() {
    carry_from_bank(Visit::Overhang);
}

#[test]
fn check_for_room_under_the_roof_before_pegging_a_slipped_deck() {
    carry_from_bank(Visit::Nudge);
}

#[test]
fn store_on_the_lower_shelf_before_climbing_for_the_roof() {
    carry_from_bank(Visit::Store);
}

#[test]
fn pin_the_deck_then_cross_the_obstruction_for_the_roof() {
    carry_from_bank(Visit::Pin);
}

#[test]
fn push_a_log_off_the_deck_from_either_side_of_a_moving_bank() {
    carry_from_bank(Visit::Clear);
}

const LOG: PhysicsId = PhysicsId::new(10);

#[derive(Clone, Copy, PartialEq)]
enum Visit {
    Build,
    Recover,
    Stashed,
    Runoff,
    Stack,
    Crossing,
    Brake,
    EmptyReturn,
    OnLog,
    Overhang,
    Nudge,
    Store,
    Pin,
    Clear,
}

// At the interruption the pilot is 43 metres out and heading in.
// Offer the distant landing first. Either the whole bank stays still
// or both pieces move along the tangent. Neither is in the index yet.
fn replace_bank(world: &mut PhysicsWorld, angle: f32, side: f32) -> [ColliderId; 2] {
    assert!(world.remove_entity(FLOOR));
    let up = Vec2::Y.rotate_radians(angle);
    let out = right(up) * side;
    let (kind, velocity) = if side > 0. {
        (BodyKind::Fixed, Vec2::ZERO)
    } else {
        (BodyKind::KinematicVelocity, out * 0.8)
    };
    [(11, -12., 48.), (12, 46., 10.)].map(|(id, centre, half_span)| {
        let id = PhysicsId::new(id);
        let panel = ColliderId::new(id, ColliderRole::PRIMARY, 0);
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                kind,
                position: out * centre - up * 0.5,
                angle,
                linear_velocity: velocity,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(panel, half_span, 0.5)],
        ));
        panel
    })
}

fn carry_from_bank(visit: Visit) {
    let crossing = matches!(visit, Visit::Crossing | Visit::Brake);
    let on_log = matches!(visit, Visit::OnLog | Visit::Overhang);
    let drift = match visit {
        Visit::Build | Visit::Nudge => 0.,
        Visit::Crossing | Visit::Brake | Visit::OnLog | Visit::Overhang => 46.,
        Visit::Recover
        | Visit::Stashed
        | Visit::Runoff
        | Visit::Stack
        | Visit::EmptyReturn
        | Visit::Store
        | Visit::Pin
        | Visit::Clear => 20.,
    };
    for (angle, side, speed) in [(0.68, 1., 0.8), (-1.07, -1., 0.8)] {
        let up = Vec2::Y.rotate_radians(angle);
        let out = right(up) * side;
        let velocity = if visit == Visit::Brake {
            Vec2::ZERO
        } else {
            right(up) * speed
        };
        let (mut world, ground) = moving_floor(angle, velocity, 20. + 2. * drift);
        if visit == Visit::Brake {
            let body = world.collider_body(ground).unwrap();
            assert!(world.set_body_kind(body, BodyKind::Fixed, true));
        }
        let shelves = [(8, 3.15), (9, 5.15)].map(|(id, height)| {
            let angle = if visit == Visit::Runoff && id == 8 {
                // The same slope leads away from one pilot and
                // towards the other. A level shelf is the control.
                angle + 0.01
            } else {
                angle
            };
            let id = PhysicsId::new(id);
            let top = ColliderId::new(id, ColliderRole::PRIMARY, 0);
            assert!(world.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicVelocity,
                    position: -out * 2.6 + up * (height - 0.2),
                    angle,
                    linear_velocity: velocity,
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(top, 0.5, 0.2)],
            ));
            top
        });
        let spec = SpacelingSpec::default();
        let (start, rise) = match visit {
            Visit::Pin => (4.39, 0.),
            Visit::OnLog | Visit::Overhang => {
                // Leave the far edge of the log too narrow for a boot.
                let offset = if visit == Visit::Overhang { 0.10 } else { 0. };
                let log = LooseWood {
                    body: BodyId::new(LOG, BodyRole::PRIMARY),
                    half: Vec2::new(0.5, 0.25),
                    rounded: false,
                };
                assert!(log.insert(
                    &mut world,
                    BodySpec {
                        position: out * (4.8 + drift - offset) + up * log.half.y,
                        angle,
                        linear_velocity: velocity,
                        linear_damping: DRAG,
                        angular_damping: DRAG,
                        ..Default::default()
                    }
                ));
                (4.59 - offset, 2. * log.half.y)
            }
            _ => (5.72, 0.),
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            out * (start + drift) + up * (rise + spec.half_height()),
            angle,
            spec,
        )
        .unwrap();
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        advance(&mut world, &mut pilot, 1);
        let stock = out * 4.375 + velocity * DT;
        let survey = |pilot: &SpacelingAssembly, from, level| {
            LoftSite::survey(&world, pilot, from, side, shelves, |_| level)
        };
        assert!(survey(&pilot, stock, Some(1.35)).is_none());
        assert!(pilot.equip_jetpack(1.));
        assert!(survey(&pilot, stock, None).is_none());
        assert!(survey(&pilot, stock + out * 12., Some(1.35)).is_none());
        let site = survey(&pilot, stock, Some(1.35)).expect("room above the flood");
        // The original survey still has to fit the short crossing.
        // On a return visit the loose stock can be farther along the bank.
        let stock = stock + out * drift;
        let mut plank = |foot: JointId, distance: f32, support| {
            let timber = LooseWood {
                body: BodyId::new(foot.entity, BodyRole::PRIMARY),
                half: FLOORBOARD_HALF,
                rounded: false,
            };
            let base = if matches!(visit, Visit::Store | Visit::Clear) && foot == SEAM {
                -out * 2.6 + up * 5.15 + velocity * DT
            } else if visit == Visit::Stack && foot == SEAM {
                stock + out * distance + up * (2. * FLOORBOARD_HALF.x)
            } else if on_log && foot == SEAM {
                stock + out * distance + up * rise
            } else {
                stock + out * distance
            };
            assert!(timber.insert(
                &mut world,
                BodySpec {
                    position: base + up * timber.half.x,
                    angle: angle + std::f32::consts::FRAC_PI_2,
                    linear_velocity: velocity,
                    linear_damping: DRAG,
                    angular_damping: DRAG,
                    can_sleep: false,
                    ccd_enabled: true,
                    ..Default::default()
                }
            ));
            TimberPeg {
                timber,
                foot,
                support,
            }
        };
        let (deck, roof) = if visit == Visit::Pin {
            // The only grip is beyond a low obstruction on the way
            // back to the tree. The deck remains out in the open.
            (0.625, -4.425)
        } else if visit == Visit::Stack {
            // The upper plank overhangs the lower one by eight centimetres.
            (0.545, 0.625)
        } else if crossing || on_log {
            // The roof travelled farther than a loaded pack can go.
            // Leave the deck in reach of the empty flight back.
            (-26.625, 0.625)
        } else {
            (-0.625, 0.625)
        };
        let loft = Loft {
            deck: plank(FOOT, deck, site.deck),
            roof: plank(SEAM, roof, site.roof),
            ground,
            side,
            drift: Vec2::ZERO,
        };
        let mut facing = -side;
        let mut builder = if visit == Visit::Pin {
            let id = PhysicsId::new(10);
            assert!(world.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicVelocity,
                    position: stock + out * (roof + 0.64) + up * 0.22,
                    angle,
                    linear_velocity: velocity,
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(id, ColliderRole::PRIMARY, 0),
                    0.22,
                    0.22
                )],
            ));
            advance(&mut world, &mut pilot, 30);
            let work = loft.inspect(&pilot, &world).unwrap();
            let BoardWork::PullFree(mark) = work else {
                panic!("unexpected pickup {work:?}");
            };
            let stop = loft
                .stock_stop(&pilot, &world, work, mark - out * 0.2)
                .unwrap();
            let feet = pilot.snapshot(&world).unwrap().motion.position - up * spec.half_height();
            assert!(feet.distance_to(stop) < 0.03);
            LoftBuilder::secure_stock()
        } else if visit == Visit::Clear {
            // Start with the roof pegged and a loose log resting on
            // the deck. Keep the same gravity and velocity on both.
            use engine_material::{Beam, Connection, WOOD};
            let roof = loft.roof;
            world
                .insert_connection(
                    roof.foot,
                    crate::world::ConnectionSpec {
                        root_body: world.collider_body(roof.support).unwrap(),
                        body: roof.timber.body,
                        root: world.motion(roof.timber.body).unwrap().position
                            - up * FLOORBOARD_HALF.x,
                        axis: up,
                        connection: Connection::new(
                            WOOD,
                            Beam::new(0.25, 0.125, 2. * FLOORBOARD_HALF.x),
                        )
                        .unwrap(),
                        bends: false,
                    },
                )
                .unwrap();
            let log = LooseWood {
                body: BodyId::new(LOG, BodyRole::PRIMARY),
                half: Vec2::new(0.5, 0.25),
                rounded: false,
            };
            assert!(log.insert(
                &mut world,
                BodySpec {
                    position: stock + out * deck + up * (2. * FLOORBOARD_HALF.x + log.half.y),
                    angle,
                    linear_velocity: velocity,
                    linear_damping: DRAG,
                    angular_damping: DRAG,
                    ..Default::default()
                }
            ));
            advance(&mut world, &mut pilot, 30);
            // The same obstruction pinned to the bank cannot be pushed.
            let bolt = JointId::new(LOG, JointRole::PRIMARY);
            world
                .insert_connection(
                    bolt,
                    crate::world::ConnectionSpec {
                        root_body: world.collider_body(ground).unwrap(),
                        body: log.body,
                        root: world.motion(log.body).unwrap().position - up * log.half.y,
                        axis: up,
                        connection: Connection::new(WOOD, Beam::new(0.25, 0.125, 0.5)).unwrap(),
                        bends: false,
                    },
                )
                .unwrap();
            assert_eq!(loft.inspect(&pilot, &world), Some(BoardWork::Replace));
            assert!(world.remove_connection(bolt));
            let job = loft.inspect(&pilot, &world);
            assert!(
                matches!(job, Some(BoardWork::Uncover(_))),
                "{job:?} side {side}"
            );
            LoftBuilder::resume(loft, &pilot, &world)
        } else if on_log {
            advance(&mut world, &mut pilot, 30);
            let work = loft.inspect(&pilot, &world).unwrap();
            let BoardWork::FromLog {
                support,
                pull: true,
                feet,
            } = work
            else {
                panic!("expected a backwards pull on side {side}")
            };
            assert_eq!(support.entity, LOG);
            let plank = TimberPeg {
                support,
                ..loft.roof
            };
            let centre = plank.balanced_contact(&world, up).unwrap();
            assert_eq!(
                plank.floor_contact(&world, up).is_none(),
                visit == Visit::Overhang
            );
            assert_eq!((centre - feet).dot(out) > 0.50, visit == Visit::Overhang);
            let stop = loft.stock_stop(&pilot, &world, work, feet).unwrap();
            let at = loft.stock_peg().floor_contact(&world, up).unwrap();
            assert!((stop - at).dot(out) > loft.deck.timber.half.y + spec.radius);
            assert!((stop - at).dot(up).abs() < 0.01);
            let barrier = PhysicsId::new(11);
            assert!(world.insert_body(
                BodyId::new(barrier, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicVelocity,
                    position: world.motion(pilot.body()).unwrap().position - out - up * 0.65,
                    angle,
                    linear_velocity: velocity,
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(barrier, ColliderRole::PRIMARY, 0),
                    0.1,
                    0.2
                )],
            ));
            assert_eq!(loft.inspect(&pilot, &world), Some(BoardWork::Replace));
            world.remove_entity(barrier);
            LoftBuilder::resume(loft, &pilot, &world)
        } else if drift > 0. {
            advance(&mut world, &mut pilot, 30);
            if visit == Visit::Stashed {
                // Prepare two stored boards. The rain can leave either
                // peg in place. Hold through completion at both marks.
                let mut tool = Fastening::default();
                for piece in [loft.deck, loft.roof] {
                    let at = world.motion(piece.timber.body).unwrap().position;
                    let seat = at + out * 0.415 + up * (spec.half_height() - FLOORBOARD_HALF.x);
                    assert!(world.set_pose(pilot.body(), seat, angle, true));
                    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
                    advance(&mut world, &mut pilot, 15);
                    for _ in 0..130 {
                        tool.loft(loft, &pilot, &mut world, facing, true, DT);
                        advance(&mut world, &mut pilot, 1);
                    }
                    tool.loft(loft, &pilot, &mut world, facing, false, DT);
                }
                for peg in [loft.deck, loft.roof] {
                    assert!(!peg.anchored(&world));
                    assert!(
                        TimberPeg {
                            support: ground,
                            ..peg
                        }
                        .anchored(&world)
                    );
                }
            }
            if visit == Visit::Crossing {
                // A beam across the approach rules out every landing.
                let block = BodyId::new(LOG, BodyRole::PRIMARY);
                assert!(world.insert_body(
                    block,
                    BodySpec {
                        kind: BodyKind::KinematicVelocity,
                        position: stock - out * 15. + up * 1.5,
                        angle,
                        linear_velocity: velocity,
                        ..Default::default()
                    },
                    &[ColliderSpec::cuboid(
                        ColliderId::new(LOG, ColliderRole::PRIMARY, 0),
                        0.5,
                        0.5
                    )],
                ));
                assert!(loft.inspect(&pilot, &world).is_none());
                world.remove_entity(LOG);
            }
            if visit == Visit::Stack {
                // Neither a sliding roof nor a stack sliding as a unit
                // gives the hand a settled load to reach from the bank.
                let moving = velocity + out * 0.5;
                let roof = loft.roof.timber.body;
                let deck = loft.deck.timber.body;
                assert!(world.set_velocity(roof, moving, 0., true));
                assert_eq!(loft.inspect(&pilot, &world), Some(BoardWork::Replace));
                assert!(world.set_velocity(deck, moving, 0., true));
                assert_eq!(loft.inspect(&pilot, &world), Some(BoardWork::Replace));
                assert!(world.set_velocity(roof, velocity, 0., true));
                assert!(world.set_velocity(deck, velocity, 0., true));
            }
            let (mark, load) = match (visit, loft.inspect(&pilot, &world)) {
                (
                    Visit::Recover
                    | Visit::Stashed
                    | Visit::Runoff
                    | Visit::Stack
                    | Visit::EmptyReturn
                    | Visit::Crossing
                    | Visit::Brake,
                    Some(BoardWork::Fetch(at)),
                ) => (at, loft.roof),
                (Visit::Store, Some(BoardWork::StoreDeck(at))) => (at, loft.deck),
                (_, plan) => panic!("unexpected pickup {plan:?}"),
            };
            let board = world.motion(load.timber.body).unwrap().position;
            assert!((mark - board).dot(out) > FLOORBOARD_HALF.y + spec.radius);
            let height = if visit == Visit::Stack {
                3. * FLOORBOARD_HALF.x
            } else {
                FLOORBOARD_HALF.x
            };
            assert!(((mark - board).dot(up) + height).abs() < 0.02);
            LoftBuilder::resume(loft, &pilot, &world)
        } else {
            LoftBuilder::default()
        };
        let mut work = Fastening::default();
        let mut pushed = false;
        let mut adjusted = false;
        let mut stored = false;
        let mut crossed = false;
        let mut recharged = false;
        let mut cleared = false;
        let mut first_aim = None;
        let mut aimed_downhill = false;
        let handles = |id: ColliderId| {
            [FOOT.entity, SEAM.entity].contains(&id.entity)
                || ((visit == Visit::Clear || on_log) && id.entity == LOG)
        };
        let mut landing = None;
        let mut charge_at_landing = None;
        for i in 0..40 * 60 {
            if visit == Visit::Brake
                && landing.is_none()
                && builder.stage() == LoftStage::BankFlight
                && world.motion(pilot.body()).unwrap().position.dot(out) < 43.
            {
                let panels = replace_bank(&mut world, angle, side);
                builder.land_early(loft, &pilot, &world, panels);
                landing = Some(panels[1]);
            }
            if visit == Visit::EmptyReturn
                && builder.stage() == LoftStage::Descend
                && landing.is_none()
                && (world.motion(loft.deck.timber.body).unwrap().position
                    - world.motion(pilot.body()).unwrap().position)
                    .dot(out)
                    < 10.
            {
                assert!(loft.roof.anchored(&world));
                assert!(pilot.grip(&world).is_none());
                builder.land_early(loft, &pilot, &world, [ground]);
                landing = Some(ground);
            }
            let action = builder.decide(loft, &pilot, &world, facing, DT, handles);
            if matches!(visit, Visit::Recover | Visit::Runoff)
                && builder.stage() == LoftStage::Carry
                && loft.roof.anchored(&world)
                && let Some(goal) = builder.goal()
            {
                // Both ledges travel along the tangent. Measure the
                // adjustment from the first aim in their moving frame.
                let branch = world
                    .motion(world.collider_body(loft.deck.support).unwrap())
                    .unwrap();
                // The lower end is to the left in local gravity.
                let aim = (goal.position - branch.position).dot(right(up));
                let shift = *first_aim.get_or_insert(aim) - aim;
                assert!((-0.001..=0.061).contains(&shift));
                aimed_downhill |= shift > 0.005;
            }
            if visit == Visit::EmptyReturn && builder.stage() == LoftStage::Outside {
                assert!(landing.is_some());
                assert!(!action.toggle);
                break;
            }
            assert_ne!(builder.stage(), LoftStage::Stopped, "tick {i} side {side}");
            if matches!(
                builder.stage(),
                LoftStage::BankFlight | LoftStage::BankRecharge
            ) {
                assert!(crossing || on_log);
                assert!(!action.toggle);
                assert_eq!(pilot.grip(&world).unwrap().collider.entity, SEAM.entity);
                if builder.stage() == LoftStage::BankRecharge {
                    let suit = pilot.snapshot(&world).unwrap();
                    assert_eq!(suit.support.unwrap().collider, landing.unwrap_or(ground));
                    assert!(!action.jump_held);
                    if landing.is_some() {
                        let arrival = *charge_at_landing.get_or_insert(suit.energy);
                        if suit.energy > arrival + 0.05 {
                            break;
                        }
                    }
                    recharged |= suit.energy < 0.5;
                    // Returning control on the bank must not turn a
                    // partly charged stop into an immediate launch.
                    if side < 0. && recharged {
                        builder = LoftBuilder::resume(loft, &pilot, &world);
                        assert_eq!(builder.stage(), LoftStage::Grip);
                    }
                }
            }
            if recharged
                && builder.stage() == LoftStage::Carry
                && !builder.working_on_deck()
                && pilot.snapshot(&world).unwrap().grounded()
                && action.jump_held
            {
                assert!(pilot.energy() >= 0.999);
            }
            if builder.stage() == LoftStage::CrossBank {
                assert!(loft.stock_peg().anchored(&world));
                assert!(!loft.deck.anchored(&world));
                crossed |= !pilot.snapshot(&world).unwrap().grounded();
            }
            if visit == Visit::Nudge
                && builder.working_on_deck()
                && builder.fasten_held()
                && !pushed
            {
                // A lateral impulse during the first press can leave both
                // ends supported but too little overlap to stand inside.
                assert!(world.set_velocity(loft.deck.timber.body, velocity - out * 2.2, 0., true));
                pushed = true;
            }
            if builder.storing_deck() && builder.stage() == LoftStage::Recharge {
                assert!(!loft.roof.anchored(&world));
                assert!(world.joints_on(loft.deck.timber.body).next().is_none());
                assert!(pilot.grip(&world).is_none());
                assert_eq!(loft.inspect(&pilot, &world), Some(BoardWork::Fasten));
                stored = true;
            }
            if builder.stage() == LoftStage::Slide {
                assert!(loft.roof.anchored(&world));
                assert!(!loft.deck.anchored(&world));
                adjusted = true;
            }
            pilot.control_grip(&mut world, &mut facing, action.walk, action.toggle, handles);
            if builder.stage() == LoftStage::PushAside {
                let grip = pilot
                    .grip(&world)
                    .expect("the push needs a hand on the log");
                assert_eq!(grip.collider.entity, LOG);
                assert!(!action.jump_held);
                cleared = true;
            }
            work.loft(loft, &pilot, &mut world, facing, builder.fasten_held(), DT);
            let control = SpacelingControl {
                walk: action.walk,
                jump_held: action.jump_held,
            };
            world.clear_body_forces(pilot.body());
            let gravity = world.gravity();
            pilot.apply_control(&mut world, control, gravity, DT);
            world.step(DT);
        }
        let suit = pilot.snapshot(&world).unwrap();
        if visit == Visit::EmptyReturn {
            assert_eq!(builder.stage(), LoftStage::Outside);
            assert_eq!(suit.support.unwrap().collider, ground);
            assert!(pilot.grip(&world).is_none());
            assert!(suit.energy > 0.5 && suit.knockdowns == 0);
            let deck = world.motion(loft.deck.timber.body).unwrap().position;
            assert!((deck - suit.motion.position).dot(out) > 5.);
            continue;
        }
        if visit == Visit::Brake {
            let arrival = charge_at_landing.expect("land on the replacement floor");
            assert!(arrival > 0.5 && suit.energy > arrival + 0.05, "side {side}");
            assert_eq!(suit.knockdowns, 0);
            continue;
        }
        assert_eq!(builder.stage(), LoftStage::Inside, "side {side}");
        assert_eq!(recharged, crossing || on_log, "side {side}");
        assert_eq!(cleared, visit == Visit::Clear, "side {side}");
        assert_eq!(stored, visit == Visit::Store, "side {side}");
        assert_eq!(crossed, visit == Visit::Pin, "side {side}");
        assert_eq!(adjusted, visit == Visit::Nudge, "side {side}");
        assert_eq!(
            suit.support.unwrap().collider.entity,
            loft.deck.timber.body.entity
        );
        assert_eq!(aimed_downhill, visit == Visit::Runoff, "side {side}");
        assert_eq!(suit.knockdowns, 0);
        assert!(loft.intact(&world));
        if visit == Visit::Crossing {
            fly_back(&mut world, &mut pilot, loft, angle, velocity);
        }
    }
}

// The same completed house, seen from two different parts of the bank.
fn fly_back(
    world: &mut PhysicsWorld,
    pilot: &mut SpacelingAssembly,
    loft: Loft,
    angle: f32,
    velocity: Vec2,
) {
    let up = Vec2::Y.rotate_radians(angle);
    let out = right(up) * loft.side;
    let mut job = LoftBuilder::away();
    for distance in [48., 29.] {
        let floor = world
            .motion(world.collider_body(loft.ground).unwrap())
            .unwrap();
        let on_bank = floor.position + out * distance + up * (0.5 + pilot.spec().half_height());
        assert!(world.set_pose(pilot.body(), on_bank, angle, true));
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        advance(world, pilot, 5 * 60);
        let suit = pilot.snapshot(world).unwrap();
        assert_eq!(suit.support.unwrap().collider, loft.ground);
        assert!(suit.energy >= 0.99);
        if distance > 40. {
            assert!(!job.return_across_bank(loft, pilot, world));
        } else {
            // A high obstruction across the approach, clear of the boots.
            assert!(world.insert_body(
                BodyId::new(LOG, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: suit.motion.position - out * 15. + up * 3.4,
                    angle,
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(LOG, ColliderRole::PRIMARY, 0),
                    0.5,
                    0.5
                )],
            ));
            assert!(!job.return_across_bank(loft, pilot, world));
            // And lower down, where the jump curves into the flight.
            assert!(world.set_pose(
                BodyId::new(LOG, BodyRole::PRIMARY),
                suit.motion.position - out * 1.5 + up,
                angle,
                true,
            ));
            assert!(!job.return_across_bank(loft, pilot, world));
            world.remove_entity(LOG);
        }
        assert_eq!(job.stage(), LoftStage::Outside);
    }
    assert!(job.return_across_bank(loft, pilot, world));
    finish_crossing(world, pilot, loft, &mut job);

    // Head out again. At full speed an obstruction farther out
    // can prevent a turn even with a clear path behind the suit.
    advance(world, pilot, 5 * 60);
    job.evacuate();
    for _ in 0..2 * 60 {
        let action = job.decide(loft, pilot, world, loft.side, DT, |_| false);
        cross_step(world, pilot, action.walk, action.jump_held);
        if job.stage() == LoftStage::Outside {
            break;
        }
    }
    assert_eq!(job.stage(), LoftStage::Outside);
    for _ in 0..54 {
        let speed = pilot
            .snapshot(world)
            .unwrap()
            .motion
            .linear_velocity
            .dot(up);
        cross_step(world, pilot, loft.side, speed < 0.);
    }
    let suit = pilot.snapshot(world).unwrap();
    assert!(!suit.grounded());
    assert!((suit.motion.linear_velocity - velocity).dot(out) > 9.);
    assert!(world.insert_body(
        BodyId::new(LOG, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: suit.motion.position + out * 1.6,
            angle,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(LOG, ColliderRole::PRIMARY, 0),
            0.3,
            0.3
        )],
    ));
    assert!(!job.return_across_bank(loft, pilot, world));
    assert_eq!(job.stage(), LoftStage::Outside);
    world.remove_entity(LOG);
    assert!(pilot.set_energy(0.2));
    assert!(!job.return_across_bank(loft, pilot, world));
    assert_eq!(job.stage(), LoftStage::Outside);
    assert!(pilot.set_energy(suit.energy));
    assert!(job.return_across_bank(loft, pilot, world));
    finish_crossing(world, pilot, loft, &mut job);
}

fn cross_step(world: &mut PhysicsWorld, pilot: &mut SpacelingAssembly, walk: f32, jump_held: bool) {
    world.clear_body_forces(pilot.body());
    let gravity = world.gravity();
    pilot.apply_control(world, SpacelingControl { walk, jump_held }, gravity, DT);
    world.step(DT);
}

fn finish_crossing(
    world: &mut PhysicsWorld,
    pilot: &mut SpacelingAssembly,
    loft: Loft,
    job: &mut LoftBuilder,
) {
    let mut airborne = false;
    for _ in 0..7 * 60 {
        let action = job.decide(loft, pilot, world, -loft.side, DT, |_| false);
        assert!(!action.toggle);
        cross_step(world, pilot, action.walk, action.jump_held);
        let suit = pilot.snapshot(world).unwrap();
        assert_eq!(suit.knockdowns, 0);
        assert!(suit.energy > 0.1);
        if job.stage() == LoftStage::Inside {
            assert!(airborne);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            return;
        }
        airborne |= !suit.grounded();
        if airborne {
            assert_ne!(suit.support.map(|s| s.collider), Some(loft.ground));
        }
    }
    panic!("failed to return from the bank on side {}", loft.side);
}

#[test]
fn bank_fastening_pins_roof_even_when_deck_is_not_anchored_on_bank() {
    let (mut world, ground) = moving_floor(0., Vec2::ZERO, 12.);
    let shelf = |world: &mut PhysicsWorld, id: u64, y: f32| {
        let id = PhysicsId::new(id);
        let top = ColliderId::new(id, ColliderRole::PRIMARY, 0);
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0., y),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(top, 0.5, 0.2)],
        ));
        top
    };
    let deck_shelf = shelf(&mut world, 8, 3.8);
    let roof_shelf = shelf(&mut world, 9, 5.0);
    let board = |world: &mut PhysicsWorld, id: u64, x: f32| {
        let wood = LooseWood {
            body: BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY),
            half: FLOORBOARD_HALF,
            rounded: false,
        };
        let mut shape = ColliderSpec::cuboid(
            ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0),
            FLOORBOARD_HALF.x,
            FLOORBOARD_HALF.y,
        );
        shape.density = engine_material::WOOD.density * 0.5;
        assert!(world.insert_body(
            wood.body,
            BodySpec {
                position: Vec2::new(x, FLOORBOARD_HALF.x + 0.005),
                angle: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            &[shape],
        ));
        wood
    };
    let deck = board(&mut world, 5, 4.0);
    let roof = board(&mut world, 6, 0.0);
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        Vec2::new(-0.36, 0.45),
        0.,
        SpacelingSpec::default(),
    )
    .unwrap();
    let roof_bank = TimberPeg {
        timber: roof,
        support: ground,
        foot: JointId::new(roof.body.entity, JointRole::PRIMARY),
    };
    let loft = Loft {
        deck: TimberPeg {
            timber: deck,
            support: deck_shelf,
            foot: JointId::new(deck.body.entity, JointRole::PRIMARY),
        },
        roof: TimberPeg {
            timber: roof,
            support: roof_shelf,
            foot: JointId::new(roof.body.entity, JointRole::PRIMARY),
        },
        ground,
        side: 1.,
        drift: Vec2::ZERO,
    };
    advance(&mut world, &mut pilot, 30);
    let mut tool = Fastening::default();
    for _ in 0..70 {
        tool.loft(loft, &pilot, &mut world, 1., true, DT);
        advance(&mut world, &mut pilot, 1);
    }
    assert!(roof_bank.anchored(&world));
    assert!(!loft.stock_peg().anchored(&world));
}

#[test]
fn return_across_bank_checks_vertical_descent_corridor() {
    let (mut world, ground) = moving_floor(0., Vec2::ZERO, 20.);
    let shelf = |world: &mut PhysicsWorld, id: u64, y: f32| {
        let id = PhysicsId::new(id);
        let top = ColliderId::new(id, ColliderRole::PRIMARY, 0);
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(-2.6, y - 0.2),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(top, 0.5, 0.2)],
        ));
        top
    };
    let deck_shelf = shelf(&mut world, 8, 3.15);
    let roof_shelf = shelf(&mut world, 9, 5.15);
    let place = |world: &mut PhysicsWorld, id: u64, support: ColliderId, y: f32| {
        let wood = LooseWood {
            body: BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY),
            half: FLOORBOARD_HALF,
            rounded: false,
        };
        let mut shape = ColliderSpec::cuboid(
            ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0),
            FLOORBOARD_HALF.x,
            FLOORBOARD_HALF.y,
        );
        shape.density = engine_material::WOOD.density * 0.5;
        assert!(world.insert_body(
            wood.body,
            BodySpec {
                position: Vec2::new(-2.6, y + FLOORBOARD_HALF.x),
                angle: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            &[shape],
        ));
        TimberPeg {
            timber: wood,
            support,
            foot: JointId::new(wood.body.entity, JointRole::PRIMARY),
        }
    };
    let deck = place(&mut world, 5, deck_shelf, 3.15);
    let roof = place(&mut world, 6, roof_shelf, 5.15);
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        Vec2::new(-2.6 + 0.36, 3.15 + 0.45),
        0.,
        SpacelingSpec::default(),
    )
    .unwrap();
    advance(&mut world, &mut pilot, 20);
    assert!(deck.fasten_floor(&pilot, &mut world, -1.));
    assert!(world.set_pose(pilot.body(), Vec2::new(-2.6 + 0.36, 5.15 + 0.45), 0., true,));
    advance(&mut world, &mut pilot, 20);
    assert!(roof.fasten_floor(&pilot, &mut world, -1.));

    let loft = Loft {
        deck,
        roof,
        ground,
        side: 1.,
        drift: Vec2::ZERO,
    };
    assert!(loft.intact(&world));

    // Position pilot above the deck shelf (rise < 0) moving outward toward the bank.
    assert!(pilot.equip_jetpack(1.));
    let deck_pos = world.motion(loft.deck.timber.body).unwrap().position;
    let start = deck_pos + Vec2::new(4.0, 3.0);
    assert!(world.set_pose(pilot.body(), start, 0., true));
    assert!(pilot.set_energy(1.0));
    assert!(world.set_velocity(pilot.body(), Vec2::new(1.0, 0.), 0., true));
    world.step(DT);
    let mut job = LoftBuilder::away();
    assert!(job.return_across_bank(loft, &pilot, &world));

    // Place a solid obstacle below the pilot's altitude directly in the descent corridor.
    let mut job2 = LoftBuilder::away();
    assert!(world.insert_body(
        BodyId::new(LOG, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: deck_pos + Vec2::new(2.0, 1.0),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(LOG, ColliderRole::PRIMARY, 0),
            0.4,
            0.4,
        )],
    ));
    world.step(DT);
    assert!(!job2.return_across_bank(loft, &pilot, &world));
}
