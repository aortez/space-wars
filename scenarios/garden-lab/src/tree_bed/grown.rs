//! The bed's conifer saved as it stood grown, for a host that cannot wait
//! for a seed to grow. It is seed 42's at tick 600, grown at rest in full sun
//! beside the grass, as the bed's pictures show it. The shared fixture
//! holds it, one tissue to a line, and a test checks that the bed still grows
//! it.
use super::*;
use engine_core::plants::Established;

pub use engine_core::plants::tree::{GROWN_SEED, GROWN_TICK, grown_conifer};

/// The conifer the bed grows from `GROWN_SEED` by `GROWN_TICK`.
pub fn grow_conifer() -> Established {
    let mut bed = TreeBed::new(GROWN_SEED);
    while bed.plants.observe().tick < GROWN_TICK {
        bed.tick();
    }
    let o = bed.plants.observe();
    let organism = bed.grove.trees[0].organism(&o).expect("the bed's conifer");
    Established::of(&o, organism).expect("a conifer grown as one plant")
}

/// `conifer` as the saved file holds it: its fields and each tissue and
/// connection on a line of its own.
pub fn saved(conifer: &Established) -> String {
    let lines = |json: Vec<String>| json.join(",\n");
    let tissues = conifer
        .tissues
        .iter()
        .map(|t| serde_json::to_string(t).unwrap());
    let connections = conifer
        .connections
        .iter()
        .map(|c| serde_json::to_string(c).unwrap());
    format!(
        "{{\n\"policy\": {},\n\"age\": {},\n\"tissues\": [\n{}\n],\n\"connections\": [\n{}\n]\n}}\n",
        conifer.policy,
        conifer.age,
        lines(tissues.collect()),
        lines(connections.collect()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn established_conifer_spends_reserves_in_darkness_then_refills_in_sun() {
        let mut bed = TreeBed::new(GROWN_SEED);
        for _ in 0..GROWN_TICK {
            bed.tick();
        }
        let crown = |bed: &TreeBed| {
            let o = bed.plants.observe();
            let tree = bed.grove.trees[0].organism(&o).unwrap();
            let mut needles = Vec::new();
            let mut energy = 0;
            for t in o
                .tissues
                .iter()
                .filter(|t| t.organism == tree && t.health > 0)
            {
                energy += t.stores[2];
                if t.role == Role::Shoot {
                    needles.push(t.id);
                }
            }
            (needles, energy)
        };
        let (needles, full) = crown(&bed);
        assert_eq!(needles.len(), 36);
        bed.sun = 1;
        bed.intensity = 0;
        for _ in 0..512 {
            bed.tick();
        }
        let (morning, low) = crown(&bed);
        assert_eq!(morning, needles);
        assert!(low > 0 && low < full);
        bed.sun = 0;
        bed.intensity = 1000;
        for _ in 0..32 {
            bed.tick();
        }
        let (day, refilled) = crown(&bed);
        assert_eq!(day, needles);
        assert!(refilled > low);
    }

    /// With `SPACEWARS_SAVE_GROWN_CONIFER` naming a file, the conifer the
    /// bed grows is saved there first.
    #[test]
    fn the_saved_conifer_is_the_one_the_bed_grows() {
        let grown = grow_conifer();
        if let Some(path) = std::env::var_os("SPACEWARS_SAVE_GROWN_CONIFER") {
            std::fs::write(path, saved(&grown)).unwrap();
        }
        assert_eq!(saved(&grown), tree::GROWN_CONIFER);
        assert_eq!(grown_conifer(), grown);
        assert_eq!(grown.age, GROWN_TICK);
    }
}
