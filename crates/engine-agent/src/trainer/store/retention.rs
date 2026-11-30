//! Keep recovery state separate from the bounded archive of selected champions.
use super::*;
use std::collections::HashSet;

const CHAMPIONS: usize = 1000;
pub(super) const REPLAY_GENERATIONS: u32 = 32;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Champion {
    id: String,
    generation: u32,
    terms: [f64; 5],
}

pub(super) fn valid(archive: &[Champion], completed: u32) -> bool {
    let mut ids = HashSet::new();
    archive.len() <= CHAMPIONS
        && archive.iter().all(|c| {
            valid_id(&c.id)
                && ids.insert(&c.id)
                && (1..=completed).contains(&c.generation)
                && c.terms.iter().all(|v| v.is_finite() && *v >= 0.)
        })
}

pub(super) fn remember(archive: &mut Vec<Champion>, record: &GenerationSummary) {
    archive.retain(|c| c.id != record.best_genome);
    archive.push(Champion {
        id: record.best_genome.clone(),
        generation: record.generation,
        terms: record
            .best_terms
            .map(|v| v / record.config.cases_per_generation as f64),
    });
    archive.sort_by(|a, b| {
        b.terms
            .partial_cmp(&a.terms)
            .unwrap()
            .then_with(|| b.generation.cmp(&a.generation))
            .then_with(|| a.id.cmp(&b.id))
    });
    archive.truncate(CHAMPIONS);
}

pub(super) fn prune(state: &Checkpoint, dir: &Path) -> Result<(), String> {
    let mut keep: HashSet<String> = state
        .population
        .iter()
        .cloned()
        .chain(state.archive.iter().map(|c| c.id.clone()))
        .collect();
    let first = state.completed.saturating_sub(REPLAY_GENERATIONS) + 1;
    for generation in first..=state.completed {
        let record = state.record(dir, generation)?;
        keep.extend([record.current.genome_id, record.best.genome_id]);
        if let Some(replay) = record.last_finished {
            keep.insert(replay.genome_id);
        }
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_deduplicates_winners_and_evicts_the_lowest_per_case_score() {
        let mut archive = Vec::new();
        for n in 1..=CHAMPIONS + 1 {
            archive.push(Champion {
                id: format!("{n:064x}"),
                generation: n as u32,
                terms: [n as f64, 0., 0., 0., 0.],
            });
        }
        let mut record = GenerationSummary {
            run_id: "test".into(),
            generation: 1002,
            config: super::super::super::TrainerConfig::default(),
            best_genome: format!("{:064x}", CHAMPIONS + 1),
            best_case: duck_recipe::training_cases(
                1,
                1,
                &[engine_common::ClockDuckCoursePattern::Platforms],
                1,
            )
            .unwrap()[0],
            best_terms: [4000., 0., 0., 0., 0.],
            door_exits: None,
            mean_terms: [0.; 5],
            spread_terms: [0.; 5],
            elapsed_seconds: 1.,
            episodes_per_second: 1.,
        };
        record.config.cases_per_generation = 4;
        remember(&mut archive, &record);
        assert_eq!(archive.len(), CHAMPIONS);
        assert!(!archive.iter().any(|c| c.id == format!("{:064x}", 1)));
        let winner = archive.iter().find(|c| c.id == record.best_genome).unwrap();
        assert_eq!(winner.terms[0], 1000.);
        assert_eq!(winner.generation, 1002);
        assert!(valid(&archive, 1002));
    }
}
