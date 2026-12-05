//! Strider: `AdultStriderModel` (also the saddle layer's mesh) and
//! `BabyStriderModel`, with `StriderModel.setupAnim`.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::PI;

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, mirrored, part_index, rotated, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// `StriderModel.SPEED`.
const SPEED: f32 = 1.5;

/// Vanilla `AdultStriderModel.createBodyLayer`, 64x128.
pub fn bake_strider_model() -> BakedEntityModel {
    let bristle = |name: &str, tex_v: i32, offset: Vec3, z_rot: f32| {
        let right = z_rot < 0.0;
        let cube = if right {
            mirrored(vbox((16, tex_v), (-12.0, 0.0, 0.0), (12.0, 0.0, 16.0)))
        } else {
            vbox((16, tex_v), (0.0, 0.0, 0.0), (12.0, 0.0, 16.0))
        };
        rotated(
            vpart(name, Some(2), offset, vec![cube]),
            Vec3::new(0.0, 0.0, z_rot),
        )
    };
    let parts = vec![
        vpart(
            "right_leg",
            None,
            Vec3::new(-4.0, 8.0, 0.0),
            vec![vbox((0, 32), (-2.0, 0.0, -2.0), (4.0, 16.0, 4.0))],
        ),
        vpart(
            "left_leg",
            None,
            Vec3::new(4.0, 8.0, 0.0),
            vec![vbox((0, 55), (-2.0, 0.0, -2.0), (4.0, 16.0, 4.0))],
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, 1.0, 0.0),
            vec![vbox((0, 0), (-8.0, -6.0, -8.0), (16.0, 14.0, 16.0))],
        ),
        bristle(
            "right_bottom_bristle",
            65,
            Vec3::new(-8.0, 4.0, -8.0),
            -1.2217305,
        ),
        bristle(
            "right_middle_bristle",
            49,
            Vec3::new(-8.0, -1.0, -8.0),
            -1.134464,
        ),
        bristle(
            "right_top_bristle",
            33,
            Vec3::new(-8.0, -5.0, -8.0),
            -0.87266463,
        ),
        bristle(
            "left_top_bristle",
            33,
            Vec3::new(8.0, -6.0, -8.0),
            0.87266463,
        ),
        bristle(
            "left_middle_bristle",
            49,
            Vec3::new(8.0, -2.0, -8.0),
            1.134464,
        ),
        bristle(
            "left_bottom_bristle",
            65,
            Vec3::new(8.0, 3.0, -8.0),
            1.2217305,
        ),
    ];
    bake_model(parts, 64, 128)
}

/// Vanilla `BabyStriderModel.createBodyLayer`, 32x32.
pub fn bake_baby_strider_model() -> BakedEntityModel {
    let bristle = |name: &str, tex_v: i32, z: f32| {
        vpart(
            name,
            Some(0),
            Vec3::new(0.0, -4.25, z),
            vec![vbox((0, tex_v), (-3.5, -2.5, 0.0), (7.0, 3.0, 0.0))],
        )
    };
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 16.75, 0.0),
            vec![vbox((0, 0), (-3.5, -3.75, -4.0), (7.0, 7.0, 8.0))],
        ),
        vpart(
            "right_leg",
            None,
            Vec3::new(-1.5, 20.0, 0.0),
            vec![vbox((0, 24), (-1.0, 0.0, -1.0), (2.0, 4.0, 2.0))],
        ),
        vpart(
            "left_leg",
            None,
            Vec3::new(1.5, 20.0, 0.0),
            vec![vbox((8, 24), (-1.0, 0.0, -1.0), (2.0, 4.0, 2.0))],
        ),
        bristle("bristle0", 21, 2.0),
        bristle("bristle1", 18, 0.0),
        bristle("bristle2", 15, -2.0),
    ];
    bake_model(parts, 32, 32)
}

/// Vanilla `StriderModel.setupAnim` with `AdultStriderModel`'s or
/// `BabyStriderModel`'s `customAnimations`. `head_x_rot_deg` and
/// `head_y_rot_deg` are the render state's `xRot` and body-relative `yRot`.
#[allow(clippy::too_many_arguments)]
pub fn compute_strider_anim(
    model: &BakedEntityModel,
    is_baby: bool,
    head_x_rot_deg: f32,
    head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    is_ridden: bool,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let pos = walk_pos;
    let speed = walk_speed.min(0.25);
    let body = part_index(&model.parts, "body");
    let left_leg = part_index(&model.parts, "left_leg");
    let right_leg = part_index(&model.parts, "right_leg");
    let (x_rot, y_rot) = if is_ridden {
        (0.0, 0.0)
    } else {
        (head_x_rot_deg.to_radians(), head_y_rot_deg.to_radians())
    };
    let body_z = 0.1 * mth_sin(pos * SPEED) * 4.0 * speed;
    anim.rotation.push((body, Vec3::new(x_rot, y_rot, body_z)));
    anim.rotation.push((
        left_leg,
        Vec3::new(
            mth_sin(pos * SPEED * 0.5) * 2.0 * speed,
            0.0,
            0.17453292 * mth_cos(pos * SPEED * 0.5) * speed,
        ),
    ));
    anim.rotation.push((
        right_leg,
        Vec3::new(
            mth_sin(pos * SPEED * 0.5 + PI) * 2.0 * speed,
            0.0,
            0.17453292 * mth_cos(pos * SPEED * 0.5 + PI) * speed,
        ),
    ));

    // `customAnimations`: positions relative to each part's rest offset.
    let (body_y, body_bob, leg_y) = if is_baby {
        (17.25, 1.0, 20.0)
    } else {
        (2.0, 2.0, 8.0)
    };
    let rest_y = |idx: usize| model.parts[idx].offset.y;
    let body_y = body_y - body_bob * mth_cos(pos * SPEED) * 2.0 * speed;
    let left_y = leg_y + 2.0 * mth_sin(pos * SPEED * 0.5 + PI) * 2.0 * speed;
    let right_y = leg_y + 2.0 * mth_sin(pos * SPEED * 0.5) * 2.0 * speed;
    anim.translation
        .push((body, Vec3::new(0.0, body_y - rest_y(body), 0.0)));
    anim.translation
        .push((left_leg, Vec3::new(0.0, left_y - rest_y(left_leg), 0.0)));
    anim.translation
        .push((right_leg, Vec3::new(0.0, right_y - rest_y(right_leg), 0.0)));

    let bristle_flow = mth_cos(pos * SPEED + PI) * speed;
    if is_baby {
        animate_bristles(
            &mut anim,
            model,
            ["bristle2", "bristle1", "bristle0"],
            age_in_ticks,
            bristle_flow,
            |r| &mut r.x,
        );
    } else {
        for side in [
            [
                "right_top_bristle",
                "right_middle_bristle",
                "right_bottom_bristle",
            ],
            [
                "left_top_bristle",
                "left_middle_bristle",
                "left_bottom_bristle",
            ],
        ] {
            animate_bristles(&mut anim, model, side, age_in_ticks, bristle_flow, |r| {
                &mut r.z
            });
        }
    }
    anim
}

/// Vanilla `StriderModel.animateBristle`, adding to the axis `axis` picks
/// on top of each bristle's rest rotation.
fn animate_bristles(
    anim: &mut PartAnim,
    model: &BakedEntityModel,
    names: [&str; 3],
    age_in_ticks: f32,
    bristle_flow: f32,
    axis: impl Fn(&mut Vec3) -> &mut f32,
) {
    let adds = [
        bristle_flow * 0.6 + 0.1 * mth_sin(age_in_ticks * 0.4),
        bristle_flow * 1.2 + 0.1 * mth_sin(age_in_ticks * 0.2),
        bristle_flow * 1.3 + 0.05 * mth_sin(age_in_ticks * -0.4),
    ];
    for (name, add) in names.into_iter().zip(adds) {
        let idx = part_index(&model.parts, name);
        *axis(anim.rotation_mut(model, idx)) += add;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_strider_keeps_its_rest_pose_but_sways_its_bristles() {
        let model = bake_strider_model();
        let anim = compute_strider_anim(&model, false, 0.0, 0.0, 0.0, 0.0, 0.0, false);
        assert_eq!(anim.translation_of(&model, "body").y, 1.0);
        assert_eq!(anim.translation_of(&model, "left_leg").y, 0.0);
        assert_eq!(
            anim.rotation_of(&model, "left_top_bristle").z,
            0.87266463 + 0.1 * mth_sin(0.0)
        );
        let aged = compute_strider_anim(&model, false, 0.0, 0.0, 0.0, 0.0, 10.0, false);
        assert_eq!(
            aged.rotation_of(&model, "right_bottom_bristle").z,
            -1.2217305 + 0.05 * mth_sin(10.0 * -0.4)
        );
    }

    #[test]
    fn the_body_follows_the_head_unless_ridden() {
        let model = bake_baby_strider_model();
        let anim = compute_strider_anim(&model, true, 30.0, -45.0, 0.0, 0.0, 0.0, false);
        let body = anim.rotation_of(&model, "body");
        assert_eq!(
            (body.x, body.y),
            (30f32.to_radians(), (-45f32).to_radians())
        );
        assert_eq!(anim.translation_of(&model, "body").y, 0.5);
        let ridden = compute_strider_anim(&model, true, 30.0, -45.0, 0.0, 0.0, 0.0, true);
        assert_eq!(ridden.rotation_of(&model, "body"), Vec3::ZERO);
    }

    #[test]
    fn walking_caps_the_speed_at_a_quarter() {
        let model = bake_strider_model();
        let pos = 1.0;
        let anim = compute_strider_anim(&model, false, 0.0, 0.0, pos, 1.0, 0.0, false);
        let leg = anim.rotation_of(&model, "left_leg");
        assert_eq!(leg.x, mth_sin(pos * SPEED * 0.5) * 2.0 * 0.25);
        assert_eq!(
            anim.translation_of(&model, "body").y,
            2.0 - 2.0 * mth_cos(pos * SPEED) * 2.0 * 0.25 - 1.0
        );
    }
}
