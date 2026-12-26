//! Blend a complete atmospheric shell once per pixel, even when a planet
//! fills both panes. Incomplete or edited runs keep the ordinary circle path.
use super::*;
use scenario_spacewars::surface_sortie::{ATMOSPHERE_BANDS, ATMOSPHERE_LAYER};

type Bands = [RenderPrimitive; ATMOSPHERE_BANDS];

struct Fade {
    center: RenderPoint,
    outer: f32,
    height: f32,
    color: RenderColor,
}

impl Fade {
    fn from_bands(bands: &Bands) -> Option<Self> {
        let RenderPrimitive::Circle(first) = &bands[0] else {
            return None;
        };
        let RenderPrimitive::Circle(last) = &bands[ATMOSPHERE_BANDS - 1] else {
            return None;
        };
        let step = (first.radius - last.radius) / (ATMOSPHERE_BANDS - 1) as f32;
        if !step.is_finite() || step <= 0.0 || step >= last.radius {
            return None;
        }
        let mut color = first.fill?.color;
        let first_alpha = color.a;
        color.a = 0.0;
        for (i, primitive) in bands.iter().enumerate() {
            let RenderPrimitive::Circle(disk) = primitive else {
                return None;
            };
            let c = disk.fill?.color;
            if !disk.radius.is_finite()
                || disk.center != first.center
                || disk.stroke.is_some()
                || (disk.radius - (first.radius - step * i as f32)).abs() > 0.001
                || (c.r, c.g, c.b) != (color.r, color.g, color.b)
                || !(0.0..=1.0).contains(&c.a)
            {
                return None;
            }
            color.a += (1.0 - color.a) * c.a;
            let depth = (i + 1) as f32;
            if (color.a - first_alpha * depth * depth).abs() > 0.0001 {
                return None;
            }
        }
        Some(Self {
            center: first.center,
            outer: first.radius,
            height: step * ATMOSPHERE_BANDS as f32,
            color,
        })
    }
}

impl Canvas<'_> {
    pub(super) fn draw_atmospheres(
        &mut self,
        camera: Camera2,
        viewport: Viewport,
        layer: &RenderLayer,
        clip: PixelClip,
    ) -> bool {
        if layer.z != ATMOSPHERE_LAYER {
            return false;
        }
        let _timer = scenario_spacewars::atmosphere::profiling::RASTER.start();
        let (runs, tail) = layer.primitives.as_chunks::<ATMOSPHERE_BANDS>();
        if !tail.is_empty() {
            return false;
        }
        // Validate everything before touching the target, so a fallback never
        // blends a partially drawn layer twice.
        let Some(fades) = runs
            .iter()
            .map(Fade::from_bands)
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for fade in fades {
            let center = project(camera, fade.center, viewport);
            let scale = viewport.height / camera.height;
            let outer = fade.outer * scale;
            let inverse_height = 1.0 / (fade.height * scale);
            let rgb = rgb_pixel(raster_color(fade.color).pixel);
            let top = clip.min_y.max((center.y - outer).floor() as i32);
            let bottom = clip.max_y.min((center.y + outer).ceil() as i32);
            for y in top..=bottom {
                let dy = y as f32 + 0.5 - center.y;
                let half = (outer * outer - dy * dy).max(0.0).sqrt();
                let left = clip.min_x.max((center.x - half).floor() as i32);
                let right = clip.max_x.min((center.x + half).ceil() as i32);
                if left > right {
                    continue;
                }
                let row = y as usize * self.width as usize;
                for (offset, pixel) in self.pixels[row + left as usize..=row + right as usize]
                    .iter_mut()
                    .enumerate()
                {
                    let dx = (left as usize + offset) as f32 + 0.5 - center.x;
                    let depth =
                        ((outer - (dx * dx + dy * dy).sqrt()) * inverse_height).clamp(0.0, 1.0);
                    let alpha = (255.0 * fade.color.a * depth * depth + 0.5) as u8;
                    blend_rgb_pixel(pixel, rgb, alpha);
                }
            }
        }
        true
    }
}

#[test]
fn atmosphere_fade_is_smooth_clipped_and_falls_back_before_drawing() {
    use scenario_spacewars::surface_sortie::SurfaceSortieScenario;

    let mut state = SurfaceSortieScenario::init_material_match(7);
    state.enable_seeded_atmospheres(7);
    let mut frame = SurfaceSortieScenario::player_frame(&state, 0);
    let layer = frame
        .layers
        .iter_mut()
        .find(|l| l.z == ATMOSPHERE_LAYER)
        .unwrap();
    let field = state.atmosphere_field().unwrap();
    let shell = field.layers()[0];
    let height = shell.profile.v1().height;
    // Centre the test pane halfway up the first shell, with exactly 160
    // pixels from the nominal surface to the top of the air.
    let center = RenderPoint::new(shell.center.x + shell.radius + height * 0.5, shell.center.y);
    let camera = Camera2::new(center, height * 201.0 / 160.0);
    let view = Viewport::new(201.0, 201.0);
    let clip = PixelClip::new(201, 201, 15, 200, 100, 100).unwrap();
    let mut pixels = vec![BACKGROUND; 201 * 201];
    let mut canvas = Canvas::new(201, 201, &mut pixels);
    assert!(canvas.draw_atmospheres(camera, view, layer, clip));
    let row = &canvas.pixels[201 * 100..201 * 101];
    assert_eq!(row[14], BACKGROUND);
    assert_eq!(row[180], BACKGROUND);
    assert!(row[20].r > row[100].r && row[100].r > row[179].r);
    assert!(
        row[20..=180]
            .windows(2)
            .all(|p| p[0].r >= p[1].r && p[0].r - p[1].r <= 2)
    );

    // A changed second planet must leave the first untouched for the fallback.
    let RenderPrimitive::Circle(last) = layer.primitives.last_mut().unwrap() else {
        unreachable!()
    };
    last.fill = None;
    canvas.pixels.fill(BACKGROUND);
    assert!(!canvas.draw_atmospheres(camera, view, layer, clip));
    assert!(canvas.pixels.iter().all(|&p| p == BACKGROUND));
}
