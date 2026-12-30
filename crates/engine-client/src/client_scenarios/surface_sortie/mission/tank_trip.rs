//! Both human seats take the tanks their own outposts actually paid for on
//! two different moving planets. Only launcher settings and input can change
//! this match. The HUD pictures use the same journey as the gamepad test.
use super::base_trip::{pause, start, state};
use super::*;
use crate::input::{GameKey, GamepadSeatInput as Pad, SharedGamepadInput};
use engine_common::DirtMode;
use scenario_spacewars::{
    surface_sortie::{LandingPhase, TankJob, TankProduction, TransferResult},
    tanks::TankLease,
};

const DT: Duration = Duration::from_nanos(16_666_667);
const TRANSFER: [GameKey; 2] = [GameKey::P1Reverse, GameKey::P2Reverse];
const BRAKE: [GameKey; 2] = [GameKey::P1Brake, GameKey::P2Brake];
const CLAIM: [GameKey; 2] = [GameKey::SurfaceClaim, GameKey::P2ZoomIn];

fn neutral() -> Pad {
    Pad {
        connected: true,
        ..Pad::default()
    }
}

struct Drivers {
    input: ClientInput,
    pads: Option<SharedGamepadInput>,
}

impl Drivers {
    fn new(gamepads: bool) -> Self {
        let pads = SharedGamepadInput::default();
        Self {
            input: ClientInput::new(pads.clone()),
            pads: gamepads.then_some(pads),
        }
    }

    /// Send either both seats' keys or two assigned gamepads through the
    /// normal mapper, including on the step following a change of vehicle.
    fn hold(&mut self, game: &mut dyn ClientScenario, ticks: usize, keys: &[GameKey], pad: Pad) {
        if let Some(pads) = &self.pads {
            pads.borrow_mut().replace_seats([pad.clone(), pad]);
        } else {
            for &key in keys {
                self.input.press(key);
            }
        }
        for _ in 0..ticks {
            let actions = game.map_input(&mut self.input, false);
            game.step(&actions, DT);
        }
        for &key in keys {
            self.input.release(key);
        }
    }

    fn wait(&mut self, game: &mut dyn ClientScenario, ticks: usize) {
        self.hold(game, ticks, &[], neutral());
    }

    fn transfer(&mut self, game: &mut dyn ClientScenario) {
        self.hold(
            game,
            1,
            &TRANSFER,
            Pad {
                east: true,
                ..neutral()
            },
        );
    }

    fn transfer_seat(&mut self, game: &mut dyn ClientScenario, seat: usize) {
        if let Some(pads) = &self.pads {
            let mut both = [neutral(), neutral()];
            both[seat].east = true;
            pads.borrow_mut().replace_seats(both);
            let actions = game.map_input(&mut self.input, false);
            game.step(&actions, DT);
        } else {
            self.hold(game, 1, &[TRANSFER[seat]], neutral());
        }
    }

    fn brake(&mut self, game: &mut dyn ClientScenario, ticks: usize) {
        self.hold(
            game,
            ticks,
            &BRAKE,
            Pad {
                dpad_down: true,
                ..neutral()
            },
        );
    }

    fn claim(&mut self, game: &mut dyn ClientScenario, ticks: usize) {
        self.hold(
            game,
            ticks,
            &CLAIM,
            Pad {
                dpad_up: true,
                ..neutral()
            },
        );
    }

    fn meet_guards(&mut self, game: &mut dyn ClientScenario) -> [TankJob; 2] {
        let both = |game: &dyn ClientScenario| [0, 1].map(|i| state(game).observation(i));
        for _ in 0..600 {
            if both(game)
                .iter()
                .all(|p| p.landing.phase == LandingPhase::Landed)
            {
                break;
            }
            self.wait(game, 1);
        }
        self.transfer(game);
        assert!(
            both(game)
                .iter()
                .all(|p| p.location == PilotLocation::OnFoot)
        );
        self.wait(game, 1);
        self.claim(game, 240);
        let production = |game: &dyn ClientScenario| {
            [0, 2].map(|home| state(game).tank_production(home).unwrap())
        };
        for _ in 0..7200 {
            if production(game)
                .iter()
                .all(|p| matches!(p, TankProduction::Assigned { .. }))
            {
                break;
            }
            self.wait(game, 1);
        }
        let jobs = production(game).map(|p| {
            let TankProduction::Assigned { job, owner } = p else {
                panic!("{p:?}")
            };
            assert_eq!(job.payer, owner);
            let base = state(game).base_project(job.home).unwrap();
            assert!(base.operational_for(owner));
            assert_eq!(base.id, Some(job.base));
            let paid = base.stores.unwrap().expenses;
            assert_eq!((paid.tank_minerals, paid.tank_energy), (50., 25.));
            assert_eq!(
                state(game).tank_snapshot(job.id).unwrap().lease,
                TankLease::Ai
            );
            job
        });
        // Both pilots start near their tanks. Walk left to put P1 closer
        // to the ship hatch while P2 still has the tank prompt.
        self.hold(
            game,
            6,
            &[GameKey::P1TurnLeft, GameKey::P2TurnLeft],
            Pad {
                dpad_left: true,
                ..neutral()
            },
        );
        self.wait(game, 24);
        assert_eq!(
            state(game).player_hud(0).prompt.unwrap().title,
            "At your hatch"
        );
        assert_eq!(
            state(game).player_hud(1).prompt.unwrap().title,
            "At your tank's hatch"
        );
        self.hold(
            game,
            5,
            &[GameKey::P1TurnRight, GameKey::P2TurnRight],
            Pad {
                dpad_right: true,
                ..neutral()
            },
        );
        self.wait(game, 24);
        jobs
    }
}

pub(crate) fn visit(
    dirt: DirtMode,
    gamepads: bool,
    mut picture: impl FnMut(&str, &dyn ClientScenario),
) {
    use GameKey::*;
    let mut settings = Settings::default();
    settings.material_combat.loose_dirt = true;
    settings.material_combat.dirt_mode = dirt;
    let game = &mut *start(7, &settings);
    let original = [0, 1].map(|i| state(game).observation(i));
    let mut drivers = Drivers::new(gamepads);
    let jobs = drivers.meet_guards(game);
    let tanks = |game: &dyn ClientScenario| jobs.map(|j| state(game).tank_snapshot(j.id).unwrap());
    let prompt = |game: &dyn ClientScenario, title: &str| {
        for seat in 0..2 {
            let hud = state(game).player_hud(seat);
            assert_eq!(
                hud.prompt.as_ref().map(|p| p.title.as_str()),
                Some(title),
                "{seat}: {hud:?}"
            );
        }
    };
    prompt(game, "At your tank's hatch");
    picture("tank-hatches", game);
    let before = state(game).terrain_diagnostics();
    drivers.transfer(game);
    let held = || Pad {
        east: true,
        dpad_right: true,
        right_trigger: 1.,
        ..neutral()
    };
    let held_keys = [
        P1Reverse,
        P2Reverse,
        P1TurnRight,
        P2TurnRight,
        TerrainDrill,
        P2Cannon,
    ];
    drivers.hold(game, 13, &held_keys, held());
    prompt(game, "Release controls");
    assert_eq!(
        state(game).terrain_diagnostics().physics_bodies + 2,
        before.physics_bodies
    );
    for (seat, tank) in tanks(game).iter().enumerate() {
        let p = state(game).observation(seat);
        assert_eq!(p.location, PilotLocation::InTank(jobs[seat].id));
        assert_eq!(p.spaceling, original[seat].spaceling);
        assert_eq!(tank.lease, TankLease::Crewed(p.spaceling));
        assert!(tank.command.brake && !tank.command.fire && tank.command.drive == 0.);
        assert!(state(game).spaceling_snapshot(seat).is_none());
        assert_eq!(state(game).player_hud(seat).health.label, "Tank");
    }
    drivers.wait(game, 6);
    drivers.hold(
        game,
        48,
        &[P1TurnRight, P2TurnRight],
        Pad {
            dpad_right: true,
            ..neutral()
        },
    );
    let portrait = Viewport::new(480., 800.);
    let frames = game.render_frames(portrait);
    for (seat, tank) in tanks(game).iter().enumerate() {
        let p = state(game).observation(seat);
        assert_eq!(tank.command.drive, 1.);
        assert_eq!(p.position, tank.assembly.chassis.position);
        assert!(p.ship_available);
        let camera = frames[seat].camera;
        assert!((p.position.x - camera.center.x).hypot(p.position.y - camera.center.y) < 5.);
    }
    picture("tank-driving", game);
    pause(game);
    drivers.hold(
        game,
        1,
        &[P1Reverse, P2Reverse, P1TurnRight, P2TurnRight],
        Pad {
            east: true,
            dpad_right: true,
            ..neutral()
        },
    );
    prompt(game, "Tank moving");
    for seat in 0..2 {
        assert_eq!(
            state(game).observation(seat).last_transfer,
            TransferResult::TankNotSettled
        );
    }
    drivers.wait(game, 4);
    for tank in tanks(game) {
        assert!(!tank.command.brake && tank.command.drive == 0.);
    }

    // Both pads go away while coasting. On reconnect even held fire,
    // drive and exit must wait for a neutral sample.
    if gamepads {
        drivers.hold(game, 4, &[], Pad::default());
        assert!(tanks(game).iter().all(|t| t.command.brake));
        drivers.hold(game, 40, &[], held());
        prompt(game, "Release controls");
        assert!(
            tanks(game)
                .iter()
                .all(|t| t.command.brake && !t.command.fire)
        );
    } else {
        drivers.brake(game, 44);
    }
    drivers.wait(game, 1);
    prompt(game, "In your tank");
    drivers.hold(
        game,
        39,
        &[NesRight, NesDown, P2Wing, P2TurnRight, P2Brake],
        Pad {
            right_stick_x: 1.,
            right_stick_y: -1.,
            ..neutral()
        },
    );
    drivers.brake(game, 22);
    for (seat, key) in ["RB / J", "RB / PgDn"].into_iter().enumerate() {
        let hud = state(game).player_hud(seat);
        assert!(hud.prompt.as_ref().unwrap().detail.contains(key), "{hud:?}");
        assert!(hud.note.contains("R19° Pwr 22"), "{hud:?}");
    }
    picture("tank-aiming", game);
    drivers.hold(
        game,
        1,
        &[TerrainDrill, P2ZoomOut],
        Pad {
            west: true,
            ..neutral()
        },
    );
    assert_eq!(state(game).tank_work().barrel_casts, 2);
    drivers.brake(game, 100);
    drivers.transfer(game);
    drivers.wait(game, 30);
    for (seat, tank) in tanks(game).iter().enumerate() {
        let p = state(game).observation(seat);
        assert_eq!(p.location, PilotLocation::OnFoot);
        assert_eq!(p.pilot_support_planet, Some(jobs[seat].home));
        assert_eq!(p.spaceling, original[seat].spaceling);
        assert_eq!(tank.lease, TankLease::Ai);
    }
    picture("tank-handoff", game);

    // Jump back over the guards as the two rounds land and throw dirt.
    drivers.hold(
        game,
        10,
        &[P1Laser, P1TurnLeft, P2Thrust, P2TurnLeft],
        Pad {
            south: true,
            dpad_left: true,
            ..neutral()
        },
    );
    drivers.hold(
        game,
        31,
        &[P1TurnLeft, P2TurnLeft],
        Pad {
            dpad_left: true,
            ..neutral()
        },
    );
    assert!(state(game).terrain_diagnostics().loose_cells > before.loose_cells);
    picture("tank-return", game);
    drivers.wait(game, 90);
    prompt(game, "At your hatch");
    drivers.transfer(game);
    // A loose dirt clod thrown by the tank shells can settle back into terrain
    // on the exact transfer tick, deferring that seat's transfer by one step
    // (`TransferResult::ExitBlocked`) until the broad-phase index refreshes.
    for seat in 0..2 {
        let p = state(game).observation(seat);
        if p.location == PilotLocation::OnFoot && p.last_transfer == TransferResult::ExitBlocked {
            drivers.wait(game, 1);
            drivers.transfer_seat(game, seat);
        }
    }
    drivers.wait(game, 24);
    for (seat, job) in jobs.into_iter().enumerate() {
        let p = state(game).observation(seat);
        let start = &original[seat];
        assert_eq!(p.location, PilotLocation::Aboard(start.vehicle));
        assert_eq!((p.spaceling, p.transfers), (start.spaceling, 4));
        assert_eq!(
            p.pilot_vitals.unwrap().health,
            start.pilot_vitals.unwrap().health
        );
        assert_eq!(p.ship_health, start.ship_health);
        assert_eq!(
            state(game).tank_production(job.home),
            Some(TankProduction::Assigned {
                job,
                owner: p.owner
            })
        );
    }
    picture("tank-ships", game);
    let fresh = start(7, &settings);
    for job in jobs {
        assert!(state(&*fresh).tank_snapshot(job.id).is_none());
        assert!(
            state(&*fresh)
                .tank_production(job.home)
                .unwrap()
                .occupant()
                .is_none()
        );
    }
}

#[test]
fn two_gamepads_drive_their_outposts_tanks_and_return_to_the_parked_ships() {
    visit(DirtMode::Angular, true, |_, _| {});
}
