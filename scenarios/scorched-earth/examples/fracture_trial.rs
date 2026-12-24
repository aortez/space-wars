//! Release the same bridge on two bearings, an anvil or P2.
//! Event ticks start at one after settling. Zero means the event did not occur.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState, Span,
    Stone, SupportLayout, driving_lab,
};
use std::time::Duration;

fn run(span: Span, start: u64) {
    let mut s = ScorchedState::terrain_trial(Landscape::Fracture(span), 7);
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut out = 0;
    let mut hit_x = 0.;
    let mut sag = 0_f32;
    for tick in 1..=360 {
        if start != 0 && tick == 21 {
            s.command(Command::Select);
        }
        let action = ScorchedAction::Controls(Controls {
            drive: if start != 0 && (start..start + 148).contains(&tick) {
                1.
            } else {
                0.
            },
            fire: tick <= 20,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let r = s.fracture_report().unwrap();
        assert!(!r.refused && !s.response_report().unwrap().refused);
        if r.contact == s.tick {
            hit_x = driving_lab::snapshot(&s, 1, 1.).position[0];
        }
        if r.breaks == 0 && !r.joints.is_empty() {
            let j = &r.joints;
            sag = sag.max((j[0].y + j[6].y) * 0.5 - j[3].y);
        }
        if out == 0 && s.tank_summary(1).0 <= 0. {
            out = tick;
        }
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let r = s.fracture_report().unwrap();
    let p = s.press_report().unwrap();
    let target = driving_lab::snapshot(&s, 1, 1.);
    print!("{:?} {:?} {} {total}", span.layout, span.stone, start);
    for t in [
        r.release,
        r.contact,
        r.first_wear,
        r.first_break,
        r.last_break,
    ] {
        print!(" {}", t.saturating_sub(90));
    }
    print!(
        " {} {} {out}",
        r.breaks,
        s.dust_report().unwrap().landing_cells
    );
    for n in [
        s.lasers().unwrap()[0].detached_tonnes,
        r.peak_load,
        r.max_turn.to_degrees(),
        r.work_kj,
        target.health,
        target.position[0],
        target.position[1],
        p.integrity,
        p.armor,
        p.impact_kj,
        p.steady_kj,
        hit_x,
        sag,
    ] {
        print!(" {n:.6}");
    }
    for j in &r.joints {
        print!(" {}", j.broke.saturating_sub(90));
    }
    println!();
}

fn main() {
    println!(
        "layout stone throttle_tick cells cut contact wear first last breaks chips out mass ratio bend_deg work_kJ hp x y frame armor hit_kJ steady_kJ contact_x sag_m j1 j2 j3 j4 j5 j6 j7"
    );
    for layout in [
        SupportLayout::Long,
        SupportLayout::Short,
        SupportLayout::Anvil,
        SupportLayout::Drop,
    ] {
        for stone in [Stone::Sandstone, Stone::Clay, Stone::Bedrock] {
            let span = Span { stone, layout };
            run(span, 0);
            if layout == SupportLayout::Drop {
                for start in [22, 28, 31] {
                    run(span, start);
                }
            }
        }
    }
}
