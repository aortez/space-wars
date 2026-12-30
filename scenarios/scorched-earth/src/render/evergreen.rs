//! A live section through the hill, with one mark per real root grip.
use super::*;
use engine_core::plants::{Observation as Bed, Role};
use grass::evergreen::{Grove, Pine, SITES};

const MINT: RenderColor = RenderColor::rgb(0.49, 0.87, 0.67);
const AMBER: RenderColor = RenderColor::rgb(1., 0.77, 0.4);

fn rgb(value: u32) -> RenderColor {
    let component = |shift: u32| ((value >> shift) & 255) as f32 / 255.;
    RenderColor::rgb(component(16), component(8), component(0))
}

pub(super) fn trees(frame: &mut RenderFrame, world: &PhysicsWorld, grove: &Grove) {
    for tree in &grove.trees {
        pine(frame, world, tree);
    }
}

fn pine(frame: &mut RenderFrame, world: &PhysicsWorld, tree: &Pine) {
    let roots: BTreeMap<_, _> = tree
        .roots
        .iter()
        .map(|t| (t.id, tree.root_position(world, t)))
        .collect();
    for &(parent, id) in &tree.root_links {
        // Even a loose root plate stays behind the tanks and flying shells.
        frame.push_primitive(
            0,
            RenderPrimitive::Line(RenderLine::new(
                point(roots[&parent]),
                point(roots[&id]),
                Stroke::new(RenderColor::rgb(0.82, 0.55, 0.3), 2.),
            )),
        );
    }
    for (id, at) in roots {
        let color = if let Some(&j) = tree.anchors.get(&id) {
            if world
                .connection(j)
                .is_some_and(|c| c.root_body.entity != GROUND)
            {
                MINT
            } else {
                AMBER
            }
        } else {
            TERRAIN_COLOR
        };
        frame.push_primitive(
            0,
            RenderPrimitive::Circle(RenderCircle {
                center: point(at),
                radius: 0.16,
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
    }
    for b in tree.wood.values() {
        let m = world.motion(b.body).expect("retained wood");
        let along = Vec2::Y.rotate_radians(m.angle);
        let end = m.position + along * (b.shape.length * 0.5);
        let start = m.position - along * (b.shape.length * 0.5);
        let across = Vec2::X.rotate_radians(m.angle) * (b.shape.width * 0.5);
        polygon(
            frame,
            1,
            [start - across, start + across, end + across, end - across],
            RenderColor::rgb(0.39, 0.21, 0.13),
        );
        polygon(
            frame,
            2,
            [
                start - across * 0.8,
                start + across * 0.24,
                end + across * 0.24,
                end - across * 0.8,
            ],
            if b.alive {
                RenderColor::rgb(0.77, 0.48, 0.25)
            } else {
                RenderColor::rgb(0.56, 0.45, 0.33)
            },
        );
        for t in &b.foliage {
            let center = b.tip(world, t);
            let axis = (center - end).normalized();
            let side = Vec2::new(axis.y, -axis.x);
            if t.role == Role::Cone {
                let top = end + axis * (b.shape.width * 0.5);
                let r =
                    engine_rapier::tree::cone_radii(t, &engine_core::plants::grass::physiology());
                let mid = top + axis * r.y;
                polygon(
                    frame,
                    4,
                    [top, mid + side * r.x, mid + axis * r.y, mid - side * r.x],
                    AMBER,
                );
                continue;
            }
            let (dark, green, light) = if !b.alive || t.health == 0 {
                (0x714927, 0xa36a39, 0xc79754)
            } else if t.shade_ticks > 0 {
                (0x0c3b37, 0x14634a, 0x418656)
            } else {
                (0x0c493d, 0x17805a, 0x6dca80)
            };
            // Each spray hangs outward from its branch, with a lighter tip
            // on the sunward edge. The leader has a spray on either side.
            let r = grass::evergreen::needle_radius(t);
            for sign in [-1, 1] {
                if t.cell[0] != 0 && t.cell[0].signum() != sign {
                    continue;
                }
                let out = side * (r * sign as f32);
                let tip = center + axis * r - out * 0.46;
                let lower = end - axis * (r * 0.45);
                polygon(
                    frame,
                    3,
                    [tip, lower - out * 0.9, lower + out * 1.45],
                    rgb(dark),
                );
                polygon(
                    frame,
                    3,
                    [center - out * 0.76, tip, lower + out * 1.8],
                    rgb(green),
                );
                polygon(
                    frame,
                    3,
                    [tip, center + out * 1.05, center - out * 0.35],
                    rgb(green),
                );
                polygon(
                    frame,
                    4,
                    [tip, center + out * 0.85, center + out * 0.16],
                    rgb(light),
                );
            }
        }
    }
}

pub(super) fn draw(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    grove: &Grove,
    trial: &grass::Trial,
    bed: &Bed,
    shape: &str,
) {
    let n = grove.trees.len();
    text(
        frame,
        Vec2::new(0., 28.),
        "SCORCHED EARTH   /   EVERGREENS",
        21.,
        INK,
    );
    let sites = if trial.armed() {
        let tank = state.tanks[state.selected];
        let status = if !state.fighting() {
            "Cease fire"
        } else if tank.next_shot > state.tick {
            "Reloading"
        } else {
            "Ready"
        };
        format!(
            "Tank {}   ·   {:.0}°   {:.1} m/s   ·   {status}",
            state.selected + 1,
            tank.elevation.to_degrees(),
            tank.speed
        )
    } else if grove.cuts > 0 {
        let side = if grove.trees[0].origin.x < 0. {
            "Left"
        } else {
            "Right"
        };
        format!("{side} pine   ·   Cut {} of 2", grove.cuts)
    } else if n == SITES {
        format!("{n} trees")
    } else {
        format!("{n} of {SITES} trees   ·   Skipped {}", SITES - n)
    };
    text(
        frame,
        Vec2::new(0., 24.),
        format!("{shape} dirt   ·   {sites}   ·   {} s", bed.tick),
        16.,
        if n == SITES { MINT } else { AMBER },
    );
    let grips = grove.trees.iter().map(|p| p.anchors.len()).sum::<usize>();
    let peak = grove
        .trees
        .iter()
        .map(|p| p.balance.hinge_load)
        .max()
        .unwrap_or(0);
    let shaded = bed
        .tissues
        .iter()
        .filter(|t| trial.sunlight(t.id).is_some_and(|s| s.intensity < 1000.))
        .count();
    let spent = grove.trees.iter().map(|p| p.spent[2]).sum::<u64>();
    rect(
        frame,
        15,
        Vec2::new(-45.5, -24.),
        Vec2::new(45.5, -18.),
        RenderColor::rgb(0.16, 0.14, 0.12),
    );
    let readings = if trial.armed() {
        let hit = grove
            .last_hit
            .map_or_else(|| "Live fire".into(), |(kind, _)| format!("Hit {kind}"));
        let breaks = grove.trees.iter().map(Pine::breaks).sum::<u64>();
        [
            (-33., hit, AMBER),
            (-11., format!("Wood breaks {breaks}"), INK),
            (11., format!("Foliage lost {}", grove.foliage_lost()), MINT),
            (33., format!("{grips} root grips"), INK),
        ]
    } else if grove.cuts > 0 {
        let p = &grove.trees[0];
        let [hill, pieces, loose] = p.support_counts();
        [
            (-33., format!("On hill {hill}"), AMBER),
            (-11., format!("On debris {}", pieces + loose), MINT),
            (11., format!("Pulled free {}", p.pulled()), INK),
            (33., format!("Wood breaks {}", p.breaks()), INK),
        ]
    } else {
        [
            (-33., format!("{grips} root grips"), AMBER),
            (-11., format!("Limb load {:.0}%", peak as f32 * 0.1), INK),
            (11., format!("Growth energy {spent}"), MINT),
            (33., format!("Bed in shade {shaded}"), INK),
        ]
    };
    for (x, caption, tint) in readings {
        text(frame, Vec2::new(x, -21.), caption, 16., tint);
    }
}
