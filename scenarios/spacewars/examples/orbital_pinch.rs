//! Replay the same shots with and without opposed impacts on a shared block.
use scenario_spacewars::siege::Hill;
mod rock_contacts;

fn main() {
    let samples = [
        1, 60, 61, 65, 66, 83, 88, 101, 120, 130, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145,
        146, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 159, 160, 161, 162, 166, 169, 170,
        171, 172, 180, 202, 240, 300, 360,
    ];
    rock_contacts::run(Hill::PINCH, &samples);
}
