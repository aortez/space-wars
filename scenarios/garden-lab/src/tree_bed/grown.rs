//! The bed's conifer saved as it stood grown, for a host that cannot wait
//! for a seed to grow. It is seed 42's at tick 600, grown at rest in full sun
//! beside the grass, as the bed's pictures show it. `assets/grown-conifer.json`
//! holds it, one tissue to a line, and a test checks that the bed still grows
//! it.
use super::*;
use engine_core::plants::Established;

/// The bed's seed, and the tick its conifer is saved at.
pub const GROWN_SEED: u64 = 42;
pub const GROWN_TICK: u64 = 600;

const SAVED: &str = include_str!("../../assets/grown-conifer.json");

/// The saved conifer.
pub fn grown_conifer() -> Established {
    serde_json::from_str(SAVED).expect("the saved conifer")
}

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

    /// With `SPACEWARS_SAVE_GROWN_CONIFER` naming a file, the conifer the
    /// bed grows is saved there first.
    #[test]
    fn the_saved_conifer_is_the_one_the_bed_grows() {
        let grown = grow_conifer();
        if let Some(path) = std::env::var_os("SPACEWARS_SAVE_GROWN_CONIFER") {
            std::fs::write(path, saved(&grown)).unwrap();
        }
        assert_eq!(saved(&grown), SAVED);
        assert_eq!(grown_conifer(), grown);
        assert_eq!(grown.age, GROWN_TICK);
    }
}
