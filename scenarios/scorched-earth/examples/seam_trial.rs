//! One physical round against the same shelf on four different foundations.
//! Event ticks start at one after settling. A zero event tick means absent.
//! The three material comparisons last 20 s. Parked vs driving lasts 40 s.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Formation, Landscape, ScorchedAction, ScorchedScenario,
    ScorchedState, driving_lab,
};
use std::time::Duration;

fn run(formation: Formation, speed: i32, drive: bool, duration: u32) {
    let mut s = ScorchedState::terrain_trial(Landscape::Seam(formation), 7);
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    let delta = speed - s.tank_summary(0).2.round() as i32;
    for _ in 0..delta.abs() {
        s.command(if delta > 0 {
            Command::PowerUp
        } else {
            Command::PowerDown
        });
    }
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut events = [0; 6];
    let mut peak = 0f32;
    let mut point = [0.; 2];
    for tick in 1..=duration {
        if drive && tick == 71 {
            s.command(Command::Select);
        }
        let action = ScorchedAction::Controls(Controls {
            drive: if drive && (72..=221).contains(&tick) {
                -1.
            } else {
                0.
            },
            fire: tick == 1,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let load = s.support_report().unwrap();
        let rock = s.seam_report().unwrap();
        let impact = s.response_report().unwrap();
        let water = s.reservoir_report().unwrap();
        assert!(!load.refused && !rock.refused && !impact.refused && water.rejected == 0);
        assert!(impact.kinetic + impact.fracture <= impact.work + 0.001);
        if let Some(hit) = s.impact_events().first() {
            point = [hit.point.x, hit.point.y]
        }
        peak = peak.max(water.mass_t);
        let fallen = load.detached_tonnes + rock.detached_tonnes + impact.detached_tonnes;
        for (at, event) in events.iter_mut().zip([
            s.impacts > 0,
            rock.wet_faces > 0,
            rock.wet_damage > 0,
            load.shed > 0,
            fallen > 5.,
            driving_lab::snapshot(&s, 1, 1.).position[1] < 0.,
        ]) {
            if event && *at == 0 {
                *at = tick;
            }
        }
        if tick % 20 == 0 {
            let f = s.flood_report().unwrap();
            assert!((f.pooled + f.stored - 48.).abs() < 1e-7);
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    assert_eq!((s.shots, s.impacts), (1, 1));
    let [hit, wet, wear, shed, drop, fall] = events;
    let [x, y] = point;
    let load = s.support_report().unwrap();
    let rock = s.seam_report().unwrap();
    let impact = s.response_report().unwrap();
    let water = s.flood_report().unwrap();
    let dust = s.dust_report().unwrap();
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let mode = if drive { 4 } else { formation as u8 };
    println!(
        "{mode} {speed} {duration} {hit} {wet} {wear} {shed} {drop} {fall} {x:.5} {y:.5} {} {} {:.5} {:.5} {:.5} {} {} {} {} {:.2} {:.2} {:.2} {} {} {} {:.5} {:.5} {:.5} {:.2} {:.2} {total}",
        impact.released,
        impact.cracked,
        impact.work,
        impact.fracture,
        impact.kinetic,
        rock.wet_damage,
        rock.washed,
        load.damage,
        load.shed,
        load.detached_tonnes,
        rock.detached_tonnes,
        peak,
        dust.packets,
        dust.packed_cells,
        dust.kept_coarse,
        tank.health,
        tank.position[0],
        tank.position[1],
        water.pooled,
        water.stored
    );
}

fn main() {
    println!(
        "Mode Speed Ticks Hit Wet Wear Shed Drop Fall X Y Released Cracked Work Fracture Kinetic Softened Washed Damage Crumbled Load_t Erosion_t Peak_t Fines Packed Coarse HP TankX TankY Pool Stock Initial"
    );
    for speed in [22, 20, 26] {
        for formation in [
            Formation::Clay,
            Formation::Dry,
            Formation::Sandstone,
            Formation::Bedrock,
        ] {
            run(formation, speed, false, 1200);
        }
        run(Formation::Clay, speed, false, 2400);
        run(Formation::Clay, speed, true, 2400);
    }
}
