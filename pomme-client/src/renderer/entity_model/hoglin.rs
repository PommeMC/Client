//! Hoglin and zoglin: `HoglinModel`/`BabyHoglinModel` meshes and
//! `HoglinModel.setupAnim`.

use glam::Vec3;

use super::{
    BakedEntityModel, PartAnim, bake_model, deformed, mirrored, part_index, rotated, vbox, vpart,
};
use crate::physics::movement::{mth_cos, mth_sin};

/// `HoglinModel.DEFAULT_HEAD_X_ROT`.
const DEFAULT_HEAD_X_ROT: f32 = 0.87266463;
/// `HoglinModel.ATTACK_HEAD_X_ROT_END`.
const ATTACK_HEAD_X_ROT_END: f32 = -0.34906584;
/// The ears' rest roll `setupAnim` swings around.
const EAR_Z_ROT: f32 = 0.6981317;

/// Vanilla `HoglinModel.createBodyLayer`, 128x64.
pub fn bake_hoglin_model() -> BakedEntityModel {
    let horn = |name: &str, x: f32, tex: (i32, i32)| {
        vpart(
            name,
            Some(2),
            Vec3::new(x, 2.0, -12.0),
            vec![vbox(tex, (-1.0, -11.0, -1.0), (2.0, 11.0, 2.0))],
        )
    };
    let leg = |name: &str, offset: Vec3, tex: (i32, i32), width: f32, height: f32| {
        let half = width / 2.0;
        vpart(
            name,
            None,
            offset,
            vec![vbox(tex, (-half, 0.0, -half), (width, height, width))],
        )
    };
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 7.0, 0.0),
            vec![vbox((1, 1), (-8.0, -7.0, -13.0), (16.0, 14.0, 26.0))],
        ),
        vpart(
            "mane",
            Some(0),
            Vec3::new(0.0, -14.0, -7.0),
            vec![deformed(
                vbox((90, 33), (0.0, 0.0, -9.0), (0.0, 10.0, 19.0)),
                0.001,
            )],
        ),
        rotated(
            vpart(
                "head",
                None,
                Vec3::new(0.0, 2.0, -12.0),
                vec![vbox((61, 1), (-7.0, -3.0, -19.0), (14.0, 6.0, 19.0))],
            ),
            Vec3::new(DEFAULT_HEAD_X_ROT, 0.0, 0.0),
        ),
        rotated(
            vpart(
                "right_ear",
                Some(2),
                Vec3::new(-6.0, -2.0, -3.0),
                vec![vbox((1, 1), (-6.0, -1.0, -2.0), (6.0, 1.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, -EAR_Z_ROT),
        ),
        rotated(
            vpart(
                "left_ear",
                Some(2),
                Vec3::new(6.0, -2.0, -3.0),
                vec![vbox((1, 6), (0.0, -1.0, -2.0), (6.0, 1.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, EAR_Z_ROT),
        ),
        horn("right_horn", -7.0, (10, 13)),
        horn("left_horn", 7.0, (1, 13)),
        leg(
            "right_front_leg",
            Vec3::new(-4.0, 10.0, -8.5),
            (66, 42),
            6.0,
            14.0,
        ),
        leg(
            "left_front_leg",
            Vec3::new(4.0, 10.0, -8.5),
            (41, 42),
            6.0,
            14.0,
        ),
        leg(
            "right_hind_leg",
            Vec3::new(-5.0, 13.0, 10.0),
            (21, 45),
            5.0,
            11.0,
        ),
        leg(
            "left_hind_leg",
            Vec3::new(5.0, 13.0, 10.0),
            (0, 45),
            5.0,
            11.0,
        ),
    ];
    bake_model(parts, 128, 64)
}

/// Vanilla `BabyHoglinModel.createBodyLayer`, 64x64.
pub fn bake_baby_hoglin_model() -> BakedEntityModel {
    let ear_rot = 0.8727;
    let leg = |name: &str, x: f32, z: f32, tex: (i32, i32)| {
        vpart(
            name,
            None,
            Vec3::new(x, 18.0, z),
            vec![vbox(tex, (-1.5, 0.0, -1.5), (3.0, 6.0, 3.0))],
        )
    };
    let parts = vec![
        rotated(
            vpart(
                "head",
                None,
                Vec3::new(0.0, 13.0, -7.0),
                vec![
                    vbox((0, 0), (-5.0, -2.2605, -10.547), (10.0, 4.0, 12.0)),
                    vbox((44, 29), (-7.0, -4.0981, -8.4879), (2.0, 5.0, 2.0)),
                    vbox((52, 29), (5.0, -4.0981, -8.4879), (2.0, 5.0, 2.0)),
                ],
            ),
            Vec3::new(0.8727, 0.0, 0.0),
        ),
        vpart(
            "body",
            None,
            Vec3::new(0.0, 24.0, 0.0),
            vec![
                deformed(vbox((0, 16), (-4.0, -14.0, -7.0), (8.0, 8.0, 14.0)), 0.02),
                deformed(vbox((24, 39), (0.0, -18.0, -8.0), (0.0, 6.0, 11.0)), 0.02),
            ],
        ),
        rotated(
            vpart(
                "right_ear",
                Some(0),
                Vec3::new(-5.0, -1.0, -1.5),
                vec![vbox((32, 5), (-5.1, -0.5, -2.0), (6.0, 1.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, -ear_rot),
        ),
        rotated(
            vpart(
                "left_ear",
                Some(0),
                Vec3::new(5.0, -1.0, -1.5),
                vec![mirrored(vbox((32, 0), (-0.9, -0.5, -2.0), (6.0, 1.0, 4.0)))],
            ),
            Vec3::new(0.0, 0.0, ear_rot),
        ),
        leg("right_hind_leg", -2.5, 4.5, (0, 47)),
        leg("left_hind_leg", 2.5, 4.5, (12, 47)),
        leg("right_front_leg", -2.5, -4.5, (0, 38)),
        leg("left_front_leg", 2.5, -4.5, (12, 38)),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `HoglinModel.setupAnim` (and `BabyHoglinModel.animateHeadbutt`).
/// `attack_ticks` is `HoglinRenderState.attackAnimationRemainingTicks`.
pub fn compute_hoglin_anim(
    model: &BakedEntityModel,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    is_baby: bool,
    attack_ticks: i32,
) -> PartAnim {
    let mut anim = PartAnim::default();
    let swing = walk_speed * mth_sin(walk_pos);
    for (name, z_rot) in [
        ("right_ear", -EAR_Z_ROT - swing),
        ("left_ear", EAR_Z_ROT + swing),
    ] {
        anim.rotation_mut(model, part_index(&model.parts, name)).z = z_rot;
    }
    let headbutt = 1.0 - (10 - 2 * attack_ticks).abs() as f32 / 10.0;
    let head = part_index(&model.parts, "head");
    let head_rot = anim.rotation_mut(model, head);
    head_rot.y = local_head_y_rot_deg.to_radians();
    head_rot.x = DEFAULT_HEAD_X_ROT + headbutt * (ATTACK_HEAD_X_ROT_END - DEFAULT_HEAD_X_ROT);
    if is_baby {
        anim.translation
            .push((head, Vec3::new(0.0, headbutt * 2.5, 0.0)));
    }
    let right = mth_cos(walk_pos) * 1.2 * walk_speed;
    let left = mth_cos(walk_pos + std::f32::consts::PI) * 1.2 * walk_speed;
    for (name, x_rot) in [
        ("right_front_leg", right),
        ("left_front_leg", left),
        ("right_hind_leg", left),
        ("left_hind_leg", right),
    ] {
        anim.rotation_mut(model, part_index(&model.parts, name)).x = x_rot;
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The headbutt peaks at 5 remaining ticks, lifting the head to
    /// `ATTACK_HEAD_X_ROT_END` (and a baby's 2.5 pixels down), and is idle
    /// at 0 and 10.
    #[test]
    fn headbutt_peaks_mid_attack() {
        for (baby, model) in [
            (false, bake_hoglin_model()),
            (true, bake_baby_hoglin_model()),
        ] {
            let at = |ticks| compute_hoglin_anim(&model, 0.0, 0.0, 0.0, baby, ticks);
            for idle in [0, 10] {
                let anim = at(idle);
                assert_eq!(anim.rotation_of(&model, "head").x, DEFAULT_HEAD_X_ROT);
                assert_eq!(anim.translation_of(&model, "head"), Vec3::ZERO);
            }
            let peak = at(5);
            assert!((peak.rotation_of(&model, "head").x - ATTACK_HEAD_X_ROT_END).abs() < 1e-6);
            let drop = if baby { 2.5 } else { 0.0 };
            assert_eq!(peak.translation_of(&model, "head").y, drop);
        }
    }
}
