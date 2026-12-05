//! Vanilla `SpawnerRenderer`: the entity a mob spawner shows spinning in its
//! cage.

use glam::{Mat4, Vec3};
use pomme_registry::builtin::EntityKind;

use crate::entity::dimensions::EntityDimensions;

/// Where `submitEntityInSpawner` puts the entity in its block.
pub const ENTITY_OFFSET: glam::DVec3 = glam::DVec3::new(0.5, 0.4, 0.5);

/// `TrialSpawnerRenderer.extractSpawnerData`'s scale: the entity fits a
/// block's width however large it is.
fn scale(kind: EntityKind) -> f32 {
    let size = EntityDimensions::of(kind);
    let max_length = size.width.max(size.height);
    if max_length > 1.0 {
        0.53125 / max_length
    } else {
        0.53125
    }
}

/// The rest of `submitEntityInSpawner`'s pose after [`ENTITY_OFFSET`], as
/// the entity renderer's `body_transform`, which is applied after the turn
/// of 180 degrees the mob renderers give an entity facing 0: conjugated, so
/// the pose still comes first.
pub fn body_transform(spin_degrees: f32, kind: EntityKind) -> Mat4 {
    let facing = Mat4::from_rotation_y(180.0_f32.to_radians());
    let pose = Mat4::from_rotation_y(spin_degrees.to_radians())
        * Mat4::from_translation(Vec3::new(0.0, -0.2, 0.0))
        * Mat4::from_rotation_x((-30.0_f32).to_radians())
        * Mat4::from_scale(Vec3::splat(scale(kind)));
    facing.inverse() * pose * facing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_entities_shrink_to_a_block() {
        assert_eq!(scale(EntityKind::Pig), 0.53125);
        assert_eq!(scale(EntityKind::Zombie), 0.53125 / 1.95);
        assert_eq!(scale(EntityKind::Ghast), 0.53125 / 4.0);
    }

    #[test]
    fn the_pose_turns_the_entity_about_its_block_center() {
        let place =
            |spin, kind| Mat4::from_rotation_y(180.0_f32.to_radians()) * body_transform(spin, kind);
        let down = place(0.0, EntityKind::Pig).transform_point3(Vec3::ZERO);
        assert!(down.abs_diff_eq(Vec3::new(0.0, -0.2, 0.0), 1e-6));
        let turned = place(90.0, EntityKind::Pig).transform_point3(Vec3::ZERO);
        assert!(turned.abs_diff_eq(Vec3::new(0.0, -0.2, 0.0), 1e-6));
        let tilted = place(0.0, EntityKind::Pig).transform_vector3(Vec3::Y);
        assert!(tilted.abs_diff_eq(
            Vec3::new(0.0, 0.53125 * 30.0_f32.to_radians().cos(), -0.53125 * 0.5),
            1e-5
        ));
    }
}
