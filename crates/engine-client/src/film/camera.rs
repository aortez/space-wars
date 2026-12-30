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
const FOLLOW_SMOOTH_ALPHA: f32 = 0.18;

/// Immutable camera transform applied when rendering a single frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StageCameraTransform {
    pub(crate) mode: StageCameraMode,
    /// Anchor world center (interpolated for `Focus`/`Follow`, or pre-ease
    /// departure center when easing back to `Wide`).
    pub(crate) center: [f32; 2],
    /// Current zoom factor (`1.0..=4.0`).
    pub(crate) zoom: f32,
    /// For `mode == Wide`, smoothstep progress `0.0..=1.0` toward `live_base`.
    pub(crate) wide_progress: f32,
    /// When `true` (Clock bounded room), clamp zoomed center inside the base
    /// camera rectangle so no empty void appears past the stage frame.
    pub(crate) clamp_to_base_bounds: bool,
}

impl StageCameraTransform {
    /// Applies this visual stage camera framing onto a frame's native
    /// `base_camera` for a pane of size `pane`.
    pub(crate) fn apply(self, base_camera: Camera2, pane: Viewport) -> Camera2 {
        if !base_camera.height.is_finite() || base_camera.height <= 1e-3 {
            return base_camera;
        }
        let (raw_x, raw_y, eff_zoom) = match self.mode {
            StageCameraMode::Wide => {
                if self.wide_progress >= 1.0 - 1e-5 {
                    return base_camera;
                }
                let u = self.wide_progress.clamp(0.0, 1.0);
                let x = lerp(self.center[0], base_camera.center.x, u);
                let y = lerp(self.center[1], base_camera.center.y, u);
                let z = lerp(self.zoom, STAGE_CAMERA_MIN_ZOOM, u);
                (x, y, z)
            }
            StageCameraMode::Focus | StageCameraMode::Follow => {
                (self.center[0], self.center[1], self.zoom)
            }
        };

        let eff_zoom = eff_zoom.clamp(STAGE_CAMERA_MIN_ZOOM, STAGE_CAMERA_MAX_ZOOM);
        let zoomed_height = (base_camera.height / eff_zoom).max(1e-3);
        let mut cx = if raw_x.is_finite() {
            raw_x
        } else {
            base_camera.center.x
        };
        let mut cy = if raw_y.is_finite() {
            raw_y
        } else {
            base_camera.center.y
        };

        if self.clamp_to_base_bounds {
            let aspect = (pane.width / pane.height.max(1.0)).max(0.1);
            let base_half_h = base_camera.height * 0.5;
            let base_half_w = base_half_h * aspect;
            let half_h = zoomed_height * 0.5;
            let half_w = half_h * aspect;
            let max_dx = (base_half_w - half_w).max(0.0);
            let max_dy = (base_half_h - half_h).max(0.0);
            cx = cx.clamp(base_camera.center.x - max_dx, base_camera.center.x + max_dx);
            cy = cy.clamp(base_camera.center.y - max_dy, base_camera.center.y + max_dy);
        }

        Camera2 {
            center: RenderPoint::new(cx, cy),
            height: zoomed_height,
            rotation: base_camera.rotation,
        }
    }
}

/// Stateful deterministic 60 Hz camera controller owned by `StageWorld`.
#[derive(Debug, Clone)]
pub(crate) struct StageCameraController {
    mode: StageCameraMode,
    follow_target: Option<DirectorTarget>,
    offset: [f32; 2],
    start_center: [f32; 2],
    start_zoom: f32,
    goal_center: [f32; 2],
    goal_zoom: f32,
    current_center: [f32; 2],
    current_zoom: f32,
    wide_progress: f32,
    ease_start_tick: u64,
    ease_duration_ticks: u64,
    target_found: Option<bool>,
    clamp_to_base_bounds: bool,
    reference_base_camera: Camera2,
    reference_viewport: Viewport,
}

impl StageCameraController {
    pub(crate) fn new(
        base_camera: Camera2,
        viewport: Viewport,
        clamp_to_base_bounds: bool,
    ) -> Self {
        let base_center = [base_camera.center.x, base_camera.center.y];
        Self {
            mode: StageCameraMode::Wide,
            follow_target: None,
            offset: [0.0, 0.0],
            start_center: base_center,
            start_zoom: STAGE_CAMERA_MIN_ZOOM,
            goal_center: base_center,
            goal_zoom: STAGE_CAMERA_MIN_ZOOM,
            current_center: base_center,
            current_zoom: STAGE_CAMERA_MIN_ZOOM,
            wide_progress: 1.0,
            ease_start_tick: 0,
            ease_duration_ticks: 0,
            target_found: None,
            clamp_to_base_bounds,
            reference_base_camera: base_camera,
            reference_viewport: viewport,
        }
    }

    /// Returns `true` when resting cleanly at native `Wide` framing with no
    /// active override or transition.
    pub(crate) fn is_resting_wide(&self) -> bool {
        self.mode == StageCameraMode::Wide && self.wide_progress >= 1.0 - 1e-5
    }

    /// Returns the active visual transform, or `None` when native framing applies.
    pub(crate) fn active_transform(&self) -> Option<StageCameraTransform> {
        if self.is_resting_wide() {
            return None;
        }
        Some(StageCameraTransform {
            mode: self.mode,
            center: match self.mode {
                StageCameraMode::Wide => self.start_center,
                StageCameraMode::Focus | StageCameraMode::Follow => self.current_center,
            },
            zoom: match self.mode {
                StageCameraMode::Wide => self.start_zoom,
                StageCameraMode::Focus | StageCameraMode::Follow => self.current_zoom,
            },
            wide_progress: self.wide_progress,
            clamp_to_base_bounds: self.clamp_to_base_bounds,
        })
    }

    /// Compact director readout omitted while resting in `Wide` mode.
    pub(crate) fn summary(&self, sim_tick: u64) -> Option<StageSessionCameraSummary> {
        let transform = self.active_transform()?;
        let effective = transform.apply(self.reference_base_camera, self.reference_viewport);
        let zoom = if effective.height > 1e-3 && self.reference_base_camera.height.is_finite() {
            (self.reference_base_camera.height / effective.height)
                .clamp(STAGE_CAMERA_MIN_ZOOM, STAGE_CAMERA_MAX_ZOOM)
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
            center: [round_1(effective.center.x), round_1(effective.center.y)],
            easing,
            target_found: self.target_found,
        })
    }

    /// Installs a new camera cut, pan, zoom, or follow goal at `sim_tick`.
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
        live_base_camera: Camera2,
    ) -> Result<(), String> {
        self.reference_base_camera = live_base_camera;
        let resolved_mode = mode.unwrap_or_else(|| {
            if target.is_some() || zoom.is_some() || offset.is_some() {
                StageCameraMode::Focus
            } else {
                StageCameraMode::Wide
            }
        });

        // Snapshot current effective clamped camera so interrupting an ease or
        // switching targets starts cleanly from what is actually on screen.
        let eff_now = match self.active_transform() {
            Some(t) => t.apply(live_base_camera, self.reference_viewport),
            None => live_base_camera,
        };
        let eff_center = [eff_now.center.x, eff_now.center.y];
        let eff_zoom = if eff_now.height > 1e-3 && live_base_camera.height.is_finite() {
            (live_base_camera.height / eff_now.height)
                .clamp(STAGE_CAMERA_MIN_ZOOM, STAGE_CAMERA_MAX_ZOOM)
        } else {
            STAGE_CAMERA_MIN_ZOOM
        };

        let offset = offset.unwrap_or([0.0, 0.0]);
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
                self.start_center = eff_center;
                self.start_zoom = eff_zoom;
                self.goal_center = [live_base_camera.center.x, live_base_camera.center.y];
                self.goal_zoom = STAGE_CAMERA_MIN_ZOOM;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = None;
                if ease_ticks == 0 {
                    self.wide_progress = 1.0;
                    self.current_center = self.goal_center;
                    self.current_zoom = STAGE_CAMERA_MIN_ZOOM;
                } else {
                    self.wide_progress = 0.0;
                    self.current_center = eff_center;
                    self.current_zoom = eff_zoom;
                }
                Ok(())
            }
            StageCameraMode::Focus => {
                let (goal_pos, found) = match target {
                    Some(t) => match resolve_camera_target(t, scene, live_base_camera) {
                        Some(pos) => ([pos[0] + offset[0], pos[1] + offset[1]], Some(true)),
                        None => {
                            return Err(format!(
                                "camera focus target {} not found in current scene",
                                t.format_compact()
                            ));
                        }
                    },
                    None => (
                        [
                            live_base_camera.center.x + offset[0],
                            live_base_camera.center.y + offset[1],
                        ],
                        None,
                    ),
                };
                let goal_zoom = zoom
                    .unwrap_or(if target.is_some() {
                        STAGE_CAMERA_DEFAULT_FOCUS_ZOOM
                    } else {
                        STAGE_CAMERA_MIN_ZOOM
                    })
                    .clamp(STAGE_CAMERA_MIN_ZOOM, STAGE_CAMERA_MAX_ZOOM);

                self.mode = StageCameraMode::Focus;
                self.follow_target = None;
                self.offset = offset;
                self.start_center = eff_center;
                self.start_zoom = eff_zoom;
                self.goal_center = goal_pos;
                self.goal_zoom = goal_zoom;
                self.wide_progress = 0.0;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = found;
                if ease_ticks == 0 {
                    self.current_center = goal_pos;
                    self.current_zoom = goal_zoom;
                } else {
                    self.current_center = eff_center;
                    self.current_zoom = eff_zoom;
                }
                Ok(())
            }
            StageCameraMode::Follow => {
                let Some(t) = target else {
                    return Err("camera mode \"follow\" requires `target`".into());
                };
                let resolved = resolve_camera_target(t, scene, live_base_camera);
                let (goal_pos, found) = match resolved {
                    Some(pos) => ([pos[0] + offset[0], pos[1] + offset[1]], true),
                    None => (
                        [
                            live_base_camera.center.x + offset[0],
                            live_base_camera.center.y + offset[1],
                        ],
                        false,
                    ),
                };
                let goal_zoom = zoom
                    .unwrap_or(STAGE_CAMERA_DEFAULT_FOCUS_ZOOM)
                    .clamp(STAGE_CAMERA_MIN_ZOOM, STAGE_CAMERA_MAX_ZOOM);

                self.mode = StageCameraMode::Follow;
                self.follow_target = Some(t.clone());
                self.offset = offset;
                self.start_center = eff_center;
                self.start_zoom = eff_zoom;
                self.goal_center = goal_pos;
                self.goal_zoom = goal_zoom;
                self.wide_progress = 0.0;
                self.ease_start_tick = sim_tick;
                self.ease_duration_ticks = ease_ticks;
                self.target_found = Some(found);
                if ease_ticks == 0 {
                    self.current_center = goal_pos;
                    self.current_zoom = goal_zoom;
                } else {
                    self.current_center = eff_center;
                    self.current_zoom = eff_zoom;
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
            if let Some(pos) = resolve_camera_target(target, scene, self.reference_base_camera) {
                self.goal_center = [pos[0] + self.offset[0], pos[1] + self.offset[1]];
                self.target_found = Some(true);
            } else {
                self.target_found = Some(false);
            }
        }

        let easing_active = self.ease_duration_ticks > 0
            && sim_tick
                < self
                    .ease_start_tick
                    .saturating_add(self.ease_duration_ticks);

        if easing_active {
            let elapsed = sim_tick.saturating_sub(self.ease_start_tick) as f32;
            let u = smoothstep(elapsed / self.ease_duration_ticks as f32);
            match self.mode {
                StageCameraMode::Wide => {
                    self.wide_progress = u;
                    self.current_zoom = lerp(self.start_zoom, STAGE_CAMERA_MIN_ZOOM, u);
                    self.current_center = [
                        lerp(self.start_center[0], self.goal_center[0], u),
                        lerp(self.start_center[1], self.goal_center[1], u),
                    ];
                }
                StageCameraMode::Focus | StageCameraMode::Follow => {
                    self.current_zoom = lerp(self.start_zoom, self.goal_zoom, u);
                    self.current_center = [
                        lerp(self.start_center[0], self.goal_center[0], u),
                        lerp(self.start_center[1], self.goal_center[1], u),
                    ];
                }
            }
        } else {
            self.ease_duration_ticks = 0;
            match self.mode {
                StageCameraMode::Wide => {
                    self.wide_progress = 1.0;
                    self.current_zoom = STAGE_CAMERA_MIN_ZOOM;
                    self.current_center = self.goal_center;
                }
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
}

fn resolve_camera_target(
    target: &DirectorTarget,
    scene: &SceneState,
    base_camera: Camera2,
) -> Option<[f32; 2]> {
    match target {
        DirectorTarget::Point { pos } => (pos[0].is_finite() && pos[1].is_finite()).then_some(*pos),
        DirectorTarget::Floor { x } => {
            let clock = scene.clock.as_ref()?;
            let floor_y = clock.floor_y.unwrap_or(clock.arena_bounds[1]);
            (x.is_finite() && floor_y.is_finite()).then_some([*x, floor_y])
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
            (pos[0].is_finite() && pos[1].is_finite()).then_some(pos)
        }
        DirectorTarget::Actor { id } => {
            let exact = scene.actors.iter().find(|a| a.id == *id);
            let actor =
                exact.or_else(|| scene.actors.iter().find(|a| actor_id_matches(&a.id, id)))?;
            (actor.pos[0].is_finite() && actor.pos[1].is_finite()).then_some(actor.pos)
        }
        DirectorTarget::Planet { id } => {
            let planet = scene
                .spacewars
                .as_ref()?
                .planets
                .iter()
                .find(|p| p.id == *id)?;
            (planet.pos[0].is_finite() && planet.pos[1].is_finite()).then_some(planet.pos)
        }
        DirectorTarget::NearestUnownedPlanet => scene
            .spacewars
            .as_ref()?
            .planets
            .iter()
            .filter(|p| p.owner.is_none() && p.pos[0].is_finite() && p.pos[1].is_finite())
            .min_by(|a, b| {
                let da = (a.pos[0] - base_camera.center.x).hypot(a.pos[1] - base_camera.center.y);
                let db = (b.pos[0] - base_camera.center.x).hypot(b.pos[1] - base_camera.center.y);
                da.total_cmp(&db)
            })
            .map(|p| p.pos),
        DirectorTarget::Exit { .. } | DirectorTarget::SelfPos => None,
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn round_1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn round_2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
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
            base,
        )
        .unwrap();
        let framed = cam.active_transform().unwrap().apply(base, vp);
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
            base,
        )
        .unwrap();
        cam.step_tick(25, &scene);
        let mid = cam.active_transform().unwrap().apply(base, vp);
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
            base,
        )
        .unwrap();
        let initial = cam.active_transform().unwrap().apply(base, vp);
        assert!((initial.center.x - (-20.0)).abs() < 1e-3);

        // Move duck to x=+10 and step 30 ticks; camera smoothly tracks toward +10.
        scene.actors[0].pos = [10.0, -31.0];
        for tick in 1..=30 {
            cam.step_tick(tick, &scene);
        }
        let tracked = cam.active_transform().unwrap().apply(base, vp);
        assert!(
            (tracked.center.x - 10.0).abs() < 0.2,
            "expected tracked x near 10.0, got {}",
            tracked.center.x
        );

        // Remove duck; camera holds last tracked x and reports target_found = Some(false).
        scene.actors.clear();
        cam.step_tick(31, &scene);
        let held = cam.active_transform().unwrap().apply(base, vp);
        assert!((held.center.x - tracked.center.x).abs() < 0.2);
        assert_eq!(cam.summary(31).unwrap().target_found, Some(false));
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
                base,
            )
            .unwrap_err();
        assert!(err.contains("not found"));
        assert!(cam.is_resting_wide());
    }
}
