//! Pure replay timeline log, bookmark tracking, tick-exact rewind truncation,
//! and canonical [`StagePlayScript`] export for interactive stage sessions.

use spacewars_control::{
    STAGE_MAX_BEATS, STAGE_SESSION_MAX_BOOKMARKS, STAGE_SESSION_MAX_ENTRIES, StageBeat,
    StagePlayScript, StageSessionBookmark, StageSessionHistoryEntry, validate_bookmark_name,
};

use super::audio::{PinnedClip, SIM_HZ, seconds_to_sim_ticks};

const MAX_HOLD_TICKS_PER_BEAT: u64 = 120 * SIM_HZ; // 120.0 s

/// Single deterministic operation recorded in an interactive stage session.
#[derive(Debug, Clone)]
pub enum SessionOp {
    /// Any cue beat (`Trigger`, `Direct`, `Say`, `Caption`, `Clear`, `Brain`, `Parallel`).
    Beat(StageBeat),
    /// Exact number of 60 Hz simulation ticks stepped forward (`1..=max`).
    StepTicks(u64),
}

impl SessionOp {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Beat(beat) => beat.kind_name(),
            Self::StepTicks(_) => "step",
        }
    }
}

/// One recorded entry in the interactive session timeline.
#[derive(Debug, Clone)]
pub struct RecordedEntry {
    pub op: SessionOp,
    pub start_tick: u64,
    pub end_tick: u64,
    pub summary: String,
    /// Immutable PCM buffers captured when this entry first executed, pinned
    /// for as long as the entry survives so rewinds and final renders are
    /// immune to cache eviction or external TTS drift.
    pub pinned_audio: Vec<PinnedClip>,
}

/// Outcome of truncating [`SessionTimeline`] prior to deterministic replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindPlan {
    pub rewound_from_tick: u64,
    pub target_tick: u64,
    pub snapped_from_tick: Option<u64>,
    pub entries_removed: usize,
    pub note: Option<String>,
}

/// Editable timeline log backing interactive step + time-travel sessions.
#[derive(Debug, Default, Clone)]
pub struct SessionTimeline {
    entries: Vec<RecordedEntry>,
    bookmarks: Vec<StageSessionBookmark>,
}

impl SessionTimeline {
    pub fn entries(&self) -> &[RecordedEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bookmarks(&self) -> &[StageSessionBookmark] {
        &self.bookmarks
    }

    pub fn push(
        &mut self,
        op: SessionOp,
        start_tick: u64,
        end_tick: u64,
        summary: String,
        pinned_audio: Vec<PinnedClip>,
    ) -> Result<(), String> {
        if self.entries.len() >= STAGE_SESSION_MAX_ENTRIES {
            return Err(format!(
                "session reached maximum timeline entry count ({STAGE_SESSION_MAX_ENTRIES}); rewind or finish first"
            ));
        }
        self.entries.push(RecordedEntry {
            op,
            start_tick,
            end_tick,
            summary,
            pinned_audio,
        });
        Ok(())
    }

    /// Truncates the timeline back to `len` entries (used for atomic rollback
    /// when a multi-beat `cue` fails mid-batch).
    pub fn truncate_to_len(&mut self, len: usize) {
        self.entries.truncate(len);
        let current_tick = self.entries.last().map_or(0, |e| e.end_tick);
        self.prune_bookmarks(current_tick);
    }

    pub fn set_bookmark(
        &mut self,
        name: &str,
        sim_tick: u64,
    ) -> Result<StageSessionBookmark, String> {
        validate_bookmark_name(name).map_err(|error| error.to_string())?;
        let trimmed = name.trim().to_owned();
        let entry_count = self.entries.len();
        if let Some(existing) = self.bookmarks.iter_mut().find(|b| b.name == trimmed) {
            existing.sim_tick = sim_tick;
            existing.entry_count = entry_count;
            return Ok(existing.clone());
        }
        if self.bookmarks.len() >= STAGE_SESSION_MAX_BOOKMARKS {
            return Err(format!(
                "session reached maximum bookmark count ({STAGE_SESSION_MAX_BOOKMARKS})"
            ));
        }
        let bm = StageSessionBookmark {
            name: trimmed,
            sim_tick,
            entry_count,
        };
        self.bookmarks.push(bm.clone());
        Ok(bm)
    }

    pub fn rewind_by_entries(
        &mut self,
        current_tick: u64,
        undo_count: usize,
    ) -> Result<RewindPlan, String> {
        if undo_count == 0 {
            return Err("rewind undo_entries must be >= 1".into());
        }
        if self.entries.is_empty() {
            return Err("timeline is already empty; nothing to undo".into());
        }
        let removed = undo_count.min(self.entries.len());
        let new_len = self.entries.len() - removed;
        self.entries.truncate(new_len);
        let target_tick = self.entries.last().map_or(0, |e| e.end_tick);
        self.prune_bookmarks(target_tick);
        Ok(RewindPlan {
            rewound_from_tick: current_tick,
            target_tick,
            snapped_from_tick: None,
            entries_removed: removed,
            note: None,
        })
    }

    pub fn rewind_to_bookmark(
        &mut self,
        current_tick: u64,
        name: &str,
    ) -> Result<RewindPlan, String> {
        let trimmed = name.trim();
        let Some(bm) = self.bookmarks.iter().find(|b| b.name == trimmed).cloned() else {
            let names: Vec<&str> = self.bookmarks.iter().map(|b| b.name.as_str()).collect();
            return Err(format!(
                "unknown bookmark {trimmed:?}; available bookmarks: {names:?}"
            ));
        };
        let before = self.entries.len();
        let keep = bm.entry_count.min(before);
        self.entries.truncate(keep);
        let entries_removed = before - keep;
        self.prune_bookmarks(bm.sim_tick);
        Ok(RewindPlan {
            rewound_from_tick: current_tick,
            target_tick: bm.sim_tick,
            snapped_from_tick: None,
            entries_removed,
            note: Some(format!("rewound to bookmark {:?}", bm.name)),
        })
    }

    pub fn rewind_to_tick(
        &mut self,
        current_tick: u64,
        requested_tick: u64,
    ) -> Result<RewindPlan, String> {
        if requested_tick > current_tick {
            return Err(format!(
                "cannot rewind forward to tick {requested_tick} (current tick is {current_tick})"
            ));
        }
        let before_len = self.entries.len();
        let mut target_tick = requested_tick;
        let mut snapped_from_tick = None;
        let mut note = None;

        if requested_tick == 0 {
            self.entries.clear();
            self.prune_bookmarks(0);
            return Ok(RewindPlan {
                rewound_from_tick: current_tick,
                target_tick: 0,
                snapped_from_tick: None,
                entries_removed: before_len,
                note: None,
            });
        }

        let mut kept: Vec<RecordedEntry> = Vec::with_capacity(before_len);
        for entry in self.entries.drain(..) {
            if entry.end_tick < requested_tick {
                kept.push(entry);
            } else if entry.start_tick == requested_tick && entry.end_tick == requested_tick {
                // Instant cues recorded at `requested_tick`: keep them if we are
                // staying at `requested_tick`, or drop if rewinding strictly earlier
                // (they are already after `requested_tick` only when `start_tick > requested_tick`).
                kept.push(entry);
            } else if entry.end_tick == requested_tick {
                kept.push(entry);
            } else if entry.start_tick < requested_tick && requested_tick < entry.end_tick {
                match entry.op {
                    SessionOp::StepTicks(_) => {
                        let new_ticks = requested_tick - entry.start_tick;
                        kept.push(RecordedEntry {
                            op: SessionOp::StepTicks(new_ticks),
                            start_tick: entry.start_tick,
                            end_tick: requested_tick,
                            summary: format!(
                                "step {new_ticks} ticks ({:.2}s)",
                                new_ticks as f64 / SIM_HZ as f64
                            ),
                            pinned_audio: Vec::new(),
                        });
                    }
                    SessionOp::Beat(ref beat) => {
                        // Do not leave a half-spoken blocking say/caption clip;
                        // snap cleanly to the beat's start tick.
                        target_tick = entry.start_tick;
                        snapped_from_tick = Some(requested_tick);
                        note = Some(format!(
                            "snapped rewind from tick {requested_tick} to tick {} (start of blocking {} beat)",
                            entry.start_tick,
                            beat.kind_name()
                        ));
                    }
                }
                break;
            } else {
                // `entry.start_tick >= requested_tick` with `entry.end_tick > requested_tick`
                // or `entry.start_tick > requested_tick`: drop this and all later entries.
                break;
            }
        }
        let entries_removed = before_len.saturating_sub(kept.len());
        self.entries = kept;
        self.prune_bookmarks(target_tick);
        Ok(RewindPlan {
            rewound_from_tick: current_tick,
            target_tick,
            snapped_from_tick,
            entries_removed,
            note,
        })
    }

    fn prune_bookmarks(&mut self, target_tick: u64) {
        let len = self.entries.len();
        self.bookmarks.retain(|b| {
            b.sim_tick < target_tick || (b.sim_tick == target_tick && b.entry_count <= len)
        });
    }

    pub fn history_entries(&self) -> Vec<StageSessionHistoryEntry> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, e)| StageSessionHistoryEntry {
                index,
                start_tick: e.start_tick,
                end_tick: e.end_tick,
                kind: e.op.kind_name().to_owned(),
                summary: e.summary.clone(),
            })
            .collect()
    }

    /// Exports the surviving timeline as a standalone tick-exact
    /// [`StagePlayScript`] by coalescing adjacent `StepTicks` runs into
    /// `StageBeat::Hold` beats. Refuses lossy or empty exports rather than
    /// silently altering simulation timing.
    pub fn export_script(&self, template: &StagePlayScript) -> Result<StagePlayScript, String> {
        let mut beats: Vec<StageBeat> = Vec::new();
        let mut pending_ticks = 0u64;

        let flush_ticks = |pending: &mut u64, out: &mut Vec<StageBeat>| -> Result<(), String> {
            while *pending > 0 {
                let chunk = (*pending).min(MAX_HOLD_TICKS_PER_BEAT);
                *pending -= chunk;
                let seconds = chunk as f32 / SIM_HZ as f32;
                if seconds_to_sim_ticks(seconds) != chunk {
                    return Err(format!(
                        "cannot export exact hold duration for {chunk} ticks without rounding drift"
                    ));
                }
                out.push(StageBeat::Hold { seconds });
            }
            Ok(())
        };

        for entry in &self.entries {
            match &entry.op {
                SessionOp::StepTicks(t) => {
                    pending_ticks = pending_ticks.saturating_add(*t);
                }
                SessionOp::Beat(beat) => {
                    flush_ticks(&mut pending_ticks, &mut beats)?;
                    beats.push(beat.clone());
                }
            }
        }
        flush_ticks(&mut pending_ticks, &mut beats)?;

        if beats.is_empty() {
            return Err(
                "cannot export an empty timeline to StagePlayScript; step or add a cue first"
                    .into(),
            );
        }
        if beats.len() > STAGE_MAX_BEATS {
            return Err(format!(
                "exported script has {} beats, exceeding StagePlayScript limit ({STAGE_MAX_BEATS})",
                beats.len()
            ));
        }

        let mut script = template.clone();
        script.beats = beats;
        script.validate().map_err(|error| error.to_string())?;
        Ok(script)
    }
}

pub fn summarize_beat(beat: &StageBeat) -> String {
    match beat {
        StageBeat::Caption { text, wait, .. } => {
            let preview: String = text.trim().chars().take(48).collect();
            format!("caption(wait={wait}): {preview:?}")
        }
        StageBeat::Trigger { event, .. } => format!("trigger {}", event.as_str()),
        StageBeat::Direct {
            actor,
            goal,
            save_lease_as,
        } => {
            let alias = save_lease_as
                .as_deref()
                .map(|a| format!(" as {a}"))
                .unwrap_or_default();
            format!(
                "direct {actor} {} {}{alias}",
                goal.directive.as_str(),
                goal.target.format_compact()
            )
        }
        StageBeat::Say {
            actor, text, wait, ..
        } => {
            let preview: String = text.trim().chars().take(40).collect();
            format!("say {actor} (wait={wait}): {preview:?}")
        }
        StageBeat::Clear { actor } => format!("clear {}", actor.as_deref().unwrap_or("all")),
        StageBeat::Brain { actor, brain } => format!("brain {actor} -> {brain}"),
        StageBeat::Camera {
            mode,
            target,
            targets,
            zoom,
            padding,
            offset,
            ease_seconds,
        } => {
            let resolved = spacewars_control::StageCameraMode::resolve(
                *mode,
                target.is_some(),
                !targets.is_empty(),
                zoom.is_some(),
                offset.is_some(),
            );
            let target_str = if !targets.is_empty() {
                let joined: Vec<String> = targets.iter().map(|t| t.format_compact()).collect();
                format!(" [{}]", joined.join(","))
            } else {
                target
                    .as_ref()
                    .map(|t| format!(" {}", t.format_compact()))
                    .unwrap_or_default()
            };
            let zoom_str = zoom.map(|z| format!(" {z:.2}x")).unwrap_or_default();
            let pad_str = padding.map(|p| format!(" pad={p:.1}m")).unwrap_or_default();
            let offset_str = offset
                .map(|[dx, dy]| format!(" offset=[{dx:.1},{dy:.1}]"))
                .unwrap_or_default();
            format!(
                "camera {}{target_str}{zoom_str}{pad_str}{offset_str} ({ease_seconds:.2}s)",
                resolved.as_str()
            )
        }
        StageBeat::Sfx {
            sound,
            volume,
            pitch,
            wait,
        } => {
            let wait_str = if *wait { ", wait=true" } else { "" };
            format!(
                "sfx {} (vol={volume:.2}, pitch={pitch:.2}{wait_str})",
                sound.as_str()
            )
        }
        StageBeat::Wait {
            condition, label, ..
        } => format!(
            "wait {}",
            label.as_deref().unwrap_or(&condition.description())
        ),
        StageBeat::Hold { seconds } => format!("hold {seconds:.2}s"),
        StageBeat::Parallel { beats } => format!("parallel({} beats)", beats.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::SpeechBubbleStyle;

    #[test]
    fn rewind_trims_steps_snaps_blocking_say_and_respects_bookmark_entry_count() {
        let mut tl = SessionTimeline::default();
        tl.push(
            SessionOp::StepTicks(120),
            0,
            120,
            "step 120".into(),
            Vec::new(),
        )
        .unwrap();
        tl.set_bookmark("at_2s", 120).unwrap();
        // Instant cue added AFTER the bookmark at the exact same tick 120.
        let instant_say = StageBeat::Say {
            actor: "clock.duck".into(),
            text: "Quack!".into(),
            ttl_ms: 4000,
            style: SpeechBubbleStyle::Speech,
            voice: None,
            rate_wpm: None,
            wait: false,
            hold_seconds: None,
        };
        tl.push(
            SessionOp::Beat(instant_say),
            120,
            120,
            "say".into(),
            Vec::new(),
        )
        .unwrap();
        // Blocking voiced say spanning [120, 240).
        let blocking_say = StageBeat::Say {
            actor: "clock.duck".into(),
            text: "A longer line.".into(),
            ttl_ms: 4000,
            style: SpeechBubbleStyle::Speech,
            voice: Some("en-us".into()),
            rate_wpm: None,
            wait: true,
            hold_seconds: None,
        };
        tl.push(
            SessionOp::Beat(blocking_say),
            120,
            240,
            "blocking say".into(),
            Vec::new(),
        )
        .unwrap();
        tl.push(
            SessionOp::StepTicks(60),
            240,
            300,
            "step 60".into(),
            Vec::new(),
        )
        .unwrap();
        tl.set_bookmark("after_line", 300).unwrap();

        // 1. Rewinding mid-step trims StepTicks(60) cleanly to StepTicks(30) at tick 270.
        let p1 = tl.rewind_to_tick(300, 270).unwrap();
        assert_eq!(p1.target_tick, 270);
        assert_eq!(p1.snapped_from_tick, None);
        assert!(matches!(
            tl.entries().last().unwrap().op,
            SessionOp::StepTicks(30)
        ));
        // Bookmark at 300 was pruned; bookmark at 120 survived.
        assert_eq!(tl.bookmarks().len(), 1);
        assert_eq!(tl.bookmarks()[0].name, "at_2s");

        // 2. Rewinding into the middle of blocking_say [120, 240) snaps cleanly to tick 120.
        let p2 = tl.rewind_to_tick(270, 180).unwrap();
        assert_eq!(p2.target_tick, 120);
        assert_eq!(p2.snapped_from_tick, Some(180));
        assert!(p2.note.as_deref().unwrap().contains("snapped rewind"));
        // StepTicks(120) and instant_say at tick 120 remain.
        assert_eq!(tl.len(), 2);

        // 3. Rewinding to bookmark "at_2s" removes instant_say fired AFTER the bookmark!
        let p3 = tl.rewind_to_bookmark(120, "at_2s").unwrap();
        assert_eq!(p3.target_tick, 120);
        assert_eq!(p3.entries_removed, 1);
        assert_eq!(tl.len(), 1);

        // 4. Rewinding to tick 50 trims StepTicks(120) to StepTicks(50) and prunes "at_2s".
        let p4 = tl.rewind_to_tick(120, 50).unwrap();
        assert_eq!(p4.target_tick, 50);
        assert!(matches!(tl.entries()[0].op, SessionOp::StepTicks(50)));
        assert!(tl.bookmarks().is_empty());
    }

    #[test]
    fn export_script_preserves_exact_1_and_2_tick_holds_and_rejects_empty() {
        let template = StagePlayScript::example_clock_play();
        let empty = SessionTimeline::default();
        assert!(
            empty.export_script(&template).is_err(),
            "empty timeline export must fail instead of inventing a fake hold"
        );

        let mut tl = SessionTimeline::default();
        tl.push(SessionOp::StepTicks(1), 0, 1, "s1".into(), Vec::new())
            .unwrap();
        tl.push(
            SessionOp::Beat(StageBeat::Clear { actor: None }),
            1,
            1,
            "clear".into(),
            Vec::new(),
        )
        .unwrap();
        tl.push(
            SessionOp::StepTicks(7202),
            1,
            7203,
            "long".into(),
            Vec::new(),
        )
        .unwrap();
        let exported = tl.export_script(&template).unwrap();
        assert_eq!(exported.beats.len(), 4);
        match exported.beats[0] {
            StageBeat::Hold { seconds } => assert_eq!(seconds_to_sim_ticks(seconds), 1),
            ref other => panic!("unexpected beat 0: {other:?}"),
        }
        match exported.beats[2] {
            StageBeat::Hold { seconds } => assert_eq!(seconds_to_sim_ticks(seconds), 7200),
            ref other => panic!("unexpected beat 2: {other:?}"),
        }
        match exported.beats[3] {
            StageBeat::Hold { seconds } => assert_eq!(seconds_to_sim_ticks(seconds), 2),
            ref other => panic!("unexpected beat 3: {other:?}"),
        }
    }

    #[test]
    fn summarize_beat_labels_offset_only_camera_as_focus() {
        let offset_only = StageBeat::Camera {
            mode: None,
            target: None,
            targets: Vec::new(),
            zoom: None,
            padding: None,
            offset: Some([12.5, -4.0]),
            ease_seconds: 0.4,
        };
        assert_eq!(
            summarize_beat(&offset_only),
            "camera focus offset=[12.5,-4.0] (0.40s)"
        );

        let bare_wide = StageBeat::Camera {
            mode: None,
            target: None,
            targets: Vec::new(),
            zoom: None,
            padding: None,
            offset: None,
            ease_seconds: 0.6,
        };
        assert_eq!(summarize_beat(&bare_wide), "camera wide (0.60s)");

        let fit = StageBeat::Camera {
            mode: None,
            target: None,
            targets: vec![
                spacewars_control::DirectorTarget::Actor {
                    id: "clock.duck".into(),
                },
                spacewars_control::DirectorTarget::Actor {
                    id: "clock.crow:0".into(),
                },
            ],
            zoom: Some(2.0),
            padding: Some(10.0),
            offset: None,
            ease_seconds: 0.5,
        };
        assert_eq!(
            summarize_beat(&fit),
            "camera fit [actor(clock.duck),actor(clock.crow:0)] 2.00x pad=10.0m (0.50s)"
        );

        let sfx = StageBeat::Sfx {
            sound: spacewars_control::StageSfxKind::Thunder,
            volume: 1.0,
            pitch: 0.9,
            wait: true,
        };
        assert_eq!(
            summarize_beat(&sfx),
            "sfx thunder (vol=1.00, pitch=0.90, wait=true)"
        );
    }
}
