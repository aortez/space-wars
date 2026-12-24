//! A tank scores one shoulder. A second cutter works up through the other.
//! The presets supply only inputs at 60 Hz.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CleaveTrial {
    pub heavy: bool,
    pub pulses: u8,
    pub reverse: Option<u64>,
}

impl CleaveTrial {
    pub const TICKS: u64 = 840;
    pub const TANK: u64 = 245;
    pub const TUNNEL: u64 = 300;
    pub const REFUGE_X: f32 = -6.5;
    pub const RUNS: [[Self; 3]; 3] = [
        [
            Self::cut(true, 20),
            Self::cut(true, 40),
            Self::cut(true, 60),
        ],
        [
            Self::cut(false, 56),
            Self::cut(false, 57),
            Self::cut(false, 58),
        ],
        [Self::drive(285), Self::drive(305), Self::cut(false, 60)],
    ];

    const fn cut(heavy: bool, pulses: u8) -> Self {
        Self {
            heavy,
            pulses,
            reverse: None,
        }
    }

    const fn drive(tick: u64) -> Self {
        Self {
            reverse: Some(tick),
            ..Self::cut(false, 60)
        }
    }

    pub fn start(self, seed: u64) -> Siege {
        let mut g = Siege::new(seed, Site::Shock(Hill::Cleave { heavy: self.heavy }));
        g.toggle_cutter();
        g
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let drive = self.reverse.is_some_and(|t| tick >= t && tick - t < 210);
        SurfaceTankAction {
            aim: if (1..=234).contains(&tick) { 1. } else { 0. },
            fire: (Self::TANK..Self::TANK + 20).contains(&tick),
            drive: if drive { -1. } else { 0. },
            brake: !drive,
            ..Default::default()
        }
    }

    pub fn cutter(self, tick: u64) -> bool {
        (Self::TUNNEL..Self::TUNNEL + u64::from(self.pulses)).contains(&tick)
    }

    pub fn step(self, game: &mut Siege) {
        let tick = game.tick() + 1;
        game.aim_tunnel(90, self.cutter(tick));
        game.step(Default::default(), self.driver(tick));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance(g: &mut Siege, run: CleaveTrial, until: u64) {
        let cells = g.material_cells();
        while g.tick() < until {
            run.step(g);
            for joint in &g.span().unwrap().joints {
                for layer in &joint.layers {
                    if layer.cost_kj > 0. {
                        assert!(layer.broken.is_some());
                        assert!(layer.ratio >= 1.);
                        assert!(layer.work_kj + 0.001 >= layer.cost_kj);
                    }
                }
            }
        }
        assert_eq!(g.material_cells(), cells);
        let d = g.world.terrain_diagnostics();
        assert!(d.issues.is_empty());
        assert_eq!(d.rejected_releases, 0);
        g.lasers().unwrap()[1].audit().unwrap();
        g.tunnel_cutter().unwrap().gun.audit().unwrap();
    }

    #[test]
    fn an_uncut_crown_stays_bonded_under_its_own_weight() {
        for heavy in [false, true] {
            let mut g = CleaveTrial::cut(heavy, 0).start(7);
            for _ in 0..CleaveTrial::TICKS {
                g.step(
                    Default::default(),
                    SurfaceTankAction {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            let s = g.span().unwrap();
            assert!(
                s.joints
                    .iter()
                    .flat_map(|j| j.layers)
                    .all(|l| l.broken.is_none())
            );
            assert_eq!(g.detached_tonnes(), 0.);
            assert!(s.sag.abs() < 0.01);
        }
    }

    #[test]
    fn a_pair_can_detach_together_then_split_in_flight() {
        let run = CleaveTrial::RUNS[0][2];
        let mut g = run.start(7);
        advance(&mut g, run, 339);
        let [lower, middle, top] = g.span().unwrap().joints[1].layers;
        assert_eq!(
            (lower.broken, middle.broken, top.broken),
            (Some(319), Some(339), None)
        );
        assert_eq!((lower.work_kj, middle.work_kj), (0., 0.));
        advance(&mut g, run, 357);
        let l = g.span().unwrap().joints[1].layers[2];
        assert_eq!(l.broken, Some(357));
        assert!(l.cost_kj > 0.);
        assert_eq!(g.detached_tonnes(), 0.);
        let mut g = g.clone();
        advance(&mut g, run, 365);
        let s = g.span().unwrap();
        assert_eq!(s.released, [None, Some(365), Some(365)]);
        assert_eq!(s.joints[2].opened, None);
        assert!((g.detached_tonnes() - 75.75).abs() < 0.01);
        advance(&mut g, run, 368);
        assert_eq!(g.span().unwrap().joints[2].opened, Some(368));
        advance(&mut g, run, CleaveTrial::TICKS);
        assert_eq!(g.span().unwrap().released[0], None);
        assert!(g.span().unwrap().sag > 1.5);
    }

    #[test]
    fn the_same_three_cut_cells_can_leave_the_roof_hanging_wedged_or_falling() {
        for run in CleaveTrial::RUNS[1] {
            let mut g = run.start(7);
            advance(&mut g, run, CleaveTrial::TICKS);
            assert_eq!(g.lasers().unwrap()[1].cuts, 1);
            assert_eq!(g.tunnel_cutter().unwrap().gun.cuts, 2);
            let s = g.span().unwrap();
            let p = g.pressure.as_ref().unwrap();
            match run.pulses {
                56 => {
                    assert_eq!(s.joints[1].opened, Some(364));
                    assert_eq!(
                        s.joints[3].layers.map(|l| l.broken),
                        [Some(394), Some(482), None]
                    );
                    assert_eq!(s.released, [None; 3]);
                    assert!(s.sag < 0.03);
                }
                57 => {
                    assert_eq!(s.released, [Some(378); 3]);
                    assert_eq!(s.joints[2].opened, None);
                    assert!((0.1..0.2).contains(&s.sag));
                    assert_eq!(p.first_contact, None);
                }
                58 => {
                    assert!(s.joints.iter().all(|j| j.opened.is_some()));
                    assert!(s.sag > 1.3);
                    assert_eq!(p.first_contact, Some(687));
                    assert!(p.frame < 1.);
                }
                _ => unreachable!(),
            }
        }
    }
}
