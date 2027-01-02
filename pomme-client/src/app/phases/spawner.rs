use glam::{DVec3, Mat4, Vec3};

use crate::entity::dimensions::EntityDimensions;

pub const ENTITY_OFFSET: DVec3 = DVec3::new(0.5, 0.4, 0.5);

const BLOCK_FIT_SCALE: f32 = 0.53125;
const TILT_DEGREES: f32 = -30.0;
const DROP: f32 = -0.2;

fn scale(size: EntityDimensions) -> f32 {
    let max_length = size.width.max(size.height);
    if max_length > 1.0 {
        BLOCK_FIT_SCALE / max_length
    } else {
        BLOCK_FIT_SCALE
    }
}

/// `submitEntityInSpawner`'s pose past [`ENTITY_OFFSET`]. The entity renderer
/// applies `body_transform` after its half turn, so the pose is conjugated by
/// that turn to come before it.
pub fn body_transform(spin_degrees: f32, size: EntityDimensions) -> Mat4 {
    let facing = Mat4::from_rotation_y(180.0_f32.to_radians());
    let pose = Mat4::from_rotation_y(spin_degrees.to_radians())
        * Mat4::from_translation(Vec3::new(0.0, DROP, 0.0))
        * Mat4::from_rotation_x(TILT_DEGREES.to_radians())
        * Mat4::from_scale(Vec3::splat(scale(size)));
    facing.inverse() * pose * facing
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::EntityKind;

    use super::*;

    fn of(kind: EntityKind) -> EntityDimensions {
        EntityDimensions::of(kind)
    }

    fn placed(spin: f32, kind: EntityKind) -> Mat4 {
        Mat4::from_rotation_y(180.0_f32.to_radians()) * body_transform(spin, of(kind))
    }

    #[test]
    fn big_entities_shrink_to_a_block() {
        assert_eq!(scale(of(EntityKind::Pig)), BLOCK_FIT_SCALE);
        assert_eq!(scale(of(EntityKind::Zombie)), BLOCK_FIT_SCALE / 1.95);
        assert_eq!(scale(of(EntityKind::Ghast)), BLOCK_FIT_SCALE / 4.0);
    }

    #[test]
    fn the_pose_turns_the_entity_about_its_block_center() {
        let drop = Vec3::new(0.0, DROP, 0.0);
        let down = placed(0.0, EntityKind::Pig).transform_point3(Vec3::ZERO);
        assert!(down.abs_diff_eq(drop, 1e-6));
        let turned = placed(90.0, EntityKind::Pig).transform_point3(Vec3::ZERO);
        assert!(turned.abs_diff_eq(drop, 1e-6));
        let tilted = placed(0.0, EntityKind::Pig).transform_vector3(Vec3::Y);
        let tilt = TILT_DEGREES.to_radians();
        let expected = Vec3::new(0.0, tilt.cos(), tilt.sin()) * BLOCK_FIT_SCALE;
        assert!(tilted.abs_diff_eq(expected, 1e-5));
    }
}
