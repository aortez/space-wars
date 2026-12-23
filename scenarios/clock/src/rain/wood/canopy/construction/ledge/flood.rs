//! Let the same pools lift both the timber and the suit. The builder
//! receives the suit's usual water sample, never the rain schedule.
use super::*;
use crate::events::FIXED_HZ;
use engine_rapier::spaceling::swimming::{AIR_SECONDS, SwimSample, visor_position};

fn immerse(bank: &mut Bank) -> SwimSample {
    bank.rain_forces();
    let suit = &mut bank.pilot;
    let water = &bank.rain.water;
    bank.world.clear_body_forces(suit.body());
    let motion = bank.world.motion(suit.body()).unwrap();
    let lift = BuoyantBody::apply_spaceling_forces(
        &mut bank.world,
        suit,
        water.pools(),
        BuoyancyConfig::default(),
        DT,
    );
    let sample = SwimSample {
        up: Vec2::Y,
        submerged_fraction: lift.map_or(0., |r| r.submerged_fraction as f32),
        visor_submerged: water.sample(visor_position(suit.spec(), motion)).is_some(),
        water_velocity: water
            .sample(motion.position)
            .map_or(Vec2::ZERO, |w| w.velocity),
    };
    suit.update_water_immersion(Some(sample), DT as f32);
    sample
}

fn downpour(bank: &mut Bank, site: ShelterSite, job: &mut ShelterBuilder) {
    let mut work = Fastening::default();
    let mut breath = 0u32;
    let mut paddled = false;
    let mut kicked = false;
    let mut returned = false;
    let mut dry = 0;
    for _ in 0..crate::rain::rain_ticks(bank.rain.layout) {
        let sample = immerse(bank);
        let suit = bank.pilot.snapshot(&bank.world).unwrap();
        let (eave, _) = bank
            .world
            .body_solid_bounds(site.roof.handle().body)
            .unwrap();
        let (_, helmet) = bank.world.body_solid_bounds(bank.pilot.body()).unwrap();
        if sample.visor_submerged {
            breath += 1;
            assert!(breath < AIR_SECONDS as u32 * FIXED_HZ);
        } else {
            breath = breath.saturating_sub(4);
        }
        let input = drive(bank, site, job, &mut work);
        if input.jump_held {
            assert!(suit.swimming && !suit.grounded() && sample.visor_submerged);
            if !kicked {
                assert!(paddled && helmet.x < eave.x);
                kicked = true;
            }
        }
        if suit.swimming && helmet.x >= eave.x && site.intact(&bank.world) {
            assert!(!input.jump_held);
            paddled |= input.walk < 0.;
        }
        if job.stage() == BuildStage::Return {
            assert!(site.intact(&bank.world) && kicked);
            returned = true;
        }
        assert!(!pressed(bank));
        assert!(!bank.pilot.jetpack().unwrap().active);
        assert_eq!(suit.knockdowns, 0);
        dry = if suit.grounded() && !bank.wet_boot() {
            dry + 1
        } else {
            0
        };
    }
    assert!(paddled && kicked && dry >= FIXED_HZ);
    assert_eq!(returned, site.intact(&bank.world));
}

fn next_shower(bank: &mut Bank, site: ShelterSite, job: &mut ShelterBuilder) -> u64 {
    // Only replace the weather. Keep the pilot, joints, wood, door
    // memory and physics world that came through the downpour.
    bank.rain = Bank::weather(31, ClockRainAmount::Light);
    let mut work = Fastening::default();
    let mut wet = 0;
    for _ in 0..crate::rain::RAINING_TICKS {
        immerse(bank);
        drive(bank, site, job, &mut work);
        if site.inside_foot.is_some() {
            assert_eq!(job.stage(), BuildStage::Inside);
            assert!(!bank.drop_touches_suit());
        }
        wet += u64::from(bank.wet_boot());
    }
    wet
}

#[test]
fn paddle_out_before_kicking_and_only_return_to_a_sound_shelter() {
    compare_flood(1.70, 0.30);
}

#[test]
fn a_shorter_reach_between_pins_still_holds_the_wall_through_a_flood() {
    // Pick up the loose block 11 cm nearer the base. The post settles
    // at a different angle and the wide hole no longer sits flush.
    compare_flood(1.59, 0.2375);
}

fn compare_flood(wall_offset: f32, spacing: f32) {
    let mut age = 0;
    let mut wet_inside = 0;
    for design in [Design::Braced, Design::Spliced] {
        let (mut bank, site, mut job) =
            assemble_from(31, ClockRainAmount::Heavy, design, 0.40, wall_offset);
        // Give the unbraced control the time spent fitting the extra pin.
        if design == Design::Braced {
            let [a, b] = [site.base.foot, site.inside_foot.unwrap()]
                .map(|pin| bank.world.connection_pose(pin).unwrap().0);
            assert!((a.distance_to(b) - spacing).abs() < 0.005);
            age = bank.ticks;
        }
        let mut work = Fastening::default();
        while bank.ticks < age {
            drive(&mut bank, site, &mut job, &mut work);
        }
        assert_eq!(bank.ticks, age);
        withdraw_floor(&mut bank, site, &mut job);
        downpour(&mut bank, site, &mut job);

        let boots = bank.pilot.snapshot(&bank.world).unwrap().support.unwrap();
        if design == Design::Braced {
            assert!(site.intact(&bank.world) && site.reinforced(&bank.world));
            assert_eq!(job.stage(), BuildStage::Inside);
            assert_eq!(boots.collider.entity, DECK);
            wet_inside = next_shower(&mut bank, site, &mut job);
        } else {
            assert!(!site.intact(&bank.world));
            assert_eq!(job.stage(), BuildStage::Outside);
            assert_eq!(boots.collider, site.base.support);
            let wet_outside = next_shower(&mut bank, site, &mut job);
            assert!(
                wet_inside * 2 < wet_outside,
                "{wet_inside} vs {wet_outside}"
            );
        }
    }
}
