//! Start with loose timbers and test the finished structure in
//! Clock rain. No counterweight, artificial grip or preset joint.
use super::*;
use engine_rapier::{
    spaceling::{
        joinery::{TimberBeam, TimberEnd, TimberPeg},
        shelter::build::{
            BuildStage, FLOORBOARD_HALF, Fastening, RAISED_BASE_HALF, ShelterBuilder, ShelterSite,
        },
    },
    tree::DRAG,
    world::{JointId, JointRole},
};

mod ledge;

pub(super) const POST: f32 = 0.60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Design {
    Bare,
    Raised,
    Spliced,
    Braced,
}

impl Design {
    fn spliced(self) -> bool {
        matches!(self, Self::Spliced | Self::Braced)
    }
}

pub(super) fn stock(
    world: &mut PhysicsWorld,
    origin: Vec2,
    design: Design,
    wall_offset: f32,
) -> Vec<LooseWood> {
    let raised = design != Design::Bare;
    let block = Vec2::new(HALF, HALF);
    let base = if raised { RAISED_BASE_HALF } else { block };
    let branch = if raised { -2.75 } else { -2.15 };
    let mut wood = vec![
        (BASE, 0., base, FRAC_PI_2),
        (WALL, wall_offset, block, FRAC_PI_2),
        (PLANK, branch, Vec2::new(0.8, 0.125), 0.),
    ];
    if raised {
        wood.push((DECK, -1.12, FLOORBOARD_HALF, FRAC_PI_2));
    }
    if design.spliced() {
        wood[2] = (PLANK, branch, FLOORBOARD_HALF, FRAC_PI_2);
        wood.push((PhysicsId::new(9), branch + 0.62, FLOORBOARD_HALF, FRAC_PI_2));
        wood.push((
            PhysicsId::new(10),
            branch - 0.62,
            FLOORBOARD_HALF,
            FRAC_PI_2,
        ));
    }
    wood.into_iter()
        .map(|(id, offset, half, angle)| {
            let piece = LooseWood {
                body: BodyId::new(id, BodyRole::PRIMARY),
                half,
                rounded: false,
            };
            assert!(piece.insert(
                world,
                BodySpec {
                    position: origin
                        + Vec2::new(POST + offset, if angle == 0. { half.y } else { half.x }),
                    angle,
                    can_sleep: false,
                    ccd_enabled: true,
                    linear_damping: DRAG,
                    angular_damping: DRAG,
                    ..Default::default()
                }
            ));
            piece
        })
        .collect()
}

fn drive(
    bank: &mut Bank,
    site: ShelterSite,
    job: &mut ShelterBuilder,
    fastening: &mut Fastening,
) -> SpacelingControl {
    let action = job.decide(site, &bank.pilot, &bank.world, bank.facing, DT as f32);
    bank.pilot.control_grip(
        &mut bank.world,
        &mut bank.facing,
        action.walk,
        action.toggle,
        |id| id.entity != FLOOR,
    );
    fastening.apply(
        site,
        &bank.pilot,
        &mut bank.world,
        bank.facing,
        job.fasten_held() && action.walk == 0. && !action.jump_held && !action.toggle,
        DT as f32,
    );
    let control = SpacelingControl {
        walk: action.walk,
        jump_held: action.jump_held,
    };
    bank.pilot.apply_swim_forces(&mut bank.world, control);
    bank.tick(control.walk, control.jump_held);
    control
}

fn build(seed: u64, amount: ClockRainAmount) -> (Bank, ShelterSite, ShelterBuilder) {
    assemble(seed, amount, Design::Bare)
}

fn assemble(
    seed: u64,
    amount: ClockRainAmount,
    design: Design,
) -> (Bank, ShelterSite, ShelterBuilder) {
    assemble_at(seed, amount, design, 0.)
}

fn assemble_at(
    seed: u64,
    amount: ClockRainAmount,
    design: Design,
    shift: f32,
) -> (Bank, ShelterSite, ShelterBuilder) {
    assemble_from(seed, amount, design, shift, 1.70)
}

fn assemble_from(
    seed: u64,
    amount: ClockRainAmount,
    design: Design,
    shift: f32,
    wall_offset: f32,
) -> (Bank, ShelterSite, ShelterBuilder) {
    let yard = Setup::Yard {
        design,
        wall_offset,
    };
    let mut bank = Bank::with_rain(yard, 0., seed, amount, shift);
    let peg = |timber: LooseWood| TimberPeg {
        timber,
        support: ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0),
        foot: JointId::new(timber.body.entity, JointRole::PRIMARY),
    };
    let site = ShelterSite {
        floor: bank.stock.get(3).copied().map(peg),
        base: peg(bank.stock[0]),
        block: bank.stock[1],
        roof: TimberBeam {
            middle: bank.stock[2],
            ends: design.spliced().then(|| {
                [4, 5].map(|i| TimberEnd {
                    plank: bank.stock[i],
                    seam: JointId::new(bank.stock[i].body.entity, JointRole::PRIMARY),
                })
            }),
        },
        wall_joint: JointId::new(WALL, JointRole::PRIMARY),
        roof_joint: JointId::new(PLANK, JointRole::PRIMARY),
        inside_foot: (design == Design::Braced).then(|| JointId::new(BASE, JointRole::new(1))),
    };
    assert!(bank.pilot.equip_jetpack(1.));
    let mut job = ShelterBuilder::default();
    let mut fastening = Fastening::default();
    let seconds = if design.spliced() { 42 } else { 35 };
    for _ in 0..seconds * 60 {
        drive(&mut bank, site, &mut job, &mut fastening);
        if job.stage() == BuildStage::Inside {
            break;
        }
        assert_ne!(job.stage(), BuildStage::Stopped);
    }
    assert_eq!(job.stage(), BuildStage::Inside);
    assert!(site.intact(&bank.world));
    assert_eq!(site.reinforced(&bank.world), design == Design::Braced);
    assert!(bank.pilot.grip(&bank.world).is_none());
    assert_eq!(bank.pilot.snapshot(&bank.world).unwrap().knockdowns, 0);
    (bank, site, job)
}

#[test]
fn the_hand_built_roof_intercepts_the_same_spray_as_the_balanced_one() {
    for design in [Design::Bare, Design::Raised, Design::Spliced] {
        let (mut bank, site, _) = assemble(42, ClockRainAmount::Light, design);
        bank.sync();
        assert_eq!(bank.rain.ledge_wood.roofs.len(), site.roof.pieces().count());
        assert_eq!(bank.shower(), 0);
        assert!(site.intact(&bank.world));
        assert!(bank.world.remove_connection(site.wall_joint));
        bank.sync();
        assert!(bank.rain.ledge_wood.roofs.is_empty());
    }
}

#[test]
fn the_raised_shelter_keeps_the_boot_drier_in_each_matched_shower() {
    for seed in [1, 4, 23] {
        let [bare, raised, spliced] =
            [Design::Bare, Design::Raised, Design::Spliced].map(|design| {
                let (mut bank, site, mut job) = assemble(seed, ClockRainAmount::Light, design);
                let mut work = Fastening::default();
                let mut wet = 0;
                for _ in 0..crate::rain::RAINING_TICKS {
                    bank.rain_forces();
                    drive(&mut bank, site, &mut job, &mut work);
                    assert_eq!(job.stage(), BuildStage::Inside);
                    assert!(site.intact(&bank.world));
                    let suit = bank.pilot.snapshot(&bank.world).unwrap();
                    assert_eq!(suit.support.unwrap().collider.entity, bank.footing);
                    assert!(!bank.drop_touches_suit() && !pressed(&bank));
                    wet += u64::from(bank.wet_boot());
                }
                wet
            });
        assert!(
            raised > 0 && raised < bare && spliced < bare,
            "storm {seed}, {raised} raised, {spliced} spliced, {bare} bare"
        );
    }
}

#[test]
fn the_floor_helps_even_with_the_same_wall_and_roof() {
    // The raised shelter also has a taller post and a longer eave.
    // Finish the same build twice. Remove just the floor in one run.
    let [without, with] = [false, true].map(|keep| {
        let (mut bank, mut site, _) = assemble(42, ClockRainAmount::Light, Design::Raised);
        if !keep {
            let board = site.floor.take().unwrap();
            assert!(bank.world.remove_connection(board.foot));
            assert!(bank.world.remove_entity(board.timber.body.entity));
            bank.stock.retain(|p| p.body != board.timber.body);
        }
        // Allow the suit to settle. Give neither pilot any controls.
        for _ in 0..60 {
            bank.tick(0., false);
        }
        let mut wet = 0;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            bank.tick(0., false);
            let suit = bank.pilot.snapshot(&bank.world).unwrap();
            assert_eq!(
                suit.support.unwrap().collider.entity,
                if keep { DECK } else { FLOOR }
            );
            assert!(site.intact(&bank.world));
            assert!(!bank.drop_touches_suit() && !pressed(&bank));
            wet += u64::from(bank.wet_boot());
        }
        wet
    });
    assert!(with < without, "{with} with the floor, {without} without");
}

#[test]
fn in_light_rain_the_fastened_wall_stays_up_when_loose_wood_washes_away() {
    for pinned in [true, false] {
        let (mut bank, site, mut job) = build(4, ClockRainAmount::Light);
        let mut work = Fastening::default();
        if !pinned {
            for id in [site.roof_joint, site.wall_joint, site.base.foot] {
                assert!(bank.world.remove_connection(id));
            }
        }
        let mut exposed = false;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            if pinned {
                drive(&mut bank, site, &mut job, &mut work);
                assert_eq!(job.stage(), BuildStage::Inside);
                assert!(site.intact(&bank.world));
                assert!(!bank.drop_touches_suit());
            } else {
                bank.tick(0., false);
            }
            let (min, max) = bank.world.body_solid_bounds(site.roof.middle.body).unwrap();
            let x = bank.world.motion(bank.pilot.body()).unwrap().position.x;
            let shoulder = bank.pilot.spec().radius;
            exposed |= min.x > x - shoulder || max.x < x + shoulder || min.y < bank.origin.y + 0.90;
        }
        assert_eq!(exposed, !pinned);
    }
}

fn pressed(bank: &Bank) -> bool {
    bank.world
        .surface_contacts(bank.pilot.collider())
        .any(|c| c.collider.entity != FLOOR && c.normal.y < -0.8)
}

#[test]
fn a_moving_roof_sends_the_pilot_out_before_the_joint_breaks() {
    for active in [false, true] {
        let (mut bank, site, mut job) = build(23, ClockRainAmount::Medium);
        let mut work = Fastening::default();
        let mut caught = false;
        let mut clear = false;
        let mut moved_again = false;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            let previous = job.stage();
            if active {
                drive(&mut bank, site, &mut job, &mut work);
            } else {
                bank.tick(0., false);
            }
            if job.stage() == BuildStage::Evacuate {
                clear |= site.intact(&bank.world) && bank.feet().x < -0.5;
                moved_again |= previous == BuildStage::Outside;
            }
            caught |= pressed(&bank);
        }
        assert!(!site.intact(&bank.world));
        assert_eq!(caught, !active);
        if active {
            assert!(clear && moved_again);
            assert_eq!(job.stage(), BuildStage::Outside);
            assert!(bank.feet().x < -2.);
            assert_eq!(bank.pilot.snapshot(&bank.world).unwrap().knockdowns, 0);
        }
    }
}

#[test]
fn the_pilot_leaves_during_a_slow_rise_before_the_roof_swings_back() {
    for active in [false, true] {
        let (mut bank, site, mut job) = assemble(11, ClockRainAmount::Medium, Design::Raised);
        let mut work = Fastening::default();
        let eave = |bank: &Bank| {
            let beam = bank.world.motion(site.roof.middle.body).unwrap();
            beam.position.y - site.roof.middle.half.x * libm::sinf(beam.angle)
        };
        let initial = eave(&bank);
        let mut caught = false;
        let mut early = false;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            if active {
                let inside = job.stage() == BuildStage::Inside;
                let roof = bank.world.motion(site.roof.middle.body).unwrap();
                let rising = eave(&bank) > initial + 0.08 && roof.angular_velocity.abs() < 0.4;
                drive(&mut bank, site, &mut job, &mut work);
                if inside && job.stage() == BuildStage::Evacuate {
                    early = rising && site.intact(&bank.world);
                }
            } else {
                bank.tick(0., false);
            }
            caught |= pressed(&bank);
        }
        assert_eq!(caught, !active);
        if active {
            assert!(early);
            assert_eq!(job.stage(), BuildStage::Outside);
            assert_eq!(bank.pilot.snapshot(&bank.world).unwrap().knockdowns, 0);
        }
    }
}

#[test]
fn a_sudden_break_in_a_downpour_still_leaves_a_way_out() {
    for (design, storm) in [
        (Design::Bare, ClockRainAmount::Heavy),
        (Design::Raised, ClockRainAmount::Medium),
        (Design::Raised, ClockRainAmount::Heavy),
    ] {
        let (mut bank, site, mut job) = assemble(1, storm, design);
        let mut work = Fastening::default();
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            drive(&mut bank, site, &mut job, &mut work);
            assert!(!pressed(&bank));
        }
        assert!(!site.intact(&bank.world));
        assert_eq!(job.stage(), BuildStage::Outside);
        assert!(bank.feet().x < -2.);
        assert_eq!(bank.pilot.snapshot(&bank.world).unwrap().knockdowns, 0);
    }
}
