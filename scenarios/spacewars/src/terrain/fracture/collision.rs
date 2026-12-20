//! One release plan per moving field. When two contacts squeeze a
//! common block, both sources share its wave and all three cuts commit together.
use super::*;
use engine_rapier::{
    terrain::{LooseTerrain, RockBatch, RockCollision, RockFace, RockPinch},
    world::BodyId,
};

#[derive(Clone, Debug)]
pub struct Pinch {
    pub other: RockCollision,
    /// Loss of relative motion across all three bodies, in kJ.
    pub lost: f32,
    /// Entry on the common block, then the third block, in planet space.
    pub entries: [Vec2; 2],
    pub outer_angle: f32,
    pub outer_wave: pulse::Wave,
    pub outer: Impact,
}

#[derive(Clone, Debug)]
pub struct Collision {
    /// When present, side zero holds the joint result and history.
    pub pinch: Option<Box<Pinch>>,
    pub waves: [pulse::Wave; 2],
    pub tick: u64,
    pub contact: RockCollision,
    pub sides: [Impact; 2],
    /// Centre of each entry cell in the planet frame before the cuts.
    pub entries: [Vec2; 2],
    pub angles: [f32; 2],
}
#[derive(Clone, Debug)]
pub struct Collisions {
    pending: RockBatch,
    bed: MaterialId,
    hill: siege::Hill,
    /// Most recent material tick with block contacts, strongest first.
    pub latest: Vec<Collision>,
    /// Ticks with more than one pair resolved.
    pub simultaneous: u32,
    pub pinches: u32,
    /// Ticks with an independent contact beyond the wave budget.
    pub limited: u32,
    pub most_pairs: usize,
    pub count: u32,
    pub peak: f32,
    pub work: f32,
    pub stale: u32,
    pub refused: u32,
    pub opened: usize,
    pub cracked: usize,
}

impl Collisions {
    // Reserve one wave for a landing, if present. Each pair needs two.
    pub const WAVE_BUDGET: usize = 6;

    pub(crate) fn new(bed: MaterialId, hill: siege::Hill) -> Self {
        Self {
            pending: RockBatch::default(),
            bed,
            hill,
            pinches: 0,
            latest: vec![],
            simultaneous: 0,
            limited: 0,
            most_pairs: 0,
            count: 0,
            peak: 0.,
            work: 0.,
            stale: 0,
            refused: 0,
            opened: 0,
            cracked: 0,
        }
    }
    pub fn pending(&self) -> bool {
        !self.pending.pairs.is_empty()
    }
    pub(crate) fn sample(
        &mut self,
        pool: &mut LooseTerrain,
        world: &PhysicsWorld,
        used: Option<BodyId>,
    ) {
        let limit = if matches!(self.hill, siege::Hill::Collision(_)) {
            1
        } else {
            (Self::WAVE_BUDGET - usize::from(used.is_some())) / 2
        };
        self.pending = if matches!(
            self.hill,
            siege::Hill::Pinch(_)
                | siege::Hill::Creep(_)
                | siege::Hill::Flexure(_)
                | siege::Hill::Keystone(_)
        ) {
            pool.sample_rock_pinches(world, used, 2., limit)
        } else {
            pool.sample_rock_collisions(world, used, 2., limit)
        };
    }
    pub(super) fn commit(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        if !self.pending() {
            return;
        }
        let batch = std::mem::take(&mut self.pending);
        self.limited += u32::from(batch.limited);
        self.latest.clear();
        for (index, contact) in batch.pairs.into_iter().enumerate() {
            let pinch = batch.pinch.filter(|p| p.index == index);
            if let Some((impact, cuts)) = self.plan(state, dust, contact, pinch) {
                self.resolve(state, dust, impact, cuts);
            } else {
                self.stale += 1;
            }
        }
        let pairs = self.latest_pairs();
        self.simultaneous += u32::from(pairs > 1);
        self.most_pairs = self.most_pairs.max(pairs);
    }

    pub fn latest_pairs(&self) -> usize {
        self.latest
            .iter()
            .map(|h| 1 + usize::from(h.pinch.is_some()))
            .sum()
    }

    fn plan(
        &self,
        state: &SpacewarsState,
        dust: &Dust,
        contact: RockCollision,
        pinch: Option<RockPinch>,
    ) -> Option<(Collision, [Option<Cut>; 3])> {
        let [a, b] = contact.faces;
        let first = Target::find(state, a)?;
        let second = Target::find(state, b)?;
        // Equal impedance at each interface. Split fine capacity by field.
        let work = 0.5 * contact.work;
        let room = dust.room().map(|n| n / if pinch.is_some() { 3 } else { 2 });
        let mut impact = Collision {
            waves: std::array::from_fn(|_| pulse::Wave::new(self.bed)),
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            contact,
            pinch: None,
            sides: std::array::from_fn(|_| Impact {
                work,
                ..Default::default()
            }),
            entries: [first.entry, second.entry],
            angles: [first.angle, second.angle],
        };
        let [wa, wb] = &mut impact.waves;
        let mut third_cut = None;
        let first_cut = if let Some(p) = pinch {
            let [inner, outer] = p.other.faces;
            debug_assert_eq!(inner.body, a.body);
            let opposite = Target::find(state, inner)?;
            let third = Target::find(state, outer)?;
            let extra = 0.5 * p.other.work;
            let mut pin = Pinch {
                other: p.other,
                lost: p.lost,
                entries: [opposite.entry, third.entry],
                outer_angle: third.angle,
                outer_wave: pulse::Wave::new(self.bed),
                outer: Impact {
                    work: extra,
                    ..Default::default()
                },
            };
            let sources = [first.source(work), opposite.source(extra)];
            let response = wa.solve_opposed(first.field, sources, room)?;
            impact.sides[0].work += extra;
            third_cut = third.plan(&mut pin.outer_wave, extra, room);
            impact.pinch = Some(Box::new(pin));
            Cut::prepare(a.body.entity, first.field, response)
        } else {
            first.plan(wa, work, room)
        };
        let cuts = [first_cut, second.plan(wb, work, room), third_cut];
        Some((impact, cuts))
    }

    fn resolve(
        &mut self,
        state: &mut SpacewarsState,
        dust: &mut Dust,
        mut impact: Collision,
        cuts: [Option<Cut>; 3],
    ) {
        let mut pieces = 0;
        let mut clods = 0;
        let mut packets = 0;
        for cut in cuts.iter().flatten() {
            pieces += cut.plan.fragment_count();
            clods += cut.plan.grain_count();
            packets += cut.ejecta.fine_count() * PER_CELL;
        }
        let reports = impact
            .sides
            .iter_mut()
            .chain(impact.pinch.iter_mut().map(|p| &mut p.outer));
        if admit(state, pieces, clods, packets) {
            for (cut, r) in cuts.into_iter().zip(reports) {
                if let Some(cut) = cut {
                    cut.apply(state, dust, r);
                    debug_assert!(!r.refused);
                    self.opened += r.coarse + r.pulverized;
                    self.cracked += r.cracked;
                }
            }
        } else {
            self.refused += 1;
            for r in reports {
                r.refused = true;
            }
        }
        self.pinches += u32::from(impact.pinch.is_some());
        for hit in std::iter::once(&impact.contact).chain(impact.pinch.iter().map(|p| &p.other)) {
            self.count += 1;
            self.work += hit.work;
            self.peak = self.peak.max(hit.work);
        }
        self.latest.push(impact);
    }
}

struct Target<'a> {
    face: RockFace,
    field: &'a Terrain,
    cell: CellCoord,
    entry: Vec2,
    angle: f32,
}
impl<'a> Target<'a> {
    fn find(state: &'a SpacewarsState, face: RockFace) -> Option<Self> {
        let (field, geometry) = source(&state.terrain, face.body.entity)?;
        if field.revision() != face.revision {
            return None;
        }
        let c = face.local;
        let cell = geometry
            .contact_cell(field, c.position, c.normal)
            .or_else(|| corner_contact(field, geometry, c.position))?;
        let pose = state.physics.world.motion(face.body)?;
        let p = state.planets[0];
        let angle = pose.angle - p.wrapper_angle;
        let entry = GrainRotation::Wide.rotate(pose.position - p.position, -p.wrapper_angle)
            + GrainRotation::Wide.rotate(field.cell_center(cell), angle);
        Some(Self {
            face,
            field,
            cell,
            entry,
            angle,
        })
    }

    fn source(&self, work: f32) -> pulse::Source {
        pulse::Source {
            entry: self.cell,
            normal: self.face.local.normal,
            work,
        }
    }

    fn plan(self, wave: &mut pulse::Wave, work: f32, room: Option<usize>) -> Option<Cut> {
        let result = wave.solve(
            self.field,
            self.cell,
            self.face.local.normal,
            work,
            room,
            &mut [],
        );
        Cut::prepare(self.face.body.entity, self.field, result)
    }
}
