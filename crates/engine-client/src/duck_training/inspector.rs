use super::{
    CompareMode, Playback, State, View,
    decision::SENSORY_LABELS,
    insights::InsightWatch,
    playback::{InspectionKey, PlaybackTarget, SEEK_TICKS_PER_POLL},
};
use crate::{DuckOutput, DuckSenseDriver, DuckTimelinePin, MainWindow};
use engine_agent::{
    creature_brains::{self, CreatureBrainOrigin},
    creature_task::{self, CreatureCase},
    duck_recipe,
};
use engine_common::CoursePattern;
use scenario_clock::duck_swim::DuckSwimCase;
use slint::{ModelRc, VecModel};
use spacewars_ai::c3::{C3Genome, C3Lesion};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

fn set_speed(w: &MainWindow, index: i32) {
    w.set_training_preview_speed(index);
    w.set_training_preview_speed_label(["1×", "2×", "4×", "Still"][index as usize].into());
}

pub(super) fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RandomCourse {
    Dry(CreatureCase),
    Swim(DuckSwimCase),
}

impl RandomCourse {
    #[cfg(test)]
    pub const fn seed(self) -> u64 {
        match self {
            Self::Dry(case) => case.seed(),
            Self::Swim(case) => case.seed,
        }
    }

    #[cfg(test)]
    pub const fn entrance_right(self) -> bool {
        match self {
            Self::Dry(case) => case.entrance_right(),
            Self::Swim(case) => case.entrance_right,
        }
    }
}

fn course_pattern_label(pattern: CoursePattern) -> String {
    match pattern {
        CoursePattern::ClockDuck(p) => format!("{p:?}"),
        CoursePattern::SpacelingFlat(p) => p.label().to_owned(),
        CoursePattern::SpacelingPlanet(p) => p.label().to_owned(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum BestLens {
    #[default]
    Best,
    Challenge,
    Random,
    Swim,
}

impl BestLens {
    pub const fn next(self, has_swim: bool) -> Self {
        match self {
            Self::Best => Self::Challenge,
            Self::Challenge => Self::Random,
            Self::Random => {
                if has_swim {
                    Self::Swim
                } else {
                    Self::Best
                }
            }
            Self::Swim => Self::Best,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Best => "Best",
            Self::Challenge => "Challenge",
            Self::Random => "Random",
            Self::Swim => "Swim",
        }
    }

    pub const fn heading(self) -> &'static str {
        match self {
            Self::Best => "Best replay",
            Self::Challenge => "Challenge replay",
            Self::Random => "Random course",
            Self::Swim => "Swim lesson",
        }
    }

    pub const fn is_live(self) -> bool {
        !matches!(self, Self::Best)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ChallengeKey {
    pub run_id: String,
    pub champion_id: String,
    pub pattern: CoursePattern,
}

struct ChallengeJob {
    request_id: u64,
    key: ChallengeKey,
    cancel: Arc<AtomicBool>,
    rx: Receiver<(u64, ChallengeKey, Option<CreatureCase>)>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub(super) struct ChallengeState {
    next_id: u64,
    in_flight: Option<ChallengeJob>,
    cache: Option<(ChallengeKey, CreatureCase)>,
    retired: Vec<JoinHandle<()>>,
}

impl Drop for ChallengeState {
    fn drop(&mut self) {
        self.cancel_in_flight();
        for handle in self.retired.drain(..) {
            let _ = handle.join();
        }
    }
}

impl ChallengeState {
    fn reap_finished(&mut self) {
        let mut remaining = Vec::new();
        for handle in self.retired.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                remaining.push(handle);
            }
        }
        self.retired = remaining;
    }

    fn cancel_in_flight(&mut self) {
        if let Some(mut job) = self.in_flight.take() {
            job.cancel.store(true, Ordering::Relaxed);
            if let Some(handle) = job.handle.take() {
                if handle.is_finished() {
                    let _ = handle.join();
                } else {
                    self.retired.push(handle);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.cancel_in_flight();
        self.reap_finished();
        self.cache = None;
    }

    #[cfg(test)]
    pub fn is_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn cached(&self, key: &ChallengeKey) -> Option<CreatureCase> {
        self.cache
            .as_ref()
            .and_then(|(k, case)| (k == key).then_some(*case))
    }

    pub fn needs_request(&self, key: &ChallengeKey) -> bool {
        self.cached(key).is_none() && self.in_flight.as_ref().is_none_or(|job| job.key != *key)
    }

    pub fn request(&mut self, key: ChallengeKey, genome: Arc<C3Genome>) {
        self.reap_finished();
        if self.cached(&key).is_some() {
            return;
        }
        if self.in_flight.as_ref().is_some_and(|job| job.key == key) {
            return;
        }
        self.cancel_in_flight();
        self.next_id = self.next_id.wrapping_add(1);
        let request_id = self.next_id;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker_key = key.clone();
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("duck-challenge-finder".into())
            .spawn(move || {
                let pattern = worker_key.pattern;
                let pairs = creature_task::qualification_cases(pattern.task(), 1, 4, &[pattern]);
                let mut hardest: Option<(u64, CreatureCase)> = None;
                for case in pairs.into_iter().flatten() {
                    if worker_cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Ok(visit) = duck_recipe::run_model(case, &genome, false) {
                        if worker_cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        let exited =
                            visit.progress.outcome == Some(engine_common::ClockDuckOutcome::Exited);
                        if !exited {
                            // First genuine failure/timeout on the active tier — ideal bottleneck replay.
                            let _ = tx.send((request_id, worker_key, Some(case)));
                            return;
                        }
                        if hardest
                            .as_ref()
                            .is_none_or(|(ticks, _)| visit.progress.tick > *ticks)
                        {
                            hardest = Some((visit.progress.tick, case));
                        }
                    }
                }
                if !worker_cancel.load(Ordering::Relaxed) {
                    let _ = tx.send((request_id, worker_key, hardest.map(|(_, c)| c)));
                }
            })
            .ok();
        if handle.is_some() {
            self.in_flight = Some(ChallengeJob {
                request_id,
                key,
                cancel,
                rx,
                handle,
            });
        }
    }

    pub fn poll(&mut self, expected: Option<&ChallengeKey>) -> bool {
        self.reap_finished();
        let Some(job) = &self.in_flight else {
            return false;
        };
        match job.rx.try_recv() {
            Ok((req_id, key, maybe_case)) => {
                let finished = self.in_flight.take().expect("in_flight job");
                let matches_req = req_id == finished.request_id;
                if let Some(handle) = finished.handle {
                    if handle.is_finished() {
                        let _ = handle.join();
                    } else {
                        self.retired.push(handle);
                    }
                }
                if matches_req && expected == Some(&key) {
                    if let Some(case) = maybe_case {
                        let changed = self
                            .cache
                            .as_ref()
                            .is_none_or(|(k, c)| k != &key || *c != case);
                        self.cache = Some((key, case));
                        return changed;
                    }
                }
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.cancel_in_flight();
                false
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PairedNav {
    /// Both comparison panes are converging toward the same absolute replay tick.
    Seek { target: u64 },
    /// `owner` (pane 0 or 1) is scanning forward from `origin_tick` to locate
    /// the next real timeline event; preserved across focus switches and
    /// reconciled back to `origin_tick` if Play or Step interrupts the search.
    EventSearch { owner: usize, origin_tick: u64 },
}

fn clear_empty_pane(w: &MainWindow, index: usize) {
    if index == 0 {
        w.set_duck_current_frame(Default::default());
        w.set_duck_current_outputs(Default::default());
        w.set_duck_current_id("Awaiting first visit".into());
        w.set_duck_current_details("First scored case pending".into());
    } else {
        w.set_duck_best_frame(Default::default());
        w.set_duck_best_outputs(Default::default());
        w.set_duck_best_id("Awaiting champion".into());
        w.set_duck_best_details("First completed generation pending".into());
    }
}

impl View {
    fn restore_comparison(&mut self, w: &MainWindow, compare: CompareMode) {
        self.paired_nav = None;
        let (return_mode, original) = compare.into_restore();
        w.set_training_preview_mode(return_mode);
        if w.get_duck_inspect() >= 0 {
            w.set_duck_inspect(return_mode - 1);
        }
        self.playing = original;
        for (i, slot) in self.playing.iter_mut().enumerate() {
            match slot {
                Some(player) => player.invalidate_display(),
                None => clear_empty_pane(w, i),
            }
        }
    }

    /// Reconciles an in-flight paired navigation before resuming playback or
    /// manual stepping so both panes always resume/step from a synchronized tick.
    fn reconcile_paired_navigation(&mut self, keep_existing_seek: bool) {
        let Some(nav) = self.paired_nav else {
            return;
        };
        match nav {
            PairedNav::EventSearch { origin_tick, .. } => {
                for p in self.playing.iter_mut().flatten() {
                    p.cancel_navigation();
                }
                let mut needs_seek = false;
                for p in self.playing.iter_mut().flatten() {
                    if p.current_tick() != origin_tick
                        && !(p.terminal() && p.current_tick() <= origin_tick)
                    {
                        p.request_seek(origin_tick);
                        if p.has_pending_navigation() {
                            needs_seek = true;
                        }
                    }
                }
                self.paired_nav = needs_seek.then_some(PairedNav::Seek {
                    target: origin_tick,
                });
            }
            PairedNav::Seek { .. } if keep_existing_seek => {
                // Keep converging toward the existing shared target while paused.
            }
            PairedNav::Seek { .. } => {
                for p in self.playing.iter_mut().flatten() {
                    p.cancel_navigation();
                }
                let reconcile = match (&self.playing[0], &self.playing[1]) {
                    (Some(a), Some(b)) => match (a.terminal(), b.terminal()) {
                        (false, false) => {
                            let (ta, tb) = (a.current_tick(), b.current_tick());
                            (ta != tb).then_some(ta.min(tb))
                        }
                        (true, false) => {
                            let (ta, tb) = (a.current_tick(), b.current_tick());
                            (tb < ta).then_some(tb)
                        }
                        (false, true) => {
                            let (ta, tb) = (a.current_tick(), b.current_tick());
                            (ta < tb).then_some(ta)
                        }
                        (true, true) => None,
                    },
                    _ => None,
                };
                if let Some(target) = reconcile {
                    let mut needs_seek = false;
                    for p in self.playing.iter_mut().flatten() {
                        if p.current_tick() != target {
                            p.request_seek(target);
                            if p.has_pending_navigation() {
                                needs_seek = true;
                            }
                        }
                    }
                    self.paired_nav = needs_seek.then_some(PairedNav::Seek { target });
                } else {
                    self.paired_nav = None;
                }
            }
        }
    }

    pub(super) fn end_comparison(&mut self, w: &MainWindow) {
        if let Some(compare) = self.compare.take() {
            self.restore_comparison(w, compare);
        }
        self.sync_compare_properties(w);
        if w.get_duck_inspect() < 0 {
            w.set_training_focus(if w.get_training_preview_mode() == 2 {
                5
            } else {
                4
            });
        } else if matches!(w.get_training_focus(), 18 | 24 | 25 | 27 | 28) {
            w.set_training_focus(12 + w.get_duck_action().clamp(0, 3));
        }
    }

    pub(super) fn sync_compare_properties(&self, w: &MainWindow) {
        w.set_duck_compare(self.compare.is_some());
        let (left_h, right_h, banner, mode_code, archive_label) = match &self.compare {
            None => {
                let right_heading = match self.best_lens {
                    BestLens::Random => match self.random_course {
                        Some(RandomCourse::Dry(case)) => {
                            format!("Random · {}", course_pattern_label(case.pattern()))
                        }
                        Some(RandomCourse::Swim(case)) => {
                            format!("Random · {}", case.kind.label())
                        }
                        None => self.best_lens.heading().into(),
                    },
                    BestLens::Swim => match self.swim_course {
                        Some(case) => format!("Swim · {}", case.kind.label()),
                        None => self.best_lens.heading().into(),
                    },
                    other => other.heading().into(),
                };
                (
                    "Latest replay".into(),
                    right_heading,
                    String::new(),
                    0,
                    String::new(),
                )
            }
            Some(CompareMode::BothDoors {
                target:
                    PlaybackTarget::LiveSwim {
                        label, generation, ..
                    },
                ..
            }) => (
                "Left bank".into(),
                "Right bank".into(),
                format!("{label} G{generation} · Same swim lesson from both banks"),
                1,
                String::new(),
            ),
            Some(CompareMode::BothDoors { .. }) => (
                "Left door".into(),
                "Right door".into(),
                "Champion · Synchronized left and right entrances".into(),
                1,
                String::new(),
            ),
            Some(CompareMode::VsScripted { generation, .. }) => (
                format!("Champion G{generation}"),
                "Scripted".into(),
                "Synchronized Champion vs. Scripted reference on the same course".into(),
                2,
                String::new(),
            ),
            Some(CompareMode::Archive {
                entries,
                index,
                current_gen,
                ..
            }) => {
                let arch_gen = entries[*index].generation;
                (
                    format!("Archive G{arch_gen}"),
                    format!("Current G{current_gen}"),
                    format!(
                        "Archive champion G{arch_gen} ({}/{}) vs. Current G{current_gen} on the same course",
                        index + 1,
                        entries.len()
                    ),
                    3,
                    format!("G{arch_gen} ({}/{})", index + 1, entries.len()),
                )
            }
            Some(CompareMode::ArchetypePair {
                left_heading,
                right_heading,
                ..
            }) => (
                left_heading.clone(),
                right_heading.clone(),
                format!("{left_heading} vs. {right_heading} on the same course"),
                4,
                String::new(),
            ),
        };
        w.set_duck_left_heading(left_h.into());
        w.set_duck_right_heading(right_h.into());
        w.set_duck_compare_banner(banner.into());
        w.set_duck_compare_mode(mode_code);
        w.set_duck_archive_label(archive_label.into());
        w.set_duck_best_lens_label(self.best_lens.label().into());
        w.set_duck_lesion_label(self.brain_lesion.short_label().into());
        w.set_duck_lesion_active(self.brain_lesion != C3Lesion::None);
    }

    pub(super) fn close_inspector(&mut self, w: &MainWindow) {
        if w.get_duck_inspect() >= 0 {
            w.set_training_preview_follow(self.follow_after_inspection);
        }
        self.inspect_active.store(false, Ordering::Relaxed);
        self.brain_lesion = C3Lesion::None;
        if let Some(compare) = self.compare.take() {
            self.restore_comparison(w, compare);
        }
        self.pinned = Default::default();
        self.pinned_live_best = None;
        self.paired_nav = None;
        self.pending_step = false;
        let index = i32::from(w.get_training_preview_mode() == 2);
        w.set_duck_inspect(-1);
        self.sync_compare_properties(w);
        w.set_training_focus(10 + index);
    }

    /// Loads an archetype or distinct pair clicked in the Insights panel into a
    /// side-by-side live replay comparison using the exact genomes retained in
    /// the analyzed snapshot (zero disk reads, immune to live retention pruning).
    pub(super) fn watch_insight_target(
        &mut self,
        w: &MainWindow,
        target: InsightWatch,
    ) -> Result<(), String> {
        let meta = match &target {
            InsightWatch::Single { meta, .. } | InsightWatch::DistinctPair { meta, .. } => meta,
        };
        if !self.id.is_empty() && meta.run_id != self.id {
            return Err("Insights snapshot belongs to a different run — click Refresh".into());
        }
        let case = meta.case;
        let snapshot_gen = meta.generation;
        if let Some(existing) = self.compare.take() {
            self.restore_comparison(w, existing);
        }
        let return_mode = w.get_training_preview_mode();
        let compare = match target {
            InsightWatch::Single {
                role,
                rank,
                genome,
                champion,
                ..
            } => {
                let (champ_gen, champ_genome) =
                    champion.ok_or("Analyzed snapshot has no champion to compare against")?;
                CompareMode::ArchetypePair {
                    left_heading: format!("{role} #{rank}"),
                    left_label: format!("{role} #{rank}"),
                    left_gen: snapshot_gen,
                    left_genome: genome,
                    right_heading: format!("Champion G{champ_gen}"),
                    right_label: "Champion".into(),
                    right_gen: champ_gen,
                    right_genome: champ_genome,
                    case,
                    return_mode,
                    original: std::mem::take(&mut self.playing),
                }
            }
            InsightWatch::DistinctPair {
                a_rank,
                a_genome,
                b_rank,
                b_genome,
                ..
            } => CompareMode::ArchetypePair {
                left_heading: format!("Distinct #{a_rank}"),
                left_label: format!("Member #{a_rank}"),
                left_gen: snapshot_gen,
                left_genome: a_genome,
                right_heading: format!("Distinct #{b_rank}"),
                right_label: format!("Member #{b_rank}"),
                right_gen: snapshot_gen,
                right_genome: b_genome,
                case,
                return_mode,
                original: std::mem::take(&mut self.playing),
            },
        };
        self.insights.open = false;
        self.insights.publish(w);
        w.set_duck_steering(false);
        self.compare = Some(compare);
        self.paired_nav = None;
        self.fraction = 0.;
        self.previous = Instant::now();
        // Display the watched member (left pane) immediately on compact screens
        // and place focus on its visible Compare rail button.
        w.set_training_preview_mode(1);
        w.set_training_focus(4);
        self.sync_compare_properties(w);
        self.play(w);
        Ok(())
    }

    fn current_champion_id(&self) -> Option<String> {
        self.pinned[1]
            .as_ref()
            .or(self.latest[1].as_ref())
            .map(|replay| replay.genome_id.clone())
    }

    pub(super) fn active_pattern(&self) -> CoursePattern {
        self.config.case_mix.first().copied().unwrap_or_else(|| {
            CoursePattern::from_task_tier(self.config.task, 0)
                .expect("every creature task has tier 0")
        })
    }

    pub(super) fn current_challenge_key(&self) -> Option<ChallengeKey> {
        let champion_id = self.current_champion_id()?;
        Some(ChallengeKey {
            run_id: self.id.clone(),
            champion_id,
            pattern: self.active_pattern(),
        })
    }

    fn load_current_champion(&self) -> Result<(u32, Arc<C3Genome>), String> {
        let source = self.source.as_ref().ok_or("Run source not available")?;
        if let Some(replay) = self.pinned[1].as_ref().or(self.latest[1].as_ref()) {
            let genome = match replay.live_genome() {
                Some(g) => g,
                None => source.read_genome(&replay.genome_id)?,
            };
            return Ok((replay.generation, genome));
        }
        let genome = source.read_champion()?;
        let gen_at = self.last_champion_gen.unwrap_or(self.completed);
        Ok((gen_at, genome))
    }

    fn cached_pane1_genome(&self, genome_id: &str) -> Option<Arc<C3Genome>> {
        if let Some(player) = self.playing[1].as_ref() {
            match player.target() {
                PlaybackTarget::LiveSwim {
                    genome_id: id,
                    genome: Some(genome),
                    ..
                } if id == genome_id => {
                    return Some(Arc::clone(genome));
                }
                PlaybackTarget::LiveGenome { genome, .. } if genome.id() == genome_id => {
                    return Some(Arc::clone(genome));
                }
                _ => {}
            }
        }
        self.pinned[1]
            .as_ref()
            .or(self.latest[1].as_ref())
            .filter(|r| r.genome_id == genome_id)
            .and_then(|r| r.live_genome())
    }

    /// Resolves a live swim target without blocking the UI thread on remote
    /// genome RPCs. When `prefer_live_champion` is true (`Swim` lens), prefers
    /// the dual-qualified `LiveChampion` with its qualification mask; when false
    /// (`Random` lens), always uses the current dry champion with the committed
    /// scored config's mask so dry and wet visits showcase the exact same brain.
    fn resolve_swim_target_with_label(
        &self,
        case: DuckSwimCase,
        label: &str,
        prefer_live_champion: bool,
    ) -> Result<(PlaybackTarget, bool), String> {
        let source = self.source.as_ref().ok_or("Run source not available")?;
        if prefer_live_champion
            && let Some(live) = self
                .last_swim
                .as_ref()
                .and_then(|s| s.live_champion.as_ref())
        {
            let cached = self.cached_pane1_genome(&live.genome);
            return Ok((
                PlaybackTarget::LiveSwim {
                    label: "Live champ".into(),
                    generation: live.generation,
                    source: Some(source.clone()),
                    genome_id: live.genome.clone(),
                    genome: cached,
                    case,
                    mask_water_map: live.context.mask_water_map,
                },
                case.entrance_right,
            ));
        }
        let mask_water_map = self
            .scored_config
            .as_ref()
            .unwrap_or(&self.config)
            .mask_water_map;
        if let Some(replay) = self.pinned[1].as_ref().or(self.latest[1].as_ref()) {
            let cached = self.cached_pane1_genome(&replay.genome_id);
            return Ok((
                PlaybackTarget::LiveSwim {
                    label: label.into(),
                    generation: replay.generation,
                    source: Some(source.clone()),
                    genome_id: replay.genome_id.clone(),
                    genome: cached,
                    case,
                    mask_water_map,
                },
                case.entrance_right,
            ));
        }
        let (gen_at, genome) = self.load_current_champion()?;
        let genome_id = genome.id().to_owned();
        Ok((
            PlaybackTarget::LiveSwim {
                label: label.into(),
                generation: gen_at,
                source: Some(source.clone()),
                genome_id,
                genome: Some(genome),
                case,
                mask_water_map,
            },
            case.entrance_right,
        ))
    }

    fn resolve_swim_target(&self, case: DuckSwimCase) -> Result<(PlaybackTarget, bool), String> {
        self.resolve_swim_target_with_label(case, "Swim", true)
    }

    /// Resolves either a dry or wet `Random` visit for the single current dry
    /// champion, keeping brain identity and committed `mask_water_map` uniform.
    fn resolve_random_target(
        &self,
        course: RandomCourse,
    ) -> Result<(PlaybackTarget, bool), String> {
        match course {
            RandomCourse::Dry(case) => {
                let (champ_gen, champ_genome) = self.load_current_champion()?;
                Ok((
                    PlaybackTarget::LiveGenome {
                        label: "Random".into(),
                        generation: champ_gen,
                        genome: champ_genome,
                        case,
                    },
                    case.entrance_right(),
                ))
            }
            RandomCourse::Swim(case) => self.resolve_swim_target_with_label(case, "Random", false),
        }
    }

    fn save_inspected_brain_to_library(&mut self, w: &MainWindow) -> Result<String, String> {
        let source = self.source.as_ref().ok_or("Run source not available")?;
        let inspected_idx = usize::try_from(w.get_duck_inspect()).ok();
        let committed_mask = self
            .scored_config
            .as_ref()
            .unwrap_or(&self.config)
            .mask_water_map;
        let (generation, genome, mask_water_map) = if let Some(PlaybackTarget::LiveSwim {
            generation,
            source: target_source,
            genome_id,
            genome,
            mask_water_map,
            ..
        }) =
            inspected_idx.and_then(|i| self.playing.get(i)?.as_ref().map(Playback::target))
        {
            let g = match genome {
                Some(g) => Arc::clone(g),
                None => target_source
                    .as_ref()
                    .unwrap_or(source)
                    .read_genome(genome_id)?,
            };
            (*generation, g, *mask_water_map)
        } else if inspected_idx == Some(0)
            && self.compare.is_none()
            && let Some(replay) = self.pinned[0].as_ref().or(self.latest[0].as_ref())
        {
            let g = match replay.live_genome() {
                Some(g) => g,
                None => source.read_genome(&replay.genome_id)?,
            };
            (replay.generation, g, committed_mask)
        } else {
            let (generation, genome) = self.load_current_champion()?;
            (generation, genome, committed_mask)
        };
        let task = self.config.task;
        let run_id = (!self.id.is_empty()).then(|| self.id.clone());
        let name = format!("{} G{generation}", task.label());
        let training_root = self.local_root.parent().unwrap_or(&self.local_root);
        let lib_dir = creature_brains::library_dir(training_root);
        let entry = creature_brains::save_unique(
            &lib_dir,
            CreatureBrainOrigin {
                name,
                task,
                source_run_id: run_id,
                generation: Some(generation),
                recipe: Some(creature_task::recipe_id(task).to_owned()),
                notes: None,
                mask_water_map,
            },
            (*genome).clone(),
        )
        .map_err(|e| e.to_string())?;
        Ok(entry.slug)
    }

    pub(super) fn roll_random_course(&mut self) -> RandomCourse {
        self.random_seq = self.random_seq.wrapping_add(1);
        let seed = splitmix64(self.random_salt ^ self.random_seq);
        let entrance_right = self.random_seq.is_multiple_of(2);
        // On runs with swimming actively enabled in the committed configuration,
        // showcase 2/3 dry active-tier courses and 1/3 wet lessons using the
        // run's configured lesson distribution. Across every 6-visit cycle,
        // both dry (2L/2R) and swim (1L/1R) stay mirrored.
        let active_cfg = self.scored_config.as_ref().unwrap_or(&self.config);
        let showcase_bank_exit = if active_cfg.swim_paired_bank_exit {
            0.30
        } else {
            active_cfg.swim_bank_exit_fraction
        };
        let showcase_pool_dive = active_cfg.swim_pool_dive_fraction.min(
            ((1.0 - showcase_bank_exit - active_cfg.swim_bank_return_fraction) * 0.75).max(0.0),
        );
        let course = if self.active_swim_enabled() && self.random_seq.is_multiple_of(3) {
            let pair = DuckSwimCase::pair_for_seed_with_lessons(
                seed,
                showcase_bank_exit,
                active_cfg.swim_bank_return_fraction,
                showcase_pool_dive,
            );
            RandomCourse::Swim(pair[usize::from(entrance_right)])
        } else {
            RandomCourse::Dry(creature_task::seeded_case(
                seed,
                self.active_pattern(),
                entrance_right,
            ))
        };
        self.random_course = Some(course);
        course
    }

    pub(super) fn roll_swim_course(&mut self) -> DuckSwimCase {
        self.swim_seq = self.swim_seq.wrapping_add(1);
        let seed = splitmix64(self.random_salt ^ 0x5357_494D_0000_0000 ^ self.swim_seq);
        let active_cfg = self.scored_config.as_ref().unwrap_or(&self.config);
        let showcase_bank_exit = if active_cfg.swim_paired_bank_exit {
            0.30
        } else {
            active_cfg.swim_bank_exit_fraction
        };
        let showcase_pool_dive = active_cfg.swim_pool_dive_fraction.min(
            ((1.0 - showcase_bank_exit - active_cfg.swim_bank_return_fraction) * 0.75).max(0.0),
        );
        let pair = DuckSwimCase::pair_for_seed_with_lessons(
            seed,
            showcase_bank_exit,
            active_cfg.swim_bank_return_fraction,
            showcase_pool_dive,
        );
        let case = pair[usize::from(self.swim_seq.is_multiple_of(2))];
        self.swim_course = Some(case);
        case
    }

    pub(super) fn advance_random_course(&mut self, w: &MainWindow) {
        self.pinned_live_best = None;
        self.pending_challenge_adopt = false;
        if self.best_lens == BestLens::Swim {
            self.roll_swim_course();
        } else {
            self.best_lens = BestLens::Random;
            self.roll_random_course();
        }
        if self.compare.is_none() {
            self.playing[1] = None;
        }
        if w.get_duck_result() {
            if w.get_training_preview_speed() == 3 {
                set_speed(w, self.resume_speed);
            }
            w.set_duck_review_playing(true);
        } else if w.get_training_preview_speed() == 3 {
            set_speed(w, self.resume_speed);
        }
        self.fraction = 0.;
        self.previous = Instant::now();
        self.sync_compare_properties(w);
    }

    pub(super) fn refresh_challenge_case(&mut self) {
        let Ok((_, genome)) = self.load_current_champion() else {
            return;
        };
        let key = ChallengeKey {
            run_id: self.id.clone(),
            champion_id: genome.id().to_owned(),
            pattern: self.active_pattern(),
        };
        self.challenge.request(key, genome);
    }

    pub(super) fn poll_challenge_case(&mut self) -> bool {
        let expected = self.current_challenge_key();
        self.challenge.poll(expected.as_ref())
    }

    fn active_comparison_case(&self) -> CreatureCase {
        if self.best_lens == BestLens::Random
            && let Some(RandomCourse::Dry(case)) = self.random_course
        {
            return case;
        }
        if let Some(key) = self.current_challenge_key()
            && let Some(case) = self.challenge.cached(&key)
        {
            return case;
        }
        if let Some(latest) = self.latest[0].as_ref() {
            return latest.case;
        }
        if let Some(best) = self.pinned[1].as_ref().or(self.latest[1].as_ref()) {
            return best.case;
        }
        let pattern = self.active_pattern();
        creature_task::qualification_cases(self.config.task, 1, 1, &[pattern])[0][0]
    }

    pub(super) fn scrub(&mut self, w: &MainWindow, fraction: f32) {
        let frac = f64::from(fraction.clamp(0.0, 1.0));
        let selected = usize::from(w.get_training_preview_mode() == 2);
        let focused = usize::try_from(w.get_duck_inspect()).ok();
        let watch = focused.unwrap_or(selected);
        let total = self.playing[watch]
            .as_ref()
            .map_or(0, Playback::total_ticks);
        if total == 0 {
            return;
        }
        let target = (frac * total as f64).round() as u64;
        // Pause playback so scrubbing lands stably on the chosen frame.
        if w.get_duck_result() {
            w.set_duck_review_playing(false);
        } else if w.get_training_preview_speed() != 3 {
            self.resume_speed = w.get_training_preview_speed();
            set_speed(w, 3);
        }
        self.pending_step = false;
        if self.compare.is_some() {
            self.paired_nav = Some(PairedNav::Seek { target });
            for p in self.playing.iter_mut().flatten() {
                p.request_seek(target);
            }
        } else if let Some(p) = &mut self.playing[watch] {
            p.request_seek(target);
        }
        self.play(w);
    }

    pub(super) fn brain_command(&mut self, w: &MainWindow, id: &str) -> Result<(), String> {
        for player in self.playing.iter_mut().flatten() {
            player.shown_inspection = None;
        }
        match id {
            "training.duck.brain.current"
            | "training.preview.current"
            | "training.duck.brain.best"
            | "training.preview.best" => {
                let mut index = i32::from(id.ends_with(".best"));
                if matches!(self.compare, Some(CompareMode::VsScripted { .. })) {
                    // Scripted reference has no neural brain; always inspect Champion.
                    index = 0;
                }
                if id.starts_with("training.duck.brain.") && w.get_duck_inspect() == index {
                    self.brain_save_notice = None;
                    self.close_inspector(w);
                    return Ok(());
                }
                if w.get_duck_inspect() < 0 {
                    let selected = usize::from(w.get_training_preview_mode() == 2);
                    // Preserve the exact displayed live Challenge/Random target across
                    // inspection so generation/curriculum transitions never replace it.
                    self.pinned_live_best = if self.best_lens.is_live() {
                        self.playing[1]
                            .as_ref()
                            .map(|p| (p.target().clone(), p.entrance_right()))
                    } else {
                        None
                    };
                    self.pinned = std::array::from_fn(|i| {
                        if i == 1 && self.pinned_live_best.is_some() {
                            return None;
                        }
                        self.playing[i]
                            .as_ref()
                            .filter(|_| i == selected || !w.get_training_preview_follow())
                            .and_then(|p| p.source.clone())
                            .or_else(|| self.latest[i].clone())
                    });
                    self.follow_after_inspection = w.get_training_preview_follow();
                    self.pending_challenge_adopt = false;
                    w.set_training_preview_follow(false);
                }
                self.inspect_active.store(true, Ordering::Relaxed);
                w.set_duck_inspect(index);
                w.set_training_preview_mode(index + 1);
                w.set_training_focus(12 + w.get_duck_action());
            }
            "training.duck.brain.close" => {
                self.brain_save_notice = None;
                self.close_inspector(w);
            }
            "training.duck.brain.save" => {
                let slug = self.save_inspected_brain_to_library(w)?;
                self.brain_save_notice = Some(format!("Saved: {slug}"));
                for p in self.playing.iter_mut().flatten() {
                    p.shown_inspection = None;
                }
            }
            "training.duck.brain.lesion" => {
                self.brain_save_notice = None;
                self.brain_lesion = self.brain_lesion.next();
                if let Ok(idx) = usize::try_from(w.get_duck_inspect())
                    && idx < self.playing.len()
                {
                    self.playing[idx] = None;
                }
                if self.compare.is_some() {
                    // Keep the paired reference replay synchronized from tick 0
                    // so divergence from the lesioned duck is directly visible.
                    for p in self.playing.iter_mut().flatten() {
                        p.reset();
                    }
                    self.paired_nav = None;
                }
                self.pending_step = false;
                self.fraction = 0.;
                self.previous = Instant::now();
                self.sync_compare_properties(w);
            }
            "training.duck.brain.compare" => {
                if self.compare.is_some() {
                    self.end_comparison(w);
                } else {
                    let target = match self.playing[1].as_ref().map(Playback::target) {
                        Some(target @ PlaybackTarget::LiveSwim { .. }) => target.clone(),
                        _ => PlaybackTarget::Recorded {
                            replay: self.pinned[1]
                                .as_ref()
                                .or(self.latest[1].as_ref())
                                .cloned()
                                .ok_or("Waiting for a scored champion")?,
                            source: self.source.clone().ok_or("Run source not available")?,
                        },
                    };
                    self.compare = Some(CompareMode::BothDoors {
                        target,
                        return_mode: w.get_training_preview_mode(),
                        original: std::mem::take(&mut self.playing),
                    });
                }
                self.fraction = 0.;
                self.previous = Instant::now();
                self.sync_compare_properties(w);
            }
            "training.duck.brain.vs_scripted" => {
                if matches!(self.compare, Some(CompareMode::VsScripted { .. })) {
                    self.end_comparison(w);
                } else {
                    if let Some(existing) = self.compare.take() {
                        self.restore_comparison(w, existing);
                    }
                    let (generation, genome) = self.load_current_champion()?;
                    let case = self.active_comparison_case();
                    self.compare = Some(CompareMode::VsScripted {
                        label: "Champion".into(),
                        generation,
                        genome,
                        case,
                        return_mode: w.get_training_preview_mode(),
                        original: std::mem::take(&mut self.playing),
                    });
                    // Keep Brain Inspector focused on the neural Champion (left pane), not Scripted.
                    if w.get_duck_inspect() >= 0 {
                        w.set_duck_inspect(0);
                    }
                    w.set_training_preview_mode(1);
                }
                self.fraction = 0.;
                self.previous = Instant::now();
                self.sync_compare_properties(w);
            }
            "training.duck.brain.archive" => {
                if matches!(self.compare, Some(CompareMode::Archive { .. })) {
                    self.end_comparison(w);
                } else {
                    if let Some(existing) = self.compare.take() {
                        self.restore_comparison(w, existing);
                    }
                    let source = self.source.as_ref().ok_or("Run source not available")?;
                    // Read metadata only (~0.3 ms local or one small RPC remote) and
                    // load each selected archived genome asynchronously on its worker.
                    let entries = source.read_archive_entries()?;
                    if entries.is_empty() {
                        return Err("No archived champions saved yet".into());
                    }
                    let (current_gen, current_champ) = self.load_current_champion()?;
                    let case = self.active_comparison_case();
                    self.compare = Some(CompareMode::Archive {
                        entries,
                        index: 0,
                        current_gen,
                        current_champ,
                        case,
                        return_mode: w.get_training_preview_mode(),
                        original: std::mem::take(&mut self.playing),
                    });
                }
                self.fraction = 0.;
                self.previous = Instant::now();
                self.sync_compare_properties(w);
            }
            "training.duck.brain.archive_prev" | "training.duck.brain.archive_next" => {
                let delta: isize = if id.ends_with("_prev") { -1 } else { 1 };
                if let Some(CompareMode::Archive { entries, index, .. }) = &mut self.compare
                    && !entries.is_empty()
                {
                    let len = entries.len() as isize;
                    *index = (*index as isize + delta).rem_euclid(len) as usize;
                    // Reset both panes so the new archive champion starts synchronized with current.
                    self.playing = Default::default();
                    self.paired_nav = None;
                    self.fraction = 0.;
                    self.previous = Instant::now();
                }
                self.sync_compare_properties(w);
            }
            "training.duck.brain.step_back" => {
                self.pending_step = false;
                if w.get_duck_result() {
                    w.set_duck_review_playing(false);
                } else if w.get_training_preview_speed() != 3 {
                    self.resume_speed = w.get_training_preview_speed();
                    set_speed(w, 3);
                }
                let selected = usize::from(w.get_training_preview_mode() == 2);
                let watch = usize::try_from(w.get_duck_inspect())
                    .ok()
                    .unwrap_or(selected);
                let target = self.playing[watch]
                    .as_ref()
                    .map_or(0, |p| p.current_tick().saturating_sub(10));
                if self.compare.is_some() {
                    self.paired_nav = Some(PairedNav::Seek { target });
                    for p in self.playing.iter_mut().flatten() {
                        p.request_seek(target);
                    }
                } else if let Some(p) = &mut self.playing[watch] {
                    p.request_seek(target);
                }
            }
            "training.duck.brain.next_event" => {
                self.pending_step = false;
                if w.get_duck_result() {
                    w.set_duck_review_playing(false);
                } else if w.get_training_preview_speed() != 3 {
                    self.resume_speed = w.get_training_preview_speed();
                    set_speed(w, 3);
                }
                let selected = usize::from(w.get_training_preview_mode() == 2);
                let watch = usize::try_from(w.get_duck_inspect())
                    .ok()
                    .unwrap_or(selected);
                let origin_tick = if self.compare.is_some() {
                    match self.paired_nav {
                        Some(PairedNav::EventSearch { origin_tick, .. }) => origin_tick,
                        _ => self
                            .playing
                            .iter()
                            .flatten()
                            .map(Playback::current_tick)
                            .max()
                            .unwrap_or(0),
                    }
                } else {
                    self.playing[watch]
                        .as_ref()
                        .map_or(0, Playback::current_tick)
                };
                if self.compare.is_some()
                    && let Some(other) = &mut self.playing[1 - watch]
                {
                    other.cancel_navigation();
                }
                let resolved = self.playing[watch]
                    .as_mut()
                    .and_then(Playback::request_next_event);
                if self.compare.is_some() {
                    if let Some(dest) = resolved {
                        self.paired_nav = Some(PairedNav::Seek { target: dest });
                        if let Some(other) = &mut self.playing[1 - watch] {
                            other.request_seek(dest);
                        }
                    } else if self.playing[watch]
                        .as_ref()
                        .is_some_and(Playback::has_pending_navigation)
                    {
                        self.paired_nav = Some(PairedNav::EventSearch {
                            owner: watch,
                            origin_tick,
                        });
                    } else {
                        self.paired_nav = None;
                    }
                }
            }
            "training.duck.brain.pause" | "training.duck.replay.toggle" => {
                self.pending_step = false;
                let speed = w.get_training_preview_speed();
                let resuming = if w.get_duck_result() {
                    w.get_duck_replay_paused()
                } else {
                    speed == 3
                };
                if self.compare.is_some() {
                    self.reconcile_paired_navigation(!resuming);
                } else if resuming {
                    for p in self.playing.iter_mut().flatten() {
                        p.cancel_navigation();
                    }
                }
                if w.get_duck_result() {
                    let play = w.get_duck_replay_paused();
                    if play && self.paired_nav.is_none() && self.visible_replays_finished(w) {
                        let selected = usize::from(w.get_training_preview_mode() == 2);
                        let resolved_live_best = match self.best_lens {
                            BestLens::Challenge => self
                                .current_challenge_key()
                                .and_then(|key| self.challenge.cached(&key))
                                .and_then(|case| {
                                    let (gen_at, genome) = self.load_current_champion().ok()?;
                                    Some((
                                        PlaybackTarget::LiveGenome {
                                            label: "Challenge".into(),
                                            generation: gen_at,
                                            genome,
                                            case,
                                        },
                                        case.entrance_right(),
                                    ))
                                }),
                            BestLens::Random => self
                                .random_course
                                .and_then(|course| self.resolve_random_target(course).ok()),
                            BestLens::Swim => self
                                .swim_course
                                .and_then(|case| self.resolve_swim_target(case).ok()),
                            BestLens::Best => None,
                        };
                        for (i, slot) in self.playing.iter_mut().enumerate() {
                            let Some(player) = slot else { continue };
                            let newer = if !w.get_training_preview_follow() {
                                false
                            } else if i == 1 && self.best_lens.is_live() {
                                let pane_lesion = if w.get_duck_inspect() == 1 {
                                    self.brain_lesion
                                } else {
                                    C3Lesion::None
                                };
                                resolved_live_best.as_ref().is_some_and(|(target, side)| {
                                    !player.matches_target(target, *side, pane_lesion)
                                })
                            } else {
                                self.latest[i].as_ref().is_some_and(|r| !player.matches(r))
                            };
                            if self.compare.is_some() || (i == selected && !newer) {
                                player.reset();
                            }
                        }
                    }
                    if play && speed == 3 {
                        set_speed(w, self.resume_speed);
                    }
                    w.set_duck_review_playing(play);
                    self.previous = Instant::now();
                } else if speed == 3 {
                    set_speed(w, self.resume_speed);
                } else {
                    self.resume_speed = speed;
                    set_speed(w, 3);
                }
            }
            "training.duck.brain.step" => {
                if self.compare.is_some() {
                    self.reconcile_paired_navigation(false);
                } else {
                    for p in self.playing.iter_mut().flatten() {
                        p.cancel_navigation();
                    }
                }
                if w.get_duck_result() {
                    w.set_duck_review_playing(false);
                } else {
                    if w.get_training_preview_speed() != 3 {
                        self.resume_speed = w.get_training_preview_speed();
                    }
                    set_speed(w, 3);
                }
                self.pending_step = true;
            }
            name => {
                let index = ["move", "jump", "run", "dive"]
                    .iter()
                    .position(|&action| name.strip_prefix("training.duck.brain.") == Some(action))
                    .ok_or("Unknown brain control")?;
                w.set_duck_action(index as i32);
                w.set_training_focus(12 + index as i32);
            }
        }
        Ok(())
    }

    fn visible_replays_finished(&self, w: &MainWindow) -> bool {
        let selected = usize::from(w.get_training_preview_mode() == 2);
        self.playing
            .iter()
            .enumerate()
            .filter(|(i, _)| self.compare.is_some() || *i == selected)
            .all(|(_, p)| p.as_ref().is_some_and(Playback::terminal))
    }

    pub(super) fn play(&mut self, w: &MainWindow) {
        let now = Instant::now();
        let elapsed = now
            .duration_since(self.previous)
            .min(Duration::from_millis(250));
        self.previous = now;
        if !w.get_training_visible()
            || w.get_training_setup()
            || w.get_duck_steering()
            || self.insights.open
            || w.get_training_history()
        {
            return;
        }
        let follow = w.get_training_preview_follow();
        if self.last_follow && !follow {
            // Operator explicitly pinned playback; freeze any currently shown Challenge replay.
            self.pending_challenge_adopt = false;
        }
        self.last_follow = follow;
        if self.best_lens == BestLens::Challenge
            && self.compare.is_none()
            && (follow || self.pending_challenge_adopt)
            && let Some(key) = self.current_challenge_key()
            && self.challenge.needs_request(&key)
        {
            self.refresh_challenge_case();
        }
        if self.best_lens == BestLens::Random
            && self.compare.is_none()
            && self.pinned_live_best.is_none()
            && (self.random_course.is_none()
                || (follow
                    && self.random_course.is_some_and(|c| match c {
                        RandomCourse::Dry(case) => case.pattern() != self.active_pattern(),
                        RandomCourse::Swim(_) => !self.active_swim_enabled(),
                    })))
        {
            self.roll_random_course();
            self.sync_compare_properties(w);
        }
        if self.best_lens == BestLens::Swim
            && self.compare.is_none()
            && self.pinned_live_best.is_none()
            && self.swim_course.is_none()
        {
            self.roll_swim_course();
            self.sync_compare_properties(w);
        }
        let Some(run_source) = &self.source else {
            return;
        };
        let wide = w.get_duck_wide();
        let selected = usize::from(w.get_training_preview_mode() == 2);
        let focused = usize::try_from(w.get_duck_inspect()).ok();
        let width = w.get_duck_replay_width().clamp(1, 1200) as u32;
        let height = w.get_duck_replay_height().max(1) as u32;
        let paired = self.compare.is_some();
        let visible = [
            wide && paired || selected == 0,
            wide && paired || selected == 1,
        ];

        // Resolve desired PlaybackTarget for each visible pane.
        let targets: [Option<(PlaybackTarget, bool)>; 2] = if let Some(compare) = &self.compare {
            match compare {
                CompareMode::BothDoors { target, .. } => {
                    [false, true].map(|side| Some((target.clone(), side)))
                }
                CompareMode::VsScripted {
                    label,
                    generation,
                    genome,
                    case,
                    ..
                } => [
                    Some((
                        PlaybackTarget::LiveGenome {
                            label: label.clone(),
                            generation: *generation,
                            genome: Arc::clone(genome),
                            case: *case,
                        },
                        case.entrance_right(),
                    )),
                    Some((
                        PlaybackTarget::Scripted { case: *case },
                        case.entrance_right(),
                    )),
                ],
                CompareMode::Archive {
                    entries,
                    index,
                    current_gen,
                    current_champ,
                    case,
                    ..
                } => {
                    let arch = &entries[*index];
                    [
                        Some((
                            PlaybackTarget::ArchiveGenome {
                                label: "Archive".into(),
                                generation: arch.generation,
                                source: run_source.clone(),
                                genome_id: arch.genome.clone(),
                                case: *case,
                            },
                            case.entrance_right(),
                        )),
                        Some((
                            PlaybackTarget::LiveGenome {
                                label: "Current".into(),
                                generation: *current_gen,
                                genome: Arc::clone(current_champ),
                                case: *case,
                            },
                            case.entrance_right(),
                        )),
                    ]
                }
                CompareMode::ArchetypePair {
                    left_label,
                    left_gen,
                    left_genome,
                    right_label,
                    right_gen,
                    right_genome,
                    case,
                    ..
                } => [
                    Some((
                        PlaybackTarget::LiveGenome {
                            label: left_label.clone(),
                            generation: *left_gen,
                            genome: Arc::clone(left_genome),
                            case: *case,
                        },
                        case.entrance_right(),
                    )),
                    Some((
                        PlaybackTarget::LiveGenome {
                            label: right_label.clone(),
                            generation: *right_gen,
                            genome: Arc::clone(right_genome),
                            case: *case,
                        },
                        case.entrance_right(),
                    )),
                ],
            }
        } else {
            let mut resolved = [None, None];
            for (i, out) in resolved.iter_mut().enumerate() {
                if !visible[i] {
                    continue;
                }
                if focused.is_some()
                    && self.pinned[i].is_none()
                    && !(i == 1 && self.pinned_live_best.is_some())
                {
                    self.pinned[i] = self.latest[i].clone();
                }
                if i == 1 && self.best_lens == BestLens::Challenge {
                    // Preserve an inspected Challenge target verbatim across curriculum/generation updates.
                    if let Some((target, side)) = &self.pinned_live_best {
                        *out = Some((target.clone(), *side));
                        continue;
                    }
                    // Use the cached Challenge course for the current (run, champion, pattern).
                    // Never substitute a changing Latest visit while a Challenge search is pending.
                    if let Some(key) = self.current_challenge_key()
                        && let Some(case) = self.challenge.cached(&key)
                        && let Ok((champ_gen, champ_genome)) = self.load_current_champion()
                    {
                        *out = Some((
                            PlaybackTarget::LiveGenome {
                                label: "Challenge".into(),
                                generation: champ_gen,
                                genome: champ_genome,
                                case,
                            },
                            case.entrance_right(),
                        ));
                    } else if self.playing[1].is_none()
                        && let Some(replay) = self.pinned[1].as_ref().or(self.latest[1].as_ref())
                    {
                        // Only fall back to Best when pane 1 is completely empty while the first search runs.
                        *out = Some((
                            PlaybackTarget::Recorded {
                                replay: Arc::clone(replay),
                                source: run_source.clone(),
                            },
                            replay.case.entrance_right(),
                        ));
                    }
                    continue;
                }
                if i == 1 && self.best_lens == BestLens::Random {
                    if let Some((target, side)) = &self.pinned_live_best {
                        *out = Some((target.clone(), *side));
                        continue;
                    }
                    if let Some(course) = self.random_course
                        && (self.active_swim_enabled() || matches!(course, RandomCourse::Dry(_)))
                        && let Ok(resolved_random) = self.resolve_random_target(course)
                    {
                        *out = Some(resolved_random);
                    } else if self.playing[1].is_none()
                        && let Some(replay) = self.pinned[1].as_ref().or(self.latest[1].as_ref())
                    {
                        *out = Some((
                            PlaybackTarget::Recorded {
                                replay: Arc::clone(replay),
                                source: run_source.clone(),
                            },
                            replay.case.entrance_right(),
                        ));
                    }
                    continue;
                }
                if i == 1 && self.best_lens == BestLens::Swim {
                    if let Some((target, side)) = &self.pinned_live_best {
                        *out = Some((target.clone(), *side));
                        continue;
                    }
                    if let Some(case) = self.swim_course
                        && let Ok(resolved_swim) = self.resolve_swim_target(case)
                    {
                        *out = Some(resolved_swim);
                    } else if self.playing[1].is_none()
                        && let Some(replay) = self.pinned[1].as_ref().or(self.latest[1].as_ref())
                    {
                        *out = Some((
                            PlaybackTarget::Recorded {
                                replay: Arc::clone(replay),
                                source: run_source.clone(),
                            },
                            replay.case.entrance_right(),
                        ));
                    }
                    continue;
                }
                if let Some(replay) = self.pinned[i].as_ref().or(self.latest[i].as_ref()) {
                    *out = Some((
                        PlaybackTarget::Recorded {
                            replay: Arc::clone(replay),
                            source: run_source.clone(),
                        },
                        replay.case.entrance_right(),
                    ));
                }
            }
            resolved
        };

        for (i, slot) in self.playing.iter_mut().enumerate() {
            if !visible[i] && !paired {
                continue;
            }
            let Some((target, side)) = &targets[i] else {
                continue;
            };
            // Let a Latest visit finish even when workers score faster than playback.
            let adopt_challenge = !paired
                && i == 1
                && self.best_lens == BestLens::Challenge
                && self.pending_challenge_adopt;
            let pane_lesion = if focused == Some(i) {
                self.brain_lesion
            } else {
                C3Lesion::None
            };
            let replace = slot.as_ref().is_none_or(|p| {
                let can_follow = w.get_training_preview_follow()
                    && (i == 1 || (p.terminal() && !w.get_duck_replay_paused()));
                let pinned_recorded =
                    self.pinned[i].is_some() && !(i == 1 && self.best_lens.is_live());
                let lesion_changed = p.lesion() != pane_lesion;
                lesion_changed
                    || (!p.matches_target(target, *side, pane_lesion)
                        && (paired || adopt_challenge || pinned_recorded || can_follow))
            });
            if replace {
                let is_challenge_live = matches!(target, PlaybackTarget::LiveGenome { label, .. } if label == "Challenge");
                let created = match target {
                    PlaybackTarget::Recorded { replay, source } => Playback::new(
                        Arc::clone(replay),
                        *side,
                        source.clone(),
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                    ),
                    PlaybackTarget::LiveGenome {
                        label,
                        generation,
                        genome,
                        case,
                    } => Playback::new_live(
                        label.clone(),
                        *generation,
                        Arc::clone(genome),
                        *case,
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                    ),
                    PlaybackTarget::LiveSwim {
                        label,
                        generation,
                        source,
                        genome_id,
                        genome,
                        case,
                        mask_water_map,
                    } => Playback::new_swim_with_source(
                        label.clone(),
                        *generation,
                        source.clone(),
                        genome_id.clone(),
                        genome.clone(),
                        DuckSwimCase {
                            entrance_right: *side,
                            ..*case
                        },
                        *mask_water_map,
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                    ),
                    PlaybackTarget::ArchiveGenome {
                        label,
                        generation,
                        source,
                        genome_id,
                        case,
                    } => Playback::new_archive(
                        label.clone(),
                        *generation,
                        source.clone(),
                        genome_id.clone(),
                        *case,
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                    ),
                    PlaybackTarget::Scripted { case } => Playback::new_scripted(*case),
                };
                match created {
                    Ok(player) => {
                        *slot = Some(player);
                        if i == 1 && is_challenge_live {
                            self.pending_challenge_adopt = false;
                        }
                    }
                    Err(e) => {
                        w.set_training_error(e.into());
                        continue;
                    }
                }
            }
        }

        if focused.is_some_and(|i| self.playing[i].is_none()) {
            w.set_duck_inspect_status("Waiting for a scored visit".into());
            w.set_duck_units(Default::default());
            w.set_duck_memory_units(Default::default());
            w.set_duck_memory_gates(Default::default());
            w.set_duck_memory_summary(
                format!("{} memory", spacewars_ai::c3::RECURRENT_UNITS).into(),
            );
            w.set_duck_signal(Default::default());
            w.set_duck_polar(Default::default());
            w.set_duck_drivers(Default::default());
            w.set_duck_timeline_fraction(0.0);
            w.set_duck_timeline_label("".into());
            w.set_duck_timeline_pins(Default::default());
        }

        for p in self.playing.iter_mut().flatten() {
            let _ = p.poll_attribution();
        }

        let nav_watch = focused.unwrap_or(selected);
        let mut nav_active = if paired {
            self.paired_nav.is_some()
                || self
                    .playing
                    .iter()
                    .any(|p| p.as_ref().is_some_and(Playback::has_pending_navigation))
        } else {
            self.playing[nav_watch]
                .as_ref()
                .is_some_and(Playback::has_pending_navigation)
        };

        if nav_active {
            // Pending scrubs / future-event jumps advance in bounded chunks even
            // while paused so they always converge on the exact destination tick.
            self.fraction = 0.;
            if paired {
                match self.paired_nav {
                    Some(PairedNav::EventSearch { owner, origin_tick }) => {
                        let resolved = self.playing[owner]
                            .as_mut()
                            .and_then(|p| p.advance_navigation_budget(SEEK_TICKS_PER_POLL));
                        if let Some(dest) = resolved {
                            self.paired_nav = Some(PairedNav::Seek { target: dest });
                            if let Some(other) = &mut self.playing[1 - owner] {
                                other.request_seek(dest);
                            }
                        } else if !self.playing[owner]
                            .as_ref()
                            .is_some_and(Playback::has_pending_navigation)
                        {
                            // Event search terminated without finding a target; reconcile back.
                            self.paired_nav = Some(PairedNav::Seek {
                                target: origin_tick,
                            });
                            for p in self.playing.iter_mut().flatten() {
                                if p.current_tick() != origin_tick
                                    && !(p.terminal() && p.current_tick() <= origin_tick)
                                {
                                    p.request_seek(origin_tick);
                                }
                            }
                        }
                    }
                    Some(PairedNav::Seek { .. }) | None => {
                        for p in self.playing.iter_mut().flatten() {
                            let _ = p.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                        }
                    }
                }
                let still_moving = self
                    .playing
                    .iter()
                    .any(|p| p.as_ref().is_some_and(Playback::has_pending_navigation));
                if !still_moving {
                    self.paired_nav = None;
                    nav_active = false;
                }
            } else if let Some(p) = &mut self.playing[nav_watch] {
                let _ = p.advance_navigation_budget(SEEK_TICKS_PER_POLL);
                nav_active = p.has_pending_navigation();
            }
        }
        if !nav_active {
            let speed = if w.get_duck_replay_paused() {
                0.
            } else {
                crate::training_preview::speed(w.get_training_preview_speed())
            };
            let manual = self.pending_step;
            let pair_done = paired
                && self
                    .playing
                    .iter()
                    .all(|p| p.as_ref().is_some_and(Playback::terminal));
            let mut advance_random = false;
            let mut advance_swim = false;
            for (i, player) in self.playing.iter_mut().enumerate() {
                let Some(player) = player else {
                    continue;
                };
                let waiting_for_visit = !paired
                    && i == 0
                    && w.get_training_preview_follow()
                    && self.state != State::Watching;
                if (paired && pair_done || !paired && visible[i] && player.terminal())
                    && (manual || (speed > 0. && !w.get_duck_result() && !waiting_for_visit))
                {
                    player.terminal_time += elapsed;
                    if manual || player.terminal_time >= Duration::from_secs(2) {
                        if !paired
                            && !manual
                            && i == 1
                            && self.best_lens == BestLens::Random
                            && w.get_training_preview_follow()
                            && focused.is_none()
                        {
                            advance_random = true;
                        } else if !paired
                            && !manual
                            && i == 1
                            && self.best_lens == BestLens::Swim
                            && w.get_training_preview_follow()
                            && focused.is_none()
                        {
                            advance_swim = true;
                        } else {
                            player.reset();
                        }
                    }
                }
            }
            if advance_random {
                let course = self.roll_random_course();
                let next_player = match self.resolve_random_target(course) {
                    Ok((
                        PlaybackTarget::LiveGenome {
                            label,
                            generation,
                            genome,
                            case,
                        },
                        _,
                    )) => Playback::new_live(
                        label,
                        generation,
                        genome,
                        case,
                        C3Lesion::None,
                        Arc::clone(&self.inspect_active),
                    )
                    .ok(),
                    Ok((
                        PlaybackTarget::LiveSwim {
                            label,
                            generation,
                            source,
                            genome_id,
                            genome,
                            case,
                            mask_water_map,
                        },
                        _,
                    )) => Playback::new_swim_with_source(
                        label,
                        generation,
                        source,
                        genome_id,
                        genome,
                        case,
                        mask_water_map,
                        C3Lesion::None,
                        Arc::clone(&self.inspect_active),
                    )
                    .ok(),
                    _ => None,
                };
                if let Some(next_player) = next_player {
                    self.playing[1] = Some(next_player);
                } else if let Some(player) = &mut self.playing[1] {
                    player.reset();
                }
                self.sync_compare_properties(w);
            }
            if advance_swim {
                let case = self.roll_swim_course();
                if let Ok((
                    PlaybackTarget::LiveSwim {
                        label,
                        generation,
                        source,
                        genome_id,
                        genome,
                        case,
                        mask_water_map,
                    },
                    _,
                )) = self.resolve_swim_target(case)
                    && let Ok(next_player) = Playback::new_swim_with_source(
                        label,
                        generation,
                        source,
                        genome_id,
                        genome,
                        case,
                        mask_water_map,
                        C3Lesion::None,
                        Arc::clone(&self.inspect_active),
                    )
                {
                    self.playing[1] = Some(next_player);
                } else if let Some(player) = &mut self.playing[1] {
                    player.reset();
                }
                self.sync_compare_properties(w);
            }
            self.fraction += elapsed.as_secs_f64() * speed * 60.;
            let steps = self.fraction as usize;
            self.fraction -= steps as f64;
            // Manual stepping skips the door-opening animation and stops on the next
            // applied decision. When the remaining playable side is scripted, a
            // manual step advances exactly one bounded physics tick.
            let watch = if paired
                && self.playing[nav_watch]
                    .as_ref()
                    .is_some_and(Playback::terminal)
            {
                1 - nav_watch
            } else {
                nav_watch
            };
            let watch_scripted = self.playing[watch]
                .as_ref()
                .is_some_and(Playback::is_scripted);
            let before = self.playing[watch]
                .as_ref()
                .and_then(Playback::decision)
                .map(|d| d.tick);
            let manual_limit = if watch_scripted { 1 } else { 60 };
            for _ in 0..if manual { manual_limit } else { steps } {
                if paired {
                    if !self
                        .playing
                        .iter_mut()
                        .all(|p| p.as_mut().is_some_and(Playback::ready))
                    {
                        break;
                    }
                    for p in self.playing.iter_mut().flatten() {
                        p.step();
                    }
                } else {
                    for (i, p) in self.playing.iter_mut().enumerate() {
                        if visible[i]
                            && let Some(p) = p
                            && p.ready()
                        {
                            p.step();
                        }
                    }
                }
                if manual && let Some(p) = &self.playing[watch] {
                    if watch_scripted
                        || p.terminal()
                        || p.error.is_some()
                        || p.decision().map(|d| d.tick) != before
                    {
                        self.pending_step = false;
                        break;
                    }
                }
            }
        }

        if w.get_duck_result()
            && w.get_duck_review_playing()
            && !nav_active
            && self.visible_replays_finished(w)
        {
            w.set_duck_review_playing(false);
        }
        for (i, slot) in self.playing.iter_mut().enumerate() {
            if !visible[i] {
                continue;
            }
            let Some(player) = slot else {
                clear_empty_pane(w, i);
                continue;
            };
            let (id, details, image) = player.frame(width, height);
            let decision = player.decision();
            let outputs = decision
                .map(|d| {
                    let c = d.applied;
                    let applied = [
                        f32::from(c.move_milli) / 1000.,
                        f32::from(u8::from(c.jump)),
                        f32::from(u8::from(c.run)),
                        f32::from(u8::from(c.dive)),
                    ];
                    ModelRc::new(VecModel::from(
                        (0..4)
                            .map(|n| DuckOutput {
                                value: d.outputs[n],
                                applied: applied[n],
                                rising: n == 1 && d.jump_rising,
                            })
                            .collect::<Vec<_>>(),
                    ))
                })
                .unwrap_or_default();
            if i == 0 {
                w.set_duck_current_outputs(outputs);
                w.set_duck_current_id(id.into());
                w.set_duck_current_details(details.into());
                if let Some(img) = image {
                    w.set_duck_current_frame(img);
                }
            } else {
                w.set_duck_best_outputs(outputs);
                w.set_duck_best_id(id.into());
                w.set_duck_best_details(details.into());
                if let Some(img) = image {
                    w.set_duck_best_frame(img);
                }
            }
            if focused == Some(i) {
                publish_decision(w, player, self.brain_save_notice.as_deref());
            }
        }
    }
}

fn publish_decision(w: &MainWindow, player: &mut Playback, save_notice: Option<&str>) {
    let action = w.get_duck_action().clamp(0, 3) as usize;
    player.request_current_attribution();
    let total = player.total_ticks().max(1);
    let now_tick = player.current_tick();
    let key = InspectionKey {
        tick: now_tick,
        decision_tick: player.decision().map(|d| d.tick),
        action,
        lesion: player.lesion(),
        has_error: player.error.is_some(),
        has_attr: player.decision().is_some_and(|d| d.attribution.is_some()),
        pending_seek: player.pending_seek_target(),
        searching_event: player.searching_event(),
        total_ticks: total,
        events_len: player.timeline_events().len(),
    };
    if player.shown_inspection == Some(key) {
        return;
    }
    player.shown_inspection = Some(key);

    w.set_duck_timeline_fraction((now_tick as f32 / total as f32).clamp(0.0, 1.0));
    let label = if let Some(target) = player.pending_seek_target() {
        format!("{now_tick} / {total} (>{target})")
    } else if player.searching_event() {
        format!("{now_tick} / {total} (event...)")
    } else {
        format!("{now_tick} / {total}")
    };
    w.set_duck_timeline_label(label.into());
    let pins: Vec<DuckTimelinePin> = player
        .timeline_events()
        .iter()
        .map(|ev| DuckTimelinePin {
            fraction: (ev.tick as f32 / total as f32).clamp(0.0, 1.0),
            kind: ev.kind as i32,
        })
        .collect();
    w.set_duck_timeline_pins(ModelRc::new(VecModel::from(pins)));

    if let Some(d) = player.decision()
        && player.error.is_none()
    {
        let units = d.contributions(action);
        let bias = d.bias(action);
        let sum = units.iter().fold(bias, |v, x| v + x);
        let posture = d.state_badge();
        let lesion_tag = if player.lesion() == C3Lesion::None {
            String::new()
        } else {
            format!("  ·  LESION: {}", player.lesion().label())
        };
        let save_tag = save_notice.map_or_else(String::new, |msg| format!("  ·  {msg}"));
        // Keep "Decision {tick} ..." prefix intact for inspection tests; place
        // posture early so WallSlide/Ledge stays visible even at 800x480.
        w.set_duck_inspect_status(
            format!(
                "Decision {}  ·  {posture}  ·  Out {:+.2}  ·  Bias {bias:+.2}  ·  Pre-tanh {sum:+.2}{lesion_tag}{save_tag}",
                d.tick, d.outputs[action]
            )
            .into(),
        );
        w.set_duck_units(ModelRc::new(VecModel::from(units.to_vec())));
        w.set_duck_unit_scale(units.iter().map(|v| v.abs()).fold(0.0001, f32::max));
        w.set_duck_memory_units(ModelRc::new(VecModel::from(d.memory_units().to_vec())));
        w.set_duck_memory_gates(ModelRc::new(VecModel::from(d.memory_gates().to_vec())));
        w.set_duck_memory_summary(d.memory_summary().into());
        w.set_duck_signal(ModelRc::new(VecModel::from(player.signal(action))));
        w.set_duck_signal_scale(1.);
        w.set_duck_polar(d.polar_image());
        if let Some(attr) = d.attribution_for_action(action) {
            let max_attr = attr.iter().map(|v| v.abs()).fold(0.05_f32, f32::max);
            let rows: Vec<DuckSenseDriver> = SENSORY_LABELS
                .iter()
                .zip(attr)
                .map(|(&label, value)| DuckSenseDriver {
                    label: label.into(),
                    value,
                })
                .collect();
            w.set_duck_drivers(ModelRc::new(VecModel::from(rows)));
            w.set_duck_driver_scale(max_attr);
        } else {
            w.set_duck_drivers(Default::default());
        }
    } else {
        w.set_duck_inspect_status(
            player
                .error
                .as_deref()
                .unwrap_or("Waiting for the first decision")
                .into(),
        );
        w.set_duck_units(Default::default());
        w.set_duck_memory_units(Default::default());
        w.set_duck_memory_gates(Default::default());
        w.set_duck_memory_summary(format!("{} memory", spacewars_ai::c3::RECURRENT_UNITS).into());
        w.set_duck_signal(Default::default());
        w.set_duck_polar(Default::default());
        w.set_duck_drivers(Default::default());
    }
}
