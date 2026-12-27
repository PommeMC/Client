//! Pillager, vindicator, evoker and illusioner: `IllagerModel` and its
//! `setupAnim`.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::PI;

use glam::Vec3;

use super::animation_utils::{
    ArmedAnims, Arms, animate_crossbow_charge, animate_crossbow_hold, bob_arms, swing_weapon_down,
};
use super::{
    BakedEntityModel, ModelPose, PartAnim, bake_model, deformed, find_part, mirrored, rotated,
    vbox, vpart, zombie_arms,
};
use crate::physics::movement::mth_cos;

/// Vanilla `AbstractIllager.IllagerArmPose`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IllagerArmPose {
    #[default]
    Crossed,
    Attacking,
    Spellcasting,
    BowAndArrow,
    CrossbowHold,
    CrossbowCharge,
    Celebrating,
    Neutral,
}

/// What `IllagerRenderer.extractRenderState` adds to the render state.
pub type IllagerAnims = ArmedAnims<IllagerArmPose>;

/// An `IllagerRenderState`.
pub struct IllagerState {
    pub head_x_rot_deg: f32,
    pub local_head_y_rot_deg: f32,
    pub walk_pos: f32,
    pub walk_speed: f32,
    pub age_in_ticks: f32,
    /// `swingAnimation`: 0 while no swing runs.
    pub swing_animation: f32,
    pub is_riding: bool,
    pub has_main_hand_item: bool,
    pub illager: IllagerAnims,
}

/// Vanilla `IllagerModel.createBodyLayer`, 64x64. The hat only the
/// illusioner shows is left out unless `hat`.
pub fn bake_illager_model(hat: bool) -> BakedEntityModel {
    let limb = |name: &str, uv, offset: Vec3, (x, y): (f32, f32), mirror: bool| {
        let cube = vbox(uv, (x, y, -2.0), (4.0, 12.0, 4.0));
        vpart(
            name,
            None,
            offset,
            vec![if mirror { mirrored(cube) } else { cube }],
        )
    };
    let mut parts = vec![
        vpart(
            "head",
            None,
            Vec3::ZERO,
            vec![vbox((0, 0), (-4.0, -10.0, -4.0), (8.0, 10.0, 8.0))],
        ),
        vpart(
            "nose",
            Some(0),
            Vec3::new(0.0, -2.0, 0.0),
            vec![vbox((24, 0), (-1.0, -1.0, -6.0), (2.0, 4.0, 2.0))],
        ),
        vpart(
            "body",
            None,
            Vec3::ZERO,
            vec![
                vbox((16, 20), (-4.0, 0.0, -3.0), (8.0, 12.0, 6.0)),
                deformed(vbox((0, 38), (-4.0, 0.0, -3.0), (8.0, 20.0, 6.0)), 0.5),
            ],
        ),
        rotated(
            vpart(
                "arms",
                None,
                Vec3::new(0.0, 3.0, -1.0),
                vec![
                    vbox((44, 22), (-8.0, -2.0, -2.0), (4.0, 8.0, 4.0)),
                    vbox((40, 38), (-4.0, 2.0, -2.0), (8.0, 4.0, 4.0)),
                ],
            ),
            Vec3::new(-0.75, 0.0, 0.0),
        ),
        vpart(
            "left_shoulder",
            Some(3),
            Vec3::ZERO,
            vec![mirrored(vbox((44, 22), (4.0, -2.0, -2.0), (4.0, 8.0, 4.0)))],
        ),
        limb(
            "right_leg",
            (0, 22),
            Vec3::new(-2.0, 12.0, 0.0),
            (-2.0, 0.0),
            false,
        ),
        limb(
            "left_leg",
            (0, 22),
            Vec3::new(2.0, 12.0, 0.0),
            (-2.0, 0.0),
            true,
        ),
        limb(
            "right_arm",
            (40, 46),
            Vec3::new(-5.0, 2.0, 0.0),
            (-3.0, -2.0),
            false,
        ),
        limb(
            "left_arm",
            (40, 46),
            Vec3::new(5.0, 2.0, 0.0),
            (-1.0, -2.0),
            true,
        ),
    ];
    if hat {
        parts.push(vpart(
            "hat",
            Some(0),
            Vec3::ZERO,
            vec![deformed(
                vbox((32, 0), (-4.0, -10.0, -4.0), (8.0, 12.0, 8.0)),
                0.45,
            )],
        ));
    }
    bake_model(parts, 64, 64)
}

/// Vanilla `IllagerModel.setupAnim`.
pub fn compute_illager_anim(model: &BakedEntityModel, s: &IllagerState) -> PartAnim {
    let mut m = ModelPose::new(model);
    let find = |name| find_part(&model.parts, name);
    let (
        Some(head),
        Some(crossed),
        Some(right_arm),
        Some(left_arm),
        Some(right_leg),
        Some(left_leg),
    ) = (
        find("head"),
        find("arms"),
        find("right_arm"),
        find("left_arm"),
        find("right_leg"),
        find("left_leg"),
    )
    else {
        return m.emit(model);
    };
    let arms = Arms {
        right: right_arm,
        left: left_arm,
    };
    let main_right = !s.illager.left_handed;

    m.rot[head] = Vec3::new(
        s.head_x_rot_deg * (PI / 180.0),
        s.local_head_y_rot_deg * (PI / 180.0),
        0.0,
    );
    if s.is_riding {
        m.rot[right_arm] = Vec3::new(-0.62831855, 0.0, 0.0);
        m.rot[left_arm] = Vec3::new(-0.62831855, 0.0, 0.0);
        m.rot[right_leg] = Vec3::new(-1.4137167, 0.31415927, 0.07853982);
        m.rot[left_leg] = Vec3::new(-1.4137167, -0.31415927, -0.07853982);
    } else {
        let (pos, speed) = (s.walk_pos, s.walk_speed);
        m.rot[right_arm] = Vec3::new(mth_cos(pos * 0.6662 + PI) * 2.0 * speed * 0.5, 0.0, 0.0);
        m.rot[left_arm] = Vec3::new(mth_cos(pos * 0.6662) * 2.0 * speed * 0.5, 0.0, 0.0);
        m.rot[right_leg] = Vec3::new(mth_cos(pos * 0.6662) * 1.4 * speed * 0.5, 0.0, 0.0);
        m.rot[left_leg] = Vec3::new(mth_cos(pos * 0.6662 + PI) * 1.4 * speed * 0.5, 0.0, 0.0);
    }
    // The spellcasting and celebrating poses pull both arms to the sides.
    let arms_out = |m: &mut ModelPose| {
        m.pos[right_arm].x = -5.0;
        m.pos[right_arm].z = 0.0;
        m.pos[left_arm].x = 5.0;
        m.pos[left_arm].z = 0.0;
    };
    let age = s.age_in_ticks;
    match s.illager.arm_pose {
        IllagerArmPose::Attacking if !s.has_main_hand_item => {
            [m.rot[right_arm], m.rot[left_arm]] = zombie_arms(true, true, s.swing_animation);
            bob_arms(&mut m, arms, age);
        }
        IllagerArmPose::Attacking => {
            swing_weapon_down(&mut m, arms, main_right, s.swing_animation, age);
        }
        IllagerArmPose::Spellcasting => {
            arms_out(&mut m);
            m.rot[right_arm] = Vec3::new(mth_cos(age * 0.6662) * 0.25, 0.0, 2.3561945);
            m.rot[left_arm] = Vec3::new(mth_cos(age * 0.6662) * 0.25, 0.0, -2.3561945);
        }
        IllagerArmPose::BowAndArrow => {
            let head = m.rot[head];
            m.rot[right_arm].y = -0.1 + head.y;
            m.rot[right_arm].x = -1.5707964 + head.x;
            m.rot[left_arm].x = -0.9424779 + head.x;
            m.rot[left_arm].y = head.y - 0.4;
            m.rot[left_arm].z = 1.5707964;
        }
        IllagerArmPose::CrossbowHold => animate_crossbow_hold(&mut m, arms, head, true),
        IllagerArmPose::CrossbowCharge => {
            animate_crossbow_charge(&mut m, arms, s.illager.ticks_using_item, true);
        }
        IllagerArmPose::Celebrating => {
            arms_out(&mut m);
            m.rot[right_arm] = Vec3::new(mth_cos(age * 0.6662) * 0.05, 0.0, 2.670354);
            m.rot[left_arm] = Vec3::new(mth_cos(age * 0.6662) * 0.05, 0.0, -2.3561945);
        }
        IllagerArmPose::Crossed | IllagerArmPose::Neutral => {}
    }
    let is_crossed = s.illager.arm_pose == IllagerArmPose::Crossed;
    m.visible[crossed] = is_crossed;
    m.visible[right_arm] = !is_crossed;
    m.visible[left_arm] = !is_crossed;
    m.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(arm_pose: IllagerArmPose) -> IllagerState {
        IllagerState {
            head_x_rot_deg: 0.0,
            local_head_y_rot_deg: 0.0,
            walk_pos: 0.0,
            walk_speed: 0.0,
            age_in_ticks: 0.0,
            swing_animation: 0.0,
            is_riding: false,
            has_main_hand_item: false,
            illager: IllagerAnims {
                arm_pose,
                ..Default::default()
            },
        }
    }

    fn hidden(anim: &PartAnim, model: &BakedEntityModel, name: &str) -> bool {
        let part = find_part(&model.parts, name).unwrap();
        anim.scale.contains(&(part, Vec3::ZERO))
    }

    /// Only the illusioner's mesh has the hat, which hangs off the head.
    #[test]
    fn the_hat_is_the_illusioners_alone() {
        assert!(find_part(&bake_illager_model(false).parts, "hat").is_none());
        let model = bake_illager_model(true);
        let hat = find_part(&model.parts, "hat").unwrap();
        assert_eq!(model.parts[hat].parent, find_part(&model.parts, "head"));
        let shoulder = find_part(&model.parts, "left_shoulder").unwrap();
        assert_eq!(
            model.parts[shoulder].parent,
            find_part(&model.parts, "arms")
        );
    }

    /// Crossed arms show the folded pair; any other pose the two arms.
    #[test]
    fn crossed_arms_swap_for_the_free_ones() {
        let model = bake_illager_model(false);
        let crossed = compute_illager_anim(&model, &state(IllagerArmPose::Crossed));
        assert!(hidden(&crossed, &model, "right_arm") && hidden(&crossed, &model, "left_arm"));
        assert!(!hidden(&crossed, &model, "arms"));
        let neutral = compute_illager_anim(&model, &state(IllagerArmPose::Neutral));
        assert!(hidden(&neutral, &model, "arms"));
        assert!(!hidden(&neutral, &model, "right_arm"));
    }

    /// Casting raises both arms out to the sides.
    #[test]
    fn spellcasting_raises_both_arms() {
        let model = bake_illager_model(false);
        let anim = compute_illager_anim(&model, &state(IllagerArmPose::Spellcasting));
        assert_eq!(
            anim.rotation_of(&model, "right_arm"),
            Vec3::new(0.25, 0.0, 2.3561945)
        );
        assert_eq!(anim.rotation_of(&model, "left_arm").z, -2.3561945);
        assert_eq!(anim.translation_of(&model, "right_arm"), Vec3::ZERO);
    }

    /// A crossbow is always held in the right arm, aimed along the head.
    #[test]
    fn a_crossbow_aims_with_the_head() {
        let model = bake_illager_model(false);
        let mut s = state(IllagerArmPose::CrossbowHold);
        s.head_x_rot_deg = 10.0;
        s.illager.left_handed = true;
        let anim = compute_illager_anim(&model, &s);
        let right = anim.rotation_of(&model, "right_arm");
        assert_eq!(right.y, -0.3);
        assert!((right.x - (-1.5707964 + 10f32.to_radians() + 0.1)).abs() < 1e-6);
    }

    /// An empty-handed attacker raises both arms like a zombie.
    #[test]
    fn an_empty_handed_attacker_raises_its_arms() {
        let model = bake_illager_model(false);
        let anim = compute_illager_anim(&model, &state(IllagerArmPose::Attacking));
        assert!((anim.rotation_of(&model, "right_arm").x + PI / 1.5).abs() < 0.06);
    }
}
