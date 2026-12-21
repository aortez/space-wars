//! The only scripted events on the bluff are control inputs.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultTrial {
    /// Number of laser pulses with a fixed pan.
    Laser(u8),
    /// Pan ticks before firing one shell into the taller profile.
    Cannon(u8),
    /// First tick of forward drive under a fixed cutter.
    Drive(u64),
}

impl FaultTrial {
    pub const TICKS: u64 = 480;
    /// The vertical projection of the initial outer edge, in metres.
    pub const EDGE_X: f32 = 6.25;
    pub const RUNS: [[Self; 3]; 3] = [
        [Self::Laser(85), Self::Laser(86), Self::Laser(78)],
        [Self::Cannon(32), Self::Cannon(33), Self::Cannon(35)],
        [Self::Drive(6), Self::Drive(205), Self::Drive(105)],
    ];

    pub const SHATTER: [[Self; 3]; 3] = [
        [Self::Laser(85), Self::Laser(86), Self::Laser(78)],
        [Self::Cannon(32), Self::Cannon(46), Self::Cannon(33)],
        [Self::Drive(53), Self::Drive(52), Self::Drive(6)],
    ];

    pub fn start(self, seed: u64) -> Siege {
        let high = matches!(self, Self::Cannon(_));
        let mut g = Siege::new(seed, Site::Shock(Hill::Fault { high }));
        if !high {
            g.toggle_cutter();
        }
        g
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let (aim, fire, drive) = match self {
            Self::Laser(n) => (33, n, false),
            Self::Cannon(pan) => (pan, 1, false),
            Self::Drive(t) => (0, 0, tick >= t && tick - t < 195),
        };
        SurfaceTankAction {
            aim: if (1..=u64::from(aim)).contains(&tick) {
                1.
            } else {
                0.
            },
            fire: (61..61 + u64::from(fire)).contains(&tick),
            drive: if drive { 1. } else { 0. },
            brake: !drive,
            ..Default::default()
        }
    }

    pub fn cutter(self, tick: u64) -> (u8, bool) {
        if matches!(self, Self::Drive(_)) {
            (80, (90..168).contains(&tick))
        } else {
            (90, false)
        }
    }

    pub fn step(self, g: &mut Siege) {
        let tick = g.tick() + 1;
        let (angle, fire) = self.cutter(tick);
        g.aim_tunnel(angle, fire);
        g.step(Default::default(), self.driver(tick));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance(g: &mut Siege, run: FaultTrial, to: u64) {
        let count = g.material_cells();
        while g.tick() < to {
            run.step(g);
            assert_eq!(g.material_cells(), count);
            let r = g.fault().unwrap();
            assert_eq!(r.refused, 0);
            for c in &r.cracks {
                assert!(c.face.price > 0. && c.face.ratio() >= 1.);
            }
        }
        g.lasers().unwrap()[1].audit().unwrap();
        g.tunnel_cutter().unwrap().gun.audit().unwrap();
        let d = g.world.terrain_diagnostics();
        assert_eq!(d.rejected_releases, 0);
        assert!(d.issues.is_empty());
    }

    #[test]
    fn an_intact_hill_stands_under_its_own_weight() {
        for high in [false, true] {
            let mut g = Siege::new(7, Site::Shock(Hill::Fault { high }));
            let initial = g.fault().unwrap().peak;
            assert!(initial.ratio() > 0. && initial.ratio() < 1.);
            for _ in 0..FaultTrial::TICKS {
                g.step(
                    Default::default(),
                    SurfaceTankAction {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            let r = g.fault().unwrap();
            assert_eq!(r.peak.ratio(), initial.ratio());
            assert!(r.cracks.is_empty() && r.falls.is_empty());
            assert_eq!(g.detached_tonnes(), 0.);
        }
    }

    #[test]
    fn one_pulse_changes_an_arrested_crack_into_a_stepped_fracture() {
        let stop = FaultTrial::Laser(85);
        let cut = FaultTrial::Laser(86);
        let mut g = stop.start(7);
        advance(&mut g, stop, 145);
        let mut branch = g.clone();
        advance(&mut branch, stop, FaultTrial::TICKS);
        let r = branch.fault().unwrap();
        assert_eq!(r.cracks.len(), 1);
        assert_eq!(r.cracks[0].tick, 139);
        assert!(r.peak.ratio() < 1. && r.peak.ratio() > 0.98);
        assert!(r.falls.is_empty());

        advance(&mut g, cut, 146);
        assert_eq!(g.fault().unwrap().cracks.len(), 2);
        let left = g.lasers().unwrap()[1].charge_kj;
        assert_eq!(left + 0.125, branch.lasers().unwrap()[1].charge_kj);
        advance(&mut g, cut, 151);
        assert_eq!(g.detached_tonnes(), 0.);
        advance(&mut g, cut, 152);
        let r = g.fault().unwrap();
        assert_eq!(r.cracks.len(), 8);
        assert_eq!(r.falls[0].tick, 152);
        assert!((r.falls[0].tonnes - 50.5).abs() < 0.001);
        let path = &r.cracks[1..];
        assert!(path.iter().any(|c| c.face.normal == Vec2::X));
        assert!(path.iter().any(|c| c.face.normal == Vec2::Y));
        assert!(
            path.iter()
                .any(|c| (c.face.at - path[0].face.at).length_squared() > 4.)
        );

        advance(&mut g, cut, 240);
        let gun = &g.lasers().unwrap()[1];
        assert_eq!(gun.charge_kj, left);
        assert_eq!(gun.cuts, 4);
        assert_eq!(gun.cuts, branch.lasers().unwrap()[1].cuts);
        let land = g.landings().unwrap();
        assert_eq!((land.count, land.opened), (1, 15));
        assert_eq!(land.last.as_ref().unwrap().tick, 194);
    }

    #[test]
    fn a_cannon_crater_changes_the_path_and_the_landing_can_break_another_piece() {
        for pan in [32, 33, 35] {
            let run = FaultTrial::Cannon(pan);
            let mut g = run.start(7);
            advance(&mut g, run, 230);
            assert!(g.impact().unwrap().fracture > 0.);
            let r = g.fault().unwrap();
            if pan == 33 {
                assert!(r.cracks.is_empty() && r.falls.is_empty());
            } else {
                let t = if pan == 32 { 69 } else { 68 };
                assert_eq!(r.cracks.len(), 7);
                assert_eq!(r.falls.len(), 2);
                assert_eq!(r.falls[0].tick, t);
                assert_eq!(
                    r.falls[1].tick,
                    g.landings().unwrap().last.as_ref().unwrap().tick
                );
                assert!((r.falls[1].tonnes - 0.25).abs() < 0.001);
            }
        }
    }
}
