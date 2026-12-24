//! Keep the quarry level while the two players fight on it. Follow the
//! selected tank around the rim if it leaves the excavation.
use super::*;

impl ScorchedState {
    /// Camera rotation and distance from the centre of the planet, in metres.
    pub fn moon_view(&self) -> Option<(f32, f32)> {
        let arena = self.arena()?;
        let p = self.moon_tank(self.selected).position;
        let bearing = libm::atan2f(-p.x, p.y);
        let limit = libm::atan2f(19_f32, arena.road() + 1.);
        let pan = bearing.signum() * (bearing.abs() - limit).max(0.);
        // Centre the tank at the far side so crossing +/- pi is continuous.
        let turn = self.moon_angle() + pan * std::f32::consts::PI / (std::f32::consts::PI - limit);
        let lift = (pan * 2.).min(1.) * (arena.radius() - arena.road());
        Some((turn, arena.road() + 7. + lift))
    }
    pub(super) fn view_point(&self, p: Vec2) -> Vec2 {
        if let Some((turn, offset)) = self.moon_view() {
            p.rotate_radians(-turn) - Vec2::Y * offset
        } else {
            p
        }
    }
}

pub(super) fn project(frame: &mut RenderFrame, state: &ScorchedState) {
    let Some((turn, offset)) = state.moon_view() else {
        return;
    };
    let project = |p: &mut RenderPoint| {
        *p = point(Vec2::new(p.x, p.y).rotate_radians(-turn) - Vec2::Y * offset);
    };
    for layer in &mut frame.layers {
        if layer.z < -5 {
            continue;
        }
        for shape in &mut layer.primitives {
            match shape {
                RenderPrimitive::Circle(c) => project(&mut c.center),
                RenderPrimitive::Polygon(p) => p.points.iter_mut().for_each(project),
                RenderPrimitive::Line(l) => {
                    project(&mut l.start);
                    project(&mut l.end);
                }
                RenderPrimitive::Text(t) => project(&mut t.position),
            }
        }
    }
    for hint in &mut frame.geometry_hints {
        project(&mut hint.position);
        hint.angle -= turn;
    }
    for (i, color) in TEAMS.into_iter().enumerate() {
        let at = state.physics.motion(state.tanks[i].body).unwrap().position;
        response::marker(frame, state, i, state.view_point(at), color);
    }
}

pub(super) fn sky(frame: &mut RenderFrame, turn: f32) {
    let color = RenderColor::rgb(0.49, 0.66, 0.78);
    for i in 1..=240 {
        let p = Vec2::new((i * 67 % 139) as f32 - 69., (i * 89 % 127) as f32 - 63.);
        let p = p.rotate_radians(-turn);
        frame.push_primitive(
            -25,
            RenderPrimitive::Circle(RenderCircle::filled(
                point(p),
                if i % 7 == 0 { 0.059 } else { 0.034 },
                color,
            )),
        );
    }
}
