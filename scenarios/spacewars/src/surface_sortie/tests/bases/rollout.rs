//! Paired workstation probe for the complete normal-match feature. No
//! timing threshold in CI. Both games get the same two human inputs.
use super::*;
use std::{hint::black_box, time::Instant};

const DT: Duration = Duration::from_nanos(16_666_667);

fn pictures(s: &SurfaceSortieState) {
    for seat in 0..2 {
        black_box(SurfaceSortieScenario::player_frame_in_view(
            s,
            seat,
            RenderPoint::new(512., 768.),
        ));
        black_box(SurfaceSortieScenario::minimap_frame(s, seat, 512. / 768.));
        black_box(s.player_hud(seat));
    }
}

#[test]
#[ignore = "paired headless cost of automatic construction and services"]
fn paired_base_rollout_cost() {
    let mut control = SurfaceSortieScenario::init_material_match_without_garrison(2);
    control.enable_garrisons();
    let mut games = [control, SurfaceSortieScenario::init_material_match(2)];
    let players = [PlayerId::PLAYER_1, PlayerId::PLAYER_2];
    let mut exited = false;
    let mut max_contact = 0;
    let mut max_events = 0;
    let mut samples = [Vec::new(), Vec::new()];
    for tick in 1..=2700 {
        let exit = !exited && (0..2).all(|i| games[0].vehicle_settled(i));
        exited |= exit;
        let buttons = SurfaceSortieAction {
            interact_held: exit,
            ..Default::default()
        };
        let controls = players.map(|player| buttons.encode(player));
        let sample = (301..=900).contains(&tick) || tick > 2100;
        for index in [tick % 2, 1 - tick % 2] {
            let s = &mut games[index];
            let start = Instant::now();
            SurfaceSortieScenario::step(s, &controls, DT);
            let step = start.elapsed();
            pictures(s);
            if sample {
                samples[index].push([
                    step.as_secs_f64() * 1e6,
                    start.elapsed().as_secs_f64() * 1e6,
                ]);
            }
        }

        let s = &games[1];
        max_events = max_events.max(s.base_events().len());
        for event in s.base_events() {
            eprintln!("tick {tick} home {} {:?}", event.home, event.change);
        }
        for home in [0, 2] {
            if let Some(search) = s.base_search(home) {
                assert!(search.checked_this_step <= base_sites::BATCH);
            }
            if let Some(b) = s.base(home) {
                max_contact = max_contact.max(b.contact_work);
            }
            if sample {
                let p = s.base_project(home).unwrap();
                assert!(p.stores.is_some());
                assert_eq!(p.owner, Some(players[home / 2]));
                assert_eq!(
                    p.phase,
                    if tick <= 900 {
                        BasePhase::Building
                    } else {
                        BasePhase::Operational
                    }
                );
            }
        }

        if tick == 900 || tick == 2700 {
            for (game, times) in games.iter().zip(&mut samples) {
                assert!(game.match_outcome().is_none());
                assert_eq!(times.len(), 600);
                eprint!("tick {tick} bodies/colliders {:?}", counts(game));
                for (k, label) in ["step", "step+views"].into_iter().enumerate() {
                    times.sort_by(|a, b| a[k].total_cmp(&b[k]));
                    eprint!(
                        ", {label} median {:.2} us p95 {:.2} us",
                        times[299][k], times[569][k]
                    );
                }
                eprintln!();
                times.clear();
            }
        }
    }
    assert_eq!(games[0].world.physics.bases.live.len(), 0);
    assert_eq!(games[1].world.physics.bases.live.len(), 2);
    assert!(max_contact <= CONTACT_BUDGET);
    eprintln!("peak work per base {max_contact}, events per step {max_events}");
}
