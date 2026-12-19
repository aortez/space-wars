//! Two rock shelves. A fresh collision can spend the stationary surface's
//! own share of the contact work. The moving piece keeps its usual response.
use super::*;

pub(super) fn rock(x: i32, y: i32) -> bool {
    match y {
        -17..=-14 => (4..=31).contains(&x),
        -20..=-18 => (22..=30).contains(&x),
        -30..=-21 => (25..=26).contains(&x),
        -33..=-31 => (22..=30).contains(&x),
        _ => false,
    }
}

/// Which *additional* effects can damage the fixed rock. The usual
/// fragment landing and the shelf's own bending remain on in every mode.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CascadeMode {
    #[default]
    Both,
    Impact,
    Weight,
    Off,
}

impl CascadeMode {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Both => Self::Impact,
            Self::Impact => Self::Weight,
            Self::Weight => Self::Off,
            Self::Off => Self::Both,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct CascadeReport {
    pub mode: CascadeMode,
    pub hits: u32,
    pub carried_tonnes: f32,
    pub peak_tonnes: f32,
    /// Detached from the lower structure by a direct strike or bending.
    pub secondary_tonnes: f32,
    pub lower_shed: u32,
    pub lower_damage: u32,
    pub lower_hits: u32,
    /// First strike on the lower structure, in simulation ticks.
    pub first_tick: u64,
    pub first_speed: f32,
    pub first_received_kj: f32,
    pub last_tick: u64,
    pub x: f32,
    pub y: f32,
    pub speed: f32,
    /// Cumulative contact shares on the striker and fixed field.
    /// A disabled receiver still measures its share, but spends none.
    pub incoming_kj: f32,
    pub received_kj: f32,
    pub fracture_kj: f32,
    pub ejection_kj: f32,
    pub cracked: usize,
    pub released: usize,
    pub detached_tonnes: f32,
    pub refused: u32,
}

impl Duel {
    pub fn cascade_report(&self) -> Option<CascadeReport> {
        self.response.as_ref()?.cascade
    }

    pub(crate) fn receive_impact(
        &mut self,
        physics: &mut PhysicsWorld,
        hit: armor::contacts::GroundImpact,
        incoming: f32,
    ) {
        let tick = self.tick + 1;
        let (mut ground, Some(trial)) = self.materials() else {
            return;
        };
        let Some(c) = &mut trial.cascade else { return };
        if ground.terrain[0].terrain.revision() != hit.revision {
            return;
        }
        let base = &ground.terrain[0];
        let on_lower = base
            .geometry
            .contact_cell(&base.terrain, hit.contact.position, hit.contact.normal)
            .is_some_and(lower);
        if on_lower {
            if c.lower_hits == 0 {
                c.first_tick = tick;
                c.first_speed = hit.speed;
                c.first_received_kj = hit.work;
            }
            c.lower_hits += 1;
        }
        c.hits += 1;
        c.x = hit.contact.position.x;
        c.y = hit.contact.position.y;
        c.last_tick = tick;
        c.speed = hit.speed;
        c.incoming_kj += incoming;
        c.received_kj += hit.work;
        if !matches!(c.mode, CascadeMode::Both | CascadeMode::Impact) {
            return;
        }
        let mut report = ResponseReport {
            work: hit.work,
            ..Default::default()
        };
        if let Err(reason) =
            ground.apply_pulse(physics, &mut trial.dust, 0, hit.contact, &mut report, None)
        {
            c.refused += 1;
            self.record_release(Err(reason));
            return;
        }
        c.fracture_kj += report.fracture;
        c.ejection_kj += report.kinetic;
        c.cracked += report.cracked;
        c.released += report.released;
        c.detached_tonnes += report.detached_tonnes;
        if on_lower {
            c.secondary_tonnes += report.detached_tonnes;
        }
    }
}

pub(super) fn lower(at: engine_terrain::CellCoord) -> bool {
    at.x >= FIELD_WIDTH as i32 / 2
        && (PIT_FLOOR + 1..ROAD).contains(&(at.y - FIELD_HEIGHT as i32 / 2))
}

mod pile;
