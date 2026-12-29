//! Adapter between shared release mechanics and Spacewars' existing lifecycle.
use super::*;
use engine_rapier::terrain::{MaterialEdit, PreparedRelease, ReleaseError, TerrainBodyMut};

/// An anchor survives collider replacement and suppresses contacts with
/// its support. Check the actual root against the newly committed material
/// before the next solve, while the spatial query index is still stale.
pub(super) fn release_unsupported_wood(
    world: &mut engine_rapier::world::PhysicsWorld,
    planet: &PlanetTerrain,
    wood: &BTreeMap<PhysicsId, engine_rapier::tree::LooseWood>,
) {
    let ground = planet.assembly.body();
    let mut release = Vec::new();
    for id in world.joints_on(ground) {
        let Some(joint) = world.connection(id) else {
            continue;
        };
        if joint.root_body != ground || !wood.contains_key(&joint.body.entity) {
            continue;
        }
        // Sample just inside the bedrock surface (trying 1 mm, 3 cm, then 8 cm)
        // to absorb f32 world-to-planet-local roundoff at large orbital
        // coordinates and interpolated bevel offsets while still releasing
        // immediately whenever the 1 m supporting cell is mined or cratered.
        let material = world.connection_pose(id).and_then(|(at, angle)| {
            let axis = Vec2::from_radians(angle);
            [0.001_f32, 0.03, 0.08].into_iter().find_map(|depth| {
                world
                    .world_point_to_body(ground, at - axis * depth)
                    .and_then(|point| planet.geometry.source_cell(&planet.field, point))
            })
        });
        if material.is_none() {
            release.push(id);
        }
    }
    for id in release {
        world.remove_connection(id);
    }
}

pub(crate) fn render_loose(
    frame: &mut RenderFrame,
    state: &SpacewarsState,
    view: Option<engine_common::RenderRect>,
) {
    for wood in state.terrain.wood.values() {
        let pose = state.physics.world.motion(wood.body).expect("loose wood");
        if let Some(wreck) = state.terrain.salvage.wrecks.get(&wood.body.entity) {
            let hx = wood.half.x;
            let hy = wood.half.y;
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(pose.angle));
            // Charred angled hull silhouette with scorched faction stripe and cut seam.
            let hull = [
                Vec2::new(-hx, -hy),
                Vec2::new(hx * 0.92, -hy),
                Vec2::new(hx, -hy * 0.25),
                Vec2::new(hx * 0.84, hy),
                Vec2::new(-hx * 0.88, hy * 0.92),
                Vec2::new(-hx, hy * 0.15),
            ];
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: hull.into_iter().map(to_world).collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.17, 0.19, 0.22))),
                    stroke: Some(Stroke::new(RenderColor::rgb(0.42, 0.36, 0.30), 1.4)),
                }),
            );
            let stripe_col = RenderColor::rgb(
                wreck.color.r * 0.55 + 0.10,
                wreck.color.g * 0.55 + 0.10,
                wreck.color.b * 0.55 + 0.10,
            );
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    to_world(Vec2::new(-hx * 0.72, -hy * 0.20)),
                    to_world(Vec2::new(hx * 0.72, -hy * 0.20)),
                    Stroke::new(stripe_col, 2.0),
                )),
            );
            // Warm amber torch-cut seam across the damaged armor plate.
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    to_world(Vec2::new(-hx * 0.14, -hy * 0.78)),
                    to_world(Vec2::new(hx * 0.14, hy * 0.78)),
                    Stroke::new(RenderColor::rgba(0.95, 0.58, 0.20, 0.80), 1.4),
                )),
            );
            continue;
        }
        if let Some(ingot) = state.terrain.salvage.ingots.get(&wood.body.entity) {
            let hx = wood.half.x;
            let hy = wood.half.y;
            let c = 0.74;
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(pose.angle));
            let billet = [
                Vec2::new(-hx, -hy * c),
                Vec2::new(-hx * c, -hy),
                Vec2::new(hx * c, -hy),
                Vec2::new(hx, -hy * c),
                Vec2::new(hx, hy * c),
                Vec2::new(hx * c, hy),
                Vec2::new(-hx * c, hy),
                Vec2::new(-hx, hy * c),
            ];
            let body_col = if ingot.mass >= 0.070 {
                RenderColor::rgb(0.46, 0.56, 0.66)
            } else {
                RenderColor::rgb(0.40, 0.49, 0.58)
            };
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: billet.into_iter().map(to_world).collect(),
                    fill: Some(Fill::new(body_col)),
                    stroke: Some(Stroke::new(RenderColor::rgb(0.98, 0.64, 0.24), 1.6)),
                }),
            );
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    to_world(Vec2::new(-hx * 0.58, hy * 0.25)),
                    to_world(Vec2::new(hx * 0.58, hy * 0.25)),
                    Stroke::new(RenderColor::rgb(0.80, 0.88, 0.94), 1.4),
                )),
            );
            continue;
        }
        if let Some(scrap) = state.terrain.salvage.scrap.get(&wood.body.entity) {
            let hx = wood.half.x;
            let hy = wood.half.y;
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(pose.angle));
            let shape = if scrap.from_booster {
                vec![
                    Vec2::new(-hx, -hy),
                    Vec2::new(hx, -hy),
                    Vec2::new(hx * 0.72, hy),
                    Vec2::new(-hx * 0.72, hy),
                ]
            } else {
                vec![
                    Vec2::new(-hx, -hy * 0.85),
                    Vec2::new(hx * 0.85, -hy),
                    Vec2::new(hx, hy * 0.65),
                    Vec2::new(-hx * 0.70, hy),
                ]
            };
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: shape.into_iter().map(to_world).collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.14, 0.15, 0.17))),
                    stroke: Some(Stroke::new(RenderColor::rgb(0.45, 0.34, 0.28), 1.2)),
                }),
            );
            continue;
        }
        if state.terrain.evergreens.is_offcut(wood.body.entity) {
            let (angle, half) = if wood.half.x < wood.half.y {
                (
                    pose.angle + std::f32::consts::FRAC_PI_2,
                    Vec2::new(wood.half.y, wood.half.x),
                )
            } else {
                (pose.angle, wood.half)
            };
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(angle));
            let hx = half.x;
            let hy = half.y;
            let block = [
                Vec2::new(-hx, -hy),
                Vec2::new(hx, -hy),
                Vec2::new(hx, hy),
                Vec2::new(-hx, hy),
            ];
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: block.into_iter().map(to_world).collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.67, 0.41, 0.20))),
                    stroke: Some(Stroke::new(RenderColor::rgb(0.45, 0.25, 0.12), 1.3)),
                }),
            );
            // Freshly crosscut end-grain face distinguishing renewable timber fuel.
            let cut_face = [
                Vec2::new(hx - 0.07, -hy),
                Vec2::new(hx, -hy),
                Vec2::new(hx, hy),
                Vec2::new(hx - 0.07, hy),
            ];
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    cut_face.into_iter().map(to_world).collect(),
                    RenderColor::rgb(0.97, 0.75, 0.40),
                )),
            );
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    to_world(Vec2::new(-hx * 0.72, 0.0)),
                    to_world(Vec2::new(hx * 0.55, 0.0)),
                    Stroke::new(RenderColor::rgb(0.84, 0.56, 0.28), 1.2),
                )),
            );
            continue;
        }
        let is_ore = state
            .terrain
            .heavy_launches
            .iter()
            .any(|h| h.ore_boulders.contains(&wood.body.entity))
            || state
                .terrain
                .forward_outposts
                .iter()
                .any(|o| o.ore_boulders.contains(&wood.body.entity));
        if is_ore {
            let hx = wood.half.x;
            let hy = wood.half.y;
            let c = 0.62;
            let outer = [
                Vec2::new(-hx, -hy * c),
                Vec2::new(-hx * c, -hy),
                Vec2::new(hx * c, -hy),
                Vec2::new(hx, -hy * c),
                Vec2::new(hx, hy * c),
                Vec2::new(hx * c, hy),
                Vec2::new(-hx * c, hy),
                Vec2::new(-hx, hy * c),
            ];
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: outer
                        .into_iter()
                        .map(|p| render_point(pose.position + p.rotate_radians(pose.angle)))
                        .collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.24, 0.34, 0.42))),
                    stroke: Some(Stroke::new(RenderColor::rgb(0.95, 0.82, 0.28), 1.4)),
                }),
            );
            let vein = [
                Vec2::new(-hx * 0.68, -hy * 0.18),
                Vec2::new(-hx * 0.10, -hy * 0.58),
                Vec2::new(hx * 0.68, hy * 0.14),
                Vec2::new(hx * 0.12, hy * 0.58),
            ];
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: vein
                        .into_iter()
                        .map(|p| render_point(pose.position + p.rotate_radians(pose.angle)))
                        .collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.80, 0.72, 0.24))),
                    stroke: None,
                }),
            );
            continue;
        }
        // Skip bodies drawn with dedicated armored geometry in `draw_heavy_launch`
        // or `draw_forward_outpost`.
        if state.terrain.heavy_launches.iter().any(|h| {
            wood.body.entity == h.ids.foundry_canopy
                || wood.body.entity == h.ids.defense_turret
                || wood.body.entity == h.ids.starship_core
        }) || state.terrain.forward_outposts.iter().any(|o| {
            wood.body.entity == o.ids.foundry_canopy || wood.body.entity == o.ids.defense_turret
        }) {
            continue;
        }
        // Render any Field Foundry steel hearth slab distinctly from timber.
        if let Some(foundry) = state
            .terrain
            .heavy_launches
            .iter()
            .find_map(|h| {
                h.foundry
                    .as_ref()
                    .filter(|f| wood.body.entity == f.hearth.timber.body.entity)
            })
            .or_else(|| {
                state.terrain.forward_outposts.iter().find_map(|o| {
                    (wood.body.entity == o.foundry.hearth.timber.body.entity).then_some(&o.foundry)
                })
            })
        {
            let hx = wood.half.x;
            let hy = wood.half.y;
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(pose.angle));
            let box_pts = [
                Vec2::new(-hx, -hy),
                Vec2::new(hx, -hy),
                Vec2::new(hx, hy),
                Vec2::new(-hx, hy),
            ];
            let anchored = foundry.anchored(&state.physics.world);
            let trim = if anchored {
                RenderColor::rgb(0.95, 0.56, 0.16)
            } else {
                RenderColor::rgb(0.55, 0.62, 0.68)
            };
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: box_pts.into_iter().map(to_world).collect(),
                    fill: Some(Fill::new(RenderColor::rgb(0.18, 0.22, 0.27))),
                    stroke: Some(Stroke::new(trim, 1.8)),
                }),
            );
            // Central induction coil strip along the top casting deck.
            frame.push_primitive(
                PLANET_LAYER + 2,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    to_world(Vec2::new(-hx * 0.65, hy * 0.45)),
                    to_world(Vec2::new(hx * 0.65, hy * 0.45)),
                    Stroke::new(trim, 1.6),
                )),
            );
            continue;
        }
        // In scratch-pad mode, render the 72 kg modular 3.10 m hollow alloy
        // truss bridge and 72 kg square crib piers distinctly from solid wood.
        if let Some(h) = state.terrain.heavy_launches.iter().find(|h| {
            h.scratch_pad
                && (wood.body.entity == h.pad.gantry_deck.body.entity
                    || wood.body.entity == h.pier.timber.body.entity
                    || h.rear_pier
                        .is_some_and(|rear| wood.body.entity == rear.timber.body.entity))
        }) {
            let entity = wood.body.entity;
            let to_world = |p: Vec2| render_point(pose.position + p.rotate_radians(pose.angle));
            if entity == h.pad.gantry_deck.body.entity {
                let hx = wood.half.x;
                let hy = wood.half.y;
                let box_pts = [
                    Vec2::new(-hx, -hy),
                    Vec2::new(hx, -hy),
                    Vec2::new(hx, hy),
                    Vec2::new(-hx, hy),
                ];
                frame.push_primitive(
                    PLANET_LAYER + 2,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points: box_pts.into_iter().map(to_world).collect(),
                        fill: Some(Fill::new(RenderColor::rgb(0.20, 0.28, 0.34))),
                        stroke: Some(Stroke::new(RenderColor::rgb(0.55, 0.82, 0.90), 1.6)),
                    }),
                );
                // Diagonal lattice truss struts along the 3.10 m girder span.
                let bays = 8usize;
                for i in 0..bays {
                    let x0 = -hx + (i as f32) * (2.0 * hx / bays as f32);
                    let x1 = -hx + ((i + 1) as f32) * (2.0 * hx / bays as f32);
                    let (a, b) = if i % 2 == 0 {
                        (Vec2::new(x0, -hy * 0.85), Vec2::new(x1, hy * 0.85))
                    } else {
                        (Vec2::new(x0, hy * 0.85), Vec2::new(x1, -hy * 0.85))
                    };
                    frame.push_primitive(
                        PLANET_LAYER + 2,
                        RenderPrimitive::Line(engine_common::RenderLine::new(
                            to_world(a),
                            to_world(b),
                            Stroke::new(RenderColor::rgb(0.45, 0.72, 0.82), 1.2),
                        )),
                    );
                }
                continue;
            }
            if entity == h.pier.timber.body.entity
                || h.rear_pier
                    .is_some_and(|rear| entity == rear.timber.body.entity)
            {
                let hx = wood.half.x;
                let hy = wood.half.y;
                let box_pts = [
                    Vec2::new(-hx, -hy),
                    Vec2::new(hx, -hy),
                    Vec2::new(hx, hy),
                    Vec2::new(-hx, hy),
                ];
                frame.push_primitive(
                    PLANET_LAYER + 2,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points: box_pts.into_iter().map(to_world).collect(),
                        fill: Some(Fill::new(RenderColor::rgb(0.42, 0.30, 0.20))),
                        stroke: Some(Stroke::new(RenderColor::rgb(0.82, 0.76, 0.54), 1.6)),
                    }),
                );
                for (a, b) in [
                    (
                        Vec2::new(-hx * 0.82, -hy * 0.82),
                        Vec2::new(hx * 0.82, hy * 0.82),
                    ),
                    (
                        Vec2::new(-hx * 0.82, hy * 0.82),
                        Vec2::new(hx * 0.82, -hy * 0.82),
                    ),
                ] {
                    frame.push_primitive(
                        PLANET_LAYER + 2,
                        RenderPrimitive::Line(engine_common::RenderLine::new(
                            to_world(a),
                            to_world(b),
                            Stroke::new(RenderColor::rgb(0.60, 0.70, 0.76), 1.3),
                        )),
                    );
                }
                continue;
            }
        }
        engine_common::draw_loose_wood(
            frame,
            render_point(pose.position),
            pose.angle,
            render_point(wood.half),
            wood.rounded,
            Stroke::new(RenderColor::rgb(1.0, 0.82, 0.25), 1.2),
        );
    }
    for grain in state.terrain.loose.iter().flat_map(LooseTerrain::iter) {
        let Some(motion) = state.physics.world.motion(grain.body()) else {
            continue;
        };
        let radius = grain.radius();
        if view.is_some_and(|v| {
            motion.position.x + radius < v.min.x
                || motion.position.x - radius > v.max.x
                || motion.position.y + radius < v.min.y
                || motion.position.y - radius > v.max.y
        }) {
            continue;
        }
        let color = crate::terrain_art::color(grain.cell().material);
        let primitive = if let Some(vertices) = grain.shape().vertices(radius) {
            RenderPrimitive::Polygon(RenderPolygon {
                points: vertices
                    .into_iter()
                    .map(|p| render_point(motion.position + p.rotate_radians(motion.angle)))
                    .collect(),
                fill: Some(Fill::new(color)),
                stroke: None,
            })
        } else {
            RenderPrimitive::Circle(RenderCircle {
                center: render_point(motion.position),
                radius,
                fill: Some(Fill::new(color)),
                stroke: None,
            })
        };
        frame.push_primitive(PLANET_LAYER + 1, primitive);
    }
}

impl SpacewarsState {
    /// Enable before play; reconfiguration cannot orphan already released dirt.
    pub fn enable_loose_terrain(&mut self, config: LooseTerrainConfig) -> Result<(), TerrainError> {
        if self.terrain.loose.is_some() {
            return Err(TerrainError("loose terrain already enabled"));
        }
        self.terrain.loose = Some(LooseTerrain::new(config)?);
        Ok(())
    }

    pub fn loose_terrain(&self) -> Option<&LooseTerrain> {
        self.terrain.loose.as_ref()
    }

    /// Development capture using the same planetary force law as deposition.
    pub fn capture_loose_packing(
        &mut self,
    ) -> Result<Vec<engine_rapier::terrain::PackingSnapshot>, TerrainError> {
        let mut gravity = material_gravity(self);
        let terrain = &mut self.terrain;
        let Some(pool) = terrain.loose.as_ref() else {
            return Ok(Vec::new());
        };
        let fields = terrain
            .planets
            .values_mut()
            .map(|p| TerrainBodyMut {
                terrain: &mut p.field,
                geometry: &mut p.geometry,
                assembly: &mut p.assembly,
            })
            .chain(terrain.fragments.values_mut().map(|f| TerrainBodyMut {
                terrain: &mut f.terrain,
                geometry: &mut f.geometry,
                assembly: &mut f.assembly,
            }));
        pool.capture_packing_with_gravity(&self.physics.world, fields, &mut gravity)
    }
}

pub(super) enum ContactHit {
    Field(PendingEdit),
    Loose(PhysicsId, RadialImpulse),
}

pub(super) fn contact_hit(
    state: &SpacewarsState,
    body: PhysicsId,
    contact: ContactPoint,
    radius: u32,
    work: u8,
) -> Option<ContactHit> {
    let blast = RadialImpulse {
        center: contact.position,
        radius: radius as f32 * 2.0,
        speed: 35.0,
    };
    if let Some(field) = state.terrain.field(body) {
        Some(ContactHit::Field(PendingEdit {
            body,
            edit: impact_edit(field, state.terrain.surface, contact, radius, work)?,
            blast: state.terrain.loose.as_ref().map(|_| blast),
        }))
    } else if state
        .terrain
        .loose
        .as_ref()
        .is_some_and(|pool| pool.iter().any(|g| g.id() == body))
    {
        Some(ContactHit::Loose(body, blast))
    } else {
        None
    }
}

pub(super) fn queue_hit(terrain: &mut TerrainState, hit: ContactHit) {
    match hit {
        ContactHit::Field(edit) => terrain.pending.push(edit),
        ContactHit::Loose(body, blast) => terrain.pending_blasts.push((body, blast)),
    }
}

fn world_blast(
    state: &SpacewarsState,
    body: PhysicsId,
    blast: RadialImpulse,
) -> Option<RadialImpulse> {
    let motion = state.physics.world.motion(physics::primary_body(body))?;
    Some(RadialImpulse {
        center: motion.position + blast.center.rotate_radians(motion.angle),
        ..blast
    })
}

pub(super) fn commit_releases(
    state: &mut SpacewarsState,
    pending: Vec<PendingEdit>,
) -> Vec<PendingEdit> {
    if state.terrain.loose.is_none() {
        return pending;
    }
    let mut batches = BTreeMap::<PhysicsId, Vec<PendingEdit>>::new();
    for edit in pending {
        batches.entry(edit.body).or_default().push(edit);
    }
    let queued = std::mem::take(&mut state.terrain.pending_blasts);
    let mut blasts = queued
        .into_iter()
        .filter_map(|(id, blast)| world_blast(state, id, blast))
        .collect::<Vec<_>>();
    let mut ordinary = Vec::new();
    for (id, edits) in batches {
        if !edits.iter().any(|e| e.blast.is_some()) {
            ordinary.extend(edits);
            continue;
        }
        let Some(field) = state.terrain.field(id) else {
            continue;
        };
        let mined: Vec<_> = if state
            .terrain
            .loose
            .as_ref()
            .unwrap()
            .config()
            .cohesion
            .is_some()
        {
            edits
                .iter()
                .filter(|e| e.blast.is_none())
                .flat_map(|e| {
                    field
                        .brush_cells(e.edit.brush)
                        .expect("validated mining brush")
                        .map(|(c, _)| c)
                })
                .collect()
        } else {
            Vec::new()
        };
        // Preserve contact coordinates and damage/mining order, then split once.
        let plan = PreparedRelease::from_edits(
            field,
            edits.iter().map(|p| {
                if p.blast.is_some() {
                    MaterialEdit::Release(p.edit)
                } else {
                    MaterialEdit::Discard(p.edit)
                }
            }),
        )
        .expect("validated queued material edits");
        let discarded = plan.discarded_cells();
        let pending_blasts = edits
            .iter()
            .filter_map(|e| e.blast.and_then(|b| world_blast(state, id, b)))
            .collect::<Vec<_>>();
        let terrain = &mut state.terrain;
        let pool = terrain.loose.as_mut().unwrap();
        let previous = pool.len();
        let capacity = pool.release_capacity(plan.grain_count());
        let source = if let Some(fragment) = terrain.fragments.get_mut(&id.value()) {
            TerrainBodyMut {
                terrain: &mut fragment.terrain,
                geometry: &mut fragment.geometry,
                assembly: &mut fragment.assembly,
            }
        } else {
            let planet = terrain
                .planets
                .get_mut(&physics::planet_index(id).unwrap())
                .unwrap();
            TerrainBodyMut {
                terrain: &mut planet.field,
                geometry: &mut planet.geometry,
                assembly: &mut planet.assembly,
            }
        };
        let result = pool.commit(
            &mut state.physics.world,
            source,
            plan,
            &mut terrain.next_fragment,
        );
        let committed = match result {
            Ok(result) => result,
            Err(ReleaseError::Capacity) => {
                terrain.last_capacity_rejection = Some(capacity);
                terrain.rejected_releases +=
                    edits.iter().filter(|e| e.blast.is_some()).count() as u64;
                // Retain the crater's cells, not the impact's effect on bodies
                // already in the world. Keep each sampled impulse exactly once.
                blasts.extend(pending_blasts);
                // Mining retains its usual behavior even when impacts cannot fit.
                ordinary.extend(edits.into_iter().filter(|e| e.blast.is_none()));
                continue;
            }
            Err(e) => panic!("valid material release failed: {e}"),
        };
        terrain.removed_cells += discarded;
        register_release(state, id, previous, committed);
        disturb_mined(&mut state.terrain, id, &mined);
        blasts.extend(pending_blasts);
    }
    // Snapshot every source motion before applying any blast. All material and
    // actors then interact in the world's single ordinary solver step.
    let bodies = state
        .physics
        .terrain_fragments
        .iter()
        .map(|&id| physics::primary_body(PhysicsId::new(id)))
        .collect::<Vec<_>>();
    for blast in blasts {
        blast.apply(&mut state.physics.world, bodies.iter().copied());
    }
    ordinary
}

/// Discard/mining edits also expose banks. Release and deposition already
/// notify the pool themselves; this adds only the opt-in mining boundary.
pub(super) fn disturb_mined(terrain: &mut TerrainState, id: PhysicsId, cells: &[CellCoord]) {
    let Some(pool) = terrain
        .loose
        .as_mut()
        .filter(|p| p.config().cohesion.is_some())
    else {
        return;
    };
    let field = terrain
        .fragments
        .get(&id.value())
        .map(|f| &f.terrain)
        .or_else(|| {
            physics::planet_index(id)
                .and_then(|i| terrain.planets.get(&i))
                .map(|p| &p.field)
        });
    if let Some(field) = field {
        pool.disturb(physics::primary_body(id), field, cells.iter().copied());
    }
}

// Release causes share the same registry, query-cache and support boundary.
pub(super) fn register_release(
    state: &mut SpacewarsState,
    id: PhysicsId,
    previous: usize,
    committed: engine_rapier::terrain::ReleaseCommit,
) {
    let terrain = &mut state.terrain;
    let pool = terrain.loose.as_ref().unwrap();
    if let Some(track) = &mut terrain.plant_transfers {
        track.release(id, &committed, pool.iter().skip(previous));
    }
    state.physics.material_queries_dirty |=
        committed.rebuilt_chunks > 0 || committed.new_grains > 0 || !committed.fragments.is_empty();
    state
        .physics
        .terrain_fragments
        .extend(pool.iter().skip(previous).map(|g| g.id().value()));
    if let Some(fragment) = terrain.fragments.get_mut(&id.value()) {
        fragment.edited_chunks = committed.dirty_chunks;
        fragment.hash = fragment.terrain.hash();
        if fragment.geometry.shape_count() == 0 {
            state.physics.world.remove_entity(id);
            state.physics.terrain_fragments.remove(&id.value());
            terrain.fragments.remove(&id.value());
        }
    } else {
        let planet = terrain
            .planets
            .get_mut(&physics::planet_index(id).unwrap())
            .unwrap();
        planet.hash = planet.field.hash();
        planet.supported = planet.footing.iter().all(|c| {
            planet
                .field
                .cell(*c)
                .is_some_and(|c| c.material != MaterialId::VOID)
        });
    }
    if let Some(report) = terrain.rockfall.as_mut().and_then(|r| r.runout.as_mut()) {
        report.inherit(
            id.value(),
            terrain.fragments.contains_key(&id.value()),
            committed.fragments.iter().map(|f| f.id.value()),
        );
    }
    for fragment in committed.fragments {
        let id = fragment.id().value();
        state.physics.terrain_fragments.insert(id);
        terrain.fragments.insert(id, fragment);
    }
}

/// Read the celestial sources at completed body poses for support-local samples.
pub(crate) fn material_sources(state: &SpacewarsState) -> Vec<GravityParticipant> {
    let mut sources = Vec::new();
    if let Some(sun) = state.sun {
        sources.push(GravityParticipant::direct_source(
            GravityId::new(0),
            sun.position,
            sun.mass,
        ));
    }
    for (index, planet) in state.planets.iter().enumerate() {
        let position = state
            .physics
            .world
            .motion(state.physics.planet_body(index))
            .map_or(planet.position, |m| m.position);
        let id = GravityId::new(index as u64 + 1);
        sources.push(if state.terrain.planets.contains_key(&index) {
            GravityParticipant::spherical_source(id, position, planet.mass, planet.radius)
        } else {
            GravityParticipant::direct_source(id, position, planet.mass)
        });
    }
    sources
}

fn material_gravity(
    state: &SpacewarsState,
) -> impl FnMut(engine_rapier::world::BodyId, Vec2) -> Vec2 + use<> {
    // Sample the same point/spherical law as loose-grain gravity, at completed
    // body poses. The solver retains its own scratch; no force is applied here.
    let mut sources = material_sources(state);
    sources.push(GravityParticipant::target(
        GravityId::new(u64::MAX),
        Vec2::ZERO,
        1.0,
    ));
    let mut solver = GravitySolver::new();
    move |_, position| {
        sources.last_mut().unwrap().position = position;
        solver
            .solve(
                &sources,
                GravityConfig {
                    backend: GravityBackend::BarnesHut { theta: 0.7 },
                    softening: GRAVITY_SOFTENING,
                    interaction_scale: GRAVITY,
                },
            )
            .expect("valid material gravity")
            .iter()
            .find(|o| o.id == GravityId::new(u64::MAX))
            .unwrap()
            .velocity_delta
    }
}

pub(super) fn commit_slumping(state: &mut SpacewarsState) {
    commit_yield(state, false);
}

pub(super) fn commit_cohesion(state: &mut SpacewarsState) {
    commit_yield(state, true);
}

fn commit_yield(state: &mut SpacewarsState, cohesion: bool) {
    if !state.terrain.loose.as_ref().is_some_and(|pool| {
        if cohesion {
            pool.config().cohesion.is_some()
        } else {
            pool.config().slumping.is_some()
        }
    }) {
        return;
    }
    let mut gravity = material_gravity(state);
    let capacity = 64usize.saturating_sub(state.terrain.fragments.len());
    let terrain = &mut state.terrain;
    let pool = terrain.loose.as_mut().unwrap();
    let previous = pool.len();
    let fields = terrain
        .planets
        .values_mut()
        .map(|p| TerrainBodyMut {
            terrain: &mut p.field,
            geometry: &mut p.geometry,
            assembly: &mut p.assembly,
        })
        .chain(terrain.fragments.values_mut().map(|f| TerrainBodyMut {
            terrain: &mut f.terrain,
            geometry: &mut f.geometry,
            assembly: &mut f.assembly,
        }));
    let committed = if cohesion {
        pool.fracture_banks(
            &mut state.physics.world,
            fields,
            &mut gravity,
            &mut terrain.next_fragment,
            capacity,
            1.0 / 60.0,
        )
    } else {
        pool.slump(
            &mut state.physics.world,
            fields,
            &mut gravity,
            &mut terrain.next_fragment,
            capacity,
            1.0 / 60.0,
        )
    }
    .expect("valid Spacewars material yield");
    if let Some(committed) = committed {
        register_release(state, committed.body.entity, previous, committed.release);
    }
}

pub(super) fn commit_deposits(state: &mut SpacewarsState) {
    let mut gravity = state
        .terrain
        .loose
        .as_ref()
        .filter(|p| p.config().slumping.is_some())
        .map(|_| material_gravity(state));
    let terrain = &mut state.terrain;
    let Some(pool) = terrain.loose.as_mut() else {
        return;
    };
    let fields = terrain
        .planets
        .values_mut()
        .map(|planet| TerrainBodyMut {
            terrain: &mut planet.field,
            geometry: &mut planet.geometry,
            assembly: &mut planet.assembly,
        })
        .chain(
            terrain
                .fragments
                .values_mut()
                .map(|fragment| TerrainBodyMut {
                    terrain: &mut fragment.terrain,
                    geometry: &mut fragment.geometry,
                    assembly: &mut fragment.assembly,
                }),
        );
    // Spacewars' material boundary runs once per 60 Hz simulation tick. Pending
    // damage/blasts have already resolved, so a new impulse resets quiet time.
    let commits = pool
        .settle_with_gravity(
            &mut state.physics.world,
            fields,
            |body, position| gravity.as_mut().map_or(Vec2::ZERO, |g| g(body, position)),
            1.0 / 60.0,
        )
        .expect("valid Spacewars deposition");
    for commit in commits {
        state.physics.material_queries_dirty = true;
        if let Some(track) = &mut terrain.plant_transfers {
            let id = commit.body.entity;
            let field = if let Some(fragment) = terrain.fragments.get(&id.value()) {
                &fragment.terrain
            } else {
                &terrain.planets[&physics::planet_index(id).unwrap()].field
            };
            track.deposit(&commit, field);
        }
        for id in commit.retired_grains {
            state.physics.terrain_fragments.remove(&id.value());
        }
        if let Some(fragment) = terrain.fragments.get_mut(&commit.body.entity.value()) {
            fragment.hash = fragment.terrain.hash();
            fragment.edited_chunks = commit.dirty_chunks;
        } else if let Some(planet) =
            physics::planet_index(commit.body.entity).and_then(|i| terrain.planets.get_mut(&i))
        {
            planet.hash = planet.field.hash();
            planet.supported = planet.footing.iter().all(|c| {
                planet
                    .field
                    .cell(*c)
                    .is_some_and(|c| c.material != MaterialId::VOID)
            });
        }
    }
}

pub(super) fn observe(state: &SpacewarsState, payload: &mut Vec<u8>) {
    let Some(pool) = &state.terrain.loose else {
        return;
    };
    payload.extend(b"loose-v2");
    payload.extend(pool.settling_hash().to_le_bytes());
    payload.extend((pool.config().max_grains as u64).to_le_bytes());
    payload.extend([pool.config().shape as u8]);
    payload.extend(pool.config().friction.to_le_bytes());
    payload.extend(pool.config().restitution.to_le_bytes());
    payload.extend(state.terrain.rejected_releases.to_le_bytes());
    payload.extend((pool.len() as u64).to_le_bytes());
    for grain in pool.iter() {
        payload.extend(grain.id().value().to_le_bytes());
        payload.extend(grain.cell().material.0.to_le_bytes());
        payload.push(grain.cell().durability);
        payload.extend(grain.cell_size().to_le_bytes());
        let motion = state
            .physics
            .world
            .motion(grain.body())
            .expect("loose body");
        for v in [
            motion.position.x,
            motion.position.y,
            motion.angle,
            motion.linear_velocity.x,
            motion.linear_velocity.y,
            motion.angular_velocity,
        ] {
            payload.extend(v.to_le_bytes());
        }
    }
    let blasts = state
        .terrain
        .pending
        .iter()
        .filter_map(|p| p.blast.map(|b| (p.body, b)))
        .chain(state.terrain.pending_blasts.iter().copied())
        .collect::<Vec<_>>();
    payload.extend((blasts.len() as u64).to_le_bytes());
    for (id, blast) in blasts {
        payload.extend(id.value().to_le_bytes());
        for v in [blast.center.x, blast.center.y, blast.radius, blast.speed] {
            payload.extend(v.to_le_bytes());
        }
    }
}

/// These bracket the single canonical solve; publication stays at the next
/// ordinary material boundary with mining, blasts and deposition.
pub(crate) fn capture_impacts(state: &mut SpacewarsState, dt: f32) {
    let terrain = &mut state.terrain;
    let Some(pool) = terrain.loose.as_mut() else {
        return;
    };
    pool.capture_impact_motion(
        &state.physics.world,
        terrain
            .fragments
            .values()
            .map(|f| (f.assembly.body(), &f.terrain)),
        dt,
    );
}
pub(crate) fn sample_impacts(state: &mut SpacewarsState, dt: f32) {
    if let Some(trial) = state.terrain.fracture.as_mut()
        && let Some(flexure) = &mut trial.flexure
    {
        flexure.sample(
            &state.physics.world,
            &state.terrain.planets[&0],
            &state.physics.terrain_fragments,
            dt,
        );
    }
    if let Some(trial) = state.terrain.fracture.as_mut()
        && let Some(creep) = &mut trial.creep
    {
        creep.sample(
            &state.physics.world,
            state.terrain.planets[&0].assembly.body(),
            state
                .terrain
                .fragments
                .values()
                .filter(|f| !trial.shelves.iter().any(|s| s.attached(f.id))),
            dt,
        );
    }
    if let Some(pool) = state.terrain.loose.as_mut() {
        if let Some(trial) = state.terrain.fracture.as_mut()
            && let Some(landings) = &mut trial.landings
        {
            let p = &state.terrain.planets[&0];
            landings.sample(pool, &state.physics.world, p.assembly.body(), &p.field);
        }
        if let Some(trial) = state.terrain.fracture.as_mut()
            && let Some(collisions) = &mut trial.collisions
        {
            let used = trial.landings.as_ref().and_then(|l| l.source());
            collisions.sample(pool, &state.physics.world, used);
        } else {
            let reserved = state
                .terrain
                .fracture
                .as_ref()
                .and_then(|trial| trial.landings.as_ref())
                .filter(|l| l.shatter.is_some())
                .and_then(|l| l.source());
            pool.sample_other_impacts(&state.physics.world, reserved);
        }
    }
}
pub(super) fn commit_impacts(state: &mut SpacewarsState) {
    let terrain = &mut state.terrain;
    let Some(pool) = terrain
        .loose
        .as_mut()
        .filter(|p| p.config().impact_fracture.is_some())
    else {
        return;
    };
    let previous = pool.len();
    let capacity = 64usize.saturating_sub(terrain.fragments.len());
    let commit = pool
        .fracture_impacts(
            &mut state.physics.world,
            terrain.fragments.values_mut().map(|f| TerrainBodyMut {
                terrain: &mut f.terrain,
                geometry: &mut f.geometry,
                assembly: &mut f.assembly,
            }),
            &mut terrain.next_fragment,
            capacity,
        )
        .expect("valid Spacewars impact fracture");
    if let Some(commit) = commit {
        register_release(state, commit.body.entity, previous, commit.release);
    }
}
