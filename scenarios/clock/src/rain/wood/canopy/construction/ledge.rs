//! The yard gives the pilot room to deliver the timber. Before rain,
//! withdraw the extra floor on both sides. Only the basin's own width
//! remains. The pilot and every connection stay where the build left them.
use super::*;

mod flood;

fn ledge(
    seed: u64,
    amount: ClockRainAmount,
    design: Design,
    shift: f32,
) -> (Bank, ShelterSite, ShelterBuilder) {
    let (mut bank, site, mut job) = assemble_at(seed, amount, design, shift);
    withdraw_floor(&mut bank, site, &mut job);
    (bank, site, job)
}

fn withdraw_floor(bank: &mut Bank, site: ShelterSite, job: &mut ShelterBuilder) {
    let bed = Bank::basin(&bank.rain);
    let half = (bed.column_width * bed.bed.len() as f64 * 0.5) as f32;
    let center = bed.left as f32 + half - bank.origin.x;
    assert!(bank.world.set_cuboid(
        site.base.support,
        Vec2::new(half, 0.1),
        Vec2::new(center, 0.),
    ));
    let mut work = Fastening::default();
    for _ in 0..60 {
        drive(bank, site, job, &mut work);
    }
    assert_eq!(job.stage(), BuildStage::Inside);
    assert!(site.intact(&bank.world));
}

#[test]
fn moving_the_post_toward_the_back_leaves_less_runoff_at_the_boot() {
    for design in [Design::Raised, Design::Spliced] {
        let [middle, back] = [0., 0.40].map(|shift| {
            let (mut bank, site, mut job) = ledge(4, ClockRainAmount::Light, design, shift);
            let mut work = Fastening::default();
            let mut wet = 0;
            for _ in 0..crate::rain::RAINING_TICKS {
                bank.rain_forces();
                drive(&mut bank, site, &mut job, &mut work);
                assert_eq!(job.stage(), BuildStage::Inside);
                assert!(!bank.drop_touches_suit());
                wet += u64::from(bank.wet_boot());
            }
            wet
        });
        assert!(
            back < middle,
            "{design:?}, {middle} wet ticks in the middle, {back} at the back"
        );
    }
}

#[test]
fn leave_the_swinging_roof_and_brake_on_the_same_digit() {
    for (seed, amount) in [(7, ClockRainAmount::Medium), (19, ClockRainAmount::Heavy)] {
        let (mut bank, site, mut job) = ledge(seed, amount, Design::Raised, 0.40);
        let mut work = Fastening::default();
        let left = Bank::basin(&bank.rain).left as f32;
        let mut early = false;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            drive(&mut bank, site, &mut job, &mut work);
            let suit = bank.pilot.snapshot(&bank.world).unwrap();
            let spec = bank.pilot.spec();
            let outer = suit.motion.position.x
                - spec.half_segment * libm::sinf(suit.motion.angle).abs()
                - spec.radius;
            assert!(outer > left);
            assert_eq!(suit.knockdowns, 0);
            assert!(!pressed(&bank));
            early |= job.stage() == BuildStage::Outside && site.intact(&bank.world);
        }
        assert!(early && !site.intact(&bank.world));
        assert_eq!(job.stage(), BuildStage::Outside);
        let suit = bank.pilot.snapshot(&bank.world).unwrap();
        assert_eq!(suit.support.unwrap().collider, site.base.support);
        assert!(suit.relative_speed.abs() < 0.1);
    }
}

#[test]
fn leaving_the_spliced_roof_avoids_the_timber_that_hits_a_stationary_pilot() {
    for leave in [false, true] {
        let (mut bank, site, mut job) = ledge(31, ClockRainAmount::Heavy, Design::Spliced, 0.40);
        let mut work = Fastening::default();
        let mut clear = false;
        let mut caught = false;
        for _ in 0..crate::rain::RAINING_TICKS {
            bank.rain_forces();
            if leave {
                drive(&mut bank, site, &mut job, &mut work);
                clear |= job.stage() == BuildStage::Outside && site.intact(&bank.world);
            } else {
                bank.tick(0., false);
            }
            caught |= pressed(&bank);
        }
        assert!(!site.intact(&bank.world));
        assert_eq!(caught, !leave);
        if leave {
            assert!(clear);
            let suit = bank.pilot.snapshot(&bank.world).unwrap();
            assert_eq!(suit.support.unwrap().collider, site.base.support);
            assert_eq!(suit.knockdowns, 0);
        }
    }
}

#[test]
fn bracing_the_post_from_inside_leaves_a_shelter_after_the_flood() {
    for rain in [ClockRainAmount::Medium, ClockRainAmount::Heavy] {
        for design in [Design::Spliced, Design::Braced] {
            let (mut bank, site, mut job) = ledge(31, rain, design, 0.40);
            let mut work = Fastening::default();
            let mut left = false;
            for _ in 0..crate::rain::RAINING_TICKS {
                bank.rain_forces();
                drive(&mut bank, site, &mut job, &mut work);
                left |= job.stage() == BuildStage::Outside;
                assert!(!pressed(&bank));
                if design == Design::Braced {
                    assert!(site.intact(&bank.world));
                    assert!(site.reinforced(&bank.world));
                }
            }
            assert!(left);
            assert_eq!(site.base.anchored(&bank.world), design == Design::Braced);
            assert_eq!(bank.pilot.snapshot(&bank.world).unwrap().knockdowns, 0);
        }
    }
}

#[test]
fn no_exit_over_the_spill_edge_when_the_door_has_no_landing() {
    let (mut bank, site, mut job) = ledge(1, ClockRainAmount::Light, Design::Raised, -1.15);
    assert!(bank.world.remove_connection(site.roof_joint));
    let action = job.decide(site, &bank.pilot, &bank.world, bank.facing, DT as f32);
    assert_eq!(job.stage(), BuildStage::Stopped);
    assert!(job.goal().is_none());
    assert_eq!(action, Default::default());
}
