//! Multi-frame rehearsal contact-sheet collector and compositor for
//! `engine-client --stage-session` (`snapshot_strip: 2..=4`).
//!
//! Captures read-only offscreen frames during a `cue` or `step` without
//! mutating simulation state, prioritizes frames where speech bubbles or
//! narrator subtitles are visible alongside evenly spaced motion frames and
//! the final frame, box-downsamples to crisp half-resolution tiles with tiny
//! timestamp badges, and writes a single composite PNG contact sheet.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use engine_client::film_media::audio::SIM_HZ;

use super::runner::{SlintOffscreenCanvas, StageTickObserver, StageWorld};

const MAX_CANDIDATES: usize = 16;
const INITIAL_STRIDE_TICKS: u64 = 12; // 0.20 s at 60 Hz
const SPEECH_PERIODIC_TICKS: u64 = 45; // 0.75 s while speech stays visible
const MAX_STRIDE_TICKS: u64 = 600;
const DIVIDER_PX: u32 = 2;
const DIVIDER_RGB: [u8; 3] = [36, 41, 56];
const MATTE_RGB: [u8; 3] = [12, 14, 22];

#[derive(Debug, Clone)]
struct CapturedTile {
    sim_tick: u64,
    speech_active: bool,
    rgb: Vec<u8>,
}

/// Read-only tick observer capturing bounded half-resolution RGB tiles across
/// a `cue` or `step` for multi-frame rehearsal inspection.
pub(crate) struct StripCollector<'a> {
    canvas: &'a mut SlintOffscreenCanvas,
    width: u32,
    height: u32,
    tile_w: u32,
    tile_h: u32,
    requested_panels: usize,
    stride_ticks: u64,
    last_sampled_tick: Option<u64>,
    last_speech_state: bool,
    last_speech_capture_tick: Option<u64>,
    candidates: Vec<CapturedTile>,
}

impl<'a> StripCollector<'a> {
    pub(crate) fn new(
        canvas: &'a mut SlintOffscreenCanvas,
        width: u32,
        height: u32,
        requested_panels: u8,
    ) -> Self {
        let tile_w = (width / 2).max(1);
        let tile_h = (height / 2).max(1);
        Self {
            canvas,
            width,
            height,
            tile_w,
            tile_h,
            requested_panels: usize::from(requested_panels).clamp(2, 4),
            stride_ticks: INITIAL_STRIDE_TICKS,
            last_sampled_tick: None,
            last_speech_state: false,
            last_speech_capture_tick: None,
            candidates: Vec::with_capacity(MAX_CANDIDATES),
        }
    }

    fn decimate(&mut self) {
        if self.candidates.len() < 4 {
            return;
        }
        let mut kept = Vec::with_capacity(self.candidates.len() / 2 + 2);
        let mut kept_speech = false;
        let mut fallback_speech: Option<usize> = None;
        for (idx, tile) in self.candidates.iter().enumerate() {
            if idx % 2 == 0 {
                if tile.speech_active {
                    kept_speech = true;
                }
                kept.push(idx);
            } else if tile.speech_active && fallback_speech.is_none() {
                fallback_speech = Some(idx);
            }
        }
        if !kept_speech && let Some(speech_idx) = fallback_speech {
            kept.push(speech_idx);
            kept.sort_unstable();
        }
        let mut new_candidates = Vec::with_capacity(kept.len());
        let mut old = std::mem::take(&mut self.candidates);
        let keep_set: BTreeSet<usize> = kept.into_iter().collect();
        for (idx, tile) in old.drain(..).enumerate() {
            if keep_set.contains(&idx) {
                new_candidates.push(tile);
            }
        }
        self.candidates = new_candidates;
        self.stride_ticks = self.stride_ticks.saturating_mul(2).min(MAX_STRIDE_TICKS);
    }

    fn capture(&mut self, world: &StageWorld, force: bool) {
        let tick = world.sim_tick();
        let speech_active = world.has_active_speech() || world.active_subtitle().is_some();

        if !force {
            let speech_rising = speech_active && !self.last_speech_state;
            let speech_periodic = speech_active
                && self
                    .last_speech_capture_tick
                    .is_none_or(|t| tick.saturating_sub(t) >= SPEECH_PERIODIC_TICKS);
            let stride_due = self
                .last_sampled_tick
                .is_none_or(|t| tick.saturating_sub(t) >= self.stride_ticks);
            self.last_speech_state = speech_active;
            if !(self.candidates.is_empty() || speech_rising || speech_periodic || stride_due) {
                return;
            }
        } else {
            self.last_speech_state = speech_active;
        }

        let caption = world.active_subtitle();
        let camera = world.camera_transform();
        let full_rgb = self
            .canvas
            .render_stage_frame(world.scenario(), caption, camera.as_ref());
        let thumb =
            downsample_half_rgb(full_rgb, self.width, self.height, self.tile_w, self.tile_h);

        if self
            .candidates
            .last()
            .is_some_and(|last| last.sim_tick == tick)
        {
            let last = self.candidates.last_mut().expect("non-empty candidates");
            last.speech_active = speech_active;
            last.rgb = thumb;
        } else {
            if self.candidates.len() >= MAX_CANDIDATES {
                self.decimate();
            }
            self.candidates.push(CapturedTile {
                sim_tick: tick,
                speech_active,
                rgb: thumb,
            });
        }
        self.last_sampled_tick = Some(tick);
        if speech_active {
            self.last_speech_capture_tick = Some(tick);
        }
    }

    /// Finalizes the contact sheet by capturing the ending frozen frame,
    /// picking the best `2..=4` chronological tiles (prioritizing mid-speech
    /// bubbles + motion spread + end state), writing the composite PNG to
    /// `file`, and returning each panel's `sim_seconds` timestamp.
    pub(crate) fn finish_to_png(
        mut self,
        world: &StageWorld,
        file: File,
        path: &Path,
    ) -> Result<Vec<f64>, String> {
        self.capture(world, true);
        if self.candidates.len() <= 1 {
            let caption = world.active_subtitle();
            let camera = world.camera_transform();
            self.canvas.write_stage_png_to_file(
                world.scenario(),
                caption,
                camera.as_ref(),
                file,
                path,
            )?;
            return Ok(vec![round_2(world.sim_tick() as f64 / SIM_HZ as f64)]);
        }

        let speech_flags: Vec<bool> = self.candidates.iter().map(|c| c.speech_active).collect();
        let selected_indices = select_strip_indices(&speech_flags, self.requested_panels);
        let selected: Vec<&CapturedTile> = selected_indices
            .iter()
            .map(|&idx| &self.candidates[idx])
            .collect();
        let timestamps: Vec<f64> = selected
            .iter()
            .map(|tile| round_2(tile.sim_tick as f64 / SIM_HZ as f64))
            .collect();

        let (out_w, out_h, composed) = compose_contact_sheet(&selected, self.tile_w, self.tile_h);
        write_rgb_png(file, path, out_w, out_h, &composed)?;
        Ok(timestamps)
    }
}

impl StageTickObserver for StripCollector<'_> {
    fn observe_tick(&mut self, world: &StageWorld) {
        self.capture(world, false);
    }
}

/// Selects up to `requested` (`2..=4`) chronological candidate indices:
/// always retains the final frame (`len - 1`), prioritizes visible speech/caption
/// frames so dialogue bubbles under zoom are never missed, and fills remaining
/// slots with maximally spread chronological points for motion arcs.
pub(crate) fn select_strip_indices(speech_flags: &[bool], requested: usize) -> Vec<usize> {
    let total = speech_flags.len();
    if total <= requested {
        return (0..total).collect();
    }
    let last = total - 1;
    let mut selected = BTreeSet::new();
    selected.insert(last);

    let speech_indices: Vec<usize> = (0..last).filter(|&i| speech_flags[i]).collect();
    if !speech_indices.is_empty() {
        let speech_slots = if requested <= 2 {
            1
        } else {
            (requested - 2).min(speech_indices.len()).min(2)
        };
        if speech_slots == 1 {
            selected.insert(speech_indices[speech_indices.len() / 2]);
        } else {
            selected.insert(speech_indices[speech_indices.len() / 3]);
            selected.insert(speech_indices[(2 * speech_indices.len()) / 3]);
        }
    }

    // Prefer earliest frame next if room remains so takeoff/start is visible.
    if selected.len() < requested {
        selected.insert(0);
    }

    // Fill any remaining slots with greedy farthest-point coverage across 0..last.
    while selected.len() < requested {
        let mut best_idx = None;
        let mut best_dist = 0usize;
        for cand in 0..last {
            if selected.contains(&cand) {
                continue;
            }
            let min_dist = selected
                .iter()
                .map(|&s| s.abs_diff(cand))
                .min()
                .unwrap_or(usize::MAX);
            if min_dist > best_dist {
                best_dist = min_dist;
                best_idx = Some(cand);
            }
        }
        let Some(pick) = best_idx else {
            break;
        };
        selected.insert(pick);
    }

    selected.into_iter().collect()
}

/// Crisp 2×2 box downsample from `(src_w, src_h)` RGB24 to `(dst_w, dst_h)`.
fn downsample_half_rgb(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut dst = vec![0u8; dw * dh * 3];
    if sw == 0 || sh == 0 || src.len() < sw * sh * 3 {
        return dst;
    }
    for y in 0..dh {
        let sy0 = (y * 2).min(sh - 1);
        let sy1 = (sy0 + 1).min(sh - 1);
        let row0 = sy0 * sw * 3;
        let row1 = sy1 * sw * 3;
        let dst_row = y * dw * 3;
        for x in 0..dw {
            let sx0 = (x * 2).min(sw - 1);
            let sx1 = (sx0 + 1).min(sw - 1);
            let i00 = row0 + sx0 * 3;
            let i01 = row0 + sx1 * 3;
            let i10 = row1 + sx0 * 3;
            let i11 = row1 + sx1 * 3;
            let o = dst_row + x * 3;
            for c in 0..3 {
                let sum = u16::from(src[i00 + c])
                    + u16::from(src[i01 + c])
                    + u16::from(src[i10 + c])
                    + u16::from(src[i11 + c]);
                dst[o + c] = ((sum + 2) >> 2) as u8;
            }
        }
    }
    dst
}

fn compose_contact_sheet(tiles: &[&CapturedTile], tile_w: u32, tile_h: u32) -> (u32, u32, Vec<u8>) {
    let cols = 2u32;
    let rows = if tiles.len() <= 2 { 1u32 } else { 2u32 };
    let out_w = tile_w * cols + DIVIDER_PX * (cols - 1);
    let out_h = tile_h * rows + DIVIDER_PX * (rows - 1);
    let mut canvas = vec![0u8; (out_w as usize) * (out_h as usize) * 3];

    // Fill background with matte color, then paint dividers.
    for px in canvas.chunks_exact_mut(3) {
        px.copy_from_slice(&MATTE_RGB);
    }
    // Vertical divider
    for y in 0..out_h {
        for dx in 0..DIVIDER_PX {
            let x = tile_w + dx;
            let idx = ((y * out_w + x) * 3) as usize;
            canvas[idx..idx + 3].copy_from_slice(&DIVIDER_RGB);
        }
    }
    // Horizontal divider when 2 rows
    if rows == 2 {
        for dy in 0..DIVIDER_PX {
            let y = tile_h + dy;
            for x in 0..out_w {
                let idx = ((y * out_w + x) * 3) as usize;
                canvas[idx..idx + 3].copy_from_slice(&DIVIDER_RGB);
            }
        }
    }

    for (panel_idx, tile) in tiles.iter().enumerate().take(4) {
        let col = (panel_idx as u32) % cols;
        let row = (panel_idx as u32) / cols;
        let ox = col * (tile_w + DIVIDER_PX);
        let oy = row * (tile_h + DIVIDER_PX);
        let row_bytes = (tile_w as usize) * 3;
        for y in 0..tile_h {
            let src_start = (y as usize) * row_bytes;
            let dst_start = (((oy + y) * out_w + ox) * 3) as usize;
            canvas[dst_start..dst_start + row_bytes]
                .copy_from_slice(&tile.rgb[src_start..src_start + row_bytes]);
        }
        let label = format!(
            "#{} {:.1}s",
            panel_idx + 1,
            tile.sim_tick as f64 / SIM_HZ as f64
        );
        draw_badge(&mut canvas, out_w, out_h, ox + 6, oy + 6, &label);
    }

    (out_w, out_h, canvas)
}

/// Draws a tiny crisp high-contrast 5×7 bitmap micro-label pill (`#1 12.4s`)
/// in the top-left corner of a contact-sheet tile.
fn draw_badge(buf: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, text: &str) {
    let scale = 2u32;
    let char_adv = 6 * scale;
    let pad_x = 5u32;
    let pad_y = 4u32;
    let box_w = (text.len() as u32) * char_adv + pad_x * 2 - scale;
    let box_h = 7 * scale + pad_y * 2;
    let x1 = (x0 + box_w).min(w);
    let y1 = (y0 + box_h).min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    for y in y0..y1 {
        for x in x0..x1 {
            let border = x == x0 || x + 1 == x1 || y == y0 || y + 1 == y1;
            let color = if border {
                [142, 160, 192]
            } else {
                [11, 14, 24]
            };
            let idx = ((y * w + x) * 3) as usize;
            buf[idx..idx + 3].copy_from_slice(&color);
        }
    }

    let mut cx = x0 + pad_x;
    let cy = y0 + pad_y;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5u32 {
                if (bits & (1 << (4 - col))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cx + col * scale + sx;
                            let py = cy + (row as u32) * scale + sy;
                            if px < x1.saturating_sub(1) && py < y1.saturating_sub(1) {
                                let idx = ((py * w + px) * 3) as usize;
                                buf[idx..idx + 3].copy_from_slice(&[244, 247, 255]);
                            }
                        }
                    }
                }
            }
        }
        cx = cx.saturating_add(char_adv);
    }
}

const fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        _ => [0x00; 7],
    }
}

fn write_rgb_png(
    file: File,
    path: &Path,
    width: u32,
    height: u32,
    rgb: &[u8],
) -> Result<(), String> {
    let mut buf = BufWriter::new(file);
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| {
            format!(
                "failed writing strip PNG header {}: {error}",
                path.display()
            )
        })?;
        writer.write_image_data(rgb).map_err(|error| {
            format!(
                "failed writing strip PNG pixels {}: {error}",
                path.display()
            )
        })?;
        writer
            .finish()
            .map_err(|error| format!("failed finishing strip PNG {}: {error}", path.display()))?;
    }
    buf.flush()
        .map_err(|error| format!("failed flushing strip PNG {}: {error}", path.display()))?;
    Ok(())
}

fn round_2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_strip_indices_prioritizes_speech_and_keeps_end_frame() {
        // 10 frames: speech active on frames 2, 3, 4; final frame 9 is silent post-speech.
        let speech = [
            false, false, true, true, true, false, false, false, false, false,
        ];
        let p2 = select_strip_indices(&speech, 2);
        assert_eq!(p2.len(), 2);
        assert_eq!(*p2.last().unwrap(), 9);
        assert!(p2.iter().any(|&i| speech[i]));

        let p4 = select_strip_indices(&speech, 4);
        assert_eq!(p4.len(), 4);
        assert_eq!(p4[0], 0);
        assert_eq!(*p4.last().unwrap(), 9);
        assert!(p4.windows(2).all(|w| w[0] < w[1]));
        assert!(p4.iter().any(|&i| speech[i]));

        // Non-speech motion spread across 12 frames returns 4 strictly increasing frames.
        let motion = [false; 12];
        let m4 = select_strip_indices(&motion, 4);
        assert_eq!(m4.len(), 4);
        assert_eq!(m4[0], 0);
        assert_eq!(*m4.last().unwrap(), 11);
        assert!(m4.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn contact_sheet_dimensions_and_downsampling_are_exact() {
        let full = vec![120u8; 640 * 360 * 3];
        let half = downsample_half_rgb(&full, 640, 360, 320, 180);
        assert_eq!(half.len(), 320 * 180 * 3);
        assert!(half.iter().all(|&b| b == 120));

        let t0 = CapturedTile {
            sim_tick: 60,
            speech_active: true,
            rgb: half.clone(),
        };
        let t1 = CapturedTile {
            sim_tick: 120,
            speech_active: false,
            rgb: half.clone(),
        };
        let t2 = CapturedTile {
            sim_tick: 180,
            speech_active: false,
            rgb: half,
        };
        let (w2, h2, buf2) = compose_contact_sheet(&[&t0, &t1], 320, 180);
        assert_eq!((w2, h2), (642, 180));
        assert_eq!(buf2.len(), (w2 * h2 * 3) as usize);

        let (w3, h3, buf3) = compose_contact_sheet(&[&t0, &t1, &t2], 320, 180);
        assert_eq!((w3, h3), (642, 362));
        assert_eq!(buf3.len(), (w3 * h3 * 3) as usize);
    }
}
