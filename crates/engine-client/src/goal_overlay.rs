//! Generic purely viewer-side goal overlay renderers for both native-video
//! pixel buffers (NES games) and world-space 2D vector `RenderFrame` scenarios.
//!
//! Nothing here ever mutates simulation state, RAM, PPU pixels seen by the
//! emulator, or neural observations.

use engine_common::{
    NativeVideoCrop, RenderColor, RenderFrame, RenderLayer, RenderLine, RenderPoint,
    RenderPrimitive, Stroke, ViewerGoalKind, ViewerGoalMarker, ViewerGoalOverlay, ViewerGoalSpace,
};
use slint::Rgb8Pixel;

const ACTIVE_OUTLINE: Rgb8Pixel = Rgb8Pixel { r: 8, g: 24, b: 36 };
const UPCOMING_FG: Rgb8Pixel = Rgb8Pixel {
    r: 108,
    g: 205,
    b: 224,
};
const UPCOMING_OUTLINE: Rgb8Pixel = Rgb8Pixel {
    r: 12,
    g: 32,
    b: 46,
};

/// Stamps viewer-only goal markers directly onto a cropped RGB8 native video
/// buffer (`width × height` matching `crop.width × crop.height`).
pub(crate) fn stamp_native_goal_overlay(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    crop: NativeVideoCrop,
    overlay: &ViewerGoalOverlay,
    tick: u64,
) {
    if overlay.space != ViewerGoalSpace::NativeScreenPx
        || overlay.markers.is_empty()
        || width == 0
        || height == 0
    {
        return;
    }

    let phase = (tick as f32) * 0.16;
    let pulse = 0.5 + 0.5 * phase.sin();
    let active_fg = Rgb8Pixel {
        r: (68.0 + 76.0 * pulse).round() as u8,
        g: (236.0 + 19.0 * pulse).round() as u8,
        b: 255,
    };
    let bounce = ((tick / 8) % 4) as i32;
    let bounce_y = match bounce {
        1 | 3 => 1,
        2 => 2,
        _ => 0,
    };

    // Draw upcoming markers first so the active marker always sits cleanly on top.
    for marker in overlay
        .markers
        .iter()
        .filter(|m| m.kind == ViewerGoalKind::Upcoming)
    {
        draw_native_marker(
            pixels,
            width,
            height,
            crop,
            *marker,
            UPCOMING_FG,
            UPCOMING_OUTLINE,
            0,
        );
    }
    for marker in overlay
        .markers
        .iter()
        .filter(|m| m.kind == ViewerGoalKind::Active)
    {
        draw_native_marker(
            pixels,
            width,
            height,
            crop,
            *marker,
            active_fg,
            ACTIVE_OUTLINE,
            bounce_y,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_native_marker(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    crop: NativeVideoCrop,
    marker: ViewerGoalMarker,
    fg: Rgb8Pixel,
    outline: Rgb8Pixel,
    bounce_y: i32,
) {
    let lx = marker.x - crop.x as f32;
    let ly = marker.y - crop.y as f32;
    let w_i = width as i32;
    let h_i = height as i32;

    if marker.offscreen {
        draw_native_offscreen_chevron(pixels, width, height, lx, ly, fg, outline);
        return;
    }

    let cx = lx.round() as i32;
    let cy = ly.round() as i32;
    if cx < -16 || cx >= w_i + 16 || cy < -16 || cy >= h_i + 16 {
        return;
    }

    match marker.kind {
        ViewerGoalKind::Active => {
            // Optional grounded capture-zone bar along the ledge surface.
            if let (Some(half_w), Some(surf_y)) = (marker.span_half_width, marker.surface_y) {
                let sy = (surf_y - crop.y as f32).round() as i32;
                let span = half_w.round() as i32;
                let x0 = (cx - span).max(1);
                let x1 = (cx + span).min(w_i - 2);
                if x0 <= x1 {
                    for x in x0..=x1 {
                        put_px(pixels, width, height, x, sy + 1, outline);
                    }
                    for x in x0..=x1 {
                        put_px(pixels, width, height, x, sy, fg);
                    }
                    // Tiny upward end-ticks marking exact horizontal bounds.
                    for dy in 1..=2 {
                        put_px(pixels, width, height, x0, sy - dy, fg);
                        put_px(pixels, width, height, x1, sy - dy, fg);
                    }
                }
            }

            // 18×18 corner brackets around `(cx, cy)` leaving the target sprite clear.
            draw_native_brackets(pixels, width, height, cx, cy, 9, 5, fg, outline, false);

            // Bouncing down-chevron (`▼`) hovering above the top edge.
            let tip_y = cy - 12 - bounce_y;
            for (dy, half) in [(0, 0), (-1, 1), (-2, 2), (-3, 3)] {
                for dx in -(half + 1)..=(half + 1) {
                    put_px(pixels, width, height, cx + dx, tip_y + dy, outline);
                }
            }
            for (dy, half) in [(0, 0), (-1, 1), (-2, 2)] {
                for dx in -half..=half {
                    put_px(pixels, width, height, cx + dx, tip_y + dy, fg);
                }
            }

            if let Some(step) = marker.step {
                draw_native_digit(pixels, width, height, cx + 11, cy - 12, step, fg, outline);
            }
        }
        ViewerGoalKind::Upcoming => {
            draw_native_brackets(pixels, width, height, cx, cy, 8, 3, fg, outline, true);
            if let Some(step) = marker.step {
                draw_native_digit(pixels, width, height, cx - 1, cy - 15, step, fg, outline);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_native_brackets(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    cx: i32,
    cy: i32,
    r: i32,
    arm: i32,
    fg: Rgb8Pixel,
    outline: Rgb8Pixel,
    soft: bool,
) {
    let mut plot = |x: i32, y: i32, color: Rgb8Pixel, is_fg: bool| {
        if soft && is_fg {
            blend_px(pixels, width, height, x, y, color, 175);
        } else if soft {
            blend_px(pixels, width, height, x, y, color, 140);
        } else {
            put_px(pixels, width, height, x, y, color);
        }
    };

    for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        let bx = cx + sx * r;
        let by = cy + sy * r;
        // 1-px dark outer halo for contrast on both bright sky and dark underground.
        for i in 0..arm {
            plot(bx - sx * i, by + sy, outline, false);
            plot(bx + sx, by - sy * i, outline, false);
        }
        plot(bx + sx, by + sy, outline, false);
        // Crisp inner corner L-bracket.
        for i in 0..arm {
            plot(bx - sx * i, by, fg, true);
            plot(bx, by - sy * i, fg, true);
        }
    }
}

fn draw_native_offscreen_chevron(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    lx: f32,
    ly: f32,
    fg: Rgb8Pixel,
    outline: Rgb8Pixel,
) {
    let w = width as f32;
    let h = height as f32;
    let margin = 9.0_f32;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let dx = lx - cx;
    let dy = ly - cy;
    let hx = (cx - margin).max(1.0);
    let hy = (cy - margin).max(1.0);
    let scale = (dx.abs() / hx).max(dy.abs() / hy).max(1.0);
    let px = (cx + dx / scale)
        .clamp(margin, (w - 1.0 - margin).max(margin))
        .round() as i32;
    let py = (cy + dy / scale)
        .clamp(margin, (h - 1.0 - margin).max(margin))
        .round() as i32;

    if dx.abs() >= dy.abs() {
        let dir = if dx >= 0.0 { 1 } else { -1 };
        for (step, half) in [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)] {
            for off in -(half + 1)..=(half + 1) {
                put_px(pixels, width, height, px - dir * step, py + off, outline);
            }
        }
        for (step, half) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
            for off in -half..=half {
                put_px(pixels, width, height, px - dir * step, py + off, fg);
            }
        }
    } else {
        let dir = if dy >= 0.0 { 1 } else { -1 };
        for (step, half) in [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)] {
            for off in -(half + 1)..=(half + 1) {
                put_px(pixels, width, height, px + off, py - dir * step, outline);
            }
        }
        for (step, half) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
            for off in -half..=half {
                put_px(pixels, width, height, px + off, py - dir * step, fg);
            }
        }
    }
}

/// Crisp 3×5 pixel numeral (`1`..=`9`) with 1-px dark halo for multi-leg steps.
#[allow(clippy::too_many_arguments)]
fn draw_native_digit(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    x0: i32,
    y0: i32,
    digit: u8,
    fg: Rgb8Pixel,
    outline: Rgb8Pixel,
) {
    const GLYPHS: [[u8; 5]; 10] = [
        [0b111, 0b101, 0b101, 0b101, 0b111], // 0
        [0b010, 0b110, 0b010, 0b010, 0b111], // 1
        [0b111, 0b001, 0b111, 0b100, 0b111], // 2
        [0b111, 0b001, 0b111, 0b001, 0b111], // 3
        [0b101, 0b101, 0b111, 0b001, 0b001], // 4
        [0b111, 0b100, 0b111, 0b001, 0b111], // 5
        [0b111, 0b100, 0b111, 0b101, 0b111], // 6
        [0b111, 0b001, 0b001, 0b010, 0b010], // 7
        [0b111, 0b101, 0b111, 0b101, 0b111], // 8
        [0b111, 0b101, 0b111, 0b001, 0b111], // 9
    ];
    let g = GLYPHS[usize::from(digit % 10)];
    for (row, &bits) in g.iter().enumerate() {
        for col in 0..3_i32 {
            if (bits & (1 << (2 - col))) != 0 {
                for dy in -1..=1_i32 {
                    for dx in -1..=1_i32 {
                        if dx != 0 || dy != 0 {
                            put_px(
                                pixels,
                                width,
                                height,
                                x0 + col + dx,
                                y0 + row as i32 + dy,
                                outline,
                            );
                        }
                    }
                }
            }
        }
    }
    for (row, &bits) in g.iter().enumerate() {
        for col in 0..3_i32 {
            if (bits & (1 << (2 - col))) != 0 {
                put_px(pixels, width, height, x0 + col, y0 + row as i32, fg);
            }
        }
    }
}

#[inline]
fn put_px(pixels: &mut [Rgb8Pixel], width: usize, height: usize, x: i32, y: i32, c: Rgb8Pixel) {
    if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
        pixels[y as usize * width + x as usize] = c;
    }
}

#[inline]
fn blend_px(
    pixels: &mut [Rgb8Pixel],
    width: usize,
    height: usize,
    x: i32,
    y: i32,
    c: Rgb8Pixel,
    alpha: u8,
) {
    if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
        let idx = y as usize * width + x as usize;
        let bg = pixels[idx];
        let a = u16::from(alpha);
        let inv = 255 - a;
        pixels[idx] = Rgb8Pixel {
            r: ((u16::from(c.r) * a + u16::from(bg.r) * inv) / 255) as u8,
            g: ((u16::from(c.g) * a + u16::from(bg.g) * inv) / 255) as u8,
            b: ((u16::from(c.b) * a + u16::from(bg.b) * inv) / 255) as u8,
        };
    }
}

/// Appends camera-proportional, screen-aligned viewer goal markers onto a 2D
/// world-space [`RenderFrame`] as a dedicated top [`RenderLayer`].
pub(crate) fn append_world_goal_overlay(
    frame: &mut RenderFrame,
    aspect_ratio: f32,
    overlay: &ViewerGoalOverlay,
    tick: u64,
) {
    if overlay.space != ViewerGoalSpace::World
        || overlay.markers.is_empty()
        || !aspect_ratio.is_finite()
        || aspect_ratio <= 0.0
        || !frame.camera.height.is_finite()
        || frame.camera.height <= 0.0
    {
        return;
    }

    let camera = frame.camera;
    let top_z = frame
        .layers
        .iter()
        .map(|l| l.z)
        .max()
        .unwrap_or(0)
        .saturating_add(10);
    let mut layer = RenderLayer::new(top_z);

    let phase = (tick as f32) * 0.14;
    let pulse = 0.5 + 0.5 * phase.sin();
    let active_color = RenderColor::rgba(0.28 + 0.25 * pulse, 0.94 + 0.06 * pulse, 1.0, 0.95);
    let upcoming_color = RenderColor::rgba(0.42, 0.80, 0.88, 0.58);
    let stroke_w = (camera.height * 0.0045).max(0.02);
    let to_world =
        |nx: f32, ny: f32| camera.viewport_to_world(RenderPoint::new(nx, ny), aspect_ratio);

    let push_seg = |layer: &mut RenderLayer,
                    ax: f32,
                    ay: f32,
                    bx: f32,
                    by: f32,
                    color: RenderColor,
                    width: f32| {
        layer.primitives.push(RenderPrimitive::Line(RenderLine::new(
            to_world(ax, ay),
            to_world(bx, by),
            Stroke::new(color, width),
        )));
    };

    for marker in &overlay.markers {
        if !marker.x.is_finite() || !marker.y.is_finite() {
            continue;
        }
        let nv = camera.world_to_viewport(RenderPoint::new(marker.x, marker.y), aspect_ratio);
        let in_view =
            !marker.offscreen && (0.02..=0.98).contains(&nv.x) && (0.02..=0.98).contains(&nv.y);
        let color = match marker.kind {
            ViewerGoalKind::Active => active_color,
            ViewerGoalKind::Upcoming => upcoming_color,
        };

        if in_view {
            let scale = if marker.kind == ViewerGoalKind::Active {
                1.0 + 0.08 * pulse
            } else {
                0.78
            };
            let ry = 0.032 * scale;
            let rx = ry / aspect_ratio;
            let arm_y = ry * 0.55;
            let arm_x = rx * 0.55;
            let w = if marker.kind == ViewerGoalKind::Active {
                stroke_w
            } else {
                stroke_w * 0.75
            };
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let cx = nv.x + sx * rx;
                let cy = nv.y + sy * ry;
                push_seg(&mut layer, cx, cy, cx - sx * arm_x, cy, color, w);
                push_seg(&mut layer, cx, cy, cx, cy - sy * arm_y, color, w);
            }
            if marker.kind == ViewerGoalKind::Active {
                // Subtle down-chevron above the bracket.
                let tip_y = nv.y - ry - 0.014 - 0.004 * pulse;
                let cw = 0.011 / aspect_ratio;
                let ch = 0.010;
                push_seg(&mut layer, nv.x - cw, tip_y - ch, nv.x, tip_y, color, w);
                push_seg(&mut layer, nv.x + cw, tip_y - ch, nv.x, tip_y, color, w);
            }
        } else if marker.kind == ViewerGoalKind::Active {
            // Directional chevron projected onto the viewport margin border along
            // the true ray from center so diagonal targets keep accurate bearing.
            let margin_y = 0.045;
            let margin_x = margin_y / aspect_ratio;
            let dx = nv.x - 0.5;
            let dy = nv.y - 0.5;
            let hx = (0.5 - margin_x).max(0.05);
            let hy = (0.5 - margin_y).max(0.05);
            let ray_scale = (dx.abs() / hx).max(dy.abs() / hy).max(1.0);
            let clamped_x = (0.5 + dx / ray_scale).clamp(margin_x, 1.0 - margin_x);
            let clamped_y = (0.5 + dy / ray_scale).clamp(margin_y, 1.0 - margin_y);
            let len = (dx * aspect_ratio).hypot(dy).max(1e-4);
            let ux = (dx * aspect_ratio) / len;
            let uy = dy / len;
            let px = -uy;
            let py = ux;
            let size = 0.022;
            let bx = clamped_x - (ux * size) / aspect_ratio;
            let by = clamped_y - uy * size;
            let wx = (px * size * 0.72) / aspect_ratio;
            let wy = py * size * 0.72;
            push_seg(
                &mut layer,
                bx + wx,
                by + wy,
                clamped_x,
                clamped_y,
                color,
                stroke_w,
            );
            push_seg(
                &mut layer,
                bx - wx,
                by - wy,
                clamped_x,
                clamped_y,
                color,
                stroke_w,
            );
        }
    }

    if !layer.primitives.is_empty() {
        frame.layers.push(layer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Camera2;

    #[test]
    fn native_overlay_draws_brackets_and_landing_bar_without_clobbering_center() {
        let w = 256_usize;
        let h = 224_usize;
        let bg = Rgb8Pixel {
            r: 92,
            g: 148,
            b: 252,
        };
        let mut pixels = vec![bg; w * h];
        let crop = NativeVideoCrop {
            x: 0,
            y: 8,
            width: 256,
            height: 224,
        };
        let mut active = ViewerGoalMarker::active(120.0, 88.0);
        active.step = Some(1);
        active.span_half_width = Some(24.0);
        active.surface_y = Some(96.0);
        let overlay = ViewerGoalOverlay {
            space: ViewerGoalSpace::NativeScreenPx,
            markers: vec![active, ViewerGoalMarker::upcoming(48.0, 56.0, Some(2))],
        };
        stamp_native_goal_overlay(&mut pixels, w, h, crop, &overlay, 12);

        // Center of active target coin (`120, 80` in cropped coords) stays untouched.
        assert_eq!(pixels[80 * w + 120], bg);
        // Active corner bracket (`120 - 9, 80 - 9`) is bright cyan.
        let corner = pixels[71 * w + 111];
        assert!(corner.b == 255 && corner.g > 200, "corner={corner:?}");
        // Grounded surface bar (`y = 96 - 8 = 88`, spanning `96..=144`) is drawn.
        let bar = pixels[88 * w + 120];
        assert!(bar.b == 255 && bar.g > 200, "bar={bar:?}");
        // Upcoming marker corner (`48 - 8, 48 - 8`) changed from background.
        assert_ne!(pixels[40 * w + 40], bg);
    }

    #[test]
    fn native_overlay_clamps_offscreen_chevron_safely() {
        let w = 256_usize;
        let h = 224_usize;
        let bg = Rgb8Pixel { r: 0, g: 0, b: 0 };
        let mut pixels = vec![bg; w * h];
        let crop = NativeVideoCrop::full(256, 224);
        let mut m = ViewerGoalMarker::active(900.0, 120.0);
        m.offscreen = true;
        let overlay = ViewerGoalOverlay {
            space: ViewerGoalSpace::NativeScreenPx,
            markers: vec![m],
        };
        stamp_native_goal_overlay(&mut pixels, w, h, crop, &overlay, 5);
        // Drawn inside the right edge band (`x >= 240`).
        let right_edge_lit = (0..h).any(|y| (240..w).any(|x| pixels[y * w + x] != bg));
        assert!(right_edge_lit, "expected off-screen right-edge chevron");
    }

    #[test]
    fn world_overlay_appends_top_layer_for_in_view_and_offscreen_targets() {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::new(0.0, 0.0), 24.0));
        let overlay = ViewerGoalOverlay {
            space: ViewerGoalSpace::World,
            markers: vec![ViewerGoalMarker::active(4.0, 3.0)],
        };
        append_world_goal_overlay(&mut frame, 16.0 / 9.0, &overlay, 10);
        assert_eq!(frame.layers.len(), 1);
        assert_eq!(frame.layers[0].primitives.len(), 10); // 4×2 bracket segs + 2 chevron segs

        let mut off = RenderFrame::new(Camera2::new(RenderPoint::new(0.0, 0.0), 1200.0));
        let far = ViewerGoalOverlay {
            space: ViewerGoalSpace::World,
            markers: vec![ViewerGoalMarker::active(5000.0, 200.0)],
        };
        append_world_goal_overlay(&mut off, 16.0 / 9.0, &far, 10);
        assert_eq!(off.layers.len(), 1);
        assert_eq!(off.layers[0].primitives.len(), 2); // clamped directional chevron
    }
}
