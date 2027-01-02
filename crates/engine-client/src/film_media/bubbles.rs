//! Deterministic speech-bubble visibility scheduler for headless stage filming.
//!
//! Synchronizes in-world character speech bubbles with scheduled audio/turn
//! intervals without depending on Slint UI types:
//! - Defers queued voiced dialogue bubbles until their audio actually starts.
//! - Refreshes long-running utterances (>30s) before `SpeechBubbleTable`'s TTL
//!   cap expires.
//! - Clears completed voiced and blocking turns promptly so sequential dialogue
//!   never visually overlaps.

use std::collections::BTreeMap;

use spacewars_control::{
    SCENE_STATE_SCHEMA_VERSION, SPEECH_MAX_TTL_MS, SPEECH_MIN_TTL_MS, SceneSayRequest,
    SpeechBubbleStyle,
};

use super::audio::SIM_HZ;

const BUBBLE_REFRESH_INTERVAL_TICKS: u64 = 900;

/// Host interface connecting [`BubbleScheduler`] to a live hosted scenario.
pub trait BubbleHost {
    fn sync_clock(&mut self) -> Result<(), String>;
    fn has_actor(&self, actor: &str) -> bool;
    fn apply_say(&mut self, request: &SceneSayRequest) -> Result<(), String>;
    fn clear_speech(&mut self, actor: &str);
}

struct ScheduledBubble {
    id: u64,
    actor: String,
    text: String,
    style: SpeechBubbleStyle,
    start_tick: u64,
    end_tick: u64,
    shown: bool,
    next_refresh_tick: u64,
}

/// Manages scheduled, auto-refreshed, and cleanly cleared speech bubbles along
/// the 60 Hz video timeline.
#[derive(Default)]
pub struct BubbleScheduler {
    next_id: u64,
    pending: Vec<ScheduledBubble>,
    active_by_actor: BTreeMap<String, u64>,
}

impl BubbleScheduler {
    fn next_bubble_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    pub fn note_external_say(&mut self, actor: &str) {
        let trimmed = actor.trim();
        let id = self.next_bubble_id();
        self.active_by_actor.insert(trimmed.to_owned(), id);
        self.pending.retain(|b| !(b.shown && b.actor == trimmed));
    }

    pub fn note_clear(&mut self, actor: Option<&str>) {
        match actor.map(str::trim) {
            Some(id) => {
                let prefix = format!("{id}:");
                self.active_by_actor
                    .retain(|k, _| k != id && !k.starts_with(&prefix));
                self.pending
                    .retain(|b| !(b.shown && (b.actor == id || b.actor.starts_with(&prefix))));
            }
            None => {
                self.active_by_actor.clear();
                self.pending.retain(|b| !b.shown);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn schedule(
        &mut self,
        actor: &str,
        text: &str,
        style: SpeechBubbleStyle,
        start_tick: u64,
        end_tick: u64,
        now_video_tick: u64,
        host: &mut dyn BubbleHost,
    ) -> Result<(), String> {
        let actor_key = actor.trim().to_owned();
        let id = self.next_bubble_id();
        if start_tick <= now_video_tick {
            host.sync_clock()?;
            let ttl_ms = bubble_ttl_ms_for_remaining(end_tick.saturating_sub(now_video_tick));
            let req = make_say_request(&actor_key, text, style, ttl_ms);
            req.validate().map_err(|error| error.to_string())?;
            host.apply_say(&req)?;
            self.active_by_actor.insert(actor_key.clone(), id);
            self.pending.retain(|b| !(b.shown && b.actor == actor_key));
            self.pending.push(ScheduledBubble {
                id,
                actor: actor_key,
                text: text.to_owned(),
                style,
                start_tick,
                end_tick,
                shown: true,
                next_refresh_tick: now_video_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS),
            });
            Ok(())
        } else {
            let req = make_say_request(&actor_key, text, style, SPEECH_MIN_TTL_MS);
            req.validate().map_err(|error| error.to_string())?;
            if !host.has_actor(&actor_key) {
                return Err(format!(
                    "say on {actor:?} failed: actor {actor_key:?} is not currently present in scene"
                ));
            }
            self.pending.push(ScheduledBubble {
                id,
                actor: actor_key,
                text: text.to_owned(),
                style,
                start_tick,
                end_tick,
                shown: false,
                next_refresh_tick: start_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS),
            });
            Ok(())
        }
    }

    pub fn sync(&mut self, video_tick: u64, host: &mut dyn BubbleHost) -> Result<(), String> {
        // 1. Expire completed turns first so consecutive lines on the same or
        //    different actors switch cleanly with zero overlap.
        let mut i = 0;
        while i < self.pending.len() {
            if video_tick >= self.pending[i].end_tick {
                let expired = self.pending.remove(i);
                if expired.shown && self.active_by_actor.get(&expired.actor) == Some(&expired.id) {
                    host.clear_speech(&expired.actor);
                    self.active_by_actor.remove(&expired.actor);
                }
            } else {
                i += 1;
            }
        }

        // 2. Activate due deferred bubbles and refresh active bubbles that span
        //    beyond `SPEECH_MAX_TTL_MS`.
        let mut i = 0;
        while i < self.pending.len() {
            let needs_activate = !self.pending[i].shown && video_tick >= self.pending[i].start_tick;
            let needs_refresh = self.pending[i].shown
                && video_tick >= self.pending[i].next_refresh_tick
                && self.active_by_actor.get(&self.pending[i].actor) == Some(&self.pending[i].id);
            if needs_activate || needs_refresh {
                host.sync_clock()?;
                let remaining = self.pending[i].end_tick.saturating_sub(video_tick);
                let ttl_ms = bubble_ttl_ms_for_remaining(remaining);
                let req = make_say_request(
                    &self.pending[i].actor,
                    &self.pending[i].text,
                    self.pending[i].style,
                    ttl_ms,
                );
                if host.apply_say(&req).is_ok() {
                    let id = self.pending[i].id;
                    let actor = self.pending[i].actor.clone();
                    self.pending[i].shown = true;
                    self.pending[i].next_refresh_tick =
                        video_tick.saturating_add(BUBBLE_REFRESH_INTERVAL_TICKS);
                    self.active_by_actor.insert(actor.clone(), id);
                    let mut j = 0;
                    while j < self.pending.len() {
                        if j != i && self.pending[j].shown && self.pending[j].actor == actor {
                            self.pending.remove(j);
                            if j < i {
                                i -= 1;
                            }
                        } else {
                            j += 1;
                        }
                    }
                    i += 1;
                } else {
                    // Actor left the stage before deferred speech began or ended.
                    let dropped = self.pending.remove(i);
                    if self.active_by_actor.get(&dropped.actor) == Some(&dropped.id) {
                        self.active_by_actor.remove(&dropped.actor);
                    }
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }
}

pub fn bubble_ttl_ms_for_remaining(remaining_ticks: u64) -> u32 {
    remaining_ticks
        .saturating_mul(1000)
        .div_ceil(SIM_HZ)
        .clamp(u64::from(SPEECH_MIN_TTL_MS), u64::from(SPEECH_MAX_TTL_MS)) as u32
}

fn make_say_request(
    actor: &str,
    text: &str,
    style: SpeechBubbleStyle,
    ttl_ms: u32,
) -> SceneSayRequest {
    SceneSayRequest {
        schema_version: SCENE_STATE_SCHEMA_VERSION,
        actor: actor.to_owned(),
        text: text.to_owned(),
        ttl_ms,
        style,
        voice: None,
        rate_wpm: None,
        hold_ms: None,
        pad_ms: None,
        interrupt: false,
        expected_scenario_revision: None,
        timeout_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeHost {
        actors: Vec<String>,
        active: BTreeMap<String, (String, u32)>,
        apply_count: usize,
    }

    impl BubbleHost for FakeHost {
        fn sync_clock(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn has_actor(&self, actor: &str) -> bool {
            self.actors.iter().any(|a| a == actor)
        }

        fn apply_say(&mut self, request: &SceneSayRequest) -> Result<(), String> {
            if !self.has_actor(&request.actor) {
                return Err(format!("missing actor {}", request.actor));
            }
            self.apply_count += 1;
            self.active.insert(
                request.actor.clone(),
                (request.text.clone(), request.ttl_ms),
            );
            Ok(())
        }

        fn clear_speech(&mut self, actor: &str) {
            self.active.remove(actor);
        }
    }

    #[test]
    fn deferred_bubble_waits_for_start_refreshes_past_30s_and_clears_at_end() {
        let mut host = FakeHost {
            actors: vec!["clock.duck".into()],
            ..Default::default()
        };
        let mut sched = BubbleScheduler::default();
        sched
            .schedule(
                "clock.duck",
                "Long delayed monologue.",
                SpeechBubbleStyle::Speech,
                1860,
                1860 + 2000,
                0,
                &mut host,
            )
            .unwrap();
        assert!(host.active.is_empty());

        sched.sync(1859, &mut host).unwrap();
        assert!(host.active.is_empty());

        sched.sync(1860, &mut host).unwrap();
        assert_eq!(host.apply_count, 1);
        assert_eq!(
            host.active.get("clock.duck"),
            Some(&("Long delayed monologue.".into(), SPEECH_MAX_TTL_MS))
        );

        // Refresh triggers 15s (900 ticks) into the 33.3s utterance.
        sched.sync(1860 + 900, &mut host).unwrap();
        assert_eq!(host.apply_count, 2);

        // Cleared promptly at end_tick.
        sched.sync(1860 + 2000, &mut host).unwrap();
        assert!(host.active.is_empty());
    }

    #[test]
    fn external_override_and_clear_prevent_stale_bubble_clobber() {
        let mut host = FakeHost {
            actors: vec!["clock.crow:0".into()],
            ..Default::default()
        };
        let mut sched = BubbleScheduler::default();
        sched
            .schedule(
                "clock.crow:0",
                "First",
                SpeechBubbleStyle::Speech,
                0,
                100,
                0,
                &mut host,
            )
            .unwrap();
        host.active
            .insert("clock.crow:0".into(), ("Manual override".into(), 4000));
        sched.note_external_say("clock.crow:0");
        sched.sync(100, &mut host).unwrap();
        assert_eq!(
            host.active.get("clock.crow:0").map(|(t, _)| t.as_str()),
            Some("Manual override")
        );

        // Clear suppresses future refreshes for already-shown bubbles.
        sched
            .schedule(
                "clock.crow:0",
                "Cleared line",
                SpeechBubbleStyle::Speech,
                100,
                2500,
                100,
                &mut host,
            )
            .unwrap();
        host.clear_speech("clock.crow:0");
        sched.note_clear(Some("clock.crow"));
        sched.sync(1100, &mut host).unwrap();
        assert!(host.active.is_empty());
    }
}
