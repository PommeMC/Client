use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Mat4, Quat, Vec3};
use pomme_block::BlockState;

use crate::position::BlockPos;
use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::mesher::{CUBE_FACE_DIRS, cube_face_geometry};
use crate::renderer::entity_model::EntityVertex;
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};
use crate::resources::{ResourceId, ResourceManager, resource_id};
use crate::world::block::BlockStateData;
use crate::world::block::model::{BakedQuad, Direction, direction_from_positions};
use crate::world::block::render_assets::{BlockRenderView, ModelSeed};

const STAGE_COUNT: u32 = 10;
/// Vertex-buffer capacity (a multiple of 6). Block models stay well under this;
/// an oversized model is capped with a warning rather than truncated silently.
const MAX_OVERLAY_VERTS: usize = 1536;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct OverlayVertex {
    position: [f32; 3],
    uv: [f32; 2],
}

/// Maps the wrapped crack UV into one stage's row of the vertical atlas.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayPush {
    v_base: f32,
    v_scale: f32,
}

pub struct BlockOverlayPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    texture_set: rhi::backend::BindGroup,
    camera_buffers: Vec<rhi::backend::Buffer>,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    atlas: rhi::backend::Texture,
    atlas_sampler: rhi::backend::Sampler,
}

impl BlockOverlayPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, texture_layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::FRAGMENT,
                size: size_of::<OverlayPush>() as u32,
            }),
        );

        let pipeline = create_pipeline(device, targets, pipeline_layout);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "block_overlay_camera",
        );

        let atlas = load_destroy_atlas(device, resources);

        let atlas_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);

        let texture_set =
            util::create_texture_group(device, texture_layout, atlas.handle(), atlas_sampler);

        let placeholder = vec![
            OverlayVertex {
                position: [0.0; 3],
                uv: [0.0; 2],
            };
            MAX_OVERLAY_VERTS
        ];
        let bytes = bytemuck::cast_slice::<OverlayVertex, u8>(&placeholder);
        let vertex_buffers = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| {
                rhi::backend::Buffer::with_data(
                    device,
                    "block_overlay_vertices",
                    bytes,
                    rhi::BufferUsages::VERTEX,
                )
            })
            .collect();

        Self {
            pipeline,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            texture_set,
            camera_buffers,
            vertex_buffers,
            atlas,
            atlas_sampler,
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        registry: BlockRenderView<'_>,
        state: BlockState,
        block_pos: &BlockPos,
        anchor: glam::DVec3,
        stage: u32,
        block_entity_vertices: Vec<OverlayVertex>,
        with_block_model: bool,
    ) {
        let mut vertices = if with_block_model || block_entity_vertices.is_empty() {
            build_overlay_vertices(registry, state, block_pos, anchor)
        } else {
            Vec::new()
        };
        vertices.extend(block_entity_vertices);
        if vertices.len() > MAX_OVERLAY_VERTS {
            tracing::warn!(
                "block overlay model emitted {} verts; capping at {MAX_OVERLAY_VERTS}",
                vertices.len()
            );
            vertices.truncate(MAX_OVERLAY_VERTS);
        }
        if vertices.is_empty() {
            return;
        }
        // TODO: one overlay per frame; multiple draws would need a write
        // cursor.
        let bytes = bytemuck::cast_slice::<OverlayVertex, u8>(&vertices);
        self.vertex_buffers[frame].write(bytes);

        pass.set_pipeline(&self.pipeline);
        let push = OverlayPush {
            v_base: stage as f32 / STAGE_COUNT as f32,
            v_scale: 1.0 / STAGE_COUNT as f32,
        };
        pass.set_push_constants(rhi::ShaderStages::FRAGMENT, 0, bytemuck::bytes_of(&push));
        pass.set_bind_groups(0, &[self.camera_sets[frame], self.texture_set]);
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.draw(vertices.len() as u32, 1, 0, 0);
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
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.vertex_buffers);

        self.atlas_sampler.destroy(device);
        std::mem::take(&mut self.atlas).destroy(device);

        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.texture_set.destroy(device);
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// Anchor-relative (see Camera::anchor) model origin, including the block's
/// position offset like `LevelRenderer`'s breaking pass. Crack UVs project from
/// block-local coordinates, so neither shift touches the texture.
fn overlay_origin(
    block_state_data: &BlockStateData,
    pos: &BlockPos,
    anchor: glam::DVec3,
) -> [f32; 3] {
    let model_offset = block_state_data.block_position_offset(pos.x, pos.z);
    (glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64) + model_offset - anchor)
        .as_vec3()
        .to_array()
}

/// Builds the crumbling overlay for a block by re-tessellating its model with
/// vanilla's per-face crack projection (`SheetedDecalTextureGenerator`). There
/// is no geometry inflation: the overlay sits exactly on the block and relies
/// on the pipeline's polygon offset to avoid z-fighting, matching vanilla.
fn build_overlay_vertices(
    registry: BlockRenderView<'_>,
    state: BlockState,
    pos: &BlockPos,
    anchor: glam::DVec3,
) -> Vec<OverlayVertex> {
    let origin = overlay_origin(
        registry.block_state_table().block_state_data(state),
        pos,
        anchor,
    );
    let mut verts = Vec::new();

    let seed = ModelSeed::At([pos.x, pos.y, pos.z]);
    if let Some(quads) = registry.model_quads(state, seed) {
        for quad in quads {
            push_quad(&mut verts, origin, quad);
        }
    } else if registry.get_textures(state).is_some() {
        // Blocks rendered as a plain opaque cube (no baked model): crack a unit
        // cube.
        for dir in CUBE_FACE_DIRS {
            let (positions, _) = cube_face_geometry(dir);
            push_face(&mut verts, origin, &positions, dir);
        }
    }

    verts
}

/// A block entity's model triangles, `matrix` placing them in the block, as
/// `ModelFeatureRenderer` hands them to `SheetedDecalTextureGenerator`: the
/// crack projects from the block-local position, on the face the placed
/// normal is nearest to.
pub(crate) fn push_model_triangles(
    verts: &mut Vec<OverlayVertex>,
    model: &[EntityVertex],
    matrix: Mat4,
    origin: [f32; 3],
) {
    for triangle in model.as_chunks::<3>().0 {
        let [x, y, z, _] = triangle[0].normal;
        let normal = Vec3::new(f32::from(x), f32::from(y), f32::from(z)) / 127.0;
        let dir = Direction::approximate_nearest(matrix.transform_vector3(normal).as_dvec3());
        for vertex in triangle {
            let local = matrix.transform_point3(Vec3::from_array(vertex.position));
            verts.push(OverlayVertex {
                position: (Vec3::from_array(origin) + local).to_array(),
                uv: project_crack_uv(local, dir),
            });
        }
    }
}

fn push_quad(verts: &mut Vec<OverlayVertex>, origin: [f32; 3], quad: &BakedQuad) {
    // Vanilla `FaceBakery` stores the nearest cardinal for a quad without a
    // cull face, `UP` when it is degenerate.
    let dir = quad
        .cullface
        .or_else(|| direction_from_positions(&quad.positions))
        .unwrap_or(Direction::Up);
    push_face(verts, origin, &quad.positions, dir);
}

/// Emits one quad (two triangles, six vertices) with crack UVs projected from
/// the block-local vertex positions for `dir`, anchoring the crack pattern to
/// the block corner like vanilla's inverted block pose. The raw (possibly
/// negative) UVs are wrapped into the stage's atlas row by the fragment
/// shader, standing in for vanilla's REPEAT sampler.
fn push_face(
    verts: &mut Vec<OverlayVertex>,
    origin: [f32; 3],
    positions: &[[f32; 3]; 4],
    dir: Direction,
) {
    let local: [Vec3; 4] = std::array::from_fn(|i| Vec3::from_array(positions[i]));
    let world: [Vec3; 4] = std::array::from_fn(|i| Vec3::from_array(origin) + local[i]);
    let uv: [[f32; 2]; 4] = std::array::from_fn(|i| project_crack_uv(local[i], dir));

    for &idx in &[0usize, 1, 2, 0, 2, 3] {
        verts.push(OverlayVertex {
            position: world[idx].to_array(),
            uv: uv[idx],
        });
    }
}

/// Vanilla `SheetedDecalTextureGenerator`: project the world position onto the
/// crack plane for `dir` (`rotateY(π)`, `rotateX(-π/2)`, then the face
/// rotation), taking `(-x, -y)` as the texture coordinate (texture scale 1.0).
fn project_crack_uv(world: Vec3, dir: Direction) -> [f32; 2] {
    let mut p = Quat::from_rotation_y(PI) * world;
    p = Quat::from_rotation_x(-FRAC_PI_2) * p;
    p = dir.rotation() * p;
    [-p.x, -p.y]
}

fn load_destroy_atlas(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
) -> rhi::backend::Texture {
    const STAGE_TEXTURES: [ResourceId; STAGE_COUNT as usize] = [
        resource_id!("minecraft:textures/block/destroy_stage_0.png"),
        resource_id!("minecraft:textures/block/destroy_stage_1.png"),
        resource_id!("minecraft:textures/block/destroy_stage_2.png"),
        resource_id!("minecraft:textures/block/destroy_stage_3.png"),
        resource_id!("minecraft:textures/block/destroy_stage_4.png"),
        resource_id!("minecraft:textures/block/destroy_stage_5.png"),
        resource_id!("minecraft:textures/block/destroy_stage_6.png"),
        resource_id!("minecraft:textures/block/destroy_stage_7.png"),
        resource_id!("minecraft:textures/block/destroy_stage_8.png"),
        resource_id!("minecraft:textures/block/destroy_stage_9.png"),
    ];
    let mut atlas_pixels = Vec::new();
    let mut tile_size = 16u32;

    for key in &STAGE_TEXTURES {
        if let Some((pixels, w, _h)) = util::load_asset_png(resources, key) {
            tile_size = w;
            atlas_pixels.extend_from_slice(&pixels);
        } else {
            atlas_pixels.extend(std::iter::repeat_n(
                0u8,
                (tile_size * tile_size * 4) as usize,
            ));
        }
    }

    let atlas_w = tile_size;
    let atlas_h = tile_size * STAGE_COUNT;

    let texture =
        util::create_sampled_texture(device, "destroy_atlas", &atlas_pixels, atlas_w, atlas_h);

    tracing::info!("Block overlay: loaded {STAGE_COUNT} destroy stages ({atlas_w}x{atlas_h})");

    texture
}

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
            // No inflation, so this camera-ward offset is what wins the depth
            // test. Mirror vanilla's constant-heavy crumbling offset (units 10,
            // slope 1): a large slope pulls edge-on side faces in front of
            // occluding neighbors.
            depth: Some(rhi::DepthState {
                bias: Some(rhi::DepthBias {
                    constant: -10,
                    slope: -1.0,
                }),
                ..rhi::DepthState::READ_ONLY
            }),
            blend: Some(rhi::BlendState {
                color: rhi::BlendComponent {
                    src: rhi::BlendFactor::DstColor,
                    dst: rhi::BlendFactor::SrcColor,
                },
                alpha: rhi::BlendComponent::REPLACE,
            }),
            ..rhi::RenderPipelineDesc::new(
                "block overlay",
                shader::include_shader!("block_overlay.vert"),
                shader::include_shader!("block_overlay.frag"),
                &[rhi::vertex_buffer!(OverlayVertex, [Float32x3, Float32x2])],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::BlockEntityKind;

    use super::*;
    use crate::renderer::chunk::block_lighter::LightLevels;
    use crate::renderer::pipelines::block_entity::{BlockEntityRenderInfo, crumbling};

    /// The crack vertices of a block entity, from its block's corner.
    fn block_local_cracks(
        kind: BlockEntityKind,
        yaw: f32,
        bell_rotation: Option<Vec3>,
    ) -> Vec<Vec3> {
        let info = BlockEntityRenderInfo {
            pos: BlockPos::new(10, 4, -3),
            kind,
            yaw,
            variant: 0,
            lid_open: 0.0,
            light: LightLevels::FULL_BRIGHT,
            placement: None,
            banner: None,
            skull_animation: None,
            head_skin: None,
            conduit: None,
            pot: None,
            bell_rotation,
        };
        let anchor = glam::DVec3::new(8.0, 0.0, 0.0);
        let corner = (info.pos.corner() - anchor).as_vec3();
        crumbling(&info, anchor)
            .iter()
            .map(|vertex| Vec3::from_array(vertex.position) - corner)
            .collect()
    }

    #[test]
    fn the_bell_s_cracks_stay_on_the_bell() {
        let cracks = block_local_cracks(BlockEntityKind::Bell, 0.0, Some(Vec3::ZERO));
        assert!(!cracks.is_empty());
        for local in cracks {
            assert!(
                local.min_element() >= 0.0 && local.max_element() <= 1.0,
                "{local}"
            );
        }
    }

    #[test]
    fn randomized_model_offset_moves_destroy_overlay_with_bamboo() {
        let block_state_table = crate::world::block::BlockStateTable::native();
        let bamboo = block_state_table.find_state("bamboo", &[]);
        let block_state_data = block_state_table.block_state_data(bamboo);
        let pos = BlockPos::new(5, 64, -7);
        let origin = overlay_origin(block_state_data, &pos, glam::DVec3::ZERO);
        let offset = block_state_data.block_position_offset(pos.x, pos.z);

        assert_ne!(offset, glam::DVec3::ZERO);
        let block = glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64);
        assert_eq!(origin, (block + offset).as_vec3().to_array());
    }

    #[test]
    fn a_block_entity_model_cracks_where_its_triangles_are() {
        let [shell, ..] = crate::renderer::block_entity_model::bake_conduit_models();
        let mut verts = Vec::new();
        push_model_triangles(&mut verts, &shell.vertices, Mat4::IDENTITY, [1.0, 2.0, 3.0]);
        assert_eq!(verts.len(), shell.vertices.len());
        let first = Vec3::from_array(shell.vertices[0].position) + Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(verts[0].position, first.to_array());
    }

    #[test]
    fn a_statue_cracks_on_its_posed_model() {
        let local = block_local_cracks(BlockEntityKind::CopperGolemStatue, 180.0, None);
        let min = local.iter().copied().reduce(Vec3::min).unwrap();
        let max = local.iter().copied().reduce(Vec3::max).unwrap();
        // Arm to arm, feet to antenna, and the nose to the north.
        let expected_min = Vec3::new(1.0, 0.0, 2.0) / 16.0;
        let expected_max = Vec3::new(15.0, 24.0, 13.0) / 16.0;
        assert!(min.abs_diff_eq(expected_min, 0.002), "{min}");
        assert!(max.abs_diff_eq(expected_max, 0.002), "{max}");
    }

    /// Each axis-aligned cube face must project to exactly one crack tile: its
    /// four corners span 1.0 in both texture axes (no axis collapse, scale 1).
    #[test]
    fn projection_maps_each_face_to_a_unit_tile() {
        let span = |xs: [f32; 4]| {
            let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            max - min
        };
        for dir in CUBE_FACE_DIRS {
            let (positions, _) = cube_face_geometry(dir);
            let uv: [[f32; 2]; 4] =
                std::array::from_fn(|i| project_crack_uv(Vec3::from_array(positions[i]), dir));
            let us = std::array::from_fn(|i| uv[i][0]);
            let vs = std::array::from_fn(|i| uv[i][1]);
            assert!((span(us) - 1.0).abs() < 1e-4, "{dir:?} u span {}", span(us));
            assert!((span(vs) - 1.0).abs() < 1e-4, "{dir:?} v span {}", span(vs));
        }
    }

    /// Partial faces sample their own block-local sub-region of the crack
    /// tile, regardless of where the block sits in the world.
    #[test]
    fn partial_face_keeps_block_local_uvs() {
        let positions = [
            [6.0 / 16.0, 1.0, 6.0 / 16.0],
            [6.0 / 16.0, 1.0, 10.0 / 16.0],
            [10.0 / 16.0, 1.0, 10.0 / 16.0],
            [10.0 / 16.0, 1.0, 6.0 / 16.0],
        ];
        let mut near = Vec::new();
        let mut far = Vec::new();
        push_face(&mut near, [0.0; 3], &positions, Direction::Up);
        push_face(&mut far, [123.0, -40.0, 987.0], &positions, Direction::Up);

        // Up faces project u = x, v = z.
        for vert in &near {
            assert!((vert.uv[0] - vert.position[0]).abs() < 1e-4, "u != x");
            assert!((vert.uv[1] - vert.position[2]).abs() < 1e-4, "v != z");
        }
        for (a, b) in near.iter().zip(&far) {
            assert_eq!(a.uv, b.uv, "origin leaked into crack UVs");
        }
    }
}
