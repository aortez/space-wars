use engine_common::{
    Camera2, Fill, RenderCircle, RenderColor, RenderFrame, RenderPoint, RenderPolygon,
    RenderPrimitive, RenderText, Stroke, TextAnchor,
};

use crate::{
    ClockState, DigitPalette, REFORMING_TICKS, SegmentRepresentation, digits, layout::Layout,
};
use engine_core::Vec2;

mod afterglow;
pub(super) use afterglow::random_afterglow;
mod aquarium;
pub(crate) mod ceiling;
mod cell_swap;
mod chess;
mod cocoa;
mod coins;
pub mod creature_art;
mod crow;
mod digit_slide;
mod duck;
#[cfg(test)]
pub(crate) use duck::silhouette_rects as duck_silhouette_rects;
mod explosion;
#[cfg(test)]
mod face_handover_contract;
mod floor;
mod frame;
mod glow;
pub(crate) mod grass_inspection;
mod lamp;
mod launch;
mod life;
pub(crate) mod lightning;
mod magpie;
mod marquee;
mod meltdown;
mod meridiem;
pub(crate) mod month;
pub(crate) mod new_year;
mod night_sky;
mod presents;
mod rain;
mod santa;
mod sheep;
mod slot_machine;
#[cfg(test)]
mod slot_machine_contract;
mod snow;
mod spider;
mod stranded;
mod string_lights;
mod tanks;
mod workshop;

const BACKGROUND_LAYER: i32 = 0;
pub(crate) const ARENA_LAYER: i32 = 1;
pub(crate) const GLOW_LAYER: i32 = 2;
pub(crate) const INACTIVE_CELL_LAYER: i32 = 3;
pub(crate) const ACTIVE_CELL_LAYER: i32 = 4;
pub(crate) const LABEL_LAYER: i32 = 5;
/// Tanks' shells and their bursts, in front of the face and its AM/PM label.
/// The ceiling's parcels share the layer, and the ceiling never opens during
/// Tanks.
pub(crate) const SHOT_LAYER: i32 = 6;
const _: () = assert!(SHOT_LAYER > LABEL_LAYER && LABEL_LAYER > ACTIVE_CELL_LAYER);
/// Creatures and their cargo cross in front of the face.
pub(crate) const CREATURE_LAYER: i32 = 8;

const BACKGROUND_COLOR: RenderColor = RenderColor::rgb(0.018, 0.025, 0.055);
const FLOOR_COLOR: RenderColor = RenderColor::rgb(0.22, 0.14, 0.078);
const FLOOR_EDGE_COLOR: RenderColor = RenderColor::rgb(0.32, 0.21, 0.12);
/// Damp earth cut into the floor's own top rows. Darker and greyer than the
/// surrounding wood, which the old tone was too close to for the layer to read.
pub(crate) const SOIL_COLOR: RenderColor = RenderColor::rgb(0.155, 0.112, 0.082);
/// The arena fixture's balls: pale, like the wood they rest on, so they read
/// as objects in the room rather than as the face. They are drawn among the
/// creatures, over the spotlights' pools, so a spotlight warms them as it
/// does the other visitors.
const FIXTURE_COLOR: RenderColor = RenderColor::rgb(0.74, 0.66, 0.52);
/// Cover tones from withered to sunlit, indexed by band. Distinct from the
/// soil and shoot palettes so a frame reader can tell the three apart.
pub(crate) const COVER_COLORS: [RenderColor; 3] = [
    RenderColor::rgb(0.38, 0.33, 0.14),
    RenderColor::rgb(0.33, 0.45, 0.14),
    RenderColor::rgb(0.20, 0.52, 0.15),
];
/// Decorative cover withers to bare soil over this long away from an opening.
const COVER_WITHER_SECONDS: f32 = 45.0;
/// Columns per cover strip, which bounds the primitives one floor can add.
const COVER_RUN_COLUMNS: usize = 24;
/// The Normal theme's label color, which the grass inspection keeps whatever
/// the theme. It is a developer's view, not part of the face.
const LABEL_COLOR: RenderColor = crate::theme::Appearance::NORMAL.label;

const COLON_X_UNITS: f32 = 14.5;
const COLON_Y_UNITS: [f32; 2] = [2.25, 5.75];

/// The water of a fixture's scene, which is laid out in room units of `unit`
/// meters.
pub(crate) fn water_fixture(frame: &mut RenderFrame, water: &engine_water::WaterWorld, unit: f32) {
    meltdown::render_water(frame, water, unit, ACTIVE_CELL_LAYER, 1.0);
}

/// A digit cell in a water fixture's scene, which is laid out in room units
/// of `unit` meters.
pub(crate) fn water_fixture_cell(
    frame: &mut RenderFrame,
    center: Vec2,
    pitch: f32,
    lit: bool,
    unit: f32,
) {
    render_square(
        frame,
        unit,
        center,
        pitch,
        0.0,
        f32::from(lit),
        DigitPalette::default(),
    );
}

pub fn render_frame(state: &ClockState) -> RenderFrame {
    let mut frame = creature_art::with_defaults(|| compose(state));
    // A spotlight warms whatever small things the scene drew over its pool,
    // whichever way it drew them.
    lamp::illuminate(&mut frame, state, Layout::new(state.aspect_ratio()));
    // A lightning flash lights the room, the spotlights' pools with it.
    lightning::flash(&mut frame, flash_level(state));
    month::overlay(&mut frame, state);
    if state.bedtime_dim_active() {
        bedtime_dim(&mut frame);
    }
    creature_art::trial_camera(state, &mut frame);
    frame
}

/// How bright the lightning's flash is now, from 0 for none to 1 at full.
/// Suppressed during Bedtime so a dark bedroom is never lit by a sudden flash.
fn flash_level(state: &ClockState) -> f32 {
    if state.bedtime_dim_active() {
        return 0.0;
    }
    match &state.active_event {
        Some(crate::events::ActiveEvent::Rain(rain)) => rain.flash(),
        _ => 0.0,
    }
}

/// Shifts the entire rendered Clock into a cozy, low-luminance warm amber
/// nightlight palette (#1283): eliminates harsh blue glare while keeping digits
/// and time labels clearly legible in a dark bedroom.
fn bedtime_dim(frame: &mut RenderFrame) {
    for layer in &mut frame.layers {
        let z = layer.z;
        for primitive in &mut layer.primitives {
            match primitive {
                RenderPrimitive::Circle(circle) => {
                    if let Some(fill) = &mut circle.fill {
                        fill.color = bedtime_dim_color(fill.color, z);
                    }
                    if let Some(stroke) = &mut circle.stroke {
                        stroke.color = bedtime_dim_color(stroke.color, z);
                    }
                }
                RenderPrimitive::Polygon(polygon) => {
                    if let Some(fill) = &mut polygon.fill {
                        fill.color = bedtime_dim_color(fill.color, z);
                    }
                    if let Some(stroke) = &mut polygon.stroke {
                        stroke.color = bedtime_dim_color(stroke.color, z);
                    }
                }
                RenderPrimitive::Line(line) => {
                    line.stroke.color = bedtime_dim_color(line.stroke.color, z);
                }
                RenderPrimitive::Text(text) => {
                    text.color = bedtime_dim_color(text.color, z);
                }
            }
        }
    }
}

fn bedtime_dim_color(color: RenderColor, layer_z: i32) -> RenderColor {
    let r = color.r.clamp(0.0, 1.0);
    let g = color.g.clamp(0.0, 1.0);
    let b = color.b.clamp(0.0, 1.0);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let peak = r.max(g).max(b);
    let strength = (0.65 * luma + 0.35 * peak).clamp(0.0, 1.0);
    let alpha_scale = if layer_z == GLOW_LAYER { 0.55 } else { 1.0 };
    RenderColor {
        r: (strength * 0.42 + r * 0.04).clamp(0.0, 0.45),
        g: (strength * 0.16 + g * 0.02).clamp(0.0, 0.20),
        b: (strength * 0.03 + b * 0.01).clamp(0.0, 0.05),
        a: (color.a * alpha_scale).clamp(0.0, 1.0),
    }
}

/// The frame as the scene draws it, before the spotlights light it.
#[cfg(test)]
pub(crate) fn render_unlit(state: &ClockState) -> RenderFrame {
    let mut frame = compose(state);
    month::overlay(&mut frame, state);
    frame
}

// Fade the foreground only. The frame, lamps, canopy and date stay in place.
fn fade_into(frame: &mut RenderFrame, room: RenderFrame, opacity: f32) {
    for layer in room.layers {
        for mut primitive in layer.primitives {
            let (fill, stroke) = match &mut primitive {
                RenderPrimitive::Circle(c) => (&mut c.fill, &mut c.stroke),
                RenderPrimitive::Polygon(p) => (&mut p.fill, &mut p.stroke),
                RenderPrimitive::Line(l) => {
                    l.stroke.color.a *= opacity;
                    frame.push_primitive(layer.z, primitive);
                    continue;
                }
                RenderPrimitive::Text(_) => continue,
            };
            if let Some(fill) = fill {
                fill.color.a *= opacity;
            }
            if let Some(stroke) = stroke {
                stroke.color.a *= opacity;
            }
            frame.push_primitive(layer.z, primitive);
        }
    }
}

fn compose(state: &ClockState) -> RenderFrame {
    let layout = Layout::new(state.aspect_ratio());
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, layout.room_height()));
    // A notice stands in for the date line, so it wears the date line's color.
    let notice_text = state
        .event_notice
        .map(|(message, _)| message)
        .or_else(|| state.visitor_notice.as_ref().map(|(m, _)| m.as_str()));
    if let Some(message) = notice_text {
        frame.push_primitive(
            100,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(0.0, layout.bounds_max.y - 24.0 * layout.room_unit()),
                text: message.into(),
                color: state.appearance().label,
                // RenderText sizes are logical pixels on both render paths.
                size: 18.0,
                anchor: TextAnchor::Center,
            }),
        );
    } else if state.config.show_date
        && !state.calendar_active()
        && state.player_duck_session().is_none()
        && let Some(label) = state.date_label()
    {
        frame.push_primitive(
            100,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(0.0, (layout.bounds_max.y + layout.canopy_y) * 0.5),
                text: label.into(),
                color: state.appearance().label,
                size: 18.0,
                anchor: TextAnchor::Center,
            }),
        );
    }
    frame.push_primitive(
        BACKGROUND_LAYER,
        rectangle(layout.bounds_min, layout.bounds_max, BACKGROUND_COLOR, None),
    );
    if state.duck_visit.is_some()
        && let Some(crate::events::ActiveEvent::Snow(event)) = &state.active_event
    {
        snow::render_backdrop(&mut frame, event);
    }
    frame::render(&mut frame, state, layout);
    render_canopy(&mut frame, layout);
    let lights = state.appearance().lights;
    if lights > 0.0 {
        string_lights::render(
            &mut frame,
            layout,
            lights,
            flash_level(state),
            state.schedule.tick,
        );
    }
    if let Some(crate::events::ActiveEvent::NightSky(event)) = &state.active_event {
        night_sky::render_sky(&mut frame, event, layout);
    }
    if state.spider.is_some() {
        spider::render_hatch(&mut frame, layout);
    }
    ceiling::render(&mut frame, state, layout);
    if let Some(crate::events::ActiveEvent::Aquarium(event)) = &state.active_event {
        aquarium::water(&mut frame, event, layout);
        floor::responsive(&mut frame, &event.floor, layout, 1.0);
    }
    if let Some(terrain) = shared_mechanics_arena(state) {
        let opacity = match &state.duck_visit {
            Some(duck) => duck.arena_opacity(),
            None => state.active_event.as_ref().unwrap().arena_opacity(),
        };
        if let Some(panels) = terrain.responsive_floor() {
            floor::responsive(&mut frame, panels, layout, opacity);
        } else {
            render_floor(
                &mut frame,
                crate::floor::FloorGeometry::closed(layout),
                layout,
                1.0 - opacity,
            );
            duck::render_arena(&mut frame, terrain, opacity);
        }
    } else if let Some(crate::events::ActiveEvent::Rain(event)) = &state.active_event
        && let Some(course) = event.course()
    {
        // A shower owns a course claim, not a second responsive floor. Keep it
        // opaque while a visiting duck is present, including Rain's clearing phase.
        let opacity = if state.duck_visit.is_some() {
            1.0
        } else {
            event.opacity()
        };
        render_floor(
            &mut frame,
            crate::floor::FloorGeometry::closed(layout),
            layout,
            1.0 - opacity,
        );
        duck::shared_course(&mut frame, course, opacity);
    } else if let Some(crate::events::ActiveEvent::Rain(event)) = &state.active_event {
        floor::responsive(
            &mut frame,
            event.responsive_floor().expect("responsive rain"),
            layout,
            if state.duck_visit.is_some() {
                1.0
            } else {
                event.opacity()
            },
        );
    } else if let Some(duck) = &state.duck_visit
        && let Some(panels) = duck.terrain.responsive_floor()
    {
        floor::responsive(&mut frame, panels, layout, duck.arena_opacity());
    } else if let Some(event) = state.duck_scene()
        && !event.terrain.uses_tanks_terrain()
    {
        // The custom course owns its floor, including the entrance/exit fade.
        // This backdrop never adds a collider across the course's physical pit.
        render_floor(
            &mut frame,
            crate::floor::FloorGeometry::closed(layout),
            layout,
            1.0 - event.arena_opacity(),
        );
    } else if let Some(crate::events::ActiveEvent::Meltdown(event)) = &state.active_event {
        if let Some(floor) = &event.floor {
            floor::responsive(&mut frame, floor, layout, event.floor_opacity());
        }
    } else {
        render_floor(&mut frame, state.floor.geometry(layout), layout, 1.0);
    }
    if let Some(crate::events::ActiveEvent::Life(event)) = &state.active_event {
        life::render(&mut frame, state, event, layout);
        afterglow::render(&mut frame, state, layout);
        return frame;
    }
    residents(&mut frame, state, false);
    if let Some(view) = crate::grass::inspection::snapshot(state) {
        grass_inspection::render(&mut frame, &view, layout);
    }
    if let Some(crate::events::ActiveEvent::Calendar(event)) = &state.active_event {
        // Only fade the visible face. Plants still see the same digit
        // surfaces and light, even while the calendar is fully opaque.
        let opacity = 1.0 - event.opacity();
        if opacity > 0.0 {
            let mut face = RenderFrame::default();
            render_segments(&mut face, state, layout);
            render_colon(&mut face, state, layout);
            render_meridiem(&mut face, state, layout);
            fade_into(&mut frame, face, opacity);
        }
        return frame;
    }
    if let Some(crate::events::ActiveEvent::Tanks(event)) = &state.active_event {
        tanks::render(
            &mut frame,
            event,
            state.arena.world().expect("Tanks arena"),
            layout,
        );
    }
    if let Some(event) = state.active_marquee() {
        render_marquee_face(&mut frame, state, layout, event);
        marquee::render(&mut frame, event, layout, state.palette());
        render_player_and_course(&mut frame, state, layout);
        return frame;
    }
    let face = state.face_layout(layout);
    let colon_behind = afterglow::colon_behind(state);
    if colon_behind {
        render_colon(&mut frame, state, face);
    }
    render_segments(&mut frame, state, face);
    if let Some(crate::events::ActiveEvent::Rain(event)) = &state.active_event {
        rain::render(&mut frame, event, !state.bedtime_dim_active());
    }
    if let Some(crate::events::ActiveEvent::Meltdown(event)) = &state.active_event {
        meltdown::render(&mut frame, event, layout, state.appearance());
    }
    if let Some(crate::events::ActiveEvent::Snow(event)) = &state.active_event {
        snow::render(&mut frame, event, layout, state.duck_visit.is_some());
    }
    if let Some(crate::events::ActiveEvent::Cocoa(visit)) = &state.active_event {
        cocoa::render(&mut frame, visit);
    }
    if let Some(crate::events::ActiveEvent::Santa(visit)) = &state.active_event {
        santa::render(&mut frame, visit);
    }
    if let Some(crate::events::ActiveEvent::NewYear(event)) = &state.active_event {
        new_year::render_fireworks(&mut frame, event, layout);
    }
    if let Some(crate::events::ActiveEvent::NightSky(event)) = &state.active_event {
        night_sky::render_room(&mut frame, state, event, layout);
    }
    if let Some(crate::events::ActiveEvent::CountingSheep(visit)) = &state.active_event {
        sheep::render(&mut frame, visit, layout);
    }
    if !colon_behind {
        render_colon(&mut frame, state, face);
    }
    render_meridiem(&mut frame, state, face);
    afterglow::render(&mut frame, state, face);
    if let Some(crate::events::ActiveEvent::Aquarium(event)) = &state.active_event {
        aquarium::residents(&mut frame, event);
    }
    render_player_and_course(&mut frame, state, layout);
    frame
}

/// The same foreground geometry supplies the visible room and the Life
/// seed. Inspection overlays, buried roots and light stay out of the seed.
pub(crate) fn residents(frame: &mut RenderFrame, state: &ClockState, capture: bool) {
    if let Some(soil) = &state.soil {
        for quad in soil.quads() {
            frame.push_primitive(
                ARENA_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    quad.map(|p| RenderPoint::new(p.x, p.y)).to_vec(),
                    SOIL_COLOR,
                )),
            );
        }
        if !capture {
            ground_cover(frame, state, soil);
        }
        // The lamps' light shows on a floor with soil, where it is the plants'
        // light, behind them. A bare floor keeps the Clock's usual look.
        if !capture {
            lamp::floor_light(frame, &state.floor_light, soil.cell());
        }
        let observation = state.plants.plants.observe();
        // Each living plant is drawn by the light it was last given. One grown
        // since has none yet, and a dead one is given none, so both keep
        // their own color.
        let lit = |tissue: &engine_core::plants::Tissue, color: RenderColor| match state
            .plants
            .exposure
            .get(&tissue.id)
        {
            Some(exposure) if tissue.health > 0 => lamp::lit_plant(color, exposure.light),
            _ => color,
        };
        // Show exposed tissue in flight. The optional inspection view
        // follows the same tips below the surface.
        for t in observation.tissues.iter().filter(|t| {
            t.support.is_none()
                && matches!(
                    t.role,
                    engine_core::plants::Role::Root | engine_core::plants::Role::Runner
                )
        }) {
            if let Some((p, _)) = state.plants.clips.pose(t.id) {
                frame.push_primitive(
                    ARENA_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        RenderPoint::new(p.x, p.y),
                        soil.cell() * 0.27,
                        if t.role == engine_core::plants::Role::Root {
                            RenderColor::rgb(0.85, 0.9, 1.)
                        } else {
                            RenderColor::rgb(1., 0.7, 0.12)
                        },
                    )),
                );
            }
        }
        // Mats draw first: they lie on the floor line that the shoots rise from.
        for tissue in observation
            .tissues
            .iter()
            .filter(|t| t.role == engine_core::plants::Role::Moss)
        {
            if let Some(points) = crate::grass::residents::moss_polygon(tissue, soil) {
                let points = points
                    .into_iter()
                    .map(|p| RenderPoint::new(p.x, p.y))
                    .collect();
                frame.push_primitive(
                    ARENA_LAYER,
                    RenderPrimitive::Polygon(RenderPolygon::filled(
                        points,
                        lit(
                            tissue,
                            if tissue.health == 0 {
                                RenderColor::rgb(0.28, 0.24, 0.16)
                            } else if tissue.health < 100 {
                                let health = f32::from(tissue.health) / 100.0;
                                RenderColor::rgb(
                                    0.44 - 0.24 * health,
                                    0.34 + 0.22 * health,
                                    0.16 + 0.18 * health,
                                )
                            } else if tissue.shade_ticks > 0 || tissue.shortage_ticks > 0 {
                                RenderColor::rgb(0.24, 0.52, 0.22)
                            } else {
                                // Richer and cooler than a blade so cushions
                                // read clearly in dim room light without
                                // blending into bright grass.
                                RenderColor::rgb(0.20, 0.56, 0.34)
                            },
                        ),
                    )),
                );
            }
        }
        for tissue in observation
            .tissues
            .iter()
            .filter(|t| t.role == engine_core::plants::Role::Shoot)
        {
            if let Some(points) =
                crate::grass::residents::shoot_polygon(&state.plants, tissue, &observation, soil)
            {
                let flower = observation.grass_seeds.flower(
                    tissue,
                    observation.tick,
                    state.plants.pending_ns() as f32 / 1e9,
                );
                if let Some(head) = flower
                    && let Some(surface) = soil.surface_at(tissue.cell[0])
                {
                    let up = Vec2::Y.rotate_radians(surface.angle) * soil.cell();
                    let sway =
                        libm::sinf(state.schedule.tick as f32 * 0.042 + tissue.id as f32) * 0.08;
                    head.draw(frame, ARENA_LAYER, points[2], up, sway);
                }
                let points = points
                    .into_iter()
                    .map(|p| RenderPoint::new(p.x, p.y))
                    .collect();
                frame.push_primitive(
                    ARENA_LAYER,
                    RenderPrimitive::Polygon(RenderPolygon::filled(
                        points,
                        lit(
                            tissue,
                            if tissue.health == 0 {
                                RenderColor::rgb(0.35, 0.28, 0.12)
                            } else if tissue.health < 100
                                || tissue.shade_ticks > 0
                                || tissue.shortage_ticks > 0
                            {
                                let health = f32::from(tissue.health) / 100.0;
                                RenderColor::rgb(0.45 - 0.23 * health, 0.32 + 0.33 * health, 0.12)
                            } else {
                                let green = RenderColor::rgb(0.22, 0.65, 0.16);
                                flower.map_or(green, |head| head.blade(green))
                            },
                        ),
                    )),
                );
            }
        }
        if let Some(seed) = &observation.grass_seeds.pending
            && let Some(tip) = soil.world_point(seed.from)
            && let Some(ground) = soil.world_point(seed.grass.origin)
            && let Some(surface) = soil.surface_at(seed.from[0])
        {
            let up = Vec2::Y.rotate_radians(surface.angle) * soil.cell();
            let fraction = state.plants.pending_ns() as f32 / 1e9;
            let p = seed.position(
                observation.tick,
                fraction,
                tip + up * f32::from(seed.shoot_size),
                ground + up * 0.65,
                up,
            );
            frame.push_primitive(
                ARENA_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(p.x, p.y),
                    soil.cell() * 0.23,
                    RenderColor::rgb(1., 0.78, 0.15),
                )),
            );
        }
    }
    if !capture && let Some(visit) = &state.chess_visit {
        chess::render(frame, visit, &state.chess);
    }
    if let Some(world) = state.arena.world() {
        let cut = state.stranded.cutting();
        for tree in &state.grove {
            tree.draw(
                world,
                frame,
                !capture && state.config.grass_inspection,
                if capture {
                    0.0
                } else {
                    state.appearance().lights
                },
                state.schedule.tick,
                cut,
            );
        }
        for (at, angle) in state.stranded.fastenings(world, &state.grove) {
            stranded::inlay(frame, at, angle);
        }
        if capture {
            presents::render(frame, &state.presents, world, true, state.schedule.tick);
        }
    }
    for fixture in state.arena_fixtures() {
        for ball in &fixture.balls {
            frame.push_primitive(
                CREATURE_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(ball.position.x, ball.position.y),
                    fixture.radius,
                    FIXTURE_COLOR,
                )),
            );
        }
    }
}

/// Filled visible cell geometry, excluding glow shells and UI labels. Shared
/// renderers supply effect transforms, clipping, reformation and fade state.
/// Any positive fill opacity is opaque in the first overhead-light model.
/// Decorative cover on the delivered layer: no tissue, no resources, no
/// physics and no persisted state. The whole floor greens when the material
/// arrives and recedes to the openings as unlit soil withers, so a hole reads
/// as the thing keeping its own patch alive. Simulated grass draws over it.
fn ground_cover(frame: &mut RenderFrame, state: &ClockState, soil: &crate::grass::SoilHabitat) {
    use crate::grass::{CLOCK_DIRT, SOIL_DEPTH_CELLS};
    let cell = soil.cell();
    let Some(age) = state.ceiling.cover_age() else {
        return;
    };
    let unlit = (1.0 - age.as_secs_f32() / COVER_WITHER_SECONDS).max(0.0);
    let sunlit = state.ceiling.fraction();
    let windows = state.plants.lit_columns.as_deref().unwrap_or_default();
    let surface_row = SOIL_DEPTH_CELLS as i32 - 1;
    // Three bands rather than a gradient, so a run of columns shares one strip.
    let band = |vitality: f32| (vitality * 3.0).ceil().clamp(0.0, 3.0) as u8;
    let mut run: Vec<(Vec2, f32)> = Vec::new();
    let mut run_band = 0;
    let mut flush = |run: &mut Vec<(Vec2, f32)>, band: u8| {
        if run.len() < 2 || band == 0 {
            run.clear();
            return;
        }
        let vitality = f32::from(band) / 3.0;
        let height = cell * (0.45 + 0.95 * vitality);
        let mut points: Vec<RenderPoint> = Vec::with_capacity(run.len() * 2 + 2);
        for (index, &(base, angle)) in run.iter().enumerate() {
            // A blade tip and a notch per column give the strip a cut edge
            // instead of a painted line, without a primitive per blade.
            let tall = if index % 2 == 0 {
                height
            } else {
                height * 0.62
            };
            for offset in [
                Vec2::new(-cell * 0.25, tall),
                Vec2::new(cell * 0.25, tall * 0.35),
            ] {
                let p = base + offset.rotate_radians(angle);
                points.push(RenderPoint::new(p.x, p.y));
            }
        }
        for &(base, angle) in run.iter().rev() {
            let p = base + Vec2::new(0.0, -cell * 0.1).rotate_radians(angle);
            points.push(RenderPoint::new(p.x, p.y));
        }
        frame.push_primitive(
            ARENA_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                points,
                COVER_COLORS[usize::from(band - 1)],
            )),
        );
        run.clear();
    };
    for column in 0..soil.terrain().width() as i32 {
        let dirt = soil
            .terrain()
            .cell(engine_terrain::CellCoord::new(column, surface_row))
            .is_some_and(|c| c.material == CLOCK_DIRT);
        let lit = windows
            .iter()
            .any(|&(low, high)| (low..=high).contains(&column));
        let current = band(if lit { sunlit } else { unlit });
        let seat = dirt
            .then(|| {
                Some((
                    soil.world_point([column, surface_row])?,
                    soil.surface_at(column)?.angle,
                ))
            })
            .flatten();
        match seat {
            Some(seat) if current == run_band && run.len() < COVER_RUN_COLUMNS => run.push(seat),
            Some(seat) => {
                flush(&mut run, run_band);
                run_band = current;
                run.push(seat);
            }
            // A gap in the material also ends the strip, so no cover bridges it.
            None => {
                flush(&mut run, run_band);
                run_band = 0;
            }
        }
    }
    flush(&mut run, run_band);
}

/// Draws the anchored reading beneath a marquee, carried by whatever sweep is in
/// progress. A clock preset crossfades the face into its animated recipe.
/// A text takeover brings its own content, so the lit cells travel
/// clear of the frame and return the same way instead of dissolving where they
/// stand. The visible frame and the plant lighting occluders have to agree about
/// where those cells are, so both go through here.
fn render_marquee_face(
    frame: &mut RenderFrame,
    state: &ClockState,
    layout: Layout,
    event: &crate::events::marquee::MarqueeEvent,
) {
    carry_marquee_face(frame, layout, event, state.palette().unlit, |frame| {
        render_segments(frame, state, layout);
        render_colon(frame, state, layout);
        render_meridiem(frame, state, layout);
    });
}

/// Draws whatever `draw` puts on the face the way a marquee carries the face,
/// leaving the face's `unlit` guides behind where it lifts lit cells away.
fn carry_marquee_face(
    frame: &mut RenderFrame,
    layout: Layout,
    event: &crate::events::marquee::MarqueeEvent,
    unlit: RenderColor,
    draw: impl FnOnce(&mut RenderFrame),
) {
    let before: Vec<usize> = frame.layers.iter().map(|l| l.primitives.len()).collect();
    draw(frame);
    let strength = event.playback().strength;
    // Anchored lit cells replace their dim guides in the ordinary face. Once
    // the handover starts, expose those guides at the original positions too.
    // At admission keep the draw list identical to the ordinary face.
    let anchors: Vec<_> = frame
        .layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| strength > 0.0 && layer.z == ACTIVE_CELL_LAYER)
        .flat_map(|(index, layer)| &layer.primitives[before.get(index).copied().unwrap_or(0)..])
        .filter_map(|primitive| match primitive {
            RenderPrimitive::Polygon(polygon) => Some(RenderPrimitive::Polygon(
                RenderPolygon::filled(polygon.points.clone(), unlit),
            )),
            _ => None,
        })
        .collect();
    // Hand over only the lit cells `draw` just drew. The dim anchors keep their
    // places as the substrate, just as a fall or an explosion leaves them, and
    // the arena, the floor and a visiting duck are never carried along. No
    // offscreen image or extra frame allocation.
    let face = event.face(layout);
    for (index, layer) in frame.layers.iter_mut().enumerate() {
        if layer.z == INACTIVE_CELL_LAYER {
            continue;
        }
        let start = before.get(index).copied().unwrap_or(0);
        if face.ink <= 0.0 {
            // The reading is clear of the frame, or the recipe has taken it over
            // outright. Either way the face has nothing lit left to contribute.
            layer.primitives.truncate(start);
            continue;
        }
        for primitive in &mut layer.primitives[start..] {
            let RenderPrimitive::Polygon(polygon) = primitive else {
                continue;
            };
            // A text takeover carries the reading out the way the message
            // travels, at full brightness for the whole journey. A clock recipe
            // animates these same cells and opens on the face's own pose, so
            // the two are one reading dissolving into itself rather than into
            // a differently placed copy of itself.
            if face.offset != 0.0 {
                for point in &mut polygon.points {
                    point.x += face.offset;
                }
            }
            if let Some(fill) = &mut polygon.fill {
                fill.color.a *= face.ink;
            }
            if let Some(stroke) = &mut polygon.stroke {
                stroke.color.a *= face.ink;
            }
        }
    }
    for anchor in anchors {
        frame.push_primitive(INACTIVE_CELL_LAYER, anchor);
    }
}

pub(crate) fn plant_face_polygons(state: &ClockState) -> Vec<Vec<Vec2>> {
    let layout = Layout::new(state.aspect_ratio());
    let mut frame = RenderFrame::default();
    if let Some(event) = state.active_marquee() {
        render_marquee_face(&mut frame, state, layout, event);
        marquee::render(&mut frame, event, layout, state.palette());
    } else {
        let face = state.face_layout(layout);
        let colon_behind = afterglow::colon_behind(state);
        if colon_behind {
            render_colon(&mut frame, state, face);
        }
        render_segments(&mut frame, state, face);
        if !colon_behind {
            render_colon(&mut frame, state, face);
        }
        render_meridiem(&mut frame, state, face);
    }
    filled_polygons(frame, ACTIVE_CELL_LAYER)
}

pub(crate) fn plant_actor_polygons(state: &ClockState) -> Vec<Vec<Vec2>> {
    let mut frame = RenderFrame::default();
    let layout = Layout::new(state.aspect_ratio());
    if let Some(visit) = &state.crow_visit {
        crow::render_visit(&mut frame, visit, layout, 0.0);
    }
    if let Some(crow) = &state.player_crow {
        crow::render_player(&mut frame, crow, layout, 0.0, true);
    }
    if let Some(visit) = &state.chess_visit {
        chess::render_crow(&mut frame, visit, 0.0);
    }
    if let Some(crate::events::ActiveEvent::Coins(event)) = &state.active_event
        && let Some(magpie) = event.magpie().filter(|magpie| magpie.in_view())
    {
        magpie::render(&mut frame, magpie, layout);
    }
    let mut polygons = filled_polygons(frame, CREATURE_LAYER);
    if let Some(crate::events::ActiveEvent::Aquarium(event)) = &state.active_event {
        let mut fish = RenderFrame::default();
        aquarium::residents(&mut fish, event);
        polygons.extend(filled_polygons(fish, 14));
    }
    polygons
}

/// The lit digit cells alone, with their alpha: no colon, label, water or glow.
/// What the surface contract checks the published surfaces against.
#[cfg(test)]
pub(crate) fn digit_cell_polygons(state: &ClockState) -> Vec<(Vec<Vec2>, f32)> {
    let layout = Layout::new(state.aspect_ratio());
    let mut frame = RenderFrame::default();
    if let Some(event) = state.active_marquee() {
        carry_marquee_face(&mut frame, layout, event, state.palette().unlit, |frame| {
            render_segments(frame, state, layout);
        });
        if event.uses_clock {
            marquee::render_cells(&mut frame, event, layout, state.palette(), |cell| {
                usize::from(cell.group) < crate::DIGIT_SLOT_COUNT
            });
        }
    } else {
        match &state.active_event {
            Some(crate::events::ActiveEvent::Meltdown(event)) => {
                render_segments(&mut frame, state, layout);
                meltdown::render_solids(&mut frame, event, layout, state.appearance());
            }
            Some(crate::events::ActiveEvent::NewYear(event)) if event.owns_face() => {}
            _ => render_segments(&mut frame, state, state.face_layout(layout)),
        }
    }
    filled_polygons_with_alpha(&frame, ACTIVE_CELL_LAYER)
}

/// Every filled polygon on one layer, with its fill alpha. A filled circle is
/// ink too, as Coins draws its resting pieces, and stands as the 24-gon with
/// its vertices on the circle.
#[cfg(test)]
pub(crate) fn filled_polygons_with_alpha(frame: &RenderFrame, z: i32) -> Vec<(Vec<Vec2>, f32)> {
    frame
        .layers
        .iter()
        .filter(|layer| layer.z == z)
        .flat_map(|layer| &layer.primitives)
        .filter_map(|primitive| match primitive {
            RenderPrimitive::Polygon(polygon) => {
                let alpha = polygon.fill.as_ref()?.color.a;
                (alpha > 0.0).then(|| {
                    (
                        polygon.points.iter().map(|p| Vec2::new(p.x, p.y)).collect(),
                        alpha,
                    )
                })
            }
            RenderPrimitive::Circle(circle) => {
                let alpha = circle.fill.as_ref()?.color.a;
                (alpha > 0.0).then(|| {
                    let points = (0..24)
                        .map(|k| {
                            let theta = std::f32::consts::TAU * k as f32 / 24.0;
                            Vec2::new(
                                circle.center.x + circle.radius * libm::cosf(theta),
                                circle.center.y + circle.radius * libm::sinf(theta),
                            )
                        })
                        .collect();
                    (points, alpha)
                })
            }
            _ => None,
        })
        .collect()
}

fn filled_polygons(frame: RenderFrame, z: i32) -> Vec<Vec<Vec2>> {
    frame
        .layers
        .into_iter()
        .filter(|layer| layer.z == z)
        .flat_map(|layer| layer.primitives)
        .filter_map(|primitive| {
            let RenderPrimitive::Polygon(p) = primitive else {
                return None;
            };
            p.fill.filter(|f| f.color.a > 0.0)?;
            Some(p.points.into_iter().map(|p| Vec2::new(p.x, p.y)).collect())
        })
        .collect()
}

fn render_player_and_course(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    let lights = state.appearance().lights;
    if let Some(visit) = &state.crow_visit {
        crow::render_visit(frame, visit, layout, lights);
    }
    if let Some(crow) = &state.player_crow {
        crow::render_player(frame, crow, layout, lights, true);
    }
    stranded::render(frame, state, layout);
    if let Some(fixture) = &state.spider {
        spider::render(
            frame,
            &fixture.state(&state.arena, &state.published),
            layout,
        );
    }
    if let Some(visit) = &state.chess_visit {
        chess::render_birds(frame, visit, lights);
    }
    // Kept outside the marquee's face fade and early return. The duck/course
    // retain their own opacity and geometry while clock content transforms.
    let flash = flash_level(state);
    if let Some(event) = state.duck_scene() {
        let shared = matches!(&state.active_event, Some(crate::events::ActiveEvent::Rain(rain)) if rain.course().is_some());
        if shared
            || shared_mechanics_arena(state).is_some()
            || event.terrain.responsive_floor().is_some()
            || event.terrain.uses_tanks_terrain()
        {
            duck::render_with_course(
                frame,
                &event,
                state.config.duck_debug_overlay,
                false,
                layout,
                lights,
                flash,
            );
        } else {
            duck::render(
                frame,
                &event,
                state.config.duck_debug_overlay,
                layout,
                lights,
                flash,
            );
        }
    }
    // Draw persistent Christmas presents AFTER Duck custom-course banks so
    // boxes lifted onto raised wooden banks are never occluded behind the bank
    // sprite, while staying behind digits, shots, and creatures.
    if let Some(world) = state.arena.world() {
        presents::render(frame, &state.presents, world, false, state.schedule.tick);
    } else if state.presents.has_effects() {
        presents::render_effects(frame, &state.presents);
    }
    let mut badge_row = 0.0;
    if let Some((_, player)) = state.player_duck_session() {
        frame.push_primitive(
            100,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(
                    layout.bounds_max.x - 60.0 * layout.room_unit(),
                    layout.bounds_max.y - (24.0 + badge_row * 18.0) * layout.room_unit(),
                ),
                text: format!("P{player} DUCK"),
                color: state.appearance().label,
                size: 14.0,
                anchor: TextAnchor::Center,
            }),
        );
        badge_row += 1.0;
    }
    if let Some((_, player)) = state.player_crow_session() {
        frame.push_primitive(
            100,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(
                    layout.bounds_max.x - 60.0 * layout.room_unit(),
                    layout.bounds_max.y - (24.0 + badge_row * 18.0) * layout.room_unit(),
                ),
                text: format!("P{player} CROW"),
                color: state.appearance().label,
                size: 14.0,
                anchor: TextAnchor::Center,
            }),
        );
    }
}

/// The terrain of the arena a shared-mechanics event leases, with or without
/// its character.
fn shared_mechanics_arena(state: &ClockState) -> Option<&crate::events::duck::ArenaTerrain> {
    let event = state.active_event.as_ref()?;
    event
        .leases_visit_arena()
        .then(|| {
            state
                .duck_visit
                .as_deref()
                .map(|duck| &duck.terrain)
                .or(state.arena.vacant.as_ref())
        })
        .flatten()
}

fn render_floor(
    frame: &mut RenderFrame,
    floor: crate::floor::FloorGeometry,
    layout: Layout,
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    for (min, max) in floor.slabs() {
        floor::slab(frame, min, max, layout, opacity);
    }
}

fn render_canopy(frame: &mut RenderFrame, layout: Layout) {
    // Background framing only: no ceiling body or extra water support. Rain
    // begins below this band, while event notices remain readable over it.
    frame.push_primitive(
        ARENA_LAYER,
        rectangle(
            RenderPoint::new(layout.bounds_min.x, layout.canopy_y),
            layout.bounds_max,
            RenderColor::rgb(0.063, 0.053, 0.041),
            None,
        ),
    );
    frame.push_primitive(
        ARENA_LAYER,
        rectangle(
            RenderPoint::new(layout.bounds_min.x, layout.canopy_y),
            RenderPoint::new(
                layout.bounds_max.x,
                layout.canopy_y
                    + (layout.pitch * 0.10)
                        .clamp(1.5 * layout.room_unit(), 3.0 * layout.room_unit()),
            ),
            RenderColor::rgb(0.17, 0.13, 0.085),
            None,
        ),
    );
}

fn render_segments(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    if let Some(crate::events::ActiveEvent::CellSwap(event)) = &state.active_event {
        cell_swap::render(frame, event, layout, state.palette());
        return;
    }
    if let Some(crate::events::ActiveEvent::Explosion(event)) = &state.active_event {
        explosion::render(frame, state, event, layout);
        return;
    }
    if let Some(crate::events::ActiveEvent::Coins(event)) = &state.active_event {
        coins::render(frame, state, event, layout);
        return;
    }
    if let Some(crate::events::ActiveEvent::DigitSlide(event)) = &state.active_event {
        digit_slide::render(frame, event, layout, state.palette());
        return;
    }
    if let Some(crate::events::ActiveEvent::SlotMachine(event)) = &state.active_event {
        slot_machine::render(frame, event, layout, state.palette());
        return;
    }
    if let Some(crate::events::ActiveEvent::NewYear(event)) = &state.active_event
        && event.owns_face()
    {
        new_year::render_face(frame, state, event, layout);
        return;
    }
    if matches!(&state.active_event, Some(crate::events::ActiveEvent::Meltdown(event))
        if !event.lab && event.phase() == crate::events::EventPhase::Reforming)
    {
        meltdown::render_reforming_face(frame, state, layout);
        return;
    }
    let palette = state.palette();
    let t = (state.phase_tick() as f32 / layout.room_ticks(REFORMING_TICKS) as f32).clamp(0.0, 1.0);
    let progress = t * t * (3.0 - 2.0 * t);
    // Falling's return draws the ink its pieces carry, which a reading that
    // changes on the way can fade from one glyph to another without a jump.
    let falling = match &state.active_event {
        Some(crate::events::ActiveEvent::Falling(event))
            if event.phase() == crate::events::EventPhase::Reforming =>
        {
            Some(event)
        }
        _ => None,
    };
    let suppress_lit = matches!(
        &state.active_event,
        Some(crate::events::ActiveEvent::Tanks(event)) if !event.with_digits()
    );
    for (index, segment) in state.segments().iter().enumerate() {
        let anchor = layout.segment_center(segment.id);
        for cell in segment.guides() {
            let brightness = if !suppress_lit
                && segment.representation == SegmentRepresentation::Anchored
                && segment.lit
                && segment.shape.contains(cell)
            {
                1.0
            } else {
                0.0
            };
            render_square(
                frame,
                layout.room_unit(),
                layout.cell_center(segment.id, cell),
                layout.pitch,
                0.0,
                brightness,
                palette,
            );
        }
        if let Some(event) = falling {
            if let Some((position, angle)) = event.segment_pose(segment, layout) {
                for (cell, ink) in event.return_ink(index) {
                    render_square(
                        frame,
                        layout.room_unit(),
                        position
                            + (layout.cell_center(segment.id, cell) - anchor).rotate_radians(angle),
                        layout.pitch,
                        angle,
                        ink,
                        palette,
                    );
                }
            }
            continue;
        }
        let (position, angle, previous, mix) = match segment.representation {
            SegmentRepresentation::Anchored | SegmentRepresentation::Disintegrated => continue,
            SegmentRepresentation::Rigid { position, angle } => {
                (position, angle, segment.shape, 0.0)
            }
            SegmentRepresentation::Reforming(reformation) => (
                reformation.position() + (anchor - reformation.position()) * progress,
                reformation.angle() * (1.0 - progress),
                reformation.from(),
                progress,
            ),
        };
        for cell in crate::fonts::CellMask(previous.0 | segment.shape.0).cells() {
            let brightness = f32::from(previous.contains(cell)) * (1.0 - mix)
                + f32::from(segment.lit && segment.shape.contains(cell)) * mix;
            if brightness > 0.0 {
                let center = layout.cell_center(segment.id, cell);
                render_square(
                    frame,
                    layout.room_unit(),
                    position + (center - anchor).rotate_radians(angle),
                    layout.pitch,
                    angle,
                    brightness,
                    palette,
                );
            }
        }
    }
    // The digits Tanks' shells have damaged, and the cells they knocked loose.
    if let Some(crate::events::ActiveEvent::Tanks(event)) = &state.active_event {
        for (center, side, angle) in event.face_cells() {
            render_square(
                frame,
                layout.room_unit(),
                center,
                side / 0.8,
                angle,
                1.0,
                palette,
            );
        }
        tanks::cracks(frame, event, layout, palette);
    }
}

pub(crate) fn colon_centers(layout: Layout) -> [Vec2; 2] {
    COLON_Y_UNITS.map(|y| {
        Vec2::new(
            layout.face_origin.x + (COLON_X_UNITS + 0.5) * layout.pitch,
            layout.face_origin.y + (y + 0.5) * layout.pitch,
        )
    })
}

fn render_colon(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    if let Some(crate::events::ActiveEvent::NewYear(event)) = &state.active_event
        && event.owns_face()
    {
        return;
    }
    let suppress_lit = matches!(
        &state.active_event,
        Some(crate::events::ActiveEvent::Tanks(event)) if !event.with_digits()
    );
    let palette = afterglow::colon_palette(state);
    for center in colon_centers(layout) {
        render_square(
            frame,
            layout.room_unit(),
            center,
            layout.pitch,
            0.0,
            f32::from(!suppress_lit && state.display().colon_lit),
            palette,
        );
    }
}

fn render_meridiem(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    if let Some(crate::events::ActiveEvent::NewYear(event)) = &state.active_event
        && event.owns_face()
    {
        return;
    }
    meridiem::render(frame, state, layout);
}

fn render_square(
    frame: &mut RenderFrame,
    unit: f32,
    center: Vec2,
    pitch: f32,
    angle: f32,
    brightness: f32,
    palette: DigitPalette,
) {
    let layer = if brightness > 0.0 {
        ACTIVE_CELL_LAYER
    } else {
        INACTIVE_CELL_LAYER
    };
    let color = if brightness > 0.0 {
        RenderColor {
            a: brightness,
            ..palette.fill
        }
    } else {
        palette.unlit
    };
    let stroke = (brightness > 0.0).then(|| {
        Stroke::new(
            RenderColor {
                a: brightness,
                ..palette.edge
            },
            (pitch * 0.045 / unit).max(0.8),
        )
    });
    let half = pitch * 0.4;
    let points = [
        Vec2::new(-half, -half),
        Vec2::new(half, -half),
        Vec2::new(half, half),
        Vec2::new(-half, half),
    ]
    .map(|offset| {
        let point = center + offset.rotate_radians(angle);
        RenderPoint::new(point.x, point.y)
    });
    if brightness > 0.0 {
        glow::quad(frame, points, color, None);
    }
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon {
            points: points.to_vec(),
            fill: Some(Fill::new(color)),
            stroke,
        }),
    );
}

fn rectangle(
    min: RenderPoint,
    max: RenderPoint,
    color: RenderColor,
    stroke: Option<Stroke>,
) -> RenderPrimitive {
    RenderPrimitive::Polygon(RenderPolygon {
        points: vec![
            min,
            RenderPoint::new(max.x, min.y),
            max,
            RenderPoint::new(min.x, max.y),
        ],
        fill: Some(Fill::new(color)),
        stroke,
    })
}

#[cfg(test)]
mod tests {
    use engine_common::{ClockTimeFormat, RenderPrimitive, Scenario};

    use super::*;
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario};

    /// Every crow of a visit draws itself, in member order, in the frame and
    /// in the shapes the plants' light meets: visits of none to four crows,
    /// and a visit of four as its first, middle and last crows leave (#370).
    #[test]
    fn every_crow_of_a_visit_draws_in_member_order() {
        // The frame lights the creatures it draws, so only their shapes and
        // their order are a crow's own.
        let creatures = |frame: &RenderFrame| -> Vec<Vec<RenderPoint>> {
            frame
                .layers
                .iter()
                .filter(|layer| layer.z == CREATURE_LAYER)
                .flat_map(|layer| &layer.primitives)
                .map(|primitive| match primitive {
                    RenderPrimitive::Polygon(polygon) => polygon.points.clone(),
                    other => panic!("a crow draws polygons: {other:?}"),
                })
                .collect()
        };
        let check = |state: &ClockState, members: &[u8]| {
            let layout = Layout::new(state.aspect_ratio());
            let crows: Vec<_> = state
                .crow_visit
                .iter()
                .flat_map(crate::crow::CrowVisit::crows)
                .collect();
            assert_eq!(
                state
                    .crow_states()
                    .iter()
                    .map(|crow| crow.member)
                    .collect::<Vec<_>>(),
                members
            );
            let draw_members = || {
                let mut frame = RenderFrame::default();
                for crow in &crows {
                    crow::render(&mut frame, crow, layout, 0.0);
                }
                frame
            };
            // Approved artwork can change the visible outline. Plant light
            // and damage still use the original shapes in the same order.
            let visible = creature_art::with_defaults(draw_members);
            assert_eq!(creatures(&visible).is_empty(), members.is_empty());
            assert_eq!(creatures(&render_frame(state)), creatures(&visible));
            assert_eq!(
                plant_actor_polygons(state),
                filled_polygons(draw_members(), CREATURE_LAYER)
            );
        };
        let tick = |state: &mut ClockState| {
            ClockScenario::step(state, &[], std::time::Duration::from_millis(16));
        };
        for size in 0..=crate::crow::MAX_CROWS {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: 5.0 / 3.0,
                    event_profile: engine_common::ClockEventProfile::Off,
                    ..ClockConfig::default()
                },
                7,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(12, 34, 0).unwrap(),
                )],
                std::time::Duration::ZERO,
            );
            assert!(size == 0 || state.preview_crows(size));
            for _ in 0..120 {
                tick(&mut state);
            }
            let mut members: Vec<u8> = (0..size as u8).collect();
            check(&state, &members);
            if size < crate::crow::MAX_CROWS {
                continue;
            }
            for member in [0, 2, 3] {
                state.crow_visit.as_mut().unwrap().send_home(member);
                tick(&mut state);
                members.retain(|other| usize::from(*other) != member);
                check(&state, &members);
            }
        }
    }

    /// The crows of a flock that have come down draw apart: no crow's shapes
    /// reach into another's, at layouts from tall to wide (#371).
    #[test]
    fn the_crows_of_a_flock_that_have_come_down_draw_apart() {
        let extent = |crow: &crate::crow::Crow, layout: Layout| {
            let mut frame = RenderFrame::default();
            crow::render(&mut frame, crow, layout, 0.0);
            let points: Vec<_> = frame
                .layers
                .iter()
                .flat_map(|layer| &layer.primitives)
                .flat_map(|primitive| match primitive {
                    RenderPrimitive::Polygon(polygon) => polygon.points.clone(),
                    other => panic!("a crow draws polygons: {other:?}"),
                })
                .collect();
            let fold = |pick: fn(f32, f32) -> f32, start: f32| {
                points
                    .iter()
                    .fold(RenderPoint::new(start, start), |at, point| {
                        RenderPoint::new(pick(at.x, point.x), pick(at.y, point.y))
                    })
            };
            (
                fold(f32::min, f32::INFINITY),
                fold(f32::max, -f32::INFINITY),
            )
        };
        let mut pairs = 0;
        for aspect_ratio in [0.6, 5.0 / 3.0, 2.4] {
            let layout = Layout::new(aspect_ratio);
            for seed in 0..4 {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        aspect_ratio,
                        event_profile: engine_common::ClockEventProfile::Off,
                        ..ClockConfig::default()
                    },
                    seed,
                );
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::set_reading(
                        ClockReading::new(12, 34, 0).unwrap(),
                    )],
                    std::time::Duration::ZERO,
                );
                assert!(state.preview_crows(crate::crow::MAX_CROWS));
                for _ in 0..17 * 60 {
                    ClockScenario::step(&mut state, &[], std::time::Duration::from_millis(16));
                    let drawn: Vec<_> = state
                        .crow_visit
                        .iter()
                        .flat_map(crate::crow::CrowVisit::crows)
                        .filter(|crow| {
                            matches!(
                                crow.phase,
                                crate::crow::Phase::Perched | crate::crow::Phase::Pecking
                            )
                        })
                        .map(|crow| extent(crow, layout))
                        .collect();
                    for (index, (low, high)) in drawn.iter().enumerate() {
                        for (other_low, other_high) in &drawn[index + 1..] {
                            pairs += 1;
                            assert!(
                                high.x <= other_low.x
                                    || other_high.x <= low.x
                                    || high.y <= other_low.y
                                    || other_high.y <= low.y,
                                "aspect={aspect_ratio} seed={seed}: {drawn:?}"
                            );
                        }
                    }
                }
            }
        }
        assert!(pairs > 0);
    }

    fn rendered_at(aspect_ratio: f32) -> RenderFrame {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio,
                time_format: ClockTimeFormat::TwentyFourHour,
                ..ClockConfig::default()
            },
            7,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 2).unwrap(),
            )],
            std::time::Duration::ZERO,
        );
        ClockScenario::render_frame(&state)
    }

    #[test]
    fn cells_remain_inside_landscape_and_portrait_cameras() {
        for aspect_ratio in [5.0 / 3.0, 16.0 / 9.0, 3.0 / 4.0] {
            let frame = rendered_at(aspect_ratio);
            let bounds = frame.camera.world_bounds(aspect_ratio);
            for polygon in frame.layers.iter().flat_map(|layer| &layer.primitives) {
                let RenderPrimitive::Polygon(polygon) = polygon else {
                    continue;
                };
                for point in &polygon.points {
                    assert!(point.x >= bounds.min.x - f32::EPSILON);
                    assert!(point.x <= bounds.max.x + f32::EPSILON);
                    assert!(point.y >= bounds.min.y - f32::EPSILON);
                    assert!(point.y <= bounds.max.y + f32::EPSILON);
                }
            }
        }
    }

    #[test]
    fn normal_face_has_a_small_bounded_primitive_count() {
        let frame = rendered_at(5.0 / 3.0);
        let primitive_count = frame
            .layers
            .iter()
            .map(|layer| layer.primitives.len())
            .sum::<usize>();
        // The face, wooden surround and lighting remain a bounded draw list.
        assert!(primitive_count < 600, "{primitive_count} primitives");
    }

    #[test]
    fn twelve_hour_meridiem_is_visible_to_both_render_backends() {
        for hour in [0, 12] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    time_format: ClockTimeFormat::TwelveHour,
                    ..ClockConfig::default()
                },
                0,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(hour, 0, 0).unwrap(),
                )],
                std::time::Duration::ZERO,
            );
            let frame = ClockScenario::render_frame(&state);
            let label = frame
                .layers
                .iter()
                .find(|layer| layer.z == LABEL_LAYER)
                .unwrap();
            assert!(!label.primitives.is_empty());
            assert!(
                label
                    .primitives
                    .iter()
                    .all(|primitive| matches!(primitive, RenderPrimitive::Polygon(_)))
            );
        }
    }
}
