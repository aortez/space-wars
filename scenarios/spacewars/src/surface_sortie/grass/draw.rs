//! Show surface shoots in play and the full cross-section in the fixture.
use super::*;
use engine_common::RenderLine;

impl MatchPlanting {
    // Overlay only the surviving soil cells so changing moisture never
    // invalidates the retained terrain artwork or its collision geometry.
    pub(in crate::surface_sortie) fn draw_moisture(
        &self,
        world: &SpacewarsState,
        frame: &mut RenderFrame,
    ) {
        if !world
            .planetary_water
            .as_ref()
            .is_some_and(|w| w.world.ledger().soil_volume > 0.)
        {
            return;
        }
        let sites = self
            .patches
            .iter()
            .map(|p| (p.planet, p.origin))
            .chain(self.barren.iter().map(|b| (b.planet, b.origin)));
        for (planet, [x, y]) in sites {
            let Some(ground) = world.terrain.planets.get(&planet) else {
                continue;
            };
            let Some(pose) = world.physics.world.motion(ground.assembly.body()) else {
                continue;
            };
            let mut tint = |cell, vertices: &[Vec2]| {
                let Some(wet) = moisture::at(world, planet, cell) else {
                    return;
                };
                let dry = crate::terrain_art::color(SOIL.id);
                let blend =
                    |c: f32, damp: f32| c + (damp - c) * (f32::from(wet.saturation) / 1000.);
                let color =
                    RenderColor::rgb(blend(dry.r, 0.18), blend(dry.g, 0.11), blend(dry.b, 0.10));
                let points = vertices
                    .iter()
                    .map(|p| render_point(pose.position + p.rotate_radians(pose.angle)))
                    .collect();
                let mut poly = RenderPolygon::filled(points, color);
                poly.stroke = Some(Stroke::new(color, 0.75));
                frame.push_primitive(PLANET_LAYER + 1, RenderPrimitive::Polygon(poly));
            };
            // Interpolated surface triangles can extend outside their source
            // cell. Use the renderer's exact outline, including those tips.
            for chunk in ground.geometry.chunks() {
                let bounds = ground.field.chunk_bounds(chunk.id).unwrap();
                if x + HALF_WIDTH < bounds.min.x
                    || x - HALF_WIDTH > bounds.max.x
                    || y + HALF_WIDTH < bounds.min.y
                    || y - HALF_WIDTH > bounds.max.y
                {
                    continue;
                }
                for p in &chunk.polygons {
                    if p.material == SOIL.id {
                        tint(p.source, &p.vertices);
                    }
                }
                for r in &chunk.rectangles {
                    if r.material != SOIL.id {
                        continue;
                    }
                    for i in 0..r.width {
                        for j in 0..r.height {
                            let cell = CellCoord::new(r.min.x + i as i32, r.min.y + j as i32);
                            let center = ground.field.cell_center(cell);
                            let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
                                .map(|(x, y)| center + Vec2::new(x, y) * ground.field.cell_size());
                            tint(cell, &corners);
                        }
                    }
                }
            }
        }
    }
}

impl Bed {
    pub(in crate::surface_sortie) fn draw(
        &self,
        frame: &mut RenderFrame,
        cross_section: bool,
        world: &SpacewarsState,
        air: &atmosphere::AtmosphereField,
        tick: u64,
    ) {
        #[cfg(feature = "plant-qualification")]
        let _draw = qualification::DRAW.start();
        let o = self.plants.observe();
        let layer = PLANET_LAYER + 1;
        if let Some(p) = self.loose_seed_position(world, tick) {
            // Keep it above the grass and the cyan hatch marker. The
            // pilot and hull can still cover it.
            let mut seed =
                RenderCircle::filled(render_point(p), 0.12, RenderColor::rgb(1., 0.78, 0.15));
            seed.stroke = Some(Stroke::new(RenderColor::rgb(0.27, 0.16, 0.03), 1.));
            frame.push_primitive(SHIP_LAYER, RenderPrimitive::Circle(seed));
        }
        for seed in &o.grass_seeds.sown {
            let g = &seed.grass;
            let Some(r) = field(world, g.support.body, self.availability) else {
                continue;
            };
            if r.assembly.plant_support() != g.support || r.soil(g.origin).is_none() {
                continue;
            }
            // A planted kernel lies flush with the moving soil. It greens
            // as it soaks, unlike the round gold seed the pilot can collect.
            let cell = std::array::from_fn(|i| g.origin[i] + g.up[i]);
            let local = r.terrain.cell_center(CellCoord::new(cell[0], cell[1]));
            let surface = projected_local(&r, cell, g.up, local) - vector(g.up) * 0.5;
            let motion = r.world.motion(r.assembly.body()).unwrap();
            let p = motion.position + surface.rotate_radians(motion.angle);
            let up = vector(g.up).rotate_radians(motion.angle);
            let right = Vec2::new(up.y, -up.x);
            let points = [
                (-0.19, 0.),
                (-0.09, 0.088),
                (0.07, 0.103),
                (0.19, 0.04),
                (0.09, -0.05),
                (-0.09, -0.05),
            ]
            .into_iter()
            .map(|(x, y)| render_point(p + right * x + up * y))
            .collect();
            let color = if seed.moist_ticks > 0 {
                RenderColor::rgb(0.76, 0.88, 0.29)
            } else {
                RenderColor::rgb(1., 0.72, 0.2)
            };
            let mut kernel = RenderPolygon::filled(points, color);
            kernel.stroke = Some(Stroke::new(RenderColor::rgb(0.24, 0.15, 0.03), 1.));
            frame.push_primitive(SHIP_LAYER, RenderPrimitive::Polygon(kernel));
        }
        let fiber = RenderColor::rgb(0.94, 0.73, 0.39);
        let mut strand = |a, b, width| {
            frame.push_primitive(
                layer,
                RenderPrimitive::Line(RenderLine::new(
                    render_point(a),
                    render_point(b),
                    Stroke::new(fiber, width),
                )),
            );
        };
        // Draw the paid links up to the surface, never up the blade itself.
        let joint = |t: &Tissue| {
            let Pose {
                position: p, up, ..
            } = self.poses[&t.id];
            if t.role == Role::Shoot {
                p - up * 0.5
            } else {
                p
            }
        };
        let exposed = |t: &Tissue| {
            self.recovery
                .as_ref()
                .is_some_and(|g| t.support.is_none() || g.offsets.contains_key(&t.id))
        };
        if let Some(g) = &self.recovery {
            // A short dotted tip shows unpaid growth at the actual joint.
            // The new underground cell appears only after the purchase.
            for &id in g.points.keys() {
                let Some(a) = g.policy.attempt(id) else {
                    continue;
                };
                if a.growth.is_zero() {
                    continue;
                }
                let Some(m) = world
                    .physics
                    .world
                    .motion(physics::primary_body(PhysicsId::new(a.site.support.body)))
                else {
                    continue;
                };
                let p = self.poses[&id].position;
                let down = -vector(a.site.up).rotate_radians(m.angle);
                let progress =
                    a.growth.as_secs_f32() / f32::from(self.primary().traits.growth_interval_ticks);
                for i in 0..(progress * 5.).ceil() as usize {
                    let at = p + down * (0.1 * i as f32);
                    strand(at, at + down * 0.055, 1.5);
                }
            }
        }
        if cross_section
            || !self.clips.is_empty()
            || self
                .recovery
                .as_ref()
                .is_some_and(|g| !g.offsets.is_empty())
        {
            let by_id: BTreeMap<_, _> = o.tissues.iter().map(|t| (t.id, t)).collect();
            for (a, b) in o.connections {
                if by_id[&a].role == Role::Moss
                    || (!cross_section && !(exposed(by_id[&a]) && exposed(by_id[&b])))
                {
                    continue;
                }
                strand(joint(by_id[&a]), joint(by_id[&b]), 2.0);
            }
            for t in &o.tissues {
                let up = self.poses[&t.id].up;
                let right = Vec2::new(up.y, -up.x);
                if t.role == Role::Root && (cross_section || exposed(t)) {
                    let p = joint(t);
                    for side in [-1., 1.] {
                        let fork = p + right * (side * 0.21) - up * 0.18;
                        strand(p, fork, 1.5);
                        strand(fork, fork + right * (side * 0.09) - up * 0.2, 1.);
                    }
                }
            }
        }
        for t in &o.tissues {
            if t.role == Role::Moss {
                let anchor = self.moss.as_ref().unwrap().anchors[&t.id];
                if !anchor.buried || t.support.is_none() {
                    cushion(frame, layer, self.poses[&t.id], t, anchor);
                }
                continue;
            }
            if !cross_section && t.role != Role::Shoot && !exposed(t) {
                continue;
            }
            let up = self.poses[&t.id].up;
            let right = Vec2::new(up.y, -up.x);
            let p = joint(t);
            if t.role != Role::Shoot {
                frame.push_primitive(
                    layer,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        render_point(p),
                        if t.role == Role::Root { 0.074 } else { 0.042 },
                        fiber,
                    )),
                );
                continue;
            }
            // Show paid development as length and a stable lean per shoot.
            let vigor = f32::from(t.health) * 0.01;
            let h = damage::shoot_height(t);
            let lean = (t.id % 7) as f32 * 0.025 - 0.075;
            // Rooted blades flex only above the foot. Detached clippings
            // retain their own motion, and sway never shifts damage geometry.
            let flow = if t.health > 0 {
                crosswind(air, t.support, self.poses[&t.id])
            } else {
                0.
            };
            let phase = tick as f32 * 0.057 + t.id as f32 * 0.17;
            let sway = flow * (0.24 + 0.10 * libm::sinf(phase) + 0.045 * libm::sinf(phase * 2.3));
            let flower = o.grass_seeds.flower(
                t,
                o.tick,
                (tick % TICKS_PER_SECOND) as f32 / TICKS_PER_SECOND as f32,
            );
            if let Some(head) = flower {
                let tip = p + up * h + right * (lean + sway - 0.13);
                head.draw(frame, layer, tip, up, sway);
            }
            for (offset, length, color) in [
                (-0.38, 0.61, RenderColor::rgb(0.15, 0.59, 0.30)),
                (0.38, 0.71, RenderColor::rgb(0.40, 0.78, 0.22)),
                (-0.13, 1., RenderColor::rgb(0.68, 0.91, 0.27)),
                (0.14, 0.81, RenderColor::rgb(0.27, 0.71, 0.29)),
            ] {
                let point = |x, y| render_point(p + right * x + up * y);
                let x = offset + lean + sway * length;
                let y = length * h;
                // Show the last physiological sample, independent of camera
                // and renderer. A shaded blade is still alive.
                let color = if t.shade_ticks > 0 {
                    RenderColor::rgb(0.25 * color.r, 0.55 * color.g, 0.75 * color.b + 0.18)
                } else {
                    color
                };
                let fill = RenderColor::rgb(
                    color.r * vigor + 0.69 * (1. - vigor),
                    color.g * vigor + 0.41 * (1. - vigor),
                    color.b * vigor + 0.12 * (1. - vigor),
                );
                frame.push_primitive(
                    layer,
                    RenderPrimitive::Polygon(RenderPolygon::filled(
                        vec![
                            point(-0.07, 0.),
                            point(x * 0.32 - 0.05, y * 0.57),
                            point(x, y),
                            point(x * 0.32 + 0.05, y * 0.57),
                            point(0.07, 0.),
                        ],
                        flower.map_or(fill, |head| head.blade(fill)),
                    )),
                );
            }
        }
    }
}

// The silhouette stays fixed to the tissue as the planet turns. Merge
// neighboring cushions at their feet and keep the tips below a grass blade.
fn cushion(frame: &mut RenderFrame, layer: i32, pose: Pose, t: &Tissue, anchor: moss::Anchor) {
    let up = pose.up;
    let right = Vec2::new(up.y, -up.x);
    // A diagonal neighbor touches the vertex, half a cell diagonal
    // from the sample. Fold both halves down their own face.
    let corner = !anchor.up.contains(&0);
    let foot = pose.position - up * anchor.reach();
    let point = |x: f32, y: f32| {
        let y = if corner { y - x.abs() } else { y };
        render_point(foot + right * x + up * y)
    };
    let vigor = f32::from(t.health) / 100.;
    let tint = |r, g, b| {
        let (r, g, b) = if t.shade_ticks > 0 {
            (r * 0.52, g * 0.65, b * 0.9 + 0.08)
        } else {
            (r, g, b)
        };
        RenderColor::rgb(
            r * vigor + 0.46 * (1. - vigor),
            g * vigor + 0.30 * (1. - vigor),
            b * vigor + 0.16 * (1. - vigor),
        )
    };
    let mut polygon = |points, fill| {
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, fill)),
        )
    };
    let base = tint(0.035, 0.32, 0.24);
    let leaf = tint(0.10, 0.66, 0.40);
    let tip = tint(0.61, 0.89, 0.33);
    polygon(
        vec![
            point(-0.51, -0.02),
            point(-0.47, 0.12),
            point(0., 0.13),
            point(0.45, 0.13),
            point(0.51, -0.02),
            point(0., -0.02),
        ],
        base,
    );
    for i in 0..4 {
        let x = -0.375 + i as f32 * 0.25;
        let height = (0.19 + ((t.id * 13 + i * 7) % 5) as f32 * 0.026) * (0.65 + 0.35 * vigor);
        for (dy, color) in [(0., base), (0.045, leaf)] {
            let y = height + dy;
            polygon(
                vec![
                    point(x - 0.16, 0.02 + dy),
                    point(x - 0.145, y * 0.66),
                    point(x - 0.08, y * 0.93),
                    point(x + 0.025, y),
                    point(x + 0.12, y * 0.77),
                    point(x + 0.155, 0.05 + dy),
                ],
                color,
            );
        }
        polygon(
            vec![
                point(x - 0.126, height * 0.8 + 0.04),
                point(x - 0.08, height * 0.94 + 0.045),
                point(x + 0.025, height + 0.045),
                point(x + 0.075, height * 0.89 + 0.045),
                point(x - 0.05, height * 0.86 + 0.045),
            ],
            tip,
        );
    }
}
