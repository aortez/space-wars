//! Multi-frame rehearsal contact-sheet collector and compositor for
//! `engine-client --stage-session` (`snapshot_strip: 2..=4`).
//!
//! Captures read-only offscreen frames during a `cue` or `step` without
//! mutating simulation state, tracks actually rendered speech-bubble screen
//! bounds so culled offscreen bubbles are never mistaken for visible dialogue
//! and timestamp badges automatically avoid overlapping speech bubbles or
//! narrator subtitle bars, preserves uniform simulation-time coverage under
//! decimation, and writes a single composite PNG contact sheet.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use engine_client::film_media::audio::SIM_HZ;

use super::runner::{SlintOffscreenCanvas, StageTickObserver, StageWorld};

const MAX_CANDIDATES: usize = 20;
const INITIAL_STRIDE_TICKS: u64 = 3; // 0.05 s at 60 Hz for crisp short strips
const MAX_STRIDE_TICKS: u64 = 600;
const DIVIDER_PX: u32 = 2;
const DIVIDER_RGB: [u8; 3] = [36, 41, 56];
const MATTE_RGB: [u8; 3] = [12, 14, 22];

#[derive(Debug, Clone)]
struct CapturedTile {
    sim_tick: u64,
    /// `Some(sig)` only when a speech bubble was ACTUALLY rendered on screen
    /// or a non-empty narrator subtitle was visible on this frame.
    visible_speech_sig: Option<u64>,
    /// Tile-pixel `[x0, y0, x1, y1]` regions occupied by rendered speech
    /// bubbles or the bottom narrator subtitle bar (so badges avoid them).
    occupied_rects: Vec<[f32; 4]>,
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
    last_speech_sig: u64,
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
            last_speech_sig: 0,
            candidates: Vec::with_capacity(MAX_CANDIDATES),
        }
    }

    /// Time-uniform decimation: protects index 0, the latest frame, and at
    /// least one tile for every distinct visible speech/caption signature,
    /// then drops interior frames with the smallest `sim_tick` gap to their
    /// neighbors so long multi-caption spans stay evenly represented in time.
    fn decimate(&mut self) {
        let target_len = MAX_CANDIDATES / 2;
        if self.candidates.len() <= target_len {
            return;
        }
        let mut protected = BTreeSet::new();
        protected.insert(0);
        protected.insert(self.candidates.len() - 1);

        // Protect a representative tile (preferring the middle occurrence) for
        // each distinct visible speech/caption signature.
        let mut sig_groups: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (idx, tile) in self.candidates.iter().enumerate() {
            if let Some(sig) = tile.visible_speech_sig {
                sig_groups.entry(sig).or_default().push(idx);
            }
        }
        for indices in sig_groups.values() {
            protected.insert(indices[indices.len() / 2]);
        }

        // Iteratively remove the unprotected interior tile with the smallest
        // combined time span `(next.sim_tick - prev.sim_tick)` until we hit
        // `target_len`.
        let mut alive: Vec<usize> = (0..self.candidates.len()).collect();
        while alive.len() > target_len {
            let mut drop_pos = None;
            let mut best_span = u64::MAX;
            for pos in 1..(alive.len() - 1) {
                let idx = alive[pos];
                if protected.contains(&idx) {
                    continue;
                }
                let span = self.candidates[alive[pos + 1]]
                    .sim_tick
                    .saturating_sub(self.candidates[alive[pos - 1]].sim_tick);
                if span < best_span {
                    best_span = span;
                    drop_pos = Some(pos);
                }
            }
            let Some(pos) = drop_pos else {
                // Every remaining interior tile is protected (e.g. >10 distinct
                // captions in one cue); drop the narrowest interior gap overall.
                let mut fallback_pos = None;
                let mut fallback_span = u64::MAX;
                for pos in 1..(alive.len() - 1) {
                    let span = self.candidates[alive[pos + 1]]
                        .sim_tick
                        .saturating_sub(self.candidates[alive[pos - 1]].sim_tick);
                    if span < fallback_span {
                        fallback_span = span;
                        fallback_pos = Some(pos);
                    }
                }
                match fallback_pos {
                    Some(p) => {
                        alive.remove(p);
                    }
                    None => break,
                }
                continue;
            };
            alive.remove(pos);
        }

        let keep_set: BTreeSet<usize> = alive.into_iter().collect();
        let mut old = std::mem::take(&mut self.candidates);
        self.candidates = old
            .drain(..)
            .enumerate()
            .filter_map(|(idx, tile)| keep_set.contains(&idx).then_some(tile))
            .collect();

        if let (Some(first), Some(last)) = (self.candidates.first(), self.candidates.last()) {
            let span = last.sim_tick.saturating_sub(first.sim_tick);
            let target_stride = (span / target_len as u64).max(self.stride_ticks.saturating_mul(2));
            self.stride_ticks = target_stride.min(MAX_STRIDE_TICKS);
        } else {
            self.stride_ticks = self.stride_ticks.saturating_mul(2).min(MAX_STRIDE_TICKS);
        }
    }

    fn capture(&mut self, world: &StageWorld, force: bool) {
        let tick = world.sim_tick();
        let speech_sig = world.speech_or_caption_signature();

        if !force {
            let speech_changed = speech_sig != 0 && speech_sig != self.last_speech_sig;
            let stride_due = self
                .last_sampled_tick
                .is_none_or(|t| tick.saturating_sub(t) >= self.stride_ticks);
            self.last_speech_sig = speech_sig;
            if !(self.candidates.is_empty() || speech_changed || stride_due) {
                return;
            }
        } else {
            self.last_speech_sig = speech_sig;
        }

        let caption = world.active_subtitle();
        let has_subtitle = caption.is_some_and(|t| !t.trim().is_empty());
        let camera = world.camera_transform();
        let (full_rgb, bubble_rects) =
            self.canvas
                .render_stage_frame_with_bubbles(world.scenario(), caption, camera.as_ref());
        let thumb =
            downsample_half_rgb(full_rgb, self.width, self.height, self.tile_w, self.tile_h);

        let visible_speech_sig = (!bubble_rects.is_empty() || has_subtitle).then(|| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            speech_sig.hash(&mut hasher);
            bubble_rects.len().hash(&mut hasher);
            has_subtitle.hash(&mut hasher);
            hasher.finish().max(1)
        });

        let scale_x = self.tile_w as f32 / self.width.max(1) as f32;
        let scale_y = self.tile_h as f32 / self.height.max(1) as f32;
        let mut occupied_rects: Vec<[f32; 4]> = bubble_rects
            .into_iter()
            .map(|r| {
                [
                    r[0] * scale_x,
                    r[1] * scale_y,
                    r[2] * scale_x,
                    r[3] * scale_y,
                ]
            })
            .collect();
        if has_subtitle {
            // Reserve the bottom subtitle band so badges never sit on narrator text.
            let sub_h = (self.tile_h as f32 * 0.14).max(20.0);
            occupied_rects.push([
                0.0,
                (self.tile_h as f32 - sub_h).max(0.0),
                self.tile_w as f32,
                self.tile_h as f32,
            ]);
        }

        if self
            .candidates
            .last()
            .is_some_and(|last| last.sim_tick == tick)
        {
            let last = self.candidates.last_mut().expect("non-empty candidates");
            last.visible_speech_sig = visible_speech_sig;
            last.occupied_rects = occupied_rects;
            last.rgb = thumb;
        } else {
            if self.candidates.len() >= MAX_CANDIDATES {
                self.decimate();
            }
            self.candidates.push(CapturedTile {
                sim_tick: tick,
                visible_speech_sig,
                occupied_rects,
                rgb: thumb,
            });
        }
        self.last_sampled_tick = Some(tick);
    }

    /// Finalizes the contact sheet by capturing the ending frozen frame,
    /// picking up to `requested_panels` (`2..=4`) chronological tiles
    /// (prioritizing rendered speech bubbles/subtitles + simulation-time spread
    /// + end state), writing the composite PNG to `file`, and returning each
    /// panel's exact unrounded `sim_seconds` timestamp.
    ///
    /// On 0- or 1-tick cues where fewer than 2 distinct ticks elapsed, writes a
    /// single crisp full-resolution PNG directly without redundant rendering.
    pub(crate) fn finish_to_png(
        mut self,
        world: &StageWorld,
        file: File,
        path: &Path,
    ) -> Result<Vec<f64>, String> {
        let end_tick = world.sim_tick();
        let single_tick_fallback = self.candidates.is_empty()
            || (self.candidates.len() == 1 && self.candidates[0].sim_tick == end_tick);
        if single_tick_fallback {
            let caption = world.active_subtitle();
            let camera = world.camera_transform();
            self.canvas.write_stage_png_to_file(
                world.scenario(),
                caption,
                camera.as_ref(),
                file,
                path,
            )?;
            return Ok(vec![end_tick as f64 / SIM_HZ as f64]);
        }

        self.capture(world, true);

        let meta: Vec<(u64, Option<u64>)> = self
            .candidates
            .iter()
            .map(|c| (c.sim_tick, c.visible_speech_sig))
            .collect();
        let selected_indices = select_strip_indices(&meta, self.requested_panels);
        let selected: Vec<&CapturedTile> = selected_indices
            .iter()
            .map(|&idx| &self.candidates[idx])
            .collect();
        let timestamps: Vec<f64> = selected
            .iter()
            .map(|tile| tile.sim_tick as f64 / SIM_HZ as f64)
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

/// Selects up to `requested` (`2..=4`) chronological candidate indices from
/// `(sim_tick, visible_speech_sig)` tuples:
/// - Always retains the final frame (`len - 1`).
/// - Prioritizes at least one tile per distinct visible speech/caption group
///   (distributed chronologically across groups when multiple speakers/captions
///   occur in one cue).
/// - Fills remaining slots using greedy farthest `sim_tick` distance so panels
///   span simulation time evenly even after decimation.
pub(crate) fn select_strip_indices(
    candidates: &[(u64, Option<u64>)],
    requested: usize,
) -> Vec<usize> {
    let total = candidates.len();
    if total <= requested {
        return (0..total).collect();
    }
    let last = total - 1;
    let mut selected = BTreeSet::new();
    selected.insert(last);

    // Group visible-speech candidates in `0..last` by distinct speech signature
    // in order of first appearance.
    let mut groups: Vec<(u64, Vec<usize>)> = Vec::new();
    for (idx, &(_, sig_opt)) in candidates[..last].iter().enumerate() {
        let Some(sig) = sig_opt else {
            continue;
        };
        if let Some((_, list)) = groups.iter_mut().find(|(s, _)| *s == sig) {
            list.push(idx);
        } else {
            groups.push((sig, vec![idx]));
        }
    }

    if !groups.is_empty() {
        let speech_slots = (requested.saturating_sub(1)).min(groups.len());
        if speech_slots == 1 {
            let mid_group = &groups[groups.len() / 2].1;
            selected.insert(mid_group[mid_group.len() / 2]);
        } else {
            for slot in 0..speech_slots {
                let g_idx = if speech_slots == 1 {
                    0
                } else {
                    (slot * (groups.len() - 1)) / (speech_slots - 1)
                };
                let indices = &groups[g_idx].1;
                selected.insert(indices[indices.len() / 2]);
            }
        }
    }

    // Prefer the earliest frame next when room remains so takeoff/start is shown.
    if selected.len() < requested {
        selected.insert(0);
    }

    // Fill remaining slots maximizing minimum `sim_tick` distance to already-
    // selected frames.
    while selected.len() < requested {
        let mut best_idx = None;
        let mut best_dist = 0u64;
        for cand in 0..last {
            if selected.contains(&cand) {
                continue;
            }
            let cand_tick = candidates[cand].0;
            let min_dist = selected
                .iter()
                .map(|&s| candidates[s].0.abs_diff(cand_tick))
                .min()
                .unwrap_or(u64::MAX);
            if min_dist > best_dist {
                best_dist = min_dist;
                best_idx = Some(cand);
            }
        }
        let Some(pick) = best_idx else {
            // Fall back to any unpicked index if ticks collided.
            if let Some(any) = (0..last).find(|i| !selected.contains(i)) {
                selected.insert(any);
                continue;
            }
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

    for px in canvas.chunks_exact_mut(3) {
        px.copy_from_slice(&MATTE_RGB);
    }
    for y in 0..out_h {
        for dx in 0..DIVIDER_PX {
            let x = tile_w + dx;
            let idx = ((y * out_w + x) * 3) as usize;
            canvas[idx..idx + 3].copy_from_slice(&DIVIDER_RGB);
        }
    }
    if rows == 2 {
        for dy in 0..DIVIDER_PX {
            let y = tile_h + dy;
            for x in 0..out_w {
                let idx = ((y * out_w + x) * 3) as usize;
                canvas[idx..idx + 3].copy_from_slice(&DIVIDER_RGB);
            }
        }
    }

    let badge_scale = if tile_w >= 480 { 2u32 } else { 1u32 };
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
        let (bx, by) =
            choose_badge_corner(tile_w, tile_h, &label, badge_scale, &tile.occupied_rects);
        draw_badge(
            &mut canvas,
            out_w,
            out_h,
            ox + bx,
            oy + by,
            &label,
            badge_scale,
        );
    }

    (out_w, out_h, canvas)
}

fn badge_dimensions(text: &str, scale: u32) -> (u32, u32) {
    let char_adv = 6 * scale;
    let pad_x = 3 * scale;
    let pad_y = 2 * scale;
    let box_w = (text.len() as u32)
        .saturating_mul(char_adv)
        .saturating_add(pad_x * 2)
        .saturating_sub(scale);
    let box_h = 7 * scale + pad_y * 2;
    (box_w, box_h)
}

fn rect_overlap_area(a: [f32; 4], b: [f32; 4]) -> f32 {
    let ix0 = a[0].max(b[0]);
    let iy0 = a[1].max(b[1]);
    let ix1 = a[2].min(b[2]);
    let iy1 = a[3].min(b[3]);
    if ix1 > ix0 && iy1 > iy0 {
        (ix1 - ix0) * (iy1 - iy0)
    } else {
        0.0
    }
}

/// Picks the first tile corner (`top-left`, `top-right`, `bottom-right`,
/// `bottom-left`) that avoids overlapping any rendered speech bubble or bottom
/// subtitle bar, falling back to minimum intersection area if all four overlap.
fn choose_badge_corner(
    tile_w: u32,
    tile_h: u32,
    text: &str,
    scale: u32,
    occupied_rects: &[[f32; 4]],
) -> (u32, u32) {
    let (bw, bh) = badge_dimensions(text, scale);
    let margin = 6u32;
    let right_x = tile_w.saturating_sub(bw + margin);
    let bottom_y = tile_h.saturating_sub(bh + margin);
    let candidates = [
        (margin, margin),
        (right_x, margin),
        (right_x, bottom_y),
        (margin, bottom_y),
    ];
    let pad = 4.0f32;
    let mut best = candidates[0];
    let mut best_overlap = f32::INFINITY;
    for &(cx, cy) in &candidates {
        let r = [
            cx as f32 - pad,
            cy as f32 - pad,
            (cx + bw) as f32 + pad,
            (cy + bh) as f32 + pad,
        ];
        let overlap: f32 = occupied_rects
            .iter()
            .map(|&occ| rect_overlap_area(r, occ))
            .sum();
        if overlap <= 0.0 {
            return (cx, cy);
        }
        if overlap < best_overlap {
            best_overlap = overlap;
            best = (cx, cy);
        }
    }
    best
}

/// Draws a tiny crisp high-contrast 5×7 bitmap micro-label pill (`#1 12.4s`)
/// inside a contact-sheet tile.
fn draw_badge(buf: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, text: &str, scale: u32) {
    let char_adv = 6 * scale;
    let pad_x = 3 * scale;
    let pad_y = 2 * scale;
    let (box_w, box_h) = badge_dimensions(text, scale);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_strip_indices_covers_distinct_captions_and_spreads_by_sim_tick() {
        // N4 regression: three consecutive 20s captions (0..1200, 1200..2400, 2400..3600)
        // with extra clustered candidates near the end must select Part 1, Part 2, Part 3, and End!
        let cands = [
            (1, Some(1)),
            (600, Some(1)),
            (1205, Some(2)),
            (1800, Some(2)),
            (2405, Some(3)),
            (3000, Some(3)),
            (3030, Some(3)),
            (3060, Some(3)),
            (3600, None),
        ];
        let p4 = select_strip_indices(&cands, 4);
        assert_eq!(p4.len(), 4);
        assert_eq!(*p4.last().unwrap(), 8);
        let sigs: Vec<Option<u64>> = p4.iter().map(|&i| cands[i].1).collect();
        assert_eq!(
            sigs,
            vec![Some(1), Some(2), Some(3), None],
            "4-panel selection must represent all 3 distinct captions plus end frame"
        );

        // Non-speech uneven tick spacing selects by sim_tick distance, not array index!
        let uneven = [
            (0, None),
            (600, None),
            (1200, None),
            (1800, None),
            (1810, None),
            (1820, None),
            (1830, None),
            (1840, None),
            (1850, None),
            (1860, None),
        ];
        let u4 = select_strip_indices(&uneven, 4);
        assert_eq!(u4.len(), 4);
        assert_eq!(u4[0], 0);
        assert!(
            u4.contains(&1) && u4.contains(&2),
            "sim_tick-distance selection must pick t=600 and t=1200 rather than clustered 1810..1850: {u4:?}"
        );
        assert_eq!(*u4.last().unwrap(), 9);
    }

    #[test]
    fn badge_placement_avoids_top_left_speech_bubble_and_bottom_subtitle() {
        let (x, y) = choose_badge_corner(320, 180, "#1 1.0s", 1, &[[4.0, 4.0, 110.0, 45.0]]);
        assert!(
            x > 200 && y == 6,
            "badge should move to top-right when top-left has a bubble, got ({x}, {y})"
        );

        // Both top corners occupied -> moves to bottom-right (or avoids bottom subtitle if present).
        let (x2, y2) = choose_badge_corner(
            320,
            180,
            "#1 1.0s",
            1,
            &[[4.0, 4.0, 120.0, 45.0], [200.0, 4.0, 316.0, 45.0]],
        );
        assert!(
            x2 > 200 && y2 > 140,
            "badge should move to bottom-right when both top corners are occupied, got ({x2}, {y2})"
        );
    }

    #[test]
    fn contact_sheet_dimensions_and_downsampling_are_exact() {
        let full = vec![120u8; 640 * 360 * 3];
        let half = downsample_half_rgb(&full, 640, 360, 320, 180);
        assert_eq!(half.len(), 320 * 180 * 3);
        assert!(half.iter().all(|&b| b == 120));

        let t0 = CapturedTile {
            sim_tick: 60,
            visible_speech_sig: Some(1),
            occupied_rects: Vec::new(),
            rgb: half.clone(),
        };
        let t1 = CapturedTile {
            sim_tick: 120,
            visible_speech_sig: None,
            occupied_rects: Vec::new(),
            rgb: half.clone(),
        };
        let t2 = CapturedTile {
            sim_tick: 180,
            visible_speech_sig: None,
            occupied_rects: Vec::new(),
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
