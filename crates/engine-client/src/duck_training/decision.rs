//! Inputs, sensory attribution, and action-head terms for one decision in a replay.
use engine_agent::creature_task::{CreatureAction, CreatureEpisode};
use engine_common::{CreatureTask, brain_controls::CreatureControls};
use engine_core::Vec2;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{
        BAND_EDGES_BODY_LENGTHS, CREATURE_OBJECT_WIDTH, CreatureObservation, DISTANCE_SCALE,
        ObjectKind,
    },
};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use spacewars_ai::c3::{C3Genome, C3Lesion, C3State, DECISION_TICKS, MAX_ACTIONS, RECURRENT_UNITS};
use std::{f32::consts::TAU, sync::OnceLock};

/// Canonical labels for the 8 causal sensory & memory attribution bars in the Brain Inspector.
pub(super) const SENSORY_LABELS: [&str; 8] = [
    "Rays", "Body", "Cells", "Goal", "Objects", "Prev", "Nearest", "Memory",
];

const RAY_COUNT: usize = 128;
const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
const OBJECT_HAZARD_ENABLED: usize = OBJECT_MOTION_START + 9;

#[derive(Clone, Copy)]
enum RadarObjectKind {
    Entrance,
    Exit,
    Powerup,
    Hazard,
}

#[derive(Clone, Copy)]
struct RadarObject {
    kind: RadarObjectKind,
    local_pos: Vec2,
    local_vel: Vec2,
}

pub(super) struct Decision {
    pub task: CreatureTask,
    pub tick: u64,
    pub action_count: usize,
    pub outputs: [f32; MAX_ACTIONS],
    pub prev_state: C3State,
    pub hidden: [f32; RECURRENT_UNITS],
    pub gate: [f32; RECURRENT_UNITS],
    pub action: CreatureAction,
    pub applied: CreatureControls,
    pub jump_rising: bool,
    pub fire_rising: bool,
    pub grounded: bool,
    pub ledge_attached: bool,
    pub waypoints: u32,
    pub velocity: Vec2,
    contributions: [[f32; RECURRENT_UNITS]; MAX_ACTIONS],
    biases: [f32; MAX_ACTIONS],
    /// Signed single-tick causal shift `raw[action] - ablated[action]` per pathway
    /// in [`SENSORY_LABELS`] order (`[Rays, Body, Cells, Goal, Objects, Prev, Nearest, Memory]`).
    pub attribution: Option<[[f32; MAX_ACTIONS]; 8]>,
    /// Each cell has four equal-area samples. Two counts in 0..=4 fit in one byte.
    cells: Box<[u8]>,
    /// Quantized ray hit distance fraction (`0` = no hit, `1..=255` = distance / range).
    ray_hits: [u8; RAY_COUNT],
    /// Active non-static objects & landmarks (hazards/enemies, power-ups, coins, doors/exits).
    objects: Vec<RadarObject>,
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
        let prev_state = *state;
        let trace = genome
            .inspect_lesioned(&observation, state, lesion)
            .map_err(|e| e.to_string())?;
        let action_count = trace.action_count;
        let outputs = trace.outputs;
        let (action, _) = CreatureAction::decode(trace.outputs_slice(), &episode.body_profile());
        let applied = action.as_telemetry_controls();
        let attribution = compute_attribution
            .then(|| {
                compute_single_tick_attribution(
                    genome,
                    &observation,
                    &prev_state,
                    lesion,
                    outputs,
                    action_count,
                )
            })
            .transpose()?;
        let cells = observation
            .geometry
            .cells
            .iter()
            .enumerate()
            .map(|(i, [sampled, overlap])| {
                let sampled = (sampled * 4.).round() as u8;
                let overlap = (overlap * 4.).round() as u8;
                let hazard = observation
                    .geometry
                    .hazard_cells
                    .get(i)
                    .copied()
                    .map_or(0, |h| (h.clamp(0.0, 1.0) * 4.).round() as u8);
                hazard * 25 + sampled * 5 + overlap
            })
            .collect();
        let mut ray_hits = [0_u8; RAY_COUNT];
        for (dst, ray) in ray_hits.iter_mut().zip(&observation.geometry.rays) {
            if ray[0] > 0.5 {
                let q = (ray[1].clamp(0.0, 1.0) * 254.0).round() as u8;
                *dst = q.saturating_add(1);
            }
        }
        let mut objects = Vec::new();
        for row in &observation.objects {
            if row[0] < 0.5 {
                continue;
            }
            let kind = if row[OBJECT_HAZARD_ENABLED] > 0.5 || row[ObjectKind::Sun as usize] > 0.5 {
                Some(RadarObjectKind::Hazard)
            } else if row[ObjectKind::ClockExit as usize] > 0.5 {
                Some(RadarObjectKind::Exit)
            } else if row[ObjectKind::ClockEntrance as usize] > 0.5 {
                Some(RadarObjectKind::Entrance)
            } else if row[ObjectKind::Planet as usize] > 0.5 {
                Some(RadarObjectKind::Powerup)
            } else {
                None
            };
            if let Some(kind) = kind {
                objects.push(RadarObject {
                    kind,
                    local_pos: Vec2::new(row[OBJECT_MOTION_START], row[OBJECT_MOTION_START + 1]),
                    local_vel: Vec2::new(
                        row[OBJECT_MOTION_START + 2],
                        row[OBJECT_MOTION_START + 3],
                    ),
                });
            }
        }
        // The goal is relative to the center of mass. The polar sensor is at the body origin.
        let motion = observation.self_goal;
        let goal = Vec2::new(motion[0] + motion[8], motion[1] + motion[9]);
        let velocity = Vec2::new(motion[4], motion[5]);
        let grounded = motion[18] > 0.5;
        let ledge_attached = episode.secondary_posture();
        let waypoints = episode.progress().crossings;
        let fire_rising = matches!(action, CreatureAction::Contra(c) if c.fire && motion[30] <= 0.5)
            || matches!(action, CreatureAction::Smb2(c) if c.action && motion[30] <= 0.5)
            || matches!(action, CreatureAction::BubbleBobble(c) if c.bubble && motion[29] <= 0.5)
            || matches!(action, CreatureAction::Smb3(c) if c.action && motion[29] <= 0.5)
            || matches!(action, CreatureAction::LifeForce(c) if c.power_up && motion[30] <= 0.5);
        Ok(Self {
            task: episode.task(),
            tick,
            action_count,
            outputs,
            prev_state,
            hidden: trace.hidden,
            gate: trace.gate,
            action,
            applied,
            jump_rising: applied.jump && !prev_jump,
            fire_rising,
            grounded,
            ledge_attached,
            waypoints,
            velocity,
            contributions: trace.contributions,
            biases: trace.biases,
            attribution,
            cells,
            ray_hits,
            objects,
            goal,
        })
    }

    pub fn contributions(&self, action: usize) -> &[f32; RECURRENT_UNITS] {
        &self.contributions[action]
    }

    pub fn bias(&self, action: usize) -> f32 {
        self.biases[action]
    }

    pub fn attribution_for_action(&self, action: usize) -> Option<[f32; 8]> {
        self.attribution
            .map(|table| std::array::from_fn(|p| table[p][action]))
    }

    pub fn memory_units(&self) -> &[f32; RECURRENT_UNITS] {
        &self.hidden
    }

    pub fn memory_summary(&self) -> String {
        let latch_start = spacewars_ai::c3::FAST_RECURRENT_UNITS;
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
        format!(
            "{}m · z u{peak_u:02} {peak_z:.2} · |h| u{top_u:02} {top_h:+.2}",
            RECURRENT_UNITS
        )
    }

    pub fn applied_channels(&self) -> [f32; MAX_ACTIONS] {
        match self.action {
            CreatureAction::Creature(c) => [
                f32::from(c.move_milli) / 1000.0,
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.run)),
                f32::from(u8::from(c.dive)),
                0.0,
                0.0,
            ],
            CreatureAction::Crow(c) => [
                f32::from(c.move_x_milli) / 1000.0,
                f32::from(c.flap_y_milli) / 1000.0,
                f32::from(u8::from(c.flap)),
                f32::from(u8::from(c.peck)),
                0.0,
                0.0,
            ],
            CreatureAction::Tank(c) => [
                f32::from(c.drive_milli) / 1000.0,
                f32::from(c.aim_milli) / 1000.0,
                f32::from(c.power_milli) / 1000.0,
                f32::from(u8::from(c.fire)),
                0.0,
                0.0,
            ],
            CreatureAction::Spaceling(c) => [
                f32::from(c.move_milli) / 1000.0,
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.grip)),
                f32::from(u8::from(c.tool)),
                0.0,
                0.0,
            ],
            CreatureAction::Ship(c) => [
                f32::from(c.turn_milli) / 1000.0,
                f32::from(c.thrust_milli) / 1000.0,
                f32::from(c.brake_milli) / 1000.0,
                f32::from(u8::from(c.wings)),
                f32::from(u8::from(c.cannon)),
                f32::from(u8::from(c.laser)),
            ],
            CreatureAction::Contra(c) => [
                f32::from(c.move_x_milli) / 1000.0,
                f32::from(c.aim_y_milli) / 1000.0,
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.fire)),
                0.0,
                0.0,
            ],
            CreatureAction::Smb2(c) => [
                if c.move_x_milli > 250 {
                    1.0
                } else if c.move_x_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                if c.move_y_milli > 250 {
                    1.0
                } else if c.move_y_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.action)),
                0.0,
                0.0,
            ],
            CreatureAction::BubbleBobble(c) => [
                if c.move_x_milli > 250 {
                    1.0
                } else if c.move_x_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.bubble)),
                0.0,
                0.0,
                0.0,
            ],
            CreatureAction::Smb3(c) => [
                if c.move_x_milli > 250 {
                    1.0
                } else if c.move_x_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                if c.move_y_milli > 250 {
                    1.0
                } else if c.move_y_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                f32::from(u8::from(c.jump)),
                f32::from(u8::from(c.action)),
                0.0,
                0.0,
            ],
            CreatureAction::LifeForce(c) => [
                if c.move_x_milli > 250 {
                    1.0
                } else if c.move_x_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                if c.move_y_milli > 250 {
                    1.0
                } else if c.move_y_milli < -250 {
                    -1.0
                } else {
                    0.0
                },
                f32::from(u8::from(c.fire)),
                f32::from(u8::from(c.power_up)),
                0.0,
                0.0,
            ],
        }
    }

    pub const fn rising_channel(&self) -> usize {
        match self.action {
            CreatureAction::Creature(_) => 1,
            CreatureAction::Crow(_) => 2,
            CreatureAction::Tank(_) => 3,
            CreatureAction::Spaceling(_) => 1,
            CreatureAction::Ship(_) => 1,
            CreatureAction::Contra(_) => 2,
            CreatureAction::Smb2(_) => 2,
            CreatureAction::BubbleBobble(_) => 1,
            CreatureAction::Smb3(_) => 2,
            CreatureAction::LifeForce(_) => 2,
        }
    }

    pub fn ui_outputs(&self) -> Vec<crate::DuckOutput> {
        let names = channel_names(self.task);
        let applied = self.applied_channels();
        let rising_slot = self.rising_channel();
        let count = self.action_count.min(names.len());
        (0..count)
            .map(|n| {
                let rising = (n == rising_slot && self.jump_rising)
                    || (matches!(
                        self.task,
                        CreatureTask::NesContra
                            | CreatureTask::NesSmb2
                            | CreatureTask::NesSmb3
                            | CreatureTask::NesLifeForce
                    ) && n == 3
                        && self.fire_rising)
                    || (self.task == CreatureTask::NesBubbleBobble && n == 2 && self.fire_rising);
                let unused = self.task == CreatureTask::NesFalling && n >= 2;
                crate::DuckOutput {
                    name: names[n].into(),
                    status: if unused {
                        "—".into()
                    } else {
                        channel_status(self.task, n, applied[n], rising).into()
                    },
                    value: self.outputs[n],
                    applied: if unused { 0.0 } else { applied[n] },
                    rising: !unused && rising,
                    lit: !unused && channel_lit(self.task, n, applied[n]),
                    available: !unused,
                }
            })
            .collect()
    }
}

pub(super) fn channel_names(task: CreatureTask) -> &'static [&'static str] {
    match task {
        CreatureTask::ClockDuck => &["Move", "Jump", "Run", "Dive"],
        CreatureTask::ClockCrow => &["Move X", "Flap Y", "Flap", "Peck"],
        CreatureTask::ClockTank => &["Drive", "Aim", "Power", "Fire"],
        CreatureTask::Spaceling => &["Move", "Jump", "Grip", "Tool"],
        CreatureTask::SpacewarsShip => &["Turn", "Thrust", "Brake", "Wings", "Cannon", "Laser"],
        CreatureTask::NesFalling => &["Move", "Jump", "—", "—"],
        CreatureTask::NesSmb => &["Move", "Jump", "Run/B", "Duck"],
        CreatureTask::NesContra => &["Move X", "Aim Y", "Jump", "Fire"],
        CreatureTask::NesSmb2 => &["Move X", "Move Y", "Jump", "Grab/B"],
        CreatureTask::NesBubbleBobble => &["Move", "Jump", "Bubble"],
        CreatureTask::NesSmb3 => &["Move X", "Move Y", "Jump", "Run/B"],
        CreatureTask::NesLifeForce => &["Move X", "Move Y", "Fire", "Power"],
    }
}

pub(super) fn channel_status(
    task: CreatureTask,
    index: usize,
    applied: f32,
    rising: bool,
) -> String {
    match (task, index) {
        (CreatureTask::SpacewarsShip, 0) => if applied < 0.0 {
            "Left"
        } else if applied > 0.0 {
            "Right"
        } else {
            "Hold"
        }
        .into(),
        (CreatureTask::SpacewarsShip, 1 | 2) => {
            if applied > 0.0 {
                format!("{}%", (applied * 100.0).round() as i32)
            } else {
                "Off".into()
            }
        }
        (CreatureTask::SpacewarsShip, 3) => if applied > 0.0 { "Swp" } else { "Out" }.into(),
        (CreatureTask::SpacewarsShip, 4) => if applied > 0.0 { "Fire" } else { "Off" }.into(),
        (CreatureTask::SpacewarsShip, 5) => if applied > 0.0 { "Beam" } else { "Off" }.into(),
        (_, 0) => if applied < 0.0 {
            "Left"
        } else if applied > 0.0 {
            "Right"
        } else {
            "Idle"
        }
        .into(),
        (CreatureTask::ClockTank, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Hold"
        }
        .into(),
        (CreatureTask::ClockTank, 2) => if applied < 0.0 {
            "Low"
        } else if applied > 0.0 {
            "High"
        } else {
            "Hold"
        }
        .into(),
        (CreatureTask::ClockTank, 3) => if rising {
            "Fire!"
        } else if applied > 0.0 {
            "Fire"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::ClockCrow, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Level"
        }
        .into(),
        (CreatureTask::ClockCrow, 3) => if applied > 0.0 { "Peck" } else { "Off" }.into(),
        (CreatureTask::Spaceling, 2) => if applied > 0.0 { "Grip" } else { "Off" }.into(),
        (CreatureTask::Spaceling, 3) => if applied > 0.0 { "Tool" } else { "Off" }.into(),
        (CreatureTask::NesContra, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Level"
        }
        .into(),
        (CreatureTask::NesContra, 2) => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Jump"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesContra, 3) => if rising {
            "Fire!"
        } else if applied > 0.0 {
            "Fire"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesSmb2, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Level"
        }
        .into(),
        (CreatureTask::NesSmb2, 2) => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Jump"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesSmb2, 3) => if rising {
            "Grab!"
        } else if applied > 0.0 {
            "Hold"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesBubbleBobble, 1) => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Bounce"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesBubbleBobble, 2) => if rising {
            "Blow!"
        } else if applied > 0.0 {
            "Held"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesSmb3, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Level"
        }
        .into(),
        (CreatureTask::NesSmb3, 2) => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Jump"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesSmb3, 3) => if rising {
            "Whip!"
        } else if applied > 0.0 {
            "Run/B"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesLifeForce, 1) => if applied < 0.0 {
            "Down"
        } else if applied > 0.0 {
            "Up"
        } else {
            "Level"
        }
        .into(),
        (CreatureTask::NesLifeForce, 2) => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Fire"
        } else {
            "Off"
        }
        .into(),
        (CreatureTask::NesLifeForce, 3) => if rising {
            "Buy!"
        } else if applied > 0.0 {
            "Held"
        } else {
            "Off"
        }
        .into(),
        _ => if rising {
            "Tap!"
        } else if applied > 0.0 {
            "Held"
        } else {
            "Off"
        }
        .into(),
    }
}

pub(super) fn channel_lit(task: CreatureTask, index: usize, applied: f32) -> bool {
    applied > 0.0
        && match task {
            CreatureTask::SpacewarsShip => index >= 4,
            CreatureTask::NesBubbleBobble => index == 2,
            _ => index == 3,
        }
}

pub(super) fn placeholder_outputs(task: CreatureTask) -> Vec<crate::DuckOutput> {
    channel_names(task)
        .iter()
        .map(|&name| crate::DuckOutput {
            name: name.into(),
            status: "—".into(),
            value: 0.0,
            applied: 0.0,
            rising: false,
            lit: false,
            available: false,
        })
        .collect()
}

pub(super) fn polar_marker_legend(task: CreatureTask) -> (&'static str, slint::Color) {
    match task {
        CreatureTask::ClockDuck => ("Door", slint::Color::from_rgb_u8(56, 235, 184)),
        CreatureTask::ClockCrow => ("Exit", slint::Color::from_rgb_u8(56, 235, 184)),
        CreatureTask::Spaceling => ("Target", slint::Color::from_rgb_u8(56, 235, 184)),
        _ => ("Haz", slint::Color::from_rgb_u8(255, 82, 82)),
    }
}

pub(super) fn brain_footer_legend(task: CreatureTask) -> &'static str {
    match task {
        CreatureTask::SpacewarsShip => {
            "Teal + / Orange - · Timeline pins: Thrust (teal) · Swept (gold) · Goal (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::ClockTank => {
            "Teal + / Orange - · Timeline pins: Fire (teal) · Ready (gold) · Damage (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::ClockCrow => {
            "Teal + / Orange - · Timeline pins: Flap (teal) · Flight (gold) · Leg (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::Spaceling => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Knocked (gold) · Leg (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesFalling => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Invuln (gold) · Progress (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesSmb => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Super (gold) · Progress (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesContra => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Weapon (gold) · Leg (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesSmb2 => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Carry (gold) · Leg (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesBubbleBobble => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Bubble (gold) · Zone (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesSmb3 => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Suit (gold) · Zone (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::NesLifeForce => {
            "Teal + / Orange - · Timeline pins: Fire (teal) · Armed (gold) · Zone (blue) · End (pink) · Click track to scrub"
        }
        CreatureTask::ClockDuck => {
            "Teal + / Orange - · Timeline pins: Jump (teal) · Ledge (gold) · Leg (blue) · End (pink) · Click track to scrub"
        }
    }
}

impl Decision {
    pub fn state_badge(&self) -> String {
        let posture = if self.ledge_attached {
            match self.task {
                CreatureTask::ClockDuck => "Ledge",
                CreatureTask::ClockCrow => "Flight",
                CreatureTask::ClockTank => "Ready",
                CreatureTask::Spaceling => "Knocked",
                CreatureTask::SpacewarsShip => "Swept",
                CreatureTask::NesFalling => "Invuln",
                CreatureTask::NesSmb => "Super",
                CreatureTask::NesContra => "Armed",
                CreatureTask::NesSmb2 => "Carry",
                CreatureTask::NesBubbleBobble => "Bubble",
                CreatureTask::NesSmb3 => "Suit",
                CreatureTask::NesLifeForce => "Armed",
            }
        } else if self.grounded {
            if self.task == CreatureTask::SpacewarsShip {
                "Landed"
            } else {
                "Ground"
            }
        } else if matches!(
            self.task,
            CreatureTask::SpacewarsShip | CreatureTask::NesLifeForce
        ) {
            "Flight"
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

        // Overlay non-exit, non-hazard landmarks & pickups (entrance/coin = green
        // diamond, power-up/planet = violet diamond). Exit doors are drawn above
        // the goal arrow below so they remain distinct even right at the arrow tip.
        for obj in &self.objects {
            if matches!(obj.kind, RadarObjectKind::Hazard | RadarObjectKind::Exit) {
                continue;
            }
            let dir = Vec2::new(obj.local_pos.x, -obj.local_pos.y);
            let len = dir.length();
            let clamped = if len > 1.0 { dir / len } else { dir };
            let px = (CENTER + clamped.x * RADIUS).round() as i32;
            let py = (CENTER + clamped.y * RADIUS).round() as i32;
            match obj.kind {
                RadarObjectKind::Entrance => {
                    plot_diamond(pixels, px, py, Rgb8Pixel::new(92, 232, 152));
                }
                RadarObjectKind::Powerup => {
                    plot_diamond(pixels, px, py, Rgb8Pixel::new(212, 130, 255));
                }
                RadarObjectKind::Exit | RadarObjectKind::Hazard => {}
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

        // Overlay exit doors / flagpoles on top of the goal arrow in bright teal
        // matching Clock's open exit portal so close-range doors never hide behind
        // the gold goal vector.
        let exit_color = Rgb8Pixel::new(56, 235, 184);
        let exit_core = Rgb8Pixel::new(212, 255, 244);
        for obj in &self.objects {
            if !matches!(obj.kind, RadarObjectKind::Exit) {
                continue;
            }
            let dir = Vec2::new(obj.local_pos.x, -obj.local_pos.y);
            let len = dir.length();
            let clamped = if len > 1.0 { dir / len } else { dir };
            let px = (CENTER + clamped.x * RADIUS).round() as i32;
            let py = (CENTER + clamped.y * RADIUS).round() as i32;
            plot_exit_marker(pixels, px, py, exit_color, exit_core);
        }

        // Overlay active hazards / enemies on top of the goal vector so threats
        // directly ahead (e.g. SMB1 Goombas/Koopas along +x) remain clearly visible.
        let hazard_color = Rgb8Pixel::new(255, 82, 82);
        let hazard_vel_color = Rgb8Pixel::new(255, 148, 102);
        for obj in &self.objects {
            if !matches!(obj.kind, RadarObjectKind::Hazard) {
                continue;
            }
            let dir = Vec2::new(obj.local_pos.x, -obj.local_pos.y);
            let len = dir.length();
            let clamped = if len > 1.0 { dir / len } else { dir };
            let pos = Vec2::new(CENTER + clamped.x * RADIUS, CENTER + clamped.y * RADIUS);
            let rel_vel = Vec2::new(obj.local_vel.x, -obj.local_vel.y);
            if rel_vel.length() > 0.04 {
                let tick = (rel_vel * 10.0).clamp_length(14.0);
                thin_line_colored(pixels, pos, pos + tick, hazard_vel_color);
            }
            plot_dot(
                pixels,
                pos.x.round() as i32,
                pos.y.round() as i32,
                2,
                hazard_color,
            );
        }

        // Actor center dot.
        let actor = Rgb8Pixel::new(238, 249, 250);
        plot_dot(pixels, CENTER as i32, CENTER as i32, 2, actor);
        Image::from_rgb8(buffer)
    }
}

/// Computes signed single-tick causal attribution `raw - ablated` across the 7
/// sensory pathways plus carried leaky-recurrent memory (index 7).
pub(super) fn compute_single_tick_attribution(
    genome: &C3Genome,
    observation: &CreatureObservation,
    prev_state: &C3State,
    lesion: C3Lesion,
    raw: [f32; MAX_ACTIONS],
    action_count: usize,
) -> Result<[[f32; MAX_ACTIONS]; 8], String> {
    let mut out = [[0.0_f32; MAX_ACTIONS]; 8];
    let mut scratch = CreatureObservation::default();
    let zero_state = C3State::default();
    let count = action_count.min(MAX_ACTIONS);
    for (idx, dst) in out.iter_mut().enumerate() {
        let (ablated, _) = if idx == 7 {
            // Memory: isolate carried state `prev_state` entering this tick.
            genome
                .infer_actions_with_lesioned_state(observation, &zero_state, lesion)
                .map_err(|e| e.to_string())?
        } else {
            scratch.clone_from(observation);
            match idx {
                // Rays
                0 => scratch.geometry.rays.fill([0.0; 4]),
                // Body (dynamic motion, grounded, energy, remaining_time, organism-specific body/weapon state; preserve static constants)
                1 => {
                    scratch.self_goal[2..11].fill(0.0);
                    scratch.self_goal[13..17].fill(0.0);
                    scratch.self_goal[18] = 0.0;
                    scratch.self_goal[19] = 1.0;
                    scratch.crow_extras[..4].fill(0.0);
                    scratch.tank_extras[..5].fill(0.0);
                    scratch.tank_extras[6..10].fill(0.0);
                    scratch.spaceling_extras[..4].fill(0.0);
                    scratch.spaceling_extras[6..9].fill(0.0);
                    scratch.ship_extras[2..9].fill(0.0);
                    scratch.ship_extras[11] = 0.0;
                    scratch.contra_extras[..10].fill(0.0);
                    scratch.contra_extras[11] = 0.0;
                    scratch.smb2_extras[..10].fill(0.0);
                    scratch.smb2_extras[12..14].fill(0.0);
                    scratch.bb_extras[..12].fill(0.0);
                    scratch.bb_extras[13..17].fill(0.0);
                    scratch.smb3_extras[..14].fill(0.0);
                    scratch.smb3_extras[16] = 0.0;
                    scratch.lf_extras[..13].fill(0.0);
                    scratch.lf_extras[15..18].fill(0.0);
                }
                // Cells (solid + spatial hazard channels)
                2 => {
                    scratch.geometry.cells.fill([0.0; 2]);
                    scratch.geometry.hazard_cells.clear();
                }
                // Goal (target vector + organism-specific executive orders & fire targets)
                3 => {
                    scratch.self_goal[..2].fill(0.0);
                    scratch.crow_extras[4..10].fill(0.0);
                    scratch.tank_extras[5] = 0.0;
                    scratch.tank_extras[10..12].fill(0.0);
                    scratch.spaceling_extras[4..6].fill(0.0);
                    scratch.spaceling_extras[9] = 0.0;
                    scratch.ship_extras[..2].fill(0.0);
                    scratch.ship_extras[12..20].fill(0.0);
                    scratch.contra_extras[10] = 0.0;
                    scratch.smb2_extras[10..12].fill(0.0);
                    scratch.bb_extras[12] = 0.0;
                    scratch.smb3_extras[14..16].fill(0.0);
                    scratch.lf_extras[13..15].fill(0.0);
                    if genome.binding().senses == engine_common::brain_controls::LIFE_FORCE_SENSES {
                        // Mask Life Force's synthetic boss weakpoint (`ClockExit`) object row
                        // consistently with `C3Lesion::NoGoal` while keeping physical hazards.
                        let exit_col = ObjectKind::ClockExit as usize;
                        for row in &mut scratch.objects {
                            if row[0] > 0.5 && row[exit_col] > 0.5 {
                                *row = [0.0; CREATURE_OBJECT_WIDTH];
                            }
                        }
                    }
                }
                // Objects
                4 => scratch.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
                // Prev controls (4 base channels + ship cannon/laser previous outputs)
                5 => {
                    scratch.self_goal[27..31].fill(0.0);
                    scratch.ship_extras[9..11].fill(0.0);
                }
                // Nearest surface
                _ => scratch.geometry.nearest = [0.0; 6],
            }
            genome
                .infer_actions_with_lesioned_state(&scratch, prev_state, lesion)
                .map_err(|e| e.to_string())?
        };
        for a in 0..count {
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
    let hazard = code / 25;
    let rem = code % 25;
    let sampled = rem / 5;
    let overlap = rem % 5;
    let line = if grid { 22 } else { 0 };
    Rgb8Pixel::new(
        (11 + sampled * 9 + line).saturating_add(hazard * 48),
        (28 + sampled * 32 + overlap * 13 + line).saturating_add(hazard * 10),
        (40 + sampled * 26 + overlap * 18 + line).saturating_sub(hazard * 8),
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

/// Bold 3 px-wide Swiss-cross marker across 7×7 px so the teal exit/door
/// indicator survives Slint's software downscaling even at 800×480.
fn plot_exit_marker(pixels: &mut [Rgb8Pixel], cx: i32, cy: i32, color: Rgb8Pixel, core: Rgb8Pixel) {
    for dy in -3..=3_i32 {
        for dx in -3..=3_i32 {
            if dx.abs() <= 1 || dy.abs() <= 1 {
                set_pixel(pixels, cx + dx, cy + dy, color);
            }
        }
    }
    set_pixel(pixels, cx, cy, core);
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

fn thin_line_colored(pixels: &mut [Rgb8Pixel], from: Vec2, to: Vec2, color: Rgb8Pixel) {
    let delta = to - from;
    let steps = delta.x.abs().max(delta.y.abs()).ceil().max(1.) as usize;
    for i in 0..=steps {
        let point = from + delta * (i as f32 / steps as f32);
        set_pixel(
            pixels,
            point.x.round() as i32,
            point.y.round() as i32,
            color,
        );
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
            assert_eq!(decision.action_count, 4);
            assert_eq!(&decision.outputs[..4], &actions);
            assert!(decision.attribution.is_some());
            assert_eq!(decision.attribution_for_action(0).unwrap().len(), 8);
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
    fn polar_image_plots_active_nes_hazards_on_radar() {
        use engine_agent::creature_task::{CreatureCase, EpisodeDriver};
        use engine_agent::nes_training::NesFallingCase;
        use engine_common::NesFallingCoursePattern;

        let case = CreatureCase::NesFalling(NesFallingCase::seeded(
            7,
            NesFallingCoursePattern::FallingSurvive,
            false,
        ));
        let mut episode = CreatureEpisode::new(case, EpisodeDriver::Scripted).unwrap();
        let sensor = episode.shared_sensor().unwrap();
        let genome = C3Genome::random(3, 0);
        let mut state = C3State::default();
        let hazard_rgb = Rgb8Pixel::new(255, 82, 82);
        let mut saw_hazard_pixels = false;

        for _ in 0..180 {
            let tick = episode.progress().tick;
            if tick.is_multiple_of(u64::from(DECISION_TICKS)) && episode.controls_active() {
                let decision = Decision::read(
                    &episode,
                    &sensor,
                    &genome,
                    &mut state,
                    C3Lesion::None,
                    tick,
                    false,
                    false,
                )
                .unwrap();
                let image = decision.polar_image().to_rgb8().unwrap();
                if image.as_slice().contains(&hazard_rgb) {
                    saw_hazard_pixels = true;
                    break;
                }
            }
            if episode.step(Default::default()).outcome.is_some() {
                break;
            }
        }
        assert!(
            saw_hazard_pixels,
            "active NES hazards must be plotted as red markers on the Polar senses view"
        );
    }

    #[test]
    fn bubble_bobble_decision_channels_and_bb_extras_attribution_work() {
        use engine_common::brain_controls::BrainBinding;
        use engine_rapier::world::polar::policy::CreatureObservation;

        assert_eq!(
            channel_names(CreatureTask::NesBubbleBobble),
            &["Move", "Jump", "Bubble"]
        );
        assert_eq!(
            channel_status(CreatureTask::NesBubbleBobble, 0, -1.0, false),
            "Left"
        );
        assert_eq!(
            channel_status(CreatureTask::NesBubbleBobble, 1, 1.0, true),
            "Tap!"
        );
        assert_eq!(
            channel_status(CreatureTask::NesBubbleBobble, 1, 1.0, false),
            "Bounce"
        );
        assert_eq!(
            channel_status(CreatureTask::NesBubbleBobble, 2, 1.0, true),
            "Blow!"
        );
        assert!(channel_lit(CreatureTask::NesBubbleBobble, 2, 1.0));
        assert!(!channel_lit(CreatureTask::NesBubbleBobble, 1, 1.0));
        assert!(brain_footer_legend(CreatureTask::NesBubbleBobble).contains("Bubble"));

        let genome = C3Genome::random_for_binding(77, 0, BrainBinding::bubble_bobble());
        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(1);
        ram[0x0012] = 1;
        ram[0x002e] = 3;
        ram[0x0042] = 3;
        ram[0x0200] = 192;
        ram[0x0203] = 48;
        ram[0x0208] = 192;
        ram[0x020b] = 180;
        let adapter = engine_agent::nes_training::BubbleBobbleAdapter::new(
            engine_common::NesBubbleBobbleCoursePattern::BbFullRun,
            1,
        );
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(
                &ram,
                0,
                10,
                engine_common::brain_controls::BubbleBobbleControls::default(),
                &mut obs,
            )
            .unwrap();
        obs.bb_extras[12] = 1.0; // Goal: pop/pickup flag
        obs.bb_extras[14] = 1.0; // Body: partner_alive
        obs.bb_extras[15] = 0.6; // Body: partner_dx
        let state = C3State::default();
        let (raw, count) = genome
            .infer_actions_with_lesioned_state(&obs, &state, C3Lesion::None)
            .unwrap();
        assert_eq!(count, 3);
        let attr =
            compute_single_tick_attribution(&genome, &obs, &state, C3Lesion::None, raw, count)
                .unwrap();
        let body_delta: f32 = attr[1][..3].iter().map(|v| v.abs()).sum();
        let goal_delta: f32 = attr[3][..3].iter().map(|v| v.abs()).sum();
        assert!(
            body_delta > 1e-4,
            "Body attribution must detect bb_extras partner features (got {body_delta})"
        );
        assert!(
            goal_delta > 1e-4,
            "Goal attribution must detect bb_extras[12] (got {goal_delta})"
        );
    }

    #[test]
    fn smb3_decision_channels_and_smb3_extras_attribution_work() {
        use engine_common::brain_controls::BrainBinding;
        use engine_rapier::world::polar::policy::CreatureObservation;

        assert_eq!(
            channel_names(CreatureTask::NesSmb3),
            &["Move X", "Move Y", "Jump", "Run/B"]
        );
        assert_eq!(
            channel_status(CreatureTask::NesSmb3, 0, -1.0, false),
            "Left"
        );
        assert_eq!(channel_status(CreatureTask::NesSmb3, 1, 1.0, false), "Up");
        assert_eq!(
            channel_status(CreatureTask::NesSmb3, 1, -1.0, false),
            "Down"
        );
        assert_eq!(channel_status(CreatureTask::NesSmb3, 2, 1.0, true), "Tap!");
        assert_eq!(channel_status(CreatureTask::NesSmb3, 2, 1.0, false), "Jump");
        assert_eq!(channel_status(CreatureTask::NesSmb3, 3, 1.0, true), "Whip!");
        assert_eq!(
            channel_status(CreatureTask::NesSmb3, 3, 1.0, false),
            "Run/B"
        );
        assert!(channel_lit(CreatureTask::NesSmb3, 3, 1.0));
        assert!(!channel_lit(CreatureTask::NesSmb3, 2, 1.0));
        assert!(brain_footer_legend(CreatureTask::NesSmb3).contains("Suit"));

        let genome = C3Genome::random_for_binding(91, 0, BrainBinding::smb3());
        let mut obs = CreatureObservation::default();
        obs.geometry.cells = vec![[0.0; 2]; 1472];
        obs.geometry.rays = vec![[0.0; 4]; 128];
        obs.smb3_extras[0] = 0.5; // Body: power_level (Leaf/Raccoon)
        obs.smb3_extras[3] = 0.85; // Body: p_meter
        obs.smb3_extras[14] = 1.0; // Goal: boss_active
        obs.smb3_extras[15] = 0.67; // Goal: boss_hp_fraction
        obs.smb3_extras[16] = 1.0; // Body: facing_x
        let state = C3State::default();
        let (raw, count) = genome
            .infer_actions_with_lesioned_state(&obs, &state, C3Lesion::None)
            .unwrap();
        assert_eq!(count, 4);
        let attr =
            compute_single_tick_attribution(&genome, &obs, &state, C3Lesion::None, raw, count)
                .unwrap();
        let body_delta: f32 = attr[1][..4].iter().map(|v| v.abs()).sum();
        let goal_delta: f32 = attr[3][..4].iter().map(|v| v.abs()).sum();
        assert!(
            body_delta > 1e-4,
            "Body attribution must detect smb3_extras body features (got {body_delta})"
        );
        assert!(
            goal_delta > 1e-4,
            "Goal attribution must detect smb3_extras boss features (got {goal_delta})"
        );
    }

    #[test]
    fn life_force_decision_channels_and_lf_extras_attribution_work() {
        use engine_common::brain_controls::BrainBinding;
        use engine_rapier::world::polar::policy::CreatureObservation;

        assert_eq!(
            channel_names(CreatureTask::NesLifeForce),
            &["Move X", "Move Y", "Fire", "Power"]
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 0, -1.0, false),
            "Left"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 1, 1.0, false),
            "Up"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 1, -1.0, false),
            "Down"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 2, 1.0, true),
            "Tap!"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 2, 1.0, false),
            "Fire"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 3, 1.0, true),
            "Buy!"
        );
        assert_eq!(
            channel_status(CreatureTask::NesLifeForce, 3, 1.0, false),
            "Held"
        );
        assert!(channel_lit(CreatureTask::NesLifeForce, 3, 1.0));
        assert!(!channel_lit(CreatureTask::NesLifeForce, 2, 1.0));
        assert!(brain_footer_legend(CreatureTask::NesLifeForce).contains("Armed"));

        let genome = C3Genome::random_for_binding(97, 0, BrainBinding::life_force());
        let mut obs = CreatureObservation::default();
        obs.geometry.cells = vec![[0.0; 2]; 1472];
        obs.geometry.rays = vec![[0.0; 4]; 128];
        obs.lf_extras[0] = 1.0; // Body: vertical stage
        obs.lf_extras[5] = 1.0; // Body: power_available
        obs.lf_extras[8] = 1.0; // Body: weapon_ripple
        obs.lf_extras[13] = 1.0; // Goal: boss_active
        obs.lf_extras[14] = 0.75; // Goal: boss_hp_fraction
        obs.lf_extras[15] = 1.0; // Body: partner_alive
        let state = C3State::default();
        let (raw, count) = genome
            .infer_actions_with_lesioned_state(&obs, &state, C3Lesion::None)
            .unwrap();
        assert_eq!(count, 4);
        let attr =
            compute_single_tick_attribution(&genome, &obs, &state, C3Lesion::None, raw, count)
                .unwrap();
        let body_delta: f32 = attr[1][..4].iter().map(|v| v.abs()).sum();
        let goal_delta: f32 = attr[3][..4].iter().map(|v| v.abs()).sum();
        assert!(
            body_delta > 1e-4,
            "Body attribution must detect lf_extras body/weapon/partner features (got {body_delta})"
        );
        assert!(
            goal_delta > 1e-4,
            "Goal attribution must detect lf_extras boss features (got {goal_delta})"
        );

        // N5: Goal attribution must also detect Life Force's synthetic `ClockExit` boss weakpoint
        // row in `objects` while leaving independent physical hazards untouched.
        let mut marker_obs = CreatureObservation::default();
        marker_obs.geometry.cells = vec![[0.0; 2]; 1472];
        marker_obs.geometry.rays = vec![[0.0; 4]; 128];
        let exit_col = ObjectKind::ClockExit as usize;
        marker_obs.objects[0][0] = 1.0;
        marker_obs.objects[0][exit_col] = 1.0;
        marker_obs.objects[0][exit_col + 1] = 0.3;
        let (raw_m, count_m) = genome
            .infer_actions_with_lesioned_state(&marker_obs, &state, C3Lesion::None)
            .unwrap();
        let attr_m = compute_single_tick_attribution(
            &genome,
            &marker_obs,
            &state,
            C3Lesion::None,
            raw_m,
            count_m,
        )
        .unwrap();
        let marker_goal_delta: f32 = attr_m[3][..4].iter().map(|v| v.abs()).sum();
        assert!(
            marker_goal_delta > 1e-4,
            "N5: Goal attribution must detect Life Force synthetic ClockExit row (got {marker_goal_delta})"
        );
    }

    #[test]
    fn polar_image_colors_spatial_hazard_cells_without_object_markers() {
        let make_decision = |cells: Vec<u8>| Decision {
            task: CreatureTask::NesContra,
            tick: 0,
            action_count: 4,
            outputs: [0.0; MAX_ACTIONS],
            prev_state: C3State::default(),
            hidden: [0.0; RECURRENT_UNITS],
            gate: [0.0; RECURRENT_UNITS],
            action: CreatureAction::Creature(CreatureControls::default()),
            applied: CreatureControls::default(),
            jump_rising: false,
            fire_rising: false,
            grounded: true,
            ledge_attached: false,
            waypoints: 0,
            velocity: Vec2::ZERO,
            contributions: [[0.0; RECURRENT_UNITS]; MAX_ACTIONS],
            biases: [0.0; MAX_ACTIONS],
            attribution: None,
            cells: cells.into_boxed_slice(),
            ray_hits: [0; RAY_COUNT],
            objects: Vec::new(),
            goal: Vec2::ZERO,
        };
        let target_cell = 16 * SECTORS;
        let clean = make_decision(vec![0_u8; 1472]);
        let mut haz_cells = vec![0_u8; 1472];
        // Full spatial hazard coverage, zero solid, zero object markers.
        haz_cells[target_cell] = 4 * 25;
        let haz = make_decision(haz_cells);

        let px_idx = map_pixels()
            .iter()
            .position(|sample| matches!(sample, Some((idx, _)) if usize::from(*idx) == target_cell))
            .expect("target polar cell must map to at least one radar pixel");
        let clean_buf = clean.polar_image().to_rgb8().expect("clean rgb8 image");
        let haz_buf = haz.polar_image().to_rgb8().expect("hazard rgb8 image");
        let p_clean = clean_buf.as_slice()[px_idx];
        let p_haz = haz_buf.as_slice()[px_idx];
        assert!(
            p_haz.r > p_clean.r.saturating_add(120),
            "spatial hazard cell must strongly tint radar red even with zero object markers: clean={p_clean:?} haz={p_haz:?}"
        );
    }

    #[test]
    fn polar_image_draws_teal_exit_door_above_overlapping_goal_arrow() {
        assert_eq!(polar_marker_legend(CreatureTask::ClockDuck).0, "Door");
        assert_eq!(polar_marker_legend(CreatureTask::ClockCrow).0, "Exit");
        assert_eq!(polar_marker_legend(CreatureTask::Spaceling).0, "Target");
        assert_eq!(polar_marker_legend(CreatureTask::ClockTank).0, "Haz");
        assert_eq!(polar_marker_legend(CreatureTask::SpacewarsShip).0, "Haz");
        assert_eq!(polar_marker_legend(CreatureTask::NesSmb).0, "Haz");

        let make_decision = |pos: Vec2, with_exit: bool| Decision {
            task: CreatureTask::ClockDuck,
            tick: 0,
            action_count: 4,
            outputs: [0.0; MAX_ACTIONS],
            prev_state: C3State::default(),
            hidden: [0.0; RECURRENT_UNITS],
            gate: [0.0; RECURRENT_UNITS],
            action: CreatureAction::Creature(CreatureControls::default()),
            applied: CreatureControls::default(),
            jump_rising: false,
            fire_rising: false,
            grounded: true,
            ledge_attached: false,
            waypoints: 1,
            velocity: Vec2::ZERO,
            contributions: [[0.0; RECURRENT_UNITS]; MAX_ACTIONS],
            biases: [0.0; MAX_ACTIONS],
            attribution: None,
            cells: vec![0_u8; 1472].into_boxed_slice(),
            ray_hits: [0; RAY_COUNT],
            objects: if with_exit {
                vec![RadarObject {
                    kind: RadarObjectKind::Exit,
                    local_pos: pos,
                    local_vel: Vec2::ZERO,
                }]
            } else {
                Vec::new()
            },
            goal: pos,
        };
        let teal = Rgb8Pixel::new(56, 235, 184);
        let core = Rgb8Pixel::new(212, 255, 244);

        // Verify both full-resolution visibility AND survival under nearest-neighbor
        // downscaling across 800×480 (~76 px radar) and 1280×720 (~134 px radar)
        // for neighboring close-range exit positions.
        for dx_px in 0..4_i32 {
            for dy_px in 0..4_i32 {
                let pos = Vec2::new(0.08 + dx_px as f32 / RADIUS, 0.06 + dy_px as f32 / RADIUS);
                let with_exit = make_decision(pos, true).polar_image().to_rgb8().unwrap();
                let without_exit = make_decision(pos, false).polar_image().to_rgb8().unwrap();
                let teal_count = with_exit.as_slice().iter().filter(|&&p| p == teal).count();
                assert!(
                    teal_count >= 24 && with_exit.as_slice().contains(&core),
                    "source marker missing at offset ({dx_px},{dy_px}): teal_count={teal_count}"
                );
                for dst_side in [76_usize, 112_usize, 134_usize] {
                    let mut visible_teal = 0usize;
                    for sy in 0..dst_side {
                        let src_y = (sy * SIDE) / dst_side;
                        for sx in 0..dst_side {
                            let src_x = (sx * SIDE) / dst_side;
                            let idx = src_y * SIDE + src_x;
                            let p = with_exit.as_slice()[idx];
                            if (p == teal || p == core) && without_exit.as_slice()[idx] != p {
                                visible_teal += 1;
                            }
                        }
                    }
                    assert!(
                        visible_teal >= 1,
                        "teal exit marker vanished at {dst_side}px downscale for offset ({dx_px},{dy_px})"
                    );
                }
            }
        }
    }
}
