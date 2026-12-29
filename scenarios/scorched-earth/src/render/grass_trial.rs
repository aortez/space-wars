use super::*;
use engine_core::plants::{Role, Tissue};

const BUTTONS: [(Command, &str); 5] = [
    (Command::DriveLeft, "Drive left"),
    (Command::DriveRight, "Drive right"),
    (Command::Select, "Switch tank"),
    (Command::Shape, "Dirt shape"),
    (Command::Reset, "Reset"),
];

fn center(i: usize) -> Vec2 {
    Vec2::new((i as f32 - 2.) * 18., -28.)
}

pub(crate) fn grass_button(at: Vec2) -> Option<Command> {
    BUTTONS.iter().enumerate().find_map(|(i, (cmd, _))| {
        let d = at - center(i);
        (d.x.abs() <= 8.4 && d.y.abs() <= 2.).then_some(*cmd)
    })
}

fn blade(frame: &mut RenderFrame, base: Vec2, height: f32, width: f32, color: RenderColor, z: i32) {
    for side in [-1., 1., 0.] {
        let tip = base + Vec2::new(side * width * 0.47, height * (1. - side.abs() * 0.28));
        let stem = Vec2::X * (width * 0.22);
        polygon(frame, z, [base - stem, base + stem, tip], color);
    }
}

fn color(trial: &grass::Trial, t: &Tissue) -> RenderColor {
    if t.health == 0 {
        RenderColor::rgb(0.62, 0.46, 0.26)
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
    if let Some(soil) = grass::ground(&state.duel, &state.physics) {
        let size = soil.terrain.cell_size();
        for t in o.tissues.iter().filter(|t| t.role == Role::Shoot) {
            blade(
                frame,
                grass::foot(&soil, t.cell),
                length(t) * size,
                size,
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
        "Drive over a patch to shade its shoots",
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
    for (i, (_, label)) in BUTTONS.iter().enumerate() {
        let at = center(i);
        let half = Vec2::new(8.4, 2.);
        rect(
            frame,
            18,
            at - half,
            at + half,
            RenderColor::rgb(0.13, 0.25, 0.30),
        );
        text(frame, at, *label, 14., INK);
    }
}
