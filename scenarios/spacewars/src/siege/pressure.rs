//! The same frame calculation drives damage and the two-seat readout.
use super::*;
use engine_rapier::tank::{Frame, FrameLoad, FrameSupport};
use tanks::{FrameProbe, TankDamageCause};

/// All readings freeze on loss. Armor at collapse is the plate left
/// immediately before the failed frame retires the tank.
#[derive(Clone, Debug, Default)]
pub struct Pressure {
    pub load: Option<FrameLoad>,
    pub armor: f32,
    pub frame: f32,
    /// Peaks across completed transfer windows, including the fatal one.
    pub peak_kn: f32,
    pub peak_steady_kn: f32,
    pub steady_kj: f32,
    pub impact_kj: f32,
    pub first_contact: Option<u64>,
    pub loaded_ticks: u64,
    pub first_yield: Option<u64>,
    pub loss: Option<(u64, TankDamageCause)>,
}

impl Pressure {
    pub const YIELD_KN: f32 = Frame::YIELD_KN;

    pub(super) fn attach(state: &mut SpacewarsState, id: TankId) -> Self {
        let t = state.tank_snapshot(id).expect("settled tank");
        state.physics.tanks.frame_probe = Some(Box::new(FrameProbe {
            id,
            support: FrameSupport::LoadedContacts,
            integrity: t.frame_integrity,
            load: None,
        }));
        Self {
            armor: t.health,
            frame: t.frame_integrity,
            ..Default::default()
        }
    }

    pub(super) fn record(&mut self, state: &mut SpacewarsState, tank: TankId) {
        if self.loss.is_some() {
            return;
        }
        let tick = state.tick - WARMUP;
        let probe = state
            .physics
            .tanks
            .frame_probe
            .as_mut()
            .expect("instrumented tank");
        self.load = probe.load.take();
        self.frame = probe.integrity;
        if let Some(load) = self.load {
            if load.roof_kn > 0. {
                self.first_contact.get_or_insert(tick);
                self.loaded_ticks += 1;
            }
            if let Some(w) = load.window {
                self.peak_kn = self.peak_kn.max(w.transmitted_kn);
                if w.steady {
                    self.steady_kj += w.work_kj;
                    self.peak_steady_kn = self.peak_steady_kn.max(w.transmitted_kn);
                } else {
                    self.impact_kj += w.work_kj;
                }
                if w.work_kj > 0. {
                    self.first_yield.get_or_insert(tick);
                }
            }
        }
        if let Some(t) = state.tank_snapshot(tank) {
            self.armor = t.health;
        } else if let Some(dead) = state.tank_losses.iter().find(|l| l.id == tank) {
            self.loss = Some((tick, dead.damage.cause));
            self.armor = if dead.damage.cause == TankDamageCause::Crush {
                dead.damage.amount
            } else {
                0.
            };
        }
    }
}
