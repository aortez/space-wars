use super::*;
use engine_core::plants::{Role, Tissue};

const BUTTONS: [(Command, &str); 6] = [
    (Command::DriveLeft, "Drive left"),
    (Command::DriveRight, "Drive right"),
    (Command::Select, "Switch tank"),
    (Command::Collapse, "Cut hills"),
    (Command::Shape, "Dirt shape"),
    (Command::Reset, "Reset"),
];

fn center(i: usize) -> Vec2 {
    Vec2::new((i as f32 - 2.5) * 15., -28.)
}

pub(crate) fn grass_button(at: Vec2) -> Option<Command> {
    BUTTONS.iter().enumerate().find_map(|(i, (cmd, _))| {
        let d = at - center(i);
        (d.x.abs() <= 7.0 && d.y.abs() <= 2.).then_some(*cmd)
    })
}

fn blade(
    frame: &mut RenderFrame,
    base: Vec2,
    up: Vec2,
    height: f32,
    width: f32,
    color: RenderColor,
    z: i32,
) {
    let across = Vec2::new(up.y, -up.x);
    for side in [-1., 1., 0.] {
        let tip = base + across * (side * width * 0.47) + up * (height * (1. - side.abs() * 0.28));
        let stem = across * (width * 0.22);
        polygon(frame, z, [base - stem, base + stem, tip], color);
    }
}

fn color(trial: &grass::Trial, t: &Tissue) -> RenderColor {
    if t.health == 0 {
        RenderColor::rgb(0.62, 0.46, 0.26)
    } else if t.support.is_none() && t.health < 100 {
        let health = f32::from(t.health) * 0.01;
        RenderColor::rgb(0.62 + 0.29 * health, 0.46 + 0.22 * health, 0.26)
    } else if t.shade_ticks > 0 || trial.sunlight(t.id).is_some_and(|s| s.intensity == 0.) {
        RenderColor::rgb(0.91, 0.68, 0.26)
    } else {
        RenderColor::rgb(0.54, 0.89, 0.35)
    }
}

pub(super) fn draw(frame: &mut RenderFrame, state: &ScorchedState, trial: &grass::Trial) {
    let o = trial.observe();
    let length = |t: &Tissue| {
        f32::from(t.size) + t.development[0] as f32 / o.config.development_per_size[0] as f32
    };
    for t in o.tissues.iter().filter(|t| t.role == Role::Shoot) {
        if let Some(p) = trial.pose(t.id) {
            blade(
                frame,
                p.position - p.up * (CELL_SIZE * 0.5),
                p.up,
                length(t) * CELL_SIZE,
                CELL_SIZE,
                color(trial, t),
                -2,
            );
        }
    }
    let shape = if state.config.shape == GrainShape::Round {
        "Round"
    } else {
        "Angular"
    };
    text(
        frame,
        Vec2::new(0., 27.),
        "SCORCHED EARTH   /   GRASS TRIAL",
        21.,
        INK,
    );
    text(
        frame,
        Vec2::new(0., 22.5),
        format!(
            "{shape} hills   ·   Tank {}   ·   {} s   ·   {} roots drawing from dirt",
            state.selected + 1,
            o.tick,
            o.ledger.roots.values().filter(|r| r.eligible).count()
        ),
        15.,
        INK,
    );
    text(
        frame,
        Vec2::new(0., 17.5),
        if trial.chipped() {
            "Roots travel with dirt. Loose clippings live on stored food."
        } else if trial.cut_started() {
            "Two planted slabs lift out of the hills"
        } else {
            "Drive to cast shade   ·   Cut hills to lift two patches"
        },
        14.,
        RenderColor::rgb(0.68, 0.80, 0.84),
    );
    // Magnify the actual tissue cells, anchored on each seed's local origin.
    // The hill above stays at its physical scale.
    for (i, (id, origin)) in trial.origins().enumerate() {
        let x = (i as f32 - 1.) * 30.;
        let base = Vec2::new(x, -20.);
        let unit = 1.45;
        // Reserve room for the full growth radius below the surface.
        let depth = 4.4 / f32::from(grass::RADIUS + 1);
        rect(
            frame,
            12,
            base + Vec2::new(-14.4, -4.5),
            base + Vec2::new(14.4, 7.),
            RenderColor::rgb(0.055, 0.11, 0.14),
        );
        if trial.cut_started() {
            moving_patch(frame, trial, base, i, id, &o);
            continue;
        }
        rect(
            frame,
            13,
            base + Vec2::new(-14.4, -4.5),
            base + Vec2::new(14.4, 0.),
            RenderColor::rgb(0.19, 0.14, 0.10),
        );
        let mut count = 0;
        let mut shaded = 0;
        for t in o.tissues.iter().filter(|t| t.organism == id) {
            let y = (t.cell[1] - origin[1]) as f32 - 0.5;
            let at = base
                + Vec2::new(
                    (t.cell[0] - origin[0]) as f32 * unit,
                    y * if y < 0. { depth } else { unit },
                );
            if t.role == Role::Shoot {
                blade(
                    frame,
                    at - Vec2::Y * (unit * 0.5),
                    Vec2::Y,
                    length(t) * unit,
                    unit,
                    color(trial, t),
                    15,
                );
                count += usize::from(t.health > 0);
                shaded += usize::from(t.shade_ticks > 0 && t.health > 0);
            } else {
                let (half, tint) = if t.role == Role::Root {
                    (
                        Vec2::new(0.36, depth * 0.45),
                        RenderColor::rgb(0.96, 0.87, 0.67),
                    )
                } else {
                    (
                        Vec2::new(unit * 0.67, 0.22),
                        RenderColor::rgb(0.89, 0.61, 0.21),
                    )
                };
                rect(frame, 14, at - half, at + half, tint);
            }
        }
        text(
            frame,
            base + Vec2::Y * 5.55,
            format!("{count} shoots   ·   {shaded} shaded"),
            13.,
            INK,
        );
    }
    for (i, (command, label)) in BUTTONS.iter().enumerate() {
        let at = center(i);
        let half = Vec2::new(7., 2.);
        let cut = *command == Command::Collapse;
        let tint = if !cut {
            RenderColor::rgb(0.13, 0.25, 0.30)
        } else if trial.cut_started() {
            RenderColor::rgb(0.11, 0.16, 0.17)
        } else {
            RenderColor::rgb(0.14, 0.42, 0.29)
        };
        rect(frame, 18, at - half, at + half, tint);
        text(
            frame,
            at,
            if cut && trial.cut_started() {
                "Cut done"
            } else {
                *label
            },
            14.,
            INK,
        );
    }
}

// Keep the same three patch identities after a cut. Center and fit the
// actual moving positions, including spin, even across different supports.
fn moving_patch(
    frame: &mut RenderFrame,
    trial: &grass::Trial,
    base: Vec2,
    index: usize,
    id: u64,
    o: &engine_core::plants::Observation,
) {
    let loose = index == 2 && trial.chipped();
    let cells: Vec<_> = o
        .tissues
        .iter()
        .filter(|t| t.organism == id && (!loose || t.support.is_none()))
        .filter_map(|t| Some((t, trial.pose(t.id)?)))
        .collect();
    let roots = cells
        .iter()
        .filter(|(t, _)| t.role == Role::Root && t.health > 0 && t.support.is_some())
        .count();
    let label = if loose {
        let shoots = cells.iter().filter(|(t, _)| t.role == Role::Shoot);
        let count = shoots.clone().count();
        let health = shoots.map(|(t, _)| usize::from(t.health)).sum::<usize>() / count.max(1);
        if cells.is_empty() {
            "Clippings cleared".into()
        } else if health == 0 {
            "No living shoots".into()
        } else if health < 100 {
            format!("Withering   ·   {health}% health")
        } else {
            let down = cells.iter().filter(|(t, _)| trial.landed(t.id)).count();
            let status = if down == 0 {
                "Airborne"
            } else if down == cells.len() {
                "Landed"
            } else {
                "Landing"
            };
            format!("{status}   ·   {count} loose shoots")
        }
    } else {
        let place = if index == 0 { "Hill" } else { "Slab" };
        format!("{place}   ·   {roots} roots")
    };
    text(frame, base + Vec2::Y * 5.55, label, 13., INK);
    if cells.is_empty() {
        if loose {
            text(
                frame,
                base,
                "No roots formed",
                14.,
                RenderColor::rgb(0.68, 0.80, 0.84),
            );
        }
        return;
    }
    let mut low = cells[0].1.position;
    let mut high = low;
    let size = |t: &Tissue| {
        (f32::from(t.size) + t.development[0] as f32 / o.config.development_per_size[0] as f32)
            * CELL_SIZE
    };
    for (t, p) in &cells {
        let extent = if t.role == Role::Shoot {
            size(t)
        } else {
            CELL_SIZE
        };
        for point in [
            p.position - p.up * 0.25,
            p.position + p.up * (extent - 0.25),
        ] {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
    }
    let scale = 3.8_f32
        .min(24.0 / (high.x - low.x).max(0.1))
        .min(7.2 / (high.y - low.y).max(0.1));
    let unit = CELL_SIZE * scale;
    let center = (high + low) * 0.5;
    for (t, p) in cells {
        let at = base + (p.position - center) * scale;
        if t.role == Role::Shoot {
            blade(
                frame,
                at - p.up * (unit * 0.5),
                p.up,
                size(t) * scale,
                unit,
                color(trial, t),
                15,
            );
        } else {
            let (half, tint) = if t.role == Role::Root {
                (Vec2::new(0.24, 0.42), RenderColor::rgb(0.96, 0.87, 0.67))
            } else {
                (Vec2::new(0.56, 0.14), RenderColor::rgb(0.89, 0.61, 0.21))
            };
            let x = Vec2::new(p.up.y, -p.up.x) * (half.x * unit);
            let y = p.up * (half.y * unit);
            polygon(
                frame,
                14,
                [at - x - y, at + x - y, at + x + y, at - x + y],
                tint,
            );
        }
    }
}
