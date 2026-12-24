//! Two laser bursts from one tank at opposite ends of a loaded slab.
//! Only the trigger, pan and drive commands are scripted.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferTrial {
    pub west: u8,
    pub east: u8,
    pub reverse: Option<u64>,
}

impl TransferTrial {
    pub const TICKS: u64 = 960;
    pub const WEST: u64 = 65;
    pub const EAST: u64 = 229;
    pub const REFUGE_X: f32 = -5.;
    pub const RUNS: [[Self; 3]; 3] = [
        [Self::cut(8, 18), Self::cut(14, 18), Self::cut(14, 0)],
        [Self::cut(15, 17), Self::cut(16, 16), Self::cut(18, 14)],
        [Self::drive(600), Self::drive(610), Self::drive(620)],
    ];

    const fn cut(west: u8, east: u8) -> Self {
        Self {
            west,
            east,
            reverse: None,
        }
    }

    const fn drive(tick: u64) -> Self {
        Self {
            reverse: Some(tick),
            ..Self::cut(14, 18)
        }
    }

    pub fn start(self, seed: u64) -> Siege {
        let mut g = Siege::new(seed, Site::Shock(Hill::Transfer { short: false }));
        g.toggle_cutter();
        g
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let pulse = |start, n: u8| (start..start + u64::from(n)).contains(&tick);
        let drive = self.reverse.is_some_and(|t| tick >= t && tick - t < 210);
        SurfaceTankAction {
            aim: if pulse(1, 60) || pulse(85, 136) {
                1.
            } else {
                0.
            },
            fire: pulse(Self::WEST, self.west) || pulse(Self::EAST, self.east),
            drive: if drive { -1. } else { 0. },
            brake: !drive,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tanks::TankDamageCause;

    fn advance(g: &mut Siege, run: TransferTrial, until: u64) {
        let cells = g.material_cells();
        while g.tick() < until {
            g.step(Default::default(), run.driver(g.tick() + 1));
            for end in g.bearings().unwrap() {
                assert!(end.fracture_kj <= end.work_kj + 0.001);
                assert_eq!(end.refused, 0);
            }
        }
        assert_eq!(g.material_cells(), cells);
        let d = g.world.terrain_diagnostics();
        assert_eq!(d.rejected_releases, 0);
        assert!(d.issues.is_empty());
        g.lasers().unwrap()[1].audit().unwrap();
    }

    #[test]
    fn the_other_bank_carries_the_slab_until_it_also_fails() {
        let run = TransferTrial::cut(14, 18);
        let mut g = run.start(7);
        advance(&mut g, run, 246);
        let [w, e] = g.bearings().unwrap();
        assert_eq!((w.strength, e.strength), (30, 10));
        assert!(w.shear < w.limit && e.shear > e.limit);
        assert_eq!((w.worn, e.worn), (0, 0));
        let gun = &g.lasers().unwrap()[1];
        assert_eq!((gun.cuts, gun.charge_kj), (0, 74.));
        advance(&mut g, run, 403);
        let [w, e] = g.bearings().unwrap();
        assert_eq!((e.spalled, e.dropped), (Some(387), Some(403)));
        assert_eq!((w.worn, w.spalled, w.dropped), (0, None, None));
        assert_eq!(g.detached_tonnes(), 0.);
        assert_eq!(g.dust().packets, 32);

        // Clone at the handoff. The surviving spring and the removed one
        // must stay distinct even though both had the same body pair.
        let mut g = g.clone();
        advance(&mut g, run, 421);
        let [w, e] = g.bearings().unwrap();
        assert!(w.shear > 11_000. && w.shear > w.limit);
        assert_eq!(w.first_damage, Some(420));
        assert_eq!(e.worn, 10);
        advance(&mut g, run, 647);
        assert_eq!(g.detached_tonnes(), 0.);
        assert_eq!(g.dust().packets, 48);
        advance(&mut g, run, 648);
        let [w, e] = g.bearings().unwrap();
        assert_eq!((w.spalled, w.dropped), (Some(463), Some(648)));
        assert!((g.detached_tonnes() - w.tonnes).abs() < 0.01);
        assert_eq!(g.dust().packets, 64);
        assert!(w.sag > 0.45);
        assert_eq!((w.worn, e.worn), (30, 10));
        assert_eq!(g.lasers().unwrap()[1].charge_kj, 74.);
        advance(&mut g, run, 700);
        assert_eq!(
            g.pressure.unwrap().loss,
            Some((685, TankDamageCause::Crush))
        );
    }

    #[test]
    fn either_leaving_the_right_intact_or_scoring_the_left_less_prevents_collapse() {
        for run in [TransferTrial::cut(14, 0), TransferTrial::cut(8, 18)] {
            let mut g = run.start(7);
            advance(&mut g, run, TransferTrial::TICKS);
            let [w, e] = g.bearings().unwrap();
            assert_eq!((w.worn, w.dropped, w.work_kj), (0, None, 0.));
            assert!(w.shear < w.limit);
            if run.east == 0 {
                assert_eq!(e.strength, 100);
                assert_eq!(g.dust().packets, 0);
            } else {
                assert!(e.dropped.is_some());
                assert!(w.shear > 10_000.);
            }
            assert_eq!(g.detached_tonnes(), 0.);
            assert!(g.pressure.unwrap().loss.is_none());
        }
    }

    #[test]
    fn moving_one_pulse_reverses_the_order_at_the_same_energy() {
        for left in [15, 16] {
            let run = TransferTrial::cut(left, 32 - left);
            let mut g = run.start(7);
            advance(&mut g, run, 670);
            let [w, e] = g.bearings().unwrap();
            assert_eq!(w.dropped.unwrap() < e.dropped.unwrap(), left == 16);
            let gun = &g.lasers().unwrap()[1];
            assert_eq!((gun.cuts, gun.charge_kj), (0, 74.));
        }
    }
}
