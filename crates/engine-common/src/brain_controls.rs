//! Versioned control and observation contracts carried by a saved brain.
use serde::{Deserialize, Serialize};

pub const CREATURE_PROFILE: &str = "creature_controls_v1";
pub const CREATURE_SENSES: &str = "creature_polar_v2";
pub const CREATURE_SLOTS: [&str; 4] = ["move", "jump", "run", "dive"];

pub const CROW_PROFILE: &str = "crow_controls_v1";
pub const CROW_SENSES: &str = "crow_polar_v2";
pub const CROW_SLOTS: [&str; 4] = ["move_x", "flap_y", "flap", "peck"];

pub const TANK_PROFILE: &str = "tank_controls_v1";
pub const TANK_SENSES: &str = "tank_polar_v3";
pub const TANK_SLOTS: [&str; 4] = ["drive", "aim", "power", "fire"];

pub const SPACELING_PROFILE: &str = "spaceling_controls_v1";
pub const SPACELING_SENSES: &str = "spaceling_polar_v1";
pub const SPACELING_SLOTS: [&str; 4] = ["move", "jump", "grip", "tool"];

pub const SHIP_PROFILE: &str = "ship_controls_v1";
pub const SHIP_SENSES: &str = "ship_polar_v1";
pub const SHIP_SLOTS: [&str; 6] = ["turn", "thrust", "brake", "wings", "cannon", "laser"];

pub const CONTRA_PROFILE: &str = "contra_controls_v1";
pub const CONTRA_SENSES: &str = "contra_polar_v1";
pub const CONTRA_SLOTS: [&str; 4] = ["move_x", "aim_y", "jump", "fire"];

pub const SMB2_PROFILE: &str = "smb2_controls_v1";
pub const SMB2_SENSES: &str = "smb2_polar_v1";
pub const SMB2_SLOTS: [&str; 4] = ["move_x", "move_y", "jump", "action"];

pub const BUBBLE_BOBBLE_PROFILE: &str = "bubble_bobble_controls_v1";
pub const BUBBLE_BOBBLE_SENSES: &str = "bubble_bobble_polar_v1";
pub const BUBBLE_BOBBLE_SLOTS: [&str; 3] = ["move_x", "jump", "bubble"];

pub const SMB3_PROFILE: &str = "smb3_controls_v1";
pub const SMB3_SENSES: &str = "smb3_polar_v1";
pub const SMB3_SLOTS: [&str; 4] = ["move_x", "move_y", "jump", "action"];

pub const LIFE_FORCE_PROFILE: &str = "life_force_controls_v1";
pub const LIFE_FORCE_SENSES: &str = "life_force_polar_v1";
pub const LIFE_FORCE_SLOTS: [&str; 4] = ["move_x", "move_y", "fire", "power_up"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainBinding {
    pub profile: String,
    pub senses: String,
    pub required_controls: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct BodyProfile<'a> {
    pub profile: &'a str,
    pub senses: &'a str,
    pub controls: &'a [&'a str],
}

impl BodyProfile<'static> {
    pub const fn duck() -> Self {
        Self {
            profile: CREATURE_PROFILE,
            senses: CREATURE_SENSES,
            controls: &CREATURE_SLOTS,
        }
    }

    pub const fn spaceling() -> Self {
        Self {
            profile: SPACELING_PROFILE,
            senses: SPACELING_SENSES,
            controls: &SPACELING_SLOTS,
        }
    }

    pub const fn crow() -> Self {
        Self {
            profile: CROW_PROFILE,
            senses: CROW_SENSES,
            controls: &CROW_SLOTS,
        }
    }

    pub const fn tank() -> Self {
        Self {
            profile: TANK_PROFILE,
            senses: TANK_SENSES,
            controls: &TANK_SLOTS,
        }
    }

    pub const fn ship() -> Self {
        Self {
            profile: SHIP_PROFILE,
            senses: SHIP_SENSES,
            controls: &SHIP_SLOTS,
        }
    }

    /// Falling gameplay only reads horizontal movement, but keeps `"jump"` in
    /// the declared control profile because `BrainBinding::creature()` requires
    /// `["move", "jump"]` so `C3Genome` checkpoints and cross-body transfers bind
    /// uniformly across Clock Duck, Spaceling, Falling, and SMB1.
    pub const fn nes_falling() -> Self {
        Self {
            profile: CREATURE_PROFILE,
            senses: CREATURE_SENSES,
            controls: &["move", "jump"],
        }
    }

    pub const fn nes_smb() -> Self {
        Self {
            profile: CREATURE_PROFILE,
            senses: CREATURE_SENSES,
            controls: &CREATURE_SLOTS,
        }
    }

    pub const fn nes_contra() -> Self {
        Self {
            profile: CONTRA_PROFILE,
            senses: CONTRA_SENSES,
            controls: &CONTRA_SLOTS,
        }
    }

    pub const fn nes_smb2() -> Self {
        Self {
            profile: SMB2_PROFILE,
            senses: SMB2_SENSES,
            controls: &SMB2_SLOTS,
        }
    }

    pub const fn nes_bubble_bobble() -> Self {
        Self {
            profile: BUBBLE_BOBBLE_PROFILE,
            senses: BUBBLE_BOBBLE_SENSES,
            controls: &BUBBLE_BOBBLE_SLOTS,
        }
    }

    pub const fn nes_smb3() -> Self {
        Self {
            profile: SMB3_PROFILE,
            senses: SMB3_SENSES,
            controls: &SMB3_SLOTS,
        }
    }

    pub const fn nes_life_force() -> Self {
        Self {
            profile: LIFE_FORCE_PROFILE,
            senses: LIFE_FORCE_SENSES,
            controls: &LIFE_FORCE_SLOTS,
        }
    }

    /// Number of actor output slots expected by this body's control decoder,
    /// independent of absent optional actuators (such as `run`/`dive` on NES Falling).
    pub fn action_width(&self) -> usize {
        match self.profile {
            SHIP_PROFILE => SHIP_SLOTS.len(),
            CROW_PROFILE => CROW_SLOTS.len(),
            TANK_PROFILE => TANK_SLOTS.len(),
            SPACELING_PROFILE => SPACELING_SLOTS.len(),
            CONTRA_PROFILE => CONTRA_SLOTS.len(),
            SMB2_PROFILE => SMB2_SLOTS.len(),
            BUBBLE_BOBBLE_PROFILE => BUBBLE_BOBBLE_SLOTS.len(),
            SMB3_PROFILE => SMB3_SLOTS.len(),
            LIFE_FORCE_PROFILE => LIFE_FORCE_SLOTS.len(),
            _ => CREATURE_SLOTS.len(),
        }
    }
}

impl BrainBinding {
    pub fn creature() -> Self {
        Self {
            profile: CREATURE_PROFILE.into(),
            senses: CREATURE_SENSES.into(),
            required_controls: vec!["move".into(), "jump".into()],
        }
    }

    pub fn crow() -> Self {
        Self {
            profile: CROW_PROFILE.into(),
            senses: CROW_SENSES.into(),
            required_controls: CROW_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn tank() -> Self {
        Self {
            profile: TANK_PROFILE.into(),
            senses: TANK_SENSES.into(),
            required_controls: TANK_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn spaceling() -> Self {
        Self {
            profile: SPACELING_PROFILE.into(),
            senses: SPACELING_SENSES.into(),
            required_controls: SPACELING_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn ship() -> Self {
        Self {
            profile: SHIP_PROFILE.into(),
            senses: SHIP_SENSES.into(),
            required_controls: SHIP_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn contra() -> Self {
        Self {
            profile: CONTRA_PROFILE.into(),
            senses: CONTRA_SENSES.into(),
            required_controls: CONTRA_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn smb2() -> Self {
        Self {
            profile: SMB2_PROFILE.into(),
            senses: SMB2_SENSES.into(),
            required_controls: SMB2_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn bubble_bobble() -> Self {
        Self {
            profile: BUBBLE_BOBBLE_PROFILE.into(),
            senses: BUBBLE_BOBBLE_SENSES.into(),
            required_controls: BUBBLE_BOBBLE_SLOTS
                .iter()
                .map(|slot| (*slot).into())
                .collect(),
        }
    }

    pub fn smb3() -> Self {
        Self {
            profile: SMB3_PROFILE.into(),
            senses: SMB3_SENSES.into(),
            required_controls: SMB3_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn life_force() -> Self {
        Self {
            profile: LIFE_FORCE_PROFILE.into(),
            senses: LIFE_FORCE_SENSES.into(),
            required_controls: LIFE_FORCE_SLOTS.iter().map(|slot| (*slot).into()).collect(),
        }
    }

    pub fn bind(&self, body: &BodyProfile<'_>) -> Result<(), String> {
        if self.profile != body.profile {
            return Err(format!("Body needs control profile {}", self.profile));
        }
        if self.senses != body.senses {
            return Err(format!("Body needs observation schema {}", self.senses));
        }
        for slot in &self.required_controls {
            if !body.controls.contains(&slot.as_str()) {
                return Err(format!("Body lacks required control {slot}"));
            }
        }
        Ok(())
    }
}

/// Held movement along local +x (right on the Clock) and three held buttons.
/// Each body preserves its ordinary press and release behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatureControls {
    pub move_milli: i16,
    pub jump: bool,
    pub run: bool,
    pub dive: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CreatureDecision {
    pub controls: CreatureControls,
    pub invalid: bool,
}

impl CreatureControls {
    /// The four signed outputs are post-activation. Zero releases a button.
    /// Reject the entire decision on a malformed slot, including optional ones.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> CreatureDecision {
        if body.profile != CREATURE_PROFILE
            || output.len() != CREATURE_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return CreatureDecision {
                invalid: true,
                ..Default::default()
            };
        }
        CreatureDecision {
            controls: Self {
                move_milli: (output[0] * 1000.0).round() as i16,
                jump: output[1] > 0.0,
                run: output[2] > 0.0 && body.controls.contains(&"run"),
                dive: output[3] > 0.0 && body.controls.contains(&"dive"),
            },
            invalid: false,
        }
    }
}

/// Continuous horizontal steering, continuous vertical flap bias, and two
/// fresh-press buttons for the modified NES *Joust* Clock Crow profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrowControls {
    /// Continuous horizontal intent in -1000..=1000 (+x is right).
    pub move_x_milli: i16,
    /// Continuous vertical flap bias in -1000..=1000 (+1000 full climb,
    /// 0 neutral gentle flap, -1000 full downward dive-flap).
    pub flap_y_milli: i16,
    /// Held above zero; a fresh press triggers one discrete wingbeat stroke.
    pub flap: bool,
    /// Held above zero; a fresh press triggers a ground/perch or midair peck.
    pub peck: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrowDecision {
    pub controls: CrowControls,
    pub invalid: bool,
}

impl CrowControls {
    /// The four signed outputs are post-activation in [-1, 1]. Zero is neutral
    /// for every slot. Reject the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> CrowDecision {
        if body.profile != CROW_PROFILE
            || output.len() != CROW_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return CrowDecision {
                invalid: true,
                ..Default::default()
            };
        }
        CrowDecision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                flap_y_milli: (output[1] * 1000.0).round() as i16,
                flap: output[2] > 0.0 && body.controls.contains(&"flap"),
                peck: output[3] > 0.0 && body.controls.contains(&"peck"),
            },
            invalid: false,
        }
    }
}

/// Continuous hill throttle, continuous turret elevation & muzzle power slew
/// rates, and fire trigger matching `scenario_scorched_earth::SeatControls`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TankControls {
    /// Continuous drive throttle in -1000..=1000 (+1000 right, -1000 left).
    pub drive_milli: i16,
    /// Continuous turret elevation slew rate in -1000..=1000 (±40°/s).
    pub aim_milli: i16,
    /// Continuous muzzle power slew rate in -1000..=1000 (±12 m/s²).
    pub power_milli: i16,
    /// Held above zero; fires when `cannon::may_fire` permits.
    pub fire: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TankDecision {
    pub controls: TankControls,
    pub invalid: bool,
}

impl TankControls {
    /// The four signed outputs are post-activation in [-1, 1]. Zero is neutral
    /// for every slot. Reject the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> TankDecision {
        if body.profile != TANK_PROFILE
            || output.len() != TANK_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return TankDecision {
                invalid: true,
                ..Default::default()
            };
        }
        TankDecision {
            controls: Self {
                drive_milli: (output[0] * 1000.0).round() as i16,
                aim_milli: (output[1] * 1000.0).round() as i16,
                power_milli: (output[2] * 1000.0).round() as i16,
                fire: output[3] > 0.0 && body.controls.contains(&"fire"),
            },
            invalid: false,
        }
    }
}

/// Continuous tangential movement, variable jump/jetpack/swim-kick/get-up,
/// physical hand grip toggle, and reserved tool/interact slot matching
/// `engine_rapier::spaceling`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpacelingControls {
    /// Continuous walk / air-steer / swim-paddle intent in -1000..=1000.
    pub move_milli: i16,
    /// Held above zero: jump (early release cuts height), airborne jetpack lift,
    /// fresh-press get-up when knocked down, or swim upward kick.
    pub jump: bool,
    /// Held above zero; fresh rising edge toggles the physical hand grip.
    pub grip: bool,
    /// Reserved tool / interact slot (saw, peg, clamp, board, valve).
    pub tool: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpacelingDecision {
    pub controls: SpacelingControls,
    pub invalid: bool,
}

impl SpacelingControls {
    /// The four signed outputs are post-activation in [-1, 1]. Zero is neutral
    /// for every slot. Reject the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> SpacelingDecision {
        if body.profile != SPACELING_PROFILE
            || output.len() != SPACELING_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return SpacelingDecision {
                invalid: true,
                ..Default::default()
            };
        }
        SpacelingDecision {
            controls: Self {
                move_milli: (output[0] * 1000.0).round() as i16,
                jump: output[1] > 0.0 && body.controls.contains(&"jump"),
                grip: output[2] > 0.0 && body.controls.contains(&"grip"),
                tool: output[3] > 0.0 && body.controls.contains(&"tool"),
            },
            invalid: false,
        }
    }
}

/// Continuous steering, zero-neutral analog thrust and brake, swept wings, and
/// nose weapon triggers matching Spacewars' `SurfaceSortieAction` +
/// `SurfaceFlightAction` + `SurfaceWingAction` + `SurfaceWeaponAction`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipControls {
    /// Continuous rotational steering in -1000..=1000.
    pub turn_milli: i16,
    /// Analog thrust in 0..=1000 (`0` when raw output <= 0.0).
    pub thrust_milli: u16,
    /// Analog brake in 0..=1000 (`0` when raw output <= 0.0).
    pub brake_milli: u16,
    /// Held above zero; sweeps wings closed for high-speed cruise.
    pub wings: bool,
    /// Held above zero; fires side-rail rockets when energy/reload permit.
    pub cannon: bool,
    /// Held above zero; fires the continuous nose laser while energy permits.
    pub laser: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShipDecision {
    pub controls: ShipControls,
    pub invalid: bool,
}

impl ShipControls {
    /// Continuous rotational steering in `[-1.0, 1.0]`.
    #[inline]
    pub fn turn(self) -> f32 {
        f32::from(self.turn_milli) * 0.001
    }

    /// Analog thrust fraction in `[0.0, 1.0]`.
    #[inline]
    pub fn thrust(self) -> f32 {
        f32::from(self.thrust_milli) * 0.001
    }

    /// Analog brake fraction in `[0.0, 1.0]`.
    #[inline]
    pub fn brake(self) -> f32 {
        f32::from(self.brake_milli) * 0.001
    }

    /// The six signed outputs are post-activation in `[-1, 1]`. Zero is
    /// strictly neutral (idle/off) for every slot: analog thrust and brake
    /// decode via `raw.max(0.0)` so non-positive values cleanly coast/release.
    /// Rejects the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> ShipDecision {
        if body.profile != SHIP_PROFILE
            || output.len() != SHIP_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return ShipDecision {
                invalid: true,
                ..Default::default()
            };
        }
        ShipDecision {
            controls: Self {
                turn_milli: (output[0] * 1000.0).round() as i16,
                thrust_milli: if body.controls.contains(&"thrust") {
                    (output[1].max(0.0) * 1000.0).round() as u16
                } else {
                    0
                },
                brake_milli: if body.controls.contains(&"brake") {
                    (output[2].max(0.0) * 1000.0).round() as u16
                } else {
                    0
                },
                wings: output[3] > 0.0 && body.controls.contains(&"wings"),
                cannon: output[4] > 0.0 && body.controls.contains(&"cannon"),
                laser: output[5] > 0.0 && body.controls.contains(&"laser"),
            },
            invalid: false,
        }
    }
}

/// Lossless 4-slot projection of the NES controller for Contra: horizontal run,
/// vertical aim/crouch axis (forming all 8 D-pad directions with `move_x`),
/// jump (`A`), and fire (`B`). Preserves real rising-edge firing for non-auto
/// weapons and hold-to-fire for Machine Gun.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContraControls {
    /// Horizontal D-pad intent in -1000..=1000 (`< -250` Left, `> 250` Right).
    pub move_x_milli: i16,
    /// Vertical D-pad intent in -1000..=1000 (`> 250` Up, `< -250` Down/Prone).
    pub aim_y_milli: i16,
    /// Held above zero (`> 0.0`): NES `A` button (jump, or `Down + A` drop-through).
    pub jump: bool,
    /// Held above zero (`> 0.0`): NES `B` button (fire weapon).
    pub fire: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContraDecision {
    pub controls: ContraControls,
    pub invalid: bool,
}

impl ContraControls {
    /// The four signed outputs are post-activation in `[-1, 1]`. Zero is neutral.
    /// Rejects the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> ContraDecision {
        if body.profile != CONTRA_PROFILE
            || output.len() != CONTRA_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return ContraDecision {
                invalid: true,
                ..Default::default()
            };
        }
        ContraDecision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                aim_y_milli: (output[1] * 1000.0).round() as i16,
                jump: output[2] > 0.0 && body.controls.contains(&"jump"),
                fire: output[3] > 0.0 && body.controls.contains(&"fire"),
            },
            invalid: false,
        }
    }
}

/// Lossless 4-slot projection of the NES controller for Super Mario Bros. 2:
/// horizontal movement, vertical D-pad axis (doors, vines/ladders, jars, and
/// crouch-charging Super Jump), jump (`A` — jump, Princess float, Luigi flutter),
/// and action (`B` — run, pull grass/enemies/blocks, dig sand, throw).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Smb2Controls {
    /// Horizontal D-pad intent in -1000..=1000 (`< -250` Left, `> 250` Right).
    pub move_x_milli: i16,
    /// Vertical D-pad intent in -1000..=1000 (`> 250` Up/Door/Climb, `< -250` Down/Crouch/Jar).
    pub move_y_milli: i16,
    /// Held above zero (`> 0.0`): NES `A` button (jump, Super Jump, float).
    pub jump: bool,
    /// Held above zero (`> 0.0`): NES `B` button (run, grab/pluck, dig, throw).
    pub action: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Smb2Decision {
    pub controls: Smb2Controls,
    pub invalid: bool,
}

impl Smb2Controls {
    /// The four signed outputs are post-activation in `[-1, 1]`. Zero is neutral.
    /// Rejects the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> Smb2Decision {
        if body.profile != SMB2_PROFILE
            || output.len() != SMB2_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return Smb2Decision {
                invalid: true,
                ..Default::default()
            };
        }
        Smb2Decision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                move_y_milli: (output[1] * 1000.0).round() as i16,
                jump: output[2] > 0.0 && body.controls.contains(&"jump"),
                action: output[3] > 0.0 && body.controls.contains(&"action"),
            },
            invalid: false,
        }
    }
}

/// Lossless 3-channel NES Bubble Bobble controller profile: horizontal walk
/// (`Left`/`Right`), `Jump` (`A`: rising jumps, held bounces off bubbles),
/// and `Bubble` (`B`: rising edge blows a bubble). Up and Down are masked out
/// by the Bubble Bobble ROM during gameplay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BubbleBobbleControls {
    /// Horizontal D-pad intent in -1000..=1000 (`<-250` Left, `>250` Right).
    pub move_x_milli: i16,
    /// Held above zero: maps to NES `A` (jump + bubble-bounce).
    pub jump: bool,
    /// Held above zero: maps to NES `B` (rising-edge bubble blow).
    pub bubble: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BubbleBobbleDecision {
    pub controls: BubbleBobbleControls,
    pub invalid: bool,
}

impl BubbleBobbleControls {
    /// The three signed outputs are post-activation in `[-1, 1]`. Zero is neutral
    /// for every slot. Reject the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> BubbleBobbleDecision {
        if body.profile != BUBBLE_BOBBLE_PROFILE
            || output.len() != BUBBLE_BOBBLE_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return BubbleBobbleDecision {
                invalid: true,
                ..Default::default()
            };
        }
        BubbleBobbleDecision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                jump: output[1] > 0.0 && body.controls.contains(&"jump"),
                bubble: output[2] > 0.0 && body.controls.contains(&"bubble"),
            },
            invalid: false,
        }
    }
}

/// Lossless 4-slot projection of the NES controller for Super Mario Bros. 3:
/// horizontal walk/run (`Left`/`Right`), vertical D-pad (`Up` for doors/vines/
/// ceiling pipes, `Down` for crouch/slope-slide/pipes), jump (`A` — jump, swim,
/// Raccoon/Tanooki glide & P-meter flight), and action (`B` — sprint/P-meter,
/// carry/kick shells & blocks, tail whip, Fire/Hammer attack).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Smb3Controls {
    /// Horizontal D-pad intent in -1000..=1000 (`< -250` Left, `> 250` Right).
    pub move_x_milli: i16,
    /// Vertical D-pad intent in -1000..=1000 (`> 250` Up/Door/Vine, `< -250` Down/Crouch/Slide/Pipe).
    pub move_y_milli: i16,
    /// Held above zero (`> 0.0`): NES `A` button (jump, swim, glide, fly).
    pub jump: bool,
    /// Held above zero (`> 0.0`): NES `B` button (run/P-meter, carry, tail whip, fireball/hammer).
    pub action: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Smb3Decision {
    pub controls: Smb3Controls,
    pub invalid: bool,
}

impl Smb3Controls {
    /// The four signed outputs are post-activation in `[-1, 1]`. Zero is neutral.
    /// Rejects the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> Smb3Decision {
        if body.profile != SMB3_PROFILE
            || output.len() != SMB3_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return Smb3Decision {
                invalid: true,
                ..Default::default()
            };
        }
        Smb3Decision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                move_y_milli: (output[1] * 1000.0).round() as i16,
                jump: output[2] > 0.0 && body.controls.contains(&"jump"),
                action: output[3] > 0.0 && body.controls.contains(&"action"),
            },
            invalid: false,
        }
    }
}

/// Lossless 4-slot projection of the NES controller for Life Force (Salamander):
/// 8-way ship movement (`Left`/`Right` and `Up`/`Down`), weapon firing (`B` —
/// main gun, missiles, and Options), and Gradius power-up activation (`A` —
/// rising edge purchases the currently highlighted power-up bar slot).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifeForceControls {
    /// Horizontal D-pad intent in -1000..=1000 (`< -250` Left, `> 250` Right).
    pub move_x_milli: i16,
    /// Vertical D-pad intent in -1000..=1000 (`> 250` Up, `< -250` Down).
    pub move_y_milli: i16,
    /// Held above zero (`> 0.0`): NES `B` button (fire main gun + missiles + Options).
    pub fire: bool,
    /// Held above zero (`> 0.0`): NES `A` button (rising edge buys highlighted power-up).
    pub power_up: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LifeForceDecision {
    pub controls: LifeForceControls,
    pub invalid: bool,
}

impl LifeForceControls {
    /// The four signed outputs are post-activation in `[-1, 1]`. Zero is neutral.
    /// Rejects the entire decision on any malformed slot.
    pub fn decode(output: &[f32], body: &BodyProfile<'_>) -> LifeForceDecision {
        if body.profile != LIFE_FORCE_PROFILE
            || output.len() != LIFE_FORCE_SLOTS.len()
            || output.iter().any(|value| !(-1.0..=1.0).contains(value))
        {
            return LifeForceDecision {
                invalid: true,
                ..Default::default()
            };
        }
        LifeForceDecision {
            controls: Self {
                move_x_milli: (output[0] * 1000.0).round() as i16,
                move_y_milli: (output[1] * 1000.0).round() as i16,
                fire: output[2] > 0.0 && body.controls.contains(&"fire"),
                power_up: output[3] > 0.0 && body.controls.contains(&"power_up"),
            },
            invalid: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_validates_all_slots_and_ignores_absent_optional_buttons() {
        let duck = BodyProfile::duck();
        assert_eq!(
            CreatureControls::decode(&[0.; 4], &duck),
            CreatureDecision::default()
        );
        let controls = CreatureControls::decode(&[-1., 1., -1., 1.], &duck);
        assert_eq!(
            controls.controls,
            CreatureControls {
                move_milli: -1000,
                jump: true,
                run: false,
                dive: true,
            }
        );
        assert!(!controls.invalid);
        for invalid in [
            &[0., 1., f32::NAN, 1.][..],
            &[0., 1., 1., f32::INFINITY],
            &[1.1, 1., 1., 1.],
            &[1., 1., 1.],
        ] {
            let decision = CreatureControls::decode(invalid, &duck);
            assert!(decision.invalid);
            assert_eq!(decision.controls, CreatureControls::default());
        }
        let walker = BodyProfile {
            controls: &["move", "jump"],
            ..duck
        };
        let decoded = CreatureControls::decode(&[1., 1., 1., 1.], &walker);
        assert_eq!(
            decoded.controls,
            CreatureControls {
                move_milli: 1000,
                jump: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn transfer_checks_profile_senses_and_required_slots() {
        let duck = BodyProfile::duck();
        let walker = BodyProfile {
            controls: &["jump", "move"],
            ..duck
        };
        let mut binding = BrainBinding::creature();
        assert!(binding.bind(&walker).is_ok());
        assert!(
            binding
                .bind(&BodyProfile {
                    profile: "ship",
                    ..duck
                })
                .is_err()
        );
        assert!(
            binding
                .bind(&BodyProfile {
                    senses: "pixels",
                    ..duck
                })
                .is_err()
        );
        binding.required_controls.push("run".into());
        assert_eq!(
            binding.bind(&walker).unwrap_err(),
            "Body lacks required control run"
        );
        assert!(binding.bind(&duck).is_ok());
    }

    #[test]
    fn crow_decode_and_binding_validate_all_four_slots() {
        let crow = BodyProfile::crow();
        assert_eq!(
            CrowControls::decode(&[0.0; 4], &crow),
            CrowDecision::default()
        );
        let decoded = CrowControls::decode(&[-0.75, -1.0, 0.25, 1.0], &crow);
        assert!(!decoded.invalid);
        assert_eq!(
            decoded.controls,
            CrowControls {
                move_x_milli: -750,
                flap_y_milli: -1000,
                flap: true,
                peck: true,
            }
        );
        for invalid in [
            &[0.0, 0.0, f32::NAN, 0.0][..],
            &[0.0, f32::NEG_INFINITY, 0.0, 0.0],
            &[0.0, 1.01, 0.0, 0.0],
            &[0.0, 0.0, 1.0],
        ] {
            let decision = CrowControls::decode(invalid, &crow);
            assert!(decision.invalid);
            assert_eq!(decision.controls, CrowControls::default());
        }
        assert!(CrowControls::decode(&[0.0; 4], &BodyProfile::duck()).invalid);
        let binding = BrainBinding::crow();
        assert!(binding.bind(&crow).is_ok());
        assert!(binding.bind(&BodyProfile::duck()).is_err());
    }

    #[test]
    fn tank_decode_and_binding_validate_all_four_slots() {
        let tank = BodyProfile::tank();
        assert_eq!(
            TankControls::decode(&[0.0; 4], &tank),
            TankDecision::default()
        );
        let decoded = TankControls::decode(&[-0.5, 0.75, -0.25, 0.4], &tank);
        assert!(!decoded.invalid);
        assert_eq!(
            decoded.controls,
            TankControls {
                drive_milli: -500,
                aim_milli: 750,
                power_milli: -250,
                fire: true,
            }
        );
        for invalid in [
            &[0.0, 0.0, f32::NAN, 0.0][..],
            &[0.0, f32::INFINITY, 0.0, 0.0],
            &[-1.01, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0],
        ] {
            let decision = TankControls::decode(invalid, &tank);
            assert!(decision.invalid);
            assert_eq!(decision.controls, TankControls::default());
        }
        assert!(TankControls::decode(&[0.0; 4], &BodyProfile::duck()).invalid);
        assert!(TankControls::decode(&[0.0; 4], &BodyProfile::crow()).invalid);
        let binding = BrainBinding::tank();
        assert!(binding.bind(&tank).is_ok());
        assert!(binding.bind(&BodyProfile::duck()).is_err());
        assert!(binding.bind(&BodyProfile::crow()).is_err());
    }

    #[test]
    fn spaceling_decode_and_binding_validate_all_four_slots() {
        let spaceling = BodyProfile::spaceling();
        assert_eq!(
            SpacelingControls::decode(&[0.0; 4], &spaceling),
            SpacelingDecision::default()
        );
        let decoded = SpacelingControls::decode(&[-0.6, 0.2, 0.8, -0.1], &spaceling);
        assert!(!decoded.invalid);
        assert_eq!(
            decoded.controls,
            SpacelingControls {
                move_milli: -600,
                jump: true,
                grip: true,
                tool: false,
            }
        );
        for invalid in [
            &[0.0, 0.0, f32::NAN, 0.0][..],
            &[0.0, f32::INFINITY, 0.0, 0.0],
            &[1.05, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0],
        ] {
            let decision = SpacelingControls::decode(invalid, &spaceling);
            assert!(decision.invalid);
            assert_eq!(decision.controls, SpacelingControls::default());
        }
        assert!(SpacelingControls::decode(&[0.0; 4], &BodyProfile::duck()).invalid);
        let binding = BrainBinding::spaceling();
        assert!(binding.bind(&spaceling).is_ok());
        assert!(binding.bind(&BodyProfile::duck()).is_err());
        assert!(binding.bind(&BodyProfile::tank()).is_err());
    }

    #[test]
    fn ship_decode_and_binding_validate_all_six_slots() {
        let ship = BodyProfile::ship();
        assert_eq!(
            ShipControls::decode(&[0.0; 6], &ship),
            ShipDecision::default()
        );
        // Non-positive analog thrust/brake cleanly decode to 0 (coast/off).
        let coast = ShipControls::decode(&[-0.5, -0.8, -0.25, -0.1, 0.0, -1.0], &ship);
        assert!(!coast.invalid);
        assert_eq!(
            coast.controls,
            ShipControls {
                turn_milli: -500,
                thrust_milli: 0,
                brake_milli: 0,
                wings: false,
                cannon: false,
                laser: false,
            }
        );
        let active = ShipControls::decode(&[0.75, 0.42, 0.15, 0.6, 0.2, 0.9], &ship);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            ShipControls {
                turn_milli: 750,
                thrust_milli: 420,
                brake_milli: 150,
                wings: true,
                cannon: true,
                laser: true,
            }
        );
        assert!((active.controls.turn() - 0.75).abs() < 1e-6);
        assert!((active.controls.thrust() - 0.42).abs() < 1e-6);
        assert!((active.controls.brake() - 0.15).abs() < 1e-6);
        for invalid in [
            &[0.0, 0.0, 0.0, f32::NAN, 0.0, 0.0][..],
            &[0.0, f32::INFINITY, 0.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.01, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0],
        ] {
            let decision = ShipControls::decode(invalid, &ship);
            assert!(decision.invalid);
            assert_eq!(decision.controls, ShipControls::default());
        }
        assert!(ShipControls::decode(&[0.0; 6], &BodyProfile::duck()).invalid);
        let binding = BrainBinding::ship();
        assert!(binding.bind(&ship).is_ok());
        assert!(binding.bind(&BodyProfile::duck()).is_err());
        assert!(binding.bind(&BodyProfile::tank()).is_err());
    }

    #[test]
    fn contra_decode_and_binding_validate_all_four_slots() {
        let contra = BodyProfile::nes_contra();
        assert_eq!(
            ContraControls::decode(&[0.0; 4], &contra),
            ContraDecision::default()
        );
        let active = ContraControls::decode(&[0.75, -0.5, 0.2, 0.9], &contra);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            ContraControls {
                move_x_milli: 750,
                aim_y_milli: -500,
                jump: true,
                fire: true,
            }
        );
        for invalid in [
            &[0.0, f32::NAN, 0.0, 0.0][..],
            &[0.0, 0.0, f32::INFINITY, 0.0],
            &[1.1, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0],
        ] {
            let decision = ContraControls::decode(invalid, &contra);
            assert!(decision.invalid);
            assert_eq!(decision.controls, ContraControls::default());
        }
        assert!(ContraControls::decode(&[0.0; 4], &BodyProfile::duck()).invalid);
        let binding = BrainBinding::contra();
        assert!(binding.bind(&contra).is_ok());
        assert!(binding.bind(&BodyProfile::nes_smb()).is_err());
    }

    #[test]
    fn smb2_decode_and_binding_validate_all_four_slots() {
        let smb2 = BodyProfile::nes_smb2();
        assert_eq!(
            Smb2Controls::decode(&[0.0; 4], &smb2),
            Smb2Decision::default()
        );
        let active = Smb2Controls::decode(&[-0.6, 0.8, 0.3, 0.9], &smb2);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            Smb2Controls {
                move_x_milli: -600,
                move_y_milli: 800,
                jump: true,
                action: true,
            }
        );
        for invalid in [
            &[0.0, f32::NAN, 0.0, 0.0][..],
            &[0.0, 0.0, f32::INFINITY, 0.0],
            &[-1.1, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0],
        ] {
            let decision = Smb2Controls::decode(invalid, &smb2);
            assert!(decision.invalid);
            assert_eq!(decision.controls, Smb2Controls::default());
        }
        assert!(Smb2Controls::decode(&[0.0; 4], &BodyProfile::nes_contra()).invalid);
        let binding = BrainBinding::smb2();
        assert!(binding.bind(&smb2).is_ok());
        assert!(binding.bind(&BodyProfile::nes_contra()).is_err());
    }

    #[test]
    fn bubble_bobble_decode_and_binding_validate_all_three_slots() {
        let bb = BodyProfile::nes_bubble_bobble();
        assert_eq!(
            BubbleBobbleControls::decode(&[0.0; 3], &bb),
            BubbleBobbleDecision::default()
        );
        let active = BubbleBobbleControls::decode(&[0.75, 0.25, -0.4], &bb);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            BubbleBobbleControls {
                move_x_milli: 750,
                jump: true,
                bubble: false,
            }
        );
        for invalid in [
            &[f32::NAN, 0.0, 0.0][..],
            &[0.0, f32::INFINITY, 0.0],
            &[0.0, 0.0, -1.01],
            &[0.0, 0.0, 0.0, 0.0],
        ] {
            let decision = BubbleBobbleControls::decode(invalid, &bb);
            assert!(decision.invalid);
            assert_eq!(decision.controls, BubbleBobbleControls::default());
        }
        assert!(BubbleBobbleControls::decode(&[0.0; 3], &BodyProfile::nes_smb2()).invalid);
        let binding = BrainBinding::bubble_bobble();
        assert!(binding.bind(&bb).is_ok());
        assert!(binding.bind(&BodyProfile::nes_smb2()).is_err());
    }

    #[test]
    fn smb3_decode_and_binding_validate_all_four_slots() {
        let smb3 = BodyProfile::nes_smb3();
        assert_eq!(
            Smb3Controls::decode(&[0.0; 4], &smb3),
            Smb3Decision::default()
        );
        let active = Smb3Controls::decode(&[0.8, -0.5, 0.25, 0.9], &smb3);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            Smb3Controls {
                move_x_milli: 800,
                move_y_milli: -500,
                jump: true,
                action: true,
            }
        );
        for invalid in [
            &[0.0, f32::NAN, 0.0, 0.0][..],
            &[0.0, 0.0, f32::INFINITY, 0.0],
            &[1.05, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0],
        ] {
            let decision = Smb3Controls::decode(invalid, &smb3);
            assert!(decision.invalid);
            assert_eq!(decision.controls, Smb3Controls::default());
        }
        assert!(Smb3Controls::decode(&[0.0; 4], &BodyProfile::nes_smb2()).invalid);
        let binding = BrainBinding::smb3();
        assert!(binding.bind(&smb3).is_ok());
        assert!(binding.bind(&BodyProfile::nes_smb2()).is_err());
    }

    #[test]
    fn life_force_decode_and_binding_validate_all_four_slots() {
        let lf = BodyProfile::nes_life_force();
        assert_eq!(
            LifeForceControls::decode(&[0.0; 4], &lf),
            LifeForceDecision::default()
        );
        let active = LifeForceControls::decode(&[-0.75, 0.5, 0.25, 1.0], &lf);
        assert!(!active.invalid);
        assert_eq!(
            active.controls,
            LifeForceControls {
                move_x_milli: -750,
                move_y_milli: 500,
                fire: true,
                power_up: true,
            }
        );
        for invalid in [
            &[0.0, f32::NAN, 0.0, 0.0][..],
            &[0.0, 0.0, f32::INFINITY, 0.0],
            &[1.05, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0],
        ] {
            let decision = LifeForceControls::decode(invalid, &lf);
            assert!(decision.invalid);
            assert_eq!(decision.controls, LifeForceControls::default());
        }
        assert!(LifeForceControls::decode(&[0.0; 4], &BodyProfile::nes_smb3()).invalid);
        let binding = BrainBinding::life_force();
        assert!(binding.bind(&lf).is_ok());
        assert!(binding.bind(&BodyProfile::nes_smb3()).is_err());
    }
}
