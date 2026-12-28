use super::*;
use crate::{
    events::{
        EventPhase, FIXED_HZ,
        tanks::{
            BEAM_DOWN_TICKS, BEAM_UP_TICKS, TanksEvent, pod,
            survivor::{self, Phase, Survivor},
            wreck::{Blast, Puff, Shape},
        },
    },
    presentation::Bounds,
};
use engine_common::ClockTanksRebuildStage as Stage;
use engine_core::tank::{self, TIRE};
use engine_rapier::world::{BodyMotion, PhysicsWorld};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const EARTH: RenderColor = RenderColor::rgb(0.36, 0.27, 0.16);
const GRAIN: RenderColor = RenderColor::rgb(0.69, 0.48, 0.25);

/// A dark seam grows inward from the first strike. Its bends turn with
/// the block and stay where they were as the next hit lengthens it.
pub(super) fn cracks(
    frame: &mut RenderFrame,
    event: &TanksEvent,
    layout: Layout,
    palette: DigitPalette,
) {
    for (from, center, fraction) in event.cracks() {
        let along = center - from;
        let across = Vec2::new(-along.y, along.x);
        let path = [
            from,
            from + along * 0.50 + across * 0.12,
            center - across * 0.15,
            center + along * 0.35 + across * 0.08,
            center + along * 0.88,
        ];
        let width = (layout.pitch * 0.052 / layout.room_unit()).max(1.0);
        for (i, pair) in path.windows(2).enumerate() {
            let t = (4.0 * fraction - i as f32).min(1.0);
            if t <= 0.0 {
                break;
            }
            let a = pair[0];
            let b = a + (pair[1] - a) * t;
            frame.push_primitive(
                ACTIVE_CELL_LAYER,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    RenderPoint::new(a.x, a.y),
                    RenderPoint::new(b.x, b.y),
                    Stroke::new(palette.unlit, width),
                )),
            );
        }
    }
}

pub(super) const TEAMS: [RenderColor; 2] = [
    RenderColor::rgb(0.35, 0.85, 0.68),
    RenderColor::rgb(0.98, 0.51, 0.27),
];
/// A blown-up tank's iron as it cools: white-hot, orange, deep red, then
/// charred.
const GLOW: [RenderColor; 4] = [
    RenderColor::rgb(0.24, 0.22, 0.2),
    RenderColor::rgb(0.62, 0.16, 0.06),
    RenderColor::rgb(1.0, 0.5, 0.12),
    RenderColor::rgb(1.0, 0.9, 0.55),
];
/// Grey enough to show against the night behind the hills.
const SMOKE: RenderColor = RenderColor::rgb(0.46, 0.44, 0.42);
/// How long a burst of fire lasts over a blast.
const FIREBALL_TICKS: u64 = 45;
/// The puffs of smoke a blast sends up, one every few ticks, and how long
/// each lasts as it rises, spreads and thins.
const PLUME_PUFFS: u64 = 14;
const PLUME_EVERY: u64 = 9;
const PLUME_LIFE: u64 = 150;
/// How long the smoke a burning piece leaves behind it lasts.
const TRAIL_LIFE: u64 = 60;
/// A spaceling's helmet and legs, and the visor it looks out through.
const SUIT: RenderColor = RenderColor::rgb(0.9, 0.93, 0.95);
const VISOR: RenderColor = RenderColor::rgb(0.09, 0.16, 0.23);
/// An escape pod's shell, and the dark inside its open hatch.
const POD_SHELL: RenderColor = RenderColor::rgb(0.74, 0.77, 0.8);
const POD_INSIDE: RenderColor = RenderColor::rgb(0.12, 0.13, 0.15);
/// A white flag, and the stick it flies from.
const FLAG: RenderColor = RenderColor::rgb(0.98, 0.98, 0.95);
pub(super) const STICK: RenderColor = RenderColor::rgb(0.6, 0.5, 0.36);
/// A running spaceling's strides a second.
const STRIDE_HZ: f32 = 3.5;
/// A jetpack's flame, and its hot core.
const FLAME: RenderColor = RenderColor::rgba(1.0, 0.55, 0.15, 0.85);
const FLAME_CORE: RenderColor = RenderColor::rgb(1.0, 0.92, 0.6);
/// How long the flash of a shell's burst lasts.
const FLASH_TICKS: u64 = 22;

fn mix(a: RenderColor, b: RenderColor, t: f32) -> RenderColor {
    RenderColor::rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

/// The color of iron as hot as `heat`, from none to as hot as it gets.
fn glow(heat: f32) -> RenderColor {
    let stops = [0.0, 0.4, 0.75, 1.0];
    let index = stops[1..]
        .iter()
        .position(|&stop| heat <= stop)
        .unwrap_or(2);
    let t = (heat - stops[index]) / (stops[index + 1] - stops[index]);
    mix(GLOW[index], GLOW[index + 1], t.clamp(0.0, 1.0))
}

pub(super) fn faded(mut color: RenderColor, alpha: f32) -> RenderColor {
    color.a = alpha;
    color
}

/// A number in [0, 1) that `pattern` and `index` always give, so each blast
/// keeps its own fireball and smoke from frame to frame.
fn unit(pattern: u64, index: u64) -> f32 {
    let mut x = pattern ^ index.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

pub(super) fn polygon(
    frame: &mut RenderFrame,
    layer: i32,
    mut points: Vec<Vec2>,
    bounds: Bounds,
    color: RenderColor,
) {
    for (axis, edge, greater) in [
        (0, bounds.min.x, true),
        (0, bounds.max.x, false),
        (1, bounds.min.y, true),
        (1, bounds.max.y, false),
    ] {
        if points.is_empty() {
            return;
        }
        let coordinate = |p: Vec2| if axis == 0 { p.x } else { p.y };
        let inside = |p| {
            if greater {
                coordinate(p) >= edge
            } else {
                coordinate(p) <= edge
            }
        };
        let mut out = Vec::with_capacity(points.len() + 1);
        let mut previous = points[points.len() - 1];
        for point in points {
            if inside(previous) != inside(point) {
                let t = (edge - coordinate(previous)) / (coordinate(point) - coordinate(previous));
                out.push(previous + (point - previous) * t);
            }
            if inside(point) {
                out.push(point);
            }
            previous = point;
        }
        points = out;
    }
    if points.len() >= 3 {
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                points
                    .into_iter()
                    .map(|p| RenderPoint::new(p.x, p.y))
                    .collect(),
                color,
            )),
        );
    }
}

pub(super) fn disc(
    frame: &mut RenderFrame,
    layer: i32,
    center: Vec2,
    radius: f32,
    bounds: Bounds,
    color: RenderColor,
) {
    polygon(
        frame,
        layer,
        (0..16)
            .map(|i| center + Vec2::from_radians(i as f32 * std::f32::consts::TAU / 16.0) * radius)
            .collect(),
        bounds,
        color,
    );
}

pub(super) fn strip(
    frame: &mut RenderFrame,
    layer: i32,
    a: Vec2,
    b: Vec2,
    width: f32,
    bounds: Bounds,
    color: RenderColor,
) {
    let direction = (b - a).normalized();
    let side = Vec2::new(-direction.y, direction.x) * width * 0.5;
    polygon(
        frame,
        layer,
        vec![a - side, b - side, b + side, a + side],
        bounds,
        color,
    );
}

/// Keep the shared drawing behind the frame as the tank enters and leaves.
pub(super) fn canvas(
    frame: &mut RenderFrame,
    layer: i32,
    bounds: Bounds,
) -> impl tank::Canvas + '_ {
    Arena {
        frame,
        layer,
        bounds,
    }
}

struct Arena<'a> {
    layer: i32,
    frame: &'a mut RenderFrame,
    bounds: Bounds,
}

impl tank::Canvas for Arena<'_> {
    fn polygon(&mut self, vertices: &[Vec2], color: RenderColor) {
        polygon(
            self.frame,
            self.layer,
            vertices.to_vec(),
            self.bounds,
            color,
        );
    }

    fn disc(&mut self, center: Vec2, radius: f32, color: RenderColor) {
        disc(self.frame, self.layer, center, radius, self.bounds, color);
    }
}

/// The losers blown apart: the smoke rising from each blast and trailing
/// each burning piece, the pieces themselves, glowing while they are hot,
/// and the fire over each blast.
fn wreck(frame: &mut RenderFrame, event: &TanksEvent, world: &PhysicsWorld, bounds: Bounds) {
    let scale = event.duel.placement().scale;
    let wreck = &event.wreck;
    // The smoke first, so the pieces show through it.
    for blast in &wreck.blasts {
        plume(frame, blast, event.tick, scale, bounds);
    }
    trail(frame, ARENA_LAYER, &wreck.puffs, event.tick, scale, bounds);
    for piece in &wreck.pieces {
        let motion = world.motion(piece.body).expect("a piece of a tank");
        let heat = piece.heat(event.tick);
        let color = if piece.crushed {
            mix(GLOW[0], TEAMS[piece.slot], 0.65)
        } else {
            glow(heat)
        };
        let at = |p: Vec2| motion.position + p.rotate_radians(motion.angle);
        match &piece.shape {
            Shape::Turret {
                radius,
                barrel,
                width,
            } => {
                disc(frame, ARENA_LAYER, motion.position, *radius, bounds, color);
                strip(
                    frame,
                    ARENA_LAYER,
                    motion.position,
                    at(Vec2::new(*barrel, 0.0)),
                    *width,
                    bounds,
                    color,
                );
            }
            Shape::Wheel { radius } => tank::wheel(
                &mut canvas(frame, ARENA_LAYER, bounds),
                motion.position,
                motion.angle,
                *radius,
                mix(TIRE, GLOW[1], heat),
                color,
            ),
            Shape::Hull { corners } => {
                let corners = corners.map(at);
                polygon(frame, ARENA_LAYER, corners.to_vec(), bounds, color);
                if piece.crushed {
                    for (i, &a) in corners.iter().enumerate() {
                        let b = corners[(i + 1) % corners.len()];
                        strip(frame, ARENA_LAYER, a, b, 0.07 * scale, bounds, POD_INSIDE);
                    }
                }
            }
        }
    }
    for blast in &wreck.blasts {
        fireball(frame, blast, event.tick, scale, bounds);
    }
}

/// The smoke a burning piece, a pod in flight or a jetpack left behind it,
/// on `layer`, each puff rising and spreading as it thins.
pub(super) fn trail(
    frame: &mut RenderFrame,
    layer: i32,
    puffs: &[Puff],
    tick: u64,
    scale: f32,
    bounds: Bounds,
) {
    for puff in puffs {
        let age = tick - puff.tick;
        if age >= TRAIL_LIFE {
            continue;
        }
        let t = age as f32 / TRAIL_LIFE as f32;
        let seconds = age as f32 / FIXED_HZ as f32;
        disc(
            frame,
            layer,
            puff.point + Vec2::Y * (0.8 * seconds * scale),
            (0.25 + 0.6 * t) * scale,
            bounds,
            faded(SMOKE, 0.35 * (1.0 - t)),
        );
    }
}

/// The losers' spacelings that got out: the smoke behind each pod in
/// flight, the pods, the beams that come down for the spacelings, and the
/// spacelings themselves, standing, tumbling or lying where they landed.
fn survivors(
    frame: &mut RenderFrame,
    event: &TanksEvent,
    world: &PhysicsWorld,
    bounds: Bounds,
    beam_bounds: Bounds,
) {
    let scale = event.duel.placement().scale;
    let survivors = &event.survivors;
    // A jetpack's smoke rises in front of the face, with the spaceling.
    trail(
        frame,
        SHOT_LAYER,
        &survivors.puffs,
        event.tick,
        scale,
        bounds,
    );
    let beaming = event.phase == EventPhase::BeamUp;
    for survivor in &survivors.out {
        let color = TEAMS[survivor.slot];
        // One climbing into its rebuilt tank sinks from view through the
        // hatch.
        let fade = if beaming {
            survivor.fade(event.phase_tick)
        } else {
            survivor.boarded(event.tick)
        };
        if let Some(pod) = survivor.pod {
            let motion = world.motion(pod).expect("a survivor's pod");
            // A pod the beam lifts out sealed fades as it goes.
            let alpha = if survivor.pod_lifted() {
                1.0 - fade
            } else {
                1.0
            };
            escape_pod(
                frame,
                motion,
                survivor.hatch(event.tick),
                [color, faded(POD_SHELL, alpha)],
                scale,
                bounds,
            );
            let detached = survivor.phase == Phase::Stranded
                && survivor.spaceling.is_none()
                && world.contains_entity(pod::POD_JET);
            if !detached
                && survivor.hatch(event.tick) > 0.
                && let Some(center) = world.center_of_mass(pod)
            {
                workshop::engine(frame, ARENA_LAYER, bounds, center, motion.angle, false);
            }
        }
        if beaming && survivor.phase == Phase::BeamedUp {
            rescue_beam(frame, survivor, event.phase_tick, scale, beam_bounds);
        }
        // The winner's beam comes down on a spaceling that surrendered and
        // draws it in, until the winner's own beam takes them up together.
        if !beaming && survivor.phase == Phase::Taken {
            let mut team = TEAMS[1 - survivor.slot];
            team.a = 0.16 + 0.06 * libm::sinf(event.tick as f32 * 0.4).abs();
            narrow_beam(
                frame,
                survivor.position - Vec2::Y * (0.6 * scale),
                (event.tick - survivor.since) as f32 / survivor::TAKE_DESCENT_TICKS as f32,
                team,
                scale,
                beam_bounds,
            );
        }
        let Some(spaceling) = &survivor.spaceling else {
            continue;
        };
        let motion = world
            .motion(spaceling.body())
            .expect("a survivor's spaceling");
        let seconds = (event.tick - survivor.since) as f32 / FIXED_HZ as f32;
        let flag = survivor.flag(event.tick);
        // A dodger runs until it stands clear, and waits there.
        let running = match survivor.phase {
            Phase::Running | Phase::Climbing | Phase::Fleeing | Phase::Returning => true,
            Phase::Dodging => survivor
                .shot
                .as_ref()
                .and_then(|shot| shot.dodge)
                .is_some_and(|dodge| !dodge.stopped),
            _ => false,
        };
        let hopping = survivor.phase == Phase::Hopping;
        let pose = Pose {
            look: None,
            hand: None,
            wave: (survivor.phase == Phase::Waving
                || (survivor.phase == Phase::BeamedUp && survivor.stood_up && flag == 0.0))
                .then_some(seconds),
            flag: (flag > 0.0).then(|| (flag, event.tick as f32 / FIXED_HZ as f32)),
            stride: running.then_some(seconds),
            jet: spaceling
                .jetpack()
                .filter(|p| hopping && p.active)
                .map(|p| p.burn_seconds),
            plant: None,
            swim: None,
        };
        // Rising out of view, it passes in front of the face, as the shells
        // do.
        let layer = if hopping { SHOT_LAYER } else { ARENA_LAYER };
        pilot(
            frame,
            layer,
            Pilot {
                motion,
                facing: survivor.facing,
                pose,
                color: faded(color, 1.0 - fade),
                scale,
            },
            bounds,
        );
    }
}

/// The beam that comes down on `survivor`, `phase_tick` ticks into the
/// beam-up, and lifts it out, in its team's color.
fn rescue_beam(
    frame: &mut RenderFrame,
    survivor: &Survivor,
    phase_tick: u64,
    scale: f32,
    bounds: Bounds,
) {
    let Some((_, from)) = survivor.lifted else {
        return;
    };
    let mut beam = TEAMS[survivor.slot];
    beam.a = 0.16 + 0.06 * libm::sinf(phase_tick as f32 * 0.4).abs();
    narrow_beam(
        frame,
        Vec2::new(survivor.position.x, from.position.y - 0.6 * scale),
        phase_tick as f32 / survivor::RESCUE_DESCENT_TICKS as f32,
        beam,
        scale,
        bounds,
    );
}

/// A beam narrower than a tank's, `descent` of the way down from the top of
/// the view to a spaceling's `feet`.
pub(super) fn narrow_beam(
    frame: &mut RenderFrame,
    feet: Vec2,
    descent: f32,
    beam: RenderColor,
    scale: f32,
    bounds: Bounds,
) {
    let width = 0.75 * scale;
    let bottom = bounds.max.y - (bounds.max.y - feet.y) * descent.min(1.0);
    polygon(
        frame,
        ARENA_LAYER,
        vec![
            Vec2::new(feet.x - width, bottom),
            Vec2::new(feet.x + width, bottom),
            Vec2::new(feet.x + width, bounds.max.y),
            Vec2::new(feet.x - width, bounds.max.y),
        ],
        bounds,
        beam,
    );
}

/// An escape pod at `motion`, its hatch `open` from shut to wide open: a
/// shell with a band of its team's color and a porthole, and once open the
/// dark inside and the hatch swung back on its hinge.
fn escape_pod(
    frame: &mut RenderFrame,
    motion: BodyMotion,
    open: f32,
    [team, shell]: [RenderColor; 2],
    scale: f32,
    bounds: Bounds,
) {
    let at = |p: Vec2| motion.position + (p * scale).rotate_radians(motion.angle);
    let hinge = pod::HINGE;
    let [body, hatch]: [Vec<Vec2>; 2] = {
        let (low, high): (Vec<Vec2>, Vec<Vec2>) =
            pod::POD.iter().partition(|corner| corner.y <= hinge.y);
        [low, high]
    };
    // The lower shell, closed across at the hinge's height.
    polygon(
        frame,
        ARENA_LAYER,
        body.iter().map(|&p| at(p)).collect(),
        bounds,
        shell,
    );
    polygon(
        frame,
        ARENA_LAYER,
        [
            Vec2::new(hinge.x, -0.22),
            Vec2::new(-hinge.x, -0.22),
            Vec2::new(-hinge.x, -0.08),
            Vec2::new(hinge.x, -0.08),
        ]
        .map(at)
        .to_vec(),
        bounds,
        faded(team, shell.a),
    );
    // The dome, with the hinge's corners, swung back about the hinge.
    let mut dome = vec![Vec2::new(-hinge.x, hinge.y)];
    dome.extend(hatch);
    dome.push(hinge);
    if open > 0.0 {
        polygon(
            frame,
            ARENA_LAYER,
            dome.iter().map(|&p| at(p)).collect(),
            bounds,
            POD_INSIDE,
        );
    }
    let swung = |p| pod::swung(p, open);
    polygon(
        frame,
        ARENA_LAYER,
        dome.iter().map(|&p| at(swung(p))).collect(),
        bounds,
        shell,
    );
    disc(
        frame,
        ARENA_LAYER,
        at(swung(Vec2::new(0.0, 0.24))),
        0.11 * scale,
        bounds,
        faded(VISOR, shell.a),
    );
}

/// What a spaceling does with its arms and legs: waves, `wave` seconds into
/// a wave; holds up a white flag, from down to all the way up, `flag`
/// seconds into the event; runs, `stride` seconds into its run; or plants a
/// flag beside it, its arm out to the stick as far as `plant` says.
#[derive(Clone, Copy, Default)]
pub(super) struct Pose {
    pub look: Option<Vec2>,
    pub wave: Option<f32>,
    pub flag: Option<(f32, f32)>,
    pub stride: Option<f32>,
    /// Seconds into a swim. Both hands scull as the legs kick in turn.
    pub swim: Option<f32>,
    /// Seconds into a jetpack hop.
    pub jet: Option<f32>,
    pub plant: Option<f32>,
    pub hand: Option<Vec2>,
}

pub(super) struct Pilot {
    pub motion: BodyMotion,
    pub facing: f32,
    pub pose: Pose,
    pub color: RenderColor,
    pub scale: f32,
}

/// Both a survivor in the fight and a visitor on the digits wear this suit.
pub(super) fn pilot(frame: &mut RenderFrame, layer: i32, pilot: Pilot, bounds: Bounds) {
    creature_art::Sprite::Spaceling.with_art(|art| draw_pilot(frame, layer, pilot, bounds, art));
}

const PIXELS: f32 = 16.0;
pub(super) const SUIT_PIXEL: f32 = survivor::SUIT_SCALE / PIXELS;

/// Sample the actual running, waving and jetpack poses. Only the studio
/// camera zooms in. The pilot and its joints keep their usual dimensions.
pub(super) fn preview_pilot(
    frame: &mut RenderFrame,
    art: &creature_art::Artwork,
    sample: creature_art::Pose,
) {
    let facing = if sample.left { -1.0 } else { 1.0 };
    let mut pose = Pose::default();
    let mut position = Vec2::ZERO;
    let mut angle = 0.0;
    if sample.accessory {
        let phase = sample.motion.unwrap_or(0.0);
        pose.jet = Some(phase / TAU);
        position.y = (4.0 + 1.5 * libm::sinf(phase)) * SUIT_PIXEL;
        angle = -facing * (0.12 + 0.06 * libm::sinf(phase));
    } else if let Some(phase) = sample.motion {
        if phase < PI {
            pose.stride = Some(phase / PI * 3.0 / STRIDE_HZ);
        } else {
            pose.wave = Some((phase - PI) / PI);
        }
    }
    let pilot = Pilot {
        motion: BodyMotion {
            position,
            angle,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
        facing,
        pose,
        color: TEAMS[0],
        scale: 1.0,
    };
    let extent = Vec2::new(1.0, 1.0);
    draw_pilot(
        frame,
        CREATURE_LAYER,
        pilot,
        Bounds {
            min: -extent,
            max: extent,
        },
        Some(art),
    );
}

fn draw_pilot(
    frame: &mut RenderFrame,
    layer: i32,
    pilot: Pilot,
    bounds: Bounds,
    art: Option<&creature_art::Artwork>,
) {
    let Pilot {
        motion,
        facing,
        pose,
        color,
        scale,
    } = pilot;
    let size = survivor::SUIT_SCALE * scale;
    let at =
        |x: f32, y: f32| motion.position + (Vec2::new(x, y) * size).rotate_radians(motion.angle);
    let legs = faded(SUIT, color.a);
    // A planted foot ends on the support, including a low step.
    let sole = -survivor::spec(scale).half_height() / size;
    for side in [-1.0, 1.0] {
        // Running, each leg swings forward and back, half a stride behind
        // the other, and lifts its foot as it comes forward.
        let foot = match (pose.swim, pose.stride) {
            (Some(seconds), _) => {
                let kick = side * libm::sinf(seconds * TAU * 1.8);
                at(side * 0.24 + facing * 0.18 * kick, -0.72 + 0.15 * kick)
            }
            (_, Some(seconds)) => {
                let swing = libm::sinf(seconds * TAU * STRIDE_HZ + (side + 1.0) * FRAC_PI_2);
                at(
                    side * 0.06 + facing * 0.3 * swing,
                    sole + 0.15 * swing.max(0.0),
                )
            }
            _ => at(side * 0.12, sole),
        };
        strip(
            frame,
            layer,
            at(side * 0.1, -0.15),
            foot,
            0.14 * size,
            bounds,
            legs,
        );
        let shoulder = at(side * 0.2, 0.3);
        if side == facing
            && let Some(hand) = pose.hand
        {
            strip(frame, layer, shoulder, hand, 0.16 * size, bounds, color);
            continue;
        }
        // An arm's angle from the body's side, out across the way it faces
        // on this side and up from straight down.
        let arm = |lift: f32| {
            let angle = if side > 0.0 { lift } else { PI - lift };
            shoulder + Vec2::from_radians(angle + motion.angle) * (0.5 * size)
        };
        let hand = match (pose.flag, pose.wave, pose.stride, pose.swim) {
            // The arm on the side it faces holds the flag, rising from its
            // side to high over its head.
            (Some((raised, _)), _, _, _) if side == facing => arm(-1.2 + 2.5 * raised),
            // The arm on the side it faces, raised and waving.
            (_, Some(seconds), _, _) if side == facing => {
                let swing = 0.35 * libm::sinf(seconds * TAU * 2.0);
                arm(FRAC_PI_2 - 0.45 - swing)
            }
            (_, _, _, Some(seconds)) => arm(-0.2 + 0.75 * libm::cosf(seconds * TAU * 1.8)),
            // Running, the arms swing against the legs.
            (_, _, Some(seconds), _) => {
                let swing = libm::sinf(seconds * TAU * STRIDE_HZ + (side + 1.0) * FRAC_PI_2);
                arm(-FRAC_PI_2 - side * facing * 0.6 * swing)
            }
            // The arm on the side it faces goes out to the stick it plants.
            _ if side == facing && pose.plant.is_some() => {
                arm(-1.2 + 1.1 * pose.plant.unwrap_or(0.0))
            }
            _ => at(side * 0.36, -0.12),
        };
        strip(frame, layer, shoulder, hand, 0.13 * size, bounds, color);
        if let Some((_, seconds)) = pose.flag
            && side == facing
        {
            white_flag(
                frame,
                layer,
                hand,
                motion.angle,
                facing,
                seconds,
                size,
                bounds,
                color.a,
            );
        }
    }
    // A jetpack on its back, and the flame it rises on, flickering.
    if let Some(seconds) = pose.jet {
        let back = -facing;
        polygon(
            frame,
            layer,
            [(0.24, -0.12), (0.42, -0.12), (0.42, 0.34), (0.24, 0.34)]
                .map(|(x, y)| at(back * x, y))
                .to_vec(),
            bounds,
            faded(POD_SHELL, color.a),
        );
        let flicker = 0.8 + 0.2 * libm::sinf(seconds * TAU * 9.0);
        for (half, length, flame) in [(0.1, 1.4, FLAME), (0.05, 0.7, FLAME_CORE)] {
            polygon(
                frame,
                layer,
                vec![
                    at(back * (0.33 - half), -0.14),
                    at(back * (0.33 + half), -0.14),
                    at(back * 0.33, -0.14 - length * flicker),
                ],
                bounds,
                faded(flame, color.a),
            );
        }
    }
    // The PNG covers only the rigid helmet and torso. Arms keep their team
    // color and can reach the very same flag, tool or workpiece as before.
    if let Some(art) = art {
        let corner = |x: usize, y: usize| {
            at(
                pose.look.map_or(facing, |v| {
                    if v.x.abs() < 0.2 {
                        facing
                    } else {
                        v.x.signum()
                    }
                }) * (x as f32 - 6.0)
                    / PIXELS,
                (15.0 - y as f32) / PIXELS,
            )
        };
        art.strips(0, |start, end, y, ink| {
            let (points, n) = crate::presentation::clip_quad(
                [
                    corner(start, y),
                    corner(end, y),
                    corner(end, y + 1),
                    corner(start, y + 1),
                ],
                bounds,
            );
            if n >= 3 {
                frame.push_primitive(
                    layer,
                    RenderPrimitive::Polygon(RenderPolygon::filled(
                        points[..n]
                            .iter()
                            .map(|p| RenderPoint::new(p.x, p.y))
                            .collect(),
                        faded(ink, color.a),
                    )),
                );
            }
        });
        return;
    }
    polygon(
        frame,
        layer,
        [(-0.23, -0.2), (0.23, -0.2), (0.26, 0.4), (-0.26, 0.4)]
            .map(|(x, y)| at(x, y))
            .to_vec(),
        bounds,
        color,
    );
    disc(frame, layer, at(0.0, 0.63), 0.25 * size, bounds, legs);
    disc(
        frame,
        layer,
        pose.look.map_or_else(
            || at(facing * 0.1, 0.65),
            |v| at(0.1 * v.x, 0.63 + 0.1 * v.y),
        ),
        0.14 * size,
        bounds,
        faded(VISOR, color.a),
    );
}

/// A white flag held up in a spaceling's `hand`, its stick upright with the
/// spaceling's body at `angle`, and its cloth out the way the spaceling
/// faces, fluttering `seconds` into the event.
#[allow(clippy::too_many_arguments)]
fn white_flag(
    frame: &mut RenderFrame,
    layer: i32,
    hand: Vec2,
    angle: f32,
    facing: f32,
    seconds: f32,
    size: f32,
    bounds: Bounds,
    alpha: f32,
) {
    let up = Vec2::Y.rotate_radians(angle) * size;
    let out = Vec2::X.rotate_radians(angle) * (facing * size);
    let top = hand + up * 1.35;
    strip(
        frame,
        layer,
        hand - up * 0.25,
        top,
        0.09 * size,
        bounds,
        faded(STICK, alpha),
    );
    let flutter = |phase: f32| up * (0.08 * libm::sinf(seconds * TAU * 2.5 + phase));
    polygon(
        frame,
        layer,
        vec![
            top,
            top + out * 0.8 + flutter(0.0),
            top - up * 0.5 + out * 0.8 + flutter(0.9),
            top - up * 0.5,
        ],
        bounds,
        faded(FLAG, alpha),
    );
}

/// The smoke a blast sends up from the wreck, each puff rising and spreading
/// as it thins, the whole plume leaning with the wind.
fn plume(frame: &mut RenderFrame, blast: &Blast, tick: u64, scale: f32, bounds: Bounds) {
    let age = tick - blast.tick;
    let wind = (unit(blast.pattern, 0) - 0.5) * 0.8;
    for puff in 0..PLUME_PUFFS {
        let Some(life) = age.checked_sub(4 + puff * PLUME_EVERY) else {
            break;
        };
        if life >= PLUME_LIFE {
            continue;
        }
        let t = life as f32 / PLUME_LIFE as f32;
        let seconds = life as f32 / FIXED_HZ as f32;
        let rise = 1.1 + 0.6 * unit(blast.pattern, 2 * puff + 1);
        let side = (unit(blast.pattern, 2 * puff + 2) - 0.5) * 1.2;
        disc(
            frame,
            ARENA_LAYER,
            blast.point + Vec2::new(side + wind * seconds, 0.4 + rise * seconds) * scale,
            (0.55 + 1.5 * t) * scale,
            bounds,
            faded(SMOKE, 0.4 * (1.0 - t) * (life as f32 / 10.0).min(1.0)),
        );
    }
}

/// The fire over a blast: a flash, lobes of burning fuel that swell and rise
/// as they burn out, and the white-hot heart of it.
fn fireball(frame: &mut RenderFrame, blast: &Blast, tick: u64, scale: f32, bounds: Bounds) {
    let age = tick - blast.tick;
    if age >= FIREBALL_TICKS {
        return;
    }
    let t = age as f32 / FIREBALL_TICKS as f32;
    let seconds = age as f32 / FIXED_HZ as f32;
    if age < 8 {
        let flash = age as f32 / 8.0;
        disc(
            frame,
            SHOT_LAYER,
            blast.point,
            (2.4 + 1.2 * flash) * scale,
            bounds,
            RenderColor::rgba(1.0, 0.96, 0.82, 0.8 * (1.0 - flash)),
        );
    }
    for lobe in 0..5 {
        let direction =
            Vec2::from_radians(TAU * (lobe as f32 + unit(blast.pattern, 40 + lobe)) / 5.0);
        let reach = (0.5 + 0.7 * unit(blast.pattern, 50 + lobe)) * (0.4 + t);
        let size = 0.8 + 0.4 * unit(blast.pattern, 60 + lobe);
        let color = mix(
            RenderColor::rgb(1.0, 0.82, 0.36),
            RenderColor::rgb(0.86, 0.26, 0.07),
            t,
        );
        disc(
            frame,
            SHOT_LAYER,
            blast.point + (direction * reach + Vec2::Y * (1.4 * seconds)) * scale,
            (0.6 + 1.3 * t.sqrt()) * size * scale,
            bounds,
            faded(color, 0.85 * (1.0 - t).powi(2)),
        );
    }
    if age < 20 {
        let heart = age as f32 / 20.0;
        disc(
            frame,
            SHOT_LAYER,
            blast.point + Vec2::Y * (seconds * scale),
            (1.2 - 0.6 * heart) * scale,
            bounds,
            RenderColor::rgba(1.0, 0.95, 0.7, 0.9 * (1.0 - heart)),
        );
    }
}

pub(super) fn render(
    frame: &mut RenderFrame,
    event: &TanksEvent,
    world: &PhysicsWorld,
    layout: Layout,
) {
    // The battlefield is drawn behind the face, up to the canopy; transporter
    // and rescue beams originate from the underside of the clock face so they
    // never cross the standing digits. Shells and their bursts fly in front.
    let bounds = Bounds {
        min: Vec2::new(layout.bounds_min.x + layout.frame_width, layout.floor_y),
        max: Vec2::new(layout.bounds_max.x - layout.frame_width, layout.canopy_y),
    };
    let beam_bounds = Bounds {
        max: Vec2::new(bounds.max.x, layout.face_origin.y),
        ..bounds
    };
    let scale = event.duel.placement().scale;
    for field in event.duel.terrain() {
        let motion = world.motion(field.assembly.body()).expect("owned terrain");
        let transform = |p: Vec2| motion.position + p.rotate_radians(motion.angle);
        for chunk in field.geometry.chunks() {
            for rect in &chunk.rectangles {
                let center = rect.local_center(&field.terrain);
                let half = rect.half_extents(&field.terrain);
                polygon(
                    frame,
                    ARENA_LAYER,
                    [
                        Vec2::new(-half.x, -half.y),
                        Vec2::new(half.x, -half.y),
                        half,
                        Vec2::new(-half.x, half.y),
                    ]
                    .map(|p| transform(center + p))
                    .to_vec(),
                    bounds,
                    EARTH,
                );
            }
            for patch in &chunk.polygons {
                polygon(
                    frame,
                    ARENA_LAYER,
                    patch.vertices.iter().map(|p| transform(*p)).collect(),
                    bounds,
                    EARTH,
                );
            }
        }
    }
    for grain in event.duel.grains().chain(event.converted.iter()) {
        let motion = world.motion(grain.body()).expect("owned grain");
        if let Some(vertices) = grain.shape().vertices(grain.radius()) {
            polygon(
                frame,
                ARENA_LAYER,
                vertices
                    .into_iter()
                    .map(|p| motion.position + p.rotate_radians(motion.angle))
                    .collect(),
                bounds,
                GRAIN,
            );
        } else {
            disc(
                frame,
                ARENA_LAYER,
                motion.position,
                grain.radius(),
                bounds,
                GRAIN,
            );
        }
    }
    if event.phase != EventPhase::Raising {
        for (slot, tank) in event
            .duel
            .tanks(world)
            .into_iter()
            .enumerate()
            .filter(|(_, tank)| tank.present)
        {
            let mut color = if tank.health > 0.0 {
                TEAMS[slot]
            } else {
                RenderColor::rgb(0.28, 0.28, 0.25)
            };
            color.a = match event.phase {
                EventPhase::BeamDown => (event.phase_tick as f32 / BEAM_DOWN_TICKS as f32).max(0.1),
                EventPhase::BeamUp => 1.0 - event.phase_tick as f32 / BEAM_UP_TICKS as f32,
                _ => 1.0,
            };
            if matches!(event.phase, EventPhase::BeamDown | EventPhase::BeamUp) {
                let mut beam = TEAMS[slot];
                beam.a = 0.14 + 0.06 * libm::sinf(event.phase_tick as f32 * 0.4).abs();
                let width = 2.1 * scale;
                let x = tank.motion.position.x;
                let bottom = if event.phase == EventPhase::BeamDown {
                    event.landing(slot).y
                } else {
                    tank.motion.position.y
                };
                // The winner's beam widens to take up a spaceling it has
                // drawn to its side.
                let (mut left, mut right) = (x - width, x + width);
                if event.phase == EventPhase::BeamUp
                    && let Some(taken) = event.survivors.taken()
                    && taken.slot != slot
                {
                    let reach = (taken.position.x - x).abs() + 0.75 * scale;
                    if taken.position.x < x {
                        left = left.min(x - reach);
                    } else {
                        right = right.max(x + reach);
                    }
                }
                polygon(
                    frame,
                    ARENA_LAYER,
                    vec![
                        Vec2::new(left, bottom),
                        Vec2::new(right, bottom),
                        Vec2::new(right, beam_bounds.max.y),
                        Vec2::new(left, beam_bounds.max.y),
                    ],
                    beam_bounds,
                    beam,
                );
            }
            let local =
                |p: Vec2| tank.motion.position + (p * scale).rotate_radians(tank.motion.angle);
            let gear = event
                .duel
                .running_gear(world, slot)
                .expect("a present tank's running gear");
            let drawing = tank::Drawing {
                center: tank.motion.position,
                angle: tank.motion.angle,
                half_extents: gear.hull_half_extents,
                wheels: gear.wheels.map(|w| (w.position, w.angle)),
                wheel_radius: gear.wheel_radius,
                frame_integrity: tank.frame_integrity,
                barrel: if event.phase == EventPhase::BeamDown {
                    [local(Vec2::Y), local(Vec2::Y * 3.5)]
                } else {
                    tank.barrel
                },
                color,
            };
            drawing.hull(&mut canvas(frame, ARENA_LAYER, bounds));
            // A tank rebuilt from its dirt shows the dirt in patches across
            // its hull, where the cells went back in.
            if event
                .rebuild
                .as_ref()
                .is_some_and(|rebuild| rebuild.slot == slot && rebuild.stage == Stage::Rebuilt)
            {
                let patch = faded(mix(color, GRAIN, 0.6), color.a);
                for index in 0..12 {
                    if unit(event.seed, index) >= 0.45 {
                        continue;
                    }
                    // Keep the two outer patches inside the sloping ends.
                    let middle = Vec2::new(
                        -1.0 + 0.4 * (index % 6) as f32,
                        if index < 6 { -0.25 } else { 0.25 },
                    );
                    polygon(
                        frame,
                        ARENA_LAYER,
                        [
                            Vec2::new(-0.18, -0.2),
                            Vec2::new(0.18, -0.2),
                            Vec2::new(0.18, 0.2),
                            Vec2::new(-0.18, 0.2),
                        ]
                        .map(|corner| local(middle + corner))
                        .to_vec(),
                        bounds,
                        patch,
                    );
                }
            }
            drawing.gear(&mut canvas(frame, ARENA_LAYER, bounds));
        }
    }
    wreck(frame, event, world, bounds);
    survivors(frame, event, world, bounds, beam_bounds);
    for shell in event.duel.shells() {
        disc(
            frame,
            SHOT_LAYER,
            shell.position,
            0.24 * scale,
            bounds,
            RenderColor::rgb(1.0, 0.91, 0.62),
        );
    }
    // The duel's flashes stop with it once the fight is over, and Clock
    // times a parting shell's.
    let parting = event.survivors.out.iter().filter_map(|survivor| {
        let (point, tick) = survivor.shot.as_ref()?.landed?;
        Some((point?, event.tick - tick))
    });
    for (point, age) in event
        .duel
        .flashes()
        .filter(|_| event.result.is_none())
        .chain(parting)
        .filter(|(_, age)| *age < FLASH_TICKS)
    {
        let t = age as f32 / FLASH_TICKS as f32;
        disc(
            frame,
            SHOT_LAYER,
            point,
            (0.5 + 2.0 * t) * scale,
            bounds,
            RenderColor::rgba(1.0, 0.65, 0.18, 0.6 * (1.0 - t)),
        );
    }
}
