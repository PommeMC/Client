//! Vex: `VexModel` and its `setupAnim`.

use std::f32::consts::PI;

use glam::{Mat4, Vec3};

use super::{
    BakedEntityModel, PartAnim, bake_model, deformed, find_part, head_rotation, mirrored, vbox,
    vpart,
};
use crate::physics::movement::mth_cos;

const ARM_CHARGING_X: f32 = -1.2217305;
const ARM_ITEM_X: f32 = PI * 7.0 / 6.0;
const ARM_CHARGING_Y: f32 = PI / 12.0;
const ARM_CHARGING_Z: f32 = 0.47123888;
const ARM_Z: f32 = PI / 5.0;
const BODY_X: f32 = PI / 20.0;
const WING_Y: f32 = 1.0995574;
const WING_TILT: f32 = 0.47123888;

const HAND_SCALE: f32 = 0.55;
const HAND_OFFSET: Vec3 = Vec3::new(0.046875, -0.15625, 0.078125);

/// What `VexRenderState` feeds `VexModel.setupAnim`.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct VexState {
    pub head_x_rot_deg: f32,
    pub local_head_y_rot_deg: f32,
    pub age_in_ticks: f32,
    pub is_charging: bool,
    pub item_in_right_hand: bool,
    pub item_in_left_hand: bool,
}

/// Vanilla `VexModel.createBodyLayer`, 32x32.
pub fn bake_vex_model() -> BakedEntityModel {
    let arm = |tex_v, x| deformed(vbox((23, tex_v), (x, -0.5, -1.0), (2.0, 4.0, 2.0)), -0.1);
    let wing = vbox((16, 14), (0.0, 0.0, 0.0), (0.0, 5.0, 8.0));
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, -2.5, 0.0), vec![]),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 20.0, 0.0),
            vec![vbox((0, 0), (-2.5, -5.0, -2.5), (5.0, 5.0, 5.0))],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, 20.0, 0.0),
            vec![
                vbox((0, 10), (-1.5, 0.0, -1.0), (3.0, 4.0, 2.0)),
                deformed(vbox((0, 16), (-1.5, 1.0, -1.0), (3.0, 5.0, 2.0)), -0.2),
            ],
        ),
        vpart(
            "right_arm",
            Some(2),
            Vec3::new(-1.75, 0.25, 0.0),
            vec![arm(0, -1.25)],
        ),
        vpart(
            "left_arm",
            Some(2),
            Vec3::new(1.75, 0.25, 0.0),
            vec![arm(6, -0.75)],
        ),
        vpart(
            "left_wing",
            Some(2),
            Vec3::new(0.5, 1.0, 1.0),
            vec![mirrored(wing)],
        ),
        vpart("right_wing", Some(2), Vec3::new(-0.5, 1.0, 1.0), vec![wing]),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `VexModel.setupAnim` and `setArmsCharging`.
pub fn compute_vex_anim(model: &BakedEntityModel, state: &VexState) -> PartAnim {
    let bob = mth_cos((state.age_in_ticks * 5.5).to_radians()) * 0.1;
    let any_item = state.item_in_right_hand || state.item_in_left_hand;
    let arm = |side: f32, holds_item: bool| {
        let right = if state.is_charging && (holds_item || !any_item) {
            let x = if any_item { ARM_ITEM_X } else { ARM_CHARGING_X };
            Vec3::new(x, ARM_CHARGING_Y, -ARM_CHARGING_Z - bob)
        } else {
            Vec3::new(0.0, 0.0, ARM_Z + bob)
        };
        right * Vec3::new(1.0, side, side)
    };
    let body_x = if state.is_charging { 0.0 } else { BODY_X };
    let left_wing_y =
        WING_Y + mth_cos((state.age_in_ticks * 45.836624).to_radians()) * 16.2f32.to_radians();
    let mut anim = PartAnim::default();
    for (name, rotation) in [
        (
            "head",
            head_rotation(state.head_x_rot_deg, state.local_head_y_rot_deg),
        ),
        ("body", Vec3::new(body_x, 0.0, 0.0)),
        ("right_arm", arm(1.0, state.item_in_right_hand)),
        ("left_arm", arm(-1.0, state.item_in_left_hand)),
        ("left_wing", Vec3::new(WING_TILT, left_wing_y, -WING_TILT)),
        ("right_wing", Vec3::new(WING_TILT, -left_wing_y, WING_TILT)),
    ] {
        if let Some(part) = find_part(&model.parts, name) {
            anim.rotation.push((part, rotation));
        }
    }
    anim
}

/// `VexModel.translateToHand` after the arm's own transform.
pub fn vex_hand_transform(right_arm: bool) -> Mat4 {
    let side = if right_arm { 1.0 } else { -1.0 };
    Mat4::from_scale(Vec3::splat(HAND_SCALE))
        * Mat4::from_translation(HAND_OFFSET * Vec3::new(side, 1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_vex_leans_with_its_arms_out() {
        let model = bake_vex_model();
        let anim = compute_vex_anim(&model, &VexState::default());
        assert!((anim.rotation_of(&model, "body").x - PI / 20.0).abs() < 1e-6);
        let right = anim.rotation_of(&model, "right_arm");
        let left = anim.rotation_of(&model, "left_arm");
        assert!((right.z - (PI / 5.0 + 0.1)).abs() < 1e-6);
        assert_eq!(left.z, -right.z);
        assert_eq!((right.x, right.y), (0.0, 0.0));
    }

    #[test]
    fn a_charging_vex_raises_empty_arms() {
        let model = bake_vex_model();
        let anim = compute_vex_anim(
            &model,
            &VexState {
                is_charging: true,
                ..Default::default()
            },
        );
        assert_eq!(anim.rotation_of(&model, "body").x, 0.0);
        let right = anim.rotation_of(&model, "right_arm");
        let left = anim.rotation_of(&model, "left_arm");
        assert_eq!(right.x, ARM_CHARGING_X);
        assert!((right.y - PI / 12.0).abs() < 1e-6);
        assert!((right.z - (-ARM_CHARGING_Z - 0.1)).abs() < 1e-6);
        assert_eq!(left.x, ARM_CHARGING_X);
        assert!((left.y + PI / 12.0).abs() < 1e-6);
        assert!((left.z - (ARM_CHARGING_Z + 0.1)).abs() < 1e-6);
    }

    #[test]
    fn a_charging_vex_raises_only_the_arm_holding_an_item() {
        let model = bake_vex_model();
        let anim = compute_vex_anim(
            &model,
            &VexState {
                is_charging: true,
                item_in_right_hand: true,
                ..Default::default()
            },
        );
        assert_eq!(anim.rotation_of(&model, "right_arm").x, ARM_ITEM_X);
        let left = anim.rotation_of(&model, "left_arm");
        assert_eq!((left.x, left.y), (0.0, 0.0));
        assert!(left.z < 0.0);
    }

    #[test]
    fn the_wings_flap_in_opposite_directions() {
        let model = bake_vex_model();
        let anim = compute_vex_anim(&model, &VexState::default());
        let left = anim.rotation_of(&model, "left_wing");
        let right = anim.rotation_of(&model, "right_wing");
        assert!((left.y - (WING_Y + 16.2f32.to_radians())).abs() < 1e-5);
        assert_eq!(right.y, -left.y);
        assert_eq!((left.x, left.z), (WING_TILT, -WING_TILT));
        assert_eq!((right.x, right.z), (WING_TILT, WING_TILT));
    }

    #[test]
    fn the_hand_offset_mirrors_in_x() {
        let origin = |right| vex_hand_transform(right).transform_point3(Vec3::ZERO);
        let (right, left) = (origin(true), origin(false));
        assert_eq!(right.x, -left.x);
        assert_eq!((right.y, right.z), (left.y, left.z));
        assert!((right.y - -0.15625 * HAND_SCALE).abs() < 1e-6);
    }
}
