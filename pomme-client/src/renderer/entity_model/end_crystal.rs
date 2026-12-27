//! End crystal: `EndCrystalModel` and its `setupAnim`. `EndCrystalRenderer`
//! submits it without a flip, so it bakes in vanilla's literal y-up space.

use std::f32::consts::FRAC_PI_3;

use glam::{EulerRot, Quat, Vec3};

use super::{BakedEntityModel, PartAnim, bake_model_y_up, find_part, vbox, vpart};
use crate::physics::movement::mth_sin;

/// `EndCrystalModel.SIN_45`: the glass tilts about this axis.
const TILT_AXIS: Vec3 = Vec3::new(
    std::f32::consts::FRAC_1_SQRT_2,
    0.0,
    std::f32::consts::FRAC_1_SQRT_2,
);

/// `EndCrystalRenderer.getY`: how far the glass bobs, in blocks.
pub fn end_crystal_y(age_in_ticks: f32) -> f32 {
    let bob = mth_sin(age_in_ticks * 0.2) / 2.0 + 0.5;
    (bob * bob + bob) * 0.4 - 1.4
}

/// Vanilla `EndCrystalModel.createBodyLayer`, 64x32: the outer glass, the
/// inner glass and the cube nested in it at 0.875 and 0.765625, and the
/// base.
pub fn bake_end_crystal_model() -> BakedEntityModel {
    let glass = || vec![vbox((0, 0), (-4.0, -4.0, -4.0), (8.0, 8.0, 8.0))];
    let mut model = bake_model_y_up(
        vec![
            vpart("outer_glass", None, Vec3::new(0.0, 24.0, 0.0), glass()),
            vpart("inner_glass", Some(0), Vec3::ZERO, glass()),
            vpart(
                "cube",
                Some(1),
                Vec3::ZERO,
                vec![vbox((32, 0), (-4.0, -4.0, -4.0), (8.0, 8.0, 8.0))],
            ),
            vpart(
                "base",
                None,
                Vec3::ZERO,
                vec![vbox((0, 16), (-6.0, 0.0, -6.0), (12.0, 4.0, 12.0))],
            ),
        ],
        64,
        32,
    );
    for (name, scale) in [("inner_glass", 0.875), ("cube", 0.765625)] {
        if let Some(i) = find_part(&model.parts, name) {
            model.part_scales[i] = scale;
        }
    }
    model
}

/// `ModelPart.rotateBy` from the rest pose: the rotation as the ZYX angles
/// `translateAndRotate` applies.
fn euler(rotation: Quat) -> Vec3 {
    let (z, y, x) = rotation.to_euler(EulerRot::ZYX);
    Vec3::new(x, y, z)
}

/// Vanilla `EndCrystalModel.setupAnim`: the glass bobs and the three layers
/// spin about the tilted axis, each the other way round; the base shows
/// only if `shows_bottom`.
pub fn compute_end_crystal_anim(
    model: &BakedEntityModel,
    age_in_ticks: f32,
    shows_bottom: bool,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let spin = (age_in_ticks * 3.0).to_radians();
    let tilt = Quat::from_axis_angle(TILT_AXIS, FRAC_PI_3);
    let mut pose = |name: &str, rotation: Quat| {
        if let Some(i) = find_part(&model.parts, name) {
            anim.rotation.push((i, euler(rotation)));
        }
    };
    pose("outer_glass", Quat::from_rotation_y(spin) * tilt);
    pose("inner_glass", tilt * Quat::from_rotation_y(spin));
    pose("cube", tilt * Quat::from_rotation_y(spin));
    if let Some(i) = find_part(&model.parts, "outer_glass") {
        anim.translation.push((
            i,
            Vec3::new(0.0, end_crystal_y(age_in_ticks) * 16.0 / 2.0, 0.0),
        ));
    }
    if !shows_bottom && let Some(i) = find_part(&model.parts, "base") {
        anim.scale.push((i, Vec3::ZERO));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getY` bobs between -1.4 and -0.6.
    #[test]
    fn the_glass_bobs_below_its_rest() {
        let ys: Vec<f32> = (0..32).map(|t| end_crystal_y(t as f32)).collect();
        assert!(ys.iter().all(|y| (-1.4..=-0.6).contains(y)));
        assert!(ys.iter().any(|&y| y < -1.3) && ys.iter().any(|&y| y > -0.7));
    }

    /// The euler angles rebuild the quaternion they came from.
    #[test]
    fn euler_angles_round_trip() {
        let rotation = Quat::from_rotation_y(0.7) * Quat::from_axis_angle(TILT_AXIS, FRAC_PI_3);
        let rot = euler(rotation);
        let rebuilt = Quat::from_rotation_z(rot.z)
            * Quat::from_rotation_y(rot.y)
            * Quat::from_rotation_x(rot.x);
        assert!(rebuilt.dot(rotation).abs() > 0.9999);
    }

    /// Without its bottom the base scales away.
    #[test]
    fn the_base_hides_without_its_bottom() {
        let model = bake_end_crystal_model();
        let base = find_part(&model.parts, "base").unwrap();
        let hidden = compute_end_crystal_anim(&model, 5.0, false);
        assert_eq!(hidden.scale, [(base, Vec3::ZERO)]);
        assert!(compute_end_crystal_anim(&model, 5.0, true).scale.is_empty());
    }
}
