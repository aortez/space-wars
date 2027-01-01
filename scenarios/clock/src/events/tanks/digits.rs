//! The face as the duel meets it: one fixed body with a box for every lit
//! digit cell that stands, both colon cells and the AM/PM pixels, rebuilt when
//! the reading changes or a cell comes loose. Every solid actor in the duel
//! (tanks, shells, loose blocks, dirt, wreck pieces and spacelings) solves
//! against the boxes, and a plotting CPU plots around them.
use super::*;
use crate::{
    DIGIT_SLOT_COUNT, GridCell,
    digit_surfaces::{CELL_HALF, bit},
    digits::DisplaySnapshot,
    fonts::{self, CellMask},
    meridiem,
};
use engine_rapier::world::{
    BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    loading::{ContactSource, RegionId, RegionToken},
};

pub(super) const BODY: PhysicsId = PhysicsId::new(canonical::TANKS_DIGITS.start);

/// The middles of the colon's two cells, in pitches from the face's lower
/// left corner.
const COLON_X: f32 = 15.0;
const COLON_ROWS: [f32; 2] = [2.75, 6.25];

/// The most boxes the face holds: every digit cell, the colon's two and the
/// AM/PM pixels.
pub const MAX_CELLS: usize = fonts::MAX_DIGIT_CELLS + COLON_ROWS.len() + meridiem::MAX_CELLS;

/// The underside of row-0 standing digit cells in world coordinates.
pub(super) fn bottom(layout: Layout) -> f32 {
    layout.face_origin.y + (0.5 - CELL_HALF) * layout.pitch
}

/// Encodes a standing cell's `(slot, cell)` into a non-zero loading patch;
/// fixed colon and AM/PM cells encode to `0`.
pub(super) fn encode_patch(home: Option<(u8, GridCell)>) -> u32 {
    match home {
        Some((slot, cell)) => 1 + (u32::from(slot) << 8) + bit(cell) as u32,
        None => 0,
    }
}

/// Decodes a standing digit collider's loading patch back into `(slot, cell)`.
#[cfg(test)]
pub(super) fn decode_patch(patch: u32) -> Option<(usize, GridCell)> {
    let encoded = patch.checked_sub(1)?;
    let slot = (encoded >> 8) as usize;
    let index = (encoded & 0xff) as usize;
    (slot < DIGIT_SLOT_COUNT && index < crate::digit_surfaces::GRID_CELLS).then_some((
        slot,
        GridCell {
            x: (index % 6) as i8,
            y: (index / 6) as i8,
        },
    ))
}

/// One square the face draws: its middle, half its width, and the digit cell
/// it belongs to (or `None` for the fixed colon and AM/PM).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub center: Vec2,
    pub half: f32,
    pub home: Option<(u8, GridCell)>,
}

/// The squares the face draws for `display`: the lit digit cells, both colon
/// cells even while the colon blinks off, and the AM/PM pixels. A digit the
/// shells have damaged has only the cells `standing` gives it.
pub fn cells(
    layout: Layout,
    display: DisplaySnapshot,
    standing: [Option<CellMask>; DIGIT_SLOT_COUNT],
) -> Vec<Cell> {
    let mut cells = Vec::new();
    for (slot, digit) in display.digits.into_iter().enumerate() {
        let lit = standing[slot].unwrap_or_else(|| fonts::glyph(display.font, digit));
        for cell in lit.cells() {
            cells.push(Cell {
                center: layout.slot_cell_center(slot, cell),
                half: CELL_HALF * layout.pitch,
                home: Some((slot as u8, cell)),
            });
        }
    }
    for row in COLON_ROWS {
        cells.push(Cell {
            center: Vec2::new(
                layout.face_origin.x + COLON_X * layout.pitch,
                layout.face_origin.y + row * layout.pitch,
            ),
            half: CELL_HALF * layout.pitch,
            home: None,
        });
    }
    if let Some(label) = display.meridiem {
        for glyph in meridiem::Glyph::for_label(label) {
            for cell in glyph.cells() {
                cells.push(Cell {
                    center: glyph.cell_center(layout, cell),
                    half: meridiem::PIXEL_SIZE * layout.pitch * 0.5,
                    home: None,
                });
            }
        }
    }
    cells
}

#[derive(Clone, Copy, PartialEq)]
struct SyncKey {
    face_origin: Vec2,
    pitch: f32,
    font: engine_common::ClockFont,
    digits: [Option<u8>; DIGIT_SLOT_COUNT],
    meridiem: Option<&'static str>,
    standing: [Option<CellMask>; DIGIT_SLOT_COUNT],
}

impl SyncKey {
    fn of(
        layout: Layout,
        display: DisplaySnapshot,
        standing: [Option<CellMask>; DIGIT_SLOT_COUNT],
    ) -> Self {
        Self {
            face_origin: Vec2::new(layout.face_origin.x, layout.face_origin.y),
            pitch: layout.pitch,
            font: display.font,
            digits: display.digits,
            meridiem: display.meridiem,
            standing,
        }
    }
}

/// The face's boxes in the arena, as last built.
#[derive(Default)]
pub struct Solids {
    cells: Vec<Cell>,
    groups: Vec<CollisionGroups>,
    region: Option<RegionToken>,
    synced: Option<SyncKey>,
}

impl Solids {
    /// Whether the standing face boxes already match `(layout, display, standing)`.
    /// The colon's blinking does not affect the face geometry.
    pub(super) fn is_current(
        &self,
        layout: Layout,
        display: DisplaySnapshot,
        standing: [Option<CellMask>; DIGIT_SLOT_COUNT],
    ) -> bool {
        self.synced == Some(SyncKey::of(layout, display, standing))
    }

    /// Builds the boxes for `display`, or rebuilds them when its cells differ
    /// from the last: a new minute, font or time format, or a cell come
    /// loose. The colon's blinking changes nothing.
    pub fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        display: DisplaySnapshot,
        standing: [Option<CellMask>; DIGIT_SLOT_COUNT],
    ) {
        let key = SyncKey::of(layout, display, standing);
        if self.synced == Some(key) {
            return;
        }
        let cells = cells(layout, display, standing);
        if cells == self.cells {
            self.synced = Some(key);
            return;
        }
        assert!(cells.len() <= MAX_CELLS);
        let colliders: Vec<_> = cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let mut collider = ColliderSpec::cuboid(
                    ColliderId::new(BODY, ColliderRole::PRIMARY, index as u16),
                    cell.half,
                    cell.half,
                );
                collider.local_position = cell.center;
                collider.friction = 1.0;
                collider.restitution = 0.0;
                // Collide with every Tanks actor (tanks, shells, loose blocks,
                // dirt, wreck pieces, spacelings), ducks, and Joust crows,
                // while letting scripted crows fly cleanly past digit faces and
                // letting the spider hold its own `SPIDER_SURFACES` proxies.
                collider.collision_groups = crate::arena::TANKS_DIGIT_FRAME;
                collider
            })
            .collect();
        let body = BodyId::new(BODY, BodyRole::PRIMARY);
        if world.contains_entity(BODY) {
            assert!(world.replace_colliders(body, ColliderRole::PRIMARY, &colliders));
        } else {
            assert!(world.insert_body(
                body,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..BodySpec::default()
                },
                &colliders
            ));
        }
        if !self
            .region
            .is_some_and(|token| world.loading_region_is_live(token))
        {
            self.region = world
                .create_loading_region(
                    RegionId {
                        entity: BODY,
                        part: 0,
                    },
                    body,
                )
                .ok();
        }
        if let Some(region) = self.region {
            for (index, cell) in cells.iter().enumerate() {
                let id = ColliderId::new(BODY, ColliderRole::PRIMARY, index as u16);
                let source = ContactSource {
                    region,
                    patch: encode_patch(cell.home),
                };
                world
                    .bind_loading_collider(id, source)
                    .expect("a standing face cell's collider");
            }
        }
        self.groups = vec![crate::arena::TANKS_DIGIT_FRAME; cells.len()];
        self.cells = cells;
        self.synced = Some(key);
    }

    /// Updates collision groups on top standing digit cells so scripted crows
    /// stand directly on the single physical `TANKS_DIGITS` face without
    /// spawning duplicate `CROW_PERCHES` colliders that could split block or
    /// shell impacts.
    pub(crate) fn apply_crow_perches(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        perches: &[Option<crate::crow::Perch>; crate::crow::PERCH_COLUMNS],
        crows: &[Option<Vec2>; crate::crow::MAX_CROWS],
    ) {
        if !world.contains_entity(BODY) {
            return;
        }
        for (index, (cell, groups)) in self.cells.iter().zip(&mut self.groups).enumerate() {
            let desired = match cell.home {
                Some((slot, grid)) => {
                    let col = usize::from(slot) * 6 + grid.x as usize;
                    match perches.get(col).and_then(|p| *p) {
                        Some(perch) if perch.key == [slot, grid.x as u8, grid.y as u8] => {
                            let held =
                                crate::crow::body::crows_holding_perch(crows, perch.feet, layout);
                            crate::arena::tanks_crow_perch(held)
                        }
                        _ => crate::arena::TANKS_DIGIT_FRAME,
                    }
                }
                None => crate::arena::TANKS_DIGIT_FRAME,
            };
            if desired != *groups {
                let id = ColliderId::new(BODY, ColliderRole::PRIMARY, index as u16);
                assert!(
                    world.set_collision_groups(id, desired),
                    "standing digit collider {index}"
                );
                *groups = desired;
            }
        }
    }

    /// Restores every standing digit cell to `arena::TANKS_DIGIT_FRAME` when no
    /// scripted crow visit is sharing the duel's digit face.
    pub(crate) fn clear_crow_perches(&mut self, world: &mut PhysicsWorld) {
        if !world.contains_entity(BODY) {
            return;
        }
        for (index, groups) in self.groups.iter_mut().enumerate() {
            if *groups != crate::arena::TANKS_DIGIT_FRAME {
                let id = ColliderId::new(BODY, ColliderRole::PRIMARY, index as u16);
                assert!(
                    world.set_collision_groups(id, crate::arena::TANKS_DIGIT_FRAME),
                    "standing digit collider {index}"
                );
                *groups = crate::arena::TANKS_DIGIT_FRAME;
            }
        }
    }

    /// The standing cell that owns collider `part`, if any.
    pub(super) fn cell_at_part(&self, part: u16) -> Option<Cell> {
        self.cells.get(usize::from(part)).copied()
    }

    /// Whether `(slot, cell)` already had a standing collider on the face.
    pub(super) fn contains_home(&self, slot: usize, cell: GridCell) -> bool {
        let home = Some((slot as u8, cell));
        self.cells.iter().any(|existing| existing.home == home)
    }

    /// Lowest underside among standing face cells intersecting `[min_x, max_x]`,
    /// capped at `default_bottom` (the row-0 digit underside). Accounts for
    /// AM/PM pixels extending lower near the right edge in 12-hour format.
    pub(super) fn ceiling_over(&self, min_x: f32, max_x: f32, default_bottom: f32) -> f32 {
        self.cells
            .iter()
            .filter(|cell| cell.center.x + cell.half >= min_x && cell.center.x - cell.half <= max_x)
            .map(|cell| cell.center.y - cell.half)
            .fold(default_bottom, f32::min)
    }

    /// Removes the standing face body and retires its loading region once the
    /// fight and beaming are over (before withdrawal or on release).
    pub(super) fn release(&mut self, world: &mut PhysicsWorld) {
        if let Some(region) = self.region.take() {
            world.retire_loading_region(region);
        }
        world.remove_entity(BODY);
        self.cells.clear();
        self.synced = None;
    }

    /// The squares the boxes stand for.
    #[cfg(test)]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
}

#[cfg(test)]
mod tests;
