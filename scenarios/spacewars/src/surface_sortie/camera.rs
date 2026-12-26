//! Read-only camera intent. Temporal presentation state belongs to the client.

use super::*;

pub const COMBAT_ENTER_DISTANCE: f32 = 260.0;
pub const COMBAT_EXIT_DISTANCE: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraFocus {
    Vehicle,
    Spaceling,
}

/// A desired composition plus the active actor whose motion should be followed
/// without delay. Neither this value nor the client's camera history feeds AI
/// observations, physics, or gameplay decisions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraTarget {
    pub camera: Camera2,
    pub anchor: RenderPoint,
    pub focus: CameraFocus,
    pub framed_opponent: bool,
}

pub(super) fn target(
    state: &SurfaceSortieState,
    player: usize,
    hold_combat_frame: bool,
) -> CameraTarget {
    let snapshot = state.spaceling_snapshot(player);
    let tank = state.pilots[player]
        .tank()
        .and_then(|tank| state.tank_snapshot(tank));
    let ship = &state.world.ships[state.pilots[player].vehicle.0];
    let parked = state.vehicle_settled(player);
    let mut framed_opponent = false;
    let (center, height, rotation) = if let Some(snapshot) = snapshot {
        let pilot = snapshot.motion.position;
        let horizon = Camera2::rotation_for_up(snapshot.up.x, snapshot.up.y);
        let ship_center = ship.position + physics::ship_pivot(ship.form);
        if let Some(pad) = state.heavy_launch(player)
            && !(state.combat_enabled() && pad.launch_phase_complete())
        {
            if pad.airborne {
                let focus_pos = if pad.harnessed {
                    pad.core_position.map_or(pad.tank.position, |(pos, _)| pos)
                } else {
                    pilot
                };
                if pad.orbital_target
                    && let Some(target) = pad.target_ship
                {
                    let dist = focus_pos.distance_to(target);
                    if !pad.harnessed || dist < 110.0 {
                        let mid = (focus_pos + target) * 0.5;
                        let height = (dist * 1.45 + 18.0).clamp(26.0, 210.0);
                        // Unwind smoothly to north-up during EVA / orbital
                        // approach so boarding the starship never spins the view.
                        (mid, height, 0.0)
                    } else {
                        let height = (10.0 + pad.height.max(0.0) * 0.85).clamp(10.0, 210.0);
                        (focus_pos, height, horizon)
                    }
                } else if pad.scratch_ship && pad.scratch_deploy_ready {
                    // Unwind smoothly to north-up once space clears so stage
                    // separation into Spacewars flight never spins the view.
                    let height = (14.0 + pad.height.max(0.0) * 0.95).clamp(24.0, 210.0);
                    (focus_pos, height, 0.0)
                } else {
                    let height = (10.0 + pad.height.max(0.0) * 0.85).clamp(10.0, 210.0);
                    (focus_pos, height, horizon)
                }
            } else {
                (pilot + snapshot.up * 0.8, 10.0, horizon)
            }
        } else if let Some(pad) = state.launch(player) {
            if pad.airborne {
                let max_height = if pad.tank.is_some() { 180.0 } else { 48.0 };
                let scale = if pad.tank.is_some() { 0.85 } else { 0.65 };
                let height = (8.0 + pad.height.max(0.0) * scale).clamp(8.0, max_height);
                (pad.motor, height, horizon)
            } else {
                (pilot + snapshot.up * 0.6, 8.0, horizon)
            }
        } else if state.is_field_build_trial() || state.is_workshop_trial() {
            (pilot + snapshot.up * 0.6, 8.0, horizon)
        } else if state.is_grip_trial()
            && !snapshot.grounded()
            && state.pilots[player].jetpack_charge.is_some()
        {
            // Keep the hull in view while crossing to the far entrance.
            ((ship_center + pilot) * 0.5, 27., horizon)
        } else if state.is_grip_trial() {
            // Keep the hatch in place while the pilot pulls the beam past
            // it. Follow the pilot again on a longer walk.
            let right = Vec2::new(snapshot.up.y, -snapshot.up.x);
            let side = usize::from((pilot - ship_center).dot(right) < 0.);
            let hatch =
                ship_center + hatch_offset(ship.form, side).rotate_radians(ship.rotation_radians);
            let along = (hatch - pilot)
                .dot(right)
                .clamp(-BOARDING_RANGE, BOARDING_RANGE);
            (pilot + right * along + snapshot.up * 0.8, 8.0, horizon)
        } else if parked && pilot.distance_to(ship_center) < 32.0 {
            // Horizon-up framing keeps a nearby parked ship and pilot together
            // using local vertical separation anywhere around the planet.
            let separation = ship_center - pilot;
            let height = 44.0_f32.max((separation.dot(snapshot.up).abs() + 12.0) / 0.48);
            ((pilot + ship_center) * 0.5, height, horizon)
        } else {
            (pilot + snapshot.up * 7.0, 44.0, horizon)
        }
    } else if let Some(ref tank) = tank {
        (
            tank.assembly.chassis.position + tank.up * 4.0,
            44.0,
            Camera2::rotation_for_up(tank.up.x, tank.up.y),
        )
    } else if state.is_grip_trial() && state.pilots[player].jetpack_charge.is_some() {
        let up = Vec2::Y.rotate_radians(ship.rotation_radians);
        (
            ship.position + physics::ship_pivot(ship.form) - up * 2.,
            34.,
            0.0,
        )
    } else if parked {
        // Compose around the hull and nominal hatch from their transforms.
        // Camera selection must not run terrain/access-clearance queries at
        // every simulation tick. The boarding gate still tests the real floor.
        let hatch_offset = if ship.form == ShipForm::Ship {
            Vec2::new(8.0, -5.0)
        } else {
            Vec2::new(2.8, -0.65)
        };
        let hatch = ship.position
            + physics::ship_pivot(ship.form)
            + hatch_offset.rotate_radians(ship.rotation_radians);
        let up = Vec2::Y.rotate_radians(ship.rotation_radians);
        ((ship.position + hatch) * 0.5 + up * 2.0, 44.0, 0.0)
    } else {
        let range = if hold_combat_frame {
            COMBAT_EXIT_DISTANCE
        } else {
            COMBAT_ENTER_DISTANCE
        };
        let opponent = state
            .combat_enabled()
            .then(|| {
                state
                    .pilots
                    .iter()
                    .enumerate()
                    .filter_map(|(seat, pilot)| {
                        let other = &state.world.ships[pilot.vehicle.0];
                        (!state.world.same_side(player, seat)
                            && pilot.aboard_ship()
                            && !other.dead
                            && other.form == ShipForm::Ship)
                            .then(|| (other.position.distance_to(ship.position), other.position))
                            .filter(|&(dist, _)| dist < range)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, pos)| pos)
            })
            .flatten();
        if let Some(opponent) = opponent {
            framed_opponent = true;
            let separation = opponent - ship.position;
            (
                (ship.position + opponent) * 0.5,
                (180.0_f32
                    .max(separation.x.abs() / 0.6)
                    .max(separation.y.abs() / 0.35))
                .min(440.0),
                0.0,
            )
        } else {
            (
                ship.position,
                if state.combat_enabled() && ship.form == ShipForm::Ship {
                    260.0
                } else {
                    100.0
                },
                0.0,
            )
        }
    };
    let anchor = if let Some(pad) = state.heavy_launch(player)
        && pad.airborne
        && !pad.boarded
        && !(state.combat_enabled() && pad.launch_phase_complete())
    {
        render_point(if pad.harnessed {
            pad.tank.position
        } else {
            snapshot.map_or(pad.tank.position, |s| s.motion.position)
        })
    } else if let Some(pad) = state.launch(player)
        && pad.airborne
    {
        render_point(pad.motor)
    } else {
        render_point(match (snapshot, tank) {
            (Some(s), _) => s.motion.position,
            (None, Some(tank)) => tank.assembly.chassis.position,
            (None, None) => ship.position,
        })
    };
    CameraTarget {
        camera: Camera2::with_rotation(render_point(center), height, rotation),
        anchor,
        focus: if snapshot.is_some() {
            CameraFocus::Spaceling
        } else {
            CameraFocus::Vehicle
        },
        framed_opponent,
    }
}
