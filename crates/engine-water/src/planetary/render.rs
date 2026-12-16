//! Bounded, LOD-aware world-space water polygon extraction for planetary polar
//! oceans and lakes (#1044).
//!
//! Full 360° oceans are split into two clean 180° annular strips so rasterizers
//! and GPU earcut tessellators never face a pinhole seam polygon.

use std::f64::consts::TAU;

use engine_core::Vec2;

use super::PolarPlanet;

const VISIBLE_DEPTH_EPSILON: f64 = 1e-4;
/// Target screen pixels per angular water segment when choosing orbital LOD.
const TARGET_SEGMENT_PIXELS: f64 = 4.0;

/// One contiguous world-space wet ocean/lake arc ready to convert into a filled
/// polygon plus an exposed surface rim highlight.
#[derive(Debug, Clone, PartialEq)]
pub struct PolarWaterArc {
    pub planet: usize,
    /// Closed CCW world-space polygon tracing outer water surface then returning
    /// along the planet bed.
    pub polygon: Vec<Vec2>,
    /// Exposed outer free-surface polyline in CCW order.
    pub rim: Vec<Vec2>,
}

/// Computes an integer angular stride (`1, 2, 3, ...`) for `planet_radius` under
/// an orthographic camera spanning `camera_height` meters across `viewport_height`
/// pixels so zoomed-out orbital views keep vertex counts bounded for Pi 4/5.
pub fn lod_stride(
    planet_radius: f64,
    camera_height: f64,
    viewport_height: f64,
    columns: usize,
) -> usize {
    if columns <= 16
        || !planet_radius.is_finite()
        || planet_radius <= 0.0
        || !camera_height.is_finite()
        || camera_height <= 0.0
        || !viewport_height.is_finite()
        || viewport_height <= 0.0
    {
        return 1;
    }
    let pixels_per_meter = viewport_height / camera_height;
    let arc_pixels = (TAU * planet_radius / columns as f64) * pixels_per_meter;
    if arc_pixels >= TARGET_SEGMENT_PIXELS {
        1
    } else {
        let desired = (TARGET_SEGMENT_PIXELS / arc_pixels.max(0.05)).floor() as usize;
        // Never decimate below 16 segments around a full planet.
        desired.clamp(1, (columns / 16).max(1))
    }
}

pub(super) fn build_arcs(
    planets: &[PolarPlanet],
    camera_height: f64,
    viewport_height: f64,
) -> Vec<PolarWaterArc> {
    let mut arcs = Vec::new();
    for (planet_idx, planet) in planets.iter().enumerate() {
        let n = planet.columns();
        if n == 0 {
            continue;
        }
        let wet: Vec<bool> = (0..n)
            .map(|c| planet.bed_radius[c] > 0.0 && planet.depth_at(c) > VISIBLE_DEPTH_EPSILON)
            .collect();
        if !wet.iter().any(|&w| w) {
            continue;
        }
        let max_surf = (0..n)
            .filter(|&c| wet[c])
            .map(|c| planet.surface_radius_at(c))
            .fold(planet.reference_radius(), f64::max);
        let stride = lod_stride(max_surf, camera_height, viewport_height, n);

        if wet.iter().all(|&w| w) {
            // Split a full 360° ocean into two clean 180° annular strips so the
            // polygon is simple (no hole/seam cut) in every renderer, using
            // identical wrap-aware boundary samples at both artificial cuts.
            let half = n / 2;
            if let Some(a) = build_span_arc(planet_idx, planet, 0, half, stride, true) {
                arcs.push(a);
            }
            if let Some(b) = build_span_arc(planet_idx, planet, half, n - half, stride, true) {
                arcs.push(b);
            }
            continue;
        }

        // Start scanning immediately after a dry column so wrap-around seas form
        // a single contiguous arc instead of splitting arbitrarily at θ = 0.
        let first_dry = wet.iter().position(|&w| !w).unwrap();
        let mut offset = 0usize;
        while offset < n {
            let idx = (first_dry + offset) % n;
            if !wet[idx] {
                offset += 1;
                continue;
            }
            let start = idx;
            let mut len = 0usize;
            while offset < n && wet[(first_dry + offset) % n] {
                len += 1;
                offset += 1;
            }
            if let Some(arc) = build_span_arc(planet_idx, planet, start, len, stride, false) {
                arcs.push(arc);
            }
        }
    }
    arcs
}

fn build_span_arc(
    planet_idx: usize,
    planet: &PolarPlanet,
    start_col: usize,
    col_len: usize,
    stride: usize,
    wrap_endpoints: bool,
) -> Option<PolarWaterArc> {
    if col_len == 0 {
        return None;
    }
    let n = planet.columns();
    let dtheta = planet.dtheta();
    let step = stride.max(1);

    // Sample boundary vertices along `[0..=col_len]` at stride steps, always
    // keeping both exact endpoints so arcs meet seamlessly.
    let mut boundaries = Vec::with_capacity(col_len / step + 3);
    let mut k = 0usize;
    while k < col_len {
        boundaries.push(k);
        k += step;
    }
    if *boundaries.last().unwrap_or(&usize::MAX) != col_len {
        boundaries.push(col_len);
    }
    if boundaries.len() < 2 {
        return None;
    }

    let mut rim = Vec::with_capacity(boundaries.len());
    let mut inner = Vec::with_capacity(boundaries.len());

    for &b in &boundaries {
        let local_angle = (((start_col + b) % n) as f64) * dtheta;
        let (r_surf, r_bed) = if !wrap_endpoints && b == 0 {
            let c = start_col % n;
            (planet.surface_radius_at(c), planet.bed_radius[c])
        } else if !wrap_endpoints && b == col_len {
            let c = (start_col + col_len - 1) % n;
            (planet.surface_radius_at(c), planet.bed_radius[c])
        } else {
            let c_prev = (start_col + b + n - 1) % n;
            let c_next = (start_col + b) % n;
            (
                0.5 * (planet.surface_radius_at(c_prev) + planet.surface_radius_at(c_next)),
                0.5 * (planet.bed_radius[c_prev] + planet.bed_radius[c_next]),
            )
        };
        rim.push(planet.pose.world_point(r_surf, local_angle));
        inner.push(planet.pose.world_point(r_bed, local_angle));
    }

    let mut polygon = Vec::with_capacity(rim.len() + inner.len());
    polygon.extend_from_slice(&rim);
    polygon.extend(inner.into_iter().rev());

    Some(PolarWaterArc {
        planet: planet_idx,
        polygon,
        rim,
    })
}
