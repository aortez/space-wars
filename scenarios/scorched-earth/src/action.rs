use engine_common::Action;

/// Continuous axes and held buttons. The scenario owns edge detection so
/// recordings, keyboard input and controllers share the same behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controls {
    pub drive: f32,
    pub aim: f32,
    pub power: f32,
    pub fire: bool,
    pub select: bool,
    pub demo: bool,
    pub shape: bool,
    pub collapse: bool,
    pub barrage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    AimDown,
    AimUp,
    PowerDown,
    PowerUp,
    Fire,
    Select,
    Demo,
    Shape,
    Reset,
    Collapse,
    Barrage,
    Bank,
    Strength,
    Drop,
    Hillside,
    Roof,
    DriveLeft,
    DriveRight,
    CpuDrive,
    Course,
    CpuAim,
    Mud,
    Debris,
    Ruts,
    Slides,
    Quarry,
    Cascade,
    Flooded,
    Seam,
    Press,
    Fracture,
    Faults,
    Crossing,
    Demolition,
    Moon,
}
impl Command {
    pub const ALL: [Self; 35] = [
        Self::AimDown,
        Self::AimUp,
        Self::PowerDown,
        Self::PowerUp,
        Self::Fire,
        Self::Select,
        Self::Demo,
        Self::Shape,
        Self::Reset,
        Self::Collapse,
        Self::Barrage,
        Self::Bank,
        Self::Strength,
        Self::Drop,
        Self::Hillside,
        Self::Roof,
        Self::DriveLeft,
        Self::DriveRight,
        Self::CpuDrive,
        Self::Course,
        Self::CpuAim,
        Self::Mud,
        Self::Debris,
        Self::Ruts,
        Self::Slides,
        Self::Quarry,
        Self::Cascade,
        Self::Flooded,
        Self::Seam,
        Self::Press,
        Self::Fracture,
        Self::Faults,
        Self::Crossing,
        Self::Demolition,
        Self::Moon,
    ];
}

/// Continuous axes and held fire button for one independent tank seat
/// (used in two-player local and across-station duels).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SeatControls {
    pub drive: f32,
    pub aim: f32,
    pub power: f32,
    pub fire: bool,
}

impl SeatControls {
    pub fn is_active(self) -> bool {
        self.drive != 0.0 || self.aim != 0.0 || self.power != 0.0 || self.fire
    }
}

impl From<engine_common::brain_controls::TankControls> for SeatControls {
    fn from(controls: engine_common::brain_controls::TankControls) -> Self {
        Self {
            drive: (f32::from(controls.drive_milli) / 1000.0).clamp(-1.0, 1.0),
            aim: (f32::from(controls.aim_milli) / 1000.0).clamp(-1.0, 1.0),
            power: (f32::from(controls.power_milli) / 1000.0).clamp(-1.0, 1.0),
            fire: controls.fire,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScorchedAction {
    Controls(Controls),
    Command(Command),
    SeatControls { player: u8, controls: SeatControls },
}
impl ScorchedAction {
    pub fn encode(self) -> Action {
        match self {
            Self::Controls(c) => Action::scenario(
                1,
                [
                    c.aim.to_le_bytes().as_slice(),
                    c.power.to_le_bytes().as_slice(),
                    &[
                        c.fire as u8,
                        c.select as u8,
                        c.demo as u8,
                        c.shape as u8,
                        c.collapse as u8,
                        c.barrage as u8,
                    ],
                    c.drive.to_le_bytes().as_slice(),
                ]
                .concat(),
            ),
            Self::Command(c) => Action::scenario(2, vec![c as u8]),
            Self::SeatControls { player, controls } => Action::scenario(
                3,
                [
                    &[player, controls.fire as u8][..],
                    controls.drive.to_le_bytes().as_slice(),
                    controls.aim.to_le_bytes().as_slice(),
                    controls.power.to_le_bytes().as_slice(),
                ]
                .concat(),
            ),
        }
    }

    pub fn decode(action: &Action) -> Option<Self> {
        let Action::Scenario { kind, payload } = action else {
            return None;
        };
        match *kind {
            1 if [12, 14, 18].contains(&payload.len())
                && payload[8..payload.len().min(14)].iter().all(|v| *v <= 1) =>
            {
                let aim = f32::from_le_bytes(payload[0..4].try_into().ok()?);
                let power = f32::from_le_bytes(payload[4..8].try_into().ok()?);
                let drive = if payload.len() == 18 {
                    f32::from_le_bytes(payload[14..18].try_into().ok()?)
                } else {
                    0.0
                };
                (aim.is_finite() && power.is_finite() && drive.is_finite()).then_some(
                    Self::Controls(Controls {
                        drive: drive.clamp(-1.0, 1.0),
                        aim: aim.clamp(-1.0, 1.0),
                        power: power.clamp(-1.0, 1.0),
                        fire: payload[8] != 0,
                        select: payload[9] != 0,
                        demo: payload[10] != 0,
                        shape: payload[11] != 0,
                        collapse: payload.get(12) == Some(&1),
                        barrage: payload.get(13) == Some(&1),
                    }),
                )
            }
            2 if payload.len() == 1 => Command::ALL
                .get(payload[0] as usize)
                .copied()
                .map(Self::Command),
            3 if payload.len() == 14 && payload[0] <= 1 && payload[1] <= 1 => {
                let drive = f32::from_le_bytes(payload[2..6].try_into().ok()?);
                let aim = f32::from_le_bytes(payload[6..10].try_into().ok()?);
                let power = f32::from_le_bytes(payload[10..14].try_into().ok()?);
                (drive.is_finite() && aim.is_finite() && power.is_finite()).then_some(
                    Self::SeatControls {
                        player: payload[0],
                        controls: SeatControls {
                            drive: drive.clamp(-1.0, 1.0),
                            aim: aim.clamp(-1.0, 1.0),
                            power: power.clamp(-1.0, 1.0),
                            fire: payload[1] != 0,
                        },
                    },
                )
            }
            _ => None,
        }
    }
}
