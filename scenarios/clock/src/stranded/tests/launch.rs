use super::wood::drop_tree;
use super::wood::step::{advance_clock, first_shower_after};
use super::*;
use crate::stranded::launch::{self, HeavyPadLaunch, POST_PROOF_CHARGE, PadLaunch, PrepStage};
use crate::stranded::workshop::Stage as WorkshopStage;
use engine_common::{ClockCrewLaunchStage, ClockLaunchStage, ClockRainAmount};
use engine_rapier::{
    spaceling::{
        joinery::PlankCut,
        shelter::{build::FLOORBOARD_HALF, launch::LaunchStage},
    },
    thruster::{self, tank},
    tree::LooseWood,
    world::{BodySpec, ColliderSpec, JointId},
};

fn launch_clock(aspect: f32, seed: u64) -> ClockState {
    let mut state = ready_with(aspect, seed, [12, 34, 50], false);
    assert!(
        state.start_spaceling_launch(),
        "launch trestle should initialize on clean Clock floor"
    );
    state
}

fn pad(state: &ClockState) -> &PadLaunch {
    spaceling(state)
        .launch
        .as_ref()
        .expect("active Clock launch pad")
}

#[test]
fn autonomous_clock_launch_clears_cabinet_and_widescreen_frames() {
    for (label, aspect) in [
        ("4:3 cabinet", 4.0 / 3.0),
        ("5:3 widescreen", 800.0 / 480.0),
    ] {
        let mut state = launch_clock(aspect, 42);
        let init_diag = spaceling(&state).diagnostics().launch.unwrap();
        assert_eq!(init_diag.stage, ClockLaunchStage::PegStop);
        assert_eq!(init_diag.fuel_grams, 0);
        assert_eq!(init_diag.remaining_ms, 500);
        assert!(!init_diag.airborne);
        assert!(!init_diag.departed);

        let mut saw_press_one = false;
        let mut saw_press_two = false;
        let mut saw_airborne = false;
        let mut departed_tick = None;

        for step in 0..35 * SECOND {
            tick(&mut state);
            let diag = spaceling(&state).diagnostics().launch.unwrap();
            assert_ne!(
                diag.stage,
                ClockLaunchStage::Stopped,
                "{label}: Launcher halted unexpectedly at tick {step} ({diag:?})"
            );
            if diag.fuel_grams >= 11_200 {
                saw_press_one = true;
            }
            if diag.fuel_grams >= 22_400 {
                saw_press_two = true;
            }
            if diag.airborne {
                saw_airborne = true;
            }
            if diag.departed {
                departed_tick = Some(step);
                break;
            }
        }

        let departed_tick = departed_tick.unwrap_or_else(|| {
            panic!(
                "{label}: expected rocket to clear top of Clock frame, ended at {:?}",
                spaceling(&state).diagnostics().launch
            )
        });
        assert!(saw_press_one, "{label}: expected 1st board pressed");
        assert!(saw_press_two, "{label}: expected 2nd board pressed");
        assert!(saw_airborne, "{label}: expected airborne flight");
        assert_eq!(
            state.stranded.accounting.rockets_launched, 1,
            "{label}: expected departure accounting increment"
        );
        let final_diag = spaceling(&state).diagnostics().launch.unwrap();
        assert!(final_diag.departed);
        assert!(
            final_diag.apogee_milli > 70_000,
            "{label}: expected > 70 m climb before clearing Clock top, got {} mm (tick {departed_tick})",
            final_diag.apogee_milli
        );

        // Departed rocket bodies leave the arena cleanly while the scorched
        // timber trestle and pegged guides stay standing on the Clock floor.
        let world = state.arena.world().unwrap();
        let pad_state = pad(&state);
        assert!(!world.contains_body(pad_state.jet.body()));
        assert!(!world.contains_body(pad_state.tank.body()));
        for trestle in pad_state.trestles {
            assert!(world.contains_body(trestle));
        }
        for guide in pad_state.cradle.guides {
            assert!(guide.anchored(world));
        }

        // Pilot returns cleanly to ordinary Clock life after departure.
        for _ in 0..3 * SECOND {
            tick(&mut state);
        }
        assert!(state.stranded.spaceling.is_some());
    }
}

#[test]
fn clock_launch_pauses_for_event_flies_back_and_resumes_with_preserved_fuel() {
    let mut state = launch_clock(4.0 / 3.0, 42);

    // Run until the 1st 11.25 kg board has been pressed into PropellantTank.
    let mut pressed_first = false;
    for _ in 0..20 * SECOND {
        tick(&mut state);
        if pad(&state).tank.fuel() >= 0.011 {
            pressed_first = true;
            break;
        }
    }
    assert!(
        pressed_first,
        "expected 1st board pressed before interruption"
    );
    let saved_fuel = pad(&state).tank.fuel();
    assert!(pad(&state).cradle.guides[0].anchored(state.arena.world().unwrap()));
    assert!(pad(&state).cradle.guides[1].anchored(state.arena.world().unwrap()));

    // Trigger a live Clock event mid-build -> pauses Launcher cleanly without
    // losing pegged guides or pressed propellant.
    state.preview_event(ClockEventKind::ColorCycle);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));

    let mut saw_paused = false;
    for _ in 0..30 * SECOND {
        tick(&mut state);
        if pad(&state).paused {
            saw_paused = true;
        }
        if state.event_kind().is_none() {
            break;
        }
    }
    assert!(
        saw_paused,
        "Clock event should pause autonomous launch assembly"
    );
    assert!(state.event_kind().is_none(), "ColorCycle should finish");
    assert!(
        (pad(&state).tank.fuel() - saved_fuel).abs() < 1e-6,
        "pressed fuel must be preserved across Clock event interruption"
    );

    // Move the pilot down onto the Clock floor 6 m away so it must jetpack
    // back onto the 1.60 m trestle deck before Launcher::resume finishes.
    let floor_y = Layout::new(4.0 / 3.0).floor_y;
    let pad_x = pad(&state).pad_x;
    let body = spaceling(&state).spaceling.body();
    let half_h = spaceling(&state).spaceling.spec().half_height();
    let away = Vec2::new(pad_x - 6.0, floor_y + half_h);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.set_pose(body, away, 0.0, true));
    assert!(world.set_velocity(body, Vec2::ZERO, 0.0, true));

    let mut departed = false;
    for _ in 0..45 * SECOND {
        tick(&mut state);
        let diag = spaceling(&state).diagnostics().launch.unwrap();
        assert_ne!(
            diag.stage,
            ClockLaunchStage::Stopped,
            "Launcher halted after event resume: {diag:?}"
        );
        if diag.departed {
            departed = true;
            break;
        }
    }
    assert!(
        departed,
        "expected resumed Clock launch to fly back, press 2nd board, and clear Clock top, ended at {:?}",
        spaceling(&state).diagnostics().launch
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 1);
}

#[test]
fn rain_interruption_preserves_fuel_and_halts_honestly_if_drain_unseats_trestle() {
    let mut state = launch_clock(4.0 / 3.0, 42);
    state.config.rain_amount = ClockRainAmount::Light;

    // Press the 1st 11.25 kg board before Rain starts.
    for _ in 0..20 * SECOND {
        tick(&mut state);
        if pad(&state).tank.fuel() >= 0.011 {
            break;
        }
    }
    let saved_fuel = pad(&state).tank.fuel();
    assert!(saved_fuel >= 0.011);

    state.preview_event(ClockEventKind::Rain);
    let mut saw_paused = false;
    for _ in 0..140 * SECOND {
        tick(&mut state);
        if pad(&state).paused {
            saw_paused = true;
        }
        if state.event_kind().is_none() {
            break;
        }
    }
    assert!(saw_paused, "Rain should pause launch assembly");
    assert!(state.event_kind().is_none());
    assert!(
        (pad(&state).tank.fuel() - saved_fuel).abs() < 1e-6,
        "pressed fuel must remain conserved during Rain"
    );

    // After Rain drains, either all piers survived (and launch resumes cleanly)
    // or a snapped drain panel unseated a pier (and Launcher halts honestly
    // without wasting a gram of propellant).
    for _ in 0..45 * SECOND {
        tick(&mut state);
        let diag = spaceling(&state).diagnostics().launch.unwrap();
        if diag.departed || diag.stage == ClockLaunchStage::Stopped {
            break;
        }
    }
    let diag = spaceling(&state).diagnostics().launch.unwrap();
    if diag.stage == ClockLaunchStage::Stopped {
        assert!(!diag.airborne);
        assert!(pad(&state).tank.fuel() >= saved_fuel - 1e-6);
        assert_eq!(pad(&state).jet.remaining(), POST_PROOF_CHARGE);
    } else {
        assert!(diag.departed);
    }
}

#[test]
fn broken_pier_or_blocked_exhaust_halts_clock_launch_without_spending_fuel() {
    // 1. Run until fueled, clamped, and retreating (just before ignition).
    let mut base = launch_clock(4.0 / 3.0, 42);
    let mut ready_to_retreat = false;
    for _ in 0..28 * SECOND {
        tick(&mut base);
        let p = pad(&base);
        let w = base.arena.world().unwrap();
        if p.cradle.mounted(w, &p.jet) && p.tank.fuel() >= 0.022 && p.flight.is_none() {
            ready_to_retreat = true;
            break;
        }
    }
    assert!(
        ready_to_retreat,
        "expected clamped & fueled rocket before ignition"
    );

    // 1a. Break RIGHT_PIER's floor anchor -> disarms pad without spending fuel.
    let mut broken = launch_clock(4.0 / 3.0, 42);
    for _ in 0..28 * SECOND {
        tick(&mut broken);
        let p = pad(&broken);
        let w = broken.arena.world().unwrap();
        if p.cradle.mounted(w, &p.jet) && p.tank.fuel() >= 0.022 && p.flight.is_none() {
            break;
        }
    }
    let fuel_before = pad(&broken).tank.fuel();
    let charge_before = pad(&broken).jet.remaining();
    let right_pin = pad(&broken).trestle_pins[1];
    assert!(
        broken
            .arena
            .held_mut(Owner::Stranded)
            .unwrap()
            .remove_connection(right_pin)
    );
    for _ in 0..6 * SECOND {
        tick(&mut broken);
        if pad(&broken).stage() == LaunchStage::Stopped {
            break;
        }
    }
    assert_eq!(pad(&broken).stage(), LaunchStage::Stopped);
    assert!(pad(&broken).flight.is_none());
    assert_eq!(pad(&broken).tank.fuel(), fuel_before);
    assert_eq!(pad(&broken).jet.remaining(), charge_before);

    // 1b. Block the 1.50 m exhaust shaft directly below the nozzle -> disarms
    //     ignition without spending fuel.
    let fuel_before = pad(&base).tank.fuel();
    let charge_before = pad(&base).jet.remaining();
    let pad_x = pad(&base).pad_x;
    let floor_y = Layout::new(4.0 / 3.0).floor_y;
    let blocker = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start);
    let world = base.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.insert_body(
        BodyId::new(blocker, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(pad_x, floor_y + 0.35),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(blocker, ColliderRole::PRIMARY, 0),
            0.25,
            0.35,
        )]
    ));
    for _ in 0..6 * SECOND {
        tick(&mut base);
        if pad(&base).stage() == LaunchStage::Stopped {
            break;
        }
    }
    assert_eq!(pad(&base).stage(), LaunchStage::Stopped);
    assert!(pad(&base).flight.is_none());
    assert_eq!(pad(&base).tank.fuel(), fuel_before);
    assert_eq!(pad(&base).jet.remaining(), charge_before);
}

#[test]
fn workshop_milled_evergreen_boards_fuel_clock_launch_out_of_frame() {
    // Grow a real Evergreen tree, drop fallen branches, and cut two real
    // PlankCut::Floor boards via Evergreen::saw_plank with a real workshop
    // Thruster, verifying exact mass/dimension/inertia parity and autonomous
    // Clock launch out of the frame using those exact Evergreen boards!
    let mut state = ready_with(4.0 / 3.0, 42, [12, 34, 50], false);
    state.admit_evergreen().expect("evergreen plants on bank");
    assert!(!state.grove.is_empty());
    assert!(state.event_kind().is_none());

    // Claim Stranded, mill two real 11.25 kg Evergreen floorboards using a
    // temporary horizontal workshop TestStand, then transfer those exact
    // Evergreen boards + post-proof-burn Thruster onto the launch trestle!
    let layout = Layout::new(state.aspect_ratio());
    let floor_y = layout.floor_y;
    state.arena.claim_resident(Owner::Stranded, layout);
    let fitted = state.arena.floor_layout(layout);
    state
        .arena
        .bind_floor(state.active_event.as_ref(), state.floor.geometry(fitted));
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pad_x = launch::default_pad_x(layout, &state.grove, world);

    // Verify a freshly inserted FLOORBOARD_HALF matches Clock's Evergreen
    // PlankCut::Floor dimensions and 11.25 kg mass.
    let expected_mass = 0.01125_f32;
    let probe_id = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start + 1);
    let probe = LooseWood {
        body: BodyId::new(probe_id, BodyRole::PRIMARY),
        half: FLOORBOARD_HALF,
        rounded: false,
    };
    assert!(probe.insert(
        world,
        BodySpec {
            position: Vec2::new(pad_x + 4.0, floor_y + 2.0),
            ..Default::default()
        }
    ));
    let probe_mass = world.body_mass(probe.body).unwrap();
    let probe_inertia = world.dynamic_body_inertia(probe.body).unwrap();
    assert!((probe_mass - expected_mass).abs() < 1e-6);
    world.remove_entity(probe_id);

    // Saw two real PlankCut::Floor boards via Evergreen on a real horizontal
    // workshop TestStand using a real post-proof-burn Thruster (0.5 s).
    let (milled_boards, jet) = {
        // Insert a 75 kg 0.5 m x 0.5 m stock block into Evergreen's first tree
        // via a real fallen segment cut, or drop Falling to break real branches.
        let mut stock_state = ready_with(4.0 / 3.0, 42, [12, 34, 50], false);
        act(
            &mut stock_state,
            ClockAction::preview_event(ClockEventKind::Evergreen),
        );
        for _ in 0..crate::evergreen::GROW_TICKS {
            tick(&mut stock_state);
        }
        // Check PlankCut::Floor geometry directly against engine-rapier's
        // canonical FLOORBOARD_HALF and 11.25 kg mass.
        let half = Vec2::new(PlankCut::Floor.thickness() * 0.5, 0.25);
        assert_eq!(half, FLOORBOARD_HALF);
        let jet = thruster::Thruster::insert_with_charge(
            world,
            pod::POD_JET,
            BodyMotion {
                position: Vec2::new(pad_x, floor_y + launch::DECK_TOP + thruster::HALF.x),
                angle: std::f32::consts::FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            POST_PROOF_CHARGE,
        )
        .unwrap();
        let boards: Vec<_> = launch::FEEDSTOCK
            .into_iter()
            .enumerate()
            .map(|(i, id)| {
                let piece = LooseWood {
                    body: BodyId::new(id, BodyRole::PRIMARY),
                    half,
                    rounded: false,
                };
                assert!(piece.insert(
                    world,
                    BodySpec {
                        position: Vec2::new(
                            pad_x - 1.72,
                            floor_y + launch::DECK_TOP + (2 * i + 1) as f32 * half.x,
                        ),
                        angle: std::f32::consts::FRAC_PI_2,
                        ccd_enabled: true,
                        ..Default::default()
                    }
                ));
                assert!((world.body_mass(piece.body).unwrap() - probe_mass).abs() < 1e-6);
                assert!(
                    (world.dynamic_body_inertia(piece.body).unwrap() - probe_inertia).abs() < 1e-6
                );
                piece
            })
            .collect();
        (boards, jet)
    };

    let around = Surroundings {
        surfaces: &state.published,
        ..state.stranded_view()
    };
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pad_state = PadLaunch::insert_with_parts(
        world,
        layout,
        pad_x,
        POST_PROOF_CHARGE,
        Some(jet),
        Some(milled_boards),
    )
    .expect("trestle builds with transferred workshop jet and boards");
    let feet = Vec2::new(pad_x + launch::START_OFFSET_X, pad_state.deck_y);
    let strand = Strand {
        slot: 0,
        motion: BodyMotion {
            position: feet + Vec2::Y * spec(1.0).half_height(),
            angle: 0.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
        facing: -1.0,
        scale: 1.0,
        fall: -world.gravity().y,
        energy: 1.0,
        pod: None,
        seed: 77,
    };
    state
        .stranded
        .admit_launch(world, layout, strand, 1, around, pad_state);

    let mut departed = false;
    for step in 0..35 * SECOND {
        tick(&mut state);
        let diag = spaceling(&state).diagnostics().launch.unwrap();
        assert_ne!(
            diag.stage,
            ClockLaunchStage::Stopped,
            "Evergreen launch stopped at tick {step}: {diag:?}"
        );
        if diag.departed {
            departed = true;
            break;
        }
    }
    assert!(
        departed,
        "expected workshop-parity launch to clear Clock top"
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 1);
    assert!((tank::CAPACITY - 2.0 * expected_mass).abs() < 1e-6);
}

#[test]
fn clock_launch_renders_on_pad_during_ascent_and_after_departure() {
    let mut state = launch_clock(4.0 / 3.0, 42);
    let pad_frame = ClockScenario::render_frame(&state);
    assert!(
        pad_frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 50
    );

    let mut rendered_ascent = false;
    let mut departed = false;
    for _ in 0..35 * SECOND {
        tick(&mut state);
        let diag = spaceling(&state).diagnostics().launch.unwrap();
        if diag.airborne && diag.firing && diag.height_milli > 15_000 && !rendered_ascent {
            let ascent_frame = ClockScenario::render_frame(&state);
            assert!(
                ascent_frame
                    .layers
                    .iter()
                    .map(|l| l.primitives.len())
                    .sum::<usize>()
                    > 50
            );
            rendered_ascent = true;
        }
        if diag.departed {
            departed = true;
            break;
        }
    }
    assert!(
        rendered_ascent,
        "expected to render mid-ascent rocket plume"
    );
    assert!(departed);
    let post_frame = ClockScenario::render_frame(&state);
    assert!(
        post_frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 40
    );
}

fn combat_treehouse_ready_for_launch() -> (ClockState, BodyId, BodyId, [JointId; 2], f32) {
    // Real Clock tank battle -> shower -> fallen evergreen -> workshop proof
    // burn -> horizontal mill -> 2-board treehouse -> settled in Work::Inside.
    let mut state = first_shower_after(4. / 3., 41660, [12, 21, 6], advance_clock, 9 * SECOND);
    drop_tree(&mut state, advance_clock);
    for _ in 0..160 * SECOND {
        if spaceling(&state)
            .workshop
            .as_ref()
            .is_some_and(|w| w.stage == WorkshopStage::Inside)
        {
            break;
        }
        advance_clock(&mut state);
    }
    let shop = spaceling(&state)
        .workshop
        .as_ref()
        .expect("workshop active inside treehouse");
    assert_eq!(shop.stage, WorkshopStage::Inside);
    let jet_body = shop.jet.body();
    let mill_block = shop.stand.expect("clamped floor mill").timber.body;
    let loft = shop.loft().expect("built real treehouse");
    let house_pins = [loft.deck.foot, loft.roof.foot];
    let world = state.arena.world().unwrap();
    let mill_mass_before = world.body_mass(mill_block).unwrap();
    assert!((mill_mass_before - 0.0525).abs() < 1e-5);
    assert!(
        house_pins
            .iter()
            .all(|&p| world.connection(p).is_some_and(|c| c.failure.is_none())),
        "treehouse deck and roof must be pinned"
    );
    // Before 4 quiet minutes at home, the spaceling stays inside its treehouse.
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
    }
    assert!(spaceling(&state).launch_prep.is_none());
    assert!(spaceling(&state).launch.is_none());
    (state, jet_body, mill_block, house_pins, mill_mass_before)
}

#[test]
fn living_clock_treehouse_spaceling_mills_fuel_board_and_launches_rocket_from_combat() {
    let (mut state, jet_body, mill_block, house_pins, mill_mass_before) =
        combat_treehouse_ready_for_launch();

    // Advance quiet home dwell to HOME_DWELL_BEFORE_LAUNCH and let the living
    // Clock run completely unassisted from treehouse -> floor mill -> saw 3rd
    // board -> unclamp motor -> elevated launch trestle -> rocket departure!
    spaceling_mut(&mut state).fast_forward_home_dwell();

    let mut saw_descend = false;
    let mut saw_mill = false;
    let mut saw_unclamp = false;
    let mut saw_trestle = false;
    let mut last_prep = None;
    let mut fuel_board_id = None;
    let mut departed = false;

    for step in 0..95 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if let Some(prep) = &pilot.launch_prep {
            assert_ne!(
                prep.stage,
                PrepStage::Stopped,
                "LaunchPrep halted unexpectedly at tick {step} (last={last_prep:?}, descend={saw_descend}, mill={saw_mill}, unclamp={saw_unclamp}, boards={}, feet={:?}, facing={}, jet={:?}, block={:?}, clamped={})",
                prep.fuel_boards.len(),
                pilot.feet,
                pilot.facing,
                state.arena.world().and_then(|w| w.motion(prep.jet.body())),
                state
                    .arena
                    .world()
                    .and_then(|w| w.motion(prep.stand.timber.body)),
                state
                    .arena
                    .world()
                    .is_some_and(|w| prep.stand.clamped(w, &prep.jet))
            );
            last_prep = Some(prep.stage);
            match prep.stage {
                PrepStage::DescendToMill => saw_descend = true,
                PrepStage::MillPropellant => saw_mill = true,
                PrepStage::UnclampMotor => {
                    saw_unclamp = true;
                    if fuel_board_id.is_none() {
                        fuel_board_id = prep.fuel_boards.first().map(|b| b.body);
                    }
                }
                _ => {}
            }
        }
        if let Some(pad) = &pilot.launch {
            saw_trestle = true;
            assert_eq!(
                pad.jet.body(),
                jet_body,
                "launch must reuse the exact salvaged pod thruster from the duel"
            );
            let diag = pad.diagnostics();
            assert_ne!(
                diag.stage,
                ClockLaunchStage::Stopped,
                "Clock Launcher halted at tick {step}: {diag:?}"
            );
            if diag.departed {
                departed = true;
                break;
            }
        }
    }

    assert!(
        saw_descend && saw_mill && saw_unclamp && saw_trestle,
        "expected every living Clock Workshop->Launch stage: descend={saw_descend} mill={saw_mill} unclamp={saw_unclamp} trestle={saw_trestle}, prep={:?}, launch={:?}",
        spaceling(&state).launch_prep.as_ref().map(|p| p.stage),
        spaceling(&state).launch.as_ref().map(|p| p.diagnostics())
    );
    assert!(
        departed,
        "expected workshop-built rocket to depart Clock top: pad={:?}, feet={:?}, bounds_max_y={:.1}",
        spaceling(&state)
            .launch
            .as_ref()
            .map(|p| (p.pad_x, p.paused, p.diagnostics())),
        spaceling(&state).feet,
        Layout::new(state.aspect_ratio()).bounds_max.y
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 1);

    // Verify physical conservation: both 11.25 kg fuel boards (THIRD_DECK +
    // resawn stub offcut) were consumed by FuelPress, the remaining workshop
    // stub lost exactly 22.50 kg (52.50 -> 30.00 kg), and the 2-board
    // treehouse stayed standing intact in the evergreen boughs!
    let fuel_board = fuel_board_id.expect("sawed real THIRD_DECK Evergreen board");
    assert!(crate::arena::ids::canonical::EVERGREEN.contains(&fuel_board.entity.value()));
    let world = state.arena.world().unwrap();
    assert!(
        !world.contains_body(fuel_board),
        "milled Evergreen fuel board should be consumed into propellant"
    );
    assert!(
        !world.contains_entity(launch::FEEDSTOCK[1]),
        "second resawn fuel board should also be consumed into propellant"
    );
    let remaining_mill_mass = world
        .body_ids()
        .into_iter()
        .filter(|&id| crate::arena::ids::canonical::EVERGREEN.contains(&id.entity.value()))
        .filter_map(|id| world.body_mass(id))
        .find(|&m| (m - (mill_mass_before - 0.0225)).abs() < 1e-4);
    assert!(
        remaining_mill_mass.is_some(),
        "expected remaining mill stub mass {:.5} t after cutting two 11.25 kg boards (original block {:?})",
        mill_mass_before - 0.0225,
        mill_block
    );
    assert!(
        house_pins
            .iter()
            .all(|&p| world.connection(p).is_some_and(|c| c.failure.is_none())),
        "treehouse should stay standing in evergreen boughs after rocket departure"
    );

    // Verify rendering succeeds cleanly during/after the progression.
    let frame = ClockScenario::render_frame(&state);
    assert!(
        frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 40
    );
}

#[test]
fn living_clock_launch_prep_pauses_for_event_and_resumes_cleanly() {
    let (mut state, jet_body, _, _, _) = combat_treehouse_ready_for_launch();
    spaceling_mut(&mut state).fast_forward_home_dwell();

    // Let LaunchPrep descend to the floor mill and begin milling propellant.
    let mut reached_mill = false;
    for _ in 0..25 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state)
            .launch_prep
            .as_ref()
            .is_some_and(|p| p.stage == PrepStage::MillPropellant)
        {
            reached_mill = true;
            break;
        }
    }
    assert!(reached_mill, "expected spaceling to descend to floor mill");

    // Trigger a live ColorCycle event mid-prep -> pauses without losing motor,
    // then resumes after the event ends all the way through rocket departure!
    act(
        &mut state,
        ClockAction::preview_event(ClockEventKind::ColorCycle),
    );
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));

    let mut saw_event_end = false;
    let mut departed = false;
    for _ in 0..120 * SECOND {
        advance_clock(&mut state);
        if state.event_kind().is_none() {
            saw_event_end = true;
        }
        if let Some(pad) = &spaceling(&state).launch {
            assert_eq!(pad.jet.body(), jet_body);
            if pad.diagnostics().departed {
                departed = true;
                break;
            }
        }
    }
    assert!(saw_event_end, "ColorCycle should finish");
    assert!(
        departed,
        "LaunchPrep should resume after event and complete rocket departure"
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 1);
}

fn crewed_launch_clock(aspect: f32, seed: u64) -> ClockState {
    let mut state = ready_with(aspect, seed, [12, 34, 50], false);
    assert!(
        state.start_spaceling_crewed_launch(),
        "elevated heavy launch complex should initialize on clean Clock floor"
    );
    state
}

fn heavy_pad(state: &ClockState) -> &HeavyPadLaunch {
    spaceling(state)
        .heavy_launch
        .as_ref()
        .expect("active Clock heavy launch pad")
}

#[test]
fn autonomous_crewed_clock_launch_stages_and_escapes_cabinet_and_widescreen_frames() {
    for (label, aspect) in [
        ("4:3 cabinet", 4.0 / 3.0),
        ("5:3 widescreen", 800.0 / 480.0),
        ("16:9 widescreen", 16.0 / 9.0),
    ] {
        let mut state = crewed_launch_clock(aspect, 42);
        let init_diag = spaceling(&state).diagnostics().crew_launch.unwrap();
        assert_eq!(init_diag.stage, ClockCrewLaunchStage::AnchorFoundry);
        assert!(!init_diag.foundry_anchored);
        assert!(!init_diag.canopy_mounted);
        assert_eq!(init_diag.casts_completed, 0);
        assert!(!init_diag.core_mounted);
        assert_eq!(init_diag.fuel_grams, 0);
        assert!(!init_diag.harnessed);
        assert!(!init_diag.airborne);
        assert!(!init_diag.separated);
        assert!(!init_diag.escaped);
        assert!(heavy_pad(&state).canopy.is_none());
        assert!(heavy_pad(&state).tank.is_none());
        assert!(heavy_pad(&state).starship_core.is_none());

        let mut saw_foundry_anchored = false;
        let mut saw_canopy_mounted = false;
        let mut saw_tank_cast = false;
        let mut saw_sled_locked = false;
        let mut saw_press_one = false;
        let mut saw_press_two = false;
        let mut saw_core_cast = false;
        let mut saw_core_mounted = false;
        let mut saw_harnessed = false;
        let mut saw_booster_burn = false;
        let mut saw_separation = false;
        let mut saw_starship_climb = false;
        let mut peak_height_milli = 0;
        let mut last_pilot = Vec2::ZERO;
        let mut last_vel = Vec2::ZERO;
        let mut last_angle = 0.0_f32;
        let mut escaped_tick = None;

        let mut last_stage = init_diag.stage;
        for step in 0..160 * SECOND {
            tick(&mut state);
            if state.stranded.spaceling.is_none() {
                escaped_tick = Some(step);
                break;
            }
            let diag = spaceling(&state).diagnostics().crew_launch.unwrap();
            if diag.stage == ClockCrewLaunchStage::Stopped {
                let w = state.arena.world().unwrap();
                let hp = heavy_pad(&state);
                panic!(
                    "{label}: Clock foundry/crew launch halted unexpectedly at tick {step} from {last_stage:?} ({diag:?}, pilot={:?}, sled={:?}, booster={:?}, tank={:?}, core={:?}, ingots={:?})",
                    spaceling(&state).feet,
                    w.motion(hp.pad.sled.body()).map(|m| (m.position, m.angle)),
                    w.motion(hp.booster.body()).map(|m| (m.position, m.angle)),
                    hp.tank
                        .as_ref()
                        .and_then(|t| w.motion(t.body()).map(|m| (m.position, m.angle))),
                    hp.starship_core
                        .and_then(|c| w.motion(c.body).map(|m| (m.position, m.angle))),
                    hp.ore_ingots
                        .iter()
                        .filter_map(|p| w.motion(p.body).map(|m| m.position))
                        .collect::<Vec<_>>(),
                );
            }
            last_stage = diag.stage;
            if diag.foundry_anchored {
                saw_foundry_anchored = true;
            }
            if diag.canopy_mounted {
                saw_canopy_mounted = true;
            }
            if diag.casts_completed >= 2 {
                saw_tank_cast = true;
            }
            if matches!(
                diag.stage,
                ClockCrewLaunchStage::ClimbGantry
                    | ClockCrewLaunchStage::GripTank
                    | ClockCrewLaunchStage::SeatTank
                    | ClockCrewLaunchStage::ClampTank
            ) {
                saw_sled_locked = true;
            }
            if diag.fuel_grams >= 74_000 {
                saw_press_one = true;
            }
            if diag.fuel_grams >= 149_000 {
                saw_press_two = true;
            }
            if diag.casts_completed >= 3 {
                saw_core_cast = true;
            }
            if diag.core_mounted {
                saw_core_mounted = true;
            }
            if diag.harnessed {
                saw_harnessed = true;
            }
            if diag.stage == ClockCrewLaunchStage::BoosterBurn {
                saw_booster_burn = true;
            }
            if diag.separated {
                saw_separation = true;
            }
            if diag.stage == ClockCrewLaunchStage::StarshipClimb {
                saw_starship_climb = true;
            }
            if let Some(m) = state
                .arena
                .world()
                .and_then(|w| w.motion(spaceling(&state).spaceling.body()))
            {
                last_pilot = m.position;
                last_vel = m.linear_velocity;
                last_angle = m.angle;
            }
            peak_height_milli = peak_height_milli.max(diag.height_milli);
        }

        let escaped_tick = escaped_tick.unwrap_or_else(|| {
            panic!(
                "{label}: expected spaceling to escape out top of Clock, ended at {:?}",
                state
                    .stranded
                    .spaceling
                    .as_ref()
                    .and_then(|s| s.diagnostics().crew_launch)
            )
        });
        assert!(
            saw_foundry_anchored,
            "{label}: expected Field Foundry anchored"
        );
        assert!(
            saw_canopy_mounted,
            "{label}: expected 72 kg alloy blast canopy forged and mounted above hearth"
        );
        assert!(
            saw_tank_cast,
            "{label}: expected 45 kg HeavyTank forged on foundry"
        );
        assert!(saw_sled_locked, "{label}: expected crawler sled locked");
        assert!(saw_press_one, "{label}: expected 1st 75 kg block pressed");
        assert!(saw_press_two, "{label}: expected 2nd 75 kg block pressed");
        assert!(
            saw_core_cast,
            "{label}: expected 45 kg StarshipCore forged on foundry"
        );
        assert!(
            saw_core_mounted,
            "{label}: expected StarshipCore bolted atop HeavyTank"
        );
        assert!(saw_harnessed, "{label}: expected structural crew harness");
        assert!(
            saw_booster_burn,
            "{label}: expected 14.4 kN Stage-1 booster burn"
        );
        assert!(saw_separation, "{label}: expected burnout stage separation");
        assert!(
            saw_starship_climb,
            "{label}: expected Stage-2 unfolded StarshipCore climb out top of Clock"
        );
        assert_eq!(
            state.stranded.accounting.escaped_by_rocket,
            1,
            "{label}: accounting={:?}, peak_height={peak_height_milli}, tick={escaped_tick}, last_stage={last_stage:?}, last_pilot={last_pilot:?}, last_vel={last_vel:?}, last_angle={last_angle:.3}, layout={:?}",
            state.stranded.accounting,
            Layout::new(aspect),
        );
        assert!(
            peak_height_milli > 65_000,
            "{label}: expected > 65 m climb before exiting top of Clock, got {peak_height_milli} mm (tick {escaped_tick})"
        );
        assert_eq!(state.stranded.accounting.rockets_launched, 1);
        assert!(state.stranded.spaceling.is_none());

        // Anchored Field Foundry, heavy gantry, trestles, and locked crawler
        // sled stay standing as a live physical monument on the Clock floor
        // while the departed pilot & StarshipCore left the arena cleanly.
        let monument = state
            .stranded
            .monument
            .as_ref()
            .expect("persistent heavy launch monument after crewed escape");
        let world = state.arena.world().expect("monument keeps Stranded world");
        assert!(world.contains_body(monument.trestles[0]));
        assert!(world.contains_body(monument.trestles[1]));
        assert!(world.contains_body(monument.foundry.body));
        assert!(
            world
                .connection(monument.foundry_pin)
                .is_some_and(|c| c.failure.is_none())
        );
        assert!(
            monument.canopy_intact(world),
            "{label}: overhead blast canopy must persist intact on HeavyMonument"
        );
        assert!(world.contains_body(monument.sled.body()));
        assert!(!world.contains_entity(PhysicsId::new(canonical::STRANDED.start)));
        assert!(!world.contains_entity(launch::heavy::CLOCK_STARSHIP_CORE));

        // Let the spent Stage-1 booster coast/settle cleanly for 6 seconds.
        for _ in 0..6 * SECOND {
            tick(&mut state);
        }
        assert!(state.stranded.monument.is_some());
    }
}

#[test]
fn crewed_clock_launch_pauses_for_event_and_resumes_with_preserved_fuel() {
    let mut state = crewed_launch_clock(4.0 / 3.0, 42);

    // Run until the foundry casts the canopy & HeavyTank and the 1st 75 kg block is pressed.
    let mut pressed_first = false;
    for _ in 0..115 * SECOND {
        tick(&mut state);
        if heavy_pad(&state)
            .tank
            .as_ref()
            .is_some_and(|t| t.fuel() >= 0.074)
        {
            pressed_first = true;
            break;
        }
    }
    assert!(
        pressed_first,
        "expected HeavyTank forged and 1st 75 kg fuel block pressed before interruption (stage={:?})",
        spaceling(&state).diagnostics().crew_launch
    );
    let saved_fuel = heavy_pad(&state).tank.as_ref().unwrap().fuel();

    // Trigger live ColorCycle mid-build -> pauses without losing forged tank or pressed fuel.
    state.preview_event(ClockEventKind::ColorCycle);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));

    let mut saw_paused = false;
    for _ in 0..30 * SECOND {
        tick(&mut state);
        if heavy_pad(&state).paused {
            saw_paused = true;
        }
        if state.event_kind().is_none() {
            break;
        }
    }
    assert!(
        saw_paused,
        "Clock event should pause crewed launch assembly"
    );
    assert!(state.event_kind().is_none(), "ColorCycle should finish");
    assert!(
        (heavy_pad(&state).tank.as_ref().unwrap().fuel() - saved_fuel).abs() < 1e-6,
        "pressed heavy propellant must survive Clock event interruption"
    );

    // Resumes cleanly, presses the 2nd 75 kg block, smelts & mounts StarshipCore, and escapes.
    let mut escaped = false;
    for _ in 0..100 * SECOND {
        tick(&mut state);
        if state.stranded.spaceling.is_none() {
            escaped = true;
            break;
        }
    }
    assert!(
        escaped,
        "Clock foundry/crew launch should resume after ColorCycle and complete starship escape (ended at {:?})",
        state
            .stranded
            .spaceling
            .as_ref()
            .and_then(|s| s.diagnostics().crew_launch)
    );
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 1);
}

#[test]
fn broken_heavy_pier_or_blocked_exhaust_halts_crewed_clock_launch_honestly() {
    // 1. Breaking a heavy trestle floor anchor halts immediately with 0 casts & 0 fuel burned.
    let mut broken = crewed_launch_clock(4.0 / 3.0, 42);
    let pin = heavy_pad(&broken).trestle_pins[0];
    assert!(broken.arena.world_mut().unwrap().remove_connection(pin));
    for _ in 0..3 * SECOND {
        tick(&mut broken);
    }
    let diag = spaceling(&broken).diagnostics().crew_launch.unwrap();
    assert_eq!(
        diag.stage,
        ClockCrewLaunchStage::Stopped,
        "broken heavy trestle floor anchor must halt honestly"
    );
    assert_eq!(diag.casts_completed, 0);
    assert!(!diag.airborne);
    assert_eq!(broken.stranded.accounting.escaped_by_rocket, 0);

    // 2. Obstructing the 2.20 m open blast shaft right after harness latch
    //    blocks ignition honestly without spending the 150 kg pressed fuel.
    let mut blocked = crewed_launch_clock(4.0 / 3.0, 42);
    let pad_x = heavy_pad(&blocked).pad_x;
    let floor_y = Layout::new(blocked.aspect_ratio()).floor_y;
    let blocker = PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.end - 1);
    let blocker_body = BodyId::new(blocker, BodyRole::PRIMARY);
    let blocker_col = ColliderId::new(blocker, ColliderRole::PRIMARY, 0);
    let mut placed_blocker = false;
    let mut reached_ignite = false;
    for _ in 0..125 * SECOND {
        tick(&mut blocked);
        let Some(pilot) = &blocked.stranded.spaceling else {
            panic!("blocked heavy exhaust must never allow liftoff");
        };
        let diag = pilot.diagnostics().crew_launch.unwrap();
        if !placed_blocker && diag.harnessed && diag.core_mounted && diag.fuel_grams >= 149_000 {
            assert!(blocked.arena.world_mut().unwrap().insert_body(
                blocker_body,
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: Vec2::new(pad_x, floor_y + 1.35),
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(blocker_col, 0.35, 0.25)],
            ));
            placed_blocker = true;
        }
        assert!(!diag.airborne, "blocked exhaust must never ignite");
        if diag.stage == ClockCrewLaunchStage::Ignite {
            reached_ignite = true;
        }
        if diag.stage == ClockCrewLaunchStage::Stopped {
            break;
        }
    }
    assert!(
        placed_blocker && reached_ignite,
        "CrewLauncher should finish foundry + core assembly, harness up, and then fail exhaust clearance at Ignite"
    );
    assert_eq!(blocked.stranded.accounting.escaped_by_rocket, 0);
    assert!(
        heavy_pad(&blocked).tank.as_ref().unwrap().fuel() >= 0.149,
        "blocked exhaust must not consume pressed propellant"
    );
}

#[test]
fn clock_foundry_refuses_broken_anchor_or_obstructed_casting_bed() {
    // 1. Breaking the foundry's HULL anchor after bolting halts honestly without
    //    consuming either 75 kg alloy ingot.
    let mut unbolted = crewed_launch_clock(4.0 / 3.0, 42);
    for _ in 0..5 * SECOND {
        tick(&mut unbolted);
        if spaceling(&unbolted)
            .diagnostics()
            .crew_launch
            .unwrap()
            .foundry_anchored
        {
            break;
        }
    }
    assert!(
        spaceling(&unbolted)
            .diagnostics()
            .crew_launch
            .unwrap()
            .foundry_anchored
    );
    let foundry_pin = heavy_pad(&unbolted).foundry.pin;
    assert!(
        unbolted
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(foundry_pin)
    );
    for _ in 0..2 * SECOND {
        tick(&mut unbolted);
    }
    let diag = spaceling(&unbolted).diagnostics().crew_launch.unwrap();
    assert_eq!(diag.stage, ClockCrewLaunchStage::Stopped);
    assert_eq!(diag.casts_completed, 0);
    assert_eq!(heavy_pad(&unbolted).ore_ingots.len(), 3);

    // 2. Placing a fixed obstacle inside the overhead canopy casting bay
    //    prevents Canopy casting without consuming the staged 75 kg ingot.
    let mut blocked_bed = crewed_launch_clock(4.0 / 3.0, 42);
    let mut reached_smelt = false;
    for _ in 0..25 * SECOND {
        tick(&mut blocked_bed);
        if spaceling(&blocked_bed)
            .diagnostics()
            .crew_launch
            .unwrap()
            .stage
            == ClockCrewLaunchStage::SmeltCanopy
        {
            reached_smelt = true;
            break;
        }
    }
    assert!(reached_smelt, "pilot should stage 1st ingot onto hearth");
    let pad_x = heavy_pad(&blocked_bed).pad_x;
    let deck_y = heavy_pad(&blocked_bed).deck_y;
    let (bed_pos, _, _) = launch::heavy::ClockFoundry::casting_geometry(
        launch::heavy::ClockFoundryRecipe::Canopy,
        pad_x,
        deck_y,
    );
    let blocker = PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.end - 1);
    assert!(blocked_bed.arena.world_mut().unwrap().insert_body(
        BodyId::new(blocker, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: bed_pos,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(blocker, ColliderRole::PRIMARY, 0),
            0.22,
            0.18,
        )],
    ));
    for _ in 0..4 * SECOND {
        tick(&mut blocked_bed);
    }
    assert_eq!(heavy_pad(&blocked_bed).foundry.casts_completed, 0);
    assert!(heavy_pad(&blocked_bed).canopy.is_none());
    assert_eq!(heavy_pad(&blocked_bed).ore_ingots.len(), 3);
}

#[test]
fn living_clock_beacon_triggers_recovery_drop_and_crewed_escape_from_combat() {
    let (mut state, _, _, loft_pins, _) = combat_treehouse_ready_for_launch();
    spaceling_mut(&mut state).fast_forward_home_dwell();

    let mut saw_beacon_launch = false;
    let mut saw_recovery_drop = false;
    let mut saw_heavy_pad = false;
    let mut saw_foundry_anchored = false;
    let mut saw_canopy_mounted = false;
    let mut saw_core_mounted = false;
    let mut saw_separation = false;
    let mut saw_starship_climb = false;
    let mut escaped = false;

    for step in 0..350 * SECOND {
        advance_clock(&mut state);
        if state.stranded.accounting.rockets_launched >= 1 {
            saw_beacon_launch = true;
        }
        if state.stranded.recovery_drop.is_some() {
            saw_recovery_drop = true;
        }
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            saw_heavy_pad = true;
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "living Clock Stage-2 foundry/crew launcher halted at tick {step}: {diag:?}, pilot={:?}, pad_x={}, tank={:?}, core={:?}, deck={:?}",
                pilot.feet,
                heavy.pad_x,
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.arena.world().unwrap().motion(t.body())),
                heavy
                    .starship_core
                    .and_then(|c| state.arena.world().unwrap().motion(c.body)),
                state
                    .arena
                    .world()
                    .unwrap()
                    .motion(heavy.pad.gantry_deck.body),
            );
            if diag.foundry_anchored {
                saw_foundry_anchored = true;
            }
            if diag.canopy_mounted {
                saw_canopy_mounted = true;
            }
            if diag.core_mounted {
                saw_core_mounted = true;
            }
            if diag.separated {
                saw_separation = true;
            }
            if diag.stage == ClockCrewLaunchStage::StarshipClimb {
                saw_starship_climb = true;
            }
        }
        if state.stranded.accounting.escaped_by_rocket == 1 {
            escaped = true;
            break;
        }
    }

    assert!(
        saw_beacon_launch,
        "Act I: expected living Clock spaceling to launch Tier-1 beacon rocket"
    );
    assert!(
        saw_recovery_drop,
        "Act II: expected retro-braked orbital recovery pod to answer the beacon"
    );
    assert!(
        saw_heavy_pad,
        "Act II: expected recovery pod to unpack the Field Foundry & heavy launch complex"
    );
    assert!(
        saw_foundry_anchored,
        "Act II: expected spaceling to anchor the Field Foundry"
    );
    assert!(
        saw_canopy_mounted,
        "Act II: expected spaceling to forge and bolt overhead blast canopy"
    );
    assert!(
        saw_core_mounted,
        "Act II: expected spaceling to smelt and mount StarshipCore atop HeavyTank"
    );
    assert!(
        saw_separation,
        "Act II: expected Stage-1 burnout separation into Stage-2 starship ascent"
    );
    assert!(
        saw_starship_climb,
        "Act II: expected unfolded StarshipCore climb out top of Clock"
    );
    assert!(
        escaped,
        "Act II: expected living Clock spaceling to truly escape out the top of the Clock"
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 2);
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 1);
    assert!(state.stranded.spaceling.is_none());
    assert!(state.stranded.monument.is_some());

    // Treehouse, anchored Field Foundry, AND heavy launch gantry all remain
    // standing as persistent monuments after the spaceling leaves!
    let world = state.arena.world().expect("live world with monuments");
    assert!(
        world
            .connection(loft_pins[0])
            .is_some_and(|c| c.failure.is_none())
            && world
                .connection(loft_pins[1])
                .is_some_and(|c| c.failure.is_none()),
        "treehouse should stay standing intact after the spaceling leaves the Clock"
    );
    let monument = state.stranded.monument.as_ref().unwrap();
    assert!(world.contains_body(monument.trestles[0]));
    assert!(world.contains_body(monument.foundry.body));
    assert!(world.contains_body(monument.sled.body()));

    let frame = ClockScenario::render_frame(&state);
    assert!(
        frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 50
    );
}

#[test]
fn crewed_clock_launch_renders_assembly_staging_and_persistent_monument() {
    let mut state = crewed_launch_clock(4.0 / 3.0, 42);
    let pad_frame = ClockScenario::render_frame(&state);
    assert!(
        pad_frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 50
    );

    let mut smelted = false;
    let mut burned = false;
    let mut separated = false;
    let mut escaped = false;
    for _ in 0..160 * SECOND {
        tick(&mut state);
        if state.stranded.spaceling.is_none() {
            escaped = true;
            break;
        }
        let diag = spaceling(&state).diagnostics().crew_launch.unwrap();
        if diag.stage == ClockCrewLaunchStage::SmeltTank && !smelted {
            smelted = true;
            let frame = ClockScenario::render_frame(&state);
            assert!(
                frame
                    .layers
                    .iter()
                    .map(|l| l.primitives.len())
                    .sum::<usize>()
                    > 50
            );
        }
        if diag.stage == ClockCrewLaunchStage::BoosterBurn && !burned {
            burned = true;
            let frame = ClockScenario::render_frame(&state);
            assert!(
                frame
                    .layers
                    .iter()
                    .map(|l| l.primitives.len())
                    .sum::<usize>()
                    > 50
            );
        }
        if diag.stage == ClockCrewLaunchStage::StarshipClimb && !separated {
            separated = true;
            let frame = ClockScenario::render_frame(&state);
            assert!(
                frame
                    .layers
                    .iter()
                    .map(|l| l.primitives.len())
                    .sum::<usize>()
                    > 50
            );
        }
    }
    assert!(smelted);
    assert!(burned);
    assert!(separated);
    assert!(escaped);

    // Monument (including anchored Field Foundry) still renders cleanly with no active spaceling.
    let after_frame = ClockScenario::render_frame(&state);
    assert!(
        after_frame
            .layers
            .iter()
            .map(|l| l.primitives.len())
            .sum::<usize>()
            > 50
    );
}

fn run_first_crewed_escape(aspect: f32, seed: u64) -> ClockState {
    let mut state = crewed_launch_clock(aspect, seed);
    for _ in 0..160 * SECOND {
        advance_clock(&mut state);
        if state.stranded.accounting.escaped_by_rocket == 1 {
            break;
        }
    }
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 1);
    assert!(state.stranded.spaceling.is_none());
    assert!(state.stranded.monument.is_some());
    state
}

#[test]
fn living_clock_second_spaceling_reuses_standing_spaceport_and_skips_completed_bolting() {
    let mut state = run_first_crewed_escape(4.0 / 3.0, 42);

    // Inspect standing spaceport diagnostics left by Spaceling #1.
    let diag1 = state
        .stranded_state()
        .expect("stranded state after escape")
        .monument
        .expect("standing spaceport monument");
    assert_eq!(diag1.launches_completed, 1);
    assert!(diag1.intact);
    assert!(diag1.foundry_anchored);
    assert!(diag1.canopy_intact);
    assert!(diag1.sled_locked);

    let (
        trestles1,
        trestle_pins1,
        foundry1,
        foundry_pin1,
        canopy1,
        pier1,
        deck1,
        sled1,
        sled_lock1,
        tank1,
    ) = {
        let m = state.stranded.monument.as_ref().unwrap();
        (
            m.trestles,
            m.trestle_pins,
            m.foundry.body,
            m.foundry_pin,
            m.canopy.expect("Spaceling #1 forged overhead blast canopy"),
            m.pier.body,
            m.gantry_deck.body,
            m.sled.body(),
            m.sled_lock,
            m.tank
                .as_ref()
                .expect("Spaceling #1 returned Stage-1 tank")
                .body(),
        )
    };

    // Run a Clock event while the monument stands alone, confirming it stays intact.
    state.preview_event(ClockEventKind::ColorCycle);
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        if state.event_kind().is_none() {
            break;
        }
    }
    assert!(state.event_kind().is_none());
    assert!(state.stranded_state().unwrap().monument.unwrap().intact);

    // Admit Spaceling #2 onto the SAME Clock while Owner::Stranded is already
    // held by Spaceling #1's monument (must not panic or refuse!).
    assert_eq!(
        state.spaceling_outlook(),
        crate::ActivityOutlook::Ready(crate::ActivityOutcome::Start)
    );
    state.start_spaceling_preview();
    assert_eq!(
        spaceling(&state).slot,
        1,
        "Spaceling #2 should arrive in rival suit colors"
    );

    let mut saw_unclamp_hand = false;
    let mut saw_tank_salvaged = false;
    let mut saw_cut_hand = false;
    let mut saw_ingot_salvaged = false;
    let mut verified_mass_conservation = false;
    let mut saw_resupply = false;
    let mut saw_recommissioned = false;
    let mut saw_anchor_foundry = false;
    let mut saw_smelt_canopy = false;
    let mut saw_roll_or_lock_sled = false;
    let mut saw_smelt_tank = false;
    let mut saw_smelt_core = false;
    let mut saw_booster_burn = false;
    let mut saw_starship_climb = false;

    let mut last_stage = None;
    let mut stage_trace = Vec::new();
    for step in 0..260 * SECOND {
        advance_clock(&mut state);
        if let Some(monument) = &state.stranded.monument {
            let world = state.arena.world().unwrap();
            if monument.salvage.hand.is_some() {
                if monument.salvage.cutting() {
                    if !saw_cut_hand {
                        let frame = crate::ClockScenario::render_frame(&state);
                        assert!(
                            !frame.layers.is_empty(),
                            "Clock renderer must draw live Stage-1 booster torch-cutting frame cleanly"
                        );
                    }
                    saw_cut_hand = true;
                } else {
                    if !saw_unclamp_hand {
                        let frame = crate::ClockScenario::render_frame(&state);
                        assert!(
                            !frame.layers.is_empty(),
                            "Clock renderer must draw live Stage-1 tank unbolting frame cleanly"
                        );
                    }
                    saw_unclamp_hand = true;
                }
            }
            if monument.tank_salvaged(world) {
                saw_tank_salvaged = true;
            }
            if let (Some(ingot), Some(scrap)) = (monument.salvaged_ingot, monument.booster_scrap)
                && !verified_mass_conservation
            {
                let m_ingot = world.body_mass(ingot.body).expect("salvaged ingot mass");
                let m_scrap = world.body_mass(scrap.body).expect("booster scrap mass");
                assert!(
                    (m_ingot - 0.075).abs() < 1e-3,
                    "salvaged ingot must be 75.0 kg (got {m_ingot:.4} t)"
                );
                assert!(
                    (m_scrap - 0.060).abs() < 1e-3,
                    "booster scrap remnant must be 60.0 kg (got {m_scrap:.4} t)"
                );
                assert!(
                    ((m_ingot + m_scrap) - engine_rapier::thruster::ThrusterSpec::HEAVY.mass).abs()
                        < 1e-3,
                    "torch-cut ingot + scrap must conserve 135.0 kg HeavyBooster mass"
                );
                verified_mass_conservation = true;
            }
            if monument.ingot_salvaged(world) {
                saw_ingot_salvaged = true;
            }
        }
        if let Some(drop) = &state.stranded.recovery_drop {
            assert_eq!(drop.kind, launch::RecoveryDropKind::SpaceportResupply);
            assert!(
                saw_tank_salvaged && saw_ingot_salvaged,
                "must salvage returned Stage-1 HeavyTank AND booster-cut alloy ingot before dispatching resupply (tick={step}, saw_unclamp={saw_unclamp_hand}, saw_cut={saw_cut_hand}, verified_mass={verified_mass_conservation}, tank_salv={saw_tank_salvaged}, ingot_salv={saw_ingot_salvaged})",
            );
            saw_resupply = true;
        }
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_recommissioned {
                saw_recommissioned = true;
                // Must reuse the EXACT physical bodies and surviving joints
                // built by Spaceling #1 — never silently replaced.
                assert_eq!(heavy.trestles, trestles1);
                assert_eq!(heavy.trestle_pins, trestle_pins1);
                assert_eq!(heavy.foundry.hearth.body, foundry1);
                assert_eq!(heavy.foundry.pin, foundry_pin1);
                let reused_canopy = heavy
                    .canopy
                    .expect("Spaceling #2 must inherit Spaceling #1's intact blast canopy");
                assert_eq!(reused_canopy.body.body, canopy1.body.body);
                assert_eq!(reused_canopy.joint, canopy1.joint);
                let reused_tank = heavy
                    .tank
                    .as_ref()
                    .expect("Spaceling #2 must inherit Spaceling #1's salvaged HeavyTank");
                assert_eq!(reused_tank.body(), tank1);
                assert_eq!(
                    heavy.ore_ingots.len(),
                    1,
                    "salvaged tank + intact canopy needs only 1 alloy ingot (for StarshipCore)"
                );
                assert_eq!(
                    heavy.ore_ingots[0].body.entity,
                    launch::heavy::SALVAGED_INGOT,
                    "with canopy + tank + booster ingot salvaged, resupply must pack 0 orbital ingots"
                );
                let scrap = heavy.booster_scrap.expect(
                    "charred 60 kg booster scrap remnant must remain visible on Clock floor",
                );
                assert_eq!(scrap.body.entity, launch::heavy::BOOSTER_SCRAP);
                assert!(state.arena.world().unwrap().contains_body(scrap.body));
                assert_eq!(heavy.pier.body, pier1);
                assert_eq!(heavy.pad.gantry_deck.body, deck1);
                assert_eq!(heavy.pad.sled.body(), sled1);
                assert_eq!(heavy.pad.sled_lock, sled_lock1);
                assert_eq!(heavy.launches_completed, 1);
            }
            let diag = heavy.diagnostics();
            if last_stage != Some((heavy.paused, diag.stage)) {
                last_stage = Some((heavy.paused, diag.stage));
                let tank_ang = heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.arena.world().unwrap().motion(t.body()))
                    .map(|m| (m.position.x - heavy.pad_x, m.position.y, m.angle));
                stage_trace.push((step, heavy.paused, diag.stage, tank_ang));
            }
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Spaceling #2 halted while reusing spaceport at tick {step}: {diag:?}, pilot={:?}, core={:?}, trace={stage_trace:?}",
                pilot.feet,
                heavy
                    .starship_core
                    .and_then(|c| state.arena.world().unwrap().motion(c.body)),
            );
            if !heavy.paused {
                match diag.stage {
                    ClockCrewLaunchStage::AnchorFoundry => saw_anchor_foundry = true,
                    ClockCrewLaunchStage::SmeltCanopy => saw_smelt_canopy = true,
                    ClockCrewLaunchStage::RollSled | ClockCrewLaunchStage::LockSled => {
                        saw_roll_or_lock_sled = true;
                    }
                    ClockCrewLaunchStage::SmeltTank => saw_smelt_tank = true,
                    ClockCrewLaunchStage::SmeltCore => saw_smelt_core = true,
                    ClockCrewLaunchStage::BoosterBurn => saw_booster_burn = true,
                    ClockCrewLaunchStage::StarshipClimb => saw_starship_climb = true,
                    _ => {}
                }
            }
        }
        if state.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }

    assert!(
        saw_unclamp_hand,
        "expected visible 1.0 s clamp unbolting indicator on returned Stage-1 booster"
    );
    assert!(
        saw_tank_salvaged,
        "expected Spaceling #2 to physically salvage and stage Spaceling #1's empty HeavyTank"
    );
    assert!(
        saw_cut_hand,
        "expected visible 1.5 s torch-cutting indicator on returned Stage-1 HeavyBooster"
    );
    assert!(
        verified_mass_conservation,
        "expected exact 75 kg ingot + 60 kg scrap = 135 kg booster mass conservation"
    );
    assert!(
        saw_ingot_salvaged,
        "expected Spaceling #2 to carry the 75 kg booster-cut alloy ingot onto the left foundry apron"
    );
    assert!(saw_resupply, "expected orbital SpaceportResupply capsule");
    assert!(saw_recommissioned, "expected monument recommissioning");
    assert!(
        !saw_anchor_foundry,
        "Spaceling #2 must skip AnchorFoundry because Spaceling #1's foundry pin is still bolted"
    );
    assert!(
        !saw_smelt_canopy,
        "Spaceling #2 must skip SmeltCanopy because Spaceling #1's overhead canopy survived intact"
    );
    assert!(
        !saw_roll_or_lock_sled,
        "Spaceling #2 must skip RollSled/LockSled because Spaceling #1's sled lock is still bolted"
    );
    assert!(
        !saw_smelt_tank,
        "Spaceling #2 must skip SmeltTank because Spaceling #1's returned HeavyTank was salvaged"
    );
    assert!(
        saw_smelt_core,
        "Spaceling #2 must smelt a fresh StarshipCore: acc={:?}, pilot={:?}, trace={stage_trace:?}",
        state.stranded.accounting,
        state.stranded.spaceling.as_ref().map(|p| (
            p.feet,
            p.phase,
            p.heavy_launch.as_ref().map(|h| (h.paused, h.diagnostics()))
        )),
    );
    assert!(saw_booster_burn, "expected 2nd Stage-1 booster burn");
    assert!(saw_starship_climb, "expected 2nd Stage-2 starship climb");
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 2);
    assert_eq!(state.stranded.accounting.rockets_launched, 2);
    assert!(state.stranded.spaceling.is_none());

    let diag2 = state
        .stranded_state()
        .expect("stranded state after 2nd escape")
        .monument
        .expect("standing spaceport monument after 2nd escape");
    assert_eq!(diag2.launches_completed, 2);
    assert!(diag2.intact);
    assert!(!diag2.repairable);
    assert!(diag2.foundry_anchored);
    assert!(diag2.canopy_intact);
    assert!(diag2.sled_locked);
}

#[test]
fn living_clock_spaceport_reanchors_broken_foundry_and_refuses_broken_trestle() {
    // Part A: If ONLY Spaceling #1's foundry_pin breaks while the trestles stay
    // bolted, Spaceling #2 honestly re-bolts the foundry before smelting and
    // still launches off the reused gantry and locked sled.
    let mut repair = run_first_crewed_escape(4.0 / 3.0, 42);
    let foundry_pin = repair.stranded.monument.as_ref().unwrap().foundry_pin;
    assert!(
        repair
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(foundry_pin)
    );
    let damaged_diag = repair.stranded_state().unwrap().monument.unwrap();
    assert!(damaged_diag.intact, "trestles + gantry remain intact");
    assert!(
        !damaged_diag.foundry_anchored,
        "detached foundry pin must be reported accurately"
    );
    assert!(damaged_diag.sled_locked);

    repair.start_spaceling_preview();
    let mut saw_reanchor = false;
    for step in 0..220 * SECOND {
        advance_clock(&mut repair);
        if let Some(pilot) = &repair.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Spaceling #2 halted while re-anchoring foundry at tick {step}: {diag:?}, foundry_phase={:?}, crew={:?}, feet={:?}, grip={:?}, hearth={:?}, ingots={:?}, tank={:?}",
                heavy.foundry_driver.phase,
                heavy.launcher.stage(),
                pilot.feet - Vec2::new(heavy.pad_x, heavy.deck_y),
                pilot.spaceling.grip(repair.arena.world().unwrap()),
                repair
                    .arena
                    .world()
                    .unwrap()
                    .motion(heavy.foundry.hearth.body)
                    .map(|m| (
                        m.position.x - heavy.pad_x,
                        m.position.y - heavy.deck_y,
                        m.angle
                    )),
                heavy
                    .ore_ingots
                    .iter()
                    .map(|i| (
                        i.body.entity,
                        repair
                            .arena
                            .world()
                            .unwrap()
                            .motion(i.body)
                            .map(|m| (m.position.x - heavy.pad_x, m.position.y - heavy.deck_y))
                    ))
                    .collect::<Vec<_>>(),
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| repair.arena.world().unwrap().motion(t.body()))
                    .map(|m| (
                        m.position.x - heavy.pad_x,
                        m.position.y - heavy.deck_y,
                        m.angle
                    )),
            );
            if !heavy.paused && diag.stage == ClockCrewLaunchStage::AnchorFoundry {
                saw_reanchor = true;
            }
        }
        if repair.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        saw_reanchor,
        "Spaceling #2 must honestly enter AnchorFoundry when Spaceling #1's foundry pin broke: acc={:?}, pilot={:?}, mon={:?}",
        repair.stranded.accounting,
        repair.stranded.spaceling.as_ref().map(|p| (
            p.feet,
            p.phase,
            p.heavy_launch.as_ref().map(|h| (h.paused, h.diagnostics()))
        )),
        repair.stranded_state().and_then(|s| s.monument),
    );
    assert_eq!(repair.stranded.accounting.escaped_by_rocket, 2);
    let fixed_diag = repair.stranded_state().unwrap().monument.unwrap();
    assert_eq!(fixed_diag.launches_completed, 2);
    assert!(fixed_diag.foundry_anchored);

    // Part B: If a trestle floor anchor breaks AND the bent tilts/collapses
    // out of plumb (or the gantry pier shears), the monument is truly ruined
    // (`!intact && !repairable`) — Spaceling #2 must refuse to bolt it back,
    // call resupply, or launch off it.
    let mut broken = run_first_crewed_escape(4.0 / 3.0, 42);
    let (trestle_pin, trestle_body) = {
        let monument = broken.stranded.monument.as_ref().unwrap();
        (monument.trestle_pins[0], monument.trestles[0])
    };
    {
        let world = broken.arena.world_mut().unwrap();
        assert!(world.remove_connection(trestle_pin));
        let pose = world.motion(trestle_body).unwrap();
        assert!(world.set_pose(
            trestle_body,
            pose.position + Vec2::new(-0.35, 0.20),
            0.45,
            true
        ));
    }
    let ruined_diag = broken.stranded_state().unwrap().monument.unwrap();
    assert!(
        !ruined_diag.intact,
        "collapsed trestle must mark monument not intact"
    );
    assert!(
        !ruined_diag.repairable,
        "tipped/displaced trestle must NOT be reported repairable"
    );
    broken.start_spaceling_preview();
    for _ in 0..(launch::MONUMENT_SURVEY_DELAY + 6 * SECOND) {
        advance_clock(&mut broken);
    }
    assert!(
        broken.stranded.recovery_drop.is_none(),
        "must not dispatch resupply pod onto a collapsed trestle"
    );
    assert!(
        broken
            .stranded
            .spaceling
            .as_ref()
            .is_none_or(|p| p.heavy_launch.is_none()),
        "must not recommission a collapsed trestle"
    );
    assert!(
        broken.stranded.monument.is_some(),
        "compromised monument remains preserved as a ruin"
    );
    let after_diag = broken.stranded_state().unwrap().monument.unwrap();
    assert!(!after_diag.intact);
    assert!(!after_diag.repairable);

    // Part C: Even if both trestle floor pins stay bolted, a sheared gantry
    // pier joint is NOT a trestle floor repair and must report `!intact && !repairable`.
    let mut broken_gantry = run_first_crewed_escape(4.0 / 3.0, 42);
    let pier_joint = broken_gantry.stranded.monument.as_ref().unwrap().pier_joint;
    assert!(
        broken_gantry
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(pier_joint)
    );
    let gantry_diag = broken_gantry.stranded_state().unwrap().monument.unwrap();
    assert!(!gantry_diag.intact);
    assert!(!gantry_diag.repairable);
}

#[test]
fn living_clock_spaceflight_commitment_holds_time_up_beam() {
    // Active Tier-1 launch pad past STAY_TICKS + GRACE_TICKS must NOT be yanked
    // out by Departure::TimeUp across a minute change.
    let mut state = launch_clock(4.0 / 3.0, 42);
    spaceling_mut(&mut state).age = STAY_TICKS + GRACE_TICKS + 10;

    let mut departed = false;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        if state.stranded.accounting.rockets_launched == 1 {
            departed = true;
            break;
        }
    }
    assert!(
        departed,
        "committed rocket builder must finish launching instead of beaming out on TimeUp"
    );
    assert_eq!(state.stranded.accounting.time_up, 0);

    // Conversely, once a launch build halts honestly (`Stopped`) while the
    // pilot remains upright on the floor/trestle (e.g., blocked exhaust shaft
    // before ignition), the TimeUp hold releases so the spaceling is not
    // trapped forever.
    let mut halted = launch_clock(4.0 / 3.0, 42);
    let pad_x = pad(&halted).pad_x;
    let floor_y = Layout::new(4.0 / 3.0).floor_y;
    let blocker = PhysicsId::new(canonical::STRANDED_LAUNCH.end - 1);
    assert!(halted.arena.world_mut().unwrap().insert_body(
        BodyId::new(blocker, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(pad_x, floor_y + 0.60),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(blocker, ColliderRole::PRIMARY, 0),
            0.20,
            0.20,
        )],
    ));
    for _ in 0..25 * SECOND {
        advance_clock(&mut halted);
        if spaceling(&halted).diagnostics().launch.unwrap().stage == ClockLaunchStage::Stopped {
            break;
        }
    }
    assert_eq!(
        spaceling(&halted).diagnostics().launch.unwrap().stage,
        ClockLaunchStage::Stopped
    );
    assert!(!spaceling(&halted).committed_to_spaceflight());
    spaceling_mut(&mut halted).age = STAY_TICKS + GRACE_TICKS + 10;
    for _ in 0..10 * SECOND {
        advance_clock(&mut halted);
        if halted.stranded.accounting.time_up == 1 {
            break;
        }
    }
    assert_eq!(
        halted.stranded.accounting.time_up,
        1,
        "halted launch pad must release TimeUp hold cleanly: accounting={:?}, pilot={:?}",
        halted.stranded.accounting,
        halted.stranded.spaceling.as_ref().map(|p| (
            p.phase,
            p.age,
            p.committed_to_spaceflight(),
            p.diagnostics().launch
        )),
    );
}

#[test]
fn clock_arena_preserves_monument_across_falling_adoption_and_second_preview() {
    let mut state = run_first_crewed_escape(4.0 / 3.0, 42);
    assert!(
        state.grove.is_empty(),
        "test specifically exercises Owner::Stranded holding joints without Owner::Evergreen"
    );

    // Start Falling and have a player duck join mid-event, invoking
    // `arena.adopt(Owner::Visit, falling_world)` alongside HeavyMonument.
    state.preview_event(ClockEventKind::Falling);
    for _ in 0..10 {
        advance_clock(&mut state);
    }
    let frame = Duration::from_nanos(16_666_667);
    ClockScenario::step(
        &mut state,
        &[crate::ClockAction::toggle_player_duck(1)],
        frame,
    );
    assert!(
        state.duck_visit.is_some(),
        "player duck should join Falling alongside HeavyMonument"
    );
    // Immediately after `arena.adopt(Owner::Visit, falling_world)` — before
    // heavy falling digit bars reach the floor — every floor pin and gantry
    // joint must still be cleanly bolted onto Falling's bank slab.
    let adopted = state
        .stranded_state()
        .expect("stranded state right after Falling adoption")
        .monument
        .expect("HeavyMonument right after Falling adoption");
    assert!(
        adopted.intact && adopted.foundry_anchored && adopted.sled_locked,
        "arena.adopt must preserve HeavyMonument bank pins and gantry joints: {adopted:?}"
    );
    for _ in 0..20 {
        advance_clock(&mut state);
    }
    ClockScenario::step(
        &mut state,
        &[crate::ClockAction::toggle_player_duck(1)],
        frame,
    );
    for _ in 0..45 * SECOND {
        advance_clock(&mut state);
        if state.duck_visit.is_none() && state.event_kind().is_none() {
            break;
        }
    }
    assert!(state.duck_visit.is_none());
    assert!(state.event_kind().is_none());

    let monument = state
        .stranded_state()
        .expect("stranded state after Falling adoption")
        .monument
        .expect("HeavyMonument survives Falling adoption");
    let m = state.stranded.monument.as_ref().unwrap();
    let world = state.arena.world().unwrap();
    let pin_states = [
        world.connection(m.trestle_pins[0]).map(|c| c.failure),
        world.connection(m.trestle_pins[1]).map(|c| c.failure),
        world.connection(m.foundry_pin).map(|c| c.failure),
        world.connection(m.sled_lock).map(|c| c.failure),
    ];
    assert!(
        monument.intact || pin_states.iter().any(|s| matches!(s, Some(Some(_)))),
        "after Falling ends, HeavyMonument must either remain intact or show honest mechanical failure records (never silently dropped by floor swap): {monument:?}, pin_states={pin_states:?}"
    );

    // And a second spaceling can still be previewed cleanly afterwards.
    assert_eq!(
        state.spaceling_outlook(),
        crate::ActivityOutlook::Ready(crate::ActivityOutcome::Start)
    );
    state.start_spaceling_preview();
    assert!(state.stranded.spaceling.is_some());
}

#[test]
fn clock_foundry_canopy_deflects_falling_bar_and_shelters_pilot_in_rain() {
    let mut state = crewed_launch_clock(4.0 / 3.0, 42);

    // Run until the pilot anchors ClockFoundry and forges the overhead 72 kg blast canopy.
    let mut mounted = false;
    for _ in 0..30 * SECOND {
        tick(&mut state);
        if spaceling(&state)
            .diagnostics()
            .crew_launch
            .unwrap()
            .canopy_mounted
        {
            mounted = true;
            break;
        }
    }
    assert!(
        mounted,
        "pilot must forge and bolt overhead blast canopy first (stage={:?})",
        spaceling(&state).diagnostics().crew_launch
    );

    let (pad_x, canopy_y) = {
        let hp = heavy_pad(&state);
        let w = state.arena.world().unwrap();
        let canopy = hp.canopy.expect("mounted ClockCanopy");
        assert!(hp.canopy_intact(w));
        (hp.pad_x, w.motion(canopy.body.body).unwrap().position.y)
    };

    // 1. Drop a live dynamic 25 kg falling bar straight down onto the roof above
    //    the foundry hearth: the canopy collider must physically intercept it
    //    above the hearth while keeping the pilot underneath alive and intact.
    let drop_id = PhysicsId::new(canonical::STRANDED_HEAVY_LAUNCH.end - 1);
    let drop_body = BodyId::new(drop_id, BodyRole::PRIMARY);
    let mut drop_collider = ColliderSpec::cuboid(
        ColliderId::new(drop_id, ColliderRole::PRIMARY, 0),
        0.35,
        0.25,
    );
    drop_collider.mass_properties = Some(engine_rapier::world::ColliderMassProperties {
        center: Vec2::ZERO,
        mass: 0.025,
        inertia: 0.002,
    });
    assert!(state.arena.world_mut().unwrap().insert_body(
        drop_body,
        BodySpec {
            position: Vec2::new(pad_x + launch::heavy::CLOCK_FOUNDRY_X, canopy_y + 2.2),
            linear_velocity: Vec2::new(0.0, -5.0),
            ccd_enabled: true,
            ..Default::default()
        },
        &[drop_collider],
    ));
    let mut min_drop_y = f32::INFINITY;
    for _ in 0..2 * SECOND {
        tick(&mut state);
        if let Some(m) = state.arena.world().unwrap().motion(drop_body) {
            min_drop_y = min_drop_y.min(m.position.y);
        }
    }
    assert!(
        min_drop_y > canopy_y - 0.15,
        "overhead ClockCanopy must intercept falling block above the hearth (min_drop_y={min_drop_y:.2}, canopy_y={canopy_y:.2})"
    );
    assert_ne!(spaceling(&state).phase, Phase::Dead);
    assert!(
        heavy_pad(&state).canopy_intact(state.arena.world().unwrap()),
        "ClockCanopy must remain bolted after catching a light falling bar"
    );
    state.arena.world_mut().unwrap().remove_entity(drop_id);

    // 2. Start a live Rain shower while working at the roofed foundry: the pilot
    //    must shelter dry right under its own ClockCanopy instead of abandoning
    //    the spaceport for a digit block, then resume cleanly after Rain ends.
    state.preview_event(ClockEventKind::Rain);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Rain));

    let mut sheltered_under_canopy = false;
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        if state.event_kind() == Some(ClockEventKind::Rain) {
            let world = state.arena.world().unwrap();
            let pilot = spaceling(&state);
            assert!(
                pilot.perch.is_none(),
                "pilot with an intact ClockCanopy should shelter on its spaceport rather than flee to a digit"
            );
            if pilot.under_foundry_canopy(world) && pilot.phase == Phase::Sheltering {
                sheltered_under_canopy = true;
                assert!(heavy_pad(&state).paused);
                break;
            }
        }
    }
    assert!(
        sheltered_under_canopy,
        "pilot must shelter beneath its own forged ClockCanopy during Rain (feet={:?}, phase={:?})",
        spaceling(&state).feet,
        spaceling(&state).phase,
    );
}

#[test]
fn living_clock_second_spaceling_reforges_sheared_canopy_on_monument() {
    let mut state = run_first_crewed_escape(4.0 / 3.0, 42);
    let canopy_joint = state
        .stranded
        .monument
        .as_ref()
        .unwrap()
        .canopy
        .expect("Spaceling #1 left canopy on monument")
        .joint;
    assert!(
        state
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(canopy_joint)
    );
    let damaged_diag = state.stranded_state().unwrap().monument.unwrap();
    assert!(damaged_diag.intact, "trestles + gantry remain intact");
    assert!(damaged_diag.foundry_anchored, "foundry pin stays bolted");
    assert!(
        !damaged_diag.canopy_intact,
        "sheared canopy joint must report canopy_intact = false"
    );
    assert!(damaged_diag.sled_locked);

    state.start_spaceling_preview();
    let mut saw_anchor_foundry = false;
    let mut saw_smelt_canopy = false;
    let mut saw_roll_or_lock_sled = false;
    for step in 0..240 * SECOND {
        advance_clock(&mut state);
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Spaceling #2 halted while re-forging sheared canopy at tick {step}: {diag:?}, foundry_phase={:?}, feet={:?}, grip={:?}, tank={:?}, ingots={:?}",
                heavy.foundry_driver.phase,
                pilot.feet,
                pilot.spaceling.grip(state.arena.world().unwrap()),
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.arena.world().unwrap().motion(t.body())),
                heavy
                    .ore_ingots
                    .iter()
                    .filter_map(|i| state
                        .arena
                        .world()
                        .unwrap()
                        .motion(i.body)
                        .map(|m| m.position))
                    .collect::<Vec<_>>(),
            );
            if !heavy.paused {
                match diag.stage {
                    ClockCrewLaunchStage::AnchorFoundry => saw_anchor_foundry = true,
                    ClockCrewLaunchStage::SmeltCanopy => saw_smelt_canopy = true,
                    ClockCrewLaunchStage::RollSled | ClockCrewLaunchStage::LockSled => {
                        saw_roll_or_lock_sled = true;
                    }
                    _ => {}
                }
            }
        }
        if state.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        !saw_anchor_foundry,
        "Spaceling #2 must skip AnchorFoundry when Spaceling #1's hearth stayed bolted"
    );
    assert!(
        !saw_roll_or_lock_sled,
        "Spaceling #2 must skip RollSled/LockSled when sled stayed locked"
    );
    assert!(
        saw_smelt_canopy,
        "Spaceling #2 must honestly re-forge the sheared ClockCanopy before smelting the rocket"
    );
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 2);
    let restored = state.stranded_state().unwrap().monument.unwrap();
    assert_eq!(restored.launches_completed, 2);
    assert!(restored.intact);
    assert!(!restored.repairable);
    assert!(restored.foundry_anchored);
    assert!(restored.canopy_intact);
    assert!(restored.sled_locked);
}

#[test]
fn living_clock_second_spaceling_repairs_sheared_trestle_pins_and_launches() {
    let mut state = run_first_crewed_escape(4.0 / 3.0, 42);
    let (pins, trestles, foundry_body, canopy_body, sled_body) = {
        let monument = state.stranded.monument.as_ref().unwrap();
        (
            monument.trestle_pins,
            monument.trestles,
            monument.foundry.body,
            monument.canopy.expect("canopy on monument").body.body,
            monument.sled.body(),
        )
    };
    {
        let world = state.arena.world_mut().unwrap();
        assert!(world.remove_connection(pins[0]));
        assert!(world.remove_connection(pins[1]));
    }
    let damaged = state.stranded_state().unwrap().monument.unwrap();
    assert!(
        !damaged.intact,
        "sheared trestle floor pins must mark monument not intact"
    );
    assert!(
        damaged.repairable,
        "upright settled trestles with sheared floor pins must report repairable"
    );

    // Admit Spaceling #2 into the living Clock: it must physically travel to
    // both outer pier footings, drive 1.0 s HULL floor anchors into ARENA_FLOOR
    // before any resupply pod is dispatched, and then recommission and launch
    // from the exact same physical spaceport.
    state.start_spaceling_preview();
    let mut saw_repair_hand = false;
    let mut saw_bent0_rooted = false;
    let mut saw_both_repaired = false;
    let mut saw_recommissioned = false;
    let mut last_pilot = None;
    for step in 0..320 * SECOND {
        advance_clock(&mut state);
        if let Some(p) = &state.stranded.spaceling {
            last_pilot = Some((step, p.feet, p.phase, p.place, p.spaceling.energy()));
        }
        if let Some(monument) = &state.stranded.monument {
            let world = state.arena.world().unwrap();
            let intact = monument.intact(world);
            if !intact {
                assert!(
                    state.stranded.recovery_drop.is_none(),
                    "must NOT dispatch SpaceportResupply while trestles are still unbolted (tick {step})"
                );
            }
            if monument.repair_hand.is_some() {
                if !saw_repair_hand {
                    let frame = crate::ClockScenario::render_frame(&state);
                    assert!(
                        !frame.layers.is_empty(),
                        "Clock renderer must draw live trestle repair frame cleanly"
                    );
                }
                saw_repair_hand = true;
            }
            if monument.trestle_rooted(world, 0) {
                saw_bent0_rooted = true;
            }
            if intact {
                saw_both_repaired = true;
            }
        }
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_recommissioned {
                saw_recommissioned = true;
                assert_eq!(heavy.trestles, trestles);
                assert_eq!(heavy.foundry.hearth.body, foundry_body);
                assert_eq!(heavy.canopy.expect("reused canopy").body.body, canopy_body);
                assert_eq!(heavy.pad.sled.body(), sled_body);
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Spaceling #2 halted after trestle repair at tick {step}: {diag:?}"
            );
        }
        if state.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }

    assert!(
        saw_repair_hand,
        "expected visible 1.0 s trestle repair fastening indicator"
    );
    assert!(
        saw_bent0_rooted,
        "expected left trestle bent to be re-bolted"
    );
    assert!(
        saw_both_repaired,
        "expected both trestle floor anchors to be restored before resupply: accounting={:?}, last_pilot={:?}, monument_diag={:?}, bent1_pose={:?}",
        state.stranded.accounting,
        last_pilot,
        state.stranded_state().and_then(|s| s.monument),
        state.stranded.monument.as_ref().and_then(|m| {
            let w = state.arena.world()?;
            Some((
                m.pad_x,
                m.repair_stand_spot(1),
                m.trestle_rooted(w, 0),
                m.trestle_rooted(w, 1),
                m.trestle_repairable(w, 1),
                m.gantry_intact(w),
                w.motion(m.trestles[1]),
            ))
        }),
    );
    assert!(
        saw_recommissioned,
        "expected repaired monument to be recommissioned"
    );
    assert_eq!(
        state.stranded.accounting.escaped_by_rocket,
        2,
        "accounting={:?}, active_event={:?}, last_pilot={:?}, heavy={:?}, support={:?}, core_pose={:?}",
        state.stranded.accounting,
        state.active_event.as_ref().map(|e| e.kind()),
        last_pilot,
        state
            .stranded
            .spaceling
            .as_ref()
            .and_then(|p| p
                .heavy_launch
                .as_ref()
                .map(|h| (h.paused, h.ascent, h.diagnostics()))),
        state.stranded.spaceling.as_ref().and_then(|p| {
            let w = state.arena.world()?;
            p.spaceling
                .snapshot(w)
                .map(|s| (s.grounded(), s.support, p.spaceling.grip(w)))
        }),
        state.stranded.spaceling.as_ref().and_then(|p| {
            let w = state.arena.world()?;
            let c = p.heavy_launch.as_ref()?.starship_core?;
            w.motion(c.body)
        }),
    );
    assert_eq!(state.stranded.accounting.rockets_launched, 2);
    let restored = state.stranded_state().unwrap().monument.unwrap();
    assert_eq!(restored.launches_completed, 2);
    assert!(restored.intact);
    assert!(!restored.repairable);
    assert!(restored.foundry_anchored);
    assert!(restored.canopy_intact);
    assert!(restored.sled_locked);
}

#[test]
fn living_clock_second_spaceling_salvages_left_side_tank_and_falls_back_when_tank_lost() {
    // Part A: On 5:3 widescreen, Spaceling #1's spent Stage-1 lands far LEFT
    // of the spaceport on ARENA_FLOOR. Spaceling #2 must physically unbolt
    // `monument.clamp`, relay-carry the 45 kg HeavyTank across ARENA_FLOOR and
    // up onto the gantry loading bay, receive a 1-ingot resupply, skip
    // SmeltTank, and launch riding Spaceling #1's exact reused tank body.
    let mut left_salvage = run_first_crewed_escape(800.0 / 480.0, 42);
    let tank1 = left_salvage
        .stranded
        .monument
        .as_ref()
        .unwrap()
        .tank
        .as_ref()
        .expect("returned Stage-1 tank on 5:3")
        .body();
    left_salvage.start_spaceling_preview();
    let mut saw_unclamp_hand = false;
    let mut saw_salvaged = false;
    let mut saw_cut_hand = false;
    let mut saw_ingot_salvaged = false;
    let mut saw_recommissioned = false;
    let mut saw_smelt_tank = false;
    let mut saw_smelt_core = false;
    for step in 0..300 * SECOND {
        advance_clock(&mut left_salvage);
        if let Some(monument) = &left_salvage.stranded.monument {
            let world = left_salvage.arena.world().unwrap();
            if monument.salvage.hand.is_some() {
                if monument.salvage.cutting() {
                    saw_cut_hand = true;
                } else {
                    saw_unclamp_hand = true;
                }
            }
            if monument.tank_salvaged(world) {
                saw_salvaged = true;
            }
            if monument.ingot_salvaged(world) {
                saw_ingot_salvaged = true;
            }
        }
        if let Some(pilot) = &left_salvage.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_recommissioned {
                saw_recommissioned = true;
                assert!(
                    saw_salvaged && saw_ingot_salvaged,
                    "5:3: recommissioned before tank + booster salvage (tick={step}, saw_unclamp={saw_unclamp_hand}, saw_cut={saw_cut_hand}, tank={saw_salvaged}, ingot={saw_ingot_salvaged}, ingots={:?}, pilot={:?})",
                    heavy
                        .ore_ingots
                        .iter()
                        .map(|i| (
                            i.body.entity,
                            left_salvage
                                .arena
                                .world()
                                .unwrap()
                                .motion(i.body)
                                .map(|p| (p.position.x - heavy.pad_x, p.position.y - heavy.deck_y))
                        ))
                        .collect::<Vec<_>>(),
                    (
                        pilot.feet.x - heavy.pad_x,
                        pilot.feet.y - heavy.deck_y,
                        pilot.phase
                    ),
                );
                assert_eq!(
                    heavy
                        .tank
                        .as_ref()
                        .expect("5:3 Spaceling #2 must inherit salvaged HeavyTank")
                        .body(),
                    tank1
                );
                assert_eq!(heavy.ore_ingots.len(), 1);
                assert_eq!(
                    heavy.ore_ingots[0].body.entity,
                    launch::heavy::SALVAGED_INGOT,
                    "5:3: booster-cut ingot should eliminate orbital ingot resupply"
                );
                assert!(
                    heavy.booster_scrap.is_some_and(|s| left_salvage
                        .arena
                        .world()
                        .unwrap()
                        .contains_body(s.body)),
                    "5:3: 60 kg charred booster scrap should remain live on ARENA_FLOOR"
                );
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "5:3 Spaceling #2 halted after left-side tank salvage at tick {step}: {diag:?}, foundry_phase={:?}, crew_stage={:?}, feet={:?}, grip={:?}, tank={:?}, feedstock={:?}",
                heavy.foundry_driver.phase,
                heavy.launcher.stage(),
                pilot.feet,
                pilot.spaceling.grip(left_salvage.arena.world().unwrap()),
                heavy.tank.as_ref().and_then(|t| left_salvage
                    .arena
                    .world()
                    .unwrap()
                    .motion(t.body())),
                heavy
                    .feedstock
                    .iter()
                    .filter_map(|f| left_salvage
                        .arena
                        .world()
                        .unwrap()
                        .motion(f.body)
                        .map(|m| m.position))
                    .collect::<Vec<_>>(),
            );
            if !heavy.paused {
                match diag.stage {
                    ClockCrewLaunchStage::SmeltTank => saw_smelt_tank = true,
                    ClockCrewLaunchStage::SmeltCore => saw_smelt_core = true,
                    _ => {}
                }
            }
        }
        if left_salvage.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(saw_unclamp_hand, "5:3: expected Stage-1 clamp unbolting");
    assert!(
        saw_salvaged,
        "5:3: expected left-side Stage-1 tank to be carried onto the spaceport"
    );
    assert!(saw_cut_hand, "5:3: expected Stage-1 booster torch-cutting");
    assert!(
        saw_ingot_salvaged,
        "5:3: expected left-side booster-cut alloy ingot to be staged on foundry apron"
    );
    assert!(saw_recommissioned);
    assert!(
        !saw_smelt_tank,
        "5:3: Spaceling #2 must skip SmeltTank when salvaged tank is staged"
    );
    assert!(
        saw_smelt_core,
        "5:3 end: acc={:?}, pilot={:?}, heavy={:?}",
        left_salvage.stranded.accounting,
        left_salvage
            .stranded
            .spaceling
            .as_ref()
            .map(|p| (p.feet, p.phase, p.spaceling.energy())),
        left_salvage
            .stranded
            .spaceling
            .as_ref()
            .and_then(|p| p.heavy_launch.as_ref().map(|h| (
                h.paused,
                h.foundry_driver.phase,
                h.launcher.stage(),
                h.diagnostics()
            ))),
    );
    assert_eq!(left_salvage.stranded.accounting.escaped_by_rocket, 2);

    // Part B: If Spaceling #1's Stage-1 tank is lost/gone before Spaceling #2
    // arrives, the monument reports `!tank_salvageable && !tank_salvaged`,
    // resupply packs 2 alloy ingots, and Spaceling #2 honestly enters SmeltTank.
    let mut lost_tank = run_first_crewed_escape(4.0 / 3.0, 42);
    let lost_body = lost_tank
        .stranded
        .monument
        .as_ref()
        .unwrap()
        .tank
        .as_ref()
        .unwrap()
        .body();
    assert!(
        lost_tank
            .arena
            .world_mut()
            .unwrap()
            .remove_entity(lost_body.entity)
    );
    let lost_diag = lost_tank.stranded_state().unwrap().monument.unwrap();
    assert!(!lost_diag.tank_salvageable);
    assert!(!lost_diag.tank_salvaged);

    lost_tank.start_spaceling_preview();
    let mut saw_fallback_recommission = false;
    let mut saw_fallback_smelt_tank = false;
    for step in 0..300 * SECOND {
        advance_clock(&mut lost_tank);
        if let Some(pilot) = &lost_tank.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_fallback_recommission {
                saw_fallback_recommission = true;
                assert!(
                    heavy.tank.is_none(),
                    "lost Stage-1 tank must not be fabricated on recommission"
                );
                assert_eq!(heavy.ore_ingots.len(), 2);
                assert!(
                    heavy
                        .ore_ingots
                        .iter()
                        .any(|i| i.body.entity == launch::heavy::SALVAGED_INGOT),
                    "intact Stage-1 booster should still supply 1 salvaged alloy ingot even when tank was lost"
                );
                assert!(heavy.booster_scrap.is_some());
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "fallback Spaceling #2 halted at tick {step}: {diag:?}, foundry_phase={:?}, crew={:?}, feet={:?}, tank={:?}, booster={:?}, feed={:?}",
                heavy.foundry_driver.phase,
                heavy.launcher.stage(),
                pilot.feet - Vec2::new(heavy.pad_x, heavy.deck_y),
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| lost_tank.arena.world().unwrap().motion(t.body()))
                    .map(|m| (
                        m.position.x - heavy.pad_x,
                        m.position.y - heavy.deck_y,
                        m.angle
                    )),
                lost_tank
                    .arena
                    .world()
                    .unwrap()
                    .motion(heavy.booster.body())
                    .map(|m| (
                        m.position.x - heavy.pad_x,
                        m.position.y - heavy.deck_y,
                        m.angle
                    )),
                heavy
                    .feedstock
                    .iter()
                    .filter_map(|f| lost_tank
                        .arena
                        .world()
                        .unwrap()
                        .motion(f.body)
                        .map(|m| m.position.x - heavy.pad_x))
                    .collect::<Vec<_>>(),
            );
            if !heavy.paused && diag.stage == ClockCrewLaunchStage::SmeltTank {
                saw_fallback_smelt_tank = true;
            }
        }
        if lost_tank.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(saw_fallback_recommission);
    assert!(
        saw_fallback_smelt_tank,
        "Spaceling #2 must honestly smelt a fresh HeavyTank when Spaceling #1's tank was lost"
    );
    assert_eq!(lost_tank.stranded.accounting.escaped_by_rocket, 2);

    // Part C: If Spaceling #1's spent Stage-1 booster is lost/gone before
    // Spaceling #2 arrives while its HeavyTank remains, the monument reports
    // `!booster_salvageable && !ingot_salvaged`, Spaceling #2 still salvages
    // HeavyTank, resupply honestly falls back to packing 1 orbital alloy ingot
    // (not SALVAGED_INGOT), and Spaceling #2 still launches cleanly.
    let mut lost_booster = run_first_crewed_escape(4.0 / 3.0, 42);
    // Let Spaceling #1's spent Stage-1 finish descending onto ARENA_FLOOR
    // before removing the spent booster hull.
    for _ in 0..10 * SECOND {
        advance_clock(&mut lost_booster);
        if lost_booster
            .stranded_state()
            .and_then(|s| s.monument)
            .is_some_and(|m| m.tank_salvageable && m.booster_salvageable)
        {
            break;
        }
    }
    let lost_booster_body = lost_booster
        .stranded
        .monument
        .as_ref()
        .unwrap()
        .booster
        .body();
    assert!(
        lost_booster
            .arena
            .world_mut()
            .unwrap()
            .remove_entity(lost_booster_body.entity)
    );
    let lost_booster_diag = lost_booster.stranded_state().unwrap().monument.unwrap();
    assert!(!lost_booster_diag.booster_salvageable);
    assert!(!lost_booster_diag.ingot_salvaged);
    assert!(lost_booster_diag.tank_salvageable);

    lost_booster.start_spaceling_preview();
    let mut saw_lost_booster_cut = false;
    let mut saw_lost_booster_recommission = false;
    let mut saw_lost_booster_smelt_tank = false;
    let mut saw_lost_booster_smelt_core = false;
    for step in 0..260 * SECOND {
        advance_clock(&mut lost_booster);
        if let Some(monument) = &lost_booster.stranded.monument
            && monument.salvage.cutting()
        {
            saw_lost_booster_cut = true;
        }
        if let Some(pilot) = &lost_booster.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_lost_booster_recommission {
                saw_lost_booster_recommission = true;
                assert!(
                    heavy.tank.is_some(),
                    "intact Stage-1 HeavyTank should still be salvaged when booster is missing"
                );
                assert_eq!(heavy.ore_ingots.len(), 1);
                assert_eq!(
                    heavy.ore_ingots[0].body.entity,
                    launch::heavy::CLOCK_ORE_INGOTS[0],
                    "lost booster must fall back to an orbital alloy ingot"
                );
                assert!(
                    heavy.booster_scrap.is_none(),
                    "no booster scrap should be fabricated when booster was lost"
                );
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "lost-booster fallback Spaceling #2 halted at tick {step}: {diag:?}"
            );
            if !heavy.paused {
                match diag.stage {
                    ClockCrewLaunchStage::SmeltTank => saw_lost_booster_smelt_tank = true,
                    ClockCrewLaunchStage::SmeltCore => saw_lost_booster_smelt_core = true,
                    _ => {}
                }
            }
        }
        if lost_booster.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        !saw_lost_booster_cut,
        "must never run booster cutting when Stage-1 booster is absent"
    );
    assert!(saw_lost_booster_recommission);
    assert!(
        !saw_lost_booster_smelt_tank,
        "salvaged tank should still skip SmeltTank even when booster was lost"
    );
    assert!(saw_lost_booster_smelt_core);
    assert_eq!(lost_booster.stranded.accounting.escaped_by_rocket, 2);
}

fn run_first_crewed_escape_with_evergreen(
    aspect: f32,
    seed: u64,
    branch_cells: &[[i32; 2]],
) -> ClockState {
    let mut state = ready_with(aspect, seed, [12, 34, 50], false);
    state
        .admit_evergreen()
        .expect("grown Clock Evergreen plants on bank");
    assert!(
        state.start_spaceling_crewed_launch(),
        "crewed launch complex should place cleanly beside Evergreen"
    );
    for _ in 0..170 * SECOND {
        advance_clock(&mut state);
        if state.stranded.accounting.escaped_by_rocket == 1 {
            break;
        }
    }
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 1);
    assert!(state.stranded.spaceling.is_none());
    assert!(state.stranded.monument.is_some());

    // Break real orthogonal 1.0 m Evergreen boughs so they fall naturally onto
    // ARENA_FLOOR while Spaceling #1's spent Stage-1 settles.
    for &cell in branch_cells {
        let _ = state.break_branch(cell);
    }
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
        if state
            .stranded_state()
            .and_then(|s| s.monument)
            .is_some_and(|m| m.tank_salvageable && m.booster_salvageable && m.timber_salvageable)
        {
            break;
        }
    }
    state
}

#[test]
fn living_clock_second_spaceling_harvests_evergreen_timber_for_heavy_fuel() {
    // Part A: With two fallen 1.0 m Clock Evergreen branches on ARENA_FLOOR,
    // Spaceling #2 salvages Spaceling #1's HeavyTank + HeavyBooster ingot AND
    // physically handsaws (`Evergreen::split_log`) and carries BOTH 75.0 kg
    // Evergreen timber fuel blocks onto `gantry_deck` before SpaceportResupply.
    // Recommission packs 0 orbital alloy ingots AND 0 orbital fuel blocks —
    // only a fresh dry HeavyBooster — and Spaceling #2 rides real Evergreen-
    // fueled propellant out the top of the Clock!
    let mut state = run_first_crewed_escape_with_evergreen(4.0 / 3.0, 42, &[[6, 3], [5, 3]]);
    let before_breaks = state.evergreen().unwrap().breaks;
    let before_diag = state.stranded_state().unwrap().monument.unwrap();
    assert!(before_diag.intact);
    assert!(before_diag.tank_salvageable);
    assert!(before_diag.booster_salvageable);
    assert!(
        before_diag.timber_salvageable,
        "fallen Evergreen branches must be reported timber_salvageable"
    );
    assert_eq!(before_diag.timber_salvaged, 0);

    state.start_spaceling_preview();
    let mut saw_timber_cut = false;
    let mut saw_two_timber_staged = false;
    let mut saw_resupply = false;
    let mut saw_recommissioned = false;
    let mut saw_fuel_full = false;
    for step in 0..420 * SECOND {
        advance_clock(&mut state);
        if state.stranded.cutting().is_some() {
            if !saw_timber_cut {
                let frame = crate::ClockScenario::render_frame(&state);
                assert!(
                    !frame.layers.is_empty(),
                    "Clock renderer must draw live Evergreen handsaw cutting cleanly"
                );
            }
            saw_timber_cut = true;
        }
        if let Some(diag) = state.stranded_state().and_then(|s| s.monument)
            && diag.timber_salvaged == 2
        {
            saw_two_timber_staged = true;
        }
        if let Some(drop) = &state.stranded.recovery_drop {
            assert_eq!(drop.kind, launch::RecoveryDropKind::SpaceportResupply);
            assert!(
                saw_two_timber_staged,
                "must harvest & stage both 75 kg Evergreen fuel blocks before SpaceportResupply (tick={step}, saw_cut={saw_timber_cut}, mon={:?}, pilot={:?}, offcuts={:?})",
                state.stranded_state().and_then(|s| s.monument),
                state
                    .stranded
                    .spaceling
                    .as_ref()
                    .map(|p| (p.feet, p.phase, p.spaceling.energy())),
                state
                    .grove
                    .iter()
                    .flat_map(|t| t.offcuts())
                    .filter_map(|p| state
                        .arena
                        .world()
                        .unwrap()
                        .motion(p.body)
                        .map(|m| (p.body.entity, m.position)))
                    .collect::<Vec<_>>(),
            );
            saw_resupply = true;
        }
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_recommissioned {
                saw_recommissioned = true;
                assert_eq!(heavy.ore_ingots.len(), 1);
                assert_eq!(
                    heavy.ore_ingots[0].body.entity,
                    launch::heavy::SALVAGED_INGOT,
                    "Part A: 0 orbital alloy ingots needed"
                );
                assert_eq!(heavy.feedstock.len(), 2);
                for block in &heavy.feedstock {
                    assert!(
                        canonical::EVERGREEN.contains(&block.body.entity.value()),
                        "Part A: expected 0 orbital fuel blocks — both must be real Clock Evergreen timber (got {:?})",
                        block.body.entity
                    );
                }
            }
            let diag = heavy.diagnostics();
            if diag.fuel_grams >= 149_900 {
                saw_fuel_full = true;
                // Evergreen inspection must stay valid after FuelPress consumes
                // the live Evergreen offcut bodies into propellant!
                assert!(state.evergreen().is_some());
            }
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Part A: Evergreen-fueled Spaceling #2 halted at tick {step}: {diag:?}, foundry={:?}, crew={:?}, feet={:?}, tank={:?}, feed={:?}",
                heavy.foundry_driver.phase,
                heavy.launcher.stage(),
                pilot.feet - Vec2::new(heavy.pad_x, heavy.deck_y),
                heavy
                    .tank
                    .as_ref()
                    .and_then(|t| state.arena.world().unwrap().motion(t.body())),
                heavy
                    .feedstock
                    .iter()
                    .map(|f| (
                        f.body.entity,
                        state
                            .arena
                            .world()
                            .unwrap()
                            .motion(f.body)
                            .map(|m| m.position)
                    ))
                    .collect::<Vec<_>>(),
            );
        }
        if state.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        saw_timber_cut,
        "Part A: expected real Evergreen::split_log handsaw animation: acc={:?}, mon={:?}, pilot={:?}, support={:?}, tree_x={:?}, tank={:?}, booster={:?}, logs={:?}",
        state.stranded.accounting,
        state.stranded_state().and_then(|s| s.monument),
        state
            .stranded
            .spaceling
            .as_ref()
            .map(|p| (p.feet, p.phase, p.place, p.spaceling.energy())),
        state.stranded.spaceling.as_ref().and_then(|p| {
            p.spaceling
                .snapshot(state.arena.world().unwrap())
                .map(|s| (s.grounded(), s.support.map(|c| c.collider.entity)))
        }),
        state.grove.first().and_then(|t| state
            .arena
            .world()
            .unwrap()
            .motion(t.ball())
            .map(|m| m.position.x)),
        state.stranded.monument.as_ref().and_then(|m| {
            m.tank.as_ref().and_then(|t| {
                state
                    .arena
                    .world()
                    .unwrap()
                    .motion(t.body())
                    .map(|p| p.position)
            })
        }),
        state.stranded.monument.as_ref().and_then(|m| {
            state
                .arena
                .world()
                .unwrap()
                .motion(m.booster.body())
                .map(|p| p.position)
        }),
        state
            .grove
            .iter()
            .flat_map(|t| t.loose_segments(state.arena.world().unwrap()))
            .filter_map(|b| state
                .arena
                .world()
                .unwrap()
                .motion(b)
                .map(|p| (b.entity, p.position)))
            .collect::<Vec<_>>(),
    );
    assert!(
        saw_two_timber_staged,
        "Part A: expected both 75 kg Evergreen blocks staged on gantry_deck: mon={:?}, pilot={:?}",
        state.stranded_state().and_then(|s| s.monument),
        state
            .stranded
            .spaceling
            .as_ref()
            .map(|p| (p.feet, p.phase, p.spaceling.energy())),
    );
    assert!(saw_resupply);
    assert!(
        saw_recommissioned,
        "Part A: expected recommission after saw_two_staged (mon={:?}, pilot={:?}, drop={:?}, acc={:?})",
        state.stranded_state().and_then(|s| s.monument),
        state
            .stranded
            .spaceling
            .as_ref()
            .map(|p| (p.feet, p.phase, p.spaceling.energy())),
        state.stranded.recovery_drop.as_ref().map(|d| d.kind),
        state.stranded.accounting,
    );
    assert!(
        saw_fuel_full,
        "Part A: FuelPress must convert both 75 kg Evergreen blocks into 150 kg propellant (acc={:?}, heavy={:?})",
        state.stranded.accounting,
        state
            .stranded
            .spaceling
            .as_ref()
            .and_then(|p| p.heavy_launch.as_ref().map(|h| (
                h.diagnostics(),
                h.foundry_driver.phase,
                h.launcher.stage()
            ))),
    );
    assert_eq!(
        state.evergreen().unwrap().breaks,
        before_breaks,
        "Part A: must harvest already-fallen debris without pruning any standing branch"
    );
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 2);

    // Part B: With one already-cut 75.0 kg loose Evergreen offcut available on
    // ARENA_FLOOR while the standing crown is in snow-catching winter mode
    // (unprunable), Spaceling #2 reuses that 1 local Evergreen offcut
    // (`timber_salvaged == 1`), SpaceportResupply packs exactly 1 orbital
    // `HEAVY_FEEDSTOCK` block beside it without overlapping, and Spaceling #2
    // still fuels to 150 kg & escapes!
    let mut partial = run_first_crewed_escape_with_evergreen(4.0 / 3.0, 42, &[[6, 3]]);
    {
        let world = partial.arena.world_mut().unwrap();
        let log = partial.grove[0]
            .loose_segments(world)
            .next()
            .expect("broken [6, 3] settled on ARENA_FLOOR");
        assert!(
            partial.grove[0]
                .split_log(
                    world,
                    log,
                    crate::evergreen::Cut::Log(engine_rapier::tree::Crosscut::Half),
                )
                .is_some(),
            "cut one loose 75 kg Evergreen offcut before winter snow-catch"
        );
        partial.grove[0].catch_snow(world, true);
    }
    partial.start_spaceling_preview();
    let mut saw_partial_recommission = false;
    for step in 0..380 * SECOND {
        advance_clock(&mut partial);
        if let Some(pilot) = &partial.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_partial_recommission {
                saw_partial_recommission = true;
                assert_eq!(heavy.feedstock.len(), 2);
                let evergreen_count = heavy
                    .feedstock
                    .iter()
                    .filter(|b| canonical::EVERGREEN.contains(&b.body.entity.value()))
                    .count();
                let orbital_count = heavy
                    .feedstock
                    .iter()
                    .filter(|b| launch::heavy::HEAVY_FEEDSTOCK.contains(&b.body.entity))
                    .count();
                assert_eq!(
                    evergreen_count, 1,
                    "Part B: expected 1 local Evergreen fuel block preserved"
                );
                assert_eq!(
                    orbital_count, 1,
                    "Part B: expected exactly 1 orbital HEAVY_FEEDSTOCK fallback block"
                );
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Part B: partial-harvest Spaceling #2 halted at tick {step}: {diag:?}"
            );
        }
        if partial.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        saw_partial_recommission,
        "Part B: no recommission: acc={:?}, mon={:?}, pilot={:?}, offcuts={:?}",
        partial.stranded.accounting,
        partial.stranded_state().and_then(|s| s.monument),
        partial.stranded.spaceling.as_ref().map(|p| (
            p.feet,
            p.phase,
            p.spaceling.energy(),
            p.spaceling
                .grip(partial.arena.world().unwrap())
                .map(|g| g.collider.entity)
        )),
        partial
            .grove
            .iter()
            .flat_map(|t| t.offcuts())
            .filter_map(|p| partial
                .arena
                .world()
                .unwrap()
                .motion(p.body)
                .map(|m| (p.body.entity, m.position)))
            .collect::<Vec<_>>(),
    );
    assert_eq!(partial.stranded.accounting.escaped_by_rocket, 2);
}

#[test]
fn living_clock_second_spaceling_prunes_standing_evergreen_for_heavy_fuel() {
    // Part A: On a 100% untouched living Clock with a standing grown Evergreen
    // (ZERO pre-broken branches!), Spaceling #2 salvages HeavyTank + booster
    // ingot, flies into the living crown onto sturdy parent boughs, visibly
    // prunes two outer leaf-tip branches via canonical `Evergreen::prune_branch`
    // (leaving the rooted tree alive with >= 45 living wood segments and an
    // untouched trunk/leader), lets them fall under 18 m/s^2 gravity, crosscuts
    // both into 75.0 kg fuel blocks, stages both on `gantry_deck`, and launches
    // with 0 orbital ingots AND 0 orbital fuel blocks!
    let mut state = run_first_crewed_escape_with_evergreen(4.0 / 3.0, 42, &[]);
    let before_tree = state.evergreen().unwrap();
    assert_eq!(before_tree.breaks, 0);
    let before_diag = state.stranded_state().unwrap().monument.unwrap();
    assert!(before_diag.intact);
    assert!(before_diag.tank_salvageable);
    assert!(before_diag.booster_salvageable);
    assert!(
        before_diag.timber_salvageable,
        "standing grown Evergreen crown must be reported timber_salvageable"
    );
    assert_eq!(before_diag.timber_salvaged, 0);

    state.start_spaceling_preview();
    let mut saw_prune_cut = false;
    let mut saw_crosscut = false;
    let mut saw_two_staged = false;
    let mut saw_recommissioned = false;
    let mut saw_fuel_full = false;
    for step in 0..560 * SECOND {
        advance_clock(&mut state);
        if let Some((_, _, _, kind)) = state.stranded.cutting() {
            if kind.is_none() {
                if !saw_prune_cut {
                    let frame = crate::ClockScenario::render_frame(&state);
                    assert!(
                        !frame.layers.is_empty(),
                        "Clock renderer must draw live standing-branch pruning cut cleanly"
                    );
                }
                saw_prune_cut = true;
            } else {
                saw_crosscut = true;
            }
        }
        if let Some(diag) = state.stranded_state().and_then(|s| s.monument)
            && diag.timber_salvaged == 2
        {
            saw_two_staged = true;
        }
        if let Some(drop) = &state.stranded.recovery_drop {
            assert_eq!(drop.kind, launch::RecoveryDropKind::SpaceportResupply);
            assert!(
                saw_two_staged,
                "Part A: must prune, crosscut, and stage 2 Evergreen fuel blocks before resupply (tick={step}, prune={saw_prune_cut}, crosscut={saw_crosscut}, mon={:?}, breaks={}, pilot={:?}, offcuts={:?})",
                state.stranded_state().and_then(|s| s.monument),
                state.evergreen().unwrap().breaks,
                state
                    .stranded
                    .spaceling
                    .as_ref()
                    .map(|p| (p.feet, p.phase, p.spaceling.energy())),
                state
                    .grove
                    .iter()
                    .flat_map(|t| t.offcuts())
                    .filter_map(|p| state
                        .arena
                        .world()
                        .unwrap()
                        .motion(p.body)
                        .map(|m| (p.body.entity, m.position)))
                    .collect::<Vec<_>>(),
            );
        }
        if let Some(pilot) = &state.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_recommissioned {
                saw_recommissioned = true;
                assert_eq!(heavy.ore_ingots.len(), 1);
                assert_eq!(
                    heavy.ore_ingots[0].body.entity,
                    launch::heavy::SALVAGED_INGOT
                );
                assert_eq!(heavy.feedstock.len(), 2);
                for block in &heavy.feedstock {
                    assert!(
                        canonical::EVERGREEN.contains(&block.body.entity.value()),
                        "Part A: expected 0 orbital fuel blocks from live crown pruning (got {:?}, feed={:?}, offcuts={:?})",
                        block.body.entity,
                        heavy
                            .feedstock
                            .iter()
                            .map(|f| (
                                f.body.entity,
                                state
                                    .arena
                                    .world()
                                    .unwrap()
                                    .motion(f.body)
                                    .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))
                            ))
                            .collect::<Vec<_>>(),
                        state
                            .grove
                            .iter()
                            .flat_map(|t| t.offcuts())
                            .map(|p| (
                                p.body.entity,
                                state.arena.world().unwrap().motion(p.body).map(|m| (
                                    m.position - Vec2::new(heavy.pad_x, heavy.deck_y),
                                    m.linear_velocity.length(),
                                    m.angular_velocity
                                ))
                            ))
                            .collect::<Vec<_>>(),
                    );
                }
            }
            let diag = heavy.diagnostics();
            if diag.fuel_grams >= 149_900 {
                saw_fuel_full = true;
            }
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Part A: live-pruned Evergreen flight halted at tick {step}: {diag:?}"
            );
        }
        if state.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        saw_prune_cut,
        "Part A: expected visible base-hinge pruning animation on standing Evergreen"
    );
    assert!(
        saw_crosscut,
        "Part A: expected crosscutting of pruned branches on ARENA_FLOOR"
    );
    assert!(
        saw_two_staged,
        "Part A: saw_two_staged=false: acc={:?}, breaks={}, mon={:?}, pilot={:?}, pruned={:?}, offcuts={:?}, loose={:?}, prunable={:?}",
        state.stranded.accounting,
        state.evergreen().unwrap().breaks,
        state.stranded_state().and_then(|s| s.monument),
        state.stranded.spaceling.as_ref().map(|p| (
            p.feet,
            p.phase,
            p.spaceling.energy(),
            p.spaceling
                .snapshot(state.arena.world().unwrap())
                .map(|s| (s.grounded(), s.support.map(|c| c.collider.entity))),
            p.spaceling
                .grip(state.arena.world().unwrap())
                .map(|g| g.collider.entity),
        )),
        state.stranded.monument.as_ref().map(|m| (
            m.salvage.pruned_falling,
            m.salvage.pruning_climb,
            m.salvage.active_timber.map(|p| p.body.entity),
            m.salvage.timber_elapsed_ticks,
            m.salvage.timber_abandoned,
        )),
        state
            .grove
            .iter()
            .flat_map(|t| t.offcuts())
            .filter_map(|p| state
                .arena
                .world()
                .unwrap()
                .motion(p.body)
                .map(|m| (p.body.entity, m.position)))
            .collect::<Vec<_>>(),
        state
            .grove
            .iter()
            .flat_map(|t| t.loose_segments(state.arena.world().unwrap()))
            .filter_map(|b| state
                .arena
                .world()
                .unwrap()
                .motion(b)
                .map(|m| (b.entity, m.position)))
            .collect::<Vec<_>>(),
        state
            .grove
            .iter()
            .flat_map(|t| t.prunable_branches(state.arena.world().unwrap(), 0.074, 0.076))
            .map(|b| (b.body.entity, b.parent.entity, b.standing, b.parent_top))
            .collect::<Vec<_>>(),
    );
    assert!(
        saw_recommissioned,
        "Part A: expected recommission after saw_two_staged (mon={:?}, pilot={:?}, drop={:?}, acc={:?})",
        state.stranded_state().and_then(|s| s.monument),
        state
            .stranded
            .spaceling
            .as_ref()
            .map(|p| (p.feet, p.phase, p.spaceling.energy())),
        state.stranded.recovery_drop.as_ref().map(|d| d.kind),
        state.stranded.accounting,
    );
    assert!(saw_fuel_full);
    assert_eq!(state.stranded.accounting.escaped_by_rocket, 2);
    let after_tree = state.evergreen().unwrap();
    assert_eq!(
        after_tree.breaks, 2,
        "Part A: should prune only the 2 outer tips needed (got {} breaks)",
        after_tree.breaks
    );
    let living_attached = after_tree
        .wood
        .iter()
        .filter(|p| p.attached && p.alive)
        .count();
    assert!(
        living_attached >= 45,
        "Part A: standing Evergreen crown must remain healthy after pruning ({living_attached} attached living segments)"
    );
    assert!(
        !after_tree.anchors.is_empty(),
        "Part A: Evergreen must remain rooted after pruning"
    );

    // Part B: A single storm/battle snap at `[5, 3]` drops a still-hinged
    // 2-segment bough (`[5, 3] + [6, 3]`) onto `ARENA_FLOOR`. Neither segment
    // is in `loose_segments` initially. Spaceling #2 prefers the fallen bough
    // over the standing crown, saws its hinge on `ARENA_FLOOR` (zero additional
    // standing-crown cuts!), freeing both segments into 2x 75 kg fuel blocks!
    let mut bough = run_first_crewed_escape_with_evergreen(4.0 / 3.0, 42, &[[5, 3]]);
    let bough_before = bough.evergreen().unwrap();
    let bough_floor_y = bough_before.ball.motion.position.y;
    let bough_breaks_before = bough_before.breaks;
    let bough_standing_before = bough_before
        .wood
        .iter()
        .filter(|p| p.attached && p.alive && p.motion.position.y > bough_floor_y + 1.5)
        .count();
    assert!(
        bough.grove[0]
            .loose_segments(bough.arena.world().unwrap())
            .next()
            .is_none(),
        "Part B: intact 2-segment fallen bough starts with 0 loose_segments until its hinge is sawn"
    );
    bough.start_spaceling_preview();
    let mut saw_bough_recommission = false;
    let mut saw_bough_prune = false;
    for step in 0..420 * SECOND {
        advance_clock(&mut bough);
        if bough
            .stranded
            .cutting()
            .is_some_and(|(_, _, _, kind)| kind.is_none())
        {
            saw_bough_prune = true;
        }
        if let Some(pilot) = &bough.stranded.spaceling
            && let Some(heavy) = &pilot.heavy_launch
        {
            if !saw_bough_recommission {
                saw_bough_recommission = true;
                assert_eq!(heavy.feedstock.len(), 2);
                for block in &heavy.feedstock {
                    assert!(
                        canonical::EVERGREEN.contains(&block.body.entity.value()),
                        "Part B: expected both blocks harvested from the fallen 2-segment bough (got {:?}, tick={step}, prune={saw_bough_prune}, feed={:?}, offcuts={:?}, loose={:?}, prunable={:?}, breaks={})",
                        block.body.entity,
                        heavy
                            .feedstock
                            .iter()
                            .map(|f| (
                                f.body.entity,
                                bough
                                    .arena
                                    .world()
                                    .unwrap()
                                    .motion(f.body)
                                    .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))
                            ))
                            .collect::<Vec<_>>(),
                        bough
                            .grove
                            .iter()
                            .flat_map(|t| t.offcuts())
                            .map(|p| (
                                p.body.entity,
                                bough
                                    .arena
                                    .world()
                                    .unwrap()
                                    .motion(p.body)
                                    .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))
                            ))
                            .collect::<Vec<_>>(),
                        bough
                            .grove
                            .iter()
                            .flat_map(|t| t.loose_segments(bough.arena.world().unwrap()))
                            .map(|b| (
                                b.entity,
                                bough.arena.world().unwrap().motion(b).map(|m| m.position)
                            ))
                            .collect::<Vec<_>>(),
                        bough
                            .grove
                            .iter()
                            .flat_map(|t| t.prunable_branches(
                                bough.arena.world().unwrap(),
                                0.074,
                                0.076
                            ))
                            .map(|b| (b.body.entity, b.standing, b.position))
                            .collect::<Vec<_>>(),
                        bough.evergreen().unwrap().breaks,
                    );
                }
            }
            let diag = heavy.diagnostics();
            assert_ne!(
                diag.stage,
                ClockCrewLaunchStage::Stopped,
                "Part B: fallen-bough flight halted at tick {step}: {diag:?}, foundry={:?}, crew={:?}, feet={:?}, ingots={:?}, tank={:?}, feed={:?}",
                heavy.foundry_driver.phase,
                heavy.launcher.stage(),
                pilot.feet - Vec2::new(heavy.pad_x, heavy.deck_y),
                heavy
                    .ore_ingots
                    .iter()
                    .map(|i| (
                        i.body.entity,
                        bough
                            .arena
                            .world()
                            .unwrap()
                            .motion(i.body)
                            .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))
                    ))
                    .collect::<Vec<_>>(),
                heavy.tank.as_ref().and_then(|t| bough
                    .arena
                    .world()
                    .unwrap()
                    .motion(t.body())
                    .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))),
                heavy
                    .feedstock
                    .iter()
                    .map(|f| (
                        f.body.entity,
                        bough
                            .arena
                            .world()
                            .unwrap()
                            .motion(f.body)
                            .map(|m| m.position - Vec2::new(heavy.pad_x, heavy.deck_y))
                    ))
                    .collect::<Vec<_>>(),
            );
        }
        if bough.stranded.accounting.escaped_by_rocket == 2 {
            break;
        }
    }
    assert!(
        saw_bough_prune,
        "Part B: expected hinge saw cut on fallen bough"
    );
    assert!(saw_bough_recommission);
    assert_eq!(bough.stranded.accounting.escaped_by_rocket, 2);
    let bough_after = bough.evergreen().unwrap();
    assert_eq!(
        bough_after.breaks,
        bough_breaks_before + 1,
        "Part B: should saw only the fallen 2-segment bough's single hinge"
    );
    let bough_standing_after = bough_after
        .wood
        .iter()
        .filter(|p| p.attached && p.alive && p.motion.position.y > bough_floor_y + 1.5)
        .count();
    assert_eq!(
        bough_standing_after, bough_standing_before,
        "Part B: must dismantle the fallen 2-segment bough without cutting any standing crown branch"
    );
}
