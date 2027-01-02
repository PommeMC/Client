//! Cushion: `CushionModel`, and the turn and flip `CushionRenderer.submit`
//! gives it. The renderer has no `scale(-1, -1, 1)`, so it bakes in vanilla's
//! literal space.

use glam::{Mat4, Vec3};

use super::{BakedEntityModel, bake_model_y_up, deformed, vbox, vpart};

/// Vanilla `CushionModel.createBodyLayer`, 64x64.
pub fn bake_cushion_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![vpart(
            "cushion",
            None,
            Vec3::new(23.0, 4.0, -7.0),
            vec![deformed(
                vbox((0, 0), (-31.0, -4.0, -1.0), (16.0, 4.0, 16.0)),
                -0.005,
            )],
        )],
        64,
        64,
    )
}

/// `CushionRenderer.submit`: turned to `Direction.fromYRot(y_rot)`, flipped
/// over, and lowered a quarter block.
pub fn cushion_body_transform(y_rot_deg: f32) -> Mat4 {
    let facing = ((y_rot_deg / 90.0 + 0.5).floor() as i32 & 3) as f32 * 90.0;
    Mat4::from_rotation_y((180.0 - facing).to_radians())
        * Mat4::from_rotation_x(std::f32::consts::PI)
        * Mat4::from_translation(Vec3::new(0.0, -0.25, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cushion fills its block's footprint from its feet a quarter block
    /// up, as its hitbox does.
    #[test]
    fn the_cushion_fills_its_hitbox() {
        let m = cushion_body_transform(0.0);
        // The mesh's corners, its part offset added: x and z -8 to 8, y 0 to 4.
        let corner = |p: Vec3| m.transform_point3(p / 16.0);
        let low = corner(Vec3::new(-8.0, 4.0, -8.0));
        let high = corner(Vec3::new(8.0, 0.0, 8.0));
        assert!(low.y.abs() < 1e-5 && (high.y - 0.25).abs() < 1e-5);
        assert!((low.x.abs() - 0.5).abs() < 1e-5);
    }

    /// Yaws snap to the nearest of the four sides.
    #[test]
    fn yaw_snaps_to_a_side() {
        let a = cushion_body_transform(80.0);
        let b = cushion_body_transform(100.0);
        assert!(a.abs_diff_eq(b, 1e-6));
    }
}
