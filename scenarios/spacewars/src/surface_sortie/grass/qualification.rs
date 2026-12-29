//! Measurements and a fixed edit for the displayed plant qualification.
//! Excluded from normal builds. No timer or diagnostic controls plant behavior.
use super::*;
use crate::atmosphere::profiling::DrawCost;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::time::Duration;

pub static DRAW: DrawCost = DrawCost::new();

#[derive(Clone, Default)]
pub struct Profile {
    previous: Duration,
    pub steps: u64,
    pub track: Duration,
    pub prepare: Duration,
    pub advance: Duration,
    pub light: Duration,
    pub peak_step: Duration,
    pub peak_light: Duration,
    pub batches: u64,
    pub rejected_batches: u64,
    pub peak_samples: usize,
    pub peak_colliders: u64,
    pub peak_footprints: u64,
}

impl Profile {
    pub(super) fn record_light(&mut self, light: &Sunlight, elapsed: Duration) {
        self.batches += 1;
        self.rejected_batches += u64::from(light.status != SunStatus::Sampled);
        self.light += elapsed;
        self.peak_light = self.peak_light.max(elapsed);
        self.peak_samples = self.peak_samples.max(light.samples.len());
        self.peak_colliders = self.peak_colliders.max(light.collider_records);
        self.peak_footprints = self.peak_footprints.max(light.footprint_tests);
    }

    pub(in crate::surface_sortie) fn begin(&mut self, track: Duration) {
        self.previous = self.total();
        self.track += track;
    }

    pub(in crate::surface_sortie) fn finish(&mut self, elapsed: Duration) {
        self.steps += 1;
        self.advance += elapsed;
        self.peak_step = self.peak_step.max(self.total() - self.previous);
    }

    fn total(&self) -> Duration {
        self.track + self.prepare + self.advance
    }
}

impl SurfaceSortieState {
    /// Same terrain, actors, placement order and budgets as Plants On.
    /// Only available in the qualification build.
    pub fn enable_grass_control(&mut self, climate: MatchClimate) {
        self.plant_match(false, climate);
    }

    pub fn grass_profile(&self) -> Option<&Profile> {
        self.grass.as_ref().map(|bed| &bed.profile)
    }

    /// Cut the center cell of the second outer world's planted strip.
    /// Both controls get the same initial edit, with no launch, teleport,
    /// plant lookup or additional soil.
    pub fn queue_recovery_cut(&mut self) -> Result<(), TerrainError> {
        if self.world.seed != 42 || self.tick() != 0 || self.player_count() != 2 {
            return Err(TerrainError("expected the fresh seed 42 two-seat match"));
        }
        self.world.queue_planet_edit(
            2,
            TerrainEdit {
                brush: Brush::Circle {
                    center: CellCoord::new(92, 2),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
    }

    /// At the end of second 30, split three columns off planet 0. Coordinates
    /// are frozen so the Off control needs no planting or site search.
    pub fn queue_qualification_cut(&mut self) -> Result<(), TerrainError> {
        if self.world.seed != 42 || self.tick() != 1800 || self.player_count() != 2 {
            return Err(TerrainError("expected the seed 42 two-seat match at 30 s"));
        }
        let site = Site {
            origin: CellCoord::new(36, 2),
            up: [0, -1],
        };
        for ((a, b), (c, d)) in [((0, 1), (0, -2)), ((0, -2), (4, -2)), ((4, -2), (4, 1))] {
            self.world.queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Capsule {
                        start: site.cell(a, b),
                        end: site.cell(c, d),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                },
            )?;
        }
        Ok(())
    }
}

/// A real lake beside an ore shelf. Carve the same three-meter crater
/// in both copies. Removing the water after setup keeps the dry basin,
/// starting tissues and queued edit identical.
pub fn shoreline_pair() -> [SurfaceSortieState; 2] {
    let mut wet = SurfaceSortieScenario::init_material_match(79);
    wet.enable_seeded_atmospheres(79);
    wet.enable_seeded_planet_water(79);
    wet.enable_match_plants_with_climate(MatchClimate::Mild);
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut wet, &[], Duration::from_nanos(16_666_667));
    }
    wet.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle {
                    center: CellCoord::new(76, 115),
                    radius: 3,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    let mut dry = wet.clone();
    dry.world.planetary_water = None;
    [wet, dry]
}
