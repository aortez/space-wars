//! Close the gaps on the ground. The pilot stands on the middle board,
//! works on each end in turn and crosses back for the pickup.
use super::*;

pub(super) fn length(piece: LooseWood) -> f32 {
    2. * piece.half.x.max(piece.half.y)
}

pub(super) fn along(piece: LooseWood, angle: f32) -> Vec2 {
    if piece.half.x >= piece.half.y {
        Vec2::from_radians(angle)
    } else {
        Vec2::Y.rotate_radians(angle)
    }
}

impl TimberBeam {
    pub(super) fn half_span(self) -> f32 {
        self.pieces().map(length).sum::<f32>() * 0.5
    }

    // Follow the free end itself as the beam swings from the other end.
    pub(super) fn tip(self, world: &PhysicsWorld, hand: Vec2) -> Option<Vec2> {
        let piece = self.ends.map_or(self.middle, |[far, _]| far.plank);
        let pose = world.motion(piece.body)?;
        let axis = along(piece, pose.angle);
        let sign = (pose.position - hand).dot(axis).signum();
        Some(pose.position + axis * (sign * length(piece) * 0.5))
    }
}

impl ShelterSite {
    pub(super) fn roof_stage(self, world: &PhysicsWorld) -> BuildStage {
        if !self.floor_down(world) {
            CrossFloor
        } else if !self.roof.intact(world) {
            CrossStock
        } else {
            Cross
        }
    }
}

impl ShelterBuilder {
    pub(super) fn assemble_beam(
        &mut self,
        v: &SiteView,
        beam: TimberBeam,
        world: &PhysicsWorld,
        facing: f32,
        spec: SpacelingSpec,
        _dt: f32,
    ) -> Option<HandAction> {
        let [far, near] = beam.ends?;
        let mut input = HandAction::default();
        let Some(next) = beam.next_end(world) else {
            self.begin(Cross);
            return Some(input);
        };
        if world.connection(next.seam).is_some() || v.thickness >= spec.radius {
            return None;
        }
        let x = |piece: LooseWood| Some((world.motion(piece.body)?.position - v.origin).dot(v.out));
        let outer = x(near.plank)? - length(near.plank) * 0.5;
        let inner = x(far.plank)? + length(far.plank) * 0.5;
        let height = spec.half_height();
        match self.stage {
            CrossStock => return Some(self.cross(v, outer - spec.radius - 0.11, height)),
            PushStock => {
                if !v.floor() || outer > v.load.x || inner < v.load.x {
                    return None;
                }
                let closed = inner - 2. * v.half_length;
                if closed - outer > 0.002 {
                    let toe = (v.thickness * (2. * spec.radius - v.thickness)).sqrt();
                    let stop = closed - toe;
                    self.aim(v, stop, height);
                    input.walk = v.side * ((stop - v.here.x) * 1.5).clamp(0.02, 0.11);
                } else {
                    self.begin(Mount);
                }
            }
            Mount => {
                // Land one step ahead of centre. Drag on the loose
                // plank carries the boots back during the two presses.
                let lead = (v.velocity.dot(v.out) / 60.).clamp(-0.05, 0.05);
                return Some(self.cross(v, v.load.x + lead, height + v.thickness));
            }
            Splice => {
                if v.suit.support?.collider.entity != beam.middle.body.entity {
                    return None;
                }
                let end = x(next.plank)?;
                let toward = (end - v.here.x).signum() * v.side;
                if toward * facing < 0. {
                    self.aim(v, end, height + v.thickness);
                    input.walk = toward * 0.02;
                }
            }
            _ => unreachable!(),
        }
        Some(input)
    }
}
