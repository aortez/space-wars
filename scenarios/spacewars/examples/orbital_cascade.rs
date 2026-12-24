//! Replay the three Cascade shots with and without simultaneous pairs.
use scenario_spacewars::siege::Hill;
mod rock_contacts;

const SAMPLES: [u64; 36] = [
    1, 60, 61, 65, 66, 83, 88, 101, 120, 130, 139, 143, 147, 150, 151, 152, 153, 154, 156, 157,
    158, 159, 160, 161, 162, 164, 166, 169, 170, 171, 172, 180, 202, 240, 300, 360,
];

fn main() {
    rock_contacts::run(Hill::CASCADE, &SAMPLES);
}
