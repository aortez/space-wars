use super::*;
use crate::bases::stores::{Resource, Store};

fn ready() -> SurfaceSortieState {
    let mut s = building(Duration::from_secs(1));
    wait_for(&mut s, |s| project(s).operational_for(P1));
    idle(&mut s, 360);
    s
}

fn energy(s: &SurfaceSortieState) -> Store {
    project(s).stores.unwrap().energy
}

fn health(s: &SurfaceSortieState) -> f32 {
    s.pilots[0].vitals.unwrap().health
}

pub(super) fn care(s: &SurfaceSortieState, player: PlayerId) -> BaseService {
    s.claim_observation(0, player.index())
        .unwrap()
        .service
        .unwrap()
}

// Initial conditions in the frame's axes. Subsequent crossings use Rapier.
pub(super) fn place(s: &mut SurfaceSortieState, player: PlayerId, x: f32, y: f32, speed: f32) {
    let m = s.base(0).unwrap().motion;
    let body = physics::primary_body(pilot_physics_id(player));
    let pos = m.position + Vec2::new(x, y).rotate_radians(m.angle);
    let velocity = s
        .world
        .physics
        .world
        .velocity_at_point(s.base(0).unwrap().id.body(), pos)
        .unwrap()
        + Vec2::new(speed, 0.).rotate_radians(m.angle);
    if !s.pilots[player.index()].on_foot() {
        stand(s, player, -6.3);
    }
    let w = &mut s.world.physics.world;
    assert!(w.set_pose(body, pos, m.angle, true));
    assert!(w.set_velocity(body, velocity, m.angular_velocity, true));
}

pub(super) fn relative(s: &SurfaceSortieState, player: PlayerId) -> Vec2 {
    let m = s.base(0).unwrap().motion;
    (s.spaceling_snapshot(player.index())
        .unwrap()
        .motion
        .position
        - m.position)
        .rotate_radians(-m.angle)
}

pub(super) fn walk(s: &mut SurfaceSortieState, dir: f32, steps: usize) {
    for _ in 0..steps {
        tick(
            s,
            SurfaceSortieAction {
                horizontal: dir,
                ..Default::default()
            },
        );
    }
}

#[test]
fn a_funded_second_restores_five_only_on_the_pilot_and_only_once() {
    let mut s = ready();
    place(&mut s, P1, 0., 0., 0.);
    idle(&mut s, 60);
    assert_eq!(
        care(&s, P1).status,
        CareStatus::FullHealth,
        "{:?} {:?}",
        relative(&s, P1),
        s.spaceling_snapshot(0)
    );
    assert_eq!(energy(&s).spent, 0.);
    s.pilots[0].vitals.as_mut().unwrap().health = 95.;
    let before = project(&s);
    let ship = s.world.ships[0].life;
    idle(&mut s, 30);
    assert_eq!(health(&s), 97.5);
    assert_eq!(care(&s, P1).status, CareStatus::Healing);
    assert!(s.player_hud(0).base.unwrap().contains("healing"));
    let paused = project(&s);
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    s.update_construction(DT);
    assert_eq!(project(&s), paused);
    idle(&mut s, 30);
    assert_eq!(health(&s), 100.);
    assert!((energy(&s).spent - 5.).abs() < 1e-8, "{:?}", energy(&s));
    idle(&mut s, 30);
    assert_eq!(
        care(&s, P1).status,
        CareStatus::FullHealth,
        "{:?} {:?}",
        relative(&s, P1),
        s.spaceling_snapshot(0)
    );
    assert_eq!(care(&s, P1).restored_health, 0.);
    assert_eq!(s.world.ships[0].life, ship);
    assert_eq!(project(&s).integrity, before.integrity);
    assert_eq!(project(&s).stores.unwrap().minerals.spent, 0.);
}

#[test]
fn only_the_owner_can_cross_either_opening_and_healing_stops_at_the_boundary() {
    let initial = ready();
    for sign in [-1., 1.] {
        for actor in [P1, P2] {
            let mut s = initial.clone();
            depart(&mut s, P1);
            place(&mut s, actor, sign * 1.65, -0.02, -sign * 5.);
            s.pilots[actor.index()].vitals.as_mut().unwrap().health = 70.;
            assert_eq!(care(&s, actor).can_enter, actor == P1);
            assert!(!care(&s, actor).inside);
            idle(&mut s, 4);
            assert_eq!(energy(&s).spent, 0.);
            idle(&mut s, 6);
            let at = relative(&s, actor);
            if actor == P2 {
                assert!(at.x * sign > 1.45, "{sign} {at:?}");
                assert_eq!(care(&s, actor).status, CareStatus::OwnerOnly);
                assert_eq!(energy(&s).spent, 0.);
            } else {
                assert!(care(&s, actor).inside, "{sign} {at:?}");
                assert!(health(&s) > 70.);
                walk(&mut s, sign, 42);
                let at = relative(&s, actor);
                assert!(at.x * sign > 1.5, "{sign} {at:?}");
                let paid = energy(&s).spent;
                idle(&mut s, 12);
                assert_eq!(energy(&s).spent, paid);
            }
        }
    }
}

#[test]
fn a_walk_from_level_ground_reaches_the_room() {
    let initial = ready();
    for sign in [-1., 1.] {
        let mut s = initial.clone();
        place(&mut s, P1, 2.5 * sign, -0.36, 0.);
        idle(&mut s, 18);
        let mut entered = false;
        for _ in 0..64 {
            walk(&mut s, -sign, 1);
            if care(&s, P1).inside {
                entered = true;
                break;
            }
        }
        assert!(
            entered,
            "{sign} {:?} {:?}",
            relative(&s, P1),
            s.spaceling_snapshot(0)
        );
    }
}

#[test]
fn a_partial_payment_then_empty_energy_waits_for_fresh_production() {
    let mut s = ready();
    place(&mut s, P1, 0., 0., 0.);
    let id = project(&s).id.unwrap();
    let drain = energy(&s).amount - 2.;
    s.spend_base_resource(id, P1, Resource::Energy, drain)
        .unwrap();
    assert!((energy(&s).amount - 2.).abs() < 1e-8);
    s.pilots[0].vitals.as_mut().unwrap().health = 60.;
    // Run just the consumer to isolate a service interval without credit.
    s.heal_base_occupants(Duration::from_secs(1));
    assert_eq!(health(&s), 62.);
    assert!((care(&s, P1).restored_health - 2.).abs() < 1e-8);
    assert_eq!(energy(&s).amount, 0.);
    s.heal_base_occupants(DT);
    assert_eq!(care(&s, P1).status, CareStatus::WaitingForEnergy);
    assert!(s.player_hud(0).base.unwrap().contains("no energy"));
    assert_eq!(health(&s), 62.);
    idle(&mut s, 1);
    assert_eq!(care(&s, P1).status, CareStatus::Healing);
    assert!((care(&s, P1).restored_health - DT.as_secs_f64()).abs() < 1e-9);
    idle(&mut s, 59);
    assert_eq!(health(&s), 63.);
    assert_eq!(energy(&s).amount, 0.);
    assert_eq!(project(&s).stores.unwrap().minerals.spent, 0.);
}

#[test]
fn the_roof_and_a_straddling_capsule_are_outside() {
    let mut s = ready();
    s.pilots[0].vitals.as_mut().unwrap().health = 50.;
    for (x, y) in [(0., 1.38), (1.10, -0.1), (-1.10, -0.1)] {
        place(&mut s, P1, x, y, 0.);
        idle(&mut s, 3);
        assert!(!care(&s, P1).inside);
        assert_eq!(health(&s), 50.);
        assert_eq!(energy(&s).spent, 0.);
    }
}

#[test]
fn a_pilot_in_the_room_blocks_an_opposing_flag_and_can_leave_after_neutralization() {
    let mut s = ready();
    place(&mut s, P1, 0., 0., 0.);
    stand(&mut s, P2, 6.3);
    idle(&mut s, 330);
    assert!(care(&s, P1).inside);
    assert_eq!(project(&s).owner, Some(P1));
    let claim = s.claim_observation(0, 1).unwrap();
    assert_eq!(claim.status, PlanetClaimStatus::OpposingSurfaceForces);
    assert_eq!(claim.opposition.pilots, 1);
    assert_eq!(claim.neutralizations, 0);
    depart(&mut s, P2);
    s.pilots[0].vitals.as_mut().unwrap().health = 65.;
    idle(&mut s, 1);
    let before = energy(&s).spent;
    assert!(before > 0.);
    // Losing the flag's footing revokes ownership without an enemy capture.
    remove_strip(&mut s, 6., 7.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Neutral);
    assert_eq!(energy(&s).spent, before);
    assert_eq!(care(&s, P1).status, CareStatus::Inactive);
    assert!(care(&s, P1).inside);
    for sign in [-1., 1.] {
        let mut exit = s.clone();
        walk(&mut exit, sign, 42);
        assert!(
            relative(&exit, P1).x * sign > 1.5,
            "{:?}",
            relative(&exit, P1)
        );
        assert_eq!(energy(&exit).spent, before);
    }
}

#[test]
fn moving_doors_follow_the_turning_planet() {
    let mut initial = fixture(Duration::from_secs(1));
    initial.world.planets[0].wrapper_omega = 0.03;
    wait_for(&mut initial, |s| project(s).operational_for(P1));
    idle(&mut initial, 120);
    let start = initial.base(0).unwrap().motion;
    for side in [-1., 1.] {
        let mut s = initial.clone();
        place(&mut s, P1, side * 2.5, -0.36, 0.);
        s.pilots[0].vitals.as_mut().unwrap().health = 65.;
        idle(&mut s, 12);
        for _ in 0..45 {
            walk(&mut s, -side, 1);
            if care(&s, P1).inside {
                break;
            }
        }
        assert!(
            care(&s, P1).inside,
            "{side} {:?} {:?}",
            relative(&s, P1),
            project(&s)
        );
        assert!(health(&s) > 65.);
        idle(&mut s, 15);
        walk(&mut s, side, 45);
        let at = relative(&s, P1);
        assert!(at.x * side > 1.5, "{side} {at:?}");
        let end = s.base(0).unwrap().motion;
        assert!((end.angle - start.angle).abs() > 0.02);
        assert!((end.position - start.position).length() > 1.);
    }
}

pub(super) fn land_inside(s: &mut SurfaceSortieState, hp: f32) -> match_rules::PilotDamageEvent {
    place(s, P1, 0., -0.20, 0.);
    let m = s.base(0).unwrap().motion;
    let id = physics::primary_body(pilot_physics_id(P1));
    let speed = m.linear_velocity - Vec2::Y.rotate_radians(m.angle) * 16.;
    assert!(
        s.world
            .physics
            .world
            .set_velocity(id, speed, m.angular_velocity, true)
    );
    s.pilots[0].vitals.as_mut().unwrap().health = hp;
    idle(s, 1);
    let v = s.pilots[0].vitals.unwrap();
    let hit = v.last_damage.expect("floor impact");
    assert_eq!(hit.cause, match_rules::PilotDamageCause::Impact);
    hit
}

#[test]
fn a_lethal_impact_ends_the_round_before_the_final_build_step() {
    let mut s = building(Duration::from_secs(2));
    idle(&mut s, 118);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 119);
    let mut survivor = s.clone();
    land_inside(&mut s, 1.);
    assert_eq!(
        s.match_outcome(),
        Some(match_rules::MatchOutcome::Winner(P2))
    );
    assert_eq!(s.base(0).unwrap().elapsed, DT * 119);
    assert!(!project(&s).complete && s.base_events().is_empty());
    assert_eq!(energy(&s).spent, 0.);

    land_inside(&mut survivor, 80.);
    assert_eq!(survivor.match_outcome(), None);
    assert!(project(&survivor).operational_for(P1));
    assert_eq!(survivor.base_events()[0].change, BaseChange::Completed);
    assert_eq!(energy(&survivor).credited, 0.);
    assert_eq!(energy(&survivor).spent, 0.);
    idle(&mut survivor, 1);
    assert!(energy(&survivor).spent > 0.);
}

#[test]
fn a_hard_landing_inside_charges_only_the_survivor() {
    let initial = ready();
    for hp in [1., 80.] {
        let mut s = initial.clone();
        let hit = land_inside(&mut s, hp);
        let v = s.pilots[0].vitals.unwrap();
        if hp == 1. {
            assert!(!v.alive());
            assert_eq!(health(&s), 0.);
            assert_eq!(
                s.match_outcome(),
                Some(match_rules::MatchOutcome::Winner(P2))
            );
            assert_eq!(energy(&s).spent, 0.);
            assert!(!care(&s, P1).can_enter);
        } else {
            assert!(v.alive());
            let restored = care(&s, P1).restored_health;
            assert!(
                restored > 0.,
                "{v:?} {:?} {:?} {:?}",
                project(&s),
                relative(&s, P1),
                care(&s, P1)
            );
            assert_eq!(energy(&s).spent, restored);
            assert!((v.health - (hp - hit.amount + restored as f32)).abs() < 1e-5);
        }
    }
}

#[test]
fn an_unfinished_room_a_cut_and_destruction_all_stop_service() {
    let mut s = fixture_at(Duration::from_secs(1), 7.3);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    place(&mut s, P1, 0., 0., 0.);
    s.pilots[0].vitals.as_mut().unwrap().health = 50.;
    idle(&mut s, 20);
    assert_eq!(care(&s, P1).status, CareStatus::Inactive);
    assert!(!care(&s, P1).can_enter);
    assert_eq!(health(&s), 50.);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    assert_eq!(energy(&s).spent, 0.);
    idle(&mut s, 30);
    assert!(energy(&s).spent > 0.);
    let mut lost = s.clone();
    let before = health(&s);
    let spent = energy(&s).spent;
    remove_strip(&mut s, 8., 16.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Unsupported);
    assert_eq!(health(&s), before);
    assert_eq!(energy(&s).spent, spent);
    assert!(!care(&s, P1).can_enter);

    damage::shot(&mut lost, 300., false);
    idle(&mut lost, 2);
    let before = energy(&lost);
    idle(&mut lost, 1);
    assert_eq!(project(&lost).phase, BasePhase::Destroyed);
    assert_eq!(lost.base_losses()[0].lost.energy.spent, before.spent);
    assert!(lost.claim_observation(0, 0).unwrap().service.is_none());
}

#[test]
fn takeover_grants_only_the_new_owner_service_and_allows_a_straddling_exit() {
    let mut prior = ready();
    let mut s = prior.clone();
    depart(&mut s, P1);
    stand(&mut s, P2, 6.3);
    wait_for(&mut s, |s| project(s).operational_for(P2));
    assert!(!care(&s, P1).can_enter && care(&s, P2).can_enter);
    place(&mut s, P2, 0., 0., 0.);
    s.pilots[1].vitals.as_mut().unwrap().health = 70.;
    idle(&mut s, 1);
    assert!(care(&s, P2).restored_health > 0.);
    assert_eq!(energy(&s).spent, care(&s, P2).restored_health);

    // Copy only the committed flag into a separate gate fixture. A real
    // attacker cannot complete a capture while the defender is inside.
    place(&mut prior, P1, 1.28, -0.1, 0.);
    prior.pilots[0].vitals.as_mut().unwrap().health = 60.;
    idle(&mut prior, 1);
    prior.claims[0] = s.claims[0].clone();
    prior.world.planets[0].owner_id = Some(1);
    walk(&mut prior, 1., 30);
    assert!(relative(&prior, P1).x > 1.5);
    assert_eq!(health(&prior), 60.);
    assert_eq!(energy(&prior).spent, 0.);
    walk(&mut prior, -1., 58);
    assert!(relative(&prior, P1).x > 1.4);
    assert_eq!(energy(&prior).spent, 0.);
}

#[test]
fn damaged_bases_spend_only_for_the_remaining_health_from_a_full_battery() {
    let mut s = ready();
    damage::falling_piece(&mut s, 0.25, 12.);
    idle(&mut s, 6000);
    let hurt = project(&s).integrity.unwrap();
    assert!(hurt < 100.);
    assert_eq!(energy(&s).amount, 100.);
    place(&mut s, P1, 0., 0., 0.);
    s.pilots[0].vitals.as_mut().unwrap().health = 99.96875;
    idle(&mut s, 1);
    assert_eq!(health(&s), 100.);
    assert_eq!(energy(&s).amount, 99.96875);
    assert_eq!(energy(&s).spent, 0.03125);
    assert_eq!(project(&s).integrity, Some(hurt));
    let observed: serde_json::Value =
        serde_json::from_slice(&SurfaceSortieScenario::observe(&s).payload).unwrap();
    let service = &observed["players"][0]["planet_claims"][0]["service"];
    assert_eq!(service["can_enter"], true);
    assert_eq!(service["inside"], true);
    assert_eq!(service["restored_health"], 0.03125);
    let fresh = fixture(BASE_BUILD_TIME);
    assert!(fresh.claim_observation(0, 0).unwrap().service.is_none());
    assert_eq!(health(&fresh), 100.);
}

#[test]
fn closing_a_scaffold_blocks_the_owner_and_a_hostile_occupant_never_draws_energy() {
    let mut s = building(Duration::from_secs(3));
    place(&mut s, P1, 1.72, -0.03, -4.);
    idle(&mut s, 10);
    assert!(relative(&s, P1).x > 1.45);
    assert_eq!(care(&s, P1).status, CareStatus::Inactive);
    depart(&mut s, P1);
    // An occupant caught inside as the scaffold finishes can leave it.
    place(&mut s, P2, 0., 0., 0.);
    s.pilots[1].vitals.as_mut().unwrap().health = 72.;
    wait_for(&mut s, |s| project(s).operational_for(P1));
    idle(&mut s, 60);
    assert!(care(&s, P2).inside);
    assert_eq!(care(&s, P2).status, CareStatus::OwnerOnly);
    assert_eq!(s.pilots[1].vitals.unwrap().health, 72.);
    assert_eq!(energy(&s).spent, 0.);
    for _ in 0..36 {
        let action = SurfaceSortieAction {
            horizontal: -1.,
            ..Default::default()
        }
        .encode(P2);
        SurfaceSortieScenario::step(&mut s, &[action], DT);
    }
    assert!(relative(&s, P2).x < -1.5);
    assert_eq!(energy(&s).spent, 0.);
}
