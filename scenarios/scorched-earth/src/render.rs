use super::*;
use engine_common::{
    Fill, PolygonGeometry, PolygonGeometryHint, RenderCircle, RenderColor, RenderLine,
    RenderPolygon, RenderPrimitive, RenderText, Stroke, TextAnchor,
};
use engine_terrain::{ChunkGeometry, Terrain};
use std::{collections::BTreeMap, sync::Arc};

const TERRAIN_COLOR: RenderColor = RenderColor::rgb(0.38, 0.30, 0.20);
fn rock_color(material: MaterialId) -> RenderColor {
    use crate::response::seam::{BEDROCK, CLAY, SANDSTONE};
    match material {
        CLAY => RenderColor::rgb(0.73, 0.30, 0.23),
        SANDSTONE => RenderColor::rgb(0.72, 0.49, 0.28),
        BEDROCK => RenderColor::rgb(0.26, 0.34, 0.45),
        _ => TERRAIN_COLOR,
    }
}

const RIDGE_COLOR: RenderColor = RenderColor::rgb(0.10, 0.17, 0.21);

/// Bounded retained-geometry cache for Scorched Earth's terrain chunks and
/// distant background hills. Presentation-only; never read by simulation.
#[derive(Clone, Default)]
pub(super) struct TerrainArtCache {
    entries: BTreeMap<usize, CacheEntry>,
    ridge: Option<Arc<PolygonGeometry>>,
    clock: u64,
    bytes: usize,
}

#[derive(Clone)]
struct CacheEntry {
    _identity: Arc<()>,
    art: Arc<PolygonGeometry>,
    used: u64,
}

impl TerrainArtCache {
    fn ridge_geometry(&mut self) -> Option<Arc<PolygonGeometry>> {
        if let Some(geom) = &self.ridge {
            return Some(geom.clone());
        }
        let ridge = |x: f32| {
            Vec2::new(
                x,
                5.0 + 3.0 * libm::sinf(x * 0.16) + 2.0 * libm::cosf(x * 0.37),
            )
        };
        let polys: Vec<RenderPolygon> = (0..26)
            .map(|i| {
                let x = -65.0 + i as f32 * 5.0;
                RenderPolygon {
                    points: [
                        Vec2::new(x, -32.0),
                        Vec2::new(x + 5.0, -32.0),
                        ridge(x + 5.0),
                        ridge(x),
                    ]
                    .into_iter()
                    .map(point)
                    .collect(),
                    fill: Some(Fill::new(RIDGE_COLOR)),
                    stroke: None,
                }
            })
            .collect();
        let geom = Arc::new(PolygonGeometry::new(polys).ok()?);
        self.ridge = Some(geom.clone());
        Some(geom)
    }

    fn chunk_geometry(
        &mut self,
        terrain: &Terrain,
        chunk: &ChunkGeometry,
    ) -> Option<Arc<PolygonGeometry>> {
        const MAX_ENTRIES: usize = 256;
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        if chunk.rectangles.is_empty() && chunk.polygons.is_empty() {
            return None;
        }
        self.clock += 1;
        let key = Arc::as_ptr(chunk.identity()) as usize;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = self.clock;
            return Some(entry.art.clone());
        }
        let mut polys = Vec::with_capacity(chunk.rectangles.len() + chunk.polygons.len());
        for r in &chunk.rectangles {
            let center = r.local_center(terrain);
            let half = r.half_extents(terrain);
            polys.push(RenderPolygon {
                points: [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .into_iter()
                    .map(|(x, y)| point(center + Vec2::new(x * half.x, y * half.y)))
                    .collect(),
                fill: Some(Fill::new(rock_color(r.material))),
                stroke: None,
            });
        }
        for poly in &chunk.polygons {
            polys.push(RenderPolygon {
                points: poly.vertices.iter().copied().map(point).collect(),
                fill: Some(Fill::new(rock_color(poly.material))),
                stroke: None,
            });
        }
        let art = Arc::new(PolygonGeometry::new(polys).ok()?);
        let bytes = art.payload_bytes();
        if bytes > MAX_BYTES {
            return None;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_BYTES {
            let victim = *self.entries.iter().min_by_key(|(_, e)| e.used).unwrap().0;
            self.bytes -= self.entries.remove(&victim).unwrap().art.payload_bytes();
        }
        self.entries.insert(
            key,
            CacheEntry {
                _identity: chunk.identity().clone(),
                art: art.clone(),
                used: self.clock,
            },
        );
        self.bytes += bytes;
        Some(art)
    }
}

const INK: RenderColor = RenderColor::rgb(0.91, 0.94, 0.89);
mod evergreen;
mod grass_trial;
mod moon;
pub(super) use grass_trial::grass_button;
mod response;
pub(super) use response::response_button;
const TEAMS: [RenderColor; 2] = [
    RenderColor::rgb(0.38, 0.81, 0.67),
    RenderColor::rgb(0.96, 0.53, 0.31),
];
fn point(p: Vec2) -> RenderPoint {
    RenderPoint::new(p.x, p.y)
}
fn polygon(
    frame: &mut RenderFrame,
    layer: i32,
    vertices: impl IntoIterator<Item = Vec2>,
    color: RenderColor,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon {
            points: vertices.into_iter().map(point).collect(),
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}
fn rect(frame: &mut RenderFrame, layer: i32, low: Vec2, high: Vec2, color: RenderColor) {
    polygon(
        frame,
        layer,
        [
            low,
            Vec2::new(high.x, low.y),
            high,
            Vec2::new(low.x, high.y),
        ],
        color,
    );
}
fn text(
    frame: &mut RenderFrame,
    at: Vec2,
    value: impl Into<String>,
    size: f32,
    color: RenderColor,
) {
    frame.push_primitive(
        20,
        RenderPrimitive::Text(RenderText {
            position: point(at),
            text: value.into(),
            size,
            color,
            anchor: TextAnchor::Center,
        }),
    );
}
fn line(frame: &mut RenderFrame, a: Vec2, b: Vec2, color: RenderColor, width: f32) {
    frame.push_primitive(
        5,
        RenderPrimitive::Line(RenderLine::new(
            point(a),
            point(b),
            Stroke::new(color, width),
        )),
    );
}
fn circle(frame: &mut RenderFrame, at: Vec2, radius: f32, color: RenderColor) {
    frame.push_primitive(
        6,
        RenderPrimitive::Circle(RenderCircle {
            center: point(at),
            radius,
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}
fn button_center(index: usize) -> Vec2 {
    if index == 19 {
        Vec2::new(41.25, 19.0)
    } else if index >= 16 {
        let slot = if index == 20 { 4 } else { index - 16 };
        Vec2::new(slot as f32 * 20.0 - 40.0, -30.0)
    } else if index >= 11 {
        Vec2::new((index as f32 - 13.5) * 16.5, 19.0)
    } else {
        Vec2::new((index as f32 - 5.0) * 8.5, -26.0)
    }
}
fn button_width(index: usize) -> f32 {
    if index >= 11 { 8.0 } else { 4.0 }
}
pub(super) fn button_at(at: Vec2) -> Option<Command> {
    Command::ALL
        .into_iter()
        .take_while(|c| *c != Command::Mud)
        .enumerate()
        .find_map(|(i, c)| {
            let d = at - button_center(i);
            (d.x.abs() <= button_width(i) && d.y.abs() <= 1.8).then_some(c)
        })
}

impl ScorchedState {
    /// Fit both tanks and the controls, keeping label backgrounds in step
    /// with the client's fixed-size text even in a narrow window.
    pub fn render_view(&self, width: f32, height: f32) -> RenderFrame {
        self.render_with_pilots(width, height, [None; 2])
    }

    /// Pilot names are presentation only. They never overwrite human seat labels.
    pub fn render_with_pilots(
        &self,
        width: f32,
        height: f32,
        names: [Option<&str>; 2],
    ) -> RenderFrame {
        let mut camera = self.camera();
        let field_width = if self.response.is_some() { 51. } else { 100. };
        camera.height = camera.height.max(field_width * height / width.max(1.));
        frame(self, camera, camera.height / height.max(1.), names)
    }
}

fn frame(
    state: &ScorchedState,
    camera: Camera2,
    pixel: f32,
    names: [Option<&str>; 2],
) -> RenderFrame {
    let mut frame = RenderFrame::new(camera);
    rect(
        &mut frame,
        -30,
        Vec2::new(-1000.0, -1000.0),
        Vec2::new(1000.0, 1000.0),
        RenderColor::rgb(0.055, 0.085, 0.12),
    );
    // Distant hills are presentation only. Foreground material below is drawn
    // from the same interpolated geometry that supplies collision shapes.
    // The raster backend requires convex polygons: emit one trapezoid per ridge segment.
    let mut art_cache = state.duel.terrain_art.borrow_mut();
    if let Some((turn, _)) = state.moon_view() {
        moon::sky(&mut frame, turn);
    } else {
        let ridge_first = frame
            .layers
            .iter()
            .find(|l| l.z == -25)
            .map_or(0, |l| l.primitives.len());
        let ridge = |x: f32| {
            Vec2::new(
                x,
                5.0 + 3.0 * libm::sinf(x * 0.16) + 2.0 * libm::cosf(x * 0.37),
            )
        };
        for i in 0..26 {
            let x = -65.0 + i as f32 * 5.0;
            polygon(
                &mut frame,
                -25,
                [
                    Vec2::new(x, -32.0),
                    Vec2::new(x + 5.0, -32.0),
                    ridge(x + 5.0),
                    ridge(x),
                ],
                RIDGE_COLOR,
            );
        }
        if let Some(geometry) = art_cache.ridge_geometry()
            && let Some(layer) = frame.layers.iter().position(|l| l.z == -25)
        {
            frame.geometry_hints.push(PolygonGeometryHint {
                layer,
                first: ridge_first,
                geometry,
                position: RenderPoint::ZERO,
                angle: 0.0,
            });
        }
    }
    for body in &state.terrain {
        let motion = state.physics.motion(body.assembly.body()).unwrap();
        if state.response.is_some() {
            response::cracks(&mut frame, &body.terrain, motion.position, motion.angle);
        }
        for chunk in body.geometry.chunks() {
            if chunk.rectangles.is_empty() && chunk.polygons.is_empty() {
                continue;
            }
            let first = frame
                .layers
                .iter()
                .find(|l| l.z == -5)
                .map_or(0, |l| l.primitives.len());
            for r in &chunk.rectangles {
                let center = r.local_center(&body.terrain);
                let half = r.half_extents(&body.terrain);
                polygon(
                    &mut frame,
                    -5,
                    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
                        motion.position
                            + (center + Vec2::new(x * half.x, y * half.y))
                                .rotate_radians(motion.angle)
                    }),
                    rock_color(r.material),
                );
            }
            for poly in &chunk.polygons {
                polygon(
                    &mut frame,
                    -5,
                    poly.vertices
                        .iter()
                        .map(|p| motion.position + p.rotate_radians(motion.angle)),
                    rock_color(poly.material),
                );
            }
            if let Some(geometry) = art_cache.chunk_geometry(&body.terrain, chunk)
                && let Some(layer) = frame.layers.iter().position(|l| l.z == -5)
            {
                frame.geometry_hints.push(PolygonGeometryHint {
                    layer,
                    first,
                    geometry,
                    position: point(motion.position),
                    angle: motion.angle,
                });
            }
        }
    }
    drop(art_cache);
    if let Some(trial) = &state.response {
        response::dust(&mut frame, state, trial);
        if let Some(water) = state.water() {
            response::water(&mut frame, water);
        }
    }
    // Draw the canopy before the tanks and shot trails on shared layers.
    let grove = state.grass().and_then(|g| g.grove.as_ref());
    if let Some(grove) = grove {
        evergreen::trees(&mut frame, &state.physics, grove);
    }
    for grain in state.loose.iter() {
        let m = state.physics.motion(grain.body()).unwrap();
        let color = if grain.cell().material == DIRT {
            RenderColor::rgb(0.77, 0.59, 0.34)
        } else {
            rock_color(grain.cell().material)
        };
        if let Some(vertices) = grain.shape().vertices(grain.radius()) {
            polygon(
                &mut frame,
                2,
                vertices
                    .into_iter()
                    .map(|p| m.position + p.rotate_radians(m.angle)),
                color,
            );
        } else {
            circle(&mut frame, m.position, grain.radius(), color);
        }
    }
    if let Some(course) = state.config.course {
        let finish = Vec2::new(course.finish_x(), course.floor(course.finish_x()) + 0.3);
        line(&mut frame, finish, finish + Vec2::Y * 5.0, TEAMS[0], 1.5);
        text(
            &mut frame,
            finish + Vec2::new(0.0, 6.0),
            "FINISH",
            10.0,
            TEAMS[0],
        );
    }
    for (i, tank) in state.tanks.iter().enumerate() {
        let m = state.physics.motion(tank.body).unwrap();
        let Barrel { pivot, muzzle } = state.barrel(i);
        let color = if tank.health > 0.0 {
            TEAMS[i]
        } else {
            RenderColor::rgb(0.24, 0.25, 0.26)
        };
        let spec = suspension::spec(state.config.wheel_tuning);
        let snapshot = state.running_gear[i].snapshot(&state.physics).unwrap();
        engine_core::tank::Drawing {
            center: m.position,
            angle: m.angle,
            half_extents: Vec2::new(spec.chassis_half_width, spec.chassis_half_height),
            wheels: snapshot.wheels.map(|w| (w.position, w.angle)),
            wheel_radius: spec.wheel_radius,
            barrel: [pivot, muzzle],
            frame_integrity: tank.frame.integrity(),
            color,
        }
        .draw(&mut frame, 4);
        if state.response.is_some() {
            if state.arena().is_none() {
                response::marker(&mut frame, state, i, m.position, color);
            }
            continue;
        }
        let label = if (state.config.course.is_some() && i == 1)
            || (state.grass_experiment().is_some() && i != state.selected)
        {
            "PARKED"
        } else if state.external_seats[i].is_some() {
            "NN"
        } else if state.is_cpu_controlled(i) {
            "CPU"
        } else if let Some(custom) = state.duel.seat_labels[i].as_deref() {
            custom
        } else if state.config.two_player {
            if i == 0 { "P1" } else { "P2" }
        } else {
            "YOU"
        };
        let at = m.position
            + if state.config.roof && m.position.y > 10.0 {
                Vec2::new(-5.0, 1.0)
            } else {
                Vec2::Y * 4.5
            };
        let health = format!("{label} · {:.0}", tank.health);
        if grove.is_some_and(|g| !g.trees.is_empty()) {
            // Keep the team color legible over needles and broken wood.
            // Shells and their trails still draw above the backing.
            let half = Vec2::new(health.chars().count() as f32 * 3.6 + 4., 8.) * pixel;
            rect(
                &mut frame,
                4,
                at - half,
                at + half,
                RenderColor::rgba(0.03, 0.06, 0.09, 0.88),
            );
        }
        text(&mut frame, at, health, 12.0, color);
        if let Some(name) = names[i].filter(|_| state.external_seats[i].is_some()) {
            let caption = at + Vec2::Y * (15. * pixel);
            let half = Vec2::new(name.chars().count() as f32 * 3.2 + 4., 7.) * pixel;
            rect(
                &mut frame,
                4,
                caption - half,
                caption + half,
                RenderColor::rgba(0.03, 0.06, 0.09, 0.88),
            );
            text(&mut frame, caption, name, 10., color);
        } else if state.fighting() && state.calibrated_cpu(i) && state.is_cpu_controlled(i) {
            text(
                &mut frame,
                m.position + Vec2::Y * 6.5,
                state.bots[i].mode,
                10.0,
                color,
            );
        }
    }
    for shell in &state.shells {
        // In the trial the visible edge is the contact radius. The streak
        // shortens as a shell gives up speed to a cloud of grains.
        let (tail, radius) = if state.response.is_some() {
            (shell.velocity * (3. * DT), cannon::ROUND_RADIUS)
        } else {
            (shell.velocity.normalized() * 1.4, 0.19)
        };
        line(
            &mut frame,
            shell.position - tail,
            shell.position,
            TEAMS[shell.owner],
            1.6,
        );
        circle(&mut frame, shell.position, radius, INK);
    }
    for (position, tick) in &state.flashes {
        let t = (state.tick - tick) as f32 / 22.0;
        frame.push_primitive(
            8,
            RenderPrimitive::Circle(RenderCircle {
                center: point(*position),
                radius: 0.5 + t * BLAST_RADIUS,
                fill: None,
                stroke: Some(Stroke::new(
                    RenderColor::rgba(1.0, 0.78, 0.35, 1.0 - t),
                    2.0,
                )),
            }),
        );
    }
    if let Some(grass) = state.grass() {
        let plants = grass.observe();
        grass_trial::shoots(&mut frame, state, grass, &plants);
        if state.grass_experiment().is_some() {
            grass_trial::panels(&mut frame, state, grass, &plants);
            return frame;
        }
    }
    if let Some(trial) = &state.response {
        moon::project(&mut frame, state);
        response::panel(&mut frame, state, trial);
        return frame;
    }
    text(
        &mut frame,
        Vec2::new(0.0, 28.0),
        if grove.is_some() {
            "SCORCHED EARTH   /   PINES"
        } else {
            "SCORCHED EARTH"
        },
        24.0,
        INK,
    );
    let tank = state.tanks[state.selected];
    let shape = if state.config.shape == GrainShape::Round {
        "Round"
    } else {
        "Angular"
    };
    text(
        &mut frame,
        Vec2::new(0.0, 24.0),
        if state.config.course.is_some() {
            format!(
                "Driving course · {} dirt · physics {}",
                shape,
                state.config.cohesion.label()
            )
        } else if state.config.two_player && !state.config.demo {
            let t1 = state.tanks[0];
            let t2 = state.tanks[1];
            format!(
                "P1 {:.0}°/{:.0} · P2 {:.0}°/{:.0} · {} · collapse {}",
                t1.elevation.to_degrees(),
                t1.speed,
                t2.elevation.to_degrees(),
                t2.speed,
                shape,
                if state.config.slumping { "ON" } else { "off" }
            )
        } else {
            format!(
                "Tank {} · {:.0}° · power {:.0} · {} · collapse {}",
                state.selected + 1,
                tank.elevation.to_degrees(),
                tank.speed,
                shape,
                if state.config.slumping { "ON" } else { "off" }
            )
        },
        15.0,
        TEAMS[state.selected],
    );
    let course_snapshot = state
        .config
        .course
        .map(|_| driving_lab::snapshot(state, 0, 1.0));
    let course_goal = state.course_decision.as_ref().filter(|_| {
        state.config.course.is_some()
            && state.config.course_goal_driving
            && state.config.cpu_driving
            && state.config.demo
    });
    let result = if let (Some(course), Some(drive)) = (state.config.course, &course_snapshot) {
        format!(
            "{} · {:.1} / {:.1} units · {}{}",
            course.description(),
            drive.position[0] - course::START_X,
            course.finish_x() - course::START_X,
            if drive.position[0] >= course.finish_x() {
                "FINISHED"
            } else {
                drive.driving.mode
            },
            course_goal.map_or(String::new(), |g| format!(" · retries {}/2", g.retries)),
        )
    } else if state.config.roof {
        let d = state.cohesion_diagnostics();
        format!(
            "Roof · {} shots · {} roof cracks · {} ledge breaks · {} clump breaks",
            state.shots,
            d.roof_failures,
            d.failures - d.roof_failures,
            state.impact_diagnostics().failures
        )
    } else if state.config.hillside {
        format!(
            "Hillside · {} shots · {} bank breaks · {} clump breaks",
            state.shots,
            state.cohesion_diagnostics().failures,
            state.impact_diagnostics().failures
        )
    } else if let Some(height) = state.config.drop_height {
        let d = state.impact_diagnostics();
        if state.tick <= 120 {
            format!(
                "{} drop in {:.1}s · same clump, no added kick",
                height.label(),
                (120 - state.tick) as f32 / 60.0
            )
        } else if d.failures > 0 {
            format!(
                "Impact chipped {} cells · Reset to replay",
                d.released_cells
            )
        } else if d.capacity_denials > 0 {
            "Impact retained: not enough loose-dirt capacity".into()
        } else {
            "Clump intact · compare low / high drop and weak / strong dirt".into()
        }
    } else if state.config.undercut {
        let d = state.cohesion_diagnostics();
        if state.tick <= 120 {
            format!(
                "Bank test: support cut in {:.1}s · identical cut at every strength",
                (120 - state.tick) as f32 / 60.0
            )
        } else if state.rejected_blasts > 0 {
            "Support cut refused: not enough loose-dirt capacity".into()
        } else if d.failures > 0 {
            format!(
                "Root broke · {} cells released · {} chipped on impact",
                d.released_cells,
                state.impact_diagnostics().released_cells
            )
        } else if d.held_checks > 0 {
            "Bank holds after the cut · switch strength to compare".into()
        } else if state.config.cohesion == BankStrength::Off {
            "Support removed · bank strength is off".into()
        } else {
            "Support removed · watching the ledge".into()
        }
    } else if state.config.bombardment_seconds > 0 {
        let elapsed = state.tick / u64::from(FIXED_HZ);
        let duration = u64::from(state.config.bombardment_seconds);
        if elapsed < duration {
            format!(
                "Barrage: {}s remaining · {} bank cells released",
                duration - elapsed,
                state.slumping_diagnostics().released_cells
            )
        } else {
            format!(
                "Rest: {}s · {} bank cells released · {} pending checks",
                elapsed - duration,
                state.slumping_diagnostics().released_cells,
                state.slumping_diagnostics().pending
            )
        }
    } else if let Some(winner) = state.winner() {
        format!("Tank {} wins — Reset to replay the same hills", winner + 1)
    } else if !state.fighting() {
        "Both tanks destroyed — Reset to replay".into()
    } else {
        state.status.into()
    };
    rect(
        &mut frame,
        15,
        Vec2::new(-1000.0, -1000.0),
        Vec2::new(100.0, -18.0),
        RenderColor::rgb(0.055, 0.085, 0.12),
    );
    text(&mut frame, Vec2::new(0.0, -19.6), result, 13.0, INK);
    let (events, event_label, rejections) = if state.config.drop_height.is_some() {
        let d = state.impact_diagnostics();
        (
            d.failures,
            "clump breaks",
            d.capacity_denials + d.fragment_denials,
        )
    } else {
        (state.impacts, "impacts", state.rejected_blasts)
    };
    text(
        &mut frame,
        Vec2::new(0.0, -22.3),
        if let Some(drive) = &course_snapshot {
            format!(
                "Support {} · route {}{}{}",
                if drive.supported { "yes" } else { "no" },
                drive.ground.reason.unwrap_or("clear"),
                drive.suspension_lengths.map_or(String::new(), |v| format!(
                    " · springs {:.2} / {:.2}",
                    v[0], v[1]
                )),
                course_goal.map_or(String::new(), |g| format!(
                    " · speed {:.1}/{:.1}",
                    g.actual_speed, g.desired_speed
                )),
            )
        } else if let Some(grove) = grove {
            let grips = grove.trees.iter().map(|p| p.anchors.len()).sum::<usize>();
            let breaks = grove.trees.iter().map(|p| p.breaks()).sum::<u64>();
            format!(
                "Pines {}  ·  Root grips {grips}  ·  Wood hits {}  ·  Breaks {breaks}  ·  Loose {}",
                grove.trees.len(),
                grove.wood_hits,
                state.loose_cells()
            )
        } else {
            format!(
                "{} / {} loose  ·  {} returned  ·  {} {}  ·  {} capacity rejections",
                state.loose_cells(),
                state.config.max_grains,
                state.deposited_cells(),
                events,
                event_label,
                rejections
            )
        },
        12.0,
        INK,
    );
    for (i, label) in [
        "Angle −",
        "Angle +",
        "Power −",
        "Power +",
        "FIRE",
        "Tank",
        if state.config.demo { "Demo ON" } else { "Demo" },
        "Dirt",
        "Reset",
        if state.config.hillside || state.config.roof {
            "Physics"
        } else if state.config.undercut || state.config.drop_height.is_some() {
            "Strength"
        } else {
            "Collapse"
        },
        if let Some(course) = state.config.course {
            course.next().map_or("Duel", DrivingCourse::label)
        } else if state.config.roof {
            "Course"
        } else if state.config.hillside {
            "Roof"
        } else if state.config.drop_height == Some(DropHeight::High) {
            "Hillside"
        } else if state.config.drop_height == Some(DropHeight::Low) {
            "High drop"
        } else if state.config.undercut {
            "Low drop"
        } else if state.config.bombardment_seconds > 0 {
            "Bank test"
        } else {
            "Barrage"
        },
        if state.config.undercut
            || state.config.drop_height.is_some()
            || state.config.hillside
            || state.config.roof
        {
            "Bank test"
        } else {
            "Hills"
        },
        if !state.config.undercut
            && state.config.drop_height.is_none()
            && (state.config.slumping != (state.config.cohesion != BankStrength::Off)
                || (state.config.cohesion != BankStrength::Off && !state.config.breakup))
        {
            "Physics: custom"
        } else {
            match (
                state.config.undercut || state.config.drop_height.is_some(),
                state.config.cohesion,
            ) {
                (true, BankStrength::Off) => "Strength: off",
                (true, BankStrength::Weak) => "Strength: weak",
                (true, BankStrength::Strong) => "Strength: strong",
                (false, BankStrength::Off) => "Physics: off",
                (false, BankStrength::Weak) => "Physics: weak",
                (false, BankStrength::Strong) => "Physics: strong",
            }
        },
        match state.config.drop_height {
            None => "Drop test",
            Some(DropHeight::Low) => "Drop: low",
            Some(DropHeight::High) => "Drop: high",
        },
        "Hillside",
        "Roof",
        "Drive left",
        "Drive right",
        if state.config.cpu_driving {
            if state.config.course.is_some() {
                if state.config.course_goal_driving {
                    "Goal driver"
                } else {
                    "Range driver"
                }
            } else {
                "CPU drive ON"
            }
        } else {
            "CPU stationary"
        },
        match state.config.course {
            None => "Drive course",
            Some(DrivingCourse::Flat) => "Course: flat",
            Some(DrivingCourse::Step) => "Course: step",
            Some(DrivingCourse::Slope) => "Course: slope",
            Some(DrivingCourse::Trench) => "Course: trench",
            Some(DrivingCourse::Rubble) => "Course: rubble",
        },
        state.pilot_label(),
    ]
    .into_iter()
    .enumerate()
    {
        let center = button_center(i);
        rect(
            &mut frame,
            18,
            center - Vec2::new(button_width(i), 1.8),
            center + Vec2::new(button_width(i), 1.8),
            if i == 4
                || (i == 9 && state.config.slumping)
                || (i == 10 && state.config.bombardment_seconds > 0)
                || (i == 11 && state.config.undercut)
                || (i == 12 && state.config.cohesion != BankStrength::Off)
                || (i == 13 && state.config.drop_height.is_some())
                || (i == 14 && state.config.hillside)
                || (i == 15 && state.config.roof)
                || (i == 18 && state.config.cpu_driving)
                || (i == 19 && state.config.course.is_some())
                || (i == 20
                    && (state.pilots_enabled() || state.config.cpu_policy[0] != CpuPolicy::Sweep))
            {
                RenderColor::rgb(0.28, 0.36, 0.27)
            } else {
                RenderColor::rgb(0.14, 0.21, 0.25)
            },
        );
        text(&mut frame, center - Vec2::Y * 0.4, label, 11.0, INK);
    }
    text(
        &mut frame,
        Vec2::new(0.0, if state.config.roof { 21.8 } else { 14.5 }),
        if state.config.course.is_some() {
            "Drive to the flag · V: CPU / manual · J: next course · R: reset · Firing disabled"
        } else if state.config.roof {
            "Demo: one shot under the roof · East: physics · North: dirt · Reset: replay"
        } else if state.config.hillside {
            "Fire at the bank · Demo: three shots · East: physics · North: dirt"
        } else if state.config.undercut || state.config.drop_height.is_some() {
            "Picade: East strength · North dirt · Left shoulder next test"
        } else {
            "A/D or left stick drive · Arrows aim/power · Picade: hold Tank + joystick to drive"
        },
        11.0,
        INK,
    );
    if state.config.undercut && state.tick <= 120 {
        let color = RenderColor::rgb(0.96, 0.65, 0.28);
        for (a, b) in [
            (Vec2::new(3.5, -7.5), Vec2::new(6.5, -7.5)),
            (Vec2::new(6.5, -7.5), Vec2::new(6.5, 3.5)),
            (Vec2::new(6.5, 3.5), Vec2::new(3.5, 3.5)),
            (Vec2::new(3.5, 3.5), Vec2::new(3.5, -7.5)),
        ] {
            line(&mut frame, a, b, color, 1.5);
        }
    }
    frame
}
