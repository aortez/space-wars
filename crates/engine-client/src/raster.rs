//! Experimental software raster presentation path for benchmark comparison.
//!
//! The vector path turns every scenario primitive into Slint UI items. This
//! renderer draws the same `RenderFrame` shape vocabulary into a small number
//! of reusable RGB buffers, then uploads one image to Slint.

use std::time::{Duration, Instant};

use engine_common::{
    Camera2, RenderCircle, RenderColor, RenderFrame, RenderLayer, RenderLine, RenderPoint,
    RenderPolygon, RenderPrimitive, Stroke,
};
use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

use crate::render::{self, FrameLayout, Viewport};

mod atmosphere;
mod blend;
pub(crate) mod publication;
pub(crate) mod texture_upload;

pub const DEFAULT_OVERVIEW_CACHE_PERIOD: u64 = 6;

const BUFFER_COUNT: usize = 3;
const MAX_STACK_POINTS: usize = 32;
const SPACEWARS_STARFIELD_LAYER: i32 = -30;
const SPACEWARS_WORLD_LAYER: i32 = -20;
const SPACEWARS_SUN_LAYER: i32 = -15;
const SPACEWARS_PLANET_LAYER: i32 = -10;
const SPACEWARS_SPACEPORT_LAYER: i32 = -5;
const SPACEWARS_EXHAUST_LAYER: i32 = -1;
const SPACEWARS_SHIP_LAYER: i32 = 0;
const SPACEWARS_DEBRIS_LAYER: i32 = 1;
const SPACEWARS_LASER_LAYER: i32 = 2;
const SPACEWARS_PARTICLE_LAYER: i32 = 3;
const SPACEWARS_VIEW_RECTANGLE_LAYER: i32 = 8;
const STARFIELD_CACHE_MIN_PRIMITIVES: usize = 128;
const STARFIELD_CACHE_CELL_SIZE: f32 = 64.0;
const STARFIELD_CACHE_MAX_ENTRIES: usize = 64;
const BACKGROUND: Rgb8Pixel = Rgb8Pixel { r: 5, g: 5, b: 20 };
const RGB_FILL_BLOCK_PIXELS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RasterOptions {
    output_scale: f32,
    pub overview_cache_period: u64,
    pub overview_minimum_object_diameter: f32,
}

impl Default for RasterOptions {
    fn default() -> Self {
        Self {
            output_scale: 1.0,
            overview_cache_period: DEFAULT_OVERVIEW_CACHE_PERIOD,
            overview_minimum_object_diameter: render::MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER,
        }
    }
}

impl RasterOptions {
    pub fn for_scale(output_scale: f32) -> Self {
        let output_scale = if output_scale.is_finite() {
            output_scale.clamp(0.1, 3.0)
        } else {
            1.0
        };
        Self {
            output_scale,
            overview_minimum_object_diameter: render::MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER
                * output_scale,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RasterTimings {
    pub buffers: Duration,
    pub clear: Duration,
    pub player_views: Duration,
    pub player_starfield: Duration,
    pub player_bodies: Duration,
    pub player_world: Duration,
    pub player_sun_planets: Duration,
    pub player_spaceports: Duration,
    pub player_effects: Duration,
    pub player_ships: Duration,
    pub player_debris: Duration,
    pub player_particles: Duration,
    pub player_other: Duration,
    // Nested in player_other; in-camera HUD geometry and sun. The compact
    // full-window HUD is instead included in other_frames.
    pub player_hud: Duration,
    pub player_sun_corona: Duration,
    pub overview_refresh: Duration,
    pub overview_blit: Duration,
    pub overview_live: Duration,
    pub other_frames: Duration,
    pub image: Duration,
    // Nested in image; wall time and actual CPU buffer allocation/copy counts.
    pub publication: publication::Timings,
}

impl RasterTimings {
    fn add_player_layer(&mut self, z: i32, elapsed: Duration) {
        match z {
            SPACEWARS_STARFIELD_LAYER | render::PINPOINT_LAYER => self.player_starfield += elapsed,
            SPACEWARS_WORLD_LAYER => {
                self.player_bodies += elapsed;
                self.player_world += elapsed;
            }
            SPACEWARS_SUN_LAYER | SPACEWARS_PLANET_LAYER => {
                self.player_bodies += elapsed;
                self.player_sun_planets += elapsed;
            }
            SPACEWARS_SPACEPORT_LAYER => {
                self.player_bodies += elapsed;
                self.player_spaceports += elapsed;
            }
            SPACEWARS_EXHAUST_LAYER | SPACEWARS_LASER_LAYER => self.player_effects += elapsed,
            SPACEWARS_SHIP_LAYER => self.player_ships += elapsed,
            SPACEWARS_DEBRIS_LAYER => self.player_debris += elapsed,
            SPACEWARS_PARTICLE_LAYER => self.player_particles += elapsed,
            _ => {
                self.player_other += elapsed;
                if matches!(z, 15 | 20) {
                    self.player_hud += elapsed;
                }
                if matches!(z, -22 | -21) {
                    self.player_sun_corona += elapsed;
                }
            }
        }
    }
}

impl std::ops::AddAssign for RasterTimings {
    fn add_assign(&mut self, rhs: Self) {
        self.buffers += rhs.buffers;
        self.clear += rhs.clear;
        self.player_views += rhs.player_views;
        self.player_starfield += rhs.player_starfield;
        self.player_bodies += rhs.player_bodies;
        self.player_world += rhs.player_world;
        self.player_sun_planets += rhs.player_sun_planets;
        self.player_spaceports += rhs.player_spaceports;
        self.player_effects += rhs.player_effects;
        self.player_ships += rhs.player_ships;
        self.player_debris += rhs.player_debris;
        self.player_particles += rhs.player_particles;
        self.player_other += rhs.player_other;
        self.player_hud += rhs.player_hud;
        self.player_sun_corona += rhs.player_sun_corona;
        self.overview_refresh += rhs.overview_refresh;
        self.overview_blit += rhs.overview_blit;
        self.overview_live += rhs.overview_live;
        self.other_frames += rhs.other_frames;
        self.image += rhs.image;
        self.publication += rhs.publication;
    }
}

pub struct RasterRenderResult {
    pub image: Image,
    pub timings: RasterTimings,
}

#[derive(Debug)]
pub struct RasterRenderer {
    last_timings: RasterTimings,
    // Primitive alpha is resolved while drawing. Keeping the completed frame RGB lets Slint's
    // software renderer copy pixels directly instead of blending an already-opaque texture.
    buffers: Vec<SharedPixelBuffer<Rgb8Pixel>>,
    publisher: publication::Publisher,
    width: u32,
    height: u32,
    active_buffer: usize,
    frame_index: u64,
    overview_buffers: OverviewBuffers,
    starfield_cache: StarfieldVisibilityCache,
}

impl RasterRenderer {
    pub fn new() -> Self {
        Self {
            last_timings: RasterTimings::default(),
            buffers: Vec::new(),
            publisher: publication::Publisher::default(),
            width: 0,
            height: 0,
            active_buffer: 0,
            frame_index: 0,
            overview_buffers: OverviewBuffers::default(),
            starfield_cache: StarfieldVisibilityCache::default(),
        }
    }

    pub fn last_timings(&self) -> RasterTimings {
        self.last_timings
    }

    pub fn image_from_frames_with_layout(
        &mut self,
        frames: &[RenderFrame],
        viewport: Viewport,
        layout: FrameLayout,
        options: RasterOptions,
    ) -> Image {
        self.image_from_frames_with_layout_timed(frames, viewport, layout, options)
            .image
    }

    pub fn image_from_frames_with_layout_timed(
        &mut self,
        frames: &[RenderFrame],
        viewport: Viewport,
        layout: FrameLayout,
        options: RasterOptions,
    ) -> RasterRenderResult {
        let started = Instant::now();
        let viewport = viewport.with_default_if_empty();
        let width = viewport.width.ceil().max(1.0) as u32;
        let height = viewport.height.ceil().max(1.0) as u32;
        self.ensure_size(width, height);

        let buffer_index = self.active_buffer;
        self.active_buffer = (self.active_buffer + 1) % self.buffers.len();
        let mut timings = RasterTimings {
            buffers: started.elapsed(),
            ..Default::default()
        };

        {
            let frame_index = self.frame_index;
            let overview_buffers = &mut self.overview_buffers;
            let starfield_cache = &mut self.starfield_cache;
            let started = Instant::now();
            let pixels = self.buffers[buffer_index].make_mut_slice();
            timings.buffers += started.elapsed();
            let started = Instant::now();
            let frame_viewport = Viewport::new(width as f32, height as f32);
            let background = if frames.len() == 1 {
                opaque_frame_background(&frames[0], frame_viewport)
            } else {
                None
            };
            fill_rgb_pixels(pixels, background.map_or(BACKGROUND, |(_, color)| color));
            timings.clear += started.elapsed();
            let mut canvas = Canvas::new(width, height, pixels);

            if frames.len() == 1 {
                let started = Instant::now();
                if let Some((background, _)) = background {
                    // The clear already painted this first, full-frame primitive.
                    canvas.draw_frame_filtered(&frames[0], frame_viewport, |_, primitive| {
                        !std::ptr::eq(primitive, background)
                    });
                } else {
                    canvas.draw_frame(&frames[0], frame_viewport);
                }
                timings.other_frames += started.elapsed();
            } else if layout == FrameLayout::SpacewarsLocalPlay && frames.len() >= 4 {
                draw_spacewars_layout(
                    &mut canvas,
                    frames,
                    width,
                    height,
                    options,
                    frame_index,
                    overview_buffers,
                    starfield_cache,
                    &mut timings,
                );
            } else if let Some(players) = layout.player_count(frames.len()) {
                // HUD sizes are logical pixels. Compute maps there and scale
                // once, matching the full-resolution text/vector overlay.
                let scale = options.output_scale;
                let viewports = render::frame_viewports(
                    Viewport::new(width as f32 / scale, height as f32 / scale),
                    frames.len(),
                    layout,
                )
                .into_iter()
                .map(|v| {
                    Viewport::with_origin(
                        v.x * scale,
                        v.y * scale,
                        v.width * scale,
                        v.height * scale,
                    )
                })
                .collect::<Vec<_>>();
                for player in 0..players {
                    timings +=
                        canvas.draw_player_frame_timed(&frames[player], viewports[player], None);
                }
                for player in 0..players {
                    draw_uncached_overview(
                        &mut canvas,
                        &frames[players + player],
                        viewports[players + player],
                        overview_buffers,
                        &mut timings,
                    );
                }
                let started = Instant::now();
                for index in players * 2..frames.len() {
                    canvas.draw_frame(&frames[index], viewports[index]);
                }
                timings.other_frames += started.elapsed();
            } else if !frames.is_empty() {
                let viewports = render::frame_viewports(
                    Viewport::new(width as f32, height as f32),
                    frames.len(),
                    layout,
                );
                let started = Instant::now();
                for (frame, viewport) in frames.iter().zip(viewports) {
                    canvas.draw_frame(frame, viewport);
                }
                timings.other_frames += started.elapsed();
            }
        }

        self.frame_index = self.frame_index.wrapping_add(1);
        let started = Instant::now();
        let (image, publication) = self.publisher.publish(
            &self.buffers[buffer_index],
            buffer_index,
            publication::requested_format(),
        );
        timings.image += started.elapsed();
        timings.publication = publication;
        self.last_timings = timings;
        RasterRenderResult { image, timings }
    }

    fn ensure_size(&mut self, width: u32, height: u32) {
        if self.width == width && self.height == height && self.buffers.len() == BUFFER_COUNT {
            return;
        }

        self.width = width;
        self.height = height;
        self.active_buffer = 0;
        self.publisher = publication::Publisher::default();
        self.buffers = (0..BUFFER_COUNT)
            .map(|_| SharedPixelBuffer::new(width, height))
            .collect();
        self.overview_buffers = OverviewBuffers::default();
        self.starfield_cache.clear();
    }
}

impl Default for RasterRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Default)]
struct OverviewBuffers {
    cached: [Option<CachedRaster>; 2],
    composite: [Option<CachedRaster>; 2],
}

#[derive(Debug)]
struct CachedRaster {
    width: u32,
    height: u32,
    pixels: SharedPixelBuffer<Rgb8Pixel>,
    valid: bool,
}

impl CachedRaster {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: SharedPixelBuffer::new(width, height),
            valid: false,
        }
    }
}

fn draw_spacewars_layout(
    canvas: &mut Canvas<'_>,
    frames: &[RenderFrame],
    width: u32,
    height: u32,
    options: RasterOptions,
    frame_index: u64,
    overview_buffers: &mut OverviewBuffers,
    starfield_cache: &mut StarfieldVisibilityCache,
    timings: &mut RasterTimings,
) {
    let viewports = render::frame_viewports(
        Viewport::new(width as f32, height as f32),
        frames.len(),
        FrameLayout::SpacewarsLocalPlay,
    );

    for index in 0..2 {
        *timings += canvas.draw_player_frame_timed(
            &frames[index],
            viewports[index],
            Some((starfield_cache, frame_index)),
        );
    }

    for overview in 0..2 {
        draw_cached_overview(
            canvas,
            &frames[2 + overview],
            viewports[2 + overview],
            overview,
            options,
            frame_index,
            overview_buffers,
            timings,
        );
    }

    let started = Instant::now();
    for index in 4..frames.len() {
        canvas.draw_frame(&frames[index], viewports[index]);
    }
    timings.other_frames += started.elapsed();
}

fn draw_cached_overview(
    canvas: &mut Canvas<'_>,
    frame: &RenderFrame,
    viewport: Viewport,
    overview: usize,
    options: RasterOptions,
    frame_index: u64,
    overview_buffers: &mut OverviewBuffers,
    timings: &mut RasterTimings,
) {
    let width = viewport.width.ceil().max(1.0) as u32;
    let height = viewport.height.ceil().max(1.0) as u32;
    let period = options.overview_cache_period.max(1);
    let should_refresh = frame_index % period == 0;

    let cache =
        overview_buffers.cached[overview].get_or_insert_with(|| CachedRaster::new(width, height));
    if cache.width != width || cache.height != height {
        *cache = CachedRaster::new(width, height);
    }

    if should_refresh || !cache.valid {
        let started = Instant::now();
        let pixels = cache.pixels.make_mut_slice();
        clear_pixels(pixels);
        let cache_viewport = Viewport::new(width as f32, height as f32);
        Canvas::new(width, height, pixels).draw_frame_filtered(
            frame,
            cache_viewport,
            |z, primitive| {
                is_cached_overview_primitive(z, primitive)
                    && render::spacewars_overview_primitive_visible(
                        frame.camera,
                        cache_viewport,
                        z,
                        primitive,
                        options.overview_minimum_object_diameter,
                    )
            },
        );
        cache.valid = true;
        timings.overview_refresh += started.elapsed();
    }

    let started = Instant::now();
    let overlay = overview_buffers.composite[overview]
        .get_or_insert_with(|| CachedRaster::new(width, height));
    if overlay.width != width || overlay.height != height {
        *overlay = CachedRaster::new(width, height);
    }
    overlay
        .pixels
        .make_mut_slice()
        .copy_from_slice(cache.pixels.as_slice());
    Canvas::new(width, height, overlay.pixels.make_mut_slice()).draw_frame_filtered(
        frame,
        Viewport::new(width as f32, height as f32),
        |z, primitive| {
            is_live_overview_primitive(z, primitive)
                && render::spacewars_overview_primitive_visible(
                    frame.camera,
                    Viewport::new(width as f32, height as f32),
                    z,
                    primitive,
                    options.overview_minimum_object_diameter,
                )
        },
    );
    timings.overview_live += started.elapsed();

    let started = Instant::now();
    canvas.blit_circle_with_opacity(
        overlay.pixels.as_slice(),
        overlay.width,
        overlay.height,
        viewport.x.round() as i32,
        viewport.y.round() as i32,
        render::SPACEWARS_MINIMAP_OPACITY,
    );
    timings.overview_blit += started.elapsed();
}

/// Small scenario-defined overviews have no Spacewars layer/cache conventions.
/// Composite the complete opaque backing and scene once, just like vector groups.
fn draw_uncached_overview(
    canvas: &mut Canvas<'_>,
    frame: &RenderFrame,
    viewport: Viewport,
    buffers: &mut OverviewBuffers,
    timings: &mut RasterTimings,
) {
    let width = viewport.width.ceil().max(1.0) as u32;
    let height = viewport.height.ceil().max(1.0) as u32;
    let overlay = buffers.composite[0].get_or_insert_with(|| CachedRaster::new(width, height));
    if overlay.width != width || overlay.height != height {
        *overlay = CachedRaster::new(width, height);
    }
    let started = Instant::now();
    let pixels = overlay.pixels.make_mut_slice();
    clear_pixels(pixels);
    Canvas::new(width, height, pixels)
        .draw_frame(frame, Viewport::new(width as f32, height as f32));
    timings.overview_live += started.elapsed();
    let started = Instant::now();
    canvas.blit_circle_with_opacity(
        overlay.pixels.as_slice(),
        width,
        height,
        viewport.x.round() as i32,
        viewport.y.round() as i32,
        render::SPACEWARS_MINIMAP_OPACITY,
    );
    timings.overview_blit += started.elapsed();
}

fn is_cached_overview_primitive(z: i32, primitive: &RenderPrimitive) -> bool {
    z < SPACEWARS_SHIP_LAYER || matches!(primitive, RenderPrimitive::Circle(_))
}

fn is_live_overview_primitive(z: i32, primitive: &RenderPrimitive) -> bool {
    z >= SPACEWARS_LASER_LAYER
        || z == SPACEWARS_VIEW_RECTANGLE_LAYER
        || (z == SPACEWARS_SHIP_LAYER && !matches!(primitive, RenderPrimitive::Circle(_)))
}

#[cfg(test)]
fn image_from_frames_with_layout(
    frames: &[RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
) -> Image {
    RasterRenderer::new().image_from_frames_with_layout(
        frames,
        viewport,
        layout,
        RasterOptions::default(),
    )
}

pub fn primitive_count(frames: &[RenderFrame]) -> usize {
    frames
        .iter()
        .map(|frame| {
            frame
                .layers
                .iter()
                .map(|layer| layer.primitives.len())
                .sum::<usize>()
                + frame
                    .retained_groups
                    .iter()
                    .map(|group| group.geometry.len())
                    .sum::<usize>()
        })
        .sum()
}

struct Canvas<'a> {
    width: u32,
    height: u32,
    pixels: &'a mut [Rgb8Pixel],
}

impl<'a> Canvas<'a> {
    fn new(width: u32, height: u32, pixels: &'a mut [Rgb8Pixel]) -> Self {
        Self {
            width,
            height,
            pixels,
        }
    }

    fn draw_frame(&mut self, frame: &RenderFrame, viewport: Viewport) {
        self.draw_frame_internal(frame, viewport, None, |_, _| true);
    }

    fn draw_player_frame_timed(
        &mut self,
        frame: &RenderFrame,
        viewport: Viewport,
        mut starfield_cache: Option<(&mut StarfieldVisibilityCache, u64)>,
    ) -> RasterTimings {
        let mut timings = RasterTimings::default();
        let frame_started = Instant::now();
        let Some(clip) = PixelClip::from_viewport(viewport, self.width, self.height) else {
            return timings;
        };

        let mut layers: Vec<_> = frame.layers.iter().enumerate().collect();
        layers.sort_by_key(|(_, layer)| layer.z);
        let mut scratch = RenderPolygon {
            points: Vec::new(),
            fill: None,
            stroke: None,
        };
        for (layer_index, layer) in layers {
            let layer_started = Instant::now();
            let layer_has_groups = frame
                .retained_groups
                .iter()
                .any(|g| g.layer == layer_index && g.first <= layer.primitives.len());
            if layer.z == SPACEWARS_STARFIELD_LAYER
                && layer.primitives.len() >= STARFIELD_CACHE_MIN_PRIMITIVES
                && !layer_has_groups
                && starfield_cache.is_some()
            {
                let (cache, frame_index) = starfield_cache.as_mut().unwrap();
                self.draw_cached_starfield_layer(
                    frame.camera,
                    viewport,
                    layer,
                    cache,
                    *frame_index,
                    clip,
                    &|_, _| true,
                );
            } else if !layer_has_groups {
                if self.draw_atmospheres(frame.camera, viewport, layer, clip) {
                    timings.add_player_layer(layer.z, layer_started.elapsed());
                    continue;
                }
                for primitive in &layer.primitives {
                    self.draw_primitive(layer.z, frame.camera, viewport, clip, primitive);
                }
            } else {
                let mut groups: Vec<_> = frame
                    .retained_groups
                    .iter()
                    .filter(|g| g.layer == layer_index && g.first <= layer.primitives.len())
                    .collect();
                groups.sort_by_key(|g| g.first);
                let mut groups = groups.into_iter().peekable();
                for (index, primitive) in layer.primitives.iter().enumerate() {
                    while let Some(group) = groups.next_if(|g| g.first == index) {
                        let rotation = group.angle.sin_cos();
                        for local in group.geometry.polygons() {
                            group.world_polygon_into(rotation, local, &mut scratch);
                            if polygon_visible(frame.camera, viewport, &scratch) {
                                self.draw_polygon(frame.camera, viewport, clip, &scratch);
                            }
                        }
                    }
                    self.draw_primitive(layer.z, frame.camera, viewport, clip, primitive);
                }
                for group in groups {
                    let rotation = group.angle.sin_cos();
                    for local in group.geometry.polygons() {
                        group.world_polygon_into(rotation, local, &mut scratch);
                        if polygon_visible(frame.camera, viewport, &scratch) {
                            self.draw_polygon(frame.camera, viewport, clip, &scratch);
                        }
                    }
                }
            }
            timings.add_player_layer(layer.z, layer_started.elapsed());
        }

        timings.player_views += frame_started.elapsed();
        timings
    }

    fn draw_frame_filtered(
        &mut self,
        frame: &RenderFrame,
        viewport: Viewport,
        include: impl Fn(i32, &RenderPrimitive) -> bool,
    ) {
        self.draw_frame_internal(frame, viewport, None, include);
    }

    fn draw_frame_internal(
        &mut self,
        frame: &RenderFrame,
        viewport: Viewport,
        mut starfield_cache: Option<(&mut StarfieldVisibilityCache, u64)>,
        include: impl Fn(i32, &RenderPrimitive) -> bool,
    ) {
        let Some(clip) = PixelClip::from_viewport(viewport, self.width, self.height) else {
            return;
        };

        let mut layers: Vec<_> = frame.layers.iter().enumerate().collect();
        layers.sort_by_key(|(_, layer)| layer.z);
        let mut scratch = RenderPrimitive::Polygon(RenderPolygon {
            points: Vec::new(),
            fill: None,
            stroke: None,
        });
        for (layer_index, layer) in layers {
            let layer_has_groups = frame
                .retained_groups
                .iter()
                .any(|g| g.layer == layer_index && g.first <= layer.primitives.len());
            if layer.z == SPACEWARS_STARFIELD_LAYER
                && layer.primitives.len() >= STARFIELD_CACHE_MIN_PRIMITIVES
                && !layer_has_groups
            {
                if let Some((cache, frame_index)) = starfield_cache.as_mut() {
                    self.draw_cached_starfield_layer(
                        frame.camera,
                        viewport,
                        layer,
                        &mut **cache,
                        *frame_index,
                        clip,
                        &include,
                    );
                    continue;
                }
            }

            if !layer_has_groups {
                if layer.z == scenario_spacewars::surface_sortie::ATMOSPHERE_LAYER
                    && layer.primitives.iter().all(|p| include(layer.z, p))
                    && self.draw_atmospheres(frame.camera, viewport, layer, clip)
                {
                    continue;
                }
                for primitive in &layer.primitives {
                    if include(layer.z, primitive) {
                        self.draw_primitive(layer.z, frame.camera, viewport, clip, primitive);
                    }
                }
            } else {
                let mut groups: Vec<_> = frame
                    .retained_groups
                    .iter()
                    .filter(|g| g.layer == layer_index && g.first <= layer.primitives.len())
                    .collect();
                groups.sort_by_key(|g| g.first);
                let mut groups = groups.into_iter().peekable();
                for (index, primitive) in layer.primitives.iter().enumerate() {
                    while let Some(group) = groups.next_if(|g| g.first == index) {
                        let rotation = group.angle.sin_cos();
                        for local in group.geometry.polygons() {
                            if let RenderPrimitive::Polygon(polygon) = &mut scratch {
                                group.world_polygon_into(rotation, local, polygon);
                            }
                            if include(layer.z, &scratch) {
                                self.draw_primitive(
                                    layer.z,
                                    frame.camera,
                                    viewport,
                                    clip,
                                    &scratch,
                                );
                            }
                        }
                    }
                    if include(layer.z, primitive) {
                        self.draw_primitive(layer.z, frame.camera, viewport, clip, primitive);
                    }
                }
                for group in groups {
                    let rotation = group.angle.sin_cos();
                    for local in group.geometry.polygons() {
                        if let RenderPrimitive::Polygon(polygon) = &mut scratch {
                            group.world_polygon_into(rotation, local, polygon);
                        }
                        if include(layer.z, &scratch) {
                            self.draw_primitive(layer.z, frame.camera, viewport, clip, &scratch);
                        }
                    }
                }
            }
        }
    }

    fn draw_cached_starfield_layer(
        &mut self,
        camera: Camera2,
        viewport: Viewport,
        layer: &RenderLayer,
        starfield_cache: &mut StarfieldVisibilityCache,
        frame_index: u64,
        clip: PixelClip,
        include: &impl Fn(i32, &RenderPrimitive) -> bool,
    ) {
        let indices =
            starfield_cache.visible_indices(camera, viewport, &layer.primitives, frame_index);
        for &index in indices {
            let Some(primitive) = layer.primitives.get(index) else {
                continue;
            };
            if include(layer.z, primitive) {
                self.draw_primitive(layer.z, camera, viewport, clip, primitive);
            }
        }
    }

    fn draw_primitive(
        &mut self,
        layer_z: i32,
        camera: Camera2,
        viewport: Viewport,
        clip: PixelClip,
        primitive: &RenderPrimitive,
    ) {
        if !primitive_visible(camera, viewport, primitive) {
            return;
        }

        match primitive {
            RenderPrimitive::Circle(circle) => {
                self.draw_circle(layer_z, camera, viewport, clip, circle)
            }
            RenderPrimitive::Line(line) => self.draw_line(camera, viewport, clip, line),
            RenderPrimitive::Polygon(polygon) => self.draw_polygon(camera, viewport, clip, polygon),
            RenderPrimitive::Text(_) => {}
        }
    }

    fn draw_circle(
        &mut self,
        layer_z: i32,
        camera: Camera2,
        viewport: Viewport,
        clip: PixelClip,
        circle: &RenderCircle,
    ) {
        let center = project(camera, circle.center, viewport);
        let radius = circle.radius / camera.height * viewport.height;

        if let Some(fill) = circle.fill {
            if layer_z == render::PINPOINT_LAYER {
                self.draw_pinpoint(clip, center, radius, fill.color);
                return;
            }
            fill_circle_pixels(
                self.pixels,
                self.width,
                self.height,
                clip,
                center,
                radius,
                fill.color,
                span_fill_mode_for_layer(layer_z, fill.color),
            );
        }

        if let Some(stroke) = circle.stroke {
            stroke_circle_pixels(
                self.pixels,
                self.width,
                self.height,
                clip,
                center,
                radius,
                stroke,
            );
        }
    }

    /// Fractional coverage lets a one-pixel star travel smoothly between pixels.
    /// Rounding out to whole spans makes every star jump as the camera moves.
    fn draw_pinpoint(
        &mut self,
        clip: PixelClip,
        center: PixelPoint,
        radius: f32,
        color: RenderColor,
    ) {
        let pixel = raster_color(color).pixel;
        let rgb = rgb_pixel(pixel);
        let left = clip.min_x.max((center.x - radius).floor() as i32);
        let right = clip.max_x.min((center.x + radius).floor() as i32);
        let top = clip.min_y.max((center.y - radius).floor() as i32);
        let bottom = clip.max_y.min((center.y + radius).floor() as i32);
        for y in top..=bottom {
            let dy = y as f32 + 0.5 - center.y;
            for x in left..=right {
                let dx = x as f32 + 0.5 - center.x;
                let coverage = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                let alpha = (coverage * f32::from(pixel.a)).round() as u8;
                let dest = &mut self.pixels[y as usize * self.width as usize + x as usize];
                blend_rgb_pixel(dest, rgb, alpha);
            }
        }
    }

    fn draw_line(
        &mut self,
        camera: Camera2,
        viewport: Viewport,
        clip: PixelClip,
        line: &RenderLine,
    ) {
        draw_line_pixels(
            self.pixels,
            self.width,
            self.height,
            clip,
            project(camera, line.start, viewport),
            project(camera, line.end, viewport),
            line.stroke.color,
            line.stroke.width,
        );
    }

    fn draw_polygon(
        &mut self,
        camera: Camera2,
        viewport: Viewport,
        clip: PixelClip,
        polygon: &RenderPolygon,
    ) {
        if polygon.points.len() < 2 {
            return;
        }

        if polygon.points.len() <= MAX_STACK_POINTS {
            let mut points = [PixelPoint::ZERO; MAX_STACK_POINTS];
            for (output, point) in points.iter_mut().zip(&polygon.points) {
                *output = project(camera, *point, viewport);
            }
            self.draw_projected_polygon(clip, &points[..polygon.points.len()], polygon);
        } else {
            let points = polygon
                .points
                .iter()
                .map(|point| project(camera, *point, viewport))
                .collect::<Vec<_>>();
            self.draw_projected_polygon(clip, &points, polygon);
        }
    }

    fn draw_projected_polygon(
        &mut self,
        clip: PixelClip,
        points: &[PixelPoint],
        polygon: &RenderPolygon,
    ) {
        if let Some(fill) = polygon.fill {
            fill_polygon(
                self.pixels,
                self.width,
                self.height,
                clip,
                points,
                fill.color,
            );
        }

        if let Some(stroke) = polygon.stroke {
            for index in 0..points.len() {
                draw_line_pixels(
                    self.pixels,
                    self.width,
                    self.height,
                    clip,
                    points[index],
                    points[(index + 1) % points.len()],
                    stroke.color,
                    stroke.width,
                );
            }
        }
    }

    fn blit_circle_with_opacity(
        &mut self,
        source: &[Rgb8Pixel],
        source_width: u32,
        source_height: u32,
        x: i32,
        y: i32,
        opacity: f32,
    ) {
        if x >= self.width as i32 || y >= self.height as i32 {
            return;
        }

        let start_x = x.max(0) as u32;
        let start_y = y.max(0) as u32;
        let source_x = (start_x as i32 - x) as u32;
        let source_y = (start_y as i32 - y) as u32;
        let copy_width = source_width
            .saturating_sub(source_x)
            .min(self.width.saturating_sub(start_x));
        let copy_height = source_height
            .saturating_sub(source_y)
            .min(self.height.saturating_sub(start_y));
        if copy_width == 0 || copy_height == 0 {
            return;
        }

        let center_x = source_width as f32 * 0.5;
        let center_y = source_height as f32 * 0.5;
        let radius = center_x.min(center_y);
        let radius_squared = radius * radius;
        let source_right = source_x + copy_width - 1;
        let alpha = (255.0 * opacity.clamp(0.0, 1.0)).round() as u8;
        let background_blend = BackgroundBlendTable::new(alpha);

        for row in 0..copy_height {
            let source_row = source_y + row;
            let distance_y = source_row as f32 + 0.5 - center_y;
            let remaining_radius_squared = radius_squared - distance_y * distance_y;
            if remaining_radius_squared < 0.0 {
                continue;
            }

            let half_span = remaining_radius_squared.sqrt();
            let circle_left = (center_x - half_span - 0.5).ceil().max(0.0) as u32;
            let circle_right = (center_x + half_span - 0.5).floor().max(0.0) as u32;
            let left = source_x.max(circle_left);
            let right = source_right.min(circle_right);
            if left > right {
                continue;
            }

            let src_start = (source_row * source_width + left) as usize;
            let destination_x = start_x + left - source_x;
            let dst_start = ((start_y + row) * self.width + destination_x) as usize;
            let len = (right - left + 1) as usize;
            for (destination, source) in self.pixels[dst_start..dst_start + len]
                .iter_mut()
                .zip(&source[src_start..src_start + len])
            {
                if *destination == BACKGROUND {
                    *destination = background_blend.blend(*source);
                } else {
                    blend_rgb_pixel(destination, *source, alpha);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PixelPoint {
    x: f32,
    y: f32,
}

impl PixelPoint {
    const ZERO: Self = Self { x: 0.0, y: 0.0 };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PixelClip {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

impl PixelClip {
    fn from_viewport(viewport: Viewport, width: u32, height: u32) -> Option<Self> {
        let min_x = viewport.x.floor() as i32;
        let max_x = (viewport.x + viewport.width).ceil() as i32 - 1;
        let min_y = viewport.y.floor() as i32;
        let max_y = (viewport.y + viewport.height).ceil() as i32 - 1;
        Self::new(width, height, min_x, max_x, min_y, max_y)
    }

    fn new(
        width: u32,
        height: u32,
        min_x: i32,
        max_x: i32,
        min_y: i32,
        max_y: i32,
    ) -> Option<Self> {
        let min_x = min_x.max(0);
        let min_y = min_y.max(0);
        let max_x = max_x.min(width as i32 - 1);
        let max_y = max_y.min(height as i32 - 1);

        if min_x > max_x || min_y > max_y {
            None
        } else {
            Some(Self {
                min_x,
                max_x,
                min_y,
                max_y,
            })
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct WorldBounds {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl WorldBounds {
    fn intersects(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StarfieldCacheKey {
    center_x_cell: i32,
    center_y_cell: i32,
    viewport_width: u32,
    viewport_height: u32,
    camera_height_milli: u32,
    rotated: bool,
    primitive_count: usize,
    first_x_bits: u32,
    first_y_bits: u32,
    last_x_bits: u32,
    last_y_bits: u32,
}

#[derive(Debug)]
struct StarfieldVisibilityEntry {
    key: StarfieldCacheKey,
    last_used: u64,
    indices: Vec<usize>,
}

#[derive(Debug, Default)]
struct StarfieldVisibilityCache {
    entries: Vec<StarfieldVisibilityEntry>,
}

impl StarfieldVisibilityCache {
    fn clear(&mut self) {
        self.entries.clear();
    }

    fn visible_indices(
        &mut self,
        camera: Camera2,
        viewport: Viewport,
        primitives: &[RenderPrimitive],
        frame_index: u64,
    ) -> &[usize] {
        let key = starfield_cache_key(camera, viewport, primitives);
        if let Some(position) = self.entries.iter().position(|entry| entry.key == key) {
            self.entries[position].last_used = frame_index;
            return &self.entries[position].indices;
        }

        let padding = STARFIELD_CACHE_CELL_SIZE + world_units_per_pixel(camera, viewport) * 4.0;
        let bounds = if camera.rotation == 0.0 {
            camera_world_bounds(camera, viewport, padding)
        } else {
            let radius = camera
                .visible_width(viewport.aspect_ratio())
                .hypot(camera.height)
                * 0.5
                + padding;
            WorldBounds {
                min_x: camera.center.x - radius,
                max_x: camera.center.x + radius,
                min_y: camera.center.y - radius,
                max_y: camera.center.y + radius,
            }
        };
        let indices = primitives
            .iter()
            .enumerate()
            .filter_map(|(index, primitive)| {
                primitive_world_bounds(primitive, 0.0)
                    .filter(|primitive_bounds| primitive_bounds.intersects(bounds))
                    .map(|_| index)
            })
            .collect();

        if self.entries.len() >= STARFIELD_CACHE_MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(index, _)| index)
                .unwrap_or(0);
            self.entries.swap_remove(oldest);
        }

        self.entries.push(StarfieldVisibilityEntry {
            key,
            last_used: frame_index,
            indices,
        });
        &self.entries.last().expect("entry was just pushed").indices
    }
}

#[derive(Debug, Clone, Copy)]
struct RasterColor {
    pixel: Rgba8Pixel,
    opaque: bool,
}

#[derive(Debug, Clone, Copy)]
enum SpanFillMode {
    Normal,
    BackgroundFastPath { blended_background: Rgb8Pixel },
}

struct BackgroundBlendTable {
    red: [u8; 256],
    green: [u8; 256],
    blue: [u8; 256],
}

impl BackgroundBlendTable {
    fn new(alpha: u8) -> Self {
        let alpha = u32::from(alpha);
        let inverse_alpha = 255 - alpha;
        let mut table = Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
        };
        for source in 0_u16..=255 {
            let index = usize::from(source);
            let source = source as u8;
            table.red[index] = blend_channel(source, BACKGROUND.r, alpha, inverse_alpha);
            table.green[index] = blend_channel(source, BACKGROUND.g, alpha, inverse_alpha);
            table.blue[index] = blend_channel(source, BACKGROUND.b, alpha, inverse_alpha);
        }
        table
    }

    fn blend(&self, source: Rgb8Pixel) -> Rgb8Pixel {
        Rgb8Pixel {
            r: self.red[usize::from(source.r)],
            g: self.green[usize::from(source.g)],
            b: self.blue[usize::from(source.b)],
        }
    }
}

fn project(camera: Camera2, point: RenderPoint, viewport: Viewport) -> PixelPoint {
    let normalized = camera.world_to_viewport(point, viewport.aspect_ratio());
    PixelPoint {
        x: viewport.x + normalized.x * viewport.width,
        y: viewport.y + normalized.y * viewport.height,
    }
}

pub(crate) fn primitive_visible(
    camera: Camera2,
    viewport: Viewport,
    primitive: &RenderPrimitive,
) -> bool {
    let padding = world_units_per_pixel(camera, viewport) * 4.0;
    let Some(primitive_bounds) = primitive_world_bounds(primitive, padding) else {
        return false;
    };
    primitive_bounds.intersects(camera_world_bounds(camera, viewport, padding))
}

fn polygon_visible(camera: Camera2, viewport: Viewport, polygon: &RenderPolygon) -> bool {
    let padding = world_units_per_pixel(camera, viewport) * 4.0;
    let Some(bounds) = polygon_world_bounds(polygon, padding) else {
        return false;
    };
    bounds.intersects(camera_world_bounds(camera, viewport, padding))
}

fn polygon_world_bounds(polygon: &RenderPolygon, padding: f32) -> Option<WorldBounds> {
    let first = polygon.points.first()?;
    let mut bounds = WorldBounds {
        min_x: first.x,
        max_x: first.x,
        min_y: first.y,
        max_y: first.y,
    };
    for point in &polygon.points[1..] {
        bounds.min_x = bounds.min_x.min(point.x);
        bounds.max_x = bounds.max_x.max(point.x);
        bounds.min_y = bounds.min_y.min(point.y);
        bounds.max_y = bounds.max_y.max(point.y);
    }
    bounds.min_x -= padding;
    bounds.max_x += padding;
    bounds.min_y -= padding;
    bounds.max_y += padding;
    Some(bounds)
}

fn primitive_world_bounds(primitive: &RenderPrimitive, padding: f32) -> Option<WorldBounds> {
    match primitive {
        RenderPrimitive::Circle(circle) => {
            let radius = circle.radius + padding;
            Some(WorldBounds {
                min_x: circle.center.x - radius,
                max_x: circle.center.x + radius,
                min_y: circle.center.y - radius,
                max_y: circle.center.y + radius,
            })
        }
        RenderPrimitive::Line(line) => {
            let padding = padding + line.stroke.width.max(1.0);
            Some(WorldBounds {
                min_x: line.start.x.min(line.end.x) - padding,
                max_x: line.start.x.max(line.end.x) + padding,
                min_y: line.start.y.min(line.end.y) - padding,
                max_y: line.start.y.max(line.end.y) + padding,
            })
        }
        RenderPrimitive::Polygon(polygon) => polygon_world_bounds(polygon, padding),
        RenderPrimitive::Text(_) => None,
    }
}

fn camera_world_bounds(camera: Camera2, viewport: Viewport, padding: f32) -> WorldBounds {
    let bounds = camera.world_bounds(viewport.aspect_ratio());
    WorldBounds {
        min_x: bounds.min.x - padding,
        max_x: bounds.max.x + padding,
        min_y: bounds.min.y - padding,
        max_y: bounds.max.y + padding,
    }
}

fn world_units_per_pixel(camera: Camera2, viewport: Viewport) -> f32 {
    camera.height / viewport.height.max(1.0)
}

fn starfield_cache_key(
    camera: Camera2,
    viewport: Viewport,
    primitives: &[RenderPrimitive],
) -> StarfieldCacheKey {
    let (first_x_bits, first_y_bits) = primitive_first_point_bits(primitives.first());
    let (last_x_bits, last_y_bits) = primitive_first_point_bits(primitives.last());
    StarfieldCacheKey {
        center_x_cell: quantized_cell(camera.center.x),
        center_y_cell: quantized_cell(camera.center.y),
        viewport_width: viewport.width.round().max(0.0) as u32,
        viewport_height: viewport.height.round().max(0.0) as u32,
        camera_height_milli: (camera.height * 1000.0).round().max(0.0) as u32,
        rotated: camera.rotation != 0.0,
        primitive_count: primitives.len(),
        first_x_bits,
        first_y_bits,
        last_x_bits,
        last_y_bits,
    }
}

fn primitive_first_point_bits(primitive: Option<&RenderPrimitive>) -> (u32, u32) {
    match primitive {
        Some(RenderPrimitive::Polygon(polygon)) => polygon
            .points
            .first()
            .map(|point| (point.x.to_bits(), point.y.to_bits()))
            .unwrap_or_default(),
        Some(RenderPrimitive::Circle(circle)) => {
            (circle.center.x.to_bits(), circle.center.y.to_bits())
        }
        Some(RenderPrimitive::Line(line)) => (line.start.x.to_bits(), line.start.y.to_bits()),
        Some(RenderPrimitive::Text(text)) => (text.position.x.to_bits(), text.position.y.to_bits()),
        None => (0, 0),
    }
}

fn quantized_cell(value: f32) -> i32 {
    (value / STARFIELD_CACHE_CELL_SIZE).floor() as i32
}

fn span_fill_mode_for_layer(layer_z: i32, color: RenderColor) -> SpanFillMode {
    if !matches!(layer_z, SPACEWARS_SUN_LAYER | SPACEWARS_PLANET_LAYER) {
        return SpanFillMode::Normal;
    }

    let raster_color = raster_color(color);
    if raster_color.opaque {
        return SpanFillMode::Normal;
    }

    let mut blended_background = BACKGROUND;
    blend_pixel(&mut blended_background, raster_color);
    SpanFillMode::BackgroundFastPath { blended_background }
}

fn clear_pixels(pixels: &mut [Rgb8Pixel]) {
    fill_rgb_pixels(pixels, BACKGROUND);
}

fn fill_rgb_pixels(pixels: &mut [Rgb8Pixel], color: Rgb8Pixel) {
    // Rust's slice fill of three-byte RGB pixels currently compiles to scalar
    // byte/halfword stores on both x86-64 and aarch64, even in release builds.
    // Copying a small repeated pattern lets the compiler/libc use wide stores,
    // without giving up Slint's opaque RGB image path or allocating per fill.
    if pixels.len() <= RGB_FILL_BLOCK_PIXELS {
        pixels.fill(color);
        return;
    }
    let block = [color; RGB_FILL_BLOCK_PIXELS];
    for chunk in pixels.chunks_mut(block.len()) {
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
}

/// Fold a leading opaque background into the clear, only when its projected
/// rectangle covers every pixel. Keep this conservative: no strokes, partial
/// backgrounds, or multi-viewport frames. Layer storage need not be sorted.
fn opaque_frame_background(
    frame: &RenderFrame,
    viewport: Viewport,
) -> Option<(&RenderPrimitive, Rgb8Pixel)> {
    let (layer_index, layer) = frame
        .layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| !layer.primitives.is_empty())
        .min_by_key(|(_, layer)| layer.z)?;
    if frame.retained_groups.iter().any(|group| {
        frame.layers.get(group.layer).is_some_and(|group_layer| {
            group.first <= group_layer.primitives.len()
                && (group_layer.z < layer.z
                    || (group_layer.z == layer.z
                        && (group.layer < layer_index
                            || (group.layer == layer_index && group.first == 0))))
        })
    }) {
        return None;
    }
    let primitive = layer.primitives.first()?;
    let RenderPrimitive::Polygon(polygon) = primitive else {
        return None;
    };
    let color = raster_color(polygon.fill?.color);
    if !color.opaque || polygon.stroke.is_some() {
        return None;
    }
    let [a, b, c, d] = polygon.points.as_slice() else {
        return None;
    };
    let [a, b, c, d] = [a, b, c, d].map(|point| project(frame.camera, *point, viewport));
    if ![a, b, c, d]
        .iter()
        .all(|point| point.x.is_finite() && point.y.is_finite())
        || !((a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y)
            || (a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x))
    {
        return None;
    }
    let min_x = a.x.min(c.x);
    let max_x = a.x.max(c.x);
    let min_y = a.y.min(c.y);
    let max_y = a.y.max(c.y);
    // Match the scan converter: inclusive floor/ceil x spans; y samples at
    // pixel centers, including the top edge but excluding the bottom edge.
    if min_x < max_x
        && min_y < max_y
        && min_x.floor() <= 0.0
        && max_x.ceil() >= viewport.width - 1.0
        && min_y <= 0.5
        && max_y > viewport.height - 0.5
        && primitive_visible(frame.camera, viewport, primitive)
    {
        Some((primitive, rgb_pixel(color.pixel)))
    } else {
        None
    }
}

fn fill_circle_pixels(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    height: u32,
    clip: PixelClip,
    center: PixelPoint,
    radius: f32,
    color: RenderColor,
    fill_mode: SpanFillMode,
) {
    if radius <= 0.0 {
        return;
    }

    let radius_sq = radius * radius;
    let raster_color = raster_color(color);
    if circle_covers_clip(center, radius_sq, clip) {
        fill_rect(pixels, width, clip, raster_color, fill_mode);
        return;
    }

    let min_y = (center.y - radius).floor() as i32;
    let max_y = (center.y + radius).ceil() as i32;
    let Some(draw_clip) = PixelClip::new(width, height, clip.min_x, clip.max_x, min_y, max_y)
    else {
        return;
    };

    for y in draw_clip.min_y..=draw_clip.max_y {
        let dy = y as f32 + 0.5 - center.y;
        let span = (radius_sq - dy * dy).max(0.0).sqrt();
        fill_span(
            pixels,
            width,
            height,
            draw_clip,
            y,
            (center.x - span).floor() as i32,
            (center.x + span).ceil() as i32,
            raster_color,
            fill_mode,
        );
    }
}

fn stroke_circle_pixels(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    height: u32,
    clip: PixelClip,
    center: PixelPoint,
    radius: f32,
    stroke: Stroke,
) {
    if radius <= 0.0 {
        return;
    }

    let line_width = stroke.width.max(1.0);
    let outer = radius + line_width * 0.5;
    let inner = (radius - line_width * 0.5).max(0.0);
    let outer_sq = outer * outer;
    let inner_sq = inner * inner;
    let raster_color = raster_color(stroke.color);
    let Some(draw_clip) = PixelClip::new(
        width,
        height,
        clip.min_x.max((center.x - outer).floor() as i32),
        clip.max_x.min((center.x + outer).ceil() as i32),
        (center.y - outer).floor() as i32,
        (center.y + outer).ceil() as i32,
    ) else {
        return;
    };

    for y in draw_clip.min_y..=draw_clip.max_y {
        let dy = y as f32 + 0.5 - center.y;
        let outer_span = (outer_sq - dy * dy).max(0.0).sqrt();
        let left_outer = (center.x - outer_span).floor() as i32;
        let right_outer = (center.x + outer_span).ceil() as i32;

        if inner <= 0.0 || dy * dy >= inner_sq {
            fill_span(
                pixels,
                width,
                height,
                draw_clip,
                y,
                left_outer,
                right_outer,
                raster_color,
                SpanFillMode::Normal,
            );
            continue;
        }

        let inner_span = (inner_sq - dy * dy).sqrt();
        let left_inner = (center.x - inner_span).ceil() as i32;
        let right_inner = (center.x + inner_span).floor() as i32;
        fill_span(
            pixels,
            width,
            height,
            draw_clip,
            y,
            left_outer,
            left_inner,
            raster_color,
            SpanFillMode::Normal,
        );
        fill_span(
            pixels,
            width,
            height,
            draw_clip,
            y,
            right_inner,
            right_outer,
            raster_color,
            SpanFillMode::Normal,
        );
    }
}

fn fill_polygon(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    height: u32,
    clip: PixelClip,
    points: &[PixelPoint],
    color: RenderColor,
) {
    if points.len() < 3 {
        return;
    }

    let raster_color = raster_color(color);
    let min_y = points
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min)
        .floor() as i32;
    let max_y = points
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    let Some(draw_clip) = PixelClip::new(
        width,
        height,
        clip.min_x,
        clip.max_x,
        min_y.max(clip.min_y),
        max_y.min(clip.max_y),
    ) else {
        return;
    };

    // Even/odd scan conversion also supports the ceiling's concave shadow
    // envelope. Union rounded spans before blending: subpixel gaps or touching
    // boundaries must never apply the same translucent fill twice to a pixel.
    // Ordinary convex primitives keep stack scratch; only large authored
    // contours allocate, once per primitive rather than once per scanline.
    let mut stack = [0.0_f32; MAX_STACK_POINTS];
    let mut heap = Vec::new();
    let intersections: &mut [f32] = if points.len() <= MAX_STACK_POINTS {
        &mut stack[..points.len()]
    } else {
        heap.resize(points.len(), 0.0);
        &mut heap
    };
    for y in draw_clip.min_y..=draw_clip.max_y {
        let scan_y = y as f32 + 0.5;
        let mut count = 0;
        let mut start = points[points.len() - 1];
        for &end in points {
            if (start.y <= scan_y && end.y > scan_y) || (end.y <= scan_y && start.y > scan_y) {
                let t = (scan_y - start.y) / (end.y - start.y);
                intersections[count] = start.x + (end.x - start.x) * t;
                count += 1;
            }
            start = end;
        }
        let intersections = &mut intersections[..count];
        intersections.sort_by(f32::total_cmp);
        let mut pending: Option<(i32, i32)> = None;
        for pair in intersections.chunks_exact(2) {
            let span = (pair[0].floor() as i32, pair[1].ceil() as i32);
            if let Some((left, right)) = pending {
                if span.0 <= right.saturating_add(1) {
                    pending = Some((left, right.max(span.1)));
                    continue;
                }
                fill_span(
                    pixels,
                    width,
                    height,
                    draw_clip,
                    y,
                    left,
                    right,
                    raster_color,
                    SpanFillMode::Normal,
                );
            }
            pending = Some(span);
        }
        if let Some((left, right)) = pending {
            fill_span(
                pixels,
                width,
                height,
                draw_clip,
                y,
                left,
                right,
                raster_color,
                SpanFillMode::Normal,
            );
        }
    }
}

fn draw_line_pixels(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    height: u32,
    clip: PixelClip,
    start: PixelPoint,
    end: PixelPoint,
    color: RenderColor,
    line_width: f32,
) {
    if line_width <= 1.25 {
        draw_thin_line(pixels, width, clip, start, end, color);
        return;
    }

    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= f32::EPSILON {
        fill_circle_pixels(
            pixels,
            width,
            height,
            clip,
            start,
            line_width * 0.5,
            color,
            SpanFillMode::Normal,
        );
        return;
    }

    let nx = -dy / len * line_width * 0.5;
    let ny = dx / len * line_width * 0.5;
    fill_polygon(
        pixels,
        width,
        height,
        clip,
        &[
            PixelPoint {
                x: start.x + nx,
                y: start.y + ny,
            },
            PixelPoint {
                x: end.x + nx,
                y: end.y + ny,
            },
            PixelPoint {
                x: end.x - nx,
                y: end.y - ny,
            },
            PixelPoint {
                x: start.x - nx,
                y: start.y - ny,
            },
        ],
        color,
    );
}

fn draw_thin_line(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    clip: PixelClip,
    start: PixelPoint,
    end: PixelPoint,
    color: RenderColor,
) {
    let raster_color = raster_color(color);
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;

    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let x = (start.x + dx * t).round() as i32;
        let y = (start.y + dy * t).round() as i32;
        if x >= clip.min_x && y >= clip.min_y && x <= clip.max_x && y <= clip.max_y {
            paint_pixel(pixels, width, x, y, raster_color);
        }
    }
}

fn circle_covers_clip(center: PixelPoint, radius_sq: f32, clip: PixelClip) -> bool {
    [
        (clip.min_x, clip.min_y),
        (clip.max_x, clip.min_y),
        (clip.min_x, clip.max_y),
        (clip.max_x, clip.max_y),
    ]
    .into_iter()
    .all(|(x, y)| {
        let dx = x as f32 + 0.5 - center.x;
        let dy = y as f32 + 0.5 - center.y;
        dx * dx + dy * dy <= radius_sq
    })
}

fn fill_rect(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    clip: PixelClip,
    color: RasterColor,
    fill_mode: SpanFillMode,
) {
    for y in clip.min_y..=clip.max_y {
        let start = y as usize * width as usize + clip.min_x as usize;
        let end = y as usize * width as usize + clip.max_x as usize + 1;
        if color.opaque {
            fill_rgb_pixels(&mut pixels[start..end], rgb_pixel(color.pixel));
        } else {
            match fill_mode {
                SpanFillMode::BackgroundFastPath { blended_background }
                    if pixels[start..end].iter().all(|pixel| *pixel == BACKGROUND) =>
                {
                    fill_rgb_pixels(&mut pixels[start..end], blended_background);
                }
                _ => {
                    blend_rgb_span(&mut pixels[start..end], color);
                }
            }
        }
    }
}

fn fill_span(
    pixels: &mut [Rgb8Pixel],
    width: u32,
    height: u32,
    clip: PixelClip,
    y: i32,
    left: i32,
    right: i32,
    color: RasterColor,
    fill_mode: SpanFillMode,
) {
    if y < clip.min_y || y > clip.max_y || y < 0 || y >= height as i32 {
        return;
    }

    let left = left.max(clip.min_x).max(0);
    let right = right.min(clip.max_x).min(width as i32 - 1);
    if left > right {
        return;
    }

    let start = y as usize * width as usize + left as usize;
    let end = y as usize * width as usize + right as usize + 1;
    if color.opaque {
        fill_rgb_pixels(&mut pixels[start..end], rgb_pixel(color.pixel));
    } else {
        match fill_mode {
            SpanFillMode::BackgroundFastPath { blended_background }
                if pixels[start..end].iter().all(|pixel| *pixel == BACKGROUND) =>
            {
                fill_rgb_pixels(&mut pixels[start..end], blended_background);
            }
            _ => {
                blend_rgb_span(&mut pixels[start..end], color);
            }
        }
    }
}

fn paint_pixel(pixels: &mut [Rgb8Pixel], width: u32, x: i32, y: i32, color: RasterColor) {
    let index = y as usize * width as usize + x as usize;
    if color.opaque {
        pixels[index] = rgb_pixel(color.pixel);
    } else {
        blend_pixel(&mut pixels[index], color);
    }
}

fn blend_pixel(destination: &mut Rgb8Pixel, source: RasterColor) {
    blend_rgb_pixel(destination, rgb_pixel(source.pixel), source.pixel.a);
}

fn blend_rgb_span(pixels: &mut [Rgb8Pixel], source: RasterColor) {
    blend::solid_span(pixels, rgb_pixel(source.pixel), source.pixel.a);
}

fn blend_rgb_pixel(destination: &mut Rgb8Pixel, source: Rgb8Pixel, alpha: u8) {
    let alpha = u32::from(alpha);
    let inverse_alpha = 255 - alpha;
    destination.r = blend_channel(source.r, destination.r, alpha, inverse_alpha);
    destination.g = blend_channel(source.g, destination.g, alpha, inverse_alpha);
    destination.b = blend_channel(source.b, destination.b, alpha, inverse_alpha);
}

fn rgb_pixel(pixel: Rgba8Pixel) -> Rgb8Pixel {
    Rgb8Pixel {
        r: pixel.r,
        g: pixel.g,
        b: pixel.b,
    }
}

fn raster_color(color: RenderColor) -> RasterColor {
    let pixel = Rgba8Pixel {
        r: color_channel(color.r),
        g: color_channel(color.g),
        b: color_channel(color.b),
        a: color_channel(color.a),
    };
    RasterColor {
        pixel,
        opaque: pixel.a >= 250,
    }
}

fn color_channel(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn blend_channel(source: u8, destination: u8, alpha: u32, inverse_alpha: u32) -> u8 {
    ((u32::from(source) * alpha + u32::from(destination) * inverse_alpha + 127) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{
        Camera2, ClockEventKind, ClockEventProfile, Fill, RenderCircle, RenderFrame, RenderLine,
        RenderPrimitive, Scenario, Stroke,
    };

    #[test]
    fn pinpoint_shares_light_across_pixels_but_never_across_panes() {
        let mut pixels = [BACKGROUND; 6];
        let clip = PixelClip::new(6, 1, 0, 3, 0, 0).unwrap();
        let mut canvas = Canvas::new(6, 1, &mut pixels);
        for x in [1., 4.] {
            canvas.draw_pinpoint(clip, PixelPoint { x, y: 0.5 }, 0.6, RenderColor::WHITE);
        }
        assert_eq!(pixels[0], pixels[1]);
        assert!(pixels[0].r > BACKGROUND.r && pixels[0].r < 255);
        assert_eq!(pixels[2], BACKGROUND);
        assert_eq!(pixels[3], pixels[0]);
        assert_eq!(pixels[4], BACKGROUND);
    }

    #[test]
    fn ceiling_beam_pixels_blend_once_and_keep_concave_shadows() {
        // Two shadow notches, including one subpixel notch. Outward-rounded
        // spans overlap at the small notch; that pixel must still blend once.
        let points: Vec<_> = [
            (2., 2.),
            (30., 2.),
            (30., 28.),
            (20., 28.),
            (20., 10.),
            (19.8, 10.),
            (19.8, 28.),
            (12., 28.),
            (12., 12.),
            (8., 12.),
            (8., 28.),
            (2., 28.),
        ]
        .into_iter()
        .map(|(x, y)| PixelPoint { x, y })
        .collect();
        let mut pixels = vec![BACKGROUND; 32 * 32];
        let color = RenderColor::rgba(1.0, 0.87, 0.46, 0.12);
        let clip = PixelClip::new(32, 32, 0, 31, 0, 31).unwrap();
        fill_polygon(&mut pixels, 32, 32, clip, &points, color);
        let once = pixels[4 * 32 + 4];
        assert_ne!(once, BACKGROUND);
        assert!(
            pixels.iter().all(|p| *p == BACKGROUND || *p == once),
            "any brighter value is repeated alpha coverage"
        );
        assert_eq!(
            pixels[20 * 32 + 10],
            BACKGROUND,
            "opaque notch remains dark"
        );
        assert_eq!(
            pixels[20 * 32 + 20],
            once,
            "subpixel pieces share a pixel only once"
        );
    }

    #[test]
    fn ceiling_beam_actual_frames_have_no_tessellation_bands() {
        use scenario_clock::{ClockAction, ClockConfig, ClockReading, ClockScenario};
        let mut state = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                ..Default::default()
            },
            4242,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
                ClockAction::trigger_event(ClockEventKind::Grass),
            ],
            Duration::ZERO,
        );
        let color = RenderColor::rgba(1.0, 0.87, 0.46, 0.12);
        let mut renderer = RasterRenderer::new();
        // Opening, fully open with paid tissue, and partial closing. Isolate
        // only the actual authored beams; every lit pixel must have one blend.
        for target in [60, 30 * 60, 31 * 60, 32 * 60, 335 * 60] {
            while state.simulation_tick() < target {
                ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            }
            if target == 30 * 60 {
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::trigger_event(ClockEventKind::Duck)],
                    Duration::ZERO,
                );
            }
            let mut frame = ClockScenario::render_frame(&state);
            let mut count = 0;
            for layer in &mut frame.layers {
                layer.primitives.retain(|p| {
                    matches!(p, RenderPrimitive::Polygon(p)
                    if p.fill.is_some_and(|f| f.color == color))
                });
                count += layer.primitives.len();
            }
            // One outline per opening, and the openings are randomised, so
            // the count is bounded rather than fixed. Two outlines sharing a
            // pixel would blend it twice, which the band check below refuses.
            assert!(
                (1..=scenario_clock::ceiling::MAX_OPENINGS).contains(&count),
                "one coverage outline per opening, got {count}"
            );
            for (width, height) in [(320, 180), (853, 480), (1280, 720)] {
                let image = renderer.image_from_frames_with_layout(
                    &[frame.clone()],
                    Viewport::new(width as f32, height as f32),
                    FrameLayout::EqualHorizontal,
                    RasterOptions::default(),
                );
                let rgb = image.to_rgb8().unwrap();
                let lit: Vec<_> = rgb
                    .as_slice()
                    .iter()
                    .filter(|p| **p != BACKGROUND)
                    .collect();
                assert!(!lit.is_empty());
                assert!(
                    lit.iter().all(|p| *p == lit[0]),
                    "bands at tick={target}, size={width}x{height}"
                );
            }
        }
    }

    #[test]
    fn bulk_rgb_fill_matches_slice_fill_including_short_spans_and_tails() {
        for length in (0..=RGB_FILL_BLOCK_PIXELS * 3 + 1).chain([2048, 4097, 65_537]) {
            for color in [
                BACKGROUND,
                Rgb8Pixel { r: 0, g: 0, b: 0 },
                Rgb8Pixel {
                    r: 255,
                    g: 255,
                    b: 255,
                },
                Rgb8Pixel {
                    r: 13,
                    g: 127,
                    b: 230,
                },
            ] {
                // Offset spans also exercise unaligned starts and preserve guards.
                for offset in 0..4 {
                    let mut expected = vec![BACKGROUND; length + 6];
                    let mut actual = expected.clone();
                    expected[offset..offset + length].fill(color);
                    fill_rgb_pixels(&mut actual[offset..offset + length], color);
                    assert_eq!(actual, expected, "length={length}, offset={offset}");
                }
            }
        }
    }

    fn rectangle_frame(viewport: Viewport, bounds: [f32; 4], color: RenderColor) -> RenderFrame {
        let [left, top, right, bottom] = bounds;
        let point =
            |x: f32, y: f32| RenderPoint::new(x - viewport.width * 0.5, viewport.height * 0.5 - y);
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, viewport.height));
        frame.push_primitive(
            0,
            RenderPrimitive::Polygon(RenderPolygon {
                points: vec![
                    point(left, top),
                    point(right, top),
                    point(right, bottom),
                    point(left, bottom),
                ],
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
        frame
    }

    // Original clear-then-draw path, without background folding. Fill equivalence
    // is checked independently above, so this also catches buffer-reuse trails.
    fn reference_single_frame(frame: &RenderFrame, viewport: Viewport) -> Vec<Rgb8Pixel> {
        let width = viewport.width as u32;
        let height = viewport.height as u32;
        let mut pixels = vec![BACKGROUND; width as usize * height as usize];
        Canvas::new(width, height, &mut pixels).draw_frame(frame, viewport);
        pixels
    }

    #[test]
    fn material_player_timing_preserves_uncached_pixels() {
        let viewport = Viewport::new(160.0, 120.0);
        let mut frame = rectangle_frame(
            viewport,
            [4.0, 9.0, 155.0, 112.0],
            RenderColor::rgb(0.2, 0.4, 0.6),
        );
        frame.layers[0].z = SPACEWARS_PLANET_LAYER;
        // Above the legacy starfield cache threshold: the material layout must
        // retain its original uncached drawing, including resize behavior.
        for i in 0..150 {
            frame.push_primitive(
                SPACEWARS_STARFIELD_LAYER,
                RenderPrimitive::Circle(RenderCircle {
                    center: RenderPoint::new(i as f32 - 75.0, i as f32 - 40.0),
                    radius: 0.6,
                    fill: Some(Fill::new(RenderColor::rgb(1.0, 0.9, 0.7))),
                    stroke: None,
                }),
            );
        }
        for scale in [1.0, 2.0] {
            let viewport = Viewport::new(viewport.width * scale, viewport.height * scale);
            let expected = reference_single_frame(&frame, viewport);
            let mut pixels = vec![BACKGROUND; expected.len()];
            let timings = Canvas::new(viewport.width as u32, viewport.height as u32, &mut pixels)
                .draw_player_frame_timed(&frame, viewport, None);
            assert_eq!(pixels, expected);
            assert!(timings.player_views >= timings.player_sun_planets + timings.player_starfield);
            assert!(timings.player_sun_planets > Duration::ZERO);
        }
    }

    fn assert_frame_matches_reference(
        renderer: &mut RasterRenderer,
        frame: RenderFrame,
        viewport: Viewport,
    ) {
        let expected = reference_single_frame(&frame, viewport);
        let image = renderer.image_from_frames_with_layout(
            &[frame],
            viewport,
            FrameLayout::EqualHorizontal,
            RasterOptions::default(),
        );
        assert_eq!(image.to_rgb8().unwrap().as_slice(), expected);
    }

    #[test]
    fn background_folding_matches_scan_coverage_in_either_winding() {
        let viewport = Viewport::new(64.0, 64.0);
        let mut renderer = RasterRenderer::new();
        for (bounds, covers) in [
            ([0.0, 0.0, 64.0, 64.0], true),
            ([-8.0, -8.0, 72.0, 72.0], true),
            ([0.75, 0.5, 62.25, 63.75], true),
            ([1.0, 0.0, 64.0, 64.0], false),
            ([0.0, 0.75, 64.0, 64.0], false),
            ([0.0, 0.0, 62.0, 64.0], false),
            ([0.0, 0.0, 64.0, 63.5], false),
            ([32.0, 0.0, 32.0, 64.0], false),
            ([0.0, 32.0, 64.0, 32.0], false),
        ] {
            for reversed in [false, true] {
                for rotation in 0..4 {
                    let mut frame = rectangle_frame(viewport, bounds, RenderColor::GREEN);
                    let RenderPrimitive::Polygon(polygon) = &mut frame.layers[0].primitives[0]
                    else {
                        unreachable!()
                    };
                    if reversed {
                        polygon.points.reverse();
                    }
                    polygon.points.rotate_left(rotation);
                    assert_eq!(
                        opaque_frame_background(&frame, viewport).is_some(),
                        covers,
                        "{bounds:?}"
                    );
                    assert_frame_matches_reference(&mut renderer, frame, viewport);
                }
            }
        }
    }

    #[test]
    fn background_folding_rejects_transparency_strokes_and_non_rectangles() {
        let viewport = Viewport::new(64.0, 64.0);
        let mut renderer = RasterRenderer::new();
        for kind in 0..7 {
            let mut frame = rectangle_frame(viewport, [-8.0, -8.0, 72.0, 72.0], RenderColor::RED);
            let RenderPrimitive::Polygon(polygon) = &mut frame.layers[0].primitives[0] else {
                unreachable!()
            };
            match kind {
                0 => polygon.fill.as_mut().unwrap().color.a = 0.5,
                1 => polygon.fill = None,
                2 => polygon.stroke = Some(Stroke::new(RenderColor::GREEN, 2.0)),
                3 => polygon.points[0].x += 1.0,
                4 => polygon.points.swap(1, 2), // Bow tie, not a rectangle.
                5 => {
                    polygon.points.pop();
                }
                _ => polygon.points[0].x = f32::NAN,
            }
            assert!(
                opaque_frame_background(&frame, viewport).is_none(),
                "kind={kind}"
            );
            assert_frame_matches_reference(&mut renderer, frame, viewport);
        }
    }

    #[test]
    fn background_folding_respects_retained_group_draw_order() {
        use engine_common::{PolygonGeometry, RetainedPolygonGroup};
        use std::sync::Arc;

        let viewport = Viewport::new(64.0, 64.0);
        let mut renderer = RasterRenderer::new();
        let geom = Arc::new(
            PolygonGeometry::new(vec![RenderPolygon::filled(
                vec![
                    RenderPoint::new(-10.0, -10.0),
                    RenderPoint::new(10.0, -10.0),
                    RenderPoint::new(10.0, 10.0),
                    RenderPoint::new(-10.0, 10.0),
                ],
                RenderColor::GREEN,
            )])
            .unwrap(),
        );

        // Retained group on a higher layer still allows background folding.
        let mut above = rectangle_frame(viewport, [0.0, 0.0, 64.0, 64.0], RenderColor::RED);
        above.layers.push(RenderLayer::new(1));
        above.retained_groups.push(RetainedPolygonGroup {
            layer: 1,
            first: 0,
            geometry: geom.clone(),
            position: above.camera.center,
            angle: 0.0,
        });
        assert!(opaque_frame_background(&above, viewport).is_some());
        let mut above_materialized = above.clone();
        above_materialized.materialize_retained_groups();
        let expected_above = reference_single_frame(&above_materialized, viewport);
        let actual_above = renderer.image_from_frames_with_layout(
            &[above],
            viewport,
            FrameLayout::EqualHorizontal,
            RasterOptions::default(),
        );
        assert_eq!(actual_above.to_rgb8().unwrap().as_slice(), expected_above);

        // Retained group before the background (same layer first=0 or lower z) disables folding.
        for (layer_z, same_layer) in [(0, true), (-1, false)] {
            let mut before = rectangle_frame(viewport, [0.0, 0.0, 64.0, 64.0], RenderColor::RED);
            let target_layer = if same_layer {
                0
            } else {
                before.layers.push(RenderLayer::new(layer_z));
                1
            };
            before.retained_groups.push(RetainedPolygonGroup {
                layer: target_layer,
                first: 0,
                geometry: geom.clone(),
                position: before.camera.center,
                angle: 0.0,
            });
            assert!(opaque_frame_background(&before, viewport).is_none());
            let mut before_materialized = before.clone();
            before_materialized.materialize_retained_groups();
            let expected_before = reference_single_frame(&before_materialized, viewport);
            let actual_before = renderer.image_from_frames_with_layout(
                &[before],
                viewport,
                FrameLayout::EqualHorizontal,
                RasterOptions::default(),
            );
            assert_eq!(actual_before.to_rgb8().unwrap().as_slice(), expected_before);
        }
    }

    #[test]
    fn background_folding_respects_layer_order_and_resets_reused_buffers() {
        let viewport = Viewport::new(64.0, 64.0);
        let mut renderer = RasterRenderer::new();
        for _ in 0..BUFFER_COUNT + 1 {
            let mut frame = rectangle_frame(viewport, [0.0, 0.0, 64.0, 64.0], RenderColor::RED);
            frame.layers[0].z = 3;
            let mut overlay =
                rectangle_frame(viewport, [9.0, 17.0, 32.0, 40.0], RenderColor::GREEN);
            overlay.layers[0].z = 7;
            frame.layers.insert(0, overlay.layers.remove(0));
            frame.layers.insert(
                0,
                RenderLayer {
                    z: -5,
                    primitives: vec![],
                },
            );
            assert!(opaque_frame_background(&frame, viewport).is_some());
            assert_frame_matches_reference(&mut renderer, frame.clone(), viewport);
            // At equal z the earlier stored partial rectangle must draw first.
            frame.layers[1].z = 3;
            assert!(opaque_frame_background(&frame, viewport).is_none());
            assert_frame_matches_reference(&mut renderer, frame, viewport);
            let empty = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 64.0));
            assert_frame_matches_reference(&mut renderer, empty, viewport);
            let partial = rectangle_frame(viewport, [8.0, 8.0, 16.0, 16.0], RenderColor::GREEN);
            assert_frame_matches_reference(&mut renderer, partial, viewport);
        }
    }

    #[test]
    fn all_clock_effects_match_original_background_rendering() {
        use scenario_clock::{ClockAction, ClockConfig, ClockReading, ClockScenario};

        let mut renderer = RasterRenderer::new();
        // Include non-integral aspect/scaling and portrait buffers, with resize
        // and repeated image-buffer reuse across active and recovered effects.
        for (width, height) in [(160, 120), (213, 121), (96, 144)] {
            let viewport = Viewport::new(width as f32, height as f32);
            for event in ClockEventKind::ALL {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        aspect_ratio: viewport.aspect_ratio(),
                        event_profile: ClockEventProfile::Off,
                        ..Default::default()
                    },
                    7,
                );
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::set_reading(
                        ClockReading::new(8, 8, 8).unwrap(),
                    )],
                    Duration::ZERO,
                );
                let idle = ClockScenario::render_frame(&state);
                assert!(opaque_frame_background(&idle, viewport).is_some());
                assert_frame_matches_reference(&mut renderer, idle, viewport);
                let duration = state.event_duration_ticks(event);
                for tick in 0..=duration + scenario_clock::COOLDOWN_TICKS {
                    let actions = if tick == 0 {
                        vec![ClockAction::preview_event(event)]
                    } else {
                        vec![]
                    };
                    ClockScenario::step(&mut state, &actions, Duration::from_nanos(16_666_667));
                    if tick % 31 == 0
                        || tick == duration
                        || tick == duration + scenario_clock::COOLDOWN_TICKS
                    {
                        let frame = ClockScenario::render_frame(&state);
                        assert!(
                            opaque_frame_background(&frame, viewport).is_some(),
                            "event={event:?}, tick={tick}"
                        );
                        assert_frame_matches_reference(&mut renderer, frame, viewport);
                    }
                }
            }
        }
    }

    fn reference_blit_circle_with_opacity(
        destination: &mut [Rgb8Pixel],
        destination_width: u32,
        destination_height: u32,
        source: &[Rgb8Pixel],
        source_width: u32,
        source_height: u32,
        x: i32,
        y: i32,
        opacity: f32,
    ) {
        if x >= destination_width as i32 || y >= destination_height as i32 {
            return;
        }

        let start_x = x.max(0) as u32;
        let start_y = y.max(0) as u32;
        let source_x = (start_x as i32 - x) as u32;
        let source_y = (start_y as i32 - y) as u32;
        let copy_width = source_width
            .saturating_sub(source_x)
            .min(destination_width.saturating_sub(start_x));
        let copy_height = source_height
            .saturating_sub(source_y)
            .min(destination_height.saturating_sub(start_y));
        if copy_width == 0 || copy_height == 0 {
            return;
        }
        let center_x = source_width as f32 * 0.5;
        let center_y = source_height as f32 * 0.5;
        let radius_squared = center_x.min(center_y).powi(2);

        for row in 0..copy_height {
            let src_start = ((source_y + row) * source_width + source_x) as usize;
            let dst_start = ((start_y + row) * destination_width + start_x) as usize;
            let len = copy_width as usize;
            for (column, (destination, source)) in destination[dst_start..dst_start + len]
                .iter_mut()
                .zip(&source[src_start..src_start + len])
                .enumerate()
            {
                let source_pixel_x = source_x as f32 + column as f32 + 0.5;
                let source_pixel_y = source_y as f32 + row as f32 + 0.5;
                let distance_x = source_pixel_x - center_x;
                let distance_y = source_pixel_y - center_y;
                if distance_x * distance_x + distance_y * distance_y > radius_squared {
                    continue;
                }

                let alpha = (255.0 * opacity.clamp(0.0, 1.0)).round() as u8;
                let alpha_fraction = f32::from(alpha) / 255.0;
                let inverse_alpha = 1.0 - alpha_fraction;
                destination.r = (f32::from(source.r) * alpha_fraction
                    + f32::from(destination.r) * inverse_alpha)
                    .round() as u8;
                destination.g = (f32::from(source.g) * alpha_fraction
                    + f32::from(destination.g) * inverse_alpha)
                    .round() as u8;
                destination.b = (f32::from(source.b) * alpha_fraction
                    + f32::from(destination.b) * inverse_alpha)
                    .round() as u8;
            }
        }
    }

    #[test]
    fn rasterizes_filled_circle_into_image() {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        frame.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle {
                center: RenderPoint::ZERO,
                radius: 20.0,
                fill: Some(Fill::new(RenderColor::RED)),
                stroke: None,
            }),
        );

        let image = image_from_frames_with_layout(
            &[frame],
            Viewport::new(100.0, 100.0),
            FrameLayout::EqualHorizontal,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");

        assert!(
            pixels
                .as_slice()
                .iter()
                .any(|pixel| pixel.r > BACKGROUND.r && pixel.g < BACKGROUND.g)
        );
    }

    #[test]
    fn translucent_convex_polygon_blends_each_pixel_once_and_respects_its_clip() {
        let black = Rgb8Pixel { r: 0, g: 0, b: 0 };
        let mut pixels = vec![black; 64];
        let clip = PixelClip::new(8, 8, 0, 7, 2, 5).unwrap();
        fill_polygon(
            &mut pixels,
            8,
            8,
            clip,
            &[
                PixelPoint { x: 1.0, y: 1.0 },
                PixelPoint { x: 7.0, y: 1.0 },
                PixelPoint { x: 7.0, y: 7.0 },
                PixelPoint { x: 1.0, y: 7.0 },
            ],
            RenderColor {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.5,
            },
        );
        for y in 2..=5 {
            for x in 2..=6 {
                assert_eq!(
                    pixels[y * 8 + x],
                    Rgb8Pixel { r: 128, g: 0, b: 0 },
                    "pixel ({x},{y}) was blended more than once"
                );
            }
        }
        for y in [0, 1, 6, 7] {
            assert!(pixels[y * 8..y * 8 + 8].iter().all(|p| *p == black));
        }
    }

    #[test]
    fn rasterizes_filled_triangle_into_image() {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        frame.push_primitive(
            0,
            RenderPrimitive::Polygon(RenderPolygon {
                points: vec![
                    RenderPoint::new(-25.0, -25.0),
                    RenderPoint::new(25.0, -25.0),
                    RenderPoint::new(0.0, 25.0),
                ],
                fill: Some(Fill::new(RenderColor::GREEN)),
                stroke: None,
            }),
        );

        let image = image_from_frames_with_layout(
            &[frame],
            Viewport::new(100.0, 100.0),
            FrameLayout::EqualHorizontal,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");

        assert!(pixels.as_slice().iter().any(|pixel| pixel.g > BACKGROUND.g));
    }

    #[test]
    fn rasterizes_line_into_image() {
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        frame.push_primitive(
            0,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(-40.0, -40.0),
                RenderPoint::new(40.0, 40.0),
                Stroke::new(RenderColor::WHITE, 1.0),
            )),
        );

        let image = image_from_frames_with_layout(
            &[frame],
            Viewport::new(100.0, 100.0),
            FrameLayout::EqualHorizontal,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");

        assert!(pixels.as_slice().iter().any(|pixel| pixel.r > 200));
    }

    #[test]
    fn alpha_blend_changes_rgb_destination() {
        let mut pixel = BACKGROUND;
        blend_pixel(
            &mut pixel,
            raster_color(RenderColor::rgba(1.0, 0.0, 0.0, 0.5)),
        );

        assert!(pixel.r > BACKGROUND.r);
    }

    #[test]
    fn integer_blend_matches_float_reference() {
        let channels = [0, 1, 2, 31, 63, 127, 128, 191, 254, 255];
        for source in channels {
            for destination in channels {
                for alpha in 0_u32..=255 {
                    let alpha_fraction = alpha as f32 / 255.0;
                    let expected = (source as f32 * alpha_fraction
                        + destination as f32 * (1.0 - alpha_fraction))
                        .round() as u8;
                    assert_eq!(
                        blend_channel(source, destination, alpha, 255 - alpha),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn span_based_circle_blit_matches_per_pixel_reference() {
        const DESTINATION_WIDTH: u32 = 11;
        const DESTINATION_HEIGHT: u32 = 9;
        let cases = [
            (7, 5, 2, 1, 0.74),
            (8, 8, -3, -2, 0.37),
            (5, 9, 8, 6, 1.0),
            (6, 4, -8, 2, 0.0),
        ];

        for (source_width, source_height, x, y, opacity) in cases {
            let source = (0..source_width * source_height)
                .map(|index| Rgb8Pixel {
                    r: (index * 17) as u8,
                    g: (index * 31) as u8,
                    b: (index * 47) as u8,
                })
                .collect::<Vec<_>>();
            let mut expected = (0..DESTINATION_WIDTH * DESTINATION_HEIGHT)
                .map(|index| {
                    if index % 3 == 0 {
                        BACKGROUND
                    } else {
                        Rgb8Pixel {
                            r: (index * 11) as u8,
                            g: (index * 23) as u8,
                            b: (index * 37) as u8,
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut actual = expected.clone();

            reference_blit_circle_with_opacity(
                &mut expected,
                DESTINATION_WIDTH,
                DESTINATION_HEIGHT,
                &source,
                source_width,
                source_height,
                x,
                y,
                opacity,
            );
            Canvas::new(DESTINATION_WIDTH, DESTINATION_HEIGHT, &mut actual)
                .blit_circle_with_opacity(&source, source_width, source_height, x, y, opacity);

            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn background_fast_path_matches_normal_blend_on_background_span() {
        let color = RenderColor::rgba(1.0, 0.9, 0.1, 0.85);
        let raster_color = raster_color(color);
        let mut expected = vec![BACKGROUND; 8];
        let mut actual = vec![BACKGROUND; 8];
        let clip = PixelClip::new(8, 1, 0, 7, 0, 0).expect("clip should be valid");
        let mode = span_fill_mode_for_layer(SPACEWARS_SUN_LAYER, color);

        fill_span(
            &mut expected,
            8,
            1,
            clip,
            0,
            0,
            7,
            raster_color,
            SpanFillMode::Normal,
        );
        fill_span(&mut actual, 8, 1, clip, 0, 0, 7, raster_color, mode);

        assert_eq!(actual, expected);
    }

    #[test]
    fn background_fast_path_falls_back_on_non_background_span() {
        let color = RenderColor::rgba(1.0, 0.9, 0.1, 0.85);
        let raster_color = raster_color(color);
        let mut expected = vec![BACKGROUND; 8];
        let mut actual = vec![BACKGROUND; 8];
        expected[3] = Rgb8Pixel {
            r: 20,
            g: 30,
            b: 40,
        };
        actual[3] = expected[3];
        let clip = PixelClip::new(8, 1, 0, 7, 0, 0).expect("clip should be valid");
        let mode = span_fill_mode_for_layer(SPACEWARS_PLANET_LAYER, color);

        fill_span(
            &mut expected,
            8,
            1,
            clip,
            0,
            0,
            7,
            raster_color,
            SpanFillMode::Normal,
        );
        fill_span(&mut actual, 8, 1, clip, 0, 0, 7, raster_color, mode);

        assert_eq!(actual, expected);
        assert_ne!(actual[3], BACKGROUND);
    }

    #[test]
    fn large_circle_is_clipped_to_its_frame_viewport() {
        let mut left = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        left.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                80.0,
                RenderColor::RED,
            )),
        );
        let right = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));

        let image = image_from_frames_with_layout(
            &[left, right],
            Viewport::new(100.0, 50.0),
            FrameLayout::EqualHorizontal,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");
        let right_pane_pixel = pixels.as_slice()[25 * 100 + 75];

        assert_eq!(right_pane_pixel, BACKGROUND);
    }

    #[test]
    fn primitive_visibility_rejects_distant_offscreen_circle() {
        let camera = Camera2::new(RenderPoint::ZERO, 100.0);
        let viewport = Viewport::new(100.0, 100.0);
        let circle = RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(1_000.0, 1_000.0),
            5.0,
            RenderColor::WHITE,
        ));

        assert!(!primitive_visible(camera, viewport, &circle));
    }

    #[test]
    fn starfield_visibility_cache_reuses_quantized_camera_entry() {
        let camera = Camera2::new(RenderPoint::ZERO, 100.0);
        let viewport = Viewport::new(100.0, 100.0);
        let primitives = vec![
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(-1.0, -1.0),
                    RenderPoint::new(1.0, -1.0),
                    RenderPoint::new(0.0, 1.0),
                ],
                RenderColor::WHITE,
            )),
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(500.0, 500.0),
                    RenderPoint::new(501.0, 500.0),
                    RenderPoint::new(500.0, 501.0),
                ],
                RenderColor::WHITE,
            )),
        ];
        let mut cache = StarfieldVisibilityCache::default();

        assert_eq!(
            cache.visible_indices(camera, viewport, &primitives, 1),
            &[0]
        );
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(
            cache.visible_indices(
                Camera2::new(RenderPoint::new(10.0, 10.0), 100.0),
                viewport,
                &primitives,
                2
            ),
            &[0]
        );
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn primitive_count_counts_all_layers() {
        let mut frame = RenderFrame::new(Camera2::default());
        frame.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                1.0,
                RenderColor::WHITE,
            )),
        );
        frame.push_primitive(
            1,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                2.0,
                RenderColor::WHITE,
            )),
        );

        assert_eq!(primitive_count(&[frame]), 2);
    }

    #[test]
    fn raster_scale_preserves_logical_overview_cutoff() {
        assert_eq!(
            RasterOptions::for_scale(2.0).overview_minimum_object_diameter,
            render::MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER * 2.0
        );
        assert_eq!(
            RasterOptions::for_scale(f32::NAN).overview_minimum_object_diameter,
            render::MIN_SPACEWARS_OVERVIEW_OBJECT_DIAMETER
        );
    }

    #[test]
    fn spacewars_raster_overview_skips_tiny_debris() {
        let player_frames = [
            RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0)),
            RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0)),
        ];
        let mut tiny_overview = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        tiny_overview.push_primitive(
            SPACEWARS_DEBRIS_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                0.1,
                RenderColor::RED,
            )),
        );
        let mut visible_overview = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        visible_overview.push_primitive(
            SPACEWARS_DEBRIS_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                10.0,
                RenderColor::BLUE,
            )),
        );
        let frames = [
            player_frames[0].clone(),
            player_frames[1].clone(),
            tiny_overview,
            visible_overview,
        ];

        let image = image_from_frames_with_layout(
            &frames,
            Viewport::new(100.0, 100.0),
            FrameLayout::SpacewarsLocalPlay,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");
        let viewports = render::frame_viewports(
            Viewport::new(100.0, 100.0),
            frames.len(),
            FrameLayout::SpacewarsLocalPlay,
        );
        let overview_center = |viewport: Viewport| {
            let x = (viewport.x + viewport.width * 0.5).round() as usize;
            let y = (viewport.y + viewport.height * 0.5).round() as usize;
            pixels.as_slice()[y * 100 + x]
        };
        let left_overview_center = overview_center(viewports[2]);
        let right_overview_center = overview_center(viewports[3]);

        assert_eq!(left_overview_center, BACKGROUND);
        assert!(right_overview_center.b > BACKGROUND.b);
    }

    #[test]
    fn compact_minimap_placement_uses_logical_pixels_at_every_raster_scale() {
        let filled = |color| {
            let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
            frame.push_primitive(
                0,
                RenderPrimitive::Circle(RenderCircle::filled(RenderPoint::ZERO, 1000.0, color)),
            );
            frame
        };
        let viewport = Viewport::new(800.0, 480.0);
        let layout = FrameLayout::PlayerViewsWithMinimaps;
        let frames = [
            filled(RenderColor::RED),
            filled(RenderColor::RED),
            filled(RenderColor::GREEN),
            filled(RenderColor::BLUE),
            RenderFrame::default(),
        ];
        let maps = &render::frame_viewports(viewport, frames.len(), layout)[2..4];
        let mut baseline = None;
        for scale in [1.0, 0.5, 2.0, 3.0] {
            let pixels = RasterRenderer::new()
                .image_from_frames_with_layout(
                    &frames,
                    Viewport::new(viewport.width * scale, viewport.height * scale),
                    layout,
                    RasterOptions::for_scale(scale),
                )
                .to_rgb8()
                .unwrap();
            let centers: Vec<_> = maps
                .iter()
                .map(|map| {
                    let x = ((map.x + map.width * 0.5) * scale).round() as usize;
                    let y = ((map.y + map.height * 0.5) * scale).round() as usize;
                    pixels.as_slice()[y * pixels.width() as usize + x]
                })
                .collect();
            assert!(
                centers[0].g > 150 && centers[1].b > 150,
                "maps moved at scale {scale}"
            );
            if let Some(baseline) = &baseline {
                assert_eq!(&centers, baseline);
            } else {
                baseline = Some(centers);
            }
            for map in maps {
                let x = (map.x * scale) as usize;
                let y = (map.y * scale) as usize;
                assert_eq!(
                    pixels.as_slice()[y * pixels.width() as usize + x],
                    Rgb8Pixel { r: 255, g: 0, b: 0 }
                );
            }
        }
    }

    #[test]
    fn single_player_minimap_has_one_translucent_backing_and_keeps_its_corners_clear() {
        let camera = Camera2::new(RenderPoint::ZERO, 100.0);
        let mut player = RenderFrame::new(camera);
        player.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                100.0,
                RenderColor::RED,
            )),
        );
        let mut minimap = RenderFrame::new(camera);
        let frames = [player.clone(), minimap.clone()];
        let viewport = Viewport::new(100.0, 100.0);
        let layout = FrameLayout::PlayerViewsWithMinimaps;
        let pane = render::frame_viewports(viewport, 2, layout)[1];
        let x = (pane.x + pane.width * 0.5).round() as usize;
        let y = (pane.y + pane.height * 0.5).round() as usize;
        let mut renderer = RasterRenderer::new();
        let empty = renderer
            .image_from_frames_with_layout(&frames, viewport, layout, RasterOptions::default())
            .to_rgb8()
            .unwrap();
        let backing = empty.as_slice()[y * 100 + x];
        assert!(backing.r > BACKGROUND.r && backing.r < 255);
        assert_eq!(
            empty.as_slice()[pane.y as usize * 100 + pane.x as usize].r,
            255
        );
        // Opaque overlapping items are composited within the map, not individually
        // faded over the player. The top item completely hides the lower one.
        for color in [RenderColor::GREEN, RenderColor::BLUE] {
            minimap.push_primitive(
                0,
                RenderPrimitive::Circle(RenderCircle::filled(RenderPoint::ZERO, 15.0, color)),
            );
        }
        let layered = renderer
            .image_from_frames_with_layout(
                &[player, minimap],
                viewport,
                layout,
                RasterOptions::default(),
            )
            .to_rgb8()
            .unwrap();
        let center = layered.as_slice()[y * 100 + x];
        assert!(center.r > 0 && center.b > 150);
        assert_eq!(center.g, 0);
    }

    #[test]
    fn spacewars_raster_minimap_blends_over_player_view() {
        let mut player = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0));
        player.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::ZERO,
                100.0,
                RenderColor::RED,
            )),
        );
        let frames = [
            player.clone(),
            player,
            RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0)),
            RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.0)),
        ];

        let image = image_from_frames_with_layout(
            &frames,
            Viewport::new(100.0, 100.0),
            FrameLayout::SpacewarsLocalPlay,
        );
        let pixels = image.to_rgb8().expect("raster image should be rgb8");
        let minimap = render::frame_viewports(
            Viewport::new(100.0, 100.0),
            frames.len(),
            FrameLayout::SpacewarsLocalPlay,
        )[2];
        let x = (minimap.x + minimap.width * 0.5).round() as usize;
        let y = (minimap.y + minimap.height * 0.5).round() as usize;
        let blended = pixels.as_slice()[y * 100 + x];
        let corner_x = minimap.x.ceil() as usize;
        let corner_y = minimap.y.ceil() as usize;
        let unobscured_corner = pixels.as_slice()[corner_y * 100 + corner_x];

        assert!(blended.r > BACKGROUND.r);
        assert!(blended.r < 255);
        assert_eq!(unobscured_corner.r, 255);
    }
}
