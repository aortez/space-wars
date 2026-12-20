use super::*;
use crate::response::{CREST, Trial};

const GOLD: RenderColor = RenderColor::rgb(1., 0.78, 0.41);
const PLATE: RenderColor = RenderColor::rgb(0.055, 0.10, 0.145);
const FAINT: RenderColor = RenderColor::rgb(0.56, 0.69, 0.72);
const MINT: RenderColor = RenderColor::rgb(0.49, 0.93, 0.78);

/// Mark lasting damage on the cell that owns it, including a piece that
/// already fell or a grain that has since settled back into the field.
pub(super) fn cracks(frame: &mut RenderFrame, terrain: &Terrain, center: Vec2, angle: f32) {
    let width = terrain.width() as usize;
    for (i, cell) in terrain.cells().iter().enumerate() {
        if cell.material == MaterialId::VOID
            || cell.durability == crate::response::seam::hardness(cell.material)
        {
            continue;
        }
        let at = terrain.cell_center(engine_terrain::CellCoord::new(
            (i % width) as i32,
            (i / width) as i32,
        ));
        // Vary the direction by position, never by frame. A deeper crack
        // occupies more of the damaged cell.
        let direction = (i % 13) as f32 * 2.4;
        let size = 0.2
            + 0.24
                * (1.
                    - f32::from(cell.durability)
                        / f32::from(crate::response::seam::hardness(cell.material)));
        let to_world = |offset: Vec2| {
            let line = offset.rotate_radians(direction) * (size * terrain.cell_size());
            point(center + (at + line).rotate_radians(angle))
        };
        let ink = Stroke::new(GOLD, 1.);
        let points = [
            Vec2::new(-1., 0.15),
            Vec2::new(-0.15, -0.3),
            Vec2::new(0.1, 0.32),
            Vec2::new(1., -0.15),
        ]
        .map(to_world);
        for segment in points.windows(2) {
            frame.push_primitive(
                -3,
                RenderPrimitive::Line(RenderLine::new(segment[0], segment[1], ink)),
            );
        }
    }
}

/// Trail length follows the current velocity. The small dots are the
/// actual contact proxies, including those now resting on a moving piece.
pub(super) fn dust(frame: &mut RenderFrame, state: &ScorchedState, trial: &Trial) {
    for at in state.wheel_cuts() {
        let d = Vec2::new(0.18, 0.035);
        rect(frame, 9, at - d, at + d, RenderColor::rgb(1., 0.43, 0.28));
    }
    if let Some((toe, top, fraction)) = state.bank_strain() {
        let d = Vec2::new(0.05, 0.);
        rect(frame, 9, toe - d, toe + (top - toe) * fraction + d, GOLD);
    }
    if state.mud_report().is_some() {
        for (lo, hi) in state.mud_patches() {
            rect(frame, -2, lo, hi, RenderColor::rgb(0.57, 0.36, 0.20));
        }
    }
    for at in state.sediment_deposits() {
        rect(
            frame,
            9,
            at - Vec2::new(0.20, 0.08),
            at + Vec2::new(0.20, 0.08),
            MINT,
        );
    }
    for (at, resting) in state.sediment_grains() {
        frame.push_primitive(
            9,
            RenderPrimitive::Circle(RenderCircle {
                center: point(at),
                radius: if resting { 0.055 } else { 0.04 },
                fill: Some(Fill::new(if resting {
                    GOLD
                } else {
                    RenderColor::rgb(1., 0.69, 0.35)
                })),
                stroke: None,
            }),
        );
    }
    let dust = &trial.dust;
    let ground = &state.terrain[0];
    let pose = state.physics.motion(ground.assembly.body()).unwrap();
    if let Some(raised) = state.valley_fill() {
        for at in raised {
            let d = Vec2::new(0.14, 0.055);
            frame.push_primitive(
                1,
                RenderPrimitive::Line(RenderLine::new(
                    point(at - d),
                    point(at + d),
                    Stroke::new(MINT, 1.4),
                )),
            );
        }
    }
    for &(x, y) in &dust.deposits {
        let at = ground
            .terrain
            .cell_center(engine_terrain::CellCoord::new(x, y));
        let world =
            |v: Vec2| point(pose.position + (at + v * CELL_SIZE).rotate_radians(pose.angle));
        for dy in [-0.13, 0.13] {
            frame.push_primitive(
                1,
                RenderPrimitive::Line(RenderLine::new(
                    world(Vec2::new(-0.26, dy)),
                    world(Vec2::new(0.26, dy)),
                    Stroke::new(MINT, 1.4),
                )),
            );
        }
    }
    for p in &dust.packets {
        let motion = state.physics.motion(p.grain.body()).unwrap();
        let at = motion.position;
        let speed = motion.linear_velocity.length();
        if speed > 3. {
            let tail = motion.linear_velocity * (1. / 60.0_f32).min(0.55 / speed);
            frame.push_primitive(
                1,
                RenderPrimitive::Line(RenderLine::new(
                    point(at - tail),
                    point(at),
                    Stroke::new(RenderColor::rgba(1., 0.76, 0.4, 0.4), 1.),
                )),
            );
        }
        let color = if p.grain.cell().material != DIRT {
            rock_color(p.grain.cell().material)
        } else if p.on_starting_strip {
            MINT
        } else if p.resting() {
            GOLD
        } else {
            RenderColor::rgb(1., 0.92, 0.72)
        };
        frame.push_primitive(
            if p.on_starting_strip { 0 } else { 1 },
            RenderPrimitive::Circle(RenderCircle {
                center: point(at),
                radius: p.grain.radius(),
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
    }
}

const TAB_HALF_WIDTH: f32 = 1.52;

fn tabs() -> impl Iterator<Item = (Landscape, Vec2, Command)> {
    Landscape::ALL
        .into_iter()
        .zip([
            Command::Bank,
            Command::Hillside,
            Command::Roof,
            Command::Collapse,
            Command::Drop,
            Command::Course,
            Command::Quarry,
            Command::Cascade,
            Command::Flooded,
            Command::Seam,
            Command::Press,
            Command::Fracture,
            Command::Faults,
            Command::Crossing,
            Command::Demolition,
            Command::Moon,
        ])
        .enumerate()
        .map(|(i, (scene, command))| {
            (
                scene,
                Vec2::new((i as f32 - 7.5) * (2. * TAB_HALF_WIDTH + 0.1), 13.5),
                command,
            )
        })
}

fn toggle(scene: Landscape) -> Vec2 {
    Vec2::new(0., if scene.deep() { -20.1 } else { -11.1 })
}

pub(crate) fn response_button(at: Vec2, scene: Landscape) -> Option<Command> {
    if scene.has_laser() && (at.x + 17.).abs() <= 6.5 && (at.y - 7.).abs() <= 0.95 {
        return Some(Command::Strength);
    }
    let d = at - toggle(scene);
    if d.x.abs() <= 5. && d.y.abs() <= 1. {
        return Some(Command::Barrage);
    }
    if matches!(scene, Landscape::Bank | Landscape::Split | Landscape::Dam)
        && at.x.abs() <= 9.
        && (at.y - 7.).abs() < 0.85
    {
        return Some(Command::Strength);
    }
    if scene == Landscape::Dam && (at.y - 7.).abs() < 0.85 && (10.0..=23.5).contains(&at.x.abs()) {
        return Some(if at.x < 0. {
            Command::Mud
        } else {
            Command::Debris
        });
    }
    if scene == Landscape::Dam && (at.y - 5.).abs() < 0.85 && (10.0..=23.5).contains(&at.x.abs()) {
        return Some(if at.x < 0. {
            Command::Ruts
        } else {
            Command::Slides
        });
    }
    tabs().find_map(|(_, center, command)| {
        let d = at - center;
        (d.x.abs() <= TAB_HALF_WIDTH && d.y.abs() <= 1.25).then_some(command)
    })
}

pub(super) fn marker(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    i: usize,
    at: Vec2,
    color: RenderColor,
) {
    let health = state.tanks[i].health;
    if health <= 0. {
        return;
    }
    let bar = at + Vec2::Y * 4.05;
    rect(
        frame,
        7,
        bar - Vec2::new(1.75, 0.1),
        bar + Vec2::new(1.75, 0.1),
        PLATE,
    );
    let start = bar - Vec2::new(1.7, 0.06);
    rect(
        frame,
        8,
        start,
        start + Vec2::new(3.4 * health / 100., 0.12),
        color,
    );
    if i == state.selected || state.config.two_player {
        polygon(
            frame,
            8,
            [
                bar + Vec2::new(-0.26, 0.7),
                bar + Vec2::new(0.26, 0.7),
                bar + Vec2::new(0., 0.32),
            ],
            color,
        );
    }
}

/// On a small screen the whole hop is about one pixel high. Use the same
/// magnification on both axes and a fixed line at the original surface.
fn crest_detail(frame: &mut RenderFrame, state: &ScorchedState, trial: &Trial) {
    const ZOOM: f32 = 6.;
    const BASE: f32 = 4.5;
    rect(frame, 10, Vec2::new(-9., 4.), Vec2::new(9., 6.15), PLATE);
    frame.push_primitive(
        11,
        RenderPrimitive::Line(RenderLine::new(
            point(Vec2::new(-9., BASE)),
            point(Vec2::new(9., BASE)),
            Stroke::new(FAINT, 1.),
        )),
    );
    for p in trial.dust.packets.iter().filter(|p| p.on_starting_strip) {
        let m = state.physics.motion(p.grain.body()).unwrap();
        let at = (m.position - CREST) * ZOOM + Vec2::Y * BASE;
        let radius = p.grain.radius() * ZOOM;
        if at.x.abs() + radius <= 9. && at.y - radius >= 4. && at.y + radius <= 6.15 {
            frame.push_primitive(
                12,
                RenderPrimitive::Circle(RenderCircle {
                    center: point(at),
                    radius,
                    fill: Some(Fill::new(MINT)),
                    stroke: None,
                }),
            );
        }
    }
}

fn fault_panel(frame: &mut RenderFrame, r: &crate::FaultReport, tick: u64) {
    for s in r
        .steps
        .iter()
        .rev()
        .take_while(|s| tick.saturating_sub(s.tick) <= 4)
    {
        let at = Vec2::new(s.x, s.y);
        let d = Vec2::new(0.16, 0.16);
        let tint = if s.branch {
            MINT
        } else if s.landing {
            TEAMS[1]
        } else {
            GOLD
        };
        line(frame, at - d, at + d, tint, 2.);
        let other = Vec2::new(-d.x, d.y);
        line(frame, at - other, at + other, tint, 2.);
    }
    let label = if r.refused {
        "At capacity".into()
    } else {
        format!("Freed   {:.2} t", r.released_tonnes)
    };
    for (x, txt) in [
        (0., label),
        (16., format!("Split   {:.2} t", r.split_tonnes)),
    ] {
        let pos = Vec2::new(x, 7.);
        let half = Vec2::new(7.85, 0.95);
        rect(frame, 10, pos - half, pos + half, PLATE);
        text(
            frame,
            pos,
            txt,
            14.,
            if r.active == 0 { MINT } else { GOLD },
        );
    }
}

fn fracture_panel(frame: &mut RenderFrame, f: &crate::FractureReport) {
    use crate::SupportLayout;
    let label = match f.span.layout {
        SupportLayout::Long => "Wide",
        SupportLayout::Short => "Close",
        SupportLayout::Anvil => "Anvil",
        SupportLayout::Drop => "Drop",
    };
    for j in &f.joints {
        if j.broke != 0 {
            continue;
        }
        let at = Vec2::new(j.x, j.y);
        let normal = Vec2::Y.rotate_radians(j.angle);
        let tint = if j.integrity < 1. {
            TEAMS[1]
        } else if j.load > 0.5 {
            GOLD
        } else {
            MINT
        };
        frame.push_primitive(
            7,
            RenderPrimitive::Line(RenderLine::new(
                point(at - normal),
                point(at + normal),
                Stroke::new(tint, 1.5),
            )),
        );
    }
    for (x, value) in [
        (0., format!("{label}   {} / 7 broken", f.breaks)),
        (16., format!("Peak bend   {:.2}°", f.max_turn.to_degrees())),
    ] {
        let pos = Vec2::new(x, 7.);
        let half = Vec2::new(7.85, 0.95);
        rect(frame, 10, pos - half, pos + half, PLATE);
        text(
            frame,
            pos,
            value,
            14.,
            if f.breaks == 0 { MINT } else { GOLD },
        );
    }
}

fn crossing_panel(frame: &mut RenderFrame, released: bool, r: &crate::CrossingReport) {
    let tint = if r.ratio > 1. {
        RenderColor::rgb(1., 0.34, 0.26)
    } else if r.ratio > 0.8 {
        GOLD
    } else {
        MINT
    };
    if r.ratio > 0. {
        for [x, y] in [r.left, r.right] {
            let foot = Vec2::new(x, y);
            for dx in [-0.24, 0.24] {
                line(frame, foot, foot + Vec2::new(dx, -0.35), MINT, 2.);
            }
        }
        let at = Vec2::new(r.axis[0], r.axis[1]);
        let bar = Vec2::new(0.27, 0.07);
        rect(frame, 9, at - bar, at + bar, tint);
    }
    let status = if r.refused {
        "At capacity".to_owned()
    } else if r.split != 0 {
        format!("Split  {:.2} t", r.split_tonnes)
    } else if r.ratio > 0. {
        format!("Stress  {:.2}x", r.ratio)
    } else if r.landed > 0 {
        "Unseated".to_owned()
    } else if released {
        "Falling".to_owned()
    } else {
        "Cut the foot".to_owned()
    };
    for (x, txt) in [
        (1., status),
        (16., format!("Load {:.1} t   Wear {}", r.borne, r.damage)),
    ] {
        let pos = Vec2::new(x, 7.);
        let d = Vec2::new(7., 0.95);
        rect(frame, 10, pos - d, pos + d, PLATE);
        text(frame, pos, txt, 14., tint);
    }
}

fn demolition_panel(
    frame: &mut RenderFrame,
    state: &ScorchedState,
    r: &crate::DemolitionReport,
    integrity: f32,
) {
    for path in &r.paths {
        let tip = state.view_point(Vec2::new(path.point[0], path.point[1]));
        let h = (0.11 * path.tonnes.sqrt()).clamp(0.22, 1.1);
        let color = if path.ground { MINT } else { GOLD };
        let half = Vec2::new(0.045, 0.);
        rect(frame, 9, tip - half, tip + half + Vec2::new(0., h), color);
        for i in 0..3 {
            let y = i as f32 * 0.08;
            let size = Vec2::new(0.07 + y, 0.);
            let at = tip + Vec2::new(0., y);
            rect(frame, 9, at - size, at + size + Vec2::new(0., 0.08), color);
        }
    }
    let tint = if r.ratio > 1. || integrity == 0. {
        TEAMS[1]
    } else {
        MINT
    };
    if r.ratio > 0. {
        let at = state.view_point(Vec2::new(r.axis[0], r.axis[1]));
        let bar = Vec2::new(0.25, 0.06);
        rect(
            frame,
            9,
            at - bar,
            at + bar,
            if r.ratio > 1. { TEAMS[1] } else { GOLD },
        );
    }
    let status = if r.refused {
        "At capacity".to_owned()
    } else if integrity < 1. {
        format!("Frame {:.0}%", integrity * 100.)
    } else if state.arena().is_some() {
        format!(
            "{} levels   {:.0} kN",
            r.depth,
            r.borne * engine_rapier::SURFACE_GRAVITY
        )
    } else {
        format!("{} levels   {:.1} t", r.depth, r.borne)
    };
    for (x, txt) in [
        (1., status),
        (16., format!("{:.2}x   Splits {}", r.ratio, r.breaks)),
    ] {
        let pos = Vec2::new(x, 7.7);
        let d = Vec2::new(7., 0.7);
        rect(frame, 10, pos - d, pos + d, PLATE);
        text(frame, pos, txt, 14., tint);
    }
}

fn pillar_panel(frame: &mut RenderFrame, state: &ScorchedState) {
    let at = Vec2::new(-17., 7.);
    let d = Vec2::new(6.5, 0.95);
    let report = state.support_report();
    let mode = if let Some(r) = state.demolition_report() {
        demolition_panel(frame, state, r, state.press_report().unwrap().integrity);
        r.site.label()
    } else if let Some(r) = state.crossing_report() {
        crossing_panel(frame, state.terrain.len() > 1, r);
        r.mode.label()
    } else if let Some(f) = state.fault_report() {
        fault_panel(frame, f, state.tick);
        f.kind.label()
    } else if let Some(f) = state.fracture_report() {
        fracture_panel(frame, f);
        f.span.label()
    } else if let Some(Landscape::Press(mode)) = state.response.as_ref().map(|t| t.scene) {
        let p = state.press_report().unwrap();
        let force = p.load.map_or(0., |l| l.roof_kn.min(l.underside_kn));
        let limit = crate::PressReport::YIELD_KN;
        let tint = if p.integrity == 0. {
            TEAMS[1]
        } else if force > limit {
            GOLD
        } else {
            MINT
        };
        let when = if state.tanks[1].health <= 0. {
            "Last"
        } else {
            "P2"
        };
        for (x, value) in [
            (0., format!("{when}  {force:.0} / {limit:.0} kN")),
            (
                16.,
                format!("Frame {:.0}%   Plate {:.0}%", 100. * p.integrity, p.armor),
            ),
        ] {
            let pos = Vec2::new(x, 7.);
            let half = Vec2::new(7.85, 0.95);
            rect(frame, 10, pos - half, pos + half, PLATE);
            text(frame, pos, value, 14., tint);
        }
        mode.label()
    } else if let Some(r) = state.seam_report() {
        r.formation.label()
    } else if let Some(r) = state.reservoir_report() {
        match r.mode {
            ReservoirMode::Coupled => "Full",
            ReservoirMode::OneWay => "One way",
            ReservoirMode::Still => "No surge",
            ReservoirMode::NoScour => "No scour",
        }
    } else if let Some(c) = state.cascade_report() {
        match c.mode {
            CascadeMode::Both => "Hit + load",
            CascadeMode::Impact => "Hit only",
            CascadeMode::Weight => "Load only",
            CascadeMode::Off => "Neither",
        }
    } else {
        match report {
            None => "Stress off",
            Some(r) if r.on_top => "P2 on top",
            _ => "P2 below",
        }
    };
    rect(frame, 10, at - d, at + d, RIDGE_COLOR);
    text(frame, at, format!("Tab+K   {mode}"), 14., GOLD);
    let Some(load) = report else { return };
    let alert = RenderColor::rgb(1., 0.34, 0.26);
    for b in state.bearings() {
        if b.ratio < 0.1 {
            continue;
        }
        let tint = if b.ratio > 1. {
            alert
        } else if b.tension {
            GOLD
        } else {
            WATER_LINE
        };
        let bar = Vec2::new(0.20 * b.ratio.min(1.), 0.067);
        rect(frame, -4, b.center - bar, b.center + bar, tint);
    }
    if let Some(r) = state.seam_report() {
        for xy in state.wet_clay() {
            let d = Vec2::new(0.13, 0.05);
            rect(frame, 9, xy - d, xy + d, MINT);
        }
        for (x, label, color) in [
            (-17., format!("{} wet faces", r.wet_faces), WATER_LINE),
            (0., format!("{} washed out", r.washed), MINT),
            (17., format!("{} crumbled", load.shed), GOLD),
        ] {
            text(frame, Vec2::new(x, 5.65), label, 13., color);
        }
        return;
    }
    if let Some(r) = state.reservoir_report() {
        let water = state.flood_report().unwrap();
        let lines = [
            (
                format!(
                    "{:.1} m³ displaced",
                    state.debris_displaced().unwrap_or_default()
                ),
                WATER_LINE,
            ),
            (format!("{:.2} m³ past bank", water.downstream), INK),
            (
                format!(
                    "{} eroded   {} slides",
                    state.sediment_report().unwrap_or_default().eroded_cells,
                    state.soil_report().unwrap_or_default().slips
                ),
                GOLD,
            ),
        ];
        for (i, (line, tint)) in lines.into_iter().enumerate() {
            text(
                frame,
                at - Vec2::new(0., 1.8 + 1.3 * i as f32),
                line,
                13.,
                tint,
            );
        }
        text(
            frame,
            Vec2::new(17., 7.),
            format!("Peak lift {:.0} kN", r.peak_lift_kn),
            14.,
            WATER_LINE,
        );
        return;
    }
    if let Some(c) = state.cascade_report() {
        let lines = [
            (
                format!("Peak {:.2}x   {:.1} t load", load.ratio, c.carried_tonnes),
                if load.ratio > 1. { alert } else { INK },
            ),
            (
                if c.lower_hits == 0 {
                    "No shelf hit yet".to_owned()
                } else {
                    format!("Hit {:.1} m/s", c.first_speed)
                },
                FAINT,
            ),
            (
                if c.refused > 0 || load.refused {
                    "No room for debris".to_owned()
                } else {
                    format!("Lower fall {:.2} t", c.secondary_tonnes)
                },
                GOLD,
            ),
        ];
        for (i, (line, tint)) in lines.into_iter().enumerate() {
            text(
                frame,
                at - Vec2::new(0., 1.8 + i as f32 * 1.3),
                line,
                13.,
                tint,
            );
        }
        return;
    }
    let status = if load.refused {
        "No room for debris".to_owned()
    } else if load.detached > 0 {
        format!("{:.2} t fell", load.detached_tonnes)
    } else {
        format!("Peak {:.2}x   {} shed", load.ratio, load.shed)
    };
    text(
        frame,
        at - Vec2::new(0., 1.8),
        status,
        14.,
        if load.ratio > 1. { alert } else { INK },
    );
    text(
        frame,
        at - Vec2::new(0., 3.15),
        "Gold pulls   Blue presses",
        13.,
        FAINT,
    );
    text(
        frame,
        at - Vec2::new(0., 4.4),
        "Red exceeds strength",
        13.,
        alert,
    );
}

fn laser_panel(frame: &mut RenderFrame, state: &ScorchedState, guns: &[Laser; 2]) {
    let mut status = "Hold Space to cut".to_owned();
    for (i, gun) in guns.iter().enumerate() {
        let x = if i == 0 { -16. } else { 16. };
        let tool = if gun.enabled { "LASER" } else { "SHELL" };
        text(
            frame,
            Vec2::new(x, 10.65),
            format!("P{}  {tool}   {:.1} kJ", i + 1, gun.charge_kj),
            14.,
            TEAMS[i],
        );
        let lo = Vec2::new(x - 5., 9.9);
        rect(frame, 10, lo, lo + Vec2::new(10., 0.1), RIDGE_COLOR);
        if gun.charge_kj > 0. {
            rect(
                frame,
                10,
                lo,
                lo + Vec2::new(10. * gun.charge_kj / Laser::CAPACITY_KJ, 0.1),
                TEAMS[i],
            );
        }
        if i == state.selected {
            status = if !gun.enabled {
                "J  Select laser".into()
            } else if gun.charge_kj == Laser::CAPACITY_KJ {
                "Hold Space to cut".into()
            } else if gun.charge_kj == 0. {
                "Laser empty".into()
            } else {
                format!("Cuts {}   {:.2} t freed", gun.cuts, gun.detached_tonnes)
            };
        }
        let Some(beam) = gun.active_beam(state.tick) else {
            continue;
        };
        if i == state.selected {
            status = match beam.stop {
                LaserStop::Clear => "Clear".into(),
                LaserStop::Blocked => "Beam blocked".into(),
                LaserStop::Scored => format!(
                    "Cuts {}   {}% left in cell",
                    gun.cuts,
                    beam.durability.unwrap()
                ),
                LaserStop::Cut => format!("Cuts {}   {:.2} t freed", gun.cuts, gun.detached_tonnes),
                LaserStop::LowCharge => "Too little charge to cut".into(),
                LaserStop::Full => "At capacity. Ground retained.".into(),
            };
        }
        for (color, width) in [
            (RenderColor::rgba(0.2, 0.95, 1., 0.30), 6.),
            (RenderColor::rgb(0.74, 1., 1.), 1.8),
        ] {
            frame.push_primitive(
                7,
                RenderPrimitive::Line(RenderLine::new(
                    point(state.view_point(beam.from)),
                    point(state.view_point(beam.to)),
                    Stroke::new(color, width),
                )),
            );
        }
        if beam.stop != LaserStop::Clear {
            frame.push_primitive(
                7,
                RenderPrimitive::Circle(RenderCircle {
                    center: point(state.view_point(beam.to)),
                    radius: if beam.stop == LaserStop::Cut {
                        0.23
                    } else {
                        0.13
                    },
                    fill: Some(Fill::new(GOLD)),
                    stroke: None,
                }),
            );
        }
    }
    let at = if state.support_report().is_some_and(|r| r.on_top) {
        Vec2::new(17., 7.)
    } else {
        Vec2::new(0., 10.65)
    };
    text(frame, at, status, 14., GOLD);
}

pub(super) fn panel(frame: &mut RenderFrame, state: &ScorchedState, trial: &Trial) {
    if state.arena().is_some() {
        // The quarry wall can reach above the camera.
        rect(frame, 9, Vec2::new(-25., 6.), Vec2::new(25., 12.25), PLATE);
    }
    for (scene, at, _) in tabs() {
        let on = scene.label() == trial.scene.label();
        rect(
            frame,
            10,
            at - Vec2::new(TAB_HALF_WIDTH, 1.25),
            at + Vec2::new(TAB_HALF_WIDTH, 1.25),
            if on { GOLD } else { RIDGE_COLOR },
        );
        text(frame, at, scene.label(), 12., if on { PLATE } else { INK });
    }
    let r = &trial.last;
    if let Some(guns) = &trial.lasers {
        laser_panel(frame, state, guns);
        pillar_panel(frame, state);
    } else if r.refused {
        text(
            frame,
            Vec2::new(0., 10.65),
            "At capacity. Ground retained.",
            14.,
            GOLD,
        );
    } else {
        for (x, value) in [
            (-19., format!("{} cracked", r.cracked)),
            (-10., format!("{} released", r.released)),
            (0., format!("{:.2} t detached", r.detached_tonnes)),
            (10., format!("{} loose", state.loose_cells())),
            (19., format!("{} settled", state.deposited_cells())),
        ] {
            text(frame, Vec2::new(x, 10.65), value, 14., FAINT);
        }
    }
    let floor = if trial.scene.deep() { -9. } else { 0. };
    let dust = trial.dust.report();
    if matches!(
        trial.scene,
        Landscape::Bank | Landscape::Split | Landscape::Dam
    ) {
        let label = if trial.scene == Landscape::Dam {
            let mud = state.mud_report().map_or_else(
                || "Enable mud".to_owned(),
                |r| format!("Mud on   ·   {} stirred", r.churned.iter().sum::<u64>()),
            );
            let debris = state.debris_displaced().map_or_else(
                || "Enable debris".to_owned(),
                |v| format!("Debris on   ·   {v:.2} m³"),
            );
            let soil = state.soil_report().unwrap_or_default();
            let cuts = if soil.ruts {
                format!("Ruts on   ·   {} open", soil.open)
            } else {
                "Enable ruts".to_owned()
            };
            let bank = if soil.slides {
                format!(
                    "Slides on   ·   {} slab{}",
                    soil.detached,
                    if soil.detached == 1 { "" } else { "s" }
                )
            } else {
                "Enable slides".to_owned()
            };
            for (x, y, label) in [
                (-16.75, 7., mud),
                (16.75, 7., debris),
                (-16.75, 5., cuts),
                (16.75, 5., bank),
            ] {
                rect(
                    frame,
                    10,
                    Vec2::new(x - 6.75, y - 0.85),
                    Vec2::new(x + 6.75, y + 0.85),
                    RIDGE_COLOR,
                );
                text(frame, Vec2::new(x, y), label, 13., GOLD);
            }
            if let Some(r) = state.sediment_report() {
                format!(
                    "Tab + K   ·   {} cut   {} packed   {} afloat",
                    r.eroded_cells, r.packed_cells, r.suspended
                )
            } else {
                "Tab + K   Enable erosion".to_string()
            }
        } else if dust.initial_cells == 0 {
            "Tab + K   Add crest layer".to_string()
        } else {
            crest_detail(frame, state, trial);
            format!("Tab + K   Crest 6×    {} shaken", r.crest_shaken)
        };
        rect(
            frame,
            10,
            Vec2::new(-9., 6.15),
            Vec2::new(9., 7.85),
            RIDGE_COLOR,
        );
        text(frame, Vec2::new(0., 7.), label, 13., MINT);
    }
    if let Some(guns) = trial.guns {
        for (i, gun) in guns.iter().enumerate() {
            let load = if gun.dirt { "DIRT" } else { "SHELL" };
            let status = match gun.feed {
                DirtFeed::Full => "  at capacity",
                DirtFeed::Blocked => "  blocked",
                DirtFeed::Ready => "",
            };
            let label = format!("P{}  {}   {} clods{}", i + 1, load, gun.remaining, status);
            text(
                frame,
                Vec2::new(if i == 0 { -12. } else { 12. }, 8.95),
                label,
                14.,
                TEAMS[i],
            );
        }
    } else if let (Some(guns), Some(report)) = (state.water_guns(), state.flood_report()) {
        for (i, gun) in guns.iter().enumerate() {
            let label = if gun.blocked {
                "BLOCKED"
            } else if gun.water {
                "JET"
            } else {
                "SHELL"
            };
            text(
                frame,
                Vec2::new(if i == 0 { -16. } else { 16. }, 8.95),
                format!(
                    "P{}  {}  {:.1} m³",
                    i + 1,
                    label,
                    f64::from(gun.remaining) * WaterGun::VOLUME
                ),
                14.,
                TEAMS[i],
            );
        }
        let amount = if (0.0000005..0.001).contains(&report.downstream) {
            format!("{:.0} mL", report.downstream * 1e6)
        } else if (0.001..0.1).contains(&report.downstream) {
            format!("{:.1} L", report.downstream * 1e3)
        } else {
            format!("{:.2} m³", report.downstream)
        };
        text(
            frame,
            Vec2::new(0., 8.95),
            format!("{amount} downstream"),
            14.,
            WATER_LINE,
        );
    } else if let Some(guns) = &trial.lasers {
        let cuts = guns.iter().map(|g| g.cuts).sum::<u32>();
        let mass = if state.arena().is_some() {
            r.detached_tonnes
        } else {
            0.
        } + guns.iter().map(|g| g.detached_tonnes).sum::<f32>()
            + state.support_report().map_or(0., |s| s.detached_tonnes)
            + trial.cascade.map_or(0., |c| c.detached_tonnes)
            + state.seam_report().map_or(0., |r| r.detached_tonnes);
        if let Some(r) = state.seam_report() {
            text(
                frame,
                Vec2::new(0., 8.85),
                format!(
                    "{} blasted   {:.2} t free   {} loose   {} packed",
                    trial.last.released,
                    mass + trial.last.detached_tonnes,
                    state.loose_cells(),
                    dust.packed_cells
                ),
                13.,
                FAINT,
            );
            if r.refused || trial.last.refused || state.support_report().is_some_and(|s| s.refused)
            {
                text(frame, Vec2::new(15., 7.), "At capacity", 13., GOLD);
            }
        } else if state.support_report().is_some_and(|r| r.on_top) {
            text(
                frame,
                Vec2::new(17., 5.2),
                format!("{cuts} cut    {mass:.2} t free"),
                14.,
                FAINT,
            );
            text(
                frame,
                Vec2::new(17., 3.85),
                format!("{} fine    {} packed", dust.packets, dust.packed_cells),
                13.,
                FAINT,
            );
        } else {
            text(
                frame,
                Vec2::new(
                    0.,
                    if trial.demolition.is_some() {
                        9.2
                    } else {
                        8.85
                    },
                ),
                format!(
                    "Cuts {cuts}     {mass:.2} t detached     {} fine     {} packed",
                    dust.packets, dust.packed_cells
                ),
                13.,
                FAINT,
            );
        }
    } else if dust.enabled {
        let detail = if dust.kept_coarse > 0 {
            format!("{} kept coarse", dust.kept_coarse)
        } else {
            format!("{} on landing", dust.landing_cells)
        };
        for (x, value) in [
            (-19., format!("{} fine", dust.packets)),
            (-10., format!("{} at rest", dust.resting)),
            (0., format!("{} packed", dust.packed_cells)),
            (10., format!("{} lifted", dust.relifted)),
            (19., detail),
        ] {
            text(frame, Vec2::new(x, 8.95), value, 13., GOLD);
        }
    }
    rect(
        frame,
        10,
        Vec2::new(-24., floor - 15.),
        Vec2::new(24., floor - 9.7),
        PLATE,
    );
    for (i, x) in [(0, -15.5), (1, 15.5)] {
        let (hp, angle, power, _) = state.tank_summary(i);
        let angle = if state.arena().is_some() && state.tanks[i].facing < 0. {
            180. - angle
        } else {
            angle
        };
        let label = if hp <= 0. {
            format!("P{} OUT", i + 1)
        } else if trial.lasers.is_some_and(|guns| guns[i].enabled) {
            format!("P{}  {:.0} HP   {:.1}°   LASER", i + 1, hp, angle)
        } else {
            format!(
                "P{}  {:.0} HP   {:.0}°   {:.1} m/s",
                i + 1,
                hp,
                angle,
                power
            )
        };
        text(frame, Vec2::new(x, floor - 11.1), label, 14., TEAMS[i]);
    }
    let at = toggle(trial.scene);
    rect(
        frame,
        10,
        at - Vec2::new(5., 1.),
        at + Vec2::new(5., 1.),
        RIDGE_COLOR,
    );
    text(
        frame,
        at,
        if trial.guns.is_some() || trial.flood.is_some() || trial.lasers.is_some() {
            "J  SWITCH LOAD"
        } else if dust.enabled {
            "J  FINE DUST"
        } else {
            "J  COARSE"
        },
        14.,
        GOLD,
    );
    for (x, label) in [
        (-19.5, "A/D drive"),
        (
            -10.,
            if state.arena().is_some() {
                "Arrows pan / power"
            } else if trial.lasers.is_some() {
                "Arrows aim / shell"
            } else {
                "Arrows aim / power"
            },
        ),
        (0., "Space fire"),
        (7.5, "Tab tank"),
        (14., "V next"),
        (20., "T reset"),
    ] {
        text(frame, Vec2::new(x, floor - 13.45), label, 13., INK);
    }
}

const WATER_LINE: RenderColor = RenderColor::rgb(0.46, 0.93, 1.);

pub(super) fn water(frame: &mut RenderFrame, water: &engine_water::WaterWorld) {
    // Trace a single outline per connected sheet. Drawing a translucent
    // rectangle for each cell leaves bright seams where their pixels overlap.
    let tint = RenderColor::rgba(0.05, 0.54, 0.87, 0.48);
    let mut wet = water.pools()[0]
        .columns()
        .filter(|c| c.surface - c.bed >= 0.02)
        .peekable();
    let mut bed = Vec::new();
    let mut top = Vec::new();
    while let Some(mut c) = wet.next() {
        let mut x = c.left as f32;
        bed.push(Vec2::new(x, c.bed as f32));
        top.push(Vec2::new(x, c.surface as f32));
        loop {
            x = (c.left + c.width) as f32;
            let next = wet
                .next_if(|n| n.left == c.left + c.width && c.surface > n.bed && n.surface > c.bed);
            let Some(n) = next else {
                bed.push(Vec2::new(x, c.bed as f32));
                top.push(Vec2::new(x, c.surface as f32));
                break;
            };
            for (edge, a, b) in [(&mut bed, c.bed, n.bed), (&mut top, c.surface, n.surface)] {
                if a as f32 != b as f32 {
                    edge.push(Vec2::new(x, a as f32));
                    edge.push(Vec2::new(x, b as f32));
                }
            }
            c = n;
        }
        polygon(
            frame,
            7,
            bed.drain(..).chain(top.iter().rev().copied()),
            tint,
        );
        for pair in top.windows(2) {
            frame.push_primitive(
                7,
                RenderPrimitive::Line(RenderLine::new(
                    point(pair[0]),
                    point(pair[1]),
                    Stroke::new(WATER_LINE, 1.35),
                )),
            );
        }
        top.clear();
    }
    for i in 0..water.parcels().len() {
        if let Some(engine_water::ParcelForm::Droplet(drop)) = water.parcel_form(i) {
            polygon(frame, 3, drop.outline(), WATER_LINE);
        }
    }
}
