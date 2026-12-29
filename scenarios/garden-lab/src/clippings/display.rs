//! Scene and status use the same five summaries. Only the dashed tip is
//! prospective. Solid tissue, colour and links come from the plant runtime.
use super::*;
use plants::{Rejection, grass::rooting::SETTLE};

const MINT: RenderColor = RenderColor::rgb(0.36, 0.97, 0.71);
const SKY: RenderColor = RenderColor::rgb(0.44, 0.83, 1.);
const GOLD: RenderColor = RenderColor::rgb(1., 0.81, 0.32);
const PINK: RenderColor = RenderColor::rgb(1., 0.55, 0.74);
const FAINT: RenderColor = RenderColor::rgb(0.69, 0.75, 0.82);
const NAMES: [&str; 5] = [
    "Root + shoot",
    "Runner",
    "Shoot",
    "Dead root",
    "Intact turf",
];

fn label(
    f: &mut RenderFrame,
    x: f32,
    y: f32,
    size: f32,
    color: RenderColor,
    text: impl Into<String>,
) {
    let mut t = RenderText::new(RenderPoint::new(x, y), text);
    t.size = size;
    t.color = color;
    t.anchor = TextAnchor::Center;
    f.push_primitive(10, RenderPrimitive::Text(t));
}

fn phase_text(phase: Phase) -> &'static str {
    match phase {
        Phase::NoDirt => "No dirt",
        Phase::Sliding => "Sliding",
        Phase::Settling => "Settling",
        Phase::Growing => "Root forming",
        Phase::Refused(Rejection::Unaffordable) => "Low stores",
        Phase::Refused(Rejection::WorkLimit | Rejection::TissueLimit) => "At limit",
        Phase::Refused(Rejection::Space) => "Blocked",
        Phase::Refused(_) => "No support",
    }
}

impl Trial {
    fn summary(&self, o: &Observation, i: usize) -> (&'static str, RenderColor, f32) {
        let mut own = o
            .tissues
            .iter()
            .filter(|t| t.organism == i as u64 + 1 && t.health > 0);
        let Some(t) = own.clone().next() else {
            return ("Dead", FAINT, 0.);
        };
        if t.support.is_some() {
            let text = if self.established[i] == 0 {
                "Still rooted"
            } else if own.all(|t| t.stores[2] == 0) {
                "Rooted, 0 energy"
            } else {
                "Re-rooted"
            };
            return (text, MINT, 1.);
        }
        if self
            .loose
            .get(&t.id)
            .is_some_and(|&end| self.physical < end)
        {
            return ("In flight", SKY, 0.);
        }
        let Some(parent) = own
            .filter(|t| matches!(t.role, Role::Root | Role::Runner))
            .max_by_key(|t| self.recovery.attempt(t.id).map(|a| (a.settled, a.growth)))
        else {
            return ("No root", STRESSED, 0.);
        };
        let Some(a) = self.recovery.attempt(parent.id) else {
            return ("Landed", SKY, 0.);
        };
        let (color, progress) = match a.phase {
            Phase::Growing => (GOLD, a.growth.as_secs_f32()),
            Phase::Settling => (SKY, a.settled.as_secs_f32() / SETTLE.as_secs_f32()),
            _ => (STRESSED, 0.),
        };
        (phase_text(a.phase), color, progress)
    }

    pub fn diagnostics(&self, o: &Observation) -> serde_json::Value {
        let points:Vec<_>=self.loose.keys().map(|&id| {
            let a=self.recovery.attempt(id);
            serde_json::json!({"id":id,"landed":self.loose[&id]<=self.physical,
                "phase":a.map(|a|phase_text(a.phase)), "cell":a.map(|a|a.site.cell),
                "settled_ms":a.map(|a|a.settled.as_millis()), "growth_ms":a.map(|a|a.growth.as_millis())})
        }).collect();
        let intake: Vec<_> = o
            .ledger
            .roots
            .iter()
            .map(|(id, e)| {
                serde_json::json!({
                    "id":id,"eligible":e.eligible,"offered":e.offered,"accepted":e.accepted
                })
            })
            .collect();
        serde_json::json!({
            "age":self.age_at_cut+o.tick,"physical_ms":self.physical.as_millis(),"moving":self.moving,
            "established":self.established,"points":points,"intake":intake,"samples":self.samples,"swept":self.swept,
            "columns":(0..5).map(|i|self.summary(o,i).0).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn render(&self, s: &GardenLabState) -> RenderFrame {
        let mut f = RenderFrame::new(Camera2::new(RenderPoint::new(0., 0.), 19.));
        let o = s.plants.observe();
        let roots = s.roots();
        let motion = s.world.motion(s.assembly.body()).unwrap();
        let bed = Frame {
            terrain: &s.terrain,
            geometry: &s.geometry,
            position: motion.position,
            angle: motion.angle,
        };
        let place = |t: &Tissue, p: RenderPoint| {
            let v = Vec2::X.rotate_radians(motion.angle) * self.slide(t.id);
            RenderPoint::new(p.x + v.x, p.y + v.y + self.rise(t.id))
        };
        let at = |t: &Tissue, x: f32, y: f32| place(t, bed.point(t.cell, Vec2::new(x, y)));
        let selected = o.tissues.get(s.selected % o.tissues.len().max(1));
        let sky = RenderColor::rgb(0.055, 0.085, 0.13);
        f.push_primitive(
            -2,
            garden_segment(
                RenderPoint::new(-24., 0.),
                RenderPoint::new(24., 0.),
                19.,
                sky,
            ),
        );
        // Soil bands follow the actual rotating bed.
        for (i, color) in [
            RenderColor::rgb(0.18, 0.13, 0.14),
            RenderColor::rgb(0.22, 0.15, 0.14),
            RenderColor::rgb(0.28, 0.18, 0.14),
            RenderColor::rgb(0.34, 0.22, 0.15),
        ]
        .into_iter()
        .enumerate()
        {
            let edge = |x| bed.point([12, i as i32], Vec2::new(x, 0.));
            f.push_primitive(0, garden_segment(edge(-12.5), edge(12.5), 1.02, color));
            for x in 0..25 {
                let center = bed.point(
                    [x, i as i32],
                    Vec2::new(
                        libm::sinf(x as f32 * 27. + i as f32) * 0.35,
                        libm::cosf((x + i as i32) as f32 * 2.) * 0.35,
                    ),
                );
                f.push_primitive(
                    0,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        center,
                        0.048,
                        RenderColor::rgb(0.45, 0.30, 0.20),
                    )),
                );
            }
        }
        if s.inspect {
            links(&mut f, &bed, &o, &place);
        }
        for t in &o.tissues {
            if !s.inspect && t.role != Role::Shoot {
                continue;
            }
            let color = if t.health == 0 {
                FAINT
            } else if t.shortage_ticks > 0 || t.shade_ticks > 0 {
                STRESSED
            } else if t.role == Role::Shoot {
                RenderColor::rgb(0.36, 0.93, 0.42)
            } else if t.role == Role::Runner {
                MINT
            } else {
                RenderColor::rgb(1., 0.94, 0.78)
            };
            let p = |x, y| at(t, x, y);
            match t.role {
                Role::Shoot => {
                    let growth = t.development[2] as f32 / o.config.development_per_size[2] as f32;
                    let h = 0.86 + 0.44 * (t.size as f32 - 1. + growth);
                    let bend = 0.11 * libm::sinf(self.physical.as_secs_f32() * 2. + t.id as f32);
                    for lean in [-0.48, 0.12, 0.52] {
                        let tip = lean + bend;
                        let height = h * (1. - 0.75 * lean.abs());
                        f.push_primitive(
                            3,
                            RenderPrimitive::Polygon(RenderPolygon::filled(
                                vec![
                                    p(-0.09, -0.47),
                                    p(tip * 0.34 - 0.07, height * 0.52),
                                    p(tip, height),
                                    p(tip * 0.34 + 0.06, height * 0.45),
                                    p(0.09, -0.47),
                                ],
                                color,
                            )),
                        );
                    }
                }
                Role::Runner => {
                    f.push_primitive(3, garden_segment(p(-0.43, 0.), p(0.43, 0.), 0.15, color));
                    for x in [-0.38, 0.38] {
                        f.push_primitive(
                            3,
                            RenderPrimitive::Circle(RenderCircle::filled(p(x, 0.), 0.11, color)),
                        );
                    }
                }
                Role::Root => {
                    f.push_primitive(3, garden_segment(p(0., 0.32), p(0., -0.38), 0.13, color));
                    for (x, y) in [(-0.31, 0.12), (0.26, 0.), (-0.22, -0.15)] {
                        f.push_primitive(3, garden_segment(p(0., y), p(x, y - 0.27), 0.065, color));
                    }
                }
                _ => {}
            }
            if let Some(a) = self
                .recovery
                .attempt(t.id)
                .filter(|a| a.phase == Phase::Growing)
            {
                let base = if t.role == Role::Runner { 0. } else { -0.35 };
                for j in 1..=(a.growth.as_secs_f32() * 6.).ceil() as usize {
                    f.push_primitive(
                        4,
                        RenderPrimitive::Circle(RenderCircle::filled(
                            p(0., base - j as f32 * 0.16),
                            0.055,
                            GOLD,
                        )),
                    );
                }
            }
            if selected == Some(t) {
                let mut ring = RenderCircle::new(p(0., 0.), 0.55);
                ring.stroke = Some(Stroke::new(PINK, 2.));
                f.push_primitive(5, RenderPrimitive::Circle(ring));
            }
        }
        if s.shade {
            let p = s.terrain.cell_center(CellCoord::new(s.shade_x, 6));
            f.push_primitive(
                5,
                garden_segment(
                    RenderPoint::new(p.x - 2.8, p.y),
                    RenderPoint::new(p.x + 2.8, p.y),
                    0.26,
                    PINK,
                ),
            );
        }
        for (i, &column) in COLUMNS.iter().enumerate() {
            let x = (column - 12) as f32;
            let (status, color, progress) = self.summary(&o, i);
            label(&mut f, x, 5., 15., RenderColor::WHITE, NAMES[i]);
            label(&mut f, x, 4.12, 13., color, status);
            let a = RenderPoint::new(x - 1.45, 3.49);
            f.push_primitive(
                1,
                garden_segment(
                    a,
                    RenderPoint::new(x + 1.45, 3.49),
                    0.10,
                    RenderColor::rgb(0.18, 0.24, 0.3),
                ),
            );
            if progress > 0. {
                f.push_primitive(
                    2,
                    garden_segment(a, RenderPoint::new(a.x + progress * 2.9, 3.49), 0.10, color),
                );
            }
        }
        let state = if o.tick >= MAX_TICKS {
            "Complete"
        } else if s.paused {
            "Paused"
        } else {
            "Running"
        };
        label(
            &mut f,
            0.,
            8.55,
            17.,
            MINT,
            format!(
                "GARDEN LAB    /    Grass clippings      {state}   {}x     {:.2}s   /   plant tick {}",
                s.speed,
                self.physical.as_secs_f32(),
                o.tick
            ),
        );
        label(
            &mut f,
            0.,
            7.43,
            14.,
            FAINT,
            format!(
                "Sun {}     Nutrients {}     Water {}     Soil {}     Tissues {} / {}",
                s.intensity,
                s.availability[0],
                s.availability[1],
                if self.moving { "moving" } else { "still" },
                o.tissues.len(),
                s.grass.traits.max_tissues
            ),
        );
        label(
            &mut f,
            0.,
            6.28,
            15.,
            GOLD,
            format!(
                "Up / down      <  {}  >      Space to use",
                CONTROLS[s.control].0
            ),
        );
        if let Some(t) = selected {
            let contact = if t.support.is_some() {
                roots.soil(t.cell).is_some()
            } else {
                self.points(&roots, &o)
                    .get(&t.id)
                    .is_some_and(|p| p.soil.is_some())
            };
            let a = self.recovery.attempt(t.id);
            let clock = if let Some(a) = a {
                format!(
                    "settled {} / 500 ms    growth {} / 1000 ms",
                    a.settled.as_millis(),
                    a.growth.as_millis()
                )
            } else {
                format!(
                    "{}    {} links",
                    self.summary(&o, t.organism as usize - 1).0,
                    o.connections
                        .iter()
                        .filter(|(a, b)| *a == t.id || *b == t.id)
                        .count()
                )
            };
            let accepted = o.ledger.roots.get(&t.id).map_or([0; 3], |e| e.accepted);
            label(
                &mut f,
                0.,
                -5.52,
                15.,
                PINK,
                format!(
                    "Patch {}    {:?} #{}    health {}    patch age {}s    stores {:?}",
                    t.organism,
                    t.role,
                    t.id,
                    t.health,
                    self.age_at_cut + o.tick,
                    t.stores
                ),
            );
            label(
                &mut f,
                0.,
                -6.53,
                14.,
                SKY,
                format!(
                    "Dirt {}    absorbed {:?}    {clock}",
                    if contact { "yes" } else { "no" },
                    accepted
                ),
            );
        }
        label(
            &mut f,
            0.,
            -7.62,
            13.,
            FAINT,
            format!(
                "Bed total this tick     upkeep {:?}    growth {:?}    loss {:?}",
                o.ledger.maintenance, o.ledger.growth, o.ledger.loss
            ),
        );
        label(
            &mut f,
            0.,
            -8.57,
            13.,
            FAINT,
            "Stores in order     nutrients   /   water   /   energy",
        );
        f
    }
}
