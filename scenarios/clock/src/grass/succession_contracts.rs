//! Moss succession on the floor a ceiling opening lit. The organism, its
//! surface supply and its shade tolerance all belong to `engine_core`; these
//! contracts cover the Clock's own admission, bounds and compatibility.
use super::*;
use crate::{
    ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState, ceiling::Phase,
    layout::Layout,
};
use engine_common::{ClockEventKind, ClockEventProfile, Scenario};
use engine_core::plants::Role;
use std::time::Duration;

/// Opening, hold and closing of the reference sequence. Seed 4242 breaks one
/// opening in each corridor, so succession leaves two mats.
const CLOSED_AT: usize = 5 + 300 + 60 + 1;

fn fixture() -> ClockState {
    let mut s = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            // These contracts are about the room's and the sun's light, so
            // the lamps' light on the plants is left out (see `lamps::light`).
            lamp_plant_light: false,
            ..Default::default()
        },
        4242,
    );
    s.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
    ClockScenario::step(
        &mut s,
        &[
            ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
            ClockAction::trigger_event(ClockEventKind::Grass),
        ],
        Duration::ZERO,
    );
    s
}
fn seconds(s: &mut ClockState, n: usize) {
    for _ in 0..n * 60 {
        ClockScenario::step(s, &[], Duration::from_nanos(16_666_667));
    }
}
/// `(organism, cell, health, shade ticks)` for every mat cell, living or dead.
fn mat(s: &ClockState) -> Vec<(u64, [i32; 2], u16, u32)> {
    s.plants()
        .plants
        .observe()
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss)
        .map(|t| (t.organism, t.cell, t.health, t.shade_ticks))
        .collect()
}
fn established() -> ClockState {
    let mut s = fixture();
    seconds(&mut s, CLOSED_AT);
    assert_eq!(s.ceiling.phase, Phase::Closed);
    s
}

#[test]
fn clock_moss_contract_succession_is_bounded_replayable_and_spares_the_grass_patch() {
    let mut s = fixture();
    seconds(&mut s, 60);
    // Nothing is admitted while the light still holds: the mat succeeds the
    // patch, so the grass bound is the one that decides the lit floor.
    assert_eq!(s.ceiling.phase, Phase::Open);
    assert!(mat(&s).is_empty());
    assert_eq!(s.grass_state().living_tissues, MAX_GRASS_TISSUES);
    assert_eq!(s.grass_state().moss_tissues, 0);

    seconds(&mut s, CLOSED_AT - 60);
    assert_eq!(s.ceiling.phase, Phase::Closed);
    let admitted = mat(&s);
    // One mat per opening, each its own organism, placed in the first air row
    // above the floor line.
    let organisms: std::collections::BTreeSet<_> = admitted.iter().map(|m| m.0).collect();
    assert_eq!(organisms.len(), 2);
    assert!((2..=4).contains(&admitted.len()), "{admitted:?}");
    assert!(
        admitted
            .iter()
            .all(|&(_, cell, health, shade)| cell[1] == MOSS_ROW && health == 100 && shade == 0)
    );
    // The grass patch keeps its own bound and its own published counts.
    assert_eq!(s.grass_state().living_tissues, MAX_GRASS_TISSUES);
    assert_eq!(s.grass_state().moss_tissues, admitted.len());

    // Paid spread, bounded by the mat budget rather than by the shared runtime
    // capacity, and confined to the corridors the openings were cut through.
    seconds(&mut s, 600);
    let grown = mat(&s);
    assert_eq!(grown.len(), MAX_MOSS_TISSUES);
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);
    assert!(
        grown
            .iter()
            .all(|&(_, cell, health, _)| { cell[1] == MOSS_ROW && health == 100 })
    );
    let windows = s.plants().moss_columns.clone().expect("retained corridors");
    assert_eq!(windows.len(), crate::ceiling::CORRIDORS);
    assert!(grown.iter().all(|&(_, cell, _, _)| {
        windows
            .iter()
            .any(|&(low, high)| (low..=high).contains(&cell[0]))
    }));
    // The lit patch is gone by now, and the mat is what the floor retains.
    assert_eq!(s.grass_state().living_tissues, 0);
    assert!(s.plants().plants.observe().tissues.len() <= MAX_PLANT_TISSUES);

    let mut replay = fixture();
    seconds(&mut replay, CLOSED_AT + 600);
    assert_eq!(mat(&replay), grown);
    assert_eq!(replay.plants().moss_columns, s.plants().moss_columns);
}

#[test]
fn clock_moss_contract_room_light_sustains_darkness_declines_and_restored_light_recovers() {
    let mut s = established();
    // Spread first: exposure is published from the observation a tick opens
    // with, so a cell grown during that tick has no sample until the next one.
    seconds(&mut s, 600);
    assert_eq!(mat(&s).len(), MAX_MOSS_TISSUES);
    // The ordinary dim room saturates moss where it leaves a grass shoot far
    // below its own threshold, so a closed ceiling still pays the mat.
    assert_eq!(s.grass_state().intensity, 50);
    let o = s.plants().plants.observe();
    for t in o.tissues.iter().filter(|t| t.role == Role::Moss) {
        let exposure = s.plants().exposure.get(&t.id).expect("sampled mat cell");
        assert_eq!(exposure.light, o.config.moss_light_saturation);
        assert!(exposure.surface_contact);
        assert_eq!((t.health, t.shade_ticks, t.shortage_ticks), (100, 0, 0));
    }

    // Sustained darkness stresses the mat, and once the shared decline grace
    // is spent it starts taking damage.
    assert!(s.set_plant_conditions(0, [1000; 2]));
    seconds(&mut s, 10);
    assert!(mat(&s).iter().all(|&(_, _, _, shade)| shade > 0));
    assert!(s.grass_state().moss_stressed > 0);
    assert!(mat(&s).iter().all(|&(_, _, health, _)| health == 100));
    seconds(&mut s, 70);
    let hurt = mat(&s);
    assert!(
        hurt.iter()
            .all(|&(_, _, health, _)| (1..100).contains(&health))
    );

    // Restored room light clears the deficit and heals what survived.
    assert!(s.set_plant_conditions(50, [1000; 2]));
    seconds(&mut s, 30);
    let healed = mat(&s);
    assert_eq!(healed.len(), hurt.len());
    assert!(
        healed
            .iter()
            .all(|&(_, _, health, shade)| health == 100 && shade == 0)
    );
    assert_eq!(s.grass_state().moss_stressed, 0);

    // Darkness held long enough kills it, and no light brings a dead cell back.
    assert!(s.set_plant_conditions(0, [1000; 2]));
    seconds(&mut s, 600);
    assert_eq!(s.grass_state().moss_tissues, 0);
    assert!(s.set_plant_conditions(50, [1000; 2]));
    seconds(&mut s, 120);
    assert_eq!(s.grass_state().moss_tissues, 0);
}

#[test]
fn clock_moss_contract_occupancy_refuses_replacement_and_a_later_opening_reseeds_grass() {
    let mut s = established();
    seconds(&mut s, 600);
    let settled = mat(&s);
    assert_eq!(settled.len(), MAX_MOSS_TISSUES);
    assert_eq!(s.grass_state().living_tissues, 0);

    // A retained mat is not grass occupancy, so the next opening still
    // delivers its layer and still plants its batch.
    ClockScenario::step(
        &mut s,
        &[ClockAction::trigger_event(ClockEventKind::Grass)],
        Duration::ZERO,
    );
    assert_eq!(s.ceiling.phase, Phase::Opening);
    seconds(&mut s, 10);
    assert_eq!(s.ceiling.sequence, 2);
    assert_eq!(s.ceiling.deliveries, 2);
    assert_eq!(s.grass_state().seeded, SEED_BATCH);
    assert_eq!(s.grass_state().refusal, None);
    // The mats are untouched by the new delivery and the new batch.
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);

    // Both organisms share the row above the floor line, and no cell ever
    // carries two tissues whichever one reached it first.
    seconds(&mut s, 300);
    let o = s.plants().plants.observe();
    let cells: std::collections::BTreeSet<_> = o.tissues.iter().map(|t| t.cell).collect();
    assert_eq!(cells.len(), o.tissues.len());
    assert!(o.tissues.iter().any(|t| t.role == Role::Shoot));
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);

    // The lit window is rebuilt for the new sequence rather than widened onto
    // the last one. It is kept per opening index, so a stale window held open
    // by the mat would merge two unrelated openings into a span straddling the
    // face, across floor that neither of them ever lit.
    let layout = Layout::new(s.aspect_ratio());
    let corridors: Vec<(i32, i32)> = crate::ceiling::Ceiling::corridors(layout)
        .into_iter()
        .filter_map(|(left, right)| s.soil().unwrap().columns_within(left, right))
        .collect();
    let lit = s.plants().lit_columns.clone().expect("a live opening");
    assert!(
        lit.iter()
            .all(|w| corridors.iter().any(|c| c.0 <= w.0 && w.1 <= c.1)),
        "lit={lit:?} corridors={corridors:?}"
    );
    // Policies retire with the organism they belong to, so repeated events
    // cannot stack dead ones onto a list that is planned through every tick.
    assert!(s.plants().policies.len() <= residents::MAX_PLANT_ORGANISMS);

    // Closing again leaves the openings that already carry moss alone rather
    // than collecting a second mat on every visit.
    seconds(&mut s, CLOSED_AT);
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);
    let organisms: std::collections::BTreeSet<_> = mat(&s).iter().map(|m| m.0).collect();
    assert_eq!(organisms.len(), 2);

    // A mat lies a row above the soil, so a seed still goes into the dirt
    // beneath it. What the mat refuses is the shoot that seed would raise:
    // that cell is occupied, so there is no replacement and no recharge.
    let mut s = established();
    seconds(&mut s, 600);
    let occupied = mat(&s)[0].1;
    let resident = s
        .plants()
        .plants
        .observe()
        .tissues
        .iter()
        .find(|t| t.cell == occupied)
        .cloned()
        .expect("a settled mat cell");
    s.plant_grass(occupied[0]).expect("dirt beneath the mat");
    seconds(&mut s, 120);
    let still = s
        .plants()
        .plants
        .observe()
        .tissues
        .iter()
        .find(|t| t.cell == occupied)
        .cloned()
        .expect("the mat still holds its cell");
    assert_eq!(
        (still.id, still.organism, still.role, still.health),
        (resident.id, resident.organism, Role::Moss, 100)
    );
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);
}

#[test]
fn clock_moss_contract_contact_damage_support_loss_and_replacement_retire_the_mat() {
    let mut s = established();
    seconds(&mut s, 600);
    let settled = mat(&s);
    assert_eq!(settled.len(), MAX_MOSS_TISSUES);

    // A silhouette over the mat damages it on the same path a crow or a duck
    // uses. Roots stay protected by actual soil; a mat has none above it.
    let cell = settled[0].1;
    let center = s.soil().unwrap().world_point(cell).unwrap();
    let half = s.soil().unwrap().cell() * 0.5;
    let square = vec![
        center + Vec2::new(-half, -half),
        center + Vec2::new(half, -half),
        center + Vec2::new(half, half),
        center + Vec2::new(-half, half),
    ];
    // A brief silhouette brush bruises the mat without instantly erasing it;
    // sustained overlap clobbers and retires the cell.
    let soil = s.soil.take().unwrap();
    s.plants.crush_polygons(
        &soil,
        std::slice::from_ref(&square),
        Duration::from_millis(200),
    );
    s.soil = Some(soil);
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES);
    let bruised = mat(&s)
        .into_iter()
        .find(|&(_, at, _, _)| at == cell)
        .expect("briefly trod moss cell survives bruised");
    assert!((1..100).contains(&bruised.2), "{bruised:?}");
    let soil = s.soil.take().unwrap();
    s.plants
        .crush_polygons(&soil, &[square], Duration::from_secs(1));
    s.soil = Some(soil);
    assert_eq!(s.grass_state().moss_tissues, MAX_MOSS_TISSUES - 1);
    assert!(mat(&s).iter().all(|&(_, at, _, _)| at != cell));

    // Losing the floor retires the rest through the same bounded path as roots.
    let layout = Layout::new(s.aspect_ratio());
    let soil = s.soil.as_mut().unwrap();
    soil.set_surfaces(Vec::new(), SoilSupportState::Drain);
    let added = soil.accounting().added;
    for _ in 0..600 {
        if soil.accounting().exported == added {
            break;
        }
        soil.advance_loss(Duration::from_millis(250));
    }
    assert_eq!(soil.accounting().exported, added);
    soil.set_surfaces(
        surfaces::ordinary(crate::floor::FloorGeometry::closed(layout)),
        SoilSupportState::Ordinary,
    );
    s.plants.revalidate(s.soil.as_ref().unwrap());
    assert_eq!(s.grass_state().moss_tissues, 0);
    assert!(s.plants().plants.observe().tissues.is_empty());

    // Water and meltdown replacement retire the opening, not the material.
    // A mat is committed state on committed soil, and the dim room still feeds
    // it, so it stays exactly where the lit grass cannot: measured over two
    // further minutes, with no soil exported by either event.
    for kind in [ClockEventKind::Aquarium, ClockEventKind::Meltdown] {
        let mut s = established();
        seconds(&mut s, 600);
        let before = s.grass_state().moss_tissues;
        assert_eq!(before, MAX_MOSS_TISSUES);
        ClockScenario::step(&mut s, &[ClockAction::preview_event(kind)], Duration::ZERO);
        assert_eq!(s.ceiling.phase, Phase::Closed);
        assert!(s.plants.apertures.is_empty());
        seconds(&mut s, 120);
        assert_eq!(s.grass_state().moss_tissues, before, "{kind:?}");
        assert_eq!(s.grass_state().moss_dead, 0, "{kind:?}");
        assert_eq!(s.soil().unwrap().accounting().exported, 0, "{kind:?}");
    }

    // A duck crossing takes mat cells at shelf pace, both bruising lightly
    // brushed cells and clobbering cells it walks steadily across (plus soil
    // exported by the course), and the mat heals and regrows from survivors.
    let mut s = established();
    seconds(&mut s, 600);
    s.set_plant_playback(crate::grass::PlantPlayback::Normal);
    ClockScenario::step(
        &mut s,
        &[ClockAction::preview_event(ClockEventKind::Duck)],
        Duration::ZERO,
    );
    // The duck crosses a second time before it leaves. Measure the
    // survivors after the visit so that regrowth sees no further trampling.
    let mut saw_bruised = false;
    for _ in 0..70 {
        seconds(&mut s, 1);
        if mat(&s).iter().any(|&(_, _, h, _)| (1..100).contains(&h)) {
            saw_bruised = true;
        }
    }
    assert!(s.duck_state().is_none());
    assert!(
        saw_bruised,
        "duck crossing should bruise some moss cells without instant-killing every touch"
    );
    let trampled = s.grass_state().moss_tissues;
    assert!(trampled < MAX_MOSS_TISSUES, "{trampled}");
    assert!(s.soil().unwrap().accounting().exported > 0);
    s.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
    seconds(&mut s, 180);
    assert!(s.grass_state().moss_tissues > trampled);
}

#[test]
fn clock_moss_contract_incompatible_event_after_delivery_still_seeds_moss() {
    // Once a Grass ceiling has opened and delivered soil/seeds, an
    // incompatible event (Meltdown, Aquarium, Tanks) retiring the ceiling
    // still establishes moss succession so normal schedules produce moss.
    for kind in [
        ClockEventKind::Meltdown,
        ClockEventKind::Aquarium,
        ClockEventKind::Tanks,
    ] {
        let mut s = fixture();
        seconds(&mut s, 10);
        assert_eq!(s.ceiling.phase, Phase::Open);
        assert!(mat(&s).is_empty());
        ClockScenario::step(&mut s, &[ClockAction::preview_event(kind)], Duration::ZERO);
        assert_eq!(s.ceiling.phase, Phase::Closed, "{kind:?}");
        assert!(
            !mat(&s).is_empty(),
            "expected moss to seed when {kind:?} retired an already-open ceiling"
        );
        assert!(s.plants().moss_columns.is_some(), "{kind:?}");
    }

    // Interrupting during Opening before soil delivery still leaves no mat.
    let mut s = fixture();
    seconds(&mut s, 2);
    assert_eq!(s.ceiling.phase, Phase::Opening);
    assert!(s.soil().is_none());
    ClockScenario::step(
        &mut s,
        &[ClockAction::preview_event(ClockEventKind::Meltdown)],
        Duration::ZERO,
    );
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert!(mat(&s).is_empty());
    assert_eq!(s.plants().moss_columns, None);
}

#[test]
fn clock_plant_contract_bruised_grass_and_moss_visibly_droop_and_heal_back() {
    let mut s = established();
    // Wait a few ticks while both grass shoots and fresh moss mats are alive.
    seconds(&mut s, 2);
    let soil = s.soil().unwrap();
    let o = s.plants().plants.observe();
    let shoot = o
        .tissues
        .iter()
        .find(|t| t.role == Role::Shoot && t.health == 100)
        .cloned()
        .expect("living healthy shoot");
    let moss = o
        .tissues
        .iter()
        .find(|t| t.role == Role::Moss && t.health == 100)
        .cloned()
        .expect("living healthy moss");
    let healthy_shoot_y = residents::shoot_polygon(s.plants(), &shoot, &o, soil).unwrap()[2].y;
    let healthy_moss_y = residents::moss_polygon(&moss, soil).unwrap()[3].y;

    let square_at = |cell: [i32; 2]| {
        let center = s.soil().unwrap().world_point(cell).unwrap();
        let half = s.soil().unwrap().cell() * 0.5;
        vec![
            center + Vec2::new(-half, -half),
            center + Vec2::new(half, -half),
            center + Vec2::new(half, half),
            center + Vec2::new(-half, half),
        ]
    };
    let polys = vec![square_at(shoot.cell), square_at(moss.cell)];
    let soil = s.soil.take().unwrap();
    s.plants
        .crush_polygons(&soil, &polys, Duration::from_millis(200));
    s.soil = Some(soil);

    let o_bruised = s.plants().plants.observe();
    let hurt_shoot = o_bruised
        .tissues
        .iter()
        .find(|t| t.id == shoot.id)
        .expect("briefly trod shoot survives");
    let hurt_moss = o_bruised
        .tissues
        .iter()
        .find(|t| t.id == moss.id)
        .expect("briefly trod moss survives");
    assert!((1..100).contains(&hurt_shoot.health));
    assert!((1..100).contains(&hurt_moss.health));

    // Bruised blades droop and bruised cushions compress toward the floor.
    let soil = s.soil().unwrap();
    let bruised_shoot_y =
        residents::shoot_polygon(s.plants(), hurt_shoot, &o_bruised, soil).unwrap()[2].y;
    let bruised_moss_y = residents::moss_polygon(hurt_moss, soil).unwrap()[3].y;
    assert!(
        bruised_shoot_y < healthy_shoot_y,
        "bruised shoot should droop: {bruised_shoot_y} < {healthy_shoot_y}"
    );
    assert!(
        bruised_moss_y < healthy_moss_y,
        "bruised moss should compress: {bruised_moss_y} < {healthy_moss_y}"
    );

    // Left undisturbed in sufficient room light, the bruised moss heals back
    // to 100 HP and puffs back up to its full height.
    seconds(&mut s, 20);
    let o_healed = s.plants().plants.observe();
    let healed_moss = o_healed
        .tissues
        .iter()
        .find(|t| t.id == moss.id)
        .expect("healed moss cell");
    assert_eq!(healed_moss.health, 100);
    let healed_moss_y = residents::moss_polygon(healed_moss, s.soil().unwrap()).unwrap()[3].y;
    assert!((healed_moss_y - healthy_moss_y).abs() < 1e-5);
}

#[test]
fn clock_moss_contract_cancelled_disabled_and_restarted_ceilings_leave_no_mat() {
    // A cancelled ceiling never reaches the closing boundary succession runs at.
    let mut s = fixture();
    seconds(&mut s, 60);
    s.cancel_ceiling();
    assert_eq!(s.ceiling.phase, Phase::Closed);
    seconds(&mut s, CLOSED_AT);
    assert!(mat(&s).is_empty());
    assert_eq!(s.plants().moss_columns, None);

    // Disabled future seeding refuses the mat as it refuses the seed batch.
    let mut s = fixture();
    let mut settings = s.settings();
    settings.events.grass = false;
    ClockScenario::step(&mut s, &[ClockAction::configure(settings)], Duration::ZERO);
    seconds(&mut s, CLOSED_AT);
    assert!(mat(&s).is_empty());
    assert_eq!(s.plants().moss_columns, None);

    // A restart keeps nothing: the mat is retained state, not a saved setting.
    let mut s = established();
    seconds(&mut s, 120);
    assert!(s.grass_state().moss_tissues > 0);
    let fresh = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            ..Default::default()
        },
        4242,
    );
    assert!(mat(&fresh).is_empty());
    assert_eq!(fresh.plants().moss_columns, None);
    assert_eq!(fresh.grass_state().moss_tissues, 0);
}

/// A 4:3 Clock at the cabinet's own reading and launch seed. Grass is requested
/// at tick 0 and the state returned at the second before the ceiling closes.
fn picade_fixture(seed: u64) -> ClockState {
    let mut s = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            aspect_ratio: 1024.0 / 768.0,
            // These contracts are about the room's and the sun's light, so
            // the lamps' light on the plants is left out (see `lamps::light`).
            lamp_plant_light: false,
            ..Default::default()
        },
        seed,
    );
    s.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
    ClockScenario::step(
        &mut s,
        &[
            ClockAction::set_reading(ClockReading::new(19, 42, 0).unwrap()),
            ClockAction::trigger_event(ClockEventKind::Grass),
        ],
        Duration::ZERO,
    );
    seconds(&mut s, CLOSED_AT - 2);
    assert_eq!(s.ceiling.phase, Phase::Closing);
    s
}
/// Column ranges of the lit spans, and every column whose mat row is occupied.
fn spans_and_occupied(s: &ClockState) -> (Vec<(i32, i32)>, Vec<i32>) {
    let layout = Layout::new(s.aspect_ratio());
    let soil = s.soil.as_ref().expect("soil");
    let spans = s
        .ceiling
        .lit_spans(layout)
        .iter()
        .filter_map(|&(left, right)| soil.columns_within(left, right))
        .collect();
    let occupied = s
        .plants()
        .plants
        .observe()
        .tissues
        .iter()
        .filter(|t| t.cell[1] == MOSS_ROW)
        .map(|t| t.cell[0])
        .collect();
    (spans, occupied)
}

/// The sequence measured on `sw-picade` on 2026-11-02: one opening seven
/// columns wide, and the batch raises a shoot in every one of them, so the
/// near edge is occupied when the ceiling closes. The mat is seated in the
/// nearest free column beside the span instead of being refused outright.
#[test]
fn clock_moss_contract_a_filled_span_seats_its_mat_beside_the_patch() {
    let mut s = picade_fixture(12616578969279246616);
    let (spans, occupied) = spans_and_occupied(&s);
    assert_eq!(spans.len(), 1, "{spans:?}");
    let (low, high) = spans[0];
    assert!(
        (low..=high).all(|x| occupied.contains(&x)),
        "{low}..={high} against {occupied:?}"
    );
    assert!(mat(&s).is_empty());

    seconds(&mut s, 2);
    assert_eq!(s.ceiling.phase, Phase::Closed);
    let admitted = mat(&s);
    // One mat organism is seated beside the filled span; because the inward
    // margin is open, it may already have paid for its first neighbour by the
    // second biology step after closing.
    let organisms: std::collections::BTreeSet<_> = admitted.iter().map(|m| m.0).collect();
    assert_eq!(organisms.len(), 1, "{admitted:?}");
    assert!((1..=2).contains(&admitted.len()), "{admitted:?}");
    let (_, seed_cell, _, _) = admitted[0];
    assert!(
        seed_cell[0] == low - 1 || seed_cell[0] == high + 1,
        "{seed_cell:?} is not beside {low}..={high}"
    );
    let windows = s.plants().moss_columns.clone().expect("retained corridors");
    let corridor = windows
        .iter()
        .find(|&&(start, end)| start <= low && high <= end)
        .copied()
        .expect("the span's corridor");
    for &(_, cell, health, shade) in &admitted {
        assert_eq!(cell[1], MOSS_ROW);
        assert_eq!((health, shade), (100, 0));
        assert!((corridor.0..=corridor.1).contains(&cell[0]));
    }
    assert_eq!(s.grass_state().moss_tissues, admitted.len());
    assert_eq!(s.grass_state().living_tissues, 28);

    // From there the mat spreads along its expanded corridor like any other,
    // to every column of it: at 4:3 the expanded corridor is narrower than
    // the 36-cell bound.
    seconds(&mut s, 600);
    let grown = mat(&s);
    let width = (corridor.1 - corridor.0 + 1) as usize;
    assert!(width < MAX_MOSS_TISSUES, "{corridor:?}");
    assert_eq!(grown.len(), width, "{grown:?}");
    assert!(grown.iter().all(|&(_, cell, health, _)| {
        cell[1] == MOSS_ROW && health == 100 && (corridor.0..=corridor.1).contains(&cell[0])
    }));
    assert_eq!(s.grass_state().moss_tissues, width);
    assert_eq!(s.grass_state().living_tissues, 0);
}

/// Twelve seeds at 4:3, where the corridors seat spans of three to twelve
/// columns and the batch fills most of them to the edge: every opening seats
/// one mat, in a free column of its own corridor.
#[test]
fn clock_moss_contract_four_by_three_openings_each_seat_a_mat() {
    let mut filled_edges = 0;
    for seed in 1..=12 {
        let mut s = picade_fixture(seed);
        let (spans, occupied) = spans_and_occupied(&s);
        filled_edges += spans
            .iter()
            .filter(|(low, _)| occupied.contains(low))
            .count();
        seconds(&mut s, 2);
        assert_eq!(s.ceiling.phase, Phase::Closed);
        let admitted = mat(&s);
        let organisms: std::collections::BTreeSet<_> = admitted.iter().map(|m| m.0).collect();
        assert_eq!(
            organisms.len(),
            spans.len(),
            "seed {seed}: {spans:?} {admitted:?}"
        );
        let windows = s.plants().moss_columns.clone().expect("retained corridors");
        for &(_, cell, health, shade) in &admitted {
            assert_eq!(cell[1], MOSS_ROW);
            assert_eq!((health, shade), (100, 0));
            assert!(!occupied.contains(&cell[0]), "seed {seed}: {cell:?}");
            assert!(
                windows
                    .iter()
                    .any(|&(start, end)| (start..=end).contains(&cell[0]))
            );
        }
        // A mat may already have paid for a first neighbour at the boundary.
        assert!(
            admitted.len() <= 2 * spans.len(),
            "seed {seed}: {admitted:?}"
        );
        assert_eq!(s.grass_state().moss_tissues, admitted.len());
    }
    // The rule is exercised: before it, each of these spans kept no mat.
    assert!(filled_edges >= 8, "{filled_edges} filled near edges");
}

#[test]
fn clock_plant_contract_trample_resource_loss_is_timestep_invariant() {
    let make_bed = || {
        let mut s = ClockScenario::init(
            ClockConfig {
                event_profile: ClockEventProfile::Off,
                lamp_plant_light: false,
                ..Default::default()
            },
            351,
        );
        s.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
        s.admit_soil();
        let soil = s.soil.as_ref().unwrap();
        s.plants.plant_moss(soil, 80).expect("moss seed");
        seconds(&mut s, 74);
        s
    };

    let square_at = |s: &ClockState, cell: [i32; 2]| {
        let soil = s.soil().unwrap();
        let center = soil.world_point(cell).unwrap();
        let half = soil.cell() * 0.5;
        vec![
            center + Vec2::new(-half, -half),
            center + Vec2::new(half, -half),
            center + Vec2::new(half, half),
            center + Vec2::new(-half, half),
        ]
    };

    let base = make_bed();
    let mut cells: Vec<_> = base
        .plants()
        .plants
        .observe()
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss && t.health == 100)
        .map(|t| (t.cell[0], t.id, t.cell))
        .collect();
    cells.sort_by_key(|&(col, _, _)| col);
    let mid = cells.len() / 2;
    assert!(mid >= 1 && mid + 1 < cells.len(), "{cells:?}");
    let (_, first_id, first_cell) = cells[mid - 1];
    let (_, second_id, second_cell) = cells[mid];
    assert_eq!(first_cell[0] + 1, second_cell[0]);

    let total_ns: u64 = 416_666_675; // > 100 HP at 240 HP/s

    // 1. Equal-HP simultaneous lethal contact must match Core's `damage_many`
    //    regardless of how `dt` is partitioned.
    let mut expected_ref = make_bed();
    expected_ref
        .plants
        .plants
        .damage_many(&[first_id, second_id], 100)
        .expect("simultaneous damage");
    let soil = expected_ref.soil.take().unwrap();
    expected_ref.plants.revalidate(&soil);
    expected_ref.soil = Some(soil);
    let ref_obs = expected_ref.plants().plants.observe();

    for steps in [1u64, 25, 100] {
        let mut s = make_bed();
        let polys = vec![square_at(&s, first_cell), square_at(&s, second_cell)];
        let base_step = total_ns / steps;
        let rem = total_ns % steps;
        let soil = s.soil.take().unwrap();
        for i in 0..steps {
            let ns = base_step + u64::from(i < rem);
            s.plants
                .crush_polygons(&soil, &polys, Duration::from_nanos(ns));
        }
        s.soil = Some(soil);
        let obs = s.plants().plants.observe();
        assert_eq!(obs.ledger.loss, ref_obs.ledger.loss, "steps={steps}");
        let stores: Vec<_> = obs.tissues.iter().map(|t| (t.id, t.stores)).collect();
        let ref_stores: Vec<_> = ref_obs.tissues.iter().map(|t| (t.id, t.stores)).collect();
        assert_eq!(stores, ref_stores, "steps={steps}");
    }

    // 2. When one adjacent cell is pre-bruised (dies earlier), single-step and
    //    multi-step trampling must preserve chronological death order and yield
    //    identical survivor stores and ledger losses.
    let mut results = Vec::new();
    for steps in [1u64, 25, 100] {
        let mut s = make_bed();
        s.plants
            .plants
            .damage(second_id, 4)
            .expect("pre-bruise second cell");
        let polys = vec![square_at(&s, first_cell), square_at(&s, second_cell)];
        let base_step = total_ns / steps;
        let rem = total_ns % steps;
        let soil = s.soil.take().unwrap();
        for i in 0..steps {
            let ns = base_step + u64::from(i < rem);
            s.plants
                .crush_polygons(&soil, &polys, Duration::from_nanos(ns));
        }
        s.soil = Some(soil);
        let obs = s.plants().plants.observe();
        let stores: Vec<_> = obs.tissues.iter().map(|t| (t.id, t.stores)).collect();
        results.push((steps, obs.ledger.loss, stores));
    }
    for &(steps, loss, ref stores) in &results[1..] {
        assert_eq!(
            loss, results[0].1,
            "pre-bruised loss mismatch at steps={steps}"
        );
        assert_eq!(
            stores, &results[0].2,
            "pre-bruised stores mismatch at steps={steps}"
        );
    }
}

#[test]
fn clock_moss_contract_uprooted_clipping_never_masks_shadow_or_placement() {
    // Growth frontier probing: an uprooted clipping clears `support` while
    // retaining its former cell coordinates, so it must not suppress probing
    // an opaque shadow above that column.
    let mut s = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            lamp_plant_light: false,
            ..Default::default()
        },
        351,
    );
    s.set_plant_playback(crate::grass::PlantPlayback::OnePerSecond);
    s.admit_soil();
    s.plant_grass(10).expect("grass seed");
    seconds(&mut s, 4);
    assert!(
        s.plants()
            .plants
            .observe()
            .tissues
            .iter()
            .any(|t| t.cell == [10, MOSS_ROW] && t.support.is_some()),
        "attached shoot at [10, MOSS_ROW]"
    );
    // Lift the grass organism into a free clipping on the next biology tick.
    let lift_tick = s.plants().plants.observe().tick + 1;
    s.plants.trial_at = Some(lift_tick);
    seconds(&mut s, 1);
    assert!(
        s.plants()
            .plants
            .observe()
            .tissues
            .iter()
            .any(|t| t.cell == [10, MOSS_ROW] && t.support.is_none()),
        "uprooted clipping still records former cell [10, MOSS_ROW]"
    );

    let soil = s.soil.take().unwrap();
    s.plants.plant_moss(&soil, 9).expect("moss at column 9");
    s.plants.moss_columns = Some(vec![(9, 10)]);
    let center = soil.world_point([10, MOSS_ROW]).unwrap() + engine_core::Vec2::Y * 4.0;
    let h = 0.4 * soil.cell();
    s.plants.host_polygons = vec![vec![
        center + engine_core::Vec2::new(h, h),
        center + engine_core::Vec2::new(-h, h),
        center + engine_core::Vec2::new(-h, -h),
        center + engine_core::Vec2::new(h, -h),
    ]];
    s.plants
        .advance(Duration::from_secs(6), &soil, None, &[], Vec::new());
    s.soil = Some(soil);
    let obs = s.plants().plants.observe();
    assert!(
        !obs.tissues
            .iter()
            .any(|t| t.role == Role::Moss && t.cell == [10, MOSS_ROW]),
        "moss must not grow into shaded column 10 behind an uprooted clipping"
    );

    // Placement scan: an uprooted clipping's former cell coordinate must not
    // cause `introduce_moss` to skip that free dirt column.
    let mut p = fixture();
    seconds(&mut p, 10);
    let layout = Layout::new(p.aspect_ratio());
    let spans = p.ceiling.lit_spans(layout);
    let first_inner = {
        let soil = p.soil().unwrap();
        let (low, high) = soil.columns_within(spans[0].0, spans[0].1).unwrap();
        high.max(low)
    };
    // Clear existing shoots and seed a single grass organism at the exact
    // column `introduce_moss` checks first, then uproot it into a clipping.
    p.plants = ClockPlants::new(351);
    p.plants.playback = crate::grass::PlantPlayback::OnePerSecond;
    p.plant_grass(first_inner).expect("seed at inner edge");
    seconds(&mut p, 4);
    let lift_tick = p.plants().plants.observe().tick + 1;
    p.plants.trial_at = Some(lift_tick);
    seconds(&mut p, 1);
    assert!(
        p.plants()
            .plants
            .observe()
            .tissues
            .iter()
            .any(|t| t.cell == [first_inner, MOSS_ROW] && t.support.is_none()),
        "uprooted clipping holds former inner-edge coordinate {first_inner}"
    );
    p.introduce_moss();
    assert!(
        mat(&p)
            .iter()
            .any(|&(_, cell, _, _)| cell == [first_inner, MOSS_ROW]),
        "introduce_moss should seat moss at free column {first_inner} despite uprooted clipping"
    );
}

#[test]
fn clock_moss_contract_disabled_delivery_and_retained_soil_reuse() {
    let retain_soil_without_moss = || {
        let mut s = fixture();
        seconds(&mut s, 10);
        assert!(s.soil().is_some());
        s.cancel_ceiling();
        assert!(mat(&s).is_empty());
        s
    };

    // Disabling Grass during Opening cancels delivery for that sequence; even
    // with retained soil already on the floor and Grass re-enabled later, an
    // incompatible event must not seed moss for the undelivered sequence.
    let mut s = retain_soil_without_moss();
    let deliveries_before = s.ceiling.deliveries;
    ClockScenario::step(
        &mut s,
        &[ClockAction::trigger_event(ClockEventKind::Grass)],
        Duration::ZERO,
    );
    seconds(&mut s, 1);
    assert_eq!(s.ceiling.phase, Phase::Opening);
    let mut off = s.settings();
    off.events.grass = false;
    ClockScenario::step(&mut s, &[ClockAction::configure(off)], Duration::ZERO);
    seconds(&mut s, 9);
    assert_eq!(s.ceiling.phase, Phase::Open);
    assert_eq!(s.ceiling.deliveries, deliveries_before);
    let mut on = s.settings();
    on.events.grass = true;
    ClockScenario::step(&mut s, &[ClockAction::configure(on)], Duration::ZERO);
    ClockScenario::step(
        &mut s,
        &[ClockAction::preview_event(ClockEventKind::Meltdown)],
        Duration::ZERO,
    );
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert!(
        mat(&s).is_empty(),
        "retiring an undelivered ceiling must not seed moss on retained soil"
    );

    // Same undelivered sequence reaching natural closing also leaves no mat.
    let mut s = retain_soil_without_moss();
    ClockScenario::step(
        &mut s,
        &[ClockAction::trigger_event(ClockEventKind::Grass)],
        Duration::ZERO,
    );
    seconds(&mut s, 1);
    let mut off = s.settings();
    off.events.grass = false;
    ClockScenario::step(&mut s, &[ClockAction::configure(off)], Duration::ZERO);
    seconds(&mut s, 9);
    let mut on = s.settings();
    on.events.grass = true;
    ClockScenario::step(&mut s, &[ClockAction::configure(on)], Duration::ZERO);
    seconds(&mut s, CLOSED_AT - 10);
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert!(
        mat(&s).is_empty(),
        "natural close of an undelivered ceiling must not seed moss"
    );

    // Conversely, an enabled opening that legitimately reuses retained soil
    // completes delivery and seeds moss if retired by Meltdown.
    let mut s = retain_soil_without_moss();
    let deliveries_before = s.ceiling.deliveries;
    ClockScenario::step(
        &mut s,
        &[ClockAction::trigger_event(ClockEventKind::Grass)],
        Duration::ZERO,
    );
    seconds(&mut s, 10);
    assert_eq!(s.ceiling.phase, Phase::Open);
    assert_eq!(s.ceiling.deliveries, deliveries_before + 1);
    ClockScenario::step(
        &mut s,
        &[ClockAction::preview_event(ClockEventKind::Meltdown)],
        Duration::ZERO,
    );
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert!(
        !mat(&s).is_empty(),
        "delivered opening reusing retained soil should still seed moss on Meltdown"
    );
}

#[test]
fn clock_moss_contract_chess_cancels_open_ceiling_without_seeding_moss() {
    // At shelf playback, freshly seeded grass has not grown tall shoots yet so
    // Chess can admit while the ceiling is Open. Chess cancels the ceiling
    // directly without seeding new moss that could obstruct its validated stage.
    let mut s = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            lamp_plant_light: false,
            ..Default::default()
        },
        4242,
    );
    ClockScenario::step(
        &mut s,
        &[
            ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
            ClockAction::trigger_event(ClockEventKind::Grass),
        ],
        Duration::ZERO,
    );
    seconds(&mut s, 10);
    assert_eq!(s.ceiling.phase, Phase::Open);
    assert!(s.soil().is_some());
    assert!(mat(&s).is_empty());

    ClockScenario::step(
        &mut s,
        &[ClockAction::preview_event(ClockEventKind::Chess)],
        Duration::ZERO,
    );
    assert!(s.chess_visit.is_some(), "Chess should admit at shelf pace");
    assert_eq!(s.ceiling.phase, Phase::Closed);
    assert!(
        mat(&s).is_empty(),
        "Chess admission cancels the ceiling without planting moss over its stage"
    );
}
