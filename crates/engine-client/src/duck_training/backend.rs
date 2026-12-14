//! Unified access to a local Clock duck run directory or an attached remote
//! `engine-agent` training server.

use engine_agent::{
    duck_analysis::{self, ANALYSIS_CANCELLED, AnalysisConfig, AnalyzedRunBundle},
    remote::RemoteHandle,
    trainer::{Champion, Trainer},
    training_workers::{EpisodePool, WorkerConfig},
};
use spacewars_ai::c3::C3Genome;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone)]
pub(super) enum RunSource {
    Local(PathBuf),
    Remote(RemoteHandle),
}

impl RunSource {
    pub fn local_dir(&self) -> Option<&Path> {
        match self {
            Self::Local(dir) => Some(dir.as_path()),
            Self::Remote(_) => None,
        }
    }

    pub fn read_genome(&self, genome_id: &str) -> Result<Arc<C3Genome>, String> {
        match self {
            Self::Local(dir) => Trainer::read_genome(dir, genome_id).map(Arc::new),
            Self::Remote(handle) => handle.get_genome(genome_id),
        }
    }

    pub fn read_champion(&self) -> Result<Arc<C3Genome>, String> {
        match self {
            Self::Local(dir) => Trainer::read_champion(dir).map(Arc::new),
            Self::Remote(handle) => handle.get_champion(),
        }
    }

    pub fn read_archive_entries(&self) -> Result<Vec<Champion>, String> {
        match self {
            Self::Local(dir) => Trainer::read_archive_entries(dir),
            Self::Remote(handle) => handle.get_archive(),
        }
    }

    pub fn run_insights_cancellable(
        &self,
        config: &AnalysisConfig,
        cancel: &AtomicBool,
    ) -> Result<AnalyzedRunBundle, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err(ANALYSIS_CANCELLED.into());
        }
        match self {
            Self::Local(dir) => EpisodePool::new(WorkerConfig::Fixed { workers: 2 })
                .map_err(|e| e.to_string())
                .and_then(|pool| {
                    duck_analysis::analyze_runs_cancellable(
                        std::slice::from_ref(dir),
                        config,
                        Some(&pool),
                        Some(cancel),
                    )
                }),
            Self::Remote(handle) => handle.run_insights_cancellable(config.clone(), Some(cancel)),
        }
    }
}
