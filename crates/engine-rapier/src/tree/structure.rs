//! Mechanical properties shared by every host of a tree. Hosts choose
//! where the dirt and the tissues lie, and which bodies support them.
use crate::world::ColliderMassProperties;
use engine_core::{
    Vec2,
    plants::{Config, Role, Tissue},
};
use engine_material::{Beam, Connection, FailureMode, Material};
use std::f32::consts::FRAC_PI_2;

/// The mass a needle or cone tissue adds, per size, to the wood it grows on.
/// A segment of the thinnest wood is 0.15.
pub const NEEDLE_MASS: f32 = 0.02;
pub const CONE_MASS: f32 = 0.05;
/// Air drag on the wood, its needles and its snow, per second. On wood's own
/// damping alone, the grown tree's lowest branch would swing for 42 s before
/// it settled; with the drag, it settles in 6 s.
pub const DRAG: f32 = 1.0;
/// The mass of a root tissue per size: a cell's length of wood as wide as
/// wood of its size.
pub const ROOT_MASS: f32 = 0.15;
/// The sail a needle or cone tissue adds, per size, to the wood it grows on.
/// A cell of the thinnest wood, side on, is 0.5.
pub const NEEDLE_SAIL: f32 = 0.15;
pub const CONE_SAIL: f32 = 0.05;
/// The dirt's grip on a root, as the material of an anchor whose beam is the
/// root's own section over one cell. It is a hundredth as stiff as wood and a
/// twelfth as strong, so a root gives an eighth of a cell and then pulls out
/// of the dirt, long before it would snap, and a loaded tree rocks on its
/// roots before they let go. Dirt yields where wood snaps. An anchor's
/// springs do not damp, so that the anchors share a load by where they hold:
/// the host can damp the root plate through the soil.
pub const GRIP: Material = Material {
    name: "grip",
    density: 1.0,
    stiffness: 3.7e3,
    strength: 440.0,
    toughness: 37.0,
    damping: 0.0,
    mode: FailureMode::Ductile,
};

/// Development from a new needle or cone (0) to a mature one (2).
pub fn foliage_growth(t: &Tissue, config: &Config) -> f32 {
    let target = config.development_per_size.iter().sum::<u64>().max(1);
    let progress = t.development.iter().sum::<u64>() as f32 / target as f32;
    f32::from(t.size - 1) + progress
}

/// The cone hangs from the underside of its branch and lengthens as it ripens.
pub fn cone_radii(t: &Tissue, config: &Config) -> Vec2 {
    let length = 0.4 + 0.25 * foliage_growth(t, config);
    Vec2::new(0.12 + 0.12 * length, 0.5 * length)
}

/// Roots and wood of the same size have the same section.
fn width(size: u16) -> f32 {
    0.5 * f32::from(size).sqrt()
}

pub fn root_grip(size: u16) -> Connection {
    let side = width(size);
    Connection::new(GRIP, Beam::new(side, side, 1.0)).expect("a root's beam")
}

/// Mass and inertia about the seed for the whole plate of woody roots.
pub fn root_mass(
    at: impl Fn([i32; 2]) -> Vec2,
    rest: Vec2,
    roots: &[(&Tissue, Option<&Tissue>)],
) -> ColliderMassProperties {
    let parts: Vec<(f32, Vec2)> = roots
        .iter()
        .map(|(t, _)| (ROOT_MASS * f32::from(t.size), at(t.cell) - rest))
        .collect();
    let mass: f32 = parts.iter().map(|p| p.0).sum();
    let center = parts.iter().fold(Vec2::ZERO, |sum, p| sum + p.1 * p.0) / mass;
    let inertia = parts
        .iter()
        .map(|&(m, at)| m / 6.0 + m * (at - center).length_squared())
        .sum();
    ColliderMassProperties {
        center,
        mass,
        inertia,
    }
}

/// A wood tissue's segment as its cells and what grows on it shape it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub length: f32,
    pub width: f32,
    pub rest: (Vec2, f32),
    pub mass: ColliderMassProperties,
    pub sail: f32,
}

/// Where to saw a free segment, measured from the bare end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crosscut {
    Half,
    Quarter,
}

impl Crosscut {
    pub fn fraction(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::Quarter => 0.25,
        }
    }
}

impl Shape {
    /// Crosscut a free segment along its length. Return the bare
    /// base and the tip, still in the same tree frame. Shoots and cones
    /// grow at the tip, so all their mass and sail stay there.
    pub fn crosscut(self, cut: Crosscut) -> (Self, Self) {
        let length = self.length * cut.fraction();
        let tip_length = self.length - length;
        // Each center moves by half the length of the *other* piece.
        let to_base = -Vec2::Y * (tip_length * 0.5);
        let to_tip = Vec2::Y * (length * 0.5);
        let mass = engine_material::WOOD.density * self.width * self.width * length;
        let inertia = mass * (length * length + self.width * self.width) / 12.;
        let base = Self {
            length,
            width: self.width,
            rest: (
                self.rest.0 + to_base.rotate_radians(self.rest.1),
                self.rest.1,
            ),
            mass: ColliderMassProperties {
                center: Vec2::ZERO,
                mass,
                inertia,
            },
            sail: 0.,
        };

        // Subtract the uniform piece about the original center of mass.
        // The remainder's center need not lie inside the shortened box.
        let old = self.mass;
        let remaining = old.mass - mass;
        let center = (old.center * old.mass - to_base * mass) / remaining;
        let tip = Self {
            length: tip_length,
            rest: (
                self.rest.0 + to_tip.rotate_radians(self.rest.1),
                self.rest.1,
            ),
            mass: ColliderMassProperties {
                center: center - to_tip,
                mass: remaining,
                inertia: old.inertia
                    - inertia
                    - mass * (old.center - to_base).length_squared()
                    - remaining * (center - old.center).length_squared(),
            },
            ..self
        };
        (base, tip)
    }
}

/// A wood segment's box and inertia, including the shoots and cones on it.
/// The host places its meter cells in the resting tree's coordinate frame.
pub fn wood_shape(
    at: impl Fn([i32; 2]) -> Vec2,
    t: &Tissue,
    parent: &Tissue,
    on: &[&Tissue],
) -> Shape {
    let (from, to) = (at(parent.cell), at(t.cell));
    let axis = to - from;
    let length = axis.length();
    let width = width(t.size);
    let rest = ((from + to) * 0.5, libm::atan2f(axis.y, axis.x) - FRAC_PI_2);
    let own = engine_material::WOOD.density * width * width * length;
    let mut parts = vec![(
        own,
        Vec2::ZERO,
        own * (length * length + width * width) / 12.0,
    )];
    let mut sail = 0.0;
    for c in on {
        let (per_size, sail_per_size) = match c.role {
            Role::Shoot => (NEEDLE_MASS, NEEDLE_SAIL),
            Role::Cone => (CONE_MASS, CONE_SAIL),
            _ => continue,
        };
        let at = (at(c.cell) - rest.0).rotate_radians(-rest.1);
        parts.push((per_size * f32::from(c.size), at, 0.0));
        sail += sail_per_size * f32::from(c.size);
    }
    let mass: f32 = parts.iter().map(|p| p.0).sum();
    let center = parts.iter().fold(Vec2::ZERO, |sum, p| sum + p.1 * p.0) / mass;
    let inertia = parts
        .iter()
        .map(|&(m, at, own)| own + m * (at - center).length_squared())
        .sum();
    Shape {
        length,
        width,
        rest,
        mass: ColliderMassProperties {
            center,
            mass,
            inertia,
        },
        sail,
    }
}
