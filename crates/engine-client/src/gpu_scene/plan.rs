//! Typed geometry, without SVG strings, UI items, or graphics context access.
//! Stroke widths and text remain logical pixels, matching the raster adapter.

use super::{PlanMode, retained::Placement};
use crate::render::{FrameLayout, Viewport};
use engine_common::{
    Camera2, Fill, PolygonGeometryHint, RenderColor, RenderFrame, RenderLayer, RenderPoint,
    RenderPolygon, RenderPrimitive, RetainedPolygonGroup, Stroke,
};
use engine_core::Vec2;

#[derive(Debug, PartialEq)]
pub(crate) enum Shape {
    Circle {
        center: RenderPoint,
        radius: f32,
    },
    Line {
        start: RenderPoint,
        end: RenderPoint,
    },
    Polygon(Vec<RenderPoint>),
    LocalPolygon(super::reusable::Polygon),
}

#[derive(Debug)]
pub(crate) struct Draw {
    pub shape: Shape,
    pub fill: Option<RenderColor>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug)]
pub(crate) struct Scene {
    pub width: u32,
    pub height: u32,
    /// Every draw but those of groups the plan left unprojected, which have
    /// none: such a group's draws are made from its placement when read.
    pub draws: Vec<Draw>,
    // Older per-polygon offscreen experiment; groups below serve live frames.
    pub reuse: Vec<super::reusable::Placement>,
    pub retained: Vec<super::retained::Placement>,
}

impl Scene {
    pub fn reusable_polygons(&self) -> usize {
        self.reuse.len()
            + self
                .draws
                .iter()
                .filter(|d| matches!(d.shape, Shape::LocalPolygon(_)))
                .count()
    }

    /// The draws, counting those of groups the plan left unprojected.
    pub fn shapes(&self) -> usize {
        self.draws.len()
            + self
                .retained
                .iter()
                .filter(|p| p.unprojected.is_some())
                .map(|p| p.definition.len())
                .sum::<usize>()
    }

    /// The scene as a plan that projects every point would have made it.
    #[cfg(test)]
    pub(crate) fn project(&mut self) {
        let mut draws = std::mem::take(&mut self.draws).into_iter();
        let mut next = 0;
        for p in &mut self.retained {
            self.draws.extend(draws.by_ref().take(p.first - next));
            next = p.first;
            p.first = self.draws.len();
            if let Some(unprojected) = p.unprojected.take() {
                for polygon in p.definition.polygons() {
                    self.draws.push(unprojected.draw(polygon).unwrap());
                }
            } else {
                self.draws.extend(draws.by_ref().take(p.definition.len()));
                next += p.definition.len();
            }
        }
        self.draws.extend(draws);
    }
}

pub(crate) fn build(
    frames: &[RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
    scale: f32,
) -> Result<Scene, String> {
    if frames.len() != 1
        || layout != FrameLayout::EqualHorizontal
        || scale != 1.0
        || viewport.x != 0.0
        || viewport.y != 0.0
    {
        return Err("gpu-scene currently supports one full-window frame at 1x only".into());
    }
    let frame = &frames[0];
    let mut builder = Projection::new(&frame.camera, viewport)?;
    if frame.retained_groups.is_empty() {
        for layer in frame.ordered_layers() {
            for primitive in &layer.primitives {
                builder.primitive(primitive)?;
            }
        }
    } else {
        let mut layers: Vec<_> = frame.layers.iter().enumerate().collect();
        layers.sort_by_key(|(_, layer)| layer.z);
        let mut scratch = RenderPolygon {
            points: Vec::new(),
            fill: None,
            stroke: None,
        };
        for (layer_index, layer) in layers {
            let mut groups: Vec<_> = frame
                .retained_groups
                .iter()
                .filter(|g| g.layer == layer_index)
                .collect();
            groups.sort_by_key(|g| g.first);
            if groups.iter().any(|g| g.first > layer.primitives.len()) {
                return Err("invalid retained group index".into());
            }
            let mut groups = groups.into_iter().peekable();
            for (index, primitive) in layer.primitives.iter().enumerate() {
                while let Some(group) = groups.next_if(|g| g.first == index) {
                    let rotation = libm::sincosf(group.angle);
                    for local in group.geometry.polygons() {
                        group.world_polygon_into(rotation, local, &mut scratch);
                        builder.polygon(&scratch)?;
                    }
                }
                builder.primitive(primitive)?;
            }
            for group in groups {
                let rotation = libm::sincosf(group.angle);
                for local in group.geometry.polygons() {
                    group.world_polygon_into(rotation, local, &mut scratch);
                    builder.polygon(&scratch)?;
                }
            }
        }
    }
    Ok(builder.finish())
}

/// Project into a shared target, retaining the camera's actual logical viewport.
/// Clipping/compositing is a separate presentation operation, not per-item alpha.
pub(super) fn frame_scene(
    frame: &RenderFrame,
    viewport: Viewport,
    size: (u32, u32),
    minimum_size: Option<f32>,
    retain: bool,
    mode: PlanMode,
    storage: Option<Scene>,
) -> Result<Scene, String> {
    let mut builder = Projection::new(&frame.camera, viewport)?;
    builder.mode = mode;
    if mode.prepares_camera() {
        builder.prepared = Some(PreparedCamera::new(frame.camera, viewport));
    }
    if mode.reuses_storage()
        && let Some(mut storage) = storage
    {
        storage.reuse.clear();
        storage.retained.clear();
        builder.scene = storage;
    }
    if mode != PlanMode::Reference {
        let mut expected_draws: usize = frame.layers.iter().map(|l| l.primitives.len()).sum();
        if mode != PlanMode::Lazy || !retain {
            expected_draws += frame
                .retained_groups
                .iter()
                .map(|g| g.geometry.len())
                .sum::<usize>();
        }
        builder
            .scene
            .draws
            .reserve(expected_draws.saturating_sub(builder.scene.draws.len()));
    }
    builder.scene.width = size.0;
    builder.scene.height = size.1;
    let mut layers: Vec<_> = frame.layers.iter().enumerate().collect();
    layers.sort_by_key(|(_, layer)| layer.z);
    for (layer_index, layer) in layers {
        let visible = |primitive: &RenderPrimitive| {
            minimum_size.is_none_or(|minimum| {
                crate::render::spacewars_overview_primitive_visible(
                    frame.camera,
                    viewport,
                    layer.z,
                    primitive,
                    minimum,
                )
            })
        };
        if mode == PlanMode::Lazy
            && retain
            && let Some(groups) =
                builder.unprojected_groups(frame, layer_index, layer, minimum_size, visible)
        {
            builder.layer_with_groups(layer, groups, visible)?;
            continue;
        }
        let mut layer_retained: Vec<_> = frame
            .retained_groups
            .iter()
            .filter(|g| g.layer == layer_index)
            .collect();
        layer_retained.sort_by_key(|g| g.first);
        if layer_retained
            .iter()
            .any(|g| g.first > layer.primitives.len())
        {
            return Err("invalid retained group index".into());
        }
        let mut layer_retained = layer_retained.into_iter().peekable();
        let mut scratch = RenderPrimitive::Polygon(RenderPolygon {
            points: Vec::new(),
            fill: None,
            stroke: None,
        });
        let filter_retained =
            minimum_size.is_some() && layer.z == crate::render::SPACEWARS_DEBRIS_LAYER;
        let emit_retained = |builder: &mut Projection,
                             group: &RetainedPolygonGroup,
                             scratch: &mut RenderPrimitive|
         -> Result<(), String> {
            let start = builder.next_draw;
            let rotation = libm::sincosf(group.angle);
            for local in group.geometry.polygons() {
                if let RenderPrimitive::Polygon(polygon) = scratch {
                    group.world_polygon_into(rotation, local, polygon);
                }
                if !filter_retained || visible(scratch) {
                    if let RenderPrimitive::Polygon(polygon) = scratch {
                        builder.polygon(polygon)?;
                    }
                }
            }
            if retain
                && builder.next_draw == start + group.geometry.len()
                && let Ok(translation) = builder.point(group.position)
            {
                let p = Placement {
                    first: start,
                    definition: group.geometry.clone(),
                    scale: viewport.height / frame.camera.height,
                    angle: group.angle - frame.camera.rotation,
                    translation,
                    unprojected: None,
                };
                if p.valid() {
                    builder.scene.retained.push(p);
                }
            }
            Ok(())
        };
        let index_hints = retain
            && (mode == PlanMode::Reference
                || frame.geometry_hints.iter().any(|h| h.layer == layer_index));
        let mut starts = if index_hints && mode != PlanMode::Reference {
            Vec::with_capacity(layer.primitives.len() + 1)
        } else {
            Vec::new()
        };
        for (index, primitive) in layer.primitives.iter().enumerate() {
            while let Some(group) = layer_retained.next_if(|g| g.first == index) {
                emit_retained(&mut builder, group, &mut scratch)?;
            }
            if index_hints {
                starts.push(builder.next_draw);
            }
            if visible(primitive) {
                builder.primitive(primitive)?;
            }
        }
        if index_hints {
            starts.push(builder.next_draw);
        }
        for group in layer_retained {
            emit_retained(&mut builder, group, &mut scratch)?;
        }
        if index_hints {
            for hint in frame
                .geometry_hints
                .iter()
                .filter(|h| h.layer == layer_index)
            {
                let Some(end) = hint.first.checked_add(hint.geometry.len()) else {
                    continue;
                };
                let Some(range) = starts.get(hint.first..=end) else {
                    continue;
                };
                // Text, transparent/empty primitives and overview filtering may
                // remove draws. Never let a hint shift or swallow its neighbors.
                if !range.windows(2).all(|w| w[1] == w[0] + 1) {
                    continue;
                }
                let Ok(translation) = builder.point(hint.position) else {
                    continue;
                };
                let p = Placement {
                    first: range[0],
                    definition: hint.geometry.clone(),
                    scale: viewport.height / frame.camera.height,
                    angle: hint.angle - frame.camera.rotation,
                    translation,
                    unprojected: None,
                };
                // Compare authoritative world points, not two differently
                // rounded screen-space projections. Close-up views magnify
                // cancellation in the latter even for exactly matching art.
                if p.valid() && hint_matches(hint, &layer.primitives[hint.first..end], mode) {
                    builder.scene.retained.push(p);
                }
            }
        }
    }
    // Stable: unprojected groups have no draws, so consecutive ones share a
    // first draw and keep their order.
    builder.scene.retained.sort_by_key(|p| p.first);
    let mut end = 0;
    builder.scene.retained.retain(|p| {
        if p.first < end {
            return false;
        }
        end = p.end().unwrap_or(usize::MAX);
        true
    });
    Ok(builder.finish())
}

fn hint_matches(
    hint: &PolygonGeometryHint,
    primitives: &[RenderPrimitive],
    mode: PlanMode,
) -> bool {
    let position = Vec2::new(hint.position.x, hint.position.y);
    let rotation = mode.prepares_camera().then(|| libm::sincosf(hint.angle));
    primitives
        .iter()
        .zip(hint.geometry.polygons())
        .all(|(world, local)| {
            let RenderPrimitive::Polygon(world) = world else {
                return false;
            };
            world.fill == local.fill
                && world.stroke == local.stroke
                && world.points.len() == local.points.len()
                && world.points.iter().zip(&local.points).all(|(a, b)| {
                    *a == if let Some(rotation) = rotation {
                        world_point(position, rotation, *b)
                    } else {
                        let p = position + Vec2::new(b.x, b.y).rotate_radians(hint.angle);
                        RenderPoint::new(p.x, p.y)
                    }
                })
        })
}

/// A hint's local point moved into the world, as the prepared check moves it.
fn world_point(position: Vec2, (sin, cos): (f32, f32), local: RenderPoint) -> RenderPoint {
    let p = position + Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
    RenderPoint::new(p.x, p.y)
}

/// How a hint's polygons compare with its group's world polygons.
enum Match {
    /// The group isn't the hint's, and the plan doesn't place it.
    No,
    /// The plan places the group, but a world value only equals the hint's,
    /// differing in the sign of a zero.
    Equal,
    /// Every world point and style is bit for bit the hint's.
    Exact,
}

/// The prepared `hint_matches`, also telling whether the match is bit for bit.
fn compare(
    hint: &PolygonGeometryHint,
    primitives: &[RenderPrimitive],
    position: Vec2,
    rotation: (f32, f32),
) -> Match {
    let mut exact = true;
    for (world, local) in primitives.iter().zip(hint.geometry.polygons()) {
        let RenderPrimitive::Polygon(world) = world else {
            return Match::No;
        };
        if world.fill != local.fill
            || world.stroke != local.stroke
            || world.points.len() != local.points.len()
        {
            return Match::No;
        }
        exact &= same_style_bits(world, local);
        for (a, b) in world.points.iter().zip(&local.points) {
            let p = world_point(position, rotation, *b);
            if *a != p {
                return Match::No;
            }
            exact &= a.x.to_bits() == p.x.to_bits() && a.y.to_bits() == p.y.to_bits();
        }
    }
    if exact { Match::Exact } else { Match::Equal }
}

/// Whether two polygons whose styles are equal also have the same bits.
fn same_style_bits(a: &RenderPolygon, b: &RenderPolygon) -> bool {
    let same = |a: RenderColor, b: RenderColor| {
        a.r.to_bits() == b.r.to_bits()
            && a.g.to_bits() == b.g.to_bits()
            && a.b.to_bits() == b.b.to_bits()
            && a.a.to_bits() == b.a.to_bits()
    };
    let fill = match (a.fill, b.fill) {
        (Some(a), Some(b)) => same(a.color, b.color),
        _ => true,
    };
    let stroke = match (a.stroke, b.stroke) {
        (Some(a), Some(b)) => same(a.color, b.color) && a.width.to_bits() == b.width.to_bits(),
        _ => true,
    };
    fill && stroke
}

/// A placed group that the plan left without draws. Its draws are its hint's
/// polygons, whose points and styles the plan found to be bit for bit the
/// frame's, projected the way `Projection::point` projects.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unprojected {
    camera: PreparedCamera,
    viewport: Viewport,
    position: Vec2,
    rotation: (f32, f32),
}

impl Unprojected {
    /// The draw the plan would have made for one of the group's polygons.
    #[cfg(test)]
    pub(crate) fn draw(&self, polygon: &RenderPolygon) -> Result<Draw, String> {
        let mut draw = Draw {
            shape: Shape::Polygon(Vec::new()),
            fill: None,
            stroke: None,
        };
        self.draw_into(polygon, &mut draw)?;
        Ok(draw)
    }

    /// Projects one of the group's polygons into `draw`, reusing its point storage.
    pub(crate) fn draw_into(&self, polygon: &RenderPolygon, draw: &mut Draw) -> Result<(), String> {
        let points = match &mut draw.shape {
            Shape::Polygon(points) => {
                points.clear();
                points
            }
            other => {
                *other = Shape::Polygon(Vec::new());
                match other {
                    Shape::Polygon(points) => points,
                    _ => unreachable!(),
                }
            }
        };
        points.reserve(polygon.points.len());
        for &local in &polygon.points {
            let world = world_point(self.position, self.rotation, local);
            points.push(screen(self.viewport, self.camera.normalized(world))?);
        }
        let (fill, stroke) = Self::styles(polygon);
        draw.fill = fill;
        draw.stroke = stroke;
        Ok(())
    }

    /// Precomputes an affine screen-space culler matching this projection's
    /// camera, viewport and pose, for conservative rejection before projecting
    /// individual vertices.
    pub(crate) fn stroke_culler(&self) -> UnprojectedStrokeCuller {
        UnprojectedStrokeCuller {
            pos_x: f64::from(self.position.x),
            pos_y: f64::from(self.position.y),
            sin: f64::from(self.rotation.0),
            cos: f64::from(self.rotation.1),
            center_x: f64::from(self.camera.center.x),
            center_y: f64::from(self.camera.center.y),
            cam_w: f64::from(self.camera.width),
            cam_h: f64::from(self.camera.height),
            cam_sin: f64::from(self.camera.sin),
            cam_cos: f64::from(self.camera.cos),
            rotated: self.camera.rotation != 0.0,
            left: f64::from(self.camera.left),
            top: f64::from(self.camera.top),
            inv_w: f64::from(self.viewport.width) / f64::from(self.camera.width),
            inv_h: f64::from(self.viewport.height) / f64::from(self.camera.height),
            vp_x: f64::from(self.viewport.x),
            vp_y: f64::from(self.viewport.y),
            vp_w: f64::from(self.viewport.width),
            vp_h: f64::from(self.viewport.height),
        }
    }

    /// The styles the plan would have kept for one of the group's polygons:
    /// the definition's own, since `PolygonGeometry::new` admits only colors
    /// in range and styles that show, which the plan keeps as they are.
    pub(crate) fn styles(polygon: &RenderPolygon) -> (Option<RenderColor>, Option<Stroke>) {
        (polygon.fill.map(|f| f.color), polygon.stroke)
    }
}

/// Precomputed affine projection for conservative off-screen stroke rejection
/// from local polygon bounds, without projecting each vertex or allocating.
#[derive(Clone, Copy)]
pub(crate) struct UnprojectedStrokeCuller {
    pos_x: f64,
    pos_y: f64,
    sin: f64,
    cos: f64,
    center_x: f64,
    center_y: f64,
    cam_w: f64,
    cam_h: f64,
    cam_sin: f64,
    cam_cos: f64,
    rotated: bool,
    left: f64,
    top: f64,
    inv_w: f64,
    inv_h: f64,
    vp_x: f64,
    vp_y: f64,
    vp_w: f64,
    vp_h: f64,
}

impl UnprojectedStrokeCuller {
    /// Returns true only when `stroke_culling::Bounds::for_draw` is guaranteed
    /// to return `Some(bounds)` with `bounds.outside(clip) == true`.
    pub(crate) fn stroke_outside(
        &self,
        local_min: [f32; 2],
        local_max: [f32; 2],
        stroke_width: f32,
        clip: super::presentation::Clip,
    ) -> bool {
        if clip.width <= 0
            || clip.height <= 0
            || !(self.inv_w.is_finite() && self.inv_w > 0.0)
            || !(self.inv_h.is_finite() && self.inv_h > 0.0)
        {
            return false;
        }
        let lx0 = f64::from(local_min[0]);
        let lx1 = f64::from(local_max[0]);
        let ly0 = f64::from(local_min[1]);
        let ly1 = f64::from(local_max[1]);

        let (sx0, sx1, sy0, sy1, world_mag) = if !self.rotated {
            let ax0 = lx0 * self.cos;
            let ax1 = lx1 * self.cos;
            let bx0 = -ly0 * self.sin;
            let bx1 = -ly1 * self.sin;
            let wx0 = self.pos_x + ax0.min(ax1) + bx0.min(bx1);
            let wx1 = self.pos_x + ax0.max(ax1) + bx0.max(bx1);

            let ay0 = lx0 * self.sin;
            let ay1 = lx1 * self.sin;
            let by0 = ly0 * self.cos;
            let by1 = ly1 * self.cos;
            let wy0 = self.pos_y + ay0.min(ay1) + by0.min(by1);
            let wy1 = self.pos_y + ay0.max(ay1) + by0.max(by1);

            let sx0 = self.vp_x + (wx0 - self.left) * self.inv_w;
            let sx1 = self.vp_x + (wx1 - self.left) * self.inv_w;
            let sy0 = self.vp_y + (self.top - wy1) * self.inv_h;
            let sy1 = self.vp_y + (self.top - wy0) * self.inv_h;
            let world_mag = self.pos_x.abs()
                + self.pos_y.abs()
                + self.left.abs()
                + self.top.abs()
                + lx0.abs().max(lx1.abs())
                + ly0.abs().max(ly1.abs());
            (sx0, sx1, sy0, sy1, world_mag)
        } else {
            let dx = self.pos_x - self.center_x;
            let dy = self.pos_y - self.center_y;
            let cx_base = dx * self.cam_cos + dy * self.cam_sin;
            let cy_base = -dx * self.cam_sin + dy * self.cam_cos;
            let c_net = self.cos * self.cam_cos + self.sin * self.cam_sin;
            let s_net = self.sin * self.cam_cos - self.cos * self.cam_sin;
            let ax0 = lx0 * c_net;
            let ax1 = lx1 * c_net;
            let bx0 = -ly0 * s_net;
            let bx1 = -ly1 * s_net;
            let cx0 = cx_base + ax0.min(ax1) + bx0.min(bx1);
            let cx1 = cx_base + ax0.max(ax1) + bx0.max(bx1);
            let ay0 = lx0 * s_net;
            let ay1 = lx1 * s_net;
            let by0 = ly0 * c_net;
            let by1 = ly1 * c_net;
            let cy0 = cy_base + ay0.min(ay1) + by0.min(by1);
            let cy1 = cy_base + ay0.max(ay1) + by0.max(by1);
            let sx0 = self.vp_x + (0.5 + cx0 / self.cam_w) * self.vp_w;
            let sx1 = self.vp_x + (0.5 + cx1 / self.cam_w) * self.vp_w;
            let sy0 = self.vp_y + (0.5 - cy1 / self.cam_h) * self.vp_h;
            let sy1 = self.vp_y + (0.5 - cy0 / self.cam_h) * self.vp_h;
            let world_mag = self.pos_x.abs()
                + self.pos_y.abs()
                + self.center_x.abs()
                + self.center_y.abs()
                + lx0.abs().max(lx1.abs())
                + ly0.abs().max(ly1.abs());
            (sx0, sx1, sy0, sy1, world_mag)
        };

        let max_coord = sx0.abs().max(sx1.abs()).max(sy0.abs()).max(sy1.abs());
        if !max_coord.is_finite() || max_coord > 16_000.0 {
            return false;
        }
        if !world_mag.is_finite() || world_mag > 1e20 || self.inv_w > 1e10 || self.inv_h > 1e10 {
            return false;
        }
        let factor = if self.rotated { 32.0 } else { 16.0 };
        let eps = 1.0
            + factor
                * f64::from(f32::EPSILON)
                * (world_mag * self.inv_w.max(self.inv_h) + max_coord);
        if !eps.is_finite() || max_coord + eps > 16_384.0 {
            return false;
        }
        let min_sx = sx0 - eps;
        let max_sx = sx1 + eps;
        let min_sy = sy0 - eps;
        let max_sy = sy1 + eps;
        // Same 4x(L1 diameter + width) + 2 bound as stroke_culling::Bounds::for_draw.
        let pad = 4.0 * ((max_sx - min_sx) + (max_sy - min_sy) + f64::from(stroke_width)) + 2.0;
        max_sx + pad < f64::from(clip.x) - 1.0
            || max_sy + pad < f64::from(clip.y) - 1.0
            || min_sx - pad > (i64::from(clip.x) + i64::from(clip.width)) as f64 + 1.0
            || min_sy - pad > (i64::from(clip.y) + i64::from(clip.height)) as f64 + 1.0
    }
}

/// A layer's hinted group that the plan places, by its primitives.
struct Group {
    first: usize,
    end: usize,
    placement: Placement,
}

pub(crate) fn build_authored(
    frame: &super::authored::Frame,
    viewport: Viewport,
) -> Result<Scene, String> {
    let mut builder = Projection::new(&frame.camera, viewport)?;
    for layer in frame.ordered_layers() {
        for primitive in &layer.primitives {
            match primitive {
                super::authored::Primitive::World(p) => builder.primitive(p)?,
                super::authored::Primitive::Local(p) => builder.local(p)?,
            }
        }
    }
    Ok(builder.finish())
}

struct Projection<'a> {
    camera: &'a Camera2,
    viewport: Viewport,
    scene: Scene,
    mode: PlanMode,
    next_draw: usize,
    prepared: Option<PreparedCamera>,
}

/// Per-pass invariants, not a cached affine approximation. Keep bounds rounding,
/// subtraction, division and viewport mapping in the reference order: reciprocal
/// multiplication or folding the translations can change close-up pixels.
#[derive(Clone, Copy, Debug)]
struct PreparedCamera {
    center: RenderPoint,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    rotation: f32,
    sin: f32,
    cos: f32,
}

impl PreparedCamera {
    fn new(camera: Camera2, viewport: Viewport) -> Self {
        let aspect = viewport.aspect_ratio();
        if camera.rotation == 0.0 {
            let bounds = camera.world_bounds(aspect);
            Self {
                center: camera.center,
                left: bounds.min.x,
                top: bounds.max.y,
                width: bounds.width(),
                height: bounds.height(),
                rotation: 0.0,
                sin: 0.0,
                cos: 1.0,
            }
        } else {
            let (sin, cos) = libm::sincosf(camera.rotation);
            Self {
                center: camera.center,
                left: 0.0,
                top: 0.0,
                width: camera.visible_width(aspect),
                height: camera.height,
                rotation: camera.rotation,
                sin,
                cos,
            }
        }
    }

    fn normalized(&self, point: RenderPoint) -> RenderPoint {
        if self.rotation == 0.0 {
            RenderPoint::new(
                (point.x - self.left) / self.width,
                (self.top - point.y) / self.height,
            )
        } else {
            let dx = point.x - self.center.x;
            let dy = point.y - self.center.y;
            let cx = dx * self.cos + dy * self.sin;
            let cy = -dx * self.sin + dy * self.cos;
            RenderPoint::new(0.5 + cx / self.width, 0.5 - cy / self.height)
        }
    }
}

impl<'a> Projection<'a> {
    fn new(camera: &'a Camera2, viewport: Viewport) -> Result<Self, String> {
        if ![viewport.width, viewport.height, camera.height]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0)
            || !finite(camera.center)
            || !camera.rotation.is_finite()
            || !viewport.x.is_finite()
            || !viewport.y.is_finite()
            || viewport.width > 16384.0
            || viewport.height > 16384.0
        {
            return Err("invalid GPU scene camera or viewport".into());
        }
        Ok(Self {
            camera,
            viewport,
            mode: PlanMode::Reference,
            next_draw: 0,
            prepared: None,
            scene: Scene {
                width: viewport.width.ceil() as u32,
                height: viewport.height.ceil() as u32,
                draws: Vec::new(),
                reuse: Vec::new(),
                retained: Vec::new(),
            },
        })
    }

    fn point(&self, point: RenderPoint) -> Result<RenderPoint, String> {
        let normalized = if let Some(prepared) = &self.prepared {
            prepared.normalized(point)
        } else {
            self.camera
                .world_to_viewport(point, self.viewport.aspect_ratio())
        };
        screen(self.viewport, normalized)
    }

    /// The layer's hinted groups that the plan places, each to leave without
    /// draws, or None to project the layer as the other plans do: when it has
    /// no hints, or when a placed group's points and styles are not bit for
    /// bit its hint's, might not project to finite points or overlap another
    /// group. The same checks as `frame_scene`'s, made before projecting
    /// rather than after: a group that matches its hint makes one draw per
    /// polygon, which leaves its draws contiguous unless the overview filter
    /// drops one.
    fn unprojected_groups(
        &self,
        frame: &RenderFrame,
        layer_index: usize,
        layer: &RenderLayer,
        minimum_size: Option<f32>,
        visible: impl Fn(&RenderPrimitive) -> bool,
    ) -> Option<Vec<Group>> {
        let camera = self.prepared?;
        let mut hints = frame
            .geometry_hints
            .iter()
            .filter(|h| h.layer == layer_index)
            .peekable();
        let mut retained = frame
            .retained_groups
            .iter()
            .filter(|g| g.layer == layer_index)
            .peekable();
        if hints.peek().is_none() && retained.peek().is_none() {
            return None;
        }
        if retained.peek().is_some()
            && minimum_size.is_some()
            && layer.z == crate::render::SPACEWARS_DEBRIS_LAYER
        {
            return None;
        }
        let mut groups = Vec::new();
        for hint in hints {
            let Some(end) = hint.first.checked_add(hint.geometry.len()) else {
                continue;
            };
            let Some(primitives) = layer.primitives.get(hint.first..end) else {
                continue;
            };
            if !primitives.iter().all(&visible) {
                continue;
            }
            let Ok(translation) = self.point(hint.position) else {
                continue;
            };
            let placement = Placement {
                first: 0,
                definition: hint.geometry.clone(),
                scale: self.viewport.height / self.camera.height,
                angle: hint.angle - self.camera.rotation,
                translation,
                unprojected: None,
            };
            if !placement.valid() {
                continue;
            }
            let position = Vec2::new(hint.position.x, hint.position.y);
            let rotation = libm::sincosf(hint.angle);
            match compare(hint, primitives, position, rotation) {
                Match::No => continue,
                Match::Equal => return None,
                Match::Exact => {}
            }
            // Rounding moves a rotated local point less than twice the
            // geometry's extent, and projection is monotonic in each axis, so
            // if these corners project to finite points, so do all the points.
            let reach = (2. * hint.geometry.extent()) as f32;
            if [
                (-reach, -reach),
                (reach, -reach),
                (reach, reach),
                (-reach, reach),
            ]
            .into_iter()
            .any(|(rx, ry)| {
                self.point(RenderPoint::new(position.x + rx, position.y + ry))
                    .is_err()
            }) {
                return None;
            }
            groups.push(Group {
                first: hint.first,
                end,
                placement: Placement {
                    unprojected: Some(Unprojected {
                        camera,
                        viewport: self.viewport,
                        position,
                        rotation,
                    }),
                    ..placement
                },
            });
        }
        // Authoritative unmaterialized groups skip world-point comparison: they
        // were never duplicated into `layer.primitives`, so validate pose and
        // finite projection bounds directly.
        for group in retained {
            if group.first > layer.primitives.len() {
                return None;
            }
            let Ok(translation) = self.point(group.position) else {
                return None;
            };
            let placement = Placement {
                first: 0,
                definition: group.geometry.clone(),
                scale: self.viewport.height / self.camera.height,
                angle: group.angle - self.camera.rotation,
                translation,
                unprojected: None,
            };
            if !placement.valid() {
                return None;
            }
            let position = Vec2::new(group.position.x, group.position.y);
            let rotation = libm::sincosf(group.angle);
            let reach = (2. * group.geometry.extent()) as f32;
            if [
                (-reach, -reach),
                (reach, -reach),
                (reach, reach),
                (-reach, reach),
            ]
            .into_iter()
            .any(|(rx, ry)| {
                self.point(RenderPoint::new(position.x + rx, position.y + ry))
                    .is_err()
            }) {
                return None;
            }
            groups.push(Group {
                first: group.first,
                end: group.first,
                placement: Placement {
                    unprojected: Some(Unprojected {
                        camera,
                        viewport: self.viewport,
                        position,
                        rotation,
                    }),
                    ..placement
                },
            });
        }
        groups.sort_by_key(|g| g.first);
        if groups.windows(2).any(|w| w[1].first < w[0].end) {
            return None;
        }
        Some(groups)
    }

    /// Project a layer as `frame_scene` does, placing its groups without
    /// their draws.
    fn layer_with_groups(
        &mut self,
        layer: &RenderLayer,
        groups: Vec<Group>,
        visible: impl Fn(&RenderPrimitive) -> bool,
    ) -> Result<(), String> {
        let mut groups = groups.into_iter().peekable();
        let mut index = 0;
        loop {
            if let Some(group) = groups.next_if(|g| g.first == index) {
                self.scene.retained.push(Placement {
                    first: self.next_draw,
                    ..group.placement
                });
                index = group.end;
                continue;
            }
            let Some(primitive) = layer.primitives.get(index) else {
                break;
            };
            if visible(primitive) {
                self.primitive(primitive)?;
            }
            index += 1;
        }
        Ok(())
    }

    fn finish(mut self) -> Scene {
        // Reused storage may have belonged to a larger or differently filtered
        // scene. Only the freshly validated prefix is ever handed to a renderer.
        self.scene.draws.truncate(self.next_draw);
        self.scene
    }

    fn primitive(&mut self, primitive: &RenderPrimitive) -> Result<(), String> {
        let (shape, fill, stroke) = match primitive {
            RenderPrimitive::Text(_) => return Ok(()), // Existing Slint text overlay.
            RenderPrimitive::Circle(circle) => {
                if !circle.radius.is_finite() {
                    return Err("non-finite GPU circle radius".into());
                }
                if circle.radius <= 0.0 {
                    return Ok(());
                }
                let radius = circle.radius * self.viewport.height / self.camera.height;
                if !radius.is_finite() {
                    return Err("invalid projected GPU circle radius".into());
                }
                (
                    Shape::Circle {
                        center: self.point(circle.center)?,
                        radius,
                    },
                    circle.fill,
                    circle.stroke,
                )
            }
            RenderPrimitive::Line(line) => (
                Shape::Line {
                    start: self.point(line.start)?,
                    end: self.point(line.end)?,
                },
                None,
                Some(line.stroke),
            ),
            RenderPrimitive::Polygon(polygon) => return self.polygon(polygon),
        };
        self.push(shape, fill, stroke)
    }

    fn polygon(&mut self, polygon: &RenderPolygon) -> Result<(), String> {
        if polygon.points.len() < 2 {
            return Ok(());
        }
        let points = if self.mode != PlanMode::Reference {
            let mut points = if self.mode.reuses_storage() {
                match self.scene.draws.get_mut(self.next_draw) {
                    Some(Draw {
                        shape: Shape::Polygon(points),
                        ..
                    }) => std::mem::take(points),
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };
            points.clear();
            points.reserve(polygon.points.len());
            for &point in &polygon.points {
                points.push(self.point(point)?);
            }
            points
        } else {
            polygon
                .points
                .iter()
                .copied()
                .map(|p| self.point(p))
                .collect::<Result<Vec<_>, _>>()?
        };
        self.push(Shape::Polygon(points), polygon.fill, polygon.stroke)
    }

    fn local(&mut self, polygon: &super::authored::Polygon) -> Result<(), String> {
        if polygon.definition.points().len() < 2 {
            return Ok(());
        }
        let t = polygon.transform;
        if t.scale.x != t.scale.y || t.scale.x <= 0.0 {
            // Nonuniform/reflected/degenerate transforms still have a correct
            // ordinary path. They do not assert compatibility with this cache.
            return self.primitive(&polygon.materialize());
        }
        let origin = t.transform_point(Vec2::ZERO);
        let p = super::reusable::Polygon {
            definition: polygon.definition.clone(),
            scale: self.viewport.height / self.camera.height * t.scale.x,
            angle: t.rotation_radians - self.camera.rotation,
            translation: self.point(RenderPoint::new(origin.x, origin.y))?,
        };
        // Validate before either cached or ordinary submission; never rely on a
        // cache miss to notice malformed input. No transformed copy is retained.
        if !p.valid() {
            return Err("invalid projected local polygon".into());
        }
        self.push(Shape::LocalPolygon(p), polygon.fill, polygon.stroke)
    }

    fn push(
        &mut self,
        shape: Shape,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
    ) -> Result<(), String> {
        let fill = fill
            .map(|f| color(f.color))
            .transpose()?
            .filter(|c| c.a > 0.0);
        let stroke = stroke
            .map(|s| -> Result<Stroke, String> {
                if !s.width.is_finite() {
                    return Err("non-finite GPU stroke width".into());
                }
                Ok(Stroke::new(color(s.color)?, s.width.max(0.0)))
            })
            .transpose()?
            .filter(|s| s.width > 0.0 && s.color.a > 0.0);
        if fill.is_some() || stroke.is_some() {
            let draw = Draw {
                shape,
                fill,
                stroke,
            };
            if self.next_draw < self.scene.draws.len() {
                self.scene.draws[self.next_draw] = draw;
            } else {
                self.scene.draws.push(draw);
            }
            self.next_draw += 1;
        }
        Ok(())
    }
}

/// The viewport's point for a camera's normalized point, if it is finite.
fn screen(viewport: Viewport, normalized: RenderPoint) -> Result<RenderPoint, String> {
    let point = RenderPoint::new(
        viewport.x + normalized.x * viewport.width,
        viewport.y + normalized.y * viewport.height,
    );
    if finite(point) {
        Ok(point)
    } else {
        Err("non-finite GPU scene point".into())
    }
}

fn finite(p: RenderPoint) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn color(c: RenderColor) -> Result<RenderColor, String> {
    if ![c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite()) {
        return Err("non-finite GPU scene color".into());
    }
    Ok(RenderColor::rgba(
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.clamp(0.0, 1.0),
    ))
}

#[cfg(test)]
#[path = "plan/prepared_tests.rs"]
mod prepared_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{Camera2, RenderCircle, RenderLine, RenderPolygon, RenderText};

    #[test]
    fn production_clock_fixtures_prepare_without_changing_inputs() {
        use crate::client_scenarios::{
            self, BenchmarkConfiguration, ClockBenchmarkCase, ClockBenchmarkConfig,
            ScenarioStartMode,
        };
        for viewport in [Viewport::new(1024.0, 768.0), Viewport::new(800.0, 480.0)] {
            for case in ClockBenchmarkCase::ALL {
                let config = BenchmarkConfiguration {
                    clock: ClockBenchmarkConfig {
                        case,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut scenario = client_scenarios::registration("clock")
                    .unwrap()
                    .create(
                        0,
                        &engine_common::Settings::default(),
                        viewport,
                        ScenarioStartMode::Benchmark(config),
                    )
                    .unwrap();
                for tick in 0..=600 {
                    if [0, 120, 360, 600].contains(&tick) {
                        let frames = scenario.render_frames(viewport);
                        let before = frames.clone();
                        let scene = build(&frames, viewport, scenario.frame_layout(), 1.0).unwrap();
                        assert!(!scene.draws.is_empty(), "{case:?} at {tick}");
                        let mut mesh = super::super::mesh::MeshBuilder::default();
                        mesh.rebuild(&scene)
                            .unwrap_or_else(|e| panic!("{case:?} at {tick}: {e}"));
                        assert!(!mesh.buffers.indices.is_empty());
                        assert_eq!(frames, before);
                        assert_eq!(scene.width, viewport.width as u32);
                    }
                    scenario.step(&[], std::time::Duration::from_nanos(16_666_667));
                }
            }
        }
    }

    fn frame() -> RenderFrame {
        RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0))
    }
    fn prepare(frame: RenderFrame) -> Scene {
        build(
            &[frame],
            Viewport::new(200.0, 100.0),
            FrameLayout::EqualHorizontal,
            1.0,
        )
        .unwrap()
    }

    #[test]
    fn projection_sorting_alpha_and_logical_strokes_match_the_contract() {
        let mut f = frame();
        f.push_primitive(
            7,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                10.0,
                RenderColor::rgba(1.0, 0.0, 0.0, 0.5),
            )),
        );
        f.push_primitive(
            -3,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(-100.0, 50.0),
                RenderPoint::new(100.0, -50.0),
                Stroke::new(RenderColor::WHITE, 2.0),
            )),
        );
        let s = prepare(f);
        assert_eq!((s.width, s.height), (200, 100));
        assert_eq!(
            s.draws[0].shape,
            Shape::Line {
                start: RenderPoint::ZERO,
                end: RenderPoint::new(200.0, 100.0)
            }
        );
        assert_eq!(s.draws[0].stroke.unwrap().width, 2.0);
        assert_eq!(
            s.draws[1].shape,
            Shape::Circle {
                center: RenderPoint::new(100.0, 50.0),
                radius: 10.0
            }
        );
        assert_eq!(s.draws[1].fill.unwrap().a, 0.5);
    }

    #[test]
    fn overlapping_translucent_shapes_are_not_merged_and_text_is_left_to_overlay() {
        let mut f = frame();
        for c in [
            RenderColor::rgba(1.0, 0.0, 0.0, 0.5),
            RenderColor::rgba(0.0, 0.0, 1.0, 0.5),
        ] {
            f.push_primitive(
                0,
                RenderPrimitive::Circle(RenderCircle::filled(RenderPoint::ZERO, 10.0, c)),
            );
        }
        f.push_primitive(
            0,
            RenderPrimitive::Text(RenderText::new(RenderPoint::ZERO, "Overlay")),
        );
        let s = prepare(f);
        assert_eq!(s.draws.len(), 2);
        assert_eq!(s.draws[0].fill.unwrap().r, 1.0);
        assert_eq!(s.draws[1].fill.unwrap().b, 1.0);
    }

    #[test]
    fn concave_paths_and_offscreen_points_are_preserved_for_gpu_clipping() {
        let points = vec![
            RenderPoint::new(-150.0, 40.0),
            RenderPoint::new(20.0, 40.0),
            RenderPoint::new(20.0, 20.0),
            RenderPoint::new(0.0, 20.0),
            RenderPoint::new(0.0, -80.0),
            RenderPoint::new(-150.0, -80.0),
        ];
        let mut f = frame();
        f.push_primitive(
            0,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, RenderColor::GREEN)),
        );
        let s = prepare(f);
        let Shape::Polygon(points) = &s.draws[0].shape else {
            panic!("polygon lost");
        };
        assert_eq!(points.len(), 6);
        assert_eq!(points[0], RenderPoint::new(-50.0, 10.0));
        assert_eq!(points[4], RenderPoint::new(100.0, 130.0));
    }

    #[test]
    fn unsupported_layouts_and_invalid_numbers_fail_instead_of_dropping_geometry() {
        let mut f = frame();
        assert!(
            build(
                &[f.clone(), f.clone()],
                Viewport::new(200.0, 100.0),
                FrameLayout::EqualHorizontal,
                1.0
            )
            .is_err()
        );
        assert!(
            build(
                &[f.clone()],
                Viewport::new(200.0, 100.0),
                FrameLayout::EqualHorizontal,
                2.0
            )
            .is_err()
        );
        assert!(
            build(
                &[f.clone()],
                Viewport::new(200.0, 100.0),
                FrameLayout::PlayerViewsWithMinimaps,
                1.0
            )
            .is_err()
        );
        f.camera.height = 0.0;
        assert!(
            build(
                &[f],
                Viewport::new(200.0, 100.0),
                FrameLayout::EqualHorizontal,
                1.0
            )
            .is_err()
        );
        let mut f = frame();
        f.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(f32::NAN, 0.0),
                2.0,
                RenderColor::RED,
            )),
        );
        assert!(
            build(
                &[f],
                Viewport::new(200.0, 100.0),
                FrameLayout::EqualHorizontal,
                1.0
            )
            .is_err()
        );
    }
}
