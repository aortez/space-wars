//! Three load-bearing rails. Rain passes through the open rack. A
//! board on a rail catches drops where a standing pilot needs cover.
use super::*;
use engine_rapier::spaceling::{
    joinery::TimberPeg,
    shelter::{
        build::FLOORBOARD_HALF,
        loft::{Loft, LoftSite},
    },
};

pub(super) const CLOUD: f32 = 6.8;
pub(crate) const X: f32 = -2.6;
pub(crate) const HIGH_WATER: f32 = 1.35;
pub(crate) const RAILS: [f32; 3] = [1.15, 3.15, 5.15];
pub(crate) const HALF: Vec2 = Vec2::new(0.5, 0.2);
pub(super) const STOCK: [wood::Sample; 2] = [
    wood::Sample {
        half: FLOORBOARD_HALF,
        ..wood::Sample::log(5, "Deck", 3.75)
    },
    wood::Sample {
        half: FLOORBOARD_HALF,
        ..wood::Sample::log(6, "Roof", 5.)
    },
];

fn rail(index: usize) -> ColliderId {
    ColliderId::new(PhysicsId::new(8 + index as u64), ColliderRole::PRIMARY, 0)
}

pub(super) fn insert(physics: &mut PhysicsWorld) {
    for (index, top) in RAILS.into_iter().enumerate() {
        let id = rail(index);
        assert!(physics.insert_body(
            BodyId::new(id.entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(X, top - HALF.y),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(id, HALF.x, HALF.y)]
        ));
    }
}

pub(crate) fn survey(physics: &PhysicsWorld, pilot: &SpacelingAssembly, mark: f32) -> Option<Loft> {
    let stock = Vec2::new((STOCK[0].along_surface + STOCK[1].along_surface) * 0.5, 0.);
    let site = LoftSite::survey(
        physics,
        pilot,
        stock,
        1.,
        (0..RAILS.len()).map(rail),
        |_| Some(mark),
    )?;
    let peg = |piece: wood::Sample, support| TimberPeg {
        timber: piece.timber(),
        support,
        foot: JointId::new(piece.body.entity, JointRole::PRIMARY),
    };
    // Allow for the slowest rain. Faster drops drift less before
    // they reach the pilot's boots.
    let time = |id| {
        let height = physics.motion(physics.collider_body(id)?)?.position.y + HALF.y;
        let g = -GRAVITY.y;
        Some(((SLOWEST_DROP.powi(2) + 2. * g * (CLOUD - height)).sqrt() - SLOWEST_DROP) / g)
    };
    let drift = Vec2::X * (BREEZE * (time(site.deck)? - time(site.roof)?));
    Some(Loft {
        drift,
        deck: peg(STOCK[0], site.deck),
        roof: peg(STOCK[1], site.roof),
        ground: ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, 0),
        side: site.side,
    })
}
