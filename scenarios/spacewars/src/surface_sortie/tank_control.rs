//! Seat-local tank controls sampled for one simulation step.
use super::*;
use crate::tanks::TankCommand;
use engine_rapier::world::RayCastOptions;
use std::f32::consts::{FRAC_PI_2, PI};

const TANK_ACTION: u32 = 0x5355_0007;
const PAN_RATE: f32 = 40.0_f32.to_radians();

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceTankAction {
    /// Signed wheel throttle. Neutral lets the wheels roll freely.
    pub drive: f32,
    /// Pan left (-1) or right (+1) across the whole arc above the ground.
    pub aim: f32,
    pub power: f32,
    pub brake: bool,
    pub fire: bool,
    pub pad_connected: bool,
}

/// A neutral keyboard sample and an unplugged pad both have pad_connected
/// clear. Only the latter should leave the brake on until the driver returns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TankInputSource {
    #[default]
    Missing,
    Keyboard,
    Pad,
    Disconnected,
}

impl SurfacePilot {
    pub(super) fn update_tank_input_source(&mut self, input: Option<SurfaceTankAction>) {
        use TankInputSource::*;
        if self.tank().is_none() {
            self.tank_input = Missing;
            return;
        }
        let source = match input {
            None => Missing,
            Some(sample) if sample.pad_connected => Pad,
            Some(_) if matches!(self.tank_input, Pad | Disconnected) => Disconnected,
            Some(_) => Keyboard,
        };
        if source != self.tank_input {
            self.controls_armed = false;
            self.tank_input = source;
        }
    }
}

impl SurfaceTankAction {
    pub fn encode(self, player: PlayerId) -> Action {
        let mut payload = self.drive.to_le_bytes().to_vec();
        payload.extend(self.aim.to_le_bytes());
        payload.extend(self.power.to_le_bytes());
        payload.extend([
            self.brake as u8,
            self.fire as u8,
            self.pad_connected as u8,
            player.index() as u8,
        ]);
        Action::scenario(TANK_ACTION, payload)
    }

    pub fn decode(action: &Action) -> Option<(PlayerId, Self)> {
        let Action::Scenario {
            kind: TANK_ACTION,
            payload,
        } = action
        else {
            return None;
        };
        if payload.len() != 16 || payload[12..15].iter().any(|&flag| flag > 1) {
            return None;
        }
        let axis = |offset: usize| {
            let value = f32::from_le_bytes(payload[offset..offset + 4].try_into().ok()?);
            (-1.0..=1.0).contains(&value).then_some(value)
        };
        Some((
            PlayerId::from_index(payload[15] as usize)?,
            Self {
                drive: axis(0)?,
                aim: axis(4)?,
                power: axis(8)?,
                brake: payload[12] != 0,
                fire: payload[13] != 0,
                pad_connected: payload[14] != 0,
            },
        ))
    }

    pub(super) fn neutral(self) -> bool {
        self == Self {
            pad_connected: self.pad_connected,
            ..Self::default()
        }
    }
}

impl SurfaceSortieScenario {
    /// Starts two pilots in their ships, each a short walk from a friendly
    /// guard on the same rotating material planet.
    pub fn init_tank_control_lab(
        seed: u64,
        dirt: engine_common::DirtMode,
    ) -> Option<SurfaceSortieState> {
        let mut state =
            Self::init_material_surface(seed, 2, engine_terrain::TerrainSurface::Interpolated);
        state.enable_dirt_mode(dirt);
        state.enable_pilot_combat();
        state.enable_match_rules();
        state.set_match_time_limit(None);
        for player in [PlayerId::PLAYER_1, PlayerId::PLAYER_2] {
            Self::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
            let planet = state.world.planets[0];
            let entrance = state.access_position(player.index());
            let radial = (entrance - planet.position).normalized();
            let tank = [-6.8_f32, -9.0, 7.0, 10.0]
                .into_iter()
                .find_map(|degrees| {
                    let up = radial.rotate_radians(degrees.to_radians());
                    let above = planet.radius * 1.5 + 20.0;
                    let ground = state.world.physics.world.cast_ray(
                        planet.position + up * above,
                        -up,
                        RayCastOptions {
                            max_distance: above,
                            collision_groups: physics::tank_material_groups(),
                            ..Default::default()
                        },
                    )?;
                    state.world.place_tank(
                        ground.point + up * 6.0,
                        -up,
                        crate::Allegiance::Player(player),
                    )
                })?;
            state.world.guard_tank(tank);
        }
        Some(state)
    }
}

impl SurfaceSortieState {
    pub(super) fn control_occupied_tank(
        &mut self,
        player: usize,
        input: Option<SurfaceTankAction>,
        dt: f32,
    ) {
        let pilot = &mut self.pilots[player];
        let Some(id) = pilot.tank() else { return };
        let physics = &mut self.world.physics;
        let Some(previous) = physics.tanks.current_command(id) else {
            return;
        };
        let control = input
            .filter(|_| pilot.controls_armed)
            .unwrap_or(SurfaceTankAction {
                brake: true,
                ..Default::default()
            });
        let mut command = control.command(previous, dt);
        if pilot.tank_input == TankInputSource::Disconnected {
            if command.drive != 0.0 {
                pilot.tank_input = TankInputSource::Keyboard;
            } else {
                command.brake = true;
            }
        }
        physics
            .tanks
            .command_for(&mut physics.world, id, TankLease::Crewed(pilot.id), command);
    }
}

impl SurfaceTankAction {
    /// Keep the same barrel travel and power adjustments in every crewed seat.
    pub(crate) fn command(self, previous: TankCommand, dt: f32) -> TankCommand {
        let drive = if self.brake { 0.0 } else { self.drive };
        // On the right, panning right lowers the barrel. On the left it
        // raises it. Carry any travel past vertical onto the opposite side.
        let elevation = previous.elevation - previous.facing * self.aim * dt * PAN_RATE;
        let (elevation, facing) = if elevation > FRAC_PI_2 {
            (PI - elevation, -previous.facing)
        } else {
            (elevation, previous.facing)
        };
        TankCommand {
            drive,
            brake: self.brake,
            elevation,
            power: previous.power + self.power * dt * 12.0,
            facing,
            fire: self.fire,
            target: None,
        }
    }
}
