//! What the shells knock off the face, from the burst to the return home.
//!
//! A shell that bursts on the face knocks loose the lit digit cells beside the
//! spot it struck. Each becomes a solid block in the duel. It carries its
//! digit surface with it and can take a shot or land on a tank. Tanks keeps
//! the digit until its cells are home. The face draws only its dim anchors.
//! Tanks draws the cells that still stand and those that lie loose. When the
//! digit's reading changes, and when the fight ends, its cells fly home by
//! Explosion's return, over a time of their own.
use super::*;
use crate::{
    DIGIT_SLOT_COUNT, GridCell, SegmentRepresentation, SegmentState,
    digit_surfaces::{
        CELL_HALF, Footprint, GRID_CELLS, Glyph, Retirement, SlotIds, SurfaceId, SurfaceLedger,
        SurfacePose, SurfaceSource, bit,
    },
    digits::{self, DisplaySnapshot},
    events::explosion::{
        Cell as Flying, Home,
        reassembly::{Destination, Piece, Reassembly, Scope},
    },
    fonts::CellMask,
};
use engine_material::ROCK;
use engine_rapier::world::{
    BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    loading::{ContactSource, RegionId},
};
use rand::{Rng, SeedableRng, rngs::StdRng};

mod contact;

/// How long a digit's cells take to fly home, 1.5 s.
pub(super) const RETURN_TICKS: u64 = 90;

/// The most cells loose at once, which is the room Tanks keeps for them in
/// the arena.
pub const MAX_LOOSE: usize = 12;
/// A cell can split into quarters, and a quarter into four chips.
const MAX_SPLITS: u32 = 2;
pub const MAX_BLOCKS: usize = 4usize.pow(MAX_SPLITS) * MAX_LOOSE;
const _: () =
    assert!(GRID_CELLS - MAX_LOOSE + MAX_BLOCKS <= crate::events::explosion::MAX_EXPLOSION_CELLS);
/// How far from a burst the cells it knocks loose stand, in pitches: the cell
/// it struck and those beside the spot, but not the cells beyond them.
const REACH: f32 = 1.2;
/// How fast a loose cell leaves the face upward, besides the burst's push, in
/// pitches a second.
const HOP: f32 = 0.5;

fn body(index: usize) -> BodyId {
    BodyId::new(
        PhysicsId::new(canonical::TANKS_CELLS.start + index as u64),
        BodyRole::PRIMARY,
    )
}

/// What the face draws in `slot` when it reads `display`.
fn glyph(display: DisplaySnapshot, slot: usize) -> Glyph {
    let mut segments = digits::create_segments();
    digits::apply_snapshot(&mut segments, display);
    Glyph::anchored(&segments, slot)
}

fn in_slot(slot: usize) -> impl Fn(&&mut SegmentState) -> bool {
    move |segment| usize::from(segment.id.digit_slot) == slot
}

/// A surface's pose on a square block `side` across.
fn block_pose(
    layout: Layout,
    position: Vec2,
    angle: f32,
    side: f32,
    source: SurfaceSource,
    body: Option<BodyId>,
    departing: bool,
) -> SurfacePose {
    let half = side * 0.5 / layout.pitch;
    SurfacePose {
        origin: position,
        angle,
        scale: layout.pitch,
        footprint: Footprint {
            min: Vec2::splat(-half),
            max: Vec2::splat(half),
        },
        source,
        body,
        departing,
        opacity: 1.0,
        clip: None,
    }
}

/// A lit cell a shell knocked off the face, lying loose in the arena.
#[derive(Clone, Debug)]
struct Block {
    home: Home,
    surface: SurfaceId,
    /// Lives only as long as this particular body, even if its slot is reused.
    contact: ContactSource,
    side: f32,
    /// The first strike's site, and the work left after pushing.
    /// The smallest pieces do not split again.
    crack: Option<Crack>,
    position: Vec2,
    angle: f32,
    /// Dynamic actors this freshly detached overlap block is passing through
    /// until their shapes separate, avoiding depenetration spikes.
    clearing: Vec<PhysicsId>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Crack {
    depth: u32,
    local: Vec2,
    work: f32,
}

fn insert_block(
    world: &mut PhysicsWorld,
    index: usize,
    side: f32,
    motion: BodyMotion,
) -> ContactSource {
    let half = side * 0.5;
    let id = body(index);
    let shape = ColliderId::new(id.entity, ColliderRole::PRIMARY, 0);
    let mut collider = ColliderSpec::cuboid(shape, half, half);
    // Ordinary solid membership lets the solver, support probes, plotted arcs,
    // actual shells, and the spider body meet the same square, while excluding
    // `SPIDER_SURFACE` so loose blocks never double-hit spider digit proxies.
    collider.collision_groups = CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE);
    collider.density = ROCK.density;
    collider.friction = 1.0;
    collider.restitution = 0.0;
    assert!(world.insert_body(
        id,
        BodySpec {
            position: motion.position,
            angle: motion.angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
            linear_damping: 0.2,
            angular_damping: 2.0,
            ccd_enabled: true,
            ..BodySpec::default()
        },
        &[collider]
    ));
    let region = world
        .create_loading_region(
            RegionId {
                entity: id.entity,
                part: 0,
            },
            id,
        )
        .expect("room for the loose cells alongside the duel");
    let contact = ContactSource { region, patch: 0 };
    world
        .bind_loading_collider(shape, contact)
        .expect("a loose cell's own collider");
    contact
}

/// A damaged digit's way home: its cells, from wherever they are, flying to
/// what the slot reads now.
struct Return {
    reassembly: Reassembly,
    cells: Vec<Flying>,
    pieces: Vec<Option<Piece>>,
    tick: u64,
}

/// A digit the shells have damaged, which Tanks holds until it is whole.
struct Wreck {
    /// What the slot read when its first cell came loose.
    glyph: Glyph,
    /// Last `(font, digit)` confirmed to match `glyph`, avoiding per-tick
    /// segment allocation while the clock reading has not changed.
    checked_display: Option<(engine_common::ClockFont, Option<u8>)>,
    /// The surfaces of its cells that still stand.
    standing: SlotIds,
    /// Its cells that lie loose.
    loose: CellMask,
    way_home: Option<Return>,
}

impl Wreck {
    /// The cells that still stand where they belong.
    fn stands(&self) -> CellMask {
        CellMask(self.glyph.mask.0 & !self.loose.0)
    }
}

/// The cells the shells have knocked off the face, and the digits they came
/// from.
pub struct Damage {
    wrecks: [Option<Wreck>; DIGIT_SLOT_COUNT],
    // The first slots carry the original markings. Grow the rest only as
    // cells split, reusing slots freed when a digit starts home.
    blocks: Vec<Option<Block>>,
    pitch: f32,
    rng: StdRng,
    knocked_loose: u32,
}

impl Damage {
    pub fn new(seed: u64, pitch: f32) -> Self {
        Self {
            wrecks: Default::default(),
            blocks: vec![None; MAX_LOOSE],
            pitch,
            // Its own stream, so the blocks never move the duel's.
            rng: StdRng::seed_from_u64(seed ^ 0x4b4e_4f43_4b45_4400),
            knocked_loose: 0,
        }
    }

    /// How many cells the shells have knocked loose.
    pub fn knocked_loose(&self) -> u32 {
        self.knocked_loose
    }

    /// The cells loose now, by the cell each came from, and their blocks.
    #[cfg(test)]
    pub fn blocks(&self) -> Vec<(Home, BodyId)> {
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| block.as_ref().map(|block| (block.home, body(index))))
            .collect()
    }

    /// The cells of a damaged digit that lie loose.
    #[cfg(test)]
    pub fn loose_cells(&self, slot: usize) -> CellMask {
        self.wrecks[slot]
            .as_ref()
            .map_or(CellMask(0), |wreck| wreck.loose)
    }

    /// Whether every cell is where the face draws it.
    pub fn whole(&self) -> bool {
        self.wrecks.iter().all(Option::is_none)
    }

    /// The cells that still stand in each digit Tanks holds, none while its
    /// cells fly home. A digit the face draws whole has none here.
    pub fn standing(&self) -> [Option<CellMask>; DIGIT_SLOT_COUNT] {
        std::array::from_fn(|slot| {
            self.wrecks[slot]
                .as_ref()
                .map(|wreck| match wreck.way_home {
                    Some(_) => CellMask(0),
                    None => wreck.stands(),
                })
        })
    }

    /// Knocks loose the lit cells beside a shell's `burst` on the face, as
    /// long as each digit can spare them: none of its segments loses more than
    /// half its cells, and no more than `MAX_LOOSE` lie loose at once. Each
    /// block flies off the burst and on along the shell's `velocity`.
    #[allow(clippy::too_many_arguments)]
    pub fn knock_loose(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &mut [SegmentState],
        surfaces: &mut SurfaceLedger,
        burst: Vec2,
        velocity: Vec2,
    ) {
        let mut beside = Vec::new();
        for slot in 0..DIGIT_SLOT_COUNT {
            let lit = match &self.wrecks[slot] {
                Some(wreck) if wreck.way_home.is_some() => continue,
                Some(wreck) => wreck.stands(),
                None => Glyph::anchored(segments, slot).mask,
            };
            for cell in lit.cells() {
                let center = layout.slot_cell_center(slot, cell);
                let distance = center.distance_to(burst);
                if distance <= REACH * layout.pitch {
                    beside.push((distance, slot, cell, center));
                }
            }
        }
        beside.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, slot, cell, center) in beside {
            if self.blocks[..MAX_LOOSE].iter().all(Option::is_some) {
                break;
            }
            if !self.may_lose(segments, slot, cell) {
                continue;
            }
            let away = center - burst;
            let away = if away.length_squared() > 1e-6 {
                away.normalized()
            } else {
                Vec2::Y
            };
            let along = if velocity.length_squared() > 1e-6 {
                velocity.normalized()
            } else {
                Vec2::ZERO
            };
            // A short hop off the face, so the cell lands a few pitches from
            // where it stood.
            let launch = (away * self.rng.random_range(0.8..1.6)
                + along * self.rng.random_range(0.2..0.6)
                + Vec2::Y * HOP)
                * layout.pitch;
            let spin = self.rng.random_range(-4.0..4.0);
            self.detach_cell(
                world,
                layout,
                segments,
                surfaces,
                slot,
                cell,
                launch,
                spin,
                false,
                &[],
            );
        }
    }

    /// Knocks loose a single standing digit cell struck hard by a dynamic
    /// actor (such as a ramming tank, flying wreck piece, or falling block),
    /// respecting readability and the `MAX_LOOSE` budget.
    #[allow(clippy::too_many_arguments)]
    pub fn knock_rammed(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &mut [SegmentState],
        surfaces: &mut SurfaceLedger,
        slot: usize,
        cell: GridCell,
        push_dir: Vec2,
    ) -> bool {
        if !self.is_standing(segments, slot, cell) || !self.may_lose(segments, slot, cell) {
            return false;
        }
        let dir = if push_dir.length_squared() > 1e-6 {
            push_dir.normalized()
        } else {
            Vec2::Y
        };
        let launch = (dir * 0.6 + Vec2::Y * HOP) * layout.pitch;
        let spin = self.rng.random_range(-3.0..3.0);
        self.detach_cell(
            world,
            layout,
            segments,
            surfaces,
            slot,
            cell,
            launch,
            spin,
            false,
            &[],
        )
    }

    /// Immediately breaks free a newly-lit standing digit cell that overlaps
    /// live dynamic actors on a minute/reading change, giving it a bounded
    /// separating velocity and temporary pass-through against every overlapping
    /// actor until their shapes separate.
    #[allow(clippy::too_many_arguments)]
    pub fn break_overlap(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &mut [SegmentState],
        surfaces: &mut SurfaceLedger,
        slot: usize,
        cell: GridCell,
        actors: &[(PhysicsId, BodyMotion, f32)],
    ) -> bool {
        if actors.is_empty() || !self.is_standing(segments, slot, cell) {
            return false;
        }
        let center = layout.slot_cell_center(slot, cell);
        let side = 2.0 * CELL_HALF * layout.pitch;
        let block_mass = side * side * ROCK.density;
        let mut mean_actor_pos = Vec2::ZERO;
        let mut total_actor_mass = 0.0;
        let mut total_actor_momentum = Vec2::ZERO;
        for &(_, motion, mass) in actors {
            mean_actor_pos += motion.position;
            let m = mass.max(0.0);
            total_actor_mass += m;
            total_actor_momentum += motion.linear_velocity * m;
        }
        mean_actor_pos /= actors.len() as f32;
        let away = center - mean_actor_pos;
        let away = if away.length_squared() > 1e-6 {
            away.normalized()
        } else {
            Vec2::Y
        };
        let transferred = if total_actor_mass > 0.0 {
            let v = total_actor_momentum / (block_mass + total_actor_mass);
            let max_transfer = 0.5 * layout.pitch;
            let speed = v.length();
            if speed > max_transfer {
                v * (max_transfer / speed)
            } else {
                v
            }
        } else {
            Vec2::ZERO
        };
        let launch = transferred + away * (0.6 * layout.pitch) + Vec2::Y * (HOP * layout.pitch);
        let spin = self.rng.random_range(-2.0..2.0);
        let clearing: Vec<PhysicsId> = actors.iter().map(|&(actor, _, _)| actor).collect();
        self.detach_cell(
            world, layout, segments, surfaces, slot, cell, launch, spin, true, &clearing,
        )
    }

    fn is_standing(&self, segments: &[SegmentState], slot: usize, cell: GridCell) -> bool {
        match &self.wrecks[slot] {
            Some(wreck) if wreck.way_home.is_some() => false,
            Some(wreck) => wreck.stands().contains(cell),
            None => Glyph::anchored(segments, slot).mask.contains(cell),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn detach_cell(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &mut [SegmentState],
        surfaces: &mut SurfaceLedger,
        slot: usize,
        cell: GridCell,
        launch: Vec2,
        spin: f32,
        allow_spare: bool,
        clearing: &[PhysicsId],
    ) -> bool {
        let index = match self.blocks[..MAX_LOOSE].iter().position(Option::is_none) {
            Some(index) => index,
            None if allow_spare => self.spare_slot(),
            None => return false,
        };
        if self.wrecks[slot].is_none() {
            // The face hands the digit over as it reads, with the
            // surfaces it has.
            let glyph = Glyph::anchored(segments, slot);
            let standing = surfaces.take(slot, glyph, SurfaceSource::Anchored);
            for segment in segments.iter_mut().filter(in_slot(slot)) {
                segment.representation = SegmentRepresentation::Disintegrated;
            }
            self.wrecks[slot] = Some(Wreck {
                glyph,
                checked_display: None,
                standing,
                loose: CellMask(0),
                way_home: None,
            });
        }
        let wreck = self.wrecks[slot].as_mut().expect("the wreck just taken");
        let Some(surface) = wreck.standing[bit(cell)].take() else {
            return false;
        };
        wreck.loose.0 |= 1 << bit(cell);
        let center = layout.slot_cell_center(slot, cell);
        let side = 2.0 * CELL_HALF * layout.pitch;
        let contact = insert_block(
            world,
            index,
            side,
            BodyMotion {
                position: center,
                angle: 0.0,
                linear_velocity: launch,
                angular_velocity: spin,
            },
        );
        let mut active_clearing = Vec::new();
        for &actor in clearing {
            if !active_clearing.contains(&actor)
                && world.add_pass_through(body(index).entity, actor)
            {
                active_clearing.push(actor);
            }
        }
        self.blocks[index] = Some(Block {
            home: (slot as u8, cell),
            surface,
            contact,
            side,
            crack: Some(Crack::default()),
            position: center,
            angle: 0.0,
            clearing: active_clearing,
        });
        self.knocked_loose += 1;
        true
    }

    /// Whether `slot` can lose `cell` and still read: none of the segments
    /// the cell is in may lose more than half its cells.
    fn may_lose(&self, segments: &[SegmentState], slot: usize, cell: GridCell) -> bool {
        let loose = self.wrecks[slot]
            .as_ref()
            .map_or(CellMask(0), |wreck| wreck.loose);
        segments
            .iter()
            .filter(|segment| {
                usize::from(segment.id.digit_slot) == slot
                    && segment.lit
                    && segment.shape.contains(cell)
            })
            .all(|segment| {
                let cells = segment.shape.cells().count();
                let lost = segment.shape.cells().filter(|c| loose.contains(*c)).count();
                2 * (lost + 1) <= cells
            })
    }

    /// The loose cells after the arena's step, where their blocks are. A
    /// block that falls off the hills stops once it is out of sight, and
    /// waits there to fly home.
    pub fn observe(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        for (index, block) in self.blocks.iter_mut().enumerate() {
            if let Some(block) = block {
                let id = body(index);
                let motion = world.motion(id).expect("a loose block");
                block.position = motion.position;
                block.angle = motion.angle;
                if !block.clearing.is_empty() {
                    let half = block.side * 0.5;
                    let square = vec![
                        Vec2::new(-half, -half),
                        Vec2::new(half, -half),
                        Vec2::new(half, half),
                        Vec2::new(-half, half),
                    ];
                    let excluded = [id.entity];
                    let overlapping: Vec<PhysicsId> = world
                        .current_polygon_obstacles(
                            motion.position,
                            motion.angle,
                            &[square],
                            CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE),
                            &excluded,
                        )
                        .into_iter()
                        .next()
                        .map(|(_, blockers)| blockers.into_iter().map(|c| c.entity).collect())
                        .unwrap_or_default();
                    block.clearing.retain(|&actor| {
                        if overlapping.contains(&actor) {
                            true
                        } else {
                            world.remove_pass_through(id.entity, actor);
                            false
                        }
                    });
                }
                if motion.position.y < layout.bounds_min.y - layout.pitch {
                    world.set_body_kind(id, BodyKind::Fixed, false);
                }
            }
        }
    }

    /// Keeps the digits Tanks holds to the reading: one whose reading has
    /// changed starts home to the new one, and one already on its way turns
    /// to it.
    pub fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        display: DisplaySnapshot,
        surfaces: &mut SurfaceLedger,
    ) {
        for slot in 0..DIGIT_SLOT_COUNT {
            let Some(wreck) = &mut self.wrecks[slot] else {
                continue;
            };
            if let Some(way) = &mut wreck.way_home {
                way.reassembly
                    .synchronize(&mut way.cells, display, layout, way.tick);
                way.reassembly.assign(&mut way.pieces, surfaces);
            } else {
                let key = (display.font, display.digits[slot]);
                if wreck.checked_display != Some(key) {
                    if glyph(display, slot) != wreck.glyph {
                        self.send_home(slot, world, layout, display, surfaces);
                    } else {
                        wreck.checked_display = Some(key);
                    }
                }
            }
        }
    }

    /// Sends every damaged digit home that is not on its way already, as the
    /// fight ends.
    pub fn bring_home(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        display: DisplaySnapshot,
        surfaces: &mut SurfaceLedger,
    ) {
        for slot in 0..DIGIT_SLOT_COUNT {
            if self.wrecks[slot]
                .as_ref()
                .is_some_and(|wreck| wreck.way_home.is_none())
            {
                self.send_home(slot, world, layout, display, surfaces);
            }
        }
    }

    /// Starts `slot`'s cells home: those that stand from where they stand,
    /// and those loose from where they lie, out of the arena.
    fn send_home(
        &mut self,
        slot: usize,
        world: &mut PhysicsWorld,
        layout: Layout,
        display: DisplaySnapshot,
        surfaces: &mut SurfaceLedger,
    ) {
        let wreck = self.wrecks[slot].as_mut().expect("a damaged digit");
        let side = 2.0 * CELL_HALF * layout.pitch;
        let mut cells = Vec::new();
        let mut pieces = Vec::new();
        for cell in wreck.stands().cells() {
            let center = layout.slot_cell_center(slot, cell);
            cells.push(Flying::digit((slot as u8, cell), center, center, 0.0, side));
            pieces.push(Some(Piece {
                id: wreck.standing[bit(cell)]
                    .take()
                    .expect("a standing cell has a surface"),
                departing: false,
            }));
        }
        for (index, entry) in self.blocks.iter_mut().enumerate() {
            if !entry
                .as_ref()
                .is_some_and(|block| usize::from(block.home.0) == slot)
            {
                continue;
            }
            let block = entry.take().expect("checked loose block");
            assert!(world.remove_entity(body(index).entity), "a loose block");
            cells.push(Flying::digit(
                block.home,
                layout.slot_cell_center(slot, block.home.1),
                block.position,
                block.angle,
                block.side,
            ));
            pieces.push(Some(Piece {
                id: block.surface,
                departing: false,
            }));
        }
        wreck.loose = CellMask(0);
        let reassembly =
            Reassembly::within(Scope::slot(slot), RETURN_TICKS, &mut cells, display, layout);
        reassembly.assign(&mut pieces, surfaces);
        wreck.way_home = Some(Return {
            reassembly,
            cells,
            pieces,
            tick: 0,
        });
    }

    /// Moves every digit on its way home one tick along, and gives the face
    /// back each that has arrived.
    pub fn advance(&mut self, segments: &mut [SegmentState], surfaces: &mut SurfaceLedger) {
        for slot in 0..DIGIT_SLOT_COUNT {
            let Some(way) = self.wrecks[slot]
                .as_mut()
                .and_then(|wreck| wreck.way_home.as_mut())
            else {
                continue;
            };
            way.tick += 1;
            way.reassembly.sample(&mut way.cells, way.tick);
            if way.tick < RETURN_TICKS {
                continue;
            }
            let way = self.wrecks[slot]
                .take()
                .and_then(|wreck| wreck.way_home)
                .expect("an arrived digit");
            for segment in segments.iter_mut().filter(in_slot(slot)) {
                segment.representation = SegmentRepresentation::Anchored;
            }
            let mut ids: SlotIds = [None; GRID_CELLS];
            for (index, piece) in way.pieces.into_iter().enumerate() {
                let Some(piece) = piece else {
                    continue;
                };
                match way.reassembly.destination(index) {
                    Destination::Cell((_, cell)) if !piece.departing => {
                        ids[bit(cell)] = Some(piece.id);
                    }
                    _ => surfaces.retire(piece.id, Retirement::MergedAway),
                }
            }
            surfaces.hand_back(slot, Glyph::anchored(segments, slot), ids);
        }
    }

    /// The surfaces of the digits Tanks holds, in its own order: each digit's
    /// cells, standing or on their way home, then the loose cells.
    pub fn surfaces(&self, layout: Layout, out: &mut Vec<(SurfaceId, SurfacePose)>) {
        for (slot, wreck) in self.wrecks.iter().enumerate() {
            let Some(wreck) = wreck else {
                continue;
            };
            match &wreck.way_home {
                None => {
                    for cell in wreck.stands().cells() {
                        let id = wreck.standing[bit(cell)].expect("a standing cell's surface");
                        out.push((id, SurfacePose::anchored(layout, slot, cell)));
                    }
                }
                Some(way) => {
                    for (cell, piece) in way.cells.iter().zip(&way.pieces) {
                        if let Some(piece) = piece {
                            out.push((
                                piece.id,
                                block_pose(
                                    layout,
                                    cell.position,
                                    cell.angle,
                                    cell.side,
                                    SurfaceSource::Return,
                                    None,
                                    piece.departing,
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for (index, block) in self.blocks.iter().enumerate() {
            if let Some(block) = block {
                out.push((
                    block.surface,
                    block_pose(
                        layout,
                        block.position,
                        block.angle,
                        block.side,
                        SurfaceSource::Rigid,
                        Some(body(index)),
                        false,
                    ),
                ));
            }
        }
    }

    /// The cells Tanks draws on the face's behalf, as (middle, side, angle):
    /// those still standing in a damaged digit, those lying loose and those
    /// on their way home.
    pub fn cells(&self, layout: Layout) -> Vec<(Vec2, f32, f32)> {
        let side = 2.0 * CELL_HALF * layout.pitch;
        let mut cells = Vec::new();
        for (slot, wreck) in self.wrecks.iter().enumerate() {
            let Some(wreck) = wreck else {
                continue;
            };
            match &wreck.way_home {
                None => cells.extend(
                    wreck
                        .stands()
                        .cells()
                        .map(|cell| (layout.slot_cell_center(slot, cell), side, 0.0)),
                ),
                Some(way) => cells.extend(
                    way.cells
                        .iter()
                        .filter(|cell| cell.side > 0.0)
                        .map(|cell| (cell.position, cell.side, cell.angle)),
                ),
            }
        }
        cells.extend(
            self.blocks
                .iter()
                .flatten()
                .map(|block| (block.position, block.side, block.angle)),
        );
        cells
    }

    /// Takes the loose blocks out of the arena, as the event ends.
    pub fn release(&mut self, world: &mut PhysicsWorld) {
        for (index, block) in self.blocks.iter().enumerate() {
            if block.is_some() {
                assert!(world.remove_entity(body(index).entity), "a loose block");
            }
        }
    }

    /// Gives the face back the digits Tanks still holds as the event ends
    /// early: what still stands in a damaged digit goes back where it
    /// stands, and what lies loose, or is on its way home, is retired where
    /// it is.
    pub fn release_surfaces(&mut self, surfaces: &mut SurfaceLedger) {
        for slot in 0..DIGIT_SLOT_COUNT {
            let Some(wreck) = self.wrecks[slot].take() else {
                continue;
            };
            match wreck.way_home {
                None => surfaces.hand_back(slot, wreck.glyph, wreck.standing),
                Some(way) => {
                    for piece in way.pieces.into_iter().flatten() {
                        surfaces.retire(
                            piece.id,
                            if piece.departing {
                                Retirement::MergedAway
                            } else {
                                Retirement::Interrupted
                            },
                        );
                    }
                    surfaces.release(slot);
                }
            }
        }
        for block in self.blocks.iter_mut() {
            if let Some(block) = block.take() {
                surfaces.retire(block.surface, Retirement::Interrupted);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClockReading, ClockTimeFormat};
    use engine_rapier::world::PhysicsWorldConfig;

    #[test]
    fn split_preserves_clearing_pass_through_for_overlapping_quarters() {
        let layout = Layout::new(4.0 / 3.0);
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        assert!(capture_contacts(&mut world));
        let display = digits::snapshot(
            ClockReading::new(11, 12, 0).unwrap(),
            ClockTimeFormat::TwentyFourHour,
        );
        let mut segments = digits::create_segments();
        digits::apply_snapshot(&mut segments, display);
        let mut surfaces = SurfaceLedger::new();
        let mut damage = Damage::new(1, layout.pitch);

        // Pick a lit cell of slot 3 (`2`) and place two dynamic balls overlapping
        // opposite quarters (-0.5, -0.5) and (+0.5, +0.5) of that cell.
        let cell = GridCell { x: 2, y: 0 };
        let center = layout.slot_cell_center(3, cell);
        let quarter_offset = 0.5 * CELL_HALF * layout.pitch;
        let actor_a = PhysicsId::new(100);
        let actor_b = PhysicsId::new(101);
        for (entity, pos) in [
            (
                actor_a,
                center + Vec2::new(-quarter_offset, -quarter_offset),
            ),
            (actor_b, center + Vec2::new(quarter_offset, quarter_offset)),
        ] {
            let id = BodyId::new(entity, BodyRole::PRIMARY);
            let col = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
            assert!(world.insert_body(
                id,
                BodySpec {
                    position: pos,
                    can_sleep: false,
                    ..BodySpec::default()
                },
                &[ColliderSpec::ball(col, 0.3)],
            ));
        }
        let actors = [
            (
                actor_a,
                world
                    .motion(BodyId::new(actor_a, BodyRole::PRIMARY))
                    .unwrap(),
                1.0,
            ),
            (
                actor_b,
                world
                    .motion(BodyId::new(actor_b, BodyRole::PRIMARY))
                    .unwrap(),
                1.0,
            ),
        ];
        assert!(damage.break_overlap(
            &mut world,
            layout,
            &mut segments,
            &mut surfaces,
            3,
            cell,
            &actors
        ));
        assert!(world.passes_through_entity(body(0).entity, actor_a));
        assert!(world.passes_through_entity(body(0).entity, actor_b));

        // Split the block immediately while still overlapping both actors.
        damage.split(&mut world, &mut surfaces, 0, 0.0, 16.0);
        let mut a_pass = 0;
        let mut b_pass = 0;
        for (index, entry) in damage.blocks.iter().enumerate() {
            if let Some(block) = entry {
                let entity = body(index).entity;
                if world.passes_through_entity(entity, actor_a) {
                    assert!(block.clearing.contains(&actor_a));
                    a_pass += 1;
                }
                if world.passes_through_entity(entity, actor_b) {
                    assert!(block.clearing.contains(&actor_b));
                    b_pass += 1;
                }
            }
        }
        assert_eq!(
            a_pass, 1,
            "only the quarter overlapping actor A should pass through A"
        );
        assert_eq!(
            b_pass, 1,
            "only the quarter overlapping actor B should pass through B"
        );
    }
}
