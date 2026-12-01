//! Magma cube: `MagmaCubeModel` and its `setupAnim`.

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model, find_part, vbox, vpart};

/// `MagmaCubeModel.getSegmentName(i)`.
const SEGMENTS: [&str; 8] = [
    "cube0", "cube1", "cube2", "cube3", "cube4", "cube5", "cube6", "cube7",
];

/// Vanilla `MagmaCubeModel.createBodyLayer`, 64x64: eight one-pixel slices
/// stacked into the cube, and the inner core.
pub fn bake_magma_cube_model() -> BakedEntityModel {
    let mut parts: Vec<_> = (0..)
        .zip(SEGMENTS)
        .map(|(i, name)| {
            let (u, v) = match i {
                1..4 => (0, 9 * i),
                4.. => (32, 9 * i - 36),
                _ => (0, 0),
            };
            vpart(
                name,
                None,
                Vec3::ZERO,
                vec![vbox((u, v), (-4.0, 16.0 + i as f32, -4.0), (8.0, 1.0, 8.0))],
            )
        })
        .collect();
    parts.push(vpart(
        "inside_cube",
        None,
        Vec3::ZERO,
        vec![vbox((24, 40), (-2.0, 18.0, -2.0), (4.0, 4.0, 4.0))],
    ));
    bake_model(parts, 64, 64)
}

/// Vanilla `MagmaCubeModel.setupAnim`: while stretched in the air, the
/// slices spread apart around the middle.
pub fn compute_magma_cube_anim(model: &BakedEntityModel, squish: f32) -> PartAnim {
    let squish = squish.max(0.0);
    let mut anim = PartAnim::default();
    for (i, name) in (0..).zip(SEGMENTS) {
        if let Some(idx) = find_part(&model.parts, name) {
            let y = -((4 - i) as f32) * squish * 1.7;
            anim.translation.push((idx, Vec3::new(0.0, y, 0.0)));
        }
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slice 0 sits four slices above the middle, slice 7 three below.
    #[test]
    fn stretched_slices_spread_from_the_middle() {
        let model = bake_magma_cube_model();
        let anim = compute_magma_cube_anim(&model, 1.0);
        let y = |name| anim.translation_of(&model, name).y;
        assert_eq!(y("cube0"), -4.0 * 1.7);
        assert_eq!(y("cube4"), 0.0);
        assert_eq!(y("cube7"), 3.0 * 1.7);
        assert!(
            compute_magma_cube_anim(&model, -0.5)
                .translation
                .iter()
                .all(|(_, t)| *t == Vec3::ZERO)
        );
    }
}
