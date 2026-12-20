use super::*;
use crate::digits::DisplaySnapshot;

pub const BEAM_HALF_WIDTH: f32 = 2.1;

/// Project the face's cells onto x: a lane must pass every row of the face.
/// The tanks arrive before any shell flies, so the face is whole.
fn ink(layout: Layout, display: DisplaySnapshot) -> Vec<[f32; 2]> {
    super::digits::cells(layout, display, [None; crate::DIGIT_SLOT_COUNT])
        .into_iter()
        .map(|cell| [cell.center.x - cell.half, cell.center.x + cell.half])
        .collect()
}

pub fn clear(layout: Layout, display: DisplaySnapshot, scale: f32, x: f32) -> bool {
    let half = BEAM_HALF_WIDTH * scale + layout.pitch * 0.05;
    ink(layout, display)
        .iter()
        .all(|span| x + half <= span[0] || x - half >= span[1])
}

/// What the tanks' lanes and the hills need not be clear of: the floor, the
/// event's own bodies, and a stranded spaceling with its perch, which its
/// beam lifts out as the hills rise.
fn excluded(world: Option<&PhysicsWorld>, extra_excluded: &[PhysicsId]) -> Vec<PhysicsId> {
    let mut ids: Vec<PhysicsId> = world
        .into_iter()
        .flat_map(PhysicsWorld::entity_ids)
        .filter(|id| {
            canonical::ARENA_FLOOR.contains(&id.value())
                || canonical::TANKS.contains(&id.value())
                || canonical::TANKS_DIGITS.contains(&id.value())
                || canonical::STRANDED.contains(&id.value())
                || canonical::STRANDED_THRUSTER.contains(&id.value())
                || canonical::STRANDED_PERCHES.contains(&id.value())
        })
        .collect();
    ids.extend_from_slice(extra_excluded);
    ids
}

pub fn lanes(
    layout: Layout,
    display: DisplaySnapshot,
    world: Option<&PhysicsWorld>,
    scale: f32,
) -> Option<[f32; 2]> {
    lanes_excluding(layout, display, world, scale, &[])
}

fn lanes_excluding(
    layout: Layout,
    display: DisplaySnapshot,
    world: Option<&PhysicsWorld>,
    scale: f32,
    extra_excluded: &[PhysicsId],
) -> Option<[f32; 2]> {
    // Leave rounding room when the chosen world x travels through native units.
    let half = BEAM_HALF_WIDTH * scale + layout.pitch * 0.05 + 0.01;
    // A lane runs through a gap in the face, never beside it. Every reading
    // in every font leaves each half at least two gaps, and no resident that
    // may share the arena with Tanks stands in them: the spider, the crows
    // and a visit keep Tanks out, soil or a fixture's ball standing over the
    // floor stands where the hills would, which keeps it out too, and the
    // lanes need not be clear of a stranded spaceling.
    let left = layout.face_origin.x;
    let right = -layout.face_origin.x;
    let mut blocked = ink(layout, display);
    blocked.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut free = Vec::new();
    let mut start = left;
    for [low, high] in blocked {
        if low - half > start {
            free.push([start, (low - half).min(right)]);
        }
        start = start.max(high + half);
    }
    if start < right {
        free.push([start, right]);
    }
    let excluded = excluded(world, extra_excluded);
    let candidates: [Option<f32>; 2] = std::array::from_fn(|slot| {
        let direction = if slot == 0 { -1.0 } else { 1.0 };
        free.iter()
            .filter_map(|&[a, b]| {
                let low = if slot == 0 { a } else { a.max(6.0 * scale) };
                let high = if slot == 0 { b.min(-6.0 * scale) } else { b };
                if high < low {
                    return None;
                }
                let x = (direction * LANDING_X * scale).clamp(low, high);
                let bottom = layout.floor_y + 0.1065;
                let top = layout.bounds_max.y;
                if world.is_some_and(|w| {
                    !w.current_cuboid_is_clear(
                        Vec2::new(x, (bottom + top) * 0.5),
                        0.0,
                        Vec2::new(half, (top - bottom) * 0.5),
                        CollisionGroups::ALL,
                        &excluded,
                    )
                }) {
                    return None;
                }
                Some(((x - direction * LANDING_X * scale).abs(), x))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, x)| x)
    });
    Some([candidates[0]?, candidates[1]?])
}

/// How high over the floor the duel's origin stands, in the duel's meters.
const ORIGIN: f32 = 12.0;
/// How high over the floor the hills reach, in the duel's meters: Scorched
/// Earth's hills crest at most 0.1 m over the duel's origin.
const HILLS_TOP: f32 = ORIGIN + 0.1;

/// Full-width terrain at the camera's scale, with two supported, unobstructed
/// transport lanes. The tanks are their own size on every display, so a
/// display whose hills would not stand wholly under the field's top, 0.85 m
/// under the face's underside, has no Tanks. Nor has a room more
/// than 160 pitches tall, 640 m, as on a display of 1:4 or narrower, which
/// would draw its tanks too small.
pub fn placement(
    layout: Layout,
    display: DisplaySnapshot,
    world: Option<&PhysicsWorld>,
) -> Option<Placement> {
    placement_excluding(layout, display, world, &[])
}

pub fn placement_excluding(
    layout: Layout,
    display: DisplaySnapshot,
    world: Option<&PhysicsWorld>,
    extra_excluded: &[PhysicsId],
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
    if world.is_some_and(|w| {
        !w.current_cuboid_is_clear(
            (low + high) * 0.5,
            0.0,
            (high - low) * 0.5,
            CollisionGroups::ALL,
            &excluded(world, extra_excluded),
        )
    }) {
        return None;
    }
    let spawn_x =
        lanes_excluding(layout, display, world, scale, extra_excluded)?.map(|x| x / scale);
    let mut place = Placement::new(canonical::TANKS, BUDGET);
    place.scale = scale;
    place.origin = Vec2::new(0.0, layout.floor_y + ORIGIN * scale);
    place.terrain_width = terrain_width;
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
