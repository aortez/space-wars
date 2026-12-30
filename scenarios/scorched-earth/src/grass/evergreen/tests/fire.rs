//! The range and these tests use the ordinary duel, cannon and contact pass.
use super::*;
use engine_rapier::world::weapon::Recipients;

mod falls;

fn range(config: ScorchedConfig) -> ScorchedState {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            grass: Preset::Evergreen,
            cpu_driving: false,
            ..config
        },
        320,
    );
    steps(&mut s, 180);
    s.command(Command::Barrage);
    s
}

pub(super) fn land(s: &mut ScorchedState) -> host::Impact {
    for _ in 0..300 {
        steps(s, 1);
        if let Some(hit) = s.impact_events().first() {
            assert_eq!(s.impact_events().len(), 1);
            assert_eq!(s.shots, 1);
            assert!(s.shells.is_empty());
            assert_eq!(hit.source.owner, s.tanks[0].body.entity);
            assert!(hit.ledger.payload.delivered <= hit.ledger.payload.budget);
            return hit.clone();
        }
    }
    panic!("round missed the hill")
}

fn verify_source(s: &ScorchedState, hit: &host::Impact) {
    let g = grove(s);
    let c = &g.combat;
    assert_eq!(g.last_hit, Some(("wood", hit.source.id)));
    assert_eq!(s.bots[0].last_shot.as_ref().unwrap().termination, "wood");
    assert_eq!(hit.unmodeled, 0.);
    assert!(c.weapon_work > 0. && c.push_energy > 0.);
    assert!(
        c.pushes
            .iter()
            .all(|(source, entity)| *source == hit.source.id && g.wood(*entity))
    );
    assert_eq!(
        c.pushes.len(),
        c.pushes.iter().collect::<BTreeSet<_>>().len()
    );
    let lawn = s.grass().unwrap().damage_stats().unwrap();
    let work = c.weapon_work
        + c.crown_work
        + lawn.blast_work
        + lawn.projectile_work
        + hit.absorbed.iter().copied().map(f64::from).sum::<f64>();
    let paid = hit.ledger.payload.absorbed + hit.ledger.kinetic.absorbed;
    assert!((work - paid).abs() < 0.01, "{work} {paid}");
    assert!(
        hit.ledger.payload.delivered + c.push_energy + f64::from(hit.pushed.iter().sum::<f32>())
            <= hit.ledger.payload.budget + 0.01
    );
    for b in g.trees.iter().flat_map(|p| p.wood.values()) {
        assert!(s.physics.contains_body(b.body));
        assert_eq!(
            s.physics.loading_binding(physics::collider(b.body)),
            b.source
        );
        if let Some(joint) = s.physics.connection(b.hinge()) {
            assert_eq!(*joint.connection.region(), b.material);
        }
    }
}

#[test]
fn cannon_hits_the_actual_limb_or_trunk_and_pays_once_before_detaching() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        let base = range(ScorchedConfig {
            shape,
            ..Default::default()
        });
        for trunk in [false, true] {
            let mut s = base.clone();
            if trunk {
                s.duel.tanks[0].elevation = 44_f32.to_radians();
            }
            let before = s.audit().unwrap();
            let count = grove(&s).trees[0].wood.len();
            s.command(Command::Fire);
            steps(&mut s, 8);
            let mut replay = s.clone();
            let pause = grove(&s).inspection();
            ScorchedScenario::step(&mut s, &[], Duration::ZERO);
            ScorchedScenario::render_frame(&s);
            assert_eq!(grove(&s).inspection(), pause);
            let hit = land(&mut s);
            let ticks = (s.tick - replay.tick - 1) as u32;
            steps(&mut replay, ticks);
            verify_source(&s, &hit);
            let g = grove(&s);

            let p = &g.trees[0];
            let b = p
                .wood
                .values()
                .find(|b| b.body.entity == hit.collider.entity)
                .unwrap();
            // Rapier can already have kicked the tip away by the end of the step.
            let local = replay
                .physics
                .world_point_to_body(b.body, hit.point)
                .unwrap();
            assert_eq!(hit, land(&mut replay));
            assert_eq!(g.inspection(), grove(&replay).inspection());
            println!(
                "shot {shape:?} trunk {trunk} at {:?} wood {} needles {} push {} count {} loss {} breaks {}",
                hit.point,
                g.combat.weapon_work,
                g.combat.crown_work,
                g.combat.push_energy,
                g.combat.pushes.len(),
                g.foliage_lost(),
                p.breaks
            );
            assert_eq!(b.shape.rest.1.abs() < 0.01, trunk);
            let face =
                (local.x.abs() - b.shape.width * 0.5).max(local.y.abs() - b.shape.length * 0.5);
            assert!(face.abs() < 0.01);
            assert!(b.material.integrity() < 1.);
            assert!(p.breaks > 0 && p.breaks <= count as u64);
            assert_eq!(p.wood.len(), count);
            assert!(g.foliage_lost() > 0 && g.combat.crown_work > 0.);
            assert_eq!(g.trees[1].breaks, 0);
            assert_eq!(s.audit().unwrap(), before);
            let work = g.combat.weapon_work;
            steps(&mut s, 180);
            steps(&mut replay, 180);
            assert_eq!(s.observation_hash(), replay.observation_hash());
            assert_eq!(grove(&s).inspection(), grove(&replay).inspection());
            assert_eq!(grove(&s).combat.weapon_work, work);
            assert_eq!(s.audit().unwrap(), before);
            assert!(s.impact_events().is_empty());
        }
    }
}

#[test]
fn a_refused_crater_changes_no_support_and_does_not_refund_the_hit() {
    let mut admitted = range(Default::default());
    admitted.duel.tanks[0].elevation = 20_f32.to_radians();
    admitted.command(Command::Fire);
    let committed = land(&mut admitted);
    let supports = grove(&admitted).trees[0].support_counts();
    assert_eq!(admitted.rejected_blasts, 0);
    assert!(supports[1] + supports[2] > 0);
    let mut s = range(ScorchedConfig {
        max_grains: 1,
        ..Default::default()
    });
    s.duel.tanks[0].elevation = 20_f32.to_radians();
    let before = s.terrain[0].hash;
    let grips = grove(&s).trees[0].anchors.clone();
    s.command(Command::Fire);
    let hit = land(&mut s);
    verify_source(&s, &hit);
    assert_eq!(s.rejected_blasts, 1);
    assert_eq!(hit, committed);
    assert_ne!(admitted.terrain[0].hash, before);
    assert_eq!(s.terrain[0].hash, before);
    let p = &grove(&s).trees[0];
    assert_eq!(p.anchors, grips);
    assert_eq!(p.support_counts(), [28, 0, 0]);
    assert!(p.breaks > 0);
}

#[test]
fn the_same_shot_over_a_nearby_tank_bursts_in_the_tree_or_on_the_far_hill() {
    let mut bare = ScorchedState::moss_trial(GrainShape::Hexagon, 320);
    let mut s = fixture();
    for game in [&mut s, &mut bare] {
        steps(game, 180);
        let offset =
            Vec2::new(-13., -2.) - game.physics.motion(game.tanks[1].body).unwrap().position;
        for body in game.running_gear[1].bodies() {
            let m = game.physics.motion(body).unwrap();
            assert!(
                game.physics
                    .set_pose(body, m.position + offset, m.angle, true)
            );
            assert!(game.physics.set_velocity(body, Vec2::ZERO, 0., true));
        }
        steps(game, 90);
        assert_eq!(game.tanks[1].health, 100.);
        game.command(Command::Barrage);
        game.duel.tanks[0].elevation = 26_f32.to_radians();
        game.command(Command::Fire);
    }
    assert!(s.shells[0].position.distance_to(bare.shells[0].position) < 0.01);
    assert!(s.shells[0].velocity.distance_to(bare.shells[0].velocity) < 0.01);
    let hit = land(&mut s);
    let missed = land(&mut bare);
    verify_source(&s, &hit);
    println!(
        "nearby {hit:?} hp {} without wood {:?}",
        s.tanks[1].health, missed.point
    );
    assert!(hit.point.x < -9. && missed.point.x > 30.);
    assert_eq!(missed.collider.entity, GROUND);
    assert_eq!(bare.tanks[1].health, 100.);
    assert!(hit.absorbed[1] > 0. && hit.pushed[1] > 0.);
    assert!((94.0..97.0).contains(&s.tanks[1].health));
    assert!(
        (armor::armor().remaining() - s.tanks[1].armor.remaining() - hit.absorbed[1]).abs() < 0.01
    );
}

// Release one complete 2 x 1 m section of the lower trunk. Its body,
// inertia, collider, material and binding are the ones grown with the tree.
fn release(s: &mut ScorchedState) -> BodyId {
    let p = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let body = p.wood[&4].body;
    for id in [7, 4] {
        p.separate(&mut s.physics, p.wood[&id].hinge());
    }
    assert_eq!(s.physics.body_mass(body), Some(2.4));
    assert!((s.physics.dynamic_body_inertia(body).unwrap() - 1.).abs() < 1e-5);
    body
}

fn position(s: &ScorchedState) -> Vec2 {
    s.physics.motion(s.tanks[0].body).unwrap().position
}

#[test]
fn detached_dead_wood_stops_and_receives_the_shot_with_its_own_identity() {
    let mut s = range(Default::default());
    let body = release(&mut s);
    let pine = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let old = pine.wood[&4].source.unwrap();
    pine.plants.damage_many(&[4], 100).unwrap();
    pine.sync(&mut s.physics);
    assert!(!pine.wood[&4].alive);
    assert_eq!(pine.wood[&4].source, Some(old));
    s.duel.tanks[0].elevation = 42_f32.to_radians();
    let barrel = s.duel.barrel(s.world(), 0);
    let position = barrel.muzzle + (barrel.muzzle - barrel.pivot).normalized() * 2.;
    assert!(s.physics.set_pose(body, position, 0., true));
    assert!(s.physics.set_velocity(body, Vec2::ZERO, 0., true));
    s.command(Command::Fire);
    let hit = land(&mut s);
    verify_source(&s, &hit);
    assert_eq!(hit.collider.entity, body.entity);
    assert_eq!(grove(&s).trees[0].wood[&4].source, Some(old));
    assert_eq!(grove(&s).combat.pushes, vec![(hit.source.id, body.entity)]);
    assert!(s.physics.motion(body).unwrap().linear_velocity.x > 0.);
    assert_eq!(grove(&s).trees[0].breaks, 2);
    assert!(hit.absorbed[0] > 0.);
}

#[test]
fn a_stale_binding_cannot_spend_the_replacement_regions_work() {
    use engine_rapier::world::loading::charges::ContactSurfaces;
    let mut s = range(Default::default());
    let trial = s.duel.grass.as_deref_mut().unwrap();
    let g = trial.grove.as_mut().unwrap();
    let b = g.trees[0].wood.get_mut(&4).unwrap();
    let old = b.source.unwrap();
    assert!(s.physics.retire_loading_region(old.region));
    b.bind(&mut s.physics);
    let current = b.source.unwrap();
    assert_ne!(old, current);
    let key = b.body.entity.value();
    let joint = b.hinge();
    let capacity = b.material.capacity();
    assert!(g.surface(old).is_none());
    g.absorb(old, capacity);
    g.absorb(current, 0.25 * capacity);
    assert_eq!(trial.region(key).unwrap().0.integrity(), 0.75);
    Recipients::absorb(trial, key, 0.25 * capacity);
    let g = trial.grove.as_mut().unwrap();
    g.settle(&mut s.physics, &[]);
    assert_eq!(
        s.physics.connection(joint).unwrap().connection.integrity(),
        0.5
    );
    g.settle(&mut s.physics, &[]);
    assert_eq!(g.surface(current).unwrap().region.integrity(), 0.5);
    assert_eq!(g.combat.contact_work, f64::from(capacity) * 0.25);
    g.absorb(current, 0.5 * capacity);
    g.settle(&mut s.physics, &[]);
    assert!(!s.physics.contains_joint(joint));
    assert!(g.surface(current).unwrap().region.failed());
    assert_eq!(g.trees[0].breaks, 1);
}

// The armor suite's direct-hit reference on this bank and with the pines
// present, for comparison with the gravity and high-speed drops.
#[test]
fn a_direct_cannon_round_still_costs_far_more_than_falling_wood() {
    let mut s = range(Default::default());
    let origin = position(&s) + Vec2::Y * 6.;
    let owner = s.tanks[1].body.entity;
    s.duel.spawn_shell(
        &mut s.physics,
        1,
        origin,
        -Vec2::Y * 25.,
        10,
        None,
        500,
        Some(owner.value()),
    );
    for _ in 0..60 {
        steps(&mut s, 1);
        if let [hit] = s.impact_events() {
            assert_eq!(hit.collider.entity, s.tanks[0].body.entity);
            assert_eq!(hit.source.owner, owner);
            assert!((60.0..=72.0).contains(&s.tanks[0].health));
            println!("reference round {hit:?} health {}", s.tanks[0].health);
            return;
        }
    }
    panic!("reference shot missed");
}
