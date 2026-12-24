//! Multi-view training chart renderer (`Progress`, `Doors`, `Behavior`,
//! `Mutation`, and raw `Terms`) plus the mini system-load sparkline. Drawn into
//! an RGBA pixel buffer because the software renderer does not draw Slint paths.
use super::Trend;
use engine_agent::trainer::MutationArm;
use slint::{Rgba8Pixel, SharedPixelBuffer};

pub(super) const BEST: [u8; 3] = [0xb9, 0xc3, 0xcb];
pub(super) const MEAN: [u8; 3] = [0x66, 0xbb, 0xff];
pub(super) const SPREAD: [u8; 3] = [0x52, 0xa8, 0xe8];
pub(super) const NEW: [u8; 3] = [0xff, 0x4f, 0xa3];
pub(super) const CHAMP: [u8; 3] = [0xf4, 0xc6, 0x76];
pub(super) const COURSE: [u8; 3] = [0x5f, 0xd4, 0xb8];
pub(super) const CYAN: [u8; 3] = [0x5f, 0xd4, 0xe8];
pub(super) const CORAL: [u8; 3] = [0xf4, 0x9d, 0x6e];
pub(super) const GREEN: [u8; 3] = [0x6e, 0xe2, 0x8e];
pub(super) const VIOLET: [u8; 3] = [0xc7, 0x8b, 0xff];
pub(super) const RED: [u8; 3] = [0xff, 0x6b, 0x6b];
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

/// Minimum share floor for adaptive mutation arms (matches trainer `MIN_ARM_SHARE`).
const MUTATION_FLOOR_PCT: f64 = engine_agent::trainer::MIN_ARM_SHARE * 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChartView {
    /// Continuous 0–100% overview: validated champion exit %, population mean
    /// exit % ± 1σ, continuous sub-exit course progress %, and 75% graduation guide.
    Progress,
    /// Population left-door vs. right-door exit % alongside validated champion.
    Doors,
    /// Population motor & skill rates over generations (`Skills` or `Motor`).
    Behavior,
    /// Composite bank-to-bank swimming lesson stages and dive controls.
    Swim,
    /// Adaptive 5-arm mutation shares (`fine`, `base`, `explore`, `layer`, `head`)
    /// with migration and champion-pin ticks.
    Mutation,
    /// Raw worse-door lexicographic score terms (`Exits`..`Tick score`).
    Terms,
}

impl ChartView {
    pub fn next(self, has_swim: bool) -> Self {
        match self {
            Self::Progress => Self::Doors,
            Self::Doors => Self::Behavior,
            Self::Behavior => {
                if has_swim {
                    Self::Swim
                } else {
                    Self::Mutation
                }
            }
            Self::Swim => Self::Mutation,
            Self::Mutation => Self::Terms,
            Self::Terms => Self::Progress,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Progress => "Progress",
            Self::Doors => "Doors",
            Self::Behavior => "Behavior",
            Self::Swim => "Swim",
            Self::Mutation => "Mutation",
            Self::Terms => "Terms",
        }
    }

    pub fn title(self, wide: bool) -> &'static str {
        match (self, wide) {
            (Self::Progress, true) => "Progress by generation",
            (Self::Progress, false) => "Progress",
            (Self::Doors, true) => "Left vs right exits",
            (Self::Doors, false) => "Doors",
            (Self::Behavior, true) => "Behavior by generation",
            (Self::Behavior, false) => "Behavior",
            (Self::Swim, true) => "Swim lesson by generation",
            (Self::Swim, false) => "Swim",
            (Self::Mutation, true) => "Mutation arms",
            (Self::Mutation, false) => "Mutation",
            (Self::Terms, true) => "Worse door by generation",
            (Self::Terms, false) => "Score",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SwimGroup {
    /// Two-way completion, single-visit completion, underwater, surface, and far-bank rates (%).
    Stages,
    /// Dive ticks, Jump-suppressed Dive ticks, swim strokes, and max immersion (%).
    Controls,
}

impl SwimGroup {
    pub fn next(self) -> Self {
        match self {
            Self::Stages => Self::Controls,
            Self::Controls => Self::Stages,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stages => "Stages",
            Self::Controls => "Controls",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BehaviorGroup {
    /// Goal push, ledge hang, dive, and fall rates.
    Skills,
    /// Run, jump held, grounded jump share, and airborne rates.
    Motor,
    /// Wall jumps per visit and wall-slide posture percentage.
    Walls,
}

impl BehaviorGroup {
    pub fn next(self) -> Self {
        match self {
            Self::Skills => Self::Motor,
            Self::Motor => Self::Walls,
            Self::Walls => Self::Skills,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Skills => "Skills",
            Self::Motor => "Motor",
            Self::Walls => "Walls",
        }
    }
}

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
            Self::Last100 => {
                if let Some(last) = history.last() {
                    let cutoff = last.generation.saturating_sub(99);
                    let idx = history.partition_point(|g| g.generation < cutoff);
                    &history[idx..]
                } else {
                    history
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Series {
    pub values: Vec<Option<f64>>,
    pub color: [u8; 3],
    pub dashed: bool,
    pub step: bool,
    pub band: Option<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GuideLine {
    pub value: f64,
    pub color: [u8; 3],
    pub dashed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LegendSpec {
    pub label: &'static str,
    pub color: [u8; 3],
    pub dot: bool,
}

#[derive(Debug, PartialEq)]
pub(super) struct MultiPlot {
    pub series: Vec<Series>,
    pub guides: Vec<GuideLine>,
    /// Champion promotion dots `(chunk_index, y_value)`.
    pub marks: Vec<(usize, f64)>,
    /// Subtle ticks along the bottom edge `(x_fraction, color)`.
    pub bottom_ticks: Vec<(f32, [u8; 3])>,
    /// Where the course mix or curriculum tier changed, as `(x_fraction, label)`.
    pub mix_changes: Vec<(f32, String)>,
    pub legend: Vec<LegendSpec>,
    /// Primary `(upper, lower)` pair exposed to Slint `training-points` compatibility.
    pub summary_points: Vec<[f64; 2]>,
    pub maximum: f64,
    pub as_percent: bool,
    pub empty_message: &'static str,
}

/// Continuous sub-exit course progress (`0..=100%`) derived from the population
/// mean terms so early generations show smooth forward progress before the first exit.
fn continuous_course_progress_pct(g: &Trend) -> f64 {
    let cases = g.cases.max(1) as f64;
    let exits = g.mean[0].clamp(0.0, cases);
    let non_exit = (cases - exits).max(0.0);
    let expected_legs = if g.tier == Some(0) { 2.0 } else { 3.0 };
    let waypoints = g.mean[1].max(0.0);
    let geodesic = g.mean[4].max(0.0) / 1000.0;
    let partial = ((waypoints + geodesic) / expected_legs).min(non_exit * 0.92);
    ((exits + partial) / cases * 100.0).clamp(0.0, 100.0)
}

fn champ_exit_pct(g: &Trend) -> f64 {
    (f64::from(g.champion_worse_exits) / g.cases.max(1) as f64 * 100.0).clamp(0.0, 100.0)
}

fn chunk_avg_opt(chunk: &[Trend], f: impl Fn(&Trend) -> Option<f64>) -> Option<f64> {
    let (mut sum, mut count) = (0.0_f64, 0usize);
    for g in chunk {
        if let Some(v) = f(g) {
            sum += v;
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

fn chunk_avg(chunk: &[Trend], f: impl Fn(&Trend) -> f64) -> f64 {
    if chunk.is_empty() {
        0.0
    } else {
        chunk.iter().map(f).sum::<f64>() / chunk.len() as f64
    }
}

fn is_thinned(history: &[Trend]) -> bool {
    if history.len() <= 1 {
        return false;
    }
    let first = history[0].generation;
    let last = history[history.len() - 1].generation;
    last.saturating_sub(first) as usize + 1 > history.len()
}

/// Groups `history` into at most `budget` horizontal bins. When `history` is
/// thinned (e.g. a compacted remote snapshot of a >4,000-generation run),
/// bins span equal generation ranges so the x-axis stays strictly linear in
/// generation number rather than stretching dense tails.
fn bin_history(history: &[Trend], budget: usize) -> (Vec<&[Trend]>, usize, bool) {
    if !is_thinned(history) {
        let chunk = history.len().div_ceil(budget).max(1);
        return (history.chunks(chunk).collect(), chunk, false);
    }
    let first = u64::from(history[0].generation);
    let last = u64::from(history[history.len() - 1].generation);
    let total_gens = last.saturating_sub(first) + 1;
    let bins = budget.min(total_gens as usize).max(2);
    let mut chunks = Vec::with_capacity(bins);
    for b in 0..bins {
        let lo_gen = first + (b as u64 * total_gens) / bins as u64;
        let hi_gen = first + ((b as u64 + 1) * total_gens) / bins as u64;
        let lo = history.partition_point(|g| u64::from(g.generation) < lo_gen);
        let hi = if b + 1 == bins {
            history.len()
        } else {
            history.partition_point(|g| u64::from(g.generation) < hi_gen)
        };
        chunks.push(&history[lo..hi]);
    }
    let approx_chunk = (total_gens as usize).div_ceil(bins).max(1);
    (chunks, approx_chunk, true)
}

fn mix_change_markers(
    history: &[Trend],
    chunk: usize,
    point_count: usize,
    thinned: bool,
) -> Vec<(f32, String)> {
    let span = (chunk * point_count.saturating_sub(1)).max(1) as f32;
    let first_gen = history.first().map_or(0, |g| g.generation);
    let gen_span = history
        .last()
        .map_or(1, |g| g.generation.saturating_sub(first_gen).max(1)) as f32;
    history
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0].mix != pair[1].mix || pair[0].tier != pair[1].tier)
        .map(|(i, pair)| {
            let x = if thinned {
                (pair[1].generation.saturating_sub(first_gen) as f32 / gen_span).clamp(0., 1.)
            } else {
                (((i + 1) as f32 - chunk as f32 / 2.) / span).clamp(0., 1.)
            };
            let label = pair[1]
                .tier
                .or(pair[0].graduated_to)
                .map_or_else(|| "Mix".into(), |t| format!("T{t}"));
            (x, label)
        })
        .collect()
}

fn champ_step_series(chunks: &[&[Trend]]) -> Vec<Option<f64>> {
    let mut last = None;
    chunks
        .iter()
        .map(|c| {
            if let Some(v) = c.last().map(champ_exit_pct) {
                last = Some(v);
            }
            last
        })
        .collect()
}

fn max_of_series(series: &[Series]) -> f64 {
    let mut m = 0.0_f64;
    for s in series {
        for v in s.values.iter().flatten() {
            m = m.max(*v);
        }
        if let Some(band) = &s.band {
            for b in band {
                m = m.max(b[1]);
            }
        }
    }
    m
}

fn view_as_percent(
    view: ChartView,
    term: usize,
    behavior_group: BehaviorGroup,
    swim_group: SwimGroup,
) -> bool {
    match view {
        ChartView::Terms => term == 0,
        ChartView::Behavior => behavior_group != BehaviorGroup::Walls,
        ChartView::Swim => swim_group == SwimGroup::Stages,
        ChartView::Progress | ChartView::Doors | ChartView::Mutation => true,
    }
}

/// Builds a multi-series chart for `view` across `history` at logical `width`.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn build_view(
    history: &[Trend],
    view: ChartView,
    term: usize,
    behavior_group: BehaviorGroup,
    width: f32,
) -> MultiPlot {
    build_view_with_swim(
        history,
        view,
        term,
        behavior_group,
        SwimGroup::Stages,
        width,
    )
}

/// Builds a multi-series chart for `view` across `history` at logical `width`,
/// including the active [`SwimGroup`] sub-mode when `view == ChartView::Swim`.
pub(super) fn build_view_with_swim(
    history: &[Trend],
    view: ChartView,
    term: usize,
    behavior_group: BehaviorGroup,
    swim_group: SwimGroup,
    width: f32,
) -> MultiPlot {
    if history.is_empty() {
        return MultiPlot {
            series: Vec::new(),
            guides: Vec::new(),
            marks: Vec::new(),
            bottom_ticks: Vec::new(),
            mix_changes: Vec::new(),
            legend: default_legend_with_swim(view, term, behavior_group, swim_group),
            summary_points: Vec::new(),
            maximum: 0.0,
            as_percent: view_as_percent(view, term, behavior_group, swim_group),
            empty_message: "Waiting for generation 1",
        };
    }

    let budget = ((width / 2.) as usize).clamp(2, POINTS);
    let (chunks, chunk, thinned) = bin_history(history, budget);
    let n_pts = chunks.len();
    let mix_changes = mix_change_markers(history, chunk, n_pts, thinned);
    let has_auto_curriculum = history.iter().any(|g| g.auto_curriculum);

    match view {
        ChartView::Progress => {
            let champ = champ_step_series(&chunks);
            let pop_mean: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| {
                    (!c.is_empty()).then(|| {
                        chunk_avg(c, |g| {
                            (g.mean[0] / g.cases.max(1) as f64 * 100.0).clamp(0.0, 100.0)
                        })
                    })
                })
                .collect();
            let pop_band: Vec<[f64; 2]> = chunks
                .iter()
                .zip(&pop_mean)
                .map(|(c, m)| {
                    let mean = m.unwrap_or(0.0);
                    let spread = chunk_avg(c, |g| g.spread[0] / g.cases.max(1) as f64 * 100.0);
                    [(mean - spread).max(0.0), (mean + spread).min(100.0)]
                })
                .collect();
            let course: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| (!c.is_empty()).then(|| chunk_avg(c, continuous_course_progress_pct)))
                .collect();
            let marks: Vec<(usize, f64)> = chunks
                .iter()
                .enumerate()
                .filter(|(_, c)| c.iter().any(|g| g.promoted))
                .map(|(i, _)| (i, champ[i].unwrap_or(0.0)))
                .collect();
            let summary_points: Vec<[f64; 2]> = (0..n_pts)
                .map(|i| [champ[i].unwrap_or(0.0), pop_mean[i].unwrap_or(0.0)])
                .collect();
            let series = vec![
                Series {
                    values: course,
                    color: COURSE,
                    dashed: true,
                    step: false,
                    band: None,
                },
                Series {
                    values: pop_mean,
                    color: MEAN,
                    dashed: false,
                    step: false,
                    band: Some(pop_band),
                },
                Series {
                    values: champ,
                    color: CHAMP,
                    dashed: false,
                    step: true,
                    band: None,
                },
            ];
            let raw_max = max_of_series(&series).min(100.0);
            let show_grad_guide = has_auto_curriculum && raw_max >= 25.0;
            let maximum = if show_grad_guide { 100.0 } else { raw_max };
            let guides = if show_grad_guide {
                vec![GuideLine {
                    value: 75.0,
                    color: TARGET,
                    dashed: true,
                }]
            } else {
                Vec::new()
            };
            MultiPlot {
                series,
                guides,
                marks,
                bottom_ticks: Vec::new(),
                mix_changes,
                legend: default_legend(view, term, behavior_group),
                summary_points,
                maximum,
                as_percent: true,
                empty_message: "Zero across these generations",
            }
        }
        ChartView::Doors => {
            let any_behavior = history.iter().any(|g| g.behavior.is_some());
            let left: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| {
                    chunk_avg_opt(c, |g| {
                        g.behavior.map(|b| f64::from(b.left_exit_fraction) * 100.0)
                    })
                })
                .collect();
            let right: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| {
                    chunk_avg_opt(c, |g| {
                        g.behavior.map(|b| f64::from(b.right_exit_fraction) * 100.0)
                    })
                })
                .collect();
            let champ = champ_step_series(&chunks);
            let marks: Vec<(usize, f64)> = chunks
                .iter()
                .enumerate()
                .filter(|(_, c)| c.iter().any(|g| g.promoted))
                .map(|(i, _)| (i, champ[i].unwrap_or(0.0)))
                .collect();
            let summary_points: Vec<[f64; 2]> = (0..n_pts)
                .map(|i| [left[i].unwrap_or(0.0), right[i].unwrap_or(0.0)])
                .collect();
            let series = vec![
                Series {
                    values: left,
                    color: CYAN,
                    dashed: false,
                    step: false,
                    band: None,
                },
                Series {
                    values: right,
                    color: CORAL,
                    dashed: false,
                    step: false,
                    band: None,
                },
                Series {
                    values: champ,
                    color: CHAMP,
                    dashed: false,
                    step: true,
                    band: None,
                },
            ];
            let raw_max = max_of_series(&series).min(100.0);
            let show_grad_guide = has_auto_curriculum && raw_max >= 25.0;
            let maximum = if show_grad_guide { 100.0 } else { raw_max };
            let guides = if show_grad_guide {
                vec![GuideLine {
                    value: 75.0,
                    color: TARGET,
                    dashed: true,
                }]
            } else {
                Vec::new()
            };
            MultiPlot {
                series,
                guides,
                marks,
                bottom_ticks: Vec::new(),
                mix_changes,
                legend: default_legend(view, term, behavior_group),
                summary_points,
                maximum,
                as_percent: true,
                empty_message: if any_behavior {
                    "Zero across these generations"
                } else {
                    "No door telemetry in this range"
                },
            }
        }
        ChartView::Behavior => {
            let any_behavior = history.iter().any(|g| g.behavior.is_some());
            let series = match behavior_group {
                BehaviorGroup::Skills => vec![
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.goal_push_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: GREEN,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.ledge_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: CYAN,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.dive_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: VIOLET,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.fall_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: RED,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                ],
                BehaviorGroup::Motor => vec![
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.run_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: CHAMP,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.jump_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: MEAN,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior
                                        .map(|b| f64::from(b.grounded_jump_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: GREEN,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.airborne_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: BEST,
                        dashed: true,
                        step: false,
                        band: None,
                    },
                ],
                BehaviorGroup::Walls => vec![
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.wall_jumps_per_visit))
                                })
                            })
                            .collect(),
                        color: VIOLET,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                    Series {
                        values: chunks
                            .iter()
                            .map(|c| {
                                chunk_avg_opt(c, |g| {
                                    g.behavior.map(|b| f64::from(b.wall_slide_fraction) * 100.0)
                                })
                            })
                            .collect(),
                        color: CYAN,
                        dashed: false,
                        step: false,
                        band: None,
                    },
                ],
            };
            let summary_points: Vec<[f64; 2]> = (0..n_pts)
                .map(|i| {
                    [
                        series[0].values[i].unwrap_or(0.0),
                        series[1].values[i].unwrap_or(0.0),
                    ]
                })
                .collect();
            let as_percent = view_as_percent(view, term, behavior_group, swim_group);
            let raw_max = max_of_series(&series);
            let maximum = if as_percent {
                raw_max.min(100.0)
            } else {
                raw_max
            };
            MultiPlot {
                series,
                guides: Vec::new(),
                marks: Vec::new(),
                bottom_ticks: Vec::new(),
                mix_changes,
                legend: default_legend_with_swim(view, term, behavior_group, swim_group),
                summary_points,
                maximum,
                as_percent,
                empty_message: if any_behavior {
                    "Zero across these generations"
                } else {
                    "No behavior telemetry in this range"
                },
            }
        }
        ChartView::Swim => {
            let any_swim = history.iter().any(|g| g.swim.is_some());
            let (series, summary_points, as_percent) = match swim_group {
                SwimGroup::Stages => {
                    let two_way: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .map(|s| f64::from(s.both_ways_fraction) * 100.0)
                            })
                        })
                        .collect();
                    let comp: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .map(|s| f64::from(s.completion_fraction) * 100.0)
                            })
                        })
                        .collect();
                    let uw: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .and_then(|s| s.underwater_fraction)
                                    .map(|v| f64::from(v) * 100.0)
                            })
                        })
                        .collect();
                    let surf: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .filter(|s| {
                                        s.lesson_kind
                                            != Some(
                                                scenario_clock::duck_swim::DuckSwimKind::BankExit,
                                            )
                                    })
                                    .map(|s| f64::from(s.surface_fraction) * 100.0)
                            })
                        })
                        .collect();
                    let summary = (0..n_pts)
                        .map(|i| [two_way[i].unwrap_or(0.0), comp[i].unwrap_or(0.0)])
                        .collect();
                    (
                        vec![
                            Series {
                                values: surf,
                                color: MEAN,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: uw,
                                color: CYAN,
                                dashed: true,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: comp,
                                color: GREEN,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: two_way,
                                color: CHAMP,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                        ],
                        summary,
                        true,
                    )
                }
                SwimGroup::Controls => {
                    let dive: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim.as_ref().map(|s| f64::from(s.mean_dive_ticks))
                            })
                        })
                        .collect();
                    let supp: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .map(|s| f64::from(s.mean_suppressed_dive_ticks))
                            })
                        })
                        .collect();
                    let strokes: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim.as_ref().map(|s| f64::from(s.mean_swim_strokes))
                            })
                        })
                        .collect();
                    let sub_pct: Vec<Option<f64>> = chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.swim
                                    .as_ref()
                                    .map(|s| f64::from(s.mean_max_submerged) * 100.0)
                            })
                        })
                        .collect();
                    let summary = (0..n_pts)
                        .map(|i| [dive[i].unwrap_or(0.0), supp[i].unwrap_or(0.0)])
                        .collect();
                    (
                        vec![
                            Series {
                                values: sub_pct,
                                color: MEAN,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: strokes,
                                color: GREEN,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: supp,
                                color: RED,
                                dashed: true,
                                step: false,
                                band: None,
                            },
                            Series {
                                values: dive,
                                color: CYAN,
                                dashed: false,
                                step: false,
                                band: None,
                            },
                        ],
                        summary,
                        false,
                    )
                }
            };
            let mut bottom_ticks = Vec::new();
            let mut prev_live: Option<String> = None;
            let span = (n_pts.saturating_sub(1)).max(1) as f32;
            for (i, c) in chunks.iter().enumerate() {
                let mut changed = false;
                for g in *c {
                    let cur = g
                        .swim
                        .as_ref()
                        .and_then(|s| s.live_champion.as_ref())
                        .map(|l| l.genome.clone());
                    if cur.is_some() && cur != prev_live {
                        changed = true;
                        prev_live = cur;
                    }
                }
                if changed {
                    bottom_ticks.push((i as f32 / span, NEW));
                }
            }
            let maximum = if as_percent {
                max_of_series(&series).min(100.0)
            } else {
                max_of_series(&series)
            };
            MultiPlot {
                series,
                guides: Vec::new(),
                marks: Vec::new(),
                bottom_ticks,
                mix_changes,
                legend: default_legend_with_swim(view, term, behavior_group, swim_group),
                summary_points,
                maximum,
                as_percent,
                empty_message: if any_swim {
                    "Zero across these generations"
                } else {
                    "Swim lesson off in this range"
                },
            }
        }
        ChartView::Mutation => {
            let any_mut = history.iter().any(|g| g.mutation_arms.is_some());
            let colors: [[u8; 3]; MutationArm::ALL.len()] =
                [GREEN, MEAN, CORAL, VIOLET, CYAN, CHAMP, COURSE];
            let series: Vec<Series> = (0..MutationArm::ALL.len())
                .map(|arm_idx| Series {
                    values: chunks
                        .iter()
                        .map(|c| {
                            chunk_avg_opt(c, |g| {
                                g.mutation_arms.map(|a| f64::from(a[arm_idx]) * 100.0)
                            })
                        })
                        .collect(),
                    color: colors[arm_idx],
                    dashed: false,
                    step: false,
                    band: None,
                })
                .collect();
            let span = (chunk * n_pts.saturating_sub(1)).max(1) as f32;
            let first_gen = history.first().map_or(0, |g| g.generation);
            let gen_span = history
                .last()
                .map_or(1, |g| g.generation.saturating_sub(first_gen).max(1))
                as f32;
            let mut bottom_ticks = Vec::new();
            for (i, g) in history.iter().enumerate() {
                let x = if history.len() <= 1 {
                    0.5
                } else if thinned {
                    (g.generation.saturating_sub(first_gen) as f32 / gen_span).clamp(0.0, 1.0)
                } else {
                    (i as f32 / span).clamp(0.0, 1.0)
                };
                if g.migrated {
                    bottom_ticks.push((x, COURSE));
                } else if g.champion_pinned {
                    bottom_ticks.push((x, CHAMP));
                }
            }
            let summary_points: Vec<[f64; 2]> = (0..n_pts)
                .map(|i| {
                    [
                        series[0].values[i].unwrap_or(0.0),
                        series[1].values[i].unwrap_or(0.0),
                    ]
                })
                .collect();
            let raw_max = max_of_series(&series).min(100.0);
            let maximum = if any_mut && raw_max > 0.0 {
                raw_max.clamp(MUTATION_FLOOR_PCT * 2.0, 100.0)
            } else {
                0.0
            };
            let guides = if maximum > MUTATION_FLOOR_PCT {
                vec![GuideLine {
                    value: MUTATION_FLOOR_PCT,
                    color: TARGET,
                    dashed: true,
                }]
            } else {
                Vec::new()
            };
            MultiPlot {
                series,
                guides,
                marks: Vec::new(),
                bottom_ticks,
                mix_changes,
                legend: default_legend(view, term, behavior_group),
                summary_points,
                maximum,
                as_percent: true,
                empty_message: if any_mut {
                    "Zero across these generations"
                } else {
                    "No mutation stats in this range"
                },
            }
        }
        ChartView::Terms => {
            let as_percent = term == 0;
            let value_of = |g: &Trend, raw: f64| {
                if as_percent {
                    raw / g.cases.max(1) as f64 * 100.0
                } else {
                    raw
                }
            };
            let cap = if as_percent { 100.0 } else { f64::INFINITY };
            // Average leader and population mean across merged chunks so long
            // runs reflect actual plateaus instead of saturating at chunk peaks.
            let best: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| {
                    (!c.is_empty()).then(|| chunk_avg(c, |g| value_of(g, g.best[term])).min(cap))
                })
                .collect();
            let mean: Vec<Option<f64>> = chunks
                .iter()
                .map(|c| {
                    (!c.is_empty()).then(|| chunk_avg(c, |g| value_of(g, g.mean[term])).min(cap))
                })
                .collect();
            let band: Vec<[f64; 2]> = chunks
                .iter()
                .zip(&mean)
                .map(|(c, m)| {
                    let mv = m.unwrap_or(0.0);
                    let spread = chunk_avg(c, |g| value_of(g, g.spread[term]));
                    [(mv - spread).max(0.0), (mv + spread).min(cap)]
                })
                .collect();
            let champ: Option<Vec<Option<f64>>> = as_percent.then(|| champ_step_series(&chunks));
            let marks: Vec<(usize, f64)> = chunks
                .iter()
                .enumerate()
                .filter(|(_, c)| c.iter().any(|g| g.promoted))
                .map(|(i, _)| {
                    let y = champ
                        .as_ref()
                        .and_then(|v| v[i])
                        .unwrap_or_else(|| best[i].unwrap_or(0.0));
                    (i, y)
                })
                .collect();
            let summary_points: Vec<[f64; 2]> = (0..n_pts)
                .map(|i| [best[i].unwrap_or(0.0), mean[i].unwrap_or(0.0)])
                .collect();
            let mut series = vec![
                Series {
                    values: mean,
                    color: MEAN,
                    dashed: false,
                    step: false,
                    band: Some(band),
                },
                Series {
                    values: best,
                    color: BEST,
                    dashed: false,
                    step: false,
                    band: None,
                },
            ];
            if let Some(champ_vals) = champ {
                series.push(Series {
                    values: champ_vals,
                    color: CHAMP,
                    dashed: false,
                    step: true,
                    band: None,
                });
            }
            let raw_max = max_of_series(&series).min(cap);
            let show_grad_guide = as_percent && has_auto_curriculum && raw_max >= 25.0;
            let maximum = if show_grad_guide { 100.0 } else { raw_max };
            let guides = if show_grad_guide {
                vec![GuideLine {
                    value: 75.0,
                    color: TARGET,
                    dashed: true,
                }]
            } else {
                Vec::new()
            };
            MultiPlot {
                series,
                guides,
                marks,
                bottom_ticks: Vec::new(),
                mix_changes,
                legend: default_legend(view, term, behavior_group),
                summary_points,
                maximum,
                as_percent,
                empty_message: "Zero across these generations",
            }
        }
    }
}

pub(super) fn default_legend(
    view: ChartView,
    term: usize,
    behavior_group: BehaviorGroup,
) -> Vec<LegendSpec> {
    default_legend_with_swim(view, term, behavior_group, SwimGroup::Stages)
}

fn default_legend_with_swim(
    view: ChartView,
    term: usize,
    behavior_group: BehaviorGroup,
    swim_group: SwimGroup,
) -> Vec<LegendSpec> {
    match view {
        ChartView::Progress => vec![
            LegendSpec {
                label: "Champ",
                color: CHAMP,
                dot: false,
            },
            LegendSpec {
                label: "Pop",
                color: MEAN,
                dot: false,
            },
            LegendSpec {
                label: "Prog",
                color: COURSE,
                dot: false,
            },
            LegendSpec {
                label: "New",
                color: NEW,
                dot: true,
            },
        ],
        ChartView::Doors => vec![
            LegendSpec {
                label: "Left",
                color: CYAN,
                dot: false,
            },
            LegendSpec {
                label: "Right",
                color: CORAL,
                dot: false,
            },
            LegendSpec {
                label: "Champ",
                color: CHAMP,
                dot: false,
            },
            LegendSpec {
                label: "New",
                color: NEW,
                dot: true,
            },
        ],
        ChartView::Behavior => match behavior_group {
            BehaviorGroup::Skills => vec![
                LegendSpec {
                    label: "Goal",
                    color: GREEN,
                    dot: false,
                },
                LegendSpec {
                    label: "Ledge",
                    color: CYAN,
                    dot: false,
                },
                LegendSpec {
                    label: "Dive",
                    color: VIOLET,
                    dot: false,
                },
                LegendSpec {
                    label: "Fall",
                    color: RED,
                    dot: false,
                },
            ],
            BehaviorGroup::Motor => vec![
                LegendSpec {
                    label: "Run",
                    color: CHAMP,
                    dot: false,
                },
                LegendSpec {
                    label: "Jump",
                    color: MEAN,
                    dot: false,
                },
                LegendSpec {
                    label: "Grnd",
                    color: GREEN,
                    dot: false,
                },
                LegendSpec {
                    label: "Air",
                    color: BEST,
                    dot: false,
                },
            ],
            BehaviorGroup::Walls => vec![
                LegendSpec {
                    label: "WJ/vis",
                    color: VIOLET,
                    dot: false,
                },
                LegendSpec {
                    label: "WS %",
                    color: CYAN,
                    dot: false,
                },
            ],
        },
        ChartView::Swim => match swim_group {
            SwimGroup::Stages => vec![
                LegendSpec {
                    label: "2-Way",
                    color: CHAMP,
                    dot: false,
                },
                LegendSpec {
                    label: "Comp",
                    color: GREEN,
                    dot: false,
                },
                LegendSpec {
                    label: "UW",
                    color: CYAN,
                    dot: false,
                },
                LegendSpec {
                    label: "Surf",
                    color: MEAN,
                    dot: false,
                },
            ],
            SwimGroup::Controls => vec![
                LegendSpec {
                    label: "Dive",
                    color: CYAN,
                    dot: false,
                },
                LegendSpec {
                    label: "Supp",
                    color: RED,
                    dot: false,
                },
                LegendSpec {
                    label: "Strk",
                    color: GREEN,
                    dot: false,
                },
                LegendSpec {
                    label: "Sub%",
                    color: MEAN,
                    dot: false,
                },
            ],
        },
        ChartView::Mutation => vec![
            LegendSpec {
                label: "Fine",
                color: GREEN,
                dot: false,
            },
            LegendSpec {
                label: "Base",
                color: MEAN,
                dot: false,
            },
            LegendSpec {
                label: "Expl",
                color: CORAL,
                dot: false,
            },
            LegendSpec {
                label: "Layer",
                color: VIOLET,
                dot: false,
            },
            LegendSpec {
                label: "Head",
                color: CYAN,
                dot: false,
            },
            LegendSpec {
                label: "Unit",
                color: CHAMP,
                dot: false,
            },
            LegendSpec {
                label: "NES",
                color: COURSE,
                dot: false,
            },
        ],
        ChartView::Terms => {
            let mut items = vec![
                LegendSpec {
                    label: "Best",
                    color: BEST,
                    dot: false,
                },
                LegendSpec {
                    label: "Mean",
                    color: MEAN,
                    dot: false,
                },
            ];
            if term == 0 {
                items.push(LegendSpec {
                    label: "Champ",
                    color: CHAMP,
                    dot: false,
                });
            }
            items.push(LegendSpec {
                label: "New",
                color: NEW,
                dot: true,
            });
            items
        }
    }
}

/// Top axis label when plotting percentages (`0..=100%`).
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

impl MultiPlot {
    pub fn point_count(&self) -> usize {
        self.summary_points.len()
    }

    /// A point's position as fractions of the plot, from the top left.
    pub fn position(&self, point: usize, value: f64) -> (f32, f32) {
        let count = self.point_count();
        let x = if count > 1 {
            point as f32 / (count - 1) as f32
        } else {
            0.5
        };
        let y = if self.maximum > 0. {
            1. - (value / self.maximum).clamp(0.0, 1.0) as f32
        } else {
            1.
        };
        (x, y)
    }

    /// Renders gridlines, reference guides, tier dividers, bands, series lines,
    /// bottom event ticks, and promotion markers onto a transparent RGBA buffer.
    pub fn image(&self, width: u32, height: u32, scale: f32) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut canvas = Canvas {
            pixels: SharedPixelBuffer::new(width, height),
            width: width as usize,
            height: height as usize,
        };
        let (w, h, inset) = (width as f32, height as f32, INSET * scale);
        let at = |(x, y): (f32, f32)| (inset + x * (w - 2. * inset), inset + y * (h - 2. * inset));
        if self.maximum <= 0. {
            return canvas.pixels;
        }
        let odd = scale.round() as i32 % 2 == 1;
        let center = |v: f32| if odd { v.floor() + 0.5 } else { v.round() };
        let rows = [0., 0.5, 1.].map(|y| center(at((0., y)).1));
        canvas.segments(rows.map(|y| [(0., y), (w, y)]), 0.5 * scale, GRID);

        for guide in &self.guides {
            if guide.value <= self.maximum && guide.value > 0.0 {
                let y = center(at(self.position(0, guide.value)).1);
                if guide.dashed {
                    canvas.dashed_segments([[(0., y), (w, y)]], 0.65 * scale, guide.color, scale);
                } else {
                    canvas.segments([[(0., y), (w, y)]], 0.65 * scale, guide.color);
                }
            }
        }

        let columns = self.mix_changes.iter().map(|(x, _)| center(at((*x, 0.)).0));
        canvas.segments(columns.map(|x| [(x, 0.), (x, h)]), 0.5 * scale, MIX);

        // Draw shaded ±1σ bands behind all curves.
        for s in &self.series {
            if let Some(band) = &s.band
                && band.len() == self.point_count()
                && band.iter().any(|b| b[1] > b[0])
            {
                let mut band_pts: Vec<(f32, f32, f32)> = (0..band.len())
                    .map(|i| {
                        let (x, y_hi) = at(self.position(i, band[i][1]));
                        let (_, y_lo) = at(self.position(i, band[i][0]));
                        (x, y_hi, y_lo)
                    })
                    .collect();
                if let [(_, y_hi, y_lo)] = band_pts[..] {
                    band_pts = vec![(inset, y_hi, y_lo), (w - inset, y_hi, y_lo)];
                }
                canvas.band(&band_pts, 0.20, SPREAD);
            }
        }

        // Draw series lines in declaration order.
        for s in &self.series {
            let mut segs: Vec<[(f32, f32); 2]> = Vec::new();
            let mut prev: Option<(f32, f32)> = None;
            let mut single: Option<(f32, f32)> = None;
            let mut present_count = 0usize;
            for (i, val) in s.values.iter().enumerate() {
                if let Some(v) = val {
                    present_count += 1;
                    let pt = at(self.position(i, *v));
                    single = Some(pt);
                    if let Some(p) = prev {
                        if s.step {
                            let corner = (pt.0, p.1);
                            segs.push([p, corner]);
                            segs.push([corner, pt]);
                        } else {
                            segs.push([p, pt]);
                        }
                    }
                    prev = Some(pt);
                } else {
                    prev = None;
                }
            }
            if present_count == 1
                && let Some((_, y)) = single
            {
                segs.push([(inset, y), (w - inset, y)]);
            }
            if !segs.is_empty() {
                if s.dashed {
                    canvas.dashed_segments(segs, scale, s.color, scale);
                } else {
                    canvas.segments(segs, scale, s.color);
                }
            }
        }

        // Subtle ticks along the bottom edge (migrations / champion pins).
        if !self.bottom_ticks.is_empty() {
            let y_bot = at((0., 1.)).1;
            let y_top = (y_bot - 4.0 * scale).max(inset);
            for &(x_frac, color) in &self.bottom_ticks {
                let x = center(at((x_frac, 1.)).0);
                canvas.segments([[(x, y_top), (x, y_bot)]], 0.75 * scale, color);
            }
        }

        let marks = self.marks.iter().map(|&(i, v)| at(self.position(i, v)));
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

pub(super) const RACE_COLORS: [[u8; 3]; 4] = [CYAN, CHAMP, NEW, GREEN];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RaceMetric {
    /// Continuous 0–100% course progress (exits + partial waypoints/geodesic).
    Progress,
    /// Validated champion worse-door exit rate (0–100%, step curve).
    ChampExits,
    /// Population mean worse-door exit rate (0–100%).
    PopExits,
    /// Population fall rate (0–100%).
    Falls,
    /// Population run-held rate (0–100%).
    Run,
    /// Population composite swim completion rate (0–100%).
    Swim,
}

impl RaceMetric {
    pub fn next(self, has_swim: bool) -> Self {
        match self {
            Self::Progress => Self::ChampExits,
            Self::ChampExits => Self::PopExits,
            Self::PopExits => Self::Falls,
            Self::Falls => Self::Run,
            Self::Run => {
                if has_swim {
                    Self::Swim
                } else {
                    Self::Progress
                }
            }
            Self::Swim => Self::Progress,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Progress => "Progress",
            Self::ChampExits => "Champ %",
            Self::PopExits => "Pop %",
            Self::Falls => "Fall %",
            Self::Run => "Run %",
            Self::Swim => "Swim %",
        }
    }

    pub fn is_step(self) -> bool {
        matches!(self, Self::ChampExits)
    }

    pub fn show_grad_guide(self) -> bool {
        matches!(self, Self::Progress | Self::ChampExits | Self::PopExits)
    }
}

#[derive(Debug, Clone)]
pub(super) struct RaceSeries {
    pub color: [u8; 3],
    pub step: bool,
    /// Ordered `(generation, value_percent)` pairs in `0.0..=100.0`.
    pub points: Vec<(u32, f64)>,
    /// Generations where auto-curriculum graduated to a higher tier.
    pub graduations: Vec<u32>,
}

/// Renders up to 4 runs overlaid on a shared generation X-axis (`1..=max_gen`).
/// Returns `(pixel_buffer, y_axis_max_percent, max_generation)`.
pub(super) fn render_race_chart(
    series: &[RaceSeries],
    show_grad_guide: bool,
    width: u32,
    height: u32,
    scale: f32,
) -> (SharedPixelBuffer<Rgba8Pixel>, f64, u32) {
    let mut canvas = Canvas {
        pixels: SharedPixelBuffer::new(width, height),
        width: width as usize,
        height: height as usize,
    };
    let max_gen = series
        .iter()
        .filter_map(|s| s.points.last().map(|(g, _)| *g))
        .max()
        .unwrap_or(0);
    if width < 8 || height < 8 || series.is_empty() || max_gen == 0 {
        return (canvas.pixels, 0.0, max_gen);
    }

    let raw_max = series
        .iter()
        .flat_map(|s| s.points.iter().map(|(_, v)| *v))
        .fold(0.0_f64, f64::max)
        .min(100.0);
    let max_y = if (show_grad_guide && raw_max >= 25.0) || raw_max >= 55.0 {
        100.0
    } else {
        raw_max.max(10.0)
    };

    let (w, h) = (width as f32, height as f32);
    let inset = INSET * scale;
    let span_x = (w - 2. * inset).max(1.0);
    let span_y = (h - 2. * inset).max(1.0);
    let gen_span = max_gen.saturating_sub(1).max(1) as f32;
    let x_of = |g: u32| {
        if max_gen <= 1 {
            w * 0.5
        } else {
            inset + (g.saturating_sub(1) as f32 / gen_span).clamp(0.0, 1.0) * span_x
        }
    };
    let y_of = |val: f64| inset + (1.0 - (val / max_y).clamp(0.0, 1.0) as f32) * span_y;
    let center = |p: f32| p.floor() + 0.5;

    // Horizontal grid lines (0%, 50%, 100%).
    let grid_lines = [0.0, max_y * 0.5, max_y].map(|v| {
        let y = center(y_of(v));
        [(0.0, y), (w, y)]
    });
    canvas.segments(grid_lines, 0.5 * scale, GRID);

    // 75% curriculum graduation target guide.
    if show_grad_guide && max_y >= 75.0 {
        let gy = center(y_of(75.0));
        canvas.dashed_segments([[(0.0, gy), (w, gy)]], 0.65 * scale, TARGET, scale);
    }

    let budget = ((width as f32 / scale.max(0.5)) / 2.0).clamp(8.0, POINTS as f32) as usize;
    for s in series {
        if s.points.is_empty() {
            continue;
        }
        let chunk = s.points.len().div_ceil(budget).max(1);
        let sampled: Vec<(f32, f32)> = s
            .points
            .chunks(chunk)
            .map(|c| {
                let g = c.last().unwrap().0;
                let v = if s.step {
                    c.last().unwrap().1
                } else {
                    c.iter().map(|(_, v)| *v).sum::<f64>() / c.len() as f64
                };
                (x_of(g), y_of(v))
            })
            .collect();
        let mut segs: Vec<[(f32, f32); 2]> = Vec::new();
        if let [only] = sampled[..] {
            segs.push([(inset, only.1), (w - inset, only.1)]);
        } else {
            for pair in sampled.windows(2) {
                if s.step {
                    let corner = (pair[1].0, pair[0].1);
                    segs.push([pair[0], corner]);
                    segs.push([corner, pair[1]]);
                } else {
                    segs.push([pair[0], pair[1]]);
                }
            }
        }
        canvas.segments(segs, 1.2 * scale, s.color);
        if let Some(&end_pt) = sampled.last() {
            canvas.discs([end_pt], 2.6 * scale, s.color);
        }
        if !s.graduations.is_empty() {
            let grad_pts = s.graduations.iter().filter_map(|&g| {
                let val = s.points.iter().find(|(pg, _)| *pg >= g).map(|(_, v)| *v)?;
                Some((x_of(g), y_of(val)))
            });
            canvas.discs(grad_pts, 3.2 * scale, s.color);
        }
    }

    (canvas.pixels, max_y, max_gen)
}

/// Compact inline progress sparkline (`0..=100` samples) for a Run Card.
pub(super) fn card_sparkline(
    values: &[u8],
    color: [u8; 3],
    width: u32,
    height: u32,
    scale: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut canvas = Canvas {
        pixels: SharedPixelBuffer::new(width, height),
        width: width as usize,
        height: height as usize,
    };
    if width < 6 || height < 6 || values.is_empty() {
        return canvas.pixels;
    }
    let (w, h) = (width as f32, height as f32);
    let pad = (2.0 * scale).min(h * 0.18);
    let max_val = values.iter().copied().max().unwrap_or(0).max(25) as f32;
    let y_max = if max_val >= 50.0 { 100.0 } else { max_val };
    let y_of = |v: f32| pad + (1.0 - (v / y_max).clamp(0.0, 1.0)) * (h - 2.0 * pad);
    let y_base = h - pad;

    if y_max >= 75.0 {
        let ty = y_of(75.0);
        canvas.segments([[(0.0, ty), (w, ty)]], 0.5 * scale, GRID);
    }

    let n = values.len();
    let pts: Vec<(f32, f32)> = values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = if n <= 1 {
                w * 0.5
            } else {
                pad + (i as f32 / (n - 1) as f32) * (w - 2.0 * pad)
            };
            (x, y_of(f32::from(v)))
        })
        .collect();

    if pts.len() == 1 {
        let (_, y) = pts[0];
        canvas.band(&[(pad, y, y_base), (w - pad, y, y_base)], 0.18, color);
        canvas.segments([[(pad, y), (w - pad, y)]], scale, color);
    } else {
        let band_pts: Vec<(f32, f32, f32)> = pts.iter().map(|&(x, y)| (x, y, y_base)).collect();
        canvas.band(&band_pts, 0.18, color);
        canvas.segments(pts.windows(2).map(|p| [p[0], p[1]]), 1.05 * scale, color);
        if let Some(&end) = pts.last() {
            canvas.discs([end], 1.8 * scale, color);
        }
    }
    canvas.pixels
}

struct Canvas {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    width: usize,
    height: usize,
}

impl Canvas {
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

    fn dashed_segments(
        &mut self,
        segments: impl IntoIterator<Item = [(f32, f32); 2]>,
        half: f32,
        color: [u8; 3],
        scale: f32,
    ) {
        let dash = 5.0 * scale;
        let period = 9.0 * scale;
        let mut pieces = Vec::new();
        let mut phase = 0.0_f32;
        for [(ax, ay), (bx, by)] in segments {
            let len = (bx - ax).hypot(by - ay);
            if len <= 1e-4 {
                continue;
            }
            let (ux, uy) = ((bx - ax) / len, (by - ay) / len);
            let mut pos = 0.0_f32;
            while pos < len {
                let rem_in_period = period - (phase % period);
                let in_dash = (phase % period) < dash;
                let step = if in_dash {
                    (dash - (phase % period)).min(len - pos)
                } else {
                    rem_in_period.min(len - pos)
                };
                if in_dash && step > 0.1 {
                    pieces.push([
                        (ax + ux * pos, ay + uy * pos),
                        (ax + ux * (pos + step), ay + uy * (pos + step)),
                    ]);
                }
                pos += step;
                phase += step;
            }
        }
        self.segments(pieces, half, color);
    }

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
    use engine_agent::trainer::GenerationBehavior;
    use engine_common::{ClockDuckCoursePattern as Pattern, CoursePattern};

    fn trend(generation: u32, best: f64, mean: f64, promoted: bool) -> Trend {
        Trend {
            generation,
            best: [best, 0., 0., 0., 0., 0.],
            mean: [mean, 0., 0., 0., 0., 0.],
            spread: [0.; 6],
            cases: 2,
            mix: vec![CoursePattern::ClockDuck(Pattern::Platforms)],
            tier: None,
            graduated_to: None,
            auto_curriculum: false,
            champion_worse_exits: best.round().max(0.0) as u32,
            promoted,
            behavior: None,
            swim: None,
            mutation_arms: None,
            migrated: false,
            champion_pinned: false,
        }
    }

    #[test]
    fn terms_view_marks_new_champions_and_scales_to_the_largest_value() {
        let history: Vec<_> = [(1., 1., true), (1., 1.5, false), (0.5, 2., true)]
            .into_iter()
            .enumerate()
            .map(|(i, (best, mean, promoted))| {
                let mut t = trend(i as u32 + 1, best, mean, promoted);
                t.best[1] = best;
                t.mean[1] = mean;
                t
            })
            .collect();
        let checked = build_view(&history, ChartView::Terms, 1, BehaviorGroup::Skills, 400.);
        assert_eq!(checked.summary_points, vec![[1., 1.], [1., 1.5], [0.5, 2.]]);
        assert_eq!(checked.marks, vec![(0, 1.), (2, 0.5)]);
        assert_eq!(checked.maximum, 2.);
        let image = checked.image(101, 51, 1.);
        let pixel = |x: usize, y: usize| image.as_slice()[y * 101 + x];
        let opaque = |[r, g, b]: [u8; 3]| Rgba8Pixel::new(r, g, b, 255);
        assert_eq!(pixel(30, 25), opaque(BEST));
        assert_eq!(pixel(50, 15), opaque(MEAN));
        assert_eq!(pixel(5, 25), opaque(NEW));
        assert_eq!(pixel(95, 35), opaque(NEW));
        assert_eq!(pixel(50, 40).a, 0);
        assert_eq!(pixel(50, 46).a, 255);

        let zero = build_view(
            &[trend(1, 0., 0., true)],
            ChartView::Terms,
            1,
            BehaviorGroup::Skills,
            400.,
        );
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
    fn long_runs_merge_generations_truthfully_and_place_mix_changes_between_points() {
        let mut history: Vec<_> = (1..=1000)
            .map(|g| {
                let mut t = trend(g, 0., 0., g % 100 == 1);
                t.best[1] = g as f64;
                t.mean[1] = 1.;
                t
            })
            .collect();
        for g in &mut history[500..] {
            g.mix = vec![CoursePattern::ClockDuck(Pattern::Terraces)];
        }
        let plot = build_view(&history, ChartView::Terms, 1, BehaviorGroup::Skills, 400.);
        // Five generations per point: both best and mean average across chunks
        // so long plateaus are not visually saturated at chunk spikes.
        assert_eq!(plot.point_count(), 200);
        assert_eq!(plot.summary_points[0], [3., 1.]);
        assert_eq!(plot.summary_points[199], [998., 1.]);
        assert_eq!(plot.marks.len(), 10);
        let [(change, label)] = &plot.mix_changes[..] else {
            panic!("{:?}", plot.mix_changes)
        };
        assert_eq!(label, "Mix");
        let point_100 = plot.position(100, 0.).0;
        assert!(*change < point_100 && *change > plot.position(99, 0.).0);

        assert_eq!(
            build_view(&history, ChartView::Terms, 1, BehaviorGroup::Skills, 186.).point_count(),
            91
        );

        let single = build_view(
            &history[..1],
            ChartView::Terms,
            1,
            BehaviorGroup::Skills,
            400.,
        );
        assert_eq!(single.position(0, 1.), (0.5, 0.));
        let image = single.image(40, 20, 1.);
        assert_eq!(
            image.as_slice()[5 * 40 + 8],
            Rgba8Pixel::new(BEST[0], BEST[1], BEST[2], 255)
        );
    }

    #[test]
    fn progress_doors_behavior_and_mutation_views_render_distinct_signals() {
        let history: Vec<Trend> = (1..=60)
            .map(|g| {
                let tier = if g <= 30 { 0 } else { 1 };
                let mix = if tier == 0 {
                    vec![CoursePattern::ClockDuck(Pattern::Steps)]
                } else {
                    vec![CoursePattern::ClockDuck(Pattern::Overhangs)]
                };
                Trend {
                    generation: g,
                    best: [
                        if g > 15 { 3.0 } else { 0.0 },
                        1.0,
                        1.0,
                        1.0,
                        600.0,
                        16200.0,
                    ],
                    mean: [
                        if g > 15 { 1.5 } else { 0.0 },
                        0.5,
                        0.5,
                        0.5,
                        500.0,
                        16200.0,
                    ],
                    spread: [0.4, 0., 0., 0., 0., 0.],
                    cases: 4,
                    mix,
                    tier: Some(tier),
                    graduated_to: (g == 30).then_some(1),
                    auto_curriculum: true,
                    champion_worse_exits: if g > 20 { 2 } else { 0 },
                    promoted: g == 1 || g == 21,
                    behavior: Some(GenerationBehavior {
                        run_fraction: 0.7,
                        jump_fraction: 0.4,
                        jump_press_hz: 1.5,
                        grounded_jump_fraction: 0.8,
                        dive_fraction: if g < 40 { 0.9 } else { 0.1 },
                        ledge_fraction: if g < 40 { 0.02 } else { 0.15 },
                        airborne_fraction: 0.5,
                        fall_fraction: 0.05,
                        goal_push_fraction: 0.65,
                        left_exit_fraction: 0.3,
                        right_exit_fraction: 0.55,
                        wall_jumps_per_visit: 0.45,
                        wall_slide_fraction: 0.025,
                        ..Default::default()
                    }),
                    swim: None,
                    mutation_arms: Some([0.22, 0.18, 0.10, 0.14, 0.10, 0.12, 0.14]),
                    migrated: g == 25 || g == 50,
                    champion_pinned: g == 12,
                }
            })
            .collect();

        // Progress view shows non-zero continuous course progress even before first exit,
        // snaps to 100% with 75% graduation guide once values exceed 25%, and marks promotions on Champ.
        let early = build_view(
            &history[..10],
            ChartView::Progress,
            0,
            BehaviorGroup::Skills,
            400.,
        );
        assert!(early.maximum > 5.0 && early.maximum < 25.0);
        assert!(early.guides.is_empty());

        let full = build_view(
            &history,
            ChartView::Progress,
            0,
            BehaviorGroup::Skills,
            400.,
        );
        assert_eq!(full.maximum, 100.0);
        assert_eq!(full.guides.len(), 1);
        assert!((full.guides[0].value - 75.0).abs() < 1e-6);
        assert_eq!(full.mix_changes.len(), 1);
        assert_eq!(full.mix_changes[0].1, "T1");
        assert_eq!(full.marks, vec![(0, 0.0), (20, 50.0)]);
        let img = full.image(160, 80, 1.0);
        assert!(img.as_slice().iter().any(|p| p.a > 20 && p.a < 120));

        // Doors view separates left (30%) and right (55%) exits alongside Champ (50%).
        let doors = build_view(&history, ChartView::Doors, 0, BehaviorGroup::Skills, 400.);
        assert_eq!(doors.series.len(), 3);
        assert_eq!(doors.maximum, 100.0);
        assert!((doors.summary_points[0][0] - 30.0).abs() < 1e-4);
        assert!((doors.summary_points[0][1] - 55.0).abs() < 1e-4);

        // Behavior view supports Skills, Motor, and Walls groups.
        let skills = build_view(
            &history,
            ChartView::Behavior,
            0,
            BehaviorGroup::Skills,
            400.,
        );
        assert_eq!(skills.series.len(), 4);
        assert!(skills.maximum > 85.0);
        let motor = build_view(&history, ChartView::Behavior, 0, BehaviorGroup::Motor, 400.);
        assert_eq!(motor.series.len(), 4);
        assert!(motor.maximum > 75.0);
        let walls = build_view(&history, ChartView::Behavior, 0, BehaviorGroup::Walls, 400.);
        assert_eq!(walls.series.len(), 2);
        assert!(!walls.as_percent);
        assert!((walls.maximum - 2.5).abs() < 1e-4);
        assert!((walls.summary_points[0][0] - 0.45).abs() < 1e-4);
        assert!((walls.summary_points[0][1] - 2.5).abs() < 1e-4);
        let empty_walls = build_view(&[], ChartView::Behavior, 0, BehaviorGroup::Walls, 400.);
        assert!(!empty_walls.as_percent);

        // Mutation view plots all 7 arm shares, the floor guide, and migration/pin bottom ticks.
        let mut_plot = build_view(
            &history,
            ChartView::Mutation,
            0,
            BehaviorGroup::Skills,
            400.,
        );
        assert_eq!(mut_plot.series.len(), MutationArm::ALL.len());
        assert_eq!(mut_plot.guides.len(), 1);
        assert!((mut_plot.guides[0].value - MUTATION_FLOOR_PCT).abs() < 1e-6);
        assert_eq!(mut_plot.bottom_ticks.len(), 3);
        assert!(
            mut_plot
                .image(160, 80, 1.0)
                .as_slice()
                .iter()
                .any(|p| p.a == 255)
        );
    }

    #[test]
    fn system_sparkline_renders_target_workers_and_cpu_series() {
        let empty = system_sparkline(&[], Some(0.75), 60, 24, 1.);
        assert!(empty.as_slice().iter().all(|p| p.a == 0));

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
    fn chart_scope_slices_all_current_tier_and_last_100() {
        let mut history: Vec<Trend> = (1..=120)
            .map(|g| {
                let tier = if g <= 60 { 0 } else { 1 };
                let mix = if tier == 0 {
                    vec![CoursePattern::ClockDuck(Pattern::Steps)]
                } else {
                    vec![CoursePattern::ClockDuck(Pattern::Overhangs)]
                };
                let mut t = trend(g, 0., 0., g == 1 || g == 70);
                t.best[0] = if tier == 0 { 4.0 } else { 1.0 };
                t.mean[0] = if tier == 0 { 2.0 } else { 0.5 };
                t.spread[0] = 0.5;
                t.cases = 4;
                t.mix = mix;
                t.tier = Some(tier);
                t.graduated_to = (g == 60).then_some(1);
                t.champion_worse_exits = if tier == 0 { 3 } else { 1 };
                t
            })
            .collect();
        let full = build_view(&history, ChartView::Terms, 0, BehaviorGroup::Skills, 400.);
        assert_eq!(full.maximum, 100.0);
        assert_eq!(full.mix_changes.len(), 1);
        assert_eq!(full.mix_changes[0].1, "T1");
        assert_eq!(percent_scale_label(full.maximum), "100%");

        let tier_only = ChartScope::CurrentTier.slice(&history);
        assert_eq!(tier_only.len(), 60);
        assert_eq!(tier_only[0].generation, 61);
        let tier_plot = build_view(tier_only, ChartView::Terms, 0, BehaviorGroup::Skills, 400.);
        assert!((tier_plot.maximum - 25.0).abs() < 1e-6);
        assert!(tier_plot.mix_changes.is_empty());

        assert_eq!(ChartScope::Last100.slice(&history).len(), 100);
        let img = tier_plot.image(100, 60, 1.0);
        assert!(img.as_slice().iter().any(|p| p.a > 20 && p.a < 120));
        history.clear();
        assert!(ChartScope::CurrentTier.slice(&history).is_empty());
    }

    #[test]
    fn race_chart_and_card_sparkline_render_multi_run_curves() {
        let s1 = RaceSeries {
            color: RACE_COLORS[0],
            step: false,
            points: (1..=30).map(|g| (g, (g as f64 * 2.5).min(100.0))).collect(),
            graduations: vec![25],
        };
        let s2 = RaceSeries {
            color: RACE_COLORS[1],
            step: false,
            points: (1..=20).map(|g| (g, g as f64 * 1.5)).collect(),
            graduations: Vec::new(),
        };
        let (img, max_y, max_gen) = render_race_chart(&[s1, s2], true, 240, 120, 1.0);
        assert_eq!(max_y, 100.0);
        assert_eq!(max_gen, 30);
        // Both cyan (s1) and gold (s2) pixels should be visible.
        let pixels = img.as_slice();
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 200 && p.b > p.r.saturating_add(50) && p.g > p.r.saturating_add(40)),
            "expected cyan pixels for series 1"
        );
        assert!(
            pixels
                .iter()
                .any(|p| p.a > 200 && p.r > p.b.saturating_add(60) && p.g > p.b.saturating_add(30)),
            "expected gold pixels for series 2"
        );

        let spark = card_sparkline(&[0, 10, 25, 40, 65, 80], COURSE, 80, 24, 1.0);
        assert!(spark.as_slice().iter().any(|p| p.a > 200));
        assert!(spark.as_slice().iter().any(|p| p.a > 10 && p.a < 100));
        let empty = card_sparkline(&[], COURSE, 80, 24, 1.0);
        assert!(empty.as_slice().iter().all(|p| p.a == 0));
    }

    #[test]
    fn thinned_history_keeps_x_axis_linear_in_generation_and_last100_exact() {
        // Simulate a compacted 25,000-gen wire snapshot: sparse prefix (every 50 gens
        // plus Tier 1 transition at gen 5,000) followed by a dense 500-gen verbatim tail.
        let mut gens: Vec<u32> = (1..24_501).step_by(50).collect();
        if !gens.contains(&5_000) {
            gens.push(5_000);
            gens.sort_unstable();
        }
        gens.extend(24_501..=25_000);

        let history: Vec<Trend> = gens
            .into_iter()
            .map(|g| {
                let tier = if g >= 5_000 { 1 } else { 0 };
                let mix = if tier == 0 {
                    vec![CoursePattern::ClockDuck(Pattern::Steps)]
                } else {
                    vec![CoursePattern::ClockDuck(Pattern::Overhangs)]
                };
                Trend {
                    generation: g,
                    best: [4.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    mean: [2.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    spread: [0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
                    cases: 6,
                    mix,
                    tier: Some(tier),
                    graduated_to: (g == 5_000).then_some(1),
                    auto_curriculum: true,
                    champion_worse_exits: 4,
                    promoted: g == 5_000,
                    behavior: None,
                    swim: None,
                    mutation_arms: None,
                    migrated: false,
                    champion_pinned: false,
                }
            })
            .collect();

        let full = build_view(
            &history,
            ChartView::Progress,
            0,
            BehaviorGroup::Skills,
            400.,
        );
        assert_eq!(full.mix_changes.len(), 1);
        assert_eq!(full.mix_changes[0].1, "T1");
        // Gen 5,000 out of 25,000 must sit near x = 0.20 (not stretched by the 500-gen tail).
        assert!(
            (full.mix_changes[0].0 - 0.20).abs() < 0.01,
            "expected T1 marker near x=0.20, got {}",
            full.mix_changes[0].0
        );

        let last100 = ChartScope::Last100.slice(&history);
        assert_eq!(last100.len(), 100);
        assert_eq!(last100.first().unwrap().generation, 24_901);
        assert_eq!(last100.last().unwrap().generation, 25_000);
    }

    #[test]
    fn swim_chart_and_race_metric_gate_and_render_cleanly() {
        use engine_agent::duck_recipe::Fitness;
        use engine_agent::trainer::{
            CurriculumReviewMode, LiveChampion, LiveChampionContext, MirrorAggregation, SwimSummary,
        };
        use scenario_clock::duck_swim::{DuckSwimPairFitness, DuckSwimScore};

        // Dry runs omit Swim from both chart and Runs Dashboard race metric cycles.
        assert_eq!(ChartView::Behavior.next(false), ChartView::Mutation);
        assert_eq!(ChartView::Behavior.next(true), ChartView::Swim);
        assert_eq!(ChartView::Swim.next(true), ChartView::Mutation);
        assert_eq!(RaceMetric::Run.next(false), RaceMetric::Progress);
        assert_eq!(RaceMetric::Run.next(true), RaceMetric::Swim);
        assert_eq!(RaceMetric::Swim.next(true), RaceMetric::Progress);
        assert_eq!(RaceMetric::Swim.label(), "Swim %");

        let live = LiveChampion {
            genome: "deadbeef".into(),
            generation: 4,
            context: LiveChampionContext {
                tier: Some(1),
                case_mix: vec![CoursePattern::ClockDuck(Pattern::Overhangs)],
                cases_per_generation: 6,
                curriculum_review: CurriculumReviewMode::PrimaryRobustRetention,
                mirror_aggregation: MirrorAggregation::default(),
                mask_water_map: false,
            },
            dry_fitness: Fitness::default(),
            swim_both_ways: 1,
            swim_completed: 2,
            swim_visits: 2,
            swim_median: DuckSwimPairFitness {
                worse: DuckSwimScore::default(),
                better: DuckSwimScore::default(),
            },
        };
        let history: Vec<Trend> = (1..=6)
            .map(|g| {
                let mut t = trend(g, 2.0, 1.0, g == 4);
                let submerged_case = g != 2;
                t.swim = Some(SwimSummary {
                    submerged_case,
                    lesson_kind: Some(if submerged_case {
                        scenario_clock::duck_swim::DuckSwimKind::Submerged
                    } else {
                        scenario_clock::duck_swim::DuckSwimKind::Surface
                    }),
                    completion_fraction: 0.1 * g as f32,
                    both_ways_fraction: 0.05 * g as f32,
                    underwater_fraction: submerged_case.then_some(0.12 * g as f32),
                    surface_fraction: 0.15 * g as f32,
                    far_bank_fraction: 0.1 * g as f32,
                    far_bank_contact_fraction: Some(0.12 * g as f32),
                    mean_max_far_bank_streak: Some(1.5 * g as f32),
                    mean_underwater_tick: submerged_case.then_some(220.0),
                    mean_surface_tick: Some(340.0),
                    mean_ascent_lateral_error_r: submerged_case.then_some(0.85),
                    mean_surface_remaining_ticks: Some(560.0),
                    mean_stages: 0.5 * g as f32,
                    mean_leg_progress: 0.4,
                    mean_max_submerged: 0.6,
                    mean_dive_ticks: 18.0 * g as f32,
                    mean_swim_strokes: 4.0 * g as f32,
                    mean_suppressed_dive_ticks: 3.0 * g as f32,
                    nes_pairs: 16,
                    nes_dry_ties: 4,
                    nes_conflicts: 2,
                    nes_wet_decided: 4,
                    best_swim: DuckSwimPairFitness {
                        worse: DuckSwimScore::default(),
                        better: DuckSwimScore::default(),
                    },
                    paired_bank_exit_completion_fraction: None,
                    paired_bank_exit_both_ways_fraction: None,
                    paired_bank_exit_contact_fraction: None,
                    paired_bank_exit_mean_max_streak: None,
                    live_champion: (g >= 4).then(|| {
                        let mut c = live.clone();
                        if g >= 6 {
                            c.genome = "cafebabe".into();
                            c.generation = 6;
                        }
                        c
                    }),
                });
                t
            })
            .collect();

        let stages = build_view_with_swim(
            &history,
            ChartView::Swim,
            0,
            BehaviorGroup::Skills,
            SwimGroup::Stages,
            400.0,
        );
        assert_eq!(stages.series.len(), 4);
        // Series 1 is `uw` (underwater reach): None on surface-only gen 2, Some on submerged gen 3.
        assert_eq!(stages.series[1].values[1], None);
        assert!(stages.series[1].values[2].is_some());
        // Bottom ticks mark LiveChampion promotions (gen 4 and gen 6).
        assert_eq!(stages.bottom_ticks.len(), 2);
        let img = stages.image(160, 80, 1.0);
        assert!(img.as_slice().iter().any(|p| p.a > 200));

        let controls = build_view_with_swim(
            &history,
            ChartView::Swim,
            0,
            BehaviorGroup::Skills,
            SwimGroup::Controls,
            400.0,
        );
        assert_eq!(controls.series.len(), 4);
        assert!(!controls.as_percent);
        let c_img = controls.image(160, 80, 1.0);
        assert!(c_img.as_slice().iter().any(|p| p.a > 200));
    }
}
