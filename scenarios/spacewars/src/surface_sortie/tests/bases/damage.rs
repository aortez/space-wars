use super::*;
use crate::{bases::DamageSource, integrity::HealthMap, weapons};

fn dig(s: &mut SurfaceSortieState, depth: i32) {
    for i in 0..depth {
        cut(s, 58.0 - i as f32, -2., 18.);
    }
}

pub(super) fn shot(s: &mut SurfaceSortieState, speed: f32, blast: bool) {
    let m = s.base(0).unwrap().motion;
    let up = Vec2::Y.rotate_radians(m.angle);
    let mut shell = DebrisState::new_shell(
        0,
        s.world.tick,
        m.position + up * 8.0,
        m.linear_velocity - up * speed,
        0.0,
    );
    shell.inertial_mass = Some(weapons::ROUND_MASS);
    if blast {
        shell.blast = Some(crate::shots::TEST_BLAST);
    }
    s.world.debris.push(shell);
}

fn shine(s: &mut SurfaceSortieState) {
    let action = combat::SurfaceWeaponAction {
        laser: true,
        cannon: false,
    }
    .encode(PlayerId::PLAYER_1);
    SurfaceSortieScenario::step(s, &[action], Duration::from_nanos(16_666_667));
}

fn aim(s: &mut SurfaceSortieState) {
    let m = s.base(0).unwrap().motion;
    let shooter = &mut s.world.ships[0];
    shooter.position = m.position + Vec2::Y * 40. - SHIP_PIVOT;
    shooter.velocity = m.linear_velocity;
    shooter.rotation_radians = rotation_for_direction(-Vec2::Y);
    shooter.direction = -Vec2::Y;
    shooter.omega = 0.;
}
pub(super) fn falling_piece(s: &mut SurfaceSortieState, mass: f32, speed: f32) {
    let m = s.base(0).unwrap().motion;
    let up = Vec2::Y.rotate_radians(m.angle);
    let mut piece = DebrisState::new_fragment(
        m.position + up * 1.5,
        [
            Vec2::new(-0.3, -0.2),
            Vec2::new(0.3, -0.2),
            Vec2::new(0., 0.4),
        ],
        m.linear_velocity - up * speed,
        m.angular_velocity,
        Color::WHITE,
    );
    piece.inertial_mass = Some(mass);
    piece.rotation_radians = m.angle;
    s.world.debris.push(piece);
}

fn next_damage(s: &mut SurfaceSortieState) {
    for _ in 0..150 {
        idle(s, 1);
        if !s.base_damage().is_empty() {
            return;
        }
    }
    panic!("no charge {:?}", s.base(0));
}

#[test]
fn both_pads_share_a_region_and_one_drop_budget() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    let map = HealthMap::base_frame();
    assert_eq!(b.integrity, 100.0);
    assert_eq!(b.remaining_work, f64::from(map.capacity()));
    let world = &s.world.physics.world;
    assert!(
        (world.body_mass(b.id.body()).unwrap() - map.material.density * map.volume).abs() < 1e-5
    );
    let regions: Vec<_> = world
        .collider_ids()
        .filter(|c| c.entity == b.id.entity())
        .map(|c| world.loading_binding(c).unwrap())
        .collect();
    assert_eq!(regions.len(), 6);
    assert!(regions.iter().all(|r| *r == regions[0]));
    dig(&mut s, 1);
    idle(&mut s, 1);
    assert_eq!(s.base(0).unwrap().support, Support::Unsupported);
    assert_eq!(s.base(0).unwrap().integrity, 100.);
    next_damage(&mut s);
    let [hit] = s.base_damage() else {
        panic!("expected one charge")
    };
    let hit = *hit;

    let DamageSource::Impact {
        other,
        width,
        load,
        peak_stress,
        ..
    } = hit.source
    else {
        panic!()
    };
    assert_eq!(other, physics::planet_entity(0));
    assert!((0.59..0.61).contains(&width));
    assert!((6.0..6.5).contains(&load.closing_speed));
    assert!(peak_stress > map.material.strength);
    assert!(hit.work < f64::from(0.5 * load.effective_mass * load.closing_speed.powi(2)));
    assert!((80.0..83.).contains(&hit.integrity));
    assert_eq!(
        hit.work,
        b.remaining_work - s.base(0).unwrap().remaining_work
    );
    assert!(s.complete_base(b.id));
    let frame = SurfaceSortieScenario::render_frame(&s);
    let expected = format!("{:.0}%", hit.integrity.ceil());
    let mut rendered = frame.layers.iter().flat_map(|layer| &layer.primitives);
    assert!(rendered.any(|p| matches!(p, RenderPrimitive::Text(label) if label.text == expected)));
    s.world.planets[0].owner_id = Some(1);
    idle(&mut s, 120);
    s.world.planets[0].owner_id = None;
    idle(&mut s, 120);
    let survivor = s.base(0).unwrap();
    assert_eq!(survivor.last_damage, Some(hit));
    assert_eq!(survivor.integrity, hit.integrity);
    assert_eq!(survivor.support, Support::Usable);
    assert!(!survivor.scaffold);
    dig(&mut s, 2);
    next_damage(&mut s);
    assert!(s.base(0).unwrap().integrity < hit.integrity);
}

#[test]
fn finished_base_drop_series() {
    // Same site and cut time for the three examples in spacewars-terrain.md.
    let mut initial = settled();
    let id = initial.base(0).unwrap().id;
    assert!(initial.complete_base(id));
    idle(&mut initial, 36);
    for (depth, expected) in [(1, 80.0..83.0), (4, 24.0..28.0), (8, 0.0..1.0)] {
        let mut s = initial.clone();
        dig(&mut s, depth);
        next_damage(&mut s);
        let [hit] = s.base_damage() else {
            panic!("expected a single landing")
        };
        eprintln!("{depth} m drop {hit:?}");
        assert!(matches!(hit.source, DamageSource::Impact { .. }));
        assert!(expected.contains(&hit.integrity));
        if depth == 8 {
            assert_eq!(hit.integrity, 0.0);
            assert_eq!(s.base_losses()[0].pieces, 8);
        } else {
            let remaining = hit.integrity;
            idle(&mut s, 100);
            let b = s.base(0).unwrap();
            assert_eq!(b.id, id);
            assert_eq!(b.integrity, remaining);
            assert_eq!(b.support, Support::Usable);
        }
    }
}

#[test]
fn safe_rest_on_an_orbiting_planet_and_gentle_bumps_preserve_all_material() {
    let mut s = SurfaceSortieScenario::material_surface_on(
        SurfaceSortieScenario::init(SurfaceMotionPreset::Orbit, 42),
        2,
        TerrainSurface::Blocks,
    );
    let first = admitted(&mut s);
    idle(&mut s, 480);
    assert!(s.base(0).unwrap().motion.linear_velocity.length() > 10.);
    for _ in 0..5 {
        let b = s.base(0).unwrap();
        let bounce = Vec2::Y.rotate_radians(b.motion.angle) * 0.85;
        assert!(s.world.physics.world.set_velocity(
            b.id.body(),
            b.motion.linear_velocity + bounce,
            b.motion.angular_velocity,
            true
        ));
        idle(&mut s, 70);
        let now = s.base(0).unwrap();
        assert_eq!(now.support, Support::Usable);
        assert_eq!(now.remaining_work, first.remaining_work, "{now:?}");
        assert_eq!(now.last_damage, None);
    }
}

#[test]
fn a_destructive_drop_retires_all_bindings_and_the_old_id_only_once() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    let pad = ColliderId::new(b.id.entity(), ColliderRole::PRIMARY, 0);
    let token = s.world.physics.world.loading_binding(pad).unwrap().region;
    dig(&mut s, 8);
    next_damage(&mut s);
    let [loss] = s.base_losses() else {
        panic!("{:?}", s.base_damage())
    };

    let loss = *loss;
    assert_eq!(loss.last_hit.work, b.remaining_work);
    assert_eq!(loss.last_hit.id, b.id);
    assert_eq!(loss.last_hit.integrity, 0.);
    assert_eq!(loss.home, 0);
    assert_eq!(loss.pieces, 8);
    assert!(s.base(0).is_none());
    let p = &s.world.physics;
    assert!(!p.world.contains_body(b.id.body()));
    assert!(p.world.loading_binding(pad).is_none());
    assert!(!p.world.loading_region_is_live(token));
    assert!(!p.world.collider_ids().any(|c| c.entity == b.id.entity()));
    assert!(s.world.debris.iter().all(|d| {
        d.kind == DebrisKind::Fragment
            && p.world
                .contains_body(physics::primary_body(PhysicsId::new(d.physics_id)))
    }));
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(s.base_losses(), &[loss]);
    let fresh = admitted(&mut s);
    assert!(s.base_losses().is_empty());
    assert!(s.base_damage().is_empty());
    assert_ne!(fresh.id, b.id);
    assert!(!s.retire_base(b.id));
    assert!(!s.complete_base(b.id));
    s.world.physics.bases.charge(
        b.id,
        s.world.tick,
        loss.last_hit.source,
        loss.last_hit.work as f32,
    );
    assert_eq!(s.base(0).unwrap().integrity, 100.);
}

#[test]
fn sustained_overload_costs_work() {
    let mut s = settled();

    let m = s.base(0).unwrap().motion;
    let mut rock = DebrisState::new(
        DebrisKind::Asteroid,
        m.position + Vec2::Y.rotate_radians(m.angle) * 1.903,
        m.linear_velocity,
        1.,
        0.,
        Color::WHITE,
    );
    rock.inertial_mass = Some(30.);
    s.world.debris.push(rock);
    for _ in 0..90 {
        idle(&mut s, 1);
        for damage in s.base_damage() {
            if let DamageSource::Load {
                force,
                width,
                other,
                ..
            } = damage.source
            {
                assert_eq!(other.value(), s.world.debris[0].physics_id);
                assert!(force / width > HealthMap::base_frame().material.strength);
                assert!(damage.work > 0.);
                return;
            }
        }
    }
    panic!("no steady load");
}

#[test]
fn the_same_beam_damages_and_destroys_a_neutral_scaffold_and_finished_base() {
    for finish in [false, true] {
        let mut s = SurfaceSortieScenario::init_material(42, 2);
        s.enable_pilot_combat();
        s.enable_match_rules();
        let b = admitted(&mut s);
        idle(&mut s, 60);
        if finish {
            assert!(s.complete_base(b.id));
        }
        aim(&mut s);
        let mut work = 0.;
        for _ in 0..30 {
            shine(&mut s);
            let [hit] = s.base_damage() else {
                panic!("{:?}", s.base_damage())
            };
            assert!(matches!(hit.source, DamageSource::Laser { shooter: 0 }));
            assert!(
                s.world
                    .laser_hits
                    .iter()
                    .any(|h| h.target == LaserTarget::Base(b.id))
            );
            work += hit.work;
            if let Some(live) = s.base(0) {
                assert!((0.0..100.0).contains(&live.integrity));
                assert_eq!(live.support, Support::Usable);
                assert_eq!(s.world.planets[0].owner_id, None);
            } else {
                break;
            }
        }
        assert_eq!(work, b.remaining_work);
        assert_eq!(s.base_losses().len(), 1);
        assert!(s.base(0).is_none());
    }
}

#[test]
fn kinetic_and_payload_deliver_once_and_share_the_budget() {
    for finish in [false, true] {
        let mut s = settled();
        let b = s.base(0).unwrap();
        if finish {
            assert!(s.complete_base(b.id));
        }
        shot(&mut s, 25., true);
        next_damage(&mut s);
        let [direct, blast] = s.base_damage() else {
            panic!("{:?}", s.base_damage())
        };
        let DamageSource::Shot { shell, side } = direct.source else {
            panic!()
        };
        assert_eq!(side, Some(Allegiance::Player(PlayerId::PLAYER_1)));
        assert_eq!(blast.source, DamageSource::Blast { shell, side });
        assert!(direct.integrity > 0.);
        assert_eq!(direct.work + blast.work, b.remaining_work);
        assert_eq!(s.base_losses()[0].last_hit, *blast);
        assert_eq!(s.base_losses().len(), 1);
        let frame = motion::SurfaceFrame::read(&s.world.physics, 0);
        assert_eq!(
            s.base_site(0, frame, (b.motion.position - frame.position).normalized()),
            Err(SiteStatus::Occupied)
        );
        idle(&mut s, 2);
        assert!(s.base_losses().is_empty());
    }
}

#[test]
fn simultaneous_lethal_shot_and_landing_spend_the_structure_only_once() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    dig(&mut s, 1);
    idle(&mut s, 18);
    shot(&mut s, 300., false);
    next_damage(&mut s);
    assert!(
        s.world
            .contact_hits
            .iter()
            .any(|hit| hit.entities.contains(&b.id.entity().value())
                && hit.entities.contains(&physics::planet_entity(0).value()))
    );
    let [hit] = s.base_damage() else {
        panic!("{:?}", s.base_damage())
    };
    assert!(matches!(hit.source, DamageSource::Shot { .. }));
    assert_eq!(hit.work, b.remaining_work);
    assert_eq!(s.base_losses().len(), 1);
    assert_eq!(s.base_losses()[0].last_hit, *hit);
    idle(&mut s, 1);
    assert!(s.base_losses().is_empty());
}

#[test]
fn wreckage_shares_the_live_limit_and_expires_without_spawning_more() {
    let mut s = settled();
    // Leave three slots. The shell itself breaks into one piece first.
    for i in 0..asteroids::MAX_LIVE - 3 {
        s.world.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(380. + i as f32 * 8., 695.),
            Vec2::ZERO,
            1.,
            0.,
            Color::WHITE,
        ));
    }
    shot(&mut s, 50., false);
    next_damage(&mut s);
    assert_eq!(s.base_losses()[0].pieces, 2);
    assert_eq!(s.world.physics.bases.wreck_count(), 2);
    let pieces: Vec<_> = s
        .world
        .debris
        .iter()
        .filter(|d| d.kind == DebrisKind::Fragment && d.physics_id != 0)
        .map(|d| physics::primary_body(PhysicsId::new(d.physics_id)))
        .collect();
    assert_eq!(pieces.len(), 2);
    assert_eq!(s.world.debris.len(), asteroids::MAX_LIVE);
    assert!(
        s.base_damage()
            .iter()
            .all(|d| matches!(d.source, DamageSource::Shot { .. }))
    );
    idle(&mut s, asteroids::MAX_AGE_TICKS as usize + 2);
    assert_eq!(s.world.physics.bases.wreck_count(), 0);
    assert!(
        pieces
            .iter()
            .all(|id| !s.world.physics.world.contains_body(*id))
    );
    assert!(s.base_losses().is_empty());
    let rematch = SurfaceSortieScenario::init_material(42, 2);
    assert!(
        rematch.base(0).is_none()
            && rematch.base_losses().is_empty()
            && rematch.base_damage().is_empty()
    );
}

#[test]
fn wreckage_does_not_replace_or_reset_the_pilot_in_the_room() {
    let mut s = SurfaceSortieScenario::init_material(42, 2);
    s.enable_pilot_combat();
    s.enable_match_rules();
    admitted(&mut s);
    idle(&mut s, 60);
    let b = s.base(0).unwrap();
    let id = pilot_physics_id(PlayerId::PLAYER_2);
    let actor = SpacelingAssembly::insert(
        &mut s.world.physics.world,
        id,
        b.motion.position,
        b.motion.angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    s.pilots[1].set_on_foot(actor);
    s.pilots[1].vitals.as_mut().unwrap().health = 73.;
    idle(&mut s, 35);
    let pilot = s.spaceling_snapshot(1).unwrap().motion;
    assert!(
        s.base(0)
            .unwrap()
            .contains_pilot(pilot.position, pilot.angle)
    );
    aim(&mut s);
    for _ in 0..20 {
        shine(&mut s);
        if !s.base_losses().is_empty() {
            break;
        }
    }
    assert_eq!(s.base_losses().len(), 1);
    assert_eq!(s.pilots[1].vitals.unwrap().health, 73.);
    assert!(
        s.world
            .physics
            .world
            .contains_body(physics::primary_body(id))
    );
    assert!(s.match_outcome().is_none());
}

#[test]
fn a_fragment_loses_its_temporary_binding_when_the_last_base_retires() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    falling_piece(&mut s, 0.25, 12.);
    next_damage(&mut s);
    let [hit] = s.base_damage() else { panic!() };
    let DamageSource::Impact { other, .. } = hit.source else {
        panic!("expected a fragment impact")
    };
    assert_eq!(other.value(), s.world.debris[0].physics_id);
    assert!((80.0..99.0).contains(&hit.integrity));
    let w = &s.world.physics.world;
    let collider = w
        .collider_ids()
        .find(|id| id.entity.value() == s.world.debris[0].physics_id)
        .unwrap();
    assert!(w.loading_binding(collider).is_some());
    assert!(s.retire_base(b.id));
    assert!(s.world.physics.world.loading_binding(collider).is_none());
}
