//! A high cut on a rotating planet. The shelves are part of the same
//! terrain as the road. Only the material solver can release them.
use super::*;
use engine_rapier::terrain::Landing;
use std::collections::BTreeMap;

mod chain;
pub use chain::{ChainTrial, Crater, Ledges, Reaction};
mod escape;
pub use escape::{Clearance, Escape};
mod second;
pub use second::SecondStrike;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slope {
    Chain(Ledges),
    Overhang,
    /// A shorter ramp beneath the summit leaves space for loose fill.
    Bank(Bank),
    Bare,
    Steps,
    Catch,
}

impl Slope {
    // Half-metre grid. Above the 45 degree incline the fixed cutter can
    // reach the five layers connecting the rounded summit to the wall.
    pub(super) fn rock(self, x: i32, y: i32) -> bool {
        if self == Self::Overhang {
            return Escape::rock(x, y);
        }
        let (u, ramp_len) = match self {
            Self::Chain(_) => (x + 25, 3),
            Self::Bank(_) => (x - Bank::WALL, Bank::RAMP),
            _ => (x + 25, 25),
        };
        let v = y - 101;
        let wall = (-9..0).contains(&u) && v <= 7 + u / 2;
        let neck = (0..=5).contains(&u) && (0..5).contains(&v);
        let cap = (1..=11).contains(&u)
            && (0..10).contains(&v)
            && (2 * u - 12).pow(2) * 100 + (2 * v - 9).pow(2) * 121 <= 12100;
        let ramp = u >= 0 && y <= 68 + ramp_len - u;
        // One shelf sits directly above the next. Neither has prescribed
        // joints, durability changes or a scripted release time.
        let shelf = |left: i32, width: i32, rows: i32, support: i32| {
            let foot = 69 - left;
            (left..left + width).contains(&x) && (foot + 1..=foot + rows).contains(&y)
                || x == left + support && y <= foot
        };
        let outcrops = match self {
            Self::Chain(ledges) => ledges.rock(x, y),
            Self::Overhang | Self::Bare | Self::Bank(_) => false,
            Self::Steps => shelf(-18, 7, 4, 0) || shelf(-9, 5, 3, 0),
            Self::Catch => shelf(-18, 6, 5, 2),
        };
        wall || neck || cap || ramp || outcrops
    }
}

/// What the crew does, independent of the slope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideTrial {
    Cut(u8),
    Cannon(u8),
    /// Burn through an obstruction after the summit falls.
    Clear(u8),
    Drive(u64),
}

impl SlideTrial {
    pub const TICKS: u64 = 480;
    pub const LINE: f32 = 10.;
    pub const RUNS: [[Self; 3]; 3] = [
        [Self::Cut(76), Self::Cut(77), Self::Cut(78)],
        [Self::Cannon(41), Self::Cannon(42), Self::Cannon(43)],
        [Self::Drive(300), Self::Drive(235), Self::Drive(210)],
    ];

    pub const CLEAR_AT: u64 = 280;
    pub const LANDSLIDE: [[Self; 3]; 3] = [
        [Self::Cut(76), Self::Cut(77), Self::Cut(81)],
        [Self::Clear(19), Self::Clear(20), Self::Clear(40)],
        [Self::Drive(250), Self::Drive(220), Self::Drive(150)],
    ];

    pub fn start(self, seed: u64, slope: Slope) -> Siege {
        let mut g = Siege::new(seed, Site::Shock(Hill::Rockslide(slope)));
        if matches!(self, Self::Clear(_)) {
            g.toggle_cutter();
        }
        g
    }
    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        match self {
            Self::Cut(_) | Self::Clear(_) => SurfaceTankAction {
                fire: matches!(self, Self::Clear(n) if (Self::CLEAR_AT..Self::CLEAR_AT + u64::from(n)).contains(&tick)),
                brake: true,
                ..Default::default()
            },
            Self::Cannon(n) => FaultTrial::Cannon(n).driver(tick),
            Self::Drive(t) => FaultTrial::Drive(t).driver(tick),
        }
    }
    pub fn cutter(self, tick: u64) -> (u8, bool) {
        let n = if let Self::Cut(n) = self { n } else { 77 };
        (90, (31..31 + u64::from(n)).contains(&tick))
    }
    pub fn step(self, g: &mut Siege) {
        let tick = g.tick() + 1;
        let (a, on) = self.cutter(tick);
        g.aim_tunnel(a, on);
        g.step(Default::default(), self.driver(tick));
    }
}

/// First direct release at one depth of the cascade. The total includes
/// later releases at that depth, excluding chips and dust.
#[derive(Clone, Debug)]
pub struct Stage {
    pub tick: u64,
    pub point: Vec2,
    pub incoming: f32,
    pub tonnes: f32,
    pub total: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TankStrike {
    pub tick: u64,
    pub depth: usize,
    pub tonnes: f32,
    pub impulse: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Runout {
    // An unmarked body came free directly (gravity or tool). A body
    // dislodged by that rock's ground impact has depth one.
    depths: BTreeMap<u64, usize>,
    pub reaction: Option<Reaction>,
    pub stages: Vec<Stage>,
    pub first: Option<TankStrike>,
    pub strongest: Option<TankStrike>,
}

impl Runout {
    pub fn depth(&self, id: u64) -> usize {
        self.depths.get(&id).copied().unwrap_or(0)
    }

    // A split does not pull new mass off the mountain. All resulting
    // pieces retain the depth of the parent, even if the parent vanished.
    pub(crate) fn inherit(
        &mut self,
        parent: u64,
        kept: bool,
        children: impl Iterator<Item = u64> + Clone,
    ) {
        if let Some(chain) = &mut self.reaction {
            chain.inherit(parent, kept, children.clone());
        }
        let Some(&depth) = self.depths.get(&parent) else {
            return;
        };
        if !kept {
            self.depths.remove(&parent);
        }
        self.depths.extend(children.map(|id| (id, depth)));
    }

    pub(crate) fn entrain(
        &mut self,
        tick: u64,
        hit: Landing,
        tonnes: f32,
        children: impl Iterator<Item = u64>,
    ) {
        let source = self.depth(hit.body.entity.value());
        self.depths.extend(children.map(|id| (id, source + 1)));
        if let Some(s) = self.stages.get_mut(source) {
            s.total += tonnes;
        } else {
            self.stages.push(Stage {
                tick,
                point: hit.ground.position,
                incoming: hit.mass,
                tonnes,
                total: tonnes,
            });
        }
    }
}

impl Siege {
    pub fn runout(&self) -> Option<&Runout> {
        self.rockfall()?.runout.as_deref()
    }
}

// Record only actual impulses between a rigid piece and this tank.
// A suspension load or a particle hitting the armor is a separate reading.
pub(super) fn contacts(state: &mut SpacewarsState, tank: TankId) {
    let Some(r) = state
        .terrain
        .rockfall
        .as_mut()
        .and_then(|v| v.runout.as_mut())
    else {
        return;
    };
    let world = &state.physics.world;
    let Some(hit) = world
        .contact_events()
        .iter()
        .filter_map(|e| {
            let (a, b) = (e.collider_a.entity.value(), e.collider_b.entity.value());
            let id = if a == tank.entity() {
                b
            } else if b == tank.entity() {
                a
            } else {
                return None;
            };
            let f = state.terrain.fragments.get(&id)?;
            let impulse = e.impulse.dot(e.normal);
            if impulse <= 0. {
                return None;
            }
            Some(TankStrike {
                tick: state.tick - WARMUP,
                depth: r.depth(id),
                tonnes: world.body_mass(f.assembly.body())?,
                impulse,
            })
        })
        .max_by(|a, b| a.impulse.total_cmp(&b.impulse))
    else {
        return;
    };
    r.first.get_or_insert(hit);
    if r.strongest.is_none_or(|h| hit.impulse > h.impulse) {
        r.strongest = Some(hit);
    }
}
