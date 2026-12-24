//! Identical starting aim and ordinary driving inputs. The cutter never
//! touches a second cell during the preset bursts.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShearTrial {
    pub short: bool,
    pub pulses: u8,
    /// First tick of a 210-tick reverse command. None holds the brakes.
    pub reverse: Option<u64>,
}

impl ShearTrial {
    pub const TICKS: u64 = 480;
    pub const FIRST_PULSE: u64 = 77;
    pub const RUNS: [[Self; 3]; 3] = [
        [
            Self::held(true, 16),
            Self::held(false, 16),
            Self::held(false, 0),
        ],
        [
            Self::held(true, 18),
            Self::held(true, 19),
            Self::held(false, 19),
        ],
        [Self::drive(165), Self::drive(187), Self::drive(107)],
    ];

    const fn held(short: bool, pulses: u8) -> Self {
        Self {
            short,
            pulses,
            reverse: None,
        }
    }

    const fn drive(tick: u64) -> Self {
        Self {
            reverse: Some(tick),
            ..Self::held(false, 16)
        }
    }

    pub fn start(self, seed: u64) -> Siege {
        let mut g = Siege::new(seed, Site::Shock(Hill::Shear { short: self.short }));
        g.toggle_cutter();
        g
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let driving = self
            .reverse
            .is_some_and(|start| tick >= start && tick - start < 210);
        SurfaceTankAction {
            aim: if (1..=56).contains(&tick) { 1. } else { 0. },
            fire: (Self::FIRST_PULSE..Self::FIRST_PULSE + u64::from(self.pulses)).contains(&tick),
            drive: if driving { -1. } else { 0. },
            brake: !driving,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tanks::TankDamageCause;

    fn advance(g: &mut Siege, trial: ShearTrial, until: u64) {
        let cells = g.material_cells();
        while g.tick() < until {
            g.step(Default::default(), trial.driver(g.tick() + 1));
            let s = g.shear().unwrap();
            assert!(s.fracture_kj <= s.work_kj + 0.001);
            assert_eq!(s.refused, 0);
        }
        assert_eq!(g.material_cells(), cells);
        assert_eq!(g.world.terrain_diagnostics().rejected_releases, 0);
        assert!(g.world.terrain_diagnostics().issues.is_empty());
        g.lasers().unwrap()[1].audit().unwrap();
    }

    #[test]
    fn the_weight_removes_the_last_twenty_points_and_sheds_material_before_release() {
        let trial = ShearTrial::held(false, 16);
        let mut g = trial.start(7);
        advance(&mut g, trial, 93);
        let s = g.shear().unwrap();
        assert!(s.shear > s.limit);
        assert_eq!((s.strength, s.worn, s.work_kj), (20, 0, 0.));
        assert_eq!(g.dust().packets, 0);
        advance(&mut g, trial, 107);
        let s = g.shear().unwrap();
        assert_eq!((s.first_damage, s.spalled), (Some(98), Some(107)));
        assert_eq!(g.dust().packets, 16);
        assert_eq!(Excavation::strengths(&g), [0, 0, 0, 18]);
        advance(&mut g, trial, 233);
        let s = g.shear().unwrap();
        assert_eq!((s.strength, s.dropped), (1, None));
        assert!(s.sag > 0.45 && s.turn < -0.2);
        assert_eq!(g.detached_tonnes(), 0.);
        advance(&mut g, trial, 234);
        let s = g.shear().unwrap();
        assert_eq!((s.dropped, s.worn), (Some(234), 20));
        assert!((s.fracture_kj - 19.8).abs() < 0.001);
        assert_eq!(g.dust().packets, 32);
        assert!((g.detached_tonnes() - s.tonnes).abs() < 0.01);
        let gun = &g.lasers().unwrap()[1];
        assert_eq!((gun.cuts, gun.charge_kj), (0, 76.));
        advance(&mut g, trial, 300);
        assert_eq!(
            g.pressure.unwrap().loss,
            Some((279, TankDamageCause::Crush))
        );
    }

    #[test]
    fn less_weight_or_an_uncut_joint_holds() {
        for trial in [ShearTrial::held(true, 16), ShearTrial::held(false, 0)] {
            let mut g = trial.start(7);
            advance(&mut g, trial, ShearTrial::TICKS);
            let s = g.shear().unwrap();
            assert!(s.shear < s.limit);
            assert_eq!((s.worn, s.work_kj, s.dropped), (0, 0., None));
            assert_eq!(s.strength, 100 - 5 * trial.pulses);
            assert_eq!(g.dust().packets, 0);
        }
    }

    #[test]
    fn a_final_laser_cut_and_a_delayed_failure_charge_different_sources() {
        let mut start = ShearTrial::held(true, 18).start(7);
        advance(&mut start, ShearTrial::held(true, 18), 94);
        for pulses in 18..=20 {
            let trial = ShearTrial::held(true, pulses);
            let mut g = start.clone();
            advance(&mut g, trial, 360);
            let s = g.shear().unwrap();
            assert_eq!(
                s.dropped,
                match pulses {
                    18 => None,
                    19 => Some(348),
                    _ => Some(96),
                }
            );
            assert_eq!(g.lasers().unwrap()[1].cuts, u32::from(pulses == 20));
            assert_eq!(s.work_kj > 0., pulses == 19);
            assert_eq!(s.spalled.is_some(), pulses == 19);
        }
    }

    #[test]
    fn the_same_burst_leaves_a_window_to_reverse() {
        for trial in &ShearTrial::RUNS[2][..2] {
            let mut g = trial.start(7);
            advance(&mut g, *trial, 320);
            assert!(g.shear().unwrap().dropped.is_some());
            if trial.reverse == Some(165) {
                let tank = g.world.tank_snapshot(g.tank).unwrap();
                assert!(g.local(tank.assembly.chassis.position).x < Rescue::REFUGE_X);
            } else {
                assert!(matches!(
                    g.pressure.unwrap().loss,
                    Some((_, TankDamageCause::Crush))
                ));
            }
        }
    }
}
