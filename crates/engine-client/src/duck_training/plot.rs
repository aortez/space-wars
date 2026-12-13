//! The fitness plot follows DirtSim's: a line for each generation's best, a
//! line for the population mean, and a marker at each new champion. It is
//! drawn into an image because the software renderer does not draw Slint paths.
use super::Trend;
use slint::{Rgba8Pixel, SharedPixelBuffer};

const BEST: [u8; 3] = [0xb9, 0xc3, 0xcb];
const MEAN: [u8; 3] = [0x66, 0xbb, 0xff];
const SPREAD: [u8; 3] = [0x52, 0xa8, 0xe8];
const NEW: [u8; 3] = [0xff, 0x4f, 0xa3];
const GRID: [u8; 3] = [0x1b, 0x2b, 0x39];
const MIX: [u8; 3] = [0x82, 0x9d, 0x9d];
const WORKERS: [u8; 3] = [0xed, 0xbd, 0x70];
const TARGET: [u8; 3] = [0x4c, 0x86, 0x7a];
/// Logical pixels between the image's edge and the plotted values, so the
/// markers at the edges stay whole.
const INSET: f32 = 5.;

/// A whole run fits in at most this many points, and in one point per two
/// logical pixels of plot width. Longer runs merge neighboring generations.
const POINTS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChartScope {
    All,
    CurrentTier,
    Last100,
}

impl ChartScope {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::CurrentTier,
            Self::CurrentTier => Self::Last100,
            Self::Last100 => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::CurrentTier => "Tier",
            Self::Last100 => "100g",
        }
    }

    pub fn slice(self, history: &[Trend]) -> &[Trend] {
        match self {
            Self::All => history,
            Self::CurrentTier => {
                let start = history
                    .windows(2)
                    .rposition(|pair| pair[0].mix != pair[1].mix || pair[0].tier != pair[1].tier)
                    .map_or(0, |i| i + 1);
                &history[start..]
            }
            Self::Last100 => &history[history.len().saturating_sub(100)..],
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Plot {
    /// The best value and the population mean, for each point.
    pub points: Vec<[f64; 2]>,
    /// Shaded `[lo, hi]` band around the population mean (`mean ± spread`), for each point.
    pub band: Vec<[f64; 2]>,
    /// Points with a new champion.
    pub marks: Vec<usize>,
    /// Where the course mix or curriculum tier changed, as `(x_fraction, label)`.
    pub mix_changes: Vec<(f32, String)>,
    pub maximum: f64,
}

/// The plot of one term for a plot `width` logical pixels wide (raw term units).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn plot(history: &[Trend], term: usize, width: f32) -> Plot {
    plot_scaled(history, term, width, false)
}

/// The plot of one term, optionally normalizing `Exits` (`term == 0`) to `0..=100%`
/// of each generation's `cases_per_generation`.
pub(super) fn plot_scaled(history: &[Trend], term: usize, width: f32, as_percent: bool) -> Plot {
    let budget = ((width / 2.) as usize).clamp(2, POINTS);
    let chunk = history.len().div_ceil(budget).max(1);
    let value_of = |g: &Trend, raw: f64| {
        if as_percent && term == 0 {
            raw / g.cases.max(1) as f64 * 100.0
        } else {
            raw
        }
    };
    let cap = if as_percent && term == 0 {
        100.0
    } else {
        f64::INFINITY
    };
    // A merged point shows the best's peak and the mean's average.
    let points: Vec<[f64; 2]> = history
        .chunks(chunk)
        .map(|c| {
            [
                c.iter()
                    .map(|g| value_of(g, g.best[term]))
                    .fold(f64::NEG_INFINITY, f64::max),
                c.iter().map(|g| value_of(g, g.mean[term])).sum::<f64>() / c.len() as f64,
            ]
        })
        .collect();
    let band: Vec<[f64; 2]> = history
        .chunks(chunk)
        .zip(&points)
        .map(|(c, &[_, mean])| {
            let spread =
                c.iter().map(|g| value_of(g, g.spread[term])).sum::<f64>() / c.len() as f64;
            [(mean - spread).max(0.0), (mean + spread).min(cap)]
        })
        .collect();
    let marks = history
        .chunks(chunk)
        .enumerate()
        .filter(|(_, c)| c.iter().any(|g| g.promoted))
        .map(|(i, _)| i)
        .collect();
    // A change between generations g-1 and g sits halfway between them.
    let span = (chunk * points.len().saturating_sub(1)).max(1) as f32;
    let mix_changes = history
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0].mix != pair[1].mix || pair[0].tier != pair[1].tier)
        .map(|(i, pair)| {
            let x = (((i + 1) as f32 - chunk as f32 / 2.) / span).clamp(0., 1.);
            let label = pair[1]
                .tier
                .or(pair[0].graduated_to)
                .map_or_else(|| "Mix".into(), |t| format!("T{t}"));
            (x, label)
        })
        .collect();
    let max_pts = points.iter().flatten().fold(0., |a: f64, b| a.max(*b));
    let max_band = band.iter().map(|b| b[1]).fold(0., f64::max);
    let maximum = max_pts.max(max_band).min(cap);
    Plot {
        maximum,
        points,
        band,
        marks,
        mix_changes,
    }
}

/// Top axis label when plotting normalized exit percentages (`0..=100%`).
pub(super) fn percent_scale_label(value: f64) -> String {
    if value >= 99.5 {
        "100%".into()
    } else if value >= 9.95 {
        format!("{value:.0}%")
    } else if value >= 0.05 {
        format!("{value:.1}%")
    } else {
        "<0.1%".into()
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
        let columns = self.mix_changes.iter().map(|(x, _)| center(at((*x, 0.)).0));
        canvas.segments(columns.map(|x| [(x, 0.), (x, h)]), 0.5 * scale, MIX);
        // Subtle shaded mean ± 1σ spread band behind the series lines.
        if self.band.len() == self.points.len() && self.band.iter().any(|b| b[1] > b[0]) {
            let mut band_pts: Vec<(f32, f32, f32)> = (0..self.band.len())
                .map(|i| {
                    let (x, y_hi) = at(self.position(i, self.band[i][1]));
                    let (_, y_lo) = at(self.position(i, self.band[i][0]));
                    (x, y_hi, y_lo)
                })
                .collect();
            if let [(_, y_hi, y_lo)] = band_pts[..] {
                band_pts = vec![(inset, y_hi, y_lo), (w - inset, y_hi, y_lo)];
            }
            canvas.band(&band_pts, 0.20, SPREAD);
        }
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

/// Compact sparkline of recent machine CPU fraction and active worker fraction
/// (`(cpu, workers)` in `0.0..=1.0`), with an optional horizontal target guide.
pub(super) fn system_sparkline(
    samples: &[(Option<f32>, f32)],
    target_cpu: Option<f32>,
    width: u32,
    height: u32,
    scale: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut canvas = Canvas {
        pixels: SharedPixelBuffer::new(width, height),
        width: width as usize,
        height: height as usize,
    };
    if width < 4 || height < 4 || samples.is_empty() {
        return canvas.pixels;
    }
    let (w, h) = (width as f32, height as f32);
    let pad = (2. * scale).min(h * 0.2);
    let y_of = |frac: f32| pad + (1. - frac.clamp(0., 1.)) * (h - 2. * pad);
    canvas.segments([[(0., y_of(0.5)), (w, y_of(0.5))]], 0.5 * scale, GRID);
    if let Some(target) = target_cpu {
        let ty = y_of(target);
        canvas.segments([[(0., ty), (w, ty)]], 0.75 * scale, TARGET);
    }
    let count = samples.len();
    let x_of = |i: usize| {
        if count <= 1 {
            w * 0.5
        } else {
            pad + (i as f32 / (count - 1) as f32) * (w - 2. * pad)
        }
    };
    let worker_pts: Vec<(f32, f32)> = samples
        .iter()
        .enumerate()
        .map(|(i, &(_, wf))| (x_of(i), y_of(wf)))
        .collect();
    if worker_pts.len() == 1 {
        let (_, y) = worker_pts[0];
        canvas.segments([[(pad, y), (w - pad, y)]], scale, WORKERS);
    } else {
        canvas.segments(worker_pts.windows(2).map(|p| [p[0], p[1]]), scale, WORKERS);
    }
    // Draw connected segments across consecutive available CPU readings.
    let mut cpu_segs = Vec::new();
    let mut prev: Option<(f32, f32)> = None;
    for (i, &(cpu, _)) in samples.iter().enumerate() {
        if let Some(cf) = cpu {
            let pt = (x_of(i), y_of(cf));
            if let Some(p) = prev {
                cpu_segs.push([p, pt]);
            }
            prev = Some(pt);
        } else {
            prev = None;
        }
    }
    if cpu_segs.is_empty()
        && let Some((Some(cf), _)) = samples.last()
    {
        let y = y_of(*cf);
        cpu_segs.push([(pad, y), (w - pad, y)]);
    }
    canvas.segments(cpu_segs, 1.2 * scale, MEAN);
    canvas.pixels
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

    /// Fills vertical spans between interpolated upper (`y_hi`) and lower (`y_lo`)
    /// series coordinates with constant alpha.
    fn band(&mut self, points: &[(f32, f32, f32)], alpha: f32, color: [u8; 3]) {
        if points.len() < 2 {
            return;
        }
        let mut coverage = vec![0.0_f32; self.width * self.height];
        for pair in points.windows(2) {
            let (x0, hi0, lo0) = pair[0];
            let (x1, hi1, lo1) = pair[1];
            let span = (x1 - x0).max(1e-4);
            let px0 = x0.floor().max(0.0) as usize;
            let px1 = (x1.ceil().max(0.0) as usize).min(self.width);
            for x in px0..px1 {
                let t = ((x as f32 + 0.5 - x0) / span).clamp(0.0, 1.0);
                let y_top = (hi0 + (hi1 - hi0) * t).min(lo0 + (lo1 - lo0) * t);
                let y_bot = (lo0 + (lo1 - lo0) * t).max(hi0 + (hi1 - hi0) * t);
                let py0 = y_top.floor().max(0.0) as usize;
                let py1 = (y_bot.ceil().max(0.0) as usize).min(self.height);
                for y in py0..py1 {
                    coverage[y * self.width + x] = alpha;
                }
            }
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

    fn trend(generation: u32, best: f64, mean: f64, promoted: bool) -> Trend {
        Trend {
            generation,
            best: [best, 0., 0., 0., 0., 0.],
            mean: [mean, 0., 0., 0., 0., 0.],
            spread: [0.; 6],
            cases: 2,
            mix: vec![Pattern::Platforms],
            tier: None,
            graduated_to: None,
            promoted,
        }
    }

    #[test]
    fn marks_new_champions_and_scales_to_the_largest_value() {
        let history: Vec<_> = [(1., 1., true), (1., 1.5, false), (0.5, 2., true)]
            .into_iter()
            .enumerate()
            .map(|(i, (best, mean, promoted))| trend(i as u32 + 1, best, mean, promoted))
            .collect();
        let checked = plot(&history, 0, 400.);
        assert_eq!(checked.points, vec![[1., 1.], [1., 1.5], [0.5, 2.]]);
        assert_eq!(checked.marks, vec![0, 2]);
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

        // A term that stays zero leaves the plot empty for the view's message.
        let zero = plot(&[trend(1, 0., 0., true)], 0, 400.);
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
        let mut history: Vec<_> = (1..=1000)
            .map(|g| trend(g, g as f64, 1., g % 100 == 1))
            .collect();
        for g in &mut history[500..] {
            g.mix = vec![Pattern::Terraces];
        }
        let plot = plot(&history, 0, 400.);
        // Five generations per point: the best keeps the chunk's peak and
        // the mean averages it.
        assert_eq!(plot.points.len(), 200);
        assert_eq!(plot.points[0], [5., 1.]);
        assert_eq!(plot.points[199], [1000., 1.]);
        assert_eq!(plot.marks, (0..10).map(|i| i * 20).collect::<Vec<_>>());
        // Generation 501 starts point 100, so the change sits just before it.
        let [(change, label)] = &plot.mix_changes[..] else {
            panic!("{:?}", plot.mix_changes)
        };
        assert_eq!(label, "Mix");
        let point_100 = plot.position(100, 0.).0;
        assert!(*change < point_100 && *change > plot.position(99, 0.).0);

        // A narrower plot takes one point per two pixels: 11 generations each.
        assert_eq!(super::plot(&history, 0, 186.).points.len(), 91);

        // One generation draws flat lines across the plot.
        let single = super::plot(&history[..1], 0, 400.);
        assert_eq!(single.position(0, 1.), (0.5, 0.));
        let image = single.image(40, 20, 1.);
        assert_eq!(
            image.as_slice()[5 * 40 + 8],
            Rgba8Pixel::new(BEST[0], BEST[1], BEST[2], 255)
        );
    }

    #[test]
    fn system_sparkline_renders_target_workers_and_cpu_series() {
        let empty = system_sparkline(&[], Some(0.75), 60, 24, 1.);
        assert!(empty.as_slice().iter().all(|p| p.a == 0));

        // Keep CPU (0.9), target (0.7), and workers (0.15) well separated from
        // the 0.5 gridline so each color channel appears distinctly.
        let samples = vec![(Some(0.9), 0.15), (Some(0.9), 0.15), (Some(0.9), 0.15)];
        let img = system_sparkline(&samples, Some(0.7), 80, 40, 1.);
        let pixels = img.as_slice();
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 200 && p.b > p.r.saturating_add(80)),
            "expected distinct blue CPU series pixels"
        );
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 200 && p.r > p.b.saturating_add(80) && p.g > p.b.saturating_add(40)),
            "expected distinct gold worker series pixels"
        );
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 120 && p.g > p.r.saturating_add(40) && p.b > p.r.saturating_add(30)),
            "expected distinct teal target guide pixels"
        );

        // Missing CPU samples draw the worker curve without blue CPU pixels.
        let no_cpu = system_sparkline(&[(None, 0.2), (None, 0.2)], None, 60, 30, 1.);
        let pixels = no_cpu.as_slice();
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 200 && p.r > p.b.saturating_add(80) && p.g > p.b.saturating_add(40)),
            "expected worker pixels when CPU readings are unavailable"
        );
        assert!(
            !pixels
                .iter()
                .any(|p| p.a > 200 && p.b > p.r.saturating_add(80)),
            "unexpected CPU pixels when CPU readings are None"
        );
    }

    #[test]
    fn chart_scope_percent_exits_tier_markers_and_spread_band_render_cleanly() {
        let mut history: Vec<Trend> = (1..=120)
            .map(|g| {
                let tier = if g <= 60 { 0 } else { 1 };
                let mix = if tier == 0 {
                    vec![Pattern::Steps]
                } else {
                    vec![Pattern::Overhangs]
                };
                Trend {
                    generation: g,
                    best: [if tier == 0 { 4.0 } else { 1.0 }, 0., 0., 0., 0., 0.],
                    mean: [if tier == 0 { 2.0 } else { 0.5 }, 0., 0., 0., 0., 0.],
                    spread: [0.5, 0., 0., 0., 0., 0.],
                    cases: 4,
                    mix,
                    tier: Some(tier),
                    graduated_to: (g == 60).then_some(1),
                    promoted: g == 1 || g == 70,
                }
            })
            .collect();
        // All scope labels curriculum graduation with "T1" and normalizes exits to 0..=100%.
        let full = plot_scaled(&history, 0, 400., true);
        assert_eq!(full.maximum, 100.0);
        assert_eq!(full.mix_changes.len(), 1);
        assert_eq!(full.mix_changes[0].1, "T1");
        assert_eq!(percent_scale_label(full.maximum), "100%");
        // CurrentTier scope isolates Tier 1 (gens 61..=120) and rescales Y cleanly to 25%.
        let tier_only = ChartScope::CurrentTier.slice(&history);
        assert_eq!(tier_only.len(), 60);
        assert_eq!(tier_only[0].generation, 61);
        let tier_plot = plot_scaled(tier_only, 0, 400., true);
        assert!((tier_plot.maximum - 25.0).abs() < 1e-6);
        assert!(tier_plot.mix_changes.is_empty());
        // Last100 scope slices the trailing 100 generations.
        assert_eq!(ChartScope::Last100.slice(&history).len(), 100);
        // Shaded spread band paints translucent pixels onto the chart image.
        let img = tier_plot.image(100, 60, 1.0);
        assert!(img.as_slice().iter().any(|p| p.a > 20 && p.a < 120));
        history.clear();
        assert!(ChartScope::CurrentTier.slice(&history).is_empty());
    }
}
