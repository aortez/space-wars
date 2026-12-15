//! Slint presentation adapter for scenario render frames.
//!
//! This is deliberately an engine-client boundary: scenarios emit
//! `engine_common::RenderFrame`; this module decides how to present that frame
//! in Slint. The first backend batches adjacent vector primitives into Slint
//! `Path` items so the proof path does not allocate one UI item per triangle.

use std::fmt::Write as _;
use std::time::Duration;

use engine_common::{
    Camera2, Fill, PointerAction, PointerPhase, RenderCircle, RenderColor, RenderFrame, RenderLine,
    RenderPoint, RenderPolygon, RenderPrimitive, RenderText, Stroke, TextAnchor,
};
use slint::{Brush, Color, SharedString};

use crate::{PrimitiveKind, ScenePrimitive};

const TRANSPARENT: RenderColor = RenderColor::CLEAR;
const DEFAULT_VIEWPORT_WIDTH: f32 = 1280.0;
const DEFAULT_VIEWPORT_HEIGHT: f32 = 720.0;
const SPACEWARS_MINIMAP_HEIGHT_RATIO: f32 = 0.3;
const SPACEWARS_MINIMAP_HALF_WIDTH_RATIO: f32 = 0.4;
const SPACEWARS_MINIMAP_MARGIN_RATIO: f32 = 0.02;
const SPACEWARS_MINIMAP_MIN_MARGIN: f32 = 4.0;
const SPACEWARS_MINIMAP_MAX_MARGIN: f32 = 16.0;
const SPACEWARS_DEBRIS_LAYER: i32 = 1;
/// Camera-relative dots, separate from the classic world's cached star catalogue.
pub(crate) const PINPOINT_LAYER: i32 = -31;
pub(crate) const SPACEWARS_MINIMAP_OPACITY: f32 = 0.74;
pub(crate) const MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLayout {
    EqualHorizontal,
    SpacewarsLocalPlay,
    /// One or two player cameras, their translucent overviews, and optionally
    /// one full-window overlay frame (3/5 frames with the overlay, 2/4 without).
    PlayerViewsWithMinimaps,
}

impl FrameLayout {
    pub(crate) fn player_count(self, frames: usize) -> Option<usize> {
        if self != Self::PlayerViewsWithMinimaps {
            return None;
        }
        match frames {
            2 | 3 => Some(1),
            4 | 5 => Some(2),
            _ => None,
        }
    }

    pub(crate) fn is_minimap(self, frames: usize, index: usize) -> bool {
        match self {
            Self::SpacewarsLocalPlay => frames >= 4 && (2..4).contains(&index),
            Self::PlayerViewsWithMinimaps => self
                .player_count(frames)
                .is_some_and(|players| (players..players * 2).contains(&index)),
            Self::EqualHorizontal => false,
        }
    }
}

/// Logical-pixel layout shared by the raster/vector maps and the surface HUD.
/// Vitals sit beside the map, never above it; P2 mirrors the outside corner.
pub(crate) struct PlayerHudLayout {
    pub radar: Viewport,
    pub vitals: Viewport,
    pub prompt: Viewport,
}

pub(crate) fn player_hud_layout(pane: Viewport, player: usize) -> PlayerHudLayout {
    let margin = (pane.width * 0.025).clamp(8.0, 14.0);
    let gap = 12.0;
    let size = (pane.height * 0.2)
        .clamp(96.0, 136.0)
        .min(pane.width * 0.32);
    let vitals_width = (pane.width - size - gap - margin * 2.0).clamp(0.0, 164.0);
    let right = player == 1;
    let radar_x = if right {
        pane.x + pane.width - margin - size
    } else {
        pane.x + margin
    };
    let radar_y = pane.y + pane.height - margin - size;
    PlayerHudLayout {
        radar: Viewport::with_origin(radar_x, radar_y, size, size),
        vitals: Viewport::with_origin(
            if right {
                radar_x - gap - vitals_width
            } else {
                radar_x + size + gap
            },
            (radar_y + (size - 96.0) * 0.5).min(pane.y + pane.height - margin - 96.0),
            vitals_width,
            96.0,
        ),
        prompt: Viewport::with_origin(
            pane.x + (pane.width - 244.0_f32.min(pane.width - margin * 2.0)) * 0.5,
            pane.y + 46.0,
            244.0_f32.min(pane.width - margin * 2.0),
            64.0,
        ),
    }
}

pub struct VectorPresentation {
    pub main_primitives: Vec<ScenePrimitive>,
    pub minimaps: Vec<VectorMinimap>,
}

impl VectorPresentation {
    pub fn scene_item_count(&self) -> usize {
        self.main_primitives.len()
            + self
                .minimaps
                .iter()
                .map(|minimap| minimap.primitives.len())
                .sum::<usize>()
    }
}

pub struct VectorMinimap {
    pub viewport: Viewport,
    pub primitives: Vec<ScenePrimitive>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameProjection {
    pub viewport: Viewport,
    pub camera: Camera2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub const fn new(width: f32, height: f32) -> Self {
        Self::with_origin(0.0, 0.0, width, height)
    }

    pub const fn with_origin(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_window(window: &slint::Window) -> Self {
        let physical_size = window.size();
        let scale_factor = window.scale_factor();
        let width = physical_size.width as f32 / scale_factor;
        let height = physical_size.height as f32 / scale_factor;
        Self::new(width, height).with_default_if_empty()
    }

    pub fn aspect_ratio(self) -> f32 {
        self.width / self.height
    }

    pub fn contains(self, point: RenderPoint) -> bool {
        point.x >= self.x
            && point.x <= self.x + self.width
            && point.y >= self.y
            && point.y <= self.y + self.height
    }

    pub fn split_horizontally(self, count: usize) -> Vec<Self> {
        let count = count.max(1);
        let width = self.width / count as f32;
        (0..count)
            .map(|index| {
                Self::with_origin(self.x + width * index as f32, self.y, width, self.height)
            })
            .collect()
    }

    pub(crate) fn with_default_if_empty(self) -> Self {
        if self.width <= 0.0 || self.height <= 0.0 {
            Self::with_origin(
                self.x,
                self.y,
                DEFAULT_VIEWPORT_WIDTH,
                DEFAULT_VIEWPORT_HEIGHT,
            )
        } else {
            self
        }
    }
}

/// Convert scenario frames into ordered Slint scene primitives.
#[cfg(test)]
pub fn scene_primitives_from_frames(
    frames: &[RenderFrame],
    viewport: Viewport,
) -> Vec<ScenePrimitive> {
    scene_presentation_from_frames_with_layout(frames, viewport, FrameLayout::EqualHorizontal)
        .main_primitives
}

/// Convert scenario frames into Slint scene primitives and grouped minimaps.
pub fn scene_presentation_from_frames_with_layout(
    frames: &[RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
) -> VectorPresentation {
    let viewport = viewport.with_default_if_empty();
    let mut presentation = VectorPresentation {
        main_primitives: Vec::new(),
        minimaps: Vec::new(),
    };
    for (index, (frame, frame_viewport)) in frames
        .iter()
        .zip(frame_viewports(viewport, frames.len(), layout))
        .enumerate()
    {
        let is_minimap = layout.is_minimap(frames.len(), index);
        if is_minimap {
            let minimum_object_diameter = (layout == FrameLayout::SpacewarsLocalPlay
                && (2..4).contains(&index))
            .then_some(MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER);
            let local_viewport = Viewport::new(frame_viewport.width, frame_viewport.height);
            presentation.minimaps.push(VectorMinimap {
                viewport: frame_viewport,
                primitives: scene_primitives_from_frame_with_minimum_size(
                    frame,
                    local_viewport,
                    minimum_object_diameter,
                ),
            });
        } else {
            presentation
                .main_primitives
                .extend(scene_primitives_from_frame(frame, frame_viewport));
        }
    }

    presentation
}

pub(crate) fn frame_viewports(
    viewport: Viewport,
    count: usize,
    layout: FrameLayout,
) -> Vec<Viewport> {
    match layout {
        FrameLayout::EqualHorizontal => viewport.split_horizontally(count),
        FrameLayout::PlayerViewsWithMinimaps => {
            let Some(players) = layout.player_count(count) else {
                return viewport.split_horizontally(count);
            };
            let panes = viewport.split_horizontally(players);
            let mut result = panes.clone();
            for (player, pane) in panes.into_iter().enumerate() {
                result.push(player_hud_layout(pane, player).radar);
            }
            if count > players * 2 {
                result.push(viewport);
            }
            result
        }
        FrameLayout::SpacewarsLocalPlay => {
            if count < 4 {
                return viewport.split_horizontally(count);
            }

            let player_width = viewport.width * 0.5;
            let minimap_size = (viewport.height * SPACEWARS_MINIMAP_HEIGHT_RATIO)
                .min(player_width * SPACEWARS_MINIMAP_HALF_WIDTH_RATIO);
            let minimap_margin = (viewport.height * SPACEWARS_MINIMAP_MARGIN_RATIO)
                .clamp(SPACEWARS_MINIMAP_MIN_MARGIN, SPACEWARS_MINIMAP_MAX_MARGIN)
                .min(((player_width - minimap_size) * 0.5).max(0.0));
            let minimap_y = viewport.y + viewport.height - minimap_size - minimap_margin;

            let mut viewports = vec![
                Viewport::with_origin(viewport.x, viewport.y, player_width, viewport.height),
                Viewport::with_origin(
                    viewport.x + player_width,
                    viewport.y,
                    player_width,
                    viewport.height,
                ),
                Viewport::with_origin(
                    viewport.x + minimap_margin,
                    minimap_y,
                    minimap_size,
                    minimap_size,
                ),
                Viewport::with_origin(
                    viewport.x + viewport.width - minimap_size - minimap_margin,
                    minimap_y,
                    minimap_size,
                    minimap_size,
                ),
            ];

            if count > viewports.len() {
                viewports.extend(
                    viewport
                        .split_horizontally(count - viewports.len())
                        .into_iter()
                        .map(|extra| {
                            Viewport::with_origin(
                                extra.x,
                                extra.y + viewport.height,
                                extra.width,
                                extra.height,
                            )
                        }),
                );
            }

            viewports
        }
    }
}

/// Text is a Slint overlay above raster geometry in ordinary scenario views.
/// Spacewars has a native HUD and deliberately omits raster world labels; do
/// not flatten its translucent/clipped minimap groups into this overlay.
pub(crate) fn raster_text_overlay(
    frames: &[RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
) -> Vec<ScenePrimitive> {
    if layout == FrameLayout::SpacewarsLocalPlay {
        return Vec::new();
    }
    let mut output = Vec::new();
    for (index, (frame, pane)) in frames
        .iter()
        .zip(frame_viewports(viewport, frames.len(), layout))
        .enumerate()
    {
        if layout == FrameLayout::PlayerViewsWithMinimaps && layout.is_minimap(frames.len(), index)
        {
            continue;
        }
        for layer in frame.ordered_layers() {
            for primitive in &layer.primitives {
                if let RenderPrimitive::Text(text) = primitive {
                    output.push(text_primitive(text, frame.camera, pane));
                }
            }
        }
    }
    output
}

pub(crate) fn frame_projections(
    frames: &[RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
) -> Vec<FrameProjection> {
    frames
        .iter()
        .zip(frame_viewports(viewport, frames.len(), layout))
        // HUD and radar are presentation only; pointer input targets a camera.
        .take(layout.player_count(frames.len()).unwrap_or(frames.len()))
        .map(|(frame, viewport)| FrameProjection {
            viewport,
            camera: frame.camera,
        })
        .collect()
}

pub(crate) fn unproject_pointer(
    projections: &[FrameProjection],
    screen_position: RenderPoint,
    phase: PointerPhase,
) -> Option<PointerAction> {
    let projection = projections
        .iter()
        .rev()
        .find(|projection| projection.viewport.contains(screen_position))?;
    let viewport = projection.viewport;
    if viewport.width <= 0.0 || viewport.height <= 0.0 {
        return None;
    }
    let normalized = RenderPoint::new(
        (screen_position.x - viewport.x) / viewport.width,
        (screen_position.y - viewport.y) / viewport.height,
    );
    Some(PointerAction {
        position: projection
            .camera
            .viewport_to_world(normalized, viewport.aspect_ratio()),
        phase,
    })
}

/// Convert a scenario frame into ordered Slint scene primitives.
pub fn scene_primitives_from_frame(frame: &RenderFrame, viewport: Viewport) -> Vec<ScenePrimitive> {
    scene_primitives_from_frame_with_minimum_size(frame, viewport, None)
}

fn scene_primitives_from_frame_with_minimum_size(
    frame: &RenderFrame,
    viewport: Viewport,
    minimum_object_diameter: Option<f32>,
) -> Vec<ScenePrimitive> {
    let viewport = viewport.with_default_if_empty();
    let mut output = Vec::new();
    let mut batch = PathBatch::default();

    for layer in frame.ordered_layers() {
        for primitive in &layer.primitives {
            if minimum_object_diameter.is_some_and(|minimum| {
                !spacewars_overview_primitive_visible(
                    frame.camera,
                    viewport,
                    layer.z,
                    primitive,
                    minimum,
                )
            }) {
                continue;
            }

            match primitive {
                RenderPrimitive::Circle(circle) => {
                    if let Some(fragment) = circle_fragment(circle, frame.camera, viewport) {
                        batch.push(fragment, viewport, &mut output);
                    }
                }
                RenderPrimitive::Line(line) => {
                    if let Some(fragment) = line_fragment(line, frame.camera, viewport) {
                        batch.push(fragment, viewport, &mut output);
                    }
                }
                RenderPrimitive::Polygon(polygon) => {
                    if let Some(fragment) = polygon_fragment(polygon, frame.camera, viewport) {
                        batch.push(fragment, viewport, &mut output);
                    }
                }
                RenderPrimitive::Text(text) => {
                    batch.flush(viewport, &mut output);
                    output.push(text_primitive(text, frame.camera, viewport));
                }
            }
        }
        batch.flush(viewport, &mut output);
    }

    output
}

pub(crate) fn spacewars_overview_primitive_visible(
    camera: Camera2,
    viewport: Viewport,
    layer: i32,
    primitive: &RenderPrimitive,
    minimum_object_diameter: f32,
) -> bool {
    if layer != SPACEWARS_DEBRIS_LAYER || minimum_object_diameter <= 0.0 {
        return true;
    }

    projected_primitive_extent(camera, viewport, primitive) >= minimum_object_diameter
}

fn projected_primitive_extent(
    camera: Camera2,
    viewport: Viewport,
    primitive: &RenderPrimitive,
) -> f32 {
    if camera.height <= 0.0 {
        return 0.0;
    }
    let scale = viewport.with_default_if_empty().height / camera.height;
    let world_extent = match primitive {
        RenderPrimitive::Circle(circle) => circle.radius.max(0.0) * 2.0,
        RenderPrimitive::Line(line) => {
            let dx = line.end.x - line.start.x;
            let dy = line.end.y - line.start.y;
            (dx * dx + dy * dy).sqrt()
        }
        RenderPrimitive::Polygon(polygon) => {
            let Some(first) = polygon.points.first() else {
                return 0.0;
            };
            let (mut min_x, mut max_x) = (first.x, first.x);
            let (mut min_y, mut max_y) = (first.y, first.y);
            for point in &polygon.points[1..] {
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
                min_y = min_y.min(point.y);
                max_y = max_y.max(point.y);
            }
            (max_x - min_x).max(max_y - min_y)
        }
        RenderPrimitive::Text(_) => f32::INFINITY,
    };
    world_extent * scale
}

pub fn debug_frame(elapsed: Duration, stress_triangles: usize) -> RenderFrame {
    let seconds = elapsed.as_secs_f32();
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 720.0));

    add_stress_triangles(&mut frame, stress_triangles, seconds);

    let orbit = RenderPoint::new(seconds.cos() * 220.0, seconds.sin() * 140.0);
    frame.push_primitive(
        -5,
        RenderPrimitive::Line(RenderLine::new(
            RenderPoint::new(-300.0, -220.0),
            orbit,
            Stroke::new(RenderColor::rgba(0.35, 0.85, 1.0, 0.85), 2.0),
        )),
    );
    frame.push_primitive(
        -4,
        RenderPrimitive::Circle(RenderCircle {
            center: RenderPoint::ZERO,
            radius: 115.0,
            fill: Some(Fill::new(RenderColor::rgba(0.1, 0.7, 0.42, 0.22))),
            stroke: Some(Stroke::new(RenderColor::rgba(0.7, 1.0, 0.82, 0.85), 2.0)),
        }),
    );
    frame.push_primitive(
        -3,
        RenderPrimitive::Circle(RenderCircle::filled(
            orbit,
            24.0 + seconds.sin() * 6.0,
            RenderColor::rgba(1.0, 0.92, 0.22, 0.85),
        )),
    );
    frame.push_primitive(
        0,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            rotated_triangle(RenderPoint::new(0.0, -35.0), 70.0, seconds * 1.7),
            RenderColor::rgba(1.0, 0.28, 0.23, 0.92),
        )),
    );

    let mut text = RenderText::new(
        RenderPoint::new(-620.0, 330.0),
        format!("M8b debug renderer | stress triangles: {stress_triangles}"),
    );
    text.color = RenderColor::rgba(0.9, 0.96, 1.0, 0.92);
    text.size = 18.0;
    frame.push_primitive(10, RenderPrimitive::Text(text));

    frame
}

fn add_stress_triangles(frame: &mut RenderFrame, count: usize, seconds: f32) {
    if count == 0 {
        return;
    }

    let columns = (count as f32).sqrt().ceil() as usize;
    let spacing = 18.0;
    let origin_x = -(columns as f32) * spacing * 0.5;
    let origin_y = -300.0;
    let color = RenderColor::rgba(0.45, 0.55, 0.95, 0.38);

    for i in 0..count {
        let col = i % columns;
        let row = i / columns;
        let wobble = ((i as f32 * 0.17) + seconds * 2.2).sin() * 2.5;
        let center = RenderPoint::new(
            origin_x + col as f32 * spacing,
            origin_y + row as f32 * spacing + wobble,
        );
        frame.push_primitive(
            -20,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                rotated_triangle(center, 6.0, seconds + i as f32 * 0.01),
                color,
            )),
        );
    }
}

fn rotated_triangle(center: RenderPoint, radius: f32, angle: f32) -> Vec<RenderPoint> {
    (0..3)
        .map(|i| {
            let theta = angle + i as f32 * std::f32::consts::TAU / 3.0;
            RenderPoint::new(
                center.x + theta.cos() * radius,
                center.y + theta.sin() * radius,
            )
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
struct PathBatch {
    style: Option<PathStyle>,
    commands: String,
}

impl PathBatch {
    fn push(
        &mut self,
        fragment: PathFragment,
        viewport: Viewport,
        output: &mut Vec<ScenePrimitive>,
    ) {
        if self.style != Some(fragment.style) {
            self.flush(viewport, output);
            self.style = Some(fragment.style);
        }

        if !self.commands.is_empty() {
            self.commands.push(' ');
        }
        self.commands.push_str(&fragment.commands);
    }

    fn flush(&mut self, viewport: Viewport, output: &mut Vec<ScenePrimitive>) {
        let Some(style) = self.style.take() else {
            return;
        };
        if self.commands.is_empty() {
            return;
        }

        output.push(path_primitive(
            std::mem::take(&mut self.commands),
            style,
            viewport,
        ));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PathStyle {
    fill: RenderColor,
    stroke: RenderColor,
    stroke_width: f32,
}

impl PathStyle {
    fn new(fill: Option<Fill>, stroke: Option<Stroke>) -> Self {
        let stroke_width = stroke.map(|stroke| stroke.width).unwrap_or(0.0).max(0.0);
        Self {
            fill: fill.map(|fill| fill.color).unwrap_or(TRANSPARENT),
            stroke: stroke.map(|stroke| stroke.color).unwrap_or(TRANSPARENT),
            stroke_width,
        }
    }
}

struct PathFragment {
    style: PathStyle,
    commands: String,
}

fn circle_fragment(
    circle: &RenderCircle,
    camera: Camera2,
    viewport: Viewport,
) -> Option<PathFragment> {
    if circle.radius <= 0.0 {
        return None;
    }

    let center = project_point(camera, viewport, circle.center);
    let radius = circle.radius * viewport.height / camera.height;
    let mut commands = String::new();
    write!(
        commands,
        "M {} {} A {} {} 0 1 0 {} {} A {} {} 0 1 0 {} {} Z",
        fmt(center.x + radius),
        fmt(center.y),
        fmt(radius),
        fmt(radius),
        fmt(center.x - radius),
        fmt(center.y),
        fmt(radius),
        fmt(radius),
        fmt(center.x + radius),
        fmt(center.y)
    )
    .expect("writing to String cannot fail");

    Some(PathFragment {
        style: PathStyle::new(circle.fill, circle.stroke),
        commands,
    })
}

fn line_fragment(line: &RenderLine, camera: Camera2, viewport: Viewport) -> Option<PathFragment> {
    if line.stroke.width <= 0.0 {
        return None;
    }

    let start = project_point(camera, viewport, line.start);
    let end = project_point(camera, viewport, line.end);
    Some(PathFragment {
        style: PathStyle::new(None, Some(line.stroke)),
        commands: format!(
            "M {} {} L {} {}",
            fmt(start.x),
            fmt(start.y),
            fmt(end.x),
            fmt(end.y)
        ),
    })
}

fn polygon_fragment(
    polygon: &RenderPolygon,
    camera: Camera2,
    viewport: Viewport,
) -> Option<PathFragment> {
    let (first, rest) = polygon.points.split_first()?;
    let first = project_point(camera, viewport, *first);
    let mut commands = format!("M {} {}", fmt(first.x), fmt(first.y));
    for point in rest {
        let projected = project_point(camera, viewport, *point);
        write!(commands, " L {} {}", fmt(projected.x), fmt(projected.y))
            .expect("writing to String cannot fail");
    }
    commands.push_str(" Z");

    Some(PathFragment {
        style: PathStyle::new(polygon.fill, polygon.stroke),
        commands,
    })
}

fn text_primitive(text: &RenderText, camera: Camera2, viewport: Viewport) -> ScenePrimitive {
    let projected = project_point(camera, viewport, text.position);
    let (x, y) = match text.anchor {
        TextAnchor::TopLeft => (projected.x, projected.y),
        TextAnchor::Center => (
            projected.x - text.text.len() as f32 * text.size * 0.25,
            projected.y - text.size * 0.5,
        ),
    };

    ScenePrimitive {
        kind: PrimitiveKind::Text,
        x: viewport.x,
        y: viewport.y,
        width: viewport.width,
        height: viewport.height,
        viewbox_width: viewport.width,
        viewbox_height: viewport.height,
        commands: SharedString::default(),
        fill: transparent_brush(),
        stroke: transparent_brush(),
        stroke_width: 0.0,
        text: text.text.as_str().into(),
        color: brush(text.color),
        font_size: text.size,
        text_x: x,
        text_y: y,
    }
}

fn path_primitive(commands: String, style: PathStyle, viewport: Viewport) -> ScenePrimitive {
    ScenePrimitive {
        kind: PrimitiveKind::Path,
        x: viewport.x,
        y: viewport.y,
        width: viewport.width,
        height: viewport.height,
        viewbox_width: viewport.width,
        viewbox_height: viewport.height,
        commands: commands.into(),
        fill: brush(style.fill),
        stroke: brush(style.stroke),
        stroke_width: style.stroke_width,
        text: SharedString::default(),
        color: transparent_brush(),
        font_size: 0.0,
        text_x: 0.0,
        text_y: 0.0,
    }
}

fn project_point(camera: Camera2, viewport: Viewport, point: RenderPoint) -> RenderPoint {
    let normalized = camera.world_to_viewport(point, viewport.aspect_ratio());
    RenderPoint::new(
        normalized.x * viewport.width,
        normalized.y * viewport.height,
    )
}

fn brush(color: RenderColor) -> Brush {
    Brush::SolidColor(Color::from_argb_f32(
        color.a.clamp(0.0, 1.0),
        color.r.clamp(0.0, 1.0),
        color.g.clamp(0.0, 1.0),
        color.b.clamp(0.0, 1.0),
    ))
}

fn transparent_brush() -> Brush {
    brush(TRANSPARENT)
}

fn fmt(value: f32) -> String {
    format!("{value:.3}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{Fill, RenderLayer};

    const EPS: f32 = 1.0e-4;

    #[test]
    fn raster_text_overlay_keeps_only_text_at_logical_pane_coordinates() {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 20.0));
        frame.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                1.0,
                RenderColor::WHITE,
            )),
        );
        let mut label = RenderText::new(RenderPoint::ZERO, "grounded");
        label.size = 16.0;
        frame.push_primitive(1, RenderPrimitive::Text(label));
        let frames = [frame.clone(), frame];
        let viewport = Viewport::new(1280.0, 720.0);
        let overlay = raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
        assert_eq!(overlay.len(), 2);
        for item in &overlay {
            assert_eq!(item.kind, PrimitiveKind::Text);
            assert_eq!(item.text.as_str(), "grounded");
            assert_eq!(item.font_size, 16.0);
            assert_eq!(item.width, 640.0);
        }
        assert_eq!(overlay[0].x, 0.0);
        assert_eq!(overlay[1].x, 640.0);
        assert_eq!(overlay[0].text_x, overlay[1].text_x);
        assert!(raster_text_overlay(&frames, viewport, FrameLayout::SpacewarsLocalPlay).is_empty());
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= EPS,
            "actual {actual} expected {expected}"
        );
    }

    fn triangle_at(x: f32, color: RenderColor) -> RenderPrimitive {
        RenderPrimitive::Polygon(RenderPolygon {
            points: vec![
                RenderPoint::new(x, 10.0),
                RenderPoint::new(x - 5.0, -10.0),
                RenderPoint::new(x + 5.0, -10.0),
            ],
            fill: Some(Fill::new(color)),
            stroke: None,
        })
    }

    #[test]
    fn projection_maps_world_y_up_to_slint_y_down() {
        let camera = Camera2::new(RenderPoint::ZERO, 100.0);
        let viewport = Viewport::new(200.0, 100.0);

        let center = project_point(camera, viewport, RenderPoint::ZERO);
        assert_close(center.x, 100.0);
        assert_close(center.y, 50.0);

        let top_left = project_point(camera, viewport, RenderPoint::new(-100.0, 50.0));
        assert_close(top_left.x, 0.0);
        assert_close(top_left.y, 0.0);

        let bottom_right = project_point(camera, viewport, RenderPoint::new(100.0, -50.0));
        assert_close(bottom_right.x, 200.0);
        assert_close(bottom_right.y, 100.0);
    }

    #[test]
    fn pointer_unprojection_uses_the_matching_frame_camera() {
        let projection = FrameProjection {
            viewport: Viewport::with_origin(50.0, 25.0, 200.0, 100.0),
            camera: Camera2::new(RenderPoint::new(10.0, 20.0), 100.0),
        };

        let center = unproject_pointer(
            &[projection],
            RenderPoint::new(150.0, 75.0),
            PointerPhase::Drag,
        )
        .unwrap();
        assert_close(center.position.x, 10.0);
        assert_close(center.position.y, 20.0);
        assert_eq!(center.phase, PointerPhase::Drag);

        let top_left = unproject_pointer(
            &[projection],
            RenderPoint::new(50.0, 25.0),
            PointerPhase::Press,
        )
        .unwrap();
        assert_close(top_left.position.x, -90.0);
        assert_close(top_left.position.y, 70.0);
        assert!(
            unproject_pointer(
                &[projection],
                RenderPoint::new(49.0, 25.0),
                PointerPhase::Release,
            )
            .is_none()
        );
    }

    #[test]
    fn pointer_unprojection_prefers_the_topmost_overlapping_frame() {
        let viewport = Viewport::new(100.0, 100.0);
        let projections = [
            FrameProjection {
                viewport,
                camera: Camera2::new(RenderPoint::ZERO, 100.0),
            },
            FrameProjection {
                viewport,
                camera: Camera2::new(RenderPoint::new(200.0, 300.0), 20.0),
            },
        ];

        let pointer = unproject_pointer(
            &projections,
            RenderPoint::new(50.0, 50.0),
            PointerPhase::Press,
        )
        .unwrap();
        assert_eq!(pointer.position, RenderPoint::new(200.0, 300.0));
    }

    #[test]
    fn multiple_frames_are_laid_out_as_equal_horizontal_viewports() {
        let mut left = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        left.push_primitive(0, triangle_at(0.0, RenderColor::RED));
        let mut right = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        right.push_primitive(0, triangle_at(0.0, RenderColor::GREEN));

        let primitives = scene_primitives_from_frames(&[left, right], Viewport::new(200.0, 100.0));

        assert_eq!(primitives.len(), 2);
        assert_close(primitives[0].x, 0.0);
        assert_close(primitives[0].y, 0.0);
        assert_close(primitives[0].width, 100.0);
        assert_close(primitives[0].height, 100.0);
        assert_close(primitives[1].x, 100.0);
        assert_close(primitives[1].y, 0.0);
        assert_close(primitives[1].width, 100.0);
        assert_close(primitives[1].height, 100.0);
    }

    #[test]
    fn single_player_overview_keeps_the_main_camera_full_size_and_groups_only_the_map() {
        let frames = [
            frame_with_triangle(RenderColor::RED),
            frame_with_triangle(RenderColor::BLUE),
        ];
        for viewport in [
            Viewport::new(1280.0, 720.0),
            Viewport::with_origin(12.0, 20.0, 720.0, 1280.0),
        ] {
            let layout = FrameLayout::PlayerViewsWithMinimaps;
            let panes = frame_viewports(viewport, 2, layout);
            assert_eq!(panes[0], viewport);
            let presentation =
                scene_presentation_from_frames_with_layout(&frames, viewport, layout);
            assert_eq!(presentation.main_primitives.len(), 1);
            assert_eq!(presentation.minimaps.len(), 1);
            let minimap = &presentation.minimaps[0];
            assert_eq!(minimap.viewport, panes[1]);
            assert_eq!(minimap.viewport.width, minimap.viewport.height);
            assert!(minimap.viewport.x >= viewport.x);
            assert!(minimap.viewport.x + minimap.viewport.width <= viewport.x + viewport.width);
            assert!(minimap.viewport.y > viewport.y + viewport.height * 0.75);
            assert!(minimap.viewport.y + minimap.viewport.height < viewport.y + viewport.height);
            assert_eq!(minimap.primitives[0].x, 0.0);
            assert_eq!(minimap.primitives[0].y, 0.0);
            assert_eq!(minimap.primitives[0].width, panes[1].width);
        }
    }

    #[test]
    fn spacewars_local_play_layout_uses_full_height_views_and_floating_minimaps() {
        let frames = [
            frame_with_triangle(RenderColor::RED),
            frame_with_triangle(RenderColor::GREEN),
            frame_with_triangle(RenderColor::BLUE),
            frame_with_triangle(RenderColor::YELLOW),
        ];

        let presentation = scene_presentation_from_frames_with_layout(
            &frames,
            Viewport::new(1000.0, 700.0),
            FrameLayout::SpacewarsLocalPlay,
        );

        assert_eq!(presentation.main_primitives.len(), 2);
        assert_eq!(presentation.minimaps.len(), 2);
        assert_close(presentation.main_primitives[0].x, 0.0);
        assert_close(presentation.main_primitives[0].y, 0.0);
        assert_close(presentation.main_primitives[0].width, 500.0);
        assert_close(presentation.main_primitives[0].height, 700.0);
        assert_close(presentation.main_primitives[1].x, 500.0);
        assert_close(presentation.main_primitives[1].y, 0.0);
        assert_close(presentation.main_primitives[1].width, 500.0);
        assert_close(presentation.main_primitives[1].height, 700.0);

        let left = &presentation.minimaps[0];
        assert_close(left.viewport.x, 14.0);
        assert_close(left.viewport.y, 486.0);
        assert_close(left.viewport.width, 200.0);
        assert_close(left.viewport.height, 200.0);
        assert_close(left.primitives[0].x, 0.0);
        assert_close(left.primitives[0].y, 0.0);
        assert_close(left.primitives[0].width, 200.0);
        assert_close(left.primitives[0].height, 200.0);

        let right = &presentation.minimaps[1];
        assert_close(right.viewport.x, 786.0);
        assert_close(right.viewport.y, 486.0);
        assert_close(right.viewport.width, 200.0);
        assert_close(right.viewport.height, 200.0);
        assert_close(right.primitives[0].x, 0.0);
        assert_close(right.primitives[0].y, 0.0);
        assert_close(right.primitives[0].width, 200.0);
        assert_close(right.primitives[0].height, 200.0);
    }

    #[test]
    fn spacewars_overview_culls_only_subpixel_debris() {
        let camera = Camera2::new(RenderPoint::ZERO, 100.0);
        let viewport = Viewport::new(100.0, 100.0);
        let tiny_debris = RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            0.9,
            RenderColor::WHITE,
        ));
        let visible_debris = RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            1.0,
            RenderColor::WHITE,
        ));

        assert!(!spacewars_overview_primitive_visible(
            camera,
            viewport,
            SPACEWARS_DEBRIS_LAYER,
            &tiny_debris,
            MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER,
        ));
        assert!(spacewars_overview_primitive_visible(
            camera,
            viewport,
            SPACEWARS_DEBRIS_LAYER,
            &visible_debris,
            MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER,
        ));
        assert!(spacewars_overview_primitive_visible(
            camera,
            viewport,
            0,
            &tiny_debris,
            MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER,
        ));
    }

    #[test]
    fn spacewars_layout_applies_debris_cutoff_only_to_overviews() {
        let mut player = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        player.push_primitive(
            SPACEWARS_DEBRIS_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                0.1,
                RenderColor::RED,
            )),
        );
        let mut tiny_overview = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        tiny_overview.push_primitive(
            SPACEWARS_DEBRIS_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                0.1,
                RenderColor::GREEN,
            )),
        );
        let mut visible_overview = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        visible_overview.push_primitive(
            SPACEWARS_DEBRIS_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                1.0,
                RenderColor::BLUE,
            )),
        );
        let frames = [
            player,
            RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0)),
            tiny_overview,
            visible_overview,
        ];

        let presentation = scene_presentation_from_frames_with_layout(
            &frames,
            Viewport::new(1000.0, 700.0),
            FrameLayout::SpacewarsLocalPlay,
        );

        assert_eq!(presentation.main_primitives.len(), 1);
        assert_eq!(
            presentation.main_primitives[0].fill,
            brush(RenderColor::RED)
        );
        assert!(presentation.minimaps[0].primitives.is_empty());
        assert_eq!(presentation.minimaps[1].primitives.len(), 1);
        assert_eq!(
            presentation.minimaps[1].primitives[0].fill,
            brush(RenderColor::BLUE)
        );
    }

    fn frame_with_triangle(color: RenderColor) -> RenderFrame {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        frame.push_primitive(0, triangle_at(0.0, color));
        frame
    }

    #[test]
    fn adjacent_same_style_polygons_are_batched() {
        let mut frame = RenderFrame::default();
        frame.push_primitive(0, triangle_at(-20.0, RenderColor::RED));
        frame.push_primitive(0, triangle_at(20.0, RenderColor::RED));

        let primitives = scene_primitives_from_frame(&frame, Viewport::new(1280.0, 720.0));

        assert_eq!(primitives.len(), 1);
        assert_eq!(primitives[0].kind, PrimitiveKind::Path);
        assert_eq!(primitives[0].commands.matches('M').count(), 2);
    }

    #[test]
    fn style_change_splits_path_batches() {
        let mut frame = RenderFrame::default();
        frame.push_primitive(0, triangle_at(-20.0, RenderColor::RED));
        frame.push_primitive(0, triangle_at(20.0, RenderColor::GREEN));

        let primitives = scene_primitives_from_frame(&frame, Viewport::new(1280.0, 720.0));

        assert_eq!(primitives.len(), 2);
        assert!(
            primitives
                .iter()
                .all(|primitive| primitive.kind == PrimitiveKind::Path)
        );
    }

    #[test]
    fn text_flushes_pending_path_batch_to_preserve_order() {
        let mut frame = RenderFrame::default();
        frame.push_primitive(0, triangle_at(-20.0, RenderColor::RED));
        frame.push_primitive(
            0,
            RenderPrimitive::Text(RenderText::new(RenderPoint::ZERO, "middle")),
        );
        frame.push_primitive(0, triangle_at(20.0, RenderColor::RED));

        let primitives = scene_primitives_from_frame(&frame, Viewport::new(1280.0, 720.0));

        assert_eq!(
            primitives
                .iter()
                .map(|primitive| primitive.kind)
                .collect::<Vec<_>>(),
            [
                PrimitiveKind::Path,
                PrimitiveKind::Text,
                PrimitiveKind::Path
            ]
        );
    }

    #[test]
    fn layer_order_controls_scene_order() {
        let mut frame = RenderFrame::default();
        frame.push_layer(RenderLayer::new(10).with_primitive(triangle_at(10.0, RenderColor::RED)));
        frame.push_layer(RenderLayer::new(-1).with_primitive(RenderPrimitive::Text(
            RenderText::new(RenderPoint::ZERO, "first"),
        )));

        let primitives = scene_primitives_from_frame(&frame, Viewport::new(1280.0, 720.0));

        assert_eq!(primitives[0].kind, PrimitiveKind::Text);
        assert_eq!(primitives[1].kind, PrimitiveKind::Path);
    }
}
