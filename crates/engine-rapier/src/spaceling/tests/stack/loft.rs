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
    carry_from_bank(0., false);
}

#[test]
fn resume_with_both_boards_washed_down_a_moving_bank() {
    carry_from_bank(20., false);
}

#[test]
fn check_for_room_under_the_roof_before_pegging_a_slipped_deck() {
    carry_from_bank(0., true);
}

fn carry_from_bank(drift: f32, disturb: bool) {
    for (angle, side, speed) in [(0.68, 1., 0.8), (-1.07, -1., 0.8)] {
        let up = Vec2::Y.rotate_radians(angle);
        let out = right(up) * side;
        let velocity = right(up) * speed;
        let (mut world, ground) = moving_floor(angle, velocity, 20. + 2. * drift);
        let shelves = [(8, 3.15), (9, 5.15)].map(|(id, height)| {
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
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            out * (5.72 + drift) + up * spec.half_height(),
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
            assert!(timber.insert(
                &mut world,
                BodySpec {
                    position: stock + out * distance + up * timber.half.x,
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
        let loft = Loft {
            deck: plank(FOOT, -0.625, site.deck),
            roof: plank(SEAM, 0.625, site.roof),
            ground,
            side,
            drift: Vec2::ZERO,
        };
        let mut facing = -side;
        let mut builder = if drift > 0. {
            advance(&mut world, &mut pilot, 30);
            let Some(BoardWork::Fetch(mark)) = loft.inspect(&pilot, &world) else {
                panic!("missing pickup");
            };
            let roof = world.motion(loft.roof.timber.body).unwrap().position;
            assert!((mark - roof).dot(out) > FLOORBOARD_HALF.y + spec.radius);
            assert!((mark - roof).dot(up).abs() < 0.05);
            LoftBuilder::resume(loft, &pilot, &world)
        } else {
            LoftBuilder::default()
        };
        let mut work = Fastening::default();
        let mut pushed = false;
        let mut adjusted = false;
        for i in 0..40 * 60 {
            let action = builder.decide(loft, &pilot, &world, facing, DT);
            assert_ne!(builder.stage(), LoftStage::Stopped, "tick {i} side {side}");
            if disturb && builder.working_on_deck() && builder.fasten_held() && !pushed {
                // A lateral impulse during the first press can leave both
                // ends supported but too little overlap to stand inside.
                assert!(world.set_velocity(loft.deck.timber.body, velocity - out * 2.2, 0., true));
                pushed = true;
            }
            if builder.stage() == LoftStage::Slide {
                assert!(loft.roof.anchored(&world));
                assert!(!loft.deck.anchored(&world));
                adjusted = true;
            }
            pilot.control_grip(&mut world, &mut facing, action.walk, action.toggle, |id| {
                [FOOT.entity, SEAM.entity].contains(&id.entity)
            });
            let peg = if builder.working_on_deck() {
                loft.deck
            } else {
                loft.roof
            };
            work.plank(peg, &pilot, &mut world, facing, builder.fasten_held(), DT);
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
        assert_eq!(builder.stage(), LoftStage::Inside, "side {side}");
        assert_eq!(adjusted, disturb, "side {side}");
        assert_eq!(
            suit.support.unwrap().collider.entity,
            loft.deck.timber.body.entity
        );
        assert_eq!(suit.knockdowns, 0);
        assert!(loft.intact(&world));
    }
}
