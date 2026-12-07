//! Ravager: `RavagerModel` mesh and `RavagerModel.setupAnim`.

use glam::Vec3;

use super::{
    BakedEntityModel, PartAnim, bake_model, mirrored, part_index, rotated, triangle_wave, vbox,
    vpart,
};
use crate::physics::movement::{mth_cos, mth_sin};

/// `RavagerModel.setupAnim`'s `attackTime`.
const ATTACK_DURATION: f32 = 10.0;
/// The neck's rest pose, which the attack lunge and the stun sway offset.
const NECK_REST: Vec3 = Vec3::new(0.0, -7.0, 5.5);
/// The neck's z at the start of a lunge, before its head position is added.
const NECK_LUNGE_Z: f32 = -6.5;
/// The neck's tilt while stunned.
const STUNNED_NECK_X_ROT: f32 = 0.21991149;
const HORN_X_ROT: f32 = 1.0995574;
const LEG_SWING: f32 = 0.4;

/// `RavagerRenderState`'s animation fields.
#[derive(Clone, Copy, Default)]
pub struct RavagerAnims {
    pub stunned_ticks: f32,
    pub attack_ticks: f32,
    pub roar_animation: f32,
}

/// Vanilla `RavagerModel.createBodyLayer`, 128x128.
pub fn bake_ravager_model() -> BakedEntityModel {
    let horn = |name: &str, x: f32, cube| {
        rotated(
            vpart(name, Some(1), Vec3::new(x, -14.0, -8.0), vec![cube]),
            Vec3::new(HORN_X_ROT, 0.0, 0.0),
        )
    };
    let leg = |name: &str, offset: Vec3, tex: (i32, i32), mirror: bool| {
        let cube = vbox(tex, (-4.0, 0.0, -4.0), (8.0, 37.0, 8.0));
        vpart(
            name,
            None,
            offset,
            vec![if mirror { mirrored(cube) } else { cube }],
        )
    };
    let parts = vec![
        vpart(
            "neck",
            None,
            NECK_REST,
            vec![vbox((68, 73), (-5.0, -1.0, -18.0), (10.0, 10.0, 18.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, 16.0, -17.0),
            vec![
                vbox((0, 0), (-8.0, -20.0, -14.0), (16.0, 20.0, 16.0)),
                vbox((0, 0), (-2.0, -6.0, -18.0), (4.0, 8.0, 4.0)),
            ],
        ),
        horn(
            "right_horn",
            -10.0,
            vbox((74, 55), (0.0, -14.0, -2.0), (2.0, 14.0, 4.0)),
        ),
        horn(
            "left_horn",
            8.0,
            mirrored(vbox((74, 55), (0.0, -14.0, -2.0), (2.0, 14.0, 4.0))),
        ),
        vpart(
            "mouth",
            Some(1),
            Vec3::new(0.0, -2.0, 2.0),
            vec![vbox((0, 36), (-8.0, 0.0, -16.0), (16.0, 3.0, 16.0))],
        ),
        rotated(
            vpart(
                "body",
                None,
                Vec3::new(0.0, 1.0, 2.0),
                vec![
                    vbox((0, 55), (-7.0, -10.0, -7.0), (14.0, 16.0, 20.0)),
                    vbox((0, 91), (-6.0, 6.0, -7.0), (12.0, 13.0, 18.0)),
                ],
            ),
            Vec3::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0),
        ),
        leg(
            "right_hind_leg",
            Vec3::new(-8.0, -13.0, 18.0),
            (96, 0),
            false,
        ),
        leg("left_hind_leg", Vec3::new(8.0, -13.0, 18.0), (96, 0), true),
        leg(
            "right_front_leg",
            Vec3::new(-8.0, -13.0, -5.0),
            (64, 0),
            false,
        ),
        leg("left_front_leg", Vec3::new(8.0, -13.0, -5.0), (64, 0), true),
    ];
    bake_model(parts, 128, 128)
}

/// Vanilla `RavagerModel.setupAnim`.
pub fn compute_ravager_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    anims: &RavagerAnims,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let neck = part_index(&model.parts, "neck");
    let head = part_index(&model.parts, "head");
    let mouth = part_index(&model.parts, "mouth");
    let stunned = anims.stunned_ticks > 0.0;
    let attack = anims.attack_ticks;

    let mut neck_shift = Vec3::ZERO;
    let mouth_x_rot = if attack > 0.0 {
        let scaled = (1.0 + triangle_wave(attack, ATTACK_DURATION)) * 0.5;
        let head_pos = scaled * scaled * scaled * 12.0;
        neck_shift.z = NECK_LUNGE_Z + head_pos - NECK_REST.z;
        if attack > 5.0 {
            mth_sin((-4.0 + attack) / 4.0) * std::f32::consts::PI * 0.4
        } else {
            std::f32::consts::PI / 20.0 * mth_sin(std::f32::consts::PI * attack / ATTACK_DURATION)
        }
    } else if stunned {
        neck_shift.x = ((f64::from(anims.stunned_ticks) / 40.0 * 10.0).sin() * 3.0) as f32;
        anim.rotation_mut(model, neck).x = STUNNED_NECK_X_ROT;
        std::f32::consts::PI * 0.05
    } else if anims.roar_animation > 0.0 {
        std::f32::consts::FRAC_PI_2 * mth_sin(anims.roar_animation * std::f32::consts::PI * 0.25)
    } else {
        std::f32::consts::PI * 0.01
    };
    if neck_shift != Vec3::ZERO {
        anim.translation.push((neck, neck_shift));
    }
    anim.rotation_mut(model, mouth).x = mouth_x_rot;

    let head_rot = anim.rotation_mut(model, head);
    head_rot.x = head_x_rot_deg.to_radians();
    head_rot.y = local_head_y_deg.to_radians();

    let swing = LEG_SWING * walk_speed;
    let right = mth_cos(walk_pos * 0.6662) * swing;
    let left = mth_cos(walk_pos * 0.6662 + std::f32::consts::PI) * swing;
    for (name, x_rot) in [
        ("right_hind_leg", right),
        ("left_hind_leg", left),
        ("right_front_leg", left),
        ("left_front_leg", right),
    ] {
        anim.rotation_mut(model, part_index(&model.parts, name)).x = x_rot;
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anim_with(anims: RavagerAnims) -> (BakedEntityModel, PartAnim) {
        let model = bake_ravager_model();
        let anim = compute_ravager_anim(&model, 0.0, 0.0, 0.0, 0.0, &anims);
        (model, anim)
    }

    /// The neck lunges forward over the attack: back at its rest pose when
    /// the attack starts and ends, and 12 pixels back at the midpoint.
    #[test]
    fn attack_lunges_the_neck() {
        let neck_z = |attack_ticks| {
            let (model, anim) = anim_with(RavagerAnims {
                attack_ticks,
                ..Default::default()
            });
            anim.translation_of(&model, "neck").z
        };
        assert_eq!(neck_z(10.0), 0.0);
        assert_eq!(neck_z(5.0), -12.0);
        assert_eq!(neck_z(0.0), 0.0);
    }

    /// A stun tilts the neck and opens the mouth wider; the attack wins
    /// over it.
    #[test]
    fn stun_tilts_the_neck() {
        let stunned = RavagerAnims {
            stunned_ticks: 20.0,
            ..Default::default()
        };
        let (model, anim) = anim_with(stunned);
        assert_eq!(anim.rotation_of(&model, "neck").x, STUNNED_NECK_X_ROT);
        assert!(anim.rotation_of(&model, "mouth").x > std::f32::consts::PI * 0.01);
        let (model, anim) = anim_with(RavagerAnims {
            attack_ticks: 5.0,
            ..stunned
        });
        assert_eq!(anim.rotation_of(&model, "neck").x, 0.0);
    }

    /// The roar opens the mouth to a right angle a quarter of the way
    /// through its animation.
    #[test]
    fn roar_opens_the_mouth() {
        let (model, anim) = anim_with(RavagerAnims {
            roar_animation: 2.0,
            ..Default::default()
        });
        assert!((anim.rotation_of(&model, "mouth").x - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
}
