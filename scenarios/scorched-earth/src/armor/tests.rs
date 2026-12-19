use super::*;

/// A duel whose tanks have settled on their hills and hold their fire.
fn settled() -> ScorchedState {
    let mut state = ScorchedState::new(
        ScorchedConfig {
            cpu_driving: false,
            ..Default::default()
        },
        42,
    );
    for tank in &mut state.duel.tanks {
        tank.next_shot = u64::MAX;
    }
    for _ in 0..90 {
        ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
    }
    state
}

fn position(state: &ScorchedState, slot: usize) -> Vec2 {
    state
        .physics
        .motion(state.tanks[slot].body)
        .unwrap()
        .position
}

fn last_hit(state: &ScorchedState, slot: usize) -> serde_json::Value {
    serde_json::to_value(&state.bots[slot]).unwrap()["last_hit"].clone()
}

/// Drops a shell nobody fired at `speed` from 6 units above `offset` from tank
/// 0, steps until it strikes, and returns the health tank 0 lost.
fn drop_on(state: &mut ScorchedState, offset: Vec2, speed: f32) -> f32 {
    let health = state.tanks[0].health;
    let id = 500 + state.impacts;
    let pos = position(state, 0) + offset + Vec2::Y * 6.0;
    state.duel.spawn_shell(
        &mut state.physics,
        1,
        pos,
        Vec2::new(0.0, -speed),
        10,
        None,
        id,
        None,
    );
    let impacts = state.impacts;
    for _ in 0..120 {
        ScorchedScenario::step(state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if state.impacts > impacts {
            return health - state.tanks[0].health;
        }
    }
    panic!("the shell never struck");
}

#[test]
fn a_shell_charges_the_tank_it_hits_once_then_bursts_once() {
    let mut state = settled();
    let pos = position(&state, 0) + Vec2::Y * 6.0;
    state.duel.spawn_shell(
        &mut state.physics,
        1,
        pos,
        Vec2::new(0.0, -30.0),
        10,
        None,
        7,
        Some(99),
    );
    let impacts = state.impacts;
    for _ in 0..120 {
        ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if state.impacts > impacts {
            break;
        }
    }
    assert_eq!(state.duel.impact_events.len(), 1);
    let event = &state.duel.impact_events[0];
    assert_eq!(event.collider.entity, state.tanks[0].body.entity);
    let ledger = event.ledger;
    assert!(ledger.kinetic.absorbed > 0.0);
    assert!(ledger.payload.absorbed > 0.0);
    assert!(ledger.payload.delivered <= f64::from(cannon::PAYLOAD));
    assert_eq!(event.absorbed[1], 0.0);
    assert_eq!(event.unmodeled, 0.0);
    let charged = ledger.kinetic.absorbed + ledger.payload.absorbed;
    assert!((f64::from(event.absorbed[0]) - charged).abs() < 0.01);
    // Health is the armor's integrity.
    let tank = state.tanks[0];
    assert_eq!(tank.health, tank.armor.normalized_health());
    let lost = 100.0 * f64::from(event.absorbed[0]) / armor().remaining_precise();
    assert!((f64::from(100.0 - tank.health) - lost).abs() < 0.001);
    // The shot retired and its body left the world.
    assert!(state.duel.weapons.source(7).is_none());
    assert!(state.duel.shells.is_empty());
}

#[test]
fn a_hit_from_a_shell_nobody_fired_draws_no_answer() {
    // Like a bombardment shell, it has no flight for the bots to answer.
    let mut state = settled();
    let pos = position(&state, 0) + Vec2::Y * 6.0;
    state.duel.spawn_shell(
        &mut state.physics,
        1,
        pos,
        Vec2::new(0.0, -30.0),
        10,
        None,
        500,
        None,
    );
    let impacts = state.impacts;
    for _ in 0..60 {
        ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if state.impacts > impacts {
            break;
        }
    }
    assert!(state.tanks[0].health < 100.0);
    assert!(last_hit(&state, 0).is_null());
}

#[test]
fn a_burst_between_the_tanks_divides_one_payload() {
    let mut state = settled();
    // Level tanks side by side, mirrored about the burst.
    let at = position(&state, 0);
    let spec = suspension::spec(state.config.wheel_tuning);
    let wheel_dy = -(spec.suspension_rest_length - spec.suspension_anchor_height);
    for (slot, offset) in [(0, 0.0), (1, 6.0)] {
        let center = at + Vec2::X * offset;
        let [chassis, left, right] = state.running_gear[slot].bodies();
        for (body, pos) in [
            (chassis, center),
            (left, center + Vec2::new(-spec.wheel_offset, wheel_dy)),
            (right, center + Vec2::new(spec.wheel_offset, wheel_dy)),
        ] {
            state.physics.set_pose(body, pos, 0.0, true);
            state.physics.set_velocity(body, Vec2::ZERO, 0.0, true);
        }
    }
    let summary = state.duel.detonate_at(
        &mut state.physics,
        &mut NoRecipients,
        at + Vec2::X * 3.0,
        None,
        false,
        false,
    );
    let absorbed = summary.absorbed;
    assert!(absorbed[0] > 0.0);
    assert!((absorbed[0] - absorbed[1]).abs() < 0.01 * absorbed[0]);
    let ledger = summary.ledger.payload;
    assert!(ledger.delivered <= f64::from(cannon::PAYLOAD));
    assert!((f64::from(absorbed[0] + absorbed[1]) - ledger.absorbed).abs() < 0.01);
}

#[test]
fn a_bursts_push_on_a_tank_comes_out_of_its_share_of_the_payload() {
    let state = settled();
    let bodies: Vec<BodyId> = state.duel.tank_bodies(0).collect();
    let point = position(&state, 0) + Vec2::new(2.5, 1.0);
    // The same burst pushing the tanks, and releasing its payload alone.
    let mut pushing = state.clone();
    let before: Vec<Vec2> = bodies
        .iter()
        .map(|&body| pushing.physics.motion(body).unwrap().linear_velocity)
        .collect();
    let struck = pushing.duel.detonate_at(
        &mut pushing.physics,
        &mut NoRecipients,
        point,
        None,
        true,
        true,
    );
    let paid = struck.ledger.payload;
    let mut unpushed = state.clone();
    let still = unpushed.duel.detonate_at(
        &mut unpushed.physics,
        &mut NoRecipients,
        point,
        None,
        false,
        false,
    );
    let unpaid = still.ledger.payload;
    // The push's energy in the tank bodies' own frames is what its share
    // paid, and its armor took that much less.
    let kinetic: f32 = bodies
        .iter()
        .zip(&before)
        .map(|(&body, &before)| {
            let delta = pushing.physics.motion(body).unwrap().linear_velocity - before;
            let mass = pushing.physics.body_mass(body).unwrap();
            0.5 * mass * delta.length_squared()
        })
        .sum();
    let pushed = struck.pushed[0];
    assert!(pushed > 0.0);
    assert_eq!(struck.pushed[1], 0.0);
    assert!((kinetic - pushed).abs() < 1e-3 * pushed);
    assert!(struck.absorbed[0] < still.absorbed[0]);
    // The payload delivered what the shares carried, less the push.
    let shortfall = unpaid.delivered - paid.delivered;
    assert!((shortfall - f64::from(pushed)).abs() < 1e-3 * f64::from(pushed));
}

#[test]
fn a_burst_beyond_reach_spares_the_tanks_and_their_bots() {
    let mut state = settled();
    let above = position(&state, 0) + Vec2::Y;
    // No circle reaches a unit above its tank's origin.
    state.explode_from(above + Vec2::Y * (cannon::BLAST.radius + 0.1), Some(1));
    assert_eq!(state.tanks[0].health, 100.0);
    assert!(last_hit(&state, 0).is_null());
    state.explode_from(above + Vec2::Y * 3.0, Some(1));
    let lost = 100.0 - state.tanks[0].health;
    assert!(lost > 0.0);
    assert_eq!(last_hit(&state, 0)[1], serde_json::json!(lost));
    // A tank's own burst costs it health without a notice.
    let health = state.tanks[0].health;
    state.explode_from(above + Vec2::Y * 3.0, Some(0));
    assert!(state.tanks[0].health < health);
    assert_eq!(last_hit(&state, 0)[1], serde_json::json!(lost));
}

#[test]
fn an_ended_tank_keeps_no_health_while_its_armor_takes_its_share() {
    let mut state = settled();
    // As the floor rule leaves it.
    state.duel.tanks[0].health = 0.0;
    let near = position(&state, 0) + Vec2::Y * 2.0;
    state.explode(near);
    assert_eq!(state.tanks[0].health, 0.0);
    assert!(state.tanks[0].armor.integrity() < 1.0);
}

#[test]
fn a_shell_stopped_by_terrain_reports_its_hit_without_charging_it() {
    let mut state = settled();
    let between = (position(&state, 0) + position(&state, 1)) * 0.5;
    state.duel.spawn_shell(
        &mut state.physics,
        1,
        Vec2::new(between.x, 20.0),
        Vec2::new(0.0, -20.0),
        10,
        None,
        500,
        None,
    );
    let impacts = state.impacts;
    for _ in 0..300 {
        ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if state.impacts > impacts {
            break;
        }
    }
    assert_eq!(state.duel.impact_events.len(), 1);
    let event = &state.duel.impact_events[0];
    assert_eq!(event.source.id, 500);
    assert!(event.unmodeled > 0.0);
    assert_eq!(event.absorbed, [0.0; 2]);
    assert_eq!(event.ledger.kinetic.delivered, 0.0);
    assert_eq!(event.ledger.payload.delivered, 0.0);
    assert_eq!(state.tanks.map(|tank| tank.health), [100.0; 2]);
}

#[test]
fn a_tank_is_as_thick_as_the_blast_front_is_deep() {
    // A tank thinner than the front would let part of every blast past it.
    assert_eq!(ARMOR_SECTION.thickness, cannon::BLAST.height);
}

#[test]
fn a_direct_hit_costs_about_a_third_of_a_tank() {
    let mut state = settled();
    // The round is light and its payload does most of a hit's harm, so a
    // hit at the cannon's lowest power costs about what one at its highest
    // does.
    let slow = drop_on(&mut state.clone(), Vec2::ZERO, cannon::MIN_POWER);
    let fast = drop_on(&mut state.clone(), Vec2::ZERO, cannon::MAX_POWER);
    assert!((fast - slow).abs() < 1.0, "{slow} {fast}");
    // A tank falls to the third or fourth.
    let mut hits = Vec::new();
    while state.tanks[0].health > 0.0 {
        assert!(hits.len() < 4, "{hits:?}");
        hits.push(drop_on(&mut state, Vec2::ZERO, 25.0));
        for _ in 0..60 {
            ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        }
    }
    assert!(hits.len() >= 3, "{hits:?}");
    for lost in [slow, fast].iter().chain(&hits[..hits.len() - 1]) {
        assert!((28.0..=40.0).contains(lost), "{lost}");
    }
}

#[test]
fn a_near_miss_costs_less_the_farther_it_lands() {
    let state = settled();
    let mut nearer = drop_on(&mut state.clone(), Vec2::ZERO, 25.0);
    // On the ground beside the tank, away from its opponent, by distance
    // from its middle.
    for distance in [2.5, 3.5, 5.0, 6.0] {
        let lost = drop_on(&mut state.clone(), Vec2::new(-distance, 0.0), 25.0);
        assert!(lost > 0.0 && lost < nearer, "{distance} {lost}");
        nearer = lost;
    }
    assert!(nearer < 5.0);
    let beyond = drop_on(&mut state.clone(), Vec2::new(-7.5, 0.0), 25.0);
    assert_eq!(beyond, 0.0);
}

#[test]
fn tank_circles_match_collider_derived_body_circles() {
    use engine_rapier::world::weapon::{Recipient, body_circles};

    let state = settled();
    let thickness = ARMOR_SECTION.thickness * state.placement.scale;
    let mut expected = Vec::new();
    for (slot, tank) in state.duel.tanks.iter().enumerate() {
        let recipient = Recipient::Body {
            key: tank_key(slot),
            entity: tank.body.entity,
        };
        for body in state.duel.running_gear[slot].bodies() {
            expected.extend(body_circles(&state.physics, body, recipient, thickness));
        }
    }
    let actual = state.duel.tank_circles(&state.physics);
    assert_eq!(actual, expected);
    // Four chassis circles + two wheels per tank across two tanks.
    assert_eq!(actual.len(), 12);
}
