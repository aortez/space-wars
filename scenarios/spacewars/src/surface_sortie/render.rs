use super::*;
use engine_common::RenderLine;

mod storm;

const LIGHT: RenderColor = RenderColor::rgb(0.86, 0.93, 0.97);
const CYAN: RenderColor = RenderColor::rgb(0.25, 0.93, 0.8);
const ORANGE: RenderColor = RenderColor::rgb(1.0, 0.58, 0.23);
const AMBER: RenderColor = RenderColor::rgb(1.0, 0.82, 0.25);
/// Each shell is a run of concentric disks in descending radius. The
/// rasterizer can blend their quadratic fade in one pass. Other renderers
/// (including remote viewers) can draw the individual primitives directly.
pub const ATMOSPHERE_LAYER: i32 = -23;
const WIND_LAYER: i32 = -19;
pub const ATMOSPHERE_BANDS: usize = 20;

fn camera(state: &SurfaceSortieState, player: usize) -> Camera2 {
    super::camera::target(state, player, false).camera
}

pub(super) fn frame(state: &SurfaceSortieState, player: usize) -> RenderFrame {
    frame_in_view(state, player, None)
}

pub(super) fn frame_in_view(
    state: &SurfaceSortieState,
    player: usize,
    viewport: Option<RenderPoint>,
) -> RenderFrame {
    frame_with_camera(state, player, camera(state, player), viewport)
}

pub(super) fn frame_with_camera(
    state: &SurfaceSortieState,
    player: usize,
    camera: Camera2,
    viewport: Option<RenderPoint>,
) -> RenderFrame {
    frame_with_storage(state, player, camera, viewport, None, false)
}

pub(super) fn frame_with_storage(
    state: &SurfaceSortieState,
    player: usize,
    camera: Camera2,
    viewport: Option<RenderPoint>,
    mut points: Option<&mut engine_common::RenderPointPool>,
    defer_retained: bool,
) -> RenderFrame {
    let observation = state.observation(player);
    let center = Vec2::new(camera.center.x, camera.center.y);
    let height = camera.height;
    let view = viewport
        .filter(|v| v.x.is_finite() && v.y.is_finite() && v.x > 0.0 && v.y > 0.0)
        .map(|v| {
            let mut bounds = camera.world_bounds(v.x / v.y);
            // Keep border pixels/strokes even at very small raster resolutions.
            // Extra world-coordinate slack absorbs inverse-transform rounding.
            let padding = height * 6.0 / v.y.max(1.0)
                + (center.x.abs() + center.y.abs() + height) * 32.0 * f32::EPSILON;
            bounds.min.x -= padding;
            bounds.min.y -= padding;
            bounds.max.x += padding;
            bounds.max.y += padding;
            bounds
        });
    let mut frame = RenderFrame::new(camera);
    let atmosphere = draw_atmospheres(&mut frame, state, view, true);
    let mut art =
        cfg!(feature = "render-hints").then(|| state.world.terrain.render_art.borrow_mut());
    if let Some(sun) = state.world.sun {
        draw_corona(&mut frame, state, sun, -22);
        circle(
            &mut frame,
            -21,
            sun.position,
            sun.radius,
            RenderColor::rgb(1.0, 0.85, 0.25),
        );
    }
    for (planet_index, planet) in state.world.planets.iter().enumerate() {
        let radius = planet.radius * BODY_BOUNDS_RADIUS_SCALE;
        if let Some(material) = state.world.terrain.planets.get(&planet_index) {
            let motion = motion::SurfaceFrame::read(&state.world.physics, planet_index);
            terrain::render_body_with_storage(
                &mut frame,
                &material.field,
                &material.geometry,
                motion.position,
                motion.angle,
                view,
                art.as_deref_mut(),
                points.as_deref_mut(),
                defer_retained,
            );
        } else {
            circle(
                &mut frame,
                -20,
                planet.position,
                radius,
                RenderColor::rgb(0.09, 0.16, 0.23),
            );
        }
        if let Some(owner) = planet.owner_id {
            frame.push_primitive(
                -17,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(planet.position),
                    radius,
                    fill: None,
                    stroke: Some(Stroke::new(
                        render_color(state.world.players[owner].color),
                        1.5,
                    )),
                }),
            );
        }
        for index in 0..if state.has_material_ground() { 0 } else { 72 } {
            let up = Vec2::from_radians(
                planet.wrapper_angle + index as f32 * std::f32::consts::TAU / 72.0,
            );
            line(
                &mut frame,
                -18,
                planet.position + up * (radius - 1.0),
                planet.position + up * (radius - 0.08),
                RenderColor::rgb(0.28, 0.51, 0.6),
                1.0,
            );
        }
    }
    for fragment in state.world.terrain.fragments.values() {
        if let Some(body) = state.world.physics.world.motion(fragment.assembly.body()) {
            terrain::render_body_with_storage(
                &mut frame,
                &fragment.terrain,
                &fragment.geometry,
                body.position,
                body.angle,
                view,
                art.as_deref_mut(),
                points.as_deref_mut(),
                defer_retained,
            );
        }
    }
    if let Some(setup) = &state.planting {
        setup.draw_moisture(&state.world, &mut frame);
    }
    if let Some(bed) = &state.grass {
        bed.draw(
            &mut frame,
            state.planting.is_none(),
            &state.world,
            &atmosphere,
            state.tick(),
        );
    }
    terrain::render_loose(&mut frame, &state.world, view);
    draw_evergreens(&mut frame, state, view);
    // `viewport` is an optional culling rect only (`None` renders the unculled
    // reference frame), so water LOD and rim stroke width must depend only on
    // `camera` and not on whether culling is enabled.
    const WATER_REFERENCE_VIEWPORT_HEIGHT: f32 = 480.0;
    crate::planetary_water::live::render_in_world_on_layer(
        &state.world,
        camera,
        WATER_REFERENCE_VIEWPORT_HEIGHT,
        PLANET_LAYER + 2,
        view,
        &mut frame,
    );
    if let Some(mining) = &observation.mining
        && (mining.held
            || (!state.is_grip_trial()
                && observation.field_build.is_none()
                && observation.workshop.is_none()
                && observation.launch.is_none()
                && observation
                    .heavy_launch
                    .is_none_or(|h| state.combat_enabled() && h.launch_phase_complete())))
        && let Some((start, end)) = mining.beam
    {
        line(
            &mut frame,
            8,
            start,
            end,
            if mining.held { AMBER } else { CYAN },
            if mining.held { 2.0 } else { 0.7 },
        );
    }
    for post in &observation.outposts {
        draw_outpost(&mut frame, state, post);
    }
    for flag in observation
        .planet_claims
        .iter()
        .filter_map(|claim| claim.flag.as_ref())
    {
        draw_planet_flag(&mut frame, state, flag);
    }
    if observation.recovery.is_some() {
        for debris in state.world.debris.iter().filter(|debris| !debris.dead) {
            render_debris(&mut frame, debris, view);
        }
        render_particles(&mut frame, &state.world, view);
    }
    state
        .world
        .physics
        .bases
        .draw(&state.world.physics.world, &mut frame);
    for project in observation.planet_claims.iter().filter_map(|c| c.base) {
        if !project.complete
            && let Some(id) = project.id
        {
            draw_construction(&mut frame, state, id, project.progress());
        }
    }
    // Tanks draw as in Spacewars, beneath pilots and ships.
    for id in state.world.tank_ids() {
        if let Some(tank) = state.world.tank_snapshot(id) {
            let color = render_color(tank_color(&state.world, tank.allegiance));
            render_tank(&mut frame, &tank, color);
        }
    }
    for seat in 0..state.player_count() {
        let hand = if seat == player {
            observation.hand
        } else {
            state.hand(seat)
        };
        draw_actor(&mut frame, state, seat, hand);
    }
    if let Some(work) = observation.field_build {
        for root in work.pins.into_iter().flatten() {
            circle(&mut frame, 7, root, 0.065, LIGHT);
            circle(&mut frame, 8, root, 0.045, ORANGE);
        }
        if let Some(point) = work.hand {
            circle(&mut frame, 7, point, 0.08, LIGHT);
            circle(&mut frame, 8, point, 0.08 * work.progress, CYAN);
        }
    }
    if let Some(shop) = observation.workshop {
        draw_workshop(&mut frame, shop);
    }
    if let Some(pad) = observation.launch {
        draw_launch(&mut frame, pad);
    }
    for seat in 0..state.player_count() {
        if let Some(pad) = state.heavy_launch(seat) {
            let color = render_color(state.world.players[state.pilots[seat].owner.index()].color);
            draw_heavy_launch(&mut frame, pad, color, seat == player);
        }
        if let Some(repair) = state.field_repair_observation(seat)
            && repair.active
        {
            draw_field_repair_arc(&mut frame, repair, state.tick());
        }
        if let Some(salvage) = state.salvage_observation(seat)
            && (salvage.cutting || (seat == player && salvage.ready_to_cut))
        {
            draw_salvage_torch(&mut frame, salvage, state.tick());
        }
        if let Some(cut) = state.evergreen_cut_observation(seat)
            && (cut.cutting || (seat == player && cut.ready_to_cut))
        {
            draw_evergreen_saw(&mut frame, state, cut, state.tick());
        }
    }
    for outpost in state.forward_outpost_observations() {
        let color =
            render_color(state.world.players[state.pilots[outpost.owner].owner.index()].color);
        let is_friendly = state.world.same_side(outpost.owner, player);
        draw_forward_outpost(&mut frame, outpost, color, is_friendly);
    }
    if let Some(deploy) = state.forward_outpost_deploy_observation(player) {
        draw_forward_outpost_deploy_ghost(&mut frame, deploy);
    }
    if let Some(pad) = observation.heavy_launch
        && !pad.boarded
        && !pad.launch_phase_complete()
    {
        if pad.orbital_target {
            draw_orbital_rendezvous_guides(
                &mut frame,
                pad,
                state.ship_hatches(player),
                observation.position,
            );
        } else if pad.scratch_ship && pad.airborne && pad.scratch_deploy_ready {
            draw_scratch_deploy_ring(
                &mut frame,
                pad.core_position
                    .map_or(observation.position, |(pos, _)| pos),
            );
        }
    }
    if state.surface_comparison.is_some() {
        for (&index, terrain) in &state.world.terrain.planets {
            let motion = motion::SurfaceFrame::read(&state.world.physics, index);
            terrain::render_wireframe(
                &mut frame,
                &terrain.field,
                &terrain.geometry,
                motion.position,
                motion.angle,
            );
        }
        for fragment in state.world.terrain.fragments.values() {
            if let Some(motion) = state.world.physics.world.motion(fragment.assembly.body()) {
                terrain::render_wireframe(
                    &mut frame,
                    &fragment.terrain,
                    &fragment.geometry,
                    motion.position,
                    motion.angle,
                );
            }
        }
    }
    frame
}

pub(super) fn minimap(
    state: &SurfaceSortieState,
    player: usize,
    viewport_aspect: f32,
) -> RenderFrame {
    minimap_with_camera(state, player, viewport_aspect, camera(state, player))
}

pub(super) fn minimap_with_camera(
    state: &SurfaceSortieState,
    player: usize,
    viewport_aspect: f32,
    camera: Camera2,
) -> RenderFrame {
    let radius = state.world.config.universe_radius as f32;
    let mut map = RenderFrame::new(Camera2::new(
        render_point(Vec2::splat(radius)),
        radius * 2.08,
    ));
    draw_atmospheres(&mut map, state, None, false);
    map.push_primitive(
        -20,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(Vec2::splat(radius)),
            radius,
            fill: None,
            stroke: Some(Stroke::new(RenderColor::rgb(0.36, 0.43, 0.52), 1.0)),
        }),
    );
    if let Some(sun) = state.world.sun {
        draw_corona(&mut map, state, sun, -20);
        circle(
            &mut map,
            -19,
            sun.position,
            sun.radius,
            RenderColor::rgb(1.0, 0.85, 0.25),
        );
        if let Some(planet) = state.world.planets.get(state.pilots[player].planet) {
            map.push_primitive(
                -18,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(sun.position),
                    radius: planet.orbit_radius,
                    fill: None,
                    stroke: Some(Stroke::new(RenderColor::rgba(0.55, 0.6, 0.7, 0.45), 1.0)),
                }),
            );
        }
    }
    let teams = state.world.has_teams();
    for planet in &state.world.planets {
        let planet_radius = planet.radius * BODY_BOUNDS_RADIUS_SCALE;
        circle(
            &mut map,
            -10,
            planet.position,
            planet_radius,
            planet
                .owner_id
                .map_or(CYAN, |owner| render_color(state.world.players[owner].color)),
        );
        if teams && let Some(owner) = planet.owner_id {
            map.push_primitive(
                -9,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(planet.position),
                    radius: planet_radius + (radius * 0.012).max(6.0),
                    fill: None,
                    stroke: Some(Stroke::new(
                        render_color(state.world.seat_side_color(owner)),
                        1.5,
                    )),
                }),
            );
        }
    }
    for claim in &state.claims {
        let observation = state
            .claim_observation(claim.planet, player)
            .expect("indexed claim");
        let Some(flag) = observation.flag else {
            continue;
        };
        let half = (radius * 0.025).max(12.0);
        let marker = flag.position + flag.normal * (half * 2.0).max(35.0);
        let color = render_color(state.world.players[flag.player.index()].color);
        let stroke = if teams {
            render_color(state.world.seat_side_color(flag.player.index()))
        } else {
            LIGHT
        };
        line(&mut map, 1, flag.position, marker, color, 1.0);
        map.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [
                    Vec2::new(-half, -half),
                    Vec2::new(-half, half),
                    Vec2::new(half, 0.0),
                ]
                .map(|point| render_point(marker + point))
                .to_vec(),
                fill: Some(Fill::new(color)),
                stroke: Some(Stroke::new(stroke, if teams { 1.2 } else { 1.0 })),
            }),
        );
    }
    for outpost in &state.outposts {
        let planet = &state.world.planets[outpost.planet];
        let site = outpost.position(planet);
        // Lift the symbol off the planet rim, with a leader to its exact location;
        // the tiny ship/creature icons must remain distinguishable nearby.
        // Generated worlds are much wider than the small lab. Keep ownership
        // squares large enough to show their fill inside the one-pixel outline.
        let half_size = if state.travel_enabled() {
            (radius * 0.025).max(12.0)
        } else {
            12.0
        };
        let marker = site + outpost.up(planet) * (half_size * 2.0).max(35.0);
        let owner_color = outpost_color(state, outpost.owner);
        line(&mut map, 1, site, marker, owner_color, 1.0);
        map.push_primitive(
            1,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [
                    Vec2::new(-half_size, -half_size),
                    Vec2::new(half_size, -half_size),
                    Vec2::new(half_size, half_size),
                    Vec2::new(-half_size, half_size),
                ]
                .map(|point| render_point(marker + point))
                .to_vec(),
                fill: Some(Fill::new(owner_color)),
                stroke: Some(Stroke::new(LIGHT, 1.0)),
            }),
        );
    }
    // A tank is marked as a flag is, above it against its gravity with a
    // leader down to it, in its side's color: a hull upright against that
    // gravity, with a barrel from the middle of its top along the cannon's
    // aim. The cannon aims above that gravity's horizontal, so the barrel
    // stays clear of the hull whichever way the tank faces. A tank's mark
    // covers a flag's beside it, and the ships and pilots cover both.
    let half = (radius * 0.025).max(12.0);
    let lift = (half * 2.0).max(35.0);
    for id in state.world.tank_ids() {
        let Some(tank) = state.world.tank_snapshot(id) else {
            continue;
        };
        let ground = tank.assembly.chassis.position;
        let marker = ground + tank.up * lift;
        let across = Vec2::new(tank.up.y, -tank.up.x);
        let color = render_color(tank_color(&state.world, tank.allegiance));
        line(&mut map, 1, ground, marker, color, 1.0);
        map.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [
                    Vec2::new(-half, -half * 0.6),
                    Vec2::new(half, -half * 0.6),
                    Vec2::new(half * 0.6, half * 0.4),
                    Vec2::new(-half * 0.6, half * 0.4),
                ]
                .map(|point| render_point(marker + across * point.x + tank.up * point.y))
                .to_vec(),
                fill: Some(Fill::new(color)),
                stroke: Some(Stroke::new(LIGHT, 1.0)),
            }),
        );
        if !tank.phase.operational() {
            line(
                &mut map,
                2,
                marker - across * half,
                marker + across * half,
                AMBER,
                2.0,
            );
            continue;
        }
        let turret = marker + tank.up * half * 0.4;
        let muzzle = turret + tank.muzzle_direction * half * 1.2;
        line(&mut map, 2, turret, muzzle, color, 2.0);
    }
    // Planetary Start launch complexes, blast canopies, and armed anti-air
    // `DefenseTurret` 130 m flak envelopes (absent outside Planetary Start so
    // standard `Start: Ships` minimaps stay unchanged).
    for seat in 0..state.player_count() {
        let Some(pad) = state.heavy_launch(seat) else {
            continue;
        };
        let Some(f) = pad.foundry else {
            continue;
        };
        let up = pad.pad_up.unwrap_or(Vec2::Y).normalized();
        let across = Vec2::new(up.y, -up.x);
        let site_color = render_color(state.world.players[state.pilots[seat].owner.index()].color);
        let pre_launch = !pad.launch_phase_complete();
        let marker = f.position + up * (lift * 1.15);
        line(&mut map, 1, f.position, marker, site_color, 1.0);
        // Launchpad gantry diamond: gold rim while pre-launch, light rim once in orbit.
        let outline = if pre_launch { AMBER } else { LIGHT };
        map.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [
                    Vec2::new(0.0, -half * 0.70),
                    Vec2::new(half * 0.85, 0.0),
                    Vec2::new(0.0, half * 0.85),
                    Vec2::new(-half * 0.85, 0.0),
                ]
                .map(|point| render_point(marker + across * point.x + up * point.y))
                .to_vec(),
                fill: Some(Fill::new(site_color)),
                stroke: Some(Stroke::new(outline, if pre_launch { 1.4 } else { 1.0 })),
            }),
        );
        if pre_launch {
            // Subtle vertical rocket spire above pre-launch complexes so orbital
            // pilots immediately distinguish active launch sites from built bases.
            line(
                &mut map,
                2,
                marker + up * (half * 0.85),
                marker + up * (half * 1.55),
                AMBER,
                1.6,
            );
        }
        if pad.canopy.is_some_and(|c| c.anchored) {
            // Protective overhead blast-canopy cap bar above the launch marker.
            let roof_c = marker + up * (half * 1.15);
            line(
                &mut map,
                2,
                roof_c - across * (half * 0.95),
                roof_c + across * (half * 0.95),
                CYAN,
                1.8,
            );
        }
        if let Some(t) = pad.turret.filter(|t| t.anchored) {
            let flak_color = if t.target_locked {
                RenderColor::rgba(1.0, 0.30, 0.16, 0.88)
            } else {
                RenderColor::rgba(site_color.r, site_color.g, site_color.b, 0.42)
            };
            map.push_primitive(
                -8,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(t.position),
                    radius: super::heavy_launch::defense::TURRET_RANGE,
                    fill: None,
                    stroke: Some(Stroke::new(
                        flak_color,
                        if t.target_locked { 1.8 } else { 1.0 },
                    )),
                }),
            );
            circle(
                &mut map,
                2,
                t.position + up * (half * 0.45),
                (half * 0.38).max(4.5),
                if t.target_locked {
                    RenderColor::rgb(1.0, 0.30, 0.16)
                } else {
                    site_color
                },
            );
        }
    }
    // Deployed multi-planet Forward Field Foundry outposts: cyan-rimmed
    // diamond, canopy roof bar, and real 130 m anti-air flak envelope.
    for outpost in state.forward_outpost_observations() {
        let up = outpost.pad_up.normalized();
        let across = Vec2::new(up.y, -up.x);
        let site_color =
            render_color(state.world.players[state.pilots[outpost.owner].owner.index()].color);
        let f_pos = outpost.foundry.position;
        let marker = f_pos + up * (lift * 1.10);
        line(&mut map, 1, f_pos, marker, site_color, 1.0);
        let outline = if outpost.foundry.anchored {
            CYAN
        } else {
            ORANGE
        };
        map.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [
                    Vec2::new(0.0, -half * 0.65),
                    Vec2::new(half * 0.78, 0.0),
                    Vec2::new(0.0, half * 0.78),
                    Vec2::new(-half * 0.78, 0.0),
                ]
                .map(|point| render_point(marker + across * point.x + up * point.y))
                .to_vec(),
                fill: Some(Fill::new(site_color)),
                stroke: Some(Stroke::new(outline, 1.4)),
            }),
        );
        if outpost.canopy.is_some_and(|c| c.anchored) {
            let roof_c = marker + up * (half * 1.08);
            line(
                &mut map,
                2,
                roof_c - across * (half * 0.90),
                roof_c + across * (half * 0.90),
                CYAN,
                1.8,
            );
        }
        if outpost.stronghold {
            circle(
                &mut map,
                3,
                marker,
                (half * 0.28).max(2.6),
                RenderColor::rgb(0.35, 1.0, 0.58),
            );
        }
        if outpost.foundry.anchored && outpost.base_waiting_minerals {
            circle(
                &mut map,
                3,
                marker + across * (half * 1.15) + up * (half * 0.25),
                (half * 0.26).max(2.4),
                AMBER,
            );
        }
        if let Some(t) = outpost.turret.filter(|t| t.anchored) {
            let flak_color = if t.target_locked {
                RenderColor::rgba(1.0, 0.30, 0.16, 0.88)
            } else {
                RenderColor::rgba(site_color.r, site_color.g, site_color.b, 0.42)
            };
            map.push_primitive(
                -8,
                RenderPrimitive::Circle(RenderCircle {
                    center: render_point(t.position),
                    radius: super::heavy_launch::defense::TURRET_RANGE,
                    fill: None,
                    stroke: Some(Stroke::new(
                        flak_color,
                        if t.target_locked { 1.8 } else { 1.0 },
                    )),
                }),
            );
            circle(
                &mut map,
                2,
                t.position + up * (half * 0.45),
                (half * 0.38).max(4.5),
                if t.target_locked {
                    RenderColor::rgb(1.0, 0.30, 0.16)
                } else {
                    site_color
                },
            );
        }
    }
    // Use exactly the displayed camera, including smoothing and resizes.
    let aspect = if viewport_aspect.is_finite() && viewport_aspect > 0.0 {
        viewport_aspect
    } else {
        1.0
    };
    map.push_primitive(
        0,
        RenderPrimitive::Polygon(RenderPolygon {
            points: camera.viewport_corners(aspect).to_vec(),
            fill: None,
            stroke: Some(Stroke::new(LIGHT, 1.0)),
        }),
    );
    for player in 0..state.player_count() {
        let ship = &state.world.ships[state.pilots[player].vehicle.0];
        if !ship.dead {
            map.push_primitive(
                2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: [
                        Vec2::new(0.0, 20.0),
                        Vec2::new(-12.0, -12.0),
                        Vec2::new(0.0, -5.0),
                        Vec2::new(12.0, -12.0),
                    ]
                    .map(|offset| {
                        render_point(
                            ship.position
                                + physics::ship_pivot(ship.form)
                                + (offset
                                    * if ship.form == ShipForm::EscapePod {
                                        0.7
                                    } else {
                                        1.0
                                    })
                                .rotate_radians(ship.rotation_radians),
                        )
                    })
                    .to_vec(),
                    fill: Some(Fill::new(render_color(state.world.players[player].color))),
                    stroke: Some(Stroke::new(
                        if teams {
                            render_color(state.world.seat_side_color(player))
                        } else {
                            LIGHT
                        },
                        if teams { 1.4 } else { 1.0 },
                    )),
                }),
            );
        }
        if let Some(snapshot) = state.spaceling_snapshot(player) {
            map.push_primitive(
                3,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: [
                        Vec2::new(0.0, 12.0),
                        Vec2::new(-10.0, 0.0),
                        Vec2::new(0.0, -12.0),
                        Vec2::new(10.0, 0.0),
                    ]
                    .map(|offset| render_point(snapshot.motion.position + offset))
                    .to_vec(),
                    fill: Some(Fill::new(pilot_color(state, player))),
                    stroke: Some(Stroke::new(LIGHT, 1.0)),
                }),
            );
        }
    }
    map
}

fn outpost_color(state: &SurfaceSortieState, owner: Option<PlayerId>) -> RenderColor {
    owner.map_or(AMBER, |owner| {
        render_color(state.world.players[owner.index()].color)
    })
}

// The percentage over the frame reports integrity. Attach the build
// progress to the actual roof so it follows a falling or tilted scaffold.
fn draw_construction(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    id: bases::BaseId,
    progress: f32,
) {
    let m = state
        .world
        .physics
        .world
        .motion(id.body())
        .expect("live scaffold");
    let roof = m.position + Vec2::Y.rotate_radians(m.angle) * (bases::HEIGHT * 0.5 + 0.22);
    let span = Vec2::X.rotate_radians(m.angle) * bases::WIDTH;
    let start = roof - span * 0.5;
    line(
        frame,
        LABEL_LAYER,
        start,
        start + span,
        RenderColor::rgb(0.07, 0.13, 0.2),
        4.,
    );
    if progress > 0. {
        line(
            frame,
            LABEL_LAYER,
            start,
            start + span * progress,
            AMBER,
            2.,
        );
    }
}

fn draw_planet_flag(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    flag: &PlanetFlagObservation,
) {
    let up = flag.normal;
    let right = Vec2::new(up.y, -up.x);
    let local = |x, y| flag.position + right * x + up * y;
    line(frame, 0, local(0.0, 0.0), local(0.0, 3.6), LIGHT, 1.5);
    let top = 0.9 + flag.raised_fraction * 2.7;
    let teams = state.world.has_teams();
    let flag_stroke = if teams {
        render_color(state.world.seat_side_color(flag.player.index()))
    } else {
        LIGHT
    };
    frame.push_primitive(
        1,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [(0.0, top), (1.8, top - 0.45), (0.0, top - 0.9)]
                .map(|(x, y)| render_point(local(x, y)))
                .to_vec(),
            fill: Some(Fill::new(render_color(
                state.world.players[flag.player.index()].color,
            ))),
            stroke: Some(Stroke::new(flag_stroke, if teams { 1.2 } else { 1.0 })),
        }),
    );
}

fn draw_outpost(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    observation: &OutpostObservation,
) {
    let planet = &state.world.planets[observation.planet];
    let up = observation.surface_normal;
    let right = Vec2::new(up.y, -up.x);
    let base = observation.position;
    let local = |x, y| base + right * x + up * y;
    let owner_color = outpost_color(state, observation.owner);
    // Service radius is an eligibility hint, not a docking region or force.
    // Its underground half is occluded by the planet fill.
    let range_color = if observation.owner.is_some() {
        RenderColor::rgba(0.3, 0.9, 0.7, 0.35)
    } else {
        RenderColor::rgba(1.0, 0.82, 0.25, 0.2)
    };
    for segment in (0..64).step_by(2) {
        let a = segment as f32 * std::f32::consts::TAU / 64.0;
        let b = (segment + 1) as f32 * std::f32::consts::TAU / 64.0;
        line(
            frame,
            -21,
            base + Vec2::from_radians(a) * observation.repair_range,
            base + Vec2::from_radians(b) * observation.repair_range,
            range_color,
            1.0,
        );
    }
    for segment in 0..12 {
        let a = (segment as f32 / 12.0 * 2.0 - 1.0) * observation.capture_range
            / (planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let b = ((segment + 1) as f32 / 12.0 * 2.0 - 1.0) * observation.capture_range
            / (planet.radius * BODY_BOUNDS_RADIUS_SCALE);
        let radius = planet.radius * BODY_BOUNDS_RADIUS_SCALE + 0.08;
        line(
            frame,
            -5,
            planet.position + up.rotate_radians(a) * radius,
            planet.position + up.rotate_radians(b) * radius,
            owner_color,
            2.0,
        );
    }
    let quad = |left, bottom, right, top, fill| {
        RenderPrimitive::Polygon(RenderPolygon {
            points: [(left, bottom), (right, bottom), (right, top), (left, top)]
                .map(|(x, y)| render_point(local(x, y)))
                .to_vec(),
            fill: Some(Fill::new(fill)),
            stroke: Some(Stroke::new(LIGHT, 1.0)),
        })
    };
    let half = physics::OUTPOST_TERMINAL_HALF_SIZE;
    frame.push_primitive(
        -4,
        quad(
            -half.x,
            -0.02,
            half.x,
            half.y * 2.0 - 0.02,
            RenderColor::rgb(0.2, 0.27, 0.35),
        ),
    );
    frame.push_primitive(
        -3,
        quad(
            -0.48,
            0.9,
            0.48,
            1.8,
            if observation.owner.is_some() {
                CYAN
            } else {
                AMBER
            },
        ),
    );
    line(frame, -3, local(0.6, 1.8), local(0.6, 3.6), LIGHT, 1.5);
    if observation.owner.is_some() {
        frame.push_primitive(-2, quad(0.6, 2.75, 2.1, 3.6, owner_color));
    }
    frame.push_primitive(
        -2,
        quad(-1.2, 2.6, 0.25, 2.8, RenderColor::rgb(0.08, 0.1, 0.16)),
    );
    if observation.capture_progress > 0.0 {
        frame.push_primitive(
            -1,
            quad(
                -1.2,
                2.6,
                -1.2 + 1.45 * observation.capture_progress,
                2.8,
                owner_color,
            ),
        );
    }
    text(
        frame,
        local(0.0, 4.4),
        observation.owner.map_or_else(
            || "NEUTRAL OUTPOST".to_owned(),
            |owner| format!("P{} OUTPOST", owner.index() + 1),
        ),
        owner_color,
        12.0,
    );
}

pub(super) fn draw_spaceling(
    frame: &mut RenderFrame,
    snapshot: SpacelingSnapshot,
    facing: f32,
    phase: f32,
    color: RenderColor,
    hand: Option<SurfaceHand>,
    look: Option<Vec2>,
) {
    let center = snapshot.motion.position;
    let scale = spaceling_geometry::SCALE;
    let local = |x, y| center + (Vec2::new(x, y) * scale).rotate_radians(snapshot.motion.angle);
    let suit = match snapshot.balance {
        SpacelingBalance::Balanced => color,
        SpacelingBalance::KnockedDown => RenderColor::rgb(1.0, 0.25, 0.25),
        SpacelingBalance::Recovering => RenderColor::rgb(1.0, 0.85, 0.3),
    };
    let stride = if snapshot.grounded() && snapshot.balance == SpacelingBalance::Balanced {
        libm::sinf(phase)
            * (snapshot.relative_speed.abs() / SurfaceSortieState::spec().walk_speed).min(1.0)
    } else {
        0.2
    };
    for side in [-1.0, 1.0] {
        let swing = stride * side;
        let foot = if snapshot.swimming {
            let kick = side * libm::sinf(snapshot.swim_seconds * std::f32::consts::TAU * 1.8);
            local(side * 0.24 + facing * 0.18 * kick, -0.72 + 0.15 * kick)
        } else {
            local(side * 0.12 + swing * 0.25, -0.8)
        };
        limb(frame, local(side * 0.1, -0.15), foot, LIGHT, 0.13 * scale);
        let shoulder = local(side * 0.2, 0.3);
        if let Some(SurfaceHand::Holding {
            point, side: held, ..
        }) = hand
            && held == side
        {
            let elbow = shoulder.midpoint(point) - snapshot.up * (0.14 * scale);
            limb(frame, shoulder, elbow, suit, 0.12 * scale);
            limb(frame, elbow, point, LIGHT, 0.12 * scale);
            circle(frame, 5, point, 0.13 * scale, AMBER);
        } else if snapshot.swimming {
            // Both hands scull in unison while legs alternate, matching Clock's spaceling.
            let lift =
                -0.2 + 0.75 * libm::cosf(snapshot.swim_seconds * std::f32::consts::TAU * 1.8);
            let arm_angle = if side > 0.0 {
                lift
            } else {
                std::f32::consts::PI - lift
            };
            let hand_pos =
                shoulder + Vec2::from_radians(arm_angle + snapshot.motion.angle) * (0.5 * scale);
            limb(frame, shoulder, hand_pos, suit, 0.12 * scale);
        } else {
            limb(
                frame,
                shoulder,
                local(side * 0.36 - swing * 0.12, -0.12),
                suit,
                0.12 * scale,
            );
        }
    }
    if let Some(SurfaceHand::Reachable { point, .. }) = hand {
        circle(frame, 5, point, 0.12 * scale, AMBER);
    }
    frame.push_primitive(
        3,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [(-0.23, -0.2), (0.23, -0.2), (0.26, 0.4), (-0.26, 0.4)]
                .map(|(x, y)| render_point(local(x, y)))
                .to_vec(),
            fill: Some(Fill::new(suit)),
            stroke: Some(Stroke::new(LIGHT, 1.0)),
        }),
    );
    circle(frame, 4, local(0.0, 0.63), 0.25 * scale, LIGHT);
    circle(
        frame,
        5,
        look.map_or_else(
            || local(facing * 0.1, 0.65),
            |v| local(v.x * 0.1, 0.63 + v.y * 0.1),
        ),
        0.14 * scale,
        RenderColor::rgb(0.09, 0.16, 0.23),
    );
}

fn limb(frame: &mut RenderFrame, a: Vec2, b: Vec2, color: RenderColor, width: f32) {
    let side = (b - a)
        .normalized()
        .rotate_radians(std::f32::consts::FRAC_PI_2)
        * width
        * 0.5;
    frame.push_primitive(
        2,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [a - side, a + side, b + side, b - side]
                .map(render_point)
                .to_vec(),
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}

fn circle(frame: &mut RenderFrame, layer: i32, center: Vec2, radius: f32, color: RenderColor) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(center),
            radius,
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}

/// The terrain masks the inner disks. Put them behind every planet and
/// marker on both maps, with no outline that could look like a claim.
fn draw_atmospheres(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    view: Option<engine_common::RenderRect>,
    show_wind: bool,
) -> atmosphere::AtmosphereField {
    use crate::atmosphere::Profile;
    let _timer = crate::atmosphere::profiling::BANDS.start();
    let field = state.atmosphere_field().unwrap_or_default();
    for layer in field.layers() {
        let params = layer.profile.v1();
        let outer = layer.radius + params.height;
        let center = layer.center;
        if view.is_some_and(|v| {
            center.x + outer < v.min.x
                || center.y + outer < v.min.y
                || center.x - outer > v.max.x
                || center.y - outer > v.max.y
        }) {
            continue;
        }
        let opacity = match layer.profile {
            Profile::Airless => continue,
            Profile::Thin => 0.32,
            Profile::Thick => 0.48,
        };
        // Accumulate a quadratic fade with ordinary source-over blending.
        // Each disk supplies only the opacity missing after the larger ones.
        let mut previous = 0.0;
        for i in 0..ATMOSPHERE_BANDS {
            let depth = (i + 1) as f32 / ATMOSPHERE_BANDS as f32;
            let target = opacity * depth * depth;
            let alpha = (target - previous) / (1.0 - previous);
            circle(
                frame,
                ATMOSPHERE_LAYER,
                center,
                outer - params.height * (i as f32 / ATMOSPHERE_BANDS as f32),
                with_alpha(render_color(params.color), alpha),
            );
            previous = target;
        }
        // Keep the fast, circle-only atmosphere layer intact. The small
        // overview map needs the shell colors but has no room for trails.
        if let Some(front) = layer.storm() {
            storm::draw(frame, state, layer, front, show_wind);
        }
        if show_wind && layer.wind_m_s != 0. {
            wind_trails(frame, state, layer, view);
        }
    }
    field
}

// Sparse wisps follow concentric paths in the planet's rotating frame.
// A short tapered wake points at the bright tip even on a paused approach.
fn wind_trails(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    layer: &atmosphere::Layer,
    view: Option<engine_common::RenderRect>,
) {
    use std::f32::consts::TAU;
    let planet = state.planets()[layer.planet.index()];
    let height = layer.profile.v1().height;
    let count = ((layer.radius + 0.4 * height) * TAU / 38.)
        .round()
        .clamp(5., 24.) as usize;
    let travel = state.tick() as f32 * state.world.config.delta_time() * layer.wind_m_s;
    let z = WIND_LAYER;
    for i in 0..count {
        let lane = (i * 5 + layer.planet.index()) % 7;
        let base = atmosphere::FREE_WIND_HEIGHT;
        let radius = layer.radius + base + (height * 0.70 - base) * (lane as f32 / 6.);
        let phase = i as f32 * TAU / count as f32 + planet.wrapper_angle + travel / radius;
        let up = Vec2::from_radians(phase);
        let head = layer.center + up * radius;
        let strength = layer.flow_at(up).abs() / atmosphere::MAX_WIND_M_S;
        let length = 5. + 8. * strength;
        if view.is_some_and(|v| {
            head.x + length < v.min.x
                || head.x - length > v.max.x
                || head.y + length < v.min.y
                || head.y - length > v.max.y
        }) {
            continue;
        }
        let sign = layer.wind_m_s.signum();
        let trail =
            |distance: f32| layer.center + up.rotate_radians(-sign * distance / radius) * radius;
        let color = |alpha| RenderColor::rgba(0.85, 0.94, 1., alpha);
        let mid = trail(0.45 * length);
        line(frame, z, trail(length), mid, color(0.21), 1.);
        line(frame, z, mid, head, color(0.50), 1.5);
        let tip = trail(0.20 * length);
        for side in [-1., 1.] {
            line(
                frame,
                z,
                tip + up * (side * 0.09 * length),
                head,
                color(0.66),
                1.3,
            );
        }
    }
}

fn draw_corona(frame: &mut RenderFrame, state: &SurfaceSortieState, sun: SunState, layer: i32) {
    if !state.combat_enabled() {
        return;
    }
    circle(
        frame,
        layer,
        sun.position,
        sun.radius + solar::CORONA_WIDTH,
        RenderColor::rgba(1.0, 0.28, 0.04, 0.24),
    );
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle {
            center: render_point(sun.position),
            radius: sun.radius + solar::CORONA_WIDTH,
            fill: None,
            stroke: Some(Stroke::new(RenderColor::rgba(1.0, 0.38, 0.08, 0.7), 1.0)),
        }),
    );
}

fn line(frame: &mut RenderFrame, layer: i32, a: Vec2, b: Vec2, color: RenderColor, width: f32) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Line(RenderLine::new(
            render_point(a),
            render_point(b),
            Stroke::new(color, width),
        )),
    );
}

fn text(
    frame: &mut RenderFrame,
    position: Vec2,
    label: impl Into<String>,
    color: RenderColor,
    size: f32,
) {
    let mut text = RenderText::new(render_point(position), label);
    text.anchor = TextAnchor::Center;
    text.color = color;
    text.size = size;
    frame.push_primitive(20, RenderPrimitive::Text(text));
}

fn pilot_color(state: &SurfaceSortieState, player: usize) -> RenderColor {
    if state.player_count() == 1 {
        ORANGE
    } else {
        render_color(state.world.players[player].color)
    }
}

fn draw_actor(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    player: usize,
    hand: Option<SurfaceHand>,
) {
    let ship = &state.world.ships[state.pilots[player].vehicle.0];
    let snapshot = state.spaceling_snapshot(player);
    let parked = state.vehicle_settled(player);
    if parked && !ship.dead {
        for (point, up) in state.boarding_access(player).into_iter().flatten() {
            if state.is_grip_trial() && snapshot.is_some() {
                let side = Vec2::new(up.y, -up.x);
                let tip = point + up * 0.10;
                for dir in [-1.0, 1.0] {
                    line(frame, -1, tip, tip + (up + side * dir) * 0.18, CYAN, 3.0);
                }
            } else if state.planting.is_some() {
                // A pilot can sow at the hatch. Keep the site visible as
                // the kernel turns into a shoot.
                frame.push_primitive(
                    -1,
                    RenderPrimitive::Circle(RenderCircle {
                        center: render_point(point + up * 0.12),
                        radius: 0.38,
                        fill: None,
                        stroke: Some(Stroke::new(CYAN, 2.0)),
                    }),
                );
            } else {
                circle(frame, -1, point + up * 0.12, 0.38, CYAN);
            }
        }
    }
    if !ship.dead {
        render_ship(frame, ship);
        render_laser(frame, ship);
    }
    if !ship.dead && (ship.form == ShipForm::Ship || state.pilots[player].recovery.is_some()) {
        draw_landing_gear(
            frame,
            ship,
            state.pilots[player].landing_gear.extension(),
            parked,
        );
    }
    if !ship.dead {
        render_exhaust(frame, ship);
    }
    if let Some(snapshot) = snapshot {
        draw_spaceling(
            frame,
            snapshot,
            state.pilots[player].facing,
            state.pilots[player].gait_phase,
            pilot_color(state, player),
            hand,
            if snapshot.swimming
                && state.pilots[player].control.walk.abs() <= 0.01
                && !state.pilots[player].control.jump_held
                && hand.is_none()
            {
                state.watch_lake_fish(snapshot.motion.position, snapshot.motion.angle)
            } else {
                None
            },
        );
        if state.pilots[player].carried_seed.is_some() {
            let scale = spaceling_geometry::SCALE;
            let pocket = snapshot.motion.position
                + Vec2::new(0., 0.10 * scale).rotate_radians(snapshot.motion.angle);
            circle(
                frame,
                4,
                pocket,
                0.18 * scale,
                RenderColor::rgb(0.09, 0.16, 0.23),
            );
            circle(frame, 5, pocket, 0.12 * scale, AMBER);
        }
        if let Some(pack) = state.pilots[player].body().and_then(|body| body.jetpack()) {
            let position = snapshot.motion.position;
            let right = Vec2::new(snapshot.up.y, -snapshot.up.x);
            let scale = spaceling_geometry::SCALE;
            for side in [-1.0, 1.0] {
                let nozzle = position + (right * side * 0.28 - snapshot.up * 0.2) * scale;
                circle(frame, 5, nozzle, 0.15 * scale, CYAN);
                if pack.active {
                    line(
                        frame,
                        4,
                        nozzle,
                        nozzle - snapshot.up * (1.3 * scale),
                        ORANGE,
                        3.0 * scale,
                    );
                    line(
                        frame,
                        5,
                        nozzle,
                        nozzle - snapshot.up * (0.65 * scale),
                        LIGHT,
                        1.5 * scale,
                    );
                }
            }
        }
        if let Some(support) = snapshot.support {
            line(
                frame,
                6,
                support.position,
                support.position + support.normal * spaceling_geometry::SCALE,
                CYAN,
                2.0 * spaceling_geometry::SCALE,
            );
        }
    }
}

/// Full ships fold their visual feet into the fuselage. At full extension the
/// pads match the existing physical contacts exactly; pods retain fixed feet.
pub(super) fn draw_landing_gear(
    frame: &mut RenderFrame,
    ship: &ShipState,
    extension: f32,
    parked: bool,
) {
    let full_ship = ship.form == ShipForm::Ship;
    let extension = if full_ship {
        extension.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if ship.dead || extension <= 0.0 {
        return;
    }
    let origin = ship.position + physics::ship_pivot(ship.form);
    let transform = |point: Vec2| origin + point.rotate_radians(ship.rotation_radians);
    let (feet, radius) = physics::surface_landing_geometry(ship.form);
    for foot in feet {
        let hinge = if full_ship {
            Vec2::new(foot.x * 0.5, -2.5)
        } else {
            foot + Vec2::Y * radius * (1.3 / physics::LANDING_FOOT_RADIUS)
        };
        let position = transform(hinge + (foot - hinge) * extension);
        // Draw ship gear behind the hull, so retraction disappears into its
        // bays instead of sliding circles over the top of the ship artwork.
        let layer = if full_ship { SHIP_LAYER - 1 } else { 1 };
        line(
            frame,
            layer,
            transform(hinge),
            position,
            LIGHT,
            if full_ship { 0.35 } else { 2.0 },
        );
        circle(
            frame,
            layer,
            position,
            radius,
            if parked { CYAN } else { LIGHT },
        );
    }
}

fn draw_workshop(frame: &mut RenderFrame, shop: WorkshopObservation) {
    use engine_core::{
        canvas::{Canvas, Layer},
        workshop,
    };
    use engine_rapier::thruster::{EXHAUST_LENGTH, HALF, NOZZLE_RADIUS};
    let mut layer = Layer(frame, 6);
    let axis = Vec2::from_radians(shop.angle);
    if shop.burning {
        let bell = shop.motor - axis * HALF.x;
        let edge = Vec2::new(-axis.y, axis.x) * NOZZLE_RADIUS;
        for (scale, color) in [(1., ORANGE), (0.65, LIGHT)] {
            layer.polygon(
                &[
                    bell - edge * scale,
                    bell + edge * scale,
                    bell - axis * (EXHAUST_LENGTH * scale),
                ],
                color,
            );
        }
    }
    workshop::engine(&mut layer, shop.motor, shop.angle, HALF.x, shop.burning);
    if let Some((root, angle)) = shop.clamp {
        workshop::clamp(&mut layer, root, angle, shop.angle, HALF);
    }
    if let Some(point) = shop.hand {
        if shop.sawing {
            workshop::saw(&mut layer, point, axis, shop.progress);
        }
        layer.disc(point, 0.08, LIGHT);
        layer.disc(point, 0.08 * shop.progress, CYAN);
    }
    for pin in shop
        .foot
        .into_iter()
        .chain(shop.board_pins.into_iter().flatten())
    {
        layer.disc(pin, 0.065, LIGHT);
        layer.disc(pin, 0.045, ORANGE);
    }
}

fn draw_launch(frame: &mut RenderFrame, pad: LaunchObservation) {
    use engine_core::{
        canvas::{Canvas, Layer},
        workshop,
    };
    use engine_rapier::thruster::{EXHAUST_LENGTH, HALF, NOZZLE_RADIUS, tank};
    let mut layer = Layer(frame, 6);
    let axis = Vec2::from_radians(pad.angle);
    if pad.burning {
        let bell = pad.motor - axis * HALF.x;
        let edge = Vec2::new(-axis.y, axis.x) * NOZZLE_RADIUS;
        for (scale, color) in [(1., ORANGE), (0.65, LIGHT)] {
            layer.polygon(
                &[
                    bell - edge * scale,
                    bell + edge * scale,
                    bell - axis * (EXHAUST_LENGTH * scale),
                ],
                color,
            );
        }
    }
    if let Some(vessel) = pad.tank {
        let up = Vec2::from_radians(vessel.angle);
        let side = Vec2::new(-up.y, up.x);
        let rect = |x0: f32, x1: f32, y: f32| {
            [
                vessel.position + up * x0 - side * y,
                vessel.position + up * x1 - side * y,
                vessel.position + up * x1 + side * y,
                vessel.position + up * x0 + side * y,
            ]
        };
        // Outer pressure-vessel shell and end rim.
        layer.polygon(
            &rect(-tank::HALF.x, tank::HALF.x, tank::HALF.y),
            RenderColor::rgb(0.32, 0.39, 0.46),
        );
        layer.polygon(
            &rect(
                -tank::HALF.x + 0.012,
                tank::HALF.x - 0.012,
                tank::HALF.y - 0.018,
            ),
            RenderColor::rgb(0.50, 0.58, 0.66),
        );
        // Sight-glass cutout + live propellant fill bar rising from nozzle end.
        let gx0 = -tank::HALF.x + 0.022;
        let gx1 = tank::HALF.x - 0.022;
        let gy = tank::HALF.y - 0.055;
        layer.polygon(&rect(gx0, gx1, gy), RenderColor::rgb(0.09, 0.13, 0.18));
        let frac = if vessel.capacity > 0. {
            (vessel.fuel / vessel.capacity).clamp(0., 1.)
        } else {
            0.
        };
        if frac > 0.005 {
            let fill = gx0 + (gx1 - gx0) * frac;
            layer.polygon(&rect(gx0, fill, gy - 0.008), CYAN);
        }
    }
    workshop::engine(&mut layer, pad.motor, pad.angle, HALF.x, pad.burning);
    if let Some((root, angle)) = pad.clamp {
        workshop::clamp(&mut layer, root, angle, pad.angle, HALF);
    }
    if let Some(point) = pad.hand {
        layer.disc(point, 0.08, LIGHT);
        layer.disc(point, 0.08 * pad.progress, CYAN);
    }
    for pin in pad
        .sills
        .into_iter()
        .chain(pad.guides)
        .chain([pad.restraint])
        .flatten()
    {
        layer.disc(pin, 0.065, LIGHT);
        layer.disc(pin, 0.045, ORANGE);
    }
}

fn draw_heavy_launch(
    frame: &mut RenderFrame,
    pad: HeavyLaunchObservation,
    seat_color: RenderColor,
    is_own_site: bool,
) {
    use engine_core::{
        canvas::{Canvas, Layer},
        workshop,
    };
    use engine_rapier::{
        spaceling::joinery::heavy_launch::SLED_COLLIDER_BOXES,
        thruster::{TankSpec, ThrusterSpec},
    };
    // Field Foundry furnace hood, twin flue stacks, and glowing molten crucible
    // rendered behind the pilot & cast parts on layer 4.
    if let Some(f) = pad.foundry {
        let mut back = Layer(frame, 4);
        let f_right = Vec2::from_radians(f.angle);
        let f_up = Vec2::new(-f_right.y, f_right.x);
        let f_pt = |x: f32, y: f32| f.position + f_right * x + f_up * y;
        let f_rect = |x0: f32, x1: f32, y0: f32, y1: f32| {
            [f_pt(x0, y0), f_pt(x1, y0), f_pt(x1, y1), f_pt(x0, y1)]
        };
        // Twin industrial exhaust stacks flanking the crucible hood.
        back.polygon(
            &f_rect(-0.70, -0.54, 0.10, 0.78),
            RenderColor::rgb(0.18, 0.22, 0.27),
        );
        back.polygon(
            &f_rect(0.54, 0.70, 0.10, 0.78),
            RenderColor::rgb(0.18, 0.22, 0.27),
        );
        // Main steel furnace arch & crucible housing.
        back.polygon(
            &f_rect(-0.62, 0.62, 0.10, 0.56),
            RenderColor::rgb(0.22, 0.27, 0.33),
        );
        back.polygon(
            &f_rect(-0.50, 0.50, 0.12, 0.48),
            RenderColor::rgb(0.11, 0.13, 0.16),
        );
        // Glowing molten induction hearth interior.
        let glow_color = if f.cast_flash > 0.05 || f.smelting {
            RenderColor::rgb(1.0, 0.78, 0.22)
        } else if f.anchored {
            RenderColor::rgb(0.86, 0.36, 0.08)
        } else {
            RenderColor::rgb(0.26, 0.30, 0.35)
        };
        back.polygon(&f_rect(-0.38, 0.38, 0.13, 0.34), glow_color);
        if f.smelting || f.cast_flash > 0.05 {
            let core_r =
                0.22 + f.cast_flash * 0.28 + if f.smelting { f.progress * 0.14 } else { 0.0 };
            back.disc(
                f_pt(0.0, 0.28),
                core_r,
                RenderColor::rgba(1.0, 0.65, 0.14, 0.42),
            );
            back.disc(f_pt(0.0, 0.28), 0.11, LIGHT);
        }
        if f.anchored {
            let pin = f_pt(0.0, -0.10);
            back.disc(pin, 0.07, LIGHT);
            back.disc(pin, 0.05, ORANGE);
        } else if let Some(target) = f.anchor_target {
            back.disc(target, 0.11, RenderColor::rgba(1.0, 0.78, 0.20, 0.35));
            back.disc(target, 0.05, ORANGE);
        }
        // Background twin steel A-frame stanchions supporting the overhead
        // FoundryCanopy blast roof (drawn behind the pilot and cast hardware).
        if let Some(c) = pad.canopy
            && c.anchored
        {
            let c_right = Vec2::from_radians(c.angle);
            let c_up = Vec2::new(-c_right.y, c_right.x);
            let c_half = super::heavy_launch::defense::CANOPY_HALF;
            let stanchion_col = RenderColor::rgb(0.20, 0.25, 0.31);
            let brace_col = RenderColor::rgb(0.32, 0.39, 0.46);
            let strut =
                |layer: &mut Layer<'_>, a: Vec2, b: Vec2, width: f32, color: RenderColor| {
                    let d = b - a;
                    let len = d.length();
                    if len > 1e-4 {
                        let n = Vec2::new(-d.y, d.x) * (width * 0.5 / len);
                        layer.polygon(&[a - n, b - n, b + n, a + n], color);
                    }
                };
            for s in [-1.0_f32, 1.0] {
                let foot = f_pt(s * 0.76, 0.10);
                let top = c.position + c_right * (s * 0.84) - c_up * c_half.y;
                let inner_brace = c.position + c_right * (s * 0.42) - c_up * c_half.y;
                let knee = foot + (top - foot) * 0.68;
                strut(&mut back, foot, top, 0.11, stanchion_col);
                strut(&mut back, knee, inner_brace, 0.07, brace_col);
            }
        }
    }
    let mut layer = Layer(frame, 6);
    let band = |layer: &mut Layer<'_>, a: Vec2, b: Vec2, width: f32, color: RenderColor| {
        let dir = (b - a).normalized();
        let n = Vec2::new(-dir.y, dir.x) * (width * 0.5);
        layer.polygon(&[a - n, b - n, b + n, a + n], color);
    };
    let sled_right = Vec2::from_radians(pad.sled_angle);
    let sled_up = Vec2::new(-sled_right.y, sled_right.x);
    let sled_box = |center: Vec2, half: Vec2| {
        let p = |x, y| pad.sled + sled_right * (center.x + x) + sled_up * (center.y + y);
        [
            p(-half.x, -half.y),
            p(half.x, -half.y),
            p(half.x, half.y),
            p(-half.x, half.y),
        ]
    };
    for (part, (center, half)) in SLED_COLLIDER_BOXES.into_iter().enumerate() {
        let color = if part < 2 {
            workshop::STEEL
        } else if part < 4 {
            RenderColor::rgb(0.28, 0.35, 0.42)
        } else if part == 6 {
            workshop::BRASS
        } else {
            RenderColor::rgb(0.22, 0.29, 0.36)
        };
        layer.polygon(&sled_box(center, half), color);
    }

    // Heavy Tier-2 booster exhaust plume + casing + de Laval nozzle bell.
    let spec = ThrusterSpec::HEAVY;
    if pad.booster_present {
        let axis = Vec2::from_radians(pad.booster_angle);
        let plume_axis = Vec2::from_radians(pad.booster_angle + pad.gimbal);
        if pad.burning {
            let bell = pad.booster - axis * spec.half.x;
            let edge = Vec2::new(-plume_axis.y, plume_axis.x) * (spec.nozzle_radius * 1.15);
            for (scale, color) in [(1.0, ORANGE), (0.62, LIGHT)] {
                layer.polygon(
                    &[
                        bell - edge * scale,
                        bell + edge * scale,
                        bell - plume_axis * (spec.exhaust_length * scale),
                    ],
                    color,
                );
            }
        }

        let at = |x: f32, y: f32| pad.booster + Vec2::new(x, y).rotate_radians(pad.booster_angle);
        layer.polygon(
            &[
                at(-spec.half.x, -spec.nozzle_radius * 1.1),
                at(-0.08, -spec.half.y * 0.65),
                at(-0.08, spec.half.y * 0.65),
                at(-spec.half.x, spec.nozzle_radius * 1.1),
            ],
            workshop::STEEL,
        );
        layer.polygon(
            &[
                at(-0.10, -spec.half.y),
                at(spec.half.x, -spec.half.y),
                at(spec.half.x, spec.half.y),
                at(-0.10, spec.half.y),
            ],
            RenderColor::rgb(0.24, 0.30, 0.37),
        );
        layer.polygon(
            &[
                at(-0.05, -spec.half.y + 0.04),
                at(spec.half.x - 0.03, -spec.half.y + 0.04),
                at(spec.half.x - 0.03, spec.half.y - 0.04),
                at(-0.05, spec.half.y - 0.04),
            ],
            RenderColor::rgb(0.84, 0.32, 0.11),
        );
        band(
            &mut layer,
            at(-spec.half.x + 0.02, -spec.nozzle_radius * 1.08),
            at(-spec.half.x + 0.02, spec.nozzle_radius * 1.08),
            0.045,
            if pad.burning {
                workshop::BRASS
            } else {
                workshop::EDGE
            },
        );
        band(
            &mut layer,
            at(spec.half.x - 0.02, -spec.half.y),
            at(spec.half.x - 0.02, spec.half.y),
            0.04,
            workshop::EDGE,
        );
    }

    // Heavy propellant tank + crew saddle + live cyan propellant sight glass
    // (hidden until smelted & cast in `spacewars-foundry`).
    if pad.tank_cast {
        let t_spec = TankSpec::HEAVY;
        let vessel = pad.tank;
        let up = Vec2::from_radians(vessel.angle);
        let side = Vec2::new(-up.y, up.x);
        let rect = |x0: f32, x1: f32, y: f32| {
            [
                vessel.position + up * x0 - side * y,
                vessel.position + up * x1 - side * y,
                vessel.position + up * x1 + side * y,
                vessel.position + up * x0 + side * y,
            ]
        };
        layer.polygon(
            &rect(-t_spec.half.x, t_spec.half.x, t_spec.half.y),
            RenderColor::rgb(0.28, 0.35, 0.42),
        );
        layer.polygon(
            &rect(
                -t_spec.half.x + 0.025,
                t_spec.half.x - 0.025,
                t_spec.half.y - 0.028,
            ),
            RenderColor::rgb(0.48, 0.56, 0.65),
        );
        let gx0 = -t_spec.half.x + 0.05;
        let gx1 = t_spec.half.x - 0.05;
        let gy = t_spec.half.y - 0.08;
        layer.polygon(&rect(gx0, gx1, gy), RenderColor::rgb(0.08, 0.12, 0.17));
        let frac = if vessel.capacity > 0. {
            (vessel.fuel / vessel.capacity).clamp(0., 1.)
        } else {
            0.
        };
        if frac > 0.005 {
            let fill = gx0 + (gx1 - gx0) * frac;
            layer.polygon(&rect(gx0, fill, gy - 0.015), CYAN);
        }
        // Crew saddle bulkhead rail along top of the heavy tank.
        band(
            &mut layer,
            vessel.position + up * (t_spec.half.x + 0.015) - side * (t_spec.half.y - 0.02),
            vessel.position + up * (t_spec.half.x + 0.015) + side * (t_spec.half.y - 0.02),
            0.04,
            if pad.harnessed || pad.core_mounted {
                CYAN
            } else {
                workshop::BRASS
            },
        );
    }

    // Forged 45 kg Starship Core capsule (folded seat-colored delta wing
    // fairings, beveled cockpit canopy, brass lower docking ring, and live
    // cyan avionics status strip when bolted atop the fueled heavy tank).
    if let Some((core_pos, raw_core_angle)) = pad.core_position {
        let c_half = super::foundry::STARSHIP_CORE_HALF;
        let core_angle = if pad.core_mounted {
            pad.booster_angle - core::f32::consts::FRAC_PI_2
        } else {
            raw_core_angle
        };
        let c_right = Vec2::from_radians(core_angle);
        let c_up = Vec2::new(-c_right.y, c_right.x);
        let cp = |x: f32, y: f32| core_pos + c_right * x + c_up * y;
        // Main alloy fuselage casing.
        layer.polygon(
            &[
                cp(-c_half.x, -c_half.y),
                cp(c_half.x, -c_half.y),
                cp(c_half.x * 0.86, c_half.y),
                cp(-c_half.x * 0.86, c_half.y),
            ],
            RenderColor::rgb(0.24, 0.30, 0.37),
        );
        // Folded seat-colored delta wing fairings flanking the core.
        for s in [-1.0_f32, 1.0] {
            layer.polygon(
                &[
                    cp(s * (c_half.x - 0.01), -c_half.y + 0.02),
                    cp(s * (c_half.x + 0.07), -c_half.y + 0.02),
                    cp(s * (c_half.x - 0.01), c_half.y - 0.03),
                ],
                seat_color,
            );
        }
        // Center cockpit canopy shell & dark viewport glass.
        layer.polygon(
            &[
                cp(-0.14, -0.05),
                cp(0.14, -0.05),
                cp(0.10, c_half.y - 0.03),
                cp(-0.10, c_half.y - 0.03),
            ],
            RenderColor::rgb(0.08, 0.14, 0.22),
        );
        layer.polygon(
            &[
                cp(-0.09, -0.01),
                cp(0.09, -0.01),
                cp(0.06, c_half.y - 0.06),
                cp(-0.06, c_half.y - 0.06),
            ],
            if pad.scratch_deploy_ready {
                RenderColor::rgb(0.35, 1.0, 0.55)
            } else if pad.core_mounted {
                CYAN
            } else {
                RenderColor::rgb(0.45, 0.72, 0.88)
            },
        );
        // Brass lower docking flange & top harness bulkhead rail.
        band(
            &mut layer,
            cp(-c_half.x, -c_half.y + 0.02),
            cp(c_half.x, -c_half.y + 0.02),
            0.04,
            workshop::BRASS,
        );
        band(
            &mut layer,
            cp(-c_half.x * 0.84, c_half.y + 0.01),
            cp(c_half.x * 0.84, c_half.y + 0.01),
            0.035,
            if pad.harnessed { CYAN } else { seat_color },
        );
    }

    // Armored FoundryCanopy overhead blast roof (2.20 m × 0.22 m solid steel
    // shield with sloped upper bevels, seat-colored trim, impact flash, and
    // armor health bar when damaged).
    if let Some(c) = pad.canopy {
        let c_half = super::heavy_launch::defense::CANOPY_HALF;
        let c_right = Vec2::from_radians(c.angle);
        let c_up = Vec2::new(-c_right.y, c_right.x);
        let cp = |x: f32, y: f32| c.position + c_right * x + c_up * y;
        let body_col = if c.hit_flash > 0.05 {
            RenderColor::rgb(0.95, 0.80, 0.55)
        } else {
            RenderColor::rgb(0.24, 0.30, 0.36)
        };
        // Sloped overhead blast shield polygon.
        layer.polygon(
            &[
                cp(-c_half.x, -c_half.y),
                cp(c_half.x, -c_half.y),
                cp(c_half.x * 0.90, c_half.y),
                cp(-c_half.x * 0.90, c_half.y),
            ],
            body_col,
        );
        // Reinforced upper blast plate & seat-accented trim strip.
        layer.polygon(
            &[
                cp(-c_half.x * 0.86, 0.0),
                cp(c_half.x * 0.86, 0.0),
                cp(c_half.x * 0.78, c_half.y + 0.04),
                cp(-c_half.x * 0.78, c_half.y + 0.04),
            ],
            RenderColor::rgb(0.36, 0.43, 0.50),
        );
        band(
            &mut layer,
            cp(-c_half.x + 0.04, -c_half.y + 0.03),
            cp(c_half.x - 0.04, -c_half.y + 0.03),
            0.045,
            seat_color,
        );
        for rx in [-0.72_f32, -0.24, 0.24, 0.72] {
            layer.disc(cp(rx, -0.02), 0.035, workshop::BRASS);
        }
        if c.health < c.max_health - 0.5 {
            let frac = (c.health / c.max_health.max(1.0)).clamp(0.0, 1.0);
            let bar_w = 1.40;
            let bar_y = c_half.y + 0.24;
            band(
                &mut layer,
                cp(-bar_w * 0.5, bar_y),
                cp(bar_w * 0.5, bar_y),
                0.08,
                RenderColor::rgb(0.09, 0.12, 0.16),
            );
            let bar_col = if frac > 0.55 {
                RenderColor::rgb(0.30, 0.90, 0.48)
            } else if frac > 0.25 {
                ORANGE
            } else {
                RenderColor::rgb(0.95, 0.25, 0.20)
            };
            band(
                &mut layer,
                cp(-bar_w * 0.5, bar_y),
                cp(-bar_w * 0.5 + bar_w * frac, bar_y),
                0.06,
                bar_col,
            );
        }
    }

    // Ground-anchored anti-air DefenseTurret (armored pedestal, dome housing,
    // rotating 0.90 m steel cannon barrel, live target-lock indicator, muzzle
    // flash cone, bedrock HULL anchor bolt, and armor bar when damaged).
    if let Some(t) = pad.turret {
        let t_half = super::heavy_launch::defense::TURRET_HALF;
        let t_right = Vec2::from_radians(t.angle);
        let t_up = Vec2::new(-t_right.y, t_right.x);
        let tp = |x: f32, y: f32| t.position + t_right * x + t_up * y;
        let aim_dir = Vec2::from_radians(t.aim_angle).normalized();
        let barrel_pivot = tp(0.0, 0.04);
        let barrel_tip =
            barrel_pivot + aim_dir * super::heavy_launch::defense::TURRET_BARREL_LENGTH;
        // Heavy steel cannon barrel & muzzle brake.
        band(
            &mut layer,
            barrel_pivot,
            barrel_tip,
            0.10,
            RenderColor::rgb(0.32, 0.38, 0.45),
        );
        band(
            &mut layer,
            barrel_pivot + aim_dir * 0.25,
            barrel_tip - aim_dir * 0.08,
            0.055,
            RenderColor::rgb(0.56, 0.64, 0.72),
        );
        band(
            &mut layer,
            barrel_tip - aim_dir * 0.10,
            barrel_tip + aim_dir * 0.04,
            0.14,
            RenderColor::rgb(0.45, 0.52, 0.58),
        );
        // Muzzle flash plume when firing a live ground cannon round.
        if t.muzzle_flash > 0.05 {
            let perp = Vec2::new(-aim_dir.y, aim_dir.x);
            let flash_len = 0.55 + 0.50 * t.muzzle_flash;
            let flash_w = 0.22 * t.muzzle_flash;
            layer.polygon(
                &[
                    barrel_tip - perp * flash_w,
                    barrel_tip + perp * flash_w,
                    barrel_tip + aim_dir * flash_len,
                ],
                ORANGE,
            );
            layer.disc(barrel_tip + aim_dir * 0.14, 0.14 * t.muzzle_flash, LIGHT);
        }
        // Armored pedestal base & beveled dome turret housing.
        let hull_col = if t.hit_flash > 0.05 {
            RenderColor::rgb(0.95, 0.80, 0.55)
        } else {
            RenderColor::rgb(0.22, 0.28, 0.34)
        };
        layer.polygon(
            &[
                tp(-t_half.x, -t_half.y),
                tp(t_half.x, -t_half.y),
                tp(t_half.x * 0.82, 0.0),
                tp(-t_half.x * 0.82, 0.0),
            ],
            hull_col,
        );
        layer.polygon(
            &[
                tp(-t_half.x * 0.78, -0.02),
                tp(t_half.x * 0.78, -0.02),
                tp(t_half.x * 0.52, t_half.y),
                tp(-t_half.x * 0.52, t_half.y),
            ],
            RenderColor::rgb(0.32, 0.39, 0.46),
        );
        band(
            &mut layer,
            tp(-t_half.x + 0.03, -t_half.y + 0.05),
            tp(t_half.x - 0.03, -t_half.y + 0.05),
            0.05,
            seat_color,
        );
        // Status & target-lock optic diode on dome center.
        let optic_col = if !t.anchored {
            RenderColor::rgb(0.42, 0.46, 0.52)
        } else if t.target_locked {
            RenderColor::rgb(1.0, 0.32, 0.18)
        } else {
            CYAN
        };
        layer.disc(barrel_pivot, 0.075, optic_col);
        if t.anchored && t.target_locked {
            // Crisp crimson targeting halo and segmented sight sweep along barrel
            // toward the locked hostile ship so both defender and raider read AA lock.
            layer.disc(barrel_pivot, 0.18, RenderColor::rgba(1.0, 0.28, 0.16, 0.34));
            let max_sweep = t
                .target_position
                .map_or(12.0, |pos| pos.distance_to(barrel_tip).clamp(2.0, 14.0));
            for seg in 0..3 {
                let d0 = 0.6 + seg as f32 * 4.2;
                let d1 = (d0 + 2.4).min(max_sweep);
                if d0 < max_sweep {
                    band(
                        &mut layer,
                        barrel_tip + aim_dir * d0,
                        barrel_tip + aim_dir * d1,
                        0.038,
                        RenderColor::rgba(1.0, 0.30, 0.18, 0.65),
                    );
                }
            }
        }
        if let Some(pin) = t.pin {
            layer.disc(pin, 0.07, LIGHT);
            layer.disc(pin, 0.05, ORANGE);
        } else if is_own_site {
            if t.bedrock_ready {
                let ready_col = RenderColor::rgb(0.35, 1.0, 0.55);
                layer.disc(
                    t.position - t_up * t_half.y,
                    0.16,
                    RenderColor::rgba(0.35, 1.0, 0.55, 0.36),
                );
                band(
                    &mut layer,
                    tp(-t_half.x * 1.25, -t_half.y - 0.04),
                    tp(t_half.x * 1.25, -t_half.y - 0.04),
                    0.055,
                    ready_col,
                );
            } else if let Some(target) = t.anchor_target {
                layer.disc(target, 0.12, RenderColor::rgba(1.0, 0.78, 0.20, 0.32));
                layer.disc(target, 0.05, ORANGE);
            }
        }
        if t.health < t.max_health - 0.5 {
            let frac = (t.health / t.max_health.max(1.0)).clamp(0.0, 1.0);
            let bar_w = 0.76;
            let bar_y = t_half.y + 0.28;
            band(
                &mut layer,
                tp(-bar_w * 0.5, bar_y),
                tp(bar_w * 0.5, bar_y),
                0.07,
                RenderColor::rgb(0.09, 0.12, 0.16),
            );
            let bar_col = if frac > 0.55 {
                RenderColor::rgb(0.30, 0.90, 0.48)
            } else if frac > 0.25 {
                ORANGE
            } else {
                RenderColor::rgb(0.95, 0.25, 0.20)
            };
            band(
                &mut layer,
                tp(-bar_w * 0.5, bar_y),
                tp(-bar_w * 0.5 + bar_w * frac, bar_y),
                0.05,
                bar_col,
            );
        }
    }

    if let Some((root, angle)) = pad.clamp {
        workshop::clamp(&mut layer, root, angle, pad.booster_angle, spec.half);
    }
    if let Some((root, angle)) = pad.core_clamp {
        workshop::clamp(
            &mut layer,
            root,
            angle,
            pad.tank.angle,
            TankSpec::HEAVY.half,
        );
    }
    // Structural crew harness straps flanking the seated pilot when latched.
    if let Some((root, angle)) = pad.harness_pin {
        let h_up = Vec2::from_radians(angle);
        let h_side = Vec2::new(-h_up.y, h_up.x);
        for s in [-1.0_f32, 1.0] {
            band(
                &mut layer,
                root + h_side * (s * 0.22),
                root + h_side * (s * 0.14) + h_up * 0.42,
                0.04,
                workshop::BRASS,
            );
        }
        layer.disc(root + h_up * 0.34, 0.06, CYAN);
    }
    if let Some(point) = pad.hand {
        layer.disc(point, 0.09, LIGHT);
        layer.disc(point, 0.09 * pad.progress, CYAN);
    }
    for pin in pad
        .sills
        .into_iter()
        .chain(pad.piers)
        .chain([pad.lock_pin])
        .flatten()
    {
        layer.disc(pin, 0.07, LIGHT);
        layer.disc(pin, 0.05, ORANGE);
    }
    if is_own_site && pad.field_prep && !pad.airborne {
        let ready_green = RenderColor::rgb(0.35, 1.0, 0.55);
        for target in pad.sill_targets.into_iter().flatten() {
            layer.disc(target, 0.11, RenderColor::rgba(1.0, 0.78, 0.20, 0.35));
            layer.disc(target, 0.05, ORANGE);
        }
        if let Some(ore) = pad.ore_target {
            layer.disc(ore, 0.22, RenderColor::rgba(0.95, 0.82, 0.24, 0.30));
            layer.disc(ore, 0.08, RenderColor::rgb(1.0, 0.88, 0.30));
        }
        let draw_ghost_box = |frame: &mut RenderFrame,
                              center: Vec2,
                              up: Vec2,
                              half: Vec2,
                              color: RenderColor,
                              width: f32| {
            let side = Vec2::new(up.y, -up.x);
            let corners = [
                center - side * half.x - up * half.y,
                center + side * half.x - up * half.y,
                center + side * half.x + up * half.y,
                center - side * half.x + up * half.y,
            ];
            for i in 0..4 {
                line(frame, 8, corners[i], corners[(i + 1) % 4], color, width);
            }
        };
        // Diegetic Field Foundry mold blueprint preview directly above the
        // anchored crucible hearth, color-coded by live ore & bed readiness.
        if let Some(f) = pad.foundry
            && f.anchored
            && let Some(recipe) = f.active_recipe
            && (!pad.launch_phase_complete()
                || recipe == super::foundry::FoundryRecipe::MineralIngot)
        {
            draw_foundry_mold_blueprint(frame, f, recipe, pad.feedstock_count > pad.ore_on_gantry);
        }
        if pad.scratch_pad {
            let up = pad
                .pad_up
                .unwrap_or_else(|| Vec2::Y.rotate_radians(pad.sled_angle));
            for (index, target) in pad.pier_targets.into_iter().enumerate() {
                if let Some(target) = target {
                    let aligned = pad.pier_aligned[index];
                    draw_ghost_box(
                        frame,
                        target,
                        up,
                        super::heavy_launch::SCRATCH_PIER_HALF,
                        if aligned {
                            ready_green
                        } else {
                            RenderColor::rgba(0.95, 0.78, 0.25, 0.50)
                        },
                        if aligned { 2.2 } else { 1.4 },
                    );
                }
            }
            if let Some(target) = pad.deck_target {
                draw_ghost_box(
                    frame,
                    target,
                    up,
                    Vec2::new(1.55, 0.089),
                    if pad.deck_aligned {
                        ready_green
                    } else {
                        RenderColor::rgba(0.35, 0.88, 0.92, 0.55)
                    },
                    if pad.deck_aligned { 2.2 } else { 1.4 },
                );
            }
        }
        // Diegetic 2.20 m exhaust blast-trench guide bracket inside the planet rock
        // once both sills and the gantry deck are bolted.
        if pad.sills[0].is_some()
            && pad.sills[1].is_some()
            && pad.deck_bolted
            && (!pad.trench_clear || pad.trench_depth < 2.15)
            && let (Some(origin), Some(up)) = (pad.pad_origin, pad.pad_up)
        {
            let side = Vec2::new(up.y, -up.x);
            let shaft_half = 0.21;
            let target_depth = 2.20;
            let rail_col = if pad.trench_clear && pad.trench_depth >= 2.15 {
                ready_green
            } else {
                RenderColor::rgba(1.0, 0.78, 0.25, 0.62)
            };
            for s in [-1.0_f32, 1.0] {
                line(
                    frame,
                    8,
                    origin + side * (s * shaft_half),
                    origin + side * (s * shaft_half) - up * target_depth,
                    rail_col,
                    1.4,
                );
            }
            // Target 2.20 m bottom floor bar.
            line(
                frame,
                8,
                origin - side * (shaft_half + 0.08) - up * target_depth,
                origin + side * (shaft_half + 0.08) - up * target_depth,
                rail_col,
                1.8,
            );
            // Live current depth progress tick inside the shaft.
            let cur = pad.trench_depth.clamp(0.0, target_depth);
            line(
                frame,
                8,
                origin - side * shaft_half - up * cur,
                origin + side * shaft_half - up * cur,
                CYAN,
                2.0,
            );
        }
        // Upright HeavyTank nose-seat blueprint atop the locked HeavyBooster.
        if pad.booster_present && pad.sled_locked && pad.tank_cast && !pad.mounted {
            let b_up = Vec2::from_radians(pad.booster_angle);
            let tank_center = pad.booster + b_up * (spec.half.x + TankSpec::HEAVY.half.x);
            draw_ghost_box(
                frame,
                tank_center,
                b_up,
                Vec2::new(TankSpec::HEAVY.half.y, TankSpec::HEAVY.half.x),
                if pad.tank_aligned {
                    ready_green
                } else {
                    RenderColor::rgba(0.35, 0.88, 0.92, 0.55)
                },
                if pad.tank_aligned { 2.2 } else { 1.4 },
            );
        }
        // StarshipCore stage-clamp blueprint atop the fueled HeavyTank.
        if pad.scratch_ship && pad.mounted && pad.core_cast && !pad.core_mounted {
            let t_up = Vec2::from_radians(pad.tank.angle);
            let core_center = pad.tank.position
                + t_up * (TankSpec::HEAVY.half.x + super::foundry::STARSHIP_CORE_HALF.y);
            draw_ghost_box(
                frame,
                core_center,
                t_up,
                super::foundry::STARSHIP_CORE_HALF,
                if pad.core_aligned {
                    ready_green
                } else {
                    RenderColor::rgba(0.35, 0.88, 0.92, 0.55)
                },
                if pad.core_aligned { 2.2 } else { 1.4 },
            );
        }
    }
}

/// Draw live plasma cutting-torch beam + molten sparks during battlefield
/// salvage cutting, or a subtle amber cut-seam marker when standing ready
/// beside a salvageable wreck / spent booster.
fn draw_salvage_torch(
    frame: &mut RenderFrame,
    salvage: super::salvage::SalvageObservation,
    tick: u64,
) {
    if salvage.cutting
        && let (Some(hand), Some(seam)) = (salvage.hand, salvage.seam)
    {
        let molten_outer = RenderColor::rgba(1.0, 0.56, 0.14, 0.88);
        let molten_core = RenderColor::rgba(1.0, 0.96, 0.80, 0.96);
        line(frame, 8, hand, seam, molten_outer, 3.2);
        line(frame, 8, hand, seam, molten_core, 1.4);
        {
            let mut layer = engine_core::canvas::Layer(frame, 8);
            use engine_core::canvas::Canvas;
            layer.disc(seam, 0.14 + 0.06 * salvage.progress, molten_outer);
            layer.disc(seam, 0.07, molten_core);
        }
        let phase = (tick as f32) * 0.55;
        for i in 0..4 {
            let theta = phase + (i as f32) * 1.57;
            let dir = Vec2::from_radians(theta);
            let len = 0.22 + 0.12 * libm::sinf(phase * 1.3 + i as f32).abs();
            line(frame, 8, seam, seam + dir * len, molten_outer, 1.4);
        }
        return;
    }
    if salvage.ready_to_cut {
        let p = salvage.target_position;
        let pulse = 0.55 + 0.30 * libm::sinf((tick as f32) * 0.12).abs();
        let col = RenderColor::rgba(1.0, 0.72, 0.24, pulse);
        let r = 0.42;
        line(
            frame,
            8,
            p + Vec2::new(-r, -r),
            p + Vec2::new(-r * 0.45, -r),
            col,
            1.5,
        );
        line(
            frame,
            8,
            p + Vec2::new(-r, -r),
            p + Vec2::new(-r, -r * 0.45),
            col,
            1.5,
        );
        line(
            frame,
            8,
            p + Vec2::new(r, r),
            p + Vec2::new(r * 0.45, r),
            col,
            1.5,
        );
        line(
            frame,
            8,
            p + Vec2::new(r, r),
            p + Vec2::new(r, r * 0.45),
            col,
            1.5,
        );
    }
}

/// Draw all living and felled planetary Evergreen trees (soil collar, hinged
/// bark trunks/boughs, layered pine needle sprays, and amber cones).
fn draw_evergreens(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    view: Option<engine_common::RenderRect>,
) {
    if state.world.terrain.evergreens.is_empty() {
        return;
    }
    let world = &state.world.physics.world;
    let push_poly = |frame: &mut RenderFrame, layer: i32, pts: &[Vec2], color: RenderColor| {
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                pts.iter().copied().map(render_point).collect(),
                color,
            )),
        );
    };
    let in_view = |p: Vec2, pad: f32| {
        view.is_none_or(|r| {
            p.x + pad >= r.min.x
                && p.x - pad <= r.max.x
                && p.y + pad >= r.min.y
                && p.y - pad <= r.max.y
        })
    };

    for tree in &state.world.terrain.evergreens.trees {
        let Some(plate) = world.motion(tree.plate()) else {
            continue;
        };
        if !in_view(plate.position, 24.0) {
            continue;
        }
        // Low soil root mound anchored to the root plate so it travels and tips
        // honestly with the tree if cratering uproots the root ball.
        let mound = [
            Vec2::new(-1.35, -0.35),
            Vec2::new(1.35, -0.35),
            Vec2::new(0.88, 0.22),
            Vec2::new(0.32, 0.36),
            Vec2::new(-0.52, 0.36),
            Vec2::new(-1.02, 0.0),
        ]
        .map(|p| plate.position + p.rotate_radians(plate.angle));
        push_poly(
            frame,
            PLANET_LAYER + 1,
            &mound,
            RenderColor::rgb(0.38, 0.24, 0.14),
        );

        // Hinged bark trunk and branch segments.
        for b in tree.wood.values() {
            let Some(pose) = world.motion(b.body) else {
                continue;
            };
            let hx = b.shape.width * 0.5;
            let hy = b.shape.length * 0.5;
            let pts = [
                Vec2::new(-hx, -hy),
                Vec2::new(hx, -hy),
                Vec2::new(hx, hy),
                Vec2::new(-hx, hy),
            ]
            .map(|p| pose.position + p.rotate_radians(pose.angle));
            let color = if b.alive {
                if b.char_damage > 1.0 {
                    RenderColor::rgb(0.34, 0.22, 0.14)
                } else {
                    RenderColor::rgb(0.56, 0.34, 0.17)
                }
            } else {
                RenderColor::rgb(0.41, 0.39, 0.35)
            };
            push_poly(frame, PLANET_LAYER + 1, &pts, color);
        }

        // Pine needle sprays and hanging amber cones following each live bough.
        for b in tree.wood.values() {
            for t in &b.foliage {
                let Some(poly) = super::evergreen::spray_polygon(b, world, t) else {
                    continue;
                };
                let color = if !b.alive || t.health == 0 {
                    RenderColor::rgb(0.44, 0.38, 0.28)
                } else if t.role == engine_core::plants::Role::Cone {
                    RenderColor::rgb(0.84, 0.48, 0.18)
                } else {
                    RenderColor::rgb(0.09, 0.43 + 0.09 * f32::from(t.size), 0.33)
                };
                push_poly(frame, PLANET_LAYER + 2, &poly, color);
            }
        }
    }
}

/// Draw the live reciprocating steel handsaw blade + exposed wood kerf while
/// pruning a live bough or crosscutting a fallen log, or a warm timber cue
/// bracket when standing ready beside a cuttable branch/log.
fn draw_evergreen_saw(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    cut: super::evergreen::EvergreenCutObservation,
    tick: u64,
) {
    const CUT_FACE: RenderColor = RenderColor::rgb(0.97, 0.75, 0.40);
    if cut.cutting
        && let (Some(hand), Some(seam)) = (cut.hand, cut.seam)
    {
        let width = cut
            .target_entity
            .and_then(|id| {
                let entity = PhysicsId::new(id);
                state.world.terrain.evergreens.trees.iter().find_map(|t| {
                    t.wood
                        .values()
                        .find(|b| b.body.entity == entity)
                        .map(|b| (b.shape.width, state.world.physics.world.motion(b.body)))
                })
            })
            .unwrap_or((0.50, None));
        let (kerf_w, log_angle) = (width.0, width.1.map_or(0.0, |m| m.angle));
        let across = Vec2::X.rotate_radians(log_angle);
        let edge = seam + across * (kerf_w * 0.5);
        let tip = edge - across * (kerf_w * cut.progress);
        line(frame, 8, edge, tip, CUT_FACE, 3.0);

        let reach = tip - hand;
        let dir = reach.normalized();
        let stroke = 0.08 + 0.06 * libm::sinf(cut.progress * 5.0 * core::f32::consts::TAU);
        let blade_end = tip + dir * stroke;
        line(
            frame,
            8,
            hand,
            blade_end,
            RenderColor::rgb(0.82, 0.89, 0.94),
            2.4,
        );
        {
            let mut layer = engine_core::canvas::Layer(frame, 8);
            use engine_core::canvas::Canvas;
            layer.disc(tip, 0.055, CUT_FACE);
        }
        return;
    }
    if cut.ready_to_cut {
        let p = cut.seam.unwrap_or(cut.target_position);
        let pulse = 0.55 + 0.30 * libm::sinf((tick as f32) * 0.12).abs();
        let col = RenderColor::rgba(0.97, 0.75, 0.40, pulse);
        let r = 0.34;
        line(
            frame,
            8,
            p + Vec2::new(-r, 0.0),
            p + Vec2::new(r, 0.0),
            col,
            1.8,
        );
        line(
            frame,
            8,
            p + Vec2::new(0.0, -r * 0.55),
            p + Vec2::new(0.0, r * 0.55),
            col,
            1.4,
        );
    }
}

/// Draw a live plasma weld-arc beam and sparks between a friendly anchored
/// `FieldFoundry` hearth and a landed starship undergoing field hull repair.
fn draw_field_repair_arc(
    frame: &mut RenderFrame,
    repair: super::heavy_launch::FieldRepairObservation,
    tick: u64,
) {
    let start = repair.foundry_position;
    let end = repair.ship_position;
    let delta = end - start;
    let len = delta.length();
    if len < 0.2 {
        return;
    }
    let dir = delta / len;
    let perp = Vec2::new(-dir.y, dir.x);
    let arc_col = if repair.base_boosted {
        RenderColor::rgba(0.35, 0.96, 1.0, 0.82)
    } else {
        RenderColor::rgba(1.0, 0.78, 0.32, 0.78)
    };
    let core_col = RenderColor::rgba(0.96, 0.98, 1.0, 0.90);
    let phase = (tick as f32) * 0.42;
    let segments = 5usize;
    let mut prev = start;
    for i in 1..=segments {
        let t = (i as f32) / (segments as f32);
        let bow =
            libm::sinf(t * core::f32::consts::PI) * (0.45 + 0.18 * libm::sinf(phase + t * 5.0));
        let jitter = if i < segments {
            libm::sinf(phase * 1.7 + (i as f32) * 2.3) * 0.16
        } else {
            0.0
        };
        let next = start + delta * t + perp * (bow + jitter);
        line(frame, 8, prev, next, arc_col, 2.2);
        line(frame, 8, prev, next, core_col, 0.9);
        prev = next;
    }
    circle(frame, 8, end, 0.24, arc_col);
    circle(frame, 8, end, 0.11, core_col);
    circle(frame, 8, start, 0.18, arc_col);
}

/// Draw a diegetic Forward Field Foundry placement blueprint ghost beside the
/// pilot when standing on a claimed foundry-less planet with a loaded kit.
fn draw_forward_outpost_deploy_ghost(
    frame: &mut RenderFrame,
    deploy: super::heavy_launch::ForwardOutpostDeployObservation,
) {
    let (Some(origin), Some(up)) = (deploy.preview_origin, deploy.preview_up) else {
        return;
    };
    let up = up.normalized();
    let right = Vec2::new(up.y, -up.x);
    let half = super::foundry::FOUNDRY_HALF;
    let center = origin + up * (half.y + 0.02);
    let col = if deploy.can_deploy {
        RenderColor::rgba(0.35, 1.0, 0.55, 0.85)
    } else {
        RenderColor::rgba(1.0, 0.48, 0.25, 0.65)
    };
    let fill = if deploy.can_deploy {
        RenderColor::rgba(0.35, 1.0, 0.55, 0.18)
    } else {
        RenderColor::rgba(1.0, 0.48, 0.25, 0.12)
    };
    let corners = [
        center - right * half.x - up * half.y,
        center + right * half.x - up * half.y,
        center + right * half.x + up * half.y,
        center - right * half.x + up * half.y,
    ];
    frame.push_primitive(
        7,
        RenderPrimitive::Polygon(RenderPolygon {
            points: corners.into_iter().map(render_point).collect(),
            fill: Some(Fill::new(fill)),
            stroke: Some(Stroke::new(col, 1.8)),
        }),
    );
    if deploy.deploying && deploy.progress > 0.0 {
        let w = half.x * 1.8;
        let bar_c = center + up * (half.y + 0.32);
        line(
            frame,
            8,
            bar_c - right * (w * 0.5),
            bar_c + right * (w * 0.5),
            RenderColor::rgb(0.10, 0.14, 0.18),
            4.5,
        );
        line(
            frame,
            8,
            bar_c - right * (w * 0.5),
            bar_c - right * (w * 0.5) + right * (w * deploy.progress.clamp(0.0, 1.0)),
            CYAN,
            3.0,
        );
    }
}

/// Draw one deployed multi-planet [`ForwardOutpost`] complex: hearth
/// stanchions/canopy, anti-air `DefenseTurret` (with live crimson target-lock
/// sweep), and private diegetic foundry mold blueprint / bedrock snap guide.
fn draw_forward_outpost(
    frame: &mut RenderFrame,
    outpost: super::heavy_launch::ForwardOutpostObservation,
    seat_color: RenderColor,
    is_friendly: bool,
) {
    let f = outpost.foundry;
    let right = Vec2::from_radians(f.angle);
    let up = Vec2::new(-right.y, right.x);
    let fp = |x: f32, y: f32| f.position + right * x + up * y;
    let half = super::foundry::FOUNDRY_HALF;

    if is_friendly
        && f.anchored
        && !f.smelting
        && let Some(recipe) = f.active_recipe
    {
        draw_foundry_mold_blueprint(frame, f, recipe, outpost.ore_boulders_live > 0);
    }

    let mut layer = engine_core::canvas::Layer(frame, 6);
    use engine_core::canvas::Canvas;
    let band = |layer: &mut engine_core::canvas::Layer<'_>,
                a: Vec2,
                b: Vec2,
                thickness: f32,
                color: RenderColor| {
        let dir = b - a;
        let len = dir.length();
        if len <= 1e-5 {
            return;
        }
        let perp = Vec2::new(-dir.y, dir.x) * (thickness * 0.5 / len);
        layer.polygon(&[a - perp, b - perp, b + perp, a + perp], color);
    };
    if f.smelting || f.cast_flash > 0.05 {
        let glow = if f.cast_flash > 0.05 {
            RenderColor::rgba(1.0, 0.85, 0.35, 0.55 * f.cast_flash)
        } else {
            RenderColor::rgba(1.0, 0.62, 0.18, 0.45)
        };
        band(
            &mut layer,
            fp(-half.x * 0.72, half.y + 0.04),
            fp(half.x * 0.72, half.y + 0.04),
            0.09,
            glow,
        );
    }
    if let Some(hand) = f.hand {
        layer.disc(hand, 0.08 * f.progress.max(0.25), CYAN);
    }

    if let Some(c) = outpost.canopy {
        let c_half = super::heavy_launch::defense::CANOPY_HALF;
        let c_right = Vec2::from_radians(c.angle);
        let c_up = Vec2::new(-c_right.y, c_right.x);
        let cp = |x: f32, y: f32| c.position + c_right * x + c_up * y;
        if c.anchored {
            for sx in [-0.76_f32, 0.76] {
                let top = cp(sx * 1.18, -c_half.y + 0.02);
                band(
                    &mut layer,
                    fp(sx, half.y),
                    top,
                    0.075,
                    RenderColor::rgb(0.32, 0.38, 0.44),
                );
            }
        }
        let body_col = if c.hit_flash > 0.05 {
            RenderColor::rgb(0.95, 0.80, 0.55)
        } else {
            RenderColor::rgb(0.24, 0.30, 0.36)
        };
        layer.polygon(
            &[
                cp(-c_half.x, -c_half.y),
                cp(c_half.x, -c_half.y),
                cp(c_half.x * 0.90, c_half.y),
                cp(-c_half.x * 0.90, c_half.y),
            ],
            body_col,
        );
        band(
            &mut layer,
            cp(-c_half.x + 0.04, -c_half.y + 0.03),
            cp(c_half.x - 0.04, -c_half.y + 0.03),
            0.045,
            seat_color,
        );
        if c.health < c.max_health - 0.5 {
            let frac = (c.health / c.max_health.max(1.0)).clamp(0.0, 1.0);
            let bar_w = 1.40;
            let bar_y = c_half.y + 0.24;
            band(
                &mut layer,
                cp(-bar_w * 0.5, bar_y),
                cp(bar_w * 0.5, bar_y),
                0.08,
                RenderColor::rgb(0.09, 0.12, 0.16),
            );
            let bar_col = if frac > 0.55 {
                RenderColor::rgb(0.30, 0.90, 0.48)
            } else if frac > 0.25 {
                ORANGE
            } else {
                RenderColor::rgb(0.95, 0.25, 0.20)
            };
            band(
                &mut layer,
                cp(-bar_w * 0.5, bar_y),
                cp(-bar_w * 0.5 + bar_w * frac, bar_y),
                0.06,
                bar_col,
            );
        }
    }

    if let Some(t) = outpost.turret {
        let t_half = super::heavy_launch::defense::TURRET_HALF;
        let t_right = Vec2::from_radians(t.angle);
        let t_up = Vec2::new(-t_right.y, t_right.x);
        let tp = |x: f32, y: f32| t.position + t_right * x + t_up * y;
        let aim_dir = Vec2::from_radians(t.aim_angle).normalized();
        let barrel_pivot = tp(0.0, 0.04);
        let barrel_tip =
            barrel_pivot + aim_dir * super::heavy_launch::defense::TURRET_BARREL_LENGTH;
        band(
            &mut layer,
            barrel_pivot,
            barrel_tip,
            0.10,
            RenderColor::rgb(0.32, 0.38, 0.45),
        );
        band(
            &mut layer,
            barrel_tip - aim_dir * 0.10,
            barrel_tip + aim_dir * 0.04,
            0.14,
            RenderColor::rgb(0.45, 0.52, 0.58),
        );
        if t.muzzle_flash > 0.05 {
            let perp = Vec2::new(-aim_dir.y, aim_dir.x);
            let flash_len = 0.55 + 0.50 * t.muzzle_flash;
            let flash_w = 0.22 * t.muzzle_flash;
            layer.polygon(
                &[
                    barrel_tip - perp * flash_w,
                    barrel_tip + perp * flash_w,
                    barrel_tip + aim_dir * flash_len,
                ],
                ORANGE,
            );
        }
        let hull_col = if t.hit_flash > 0.05 {
            RenderColor::rgb(0.95, 0.80, 0.55)
        } else {
            RenderColor::rgb(0.22, 0.28, 0.34)
        };
        layer.polygon(
            &[
                tp(-t_half.x, -t_half.y),
                tp(t_half.x, -t_half.y),
                tp(t_half.x * 0.82, 0.0),
                tp(-t_half.x * 0.82, 0.0),
            ],
            hull_col,
        );
        layer.polygon(
            &[
                tp(-t_half.x * 0.78, -0.02),
                tp(t_half.x * 0.78, -0.02),
                tp(t_half.x * 0.52, t_half.y),
                tp(-t_half.x * 0.52, t_half.y),
            ],
            RenderColor::rgb(0.32, 0.39, 0.46),
        );
        band(
            &mut layer,
            tp(-t_half.x + 0.03, -t_half.y + 0.05),
            tp(t_half.x - 0.03, -t_half.y + 0.05),
            0.05,
            seat_color,
        );
        let optic_col = if !t.anchored {
            RenderColor::rgb(0.42, 0.46, 0.52)
        } else if t.target_locked {
            RenderColor::rgb(1.0, 0.32, 0.18)
        } else {
            CYAN
        };
        layer.disc(barrel_pivot, 0.075, optic_col);
        if t.anchored && t.target_locked {
            layer.disc(barrel_pivot, 0.18, RenderColor::rgba(1.0, 0.28, 0.16, 0.34));
            let max_sweep = t
                .target_position
                .map_or(12.0, |pos| pos.distance_to(barrel_tip).clamp(2.0, 14.0));
            for seg in 0..3 {
                let d0 = 0.6 + (seg as f32) * 4.2;
                let d1 = (d0 + 2.4).min(max_sweep);
                if d0 < max_sweep {
                    band(
                        &mut layer,
                        barrel_tip + aim_dir * d0,
                        barrel_tip + aim_dir * d1,
                        0.038,
                        RenderColor::rgba(1.0, 0.30, 0.18, 0.65),
                    );
                }
            }
        }
        if let Some(pin) = t.pin {
            layer.disc(pin, 0.07, LIGHT);
            layer.disc(pin, 0.05, ORANGE);
        } else if is_friendly {
            if t.bedrock_ready {
                let ready_col = RenderColor::rgb(0.35, 1.0, 0.55);
                layer.disc(
                    t.position - t_up * t_half.y,
                    0.16,
                    RenderColor::rgba(0.35, 1.0, 0.55, 0.36),
                );
                band(
                    &mut layer,
                    tp(-t_half.x * 1.25, -t_half.y - 0.04),
                    tp(t_half.x * 1.25, -t_half.y - 0.04),
                    0.055,
                    ready_col,
                );
            } else if let Some(target) = t.anchor_target {
                layer.disc(target, 0.12, RenderColor::rgba(1.0, 0.78, 0.20, 0.32));
                layer.disc(target, 0.05, ORANGE);
            }
        }
        if t.health < t.max_health - 0.5 {
            let frac = (t.health / t.max_health.max(1.0)).clamp(0.0, 1.0);
            let bar_w = 0.76;
            let bar_y = t_half.y + 0.28;
            band(
                &mut layer,
                tp(-bar_w * 0.5, bar_y),
                tp(bar_w * 0.5, bar_y),
                0.07,
                RenderColor::rgb(0.09, 0.12, 0.16),
            );
            let bar_col = if frac > 0.55 {
                RenderColor::rgb(0.30, 0.90, 0.48)
            } else if frac > 0.25 {
                ORANGE
            } else {
                RenderColor::rgb(0.95, 0.25, 0.20)
            };
            band(
                &mut layer,
                tp(-bar_w * 0.5, bar_y),
                tp(-bar_w * 0.5 + bar_w * frac, bar_y),
                0.05,
                bar_col,
            );
        }
    }
}

fn draw_foundry_mold_blueprint(
    frame: &mut RenderFrame,
    f: super::foundry::FoundryObservation,
    recipe: super::foundry::FoundryRecipe,
    loose_ore_available: bool,
) {
    use super::foundry::{FOUNDRY_HALF, FoundryRecipe, STARSHIP_CORE_HALF};
    use super::heavy_launch::{
        SCRATCH_PIER_HALF,
        defense::{CANOPY_ELEVATION, CANOPY_HALF, TURRET_HALF},
    };
    use engine_rapier::thruster::TankSpec;

    let f_right = Vec2::from_radians(f.angle);
    let f_up = Vec2::new(-f_right.y, f_right.x);
    let f_pt = |x: f32, y: f32| f.position + f_right * x + f_up * y;
    let hearth_top = FOUNDRY_HALF.y;
    let (color, width) = if f.ore_ready && f.bed_clear {
        (RenderColor::rgb(0.35, 1.0, 0.55), 1.8)
    } else if f.ore_ready && !f.bed_clear {
        (RenderColor::rgb(1.0, 0.36, 0.20), 1.8)
    } else {
        (RenderColor::rgba(0.98, 0.82, 0.30, 0.62), 1.3)
    };
    let draw_rect = |frame: &mut RenderFrame, cx: f32, cy: f32, hx: f32, hy: f32, w: f32| {
        let c = [
            f_pt(cx - hx, cy - hy),
            f_pt(cx + hx, cy - hy),
            f_pt(cx + hx, cy + hy),
            f_pt(cx - hx, cy + hy),
        ];
        for i in 0..4 {
            line(frame, 8, c[i], c[(i + 1) % 4], color, w);
        }
    };
    match recipe {
        FoundryRecipe::FrontPier | FoundryRecipe::RearPier => {
            let cy = hearth_top + SCRATCH_PIER_HALF.y + 0.02;
            draw_rect(
                frame,
                0.0,
                cy,
                SCRATCH_PIER_HALF.x,
                SCRATCH_PIER_HALF.y,
                width,
            );
            line(
                frame,
                8,
                f_pt(-SCRATCH_PIER_HALF.x, cy - SCRATCH_PIER_HALF.y),
                f_pt(SCRATCH_PIER_HALF.x, cy + SCRATCH_PIER_HALF.y),
                color,
                width * 0.8,
            );
            line(
                frame,
                8,
                f_pt(-SCRATCH_PIER_HALF.x, cy + SCRATCH_PIER_HALF.y),
                f_pt(SCRATCH_PIER_HALF.x, cy - SCRATCH_PIER_HALF.y),
                color,
                width * 0.8,
            );
        }
        FoundryRecipe::TrussDeck => {
            let cy = hearth_top + 0.12;
            draw_rect(frame, 0.0, cy, 1.55, 0.089, width);
            for i in -3..=3 {
                let x = i as f32 * 0.42;
                line(
                    frame,
                    8,
                    f_pt(x - 0.18, cy - 0.089),
                    f_pt(x + 0.18, cy + 0.089),
                    color,
                    width * 0.75,
                );
            }
        }
        FoundryRecipe::HeavyTank => {
            let cy = hearth_top + TankSpec::HEAVY.half.x + 0.02;
            draw_rect(
                frame,
                0.0,
                cy,
                TankSpec::HEAVY.half.y,
                TankSpec::HEAVY.half.x,
                width,
            );
            line(
                frame,
                8,
                f_pt(0.0, cy - TankSpec::HEAVY.half.x * 0.65),
                f_pt(0.0, cy + TankSpec::HEAVY.half.x * 0.65),
                CYAN,
                width,
            );
        }
        FoundryRecipe::StarshipCore => {
            let cy = hearth_top + STARSHIP_CORE_HALF.y + 0.02;
            draw_rect(
                frame,
                0.0,
                cy,
                STARSHIP_CORE_HALF.x,
                STARSHIP_CORE_HALF.y,
                width,
            );
            // Delta-nose chevron inside the starship core blueprint.
            line(
                frame,
                8,
                f_pt(-STARSHIP_CORE_HALF.x * 0.7, cy - STARSHIP_CORE_HALF.y * 0.4),
                f_pt(0.0, cy + STARSHIP_CORE_HALF.y * 0.85),
                color,
                width,
            );
            line(
                frame,
                8,
                f_pt(STARSHIP_CORE_HALF.x * 0.7, cy - STARSHIP_CORE_HALF.y * 0.4),
                f_pt(0.0, cy + STARSHIP_CORE_HALF.y * 0.85),
                color,
                width,
            );
        }
        FoundryRecipe::FoundryCanopy => {
            // Overhead blast canopy roof & twin stanchion blueprint 3.90 m above hearth.
            let roof_cy = hearth_top + CANOPY_ELEVATION;
            draw_rect(frame, 0.0, roof_cy, CANOPY_HALF.x, CANOPY_HALF.y, width);
            for s in [-1.0_f32, 1.0] {
                line(
                    frame,
                    8,
                    f_pt(s * 0.76, hearth_top),
                    f_pt(s * 0.84, roof_cy - CANOPY_HALF.y),
                    color,
                    width * 0.75,
                );
            }
        }
        FoundryRecipe::DefenseTurret => {
            let cy = hearth_top + TURRET_HALF.y + 0.02;
            draw_rect(frame, 0.0, cy, TURRET_HALF.x, TURRET_HALF.y, width);
            line(
                frame,
                8,
                f_pt(0.0, cy + TURRET_HALF.y * 0.2),
                f_pt(0.28, cy + TURRET_HALF.y + 0.55),
                color,
                width * 1.1,
            );
        }
        FoundryRecipe::MineralIngot => {
            let cy = hearth_top + 0.16;
            let pts = [
                f_pt(-0.30, cy - 0.10),
                f_pt(0.30, cy - 0.10),
                f_pt(0.20, cy + 0.10),
                f_pt(-0.20, cy + 0.10),
            ];
            for i in 0..4 {
                line(frame, 8, pts[i], pts[(i + 1) % 4], color, width);
            }
        }
    }
    // Downward crucible hopper chevron guiding where to drop a loose 75 kg ore boulder.
    if !f.ore_ready && loose_ore_available {
        let tip = f_pt(0.0, hearth_top + 0.14);
        line(frame, 8, f_pt(-0.20, hearth_top + 0.36), tip, AMBER, 1.6);
        line(frame, 8, f_pt(0.20, hearth_top + 0.36), tip, AMBER, 1.6);
    }
}

fn draw_orbital_rendezvous_guides(
    frame: &mut RenderFrame,
    pad: HeavyLaunchObservation,
    hatches: Option<[Vec2; 2]>,
    pilot_pos: Vec2,
) {
    let ring =
        |frame: &mut RenderFrame, center: Vec2, radius: f32, color: RenderColor, width: f32| {
            const SEGMENTS: usize = 20;
            for i in 0..SEGMENTS {
                let a0 = core::f32::consts::TAU * (i as f32) / (SEGMENTS as f32);
                let a1 = core::f32::consts::TAU * ((i + 1) as f32) / (SEGMENTS as f32);
                line(
                    frame,
                    8,
                    center + Vec2::from_radians(a0) * radius,
                    center + Vec2::from_radians(a1) * radius,
                    color,
                    width,
                );
            }
        };
    if let Some(hatches) = hatches {
        let nearest = pad.target_hatch;
        for hatch in hatches {
            let is_nearest = nearest.is_some_and(|h| h.distance_to(hatch) < 0.5);
            let color = if pad.orbital_ready && is_nearest {
                RenderColor::rgb(0.35, 1.0, 0.55)
            } else if is_nearest {
                CYAN
            } else {
                RenderColor::rgba(0.25, 0.93, 0.8, 0.45)
            };
            ring(frame, hatch, 1.5, color, if is_nearest { 2.0 } else { 1.2 });
            if pad.airborne && !pad.harnessed && is_nearest {
                // Show the physical 5.0 m EVA boarding envelope around the active airlock.
                ring(
                    frame,
                    hatch,
                    ORBITAL_BOARDING_RANGE,
                    RenderColor::rgba(0.25, 0.93, 0.8, 0.35),
                    1.0,
                );
            }
        }
    }
    // Subtle bearing chevron near the pilot pointing toward the orbiting starship
    // while waiting for the launch window or climbing toward rendezvous.
    if (pad.ready || pad.airborne)
        && let Some(target) = pad.target_hatch.or(pad.target_ship)
    {
        let to_target = target - pilot_pos;
        let dist = to_target.length();
        if dist > 8.0 {
            let dir = to_target / dist;
            let perp = Vec2::new(-dir.y, dir.x);
            let offset = if pad.airborne { 3.2 } else { 1.9 };
            let tip = pilot_pos + dir * (offset + 0.85);
            let base = pilot_pos + dir * offset;
            let wing = perp * 0.45;
            let color = if pad.orbital_ready {
                RenderColor::rgb(0.35, 1.0, 0.55)
            } else {
                CYAN
            };
            line(frame, 9, base - wing, tip, color, 2.0);
            line(frame, 9, base + wing, tip, color, 2.0);
        }
    }
}

fn draw_scratch_deploy_ring(frame: &mut RenderFrame, center: Vec2) {
    const SEGMENTS: usize = 24;
    let color = RenderColor::rgb(0.35, 1.0, 0.55);
    for (radius, width) in [(1.4, 2.2), (2.4, 1.2)] {
        for i in 0..SEGMENTS {
            let a0 = core::f32::consts::TAU * (i as f32) / (SEGMENTS as f32);
            let a1 = core::f32::consts::TAU * ((i + 1) as f32) / (SEGMENTS as f32);
            line(
                frame,
                8,
                center + Vec2::from_radians(a0) * radius,
                center + Vec2::from_radians(a1) * radius,
                color,
                width,
            );
        }
    }
}
