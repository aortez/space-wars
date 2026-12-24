//! Inputs, sensory attribution, and action-head terms for one decision in a replay.
use engine_agent::creature_task::CreatureEpisode;
use engine_common::{CreatureTask, brain_controls::CreatureControls};
use engine_core::Vec2;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{
        BAND_EDGES_BODY_LENGTHS, CREATURE_OBJECT_WIDTH, CreatureObservation, DISTANCE_SCALE,
        ObjectKind, SELF_DIVE_RECHARGING_INDEX, SELF_DIVE_RESERVE_INDEX, SELF_GOAL_RANGE,
        SELF_LEDGE_GRIP_INDEX, SELF_PREV_CTRL_RANGE, SELF_SUBMERGED_INDEX, SELF_TOUCH_RANGE,
    },
};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use spacewars_ai::c3::{C3Genome, C3Lesion, C3State, DECISION_TICKS, RECURRENT_UNITS};
use std::{f32::consts::TAU, sync::OnceLock};

/// Canonical labels for the 10 causal sensory & memory attribution bars in the Brain Inspector.
pub(super) const SENSORY_LABELS: [&str; 10] = [
    "Rays", "Touch", "Body", "Cells", "Water", "Goal", "Objects", "Prev", "Nearest", "Memory",
];
pub(super) const SENSORY_PATHWAY_COUNT: usize = SENSORY_LABELS.len();
pub(super) const MEMORY_ATTRIBUTION_INDEX: usize = SENSORY_PATHWAY_COUNT - 1;

const RAY_COUNT: usize = 128;
const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
const MAX_ATTENDED_OBJECTS: usize = 8;

pub(super) struct Decision {
    pub task: CreatureTask,
    pub tick: u64,
    pub outputs: [f32; 4],
    pub prev_state: C3State,
    pub hidden: [f32; RECURRENT_UNITS],
    pub gate: [f32; RECURRENT_UNITS],
    pub applied: CreatureControls,
    pub jump_rising: bool,
    pub grounded: bool,
    pub submerged: f32,
    pub ledge_attached: bool,
    pub wall_jumps: u32,
    /// True when the physics step driven by this exact decision executed a wall jump.
    pub wall_jumped: bool,
    pub wall_sliding: bool,
    pub waypoints: u32,
    pub velocity: Vec2,
    contributions: [[f32; RECURRENT_UNITS]; 4],
    biases: [f32; 4],
    /// Signed single-tick causal shift `raw[action] - ablated[action]` per pathway
    /// in [`SENSORY_LABELS`] order
    /// (`[Rays, Touch, Body, Cells, Water, Goal, Objects, Prev, Nearest, Memory]`).
    pub attribution: Option<[[f32; 4]; SENSORY_PATHWAY_COUNT]>,
    /// Each cell has four equal-area samples. Two counts in 0..=4 fit in one byte.
    cells: Box<[u8]>,
    /// Optional per-cell quantized water coverage (`0..=4`); empty on dry ticks.
    water_cells: Box<[u8]>,
    /// Quantized ray hit distance fraction (`0` = no hit, `1..=255` = distance / range).
    ray_hits: [u8; RAY_COUNT],
    /// 8-sector gravity-upright body-touch ring (`E, NE, N, NW, W, SW, S, SE` in `[0, 1]`).
    touch: [f32; 8],
    /// Signed ledge grip side (`-1` left, `0` none, `+1` right).
    ledge_grip: f32,
    /// Up to two detected portal landmarks: `(kind: 1=entrance / 2=exit, local_pos)`.
    portals: [(u8, Vec2); 2],
    /// Top attended present objects from `query([self_goal, prev_latch])`: `(local_pos, weight)`.
    attended_objects: Vec<(Vec2, f32)>,
    goal: Vec2,
}

impl Decision {
    #[allow(clippy::too_many_arguments)]
    pub fn read(
        episode: &CreatureEpisode,
        sensor: &PolarSensor,
        genome: &C3Genome,
        state: &mut C3State,
        lesion: C3Lesion,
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
        Self::from_observation(
            episode.task(),
            &episode.body_profile(),
            &observation,
            genome,
            state,
            lesion,
            tick,
            prev_jump,
            episode.secondary_posture(),
            episode.wall_jumps(),
            episode.wall_sliding(),
            episode.progress().crossings,
            compute_attribution,
        )
    }

    /// Reads one decision from a reproducible composite swim lesson with explicit
    /// `mask_water_map` handling, sharing the exact same attribution and polar
    /// rasterizer used by the Brain Inspector.
    #[allow(clippy::too_many_arguments)]
    pub fn read_swim(
        episode: &scenario_clock::duck_swim::DuckSwimEpisode,
        sensor: &PolarSensor,
        genome: &C3Genome,
        state: &mut C3State,
        lesion: C3Lesion,
        mask_water_map: bool,
        prev_jump: bool,
        compute_attribution: bool,
    ) -> Result<Self, String> {
        let tick = episode.progress().tick;
        if !tick.is_multiple_of(u64::from(DECISION_TICKS)) || episode.done() {
            return Err(format!("No swim decision at tick {tick}"));
        }
        let mut observation = CreatureObservation::default();
        episode
            .observation_with_water_map_into(sensor, !mask_water_map, &mut observation)
            .map_err(|e| e.to_owned())?;
        Self::from_observation(
            CreatureTask::ClockDuck,
            &engine_common::brain_controls::BodyProfile::duck(),
            &observation,
            genome,
            state,
            lesion,
            tick,
            prev_jump,
            false,
            0,
            false,
            u32::from(episode.progress().stages_reached),
            compute_attribution,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_observation(
        task: CreatureTask,
        body: &engine_common::brain_controls::BodyProfile<'_>,
        observation: &CreatureObservation,
        genome: &C3Genome,
        state: &mut C3State,
        lesion: C3Lesion,
        tick: u64,
        prev_jump: bool,
        ledge_attached: bool,
        wall_jumps: u32,
        wall_sliding: bool,
        waypoints: u32,
        compute_attribution: bool,
    ) -> Result<Self, String> {
        let prev_state = *state;
        let trace = genome
            .inspect_lesioned(observation, state, lesion)
            .map_err(|e| e.to_string())?;
        let applied = CreatureControls::decode(&trace.outputs, body).controls;
        let attribution = compute_attribution
            .then(|| {
                compute_single_tick_attribution(
                    genome,
                    observation,
                    &prev_state,
                    lesion,
                    trace.outputs,
                )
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
        let water_cells: Box<[u8]> = observation
            .geometry
            .water_cells
            .iter()
            .map(|&w| (w.clamp(0.0, 1.0) * 4.0).round() as u8)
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
        let mut attended_objects: Vec<(Vec2, f32)> = Vec::new();
        for (idx, row) in observation.objects.iter().enumerate() {
            if row[0] < 0.5 {
                continue;
            }
            let local = Vec2::new(row[OBJECT_MOTION_START], row[OBJECT_MOTION_START + 1]);
            let weight = trace.object_attention[idx];
            if weight >= 0.04 {
                attended_objects.push((local, weight));
            }
            if portal_count >= portals.len() {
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
                portals[portal_count] = (kind, local);
                portal_count += 1;
            }
        }
        attended_objects.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        attended_objects.truncate(MAX_ATTENDED_OBJECTS);
        // The goal is relative to the center of mass. The polar sensor is at the body origin.
        let motion = observation.self_goal;
        let goal = Vec2::new(motion[0] + motion[8], motion[1] + motion[9]);
        let velocity = Vec2::new(motion[4], motion[5]);
        let grounded = motion[18] > 0.5;
        let submerged = motion[SELF_SUBMERGED_INDEX];
        let mut touch = [0.0_f32; 8];
        touch.copy_from_slice(&motion[SELF_TOUCH_RANGE]);
        let ledge_grip = motion[SELF_LEDGE_GRIP_INDEX];
        Ok(Self {
            task,
            tick,
            outputs: trace.outputs,
            prev_state,
            hidden: trace.hidden,
            gate: trace.gate,
            applied,
            jump_rising: applied.jump && !prev_jump,
            grounded,
            submerged,
            ledge_attached,
            wall_jumps,
            wall_jumped: false,
            wall_sliding,
            waypoints,
            velocity,
            contributions: trace.contributions,
            biases: trace.biases,
            attribution,
            cells,
            water_cells,
            ray_hits,
            touch,
            ledge_grip,
            portals,
            attended_objects,
            goal,
        })
    }

    pub fn contributions(&self, action: usize) -> &[f32; RECURRENT_UNITS] {
        &self.contributions[action]
    }

    pub fn bias(&self, action: usize) -> f32 {
        self.biases[action]
    }

    pub fn attribution_for_action(&self, action: usize) -> Option<[f32; SENSORY_PATHWAY_COUNT]> {
        self.attribution
            .map(|table| std::array::from_fn(|p| table[p][action]))
    }

    pub fn memory_units(&self) -> &[f32; RECURRENT_UNITS] {
        &self.hidden
    }

    pub fn memory_gates(&self) -> &[f32; RECURRENT_UNITS] {
        &self.gate
    }

    #[cfg(test)]
    pub(super) fn water_cells(&self) -> &[u8] {
        &self.water_cells
    }

    pub fn memory_summary(&self) -> String {
        let latch_start = spacewars_ai::c3::FAST_RECURRENT_UNITS;
        let open_latches = self.gate[latch_start..]
            .iter()
            .filter(|&&z| z >= 0.20)
            .count();
        let (peak_u, peak_z) = self.gate[latch_start..]
            .iter()
            .copied()
            .enumerate()
            .map(|(i, z)| (latch_start + i, z))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap_or((latch_start, 0.0));
        let (top_u, top_h) = self
            .hidden
            .iter()
            .copied()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .unwrap_or((0, 0.0));
        let attn = self
            .attended_objects
            .first()
            .map(|&(_, w)| format!(" · attn {:.0}%", w * 100.0))
            .unwrap_or_default();
        // Put dynamic peak gate and open-latch count first so compact 800x480
        // headings preserve live MGU activity (the footer labels the 16/16 layout).
        format!("z u{peak_u:02} {peak_z:.2} · {open_latches}o · |h| u{top_u:02} {top_h:+.2}{attn}")
    }

    pub fn state_badge(&self) -> String {
        let posture = if self.ledge_attached {
            match self.task {
                CreatureTask::ClockDuck => "Ledge",
                CreatureTask::SpacelingFlat | CreatureTask::SpacelingPlanet => "Knocked",
            }
        } else if self.wall_sliding {
            "WallSlide"
        } else if self.submerged >= 0.85 {
            "Submerged"
        } else if self.submerged >= 0.20 && !self.grounded {
            "Swim"
        } else if self.submerged >= 0.05 {
            "Wet"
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

    /// Renders the physical world senses (cells, rays, touch ring, portals, goal, velocity)
    /// alongside the model's top-down object attention halos. Sensory overlays always reflect
    /// physical contacts/geometry even when a knockout lesion masks them from the network.
    pub fn polar_image(&self) -> Image {
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(SIDE as u32, SIDE as u32);
        let pixels = buffer.make_mut_slice();
        for (pixel, sample) in pixels.iter_mut().zip(map_pixels()) {
            *pixel = match sample {
                Some((index, grid)) => {
                    let i = usize::from(*index);
                    let water = self.water_cells.get(i).copied().unwrap_or(0);
                    cell_color(self.cells[i], water, *grid)
                }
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

        // Overlay top-down object attention weights as luminous violet halos.
        draw_attention_halos(pixels, &self.attended_objects);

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

        // Overlay 8-sector gravity-upright body-touch ring and signed ledge grip bracket.
        draw_touch_ring(pixels, &self.touch, self.ledge_grip);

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

/// Computes signed single-tick causal attribution `raw - ablated` across the 8
/// sensory pathways plus carried recurrent memory (index 8).
pub(super) fn compute_single_tick_attribution(
    genome: &C3Genome,
    observation: &CreatureObservation,
    prev_state: &C3State,
    lesion: C3Lesion,
    raw: [f32; 4],
) -> Result<[[f32; 4]; SENSORY_PATHWAY_COUNT], String> {
    let mut out = [[0.0_f32; 4]; SENSORY_PATHWAY_COUNT];
    let mut scratch = CreatureObservation::default();
    let zero_state = C3State::default();
    for (idx, dst) in out.iter_mut().enumerate() {
        let ablated = if idx == MEMORY_ATTRIBUTION_INDEX {
            // Memory: isolate carried state `prev_state` entering this tick.
            genome
                .infer_with_lesioned_state(observation, &zero_state, lesion)
                .map_err(|e| e.to_string())?
        } else {
            scratch.clone_from(observation);
            match idx {
                // Rays
                0 => scratch.geometry.rays.fill([0.0; 4]),
                // Touch (8-sector body-touch ring + signed ledge_grip)
                1 => {
                    scratch.self_goal[SELF_TOUCH_RANGE].fill(0.0);
                    scratch.self_goal[SELF_LEDGE_GRIP_INDEX] = 0.0;
                }
                // Body (dynamic motion, grounded, energy, remaining_time;
                // preserve static body/gravity constants, tactile, and water channels)
                2 => {
                    scratch.self_goal[2..11].fill(0.0);
                    scratch.self_goal[13..17].fill(0.0);
                    scratch.self_goal[18] = 0.0;
                    scratch.self_goal[19] = 1.0;
                }
                // Cells (solid occupancy)
                3 => scratch.geometry.cells.fill([0.0; 2]),
                // Water (polar water coverage map + immersion/reserve/recharge state)
                4 => {
                    scratch.geometry.water_cells.clear();
                    scratch.self_goal[SELF_SUBMERGED_INDEX] = 0.0;
                    scratch.self_goal[SELF_DIVE_RESERVE_INDEX] = scratch.self_goal[26];
                    scratch.self_goal[SELF_DIVE_RECHARGING_INDEX] = 0.0;
                }
                // Goal
                5 => scratch.self_goal[SELF_GOAL_RANGE].fill(0.0),
                // Objects
                6 => scratch.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
                // Prev controls
                7 => scratch.self_goal[SELF_PREV_CTRL_RANGE].fill(0.0),
                // Nearest surface
                _ => scratch.geometry.nearest = [0.0; 6],
            }
            genome
                .infer_with_lesioned_state(&scratch, prev_state, lesion)
                .map_err(|e| e.to_string())?
        };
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

fn cell_color(code: u8, water: u8, grid: bool) -> Rgb8Pixel {
    let sampled = code / 5;
    let overlap = code % 5;
    let line = if grid { 22 } else { 0 };
    let r = (11 + sampled * 9 + line).saturating_sub(water * 2);
    let g = (28 + sampled * 32 + overlap * 13 + line).saturating_add(water * 14);
    let b = (40 + sampled * 26 + overlap * 18 + line).saturating_add(water * 32);
    Rgb8Pixel::new(r, g, b)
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

fn plot_ring(pixels: &mut [Rgb8Pixel], cx: i32, cy: i32, radius: i32, color: Rgb8Pixel) {
    let r = radius.max(1);
    let inner = (r - 1) * (r - 1);
    let outer = r * r + r;
    for dy in -r..=r {
        for dx in -r..=r {
            let d2 = dx * dx + dy * dy;
            if d2 >= inner && d2 <= outer {
                set_pixel(pixels, cx + dx, cy + dy, color);
            }
        }
    }
}

/// Draws luminous violet rings around objects winning top-down softmax attention
/// (`query([self_goal, prev_latch])`), with a thicker double ring on a clear winner.
fn draw_attention_halos(pixels: &mut [Rgb8Pixel], attended: &[(Vec2, f32)]) {
    for (rank, &(local, weight)) in attended.iter().enumerate().rev() {
        let dir = Vec2::new(local.x, -local.y);
        let len = dir.length();
        let clamped = if len > 1.0 { dir / len } else { dir };
        let px = (CENTER + clamped.x * RADIUS).round() as i32;
        let py = (CENTER + clamped.y * RADIUS).round() as i32;
        let t = ((weight - 0.04) / 0.60).clamp(0.0, 1.0);
        let color = Rgb8Pixel::new(
            (132.0 + 94.0 * t).round() as u8,
            (86.0 + 60.0 * t).round() as u8,
            (178.0 + 77.0 * t).round() as u8,
        );
        let ring_r = (3.0 + weight.clamp(0.0, 1.0) * 5.0).round() as i32;
        plot_ring(pixels, px, py, ring_r, color);
        if rank == 0 && weight >= 0.25 {
            plot_ring(pixels, px, py, ring_r + 1, Rgb8Pixel::new(236, 174, 255));
        }
    }
}

/// Draws the 8-sector gravity-upright tactile touch ring around the actor center
/// (coral-amber when touching, subtle slate dial when clear) plus a side bracket
/// when hanging from a ledge (`ledge_grip` = -1 left / +1 right).
fn draw_touch_ring(pixels: &mut [Rgb8Pixel], touch: &[f32; 8], ledge_grip: f32) {
    let cx = CENTER as i32;
    let cy = CENTER as i32;
    for dy in -14..=14_i32 {
        for dx in -14..=14_i32 {
            let r = ((dx * dx + dy * dy) as f32).sqrt();
            if !(8.5..=12.5).contains(&r) {
                continue;
            }
            // Local +y is screen up (-dy), matching creature_polar_v3 sectors:
            // 0=E, 1=NE, 2=N, 3=NW, 4=W, 5=SW, 6=S, 7=SE.
            let theta = (-dy as f32).atan2(dx as f32).rem_euclid(TAU);
            let shifted = theta / TAU * 8.0 + 0.5;
            let sector = (shifted.floor() as usize) % 8;
            if (shifted.fract() - 0.5).abs() > 0.44 {
                continue;
            }
            let intensity = touch[sector].clamp(0.0, 1.0);
            if intensity > 0.05 {
                let color = Rgb8Pixel::new(
                    (160.0 + 95.0 * intensity).round() as u8,
                    (74.0 + 60.0 * intensity).round() as u8,
                    (34.0 + 28.0 * intensity).round() as u8,
                );
                set_pixel(pixels, cx + dx, cy + dy, color);
            } else if (10.0..=11.0).contains(&r) {
                set_pixel(pixels, cx + dx, cy + dy, Rgb8Pixel::new(34, 54, 72));
            }
        }
    }
    if ledge_grip.abs() > 0.5 {
        let side = ledge_grip.signum() as i32;
        let bx = cx + side * 15;
        let bracket = Rgb8Pixel::new(255, 224, 150);
        for dy in -4..=4_i32 {
            set_pixel(pixels, bx, cy + dy, bracket);
        }
        for step in 1..=2_i32 {
            set_pixel(pixels, bx - side * step, cy - 4, bracket);
            set_pixel(pixels, bx - side * step, cy + 4, bracket);
        }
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
        use engine_agent::creature_task::{CreatureCase, EpisodeDriver};
        use engine_common::brain_controls::BodyProfile;
        use scenario_clock::duck_training::DuckCase;
        let genome = C3Genome::random(1, 1);
        for entrance_right in [false, true] {
            let case = CreatureCase::ClockDuck(DuckCase {
                entrance_right,
                ..DuckCase::seeded(0)
            });
            let mut episode = CreatureEpisode::new(case, EpisodeDriver::External).unwrap();
            let sensor = episode.shared_sensor().unwrap();
            let mut state = C3State::default();
            assert!(
                Decision::read(
                    &episode,
                    &sensor,
                    &genome,
                    &mut state,
                    C3Lesion::None,
                    0,
                    false,
                    false
                )
                .is_err()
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
            let decision = Decision::read(
                &episode,
                &sensor,
                &genome,
                &mut state,
                C3Lesion::None,
                tick,
                false,
                true,
            )
            .unwrap();
            let mut infer_state = C3State::default();
            let actions = genome
                .infer(&episode.observation(&sensor).unwrap(), &mut infer_state)
                .unwrap();
            assert_eq!(state, infer_state);
            assert_eq!(decision.memory_units(), &infer_state.hidden);
            assert_eq!(
                decision.applied,
                CreatureControls::decode(&actions, &BodyProfile::duck()).controls
            );
            assert_eq!(decision.outputs, actions);
            assert!(decision.attribution.is_some());
            assert_eq!(
                decision.attribution_for_action(0).unwrap().len(),
                SENSORY_PATHWAY_COUNT
            );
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
                    C3Lesion::None,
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

    #[test]
    fn polar_image_renders_touch_ring_ledge_bracket_attention_halos_and_wall_slide_badge() {
        let mut decision = Decision {
            task: CreatureTask::ClockDuck,
            tick: 120,
            outputs: [0.0; 4],
            prev_state: C3State::default(),
            hidden: [0.0; RECURRENT_UNITS],
            gate: {
                let mut g = [0.1; RECURRENT_UNITS];
                g[16] = 0.65;
                g[22] = 0.42;
                g
            },
            applied: CreatureControls::default(),
            jump_rising: false,
            grounded: false,
            submerged: 0.0,
            ledge_attached: false,
            wall_jumps: 1,
            wall_jumped: true,
            wall_sliding: true,
            waypoints: 2,
            velocity: Vec2::ZERO,
            contributions: [[0.0; RECURRENT_UNITS]; 4],
            biases: [0.0; 4],
            attribution: None,
            cells: vec![0; 1472].into_boxed_slice(),
            water_cells: Box::new([]),
            ray_hits: [0; RAY_COUNT],
            touch: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // East touch
            ledge_grip: 1.0,
            portals: [(0, Vec2::ZERO); 2],
            attended_objects: vec![(Vec2::new(0.0, 0.5), 0.72)], // North object attended at 72%
            goal: Vec2::ZERO,
        };
        assert_eq!(decision.state_badge(), "WallSlide · Leg 2");
        decision.wall_sliding = false;
        decision.waypoints = 0;
        decision.grounded = true;
        decision.submerged = 0.12;
        assert_eq!(decision.state_badge(), "Wet");
        decision.submerged = 0.45;
        assert_eq!(decision.state_badge(), "Wet");
        decision.grounded = false;
        assert_eq!(decision.state_badge(), "Swim");
        decision.submerged = 0.92;
        assert_eq!(decision.state_badge(), "Submerged");
        decision.wall_sliding = true;
        decision.waypoints = 2;
        decision.submerged = 0.0;
        let summary = decision.memory_summary();
        assert!(
            summary.contains("z u16 0.65 · 2o") && summary.contains("attn 72%"),
            "unexpected memory summary: {summary}"
        );
        let image = decision.polar_image().to_rgb8().unwrap();
        let px = |dx: i32, dy: i32| {
            let x = (CENTER as i32 + dx) as usize;
            let y = (CENTER as i32 + dy) as usize;
            image.as_slice()[y * SIDE + x]
        };
        // East touch sector (dx=+10, dy=0) must glow coral-amber.
        let east = px(10, 0);
        assert!(
            east.r > 240 && east.g > 120 && east.b < 80,
            "expected warm touch pixel at east (+10, 0), got {east:?}"
        );
        // Right ledge bracket at dx=+15, dy=0 must be amber-cream.
        assert_eq!(px(15, 0), Rgb8Pixel::new(255, 224, 150));
        // Attended object at north (0, +0.5 -> dy = -46) must have a violet halo ring around it.
        let obj_y = -(0.5 * RADIUS).round() as i32;
        let has_violet_halo = (-10..=10).any(|dy| {
            (-10..=10).any(|dx| {
                let c = px(dx, obj_y + dy);
                c.r > 180 && c.b > 220 && c.g < 190
            })
        });
        assert!(
            has_violet_halo,
            "expected luminous violet attention halo around attended north object"
        );
    }

    #[test]
    fn swim_decision_renders_water_from_dry_bank_and_distinguishes_map_vs_all_water_lesions() {
        use scenario_clock::duck_swim::{
            DuckControls, DuckSwimCase, DuckSwimEpisode, DuckSwimKind,
        };

        let case = DuckSwimCase {
            seed: 42,
            entrance_right: false,
            width: 800,
            height: 480,
            kind: DuckSwimKind::Submerged,
        };
        let mut ep = DuckSwimEpisode::new(case).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let genome = C3Genome::random(42, 22);

        // At tick 0 on the dry start bank, immersion is 0.0 while water_cells already sees the pool.
        let (_, _, _, immersion0, grounded0) = ep.kinematics().unwrap();
        assert_eq!(immersion0, 0.0);
        assert!(grounded0);
        let mut s_full = C3State::default();
        let mut s_masked = C3State::default();
        let mut s_nomap = C3State::default();
        let mut s_nowater = C3State::default();
        let d_full = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_full,
            C3Lesion::None,
            false,
            false,
            true,
        )
        .unwrap();
        let d_masked = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_masked,
            C3Lesion::None,
            true,
            false,
            true,
        )
        .unwrap();
        let d_nomap = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_nomap,
            C3Lesion::NoWaterMap,
            false,
            false,
            false,
        )
        .unwrap();
        let d_nowater = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_nowater,
            C3Lesion::NoWater,
            false,
            false,
            false,
        )
        .unwrap();
        // Water map must be populated and visibly tinted on the polar image while immersion == 0.
        assert!(d_full.water_cells.iter().any(|&w| w > 0));
        assert!(d_masked.water_cells.is_empty());
        assert_ne!(
            d_full.polar_image().to_rgb8().unwrap().as_slice(),
            d_masked.polar_image().to_rgb8().unwrap().as_slice(),
            "polar image must show water overlay while immersion is zero"
        );
        // Causal Water attribution (index 4) must be non-zero on the dry bank when map is visible.
        let water_attr = d_full.attribution.unwrap()[4];
        assert!(
            water_attr.iter().any(|&v| v.abs() > 1e-6),
            "expected non-zero dry-bank Water attribution from polar map: {water_attr:?}"
        );
        // On the dry bank (immersion=0, reserve=1, recharging=0), NoWaterMap and NoWater match bit-for-bit.
        assert_eq!(d_nomap.outputs, d_masked.outputs);
        assert_eq!(d_nowater.outputs, d_nomap.outputs);

        // Step right into the water and dive so immersion > 0.2 and dive reserve drains.
        for _ in 0..150 {
            ep.step(DuckControls {
                move_milli: 1000,
                jump: false,
                run: true,
                dive: true,
            });
            let (_, _, _, sub, _) = ep.kinematics().unwrap();
            if sub > 0.5 && ep.progress().dive_ticks >= 10 {
                break;
            }
        }
        let (_, _, _, sub_wet, _) = ep.kinematics().unwrap();
        assert!(
            sub_wet > 0.2,
            "expected duck submerged in pool, got {sub_wet}"
        );
        // Once submerged, map-only removal (NoWaterMap) and all-water removal (NoWater) must differ.
        let mut s_wet_nomap = C3State::default();
        let mut s_wet_nowater = C3State::default();
        let w_nomap = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_wet_nomap,
            C3Lesion::NoWaterMap,
            false,
            false,
            false,
        )
        .unwrap();
        let w_nowater = Decision::read_swim(
            &ep,
            &sensor,
            &genome,
            &mut s_wet_nowater,
            C3Lesion::NoWater,
            false,
            false,
            false,
        )
        .unwrap();
        assert_ne!(
            w_nomap.outputs, w_nowater.outputs,
            "submerged trace must distinguish map-only removal (NoWaterMap) from all-water removal (NoWater)"
        );
    }
}
