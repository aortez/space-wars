//! Driver inputs for three excavation experiments. The cutter uses the
//! tank's mount, ray cast, charge and trigger throughout.
use super::*;
use engine_terrain::CellCoord;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Excavation {
    Reverse,
    Cannon { tick: u64 },
    Cutter { tick: u64 },
    Gate { top_first: bool, second: u8 },
    GateShot,
    Link { pan: u8, pulses: u8 },
}

impl Excavation {
    pub const TICKS: u64 = 480;
    pub const RUNS: [[Self; 3]; 3] = [
        [
            Self::Reverse,
            Self::Cannon { tick: 271 },
            Self::Cutter { tick: 271 },
        ],
        [
            Self::Gate {
                top_first: true,
                second: 20,
            },
            Self::Gate {
                top_first: false,
                second: 20,
            },
            Self::GateShot,
        ],
        [
            Self::Link {
                pan: 56,
                pulses: 20,
            },
            Self::Link {
                pan: 55,
                pulses: 20,
            },
            Self::Link {
                pan: 56,
                pulses: 19,
            },
        ],
    ];

    pub fn site(self) -> Site {
        match self {
            Self::Gate { .. } | Self::GateShot => Site::Shock(Hill::Gate),
            _ => Rescue::Press.site(),
        }
    }

    pub fn start(self, seed: u64) -> Siege {
        let mut game = Siege::new(seed, self.site());
        if matches!(
            self,
            Self::Cutter { .. } | Self::Gate { .. } | Self::Link { .. }
        ) {
            game.toggle_cutter();
        }
        game
    }

    /// Only the first group uses the fixed cutter to recreate the collapse.
    pub fn tunnel(self, tick: u64) -> (u8, bool) {
        match self {
            Self::Reverse | Self::Cannon { .. } | Self::Cutter { .. } => Rescue::Press.cutter(tick),
            _ => (90, false),
        }
    }

    pub fn driver(self, t: u64) -> SurfaceTankAction {
        let pulse = |start, count: u8| t >= start && t - start < u64::from(count);
        let (moving, aim, fire) = match self {
            // Continue reversing through tick 270. Even one brake interval
            // here can change the outcome independently of the weapon.
            Self::Reverse | Self::Cannon { .. } | Self::Cutter { .. } => {
                let fire = match self {
                    Self::Cannon { tick } => t == tick,
                    Self::Cutter { tick } => pulse(tick, 20),
                    _ => false,
                };
                ((30..450).contains(&t), 0., fire)
            }
            Self::Gate { top_first, second } => {
                let aim = if top_first && pulse(1, 10) {
                    1.
                } else if pulse(61, 10) {
                    if top_first { -1. } else { 1. }
                } else {
                    0.
                };
                (
                    (91..311).contains(&t),
                    aim,
                    pulse(41, 20) || pulse(71, second),
                )
            }
            Self::GateShot => ((91..311).contains(&t), 0., t == 41),
            Self::Link { pan, pulses } => (
                (97..307).contains(&t),
                if pulse(1, pan) { 1. } else { 0. },
                pulse(77, pulses),
            ),
        };
        SurfaceTankAction {
            drive: if moving { -1. } else { 0. },
            brake: !moving,
            aim,
            fire,
            ..Default::default()
        }
    }

    /// Remaining strength on the planet at the lower and upper gate
    /// stones, the abutment corner and the slab's single link. Detached
    /// stones leave their original sockets empty even if still intact.
    pub fn strengths(game: &Siege) -> [u8; 4] {
        let field = game.world.planet_terrain(0).expect("excavation planet");
        let center = field.local_to_cell(Vec2::ZERO).unwrap();
        [(-18, 36), (-18, 37), (-14, 39), (-13, 40)].map(|(x, y)| {
            field
                .cell(CellCoord::new(center.x + x, center.y + y))
                .unwrap()
                .durability
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tanks::TankDamageCause;

    fn advance(game: &mut Siege, run: Excavation, until: u64) {
        let cells = game.material_cells();
        while game.tick() < until {
            let tick = game.tick() + 1;
            let (angle, burn) = run.tunnel(tick);
            game.aim_tunnel(angle, burn);
            game.step(Default::default(), run.driver(tick));
        }
        assert_eq!(game.material_cells(), cells);
        assert_eq!(game.world.terrain_diagnostics().rejected_releases, 0);
        game.lasers().unwrap()[1].audit().unwrap();
    }

    fn reached(game: &Siege) -> bool {
        let tank = game.world.tank_snapshot(game.tank).unwrap();
        game.local(tank.assembly.chassis.position).x <= Rescue::REFUGE_X
    }

    #[test]
    fn one_shot_changes_the_continuous_reverse_run() {
        let [control, cannon, _] = Excavation::RUNS[0];
        let mut reverse = control.start(7);
        advance(&mut reverse, control, 270);
        let mut fire = reverse.clone();
        advance(&mut fire, cannon, 271);
        assert!(fire.world.tank_shots_ended[0].launch.blocked);
        assert_eq!(fire.world.terrain_cannon_hits(), 1);
        advance(&mut fire, cannon, 272);
        assert!(fire.detached_tonnes() > reverse.detached_tonnes() + 0.9);
        advance(&mut fire, cannon, 360);
        advance(&mut reverse, control, 360);
        assert_eq!(
            fire.traction.as_ref().unwrap().powered_ticks,
            reverse.traction.as_ref().unwrap().powered_ticks
        );
        assert!(reached(&fire));
        assert!(!reached(&reverse));
        assert!(reverse.pressure.unwrap().armor - fire.pressure.unwrap().armor > 34.);
    }

    #[test]
    fn the_same_two_cuts_in_reverse_order_leave_a_block_in_the_way() {
        let [upper, lower, _] = Excavation::RUNS[1];
        for run in [upper, lower] {
            let mut g = run.start(7);
            advance(&mut g, run, 60);
            let fallen = run == upper;
            assert_eq!(
                Excavation::strengths(&g),
                [0, if fallen { 0 } else { 100 }, 100, 100]
            );
            assert_eq!(
                g.lasers().unwrap()[1].detached_tonnes,
                if fallen { 0.25 } else { 0. }
            );
            advance(&mut g, run, 90);
            let gun = &g.lasers().unwrap()[1];
            assert_eq!((gun.cuts, gun.charge_kj), (2, 52.));
            assert_eq!(Excavation::strengths(&g), [0, 0, 100, 100]);
            let hit = g.local(gun.beam.unwrap().to);
            assert!(if fallen {
                hit.x < -15.
            } else {
                (hit.x + 9.).abs() < 0.5
            });
            advance(&mut g, run, 310);
            assert_eq!(reached(&g), !fallen);
            assert_eq!(g.pressure.unwrap().armor, 100.);
        }
    }

    #[test]
    fn a_shell_at_the_gate_can_take_out_the_link_too() {
        let run = Excavation::GateShot;
        let mut g = run.start(7);
        advance(&mut g, run, 42);
        assert_eq!(Excavation::strengths(&g), [100; 4]);
        advance(&mut g, run, 43);
        assert_eq!(Excavation::strengths(&g), [0; 4]);
        assert!((g.detached_tonnes() - 881.75).abs() < 0.01);
        advance(&mut g, run, 100);
        let meter = g.pressure.unwrap();
        assert_eq!(meter.loss, Some((84, TankDamageCause::Crush)));
        assert!(meter.armor > 90.);
    }

    #[test]
    fn one_aim_tick_selects_the_link_and_one_last_pulse_severs_it() {
        let [sever, trim, nick] = Excavation::RUNS[2];
        for run in [sever, trim, nick] {
            let mut g = run.start(7);
            advance(&mut g, run, 95);
            let [_, _, corner, link] = Excavation::strengths(&g);
            assert_eq!(
                (corner, link),
                if run == trim { (5, 100) } else { (100, 5) }
            );
            advance(&mut g, run, 96);
            let gun = &g.lasers().unwrap()[1];
            assert_eq!(gun.cuts, u32::from(run != nick));
            assert_eq!(g.tunnel_cutter().unwrap().gun.charge_kj, 78.);
            assert_eq!(gun.detached_tonnes > 881., run == sever);
            advance(&mut g, run, 260);
            if run == sever {
                assert_eq!(
                    g.pressure.unwrap().loss,
                    Some((131, TankDamageCause::Crush))
                );
            } else {
                assert!(reached(&g));
            }
        }
    }
}
