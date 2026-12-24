//! A quarry test rig. A single cut frees the entire hanging block.
//! Everything below the cut is free to fall, turn, and find support.
use super::*;
use engine_rapier::tank::{Frame, FrameLoad};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Press {
    Heavy,
    Light,
    Prop,
    Offset,
    Braced,
    Rolling,
}
impl Press {
    pub fn label(self) -> &'static str {
        match self {
            Self::Heavy => "Heavy",
            Self::Light => "Light",
            Self::Prop => "Prop",
            Self::Offset => "Offset",
            Self::Braced => "Braced",
            Self::Rolling => "Rolling",
        }
    }
    pub(super) fn next(self) -> Self {
        match self {
            Self::Heavy => Self::Light,
            Self::Light => Self::Prop,
            Self::Prop => Self::Offset,
            Self::Offset => Self::Braced,
            Self::Braced => Self::Rolling,
            Self::Rolling => Self::Heavy,
        }
    }
    pub(super) fn terrain(self) -> Terrain {
        use seam::{BEDROCK, SANDSTONE};
        let half = if self == Self::Light { 15 } else { 20 };
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            [BEDROCK, SANDSTONE]
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - FIELD_WIDTH as i32 / 2;
                let y = at.y - FIELD_HEIGHT as i32 / 2;
                let post = y <= PIT_FLOOR + 3
                    && ((matches!(self, Self::Prop | Self::Braced) && (21..=24).contains(&x))
                        || (self == Self::Braced && (-11..=-8).contains(&x)));
                if y <= PIT_FLOOR
                    || (x <= -21 && y <= -1)
                    || (x <= -48 && y <= 12)
                    || (x <= 11 && (10..=12).contains(&y))
                    || post
                {
                    BEDROCK
                } else if ((7 - half..7 + half).contains(&x) && (-29..=2).contains(&y))
                    || (x == 6 && (3..=9).contains(&y))
                {
                    SANDSTONE
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("bounded press rig")
    }
}

/// Mechanical readings for P2. Health alone cannot distinguish a broken
/// frame from destroyed plate. Keep the last reading after failure.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PressReport {
    pub load: Option<FrameLoad>,
    pub integrity: f32,
    pub armor: f32,
    pub impact_kj: f32,
    pub steady_kj: f32,
    pub peak_kn: f32,
    pub peak_steady_kn: f32,
}
impl PressReport {
    pub const YIELD_KN: f32 = Frame::YIELD_KN;
    pub(super) fn new() -> Self {
        Self {
            load: None,
            integrity: 1.,
            armor: 100.,
            impact_kj: 0.,
            steady_kj: 0.,
            peak_kn: 0.,
            peak_steady_kn: 0.,
        }
    }
    pub(crate) fn record(&mut self, load: Option<FrameLoad>) {
        self.load = load;
        if let Some(w) = load.and_then(|l| l.window) {
            self.peak_kn = self.peak_kn.max(w.transmitted_kn);
            if w.steady {
                self.steady_kj += w.work_kj;
                self.peak_steady_kn = self.peak_steady_kn.max(w.transmitted_kn);
            } else {
                self.impact_kj += w.work_kj;
            }
        }
    }
}
impl Duel {
    pub fn press_report(&self) -> Option<PressReport> {
        let mut report = *self.response.as_ref()?.press.as_deref()?;
        report.integrity = self.tanks[1].frame.integrity();
        report.armor = self.tanks[1].armor.normalized_health();
        Some(report)
    }
}
