//! Tadpole: `TadpoleModel` and its `setupAnim`.

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, vbox, vpart};
use crate::physics::movement::mth_sin;

/// Vanilla `TadpoleModel.createBodyLayer`, 16x16.
pub fn bake_tadpole_model() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 22.0, -3.0),
            vec![vbox((0, 0), (-1.5, -1.0, 0.0), (3.0, 2.0, 3.0))],
        ),
        vpart(
            "tail",
            None,
            Vec3::new(0.0, 22.0, 0.0),
            vec![vbox((0, 0), (0.0, -1.0, 0.0), (0.0, 2.0, 7.0))],
        ),
    ];
    bake_model(parts, 16, 16)
}

/// Vanilla `TadpoleModel.setupAnim`: the tail wags wider out of water.
pub fn compute_tadpole_anim(
    model: &BakedEntityModel,
    age_in_ticks: f32,
    is_in_water: bool,
) -> PartAnim {
    let amplitude = if is_in_water { 1.0 } else { 1.5 };
    let mut anim = PartAnim::default();
    if let Some(tail) = find_part(&model.parts, "tail") {
        anim.rotation.push((
            tail,
            Vec3::new(0.0, -amplitude * 0.25 * mth_sin(0.3 * age_in_ticks), 0.0),
        ));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_wags_wider_out_of_water() {
        let model = bake_tadpole_model();
        let wet = compute_tadpole_anim(&model, 5.0, true).rotation_of(&model, "tail");
        let dry = compute_tadpole_anim(&model, 5.0, false).rotation_of(&model, "tail");
        assert!((dry.y - wet.y * 1.5).abs() < 1e-6);
        assert_eq!(
            compute_tadpole_anim(&model, 0.0, true)
                .rotation_of(&model, "tail")
                .y,
            0.0
        );
    }

    /// The body sits three pixels ahead of the tail's pivot.
    #[test]
    fn the_body_sits_ahead_of_the_tail() {
        let model = bake_tadpole_model();
        let z = |name| model.parts[find_part(&model.parts, name).unwrap()].offset.z;
        assert_eq!((z("body"), z("tail")), (-3.0, 0.0));
    }
}
