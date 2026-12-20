//! Compare six input traces against the same moving planet. No GPU required.
use scenario_spacewars::siege::{Siege, Site};

fn main() {
    for site in Site::ORIGINAL {
        for reply in [false, true] {
            let mut game = Siege::new(7, site);
            let mut peak = 0f32;
            let mut loss = None;
            let mut x = 0.;
            let mut contact = None;
            for tick in 1..=420 {
                let (ship, tank) = site.opening(reply, tick);
                game.step(ship, tank);
                let world = &game.world;
                if let Some(t) = world.tank_snapshot(game.tank) {
                    x = game.local(t.assembly.chassis.position).x;
                }
                if let Some(l) = world.tank_losses.first() {
                    loss = Some((tick, l.damage.cause));
                }
                if let Some(end) = world.tank_shots_ended.first().and_then(|s| s.end.as_ref()) {
                    contact = Some((tick, end.outcome));
                }
                peak = peak.max(game.detached_tonnes());
                if tick % 60 == 0 {
                    let d = world.terrain_diagnostics();
                    assert!(d.issues.is_empty(), "{:?}", d.issues);
                    println!(
                        "{site:?} {reply} {tick} | ship {:.2} | tank x {x:.2} | {peak:.2} t peak | {} loose {} deposited {} chipped | {loss:?} {contact:?}",
                        world.ships[0].life,
                        d.loose_cells,
                        d.deposited_cells,
                        d.impact_fracture.released_cells
                    );
                }
            }
        }
    }
}
