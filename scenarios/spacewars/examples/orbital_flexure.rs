//! Compare the same rockfalls with and without bending of the chamber floor.
use scenario_spacewars::siege::Hill;
mod rock_contacts;

fn main() {
    rock_contacts::run(Hill::FLEXURE, &(1..=360).collect::<Vec<_>>());
}
