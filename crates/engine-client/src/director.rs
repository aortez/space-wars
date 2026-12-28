//! Leased high-level `DirectorGoal` management and scripted testbed controllers.
//!
//! Enforces strict control precedence (**Human input > active TTL lease >
//! autonomous fallback**), counts down leases deterministically in 60 Hz
//! simulation ticks (pausing cleanly when the host pauses), and translates
//! executive directives into ordinary game controls for both 60 Hz C3 neural
//! brains and scripted testbed controllers without changing game rules.

use std::collections::BTreeMap;

use engine_common::{
    RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive, RenderText, TextAnchor,
    brain_controls::{CreatureControls, ShipControls, TankControls},
};
use engine_core::Vec2;
use engine_rapier::spaceling::SpacelingSnapshot;
use scenario_spacewars::surface_sortie::{
    LandingPhase, free_flight::FreeFlightObservation, ship_episode::ShipOrders,
};
use spacewars_control::{
    DirectorDirective, DirectorEmote, DirectorGoal, SceneLeaseStatus, SceneState, SpeechBubbleStyle,
};

use crate::render::Viewport;

pub(crate) const SIM_HZ: u64 = 60;
/// Continuous settled ticks inside `arrival_radius` required for `dwell` on
/// Clock Duck and Spaceling Lab (1.0 s at 60 Hz).
pub(crate) const CREATURE_DWELL_TICKS: u32 = 60;
/// Continuous settled ticks inside `arrival_radius` required for `dwell` on
/// Spacewars on-foot pilots (3.0 s at 60 Hz, matching Spacewars flag-claim dwell).
pub(crate) const PILOT_DWELL_TICKS: u32 = 180;
/// Maximum linear speed (m/s) counted as settled while accumulating `dwell`.
pub(crate) const DWELL_MAX_SPEED: f32 = 1.0;

/// Metadata for a lease removed by expiration or explicit `scene clear`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExpiredLease {
    pub actor: String,
    pub human_overridden: bool,
}

/// Live execution status reported in `SceneActor.lease.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaseEvalStatus {
    Active,
    Arrived,
    Blocked,
    TargetLost,
    HumanOverride,
}

impl LeaseEvalStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Arrived => "arrived",
            Self::Blocked => "blocked",
            Self::TargetLost => "target_lost",
            Self::HumanOverride => "human_override",
        }
    }
}

/// One active bounded-TTL director lease on a live actor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveLease {
    pub lease_id: u64,
    pub goal: DirectorGoal,
    pub remaining_ticks: u64,
    pub latched_self_pos: Option<[f32; 2]>,
    /// Per-member latched `self` origins for flock-wide directives (e.g. `clock.crow`).
    pub per_member_self_pos: BTreeMap<usize, [f32; 2]>,
    pub status: LeaseEvalStatus,
    /// True once the directed actor has been observed alive/present during this
    /// lease so `exit` transitions to terminal `arrived` upon departure rather
    /// than `blocked`.
    pub saw_actor_active: bool,
    /// Latched when a human provides manual control input so the lease stays
    /// yielded in `human_override` until replaced by a new `scene direct`,
    /// cleared, or expired.
    pub human_overridden: bool,
    /// Consecutive 60 Hz ticks settled inside `arrival_radius` for `dwell`.
    pub dwell_ticks: u32,
    /// True after emitting one `interact_held` pulse for `board_ship`/`exit_ship`
    /// so the next tick releases cleanly and honors the transfer edge detector.
    pub transfer_edge_sent: bool,
    /// Previous tick's jump output for scripted edge-triggered jumpers (Clock Duck).
    pub prev_jump_held: bool,
    /// Ticks elapsed while executing an `emote` beat.
    pub emote_tick: u32,
    /// True once a one-shot emote (such as a crow hop/flap) has been triggered
    /// for this lease.
    pub emote_dispatched: bool,
}

impl ActiveLease {
    pub(crate) fn new(lease_id: u64, goal: DirectorGoal, self_pos: Option<[f32; 2]>) -> Self {
        let ticks = (u64::from(goal.ttl_ms) * SIM_HZ).div_ceil(1000).max(1);
        Self {
            lease_id,
            goal,
            remaining_ticks: ticks,
            latched_self_pos: self_pos,
            per_member_self_pos: BTreeMap::new(),
            status: LeaseEvalStatus::Active,
            saw_actor_active: self_pos.is_some(),
            human_overridden: false,
            dwell_ticks: 0,
            transfer_edge_sent: false,
            prev_jump_held: false,
            emote_tick: 0,
            emote_dispatched: false,
        }
    }

    pub(crate) fn remaining_ms(&self) -> u32 {
        ((self.remaining_ticks.saturating_mul(1000)) / SIM_HZ).min(u64::from(u32::MAX)) as u32
    }

    pub(crate) fn to_status(&self) -> SceneLeaseStatus {
        SceneLeaseStatus {
            lease_id: self.lease_id,
            directive: self.goal.directive.as_str().into(),
            target: self.goal.target.format_compact(),
            status: self.status.as_str().into(),
            remaining_ms: self.remaining_ms(),
        }
    }

    /// True for one-shot transition directives (`exit_ship`, `board_ship`,
    /// `exit`) once completed so they never re-trigger or drive a later visit.
    pub(crate) fn is_terminal_complete(&self) -> bool {
        matches!(
            self.goal.directive,
            DirectorDirective::ExitShip | DirectorDirective::BoardShip | DirectorDirective::Exit
        ) && self.status == LeaseEvalStatus::Arrived
    }

    /// True while this lease is actively allowed to issue 60 Hz controls.
    pub(crate) fn is_executing(&self) -> bool {
        !self.human_overridden && !self.is_terminal_complete()
    }

    /// Latches human takeover on this lease until replaced, cleared, or expired.
    pub(crate) fn latch_human_override(&mut self) {
        self.human_overridden = true;
        self.status = LeaseEvalStatus::HumanOverride;
        self.transfer_edge_sent = false;
        self.dwell_ticks = 0;
    }

    /// Advances or resets consecutive dwell progress and returns whether the
    /// required dwell duration has been satisfied.
    pub(crate) fn update_dwell(
        &mut self,
        in_radius: bool,
        settled: bool,
        required_ticks: u32,
    ) -> bool {
        if in_radius && settled {
            self.dwell_ticks = self.dwell_ticks.saturating_add(1);
        } else {
            self.dwell_ticks = 0;
        }
        self.dwell_ticks >= required_ticks.max(1)
    }

    pub(crate) fn arrival_radius(&self, default_meters: f32) -> f32 {
        self.goal.arrival_radius.unwrap_or(default_meters)
    }

    pub(crate) fn stand_off(&self, default_meters: f32) -> f32 {
        self.goal.stand_off.unwrap_or(default_meters)
    }

    pub(crate) fn weapons_free(&self) -> bool {
        self.goal.weapons_free.unwrap_or(matches!(
            self.goal.directive,
            DirectorDirective::Engage | DirectorDirective::Escort
        ))
    }
}

/// Per-scenario registry of active TTL leases keyed by canonical actor ID.
#[derive(Debug, Default, Clone)]
pub(crate) struct LeaseTable {
    next_lease_id: u64,
    leases: BTreeMap<String, ActiveLease>,
}

impl LeaseTable {
    pub(crate) fn set(
        &mut self,
        actor: impl Into<String>,
        goal: DirectorGoal,
        self_pos: Option<[f32; 2]>,
    ) -> SceneLeaseStatus {
        let actor = actor.into();
        self.next_lease_id = self.next_lease_id.wrapping_add(1).max(1);
        let lease = ActiveLease::new(self.next_lease_id, goal, self_pos);
        let status = lease.to_status();
        self.leases.insert(actor, lease);
        status
    }

    pub(crate) fn clear(&mut self, actor: Option<&str>) -> Vec<ExpiredLease> {
        match actor {
            Some(id) => {
                let mut removed = Vec::new();
                if let Some(lease) = self.leases.remove(id) {
                    removed.push(ExpiredLease {
                        actor: id.to_owned(),
                        human_overridden: lease.human_overridden,
                    });
                }
                // Also clear prefixed children (e.g. `clock.crow` clears `clock.crow:0`, ...).
                let prefix = format!("{id}:");
                let keys: Vec<String> = self
                    .leases
                    .keys()
                    .filter(|k| k.starts_with(&prefix))
                    .cloned()
                    .collect();
                for key in keys {
                    if let Some(lease) = self.leases.remove(&key) {
                        removed.push(ExpiredLease {
                            actor: key,
                            human_overridden: lease.human_overridden,
                        });
                    }
                }
                removed
            }
            None => {
                let removed: Vec<ExpiredLease> = self
                    .leases
                    .iter()
                    .map(|(actor, lease)| ExpiredLease {
                        actor: actor.clone(),
                        human_overridden: lease.human_overridden,
                    })
                    .collect();
                self.leases.clear();
                removed
            }
        }
    }

    pub(crate) fn get(&self, actor: &str) -> Option<&ActiveLease> {
        self.leases.get(actor)
    }

    pub(crate) fn get_mut(&mut self, actor: &str) -> Option<&mut ActiveLease> {
        self.leases.get_mut(actor)
    }

    pub(crate) fn status(&self, actor: &str) -> Option<SceneLeaseStatus> {
        self.leases.get(actor).map(ActiveLease::to_status)
    }

    pub(crate) fn set_status(&mut self, actor: &str, status: LeaseEvalStatus) {
        if let Some(lease) = self.leases.get_mut(actor) {
            lease.status = status;
        }
    }

    /// Latches `human_override` on an active non-terminal lease for `actor`.
    pub(crate) fn latch_human_override(&mut self, actor: &str) -> bool {
        if let Some(lease) = self.leases.get_mut(actor)
            && !lease.is_terminal_complete()
        {
            lease.latch_human_override();
            return true;
        }
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.leases.is_empty()
    }

    /// Advances all leases by one 60 Hz simulation tick and removes expired
    /// entries, returning metadata for the leases that expired.
    pub(crate) fn tick_all(&mut self) -> Vec<ExpiredLease> {
        let mut expired = Vec::new();
        self.leases.retain(|actor, lease| {
            lease.remaining_ticks = lease.remaining_ticks.saturating_sub(1);
            if lease.remaining_ticks == 0 {
                expired.push(ExpiredLease {
                    actor: actor.clone(),
                    human_overridden: lease.human_overridden,
                });
                false
            } else {
                true
            }
        });
        expired
    }
}

/// Computes a standoff waypoint along the actor-to-target vector so `follow`
/// and `escort` directives hold a clean separation without colliding.
pub(crate) fn standoff_point(actor_pos: Vec2, target_pos: Vec2, stand_off: f32) -> Vec2 {
    if stand_off <= 1e-3 {
        return target_pos;
    }
    let delta = actor_pos - target_pos;
    let dist = delta.length();
    if dist > 1e-3 {
        target_pos + (delta / dist) * stand_off
    } else {
        target_pos + Vec2::new(0.0, stand_off)
    }
}

/// Scripted testbed duck controller translating a world-space goal (plus
/// optional facing target and expressive beat) into ordinary [`CreatureControls`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn scripted_duck_controls(
    pos: Vec2,
    vel: Vec2,
    energy: f32,
    grounded: bool,
    current_facing: f32,
    prev_jump_held: bool,
    goal_pos: Vec2,
    arrival_radius: f32,
    face_dir: Option<f32>,
    emote: Option<DirectorEmote>,
    emote_tick: u32,
) -> CreatureControls {
    let dx = goal_pos.x - pos.x;
    let dy = goal_pos.y - pos.y;
    let dist = dx.hypot(dy);
    if dist <= arrival_radius {
        if let Some(beat) = emote {
            match beat {
                DirectorEmote::Hop => {
                    let want_jump = !prev_jump_held && grounded && emote_tick.is_multiple_of(40);
                    let turn = face_dir
                        .filter(|dir| *dir * current_facing < 0.0)
                        .map_or(0, |dir| (dir.signum() * 140.0) as i16);
                    return CreatureControls {
                        move_milli: turn,
                        jump: want_jump,
                        run: false,
                        dive: false,
                    };
                }
                DirectorEmote::Dive => {
                    let dir = face_dir.unwrap_or(current_facing).signum();
                    let active_beat = emote_tick % 90 < 28;
                    return CreatureControls {
                        move_milli: if active_beat {
                            (dir * 650.0) as i16
                        } else {
                            (-vel.x * 200.0).clamp(-350.0, 350.0) as i16
                        },
                        jump: false,
                        run: false,
                        dive: active_beat,
                    };
                }
                DirectorEmote::Flap | DirectorEmote::Look => {}
            }
        }
        // Turn cleanly toward an optional facing target via a gentle movement nudge.
        if let Some(want_face) = face_dir
            && want_face.abs() > 1e-3
            && want_face * current_facing < 0.0
            && vel.x.abs() < 2.0
        {
            return CreatureControls {
                move_milli: (want_face.signum() * 160.0) as i16,
                jump: false,
                run: false,
                dive: false,
            };
        }
        // Gentle counter-braking to settle inside the arrival envelope.
        let brake = (-vel.x * 0.25).clamp(-0.5, 0.5);
        return CreatureControls {
            move_milli: (brake * 1000.0).round() as i16,
            jump: false,
            run: false,
            dive: false,
        };
    }
    let desired_dir = (dx / arrival_radius.max(1.0)).clamp(-1.0, 1.0);
    // Conserve stamina on long stage walks: only sprint when far and energy > 25%.
    let want_run = dx.abs() > arrival_radius * 4.0 && energy > 0.25;
    // Duck jump is strictly rising-edge triggered: release for one tick before
    // tapping again when climbing steps or clearing obstacles.
    let want_jump =
        !prev_jump_held && grounded && (dy > 1.8 || (dx.abs() > 2.5 && vel.x.abs() < 0.35));
    let want_dive = !grounded && dy < -3.0 && vel.y > -2.0;
    CreatureControls {
        move_milli: (desired_dir * 1000.0).round() as i16,
        jump: want_jump,
        run: want_run,
        dive: want_dive,
    }
}

/// Active ephemeral in-world speech bubble anchored to a live actor ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveSpeechBubble {
    pub text: String,
    pub style: SpeechBubbleStyle,
    pub remaining_ticks: u64,
}

/// Per-hosted-scenario table of bounded-TTL in-world speech/thought bubbles.
#[derive(Debug, Default, Clone)]
pub(crate) struct SpeechBubbleTable {
    bubbles: BTreeMap<String, ActiveSpeechBubble>,
}

impl SpeechBubbleTable {
    pub(crate) fn set(
        &mut self,
        actor: impl Into<String>,
        text: &str,
        style: SpeechBubbleStyle,
        ttl_ms: u32,
    ) -> Option<String> {
        let key = actor.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.bubbles.remove(&key);
            return None;
        }
        let ticks = (u64::from(ttl_ms) * SIM_HZ).div_ceil(1000).max(1);
        let owned = trimmed.to_owned();
        self.bubbles.insert(
            key,
            ActiveSpeechBubble {
                text: owned.clone(),
                style,
                remaining_ticks: ticks,
            },
        );
        Some(owned)
    }

    pub(crate) fn clear(&mut self, actor: Option<&str>) {
        match actor {
            Some(id) => {
                self.bubbles.remove(id);
                let prefix = format!("{id}:");
                self.bubbles.retain(|k, _| !k.starts_with(&prefix));
            }
            None => self.bubbles.clear(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.bubbles.is_empty()
    }

    pub(crate) fn tick_all(&mut self) {
        self.bubbles.retain(|_, bubble| {
            bubble.remaining_ticks = bubble.remaining_ticks.saturating_sub(1);
            bubble.remaining_ticks > 0
        });
    }

    pub(crate) fn annotate_scene(&self, state: &mut SceneState) {
        if self.bubbles.is_empty() {
            return;
        }
        for actor in &mut state.actors {
            if let Some(bubble) = self.bubbles.get(&actor.id) {
                actor.saying = Some(bubble.text.clone());
            }
        }
    }
}

/// High z-layer placing ephemeral comic bubbles cleanly above stage art.
const SPEECH_BUBBLE_LAYER: i32 = 220;
const SPEECH_FONT_PX: f32 = 16.0;
const SPEECH_WRAP_COLS: usize = 26;

fn wrap_speech_lines(text: &str, max_cols: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let word_len = word.chars().count();
        if current.is_empty() {
            if word_len <= max_cols {
                current.push_str(word);
            } else {
                let mut chunk = String::new();
                for ch in word.chars() {
                    if chunk.chars().count() >= max_cols {
                        lines.push(std::mem::take(&mut chunk));
                    }
                    chunk.push(ch);
                }
                current = chunk;
            }
        } else if current.chars().count() + 1 + word_len <= max_cols {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
        if lines.len() >= 4 {
            break;
        }
    }
    if !current.is_empty() && lines.len() < 4 {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(text.trim().to_owned());
    }
    lines
}

fn rounded_rect_points(cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> Vec<RenderPoint> {
    let r = r.min(hw * 0.45).min(hh * 0.45).max(0.0);
    let mut pts = Vec::with_capacity(16);
    let corners = [
        (cx + hw - r, cy + hh - r, 0.0_f32),
        (cx - hw + r, cy + hh - r, std::f32::consts::FRAC_PI_2),
        (cx - hw + r, cy - hh + r, std::f32::consts::PI),
        (
            cx + hw - r,
            cy - hh + r,
            std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (ox, oy, start) in corners {
        for step in 0..=3 {
            let a = start + (step as f32 / 3.0) * std::f32::consts::FRAC_PI_2;
            pts.push(RenderPoint::new(ox + r * a.cos(), oy + r * a.sin()));
        }
    }
    pts
}

fn circle_points(cx: f32, cy: f32, r: f32) -> Vec<RenderPoint> {
    (0..10)
        .map(|i| {
            let a = (i as f32 / 10.0) * std::f32::consts::TAU;
            RenderPoint::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Draws active comic speech/thought/shout bubbles above speaking actors in
/// world space so both software and GPU + Slint text overlays present them cleanly.
pub(crate) fn overlay_speech_bubbles(
    frames: &mut [RenderFrame],
    viewport: Viewport,
    state: &SceneState,
    bubbles: &SpeechBubbleTable,
) {
    if bubbles.is_empty() || frames.is_empty() {
        return;
    }
    let aspect = viewport.aspect_ratio().max(0.1);
    let vp_height = viewport.height.max(120.0);
    for frame in frames.iter_mut() {
        let bounds = frame.camera.world_bounds(aspect);
        let world_h = (bounds.max.y - bounds.min.y).max(1.0);
        let world_per_px = world_h / vp_height;
        let font_px = SPEECH_FONT_PX;
        let line_h = font_px * 1.28 * world_per_px;
        let char_w = font_px * 0.56 * world_per_px;
        let pad_x = font_px * 0.7 * world_per_px;
        let pad_y = font_px * 0.55 * world_per_px;
        let margin = font_px * 0.9 * world_per_px;
        let head_lift = world_h * 0.11;

        for actor in &state.actors {
            let Some(bubble) = bubbles.bubbles.get(&actor.id) else {
                continue;
            };
            let anchor_x = actor.pos[0];
            let anchor_y = actor.pos[1];
            if anchor_x < bounds.min.x - 10.0
                || anchor_x > bounds.max.x + 10.0
                || anchor_y < bounds.min.y - 10.0
                || anchor_y > bounds.max.y + 10.0
            {
                continue;
            }
            let lines = wrap_speech_lines(&bubble.text, SPEECH_WRAP_COLS);
            let max_chars = lines
                .iter()
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(1)
                .max(3) as f32;
            let hw = (max_chars * char_w * 0.5 + pad_x).min((bounds.max.x - bounds.min.x) * 0.42);
            let hh = (lines.len() as f32 * line_h * 0.5 + pad_y).max(line_h * 0.8);

            let desired_cx = anchor_x;
            let desired_cy = anchor_y + head_lift + hh;
            let cx = desired_cx.clamp(bounds.min.x + margin + hw, bounds.max.x - margin - hw);
            let cy = desired_cy.clamp(bounds.min.y + margin + hh, bounds.max.y - margin - hh);

            let (fill, border, text_color) = match bubble.style {
                SpeechBubbleStyle::Speech => (
                    RenderColor::rgba(252.0 / 255.0, 249.0 / 255.0, 238.0 / 255.0, 0.94),
                    RenderColor::rgba(30.0 / 255.0, 32.0 / 255.0, 42.0 / 255.0, 0.96),
                    RenderColor::rgba(22.0 / 255.0, 24.0 / 255.0, 34.0 / 255.0, 1.0),
                ),
                SpeechBubbleStyle::Thought => (
                    RenderColor::rgba(232.0 / 255.0, 244.0 / 255.0, 1.0, 0.92),
                    RenderColor::rgba(66.0 / 255.0, 98.0 / 255.0, 146.0 / 255.0, 0.92),
                    RenderColor::rgba(28.0 / 255.0, 44.0 / 255.0, 72.0 / 255.0, 1.0),
                ),
                SpeechBubbleStyle::Shout => (
                    RenderColor::rgba(1.0, 242.0 / 255.0, 186.0 / 255.0, 0.96),
                    RenderColor::rgba(196.0 / 255.0, 48.0 / 255.0, 32.0 / 255.0, 1.0),
                    RenderColor::rgba(42.0 / 255.0, 18.0 / 255.0, 12.0 / 255.0, 1.0),
                ),
            };

            let corner_r = match bubble.style {
                SpeechBubbleStyle::Shout => 0.25 * line_h,
                SpeechBubbleStyle::Thought => 0.7 * line_h,
                SpeechBubbleStyle::Speech => 0.45 * line_h,
            };
            let stroke_w = (match bubble.style {
                SpeechBubbleStyle::Shout => 2.5,
                _ => 1.6,
            }) * world_per_px;

            // Pointer tail (triangle for speech/shout, stepping dots for thought).
            let tip_x = anchor_x.clamp(cx - hw * 0.85, cx + hw * 0.85);
            let tip_y = (anchor_y + head_lift * 0.35).min(cy - hh - 0.1 * line_h);
            match bubble.style {
                SpeechBubbleStyle::Thought => {
                    let mid_x = (cx + tip_x) * 0.5;
                    let mid_y = (cy - hh + tip_y) * 0.5;
                    for (px, py, r) in [
                        (mid_x, mid_y + 0.18 * line_h, 0.24 * line_h),
                        (tip_x, tip_y + 0.12 * line_h, 0.15 * line_h),
                    ] {
                        let mut dot = RenderPolygon::filled(circle_points(px, py, r), fill);
                        dot.stroke = Some(engine_common::Stroke::new(border, stroke_w));
                        frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(dot));
                    }
                }
                SpeechBubbleStyle::Speech | SpeechBubbleStyle::Shout => {
                    let base_x = anchor_x.clamp(cx - hw * 0.55, cx + hw * 0.55);
                    let tail_hw = (0.35 * line_h).min(hw * 0.3);
                    let mut tail = RenderPolygon::filled(
                        vec![
                            RenderPoint::new(base_x - tail_hw, cy - hh + stroke_w),
                            RenderPoint::new(base_x + tail_hw, cy - hh + stroke_w),
                            RenderPoint::new(tip_x, tip_y),
                        ],
                        fill,
                    );
                    tail.stroke = Some(engine_common::Stroke::new(border, stroke_w));
                    frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(tail));
                }
            }

            // Main comic bubble body.
            let mut body =
                RenderPolygon::filled(rounded_rect_points(cx, cy, hw, hh, corner_r), fill);
            body.stroke = Some(engine_common::Stroke::new(border, stroke_w));
            frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(body));

            // Centered lines of text inside the bubble.
            let total_text_h = lines.len() as f32 * line_h;
            let top_y = cy + total_text_h * 0.5 - line_h * 0.5;
            for (idx, line) in lines.iter().enumerate() {
                let ly = top_y - idx as f32 * line_h;
                frame.push_primitive(
                    SPEECH_BUBBLE_LAYER + 1,
                    RenderPrimitive::Text(RenderText {
                        position: RenderPoint::new(cx, ly),
                        text: line.clone(),
                        color: text_color,
                        size: font_px,
                        anchor: TextAnchor::Center,
                    }),
                );
            }
        }
    }
}

/// Scripted testbed Clock Tank controller translating a world-space move goal
/// and optional fire target into ordinary [`TankControls`].
///
/// Uses the Scorched Earth turret convention (`barrel_dir = (facing * cos(elev), sin(elev))`
/// where positive `aim_milli` increases `elevation` regardless of `facing`).
pub(crate) fn scripted_tank_controls(
    pos: Vec2,
    elevation: f32,
    facing: f32,
    goal_pos: Option<Vec2>,
    fire_target: Option<Vec2>,
    weapons_free: bool,
    arrival_radius: f32,
) -> TankControls {
    let drive_milli = if let Some(goal) = goal_pos {
        let dx = goal.x - pos.x;
        if dx.abs() <= arrival_radius {
            0
        } else {
            ((dx / (arrival_radius * 1.5).max(1.0)).clamp(-1.0, 1.0) * 1000.0).round() as i16
        }
    } else {
        0
    };

    let (aim_milli, power_milli, fire) = if weapons_free && let Some(target) = fire_target {
        let delta = target - pos;
        let dx_forward = delta.x * facing;
        let dist = delta.length().max(1.0);
        if dx_forward > 0.5 {
            // Simple ballistic lob along the tank's firing hemisphere:
            // loft slightly above direct line of sight, clamped to valid barrel elevation.
            let desired_elev = (delta.y + 0.28 * dist)
                .atan2(dx_forward)
                .clamp(6.0_f32.to_radians(), 84.0_f32.to_radians());
            let elev_err = desired_elev - elevation;
            let aim_cmd = (elev_err * 3.0).clamp(-1.0, 1.0);
            let desired_power = (dist / 85.0).clamp(0.25, 1.0);
            let power_cmd = ((desired_power - 0.5) * 2.0).clamp(-1.0, 1.0);
            let aligned = elev_err.abs() < 0.14;
            (
                (aim_cmd * 1000.0).round() as i16,
                (power_cmd * 1000.0).round() as i16,
                aligned,
            )
        } else {
            (0, 0, false)
        }
    } else {
        (0, 0, false)
    };

    TankControls {
        drive_milli,
        aim_milli,
        power_milli,
        fire,
    }
}

/// Spacewars ship steering law matching `ship_training::steer_toward_direction`:
/// positive `horizontal` (`turn_milli > 0`) steers clockwise (decreasing `angle`).
fn steer_ship_toward(angle: f32, spin: f32, desired_angle: f32, kp: f32, kd: f32) -> (f32, f32) {
    let err = wrap_angle(desired_angle - angle);
    let turn = (-err * kp + spin * kd).clamp(-1.0, 1.0);
    (turn, err)
}

/// Scripted testbed Spacewars ship controller translating [`ShipOrders`] into
/// ordinary [`ShipControls`] (no physics shortcuts).
pub(crate) fn scripted_ship_controls(
    flight: &FreeFlightObservation,
    orders: &ShipOrders,
    arrival_radius: f32,
) -> ShipControls {
    let pos = flight.ship.position;
    let vel = flight.ship.velocity;
    let angle = flight.ship.angle;
    let spin = flight.ship.spin;
    let nose = Vec2::new(-angle.sin(), angle.cos());

    // Priority 1: when engaging with no explicit nav goal, point at fire target and fire.
    if orders.weapons_free
        && let Some(target) = orders.fire_target
        && !orders.has_nav_goal
    {
        let rel_pos = target.position - pos;
        let dist = rel_pos.length().max(1.0);
        let lead = target.position + (target.velocity - vel) * (dist / 160.0).clamp(0.0, 1.2);
        let to_lead = lead - pos;
        let desired_angle = (-to_lead.x).atan2(to_lead.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.2, 0.45);
        let aligned = err.abs() < 0.14;
        let thrust: f32 = if dist > 90.0 && err.abs() < 0.5 {
            0.75
        } else if dist < 45.0 {
            0.0
        } else {
            0.3
        };
        let brake: f32 = if dist < 45.0 && vel.length() > 4.0 {
            0.7
        } else {
            0.0
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: dist > 160.0 && err.abs() < 0.25,
            laser: aligned && dist < 230.0,
            cannon: aligned && dist < 180.0,
        };
    }

    if !orders.has_nav_goal {
        let brake: f32 = if vel.length() > 0.5 { 0.8 } else { 0.0 };
        let turn = (spin * 0.6).clamp(-1.0, 1.0);
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: 0,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    let rel_pos = orders.nav_goal - pos;
    let rel_vel = vel - orders.nav_goal_velocity;
    let dist = rel_pos.length();

    // Landing mode: hold landed brake ONLY when already parked at the requested
    // destination (not when taking off from another planet to fly elsewhere).
    if orders.want_land
        && flight.landing.phase == LandingPhase::Landed
        && dist <= arrival_radius.max(24.0)
    {
        return ShipControls {
            turn_milli: 0,
            thrust_milli: 0,
            brake_milli: 1000,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    if orders.want_land && dist < 24.0 {
        let outward = if (pos - flight.planet_motion.position).length_squared() > 1e-4 {
            (pos - flight.planet_motion.position).normalized()
        } else {
            Vec2::Y
        };
        let desired_angle = (-outward.x).atan2(outward.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
        let radial_speed = rel_vel.dot(outward);
        let thrust: f32 = if err.abs() < 0.35 && radial_speed < -2.2 {
            ((-radial_speed - 1.5) * 0.35).clamp(0.15, 0.85)
        } else {
            0.0
        };
        let brake: f32 = if err.abs() < 0.35 && rel_vel.length() > 1.0 {
            0.8
        } else {
            0.2
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    // PD velocity-shaping toward `nav_goal` while compensating for gravity.
    let desired_speed = (dist * 0.45).min(if orders.want_land { 28.0 } else { 42.0 });
    let desired_vel = if dist > 1e-3 {
        (rel_pos / dist) * desired_speed
    } else {
        Vec2::ZERO
    };
    let accel_cmd = (desired_vel - rel_vel) * 1.6 - flight.gravity;
    let accel_mag = accel_cmd.length();
    let (turn, thrust, brake): (f32, f32, f32) =
        if dist <= arrival_radius && rel_vel.length() <= 2.0 {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.9)
        } else if accel_mag > 0.5 {
            let desired_angle = (-accel_cmd.x).atan2(accel_cmd.y);
            let (turn, _) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
            let alignment = nose.dot(accel_cmd / accel_mag);
            let thrust = if alignment > 0.45 {
                (accel_mag / 26.0).clamp(0.15, 1.0) * alignment
            } else {
                0.0
            };
            let brake = if alignment < -0.25 && rel_vel.length() > 4.0 {
                0.75
            } else {
                0.0
            };
            (turn, thrust, brake)
        } else {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.6)
        };

    let (laser, cannon) = if orders.weapons_free
        && let Some(target) = orders.fire_target
    {
        let to_target = target.position - pos;
        let tdist = to_target.length().max(1.0);
        let aligned = nose.dot(to_target / tdist) > 0.96;
        (aligned && tdist < 230.0, aligned && tdist < 180.0)
    } else {
        (false, false)
    };

    ShipControls {
        turn_milli: (turn * 1000.0).round() as i16,
        thrust_milli: (thrust * 1000.0).round() as u16,
        brake_milli: (brake * 1000.0).round() as u16,
        wings: !orders.want_land && dist > 180.0 && thrust > 0.6,
        laser,
        cannon,
    }
}

/// Scripted testbed on-foot spaceling controller translating a world-space
/// goal on a curved/flat gravity surface into ordinary `(walk, jump, grip)`.
pub(crate) fn scripted_spaceling_controls(
    snap: &SpacelingSnapshot,
    gravity: Vec2,
    goal_pos: Vec2,
    want_grip: bool,
    arrival_radius: f32,
) -> (f32, bool, bool) {
    let up = if gravity.length_squared() > 1e-4 {
        (-gravity).normalized()
    } else {
        Vec2::Y
    };
    let right = Vec2::new(up.y, -up.x);
    let delta = goal_pos - snap.motion.position;
    let tangential = delta.dot(right);
    let vertical = delta.dot(up);
    let dist = delta.length();
    if dist <= arrival_radius {
        return (0.0, snap.needs_get_up(), want_grip);
    }
    let walk = (tangential / arrival_radius.max(0.8)).clamp(-1.0, 1.0);
    let tangent_speed = snap.motion.linear_velocity.dot(right);
    let jump = snap.needs_get_up()
        || (snap.grounded()
            && (vertical > 1.2 || (tangential.abs() > 1.5 && tangent_speed.abs() < 0.15)));
    (walk, jump, want_grip)
}

fn wrap_angle(mut radians: f32) -> f32 {
    while radians > std::f32::consts::PI {
        radians -= std::f32::consts::TAU;
    }
    while radians < -std::f32::consts::PI {
        radians += std::f32::consts::TAU;
    }
    radians
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::DirectorTarget;

    #[test]
    fn lease_table_counts_down_deterministically_and_expires() {
        let mut table = LeaseTable::default();
        let status = table.set(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point { pos: [10.0, -30.0] },
                100,
            ),
            Some([0.0, -30.0]),
        );
        assert_eq!(status.lease_id, 1);
        assert_eq!(status.directive, "go_to");
        assert_eq!(status.status, "active");
        // 100 ms at 60 Hz => ceil(6.0) = 6 ticks.
        assert_eq!(table.get("clock.duck").unwrap().remaining_ticks, 6);
        for _ in 0..5 {
            assert!(table.tick_all().is_empty());
        }
        assert_eq!(
            table.tick_all(),
            vec![ExpiredLease {
                actor: "clock.duck".to_owned(),
                human_overridden: false,
            }]
        );
        assert!(table.get("clock.duck").is_none());
    }

    #[test]
    fn lease_table_clears_exact_prefix_and_all() {
        let mut table = LeaseTable::default();
        let goal = DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 5_000);
        let s0 = table.set("clock.crow:0", goal.clone(), None);
        let s1 = table.set("clock.crow:1", goal.clone(), None);
        let s2 = table.set("clock.duck", goal, None);
        assert_eq!([s0.lease_id, s1.lease_id, s2.lease_id], [1, 2, 3]);

        let cleared_crows = table.clear(Some("clock.crow"));
        assert_eq!(cleared_crows.len(), 2);
        assert!(table.get("clock.duck").is_some());

        assert!(table.latch_human_override("clock.duck"));
        assert!(!table.get("clock.duck").unwrap().is_executing());
        let cleared_all = table.clear(None);
        assert_eq!(
            cleared_all,
            vec![ExpiredLease {
                actor: "clock.duck".to_owned(),
                human_overridden: true,
            }]
        );
        assert!(table.is_empty());
    }

    #[test]
    fn lease_dwell_counter_requires_continuous_settled_ticks() {
        let mut lease = ActiveLease::new(
            1,
            DirectorGoal::new(DirectorDirective::Dwell, DirectorTarget::SelfPos, 5_000),
            Some([0.0, 0.0]),
        );
        assert!(!lease.update_dwell(true, true, 3));
        assert!(!lease.update_dwell(true, true, 3));
        // Stepping outside resets the counter.
        assert!(!lease.update_dwell(false, true, 3));
        assert_eq!(lease.dwell_ticks, 0);
        assert!(!lease.update_dwell(true, true, 3));
        assert!(!lease.update_dwell(true, true, 3));
        assert!(lease.update_dwell(true, true, 3));
    }

    #[test]
    fn scripted_ship_steering_turns_toward_left_and_right_targets_and_damps_spin() {
        use engine_common::Scenario;
        use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
        use std::time::Duration;

        let mut state = SurfaceSortieScenario::init_open_space_flight(1, 1, &[]);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let base_flight = state.free_flight_observation(0).expect("open space flight");

        let make_flight = |angle: f32, spin: f32, landed: bool| {
            let mut f = base_flight.clone();
            f.ship.position = Vec2::ZERO;
            f.ship.velocity = Vec2::ZERO;
            f.ship.angle = angle;
            f.ship.spin = spin;
            f.gravity = Vec2::ZERO;
            if landed {
                f.landing.phase = LandingPhase::Landed;
            }
            f
        };

        // B5: Positive horizontal steers clockwise (decreasing angle).
        // Target to the right (+X) from upright (angle = 0) needs clockwise turn (> 0).
        let right_orders = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(60.0, 0.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: false,
            weapons_free: false,
            fire_target: None,
        };
        let right_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &right_orders, 8.0);
        assert!(
            right_ctrl.turn_milli > 500,
            "target to the right must command positive (clockwise) turn, got {}",
            right_ctrl.turn_milli
        );

        // Target to the left (-X) from upright needs counter-clockwise turn (< 0).
        let left_orders = ShipOrders {
            nav_goal: Vec2::new(-60.0, 0.0),
            ..right_orders
        };
        let left_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &left_orders, 8.0);
        assert!(
            left_ctrl.turn_milli < -500,
            "target to the left must command negative (CCW) turn, got {}",
            left_ctrl.turn_milli
        );

        // Idle spin damping: positive CCW spin needs positive clockwise counter-torque (> 0).
        let idle = ShipOrders::default();
        let damp_ccw = scripted_ship_controls(&make_flight(0.0, 1.5, false), &idle, 8.0);
        assert!(damp_ccw.turn_milli > 0);
        let damp_cw = scripted_ship_controls(&make_flight(0.0, -1.5, false), &idle, 8.0);
        assert!(damp_cw.turn_milli < 0);

        // B4: When landed on Planet A and ordered to land on distant Planet B, do NOT park with brake=1000.
        let far_land = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(0.0, 200.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: true,
            weapons_free: false,
            fire_target: None,
        };
        let takeoff = scripted_ship_controls(&make_flight(0.0, 0.0, true), &far_land, 8.0);
        assert!(
            takeoff.thrust_milli > 0 && takeoff.brake_milli < 1000,
            "land_on distant planet from landed ship must thrust for takeoff, got {takeoff:?}"
        );
    }

    #[test]
    fn scripted_tank_controls_aims_and_fires_for_both_left_and_right_facing_tanks() {
        // Right-facing tank (slot 0, facing +1) engaging target to its right.
        let right_low = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            0.1,
            1.0,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
        );
        assert!(right_low.aim_milli > 0, "must elevate toward higher arc");

        // Left-facing tank (slot 1, facing -1) engaging target to its left (B9).
        let left_low = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            0.1,
            -1.0,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
        );
        assert!(
            left_low.aim_milli > 0,
            "left-facing tank must elevate positively in local elevation convention, got {}",
            left_low.aim_milli
        );
        assert_eq!(left_low.aim_milli, right_low.aim_milli);

        // When aligned in elevation, both facing directions fire.
        let desired_elev = (0.28_f32 * 40.0).atan2(40.0);
        let right_aligned = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            desired_elev,
            1.0,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
        );
        let left_aligned = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            desired_elev,
            -1.0,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
        );
        assert!(right_aligned.fire && left_aligned.fire);
    }

    #[test]
    fn scripted_duck_conserves_stamina_faces_target_and_performs_emotes() {
        // Low stamina suppresses sprint on long runs.
        let low_energy = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            0.15,
            true,
            1.0,
            false,
            Vec2::new(40.0, -50.0),
            2.0,
            None,
            None,
            0,
        );
        assert!(low_energy.move_milli > 500 && !low_energy.run);

        let full_energy = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            0.9,
            true,
            1.0,
            false,
            Vec2::new(40.0, -50.0),
            2.0,
            None,
            None,
            0,
        );
        assert!(full_energy.run);

        // Settled duck turns gently toward a face target on the opposite side.
        let turn_left = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            Some(-10.0),
            None,
            0,
        );
        assert!(turn_left.move_milli < 0 && !turn_left.jump);

        // Emote::Hop pulses rising-edge jump; Emote::Dive pulses dive.
        let hop = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            None,
            Some(DirectorEmote::Hop),
            0,
        );
        assert!(hop.jump);
        let dive = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            None,
            Some(DirectorEmote::Dive),
            5,
        );
        assert!(dive.dive);
    }

    #[test]
    fn speech_bubble_table_ttl_and_world_overlay_render_and_clamp() {
        use spacewars_control::{
            SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorController, SceneActorKind,
        };
        let mut bubbles = SpeechBubbleTable::default();
        assert_eq!(
            bubbles.set(
                "clock.duck",
                "Wait, did you just steal my spotlight?",
                SpeechBubbleStyle::Shout,
                500,
            ),
            Some("Wait, did you just steal my spotlight?".into())
        );
        assert_eq!(
            bubbles.set("clock.crow:0", "Caw.", SpeechBubbleStyle::Thought, 500),
            Some("Caw.".into())
        );
        let mut state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 10,
            paused: false,
            game_over: false,
            clock: None,
            spacewars: None,
            actors: vec![
                SceneActor {
                    id: "clock.duck".into(),
                    kind: SceneActorKind::Duck,
                    seat: None,
                    pos: [-65.0, -50.0],
                    vel: [0.0, 0.0],
                    posture: "grounded".into(),
                    health: None,
                    energy: Some(1.0),
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("right".into()),
                    saying: None,
                    current_goal: None,
                    lease: None,
                },
                SceneActor {
                    id: "clock.crow:0".into(),
                    kind: SceneActorKind::Crow,
                    seat: None,
                    pos: [10.0, 18.0],
                    vel: [0.0, 0.0],
                    posture: "perched".into(),
                    health: None,
                    energy: None,
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("left".into()),
                    saying: None,
                    current_goal: None,
                    lease: None,
                },
            ],
        };
        bubbles.annotate_scene(&mut state);
        assert_eq!(
            state.actors[0].saying.as_deref(),
            Some("Wait, did you just steal my spotlight?")
        );
        assert_eq!(state.actors[1].saying.as_deref(), Some("Caw."));

        let mut frame = RenderFrame::default();
        frame.camera = engine_common::Camera2::new(RenderPoint::ZERO, 120.0);
        let mut frames = vec![frame];
        overlay_speech_bubbles(&mut frames, Viewport::new(800.0, 480.0), &state, &bubbles);

        let text_lines: Vec<String> = frames[0]
            .layers
            .iter()
            .flat_map(|l| &l.primitives)
            .filter_map(|p| match p {
                RenderPrimitive::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            text_lines.len() >= 3,
            "expected wrapped duck + crow lines, got {text_lines:?}"
        );
        assert!(text_lines.iter().any(|l| l == "Caw."));

        // Bubble polygons near the left wall stay clamped inside camera bounds.
        let bounds = frames[0].camera.world_bounds(800.0 / 480.0);
        let bubble_layer = frames[0]
            .layers
            .iter()
            .find(|l| l.z == SPEECH_BUBBLE_LAYER)
            .expect("speech bubble polygon layer");
        assert!(!bubble_layer.primitives.is_empty());
        for prim in &bubble_layer.primitives {
            if let RenderPrimitive::Polygon(poly) = prim {
                for pt in &poly.points {
                    assert!(pt.x >= bounds.min.x - 1.0 && pt.x <= bounds.max.x + 1.0);
                }
            }
        }

        // TTL expires after 30 ticks (500ms at 60 Hz).
        for _ in 0..30 {
            bubbles.tick_all();
        }
        assert!(bubbles.is_empty());
    }
}
