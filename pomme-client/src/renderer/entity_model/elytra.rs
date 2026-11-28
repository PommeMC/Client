//! Vanilla `ElytraModel`, which `WingsLayer` draws on a wearer, and its
//! `setupAnim`.

use glam::Vec3;

use super::{
    BakedEntityModel, ModelCube, PartAnim, bake_root_scaled, deformed, rotated, vbox, vpart,
};

/// Vanilla `ElytraModel.createLayer`, 64x32, scaled by `BABY_TRANSFORMER`
/// for `ELYTRA_BABY`.
pub fn bake_elytra_model(baby: bool) -> BakedEntityModel {
    let wing = |name: &str, x: f32, cube_x: f32, z_rot: f32, mirror: bool| {
        let cube = ModelCube {
            mirror,
            ..vbox((22, 0), (cube_x, 0.0, 0.0), (10.0, 20.0, 2.0))
        };
        rotated(
            vpart(
                name,
                None,
                Vec3::new(x, 0.0, 0.0),
                vec![deformed(cube, 1.0)],
            ),
            Vec3::new(0.2617994, 0.0, z_rot),
        )
    };
    let parts = vec![
        wing("left_wing", 5.0, -10.0, -0.2617994, false),
        wing("right_wing", -5.0, 0.0, 0.2617994, true),
    ];
    let mut model = bake_root_scaled(parts, if baby { 0.5 } else { 1.0 }, 64, 32);
    // `WingsLayer`'s translate(0, 0, 0.125), outside the baby scaling.
    model.parts[0].offset.z = 2.0;
    model
}

/// Vanilla `ElytraModel.setupAnim`: the left wing at `rot`, the right one
/// mirrored, both lowered while crouching.
pub fn compute_elytra_anim(model: &BakedEntityModel, rot: Vec3, crouching: bool) -> PartAnim {
    let mut anim = PartAnim::default();
    let lowered = Vec3::new(0.0, if crouching { 3.0 } else { 0.0 }, 0.0);
    for (i, part) in model.parts.iter().enumerate() {
        let rotation = match part.name.as_str() {
            "left_wing" => rot,
            "right_wing" => Vec3::new(rot.x, -rot.y, -rot.z),
            _ => continue,
        };
        anim.rotation.push((i, rotation));
        anim.translation.push((i, lowered));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_wing_mirrors_the_left_and_both_drop_when_crouching() {
        let model = bake_elytra_model(false);
        let rot = Vec3::new(0.5, 0.1, -1.2);
        let anim = compute_elytra_anim(&model, rot, true);
        let part = |name: &str| model.parts.iter().position(|p| p.name == name).unwrap();
        let rotation = |i| anim.rotation.iter().find(|(p, _)| *p == i).unwrap().1;
        assert_eq!(rotation(part("left_wing")), rot);
        assert_eq!(rotation(part("right_wing")), Vec3::new(0.5, -0.1, 1.2));
        assert!(
            anim.translation
                .iter()
                .all(|(_, t)| *t == Vec3::new(0.0, 3.0, 0.0))
        );
        assert_eq!(model.parts[0].offset.z, 2.0);
    }
}
