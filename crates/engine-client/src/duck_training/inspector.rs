use super::{
    CompareMode, Playback, State, View,
    best_showcase::{BestSource, CachedRunChampion},
    decision::SENSORY_LABELS,
    insights::InsightWatch,
    playback::{InspectionKey, PlaybackTarget, SEEK_TICKS_PER_POLL},
    runs_dashboard::short_label,
};
use crate::{DuckOutput, DuckSenseDriver, DuckTimelinePin, MainWindow};
use engine_agent::{
    creature_brains::{self, CreatureBrainOrigin},
    creature_task::{self, CreatureCase},
    duck_recipe,
    remote::{QueueJobSpec, RunSeedSource},
};
use engine_common::{CoursePattern, CreatureTask};
use slint::{Model, ModelRc, VecModel};
use spacewars_ai::c3::{C3Genome, C3Lesion};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) struct ResolvedBestTarget {
    pub display_label: String,
    pub external_run_name: Option<String>,
    pub expected_completed: u32,
    pub fallback_task: CreatureTask,
}

pub(super) fn set_speed(w: &MainWindow, index: i32) {
    w.set_training_preview_speed(index);
    w.set_training_preview_speed_label(["1×", "2×", "4×", "Still"][index as usize].into());
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum BestLens {
    #[default]
    Best,
    Challenge,
    Random,
}

impl BestLens {
    pub const fn next(self) -> Self {
        match self {
            Self::Best => Self::Challenge,
            Self::Challenge => Self::Random,
            Self::Random => Self::Best,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Best => "Best",
            Self::Challenge => "Challenge",
            Self::Random => "Random",
        }
    }

    pub const fn heading(self) -> &'static str {
        match self {
            Self::Best => "Best replay",
            Self::Challenge => "Challenge replay",
            Self::Random => "Random course",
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
                let count = if pattern.task() == engine_common::CreatureTask::NesSmbGym {
                    8
                } else {
                    4
                };
                let pairs =
                    creature_task::qualification_cases(pattern.task(), 1, count, &[pattern]);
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

fn clear_empty_pane(w: &MainWindow, index: usize, task: CreatureTask) {
    let placeholders = ModelRc::new(VecModel::from(super::decision::placeholder_outputs(task)));
    if index == 0 {
        w.set_duck_current_frame(Default::default());
        w.set_duck_current_outputs(placeholders);
        w.set_duck_current_id("Awaiting first visit".into());
        w.set_duck_current_details("First scored case pending".into());
    } else {
        w.set_duck_best_frame(Default::default());
        w.set_duck_best_outputs(placeholders);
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
                None => clear_empty_pane(w, i, self.config.task),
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

    pub(super) fn pause_playback(&mut self, w: &MainWindow) {
        let speed = w.get_training_preview_speed();
        if (0..=2).contains(&speed) {
            self.resume_speed = speed;
        }
        set_speed(w, 3);
    }

    pub(super) fn resume_playback(&mut self, w: &MainWindow) {
        self.pending_step = false;
        if self.compare.is_some() {
            self.reconcile_paired_navigation(false);
        } else {
            for p in self.playing.iter_mut().flatten() {
                p.cancel_navigation();
            }
        }
        if w.get_training_preview_speed() == 3 {
            let target = if (0..=2).contains(&self.resume_speed) {
                self.resume_speed
            } else {
                0
            };
            set_speed(w, target);
        }
        if self.paired_nav.is_none() {
            self.reset_finished_visible_replays(w);
        }
        self.fraction = 0.;
        self.previous = Instant::now();
    }

    fn reset_finished_visible_replays(&mut self, w: &MainWindow) {
        let paired = self.compare.is_some();
        if paired {
            if self.visible_replays_finished(w) {
                for player in self.playing.iter_mut().flatten() {
                    player.reset();
                }
            }
            return;
        }
        let two_panes = w.get_duck_wide() && self.split_view;
        let selected = usize::from(w.get_training_preview_mode() == 2);
        let visible = [two_panes || selected == 0, two_panes || selected == 1];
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
            BestLens::Random => self.random_course.and_then(|case| {
                let (gen_at, genome) = self.load_current_champion().ok()?;
                Some((
                    PlaybackTarget::LiveGenome {
                        label: "Random".into(),
                        generation: gen_at,
                        genome,
                        case,
                    },
                    case.entrance_right(),
                ))
            }),
            BestLens::Best => None,
        };
        let external_best = self
            .resolved_best_target()
            .and_then(|t| t.external_run_name)
            .is_some();
        for (i, slot) in self.playing.iter_mut().enumerate() {
            if !visible[i] {
                continue;
            }
            let Some(player) = slot else { continue };
            if !player.terminal() {
                continue;
            }
            let newer = if !w.get_training_preview_follow() {
                false
            } else if i == 1 && external_best {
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
            if !newer {
                player.reset();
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
            w.set_training_focus(brain_action_focus(w.get_duck_action()));
        }
    }

    pub(super) fn sync_compare_properties(&self, w: &MainWindow) {
        w.set_duck_compare(self.compare.is_some());
        w.set_duck_split_view(self.split_view);
        let resolved_best = self.resolved_best_target();
        let right_default_heading = match &resolved_best {
            Some(target) => format!("{} · {}", self.best_lens.label(), target.display_label),
            None => self.best_lens.heading().into(),
        };
        let (left_h, right_h, banner, mode_code, archive_label) = match &self.compare {
            None => (
                "Latest replay".into(),
                right_default_heading,
                String::new(),
                0,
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
        let show_source = self.can_show_best_source();
        w.set_duck_best_source_label(if show_source {
            self.best_source_label().into()
        } else {
            "".into()
        });
        w.set_duck_best_source_custom(
            show_source && self.best_source != BestSource::FollowSelected,
        );
        w.set_duck_best_can_next(
            self.compare.is_none()
                && (self.best_lens == BestLens::Random
                    || (self.best_source == BestSource::AllActive
                        && self.active_best_candidates().len() > 1)),
        );
        w.set_duck_lesion_label(self.brain_lesion.short_label().into());
        w.set_duck_lesion_active(self.brain_lesion != C3Lesion::None);
        self.sync_pane_tasks(w);
    }

    pub(super) fn sync_pane_tasks(&self, w: &MainWindow) {
        let left_task = self.playing[0]
            .as_ref()
            .map(Playback::task)
            .unwrap_or(self.config.task);
        let right_task = self.playing[1]
            .as_ref()
            .map(Playback::task)
            .or_else(|| {
                self.compare.is_none().then(|| {
                    self.resolved_best_target()
                        .map(|t| {
                            t.external_run_name
                                .as_deref()
                                .and_then(|n| self.best_showcase.get(n))
                                .map_or(t.fallback_task, |c| c.task)
                        })
                        .unwrap_or(self.config.task)
                })
            })
            .unwrap_or(self.config.task);
        let inspect_task = match w.get_duck_inspect() {
            0 => left_task,
            1 => right_task,
            _ => self.config.task,
        };
        let names = super::decision::channel_names(inspect_task);
        let labels_changed = w.get_duck_action_labels().row_count() != names.len()
            || names.iter().enumerate().any(|(idx, &expected)| {
                w.get_duck_action_labels()
                    .row_data(idx)
                    .is_none_or(|cur| cur.as_str() != expected)
            });
        if labels_changed {
            w.set_duck_action_labels(ModelRc::new(VecModel::from(
                names
                    .iter()
                    .map(|&name| slint::SharedString::from(name))
                    .collect::<Vec<_>>(),
            )));
        }
        let legend = super::decision::brain_footer_legend(inspect_task);
        if w.get_duck_brain_footer_legend().as_str() != legend {
            w.set_duck_brain_footer_legend(legend.into());
        }
        if w.get_duck_brain_polar_log_scale() != self.polar_log_scale {
            w.set_duck_brain_polar_log_scale(self.polar_log_scale);
        }
        if w.get_duck_action() >= names.len() as i32 {
            w.set_duck_action(1.min(names.len().saturating_sub(1) as i32));
        }
        let sync_placeholder_outputs = |current: ModelRc<DuckOutput>, task: CreatureTask| {
            let expected = super::decision::channel_names(task);
            let needs_placeholder = current.row_count() == 0
                || (current.iter().all(|row| !row.available)
                    && (current.row_count() != expected.len()
                        || expected.iter().enumerate().any(|(idx, &name)| {
                            current
                                .row_data(idx)
                                .is_none_or(|row| row.name.as_str() != name)
                        })));
            needs_placeholder
                .then(|| ModelRc::new(VecModel::from(super::decision::placeholder_outputs(task))))
        };
        if let Some(left) = sync_placeholder_outputs(w.get_duck_current_outputs(), left_task) {
            w.set_duck_current_outputs(left);
        }
        if let Some(right) = sync_placeholder_outputs(w.get_duck_best_outputs(), right_task) {
            w.set_duck_best_outputs(right);
        }
    }

    pub(super) fn close_inspector(&mut self, w: &MainWindow) {
        if w.get_duck_inspect() >= 0 {
            w.set_training_preview_follow(self.follow_after_inspection);
        }
        self.inspect_active.store(false, Ordering::Relaxed);
        self.brain_lesion = C3Lesion::None;
        self.shown_drivers_key = None;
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
                    rom_identity: self.config.rom_identity.clone(),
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
                rom_identity: self.config.rom_identity.clone(),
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
        self.resume_playback(w);
        self.sync_compare_properties(w);
        self.play(w);
        Ok(())
    }

    pub(super) fn selected_run_catalog_name(&self) -> Option<String> {
        if let Some(remote) = &self.remote
            && let Some(active) = remote.active_run()
        {
            return Some(active.name.clone());
        }
        self.runs_dash
            .runs
            .iter()
            .find(|r| r.selected)
            .map(|r| r.name.clone())
    }

    /// Returns `(display_label, catalog_run_name, expected_completed, fallback_task)`
    /// for every job in the queue's active rotation window that has a champion
    /// available (either its own started run or a seed/resume source run).
    pub(super) fn active_best_candidates(&self) -> Vec<(String, String, u32, CreatureTask)> {
        let selected_name = self.selected_run_catalog_name();
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for idx in self.runs_dash.queue.active_window_indices() {
            let item = &self.runs_dash.queue.items[idx];
            let own_run = item.run_dir_name.as_deref().and_then(|dir| {
                let card = self.runs_dash.runs.iter().find(|c| c.name == dir);
                let completed = card.map_or(item.completed_generations, |c| {
                    c.completed.max(item.completed_generations)
                });
                let is_selected_ready = selected_name.as_deref() == Some(dir) && self.completed > 0;
                if completed > 0 || is_selected_ready {
                    let task = card
                        .map(|c| c.task)
                        .or(item.task)
                        .or_else(|| item.spec.initial_task())
                        .unwrap_or(CreatureTask::ClockDuck);
                    Some((
                        dir.to_string(),
                        completed.max(self.completed * u32::from(is_selected_ready)),
                        task,
                    ))
                } else {
                    None
                }
            });
            let fallback_seed = own_run.or_else(|| {
                let ref_name = match &item.spec {
                    QueueJobSpec::Train {
                        seed: Some(RunSeedSource::Run { run_name, .. }),
                        ..
                    } => Some(run_name.as_str()),
                    QueueJobSpec::Resume { run_name, .. } => Some(run_name.as_str()),
                    _ => None,
                }?;
                let card = self
                    .runs_dash
                    .runs
                    .iter()
                    .find(|c| c.name == ref_name && c.completed > 0)?;
                Some((card.name.clone(), card.completed, card.task))
            });
            if let Some((run_name, completed, task)) = fallback_seed
                && seen.insert(run_name.clone())
            {
                out.push((item.label.clone(), run_name, completed, task));
            }
        }
        out
    }

    pub(super) fn resolved_best_target(&self) -> Option<ResolvedBestTarget> {
        let selected = self.selected_run_catalog_name();
        match &self.best_source {
            BestSource::FollowSelected => None,
            BestSource::AllActive => {
                let cands = self.active_best_candidates();
                if cands.is_empty() {
                    return None;
                }
                let (label, run_name, expected_completed, fallback_task) =
                    cands[self.best_rotation_idx % cands.len()].clone();
                let external_run_name =
                    (selected.as_deref() != Some(run_name.as_str())).then_some(run_name);
                Some(ResolvedBestTarget {
                    display_label: label,
                    external_run_name,
                    expected_completed,
                    fallback_task,
                })
            }
            BestSource::PinnedRun(run_name) => {
                let queue_label = self
                    .runs_dash
                    .queue
                    .items
                    .iter()
                    .rev()
                    .find(|i| i.run_dir_name.as_deref() == Some(run_name.as_str()))
                    .map(|i| i.label.clone());
                let card = self.runs_dash.runs.iter().find(|c| c.name == *run_name);
                let expected_completed = card.map_or(0, |c| c.completed);
                let fallback_task = card.map_or(self.config.task, |c| c.task);
                let display_label = queue_label.unwrap_or_else(|| short_label(run_name));
                let external_run_name =
                    (selected.as_deref() != Some(run_name.as_str())).then_some(run_name.clone());
                Some(ResolvedBestTarget {
                    display_label,
                    external_run_name,
                    expected_completed,
                    fallback_task,
                })
            }
        }
    }

    pub(super) fn can_show_best_source(&self) -> bool {
        self.compare.is_none()
            && (self.active_best_candidates().len() >= 2
                || self.runs_dash.runs.len() > 1
                || self.best_source != BestSource::FollowSelected)
    }

    pub(super) fn best_source_label(&self) -> String {
        match &self.best_source {
            BestSource::FollowSelected => "This run".into(),
            BestSource::AllActive => "All active".into(),
            BestSource::PinnedRun(run_name) => self
                .runs_dash
                .queue
                .items
                .iter()
                .rev()
                .find(|i| i.run_dir_name.as_deref() == Some(run_name.as_str()))
                .map(|i| short_label(&i.label))
                .unwrap_or_else(|| short_label(run_name)),
        }
    }

    pub(super) fn cycle_best_source(&mut self, w: &MainWindow) {
        let mut options = vec![BestSource::FollowSelected];
        let cands = self.active_best_candidates();
        if cands.len() >= 2 {
            options.push(BestSource::AllActive);
        }
        for (_, run_name, _, _) in cands {
            let opt = BestSource::PinnedRun(run_name);
            if !options.contains(&opt) {
                options.push(opt);
            }
        }
        // If no multi-run queue is active, let Source cycle over up to 4 top catalog runs
        // that have champions so single-queue / watch setups can also decouple Best.
        if options.len() == 1 {
            let selected = self.selected_run_catalog_name();
            for card in self
                .runs_dash
                .runs
                .iter()
                .filter(|c| c.completed > 0)
                .take(4)
            {
                if selected.as_deref() == Some(card.name.as_str()) {
                    continue;
                }
                let opt = BestSource::PinnedRun(card.name.clone());
                if !options.contains(&opt) {
                    options.push(opt);
                }
            }
        }
        let next = match options.iter().position(|o| o == &self.best_source) {
            Some(pos) => options[(pos + 1) % options.len()].clone(),
            None => BestSource::FollowSelected,
        };
        self.best_source = next;
        self.user_set_view_layout = true;
        self.pinned_live_best = None;
        self.pending_challenge_adopt = self.best_lens == BestLens::Challenge;
        self.random_course = None;
        if self.compare.is_none() {
            self.playing[1] = None;
        }
        self.resume_playback(w);
        self.sync_compare_properties(w);
        self.play(w);
    }

    pub(super) fn pin_run_to_best(&mut self, w: &MainWindow, run_name: String) {
        self.best_source = BestSource::PinnedRun(run_name);
        self.user_set_view_layout = true;
        self.pinned_live_best = None;
        self.pending_challenge_adopt = self.best_lens == BestLens::Challenge;
        self.random_course = None;
        if self.compare.is_none() {
            self.playing[1] = None;
        }
        self.close_runs_dash(w);
        if w.get_duck_wide() {
            self.split_view = true;
            w.set_duck_split_view(true);
        } else {
            self.split_view = false;
            w.set_duck_split_view(false);
            w.set_training_preview_mode(2);
        }
        self.resume_playback(w);
        self.sync_compare_properties(w);
        self.play(w);
    }

    pub(super) fn active_best_cached(&self) -> Option<(&CachedRunChampion, String)> {
        let target = self.resolved_best_target()?;
        let ext_name = target.external_run_name.as_deref()?;
        let cached = self.best_showcase.get(ext_name)?;
        Some((cached, target.display_label))
    }

    pub(super) fn best_pane_pattern(&self) -> CoursePattern {
        if let Some((cached, _)) = self.active_best_cached() {
            return cached.pattern;
        }
        self.active_pattern()
    }

    pub(super) fn request_best_showcase_fetches(&mut self) {
        if self.compare.is_some() {
            return;
        }
        let backend = self.dashboard_backend();
        if let Some(target) = self.resolved_best_target()
            && let Some(ext_name) = target.external_run_name
        {
            let local_dir = self.runs_dash.local_dir_for(&ext_name).map(PathBuf::from);
            self.best_showcase.request_if_needed(
                &ext_name,
                target.expected_completed,
                target.fallback_task,
                backend.clone(),
                local_dir,
            );
        }
        // Prefetch the next active rotation run so showcase handoffs are instant.
        if self.best_source == BestSource::AllActive {
            let cands = self.active_best_candidates();
            if cands.len() > 1 {
                let selected = self.selected_run_catalog_name();
                let next_idx = (self.best_rotation_idx + 1) % cands.len();
                let (_, next_run, expected_completed, fallback_task) = &cands[next_idx];
                if selected.as_deref() != Some(next_run.as_str()) {
                    let local_dir = self.runs_dash.local_dir_for(next_run).map(PathBuf::from);
                    self.best_showcase.request_if_needed(
                        next_run,
                        *expected_completed,
                        *fallback_task,
                        backend,
                        local_dir,
                    );
                }
            }
        }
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
        if self.compare.is_none()
            && let Some((cached, _)) = self.active_best_cached()
        {
            return Some(ChallengeKey {
                run_id: cached.run_name.clone(),
                champion_id: cached.genome.id().to_owned(),
                pattern: cached.pattern,
            });
        }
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

    fn save_inspected_brain_to_library(&mut self, w: &MainWindow) -> Result<String, String> {
        let inspected_idx = usize::try_from(w.get_duck_inspect()).ok();
        let (task, run_id, generation, genome) = if inspected_idx == Some(1)
            && self.compare.is_none()
            && let Some((cached, _)) = self.active_best_cached()
        {
            (
                cached.task,
                Some(cached.run_name.clone()),
                cached.champion_gen,
                Arc::clone(&cached.genome),
            )
        } else {
            let source = self.source.as_ref().ok_or("Run source not available")?;
            let (generation, genome) = if inspected_idx == Some(0)
                && self.compare.is_none()
                && let Some(replay) = self.pinned[0].as_ref().or(self.latest[0].as_ref())
            {
                let g = match replay.live_genome() {
                    Some(g) => g,
                    None => source.read_genome(&replay.genome_id)?,
                };
                (replay.generation, g)
            } else {
                self.load_current_champion()?
            };
            let run_id = (!self.id.is_empty()).then(|| self.id.clone());
            (self.config.task, run_id, generation, genome)
        };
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
            },
            (*genome).clone(),
        )
        .map_err(|e| e.to_string())?;
        Ok(entry.slug)
    }

    pub(super) fn roll_random_course(&mut self) -> CreatureCase {
        self.random_seq = self.random_seq.wrapping_add(1);
        let seed = splitmix64(self.random_salt ^ self.random_seq);
        let entrance_right = self.random_seq.is_multiple_of(2);
        let case = creature_task::seeded_case(seed, self.best_pane_pattern(), entrance_right);
        self.random_course = Some(case);
        case
    }

    pub(super) fn advance_random_course(&mut self, w: &MainWindow) {
        if self.best_source == BestSource::AllActive {
            let cands = self.active_best_candidates();
            if cands.len() > 1 {
                self.best_rotation_idx = (self.best_rotation_idx + 1) % cands.len();
            }
        }
        self.pinned_live_best = None;
        self.pending_challenge_adopt = self.best_lens == BestLens::Challenge;
        if self.best_lens == BestLens::Random {
            self.roll_random_course();
        } else {
            self.random_course = None;
        }
        if self.compare.is_none() {
            self.playing[1] = None;
        }
        self.resume_playback(w);
        self.request_best_showcase_fetches();
        self.sync_compare_properties(w);
    }

    pub(super) fn refresh_challenge_case(&mut self) {
        if self.compare.is_none()
            && let Some((cached, _)) = self.active_best_cached()
        {
            let key = ChallengeKey {
                run_id: cached.run_name.clone(),
                champion_id: cached.genome.id().to_owned(),
                pattern: cached.pattern,
            };
            let genome = Arc::clone(&cached.genome);
            self.challenge.request(key, genome);
            return;
        }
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
            && let Some(case) = self.random_course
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
        self.pause_playback(w);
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
                    self.resume_playback(w);
                    return Ok(());
                }
                if w.get_duck_inspect() < 0 {
                    let selected = usize::from(w.get_training_preview_mode() == 2);
                    // Preserve the exact displayed live Challenge/Random or external-run
                    // target across inspection so generation/rotation transitions never replace it.
                    let best_is_external = self
                        .resolved_best_target()
                        .and_then(|t| t.external_run_name)
                        .is_some();
                    self.pinned_live_best = if self.best_lens.is_live() || best_is_external {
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
                if w.get_duck_inspect() != index {
                    self.shown_drivers_key = None;
                }
                w.set_duck_inspect(index);
                w.set_training_preview_mode(index + 1);
                self.sync_pane_tasks(w);
                w.set_training_focus(brain_action_focus(w.get_duck_action()));
            }
            "training.duck.brain.close" => {
                self.brain_save_notice = None;
                self.close_inspector(w);
                self.resume_playback(w);
            }
            "training.duck.brain.polar_scale" => {
                self.polar_log_scale = !self.polar_log_scale;
                w.set_duck_brain_polar_log_scale(self.polar_log_scale);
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
                self.resume_playback(w);
                self.sync_compare_properties(w);
            }
            "training.duck.brain.compare" => {
                if self.compare.is_some() {
                    self.end_comparison(w);
                } else {
                    let source = self.pinned[1]
                        .as_ref()
                        .or(self.latest[1].as_ref())
                        .cloned()
                        .ok_or("Waiting for a scored champion")?;
                    self.compare = Some(CompareMode::BothDoors {
                        champion: source,
                        return_mode: w.get_training_preview_mode(),
                        original: std::mem::take(&mut self.playing),
                    });
                }
                self.resume_playback(w);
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
                self.resume_playback(w);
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
                self.resume_playback(w);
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
                    self.resume_playback(w);
                }
                self.sync_compare_properties(w);
            }
            "training.duck.brain.step_back" => {
                self.pending_step = false;
                self.pause_playback(w);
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
                self.pause_playback(w);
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
                if w.get_training_preview_speed() == 3 {
                    self.resume_playback(w);
                } else {
                    if self.compare.is_some() {
                        self.reconcile_paired_navigation(true);
                    }
                    self.pause_playback(w);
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
                self.pause_playback(w);
                self.pending_step = true;
            }
            name => {
                let index = ["move", "jump", "run", "dive", "cannon", "laser"]
                    .iter()
                    .position(|&action| name.strip_prefix("training.duck.brain.") == Some(action))
                    .ok_or("Unknown brain control")?;
                if index >= w.get_duck_action_labels().row_count() {
                    return Err("Unknown brain control".into());
                }
                w.set_duck_action(index as i32);
                w.set_training_focus(brain_action_focus(index as i32));
            }
        }
        Ok(())
    }

    fn visible_replays_finished(&self, w: &MainWindow) -> bool {
        let paired = self.compare.is_some();
        let two_panes = w.get_duck_wide() && (paired || self.split_view);
        let selected = usize::from(w.get_training_preview_mode() == 2);
        let visible = [two_panes || selected == 0, two_panes || selected == 1];
        let mut any_visible = false;
        for (i, p) in self.playing.iter().enumerate() {
            if paired || visible[i] {
                any_visible = true;
                if !p.as_ref().is_some_and(Playback::terminal) {
                    return false;
                }
            }
        }
        any_visible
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
            || w.get_duck_runs_open()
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
        let best_pattern = self.best_pane_pattern();
        if self.best_lens == BestLens::Random
            && self.compare.is_none()
            && self.pinned_live_best.is_none()
            && (self.random_course.is_none()
                || (follow
                    && self
                        .random_course
                        .is_some_and(|c| c.pattern() != best_pattern)))
        {
            self.roll_random_course();
        }
        self.request_best_showcase_fetches();
        let Some(run_source) = &self.source else {
            return;
        };
        let wide = w.get_duck_wide();
        let selected = usize::from(w.get_training_preview_mode() == 2);
        let focused = usize::try_from(w.get_duck_inspect()).ok();
        let width = w.get_duck_replay_width().clamp(1, 1200) as u32;
        let height = w.get_duck_replay_height().max(1) as u32;
        let paired = self.compare.is_some();
        let two_panes = wide && (paired || self.split_view);
        let visible = [two_panes || selected == 0, two_panes || selected == 1];

        // Resolve desired PlaybackTarget for each visible pane.
        let targets: [Option<(PlaybackTarget, bool)>; 2] = if let Some(compare) = &self.compare {
            match compare {
                CompareMode::BothDoors { champion, .. } => [
                    Some((
                        PlaybackTarget::Recorded {
                            replay: Arc::clone(champion),
                            source: run_source.clone(),
                        },
                        false,
                    )),
                    Some((
                        PlaybackTarget::Recorded {
                            replay: Arc::clone(champion),
                            source: run_source.clone(),
                        },
                        true,
                    )),
                ],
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
                if i == 1
                    && let Some(resolved_best) = self.resolved_best_target()
                    && let Some(ext_name) = resolved_best.external_run_name.as_deref()
                {
                    if let Some((target, side)) = &self.pinned_live_best {
                        *out = Some((target.clone(), *side));
                        continue;
                    }
                    if let Some(cached) = self.best_showcase.get(ext_name) {
                        let case = match self.best_lens {
                            BestLens::Best => cached.case,
                            BestLens::Random => self
                                .random_course
                                .filter(|c| c.pattern() == cached.pattern)
                                .unwrap_or(cached.case),
                            BestLens::Challenge => self
                                .current_challenge_key()
                                .and_then(|k| self.challenge.cached(&k))
                                .unwrap_or(cached.case),
                        };
                        let label = format!(
                            "{} · {}",
                            self.best_lens.label(),
                            short_label(&resolved_best.display_label)
                        );
                        *out = Some((
                            PlaybackTarget::LiveGenome {
                                label,
                                generation: cached.champion_gen,
                                genome: Arc::clone(&cached.genome),
                                case,
                            },
                            case.entrance_right(),
                        ));
                    }
                    continue;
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
                    if let Some(case) = self.random_course
                        && let Ok((champ_gen, champ_genome)) = self.load_current_champion()
                    {
                        *out = Some((
                            PlaybackTarget::LiveGenome {
                                label: "Random".into(),
                                generation: champ_gen,
                                genome: champ_genome,
                                case,
                            },
                            case.entrance_right(),
                        ));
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

        let compare_rom_identity = match &self.compare {
            Some(CompareMode::ArchetypePair { rom_identity, .. }) => rom_identity.clone(),
            _ => self.config.rom_identity.clone(),
        };
        let local_saved_rom_path = self
            .remote
            .is_none()
            .then(|| self.config.rom_path.clone())
            .flatten();
        let external_best_rom = (!paired)
            .then(|| self.resolved_best_target())
            .flatten()
            .and_then(|resolved| resolved.external_run_name)
            .and_then(|ext_name| self.best_showcase.get(&ext_name))
            .map(|cached| (cached.local_rom_path.clone(), cached.rom_identity.clone()));

        for i in 0..self.playing.len() {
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
            let replace = self.playing[i].as_ref().is_none_or(|p| {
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
                let target_task = target.key(*side).2.task();
                let (pane_rom_path, pane_rom_identity) = if i == 1
                    && let Some((ext_path, ext_id)) = &external_best_rom
                {
                    (ext_path.clone(), ext_id.clone())
                } else {
                    (local_saved_rom_path.clone(), compare_rom_identity.clone())
                };
                let smb_rom = match self.resolve_pane_external_rom(
                    target_task,
                    pane_rom_path.as_deref(),
                    pane_rom_identity.as_deref(),
                ) {
                    Ok(img) => img,
                    Err(err) => {
                        w.set_training_error(err.into());
                        continue;
                    }
                };
                let is_challenge_live = matches!(target, PlaybackTarget::LiveGenome { label, .. } if label == "Challenge");
                let created = match target {
                    PlaybackTarget::Recorded { replay, source } => Playback::new_with_rom(
                        Arc::clone(replay),
                        *side,
                        source.clone(),
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                        smb_rom,
                    ),
                    PlaybackTarget::LiveGenome {
                        label,
                        generation,
                        genome,
                        case,
                    } => Playback::new_live_with_rom(
                        label.clone(),
                        *generation,
                        Arc::clone(genome),
                        *case,
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                        smb_rom,
                    ),
                    PlaybackTarget::ArchiveGenome {
                        label,
                        generation,
                        source,
                        genome_id,
                        case,
                    } => Playback::new_archive_with_rom(
                        label.clone(),
                        *generation,
                        source.clone(),
                        genome_id.clone(),
                        *case,
                        pane_lesion,
                        Arc::clone(&self.inspect_active),
                        smb_rom,
                    ),
                    PlaybackTarget::Scripted { case } => {
                        Playback::new_scripted_with_rom(*case, smb_rom)
                    }
                };
                match created {
                    Ok(player) => {
                        self.playing[i] = Some(player);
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
            w.set_duck_memory_summary(
                format!("{} memory", spacewars_ai::c3::RECURRENT_UNITS).into(),
            );
            w.set_duck_signal(Default::default());
            w.set_duck_polar(Default::default());
            w.set_duck_drivers(Default::default());
            self.shown_drivers_key = None;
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
                [1.0, 2.0, 4.0, 0.0][w.get_training_preview_speed().rem_euclid(4) as usize]
            };
            let manual = self.pending_step;
            let pair_done = paired
                && self
                    .playing
                    .iter()
                    .all(|p| p.as_ref().is_some_and(Playback::terminal));
            let mut advance_random = false;
            let mut advance_showcase = false;
            let can_rotate_active = self.best_source == BestSource::AllActive
                && self.active_best_candidates().len() > 1;
            for (i, player) in self.playing.iter_mut().enumerate() {
                let Some(player) = player else {
                    continue;
                };
                let waiting_for_visit = !paired
                    && i == 0
                    && w.get_training_preview_follow()
                    && matches!(
                        self.state,
                        State::Starting | State::Running | State::Pausing | State::Stopping
                    );
                if (paired && pair_done || !paired && visible[i] && player.terminal())
                    && (manual || (speed > 0. && !waiting_for_visit))
                {
                    player.terminal_time += elapsed;
                    if manual || player.terminal_time >= Duration::from_secs(2) {
                        if !paired
                            && !manual
                            && i == 1
                            && w.get_training_preview_follow()
                            && focused.is_none()
                            && can_rotate_active
                        {
                            advance_showcase = true;
                        } else if !paired
                            && !manual
                            && i == 1
                            && self.best_lens == BestLens::Random
                            && w.get_training_preview_follow()
                            && focused.is_none()
                        {
                            advance_random = true;
                        } else {
                            player.reset();
                        }
                    }
                }
            }
            if advance_showcase {
                let cands = self.active_best_candidates();
                if cands.len() > 1 {
                    self.best_rotation_idx = (self.best_rotation_idx + 1) % cands.len();
                }
                if self.best_lens == BestLens::Random {
                    self.roll_random_course();
                } else {
                    self.random_course = None;
                }
                self.playing[1] = None;
                self.request_best_showcase_fetches();
                self.sync_compare_properties(w);
            } else if advance_random {
                let case = self.roll_random_course();
                let (pane_rom_path, pane_rom_identity) =
                    if let Some((ext_path, ext_id)) = &external_best_rom {
                        (ext_path.clone(), ext_id.clone())
                    } else {
                        (
                            local_saved_rom_path.clone(),
                            self.config.rom_identity.clone(),
                        )
                    };
                match self.resolve_pane_external_rom(
                    case.task(),
                    pane_rom_path.as_deref(),
                    pane_rom_identity.as_deref(),
                ) {
                    Ok(random_rom) => {
                        if let Some((cached, label)) = self.active_best_cached() {
                            if let Ok(next_player) = Playback::new_live_with_rom(
                                format!("Random · {}", short_label(&label)),
                                cached.champion_gen,
                                Arc::clone(&cached.genome),
                                case,
                                C3Lesion::None,
                                Arc::clone(&self.inspect_active),
                                random_rom,
                            ) {
                                self.playing[1] = Some(next_player);
                            } else if let Some(player) = &mut self.playing[1] {
                                player.reset();
                            }
                        } else if let Ok((champ_gen, champ_genome)) = self.load_current_champion()
                            && let Ok(next_player) = Playback::new_live_with_rom(
                                "Random".into(),
                                champ_gen,
                                champ_genome,
                                case,
                                C3Lesion::None,
                                Arc::clone(&self.inspect_active),
                                random_rom,
                            )
                        {
                            self.playing[1] = Some(next_player);
                        } else if let Some(player) = &mut self.playing[1] {
                            player.reset();
                        }
                    }
                    Err(err) => {
                        w.set_training_error(err.into());
                        if let Some(player) = &mut self.playing[1] {
                            player.reset();
                        }
                    }
                }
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
            let step_count = if manual { manual_limit } else { steps };
            if paired {
                let executable = self
                    .playing
                    .iter_mut()
                    .flatten()
                    .filter(|p| !p.terminal())
                    .map(Playback::available_steps)
                    .min()
                    .unwrap_or(0)
                    .min(step_count);
                for step_idx in 0..executable {
                    let can_skip_video = !manual && step_idx + 1 < executable;
                    for (pane_idx, p) in self.playing.iter_mut().enumerate() {
                        let Some(p) = p else {
                            continue;
                        };
                        let is_focused = focused == Some(pane_idx);
                        let at_final =
                            step_idx + 1 == executable || p.known_remaining_ticks() == Some(1);
                        if can_skip_video && p.known_remaining_ticks() != Some(1) {
                            p.step_headless();
                        } else if is_focused && (at_final || manual) {
                            p.step_with_attribution();
                        } else {
                            p.step();
                        }
                    }
                    if manual
                        && let Some(p) = &self.playing[watch]
                        && (watch_scripted
                            || p.terminal()
                            || p.error.is_some()
                            || p.decision().map(|d| d.tick) != before)
                    {
                        self.pending_step = false;
                        break;
                    }
                }
            } else {
                for (i, p) in self.playing.iter_mut().enumerate() {
                    if !visible[i] {
                        continue;
                    }
                    let Some(p) = p else {
                        continue;
                    };
                    let is_focused = focused == Some(i);
                    let executable = p.available_steps().min(step_count);
                    for step_idx in 0..executable {
                        let can_skip_video = !manual && step_idx + 1 < executable;
                        let at_final =
                            step_idx + 1 == executable || p.known_remaining_ticks() == Some(1);
                        if can_skip_video && p.known_remaining_ticks() != Some(1) {
                            p.step_headless();
                        } else if is_focused && (at_final || manual) {
                            p.step_with_attribution();
                        } else {
                            p.step();
                        }
                        if manual
                            && i == watch
                            && (watch_scripted
                                || p.terminal()
                                || p.error.is_some()
                                || p.decision().map(|d| d.tick) != before)
                        {
                            self.pending_step = false;
                            break;
                        }
                    }
                }
            }
            for (i, p) in self.playing.iter_mut().enumerate() {
                if (paired || visible[i])
                    && let Some(p) = p
                    && p.needs_frame_refresh()
                {
                    let tick = p.current_tick();
                    p.request_seek(tick);
                }
            }
        }

        for (i, slot) in self.playing.iter_mut().enumerate() {
            if !visible[i] {
                continue;
            }
            let Some(player) = slot else {
                clear_empty_pane(w, i, self.config.task);
                continue;
            };
            let show_goals = w.get_training_preview_goals();
            let (id, details, image) = player.frame_with_goals(width, height, show_goals);
            let decision = player.decision();
            let outputs = ModelRc::new(VecModel::from(match decision {
                Some(d) => d.ui_outputs(),
                None => super::decision::placeholder_outputs(player.task()),
            }));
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
                publish_decision(
                    w,
                    player,
                    self.brain_save_notice.as_deref(),
                    self.polar_log_scale,
                    &mut self.shown_drivers_key,
                );
            }
        }
        self.sync_pane_tasks(w);
    }

    fn resolve_pane_external_rom(
        &mut self,
        task: engine_common::CreatureTask,
        rom_path: Option<&std::path::Path>,
        rom_identity: Option<&str>,
    ) -> Result<Option<Arc<engine_nes::CartridgeImage>>, String> {
        if !matches!(
            task,
            engine_common::CreatureTask::NesSmb
                | engine_common::CreatureTask::NesSmbGym
                | engine_common::CreatureTask::NesContra
                | engine_common::CreatureTask::NesSmb2
                | engine_common::CreatureTask::NesBubbleBobble
                | engine_common::CreatureTask::NesSmb3
                | engine_common::CreatureTask::NesLifeForce
        ) {
            return Ok(None);
        }
        let cache_key = (
            task,
            rom_path.map(PathBuf::from),
            rom_identity.map(str::to_owned),
        );
        let resolved = if let Some((k, res)) = &self.smb_rom_cache
            && *k == cache_key
        {
            res.clone()
        } else {
            let res = match task {
                engine_common::CreatureTask::NesContra => {
                    engine_agent::nes_training::contra::resolve_rom_for_run(
                        None,
                        rom_path,
                        rom_identity,
                    )
                }
                engine_common::CreatureTask::NesSmb2 => {
                    engine_agent::nes_training::smb2::resolve_rom_for_run(
                        None,
                        rom_path,
                        rom_identity,
                    )
                }
                engine_common::CreatureTask::NesBubbleBobble => {
                    engine_agent::nes_training::bubble_bobble::resolve_rom_for_run(
                        None,
                        rom_path,
                        rom_identity,
                    )
                }
                engine_common::CreatureTask::NesSmb3 => {
                    engine_agent::nes_training::smb3::resolve_rom_for_run(
                        None,
                        rom_path,
                        rom_identity,
                    )
                }
                engine_common::CreatureTask::NesLifeForce => {
                    engine_agent::nes_training::life_force::resolve_rom_for_run(
                        None,
                        rom_path,
                        rom_identity,
                    )
                }
                _ => engine_agent::nes_training::smb::resolve_rom_for_run(
                    None,
                    rom_path,
                    rom_identity,
                ),
            };
            self.smb_rom_cache = Some((cache_key, res.clone()));
            res
        };
        resolved.map(Some)
    }
}

fn brain_action_focus(action: i32) -> i32 {
    match action {
        4 => 127,
        5 => 128,
        a => 12 + a.clamp(0, 3),
    }
}

pub(super) fn publish_decision(
    w: &MainWindow,
    player: &mut Playback,
    save_notice: Option<&str>,
    polar_log_scale: bool,
    shown_drivers_key: &mut Option<(u64, C3Lesion, usize)>,
) {
    let max_action = player.decision().map_or(
        w.get_duck_action_labels().row_count().saturating_sub(1) as i32,
        |d| d.action_count.saturating_sub(1) as i32,
    );
    let action = w.get_duck_action().clamp(0, max_action) as usize;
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
        polar_log_scale,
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
        // Keep "Decision {tick} ..." prefix intact for inspection tests.
        w.set_duck_inspect_status(
            format!(
                "Decision {}  ·  Bias {bias:+.2}  ·  Pre-tanh {sum:+.2}  ·  Out {:+.2}  ·  {posture}{lesion_tag}{save_tag}",
                d.tick, d.outputs[action]
            )
            .into(),
        );
        w.set_duck_units(ModelRc::new(VecModel::from(units.to_vec())));
        w.set_duck_unit_scale(units.iter().map(|v| v.abs()).fold(0.0001, f32::max));
        w.set_duck_memory_units(ModelRc::new(VecModel::from(d.memory_units().to_vec())));
        w.set_duck_memory_summary(d.memory_summary().into());
        w.set_duck_signal(ModelRc::new(VecModel::from(player.signal(action))));
        w.set_duck_signal_scale(1.);
        let scale = if polar_log_scale {
            super::decision::PolarScale::Log
        } else {
            super::decision::PolarScale::Linear
        };
        w.set_duck_polar(d.polar_image(scale));
        let drivers_key = player.drivers_identity(action);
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
            *shown_drivers_key = Some(drivers_key);
        } else if !player.has_pending_attribution() || *shown_drivers_key != Some(drivers_key) {
            w.set_duck_drivers(Default::default());
            *shown_drivers_key = None;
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
        w.set_duck_memory_summary(format!("{} memory", spacewars_ai::c3::RECURRENT_UNITS).into());
        w.set_duck_signal(Default::default());
        w.set_duck_polar(Default::default());
        w.set_duck_drivers(Default::default());
        *shown_drivers_key = None;
    }
}
