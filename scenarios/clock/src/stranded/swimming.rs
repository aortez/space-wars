//! The suit displaces its own weight when fully submerged. A spaceling
//! has to work to rise, and keep paddling to hold its visor clear.
use super::*;
use engine_rapier::buoyancy::{BuoyancyConfig, BuoyantBody};
use engine_water::WaterWorld;

/// The suit holds 24 seconds of air. A breath at the surface recovers
/// four ticks for every tick it spends there.
pub(super) const AIR_TICKS: u32 = 24 * FIXED_HZ;
/// Maximum swimming accelerations in m/s². The full kick carries it up
/// through still water at about 4.6 m/s against the pool's drag.
const KICK: f32 = 20.;
const PADDLE: f32 = 6.;

#[derive(Default)]
pub(super) struct Swim {
    pub breath_used: u32,
    /// Consecutive ticks breathing at the surface before it can relight the pack.
    surfaced: u32,
    /// The horizontal effort for the next stroke, from -1 to 1.
    across: f32,
}

impl Surroundings<'_> {
    pub(super) fn wet(&self, at: Vec2) -> bool {
        WaterWorld::sample_pools(self.pools, at).is_some()
    }
}

impl Stranded {
    /// Read the pools after their owner's step. The body and its water hull
    /// share the same capsule, including when it is knocked off its feet.
    pub(super) fn water_forces(&self, world: &mut PhysicsWorld, pools: &[engine_water::Pool]) {
        let Some(report) = BuoyantBody::apply_spaceling_forces(
            world,
            &self.spaceling,
            pools,
            BuoyancyConfig::default(),
            f64::from(DT),
        ) else {
            return;
        };
        if self.phase != Phase::Swimming {
            return;
        }
        // A full stroke below the surface eases into treading water.
        // With half the suit clear there is too little purchase to kick.
        let wet = report.submerged_fraction as f32;
        let kick = ((wet - 0.5) * 2.).clamp(0., 1.);
        world.apply_acceleration(
            self.spaceling.body(),
            Vec2::new(self.swim.across * PADDLE * wet, kick * KICK),
            true,
        );
    }

    fn visor(&self) -> Vec2 {
        self.motion().position
            + Vec2::Y.rotate_radians(self.angle) * self.spaceling.spec().half_segment
    }

    /// Only a step that moves time can cost a breath, including when a
    /// rising pool catches the spaceling in flight.
    pub(super) fn breathe(&mut self, around: Surroundings<'_>) {
        if around.wet(self.visor()) {
            self.swim.surfaced = 0;
            self.swim.breath_used += 1;
        } else {
            self.swim.surfaced = self.swim.surfaced.saturating_add(1);
            self.swim.breath_used = self.swim.breath_used.saturating_sub(4);
        }
    }

    /// Start swimming at waist depth. Stay in the pool until a dry landing
    /// is possible, or it recedes past the feet. The jetpack can lift it
    /// off the surface but cannot fly it out from under water.
    pub(super) fn swim(
        &mut self,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
        blocks: &[Block],
    ) -> bool {
        if self.phase != Phase::Swimming {
            // A swimmer launches with its waist still wet. Only water
            // over the visor interrupts a flight already underway.
            let flying = matches!(self.phase, Phase::Flying | Phase::Hovering);
            if !around.wet(self.visor()) && (flying || !around.wet(self.motion().position)) {
                return false;
            }
            // Enter the pool with the velocity the suit actually had.
            self.flight = None;
            self.abandon_wood(world);
            self.swim.surfaced = 0;
            self.enter(Phase::Swimming);
        }
        if self.swim.breath_used >= AIR_TICKS {
            self.leave(world, Departure::OutOfAir);
            return true;
        }
        self.place = Place::Water(self.feet);
        let clear = |b: &&Block| !around.near_crow(b.feet, self.layout.pitch);
        let nearest = |a: &Block, b: &Block| {
            a.feet
                .distance_to(self.feet)
                .total_cmp(&b.feet.distance_to(self.feet))
        };
        // A passing ripple or the first bob above water cannot keep
        // restarting the pack as a rising pool overtakes it.
        if self.swim.surfaced >= FIXED_HZ / 2 || around.pools.is_empty() {
            if let Some(landing) = blocks
                .iter()
                .filter(clear)
                .filter(|b| {
                    !b.covered
                        && !around.wet(b.feet)
                        && self.reachable(world, b.feet)
                        && self.clear_perch(world, b)
                })
                .min_by(|a, b| nearest(a, b))
            {
                self.fly(Place::Block(*landing));
                return true;
            }
            if !around.wet(self.feet) && !around.wet(self.motion().position) {
                // Meltwater may leave the pilot standing on the panel
                // again. A flight back to the floor would chase its old
                // height while the drain is opening.
                if self.needs_panel(blocks, around)
                    && self
                        .spaceling
                        .snapshot(world)
                        .and_then(|s| s.support)
                        .is_some_and(|s| around.floor_surface(s.collider))
                {
                    self.pause_on_floor();
                } else {
                    self.move_on(world, &[], around);
                }
                return true;
            }
        }
        // While the face is flooded, make for the nearest of its highest
        // ledges. Those emerge first as the water drains.
        self.swim.across = blocks
            .iter()
            .filter(clear)
            .min_by(|a, b| b.feet.y.total_cmp(&a.feet.y).then_with(|| nearest(a, b)))
            .map_or(0., |b| {
                ((b.feet.x - self.feet.x) / self.layout.pitch).clamp(-1., 1.)
            });
        if self.swim.across.abs() > 0.1 {
            self.facing = self.swim.across.signum();
        }
        true
    }
}
