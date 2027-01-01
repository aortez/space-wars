//! Purely viewer-side RGB888 compositors for live SMB1 Cadence visualization
//! and synchronized side-by-side Cadence vs. Neural Mario racing.
//!
//! Nothing here ever mutates NES RAM, emulator timing, or neural inputs.

use std::f32::consts::TAU;

use engine_common::{NativePixelFormat, NativeVideoCrop, NativeVideoFrame, NativeVideoTiming};
use engine_nes::{ControllerButtons, NES_PALETTE_RGB565};
use smb_ai::cadence::{CadenceOverlaySnapshot, CadenceStatus};
use spacewars_ai::c3::CreatureObservation;

/// Crisp 2× upscale of the standard 256×224 visible NES viewport.
pub(crate) const NES_VIEW_W: usize = 256;
pub(crate) const NES_VIEW_H: usize = 224;
pub(crate) const NES_SCALE: usize = 2;
pub(crate) const SCALED_W: usize = NES_VIEW_W * NES_SCALE; // 512
pub(crate) const SCALED_H: usize = NES_VIEW_H * NES_SCALE; // 448

// Solo Cadence canvas dimensions (512 × 496).
pub(crate) const SOLO_HEADER_H: usize = 28;
pub(crate) const SOLO_FOOTER_H: usize = 20;
pub(crate) const SOLO_W: usize = SCALED_W;
pub(crate) const SOLO_H: usize = SOLO_HEADER_H + SCALED_H + SOLO_FOOTER_H;

// Split-screen Cadence vs. Neural Race canvas dimensions (1040 × 528).
pub(crate) const RACE_PAD_X: usize = 4;
pub(crate) const RACE_DIVIDER_W: usize = 8;
pub(crate) const RACE_HEADER_H: usize = 44;
pub(crate) const RACE_FOOTER_H: usize = 36;
pub(crate) const RACE_W: usize = RACE_PAD_X + SCALED_W + RACE_DIVIDER_W + SCALED_W + RACE_PAD_X;
pub(crate) const RACE_H: usize = RACE_HEADER_H + SCALED_H + RACE_FOOTER_H;

const BG_DARK: [u8; 3] = [11, 18, 28];
const BG_BAR: [u8; 3] = [15, 24, 38];
const BORDER_SUBTLE: [u8; 3] = [36, 54, 78];
const TEXT_PRIMARY: [u8; 3] = [234, 242, 250];
const TEXT_MUTED: [u8; 3] = [145, 168, 194];
const EMERALD: [u8; 3] = [34, 232, 134];
const EMERALD_DARK: [u8; 3] = [6, 36, 22];
const CYAN_ALT: [u8; 3] = [74, 206, 255];
const DANGER_RED: [u8; 3] = [255, 58, 92];
const DANGER_DARK: [u8; 3] = [44, 8, 16];
const AMBER: [u8; 3] = [245, 178, 42];
const VIOLET: [u8; 3] = [174, 132, 255];
const SKY_BLUE: [u8; 3] = [56, 189, 248];
const GOLD: [u8; 3] = [250, 210, 74];

/// Per-racer live telemetry rendered into the split-screen Race HUD.
#[derive(Clone, Debug, Default)]
pub(crate) struct RacerStats {
    pub label: String,
    pub world: u8,
    pub level: u8,
    pub stage_initialized: bool,
    pub x: u16,
    pub max_x: u16,
    /// Accumulated pixels from already-finished stages, banked exactly once when
    /// control enters the next stage so progress stays monotonic across flagpoles.
    pub completed_distance_px: u32,
    pub levels_cleared: u32,
    pub deaths: u32,
    pub jumps: u32,
    pub active_buttons: ControllerButtons,
}

impl RacerStats {
    /// Monotonic race progress across stages (`completed_distance_px + x`).
    pub fn total_progress_px(&self) -> i64 {
        i64::from(self.completed_distance_px) + i64::from(self.x)
    }

    pub fn level_tag(&self) -> String {
        let level_num = smb_model::profile::level_at_slot(self.world, self.level)
            .unwrap_or_else(|| self.level.saturating_add(1));
        format!("{}-{}", self.world.saturating_add(1), level_num)
    }

    pub fn px_per_jump(&self) -> u32 {
        let dist = self
            .completed_distance_px
            .saturating_add(u32::from(self.max_x));
        if self.jumps == 0 {
            dist
        } else {
            dist / self.jumps
        }
    }
}

/// Reusable RGB888 compositor for solo SMB1 Cadence play + trajectory overlay.
pub(crate) struct SmbCadenceCompositor {
    rgb: Vec<u8>,
    palette_rgb8: [[u8; 3]; 64],
}

impl SmbCadenceCompositor {
    pub fn new() -> Self {
        Self {
            rgb: vec![0; SOLO_W * SOLO_H * 3],
            palette_rgb8: build_nes_palette_rgb8(),
        }
    }

    pub fn compose(
        &mut self,
        src_frame: NativeVideoFrame<'_>,
        overlay: &CadenceOverlaySnapshot,
        show_overlay: bool,
        human_active: bool,
    ) {
        let mut canvas = RgbCanvas {
            buf: &mut self.rgb,
            width: SOLO_W,
            height: SOLO_H,
        };
        canvas.fill_rect(0, 0, SOLO_W, SOLO_HEADER_H, BG_BAR);
        canvas.fill_rect(0, SOLO_HEADER_H - 1, SOLO_W, 1, BORDER_SUBTLE);
        canvas.fill_rect(0, SOLO_HEADER_H + SCALED_H, SOLO_W, SOLO_FOOTER_H, BG_BAR);
        canvas.fill_rect(0, SOLO_HEADER_H + SCALED_H, SOLO_W, 1, BORDER_SUBTLE);

        // Expand NES visible crop (256x224 -> 512x448).
        blit_nes_2x(&mut canvas, 0, SOLO_HEADER_H, src_frame, &self.palette_rgb8);

        // Draw Cadence predictive visualization on top of the NES viewport.
        if show_overlay && !human_active {
            draw_cadence_viewport_overlay(
                &mut canvas,
                0,
                SOLO_HEADER_H,
                src_frame.visible_crop,
                overlay,
            );
        }

        // Top HUD header.
        let (pill_bg, pill_fg, pill_text) =
            if human_active || overlay.status == CadenceStatus::HumanTakeover {
                ([18, 52, 74], SKY_BLUE, "HUMAN")
            } else {
                match overlay.status {
                    CadenceStatus::Active => ([14, 58, 38], EMERALD, "CADENCE"),
                    CadenceStatus::Priming => ([64, 46, 12], AMBER, "PRIMING"),
                    CadenceStatus::Transition => ([44, 44, 62], TEXT_PRIMARY, "TRANSIT"),
                    CadenceStatus::Idle => ([34, 44, 58], TEXT_MUTED, "CADENCE"),
                    CadenceStatus::HumanTakeover => ([18, 52, 74], SKY_BLUE, "HUMAN"),
                }
            };
        draw_pill(&mut canvas, 6, 5, 62, 18, pill_bg, pill_fg, pill_text);

        let level_num = smb_model::profile::level_at_slot(overlay.world, overlay.level)
            .unwrap_or_else(|| overlay.level.saturating_add(1));
        let world_str = format!("W{}-{}", overlay.world.saturating_add(1), level_num);
        canvas.draw_text(74, 11, &world_str, TEXT_PRIMARY, 1);

        // Lookahead buffer bar (0..target_buffer_frames).
        let bar_x = 116;
        let bar_y = 9;
        let bar_w = 72;
        let bar_h = 10;
        canvas.fill_rect(bar_x, bar_y, bar_w, bar_h, [24, 34, 48]);
        canvas.stroke_rect(bar_x, bar_y, bar_w, bar_h, BORDER_SUBTLE);
        let target = overlay.target_buffer_frames.max(1);
        let fill_frac = (overlay.buffer_frames as f32 / target as f32).clamp(0.0, 1.0);
        let fill_w = ((bar_w - 2) as f32 * fill_frac).round() as usize;
        let bar_color = if overlay.buffer_frames >= 60 {
            EMERALD
        } else if overlay.buffer_frames >= 25 {
            AMBER
        } else {
            DANGER_RED
        };
        if fill_w > 0 {
            canvas.fill_rect(bar_x + 1, bar_y + 1, fill_w, bar_h - 2, bar_color);
        }
        let stats = format!(
            "BUF {:>3}F  {:>3.0}MS  ERR {}PX",
            overlay.buffer_frames, overlay.last_plan_ms, overlay.prediction_error_px
        );
        canvas.draw_text(194, 11, &stats, TEXT_PRIMARY, 1);

        let ovl_badge = if show_overlay {
            "V:OVL ON"
        } else {
            "V:OVL OFF"
        };
        let ovl_color = if show_overlay { EMERALD } else { TEXT_MUTED };
        canvas.draw_text(448, 11, ovl_badge, ovl_color, 1);

        // Bottom footer strip: active buttons + search stats + takeover prompt.
        let footer_y = SOLO_HEADER_H + SCALED_H + 6;
        draw_button_pills(
            &mut canvas,
            6,
            SOLO_HEADER_H + SCALED_H + 3,
            overlay.active_buttons,
            EMERALD,
        );
        let footer_text = if human_active || overlay.status == CadenceStatus::HumanTakeover {
            "HUMAN TAKEOVER  ·  PRESS F9 FOR CADENCE".to_string()
        } else {
            format!(
                "BEAM {}  NODES {:>5}  ·  PRESS PAD TO TAKE OVER",
                overlay.last_beam,
                format_compact_count(overlay.last_expanded)
            )
        };
        canvas.draw_text(124, footer_y, &footer_text, TEXT_MUTED, 1);
    }

    pub fn native_frame(
        &self,
        frame_id: u64,
        timing: Option<NativeVideoTiming>,
    ) -> NativeVideoFrame<'_> {
        NativeVideoFrame {
            width: SOLO_W as u32,
            height: SOLO_H as u32,
            visible_crop: NativeVideoCrop::full(SOLO_W as u32, SOLO_H as u32),
            pixel_format: NativePixelFormat::Rgb888,
            frame_id,
            pixels: &self.rgb,
            palette_rgb565: &[],
            timing,
        }
    }
}

/// Reusable RGB888 compositor for standalone SMB1 Neural play + Polar Vision radar.
pub(crate) struct SmbNeuralCompositor {
    rgb: Vec<u8>,
    palette_rgb8: [[u8; 3]; 64],
}

impl SmbNeuralCompositor {
    pub fn new() -> Self {
        Self {
            rgb: vec![0; SOLO_W * SOLO_H * 3],
            palette_rgb8: build_nes_palette_rgb8(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compose(
        &mut self,
        src_frame: NativeVideoFrame<'_>,
        label: &str,
        world: u8,
        level: u8,
        mario_x: u16,
        obs: Option<&CreatureObservation>,
        active_buttons: ControllerButtons,
        show_overlay: bool,
        human_active: bool,
    ) {
        let mut canvas = RgbCanvas {
            buf: &mut self.rgb,
            width: SOLO_W,
            height: SOLO_H,
        };
        canvas.fill_rect(0, 0, SOLO_W, SOLO_HEADER_H, BG_BAR);
        canvas.fill_rect(0, SOLO_HEADER_H - 1, SOLO_W, 1, BORDER_SUBTLE);
        canvas.fill_rect(0, SOLO_HEADER_H + SCALED_H, SOLO_W, SOLO_FOOTER_H, BG_BAR);
        canvas.fill_rect(0, SOLO_HEADER_H + SCALED_H, SOLO_W, 1, BORDER_SUBTLE);

        blit_nes_2x(&mut canvas, 0, SOLO_HEADER_H, src_frame, &self.palette_rgb8);

        if show_overlay
            && !human_active
            && let Some(obs) = obs
        {
            draw_neural_polar_radar(&mut canvas, SCALED_W - 104, SOLO_HEADER_H + 52, 96, obs);
        }

        let (pill_bg, pill_fg, pill_text) = if human_active {
            ([18, 52, 74], SKY_BLUE, "HUMAN")
        } else {
            ([48, 28, 72], VIOLET, "NEURAL")
        };
        draw_pill(&mut canvas, 6, 5, 58, 18, pill_bg, pill_fg, pill_text);

        let level_num = smb_model::profile::level_at_slot(world, level)
            .unwrap_or_else(|| level.saturating_add(1));
        let info = format!(
            "W{}-{}  X {:>4}  {}",
            world.saturating_add(1),
            level_num,
            mario_x,
            truncate_upper(label, 28)
        );
        canvas.draw_text(70, 11, &info, TEXT_PRIMARY, 1);

        let ovl_badge = if show_overlay {
            "V:OVL ON"
        } else {
            "V:OVL OFF"
        };
        let ovl_color = if show_overlay { VIOLET } else { TEXT_MUTED };
        canvas.draw_text(448, 11, ovl_badge, ovl_color, 1);

        let footer_y = SOLO_HEADER_H + SCALED_H + 6;
        draw_button_pills(
            &mut canvas,
            6,
            SOLO_HEADER_H + SCALED_H + 3,
            active_buttons,
            if human_active { SKY_BLUE } else { VIOLET },
        );
        let footer_text = if human_active {
            "HUMAN TAKEOVER  ·  PRESS F9 FOR NEURAL"
        } else {
            "POLAR C3 BRAIN  ·  PRESS PAD TO TAKE OVER"
        };
        canvas.draw_text(124, footer_y, footer_text, TEXT_MUTED, 1);
    }

    pub fn native_frame(
        &self,
        frame_id: u64,
        timing: Option<NativeVideoTiming>,
    ) -> NativeVideoFrame<'_> {
        NativeVideoFrame {
            width: SOLO_W as u32,
            height: SOLO_H as u32,
            visible_crop: NativeVideoCrop::full(SOLO_W as u32, SOLO_H as u32),
            pixel_format: NativePixelFormat::Rgb888,
            frame_id,
            pixels: &self.rgb,
            palette_rgb565: &[],
            timing,
        }
    }
}

/// Reusable RGB888 compositor for synchronized side-by-side Cadence vs. Neural racing.
pub(crate) struct SmbRaceCompositor {
    rgb: Vec<u8>,
    palette_rgb8: [[u8; 3]; 64],
}

impl SmbRaceCompositor {
    pub fn new() -> Self {
        Self {
            rgb: vec![0; RACE_W * RACE_H * 3],
            palette_rgb8: build_nes_palette_rgb8(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compose(
        &mut self,
        cadence_frame: NativeVideoFrame<'_>,
        cadence_overlay: &CadenceOverlaySnapshot,
        cadence_stats: &RacerStats,
        neural_frame: NativeVideoFrame<'_>,
        neural_obs: Option<&CreatureObservation>,
        neural_stats: &RacerStats,
        elapsed_secs: f32,
        show_overlay: bool,
    ) {
        let mut canvas = RgbCanvas {
            buf: &mut self.rgb,
            width: RACE_W,
            height: RACE_H,
        };
        canvas.fill_rect(0, 0, RACE_W, RACE_H, BG_DARK);
        canvas.fill_rect(0, 0, RACE_W, RACE_HEADER_H, BG_BAR);
        canvas.fill_rect(0, RACE_HEADER_H - 1, RACE_W, 1, BORDER_SUBTLE);
        canvas.fill_rect(0, RACE_HEADER_H + SCALED_H, RACE_W, RACE_FOOTER_H, BG_BAR);
        canvas.fill_rect(0, RACE_HEADER_H + SCALED_H, RACE_W, 1, BORDER_SUBTLE);

        let left_x = RACE_PAD_X;
        let right_x = RACE_PAD_X + SCALED_W + RACE_DIVIDER_W;
        let view_y = RACE_HEADER_H;

        // Center divider hairline.
        let div_x = RACE_PAD_X + SCALED_W + RACE_DIVIDER_W / 2;
        canvas.fill_rect(div_x, RACE_HEADER_H, 2, SCALED_H, BORDER_SUBTLE);

        // Blit both synchronized NES screens at crisp 2× nearest-neighbor scale.
        blit_nes_2x(
            &mut canvas,
            left_x,
            view_y,
            cadence_frame,
            &self.palette_rgb8,
        );
        blit_nes_2x(
            &mut canvas,
            right_x,
            view_y,
            neural_frame,
            &self.palette_rgb8,
        );

        if show_overlay {
            draw_cadence_viewport_overlay(
                &mut canvas,
                left_x,
                view_y,
                cadence_frame.visible_crop,
                cadence_overlay,
            );
            if let Some(obs) = neural_obs {
                draw_neural_polar_radar(
                    &mut canvas,
                    right_x + SCALED_W - 104,
                    view_y + 52,
                    96,
                    obs,
                );
            }
        }

        // Top Header — Left block (Cadence, x = 8..418).
        draw_pill(
            &mut canvas,
            left_x + 4,
            6,
            66,
            16,
            [14, 58, 38],
            EMERALD,
            "CADENCE",
        );
        canvas.draw_text(left_x + 76, 10, "WORLD-MODEL SEARCH", TEXT_MUTED, 1);
        let cad_line2 = format!(
            "W{}  X {:>4}  CLR {}  BUF {:>3}F  {:>3.0}MS",
            cadence_stats.level_tag(),
            cadence_stats.x,
            cadence_stats.levels_cleared,
            cadence_overlay.buffer_frames,
            cadence_overlay.last_plan_ms
        );
        canvas.draw_text(left_x + 4, 28, &cad_line2, TEXT_PRIMARY, 1);

        // Top Header — Center Race Lead & Timer (x = 434..606, clear margins on both sides).
        let delta = cadence_stats.total_progress_px() - neural_stats.total_progress_px();
        let (lead_bg, lead_fg, lead_text) = if delta.abs() < 16 {
            ([54, 46, 16], GOLD, "NECK & NECK".to_string())
        } else if delta > 0 {
            ([14, 58, 38], EMERALD, format!("CADENCE +{}PX", delta))
        } else {
            ([48, 28, 72], VIOLET, format!("NEURAL +{}PX", -delta))
        };
        let center_w = 172;
        let center_x = (RACE_W - center_w) / 2;
        canvas.fill_rect(center_x - 6, 2, center_w + 12, RACE_HEADER_H - 4, BG_DARK);
        canvas.stroke_rect(
            center_x - 6,
            2,
            center_w + 12,
            RACE_HEADER_H - 4,
            BORDER_SUBTLE,
        );
        draw_pill(
            &mut canvas,
            center_x,
            5,
            center_w,
            18,
            lead_bg,
            lead_fg,
            &lead_text,
        );
        let mins = (elapsed_secs as u32) / 60;
        let secs = elapsed_secs - (mins * 60) as f32;
        let timer_text = format!("RACE {:02}:{:04.1}", mins, secs);
        let timer_x = (RACE_W - timer_text.len() * 6) / 2;
        canvas.draw_text(timer_x, 28, &timer_text, TEXT_PRIMARY, 1);

        // Top Header — Right block (Neural, x = 626..1032, well clear of center box).
        let right_hdr_x = center_x + center_w + 18;
        draw_pill(
            &mut canvas,
            right_hdr_x,
            6,
            58,
            16,
            [48, 28, 72],
            VIOLET,
            "NEURAL",
        );
        let neural_title = format!("POLAR C3 · {}", truncate_upper(&neural_stats.label, 28));
        canvas.draw_text(right_hdr_x + 64, 10, &neural_title, TEXT_MUTED, 1);
        let neu_line2 = format!(
            "W{}  X {:>4}  CLR {}  POLAR VISION",
            neural_stats.level_tag(),
            neural_stats.x,
            neural_stats.levels_cleared
        );
        canvas.draw_text(right_hdr_x, 28, &neu_line2, TEXT_PRIMARY, 1);

        // Bottom Footer — Comparative progress bars, deaths, jump efficiency & live inputs.
        let foot_y = RACE_HEADER_H + SCALED_H;
        draw_racer_footer(
            &mut canvas,
            left_x,
            foot_y,
            SCALED_W,
            cadence_stats,
            EMERALD,
            None,
        );
        let hint = if show_overlay {
            "V:OVL ON  R:RESTART"
        } else {
            "V:OVL OFF  R:RESTART"
        };
        draw_racer_footer(
            &mut canvas,
            right_x,
            foot_y,
            SCALED_W,
            neural_stats,
            VIOLET,
            Some(hint),
        );
    }

    pub fn native_frame(
        &self,
        frame_id: u64,
        timing: Option<NativeVideoTiming>,
    ) -> NativeVideoFrame<'_> {
        NativeVideoFrame {
            width: RACE_W as u32,
            height: RACE_H as u32,
            visible_crop: NativeVideoCrop::full(RACE_W as u32, RACE_H as u32),
            pixel_format: NativePixelFormat::Rgb888,
            frame_id,
            pixels: &self.rgb,
            palette_rgb565: &[],
            timing,
        }
    }
}

fn draw_racer_footer(
    canvas: &mut RgbCanvas<'_>,
    pane_x: usize,
    foot_y: usize,
    pane_w: usize,
    stats: &RacerStats,
    accent: [u8; 3],
    right_hint: Option<&str>,
) {
    // Level progress bar across top of footer.
    let bar_x = pane_x + 4;
    let bar_y = foot_y + 5;
    let bar_w = pane_w - 8;
    let bar_h = 8;
    canvas.fill_rect(bar_x, bar_y, bar_w, bar_h, [24, 34, 48]);
    let frac = (f32::from(stats.x) / 3180.0).clamp(0.0, 1.0);
    let fill_w = (bar_w as f32 * frac).round() as usize;
    if fill_w > 0 {
        canvas.fill_rect(bar_x, bar_y, fill_w, bar_h, accent);
    }
    canvas.stroke_rect(bar_x, bar_y, bar_w, bar_h, BORDER_SUBTLE);

    // Live buttons + metrics row.
    draw_button_pills(
        canvas,
        pane_x + 4,
        foot_y + 17,
        stats.active_buttons,
        accent,
    );
    let metrics = format!(
        "DEATHS {}  JUMPS {:>3}  EFF {:>3}PX/J",
        stats.deaths,
        stats.jumps,
        stats.px_per_jump()
    );
    canvas.draw_text(pane_x + 124, foot_y + 20, &metrics, TEXT_PRIMARY, 1);

    if let Some(hint) = right_hint {
        let hint_w = hint.len() * 6;
        let hx = pane_x + pane_w.saturating_sub(hint_w + 6);
        canvas.draw_text(hx, foot_y + 20, hint, TEXT_MUTED, 1);
    }
}

fn draw_cadence_viewport_overlay(
    canvas: &mut RgbCanvas<'_>,
    vp_x: usize,
    vp_y: usize,
    crop: NativeVideoCrop,
    overlay: &CadenceOverlaySnapshot,
) {
    let Some(vis) = overlay.visual.as_ref() else {
        return;
    };
    let cam_x = i32::from(overlay.camera_x);
    let crop_x = crop.x as i32;
    let crop_y = crop.y as i32;

    // Helper: map SMB1 world (x, field_y) -> scaled RGB canvas pixel (cx, cy).
    let to_canvas = |wx: u16, wy: i16| -> Option<(i32, i32)> {
        let sx = i32::from(wx) - cam_x + 8 - crop_x;
        let sy = i32::from(wy) + 22 - crop_y;
        if sx < -24 || sx > (NES_VIEW_W as i32 + 24) || sy < -24 || sy > (NES_VIEW_H as i32 + 24) {
            return None;
        }
        Some((
            vp_x as i32 + sx * NES_SCALE as i32,
            vp_y as i32 + sy * NES_SCALE as i32,
        ))
    };

    let clip = Rect {
        x0: vp_x as i32,
        y0: vp_y as i32,
        x1: (vp_x + SCALED_W) as i32,
        y1: (vp_y + SCALED_H) as i32,
    };

    // 1. Subtle gold dashed vertical line at the collision-map frontier.
    let front_sx = vis.front_px as i32 - cam_x - crop_x;
    if front_sx > 4 && front_sx < NES_VIEW_W as i32 - 4 {
        let fx = vp_x as i32 + front_sx * NES_SCALE as i32;
        for y in (vp_y as i32 + 12..clip.y1 - 8).step_by(12) {
            canvas.blend_rect_clipped(fx, y, 2, 6, GOLD, 110, clip);
        }
    }

    // 2. Faint runner-up alternative trajectories considered by the beam search.
    for alt in &vis.alternative_trails {
        for pair in alt.windows(2) {
            if let (Some((x0, y0)), Some((x1, y1))) = (
                to_canvas(pair[0].0, pair[0].1),
                to_canvas(pair[1].0, pair[1].1),
            ) {
                canvas.blend_line_clipped(x0, y0, x1, y1, [20, 44, 64], 110, 2, clip);
                canvas.blend_line_clipped(x0, y0, x1, y1, [168, 232, 255], 130, 1, clip);
            }
        }
    }

    // 3. Predicted lethal contact markers (bright crimson X + outline).
    for &(hx, hy) in &vis.harm_points {
        if let Some((cx, cy)) = to_canvas(hx, hy) {
            draw_hazard_x(canvas, cx, cy, clip);
        }
    }

    // 4. Chosen planned trajectory from current step onward (emerald with dark halo).
    let start_idx = overlay
        .step_in_plan
        .min(vis.planned_trail.len().saturating_sub(1));
    let remaining = &vis.planned_trail[start_idx..];
    if remaining.len() >= 2 {
        // Dark contrast halo first so the trajectory pops over blue sky and dark caves.
        for pair in remaining.windows(2) {
            if let (Some((x0, y0)), Some((x1, y1))) = (
                to_canvas(pair[0].0, pair[0].1),
                to_canvas(pair[1].0, pair[1].1),
            ) {
                canvas.blend_line_clipped(x0, y0, x1, y1, EMERALD_DARK, 195, 3, clip);
            }
        }
        let segs = remaining.len().saturating_sub(1).max(1);
        for (i, pair) in remaining.windows(2).enumerate() {
            if let (Some((x0, y0)), Some((x1, y1))) = (
                to_canvas(pair[0].0, pair[0].1),
                to_canvas(pair[1].0, pair[1].1),
            ) {
                let fade = 1.0 - 0.35 * (i as f32 / segs as f32);
                let alpha = (235.0 * fade) as u8;
                canvas.blend_line_clipped(x0, y0, x1, y1, EMERALD, alpha, 2, clip);
            }
        }
        if let Some(&(ex, ey)) = remaining.last()
            && let Some((cx, cy)) = to_canvas(ex, ey)
        {
            draw_diamond(canvas, cx, cy, 5, EMERALD_DARK, clip);
            draw_diamond(
                canvas,
                cx,
                cy,
                3,
                if vis.route_found { EMERALD } else { AMBER },
                clip,
            );
        }
    }

    // 5. Crisp current Mario anchor dot.
    if let Some((mx, my)) = to_canvas(overlay.mario_x, overlay.mario_y) {
        draw_diamond(canvas, mx, my, 4, EMERALD_DARK, clip);
        draw_diamond(canvas, mx, my, 2, [255, 255, 255], clip);
    }
}

/// Renders a translucent circular Polar Vision mini-radar directly from the live
/// neural network's `CreatureObservation` (cells, hazard cells, rays, goal, velocity).
fn draw_neural_polar_radar(
    canvas: &mut RgbCanvas<'_>,
    rx: usize,
    ry: usize,
    size: usize,
    obs: &CreatureObservation,
) {
    let radius = (size as f32 * 0.5) - 2.0;
    let cx = rx as f32 + size as f32 * 0.5;
    let cy = ry as f32 + size as f32 * 0.5;
    let clip = Rect {
        x0: rx as i32,
        y0: ry as i32,
        x1: (rx + size) as i32,
        y1: (ry + size) as i32,
    };

    // Translucent dark radar disc.
    let r2 = radius * radius;
    for dy in 0..size {
        for dx in 0..size {
            let fx = (rx + dx) as f32 + 0.5 - cx;
            let fy = (ry + dy) as f32 + 0.5 - cy;
            let d2 = fx * fx + fy * fy;
            if d2 <= r2 {
                let is_ring =
                    (d2.sqrt() - radius).abs() < 1.2 || (d2.sqrt() - radius * 0.5).abs() < 0.7;
                if is_ring {
                    canvas.blend_px_clipped(
                        (rx + dx) as i32,
                        (ry + dy) as i32,
                        BORDER_SUBTLE,
                        180,
                        clip,
                    );
                } else {
                    canvas.blend_px_clipped(
                        (rx + dx) as i32,
                        (ry + dy) as i32,
                        [10, 16, 26],
                        185,
                        clip,
                    );
                }
            }
        }
    }

    // Plot log-polar solid occupancy cells (23 bands × 64 sectors) + hazard cells.
    const BANDS: usize = 23;
    const SECTORS: usize = 64;
    if obs.geometry.cells.len() == BANDS * SECTORS {
        let has_hazards = obs.geometry.hazard_cells.len() == BANDS * SECTORS;
        for band in 0..BANDS {
            let frac = (band as f32 + 0.5) / BANDS as f32;
            let dist = frac * (radius - 3.0);
            for sector in 0..SECTORS {
                let idx = band * SECTORS + sector;
                let solid = obs.geometry.cells[idx][0];
                let hazard = if has_hazards {
                    obs.geometry.hazard_cells[idx]
                } else {
                    0.0
                };
                if solid < 0.15 && hazard < 0.15 {
                    continue;
                }
                let angle = (sector as f32 + 0.5) * TAU / SECTORS as f32;
                let px = (cx + angle.cos() * dist).round() as i32;
                let py = (cy - angle.sin() * dist).round() as i32;
                if hazard >= 0.15 {
                    let alpha = (hazard.clamp(0.0, 1.0) * 230.0) as u8;
                    canvas.blend_rect_clipped(px - 1, py - 1, 3, 3, DANGER_RED, alpha, clip);
                } else {
                    let alpha = (solid.clamp(0.0, 1.0) * 185.0) as u8;
                    canvas.blend_rect_clipped(px, py, 2, 2, CYAN_ALT, alpha, clip);
                }
            }
        }
    }

    // Goal direction arrow (gold) and body velocity vector (violet).
    let gx = obs.self_goal[0];
    let gy = obs.self_goal[1];
    let g_len = (gx * gx + gy * gy).sqrt();
    if g_len > 0.02 {
        let scale = (radius * 0.72) / g_len.max(0.4);
        let tx = (cx + gx * scale).round() as i32;
        let ty = (cy - gy * scale).round() as i32;
        canvas.blend_line_clipped(cx as i32, cy as i32, tx, ty, GOLD, 235, 2, clip);
    }
    let vx = obs.self_goal[4];
    let vy = obs.self_goal[5];
    let v_len = (vx * vx + vy * vy).sqrt();
    if v_len > 0.02 {
        let tx = (cx + vx.clamp(-1.0, 1.0) * radius * 0.45).round() as i32;
        let ty = (cy - vy.clamp(-1.0, 1.0) * radius * 0.45).round() as i32;
        canvas.blend_line_clipped(cx as i32, cy as i32, tx, ty, VIOLET, 220, 1, clip);
    }

    // Center dot (Mario) and legible dark pill caption below radar.
    draw_diamond(canvas, cx as i32, cy as i32, 2, [255, 255, 255], clip);
    let label_w = 54;
    let label_x = rx + (size.saturating_sub(label_w)) / 2;
    let label_y = ry + size + 2;
    canvas.fill_rect(label_x, label_y, label_w, 11, [10, 16, 26]);
    canvas.stroke_rect(label_x, label_y, label_w, 11, BORDER_SUBTLE);
    canvas.draw_text(label_x + 12, label_y + 2, "POLAR", TEXT_PRIMARY, 1);
}

fn draw_hazard_x(canvas: &mut RgbCanvas<'_>, cx: i32, cy: i32, clip: Rect) {
    let r = 4;
    canvas.blend_line_clipped(cx - r, cy - r, cx + r, cy + r, DANGER_DARK, 220, 3, clip);
    canvas.blend_line_clipped(cx - r, cy + r, cx + r, cy - r, DANGER_DARK, 220, 3, clip);
    canvas.blend_line_clipped(cx - r, cy - r, cx + r, cy + r, DANGER_RED, 240, 1, clip);
    canvas.blend_line_clipped(cx - r, cy + r, cx + r, cy - r, DANGER_RED, 240, 1, clip);
}

fn draw_diamond(canvas: &mut RgbCanvas<'_>, cx: i32, cy: i32, r: i32, color: [u8; 3], clip: Rect) {
    for dy in -r..=r {
        let span = r - dy.abs();
        for dx in -span..=span {
            canvas.blend_px_clipped(cx + dx, cy + dy, color, 245, clip);
        }
    }
}

fn draw_pill(
    canvas: &mut RgbCanvas<'_>,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    bg: [u8; 3],
    fg: [u8; 3],
    label: &str,
) {
    canvas.fill_rect(x + 1, y, w.saturating_sub(2), h, bg);
    canvas.fill_rect(x, y + 1, w, h.saturating_sub(2), bg);
    canvas.stroke_rect(x, y, w, h, fg);
    let text_w = label.len() * 6;
    let tx = x + w.saturating_sub(text_w) / 2;
    let ty = y + h.saturating_sub(7) / 2;
    canvas.draw_text(tx, ty, label, fg, 1);
}

fn draw_button_pills(
    canvas: &mut RgbCanvas<'_>,
    x: usize,
    y: usize,
    buttons: ControllerButtons,
    accent: [u8; 3],
) {
    let items = [
        ("L", buttons.contains(ControllerButtons::LEFT)),
        ("R", buttons.contains(ControllerButtons::RIGHT)),
        ("D", buttons.contains(ControllerButtons::DOWN)),
        ("B", buttons.contains(ControllerButtons::B)),
        ("A", buttons.contains(ControllerButtons::A)),
    ];
    for (i, (lbl, on)) in items.iter().enumerate() {
        let px = x + i * 22;
        let bg = if *on { accent } else { [24, 34, 48] };
        let fg = if *on { [10, 18, 24] } else { TEXT_MUTED };
        canvas.fill_rect(px, y, 18, 13, bg);
        canvas.stroke_rect(px, y, 18, 13, if *on { accent } else { BORDER_SUBTLE });
        canvas.draw_text(px + 6, y + 3, lbl, fg, 1);
    }
}

fn blit_nes_2x(
    canvas: &mut RgbCanvas<'_>,
    dst_x: usize,
    dst_y: usize,
    frame: NativeVideoFrame<'_>,
    palette: &[[u8; 3]; 64],
) {
    let crop = frame.visible_crop;
    let stride = frame.width as usize;
    let crop_x = crop.x as usize;
    let crop_y = crop.y as usize;
    let crop_w = (crop.width as usize).min(NES_VIEW_W);
    let crop_h = (crop.height as usize).min(NES_VIEW_H);

    for row in 0..crop_h {
        let src_row = (crop_y + row) * stride + crop_x;
        let dy0 = dst_y + row * NES_SCALE;
        let dy1 = dy0 + 1;
        for col in 0..crop_w {
            let idx = usize::from(frame.pixels[src_row + col]);
            let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
            let dx0 = dst_x + col * NES_SCALE;
            canvas.set_px(dx0, dy0, rgb);
            canvas.set_px(dx0 + 1, dy0, rgb);
            canvas.set_px(dx0, dy1, rgb);
            canvas.set_px(dx0 + 1, dy1, rgb);
        }
    }
}

fn build_nes_palette_rgb8() -> [[u8; 3]; 64] {
    std::array::from_fn(|i| {
        let c = NES_PALETTE_RGB565[i];
        let r = u32::from((c >> 11) & 0x1f);
        let g = u32::from((c >> 5) & 0x3f);
        let b = u32::from(c & 0x1f);
        [
            ((r * 255 + 15) / 31) as u8,
            ((g * 255 + 31) / 63) as u8,
            ((b * 255 + 15) / 31) as u8,
        ]
    })
}

fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn truncate_upper(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in s.chars().take(max_chars) {
        out.push(ch.to_ascii_uppercase());
    }
    out
}

#[derive(Clone, Copy)]
struct Rect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

struct RgbCanvas<'a> {
    buf: &'a mut [u8],
    width: usize,
    height: usize,
}

impl RgbCanvas<'_> {
    #[inline]
    fn set_px(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let off = (y * self.width + x) * 3;
            self.buf[off] = rgb[0];
            self.buf[off + 1] = rgb[1];
            self.buf[off + 2] = rgb[2];
        }
    }

    #[inline]
    fn blend_px_clipped(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: u8, clip: Rect) {
        if x < clip.x0 || x >= clip.x1 || y < clip.y0 || y >= clip.y1 {
            return;
        }
        let ux = x as usize;
        let uy = y as usize;
        if ux >= self.width || uy >= self.height {
            return;
        }
        let off = (uy * self.width + ux) * 3;
        let a = u16::from(alpha);
        let inv = 255 - a;
        self.buf[off] = ((u16::from(rgb[0]) * a + u16::from(self.buf[off]) * inv) / 255) as u8;
        self.buf[off + 1] =
            ((u16::from(rgb[1]) * a + u16::from(self.buf[off + 1]) * inv) / 255) as u8;
        self.buf[off + 2] =
            ((u16::from(rgb[2]) * a + u16::from(self.buf[off + 2]) * inv) / 255) as u8;
    }

    fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: [u8; 3]) {
        let x_end = x.saturating_add(w).min(self.width);
        let y_end = y.saturating_add(h).min(self.height);
        for yy in y..y_end {
            for xx in x..x_end {
                let off = (yy * self.width + xx) * 3;
                self.buf[off] = rgb[0];
                self.buf[off + 1] = rgb[1];
                self.buf[off + 2] = rgb[2];
            }
        }
    }

    fn stroke_rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: [u8; 3]) {
        if w == 0 || h == 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, rgb);
        self.fill_rect(x, y + h - 1, w, 1, rgb);
        self.fill_rect(x, y, 1, h, rgb);
        self.fill_rect(x + w - 1, y, 1, h, rgb);
    }

    fn blend_rect_clipped(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        rgb: [u8; 3],
        alpha: u8,
        clip: Rect,
    ) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.blend_px_clipped(xx, yy, rgb, alpha, clip);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blend_line_clipped(
        &mut self,
        mut x0: i32,
        mut y0: i32,
        x1: i32,
        y1: i32,
        rgb: [u8; 3],
        alpha: u8,
        thickness: i32,
        clip: Rect,
    ) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let half = thickness / 2;
        loop {
            for oy in -half..=half {
                for ox in -half..=half {
                    self.blend_px_clipped(x0 + ox, y0 + oy, rgb, alpha, clip);
                }
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = err * 2;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    fn draw_text(&mut self, mut x: usize, y: usize, text: &str, rgb: [u8; 3], scale: usize) {
        let scale = scale.max(1);
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 != 0 {
                        self.fill_rect(x + col * scale, y + row * scale, scale, scale, rgb);
                    }
                }
            }
            x += 6 * scale;
        }
    }
}

/// Crisp compact 5×7 bitmap glyphs for HUD labels.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        '/' => [
            0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        '·' => [
            0b00000, 0b00000, 0b00000, 0b00100, 0b00000, 0b00000, 0b00000,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use smb_ai::cadence::CadencePlanVisual;

    use super::*;

    #[test]
    fn solo_cadence_compositor_emits_valid_rgb888_and_draws_trajectory_overlay() {
        let nes_pixels = vec![0x22_u8; 256 * 240];
        let src = NativeVideoFrame {
            width: 256,
            height: 240,
            visible_crop: NativeVideoCrop {
                x: 0,
                y: 8,
                width: 256,
                height: 224,
            },
            pixel_format: NativePixelFormat::Indexed8Rgb565,
            frame_id: 42,
            pixels: &nes_pixels,
            palette_rgb565: &NES_PALETTE_RGB565,
            timing: None,
        };
        let visual = Arc::new(CadencePlanVisual {
            plan_id: 1,
            planned_trail: vec![(40, 176), (80, 140), (130, 176), (180, 176)],
            alternative_trails: vec![vec![(40, 176), (70, 160), (110, 176)]],
            harm_points: vec![(112, 176)],
            goal_x: 240,
            front_px: 220,
            plan_ms: 24.5,
            expanded: 12_340,
            beam_used: 384,
            route_found: true,
        });
        let ov = CadenceOverlaySnapshot {
            status: CadenceStatus::Active,
            camera_x: 0,
            mario_x: 40,
            mario_y: 176,
            world: 0,
            level: 0,
            step_in_plan: 0,
            visual: Some(visual),
            buffer_frames: 110,
            target_buffer_frames: 120,
            last_plan_ms: 24.5,
            last_expanded: 12_340,
            last_beam: 384,
            prediction_error_px: 0,
            active_buttons: ControllerButtons::RIGHT | ControllerButtons::B,
            ..CadenceOverlaySnapshot::default()
        };

        let mut comp_off = SmbCadenceCompositor::new();
        comp_off.compose(src, &ov, false, false);
        let frame_off = comp_off.native_frame(42, None);
        assert!(frame_off.has_valid_layout());

        let mut comp_on = SmbCadenceCompositor::new();
        comp_on.compose(src, &ov, true, false);
        let frame_on = comp_on.native_frame(42, None);
        assert!(frame_on.has_valid_layout());
        assert_ne!(
            frame_off.pixels, frame_on.pixels,
            "enabling Cadence overlay must visibly paint trajectory and hazard markers"
        );
    }

    #[test]
    fn race_compositor_emits_valid_side_by_side_rgb888_frame() {
        let nes_pixels = vec![0x22_u8; 256 * 240];
        let src = NativeVideoFrame {
            width: 256,
            height: 240,
            visible_crop: NativeVideoCrop {
                x: 0,
                y: 8,
                width: 256,
                height: 224,
            },
            pixel_format: NativePixelFormat::Indexed8Rgb565,
            frame_id: 7,
            pixels: &nes_pixels,
            palette_rgb565: &NES_PALETTE_RGB565,
            timing: None,
        };
        let mut comp = SmbRaceCompositor::new();
        let cad_stats = RacerStats {
            label: "Cadence".into(),
            x: 640,
            max_x: 640,
            jumps: 5,
            ..RacerStats::default()
        };
        let neu_stats = RacerStats {
            label: "smb-gym-v3".into(),
            x: 520,
            max_x: 520,
            jumps: 12,
            ..RacerStats::default()
        };
        let obs = CreatureObservation::default();
        comp.compose(
            src,
            &CadenceOverlaySnapshot::default(),
            &cad_stats,
            src,
            Some(&obs),
            &neu_stats,
            12.4,
            true,
        );
        let frame = comp.native_frame(7, None);
        assert!(frame.has_valid_layout());
        assert_eq!(frame.width as usize, RACE_W);
        assert_eq!(frame.height as usize, RACE_H);
    }
}
