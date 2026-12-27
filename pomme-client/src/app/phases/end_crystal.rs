//! Vanilla `EndCrystalRenderer` and the crystal beams it and
//! `EnderDragonRenderer` draw with `EnderDragonRenderer.submitCrystalBeams`.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{DVec3, Mat4, Vec3};
use pomme_registry::builtin::EntityKind;

use crate::entity::ender_dragon::DragonCrystal;
use crate::entity::non_living::{NonLivingEntity, NonLivingStore};
use crate::physics::movement::{mth_cos, mth_sin};
use crate::position::BlockPos;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::end_crystal_y;
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::renderer::pipelines::entity_renderer::EntityRenderInfo;

/// `EndCrystalRenderer.submit` and `extractRenderState`: the model doubled
/// and lowered half its height, and the beam from its target's centre back
/// up to the glass, which draws even off screen.
pub fn render_info(e: &NonLivingEntity, position: DVec3, partial: f32) -> EntityRenderInfo {
    // `EndCrystalRenderState.ageInTicks`.
    let age_in_ticks = e.crystal_time as f32 + partial;
    EntityRenderInfo {
        position: position.into(),
        entity_kind: e.kind,
        // `entity_matrix` turns by 180 minus this: no turn.
        body_y_rot_deg: 180.0,
        body_transform: Some(
            Mat4::from_scale(Vec3::splat(2.0)) * Mat4::from_translation(Vec3::new(0.0, -0.5, 0.0)),
        ),
        age_in_ticks,
        crystal_shows_bottom: e.shows_bottom,
        crystal_beam: e
            .beam_target
            .map(|target| target_beam(target, position, age_in_ticks)),
        skip_cull: e.beam_target.is_some(),
        ..Default::default()
    }
}

/// The crystal's beam: from `target`'s centre, back to the glass of the
/// crystal at `position`.
fn target_beam(target: BlockPos, position: DVec3, age_in_ticks: f32) -> (Vec3, Vec3) {
    let offset = (target.center() - position).as_vec3();
    let delta = Vec3::new(
        -offset.x,
        -offset.y + end_crystal_y(age_in_ticks),
        -offset.z,
    );
    (offset, delta)
}

/// `EnderDragonRenderer.extractRenderState`'s beam: from the dragon at
/// `dragon` to `crystal`'s glass, or to where it was, its time stopped,
/// once it's removed.
pub fn dragon_beam(
    dragon: DVec3,
    crystal: &DragonCrystal,
    store: &NonLivingStore,
    partial: f32,
) -> (Vec3, Vec3) {
    let (position, time) = match store
        .get(crystal.id)
        .filter(|e| e.kind == EntityKind::EndCrystal)
    {
        Some(live) => (*live.lerped_position(partial), live.crystal_time),
        None => (crystal.position, crystal.time),
    };
    let bob = end_crystal_y(time as f32 + partial);
    (
        Vec3::ZERO,
        (position + DVec3::Y * f64::from(bob) - dragon).as_vec3(),
    )
}

/// `EnderDragonRenderer.submitCrystalBeams` from `origin` (anchor-relative):
/// an eight-sided tube 2 up, turned to run `delta`, narrow and black at its
/// start, its texture scrolling with `time`.
pub fn push_beam(
    quads: &mut Vec<CustomQuad>,
    origin: Vec3,
    delta: Vec3,
    time: f32,
    light: LightLevels,
) {
    let horizontal = (delta.x * delta.x + delta.z * delta.z).sqrt();
    let length = delta.length();
    let turn = Mat4::from_rotation_y(-delta.z.atan2(delta.x) - FRAC_PI_2)
        * Mat4::from_rotation_x(-horizontal.atan2(delta.y) - FRAC_PI_2);
    let pose = Mat4::from_translation(origin + Vec3::Y * 2.0) * turn;
    let normal = turn.transform_vector3(Vec3::NEG_Y) * 127.0;
    // `RenderPipelines.END_CRYSTAL_BEAM` has no PER_FACE_LIGHTING.
    let normal = [normal.x as i8, normal.y as i8, normal.z as i8, i8::MAX];
    let v0 = -time * 0.01;
    let v1 = length / 32.0 - time * 0.01;
    let light = light.lane();
    let vertex = |x: f32, y: f32, z: f32, u: f32, v: f32, color: u8| CustomVertex {
        position: pose.transform_point3(Vec3::new(x, y, z)).to_array(),
        uv: [u, v],
        color: [color, color, color, 255],
        normal,
        light,
    };
    let (mut last_sin, mut last_cos, mut last_u) = (0.0, 0.75, 0.0);
    for i in 1..=8 {
        let angle = i as f32 * TAU / 8.0;
        let (sin, cos) = (mth_sin(angle) * 0.75, mth_cos(angle) * 0.75);
        let u = i as f32 / 8.0;
        quads.push(CustomQuad {
            texture: CustomTexture::EndCrystalBeam,
            render: CustomRender::CutoutNoCull,
            corners: [
                vertex(last_sin * 0.2, last_cos * 0.2, 0.0, last_u, v0, 0),
                vertex(last_sin, last_cos, length, last_u, v1, 255),
                vertex(sin, cos, length, u, v1, 255),
                vertex(sin * 0.2, cos * 0.2, 0.0, u, v0, 0),
            ],
        });
        (last_sin, last_cos, last_u) = (sin, cos, u);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tube starts 2 above its origin and its wide end sits `delta`
    /// away from there.
    #[test]
    fn beam_runs_along_its_delta() {
        let mut quads = Vec::new();
        let delta = Vec3::new(3.0, -4.0, 12.0);
        push_beam(&mut quads, Vec3::ZERO, delta, 0.0, LightLevels::new(15, 15));
        assert_eq!(quads.len(), 8);
        let centre = |corner: usize| {
            quads
                .iter()
                .map(|quad| Vec3::from(quad.corners[corner].position))
                .sum::<Vec3>()
                / 8.0
        };
        assert!(centre(0).distance(Vec3::Y * 2.0) < 1e-4);
        assert!(centre(1).distance(Vec3::Y * 2.0 + delta) < 0.2);
    }

    /// The crystal's beam starts at its target and ends at the glass.
    #[test]
    fn target_beam_ends_at_the_glass() {
        let (start, delta) = target_beam(BlockPos::new(0, 10, 0), DVec3::new(0.5, 4.0, 0.5), 0.0);
        assert_eq!(start, Vec3::new(0.0, 6.5, 0.0));
        assert_eq!(start + delta, Vec3::new(0.0, end_crystal_y(0.0), 0.0));
    }
}
