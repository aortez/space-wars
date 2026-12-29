//! Read-only publication: no plant tick, resource credit or support mutation.
use super::*;
use engine_common::{ClockGrassInspection, ClockGrassTissue};
use engine_terrain::CellCoord;

pub(crate) fn snapshot(state: &crate::ClockState) -> Option<ClockGrassInspection> {
    if !state.config.grass_inspection {
        return None;
    }
    let o = state.plants.plants.observe();
    // Stable focus until the organism retires; never manufacture demo tissue.
    let organism = o.tissues.iter().find(|t| t.health > 0).map(|t| t.organism);
    let tissues: Vec<_> = o
        .tissues
        .iter()
        .filter(|t| Some(t.organism) == organism)
        .map(|t| ClockGrassTissue {
            id: t.id,
            stores: t.stores,
            cell: state
                .plants
                .clips
                .cell(t.id)
                .or_else(|| {
                    let (p, _) = state.plants.clips.pose(t.id)?;
                    let soil = state.soil.as_ref()?;
                    let c = soil.terrain().local_to_cell(p - soil.origin())?;
                    Some([c.x, c.y])
                })
                .unwrap_or(t.cell),
            role: match t.role {
                engine_core::plants::Role::Root => "root",
                engine_core::plants::Role::Runner => "runner",
                engine_core::plants::Role::Shoot => "shoot",
                engine_core::plants::Role::Moss => "moss",
                engine_core::plants::Role::Wood => "wood",
                engine_core::plants::Role::Cone => "cone",
            }
            .into(),
            size: t.size,
            health: t.health,
            development: t.development,
            invested: t.invested,
            support: t.support.map(|s| [s.body, s.generation]),
        })
        .collect();
    let connections = o
        .connections
        .iter()
        .filter(|(a, b)| tissues.iter().any(|t| t.id == *a) && tissues.iter().any(|t| t.id == *b))
        .map(|(a, b)| [*a, *b])
        .collect();
    let mut soil_cells = Vec::new();
    if let (Some(soil), Some(left), Some(right)) = (
        &state.soil,
        tissues.iter().map(|t| t.cell[0]).min(),
        tissues.iter().map(|t| t.cell[0]).max(),
    ) {
        for x in (left - 1).max(0)..=(right + 1).min(soil.terrain().width() as i32 - 1) {
            for y in 0..SOIL_DEPTH_CELLS as i32 {
                if soil
                    .terrain()
                    .cell(CellCoord::new(x, y))
                    .is_some_and(|c| c.material == CLOCK_DIRT)
                    && soil.world_point([x, y]).is_some()
                {
                    soil_cells.push([x, y]);
                }
            }
        }
    }
    debug_assert!(tissues.len() <= MAX_PLANT_TISSUES && soil_cells.len() <= MAX_SOIL_CELLS);
    let rooting = tissues
        .iter()
        .filter_map(|t| {
            let a = state.plants.clips.attempt(t.id)?;
            Some(engine_common::ClockRootAttempt {
                parent: t.id,
                tip: a.site.below()?,
                settled_ms: a.settled.as_millis() as u64,
                growth_ms: a.growth.as_millis() as u64,
                phase: format!("{:?}", a.phase),
            })
        })
        .collect();
    Some(ClockGrassInspection {
        rooting,
        organism,
        tissues,
        connections,
        soil_cells,
        development_per_size: o.config.development_per_size,
    })
}
