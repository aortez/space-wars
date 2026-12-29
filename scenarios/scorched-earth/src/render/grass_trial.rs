use super::*;
use engine_core::plants::{Observation as Plants, Role, Tissue, moss::cushion};

const BUTTONS: [(Command, &str); 7] = [
    (Command::DriveLeft, "Drive left"),
    (Command::DriveRight, "Drive right"),
    (Command::Select, "Switch"),
    (Command::Collapse, "Cut hills"),
    (Command::Barrage, "Live fire"),
    (Command::Shape, "Dirt shape"),
    (Command::Reset, "Reset"),
];

const GROVE: [(Command, &str); 7] = [
    (Command::DriveLeft, "Drive left"),
    (Command::DriveRight, "Drive right"),
    (Command::Select, "Switch tank"),
    (Command::Collapse, "Cut bank"),
    (Command::Barrage, "Live fire"),
    (Command::Shape, "Dirt shape"),
    (Command::Reset, "Reset"),
];

const RANGE: [(Command, &str); 9] = [
    (Command::DriveLeft, "Left"),
    (Command::DriveRight, "Right"),
    (Command::Select, "Switch"),
    (Command::AimDown, "Aim -"),
    (Command::AimUp, "Aim +"),
    (Command::PowerDown, "Power -"),
    (Command::PowerUp, "Power +"),
    (Command::Fire, "Fire"),
    (Command::Reset, "Reset"),
];

fn buttons(trial: &grass::Trial) -> impl Iterator<Item = (Command, &'static str, Vec2, Vec2)> {
    let buttons: &[_] = if trial.armed() {
        &RANGE
    } else if trial.grove.is_some() {
        &GROVE
    } else {
        &BUTTONS
    };
    let span = 91. / buttons.len() as f32;
    buttons.iter().enumerate().map(move |(i, &(cmd, label))| {
        let at = Vec2::new((i as f32 + 0.5) * span - 45.5, -28.);
        (cmd, label, at, Vec2::new(span * 0.5 - 0.35, 2.))
    })
}

pub(crate) fn grass_button(at: Vec2, trial: &grass::Trial) -> Option<Command> {
    buttons(trial).find_map(|(cmd, _, center, half)| {
        let d = at - center;
        (d.x.abs() <= half.x && d.y.abs() <= half.y).then_some(cmd)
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

fn length(field: &grass::Trial, o: &Plants, t: &Tissue) -> f32 {
    if field.broken(t.id) {
        return 0.35;
    }
    f32::from(t.size) + t.development[0] as f32 / o.config.development_per_size[0] as f32
}

/// The same world-space shoots in a duel and in the enlarged inspection view.
pub(super) fn shoots(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    trial: &grass::Trial,
    o: &Plants,
) {
    let fraction = (state.tick % u64::from(FIXED_HZ)) as f32 / FIXED_HZ as f32;
    if let Some(seed) = &o.grass_seeds.pending
        && let Some(at) = grass::seed_position(state, seed, o.tick, fraction)
    {
        let kernel = RenderCircle::filled(
            point(at),
            0.23 * CELL_SIZE,
            RenderColor::rgb(1., 0.78, 0.15),
        );
        frame.push_primitive(-1, RenderPrimitive::Circle(kernel));
    }
    for t in o.tissues.iter().filter(|t| t.role == Role::Moss) {
        if let Some((foot, up, corner)) = trial.moss_foot(t) {
            cushion(frame, -2, t, foot, up * CELL_SIZE, corner);
        }
    }
    // A clipping can consist of just the horizontal stem. Show its node
    // where it lands even if it has no energy left to produce a blade.
    for t in o.tissues.iter().filter(|t| trial.exposed_runner(t)) {
        let Some(p) = trial.pose(t.id) else { continue };
        let side = Vec2::new(p.up.y, -p.up.x) * (0.45 * CELL_SIZE);
        let node = p.position;
        let tip = p.up * (0.23 * CELL_SIZE);
        let tint = if t.health < 100 {
            color(trial, t)
        } else if t.support.is_some() {
            RenderColor::rgb(0.54, 0.89, 0.35)
        } else {
            RenderColor::rgb(0.91, 0.68, 0.26)
        };
        polygon(
            frame,
            // Several clippings can land together. Keep the one that
            // owns the site visible under later arrivals.
            if t.support.is_some() { -1 } else { -2 },
            [node - side, node - tip, node + side, node + tip],
            tint,
        );
    }
    for t in o.tissues.iter().filter(|t| t.role == Role::Shoot) {
        if let Some(p) = trial.pose(t.id) {
            let up = p.up * CELL_SIZE;
            let base = p.position - up * 0.5;
            let height = length(trial, o, t);
            let mut tint = color(trial, t);
            if let Some(head) = o.grass_seeds.flower(t, o.tick, fraction) {
                head.draw(frame, -2, base + up * height, up, 0.);
                tint = head.blade(tint);
            }
            blade(frame, base, p.up, height * CELL_SIZE, CELL_SIZE, tint, -2);
        }
    }
}

// Unroll the nearest mat into a row so even a cushion only a few
// pixels wide in the landscape can be inspected. Each bar is the
// corresponding tissue's last light sample. New growth has no bar yet.
fn moss_closeup(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    trial: &grass::Trial,
    o: &Plants,
) -> Option<u64> {
    let tank = state
        .physics
        .motion(state.tanks[state.selected].body)?
        .position;
    let nearest = o
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss)
        .filter_map(|t| Some((t.organism, trial.pose(t.id)?.position.distance_to(tank))))
        .min_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    let mut row: Vec<_> = o.tissues.iter().filter(|t| t.organism == nearest).collect();
    row.sort_by_key(|t| t.cell);
    let margin = 0.16;
    let unit = (32. / row.len() as f32).min(8.);
    let mut shaded = 0;
    let mut sun = 0;
    let mut contact = 0;
    for (i, t) in row.iter().enumerate() {
        let at = Vec2::new((i as f32 - (row.len() - 1) as f32 * 0.5) * unit, 18.);
        let half = 0.5 * unit;
        rect(
            frame,
            12,
            at - Vec2::new(half, 1.55),
            at + Vec2::X * half,
            TERRAIN_COLOR,
        );
        cushion(frame, 13, t, at, Vec2::Y * unit, false);
        if t.health > 0
            && let Some(s) = trial.sunlight(t.id)
        {
            let tint = if s.intensity < f32::from(o.config.moss_light_threshold) {
                shaded += 1;
                RenderColor::rgb(0.39, 0.64, 0.89)
            } else {
                sun += 1;
                RenderColor::rgb(1., 0.8, 0.34)
            };
            rect(
                frame,
                14,
                at - Vec2::new(half - margin, 1.55),
                at + Vec2::new(half - margin, -1.1),
                tint,
            );
            contact += usize::from(o.ledger.surfaces.get(&t.id).is_some_and(|s| s.eligible));
        }
    }
    text(frame, Vec2::new(0., 23.), "Moss near the tank", 16., INK);
    // Terrain edits invalidate the previous light publication. During a
    // cut report live attachments directly, even between biology ticks.
    let (status, detail) = if trial.cut_started() {
        let living = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Moss && t.health > 0);
        let anchors = living.clone().filter_map(|t| trial.moss_anchor(t));
        let attached = anchors.clone().count();
        let loose = living.count() - attached;
        let grains = anchors.clone().filter(|a| a.loose).count();
        let buried = anchors.filter(|a| a.buried).count();
        (
            format!("Field  ·  {attached} attached  ·  {loose} loose"),
            format!("{grains} on grains  ·  {buried} buried"),
        )
    } else if sun + shaded == 0 {
        ("Sampling light and soil".into(), String::new())
    } else {
        (
            format!("{sun} in sun  ·  {shaded} shaded"),
            format!("{contact} in contact with soil"),
        )
    };
    text(frame, Vec2::new(32., 21.), status, 16., INK);
    if !detail.is_empty() {
        text(
            frame,
            Vec2::new(32., 17.5),
            detail,
            14.,
            RenderColor::rgb(0.78, 0.83, 0.76),
        );
    }
    Some(nearest)
}

/// Cross-section of the fixed hill at the last hit. Keep the focus still
/// while ejecta settle so a new cushion is visible at its true location.
fn rim(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    trial: &grass::Trial,
    o: &Plants,
    hit: &grass::ImpactSite,
) -> Option<()> {
    use engine_terrain::CellCoord;
    let soil = grass::ground(&state.duel, &state.physics)?;
    let body = soil.assembly.body();
    let center = soil
        .terrain
        .local_to_cell(state.physics.world_point_to_body(body, hit.point)?)?;
    let origin = state
        .physics
        .body_point_to_world(body, soil.terrain.cell_center(center))?;
    let base = Vec2::new(0., 18.5);
    let unit = 2.35;
    let half = Vec2::new(8.5, 2.5) * unit;
    rect(
        frame,
        12,
        base - half,
        base + half,
        RenderColor::rgb(0.055, 0.11, 0.14),
    );
    // Draw behind the live hill so dirt settling back hides its own marks.
    for &point in &hit.displaced {
        let cell = soil.terrain.local_to_cell(point)?;
        let x = cell.x - center.x;
        let y = cell.y - center.y;
        if x.abs() <= 8 && y.abs() <= 2 {
            let at = base + Vec2::new(x as f32, y as f32) * unit;
            frame.push_primitive(
                13,
                RenderPrimitive::Circle(RenderCircle::filled(
                    super::point(at),
                    0.14,
                    RenderColor::rgb(0.75, 0.56, 0.36),
                )),
            );
        }
    }
    for x in -8..=8 {
        for y in -2..=2 {
            let coord = CellCoord::new(center.x + x, center.y + y);
            if let Some(c) = soil
                .terrain
                .cell(coord)
                .filter(|c| c.material != MaterialId::VOID)
            {
                let at = base + Vec2::new(x as f32, y as f32) * unit;
                let h = Vec2::new(0.5, 0.5) * unit;
                rect(frame, 14, at - h, at + h, rock_color(c.material));
            }
        }
    }
    let mut alive = 0;
    let mut new = 0;
    for t in o
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss && t.support == Some(soil.assembly.plant_support()))
    {
        let Some((foot, up, corner)) = trial.moss_foot(t) else {
            continue;
        };
        let at = base + (foot - origin) * (unit / CELL_SIZE);
        if (at.x - base.x).abs() > half.x - 0.55 * unit
            || (at.y - base.y).abs() > half.y - 0.55 * unit
        {
            continue;
        }
        cushion(frame, 15, t, at, up * unit, corner);
        if t.health > 0 {
            alive += 1;
            if t.id > hit.last_tissue {
                new += 1;
                let point = at + up * (unit * 0.54);
                let side = Vec2::new(up.y, -up.x) * 0.23;
                polygon(
                    frame,
                    15,
                    [point, point + up * 0.35 - side, point + up * 0.35 + side],
                    RenderColor::rgb(1., 0.80, 0.34),
                );
            }
        }
    }
    let label = if hit.displaced.is_empty() {
        "Impact site"
    } else {
        "Impact site   ·   Dots mark displaced dirt"
    };
    text(frame, Vec2::new(0., 25.55), label, 15., INK);
    text(
        frame,
        Vec2::new(32., 21.),
        format!("Living moss   {alive}"),
        16.,
        INK,
    );
    text(
        frame,
        Vec2::new(32., 17.5),
        format!("New since impact   {new}"),
        14.,
        RenderColor::rgb(1., 0.80, 0.34),
    );
    Some(())
}

pub(super) fn panels(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    trial: &grass::Trial,
    o: &Plants,
) {
    let shape = if state.config.shape == GrainShape::Round {
        "Round"
    } else {
        "Angular"
    };
    if let Some(grove) = &trial.grove {
        evergreen::draw(frame, state, grove, trial, o, shape);
        draw_buttons(frame, trial);
        return;
    }
    let mut focus = None;
    if trial.mixed() {
        text(
            frame,
            Vec2::new(0., 28.),
            "SCORCHED EARTH   /   GRASS + MOSS",
            21.,
            INK,
        );
        text(
            frame,
            Vec2::new(-32., 21.),
            format!("{shape}  ·  Tank {}  ·  {} s", state.selected + 1, o.tick),
            16.,
            INK,
        );
        let tank = state.tanks[state.selected];
        let hint = if trial.armed() {
            let status = if !state.fighting() {
                "Cease fire"
            } else if tank.next_shot > state.tick {
                "Reloading"
            } else {
                "Ready"
            };
            format!(
                "{:.0}°  ·  {:.1} m/s  ·  {status}",
                tank.elevation.to_degrees(),
                tank.speed
            )
        } else if trial.cut_started() {
            "Moss moves with its soil".into()
        } else {
            "Drive to cast shade".into()
        };
        text(
            frame,
            Vec2::new(-32., 17.5),
            hint,
            14.,
            RenderColor::rgb(0.68, 0.80, 0.84),
        );
        if let Some(hit) = trial.moss_impact() {
            rim(frame, state, trial, o, hit);
        } else {
            focus = moss_closeup(frame, state, trial, o);
        }
    } else if let Some(damage) = trial.damage_stats() {
        let tank = state.tanks[state.selected];
        let (cut, blast) = trial.weapon_losses();
        let crushed = damage.failures.saturating_sub(cut + blast);
        let status = if !state.fighting() {
            "Cease fire"
        } else if tank.next_shot > state.tick {
            "Reloading"
        } else {
            "Ready"
        };
        text(
            frame,
            Vec2::new(0., 27.),
            "SCORCHED EARTH   /   LIVE FIRE",
            21.,
            INK,
        );
        text(
            frame,
            Vec2::new(0., 22.5),
            format!(
                "{shape} hills · Tank {} · {:.0}° {:.1} m/s · {status} · {} s",
                state.selected + 1,
                tank.elevation.to_degrees(),
                tank.speed,
                o.tick
            ),
            15.,
            INK,
        );
        let line = if damage.failures == 0 {
            "Fire or drive through the grass. Watch for new shoots.".to_owned()
        } else {
            format!("Tissue lost · Shell {cut} · Blast {blast} · Crushed {crushed}")
        };
        text(
            frame,
            Vec2::new(0., 17.5),
            line,
            14.,
            RenderColor::rgb(0.98, 0.76, 0.45),
        );
    } else {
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
    }
    // Magnify the actual tissue cells, anchored on each seed's local origin.
    // The hill above stays at its physical scale.
    for (i, (id, origin)) in trial.origins().enumerate() {
        let x = (i as f32 - 1.) * 30.;
        let base = Vec2::new(x, -20.);
        let neighbor = trial.moss_neighbor(id);
        let cushions = o.tissues.iter().filter(|t| Some(t.organism) == neighbor);
        let radius = cushions
            .clone()
            .map(|t| t.cell[0].abs_diff(origin[0]))
            .max()
            .unwrap_or(0);
        let unit = 1.45_f32.min(14. / (radius as f32 + 0.75));
        // Reserve room for the full growth radius below the surface.
        let depth = 4.4 / f32::from(grass::RADIUS + 1);
        rect(
            frame,
            12,
            base + Vec2::new(-14.4, -4.5),
            base + Vec2::new(14.4, 7.),
            RenderColor::rgb(0.055, 0.11, 0.14),
        );
        if trial.cut_started() || trial.armed() {
            moving_patch(frame, trial, base, i, id, o);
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
                    length(trial, o, t) * unit,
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
        let label = if trial.mixed() {
            let mut moss = 0;
            if focus.is_some() && focus == neighbor {
                rect(
                    frame,
                    15,
                    base + Vec2::new(-14.4, 6.85),
                    base + Vec2::new(14.4, 7.05),
                    RenderColor::rgb(0.41, 0.84, 0.68),
                );
            }
            for t in cushions {
                let foot = base + Vec2::X * ((t.cell[0] - origin[0]) as f32 * unit);
                cushion(frame, 15, t, foot, Vec2::Y * unit, false);
                moss += usize::from(t.health > 0);
                shaded += usize::from(t.shade_ticks > 0 && t.health > 0);
            }
            format!("Grass {count} · Moss {moss} · Shade {shaded}")
        } else {
            format!("Shoots {count} · Shaded {shaded}")
        };
        text(frame, base + Vec2::Y * 5.55, label, 13., INK);
    }
    draw_buttons(frame, trial);
}

fn draw_buttons(frame: &mut RenderFrame, trial: &grass::Trial) {
    for (command, label, at, half) in buttons(trial) {
        let cuts = trial.grove.as_ref().map(|g| g.cuts);
        let tint = match command {
            Command::Collapse if cuts == Some(2) => RenderColor::rgb(0.11, 0.16, 0.17),
            Command::Fire => RenderColor::rgb(0.69, 0.23, 0.13),
            Command::Collapse | Command::Barrage if trial.cut_started() => {
                RenderColor::rgb(0.11, 0.16, 0.17)
            }
            Command::Collapse => RenderColor::rgb(0.14, 0.42, 0.29),
            Command::Barrage => RenderColor::rgb(0.55, 0.25, 0.13),
            _ => RenderColor::rgb(0.13, 0.25, 0.30),
        };
        rect(frame, 18, at - half, at + half, tint);
        let caption = match command {
            Command::Collapse if cuts == Some(1) => "Undercut",
            Command::Collapse if trial.grove.as_ref().is_some_and(|g| g.trees.is_empty()) => {
                "No trees"
            }
            Command::Collapse if trial.cut_started() || cuts == Some(2) => "Cut done",
            Command::Barrage if trial.cut_started() => "Reset first",
            _ => label,
        };
        text(frame, at, caption, 14., INK);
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
    o: &Plants,
) {
    let loose = !trial.mixed() && index == 2 && trial.chipped();
    let neighbor = trial.moss_neighbor(id);
    let cells: Vec<_> = o
        .tissues
        .iter()
        .filter(|t| {
            (t.organism == id || Some(t.organism) == neighbor) && (!loose || t.support.is_none())
        })
        .filter_map(|t| Some((t, trial.pose(t.id)?)))
        .collect();
    let roots = cells
        .iter()
        .filter(|(t, _)| t.role == Role::Root && t.health > 0 && t.support.is_some())
        .count();
    let label = if trial.mixed() {
        let living = cells.iter().filter(|(t, _)| t.health > 0);
        let shoots = living
            .clone()
            .filter(|(t, _)| t.role == Role::Shoot)
            .count();
        let moss = living.filter(|(t, _)| t.role == Role::Moss).count();
        format!("Shoots {shoots} · Roots {roots} · Moss {moss}")
    } else if trial.armed() {
        let shoots = cells
            .iter()
            .filter(|(t, _)| t.role == Role::Shoot && t.health > 0)
            .count();
        format!("Shoots {shoots} · Roots {roots}")
    } else if loose {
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
        if trial.armed() {
            text(
                frame,
                base,
                "Patch lost",
                14.,
                RenderColor::rgb(0.86, 0.65, 0.42),
            );
        } else if loose {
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
    let size = |t: &Tissue| length(trial, o, t) * CELL_SIZE;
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
        if t.role == Role::Moss {
            if let Some((foot, up, corner)) = trial.moss_foot(t) {
                cushion(
                    frame,
                    15,
                    t,
                    base + (foot - center) * scale,
                    up * unit,
                    corner,
                );
            }
        } else if t.role == Role::Shoot {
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
            let tint = if t.health == 0 {
                RenderColor::rgb(0.48, 0.32, 0.19)
            } else {
                tint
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
