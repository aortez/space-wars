//! Seed 12 lands just left of the flowering blade on the right hill.
//! Use the grass-only control for an uninterrupted landing. In ordinary
//! play a neighboring mat occupies the future shoot's cell during soaking.
use super::*;
use engine_common::{RenderColor, RenderPrimitive};
use qualification::Balance;

fn duel(shape: GrainShape) -> ScorchedState {
    let mut s = client_with(12, Preset::GrassOnly);
    s.config.shape = shape;
    s.command(Command::Demo);
    s.command(Command::Reset);
    s
}

#[test]
fn a_ripe_head_sheds_a_paid_seed_that_grows_a_new_patch_under_fire() {
    for shape in SHAPES {
        let mut s = duel(shape);
        let initial = observed(&s);
        let mut balance = Balance::default();
        let mut advance = |s: &mut ScorchedState| {
            steps(s, FIXED_HZ);
            let o = observed(s);
            balance.check(s.grass().unwrap(), &o);
            assert!(o.tissues.len() <= CAPACITY);
            assert!(o.ledger.results.len() <= PATCHES);
            assert!(s.grass().unwrap().patches.len() <= PATCHES + plants::grass::MAX_OFFSPRING);
            o
        };
        for _ in 0..5 {
            let o = advance(&mut s);
            assert!(o.grass_seeds.head.is_some() && o.grass_seeds.pending.is_none());
        }
        let release = advance(&mut s);
        assert!(s.fighting() && s.shots > 0);
        let seed = release.grass_seeds.pending.as_ref().unwrap();
        let head = release.grass_seeds.head.as_ref().unwrap();
        assert_eq!(seed.released, release.tick);
        assert_eq!(seed.grass.traits.starting_reserves, [18; 3]);
        let paused = s.grass().unwrap().inspection();
        assert_eq!(paused["seeds"]["head"]["stage"], "ripe");
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        let frame = ScorchedScenario::render_frame(&s);
        let gold = RenderColor::rgb(1., 0.78, 0.15);
        let mut shapes = frame.layers.iter().flat_map(|l| &l.primitives);
        assert!(shapes.clone().any(
            |p| matches!(p, RenderPrimitive::Polygon(p) if p.fill.is_some_and(|f| f.color == gold))
        ));
        assert!(shapes.any(
            |p| matches!(p, RenderPrimitive::Circle(c) if c.stroke.is_none() && c.fill.is_some_and(|f| f.color == gold))
        ));
        assert_eq!(s.grass().unwrap().inspection(), paused);
        let mut replay = s.clone();
        for wet in [0, 1, 2] {
            let o = advance(&mut s);
            assert_eq!(o.grass_seeds.pending.unwrap().moist_ticks, wet);
            assert!(o.parents.is_empty());
        }
        let born = advance(&mut s);
        assert!(s.fighting());
        assert_eq!(born.grass_seeds.sprouted, 1);
        assert!(born.grass_seeds.pending.is_none());
        assert!(born.ledger.results.len() < PATCHES);
        let (&child, &parent) = born.parents.first_key_value().unwrap();
        assert_eq!(parent, seed.parent);
        let root = born.tissues.iter().find(|t| t.organism == child).unwrap();
        assert_eq!(root.role, Role::Root);
        assert_eq!(root.support, Some(seed.grass.support));
        assert_eq!(root.cell, seed.grass.origin);
        assert_eq!(root.stores, seed.grass.traits.starting_reserves);
        steps(&mut replay, 4 * FIXED_HZ);
        assert_eq!(s.observation_hash(), replay.observation_hash());
        for _ in 10..20 {
            advance(&mut s);
        }
        assert!(live_shoots(&s, child) > 0);
        advance(&mut s);
        let spent = advance(&mut s);
        assert!(!spent.tissues.iter().any(|t| t.id == head.shoot));
        assert!(spent.grass_seeds.head.is_none());
        s.command(Command::Reset);
        assert_eq!(observed(&s), initial);
    }
}

#[test]
fn cutting_the_head_stops_release_but_cannot_recall_a_paid_seed() {
    let mut s = duel(GrainShape::Hexagon);
    steps(&mut s, 5 * FIXED_HZ);
    let head = observed(&s).grass_seeds.head.unwrap().shoot;
    let mut cut = s.clone();
    recovery::break_tissue(&mut cut, head);
    steps(&mut cut, FIXED_HZ);
    assert!(observed(&cut).grass_seeds.pending.is_none());

    steps(&mut s, FIXED_HZ);
    let seed = observed(&s).grass_seeds.pending.unwrap();
    // Give the new tissue a physical pose, then break the entire parent
    // in a single damage pass while the seed is in flight.
    steps(&mut s, 1);
    let o = observed(&s);
    let damage = s.duel.grass.as_mut().unwrap().damage.as_mut().unwrap();
    for t in o.tissues.iter().filter(|t| t.organism == seed.parent) {
        assert!(damage.absorb(engine_rapier::grass::damage::TISSUE | t.id, 1.));
    }
    s.duel.finish_grass_damage(&s.physics, &[]);
    assert!(
        observed(&s)
            .tissues
            .iter()
            .all(|t| t.organism != seed.parent || t.health == 0)
    );
    s.set_two_player(true);
    for tank in &mut s.duel.tanks {
        tank.absorb(tank.armor.remaining());
    }
    steps(&mut s, 4 * FIXED_HZ);
    assert!(!s.fighting() && s.winner().is_none());
    let o = observed(&s);
    assert_eq!(o.grass_seeds.sprouted, 1);
    assert_eq!(o.parents.values().next(), Some(&seed.parent));
    steps(&mut s, 2 * FIXED_HZ);
    assert!(
        !s.grass()
            .unwrap()
            .patches
            .iter()
            .any(|(id, _)| *id == seed.parent)
    );
    assert_eq!(observed(&s).parents, o.parents);
}

#[test]
fn losing_the_landing_interrupts_soaking_and_eventually_costs_the_seed() {
    let mut s = duel(GrainShape::Hexagon);
    steps(&mut s, 8 * FIXED_HZ);
    let seed = observed(&s).grass_seeds.pending.unwrap();
    assert_eq!(seed.moist_ticks, 1);
    let [x, y] = seed.grass.origin;
    let site = CellCoord::new(x, y);
    let mut covered = s.clone();
    let at = foot(&ground(&s.duel, &s.physics).unwrap(), [x, y + 1]);
    screen(&mut covered, at + Vec2::Y * 0.5);
    steps(&mut covered, 2 * FIXED_HZ);
    assert_eq!(
        observed(&covered).grass_seeds.pending.unwrap().moist_ticks,
        0
    );

    paint(&mut s, &[site], MaterialId(7));
    steps(&mut s, FIXED_HZ);
    let blocked = observed(&s).grass_seeds.pending.unwrap();
    assert_eq!(blocked.moist_ticks, 0);
    assert!(seed_position(&s, &blocked, 9, 0.).is_none());
    let mut restored = s.clone();
    paint(&mut restored, &[site], DIRT);
    steps(&mut restored, 2 * FIXED_HZ);
    assert_eq!(
        observed(&restored).grass_seeds.pending.unwrap().moist_ticks,
        2
    );
    steps(&mut restored, FIXED_HZ);
    assert_eq!(observed(&restored).grass_seeds.sprouted, 1);
    steps(&mut s, (seed.released as u32 + 95 - 9) * FIXED_HZ);
    assert_eq!(observed(&s).grass_seeds.pending.as_ref(), Some(&blocked));
    steps(&mut s, FIXED_HZ);
    let expired = observed(&s);
    assert_eq!(expired.grass_seeds.expired, 1);
    assert!(expired.grass_seeds.pending.is_none() && expired.parents.is_empty());
    assert!(expired.ledger.loss.iter().all(|&v| v >= 18));
}

#[test]
fn a_new_cushion_can_claim_a_gap_while_a_seed_is_soaking() {
    let mut game = client(12);
    game.command(Command::Demo);
    game.command(Command::Reset);
    let mut control = duel(game.config.shape);
    for s in [&mut game, &mut control] {
        steps(s, 8 * FIXED_HZ);
    }
    let seed = observed(&game).grass_seeds.pending.unwrap();
    assert_eq!(seed.moist_ticks, 1);
    assert_eq!(
        observed(&control).grass_seeds.pending.unwrap().grass.origin,
        seed.grass.origin
    );
    let [x, y] = seed.grass.origin;
    let gap = [x, y + 1];
    assert!(observed(&game).tissues.iter().all(|t| t.cell != gap));
    for s in [&mut game, &mut control] {
        steps(s, 2 * FIXED_HZ);
    }
    let o = observed(&game);
    assert!(
        o.tissues.iter().any(|t| t.cell == gap
            && t.role == Role::Moss
            && t.support == Some(seed.grass.support))
    );
    assert_eq!(o.grass_seeds.pending.unwrap().moist_ticks, 0);
    assert_eq!(o.grass_seeds.sprouted, 0);
    assert_eq!(observed(&control).grass_seeds.sprouted, 1);
}
