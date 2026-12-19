use super::*;
use Stone::*;
use SupportLayout::*;

fn run(layout: SupportLayout, stone: Stone, ticks: u64, drive: bool) -> ScorchedState {
    let mut s = ready(Landscape::Fracture(Span { stone, layout }));
    let total = s.audit().unwrap().initial;
    let mut previous = [1.; 7];
    for t in 1..=ticks {
        if drive && t == 21 {
            s.command(Command::Select);
        }
        step(
            &mut s,
            t <= 20,
            if drive && (22..=169).contains(&t) {
                1.
            } else {
                0.
            },
        );
        let r = s.fracture_report().unwrap();
        assert!(!s.response_report().unwrap().refused && !r.refused);
        if t < 20 {
            assert!(r.joints.is_empty());
        } else {
            assert_eq!(r.release, 110);
            assert_eq!(r.joints.len(), 7);
            assert!((s.lasers().unwrap()[0].detached_tonnes - 49.).abs() < 0.001);
            for (j, before) in r.joints.iter().zip(&mut previous) {
                assert!((0.0..=*before).contains(&j.integrity));
                assert_eq!(j.integrity == 0., j.broke != 0);
                *before = j.integrity;
            }
            assert!((r.joints.iter().map(|j| j.work_kj).sum::<f32>() - r.work_kj).abs() < 0.01);
        }
        if t % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    s
}

#[test]
fn the_center_sags_and_cracks_before_the_ends_let_go() {
    let mut held = run(Long, Sandstone, 19, false);
    for _ in 0..100 {
        step(&mut held, false, 0.);
    }
    assert_eq!(held.fracture_report().unwrap().release, 0);
    let mut s = run(Long, Sandstone, 34, false);
    let f = s.fracture_report().unwrap();
    let center = f.joints[3];
    assert!(center.y < f.joints[0].y && center.y < f.joints[6].y);
    assert!((0.0..1.).contains(&center.integrity));
    assert_eq!(f.breaks, 0);
    for _ in 0..180 {
        step(&mut s, false, 0.);
    }
    let f = s.fracture_report().unwrap();
    assert_eq!(f.first_break, f.joints[3].broke);
    assert!(f.first_wear < f.first_break && f.first_break < f.last_break);
    assert!((2..7).contains(&f.breaks));
    assert!(s.dust_report().unwrap().landing_cells > 0);
    s.audit().unwrap();
    let short = run(Short, Sandstone, 240, false);
    let other = short.fracture_report().unwrap();
    assert!(other.peak_load < 1.);
    assert_eq!((other.breaks, other.work_kj), (0, 0.));
}

#[test]
fn an_unloaded_fall_does_no_work_and_the_impact_can_break_even_bedrock() {
    for stone in [Sandstone, Clay, Bedrock] {
        let s = run(Anvil, stone, 200, false);
        let f = s.fracture_report().unwrap();
        assert!(f.contact > f.release + 40);
        assert_eq!(f.first_wear, f.contact);
        assert!(f.first_break > f.contact && f.last_break > f.first_break);
        assert!(f.work_kj > 0. && f.breaks > 1);
    }
    let soft = run(Long, Clay, 200, false);
    let hard = run(Long, Bedrock, 200, false);
    let hard = hard.fracture_report().unwrap();
    assert_eq!(hard.breaks, 0);
    assert!(soft.fracture_report().unwrap().max_turn > hard.max_turn * 10.);
}

#[test]
fn the_contact_point_changes_which_joints_and_which_frame_survive() {
    let parked = run(Drop, Sandstone, 200, false);
    let moving = run(Drop, Sandstone, 200, true);
    assert_eq!(parked.press_report().unwrap().integrity, 0.);
    assert_eq!(parked.tank_summary(1).0, 0.);
    assert!(moving.tank_summary(1).0 > 0.);
    let breaks = |s: &ScorchedState| {
        s.fracture_report()
            .unwrap()
            .joints
            .iter()
            .map(|j| j.broke > 0)
            .collect::<Vec<_>>()
    };
    assert_ne!(breaks(&parked), breaks(&moving));
}

#[test]
fn every_layout_resets_the_links_and_returns_to_the_bridge() {
    let mut s = run(Long, Sandstone, 80, false);
    for i in 1..=12 {
        s.command(Command::Strength);
        s.command(Command::Reset);
        let r = s.fracture_report().unwrap();
        assert_eq!(r.span == Span::BRIDGE, i == 12);
        assert!(r.joints.is_empty() && r.work_kj == 0.);
        s.audit().unwrap();
    }
}

#[test]
fn cutting_a_face_in_flight_weakens_only_that_joint_and_a_replay_keeps_the_crack() {
    use engine_terrain::{Brush, EditMode, TerrainEdit};
    let mut s = run(Drop, Sandstone, 20, false);
    let before = s.physics.joint_count();
    let score = |state: &mut ScorchedState| {
        let face = TerrainEdit {
            brush: Brush::Capsule {
                start: CellCoord::new(0, 0),
                end: CellCoord::new(0, 3),
                radius: 0,
            },
            mode: EditMode::Damage(50),
        };
        // Slot zero is the pit. The right edge of the first panel touches
        // the four cells on the left edge of the second panel.
        let cut = PreparedRelease::new(&state.terrain[2].terrain, &[face]).unwrap();
        assert!(
            state
                .duel
                .commit_releases(&mut state.physics, vec![(2, cut)])
        );
        step(state, false, 0.);
        state.audit().unwrap();
    };
    score(&mut s);
    let f = s.fracture_report().unwrap();
    assert_eq!(f.joints[0].integrity, 0.125);
    assert!(f.joints[1..].iter().all(|j| j.integrity == 1.));
    let mut replay = s.clone();
    for state in [&mut s, &mut replay] {
        score(state);
        assert_eq!(state.fracture_report().unwrap().breaks, 1);
        assert_eq!(state.physics.joint_count(), before - 1);
        for _ in 0..110 {
            step(state, false, 0.);
        }
        state.audit().unwrap();
    }
    assert_eq!(s.observation_hash(), replay.observation_hash());
}

#[test]
fn without_room_for_seven_more_bodies_the_released_deck_stays_whole() {
    let mut s = run(Drop, Sandstone, 19, false);
    let joints = s.physics.joint_count();
    // Admit only the pin's fines and the original one-piece slab.
    s.next_id = s.placement.material_ids_end() - dust::PER_CELL as u64 - 1;
    step(&mut s, true, 0.);
    let r = s.fracture_report().unwrap();
    assert!(r.refused && r.joints.is_empty());
    assert_eq!(s.physics.joint_count(), joints);
    assert_eq!(s.terrain.len(), 2);
    assert_eq!(
        s.terrain[1]
            .terrain
            .cells()
            .iter()
            .filter(|c| c.material != MaterialId::VOID)
            .count(),
        196
    );
    assert_eq!(s.lasers().unwrap()[0].cuts, 1);
    s.audit().unwrap();
}
