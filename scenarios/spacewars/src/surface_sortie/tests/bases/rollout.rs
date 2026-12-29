//! Paired workstation probe for the complete normal-match feature. No
//! timing threshold in CI. Both games get the same two human inputs.
use super::*;
use std::{hint::black_box, time::Instant};

mod tanks;

const DT: Duration = Duration::from_nanos(16_666_667);
const PLAYERS: [PlayerId; 2] = [PlayerId::PLAYER_1, PlayerId::PLAYER_2];

fn controls(s: &SurfaceSortieState, exited: &mut bool) -> [Action; 2] {
    let exit = !*exited && (0..2).all(|seat| s.vehicle_settled(seat));
    *exited |= exit;
    PLAYERS.map(|p| {
        let seat = p.index();
        let home = [0, 2][seat];
        SurfaceSortieAction {
            interact_held: exit,
            claim_held: !exit
                && s.location(seat) == PilotLocation::OnFoot
                && s.pilots[seat].controls_armed
                && s.world.planets[home].owner_id != Some(seat),
            ..Default::default()
        }
        .encode(p)
    })
}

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

// Alternate the order every step. Include both world views, radars and
// readouts even during warmup, and count the work before any assertions.
fn measure(games: &mut [SurfaceSortieState; 2], tick: usize, exited: &mut bool) -> [[f64; 2]; 2] {
    let input = controls(&games[0], exited);
    measure_inputs(games, tick, [&input, &input])
}

fn measure_inputs(
    games: &mut [SurfaceSortieState; 2],
    tick: usize,
    inputs: [&[Action]; 2],
) -> [[f64; 2]; 2] {
    let mut times = [[0.; 2]; 2];
    for index in [tick % 2, 1 - tick % 2] {
        let s = &mut games[index];
        let start = Instant::now();
        SurfaceSortieScenario::step(s, inputs[index], DT);
        let step = start.elapsed();
        pictures(s);
        times[index] = [
            step.as_secs_f64() * 1e6,
            start.elapsed().as_secs_f64() * 1e6,
        ];
    }
    times
}

fn report(games: &[SurfaceSortieState; 2], samples: &mut Vec<[[f64; 2]; 2]>) {
    assert_eq!(samples.len(), 600);
    for (i, game) in games.iter().enumerate() {
        assert!(game.match_outcome().is_none());
        eprint!(
            "tick {} bodies/colliders {:?} joints {}",
            game.tick(),
            counts(game),
            game.world.physics.world.joint_count()
        );
        for (k, label) in ["step", "step+views"].into_iter().enumerate() {
            samples.sort_by(|a, b| a[i][k].total_cmp(&b[i][k]));
            eprint!(
                ", {label} median {:.2} us p95 {:.2} us",
                samples[299][i][k], samples[569][i][k]
            );
        }
        eprintln!();
    }
    samples.clear();
}

#[test]
#[ignore = "paired headless cost of automatic construction and services"]
fn paired_base_rollout_cost() {
    let mut control = SurfaceSortieScenario::init_material_match_without_garrison(2);
    control.enable_garrisons();
    let mut games = [control, match_without_production(2)];
    let mut exited = false;
    let mut max_contact = 0;
    let mut max_events = 0;
    let mut samples = Vec::with_capacity(600);
    for tick in 1..=2700 {
        let times = measure(&mut games, tick, &mut exited);
        let sample = (301..=900).contains(&tick) || tick > 2100;
        if sample {
            samples.push(times);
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
                assert_eq!(p.owner, Some(PLAYERS[home / 2]));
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
            report(&games, &mut samples);
        }
    }
    assert_eq!(games[0].world.physics.bases.live.len(), 0);
    assert_eq!(games[1].world.physics.bases.live.len(), 2);
    assert!(max_contact <= CONTACT_BUDGET);
    eprintln!("peak work per base {max_contact}, events per step {max_events}");
}
