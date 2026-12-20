//! The cut is made by an ordinary round. A hanging weight and its
//! supports are part of the same terrain as the spinning crust.
use super::*;
use engine_rapier::terrain::PreparedRelease;
use seam::{BEDROCK, SANDSTONE};

const GRID: u32 = 97;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gallery {
    #[default]
    Standard,
    Raised,
}

impl Gallery {
    // Half-metre cells relative to the moon's centre. The decks and
    // bearing pads start in contact but are separate rigid bodies.
    pub(super) fn parts(self) -> (Terrain, Vec<Vec<CellCoord>>) {
        let bottom = match self {
            Self::Standard => 26,
            Self::Raised => 31,
        };
        let top = bottom + 6;
        let arm = top + 3;
        let mut courses = vec![vec![]; 4];
        let f = Terrain::generate(
            GRID,
            GRID,
            CELL_SIZE,
            seam::MATERIALS
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - GRID as i32 / 2;
                let y = at.y - GRID as i32 / 2;
                if (-20..=-18).contains(&x) && (10..=arm).contains(&y) {
                    return BEDROCK;
                }
                if (-19..=0).contains(&x) && y == arm
                    || x == 0 && (top..=arm).contains(&y)
                    || x.abs() <= 5 && (bottom..=top).contains(&y)
                {
                    return SANDSTONE;
                }
                let piece = match (x.abs(), y) {
                    (0..=14, 19) => 0,
                    (8..=10, 20..=21) => {
                        if x < 0 {
                            1
                        } else {
                            2
                        }
                    }
                    (0..=12, 22) => 3,
                    (11..=14, 6..=18) => return BEDROCK,
                    (0..=14, 6..) => return MaterialId::VOID,
                    _ => {
                        return if (x * x + y * y) as f32 * CELL_SIZE * CELL_SIZE <= RADIUS * RADIUS
                        {
                            BEDROCK
                        } else {
                            MaterialId::VOID
                        };
                    }
                };
                courses[piece].push(at);
                SANDSTONE
            },
        )
        .unwrap();
        (f, courses)
    }
}

#[derive(Default, Debug)]
pub struct GalleryReport {
    pub layout: Gallery,
    pub initial: [u64; 3],
    /// World contact positions. Multiply the surface-weight equivalents
    /// in tonnes by surface gravity to obtain kN.
    pub paths: Vec<LoadPath>,
    pub depth: usize,
    /// Largest incoming quasi-static load on one piece, excluding self-weight.
    pub force_kn: f32,
    pub peak_kn: f32,
    pub ratio: f32,
    pub peak: f32,
    pub axis: [f32; 2],
    pub damage: u32,
    pub shed: u32,
    pub breaks: u32,
    pub impact_breaks: usize,
    /// First chipping collision, wear and bending split. Absolute ticks, zero if absent.
    pub chipped: u64,
    pub cracked: u64,
    pub split: u64,
    pub refused: bool,
}
/// Motion of a detached block in the translating, non-rotating moon frame.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub id: PhysicsId,
    pub position: Vec2,
    pub velocity: Vec2,
    pub tonnes: f32,
}
impl Block {
    /// The exterior ballistic escape criterion, clear of the quarry.
    pub fn escaping(self) -> bool {
        let r = self.position.length();
        r > 2. * RADIUS
            && self.position.dot(self.velocity) > 0.
            && self.velocity.length_squared() * r > 2. * GRAVITY * RADIUS * RADIUS
    }
}

#[derive(Default)]
pub(super) struct Masonry {
    pub(super) contacts: armor::contacts::Contacts,
    report: GalleryReport,
    crack: beam::Crack,
}
impl PlanetTrial {
    pub(super) fn build_gallery(&mut self, site: Gallery, groups: Vec<Vec<CellCoord>>) {
        assert!(host::capture_contacts(&mut self.world));
        self.dust.rotation = engine_rapier::terrain::GrainRotation::Wide;
        self.loose.set_grain_rotation(self.dust.rotation);
        let initial = seam::MATERIALS.map(|id| {
            self.terrain[0]
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material == id)
                .count() as u64
        });
        let plan = PreparedRelease::partition(&self.terrain[0].terrain, groups).unwrap();
        let (mut g, world, _) = self.materials();
        assert!(g.commit(world, vec![(0, plan)]).is_ok());
        for p in self.terrain.iter().skip(1) {
            let body = p.assembly.body();
            let center = self.world.center_of_mass(body).unwrap();
            self.world.set_velocity(
                body,
                DRIFT + Vec2::new(-center.y, center.x) * self.spin,
                self.spin,
                true,
            );
        }
        self.gallery = Some(Masonry {
            report: GalleryReport {
                layout: site,
                initial,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    /// Largest free piece above ten tonnes. Neither deck alone qualifies.
    pub fn block(&self) -> Option<Block> {
        let center = self.pose().position;
        self.terrain
            .iter()
            .skip(1)
            .filter_map(|f| {
                let body = f.assembly.body();
                let tonnes = self.world.body_mass(body)?;
                if tonnes <= 10. {
                    return None;
                }
                Some(Block {
                    id: f.id,
                    position: self.world.center_of_mass(body)? - center,
                    velocity: self.world.motion(body)?.linear_velocity - DRIFT,
                    tonnes,
                })
            })
            .max_by(|a, b| a.tonnes.total_cmp(&b.tonnes))
    }

    pub fn gallery_report(&self) -> Option<&GalleryReport> {
        Some(&self.gallery.as_ref()?.report)
    }
    pub(super) fn land(&mut self, impacts: Vec<(PhysicsId, armor::contacts::GroundImpact)>) {
        for (id, impact) in impacts {
            let Some(i) = self
                .terrain
                .iter()
                .position(|f| f.id == id && f.terrain.revision() == impact.revision)
            else {
                continue;
            };
            let mut report = ResponseReport {
                work: impact.work,
                ..Default::default()
            };
            let (mut g, world, dust) = self.materials();
            if g.apply_pulse(world, dust, i, impact.contact, &mut report, None)
                .is_err()
            {
                self.gallery.as_mut().unwrap().report.refused = true;
                continue;
            }
            dust.totals.landing_cells += report.released as u64;
            dust.totals.landing_fines += report.pulverized as u64;
            let r = &mut self.gallery.as_mut().unwrap().report;
            if r.chipped == 0 && report.released > 0 {
                r.chipped = self.tick;
            }
            r.impact_breaks += report.detached;
        }
    }
    pub(super) fn load_gallery(&mut self) {
        let basis = beam::Reference::Planet {
            center: self.pose().position,
            drift: DRIFT,
            spin: self.spin,
            radius: RADIUS,
        };
        let loads = demolition::balance(
            &self.world,
            &self.terrain,
            &self.loose,
            &self.dust,
            basis,
            Vec::new(),
        );
        let tick = self.tick;
        let (index, sample) = loads.best;
        let mut state = self.gallery.take().unwrap();
        let r = &mut state.report;
        r.paths = loads.paths;
        r.depth = loads.depth;
        r.force_kn = loads.borne * GRAVITY;
        r.peak_kn = r.peak_kn.max(r.force_kn);
        r.ratio = sample.ratio;
        r.peak = r.peak.max(r.ratio);
        r.axis = [sample.center.x, sample.center.y];
        let (mut ground, world, dust) = self.materials();
        match state.crack.grow(&sample, index, &mut ground, world, dust) {
            Err(()) => r.refused = true,
            Ok(None) => (),
            Ok(Some(damage)) => {
                if r.cracked == 0 {
                    r.cracked = tick;
                }
                r.damage += u32::from(damage.amount);
                r.shed += u32::from(damage.shed);
                if damage.release.detached > 0 {
                    if r.split == 0 {
                        r.split = tick;
                    }
                    r.breaks += damage.release.detached;
                }
            }
        }
        self.gallery = Some(state);
    }
}
