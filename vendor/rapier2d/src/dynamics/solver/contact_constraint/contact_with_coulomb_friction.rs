use super::{ContactConstraintNormalPart, ContactConstraintTangentPart};
use crate::dynamics::integration_parameters::BLOCK_SOLVER_ENABLED;
use crate::dynamics::solver::solver_body::SolverBodies;
use crate::dynamics::{IntegrationParameters, MultibodyJointSet, RigidBodySet};
use crate::geometry::{ContactManifold, ContactManifoldIndex, SimdSolverContact};
use crate::math::{DIM, MAX_MANIFOLD_POINTS, Real, SIMD_WIDTH, SimdReal};
#[cfg(not(feature = "simd-is-enabled"))]
use crate::utils::ComponentMul;
#[cfg(feature = "dim2")]
use crate::utils::OrthonormalBasis;
use crate::utils::{self, AngularInertiaOps, CrossProduct, DotProduct, ScalarType};
use num::Zero;
use parry::utils::SdpMatrix2;
use simba::simd::{SimdPartialOrd, SimdValue};

#[derive(Copy, Clone, Debug)]
pub struct CoulombContactPointInfos<N: ScalarType> {
    pub tangent_vel: N::Vector, // PERF: could be one float less, be shared by both contact point infos?
    pub normal_vel: N,
    pub local_p1: N::Vector,
    pub local_p2: N::Vector,
    pub dist: N,
}

impl<N: ScalarType> Default for CoulombContactPointInfos<N> {
    fn default() -> Self {
        Self {
            tangent_vel: Default::default(),
            normal_vel: N::zero(),
            local_p1: Default::default(),
            local_p2: Default::default(),
            dist: N::zero(),
        }
    }
}

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[derive(Copy, Clone)]
pub(crate) struct CoulombUpdateParams {
    pub cfm_factor: Real,
    pub inv_dt: Real,
    pub allowed_lin_err: Real,
    pub erp_inv_dt: Real,
    pub max_corrective_velocity: Real,
    pub neg_max_corrective_velocity: Real,
    pub clamp_nonpos: bool,
    pub warmstart_coeff: Real,
    pub solved_dt: Real,
    pub accumulate_impulse: bool,
}

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
impl CoulombUpdateParams {
    #[inline]
    pub fn new(params: &IntegrationParameters, solved_dt: Real, accumulate_impulse: bool) -> Self {
        let max_corrective_velocity = params.max_corrective_velocity();
        let neg_max_corrective_velocity = -max_corrective_velocity;
        Self {
            cfm_factor: params.contact_softness.cfm_factor(params.dt),
            inv_dt: params.inv_dt(),
            allowed_lin_err: params.allowed_linear_error(),
            erp_inv_dt: params.contact_softness.erp_inv_dt(params.dt),
            max_corrective_velocity,
            neg_max_corrective_velocity,
            clamp_nonpos: neg_max_corrective_velocity <= 0.0,
            warmstart_coeff: params.warmstart_coefficient,
            solved_dt,
            accumulate_impulse,
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct ContactWithCoulombFrictionBuilder {
    infos: [CoulombContactPointInfos<SimdReal>; MAX_MANIFOLD_POINTS],
}

impl ContactWithCoulombFrictionBuilder {
    pub fn generate(
        manifold_id: [ContactManifoldIndex; SIMD_WIDTH],
        manifolds: [&ContactManifold; SIMD_WIDTH],
        bodies: &RigidBodySet,
        solver_bodies: &SolverBodies,
        out_builder: &mut ContactWithCoulombFrictionBuilder,
        out_constraint: &mut ContactWithCoulombFriction<SimdReal>,
    ) {
        // TODO: could we avoid having to fetch the ids here? It’s the only thing we
        //       read from the original rigid-bodies.
        let ids1: [u32; SIMD_WIDTH] = array![|ii| if manifolds[ii].data.relative_dominance <= 0
            && manifold_id[ii] != usize::MAX
        {
            let handle = manifolds[ii].data.rigid_body1.unwrap(); // Can unwrap thanks to the dominance check.
            bodies[handle].ids.active_set_id as u32
        } else {
            u32::MAX
        }];
        let ids2: [u32; SIMD_WIDTH] = array![|ii| if manifolds[ii].data.relative_dominance >= 0
            && manifold_id[ii] != usize::MAX
        {
            let handle = manifolds[ii].data.rigid_body2.unwrap(); // Can unwrap thanks to the dominance check.
            bodies[handle].ids.active_set_id as u32
        } else {
            u32::MAX
        }];

        let vels1 = solver_bodies.gather_vels(ids1);
        let poses1 = solver_bodies.gather_poses(ids1);
        let vels2 = solver_bodies.gather_vels(ids2);
        let poses2 = solver_bodies.gather_poses(ids2);

        let world_com1 = poses1.translation;
        let world_com2 = poses2.translation;

        // TODO PERF: implement SIMD gather
        #[cfg(feature = "simd-is-enabled")]
        let force_dir1 =
            -<SimdReal as ScalarType>::Vector::from(gather![|ii| manifolds[ii].data.normal.into()]);
        #[cfg(not(feature = "simd-is-enabled"))]
        let force_dir1 = -manifolds[0].data.normal;

        let num_active_contacts = manifolds[0].data.num_active_contacts();

        #[cfg(feature = "dim2")]
        let tangents1 = force_dir1.orthonormal_basis();
        #[cfg(feature = "dim3")]
        let tangents1 = super::compute_tangent_contact_directions::<SimdReal>(
            &force_dir1,
            &vels1.linear,
            &vels2.linear,
        );

        let manifold_points =
            array![|ii| &manifolds[ii].data.solver_contacts[..num_active_contacts]];
        let num_points = manifold_points[0].len().min(MAX_MANIFOLD_POINTS);

        out_constraint.dir1 = force_dir1;
        out_constraint.im1 = poses1.im;
        out_constraint.im2 = poses2.im;
        out_constraint.solver_vel1 = ids1;
        out_constraint.solver_vel2 = ids2;
        out_constraint.manifold_id = manifold_id;
        out_constraint.num_contacts = num_points as u8;
        #[cfg(feature = "dim3")]
        {
            out_constraint.tangent1 = tangents1[0];
        }

        for k in 0..num_points {
            // SAFETY: we already know that the `manifold_points` has `num_points` elements
            //         so `k` isn’t out of bounds.
            let solver_contact =
                unsafe { SimdSolverContact::gather_unchecked(&manifold_points, k) };

            let is_bouncy = solver_contact.is_bouncy();

            let dp1 = solver_contact.point - world_com1;
            let dp2 = solver_contact.point - world_com2;

            let vel1 = vels1.linear + vels1.angular.gcross(dp1);
            let vel2 = vels2.linear + vels2.angular.gcross(dp2);

            out_constraint.limit = solver_contact.friction;
            out_constraint.manifold_contact_id[k] = solver_contact.contact_id.map(|id| id as u8);

            // Normal part.
            let normal_rhs_wo_bias;
            {
                let torque_dir1 = dp1.gcross(force_dir1);
                let torque_dir2 = dp2.gcross(-force_dir1);
                let ii_torque_dir1 = poses1.ii.transform_vector(torque_dir1);
                let ii_torque_dir2 = poses2.ii.transform_vector(torque_dir2);

                let imsum = poses1.im + poses2.im;
                let projected_mass = utils::simd_inv(
                    force_dir1.gdot(imsum.component_mul(&force_dir1))
                        + ii_torque_dir1.gdot(torque_dir1)
                        + ii_torque_dir2.gdot(torque_dir2),
                );

                let projected_velocity = (vel1 - vel2).gdot(force_dir1);
                normal_rhs_wo_bias = is_bouncy * solver_contact.restitution * projected_velocity;

                out_constraint.normal_part[k].torque_dir1 = torque_dir1;
                out_constraint.normal_part[k].torque_dir2 = torque_dir2;
                out_constraint.normal_part[k].ii_torque_dir1 = ii_torque_dir1;
                out_constraint.normal_part[k].ii_torque_dir2 = ii_torque_dir2;
                out_constraint.normal_part[k].impulse = solver_contact.warmstart_impulse;
                out_constraint.normal_part[k].r = projected_mass;
            }

            // tangent parts.
            out_constraint.tangent_part[k].impulse = solver_contact.warmstart_tangent_impulse;

            for j in 0..DIM - 1 {
                let torque_dir1 = dp1.gcross(tangents1[j]);
                let torque_dir2 = dp2.gcross(-tangents1[j]);
                let ii_torque_dir1 = poses1.ii.transform_vector(torque_dir1);
                let ii_torque_dir2 = poses2.ii.transform_vector(torque_dir2);

                let imsum = poses1.im + poses2.im;

                let r = tangents1[j].gdot(imsum.component_mul(&tangents1[j]))
                    + ii_torque_dir1.gdot(torque_dir1)
                    + ii_torque_dir2.gdot(torque_dir2);
                let rhs_wo_bias = solver_contact.tangent_velocity.gdot(tangents1[j]);

                out_constraint.tangent_part[k].torque_dir1[j] = torque_dir1;
                out_constraint.tangent_part[k].torque_dir2[j] = torque_dir2;
                out_constraint.tangent_part[k].ii_torque_dir1[j] = ii_torque_dir1;
                out_constraint.tangent_part[k].ii_torque_dir2[j] = ii_torque_dir2;
                out_constraint.tangent_part[k].rhs_wo_bias[j] = rhs_wo_bias;
                out_constraint.tangent_part[k].rhs[j] = rhs_wo_bias;
                out_constraint.tangent_part[k].r[j] = if cfg!(feature = "dim2") {
                    utils::simd_inv(r)
                } else {
                    r
                };
            }

            #[cfg(feature = "dim3")]
            {
                // TODO PERF: we already applied the inverse inertia to the torque
                //            dire before. Could we reuse the value instead of retransforming?
                out_constraint.tangent_part[k].r[2] = SimdReal::splat(2.0)
                    * (out_constraint.tangent_part[k].ii_torque_dir1[0]
                        .gdot(out_constraint.tangent_part[k].torque_dir1[1])
                        + out_constraint.tangent_part[k].ii_torque_dir2[0]
                            .gdot(out_constraint.tangent_part[k].torque_dir2[1]));
            }

            // Builder.
            out_builder.infos[k].local_p1 = poses1.inverse_transform_point(solver_contact.point);
            out_builder.infos[k].local_p2 = poses2.inverse_transform_point(solver_contact.point);
            out_builder.infos[k].tangent_vel = solver_contact.tangent_velocity;
            out_builder.infos[k].dist = solver_contact.dist;
            out_builder.infos[k].normal_vel = normal_rhs_wo_bias;
        }

        if BLOCK_SOLVER_ENABLED {
            // Coupling between consecutive pairs.
            for k in 0..num_points / 2 {
                let k0 = k * 2;
                let k1 = k * 2 + 1;

                let imsum = poses1.im + poses2.im;
                let r0 = out_constraint.normal_part[k0].r;
                let r1 = out_constraint.normal_part[k1].r;

                let mut r_mat = SdpMatrix2::zero();

                // TODO PERF: we already applied the inverse inertia to the torque
                //            dire before. Could we reuse the value instead of retransforming?
                r_mat.m12 = force_dir1.gdot(imsum.component_mul(&force_dir1))
                    + out_constraint.normal_part[k0]
                        .ii_torque_dir1
                        .gdot(out_constraint.normal_part[k1].torque_dir1)
                    + out_constraint.normal_part[k0]
                        .ii_torque_dir2
                        .gdot(out_constraint.normal_part[k1].torque_dir2);
                r_mat.m11 = utils::simd_inv(r0);
                r_mat.m22 = utils::simd_inv(r1);

                let (inv, det) = {
                    let _disable_fe_except =
                            crate::utils::DisableFloatingPointExceptionsFlags::
                            disable_floating_point_exceptions();
                    r_mat.inverse_and_get_determinant_unchecked()
                };
                let is_invertible = det.simd_gt(SimdReal::zero());

                // If inversion failed, the contacts are redundant.
                // Ignore the one with the smallest depth (it is too late to
                // have the constraint removed from the constraint set, so just
                // set the mass (r) matrix elements to 0.
                out_constraint.normal_part[k0].r_mat_elts = [
                    inv.m11.select(is_invertible, r0),
                    inv.m22.select(is_invertible, SimdReal::zero()),
                ];
                out_constraint.normal_part[k1].r_mat_elts = [
                    inv.m12.select(is_invertible, SimdReal::zero()),
                    r_mat.m12.select(is_invertible, SimdReal::zero()),
                ];
            }
        }
    }

    #[allow(dead_code)]
    pub fn update(
        &self,
        params: &IntegrationParameters,
        solved_dt: Real,
        accumulate_impulse: bool,
        bodies: &SolverBodies,
        _multibodies: &MultibodyJointSet,
        constraint: &mut ContactWithCoulombFriction<SimdReal>,
    ) {
        let cfm_factor = SimdReal::splat(params.contact_softness.cfm_factor(params.dt));
        let inv_dt = SimdReal::splat(params.inv_dt());
        let allowed_lin_err = SimdReal::splat(params.allowed_linear_error());
        let erp_inv_dt = SimdReal::splat(params.contact_softness.erp_inv_dt(params.dt));
        let max_corrective_velocity = SimdReal::splat(params.max_corrective_velocity());
        let warmstart_coeff = SimdReal::splat(params.warmstart_coefficient);

        let poses1 = bodies.gather_poses(constraint.solver_vel1);
        let poses2 = bodies.gather_poses(constraint.solver_vel2);
        let all_infos = &self.infos[..constraint.num_contacts as usize];
        let normal_parts = &mut constraint.normal_part[..constraint.num_contacts as usize];
        let tangent_parts = &mut constraint.tangent_part[..constraint.num_contacts as usize];

        #[cfg(feature = "dim2")]
        let tangents1 = constraint.dir1.orthonormal_basis();
        #[cfg(feature = "dim3")]
        let tangents1 = [
            constraint.tangent1,
            constraint.dir1.gcross(constraint.tangent1),
        ];

        let solved_dt = SimdReal::splat(solved_dt);

        for ((info, normal_part), tangent_part) in all_infos
            .iter()
            .zip(normal_parts.iter_mut())
            .zip(tangent_parts.iter_mut())
        {
            // NOTE: the tangent velocity is equivalent to an additional movement of the first body’s surface.
            let p1 = poses1.transform_point(info.local_p1) + info.tangent_vel * solved_dt;
            let p2 = poses2.transform_point(info.local_p2);
            let dist = info.dist + (p1 - p2).gdot(constraint.dir1);

            // Normal part.
            {
                let rhs_wo_bias = info.normal_vel + dist.simd_max(SimdReal::zero()) * inv_dt;
                let rhs_bias = ((dist + allowed_lin_err) * erp_inv_dt)
                    .simd_clamp(-max_corrective_velocity, SimdReal::zero());
                let new_rhs = rhs_wo_bias + rhs_bias;

                normal_part.rhs_wo_bias = rhs_wo_bias;
                normal_part.rhs = new_rhs;
                if accumulate_impulse {
                    normal_part.impulse_accumulator += normal_part.impulse;
                }
                normal_part.impulse *= warmstart_coeff;
            }

            // tangent parts.
            {
                if accumulate_impulse {
                    tangent_part.impulse_accumulator += tangent_part.impulse;
                }
                tangent_part.impulse *= warmstart_coeff;

                for j in 0..DIM - 1 {
                    let bias = (p1 - p2).gdot(tangents1[j]) * inv_dt;
                    tangent_part.rhs[j] = tangent_part.rhs_wo_bias[j] + bias;
                }
            }
        }

        constraint.cfm_factor = cfm_factor;
    }

    #[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
    #[inline(never)]
    pub fn update_2d_scalar(
        &self,
        p: &CoulombUpdateParams,
        poses: &[crate::dynamics::solver::solver_body::SolverPose<Real>],
        constraint: &mut ContactWithCoulombFriction<Real>,
    ) {
        let i1 = constraint.solver_vel1[0] as usize;
        let i2 = constraint.solver_vel2[0] as usize;
        let pose1 = poses.get(i1);
        let pose2 = poses.get(i2);
        let dir1 = constraint.dir1;
        let tang1 = dir1.orthonormal_vector();
        let n = constraint.num_contacts as usize;

        for k in 0..n {
            let info = &self.infos[k];
            let normal_part = &mut constraint.normal_part[k];
            let tangent_part = &mut constraint.tangent_part[k];

            let base_p1 = match pose1 {
                Some(pose) => pose.transform_point(info.local_p1),
                None => info.local_p1,
            };
            let p1 = if info.tangent_vel != Default::default() {
                base_p1 + info.tangent_vel * p.solved_dt
            } else {
                base_p1
            };
            let p2 = match pose2 {
                Some(pose) => pose.transform_point(info.local_p2),
                None => info.local_p2,
            };
            let dp = p1 - p2;
            let dist = info.dist + dp.gdot(dir1);

            let rhs_wo_bias = info.normal_vel + dist.max(0.0) * p.inv_dt;
            let rhs_bias =
                ((dist + p.allowed_lin_err) * p.erp_inv_dt).clamp(-p.max_corrective_velocity, 0.0);
            normal_part.rhs_wo_bias = rhs_wo_bias;
            normal_part.rhs = rhs_wo_bias + rhs_bias;
            if p.accumulate_impulse {
                normal_part.impulse_accumulator += normal_part.impulse;
            }
            normal_part.impulse *= p.warmstart_coeff;

            if p.accumulate_impulse {
                tangent_part.impulse_accumulator += tangent_part.impulse;
            }
            tangent_part.impulse *= p.warmstart_coeff;
            let bias = dp.gdot(tang1) * p.inv_dt;
            tangent_part.rhs[0] = tangent_part.rhs_wo_bias[0] + bias;
        }

        constraint.cfm_factor = p.cfm_factor;
    }
}

#[derive(Copy, Clone, Debug)]
#[repr(C)]
pub(crate) struct ContactWithCoulombFriction<N: ScalarType> {
    pub dir1: N::Vector, // Non-penetration force direction for the first body.
    pub im1: N::Vector,
    pub im2: N::Vector,
    pub cfm_factor: N,
    pub limit: N,

    #[cfg(feature = "dim3")]
    pub tangent1: N::Vector, // One of the friction force directions.
    pub normal_part: [ContactConstraintNormalPart<N>; MAX_MANIFOLD_POINTS],
    pub tangent_part: [ContactConstraintTangentPart<N>; MAX_MANIFOLD_POINTS],
    pub solver_vel1: [u32; SIMD_WIDTH],
    pub solver_vel2: [u32; SIMD_WIDTH],
    pub manifold_id: [ContactManifoldIndex; SIMD_WIDTH],
    pub num_contacts: u8,
    pub manifold_contact_id: [[u8; SIMD_WIDTH]; MAX_MANIFOLD_POINTS],
}

impl ContactWithCoulombFriction<SimdReal> {
    #[allow(dead_code)]
    pub fn warmstart(&mut self, bodies: &mut SolverBodies) {
        let mut solver_vel1 = bodies.gather_vels(self.solver_vel1);
        let mut solver_vel2 = bodies.gather_vels(self.solver_vel2);

        let normal_parts = &mut self.normal_part[..self.num_contacts as usize];
        let tangent_parts = &mut self.tangent_part[..self.num_contacts as usize];

        /*
         * Warmstart restitution.
         */
        for normal_part in normal_parts.iter_mut() {
            normal_part.warmstart(
                &self.dir1,
                &self.im1,
                &self.im2,
                &mut solver_vel1,
                &mut solver_vel2,
            );
        }

        /*
         * Warmstart friction.
         */
        #[cfg(feature = "dim3")]
        let tangents1 = [&self.tangent1, &self.dir1.gcross(self.tangent1)];
        #[cfg(feature = "dim2")]
        let tangents1 = [&self.dir1.orthonormal_vector()];

        for tangent_part in tangent_parts.iter_mut() {
            tangent_part.warmstart(
                tangents1,
                &self.im1,
                &self.im2,
                &mut solver_vel1,
                &mut solver_vel2,
            );
        }

        bodies.scatter_vels(self.solver_vel1, solver_vel1);
        bodies.scatter_vels(self.solver_vel2, solver_vel2);
    }

    pub fn solve(
        &mut self,
        bodies: &mut SolverBodies,
        solve_restitution: bool,
        solve_friction: bool,
    ) {
        let mut solver_vel1 = bodies.gather_vels(self.solver_vel1);
        let mut solver_vel2 = bodies.gather_vels(self.solver_vel2);

        let normal_parts = &mut self.normal_part[..self.num_contacts as usize];
        let tangent_parts = &mut self.tangent_part[..self.num_contacts as usize];

        /*
         * Solve restitution.
         */
        if solve_restitution {
            if BLOCK_SOLVER_ENABLED {
                for normal_part in normal_parts.chunks_exact_mut(2) {
                    let [normal_part_a, normal_part_b] = normal_part else {
                        unreachable!()
                    };

                    ContactConstraintNormalPart::solve_pair(
                        normal_part_a,
                        normal_part_b,
                        self.cfm_factor,
                        &self.dir1,
                        &self.im1,
                        &self.im2,
                        &mut solver_vel1,
                        &mut solver_vel2,
                    );
                }

                // There is one constraint left to solve if there isn’t an even number.
                if normal_parts.len() % 2 == 1 {
                    let normal_part = normal_parts.last_mut().unwrap();
                    normal_part.solve(
                        self.cfm_factor,
                        &self.dir1,
                        &self.im1,
                        &self.im2,
                        &mut solver_vel1,
                        &mut solver_vel2,
                    );
                }
            } else {
                for normal_part in normal_parts.iter_mut() {
                    normal_part.solve(
                        self.cfm_factor,
                        &self.dir1,
                        &self.im1,
                        &self.im2,
                        &mut solver_vel1,
                        &mut solver_vel2,
                    );
                }
            }
        }

        /*
         * Solve friction.
         */
        if solve_friction {
            #[cfg(feature = "dim3")]
            let tangents1 = [&self.tangent1, &self.dir1.gcross(self.tangent1)];
            #[cfg(feature = "dim2")]
            let tangents1 = [&self.dir1.orthonormal_vector()];

            for (tangent_part, normal_part) in tangent_parts.iter_mut().zip(normal_parts.iter()) {
                let limit = self.limit * normal_part.impulse;
                tangent_part.solve(
                    tangents1,
                    &self.im1,
                    &self.im2,
                    limit,
                    &mut solver_vel1,
                    &mut solver_vel2,
                );
            }
        }

        bodies.scatter_vels(self.solver_vel1, solver_vel1);
        bodies.scatter_vels(self.solver_vel2, solver_vel2);
    }

    pub fn writeback_impulses(&self, manifolds_all: &mut [&mut ContactManifold]) {
        for k in 0..self.num_contacts as usize {
            #[cfg(not(feature = "simd-is-enabled"))]
            let warmstart_impulses: [_; SIMD_WIDTH] = [self.normal_part[k].impulse];
            #[cfg(feature = "simd-is-enabled")]
            let warmstart_impulses: [_; SIMD_WIDTH] = self.normal_part[k].impulse.into();
            let warmstart_tangent_impulses = self.tangent_part[k].impulse;
            #[cfg(not(feature = "simd-is-enabled"))]
            let impulses: [_; SIMD_WIDTH] = [self.normal_part[k].total_impulse()];
            #[cfg(feature = "simd-is-enabled")]
            let impulses: [_; SIMD_WIDTH] = self.normal_part[k].total_impulse().into();
            let tangent_impulses = self.tangent_part[k].total_impulse();

            for ii in 0..SIMD_WIDTH {
                if self.manifold_id[ii] != usize::MAX {
                    let manifold = &mut manifolds_all[self.manifold_id[ii]];
                    let contact_id = self.manifold_contact_id[k][ii];
                    let active_contact = &mut manifold.points[contact_id as usize];
                    active_contact.data.warmstart_impulse = warmstart_impulses[ii];
                    active_contact.data.warmstart_tangent_impulse =
                        warmstart_tangent_impulses.extract(ii);
                    active_contact.data.impulse = impulses[ii];
                    active_contact.data.tangent_impulse = tangent_impulses.extract(ii);
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn remove_cfm_and_bias_from_rhs(&mut self) {
        self.cfm_factor = SimdReal::splat(1.0);
        for elt in &mut self.normal_part {
            elt.rhs = elt.rhs_wo_bias;
        }
        for elt in &mut self.tangent_part {
            elt.rhs = elt.rhs_wo_bias;
        }
    }

    #[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
    #[inline(never)]
    pub fn warmstart_2d_scalar(&mut self, vels: &mut [crate::dynamics::solver::SolverVel<Real>]) {
        let i1 = self.solver_vel1[0] as usize;
        let i2 = self.solver_vel2[0] as usize;
        let len = vels.len();
        let has1 = i1 < len;
        let has2 = i2 < len;
        let dir1 = self.dir1;
        let tang1 = dir1.orthonormal_vector();
        let n = self.num_contacts as usize;

        if has1 && has2 {
            let mut sv1 = vels[i1];
            let mut sv2 = vels[i2];
            let dir1_im1 = dir1.component_mul(&self.im1);
            let dir1_im2 = dir1.component_mul(&self.im2);
            let tang1_im1 = tang1.component_mul(&self.im1);
            let tang1_im2 = tang1.component_mul(&self.im2);
            for k in 0..n {
                let np = &self.normal_part[k];
                let imp = np.impulse;
                sv1.linear += dir1_im1 * imp;
                sv1.angular += np.ii_torque_dir1 * imp;
                sv2.linear += dir1_im2 * -imp;
                sv2.angular += np.ii_torque_dir2 * imp;
            }
            for k in 0..n {
                let tp = &self.tangent_part[k];
                let imp = tp.impulse[0];
                sv1.linear += tang1_im1 * imp;
                sv1.angular += tp.ii_torque_dir1[0] * imp;
                sv2.linear += tang1_im2 * -imp;
                sv2.angular += tp.ii_torque_dir2[0] * imp;
            }
            vels[i1] = sv1;
            vels[i2] = sv2;
        } else if has1 {
            let mut sv1 = vels[i1];
            let dir1_im1 = dir1.component_mul(&self.im1);
            let tang1_im1 = tang1.component_mul(&self.im1);
            for k in 0..n {
                let np = &self.normal_part[k];
                let imp = np.impulse;
                sv1.linear += dir1_im1 * imp;
                sv1.angular += np.ii_torque_dir1 * imp;
            }
            for k in 0..n {
                let tp = &self.tangent_part[k];
                let imp = tp.impulse[0];
                sv1.linear += tang1_im1 * imp;
                sv1.angular += tp.ii_torque_dir1[0] * imp;
            }
            vels[i1] = sv1;
        } else if has2 {
            let mut sv2 = vels[i2];
            let dir1_im2 = dir1.component_mul(&self.im2);
            let tang1_im2 = tang1.component_mul(&self.im2);
            for k in 0..n {
                let np = &self.normal_part[k];
                let imp = np.impulse;
                sv2.linear += dir1_im2 * -imp;
                sv2.angular += np.ii_torque_dir2 * imp;
            }
            for k in 0..n {
                let tp = &self.tangent_part[k];
                let imp = tp.impulse[0];
                sv2.linear += tang1_im2 * -imp;
                sv2.angular += tp.ii_torque_dir2[0] * imp;
            }
            vels[i2] = sv2;
        }
    }

    #[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
    #[inline(never)]
    pub fn solve_2d_scalar<const REMOVE_BIAS: bool>(
        &mut self,
        vels: &mut [crate::dynamics::solver::SolverVel<Real>],
    ) {
        let n = self.num_contacts as usize;
        let i1 = self.solver_vel1[0] as usize;
        let i2 = self.solver_vel2[0] as usize;
        let len = vels.len();
        let has1 = i1 < len;
        let has2 = i2 < len;
        let dir1 = self.dir1;
        let tang1 = dir1.orthonormal_vector();
        let cfm_factor = if REMOVE_BIAS { 1.0 } else { self.cfm_factor };
        let friction = self.limit;

        if n == 1 {
            let np = &mut self.normal_part[0];
            let tp = &mut self.tangent_part[0];
            let n_rhs = if REMOVE_BIAS { np.rhs_wo_bias } else { np.rhs };
            let t_rhs = if REMOVE_BIAS {
                tp.rhs_wo_bias[0]
            } else {
                tp.rhs[0]
            };
            if has1 && has2 {
                // SAFETY: `has1` and `has2` verified `i1 < len` and `i2 < len`.
                let mut sv1 = unsafe { *vels.get_unchecked(i1) };
                let mut sv2 = unsafe { *vels.get_unchecked(i2) };
                let dvel = dir1.gdot(sv1.linear) + np.torque_dir1 * sv1.angular
                    - dir1.gdot(sv2.linear)
                    + np.torque_dir2 * sv2.angular
                    + n_rhs;
                let new_impulse = cfm_factor * (np.impulse - np.r * dvel).max(0.0);
                let dlambda = new_impulse - np.impulse;
                np.impulse = new_impulse;
                sv1.linear += dir1.component_mul(&self.im1) * dlambda;
                sv1.angular += np.ii_torque_dir1 * dlambda;
                sv2.linear += dir1.component_mul(&self.im2) * -dlambda;
                sv2.angular += np.ii_torque_dir2 * dlambda;

                let limit = friction * new_impulse;
                let tdvel = tang1.gdot(sv1.linear) + tp.torque_dir1[0] * sv1.angular
                    - tang1.gdot(sv2.linear)
                    + tp.torque_dir2[0] * sv2.angular
                    + t_rhs;
                let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                let tdlambda = new_timp - tp.impulse[0];
                tp.impulse[0] = new_timp;
                sv1.linear += tang1.component_mul(&self.im1) * tdlambda;
                sv1.angular += tp.ii_torque_dir1[0] * tdlambda;
                sv2.linear += tang1.component_mul(&self.im2) * -tdlambda;
                sv2.angular += tp.ii_torque_dir2[0] * tdlambda;

                unsafe {
                    *vels.get_unchecked_mut(i1) = sv1;
                    *vels.get_unchecked_mut(i2) = sv2;
                }
                return;
            } else if has1 {
                let mut sv1 = unsafe { *vels.get_unchecked(i1) };
                let dvel = dir1.gdot(sv1.linear) + np.torque_dir1 * sv1.angular + n_rhs;
                let new_impulse = cfm_factor * (np.impulse - np.r * dvel).max(0.0);
                let dlambda = new_impulse - np.impulse;
                np.impulse = new_impulse;
                sv1.linear += dir1.component_mul(&self.im1) * dlambda;
                sv1.angular += np.ii_torque_dir1 * dlambda;

                let limit = friction * new_impulse;
                let tdvel = tang1.gdot(sv1.linear) + tp.torque_dir1[0] * sv1.angular + t_rhs;
                let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                let tdlambda = new_timp - tp.impulse[0];
                tp.impulse[0] = new_timp;
                sv1.linear += tang1.component_mul(&self.im1) * tdlambda;
                sv1.angular += tp.ii_torque_dir1[0] * tdlambda;

                unsafe {
                    *vels.get_unchecked_mut(i1) = sv1;
                }
                return;
            } else if has2 {
                let mut sv2 = unsafe { *vels.get_unchecked(i2) };
                let dvel = -dir1.gdot(sv2.linear) + np.torque_dir2 * sv2.angular + n_rhs;
                let new_impulse = cfm_factor * (np.impulse - np.r * dvel).max(0.0);
                let dlambda = new_impulse - np.impulse;
                np.impulse = new_impulse;
                sv2.linear += dir1.component_mul(&self.im2) * -dlambda;
                sv2.angular += np.ii_torque_dir2 * dlambda;

                let limit = friction * new_impulse;
                let tdvel = -tang1.gdot(sv2.linear) + tp.torque_dir2[0] * sv2.angular + t_rhs;
                let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                let tdlambda = new_timp - tp.impulse[0];
                tp.impulse[0] = new_timp;
                sv2.linear += tang1.component_mul(&self.im2) * -tdlambda;
                sv2.angular += tp.ii_torque_dir2[0] * tdlambda;

                unsafe {
                    *vels.get_unchecked_mut(i2) = sv2;
                }
                return;
            }
        } else if n == 2 && BLOCK_SOLVER_ENABLED {
            let [np_a, np_b] = &mut self.normal_part[..2] else {
                unreachable!()
            };
            let [tp_a, tp_b] = &mut self.tangent_part[..2] else {
                unreachable!()
            };
            let n_rhs_a = if REMOVE_BIAS {
                np_a.rhs_wo_bias
            } else {
                np_a.rhs
            };
            let n_rhs_b = if REMOVE_BIAS {
                np_b.rhs_wo_bias
            } else {
                np_b.rhs
            };
            if has1 && has2 {
                let mut sv1 = unsafe { *vels.get_unchecked(i1) };
                let mut sv2 = unsafe { *vels.get_unchecked(i2) };
                let dir1_im1 = dir1.component_mul(&self.im1);
                let dir1_im2 = dir1.component_mul(&self.im2);
                let tang1_im1 = tang1.component_mul(&self.im1);
                let tang1_im2 = tang1.component_mul(&self.im2);

                let dvel_lin = dir1.gdot(sv1.linear) - dir1.gdot(sv2.linear);
                let dvel_a = dvel_lin
                    + np_a.torque_dir1 * sv1.angular
                    + np_a.torque_dir2 * sv2.angular
                    + n_rhs_a;
                let dvel_b = dvel_lin
                    + np_b.torque_dir1 * sv1.angular
                    + np_b.torque_dir2 * sv2.angular
                    + n_rhs_b;
                let prev_impulse = na::Vector2::new(np_a.impulse, np_b.impulse);
                let new_impulse = ContactConstraintNormalPart::solve_mlcp_two_constraints(
                    na::Vector2::new(dvel_a, dvel_b),
                    prev_impulse,
                    np_a.r,
                    np_b.r,
                    np_a.r_mat_elts,
                    np_b.r_mat_elts,
                    cfm_factor,
                );
                let dlambda = new_impulse - prev_impulse;
                np_a.impulse = new_impulse.x;
                np_b.impulse = new_impulse.y;
                sv1.linear += dir1_im1 * (dlambda.x + dlambda.y);
                sv1.angular += np_a.ii_torque_dir1 * dlambda.x + np_b.ii_torque_dir1 * dlambda.y;
                sv2.linear += dir1_im2 * (-dlambda.x - dlambda.y);
                sv2.angular += np_a.ii_torque_dir2 * dlambda.x + np_b.ii_torque_dir2 * dlambda.y;

                for (tp, n_imp) in [(tp_a, new_impulse.x), (tp_b, new_impulse.y)] {
                    let t_rhs = if REMOVE_BIAS {
                        tp.rhs_wo_bias[0]
                    } else {
                        tp.rhs[0]
                    };
                    let limit = friction * n_imp;
                    let tdvel = tang1.gdot(sv1.linear) + tp.torque_dir1[0] * sv1.angular
                        - tang1.gdot(sv2.linear)
                        + tp.torque_dir2[0] * sv2.angular
                        + t_rhs;
                    let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                    let tdlambda = new_timp - tp.impulse[0];
                    tp.impulse[0] = new_timp;
                    sv1.linear += tang1_im1 * tdlambda;
                    sv1.angular += tp.ii_torque_dir1[0] * tdlambda;
                    sv2.linear += tang1_im2 * -tdlambda;
                    sv2.angular += tp.ii_torque_dir2[0] * tdlambda;
                }

                unsafe {
                    *vels.get_unchecked_mut(i1) = sv1;
                    *vels.get_unchecked_mut(i2) = sv2;
                }
                return;
            } else if has1 {
                let mut sv1 = unsafe { *vels.get_unchecked(i1) };
                let dir1_im1 = dir1.component_mul(&self.im1);
                let tang1_im1 = tang1.component_mul(&self.im1);

                let dvel_lin = dir1.gdot(sv1.linear);
                let dvel_a = dvel_lin + np_a.torque_dir1 * sv1.angular + n_rhs_a;
                let dvel_b = dvel_lin + np_b.torque_dir1 * sv1.angular + n_rhs_b;
                let prev_impulse = na::Vector2::new(np_a.impulse, np_b.impulse);
                let new_impulse = ContactConstraintNormalPart::solve_mlcp_two_constraints(
                    na::Vector2::new(dvel_a, dvel_b),
                    prev_impulse,
                    np_a.r,
                    np_b.r,
                    np_a.r_mat_elts,
                    np_b.r_mat_elts,
                    cfm_factor,
                );
                let dlambda = new_impulse - prev_impulse;
                np_a.impulse = new_impulse.x;
                np_b.impulse = new_impulse.y;
                sv1.linear += dir1_im1 * (dlambda.x + dlambda.y);
                sv1.angular += np_a.ii_torque_dir1 * dlambda.x + np_b.ii_torque_dir1 * dlambda.y;

                for (tp, n_imp) in [(tp_a, new_impulse.x), (tp_b, new_impulse.y)] {
                    let t_rhs = if REMOVE_BIAS {
                        tp.rhs_wo_bias[0]
                    } else {
                        tp.rhs[0]
                    };
                    let limit = friction * n_imp;
                    let tdvel = tang1.gdot(sv1.linear) + tp.torque_dir1[0] * sv1.angular
                        - tang1.gdot(crate::math::Vector::ZERO)
                        + tp.torque_dir2[0] * 0.0
                        + t_rhs;
                    let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                    let tdlambda = new_timp - tp.impulse[0];
                    tp.impulse[0] = new_timp;
                    sv1.linear += tang1_im1 * tdlambda;
                    sv1.angular += tp.ii_torque_dir1[0] * tdlambda;
                }

                unsafe {
                    *vels.get_unchecked_mut(i1) = sv1;
                }
                return;
            } else if has2 {
                let mut sv2 = unsafe { *vels.get_unchecked(i2) };
                let dir1_im2 = dir1.component_mul(&self.im2);
                let tang1_im2 = tang1.component_mul(&self.im2);

                let dvel_lin = 0.0 - dir1.gdot(sv2.linear);
                let dvel_a = dvel_lin + np_a.torque_dir2 * sv2.angular + n_rhs_a;
                let dvel_b = dvel_lin + np_b.torque_dir2 * sv2.angular + n_rhs_b;
                let prev_impulse = na::Vector2::new(np_a.impulse, np_b.impulse);
                let new_impulse = ContactConstraintNormalPart::solve_mlcp_two_constraints(
                    na::Vector2::new(dvel_a, dvel_b),
                    prev_impulse,
                    np_a.r,
                    np_b.r,
                    np_a.r_mat_elts,
                    np_b.r_mat_elts,
                    cfm_factor,
                );
                let dlambda = new_impulse - prev_impulse;
                np_a.impulse = new_impulse.x;
                np_b.impulse = new_impulse.y;
                sv2.linear += dir1_im2 * (-dlambda.x - dlambda.y);
                sv2.angular += np_a.ii_torque_dir2 * dlambda.x + np_b.ii_torque_dir2 * dlambda.y;

                for (tp, n_imp) in [(tp_a, new_impulse.x), (tp_b, new_impulse.y)] {
                    let t_rhs = if REMOVE_BIAS {
                        tp.rhs_wo_bias[0]
                    } else {
                        tp.rhs[0]
                    };
                    let limit = friction * n_imp;
                    let tdvel = tang1.gdot(crate::math::Vector::ZERO)
                        + tp.torque_dir1[0] * 0.0
                        - tang1.gdot(sv2.linear)
                        + tp.torque_dir2[0] * sv2.angular
                        + t_rhs;
                    let new_timp = clamp_sym(tp.impulse[0] - tp.r[0] * tdvel, limit);
                    let tdlambda = new_timp - tp.impulse[0];
                    tp.impulse[0] = new_timp;
                    sv2.linear += tang1_im2 * -tdlambda;
                    sv2.angular += tp.ii_torque_dir2[0] * tdlambda;
                }

                unsafe {
                    *vels.get_unchecked_mut(i2) = sv2;
                }
                return;
            }
        }

        // Zero-contact or non-block fallback.
        if REMOVE_BIAS {
            self.cfm_factor = 1.0;
            for k in 0..n {
                self.normal_part[k].rhs = self.normal_part[k].rhs_wo_bias;
                self.tangent_part[k].rhs = self.tangent_part[k].rhs_wo_bias;
            }
        }
        let mut sv1 = if has1 { vels[i1] } else { Default::default() };
        let mut sv2 = if has2 { vels[i2] } else { Default::default() };
        let normal_parts = &mut self.normal_part[..n];
        let tangent_parts = &mut self.tangent_part[..n];
        for normal_part in normal_parts.iter_mut() {
            normal_part.solve(
                self.cfm_factor,
                &self.dir1,
                &self.im1,
                &self.im2,
                &mut sv1,
                &mut sv2,
            );
        }
        let tangents1 = [&tang1];
        for (tangent_part, normal_part) in tangent_parts.iter_mut().zip(normal_parts.iter()) {
            let limit = self.limit * normal_part.impulse;
            tangent_part.solve(
                tangents1,
                &self.im1,
                &self.im2,
                limit,
                &mut sv1,
                &mut sv2,
            );
        }
        if has1 {
            vels[i1] = sv1;
        }
        if has2 {
            vels[i2] = sv2;
        }
    }
}

/// Branchless symmetric clamp `[-limit, limit]` for non-negative friction cones.
/// Avoids `Real::clamp`'s panic check (`min <= max`) in the inner PGS loop while
/// preserving exact `f32::clamp` signed-zero (`-0.0`) and NaN semantics across
/// x86_64, ARM64, and Wasm for all `limit >= 0.0`.
#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[inline(always)]
fn clamp_sym_nonneg(val: Real, limit: Real) -> Real {
    let lo = -limit;
    let mut out = val;
    if out < lo {
        out = lo;
    }
    if out > limit {
        out = limit;
    }
    out
}

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[cold]
#[inline(never)]
fn clamp_sym_fallback(val: Real, limit: Real) -> Real {
    val.clamp(-limit, limit)
}

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[inline(always)]
fn clamp_sym(val: Real, limit: Real) -> Real {
    if limit >= 0.0 {
        clamp_sym_nonneg(val, limit)
    } else {
        clamp_sym_fallback(val, limit)
    }
}

#[cfg(all(feature = "dim2", feature = "f32", not(feature = "simd-is-enabled")))]
#[inline(always)]
fn t_vec_from_n_vec(n: wide::f32x4) -> wide::f32x4 {
    // Transform `[nx, ny, n_ii_t, t_ii_t]` into `[-ny, nx, t_ii_t, 0.0]`
    // in 3 SIMD instructions without scalar memory reloads.
    #[cfg(target_arch = "aarch64")]
    {
        use core::arch::aarch64::{
            float32x4_t, uint32x4_t, vandq_u32, veorq_u32, vrev64q_f32,
        };
        // SAFETY: `[f32; 4]` and `float32x4_t`/`uint32x4_t` share 16-byte layout.
        unsafe {
            let v: float32x4_t = core::mem::transmute(n.to_array());
            let rev: uint32x4_t = core::mem::transmute(vrev64q_f32(v));
            let sign_flip: uint32x4_t = core::mem::transmute([0x8000_0000u32, 0, 0, 0]);
            let mask: uint32x4_t = core::mem::transmute([u32::MAX, u32::MAX, u32::MAX, 0]);
            let out: [f32; 4] = core::mem::transmute(vandq_u32(veorq_u32(rev, sign_flip), mask));
            wide::f32x4::from_array(out)
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{__m128, _mm_and_ps, _mm_shuffle_ps, _mm_xor_ps};
        // SAFETY: SSE2 is baseline on x86_64; `[f32; 4]` and `__m128` share layout.
        unsafe {
            let v: __m128 = core::mem::transmute(n.to_array());
            // `[n[1], n[0], n[3], n[2]]`
            let rev = _mm_shuffle_ps::<0b10_11_00_01>(v, v);
            let sign_flip: __m128 = core::mem::transmute([0x8000_0000u32, 0, 0, 0]);
            let mask: __m128 = core::mem::transmute([u32::MAX, u32::MAX, u32::MAX, 0]);
            let out: [f32; 4] = core::mem::transmute(_mm_and_ps(_mm_xor_ps(rev, sign_flip), mask));
            wide::f32x4::from_array(out)
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let a = n.to_array();
        wide::f32x4::from_array([-a[1], a[0], a[3], 0.0])
    }
}

/// Compact 96-byte 16-byte-aligned hot state for a single-contact 2D
/// Coulomb-friction constraint with isotropic inverse mass (`im.x == im.y`).
///
/// Fields read on separating/zero-impulse early exits live in the first 48
/// bytes so inactive contacts only touch one cache line. Impulse update
/// vectors (`n_vec1`, `n_vec2`) sit in the trailing 32 bytes aligned to 16
/// bytes, with `dir1_im2` pre-negated and `t_ii_torque_dir*` packed into lane
/// 3 so 4-wide SIMD updates match scalar IEEE-754 arithmetic bit-for-bit.
/// Static/dominant ends index `SolverBodies`'s trailing zeroed dummy slots so
/// 1-body and 2-body constraints share a single branchless hot path; 2-contact
/// or anisotropic-mass manifolds store `solver_vel1 == MULTI_TAG` with
/// `solver_vel2` indexing `simd_velocity_coulomb_constraints`.
#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug)]
pub(crate) struct Contact2dOne {
    pub dir1: crate::math::Vector,
    pub n_torque_dir1: Real,
    pub n_torque_dir2: Real,
    pub n_r: Real,
    pub n_rhs: Real,
    pub n_rhs_wo_bias: Real,
    pub n_impulse: Real,
    pub t_impulse: Real,
    pub limit: Real,
    pub solver_vel1: u16,
    pub solver_vel2: u16,
    pub t_r: Real,
    pub t_torque_dir1: Real,
    pub t_torque_dir2: Real,
    pub t_rhs: Real,
    pub t_rhs_wo_bias: Real,
    pub n_vec1: [Real; 4],
    pub n_vec2: [Real; 4],
}

#[cfg(all(feature = "dim2", feature = "f32", not(feature = "simd-is-enabled")))]
static_assertions::assert_eq_size!(Contact2dOne, [Real; 24]);

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
#[derive(Copy, Clone, Debug)]
pub(crate) struct Contact2dOneCold {
    pub local_p1: crate::math::Vector,
    pub local_p2: crate::math::Vector,
    pub tangent_vel: crate::math::Vector,
    pub normal_vel: Real,
    pub dist: Real,
    pub n_impulse_accumulator: Real,
    pub t_impulse_accumulator: Real,
    pub manifold_id: ContactManifoldIndex,
    pub contact_id: u8,
}

#[cfg(all(feature = "dim2", not(feature = "simd-is-enabled")))]
impl Contact2dOne {
    pub const MULTI_TAG: u16 = u16::MAX;

    #[inline]
    pub fn multi_ref(multi_idx: u16) -> (Self, Contact2dOneCold) {
        (
            Self {
                dir1: Default::default(),
                n_torque_dir1: 0.0,
                n_torque_dir2: 0.0,
                n_r: 0.0,
                n_rhs: 0.0,
                n_rhs_wo_bias: 0.0,
                n_impulse: 0.0,
                t_impulse: 0.0,
                limit: 0.0,
                solver_vel1: Self::MULTI_TAG,
                solver_vel2: multi_idx,
                t_r: 0.0,
                t_torque_dir1: 0.0,
                t_torque_dir2: 0.0,
                t_rhs: 0.0,
                t_rhs_wo_bias: 0.0,
                n_vec1: [0.0; 4],
                n_vec2: [0.0; 4],
            },
            Contact2dOneCold {
                local_p1: Default::default(),
                local_p2: Default::default(),
                tangent_vel: Default::default(),
                normal_vel: 0.0,
                dist: 0.0,
                n_impulse_accumulator: 0.0,
                t_impulse_accumulator: 0.0,
                manifold_id: usize::MAX,
                contact_id: 0,
            },
        )
    }

    #[inline]
    pub fn try_generate(
        manifold_id: ContactManifoldIndex,
        manifold: &ContactManifold,
        bodies: &RigidBodySet,
        solver_bodies: &SolverBodies,
        dummy_slot: &mut usize,
    ) -> Option<(Self, Contact2dOneCold)> {
        if manifold.data.num_active_contacts().min(MAX_MANIFOLD_POINTS) != 1 {
            return None;
        }
        if solver_bodies.vels.len() >= u16::MAX as usize {
            return None;
        }
        let dummy_base = solver_bodies.vels.len() - 8;
        let id1 = if manifold.data.relative_dominance <= 0 {
            let handle = manifold.data.rigid_body1.unwrap();
            bodies[handle].ids.active_set_id as u16
        } else {
            let d = (dummy_base + (*dummy_slot & 7)) as u16;
            *dummy_slot = dummy_slot.wrapping_add(1);
            d
        };
        let id2 = if manifold.data.relative_dominance >= 0 {
            let handle = manifold.data.rigid_body2.unwrap();
            bodies[handle].ids.active_set_id as u16
        } else {
            let d = (dummy_base + (*dummy_slot & 7)) as u16;
            *dummy_slot = dummy_slot.wrapping_add(1);
            d
        };
        let poses1 = solver_bodies.poses[id1 as usize];
        let poses2 = solver_bodies.poses[id2 as usize];
        if poses1.im.x != poses1.im.y || poses2.im.x != poses2.im.y {
            return None;
        }
        let solver_contact = &manifold.data.solver_contacts[0];
        if !(solver_contact.friction >= 0.0 && solver_contact.friction.is_finite()) {
            return None;
        }

        let vels1 = solver_bodies.vels[id1 as usize];
        let vels2 = solver_bodies.vels[id2 as usize];

        let force_dir1 = -manifold.data.normal;
        let tang1 = force_dir1.orthonormal_vector();
        let is_bouncy = solver_contact.is_bouncy();

        let dp1 = solver_contact.point - poses1.translation;
        let dp2 = solver_contact.point - poses2.translation;
        let vel1 = vels1.linear + vels1.angular.gcross(dp1);
        let vel2 = vels2.linear + vels2.angular.gcross(dp2);

        let imsum = poses1.im + poses2.im;

        let n_torque_dir1 = dp1.gcross(force_dir1);
        let n_torque_dir2 = dp2.gcross(-force_dir1);
        let n_ii_torque_dir1 = poses1.ii.transform_vector(n_torque_dir1);
        let n_ii_torque_dir2 = poses2.ii.transform_vector(n_torque_dir2);
        let n_r = utils::inv(
            force_dir1.gdot(imsum.component_mul(&force_dir1))
                + n_ii_torque_dir1.gdot(n_torque_dir1)
                + n_ii_torque_dir2.gdot(n_torque_dir2),
        );
        let projected_velocity = (vel1 - vel2).gdot(force_dir1);
        let normal_rhs_wo_bias = is_bouncy * solver_contact.restitution * projected_velocity;

        let t_torque_dir1 = dp1.gcross(tang1);
        let t_torque_dir2 = dp2.gcross(-tang1);
        let t_ii_torque_dir1 = poses1.ii.transform_vector(t_torque_dir1);
        let t_ii_torque_dir2 = poses2.ii.transform_vector(t_torque_dir2);
        let t_r_denom = tang1.gdot(imsum.component_mul(&tang1))
            + t_ii_torque_dir1.gdot(t_torque_dir1)
            + t_ii_torque_dir2.gdot(t_torque_dir2);
        let t_r = utils::inv(t_r_denom);
        let t_rhs_wo_bias = solver_contact.tangent_velocity.gdot(tang1);

        let dir1_im1 = force_dir1.component_mul(&poses1.im);
        let dir1_im2 = force_dir1.component_mul(&poses2.im);

        let hot = Self {
            dir1: force_dir1,
            n_torque_dir1,
            n_torque_dir2,
            n_r,
            n_rhs: 0.0,
            n_rhs_wo_bias: 0.0,
            n_impulse: solver_contact.warmstart_impulse,
            t_impulse: solver_contact.warmstart_tangent_impulse[0],
            limit: solver_contact.friction,
            solver_vel1: id1,
            solver_vel2: id2,
            t_r,
            t_torque_dir1,
            t_torque_dir2,
            t_rhs: t_rhs_wo_bias,
            t_rhs_wo_bias,
            n_vec1: [dir1_im1.x, dir1_im1.y, n_ii_torque_dir1, t_ii_torque_dir1],
            n_vec2: [-dir1_im2.x, -dir1_im2.y, n_ii_torque_dir2, t_ii_torque_dir2],
        };
        let cold = Contact2dOneCold {
            local_p1: poses1.inverse_transform_point(solver_contact.point),
            local_p2: poses2.inverse_transform_point(solver_contact.point),
            tangent_vel: solver_contact.tangent_velocity,
            normal_vel: normal_rhs_wo_bias,
            dist: solver_contact.dist,
            n_impulse_accumulator: 0.0,
            t_impulse_accumulator: 0.0,
            manifold_id,
            contact_id: solver_contact.contact_id[0] as u8,
        };
        Some((hot, cold))
    }

    #[inline(always)]
    pub fn update(
        &mut self,
        cold: &mut Contact2dOneCold,
        p: &CoulombUpdateParams,
        poses: &[crate::dynamics::solver::solver_body::SolverPose<Real>],
    ) {
        let i1 = self.solver_vel1 as usize;
        let i2 = self.solver_vel2 as usize;
        // SAFETY: `i1` and `i2` are valid active_set_ids or trailing identity dummy slots.
        let pose1 = unsafe { poses.get_unchecked(i1) };
        let pose2 = unsafe { poses.get_unchecked(i2) };
        let base_p1 = pose1.transform_point(cold.local_p1);
        let p1 = if cold.tangent_vel != Default::default() {
            base_p1 + cold.tangent_vel * p.solved_dt
        } else {
            base_p1
        };
        let p2 = pose2.transform_point(cold.local_p2);
        let dp = p1 - p2;
        let dir1 = self.dir1;
        let tang1 = dir1.orthonormal_vector();
        let dist = cold.dist + dp.gdot(dir1);

        let rhs_wo_bias = cold.normal_vel + dist.max(0.0) * p.inv_dt;
        let raw_bias = (dist + p.allowed_lin_err) * p.erp_inv_dt;
        let rhs_bias = if p.clamp_nonpos {
            let mut out = raw_bias;
            if out < p.neg_max_corrective_velocity {
                out = p.neg_max_corrective_velocity;
            }
            if out > 0.0 {
                out = 0.0;
            }
            out
        } else {
            raw_bias.clamp(p.neg_max_corrective_velocity, 0.0)
        };
        self.n_rhs_wo_bias = rhs_wo_bias;
        self.n_rhs = rhs_wo_bias + rhs_bias;
        if p.accumulate_impulse {
            cold.n_impulse_accumulator += self.n_impulse;
            cold.t_impulse_accumulator += self.t_impulse;
        }
        self.n_impulse *= p.warmstart_coeff;
        self.t_impulse *= p.warmstart_coeff;
        let bias = dp.gdot(tang1) * p.inv_dt;
        self.t_rhs = self.t_rhs_wo_bias + bias;
    }

    #[inline(always)]
    pub fn warmstart(&self, vels: &mut [crate::dynamics::solver::SolverVel<Real>]) {
        let n_imp = self.n_impulse;
        let t_imp = self.t_impulse;
        if n_imp == 0.0 && t_imp == 0.0 {
            return;
        }

        let i1 = self.solver_vel1 as usize;
        let i2 = self.solver_vel2 as usize;

        #[cfg(feature = "f32")]
        {
            use crate::dynamics::solver::SolverVel;
            // SAFETY: `i1` and `i2` are valid active_set_ids or trailing zeroed dummy slots.
            let mut v1 = unsafe { vels.get_unchecked(i1).to_f32x4() };
            let mut v2 = unsafe { vels.get_unchecked(i2).to_f32x4() };

            let n1 = wide::f32x4::from(self.n_vec1);
            let n2 = wide::f32x4::from(self.n_vec2);
            let nl = wide::f32x4::splat(n_imp);
            v1 += n1 * nl;
            v2 += n2 * nl;

            let t1 = t_vec_from_n_vec(n1);
            let t2 = t_vec_from_n_vec(n2);
            let tl = wide::f32x4::splat(t_imp);
            v1 += t1 * tl;
            v2 += t2 * tl;

            unsafe {
                *vels.get_unchecked_mut(i1) = SolverVel::from_f32x4(v1);
                *vels.get_unchecked_mut(i2) = SolverVel::from_f32x4(v2);
            }
        }

        #[cfg(not(feature = "f32"))]
        {
            let mut sv1 = unsafe { *vels.get_unchecked(i1) };
            let mut sv2 = unsafe { *vels.get_unchecked(i2) };

            sv1.linear.x += self.n_vec1[0] * n_imp;
            sv1.linear.y += self.n_vec1[1] * n_imp;
            sv1.angular += self.n_vec1[2] * n_imp;
            sv2.linear.x += self.n_vec2[0] * n_imp;
            sv2.linear.y += self.n_vec2[1] * n_imp;
            sv2.angular += self.n_vec2[2] * n_imp;

            sv1.linear.x += -self.n_vec1[1] * t_imp;
            sv1.linear.y += self.n_vec1[0] * t_imp;
            sv1.angular += self.n_vec1[3] * t_imp;
            sv2.linear.x += -self.n_vec2[1] * t_imp;
            sv2.linear.y += self.n_vec2[0] * t_imp;
            sv2.angular += self.n_vec2[3] * t_imp;

            unsafe {
                *vels.get_unchecked_mut(i1) = sv1;
                *vels.get_unchecked_mut(i2) = sv2;
            }
        }
    }

    #[inline(always)]
    pub fn solve<const REMOVE_BIAS: bool, const NONNEG_CFM: bool>(
        &mut self,
        vels: &mut [crate::dynamics::solver::SolverVel<Real>],
        cfm_factor: Real,
    ) {
        let i1 = self.solver_vel1 as usize;
        let i2 = self.solver_vel2 as usize;
        let dir1 = self.dir1;
        let n_rhs = if REMOVE_BIAS {
            self.n_rhs_wo_bias
        } else {
            self.n_rhs
        };

        #[cfg(feature = "f32")]
        {
            use crate::dynamics::solver::SolverVel;
            // SAFETY: `i1` and `i2` are valid active_set_ids or trailing zeroed dummy slots.
            // Dummy slots hold zero velocity and zero mass/torque multipliers,
            // leaving all active bodies untouched.
            let mut v1 = unsafe { vels.get_unchecked(i1).to_f32x4() };
            let mut v2 = unsafe { vels.get_unchecked(i2).to_f32x4() };

            let v1a = v1.to_array();
            let v2a = v2.to_array();
            let dvel = (dir1.x * v1a[0] + dir1.y * v1a[1]) + self.n_torque_dir1 * v1a[2]
                - (dir1.x * v2a[0] + dir1.y * v2a[1])
                + self.n_torque_dir2 * v2a[2]
                + n_rhs;
            let candidate = self.n_impulse - self.n_r * dvel;
            if NONNEG_CFM && candidate <= 0.0 && self.n_impulse == 0.0 && self.t_impulse == 0.0 {
                let new_impulse = if REMOVE_BIAS { 0.0 } else { cfm_factor * 0.0 };
                let limit = self.limit * new_impulse;
                let t_rhs = if REMOVE_BIAS {
                    self.t_rhs_wo_bias
                } else {
                    self.t_rhs
                };
                let tang1 = dir1.orthonormal_vector();
                let tdvel = (tang1.x * v1a[0] + tang1.y * v1a[1]) + self.t_torque_dir1 * v1a[2]
                    - (tang1.x * v2a[0] + tang1.y * v2a[1])
                    + self.t_torque_dir2 * v2a[2]
                    + t_rhs;
                self.n_impulse = new_impulse;
                self.t_impulse = clamp_sym_nonneg(self.t_impulse - self.t_r * tdvel, limit);
                return;
            }
            let raw_impulse = candidate.max(0.0);
            let new_impulse = if REMOVE_BIAS {
                raw_impulse
            } else {
                cfm_factor * raw_impulse
            };
            let dlambda = new_impulse - self.n_impulse;
            self.n_impulse = new_impulse;

            let n1 = wide::f32x4::from(self.n_vec1);
            let n2 = wide::f32x4::from(self.n_vec2);
            let dl = wide::f32x4::splat(dlambda);
            v1 += n1 * dl;
            v2 += n2 * dl;

            let t_rhs = if REMOVE_BIAS {
                self.t_rhs_wo_bias
            } else {
                self.t_rhs
            };
            let limit = self.limit * new_impulse;
            let v1b = v1.to_array();
            let v2b = v2.to_array();
            let tang1 = dir1.orthonormal_vector();
            let tdvel = (tang1.x * v1b[0] + tang1.y * v1b[1]) + self.t_torque_dir1 * v1b[2]
                - (tang1.x * v2b[0] + tang1.y * v2b[1])
                + self.t_torque_dir2 * v2b[2]
                + t_rhs;
            let new_timp = clamp_sym(self.t_impulse - self.t_r * tdvel, limit);
            let tdlambda = new_timp - self.t_impulse;
            self.t_impulse = new_timp;

            let t1 = t_vec_from_n_vec(n1);
            let t2 = t_vec_from_n_vec(n2);
            let tdl = wide::f32x4::splat(tdlambda);
            v1 += t1 * tdl;
            v2 += t2 * tdl;

            unsafe {
                *vels.get_unchecked_mut(i1) = SolverVel::from_f32x4(v1);
                *vels.get_unchecked_mut(i2) = SolverVel::from_f32x4(v2);
            }
        }

        #[cfg(not(feature = "f32"))]
        {
            let mut sv1 = unsafe { *vels.get_unchecked(i1) };
            let mut sv2 = unsafe { *vels.get_unchecked(i2) };

            let dvel = dir1.gdot(sv1.linear) + self.n_torque_dir1 * sv1.angular
                - dir1.gdot(sv2.linear)
                + self.n_torque_dir2 * sv2.angular
                + n_rhs;
            let candidate = self.n_impulse - self.n_r * dvel;
            if NONNEG_CFM && candidate <= 0.0 && self.n_impulse == 0.0 && self.t_impulse == 0.0 {
                let new_impulse = if REMOVE_BIAS { 0.0 } else { cfm_factor * 0.0 };
                let limit = self.limit * new_impulse;
                let t_rhs = if REMOVE_BIAS {
                    self.t_rhs_wo_bias
                } else {
                    self.t_rhs
                };
                let tang1 = dir1.orthonormal_vector();
                let tdvel = tang1.gdot(sv1.linear) + self.t_torque_dir1 * sv1.angular
                    - tang1.gdot(sv2.linear)
                    + self.t_torque_dir2 * sv2.angular
                    + t_rhs;
                self.n_impulse = new_impulse;
                self.t_impulse = clamp_sym_nonneg(self.t_impulse - self.t_r * tdvel, limit);
                return;
            }
            let raw_impulse = candidate.max(0.0);
            let new_impulse = if REMOVE_BIAS {
                raw_impulse
            } else {
                cfm_factor * raw_impulse
            };
            let dlambda = new_impulse - self.n_impulse;
            self.n_impulse = new_impulse;
            sv1.linear.x += self.n_vec1[0] * dlambda;
            sv1.linear.y += self.n_vec1[1] * dlambda;
            sv1.angular += self.n_vec1[2] * dlambda;
            sv2.linear.x += self.n_vec2[0] * dlambda;
            sv2.linear.y += self.n_vec2[1] * dlambda;
            sv2.angular += self.n_vec2[2] * dlambda;

            let t_rhs = if REMOVE_BIAS {
                self.t_rhs_wo_bias
            } else {
                self.t_rhs
            };
            let limit = self.limit * new_impulse;
            let tang1 = dir1.orthonormal_vector();
            let tdvel = tang1.gdot(sv1.linear) + self.t_torque_dir1 * sv1.angular
                - tang1.gdot(sv2.linear)
                + self.t_torque_dir2 * sv2.angular
                + t_rhs;
            let new_timp = clamp_sym(self.t_impulse - self.t_r * tdvel, limit);
            let tdlambda = new_timp - self.t_impulse;
            self.t_impulse = new_timp;
            sv1.linear.x += -self.n_vec1[1] * tdlambda;
            sv1.linear.y += self.n_vec1[0] * tdlambda;
            sv1.angular += self.n_vec1[3] * tdlambda;
            sv2.linear.x += -self.n_vec2[1] * tdlambda;
            sv2.linear.y += self.n_vec2[0] * tdlambda;
            sv2.angular += self.n_vec2[3] * tdlambda;

            unsafe {
                *vels.get_unchecked_mut(i1) = sv1;
                *vels.get_unchecked_mut(i2) = sv2;
            }
        }
    }

    #[inline(always)]
    pub fn writeback_impulses(
        &self,
        cold: &Contact2dOneCold,
        manifolds_all: &mut [&mut ContactManifold],
    ) {
        let manifold = &mut manifolds_all[cold.manifold_id];
        let active_contact = &mut manifold.points[cold.contact_id as usize];
        active_contact.data.warmstart_impulse = self.n_impulse;
        active_contact.data.warmstart_tangent_impulse = [self.t_impulse].into();
        active_contact.data.impulse = cold.n_impulse_accumulator + self.n_impulse;
        active_contact.data.tangent_impulse = [cold.t_impulse_accumulator + self.t_impulse].into();
    }
}
