//! Match adapter for the shared clipping policy. Contact samples never
//! create physics bodies, terrain, organisms or resource stores.
use super::*;
use engine_core::plants::grass::rooting::{Points, Recovery, Site as Contact};
use engine_rapier::grass::{
    rooting::point,
    transfer::{Sample, Transfers},
};

#[derive(Clone, Default)]
pub(super) struct Ground {
    pub policy: Recovery,
    pub points: Points,
    // The attachment cell owns the material. Retain the actual local pose
    // relative to its center even if that cell moves to a cropped field.
    pub offsets: BTreeMap<u64, (Vec2, Vec2)>,
    pub committed: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RootAttempt {
    pub tissue: u64,
    pub support: u64,
    pub cell: [i32; 2],
    pub phase: String,
    pub settled_ms: u64,
    pub growth_ms: u64,
}

impl Ground {
    pub fn observe(&self) -> Vec<RootAttempt> {
        self.points
            .keys()
            .filter_map(|&id| {
                let a = self.policy.attempt(id)?;
                Some(RootAttempt {
                    tissue: id,
                    support: a.site.support.body,
                    cell: a.site.cell,
                    phase: format!("{:?}", a.phase),
                    settled_ms: a.settled.as_millis() as u64,
                    growth_ms: a.growth.as_millis() as u64,
                })
            })
            .collect()
    }

    pub fn remove(&mut self, id: u64) {
        self.points.remove(&id);
        self.offsets.remove(&id);
        self.policy.interrupt(id);
    }

    pub fn trace(&self, world: &SpacewarsState, trace: &mut Transfers) {
        for (&id, p) in &self.points {
            let s = p.site.support;
            if p.soil.is_none()
                || !field(world, s.body, [0; 2])
                    .is_some_and(|r| r.support_valid(Some(s), p.site.cell))
            {
                continue;
            }
            for (tip, cell) in [(false, Some(p.site.cell)), (true, p.site.below())] {
                let Some(cell) = cell else { continue };
                if tip && self.policy.attempt(id).is_none_or(|a| a.settled.is_zero()) {
                    continue;
                }
                trace.0.push(Sample {
                    tissue: id,
                    tip,
                    body: PhysicsId::new(s.body),
                    material: SOIL.id,
                    local: transfer::local_position(world, s, cell),
                    loose: false,
                });
            }
        }
    }

    pub fn reconcile(&mut self, world: &SpacewarsState, trace: &Transfers, clips: &mut [Clipping]) {
        for clip in clips {
            let Some(rest) = &mut clip.rest else { continue };
            let id = clip.members[0];
            let Some(p) = self.points.get(&id).filter(|p| p.soil.is_some()) else {
                continue;
            };
            let traced = |id, tip| {
                trace
                    .0
                    .iter()
                    .find(|m| m.tissue == id && m.tip == tip && !m.loose)
            };
            let Some((sample, ground)) = traced(id, false)
                .and_then(|sample| Some((sample, field(world, sample.body.value(), [0; 2])?)))
            else {
                for &member in &clip.members {
                    self.policy.interrupt(member);
                }
                clip.clear_rest();
                continue;
            };
            let to = ground.assembly.plant_support();
            if rest.support != to {
                let contact = sample.local + p.offset * ground.terrain.cell_size();
                rest.support = to;
                rest.local += contact - rest.contact;
                rest.contact = contact;
            }
            for &member in &clip.members {
                let Some(a) = self.policy.attempt(member) else {
                    continue;
                };
                if a.settled.is_zero() {
                    continue;
                }
                let cell = |tip| {
                    let m = traced(member, tip).filter(|m| m.body == sample.body)?;
                    let c = ground.terrain.local_to_cell(m.local)?;
                    Some([c.x, c.y])
                };
                if let Some(cell) = cell(false)
                    .map(|c| Contact {
                        support: to,
                        cell: c,
                        up: a.site.up,
                    })
                    .filter(|s| s.below() == cell(true))
                {
                    self.policy.remap(member, a.site, cell);
                } else {
                    self.policy.interrupt(member);
                }
            }
        }
    }

    pub fn attach(
        &mut self,
        world: &SpacewarsState,
        clips: &mut Vec<Clipping>,
        poses: &BTreeMap<u64, Pose>,
        groups: Vec<Vec<u64>>,
    ) {
        for group in groups {
            self.committed += 1;
            for id in &group {
                let site = self.points.remove(id).unwrap().site;
                let body = physics::primary_body(PhysicsId::new(site.support.body));
                let motion = world.physics.world.motion(body).unwrap();
                let pose = poses[id];
                let local = (pose.position - motion.position).rotate_radians(-motion.angle);
                let center = transfer::local_position(world, site.support, site.cell);
                self.offsets
                    .insert(*id, (local - center, pose.up.rotate_radians(-motion.angle)));
            }
            for clip in &mut *clips {
                if group.contains(&clip.members[0]) {
                    clip.clear_rest();
                }
                clip.members.retain(|id| !group.contains(id));
            }
            clips.retain(|c| !c.members.is_empty());
        }
    }
}

// Physical placement is checked throughout the interval. At payment the
// ordinary growth patch checks live climate, water and sunlight as well.
struct ContactField<'a>(RootUptake<'a>);

impl Environment for ContactField<'_> {
    fn exposure(&self, _: &Tissue) -> Exposure {
        Exposure::default()
    }
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        self.0.support_valid(support, cell)
    }
    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        Habitat(&self.0, None).space_available(cell, role, size)
    }
}

impl Bed {
    pub(super) fn advance_contacts(
        &mut self,
        world: &SpacewarsState,
        setup: &MatchPlanting,
        dt: f32,
    ) {
        let traits = self.primary().traits.clone();
        let Some(ground) = &mut self.recovery else {
            return;
        };
        ground.points.clear();
        if self.clips.iter().any(Clipping::landed) {
            let sources = terrain::loose::material_sources(world);
            let config = planetary_water::spacewars_gravity_config(world.config.delta_time());
            let air = world.atmosphere_field(0.).ok();
            for clip in &self.clips {
                let Some(rest) = clip.rest.filter(|r| r.continuous) else {
                    continue;
                };
                if self
                    .moss
                    .as_ref()
                    .is_some_and(|m| m.anchors.contains_key(&clip.members[0]))
                {
                    continue;
                }
                let Some(r) = field(world, rest.support.body, self.availability) else {
                    continue;
                };
                let origin = self.poses[&clip.members[0]];
                let arm = (rest.contact - rest.local)
                    .rotate_radians(r.world.motion(r.assembly.body()).unwrap().angle);
                let lit = self
                    .sunlight
                    .as_ref()
                    .is_some_and(|s| clip.members.iter().any(|&id| s.intensity(id) > 0));
                for &id in &clip.members {
                    let pose = self.poses[&id];
                    let at = pose.position + arm;
                    let v = pose.velocity + Vec2::new(-arm.y, arm.x) * pose.spin;
                    let gravity = engine_gravity::sample_acceleration(at, &sources, config);
                    let Some(mut p) = point(&r, at, v, gravity) else {
                        continue;
                    };
                    if let Some(rates) = &mut p.soil {
                        rates[1] = rates[1].min(climate::ambient_water(
                            world,
                            air.as_ref(),
                            setup,
                            rest.support,
                            origin.position,
                            lit,
                        ));
                    }
                    ground.points.insert(id, p);
                }
            }
        }
        // Exactly one biological second per 60 world steps, without
        // accumulating the rounded 16,666,667 ns step at every boundary.
        let n = (world.tick - 1) % TICKS_PER_SECOND;
        let ns = |n: u64| n * 1_000_000_000 / TICKS_PER_SECOND;
        let biology = Duration::from_nanos(ns(n + 1) - ns(n));
        ground
            .policy
            .advance_on(
                &self.plants,
                &traits,
                |s| ContactField(field(world, s.support.body, self.availability).unwrap()),
                &ground.points,
                Duration::from_secs_f32(dt),
                biology,
            )
            .expect("one fixed-step contact interval");
    }
}
