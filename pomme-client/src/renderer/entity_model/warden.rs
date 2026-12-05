//! Warden: `WardenModel`, its layer meshes and `setupAnim`, and the
//! `WardenRenderer` emissive layers' textures and alphas.

use std::f32::consts::PI;

use glam::Vec3;

use super::warden_anim::*;
use super::{
    BakedEntityModel, EntityPart, KfDeltas, ModelPose, PartAnim, apply_kf_anim, bake_model,
    mirrored, part_index, retain_exact_parts, vbox, vpart,
};
use crate::physics::movement::{mth_cos, mth_sin};

/// `DEFAULT_ARM_X_Y`.
const DEFAULT_ARM_X_Y: f32 = 13.0;
/// `DEFAULT_ARM_Z`.
const DEFAULT_ARM_Z: f32 = 1.0;

/// Vanilla `WardenModel.createBodyLayer`'s parts, 128x128.
fn warden_parts() -> Vec<EntityPart> {
    vec![
        vpart("bone", None, Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -21.0, 0.0),
            vec![vbox((0, 0), (-9.0, -13.0, -4.0), (18.0, 21.0, 11.0))],
        ),
        vpart(
            "right_ribcage",
            Some(1),
            Vec3::new(-7.0, -2.0, -4.0),
            vec![vbox((90, 11), (-2.0, -11.0, -0.1), (9.0, 21.0, 0.0))],
        ),
        vpart(
            "left_ribcage",
            Some(1),
            Vec3::new(7.0, -2.0, -4.0),
            vec![mirrored(vbox(
                (90, 11),
                (-7.0, -11.0, -0.1),
                (9.0, 21.0, 0.0),
            ))],
        ),
        vpart(
            "head",
            Some(1),
            Vec3::new(0.0, -13.0, 0.0),
            vec![vbox((0, 32), (-8.0, -16.0, -5.0), (16.0, 16.0, 10.0))],
        ),
        vpart(
            "right_tendril",
            Some(4),
            Vec3::new(-8.0, -12.0, 0.0),
            vec![vbox((52, 32), (-16.0, -13.0, 0.0), (16.0, 16.0, 0.0))],
        ),
        vpart(
            "left_tendril",
            Some(4),
            Vec3::new(8.0, -12.0, 0.0),
            vec![vbox((58, 0), (0.0, -13.0, 0.0), (16.0, 16.0, 0.0))],
        ),
        vpart(
            "right_arm",
            Some(1),
            Vec3::new(-13.0, -13.0, 1.0),
            vec![vbox((44, 50), (-4.0, 0.0, -4.0), (8.0, 28.0, 8.0))],
        ),
        vpart(
            "left_arm",
            Some(1),
            Vec3::new(13.0, -13.0, 1.0),
            vec![vbox((0, 58), (-4.0, 0.0, -4.0), (8.0, 28.0, 8.0))],
        ),
        vpart(
            "right_leg",
            Some(0),
            Vec3::new(-5.9, -13.0, 0.0),
            vec![vbox((76, 48), (-3.1, 0.0, -3.0), (6.0, 13.0, 6.0))],
        ),
        vpart(
            "left_leg",
            Some(0),
            Vec3::new(5.9, -13.0, 0.0),
            vec![vbox((76, 76), (-2.9, 0.0, -3.0), (6.0, 13.0, 6.0))],
        ),
    ]
}

/// A layer mesh: the rig with only `keep`'s cubes.
fn bake_retaining(keep: &[&str]) -> BakedEntityModel {
    bake_model(retain_exact_parts(warden_parts(), keep), 128, 128)
}

/// Vanilla `WardenModel.createBodyLayer`.
pub fn bake_warden_model() -> BakedEntityModel {
    bake_model(warden_parts(), 128, 128)
}

/// Vanilla `WardenModel.createBioluminescentLayer`.
pub fn bake_warden_bioluminescent_model() -> BakedEntityModel {
    bake_retaining(&["head", "left_arm", "right_arm", "left_leg", "right_leg"])
}

/// Vanilla `WardenModel.createPulsatingSpotsLayer`, shared by both spot
/// textures.
pub fn bake_warden_pulsating_spots_model() -> BakedEntityModel {
    bake_retaining(&[
        "body",
        "head",
        "left_arm",
        "right_arm",
        "left_leg",
        "right_leg",
    ])
}

/// Vanilla `WardenModel.createTendrilsLayer`.
pub fn bake_warden_tendrils_model() -> BakedEntityModel {
    bake_retaining(&["left_tendril", "right_tendril"])
}

/// Vanilla `WardenModel.createHeartLayer`.
pub fn bake_warden_heart_model() -> BakedEntityModel {
    bake_retaining(&["body"])
}

/// `WardenRenderState`'s animation fields: `tendrilAnimation` and
/// `heartAnimation`, then each `AnimationState` as seconds since it started
/// (`None` = stopped).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WardenAnims {
    pub tendril: f32,
    pub heart: f32,
    pub roar: Option<f32>,
    pub sniff: Option<f32>,
    pub emerge: Option<f32>,
    pub digging: Option<f32>,
    pub attack: Option<f32>,
    pub sonic_boom: Option<f32>,
}

/// The `WardenRenderer` emissive layers' alpha functions, in its layer
/// order: bioluminescent, pulsating spots 1 and 2, tendrils, heart.
/// `LivingEntityEmissiveLayer` skips a layer whose alpha is at most `1.0E-5`,
/// or any layer while the warden is invisible.
pub fn warden_layer_alphas(age_in_ticks: f32, a: &WardenAnims) -> [f32; 5] {
    [
        1.0,
        0f32.max(mth_cos(age_in_ticks * 0.045) * 0.25),
        0f32.max(mth_cos(age_in_ticks * 0.045 + PI) * 0.25),
        a.tendril,
        a.heart,
    ]
}

/// Vanilla `WardenModel.setupAnim`, shared by the base and layer meshes.
pub fn compute_warden_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    a: &WardenAnims,
) -> PartAnim {
    let idx = |name| part_index(&model.parts, name);
    let (body, head) = (idx("body"), idx("head"));
    let (left_leg, right_leg) = (idx("left_leg"), idx("right_leg"));
    let (left_arm, right_arm) = (idx("left_arm"), idx("right_arm"));
    let (left_tendril, right_tendril) = (idx("left_tendril"), idx("right_tendril"));
    let mut m = ModelPose::new(model);

    // animateHeadLookTarget
    m.rot[head].x = head_x_rot_deg * (PI / 180.0);
    m.rot[head].y = local_head_y_rot_deg * (PI / 180.0);

    // animateWalk
    let speed_modifier = 0.5f32.min(3.0 * walk_speed);
    let adjusted_pos = walk_pos * 0.8662;
    let adjusted_pos_cosine = mth_cos(adjusted_pos);
    let adjusted_pos_sine = mth_sin(adjusted_pos);
    let speed_modifier_with_min = 0.35f32.min(speed_modifier);
    m.rot[head].z += 0.3 * adjusted_pos_sine * speed_modifier;
    m.rot[head].x += 1.2 * mth_cos(adjusted_pos + 1.5707964) * speed_modifier_with_min;
    m.rot[body].z = 0.1 * adjusted_pos_sine * speed_modifier;
    m.rot[body].x = 1.0 * adjusted_pos_cosine * speed_modifier_with_min;
    m.rot[left_leg].x = 1.0 * adjusted_pos_cosine * speed_modifier;
    m.rot[right_leg].x = 1.0 * mth_cos(adjusted_pos + PI) * speed_modifier;
    m.rot[left_arm].x = -(0.8 * adjusted_pos_cosine * speed_modifier);
    m.rot[left_arm].z = 0.0;
    m.rot[right_arm].x = -(0.8 * adjusted_pos_sine * speed_modifier);
    m.rot[right_arm].z = 0.0;
    // resetArmPoses
    m.rot[left_arm].y = 0.0;
    m.pos[left_arm] = Vec3::new(DEFAULT_ARM_X_Y, -DEFAULT_ARM_X_Y, DEFAULT_ARM_Z);
    m.rot[right_arm].y = 0.0;
    m.pos[right_arm] = Vec3::new(-DEFAULT_ARM_X_Y, -DEFAULT_ARM_X_Y, DEFAULT_ARM_Z);

    // animateIdlePose
    let scaled_age = age_in_ticks * 0.1;
    let wobble_cosine = mth_cos(scaled_age);
    let wobble_sine = mth_sin(scaled_age);
    m.rot[head].z += 0.06 * wobble_cosine;
    m.rot[head].x += 0.06 * wobble_sine;
    m.rot[body].z += 0.025 * wobble_sine;
    m.rot[body].x += 0.025 * wobble_cosine;

    // animateTendrils
    let tendril_x_rot = a.tendril
        * ((f64::from(age_in_ticks) * 2.25).cos() * std::f64::consts::PI * f64::from(0.1f32))
            as f32;
    m.rot[left_tendril].x = tendril_x_rot;
    m.rot[right_tendril].x = -tendril_x_rot;

    let mut d = KfDeltas::new(model);
    apply_kf_anim(&WARDEN_ATTACK, model, a.attack, &mut d);
    apply_kf_anim(&WARDEN_SONIC_BOOM, model, a.sonic_boom, &mut d);
    apply_kf_anim(&WARDEN_DIG, model, a.digging, &mut d);
    apply_kf_anim(&WARDEN_EMERGE, model, a.emerge, &mut d);
    apply_kf_anim(&WARDEN_ROAR, model, a.roar, &mut d);
    apply_kf_anim(&WARDEN_SNIFF, model, a.sniff, &mut d);
    m.add_kf(&d);
    m.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube_count(model: &BakedEntityModel) -> usize {
        model.parts.iter().map(|p| p.cubes.len()).sum()
    }

    /// Eleven parts under `bone`; each layer keeps the whole rig with only
    /// its own parts' cubes.
    #[test]
    fn bakes_the_rig_and_its_layers() {
        let model = bake_warden_model();
        assert_eq!(model.parts.len(), 11);
        let parent = |name| {
            model.parts[part_index(&model.parts, name)]
                .parent
                .map(|p| model.parts[p].name.as_str())
        };
        assert_eq!(parent("bone"), None);
        assert_eq!(parent("body"), Some("bone"));
        assert_eq!(parent("head"), Some("body"));
        assert_eq!(parent("left_tendril"), Some("head"));
        assert_eq!(parent("right_arm"), Some("body"));
        assert_eq!(parent("left_ribcage"), Some("body"));
        assert_eq!(parent("right_leg"), Some("bone"));
        assert_eq!(cube_count(&model), 10);
        for (layer, cubes) in [
            (bake_warden_bioluminescent_model(), 5),
            (bake_warden_pulsating_spots_model(), 6),
            (bake_warden_tendrils_model(), 2),
            (bake_warden_heart_model(), 1),
        ] {
            assert_eq!(layer.parts.len(), 11);
            assert_eq!(cube_count(&layer), cubes);
        }
        let tendrils = bake_warden_tendrils_model();
        assert!(
            tendrils.parts[part_index(&tendrils.parts, "head")]
                .cubes
                .is_empty()
        );
    }

    /// The attack's first keyframes: at 0.0417s the body has pitched back
    /// 22.5 degrees on top of the idle wobble.
    #[test]
    fn attack_keyframe_pitches_the_body_back() {
        let model = bake_warden_model();
        let idle = compute_warden_anim(&model, 0.0, 0.0, 0.0, 0.0, 0.0, &WardenAnims::default());
        let anims = WardenAnims {
            attack: Some(0.0417),
            ..Default::default()
        };
        let attacking = compute_warden_anim(&model, 0.0, 0.0, 0.0, 0.0, 0.0, &anims);
        let dx = attacking.rotation_of(&model, "body").x - idle.rotation_of(&model, "body").x;
        assert!((dx - (-22.5f32).to_radians()).abs() < 1e-5, "{dx}");
    }

    /// The tendrils wiggle as mirror images, scaled by the tendril amount.
    #[test]
    fn tendrils_wiggle_mirrored() {
        let model = bake_warden_model();
        let anims = WardenAnims {
            tendril: 1.0,
            ..Default::default()
        };
        let anim = compute_warden_anim(&model, 0.0, 0.0, 0.0, 0.0, 0.0, &anims);
        let left = anim.rotation_of(&model, "left_tendril").x;
        assert!((left - PI * 0.1).abs() < 1e-5);
        assert_eq!(anim.rotation_of(&model, "right_tendril").x, -left);
    }

    /// The spot textures pulse out of phase; tendrils and heart follow
    /// their counters.
    #[test]
    fn layer_alphas() {
        let anims = WardenAnims {
            tendril: 0.5,
            heart: 0.9,
            ..Default::default()
        };
        let a = warden_layer_alphas(0.0, &anims);
        assert_eq!(a[0], 1.0);
        assert!((a[1] - 0.25).abs() < 1e-4);
        assert_eq!(a[2], 0.0);
        assert_eq!((a[3], a[4]), (0.5, 0.9));
    }
}
