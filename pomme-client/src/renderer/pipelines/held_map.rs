//! A map held in first person (vanilla
//! `FirstPersonHandsAndItemsRenderer.renderOneHandedMap`, `renderTwoHandedMap`
//! and `renderMap`, with `MapRenderer.render`), drawn in vanilla's `text`
//! render types: its paper, its colours, then its decorations and their names.

use std::f32::consts::PI;

use glam::{Mat4, Vec3, vec3};
use pomme_protocol::map::DECORATION_TYPES;

use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::hand::{arm_invert, arm_matrix, arm_part};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::pipelines::world_text::{
    WorldTextVertex, push_quad, push_spans, spans_advance, spans_width,
};
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, rhi, shader, util};
use crate::resources::{ResourceId, ResourceManager};
use crate::ui::font::GlyphMap;
use crate::ui::object_glyph::resample_square;
use crate::ui::text::font_spans;
use crate::world::map_data::{MAP_SIZE, MapData};

const MAX_VERTS: usize = 16384;
const LAYER_SIZE: u32 = MAP_SIZE as u32;
const LAYER_BYTES: usize = (LAYER_SIZE * LAYER_SIZE * 4) as usize;
/// Layers 0 and 1 hold the main hand's and the offhand's map.
const HAND_LAYERS: u32 = 2;
/// `MAP_BACKGROUND_CHECKERBOARD`, under a map with data.
const CHECKERBOARD_LAYER: u32 = 2;
/// `MAP_BACKGROUND`, for a map id with no data.
const BACKGROUND_LAYER: u32 = 3;
/// The map decoration sprites, in cells of `DECORATION_SIZE`.
const DECORATIONS_LAYER: u32 = 4;
const LAYERS: u32 = 5;
const DECORATION_SIZE: u32 = 8;
const DECORATION_COLUMNS: u32 = LAYER_SIZE / DECORATION_SIZE;
/// The vertex `tex` that samples the map layers rather than the font.
const MAP_TEX: f32 = 2.0;
/// `MAP_BORDER`: the paper's overhang past the map on each side.
const MAP_BORDER: f32 = 7.0;
const WHITE: [f32; 4] = [1.0; 4];
/// `Integer.MIN_VALUE`, the decoration names' background.
const NAME_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 128.0 / 255.0];

/// A held stack with a map id, and the map's data if the client has it.
#[derive(Clone, Copy)]
pub struct HeldMap<'a> {
    pub id: i32,
    pub data: Option<&'a MapData>,
}

/// `renderOneHandedMap`: the arm's pose, then the map's, both in hand space.
pub fn one_handed_map(swing_progress: f32, right_arm: bool) -> (Mat4, Mat4) {
    let invert = arm_invert(right_arm);
    let base = Mat4::from_translation(vec3(invert * 0.125, -0.125, 0.0));
    let arm = base
        * Mat4::from_rotation_z((invert * 10.0).to_radians())
        * arm_matrix(swing_progress, invert);
    let sqrt_swing = swing_progress.sqrt();
    let x_swing = (sqrt_swing * PI).sin();
    let map = base
        * Mat4::from_translation(vec3(invert * 0.51, -0.08, -0.75))
        * Mat4::from_translation(vec3(
            invert * -0.5 * x_swing,
            0.4 * (sqrt_swing * PI * 2.0).sin() - 0.3 * x_swing,
            -0.3 * (swing_progress * PI).sin(),
        ))
        * Mat4::from_rotation_x((x_swing * -45.0).to_radians())
        * Mat4::from_rotation_y((invert * x_swing * -30.0).to_radians())
        * map_matrix();
    (arm, map)
}

/// `renderTwoHandedMap` at view pitch `x_rot`: the right then the left
/// arm's pose, then the map's.
pub fn two_handed_map(swing_progress: f32, x_rot: f32) -> ([Mat4; 2], Mat4) {
    let sqrt_swing = swing_progress.sqrt();
    let y_swing = -0.2 * (swing_progress * PI).sin();
    let z_swing = -0.4 * (sqrt_swing * PI).sin();
    let tilt = map_tilt(x_rot);
    let base = Mat4::from_translation(vec3(0.0, -y_swing / 2.0, z_swing))
        * Mat4::from_translation(vec3(0.0, 0.04 + tilt * -0.5, -0.72))
        * Mat4::from_rotation_x((tilt * -85.0).to_radians());
    let hands = base * Mat4::from_rotation_y(90.0_f32.to_radians());
    let arms = [true, false].map(|right_arm| {
        let invert = arm_invert(right_arm);
        hands
            * Mat4::from_rotation_y(92.0_f32.to_radians())
            * Mat4::from_rotation_x(45.0_f32.to_radians())
            * Mat4::from_rotation_z((invert * -41.0).to_radians())
            * Mat4::from_translation(vec3(invert * 0.3, -1.1, 0.45))
            * arm_part(invert)
    });
    let map = base
        * Mat4::from_rotation_x(((sqrt_swing * PI).sin() * 20.0).to_radians())
        * Mat4::from_scale(Vec3::splat(2.0))
        * map_matrix();
    (arms, map)
}

/// `calculateMapTilt`.
fn map_tilt(x_rot: f32) -> f32 {
    let tilt = (1.0 - x_rot / 45.0 + 0.1).clamp(0.0, 1.0);
    -(tilt * PI).cos() * 0.5 + 0.5
}

/// `renderMap`'s turn and scale from map pixels (0 to 128) into the hand's
/// pose.
fn map_matrix() -> Mat4 {
    Mat4::from_rotation_y(PI)
        * Mat4::from_rotation_z(PI)
        * Mat4::from_scale(Vec3::splat(0.38))
        * Mat4::from_translation(vec3(-0.5, -0.5, 0.0))
        * Mat4::from_scale(Vec3::splat(1.0 / MAP_SIZE as f32))
}

/// `renderMap`: the paper, then with `data` its colours from `layer` and
/// every decoration (`MapRenderer.render` with `showOnlyFrame` false), at
/// `pose` and light lane `light`.
pub fn push_map(
    verts: &mut Vec<WorldTextVertex>,
    glyph_map: &GlyphMap,
    pose: Mat4,
    layer: u32,
    data: Option<&MapData>,
    light: f32,
) {
    let at = |m: Mat4, x: f32, y: f32, z: f32| m.transform_point3(vec3(x, y, z));
    let quad = |m: Mat4, [x0, y0, x1, y1]: [f32; 4], z: f32| {
        [
            at(m, x0, y0, z),
            at(m, x1, y0, z),
            at(m, x1, y1, z),
            at(m, x0, y1, z),
        ]
    };
    let (lo, hi) = (-MAP_BORDER, MAP_SIZE as f32 + MAP_BORDER);
    let paper = if data.is_some() {
        CHECKERBOARD_LAYER
    } else {
        BACKGROUND_LAYER
    };
    let corners = quad(pose, [lo, lo, hi, hi], 0.0);
    push_quad(
        verts,
        corners,
        [0.0, 0.0, 1.0, 1.0],
        paper as f32,
        MAP_TEX,
        WHITE,
        light,
    );
    let Some(data) = data else {
        return;
    };
    let size = MAP_SIZE as f32;
    let corners = quad(pose, [0.0, 0.0, size, size], -0.01);
    push_quad(
        verts,
        corners,
        [0.0, 0.0, 1.0, 1.0],
        layer as f32,
        MAP_TEX,
        WHITE,
        light,
    );

    let half = size / 2.0;
    for (count, decoration) in data.decorations.iter().enumerate() {
        let (cx, cy) = (
            f32::from(decoration.x) / 2.0 + half,
            f32::from(decoration.y) / 2.0 + half,
        );
        let sprite = pose
            * Mat4::from_translation(vec3(cx, cy, -0.02))
            * Mat4::from_rotation_z((f32::from(decoration.rot) * 360.0 / 16.0).to_radians())
            * Mat4::from_scale(vec3(4.0, 4.0, 3.0))
            * Mat4::from_translation(vec3(-0.125, 0.125, 0.0));
        let z = count as f32 * -0.001;
        let corners = [
            at(sprite, -1.0, 1.0, z),
            at(sprite, 1.0, 1.0, z),
            at(sprite, 1.0, -1.0, z),
            at(sprite, -1.0, -1.0, z),
        ];
        push_quad(
            verts,
            corners,
            decoration_uv(decoration.kind),
            DECORATIONS_LAYER as f32,
            MAP_TEX,
            WHITE,
            light,
        );

        let Some(name) = &decoration.name else {
            continue;
        };
        let spans = font_spans(name);
        let width = spans_width(&spans, glyph_map);
        let scale = (25.0 / width).clamp(0.0, 6.0 / 9.0);
        let text = pose
            * Mat4::from_translation(vec3(cx - width * scale / 2.0, cy + 4.0, -0.025))
            * Mat4::from_scale(vec3(scale, scale, -1.0))
            * Mat4::from_translation(vec3(0.0, 0.0, 0.1));
        // `Font.PreparedTextBuilder`'s background, a pixel past the text's
        // top left.
        let right = spans_advance(&spans, glyph_map);
        let corners = quad(text, [-1.0, -1.0, right, 9.0], -0.01);
        push_quad(verts, corners, [0.0; 4], 0.0, -1.0, NAME_BACKGROUND, light);
        let place = |x: f32, y: f32| at(text, x, y, 0.0);
        push_spans(
            verts,
            glyph_map,
            &spans,
            0.0,
            &place,
            &|span| span.color,
            light,
            false,
        );
    }
}

/// `decoration`'s sprite in the decorations layer.
fn decoration_uv(kind: u32) -> [f32; 4] {
    let cell = |index: u32| (index * DECORATION_SIZE) as f32 / LAYER_SIZE as f32;
    let (col, row) = (kind % DECORATION_COLUMNS, kind / DECORATION_COLUMNS);
    [cell(col), cell(row), cell(col + 1), cell(row + 1)]
}

pub struct HeldMapPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    texture_set: rhi::backend::BindGroup,
    lightmap_set: rhi::backend::BindGroup,
    vertex_buffers: Vec<rhi::backend::Buffer>,
    vertex_counts: Vec<u32>,
    texture: rhi::backend::Texture,
    staging: Vec<rhi::backend::Buffer>,
    /// The map and colour revision each hand's layer holds.
    uploaded: [Option<(i32, u64)>; 2],
    /// Hand layers waiting for the next frame's upload, with their colours.
    pending: Vec<(u32, Vec<u8>)>,
}

impl HeldMapPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        font_texture: rhi::backend::TextureHandle,
        font_color_texture: rhi::backend::TextureHandle,
        font_sampler: rhi::backend::Sampler,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(
            device,
            &[
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::FRAGMENT),
                rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
            ],
        );
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, texture_layout, lightmap.layout],
            None,
        );
        let pipeline = create_pipeline(device, targets, pipeline_layout);
        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "held_map_camera",
        );
        let texture = create_texture(device, resources);
        let texture_set = device.create_bind_group(
            texture_layout,
            &texture_bindings(
                font_texture,
                font_color_texture,
                font_sampler,
                texture.handle(),
            ),
        );
        let vertex_buffers = util::create_per_frame_host_buffers(
            device,
            (MAX_VERTS * size_of::<WorldTextVertex>()) as u64,
            rhi::BufferUsages::VERTEX,
            "held_map_vertices",
        );
        let staging = util::create_per_frame_host_buffers(
            device,
            (LAYER_BYTES * HAND_LAYERS as usize) as u64,
            rhi::BufferUsages::COPY_SRC,
            "held_map_staging",
        );
        Self {
            pipeline,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            camera_buffers,
            texture_set,
            lightmap_set: lightmap.group,
            vertex_buffers,
            vertex_counts: vec![0; MAX_FRAMES_IN_FLIGHT],
            texture,
            staging,
            uploaded: [None; 2],
            pending: Vec::new(),
        }
    }

    pub fn rebind_font(
        &mut self,
        device: &rhi::backend::Device,
        font_texture: rhi::backend::TextureHandle,
        font_color_texture: rhi::backend::TextureHandle,
        font_sampler: rhi::backend::Sampler,
    ) {
        self.texture_set.replace(
            device,
            self.texture_layout,
            &texture_bindings(
                font_texture,
                font_color_texture,
                font_sampler,
                self.texture.handle(),
            ),
        );
    }

    /// Queues each hand's map colours for upload when they changed
    /// (`MapTextureManager.prepareMapTexture`).
    pub fn sync(&mut self, maps: &[Option<HeldMap<'_>>; 2]) {
        for (layer, map) in maps.iter().enumerate() {
            let Some((id, data)) = map.and_then(|map| Some((map.id, map.data?))) else {
                continue;
            };
            let key = Some((id, data.revision()));
            if self.uploaded[layer] != key {
                self.uploaded[layer] = key;
                self.pending.retain(|&(queued, _)| queued != layer as u32);
                self.pending.push((layer as u32, data.rgba()));
            }
        }
    }

    pub fn record_upload(&mut self, encoder: &rhi::backend::CommandEncoder, frame: usize) {
        if self.pending.is_empty() {
            return;
        }
        let staging = &mut self.staging[frame];
        let copies: Vec<_> = self
            .pending
            .drain(..)
            .enumerate()
            .map(|(slot, (layer, rgba))| {
                let offset = slot * LAYER_BYTES;
                staging.write_at(offset, &rgba);
                rhi::TexelCopy {
                    buffer_offset: offset as u64,
                    mip_level: 0,
                    layer,
                    origin: [0, 0],
                    width: LAYER_SIZE,
                    height: LAYER_SIZE,
                }
            })
            .collect();
        let transition = |from, to| rhi::backend::TextureTransition {
            texture: self.texture.handle(),
            range: rhi::TextureRange {
                layers: LAYERS,
                ..rhi::TextureRange::BASE
            },
            from,
            to,
        };
        encoder.transition_textures(&[transition(
            rhi::TextureUse::ShaderRead,
            rhi::TextureUse::CopyDst,
        )]);
        encoder.copy_buffer_to_texture(staging.handle(), self.texture.handle(), &copies);
        encoder.transition_textures(&[transition(
            rhi::TextureUse::CopyDst,
            rhi::TextureUse::ShaderRead,
        )]);
    }

    /// Draws `verts` from [`push_map`] under `view_proj`.
    pub fn update_and_draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        view_proj: Mat4,
        verts: &[WorldTextVertex],
    ) {
        if verts.is_empty() {
            return;
        }
        self.camera_buffers[frame].write(bytemuck::bytes_of(&CameraUniform::with_view_proj(
            view_proj,
        )));
        self.vertex_buffers[frame].write(bytemuck::cast_slice(verts));
        self.vertex_counts[frame] = verts.len() as u32;
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_groups(
            0,
            &[self.camera_sets[frame], self.texture_set, self.lightmap_set],
        );
        pass.set_vertex_buffer(0, self.vertex_buffers[frame].handle());
        pass.draw(self.vertex_counts[frame], 1, 0, 0);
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
        util::destroy_buffers(device, &mut self.staging);
        std::mem::take(&mut self.texture).destroy(device);
        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.texture_set.destroy(device);
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

fn texture_bindings(
    font_texture: rhi::backend::TextureHandle,
    font_color_texture: rhi::backend::TextureHandle,
    sampler: rhi::backend::Sampler,
    maps: rhi::backend::TextureHandle,
) -> [(u32, rhi::backend::BindingResource); 4] {
    [
        (0, rhi::backend::BindingResource::Texture(font_texture)),
        (
            1,
            rhi::backend::BindingResource::Texture(font_color_texture),
        ),
        (2, rhi::backend::BindingResource::Sampler(sampler)),
        (3, rhi::backend::BindingResource::Texture(maps)),
    ]
}

/// The map layers: the hands' maps blank, then the two papers and the
/// decoration sprites, each sampled nearest as its own texture would be.
fn create_texture(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
) -> rhi::backend::Texture {
    let load = |path: &str, size: u32| {
        let key = ResourceId::from_parts("minecraft", path).expect("valid map texture resource ID");
        match util::load_asset_png(resources, &key) {
            Some((pixels, w, h)) => resample_square(&pixels, w, h, size),
            None => {
                tracing::warn!("Failed to load {key}");
                vec![0; (size * size * 4) as usize]
            }
        }
    };
    let mut pixels = vec![0u8; LAYER_BYTES * LAYERS as usize];
    let mut put = |layer: u32, image: &[u8]| {
        let start = LAYER_BYTES * layer as usize;
        pixels[start..start + LAYER_BYTES].copy_from_slice(image);
    };
    put(
        CHECKERBOARD_LAYER,
        &load("textures/map/map_background_checkerboard.png", LAYER_SIZE),
    );
    put(
        BACKGROUND_LAYER,
        &load("textures/map/map_background.png", LAYER_SIZE),
    );
    let mut decorations = vec![0u8; LAYER_BYTES];
    for (kind, decoration) in DECORATION_TYPES.iter().enumerate() {
        let sprite = load(
            &format!("textures/map/decorations/{}.png", decoration.asset),
            DECORATION_SIZE,
        );
        let (x0, y0) = (
            kind as u32 % DECORATION_COLUMNS * DECORATION_SIZE,
            kind as u32 / DECORATION_COLUMNS * DECORATION_SIZE,
        );
        for row in 0..DECORATION_SIZE {
            let src = util::rgba_offset(0, row, DECORATION_SIZE);
            let dst = util::rgba_offset(x0, y0 + row, LAYER_SIZE);
            let len = DECORATION_SIZE as usize * 4;
            decorations[dst..dst + len].copy_from_slice(&sprite[src..src + len]);
        }
    }
    put(DECORATIONS_LAYER, &decorations);

    let texture = rhi::backend::Texture::new(
        device,
        &rhi::TextureDesc {
            layers: LAYERS,
            dimension: rhi::TextureViewDimension::D2Array,
            ..util::sampled_texture_desc("held_maps", LAYER_SIZE, LAYER_SIZE)
        },
    );
    let staging = rhi::backend::Buffer::with_data(
        device,
        "held_maps_staging",
        &pixels,
        rhi::BufferUsages::COPY_SRC,
    );
    device.submit(|encoder| {
        encoder.upload_texture(
            staging.handle(),
            texture.handle(),
            rhi::TextureRange {
                layers: LAYERS,
                ..rhi::TextureRange::BASE
            },
            &util::layer_copies(LAYER_SIZE, LAYER_SIZE, LAYERS, LAYER_BYTES as u64),
        );
    });
    staging.destroy(device);
    texture
}

/// Vanilla's `TEXT` pipeline: translucent, depth tested and written.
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
            cull_mode: rhi::CullMode::None,
            depth: Some(rhi::DepthState::WRITE),
            blend: Some(rhi::BlendState::TRANSLUCENT),
            ..rhi::RenderPipelineDesc::new(
                "held_map",
                shader::include_shader!("world_text.vert"),
                shader::include_shader!("held_map.frag"),
                &[WorldTextVertex::BUFFER],
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoration_sprites_fit_their_layer() {
        assert!(DECORATION_TYPES.len() as u32 <= DECORATION_COLUMNS * DECORATION_COLUMNS);
        let last = decoration_uv(DECORATION_TYPES.len() as u32 - 1);
        assert!(last.iter().all(|uv| (0.0..=1.0).contains(uv)));
    }

    #[test]
    fn a_two_handed_map_faces_the_camera_centred() {
        let (_, pose) = two_handed_map(0.0, 0.0);
        let centre = pose.transform_point3(vec3(64.0, 64.0, 0.0));
        assert!(centre.x.abs() < 1e-5, "{centre}");
        assert!(centre.z < 0.0, "{centre}");
        let normal = pose.transform_vector3(Vec3::NEG_Z);
        assert!(normal.z > 0.0, "the map's front faces the eye: {normal}");
    }

    #[test]
    fn the_offhand_map_mirrors_the_main_hand_one() {
        let flip = Mat4::from_scale(vec3(-1.0, 1.0, 1.0));
        let (right_arm, right) = one_handed_map(0.4, true);
        let (left_arm, left) = one_handed_map(0.4, false);
        let point = |m: Mat4| m.transform_point3(vec3(64.0, 64.0, 0.0));
        assert!(point(left).abs_diff_eq(point(flip * right), 1e-5));
        assert!(left_arm.abs_diff_eq(flip * right_arm * flip, 1e-4));
    }
}
