//! Opposing normal impulses on the two sides of a moving assembly.
//! Read the solve at each CCD substep. The narrow phase at the end of
//! the step only retains the final one.
use super::*;

struct Probe {
    root: BodyId,
    handle: RigidBodyHandle,
    inward: Mutex<[f64; 2]>,
    read: bool,
}

#[derive(Default)]
pub(super) struct Probes {
    pending: Vec<Probe>,
    active: Vec<Probe>,
    private: bool,
}

impl PhysicsWorld {
    /// Only meaningful for a single solve. Find this sample in the
    /// final narrow phase. Missing readings cannot excuse motion.
    pub(crate) fn unloaded_contact(&self, r: &loading::ContactRecord) -> bool {
        let [Some(a), Some(b)] = r.colliders.map(|id| self.collider_handle(id)) else {
            return false;
        };
        let Some(pair) = self.raw.narrow_phase.contact_pair(a, b) else {
            return false;
        };
        let sign = if pair.collider1 == a { 1. } else { -1. };
        let mut found = false;
        for manifold in &pair.manifolds {
            if from_rapier(manifold.data.normal) * sign != r.normal {
                continue;
            }
            for contact in &manifold.data.solver_contacts {
                if from_rapier(contact.point) != r.point || contact.dist != r.separation {
                    continue;
                }
                let Some(point) = manifold.points.get(contact.contact_id[0] as usize) else {
                    return false;
                };
                if point.data.impulse > contact.warmstart_impulse {
                    return false;
                }
                found = true;
            }
        }
        found
    }

    /// Watch the assembly for just the next step. The root's local Y axis
    /// points out of its top face. No raw handle survives an entity change.
    pub(crate) fn watch_compression(&mut self, root: BodyId, parts: [ColliderId; 3]) {
        let Some(handle) = self.body_handle(root) else {
            return;
        };
        // Clock keeps the public event stream off. Opt just these colliders
        // in once. Getting mutable access each tick would requeue the
        // colliders in the broad phase and change the order of contacts.
        if !self.collect_events {
            for id in parts {
                let Some(part) = self.collider_handle(id) else {
                    return;
                };
                let flags = self.raw.colliders[part].active_events();
                if !flags.contains(ActiveEvents::CONTACT_FORCE_EVENTS) {
                    let c = &mut self.raw.colliders[part];
                    c.set_active_events(flags | ActiveEvents::CONTACT_FORCE_EVENTS);
                    c.set_contact_force_event_threshold(0.0);
                }
            }
        }
        let probes = &mut self.contact_event_collector.compression.pending;
        if !probes.iter().any(|p| p.root == root) {
            probes.push(Probe {
                root,
                handle,
                inward: Mutex::default(),
                read: false,
            });
        }
    }

    pub(crate) fn measures_compression(&self, entity: PhysicsId) -> bool {
        self.contact_event_collector
            .compression
            .active
            .iter()
            .any(|p| p.root.entity == entity)
    }

    /// Take this step's observation once. A rebuilt assembly with the
    /// same entity number cannot inherit its predecessor's loads.
    pub(crate) fn take_compression(&mut self, root: BodyId) -> Option<[f64; 2]> {
        let handle = self.body_handle(root)?;
        let probes = &mut self.contact_event_collector.compression.active;
        let p = probes
            .iter_mut()
            .find(|p| p.root == root && p.handle == handle && !p.read)?;
        p.read = true;
        Some(*p.inward.get_mut().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Probes {
    pub(super) fn active(&self) -> bool {
        !self.active.is_empty()
    }

    pub(super) fn private(&self) -> bool {
        self.private
    }

    pub(super) fn begin(&mut self, collect_events: bool) {
        self.active.clear();
        std::mem::swap(&mut self.pending, &mut self.active);
        self.private = !collect_events;
    }

    pub(super) fn record(
        &self,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        pair: &ContactPair,
    ) {
        let [Some(a), Some(b)] =
            [pair.collider1, pair.collider2].map(|c| decode_collider(colliders[c].user_data))
        else {
            return;
        };
        if a.entity == b.entity {
            return;
        }
        for probe in &self.active {
            let sign = if a.entity == probe.root.entity {
                1.0
            } else if b.entity == probe.root.entity {
                -1.0
            } else {
                continue;
            };
            let Some(root) = bodies.get(probe.handle) else {
                continue;
            };
            let up = *root.rotation() * Vector::Y;
            let mut load = probe.inward.lock().unwrap_or_else(|e| e.into_inner());
            for manifold in &pair.manifolds {
                let outward = sign * manifold.data.normal.dot(up);
                for contact in &manifold.data.solver_contacts {
                    let height = (contact.point - root.translation()).dot(up);
                    if height * outward <= 0.0 {
                        continue;
                    }
                    let Some(point) = manifold.points.get(contact.contact_id[0] as usize) else {
                        continue;
                    };
                    // The ordinary report includes the preceding solve's
                    // warm start. Count only what this solve applied.
                    let applied = (point.data.impulse - contact.warmstart_impulse).max(0.0);
                    load[usize::from(height < 0.0)] += f64::from(applied * outward.abs());
                }
            }
        }
    }
}
