//! The surface pilot's one hand. Held debris stays in the terrain lifecycle.
use super::*;
use engine_rapier::spaceling::grip::HandAction;
pub use engine_rapier::spaceling::grip::HandObservation as SurfaceHand;
use engine_rapier::world::ColliderId;

fn handles<'a>(
    fragments: &'a std::collections::BTreeSet<u64>,
    terrain: &'a terrain::TerrainState,
    world: &engine_rapier::world::PhysicsWorld,
) -> impl Fn(ColliderId) -> bool + use<'a> {
    // A fitted motor only comes off via the stand's latch.
    let casing = terrain.workshop.as_ref().and_then(|shop| {
        let mill = &shop.mill;
        (!mill.stand.clamped(world, &mill.jet)).then(|| mill.jet.collider())
    });
    // A propellant tank on the pad is grippable just like the nose board.
    let tank = terrain.launch.as_ref().and_then(|pad| {
        pad.flight
            .is_none()
            .then(|| {
                pad.tank
                    .as_ref()
                    .map(engine_rapier::thruster::PropellantTank::collider)
            })
            .flatten()
    });
    // Anchored launch-pad cribbing and pegged guides act as fixed pad fixtures;
    // once cratered or unpinned, they become ordinary grippable timber again.
    let deck = terrain.launch.as_ref().map(|pad| {
        [
            pad.sills[0]
                .anchored(world)
                .then_some(pad.sills[0].timber.body.entity),
            pad.sills[1]
                .anchored(world)
                .then_some(pad.sills[1].timber.body.entity),
            pad.cradle.guides[0]
                .anchored(world)
                .then_some(pad.cradle.guides[0].timber.body.entity),
            pad.cradle.guides[1]
                .anchored(world)
                .then_some(pad.cradle.guides[1].timber.body.entity),
            world
                .connection(engine_rapier::world::JointId::new(
                    launch::CHEEK,
                    engine_rapier::world::JointRole::PRIMARY,
                ))
                .is_some_and(|c| c.failure.is_none())
                .then_some(launch::CHEEK),
        ]
    });
    let heavy_fixtures: Vec<PhysicsId> = terrain
        .heavy_launches
        .iter()
        .flat_map(|heavy| {
            [
                (heavy.field_prep || heavy.sills[0].anchored(world))
                    .then_some(heavy.sills[0].timber.body.entity),
                (heavy.field_prep || heavy.sills[1].anchored(world))
                    .then_some(heavy.sills[1].timber.body.entity),
                heavy
                    .foundry
                    .as_ref()
                    .map(|foundry| foundry.hearth.timber.body.entity),
                heavy
                    .pier
                    .anchored(world)
                    .then_some(heavy.pier.timber.body.entity),
                heavy
                    .rear_pier
                    .and_then(|rear| rear.anchored(world).then_some(rear.timber.body.entity)),
                world
                    .connection(heavy.deck_joint)
                    .is_some_and(|c| c.failure.is_none())
                    .then_some(heavy.pad.gantry_deck.body.entity),
            ]
            .into_iter()
            .flatten()
        })
        .chain(terrain.forward_outposts.iter().flat_map(|outpost| {
            [
                Some(outpost.foundry.hearth.timber.body.entity),
                outpost.canopy.as_ref().map(|c| c.body.body.entity),
                outpost
                    .turret
                    .as_ref()
                    .and_then(|t| t.anchored(world).then_some(t.body.body.entity)),
            ]
            .into_iter()
            .flatten()
        }))
        .collect();
    let heavy_sleds: Vec<_> = terrain
        .heavy_launches
        .iter()
        .filter_map(|heavy| {
            (heavy.flight.is_none() && !heavy.pad.sled_locked(world)).then_some(heavy.pad.sled)
        })
        .collect();
    let heavy_boosters: Vec<_> = terrain
        .heavy_launches
        .iter()
        .filter_map(|heavy| {
            let mounted = heavy
                .tank
                .as_ref()
                .is_some_and(|t| heavy.pad.mounted(world, &heavy.booster, t));
            (heavy.flight.is_none() && !mounted && world.contains_body(heavy.booster.body()))
                .then(|| heavy.booster.collider())
        })
        .collect();
    let heavy_tanks: Vec<_> = terrain
        .heavy_launches
        .iter()
        .filter_map(|heavy| {
            let tank = heavy.tank.as_ref()?;
            (heavy.flight.is_none() && !heavy.pad.mounted(world, &heavy.booster, tank))
                .then(|| tank.collider())
        })
        .collect();
    move |id| {
        if deck.is_some_and(|ids| ids.contains(&Some(id.entity)))
            || heavy_fixtures.contains(&id.entity)
            || terrain.salvage.contains_wreck(id.entity)
        {
            return false;
        }
        Some(id) == casing
            || Some(id) == tank
            || heavy_boosters.contains(&id)
            || heavy_tanks.contains(&id)
            || heavy_sleds.iter().any(|sled| sled.is_handle(id))
            || fragments.contains(&id.entity.value())
            || terrain.wood.contains_key(&id.entity)
    }
}

impl SurfaceSortieAction {
    /// Map a hand task's controls while the pilot is on foot. The same
    /// buttons have different meanings after boarding.
    pub fn from_hand(input: HandAction) -> Self {
        Self {
            horizontal: input.walk,
            primary_held: input.jump_held,
            brake_held: input.toggle,
            ..Default::default()
        }
    }
}

impl SurfacePilot {
    pub(super) fn seed_in_reach(&self, world: &SpacewarsState, bed: &grass::Bed) -> bool {
        if world.physics.material_queries_dirty
            || !self.controls_armed
            || self.vitals.is_some_and(|v| !v.alive())
        {
            return false;
        }
        self.body().is_some_and(|body| {
            bed.loose_seed_position(world, world.tick)
                .is_some_and(|p| body.can_reach_point(&world.physics.world, self.facing, p))
        })
    }

    pub(super) fn control_hand(
        &mut self,
        world: &mut SpacewarsState,
        input: SurfaceSortieAction,
        bed: Option<&mut grass::Bed>,
    ) {
        // Consume the raw edge even when a transfer, the recovery chord or
        // the release gate suppressed this tick's effective controls.
        let toggle = input.brake_held && !self.brake_was_held && !input.interact_held;
        self.brake_was_held = self.input.brake_held;
        let Occupancy::OnFoot(body) = &mut self.occupancy else {
            engine_rapier::spaceling::turn_with_walk(&mut self.facing, input.horizontal);
            return;
        };
        if body.harness(&world.physics.world).is_some() {
            if toggle {
                body.detach_harness(&mut world.physics.world);
            }
            return;
        }
        let physics = &mut world.physics;
        let releasing = toggle && body.grip(&physics.world).is_some();
        let eligible = handles(&physics.terrain_fragments, &world.terrain, &physics.world);
        body.control_grip(
            &mut physics.world,
            &mut self.facing,
            input.horizontal,
            toggle && (releasing || !physics.material_queries_dirty),
            eligible,
        );
        if let Some(grip) = body.grip(&physics.world) {
            for heavy in &mut world.terrain.heavy_launches {
                if heavy.pad.sled.is_handle(grip.collider)
                    && let Some(chock) = heavy.sled_chock.take()
                {
                    let _ = physics.world.remove_connection(chock);
                }
            }
        }
        if toggle {
            // Solid grips and releases always win. A loose seed goes straight
            // into the pilot's pocket, leaving the hand available next press.
            let missed = !releasing && body.grip(&physics.world).is_none();
            self.missed_grip = missed.then_some(world.tick);
            if missed && let Some(bed) = bed {
                if self.seed_in_reach(world, bed) {
                    if self.carried_seed.is_none() {
                        self.carried_seed = bed.collect_seed();
                        self.missed_grip = None;
                    }
                } else if bed.sow(world, self) {
                    self.carried_seed = None;
                    self.last_sowing_tick = Some(world.tick);
                    self.missed_grip = None;
                }
            }
        }
    }
}

impl SurfaceSortieState {
    /// Look for a piece to bring back. Only pilots actively looking for
    /// material need this scan, so normal match observations stay cheap.
    pub fn visible_material(&self, player: usize) -> Vec<(u64, Vec2)> {
        let physics = &self.world.physics;
        let Some(body) = self.pilots.get(player).and_then(SurfacePilot::body) else {
            return Vec::new();
        };
        if physics.material_queries_dirty {
            return Vec::new();
        }
        body.visible_material(
            &physics.world,
            handles(
                &physics.terrain_fragments,
                &self.world.terrain,
                &physics.world,
            ),
        )
    }

    pub fn hand(&self, player: usize) -> Option<SurfaceHand> {
        let pilot = self.pilots.get(player)?;
        let body = pilot.body()?;
        let physics = &self.world.physics;
        let targets = !physics.material_queries_dirty
            && (!physics.terrain_fragments.is_empty()
                || !self.world.terrain.wood.is_empty()
                || self.is_workshop_trial()
                || self.is_crewed_escape_trial()
                || self.has_heavy_launch_for(player));
        body.observe_hand(
            &physics.world,
            pilot.facing,
            targets.then(|| {
                handles(
                    &physics.terrain_fragments,
                    &self.world.terrain,
                    &physics.world,
                )
            }),
        )
        .or_else(|| {
            pilot
                .missed_grip
                .filter(|tick| self.world.tick.saturating_sub(*tick) < 60)
                .map(|_| SurfaceHand::Missed)
        })
    }
}
