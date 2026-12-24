//! Compare load paths through flat, vaulted and undermined roofs.
use scenario_spacewars::siege::Hill;
mod rock_contacts;

fn main() {
    rock_contacts::run(Hill::KEYSTONE, &(1..=480).collect::<Vec<_>>());
}
