//! A released slab carried by flexible, breakable sections. The sections
//! are made of the actual terrain. Breaking a link removes only a joint.
use super::*;
use crate::material::Ground;
use engine_material::{Beam, ROCK};
use engine_rapier::{
    terrain::PreparedRelease,
    world::{Flexure, JointId, JointRole},
};
use engine_terrain::CellCoord;

const COLUMNS: i32 = 6;
const PANELS: usize = 8;
const ROWS: i32 = 4;
const PITCH: f32 = COLUMNS as f32 * CELL_SIZE;
const HEIGHT: f32 = ROWS as f32 * CELL_SIZE;
const WIDTH: i32 = COLUMNS * PANELS as i32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Stone {
    Sandstone,
    Clay,
    Bedrock,
}

impl Stone {
    fn id(self) -> MaterialId {
        match self {
            Self::Sandstone => seam::SANDSTONE,
            Self::Clay => seam::CLAY,
            Self::Bedrock => seam::BEDROCK,
        }
    }
    fn material(self) -> engine_material::Material {
        let stiffness = match self {
            Self::Sandstone => 1.1e6,
            Self::Clay => 2.0e5,
            Self::Bedrock => 5.0e6,
        };
        engine_material::Material { stiffness, ..ROCK }
    }
    /// Experimental work per unit face (kJ/m²) and crack speed (m/s).
    fn fracture(self) -> (f32, f32) {
        match self {
            Self::Sandstone => (16., 1.6),
            Self::Clay => (7., 1.1),
            Self::Bedrock => (105., 3.0),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SupportLayout {
    Long,
    Short,
    Anvil,
    Drop,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Span {
    pub stone: Stone,
    pub layout: SupportLayout,
}
impl Span {
    pub const BRIDGE: Self = Self {
        stone: Stone::Sandstone,
        layout: SupportLayout::Long,
    };
    pub fn label(self) -> &'static str {
        match self.stone {
            Stone::Sandstone => "Sandstone",
            Stone::Clay => "Clay",
            Stone::Bedrock => "Bedrock",
        }
    }
    pub(super) fn next(self) -> Self {
        let mut s = self;
        s.stone = match self.stone {
            Stone::Sandstone => Stone::Clay,
            Stone::Clay => Stone::Bedrock,
            Stone::Bedrock => {
                s.layout = match self.layout {
                    SupportLayout::Long => SupportLayout::Short,
                    SupportLayout::Short => SupportLayout::Anvil,
                    SupportLayout::Anvil => SupportLayout::Drop,
                    SupportLayout::Drop => SupportLayout::Long,
                };
                Stone::Sandstone
            }
        };
        s
    }
    pub(super) fn seat(self, state: &mut ScorchedState) {
        // Each bearing is a real row of stone between deck and pier.
        // Free it first so the two faces can touch without fusing.
        let distance = match self.layout {
            SupportLayout::Long => 39,
            SupportLayout::Short => 23,
            _ => return,
        };
        let groups = [-1, 1].map(|sign| {
            (0..5)
                .map(|i| {
                    let x = (13 + sign * (distance + 2 * i)) / 2;
                    CellCoord::new(FIELD_WIDTH as i32 / 2 + x, FIELD_HEIGHT as i32 / 2 - 2)
                })
                .collect()
        });
        let plan = PreparedRelease::partition(&state.terrain[0].terrain, groups).unwrap();
        assert_eq!(plan.fragment_count(), 2);
        assert!(
            state
                .duel
                .materials()
                .0
                .commit(&mut state.physics, vec![(0, plan)])
                .is_ok(),
            "bridge bearings fit"
        );
    }
    pub(super) fn spawn(self, seat: usize) -> Vec2 {
        if seat == 0 {
            Vec2::new(-18., 1.1)
        } else {
            Vec2::new(
                if self.layout == SupportLayout::Anvil {
                    9.25
                } else {
                    3.25
                },
                -15.4,
            )
        }
    }
    pub(super) fn terrain(self) -> Terrain {
        use seam::{BEDROCK, CLAY, SANDSTONE};
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            [BEDROCK, SANDSTONE, CLAY]
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - FIELD_WIDTH as i32 / 2;
                let y = at.y - FIELD_HEIGHT as i32 / 2;
                let dist = (2 * x - 13).abs();
                let pier = match self.layout {
                    SupportLayout::Long => (39..=47).contains(&dist) && y <= -2,
                    SupportLayout::Short => (23..=31).contains(&dist) && y <= -2,
                    SupportLayout::Anvil => (2..=6).contains(&x) && y <= -16,
                    SupportLayout::Drop => false,
                };
                if y <= PIT_FLOOR
                    || (x <= -21 && y <= -1)
                    || (x <= -48 && y <= 12)
                    || (x <= 11 && (10..=12).contains(&y))
                    || pier
                {
                    BEDROCK
                } else if dist < WIDTH && (3 - ROWS..3).contains(&y) {
                    self.stone.id()
                } else if x == 6 && (3..=9).contains(&y) {
                    SANDSTONE
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("bounded bridge field")
    }
}

/// Joint pose in metres and radians. The last sample stays at the break.
/// Load is a ratio to the energy threshold, moment is in kN m.
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct JointReading {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub turn: f32,
    pub integrity: f32,
    pub load: f32,
    pub moment: f32,
    pub work_kj: f32,
    pub broke: u64,
}

/// Event ticks are absolute. Zero means the event has not happened.
#[derive(Clone, Debug, Serialize)]
pub struct FractureReport {
    pub span: Span,
    pub release: u64,
    pub contact: u64,
    pub first_wear: u64,
    pub first_break: u64,
    pub last_break: u64,
    pub breaks: usize,
    pub peak_load: f32,
    pub max_turn: f32,
    pub work_kj: f32,
    pub refused: bool,
    pub joints: Vec<JointReading>,
}

#[derive(Clone)]
pub(crate) struct Bridge {
    report: FractureReport,
    links: Vec<Flexure>,
}
impl Bridge {
    pub(super) fn new(span: Span) -> Self {
        Self {
            report: FractureReport {
                span,
                release: 0,
                contact: 0,
                first_wear: 0,
                first_break: 0,
                last_break: 0,
                breaks: 0,
                peak_load: 0.,
                max_turn: 0.,
                work_kj: 0.,
                refused: false,
                joints: Vec::new(),
            },
            links: Vec::new(),
        }
    }
}
fn beam(height: f32) -> Beam {
    Beam::new(pulse::DEPTH, height, PITCH)
}
impl Duel {
    pub fn fracture_report(&self) -> Option<&FractureReport> {
        Some(&self.response.as_ref()?.fracture.as_ref()?.report)
    }
    pub(crate) fn span_contact(&mut self, world: &PhysicsWorld) {
        let Some(rig) = self
            .response
            .as_deref_mut()
            .and_then(|t| t.fracture.as_deref_mut())
        else {
            return;
        };
        if rig.report.release == 0 || rig.report.contact != 0 {
            return;
        }
        if world.contact_events().iter().any(|e| {
            e.impulse_magnitude > 0.1
                && rig.links.iter().any(|l| {
                    l.ends()
                        .iter()
                        .any(|b| b.entity == e.collider_a.entity || b.entity == e.collider_b.entity)
                })
        }) {
            rig.report.contact = self.tick + 1;
        }
    }
    pub(crate) fn fracture_span(&mut self, world: &mut PhysicsWorld) {
        let tick = self.tick + 1;
        let (mut ground, Some(trial)) = self.materials() else {
            return;
        };
        let Some(rig) = trial.fracture.as_deref_mut() else {
            return;
        };

        if rig.report.release == 0 {
            rig.release(world, &mut ground, &mut trial.dust, tick);
        } else {
            rig.advance(world, ground.terrain, tick);
        }
    }
}

impl Bridge {
    /// Split only an intact, freshly released deck. The first panel
    /// retains the original grid, so it also locates all seven roots.
    fn release(
        &mut self,
        world: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        tick: u64,
    ) {
        let Some(index) = ground.terrain.iter().position(|p| {
            p.terrain.width() == WIDTH as u32
                && p.terrain.height() >= ROWS as u32
                && (0..ROWS).all(|y| {
                    (0..WIDTH).all(|x| {
                        p.terrain.cell(CellCoord::new(x, y)).unwrap().material
                            == self.report.span.stone.id()
                    })
                })
        }) else {
            return;
        };
        let f = &ground.terrain[index];
        let m = world.motion(f.assembly.body()).unwrap();
        let height = f.terrain.height() as i32;
        let groups = (1..PANELS as i32).map(|i| {
            (0..height)
                .flat_map(|y| (i * COLUMNS..(i + 1) * COLUMNS).map(move |x| CellCoord::new(x, y)))
                .collect()
        });
        let plan =
            PreparedRelease::partition(&f.terrain, groups).expect("span section coordinates");
        if plan.fragment_count() != PANELS - 1 {
            return;
        }
        let first = ground.terrain.len();
        if ground.commit_cut(world, index, plan, dust, 0).is_err() {
            self.report.refused = true;
            return;
        }
        let axis = Vec2::X.rotate_radians(m.angle);
        let mut left = &ground.terrain[index];
        for (i, right) in ground.terrain[first..].iter().enumerate() {
            let a = CellCoord::new((i as i32 + 1) * COLUMNS - 1, 0);
            let local = ground.terrain[index].terrain.cell_center(a)
                + Vec2::new(CELL_SIZE * 0.5, (HEIGHT - CELL_SIZE) * 0.5);
            let root = m.position + local.rotate_radians(m.angle);
            let id = JointId::new(right.id, JointRole::new(1));
            let hinge = Flexure::insert(
                world,
                id,
                [left.assembly.body(), right.assembly.body()],
                root,
                axis,
                self.report.span.stone.material(),
                beam(HEIGHT),
            )
            .expect("new neighbouring sections");
            self.links.push(hinge);
            self.report.joints.push(JointReading {
                x: root.x,
                y: root.y,
                angle: m.angle,
                integrity: 1.,
                ..Default::default()
            });
            left = right;
        }
        self.report.release = tick;
    }

    fn advance(&mut self, world: &mut PhysicsWorld, terrain: &[TerrainFragment], tick: u64) {
        let r = &mut self.report;
        for (link, j) in self.links.iter_mut().zip(&mut r.joints) {
            if j.broke != 0 {
                continue;
            }
            let before = j.integrity;
            let work = j.advance(world, link, terrain, r.span.stone);
            r.max_turn = r.max_turn.max(j.turn.abs());
            r.peak_load = r.peak_load.max(j.load);
            r.work_kj += work;
            if j.integrity < before && r.first_wear == 0 {
                r.first_wear = tick;
            }
            if j.integrity == 0. {
                j.broke = tick;
                r.breaks += 1;
                if r.first_break == 0 {
                    r.first_break = tick
                }
                r.last_break = tick;
            }
        }
    }
}

/// Opposing rows work together only to the extent that both faces survive.
/// A cut through all four rows must free the hinge even in zero bending.
fn face_height(link: &Flexure, terrain: &[TerrainFragment], stone: Stone) -> f32 {
    let [a, b] = link.ends().map(|body| {
        &terrain
            .iter()
            .find(|f| f.id == body.entity)
            .expect("live panel")
            .terrain
    });
    let durability =
        |face: &Terrain, x, y| face.cell(CellCoord::new(x, y)).map_or(0, |c| c.durability);
    (0..ROWS)
        .map(|y| {
            let shared = durability(a, COLUMNS - 1, y).min(durability(b, 0, y));
            f32::from(shared) / f32::from(seam::hardness(stone.id()))
        })
        .sum::<f32>()
        * CELL_SIZE
}

impl JointReading {
    fn advance(
        &mut self,
        world: &mut PhysicsWorld,
        link: &mut Flexure,
        terrain: &[TerrainFragment],
        stone: Stone,
    ) -> f32 {
        let Some(c) = link.sample(world) else {
            // The normal terrain release path consumed a whole panel.
            self.integrity = 0.;
            return 0.;
        };
        self.x = c.root.x;
        self.y = c.root.y;
        self.angle = c.angle;
        self.turn = c.turn;
        self.moment = c.stiffness * c.turn;
        let (toughness, speed) = stone.fracture();
        let area = HEIGHT * pulse::DEPTH;
        let energy = 0.5 * c.stiffness * c.turn * c.turn;
        self.load = energy / (self.integrity * area * toughness);

        // Bending stiffness scales with height cubed. A crack also
        // propagates through the thickness while the bend can pay for it.
        let limit = (face_height(link, terrain, stone) / HEIGHT).powi(3);
        let advance = (self.load - 1.).max(0.) * speed * DT / pulse::DEPTH;
        let remaining = (self.integrity.min(limit) - advance).max(0.);
        if remaining == self.integrity {
            return 0.;
        }
        let work = link.soften(world, remaining).expect("sampled hinge");
        self.work_kj += work;
        self.integrity = remaining;
        work
    }
}
