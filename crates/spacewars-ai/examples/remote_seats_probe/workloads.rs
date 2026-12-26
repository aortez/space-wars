use crate::codec::{CodecHarness, Method, RetainedStats, verify_roundtrip};
use engine_common::{
    Camera2, CombatBreakSettings, DirtMode, Fill, MaterialAsteroidSettings,
    MaterialAsteroidSeverity, RenderColor, RenderFrame, RenderPoint, RenderPointPool,
    RenderPolygon, RenderPrimitive, RenderText, Scenario, TextAnchor,
};
use engine_core::planning::Work;
use engine_rapier::terrain::GrainShape;
use scenario_pizza::{PizzaBounds, PizzaConfig, PizzaScenario, capacity_lab};
use scenario_scorched_earth::{CpuPolicy, ScorchedConfig, ScorchedScenario};
use scenario_spacewars::{
    PlayerId,
    surface_sortie::{
        SurfaceSortieScenario, SurfaceSortieState,
        camera::{CameraFocus, CameraTarget},
        live_planning::LiveObjectivePlanner,
    },
};
use serde::Serialize;
use spacewars_ai::{
    BrainReset,
    mission_evaluation::{DEFAULT_WORK, MissionEvaluator},
    mission_policy::{MissionBot, MissionPolicy},
};
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};

pub const VIEWPORT_W: f32 = 1024.0;
pub const VIEWPORT_H: f32 = 768.0;
const MIN_RASTER_SCALE: f32 = 0.1;
const STEP: Duration = Duration::from_nanos(16_666_667);
const SPACEWARS_WORK: Work = Work {
    graph: DEFAULT_WORK.graph,
    physics_queries: 384,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Quiet,
    Busy,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct MethodSample {
    pub bytes: usize,
    pub encode_us: f64,
    pub decode_expand_us: f64,
    pub decode_ref_us: f64,
    pub defs_sent: usize,
    pub refs_sent: usize,
    pub def_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameSample {
    pub workload: String,
    pub tick: u64,
    pub phase: Phase,
    pub entities: usize,
    pub frame_count: usize,
    pub primitive_count: usize,
    pub polygon_count: usize,
    pub hint_count: usize,
    pub hinted_polygon_count: usize,
    pub step_us: f64,
    pub prepare_local_us: f64,
    pub prepare_extra_us: f64,
    pub raw_json_bytes: usize,
    pub max_px_err_compact: f32,
    pub max_px_err_retained: f32,
    pub methods: Vec<(String, MethodSample)>,
    pub hz30_zstd_bytes: Option<usize>,
    pub hz30_delta_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MethodSummary {
    pub method: String,
    pub samples: usize,
    pub mean_bytes: f64,
    pub p95_bytes: usize,
    pub max_bytes: usize,
    pub mean_kib_s_60hz: f64,
    pub p95_kib_s_60hz: f64,
    pub mean_encode_us: f64,
    pub p95_encode_us: f64,
    pub max_encode_us: f64,
    pub mean_decode_expand_us: f64,
    pub p95_decode_expand_us: f64,
    pub mean_decode_ref_us: f64,
    pub total_defs_sent: usize,
    pub total_refs_sent: usize,
    pub total_def_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PhaseSummary {
    pub phase: String,
    pub samples: usize,
    pub mean_entities: f64,
    pub max_entities: usize,
    pub mean_primitives: f64,
    pub max_primitives: usize,
    pub mean_hints: f64,
    pub mean_hinted_polygons: f64,
    pub mean_step_us: f64,
    pub p95_step_us: f64,
    pub mean_prepare_local_us: f64,
    pub p95_prepare_local_us: f64,
    pub mean_prepare_extra_us: f64,
    pub p95_prepare_extra_us: f64,
    pub mean_raw_json_bytes: f64,
    pub max_raw_json_bytes: usize,
    pub max_px_err_compact: f32,
    pub max_px_err_retained: f32,
    pub hz30_zstd_mean_bytes: Option<f64>,
    pub hz30_zstd_kib_s: Option<f64>,
    pub hz30_delta_mean_bytes: Option<f64>,
    pub hz30_delta_kib_s: Option<f64>,
    pub methods: Vec<MethodSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkloadSummary {
    pub workload: String,
    pub description: String,
    pub phases: Vec<PhaseSummary>,
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000_000.0
}

fn pct_usize(sorted: &[usize], num: usize, den: usize) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    sorted[(sorted.len() * num / den).min(sorted.len() - 1)]
}

fn pct_f64(sorted: &[f64], num: usize, den: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[(sorted.len() * num / den).min(sorted.len() - 1)]
}

fn summarize_phase(label: &str, rows: &[&FrameSample]) -> PhaseSummary {
    let n = rows.len().max(1) as f64;
    let mut step_us: Vec<f64> = rows.iter().map(|r| r.step_us).collect();
    let mut prep_local: Vec<f64> = rows.iter().map(|r| r.prepare_local_us).collect();
    let mut prep_extra: Vec<f64> = rows.iter().map(|r| r.prepare_extra_us).collect();
    step_us.sort_by(f64::total_cmp);
    prep_local.sort_by(f64::total_cmp);
    prep_extra.sort_by(f64::total_cmp);

    let mut method_summaries = Vec::with_capacity(Method::ALL.len());
    for (idx, method) in Method::ALL.iter().enumerate() {
        let mut bytes: Vec<usize> = rows.iter().map(|r| r.methods[idx].1.bytes).collect();
        let mut enc: Vec<f64> = rows.iter().map(|r| r.methods[idx].1.encode_us).collect();
        let mut dec_exp: Vec<f64> = rows
            .iter()
            .map(|r| r.methods[idx].1.decode_expand_us)
            .collect();
        let dec_ref_sum: f64 = rows.iter().map(|r| r.methods[idx].1.decode_ref_us).sum();
        bytes.sort_unstable();
        enc.sort_by(f64::total_cmp);
        dec_exp.sort_by(f64::total_cmp);
        let mean_bytes = bytes.iter().sum::<usize>() as f64 / n;
        let p95_bytes = pct_usize(&bytes, 95, 100);
        let max_bytes = bytes.last().copied().unwrap_or(0);
        method_summaries.push(MethodSummary {
            method: method.name().to_string(),
            samples: rows.len(),
            mean_bytes,
            p95_bytes,
            max_bytes,
            mean_kib_s_60hz: mean_bytes * 60.0 / 1024.0,
            p95_kib_s_60hz: p95_bytes as f64 * 60.0 / 1024.0,
            mean_encode_us: enc.iter().sum::<f64>() / n,
            p95_encode_us: pct_f64(&enc, 95, 100),
            max_encode_us: enc.last().copied().unwrap_or(0.0),
            mean_decode_expand_us: dec_exp.iter().sum::<f64>() / n,
            p95_decode_expand_us: pct_f64(&dec_exp, 95, 100),
            mean_decode_ref_us: dec_ref_sum / n,
            total_defs_sent: rows.iter().map(|r| r.methods[idx].1.defs_sent).sum(),
            total_refs_sent: rows.iter().map(|r| r.methods[idx].1.refs_sent).sum(),
            total_def_bytes: rows.iter().map(|r| r.methods[idx].1.def_bytes).sum(),
        });
    }

    let hz30_zstd: Vec<usize> = rows.iter().filter_map(|r| r.hz30_zstd_bytes).collect();
    let hz30_delta: Vec<usize> = rows.iter().filter_map(|r| r.hz30_delta_bytes).collect();
    let hz30_zstd_mean = (!hz30_zstd.is_empty())
        .then(|| hz30_zstd.iter().sum::<usize>() as f64 / hz30_zstd.len() as f64);
    let hz30_delta_mean = (!hz30_delta.is_empty())
        .then(|| hz30_delta.iter().sum::<usize>() as f64 / hz30_delta.len() as f64);

    PhaseSummary {
        phase: label.to_string(),
        samples: rows.len(),
        mean_entities: rows.iter().map(|r| r.entities).sum::<usize>() as f64 / n,
        max_entities: rows.iter().map(|r| r.entities).max().unwrap_or(0),
        mean_primitives: rows.iter().map(|r| r.primitive_count).sum::<usize>() as f64 / n,
        max_primitives: rows.iter().map(|r| r.primitive_count).max().unwrap_or(0),
        mean_hints: rows.iter().map(|r| r.hint_count).sum::<usize>() as f64 / n,
        mean_hinted_polygons: rows.iter().map(|r| r.hinted_polygon_count).sum::<usize>() as f64 / n,
        mean_step_us: step_us.iter().sum::<f64>() / n,
        p95_step_us: pct_f64(&step_us, 95, 100),
        mean_prepare_local_us: prep_local.iter().sum::<f64>() / n,
        p95_prepare_local_us: pct_f64(&prep_local, 95, 100),
        mean_prepare_extra_us: prep_extra.iter().sum::<f64>() / n,
        p95_prepare_extra_us: pct_f64(&prep_extra, 95, 100),
        mean_raw_json_bytes: rows.iter().map(|r| r.raw_json_bytes).sum::<usize>() as f64 / n,
        max_raw_json_bytes: rows.iter().map(|r| r.raw_json_bytes).max().unwrap_or(0),
        max_px_err_compact: rows
            .iter()
            .map(|r| r.max_px_err_compact)
            .fold(0.0f32, f32::max),
        max_px_err_retained: rows
            .iter()
            .map(|r| r.max_px_err_retained)
            .fold(0.0f32, f32::max),
        hz30_zstd_mean_bytes: hz30_zstd_mean,
        hz30_zstd_kib_s: hz30_zstd_mean.map(|b| b * 30.0 / 1024.0),
        hz30_delta_mean_bytes: hz30_delta_mean,
        hz30_delta_kib_s: hz30_delta_mean.map(|b| b * 30.0 / 1024.0),
        methods: method_summaries,
    }
}

pub fn build_workload_summary(
    workload: &str,
    description: &str,
    samples: &[FrameSample],
) -> WorkloadSummary {
    let mut phases = Vec::new();
    let all_refs: Vec<&FrameSample> = samples.iter().collect();
    if !all_refs.is_empty() {
        phases.push(summarize_phase("all", &all_refs));
    }
    let quiet_refs: Vec<&FrameSample> =
        samples.iter().filter(|s| s.phase == Phase::Quiet).collect();
    if !quiet_refs.is_empty() {
        phases.push(summarize_phase("quiet", &quiet_refs));
    }
    let busy_refs: Vec<&FrameSample> = samples.iter().filter(|s| s.phase == Phase::Busy).collect();
    if !busy_refs.is_empty() {
        phases.push(summarize_phase("busy", &busy_refs));
    }
    WorkloadSummary {
        workload: workload.to_string(),
        description: description.to_string(),
        phases,
    }
}

struct StreamSampler {
    harness_60: CodecHarness,
    harness_30: CodecHarness,
    samples: Vec<FrameSample>,
    sample_index: usize,
    verify_every: usize,
    writer: Option<BufWriter<File>>,
}

impl StreamSampler {
    fn new(out_dir: Option<&Path>, workload: &str) -> Self {
        let writer = out_dir.map(|dir| {
            let file =
                File::create(dir.join(format!("{workload}.jsonl"))).expect("create jsonl file");
            BufWriter::new(file)
        });
        Self {
            harness_60: CodecHarness::new(),
            harness_30: CodecHarness::new(),
            samples: Vec::new(),
            sample_index: 0,
            verify_every: 30,
            writer,
        }
    }

    fn reset_caches(&mut self) {
        self.harness_60.reset();
        self.harness_30.reset();
    }

    /// Feed a frame through the stateful caches without recording a sample,
    /// used to warm retained-geometry and delta caches ahead of non-contiguous
    /// late-match timing windows.
    fn warm(&mut self, frames: &[RenderFrame]) {
        for method in Method::ALL {
            if method.uses_retained() || method == Method::RetainedCompactDelta {
                let (encoded, _) = self.harness_60.encode(method, frames);
                let _ = self
                    .harness_60
                    .decode(method, &encoded, false)
                    .expect("warm decode");
            }
        }
        let (z, _) = self.harness_30.encode(Method::RetainedCompactZstd1, frames);
        let _ = self
            .harness_30
            .decode(Method::RetainedCompactZstd1, &z, false)
            .expect("warm 30hz zstd");
        let (d, _) = self.harness_30.encode(Method::RetainedCompactDelta, frames);
        let _ = self
            .harness_30
            .decode(Method::RetainedCompactDelta, &d, false)
            .expect("warm 30hz delta");
    }

    #[allow(clippy::too_many_arguments)]
    fn measure(
        &mut self,
        workload: &str,
        tick: u64,
        phase: Phase,
        entities: usize,
        step_us: f64,
        prepare_local_us: f64,
        prepare_extra_us: f64,
        frames: &[RenderFrame],
    ) {
        let primitive_count: usize = frames
            .iter()
            .flat_map(|f| &f.layers)
            .map(|l| l.primitives.len())
            .sum();
        let polygon_count: usize = frames
            .iter()
            .flat_map(|f| &f.layers)
            .flat_map(|l| &l.primitives)
            .filter(|p| matches!(p, RenderPrimitive::Polygon(_)))
            .count();
        let hint_count: usize = frames.iter().map(|f| f.geometry_hints.len()).sum();
        let hinted_polygon_count: usize = frames
            .iter()
            .flat_map(|f| &f.geometry_hints)
            .map(|h| h.geometry.len())
            .sum();

        let should_verify = self.sample_index.is_multiple_of(self.verify_every);
        let raw_json_bytes = if should_verify || self.sample_index < 5 {
            serde_json::to_vec(frames).map(|v| v.len()).unwrap_or(0)
        } else {
            0
        };

        let mut max_px_err_compact = 0.0f32;
        let mut max_px_err_retained = 0.0f32;
        let mut method_results = Vec::with_capacity(Method::ALL.len());

        for method in Method::ALL {
            let t0 = Instant::now();
            let (encoded, stats): (Vec<u8>, RetainedStats) = self.harness_60.encode(method, frames);
            let encode_us = us(t0.elapsed());

            let t1 = Instant::now();
            let decoded_expand = self
                .harness_60
                .decode(method, &encoded, true)
                .unwrap_or_else(|e| panic!("{} decode(expand) tick {tick}: {e}", method.name()));
            let decode_expand_us = us(t1.elapsed());

            let decode_ref_us = if method.uses_retained() && method != Method::RetainedCompactDelta
            {
                let t2 = Instant::now();
                let _decoded_ref = self
                    .harness_60
                    .decode(method, &encoded, false)
                    .unwrap_or_else(|e| panic!("{} decode(ref) tick {tick}: {e}", method.name()));
                us(t2.elapsed())
            } else {
                decode_expand_us
            };

            if should_verify {
                let px_err = verify_roundtrip(frames, &decoded_expand, VIEWPORT_H)
                    .unwrap_or_else(|e| panic!("{} verify tick {tick}: {e}", method.name()));
                if method == Method::Compact {
                    max_px_err_compact = max_px_err_compact.max(px_err);
                } else if method == Method::RetainedCompactZstd1
                    || method == Method::RetainedCompactDelta
                {
                    max_px_err_retained = max_px_err_retained.max(px_err);
                }
            }

            method_results.push((
                method.name().to_string(),
                MethodSample {
                    bytes: encoded.len(),
                    encode_us,
                    decode_expand_us,
                    decode_ref_us,
                    defs_sent: stats.defs_sent,
                    refs_sent: stats.refs_sent,
                    def_bytes: stats.def_bytes,
                },
            ));
        }

        // Real 30 Hz stream: feed every second consecutive sample through its own
        // retained/delta caches so skipped-frame motion and terrain edits are exact.
        let (hz30_zstd_bytes, hz30_delta_bytes) = if self.sample_index.is_multiple_of(2) {
            let (z, _) = self.harness_30.encode(Method::RetainedCompactZstd1, frames);
            let _ = self
                .harness_30
                .decode(Method::RetainedCompactZstd1, &z, false)
                .expect("30hz zstd decode");
            let (d, _) = self.harness_30.encode(Method::RetainedCompactDelta, frames);
            let _ = self
                .harness_30
                .decode(Method::RetainedCompactDelta, &d, false)
                .expect("30hz delta decode");
            (Some(z.len()), Some(d.len()))
        } else {
            (None, None)
        };

        let sample = FrameSample {
            workload: workload.to_string(),
            tick,
            phase,
            entities,
            frame_count: frames.len(),
            primitive_count,
            polygon_count,
            hint_count,
            hinted_polygon_count,
            step_us,
            prepare_local_us,
            prepare_extra_us,
            raw_json_bytes,
            max_px_err_compact,
            max_px_err_retained,
            methods: method_results,
            hz30_zstd_bytes,
            hz30_delta_bytes,
        };
        if let Some(w) = &mut self.writer {
            serde_json::to_writer(&mut *w, &sample).expect("write jsonl");
            writeln!(w).expect("newline");
        }
        self.samples.push(sample);
        self.sample_index += 1;
    }

    fn finish(mut self) -> Vec<FrameSample> {
        if let Some(w) = &mut self.writer {
            w.flush().expect("flush jsonl");
        }
        self.samples
    }
}

// ---------- Pizza ----------

pub fn run_pizza_ordinary(limit: usize, ticks: u64, out_dir: Option<&Path>) -> WorkloadSummary {
    let name = format!("pizza-{limit}-ordinary");
    let bounds = PizzaBounds::from_aspect_ratio(VIEWPORT_W / VIEWPORT_H);
    let mut state = PizzaScenario::init(
        PizzaConfig {
            live_ball_limit: limit,
            desired_ball_count: 24,
            ball_spawn_rate: 0.10,
            bounds,
            automatic_events: true,
            ..Default::default()
        },
        7,
    );
    let mut sampler = StreamSampler::new(out_dir, &name);
    for tick in 1..=ticks {
        let t_step = Instant::now();
        PizzaScenario::step(&mut state, &[], STEP);
        let step_us = us(t_step.elapsed());

        let t_prep = Instant::now();
        let frame = PizzaScenario::render_frame(&state);
        let prep_us = us(t_prep.elapsed());

        let balls = state.balls.len();
        let phase = if tick <= 180 || balls <= 80 {
            Phase::Quiet
        } else if balls >= (limit * 4 / 5).min(limit) {
            Phase::Busy
        } else {
            Phase::Other
        };
        // All Pizza stations share one world frame, so extra-seat render_frame cost is 0.
        sampler.measure(&name, tick, phase, balls, step_us, prep_us, 0.0, &[frame]);
    }
    let samples = sampler.finish();
    build_workload_summary(
        &name,
        &format!(
            "Ordinary Pizza (limit={limit}, seed=7, desired=24, auto-events=on, 1024x768 4:3, {ticks} ticks)"
        ),
        &samples,
    )
}

pub fn run_pizza_peak(limit: usize, ticks: u64, out_dir: Option<&Path>) -> WorkloadSummary {
    let name = format!("pizza-{limit}-peak");
    let bounds = PizzaBounds::from_aspect_ratio(VIEWPORT_W / VIEWPORT_H);
    let mut state =
        capacity_lab::mixed_size_fixture(limit, limit, bounds, 7).expect("pizza mixed fixture");
    let mut sampler = StreamSampler::new(out_dir, &name);
    for tick in 1..=ticks {
        let t_step = Instant::now();
        PizzaScenario::step(&mut state, &[], STEP);
        let step_us = us(t_step.elapsed());

        let t_prep = Instant::now();
        let frame = PizzaScenario::render_frame(&state);
        let prep_us = us(t_prep.elapsed());

        sampler.measure(
            &name,
            tick,
            Phase::Busy,
            state.balls.len(),
            step_us,
            prep_us,
            0.0,
            &[frame],
        );
    }
    let samples = sampler.finish();
    build_workload_summary(
        &name,
        &format!("Pizza mixed_size_fixture({limit}, {limit}, seed=7, 1024x768 4:3, {ticks} ticks)"),
        &samples,
    )
}

// ---------- Scorched Earth ----------

pub fn run_scorched_barrage(out_dir: Option<&Path>) -> WorkloadSummary {
    let name = "scorched-barrage";
    let config = ScorchedConfig {
        demo: true,
        cpu_footing: [true; 2],
        cpu_policy: [CpuPolicy::Reactive; 2],
        course_goal_driving: true,
        bombardment_seconds: 30,
        max_grains: 192,
        shape: GrainShape::Hexagon,
        ..Default::default()
    };
    let mut state = ScorchedScenario::init(config, 42);
    let total_ticks = 35 * 60u64; // 30s barrage + 5s quiet tail
    let mut sampler = StreamSampler::new(out_dir, name);
    for tick in 1..=total_ticks {
        let t_step = Instant::now();
        ScorchedScenario::step(&mut state, &[], STEP);
        let step_us = us(t_step.elapsed());

        let t_prep = Instant::now();
        let mut frame = ScorchedScenario::render_frame(&state);
        frame.camera.height = frame.camera.height.max(100.0 * VIEWPORT_H / VIEWPORT_W);
        let prep_us = us(t_prep.elapsed());

        let loose = state.loose_cells();
        let phase = if tick <= 30 || tick > 31 * 60 {
            Phase::Quiet
        } else if (180..=30 * 60).contains(&tick) {
            Phase::Busy
        } else {
            Phase::Other
        };
        // Scorched Earth stations share the same world frame, so extra-seat render_frame cost is 0.
        sampler.measure(name, tick, phase, loose, step_us, prep_us, 0.0, &[frame]);
    }
    let samples = sampler.finish();
    build_workload_summary(
        name,
        "Scorched Earth barrage (seed=42, Reactive bots, 30s bombardment + 5s tail, 192 hex grains, 1024x768)",
        &samples,
    )
}

// ---------- Spacewars Match (exact PlayerCamera + HUD + RenderPointPool) ----------

const FOCUS_HALF_LIFE: f32 = 0.14;
const ZOOM_HALF_LIFE: f32 = 0.16;
const ROTATION_HALF_LIFE: f32 = 0.22;

fn wrap_angle(angle: f32) -> f32 {
    if !angle.is_finite() || angle == 0.0 {
        return 0.0;
    }
    let mut wrapped =
        (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    if wrapped <= -std::f32::consts::PI {
        wrapped += std::f32::consts::TAU;
    }
    if wrapped == 0.0 { 0.0 } else { wrapped }
}

#[derive(Debug, Clone, Copy)]
struct PlayerCamera {
    anchor: RenderPoint,
    offset: RenderPoint,
    height: f32,
    rotation: f32,
    focus: CameraFocus,
    framed_opponent: bool,
}

impl PlayerCamera {
    fn new(target: CameraTarget) -> Self {
        Self {
            anchor: target.anchor,
            offset: RenderPoint::new(
                target.camera.center.x - target.anchor.x,
                target.camera.center.y - target.anchor.y,
            ),
            height: target.camera.height,
            rotation: wrap_angle(target.camera.rotation),
            focus: target.focus,
            framed_opponent: target.framed_opponent,
        }
    }

    fn advance(&mut self, target: CameraTarget, dt: Duration) {
        let movement = RenderPoint::new(
            target.anchor.x - self.anchor.x,
            target.anchor.y - self.anchor.y,
        );
        let teleport_distance = (self.height.max(target.camera.height) * 1.5).max(100.0);
        if libm::hypotf(movement.x, movement.y) > teleport_distance {
            *self = Self::new(target);
            return;
        }
        if self.focus != target.focus {
            self.offset.x -= movement.x;
            self.offset.y -= movement.y;
        }
        let blend = 1.0 - libm::expf(-std::f32::consts::LN_2 * dt.as_secs_f32() / FOCUS_HALF_LIFE);
        self.offset.x += (target.camera.center.x - target.anchor.x - self.offset.x) * blend;
        self.offset.y += (target.camera.center.y - target.anchor.y - self.offset.y) * blend;
        if (self.height - target.camera.height).abs() < 0.001 {
            self.height = target.camera.height;
        } else {
            let blend =
                1.0 - libm::expf(-std::f32::consts::LN_2 * dt.as_secs_f32() / ZOOM_HALF_LIFE);
            let h_ln = libm::logf(self.height);
            self.height = libm::expf(h_ln + (libm::logf(target.camera.height) - h_ln) * blend);
        }
        let target_rotation = wrap_angle(target.camera.rotation);
        let delta = wrap_angle(target_rotation - self.rotation);
        if delta.abs() < 0.0005 {
            self.rotation = target_rotation;
        } else {
            let blend =
                1.0 - libm::expf(-std::f32::consts::LN_2 * dt.as_secs_f32() / ROTATION_HALF_LIFE);
            self.rotation = wrap_angle(self.rotation + delta * blend);
        }
        self.anchor = target.anchor;
        self.focus = target.focus;
        self.framed_opponent = target.framed_opponent;
    }

    fn displayed(&self, aspect: f32) -> Camera2 {
        let aspect = aspect.max(0.001);
        let (offset_x, offset_y) = if self.rotation == 0.0 {
            (self.offset.x, self.offset.y)
        } else {
            let (sin, cos) = libm::sincosf(self.rotation);
            (
                self.offset.x * cos + self.offset.y * sin,
                -self.offset.x * sin + self.offset.y * cos,
            )
        };
        let height = self
            .height
            .max(offset_x.abs() / (aspect * 0.4))
            .max(offset_y.abs() / 0.4);
        Camera2::with_rotation(
            RenderPoint::new(self.anchor.x + self.offset.x, self.anchor.y + self.offset.y),
            height,
            self.rotation,
        )
    }
}

/// Compact HUD overlay matching `engine-client`'s `surface_sortie/hud.rs`
/// primitive shape for either a 1-seat guest station or a 2-seat spectator.
fn build_spacewars_hud(state: &SurfaceSortieState, seats: &[usize]) -> RenderFrame {
    const LIGHT: RenderColor = RenderColor::rgb(0.86, 0.93, 0.97);
    const CYAN: RenderColor = RenderColor::rgb(0.25, 0.93, 0.8);
    const SHADOW: RenderColor = RenderColor::rgb(0.02, 0.025, 0.045);

    let mut frame = RenderFrame::new(Camera2::new(
        RenderPoint::new(VIEWPORT_W * 0.5, -VIEWPORT_H * 0.5),
        VIEWPORT_H,
    ));
    let push_rect = |f: &mut RenderFrame, x: f32, y: f32, w: f32, h: f32, color: RenderColor| {
        f.push_primitive(
            15,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
                    .map(|(px, py)| RenderPoint::new(px, -py))
                    .to_vec(),
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
    };
    let push_label =
        |f: &mut RenderFrame, x: f32, y: f32, text: &str, color: RenderColor, size: f32| {
            if text.is_empty() {
                return;
            }
            for (off, c) in [(1.0, SHADOW), (0.0, color)] {
                f.push_primitive(
                    20,
                    RenderPrimitive::Text(RenderText {
                        position: RenderPoint::new(x + off, -y - off),
                        text: text.to_string(),
                        color: c,
                        size,
                        anchor: TextAnchor::TopLeft,
                    }),
                );
            }
        };
    if let Some(title) = state.hud_title() {
        push_label(&mut frame, VIEWPORT_W * 0.5, 17.0, &title, LIGHT, 14.0);
    }
    let pane_w = VIEWPORT_W / seats.len() as f32;
    for (slot, &seat) in seats.iter().enumerate() {
        let hud = state.player_hud(seat);
        let vx = slot as f32 * pane_w + 18.0;
        let vy = VIEWPORT_H - 110.0;
        let vw = 210.0f32.min(pane_w - 36.0);
        push_label(
            &mut frame,
            vx,
            vy,
            &format!("P{} · {}", hud.player + 1, hud.mode),
            hud.color,
            14.0,
        );
        push_label(
            &mut frame,
            vx,
            vy + 25.0,
            &format!(
                "{} {:.0}%",
                hud.health.label,
                hud.health.fraction.clamp(0.0, 1.0) * 100.0
            ),
            LIGHT,
            12.0,
        );
        push_rect(&mut frame, vx - 1.0, vy + 41.0, vw + 2.0, 6.0, SHADOW);
        push_rect(
            &mut frame,
            vx,
            vy + 42.0,
            vw,
            4.0,
            RenderColor::rgb(0.18, 0.22, 0.27),
        );
        if hud.health.fraction > 0.0 {
            push_rect(
                &mut frame,
                vx,
                vy + 42.0,
                vw * hud.health.fraction.clamp(0.0, 1.0),
                4.0,
                hud.color,
            );
        }
        if let Some(res) = &hud.resource {
            push_label(
                &mut frame,
                vx,
                vy + 52.0,
                &format!("{} {:.0}%", res.label, res.fraction.clamp(0.0, 1.0) * 100.0),
                LIGHT,
                12.0,
            );
            push_rect(&mut frame, vx, vy + 69.0, vw, 4.0, CYAN);
        }
        push_label(&mut frame, vx, vy + 80.0, &hud.note, LIGHT, 12.0);
    }
    frame
}

fn build_spacewars_1p(
    state: &SurfaceSortieState,
    camera: &PlayerCamera,
    seat: usize,
    pool: &mut RenderPointPool,
) -> Vec<RenderFrame> {
    let aspect = VIEWPORT_W / VIEWPORT_H;
    let pane = RenderPoint::new(VIEWPORT_W * MIN_RASTER_SCALE, VIEWPORT_H * MIN_RASTER_SCALE);
    let cam = camera.displayed(aspect);
    let main = SurfaceSortieScenario::player_frame_with_storage(state, seat, cam, Some(pane), pool);
    let mini = SurfaceSortieScenario::minimap_frame_with_camera(state, seat, aspect, main.camera);
    let hud = build_spacewars_hud(state, &[seat]);
    vec![main, mini, hud]
}

fn build_spacewars_2p(
    state: &SurfaceSortieState,
    cameras: &[PlayerCamera; 2],
    pool: &mut RenderPointPool,
) -> Vec<RenderFrame> {
    let aspect = (VIEWPORT_W / VIEWPORT_H) / 2.0;
    let pane = RenderPoint::new(
        VIEWPORT_W * 0.5 * MIN_RASTER_SCALE,
        VIEWPORT_H * MIN_RASTER_SCALE,
    );
    let mut frames = Vec::with_capacity(5);
    for (seat, cam_state) in cameras.iter().enumerate() {
        let cam = cam_state.displayed(aspect);
        frames.push(SurfaceSortieScenario::player_frame_with_storage(
            state,
            seat,
            cam,
            Some(pane),
            pool,
        ));
    }
    for seat in 0..2 {
        frames.push(SurfaceSortieScenario::minimap_frame_with_camera(
            state,
            seat,
            aspect,
            frames[seat].camera,
        ));
    }
    frames.push(build_spacewars_hud(state, &[0, 1]));
    frames
}

pub struct SpacewarsFixture {
    pub label: &'static str,
    pub seed: u64,
    pub ticks: u64,
    pub busy_windows: &'static [(u64, u64)],
}

pub const SPACEWARS_SEED1: SpacewarsFixture = SpacewarsFixture {
    label: "spacewars-seed1",
    seed: 3_057_324_812_542_282_494,
    ticks: 13_000,
    busy_windows: &[(3_600, 3_720), (9_061, 9_180), (12_852, 12_971)],
};

pub const SPACEWARS_SEED2: SpacewarsFixture = SpacewarsFixture {
    label: "spacewars-seed2",
    seed: 1_978_168_328_740_471_875,
    ticks: 10_800,
    busy_windows: &[(9_150, 9_270), (10_617, 10_736)],
};

pub fn run_spacewars_fixture(
    fixture: &SpacewarsFixture,
    every_frame: bool,
    out_dir: Option<&Path>,
) -> Vec<WorkloadSummary> {
    let mut state = SurfaceSortieScenario::init_material_match(fixture.seed);
    state.set_match_time_limit(Some(Duration::from_secs(900)));
    state.set_asteroid_pressure(MaterialAsteroidSettings {
        interval_seconds: 1,
        severity: MaterialAsteroidSeverity::Heavy,
    });
    state.enable_dirt_mode(DirtMode::Round);

    let mut bots = [MissionPolicy::Legacy, MissionPolicy::Planner].map(|policy| {
        let seat = usize::from(policy == MissionPolicy::Planner);
        MissionBot::new(
            policy,
            BrainReset {
                actor: PlayerId::from_index(seat).unwrap(),
                episode_seed: fixture.seed,
            },
            CombatBreakSettings {
                interval_seconds: 15,
                duration_seconds: 4,
            },
        )
    });
    let mut evaluation = MissionEvaluator::new(2);
    let mut surveys = LiveObjectivePlanner::new(2, SPACEWARS_WORK);
    let mut cameras = [
        PlayerCamera::new(SurfaceSortieScenario::camera_target(&state, 0, false)),
        PlayerCamera::new(SurfaceSortieScenario::camera_target(&state, 1, false)),
    ];
    let mut pool_local = RenderPointPool::new(4 * 1024 * 1024);
    let mut pool_1p = RenderPointPool::new(4 * 1024 * 1024);
    let mut pool_2p = RenderPointPool::new(4 * 1024 * 1024);

    let name_1p = format!("{}-1p", fixture.label);
    let name_2p = format!("{}-2p", fixture.label);
    let mut sampler_1p = StreamSampler::new(out_dir, &name_1p);
    let mut sampler_2p = StreamSampler::new(out_dir, &name_2p);
    let mut saw_hints = false;
    let mut last_sampled_tick = 0u64;

    let early_window = (60u64, 300u64);

    for tick in 1..=fixture.ticks {
        if state.match_outcome().is_some() {
            break;
        }
        let t_step = Instant::now();
        let mut actions = Vec::new();
        for (seat, bot) in bots.iter_mut().enumerate() {
            let mut observation = state.mission_observation_with_cadence(
                seat,
                bot.sensor_request(),
                Default::default(),
            );
            actions.extend(
                bot.intent_with_evaluation(&observation, &evaluation)
                    .encode(PlayerId::from_index(seat).unwrap()),
            );
            let request = evaluation.alternative_request(&observation, bot.telemetry());
            surveys.observe_destination_cover(&state, seat, &mut observation, request);
            evaluation.observe(&observation, bot.telemetry());
        }
        let allocation = surveys.advance_with_state(&state).unwrap();
        evaluation.advance(
            state.tick(),
            Work {
                graph: SPACEWARS_WORK.graph - allocation.charged.graph,
                physics_queries: SPACEWARS_WORK.physics_queries
                    - allocation.charged.physics_queries,
            },
        );
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        for (seat, cam) in cameras.iter_mut().enumerate() {
            let target = SurfaceSortieScenario::camera_target(&state, seat, cam.framed_opponent);
            cam.advance(target, STEP);
        }
        let step_us = us(t_step.elapsed());

        let in_early = (early_window.0..=early_window.1).contains(&tick);
        let in_busy = fixture
            .busy_windows
            .iter()
            .any(|&(a, b)| (a..=b).contains(&tick));
        let in_warm = !every_frame
            && (((early_window.0.saturating_sub(10))..early_window.0).contains(&tick)
                || fixture
                    .busy_windows
                    .iter()
                    .any(|&(a, _)| (a.saturating_sub(10)..a).contains(&tick)));
        let should_sample = every_frame || in_early || in_busy;
        if !should_sample && !in_warm {
            continue;
        }
        if last_sampled_tick != 0 && tick > last_sampled_tick + 1 {
            sampler_1p.reset_caches();
            sampler_2p.reset_caches();
        }
        last_sampled_tick = tick;

        if in_warm {
            let guest_1p = build_spacewars_1p(&state, &cameras[1], 1, &mut pool_1p);
            let guest_2p = build_spacewars_2p(&state, &cameras, &mut pool_2p);
            sampler_1p.warm(&guest_1p);
            sampler_2p.warm(&guest_2p);
            pool_1p.recycle(guest_1p);
            pool_2p.recycle(guest_2p);
            continue;
        }

        let phase = if in_early {
            Phase::Quiet
        } else if in_busy {
            Phase::Busy
        } else {
            Phase::Other
        };
        let entities = state.terrain_diagnostics().occupied_cells as usize;

        // Host's own 1-seat picture (P1 at 1024x768).
        let t_local = Instant::now();
        let local_frames = build_spacewars_1p(&state, &cameras[0], 0, &mut pool_local);
        let prepare_local_us = us(t_local.elapsed());
        if !local_frames[0].geometry_hints.is_empty() {
            saw_hints = true;
        }

        // Extra remote 1-seat guest picture (P2 at 1024x768).
        let t_extra_1p = Instant::now();
        let guest_1p = build_spacewars_1p(&state, &cameras[1], 1, &mut pool_1p);
        let prepare_extra_1p_us = us(t_extra_1p.elapsed());
        if !guest_1p[0].geometry_hints.is_empty() {
            saw_hints = true;
        }

        // Extra remote 2-seat spectator picture (P1 + P2 split at 1024x768).
        let t_extra_2p = Instant::now();
        let guest_2p = build_spacewars_2p(&state, &cameras, &mut pool_2p);
        let prepare_extra_2p_us = us(t_extra_2p.elapsed());

        sampler_1p.measure(
            &name_1p,
            tick,
            phase,
            entities,
            step_us,
            prepare_local_us,
            prepare_extra_1p_us,
            &guest_1p,
        );
        sampler_2p.measure(
            &name_2p,
            tick,
            phase,
            entities,
            step_us,
            prepare_local_us,
            prepare_extra_2p_us,
            &guest_2p,
        );
        pool_local.recycle(local_frames);
        pool_1p.recycle(guest_1p);
        pool_2p.recycle(guest_2p);
    }

    assert!(
        saw_hints,
        "Spacewars probe saw zero geometry_hints; build with --features render-hints"
    );

    let s1 = sampler_1p.finish();
    let s2 = sampler_2p.finish();
    vec![
        build_workload_summary(
            &name_1p,
            &format!(
                "Spacewars match seed={} (1-seat guest P2 1024x768 + minimap + HUD, heavy/1s/Round, Legacy vs Planner)",
                fixture.seed
            ),
            &s1,
        ),
        build_workload_summary(
            &name_2p,
            &format!(
                "Spacewars match seed={} (2-seat spectator 1024x768 split + 2 minimaps + HUD, heavy/1s/Round, Legacy vs Planner)",
                fixture.seed
            ),
            &s2,
        ),
    ]
}
