//! Keep recovery state separate from the bounded archive of promoted champions.
use super::*;
use crate::trainer::Champion;
use std::collections::HashSet;

const CHAMPIONS: usize = 1000;
pub(super) const REPLAY_GENERATIONS: u32 = 32;

pub(super) fn valid(archive: &[Champion], completed: u32) -> bool {
    let mut ids = HashSet::new();
    archive.len() <= CHAMPIONS
        && archive.iter().all(|c| {
            valid_id(&c.genome) && ids.insert(&c.genome) && (1..=completed).contains(&c.generation)
        })
}

/// Keeps a promoted champion, ranked by plain robust [`crate::duck_recipe::Fitness`]
/// across historical entries that may span different curriculum tiers.
pub(super) fn remember(archive: &mut Vec<Champion>, champion: &Champion) {
    archive.retain(|c| c.genome != champion.genome);
    archive.push(champion.clone());
    archive.sort_by(|a, b| {
        b.fitness
            .cmp(&a.fitness)
            .then_with(|| b.generation.cmp(&a.generation))
            .then_with(|| a.genome.cmp(&b.genome))
    });
    archive.truncate(CHAMPIONS);
}

pub(super) fn prune(state: &Checkpoint, dir: &Path) -> Result<(), String> {
    let mut keep: HashSet<String> = state
        .population
        .iter()
        .cloned()
        .chain(state.archive.iter().map(|c| c.genome.clone()))
        .collect();
    let first = state.completed.saturating_sub(REPLAY_GENERATIONS) + 1;
    for generation in first..=state.completed {
        let record = state.record(dir, generation)?;
        keep.extend([
            record.current.genome_id,
            record.best.genome_id,
            record.last_finished.genome_id,
        ]);
    }
    // The checkpoint is already durable. A crash here only leaves excess files.
    for entry in fs::read_dir(dir.join("genomes")).map_err(reason)? {
        let path = entry.map_err(reason)?.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && let Some(id) = path.file_stem().and_then(|s| s.to_str())
            && valid_id(id)
            && !keep.contains(id)
        {
            fs::remove_file(path).map_err(reason)?;
        }
    }
    for entry in fs::read_dir(dir.join("replays")).map_err(reason)? {
        let path = entry.map_err(reason)?.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && let Some(n) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u32>().ok())
            && !(first..=state.completed).contains(&n)
        {
            fs::remove_file(path).map_err(reason)?;
        }
    }
    let nes_dir = dir.join("nes");
    if nes_dir.try_exists().map_err(reason)? {
        for entry in fs::read_dir(&nes_dir).map_err(reason)? {
            let path = entry.map_err(reason)?.path();
            if path.extension().is_some_and(|ext| ext == "bin")
                && let Some(n) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse::<u32>().ok())
                && n != state.completed
            {
                fs::remove_file(path).map_err(reason)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_archive_keeps_each_champion_once_and_evicts_the_lowest_robust_fitness() {
        let champion = |n: usize, gaps: usize| {
            let score = duck_recipe::Score {
                gaps: gaps as u32,
                ..Default::default()
            };
            Champion {
                genome: format!("{n:064x}"),
                generation: n as u32,
                fitness: duck_recipe::Fitness {
                    worse: score,
                    better: score,
                    review: None,
                },
            }
        };
        let mut archive = Vec::new();
        for n in 1..=CHAMPIONS {
            remember(&mut archive, &champion(n, n));
        }
        remember(&mut archive, &champion(CHAMPIONS + 1, 500));
        assert_eq!(archive.len(), CHAMPIONS);
        assert!(!archive.iter().any(|c| c.genome == champion(1, 0).genome));
        assert_eq!(archive[0], champion(CHAMPIONS, CHAMPIONS));
        // A champion promoted again keeps one entry, at its new fitness.
        remember(&mut archive, &champion(CHAMPIONS + 1, 2000));
        assert_eq!(archive.len(), CHAMPIONS);
        assert_eq!(archive[0], champion(CHAMPIONS + 1, 2000));
        assert!(valid(&archive, CHAMPIONS as u32 + 1));
        assert!(!valid(&archive, CHAMPIONS as u32));
    }
}
