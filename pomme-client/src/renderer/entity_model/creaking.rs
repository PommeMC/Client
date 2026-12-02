//! Creaking: `CreakingModel`'s body and eyes meshes and its `setupAnim`.

use glam::Vec3;

use super::creaking_anim::{CREAKING_ATTACK, CREAKING_DEATH, CREAKING_INVULNERABLE, CREAKING_WALK};
use super::{
    BakedEntityModel, EntityPart, KfDeltas, PartAnim, apply_kf_anim, apply_kf_walk, bake_model,
    head_rotation, part_index, retain_exact_parts, vbox, vpart,
};

/// Vanilla `CreakingModel.createMesh`.
fn creaking_parts() -> Vec<EntityPart> {
    vec![
        vpart("root", None, Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart("upper_body", Some(0), Vec3::new(-1.0, -19.0, 0.0), vec![]),
        vpart(
            "head",
            Some(1),
            Vec3::new(-3.0, -11.0, 0.0),
            vec![
                vbox((0, 0), (-3.0, -10.0, -3.0), (6.0, 10.0, 6.0)),
                vbox((28, 31), (-3.0, -13.0, -3.0), (6.0, 3.0, 6.0)),
                vbox((12, 40), (3.0, -13.0, 0.0), (9.0, 14.0, 0.0)),
                vbox((34, 12), (-12.0, -14.0, 0.0), (9.0, 14.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(1),
            Vec3::new(0.0, -7.0, 1.0),
            vec![
                vbox((0, 16), (0.0, -3.0, -3.0), (6.0, 13.0, 5.0)),
                vbox((24, 0), (-6.0, -4.0, -3.0), (6.0, 7.0, 5.0)),
            ],
        ),
        vpart(
            "right_arm",
            Some(1),
            Vec3::new(-7.0, -9.5, 1.5),
            vec![
                vbox((22, 13), (-2.0, -1.5, -1.5), (3.0, 21.0, 3.0)),
                vbox((46, 0), (-2.0, 19.5, -1.5), (3.0, 4.0, 3.0)),
            ],
        ),
        vpart(
            "left_arm",
            Some(1),
            Vec3::new(6.0, -9.0, 0.5),
            vec![
                vbox((30, 40), (0.0, -1.0, -1.5), (3.0, 16.0, 3.0)),
                vbox((52, 12), (0.0, -5.0, -1.5), (3.0, 4.0, 3.0)),
                vbox((52, 19), (0.0, 15.0, -1.5), (3.0, 4.0, 3.0)),
            ],
        ),
        vpart(
            "left_leg",
            Some(0),
            Vec3::new(1.5, -16.0, 0.5),
            vec![
                vbox((42, 40), (-1.5, 0.0, -1.5), (3.0, 16.0, 3.0)),
                vbox((45, 55), (-1.5, 15.7, -4.5), (5.0, 0.0, 9.0)),
            ],
        ),
        vpart(
            "right_leg",
            Some(0),
            Vec3::new(-1.0, -17.5, 0.5),
            vec![
                vbox((0, 34), (-3.0, -1.5, -1.5), (3.0, 19.0, 3.0)),
                vbox((45, 46), (-5.0, 17.2, -4.5), (5.0, 0.0, 9.0)),
                vbox((12, 34), (-3.0, -4.5, -1.5), (3.0, 3.0, 3.0)),
            ],
        ),
    ]
}

/// Vanilla `CreakingModel.createBodyLayer`, 64x64.
pub fn bake_creaking_model() -> BakedEntityModel {
    bake_model(creaking_parts(), 64, 64)
}

/// Vanilla `CreakingModel.createEyesLayer`: the head's cubes alone.
pub fn bake_creaking_eyes_model() -> BakedEntityModel {
    bake_model(retain_exact_parts(creaking_parts(), &["head"]), 64, 64)
}

/// `CreakingRenderState`: each `AnimationState` clock in seconds since its
/// start (`None` while stopped), plus `canMove` and `eyesGlowing`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CreakingAnims {
    pub attack: Option<f32>,
    pub invulnerability: Option<f32>,
    pub death: Option<f32>,
    pub can_move: bool,
    pub eyes_glowing: bool,
}

/// Vanilla `CreakingModel.setupAnim`, shared by the body and eyes meshes.
pub fn compute_creaking_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    a: &CreakingAnims,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "head"),
        head_rotation(head_x_rot_deg, local_head_y_rot_deg),
    );
    if a.can_move {
        apply_kf_walk(
            &CREAKING_WALK,
            model,
            walk_pos,
            walk_speed,
            1.0,
            1.0,
            &mut d,
        );
    }
    apply_kf_anim(&CREAKING_ATTACK, model, a.attack, &mut d);
    apply_kf_anim(&CREAKING_INVULNERABLE, model, a.invulnerability, &mut d);
    apply_kf_anim(&CREAKING_DEATH, model, a.death, &mut d);
    d.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight parts under `root`; the eyes mesh keeps them all but only the
    /// head draws.
    #[test]
    fn both_meshes_share_the_hierarchy() {
        let body = bake_creaking_model();
        let eyes = bake_creaking_eyes_model();
        for model in [&body, &eyes] {
            assert_eq!(model.parts.len(), 8);
            let parent = |name| model.parts[part_index(&model.parts, name)].parent;
            assert_eq!(parent("root"), None);
            assert_eq!(parent("upper_body"), Some(0));
            assert_eq!(parent("left_leg"), Some(0));
            assert_eq!(parent("right_leg"), Some(0));
            for name in ["head", "body", "right_arm", "left_arm"] {
                assert_eq!(parent(name), Some(1), "{name}");
            }
        }
        assert_eq!(body.parts.iter().map(|p| p.cubes.len()).sum::<usize>(), 16);
        for part in &eyes.parts {
            let want = if part.name == "head" { 4 } else { 0 };
            assert_eq!(part.cubes.len(), want, "{}", part.name);
        }
    }

    /// The head look is absolute; a frozen creaking doesn't walk.
    #[test]
    fn head_looks_and_frozen_creaking_holds_still() {
        let model = bake_creaking_model();
        let frozen = CreakingAnims::default();
        let anim = compute_creaking_anim(&model, 10.0, -20.0, 0.3, 1.0, &frozen);
        let head = anim.rotation_of(&model, "head");
        assert!((head - Vec3::new(10f32.to_radians(), -20f32.to_radians(), 0.0)).length() < 1e-6);
        assert_eq!(anim.rotation_of(&model, "upper_body"), Vec3::ZERO);
    }

    /// At walk position 0 the walk sits on its first keyframe, faded by the
    /// walk speed.
    #[test]
    fn walk_starts_on_its_first_keyframe() {
        let model = bake_creaking_model();
        let moving = CreakingAnims {
            can_move: true,
            ..Default::default()
        };
        let anim = compute_creaking_anim(&model, 0.0, 0.0, 0.0, 0.5, &moving);
        let want = Vec3::new(26.8802, -23.399, -9.0616) * 0.5 * (std::f32::consts::PI / 180.0);
        assert!((anim.rotation_of(&model, "upper_body") - want).length() < 1e-6);
        let leg = anim.translation_of(&model, "left_leg");
        assert!((leg - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-6);
    }

    /// Halfway between the death's 0.0833 and 0.1667 keyframes the upper
    /// body has swung back to -22.5 degrees and is squashed to height 1.0.
    #[test]
    fn death_interpolates_its_keyframes() {
        let model = bake_creaking_model();
        let dying = CreakingAnims {
            death: Some(0.125),
            ..Default::default()
        };
        let anim = compute_creaking_anim(&model, 0.0, 0.0, 0.0, 0.0, &dying);
        let x = anim.rotation_of(&model, "upper_body").x.to_degrees();
        assert!((x + 22.5).abs() < 0.05, "{x}");
        assert!(
            !anim
                .scale
                .iter()
                .any(|&(i, s)| i == part_index(&model.parts, "upper_body")
                    && (s.y - 1.0).abs() > 0.01)
        );
    }
}
