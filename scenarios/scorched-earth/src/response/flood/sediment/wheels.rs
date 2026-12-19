//! Drag and entrainment in loose, saturated material. The rigid bed still
//! supplies hard contact. A wheel feels only the part intersecting wet soil.
use super::*;

/// Distance of tread travel through a fully buried patch per sample lifted.
const MIX_DISTANCE: f64 = 0.075;
/// Resistance at full immersion, per second, before implicit integration.
const RESISTANCE: f32 = 300.;

#[derive(Default, Clone, Serialize)]
pub(in super::super) struct Wheels {
    pub report: MudReport,
    travel: [[f64; 2]; 2],
}

/// Forces are summed wheel drag magnitudes per tank in kN. Lift counts
/// include repeated entrainment of a sample. Work is cumulative in kJ.
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MudReport {
    pub drag: [f32; 2],
    pub churned: [u64; 2],
    pub work: [f64; 2],
}

impl Sediment {
    // Each resting sample contributes its share of a half-metre cell.
    // Above the liquid the material is dry and outside the mud model.
    pub(in super::super) fn mud_depths(&self, pool: &Pool) -> [f64; N] {
        let mut soil = [0.; N];
        for g in &self.grains {
            if g.height == 0. {
                soil[g.column] += WIDTH / COUNT as f64 * (1. - 0.35 * g.compression);
            }
        }
        for (depth, c) in soil.iter_mut().zip(pool.columns()) {
            *depth = depth.min(c.volume / WIDTH);
        }
        soil
    }

    // A supported wheel squeezes pores in the resting layer. The mass,
    // grain positions and water inventory stay unchanged. Lift resets it.
    pub(in super::super) fn compact(&mut self, column: usize, impulse: f64) -> f64 {
        let mut lost_volume = 0.;
        let fraction = (impulse / (120. + impulse)).min(1.);
        for g in &mut self.grains {
            if g.column == column && g.height == 0. {
                let change = (1. - g.compression) * fraction;
                g.compression += change;
                lost_volume += change * WIDTH * WIDTH * 0.35 / COUNT as f64;
            }
        }
        lost_volume
    }

    pub(in super::super) fn stir(
        &mut self,
        physics: &mut PhysicsWorld,
        pool: &Pool,
        wheels: &mut Wheels,
        gear: &[engine_rapier::rover::RoverAssembly; 2],
        radius: f32,
    ) {
        let depths = self.mud_depths(pool);
        wheels.report.drag.fill(0.);
        for (tank, assembly) in gear.iter().enumerate() {
            for (i, &wheel) in assembly.bodies()[1..].iter().enumerate() {
                let m = physics.motion(wheel).unwrap();
                let travel = &mut wheels.travel[tank][i];
                let x = f64::from(m.position.x);
                let y = f64::from(m.position.y);
                let r = f64::from(radius);
                let mut area = 0.;
                // Integrate vertical overlap across the actual circular tread.
                // No response in clear water, over a dry deposit or in flight.
                const SLICES: usize = 32;
                let dx = 2. * r / SLICES as f64;
                for j in 0..SLICES {
                    let offset = (j as f64 + 0.5) * dx - r;
                    let column = ((x + offset - pool.spec().left) / WIDTH).floor() as isize;
                    let Some(&depth) = depths.get(column as usize) else {
                        continue;
                    };
                    if depth == 0. {
                        continue;
                    }
                    let bed = pool.spec().bed[column as usize];
                    let half = (r * r - offset * offset).sqrt();
                    area += dx * ((y + half).min(bed + depth) - (y - half).max(bed)).max(0.);
                }
                if area == 0. {
                    *travel = 0.;
                    continue;
                }
                let fraction = (area / (std::f64::consts::PI * r * r)).min(1.);
                let rate = RESISTANCE * fraction as f32;
                let damping = rate / (1. + rate * DT);
                let mass = physics.body_mass(wheel).unwrap();
                let inertia = physics.dynamic_body_inertia(wheel).unwrap();
                let force = m.linear_velocity * (-mass * damping);
                let torque = -m.angular_velocity * inertia * damping;
                physics.apply_force(wheel, force, true);
                physics.apply_torque(wheel, torque, true);
                wheels.report.drag[tank] += force.length();
                let power = -(force.dot(m.linear_velocity) + torque * m.angular_velocity);
                // The isolated damping impulse removes this much kinetic
                // energy, bounded by the pre-step kinetic energy of the wheel.
                wheels.report.work[tank] += f64::from(power * (1. - 0.5 * damping * DT)) * STEP;

                // Travel past soil, including spin in place. Ignore constraint
                // jitter. A buried, braked wheel cannot pump mud forever.
                let speed = m
                    .linear_velocity
                    .x
                    .abs()
                    .max(m.angular_velocity.abs() * radius);
                if speed < 0.15 {
                    continue;
                }
                *travel += STEP * f64::from(speed) * fraction;
                while *travel >= MIX_DISTANCE {
                    *travel -= MIX_DISTANCE;
                    let Some(g) = self
                        .grains
                        .iter_mut()
                        .filter(|g| {
                            if g.height != 0. || depths[g.column] == 0. {
                                return false;
                            }
                            let bed = pool.spec().bed[g.column];
                            let dy = y - y.clamp(bed, bed + depths[g.column]);
                            (g.x() - x).powi(2) + dy * dy < r * r
                        })
                        .min_by(|a, b| (a.x() - x).abs().total_cmp(&(b.x() - x).abs()))
                    else {
                        *travel = 0.;
                        break;
                    };
                    let liquid = pool.columns().nth(g.column).unwrap().volume / WIDTH;
                    g.height = (liquid * g.mixing_height).min(r * f64::from(speed).min(2.));
                    g.quiet = 0.;
                    g.compression = 0.;
                    if g.landed {
                        self.totals.lifted_again += 1;
                        g.landed = false;
                    }
                    wheels.report.churned[tank] += 1;
                }
            }
        }
    }
}
