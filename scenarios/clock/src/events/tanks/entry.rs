use super::*;

pub const BEAM_HALF_WIDTH: f32 = 2.1;

/// What the tanks' below-face beam-down landing lanes need not be clear of:
/// the floor, the event's own bodies, Spider's room frame and digit proxies
/// (which tanks never collide with), crows (whose ground excursions immediately
/// lift off when Tanks starts), and a stranded spaceling with its perch, which
/// its beam lifts out as the hills rise. Spider's physical body is deliberately
/// kept in lane checks so a tank never beams down on top of a floor Spider.
fn lane_excluded(world: Option<&PhysicsWorld>, outgoing: &[PhysicsId]) -> Vec<PhysicsId> {
    world
        .into_iter()
        .flat_map(PhysicsWorld::entity_ids)
        .filter(|id| {
            canonical::ARENA_FLOOR.contains(&id.value())
                || canonical::TANKS.contains(&id.value())
                || canonical::TANKS_DIGITS.contains(&id.value())
                || canonical::SPIDER_FRAME.contains(&id.value())
                || canonical::SPIDER_SURFACES.contains(&id.value())
                || canonical::CROW.contains(&id.value())
                || canonical::CROW_PERCHES.contains(&id.value())
                || canonical::CROW_DIGITS.contains(&id.value())
                || canonical::STRANDED.contains(&id.value())
                || canonical::STRANDED_THRUSTER.contains(&id.value())
                || canonical::STRANDED_PERCHES.contains(&id.value())
        })
        .chain(outgoing.iter().copied())
        .collect()
}

/// What the rising hills sweep need not be clear of: everything in
/// [`lane_excluded`] plus Spider's dynamic body (rising hills smoothly lift a
/// floor Spider while [`lanes`] still steers tank landings clear of it).
fn hill_excluded(world: Option<&PhysicsWorld>, outgoing: &[PhysicsId]) -> Vec<PhysicsId> {
    let mut ids = lane_excluded(world, outgoing);
    if let Some(w) = world {
        ids.extend(
            w.entity_ids()
                .filter(|id| canonical::SPIDER.contains(&id.value())),
        );
    }
    ids
}

/// Below-face landing x coordinates for both tanks, preferring `±LANDING_X`
/// and staying strictly clear of the frame, AM/PM, any live floor residents
/// below the standing digits, and (when `seed` is provided) high hill crests
/// whose landing hull top would encroach on the standing digits.
fn lanes(
    layout: Layout,
    world: Option<&PhysicsWorld>,
    place: &mut Placement,
    seed: Option<u64>,
    excluded: &[PhysicsId],
) -> Option<[f32; 2]> {
    let scale = place.scale;
    let half = BEAM_HALF_WIDTH * scale + 0.01;
    let left_edge = (layout.bounds_min.x + layout.frame_width + half).max(layout.face_origin.x);
    // Stay left of the AM/PM block (which hangs below row 0 near the right
    // edge of the face) so 12-hour landings never overlap AM/PM pixels.
    let meridiem_left = layout.face_origin.x + 28.0 * layout.pitch - half;
    let right_edge = (layout.bounds_max.x - layout.frame_width - half).min(meridiem_left);
    let bottom = layout.floor_y + 0.1065;
    let top = super::digits::bottom(layout);
    if top <= bottom {
        return None;
    }
    let landing_ceiling = top - (super::rebuild::ABOVE_HULL + super::BEAM_FACE_MARGIN) * scale;
    let mut is_valid = |x: f32| {
        let clear = world.is_none_or(|w| {
            w.current_cuboid_is_clear(
                Vec2::new(x, (bottom + top) * 0.5),
                0.0,
                Vec2::new(half, (top - bottom) * 0.5),
                CollisionGroups::ALL,
                excluded,
            )
        });
        if !clear {
            return false;
        }
        if let Some(seed) = seed {
            place.spawn_x = [x / scale, x / scale];
            if place.landing_positions(seed)[0].y > landing_ceiling {
                return false;
            }
        }
        true
    };
    let mut candidates = [None, None];
    for (slot, chosen) in candidates.iter_mut().enumerate() {
        let (low, high, preferred) = if slot == 0 {
            (left_edge, -6.0 * scale, -LANDING_X * scale)
        } else {
            (6.0 * scale, right_edge, LANDING_X * scale)
        };
        if high < low {
            return None;
        }
        let target = preferred.clamp(low, high);
        if is_valid(target) {
            *chosen = Some(target);
            continue;
        }
        let step = 1.0 * scale;
        let max_steps = ((high - low) / step).ceil() as usize + 1;
        'search: for offset in 1..=max_steps {
            let delta = offset as f32 * step;
            for candidate in [target - delta, target + delta] {
                if (low..=high).contains(&candidate) && is_valid(candidate) {
                    *chosen = Some(candidate);
                    break 'search;
                }
            }
        }
    }
    Some([candidates[0]?, candidates[1]?])
}

/// How high over the floor the duel's origin stands, in the duel's meters.
const ORIGIN: f32 = 12.0;
/// How high over the floor the hills reach, in the duel's meters: Scorched
/// Earth's hills crest at most 0.1 m over the duel's origin.
const HILLS_TOP: f32 = ORIGIN + 0.1;

/// Full-width terrain at the camera's scale, with two supported, unobstructed
/// below-face transport lanes. The tanks are their own size on every display,
/// so a display whose hills would not stand wholly under the field's top,
/// 0.85 m under the face's underside, has no Tanks. Nor has a room more
/// than 160 pitches tall, 640 m, as on a display of 1:4 or narrower, which
/// would draw its tanks too small. When `seed` is given, each chosen landing's
/// seeded hill height plus hull and margin must also stay strictly below the
/// standing digits.
pub fn placement(
    layout: Layout,
    world: Option<&PhysicsWorld>,
    seed: Option<u64>,
) -> Option<Placement> {
    placement_excluding(layout, world, seed, &[])
}

pub fn placement_excluding(
    layout: Layout,
    world: Option<&PhysicsWorld>,
    seed: Option<u64>,
    outgoing: &[PhysicsId],
) -> Option<Placement> {
    // The duel is in meters, as the room is.
    let scale = 1.0;
    let width = layout.bounds_max.x - layout.bounds_min.x - 2.0 * layout.frame_width;
    if layout.pitch * 160.0 < layout.room_height()
        || layout.floor_y + HILLS_TOP * scale > super::field_top(layout)
    {
        return None;
    }
    let terrain_width = (width / (0.5 * scale)).ceil() as u32 + 2;
    if terrain_width > scenario_scorched_earth::host::MAX_TERRAIN_WIDTH {
        return None;
    }
    let low = Vec2::new(-width * 0.5, layout.floor_y + 0.1065);
    let high = Vec2::new(width * 0.5, layout.floor_y + HILLS_TOP * scale);
    let hill_excl = hill_excluded(world, outgoing);
    if world.is_some_and(|w| {
        !w.current_cuboid_is_clear(
            (low + high) * 0.5,
            0.0,
            (high - low) * 0.5,
            CollisionGroups::ALL,
            &hill_excl,
        )
    }) {
        return None;
    }
    let lane_excl = lane_excluded(world, outgoing);
    let mut place = Placement::new(canonical::TANKS, BUDGET);
    place.scale = scale;
    place.origin = Vec2::new(0.0, layout.floor_y + ORIGIN * scale);
    place.terrain_width = terrain_width;
    place.terrain_collision_groups = CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE);
    let spawn_x = lanes(layout, world, &mut place, seed, &lane_excl)?.map(|x| x / scale);
    place.spawn_x = spawn_x;
    place.reserved_grains = 2 * DIRT_PER_TANK;
    // A shell flies on in front of the face until it leaves the frame.
    let edge = terrain_width as f32 * 0.25 + 5.0;
    place.bounds = Bounds {
        min: Vec2::new(-edge, -40.0),
        max: Vec2::new(edge, (layout.canopy_y - place.origin.y) / scale),
    };
    Some(place)
}

/// Below-face tank placement directly onto an active Duck visit's course
/// platforms (`no_terrain = true`). Scans left and right halves for flat,
/// continuous platform footing below the standing digits with clear beam-down
/// lanes; returns `None` when the Duck's current course has no suitable landing
/// shelves so Tanks cleanly skips/waits for this run.
pub fn placement_on_duck_terrain(
    layout: Layout,
    world: Option<&PhysicsWorld>,
    duck_terrain: &crate::events::duck::ArenaTerrain,
    _seed: Option<u64>,
    outgoing: &[PhysicsId],
) -> Option<Placement> {
    let scale = 1.0;
    let width = layout.bounds_max.x - layout.bounds_min.x - 2.0 * layout.frame_width;
    let face_bottom = super::digits::bottom(layout);
    if layout.pitch * 160.0 < layout.room_height() || face_bottom <= layout.floor_y + 4.0 * scale {
        return None;
    }
    let terrain_width = (width / (0.5 * scale)).ceil() as u32 + 2;
    if terrain_width > scenario_scorched_earth::host::MAX_TERRAIN_WIDTH {
        return None;
    }
    let half = BEAM_HALF_WIDTH * scale + 0.01;
    let left_edge = (layout.bounds_min.x + layout.frame_width + half).max(layout.face_origin.x);
    let meridiem_left = layout.face_origin.x + 28.0 * layout.pitch - half;
    let right_edge = (layout.bounds_max.x - layout.frame_width - half).min(meridiem_left);
    let hull_offset = (super::rebuild::RESTS + 0.25) * scale;
    let landing_ceiling = face_bottom
        - (hull_offset + (super::rebuild::ABOVE_HULL + super::BEAM_FACE_MARGIN) * scale);
    let mut excluded = lane_excluded(world, outgoing);
    if let Some(w) = world {
        excluded.extend(w.entity_ids().filter(|id| {
            let v = id.value();
            canonical::DUCK.contains(&v)
                || canonical::FLAPS.contains(&v)
                || canonical::ENTRANCE_WALL.contains(&v)
                || canonical::FAR_WALL.contains(&v)
        }));
    }
    let duck_x = world
        .and_then(|w| {
            w.motion(BodyId::new(
                PhysicsId::new(canonical::DUCK.start),
                BodyRole::PRIMARY,
            ))
        })
        .map(|m| m.position.x);

    let check_site = |x: f32, avoid_duck: bool| -> Option<f32> {
        if avoid_duck && duck_x.is_some_and(|dx| (x - dx).abs() < half + 2.0) {
            return None;
        }
        let samples = [-half, -half * 0.5, 0.0, half * 0.5, half];
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for offset in samples {
            let y = duck_terrain.support_at(x + offset)?;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        if max_y - min_y > 0.15 || max_y > landing_ceiling {
            return None;
        }
        let corridor_bottom = max_y + 0.15;
        let corridor_top = face_bottom - 0.1;
        if corridor_top <= corridor_bottom {
            return None;
        }
        let clear = world.is_none_or(|w| {
            w.current_cuboid_is_clear(
                Vec2::new(x, (corridor_bottom + corridor_top) * 0.5),
                0.0,
                Vec2::new(half, (corridor_top - corridor_bottom) * 0.5),
                CollisionGroups::ALL,
                &excluded,
            )
        });
        clear.then_some(max_y)
    };

    let find_slot = |low: f32, high: f32, preferred: f32| -> Option<(f32, f32)> {
        if high < low {
            return None;
        }
        let target = preferred.clamp(low, high);
        let step = 1.0 * scale;
        let max_steps = ((high - low) / step).ceil() as usize + 1;
        for avoid_duck in [true, false] {
            if let Some(y) = check_site(target, avoid_duck) {
                return Some((target, y));
            }
            for offset in 1..=max_steps {
                let delta = offset as f32 * step;
                for candidate in [target - delta, target + delta] {
                    if (low..=high).contains(&candidate)
                        && let Some(y) = check_site(candidate, avoid_duck)
                    {
                        return Some((candidate, y));
                    }
                }
            }
        }
        None
    };

    let (left_x, left_y) = find_slot(left_edge, -6.0 * scale, -LANDING_X * scale)?;
    let (right_x, right_y) = find_slot(6.0 * scale, right_edge, LANDING_X * scale)?;

    let mut place = Placement::new(canonical::TANKS, BUDGET);
    place.scale = scale;
    place.origin = Vec2::new(0.0, layout.floor_y + ORIGIN * scale);
    place.terrain_width = terrain_width;
    place.no_terrain = true;
    place.spawn_x = [left_x / scale, right_x / scale];
    place.spawn_y = Some([
        (left_y + hull_offset - place.origin.y) / scale,
        (right_y + hull_offset - place.origin.y) / scale,
    ]);
    place.reserved_grains = 2 * DIRT_PER_TANK;
    let edge = terrain_width as f32 * 0.25 + 5.0;
    place.bounds = Bounds {
        min: Vec2::new(-edge, -40.0),
        max: Vec2::new(edge, (layout.canopy_y - place.origin.y) / scale),
    };
    Some(place)
}
