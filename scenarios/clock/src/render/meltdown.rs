//! Meltdown uses bounded convex primitives in both render paths.
use super::*;
use crate::events::meltdown::{Lengths, MeltdownEvent};
use engine_water::{Column, DropletShape, Parcel, ParcelForm, SpillRibbon};

mod slopes;
mod solids;

const WATER_COLOR: RenderColor = RenderColor::rgb(0.08, 0.55, 0.85);
const WATER_EDGE: RenderColor = RenderColor::rgb(0.36, 0.91, 1.0);

#[cfg(test)]
mod tests;

fn visible(column: Column) -> bool {
    column.volume > 0.0 && column.surface - column.bed >= 0.25
}

/// Shared face heights smooth the staircase without changing total area over
/// a contiguous wet, same-bed run. Endpoints keep their original heights:
/// trapezoidal integration then sums to the original column areas exactly.
/// Never bridge dry columns, bed steps, or the space between separate pools.
fn surface_edges(column: Column, previous: Option<Column>, next: Option<Column>) -> [f64; 2] {
    [previous, next].map(|neighbor| {
        neighbor
            .filter(|c| visible(*c) && c.bed == column.bed)
            .map_or(column.surface, |c| (c.surface + column.surface) * 0.5)
    })
}

/// `unit` is one of the room's own units, `Layout::room_unit`, and `gravity`
/// is the pull the water falls at.
fn ribbon(parcel: Parcel, unit: f32, gravity: f32) -> [Vec2; 4] {
    let speed = parcel.velocity.length();
    let direction = if speed > 0.001 {
        parcel.velocity / speed
    } else {
        Vec2::new(0.0, -1.0)
    };
    let length = (speed * parcel.duration as f32).max(0.5 * unit);
    // A slightly tapered finite segment: the leading part falls faster and
    // narrows. Normalize the two widths so its area is still exactly volume.
    let acceleration = gravity * (-direction.y).max(0.0) * parcel.duration as f32 * 0.5;
    let back_speed = (speed - acceleration).max(unit);
    let front_speed = (speed + acceleration).max(unit);
    let width_sum = parcel.volume as f32 / length;
    let back_width = width_sum * front_speed / (front_speed + back_speed);
    let front_width = width_sum - back_width;
    let along = direction * (length * 0.5);
    let across = Vec2::new(-direction.y, direction.x);
    [
        parcel.position - along - across * back_width,
        parcel.position + along - across * front_width,
        parcel.position + along + across * front_width,
        parcel.position - along + across * back_width,
    ]
}

fn drop_outline(parcel: Parcel) -> [Vec2; 8] {
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let radius = (parcel.volume as f32 / (2.0 * std::f32::consts::SQRT_2)).sqrt();
    [
        Vec2::new(1.0, 0.0),
        Vec2::new(diagonal, diagonal),
        Vec2::new(0.0, 1.0),
        Vec2::new(-diagonal, diagonal),
        Vec2::new(-1.0, 0.0),
        Vec2::new(-diagonal, -diagonal),
        Vec2::new(0.0, -1.0),
        Vec2::new(diagonal, -diagonal),
    ]
    .map(|p| parcel.position + p * radius)
}

fn clip_channel<const N: usize>(points: [Vec2; N], bounds: Option<[f64; 2]>) -> Vec<RenderPoint> {
    assert!(N <= 8);
    let mut polygon = [Vec2::ZERO; 12];
    polygon[..N].copy_from_slice(&points);
    let mut len = N;
    if let Some([left, right]) = bounds {
        // Intersect with the channel, rather than independently moving
        // vertices onto its walls (which shears and can invert thin ribbons).
        for (sign, limit) in [(-1.0, -left as f32), (1.0, right as f32)] {
            if len == 0 {
                break;
            }
            let input = polygon;
            let count = len;
            len = 0;
            let mut previous = input[count - 1];
            for &current in &input[..count] {
                let old_inside = previous.x * sign <= limit;
                let new_inside = current.x * sign <= limit;
                if old_inside != new_inside {
                    let t = (limit * sign - previous.x) / (current.x - previous.x);
                    polygon[len] =
                        Vec2::new(limit * sign, previous.y + (current.y - previous.y) * t);
                    len += 1;
                }
                if new_inside {
                    polygon[len] = current;
                    len += 1;
                }
                previous = current;
            }
        }
    }
    if len < 3 || polygon[..len].iter().all(|p| p.x == polygon[0].x) {
        return Vec::new();
    }
    // Collapse consecutive duplicate vertices (e.g. repeated triangle corners
    // or grazing channel cuts) so GPU and software renderers never see
    // zero-length edges.
    let mut out = Vec::with_capacity(len);
    for &p in &polygon[..len] {
        if out.last().is_none_or(|prev: &RenderPoint| {
            let dx = p.x - prev.x;
            let dy = p.y - prev.y;
            dx * dx + dy * dy > 1e-10
        }) {
            out.push(RenderPoint::new(p.x, p.y));
        }
    }
    if let (Some(first), Some(last)) = (out.first(), out.last()) {
        let dx = first.x - last.x;
        let dy = first.y - last.y;
        if dx * dx + dy * dy <= 1e-10 {
            out.pop();
        }
    }
    if out.len() < 3 {
        return Vec::new();
    }
    out
}

/// Strictly interior 5-vertex convex highlight cap along the world-`+Y` upper
/// rim of a compact droplet. All vertices lie within radius `0.88 < cos(pi/8)`
/// of the droplet's inscribed ellipse, so the cap stays strictly inside
/// `drop.outline()` (zero added material footprint) and varies smoothly through
/// splash apexes (`velocity -> 0`).
fn droplet_highlight(drop: DropletShape) -> [Vec2; 5] {
    let along = drop.axis * drop.half_length;
    let across = Vec2::new(-drop.axis.y, drop.axis.x) * drop.half_width;
    let theta0 = libm::atan2f(across.y, along.y);
    let point = |angle: f32, scale: f32| {
        let (s, c) = libm::sincosf(angle);
        drop.center + (along * c + across * s) * scale
    };
    [
        point(theta0 + 0.65, 0.88),
        point(theta0 + 0.55, 0.58),
        point(theta0 - 0.55, 0.58),
        point(theta0 - 0.65, 0.88),
        point(theta0, 0.88),
    ]
}

#[allow(clippy::too_many_arguments)]
fn render_ribbon(
    frame: &mut RenderFrame,
    highlights: &mut Vec<RenderPrimitive>,
    spill: SpillRibbon,
    bounds: Option<[f64; 2]>,
    solids: &[engine_water::SolidBox],
    unit: f32,
    layer: i32,
    [color, edge_color]: [RenderColor; 2],
) {
    for (piece, &quad) in spill.quads().iter().enumerate() {
        let points = clip_channel(quad, bounds);
        solids::render(frame, points, solids, layer, color);
        if !spill.has_surface(piece) {
            continue;
        }
        // Continue the pool's bright surface down exposed outer faces; keep the
        // highlight strictly inside the represented water.
        let (a, b, c, d) = if spill.surface_side == 1 {
            (quad[3], quad[2], quad[1], quad[0])
        } else {
            (quad[0], quad[1], quad[2], quad[3])
        };
        let inset = |outer: Vec2, inner: Vec2| {
            let lip = 1.2 * unit;
            outer + (inner - outer) * (lip / (inner - outer).length().max(lip)).min(0.24)
        };
        let points = clip_channel([inset(a, d), inset(b, c), b, a], bounds);
        solids::collect(highlights, points, solids, edge_color);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_droplet(
    frame: &mut RenderFrame,
    highlights: &mut Vec<RenderPrimitive>,
    drop: DropletShape,
    bounds: Option<[f64; 2]>,
    solids: &[engine_water::SolidBox],
    unit: f32,
    layer: i32,
    [color, edge_color]: [RenderColor; 2],
) {
    if drop.half_width < 0.05 * unit {
        return;
    }
    let points = clip_channel(drop.outline(), bounds);
    solids::render(frame, points, solids, layer, color);
    // Keep tiny drops crisp; add the bounded upper-rim sheen once the droplet
    // spans more than ~1.2 room units so stream-to-drop transitions keep
    // consistent brightness without inflating the drop silhouette.
    if drop.exposed && drop.half_width >= 0.6 * unit {
        let cap = clip_channel(droplet_highlight(drop), bounds);
        solids::collect(highlights, cap, solids, edge_color);
    }
}

pub(super) fn render_reforming_face(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    let palette = state.palette();
    let lengths = Lengths::at(layout);
    for segment in state.segments() {
        for cell in segment.guides() {
            let center = layout.cell_center(segment.id, cell);
            render_square(
                frame,
                layout.room_unit(),
                center,
                layout.pitch,
                0.0,
                0.0,
                palette,
            );
            if !segment.lit || !segment.shape.contains(cell) {
                continue;
            }
            let progress = lengths.reform_progress(state.phase_tick(), cell.y);
            if progress == 0.0 {
                continue;
            }
            let half = layout.pitch * 0.4;
            let min = RenderPoint::new(center.x - half, center.y - half);
            let max = RenderPoint::new(center.x + half, center.y - half + 2.0 * half * progress);
            super::glow::quad(
                frame,
                [
                    min,
                    RenderPoint::new(max.x, min.y),
                    max,
                    RenderPoint::new(min.x, max.y),
                ],
                RenderColor {
                    a: progress,
                    ..palette.fill
                },
                None,
            );
            frame.push_primitive(
                ACTIVE_CELL_LAYER,
                rectangle(
                    RenderPoint::new(center.x - half, center.y - half),
                    RenderPoint::new(center.x + half, center.y - half + 2.0 * half * progress),
                    RenderColor {
                        a: progress,
                        ..palette.fill
                    },
                    Some(Stroke::new(
                        RenderColor {
                            a: progress,
                            ..palette.edge
                        },
                        (layout.pitch * 0.045 / layout.room_unit()).max(0.8),
                    )),
                ),
            );
        }
    }
}

/// `unit` is one of the room's own units, `Layout::room_unit`.
pub(super) fn render_water(
    frame: &mut RenderFrame,
    water: &engine_water::WaterWorld,
    unit: f32,
    layer: i32,
    opacity: f32,
) {
    render_water_colors(frame, water, unit, layer, water_colors(opacity));
}

pub(super) fn water_colors(opacity: f32) -> [RenderColor; 2] {
    [WATER_COLOR, WATER_EDGE].map(|color| RenderColor {
        a: opacity,
        ..color
    })
}

pub(super) fn render_water_colors(
    frame: &mut RenderFrame,
    water: &engine_water::WaterWorld,
    unit: f32,
    layer: i32,
    colors: [RenderColor; 2],
) {
    render_pools_and_parcels(frame, water, unit, layer, colors, water.pools().len());
}

pub(super) fn render_pools_and_parcels(
    frame: &mut RenderFrame,
    water: &engine_water::WaterWorld,
    unit: f32,
    layer: i32,
    [color, edge_color]: [RenderColor; 2],
    basins: usize,
) {
    // Group body fills before surface highlights within each stage (pools, then
    // in-flight parcels) so adjacent same-style polygons stay contiguous for
    // vector path batching without changing pool-behind-parcel layering.
    let mut highlights = Vec::new();
    for (index, pool) in water.pools().iter().enumerate() {
        let ledge = index >= basins;
        let mut columns = pool.columns().peekable();
        let mut previous = None;
        while let Some(column) = columns.next() {
            if pool.has_sloped_bed() {
                if visible(column) {
                    slopes::render(
                        frame,
                        &mut highlights,
                        column,
                        previous,
                        columns.peek().copied(),
                        unit,
                        layer,
                        [color, edge_color],
                    );
                }
                previous = Some(column);
                continue;
            }
            // A digit has two short columns. Show their actual depths,
            // even when water at the boots is too shallow for the basin
            // cutoff. Clip against the same wood that displaces the pool.
            let show = if ledge {
                column.volume > 0. && column.surface - column.bed >= crate::rain::PUDDLE_DEPTH
            } else {
                visible(column)
            };
            if show {
                let [left, right] = if ledge {
                    [column.surface; 2]
                } else {
                    surface_edges(column, previous, columns.peek().copied())
                };
                let points = [
                    RenderPoint::new(column.left as f32, column.bed as f32),
                    RenderPoint::new((column.left + column.width) as f32, column.bed as f32),
                    RenderPoint::new((column.left + column.width) as f32, right as f32),
                    RenderPoint::new(column.left as f32, left as f32),
                ];
                let solids = if ledge { water.solid_boxes() } else { &[] };
                solids::render(frame, points.to_vec(), solids, layer, color);
                let mut edge = points;
                let lip = 1.2 * f64::from(unit);
                edge[0].y = (left - ((left - column.bed) * 0.24).min(lip)) as f32;
                edge[1].y = (right - ((right - column.bed) * 0.24).min(lip)) as f32;
                solids::collect(&mut highlights, edge.to_vec(), solids, edge_color);
            }
            previous = Some(column);
        }
    }
    for highlight in highlights.drain(..) {
        frame.push_primitive(layer, highlight);
    }
    // The ribbons represent water still in flight. Their area is the transported
    // volume: accelerating water stretches and thins rather than retaining a
    // pool-height rectangle down the entire cliff.
    let use_authoritative_forms = water.config().stream_breakup.is_some();
    for (index, parcel) in water.parcels().iter().enumerate() {
        if use_authoritative_forms {
            match water.parcel_form(index) {
                Some(ParcelForm::Stream(spill) | ParcelForm::Sheet(spill)) => {
                    render_ribbon(
                        frame,
                        &mut highlights,
                        spill,
                        parcel.horizontal_bounds,
                        water.solid_boxes(),
                        unit,
                        layer,
                        [color, edge_color],
                    );
                }
                Some(ParcelForm::Droplet(drop)) => {
                    render_droplet(
                        frame,
                        &mut highlights,
                        drop,
                        parcel.horizontal_bounds,
                        water.solid_boxes(),
                        unit,
                        layer,
                        [color, edge_color],
                    );
                }
                None => {}
            }
            continue;
        }
        if let Some(spill) = water.spill_ribbon(index) {
            render_ribbon(
                frame,
                &mut highlights,
                spill,
                parcel.horizontal_bounds,
                water.solid_boxes(),
                unit,
                layer,
                [color, edge_color],
            );
            continue;
        }
        // Legacy BaselineV1 detached rendering (retained solely for #442-#444
        // A/B comparisons until #446 adopts CandidateV1 across live Clock).
        if (parcel.volume as f32)
            < 0.05 * unit * (parcel.velocity.length() * parcel.duration as f32).max(0.5 * unit)
        {
            continue;
        }
        let points = if parcel.velocity.length() * (parcel.duration as f32)
            < (parcel.volume as f32).sqrt()
        {
            clip_channel(drop_outline(*parcel), parcel.horizontal_bounds)
        } else {
            clip_channel(
                ribbon(*parcel, unit, water.gravity() as f32),
                parcel.horizontal_bounds,
            )
        };
        solids::render(frame, points, water.solid_boxes(), layer, color);
    }
    for highlight in highlights.drain(..) {
        frame.push_primitive(layer, highlight);
    }
}

/// The solid blocks, kept legible as they pass through the pool to the floor,
/// in the `look` the face wears.
pub(super) fn render_solids(
    frame: &mut RenderFrame,
    event: &MeltdownEvent,
    layout: Layout,
    look: crate::theme::Appearance,
) {
    for cell in &event.cells {
        if cell.meridiem {
            super::meridiem::pixel(
                frame,
                cell.position,
                layout.pitch * crate::meridiem::PIXEL_SIZE,
                cell.angle,
                1.0,
                look.label,
            );
            continue;
        }
        render_square(
            frame,
            layout.room_unit(),
            cell.position,
            layout.pitch,
            cell.angle,
            1.0,
            look.digits,
        );
    }
}

pub(super) fn render(
    frame: &mut RenderFrame,
    event: &MeltdownEvent,
    layout: Layout,
    look: crate::theme::Appearance,
) {
    if let Some(lab) = &event.floats {
        for (min, max) in &lab.supports {
            frame.push_primitive(
                ARENA_LAYER,
                rectangle(
                    RenderPoint::new(min.x, min.y),
                    RenderPoint::new(max.x, max.y),
                    FLOOR_EDGE_COLOR,
                    None,
                ),
            );
        }
    }
    render_water(
        frame,
        &event.water,
        layout.room_unit(),
        ACTIVE_CELL_LAYER,
        1.0,
    );
    render_solids(frame, event, layout, look);
    if let Some(lab) = &event.floats {
        if let Some(y) = lab.reference_y {
            let spec = event.water.pools()[0].spec();
            let width = spec.column_width * spec.bed.len() as f64;
            for i in 0..24 {
                let x = (spec.left + width * i as f64 / 24.0) as f32;
                frame.push_primitive(
                    ACTIVE_CELL_LAYER,
                    rectangle(
                        RenderPoint::new(x, y - 0.35 * layout.room_unit()),
                        RenderPoint::new(x + width as f32 / 48.0, y + 0.35 * layout.room_unit()),
                        RenderColor::rgb(0.58, 0.65, 0.8),
                        None,
                    ),
                );
            }
        }
        let bodies = lab
            .bodies
            .iter()
            .map(|b| (b.body.body(), b.body.shape(), b.palette))
            .chain(lab.piston.iter().map(|p| {
                (
                    p.body,
                    engine_water::immersion::HullShape::Box {
                        half_width: p.half_extents.x,
                        half_height: p.half_extents.y,
                    },
                    0,
                )
            }));
        for (body, shape, index) in bodies {
            let motion = lab.world.motion(body).expect("live water-lab body");
            let color = match index {
                0 => RenderColor::rgb(1.0, 0.62, 0.18),
                1 => RenderColor::rgb(1.0, 0.91, 0.28),
                _ => RenderColor::rgb(0.85, 0.32, 0.4),
            };
            let (sides, radius, half_width, half_height) = match shape {
                engine_water::immersion::HullShape::Circle { radius } => (32, radius, 0.0, 0.0),
                engine_water::immersion::HullShape::Box {
                    half_width,
                    half_height,
                } => (4, 0.0, half_width, half_height),
            };
            let (sin, cos) = libm::sincosf(motion.angle);
            let points = (0..sides)
                .map(|i| {
                    let p = if sides == 4 {
                        [
                            Vec2::new(-half_width, -half_height),
                            Vec2::new(half_width, -half_height),
                            Vec2::new(half_width, half_height),
                            Vec2::new(-half_width, half_height),
                        ][i]
                    } else {
                        let a = std::f32::consts::TAU * i as f32 / sides as f32;
                        Vec2::new(libm::cosf(a) * radius, libm::sinf(a) * radius)
                    };
                    RenderPoint::new(
                        motion.position.x + p.x * cos - p.y * sin,
                        motion.position.y + p.x * sin + p.y * cos,
                    )
                })
                .collect();
            frame.push_primitive(
                ACTIVE_CELL_LAYER,
                RenderPrimitive::Polygon(RenderPolygon {
                    points,
                    fill: Some(Fill::new(color)),
                    stroke: Some(Stroke::new(RenderColor::rgb(1.0, 0.95, 0.8), 0.6)),
                }),
            );
        }
    }
}
