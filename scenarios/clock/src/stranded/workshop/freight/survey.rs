//! Compare launch points for a climb. Keep the same origin after the
//! cut, even if the pilot has to come back after a minute change.
use super::*;

/// The upper part of the timber before it is cut, or the loose plank
/// on the deck. Only the upright motor will move out of the lift path.
struct Load {
    plank: LooseWood,
    start: Vec2,
    mass: f32,
    remount: Option<PhysicsId>,
}

impl Load {
    fn cut(world: &PhysicsWorld, stand: TestStand, floor: f32) -> Option<Self> {
        let plank = stand.timber;
        if plank.half.x != plank.half.y || plank.half.x > 0.25 {
            return None;
        }
        let length = 2. * plank.half.x;
        let mass = world.body_mass(plank.body)? * PLANK_THICKNESS / length;
        let x = world.motion(plank.body)?.position.x;
        Some(Self {
            plank,
            start: Vec2::new(x, floor + length - 0.5 * PLANK_THICKNESS),
            mass,
            remount: Some(stand.clamp.entity),
        })
    }

    fn aboard(world: &PhysicsWorld, job: &Delivery) -> Option<Self> {
        Some(Self {
            plank: job.plank,
            start: job.start,
            mass: world.body_mass(job.plank.body)?,
            remount: None,
        })
    }

    fn for_site(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        site: Block,
    ) -> Option<Delivery> {
        let half = self.plank.half.x.max(self.plank.half.y);
        let side = (site.feet.x - self.start.x).signum();
        let edge = pilot.plank_edge(site, side);
        let distance = (edge - self.start.x) * side - HAND_OFFSET - half;
        // Try a stationary lift first. A powered run must clear the deck's
        // footprint. If the lip is obstructed, try the full one-meter run.
        const REACH: f32 = 1.;
        [0., distance.clamp(2. * half, REACH), REACH]
            .into_iter()
            .find_map(|travel| {
                let mark = self.start + Vec2::X * (side * travel);
                if (site.feet.x - mark.x) * side <= 0. {
                    return None;
                }
                let pickup =
                    pilot.plank_takeoff(world, site, self.plank, mark, self.mass, self.remount)?;
                let job = Delivery {
                    plank: self.plank,
                    start: self.start,
                    site,
                    route: if travel == 0. {
                        Route::Direct
                    } else {
                        Route::Sled
                    },
                    pickup,
                    target: NavigationGoal {
                        id: self.plank.body.entity.value(),
                        position: mark,
                        velocity: Vec2::ZERO,
                        arrival: Some(ArrivalCriteria {
                            max_speed: Some(0.05),
                            max_spin: Some(0.25),
                            require_grounded: true,
                            require_balanced: true,
                            dwell_ticks: FIXED_HZ / 4,
                            ..ArrivalCriteria::within(0.07)
                        }),
                        deadline_ticks: Some(2 * FIXED_HZ),
                    },
                    progress: GoalProgress::default(),
                    error_mm: None,
                };
                job.safe(pilot.layout, around).then_some(job)
            })
    }
}

impl Delivery {
    /// Survey both sides before fetching the jet. Once it is mounted,
    /// only the exposed end will have room for the pilot's boots.
    pub(in crate::stranded::workshop) fn plan(
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        stand: TestStand,
        forward: Option<f32>,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if !around
            .grove
            .iter()
            .any(|t| t.can_saw(world, stand.timber.body))
        {
            return None;
        }
        let load = Load::cut(world, stand, pilot.layout.floor_y)?;
        blocks(pilot.layout, around.surfaces)
            .into_iter()
            .filter(|site| {
                site.covered && forward.is_none_or(|side| (site.feet.x - load.start.x) * side > 0.)
            })
            .filter_map(|site| load.for_site(pilot, world, around, site))
            .min_by(|a, b| {
                let rank = |job: &Self| pilot.shelter.build_preference(job.site, load.plank.body);
                let drift =
                    |job: &Self| (pilot.plank_edge(job.site, job.direction()) - job.pickup.x).abs();
                (!a.direct())
                    .cmp(&!b.direct())
                    .then_with(|| rank(b).cmp(&rank(a)))
                    .then_with(|| drift(a).total_cmp(&drift(b)))
            })
            .or_else(|| {
                // The minute can change during the refit. If no other
                // roof fits, finish preparing for the missing one. The
                // material and the lift still have to be usable now.
                let job = previous?;
                if job.present(pilot.layout, around) || forward != Some(job.direction()) {
                    return None;
                }
                load.for_site(pilot, world, around, job.site)
            })
    }

    /// A gate can appear or clear during the cut or a pause. Reconsider
    /// the route to the same ledge only while the sled is still at rest.
    pub(super) fn resurvey(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        site: Block,
        run: SledRun,
    ) -> Option<Self> {
        let job = Load::aboard(world, self)?.for_site(pilot, world, around, site)?;
        // The sled needs braking room beyond the pilot's landing.
        (job.direction() == self.direction()
            && (job.direct() || run.runway_clear(&pilot.spaceling, world)))
            .then_some(job)
    }

    pub(super) fn check_takeoff(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        site: Block,
    ) -> Option<()> {
        let pickup = pilot.plank_takeoff(
            world,
            site,
            self.plank,
            self.target.position,
            world.body_mass(self.plank.body)?,
            None,
        )?;
        (pickup == self.pickup).then_some(())
    }
}
