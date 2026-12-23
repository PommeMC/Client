//! Arrows and the thrown trident (`ArrowModel`, `TridentModel`), llama spit
//! (`LlamaSpitModel`) and wither skulls (`SkullModel`). None of their renderers
//! flips the model (each submits it straight after its own rotations), so they
//! bake in vanilla's literal y-up space. Evoker fangs flip like a mob's.

use std::f32::consts::{FRAC_PI_4, PI};

use glam::{Mat4, Vec3};

use super::{
    BakedEntityModel, EntityPart, ModelCube, PartAnim, bake_model, bake_model_y_up, find_part,
    mirrored, rotated, vbox, vpart,
};
use crate::physics::movement::mth_sin;

/// `EvokerFangsModel.setupAnim`: how far each jaw starts open, in half
/// turns, and how far the base rises per unit of progress.
const FANGS_JAW_OPEN: f32 = 0.35;
const FANGS_RISE: f32 = 7.2;
/// The progress past which `EvokerFangsModel.setupAnim` shrinks the fangs.
const FANGS_SHRINK_FROM: f32 = 0.9;
/// `EvokerFangsModel`'s root y once shrunk away, and how far above that it
/// sits at full size.
const FANGS_ROOT_Y: f32 = 24.0;
const FANGS_ROOT_LIFT: f32 = 20.0;

/// `CubeListBuilder.addBox`'s texture scale: `part`'s V divisor scaled by
/// `v_scale`.
fn scale_part_v(model: &mut BakedEntityModel, part: usize, v_scale: f32) {
    let (start, count) = model.part_ranges[part];
    for vertex in &mut model.vertices[start as usize..(start + count) as usize] {
        vertex.tex_coords[1] = (f32::from(vertex.tex_coords[1]) / v_scale).round() as u16;
    }
}

/// Vanilla `ArrowModel.createBodyLayer`, 32x32: a fletching square and two
/// crossed shaft planes under a root `PartPose.scaled(0.9)`.
pub fn bake_arrow_model() -> BakedEntityModel {
    let cross = vbox((0, 0), (-12.0, -2.0, 0.0), (16.0, 4.0, 0.0));
    let parts = vec![
        vpart("root", None, Vec3::ZERO, vec![]),
        EntityPart {
            default_rotation: Vec3::new(FRAC_PI_4, 0.0, 0.0),
            ..vpart(
                "back",
                Some(0),
                Vec3::new(-11.0, 0.0, 0.0),
                vec![vbox((0, 0), (0.0, -2.5, -2.5), (0.0, 5.0, 5.0))],
            )
        },
        EntityPart {
            default_rotation: Vec3::new(FRAC_PI_4, 0.0, 0.0),
            ..vpart("cross_1", Some(0), Vec3::ZERO, vec![cross])
        },
        EntityPart {
            default_rotation: Vec3::new(3.0 * FRAC_PI_4, 0.0, 0.0),
            ..vpart("cross_2", Some(0), Vec3::ZERO, vec![cross])
        },
    ];
    let mut model = bake_model_y_up(parts, 32, 32);
    // The planes' `addBox(..., 1.0f, 0.8f)`.
    scale_part_v(&mut model, 2, 0.8);
    scale_part_v(&mut model, 3, 0.8);
    // `mesh.transformed(pose -> pose.scaled(0.9))` and `back`'s
    // `withScale(0.8)`.
    model.part_scales[0] = 0.9;
    model.part_scales[1] = 0.8;
    model
}

/// Vanilla `ArrowModel.setupAnim`: a landed arrow quivers about the root's
/// z for `shake` ticks.
pub fn compute_arrow_anim(model: &BakedEntityModel, shake: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    if shake > 0.0 {
        let pow = -(shake * 3.0).sin() * shake;
        anim.rotation_mut(model, 0).z += pow.to_radians();
    }
    anim
}

/// Vanilla `TridentModel.createLayer`, 32x32.
pub fn bake_trident_model() -> BakedEntityModel {
    let child = |name: &str, cube: ModelCube| vpart(name, Some(0), Vec3::ZERO, vec![cube]);
    let parts = vec![
        vpart(
            "pole",
            None,
            Vec3::ZERO,
            vec![vbox((0, 6), (-0.5, 2.0, -0.5), (1.0, 25.0, 1.0))],
        ),
        child("base", vbox((4, 0), (-1.5, 0.0, -0.5), (3.0, 2.0, 1.0))),
        child(
            "left_spike",
            vbox((4, 3), (-2.5, -3.0, -0.5), (1.0, 4.0, 1.0)),
        ),
        child(
            "middle_spike",
            vbox((0, 0), (-0.5, -4.0, -0.5), (1.0, 4.0, 1.0)),
        ),
        child(
            "right_spike",
            mirrored(vbox((4, 3), (1.5, -3.0, -0.5), (1.0, 4.0, 1.0))),
        ),
    ];
    bake_model_y_up(parts, 32, 32)
}

/// Vanilla `LlamaSpitModel.createBodyLayer`, 64x32: seven 2-texel cubes
/// round a centre one.
pub fn bake_llama_spit_model() -> BakedEntityModel {
    let cube = |x, y, z| vbox((0, 0), (x, y, z), (2.0, 2.0, 2.0));
    bake_model_y_up(
        vec![vpart(
            "main",
            None,
            Vec3::ZERO,
            vec![
                cube(-4.0, 0.0, 0.0),
                cube(0.0, -4.0, 0.0),
                cube(0.0, 0.0, -4.0),
                cube(0.0, 0.0, 0.0),
                cube(2.0, 0.0, 0.0),
                cube(0.0, 2.0, 0.0),
                cube(0.0, 0.0, 2.0),
            ],
        )],
        64,
        32,
    )
}

/// `LlamaSpitRenderer.submit`: lifted, then turned by the pitch about z
/// (the yaw is the entity matrix's).
pub fn llama_spit_body_transform(x_rot_deg: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(0.0, 0.15, 0.0))
        * Mat4::from_rotation_z(x_rot_deg.to_radians())
}

/// Vanilla `EvokerFangsModel.createBodyLayer`, 64x32, under a cubeless
/// root.
pub fn bake_evoker_fangs_model() -> BakedEntityModel {
    let jaw = || vec![vbox((40, 0), (0.0, 0.0, 0.0), (4.0, 14.0, 8.0))];
    bake_model(
        vec![
            vpart("root", None, Vec3::ZERO, vec![]),
            vpart(
                "base",
                Some(0),
                Vec3::new(-5.0, 24.0, -5.0),
                vec![vbox((0, 0), (0.0, 0.0, 0.0), (10.0, 12.0, 10.0))],
            ),
            rotated(
                vpart("upper_jaw", Some(1), Vec3::new(6.5, 0.0, 1.0), jaw()),
                Vec3::new(0.0, 0.0, 2.042_035),
            ),
            rotated(
                vpart("lower_jaw", Some(1), Vec3::new(3.5, 0.0, 9.0), jaw()),
                Vec3::new(0.0, PI, 4.241_150_4),
            ),
        ],
        64,
        32,
    )
}

/// Vanilla `EvokerFangsModel.setupAnim`: the jaws snap shut, the base rises
/// and the whole model shrinks away over the last tenth.
pub fn compute_evoker_fangs_anim(model: &BakedEntityModel, bite_progress: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    let jaw_open = (1.0 - (bite_progress * 2.0).min(1.0).powi(3)) * FANGS_JAW_OPEN * PI;
    for (name, z) in [("upper_jaw", PI - jaw_open), ("lower_jaw", PI + jaw_open)] {
        if let Some(i) = find_part(&model.parts, name) {
            anim.rotation_mut(model, i).z = z;
        }
    }
    if let Some(i) = find_part(&model.parts, "base") {
        let rise = (bite_progress + mth_sin(bite_progress * 2.7)) * FANGS_RISE;
        anim.translation.push((i, Vec3::new(0.0, -rise, 0.0)));
    }
    let pre_scale = ((1.0 - bite_progress) / (1.0 - FANGS_SHRINK_FROM)).min(1.0);
    if let Some(i) = find_part(&model.parts, "root") {
        anim.translation.push((
            i,
            Vec3::new(0.0, FANGS_ROOT_Y - FANGS_ROOT_LIFT * pre_scale, 0.0),
        ));
        anim.scale.push((i, Vec3::splat(pre_scale)));
    }
    anim
}

/// Vanilla `WitherSkullRenderer.createSkullLayer`, 64x64.
pub fn bake_wither_skull_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![vpart(
            "head",
            None,
            Vec3::ZERO,
            vec![vbox((0, 35), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0))],
        )],
        64,
        64,
    )
}

/// `WitherSkullRenderer.submit`'s `scale(-1, -1, 1)` and
/// `SkullModel.setupAnim`'s head turn, from the entity's yaw and pitch in
/// degrees.
pub fn wither_skull_body_transform(y_rot_deg: f32, x_rot_deg: f32) -> Mat4 {
    Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0))
        * Mat4::from_rotation_y(y_rot_deg.to_radians())
        * Mat4::from_rotation_x(x_rot_deg.to_radians())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shaft planes' UVs divide by 25.6, not 32: their 4-texel V span
    /// reaches 4/25.6 of the sheet.
    #[test]
    fn arrow_planes_scale_their_v() {
        let model = bake_arrow_model();
        let (start, count) = model.part_ranges[2];
        let max_v = model.vertices[start as usize..(start + count) as usize]
            .iter()
            .map(|v| f32::from(v.tex_coords[1]) / 65535.0)
            .fold(0.0, f32::max);
        assert!((max_v - 4.0 / 25.6).abs() < 1e-3, "{max_v}");
    }

    /// The jaws start open, close over the first half, and the fangs shrink
    /// to nothing at the end.
    #[test]
    fn fangs_snap_shut_and_shrink_away() {
        let model = bake_evoker_fangs_model();
        let jaw_z = |anim: &PartAnim, name| anim.rotation_of(&model, name).z;
        let start = compute_evoker_fangs_anim(&model, 0.0);
        assert!((jaw_z(&start, "upper_jaw") - 2.042_035).abs() < 1e-5);
        assert!((jaw_z(&start, "lower_jaw") - 4.241_150_4).abs() < 1e-5);
        let shut = compute_evoker_fangs_anim(&model, 0.5);
        assert!((jaw_z(&shut, "upper_jaw") - PI).abs() < 1e-5);
        assert!((jaw_z(&shut, "lower_jaw") - PI).abs() < 1e-5);
        let end = compute_evoker_fangs_anim(&model, 1.0);
        assert_eq!(end.scale, vec![(0, Vec3::ZERO)]);
        assert_eq!(start.scale, vec![(0, Vec3::ONE)]);
        assert_eq!(
            start.translation_of(&model, "root"),
            Vec3::new(0.0, 4.0, 0.0)
        );
    }

    #[test]
    fn llama_spit_cubes_match_the_model() {
        let model = bake_llama_spit_model();
        let corners: Vec<_> = model
            .vertices
            .chunks(36)
            .map(|cube| {
                cube.iter()
                    .map(|v| Vec3::from(v.position) * 16.0)
                    .reduce(Vec3::min)
                    .unwrap()
                    .to_array()
            })
            .collect();
        assert_eq!(
            corners,
            [
                [-4.0, 0.0, 0.0],
                [0.0, -4.0, 0.0],
                [0.0, 0.0, -4.0],
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [0.0, 2.0, 0.0],
                [0.0, 0.0, 2.0],
            ]
        );
    }

    #[test]
    fn llama_spit_lifts_then_pitches() {
        let tip = llama_spit_body_transform(90.0).transform_point3(Vec3::X);
        assert!(tip.abs_diff_eq(Vec3::new(0.0, 1.15, 0.0), 1e-6), "{tip}");
    }

    /// A skull faces along the entity's yaw: with none its head is turned
    /// upside down by the flip alone.
    #[test]
    fn a_skull_flips_and_turns_with_the_entity() {
        let flip = wither_skull_body_transform(0.0, 0.0);
        assert!(flip.transform_vector3(Vec3::Y).abs_diff_eq(-Vec3::Y, 1e-6));
        let turned = wither_skull_body_transform(90.0, 0.0);
        assert!(
            turned
                .transform_vector3(Vec3::Z)
                .abs_diff_eq(-Vec3::X, 1e-6)
        );
    }

    #[test]
    fn arrow_quivers_only_while_shaking() {
        let model = bake_arrow_model();
        assert!(compute_arrow_anim(&model, 0.0).rotation.is_empty());
        let anim = compute_arrow_anim(&model, 3.5);
        let expected = (-(3.5f32 * 3.0).sin() * 3.5).to_radians();
        assert_eq!(anim.rotation, vec![(0, Vec3::new(0.0, 0.0, expected))]);
    }
}
