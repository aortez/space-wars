//! How a tank's round flies about the planet it is fired from, as the planet
//! alone pulls it, by its gravity's inverse square: where the round comes
//! back down to a height, and when. A tank's guard estimates its power from
//! this, and learns the rest from the rounds it fires: the ground in the way,
//! other bodies' pulls and the rounds' own steps.

use std::f64::consts::TAU;

use engine_core::Vec2;

/// How a round's flight meets a height about a planet's center.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Descent {
    /// It comes down to the height after sweeping `sweep` radians about the
    /// center, counterclockwise, in a frame that does not turn with the
    /// planet, and flying `time` seconds.
    Lands { sweep: f32, time: f32 },
    /// It never rises to the height, or it is already below it and falling.
    Below,
    /// It never comes down to the height: it leaves the planet for good, or
    /// circles it above the height.
    Above,
}

/// How a round that leaves `position` at `velocity` first comes down to
/// `radius`, as a pull of `mu` / r² toward the center draws it. Position and
/// velocity are from the planet's center, in a frame that moves with the
/// center but does not turn with the planet. It is for rounds that leave
/// rising, as a cannon's do: a round with no negative energy never comes down,
/// nor does one with values that aren't finite, or that leaves from the center
/// itself.
pub(super) fn descent(position: Vec2, velocity: Vec2, mu: f32, radius: f32) -> Descent {
    let (rx, ry) = (f64::from(position.x), f64::from(position.y));
    let (vx, vy) = (f64::from(velocity.x), f64::from(velocity.y));
    let (mu, radius) = (f64::from(mu), f64::from(radius));
    let r = libm::hypot(rx, ry);
    let v2 = vx * vx + vy * vy;
    let energy = v2 / 2.0 - mu / r;
    // A round that rises with no negative energy escapes. Energy that isn't
    // finite comes of values that aren't, or of a round at the center itself.
    if !(energy < 0.0 && energy.is_finite() && mu > 0.0 && radius > 0.0 && radius.is_finite()) {
        return Descent::Above;
    }
    let a = -mu / (2.0 * energy);
    let h = rx * vy - ry * vx;
    let rv = rx * vx + ry * vy;
    let ex = ((v2 - mu / r) * rx - rv * vx) / mu;
    let ey = ((v2 - mu / r) * ry - rv * vy) / mu;
    let e = libm::hypot(ex, ey);
    // The orbit's farthest and nearest points bound the heights it meets.
    if radius > a * (1.0 + e) {
        return Descent::Below;
    }
    if radius < a * (1.0 - e) || e < 1e-12 {
        return Descent::Above;
    }
    // The eccentric anomaly, from the orbit's nearest point the way the round
    // goes round: as it leaves, and where it next comes down to the height.
    // Both come from heights and the speed along them, so they hold for a
    // round fired straight up as for any other.
    let launch = libm::atan2(rv / (mu * a).sqrt(), 1.0 - r / a).rem_euclid(TAU);
    let down = TAU - libm::acos(((1.0 - radius / a) / e).clamp(-1.0, 1.0));
    if launch > down {
        return Descent::Below;
    }
    // The true anomaly at an eccentric anomaly, and the mean anomaly that
    // grows evenly with time.
    let root = (1.0 - e * e).max(0.0).sqrt();
    let anomaly = |eccentric: f64| {
        libm::atan2(root * libm::sin(eccentric), libm::cos(eccentric) - e).rem_euclid(TAU)
    };
    let mean = |eccentric: f64| eccentric - e * libm::sin(eccentric);
    let sense = if h >= 0.0 { 1.0 } else { -1.0 };
    let motion = (mu / (a * a * a)).sqrt();
    Descent::Lands {
        sweep: (sense * (anomaly(down) - anomaly(launch))) as f32,
        time: ((mean(down) - mean(launch)) / motion) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pull of a 60-radius planet whose surface pulls 18.
    const MU: f32 = 18.0 * 60.0 * 60.0;

    /// A round fired from a tank whose pivot stands 62.375 from the center
    /// on +x, `elevation` degrees up toward -y, at `power`, with the hull
    /// carrying the pivot at `carried`.
    fn round(elevation: f32, power: f32, carried: Vec2) -> (Vec2, Vec2) {
        let elevation = elevation.to_radians();
        let direction = Vec2::new(libm::sinf(elevation), -libm::cosf(elevation));
        let pivot = Vec2::new(62.375, 0.0);
        (pivot + direction * 2.8, direction * power + carried)
    }

    /// The round's flight stepped as the game steps it, sixty times a second,
    /// for at most `ticks`: the sweep and seconds to `radius`.
    fn stepped(position: Vec2, velocity: Vec2, radius: f32, ticks: u32) -> Option<(f32, f32)> {
        let (mut position, mut velocity) = (position, velocity);
        let start = libm::atan2f(position.y, position.x);
        for tick in 1..=ticks {
            let r = position.length();
            velocity -= position * (MU / (r * r * r) / 60.0);
            position += velocity / 60.0;
            if position.length() <= radius {
                return Some((
                    libm::atan2f(position.y, position.x) - start,
                    tick as f32 / 60.0,
                ));
            }
        }
        None
    }

    #[test]
    fn a_round_comes_down_where_its_flight_does() {
        for (power, carried) in [
            (12.0, Vec2::ZERO),
            (24.0, Vec2::ZERO),
            (30.0, Vec2::ZERO),
            // A planet turning at 0.3 a second carries the pivot at 18.7.
            (24.0, Vec2::new(0.0, 0.3 * 62.375)),
            (12.0, Vec2::new(0.0, -0.3 * 62.375)),
        ] {
            let (position, velocity) = round(45.0, power, carried);
            let Descent::Lands {
                sweep: model,
                time: flown,
            } = descent(position, velocity, MU, 60.0)
            else {
                panic!("{power}: the round comes down");
            };
            let (sweep, time) = stepped(position, velocity, 60.0, 6000).unwrap();
            assert!(
                (model - sweep).abs() * 60.0 < 0.6,
                "{power}: {model} {sweep}"
            );
            // The steps bring the round down a little sooner than the
            // flight they follow, by about 1% of its time.
            assert!(
                (flown - time).abs() < 0.02 * time,
                "{power}: {flown} {time}"
            );
        }
    }

    #[test]
    fn a_round_at_45_degrees_lands_as_the_docs_say() {
        // From the tank's own ground, at +x: about 14, 50, 84 and 97 units.
        for (power, along) in [(12.0, 14.0), (24.0, 50.0), (30.0, 84.0), (32.0, 97.0)] {
            let (position, velocity) = round(45.0, power, Vec2::ZERO);
            let Descent::Lands { sweep, .. } = descent(position, velocity, MU, 60.0) else {
                panic!("{power}: the round comes down");
            };
            let angle = libm::atan2f(position.y, position.x) + sweep;
            assert!(
                (-angle * 60.0 - along).abs() < 1.5,
                "{power}: {}",
                -angle * 60.0
            );
        }
    }

    #[test]
    fn a_round_that_escapes_or_never_rises_so_high_lands_nowhere() {
        let (position, velocity) = round(70.0, 48.0, Vec2::ZERO);
        assert_eq!(descent(position, velocity, MU, 60.0), Descent::Above);
        let (position, velocity) = round(45.0, 12.0, Vec2::ZERO);
        assert_eq!(descent(position, velocity, MU, 80.0), Descent::Below);
    }

    /// A round that circles the planet above a height never comes down to
    /// it, however near its circle passes, and neither does one whose values
    /// aren't finite or that leaves from the center.
    #[test]
    fn a_round_that_circles_above_a_height_never_comes_down_to_it() {
        let position = Vec2::new(62.0, 0.0);
        let circling = Vec2::new(0.0, (MU / 62.0).sqrt());
        assert_eq!(descent(position, circling, MU, 61.0), Descent::Above);
        assert_eq!(descent(position, circling, MU, 63.0), Descent::Below);
        // Faster than the circle, the round leaves from its orbit's nearest
        // point, and tilted a little up, its orbit still passes above 61.
        assert_eq!(descent(position, circling * 1.01, MU, 61.0), Descent::Above);
        let tilted = (circling * 1.05).rotate_radians(-0.02);
        assert_eq!(descent(position, tilted, MU, 61.0), Descent::Above);
        // Slower than the circle, it comes down.
        assert!(matches!(
            descent(position, circling * 0.99, MU, 61.0),
            Descent::Lands { time, .. } if time > 0.0
        ));
        for (position, velocity, mu) in [
            (position, circling, f32::NAN),
            (position, circling, f32::INFINITY),
            (Vec2::new(f32::NAN, 0.0), circling, MU),
            (position, Vec2::new(0.0, f32::INFINITY), MU),
            (Vec2::ZERO, circling, MU),
        ] {
            assert_eq!(
                descent(position, velocity, mu, 61.0),
                Descent::Above,
                "{position:?} {velocity:?} {mu}"
            );
        }
    }

    /// A round fired straight up comes straight back down, in the time its
    /// flight takes.
    #[test]
    fn a_round_fired_straight_up_comes_straight_back_down() {
        let (position, velocity) = (Vec2::new(62.0, 0.0), Vec2::new(20.0, 0.0));
        let Descent::Lands { sweep, time } = descent(position, velocity, MU, 61.0) else {
            panic!("the round comes down");
        };
        let (_, flown) = stepped(position, velocity, 61.0, 600).unwrap();
        assert!(sweep.abs() < 1e-6, "{sweep}");
        assert!((flown - time).abs() < 0.02 * time, "{flown} {time}");
    }
}
