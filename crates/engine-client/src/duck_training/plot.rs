//! The fitness plot follows DirtSim's: a line for the champion, a line for the
//! population mean, and a marker at each new champion. It is drawn into an
//! image because the software renderer does not draw Slint paths.
use super::Trend;
use slint::{Rgba8Pixel, SharedPixelBuffer};

const BEST: [u8; 3] = [0xb9, 0xc3, 0xcb];
const MEAN: [u8; 3] = [0x66, 0xbb, 0xff];
const NEW: [u8; 3] = [0xff, 0x4f, 0xa3];
const GRID: [u8; 3] = [0x1b, 0x2b, 0x39];
const MIX: [u8; 3] = [0x82, 0x9d, 0x9d];
/// Logical pixels between the image's edge and the plotted values, so the
/// markers at the edges stay whole.
const INSET: f32 = 5.;

/// A whole run fits in at most this many points, and in one point per two
/// logical pixels of plot width. Longer runs merge neighboring generations.
const POINTS: usize = 200;

#[derive(Debug, PartialEq)]
pub(super) struct Plot {
    /// The champion's value and the population mean per course, for each point.
    pub points: Vec<[f64; 2]>,
    /// Points with a new champion. A run without validation marks each new
    /// high of the plotted term, as DirtSim does.
    pub marks: Vec<usize>,
    /// Where the course mix changed, as fractions of the plotted width.
    pub mix_changes: Vec<f32>,
    pub maximum: f64,
    /// The champion line shows validation scores.
    pub validated: bool,
}

struct Point {
    champion: f64,
    mean: f64,
    mark: bool,
    validated: bool,
}

/// The plot of one term for a plot `width` logical pixels wide.
pub(super) fn plot(history: &[Trend], term: usize, width: f32) -> Plot {
    let per_course = |value: f64, courses: usize| value / courses.max(1) as f64;
    let mut high = f64::NEG_INFINITY;
    let generations: Vec<Point> = history
        .iter()
        .map(|g| {
            let (champion, mark) = match g.validation {
                Some((terms, promoted)) => {
                    // A run that stops validating counts new highs from there.
                    high = f64::NEG_INFINITY;
                    (terms[term], promoted)
                }
                None => {
                    let best = per_course(g.best[term], g.cases);
                    let new = best > high;
                    high = high.max(best);
                    (best, new)
                }
            };
            Point {
                champion,
                mean: per_course(g.mean[term], g.cases),
                mark,
                validated: g.validation.is_some(),
            }
        })
        .collect();
    let budget = ((width / 2.) as usize).clamp(2, POINTS);
    let chunk = generations.len().div_ceil(budget).max(1);
    let points: Vec<[f64; 2]> = generations
        .chunks(chunk)
        .map(|c| {
            // A promotion can lower the plotted term, so a validated point
            // shows the champion at its end. A training best shows the peak.
            let last = &c[c.len() - 1];
            let champion = if last.validated {
                last.champion
            } else {
                c.iter()
                    .map(|g| g.champion)
                    .fold(f64::NEG_INFINITY, f64::max)
            };
            [
                champion,
                c.iter().map(|g| g.mean).sum::<f64>() / c.len() as f64,
            ]
        })
        .collect();
    let marks = generations
        .chunks(chunk)
        .enumerate()
        .filter(|(_, c)| c.iter().any(|g| g.mark))
        .map(|(i, _)| i)
        .collect();
    // A change between generations g-1 and g sits halfway between them.
    let span = (chunk * points.len().saturating_sub(1)).max(1) as f32;
    let mix_changes = history
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0].mix != pair[1].mix)
        .map(|(i, _)| ((i + 1) as f32 - chunk as f32 / 2.) / span)
        .map(|x| x.clamp(0., 1.))
        .collect();
    Plot {
        maximum: points.iter().flatten().fold(0., |a: f64, b| a.max(*b)),
        points,
        marks,
        mix_changes,
        validated: history.last().is_some_and(|g| g.validation.is_some()),
    }
}

/// The plot's top value in at most five characters, so it fits its column:
/// whole numbers from 100, one decimal from 10, two below that, and "<0.01"
/// when two decimals would round to zero.
pub(super) fn scale_label(value: f64) -> String {
    let text = match value {
        v if v >= 99.5 => return format!("{v:.0}"),
        v if v >= 9.995 => format!("{v:.1}"),
        v if v >= 0.005 => format!("{v:.2}"),
        _ => return "<0.01".into(),
    };
    text.trim_end_matches('0').trim_end_matches('.').into()
}

impl Plot {
    /// A point's position as fractions of the plot, from the top left.
    pub fn position(&self, point: usize, value: f64) -> (f32, f32) {
        let x = if self.points.len() > 1 {
            point as f32 / (self.points.len() - 1) as f32
        } else {
            0.5
        };
        let y = if self.maximum > 0. {
            1. - (value / self.maximum) as f32
        } else {
            1.
        };
        (x, y)
    }

    /// The grid, course mix changes, lines and markers on a transparent image
    /// of the given size in physical pixels.
    pub fn image(&self, width: u32, height: u32, scale: f32) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut canvas = Canvas {
            pixels: SharedPixelBuffer::new(width, height),
            width: width as usize,
            height: height as usize,
        };
        let (w, h, inset) = (width as f32, height as f32, INSET * scale);
        let at = |(x, y): (f32, f32)| (inset + x * (w - 2. * inset), inset + y * (h - 2. * inset));
        // A plot with nothing to show leaves room for the view's message.
        if self.maximum <= 0. {
            return canvas.pixels;
        }
        // Hairlines are one pixel wide per unit of scale. An odd width stays
        // sharp centered on a pixel, and an even one on a pixel edge.
        let odd = scale.round() as i32 % 2 == 1;
        let center = |v: f32| if odd { v.floor() + 0.5 } else { v.round() };
        let rows = [0., 0.5, 1.].map(|y| center(at((0., y)).1));
        canvas.segments(rows.map(|y| [(0., y), (w, y)]), 0.5 * scale, GRID);
        let columns = self.mix_changes.iter().map(|&x| center(at((x, 0.)).0));
        canvas.segments(columns.map(|x| [(x, 0.), (x, h)]), 0.5 * scale, MIX);
        for (series, color) in [(1, MEAN), (0, BEST)] {
            let mut line: Vec<_> = (0..self.points.len())
                .map(|i| at(self.position(i, self.points[i][series])))
                .collect();
            if let [(_, y)] = line[..] {
                line = vec![(inset, y), (w - inset, y)];
            }
            canvas.segments(line.windows(2).map(|pair| [pair[0], pair[1]]), scale, color);
        }
        let marks = self
            .marks
            .iter()
            .map(|&i| at(self.position(i, self.points[i][0])));
        canvas.discs(marks, 4. * scale, NEW);
        canvas.pixels
    }
}

struct Canvas {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    width: usize,
    height: usize,
}

impl Canvas {
    /// Lays one color over the image with the given coverage of each pixel.
    fn paint(&mut self, coverage: &[f32], color: [u8; 3]) {
        for (pixel, &alpha) in self.pixels.make_mut_slice().iter_mut().zip(coverage) {
            if alpha <= 0. {
                continue;
            }
            let below = f32::from(pixel.a) / 255.;
            let total = alpha + below * (1. - alpha);
            let mix = |top: u8, under: u8| {
                ((f32::from(top) * alpha + f32::from(under) * below * (1. - alpha)) / total).round()
                    as u8
            };
            *pixel = Rgba8Pixel::new(
                mix(color[0], pixel.r),
                mix(color[1], pixel.g),
                mix(color[2], pixel.b),
                (255. * total).round() as u8,
            );
        }
    }

    /// The pixels within `reach` of a shape, with each pixel's coverage by it.
    fn cover(
        &self,
        coverage: &mut [f32],
        (left, top, right, bottom): (f32, f32, f32, f32),
        distance: impl Fn(f32, f32) -> f32,
        reach: f32,
    ) {
        let x0 = (left - reach - 1.).floor().max(0.) as usize;
        let y0 = (top - reach - 1.).floor().max(0.) as usize;
        let x1 = ((right + reach + 1.).ceil().max(0.) as usize).min(self.width);
        let y1 = ((bottom + reach + 1.).ceil().max(0.) as usize).min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = distance(x as f32 + 0.5, y as f32 + 0.5);
                let c = (reach + 0.5 - d).clamp(0., 1.);
                let cell = &mut coverage[y * self.width + x];
                *cell = cell.max(c);
            }
        }
    }

    /// Line segments of one half width and color. Where they meet or cross,
    /// the color is laid down once.
    fn segments(
        &mut self,
        segments: impl IntoIterator<Item = [(f32, f32); 2]>,
        half: f32,
        color: [u8; 3],
    ) {
        let mut coverage = vec![0.; self.width * self.height];
        for [(ax, ay), (bx, by)] in segments {
            let (dx, dy) = (bx - ax, by - ay);
            let length = dx * dx + dy * dy;
            let distance = |x: f32, y: f32| {
                let t = if length > 0. {
                    (((x - ax) * dx + (y - ay) * dy) / length).clamp(0., 1.)
                } else {
                    0.
                };
                (x - ax - t * dx).hypot(y - ay - t * dy)
            };
            let bounds = (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
            self.cover(&mut coverage, bounds, distance, half);
        }
        self.paint(&coverage, color);
    }

    /// Discs of one radius and color. Where they overlap, the color is laid
    /// down once.
    fn discs(
        &mut self,
        centers: impl IntoIterator<Item = (f32, f32)>,
        radius: f32,
        color: [u8; 3],
    ) {
        let mut coverage = vec![0.; self.width * self.height];
        for (cx, cy) in centers {
            let distance = |x: f32, y: f32| (x - cx).hypot(y - cy);
            self.cover(&mut coverage, (cx, cy, cx, cy), distance, radius);
        }
        self.paint(&coverage, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::ClockDuckCoursePattern as Pattern;

    fn trend(generation: u32, best: f64, mean: f64, validation: Option<(f64, bool)>) -> Trend {
        Trend {
            generation,
            best: [best * 2., 0., 0., 0., 0.],
            mean: [mean * 2., 0., 0., 0., 0.],
            cases: 2,
            mix: vec![Pattern::Platforms],
            validation: validation.map(|(v, promoted)| ([v, 0., 0., 0., 0.], promoted)),
        }
    }

    #[test]
    fn marks_new_champions_or_new_highs_and_scales_to_the_largest_value() {
        // Validation draws the champion line and marks its promotions, though
        // here the training best's high comes at generation 2 and the plotted
        // term falls at the second promotion.
        let validated: Vec<_> = [
            (3., 1., (1., true)),
            (4., 1.5, (1., false)),
            (2., 2., (0.5, true)),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (best, mean, v))| trend(i as u32 + 1, best, mean, Some(v)))
        .collect();
        let checked = plot(&validated, 0, 400.);
        assert_eq!(checked.points, vec![[1., 1.], [1., 1.5], [0.5, 2.]]);
        assert_eq!(checked.marks, vec![0, 2]);
        assert!(checked.validated);
        assert_eq!(checked.maximum, 2.);
        // In a 101 × 51 image the values span x 5–96 and y 5–46.
        let image = checked.image(101, 51, 1.);
        let pixel = |x: usize, y: usize| image.as_slice()[y * 101 + x];
        let opaque = |[r, g, b]: [u8; 3]| Rgba8Pixel::new(r, g, b, 255);
        assert_eq!(pixel(30, 25), opaque(BEST));
        assert_eq!(pixel(50, 15), opaque(MEAN));
        assert_eq!(pixel(5, 25), opaque(NEW));
        assert_eq!(pixel(95, 35), opaque(NEW));
        assert_eq!(pixel(50, 40).a, 0);
        assert_eq!(pixel(50, 46).a, 255);

        // Without validation, each new high of the per-course best is marked.
        let training: Vec<_> = [(1., 0.5), (3., 1.), (2., 1.), (3., 2.), (4., 3.)]
            .into_iter()
            .enumerate()
            .map(|(i, (best, mean))| trend(i as u32 + 1, best, mean, None))
            .collect();
        let trained = plot(&training, 0, 400.);
        assert_eq!(trained.marks, vec![0, 1, 4]);
        assert!(!trained.validated);
        assert_eq!(trained.maximum, 4.);

        // When a run stops validating, new highs count from there.
        let stopped = [trend(1, 1., 1., Some((1., true))), trend(2, 0.5, 1., None)];
        assert_eq!(plot(&stopped, 0, 400.).marks, vec![0, 1]);

        // A term that stays zero leaves the plot empty for the view's message.
        let zero = plot(&[trend(1, 0., 0., None)], 0, 400.);
        assert!(zero.image(20, 20, 1.).as_slice().iter().all(|p| p.a == 0));
    }

    #[test]
    fn the_scale_label_fits_five_characters() {
        let labels = [2070., 1998.75, 12.34, 10., 1., 0.5, 0.333, 0.0067, 0.0033].map(scale_label);
        assert_eq!(
            labels,
            [
                "2070", "1999", "12.3", "10", "1", "0.5", "0.33", "0.01", "<0.01"
            ]
        );
    }

    #[test]
    fn long_runs_merge_generations_and_place_mix_changes_between_points() {
        let mut history: Vec<_> = (1..=1000).map(|g| trend(g, g as f64, 1., None)).collect();
        for g in &mut history[500..] {
            g.mix = vec![Pattern::Terraces];
        }
        let plot = plot(&history, 0, 400.);
        // Five generations per point: the best keeps the chunk's peak and
        // the mean averages it.
        assert_eq!(plot.points.len(), 200);
        assert_eq!(plot.points[0], [5., 1.]);
        assert_eq!(plot.points[199], [1000., 1.]);
        assert_eq!(plot.marks.len(), 200);
        // Generation 501 starts point 100, so the change sits just before it.
        let [change] = plot.mix_changes[..] else {
            panic!("{:?}", plot.mix_changes)
        };
        let point_100 = plot.position(100, 0.).0;
        assert!(change < point_100 && change > plot.position(99, 0.).0);

        // A narrower plot takes one point per two pixels: 11 generations each.
        assert_eq!(super::plot(&history, 0, 186.).points.len(), 91);

        // A merged validated point shows the champion at its end, even when
        // a promotion lowered the plotted term.
        let validated: Vec<_> = (1..=400)
            .map(|g| {
                let value = if g < 4 { 0.75 } else { 0.5 };
                trend(g, 1., 1., Some((value, g == 1 || g == 4)))
            })
            .collect();
        let merged = super::plot(&validated, 0, 400.);
        assert_eq!(merged.points[1], [0.5, 1.]);
        assert_eq!(merged.marks, vec![0, 1]);

        // One generation draws flat lines across the plot.
        let single = super::plot(&history[..1], 0, 400.);
        assert_eq!(single.position(0, 1.), (0.5, 0.));
        let image = single.image(40, 20, 1.);
        assert_eq!(
            image.as_slice()[5 * 40 + 8],
            Rgba8Pixel::new(BEST[0], BEST[1], BEST[2], 255)
        );
    }
}
