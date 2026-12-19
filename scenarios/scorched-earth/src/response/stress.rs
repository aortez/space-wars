//! Slow fracture under sustained bending in Quarry. Inspect horizontal
//! sections of the fixed rock above the road. Each connected mass above
//! a section loads only its own bearings. Free bodies never load themselves.
use super::*;
use engine_terrain::CellCoord;

// Effective line capacities of the 2D section in kN/m. These are experimental
// beam strengths, distinct from the work to pulverize a cell with a laser.
pub(super) const TENSION: f32 = 13_000.;
pub(super) const COMPRESSION: f32 = 3. * TENSION;
pub(super) const QUANTUM: u8 = 5;

pub(super) fn wear(ratio: f32) -> f32 {
    DT * (65. * (ratio - 1.).max(0.).sqrt()).min(140.)
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct SupportReport {
    pub on_top: bool,
    /// Worst local stress divided by the remaining strength on that face.
    pub ratio: f32,
    pub moment_kn_m: f32,
    pub rock_tonnes: f32,
    pub tank_tonnes: f32,
    pub bearings: usize,
    pub damage: u32,
    pub shed: u32,
    pub detached: u32,
    pub detached_tonnes: f32,
    pub refused: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Bearing {
    pub center: Vec2,
    pub ratio: f32,
    pub tension: bool,
    pub durability: u8,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Support {
    report: SupportReport,
    cascade: bool,
    // Only the dominant crack grows. Until the next damage quantum its
    // progress belongs to this particular bearing and cannot jump a gap.
    front: Option<CellCoord>,
    progress: f32,
    #[serde(skip)]
    bearings: Vec<Bearing>,
}

impl ScorchedState {
    pub(super) fn enable_support(&mut self, on_top: bool) {
        if on_top {
            let target = Vec2::new(-1.75, 6.6);
            let delta = target - self.physics.motion(self.tanks[1].body).unwrap().position;
            for body in self.running_gear[1].bodies() {
                let m = self.physics.motion(body).unwrap();
                self.physics
                    .set_pose(body, m.position + delta, m.angle, true);
            }
            self.driving[1] = driving::TankDrive::new(target);
        }
        let mut support = Support {
            cascade: self.cascade_report().is_some(),
            report: SupportReport {
                on_top,
                ..Default::default()
            },
            ..Default::default()
        };
        support.measure(&self.terrain[0].terrain, &[], &[]);
        self.response.as_mut().unwrap().support = Some(support);
    }
}

pub(super) struct PointLoad {
    pub at: CellCoord,
    pub x: f32,
    pub mass: f32,
}

impl Duel {
    pub fn support_report(&self) -> Option<SupportReport> {
        Some(self.response.as_ref()?.support.as_ref()?.report)
    }

    pub fn bearings(&self) -> &[Bearing] {
        self.response
            .as_ref()
            .and_then(|t| t.support.as_ref())
            .map_or(&[], |s| &s.bearings)
    }

    // Only wheels with actual support share the vehicle mass. Keep
    // quasi-static wheel loads separate from transient impact impulses.
    pub(super) fn supported_wheels(
        &self,
        physics: &PhysicsWorld,
        mut apply: impl FnMut(engine_rapier::world::SurfaceContact, f32),
    ) {
        for gear in &self.running_gear {
            let contacts = gear.wheel_colliders().map(|wheel| {
                physics
                    .surface_contacts(wheel)
                    .filter(|c| c.normal.y > 0.5 && c.separation <= 0.025)
                    .min_by(|a, b| a.separation.total_cmp(&b.separation))
            });
            let n = contacts.iter().flatten().count();
            if n == 0 {
                continue;
            }
            let mass = gear
                .bodies()
                .iter()
                .filter_map(|&body| physics.body_mass(body))
                .sum::<f32>()
                / n as f32;
            for contact in contacts.into_iter().flatten() {
                apply(contact, mass);
            }
        }
    }

    fn wheel_loads(&self, physics: &PhysicsWorld) -> Vec<PointLoad> {
        let base = &self.terrain[0];
        let mut loads = Vec::with_capacity(4);
        self.supported_wheels(physics, |contact, mass| {
            let p = contact.local_surface;
            if contact.collider.entity == base.id
                && let Some(at) = base
                    .geometry
                    .contact_cell(&base.terrain, p.position, p.normal)
            {
                loads.push(PointLoad {
                    at,
                    x: p.position.x,
                    mass,
                });
            }
        });
        loads
    }

    pub(crate) fn stress_support(&mut self, physics: &mut PhysicsWorld) {
        if self.support_report().is_none() {
            return;
        }
        let wheels = self.wheel_loads(physics);
        let mut rubble = Vec::new();
        if self
            .cascade_report()
            .is_some_and(|c| matches!(c.mode, CascadeMode::Weight | CascadeMode::Both))
        {
            self.pile_loads(physics, &mut rubble);
        }
        let (mut ground, Some(trial)) = self.materials() else {
            return;
        };
        if let Some(c) = &mut trial.cascade {
            c.carried_tonnes = rubble
                .iter()
                .filter(|w| cascade::lower(w.at))
                .fold(0., |sum, w| sum + w.mass);
            c.peak_tonnes = c.peak_tonnes.max(c.carried_tonnes);
        }
        let s = trial.support.as_mut().unwrap();
        let Some(at) = s.inspect(&ground.terrain[0].terrain, &wheels, &rubble) else {
            return;
        };
        let cell = ground.terrain[0].terrain.cell(at).unwrap();
        let amount = QUANTUM.min(cell.durability);
        // No blast or launch impulse. The old support sheds its own mass.
        let Some(release) = ground.abrade(physics, &mut trial.dust, 0, at, amount, Vec2::ZERO)
        else {
            s.report.refused = true;
            return;
        };
        s.progress -= f32::from(amount);
        s.report.damage += u32::from(amount);
        if let Some(c) = &mut trial.cascade
            && cascade::lower(at)
        {
            c.lower_damage += u32::from(amount);
            if amount == cell.durability {
                c.lower_shed += 1;
                c.secondary_tonnes += release.tonnes;
            }
        }
        if amount == cell.durability {
            s.report.shed += 1;
            s.report.detached += release.detached;
            s.report.detached_tonnes += release.tonnes;
            s.front = None;
            s.progress = 0.;
        }
        // Keep the overlay and the reported load on the surviving geometry.
        // This second reading must not advance the fracture clock.
        s.measure(&ground.terrain[0].terrain, &wheels, &rubble);
    }
}

#[derive(Default)]
struct Load {
    rock: f32,
    tanks: f32,
    rubble: f32,
    first_moment: f32,
}

impl Support {
    fn inspect(
        &mut self,
        field: &Terrain,
        wheels: &[PointLoad],
        rubble: &[PointLoad],
    ) -> Option<CellCoord> {
        let peak = self.measure(field, wheels, rubble);
        let ratio = self.report.ratio;
        if ratio <= 1. || peak != self.front {
            self.progress = 0.;
        }
        self.front = peak.filter(|_| ratio > 1.);
        let at = self.front?;
        // Rate in durability points per second, capped near rupture.
        self.progress = (self.progress + wear(ratio)).min(8.);
        (self.progress >= f32::from(QUANTUM.min(field.cell(at)?.durability))).then_some(at)
    }

    fn measure(
        &mut self,
        field: &Terrain,
        wheels: &[PointLoad],
        rubble: &[PointLoad],
    ) -> Option<CellCoord> {
        self.bearings.clear();
        self.report = SupportReport {
            ratio: 0.,
            tank_tonnes: 0.,
            rock_tonnes: 0.,
            bearings: 0,
            moment_kn_m: 0.,
            refused: false,
            ..self.report
        };
        let mut peak = None;
        // Mark visits by row. At most one visit per solid cell above a
        // given cut, regardless of how many feet support the same crown.
        let width = field.width() as usize;
        let mut seen = vec![0u32; field.cells().len()];
        let mut group = 0;
        let solid = |at| {
            field
                .cell(at)
                .is_some_and(|cell| cell.material != MaterialId::VOID)
        };
        let mut stack = Vec::new();
        let mut base = Vec::new();
        let road = if self.cascade { PIT_FLOOR } else { ROAD };
        for y in (field.height() as i32 / 2 + road + 1)..field.height() as i32 {
            let row = group;
            // Below the road only the right-hand pit contains a structure.
            // Still follow any real connection across the lip of the pit.
            let start = if y <= field.height() as i32 / 2 + ROAD {
                field.width() as i32 / 2
            } else {
                0
            };
            for x in start..field.width() as i32 {
                let root = CellCoord::new(x, y);
                if !solid(root) || seen[y as usize * width + x as usize] > row {
                    continue;
                }
                group += 1;
                base.clear();
                stack.push(root);
                let mut load = Load::default();
                while let Some(at) = stack.pop() {
                    if at.y < y || !solid(at) {
                        continue;
                    }
                    let mark = &mut seen[at.y as usize * width + at.x as usize];
                    if *mark > row {
                        continue;
                    }
                    *mark = group;
                    let mass = CELL_SIZE * CELL_SIZE;
                    load.rock += mass;
                    load.first_moment += mass * field.cell_center(at).x;
                    for wheel in wheels.iter().filter(|w| w.at == at) {
                        load.tanks += wheel.mass;
                        load.first_moment += wheel.x * wheel.mass;
                    }
                    let below = CellCoord::new(at.x, at.y - 1);
                    if at.y == y && solid(below) {
                        base.push(at);
                    }
                    stack.extend([
                        below,
                        CellCoord::new(at.x, at.y + 1),
                        CellCoord::new(at.x - 1, at.y),
                        CellCoord::new(at.x + 1, at.y),
                    ]);
                }
                if !base.is_empty() {
                    // Unlike the wheels, a pile can have hundreds of feet.
                    // Count them once per connected mass, not once per cell.
                    for p in rubble {
                        if seen[p.at.y as usize * width + p.at.x as usize] == group {
                            load.rubble += p.mass;
                            load.first_moment += p.x * p.mass;
                        }
                    }
                    self.section(field, &base, &load, &mut peak);
                }
            }
        }
        peak
    }

    fn section(
        &mut self,
        field: &Terrain,
        base: &[CellCoord],
        load: &Load,
        peak: &mut Option<CellCoord>,
    ) {
        let count = base.len() as f32;
        let axis = base.iter().map(|&c| field.cell_center(c).x).sum::<f32>() / count;
        let mass = load.rock + load.tanks + load.rubble;
        let moment = (load.first_moment - mass * axis) * GRAVITY;
        let pressure = mass * GRAVITY / (count * CELL_SIZE);
        // Parallel axis theorem for disjoint strips. For a solid section
        // this gives the same extreme bending stress 6 M / width² as a ledge.
        let inertia = base
            .iter()
            .map(|&at| {
                let x = field.cell_center(at).x - axis;
                CELL_SIZE * (x * x + CELL_SIZE * CELL_SIZE / 12.)
            })
            .sum::<f32>();
        for &at in base {
            let center = field.cell_center(at);
            let cell = field.cell(at).unwrap();
            let durability = cell.durability;
            let mean = pressure + moment * (center.x - axis) / inertia;
            let edge = moment.abs() * CELL_SIZE * 0.5 / inertia;
            let pull = (edge - mean) / TENSION;
            let push = (edge + mean) / COMPRESSION;
            let ratio = push.max(pull) * f32::from(HARDNESS) / f32::from(durability)
                * seam::compliance(cell.material);
            self.bearings.push(Bearing {
                center,
                ratio,
                tension: pull > push,
                durability,
            });
            if ratio > self.report.ratio {
                *peak = Some(at);
                self.report.ratio = ratio;
                self.report.moment_kn_m = moment;
                self.report.rock_tonnes = load.rock;
                self.report.tank_tonnes = load.tanks;
                self.report.bearings = base.len();
            }
        }
    }
}

#[test]
fn driving_inboard_reduces_bending_on_the_same_damaged_seam() {
    use super::tests::{ready, step};
    let mut s = ready(Landscape::Seam(Formation::Clay));
    step(&mut s, true, 0.);
    for _ in 1..70 {
        step(&mut s, false, 0.);
    }
    let field = s.terrain[0].terrain.clone();
    let outer = s.wheel_loads(&s.physics);
    s.command(Command::Select);
    step(&mut s, false, 0.);
    for _ in 0..150 {
        step(&mut s, false, -1.);
    }
    for _ in 0..100 {
        step(&mut s, false, 0.);
    }
    let inner = s.wheel_loads(&s.physics);
    // Hold every cell, crack and bearing fixed. Only the contact points
    // and actual weight on the wheels come from the later reading.
    let read = |loads: &[PointLoad]| {
        let mut support = Support::default();
        support.measure(&field, loads, &[]);
        support.report
    };
    let before = read(&outer);
    let after = read(&inner);
    for r in [before, after] {
        assert!((r.tank_tonnes - 33.02).abs() < 0.02);
    }
    assert!(before.ratio > 2. * after.ratio);
    assert!(before.moment_kn_m.abs() > after.moment_kn_m.abs());
}
