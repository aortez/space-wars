//! Resolve four neighboring cells together. Cells and joints retain the
//! (x, y) order of Mesh::trace, including the order in which cracks spend work.
use super::*;
use wide::f32x4 as Four;

#[derive(Default, Clone, Copy)]
struct Cells {
    // Each row holds one component (x, y or spin) for four successive y values.
    u: [Four; 3],
    rate: [Four; 3],
    peak: Four,
}

fn above(a: Four, b: Four) -> Four {
    let [_, x, y, z] = a.to_array();
    Four::from_array([x, y, z, b.as_array()[0]])
}

fn below(a: Four, b: Four) -> Four {
    let [x, y, z, _] = b.to_array();
    Four::from_array([a.as_array()[3], x, y, z])
}

impl Cells {
    fn upper(self, next: Self) -> Self {
        Self {
            u: std::array::from_fn(|i| above(self.u[i], next.u[i])),
            rate: std::array::from_fn(|i| above(self.rate[i], next.rate[i])),
            peak: Four::ZERO,
        }
    }

    fn get(&self, lane: usize) -> Node {
        let read = |components: [Four; 3]| {
            let [x, y, spin] = components.map(|c| c.as_array()[lane]);
            Motion {
                v: Vec2::new(x, y),
                spin,
            }
        };
        Node {
            u: read(self.u),
            rate: read(self.rate),
        }
    }

    fn set(&mut self, lane: usize, node: Node) {
        for (components, m) in [(&mut self.u, node.u), (&mut self.rate, node.rate)] {
            for (row, value) in components.iter_mut().zip([m.v.x, m.v.y, m.spin]) {
                row.as_mut_array()[lane] = value;
            }
        }
    }
}

// An open joint cannot break again, but retains its axial stiffness in
// compression. A missing joint also has zero stiffness in every direction.
struct Faces {
    k: [Four; 3],
    price: Four,
}

impl Default for Faces {
    fn default() -> Self {
        Self {
            k: [Four::ZERO; 3],
            price: Four::splat(f32::INFINITY),
        }
    }
}

struct Response {
    axial: Four,
    shear: Four,
    bend: Four,
    sample: Four,
    energy: Four,
}

impl Faces {
    fn response<const UP: bool>(&self, a: Cells, b: Cells, step: Step) -> Response {
        let modes = |p: [Four; 3], q: [Four; 3]| {
            let dx = q[0] - p[0];
            let dy = q[1] - p[1];
            let (normal, tangent) = if UP { (dy, -dx) } else { (dx, dy) };
            [normal, tangent - step.h * (p[2] + q[2]), q[2] - p[2]]
        };
        let u = modes(a.u, b.u);
        let rate = modes(a.rate, b.rate);
        let [x, y, t] = u;
        let [kx, ky, kt] = self.k;
        let opening = x.fast_max(Four::ZERO);
        let closing = x.fast_min(Four::ZERO);
        // Preserve scalar rounding. Only the axial terms square first.
        let energy = 0.5 * (kx * (opening * opening) + ky * y * y + kt * t * t);
        let squeeze = 0.5 * kx * (closing * closing);
        let compression = self.price.simd_eq(f32::INFINITY) | squeeze.simd_gt(energy);
        let sample = compression.select(-squeeze, energy);
        let [axial, shear, bend] =
            std::array::from_fn(|i| self.k[i] * (u[i] + step.damping * rate[i]) * step.dt);
        Response {
            axial,
            shear,
            bend,
            sample,
            energy,
        }
    }

    // Record the load that caused a crack, then release the joint immediately.
    fn release(&self, r: &mut Response, extension: Four) {
        let open = self.price.simd_eq(f32::INFINITY);
        let closing = extension.simd_lt(0.0);
        let push = closing.select(r.axial.fast_min(Four::ZERO), Four::ZERO);
        r.axial = open.select(push, r.axial);
        r.shear = open.select(Four::ZERO, r.shear);
        r.bend = open.select(Four::ZERO, r.bend);
    }
}

#[derive(Clone, Copy, Default)]
struct Incoming {
    x: Four,
    y: Four,
    spin: Four,
    sample: Four,
}

#[derive(Default)]
struct Strip {
    right: usize,
    above: usize,
    has_open_h: bool,
    has_open_v: bool,
    joints: std::ops::Range<usize>,
    horizontal: Faces,
    vertical: Faces,
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub h: f32,
    pub damping: f32,
    pub dt: f32,
    pub mass: f32,
    pub inertia: f32,
}

pub(super) struct Wave {
    slots: Vec<(usize, usize)>,
    cells: Vec<Cells>,
    strips: Vec<Strip>,
    from_left: Vec<Incoming>,
}

impl Wave {
    pub fn new(coords: &[CellCoord], nodes: &[Node], links: &[Joint]) -> Self {
        // Allocate only occupied strips. Index zero supplies a harmless
        // neighbor where the shape ends. Gaps within a strip have no joints.
        let mut slots = Vec::with_capacity(coords.len());
        let mut cells = vec![Cells::default()];
        let mut previous = None;
        for (c, &node) in coords.iter().zip(nodes) {
            let key = (c.x, c.y / 4);
            if previous != Some(key) {
                cells.push(Cells::default());
                previous = Some(key);
            }
            let i = cells.len() - 1;
            let lane = (c.y % 4) as usize;
            cells[i].set(lane, node);
            slots.push((i, lane));
        }
        let mut strips: Vec<_> = (0..cells.len()).map(|_| Strip::default()).collect();
        for (id, link) in links.iter().enumerate() {
            let (i, lane) = slots[link.a];
            let strip = &mut strips[i];
            if strip.joints.is_empty() {
                strip.joints.start = id;
            }
            strip.joints.end = id + 1;
            let faces = if link.key.2 {
                if lane == 3 {
                    strip.above = slots[link.b].0;
                }
                &mut strip.vertical
            } else {
                strip.right = slots[link.b].0;
                &mut strip.horizontal
            };
            for (dest, k) in faces.k.iter_mut().zip(link.k) {
                dest.as_mut_array()[lane] = k;
            }
            if !link.broken {
                faces.price.as_mut_array()[lane] = link.face.price;
            } else if link.key.2 {
                strip.has_open_v = true;
            } else {
                strip.has_open_h = true;
            }
        }
        let from_left = vec![Incoming::default(); cells.len()];
        Self {
            slots,
            cells,
            strips,
            from_left,
        }
    }

    pub fn drift(&mut self, dt: f32) {
        for cells in &mut self.cells {
            for i in 0..3 {
                cells.u[i] += cells.rate[i] * dt;
            }
        }
    }

    pub fn get(&self, index: usize) -> Node {
        let (i, lane) = self.slots[index];
        self.cells[i].get(lane)
    }

    pub fn set(&mut self, index: usize, node: Node) {
        let (i, lane) = self.slots[index];
        self.cells[i].set(lane, node);
    }

    pub fn take_peak(&mut self, index: usize) -> f32 {
        let (i, lane) = self.slots[index];
        std::mem::take(&mut self.cells[i].peak.as_mut_array()[lane])
    }

    #[cfg(test)]
    pub fn transmit(
        &mut self,
        links: &[Joint],
        step: Step,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
    ) {
        self.transmit_step(links, step, ms, burst, open, false);
    }

    pub fn transmit_and_drift(
        &mut self,
        links: &[Joint],
        step: Step,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
        drift_next: bool,
    ) {
        self.transmit_step(links, step, ms, burst, open, drift_next);
    }

    fn transmit_step(
        &mut self,
        links: &[Joint],
        step: Step,
        ms: f32,
        burst: &mut Burst,
        open: &mut BTreeSet<Edge>,
        drift_next: bool,
    ) {
        let mut bottom = Incoming::default();
        let dt = Four::splat(step.dt);
        let mass = Four::splat(step.mass);
        let inertia = Four::splat(step.inertia);
        for (i, strip) in self.strips.iter_mut().enumerate().skip(1) {
            // Both neighbors are still at the start of this force pass.
            let a = self.cells[i];
            let b = self.cells[strip.right];
            let c = a.upper(self.cells[strip.above]);
            let mut right = strip.horizontal.response::<false>(a, b, step);
            let mut top = strip.vertical.response::<true>(a, c, step);
            if (right.energy.simd_ge(strip.horizontal.price)
                | top.energy.simd_ge(strip.vertical.price))
            .any()
            {
                // Several faces can compete for the same last bit of work.
                for link in &links[strip.joints.clone()] {
                    let lane = self.slots[link.a].1;
                    let (response, faces, has_open) = if link.key.2 {
                        (&top, &mut strip.vertical, &mut strip.has_open_v)
                    } else {
                        (&right, &mut strip.horizontal, &mut strip.has_open_h)
                    };
                    let energy = response.energy.as_array()[lane];
                    let price = &mut faces.price.as_mut_array()[lane];
                    if energy >= *price && burst.fracture + *price <= burst.work {
                        burst.fracture += *price;
                        burst.breaks.push(Split {
                            face: Face {
                                energy,
                                ..link.face
                            },
                            ms,
                        });
                        open.insert(link.key);
                        *price = f32::INFINITY;
                        *has_open = true;
                    }
                }
            }
            if strip.has_open_h {
                strip.horizontal.release(&mut right, b.u[0] - a.u[0]);
            }
            if strip.has_open_v {
                strip.vertical.release(&mut top, c.u[1] - a.u[1]);
            }

            // Scatter once per cell in original order (left, below, right,
            // above). Keep the first signed peak on a tie. The top lane can
            // carry a force to the next strip only if a joint crosses it.
            let left = self.from_left[i];
            let h = step.h;
            let next = Incoming {
                x: -top.shear,
                y: top.axial,
                spin: h * top.shear - top.bend,
                sample: top.sample,
            };
            let down = Incoming {
                x: below(bottom.x, next.x),
                y: below(bottom.y, next.y),
                spin: below(bottom.spin, next.spin),
                sample: below(bottom.sample, next.sample),
            };
            bottom = next;
            self.from_left[strip.right] = Incoming {
                x: right.axial,
                y: right.shear,
                spin: h * right.shear - right.bend,
                sample: right.sample,
            };
            let row = &mut self.cells[i];
            let mut peak = row.peak;
            let mut peak_abs = peak.abs();
            for sample in [left.sample, down.sample, right.sample, top.sample] {
                let s_abs = sample.abs();
                let gt = s_abs.simd_gt(peak_abs);
                peak = gt.select(sample, peak);
                peak_abs = gt.select(s_abs, peak_abs);
            }
            row.peak = peak;
            let x = Four::ZERO - left.x - down.x + right.axial - top.shear;
            let y = Four::ZERO - left.y - down.y + right.shear + top.axial;
            let spin =
                left.spin + down.spin + (h * right.shear + right.bend) + (h * top.shear + top.bend);
            row.rate[0] += x / mass;
            row.rate[1] += y / mass;
            row.rate[2] += spin / inertia;
            if drift_next {
                row.u[0] += row.rate[0] * dt;
                row.u[1] += row.rate[1] * dt;
                row.u[2] += row.rate[2] * dt;
            }
        }
    }
}
