//! One climate assignment and day/night model for plants and surface water.
use crate::{atmosphere::Profile, random_range_f32, seeded_rng};
use engine_common::MatchClimate;

const CLIMATE_STREAM: u64 = 0x434c_494d_4154_4501;

pub(crate) fn assignments(seed: u64, count: usize, choice: MatchClimate) -> Vec<MatchClimate> {
    use MatchClimate::*;
    if choice != Varied {
        return vec![choice; count];
    }
    let mut rng = seeded_rng(seed ^ CLIMATE_STREAM);
    let mut climates = Vec::with_capacity(count);
    while climates.len() < count {
        let mut bag = [Mild, Humid, Arid, Frost];
        for i in (1..bag.len()).rev() {
            let j = random_range_f32(&mut rng, 0., (i + 1) as f32) as usize;
            bag.swap(i, j.min(i));
        }
        climates.extend(bag.into_iter().take(count - climates.len()));
    }
    climates
}

/// Thousandths of thick surface air.
pub(crate) fn relative_density(density: f32) -> u16 {
    (1000. * density / Profile::Thick.v1().surface_density)
        .round()
        .clamp(0., 1000.) as u16
}

/// Local temperature in °C and the climate's background moisture score.
/// Thin air increases the temperature swing as a planet rotates.
pub(crate) fn conditions(climate: MatchClimate, air: u16, sunlit: bool) -> (i16, i16) {
    let (night, moisture) = match climate {
        MatchClimate::Mild => (12, 780),
        MatchClimate::Humid => (18, 1400),
        MatchClimate::Arid => (26, 150),
        MatchClimate::Frost => (-7, 900),
        MatchClimate::Varied => unreachable!("resolved at match creation"),
    };
    let thin = 1000 - air as i16;
    let temperature = night + if sunlit { 12 + thin / 100 } else { -thin / 80 };
    (temperature, moisture)
}
