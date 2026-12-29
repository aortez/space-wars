//! A resting clipping stays loose until it pays for a root.
//! Follow its contact and proposed tip through the same edits as attached
//! tissue. A new cell at the same world point cannot inherit settling time.
use super::*;
use engine_core::plants::grass::rooting::{Points, Recovery, Site};
use engine_rapier::grass::{
    clipping::Clipping,
    rooting::point,
    transfer::{Sample, Transfers},
};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Default)]
pub(super) struct Rooting {
    pub policy: Recovery,
    pub points: Points,
    pub trace: Transfers,
    // Preserve the original pose of each purchased group relative to its
    // material cell. New growth uses the ordinary plant geometry.
    pub offsets: BTreeMap<u64, (Vec2, Vec2)>,
    pub committed: u64,
    pub last: Option<(u64, u64, Site)>,
}

impl Rooting {
    pub fn inspect(&self) -> Value {
        let attempts: Vec<_> = self
            .points
            .keys()
            .filter_map(|&id| {
                let a = self.policy.attempt(id)?;
                let s = a.site.support;
                Some(json!({
                    "tissue":id, "support":[s.body,s.generation], "cell":a.site.cell,
                    "phase":format!("{:?}", a.phase), "settled_ms":a.settled.as_millis(),
                    "growth_ms":a.growth.as_millis(),
                }))
            })
            .collect();
        let last = self.last.map(|(tick, parent, site)| json!({
            "second":tick, "parent":parent, "support":[site.support.body,site.support.generation],
            "cell":site.cell, "root":site.below()
        }));
        json!({"attempts":attempts, "committed":self.committed, "last":last,
            "points":self.points.len(), "tracked":self.trace.0.len()})
    }

    pub fn interrupt(&mut self, clip: &Clipping) {
        for &id in &clip.members {
            self.policy.interrupt(id);
        }
    }

    // Map material samples in the old contact frame before resampling the
    // surface. A separated tip interrupts growth even if the crown stayed.
    pub fn reconcile(&mut self, land: Land<'_>, clips: &mut [Clipping]) {
        for clip in clips {
            let Some(rest) = &mut clip.rest else { continue };
            if !rest.continuous {
                self.interrupt(clip);
                continue;
            }
            let first = clip.members[0];
            let Some(p) = self
                .points
                .get(&first)
                .filter(|p| p.site.support == rest.support)
            else {
                continue;
            };
            let sample = |id, tip| {
                self.trace
                    .0
                    .iter()
                    .find(|s| s.tissue == id && s.tip == tip && !s.loose)
            };
            let target = sample(first, false).and_then(|m| {
                let r = land.field(m.body.value())?;
                let to = r.assembly.plant_support();
                if to.body == rest.support.body && to != rest.support {
                    return None;
                }
                let contact = m.local + p.offset * CELL_SIZE;
                r.geometry.source_cell(r.terrain, contact)?;
                Some((r, contact))
            });
            let Some((r, contact)) = target else {
                self.interrupt(clip);
                clip.clear_rest();
                continue;
            };
            let to = r.assembly.plant_support();
            if to != rest.support {
                rest.local += contact - rest.contact;
                rest.contact = contact;
                rest.support = to;
                // Another commit may recrop this slab before the next step.
                for id in &clip.members {
                    if let Some(p) = self.points.get_mut(id) {
                        p.site.support = to;
                    }
                }
            }
            for &id in &clip.members {
                let Some(a) = self.policy.attempt(id) else {
                    continue;
                };
                let mapped = |tip| {
                    let s = sample(id, tip).filter(|s| s.body.value() == to.body)?;
                    let c = r.terrain.local_to_cell(s.local)?;
                    let cell = [c.x, c.y];
                    r.soil(cell)?;
                    Some(cell)
                };
                if let Some(site) = mapped(false)
                    .map(|cell| Site {
                        support: to,
                        cell,
                        up: a.site.up,
                    })
                    .filter(|s| s.below() == mapped(true))
                {
                    self.policy.remap(id, a.site, site);
                } else {
                    self.policy.interrupt(id);
                }
            }
        }
    }

    pub fn advance(&mut self, land: Land<'_>, c: &Carriers, plants: &Plants, tick: u64) {
        let _span = engine_rapier::profile::span("grass_rooting");
        self.points.clear();
        self.trace.0.clear();
        for clip in &c.clips {
            // A detached mat can rest on the hill but never grows roots.
            if c.mats.contains_key(&clip.members[0]) {
                continue;
            }
            let Some(rest) = clip.rest.filter(|r| r.continuous) else {
                continue;
            };
            let Some(r) = land.field(rest.support.body) else {
                continue;
            };
            if r.assembly.plant_support() != rest.support {
                continue;
            }
            let angle = land.world.motion(r.assembly.body()).unwrap().angle;
            let arm = (rest.contact - rest.local).rotate_radians(angle);
            for &id in &clip.members {
                let pose = c.poses[&id];
                let velocity = pose.velocity + Vec2::new(-arm.y, arm.x) * pose.spin;
                let Some(p) = point(&r, pose.position + arm, velocity, land.world.gravity()) else {
                    continue;
                };
                self.points.insert(id, p);
                for (tip, at) in [(false, Some(p.site.cell)), (true, p.site.below())] {
                    let Some([x, y]) = at else { continue };
                    if r.soil([x, y]).is_some() {
                        self.trace.0.push(Sample {
                            tissue: id,
                            tip,
                            body: r.assembly.body().entity,
                            material: DIRT,
                            local: r.terrain.cell_center(CellCoord::new(x, y)),
                            loose: false,
                        });
                    }
                }
            }
        }
        // Partition the second exactly. Rounding 1/60 s independently can
        // run past the biological boundary on the sixtieth step.
        let hz = u64::from(FIXED_HZ);
        let n = (tick - 1) % hz;
        let ns = |n| n * 1_000_000_000u64 / hz;
        let interval = Duration::from_nanos(ns(n + 1) - ns(n));
        let env = Habitat::new(land, c);
        self.policy
            .advance_on(
                plants,
                &traits(),
                |_| &env,
                &self.points,
                interval,
                interval,
            )
            .expect("one contact interval per physical step");
    }

    pub fn attach(
        &mut self,
        land: Land<'_>,
        c: &mut Carriers,
        group: &[u64],
        parent: u64,
        second: u64,
    ) {
        let site = self.points[&parent].site;
        let r = land.field(site.support.body).expect("validated material");
        let m = land.world.motion(r.assembly.body()).unwrap();
        for id in group {
            let [x, y] = self.points.remove(id).unwrap().site.cell;
            let pose = c.poses[id];
            let local = (pose.position - m.position).rotate_radians(-m.angle);
            let center = r.terrain.cell_center(CellCoord::new(x, y));
            self.offsets
                .insert(*id, (local - center, pose.up.rotate_radians(-m.angle)));
        }
        self.trace.0.retain(|s| !group.contains(&s.tissue));
        for clip in &mut c.clips {
            if group.contains(&clip.members[0]) {
                clip.clear_rest();
            }
            clip.members.retain(|id| !group.contains(id));
        }
        c.clips.retain(|clip| !clip.members.is_empty());
        self.committed += 1;
        self.last = Some((second, parent, site));
    }
}
