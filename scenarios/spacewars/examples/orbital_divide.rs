//! Matched roof cuts, ending the frame at a breach or tracking surviving panels.
use scenario_spacewars::siege::{Floor, Hill, QuarryCut};
mod rock_contacts;

fn main() {
    let pair = [Floor::Rupture, Floor::Divide].map(Hill::Keystone);
    rock_contacts::run(
        QuarryCut::DIVIDE.map(|_| (pair, 0)),
        &(1..=QuarryCut::DIVIDE_TICKS).collect::<Vec<_>>(),
    );
}
