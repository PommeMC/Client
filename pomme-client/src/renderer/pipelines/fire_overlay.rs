//! Vanilla `ScreenEffectRenderer.submitFire`: two `fire_1` flames just ahead
//! of the eye while the player burns, off the animated blocks atlas.

use glam::{Mat4, Vec3};

use super::hand;
use crate::renderer::chunk::atlas::TextureAtlas;
use crate::renderer::{rhi, shader, util};

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct FirePush {
    mvp: [[f32; 4]; 4],
    sprite_uv: [f32; 4],
}

pub struct FireOverlayPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    atlas_layout: rhi::backend::BindGroupLayout,
    atlas_set: rhi::backend::BindGroup,
    sampler: rhi::backend::Sampler,
}

impl FireOverlayPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
    ) -> Self {
        let atlas_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[atlas_layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX,
                size: size_of::<FirePush>() as u32,
            }),
        );
        let sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let mut pipeline = Self {
            pipeline: create_pipeline(device, targets, pipeline_layout),
            pipeline_layout,
            atlas_layout,
            atlas_set: rhi::backend::BindGroup::default(),
            sampler,
        };
        pipeline.rebind_atlas(device, atlas);
        pipeline
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.atlas_set.replace(
            device,
            self.atlas_layout,
            &util::texture_binding(atlas.texture.handle(), self.sampler),
        );
    }

    pub fn draw(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        atlas: &TextureAtlas,
        aspect: f32,
        hud_fov: f32,
    ) {
        let region = atlas.uv_map.get_region("fire_1");
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, self.atlas_set);
        for mvp in flame_matrices(aspect, hud_fov) {
            let push = FirePush {
                mvp: mvp.to_cols_array_2d(),
                sprite_uv: [region.u_min, region.v_min, region.u_max, region.v_max],
            };
            pass.set_push_constants(rhi::ShaderStages::VERTEX, 0, bytemuck::bytes_of(&push));
            pass.draw(6, 1, 0, 0);
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(device, targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.sampler.destroy(device);
        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        self.atlas_set.destroy(device);
        self.atlas_layout.destroy(device);
    }
}

/// Vanilla bobs neither flame with the hand.
fn flame_matrices(aspect: f32, hud_fov: f32) -> [Mat4; 2] {
    let projection = hand::projection(aspect, hud_fov);
    [1.0_f32, -1.0].map(|side| {
        projection
            * Mat4::from_translation(Vec3::new(side * 0.24, -0.3, 0.0))
            * Mat4::from_rotation_y((side * -10.0).to_radians())
    })
}

/// `RenderPipelines.FIRE_SCREEN_EFFECT`.
fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            blend: Some(rhi::BlendState::TRANSLUCENT),
            ..rhi::RenderPipelineDesc::new(
                "fire_overlay",
                shader::include_shader!("fire_overlay.vert"),
                shader::include_shader!("fire_overlay.frag"),
                &[],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flames_mirror_each_other_and_turn_toward_the_eye() {
        let [right, left] = flame_matrices(16.0 / 9.0, 70_f32.to_radians());
        let corner = |matrix: Mat4, x: f32| matrix * Vec3::new(x, 0.5, -0.5).extend(1.0);
        let (inner, outer) = (corner(right, -0.5), corner(right, 0.5));
        assert!((inner.w - 0.579_23).abs() < 1e-4);
        assert!((outer.w - 0.405_58).abs() < 1e-4);
        assert!((inner.x / inner.w + 0.229_64).abs() < 1e-4);
        assert!((outer.x / outer.w - 1.622_65).abs() < 1e-4);
        assert!((inner.y / inner.w + 0.493_12).abs() < 1e-4);

        let mirrored = corner(left, 0.5);
        assert!((mirrored.x + inner.x).abs() < 1e-6);
        assert!((mirrored.w - inner.w).abs() < 1e-6);
    }
}
