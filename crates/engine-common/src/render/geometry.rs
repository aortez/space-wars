//! Immutable polygon artwork for retained GPU tessellation.
//!
//! [`PolygonGeometryHint`] attaches an optional hint to already-materialized
//! primitives; renderers may ignore it. [`RetainedPolygonGroup`] carries
//! authoritative unmaterialized polygons that renderers must draw or expand
//! with [`super::RenderFrame::materialize_retained_groups`].
use super::{RenderColor, RenderPoint, RenderPolygon};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
pub struct PolygonGeometry {
    polygons: Vec<RenderPolygon>,
    bytes: usize,
    extent: f64,
}

impl PolygonGeometry {
    /// Bounded, finite artwork with fixed styles and logical-pixel strokes.
    /// Replace the Arc after geometry OR style changes; never mutate a definition.
    pub fn new(polygons: Vec<RenderPolygon>) -> Result<Self, String> {
        if polygons.is_empty() || polygons.len() > 4096 {
            return Err("invalid retained polygon group size".into());
        }
        let mut bytes = polygons.capacity() * std::mem::size_of::<RenderPolygon>();
        let mut extent = 0.0_f64;
        for p in &polygons {
            if !(3..=256).contains(&p.points.len())
                || p.fill.is_none() && p.stroke.is_none()
                || p.fill
                    .is_some_and(|f| !valid_color(f.color) || f.color.a == 0.0)
                || p.stroke.is_some_and(|s| {
                    !valid_color(s.color)
                        || s.color.a == 0.0
                        || !s.width.is_finite()
                        || s.width <= 0.0
                })
            {
                return Err("invalid retained polygon style/shape".into());
            }
            bytes += p.points.capacity() * std::mem::size_of::<RenderPoint>();
            for p in &p.points {
                if !p.x.is_finite() || !p.y.is_finite() {
                    return Err("non-finite retained source point".into());
                }
                extent = extent.max(f64::from(p.x).abs() + f64::from(p.y).abs());
            }
        }
        Ok(Self {
            polygons,
            bytes,
            extent,
        })
    }
    pub fn polygons(&self) -> &[RenderPolygon] {
        &self.polygons
    }
    pub fn len(&self) -> usize {
        self.polygons.len()
    }
    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }
    pub fn payload_bytes(&self) -> usize {
        self.bytes
    }
    pub fn extent(&self) -> f64 {
        self.extent
    }
}

fn valid_color(c: RenderColor) -> bool {
    [c.r, c.g, c.b, c.a]
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}

/// A hint for a contiguous range of ordinary primitives in one layer. Layer
/// indices, not Z values, disambiguate layers with equal Z. Producers retain the
/// definition across frames; pointer identity is local, never persisted.
#[derive(Debug, Clone, PartialEq)]
pub struct PolygonGeometryHint {
    pub layer: usize,
    pub first: usize,
    pub geometry: Arc<PolygonGeometry>,
    pub position: RenderPoint,
    pub angle: f32,
}

/// An authoritative unmaterialized polygon group omitted from `layers` to avoid
/// world-space point construction on the GPU path. Draws at `first` in
/// `layers[layer].primitives`, in list order among groups sharing `(layer, first)`.
///
/// Unlike [`PolygonGeometryHint`], renderers must draw this group rather than
/// skipping it. Call [`super::RenderFrame::materialize_retained_groups`] before
/// serializing a frame, because [`super::RenderFrame::retained_groups`] is
/// skipped by serde.
#[derive(Debug, Clone, PartialEq)]
pub struct RetainedPolygonGroup {
    pub layer: usize,
    pub first: usize,
    pub geometry: Arc<PolygonGeometry>,
    pub position: RenderPoint,
    pub angle: f32,
}

impl RetainedPolygonGroup {
    /// Writes the world-space transform of `local` into `out`, reusing its
    /// point buffer.
    pub fn world_polygon_into(
        &self,
        rotation: (f32, f32),
        local: &RenderPolygon,
        out: &mut RenderPolygon,
    ) {
        let (sin, cos) = rotation;
        out.points.clear();
        out.points.extend(local.points.iter().map(|p| {
            RenderPoint::new(
                self.position.x + (p.x * cos - p.y * sin),
                self.position.y + (p.x * sin + p.y * cos),
            )
        }));
        out.fill = local.fill;
        out.stroke = local.stroke;
    }

    /// Converts this group into an optional hint placed at `first`.
    pub fn into_hint(self, first: usize) -> PolygonGeometryHint {
        PolygonGeometryHint {
            layer: self.layer,
            first,
            geometry: self.geometry,
            position: self.position,
            angle: self.angle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderFrame;
    #[test]
    fn hints_are_not_wire_or_equality_state() {
        let ordinary = RenderFrame::default();
        let mut hinted = ordinary.clone();
        hinted.geometry_hints.push(PolygonGeometryHint {
            layer: 0,
            first: 0,
            position: RenderPoint::ZERO,
            angle: 0.0,
            geometry: Arc::new(
                PolygonGeometry::new(vec![RenderPolygon::filled(
                    vec![
                        RenderPoint::ZERO,
                        RenderPoint::new(1., 0.),
                        RenderPoint::new(0., 1.),
                    ],
                    RenderColor::RED,
                )])
                .unwrap(),
            ),
        });
        let serialized = toml::to_string(&hinted).unwrap();
        assert_eq!(serialized, toml::to_string(&ordinary).unwrap());
        let restored: RenderFrame = toml::from_str(&serialized).unwrap();
        assert_eq!(hinted, restored);
        assert!(restored.geometry_hints.is_empty());
    }

    #[test]
    fn materialize_retained_groups_shifts_existing_hints_and_ignores_out_of_range() {
        use crate::{RenderLayer, RenderPrimitive};

        let tri = |x: f32| {
            RenderPolygon::filled(
                vec![
                    RenderPoint::new(x, 0.0),
                    RenderPoint::new(x + 1.0, 0.0),
                    RenderPoint::new(x, 1.0),
                ],
                RenderColor::RED,
            )
        };
        let geom_one = Arc::new(PolygonGeometry::new(vec![tri(10.0)]).unwrap());
        let geom_two = Arc::new(PolygonGeometry::new(vec![tri(20.0), tri(30.0)]).unwrap());

        let mut frame = RenderFrame::default();
        frame.layers.push(RenderLayer {
            z: 0,
            primitives: vec![
                RenderPrimitive::Polygon(tri(0.0)),
                RenderPrimitive::Polygon(tri(1.0)),
                RenderPrimitive::Polygon(tri(2.0)),
                RenderPrimitive::Polygon(tri(3.0)),
            ],
        });
        // Hint before insertion (index 0, len 1): untouched.
        frame.geometry_hints.push(PolygonGeometryHint {
            layer: 0,
            first: 0,
            geometry: geom_one.clone(),
            position: RenderPoint::ZERO,
            angle: 0.0,
        });
        // Hint spanning an insertion at index 2 (indices 1..3): split and dropped.
        frame.geometry_hints.push(PolygonGeometryHint {
            layer: 0,
            first: 1,
            geometry: geom_two.clone(),
            position: RenderPoint::ZERO,
            angle: 0.0,
        });
        // Hint at/after insertion (index 2, len 1): shifted by 2.
        frame.geometry_hints.push(PolygonGeometryHint {
            layer: 0,
            first: 2,
            geometry: geom_one.clone(),
            position: RenderPoint::ZERO,
            angle: 0.0,
        });

        frame.retained_groups.push(RetainedPolygonGroup {
            layer: 0,
            first: 2,
            geometry: geom_two.clone(),
            position: RenderPoint::new(5.0, 0.0),
            angle: 0.0,
        });
        // Trailing group at len (index 4).
        frame.retained_groups.push(RetainedPolygonGroup {
            layer: 0,
            first: 4,
            geometry: geom_one.clone(),
            position: RenderPoint::new(7.0, 0.0),
            angle: 0.0,
        });
        // Out-of-range first index is ignored.
        frame.retained_groups.push(RetainedPolygonGroup {
            layer: 0,
            first: 99,
            geometry: geom_one.clone(),
            position: RenderPoint::ZERO,
            angle: 0.0,
        });

        // Retained groups participate in RenderFrame equality.
        assert_ne!(frame, RenderFrame::default());

        frame.materialize_retained_groups();
        assert!(frame.retained_groups.is_empty());
        // 4 original + 2 inserted at index 2 + 1 trailing = 7 primitives.
        assert_eq!(frame.layers[0].primitives.len(), 7);
        // Existing untouched hint (first=0), shifted hint (first=4), plus two materialized hints (first=2, first=6).
        let firsts: Vec<usize> = frame.geometry_hints.iter().map(|h| h.first).collect();
        assert_eq!(firsts, vec![0, 4, 2, 6]);
    }
}
