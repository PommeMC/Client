//! Minecart: `MinecartModel.createBodyLayer`. `AbstractMinecartRenderer`
//! flips it with a bare `scale(-1, -1, 1)`, without `LivingEntityRenderer`'s
//! lift, which [`minecart_body_transform`] takes back off.

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Mat4, Vec3};

use super::{BakedEntityModel, MODEL_REBASE_Y, bake_model, rotated, vbox, vpart};

/// `MinecartModel.createBodyLayer`, 64x32.
pub fn bake_minecart_model() -> BakedEntityModel {
    let wall = |name: &str, offset: Vec3, y_rot: f32| {
        rotated(
            vpart(
                name,
                None,
                offset,
                vec![vbox((0, 0), (-8.0, -9.0, -1.0), (16.0, 8.0, 2.0))],
            ),
            Vec3::new(0.0, y_rot, 0.0),
        )
    };
    bake_model(
        vec![
            rotated(
                vpart(
                    "bottom",
                    None,
                    Vec3::new(0.0, 4.0, 0.0),
                    vec![vbox((0, 10), (-10.0, -8.0, -1.0), (20.0, 16.0, 2.0))],
                ),
                Vec3::new(FRAC_PI_2, 0.0, 0.0),
            ),
            wall("front", Vec3::new(-9.0, 4.0, 0.0), PI * 3.0 / 2.0),
            wall("back", Vec3::new(9.0, 4.0, 0.0), FRAC_PI_2),
            wall("left", Vec3::new(0.0, 4.0, -7.0), PI),
            wall("right", Vec3::new(0.0, 4.0, 7.0), 0.0),
        ],
        64,
        32,
    )
}

/// What `EntityRenderInfo::body_transform` carries for a minecart: `pose`
/// (the renderer's translations and turns) with the entity convention's lift
/// taken off.
pub fn minecart_body_transform(pose: Mat4) -> Mat4 {
    pose * Mat4::from_translation(Vec3::new(0.0, -MODEL_REBASE_Y / 16.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cart_has_its_five_boxes() {
        let model = bake_minecart_model();
        assert_eq!(model.parts.len(), 5);
        assert_eq!(model.vertices.len(), 5 * 36);
    }

    /// The lift the entity convention bakes in is taken back off.
    #[test]
    fn the_body_transform_cancels_the_lift() {
        let at = minecart_body_transform(Mat4::IDENTITY).transform_point3(Vec3::new(
            0.0,
            MODEL_REBASE_Y / 16.0,
            0.0,
        ));
        assert!(at.length() < 1e-5);
    }
}
