//! Endermite: `EndermiteModel` and its `setupAnim`.

use std::f32::consts::PI;

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// `EndermiteModel.BODY_SIZES`: each segment's width, height and depth.
const BODY_SIZES: [[f32; 3]; 4] = [
    [4.0, 3.0, 2.0],
    [6.0, 4.0, 5.0],
    [3.0, 3.0, 1.0],
    [1.0, 2.0, 1.0],
];

/// `EndermiteModel.BODY_TEXS`.
const BODY_TEXS: [(i32, i32); 4] = [(0, 0), (0, 5), (0, 14), (0, 18)];

/// `EndermiteModel.createSegmentName(i)`.
fn segment_name(i: usize) -> String {
    format!("segment{i}")
}

/// Vanilla `EndermiteModel.createBodyLayer`, 64x32: four segments head to
/// tail, each sitting on the ground.
pub fn bake_endermite_model() -> BakedEntityModel {
    let mut parts = Vec::with_capacity(BODY_SIZES.len());
    let mut placement = -3.5;
    for (i, [w, h, d]) in BODY_SIZES.into_iter().enumerate() {
        parts.push(vpart(
            &segment_name(i),
            None,
            Vec3::new(0.0, 24.0 - h, placement),
            vec![vbox(BODY_TEXS[i], (w * -0.5, 0.0, d * -0.5), (w, h, d))],
        ));
        if let Some(next) = BODY_SIZES.get(i + 1) {
            placement += (d + next[2]) * 0.5;
        }
    }
    bake_model(parts, 64, 32)
}

/// Vanilla `EndermiteModel.setupAnim`: each segment swings and slides
/// sideways, further from segment 2.
pub fn compute_endermite_anim(model: &BakedEntityModel, age_in_ticks: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    for i in 0..BODY_SIZES.len() {
        let Some(part) = find_part(&model.parts, &segment_name(i)) else {
            continue;
        };
        let phase = age_in_ticks * 0.9 + i as f32 * 0.15 * PI;
        let from_middle = (i as f32 - 2.0).abs();
        anim.rotation.push((
            part,
            Vec3::new(0.0, mth_cos(phase) * PI * 0.01 * (1.0 + from_middle), 0.0),
        ));
        anim.translation.push((
            part,
            Vec3::new(mth_sin(phase) * PI * 0.1 * from_middle, 0.0, 0.0),
        ));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `createBodyLayer`'s z placement: each segment sits half its depth
    /// plus half the next one's behind the last, from -3.5.
    #[test]
    fn segments_line_up_head_to_tail() {
        let model = bake_endermite_model();
        let z = |name: &str| model.parts[find_part(&model.parts, name).unwrap()].offset.z;
        assert_eq!(z("segment0"), -3.5);
        assert_eq!(z("segment1"), 0.0);
        assert_eq!(z("segment2"), 3.0);
        assert_eq!(z("segment3"), 4.0);
    }

    /// Segments rest on the ground, so their tops sit at `24 - height`.
    #[test]
    fn segments_rest_on_the_ground() {
        let model = bake_endermite_model();
        let y = |name: &str| model.parts[find_part(&model.parts, name).unwrap()].offset.y;
        assert_eq!(y("segment0"), 21.0);
        assert_eq!(y("segment1"), 20.0);
        assert_eq!(y("segment3"), 22.0);
    }

    /// Segment 2 never slides; the others swing with `setupAnim`'s formulas.
    #[test]
    fn the_middle_holds_still() {
        let model = bake_endermite_model();
        let anim = compute_endermite_anim(&model, 0.0);
        assert_eq!(anim.translation_of(&model, "segment2").x, 0.0);
        // At age 0 segment 0: yRot = cos(0) * PI * 0.01 * 3, x = sin(0) * .. = 0.
        assert!((anim.rotation_of(&model, "segment0").y - PI * 0.03).abs() < 1e-6);
        assert_eq!(anim.translation_of(&model, "segment0").x, 0.0);
    }
}
