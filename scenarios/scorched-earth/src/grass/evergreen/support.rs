//! Material owns each grip. Follow the original cell center through cuts,
//! even while the root end of the spring deflects into a different cell.
use super::*;

pub(super) fn uptake(land: Land<'_>, sample: &Sample) -> Option<[u16; 2]> {
    let id = sample.body.value();
    if sample.loose {
        land.grain(id).map(|_| [1000; 2])
    } else {
        let r = land.field(id)?;
        let c = r.terrain.local_to_cell(sample.local)?;
        r.soil([c.x, c.y])
    }
}

impl Grove {
    // Both ends of the transfer still exist here. Reuse the joint so
    // neither a full plate nor an exhausted body budget can block a cut.
    pub(in crate::grass) fn handoff(
        &mut self,
        world: &mut PhysicsWorld,
        deposit: bool,
        map: impl Fn(&mut Transfers),
    ) {
        for p in &mut self.trees {
            map(&mut p.trace);
            for s in &p.trace.0 {
                let joint = p.anchors[&s.tissue];
                let old = world.connection(joint).expect("live grip").root_body;
                if old.entity == s.body {
                    continue;
                }
                let new = BodyId::new(s.body, BodyRole::PRIMARY);
                world
                    .rebind_connection(joint, new)
                    .expect("mapped dirt body");
                // Crops and chips preserve the old world frame exactly.
                // Packing a grain can translate it to a nearby cell. Move
                // only the support end by that delta, keeping the sub-cell
                // offset, beam direction, accumulated work and last load.
                if deposit {
                    let (point, angle) = world.connection_pose(joint).expect("packed grip");
                    let frame = Frame::of(world, new);
                    let delta = frame.point(s.local) - Frame::of(world, old).at;
                    if delta.length_squared() > 0. {
                        world
                            .move_anchor(
                                joint,
                                frame.local(point + delta),
                                Vec2::X.rotate_radians(angle - frame.angle),
                            )
                            .expect("live packed grip");
                    }
                }
                p.foot_contact(world, s.tissue, Some(s.body));
            }
        }
    }

    pub(crate) fn check_support(
        &mut self,
        world: &mut PhysicsWorld,
        fields: &[TerrainFragment],
        loose: &LooseTerrain,
    ) {
        for p in &mut self.trees {
            let land = Land {
                world,
                fields,
                loose,
            };
            let lost: Vec<_> = p
                .trace
                .0
                .iter()
                .filter(|s| uptake(land, s).is_none())
                .map(|s| p.anchors[&s.tissue])
                .collect();
            for joint in lost {
                p.separate(world, joint);
            }
        }
    }
}

impl Pine {
    // The first segment starts inside the heel's cell. Its exception
    // follows just that carrier, until the heel pulls free or the foot breaks.
    pub(super) fn foot_contact(
        &self,
        world: &mut PhysicsWorld,
        id: u64,
        support: Option<PhysicsId>,
    ) {
        if let Some(b) = self
            .wood
            .values()
            .find(|b| b.parent == id && world.contains_joint(b.hinge()))
        {
            if let Some(entity) = support {
                world.pass_through(b.body.entity, entity);
            } else {
                world.end_pass_through(b.body.entity);
            }
        }
    }
}
