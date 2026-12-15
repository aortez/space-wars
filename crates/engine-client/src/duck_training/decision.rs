//! Inputs, sensory attribution, and action-head terms for one decision in a replay.
use engine_common::brain_controls::BodyProfile;
use engine_core::Vec2;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{
        BAND_EDGES_BODY_LENGTHS, CREATURE_OBJECT_WIDTH, CreatureObservation, DISTANCE_SCALE,
        ObjectKind,
    },
};
use scenario_clock::duck_training::{DuckControls, DuckEpisode};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use spacewars_ai::c3::{C3Genome, C3State, DECISION_TICKS};
use std::{f32::consts::TAU, sync::OnceLock};

/// Canonical labels for the 7 causal sensory attribution bars in the Brain Inspector.
pub(super) const SENSORY_LABELS: [&str; 7] = [
    "Rays", "Body", "Cells", "Goal", "Objects", "Prev", "Nearest",
];

const RAY_COUNT: usize = 128;
const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;

pub(super) struct Decision {
    pub tick: u64,
    pub outputs: [f32; 4],
    pub prev_state: C3State,
    pub applied: DuckControls,
    pub jump_rising: bool,
    pub grounded: bool,
    pub ledge_attached: bool,
    pub waypoints: u32,
    pub velocity: Vec2,
    contributions: [[f32; 64]; 4],
    biases: [f32; 4],
    /// Signed single-tick causal shift `raw[action] - ablated[action]` per pathway
    /// in [`SENSORY_LABELS`] order (`[Rays, Body, Cells, Goal, Objects, Prev, Nearest]`).
    pub attribution: Option<[[f32; 4]; 7]>,
    /// Each cell has four equal-area samples. Two counts in 0..=4 fit in one byte.
    cells: Box<[u8]>,
    /// Quantized ray hit distance fraction (`0` = no hit, `1..=255` = distance / range).
    ray_hits: [u8; RAY_COUNT],
    /// Up to two detected portal landmarks: `(kind: 1=entrance / 2=exit, local_pos)`.
    portals: [(u8, Vec2); 2],
    goal: Vec2,
}

impl Decision {
    pub fn read(
        episode: &DuckEpisode,
        sensor: &PolarSensor,
        genome: &C3Genome,
        state: &mut C3State,
        tick: u64,
        prev_jump: bool,
        compute_attribution: bool,
    ) -> Result<Self, String> {
        if tick != episode.progress().tick
            || !tick.is_multiple_of(u64::from(DECISION_TICKS))
            || !episode.controls_active()
        {
            return Err(format!("No creature decision at tick {tick}"));
        }
        let observation = episode.observation(sensor)?;
        let prev_state = *state;
        let trace = genome
            .inspect(&observation, state)
            .map_err(|e| e.to_string())?;
        let applied = DuckControls::decode(&trace.outputs, &BodyProfile::duck()).controls;
        let attribution = compute_attribution
            .then(|| {
                compute_single_tick_attribution(genome, &observation, &prev_state, trace.outputs)
            })
            .transpose()?;
        let cells = observation
            .geometry
            .cells
            .iter()
            .map(|[sampled, overlap]| {
                let sampled = (sampled * 4.).round() as u8;
                let overlap = (overlap * 4.).round() as u8;
                sampled * 5 + overlap
            })
            .collect();
        let mut ray_hits = [0_u8; RAY_COUNT];
        for (dst, ray) in ray_hits.iter_mut().zip(&observation.geometry.rays) {
            if ray[0] > 0.5 {
                let q = (ray[1].clamp(0.0, 1.0) * 254.0).round() as u8;
                *dst = q.saturating_add(1);
            }
        }
        let mut portals = [(0_u8, Vec2::ZERO); 2];
        let mut portal_count = 0_usize;
        for row in &observation.objects {
            if row[0] < 0.5 || portal_count >= portals.len() {
                continue;
            }
            let kind = if row[ObjectKind::ClockExit as usize] > 0.5 {
                2
            } else if row[ObjectKind::ClockEntrance as usize] > 0.5 {
                1
            } else {
                0
            };
            if kind != 0 {
                portals[portal_count] = (
                    kind,
                    Vec2::new(row[OBJECT_MOTION_START], row[OBJECT_MOTION_START + 1]),
                );
                portal_count += 1;
            }
        }
        // The goal is relative to the center of mass. The polar sensor is at the body origin.
        let motion = observation.self_goal;
        let goal = Vec2::new(motion[0] + motion[8], motion[1] + motion[9]);
        let velocity = Vec2::new(motion[4], motion[5]);
        let grounded = motion[18] > 0.5;
        let ledge_attached = episode.ledge_attached();
        let waypoints = episode.progress().crossings;
        Ok(Self {
            tick,
            outputs: trace.outputs,
            prev_state,
            applied,
            jump_rising: applied.jump && !prev_jump,
            grounded,
            ledge_attached,
            waypoints,
            velocity,
            contributions: trace.contributions,
            biases: trace.biases,
            attribution,
            cells,
            ray_hits,
            portals,
            goal,
        })
    }

    pub fn contributions(&self, action: usize) -> &[f32; 64] {
        &self.contributions[action]
    }

    pub fn bias(&self, action: usize) -> f32 {
        self.biases[action]
    }

    pub fn attribution_for_action(&self, action: usize) -> Option<[f32; 7]> {
        self.attribution
            .map(|table| std::array::from_fn(|p| table[p][action]))
    }

    pub fn state_badge(&self) -> String {
        let posture = if self.ledge_attached {
            "Ledge"
        } else if self.grounded {
            "Ground"
        } else {
            "Air"
        };
        if self.waypoints > 0 {
            format!("{posture} · Leg {}", self.waypoints)
        } else {
            posture.into()
        }
    }

    pub fn polar_image(&self) -> Image {
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(SIDE as u32, SIDE as u32);
        let pixels = buffer.make_mut_slice();
        for (pixel, sample) in pixels.iter_mut().zip(map_pixels()) {
            *pixel = match sample {
                Some((index, grid)) => cell_color(self.cells[usize::from(*index)], *grid),
                None => Rgb8Pixel::new(9, 19, 30),
            };
        }
        let center = Vec2::splat(CENTER);

        // Overlay the 128 depth ray hits as luminous cyan dots.
        let ray_color = Rgb8Pixel::new(138, 236, 252);
        for (i, &code) in self.ray_hits.iter().enumerate() {
            if code == 0 {
                continue;
            }
            let frac = f32::from(code - 1) / 254.0;
            let bearing = (i as f32 + 0.5) * TAU / RAY_COUNT as f32;
            let px = (CENTER + bearing.cos() * frac * RADIUS).round() as i32;
            let py = (CENTER - bearing.sin() * frac * RADIUS).round() as i32;
            plot_dot(pixels, px, py, 0, ray_color);
        }

        // Overlay detected portal landmarks (entrance = green diamond, exit = bright gold cross).
        for &(kind, local) in &self.portals {
            if kind == 0 {
                continue;
            }
            let dir = Vec2::new(local.x, -local.y);
            let len = dir.length();
            let clamped = if len > 1.0 { dir / len } else { dir };
            let px = (CENTER + clamped.x * RADIUS).round() as i32;
            let py = (CENTER + clamped.y * RADIUS).round() as i32;
            if kind == 1 {
                plot_diamond(pixels, px, py, Rgb8Pixel::new(92, 232, 152));
            } else {
                plot_cross(pixels, px, py, Rgb8Pixel::new(255, 238, 128));
            }
        }

        // Overlay local velocity vector (soft coral).
        let vel_dir = Vec2::new(self.velocity.x, -self.velocity.y);
        if vel_dir.length() > 0.02 {
            let tip = center + vel_dir * (RADIUS * 0.45);
            let clamped = center + (tip - center).clamp_length(RADIUS * 0.85);
            line_colored(pixels, center, clamped, Rgb8Pixel::new(242, 132, 168));
        }

        // Goal direction arrow (exact gold RGB preserved for tests).
        let direction = Vec2::new(self.goal.x, -self.goal.y);
        if direction.length() > 0. {
            let unit = direction.normalized();
            let length = direction.length().min(1.) * RADIUS;
            let tip = center + unit * length;
            let head = 12.0_f32.min(length * 0.5);
            let wing = Vec2::new(-unit.y, unit.x) * (head * 0.55);
            let base = tip - unit * head;
            let gold = Rgb8Pixel::new(255, 193, 89);
            line_colored(pixels, center, tip, gold);
            line_colored(pixels, tip, base + wing, gold);
            line_colored(pixels, tip, base - wing, gold);
        }

        // Actor center dot.
        let actor = Rgb8Pixel::new(238, 249, 250);
        plot_dot(pixels, CENTER as i32, CENTER as i32, 2, actor);
        Image::from_rgb8(buffer)
    }
}

/// Computes signed single-tick causal attribution `raw - ablated` across the 7
/// sensory pathways (neutralizing only dynamic body features so static body specs stay intact).
pub(super) fn compute_single_tick_attribution(
    genome: &C3Genome,
    observation: &CreatureObservation,
    prev_state: &C3State,
    raw: [f32; 4],
) -> Result<[[f32; 4]; 7], String> {
    let mut out = [[0.0_f32; 4]; 7];
    let mut scratch = CreatureObservation::default();
    for (idx, dst) in out.iter_mut().enumerate() {
        scratch.clone_from(observation);
        match idx {
            // Rays
            0 => scratch.geometry.rays.fill([0.0; 4]),
            // Body (dynamic motion, grounded, grip, remaining_time; preserve static body/gravity constants)
            1 => {
                scratch.self_goal[2..11].fill(0.0);
                scratch.self_goal[13..17].fill(0.0);
                scratch.self_goal[18] = 0.0;
                scratch.self_goal[19] = 1.0;
            }
            // Cells
            2 => scratch.geometry.cells.fill([0.0; 2]),
            // Goal
            3 => scratch.self_goal[..2].fill(0.0),
            // Objects
            4 => scratch.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
            // Prev controls
            5 => scratch.self_goal[27..31].fill(0.0),
            // Nearest surface
            _ => scratch.geometry.nearest = [0.0; 6],
        }
        let ablated = genome
            .infer_with_state(&scratch, prev_state)
            .map_err(|e| e.to_string())?;
        for a in 0..4 {
            dst[a] = raw[a] - ablated[a];
        }
    }
    Ok(out)
}

const SECTORS: usize = 64;
const SIDE: usize = 193;
const CENTER: f32 = (SIDE / 2) as f32;
const RADIUS: f32 = CENTER - 3.;

/// Map the fixed display raster to the observation's unequal radial bands once.
/// Sector zero starts at +x and bearings increase toward local +y (screen up).
fn map_pixels() -> &'static [Option<(u16, bool)>] {
    static PIXELS: OnceLock<Vec<Option<(u16, bool)>>> = OnceLock::new();
    PIXELS.get_or_init(|| {
        (0..SIDE * SIDE)
            .map(|i| {
                let local = Vec2::new((i % SIDE) as f32 - CENTER, CENTER - (i / SIDE) as f32);
                let range = local.length() / RADIUS * DISTANCE_SCALE;
                if range > DISTANCE_SCALE {
                    return None;
                }
                let band = BAND_EDGES_BODY_LENGTHS[1..].partition_point(|outer| *outer < range);
                let turn = local.y.atan2(local.x).rem_euclid(TAU) / TAU;
                let sector = (turn * SECTORS as f32) as usize % SECTORS;
                let outer = BAND_EDGES_BODY_LENGTHS[band + 1];
                let ring = ((band + 1).is_multiple_of(4) || outer == DISTANCE_SCALE)
                    && (outer - range) * RADIUS / DISTANCE_SCALE < 0.8;
                Some((
                    (band * SECTORS + sector) as u16,
                    ring || local.x == 0. || local.y == 0.,
                ))
            })
            .collect()
    })
}

fn cell_color(code: u8, grid: bool) -> Rgb8Pixel {
    let sampled = code / 5;
    let overlap = code % 5;
    let line = if grid { 22 } else { 0 };
    Rgb8Pixel::new(
        11 + sampled * 9 + line,
        28 + sampled * 32 + overlap * 13 + line,
        40 + sampled * 26 + overlap * 18 + line,
    )
}

fn set_pixel(pixels: &mut [Rgb8Pixel], x: i32, y: i32, color: Rgb8Pixel) {
    if (0..SIDE as i32).contains(&x) && (0..SIDE as i32).contains(&y) {
        pixels[y as usize * SIDE + x as usize] = color;
    }
}

fn plot_dot(pixels: &mut [Rgb8Pixel], cx: i32, cy: i32, radius: i32, color: Rgb8Pixel) {
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius * radius {
                set_pixel(pixels, cx + dx, cy + dy, color);
            }
        }
    }
}

fn plot_diamond(pixels: &mut [Rgb8Pixel], cx: i32, cy: i32, color: Rgb8Pixel) {
    for dy in -2..=2_i32 {
        for dx in -2..=2_i32 {
            if dx.abs() + dy.abs() <= 2 {
                set_pixel(pixels, cx + dx, cy + dy, color);
            }
        }
    }
}

fn plot_cross(pixels: &mut [Rgb8Pixel], cx: i32, cy: i32, color: Rgb8Pixel) {
    for d in -3..=3_i32 {
        set_pixel(pixels, cx + d, cy, color);
        set_pixel(pixels, cx, cy + d, color);
    }
}

fn line_colored(pixels: &mut [Rgb8Pixel], from: Vec2, to: Vec2, color: Rgb8Pixel) {
    let delta = to - from;
    let steps = delta.x.abs().max(delta.y.abs()).ceil().max(1.) as usize;
    for i in 0..=steps {
        let point = from + delta * (i as f32 / steps as f32);
        let x = point.x.round() as i32;
        let y = point.y.round() as i32;
        set_pixel(pixels, x, y, color);
        set_pixel(pixels, x + 1, y, color);
        set_pixel(pixels, x, y + 1, color);
    }
}

trait ClampLength {
    fn clamp_length(self, max_len: f32) -> Self;
}
impl ClampLength for Vec2 {
    fn clamp_length(self, max_len: f32) -> Self {
        let len = self.length();
        if len > max_len && len > 0.0 {
            self * (max_len / len)
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_pixels_preserve_sensor_radius_and_bearing() {
        let index = |dx: i32, dy: i32| {
            let sample = (CENTER as i32 + dy) as usize * SIDE + (CENTER as i32 + dx) as usize;
            map_pixels()[sample]
                .map(|(cell, _)| (usize::from(cell) / SECTORS, usize::from(cell) % SECTORS))
        };
        // Forty image pixels are 16.13 body lengths, between 14.25 and 16.75.
        assert_eq!(index(40, 0), Some((16, 0)));
        assert_eq!(index(0, -40), Some((16, 16)));
        assert_eq!(index(-40, 0), Some((16, 32)));
        assert_eq!(index(0, 40), Some((16, 48)));
        assert_eq!(index(95, 0), None);
    }

    #[test]
    fn first_clock_decision_uses_live_controls_and_points_to_the_far_wall() {
        use scenario_clock::duck_training::{DuckCase, DuckDriver};
        let genome = C3Genome::random(1, 1);
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                ..DuckCase::seeded(0)
            };
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let sensor = episode.sensor().unwrap();
            let mut state = C3State::default();
            assert!(
                Decision::read(&episode, &sensor, &genome, &mut state, 0, false, false).is_err()
            );
            while !episode.controls_active()
                || !episode
                    .progress()
                    .tick
                    .is_multiple_of(u64::from(DECISION_TICKS))
            {
                assert!(episode.step(Default::default()).outcome.is_none());
            }
            let tick = episode.progress().tick;
            let decision =
                Decision::read(&episode, &sensor, &genome, &mut state, tick, false, true).unwrap();
            let mut infer_state = C3State::default();
            let actions = genome
                .infer(&episode.observation(&sensor).unwrap(), &mut infer_state)
                .unwrap();
            assert_eq!(state, infer_state);
            assert_eq!(
                decision.applied,
                DuckControls::decode(&actions, &BodyProfile::duck()).controls
            );
            assert_eq!(decision.outputs, actions);
            assert!(decision.attribution.is_some());
            assert!(
                decision
                    .attribution_for_action(0)
                    .unwrap()
                    .iter()
                    .all(|v| v.is_finite())
            );
            assert!(
                Decision::read(
                    &episode,
                    &sensor,
                    &genome,
                    &mut state,
                    tick + 1,
                    false,
                    false
                )
                .is_err()
            );

            let image = decision.polar_image().to_rgb8().unwrap();
            let arrow = Rgb8Pixel::new(255, 193, 89);
            let mut count = 0;
            for (i, pixel) in image.as_slice().iter().enumerate() {
                if *pixel == arrow {
                    assert_eq!((i % SIDE) < SIDE / 2, entrance_right);
                    count += 1;
                }
            }
            assert!(count > 20);
        }
    }
}
