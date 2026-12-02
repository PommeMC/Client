//! Blaze: `BlazeModel` and its `setupAnim`.

// TODO: `Blaze.aiStep`'s client-side LARGE_SMOKE particles (no client-spawned
// smoke particle yet) and its BLAZE_BURN local sound.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::PI;

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, head_rotation, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// `BlazeModel.getPartName(i)`.
const RODS: [&str; 12] = [
    "part0", "part1", "part2", "part3", "part4", "part5", "part6", "part7", "part8", "part9",
    "part10", "part11",
];

/// The twelve rods' pivots at `age_in_ticks`, three rings of four:
/// `BlazeModel.setupAnim`'s loops, which `createBodyLayer` runs at age 0.
fn rod_offsets(age_in_ticks: f32) -> [Vec3; 12] {
    let mut offsets = [Vec3::ZERO; 12];
    let mut angle = age_in_ticks * PI * -0.1;
    for (i, offset) in (0..4).zip(&mut offsets[0..4]) {
        *offset = Vec3::new(
            mth_cos(angle) * 9.0,
            -2.0 + mth_cos(((i * 2) as f32 + age_in_ticks) * 0.25),
            mth_sin(angle) * 9.0,
        );
        angle += 1.5707964;
    }
    angle = 0.7853982 + age_in_ticks * PI * 0.03;
    for (i, offset) in (4..8).zip(&mut offsets[4..8]) {
        *offset = Vec3::new(
            mth_cos(angle) * 7.0,
            2.0 + mth_cos(((i * 2) as f32 + age_in_ticks) * 0.25),
            mth_sin(angle) * 7.0,
        );
        angle += 1.5707964;
    }
    angle = 0.47123894 + age_in_ticks * PI * -0.05;
    for (i, offset) in (8..12).zip(&mut offsets[8..12]) {
        *offset = Vec3::new(
            mth_cos(angle) * 5.0,
            11.0 + mth_cos((i as f32 * 1.5 + age_in_ticks) * 0.5),
            mth_sin(angle) * 5.0,
        );
        angle += 1.5707964;
    }
    offsets
}

/// Vanilla `BlazeModel.createBodyLayer`, 64x32.
pub fn bake_blaze_model() -> BakedEntityModel {
    let mut parts = vec![vpart(
        "head",
        None,
        Vec3::ZERO,
        vec![vbox((0, 0), (-4.0, -4.0, -4.0), (8.0, 8.0, 8.0))],
    )];
    for (name, offset) in RODS.into_iter().zip(rod_offsets(0.0)) {
        parts.push(vpart(
            name,
            None,
            offset,
            vec![vbox((0, 16), (0.0, 0.0, 0.0), (2.0, 8.0, 2.0))],
        ));
    }
    bake_model(parts, 64, 32)
}

/// Vanilla `BlazeModel.setupAnim`: the rods circle and bob with age, the
/// head looks.
pub fn compute_blaze_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    age_in_ticks: f32,
) -> PartAnim {
    let mut anim = PartAnim::default();
    for (name, offset) in RODS.into_iter().zip(rod_offsets(age_in_ticks)) {
        if let Some(idx) = find_part(&model.parts, name) {
            anim.translation
                .push((idx, offset - model.parts[idx].offset));
        }
    }
    if let Some(head) = find_part(&model.parts, "head") {
        anim.rotation
            .push((head, head_rotation(head_x_rot_deg, local_head_y_rot_deg)));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `createBodyLayer`'s rest pivots, which `setupAnim` reproduces at age 0.
    #[test]
    fn the_rods_rest_in_three_rings() {
        let model = bake_blaze_model();
        let offset = |name| model.parts[find_part(&model.parts, name).unwrap()].offset;
        assert_eq!(offset("part0"), Vec3::new(9.0, -2.0 + mth_cos(0.0), 0.0));
        assert_eq!(offset("part4").y, 2.0 + mth_cos(2.0));
        assert_eq!(offset("part8").y, 11.0 + mth_cos(6.0));
        let radius = |name| {
            let o: Vec3 = offset(name);
            (o.x * o.x + o.z * o.z).sqrt()
        };
        assert!((radius("part5") - 7.0).abs() < 1e-5);
        assert!((radius("part11") - 5.0).abs() < 1e-5);
        let anim = compute_blaze_anim(&model, 0.0, 0.0, 0.0);
        assert!(anim.translation.iter().all(|&(_, t)| t == Vec3::ZERO));
    }

    #[test]
    fn the_rings_turn_with_age() {
        let model = bake_blaze_model();
        let anim = compute_blaze_anim(&model, 0.0, 0.0, 5.0);
        // The top ring turns by `5 * PI * -0.1` = -PI / 2.
        let angle = 5.0 * PI * -0.1;
        let part0 = rod_offsets(5.0)[0];
        assert_eq!(part0.x, mth_cos(angle) * 9.0);
        assert_eq!(part0.z, mth_sin(angle) * 9.0);
        assert_eq!(part0.y, -2.0 + mth_cos(5.0 * 0.25));
        assert_eq!(
            anim.translation_of(&model, "part0"),
            part0 - rod_offsets(0.0)[0]
        );
    }

    #[test]
    fn the_head_looks() {
        let model = bake_blaze_model();
        let anim = compute_blaze_anim(&model, 30.0, -45.0, 0.0);
        assert_eq!(
            anim.rotation_of(&model, "head"),
            Vec3::new(30f32.to_radians(), -45f32.to_radians(), 0.0)
        );
    }
}
