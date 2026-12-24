//! Cut the same occupied shaft under six different input sequences.
use scenario_spacewars::siege::{Floor, Hill, QuarryCut};
mod rock_contacts;

fn main() {
    let trials = QuarryCut::PAIRS.map(|(_, pan)| ([Hill::Keystone(Floor::Quarry); 2], pan));
    rock_contacts::run(trials, &(1..=480).collect::<Vec<_>>());
}
