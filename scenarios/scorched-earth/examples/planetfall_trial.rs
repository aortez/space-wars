//! Run the same single shot at several rotation rates. Pass --trace to
//! follow the block, landing damage, bearing loads and flexural failures.
use scenario_scorched_earth::planet::{Gallery, PlanetTrial};

const SETTLE: u64 = 90;

fn run(name: &str, layout: Gallery, spin: f32, trace: bool) {
    let mut trial = PlanetTrial::quarry(spin, layout);
    let initial = trial.audit().unwrap().initial;
    for _ in 0..SETTLE {
        trial.step();
    }
    let mut hit = 0;
    let mut packed = 0;
    let mut escaping = 0;
    let mut previous = (0, 0, 0, 0);
    assert!(trial.fire((-9f32).to_radians(), 18.));
    for t in 1..=720 {
        trial.step();
        let r = trial.gallery_report().unwrap();
        let dust = trial.dust_report();
        let block = trial.block();
        if hit == 0 && trial.impact().is_some() {
            hit = t;
        }
        if packed == 0 && dust.packed_cells > 0 {
            packed = t;
        }
        if escaping == 0 && block.is_some_and(|b| b.escaping()) {
            escaping = t;
        }
        let current = (dust.landing_cells, r.breaks, packed, escaping);
        let event = previous != current || t == hit || r.cracked == t + SETTLE;
        previous = current;
        if t % 30 == 0 || event {
            assert_eq!(trial.audit().unwrap().initial, initial);
        }
        if !(t == 720 || trace && (t % 30 == 0 || event)) {
            continue;
        }
        let at = |k: u64| k.saturating_sub(SETTLE);
        let (mass, range, speed) = block.map_or((0., 0., 0.), |b| {
            (b.tonnes, b.position.length(), b.velocity.length())
        });
        let impact = &trial.impact().unwrap().report;
        assert!(!r.refused && !impact.refused);
        println!(
            "{name} {spin:+.2} {t} {initial} {hit} {} {:.2} {} {} {} {} {} {} {} {} {} {:.3} {:.3} {:.3} {:.3} {} {} {} {packed} {mass:.2} {range:.3} {speed:.3} {escaping}",
            impact.released,
            impact.detached_tonnes,
            at(r.chipped),
            dust.landing_cells,
            r.impact_breaks,
            at(r.cracked),
            at(r.split),
            r.damage,
            r.shed,
            r.breaks,
            r.depth,
            r.force_kn,
            r.peak_kn,
            r.ratio,
            r.peak,
            dust.packets,
            dust.resting,
            dust.packed_cells
        );
    }
}
fn main() {
    let trace = std::env::args().any(|s| s == "--trace");
    println!(
        "site spin tick cells hit cut freed_t chip chips impact_splits crack split wear shed bend_splits depth load_kN peak_kN ratio peak fines resting packed deposit block_t range_m speed_m_s escape"
    );
    for (name, spin, layout) in [
        ("Punch", 0.24, Gallery::Standard),
        ("Fracture", -0.24, Gallery::Standard),
        ("Hold", 0.45, Gallery::Standard),
        ("Sling", -0.82, Gallery::Raised),
        ("Orbit", 0.82, Gallery::Raised),
        ("Cascade", 0.12, Gallery::Standard),
    ] {
        run(name, layout, spin, trace);
    }
}
