//! Purely visual, deterministic 60 Hz stage-film camera controller.
//!
//! Drives cuts, smooth cubic-in-out pan/zoom transitions, and continuous
//! actor/target follow framing for headless `--film` and `--stage-session`
//! rendering without modifying scenario physics, actor movement, or world scale.

use engine_common::{Camera2, RenderPoint};
use spacewars_control::{
    DirectorTarget, LIVE_CAMERA_DEFAULT_TTL_MS, LIVE_CAMERA_RETURN_EASE_SECONDS,
    STAGE_CAMERA_DEFAULT_FIT_MAX_ZOOM, STAGE_CAMERA_DEFAULT_FIT_PADDING,
    STAGE_CAMERA_DEFAULT_FOCUS_ZOOM, STAGE_CAMERA_MAX_FIT_PADDING, STAGE_CAMERA_MAX_ZOOM,
    STAGE_CAMERA_MIN_ZOOM, SceneCameraRequest, SceneState, StageCameraMode,
    StageSessionCameraSummary, actor_id_matches,
};

use crate::render::Viewport;
use engine_client::film_media::audio::{SIM_HZ, seconds_to_sim_ticks};

/// Per-tick exponential chase gain (60 Hz) once an initial ease into `Follow`
/// completes, smoothing high-frequency physics jitters (like hops) into a
/// steady cinema pan.
const FOLLOW_SMOOTH_ALPHA: f64 = 0.18;

/// Minimum effective zoom allowed in unbounded scenarios (e.g. Spacewars) when
/// `Fit` must zoom wider than the native camera to keep widely separated actors
/// inside the viewport.
const MIN_UNBOUNDED_FIT_ZOOM: f64 = 0.01;

/// Per-pane starting framing captured when a camera ease begins so multi-pane
/// scenarios (such as split-screen Spacewars) transition each pane smoothly
/// from its own on-screen camera without snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneCameraStart {
    pub(crate) center: [f64; 2],
    /// Effective world-space visible height captured at ease start (unclamped
    /// above `base_camera.height` so unbounded `Fit` transitions stay seamless).
    pub(crate) height: f64,
}

/// World-space center and visible height computed for one player pane in `Fit`
/// mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PaneFitFrame {
    pub(crate) center: [f64; 2],
    pub(crate) height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PaneFitState {
    goal: PaneFitFrame,
    current: PaneFitFrame,
}

/// Immutable visual camera transform applied when rendering a single frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StageCameraTransform {
    pub(crate) mode: StageCameraMode,
    /// Per-pane departure framings captured at ease start (indexed by player
    /// pane index).
    pub(crate) pane_starts: Vec<PaneCameraStart>,
    /// Active smoothstep progress `0.0..=1.0`, or `None` once an ease has
    /// finished (steady `Focus` or post-ease `Follow`/`Fit` tracking).
    pub(crate) ease_progress: Option<f64>,
    /// World center used either as ease destination (`Focus`/`Follow` while
    /// easing) or steady/tracked center once easing finishes.
    pub(crate) center: [f64; 2],
    /// Zoom factor (`1.0..=4.0`) used as ease destination or steady zoom in
    /// `Focus`/`Follow` modes.
    pub(crate) zoom: f64,
    /// Per-pane world framings for `Fit` mode (ease destination while easing,
    /// or smoothed/steady framing post-ease).
    pub(crate) fit_panes: Vec<PaneFitFrame>,
    /// Latest resolved world points and constraints used as fallback if `apply`
    /// renders a pane index not yet in `fit_panes`.
    pub(crate) fit_points: Vec<[f64; 2]>,
    pub(crate) fit_padding: f64,
    pub(crate) fit_max_zoom: f64,
    pub(crate) fit_offset: [f64; 2],
    /// When `true` (Clock bounded room), clamp zoomed center inside the base
    /// camera rectangle and never zoom wider than `1.0x`.
    pub(crate) clamp_to_base_bounds: bool,
}

impl StageCameraTransform {
    /// Applies this visual stage camera framing onto player pane `pane_index`'s
    /// native `base_camera` for a pane of size `pane`.
    pub(crate) fn apply(&self, pane_index: usize, base_camera: Camera2, pane: Viewport) -> Camera2 {
        if !base_camera.height.is_finite() || base_camera.height <= 1e-3 {
            return base_camera;
        }
        let base_h = f64::from(base_camera.height);
        let start = self
            .pane_starts
            .get(pane_index)
            .copied()
            .unwrap_or(PaneCameraStart {
                center: [
                    f64::from(base_camera.center.x),
                    f64::from(base_camera.center.y),
                ],
                height: base_h,
            });

        let (raw_x, raw_y, raw_height) = match self.mode {
            StageCameraMode::Wide => {
                let Some(u) = self.ease_progress else {
                    return base_camera;
                };
                let u = u.clamp(0.0, 1.0);
                let x = lerp_f64(start.center[0], f64::from(base_camera.center.x), u);
                let y = lerp_f64(start.center[1], f64::from(base_camera.center.y), u);
                let h = lerp_reciprocal_height(start.height, base_h, u);
                (x, y, h)
            }
            StageCameraMode::Focus | StageCameraMode::Follow => {
                let eff_zoom = self.zoom.clamp(
                    f64::from(STAGE_CAMERA_MIN_ZOOM),
                    f64::from(STAGE_CAMERA_MAX_ZOOM),
                );
                let goal_h = (base_h / eff_zoom).max(1e-3);
                if let Some(u) = self.ease_progress {
                    let u = u.clamp(0.0, 1.0);
                    let x = lerp_f64(start.center[0], self.center[0], u);
                    let y = lerp_f64(start.center[1], self.center[1], u);
                    let h = lerp_reciprocal_height(start.height, goal_h, u);
                    (x, y, h)
                } else {
                    (self.center[0], self.center[1], goal_h)
                }
            }
            StageCameraMode::Fit => {
                let fit_frame = self.fit_panes.get(pane_index).copied().unwrap_or_else(|| {
                    solve_fit_for_pane(
                        &self.fit_points,
                        self.fit_padding,
                        self.fit_max_zoom,
                        self.fit_offset,
                        base_camera,
                        pane,
                        self.clamp_to_base_bounds,
                    )
                    .unwrap_or(PaneFitFrame {
                        center: [
                            f64::from(base_camera.center.x) + self.fit_offset[0],
                            f64::from(base_camera.center.y) + self.fit_offset[1],
                        ],
                        height: base_h,
                    })
                });
                if let Some(u) = self.ease_progress {
                    let u = u.clamp(0.0, 1.0);
                    let x = lerp_f64(start.center[0], fit_frame.center[0], u);
                    let y = lerp_f64(start.center[1], fit_frame.center[1], u);
                    let h = lerp_reciprocal_height(start.height, fit_frame.height, u);
                    (x, y, h)
                } else {
                    (fit_frame.center[0], fit_frame.center[1], fit_frame.height)
                }
            }
        };

        let min_zoom = if self.clamp_to_base_bounds {
            f64::from(STAGE_CAMERA_MIN_ZOOM)
        } else {
            MIN_UNBOUNDED_FIT_ZOOM
        };
        let min_height = (base_h / f64::from(STAGE_CAMERA_MAX_ZOOM)).max(1e-3);
        let max_height = (base_h / min_zoom).max(min_height);
        let zoomed_height = if raw_height.is_finite() {
            raw_height.clamp(min_height, max_height)
        } else {
            base_h
        };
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
            let eff_zoom = (base_h / zoomed_height).clamp(
                f64::from(STAGE_CAMERA_MIN_ZOOM),
                f64::from(STAGE_CAMERA_MAX_ZOOM),
            );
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
    fit_targets: Vec<DirectorTarget>,
    fit_points: Vec<[f64; 2]>,
    fit_panes: Vec<PaneFitState>,
    fit_padding: f64,
    fit_max_zoom: f64,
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
            fit_targets: Vec::new(),
            fit_points: Vec::new(),
            fit_panes: Vec::new(),
            fit_padding: f64::from(STAGE_CAMERA_DEFAULT_FIT_PADDING),
            fit_max_zoom: f64::from(STAGE_CAMERA_DEFAULT_FIT_MAX_ZOOM),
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

    /// Returns `true` when `step_tick_with_panes` needs each player pane's live
    /// `(Camera2, Viewport)` to recompute dynamic per-pane `Fit` framing.
    pub(crate) fn needs_live_panes_on_step(&self) -> bool {
        self.mode == StageCameraMode::Fit
    }

    /// Returns the active visual transform, or `None` when native framing applies.
    pub(crate) fn active_transform(&self) -> Option<StageCameraTransform> {
        if self.is_resting_wide() {
            return None;
        }
        let easing = self.ease_duration_ticks > 0;
        let fit_panes = if self.mode == StageCameraMode::Fit {
            self.fit_panes
                .iter()
                .map(|p| if easing { p.goal } else { p.current })
                .collect()
        } else {
            Vec::new()
        };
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
            fit_panes,
            fit_points: if self.mode == StageCameraMode::Fit {
                self.fit_points.clone()
            } else {
                Vec::new()
            },
            fit_padding: self.fit_padding,
            fit_max_zoom: self.fit_max_zoom,
            fit_offset: self.offset,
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
        let min_zoom = if self.clamp_to_base_bounds {
            f64::from(STAGE_CAMERA_MIN_ZOOM)
        } else {
            MIN_UNBOUNDED_FIT_ZOOM
        };
        let zoom = if effective.height > 1e-3 && live_primary_base.height.is_finite() {
            (f64::from(live_primary_base.height) / f64::from(effective.height))
                .clamp(min_zoom, f64::from(STAGE_CAMERA_MAX_ZOOM))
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
            zoom: round_zoom(zoom, min_zoom),
            center: [
                round_1(f64::from(effective.center.x)),
                round_1(f64::from(effective.center.y)),
            ],
            easing,
            target_found: self.target_found,
            remaining_ms: None,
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
        targets: &[DirectorTarget],
        zoom: Option<f32>,
        padding: Option<f32>,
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

        let resolved_mode = StageCameraMode::resolve(
            mode,
            target.is_some(),
            !targets.is_empty(),
            zoom.is_some(),
            offset.is_some(),
        );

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
        let primary_start_zoom = if primary_start.height > 1e-3 && primary_base.height.is_finite() {
            f64::from(primary_base.height) / primary_start.height
        } else {
            f64::from(STAGE_CAMERA_MIN_ZOOM)
        };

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
                self.fit_targets.clear();
                self.fit_points.clear();
                self.fit_panes.clear();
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
                    self.current_zoom = primary_start_zoom;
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
                self.fit_targets.clear();
                self.fit_points.clear();
                self.fit_panes.clear();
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
                    self.current_zoom = primary_start_zoom;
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
                self.fit_targets.clear();
                self.fit_points.clear();
                self.fit_panes.clear();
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
                    self.current_zoom = primary_start_zoom;
                }
                Ok(())
            }
            StageCameraMode::Fit => {
                if targets.is_empty() {
                    return Err("camera mode \"fit\" requires non-empty `targets`".into());
                }
                let fit_padding = f64::from(padding.unwrap_or(STAGE_CAMERA_DEFAULT_FIT_PADDING))
                    .clamp(0.0, f64::from(STAGE_CAMERA_MAX_FIT_PADDING));
                let fit_max_zoom = f64::from(zoom.unwrap_or(STAGE_CAMERA_DEFAULT_FIT_MAX_ZOOM))
                    .clamp(
                        f64::from(STAGE_CAMERA_MIN_ZOOM),
                        f64::from(STAGE_CAMERA_MAX_ZOOM),
                    );
                let resolved_points = resolve_fit_points(targets, scene, primary_base);
                let found = !resolved_points.is_empty();
                let effective_panes: Vec<(Camera2, Viewport)> = if live_panes.is_empty() {
                    vec![(primary_base, primary_pane)]
                } else {
                    live_panes.to_vec()
                };
                let fit_panes: Vec<PaneFitState> = effective_panes
                    .iter()
                    .enumerate()
                    .map(|(idx, &(base, pane))| {
                        let goal = solve_fit_for_pane(
                            &resolved_points,
                            fit_padding,
                            fit_max_zoom,
                            offset_f64,
                            base,
                            pane,
                            self.clamp_to_base_bounds,
                        )
                        .unwrap_or(PaneFitFrame {
                            center: [
                                f64::from(base.center.x) + offset_f64[0],
                                f64::from(base.center.y) + offset_f64[1],
                            ],
                            height: f64::from(base.height).max(1e-3),
                        });
                        let start = pane_starts.get(idx).copied().unwrap_or(PaneCameraStart {
                            center: goal.center,
                            height: goal.height,
                        });
                        let current = if ease_ticks == 0 {
                            goal
                        } else {
                            PaneFitFrame {
                                center: start.center,
                                height: start.height,
                            }
                        };
                        PaneFitState { goal, current }
                    })
                    .collect();
                let primary_goal = fit_panes[0].goal;
                let primary_goal_zoom =
                    if primary_goal.height > 1e-3 && primary_base.height.is_finite() {
                        f64::from(primary_base.height) / primary_goal.height
                    } else {
                        f64::from(STAGE_CAMERA_MIN_ZOOM)
                    };

                self.mode = StageCameraMode::Fit;
                self.follow_target = None;
                self.fit_targets = targets.to_vec();
                self.fit_points = resolved_points;
                self.fit_panes = fit_panes;
                self.fit_padding = fit_padding;
                self.fit_max_zoom = fit_max_zoom;
                self.offset = offset_f64;
                self.goal_center = primary_goal.center;
                self.goal_zoom = primary_goal_zoom;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = Some(found);
                if ease_ticks == 0 {
                    self.pane_starts.clear();
                    self.ease_u = 1.0;
                    self.current_center = primary_goal.center;
                    self.current_zoom = primary_goal_zoom;
                } else {
                    self.pane_starts = pane_starts;
                    self.ease_u = 0.0;
                    self.current_center = primary_start.center;
                    self.current_zoom = primary_start_zoom;
                }
                Ok(())
            }
        }
    }

    /// Recomputes per-pane framing constraints after a viewport resize without
    /// advancing simulation time, easing progress, or live TTL leases.
    pub(crate) fn refresh_viewport(
        &mut self,
        scene: &SceneState,
        live_panes: &[(Camera2, Viewport)],
    ) {
        let Some(&(primary_base, primary_pane)) = live_panes.first() else {
            return;
        };
        self.primary_base_camera = primary_base;
        self.primary_viewport = primary_pane;
        if self.is_resting_wide() {
            return;
        }
        match self.mode {
            StageCameraMode::Wide => {
                self.goal_center = [
                    f64::from(primary_base.center.x),
                    f64::from(primary_base.center.y),
                ];
            }
            StageCameraMode::Focus | StageCameraMode::Follow => {
                if self.clamp_to_base_bounds {
                    self.goal_center = clamp_center_to_stage_f64(
                        self.goal_center,
                        self.goal_zoom,
                        primary_base,
                        primary_pane,
                    );
                    if self.ease_duration_ticks == 0 {
                        self.current_center = self.goal_center;
                    }
                }
            }
            StageCameraMode::Fit => {
                if self.fit_points.is_empty() && !self.fit_targets.is_empty() {
                    self.fit_points = resolve_fit_points(&self.fit_targets, scene, primary_base);
                }
                if self.fit_points.is_empty() {
                    return;
                }
                let easing = self.ease_duration_ticks > 0;
                self.fit_panes = live_panes
                    .iter()
                    .enumerate()
                    .map(|(idx, &(base, pane))| {
                        let goal = solve_fit_for_pane(
                            &self.fit_points,
                            self.fit_padding,
                            self.fit_max_zoom,
                            self.offset,
                            base,
                            pane,
                            self.clamp_to_base_bounds,
                        )
                        .unwrap_or(PaneFitFrame {
                            center: [
                                f64::from(base.center.x) + self.offset[0],
                                f64::from(base.center.y) + self.offset[1],
                            ],
                            height: f64::from(base.height).max(1e-3),
                        });
                        let current = if easing {
                            self.fit_panes.get(idx).map_or(goal, |p| p.current)
                        } else {
                            goal
                        };
                        PaneFitState { goal, current }
                    })
                    .collect();
                if let Some(primary) = self.fit_panes.first() {
                    self.goal_center = primary.goal.center;
                    if primary.goal.height > 1e-3 && primary_base.height.is_finite() {
                        self.goal_zoom = f64::from(primary_base.height) / primary.goal.height;
                    }
                    if !easing {
                        self.current_center = primary.current.center;
                        self.current_zoom = self.goal_zoom;
                    }
                }
            }
        }
    }

    /// Advances active camera easing and follow/fit tracking by one 60 Hz tick
    /// using the cached primary pane geometry (convenience wrapper for fixed-camera
    /// scenarios and unit tests).
    pub(crate) fn step_tick(&mut self, sim_tick: u64, scene: &SceneState) {
        let fallback = [(self.primary_base_camera, self.primary_viewport)];
        self.step_tick_with_panes(sim_tick, scene, &fallback);
    }

    /// Advances active camera easing and follow/fit tracking by one 60 Hz tick
    /// using each player pane's live `(Camera2, Viewport)` so dynamic multi-pane
    /// scenarios (like Spacewars) keep every target framed across camera zoom
    /// and rotation changes.
    pub(crate) fn step_tick_with_panes(
        &mut self,
        sim_tick: u64,
        scene: &SceneState,
        live_panes: &[(Camera2, Viewport)],
    ) {
        if self.is_resting_wide() {
            return;
        }
        if let Some(&(primary_base, primary_pane)) = live_panes.first() {
            self.primary_base_camera = primary_base;
            self.primary_viewport = primary_pane;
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
        } else if self.mode == StageCameraMode::Fit && !self.fit_targets.is_empty() {
            let resolved = resolve_fit_points(&self.fit_targets, scene, self.primary_base_camera);
            if !resolved.is_empty() {
                self.fit_points = resolved;
                self.target_found = Some(true);
            } else {
                self.target_found = Some(false);
            }
            if !self.fit_points.is_empty() {
                let effective_panes: &[(Camera2, Viewport)] = if live_panes.is_empty() {
                    &[(self.primary_base_camera, self.primary_viewport)]
                } else {
                    live_panes
                };
                if self.fit_panes.len() < effective_panes.len() {
                    for &(base, pane) in &effective_panes[self.fit_panes.len()..] {
                        let goal = solve_fit_for_pane(
                            &self.fit_points,
                            self.fit_padding,
                            self.fit_max_zoom,
                            self.offset,
                            base,
                            pane,
                            self.clamp_to_base_bounds,
                        )
                        .unwrap_or(PaneFitFrame {
                            center: [
                                f64::from(base.center.x) + self.offset[0],
                                f64::from(base.center.y) + self.offset[1],
                            ],
                            height: f64::from(base.height).max(1e-3),
                        });
                        self.fit_panes.push(PaneFitState {
                            goal,
                            current: goal,
                        });
                    }
                }
                for (idx, &(base, pane)) in effective_panes.iter().enumerate() {
                    if let Some(goal) = solve_fit_for_pane(
                        &self.fit_points,
                        self.fit_padding,
                        self.fit_max_zoom,
                        self.offset,
                        base,
                        pane,
                        self.clamp_to_base_bounds,
                    ) {
                        self.fit_panes[idx].goal = goal;
                    }
                }
                if let Some(primary) = self.fit_panes.first() {
                    self.goal_center = primary.goal.center;
                    if primary.goal.height > 1e-3 && self.primary_base_camera.height.is_finite() {
                        self.goal_zoom =
                            f64::from(self.primary_base_camera.height) / primary.goal.height;
                    }
                }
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
                if self.mode == StageCameraMode::Fit {
                    for (idx, pane_state) in self.fit_panes.iter_mut().enumerate() {
                        if let Some(start) = self.pane_starts.get(idx) {
                            pane_state.current.center = [
                                lerp_f64(start.center[0], pane_state.goal.center[0], u),
                                lerp_f64(start.center[1], pane_state.goal.center[1], u),
                            ];
                            pane_state.current.height =
                                lerp_reciprocal_height(start.height, pane_state.goal.height, u);
                        }
                    }
                    if let Some(primary) = self.fit_panes.first() {
                        self.current_center = primary.current.center;
                        if primary.current.height > 1e-3
                            && self.primary_base_camera.height.is_finite()
                        {
                            self.current_zoom =
                                f64::from(self.primary_base_camera.height) / primary.current.height;
                        }
                    }
                } else if let Some(start) = self.pane_starts.first() {
                    let base_h = f64::from(self.primary_base_camera.height).max(1e-3);
                    let target_h = match self.mode {
                        StageCameraMode::Wide => base_h,
                        StageCameraMode::Focus | StageCameraMode::Follow => {
                            (base_h / self.goal_zoom.max(1e-3)).max(1e-3)
                        }
                        StageCameraMode::Fit => unreachable!(),
                    };
                    let cur_h = lerp_reciprocal_height(start.height, target_h, u);
                    self.current_zoom = base_h / cur_h;
                    self.current_center = [
                        lerp_f64(start.center[0], self.goal_center[0], u),
                        lerp_f64(start.center[1], self.goal_center[1], u),
                    ];
                }
            } else {
                // Complete smoothstep cleanly at u = 1.0 on the exact ending
                // tick before switching Follow/Fit into exponential chase on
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
                    StageCameraMode::Fit => {
                        for pane_state in &mut self.fit_panes {
                            pane_state.current = pane_state.goal;
                        }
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
            StageCameraMode::Fit => {
                for pane_state in &mut self.fit_panes {
                    let h_delta = pane_state.goal.height - pane_state.current.height;
                    if h_delta.abs() <= 1e-3 {
                        pane_state.current.height = pane_state.goal.height;
                    } else {
                        let inv_cur = 1.0 / pane_state.current.height.max(1e-3);
                        let inv_goal = 1.0 / pane_state.goal.height.max(1e-3);
                        let next_inv = inv_cur + (inv_goal - inv_cur) * FOLLOW_SMOOTH_ALPHA;
                        pane_state.current.height = if next_inv.is_finite() && next_inv > 1e-9 {
                            (1.0 / next_inv).max(1e-3)
                        } else {
                            pane_state.goal.height
                        };
                    }
                    for axis in 0..2 {
                        let delta = pane_state.goal.center[axis] - pane_state.current.center[axis];
                        if delta.abs() <= 1e-3 {
                            pane_state.current.center[axis] = pane_state.goal.center[axis];
                        } else {
                            pane_state.current.center[axis] += delta * FOLLOW_SMOOTH_ALPHA;
                        }
                    }
                }
                if let Some(primary) = self.fit_panes.first() {
                    self.current_center = primary.current.center;
                    if primary.current.height > 1e-3 && self.primary_base_camera.height.is_finite()
                    {
                        self.current_zoom =
                            f64::from(self.primary_base_camera.height) / primary.current.height;
                    }
                }
            }
        }
    }
}

/// Live-host visual stage camera wrapper owning a [`StageCameraController`]
/// plus a bounded TTL lease (auto-easing back to native `Wide` on expiry) and
/// worker-tick synchronization for live 60 FPS `engine-client` sessions.
#[derive(Debug, Default, Clone)]
pub(crate) struct LiveStageCamera {
    controller: Option<StageCameraController>,
    sim_tick: u64,
    remaining_ticks: Option<u64>,
    last_worker_tick: Option<u64>,
    revision: u64,
    last_primary_pane: Option<(Camera2, Viewport)>,
}

impl LiveStageCamera {
    pub(crate) fn is_active(&self) -> bool {
        self.controller
            .as_ref()
            .is_some_and(|ctrl| !ctrl.is_resting_wide())
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn active_transform(&self) -> Option<StageCameraTransform> {
        self.controller
            .as_ref()
            .and_then(StageCameraController::active_transform)
    }

    pub(crate) fn reset(&mut self) -> bool {
        let was_active = self.controller.is_some() || self.remaining_ticks.is_some();
        self.controller = None;
        self.remaining_ticks = None;
        if was_active {
            self.revision = self.revision.wrapping_add(1);
        }
        was_active
    }

    pub(crate) fn set_last_worker_tick(&mut self, worker_tick: u64) {
        self.last_worker_tick = Some(worker_tick);
    }

    pub(crate) fn refresh_viewport(
        &mut self,
        scene: &SceneState,
        live_panes: &[(Camera2, Viewport)],
    ) {
        if let Some(&primary) = live_panes.first() {
            self.last_primary_pane = Some(primary);
        }
        if let Some(ctrl) = self.controller.as_mut()
            && !ctrl.is_resting_wide()
        {
            ctrl.refresh_viewport(scene, live_panes);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(crate) fn summary(
        &self,
        live_primary: Option<(Camera2, Viewport)>,
    ) -> Option<StageSessionCameraSummary> {
        let ctrl = self.controller.as_ref()?;
        let (base, pane) = live_primary.or(self.last_primary_pane)?;
        let mut summary = ctrl.summary(self.sim_tick, base, pane)?;
        summary.remaining_ms = self
            .remaining_ticks
            .map(|ticks| ((ticks.saturating_mul(1000)) / SIM_HZ).min(u64::from(u32::MAX)) as u32);
        Some(summary)
    }

    pub(crate) fn apply_request(
        &mut self,
        request: &SceneCameraRequest,
        clamp_to_base_bounds: bool,
        scene: &SceneState,
        live_panes: &[(Camera2, Viewport)],
        worker_tick: Option<u64>,
    ) -> Result<Option<StageSessionCameraSummary>, String> {
        let Some(&(primary_base, primary_pane)) = live_panes.first() else {
            return Err("active scenario exposes no vector/raster player camera panes".into());
        };
        let resolved_mode = request.resolved_mode();
        if resolved_mode == StageCameraMode::Wide && !self.is_active() {
            self.controller = None;
            self.remaining_ticks = None;
            self.last_primary_pane = Some((primary_base, primary_pane));
            if let Some(tick) = worker_tick {
                self.last_worker_tick = Some(tick);
            }
            return Ok(None);
        }
        let ctrl = self.controller.get_or_insert_with(|| {
            StageCameraController::new(primary_base, primary_pane, clamp_to_base_bounds)
        });
        ctrl.apply_beat(
            request.mode,
            request.target.as_ref(),
            &request.targets,
            request.zoom,
            request.padding,
            request.offset,
            request.ease_seconds,
            self.sim_tick,
            scene,
            live_panes,
        )?;
        if resolved_mode == StageCameraMode::Wide {
            self.remaining_ticks = None;
        } else {
            let ttl_ms = request.ttl_ms.unwrap_or(LIVE_CAMERA_DEFAULT_TTL_MS);
            self.remaining_ticks = Some((u64::from(ttl_ms) * SIM_HZ).div_ceil(1000).max(1));
        }
        if ctrl.is_resting_wide() {
            self.controller = None;
            self.remaining_ticks = None;
        }
        if let Some(tick) = worker_tick {
            self.last_worker_tick = Some(tick);
        }
        self.last_primary_pane = Some((primary_base, primary_pane));
        self.revision = self.revision.wrapping_add(1);
        Ok(self.summary(Some((primary_base, primary_pane))))
    }

    /// Synchronizes worker-backed scenarios against an authoritative worker
    /// update/simulation tick without advancing while paused or discarding
    /// elapsed TTL across long host stalls.
    pub(crate) fn sync_worker_ticks<F>(
        &mut self,
        worker_tick: u64,
        scene: &SceneState,
        paused: bool,
        get_live_panes: F,
    ) where
        F: FnMut() -> Vec<(Camera2, Viewport)>,
    {
        if !self.is_active() || paused {
            self.last_worker_tick = Some(worker_tick);
            return;
        }
        let delta = self
            .last_worker_tick
            .map_or(0, |prev| worker_tick.saturating_sub(prev));
        self.last_worker_tick = Some(worker_tick);
        if delta > 0 {
            self.step_ticks(delta, scene, get_live_panes);
        }
    }

    pub(crate) fn step_ticks<F>(&mut self, ticks: u64, scene: &SceneState, mut get_live_panes: F)
    where
        F: FnMut() -> Vec<(Camera2, Viewport)>,
    {
        const MAX_CHASE_STEPS_PER_CALL: u64 = 60;
        if ticks == 0 || !self.is_active() {
            return;
        }
        let mut cached_panes: Option<Vec<(Camera2, Viewport)>> = None;
        let mut remaining_steps = ticks;
        while remaining_steps > 0 && self.is_active() {
            if let Some(rem_ttl) = self.remaining_ticks {
                if remaining_steps >= rem_ttl {
                    // TTL expires during this advance: honor the exact expiry tick
                    // without discarding elapsed lease time on long stalls.
                    let before_expiry = rem_ttl.saturating_sub(1);
                    if before_expiry > MAX_CHASE_STEPS_PER_CALL {
                        self.sim_tick = self
                            .sim_tick
                            .saturating_add(before_expiry - MAX_CHASE_STEPS_PER_CALL);
                        self.run_bounded_steps(
                            MAX_CHASE_STEPS_PER_CALL,
                            scene,
                            &mut cached_panes,
                            &mut get_live_panes,
                        );
                    } else if before_expiry > 0 {
                        self.run_bounded_steps(
                            before_expiry,
                            scene,
                            &mut cached_panes,
                            &mut get_live_panes,
                        );
                    }
                    self.sim_tick = self.sim_tick.saturating_add(1);
                    self.remaining_ticks = None;
                    let panes = cached_panes.get_or_insert_with(&mut get_live_panes);
                    if let Some(&primary) = panes.first() {
                        self.last_primary_pane = Some(primary);
                    }
                    if let Some(ctrl) = self.controller.as_mut() {
                        let _ = ctrl.apply_beat(
                            Some(StageCameraMode::Wide),
                            None,
                            &[],
                            None,
                            None,
                            None,
                            LIVE_CAMERA_RETURN_EASE_SECONDS,
                            self.sim_tick,
                            scene,
                            panes,
                        );
                        ctrl.step_tick(self.sim_tick, scene);
                        if ctrl.is_resting_wide() {
                            self.controller = None;
                            self.revision = self.revision.wrapping_add(1);
                            return;
                        }
                    }
                    remaining_steps -= rem_ttl;
                    continue;
                } else {
                    self.remaining_ticks = Some(rem_ttl - remaining_steps);
                }
            }

            if remaining_steps > MAX_CHASE_STEPS_PER_CALL {
                self.sim_tick = self
                    .sim_tick
                    .saturating_add(remaining_steps - MAX_CHASE_STEPS_PER_CALL);
                self.run_bounded_steps(
                    MAX_CHASE_STEPS_PER_CALL,
                    scene,
                    &mut cached_panes,
                    &mut get_live_panes,
                );
            } else {
                self.run_bounded_steps(
                    remaining_steps,
                    scene,
                    &mut cached_panes,
                    &mut get_live_panes,
                );
            }
            remaining_steps = 0;
        }
        if self.controller.is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn run_bounded_steps<F>(
        &mut self,
        steps: u64,
        scene: &SceneState,
        cached_panes: &mut Option<Vec<(Camera2, Viewport)>>,
        get_live_panes: &mut F,
    ) where
        F: FnMut() -> Vec<(Camera2, Viewport)>,
    {
        for _ in 0..steps {
            self.sim_tick = self.sim_tick.saturating_add(1);
            if let Some(ctrl) = self.controller.as_mut() {
                if ctrl.needs_live_panes_on_step() {
                    let panes = cached_panes.get_or_insert_with(&mut *get_live_panes);
                    if let Some(&primary) = panes.first() {
                        self.last_primary_pane = Some(primary);
                    }
                    ctrl.step_tick_with_panes(self.sim_tick, scene, panes);
                } else {
                    ctrl.step_tick(self.sim_tick, scene);
                }
                if ctrl.is_resting_wide() {
                    self.controller = None;
                    self.remaining_ticks = None;
                    self.revision = self.revision.wrapping_add(1);
                    return;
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
    let eff_height = if eff.height.is_finite() && eff.height > 1e-3 {
        f64::from(eff.height)
    } else {
        f64::from(base_camera.height).max(1e-3)
    };
    PaneCameraStart {
        center: [f64::from(eff.center.x), f64::from(eff.center.y)],
        height: eff_height,
    }
}

fn resolve_fit_points(
    targets: &[DirectorTarget],
    scene: &SceneState,
    base_camera: Camera2,
) -> Vec<[f64; 2]> {
    targets
        .iter()
        .filter_map(|t| resolve_camera_target(t, scene, base_camera))
        .collect()
}

fn solve_fit_for_pane(
    points: &[[f64; 2]],
    padding: f64,
    max_zoom: f64,
    offset: [f64; 2],
    base_camera: Camera2,
    pane: Viewport,
    clamp_to_base_bounds: bool,
) -> Option<PaneFitFrame> {
    if points.is_empty() || !base_camera.height.is_finite() || base_camera.height <= 1e-3 {
        return None;
    }
    let rot = f64::from(base_camera.rotation);
    let (sin, cos) = (rot.sin(), rot.cos());
    let mut min_lx = f64::INFINITY;
    let mut max_lx = f64::NEG_INFINITY;
    let mut min_ly = f64::INFINITY;
    let mut max_ly = f64::NEG_INFINITY;
    for &[px, py] in points {
        let lx = px * cos + py * sin;
        let ly = -px * sin + py * cos;
        min_lx = min_lx.min(lx);
        max_lx = max_lx.max(lx);
        min_ly = min_ly.min(ly);
        max_ly = max_ly.max(ly);
    }
    let mid_lx = (min_lx + max_lx) * 0.5;
    let mid_ly = (min_ly + max_ly) * 0.5;
    let mid_world_x = mid_lx * cos - mid_ly * sin;
    let mid_world_y = mid_lx * sin + mid_ly * cos;
    let raw_center = [mid_world_x + offset[0], mid_world_y + offset[1]];

    // Measure required half-extents from the shifted center along the pane's
    // rotated screen axes so valid `offset` shifts never push targets outside
    // the viewport.
    let mut max_abs_dx = 0.0_f64;
    let mut max_abs_dy = 0.0_f64;
    for &[px, py] in points {
        let dx = px - raw_center[0];
        let dy = py - raw_center[1];
        let local_dx = dx * cos + dy * sin;
        let local_dy = -dx * sin + dy * cos;
        max_abs_dx = max_abs_dx.max(local_dx.abs());
        max_abs_dy = max_abs_dy.max(local_dy.abs());
    }

    let aspect = (f64::from(pane.width) / f64::from(pane.height).max(1.0)).max(0.1);
    let req_h = (2.0 * (max_abs_dy + padding))
        .max((2.0 * (max_abs_dx + padding)) / aspect)
        .max(1e-3);

    let base_h = f64::from(base_camera.height);
    let cap_zoom = max_zoom.clamp(
        f64::from(STAGE_CAMERA_MIN_ZOOM),
        f64::from(STAGE_CAMERA_MAX_ZOOM),
    );
    let min_height = (base_h / cap_zoom).max(1e-3);
    let max_height = if clamp_to_base_bounds {
        base_h
    } else {
        (base_h / MIN_UNBOUNDED_FIT_ZOOM).max(min_height)
    };
    let height = req_h.clamp(min_height, max_height);
    let center = if clamp_to_base_bounds {
        let eff_zoom = (base_h / height).clamp(
            f64::from(STAGE_CAMERA_MIN_ZOOM),
            f64::from(STAGE_CAMERA_MAX_ZOOM),
        );
        clamp_center_to_stage_f64(raw_center, eff_zoom, base_camera, pane)
    } else {
        raw_center
    };
    Some(PaneFitFrame { center, height })
}

fn lerp_reciprocal_height(h0: f64, h1: f64, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    let h0 = h0.max(1e-3);
    let h1 = h1.max(1e-3);
    let inv = lerp_f64(1.0 / h0, 1.0 / h1, u);
    if inv.is_finite() && inv > 1e-9 {
        (1.0 / inv).max(1e-3)
    } else {
        lerp_f64(h0, h1, u).max(1e-3)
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
            let trimmed = id.trim();
            let exact = scene.actors.iter().find(|a| a.id == trimmed);
            let actor = exact.or_else(|| {
                scene
                    .actors
                    .iter()
                    .find(|a| actor_id_matches(&a.id, trimmed))
            })?;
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

fn round_zoom(v: f64, min_zoom: f64) -> f32 {
    if !v.is_finite() {
        return STAGE_CAMERA_MIN_ZOOM;
    }
    ((v * 100.0).round() / 100.0).clamp(min_zoom, f64::from(STAGE_CAMERA_MAX_ZOOM)) as f32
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
            camera: None,
            audio: None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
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
            &[],
            Some(2.0),
            None,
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
                &[],
                Some(2.0),
                None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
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
            &[],
            Some(2.0),
            None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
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
            &[],
            Some(2.0),
            None,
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
            &[],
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
            &[],
            Some(1.5),
            None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
            Some(2.0),
            None,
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
            &[],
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

    #[test]
    fn fit_frames_multiple_actors_respects_padding_zoom_cap_and_tracks_spread() {
        let base = Camera2::new(RenderPoint::ZERO, 76.0);
        let vp = Viewport::new(1280.0, 720.0);
        let mut scene = clock_scene_with_duck([20.0, -24.0]);
        scene.actors.push(SceneActor {
            id: "clock.crow:0".into(),
            kind: SceneActorKind::Crow,
            seat: None,
            pos: [30.0, 16.0],
            vel: [0.0, 0.0],
            posture: "perched".into(),
            health: None,
            energy: None,
            controller: SceneActorController::Scripted,
            brain: Some("scripted".into()),
            facing: Some("left".into()),
            saying: None,
            detail: None,
            current_goal: None,
            lease: None,
        });

        let targets = vec![
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            DirectorTarget::Actor {
                id: "clock.crow:0".into(),
            },
        ];
        let mut cam = StageCameraController::new(base, vp, true);
        // Span y = 40 m + 2*8 m padding = 56 m -> zoom = 76 / 56 = 1.357x.
        cam.apply_beat(
            None,
            None,
            &targets,
            Some(2.5),
            Some(8.0),
            None,
            0.0,
            0,
            &scene,
            &[(base, vp)],
        )
        .unwrap();
        let framed = cam.active_transform().unwrap().apply(0, base, vp);
        let aspect = vp.width / vp.height;
        let half_h = framed.height * 0.5;
        let half_w = half_h * aspect;
        // Both actors must lie well inside the framed viewport with padding.
        for actor in &scene.actors {
            assert!(
                (actor.pos[0] - framed.center.x).abs() <= half_w - 7.5
                    && (actor.pos[1] - framed.center.y).abs() <= half_h - 7.5,
                "actor {} at {:?} must fit with padding inside center={:?} half=({half_w:.1},{half_h:.1})",
                actor.id,
                actor.pos,
                framed.center
            );
        }
        let summary = cam.summary(0, base, vp).unwrap();
        assert_eq!(summary.mode, StageCameraMode::Fit);
        assert_eq!(summary.target_found, Some(true));
        assert!(summary.zoom > 1.25 && summary.zoom < 1.50);

        // Spread actors far apart across the stage: camera smoothly zooms out toward 1.0x.
        scene.actors[0].pos = [-55.0, -28.0];
        scene.actors[1].pos = [55.0, 18.0];
        for tick in 1..=35 {
            cam.step_tick(tick, &scene);
        }
        let wide_summary = cam.summary(35, base, vp).unwrap();
        assert!(
            wide_summary.zoom < 1.10,
            "widely spread ensemble must zoom out toward wide, got {}",
            wide_summary.zoom
        );

        // Bring both actors right next to each other: zoom caps cleanly at requested max (2.5x).
        scene.actors[0].pos = [0.0, 0.0];
        scene.actors[1].pos = [2.0, 1.0];
        for tick in 36..=80 {
            cam.step_tick(tick, &scene);
        }
        let tight_summary = cam.summary(80, base, vp).unwrap();
        assert!(
            (tight_summary.zoom - 2.5).abs() < 0.05,
            "close pair should cap at requested fit max zoom 2.5x, got {}",
            tight_summary.zoom
        );

        // If all targets disappear, hold last framing and flag target_found = false.
        scene.actors.clear();
        cam.step_tick(81, &scene);
        let lost = cam.summary(81, base, vp).unwrap();
        assert_eq!(lost.target_found, Some(false));
        assert!((lost.zoom - tight_summary.zoom).abs() < 0.05);
    }

    #[test]
    fn fit_frames_dynamic_rotated_unbounded_panes_offsets_and_trimmed_actor_ids() {
        let assert_in_view = |cam: Camera2, aspect: f32, pt: [f32; 2], label: &str| {
            let uv = cam.world_to_viewport(RenderPoint::new(pt[0], pt[1]), aspect);
            assert!(
                uv.x > 0.005 && uv.x < 0.995 && uv.y > 0.005 && uv.y < 0.995,
                "{label}: world point {pt:?} projected outside viewport at uv=({:.3},{:.3}) (cam={cam:?}, aspect={aspect:.3})",
                uv.x,
                uv.y
            );
        };

        // B5: Clock bounded room with vertical offset still keeps both targets inside viewport.
        let clock_base = Camera2::new(RenderPoint::ZERO, 76.8);
        let clock_vp = Viewport::new(1280.0, 720.0);
        let clock_aspect = clock_vp.width / clock_vp.height;
        let clock_scene = clock_scene_with_duck([0.0, -20.0]);
        let mut clock_cam = StageCameraController::new(clock_base, clock_vp, true);
        clock_cam
            .apply_beat(
                None,
                None,
                &[
                    DirectorTarget::Point { pos: [0.0, -20.0] },
                    DirectorTarget::Point { pos: [0.0, 20.0] },
                ],
                None,
                Some(4.0),
                Some([0.0, 8.0]),
                0.0,
                0,
                &clock_scene,
                &[(clock_base, clock_vp)],
            )
            .unwrap();
        let clock_framed = clock_cam
            .active_transform()
            .unwrap()
            .apply(0, clock_base, clock_vp);
        assert_in_view(clock_framed, clock_aspect, [0.0, -20.0], "B5 bottom target");
        assert_in_view(clock_framed, clock_aspect, [0.0, 20.0], "B5 top target");

        // N3: Tagged JSON actor target with surrounding whitespace matches trimmed ID.
        clock_cam
            .apply_beat(
                None,
                None,
                &[
                    DirectorTarget::Actor {
                        id: " clock.duck ".into(),
                    },
                    DirectorTarget::Point { pos: [20.0, 10.0] },
                ],
                Some(2.4),
                Some(4.0),
                None,
                0.0,
                1,
                &clock_scene,
                &[(clock_base, clock_vp)],
            )
            .unwrap();
        let trimmed_framed = clock_cam
            .active_transform()
            .unwrap()
            .apply(0, clock_base, clock_vp);
        assert_in_view(
            trimmed_framed,
            clock_aspect,
            [0.0, -20.0],
            "N3 trimmed duck",
        );
        assert_in_view(
            trimmed_framed,
            clock_aspect,
            [20.0, 10.0],
            "N3 second point",
        );

        // B2: Unbounded Spacewars split-screen panes frame two ships 835 m apart (< 1.0x zoom)
        // and ease cleanly back to Wide with zero same-tick jump.
        let pane_vp = Viewport::new(320.0, 360.0);
        let pane_aspect = pane_vp.width / pane_vp.height;
        let base0 = Camera2::new(RenderPoint::new(203.0, 1251.0), 260.0);
        let base1 = Camera2::new(RenderPoint::new(1038.0, 1251.0), 140.0).rotated(0.65);
        let mut sw_scene = clock_scene_with_duck([203.0, 1251.0]);
        sw_scene.scenario = "spacewars".into();
        sw_scene.clock = None;
        sw_scene.actors[0].id = "spacewars.ship:0".into();
        sw_scene.actors.push(SceneActor {
            id: "spacewars.ship:1".into(),
            kind: SceneActorKind::Ship,
            seat: Some(1),
            pos: [1038.0, 1251.0],
            vel: [0.0, 0.0],
            posture: "landed".into(),
            health: Some(1.0),
            energy: Some(1.0),
            controller: SceneActorController::Scripted,
            brain: None,
            facing: None,
            saying: None,
            detail: None,
            current_goal: None,
            lease: None,
        });
        let mut sw_cam = StageCameraController::new(base0, pane_vp, false);
        sw_cam
            .apply_beat(
                None,
                None,
                &[
                    DirectorTarget::Actor {
                        id: "spacewars.ship:0".into(),
                    },
                    DirectorTarget::Actor {
                        id: "spacewars.ship:1".into(),
                    },
                ],
                None,
                Some(8.0),
                None,
                0.0,
                0,
                &sw_scene,
                &[(base0, pane_vp), (base1, pane_vp)],
            )
            .unwrap();
        let tr = sw_cam.active_transform().unwrap();
        let p0 = tr.apply(0, base0, pane_vp);
        let p1 = tr.apply(1, base1, pane_vp);
        assert_in_view(p0, pane_aspect, [203.0, 1251.0], "B2 pane0 ship0");
        assert_in_view(p0, pane_aspect, [1038.0, 1251.0], "B2 pane0 ship1");
        assert_in_view(p1, pane_aspect, [203.0, 1251.0], "B2 rotated pane1 ship0");
        assert_in_view(p1, pane_aspect, [1038.0, 1251.0], "B2 rotated pane1 ship1");
        let wide_fit_summary = sw_cam.summary(0, base0, pane_vp).unwrap();
        assert!(
            wide_fit_summary.zoom < 0.5,
            "unbounded 835m Fit must report zoom < 0.5x, got {}",
            wide_fit_summary.zoom
        );
        // Easing out of unbounded Fit back to Wide starts with zero same-tick jump.
        sw_cam
            .apply_beat(
                Some(StageCameraMode::Wide),
                None,
                &[],
                None,
                None,
                None,
                0.5,
                0,
                &sw_scene,
                &[(base0, pane_vp), (base1, pane_vp)],
            )
            .unwrap();
        let ease0 = sw_cam.active_transform().unwrap().apply(0, base0, pane_vp);
        assert!(
            (ease0.height - p0.height).abs() < 1e-2,
            "Wide ease from unbounded Fit must not jump on tick 0 (was {}, got {})",
            p0.height,
            ease0.height
        );

        // B1: Live Spacewars camera shrinking from height=260 to height=44 while Fit runs
        // keeps both subjects inside BOTH panes with differing native heights/rotations.
        sw_scene.actors[0].pos = [970.0, 1340.0];
        let b1_targets = [
            DirectorTarget::Actor {
                id: "spacewars.ship:0".into(),
            },
            DirectorTarget::Point {
                pos: [984.0, 1358.0],
            },
        ];
        sw_cam
            .apply_beat(
                None,
                None,
                &b1_targets,
                Some(4.0),
                Some(2.0),
                None,
                0.0,
                1,
                &sw_scene,
                &[(base0, pane_vp), (base1, pane_vp)],
            )
            .unwrap();
        for tick in 2..=240 {
            let frac = (tick - 1) as f32 / 239.0;
            let live0 = Camera2::new(
                RenderPoint::new(970.0, 1340.0),
                260.0 + (44.0 - 260.0) * frac,
            );
            let live1 = Camera2::new(RenderPoint::new(1038.0, 1251.0), 80.0).rotated(0.9 * frac);
            sw_cam.step_tick_with_panes(tick, &sw_scene, &[(live0, pane_vp), (live1, pane_vp)]);
        }
        let live0_end = Camera2::new(RenderPoint::new(970.0, 1340.0), 44.0);
        let live1_end = Camera2::new(RenderPoint::new(1038.0, 1251.0), 80.0).rotated(0.9);
        let tr_end = sw_cam.active_transform().unwrap();
        let end0 = tr_end.apply(0, live0_end, pane_vp);
        let end1 = tr_end.apply(1, live1_end, pane_vp);
        assert_in_view(end0, pane_aspect, [970.0, 1340.0], "B1 end pane0 ship0");
        assert_in_view(end0, pane_aspect, [984.0, 1358.0], "B1 end pane0 pt");
        assert_in_view(end1, pane_aspect, [970.0, 1340.0], "B1 end pane1 ship0");
        assert_in_view(end1, pane_aspect, [984.0, 1358.0], "B1 end pane1 pt");
    }
}
