//! Matched inputs for a driver underneath the falling rock. Reaching
//! the refuge is a measurement in planet coordinates, never a teleport.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rescue {
    Timing,
    Breakout,
    Press,
}

impl Rescue {
    pub const ALL: [Self; 3] = [Self::Timing, Self::Breakout, Self::Press];
    pub const TICKS: u64 = 840;
    pub const REFUGE_X: f32 = -10.;
    pub(super) const SPAWN: Vec2 = Vec2::new(-4.95, 19.);

    pub fn site(self) -> Site {
        Site::Shock(match self {
            Self::Press => Hill::Monolith,
            _ => Hill::Keystone(Floor::Rescue),
        })
    }

    pub fn start(self, reply: bool) -> u64 {
        match (self, reply) {
            (Self::Timing, false) => 580,
            (Self::Timing, true) => 330,
            (Self::Breakout, _) => 380,
            (Self::Press, false) => 31,
            (Self::Press, true) => 29,
        }
    }

    pub fn cutter(self, tick: u64) -> (u8, bool) {
        match self {
            Self::Press => (90, (61..=80).contains(&tick)),
            _ => QuarryCut::Roof(50).input(tick),
        }
    }

    /// The breakout pair differs only in one trigger press.
    pub fn driver(self, reply: bool, start: u64, tick: u64) -> SurfaceTankAction {
        let duration = if self == Self::Breakout { 290 } else { 240 };
        let driving = tick >= start && tick - start < duration;
        SurfaceTankAction {
            drive: if driving { -1. } else { 0. },
            brake: !driving,
            fire: self == Self::Breakout && reply && tick.checked_sub(start) == Some(41),
            ..Default::default()
        }
    }
}

impl Site {
    pub fn rescue(self) -> bool {
        self == Rescue::Timing.site() || self.under_slab()
    }

    pub fn under_slab(self) -> bool {
        matches!(
            self,
            Site::Shock(
                Hill::Monolith
                    | Hill::Gate
                    | Hill::Shear { .. }
                    | Hill::Transfer { .. }
                    | Hill::Cleave { .. }
            )
        )
    }
}

impl Siege {
    /// Fire the original surface tank with the usual elevation and
    /// trigger controls. Its shot is independent of the driver below.
    pub(super) fn surface_shot(&mut self, gun: TankId) {
        let tick = self.tick() + 1;
        let Some(previous) = self.world.physics.tanks.current_command(gun) else {
            return;
        };
        let command = Hill::input(23, tick).command(previous, STEP.as_secs_f32());
        self.world.command_tank(gun, command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tanks::{ShotBody, ShotOutcome, ShotStop, TankDamageCause};

    fn run(s: &mut Siege, trial: Rescue, reply: bool, until: u64) {
        let initial = s.material_cells();
        let start = trial.start(reply);
        while s.tick() < until {
            let tick = s.tick() + 1;
            let (angle, burn) = trial.cutter(tick);
            s.aim_tunnel(angle, burn);
            s.step(Default::default(), trial.driver(reply, start, tick));
        }
        assert_eq!(s.material_cells(), initial);
        assert_eq!(s.world.terrain_diagnostics().rejected_releases, 0);
    }

    fn x(s: &Siege) -> f32 {
        let tank = s.world.tank_snapshot(s.tank).unwrap();
        s.local(tank.assembly.chassis.position).x
    }

    #[test]
    fn wheels_can_spin_under_the_rock_without_reaching_shelter() {
        let trial = Rescue::Timing;
        let mut late = Siege::new(7, trial.site());
        let gun = late.surface_gun.unwrap();
        assert_ne!(gun, late.tank);
        assert_eq!(late.world.tank_snapshot(gun).unwrap().command.facing, -1.);
        assert_eq!(late.tunnel_cutter().unwrap().degrees, 50);
        run(&mut late, trial, false, 329);
        let roof = late.flexure().unwrap();
        assert_eq!(roof.breach, Some(144));
        assert_eq!(
            roof.failures.iter().map(|f| f.tick).collect::<Vec<_>>(),
            [224, 298]
        );
        let mut early = late.clone();
        run(&mut late, trial, false, Rescue::TICKS);
        run(&mut early, trial, true, Rescue::TICKS);
        assert!(late.traction.as_ref().unwrap().rolled > 5.);
        assert!(late.rockfall().unwrap().buried > 2.);
        assert!(x(&late) > -6.);
        assert!(x(&early) < Rescue::REFUGE_X);
        for s in [late, early] {
            let p = s.pressure.unwrap();
            assert_eq!((p.armor, p.frame), (100., 1.));
        }
    }

    #[test]
    fn a_blocked_round_costs_armor_and_changes_the_escape() {
        let trial = Rescue::Breakout;
        let mut coast = Siege::new(7, trial.site());
        run(&mut coast, trial, false, 420);
        assert!(coast.rockfall().unwrap().buried > 1.);
        let mut fire = coast.clone();
        run(&mut fire, trial, true, 421);
        let shot = &fire.world.tank_shots_ended[0];
        assert_eq!(shot.tank, fire.tank);
        assert!(shot.launch.blocked);
        let end = shot.end.as_ref().unwrap();
        assert_eq!(
            end.outcome,
            ShotOutcome::Burst {
                on: Some(ShotStop::Ground)
            }
        );
        assert_eq!(end.harm[0].body, ShotBody::Tank(fire.tank));
        assert!(end.harm[0].health > 20.);
        run(&mut coast, trial, false, Rescue::TICKS);
        run(&mut fire, trial, true, Rescue::TICKS);
        assert!(x(&coast) > Rescue::REFUGE_X);
        assert!(x(&fire) < Rescue::REFUGE_X);
        assert_eq!(coast.pressure.unwrap().armor, 100.);
        assert!((79.0..80.0).contains(&fire.pressure.unwrap().armor));
    }

    #[test]
    fn a_sustained_load_can_crush_the_frame_with_armor_left() {
        let trial = Rescue::Press;
        let mut held = Siege::new(7, trial.site());
        run(&mut held, trial, false, 28);
        let mut free = held.clone();
        run(&mut held, trial, false, 79);
        assert_eq!(held.tunnel_cutter().unwrap().gun.cuts, 0);
        run(&mut held, trial, false, 80);
        assert_eq!(held.tunnel_cutter().unwrap().gun.cuts, 1);
        assert!((held.detached_tonnes() - 881.75).abs() < 0.01);
        run(&mut held, trial, false, 117);
        let p = held.pressure.as_ref().unwrap();
        assert_eq!(p.first_yield, Some(117));
        assert!(p.frame > 0. && p.frame < 0.4);
        run(&mut held, trial, false, 128);
        assert!(held.world.tank_snapshot(held.tank).is_none());
        let p = held.pressure.unwrap();
        assert_eq!(p.loss, Some((128, TankDamageCause::Crush)));
        assert!(p.armor > 95. && p.peak_steady_kn > Pressure::YIELD_KN);
        assert_eq!(p.frame, 0.);
        run(&mut free, trial, true, 300);
        assert!(x(&free) < Rescue::REFUGE_X);
        let p = free.pressure.unwrap();
        assert!(p.armor < 95.);
        assert_eq!((p.steady_kj, p.frame), (0., 1.));
    }
}
