//! Silverfish: `SilverfishModel` and its `setupAnim`.

use std::f32::consts::PI;

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// `SilverfishModel.BODY_SIZES`: each segment's width, height and depth.
const BODY_SIZES: [[f32; 3]; 7] = [
    [3.0, 2.0, 2.0],
    [4.0, 3.0, 2.0],
    [6.0, 4.0, 3.0],
    [3.0, 3.0, 3.0],
    [2.0, 2.0, 3.0],
    [2.0, 1.0, 2.0],
    [1.0, 1.0, 2.0],
];

/// `SilverfishModel.BODY_TEXS`.
const BODY_TEXS: [(i32, i32); 7] = [(0, 0), (0, 4), (0, 9), (0, 16), (0, 22), (11, 0), (13, 4)];

/// A fur layer of `createBodyLayer`, over a segment whose turn
/// `setupAnim` copies to it.
struct Layer {
    tex: (i32, i32),
    y: f32,
    width: f32,
    height: f32,
    segment: usize,
    /// The segment whose depth centres the box; it takes `depth_of`'s.
    centred_on: usize,
    depth_of: usize,
    /// Whether it also copies the segment's sideways slide.
    slides: bool,
}

/// `createBodyLayer`'s `layer0` to `layer2`. Vanilla centres `layer2` on
/// segment 4's depth but gives it segment 1's, and `setupAnim` leaves
/// `layer0`'s slide alone.
const LAYERS: [Layer; 3] = [
    Layer {
        tex: (20, 0),
        y: 16.0,
        width: 10.0,
        height: 8.0,
        segment: 2,
        centred_on: 2,
        depth_of: 2,
        slides: false,
    },
    Layer {
        tex: (20, 11),
        y: 20.0,
        width: 6.0,
        height: 4.0,
        segment: 4,
        centred_on: 4,
        depth_of: 4,
        slides: true,
    },
    Layer {
        tex: (20, 18),
        y: 19.0,
        width: 6.0,
        height: 5.0,
        segment: 1,
        centred_on: 4,
        depth_of: 1,
        slides: true,
    },
];

/// `SilverfishModel.getSegmentName(i)`.
fn segment_name(i: usize) -> String {
    format!("segment{i}")
}

/// Vanilla `SilverfishModel.createBodyLayer`, 64x32: seven segments head to
/// tail, and the three fur layers over segments 2, 4 and 1.
pub fn bake_silverfish_model() -> BakedEntityModel {
    let mut parts = Vec::with_capacity(10);
    let mut z_placement = [0.0; 7];
    let mut placement = -3.5;
    for (i, [w, h, d]) in BODY_SIZES.into_iter().enumerate() {
        parts.push(vpart(
            &segment_name(i),
            None,
            Vec3::new(0.0, 24.0 - h, placement),
            vec![vbox(BODY_TEXS[i], (w * -0.5, 0.0, d * -0.5), (w, h, d))],
        ));
        z_placement[i] = placement;
        if let Some(next) = BODY_SIZES.get(i + 1) {
            placement += (d + next[2]) * 0.5;
        }
    }
    for (i, layer) in LAYERS.iter().enumerate() {
        let depth = BODY_SIZES[layer.depth_of][2];
        parts.push(vpart(
            &format!("layer{i}"),
            None,
            Vec3::new(0.0, layer.y, z_placement[layer.segment]),
            vec![vbox(
                layer.tex,
                (
                    layer.width * -0.5,
                    0.0,
                    BODY_SIZES[layer.centred_on][2] * -0.5,
                ),
                (layer.width, layer.height, depth),
            )],
        ));
    }
    bake_model(parts, 64, 32)
}

/// Vanilla `SilverfishModel.setupAnim`: each segment swings and slides
/// sideways, further from segment 2, and the fur layers follow theirs.
pub fn compute_silverfish_anim(model: &BakedEntityModel, age_in_ticks: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    let mut segments = [(0.0, 0.0); 7];
    for (i, segment) in segments.iter_mut().enumerate() {
        let phase = age_in_ticks * 0.9 + i as f32 * 0.15 * PI;
        let from_middle = (i as f32 - 2.0).abs();
        *segment = (
            mth_cos(phase) * PI * 0.05 * (1.0 + from_middle),
            mth_sin(phase) * PI * 0.2 * from_middle,
        );
    }
    let mut pose = |name: &str, (y_rot, x): (f32, f32)| {
        if let Some(i) = find_part(&model.parts, name) {
            anim.rotation.push((i, Vec3::new(0.0, y_rot, 0.0)));
            anim.translation.push((i, Vec3::new(x, 0.0, 0.0)));
        }
    };
    for (i, &segment) in segments.iter().enumerate() {
        pose(&segment_name(i), segment);
    }
    for (i, layer) in LAYERS.iter().enumerate() {
        let (y_rot, x) = segments[layer.segment];
        pose(
            &format!("layer{i}"),
            (y_rot, if layer.slides { x } else { 0.0 }),
        );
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
        let model = bake_silverfish_model();
        let z = |name: &str| model.parts[find_part(&model.parts, name).unwrap()].offset.z;
        assert_eq!(z("segment0"), -3.5);
        assert_eq!(z("segment1"), -1.5);
        assert_eq!(z("segment2"), 1.0);
        assert_eq!(z("segment6"), 11.5);
        assert_eq!(z("layer2"), z("segment1"));
    }

    /// Segment 2 never slides, and the fur layers move with their segments.
    #[test]
    fn the_middle_holds_still_and_the_layers_follow() {
        let model = bake_silverfish_model();
        let anim = compute_silverfish_anim(&model, 7.0);
        assert_eq!(anim.translation_of(&model, "segment2").x, 0.0);
        assert_eq!(
            anim.rotation_of(&model, "layer1"),
            anim.rotation_of(&model, "segment4")
        );
        assert_eq!(
            anim.translation_of(&model, "layer2"),
            anim.translation_of(&model, "segment1")
        );
        assert_eq!(anim.translation_of(&model, "layer0").x, 0.0);
    }
}
