use super::*;
use crate::{
    siege::Pressure,
    tanks::{self, TankDamageCause},
};
use engine_rapier::tank::FrameSupport;

fn drop_slab(site: Site, reply: bool, mass: f32) -> Siege {
    let mut game = Siege::new(7, site);
    let initial = game.material_cells();
    advance(&mut game, reply, 19);
    assert_eq!(game.detached_tonnes(), 0.);
    assert_eq!(game.lasers().unwrap()[1].beam.unwrap().durability, Some(5));
    advance(&mut game, reply, 20);
    assert!((game.detached_tonnes() - mass).abs() < 0.001);
    assert_eq!(game.lasers().unwrap()[1].cuts, 1);
    assert_eq!(game.pressure.as_ref().unwrap().first_contact, None);
    check(&game, initial);
    game
}

fn finish(mut game: Siege, reply: bool) -> Pressure {
    let initial = game.material_cells();
    advance(&mut game, reply, 420);
    check(&game, initial);
    assert_eq!(game.world.terrain_diagnostics().rejected_releases, 0);
    let r = game.pressure.unwrap();
    assert_eq!(r.impact_kj, 0.);
    assert_eq!(r.armor, tanks::TANK_HEALTH);
    assert!(r.peak_kn > Pressure::YIELD_KN);
    assert_eq!(
        game.world.tank_snapshot(game.tank).is_none(),
        r.loss.is_some()
    );
    if let Some((_, cause)) = r.loss {
        assert_eq!(cause, TankDamageCause::Crush);
        assert_eq!(r.frame, 0.);
        assert!(r.steady_kj > 0.);
    }
    r
}

#[test]
fn the_same_corner_cut_can_glance_off_or_crush_a_parked_tank() {
    let clear = finish(drop_slab(Site::Press, false, 395.75), false);
    assert!(clear.loaded_ticks > 0 && clear.loaded_ticks < 60);
    assert_eq!(clear.load.unwrap().roof_kn, 0.);
    assert_eq!(clear.frame, 1.);
    let mut parked = drop_slab(Site::Press, true, 395.75);
    advance(&mut parked, true, 60);
    let hit = parked.pressure.as_ref().unwrap();
    assert!(hit.peak_kn > 10. * Pressure::YIELD_KN);
    assert_eq!(hit.frame, 1.);
    let crushed = finish(parked, true);
    assert_eq!(crushed.first_yield, Some(63));
    assert_eq!(crushed.loss, Some((103, TankDamageCause::Crush)));
    assert!(crushed.load.unwrap().window.unwrap().steady);
}

#[test]
fn only_the_lab_discounting_idle_points_detects_this_tilted_press() {
    assert!(
        Siege::new(7, Site::Deck)
            .world
            .physics
            .tanks
            .frame_probe
            .is_none()
    );
    let mut strict = drop_slab(Site::Press, true, 395.75);
    strict
        .world
        .physics
        .tanks
        .frame_probe
        .as_mut()
        .unwrap()
        .support = FrameSupport::AllContacts;
    let r = finish(strict, true);
    assert!(r.loaded_ticks > 300);
    assert_eq!(r.peak_steady_kn, 0.);
    assert_eq!(r.frame, 1.);
}

#[test]
fn a_long_press_can_be_safe_even_with_a_higher_landing_peak() {
    let light = finish(drop_slab(Site::Burial, false, 197.75), false);
    let heavy = finish(drop_slab(Site::Overload, true, 263.75), true);
    assert!(light.peak_kn > heavy.peak_kn);
    assert!(light.loaded_ticks > 360 && light.load.unwrap().roof_kn > 0.);
    assert_eq!(light.frame, 1.);
    assert_eq!(light.steady_kj, 0.);
    assert!(heavy.peak_steady_kn > Pressure::YIELD_KN);
    assert_eq!(heavy.loss, Some((332, TankDamageCause::Crush)));
}

#[test]
fn a_late_escape_keeps_the_damage_from_the_first_squeeze() {
    let clear = finish(drop_slab(Site::Reversal, false, 395.75), false);
    let caught = finish(drop_slab(Site::Reversal, true, 395.75), true);
    assert_eq!(clear.first_contact, caught.first_contact);
    assert!((0.30..0.32).contains(&clear.frame));
    assert_eq!(clear.load.unwrap().roof_kn, 0.);
    assert!(clear.steady_kj > 0. && clear.loss.is_none());
    assert_eq!(caught.loss, Some((254, TankDamageCause::Crush)));
}
