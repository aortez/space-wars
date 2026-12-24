//! Opt-in pool -> body forces, with explicit restricted box-displacement feedback.
//! A body owns a centered box or circle, or lends its spaceling capsule for one step.
use crate::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};
use engine_core::Vec2;
use engine_water::{
    MAX_STEP, WaterError, WaterWorld,
    displacement::DisplacementBody,
    immersion::{HullShape, Immersion, WaterHull},
};

#[derive(Debug, Clone, Copy)]
pub struct BuoyancyConfig {
    /// Fluid mass per unit area (unit depth). Compare with collider density.
    pub density: f32,
    /// Distributed linear drag rate, including resistance to rotation.
    pub drag: f32,
}

impl Default for BuoyancyConfig {
    fn default() -> Self {
        Self {
            density: 1.0,
            drag: 5.0,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct BuoyancyReport {
    pub submerged_area: f64,
    pub submerged_fraction: f64,
    pub center_of_buoyancy: Option<Vec2>,
    pub force: Vec2,
    pub torque: f32,
}

pub struct BuoyantBody {
    body: BodyId,
    hull: WaterHull,
    shape: HullShape,
}

/// Contact properties are independent of water density/drag. Controllers can
/// keep a non-bouncy, frictionless character while opting into buoyancy.
#[derive(Debug, Clone, Copy)]
pub struct BuoyantMaterial {
    pub density: f32,
    pub friction: f32,
    pub restitution: f32,
}

impl BuoyantBody {
    /// The collider and water hull are built together, preventing mismatched
    /// shape/density assumptions. The caller owns removal and must not replace
    /// this body's geometry behind the adapter. No partial insertion on error.
    pub fn insert(
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        spec: BodySpec,
        shape: HullShape,
        density: f32,
    ) -> Option<Self> {
        Self::insert_with_material(
            world,
            entity,
            spec,
            shape,
            BuoyantMaterial {
                density,
                friction: 0.5,
                restitution: 0.1,
            },
        )
    }

    pub fn insert_with_material(
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        spec: BodySpec,
        shape: HullShape,
        material: BuoyantMaterial,
    ) -> Option<Self> {
        let BuoyantMaterial {
            density,
            friction,
            restitution,
        } = material;
        if spec.kind != BodyKind::Dynamic
            || spec.gravity_scale != 1.0
            || !density.is_finite()
            || !(0.001..=10_000.0).contains(&density)
            || !friction.is_finite()
            || friction < 0.0
            || !restitution.is_finite()
            || !(0.0..=1.0).contains(&restitution)
            || world.contains_entity(entity)
        {
            return None;
        }
        let hull = WaterHull::new(shape).ok()?;
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider_id = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mut collider = match shape {
            HullShape::Box {
                half_width,
                half_height,
            } => ColliderSpec::cuboid(collider_id, half_width, half_height),
            HullShape::Circle { radius } => ColliderSpec::ball(collider_id, radius),
        };
        collider.density = density;
        collider.friction = friction;
        collider.restitution = restitution;
        if !world.insert_body(body, spec, &[collider]) {
            return None;
        }
        world.refresh_mass_properties(body);
        Some(Self { body, hull, shape })
    }

    pub fn body(&self) -> BodyId {
        self.body
    }
    pub fn shape(&self) -> HullShape {
        self.shape
    }

    /// Read a box/circle occupancy input from the authoritative collider pose.
    /// Collect these into one `WaterWorld::set_displacers` call per pool; calling
    /// the single-body sync method repeatedly would replace the preceding body.
    /// A removed/non-dynamic body is an error, never a stale cached pose.
    pub fn displacement(&self, world: &PhysicsWorld) -> Result<DisplacementBody, WaterError> {
        let motion = world.motion(self.body).ok_or(WaterError::InvalidInput)?;
        if world.dynamic_body_inertia(self.body).is_none() {
            return Err(WaterError::InvalidGeometry);
        }
        Ok(DisplacementBody {
            center: motion.position,
            angle: motion.angle,
            shape: self.shape,
        })
    }

    /// Submit this body's authoritative pose as the pool's sole displacer.
    /// Dynamic boxes/circles, including rotating boxes, are supported. The water
    /// model validates the flat basin and footprint. Failure is atomic.
    ///
    /// Submit before water stepping/force sampling and after physics stepping
    /// so rendering sees the final pose. The caller owns the pool's occupancy
    /// input: clear it with `set_displacer(pool, None)` when removing the body
    /// or switching feedback off. This does not step either simulation or apply
    /// forces; one-way buoyancy remains independently available.
    pub fn sync_displacement(
        &self,
        world: &PhysicsWorld,
        water: &mut WaterWorld,
        pool: usize,
    ) -> Result<(), WaterError> {
        water.set_displacers(pool, &[self.displacement(world)?])
    }

    /// One sample for an existing solid box, including a box that may
    /// have been reshaped since the previous step. The hull is derived
    /// from its single massive collider and cannot outlive it.
    pub fn apply_box_forces(
        world: &mut PhysicsWorld,
        body: BodyId,
        water: &WaterWorld,
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        let half = world.centered_box(body)?;
        let shape = HullShape::Box {
            half_width: half.x,
            half_height: half.y,
        };
        Self {
            body,
            shape,
            hull: WaterHull::new(shape).ok()?,
        }
        .apply_forces(world, water, config, dt)
    }

    /// Call once after `world.clear_forces()` and before each physics step.
    /// Adds forces alongside other force fields; never clears another force.
    /// Gravity must point downward, matching
    /// the pool model; its magnitude comes from the mechanics world. Water does
    /// not change, and no per-body force or contact cache is retained.
    pub fn apply_forces(
        &self,
        world: &mut PhysicsWorld,
        water: &WaterWorld,
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        self.apply_pool_forces(world, water.pools(), config, dt)
    }

    /// Measure only the pools this body can enter, excluding separate surfaces
    /// such as runoff on the clock face.
    ///
    /// Callers must supply non-overlapping occupied water regions: lift and
    /// drag are summed across every supplied pool, and the built-in overlap
    /// guard only rejects totals that exceed the full hull area. See
    /// [`Self::apply_forces`] for per-step force-application timing and gravity
    /// invariants.
    pub fn apply_pool_forces(
        &self,
        world: &mut PhysicsWorld,
        pools: &[engine_water::Pool],
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        Self::apply_hull_forces(world, self.body, &self.hull, pools, config, dt)
    }

    /// Read-only post-step immersion fraction (`0.0..=1.0`) against `pools`,
    /// matching [`Self::apply_pool_forces`] without applying any forces or
    /// mutating `world`.
    pub fn submerged_fraction(&self, world: &PhysicsWorld, pools: &[engine_water::Pool]) -> f32 {
        if pools.is_empty() {
            return 0.0;
        }
        let Some(motion) = world.motion(self.body) else {
            return 0.0;
        };
        let Some(center) = world.center_of_mass(self.body) else {
            return 0.0;
        };
        let Ok(m) = self
            .hull
            .measure_pools(pools, motion.position, motion.angle, center)
        else {
            return 0.0;
        };
        if m.area <= 1.0e-10 || m.area > self.hull.area() * (1.0 + 1.0e-6) {
            return 0.0;
        }
        (m.area / self.hull.area()).clamp(0.0, 1.0) as f32
    }

    /// Apply the same lift and drag to an existing spaceling. Its spec and
    /// collider always agree, including after a change of walking pace.
    pub fn apply_spaceling_forces(
        world: &mut PhysicsWorld,
        spaceling: &crate::spaceling::SpacelingAssembly,
        pools: &[engine_water::Pool],
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        let spec = spaceling.spec();
        let hull = WaterHull::capsule(spec.half_segment, spec.radius).ok()?;
        Self::apply_hull_forces(world, spaceling.body(), &hull, pools, config, dt)
    }

    /// Sample an existing dynamic body with a caller-supplied hull in its
    /// local coordinates. The same hull can serve many equal-sized grains.
    /// Apply once per body per tick, using non-overlapping pools.
    pub fn apply_hull_forces(
        world: &mut PhysicsWorld,
        body: BodyId,
        hull: &WaterHull,
        pools: &[engine_water::Pool],
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        let pose = world.motion(body)?;
        let center = world.center_of_mass(body)?;
        let sample = hull
            .measure_pools(pools, pose.position, pose.angle, center)
            .ok()?;
        Self::apply_immersion_forces(world, body, sample, hull.area(), config, dt)
    }

    /// Apply a single combined sample of a compound or porous body.
    /// All moments must be about the current world-space centre of mass.
    /// Use a disjoint set of samples and call once per body per tick.
    pub fn apply_immersion_forces(
        world: &mut PhysicsWorld,
        body: BodyId,
        m: Immersion,
        area: f64,
        config: BuoyancyConfig,
        dt: f64,
    ) -> Option<BuoyancyReport> {
        let gravity = world.gravity();
        if !dt.is_finite()
            || dt <= 0.0
            || dt > MAX_STEP
            || !config.density.is_finite()
            || !(0.001..=10_000.0).contains(&config.density)
            || !config.drag.is_finite()
            || !(0.0..=100.0).contains(&config.drag)
            || gravity.x != 0.0
            || gravity.y > 0.0
        {
            return None;
        }
        let motion = world.motion(body)?;
        let center = world.center_of_mass(body)?;
        let mass = world.body_mass(body)? as f64;
        let inertia = world.dynamic_body_inertia(body)? as f64;
        if mass <= 0.0 || inertia <= 0.0 {
            return None;
        }
        // Overlapping water regions are not meaningful pressure layers. Reject
        // obvious double-counting, rather than applying more than full lift.
        if !area.is_finite()
            || area <= 0.
            || !(0.0..=area * (1.0 + 1.0e-6)).contains(&m.area)
            || m.polar_moment < 0.
        {
            return None;
        }
        if m.area <= 1.0e-10 {
            return Some(BuoyancyReport::default());
        }
        let fraction = (m.area / area).clamp(0.0, 1.0);
        let k = config.density as f64 * config.drag as f64 * dt;
        // The coupled translation/rotation block's trace bounds the eigenvalues
        // of the mass-weighted drag matrix (the other translation mode is A/m).
        // This caps each dissipative eigenmode response below 1, even for a
        // very light body or a large dt.
        let drag = k / (dt * (1.0 + k * (m.area / mass + m.polar_moment.max(0.0) / inertia)));
        let v = motion.linear_velocity;
        let w = motion.angular_velocity as f64;
        let [x, y] = m.first_moment;
        let lift = config.density as f64 * -(gravity.y as f64);
        let force = Vec2::new(
            (drag * (m.flow[0] - m.area * v.x as f64 + w * y)) as f32,
            (lift * m.area + drag * (m.flow[1] - m.area * v.y as f64 - w * x)) as f32,
        );
        let torque = (lift * x
            + drag * (m.flow_torque - v.y as f64 * x + v.x as f64 * y - w * m.polar_moment))
            as f32;
        if !force.x.is_finite() || !force.y.is_finite() || !torque.is_finite() {
            return None;
        }
        world.apply_force(body, force, true);
        world.apply_torque(body, torque, true);
        Some(BuoyancyReport {
            submerged_area: m.area,
            submerged_fraction: fraction,
            center_of_buoyancy: Some(center + Vec2::new((x / m.area) as f32, (y / m.area) as f32)),
            force,
            torque,
        })
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod displacement_tests;
