use engine_common::RenderPoint;
use engine_core::Vec2;

use crate::{SegmentId, digits};

/// The room's height in its own units: one of them is a 480th of it,
/// [`Layout::room_unit`].
pub(crate) const ROOM_UNITS: f32 = 480.0;
pub(crate) const FACE_WIDTH_UNITS: f32 = 30.0;
pub(crate) const FACE_HEIGHT_UNITS: f32 = 9.0;
/// A cell of the face, a digit block's side, in meters. The face is 120 m
/// wide and 36 m tall on every display.
pub(crate) const PITCH: f32 = 4.0;
const FRAME_HEIGHT_FRACTION: f32 = 0.08;
pub(crate) const DIGIT_ORIGINS: [f32; 4] = [0.0, 7.0, 17.0, 24.0];
/// The cabinet's display, 4:3, on which what Clock made for the room's old
/// pull has the speeds and times written for it.
pub(crate) const CABINET_ASPECT: f32 = 4.0 / 3.0;
/// Below-face clearance (in room units, after the standard gap) under which a
/// chess visit lifts and compacts the clock face into a top header band so the
/// board stays large and readable on short landscape screens such as HyperPixel
/// (800x480) and 16:9 displays, while leaving 4:3 cabinets and portrait alone.
const CHESS_COMPACT_THRESHOLD_UNITS: f32 = 105.0;
/// Face scale when compacted into the top header band during a chess visit.
const CHESS_COMPACT_SCALE: f32 = 0.55;
/// Gap kept between the canopy underside and the top of the compact face, in
/// compact face pitches.
const CHESS_COMPACT_TOP_MARGIN_PITCHES: f32 = 0.75;
/// Standard clearance below the face, matching `chess::stage::BELOW_FACE`.
const CHESS_FACE_CLEARANCE_PITCHES: f32 = 0.25;

/// The rendered cells and their colliders use the same geometry, in meters.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layout {
    pub bounds_min: RenderPoint,
    pub bounds_max: RenderPoint,
    pub pitch: f32,
    pub face_origin: RenderPoint,
    pub frame_width: f32,
    pub floor_y: f32,
    /// Underside of the decorative rain canopy; this is not a collider.
    pub canopy_y: f32,
}

impl Layout {
    /// The room at `aspect_ratio`. The face is the same size on every
    /// display, so the room is as tall as the face needs: across, the face
    /// fills it between margins of 6% of its width, or a 30th of its height
    /// where that is more; up and down, the frame's bands take 8% of its
    /// height each, and the face and a cell more take what is left after
    /// 18% for the AM/PM letters and the characters.
    pub fn new(aspect_ratio: f32) -> Self {
        let face = FACE_WIDTH_UNITS * PITCH;
        let min_height =
            (FACE_HEIGHT_UNITS + 1.0) * PITCH / (1.0 - FRAME_HEIGHT_FRACTION * 2.0 - 0.18);
        // Solve for width directly. Where the 6% margins set the view,
        // all displays get exactly the same floor and course coordinates.
        let width = (face / 0.88)
            .max(face * aspect_ratio / (aspect_ratio - 2.0 / 30.0))
            .max(min_height * aspect_ratio);
        let height = width / aspect_ratio;
        let bounds_min = RenderPoint::new(-width * 0.5, -height * 0.5);
        let bounds_max = RenderPoint::new(width * 0.5, height * 0.5);
        // The rails and hinged door panels share one thickness in meters.
        let frame_width = 2.25;
        let floor_y = bounds_min.y + height * FRAME_HEIGHT_FRACTION;
        let canopy_y = bounds_max.y - height * FRAME_HEIGHT_FRACTION;
        let face_origin = RenderPoint::new(
            -FACE_WIDTH_UNITS * PITCH * 0.5,
            -FACE_HEIGHT_UNITS * PITCH * 0.5,
        );
        Self {
            bounds_min,
            bounds_max,
            pitch: PITCH,
            face_origin,
            frame_width,
            floor_y,
            canopy_y,
        }
    }

    /// The room's height, all of which the camera shows. What is sized to the
    /// view rather than to the face reads it here.
    pub fn room_height(self) -> f32 {
        self.bounds_max.y - self.bounds_min.y
    }

    /// One of the room's own units, a 480th of its height. Strokes are in
    /// them: the renderer takes a stroke's width in pixels, and Clock sized
    /// its strokes to the view, so a width `w` long in the room is drawn
    /// `w / room_unit()` wide.
    pub fn room_unit(self) -> f32 {
        self.room_height() / ROOM_UNITS
    }

    /// How quickly what Clock made for the room's old pull goes here, against
    /// the cabinet. The room pulled 400 of its own units a second squared,
    /// which was 85 m/s² on the cabinet, 68 on the HyperPixel and 189 in
    /// portrait. At the world's 18 m/s² what was made for it keeps its shape,
    /// slowed as a fall is by the square root of how much stronger the old
    /// pull was: 2.17, 1.95 and 3.24 times. Its speeds and times are written
    /// for the cabinet, so here its speeds and rates go as this, 1, 1.12 and
    /// 0.67, its times as one over it and its accelerations as its square.
    pub fn room_pace(self) -> f32 {
        (Self::new(CABINET_ASPECT).room_height() / self.room_height()).sqrt()
    }

    /// The ticks here of what takes `ticks` on the cabinet at the room's pace.
    pub fn room_ticks(self, ticks: u64) -> u64 {
        (ticks as f32 / self.room_pace()).round() as u64
    }

    pub fn digit_origin(self, slot: usize) -> RenderPoint {
        RenderPoint::new(
            self.face_origin.x + DIGIT_ORIGINS[slot] * self.pitch,
            self.face_origin.y,
        )
    }

    pub fn cell_center(self, id: SegmentId, cell: digits::GridCell) -> Vec2 {
        self.slot_cell_center(usize::from(id.digit_slot), cell)
    }

    pub fn slot_cell_center(self, slot: usize, cell: digits::GridCell) -> Vec2 {
        let origin = self.digit_origin(slot);
        Vec2::new(
            origin.x + (f32::from(cell.x) + 0.5) * self.pitch,
            origin.y + (f32::from(cell.y) + 0.5) * self.pitch,
        )
    }

    /// The band of y a slot's glyph occupies, which the slides and reels that
    /// carry glyphs through a slot are clipped to.
    pub fn digit_band(self) -> [f32; 2] {
        [
            self.face_origin.y,
            self.face_origin.y + FACE_HEIGHT_UNITS * self.pitch,
        ]
    }

    pub fn segment_center(self, id: SegmentId) -> Vec2 {
        let cells = digits::cells(id.kind);
        (self.cell_center(id, cells[0]) + self.cell_center(id, cells[cells.len() - 1])) * 0.5
    }

    pub fn drain_half_width(self) -> f32 {
        self.pitch * 0.85
    }

    /// Leave room below the drain until the whole piece has fallen clear.
    pub fn debris_cutoff(self) -> f32 {
        self.bounds_min.y - 3.
    }

    /// Compact top-band face layout used during a chess visit on displays where
    /// the centered face leaves too little vertical room for a readable board.
    /// Returns `None` on displays with ample below-face height (e.g. 4:3 and
    /// portrait).
    pub fn compact_chess_face(self) -> Option<Self> {
        let below = self.face_origin.y - self.floor_y - CHESS_FACE_CLEARANCE_PITCHES * self.pitch;
        if below >= CHESS_COMPACT_THRESHOLD_UNITS * self.room_unit() {
            return None;
        }
        let pitch = self.pitch * CHESS_COMPACT_SCALE;
        let top = self.canopy_y - CHESS_COMPACT_TOP_MARGIN_PITCHES * pitch;
        let face_origin = RenderPoint::new(
            -FACE_WIDTH_UNITS * pitch * 0.5,
            top - FACE_HEIGHT_UNITS * pitch,
        );
        Some(Self {
            pitch,
            face_origin,
            ..self
        })
    }

    /// The face layout active during a chess visit: compacted into the top band
    /// when below-face room is tight, otherwise unchanged.
    pub fn chess_face(self) -> Self {
        self.compact_chess_face().unwrap_or(self)
    }

    /// Smoothly interpolates the face pitch and vertical center toward `target`
    /// while keeping the room bounds, floor, canopy, and horizontal centering.
    pub fn lerp_face(self, target: Self, blend: f32) -> Self {
        let t = blend.clamp(0.0, 1.0);
        if t <= 0.0 {
            return self;
        }
        if t >= 1.0 {
            return target;
        }
        let ease = t * t * (3.0 - 2.0 * t);
        let pitch = self.pitch + (target.pitch - self.pitch) * ease;
        let from_center_y = self.face_origin.y + FACE_HEIGHT_UNITS * self.pitch * 0.5;
        let to_center_y = target.face_origin.y + FACE_HEIGHT_UNITS * target.pitch * 0.5;
        let center_y = from_center_y + (to_center_y - from_center_y) * ease;
        let face_origin = RenderPoint::new(
            -FACE_WIDTH_UNITS * pitch * 0.5,
            center_y - FACE_HEIGHT_UNITS * pitch * 0.5,
        );
        Self {
            pitch,
            face_origin,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meridiem::{Glyph, PIXEL_SIZE};

    #[test]
    fn centered_face_and_equal_eight_percent_bands_fit_every_supported_aspect() {
        for aspect in [0.25, 0.6, 0.75, 1024.0 / 768.0, 800.0 / 480.0, 4.0] {
            let layout = Layout::new(aspect);
            assert_eq!(layout.floor_y, -layout.canopy_y);
            assert!(
                (layout.floor_y - layout.bounds_min.y - layout.room_height() * 0.08).abs() < 1e-4
            );
            assert_eq!(
                layout.face_origin.x + FACE_WIDTH_UNITS * layout.pitch * 0.5,
                0.0
            );
            assert_eq!(
                layout.face_origin.y + FACE_HEIGHT_UNITS * layout.pitch * 0.5,
                0.0
            );
            assert!(layout.face_origin.y > layout.floor_y);
            assert!(layout.face_origin.y + FACE_HEIGHT_UNITS * layout.pitch < layout.canopy_y);
            for glyph in [Glyph::A, Glyph::P, Glyph::M] {
                for cell in glyph.cells() {
                    let center = glyph.cell_center(layout, cell);
                    assert!(center.y - layout.pitch * PIXEL_SIZE * 0.5 > layout.floor_y);
                }
            }
        }
    }

    #[test]
    fn framing_keeps_the_rooms_proportions_around_a_face_120_m_wide() {
        // The cells the room's own units gave the face before the room was
        // in meters, 480 of them tall: the face now has cells of 4 m, so the
        // room is 4 m for each of those units the cell was.
        for (aspect, pitch_in_room_units) in [
            (0.25, 88.0 / 30.0),
            (0.6, 8.448),
            (1024.0 / 768.0, 18.773_333),
            (800.0 / 480.0, 23.466_667),
            (4.0, 31.68),
        ] {
            let layout = Layout::new(aspect);
            assert_eq!(layout.pitch, 4.0);
            let height = ROOM_UNITS * 4.0 / pitch_in_room_units;
            assert!(
                (layout.room_height() / height - 1.0).abs() < 1e-5,
                "aspect={aspect}: {} m against {height} m",
                layout.room_height()
            );
            assert!((layout.room_unit() * pitch_in_room_units - 4.0).abs() < 1e-4);
            for (slot, origin) in DIGIT_ORIGINS.into_iter().enumerate() {
                assert_eq!(
                    layout.digit_origin(slot).x,
                    layout.face_origin.x + origin * layout.pitch
                );
            }
        }
    }
}
