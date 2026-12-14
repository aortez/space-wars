//! A real pilot claims the site, then the fixture requests one physical
//! chassis. There is no purchase or automatic scheduling in these matches.
use super::*;
use crate::{
    surface_sortie::surface_forces::SurfaceForceId,
    tanks::{
        AssemblyStatus, ShotBody, TANK_HEALTH, TANK_SETTLE_TIME, TankAssembly, TankCommand,
        TankDamageCause, TankId, TankPhase,
    },
};
mod sites;
pub(super) use sites::fill_ground_registry;
pub(super) use sites::trench;

fn base_ready() -> SurfaceSortieState {
    let mut s = fixture(DT);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    s
}

fn admit(s: &mut SurfaceSortieState, required: Duration) -> TankId {
    let base = s.base(0).unwrap();
    s.try_assemble_tank(base.id, P1, required).unwrap()
}

fn build(s: &SurfaceSortieState, id: TankId) -> TankAssembly {
    let TankPhase::Assembling(build) = s.tank_snapshot(id).unwrap().phase else {
        panic!("already active")
    };
    build
}

pub(super) fn physics_counts(s: &SurfaceSortieState) -> (usize, usize, usize) {
    let w = &s.world.physics.world;
    (w.body_count(), w.collider_count(), w.joint_count())
}

fn defenders(s: &SurfaceSortieState, id: TankId) -> Vec<Allegiance> {
    s.surface_force_observations()
        .into_iter()
        .filter(|f| f.id == SurfaceForceId::Ground(PhysicsId::new(id.entity())) && f.planet == 0)
        .map(|f| f.allegiance)
        .collect()
}

pub(super) fn launch(s: &mut SurfaceSortieState, id: TankId, v: Vec2) {
    for body in s.world.tank_bodies(id).unwrap() {
        assert!(s.world.physics.world.set_velocity(body, v, 0., true));
    }
}

pub(super) fn shoot(s: &mut SurfaceSortieState, id: TankId) {
    let m = s.tank_snapshot(id).unwrap().assembly.chassis;
    let mut shell = DebrisState::new_shell(
        1,
        s.tick(),
        m.position + Vec2::X * 8.,
        m.linear_velocity - Vec2::X * 300.,
        0.,
    );
    shell.inertial_mass = Some(weapons::ROUND_MASS);
    s.world.debris.push(shell);
}

#[test]
fn the_unarmed_frame_holds_the_whole_product_but_no_commands_or_lease() {
    let mut s = base_ready();
    let (bodies, colliders, joints) = physics_counts(&s);
    let stores = project(&s).stores;
    let id = admit(&mut s, Duration::from_secs(5));
    assert_eq!(physics_counts(&s), (bodies + 3, colliders + 3, joints + 2));
    assert_eq!(project(&s).stores, stores);
    let before = s.tank_snapshot(id).unwrap();
    assert_eq!(before.health, TANK_HEALTH);
    assert_eq!(build(&s, id).elapsed, Duration::ZERO);
    assert!(!s.world.command_tank(
        id,
        TankCommand {
            drive: 1.,
            fire: true,
            elevation: 0.2,
            ..Default::default()
        }
    ));
    assert!(!s.world.guard_tank(id));
    assert_eq!(s.request_tank(0, id), TransferResult::VehicleUnavailable);
    let p = &mut s.world.physics;
    assert!(
        !p.tanks
            .lease_to(&mut p.world, id, TankLease::Crewed(s.pilots[0].id))
    );
    assert!(s.world.tank_opponents(id, f32::INFINITY).is_empty());
    assert_eq!(s.tank_snapshot(id).unwrap(), before);
    idle(&mut s, 29);
    assert_eq!(build(&s, id).elapsed, Duration::ZERO);
    let paused = s.tank_snapshot(id);
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(s.tank_snapshot(id), paused);
    idle(&mut s, 60);
    let t = s.tank_snapshot(id).unwrap();
    assert_eq!(t.command, before.command);
    assert!(t.command.brake);
    assert!(build(&s, id).progress() > 0.);
    assert!(defenders(&s, id).is_empty());
    assert!(s.world.tank_guard(id).is_none());
    assert_eq!(s.tank_work().guard_plans, 0);
    assert_eq!(s.world.tank_shots(id).count(), 0);
    assert_eq!(
        s.try_assemble_tank(project(&s).id.unwrap(), P1, DT),
        Err(TankAdmissionError::AlreadyAssigned)
    );
}

fn interrupted(required: Duration) -> (SurfaceSortieState, TankId) {
    let mut s = base_ready();
    let id = admit(&mut s, required);
    idle(&mut s, 70);
    shoot(&mut s, id);
    idle(&mut s, 4);
    let hit = s.tank_snapshot(id).unwrap();
    assert_eq!(hit.last_damage.unwrap().cause, TankDamageCause::Round);
    assert!(hit.health < TANK_HEALTH);
    idle(&mut s, 60);
    let before = build(&s, id);
    assert_eq!(before.status, AssemblyStatus::Working);
    // Push the whole assembly beyond reach, then send it down hard.
    // Only velocity changes. It must bounce, fall and settle on its own.
    launch(&mut s, id, Vec2::X * 24.);
    idle(&mut s, 20);
    assert_eq!(build(&s, id).status, AssemblyStatus::OutOfReach);
    assert_eq!(build(&s, id).elapsed, before.elapsed);
    assert_eq!(
        s.try_assemble_tank(before.site.base, P1, DT),
        Err(TankAdmissionError::AlreadyAssigned)
    );
    launch(&mut s, id, -Vec2::X * 24.);
    let mut settling = 0;
    for _ in 0..180 {
        idle(&mut s, 1);
        let b = build(&s, id);
        if b.status == AssemblyStatus::Working {
            assert!(settling >= 29);
            assert_eq!(b.settled, TANK_SETTLE_TIME);
            assert!(b.elapsed <= before.elapsed + DT);
            break;
        }
        assert_eq!(b.elapsed, before.elapsed);
        settling = if b.status == AssemblyStatus::Settling {
            settling + 1
        } else {
            0
        };
    }
    assert_eq!(build(&s, id).status, AssemblyStatus::Working);
    let landed = s.tank_snapshot(id).unwrap();
    assert!(landed.health < hit.health);
    assert_eq!(landed.last_damage.unwrap().cause, TankDamageCause::Contact);
    (s, id)
}

#[test]
fn activation_changes_only_authority_even_after_a_hit_and_a_hard_landing() {
    // Identical physics, with a longer work requirement in the control.
    let (mut s, id) = interrupted(Duration::from_secs(3));
    let (mut control, other) = interrupted(Duration::from_secs(20));
    assert_eq!(id, other);
    let bodies = s.world.tank_bodies(id);
    let site = build(&s, id).site;
    for _ in 0..190 {
        assert!(defenders(&s, id).is_empty());
        idle(&mut s, 1);
        idle(&mut control, 1);
        let activated = s.tank_snapshot(id).unwrap();
        if activated.phase.operational() {
            assert_eq!(activated.phase.site(), Some(site));
            assert_eq!(s.world.tank_bodies(id), bodies);
            assert_eq!(physics_counts(&s), physics_counts(&control));
            let mut expected = control.tank_snapshot(id).unwrap();
            assert!(!expected.phase.operational());
            expected.phase = activated.phase;
            assert_eq!(activated, expected);
            assert_eq!(defenders(&s, id), [Allegiance::Player(P1)]);
            assert!(s.world.tank_guard(id).is_some());
            assert_eq!(s.world.tank_ids().count(), 1);
            assert_eq!(
                s.try_assemble_tank(site.base, P1, DT),
                Err(TankAdmissionError::AlreadyAssigned)
            );
            idle(&mut s, 12);
            assert_eq!(defenders(&s, id), [Allegiance::Player(P1)]);
            assert!(s.world.command_tank(id, TankCommand::default()));
            return;
        }
    }
    panic!("did not resume: {:?}", build(&s, id));
}

#[test]
fn a_captured_job_starts_its_guard_for_the_current_owner_only() {
    let mut s = base_ready();
    let id = admit(&mut s, Duration::from_secs(6));
    idle(&mut s, 60);
    assert_eq!(s.surface_forces.opposition(0, P2).ground_units, 0);
    depart(&mut s, P1);
    stand(&mut s, P2, 6.3);
    wait_for(&mut s, |s| project(s).owner.is_none());
    let paused = build(&s, id);
    idle(&mut s, 30);
    assert_eq!(build(&s, id).status, AssemblyStatus::Neutral);
    assert_eq!(build(&s, id).elapsed, paused.elapsed);
    wait_for(&mut s, |s| project(s).operational_for(P2));
    assert_eq!(
        s.tank_snapshot(id).unwrap().allegiance,
        Allegiance::Player(P2)
    );
    assert!(defenders(&s, id).is_empty());
    assert_eq!(build(&s, id).elapsed, paused.elapsed);
    let planet = s.world.planets[0];
    let government = s
        .world
        .place_tank(
            planet.position - Vec2::X * (planet.radius + 6.),
            Vec2::X,
            Allegiance::INITIAL_GOVERNMENT,
        )
        .unwrap();
    assert!(
        !s.world
            .tank_opponents(government, f32::INFINITY)
            .iter()
            .any(|o| o.body == ShotBody::Tank(id))
    );
    wait_for(&mut s, |s| s.tank_snapshot(id).unwrap().phase.operational());
    let owner = Allegiance::Player(P2);
    assert_eq!(s.tank_snapshot(id).unwrap().allegiance, owner);
    assert_eq!(defenders(&s, id), [owner]);
    assert!(s.world.tank_guard(id).is_some());
    assert_eq!(
        s.tank_snapshot(government).unwrap().allegiance,
        Allegiance::INITIAL_GOVERNMENT
    );
    let targets: Vec<_> = s
        .world
        .tank_opponents(id, f32::INFINITY)
        .into_iter()
        .map(|o| o.body)
        .collect();
    assert!(targets.contains(&ShotBody::Tank(government)), "{targets:?}");
    assert!(targets.contains(&ShotBody::Ship(0)));
    assert!(!targets.contains(&ShotBody::Ship(1)));
    assert!(!targets.contains(&ShotBody::Spaceling(1)));
}

pub(super) fn destroy(s: &mut SurfaceSortieState, id: TankId) {
    for _ in 0..8 {
        shoot(s, id);
        for _ in 0..15 {
            idle(s, 1);
            if s.tank_losses().iter().any(|loss| loss.id == id) {
                return;
            }
        }
    }
    panic!("tank survived: {:?}", s.tank_snapshot(id));
}

#[test]
fn direct_loss_has_one_identity_and_six_ownerless_pieces() {
    let mut s = base_ready();
    let id = admit(&mut s, Duration::from_secs(20));
    let bodies = s.world.tank_bodies(id).unwrap();
    idle(&mut s, 60);
    assert!(s.world.debris.is_empty());
    destroy(&mut s, id);
    let [loss] = s.tank_losses() else {
        panic!("expected one loss")
    };
    assert_eq!(loss.id, id);
    assert_eq!(loss.allegiance, Allegiance::Player(P1));
    assert_eq!(loss.damage.cause, TankDamageCause::Round);
    assert!(!loss.phase.operational());
    assert_eq!(loss.phase.site().unwrap().base, project(&s).id.unwrap());
    assert!(s.tank_snapshot(id).is_none());
    assert!(s.world.tank_ids().next().is_none());
    assert!(defenders(&s, id).is_empty());
    for body in bodies {
        assert!(s.world.physics.world.motion(body).is_none());
    }
    // Shell impacts leave their own chips. Count the tank's breakup
    // by generation and owner color, just as for a garrison wreck.
    let pieces: Vec<_> = s
        .world
        .debris
        .iter()
        .filter(|p| {
            p.kind == DebrisKind::Fragment
                && p.spawn_tick + 1 == s.tick()
                && p.color.r > 0.95
                && p.color.g < 0.05
        })
        .collect();
    assert_eq!(pieces.len(), 6);
    assert!(
        pieces
            .iter()
            .all(|p| p.owner_id.is_none() && p.fragment_shape.is_some())
    );
    let base = project(&s).id.unwrap();
    assert_eq!(
        s.try_assemble_tank(base, P1, DT),
        Err(TankAdmissionError::QueriesStale)
    );
    idle(&mut s, 1);
    assert!(s.tank_losses().is_empty());
    assert!(s.world.tank_ids().next().is_none());
    assert_eq!(project(&s).stores.unwrap().minerals.spent, 0.);
    // The wreck now participates in the regular clearance pass.
    // Another explicit request must leave every piece where it lies.
    let before = s
        .world
        .debris
        .iter()
        .map(|p| p.position)
        .collect::<Vec<_>>();
    let next = s.try_assemble_tank(base, P1, DT);
    assert_eq!(s.tank_search(0).unwrap().tick, s.tick());
    assert!(s.tank_search(0).unwrap().candidates > 1, "{next:?}");
    if let Ok(next) = next {
        assert_ne!(id, next);
    }
    assert_eq!(
        s.world
            .debris
            .iter()
            .map(|p| p.position)
            .collect::<Vec<_>>(),
        before
    );
}

#[test]
fn overturning_pauses_the_build_but_never_disarms_a_live_defender() {
    use crate::surface_sortie::tests::tank_access_tests::roll_over;
    let mut s = base_ready();
    let id = admit(&mut s, Duration::from_secs(1));
    idle(&mut s, 65);
    let before = build(&s, id);
    assert_eq!(before.status, AssemblyStatus::Working);
    let mut unfinished = s.clone();
    roll_over(&mut unfinished, id);
    let paused = build(&unfinished, id);
    assert_eq!(paused.elapsed, before.elapsed);
    assert_eq!(paused.status, AssemblyStatus::Tilted);
    assert!(defenders(&unfinished, id).is_empty());
    assert_eq!(
        unfinished.try_assemble_tank(before.site.base, P1, DT),
        Err(TankAdmissionError::AlreadyAssigned)
    );

    wait_for(&mut s, |s| s.tank_snapshot(id).unwrap().phase.operational());
    roll_over(&mut s, id);
    assert!(s.tank_snapshot(id).unwrap().phase.operational());
    assert_eq!(defenders(&s, id), [Allegiance::Player(P1)]);
}

#[test]
fn losing_the_ground_stops_work_even_while_riding_a_fragment() {
    let mut s = base_ready();
    let id = admit(&mut s, Duration::from_secs(5));
    service::place(&mut s, P1, 0., 0., 0.);
    idle(&mut s, 90);
    let before = build(&s, id);
    assert_eq!(before.status, AssemblyStatus::Working);
    // Isolate a slab under the wheels, leaving the base's pads untouched.
    sites::trench(&mut s, 2.6, 2.6);
    sites::trench(&mut s, 10., 10.);
    let field = s.world.planet_terrain(0).unwrap();
    let cell = |x| field.local_to_cell(Vec2::new(x, -53.)).unwrap();
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Capsule {
                    start: cell(-2.),
                    end: cell(6.),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    let mut riding = 0;
    for _ in 0..90 {
        idle(&mut s, 1);
        let b = build(&s, id);
        assert_eq!(b.elapsed, before.elapsed);
        if s.tank_snapshot(id).unwrap().support.is_some_and(|c| {
            s.world
                .terrain
                .fragments
                .contains_key(&c.collider.entity.value())
        }) && project(&s).operational_for(P1)
        {
            riding += 1;
            assert_eq!(b.status, AssemblyStatus::Unsupported);
        }
    }
    assert!(
        riding > 10,
        "on the slab for {riding} ticks, {:?} {:?}",
        project(&s).phase,
        build(&s, id)
    );
}
