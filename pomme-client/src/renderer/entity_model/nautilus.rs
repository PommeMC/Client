//! Nautilus and zombie nautilus: `NautilusModel` and `ZombieNautilusCoralModel`
//! meshes and `NautilusModel.setupAnim`.

// Vanilla's literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use glam::Vec3;

use super::nautilus_anim::NAUTILUS_SWIMMING;
use super::{
    BakedEntityModel, EntityPart, KfDeltas, PartAnim, apply_kf_walk, bake_model, deformed,
    head_rotation, part_index, rotated, vbox, vpart,
};

const TEXTURE_SIZE: u32 = 128;
const BABY_TEXTURE_SIZE: u32 = 64;
const BODY_ROTATION_LIMIT_DEG: f32 = 10.0;
const SWIM_SPEED_MAX: f32 = 2.0;
const SWIM_SCALE_FACTOR: f32 = 3.0;
const IDLE_SWIM_SPEED: f32 = 0.2;
const IDLE_SWIM_SCALE: f32 = 5.0;
const MOUTH_DEFORMATION: f32 = -0.001;
const CORAL_QUARTER_TURN: f32 = 0.7854;
const ARMOR_SHELL_DEFORMATION: f32 = 0.01;
const SADDLE_SHELL_DEFORMATION: f32 = 0.2;

/// Vanilla `NautilusModel.createBodyMesh`.
fn nautilus_parts() -> Vec<EntityPart> {
    vec![
        vpart("root", None, Vec3::new(0.0, 29.0, -6.0), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(0.0, -13.0, 5.0),
            vec![
                vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
                vbox((0, 26), (-7.0, 0.0, -7.0), (14.0, 8.0, 20.0)),
                vbox((48, 26), (-7.0, 0.0, 6.0), (14.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -8.5, 12.3),
            vec![
                vbox((0, 54), (-5.0, -4.51, -3.0), (10.0, 8.0, 14.0)),
                vbox((0, 76), (-5.0, -4.51, 7.0), (10.0, 8.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.51, 7.0),
            vec![deformed(
                vbox((54, 54), (-5.0, -2.0, 0.0), (10.0, 4.0, 4.0)),
                MOUTH_DEFORMATION,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -0.51, 7.5),
            vec![vbox((54, 70), (-3.0, -2.0, -0.5), (6.0, 4.0, 4.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, 1.49, 7.0),
            vec![deformed(
                vbox((54, 62), (-5.0, -1.98, 0.0), (10.0, 4.0, 4.0)),
                MOUTH_DEFORMATION,
            )],
        ),
    ]
}

/// Vanilla `NautilusModel.createBabyBodyLayer`.
fn baby_nautilus_parts() -> Vec<EntityPart> {
    vec![
        vpart("root", None, Vec3::new(-0.5, 28.0, -0.5), vec![]),
        vpart(
            "shell",
            Some(0),
            Vec3::new(3.0, -8.0, -2.0),
            vec![
                vbox((0, 0), (-6.0, -4.0, -1.0), (7.0, 4.0, 7.0)),
                vbox((0, 11), (-6.0, 0.0, -1.0), (7.0, 4.0, 9.0)),
                vbox((23, 11), (-6.0, 0.0, 5.0), (7.0, 4.0, 0.0)),
            ],
        ),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.5, -5.0, 3.0),
            vec![
                vbox((0, 24), (-2.5, -3.01, -1.0), (5.0, 4.0, 7.0)),
                vbox((0, 35), (-2.5, -3.01, 4.1), (5.0, 4.0, 0.0)),
            ],
        ),
        vpart(
            "upper_mouth",
            Some(2),
            Vec3::new(0.0, -2.01, 3.9),
            vec![deformed(
                vbox((24, 24), (-2.5, -1.0, 0.0), (5.0, 2.0, 2.0)),
                MOUTH_DEFORMATION,
            )],
        ),
        vpart(
            "inner_mouth",
            Some(2),
            Vec3::new(0.0, -1.01, 4.9),
            vec![vbox((24, 32), (-1.5, -1.0, -1.0), (3.0, 2.0, 2.0))],
        ),
        vpart(
            "lower_mouth",
            Some(2),
            Vec3::new(0.0, -0.01, 3.9),
            vec![deformed(
                vbox((24, 28), (-2.5, -1.0, 0.0), (5.0, 2.0, 2.0)),
                MOUTH_DEFORMATION,
            )],
        ),
    ]
}

/// `ZombieNautilusCoralModel.createBodyLayer`: the shell's coral clusters.
fn coral_parts() -> Vec<EntityPart> {
    let mut parts = nautilus_parts();
    let first = parts.len();
    let (corals, yellow, pink, blue, red) = (first, first + 1, first + 4, first + 6, first + 9);
    let flat = |offset: Vec3, tex: (i32, i32), origin: (f32, f32, f32), size: (f32, f32, f32)| {
        vpart("", None, offset, vec![vbox(tex, origin, size)])
    };
    let child = |name: &str, parent: usize, part: EntityPart, rotation: Vec3| {
        rotated(
            EntityPart {
                name: name.into(),
                parent: Some(parent),
                ..part
            },
            rotation,
        )
    };
    parts.extend([
        vpart("corals", Some(1), Vec3::new(8.0, 4.5, -8.0), vec![]),
        vpart(
            "yellow_coral",
            Some(corals),
            Vec3::new(0.0, -11.0, 11.0),
            vec![],
        ),
        child(
            "yellow_coral_second",
            yellow,
            flat(
                Vec3::new(0.0, 0.0, 2.0),
                (0, 85),
                (-4.5, -3.5, 0.0),
                (6.0, 8.0, 0.0),
            ),
            Vec3::new(0.0, -CORAL_QUARTER_TURN, 0.0),
        ),
        child(
            "yellow_coral_first",
            yellow,
            flat(Vec3::ZERO, (0, 85), (-4.5, -3.5, 0.0), (6.0, 8.0, 0.0)),
            Vec3::new(0.0, CORAL_QUARTER_TURN, 0.0),
        ),
        vpart(
            "pink_coral",
            Some(corals),
            Vec3::new(-12.5, -18.0, 11.0),
            vec![vbox((-8, 94), (-4.5, 4.5, 0.0), (6.0, 0.0, 8.0))],
        ),
        child(
            "pink_coral_second",
            pink,
            flat(
                Vec3::new(-1.5, 4.5, 4.0),
                (-8, 94),
                (-3.0, 0.0, -4.0),
                (6.0, 0.0, 8.0),
            ),
            Vec3::new(0.0, 0.0, 1.5708),
        ),
        vpart(
            "blue_coral",
            Some(corals),
            Vec3::new(-14.0, 0.0, 5.5),
            vec![],
        ),
        child(
            "blue_second",
            blue,
            flat(
                Vec3::new(0.0, 0.0, -2.0),
                (0, 102),
                (-3.5, -5.5, 0.0),
                (5.0, 10.0, 0.0),
            ),
            Vec3::new(0.0, CORAL_QUARTER_TURN, 0.0),
        ),
        child(
            "blue_first",
            blue,
            flat(Vec3::ZERO, (0, 102), (-3.5, -5.5, 0.0), (5.0, 10.0, 0.0)),
            Vec3::new(0.0, -CORAL_QUARTER_TURN, 0.0),
        ),
        vpart("red_coral", Some(corals), Vec3::ZERO, vec![]),
        child(
            "red_coral_second",
            red,
            flat(
                Vec3::new(-0.5, -1.0, 1.5),
                (0, 112),
                (-2.5, -5.5, 0.0),
                (4.0, 10.0, 0.0),
            ),
            Vec3::new(0.0, -0.829, 0.0),
        ),
        child(
            "red_coral_first",
            red,
            flat(Vec3::ZERO, (0, 112), (-4.5, -5.5, 0.0), (6.0, 10.0, 0.0)),
            Vec3::new(0.0, CORAL_QUARTER_TURN, 0.0),
        ),
    ]);
    parts
}

/// `NautilusArmorModel.createBodyLayer`: the body mesh with the shell
/// inflated.
fn armor_parts() -> Vec<EntityPart> {
    let mut parts = nautilus_parts();
    parts[1].cubes = vec![
        deformed(
            vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
            ARMOR_SHELL_DEFORMATION,
        ),
        deformed(
            vbox((0, 26), (-7.0, 0.0, -7.0), (14.0, 8.0, 20.0)),
            ARMOR_SHELL_DEFORMATION,
        ),
        vbox((48, 26), (-7.0, 0.0, 6.0), (14.0, 8.0, 0.0)),
    ];
    parts
}

/// `NautilusSaddleModel.createSaddleLayer`: the body mesh with a single
/// inflated shell box.
fn saddle_parts() -> Vec<EntityPart> {
    let mut parts = nautilus_parts();
    parts[1].cubes = vec![deformed(
        vbox((0, 0), (-7.0, -10.0, -7.0), (14.0, 10.0, 16.0)),
        SADDLE_SHELL_DEFORMATION,
    )];
    parts
}

pub fn bake_nautilus_armor_model() -> BakedEntityModel {
    bake_model(armor_parts(), TEXTURE_SIZE, TEXTURE_SIZE)
}

pub fn bake_nautilus_saddle_model() -> BakedEntityModel {
    bake_model(saddle_parts(), TEXTURE_SIZE, TEXTURE_SIZE)
}

/// `NautilusRenderState.bodyArmorItem`, which hides the coral.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NautilusAnims {
    pub has_body_item: bool,
}

/// Vanilla `NautilusModel.createBodyLayer`.
pub fn bake_nautilus_model() -> BakedEntityModel {
    bake_model(nautilus_parts(), TEXTURE_SIZE, TEXTURE_SIZE)
}

/// Vanilla `NautilusModel.createBabyBodyLayer`.
pub fn bake_baby_nautilus_model() -> BakedEntityModel {
    bake_model(baby_nautilus_parts(), BABY_TEXTURE_SIZE, BABY_TEXTURE_SIZE)
}

/// Vanilla `ZombieNautilusCoralModel.createBodyLayer`.
pub fn bake_zombie_nautilus_coral_model() -> BakedEntityModel {
    bake_model(coral_parts(), TEXTURE_SIZE, TEXTURE_SIZE)
}

/// Vanilla `NautilusModel.setupAnim` and, on the coral mesh, the corals'
/// `visible`.
// TODO: `AbstractNautilus.tick` (the `BUBBLE` trail in water, the dash cooldown
// and its ready sound), `getRiddenInput`, `travelInWater` and the dash jump
// need a bubble particle and client-steered riding.
pub fn compute_nautilus_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    age_in_ticks: f32,
    nautilus: &NautilusAnims,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "body"),
        head_rotation(
            head_x_rot_deg.clamp(-BODY_ROTATION_LIMIT_DEG, BODY_ROTATION_LIMIT_DEG),
            local_head_y_rot_deg.clamp(-BODY_ROTATION_LIMIT_DEG, BODY_ROTATION_LIMIT_DEG),
        ),
    );
    apply_kf_walk(
        &NAUTILUS_SWIMMING,
        model,
        walk_pos + age_in_ticks / IDLE_SWIM_SCALE,
        walk_speed + IDLE_SWIM_SPEED,
        SWIM_SPEED_MAX,
        SWIM_SCALE_FACTOR,
        &mut d,
    );
    let mut anim = d.emit(model);
    if nautilus.has_body_item
        && let Some(corals) = model.parts.iter().position(|p| p.name == "corals")
    {
        anim.scale.push((corals, Vec3::ZERO));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::entity_model::assert_kf_tables;

    #[test]
    fn swimming_table_matches_vanilla() {
        assert_kf_tables(&[(&NAUTILUS_SWIMMING, 1.0, true, 6, 30)]);
    }

    #[test]
    fn coral_mesh_extends_the_body_mesh() {
        let body = bake_nautilus_model();
        let coral = bake_zombie_nautilus_coral_model();
        assert_eq!(body.parts.len(), 6);
        assert_eq!(coral.parts.len(), 18);
        assert!(
            coral
                .parts
                .iter()
                .take(6)
                .map(|p| &p.name)
                .eq(body.parts.iter().map(|p| &p.name))
        );
    }

    #[test]
    fn baby_mesh_has_the_adult_parts() {
        let adult = bake_nautilus_model();
        let baby = bake_baby_nautilus_model();
        assert!(
            baby.parts
                .iter()
                .map(|p| &p.name)
                .eq(adult.parts.iter().map(|p| &p.name))
        );
    }

    #[test]
    fn body_look_is_clamped() {
        let model = bake_nautilus_model();
        let body = part_index(&model.parts, "body");
        let anim = compute_nautilus_anim(
            &model,
            80.0,
            -80.0,
            0.0,
            0.0,
            0.0,
            &NautilusAnims::default(),
        );
        let (_, rot) = anim
            .rotation
            .iter()
            .find(|(i, _)| *i == body)
            .copied()
            .unwrap_or_default();
        assert!((rot.x - 10f32.to_radians()).abs() < 1e-5);
    }

    #[test]
    fn armor_hides_the_corals() {
        let model = bake_zombie_nautilus_coral_model();
        let corals = part_index(&model.parts, "corals");
        let hidden = |has_body_item| {
            compute_nautilus_anim(
                &model,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                &NautilusAnims { has_body_item },
            )
            .scale
            .iter()
            .any(|&(i, s)| i == corals && s == Vec3::ZERO)
        };
        assert!(hidden(true));
        assert!(!hidden(false));
    }
}
