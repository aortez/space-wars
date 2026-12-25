//! A calendar borrows the face for fifteen seconds. Only a step ages it.
//! A new reading, setting or viewport can change what it shows between steps.
use engine_common::{ClockCalendarState, ClockTimeFormat, ClockWeekStart};

use super::{EventPhase, FIXED_HZ};
use crate::{
    ClockReading, calendar::MonthGrid, presentation::effects::smoothstep, render::month::Card,
};

const FADE: u64 = FIXED_HZ as u64;
pub(crate) const TOTAL_TICKS: u64 = 15 * FADE;
const CLOSE: u64 = TOTAL_TICKS - FADE;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub fn nominal(aspect: f32) -> Self {
        Self {
            width: 480.0 * aspect.max(1.0),
            height: 480.0 / aspect.min(1.0),
        }
    }

    pub fn fits(self) -> bool {
        self.width >= 360.0
            && self.height >= 320.0
            && (crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO)
                .contains(&(self.width / self.height))
    }
}

pub(crate) struct Calendar {
    ticks: u64,
    grid: MonthGrid,
    minute: (u8, u8, ClockTimeFormat),
    label: String,
    viewport: Viewport,
    pub card: Card,
}

impl Calendar {
    pub fn new(
        reading: ClockReading,
        format: ClockTimeFormat,
        week: ClockWeekStart,
        viewport: Viewport,
    ) -> Self {
        let grid = MonthGrid::new(reading.date().expect("dated reading at admission"), week);
        let label = reading.time_label(format);
        Self {
            ticks: 0,
            grid,
            minute: (reading.hour(), reading.minute(), format),
            card: Card::new(&grid, &label, viewport),
            label,
            viewport,
        }
    }

    pub fn sync(
        &mut self,
        reading: ClockReading,
        format: ClockTimeFormat,
        week: ClockWeekStart,
        viewport: Viewport,
    ) {
        let date = reading.date().expect("a missing date retires Calendar");
        let minute = (reading.hour(), reading.minute(), format);
        let time_changed = minute != self.minute;
        if time_changed {
            self.minute = minute;
            self.label = reading.time_label(format);
        }
        if date != self.grid.date || week != self.grid.week_start || viewport != self.viewport {
            self.grid = MonthGrid::new(date, week);
            self.viewport = viewport;
            self.card = Card::new(&self.grid, &self.label, viewport);
        } else if time_changed {
            self.card.set_time(&self.label);
        }
    }

    pub fn step(&mut self) -> bool {
        self.ticks += 1;
        self.ticks >= TOTAL_TICKS
    }

    pub fn phase(&self) -> EventPhase {
        match self.ticks {
            0..FADE => EventPhase::Opening,
            FADE..CLOSE => EventPhase::Presenting,
            _ => EventPhase::Closing,
        }
    }

    pub fn phase_tick(&self) -> u64 {
        match self.ticks {
            0..FADE => self.ticks,
            FADE..CLOSE => self.ticks - FADE,
            _ => self.ticks - CLOSE,
        }
    }

    pub fn opacity(&self) -> f32 {
        smoothstep(self.ticks.min(TOTAL_TICKS - self.ticks).min(FADE) as f32 / FADE as f32)
    }

    pub fn diagnostics(&self) -> ClockCalendarState {
        ClockCalendarState {
            ticks: self.ticks,
            phase: self.phase().as_str().into(),
            opacity_milli: (self.opacity() * 1000.0).round() as u16,
            date: self.grid.date.parts(),
            time: self.label.clone(),
            week_start: self.grid.week_start,
            today_index: self.grid.today_index,
        }
    }
}

#[cfg(test)]
mod tests;
