//! A month card in logical pixels. Each ink run is one square-ended stroke
//! on both renderers. A minute change only replaces the small time label.
use engine_common::{
    RenderColor as Color, RenderFrame, RenderLayer, RenderLine, RenderPoint, RenderPrimitive,
    Stroke,
};

use crate::{
    ClockState,
    calendar::MonthGrid,
    events::{ActiveEvent, month::Viewport},
    presentation::font,
};

const INK: Color = Color::rgb(0.043, 0.090, 0.130);
const PAPER: Color = Color::rgb(0.085, 0.160, 0.203);
const SEAM: Color = Color::rgb(0.200, 0.345, 0.374);
const RIM: Color = Color::rgb(81.0 / 255.0, 0.580, 0.585);
const MINT: Color = Color::rgb(0.530, 0.905, 0.824);
const CREAM: Color = Color::rgb(1.0, 0.959, 0.819);
const GOLD: Color = Color::rgb(1.0, 0.745, 0.315);
const BRASS: Color = Color::rgb(0.690, 0.386, 0.136);
const CARD_LAYER: i32 = 20;

pub(crate) struct Card {
    page: Vec<RenderLine>,
    time: Vec<RenderLine>,
    layout: GridLayout,
}

/// Position text on whole logical pixels, reserving all six weeks even in
/// February. Portrait displays gain row spacing without stretching the type.
#[derive(Clone, Copy)]
struct GridLayout {
    column: i32,
    row: i32,
    unit: f32,
}

impl GridLayout {
    fn new(view: Viewport) -> Self {
        debug_assert!(view.fits());
        let width = (view.width * 0.875).min(view.height * 1.04);
        let height = (view.height * 0.8).min(width * 1.2);
        Self {
            column: (width / 15.0).floor() as i32 * 2,
            row: (height / 18.0).floor() as i32 * 2,
            unit: crate::room_height(view.width / view.height) / view.height,
        }
    }

    fn size(self) -> i32 {
        (self.column / 15).min(self.row / 12).max(2)
    }

    fn rect(self, lines: &mut Vec<RenderLine>, x: i32, y: i32, w: i32, h: i32, color: Color) {
        let y = -(y as f32 + h as f32 * 0.5) * self.unit;
        lines.push(RenderLine::new(
            RenderPoint::new(x as f32 * self.unit, y),
            RenderPoint::new((x + w) as f32 * self.unit, y),
            Stroke::new(color, h as f32),
        ));
    }

    fn text(
        self,
        lines: &mut Vec<RenderLine>,
        label: &str,
        x: i32,
        y: i32,
        size: i32,
        color: Color,
    ) {
        let left = x - (label.len() as i32 * 6 - 1) * size / 2;
        let top = y - 7 * size / 2;
        for (i, byte) in label.bytes().enumerate() {
            let x = left + i as i32 * 6 * size;
            for (j, bits) in font::glyph(byte)
                .expect("English calendar glyph")
                .into_iter()
                .enumerate()
            {
                let mut column = 0;
                while column < 5 {
                    if bits & (16 >> column) == 0 {
                        column += 1;
                        continue;
                    }
                    let start = column;
                    column += 1;
                    while column < 5 && bits & (16 >> column) != 0 {
                        column += 1;
                    }
                    self.rect(
                        lines,
                        x + start * size,
                        top + j as i32 * size,
                        (column - start) * size,
                        size,
                        color,
                    );
                }
            }
        }
    }
}

impl Card {
    pub fn new(grid: &MonthGrid, time: &str, viewport: Viewport) -> Self {
        let layout = GridLayout::new(viewport);
        let GridLayout { column, row, .. } = layout;
        let size = layout.size();
        let border = (row / 18).max(2);
        let width = 7 * column + column / 2;
        let height = 9 * row;
        let left = -width / 2;
        let top = -height / 2;
        let mut page = Vec::with_capacity(1024);
        let mut rect = |x, y, w, h, color| layout.rect(&mut page, x, y, w, h, color);

        // A teal rule around a dark page, with a raised top and brass rings.
        rect(left, top, width, height, PAPER);
        rect(left, top, width, 2 * row + row / 8, INK);
        rect(left, top, width, border, RIM);
        rect(left, top + border, border, height - 2 * border, RIM);
        rect(
            left + width - border,
            top + border,
            border,
            height - 2 * border,
            SEAM,
        );
        rect(left, top + height - border, width, border, SEAM);
        rect(
            left + border,
            top + 2 * row + row / 8,
            width - 2 * border,
            border,
            SEAM,
        );
        rect(
            left + column / 4,
            top + 3 * row - border,
            7 * column,
            border,
            SEAM,
        );
        for side in [-1, 1] {
            for offset in [0, 5 * border] {
                let x = side * (3 * column - offset);
                rect(
                    x - 2 * border,
                    top - 2 * border,
                    4 * border,
                    7 * border,
                    INK,
                );
                rect(x - border, top - 2 * border, 2 * border, 6 * border, BRASS);
                rect(x - border, top - 2 * border, 2 * border, 4 * border, GOLD);
                rect(x - border, top - border, 2 * border, border, CREAM);
            }
        }

        let heading = format!("{} {}", grid.date.month_name(), grid.date.year());
        let title_size = (size + 1).min((width - column / 2) / (heading.len() as i32 * 6 - 1));
        layout.text(&mut page, &heading, 0, top + 3 * row / 2, title_size, CREAM);
        for (col, (label, weekend)) in grid.headings().enumerate() {
            let x = (col as i32 - 3) * column;
            let color = if weekend { GOLD } else { MINT };
            layout.text(
                &mut page,
                label,
                x,
                top + 5 * row / 2,
                (size - 1).max(2),
                color,
            );
        }

        for (index, day) in grid.days.iter().enumerate() {
            let Some(day) = day else { continue };
            let x = (index as i32 % 7 - 3) * column;
            let y = top + (3 + index as i32 / 7) * row + row / 2;
            let today = index == usize::from(grid.today_index);
            if today {
                let w = (column - 6 * border).max(11 * size + 4 * border);
                let h = (row - 6 * border).max(7 * size + 2 * border);
                layout.rect(&mut page, x - w / 2, y - h / 2, w, h, GOLD);
                layout.rect(&mut page, x - w / 2, y - h / 2 + h, w, border, BRASS);
            }
            layout.text(
                &mut page,
                &day.to_string(),
                x,
                y,
                size,
                if today { INK } else { CREAM },
            );
        }

        let mut card = Self {
            page,
            time: Vec::with_capacity(96),
            layout,
        };
        card.set_time(time);
        card
    }

    pub fn set_time(&mut self, label: &str) {
        self.time.clear();
        let row = self.layout.row;
        self.layout.text(
            &mut self.time,
            label,
            0,
            -4 * row + row / 10,
            self.layout.size(),
            MINT,
        );
    }
}

/// The card is in front of the lamps. It casts no light into the room.
pub(super) fn overlay(frame: &mut RenderFrame, state: &ClockState) {
    let Some(ActiveEvent::Calendar(event)) = &state.active_event else {
        return;
    };
    let opacity = event.opacity();
    if opacity <= 0.0 {
        return;
    }
    let card = &event.card;
    let mut primitives = Vec::with_capacity(card.page.len() + card.time.len());
    primitives.extend(card.page.iter().chain(&card.time).map(|line| {
        let mut line = line.clone();
        line.stroke.color.a *= opacity;
        RenderPrimitive::Line(line)
    }));
    frame.push_layer(RenderLayer {
        z: CARD_LAYER,
        primitives,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClockDate;
    use engine_common::ClockWeekStart;

    #[test]
    fn every_minute_in_both_formats_fits_the_same_time_buffer() {
        let view = Viewport {
            width: 800.,
            height: 480.,
        };
        let grid = MonthGrid::new(ClockDate::new(2024, 9, 30).unwrap(), ClockWeekStart::Monday);
        let mut card = Card::new(&grid, "00:00", view);
        let capacity = card.time.capacity();
        for hour in 0..24 {
            for minute in 0..60 {
                let now = crate::ClockReading::new(hour, minute, 0).unwrap();
                for format in [
                    engine_common::ClockTimeFormat::TwelveHour,
                    engine_common::ClockTimeFormat::TwentyFourHour,
                ] {
                    card.set_time(&now.time_label(format));
                    assert_eq!(card.time.capacity(), capacity);
                }
            }
        }
    }

    #[test]
    fn dense_months_and_long_headings_keep_whole_pixels_inside_the_room() {
        for (width, height) in [
            (360., 320.),
            (800., 480.),
            (480., 800.),
            (1024., 768.),
            (1280., 320.),
            (360., 1440.),
        ] {
            let view = Viewport { width, height };
            for week in ClockWeekStart::ALL {
                for (year, month, day) in [
                    (1, 1, 1),
                    (2024, 2, 29),
                    (2026, 8, 31),
                    (2024, 9, 30),
                    (2029, 9, 30),
                    (9999, 12, 31),
                ] {
                    let date = ClockDate::new(year, month, day).unwrap();
                    let grid = MonthGrid::new(date, week);
                    let mut card = Card::new(&grid, "10:08 AM", view);
                    let cell = card.layout;
                    assert!(cell.size() >= 2);
                    assert!(cell.size() * 11 < cell.column && cell.size() * 7 < cell.row);
                    assert!((cell.size() - 1).max(2) * 17 < cell.column);
                    let page = card.page.as_ptr();
                    for label in ["12:00 PM", "00:00", "08:58", "8:08 AM"] {
                        card.set_time(label);
                        assert_eq!(card.page.as_ptr(), page);
                        assert!(card.time.len() <= 96);
                    }
                    assert!(card.page.len() <= 1024);
                    for line in card.page.iter().chain(&card.time) {
                        let h = line.stroke.width;
                        assert!(h >= 2. && h.fract() == 0.);
                        let left = line.start.x / cell.unit;
                        let right = line.end.x / cell.unit;
                        assert!(left < right && left >= -width * 0.45 && right <= width * 0.45);
                        assert_eq!(line.start.y, line.end.y);
                        assert!(line.start.y.abs() / cell.unit + h * 0.5 <= height * 0.42);
                    }
                }
            }
        }
    }
}
