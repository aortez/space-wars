//! Bench drops use the actual wood, armor and contact episodes.
use super::*;
use engine_rapier::world::loading::charges::ContactCharge;

fn launch_wood(s: &mut ScorchedState, severe: bool) -> BodyId {
    let body = release(s);
    let m = s.physics.motion(s.tanks[0].body).unwrap();
    let (offset, angle, speed) = if severe {
        // A corner-first blow across chassis and wheel in the same step.
        (
            Vec2::new(-1., 3.12).rotate_radians(m.angle),
            m.angle + libm::atanf(2.),
            -Vec2::Y.rotate_radians(m.angle) * 155.,
        )
    } else {
        (Vec2::Y * 12.5, 0., Vec2::ZERO)
    };
    assert!(s.physics.set_pose(body, m.position + offset, angle, true));
    assert!(s.physics.set_velocity(body, speed, 0., true));
    body
}

#[test]
fn ordinary_drops_compress_the_suspension_and_an_extreme_hit_can_cost_armor() {
    for wheel_tuning in [WheelTuning::default(), WheelTuning::REFERENCE] {
        let base = range(ScorchedConfig {
            wheel_tuning,
            ..Default::default()
        });
        for b in base.running_gear[0].bodies() {
            println!(
                "gear {wheel_tuning:?} mass {:?} inertia {:?}",
                base.physics.body_mass(b),
                base.physics.dynamic_body_inertia(b)
            );
        }
        for severe in [false, true] {
            let mut s = base.clone();
            let y = position(&s).y;
            let body = launch_wood(&mut s, severe);
            let mut dip = 0_f32;
            let mut episodes = BTreeSet::new();
            let mut armor_work = 0.;
            let mut wood_work = 0.;
            let mut available = 0.;
            for _ in 0..200 {
                steps(&mut s, 1);
                dip = dip.max(y - position(&s).y);
                for charge in &s.duel.contacts.charges {
                    let ContactCharge::Charged {
                        episode,
                        sources,
                        outcome,
                        ..
                    } = charge
                    else {
                        continue;
                    };
                    let Some(i) = sources
                        .iter()
                        .position(|source| source.region.id.entity == body.entity)
                    else {
                        continue;
                    };
                    if sources[1 - i].region.id.entity != s.tanks[0].body.entity {
                        continue;
                    }
                    assert!(episodes.insert(*episode));
                    armor_work += outcome.consumed[1 - i];
                    wood_work += outcome.consumed[i];
                    available += outcome.ledger.available;
                    assert_eq!(
                        outcome.ledger.peak_stress[1 - i] > engine_material::ARMOR.strength,
                        outcome.consumed[1 - i] > 0.
                    );
                    assert!(outcome.consumed.iter().sum::<f32>() <= outcome.ledger.available);
                    println!("drop {severe} {charge:?}");
                }
            }
            println!(
                "drop severe={severe} episodes={episodes:?} dip={dip} hp={} work={armor_work}",
                s.tanks[0].health
            );
            assert!(!episodes.is_empty() && dip > 0.02);
            assert!(
                (s.tanks[0].armor.remaining() + armor_work - armor::armor().capacity()).abs()
                    < 0.01
            );
            let wood = grove(&s).trees[0].wood[&4].material;
            assert!((wood.capacity() - wood.remaining() - wood_work).abs() < 0.001);
            if severe {
                assert!(available < 0.5 * 2.4 * 155_f32.powi(2));
                assert!(wood.failed() && episodes.len() >= 2);
                assert!(armor_work > 0. && s.tanks[0].health < 100.);
            } else {
                assert!((0.7..0.99).contains(&wood.integrity()));
                assert_eq!(s.tanks[0].health, 100.);
                assert_eq!(armor_work, 0.);
            }
        }
    }
}

#[test]
fn gentle_returns_and_resting_weight_do_not_drain_armor() {
    let mut s = range(Default::default());
    let body = release(&mut s);
    let mut episodes = BTreeSet::new();
    for _ in 0..2 {
        let m = s.physics.motion(s.tanks[0].body).unwrap();
        let start = m.position + Vec2::Y * 1.51;
        assert!(s.physics.set_pose(body, start, 0., true));
        assert!(s.physics.set_velocity(body, Vec2::ZERO, 0., true));
        let old = episodes.len();
        for _ in 0..240 {
            steps(&mut s, 1);
            for charge in &s.duel.contacts.charges {
                if let ContactCharge::Charged {
                    episode,
                    sources,
                    closing_speed,
                    outcome,
                    ..
                } = charge
                    && sources.iter().any(|x| x.region.id.entity == body.entity)
                    && sources
                        .iter()
                        .any(|x| x.region.id.entity == s.tanks[0].body.entity)
                {
                    assert!(episodes.insert(*episode));
                    if episodes.len() == old + 1 {
                        assert!(*closing_speed < 2.);
                        assert_eq!(outcome.consumed, [0.; 2]);
                    }
                }
            }
        }
        assert!(episodes.len() > old);
        assert_eq!(s.tanks[0].health, 100.);
        let paid = grove(&s).combat.contact_work;
        steps(&mut s, 60);
        assert_eq!(grove(&s).combat.contact_work, paid);
        assert_eq!(s.tanks[0].health, 100.);
    }
}

#[test]
fn an_in_flight_shell_still_bursts_once_as_a_tank_fails_and_survivors_still_take_impacts() {
    let mut s = range(Default::default());
    s.command(Command::Fire);
    let mut witness = s.clone();
    land(&mut witness);
    let lead = (witness.tick - s.tick - 2) as u32;
    steps(&mut s, lead);
    s.duel.tanks[0].absorb(armor::armor().capacity() - 5.);
    let body = launch_wood(&mut s, true);
    steps(&mut s, 2);
    assert_eq!(s.impact_events().len(), 1);
    assert_eq!(s.winner(), Some(1));
    let hit = &s.impact_events()[0];
    verify_source(&s, hit);
    let paid: f32 = s
        .contacts()
        .iter()
        .filter(|c| c.entities.contains(&body.entity))
        .map(|c| c.absorbed.iter().sum::<f32>())
        .sum();
    assert!((paid - 5.).abs() < 0.01);
    assert_eq!(hit.absorbed[0], 0.);
    steps(&mut s, 60);
    assert!(s.impact_events().is_empty());
    s.command(Command::Select);
    s.command(Command::Fire);
    assert_eq!(s.shots, 1);
    assert_eq!(s.tanks[0].health, 0.);
    let mut aftermath = range(Default::default());
    aftermath.duel.tanks[1].absorb(armor::armor().capacity());
    launch_wood(&mut aftermath, true);
    steps(&mut aftermath, 2);
    assert_eq!(aftermath.winner(), Some(0));
    assert!(aftermath.tanks[0].health < 100.);
}

// The second running gear in #322 was retired in #766. Compare its last
// hull on the same bank through the contact pass alone. The match still
// has just the sprung assembly.
#[test]
fn the_trunk_drop_also_leaves_the_historical_rigid_hull_intact() {
    let mut s = fixture();
    let old = s.tanks[0].body;
    let rest = position(&s);
    let hull = BodyId::new(old.entity, BodyRole::PRIMARY);
    let mut shape = ColliderSpec::convex_polygon(
        physics::collider(hull),
        vec![
            Vec2::new(-1.5, -0.8),
            Vec2::new(1.5, -0.8),
            Vec2::new(1.9, -0.3),
            Vec2::new(1.6, 0.6),
            Vec2::new(-1.6, 0.6),
            Vec2::new(-1.9, -0.3),
        ],
    );
    shape.density = 8.;
    shape.friction = 1.;
    shape.collision_groups = host::FIGHT;
    assert!(s.physics.remove_entity(old.entity));
    assert!(s.physics.insert_body(
        hull,
        BodySpec {
            position: rest,
            angular_damping: 2.,
            ccd_enabled: true,
            ..Default::default()
        },
        &[shape]
    ));
    s.duel.tanks[0].body = hull;
    let step = |s: &mut ScorchedState| {
        s.duel.contact_events.clear();
        s.duel.bind_contacts(&mut s.physics);
        s.physics.step(DT);
        let g = s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap();
        g.after_step(&mut s.physics);
        s.duel
            .charge_contacts(&mut s.physics, &mut armor::contacts::NoSurfaces);
        s.duel.finish_grass_damage(&mut s.physics, &[]);
    };
    for _ in 0..180 {
        step(&mut s);
    }
    assert_eq!(s.tanks[0].health, 100.);
    println!(
        "rigid mass {:?} inertia {:?} rest {:?}",
        s.physics.body_mass(hull),
        s.physics.dynamic_body_inertia(hull),
        position(&s)
    );
    whole_pine(s.clone(), step);
    let wood = launch_wood(&mut s, false);
    let mut episodes = BTreeSet::new();
    let mut work = 0.;
    for _ in 0..240 {
        step(&mut s);
        for c in &s.duel.contacts.charges {
            if let ContactCharge::Charged {
                episode,
                sources,
                outcome,
                ..
            } = c
                && sources.iter().any(|x| x.region.id.entity == wood.entity)
                && sources.iter().any(|x| x.region.id.entity == hull.entity)
            {
                assert!(episodes.insert(*episode));
                work += outcome.consumed[usize::from(sources[1].region.id.entity == wood.entity)];
                println!("rigid impact {c:?}");
            }
        }
    }
    assert!(episodes.len() >= 2 && work > 0.);
    let timber = grove(&s).trees[0].wood[&4].material;
    assert!((timber.capacity() - timber.remaining() - work).abs() < 0.001);
    assert_eq!(s.tanks[0].health, 100.);
}

// Release a complete uprooted pine from rest over the vehicle. The crown
// spans the bank. Lower branches meet the ground before the trunk lands.
fn whole_pine(mut s: ScorchedState, step: impl Fn(&mut ScorchedState)) {
    let rest = position(&s);
    let center = rest + Vec2::new(6., 12.5);
    let pine = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    for grip in pine.anchors.values().copied().collect::<Vec<_>>() {
        pine.separate(&mut s.physics, grip);
    }
    assert_eq!(pine.breaks, 0);
    let root = s.physics.motion(pine.plate).unwrap().position;
    let angle = std::f32::consts::FRAC_PI_2;
    let mut mass = 0.;
    for id in std::iter::once(pine.plate).chain(pine.wood.values().map(|b| b.body)) {
        let pose = s.physics.motion(id).unwrap();
        mass += s.physics.body_mass(id).unwrap();
        assert!(s.physics.set_pose(
            id,
            center + (pose.position - root).rotate_radians(angle),
            pose.angle + angle,
            true
        ));
        assert!(s.physics.set_velocity(id, Vec2::ZERO, 0., true));
    }
    let mut impacts = 0;
    let mut peak = 0f32;
    for _ in 0..300 {
        step(&mut s);
        for hit in s.contacts() {
            if hit.tanks.contains(&Some(0))
                && hit.entities.iter().any(|&entity| grove(&s).wood(entity))
            {
                impacts += 1;
                peak = peak.max(hit.closing_speed);
                assert_eq!(hit.unpriced, None);
            }
        }
    }
    let p = &grove(&s).trees[0];
    println!(
        "whole pine mass {mass} contacts {impacts} peak {peak} breaks {} health {} rest {rest:?} end {:?} work {}",
        p.breaks,
        s.tanks[0].health,
        position(&s),
        grove(&s).combat.contact_work
    );
    assert!(impacts > 0 && p.breaks > 0);
    assert_eq!(s.tanks[0].health, 100.);
}

#[test]
fn a_whole_falling_pine_bends_and_breaks_without_puncturing_armor() {
    whole_pine(range(Default::default()), |s| steps(s, 1));
}
