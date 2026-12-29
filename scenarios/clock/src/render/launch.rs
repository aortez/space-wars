//! Draw the elevated timber launch trestle, pegged cradle guides, live
//! refillable propellant tank, workshop floorboards, salvaged pod thruster,
//! and blazing ascent plume all the way past the Clock digits and out the top
//! of the frame.
use super::{
    tanks::{canvas, disc, polygon, strip},
    workshop, *,
};
use crate::{
    presentation::Bounds,
    stranded::{
        Scene, Stranded,
        launch::{
            HeavyMonument, LEFT_TRESTLE_PARTS, RIGHT_TRESTLE_PARTS, RecoveryDrop,
            heavy::{
                CANOPY_HALF, CLOCK_FOUNDRY_HALF, ClockCanopy, HEAVY_LEFT_PARTS, HEAVY_RIGHT_PARTS,
                HeavyAscent, RECOVERY_POD_HALF, STARSHIP_CORE_HALF,
            },
        },
    },
};
use engine_core::workshop::{self as tools, BRASS, EDGE, STEEL};
use engine_rapier::{
    spaceling::joinery::heavy_launch::SLED_COLLIDER_BOXES,
    thruster::{self, PropellantTank, TankSpec, Thruster, ThrusterSpec, tank},
    tree::LooseWood,
    world::{BodyId, JointId, PhysicsWorld},
};

const TIMBER_BODY: RenderColor = RenderColor::rgb(0.47, 0.30, 0.16);
const TIMBER_TRIM: RenderColor = RenderColor::rgb(0.32, 0.19, 0.09);
const BOARD_BODY: RenderColor = RenderColor::rgb(0.62, 0.43, 0.24);
const ORE_GOLD: RenderColor = RenderColor::rgb(0.86, 0.67, 0.20);
const ORE_TRIM: RenderColor = RenderColor::rgb(0.46, 0.33, 0.08);
const FOUNDRY_STEEL: RenderColor = RenderColor::rgb(0.24, 0.28, 0.33);
const FOUNDRY_BED: RenderColor = RenderColor::rgb(0.11, 0.13, 0.16);
const CANOPY_STANCHION: RenderColor = RenderColor::rgb(0.20, 0.25, 0.31);
const CANOPY_BRACE: RenderColor = RenderColor::rgb(0.32, 0.39, 0.46);
const CANOPY_SHIELD: RenderColor = RenderColor::rgb(0.24, 0.30, 0.36);
const CANOPY_CAP: RenderColor = RenderColor::rgb(0.36, 0.43, 0.50);
const MOLTEN_GLOW: RenderColor = RenderColor::rgba(1.0, 0.56, 0.12, 0.94);
const MOLTEN_CORE: RenderColor = RenderColor::rgba(1.0, 0.92, 0.62, 0.98);
const TANK_SHELL: RenderColor = RenderColor::rgb(0.36, 0.42, 0.48);
const TANK_WINDOW: RenderColor = RenderColor::rgb(0.10, 0.14, 0.18);
const SLED_STEEL: RenderColor = RenderColor::rgb(0.28, 0.33, 0.38);
const BOOSTER_BODY: RenderColor = RenderColor::rgb(0.32, 0.36, 0.41);
const CORE_CHASSIS: RenderColor = RenderColor::rgb(0.76, 0.80, 0.85);
const CORE_WING_BLUE: RenderColor = RenderColor::rgb(0.20, 0.56, 0.95);
const CORE_WING_ORANGE: RenderColor = RenderColor::rgb(0.95, 0.45, 0.16);
const FUEL_CYAN: RenderColor = RenderColor::rgb(0.24, 0.90, 0.88);
const PLASMA_OUTER: RenderColor = RenderColor::rgba(0.24, 0.78, 1.0, 0.92);
const PLASMA_CORE: RenderColor = RenderColor::rgba(0.92, 0.98, 1.0, 0.98);
const AMBER: RenderColor = RenderColor::rgb(1.0, 0.78, 0.25);
const FLAME_OUTER: RenderColor = RenderColor::rgba(1.0, 0.48, 0.12, 0.92);
const FLAME_CORE: RenderColor = RenderColor::rgba(1.0, 0.94, 0.72, 0.98);

fn draw_box(
    frame: &mut RenderFrame,
    bounds: Bounds,
    center: Vec2,
    angle: f32,
    half: Vec2,
    fill: RenderColor,
    trim: Option<RenderColor>,
) {
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
    .map(|local| center + local.rotate_radians(angle));
    if let Some(border) = trim {
        polygon(frame, CREATURE_LAYER, corners.to_vec(), bounds, border);
        let inset = Vec2::new(
            (half.x - 0.025).max(half.x * 0.65),
            (half.y - 0.025).max(half.y * 0.65),
        );
        let inner = [
            Vec2::new(-inset.x, -inset.y),
            Vec2::new(inset.x, -inset.y),
            Vec2::new(inset.x, inset.y),
            Vec2::new(-inset.x, inset.y),
        ]
        .map(|local| center + local.rotate_radians(angle));
        polygon(frame, CREATURE_LAYER, inner.to_vec(), bounds, fill);
    } else {
        polygon(frame, CREATURE_LAYER, corners.to_vec(), bounds, fill);
    }
}

fn draw_timber(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    wood: LooseWood,
    fill: RenderColor,
) {
    let Some(pose) = world.motion(wood.body) else {
        return;
    };
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        wood.half,
        fill,
        Some(TIMBER_TRIM),
    );
}

fn draw_bolt(frame: &mut RenderFrame, bounds: Bounds, at: Vec2, angle: f32, length: f32) {
    let axis = Vec2::from_radians(angle);
    let foot = at - axis * (length * 0.5);
    let head = at + axis * (length * 0.5);
    strip(frame, CREATURE_LAYER, foot, head, 0.08, bounds, STEEL);
    strip(frame, CREATURE_LAYER, foot, head, 0.045, bounds, BRASS);
    disc(frame, CREATURE_LAYER, head, 0.055, bounds, STEEL);
    disc(frame, CREATURE_LAYER, head, 0.032, bounds, EDGE);
}

pub(super) fn render(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    pilot: &Stranded,
    bounds: Bounds,
) {
    let layer = CREATURE_LAYER;
    if let Some(prep) = &pilot.launch_prep {
        if let Some((entry, progress)) = prep.saw_progress() {
            tools::saw(
                &mut canvas(frame, layer, bounds),
                entry,
                Vec2::X * pilot.facing,
                progress,
            );
        }
        if let Some((foot, _)) = world.connection_pose(prep.stand.foot)
            && let Some(head) = prep.stand.peg_head(world)
        {
            strip(frame, layer, foot, head, 0.09, bounds, STEEL);
            strip(frame, layer, foot, head, 0.052, bounds, BRASS);
            disc(frame, layer, head, 0.067, bounds, STEEL);
            disc(frame, layer, head, 0.04, bounds, EDGE);
        }
        if let Some(pose) = world.motion(prep.jet.body()) {
            workshop::engine(frame, layer, bounds, pose.position, pose.angle, false);
            if let Some((root, angle)) = world.connection_pose(prep.stand.clamp) {
                tools::clamp(
                    &mut canvas(frame, layer, bounds),
                    root,
                    angle,
                    pose.angle,
                    thruster::HALF,
                );
            }
        }
        return;
    }
    let Some(pad) = &pilot.launch else {
        return;
    };

    // 1. Compound timber trestle bents (piers + split deck sills), cheek, and cradle guides.
    if let Some(pose) = world.motion(pad.trestles[0]) {
        for &(offset, half) in &LEFT_TRESTLE_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    if let Some(pose) = world.motion(pad.trestles[1]) {
        for &(offset, half) in &RIGHT_TRESTLE_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    draw_timber(frame, world, bounds, pad.cheek, TIMBER_BODY);
    for guide in pad.cradle.guides {
        draw_timber(frame, world, bounds, guide.timber, BOARD_BODY);
    }

    // 2. Structural floor bolts and pegged guide pins.
    for pin in pad.trestle_pins {
        if let Some((root, angle)) = world.connection_pose(pin) {
            draw_bolt(frame, bounds, root, angle, 0.24);
        }
    }
    for guide in pad.cradle.guides {
        if let Some((root, angle)) = world.connection_pose(guide.foot) {
            draw_bolt(frame, bounds, root, angle, 0.24);
        }
    }

    // 3. Remaining loose workshop floorboards staged on the loading deck.
    for &board in &pad.feedstock {
        draw_timber(frame, world, bounds, board, BOARD_BODY);
    }

    // 4. PropellantTank with live cyan fuel sight-glass (follows the rocket up!).
    if let Some(pose) = world.motion(pad.tank.body()) {
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            tank::HALF,
            TANK_SHELL,
            Some(EDGE),
        );
        let up = Vec2::from_radians(pose.angle);
        let across = Vec2::new(-up.y, up.x);
        // Brass end collars.
        for sign in [-1.0_f32, 1.0] {
            let cap = pose.position + up * (sign * (tank::HALF.x - 0.025));
            strip(
                frame,
                layer,
                cap - across * (tank::HALF.y - 0.01),
                cap + across * (tank::HALF.y - 0.01),
                0.04,
                bounds,
                BRASS,
            );
        }
        // Sight-glass slot + live fuel column.
        let glass_half = Vec2::new(tank::HALF.x * 0.62, tank::HALF.y * 0.40);
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            glass_half,
            TANK_WINDOW,
            None,
        );
        let fill = (pad.tank.fuel() / pad.tank.capacity()).clamp(0.0, 1.0);
        if fill > 0.01 {
            let filled_half_x = glass_half.x * fill;
            let fill_center = pose.position - up * (glass_half.x - filled_half_x);
            draw_box(
                frame,
                bounds,
                fill_center,
                pose.angle,
                Vec2::new(filled_half_x, glass_half.y * 0.78),
                FUEL_CYAN,
                None,
            );
        }
    }

    // 5. Salvaged pod thruster + blazing exhaust plume + nose clamp.
    if let Some(pose) = world.motion(pad.jet.body()) {
        let hot = pad
            .last_pulse
            .is_some_and(|tick| pilot.age.saturating_sub(tick) < 45);
        if pad.firing || pad.last_pulse == Some(pilot.age) {
            let out = -Vec2::from_radians(pose.angle);
            workshop::exhaust(
                frame,
                bounds,
                pose.position + out * thruster::HALF.x,
                out,
                pad.fired,
            );
        }
        workshop::engine(frame, layer, bounds, pose.position, pose.angle, hot);
        if let Some((root, angle)) = world.connection_pose(pad.cradle.clamp) {
            tools::clamp(
                &mut canvas(frame, layer, bounds),
                root,
                angle,
                pose.angle,
                thruster::HALF,
            );
        }
    }

    // 6. Active tool work progress indicator at the pilot's hand.
    if let Some(hand) = pad.tool.hand() {
        let progress = pad.tool.progress().clamp(0.0, 1.0);
        let color = if pad.tool.pressing_fuel() {
            FUEL_CYAN
        } else {
            AMBER
        };
        disc(frame, layer, hand, 0.06 + 0.05 * progress, bounds, color);
    }
}

fn draw_heavy_plume(
    frame: &mut RenderFrame,
    bounds: Bounds,
    nozzle: Vec2,
    out: Vec2,
    fired: u64,
    scale: f32,
) {
    let across = Vec2::new(-out.y, out.x);
    let flicker = 1.0 + 0.12 * libm::sinf(fired as f32 * 0.9);
    let len = 2.15 * scale * flicker;
    let width = 0.22 * scale;
    let outer = vec![
        nozzle - across * width,
        nozzle + across * width,
        nozzle + out * len,
    ];
    polygon(frame, CREATURE_LAYER, outer, bounds, FLAME_OUTER);
    let inner = vec![
        nozzle - across * (width * 0.55),
        nozzle + across * (width * 0.55),
        nozzle + out * (len * 0.62),
    ];
    polygon(frame, CREATURE_LAYER, inner, bounds, FLAME_CORE);
}

fn draw_starship_plume(
    frame: &mut RenderFrame,
    bounds: Bounds,
    nozzle: Vec2,
    out: Vec2,
    fired: u64,
) {
    let across = Vec2::new(-out.y, out.x);
    let flicker = 1.0 + 0.14 * libm::sinf(fired as f32 * 1.15);
    let len = 2.40 * flicker;
    let width = 0.26;
    let outer = vec![
        nozzle - across * width,
        nozzle + across * width,
        nozzle + out * len,
    ];
    polygon(frame, CREATURE_LAYER, outer, bounds, PLASMA_OUTER);
    let inner = vec![
        nozzle - across * (width * 0.52),
        nozzle + across * (width * 0.52),
        nozzle + out * (len * 0.66),
    ];
    polygon(frame, CREATURE_LAYER, inner, bounds, PLASMA_CORE);
}

fn draw_foundry(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    hearth: LooseWood,
    foundry_pin: JointId,
    smelting: bool,
    progress: f32,
    cast_flash: f32,
) {
    let Some(pose) = world.motion(hearth.body) else {
        return;
    };
    let half = CLOCK_FOUNDRY_HALF;
    let up = Vec2::Y.rotate_radians(pose.angle);
    let right = Vec2::X.rotate_radians(pose.angle);
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        half,
        FOUNDRY_STEEL,
        Some(EDGE),
    );
    // Recessed crucible hearth bed + brass induction rails.
    draw_box(
        frame,
        bounds,
        pose.position + up * 0.03,
        pose.angle,
        Vec2::new(half.x * 0.76, half.y * 0.52),
        FOUNDRY_BED,
        None,
    );
    for sign in [-1.0_f32, 1.0] {
        let rail = pose.position + right * (sign * (half.x - 0.10));
        strip(
            frame,
            CREATURE_LAYER,
            rail - up * (half.y - 0.01),
            rail + up * (half.y + 0.02),
            0.06,
            bounds,
            BRASS,
        );
    }
    if smelting {
        let glow_w = half.x * (0.35 + 0.40 * progress.clamp(0.0, 1.0));
        draw_box(
            frame,
            bounds,
            pose.position + up * 0.04,
            pose.angle,
            Vec2::new(glow_w, half.y * 0.44),
            MOLTEN_GLOW,
            None,
        );
        draw_box(
            frame,
            bounds,
            pose.position + up * 0.06,
            pose.angle,
            Vec2::new(glow_w * 0.62, half.y * 0.25),
            MOLTEN_CORE,
            None,
        );
    }
    if cast_flash > 0.02 {
        disc(
            frame,
            CREATURE_LAYER,
            pose.position + up * (half.y + 0.22),
            0.18 + 0.24 * cast_flash,
            bounds,
            RenderColor::rgba(1.0, 0.88, 0.45, (0.75 * cast_flash).clamp(0.0, 0.85)),
        );
    }
    if let Some((root, angle)) = world.connection_pose(foundry_pin) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }
}

fn draw_ore_ingot(frame: &mut RenderFrame, world: &PhysicsWorld, bounds: Bounds, ingot: LooseWood) {
    let Some(pose) = world.motion(ingot.body) else {
        return;
    };
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        ingot.half,
        ORE_GOLD,
        Some(ORE_TRIM),
    );
    let right = Vec2::X.rotate_radians(pose.angle);
    let up = Vec2::Y.rotate_radians(pose.angle);
    strip(
        frame,
        CREATURE_LAYER,
        pose.position - right * (ingot.half.x * 0.65) - up * (ingot.half.y * 0.35),
        pose.position + right * (ingot.half.x * 0.65) + up * (ingot.half.y * 0.35),
        0.045,
        bounds,
        AMBER,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_starship_core(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    core: LooseWood,
    clamp: Option<JointId>,
    slot: usize,
    unfolded_angle: Option<f32>,
    firing: bool,
    fired: u64,
) {
    let Some(pose) = world.motion(core.body) else {
        return;
    };
    let layer = CREATURE_LAYER;
    let wing_color = if slot == 0 {
        CORE_WING_BLUE
    } else {
        CORE_WING_ORANGE
    };
    let draw_angle = unfolded_angle.unwrap_or(pose.angle);
    let up = Vec2::Y.rotate_radians(draw_angle);
    let right = Vec2::X.rotate_radians(draw_angle);
    let half = STARSHIP_CORE_HALF;

    if unfolded_angle.is_some() {
        if firing {
            draw_starship_plume(
                frame,
                bounds,
                pose.position - up * (half.y + 0.14),
                -up,
                fired,
            );
        }
        // Unfolded Spacewars delta starship wings & nosecone carrying the pilot!
        let left_wing = vec![
            pose.position - right * (half.x * 0.65) + up * (half.y * 0.55),
            pose.position - right * 0.92 - up * (half.y * 1.15),
            pose.position - right * (half.x * 0.55) - up * (half.y * 0.90),
        ];
        let right_wing = vec![
            pose.position + right * (half.x * 0.65) + up * (half.y * 0.55),
            pose.position + right * 0.92 - up * (half.y * 1.15),
            pose.position + right * (half.x * 0.55) - up * (half.y * 0.90),
        ];
        polygon(frame, layer, left_wing, bounds, wing_color);
        polygon(frame, layer, right_wing, bounds, wing_color);
        let nose = vec![
            pose.position - right * (half.x * 0.92) + up * (half.y * 0.85),
            pose.position + right * (half.x * 0.92) + up * (half.y * 0.85),
            pose.position + up * (half.y * 2.15),
        ];
        polygon(frame, layer, nose, bounds, CORE_CHASSIS);
    }

    draw_box(
        frame,
        bounds,
        pose.position,
        draw_angle,
        half,
        CORE_CHASSIS,
        Some(EDGE),
    );
    // Folded seat-colored delta side fairings.
    for sign in [-1.0_f32, 1.0] {
        let fairing = pose.position + right * (sign * (half.x - 0.055));
        draw_box(
            frame,
            bounds,
            fairing,
            draw_angle,
            Vec2::new(0.045, half.y * 0.72),
            wing_color,
            None,
        );
    }
    // Glowing cyan cockpit canopy & brass collar.
    draw_box(
        frame,
        bounds,
        pose.position + up * (half.y * 0.28),
        draw_angle,
        Vec2::new(half.x * 0.48, half.y * 0.30),
        FUEL_CYAN,
        Some(TANK_WINDOW),
    );
    let collar = pose.position - up * (half.y - 0.03);
    strip(
        frame,
        layer,
        collar - right * (half.x - 0.02),
        collar + right * (half.x - 0.02),
        0.05,
        bounds,
        BRASS,
    );
    if let Some(clamp_id) = clamp
        && let Some((root, angle)) = world.connection_pose(clamp_id)
    {
        tools::clamp(
            &mut canvas(frame, layer, bounds),
            root,
            angle,
            pose.angle + std::f32::consts::FRAC_PI_2,
            half,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_canopy(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    hearth: LooseWood,
    foundry_anchored: bool,
    canopy: ClockCanopy,
) {
    let Some(pose) = world.motion(canopy.body.body) else {
        return;
    };
    let layer = CREATURE_LAYER;
    let right = Vec2::from_radians(pose.angle);
    let up = Vec2::new(-right.y, right.x);
    let half = CANOPY_HALF;

    // Twin steel A-frame stanchions and diagonal braces when bolted to the hearth.
    if canopy.anchored(world, foundry_anchored)
        && let Some(hearth_pose) = world.motion(hearth.body)
    {
        let h_right = Vec2::from_radians(hearth_pose.angle);
        let h_up = Vec2::new(-h_right.y, h_right.x);
        for s in [-1.0_f32, 1.0] {
            let foot = hearth_pose.position + h_right * (s * 0.76) + h_up * CLOCK_FOUNDRY_HALF.y;
            let top = pose.position + right * (s * 0.84) - up * half.y;
            let inner_brace = pose.position + right * (s * 0.42) - up * half.y;
            let knee = foot + (top - foot) * 0.68;
            strip(frame, layer, foot, top, 0.11, bounds, CANOPY_STANCHION);
            strip(frame, layer, knee, inner_brace, 0.07, bounds, CANOPY_BRACE);
        }
    }

    let cp = |x: f32, y: f32| pose.position + right * x + up * y;
    // Sloped overhead blast shield polygon.
    polygon(
        frame,
        layer,
        vec![
            cp(-half.x, -half.y),
            cp(half.x, -half.y),
            cp(half.x * 0.90, half.y),
            cp(-half.x * 0.90, half.y),
        ],
        bounds,
        CANOPY_SHIELD,
    );
    // Reinforced upper blast plate & cyan trim strip.
    polygon(
        frame,
        layer,
        vec![
            cp(-half.x * 0.86, 0.0),
            cp(half.x * 0.86, 0.0),
            cp(half.x * 0.78, half.y + 0.04),
            cp(-half.x * 0.78, half.y + 0.04),
        ],
        bounds,
        CANOPY_CAP,
    );
    strip(
        frame,
        layer,
        cp(-half.x + 0.04, -half.y + 0.03),
        cp(half.x - 0.04, -half.y + 0.03),
        0.045,
        bounds,
        FUEL_CYAN,
    );
    for rx in [-0.72_f32, -0.24, 0.24, 0.72] {
        disc(frame, layer, cp(rx, -0.02), 0.035, bounds, BRASS);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_heavy_complex(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    trestles: [BodyId; 2],
    foundry: LooseWood,
    foundry_pin: JointId,
    foundry_anchored: bool,
    foundry_smelting: bool,
    foundry_progress: f32,
    foundry_flash: f32,
    canopy: Option<ClockCanopy>,
    ore_ingots: &[LooseWood],
    pier: LooseWood,
    gantry_deck: LooseWood,
    sled_body: BodyId,
    sled_lock: JointId,
    clamp: JointId,
    harness: Option<JointId>,
    booster: &Thruster,
    tank: Option<&PropellantTank>,
    starship_core: Option<(LooseWood, Option<JointId>, usize, Option<f32>, bool)>,
    feedstock: &[LooseWood],
    booster_firing: bool,
    fired: u64,
) {
    let layer = CREATURE_LAYER;
    if let Some(pose) = world.motion(trestles[0]) {
        for &(offset, half) in &HEAVY_LEFT_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    if let Some(pose) = world.motion(trestles[1]) {
        for &(offset, half) in &HEAVY_RIGHT_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    draw_foundry(
        frame,
        world,
        bounds,
        foundry,
        foundry_pin,
        foundry_smelting,
        foundry_progress,
        foundry_flash,
    );
    if let Some(canopy) = canopy {
        draw_canopy(frame, world, bounds, foundry, foundry_anchored, canopy);
    }
    for &ingot in ore_ingots {
        draw_ore_ingot(frame, world, bounds, ingot);
    }
    draw_timber(frame, world, bounds, pier, TIMBER_BODY);
    draw_timber(frame, world, bounds, gantry_deck, BOARD_BODY);

    // Steel CrawlerSled runners, bearing decks, cradle cheeks, and tank stop.
    if let Some(pose) = world.motion(sled_body) {
        for &(offset, half) in &SLED_COLLIDER_BOXES {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                SLED_STEEL,
                Some(EDGE),
            );
        }
    }
    if let Some((root, angle)) = world.connection_pose(sled_lock) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }

    // Remaining 75 kg fuel blocks staged on the gantry deck (skip live Clock
    // Evergreen offcuts since `Evergreen::draw` already renders them).
    for &block in feedstock {
        if !crate::arena::ids::canonical::EVERGREEN.contains(&block.body.entity.value()) {
            draw_timber(frame, world, bounds, block, BOARD_BODY);
        }
    }

    // Foundry-cast Heavy PropellantTank (45 kg dry / 195 kg wet) with live cyan sight-glass.
    if let Some(tank) = tank
        && let Some(pose) = world.motion(tank.body())
    {
        let half = TankSpec::HEAVY.half;
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            half,
            TANK_SHELL,
            Some(EDGE),
        );
        let up = Vec2::from_radians(pose.angle);
        let across = Vec2::new(-up.y, up.x);
        for sign in [-1.0_f32, 1.0] {
            let cap = pose.position + up * (sign * (half.x - 0.035));
            strip(
                frame,
                layer,
                cap - across * (half.y - 0.015),
                cap + across * (half.y - 0.015),
                0.055,
                bounds,
                BRASS,
            );
        }
        let glass_half = Vec2::new(half.x * 0.64, half.y * 0.44);
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            glass_half,
            TANK_WINDOW,
            None,
        );
        let fill = (tank.fuel() / tank.capacity()).clamp(0.0, 1.0);
        if fill > 0.01 {
            let filled_half_x = glass_half.x * fill;
            let fill_center = pose.position - up * (glass_half.x - filled_half_x);
            draw_box(
                frame,
                bounds,
                fill_center,
                pose.angle,
                Vec2::new(filled_half_x, glass_half.y * 0.78),
                FUEL_CYAN,
                None,
            );
        }
    }

    // Forged 45 kg StarshipCore (folded on pad / Stage-1, unfolded Spacewars delta starship in Stage-2).
    if let Some((core, core_clamp, slot, unfolded_angle, core_firing)) = starship_core {
        draw_starship_core(
            frame,
            world,
            bounds,
            core,
            core_clamp,
            slot,
            unfolded_angle,
            core_firing,
            fired,
        );
    }

    // Heavy 135 kg booster casing, brass bands, flared nozzle, and 14.4 kN plume.
    if let Some(pose) = world.motion(booster.body()) {
        let half = ThrusterSpec::HEAVY.half;
        let axis = Vec2::from_radians(pose.angle);
        let across = Vec2::new(-axis.y, axis.x);
        let nozzle_base = pose.position - axis * half.x;
        if booster_firing {
            let plume_dir = (-axis).rotate_radians(booster.last_gimbal());
            draw_heavy_plume(
                frame,
                bounds,
                nozzle_base - axis * 0.08,
                plume_dir,
                fired,
                1.0,
            );
        }
        // Flared steel nozzle bell.
        let bell = vec![
            nozzle_base - across * 0.11,
            nozzle_base + across * 0.11,
            nozzle_base - axis * 0.14 + across * 0.17,
            nozzle_base - axis * 0.14 - across * 0.17,
        ];
        polygon(frame, layer, bell, bounds, EDGE);
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            half,
            BOOSTER_BODY,
            Some(EDGE),
        );
        for offset in [-0.14_f32, 0.16] {
            let band = pose.position + axis * offset;
            strip(
                frame,
                layer,
                band - across * (half.y - 0.01),
                band + across * (half.y - 0.01),
                0.055,
                bounds,
                BRASS,
            );
        }
        if let Some((root, angle)) = world.connection_pose(clamp) {
            tools::clamp(
                &mut canvas(frame, layer, bounds),
                root,
                angle,
                pose.angle,
                half,
            );
        }
    }

    if let Some(harness_joint) = harness
        && let Some((root, angle)) = world.connection_pose(harness_joint)
    {
        draw_bolt(frame, bounds, root, angle, 0.28);
    }
}

pub(super) fn render_heavy(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    pilot: &Stranded,
    bounds: Bounds,
) {
    let Some(heavy) = &pilot.heavy_launch else {
        return;
    };
    let unfolded_angle = (heavy.ascent == HeavyAscent::StarshipClimb).then_some(pilot.angle);
    let booster_firing = heavy.ascent == HeavyAscent::BoosterBurn && heavy.firing;
    let core_firing = unfolded_angle.is_some() && heavy.firing;
    let core_draw = heavy.starship_core.map(|core| {
        (
            core,
            heavy.pad.payload.map(|p| p.clamp),
            pilot.slot,
            unfolded_angle,
            core_firing,
        )
    });
    draw_heavy_complex(
        frame,
        world,
        bounds,
        heavy.trestles,
        heavy.foundry.hearth,
        heavy.foundry.pin,
        heavy.foundry_anchored,
        heavy.foundry.smelting(),
        heavy.foundry.progress(),
        f32::from(heavy.foundry.cast_flash_ticks) / 30.0,
        heavy.canopy,
        &heavy.ore_ingots,
        heavy.pier,
        heavy.pad.gantry_deck,
        heavy.pad.sled.body(),
        heavy.pad.sled_lock,
        heavy.pad.clamp,
        Some(heavy.pad.harness),
        &heavy.booster,
        heavy.tank.as_ref(),
        core_draw,
        &heavy.feedstock,
        booster_firing,
        heavy.fired,
    );
    for pin in heavy.trestle_pins {
        if let Some((root, angle)) = world.connection_pose(pin) {
            draw_bolt(frame, bounds, root, angle, 0.26);
        }
    }
    if let Some(scrap) = heavy.booster_scrap {
        draw_booster_scrap(frame, world, bounds, scrap);
    }
    if let Some((root, angle)) = world.connection_pose(heavy.pier_joint) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }
    if let Some((root, angle)) = world.connection_pose(heavy.deck_joint) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }
    if let Some(hand) = heavy.foundry.hand {
        let progress = heavy.foundry.progress();
        let color = if heavy.foundry.smelting() {
            MOLTEN_GLOW
        } else {
            AMBER
        };
        disc(
            frame,
            CREATURE_LAYER,
            hand,
            0.07 + 0.06 * progress,
            bounds,
            color,
        );
    }
    if let Some(hand) = heavy.tool.hand() {
        let progress = heavy.tool.progress().clamp(0.0, 1.0);
        let color = if heavy.tool.pressing_fuel() {
            FUEL_CYAN
        } else {
            AMBER
        };
        disc(
            frame,
            CREATURE_LAYER,
            hand,
            0.07 + 0.05 * progress,
            bounds,
            color,
        );
    }
}

fn render_recovery_drop(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    drop: &RecoveryDrop,
    bounds: Bounds,
    tick: u64,
) {
    let Some(pose) = world.motion(drop.body) else {
        return;
    };
    let up = Vec2::Y.rotate_radians(pose.angle);
    if drop.firing {
        draw_heavy_plume(
            frame,
            bounds,
            pose.position - up * RECOVERY_POD_HALF.y,
            -up,
            tick,
            0.55,
        );
    }
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        RECOVERY_POD_HALF,
        TANK_SHELL,
        Some(EDGE),
    );
    let across = Vec2::new(up.y, -up.x);
    strip(
        frame,
        CREATURE_LAYER,
        pose.position - across * (RECOVERY_POD_HALF.x - 0.03),
        pose.position + across * (RECOVERY_POD_HALF.x - 0.03),
        0.06,
        bounds,
        FUEL_CYAN,
    );
    let shield = pose.position - up * (RECOVERY_POD_HALF.y - 0.03);
    strip(
        frame,
        CREATURE_LAYER,
        shield - across * RECOVERY_POD_HALF.x,
        shield + across * RECOVERY_POD_HALF.x,
        0.05,
        bounds,
        BRASS,
    );
}

fn draw_booster_scrap(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    scrap: LooseWood,
) {
    let Some(pose) = world.motion(scrap.body) else {
        return;
    };
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        scrap.half,
        STEEL,
        Some(EDGE),
    );
    let up = Vec2::Y.rotate_radians(pose.angle);
    let across = Vec2::new(up.y, -up.x);
    let rim = pose.position - up * (scrap.half.y - 0.045);
    strip(
        frame,
        CREATURE_LAYER,
        rim - across * (scrap.half.x * 0.88),
        rim + across * (scrap.half.x * 0.88),
        0.055,
        bounds,
        BRASS,
    );
}

fn render_monument(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    monument: &HeavyMonument,
    bounds: Bounds,
) {
    draw_heavy_complex(
        frame,
        world,
        bounds,
        monument.trestles,
        monument.foundry,
        monument.foundry_pin,
        monument.foundry_anchored(world),
        false,
        0.0,
        0.0,
        monument.canopy,
        &monument.ore_ingots,
        monument.pier,
        monument.gantry_deck,
        monument.sled.body(),
        monument.sled_lock,
        monument.clamp,
        None,
        &monument.booster,
        monument.tank.as_ref(),
        None,
        &monument.feedstock,
        false,
        0,
    );
    if let Some(scrap) = monument.booster_scrap {
        draw_booster_scrap(frame, world, bounds, scrap);
    }
    if let Some(ingot) = monument.salvaged_ingot {
        draw_ore_ingot(frame, world, bounds, ingot);
    }
    for pin in monument.trestle_pins {
        if let Some((root, angle)) = world.connection_pose(pin) {
            draw_bolt(frame, bounds, root, angle, 0.26);
        }
    }
    if let Some((root, angle)) = world.connection_pose(monument.pier_joint) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }
    if let Some((root, angle)) = world.connection_pose(monument.deck_joint) {
        draw_bolt(frame, bounds, root, angle, 0.24);
    }
    if let Some(hand) = monument.repair_hand {
        let progress = monument.repair_progress();
        disc(
            frame,
            CREATURE_LAYER,
            hand,
            0.07 + 0.06 * progress,
            bounds,
            AMBER,
        );
    }
    if let Some(hand) = monument.salvage.hand {
        let progress = monument.salvage.progress();
        let color = if monument.salvage.cutting() {
            MOLTEN_GLOW
        } else {
            AMBER
        };
        disc(
            frame,
            CREATURE_LAYER,
            hand,
            0.07 + 0.06 * progress,
            bounds,
            color,
        );
    }
}

/// Render scene-level heavy launch hardware that lives independently of an
/// active pilot (persistent heavy gantry monument after crewed rocket escape,
/// and any retro-braked orbital recovery pod descending onto the floor).
pub(super) fn render_scene(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    scene: &Scene,
    bounds: Bounds,
    tick: u64,
) {
    if let Some(monument) = &scene.monument {
        render_monument(frame, world, monument, bounds);
    }
    if let Some(drop) = &scene.recovery_drop {
        render_recovery_drop(frame, world, drop, bounds, tick);
    }
}
