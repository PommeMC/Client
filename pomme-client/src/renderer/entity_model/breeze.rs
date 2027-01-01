//! Breeze: `BreezeModel`'s body, wind and eyes meshes and its `setupAnim`.

use std::f32::consts::{FRAC_PI_3, FRAC_PI_8, PI};

use glam::Vec3;

use super::breeze_anim::{
    BREEZE_IDLE, BREEZE_INHALE, BREEZE_JUMP, BREEZE_SHOOT, BREEZE_SLIDE, BREEZE_SLIDE_BACK,
};
use super::{
    BakedEntityModel, EntityPart, KfDeltas, PartAnim, apply_kf_anim, bake_model,
    retain_exact_parts, rotated, vbox, vpart,
};

/// The parts `createBodyLayer` keeps (`retainPartsAndChildren`).
const BODY_PARTS: [&str; 6] = ["head", "eyes", "rods", "rod_1", "rod_2", "rod_3"];
/// The parts `createWindLayer` keeps.
const WIND_PARTS: [&str; 4] = ["wind_body", "wind_bottom", "wind_mid", "wind_top"];

/// Vanilla `BreezeModel.createBaseMesh`.
fn breeze_parts() -> Vec<EntityPart> {
    let rod = || vec![vbox((0, 17), (-1.0, 0.0, -3.0), (2.0, 8.0, 2.0))];
    let head = || {
        vec![
            vbox((4, 24), (-5.0, -5.0, -4.2), (10.0, 3.0, 4.0)),
            vbox((0, 0), (-4.0, -8.0, -4.0), (8.0, 8.0, 8.0)),
        ]
    };
    vec![
        vpart("body", None, Vec3::ZERO, vec![]),
        vpart("rods", Some(0), Vec3::new(0.0, 8.0, 0.0), vec![]),
        rotated(
            vpart("rod_1", Some(1), Vec3::new(2.5981, -3.0, 1.5), rod()),
            Vec3::new(-7.0 * FRAC_PI_8, -FRAC_PI_3, PI),
        ),
        rotated(
            vpart("rod_2", Some(1), Vec3::new(-2.5981, -3.0, 1.5), rod()),
            Vec3::new(-7.0 * FRAC_PI_8, FRAC_PI_3, PI),
        ),
        rotated(
            vpart("rod_3", Some(1), Vec3::new(0.0, -3.0, -3.0), rod()),
            Vec3::new(FRAC_PI_8, 0.0, 0.0),
        ),
        vpart("head", Some(0), Vec3::new(0.0, 4.0, 0.0), head()),
        vpart("eyes", Some(5), Vec3::ZERO, head()),
        vpart("wind_body", None, Vec3::ZERO, vec![]),
        vpart(
            "wind_bottom",
            Some(7),
            Vec3::new(0.0, 24.0, 0.0),
            vec![vbox((1, 83), (-2.5, -7.0, -2.5), (5.0, 7.0, 5.0))],
        ),
        vpart(
            "wind_mid",
            Some(8),
            Vec3::new(0.0, -7.0, 0.0),
            vec![
                vbox((74, 28), (-6.0, -6.0, -6.0), (12.0, 6.0, 12.0)),
                vbox((78, 32), (-4.0, -6.0, -4.0), (8.0, 6.0, 8.0)),
                vbox((49, 71), (-2.5, -6.0, -2.5), (5.0, 6.0, 5.0)),
            ],
        ),
        vpart(
            "wind_top",
            Some(9),
            Vec3::new(0.0, -6.0, 0.0),
            vec![
                vbox((0, 0), (-9.0, -8.0, -9.0), (18.0, 8.0, 18.0)),
                vbox((6, 6), (-6.0, -8.0, -6.0), (12.0, 8.0, 12.0)),
                vbox((105, 57), (-2.5, -8.0, -2.5), (5.0, 8.0, 5.0)),
            ],
        ),
    ]
}

/// Vanilla `BreezeModel.createBodyLayer`, 32x32.
pub fn bake_breeze_model() -> BakedEntityModel {
    bake_model(retain_exact_parts(breeze_parts(), &BODY_PARTS), 32, 32)
}

/// Vanilla `BreezeModel.createWindLayer`, 128x128.
pub fn bake_breeze_wind_model() -> BakedEntityModel {
    bake_model(retain_exact_parts(breeze_parts(), &WIND_PARTS), 128, 128)
}

/// Vanilla `BreezeModel.createEyesLayer`, 32x32.
pub fn bake_breeze_eyes_model() -> BakedEntityModel {
    bake_model(retain_exact_parts(breeze_parts(), &["eyes"]), 32, 32)
}

/// `BreezeRenderState`: each `AnimationState` clock in seconds since its
/// start (`None` while stopped).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BreezeAnims {
    pub idle: Option<f32>,
    pub shoot: Option<f32>,
    pub slide: Option<f32>,
    pub slide_back: Option<f32>,
    pub inhale: Option<f32>,
    pub long_jump: Option<f32>,
}

/// Vanilla `BreezeModel.setupAnim`, shared by the three meshes.
pub fn compute_breeze_anim(model: &BakedEntityModel, a: &BreezeAnims) -> PartAnim {
    let mut d = KfDeltas::new(model);
    apply_kf_anim(&BREEZE_IDLE, model, a.idle, &mut d);
    apply_kf_anim(&BREEZE_SHOOT, model, a.shoot, &mut d);
    apply_kf_anim(&BREEZE_SLIDE, model, a.slide, &mut d);
    apply_kf_anim(&BREEZE_SLIDE_BACK, model, a.slide_back, &mut d);
    apply_kf_anim(&BREEZE_INHALE, model, a.inhale, &mut d);
    apply_kf_anim(&BREEZE_JUMP, model, a.long_jump, &mut d);
    d.emit(model)
}

#[cfg(test)]
mod tests {
    use super::super::part_index;
    use super::*;

    fn drawn(model: &BakedEntityModel) -> Vec<&str> {
        model
            .parts
            .iter()
            .filter(|p| !p.cubes.is_empty())
            .map(|p| p.name.as_str())
            .collect()
    }

    /// Every mesh keeps the whole eleven-part rig and draws only its layer.
    #[test]
    fn the_meshes_share_the_rig_and_split_the_cubes() {
        let body = bake_breeze_model();
        let wind = bake_breeze_wind_model();
        let eyes = bake_breeze_eyes_model();
        for model in [&body, &wind, &eyes] {
            assert_eq!(model.parts.len(), 11);
            let parent = |name| model.parts[part_index(&model.parts, name)].parent;
            assert_eq!(parent("rods"), Some(part_index(&model.parts, "body")));
            assert_eq!(parent("eyes"), Some(part_index(&model.parts, "head")));
            assert_eq!(
                parent("wind_top"),
                Some(part_index(&model.parts, "wind_mid"))
            );
        }
        assert_eq!(drawn(&body), ["rod_1", "rod_2", "rod_3", "head", "eyes"]);
        assert_eq!(drawn(&wind), ["wind_bottom", "wind_mid", "wind_top"]);
        assert_eq!(drawn(&eyes), ["eyes"]);
    }

    /// The idle loop bobs the head 1 up at its midpoint and spins the rods.
    #[test]
    fn idle_bobs_the_head() {
        let model = bake_breeze_model();
        let anims = BreezeAnims {
            idle: Some(1.0),
            ..Default::default()
        };
        let anim = compute_breeze_anim(&model, &anims);
        let head = part_index(&model.parts, "head");
        let (_, offset) = anim
            .translation
            .iter()
            .find(|&&(i, _)| i == head)
            .copied()
            .expect("head offset");
        assert!((offset.y.abs() - 1.0).abs() < 1e-4, "{offset:?}");
    }
}
