//! Shulker: `ShulkerModel` and the attach-face turn
//! `ShulkerRenderer.setupRotations` gives it.

use std::f32::consts::PI;

use glam::{Mat4, Vec3};

use super::{
    BakedEntityModel, EntityPart, ModelPose, PartAnim, bake_model, part_index, vbox, vpart,
};
use crate::physics::movement::mth_sin;
use crate::world::block::model::Direction;

/// `ShulkerRenderState`'s lid and head inputs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShulkerAnims {
    /// `peekAmount`, 0 shut to 1 open.
    pub peek: f32,
    /// `yHeadRot - 180 - yBodyRot`, the head's turn in degrees.
    pub head_y_rot_deg: f32,
}

/// Vanilla `ShulkerModel.createShellMesh`.
fn shell_parts() -> Vec<EntityPart> {
    let pivot = Vec3::new(0.0, 24.0, 0.0);
    vec![
        vpart(
            "lid",
            None,
            pivot,
            vec![vbox((0, 0), (-8.0, -16.0, -8.0), (16.0, 12.0, 16.0))],
        ),
        vpart(
            "base",
            None,
            pivot,
            vec![vbox((0, 28), (-8.0, -8.0, -8.0), (16.0, 8.0, 16.0))],
        ),
    ]
}

/// Vanilla `ShulkerModel.createBoxLayer`, for the shulker box.
pub fn bake_shulker_box_model() -> BakedEntityModel {
    bake_model(shell_parts(), 64, 64)
}

/// Vanilla `ShulkerModel.createBodyLayer`.
pub fn bake_shulker_model() -> BakedEntityModel {
    let mut parts = shell_parts();
    parts.push(vpart(
        "head",
        None,
        Vec3::new(0.0, 12.0, 0.0),
        vec![vbox((0, 52), (-3.0, 0.0, -3.0), (6.0, 6.0, 6.0))],
    ));
    bake_model(parts, 64, 64)
}

/// The rest of `ShulkerRenderer.setupRotations` after the body turn: the
/// shell turned about its centre so its base sits on `attach_face`.
pub fn shulker_body_transform(attach_face: Direction) -> Mat4 {
    let centre = Vec3::new(0.0, 0.5, 0.0);
    Mat4::from_translation(centre)
        * Mat4::from_quat(attach_face.opposite().rotation())
        * Mat4::from_translation(-centre)
}

/// Vanilla `ShulkerModel.setupAnim`: the lid rises and twists as it opens,
/// bobbing once past half open, and the head looks around.
pub fn compute_shulker_anim(
    model: &BakedEntityModel,
    a: &ShulkerAnims,
    head_pitch_deg: f32,
    age_in_ticks: f32,
) -> PartAnim {
    let mut pose = ModelPose::new(model);
    let lid = part_index(&model.parts, "lid");
    let head = part_index(&model.parts, "head");
    let bs = (0.5 + a.peek) * PI;
    let q = -1.0 + mth_sin(bs);
    let extra = if bs > PI {
        mth_sin(age_in_ticks * 0.1) * 0.7
    } else {
        0.0
    };
    pose.pos[lid] = Vec3::new(0.0, 16.0 + mth_sin(bs) * 8.0 + extra, 0.0);
    pose.rot[lid].y = if a.peek > 0.3 {
        q * q * q * q * PI * 0.125
    } else {
        0.0
    };
    pose.rot[head].x = head_pitch_deg.to_radians();
    pose.rot[head].y = a.head_y_rot_deg.to_radians();
    pose.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_turns_onto_its_attach_face() {
        let base = Vec3::ZERO;
        let on = |face| shulker_body_transform(face).transform_point3(base);
        assert!(on(Direction::Down).abs_diff_eq(base, 1e-6));
        assert!(on(Direction::Up).abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-6));
        assert!(on(Direction::North).abs_diff_eq(Vec3::new(0.0, 0.5, -0.5), 1e-6));
        assert!(on(Direction::East).abs_diff_eq(Vec3::new(0.5, 0.5, 0.0), 1e-6));
    }
}
