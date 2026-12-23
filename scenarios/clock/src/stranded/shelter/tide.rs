//! Remember the flood line across the bank in strips one digit cell
//! wide. The drain panels move, so measure from the dry bank, not the
//! bottom of the current pool.
use crate::rain::{RAINING_TICKS, RainEvent};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::stranded) struct FloodLine {
    crest: BTreeMap<i32, f32>,
    samples: u64,
}

impl FloodLine {
    pub(super) fn observe(&mut self, rain: &RainEvent) {
        if rain.tick == 1 {
            self.crest.clear();
            self.samples = 0;
        }
        // Count a full shower before using the reading. Keep measuring
        // through drainage, when runoff can still raise the local peak.
        if self.samples + 1 != rain.tick {
            return;
        }
        self.samples = rain.tick;
        let pitch = f64::from(rain.layout.pitch);
        for col in rain.floor_pools().iter().flat_map(|pool| pool.columns()) {
            if col.volume <= 0. {
                continue;
            }
            let first = (col.left / pitch).floor() as i32;
            let end = ((col.left + col.width) / pitch).ceil() as i32;
            let level = col.surface as f32 - rain.layout.floor_y;
            for i in first..end {
                let peak = self.crest.entry(i).or_default();
                *peak = peak.max(level);
            }
        }
    }

    pub(in crate::stranded) fn level(&self, x: f32, pitch: f32) -> Option<f32> {
        if self.samples < RAINING_TICKS {
            return None;
        }
        self.crest.get(&((x / pitch).floor() as i32)).copied()
    }
}
