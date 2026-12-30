//! One bounded site search per planet. Keep the cursor, never a hit or an approved pose.

use std::collections::BTreeMap;

use super::{
    SurfaceSortieState, Vec2, motion::SurfaceFrame, physics,
    transfer_environment::MAX_TRANSFER_PLANETS,
};
use crate::bases::{self, BaseId, BaseObservation, HEIGHT, PAD_X, WIDTH};

pub(super) const BATCH: usize = 4;
pub(super) const BEARINGS: usize = 128;
const RETRY_TICKS: usize = 60;
const FOOTPRINT_INTERVALS: usize = 12;
const GAP: f32 = 0.025;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteStatus {
    #[default]
    Searching,
    Occupied,
    WaitingForGround,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BaseSearch {
    pub status: SiteStatus,
    pub checked_this_step: usize,
    pub retry_in: usize,
    cursor: usize,
    source: Option<(u64, Option<Vec2>)>,
}

pub(super) type Requests = BTreeMap<usize, BaseSearch>;

impl SurfaceSortieState {
    /// Irreversible changes in delivery order in the last completed step.
    pub fn base_damage(&self) -> &[bases::BaseDamage] {
        &self.world.physics.bases.damage
    }

    /// One event for each structure retired by damage in that step.
    pub fn base_losses(&self) -> &[bases::BaseLoss] {
        &self.world.physics.bases.losses
    }

    /// Explicit placement is for fixtures without automatic construction.
    pub fn request_base(&mut self, home: usize) -> bool {
        self.construction.is_none() && self.start_base_search(home)
    }

    pub(super) fn start_base_search(&mut self, home: usize) -> bool {
        if !self.world.terrain.planets.contains_key(&home)
            || self.base(home).is_some()
            || self.base_sites.contains_key(&home)
            || self.base_sites.len() + self.world.physics.bases.live.len() >= MAX_TRANSFER_PLANETS
        {
            return false;
        }
        self.base_sites.insert(home, BaseSearch::default());
        true
    }

    pub fn base_search(&self, home: usize) -> Option<BaseSearch> {
        self.base_sites.get(&home).copied()
    }

    pub fn cancel_base_request(&mut self, home: usize) -> bool {
        self.construction.is_none() && self.base_sites.remove(&home).is_some()
    }

    pub fn base(&self, home: usize) -> Option<BaseObservation> {
        let p = &self.world.physics;
        p.bases.observe(&p.world, home)
    }

    /// Completion only changes the finish. The scaffold already has every solid part.
    pub fn complete_base(&mut self, id: BaseId) -> bool {
        if self.construction.is_some() {
            return false;
        }
        let Some(b) = self
            .world
            .physics
            .bases
            .live
            .values_mut()
            .find(|b| b.id == id)
        else {
            return false;
        };
        b.scaffold = false;
        true
    }

    pub fn retire_base(&mut self, id: BaseId) -> bool {
        self.construction.is_none() && self.world.physics.retire_base(id)
    }

    pub(super) fn update_base_sites(&mut self, mut admitted: impl FnMut(usize, BaseId)) {
        if self.base_sites.is_empty() {
            return;
        }
        let mut requests = std::mem::take(&mut self.base_sites);
        requests.retain(|&home, search| {
            let Some(terrain) = self.world.terrain.planets.get(&home) else {
                return false;
            };
            let flag = self.local_flag_position(home);
            let source = Some((terrain.field.revision(), flag));
            if source != search.source || (search.cursor == BEARINGS && search.retry_in == 0) {
                *search = BaseSearch {
                    source,
                    ..Default::default()
                };
            }
            search.checked_this_step = 0;
            if search.retry_in > 0 {
                search.retry_in -= 1;
                return true;
            }
            if self.world.physics.material_queries_dirty {
                return true;
            }
            let frame = SurfaceFrame::read(&self.world.physics, home);
            let radius = self.world.planets[home].radius;
            // On Planetary Start homeworlds, start the Base site search on the
            // opposite hemisphere from the heavy launch complex so the Base
            // and its Guard Tank never crowd the rocket pad, ORE quarry, or
            // field-repair landing apron.
            let start = self
                .world
                .terrain
                .heavy_launches
                .iter()
                .find(|h| h.planet == home)
                .and_then(|h| self.heavy_pad_pose_for(h.owner))
                .map(|(_, pad_up, _)| -pad_up)
                .unwrap_or_else(|| {
                    flag.map_or(Vec2::X, |p| p.normalized())
                        .rotate_radians(frame.angle)
                });
            for _ in 0..BATCH {
                // Visit either side of the flag first, then fan out around the planet.
                let i = search.cursor;
                let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
                let offset = if i < 2 {
                    (WIDTH * 0.5 + 1.0) / radius
                } else {
                    (i / 2) as f32 * std::f32::consts::TAU / BEARINGS as f32
                };
                search.cursor += 1;
                search.checked_this_step += 1;
                match self.base_site(home, frame, start.rotate_radians(side * offset)) {
                    Ok((position, angle)) => {
                        let p = &mut self.world.physics;
                        let ground = p.planet_body(home);
                        if p.bases.insert(&mut p.world, home, ground, position, angle) {
                            admitted(home, p.bases.live[&home].id);
                            return false;
                        }
                    }
                    Err(status) => search.status = status,
                }
                if search.cursor == BEARINGS {
                    search.status = SiteStatus::WaitingForGround;
                    search.retry_in = RETRY_TICKS;
                    break;
                }
            }
            true
        });
        self.base_sites = requests;
    }

    pub(crate) fn base_site(
        &self,
        home: usize,
        frame: SurfaceFrame,
        radial: Vec2,
    ) -> Result<(Vec2, f32), SiteStatus> {
        let p = &self.world.physics;
        let ground = |origin, up: Vec2, length| {
            p.material_ground_ray(home, origin, -up, length)
                .filter(|h| bases::retained(h.collider, home) && h.normal.dot(up) > 0.7)
                .map(|h| h.point)
                .ok_or(SiteStatus::WaitingForGround)
        };
        // The field fits inside this ray. Only actual material hits set the height.
        let reach = self.world.planets[home].radius * 1.5 + HEIGHT;
        let center = ground(frame.position + radial * reach, radial, reach)?;
        if self.world.is_world_point_wet(home, center, 0.35) {
            return Err(SiteStatus::WaitingForGround);
        }
        // On non-homeworld expansion planets in Planetary Start, keep newly
        // placed bases off exposed golden ORE veins so bases never bury the
        // mineable veins reserved for Forward Field Foundries.
        if !self.world.terrain.heavy_launches.is_empty()
            && !self
                .world
                .terrain
                .heavy_launches
                .iter()
                .any(|h| h.planet == home)
            && self.world.terrain.planets.get(&home).is_some_and(|t| {
                let local = (center - radial * 0.35 - frame.position).rotate_radians(-frame.angle);
                t.field
                    .local_to_cell(local)
                    .and_then(|c| t.field.cell(c))
                    .is_some_and(|cell| cell.material == crate::terrain::ORE)
            })
        {
            return Err(SiteStatus::Occupied);
        }
        if self.world.terrain.heavy_launches.iter().any(|h| {
            h.planet == home
                && self
                    .heavy_pad_pose_for(h.owner)
                    .is_some_and(|(origin, up, right)| {
                        let d = center - origin;
                        (-25.0..=14.0).contains(&d.dot(right)) && d.dot(up) > -8.0
                    })
        }) || self.world.terrain.forward_outposts.iter().any(|o| {
            o.planet == home
                && p.world
                    .motion(o.foundry.hearth.timber.body)
                    .is_some_and(|m| center.distance_to(m.position) < WIDTH * 0.5 + 3.5)
        }) {
            return Err(SiteStatus::Occupied);
        }
        let tangent = Vec2::new(radial.y, -radial.x);
        let pad = |x| ground(center + tangent * x + radial, radial, 2.0);
        let left = pad(-PAD_X)?;
        let right = pad(PAD_X)?;
        if self.world.is_world_point_wet(home, left, 0.35)
            || self.world.is_world_point_wet(home, right, 0.35)
        {
            return Err(SiteStatus::WaitingForGround);
        }
        let axis = (right - left).normalized();
        let up = Vec2::new(-axis.y, axis.x);
        if radial.dot(up) < libm::cosf(bases::MAX_TILT_DEGREES.to_radians()) {
            return Err(SiteStatus::WaitingForGround);
        }
        let surface = (left + right) * 0.5;
        for i in 0..=FOOTPRINT_INTERVALS {
            let at = surface + axis * (WIDTH * (i as f32 / FOOTPRINT_INTERVALS as f32 - 0.5));
            let hit = ground(at + up, up, 2.0)?;
            if self.world.is_world_point_wet(home, hit, 0.35)
                || (hit - at).dot(up).abs() > bases::PAD_HEIGHT - GAP
            {
                return Err(SiteStatus::WaitingForGround);
            }
        }
        let position = surface + up * (HEIGHT * 0.5 + GAP);
        let angle = libm::atan2f(axis.y, axis.x);
        // Include the room, both openings and a little headroom over the roof.
        let clear = |center, half| {
            p.world
                .current_cuboid_is_clear(center, angle, half, physics::base_groups(), &[])
        };
        let extra = 0.1;
        if !clear(
            position + up * ((bases::PAD_HEIGHT + extra) * 0.5),
            Vec2::new(WIDTH, HEIGHT - bases::PAD_HEIGHT + extra) * 0.5,
        ) || bases::PARTS[..2]
            .iter()
            .any(|pad| !clear(position + pad.center.rotate_radians(angle), pad.half))
        {
            return Err(SiteStatus::Occupied);
        }
        Ok((position, angle))
    }
}
