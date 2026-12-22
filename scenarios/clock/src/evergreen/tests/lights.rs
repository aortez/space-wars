use super::*;
use crate::theme::{FADE_TICKS, Look};
use engine_common::{ClockTheme, ClockThemeChoice, RenderCircle, RenderPrimitive};

fn lights(s: &ClockState) -> Vec<RenderCircle> {
    crate::render::render_unlit(s)
        .layers
        .into_iter()
        .filter(|layer| layer.z == crate::render::INACTIVE_CELL_LAYER)
        .flat_map(|layer| layer.primitives)
        .filter_map(|p| match p {
            RenderPrimitive::Circle(c) => Some(c),
            _ => None,
        })
        .collect()
}

#[test]
fn christmas_fades_with_the_face_and_leaves_the_grove_and_snow_alone() {
    let mut normal = grove::start(42, 4. / 3.);
    let mut festive = grove::start(42, 4. / 3.);
    for s in [&mut normal, &mut festive] {
        advance(s, GROW_TICKS as usize);
        assert!(lights(s).is_empty());
    }
    let mut settings = festive.settings();
    settings.theme = ClockThemeChoice::Christmas;
    ClockScenario::step(
        &mut festive,
        &[ClockAction::configure(settings)],
        Duration::ZERO,
    );
    assert!(lights(&festive).is_empty());
    // Compare the half-faded tree against a settled Christmas twin at the same
    // scene tick so gentle bulb twinkle matches tick-for-tick while alpha halves.
    let mut settled = grove::start(42, 4. / 3.);
    advance(&mut settled, GROW_TICKS as usize);
    let mut settled_settings = settled.settings();
    settled_settings.theme = ClockThemeChoice::Christmas;
    ClockScenario::step(
        &mut settled,
        &[ClockAction::configure(settled_settings)],
        Duration::ZERO,
    );
    advance(&mut settled, FADE_TICKS as usize);
    // Catch `festive` up to `settled`'s tick at its own half-fade.
    advance(&mut festive, FADE_TICKS as usize / 2);
    let half = lights(&festive);
    assert!(!half.is_empty());
    ClockScenario::step(&mut festive, &[], Duration::ZERO);
    assert_eq!(lights(&festive), half, "paused twinkle stays still");
    let mut twin = grove::start(42, 4. / 3.);
    advance(&mut twin, GROW_TICKS as usize + FADE_TICKS as usize / 2);
    twin.look = Look::settled(ClockTheme::Christmas);
    let full_same_tick = lights(&twin);
    assert_eq!(half.len(), full_same_tick.len());
    for (a, b) in half.iter().zip(&full_same_tick) {
        assert!((a.center.x - b.center.x).abs() < 1e-4 && (a.center.y - b.center.y).abs() < 1e-4);
        assert!((a.radius - b.radius).abs() < 1e-4);
        assert!((a.fill.unwrap().color.a - b.fill.unwrap().color.a * 0.5).abs() < 1e-5);
    }
    advance(&mut festive, FADE_TICKS as usize / 2);
    let full = lights(&festive);
    assert_eq!(half.len(), full.len());
    // Twinkle gently breathes over time when advancing.
    assert_ne!(
        full_same_tick, full,
        "evergreen lights should gently twinkle over time"
    );
    // Include an ordinary plant step and the first snow loads.
    advance(&mut festive, 420 - FADE_TICKS as usize);
    advance(&mut normal, 420);
    assert_eq!(festive.evergreens(), normal.evergreens());
    assert_eq!(festive.snow_state(), normal.snow_state());
}

#[test]
fn the_lights_follow_their_branch_and_go_out_beyond_a_break() {
    let mut s = grown();
    s.look = Look::settled(ClockTheme::Christmas);
    let before = lights(&s);
    let tree = &s.grove[0];
    let world = s.arena.world_mut().unwrap();
    // Pick a lit twig whose parent can break, leaving the twig's own
    // hinge intact. Move the twig alone without advancing biology.
    let (twig, parent) = tree
        .wood
        .values()
        .find_map(|b| {
            let parent = tree.wood.get(&b.parent)?;
            b.foliage.iter().find_map(|t| {
                let p = b.frame(world).point(cell(t.cell));
                before
                    .iter()
                    .any(|c| c.center.x == p.x && c.center.y == p.y)
                    .then_some((b.body, parent.hinge()))
            })
        })
        .unwrap();
    let pose = Frame::of(world, twig);
    assert!(world.set_pose(twig, pose.at + Vec2::Y * 20., pose.angle, true));
    let moved = lights(&s);
    assert_eq!(before.len(), moved.len());
    let shifted = moved.iter().zip(&before).find(|(a, b)| a != b).unwrap();
    assert!((shifted.0.center.y - shifted.1.center.y - 20.).abs() < 0.001);
    s.grove[0].separate(s.arena.world_mut().unwrap(), parent);
    let after = lights(&s);
    assert!(!after.is_empty() && after.len() < moved.len());
    assert!(!after.contains(shifted.0));
    assert!(after.iter().all(|c| before.contains(c)));
}
