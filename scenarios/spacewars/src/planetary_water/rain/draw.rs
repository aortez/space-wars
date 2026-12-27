//! A scalloped crown above a darker rain shelf. The base follows the
//! same arc as the raindrop origins, behind the terrain and players.
use super::*;
use crate::{PLANET_LAYER, render_point};
use engine_common::{RenderColor, RenderPolygon, RenderPrimitive};

impl Cloud {
    pub(in crate::planetary_water) fn draw(&self, pool: &PolarPlanet, frame: &mut RenderFrame) {
        let fill = (pool.cloud_volume() / self.target).clamp(0., 1.);
        if fill <= 0. {
            return;
        }
        let scale = fill.sqrt();
        let angle = self.angle();
        let dark = if self.raining { scale } else { fill };
        let mut layer = |outline: &[(f64, f64)], clear: [f64; 3], storm: [f64; 3]| {
            let [r, g, b] =
                std::array::from_fn(|i| ((clear[i] + (storm[i] - clear[i]) * dark) / 255.) as f32);
            let points = outline
                .iter()
                .map(|&(x, y)| {
                    render_point(
                        pool.pose()
                            .world_point(self.radius + y * scale, angle - x * scale / self.radius),
                    )
                })
                .collect();
            frame.push_primitive(
                PLANET_LAYER - 3,
                RenderPrimitive::Polygon(RenderPolygon::filled(points, RenderColor::rgb(r, g, b))),
            );
        };
        layer(
            &[
                (-10., 0.4),
                (-9.6, 1.1),
                (-8.9, 1.4),
                (-7.7, 1.4),
                (-7.3, 2.4),
                (-6.3, 3.1),
                (-5.1, 3.3),
                (-4.3, 3.1),
                (-3.9, 4.1),
                (-2.8, 5.1),
                (-1.5, 5.6),
                (-0.2, 5.6),
                (1.1, 5.2),
                (2.1, 4.3),
                (2.6, 3.2),
                (3.5, 3.6),
                (4.7, 3.5),
                (5.7, 2.8),
                (6.1, 1.9),
                (7.3, 2.),
                (8.3, 1.5),
                (8.8, 0.8),
                (10., 0.6),
                (10.5, 0.1),
                (7.2, -0.2),
                (4., -0.1),
                (1.7, -0.5),
                (-2.1, -0.3),
                (-4.6, -0.6),
                (-8., 0.),
            ],
            [208., 225., 243.],
            [119., 146., 178.],
        );
        layer(
            &[
                (-9.8, 0.4),
                (-7.9, 0.6),
                (-6.7, 1.2),
                (-5., 1.2),
                (-4.1, 0.9),
                (-3.3, 1.7),
                (-1.8, 2.1),
                (-0.4, 1.9),
                (0.6, 1.2),
                (2., 1.4),
                (3.3, 1.),
                (3.9, 0.6),
                (6.1, 1.),
                (7.5, 0.6),
                (8.8, 0.5),
                (10.4, 0.1),
                (7.2, -0.2),
                (4., -0.1),
                (1.7, -0.5),
                (-2.1, -0.3),
                (-4.6, -0.6),
                (-8., 0.),
            ],
            [151., 183., 216.],
            [64., 87., 124.],
        );
        layer(
            &[
                (-7.7, 1.4),
                (-7.3, 2.4),
                (-6.3, 3.1),
                (-5.1, 3.3),
                (-4.3, 3.1),
                (-3.9, 4.1),
                (-2.8, 5.1),
                (-1.5, 5.6),
                (-0.2, 5.6),
                (1.1, 5.2),
                (2.1, 4.3),
                (0.9, 4.8),
                (-0.5, 4.9),
                (-2., 4.4),
                (-3., 3.5),
                (-3.5, 2.3),
                (-4.9, 2.7),
                (-6.3, 2.6),
            ],
            [255., 248., 229.],
            [182., 204., 228.],
        );
        layer(
            &[
                (2.6, 3.2),
                (3.5, 3.6),
                (4.7, 3.5),
                (5.7, 2.8),
                (6.1, 1.9),
                (5., 2.8),
                (3.8, 3.),
            ],
            [255., 248., 229.],
            [182., 204., 228.],
        );
    }
}
