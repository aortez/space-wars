//! Geometry sampling in room coordinates, independent of lights and palette.
//! Keep the room's frame outside the board and center it on the digit face.
use super::{TRANSITION, board::MAX_SIDE};
use crate::{
    ClockState, DisplaySnapshot, fonts, layout::Layout, presentation::effects::smoothstep, render,
};
use engine_common::{RenderPoint, RenderPrimitive};
use engine_core::Vec2;

#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub size: [usize; 2],
    pub pitch: f32,
}

impl Grid {
    pub(super) fn new(layout: Layout, subdivisions: usize) -> Self {
        let w = 2.0 * (layout.bounds_max.x - layout.frame_width);
        let h = layout.canopy_y - layout.floor_y;
        let pitch = (layout.pitch / subdivisions as f32).max(w.max(h) / MAX_SIDE as f32);
        let columns = ((w / pitch) as usize).min(MAX_SIDE) & !1;
        let rows = ((h / pitch) as usize).min(MAX_SIDE);
        Self {
            size: [columns, rows],
            pitch,
        }
    }

    pub fn len(self) -> usize {
        self.size[0] * self.size[1]
    }

    pub fn center(self, i: usize) -> Vec2 {
        let [w, h] = self.size;
        Vec2::new(
            ((i % w) as f32 + 0.5 - w as f32 * 0.5) * self.pitch,
            ((i / w) as f32 + 0.5 - h as f32 * 0.5) * self.pitch,
        )
    }

    fn cell(self, p: Vec2) -> [i32; 2] {
        let coord = |v: f32, n: usize| (v / self.pitch + n as f32 * 0.5).floor() as i32;
        [coord(p.x, self.size[0]), coord(p.y, self.size[1])]
    }

    // Restrict point tests to each primitive's bounds. Sub-cell features
    // such as plant shoots still mark the cell containing their center.
    fn stamp(self, mask: &mut [bool], lo: Vec2, hi: Vec2, contains: impl Fn(Vec2) -> bool) {
        let [x0, y0] = self.cell(lo);
        let [x1, y1] = self.cell(hi);
        let [w, h] = self.size;
        let mut hit = false;
        for y in y0.max(0)..=y1.min(h as i32 - 1) {
            for x in x0.max(0)..=x1.min(w as i32 - 1) {
                let i = y as usize * w + x as usize;
                if contains(self.center(i)) {
                    mask[i] = true;
                    hit = true;
                }
            }
        }
        if !hit {
            let [x, y] = self.cell((lo + hi) * 0.5);
            if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                mask[y as usize * w + x as usize] = true;
            }
        }
    }

    pub(super) fn digits(self, layout: Layout, display: DisplaySnapshot) -> Vec<bool> {
        let mut mask = vec![false; self.len()];
        let mut square = |center: Vec2| {
            let half = 0.4 * layout.pitch;
            let extent = Vec2::new(half, half);
            self.stamp(&mut mask, center - extent, center + extent, |p| {
                (p.x - center.x).abs() <= half && (p.y - center.y).abs() <= half
            });
        };
        for (slot, digit) in display.digits.into_iter().enumerate() {
            for cell in fonts::glyph(display.font, digit).cells() {
                square(layout.slot_cell_center(slot, cell));
            }
        }
        for center in render::colon_centers(layout) {
            square(center);
        }
        mask
    }

    pub(super) fn scenery(self, state: &ClockState) -> Vec<bool> {
        let mut mask = vec![false; self.len()];
        let mut scene = engine_common::RenderFrame::default();
        render::residents(&mut scene, state, true);
        for shape in scene.layers.iter().flat_map(|layer| &layer.primitives) {
            match shape {
                RenderPrimitive::Polygon(poly) if poly.fill.is_some() && poly.points.len() >= 3 => {
                    let mut lo = Vec2::new(f32::INFINITY, f32::INFINITY);
                    let mut hi = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
                    for p in &poly.points {
                        lo.x = lo.x.min(p.x);
                        lo.y = lo.y.min(p.y);
                        hi.x = hi.x.max(p.x);
                        hi.y = hi.y.max(p.y);
                    }
                    self.stamp(&mut mask, lo, hi, |p| inside(&poly.points, p));
                }
                RenderPrimitive::Circle(c) if c.fill.is_some() => {
                    let center = Vec2::new(c.center.x, c.center.y);
                    let r = Vec2::new(c.radius, c.radius);
                    self.stamp(&mut mask, center - r, center + r, |p| {
                        let d = p - center;
                        d.x * d.x + d.y * d.y <= c.radius * c.radius
                    });
                }
                _ => {}
            }
        }
        mask
    }
}

fn inside(points: &[RenderPoint], p: Vec2) -> bool {
    let mut a = points[points.len() - 1];
    let mut hit = false;
    for &b in points {
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            hit = !hit;
        }
        a = b;
    }
    hit
}

/// A change during the return fades from the exact current ink. Only the
/// destination changes. The board, captured scenery and deadline never do.
pub(crate) struct Target {
    scenery: Vec<bool>,
    display: DisplaySnapshot,
    /// Decide the order once. Corrections blend into the destination
    /// without restarting a digit that has already settled.
    pub changing: [bool; crate::DIGIT_SLOT_COUNT],
    from: Vec<f32>,
    to: Vec<bool>,
    changed: u64,
}

impl Target {
    pub(super) fn new(scenery: Vec<bool>, display: DisplaySnapshot) -> Self {
        Self {
            scenery,
            display,
            changing: [false; crate::DIGIT_SLOT_COUNT],
            from: Vec::new(),
            to: Vec::new(),
            changed: 0,
        }
    }

    pub(super) fn retarget(
        &mut self,
        grid: Grid,
        layout: Layout,
        display: DisplaySnapshot,
        tick: u64,
    ) {
        if !self.to.is_empty()
            && self.display.digits == display.digits
            && self.display.font == display.font
        {
            return;
        }
        if self.to.is_empty() {
            self.changing = std::array::from_fn(|slot| {
                self.display.font != display.font
                    || self.display.digits[slot] != display.digits[slot]
            });
        }
        let mut next = grid.digits(layout, display);
        for (cell, scenery) in next.iter_mut().zip(&self.scenery) {
            *cell |= scenery;
        }
        // Give the large squares the same retarget curve as the small
        // cells, even if a correction arrives just before the handoff.
        for digit in display.digits {
            let glyph = fonts::glyph(display.font, digit);
            next.extend((0..54).map(|i| glyph.0 & (1 << i) != 0));
        }
        if self.to.is_empty() || display.is_unknown() {
            self.from = next.iter().copied().map(f32::from).collect();
        } else {
            let t = self.mix(tick);
            for (from, to) in self.from.iter_mut().zip(&self.to) {
                *from += (f32::from(*to) - *from) * t;
            }
        }
        self.changed = tick;
        self.display = display;
        self.to = next;
    }

    fn mix(&self, tick: u64) -> f32 {
        smoothstep((tick - self.changed) as f32 / (TRANSITION - self.changed).min(12) as f32)
    }

    pub fn ink(&self, i: usize, tick: u64) -> f32 {
        self.from[i] + (f32::from(self.to[i]) - self.from[i]) * self.mix(tick)
    }
}
