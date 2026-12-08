//! Shulker bullet: `ShulkerBulletModel` and the tumble
//! `ShulkerBulletRenderer.submit` gives it. The renderer submits the model
//! under its own `scale(-0.5, -0.5, 0.5)`, so it bakes in vanilla's literal
//! space.

use glam::{EulerRot, Mat4, Vec3};

use super::{BakedEntityModel, bake_model_y_up, find_part, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// `ShulkerBulletRenderer`'s `poseStack.scale(1.5)` for the translucent
/// glow around the core.
const GLOW_SCALE: f32 = 1.5;

/// Vanilla `ShulkerBulletModel.createBodyLayer`, 64x32: three crossed slabs.
pub fn bake_shulker_bullet_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![vpart(
            "main",
            None,
            Vec3::ZERO,
            vec![
                vbox((0, 0), (-4.0, -4.0, -1.0), (8.0, 8.0, 2.0)),
                vbox((0, 10), (-1.0, -4.0, -4.0), (2.0, 8.0, 8.0)),
                vbox((20, 0), (-4.0, -1.0, -4.0), (8.0, 2.0, 8.0)),
            ],
        )],
        64,
        32,
    )
}

/// The same model grown for the translucent layer drawn over it.
pub fn bake_shulker_bullet_glow_model() -> BakedEntityModel {
    let mut model = bake_shulker_bullet_model();
    if let Some(i) = find_part(&model.parts, "main") {
        model.part_scales[i] = GLOW_SCALE;
    }
    model
}

/// `ShulkerBulletRenderer.submit`'s pose followed by
/// `ShulkerBulletModel.setupAnim`'s turn of the main part to the entity's yaw
/// and pitch.
pub fn shulker_bullet_body_transform(age_in_ticks: f32, y_rot_deg: f32, x_rot_deg: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(0.0, 0.15, 0.0))
        * Mat4::from_rotation_y((mth_sin(age_in_ticks * 0.1) * 180.0).to_radians())
        * Mat4::from_rotation_x((mth_cos(age_in_ticks * 0.1) * 180.0).to_radians())
        * Mat4::from_rotation_z((mth_sin(age_in_ticks * 0.15) * 360.0).to_radians())
        * Mat4::from_scale(Vec3::new(-0.5, -0.5, 0.5))
        * Mat4::from_euler(
            EulerRot::ZYX,
            0.0,
            y_rot_deg.to_radians(),
            x_rot_deg.to_radians(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three slabs each span the 8-unit cube on two axes and 2 on the
    /// third.
    #[test]
    fn the_core_is_three_crossed_slabs() {
        let model = bake_shulker_bullet_model();
        let cubes = &model.parts[0].cubes;
        assert_eq!(cubes.len(), 3);
        assert_eq!(cubes[0].size, Vec3::new(8.0, 8.0, 2.0));
        assert_eq!(cubes[1].size, Vec3::new(2.0, 8.0, 8.0));
        assert_eq!(cubes[2].size, Vec3::new(8.0, 2.0, 8.0));
    }

    /// Only the glow is scaled up.
    #[test]
    fn the_glow_is_grown_by_half() {
        assert_eq!(bake_shulker_bullet_model().part_scales[0], 1.0);
        assert_eq!(bake_shulker_bullet_glow_model().part_scales[0], GLOW_SCALE);
    }

    /// At age 0 the tumble is a half turn about X, then the half-size flip,
    /// under the lift.
    #[test]
    fn the_pose_lifts_and_halves_the_model() {
        let m = shulker_bullet_body_transform(0.0, 0.0, 0.0);
        let corner = m.transform_point3(Vec3::new(1.0, 1.0, 1.0));
        assert!((corner - Vec3::new(-0.5, 0.65, -0.5)).length() < 1e-5);
    }
}
