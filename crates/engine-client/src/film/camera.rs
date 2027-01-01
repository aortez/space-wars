//! Purely visual, deterministic 60 Hz stage-film camera controller.
//!
//! Drives cuts, smooth cubic-in-out pan/zoom transitions, and continuous
//! actor/target follow framing for headless `--film` and `--stage-session`
//! rendering without modifying scenario physics, actor movement, or world scale.

use engine_common::{Camera2, RenderPoint};
use spacewars_control::{
    DirectorTarget, STAGE_CAMERA_DEFAULT_FOCUS_ZOOM, STAGE_CAMERA_MAX_ZOOM, STAGE_CAMERA_MIN_ZOOM,
    SceneState, StageCameraMode, StageSessionCameraSummary, actor_id_matches,
};

use crate::render::Viewport;
use engine_client::film_media::audio::seconds_to_sim_ticks;

/// Per-tick exponential chase gain (60 Hz) once an initial ease into `Follow`
/// completes, smoothing high-frequency physics jitters (like hops) into a
/// steady cinema pan.
const FOLLOW_SMOOTH_ALPHA: f64 = 0.18;

/// Per-pane starting framing captured when a camera ease begins so multi-pane
/// scenarios (such as split-screen Spacewars) transition each pane smoothly
/// from its own on-screen camera without snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneCameraStart {
    pub(crate) center: [f64; 2],
    pub(crate) zoom: f64,
}

/// Immutable visual camera transform applied when rendering a single frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StageCameraTransform {
    pub(crate) mode: StageCameraMode,
    /// Per-pane departure framings captured at ease start (indexed by player
    /// pane index).
    pub(crate) pane_starts: Vec<PaneCameraStart>,
    /// Active smoothstep progress `0.0..=1.0`, or `None` once an ease has
    /// finished (steady `Focus` or post-ease `Follow` tracking).
    pub(crate) ease_progress: Option<f64>,
    /// World center used either as ease destination (`Focus`/`Follow` while
    /// easing) or steady/tracked center once easing finishes.
    pub(crate) center: [f64; 2],
    /// Zoom factor (`1.0..=4.0`) used as ease destination or steady zoom.
    pub(crate) zoom: f64,
    /// When `true` (Clock bounded room), clamp zoomed center inside the base
    /// camera rectangle so no empty void appears past the stage frame.
    pub(crate) clamp_to_base_bounds: bool,
}

impl StageCameraTransform {
    /// Applies this visual stage camera framing onto player pane `pane_index`'s
    /// native `base_camera` for a pane of size `pane`.
    pub(crate) fn apply(&self, pane_index: usize, base_camera: Camera2, pane: Viewport) -> Camera2 {
        if !base_camera.height.is_finite() || base_camera.height <= 1e-3 {
            return base_camera;
        }
        let start = self
            .pane_starts
            .get(pane_index)
            .copied()
            .unwrap_or(PaneCameraStart {
                center: [
                    f64::from(base_camera.center.x),
                    f64::from(base_camera.center.y),
                ],
                zoom: f64::from(STAGE_CAMERA_MIN_ZOOM),
            });

        let (raw_x, raw_y, eff_zoom) = match self.mode {
            StageCameraMode::Wide => {
                let Some(u) = self.ease_progress else {
                    return base_camera;
                };
                let u = u.clamp(0.0, 1.0);
                let x = lerp_f64(start.center[0], f64::from(base_camera.center.x), u);
                let y = lerp_f64(start.center[1], f64::from(base_camera.center.y), u);
                let z = lerp_f64(start.zoom, f64::from(STAGE_CAMERA_MIN_ZOOM), u);
                (x, y, z)
            }
            StageCameraMode::Focus | StageCameraMode::Follow => {
                if let Some(u) = self.ease_progress {
                    let u = u.clamp(0.0, 1.0);
                    let x = lerp_f64(start.center[0], self.center[0], u);
                    let y = lerp_f64(start.center[1], self.center[1], u);
                    let z = lerp_f64(start.zoom, self.zoom, u);
                    (x, y, z)
                } else {
                    (self.center[0], self.center[1], self.zoom)
                }
            }
        };

        let eff_zoom = eff_zoom.clamp(
            f64::from(STAGE_CAMERA_MIN_ZOOM),
            f64::from(STAGE_CAMERA_MAX_ZOOM),
        );
        let zoomed_height = (f64::from(base_camera.height) / eff_zoom).max(1e-3);
        let mut cx = if raw_x.is_finite() {
            raw_x
        } else {
            f64::from(base_camera.center.x)
        };
        let mut cy = if raw_y.is_finite() {
            raw_y
        } else {
            f64::from(base_camera.center.y)
        };

        if self.clamp_to_base_bounds {
            [cx, cy] = clamp_center_to_stage_f64([cx, cy], eff_zoom, base_camera, pane);
        }

        Camera2 {
            center: RenderPoint::new(clamp_finite_f32(cx), clamp_finite_f32(cy)),
            height: clamp_finite_f32(zoomed_height).max(1e-3),
            rotation: base_camera.rotation,
        }
    }
}

/// Stateful deterministic 60 Hz camera controller owned by `StageWorld`.
#[derive(Debug, Clone)]
pub(crate) struct StageCameraController {
    mode: StageCameraMode,
    follow_target: Option<DirectorTarget>,
    offset: [f64; 2],
    pane_starts: Vec<PaneCameraStart>,
    goal_center: [f64; 2],
    goal_zoom: f64,
    current_center: [f64; 2],
    current_zoom: f64,
    ease_u: f64,
    ease_start_tick: u64,
    ease_duration_ticks: u64,
    target_found: Option<bool>,
    clamp_to_base_bounds: bool,
    primary_base_camera: Camera2,
    primary_viewport: Viewport,
}

impl StageCameraController {
    pub(crate) fn new(
        primary_base_camera: Camera2,
        primary_viewport: Viewport,
        clamp_to_base_bounds: bool,
    ) -> Self {
        let base_center = [
            f64::from(primary_base_camera.center.x),
            f64::from(primary_base_camera.center.y),
        ];
        Self {
            mode: StageCameraMode::Wide,
            follow_target: None,
            offset: [0.0, 0.0],
            pane_starts: Vec::new(),
            goal_center: base_center,
            goal_zoom: f64::from(STAGE_CAMERA_MIN_ZOOM),
            current_center: base_center,
            current_zoom: f64::from(STAGE_CAMERA_MIN_ZOOM),
            ease_u: 1.0,
            ease_start_tick: 0,
            ease_duration_ticks: 0,
            target_found: None,
            clamp_to_base_bounds,
            primary_base_camera,
            primary_viewport,
        }
    }

    /// Returns `true` when resting cleanly at native `Wide` framing with no
    /// active override or transition.
    pub(crate) fn is_resting_wide(&self) -> bool {
        self.mode == StageCameraMode::Wide && self.ease_duration_ticks == 0
    }

    /// Returns the active visual transform, or `None` when native framing applies.
    pub(crate) fn active_transform(&self) -> Option<StageCameraTransform> {
        if self.is_resting_wide() {
            return None;
        }
        let easing = self.ease_duration_ticks > 0;
        Some(StageCameraTransform {
            mode: self.mode,
            pane_starts: if easing {
                self.pane_starts.clone()
            } else {
                Vec::new()
            },
            ease_progress: easing.then_some(self.ease_u),
            center: if easing {
                self.goal_center
            } else {
                self.current_center
            },
            zoom: if easing {
                self.goal_zoom
            } else {
                self.current_zoom
            },
            clamp_to_base_bounds: self.clamp_to_base_bounds,
        })
    }

    /// Compact director readout for the primary stage pane (pane 0), omitted
    /// while resting in `Wide` mode. Uses the live pane-0 base camera so moving
    /// cameras always agree with the rendered frame.
    pub(crate) fn summary(
        &self,
        sim_tick: u64,
        live_primary_base: Camera2,
        live_primary_pane: Viewport,
    ) -> Option<StageSessionCameraSummary> {
        let transform = self.active_transform()?;
        let effective = transform.apply(0, live_primary_base, live_primary_pane);
        let zoom = if effective.height > 1e-3 && live_primary_base.height.is_finite() {
            (f64::from(live_primary_base.height) / f64::from(effective.height)).clamp(
                f64::from(STAGE_CAMERA_MIN_ZOOM),
                f64::from(STAGE_CAMERA_MAX_ZOOM),
            )
        } else {
            self.current_zoom
        };
        let easing = self.ease_duration_ticks > 0
            && sim_tick
                < self
                    .ease_start_tick
                    .saturating_add(self.ease_duration_ticks);
        Some(StageSessionCameraSummary {
            mode: self.mode,
            zoom: round_2(zoom),
            center: [
                round_1(f64::from(effective.center.x)),
                round_1(f64::from(effective.center.y)),
            ],
            easing,
            target_found: self.target_found,
        })
    }

    /// Installs a new camera cut, pan, zoom, or follow goal at `sim_tick`.
    /// `live_panes` contains each player pane's live `(base_camera, viewport)`
    /// in pane order (at least pane 0).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_beat(
        &mut self,
        mode: Option<StageCameraMode>,
        target: Option<&DirectorTarget>,
        zoom: Option<f32>,
        offset: Option<[f32; 2]>,
        ease_seconds: f32,
        sim_tick: u64,
        scene: &SceneState,
        live_panes: &[(Camera2, Viewport)],
    ) -> Result<(), String> {
        let (primary_base, primary_pane) = live_panes
            .first()
            .copied()
            .unwrap_or((self.primary_base_camera, self.primary_viewport));
        self.primary_base_camera = primary_base;
        self.primary_viewport = primary_pane;

        let resolved_mode =
            StageCameraMode::resolve(mode, target.is_some(), zoom.is_some(), offset.is_some());

        // Calling `wide` while already resting at native `wide` framing is a
        // pure no-op so neither pane ever starts a spurious transition.
        if resolved_mode == StageCameraMode::Wide && self.is_resting_wide() {
            return Ok(());
        }

        // Snapshot EVERY player pane's current effective on-screen camera so
        // interrupting an ease or starting a transition from resting wide moves
        // each pane cleanly from its exact current framing with zero same-tick
        // jump.
        let active_now = self.active_transform();
        let pane_starts: Vec<PaneCameraStart> = if live_panes.is_empty() {
            vec![snapshot_pane_start(
                0,
                primary_base,
                primary_pane,
                active_now.as_ref(),
            )]
        } else {
            live_panes
                .iter()
                .enumerate()
                .map(|(idx, &(base, pane))| {
                    snapshot_pane_start(idx, base, pane, active_now.as_ref())
                })
                .collect()
        };
        let primary_start = pane_starts[0];

        let offset_f64 = offset.map_or([0.0, 0.0], |[dx, dy]| [f64::from(dx), f64::from(dy)]);
        let ease_ticks = if ease_seconds <= 0.0 {
            0
        } else {
            seconds_to_sim_ticks(ease_seconds)
        };

        match resolved_mode {
            StageCameraMode::Wide => {
                self.mode = StageCameraMode::Wide;
                self.follow_target = None;
                self.offset = [0.0, 0.0];
                self.goal_center = [
                    f64::from(primary_base.center.x),
                    f64::from(primary_base.center.y),
                ];
                self.goal_zoom = f64::from(STAGE_CAMERA_MIN_ZOOM);
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = None;
                if ease_ticks == 0 {
                    self.pane_starts.clear();
                    self.ease_u = 1.0;
                    self.current_center = self.goal_center;
                    self.current_zoom = f64::from(STAGE_CAMERA_MIN_ZOOM);
                } else {
                    self.pane_starts = pane_starts;
                    self.ease_u = 0.0;
                    self.current_center = primary_start.center;
                    self.current_zoom = primary_start.zoom;
                }
                Ok(())
            }
            StageCameraMode::Focus => {
                let (raw_goal, found) = match target {
                    Some(t) => match resolve_camera_target(t, scene, primary_base) {
                        Some(pos) => ([pos[0] + offset_f64[0], pos[1] + offset_f64[1]], Some(true)),
                        None => {
                            return Err(format!(
                                "camera focus target {} not found in current scene",
                                t.format_compact()
                            ));
                        }
                    },
                    None => (
                        [
                            f64::from(primary_base.center.x) + offset_f64[0],
                            f64::from(primary_base.center.y) + offset_f64[1],
                        ],
                        None,
                    ),
                };
                let goal_zoom = f64::from(zoom.unwrap_or(if target.is_some() {
                    STAGE_CAMERA_DEFAULT_FOCUS_ZOOM
                } else {
                    STAGE_CAMERA_MIN_ZOOM
                }))
                .clamp(
                    f64::from(STAGE_CAMERA_MIN_ZOOM),
                    f64::from(STAGE_CAMERA_MAX_ZOOM),
                );
                let goal_center = if self.clamp_to_base_bounds {
                    clamp_center_to_stage_f64(raw_goal, goal_zoom, primary_base, primary_pane)
                } else {
                    raw_goal
                };

                self.mode = StageCameraMode::Focus;
                self.follow_target = None;
                self.offset = offset_f64;
                self.goal_center = goal_center;
                self.goal_zoom = goal_zoom;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = found;
                if ease_ticks == 0 {
                    self.pane_starts.clear();
                    self.ease_u = 1.0;
                    self.current_center = goal_center;
                    self.current_zoom = goal_zoom;
                } else {
                    self.pane_starts = pane_starts;
                    self.ease_u = 0.0;
                    self.current_center = primary_start.center;
                    self.current_zoom = primary_start.zoom;
                }
                Ok(())
            }
            StageCameraMode::Follow => {
                let Some(t) = target else {
                    return Err("camera mode \"follow\" requires `target`".into());
                };
                let (raw_goal, found) = match resolve_camera_target(t, scene, primary_base) {
                    Some(pos) => ([pos[0] + offset_f64[0], pos[1] + offset_f64[1]], true),
                    None => (
                        [
                            f64::from(primary_base.center.x) + offset_f64[0],
                            f64::from(primary_base.center.y) + offset_f64[1],
                        ],
                        false,
                    ),
                };
                let goal_zoom = f64::from(zoom.unwrap_or(STAGE_CAMERA_DEFAULT_FOCUS_ZOOM)).clamp(
                    f64::from(STAGE_CAMERA_MIN_ZOOM),
                    f64::from(STAGE_CAMERA_MAX_ZOOM),
                );
                let goal_center = if self.clamp_to_base_bounds {
                    clamp_center_to_stage_f64(raw_goal, goal_zoom, primary_base, primary_pane)
                } else {
                    raw_goal
                };

                self.mode = StageCameraMode::Follow;
                self.follow_target = Some(t.clone());
                self.offset = offset_f64;
                self.goal_center = goal_center;
                self.goal_zoom = goal_zoom;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = Some(found);
                if ease_ticks == 0 {
                    self.pane_starts.clear();
                    self.ease_u = 1.0;
                    self.current_center = goal_center;
                    self.current_zoom = goal_zoom;
                } else {
                    self.pane_starts = pane_starts;
                    self.ease_u = 0.0;
                    self.current_center = primary_start.center;
                    self.current_zoom = primary_start.zoom;
                }
                Ok(())
            }
        }
    }

    /// Advances active camera easing and follow tracking by one 60 Hz tick.
    pub(crate) fn step_tick(&mut self, sim_tick: u64, scene: &SceneState) {
        if self.is_resting_wide() {
            return;
        }

        if self.mode == StageCameraMode::Follow
            && let Some(target) = self.follow_target.as_ref()
        {
            if let Some(pos) = resolve_camera_target(target, scene, self.primary_base_camera) {
                let raw = [pos[0] + self.offset[0], pos[1] + self.offset[1]];
                self.goal_center = if self.clamp_to_base_bounds {
                    clamp_center_to_stage_f64(
                        raw,
                        self.goal_zoom,
                        self.primary_base_camera,
                        self.primary_viewport,
                    )
                } else {
                    raw
                };
                self.target_found = Some(true);
            } else {
                self.target_found = Some(false);
            }
        }

        if self.ease_duration_ticks > 0 {
            let end_tick = self
                .ease_start_tick
                .saturating_add(self.ease_duration_ticks);
            if sim_tick < end_tick {
                let elapsed = sim_tick.saturating_sub(self.ease_start_tick) as f64;
                let u = smoothstep_f64(elapsed / self.ease_duration_ticks as f64);
                self.ease_u = u;
                if let Some(start) = self.pane_starts.first() {
                    let target_zoom = match self.mode {
                        StageCameraMode::Wide => f64::from(STAGE_CAMERA_MIN_ZOOM),
                        StageCameraMode::Focus | StageCameraMode::Follow => self.goal_zoom,
                    };
                    self.current_zoom = lerp_f64(start.zoom, target_zoom, u);
                    self.current_center = [
                        lerp_f64(start.center[0], self.goal_center[0], u),
                        lerp_f64(start.center[1], self.goal_center[1], u),
                    ];
                }
            } else {
                // Complete smoothstep cleanly at u = 1.0 on the exact ending
                // tick before switching Follow into exponential chase on
                // subsequent ticks.
                self.ease_duration_ticks = 0;
                self.ease_u = 1.0;
                self.pane_starts.clear();
                match self.mode {
                    StageCameraMode::Wide => {
                        self.current_zoom = f64::from(STAGE_CAMERA_MIN_ZOOM);
                        self.current_center = self.goal_center;
                    }
                    StageCameraMode::Focus | StageCameraMode::Follow => {
                        self.current_zoom = self.goal_zoom;
                        self.current_center = self.goal_center;
                    }
                }
            }
            return;
        }

        match self.mode {
            StageCameraMode::Wide => {}
            StageCameraMode::Focus => {
                self.current_zoom = self.goal_zoom;
                self.current_center = self.goal_center;
            }
            StageCameraMode::Follow => {
                self.current_zoom = self.goal_zoom;
                for axis in 0..2 {
                    let delta = self.goal_center[axis] - self.current_center[axis];
                    if delta.abs() <= 1e-3 {
                        self.current_center[axis] = self.goal_center[axis];
                    } else {
                        self.current_center[axis] += delta * FOLLOW_SMOOTH_ALPHA;
                    }
                }
            }
        }
    }
}

fn snapshot_pane_start(
    pane_index: usize,
    base_camera: Camera2,
    pane: Viewport,
    active: Option<&StageCameraTransform>,
) -> PaneCameraStart {
    let eff = match active {
        Some(transform) => transform.apply(pane_index, base_camera, pane),
        None => base_camera,
    };
    let eff_zoom = if eff.height > 1e-3 && base_camera.height.is_finite() {
        (f64::from(base_camera.height) / f64::from(eff.height)).clamp(
            f64::from(STAGE_CAMERA_MIN_ZOOM),
            f64::from(STAGE_CAMERA_MAX_ZOOM),
        )
    } else {
        f64::from(STAGE_CAMERA_MIN_ZOOM)
    };
    PaneCameraStart {
        center: [f64::from(eff.center.x), f64::from(eff.center.y)],
        zoom: eff_zoom,
    }
}

fn clamp_center_to_stage_f64(
    center: [f64; 2],
    zoom: f64,
    base_camera: Camera2,
    pane: Viewport,
) -> [f64; 2] {
    if !base_camera.height.is_finite() || base_camera.height <= 1e-3 {
        return center;
    }
    let zoom = zoom.clamp(
        f64::from(STAGE_CAMERA_MIN_ZOOM),
        f64::from(STAGE_CAMERA_MAX_ZOOM),
    );
    let aspect = (f64::from(pane.width) / f64::from(pane.height).max(1.0)).max(0.1);
    let base_half_h = f64::from(base_camera.height) * 0.5;
    let base_half_w = base_half_h * aspect;
    let half_h = (f64::from(base_camera.height) / zoom).max(1e-3) * 0.5;
    let half_w = half_h * aspect;
    let max_dx = (base_half_w - half_w).max(0.0);
    let max_dy = (base_half_h - half_h).max(0.0);
    let bx = f64::from(base_camera.center.x);
    let by = f64::from(base_camera.center.y);
    [
        center[0].clamp(bx - max_dx, bx + max_dx),
        center[1].clamp(by - max_dy, by + max_dy),
    ]
}

fn resolve_camera_target(
    target: &DirectorTarget,
    scene: &SceneState,
    base_camera: Camera2,
) -> Option<[f64; 2]> {
    match target {
        DirectorTarget::Point { pos } => (pos[0].is_finite() && pos[1].is_finite())
            .then_some([f64::from(pos[0]), f64::from(pos[1])]),
        DirectorTarget::Floor { x } => {
            let clock = scene.clock.as_ref()?;
            let floor_y = clock.floor_y.unwrap_or(clock.arena_bounds[1]);
            (x.is_finite() && floor_y.is_finite()).then_some([f64::from(*x), f64::from(floor_y)])
        }
        DirectorTarget::Digit { slot } => {
            let clock = scene.clock.as_ref()?;
            let perch = clock
                .digit_perches
                .as_ref()
                .and_then(|perches| perches.get(*slot).copied().flatten());
            let pos = perch.or_else(|| {
                clock.digits.iter().find(|d| d.slot == *slot).map(|d| {
                    [
                        (d.bounds[0] + d.bounds[2]) * 0.5,
                        (d.bounds[1] + d.bounds[3]) * 0.5,
                    ]
                })
            })?;
            (pos[0].is_finite() && pos[1].is_finite())
                .then_some([f64::from(pos[0]), f64::from(pos[1])])
        }
        DirectorTarget::Actor { id } => {
            let exact = scene.actors.iter().find(|a| a.id == *id);
            let actor =
                exact.or_else(|| scene.actors.iter().find(|a| actor_id_matches(&a.id, id)))?;
            (actor.pos[0].is_finite() && actor.pos[1].is_finite())
                .then_some([f64::from(actor.pos[0]), f64::from(actor.pos[1])])
        }
        DirectorTarget::Planet { id } => {
            let planet = scene
                .spacewars
                .as_ref()?
                .planets
                .iter()
                .find(|p| p.id == *id)?;
            (planet.pos[0].is_finite() && planet.pos[1].is_finite())
                .then_some([f64::from(planet.pos[0]), f64::from(planet.pos[1])])
        }
        DirectorTarget::NearestUnownedPlanet => scene
            .spacewars
            .as_ref()?
            .planets
            .iter()
            .filter(|p| p.owner.is_none() && p.pos[0].is_finite() && p.pos[1].is_finite())
            .min_by(|a, b| {
                let bx = f64::from(base_camera.center.x);
                let by = f64::from(base_camera.center.y);
                let da = (f64::from(a.pos[0]) - bx).hypot(f64::from(a.pos[1]) - by);
                let db = (f64::from(b.pos[0]) - bx).hypot(f64::from(b.pos[1]) - by);
                da.total_cmp(&db)
            })
            .map(|p| [f64::from(p.pos[0]), f64::from(p.pos[1])]),
        DirectorTarget::Exit { .. } | DirectorTarget::SelfPos => None,
    }
}

fn smoothstep_f64(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

fn clamp_finite_f32(v: f64) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    v.clamp(-(f32::MAX as f64), f32::MAX as f64) as f32
}

fn round_1(v: f64) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    clamp_finite_f32((v * 10.0).round() / 10.0)
}

fn round_2(v: f64) -> f32 {
    if !v.is_finite() {
        return STAGE_CAMERA_MIN_ZOOM;
    }
    ((v * 100.0).round() / 100.0).clamp(
        f64::from(STAGE_CAMERA_MIN_ZOOM),
        f64::from(STAGE_CAMERA_MAX_ZOOM),
    ) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::{
        SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorController, SceneActorKind,
        SceneClockBrainConfig, SceneClockSummary,
    };

    fn clock_scene_with_duck(duck_pos: [f32; 2]) -> SceneState {
        SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 0,
            paused: false,
            game_over: false,
            clock: Some(SceneClockSummary {
                time_label: Some("00:00".into()),
                theme: "normal".into(),
                lifecycle: "idle".into(),
                event_kind: None,
                phase: None,
                arena_bounds: [-68.0, -32.2, 68.0, 32.2],
                floor_y: Some(-32.2),
                duck_exit_side: Some("left".into()),
                digit_perches: Some(vec![
                    Some([-46.0, 17.6]),
                    Some([-18.0, 17.6]),
                    Some([22.0, 17.6]),
                    Some([50.0, 17.6]),
                ]),
                digits: Vec::new(),
                active_visitors: vec!["duck".into()],
                configured_brains: SceneClockBrainConfig {
                    duck: "scripted".into(),
                    crow: "scripted".into(),
                    tank: "scripted".into(),
                },
            }),
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: duck_pos,
                vel: [0.0, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: None,
                controller: SceneActorController::Scripted,
                brain: Some("scripted".into()),
                facing: Some("right".into()),
                saying: None,
                detail: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
        }
    }

    #[test]
    fn clock_camera_clamps_inside_base_stage_bounds_and_eases_smoothly() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let mut cam = StageCameraController::new(base, vp, true);
        assert!(cam.is_resting_wide());
        assert!(cam.active_transform().is_none());

        let scene = clock_scene_with_duck([5.0, -31.0]);
        // Hard cut to duck at 2.0x zoom clamps y to -(76/2 - 38/2) = -19.0 so no void shows.
        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Actor {
                id: "clock.duck".into(),
            }),
            Some(2.0),
            None,
            0.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        let framed = cam.active_transform().unwrap().apply(0, base, vp);
        assert!((framed.height - 38.0).abs() < 1e-3);
        assert!((framed.center.x - 5.0).abs() < 1e-3);
        assert!(
            (framed.center.y - (-19.0)).abs() < 1e-3,
            "expected clamped y=-19.0, got {}",
            framed.center.y
        );

        // Ease back to Wide over 0.5s (30 ticks): midpoint is halfway, tick 30 returns to resting Wide.
        cam.apply_beat(
            Some(StageCameraMode::Wide),
            None,
            None,
            None,
            0.5,
            10,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        cam.step_tick(25, &scene);
        let mid = cam.active_transform().unwrap().apply(0, base, vp);
        assert!((mid.center.y - (-9.5)).abs() < 0.2);
        assert!((mid.height - (76.0 / 1.5)).abs() < 0.5);

        cam.step_tick(40, &scene);
        assert!(cam.is_resting_wide());
        assert!(cam.active_transform().is_none());
    }

    #[test]
    fn follow_tracks_moving_actor_and_holds_last_position_if_actor_exits() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let mut cam = StageCameraController::new(base, vp, true);
        let mut scene = clock_scene_with_duck([-20.0, -31.0]);

        cam.apply_beat(
            Some(StageCameraMode::Follow),
            Some(&DirectorTarget::Actor {
                id: "clock.duck".into(),
            }),
            Some(2.0),
            None,
            0.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        let initial = cam.active_transform().unwrap().apply(0, base, vp);
        assert!((initial.center.x - (-20.0)).abs() < 1e-3);

        // Move duck to x=+10 and step 30 ticks; camera smoothly tracks toward +10.
        scene.actors[0].pos = [10.0, -31.0];
        for tick in 1..=30 {
            cam.step_tick(tick, &scene);
        }
        let tracked = cam.active_transform().unwrap().apply(0, base, vp);
        assert!(
            (tracked.center.x - 10.0).abs() < 0.2,
            "expected tracked x near 10.0, got {}",
            tracked.center.x
        );

        // Remove duck; camera holds last tracked x and reports target_found = Some(false).
        scene.actors.clear();
        cam.step_tick(31, &scene);
        let held = cam.active_transform().unwrap().apply(0, base, vp);
        assert!((held.center.x - tracked.center.x).abs() < 0.2);
        assert_eq!(cam.summary(31, base, vp).unwrap().target_found, Some(false));
    }

    #[test]
    fn focus_on_missing_actor_errors_cleanly_without_mutating_camera() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let mut cam = StageCameraController::new(base, vp, true);
        let mut scene = clock_scene_with_duck([0.0, -31.0]);
        scene.actors.clear();
        let err = cam
            .apply_beat(
                Some(StageCameraMode::Focus),
                Some(&DirectorTarget::Actor {
                    id: "clock.duck".into(),
                }),
                Some(2.0),
                None,
                0.5,
                0,
                &scene,
                &[(base, vp)],
            )
            .unwrap_err();
        assert!(err.contains("not found"));
        assert!(cam.is_resting_wide());
    }

    #[test]
    fn follow_short_eases_land_at_u_one_and_ten_second_wide_finishes_on_exact_tick() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let scene = clock_scene_with_duck([12.0, 0.0]);

        // 1-tick follow ease must land exactly on the target at tick 1 (not 18% of the way).
        let mut cam1 = StageCameraController::new(base, vp, true);
        cam1.apply_beat(
            Some(StageCameraMode::Follow),
            Some(&DirectorTarget::Actor {
                id: "clock.duck".into(),
            }),
            Some(2.0),
            None,
            1.0 / 60.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        assert_eq!(cam1.active_transform().unwrap().apply(0, base, vp), base);
        cam1.step_tick(1, &scene);
        let landed1 = cam1.active_transform().unwrap().apply(0, base, vp);
        assert!(
            (landed1.center.x - 12.0).abs() < 1e-3,
            "1-tick follow ease must land on goal x=12.0, got {}",
            landed1.center.x
        );
        assert!(!cam1.summary(1, base, vp).unwrap().easing);

        // 2-tick follow ease: midpoint at tick 1, exact goal at tick 2.
        let mut cam2 = StageCameraController::new(base, vp, true);
        cam2.apply_beat(
            Some(StageCameraMode::Follow),
            Some(&DirectorTarget::Actor {
                id: "clock.duck".into(),
            }),
            Some(2.0),
            None,
            2.0 / 60.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        cam2.step_tick(1, &scene);
        let mid2 = cam2.active_transform().unwrap().apply(0, base, vp);
        assert!((mid2.center.x - 6.0).abs() < 1e-3);
        assert!(cam2.summary(1, base, vp).unwrap().easing);
        cam2.step_tick(2, &scene);
        let landed2 = cam2.active_transform().unwrap().apply(0, base, vp);
        assert!((landed2.center.x - 12.0).abs() < 1e-3);
        assert!(!cam2.summary(2, base, vp).unwrap().easing);

        // 10.0s wide ease (600 ticks) stays active at tick 599 and rests at tick 600.
        cam2.apply_beat(
            Some(StageCameraMode::Wide),
            None,
            None,
            None,
            10.0,
            10,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        cam2.step_tick(609, &scene);
        assert!(!cam2.is_resting_wide());
        assert!(cam2.summary(609, base, vp).unwrap().easing);
        cam2.step_tick(610, &scene);
        assert!(cam2.is_resting_wide());
        assert!(cam2.summary(610, base, vp).is_none());
    }

    #[test]
    fn clock_edge_to_edge_pan_spans_full_ease_duration() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let scene = clock_scene_with_duck([0.0, 0.0]);
        let mut cam = StageCameraController::new(base, vp, true);

        // Cut to far-left offstage point at 2.0x -> clamped to left feasible edge.
        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point { pos: [-500.0, 0.0] }),
            Some(2.0),
            None,
            0.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        let left_x = cam.active_transform().unwrap().apply(0, base, vp).center.x;
        assert!(left_x < -30.0);

        // Pan to far-right offstage point over 1.0s (60 ticks) at fixed 2.0x.
        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point { pos: [500.0, 0.0] }),
            Some(2.0),
            None,
            1.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        // Quarter-way (tick 15) must already have left the left edge cleanly.
        cam.step_tick(15, &scene);
        let q1_x = cam.active_transform().unwrap().apply(0, base, vp).center.x;
        assert!(
            q1_x > left_x + 5.0 && q1_x < -5.0,
            "expected smooth early pan from left edge ({left_x}), got {q1_x}"
        );
        // Midpoint (tick 30) must pass cleanly through x = 0.0.
        cam.step_tick(30, &scene);
        let mid_x = cam.active_transform().unwrap().apply(0, base, vp).center.x;
        assert!(
            mid_x.abs() < 1e-2,
            "symmetric edge-to-edge Clock pan should pass x=0 at midpoint, got {mid_x}"
        );
        // End (tick 60) arrives at symmetric right feasible edge.
        cam.step_tick(60, &scene);
        let right_x = cam.active_transform().unwrap().apply(0, base, vp).center.x;
        assert!((right_x + left_x).abs() < 1e-2);
    }

    #[test]
    fn multi_pane_transitions_preserve_each_pane_with_zero_same_tick_jump() {
        let vp = Viewport::new(640.0, 720.0);
        let base0 = Camera2::new(RenderPoint::new(-1000.0, 200.0), 400.0);
        let base1 = Camera2::new(RenderPoint::new(1000.0, -300.0), 400.0);
        let panes = [(base0, vp), (base1, vp)];
        let scene = clock_scene_with_duck([0.0, 0.0]);
        let mut cam = StageCameraController::new(base0, vp, false);

        // `wide` while already resting wide is a clean no-op.
        cam.apply_beat(
            Some(StageCameraMode::Wide),
            None,
            None,
            None,
            0.5,
            0,
            &scene,
            &panes,
        )
        .unwrap();
        assert!(cam.is_resting_wide());
        assert!(cam.active_transform().is_none());

        // Starting an eased Focus keeps BOTH panes at their exact native base at t=0.
        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point {
                pos: [500.0, 100.0],
            }),
            Some(2.0),
            None,
            0.5,
            0,
            &scene,
            &panes,
        )
        .unwrap();
        let tr0 = cam.active_transform().unwrap();
        assert_eq!(tr0.apply(0, base0, vp), base0);
        assert_eq!(tr0.apply(1, base1, vp), base1);

        // Halfway through ease back to wide, interrupting with a new eased Focus
        // preserves BOTH panes' distinct mid-ease cameras on the same tick.
        cam.step_tick(30, &scene);
        cam.apply_beat(
            Some(StageCameraMode::Wide),
            None,
            None,
            None,
            0.5,
            30,
            &scene,
            &panes,
        )
        .unwrap();
        cam.step_tick(45, &scene);
        let before_interrupt = cam.active_transform().unwrap();
        let mid0 = before_interrupt.apply(0, base0, vp);
        let mid1 = before_interrupt.apply(1, base1, vp);
        assert_ne!(mid0.center, mid1.center);

        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point {
                pos: [-200.0, 50.0],
            }),
            Some(1.5),
            None,
            0.5,
            45,
            &scene,
            &panes,
        )
        .unwrap();
        let after_interrupt = cam.active_transform().unwrap();
        let int0 = after_interrupt.apply(0, base0, vp);
        let int1 = after_interrupt.apply(1, base1, vp);
        assert!((int0.center.x - mid0.center.x).abs() < 1e-3);
        assert!((int0.center.y - mid0.center.y).abs() < 1e-3);
        assert!((int0.height - mid0.height).abs() < 1e-3);
        assert!((int1.center.x - mid1.center.x).abs() < 1e-3);
        assert!((int1.center.y - mid1.center.y).abs() < 1e-3);
        assert!((int1.height - mid1.height).abs() < 1e-3);
    }

    #[test]
    fn extreme_finite_point_coordinates_stay_finite_and_roundtrip_json() {
        let base = Camera2::new(RenderPoint::ZERO, 400.0);
        let vp = Viewport::new(1280.0, 720.0);
        let scene = clock_scene_with_duck([0.0, 0.0]);
        let mut cam = StageCameraController::new(base, vp, false);

        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point { pos: [2e38, -2e38] }),
            Some(2.0),
            None,
            0.5,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        cam.step_tick(15, &scene);
        cam.step_tick(30, &scene);
        let summary = cam.summary(30, base, vp).expect("summary present");
        assert!(summary.center[0].is_finite());
        assert!(summary.center[1].is_finite());
        assert!(summary.zoom.is_finite());
        let json = serde_json::to_string(&summary).unwrap();
        assert!(
            !json.contains("null"),
            "summary JSON must never emit null for finite extreme coords: {json}"
        );
        let decoded: StageSessionCameraSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, summary);
    }

    #[test]
    fn summary_uses_live_moving_primary_camera_during_wide_ease() {
        let vp = Viewport::new(1280.0, 720.0);
        let base_t0 = Camera2::new(RenderPoint::new(0.0, 0.0), 400.0);
        let base_t15 = Camera2::new(RenderPoint::new(200.0, 100.0), 400.0);
        let scene = clock_scene_with_duck([0.0, 0.0]);
        let mut cam = StageCameraController::new(base_t0, vp, false);

        cam.apply_beat(
            Some(StageCameraMode::Focus),
            Some(&DirectorTarget::Point { pos: [0.0, 0.0] }),
            Some(2.0),
            None,
            0.0,
            0,
            &scene,
            &[(base_t0, vp)],
        )
        .unwrap();
        cam.apply_beat(
            Some(StageCameraMode::Wide),
            None,
            None,
            None,
            0.5,
            0,
            &scene,
            &[(base_t0, vp)],
        )
        .unwrap();
        cam.step_tick(15, &scene);

        let rendered = cam.active_transform().unwrap().apply(0, base_t15, vp);
        let summary = cam.summary(15, base_t15, vp).unwrap();
        assert!(
            (summary.center[0] - rendered.center.x).abs() <= 0.1,
            "summary x {} must match rendered x {}",
            summary.center[0],
            rendered.center.x
        );
        assert!(
            (summary.center[1] - rendered.center.y).abs() <= 0.1,
            "summary y {} must match rendered y {}",
            summary.center[1],
            rendered.center.y
        );
    }
}
