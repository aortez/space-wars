//! The two hosts supply local directions and clear sight lines. Responses
//! are measured in preferred neighbor spacings and seconds of swimming.
use crate::Vec2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Behavior {
    #[default]
    Cruising,
    Fleeing,
    Regrouping,
    Curious,
}

/// A snapshot of nearby fish, taken before any fish moves this tick.
#[derive(Clone, Copy, Default)]
pub struct Neighbors {
    separation: Vec2,
    center: Vec2,
    heading: Vec2,
    count: u32,
}

impl Neighbors {
    /// Offset to the other fish in preferred spacings. Avoid all species,
    /// but only swim in formation with members of the same school.
    pub fn see(&mut self, offset: Vec2, velocity: Vec2, schoolmate: bool) {
        let d = offset.length();
        if d < 1. {
            self.separation -= offset.normalized() * (1. - d);
        }
        if schoolmate && d <= 6. {
            self.center += offset;
            self.heading += velocity.normalized();
            self.count += 1;
        }
    }
}

/// Only the strongest alarm and closest quiet visitor matter. Multiple
/// splashes in the same step cannot stack into an unbounded acceleration.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Visitors {
    alarm: f32,
    away: Vec2,
    quiet: Option<Vec2>,
}

impl Visitors {
    pub const RANGE: f32 = 4.5;

    /// Position of the hull relative to this fish in the host's swim frame.
    /// A resting swimmer is interesting at a distance, dangerous up close.
    pub fn swimmer(&mut self, offset: Vec2, radius: f32, speed: f32, spacing: f32) {
        let gap = (offset.length() - radius) / spacing;
        if gap > Self::RANGE {
            return;
        }
        let motion = (speed / spacing - 0.55).clamp(0., 1.);
        let reach = 0.8 + 2.2 * motion;
        if gap < reach {
            self.startle(offset, (1. - gap / reach).min(1.));
        } else if motion == 0. && self.quiet.is_none_or(|v| gap < v.length()) {
            self.quiet = Some(offset.normalized() * gap);
        }
    }

    pub fn splash(&mut self, offset: Vec2, radius: f32, spacing: f32) {
        let gap = (offset.length() - radius).max(0.);
        self.startle(offset, 1. - gap / (Self::RANGE * spacing));
    }

    fn startle(&mut self, offset: Vec2, strength: f32) {
        if strength > self.alarm {
            self.alarm = strength;
            self.away = if offset == Vec2::ZERO {
                -Vec2::Y
            } else {
                -offset.normalized()
            };
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Instinct {
    remaining: u8,
    escape: Vec2,
    quiet_ticks: u8,
}

impl Instinct {
    pub fn behavior(self) -> Behavior {
        match self.remaining {
            46.. => Behavior::Fleeing,
            1.. => Behavior::Regrouping,
            0 if (42..=150).contains(&self.quiet_ticks) => Behavior::Curious,
            _ => Behavior::Cruising,
        }
    }

    /// One 60 Hz tick. The host supplies a safe cruising velocity, then
    /// applies currents, obstacle avoidance and its normal speed smoothing.
    pub fn steer(&mut self, cruise: Vec2, others: Neighbors, visitors: Visitors) -> Vec2 {
        if visitors.alarm > 0. {
            self.remaining = 75;
            self.escape = visitors.away * visitors.alarm;
            self.quiet_ticks = 0;
        } else if self.remaining > 0 {
            self.remaining -= 1;
        } else if visitors.quiet.is_some() {
            self.quiet_ticks = self.quiet_ticks.saturating_add(1);
        } else {
            self.quiet_ticks = 0;
        }
        let speed = cruise.length();
        let heading = cruise.normalized();
        let mut wanted = heading;
        let behavior = self.behavior();
        if behavior == Behavior::Fleeing {
            let fade = f32::from(self.remaining - 45) / 30.;
            let burst = self.escape * fade;
            wanted = heading * (1. - burst.length()) + burst * 1.85;
        } else if behavior == Behavior::Curious {
            // Ease into a loose ring. Let the visitor go after one look.
            let at = visitors
                .quiet
                .expect("curiosity requires a visible swimmer");
            let approach = ((at.length() - 1.45) * 0.75).clamp(-0.55, 0.8);
            wanted = heading * 0.15 + at.normalized() * approach;
        } else if others.count > 0 {
            let center = others.center / others.count as f32;
            let aligned = others.heading / others.count as f32;
            let gather = if behavior == Behavior::Regrouping {
                0.22
            } else {
                0.055
            };
            wanted += center * gather + (aligned - heading) * 0.14;
        }
        wanted += others.separation * 1.6;
        wanted.normalized() * (speed * wanted.length().min(1.85))
    }
}

/// Visor direction toward the nearby school, in the suit's local frame.
/// Watching only affects the drawing, never the suit's controls.
pub fn watch_school(offsets: impl Iterator<Item = Vec2>, angle: f32) -> Option<Vec2> {
    let toward = offsets.fold(Vec2::ZERO, |sum, delta| sum + delta.normalized());
    (toward.length_squared() > 0.01).then(|| toward.normalized().rotate_radians(-angle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flock_avoids_others_but_only_aligns_with_schoolmates() {
        let mut fish = Instinct::default();
        let swim = |fish: &mut Instinct, group| fish.steer(Vec2::X, group, Visitors::default());
        let mut group = Neighbors::default();
        group.see(Vec2::Y * 2., Vec2::Y, false);
        group.see(Vec2::Y * 8., Vec2::Y, true);
        assert_eq!(swim(&mut fish, group), Vec2::X);
        group.see(Vec2::Y * 2., Vec2::Y, true);
        assert!(swim(&mut fish, group).y > 0.);
        group.see(Vec2::Y * 0.4, Vec2::Y, false);
        assert!(swim(&mut fish, group).y < 0.);
    }

    #[test]
    fn moving_swimmer_scatters_then_fish_regroup_investigate_and_move_on() {
        let mut fish = Instinct::default();
        let mut group = Neighbors::default();
        group.see(Vec2::Y * 3., Vec2::X, true);
        let mut visitors = Visitors::default();
        visitors.swimmer(Vec2::Y * 2., 0.5, 2., 1.);
        assert!(fish.steer(Vec2::X, group, visitors).y < 0.);
        assert_eq!(fish.behavior(), Behavior::Fleeing);
        let mut quiet = Visitors::default();
        quiet.swimmer(Vec2::Y * 3., 0.5, 0., 1.);
        for _ in 0..30 {
            fish.steer(Vec2::X, group, quiet);
        }
        assert_eq!(fish.behavior(), Behavior::Regrouping);
        assert!(fish.steer(Vec2::X, group, quiet).y > 0.5);
        for _ in 0..90 {
            fish.steer(Vec2::X, group, quiet);
        }
        assert_eq!(fish.behavior(), Behavior::Curious);
        assert!(fish.steer(Vec2::X, group, quiet).y > 0.7);
        for _ in 0..200 {
            fish.steer(Vec2::X, group, quiet);
        }
        assert_eq!(fish.behavior(), Behavior::Cruising);
    }

    #[test]
    fn local_splash_interrupts_curiosity_and_has_a_bounded_aftereffect() {
        let mut fish = Instinct::default();
        let mut v = Visitors::default();
        v.swimmer(Vec2::Y * 2., 0.2, 0., 1.);
        v.splash(Vec2::X * 20., 1., 1.);
        for _ in 0..50 {
            fish.steer(Vec2::X, Neighbors::default(), v);
        }
        assert_eq!(fish.behavior(), Behavior::Curious);
        v.splash(Vec2::X, 1., 1.);
        v.splash(-Vec2::X * 3., 0., 1.);
        let escape = fish.steer(Vec2::X, Neighbors::default(), v);
        assert!(escape.x < -1. && escape.length() <= 1.85);
        assert!(
            fish.steer(Vec2::X, Neighbors::default(), Visitors::default())
                .x
                < 0.
        );
        for _ in 0..74 {
            fish.steer(Vec2::X, Neighbors::default(), Visitors::default());
        }
        assert_eq!(fish.behavior(), Behavior::Cruising);
    }
}
