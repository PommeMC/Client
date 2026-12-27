//! Guardian and elder guardian: `GuardianModel` and its `setupAnim`.

use std::f32::consts::PI;

use glam::{DVec3, Vec3};

use super::{
    BakedEntityModel, EntityPart, ModelPose, PartAnim, bake_model, bake_scaled, find_part,
    mirrored, rotated, vbox, vpart,
};
use crate::physics::movement::{mth_cos, mth_sin};

const SPIKE_X_ROT: [f32; 12] = [
    1.75, 0.25, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5, 1.25, 0.75, 0.0, 0.0,
];
const SPIKE_Y_ROT: [f32; 12] = [
    0.0, 0.0, 0.0, 0.0, 0.25, 1.75, 1.25, 0.75, 0.0, 0.0, 0.0, 0.0,
];
const SPIKE_Z_ROT: [f32; 12] = [
    0.0, 0.0, 0.25, 1.75, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.75, 1.25,
];
const SPIKE_X: [f32; 12] = [
    0.0, 0.0, 8.0, -8.0, -8.0, 8.0, 8.0, -8.0, 0.0, 0.0, 8.0, -8.0,
];
const SPIKE_Y: [f32; 12] = [
    -8.0, -8.0, -8.0, -8.0, 0.0, 0.0, 0.0, 0.0, 8.0, 8.0, 8.0, 8.0,
];
const SPIKE_Z: [f32; 12] = [
    8.0, -8.0, 0.0, 0.0, -8.0, -8.0, 8.0, 8.0, 8.0, -8.0, 0.0, 0.0,
];

/// `GuardianModel.ELDER_GUARDIAN_SCALE`.
const ELDER_GUARDIAN_SCALE: f32 = 2.35;

/// What `GuardianRenderer.extractRenderState` adds to the render state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GuardianAnims {
    /// `spikesAnimation`: 1 with the spikes out.
    pub spikes: f32,
    /// `tailAnimation`.
    pub tail: f32,
    /// `eyePosition`, `lookAtPosition` and `lookDirection`, while it has
    /// something to look at.
    pub look: Option<(DVec3, DVec3, DVec3)>,
    pub beam: Option<GuardianBeam>,
}

/// The attack beam: `attackTargetPosition` less `eyePosition`, from
/// `eyeHeight` up, charged `scale` of the way after `time` ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardianBeam {
    pub vector: Vec3,
    pub eye_height: f32,
    pub time: f32,
    pub scale: f32,
}

/// A `GuardianRenderState`.
pub struct GuardianState {
    pub head_x_rot_deg: f32,
    pub local_head_y_rot_deg: f32,
    pub age_in_ticks: f32,
    pub guardian: GuardianAnims,
}

/// `getSpikeX`, `getSpikeY` and `getSpikeZ`: spike `i` pushed out by its
/// idle shimmer, less `withdrawal`.
fn spike_position(i: usize, age_in_ticks: f32, withdrawal: f32) -> Vec3 {
    let offset = 1.0 + mth_cos(age_in_ticks * 1.5 + i as f32) * 0.01 - withdrawal;
    Vec3::new(
        SPIKE_X[i] * offset,
        16.0 + SPIKE_Y[i] * offset,
        SPIKE_Z[i] * offset,
    )
}

fn guardian_parts() -> Vec<EntityPart> {
    let mut parts = vec![vpart(
        "head",
        None,
        Vec3::ZERO,
        vec![
            vbox((0, 0), (-6.0, 10.0, -8.0), (12.0, 12.0, 16.0)),
            vbox((0, 28), (-8.0, 10.0, -6.0), (2.0, 12.0, 12.0)),
            mirrored(vbox((0, 28), (6.0, 10.0, -6.0), (2.0, 12.0, 12.0))),
            vbox((16, 40), (-6.0, 8.0, -6.0), (12.0, 2.0, 12.0)),
            vbox((16, 40), (-6.0, 22.0, -6.0), (12.0, 2.0, 12.0)),
        ],
    )];
    for i in 0..12 {
        parts.push(rotated(
            vpart(
                &format!("spike{i}"),
                Some(0),
                spike_position(i, 0.0, 0.0),
                vec![vbox((0, 0), (-1.0, -4.5, -1.0), (2.0, 9.0, 2.0))],
            ),
            Vec3::new(SPIKE_X_ROT[i], SPIKE_Y_ROT[i], SPIKE_Z_ROT[i]) * PI,
        ));
    }
    parts.extend([
        vpart(
            "eye",
            Some(0),
            Vec3::new(0.0, 0.0, -8.25),
            vec![vbox((8, 0), (-1.0, 15.0, 0.0), (2.0, 2.0, 1.0))],
        ),
        vpart(
            "tail0",
            Some(0),
            Vec3::ZERO,
            vec![vbox((40, 0), (-2.0, 14.0, 7.0), (4.0, 4.0, 8.0))],
        ),
        vpart(
            "tail1",
            Some(14),
            Vec3::new(-1.5, 0.5, 14.0),
            vec![vbox((0, 54), (0.0, 14.0, 0.0), (3.0, 3.0, 7.0))],
        ),
        vpart(
            "tail2",
            Some(15),
            Vec3::new(0.5, 0.5, 6.0),
            vec![
                vbox((41, 32), (0.0, 14.0, 0.0), (2.0, 2.0, 6.0)),
                vbox((25, 19), (1.0, 10.5, 3.0), (1.0, 9.0, 9.0)),
            ],
        ),
    ]);
    parts
}

/// Vanilla `GuardianModel.createBodyLayer`, 64x64, or for the elder
/// `createElderGuardianLayer`, scaled by 2.35.
pub fn bake_guardian_model(elder: bool) -> BakedEntityModel {
    if elder {
        bake_scaled(guardian_parts(), ELDER_GUARDIAN_SCALE, 64)
    } else {
        bake_model(guardian_parts(), 64, 64)
    }
}

/// Vanilla `GuardianModel.setupAnim`.
pub fn compute_guardian_anim(model: &BakedEntityModel, s: &GuardianState) -> PartAnim {
    let mut m = ModelPose::new(model);
    let find = |name: &str| find_part(&model.parts, name);
    if let Some(head) = find("head") {
        m.rot[head] = Vec3::new(
            s.head_x_rot_deg * (PI / 180.0),
            s.local_head_y_rot_deg * (PI / 180.0),
            0.0,
        );
    }
    let withdrawal = (1.0 - s.guardian.spikes) * 0.55;
    for i in 0..12 {
        if let Some(spike) = find(&format!("spike{i}")) {
            m.pos[spike] = spike_position(i, s.age_in_ticks, withdrawal);
        }
    }
    if let (Some(eye), Some((eye_position, look_at, look_direction))) =
        (find("eye"), s.guardian.look)
    {
        m.pos[eye].y = if look_at.y - eye_position.y > 0.0 {
            0.0
        } else {
            1.0
        };
        let view = DVec3::new(look_direction.x, 0.0, look_direction.z);
        let away = DVec3::new(eye_position.x - look_at.x, 0.0, eye_position.z - look_at.z)
            .normalize_or_zero();
        // `Vec3.yRot(PI / 2)`.
        let side = DVec3::new(away.z, 0.0, -away.x);
        let dot = view.dot(side) as f32;
        m.pos[eye].x = dot.abs().sqrt() * 2.0 * dot.signum();
    }
    let swim = mth_sin(s.guardian.tail) * PI;
    for (name, amount) in [("tail0", 0.05), ("tail1", 0.1), ("tail2", 0.15)] {
        if let Some(tail) = find(name) {
            m.rot[tail].y = swim * amount;
        }
    }
    m.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> GuardianState {
        GuardianState {
            head_x_rot_deg: 0.0,
            local_head_y_rot_deg: 0.0,
            age_in_ticks: 0.0,
            guardian: GuardianAnims {
                spikes: 1.0,
                ..Default::default()
            },
        }
    }

    /// Out, the spikes sit 8 from the body's centre plus the shimmer;
    /// withdrawn, 55% nearer.
    #[test]
    fn spikes_withdraw() {
        let model = bake_guardian_model(false);
        let out = compute_guardian_anim(&model, &state());
        let spike = find_part(&model.parts, "spike0").unwrap();
        let rest = model.parts[spike].offset;
        assert_eq!(out.translation_of(&model, "spike0"), Vec3::ZERO);
        let mut s = state();
        s.guardian.spikes = 0.0;
        let pulled = compute_guardian_anim(&model, &s);
        let moved = rest + pulled.translation_of(&model, "spike0");
        assert!((moved.y - (16.0 - 8.0 * 0.45)).abs() < 0.1);
    }

    /// The eye drops when what it watches is below, and slides toward it.
    #[test]
    fn the_eye_follows_what_it_watches() {
        let model = bake_guardian_model(false);
        let mut s = state();
        s.guardian.look = Some((DVec3::ZERO, DVec3::new(-5.0, -1.0, -5.0), DVec3::Z));
        let anim = compute_guardian_anim(&model, &s);
        let eye = anim.translation_of(&model, "eye");
        assert_eq!(eye.y, 1.0);
        assert!(eye.x.abs() > 1.0);
    }

    /// The elder's mesh keeps the parts, only bigger.
    #[test]
    fn the_elder_is_the_same_mesh_scaled() {
        let (guardian, elder) = (bake_guardian_model(false), bake_guardian_model(true));
        assert_eq!(guardian.parts.len(), elder.parts.len());
        let head = find_part(&elder.parts, "head").unwrap();
        assert_eq!(elder.part_scales[head], ELDER_GUARDIAN_SCALE);
    }
}
