mod assembly;
mod production;
mod service;
mod stores;

use super::*;

const P1: PlayerId = PlayerId::PLAYER_1;
const P2: PlayerId = PlayerId::PLAYER_2;
const DT: Duration = Duration::from_nanos(16_666_667);

fn project(s: &SurfaceSortieState) -> BaseProject {
    s.base_project(0).unwrap()
}

fn claim_step(s: &mut SurfaceSortieState) {
    let actions: Vec<_> = (0..s.player_count())
        .map(|p| {
            let owner = PlayerId::from_index(p).unwrap();
            let claim_held = s.location(p) == PilotLocation::OnFoot
                && s.pilots[p].controls_armed
                && s.world.planets[0].owner_id != Some(p);
            SurfaceSortieAction {
                claim_held,
                ..Default::default()
            }
            .encode(owner)
        })
        .collect();
    SurfaceSortieScenario::step(s, &actions, DT);
}

fn wait_for(s: &mut SurfaceSortieState, condition: impl Fn(&SurfaceSortieState) -> bool) {
    for _ in 0..600 {
        if condition(s) {
            return;
        }
        claim_step(s);
    }
    panic!(
        "project {:?} claim {:?} round {:?}",
        project(s),
        s.claim_observation(0, 0),
        s.match_outcome()
    );
}

#[test]
fn normal_match_commits_once_then_builds_for_thirty_eligible_seconds() {
    let mut s = SurfaceSortieScenario::init_material_match(2);
    assert!(!s.request_base(0));
    assert_eq!(project(&s).phase, BasePhase::WaitingForClaim);
    wait_for(&mut s, |s| s.vehicle_settled(0));
    tick(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        },
    );
    assert_eq!(s.location(0), PilotLocation::OnFoot);
    wait_for(&mut s, |s| {
        s.claim_observation(0, 0).unwrap().phase == PlanetClaimPhase::Raising
    });
    assert_eq!(project(&s).phase, BasePhase::WaitingForClaim);
    assert!(s.base_search(0).is_none());
    assert!(s.base(0).is_none());
    wait_for(&mut s, |s| s.base(0).is_some());
    let id = s.base(0).unwrap().id;
    assert_eq!(project(&s).owner, Some(P1));
    assert_eq!(project(&s).elapsed_seconds, 0.0);
    assert!(!s.complete_base(id) && !s.retire_base(id));
    assert_eq!(s.base_events().len(), 1);
    assert_eq!(s.base_events()[0].change, BaseChange::Started);
    let obs: serde_json::Value =
        serde_json::from_slice(&SurfaceSortieScenario::observe(&s).payload).unwrap();
    assert_eq!(obs["base_events"][0]["id"], id.serial());
    assert_eq!(
        obs["players"][0]["planet_claims"][0]["base"]["id"],
        id.serial()
    );
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    let elapsed = s.base(0).unwrap().elapsed;
    assert_eq!(elapsed, DT);
    s.update_construction(DT);
    assert_eq!(s.base(0).unwrap().elapsed, elapsed);
    let mut replay = s.clone();
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(project(&s), project(&replay));
    idle(&mut s, 1798);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 1799);
    assert!(!project(&s).operational_for(P1));
    assert!(s.base(0).unwrap().scaffold);
    idle(&mut s, 1);
    assert_eq!(s.base(0).unwrap().elapsed, BASE_BUILD_TIME);
    assert!(project(&s).operational_for(P1));
    assert!(!project(&s).operational_for(P2));
    assert_eq!(s.base_events()[0].change, BaseChange::Completed);
    assert_eq!(s.base(0).unwrap().id, id);
    assert_eq!(s.observation(1).planet_claims[0].base, Some(project(&s)));
    idle(&mut replay, 1799);
    assert_eq!(s.base_events(), replay.base_events());
    assert_eq!(project(&s), project(&replay));
    idle(&mut s, 1);
    assert!(s.base_events().is_empty());
    let fresh = SurfaceSortieScenario::init_material_match(2);
    assert_eq!(project(&fresh).id, None);
    assert!(fresh.base_events().is_empty());
    assert_eq!(project(&fresh).elapsed_seconds, 0.);
}

// Put the ships in flight and one pilot just above the flat side of the
// block planet. Physics must establish all support and the ordinary claim.
fn fixture(required: Duration) -> SurfaceSortieState {
    fixture_at(required, 6.3)
}

fn fixture_at(required: Duration, y: f32) -> SurfaceSortieState {
    let mut s = setup(required);
    idle(&mut s, 1);
    stand(&mut s, P1, y);
    s
}

fn setup(required: Duration) -> SurfaceSortieState {
    let mut s = SurfaceSortieScenario::init_material(42, 2);
    s.enable_pilot_combat();
    s.enable_match_rules();
    s.enable_base_construction(required);
    s.world.planets[0].wrapper_omega = 0.;
    for (i, ship) in s.world.ships.iter_mut().enumerate() {
        ship.position = Vec2::new(0., if i == 0 { 530. } else { -530. }) - SHIP_PIVOT;
        ship.velocity = Vec2::ZERO;
    }
    s
}

fn stand(s: &mut SurfaceSortieState, player: PlayerId, y: f32) {
    let position = s.world.planets[0].position + Vec2::new(59.05, y);
    let angle = -std::f32::consts::FRAC_PI_2;
    let actor = SpacelingAssembly::insert(
        &mut s.world.physics.world,
        pilot_physics_id(player),
        position,
        angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    s.pilots[player.index()].set_on_foot(actor);
}

fn building(required: Duration) -> SurfaceSortieState {
    let mut s = fixture(required);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    s
}

#[test]
fn the_flag_and_the_two_pads_can_fail_independently() {
    let mut s = fixture_at(Duration::from_secs(2), 7.3);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    let id = s.base(0).unwrap().id;
    idle(&mut s, 118);
    let before = project(&s);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 119);
    remove_strip(&mut s, 8., 16.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Unsupported);
    assert_eq!(project(&s).owner, Some(P1));
    assert_eq!(project(&s).elapsed_seconds, before.elapsed_seconds);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Operational);
    assert_eq!(s.base(0).unwrap().id, id);
    assert!(s.base(0).unwrap().integrity < 100.);
}

fn remove_strip(s: &mut SurfaceSortieState, left: f32, right: f32) {
    let field = s.world.planet_terrain(0).unwrap();
    let cell = |x| field.local_to_cell(Vec2::new(x, -58.)).unwrap();
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Capsule {
                    start: cell(left),
                    end: cell(right),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
}

#[test]
fn the_opponent_must_clear_the_gate_before_any_site_search() {
    let mut s = fixture(BASE_BUILD_TIME);
    stand(&mut s, P2, -6.3);
    idle(&mut s, 300);
    for player in 0..2 {
        let claim = s.claim_observation(0, player).unwrap();
        assert_eq!(claim.status, PlanetClaimStatus::OpposingSurfaceForces);
        assert_eq!(claim.captures, 0);
        assert_eq!(claim.base.unwrap().phase, BasePhase::WaitingForClaim);
    }
    assert!(s.base_events().is_empty() && s.base_search(0).is_none());
}

#[test]
fn lost_footing_pauses_a_surviving_scaffold_even_on_the_last_step() {
    let mut s = building(Duration::from_secs(2));
    idle(&mut s, 118);
    let b = s.base(0).unwrap();
    remove_strip(&mut s, 6., 7.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Neutral);
    assert_eq!(s.base(0).unwrap().elapsed, b.elapsed);
    assert_eq!(
        s.base_events()[0].change,
        BaseChange::Ownership { previous: Some(P1) }
    );
    damage::falling_piece(&mut s, 0.25, 12.);
    idle(&mut s, 45);
    let hurt = s.base(0).unwrap();
    assert_eq!(hurt.id, b.id);
    assert!(hurt.integrity < b.integrity);
    assert_eq!(hurt.elapsed, b.elapsed);
    wait_for(&mut s, |s| project(s).owner == Some(P1));
    assert_eq!(s.base(0).unwrap().elapsed, b.elapsed);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    assert_eq!(s.base(0).unwrap().id, b.id);
    assert_eq!(s.base(0).unwrap().integrity, hurt.integrity);
}

fn depart(s: &mut SurfaceSortieState, player: PlayerId) {
    let id = physics::primary_body(pilot_physics_id(player));
    let w = &mut s.world.physics.world;
    assert!(w.set_pose(id, Vec2::new(430., 0.), 0., true));
    assert!(w.set_velocity(id, Vec2::ZERO, 0., true));
}

#[test]
fn a_takeover_keeps_the_surviving_frame_and_all_its_work() {
    for complete in [false, true] {
        let mut s = building(BASE_BUILD_TIME);
        if complete {
            idle(&mut s, 1799);
        }
        damage::falling_piece(&mut s, 0.25, 12.);
        idle(&mut s, 90);
        let initial = project(&s);
        assert!(initial.integrity.unwrap() < 100.);
        assert_eq!(initial.complete, complete);
        depart(&mut s, P1);
        stand(&mut s, P2, 6.3);
        wait_for(&mut s, |s| {
            s.claim_observation(0, 1).unwrap().phase == PlanetClaimPhase::Lowering
        });
        assert_eq!(project(&s).owner, Some(P1));
        assert_eq!(project(&s).operational_for(P1), initial.complete);
        wait_for(&mut s, |s| project(s).owner.is_none());
        let neutral = project(&s);
        assert_eq!(neutral.phase, BasePhase::Neutral);
        assert!(!neutral.operational_for(P1) && !neutral.operational_for(P2));
        let saved = neutral.stores.unwrap();
        for store in [saved.energy, saved.minerals] {
            assert_eq!(store.amount > 0., complete);
            assert!(store.amount < store.capacity);
            assert_eq!(store.income_per_second, 0.);
        }
        assert_eq!(s.base_events().len(), 1);
        // The loose fragment can still strike the neutral frame. Account
        // for the exact work right through the handoff.
        let mut remaining = s.base(0).unwrap().remaining_work;
        for _ in 0..300 {
            claim_step(&mut s);
            for hit in s.base_damage() {
                assert_eq!(Some(hit.id), initial.id);
                remaining -= hit.work;
            }
            if project(&s).owner == Some(P2) {
                break;
            }
        }
        assert_eq!(s.claim_observation(0, 1).unwrap().captures, 2);
        let taken = project(&s);
        assert_eq!(taken.id, initial.id);
        assert_eq!(taken.complete, initial.complete);
        assert_eq!(taken.elapsed_seconds, neutral.elapsed_seconds);
        let handed_over = taken.stores.unwrap();
        assert_eq!(handed_over.energy.amount, saved.energy.amount);
        assert_eq!(handed_over.minerals.amount, saved.minerals.amount);
        assert_eq!(s.base(0).unwrap().remaining_work, remaining);
        assert!(taken.integrity <= initial.integrity);
        assert_eq!(taken.operational_for(P2), initial.complete);
        assert!(!taken.operational_for(P1));
        let event = s.base_events()[0];
        assert_eq!(event.change, BaseChange::Ownership { previous: None });
        assert_eq!(event.owner, Some(P2));
        s.update_construction(DT);
        assert_eq!(s.base_events(), &[event]);
        assert_eq!(project(&s), taken);
        idle(&mut s, 1);
        assert!(s.base_events().is_empty());
        let next = project(&s);
        if complete {
            let stores = next.stores.unwrap();
            for (after, before) in [
                (stores.energy, saved.energy),
                (stores.minerals, saved.minerals),
            ] {
                assert!((after.amount - before.amount - DT.as_secs_f64()).abs() < 1e-9);
            }
        } else {
            assert_eq!(next.stores, neutral.stores);
            assert!((next.elapsed_seconds - taken.elapsed_seconds - DT.as_secs_f64()).abs() < 1e-9);
        }
    }
}

// This obstruction participates in clearance queries, with no solver
// response that could move a pilot, the frame or the planet.
fn obstruct(s: &mut SurfaceSortieState, center: Vec2, radius: f32) -> PhysicsId {
    let id = PhysicsId::new(9841);
    let mut block = ColliderSpec::ball(ColliderId::new(id, ColliderRole::PRIMARY, 0), radius);
    let group = physics::base_groups().memberships;
    block.collision_groups = CollisionGroups::new(group, group);
    block.solver_groups = CollisionGroups::new(0, 0);
    assert!(s.world.physics.world.insert_body(
        physics::primary_body(id),
        BodySpec {
            kind: BodyKind::Fixed,
            position: center,
            ..Default::default()
        },
        &[block],
    ));
    id
}

#[test]
fn completion_rechecks_occupied_solids_without_sealing_the_room() {
    let mut s = building(Duration::from_secs(1));
    let b = s.base(0).unwrap();
    let roof = b.motion.position + building::PARTS[3].center.rotate_radians(b.motion.angle);
    let obstacle = obstruct(&mut s, roof, 0.05);
    idle(&mut s, 62);
    assert_eq!(project(&s).phase, BasePhase::ClearanceBlocked);
    assert!(s.base(0).unwrap().scaffold);
    assert!(!project(&s).operational_for(P1));
    assert!(s.world.physics.world.remove_entity(obstacle));
    // A pilot fits inside the existing shell.
    let actor = SpacelingAssembly::insert(
        &mut s.world.physics.world,
        pilot_physics_id(P2),
        b.motion.position,
        b.motion.angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    s.pilots[1].set_on_foot(actor);
    idle(&mut s, 1);
    assert!(project(&s).operational_for(P1));
    assert_eq!(s.base(0).unwrap().id, b.id);
    let pilot = s.spaceling_snapshot(1).unwrap().motion;
    assert!(
        s.base(0)
            .unwrap()
            .contains_pilot(pilot.position, pilot.angle)
    );
}

#[test]
fn destruction_wins_over_completion_then_one_new_id_needs_the_full_time() {
    let mut s = building(Duration::from_secs(2));
    let old = s.base(0).unwrap();
    idle(&mut s, 116);
    damage::shot(&mut s, 300., false);
    idle(&mut s, 2);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 119);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Destroyed);
    assert_eq!(project(&s).owner, Some(P1));
    assert_eq!(s.base_events().len(), 1);
    assert_eq!(s.base_events()[0].change, BaseChange::Destroyed);
    assert!(s.base_search(0).is_none());
    let loss = s.base_losses()[0];
    assert_eq!(loss.last_hit.id, old.id);
    assert!(s.player_hud(0).base.unwrap().contains("destroyed"));
    let center = s.world.planets[0].position;
    let block = obstruct(&mut s, center, 70.);
    for _ in 0..40 {
        idle(&mut s, 1);
        assert!(matches!(project(&s).phase, BasePhase::WaitingForSite(_)));
        assert!(s.base_search(0).unwrap().checked_this_step <= base_sites::BATCH);
        assert!(s.base_events().is_empty());
        assert_eq!(project(&s).elapsed_seconds, 0.);
    }
    assert!(s.base_search(0).unwrap().retry_in > 0);
    assert!(s.world.physics.world.remove_entity(block));
    wait_for(&mut s, |s| s.base(0).is_some());
    let fresh = s.base(0).unwrap();
    assert_ne!(fresh.id, old.id);
    assert_eq!(fresh.integrity, 100.);
    assert_eq!(fresh.elapsed, Duration::ZERO);
    assert_eq!(s.base_events()[0].change, BaseChange::Started);
    s.world.physics.bases.charge(
        old.id,
        s.tick(),
        loss.last_hit.source,
        loss.last_hit.work as f32,
    );
    assert_eq!(s.base(0).unwrap().integrity, 100.);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    idle(&mut s, 118);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 119);
    assert!(!project(&s).complete);
    idle(&mut s, 1);
    assert!(project(&s).operational_for(P1));
    assert_eq!(project(&s).id, Some(fresh.id));
    assert_eq!(s.base_events()[0].change, BaseChange::Completed);
}

#[test]
fn a_frame_outside_the_tilt_limit_keeps_its_place() {
    // In this generated match the local up direction moves out of the
    // support cone. The base keeps its identity while gravity acts on it.
    let mut s = SurfaceSortieScenario::init_material_match(42);
    wait_for(&mut s, |s| s.vehicle_settled(0));
    tick(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        },
    );
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    for _ in 0..1400 {
        if project(&s).support == Some(Support::Tilted) {
            break;
        }
        idle(&mut s, 1);
    }
    let paused = project(&s);
    assert_eq!(paused.support, Some(Support::Tilted));
    assert_eq!(paused.phase, BasePhase::Unsupported);
    assert!(paused.elapsed_seconds > 0.);
    idle(&mut s, 180);
    assert_eq!(project(&s).id, paused.id);
    assert_eq!(project(&s).elapsed_seconds, paused.elapsed_seconds);
    assert_eq!(project(&s).owner, Some(P1));
    assert!(s.base_search(0).is_none());
}

#[test]
fn a_cancelled_raise_leaves_no_project() {
    let mut s = fixture(BASE_BUILD_TIME);
    wait_for(&mut s, |s| {
        s.claim_observation(0, 0).unwrap().phase == PlanetClaimPhase::Raising
    });
    depart(&mut s, P1);
    idle(&mut s, 200);
    assert_eq!(s.claim_observation(0, 0).unwrap().captures, 0);
    assert!(s.base_search(0).is_none() && s.base(0).is_none());
    assert_eq!(project(&s).phase, BasePhase::WaitingForClaim);
}

#[test]
fn a_destroyed_neutral_base_waits_for_a_new_claim() {
    let mut s = building(Duration::from_secs(2));
    let id = s.base(0).unwrap().id;
    remove_strip(&mut s, 6., 7.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Neutral);
    damage::shot(&mut s, 300., false);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Destroyed);
    idle(&mut s, 60);
    assert_eq!(project(&s).phase, BasePhase::WaitingForClaim);
    assert!(s.base_search(0).is_none() && s.base(0).is_none());
    wait_for(&mut s, |s| s.base(0).is_some());
    assert_eq!(project(&s).owner, Some(P1));
    assert_ne!(project(&s).id, Some(id));
    assert_eq!(project(&s).elapsed_seconds, 0.);
}

#[test]
fn the_far_side_ship_holds_up_construction_until_takeoff_on_each_surface() {
    for shape in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        let mut s = SurfaceSortieScenario::init_material_surface(42, 2, shape);
        s.enable_pilot_combat();
        s.enable_match_rules();
        s.enable_base_construction(BASE_BUILD_TIME);
        s.world.planets[0].wrapper_omega = 0.;
        idle(&mut s, 240);
        tick(
            &mut s,
            SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            },
        );
        idle(&mut s, 240);
        let claim = s.claim_observation(0, 0).unwrap();
        assert_eq!(
            claim.status,
            PlanetClaimStatus::OpposingSurfaceForces,
            "{shape:?}"
        );
        assert_eq!(claim.opposition.ships, 1);
        assert_eq!(project(&s).phase, BasePhase::WaitingForClaim);
        assert!(s.base_search(0).is_none() && s.base(0).is_none());

        // The ship is still near the far shore on its first flying step.
        let takeoff = SurfaceSortieAction {
            primary_held: true,
            ..Default::default()
        };
        let claim = SurfaceSortieAction {
            claim_held: true,
            ..Default::default()
        };
        for _ in 0..300 {
            SurfaceSortieScenario::step(&mut s, &[claim.encode(P1), takeoff.encode(P2)], DT);
            let claim = s.claim_observation(0, 0).unwrap();
            assert!(claim.opposition.is_empty());
            if s.base(0).is_some() {
                assert_eq!(claim.owner, Some(P1));
                assert_eq!(claim.captures, 1);
                assert_eq!(s.base_events()[0].change, BaseChange::Started);
                break;
            }
            if claim.owner.is_none() {
                assert!(s.base_search(0).is_none());
            }
        }
        assert!(s.base(0).is_some(), "{shape:?}: {:?}", project(&s));
        wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
        assert_eq!(project(&s).owner, Some(P1));
        assert!(s.match_outcome().is_none());
    }
}
