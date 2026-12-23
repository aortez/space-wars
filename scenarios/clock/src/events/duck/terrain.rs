//! The ground a visit stands on, apart from the character standing on it: the
//! frame its course is laid out in, that course or the hurdle layout, Rain's
//! panels or Falling's drain banks, and the navigation retained soil adds to
//! them. Nothing here needs a character, which is what will let an arena
//! outlive the visit that built it.
use super::*;
use crate::floor::DrainGeometry;

pub(crate) struct ArenaTerrain {
    /// The visit seed this terrain was laid out from. A character's own seeded
    /// choices draw separate streams from it.
    pub seed: u64,
    pub layout: Layout,
    pub width: f32,
    pub radius: f32,
    /// Fixed entrance-side course mirroring, not the runner's current facing.
    pub direction: f32,
    pub obstacles: [Obstacle; 3],
    pub course: Option<planner::Course>,
    /// Last Clock face `(font, digits)` synchronized into a physical `Digits`
    /// course. Stored on `ArenaTerrain` so vacant leased arenas and rejoined
    /// player visits keep their face identity across shared events.
    pub(super) digits_face: Option<(
        engine_common::ClockFont,
        [Option<u8>; crate::digits::DIGIT_SLOT_COUNT],
    )>,
    /// Incremented whenever a live `Digits` course updates on minute rollover
    /// or font switch so `DuckEpisode` can rebuild its geodesic route fields.
    pub(super) course_revision: u64,
    /// Stable `canonical::course_surface(slot)` index for each surface in
    /// `course.surfaces`. Preserving physical slots across live rollovers keeps
    /// Rapier support contacts and ledge attachments intact even when
    /// `course.surfaces` shrinks.
    pub(super) course_body_slots: Vec<usize>,
    // Derived from current retained soil; never changes authored arena geometry.
    pub(super) soil_course: Option<planner::Course>,
    pub(super) soil_supports: Vec<(usize, Vec2, Vec2)>,
    pub(super) soil_navigation_owners: Vec<usize>,
    // Rain/Meltdown advance the authoritative actuator while active. This small
    // snapshot drives contacts/rendering; after the wet event, it settles dry.
    pub(super) responsive_floor: Option<ResponsiveFloor>,
    // A joined Falling keeps its original two banks and side walls.
    pub(crate) drain_floor: Option<DrainGeometry>,
}

impl ArenaTerrain {
    /// The frame and hurdle layout `seed` chooses. A course, Rain's panels or
    /// Falling's banks take the hurdles' place when the visit has one.
    pub fn new(layout: Layout, seed: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let width = layout.bounds_max.x - layout.bounds_min.x;
        // One visiting duck, including on the widest and tallest displays.
        // Its 1.364 m radius fits the standard room 100 times across.
        let radius = 15.0 / 11.0;
        let mut hurdle = |fraction: f32| {
            let start = width * (fraction + rng.random_range(-0.015..0.015));
            Obstacle {
                start,
                end: start + width * 0.018,
                height: radius * rng.random_range(0.85..1.25),
            }
        };
        let first = hurdle(0.27);
        let last = hurdle(0.73);
        let pit_start = width * rng.random_range(0.465..0.48);
        // Every seed's layout depends on this draw order, so the direction
        // stays between the pit's start and its end.
        let direction = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
        let pit = Obstacle {
            start: pit_start,
            end: pit_start + width * rng.random_range(0.045..0.05),
            height: 0.0,
        };
        Self {
            seed,
            layout,
            width,
            radius,
            direction,
            obstacles: [first, pit, last],
            course: None,
            digits_face: None,
            course_revision: 0,
            course_body_slots: Vec::new(),
            soil_course: None,
            soil_supports: Vec::new(),
            soil_navigation_owners: Vec::new(),
            responsive_floor: None,
            drain_floor: None,
        }
    }

    pub fn render_position(&self, position: Vec2) -> Vec2 {
        Vec2::new((position.x - self.width * 0.5) * self.direction, position.y)
    }

    pub(super) fn spawn_position(&self) -> Vec2 {
        let course_pos = if let Some(course) = &self.course
            && let Some(portals) = course.portals
        {
            let top = self.layout.floor_y + course.surfaces[portals.entrance.surface].height;
            Vec2::new(portals.entrance.x, top + self.radius * 1.05)
        } else {
            Vec2::new(self.radius * 6.0, self.layout.floor_y + self.radius * 1.05)
        };
        self.render_position(course_pos)
    }

    pub fn panels_mut(&mut self) -> Option<&mut ResponsiveFloor> {
        self.responsive_floor.as_mut()
    }

    pub fn responsive_floor(&self) -> Option<&ResponsiveFloor> {
        self.responsive_floor.as_ref()
    }

    pub fn sync_responsive_floor(&mut self, floor: &ResponsiveFloor) {
        assert!(self.responsive_floor.is_some());
        self.responsive_floor = Some(floor.clone());
    }

    pub fn support_state(&self) -> crate::grass::SoilSupportState {
        if self.responsive_floor.is_some() {
            crate::grass::SoilSupportState::Responsive
        } else if self.drain_floor.is_some() {
            crate::grass::SoilSupportState::Drain
        } else {
            crate::grass::SoilSupportState::Course
        }
    }

    /// What the planner sees: the authored course, split by retained soil
    /// when there is any.
    pub(super) fn navigation(&self) -> Option<&planner::Course> {
        self.soil_course.as_ref().or(self.course.as_ref())
    }

    /// Physical `PhysicsId` assigned to `course.surfaces[surface_index]`.
    pub(crate) fn course_surface_entity(&self, surface_index: usize) -> PhysicsId {
        let slot = self
            .course_body_slots
            .get(surface_index)
            .copied()
            .unwrap_or(surface_index);
        canonical::course_surface(slot)
    }

    /// Maps a `canonical::COURSE` physics entity back to its current index in
    /// `course.surfaces` (falling back to the raw slot when no course body map
    /// is active, such as Falling's drain banks 0 and 1).
    pub(crate) fn surface_index_for_entity(&self, entity: PhysicsId) -> Option<usize> {
        let slot = canonical::course_surface_index(entity)?;
        if self.course_body_slots.is_empty() {
            Some(slot)
        } else {
            self.course_body_slots.iter().position(|&s| s == slot)
        }
    }

    /// The fixed bodies a character stands on: Rain's panels, the course's
    /// slabs or the hurdle layout. A drain-joined visit never needs this,
    /// because Falling's banks are already in the world it adopted.
    pub(super) fn insert_bodies(&self, world: &mut PhysicsWorld) {
        let pit = self.obstacles[1];
        let floor = self.layout.floor_y;
        let geometry = if let Some(responsive) = &self.responsive_floor {
            responsive.insert_panels(world);
            vec![]
        } else if let Some(course) = &self.course {
            course
                .surfaces
                .iter()
                .map(|surface| {
                    (
                        surface.start,
                        surface.end,
                        surface.bottom_y(floor, self.layout.bounds_min.y),
                        floor + surface.height,
                    )
                })
                .collect::<Vec<_>>()
        } else {
            vec![
                (
                    -self.radius * 8.0,
                    pit.start,
                    self.layout.bounds_min.y,
                    floor,
                ),
                (
                    pit.end,
                    self.width + self.radius * 8.0,
                    self.layout.bounds_min.y,
                    floor,
                ),
                (
                    self.obstacles[0].start,
                    self.obstacles[0].end,
                    floor,
                    floor + self.obstacles[0].height,
                ),
                (
                    self.obstacles[2].start,
                    self.obstacles[2].end,
                    floor,
                    floor + self.obstacles[2].height,
                ),
            ]
        };
        for (index, (start, end, bottom, top)) in geometry.into_iter().enumerate() {
            let entity = if self.course.is_some() {
                canonical::course_surface(index)
            } else {
                PhysicsId::new(canonical::HURDLES.start + index as u64)
            };
            let mut collider = ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                (end - start) * 0.5,
                (top - bottom) * 0.5,
            );
            collider.friction = 0.0;
            collider.restitution = 0.0;
            assert!(world.insert_body(
                BodyId::new(entity, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::Fixed,
                    position:
                        self.render_position(Vec2::new((start + end) * 0.5, (bottom + top) * 0.5)),
                    ..BodySpec::default()
                },
                &[collider],
            ));
        }
    }

    fn insert_course_surface_body(
        &self,
        world: &mut PhysicsWorld,
        index: usize,
        surface: planner::Surface,
    ) {
        let floor = self.layout.floor_y;
        let start = surface.start;
        let end = surface.end;
        let bottom = surface.bottom_y(floor, self.layout.bounds_min.y);
        let top = floor + surface.height;
        let entity = canonical::course_surface(index);
        let mut collider = ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            (end - start) * 0.5,
            (top - bottom) * 0.5,
        );
        collider.friction = 0.0;
        collider.restitution = 0.0;
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position:
                    self.render_position(Vec2::new((start + end) * 0.5, (bottom + top) * 0.5)),
                ..BodySpec::default()
            },
            &[collider],
        ));
    }

    /// Synchronizes `canonical::COURSE` fixed bodies in `world` after a live
    /// `Digits` course updates, preserving the exact physical body slot of
    /// every unchanged surface even when `course.surfaces` shrinks so Rapier
    /// keeps live ground contacts and ledge attachments intact.
    pub(super) fn replace_course_bodies(
        &mut self,
        world: &mut PhysicsWorld,
        old_surfaces: &[planner::Surface],
    ) {
        let old_slots: Vec<usize> = if self.course_body_slots.len() == old_surfaces.len() {
            self.course_body_slots.clone()
        } else {
            (0..old_surfaces.len()).collect()
        };
        let Some(new_surfaces) = self.course.as_ref().map(|c| c.surfaces.clone()) else {
            for slot in old_slots {
                world.remove_entity(canonical::course_surface(slot));
            }
            self.course_body_slots.clear();
            return;
        };

        let mut old_kept = vec![false; old_surfaces.len()];
        let mut new_slots: Vec<Option<usize>> = vec![None; new_surfaces.len()];
        let mut slot_in_use = [false; planner::MAX_SURFACES];

        // 1. Keep the exact existing physical body slot for every surviving surface.
        for (ni, &new_s) in new_surfaces.iter().enumerate() {
            if let Some(oi) = old_surfaces.iter().enumerate().position(|(oi, &old_s)| {
                !old_kept[oi] && planner::courses_2d::same_surface(old_s, new_s)
            }) {
                let slot = old_slots[oi];
                old_kept[oi] = true;
                new_slots[ni] = Some(slot);
                slot_in_use[slot] = true;
            }
        }

        // 2. Remove physical bodies ONLY for surfaces that actually vanished.
        for (oi, &kept) in old_kept.iter().enumerate() {
            if !kept {
                world.remove_entity(canonical::course_surface(old_slots[oi]));
            }
        }

        // 3. Allocate the lowest free physical slot for each newly added surface.
        let mut final_slots = Vec::with_capacity(new_surfaces.len());
        for (ni, &new_s) in new_surfaces.iter().enumerate() {
            if let Some(slot) = new_slots[ni] {
                final_slots.push(slot);
            } else {
                let slot = slot_in_use
                    .iter()
                    .position(|&used| !used)
                    .expect("MAX_SURFACES bounds active course surfaces");
                slot_in_use[slot] = true;
                self.insert_course_surface_body(world, slot, new_s);
                final_slots.push(slot);
            }
        }
        self.course_body_slots = final_slots;
    }

    pub(super) fn panel_spawn_y(&self, x: f32) -> f32 {
        let floor = self.responsive_floor.as_ref().unwrap();
        let slope = (floor.opening * floor.shape.max_drop)
            / (floor.shape.half_width - floor.opening * floor.shape.max_gap);
        floor.shape.surface_y(f64::from(x), floor.opening) as f32
            + self.radius * (1.0 + slope * slope).sqrt() as f32
            + self.radius * 0.05
    }

    /// What holds a foot at world `x`: the top of the surface under it, or
    /// nothing over the pit, a panel's opening, the drain or beyond the view.
    /// Retained soil never raises a surface, so it adds nothing here.
    pub fn support_at(&self, x: f32) -> Option<f32> {
        let layout = self.layout;
        if x < layout.bounds_min.x || x > layout.bounds_max.x {
            return None;
        }
        if let Some(floor) = &self.responsive_floor {
            return (f64::from(x.abs()) > floor.opening * floor.shape.max_gap)
                .then(|| floor.shape.surface_y(f64::from(x), floor.opening) as f32);
        }
        if let Some(drain) = self.drain_floor {
            return drain
                .slabs()
                .find(|(min, max)| min.x <= x && x <= max.x)
                .map(|(_, max)| max.y);
        }
        // The course and the hurdles run from 0 to `width` and are mirrored
        // by `direction`, as `insert_bodies` places them.
        let local = x * self.direction + self.width * 0.5;
        let floor = layout.floor_y;
        let (ground, raised) = if let Some(course) = &self.course {
            let raised = course
                .surfaces
                .iter()
                .filter(|surface| surface.start <= local && local <= surface.end)
                .map(|surface| floor + surface.height)
                .fold(f32::NEG_INFINITY, f32::max);
            (None, raised)
        } else {
            let [first, pit, last] = self.obstacles;
            let raised = [first, last]
                .into_iter()
                .filter(|hurdle| hurdle.start <= local && local <= hurdle.end)
                .map(|hurdle| floor + hurdle.height)
                .fold(f32::NEG_INFINITY, f32::max);
            (
                (local < pit.start || local > pit.end).then_some(floor),
                raised,
            )
        };
        let top = ground.map_or(raised, |ground| ground.max(raised));
        top.is_finite().then_some(top)
    }

    pub fn door_floor(&self, local_x: f32) -> f32 {
        self.responsive_floor
            .as_ref()
            .map_or(self.layout.floor_y, |floor| {
                floor.shape.surface_y(
                    f64::from(self.render_position(Vec2::new(local_x, 0.0)).x),
                    floor.opening,
                ) as f32
            })
    }

    pub(super) fn advance_panels(
        &mut self,
        world: Option<&mut PhysicsWorld>,
        panels: PanelAuthority,
        hull: Option<(Vec2, f64)>,
    ) {
        if let Some(floor) = &mut self.responsive_floor {
            if panels == PanelAuthority::Visit {
                floor.step_dry(f64::from(DT), hull);
            }
            if let Some(world) = world {
                floor.move_panels(world);
            }
        }
    }

    pub(super) fn synchronize_soil(&mut self, soil: Option<&mut crate::grass::SoilHabitat>) {
        self.soil_supports.clear();
        self.soil_course = None;
        self.soil_navigation_owners.clear();
        if let Some(soil) = soil {
            let state = self.support_state();
            soil.set_surfaces(crate::grass::surfaces::terrain(self), state);
            // Only retained material on the actual fixed course inherits course
            // identity. Drain/panel contacts and foreign bodies keep their own rules.
            if state == crate::grass::SoilSupportState::Course
                && let Some(course) = &self.course
            {
                let cell = soil.cell();
                let portal = course.is_portal_course();
                let patches: Vec<_> = soil
                    .quads()
                    .into_iter()
                    .filter_map(|q| {
                        let min = q[0];
                        let max = q[2];
                        let a = min.x * self.direction + self.width * 0.5;
                        let b = max.x * self.direction + self.width * 0.5;
                        course
                            .surfaces
                            .iter()
                            .position(|s| {
                                (!portal || s.bottom.is_none())
                                    // The layer is inset, so retained material
                                    // fills the surface's own top rows: its top
                                    // is the surface line, never above it.
                                    && s.start <= a.min(b) + 0.01
                                    && a.max(b) <= s.end + 0.01
                                    && min.y
                                        >= self.layout.floor_y + s.height
                                            - cell * crate::grass::SOIL_DEPTH_CELLS as f32
                                            - 0.01
                                    && max.y <= self.layout.floor_y + s.height + 0.01
                            })
                            .map(|owner| (owner, min, max, a.min(b), a.max(b)))
                    })
                    .collect();
                if portal {
                    // On 2D portal courses, inset floor soil never changes slab
                    // bottoms, divider walls, or canonical surface indices that
                    // portals and waypoints reference. Keep the original 2D
                    // course verbatim and attach soil contact boxes to their
                    // canonical ground-column owners.
                    for (owner, min, max, _, _) in &patches {
                        self.soil_supports.push((*owner, *min, *max));
                    }
                    self.soil_navigation_owners = (0..course.surfaces.len()).collect();
                    self.soil_course = Some(course.clone());
                } else {
                    // Split only at actual material edges. Keeping one bank
                    // at a single raised height invents support beyond a patch.
                    // Stable left-to-right order retains deterministic planning.
                    const MAX_SOIL_NAV_SURFACES: usize = 64;
                    let mut navigation = course.clone();
                    navigation.surfaces.clear();
                    let mut owners = Vec::new();
                    for (owner, surface) in course.surfaces.iter().enumerate() {
                        let mut edges = vec![surface.start, surface.end];
                        for (index, _, _, a, b) in &patches {
                            if *index == owner {
                                // A soil edge can lie a fraction of a millimeter
                                // beyond its support after rounding. Keep the course's
                                // exact endpoints when splitting the surface.
                                edges.extend([*a, *b].into_iter().filter(|&edge| {
                                    edge > surface.start + 0.01 && edge < surface.end - 0.01
                                }));
                            }
                        }
                        edges.sort_by(f32::total_cmp);
                        edges.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                        for pair in edges.windows(2) {
                            let x = (pair[0] + pair[1]) * 0.5;
                            let height = patches
                                .iter()
                                .filter(|(i, _, _, a, b)| *i == owner && *a <= x && x <= *b)
                                .map(|(_, _, max, _, _)| max.y - self.layout.floor_y)
                                .fold(surface.height, f32::max);
                            if let Some(previous) = navigation.surfaces.last_mut()
                                && owners.last() == Some(&owner)
                                && (previous.height - height).abs() < 0.01
                            {
                                previous.end = pair[1];
                            } else {
                                navigation.surfaces.push(planner::Surface {
                                    start: pair[0],
                                    end: pair[1],
                                    height,
                                    bottom: surface.bottom,
                                    digit: surface.digit,
                                });
                                owners.push(owner);
                            }
                        }
                    }
                    // A real sliver remains collision geometry, but is not a
                    // safe landing interval. Plan across it to a measured-size
                    // foothold instead of repeatedly selecting an impossible hop:
                    // `planner::plan` refuses a surface narrower than three radii
                    // as a takeoff as well as a landing, so a runner left standing
                    // on one could never plan its way off it.
                    //
                    // Dropping it does leave the planner blind to solid material,
                    // which `supported_surface` then reads as debris. An inset
                    // layer never raises a surface, so nothing reaches this; see
                    // `clock_grass_contract_navigation_never_hides_material_from_the_planner`,
                    // which fails if some later habitat mounds material again.
                    let viable: Vec<_> = navigation
                        .surfaces
                        .into_iter()
                        .zip(owners)
                        .filter(|(s, _)| s.end - s.start > self.radius * 3.0)
                        .collect();
                    let (surfaces, owners): (Vec<_>, Vec<_>) = viable.into_iter().unzip();
                    navigation.surfaces = surfaces;
                    if !navigation.surfaces.is_empty()
                        && navigation.surfaces.len() <= MAX_SOIL_NAV_SURFACES
                    {
                        for (index, s) in navigation.surfaces.iter().enumerate() {
                            for (owner, min, max, a, b) in &patches {
                                if owners[index] == *owner
                                    && s.start < *b
                                    && *a < s.end
                                    && (s.height - (max.y - self.layout.floor_y)).abs() < 0.01
                                {
                                    self.soil_supports.push((index, *min, *max));
                                }
                            }
                        }
                        self.soil_navigation_owners = owners;
                        self.soil_course = Some(navigation);
                    }
                }
            }
        }
    }
}
