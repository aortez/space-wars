//! Cartridge comparisons at the small-platform handler boundary.
use super::*;
use engine_nes::{ControllerButtons, CpuBus, NesMachine};
use smb_model::{
    ir::Snapshot,
    profile::{boot_to_status_level, read_state},
    projectile::ScreenBox,
};
use std::io::Write;

type Model = Sketch<fn(i16, i16) -> Support>;

fn air(_: i16, _: i16) -> Support {
    Support::Air
}
fn prepared(machine: &NesMachine, slot: usize) -> (Model, usize, u16, i16) {
    let p = |a| machine.bus().peek(a);
    let seen = Snapshot::observe_on(machine);
    let state = read_state(machine);
    let mut sk = Sketch::new(air as fn(i16, i16) -> Support);
    crate::objects::seed(&p, &seen, 1, BodyRuler::Fold, Some(3), &mut sk);
    sk.x = state.absolute_x;
    sk.y = state.field_y() as i16;
    sk.prev_y = sk.y;
    sk.grounded = state.is_grounded();
    sk.float_state = state.float_state;
    sk.h_speed = p(0x57) as i8;
    sk.v_force = i16::from_be_bytes([p(0x9f), p(0x433)]);
    sk.player_box_row = p(0x499);
    sk.protection = Some(seen.world.protection);
    sk.frame_counter = Some(p(9).wrapping_add(1));
    sk.enable_small_platforms();
    let which = sk
        .bodies
        .iter()
        .position(|b| usize::from(b.slot) == slot)
        .unwrap();
    let row = object_box_row(sk.player_box_row).unwrap();
    let camera = u16::from_be_bytes([p(0x71a), p(0x71c)]);
    let bx = camera.wrapping_add(u16::from(p(0x4ac).wrapping_sub(row.west as u8)));
    let by = i16::from(p(0x4ad).wrapping_sub(row.north as u8));
    (sk, which, bx, by)
}
fn check(machine: &NesMachine, sk: &Model, which: usize, case: &str) {
    let p = |a| machine.bus().peek(a);
    let state = read_state(machine);
    assert_eq!(
        (sk.x, sk.y, sk.float_state, sk.v_force, sk.h_speed),
        (
            state.absolute_x,
            state.field_y() as i16,
            state.float_state,
            i16::from_be_bytes([p(0x9f), p(0x433)]),
            p(0x57) as i8
        ),
        "{case}"
    );
    let body = sk.bodies[which];
    let n = u16::from(body.slot);
    let car = body.car.unwrap();
    assert_eq!(
        (body.y as u8, body.y_page, car.y_remainder),
        (p(0xcf + n), p(0xb6 + n), p(0x417 + n)),
        "car {case}"
    );
}
fn to_end(machine: &mut NesMachine) {
    for _ in 0..10000 {
        if let Some(i) = machine.clock().unwrap().instruction_started
            && i.pc == 0xc962
        {
            return;
        }
    }
    panic!("small platform handler did not return");
}

#[test]
fn handler_boundaries() {
    let Ok(inputs) = std::env::var("PLATFORM_INPUTS") else {
        return;
    };
    let rom = smb_model::cartridge::read_or_skip().unwrap();
    let tape =
        std::fs::read_to_string(std::path::Path::new(&inputs).join("W5L4/W5L4.frames")).unwrap();
    let rows: Vec<_> = tape.lines().filter(|l| l.starts_with("frame ")).collect();
    let (mut machine, _, _) = boot_to_status_level(&rom, 5, 4).unwrap();
    let mut calls = 0;
    for (f, line) in rows.iter().enumerate().take(610) {
        let pad = u8::from_str_radix(&line.split_whitespace().nth(13).unwrap()[2..], 16).unwrap();
        machine
            .bus_mut()
            .set_controller_buttons(0, ControllerButtons::from_bits(pad));
        let end = machine.ppu().frame_id() + 1;
        let mut pending = None;
        while machine.ppu().frame_id() < end {
            let Some(i) = machine.clock().unwrap().instruction_started else {
                continue;
            };
            if i.pc == 0xc94d {
                assert!(pending.is_none());
                let (mut sk, which, bx, by) = prepared(&machine, usize::from(i.registers.x));
                sk.step_small_platform(which, bx, by, false);
                pending = Some((sk, which));
            }
            if i.pc == 0xc962
                && let Some((sk, which)) = pending.take()
            {
                check(
                    &machine,
                    &sk,
                    which,
                    &format!("natural f{} slot{}", f + 1, sk.bodies[which].slot),
                );
                calls += 1;
            }
        }
        assert!(pending.is_none());
    }
    assert!(calls > 200);
    println!("natural small-platform handler calls exact={calls}");

    // Reuse a real dispatch and stack; vary the handler's bytes and cached box.
    let (mut machine, _, _) = boot_to_status_level(&rom, 5, 4).unwrap();
    for line in rows.iter().take(566) {
        let pad = u8::from_str_radix(&line.split_whitespace().nth(13).unwrap()[2..], 16).unwrap();
        machine
            .run_frame([ControllerButtons::from_bits(pad), ControllerButtons::NONE])
            .unwrap();
    }
    let mut found = false;
    for _ in 0..150000 {
        if let Some(i) = machine.clock().unwrap().instruction_started
            && i.pc == 0xc94d
            && i.registers.x == 3
        {
            found = true;
            break;
        }
    }
    assert!(found);
    let base = machine.checkpoint();
    let camera = u16::from_be_bytes([machine.bus().peek(0x71a), machine.bus().peek(0x71c)]);
    let platform_x = camera + 120;
    let mut out = std::fs::File::create(
        std::path::Path::new(&std::env::var("PLATFORM_OUT").unwrap()).join("handler-forks.csv"),
    )
    .unwrap();
    writeln!(
        out,
        "case,kind,platform_y,offset,gap,depth,force,rate,remainder,flag"
    )
    .unwrap();
    let mut cases = 0;
    for kind in [0x2bu8, 0x2c] {
        for y in [0u8, 1, 31, 32, 75, 127, 128, 239, 250, 255] {
            for offset in [0u8, 128] {
                for gap in [-14i16, -13, -3, 0, 21, 24, 25, 32, 37] {
                    for (depth, force, rate, remainder) in [
                        (-1i16, -3i8, -20i8, 0u8),
                        (0, 0, 0, 128),
                        (1, 4, 40, 255),
                        (5, 4, 40, 128),
                        (6, 4, -20, 0),
                        (13, -3, 0, 255),
                    ] {
                        machine.restore(&base).unwrap();
                        let x = platform_x.wrapping_add_signed(gap);
                        let py = i16::from(y.wrapping_add(offset)) - 32 + depth;
                        // Keep Mario on the native page; the platform may wrap at either box.
                        if !(0..208).contains(&py) {
                            continue;
                        }
                        for (a, v) in [
                            (0x19, kind),
                            (0x71, (platform_x >> 8) as u8),
                            (0x8a, platform_x as u8),
                            (0xb9, 1),
                            (0xd2, y),
                            (0xa3, if kind == 0x2b { 0xff } else { 0 }),
                            (0x437, 0x80),
                            (0x41a, remainder),
                            (0x49d, 4),
                            (0x6d, (x >> 8) as u8),
                            (0x86, x as u8),
                            (0xb5, 1),
                            (0xce, py as u8),
                            (0x1d, 1),
                            (0x9f, force as u8),
                            (0x433, 0x25),
                            (0x57, rate as u8),
                            (0x499, 1),
                            (0x3d0, 0),
                            (0x747, 0),
                        ] {
                            machine.bus_mut().write(a, v);
                        }
                        let bounds =
                            ScreenBox::at(1, x.wrapping_sub(camera) as u8, py as u8).unwrap();
                        for (a, v) in [
                            (0x4ac, bounds.left),
                            (0x4ad, bounds.top),
                            (0x4ae, bounds.right),
                            (0x4af, bounds.bottom),
                        ] {
                            machine.bus_mut().write(a, v);
                        }
                        let (mut sk, which, bx, by) = prepared(&machine, 3);
                        sk.step_small_platform(which, bx, by, false);
                        to_end(&mut machine);
                        let label = format!(
                            "kind={kind:02x} y={y} offset={offset} gap={gap} depth={depth} force={force} rate={rate} remainder={remainder}"
                        );
                        check(&machine, &sk, which, &label);
                        writeln!(out,"{cases},{kind},{y},{offset},{gap},{depth},{force},{rate},{remainder},{}",machine.bus().peek(0x3a5)).unwrap();
                        cases += 1;
                    }
                }
            }
        }
    }
    assert!(cases > 1000);
    println!(
        "native handler forks exact={cases}: both directions, surfaces, byte wrap, catch depths, side and underside contacts"
    );
}
