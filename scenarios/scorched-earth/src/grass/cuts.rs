//! A repeatable material experiment, independent of shell and crush damage.
//! Lift two planted slices out of the original hill. Chip the second in flight.
use super::*;
use engine_rapier::terrain::PreparedRelease;
use engine_terrain::{Brush, EditMode, TerrainEdit};

#[derive(Clone, Copy)]
pub(super) struct Cut {
    chip_at: u64,
    piece: PhysicsId,
    pub chipped: bool,
}

impl Trial {
    pub fn cut_started(&self) -> bool {
        self.cut.is_some()
    }
    pub fn chipped(&self) -> bool {
        self.cut.is_some_and(|cut| cut.chipped)
    }
}

impl Duel {
    pub(crate) fn cut_hills(&mut self, world: &mut PhysicsWorld) {
        let Some(g) = &self.grass else { return };
        if g.cut.is_some() || g.patches.len() != PATCHES {
            return;
        }
        let ground = &self.terrain[0].terrain;
        let mut edits = Vec::new();
        for (_, policy) in &g.patches[1..] {
            let [x, y] = policy.origin;
            let r = i32::from(RADIUS) + 1;
            let mut cut = |x1, y1, x2, y2| {
                edits.push(TerrainEdit {
                    brush: Brush::Capsule {
                        start: CellCoord::new(x1, y1),
                        end: CellCoord::new(x2, y2),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                })
            };
            cut(x - r, y - r, x + r, y - r);
            for col in [x - r, x + r] {
                cut(col, y - r + 1, col, y + r);
            }
        }
        let Ok(plan) = PreparedRelease::new(ground, &edits) else {
            return;
        };
        let previous = self.loose.len();
        let first = self.next_id;
        if plan.fragment_count() < 2 || !self.commit_releases(world, vec![(0, plan)]) {
            return;
        }
        for grain in self.loose.iter().skip(previous) {
            world.set_velocity(grain.body(), Vec2::new(0., 13.), 0., true);
        }
        let Some(g) = &mut self.grass else { return };
        // Locate each actual cropped piece by a surviving root. A jagged
        // cut can create additional pieces, so insertion order is insufficient.
        let o = g.observe();
        for (i, (id, _)) in g.patches.iter().enumerate().skip(1) {
            let Some(s) = o
                .tissues
                .iter()
                .find(|t| t.organism == *id && t.role == Role::Root)
                .and_then(|t| t.support)
                .filter(|s| s.body >= first)
            else {
                continue;
            };
            let b = transfer::body(s);
            let (velocity, spin) = if i == 1 {
                (Vec2::new(3.6, 17.), -0.65)
            } else {
                (Vec2::new(-3., 19.), 1.1)
            };
            world.set_velocity(b, velocity, spin, true);
            if i == 2 {
                g.cut = Some(Cut {
                    piece: b.entity,
                    chip_at: self.tick + FIXED_HZ as u64 / 2,
                    chipped: false,
                });
            }
        }
        g.refresh_poses(world);
    }

    pub(super) fn chip_slice(&mut self, world: &mut PhysicsWorld) {
        let Some(cut) = self.grass.as_ref().and_then(|g| g.cut) else {
            return;
        };
        if !cut.chipped
            && self.tick == cut.chip_at
            && let Some(index) = self.terrain.iter().position(|f| f.id == cut.piece)
        {
            let field = &self.terrain[index].terrain;
            let edit = TerrainEdit {
                brush: Brush::Circle {
                    center: CellCoord::new(0, 0),
                    radius: field.width() + field.height(),
                },
                mode: EditMode::Remove,
            };
            let plan = PreparedRelease::new(field, &[edit]).expect("bounded planted slice");
            if self.commit_releases(world, vec![(index, plan)]) {
                self.grass.as_mut().unwrap().cut.as_mut().unwrap().chipped = true;
            }
        }
    }
}

impl Duel {
    /// Two excavations in the original hill. Give only the newly released
    /// dirt an ejection impulse. Both pines and any cropped pieces respond
    /// entirely through contacts and their own joints.
    pub(crate) fn undermine(&mut self, world: &mut PhysicsWorld) {
        let Some(grove) = self.grass.as_ref().and_then(|g| g.grove.as_ref()) else {
            return;
        };
        let Some(tree) = grove.trees.first() else {
            return;
        };
        let (columns, kick) = match grove.cuts {
            0 => (-6..-2, Vec2::new(-11., 17.)),
            1 => (-2..6, Vec2::new(-42., 38.)),
            _ => return,
        };
        let field = &self.terrain[0].terrain;
        let center = field.local_to_cell(tree.origin).expect("planted on hill");
        // A 6 m wide trench, one row below the deepest roots. At most
        // 12 x 16 cells across both stages, even on a steep slope.
        let edits: Vec<_> = columns
            .map(|x| TerrainEdit {
                brush: Brush::Capsule {
                    start: CellCoord::new(center.x + x, center.y - 14),
                    end: CellCoord::new(center.x + x, center.y + 1),
                    radius: 0,
                },
                mode: EditMode::Remove,
            })
            .collect();
        let Ok(plan) = PreparedRelease::new(field, &edits) else {
            return;
        };
        let first = self.loose.len();
        if self.commit_releases(world, vec![(0, plan)]) {
            for g in self.loose.iter().skip(first) {
                let mass = world.body_mass(g.body()).unwrap();
                world.apply_impulse(g.body(), kick * mass, true);
            }
            self.grass.as_mut().unwrap().grove.as_mut().unwrap().cuts += 1;
        }
    }
}
