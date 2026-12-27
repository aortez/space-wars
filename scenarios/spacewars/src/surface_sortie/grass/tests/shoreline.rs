use super::habitats::planted;
use super::*;

fn crater(seed: u64, climate: MatchClimate, center: CellCoord) -> SurfaceSortieState {
    let mut game = planted(seed, climate);
    advance(&mut game, 30);
    game.world
        .queue_planet_edit(
            1,
            TerrainEdit {
                brush: Brush::Circle { center, radius: 3 },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    game
}

fn underwater(game: &SurfaceSortieState, planet: usize, cell: [i32; 2]) -> bool {
    let r = field(
        &game.world,
        physics::planet_entity(planet).value(),
        [1000; 2],
    )
    .unwrap();
    game.world.is_point_submerged(position(&r, cell))
}

fn count(bed: &GrassObservation, planet: usize, role: Role) -> usize {
    let support = Some(physics::planet_entity(planet).value());
    bed.tissues
        .iter()
        .filter(|t| t.support == support && t.role == role && t.health > 0)
        .count()
}

#[test]
fn moss_stays_on_the_exposed_bank_when_the_next_step_floods() {
    let mut game = crater(615, MatchClimate::Mild, CellCoord::new(56, 106));
    let initial = game.grass_observation().unwrap();
    advance(&mut game, 26 * 60 - 30);
    let bed = game.grass_observation().unwrap();
    assert!(count(&bed, 1, Role::Moss) > count(&initial, 1, Role::Moss));
    let occupied = |cell| {
        bed.tissues.iter().any(|t| {
            t.role == Role::Moss
                && t.support == Some(physics::planet_entity(1).value())
                && t.cell == cell
        })
    };
    assert!(occupied([59, 107]));
    for cell in [[59, 106], [58, 106]] {
        assert!(underwater(&game, 1, cell));
        assert!(!occupied(cell));
    }
}

#[test]
fn grass_follows_moss_on_the_arid_soil_bank() {
    let mut wet = crater(609, MatchClimate::Arid, CellCoord::new(106, 216));
    let mut dry = wet.clone();
    dry.world.planetary_water = None;
    let start = wet.grass_observation().unwrap();
    let counts =
        |o: &GrassObservation| [Role::Moss, Role::Root, Role::Shoot].map(|role| count(o, 1, role));
    let [moss, roots, shoots] = counts(&start);
    advance(&mut wet, 30);
    let first = wet.grass_observation().unwrap();
    assert_eq!(counts(&first), [moss + 1, roots, shoots]);
    advance(&mut wet, 12 * 60);
    advance(&mut dry, 13 * 60 - 30);
    let end = wet.grass_observation().unwrap();
    let [_, new_roots, new_shoots] = counts(&end);
    assert!(new_roots > roots && new_shoots > shoots);
    assert_eq!(counts(&dry.grass_observation().unwrap()), counts(&start));
    let ground = wet.planet_terrain(1).unwrap();
    assert_eq!(Some(ground), dry.planet_terrain(1));
    for t in end.tissues.iter().filter(|t| {
        t.support == Some(physics::planet_entity(1).value())
            && matches!(t.role, Role::Runner | Role::Root)
    }) {
        assert_eq!(
            ground
                .cell(CellCoord::new(t.cell[0], t.cell[1]))
                .unwrap()
                .material,
            SOIL.id
        );
    }
}

#[cfg(feature = "plant-qualification")]
#[test]
fn water_enters_a_real_crater_and_only_paid_neighbors_colonize_it() {
    let [mut wet, mut dry] = qualification::shoreline_pair();
    let bank = CellCoord::new(79, 115);
    assert_eq!(wet.planet_terrain(0), dry.planet_terrain(0));
    assert_eq!(wet.grass_observation(), dry.grass_observation());
    assert_eq!(
        wet.planet_terrain(0).unwrap().cell(bank).unwrap().material,
        ORE
    );
    assert!(!underwater(&wet, 0, [77, 114]));
    let initial_water = wet.planetary_water_diagnostics().unwrap();
    let mut before = wet.grass_observation().unwrap();
    let mut reached = false;
    for second in 1..=42 {
        let steps = if second == 1 { 30 } else { 60 };
        advance(&mut wet, steps);
        advance(&mut dry, steps);
        let o = wet.grass_observation().unwrap();
        let growth: Vec<_> = o
            .tissues
            .iter()
            .filter(|t| !before.tissues.iter().any(|old| old.id == t.id))
            .collect();
        assert!(growth.len() <= 1);
        if let Some(t) = growth.first().filter(|t| t.role == Role::Moss) {
            let parent = o
                .connections
                .iter()
                .find(|(_, child)| *child == t.id)
                .unwrap()
                .0;
            let source = before.tissues.iter().find(|old| old.id == parent).unwrap();
            assert_eq!(source.support, t.support);
            assert_eq!(
                source.cell[0].abs_diff(t.cell[0]) + source.cell[1].abs_diff(t.cell[1]),
                1
            );
            assert!(!wet.world.is_point_submerged(t.pose.position));
            assert_eq!(o.growth, [20; 3]);
            reached |=
                t.cell == [bank.x, bank.y] && t.support == Some(physics::planet_entity(0).value());
        }
        before = o;
    }
    assert!(reached);
    assert_eq!(wet.planet_terrain(0), dry.planet_terrain(0));
    assert_eq!(
        wet.planet_terrain(0).unwrap().cell(bank).unwrap().material,
        MaterialId::VOID
    );
    assert!(underwater(&wet, 0, [77, 114]));
    let water = wet.planetary_water_diagnostics().unwrap();
    assert!(water.crater_syncs > initial_water.crater_syncs);
    assert!((water.total_volume - initial_water.total_volume).abs() < 1e-6);
    let cells = |g: &SurfaceSortieState| count(&g.grass_observation().unwrap(), 0, Role::Moss);
    assert_eq!((cells(&wet), cells(&dry)), (9, 2));

    // Drain the lake after colonization too. Stored water delays dieback.
    let mut drained = wet.clone();
    drained.world.planetary_water = None;
    advance(&mut drained, 60);
    assert_eq!(cells(&drained), cells(&wet));
    advance(&mut drained, 161 * 60);
    advance(&mut wet, 162 * 60);
    assert_eq!(cells(&drained), 0);
    assert!(cells(&wet) > 0);
}
