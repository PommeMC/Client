//! Phantom: `PhantomModel`, its `setupAnim`, and `PhantomRenderer`'s size
//! scale and pitch.

use glam::{Mat4, Vec3};

use super::{
    BakedEntityModel, ModelPose, PartAnim, bake_model, find_part, mirrored, rotated, vbox, vpart,
};
use crate::physics::movement::mth_cos;

/// Vanilla `PhantomModel.createBodyLayer`, 64x64.
pub fn bake_phantom_model() -> BakedEntityModel {
    let parts = vec![
        rotated(
            vpart(
                "body",
                None,
                Vec3::ZERO,
                vec![vbox((0, 8), (-3.0, -2.0, -8.0), (5.0, 3.0, 9.0))],
            ),
            Vec3::new(-0.1, 0.0, 0.0),
        ),
        vpart(
            "tail_base",
            Some(0),
            Vec3::new(0.0, -2.0, 1.0),
            vec![vbox((3, 20), (-2.0, 0.0, 0.0), (3.0, 2.0, 6.0))],
        ),
        vpart(
            "tail_tip",
            Some(1),
            Vec3::new(0.0, 0.5, 6.0),
            vec![vbox((4, 29), (-1.0, 0.0, 0.0), (1.0, 1.0, 6.0))],
        ),
        rotated(
            vpart(
                "left_wing_base",
                Some(0),
                Vec3::new(2.0, -2.0, -8.0),
                vec![vbox((23, 12), (0.0, 0.0, 0.0), (6.0, 2.0, 9.0))],
            ),
            Vec3::new(0.0, 0.0, 0.1),
        ),
        rotated(
            vpart(
                "left_wing_tip",
                Some(3),
                Vec3::new(6.0, 0.0, 0.0),
                vec![vbox((16, 24), (0.0, 0.0, 0.0), (13.0, 1.0, 9.0))],
            ),
            Vec3::new(0.0, 0.0, 0.1),
        ),
        rotated(
            vpart(
                "right_wing_base",
                Some(0),
                Vec3::new(-3.0, -2.0, -8.0),
                vec![mirrored(vbox((23, 12), (-6.0, 0.0, 0.0), (6.0, 2.0, 9.0)))],
            ),
            Vec3::new(0.0, 0.0, -0.1),
        ),
        rotated(
            vpart(
                "right_wing_tip",
                Some(5),
                Vec3::new(-6.0, 0.0, 0.0),
                vec![mirrored(vbox(
                    (16, 24),
                    (-13.0, 0.0, 0.0),
                    (13.0, 1.0, 9.0),
                ))],
            ),
            Vec3::new(0.0, 0.0, -0.1),
        ),
        rotated(
            vpart(
                "head",
                Some(0),
                Vec3::new(0.0, 1.0, -7.0),
                vec![vbox((0, 0), (-4.0, -2.0, -5.0), (7.0, 3.0, 5.0))],
            ),
            Vec3::new(0.2, 0.0, 0.0),
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `PhantomModel.setupAnim` at `flap_time`
/// (`getUniqueFlapTickOffset` plus the age): the wings beat and the tail
/// sways at twice their rate.
pub fn compute_phantom_anim(model: &BakedEntityModel, flap_time: f32) -> PartAnim {
    let mut m = ModelPose::new(model);
    let anim = flap_time * 7.448451 * (std::f32::consts::PI / 180.0);
    let wing = mth_cos(anim) * 16.0 * (std::f32::consts::PI / 180.0);
    let tail = -(5.0 + mth_cos(anim * 2.0) * 5.0) * (std::f32::consts::PI / 180.0);
    for (name, z) in [
        ("left_wing_base", wing),
        ("left_wing_tip", wing),
        ("right_wing_base", -wing),
        ("right_wing_tip", -wing),
    ] {
        if let Some(i) = find_part(&model.parts, name) {
            m.rot[i].z = z;
        }
    }
    for name in ["tail_base", "tail_tip"] {
        if let Some(i) = find_part(&model.parts, name) {
            m.rot[i].x = tail;
        }
    }
    m.emit(model)
}

/// `PhantomRenderer.setupRotations`' pitch, then its `scale` (bigger by
/// 0.15 per size, and shifted), written ahead of the convention's flip.
pub fn phantom_body_transform(x_rot_deg: f32, size: u8) -> Mat4 {
    let scale = 1.0 + 0.15 * f32::from(size);
    Mat4::from_rotation_x(x_rot_deg.to_radians())
        * Mat4::from_scale(Vec3::splat(scale))
        * Mat4::from_translation(Vec3::new(0.0, -1.3125, 0.1875))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wings beat as mirror images and the tail sways down.
    #[test]
    fn wings_mirror_and_the_tail_sways() {
        let model = bake_phantom_model();
        let anim = compute_phantom_anim(&model, 0.0);
        let left = anim.rotation_of(&model, "left_wing_base").z;
        assert!((left - 16f32.to_radians()).abs() < 1e-5);
        assert_eq!(anim.rotation_of(&model, "right_wing_tip").z, -left);
        assert!((anim.rotation_of(&model, "tail_tip").x + 10f32.to_radians()).abs() < 1e-5);
    }

    /// Size 4 grows it by 60%; the shift scales with it.
    #[test]
    fn size_scales_the_body() {
        let m = phantom_body_transform(0.0, 4);
        let p = m.transform_point3(Vec3::ZERO);
        assert!((p - Vec3::new(0.0, -1.3125, 0.1875) * 1.6).length() < 1e-5);
    }
}
