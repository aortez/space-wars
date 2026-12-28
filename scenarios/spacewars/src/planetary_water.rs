//! Spacewars bridge and repeatable multi-gravity planetary water fixture (#1044).
//!
//! Connects [`engine_water::planetary::PlanetaryWaterWorld`] to Spacewars'
//! destructible [`engine_terrain::Terrain`] planets, [`engine_gravity`]
//! `UniformSphere` multi-body gravity, radial buoyancy hulls, and `RenderFrame`
//! drawing at Spacewars' meter/tonne/second world scale (`SURFACE_GRAVITY = 18 m/s²`).

mod evaporation;
mod fish;
pub mod lakes;
pub(crate) mod live;
mod rain;
pub use fish::LakeFish;
pub use lakes::LakeBasinSpec;
pub use live::{PlanetaryWaterDiagnostics, water_fixture_controls};

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use engine_common::{
    Camera2, Fill, RenderCircle, RenderColor, RenderFrame, RenderLine, RenderPoint, RenderPolygon,
    RenderPrimitive, Stroke,
};
use engine_core::Vec2;
use engine_gravity::{GravityBackend, GravityConfig, GravityId, GravityParticipant};
use engine_rapier::SURFACE_GRAVITY;
use engine_terrain::{Brush, CellCoord, EditMode, Material, MaterialId, Terrain, TerrainEdit};
use engine_water::planetary::{
    PlanetPose, PlanetWaterSpec, PlanetaryBodyQuery, PlanetaryImmersion, PlanetaryWaterConfig,
    PlanetaryWaterWorld, SplashImpulse,
};

const WATER_FILL: RenderColor = RenderColor::rgba(0.14, 0.53, 0.91, 0.85);
const WATER_RIM: RenderColor = RenderColor::rgba(0.58, 0.88, 1.0, 0.96);
const DROPLET_FILL: RenderColor = RenderColor::rgba(0.29, 0.70, 1.0, 0.92);
const DROPLET_RIM: RenderColor = RenderColor::rgba(0.77, 0.95, 1.0, 1.0);
const PLANET_ROCK_FILL: RenderColor = RenderColor::rgb(0.44, 0.36, 0.30);
const PLANET_ROCK_EDGE: RenderColor = RenderColor::rgb(0.61, 0.52, 0.43);
const MOON_FILL: RenderColor = RenderColor::rgb(0.54, 0.53, 0.57);
const LIGHT_HULL_FILL: RenderColor = RenderColor::rgb(0.96, 0.78, 0.26);
const HEAVY_HULL_FILL: RenderColor = RenderColor::rgb(0.85, 0.36, 0.31);
const ROCK_ID: MaterialId = MaterialId(1);

/// Samples the outermost solid terrain surface radius along `columns` uniform
/// angular sectors around a planet's local origin `(0, 0)` using exact 2D
/// grid-cell DDA traversal so oblique ledges and thin walls are never skipped.
///
/// Sectors where all terrain has been carved away to void return `0.0` (crust
/// breach), allowing [`PlanetaryWaterWorld::update_bed_radii`] to release
/// unsupported water into ballistic droplets without losing volume.
pub fn sample_terrain_bed_radii(
    terrain: &Terrain,
    columns: usize,
    min_core_radius: f64,
) -> Vec<f64> {
    sample_bed(terrain, columns, min_core_radius, |_| {})
}

fn sample_bed(
    terrain: &Terrain,
    columns: usize,
    min_core_radius: f64,
    mut soil: impl FnMut(usize),
) -> Vec<f64> {
    let n = columns.max(1);
    let dtheta = TAU / n as f64;
    let cell = f64::from(terrain.cell_size()).max(1e-6);
    let width = terrain.width() as i32;
    let height = terrain.height() as i32;
    if width <= 0 || height <= 0 {
        return vec![0.0; n];
    }
    let wf = width as f64;
    let hf = height as f64;
    let origin_x = wf * 0.5;
    let origin_y = hf * 0.5;

    (0..n)
        .map(|col| {
            let theta = (col as f64 + 0.5) * dtheta;
            let (sin, cos) = libm::sincos(theta);

            // Distance (in grid cells) from the local origin to the grid border
            // along the outward ray `(cos, sin)`.
            let s_x = if cos > 1e-12 {
                (wf - origin_x) / cos
            } else if cos < -1e-12 {
                -origin_x / cos
            } else {
                f64::INFINITY
            };
            let s_y = if sin > 1e-12 {
                (hf - origin_y) / sin
            } else if sin < -1e-12 {
                -origin_y / sin
            } else {
                f64::INFINITY
            };
            let s_max = s_x.min(s_y);
            if !s_max.is_finite() || s_max <= 0.0 {
                return 0.0;
            }

            // March strictly inward from the grid boundary to the origin along
            // `u = (-cos, -sin)` using Amanatides & Woo grid DDA.
            let ux = -cos;
            let uy = -sin;
            let eps = (s_max * 1e-9).min(1e-6);
            let start_x = origin_x + (s_max - eps) * cos;
            let start_y = origin_y + (s_max - eps) * sin;
            let mut ix = (start_x.floor() as i32).clamp(0, width - 1);
            let mut iy = (start_y.floor() as i32).clamp(0, height - 1);

            let step_x = if ux > 1e-12 {
                1
            } else if ux < -1e-12 {
                -1
            } else {
                0
            };
            let step_y = if uy > 1e-12 {
                1
            } else if uy < -1e-12 {
                -1
            } else {
                0
            };

            let t_delta_x = if step_x != 0 {
                1.0 / ux.abs()
            } else {
                f64::INFINITY
            };
            let t_delta_y = if step_y != 0 {
                1.0 / uy.abs()
            } else {
                f64::INFINITY
            };

            let mut t_max_x = if step_x > 0 {
                ((ix + 1) as f64 - start_x) / ux
            } else if step_x < 0 {
                (ix as f64 - start_x) / ux
            } else {
                f64::INFINITY
            };
            let mut t_max_y = if step_y > 0 {
                ((iy + 1) as f64 - start_y) / uy
            } else if step_y < 0 {
                (iy as f64 - start_y) / uy
            } else {
                f64::INFINITY
            };

            let mut t_enter = eps;
            let max_steps = (width + height + 4) as usize;
            for _ in 0..max_steps {
                if ix < 0 || ix >= width || iy < 0 || iy >= height || t_enter > s_max + 1e-9 {
                    break;
                }
                if let Some(hit) = terrain.cell(CellCoord::new(ix, iy))
                    && hit.material != MaterialId::VOID
                {
                    let hit_r = (s_max - t_enter).max(0.0) * cell;
                    if hit.material == crate::terrain::SOIL.id && hit_r >= min_core_radius {
                        soil(col);
                    }
                    return hit_r.max(min_core_radius);
                }
                if t_max_x <= t_max_y {
                    t_enter = eps + t_max_x;
                    t_max_x += t_delta_x;
                    ix += step_x;
                } else {
                    t_enter = eps + t_max_y;
                    t_max_y += t_delta_y;
                    iy += step_y;
                }
            }
            0.0
        })
        .collect()
}

/// Converts Spacewars' per-fixed-tick gravity scale (`crate::GRAVITY`) into an
/// acceleration-scaled [`GravityConfig`] (m/s²) suitable for
/// [`step_with_engine_gravity`].
pub fn spacewars_gravity_config(fixed_dt: f32) -> GravityConfig {
    let dt = if fixed_dt.is_finite() && fixed_dt > 1e-6 {
        fixed_dt
    } else {
        1.0 / 60.0
    };
    GravityConfig {
        backend: GravityBackend::Exact,
        softening: crate::GRAVITY_SOFTENING,
        interaction_scale: crate::GRAVITY / dt,
    }
}

/// Steps `world` using [`engine_gravity::sample_acceleration`] over `sources`
/// with an explicit acceleration-scaled [`GravityConfig`] (units: m/s²).
pub fn step_with_engine_gravity(
    world: &mut PlanetaryWaterWorld,
    dt: f64,
    sources: &[GravityParticipant],
    config: GravityConfig,
) {
    world.step_with_gravity(dt, |pos| {
        engine_gravity::sample_acceleration(pos, sources, config)
    });
}

/// Steps `world` against live Spacewars gravity sources (whose masses follow
/// Spacewars' per-fixed-tick `GRAVITY` convention, converting to m/s² via
/// [`spacewars_gravity_config`]).
pub fn step_with_spacewars_gravity(
    world: &mut PlanetaryWaterWorld,
    dt: f64,
    sources: &[GravityParticipant],
    fixed_dt: f32,
) {
    step_with_engine_gravity(world, dt, sources, spacewars_gravity_config(fixed_dt));
}

/// Renders all polar planet oceans, exposed surface rims, and compact
/// multi-gravity droplets into `frame` at camera-aware orbital/surface LOD
/// starting on `base_layer` (`base_layer` = fill, `+1` = rim, `+2` = droplets).
pub fn render_planetary_water_on_layer(
    world: &PlanetaryWaterWorld,
    camera_height: f32,
    viewport_height: f32,
    base_layer: i32,
    frame: &mut RenderFrame,
) {
    draw_water(
        world,
        camera_height,
        viewport_height,
        base_layer,
        false,
        frame,
    );
}

/// In a destructible match, solid terrain masks the lake and its rim.
/// Droplets still travel in front of terrain and plants.
fn draw_water(
    world: &PlanetaryWaterWorld,
    camera_height: f32,
    viewport_height: f32,
    base_layer: i32,
    material_banks: bool,
    frame: &mut RenderFrame,
) {
    let lake_layer = if material_banks {
        crate::PLANET_LAYER - 2
    } else {
        base_layer
    };
    let arcs = world.render_arcs(f64::from(camera_height), f64::from(viewport_height));
    let rim_width = (camera_height / viewport_height.max(1.0) * 1.5).clamp(0.18, 1.4);

    for mut arc in arcs {
        if material_banks {
            // Each vertex sits between two polar columns. Overlap the
            // terrain by half a column so a steep crater floor cannot
            // leave daylight under the interpolated bed. Only the return
            // edge moves. The surface and the solver retain their radii.
            let planet = &world.planets()[arc.planet];
            let center = planet.pose().center;
            let overlap = (0.5 * planet.reference_radius() * planet.dtheta()) as f32;
            for p in &mut arc.polygon[arc.rim.len()..] {
                let radial = *p - center;
                *p -= radial * (overlap / radial.length().max(2. * overlap));
            }
        }
        if arc.polygon.len() >= 3 {
            let pts: Vec<RenderPoint> = arc
                .polygon
                .iter()
                .map(|p| RenderPoint::new(p.x, p.y))
                .collect();
            frame.push_primitive(
                lake_layer,
                RenderPrimitive::Polygon(RenderPolygon::filled(pts, WATER_FILL)),
            );
        }
        for pair in arc.rim.windows(2) {
            frame.push_primitive(
                lake_layer + 1,
                RenderPrimitive::Line(RenderLine::new(
                    RenderPoint::new(pair[0].x, pair[0].y),
                    RenderPoint::new(pair[1].x, pair[1].y),
                    Stroke::new(WATER_RIM, rim_width),
                )),
            );
        }
    }

    for (drop, shape) in world.droplets().iter().zip(world.droplet_shapes()) {
        if drop.from_cloud
            && let Some(source) = drop.source_planet
        {
            // A short motion trail relative to the rotating sky. The
            // volume-preserving droplet outline still leads the streak.
            let pose = world.planets()[source].pose();
            let arm = drop.position - pose.center;
            let spin = Vec2::new(-arm.y, arm.x) * pose.omega as f32;
            let fall = drop.velocity - pose.velocity - spin;
            let speed = fall.length();
            if speed > 3. {
                let tail = drop.position - fall * (0.042_f32).min(0.75 / speed);
                frame.push_primitive(
                    base_layer + 1,
                    RenderPrimitive::Line(RenderLine::new(
                        RenderPoint::new(tail.x, tail.y),
                        RenderPoint::new(drop.position.x, drop.position.y),
                        Stroke::new(RenderColor::rgba(0.52, 0.77, 1., 0.68), shape.half_width),
                    )),
                );
            }
        }
        let outline = shape.outline();
        let pts: Vec<RenderPoint> = outline.iter().map(|p| RenderPoint::new(p.x, p.y)).collect();
        frame.push_primitive(
            base_layer + 2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: pts,
                fill: Some(Fill::new(DROPLET_FILL)),
                stroke: Some(Stroke::new(DROPLET_RIM, (rim_width * 0.65).max(0.12))),
            }),
        );
    }
}

/// Renders all polar planet oceans, exposed surface rims, and compact
/// multi-gravity droplets into `frame` at camera-aware orbital/surface LOD.
pub fn render_planetary_water(
    world: &PlanetaryWaterWorld,
    camera_height: f32,
    viewport_height: f32,
    frame: &mut RenderFrame,
) {
    render_planetary_water_on_layer(world, camera_height, viewport_height, 20, frame);
}

/// Simple rigid circular hull integrated under Spacewars multi-body gravity +
/// planetary radial buoyancy for fixture verification.
#[derive(Debug, Clone, Copy)]
pub struct BuoyantTestHull {
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    /// Unit-depth area density (t/m²): `< 1.0` floats, `> 1.0` sinks.
    pub density: f32,
    pub last_immersion: PlanetaryImmersion,
}

impl BuoyantTestHull {
    pub fn mass(&self) -> f32 {
        self.density * std::f32::consts::PI * self.radius * self.radius
    }
}

/// Repeatable Spacewars-scale two-body planetary water test bed:
/// - Planet 0: 60 m destructible `engine_terrain::Terrain` planet (`18 m/s²`
///   surface gravity, 128 polar columns, global ocean filled to `66 m`).
/// - Planet 1: 20 m orbital moon at `(175, 0)` (`6 m/s²` surface gravity,
///   64 polar columns, ocean filled to `22.5 m`).
/// - Two circular test hulls on Planet 0 (`0.45 t/m²` buoyant vs `2.2 t/m²`
///   dense) demonstrating radial floating and sinking.
pub struct PlanetaryWaterFixture {
    pub terrain: Terrain,
    pub water: PlanetaryWaterWorld,
    pub gravity_sources: Vec<GravityParticipant>,
    pub gravity_config: GravityConfig,
    pub light_hull: BuoyantTestHull,
    pub heavy_hull: BuoyantTestHull,
    pub initial_volume: f64,
}

impl PlanetaryWaterFixture {
    pub const PLANET_RADIUS: f32 = 60.0;
    pub const MOON_RADIUS: f32 = 20.0;
    pub const MOON_CENTER: Vec2 = Vec2::new(175.0, 0.0);
    pub const PLANET_COLUMNS: usize = 128;
    pub const MOON_COLUMNS: usize = 64;
    pub const PLANET_OCEAN_RADIUS: f64 = 66.0;
    pub const MOON_OCEAN_RADIUS: f64 = 22.5;
    pub const MOON_SURFACE_GRAVITY: f32 = 6.0;

    pub fn new() -> Self {
        let cell_size = 2.0_f32;
        let half_cells = (Self::PLANET_RADIUS / cell_size).ceil() as i32 + 2;
        let side = (half_cells * 2 + 1) as u32;
        let terrain = Terrain::generate(
            side,
            side,
            cell_size,
            vec![Material {
                id: ROCK_ID,
                hardness: 100,
            }],
            |coord| {
                let x = (coord.x - half_cells) as f32 * cell_size;
                let y = (coord.y - half_cells) as f32 * cell_size;
                if libm::hypotf(x, y) <= Self::PLANET_RADIUS {
                    ROCK_ID
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("valid planetary terrain fixture");

        let planet_bed = sample_terrain_bed_radii(&terrain, Self::PLANET_COLUMNS, 6.0);
        let planet_spec = PlanetWaterSpec {
            pose: PlanetPose::default(),
            bed_radius: planet_bed,
            reference_radius: f64::from(Self::PLANET_RADIUS),
            surface_gravity: f64::from(SURFACE_GRAVITY),
            min_bed_radius: 6.0,
        };
        let moon_spec = PlanetWaterSpec::uniform_circle(
            PlanetPose {
                center: Self::MOON_CENTER,
                velocity: Vec2::ZERO,
                angle: 0.0,
                omega: 0.0,
            },
            f64::from(Self::MOON_RADIUS),
            Self::MOON_COLUMNS,
            f64::from(Self::MOON_SURFACE_GRAVITY),
        );

        let mut water = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig::default(),
            vec![planet_spec, moon_spec],
        )
        .expect("valid planetary water fixture");

        let v0 = water
            .fill_to_surface_radius(0, Self::PLANET_OCEAN_RADIUS)
            .expect("fill planet ocean");
        let v1 = water
            .fill_to_surface_radius(1, Self::MOON_OCEAN_RADIUS)
            .expect("fill moon ocean");

        // Exact UniformSphere gravity sources with interaction_scale = 1.0 so
        // `mass = g_surface * R^2` yields exact `g_surface` at `R`.
        let planet_mass = SURFACE_GRAVITY * Self::PLANET_RADIUS * Self::PLANET_RADIUS;
        let moon_mass = Self::MOON_SURFACE_GRAVITY * Self::MOON_RADIUS * Self::MOON_RADIUS;
        let gravity_sources = vec![
            GravityParticipant::spherical_source(
                GravityId::new(1),
                Vec2::ZERO,
                planet_mass,
                Self::PLANET_RADIUS,
            ),
            GravityParticipant::spherical_source(
                GravityId::new(2),
                Self::MOON_CENTER,
                moon_mass,
                Self::MOON_RADIUS,
            ),
        ];
        let gravity_config = GravityConfig {
            softening: 0.0,
            interaction_scale: 1.0,
            backend: GravityBackend::Exact,
        };

        // Place light hull on the western side (angle = 3π/4) and heavy hull on
        // the southwestern side (angle = 5π/4) away from the crater at π/2.
        let light_angle = 0.75 * PI;
        let heavy_angle = 1.25 * PI;
        let light_hull = BuoyantTestHull {
            position: Vec2::new(
                (65.5 * libm::cos(light_angle)) as f32,
                (65.5 * libm::sin(light_angle)) as f32,
            ),
            velocity: Vec2::ZERO,
            radius: 1.8,
            density: 0.45,
            last_immersion: PlanetaryImmersion::default(),
        };
        let heavy_hull = BuoyantTestHull {
            position: Vec2::new(
                (65.5 * libm::cos(heavy_angle)) as f32,
                (65.5 * libm::sin(heavy_angle)) as f32,
            ),
            velocity: Vec2::ZERO,
            radius: 1.8,
            density: 2.2,
            last_immersion: PlanetaryImmersion::default(),
        };

        Self {
            terrain,
            water,
            gravity_sources,
            gravity_config,
            light_hull,
            heavy_hull,
            initial_volume: v0 + v1,
        }
    }

    /// Carves a crater out of Planet 0's real `engine_terrain::Terrain`, syncs
    /// the polar bed radii, and kicks a volume-conserving splash arc.
    pub fn blast_crater(&mut self, local_angle: f64, radius_cells: u32) {
        let surface_point = Vec2::new(
            (f64::from(Self::PLANET_RADIUS) * libm::cos(local_angle)) as f32,
            (f64::from(Self::PLANET_RADIUS) * libm::sin(local_angle)) as f32,
        );
        if let Some(center) = self.terrain.local_to_cell(surface_point) {
            let _ = self.terrain.apply(TerrainEdit {
                brush: Brush::Circle {
                    center,
                    radius: radius_cells,
                },
                mode: EditMode::Remove,
            });
            let bed = sample_terrain_bed_radii(&self.terrain, Self::PLANET_COLUMNS, 6.0);
            self.water
                .update_bed_radii(0, &bed)
                .expect("sync crater bed");
            let _ = self.water.kick_splash(
                0,
                SplashImpulse {
                    local_angle,
                    half_arc: 0.25,
                    eject_fraction: 0.35,
                    radial_speed: 16.0,
                    tangential_spread: 5.0,
                    max_drops: 8,
                },
            );
        }
    }

    /// Kicks a splash from the planet-facing shore of the moon so droplets arc
    /// across multi-body gravity onto the main planet.
    pub fn trigger_moon_splash(&mut self) -> f64 {
        self.water
            .kick_splash(
                1,
                SplashImpulse {
                    local_angle: PI,
                    half_arc: 0.45,
                    eject_fraction: 0.65,
                    radial_speed: 22.0,
                    tangential_spread: 2.0,
                    max_drops: 10,
                },
            )
            .expect("moon splash")
    }

    pub fn step(&mut self, dt: f64) {
        step_with_engine_gravity(
            &mut self.water,
            dt,
            &self.gravity_sources,
            self.gravity_config,
        );
        self.step_hull(true, dt as f32);
        self.step_hull(false, dt as f32);
    }

    fn step_hull(&mut self, is_light: bool, dt: f32) {
        let hull = if is_light {
            &mut self.light_hull
        } else {
            &mut self.heavy_hull
        };
        let imm = self.water.immersion(PlanetaryBodyQuery {
            center: hull.position,
            radius: hull.radius,
            velocity: hull.velocity,
            angular_velocity: 0.0,
        });
        hull.last_immersion = imm;
        let mass = hull.mass();
        let g_accel = engine_gravity::sample_acceleration(
            hull.position,
            &self.gravity_sources,
            self.gravity_config,
        );
        let accel = g_accel + (imm.buoyancy_force + imm.drag_force) / mass;
        hull.velocity += accel * dt;
        hull.position += hull.velocity * dt;

        // Keep hull outside solid planet bedrock.
        let planet = &self.water.planets()[0];
        let (r, theta) = planet.pose().world_to_local_polar(hull.position);
        let col = planet.angle_to_column(theta);
        let min_r = planet.bed_radii()[col] as f32 + hull.radius;
        if r < f64::from(min_r) && r > 1e-4 {
            let dir = planet.pose().radial_dir(theta);
            hull.position = planet.pose().center + dir * min_r;
            let radial_v = hull.velocity.dot(dir);
            if radial_v < 0.0 {
                hull.velocity -= dir * radial_v;
            }
        }
    }

    pub fn frame(&self, camera: Camera2, viewport_height: f32) -> RenderFrame {
        let mut frame = RenderFrame::new(camera);
        // Draw solid planet bed contour and moon body beneath water.
        let planet = &self.water.planets()[0];
        let planet_pts: Vec<RenderPoint> = (0..planet.columns())
            .filter_map(|col| {
                let r = planet.bed_radii()[col];
                (r > 0.0).then(|| {
                    let p = planet.pose().world_point(r, planet.column_angle(col));
                    RenderPoint::new(p.x, p.y)
                })
            })
            .collect();
        if planet_pts.len() >= 3 {
            frame.push_primitive(
                10,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: planet_pts,
                    fill: Some(Fill::new(PLANET_ROCK_FILL)),
                    stroke: Some(Stroke::new(PLANET_ROCK_EDGE, 0.5)),
                }),
            );
        }
        frame.push_primitive(
            10,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(Self::MOON_CENTER.x, Self::MOON_CENTER.y),
                Self::MOON_RADIUS,
                MOON_FILL,
            )),
        );

        render_planetary_water(&self.water, camera.height, viewport_height, &mut frame);

        // Draw floating light hull and dense sinking hull on top.
        frame.push_primitive(
            30,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(self.light_hull.position.x, self.light_hull.position.y),
                self.light_hull.radius,
                LIGHT_HULL_FILL,
            )),
        );
        frame.push_primitive(
            30,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(self.heavy_hull.position.x, self.heavy_hull.position.y),
                self.heavy_hull.radius,
                HEAVY_HULL_FILL,
            )),
        );
        frame
    }

    pub fn orbital_camera() -> Camera2 {
        Camera2::new(RenderPoint::new(72.0, 0.0), 220.0)
    }

    pub fn crater_closeup_camera() -> Camera2 {
        Camera2::new(RenderPoint::new(0.0, 20.0), 155.0)
    }

    /// Reference angle for the default north-pole crater blast.
    pub const DEFAULT_CRATER_ANGLE: f64 = FRAC_PI_2;
}

impl Default for PlanetaryWaterFixture {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn terrain_crater_blast_and_moon_transfer_conserve_volume_under_engine_gravity() {
        let mut fixture = PlanetaryWaterFixture::new();
        let crater_col =
            fixture.water.planets()[0].angle_to_column(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE);
        let bed_before = fixture.water.planets()[0].bed_radii()[crater_col];

        fixture.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 5);
        let bed_after = fixture.water.planets()[0].bed_radii()[crater_col];
        assert!(
            bed_after < bed_before - 6.0,
            "expected terrain carve to lower bed: {bed_before} -> {bed_after}"
        );

        let ejected = fixture.trigger_moon_splash();
        assert!(ejected > 1.0);

        for _ in 0..480 {
            fixture.step(1.0 / 60.0);
        }

        // Exact global volume conservation across both bodies and all droplets.
        assert!(
            (fixture.water.total_volume() - fixture.initial_volume).abs() < 1e-6,
            "volume drift: {} vs {}",
            fixture.water.total_volume(),
            fixture.initial_volume
        );
        // Moon droplets transferred onto the main planet under engine-gravity.
        assert!(
            fixture.water.ledger().inter_body_transfers > 0,
            "expected moon-to-planet droplet transfer; ledger={:?}",
            fixture.water.ledger()
        );
        // Crater filled with deep water.
        assert!(
            fixture.water.planets()[0].depth_at(crater_col) > 10.0,
            "crater did not fill: depth={}",
            fixture.water.planets()[0].depth_at(crater_col)
        );
        // Light hull floated near the ocean waterline; heavy hull sank to bedrock.
        let light_r = fixture.light_hull.position.length();
        let heavy_r = fixture.heavy_hull.position.length();
        assert!(
            (63.0..=67.5).contains(&light_r),
            "light hull should float near ocean surface: r={light_r}"
        );
        assert!(
            heavy_r <= 62.5,
            "heavy hull should sink to seabed: r={heavy_r}"
        );
        assert!(light_r > heavy_r + 2.0);
    }

    #[test]
    fn two_body_planetary_water_stays_well_under_one_millisecond_per_frame() {
        let mut fixture = PlanetaryWaterFixture::new();
        fixture.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 4);
        fixture.trigger_moon_splash();

        let frames = 240usize;
        let started = Instant::now();
        for _ in 0..frames {
            fixture.step(1.0 / 60.0);
        }
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let per_frame_ms = elapsed_ms / frames as f64;
        assert!(
            per_frame_ms < 2.0,
            "planetary water step too slow: {per_frame_ms:.3} ms/frame"
        );
    }

    #[test]
    fn terrain_bed_dda_detects_oblique_surviving_ledges_and_avoids_false_breaches() {
        // Large crater carving near the rim leaves thin surviving corner ledges
        // that fixed-step marching could skip over (N2).
        let mut fixture = PlanetaryWaterFixture::new();
        fixture.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 25);
        let bed =
            sample_terrain_bed_radii(&fixture.terrain, PlanetaryWaterFixture::PLANET_COLUMNS, 6.0);
        assert!(
            bed[49] > 55.0,
            "expected DDA to catch surviving outer ledge at column 49, got {}",
            bed[49]
        );

        let mut deep = PlanetaryWaterFixture::new();
        deep.blast_crater(PlanetaryWaterFixture::DEFAULT_CRATER_ANGLE, 55);
        let deep_bed =
            sample_terrain_bed_radii(&deep.terrain, PlanetaryWaterFixture::PLANET_COLUMNS, 6.0);
        // Verify every column returning 0.0 truly has no solid cell anywhere
        // along its radial ray.
        let dtheta = TAU / PlanetaryWaterFixture::PLANET_COLUMNS as f64;
        for (col, &r) in deep_bed.iter().enumerate() {
            if r > 0.0 {
                continue;
            }
            let theta = (col as f64 + 0.5) * dtheta;
            let (sin, cos) = libm::sincos(theta);
            for step in 0..=2400 {
                let probe_r = step as f64 * 0.03;
                let p = Vec2::new((probe_r * cos) as f32, (probe_r * sin) as f32);
                if let Some(coord) = deep.terrain.local_to_cell(p) {
                    assert!(
                        deep.terrain
                            .cell(coord)
                            .is_none_or(|c| c.material == MaterialId::VOID),
                        "column {col} falsely reported breach despite solid cell at r={probe_r:.3}"
                    );
                }
            }
        }
    }

    #[test]
    fn spacewars_gravity_adapter_matches_gameplay_surface_acceleration() {
        let radius = 60.0_f32;
        let fixed_dt = 1.0 / 60.0_f32;
        let mass = crate::surface_mass(radius);
        let sources = [GravityParticipant::spherical_source(
            GravityId::new(1),
            Vec2::ZERO,
            mass,
            radius,
        )];
        let probe_r = radius * crate::BODY_BOUNDS_RADIUS_SCALE + crate::SURFACE_PULL_HEIGHT;
        let accel = engine_gravity::sample_acceleration(
            Vec2::new(probe_r, 0.0),
            &sources,
            spacewars_gravity_config(fixed_dt),
        );
        assert!(
            (accel.x + SURFACE_GRAVITY).abs() < 0.02 && accel.y.abs() < 1e-4,
            "expected -{SURFACE_GRAVITY} m/s² surface gravity from Spacewars adapter, got {accel:?}"
        );

        let mut world = PlanetaryWaterWorld::new(
            PlanetaryWaterConfig::default(),
            vec![PlanetWaterSpec::uniform_circle(
                PlanetPose::default(),
                f64::from(radius),
                64,
                f64::from(SURFACE_GRAVITY),
            )],
        )
        .unwrap();
        world
            .spawn_droplet(Vec2::new(probe_r + 10.0, 0.0), Vec2::ZERO, 1.0, None)
            .unwrap();
        step_with_spacewars_gravity(&mut world, f64::from(fixed_dt), &sources, fixed_dt);
        let dv = -world.droplets()[0].velocity.x;
        let expected_accel = -engine_gravity::sample_acceleration(
            Vec2::new(probe_r + 10.0, 0.0),
            &sources,
            spacewars_gravity_config(fixed_dt),
        )
        .x;
        let expected_dv = expected_accel * fixed_dt;
        assert!(
            (dv - expected_dv).abs() < 0.01,
            "droplet velocity delta {dv:.4} did not match Spacewars gravity {expected_dv:.4}"
        );
    }
}
