//! Stars at three depths, with a fixed dot size through zooms.

use engine_common::{
    RenderCircle, RenderColor, RenderFrame, RenderLayer, RenderPoint, RenderPrimitive, Starfield,
};

use crate::render::PINPOINT_LAYER;

const HEIGHT: f32 = 720.;
const TILE: f32 = 1024.;
const COUNT: usize = 235;
// Pixels per metre of travel at the reference height. Keep the distant sky's original drift.
const FAR_DRIFT: f32 = 0.045;
const MIDDLE_DRIFT: f32 = 0.30;
const NEAR_DRIFT: f32 = 0.90;

struct Star {
    x: f32,
    y: f32,
    radius: f32,
    pixels_per_metre: f32,
    color: RenderColor,
}

pub(super) struct Pinpoints(Box<[Star]>);

impl Pinpoints {
    pub(super) fn new(seed: u64, setting: Starfield) -> Option<Self> {
        let gain = match setting {
            Starfield::Off => return None,
            Starfield::Dim => 0.5,
            Starfield::Normal => 1.,
            Starfield::Bright => 1.35,
        };
        // Use the Pinpoints preview's Mulberry32 sequence, isolated from the
        // match RNG. Fold in the upper half for full-width match seeds.
        let mut state = ((seed ^ (seed >> 32)) as u32)
            .wrapping_mul(87)
            .wrapping_add(2473);
        let mut random = || {
            state = state.wrapping_add(0x6d2b_79f5);
            let mut t = (state ^ (state >> 15)).wrapping_mul(state | 1);
            t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
            (t ^ (t >> 14)) as f32 / 4_294_967_296.
        };
        let stars = (0..COUNT)
            .map(|_| {
                let x = random() * TILE;
                let y = random() * TILE;
                // Reusing the size sample preserves the seeded pattern and
                // reserves fast motion for the largest dots.
                let size = random();
                let radius = 0.56 + size.powi(2) * 0.73;
                let pixels_per_metre = if size < 0.60 {
                    FAR_DRIFT
                } else if size < 0.85 {
                    MIDDLE_DRIFT
                } else {
                    NEAR_DRIFT
                };
                let alpha = ((0.34 + random() * 0.52) * gain).min(1.);
                Star {
                    x,
                    y,
                    radius,
                    pixels_per_metre,
                    color: RenderColor::rgba(219. / 255., 231. / 255., 245. / 255., alpha),
                }
            })
            .collect();
        Some(Self(stars))
    }

    pub(super) fn draw(&self, frame: &mut RenderFrame, aspect: f32, anchor: RenderPoint) {
        let center = frame.camera.center;
        let units = frame.camera.height / HEIGHT;
        // Align the centre of the tile with the preview's world origin.
        let dx = anchor.x - 1000.;
        let dy = anchor.y - 1000.;
        // When the camera pans to frame an opponent, move all depths together
        // so the pan doesn't look like the ship accelerating.
        let pan_x = (center.x - anchor.x) * FAR_DRIFT;
        let pan_y = (center.y - anchor.y) * FAR_DRIFT;
        let view_half_width = 0.5 * (HEIGHT * aspect).min(8. * TILE);
        let view_half_height = HEIGHT * 0.5;
        let (half_width, half_height) = if frame.camera.rotation == 0.0 {
            (view_half_width, view_half_height)
        } else {
            let (sin, cos) = libm::sincosf(frame.camera.rotation);
            let s = sin.abs();
            let c = cos.abs();
            (
                (view_half_width * c + view_half_height * s).min(4. * TILE),
                (view_half_width * s + view_half_height * c).min(4. * TILE),
            )
        };
        let mut layer = RenderLayer::new(PINPOINT_LAYER);
        layer.primitives.reserve(
            (COUNT as f32 * (2. * half_width / TILE).max(1.) * (2. * half_height / TILE).max(1.))
                as usize,
        );
        for star in &self.0 {
            let edge_y = half_height + star.radius;
            let edge_x = half_width + star.radius;
            let y_base = star.y - TILE * 0.5 + dy * star.pixels_per_metre + pan_y;
            let mut y = (y_base + edge_y).rem_euclid(TILE) - edge_y;
            while y <= edge_y {
                let mut x = (star.x - TILE * 0.5 - dx * star.pixels_per_metre - pan_x + edge_x)
                    .rem_euclid(TILE)
                    - edge_x;
                while x <= edge_x {
                    let at = RenderPoint::new(center.x + x * units, center.y - y * units);
                    layer
                        .primitives
                        .push(RenderPrimitive::Circle(RenderCircle::filled(
                            at,
                            star.radius * units,
                            star.color,
                        )));
                    x += TILE;
                }
                y += TILE;
            }
        }
        // Appending preserves the indices in the terrain geometry hints.
        frame.push_layer(layer);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MATCH_REGISTRATION, ScenarioStartMode, Settings, Viewport};
    use super::*;
    use engine_common::Camera2;

    #[test]
    fn travel_separates_the_depths_but_framing_moves_them_together() {
        let mut sky = Pinpoints::new(7, Starfield::Normal).unwrap();
        // Put the seeded dots at the same starting point so we can measure
        // their displacement without losing any across the edge of a pane.
        for star in &mut sky.0 {
            star.x = TILE * 0.5;
            star.y = TILE * 0.5;
        }
        sky.0.sort_by(|a, b| a.radius.total_cmp(&b.radius));

        // The camera moved 100 m right and 100 m down. At the reference
        // height, one world unit in the resulting frame is one pixel.
        let center = RenderPoint::new(1100., 900.);
        let check = |anchor, drift: [f32; 3]| {
            let mut frame = RenderFrame::new(Camera2::new(center, HEIGHT));
            sky.draw(&mut frame, 1., anchor);
            let dots = &frame.layers[0].primitives;
            assert_eq!(dots.len(), COUNT);
            for (index, pixels) in [0, COUNT * 3 / 4, COUNT - 1].into_iter().zip(drift) {
                let RenderPrimitive::Circle(dot) = &dots[index] else {
                    panic!("expected a star");
                };
                assert!((dot.center.x - (center.x - pixels)).abs() < 0.001);
                assert!((dot.center.y - (center.y + pixels)).abs() < 0.001);
            }
        };
        check(center, [4.5, 30., 90.]);
        check(RenderPoint::new(1000., 1000.), [4.5; 3]);
        check(RenderPoint::new(1050., 950.), [4.5, 17.25, 47.25]);
    }

    #[test]
    fn preview_stars_track_translation_but_hold_size_through_zoom() {
        let sky = Pinpoints::new(7, Starfield::Normal).unwrap();
        let sample = |x, y, height| {
            let camera = Camera2::new(RenderPoint::new(x, y), height);
            let mut frame = RenderFrame::new(camera);
            let aspect = 640. / HEIGHT;
            sky.draw(&mut frame, aspect, camera.center);
            let dots = &frame.layers[0].primitives;
            let RenderPrimitive::Circle(dot) = &dots[0] else {
                panic!()
            };
            let at = camera.world_to_viewport(dot.center, aspect);
            (
                dots.len(),
                at.x * 640.,
                at.y * HEIGHT,
                dot.radius * HEIGHT / height,
            )
        };
        let (count, x, y, r) = sample(1000., 1000., 720.);
        assert_eq!(count, 104);
        assert!((x - 189.55).abs() < 0.01 && (y - 149.81).abs() < 0.01);
        let (_, nx, ny, nr) = sample(1100., 900., 44.);
        assert!((nx - x + 4.5).abs() < 0.01 && (ny - y + 4.5).abs() < 0.01);
        assert!((r - nr).abs() < 0.001);
        let (_, wrapped, _, _) = sample(1000. - TILE / FAR_DRIFT, 1000., 720.);
        assert!((wrapped - x).abs() < 0.01);
    }

    #[test]
    fn brightness_only_changes_the_player_backgrounds() {
        let viewport = Viewport::new(1280., 720.);
        let views = |setting| {
            let mut settings = Settings::default();
            settings.spacewars_match.starfield = setting;
            MATCH_REGISTRATION
                .create(7, &settings, viewport, ScenarioStartMode::Normal)
                .unwrap()
                .render_frames(viewport)
        };
        let off = views(Starfield::Off);
        assert_eq!(off.len(), 5);
        assert!(
            off.iter()
                .flat_map(|frame| &frame.layers)
                .all(|layer| layer.z != PINPOINT_LAYER)
        );
        let mut previous = 0.;
        for setting in [Starfield::Dim, Starfield::Normal, Starfield::Bright] {
            let mut frames = views(setting);
            let mut light = 0.;
            for frame in &mut frames[..2] {
                let sky = frame.layers.pop().unwrap();
                assert_eq!(sky.z, PINPOINT_LAYER);
                assert!(!sky.primitives.is_empty());
                for dot in sky.primitives {
                    let RenderPrimitive::Circle(dot) = dot else {
                        panic!()
                    };
                    light += dot.fill.unwrap().color.a;
                }
            }
            assert_eq!(frames, off);
            assert!(light > previous);
            previous = light;
        }
    }
}
