//! Cut the observed columns into actual terrain bodies. All coordinates
//! stay in the planet field until the partition is admitted.
use super::*;

pub(super) struct Span {
    pub columns: Vec<Vec<CellCoord>>,
    pub step: CellCoord,
    pub up: Vec2,
    pub bridge: bool,
}

struct Joint {
    root: Vec2,
    pairs: Vec<[CellCoord; 2]>,
    length: f32,
}

struct Panel {
    cells: Vec<CellCoord>,
    /// Centre of the cropped field, in the original planet frame.
    center: Vec2,
    joint: Joint,
}

fn shifted(c: CellCoord, step: CellCoord) -> CellCoord {
    CellCoord::new(c.x - step.x, c.y - step.y)
}

impl Span {
    fn axis(&self) -> Vec2 {
        Vec2::new(self.step.x as f32, self.step.y as f32)
    }

    // A crater can split a column. Only rows which exist on
    // both sides of a joint carry load, including on a stepped underside.
    fn panels(&self, field: &Terrain) -> Option<(Vec<Panel>, Option<Joint>)> {
        let mut panels = Vec::new();
        let mut previous = CellCoord::new(0, 0);
        let mut rest = &self.columns[..];
        while !rest.is_empty() {
            let mut width = rest.len().min(COLUMNS as usize);
            // Do not slice through a fork. Where two crater lips share
            // their root, the cut must cross a single connected face.
            while width < rest.len() {
                let overlap: Vec<_> = rest[width]
                    .iter()
                    .filter(|&&c| rest[width - 1].contains(&shifted(c, self.step)))
                    .collect();
                if !overlap.is_empty()
                    && overlap
                        .windows(2)
                        .all(|p| (p[1].x - p[0].x).abs() + (p[1].y - p[0].y).abs() == 1)
                {
                    break;
                }
                width += 1;
            }
            let (columns, tail) = rest.split_at(width);
            rest = tail;
            let cells: Vec<_> = columns.iter().flatten().copied().collect();
            let min = CellCoord::new(
                cells.iter().map(|c| c.x).min()?,
                cells.iter().map(|c| c.y).min()?,
            );
            let max = CellCoord::new(
                cells.iter().map(|c| c.x).max()?,
                cells.iter().map(|c| c.y).max()?,
            );
            let mut pairs = Vec::new();
            let mut sum = Vec2::ZERO;
            for &c in &columns[0] {
                let left = shifted(c, self.step);
                if field.cell(left)?.material != MaterialId::VOID {
                    pairs.push([shifted(left, previous), shifted(c, min)]);
                    sum += field.cell_center(c);
                }
            }
            if pairs.is_empty() {
                return None;
            }
            let root = sum / pairs.len() as f32 - self.axis() * (0.5 * CELL);
            panels.push(Panel {
                cells,
                joint: Joint {
                    root,
                    pairs,
                    length: CELL * columns.len() as f32,
                },
                center: (field.cell_center(min) + field.cell_center(max)) * 0.5,
            });
            previous = min;
        }
        let far = if self.bridge {
            let mut pairs = Vec::new();
            let mut sum = Vec2::ZERO;
            for &c in self.columns.last()? {
                let wall = CellCoord::new(c.x + self.step.x, c.y + self.step.y);
                if field.cell(wall)?.material == MaterialId::VOID {
                    continue;
                }
                pairs.push([wall, shifted(c, previous)]);
                sum += field.cell_center(c);
            }
            if pairs.is_empty() {
                return None;
            }
            Some(Joint {
                root: sum / pairs.len() as f32 + self.axis() * (0.5 * CELL),
                pairs,
                length: panels.last()?.joint.length,
            })
        } else {
            None
        };
        Some((panels, far))
    }

    /// If a continuing excavation moves the bearing, the old spring
    /// travels with the newly exposed tip. Reject a fork or a partial
    /// transfer instead of tearing the old support out of the field.
    fn extension(&self, state: &SpacewarsState) -> Result<Option<usize>, ()> {
        let trial = state.terrain.fracture.as_ref().unwrap();
        let mut found = None;
        for (i, other) in trial.shelves.iter().enumerate() {
            // A closed span has no free tip to extend. A second contour
            // must leave both of its bearings in the planet field.
            if self.bridge || other.report.bridge {
                let overlaps = |face: &Face| {
                    face.pairs
                        .iter()
                        .any(|pair| self.columns.iter().any(|col| col.contains(&pair[0])))
                };
                if overlaps(&other.faces[0])
                    || other.report.bridge && overlaps(other.faces.last().unwrap())
                {
                    return Err(());
                }
                continue;
            }
            // Both players may cut in the same update. Removing the outer
            // body retires its spring immediately, before the next reading.
            let root = joint_id(other.links[0].ends()[1], false);
            if other.report.joints[0].broken.is_some() || !state.physics.world.contains_joint(root)
            {
                continue;
            }
            let bearing = other.faces[0].pairs.iter().map(|p| p[0]);
            if !bearing
                .clone()
                .any(|c| self.columns.iter().any(|col| col.contains(&c)))
            {
                continue;
            }
            let tip = self.columns.last().unwrap();
            if other.report.first_break.is_some()
                || found.is_some()
                || self.axis() != other.report.axis
                || !bearing.clone().all(|c| tip.contains(&c))
            {
                return Err(());
            }
            found = Some(i);
        }
        Ok(found)
    }

    pub(super) fn install(self, state: &mut SpacewarsState, tick: u64) -> bool {
        let Ok(extension) = self.extension(state) else {
            return false;
        };
        let field = &state.terrain.planets[&0].field;
        let Some((mut panels, far)) = self.panels(field) else {
            return false;
        };
        if panels.is_empty() || state.terrain.fragments.len() + panels.len() > MAX_PIECES {
            return false;
        }
        let groups = panels.iter_mut().map(|p| std::mem::take(&mut p.cells));
        let Ok(plan) = PreparedRelease::partition(field, groups) else {
            return false;
        };
        if plan.fragment_count() != panels.len() || plan.source_empty() {
            return false;
        }
        let planet = state.terrain.planets[&0].assembly.body();
        let pose = state.physics.world.motion(planet).unwrap();
        let first = state.terrain.next_fragment;
        // These are connected panels with specific faces and IDs. The
        // dry joints for free rock must not subdivide them a second time.
        if commit_release(state, planet.entity, plan, 0).is_none() {
            return false;
        }

        let axis = GrainRotation::Wide.rotate(self.axis(), pose.angle);
        let mut report = Report {
            formed: tick,
            length: self.columns.len() as f32 * CELL,
            axis: self.axis(),
            up: self.up,
            bridge: self.bridge,
            base: panels[0].joint.root,
            ..Default::default()
        };
        let n = panels.len();
        // Follow the initial mid-section in the rotating planet frame. On
        // an even span the gauge sits at the start of the right middle panel.
        let gauge = if self.bridge {
            let mut length = 0.;
            panels
                .iter()
                .position(|p| {
                    length += p.joint.length;
                    length > report.length * 0.5
                })
                .unwrap()
        } else {
            n - 1
        };
        let mut rest = report.base + report.axis * report.length;
        if self.bridge {
            let center = panels[gauge].center;
            let middle = report.base + report.axis * (report.length * 0.5);
            rest = center + report.axis * (middle - center).dot(report.axis);
        }
        let gauge = Gauge {
            body: state.terrain.fragments[&(first + gauge as u64)]
                .assembly
                .body(),
            local: rest - panels[gauge].center,
            rest,
        };
        let last_center = panels.last().unwrap().center;
        let mut links = Vec::new();
        let mut faces = Vec::new();
        let mut left = planet;
        for (i, panel) in panels.into_iter().map(|p| p.joint).chain(far).enumerate() {
            // Both banks are planet-rooted. The extra spring belongs to
            // the last panel, with a separate identity and reversed axis.
            let (ends, direction) = if i == n {
                ([planet, left], -axis)
            } else {
                let right = state.terrain.fragments[&(first + i as u64)].assembly.body();
                report.discovered_tonnes += state.physics.world.body_mass(right).unwrap();
                ([left, right], axis)
            };
            let root = pose.position + GrainRotation::Wide.rotate(panel.root, pose.angle);
            let height = panel.pairs.len() as f32 * CELL;
            let beam = Beam::new(pulse::DEPTH, height, panel.length);
            links.push(
                RockJoint::insert(
                    &mut state.physics.world,
                    joint_id(ends[1], i == n),
                    ends,
                    root,
                    direction,
                    Stone::SANDSTONE,
                    beam,
                )
                .expect("admitted adjoining terrain bodies"),
            );
            report.joints.push(Reading {
                root,
                angle: libm::atan2f(direction.y, direction.x),
                height,
                integrity: 1.,
                face: 1.,
                ..Default::default()
            });
            faces.push(Face { pairs: panel.pairs });
            left = ends[1];
        }
        let mut shelf = Shelf {
            links,
            faces,
            gauge,
            report,
        };
        let terrain = &mut state.terrain;
        if let Some(i) = extension {
            let mut outer = terrain.fracture.as_mut().unwrap().shelves.remove(i);
            assert!(outer.links[0].transfer_root(&mut state.physics.world, left));
            let field = &terrain.planets[&0].field;
            let last = &terrain.fragments[&left.entity.value()].terrain;
            for pair in &mut outer.faces[0].pairs {
                pair[0] = last
                    .local_to_cell(field.cell_center(pair[0]) - last_center)
                    .unwrap();
            }
            shelf.gauge = outer.gauge;
            shelf.links.extend(outer.links);
            shelf.faces.extend(outer.faces);
            shelf.report.joints.extend(outer.report.joints);
            shelf.report.length += outer.report.length;
            shelf.report.discovered_tonnes += outer.report.discovered_tonnes;
            shelf.report.formed = outer.report.formed;
            shelf.report.first_crack = outer.report.first_crack;
            shelf.report.max_sag = outer.report.max_sag;
            shelf.report.extensions = outer.report.extensions + 1;
        }
        terrain.fracture.as_mut().unwrap().shelves.push(shelf);
        true
    }
}
