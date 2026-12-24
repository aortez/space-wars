//! The same loaded roof, handing off at the first break or reloading the surviving frame.
use scenario_spacewars::siege::{Floor, Hill, QuarryCut};
mod rock_contacts;

fn main() {
    let pair = [Floor::Quarry, Floor::Rupture].map(Hill::Keystone);
    let trials = QuarryCut::RUPTURE.map(|_| (pair, 0));
    rock_contacts::run(trials, &(1..=QuarryCut::RUPTURE_TICKS).collect::<Vec<_>>());
}
