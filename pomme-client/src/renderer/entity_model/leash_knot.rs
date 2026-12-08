//! Leash knot: `LeashKnotModel`. `LeashKnotRenderer.submit` scales by
//! (-1, -1, 1), so it bakes in vanilla's literal space like the cushion.

use glam::{Mat4, Vec3};

use super::{BakedEntityModel, bake_model_y_up, vbox, vpart};

/// Vanilla `LeashKnotModel.createBodyLayer`, 32x32.
pub fn bake_leash_knot_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![vpart(
            "knot",
            None,
            Vec3::ZERO,
            vec![vbox((0, 0), (-3.0, -8.0, -3.0), (6.0, 8.0, 6.0))],
        )],
        32,
        32,
    )
}

/// `LeashKnotRenderer.submit`'s `scale(-1, -1, 1)`, a half turn about Z.
pub fn leash_knot_body_transform() -> Mat4 {
    Mat4::from_rotation_z(std::f32::consts::PI)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The knot stands on its origin, half a block tall, and is 6 pixels wide.
    #[test]
    fn the_knot_rises_half_a_block_from_its_origin() {
        let m = leash_knot_body_transform();
        let corner = |p: Vec3| m.transform_point3(p / 16.0);
        let low = corner(Vec3::new(3.0, 0.0, 3.0));
        let high = corner(Vec3::new(-3.0, -8.0, -3.0));
        assert!(low.y.abs() < 1e-5 && (high.y - 0.5).abs() < 1e-5);
        assert!((high.x - 3.0 / 16.0).abs() < 1e-5);
    }
}
