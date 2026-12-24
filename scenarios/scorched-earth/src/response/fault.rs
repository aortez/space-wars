//! Crack growth from a real impact. Follow the strain field into surviving
//! material. Every step wears a cell and pays for its release from the hit.
use super::*;
use crate::material::Ground;
use engine_material::ROCK;
use engine_terrain::CellCoord;

use std::collections::BTreeMap;

mod outcrop;
pub use outcrop::Outcrop;

#[derive(Clone, Debug, Serialize)]
/// Position in world metres when the step occurred. The cell can move later.
pub struct FaultStep {
    pub tick: u64,
    pub x: f32,
    pub y: f32,
    pub landing: bool,
    pub branch: bool,
    pub material: MaterialId,
    pub removed: bool,
    pub spent: f32,
}
#[derive(Debug, Clone, Default, Serialize)]
/// Event times are absolute ticks (zero if absent). Energy is in kJ.
pub struct FaultReport {
    pub kind: Outcrop,
    pub initial: [u64; 3],
    pub hit: u64,
    pub release: u64,
    pub landing: u64,
    pub split: u64,
    pub released_tonnes: f32,
    pub split_tonnes: f32,
    pub input: f32,
    pub reserved: f32,
    pub spent: f32,
    /// Included in spent. The rest of spent is loss of cohesion.
    pub scatter_kj: f32,
    pub dissipated: f32,
    pub pending: f32,
    pub count: u32,
    pub active: usize,
    pub branch_kj: f32,
    pub steps: Vec<FaultStep>,
    pub refused: bool,
}
#[derive(Clone, Default)]
pub(crate) struct Fault {
    report: FaultReport,
    fronts: Vec<Front>,
}
impl Duel {
    pub fn fault_report(&self) -> Option<&FaultReport> {
        Some(&self.response.as_ref()?.fault.as_ref()?.report)
    }
    pub(crate) fn advance_faults(&mut self, world: &mut PhysicsWorld) {
        let t = self.tick + 1;
        let (mut g, Some(trial)) = self.materials() else {
            return;
        };
        let Some(f) = trial.fault.as_deref_mut() else {
            return;
        };
        let r = &mut f.report;
        f.fronts.retain_mut(|w| {
            let keep = w.grow(t, &mut g, world, &mut trial.dust, r);
            if !keep {
                r.dissipated += w.remaining;
            }
            keep
        });
        r.active = f.fronts.len();
        r.pending = f.fronts.iter().map(|w| w.remaining).sum();
    }
}

// Experimental fractions of the charged work. Most shell work goes
// into the local blast. A solid landing has a larger share for tearing.
// The rest goes through the existing crater and ejection calculation.
pub(super) const SHELL_SHARE: f32 = 0.011;
const LANDING_SHARE: f32 = 0.08;
const MAX_FRONTS: usize = 8;
const HISTORY: usize = 96;
// Advance at most one row per two ticks, within the pulse's 7 m reach.
const REACH: i32 = 14;
const COST: f32 = ROCK.toughness * CELL_SIZE * CELL_SIZE * pulse::DEPTH / HARDNESS as f32;
pub(super) struct Impact<'a> {
    fault: &'a mut Fault,
    tick: u64,
    landing: bool,
}
pub(super) struct Wave<'a> {
    impact: Impact<'a>,
    front: Front,
    notch: Option<(CellCoord, f32)>,
}
impl Fault {
    pub(super) fn impact(&mut self, tick: u64, landing: bool) -> Impact<'_> {
        Impact {
            fault: self,
            tick,
            landing,
        }
    }
}
impl<'a> Impact<'a> {
    pub(super) fn start(self, id: PhysicsId, at: CellCoord, normal: Vec2, work: f32) -> Wave<'a> {
        let forward = if normal.x.abs() > normal.y.abs() {
            (-normal.x.signum() as i32, 0)
        } else {
            (0, -normal.y.signum() as i32)
        };
        let part = if self.landing {
            LANDING_SHARE
        } else {
            SHELL_SHARE
        };
        Wave {
            notch: None,
            front: Front {
                branch: false,
                id,
                at,
                forward,
                remaining: work * part,
                peaks: BTreeMap::new(),
                landing: self.landing,
                depth: 0,
                next: self.tick + 1,
            },
            impact: self,
        }
    }
}
impl Wave<'_> {
    pub(super) fn reserved(&self) -> f32 {
        self.front.remaining
    }
    pub(super) fn record(&mut self, at: CellCoord, peak: f32) {
        if peak > 0.000001 {
            self.front.peaks.insert((at.x, at.y), peak);
        }
    }
    /// Sample before the blast edits the field. A damaged tip with rock
    /// on both flanks can reopen only if this pulse actually reached it.
    /// Approximate an elliptical notch with a half-cell tip radius.
    /// Its stress concentration changes how we share the finite reserve.
    pub(super) fn find_notch(&mut self, field: &Terrain) {
        let f = &self.front;
        let (dx, dy) = f.forward;
        let solid = |x, y| {
            field
                .cell(CellCoord::new(x, y))
                .is_some_and(|c| c.material != MaterialId::VOID)
        };
        for (&(x, y), peak) in &f.peaks {
            let at = CellCoord::new(x, y);
            let cell = field.cell(at).unwrap();
            if cell.durability == seam::hardness(cell.material) {
                continue;
            }
            let slots = (1..=REACH)
                .take_while(|i| {
                    let (a, b) = (x - i * dx, y - i * dy);
                    !solid(a, b) && solid(a + dy, b - dx) && solid(a - dy, b + dx)
                })
                .count();
            if slots < 2 {
                continue;
            }
            let k = 1. + 2. * (2. * slots as f32).sqrt();
            let yield_work = 0.5 * CELL_SIZE * CELL_SIZE * ROCK.strength.powi(2)
                / (ROCK.stiffness * ROCK.density);
            let ratio =
                peak * k * k / yield_work * (HARDNESS as f32 / f32::from(cell.durability)).powi(2);
            if self.notch.is_none_or(|(_, v)| ratio > v) {
                self.notch = Some((at, ratio));
            }
        }
    }
    pub(super) fn admit(mut self, report: &ResponseReport) {
        let reserved = self.reserved();
        let Impact {
            fault,
            tick,
            landing,
        } = self.impact;
        let r = &mut fault.report;
        if landing {
            if r.landing == 0 {
                r.landing = tick;
            }
        } else if r.hit == 0 {
            r.hit = tick;
        }
        r.input += report.work;
        r.reserved += reserved;
        r.separate(tick, landing, report.detached_tonnes);
        if let Some((at, ratio)) = self.notch {
            let share = self.front.remaining * ratio / (1. + ratio);
            if share >= COST && fault.fronts.len() + 1 < MAX_FRONTS {
                let mut branch = self.front.clone();
                branch.at = at;
                branch.remaining = share;
                branch.branch = true;
                self.front.remaining -= share;
                r.branch_kj += share;
                fault.fronts.push(branch);
            }
        }
        if self.front.remaining >= COST && fault.fronts.len() < MAX_FRONTS {
            fault.fronts.push(self.front)
        } else {
            r.dissipated += self.front.remaining
        }
    }
}
impl FaultReport {
    fn separate(&mut self, tick: u64, landing: bool, mass: f32) {
        if mass <= 0. {
            return;
        }
        if landing {
            if self.split == 0 {
                self.split = tick;
            }
            self.split_tonnes += mass;
        } else {
            if self.release == 0 {
                self.release = tick;
            }
            self.released_tonnes += mass;
        }
    }
}

#[derive(Clone)]
struct Front {
    branch: bool,
    id: PhysicsId,
    at: CellCoord,
    forward: (i32, i32),
    remaining: f32,
    peaks: BTreeMap<(i32, i32), f32>,
    landing: bool,
    depth: i32,
    next: u64,
}
impl Front {
    fn choose(&mut self, field: &Terrain) -> Option<CellCoord> {
        let (dx, dy) = self.forward;
        // Start at the back of the crater, only through cells that belonged
        // to this impact. An air gap never carried the pulse.
        if (self.branch || self.depth > 0) && field.cell(self.at)?.material == MaterialId::VOID {
            return None;
        }
        while self.depth < REACH && field.cell(self.at)?.material == MaterialId::VOID {
            self.peaks.get(&(self.at.x, self.at.y))?;
            self.at.x += dx;
            self.at.y += dy;
            self.depth += 1;
        }
        if self.depth >= REACH {
            return None;
        }
        // Compare the next cell with its two diagonals. Peak energy
        // grows as strain squared. Penalize the longer diagonal path.
        let mut best = None;
        let mut highest = 0.;
        for shift in [0, -1, 1] {
            if self.branch && self.depth == 0 && shift != 0 {
                continue;
            }
            let p = CellCoord::new(self.at.x - dy * shift, self.at.y + dx * shift);
            let Some(c) = field.cell(p).filter(|c| c.material != MaterialId::VOID) else {
                continue;
            };
            let Some(&load) = self.peaks.get(&(p.x, p.y)) else {
                continue;
            };
            let score = load.sqrt() * seam::compliance(c.material)
                / (f32::from(c.durability)
                    * if shift == 0 {
                        1.
                    } else {
                        std::f32::consts::SQRT_2
                    });
            if score > highest {
                highest = score;
                best = Some(p);
            }
        }
        best
    }
    fn grow(
        &mut self,
        tick: u64,
        g: &mut Ground<'_>,
        world: &mut PhysicsWorld,
        dust: &mut dust::Dust,
        r: &mut FaultReport,
    ) -> bool {
        if tick < self.next {
            return true;
        }
        let Some(index) = g.terrain.iter().position(|f| f.id == self.id) else {
            return false;
        };
        let source = &g.terrain[index];
        let Some(p) = self.choose(&source.terrain) else {
            return false;
        };
        let cell = source.terrain.cell(p).unwrap();
        let amount = cell.durability.min((self.remaining / COST) as u8);
        if amount == 0 {
            return false;
        }
        let m = world.motion(source.assembly.body()).unwrap();
        let local = source.terrain.cell_center(p);
        let point = m.position + local.rotate_radians(m.angle);
        let first = dust.packets.len();
        let Some(out) = g.abrade(world, dust, index, p, amount, Vec2::ZERO) else {
            r.refused = true;
            return false;
        };
        let wear = f32::from(amount) * COST;
        // A peak only limits how much can escape locally. The moving
        // front supplies every joule once, including the grain scatter.
        let available = (self.remaining - wear).max(0.);
        let scatter = available.min(self.peaks[&(p.x, p.y)].min(wear) * (1. - ROCK.damping));
        let kinetic = dust.separate_cell(world, first, local, m.angle, scatter);
        let spent = wear + kinetic;
        r.scatter_kj += kinetic;
        self.remaining = (self.remaining - spent).max(0.);
        r.spent += spent;
        let removed = amount == cell.durability;
        r.count += 1;
        if r.steps.len() == HISTORY {
            r.steps.remove(0);
        }
        r.steps.push(FaultStep {
            tick,
            x: point.x,
            y: point.y,
            landing: self.landing,
            branch: self.branch,
            material: cell.material,
            removed,
            spent,
        });
        r.separate(tick, self.landing, out.tonnes);
        self.depth += 1;
        self.at = CellCoord::new(p.x + self.forward.0, p.y + self.forward.1);
        self.next = tick + 2;
        removed && out.detached == 0 && self.remaining >= COST
    }
}
