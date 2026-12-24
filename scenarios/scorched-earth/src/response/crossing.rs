//! An unjointed tower becomes a road only if it falls across two banks.
//! Slow bending uses the real resting contacts, shape and wheel loads.
//! Neither the direction of the fall nor a particular break is prescribed.
use super::*;
use seam::{BEDROCK, SANDSTONE};

use beam::{Force, Sample, measure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum Crossing {
    #[default]
    Upper,
    Lower,
    Bedrock,
    Clay,
}

impl Crossing {
    pub fn label(self) -> &'static str {
        match self {
            Self::Upper => "High notch",
            Self::Lower => "Low notch",
            Self::Bedrock => "Hard band",
            Self::Clay => "Clay band",
        }
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Upper => Self::Lower,
            Self::Lower => Self::Bedrock,
            Self::Bedrock => Self::Clay,
            Self::Clay => Self::Upper,
        }
    }

    pub(super) fn spawn(seat: usize) -> Vec2 {
        if seat == 0 {
            Vec2::new(-19.5, -7.4)
        } else {
            Vec2::new(18., -5.4)
        }
    }

    pub(super) fn terrain(self) -> Terrain {
        // A single sandstone spire stands above the cut. Its centre
        // of mass overhangs the foot. The upper and lower notches have
        // identical volume. Only the material in the narrow waist changes
        // between the three low-notch trials.
        let notch = if self == Self::Upper { 6 } else { 2 };
        let waist = match self {
            Self::Bedrock => BEDROCK,
            Self::Clay => seam::CLAY,
            _ => SANDSTONE,
        };
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            seam::MATERIALS
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - FIELD_WIDTH as i32 / 2;
                let y = at.y - FIELD_HEIGHT as i32 / 2;
                let ramp = (-22..=-13).contains(&x) && y <= (-14).min(x + 3);
                if y <= PIT_FLOOR
                    || (x <= -10 || x >= 13) && y <= -18
                    || x >= 24 && y <= -14
                    || ramp
                    || x == -16 && y < -12
                {
                    BEDROCK
                } else if x == -16 && y == -12 {
                    SANDSTONE
                } else if (-16..=-13).contains(&x) && (-11..=23).contains(&y) {
                    if (y - notch).abs() > 2 {
                        SANDSTONE
                    } else if x <= -15 {
                        waist
                    } else {
                        MaterialId::VOID
                    }
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("bounded ravine")
    }
}

impl ScorchedState {
    pub(super) fn enable_crossing(&mut self, mode: Crossing) {
        self.tanks[0].elevation = cannon::MIN_ELEVATION;
        let initial = seam::MATERIALS.map(|id| {
            self.terrain[0]
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material == id)
                .count() as u64
        });
        self.response.as_mut().unwrap().crossing = Some(Box::new(SpanLoad {
            report: CrossingReport {
                mode,
                initial,
                ..Default::default()
            },
            ..Default::default()
        }));
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
/// Times are absolute simulation ticks, zero if absent. Live readings
/// describe the most stressed supported fragment. Mass is in tonnes,
/// bending moment in kN m and positions in world metres.
pub struct CrossingReport {
    pub mode: Crossing,
    pub initial: [u64; 3],
    pub borne: f32,
    pub peak_load: f32,
    pub ratio: f32,
    pub peak: f32,
    pub moment: f32,
    pub axis: [f32; 2],
    pub left: [f32; 2],
    pub right: [f32; 2],
    pub damage: u32,
    pub shed: u32,
    pub landed: u64,
    pub loaded: u64,
    pub cracked: u64,
    pub split: u64,
    pub split_tonnes: f32,
    pub refused: bool,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct SpanLoad {
    report: CrossingReport,
    #[serde(flatten)]
    crack: beam::Crack,
}

impl Duel {
    pub fn crossing_report(&self) -> Option<&CrossingReport> {
        Some(&self.response.as_ref()?.crossing.as_ref()?.report)
    }

    pub(crate) fn load_crossings(&mut self, world: &mut PhysicsWorld) {
        if self.crossing_report().is_none() {
            return;
        }
        let tick = self.tick + 1;
        let mut loads = Vec::with_capacity(4);
        self.supported_wheels(world, |c, mass| {
            loads.push((
                c.collider.entity,
                Force {
                    x: c.position.x,
                    mass,
                },
            ))
        });
        let anchored = beam::Reference::Level.resting_rubble(
            world,
            self.terrain[0].id,
            &self.loose,
            &self.response.as_ref().unwrap().dust,
        );
        let (mut g, Some(trial)) = self.materials() else {
            return;
        };
        let s = trial.crossing.as_mut().unwrap();
        let r = &mut s.report;
        let mut best = Sample::default();
        let mut i = 0;
        for (j, p) in g.terrain.iter().enumerate().skip(1) {
            if let Some(v) = measure(p, &anchored, world, &loads)
                && v.ratio > best.ratio
            {
                i = j;
                best = v;
            }
        }
        r.ratio = best.ratio;
        r.peak = r.peak.max(r.ratio);
        r.moment = best.moment;
        r.borne = best.borne;
        r.peak_load = r.peak_load.max(r.borne);
        r.left = [best.left.x, best.left.y];
        r.right = [best.right.x, best.right.y];
        r.axis = [best.center.x, best.center.y];
        if r.landed == 0 && r.ratio > 0. {
            r.landed = tick;
        }
        if r.loaded == 0 && r.borne > 0. {
            r.loaded = tick;
        }
        let damage = match s.crack.grow(&best, i, &mut g, world, &mut trial.dust) {
            Ok(Some(damage)) => damage,
            Ok(None) => return,
            Err(()) => {
                r.refused = true;
                return;
            }
        };
        if r.cracked == 0 {
            r.cracked = tick;
        }
        r.damage += u32::from(damage.amount);
        r.shed += u32::from(damage.shed);
        let out = damage.release;
        if out.detached > 0 {
            if r.split == 0 {
                r.split = tick;
            }
            r.split_tonnes += out.tonnes;
        }
    }
}
