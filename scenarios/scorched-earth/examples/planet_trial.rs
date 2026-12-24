//! Reproduce the planetary return and second impact without a renderer.
use scenario_scorched_earth::{FIXED_HZ, planet::PlanetTrial};

fn compare(spin: f32, longitude: f32, speed: f32) -> (bool, bool) {
    let mut trial = PlanetTrial::new(spin);
    let initial = trial.audit().unwrap().initial;
    assert!(trial.fire(longitude.to_radians(), speed));
    print!("spin {spin:+.2} rad/s, {longitude:+.0}°, {speed} m/s");
    for tick in 1..=6 * FIXED_HZ {
        trial.step();
        let site = trial.deposits().next();
        if let Some(site) = site {
            assert_eq!(trial.audit().unwrap().initial, initial);
            let turning = if spin == 0. { 0.24 } else { spin.abs() };
            let wait = (std::f32::consts::PI * FIXED_HZ as f32 / turning).ceil() as u32;
            for _ in 0..wait {
                trial.step();
            }
            assert!(trial.deposits().any(|p| p == site));
            assert!(trial.fire(libm::atan2f(site.x, site.y), 30.));
            let mut flight = 0;
            while trial.round().is_some() {
                trial.step();
                flight += 1;
            }
            assert_eq!(trial.audit().unwrap().initial, initial);
            let Some(hit) = trial.impact() else {
                println!(", packed at tick {tick}, second round expired");
                return (true, false);
            };
            let reopened = !trial.deposits().any(|p| p == site);
            println!(
                ", packed at tick {tick} ({:.1}, {:.1}) m, hit {:?} at tick {}, reopened {reopened}",
                site.x,
                site.y,
                hit.target,
                tick + wait + flight
            );
            return (true, reopened);
        }
    }
    assert_eq!(trial.audit().unwrap().initial, initial);
    println!(", no deposit in six seconds");
    (false, false)
}

fn main() {
    let mut runs = 0;
    let mut packed = 0;
    let mut opened = 0;
    let mut run = |spin, longitude, speed| {
        let (landed, dug) = compare(spin, longitude, speed);
        runs += 1;
        packed += i32::from(landed);
        opened += i32::from(dug);
    };
    for longitude in [-4., -2., 2., 4., 8.] {
        run(0.24, longitude, 22.);
    }
    for speed in [12., 16., 20., 24., 30., 36., 42., 48.] {
        run(0.24, -4., speed);
    }
    for longitude in [-4., -2., 0., 2., 4.] {
        run(-0.24, longitude, 30.);
        run(0., longitude, 22.);
    }
    println!("{runs} runs, {packed} deposits, {opened} reopened");
}
