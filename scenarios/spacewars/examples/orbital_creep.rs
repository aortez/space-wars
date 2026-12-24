//! Compare the same rockfalls with and without sustained crushing.
use scenario_spacewars::siege::Hill;
mod rock_contacts;

fn main() {
    rock_contacts::run(Hill::CREEP, &(1..=360).collect::<Vec<_>>());
}
